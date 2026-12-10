//! Indentation and tabstop functions (`src/nvim/indent.c`).
#![forbid(unsafe_code)]

use crate::api::private::helpers::{cstr_as_obj, integer_obj};
use crate::buffer::{FileBuf, buf_get_changedtick, modifiable};
use crate::change::{
    SIN_INSERT, SIN_NOMARK, TAB, changed_bytes, changed_lines, get_leader_len, ins_bytes, ins_str,
    replace_normal,
};
use crate::charset::{
    K_OPT_DY_FLAG_UHEX, ascii_isdigit, ascii_iswhite, ascii_iswhite_or_nul, char2cells, getdigits,
    getwhitecols_curline,
};
use crate::cursor::{
    Colnr, CursorPos, Linenr, check_cursor, coladvance, get_cursor_line_len, get_cursor_line_ptr,
    get_cursor_line_slice, lt,
};
use crate::drawscreen::{UPD_INVERTED, redraw_curbuf_later};
use crate::errors::*;
use crate::eval::eval_expr_option_number;
use crate::eval::typval::{EvalFuncData, K_CALLBACK_NONE_CONST, TypVal, Varnumber, tv_get_lnum};
use crate::eval::vars::{VV_LNUM, set_vim_var_nr};
use crate::ex_docmd::{CMOD_LOCKMARKS, Exarg, handle_did_throw};
use crate::extmark::{K_EXTMARK_UNDO, extmark_splice_cols};
use crate::globals::*;
use crate::indent_c::{cindent_on, do_c_expr_indent, in_cinkeys};
use crate::insert::{
    backspace_until_column, beginline, get_nolist_virtcol, replace_join, replace_push_nul,
};
use crate::mbyte::{
    mb_string2cells, utf_cluster_info, utf_ptr2_char_info, utf_slice2_str_char_info, utfc_ptr2len,
};
use crate::memline::{ml_get_buf, ml_replace, ml_replace_buf_len};
use crate::message::{emsg, msg_progress};
use crate::r#move::{changed_cline_bef_curs, win_col_off, win_col_off2};
use crate::ops::shift_line;
use crate::option::{
    OPT_LOCAL, OptInt, copy_option_part, get_flp_value, get_showbreak_value, opt_error,
    set_option_value, was_set_insecurely,
};
use crate::option_vars::*;
use crate::optionstr::{OptIndex, OptKeyDictBriopt, opt_keyset};
use crate::os::input::line_breakcheck;
use crate::plines::{
    CSType, CharInfo, CharsizeArg, ClusterInfo, StrCharInfo, getvcol, getvcol_nolist,
    init_charsize_arg, win_charsize, win_chartabsize,
};
use crate::regexp::{
    MAXCOL, RE_AUTO, RE_MAGIC, RE_STRICT, RE_STRING, Regmatch, vim_regcomp, vim_regexec,
};
use crate::search::{findmatch, linewhite};
use crate::strings::{gettext, ngettext};
use crate::textformat::{Oparg, has_format_option};
use crate::undo::{LineSave, u_clearline, u_save_line_or_rescan, u_savecommon, u_savesub};
use crate::window::WinInfoInfo;
use std::ffi::CStr;

use crate::msgpack_rpc::packer::ObjHandle;
pub type IndentGetter = fn() -> i32;
pub type Indenter = fn() -> i32;

use crate::ex_cmds::{BL_FIX, BL_SOL, BL_WHITE};
use crate::globals::IOSIZE;
use crate::state::{MODE_INSERT, VREPLACE_FLAG};

pub(crate) const TABSTOP_MAX: i32 = 9999;

pub(crate) const SIN_CHANGED: i32 = 1;
const SIN_UNDO: i32 = 4;

pub(crate) const INDENT_SET: i32 = 1;
pub(crate) const INDENT_DEC: i32 = 3;

pub(crate) const K_FO_QCOMS: i32 = b'q' as i32;

pub(crate) const K_OPT_BREAKINDENTOPT: OptIndex = 25;
pub(crate) const K_OPT_INDENTEXPR: OptIndex = 149;
pub(crate) const K_OPT_TABSTOP: OptIndex = 308;
pub(crate) const K_OPT_VARTABSTOP: OptIndex = 342;
pub(crate) const K_BUF_OPT_INDENTEXPR: usize = 48;

const KEYSET_OPTIDX_BRIOPT_MIN: u64 = 1;
const KEYSET_OPTIDX_BRIOPT_SBR: u64 = 2;
const KEYSET_OPTIDX_BRIOPT_LIST: u64 = 3;
const KEYSET_OPTIDX_BRIOPT_SHIFT: u64 = 4;
const KEYSET_OPTIDX_BRIOPT_COLUMN: u64 = 5;

struct IndentModuleState {
    prev_indent: i32,
    prev_ts: OptInt,
    prev_vts: Vec<Colnr>,
    prev_fnum: i32,
    prev_line: Option<std::ffi::CString>,
    prev_tick: Varnumber,
    prev_list: i32,
    prev_listopt: i32,
    prev_no_ts: bool,
    prev_dy_uhex: u32,
    prev_flp: Option<std::ffi::CString>,
}

impl IndentModuleState {
    const fn new() -> Self {
        Self {
            prev_indent: 0,
            prev_ts: 0,
            prev_vts: Vec::new(),
            prev_fnum: 0,
            prev_line: None,
            prev_tick: 0,
            prev_list: 0,
            prev_listopt: 0,
            prev_no_ts: false,
            prev_dy_uhex: 0,
            prev_flp: None,
        }
    }
}

std::thread_local! {
    static INDENT_STATE: std::cell::RefCell<IndentModuleState> =
        const { std::cell::RefCell::new(IndentModuleState::new()) };
}

#[inline]
const fn has_briopt_key(v: &OptKeyDictBriopt, bit: u64) -> bool {
    (v.is_set_briopt & (1u64 << bit)) != 0
}

/// Set the integer values corresponding to the string setting of `'vartabstop'` (`tabstop_set`).
pub fn tabstop_set<'a>(
    var_bytes: &[u8],
    array: &mut Vec<Colnr>,
    errbuf: Option<&'a mut [u8]>,
) -> Option<&'a CStr> {
    let mut valcount: usize = 1;

    if var_bytes.is_empty() || var_bytes == b"0" {
        array.clear();
        return None;
    }

    let err_at = |errbuf: Option<&'a mut [u8]>, idx: usize| -> Option<&'a CStr> {
        let cstr = std::ffi::CString::new(&var_bytes[idx..]).unwrap_or_default();
        opt_error(errbuf, E_INVARG2, cstr.as_c_str())
    };

    let mut idx = 0usize;
    while idx < var_bytes.len() {
        if idx == 0 || var_bytes[idx - 1] == b',' {
            let cp_bytes = &var_bytes[idx..];
            let mut rem = cp_bytes;
            if getdigits(&mut rem, false, 1) <= 0 {
                if rem.len() != cp_bytes.len() {
                    return Some(E_POSITIVE);
                }
                return err_at(errbuf, idx);
            }
        }

        if var_bytes[idx].is_ascii_digit() {
            idx += 1;
            continue;
        }
        if var_bytes[idx] == b','
            && idx > 0
            && var_bytes[idx - 1] != b','
            && idx + 1 < var_bytes.len()
        {
            valcount += 1;
            idx += 1;
            continue;
        }
        return err_at(errbuf, 0);
    }

    let mut out = Vec::with_capacity(valcount);
    let mut idx = 0usize;
    while idx < var_bytes.len() {
        let n = crate::charset::parse_i64_prefix(&var_bytes[idx..]) as i32;
        if n <= 0 || n > TABSTOP_MAX {
            array.clear();
            return err_at(errbuf, idx);
        }
        out.push(n);
        idx += var_bytes[idx..].iter().take_while(|&&b| b != b',').count();
        if idx < var_bytes.len() {
            idx += 1;
        }
    }

    *array = out;
    None
}

/// Calculate the number of screen spaces a tab will occupy (`tabstop_padding`).
pub fn tabstop_padding(col: Colnr, ts_arg: OptInt, vts: &[Colnr]) -> i32 {
    let ts = if ts_arg == 0 { 8 } else { ts_arg };
    let mut tabcol: Colnr = 0;

    if vts.is_empty() {
        return (ts - (i64::from(col) % ts)) as i32;
    }

    for &width in vts {
        tabcol += width;
        if tabcol > col {
            return tabcol - col;
        }
    }
    let last = *vts.last().unwrap();
    last - ((col - tabcol) % last)
}

