//! Command-line history (`src/nvim/cmdhist.c`).
#![forbid(unsafe_code)]

use crate::errors::{E_TRAILING_ARG, E_VAL_TOO_LARGE};
use crate::eval::typval::{
    EvalFuncData, TypVal, VarType, tv_get_number, tv_get_number_chk, tv_get_string_buf,
    tv_get_string_chk, tv_set_string,
};
use crate::ex_cmds::check_secure;
use crate::ex_docmd::{CMOD_KEEPPATTERNS, Exarg};
use crate::ex_getln::{get_cmdline_firstc, get_list_range};
use crate::globals::*;
use crate::mbyte::mb_string2cells;
use crate::message::{
    message_filtered, msg, msg_ext_set_kind, msg_outtrans, msg_putchar, msg_puts_title, semsg,
    trunc_string,
};
use crate::option_vars::*;
use crate::os::env::ExpandCtx;
use crate::os::time::os_time;
use crate::regexp::{NUMBUFLEN, RE_MAGIC, RE_STRING, Regmatch, vim_regcomp, vim_regexec};
use std::ffi::CStr;

pub const HIST_DEFAULT: i32 = -2;
pub const HIST_INVALID: i32 = -1;
pub const HIST_CMD: i32 = 0;
pub const HIST_SEARCH: i32 = 1;
pub const HIST_EXPR: i32 = 2;
pub const HIST_INPUT: i32 = 3;
pub const HIST_DEBUG: i32 = 4;
pub const HIST_COUNT: usize = 5;

struct CmdhistState {
    history: std::cell::RefCell<[Vec<Histentry>; HIST_COUNT]>,
    hisidx: std::cell::Cell<[i32; HIST_COUNT]>,
    hisnum: std::cell::Cell<[i32; HIST_COUNT]>,
    hislen: std::cell::Cell<i32>,
    last_maptick: std::cell::Cell<i32>,
}

impl CmdhistState {
    const fn new() -> Self {
        Self {
            history: std::cell::RefCell::new([const { Vec::new() }; HIST_COUNT]),
            hisidx: std::cell::Cell::new([-1; HIST_COUNT]),
            hisnum: std::cell::Cell::new([0; HIST_COUNT]),
            hislen: std::cell::Cell::new(0),
            last_maptick: std::cell::Cell::new(-1),
        }
    }
}

std::thread_local! {
    static HIST_STATE: CmdhistState = const { CmdhistState::new() };
}

#[inline]
fn hist_st<R>(f: impl FnOnce(&CmdhistState) -> R) -> R {
    HIST_STATE.with(f)
}

const HISTORY_NAMES: [&CStr; HIST_COUNT] = [c"cmd", c"search", c"expr", c"input", c"debug"];
const HISTORY_EXPAND_ARGS: [&CStr; 12] = [
    c":", c"=", c"@", c">", c"?", c"/", c"cmd", c"search", c"expr", c"input", c"debug", c"all",
];

#[derive(Clone)]
pub struct Histentry {
    pub hisnum: i32,
    pub hisstr: Option<std::ffi::CString>,
    pub sep: u8,
    pub timestamp: u64,
    pub additional_data: Option<Box<crate::search::AdditionalData>>,
}

impl Histentry {
    pub const fn new() -> Self {
        Self {
            hisnum: 0,
            hisstr: None,
            sep: 0,
            timestamp: 0,
            additional_data: None,
        }
    }

    #[inline]
    pub fn hisstr_cstr(&self) -> Option<&CStr> {
        self.hisstr.as_deref()
    }

    #[inline]
    pub fn hisstrlen(&self) -> usize {
        self.hisstr.as_ref().map_or(0, |s| s.to_bytes().len())
    }
}

impl Default for Histentry {
    fn default() -> Self {
        Self::new()
    }
}

use crate::globals::IOSIZE;