/// Find the size of the tab that covers a particular column (`tabstop_at`).
pub fn tabstop_at(col: Colnr, ts: OptInt, vts: &[Colnr], left: bool) -> i32 {
    if vts.is_empty() {
        return ts as i32;
    }

    let mut tabcol: Colnr = 0;
    for (idx, &width) in vts.iter().enumerate() {
        tabcol += width;
        if tabcol > col {
            return if left && idx == 0 {
                col
            } else {
                vts[idx - usize::from(left)]
            };
        }
    }
    *vts.last().unwrap()
}

/// Find the column on which a tab starts (`tabstop_start`).
pub fn tabstop_start(col: Colnr, ts: i32, vts: &[Colnr]) -> Colnr {
    let mut tabcol: Colnr = 0;

    if vts.is_empty() {
        return col - col % ts;
    }

    for &cur in vts {
        tabcol += cur;
        if tabcol > col {
            return tabcol - cur;
        }
    }

    let last = *vts.last().unwrap();
    let excess = tabcol % last;
    col - (col - excess) % last
}

/// Find the number of tabs and spaces necessary to get from one column to another (`tabstop_fromto`).
pub fn tabstop_fromto(
    start_col: Colnr,
    end_col: Colnr,
    ts_arg: i32,
    vts: &[Colnr],
    ntabs: &mut i32,
    nspcs: &mut i32,
) {
    let mut spaces: i32 = end_col - start_col;
    let mut tabcol: Colnr = 0;
    let mut padding: i32 = 0;
    let ts = if ts_arg == 0 {
        curbuf().b_p_ts.get() as i32
    } else {
        ts_arg
    };
    debug_assert!(ts != 0);

    if vts.is_empty() {
        let mut tabs: i32 = 0;
        let initspc = ts - (start_col % ts);
        if spaces >= initspc {
            spaces -= initspc;
            tabs += 1;
        }
        tabs += spaces / ts;
        spaces -= (spaces / ts) * ts;

        *ntabs = tabs;
        *nspcs = spaces;
        return;
    }

    let tabcount = vts.len();
    let mut t: usize = 0;
    while t < tabcount {
        tabcol += vts[t];
        if tabcol > start_col {
            padding = tabcol - start_col;
            break;
        }
        t += 1;
    }
    if t >= tabcount {
        let last = *vts.last().unwrap();
        padding = last - ((start_col - tabcol) % last);
    }

    if spaces < padding {
        *ntabs = 0;
        *nspcs = spaces;
        return;
    }

    *ntabs = 1;
    spaces -= padding;

    while spaces != 0 && {
        t += 1;
        t < tabcount
    } {
        padding = vts[t];
        if spaces < padding {
            *nspcs = spaces;
            return;
        }
        *ntabs += 1;
        spaces -= padding;
    }

    let last = *vts.last().unwrap();
    *ntabs += spaces / last;
    *nspcs = spaces % last;
}

/// Return a count of the number of tabstops (`tabstop_count`).
#[inline]
pub fn tabstop_count(ts: &[Colnr]) -> i32 {
    ts.len() as i32
}

/// Return the first tabstop, or 8 if there are no tabstops defined (`tabstop_first`).
#[inline]
pub fn tabstop_first(ts: &[Colnr]) -> i32 {
    ts.first().copied().unwrap_or(8)
}

/// Return the effective shiftwidth value for current buffer (`get_sw_value`).
pub fn get_sw_value(buf: &FileBuf) -> i32 {
    get_sw_value_col(buf, 0, false)
}

fn get_sw_value_pos(buf: &FileBuf, pos: &CursorPos, left: bool) -> i32 {
    let save_cursor = curwin().w_cursor.get();
    curwin().w_cursor.set(*pos);
    let sw_value = get_sw_value_col(buf, get_nolist_virtcol(), left);
    curwin().w_cursor.set(save_cursor);
    sw_value
}

/// Return the effective shiftwidth value using the first non-blank in the current line (`get_sw_value_indent`).
pub fn get_sw_value_indent(buf: &FileBuf, left: bool) -> i32 {
    let mut pos = curwin().w_cursor.get();
    pos.col = getwhitecols_curline() as Colnr;
    get_sw_value_pos(buf, &pos, left)
}

/// Return the effective shiftwidth value using virtual column `col` (`get_sw_value_col`).
pub fn get_sw_value_col(buf: &FileBuf, col: Colnr, left: bool) -> i32 {
    if buf.b_p_sw.get() != 0 {
        buf.b_p_sw.get() as i32
    } else {
        tabstop_at(col, buf.b_p_ts.get(), &buf.vts_array(), left)
    }
}

/// Return the effective softtabstop value for the current buffer (`get_sts_value`).
pub fn get_sts_value() -> i32 {
    if curbuf().b_p_sts.get() < 0 {
        get_sw_value(&curbuf())
    } else {
        curbuf().b_p_sts.get() as i32
    }
}

/// Count the size (in window cells) of the indent in the current line (`get_indent`).
pub fn get_indent() -> i32 {
    let curbuf = curbuf();
    let lnum = curwin().w_cursor.get().lnum;
    crate::memline::with_ml_buf_line(&curbuf, lnum, |line| {
        indent_size_ts(line, curbuf.b_p_ts.get(), &curbuf.vts_array())
    })
}

/// Count the size (in window cells) of the indent in line `lnum` (`get_indent_lnum`).
pub fn get_indent_lnum(lnum: Linenr) -> i32 {
    let curbuf = curbuf();
    crate::memline::with_ml_buf_line(&curbuf, lnum, |line| {
        indent_size_ts(line, curbuf.b_p_ts.get(), &curbuf.vts_array())
    })
}

/// Count the size (in window cells) of the indent in line `lnum` of buffer `buf` (`get_indent_buf`).
pub fn get_indent_buf(buf: &FileBuf, lnum: Linenr) -> i32 {
    crate::memline::with_ml_buf_line(buf, lnum, |line| {
        indent_size_ts(line, buf.b_p_ts.get(), &buf.vts_array())
    })
}

/// Compute the size of the indent (in window cells) in line `ptr`, without tabstops (`indent_size_no_ts`).
pub fn indent_size_no_ts(ptr: &[u8]) -> i32 {
    let tab_size = opt_vars().dy_escape_width.get();
    let mut vcol: i32 = 0;
    for &c in ptr {
        if c == b' ' {
            vcol += 1;
        } else if c == TAB {
            vcol += tab_size;
        } else {
            break;
        }
    }
    vcol
}

/// Compute the size of the indent (in window cells) in line `ptr`, using tabstops (`indent_size_ts`).
pub fn indent_size_ts(mut ptr: &[u8], ts: OptInt, vts: &[Colnr]) -> i32 {
    debug_assert!(char2cells(b' ' as i32) == 1);

    let mut vcol: i32 = 0;
    let tabstop_width: i32;
    let mut next_tab_vcol: i32;

    if let Some((&last_tabstop, init_tabstops)) = vts.split_last() {
        for &cur_tabstop in init_tabstops {
            let mut cur_vcol = vcol;
            vcol += cur_tabstop;
            debug_assert!(cur_vcol < vcol);

            loop {
                let c = ptr.first().copied().unwrap_or(0);
                if !ptr.is_empty() {
                    ptr = &ptr[1..];
                }
                if c == b' ' {
                    cur_vcol += 1;
                } else if c == TAB {
                    break;
                } else {
                    return cur_vcol;
                }
                if cur_vcol == vcol {
                    break;
                }
            }
        }

        tabstop_width = last_tabstop;
        next_tab_vcol = vcol + tabstop_width;
    } else {
        tabstop_width = (if ts == 0 { 8 } else { ts }) as i32;
        next_tab_vcol = tabstop_width;
    }

    debug_assert!(tabstop_width != 0);
    loop {
        let c = ptr.first().copied().unwrap_or(0);
        if !ptr.is_empty() {
            ptr = &ptr[1..];
        }
        if c == b' ' {
            vcol += 1;
            if vcol == next_tab_vcol {
                next_tab_vcol += tabstop_width;
            }
        } else if c == TAB {
            vcol = next_tab_vcol;
            next_tab_vcol += tabstop_width;
        } else {
            return vcol;
        }
    }
}

/// Set the indent of the current line (`set_indent`).
pub fn set_indent(size: i32, flags: i32) -> bool {
    let mut doit = false;
    let mut ind_done: i32 = 0;
    let mut tab_pad: i32;
    let mut retval = false;
    let mut orig_char_len: i32 = -1;

    let mut todo = size;
    let mut ind_len: i32 = 0;
    let oldline_cstr = get_cursor_line_ptr();
    let oldline_with_nul = oldline_cstr.to_bytes_with_nul();
    let oldline_bytes = &oldline_with_nul[..oldline_with_nul.len() - 1];
    let mut p_idx = 0usize;
    let mut p_off: usize;
    let mut line_len = get_cursor_line_len() + 1;

    if !curbuf().b_p_et.get() || ((flags & SIN_INSERT) == 0 && curbuf().b_p_pi.get()) {
        let mut ind_col: i32 = 0;
        if (flags & SIN_INSERT) == 0 && curbuf().b_p_pi.get() {
            ind_done = 0;

            while todo > 0
                && oldline_bytes
                    .get(p_idx)
                    .is_some_and(|&b| ascii_iswhite(b as i32))
            {
                if oldline_bytes[p_idx] == TAB {
                    tab_pad =
                        tabstop_padding(ind_done, curbuf().b_p_ts.get(), &curbuf().vts_array());
                    if todo < tab_pad {
                        break;
                    }
                    todo -= tab_pad;
                    ind_len += 1;
                    ind_done += tab_pad;
                } else {
                    todo -= 1;
                    ind_len += 1;
                    ind_done += 1;
                }
                p_idx += 1;
            }

            ind_col = ind_done;
            if curbuf().b_p_et.get() {
                orig_char_len = ind_len;
            }
            tab_pad = tabstop_padding(ind_done, curbuf().b_p_ts.get(), &curbuf().vts_array());
            if todo >= tab_pad && orig_char_len == -1 {
                doit = true;
                todo -= tab_pad;
                ind_len += 1;
                ind_col += tab_pad;
            }
        }

        loop {
            tab_pad = tabstop_padding(ind_col, curbuf().b_p_ts.get(), &curbuf().vts_array());
            if todo < tab_pad {
                break;
            }
            if oldline_bytes.get(p_idx) != Some(&TAB) {
                doit = true;
            } else {
                p_idx += 1;
            }
            todo -= tab_pad;
            ind_len += 1;
            ind_col += tab_pad;
        }
    }

    while todo > 0 {
        if oldline_bytes.get(p_idx) != Some(&b' ') {
            doit = true;
        } else {
            p_idx += 1;
        }
        todo -= 1;
        ind_len += 1;
    }

    p_off = p_idx;
    if !doit
        && !oldline_bytes
            .get(p_idx)
            .is_some_and(|&b| ascii_iswhite(b as i32))
        && (flags & SIN_INSERT) == 0
    {
        return false;
    }

    if (flags & SIN_INSERT) != 0 {
        p_off = 0;
    } else {
        p_off += crate::charset::skipwhite_len(&oldline_bytes[p_off..]);
        line_len -= p_off as i32;
    }

    let mut skipcols: i32 = 0;
    let mut newline_vec: Vec<u8>;
    let mut s_idx: usize = 0;
    if orig_char_len != -1 {
        let newline_size = orig_char_len
            .checked_add(size)
            .and_then(|v| v.checked_sub(ind_done))
            .and_then(|v| v.checked_add(line_len))
            .expect("newline_size overflow");
        debug_assert!(newline_size >= 0);
        newline_vec = vec![0u8; newline_size as usize];
        todo = size - ind_done;

        ind_len = orig_char_len + todo;
        p_off = 0;
        skipcols = orig_char_len;
        let orig_usize = orig_char_len as usize;
        newline_vec[..orig_usize].copy_from_slice(&oldline_with_nul[..orig_usize]);
        s_idx = orig_usize;
        p_off += orig_usize;

        while oldline_bytes.get(p_off).copied().is_some_and(ascii_iswhite) {
            p_off += 1;
        }
    } else {
        todo = size;
        debug_assert!(ind_len + line_len >= 0);
        let newline_size = (ind_len as usize)
            .checked_add(line_len as usize)
            .expect("newline_size overflow");
        newline_vec = vec![0u8; newline_size];
    }

    if !curbuf().b_p_et.get() {
        if (flags & SIN_INSERT) == 0 && curbuf().b_p_pi.get() {
            p_off = 0;
            ind_done = 0;

            while todo > 0 && oldline_bytes.get(p_off).copied().is_some_and(ascii_iswhite) {
                if oldline_bytes[p_off] == TAB {
                    tab_pad =
                        tabstop_padding(ind_done, curbuf().b_p_ts.get(), &curbuf().vts_array());
                    if todo < tab_pad {
                        break;
                    }
                    todo -= tab_pad;
                    ind_done += tab_pad;
                } else {
                    todo -= 1;
                    ind_done += 1;
                }
                newline_vec[s_idx] = oldline_bytes[p_off];
                s_idx += 1;
                p_off += 1;
                skipcols += 1;
            }

            tab_pad = tabstop_padding(ind_done, curbuf().b_p_ts.get(), &curbuf().vts_array());
            if todo >= tab_pad {
                newline_vec[s_idx] = TAB;
                s_idx += 1;
                todo -= tab_pad;
                ind_done += tab_pad;
            }
            p_off += crate::charset::skipwhite_len(&oldline_bytes[p_off..]);
        }

        loop {
            tab_pad = tabstop_padding(ind_done, curbuf().b_p_ts.get(), &curbuf().vts_array());
            if todo < tab_pad {
                break;
            }
            newline_vec[s_idx] = TAB;
            s_idx += 1;
            todo -= tab_pad;
            ind_done += tab_pad;
        }
    }

    if todo > 0 {
        let todo_usize = todo as usize;
        newline_vec[s_idx..s_idx + todo_usize].fill(b' ');
        s_idx += todo_usize;
    }
    let line_usize = line_len as usize;
    newline_vec[s_idx..s_idx + line_usize]
        .copy_from_slice(&oldline_with_nul[p_off..p_off + line_usize]);

    if (flags & SIN_UNDO) == 0 || u_savesub(curwin().w_cursor.get().lnum) {
        let old_offset = p_off as Colnr;
        let new_offset = s_idx as Colnr;

        ml_replace(
            curwin().w_cursor.get().lnum,
            crate::memory::bytes_until_nul(&newline_vec),
            true,
        );
        if (flags & SIN_NOMARK) == 0 {
            extmark_splice_cols(
                &curbuf(),
                curwin().w_cursor.get().lnum - 1,
                skipcols,
                old_offset - skipcols,
                new_offset - skipcols,
                K_EXTMARK_UNDO,
            );
        }

        if (flags & SIN_CHANGED) != 0 {
            changed_bytes(curwin().w_cursor.get().lnum, 0);
        }

        if edit_state().saved_cursor.get().lnum == curwin().w_cursor.get().lnum {
            if edit_state().saved_cursor.get().col >= old_offset {
                {
                    let mut v = edit_state().saved_cursor.get();
                    v.col += ind_len - old_offset;
                    edit_state().saved_cursor.set(v);
                }
            } else if edit_state().saved_cursor.get().col >= new_offset {
                {
                    let mut v = edit_state().saved_cursor.get();
                    v.col = new_offset;
                    edit_state().saved_cursor.set(v);
                }
            }
        }
        retval = true;
    }
    drop(newline_vec);
    curwin().w_cursor.set_col(ind_len);
    retval
}

/// Return the indent of the current line after a number (`get_number_indent`).
pub fn get_number_indent(lnum: Linenr) -> i32 {
    if lnum > curbuf().b_ml.ml_line_count.get() {
        return -1;
    }

    let mut pos = CursorPos {
        lnum: 0,
        col: 0,
        coladd: 0,
    };
    let mut lead_len: i32 = 0;

    if (edit_state().state_global.get() & MODE_INSERT) != 0 || has_format_option(K_FO_QCOMS) {
        let curbuf = curbuf();
        lead_len = crate::memline::with_ml_buf_line(&curbuf, lnum, |line| {
            get_leader_len(line, None, false, true)
        });
    }

    let mut regmatch = Regmatch::new();
    regmatch.set_prog(vim_regcomp(&curbuf().b_p_flp.as_bytes(), RE_MAGIC));

    if !regmatch.regprog.is_null() {
        regmatch.rm_ic = false;
        let line = crate::memline::ml_get_slice(lnum);
        if vim_regexec(
            &mut regmatch,
            line.get(lead_len as usize..).unwrap_or(&[]),
            0,
        ) {
            pos.lnum = lnum;
            // The match ran on the line after its leader.
            pos.col = (lead_len as usize + regmatch.match_end()) as Colnr;
            pos.coladd = 0;
        }
        regmatch.free_prog();
    }

    if pos.lnum == 0
        || crate::memline::with_ml_buf_line(&curbuf(), pos.lnum, |line| {
            line.get(pos.col.max(0) as usize..)
                .unwrap_or(&[])
                .is_empty()
        })
    {
        return -1;
    }
    let mut col: Colnr = 0;
    getvcol(&curwin(), &mut pos, Some(&mut col), None, None, 0);
    col as i32
}