#[inline]
fn clear_hist_entry(hisptr: &mut Histentry) {
    *hisptr = Histentry::new();
}

#[inline]
fn hist_free_entry(hisptr: &mut Histentry) {
    clear_hist_entry(hisptr);
}

/// Return the length of the history tables (`get_hislen`).
pub fn get_hislen() -> i32 {
    hist_st(|st| st.hislen.get())
}

/// Run a closure with a slice of a specified history table (`with_histentry`).
pub fn with_histentry<R>(hist_type: i32, f: impl FnOnce(&[Histentry]) -> R) -> R {
    hist_st(|st| f(st.history.borrow()[hist_type as usize].as_slice()))
}

/// Return the current index for `hist_type` (`get_hisidx`).
pub fn get_hisidx(hist_type: i32) -> i32 {
    hist_st(|st| st.hisidx.get()[hist_type as usize])
}

/// Translate a history character to the associated `HistoryType` (`hist_char2type`).
pub const fn hist_char2type(c: i32) -> i32 {
    match c as u8 {
        b':' => HIST_CMD,
        b'=' => HIST_EXPR,
        b'@' => HIST_INPUT,
        b'>' => HIST_DEBUG,
        0 | b'/' | b'?' => HIST_SEARCH,
        _ => HIST_INVALID,
    }
}

/// Obtain possible first arguments of `:history` for completion (`get_history_arg`).
pub fn get_history_arg(_xp: &mut ExpandCtx, idx: i32) -> Option<&'static CStr> {
    usize::try_from(idx)
        .ok()
        .and_then(|i| HISTORY_EXPAND_ARGS.get(i).copied())
}

/// Initialize or resize command-line history tables (`init_history`).
pub fn init_history() {
    assert!(opt_vars().p_hi.get() >= 0 && opt_vars().p_hi.get() <= (i32::MAX as i64));
    let newlen = opt_vars().p_hi.get() as i32;
    let oldlen = hist_st(|st| st.hislen.get());

    if newlen == oldlen {
        return;
    }

    hist_st(|st| {
        let mut history = st.history.borrow_mut();
        let mut hisidx = st.hisidx.get();
        for hist_type in 0..HIST_COUNT {
            let mut temp = vec![Histentry::new(); newlen.max(0) as usize];

            let j = hisidx[hist_type];
            if j >= 0 {
                let l1 = (j + 1).min(newlen);
                let l2 = newlen.min(oldlen) - l1;
                let i1 = j + 1 - l1;
                let i2 = l1.max(oldlen - newlen + l1);

                if newlen > 0 {
                    if l2 > 0 {
                        temp[..l2 as usize]
                            .clone_from_slice(&history[hist_type][i2 as usize..(i2 + l2) as usize]);
                    }
                    if l1 > 0 {
                        temp[l2 as usize..(l2 + l1) as usize]
                            .clone_from_slice(&history[hist_type][i1 as usize..(i1 + l1) as usize]);
                    }
                }

                for i in 0..i1 {
                    hist_free_entry(&mut history[hist_type][i as usize]);
                }
                for i in (i1 + l1)..i2 {
                    hist_free_entry(&mut history[hist_type][i as usize]);
                }
            }

            let l3 = if j < 0 { 0 } else { newlen.min(oldlen) };
            hisidx[hist_type] = l3 - 1;
            history[hist_type] = temp;
        }
        st.hisidx.set(hisidx);
        st.hislen.set(newlen);
    });
}