/// Check `briopt` as `'breakindentopt'` and update the members of `wp` (`briopt_check`).
pub fn briopt_check(wp: Option<&WinInfoInfo>) {
    if wp.is_none() {
        return;
    }
    let vr: &OptKeyDictBriopt = &opt_keyset(
        &wp.unwrap().w_onebuf_opt.wo_briopt.as_bytes(),
        K_OPT_BREAKINDENTOPT,
    );
    wp.unwrap()
        .w_briopt_shift
        .set(if has_briopt_key(vr, KEYSET_OPTIDX_BRIOPT_SHIFT) {
            vr.shift as i32
        } else {
            0
        });
    wp.unwrap()
        .w_briopt_min
        .set(if has_briopt_key(vr, KEYSET_OPTIDX_BRIOPT_MIN) {
            vr.min as i32
        } else {
            20
        });
    wp.unwrap()
        .w_briopt_sbr
        .set(has_briopt_key(vr, KEYSET_OPTIDX_BRIOPT_SBR));
    wp.unwrap()
        .w_briopt_list
        .set(if has_briopt_key(vr, KEYSET_OPTIDX_BRIOPT_LIST) {
            vr.list as i32
        } else {
            0
        });
    wp.unwrap()
        .w_briopt_vcol
        .set(if has_briopt_key(vr, KEYSET_OPTIDX_BRIOPT_COLUMN) {
            vr.column as i32
        } else {
            0
        });
}

/// Return appropriate space number for breakindent (`get_breakindent_win`).
pub fn get_breakindent_win(wp: &WinInfoInfo, line: &[u8]) -> i32 {
    let off2 = win_col_off2(wp);
    let eff_wwidth = wp.w_view_width.get() - win_col_off(wp) + off2;

    let mut bri = if wp.w_briopt_vcol.get() != 0 {
        INDENT_STATE.with_borrow_mut(|st| {
            st.prev_list = 0;
            st.prev_listopt = wp.w_briopt_list.get();
        });
        wp.w_briopt_vcol.get()
    } else if wp.w_briopt_list.get() == 0 {
        let indent = if !matches!(line.first(), Some(b' ' | b'\t')) {
            0
        } else if wp.w_onebuf_opt.wo_list.get() && wp.w_p_lcs_chars.tab1.get() == 0 {
            indent_size_no_ts(line)
        } else {
            wp.with_buf(|buf| indent_size_ts(line, buf.b_p_ts.get(), &buf.vts_array()))
        };
        indent + wp.w_briopt_shift.get()
    } else {
        let no_ts = wp.w_onebuf_opt.wo_list.get() && wp.w_p_lcs_chars.tab1.get() == 0;
        let (buf_fnum, buf_p_ts, buf_tick, flp_val) = wp.with_buf(|buf| {
            (
                buf.b_fnum.get(),
                buf.b_p_ts.get(),
                buf_get_changedtick(buf),
                get_flp_value(buf),
            )
        });
        let line_bytes = crate::memory::bytes_until_nul(line);
        let need_recalc = INDENT_STATE.with_borrow(|st| {
            st.prev_fnum != buf_fnum
                || st.prev_ts != buf_p_ts
                || wp.with_buf(|buf| st.prev_vts.as_slice() != &*buf.vts_array())
                || st.prev_tick != buf_tick
                || st.prev_listopt != wp.w_briopt_list.get()
                || st.prev_no_ts != no_ts
                || st.prev_dy_uhex != (opt_vars().dy_flags.get() & K_OPT_DY_FLAG_UHEX)
                || st.prev_flp.as_deref() != Some(&flp_val)
                || st
                    .prev_line
                    .as_deref()
                    .is_none_or(|c| c.to_bytes() != line_bytes)
        });
        if need_recalc {
            let new_line = std::ffi::CString::new(line_bytes).unwrap_or_default();
            let new_indent = if no_ts {
                indent_size_no_ts(line_bytes)
            } else {
                wp.with_buf(|buf| indent_size_ts(line_bytes, buf_p_ts, &buf.vts_array()))
            };
            let new_flp = flp_val.to_owned();
            INDENT_STATE.with_borrow_mut(|st| {
                st.prev_fnum = buf_fnum;
                st.prev_line = Some(new_line.clone());
                st.prev_ts = buf_p_ts;
                wp.with_buf(|buf| {
                    st.prev_vts.clear();
                    st.prev_vts.extend_from_slice(&buf.vts_array());
                });
                st.prev_indent = new_indent;
                st.prev_tick = buf_tick;
                st.prev_listopt = wp.w_briopt_list.get();
                st.prev_list = 0;
                st.prev_no_ts = no_ts;
                st.prev_dy_uhex = opt_vars().dy_flags.get() & K_OPT_DY_FLAG_UHEX;
                st.prev_flp = Some(new_flp.clone());
            });

            let mut regmatch = Regmatch::new();
            regmatch.set_prog(vim_regcomp(
                new_flp.as_bytes(),
                RE_MAGIC + RE_STRING + RE_AUTO + RE_STRICT,
            ));
            if !regmatch.regprog.is_null() {
                regmatch.rm_ic = false;
                if vim_regexec(&mut regmatch, new_line.to_bytes(), 0) {
                    if wp.w_briopt_list.get() > 0 {
                        INDENT_STATE.with_borrow_mut(|st| st.prev_list += wp.w_briopt_list.get());
                    } else {
                        let mut span = regmatch.matched_text(new_line.to_bytes());
                        let mut indent: i32 = 0;
                        while !span.is_empty() {
                            indent += win_chartabsize(wp, span, indent);
                            let step = crate::mbyte::utfc_slice2len(span);
                            span = &span[step.min(span.len())..];
                        }
                        INDENT_STATE.with_borrow_mut(|st| st.prev_indent = indent);
                    }
                }
                regmatch.free_prog();
            }
        }
        INDENT_STATE.with_borrow(|st| {
            st.prev_indent
                + wp.w_briopt_shift.get()
                + if wp.w_briopt_list.get() > 0 {
                    st.prev_list
                } else {
                    0
                }
        })
    };

    bri += off2;

    if wp.w_briopt_sbr.get() {
        bri -= mb_string2cells(get_showbreak_value(wp).as_bytes());
    }

    if bri < 0 {
        bri = 0;
    } else if bri > eff_wwidth - wp.w_briopt_min.get() {
        bri = (eff_wwidth - wp.w_briopt_min.get()).max(0);
    }

    bri
}

/// Return true if the cursor is before (or on, when `extra == 0`) the first non-blank in the line (`inindent`).
pub fn inindent(extra: i32) -> bool {
    let line_slice = crate::cursor::get_cursor_line_slice();
    let col = (line_slice.len() - crate::charset::skipwhite_slice(&line_slice).len()) as Colnr;
    col >= curwin().w_cursor.get().col + extra
}