fn in_history(hist_type: usize, str_bytes: &[u8], move_to_front: bool, sep: i32) -> bool {
    let (cur_idx, hislen) = hist_st(|st| (st.hisidx.get()[hist_type], st.hislen.get()));
    if cur_idx < 0 {
        return false;
    }
    let mut last_i: i32 = -1;
    let mut i = cur_idx;

    hist_st(|st| {
        let mut history = st.history.borrow_mut();
        loop {
            let entry = &history[hist_type][i as usize];
            let Some(ref hisstr) = entry.hisstr else {
                return false;
            };
            let p_bytes = hisstr.to_bytes();
            let sep_matches = (hist_type as i32) != HIST_SEARCH || (sep as u8) == entry.sep;
            if str_bytes == p_bytes && sep_matches {
                if !move_to_front {
                    return true;
                }
                last_i = i;
                break;
            }
            i -= 1;
            if i < 0 {
                i = hislen - 1;
            }
            if i == cur_idx {
                break;
            }
        }

        if last_i < 0 {
            return false;
        }

        let matched = history[hist_type][i as usize].clone();
        while i != cur_idx {
            i += 1;
            if i >= hislen {
                i = 0;
            }
            history[hist_type][last_i as usize] = history[hist_type][i as usize].clone();
            last_i = i;
        }
        let mut hisnum = st.hisnum.get();
        hisnum[hist_type] += 1;
        st.hisnum.set(hisnum);
        let dst = &mut history[hist_type][i as usize];
        dst.hisnum = hisnum[hist_type];
        dst.hisstr = matched.hisstr;
        dst.sep = matched.sep;
        dst.timestamp = os_time();
        dst.additional_data = None;
        true
    })
}

fn get_histtype(name: &[u8], return_default: bool) -> i32 {
    if name.is_empty() {
        return if return_default {
            HIST_DEFAULT
        } else {
            hist_char2type(get_cmdline_firstc())
        };
    }

    for (i, &hname) in HISTORY_NAMES.iter().enumerate() {
        let hb = hname.to_bytes();
        if name.len() <= hb.len() && name.eq_ignore_ascii_case(&hb[..name.len()]) {
            return i as i32;
        }
    }

    let b0 = name[0];
    if name.len() == 1 && matches!(b0, b':' | b'=' | b'@' | b'>' | b'?' | b'/') {
        return hist_char2type(b0 as i32);
    }

    HIST_INVALID
}

/// Add the given string to the given history (`add_to_history`).
pub fn add_to_history(histype: i32, new_entry: &[u8], in_map: bool, sep: i32) {
    let hislen = hist_st(|st| st.hislen.get());
    if hislen == 0 || histype == HIST_INVALID {
        return;
    }
    assert_ne!(histype, HIST_DEFAULT);

    if (cmdline_state().cmod_flags() & CMOD_KEEPPATTERNS) != 0 && histype == HIST_SEARCH {
        return;
    }

    if histype == HIST_SEARCH && in_map {
        hist_st(|st| {
            let mut hisidx = st.hisidx.get();
            if input_state().maptick.get() == st.last_maptick.get()
                && hisidx[HIST_SEARCH as usize] >= 0
            {
                let sidx = hisidx[HIST_SEARCH as usize] as usize;
                hist_free_entry(&mut st.history.borrow_mut()[HIST_SEARCH as usize][sidx]);
                let mut hisnum = st.hisnum.get();
                hisnum[histype as usize] -= 1;
                st.hisnum.set(hisnum);
                hisidx[HIST_SEARCH as usize] -= 1;
                if hisidx[HIST_SEARCH as usize] < 0 {
                    hisidx[HIST_SEARCH as usize] = hislen - 1;
                }
                st.hisidx.set(hisidx);
            }
            st.last_maptick.set(-1);
        });
    }

    let htype = histype as usize;
    let nul_pos = new_entry
        .iter()
        .position(|&b| b == 0)
        .unwrap_or(new_entry.len());
    let entry_slice = &new_entry[..nul_pos];
    if in_history(htype, entry_slice, true, sep) {
        return;
    }

    let now = os_time();
    let maptick = input_state().maptick.get();
    hist_st(|st| {
        let mut hisidx = st.hisidx.get();
        hisidx[htype] += 1;
        if hisidx[htype] == hislen {
            hisidx[htype] = 0;
        }
        st.hisidx.set(hisidx);
        let mut hisnum = st.hisnum.get();
        hisnum[htype] += 1;
        st.hisnum.set(hisnum);

        let mut history = st.history.borrow_mut();
        let hisptr = &mut history[htype][hisidx[htype] as usize];
        hist_free_entry(hisptr);

        hisptr.hisstr = Some(std::ffi::CString::new(entry_slice).unwrap());
        hisptr.sep = sep as u8;
        hisptr.timestamp = now;
        hisptr.additional_data = None;
        hisptr.hisnum = hisnum[htype];

        if histype == HIST_SEARCH && in_map {
            st.last_maptick.set(maptick);
        }
    });
}