/// Handle reindenting a block of lines (`op_reindent`).
pub fn op_reindent(oap: &mut Oparg, how: Indenter) {
    let mut i: i32 = 0;
    let mut first_changed: Linenr = 0;
    let mut last_changed: Linenr = 0;
    let start_lnum = curwin().w_cursor.get().lnum;

    if !modifiable(&curbuf()) {
        emsg(gettext(E_MODIFIABLE));
        return;
    }

    if u_savecommon(
        &curbuf(),
        start_lnum - 1,
        start_lnum + oap.line_count,
        start_lnum + oap.line_count,
        false,
    ) {
        i = oap.line_count - 1;
        while i >= 0 && !input_state().got_int.get() {
            if i > 1
                && (i % 50 == 0 || i == oap.line_count - 1)
                && i64::from(oap.line_count) > opt_vars().p_report.get()
            {
                let fmt_ptr = gettext(c"%ld lines to indent... ");
                let fmt_str = fmt_ptr.to_string_lossy();
                let msg_str = fmt_str.replacen("%ld", &i.to_string(), 1);
                let bytes = msg_str.as_bytes();
                let copy_len = bytes.len().min(IOSIZE - 1);
                let mut iob = [0u8; IOSIZE];
                iob[..copy_len].copy_from_slice(&bytes[..copy_len]);
                iob[copy_len] = 0;

                let save_lnum = curwin().w_cursor.get().lnum;
                curwin().w_cursor.set_lnum(start_lnum);
                msg_progress(
                    Some(&mut iob),
                    c"nvim.indent",
                    c"running",
                    -1,
                    0,
                    true,
                    false,
                    false,
                );
                curwin().w_cursor.set_lnum(save_lnum);
            }

            if i != oap.line_count - 1
                || oap.line_count == 1
                || !std::ptr::fn_addr_eq(how, get_lisp_indent as Indenter)
            {
                let cur_line = crate::cursor::get_cursor_line_slice();
                let rem = crate::charset::skipwhite_slice(&cur_line);
                let amount = if rem.is_empty() { 0 } else { how() };
                if amount >= 0 && set_indent(amount, 0) {
                    if first_changed == 0 {
                        first_changed = curwin().w_cursor.get().lnum;
                    }
                    last_changed = curwin().w_cursor.get().lnum;
                }
            }
            curwin().w_cursor.add_lnum(1);
            curwin().w_cursor.set_col(0);
            i -= 1;
        }
    }

    curwin().w_cursor.set_lnum(start_lnum);
    beginline(BL_SOL | BL_FIX);

    if last_changed != 0 {
        changed_lines(
            &curbuf(),
            first_changed,
            0,
            if oap.is_visual {
                start_lnum + oap.line_count
            } else {
                last_changed + 1
            },
            0,
            true,
        );
    } else if oap.is_visual {
        redraw_curbuf_later(UPD_INVERTED);
    }

    if i64::from(oap.line_count) > opt_vars().p_report.get() {
        i = oap.line_count - (i + 1);
        let fmt_ptr = ngettext(c"%ld line indented ", c"%ld lines indented ", i as u64);
        let fmt_str = fmt_ptr.to_string_lossy();
        let msg_str = fmt_str.replacen("%ld", &i.to_string(), 1);
        let bytes = msg_str.as_bytes();
        let copy_len = bytes.len().min(IOSIZE - 1);
        let mut iob = [0u8; IOSIZE];
        iob[..copy_len].copy_from_slice(&bytes[..copy_len]);
        iob[copy_len] = 0;
        msg_progress(
            Some(&mut iob),
            c"nvim.indent",
            c"success",
            -1,
            0,
            true,
            false,
            false,
        );
    }
    if (cmdline_state().cmod_flags() & CMOD_LOCKMARKS) == 0 {
        curbuf().b_op_start.set(oap.start);
        curbuf().b_op_end.set(oap.end);
    }
}

/// Return true if lines starting with `#` should be left aligned (`preprocs_left`).
pub fn preprocs_left() -> bool {
    (curbuf().b_p_si.get() && !curbuf().b_p_cin.get())
        || (curbuf().b_p_cin.get()
            && in_cinkeys(b'#' as i32, b' ' as i32, true)
            && curbuf().b_ind_hash_comment.get() == 0)
}

/// Return true if the conditions are OK for smart indenting (`may_do_si`).
pub fn may_do_si() -> bool {
    curbuf().b_p_si.get()
        && !curbuf().b_p_cin.get()
        && curbuf().b_p_inde.cb_type() == K_CALLBACK_NONE_CONST
        && !opt_vars().p_paste.get()
}

/// Try to do some very smart auto-indenting (`ins_try_si`).
pub fn ins_try_si(c: i32) {
    if ((edit_state().ins_global.did_si.get() || edit_state().ins_global.can_si_back.get())
        && c == b'{' as i32)
        || (edit_state().ins_global.can_si.get() && c == b'}' as i32 && inindent(0))
    {
        let pos = if c == b'}' as i32 {
            findmatch(None, b'{' as i32)
        } else {
            None
        };
        if let Some(pos) = pos {
            let old_pos = curwin().w_cursor.get();
            let ptr_bytes = crate::memline::ml_get_slice(pos.lnum);
            let mut i = pos.col;
            if i > 0 {
                while {
                    i -= 1;
                    i > 0 && ptr_bytes.get(i as usize).is_some_and(|&b| ascii_iswhite(b))
                } {}
            }
            curwin().w_cursor.set_lnum(pos.lnum);
            curwin().w_cursor.set_col(i);
            if ptr_bytes.get(i as usize) == Some(&b')')
                && let Some(p2) = findmatch(None, b'(' as i32)
            {
                curwin().w_cursor.set(p2);
            }
            let ind = get_indent();
            curwin().w_cursor.set(old_pos);
            if (edit_state().state_global.get() & VREPLACE_FLAG) != 0 {
                change_indent(INDENT_SET, ind, 0, true);
            } else {
                set_indent(ind, SIN_CHANGED);
            }
        } else if curwin().w_cursor.get().col > 0 {
            let mut temp = true;
            if c == b'{' as i32
                && edit_state().ins_global.can_si_back.get()
                && curwin().w_cursor.get().lnum > 1
            {
                let old_pos = curwin().w_cursor.get();
                let i = get_indent();
                while curwin().w_cursor.get().lnum > 1 {
                    curwin().w_cursor.sub_lnum(1);
                    let cur_line = crate::memline::ml_get_slice(curwin().w_cursor.get().lnum);
                    let rem = crate::charset::skipwhite_slice(&cur_line);
                    if !rem.is_empty() && rem[0] != b'#' {
                        break;
                    }
                }
                if get_indent() >= i {
                    temp = false;
                }
                curwin().w_cursor.set(old_pos);
            }
            if temp {
                shift_line(true, false, 1, 1);
            }
        }
    }

    if curwin().w_cursor.get().col > 0
        && edit_state().ins_global.can_si.get()
        && c == b'#' as i32
        && inindent(0)
    {
        edit_state().old_indent.set(get_indent());
        set_indent(0, SIN_CHANGED);
    }

    let ai_col = edit_state()
        .ins_global
        .ai_col
        .get()
        .min(curwin().w_cursor.get().col);
    edit_state().ins_global.ai_col.set(ai_col);
}