fn get_history_idx(histype: i32) -> Option<i32> {
    let hislen = hist_st(|st| st.hislen.get());
    if hislen == 0 || histype < 0 || (histype as usize) >= HIST_COUNT {
        return None;
    }
    let idx = hist_st(|st| st.hisidx.get()[histype as usize]);
    if idx < 0 {
        return None;
    }
    Some(hist_st(|st| {
        st.history.borrow()[histype as usize][idx as usize].hisnum
    }))
}

fn calc_hist_idx(histype: i32, num: i32) -> Option<usize> {
    let hislen = hist_st(|st| st.hislen.get());
    if hislen == 0 || histype < 0 || (histype as usize) >= HIST_COUNT || num == 0 {
        return None;
    }
    let mut i = hist_st(|st| st.hisidx.get()[histype as usize]);
    if i < 0 {
        return None;
    }

    hist_st(|st| {
        let history = st.history.borrow();
        let hist = history[histype as usize].as_slice();
        if num > 0 {
            let mut wrapped = false;
            while hist[i as usize].hisnum > num {
                i -= 1;
                if i < 0 {
                    if wrapped {
                        break;
                    }
                    i += hislen;
                    wrapped = true;
                }
            }
            if i >= 0 && hist[i as usize].hisnum == num && hist[i as usize].hisstr.is_some() {
                return Some(i as usize);
            }
        } else if -num <= hislen {
            i += num + 1;
            if i < 0 {
                i += hislen;
            }
            if hist[i as usize].hisstr.is_some() {
                return Some(i as usize);
            }
        }
        None
    })
}

/// Clear all entries in a history (`clr_history`).
pub fn clr_history(histype: i32) -> bool {
    let hislen = hist_st(|st| st.hislen.get());
    if hislen != 0 && histype >= 0 && (histype as usize) < HIST_COUNT {
        let htype = histype as usize;
        hist_st(|st| {
            let mut history = st.history.borrow_mut();
            for entry in history[htype].iter_mut().take(hislen as usize) {
                hist_free_entry(entry);
            }
            let mut hisidx = st.hisidx.get();
            hisidx[htype] = -1;
            st.hisidx.set(hisidx);
            let mut hisnum = st.hisnum.get();
            hisnum[htype] = 0;
            st.hisnum.set(hisnum);
        });
        true
    } else {
        false
    }
}

fn del_history_entry(histype: i32, str_ptr: &CStr) -> bool {
    let hislen = hist_st(|st| st.hislen.get());
    if hislen == 0
        || histype < 0
        || (histype as usize) >= HIST_COUNT
        || str_ptr.to_bytes().is_empty()
        || hist_st(|st| st.hisidx.get()[histype as usize]) < 0
    {
        return false;
    }

    let htype = histype as usize;
    let idx = hist_st(|st| st.hisidx.get()[htype]);
    let mut regmatch = Regmatch::new();
    regmatch.set_prog(vim_regcomp(str_ptr.to_bytes(), RE_MAGIC + RE_STRING));
    if regmatch.regprog.is_null() {
        return false;
    }

    let mut found = false;
    let mut i = idx;
    let mut last = idx;
    while let Some(hisstr) = hist_st(|st| st.history.borrow()[htype][i as usize].hisstr.clone()) {
        if vim_regexec(&mut regmatch, hisstr.as_bytes(), 0) {
            found = true;
            hist_st(|st| hist_free_entry(&mut st.history.borrow_mut()[htype][i as usize]));
        } else {
            if i != last {
                hist_st(|st| {
                    let mut history = st.history.borrow_mut();
                    let cloned = history[htype][i as usize].clone();
                    history[htype][last as usize] = cloned;
                    clear_hist_entry(&mut history[htype][i as usize]);
                });
            }
            last -= 1;
            if last < 0 {
                last += hislen;
            }
        }
        i -= 1;
        if i < 0 {
            i += hislen;
        }
        if i == idx {
            break;
        }
    }

    hist_st(|st| {
        if st.history.borrow()[htype][idx as usize].hisstr.is_none() {
            let mut hisidx = st.hisidx.get();
            hisidx[htype] = -1;
            st.hisidx.set(hisidx);
        }
    });

    regmatch.free_prog();
    found
}

fn del_history_idx(histype: i32, idx_arg: i32) -> bool {
    let Some(i_usize) = calc_hist_idx(histype, idx_arg) else {
        return false;
    };
    let mut i = i_usize as i32;
    let htype = histype as usize;
    let maptick = input_state().maptick.get();
    hist_st(|st| {
        let mut hisidx = st.hisidx.get();
        let idx = hisidx[htype];
        let hislen = st.hislen.get();
        let mut history = st.history.borrow_mut();
        hist_free_entry(&mut history[htype][i as usize]);

        if histype == HIST_SEARCH && maptick == st.last_maptick.get() && i == idx {
            st.last_maptick.set(-1);
        }

        while i != idx {
            let j = (i + 1) % hislen;
            let cloned = history[htype][j as usize].clone();
            history[htype][i as usize] = cloned;
            i = j;
        }
        clear_hist_entry(&mut history[htype][idx as usize]);
        i -= 1;
        if i < 0 {
            i += hislen;
        }
        hisidx[htype] = i;
        st.hisidx.set(hisidx);
    });
    true
}

/// `"histadd()"` function (`f_histadd`).
pub fn f_histadd(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(0);
    if check_secure() {
        return;
    }
    let histype = if let Some(str_ptr) = tv_get_string_chk(&argvars[0]) {
        get_histtype(str_ptr.to_bytes(), false)
    } else {
        HIST_INVALID
    };
    if histype == HIST_INVALID {
        return;
    }

    let mut buf = [0u8; NUMBUFLEN];
    let entry_str = tv_get_string_buf(&argvars[1], &mut buf);
    if entry_str.to_bytes().is_empty() {
        return;
    }

    init_history();
    add_to_history(histype, entry_str.to_bytes(), false, 0);
    rettv.value = crate::eval::typval::TvValue::Number(1);
}

/// `"histdel()"` function (`f_histdel`).
pub fn f_histdel(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let ok = if let Some(str_ptr) = tv_get_string_chk(&argvars[0]) {
        let htype = get_histtype(str_ptr.to_bytes(), false);
        let arg1 = &argvars[1];
        if arg1.var_type() == VarType::VarUnknown {
            clr_history(htype)
        } else if arg1.var_type() == VarType::VarNumber {
            del_history_idx(htype, tv_get_number(arg1) as i32)
        } else {
            let mut buf = [0u8; NUMBUFLEN];
            let pat = tv_get_string_buf(arg1, &mut buf);
            del_history_entry(htype, pat)
        }
    } else {
        false
    };
    rettv.value = crate::eval::typval::TvValue::Number(i64::from(ok));
}