/// Insert an indent (for `<Tab>` or `CTRL-T`) or delete an indent (for `CTRL-D`) (`change_indent`).
pub fn change_indent(type_: i32, amount: i32, round: i32, call_changed_bytes: bool) {
    let mut orig_col: Colnr = 0;
    let mut orig_line: Vec<u8> = Vec::new();

    if (edit_state().state_global.get() & VREPLACE_FLAG) != 0 {
        orig_line = get_cursor_line_slice().to_vec();
        orig_line.push(0);
        orig_col = curwin().w_cursor.get().col;
    }

    let save_p_list = curwin().w_onebuf_opt.wo_list.get();
    curwin().w_onebuf_opt.wo_list.set(false);
    let vc = curwin().w_cursor.update_mut(getvcol_nolist);
    let mut vcol: i32 = vc;

    let mut start_col: i32 = curwin().w_cursor.get().col;

    let mut new_cursor_col: i32 = curwin().w_cursor.get().col;
    beginline(BL_WHITE);
    new_cursor_col -= curwin().w_cursor.get().col;

    let mut insstart_less: i32 = curwin().w_cursor.get().col;

    if new_cursor_col < 0 {
        vcol = get_indent() - vcol;
    }

    if new_cursor_col > 0 {
        start_col = -1;
    }

    if type_ == INDENT_SET {
        set_indent(amount, if call_changed_bytes { SIN_CHANGED } else { 0 });
    } else {
        let save_state = edit_state().state_global.get();
        if (edit_state().state_global.get() & VREPLACE_FLAG) != 0 {
            edit_state().state_global.set(MODE_INSERT);
        }
        shift_line(
            type_ == INDENT_DEC,
            round != 0,
            1,
            i32::from(call_changed_bytes),
        );
        edit_state().state_global.set(save_state);
    }
    insstart_less -= curwin().w_cursor.get().col;

    if new_cursor_col >= 0 {
        if new_cursor_col == 0 {
            insstart_less = MAXCOL;
        }
        new_cursor_col += curwin().w_cursor.get().col;
    } else if (edit_state().state_global.get() & MODE_INSERT) == 0 {
        new_cursor_col = curwin().w_cursor.get().col;
    } else {
        vcol = get_indent() - vcol;
        let end_vcol: Colnr = vcol.max(0);
        curwin().w_virtcol.set(end_vcol);

        new_cursor_col = 0;
        let line_cstr = get_cursor_line_ptr();
        vcol = 0;
        if !line_cstr.to_bytes().is_empty() {
            let wp = curwin();
            let mut csarg = CharsizeArg::new();
            let cstype: CSType = init_charsize_arg(&mut csarg, &wp, 0, &line_cstr);
            let line_bytes = line_cstr.to_bytes();
            let mut ci: StrCharInfo = utf_slice2_str_char_info(line_bytes);
            loop {
                let cli: ClusterInfo = utf_cluster_info(ci);
                let next_vcol = vcol
                    + win_charsize(cstype, vcol, ci.cstr(), ci.chr.value, &mut csarg, cli.cells)
                        .width;
                if next_vcol > end_vcol {
                    break;
                }
                vcol = next_vcol;
                ci = cli.next;
                if ci.is_empty() {
                    break;
                }
            }
            new_cursor_col = ci.offset_from(line_bytes) as i32;
        }

        if vcol != curwin().w_virtcol.get() {
            curwin().w_cursor.set_col(new_cursor_col);
            let ptrlen = (curwin().w_virtcol.get() - vcol) as usize;
            let mut ptr_vec = vec![b' '; ptrlen + 1];
            ptr_vec[ptrlen] = 0;
            new_cursor_col += ptrlen as i32;
            ins_str(&ptr_vec, ptrlen);
        }

        insstart_less = MAXCOL;
    }

    curwin().w_onebuf_opt.wo_list.set(save_p_list);
    curwin().w_cursor.set_col(new_cursor_col.max(0));
    curwin().w_set_curswant.set(true);
    changed_cline_bef_curs(&curwin());

    if (edit_state().state_global.get() & MODE_INSERT) != 0 {
        if curwin().w_cursor.get().lnum == edit_state().ins_global.start.get().lnum
            && edit_state().ins_global.start.get().col != 0
        {
            if edit_state().ins_global.start.get().col <= insstart_less {
                edit_state().ins_global.start.set_col(0);
            } else {
                edit_state().ins_global.start.sub_col(insstart_less);
            }
        }
        if edit_state().ins_global.ai_col.get() <= insstart_less {
            edit_state().ins_global.ai_col.set(0);
        } else {
            edit_state()
                .ins_global
                .ai_col
                .set(edit_state().ins_global.ai_col.get() - (insstart_less));
        }
    }

    if replace_normal(edit_state().state_global.get()) && start_col >= 0 {
        while start_col > curwin().w_cursor.get().col {
            replace_join(0);
            start_col -= 1;
        }
        while start_col < curwin().w_cursor.get().col {
            replace_push_nul();
            start_col += 1;
        }
    }

    if (edit_state().state_global.get() & VREPLACE_FLAG) != 0 {
        let new_col = curwin().w_cursor.get().col;
        let mut new_line = get_cursor_line_slice()[..new_col as usize].to_vec();
        new_line.push(0);

        ml_replace(
            curwin().w_cursor.get().lnum,
            crate::memory::bytes_until_nul(&orig_line),
            true,
        );
        curwin().w_cursor.set_col(orig_col);

        workspace_state()
            .curbuf_splice_pending
            .set(workspace_state().curbuf_splice_pending.get() + (1));

        backspace_until_column(0);
        ins_bytes(&new_line);

        workspace_state()
            .curbuf_splice_pending
            .set(workspace_state().curbuf_splice_pending.get() - (1));

        let delta = orig_col - new_col;
        extmark_splice_cols(
            &curbuf(),
            curwin().w_cursor.get().lnum - 1,
            new_col,
            if delta < 0 { -delta } else { 0 },
            if delta > 0 { delta } else { 0 },
            K_EXTMARK_UNDO,
        );
    }
}

/// Copy the indent from `src` to the current line (and fill to `size`) (`copy_indent`).
pub fn copy_indent(size: i32, src: &[u8]) -> bool {
    let mut line_vec: Vec<u8> = Vec::new();
    let mut todo = size;
    let mut ind_done: i32 = 0;
    let mut ind_col: i32 = 0;
    let mut tab_pad: i32;

    for &b in src {
        if b == 0 || todo <= 0 || !ascii_iswhite(i32::from(b)) {
            break;
        }
        if b == TAB {
            tab_pad = tabstop_padding(ind_done, curbuf().b_p_ts.get(), &curbuf().vts_array());
            if todo < tab_pad {
                break;
            }
            todo -= tab_pad;
            ind_done += tab_pad;
            ind_col += tab_pad;
        } else {
            todo -= 1;
            ind_done += 1;
            ind_col += 1;
        }
        line_vec.push(b);
    }

    tab_pad = tabstop_padding(ind_done, curbuf().b_p_ts.get(), &curbuf().vts_array());
    if todo >= tab_pad && !curbuf().b_p_et.get() {
        todo -= tab_pad;
        ind_col += tab_pad;
        line_vec.push(TAB);
    }

    if !curbuf().b_p_et.get() {
        loop {
            tab_pad = tabstop_padding(ind_col, curbuf().b_p_ts.get(), &curbuf().vts_array());
            if todo < tab_pad {
                break;
            }
            todo -= tab_pad;
            ind_col += tab_pad;
            line_vec.push(TAB);
        }
    }

    if todo > 0 {
        line_vec.resize(line_vec.len() + todo as usize, b' ');
    }

    let ind_len = line_vec.len() as i32;
    line_vec.extend_from_slice(&crate::cursor::get_cursor_line_slice());
    line_vec.push(0);

    ml_replace(
        curwin().w_cursor.get().lnum,
        crate::memory::bytes_until_nul(&line_vec),
        true,
    );
    drop(line_vec);
    curwin().w_cursor.set_col(ind_len);
    true
}

fn emsg_text_too_long() {
    emsg(gettext(E_RESULTING_TEXT_TOO_LONG));
    if exc_state().trylevel.get() == 0 {
        input_state().got_int.set(true);
    }
}

/// `:retab` (`ex_retab`).
pub fn ex_retab(eap: &mut Exarg) {
    let mut new_vts_array: Vec<Colnr> = Vec::new();

    let mut first_line: Linenr = 0;
    let mut last_line: Linenr = 0;
    let mut is_indent_only = false;

    let mut arg_bytes = eap.arg.as_bytes();
    if arg_bytes.starts_with(b"-indentonly")
        && ascii_iswhite_or_nul(i32::from(arg_bytes.get(11).copied().unwrap_or(0)))
    {
        is_indent_only = true;
        arg_bytes = crate::charset::skipwhite_slice(&arg_bytes[11..]);
    }

    let ts_start = arg_bytes;
    let mut errbuf_storage = [0u8; IOSIZE];
    if let Some(errmsg) = tabstop_set(arg_bytes, &mut new_vts_array, Some(&mut errbuf_storage)) {
        emsg(gettext(errmsg));
        return;
    }
    let ts_len = ts_start
        .iter()
        .take_while(|&&b| ascii_isdigit(b) || b == b',')
        .count();

    let wp = curwin();
    let buf = wp.buf();
    let new_ts_str = if new_vts_array.is_empty() {
        new_vts_array = buf.vts_array().to_vec();
        None
    } else {
        Some(std::ffi::CString::new(&ts_start[..ts_len]).unwrap_or_default())
    };

    let save_list = wp.w_onebuf_opt.wo_list.replace(false);

    let mut lnum = eap.line1;
    let mut rescanned = false;
    'lines: while !input_state().got_int.get() && lnum <= eap.line2 {
        let mut got_tab = false;
        let mut num_spaces: i32 = 0;
        let mut start_col: i32 = 0;
        let mut start_vcol: i64 = 0;
        let mut ptr_slice = ml_get_buf(&buf, lnum).into_bytes_with_nul_slice();
        let mut old_len = (ptr_slice.len() - 1) as Colnr;
        let mut col: i32 = 0;
        let mut vcol: i64 = 0;
        let mut did_undo = false;
        loop {
            let cur_b = ptr_slice.get(col as usize).copied().unwrap_or(0);
            if ascii_iswhite(cur_b) {
                if !got_tab && num_spaces == 0 {
                    start_vcol = vcol;
                    start_col = col;
                }
                if cur_b == b' ' {
                    num_spaces += 1;
                } else {
                    got_tab = true;
                }
            } else {
                if got_tab || (eap.forceit && num_spaces > 1) {
                    num_spaces = (vcol - start_vcol) as i32;
                    let mut len = num_spaces;
                    let mut num_tabs: i32 = 0;
                    if !buf.b_p_et.get() {
                        let mut t: i32 = 0;
                        let mut s: i32 = 0;
                        tabstop_fromto(
                            start_vcol as Colnr,
                            vcol as Colnr,
                            buf.b_p_ts.get() as i32,
                            &new_vts_array,
                            &mut t,
                            &mut s,
                        );
                        num_tabs = t;
                        num_spaces = s;
                    }
                    if buf.b_p_et.get() || got_tab || (num_spaces + num_tabs < len) {
                        if !did_undo {
                            match u_save_line_or_rescan(&buf, lnum, eap.line2) {
                                Ok(LineSave::Saved) => did_undo = true,
                                Ok(LineSave::Rescan) => {
                                    if curwin() != wp || curbuf() != buf {
                                        wp.w_onebuf_opt.wo_list.set(save_list);
                                        return;
                                    }
                                    if rescanned {
                                        emsg(gettext(E_AU_RECURSIVE));
                                        break 'lines;
                                    }
                                    rescanned = true;
                                    if new_ts_str.is_none() {
                                        new_vts_array = buf.vts_array().to_vec();
                                    }
                                    wp.w_onebuf_opt.wo_list.set(false);
                                    lnum = eap.line1;
                                    continue 'lines;
                                }
                                Err(_) => break 'lines,
                            }
                        }

                        len = num_spaces + num_tabs;
                        let new_len = old_len - col + start_col + len + 1;
                        if new_len <= 0 || new_len == MAXCOL {
                            emsg_text_too_long();
                            break;
                        }
                        let start_usize = start_col as usize;
                        let col_usize = col as usize;
                        let len_usize = len as usize;
                        let tabs_usize = num_tabs as usize;
                        let tail_len = (old_len - col + 1) as usize;
                        let old_slice = &ptr_slice[..col_usize + tail_len];
                        let mut new_line_vec = vec![0u8; new_len as usize];
                        new_line_vec[..start_usize].copy_from_slice(&old_slice[..start_usize]);
                        new_line_vec[start_usize + len_usize..start_usize + len_usize + tail_len]
                            .copy_from_slice(&old_slice[col_usize..]);
                        new_line_vec[start_usize..start_usize + tabs_usize].fill(b'\t');
                        new_line_vec[start_usize + tabs_usize..start_usize + len_usize].fill(b' ');

                        if ml_replace_buf_len(
                            &buf,
                            lnum,
                            &new_line_vec,
                            (new_len - 1) as usize,
                            true,
                            false,
                        ) {
                            ptr_slice = buf.b_ml.current_line_slice();
                            extmark_splice_cols(
                                &buf,
                                lnum - 1,
                                0,
                                old_len,
                                new_len - 1,
                                K_EXTMARK_UNDO,
                            );
                        }
                        drop(new_line_vec);
                        if first_line == 0 {
                            first_line = lnum;
                        }
                        last_line = lnum;
                        old_len = new_len - 1;
                        col = start_col + len;
                    }
                }
                got_tab = false;
                num_spaces = 0;

                if is_indent_only {
                    break;
                }
            }
            let rem_slice = ptr_slice
                .get(col as usize..old_len as usize)
                .unwrap_or_default();
            if rem_slice.is_empty() {
                break;
            }
            vcol += i64::from(win_chartabsize(&wp, rem_slice, vcol as Colnr));
            if vcol >= i64::from(MAXCOL) {
                emsg_text_too_long();
                break;
            }
            col += utfc_ptr2len(rem_slice);
        }
        line_breakcheck();
        lnum += 1;
    }
    if input_state().got_int.get() {
        emsg(gettext(E_INTERR));
    }

    if first_line != 0 {
        changed_lines(&curbuf(), first_line, 0, last_line + 1, 0, true);
    }

    wp.w_onebuf_opt.wo_list.set(save_list);
    u_clearline(&curbuf());

    if let Some(ref ts_cstr) = new_ts_str {
        let win_handle: ObjHandle = curwin().handle;
        let buf_handle: ObjHandle = curbuf().b_fnum.get();

        if tabstop_count(&curbuf().vts_array()) > 0 || tabstop_count(&new_vts_array) > 1 {
            set_option_value(
                K_OPT_VARTABSTOP,
                cstr_as_obj(Some(ts_cstr)),
                OPT_LOCAL,
                true,
                None,
            );
        } else {
            set_option_value(
                K_OPT_TABSTOP,
                integer_obj(i64::from(tabstop_first(&new_vts_array))),
                OPT_LOCAL,
                true,
                None,
            );
        }
        if curwin().handle != win_handle || curbuf().b_fnum.get() != buf_handle {
            return;
        }
    }
    coladvance(&curwin(), curwin().w_curswant.get());
}

/// Get indent level from `'indentexpr'` (`get_expr_indent`).
pub fn get_expr_indent() -> i32 {
    let use_sandbox =
        was_set_insecurely(Some(&crate::globals::curwin()), K_OPT_INDENTEXPR, OPT_LOCAL);
    let save_sctx = exc_state().current_sctx.get();

    let save_pos = curwin().w_cursor.get();
    let save_curswant = curwin().w_curswant.get();
    let save_set_curswant = curwin().w_set_curswant.get();
    set_vim_var_nr(VV_LNUM, i64::from(curwin().w_cursor.get().lnum));

    let mut indent = {
        let _textlock = input_state().lock_text();
        exc_state()
            .current_sctx
            .set(curbuf().b_p_script_ctx[K_BUF_OPT_INDENTEXPR].get());

        eval_expr_option_number(&curbuf().b_p_inde, use_sandbox)
    };
    exc_state().current_sctx.set(save_sctx);

    let save_state = edit_state().state_global.get();
    edit_state().state_global.set(MODE_INSERT);
    curwin().w_cursor.set(save_pos);
    curwin().w_curswant.set(save_curswant);
    curwin().w_set_curswant.set(save_set_curswant);
    check_cursor(&curwin());
    edit_state().state_global.set(save_state);

    if exc_state().did_throw.get()
        && (!crate::strings::vim_haschr(&opt_vars().p_debug.as_cstr(), b't' as i32)
            || exc_state().trylevel.get() == 0)
    {
        handle_did_throw();
        exc_state().did_throw.set(false);
    }

    if indent < 0 {
        indent = get_indent();
    }

    indent
}