/// `"histget()"` function (`f_histget`).
pub fn f_histget(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let Some(str_ptr) = tv_get_string_chk(&argvars[0]) else {
        tv_set_string(rettv, None);
        return;
    };
    let htype = get_histtype(str_ptr.to_bytes(), false);
    let arg1 = &argvars[1];
    let req_idx = if arg1.var_type() == VarType::VarUnknown {
        get_history_idx(htype).unwrap_or(-1)
    } else {
        tv_get_number_chk(arg1, None) as i32
    };
    let Some(idx) = calc_hist_idx(htype, req_idx) else {
        tv_set_string(rettv, Some(c""));
        return;
    };
    let hisstr = hist_st(|st| st.history.borrow()[htype as usize][idx].hisstr.clone());
    tv_set_string(rettv, hisstr.as_deref());
}

/// `"histnr()"` function (`f_histnr`).
pub fn f_histnr(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let htype = if let Some(histname) = tv_get_string_chk(&argvars[0]) {
        get_histtype(histname.to_bytes(), false)
    } else {
        HIST_INVALID
    };
    rettv.value = crate::eval::typval::TvValue::Number(if htype != HIST_INVALID {
        i64::from(get_history_idx(htype).unwrap_or(-1))
    } else {
        HIST_INVALID as i64
    });
}

/// `:history` command (`ex_history`).
pub fn ex_history(eap: &mut Exarg) {
    let mut histype1 = HIST_CMD;
    let mut histype2 = HIST_CMD;
    let mut hisidx1: i32 = 1;
    let mut hisidx2: i32 = -1;
    let arg = eap.arg.clone();

    msg_ext_set_kind(c"list_cmd");
    let hislen = hist_st(|st| st.hislen.get());
    if hislen == 0 {
        msg(c"'history' option is zero", 0);
        return;
    }

    let arg_bytes = (arg).as_bytes();
    let mut rem = arg_bytes;
    if !rem
        .first()
        .is_some_and(|&b0| b0.is_ascii_digit() || b0 == b'-' || b0 == b',')
    {
        let name_len = rem
            .iter()
            .take_while(|&&b| {
                b.is_ascii_alphabetic() || matches!(b, b':' | b'=' | b'@' | b'>' | b'/' | b'?')
            })
            .count();
        let name_slice = &rem[..name_len];
        rem = &rem[name_len..];
        histype1 = get_histtype(name_slice, false);
        if histype1 == HIST_INVALID {
            if name_slice.len() <= 3 && name_slice.eq_ignore_ascii_case(&b"all"[..name_slice.len()])
            {
                histype1 = 0;
                histype2 = (HIST_COUNT as i32) - 1;
            } else {
                semsg!(E_TRAILING_ARG, arg);
                return;
            }
        } else {
            histype2 = histype1;
        }
    }

    if !get_list_range(&mut rem, &mut hisidx1, &mut hisidx2) || !rem.is_empty() {
        if !rem.is_empty() {
            semsg!(
                E_TRAILING_ARG,
                arg.wrapping_add(arg_bytes.len() - rem.len())
            );
        } else {
            semsg!(E_VAL_TOO_LARGE, arg);
        }
        return;
    }

    let mut iobuf = [0u8; IOSIZE];
    while !input_state().got_int.get() && histype1 <= histype2 {
        let hname = HISTORY_NAMES[histype1 as usize].to_str().unwrap();
        let title = format!("\n      #  {hname} history\0");
        msg_puts_title(crate::memory::bytes_as_cstr(title.as_bytes()));

        let (idx, hist) = hist_st(|st| {
            (
                st.hisidx.get()[histype1 as usize],
                st.history.borrow()[histype1 as usize].clone(),
            )
        });
        let mut j = hisidx1;
        let mut k = hisidx2;
        if j < 0 {
            j = if -j > hislen {
                0
            } else {
                hist[((hislen + j + idx + 1) % hislen) as usize].hisnum
            };
        }
        if k < 0 {
            k = if -k > hislen {
                0
            } else {
                hist[((hislen + k + idx + 1) % hislen) as usize].hisnum
            };
        }
        if idx >= 0 && j <= k {
            let mut i = idx + 1;
            while !input_state().got_int.get() {
                if i == hislen {
                    i = 0;
                }
                let entry = &hist[i as usize];
                if let Some(entry_cstr) = entry.hisstr_cstr()
                    && entry.hisnum >= j
                    && entry.hisnum <= k
                    && !message_filtered(entry_cstr)
                {
                    msg_putchar(b'\n' as i32);
                    let marker = if i == idx { '>' } else { ' ' };
                    let prefix = format!("{marker}{:6}  ", entry.hisnum);
                    let prefix_bytes = prefix.as_bytes();
                    let len = prefix_bytes.len();
                    iobuf[..len].copy_from_slice(prefix_bytes);
                    if mb_string2cells(entry_cstr.to_bytes())
                        > screen_state().columns_global.get() - 10
                    {
                        trunc_string(
                            Some(entry_cstr.to_bytes()),
                            &mut iobuf[len..],
                            screen_state().columns_global.get() - 10,
                        );
                    } else {
                        crate::memory::copy_bytes_to_c_buf(
                            &mut iobuf[len..],
                            entry_cstr.to_bytes(),
                        );
                    }
                    msg_outtrans(crate::memory::bytes_as_cstr(&iobuf), 0, false);
                }
                if i == idx {
                    break;
                }
                i += 1;
            }
        }
        histype1 += 1;
    }
}

/// Iterate over history items (`hist_iter`).
pub fn hist_iter(
    iter: Option<usize>,
    history_type: u8,
    zero: bool,
    hist: &mut Histentry,
) -> Option<usize> {
    *hist = Histentry::new();
    let htype = history_type as usize;
    let last = hist_st(|st| st.hisidx.get()[htype]);
    if last == -1 {
        return None;
    }
    let hislen = hist_st(|st| st.hislen.get()) as usize;
    let last_idx = last as usize;
    hist_st(|st| {
        let mut history = st.history.borrow_mut();
        let history = history[htype].as_mut_slice();

        let hiter = if let Some(idx) = iter {
            idx
        } else {
            let mut first = last_idx;
            loop {
                first += 1;
                if first >= hislen {
                    first = 0;
                }
                if history[first].hisstr.is_some() || first == last_idx {
                    break;
                }
            }
            first
        };

        *hist = history[hiter].clone();
        if zero {
            clear_hist_entry(&mut history[hiter]);
        }
        if hiter == last_idx {
            return None;
        }
        let next = hiter + 1;
        if next >= hislen { Some(0) } else { Some(next) }
    })
}

/// Mutate array of history items (`hist_with_array_mut`).
pub fn hist_with_array_mut(history_type: u8, f: impl FnOnce(&mut [Histentry], &mut i32, &mut i32)) {
    init_history();
    let htype = history_type as usize;
    hist_st(|st| {
        let mut history = st.history.borrow_mut();
        let mut hisidx = st.hisidx.get();
        let mut hisnum = st.hisnum.get();
        f(
            history[htype].as_mut_slice(),
            &mut hisidx[htype],
            &mut hisnum[htype],
        );
        st.hisidx.set(hisidx);
        st.hisnum.set(hisnum);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hist_char2type_maps_all_prefixes() {
        assert_eq!(hist_char2type(b':' as i32), HIST_CMD);
        assert_eq!(hist_char2type(b'=' as i32), HIST_EXPR);
        assert_eq!(hist_char2type(b'@' as i32), HIST_INPUT);
        assert_eq!(hist_char2type(b'>' as i32), HIST_DEBUG);
        assert_eq!(hist_char2type(b'/' as i32), HIST_SEARCH);
        assert_eq!(hist_char2type(b'?' as i32), HIST_SEARCH);
        assert_eq!(hist_char2type(0), HIST_SEARCH);
        assert_eq!(hist_char2type(b'x' as i32), HIST_INVALID);
    }
}