/// Compute Lisp indent for the current line (`get_lisp_indent`).
pub fn get_lisp_indent() -> i32 {
    let mut amount: i32;

    let realpos = curwin().w_cursor.get();
    curwin().w_cursor.set_col(0);

    let mut pos = findmatch(None, b'(' as i32);
    if let Some(paren) = pos {
        pos = findmatch(None, b'[' as i32);
        if pos.is_none_or(|p| lt(p, paren)) {
            pos = Some(paren);
        }
    } else {
        pos = findmatch(None, b'[' as i32);
    }

    if let Some(pos) = pos {
        amount = -1;
        let mut parencount: i32 = 0;

        while {
            curwin().w_cursor.sub_lnum(1);
            curwin().w_cursor.get().lnum >= pos.lnum
        } {
            if linewhite(curwin().w_cursor.get().lnum) {
                continue;
            }

            let that_bytes = crate::cursor::get_cursor_line_slice();
            let mut idx = 0usize;
            while idx < that_bytes.len() {
                if that_bytes[idx] == b';' {
                    break;
                }

                if that_bytes[idx] == b'\\' {
                    idx += if idx + 1 < that_bytes.len() { 2 } else { 1 };
                    continue;
                }

                if that_bytes[idx] == b'"' && idx + 1 < that_bytes.len() {
                    loop {
                        idx += 1;
                        if idx >= that_bytes.len() || that_bytes[idx] == b'"' {
                            break;
                        }
                        if that_bytes[idx] == b'\\' {
                            idx += 1;
                            if idx >= that_bytes.len() {
                                break;
                            }
                            if idx + 1 == that_bytes.len() {
                                idx += 1;
                                break;
                            }
                        }
                    }
                    if idx >= that_bytes.len() {
                        break;
                    }
                }
                if matches!(that_bytes[idx], b'(' | b'[') {
                    parencount += 1;
                } else if matches!(that_bytes[idx], b')' | b']') {
                    parencount -= 1;
                }
                idx += 1;
            }

            if parencount == 0 {
                amount = get_indent();
                break;
            }
        }

        if amount == -1 {
            curwin().w_cursor.set_lnum(pos.lnum);
            curwin().w_cursor.set_col(pos.col);
            let mut col = pos.col;

            let line_cstr = get_cursor_line_ptr();
            let wp = curwin();
            let mut csarg = CharsizeArg::new();
            let cstype: CSType = init_charsize_arg(&mut csarg, &wp, pos.lnum, &line_cstr);

            let mut sci: StrCharInfo = utf_slice2_str_char_info(line_cstr.to_bytes());
            amount = 0;
            while !sci.is_empty() && col > 0 {
                let cli: ClusterInfo = utf_cluster_info(sci);
                amount += win_charsize(
                    cstype,
                    amount,
                    sci.cstr(),
                    sci.chr.value,
                    &mut csarg,
                    cli.cells,
                )
                .width;
                sci = cli.next;
                col -= 1;
            }
            let mut that = sci.ptr;

            let that_b0 = that.first().copied().unwrap_or(0);
            if (that_b0 == b'(' || that_b0 == b'[')
                && lisp_match(crate::memory::bytes_until_nul(&that[1..]))
            {
                amount += 2;
            } else {
                if that.first().copied().unwrap_or(0) != 0 {
                    that = &that[1..];
                    amount += 1;
                }
                let mut firsttry: Colnr = amount;

                while ascii_iswhite(i32::from(that.first().copied().unwrap_or(0))) {
                    amount += win_charsize(
                        cstype,
                        amount,
                        &that[..1],
                        i32::from(that[0]),
                        &mut csarg,
                        1,
                    )
                    .width;
                    that = &that[1..];
                }

                let b0 = that.first().copied().unwrap_or(0);
                if b0 != 0 && b0 != b';' {
                    if b0 != b'(' && b0 != b'[' {
                        firsttry += 1;
                    }

                    parencount = 0;

                    let mut ci: CharInfo = utf_ptr2_char_info(that);
                    if ci.value != b'"' as i32
                        && ci.value != b'\'' as i32
                        && ci.value != b'#' as i32
                        && !(b'0' as i32..=b'9' as i32).contains(&ci.value)
                    {
                        let mut quotecount = false;
                        while that.first().copied().unwrap_or(0) != 0
                            && (!ascii_iswhite(ci.value) || quotecount || parencount != 0)
                        {
                            if ci.value == b'"' as i32 {
                                quotecount = !quotecount;
                            }
                            if (ci.value == b'(' as i32 || ci.value == b'[' as i32) && !quotecount {
                                parencount += 1;
                            }
                            if (ci.value == b')' as i32 || ci.value == b']' as i32) && !quotecount {
                                parencount -= 1;
                            }
                            if ci.value == b'\\' as i32 && that.get(1).copied().unwrap_or(0) != 0 {
                                let cli = utf_cluster_info(StrCharInfo { ptr: that, chr: ci });
                                amount += win_charsize(
                                    cstype,
                                    amount,
                                    &that[..1],
                                    ci.value,
                                    &mut csarg,
                                    cli.cells,
                                )
                                .width;
                                that = cli.next.ptr;
                                ci = cli.next.chr;
                            }

                            let cli = utf_cluster_info(StrCharInfo { ptr: that, chr: ci });
                            amount += win_charsize(
                                cstype,
                                amount,
                                &that[..1.min(that.len())],
                                ci.value,
                                &mut csarg,
                                cli.cells,
                            )
                            .width;
                            that = cli.next.ptr;
                            ci = cli.next.chr;
                        }
                    }

                    while ascii_iswhite(i32::from(that.first().copied().unwrap_or(0))) {
                        amount += win_charsize(
                            cstype,
                            amount,
                            &that[..1],
                            i32::from(that[0]),
                            &mut csarg,
                            1,
                        )
                        .width;
                        that = &that[1..];
                    }

                    let b_end = that.first().copied().unwrap_or(0);
                    if b_end == 0 || b_end == b';' {
                        amount = firsttry;
                    }
                }
            }
        }
    } else {
        amount = 0;
    }
    curwin().w_cursor.set(realpos);

    amount
}

fn lisp_match(p_bytes: &[u8]) -> bool {
    let mut buf = [0u8; 512];
    let lw_owned = if !curbuf().b_p_lw.is_empty() {
        curbuf().b_p_lw.to_owned()
    } else {
        opt_vars().p_lispwords.to_owned()
    };
    let mut word = lw_owned.as_bytes();

    while !word.is_empty() {
        let len = copy_option_part(&mut word, &mut buf, c",");
        if p_bytes.starts_with(&buf[..len])
            && ascii_iswhite_or_nul(i32::from(p_bytes.get(len).copied().unwrap_or(0)))
        {
            return true;
        }
    }
    false
}

/// Re-indent the current line (`fixthisline`).
pub fn fixthisline(get_the_indent: IndentGetter) {
    let amount = get_the_indent();
    if amount < 0 {
        return;
    }

    change_indent(INDENT_SET, amount, 0, true);
    if linewhite(curwin().w_cursor.get().lnum) {
        edit_state().ins_global.did_ai.set(true);
    }
}

/// Return true if `'indentexpr'` should be used for Lisp indenting (`use_indentexpr_for_lisp`).
pub fn use_indentexpr_for_lisp() -> bool {
    curbuf().b_p_lisp.get()
        && curbuf().b_p_inde.cb_type() != K_CALLBACK_NONE_CONST
        && (curbuf().b_p_lop.as_bytes() == b"expr:1")
}

/// Fix indent for `'lisp'` and `'cindent'` (`fix_indent`).
pub fn fix_indent() {
    if opt_vars().p_paste.get() {
        return;
    }
    if curbuf().b_p_lisp.get() && curbuf().b_p_ai.get() {
        if use_indentexpr_for_lisp() {
            do_c_expr_indent();
        } else {
            fixthisline(get_lisp_indent);
        }
    } else if cindent_on() {
        do_c_expr_indent();
    }
}

/// `indent()` function (`f_indent`).
pub fn f_indent(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let lnum = tv_get_lnum(&argvars[0]);
    if lnum >= 1 && lnum <= curbuf().b_ml.ml_line_count.get() {
        rettv.value = crate::eval::typval::TvValue::Number(i64::from(get_indent_lnum(lnum)));
    } else {
        rettv.value = crate::eval::typval::TvValue::Number(-1);
    }
}

/// `lispindent(lnum)` function (`f_lispindent`).
pub fn f_lispindent(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let pos = curwin().w_cursor.get();
    let lnum = tv_get_lnum(&argvars[0]);
    if lnum >= 1 && lnum <= curbuf().b_ml.ml_line_count.get() {
        curwin().w_cursor.set_lnum(lnum);
        rettv.value = crate::eval::typval::TvValue::Number(i64::from(get_lisp_indent()));
        curwin().w_cursor.set(pos);
    } else {
        rettv.value = crate::eval::typval::TvValue::Number(-1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabstop_set_padding_and_at_work() {
        let mut vts: Vec<Colnr> = Vec::new();
        assert!(tabstop_set(b"4,8", &mut vts, None).is_none());
        assert!(!vts.is_empty());
        assert_eq!(tabstop_count(&vts), 2);
        assert_eq!(tabstop_first(&vts), 4);
        assert_eq!(tabstop_padding(0, 8, &vts), 4);
        assert_eq!(tabstop_padding(4, 8, &vts), 8);
        assert_eq!(tabstop_at(0, 8, &vts, false), 4);

        assert_eq!(indent_size_ts(b"       a ", 100, &[]), 7);
        assert_eq!(indent_size_ts(b"   \t  \t \t\t   a ", 4, &[]), 19);
        assert_eq!(indent_size_ts(b"   \t  \t \t\t       a ", 4, &[]), 23);
        let custom_vts = [7 as Colnr, 2];
        assert_eq!(
            indent_size_ts(b"      \t  \t \t\t   a ", 4, &custom_vts),
            18
        );
    }
}
