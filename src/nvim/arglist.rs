//! Functions for dealing with the argument list (`src/nvim/arglist.c`).
#![forbid(unsafe_code)]

use crate::buffer::{
    BLN_CURBUF, BLN_LISTED, Bufref, buf_hide, buf_is_empty, buflist_add, buflist_findnr_opt,
    bufref_valid, curbuf_reusable, first_win_in_tab, maketitle, otherfile, set_bufref,
};
use crate::charset::{ascii_isspace, rem_backslash};
use crate::cmdexpand::Cmdidx;
use crate::context::is_ctx_win;
use crate::errors::*;
use crate::eval::typval::{
    EvalFuncData, TypVal, VarType, Varnumber, tv_get_number, tv_get_number_chk, tv_list_alloc_ret,
    tv_list_append_string, tv_set_string,
};
use crate::eval::window::{find_tabwin, find_win_by_nr_or_id};
use crate::ex_cmds::{ECMD_FORCEIT, ECMD_HIDE, ECMD_LAST, ECMD_OLDBUF, ECMD_ONE, do_ecmd};
use crate::ex_cmds2::{autowrite, check_changed};
use crate::ex_docmd::Exarg;
use crate::ex_getln::gotocmdline;
use crate::fileio::file_pat_to_reg_pat;
use crate::globals::*;
use crate::mark::{setmark, setpcmark};

use crate::message::{emsg, semsg};
use crate::normal::reset_visual_and_resel;
use crate::option_vars::*;
use crate::os::input::os_breakcheck;
use crate::path::{
    EW_ADDSLASH, EW_DIR, EW_FILE, EW_NOTFOUND, EW_NOTWILD, FullName_save, PathCmp,
    expand_wildcards_vec, fix_fname, gen_expand_wildcards_vec, path_equal,
};
use crate::regexp::{RE_MAGIC, Regmatch, vim_regcomp, vim_regexec};
use crate::strings::gettext;
use crate::undo::buf_is_changed_fn;
use crate::version::list_in_columns;
use crate::window::{
    WSP_BELOW, WSP_ROOM, WinInfoInfo, check_can_set_curbuf_forceit, goto_tabpage_tp,
    lastwin_nofloating, tabpage_index, valid_tabpage, win_close, win_enter, win_move_after,
    win_split, win_valid,
};
use std::ffi::{CStr, CString};

use crate::option::OptInt;
use crate::os::env::ExpandCtx;

const AL_SET: i32 = 1;
const AL_ADD: i32 = 2;
const AL_DEL: i32 = 3;

pub(crate) const CCGD_AW: i32 = 1;
pub(crate) const CCGD_MULTWIN: i32 = 2;
pub(crate) const CCGD_FORCEIT: i32 = 4;
pub(crate) const CCGD_EXCMD: i32 = 16;

pub(crate) const ML_EMPTY: i32 = 0x01;

const E_WINDOW_LAYOUT_CHANGED_UNEXPECTEDLY: &CStr = c"E249: Window layout changed unexpectedly";

pub struct Alist {
    pub al_ga: std::cell::RefCell<Vec<Aentry>>,
    pub id: std::cell::Cell<i32>,
}

impl Alist {
    pub const fn new() -> Self {
        Self {
            al_ga: std::cell::RefCell::new(Vec::new()),
            id: std::cell::Cell::new(0),
        }
    }
}

#[derive(Clone)]
pub struct Aentry {
    pub ae_fname: Option<std::ffi::CString>,
    pub ae_fnum: i32,
}

impl Aentry {
    #[inline]
    pub fn fname_cstr(&self) -> Option<&CStr> {
        self.ae_fname.as_deref()
    }
}

struct ArgAllState {
    alist: std::rc::Rc<Alist>,
    local_alist: Option<std::rc::Rc<Alist>>,
    had_tab: i32,
    keep_tabs: bool,
    forceit: bool,
    use_firstwin: bool,
    opened: Vec<u8>,
    new_curwin: crate::globals::WinPtr,
    new_curtab: crate::globals::TabpagePtr,
}

std::thread_local! {
    static ARGLIST_LOCKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static MAX_ALIST_ID: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
    static GLOBAL_ALIST: std::rc::Rc<Alist> = std::rc::Rc::new(Alist::new());
}

#[inline]
pub fn global_alist_rc() -> std::rc::Rc<Alist> {
    GLOBAL_ALIST.with(std::rc::Rc::clone)
}

#[inline]
pub fn win_alist_rc(wp: &WinInfoInfo) -> std::rc::Rc<Alist> {
    wp.w_alist.get().clone().unwrap_or_else(global_alist_rc)
}

#[inline]
pub fn is_global_alist(al: &std::rc::Rc<Alist>) -> bool {
    GLOBAL_ALIST.with(|g| std::rc::Rc::ptr_eq(al, g))
}

#[inline]
pub fn wargcount(wp: &WinInfoInfo) -> i32 {
    win_alist_rc(wp).al_ga.borrow().len() as i32
}

#[inline]
pub fn argcount() -> i32 {
    wargcount(&curwin())
}

#[inline]
pub fn gargcount() -> i32 {
    GLOBAL_ALIST.with(|g| g.al_ga.borrow().len() as i32)
}

#[inline]
pub fn garg_entry(idx: usize) -> Aentry {
    GLOBAL_ALIST.with(|g| g.al_ga.borrow()[idx].clone())
}

#[inline]
pub fn arg_entry(idx: usize) -> Aentry {
    win_alist_rc(&curwin()).al_ga.borrow()[idx].clone()
}

#[inline]
pub fn warg_entry(wp: &WinInfoInfo, idx: usize) -> Aentry {
    win_alist_rc(wp).al_ga.borrow()[idx].clone()
}

fn check_arglist_locked() -> bool {
    if ARGLIST_LOCKED.get() {
        emsg(gettext(E_CANNOT_CHANGE_ARGLIST_RECURSIVELY));
        return false;
    }
    true
}

/// Clear an argument list: free all file names and reset it to zero entries (`alist_clear`).
pub fn alist_clear(al: &Alist) {
    if !check_arglist_locked() {
        return;
    }
    *al.al_ga.borrow_mut() = Vec::new();
}

/// Create a new argument list and use it for the current window (`alist_new`).
pub fn alist_new() {
    let next_id = MAX_ALIST_ID.with(|id| {
        let next = id.get() + 1;
        id.set(next);
        next
    });
    curwin().w_alist.set(Some(std::rc::Rc::new(Alist {
        al_ga: std::cell::RefCell::new(Vec::new()),
        id: std::cell::Cell::new(next_id),
    })));
}

/// Set the argument list for the current window (`alist_set`).
fn alist_set(al: &std::rc::Rc<Alist>, files: Vec<CString>, use_curbuf: i32) {
    if !check_arglist_locked() {
        return;
    }

    alist_clear(al);

    al.al_ga.borrow_mut().reserve(files.len());

    for fname in files {
        if input_state().got_int.get() {
            break;
        }

        if !fname.as_bytes().is_empty() {
            alist_add(al, fname, if use_curbuf != 0 { 2 } else { 1 });
        }
        os_breakcheck();
    }

    if is_global_alist(al) {
        workspace_state().arg_had_last.set(false);
    }
}

/// Add file `fname` to argument list `al` (`alist_add`).
pub fn alist_add(al: &Alist, ae_fname: CString, set_fnum: i32) {
    let wp = curwin();
    if !check_arglist_locked() {
        return;
    }
    ARGLIST_LOCKED.set(true);

    wp.w_locked.set(wp.w_locked.get() + (1));

    let ae_fnum = if set_fnum > 0 {
        buflist_add(
            Some(ae_fname.as_c_str()),
            BLN_LISTED | if set_fnum == 2 { BLN_CURBUF } else { 0 },
        )
    } else {
        0
    };
    al.al_ga.borrow_mut().push(Aentry {
        ae_fname: Some(ae_fname),
        ae_fnum,
    });

    ARGLIST_LOCKED.set(false);

    wp.w_locked.set(wp.w_locked.get() - (1));
}

/// Isolate one argument, taking backticks (`do_one_arg`).
fn do_one_arg(str_: &[u8]) -> (CString, &[u8]) {
    let bytes = crate::memory::bytes_until_nul(str_);
    let mut out = Vec::with_capacity(bytes.len());
    let mut idx = 0;
    let mut inbacktick = false;
    while idx < bytes.len() {
        if rem_backslash(&bytes[idx..]) && idx + 1 < bytes.len() {
            out.push(bytes[idx]);
            idx += 1;
            out.push(bytes[idx]);
            idx += 1;
        } else {
            if !inbacktick && ascii_isspace(i32::from(bytes[idx])) {
                break;
            }
            if bytes[idx] == b'`' {
                inbacktick = !inbacktick;
            }
            out.push(bytes[idx]);
            idx += 1;
        }
    }
    let rest = crate::charset::skipwhite_slice(&bytes[idx..]);
    (CString::new(out).unwrap_or_default(), rest)
}

/// Separate the arguments in `str` and return a list of strings in `gap` (`get_arglist`).
fn get_arglist(gap: &mut Vec<CString>, str_: &[u8], escaped: bool) {
    let mut rem = crate::memory::bytes_until_nul(str_);
    gap.clear();
    gap.reserve(20);
    while !rem.is_empty() {
        if !escaped {
            gap.push(CString::new(rem).unwrap_or_default());
            return;
        }
        let (arg, next_rem) = do_one_arg(rem);
        gap.push(arg);
        rem = next_rem;
    }
}

/// Parse a list of arguments (file names), expand them and return in `fnames` (`get_arglist_exp`).
pub fn get_arglist_exp(str_: &[u8], fnames: &mut Vec<CString>, wig: bool) -> bool {
    let mut ga: Vec<CString> = Vec::new();
    get_arglist(&mut ga, str_, true);
    let ptrs: Vec<&[u8]> = ga.iter().map(CString::as_bytes).collect();

    if wig {
        expand_wildcards_vec(&ptrs, fnames, EW_FILE | EW_NOTFOUND | EW_NOTWILD)
    } else {
        gen_expand_wildcards_vec(&ptrs, fnames, EW_FILE | EW_NOTFOUND | EW_NOTWILD)
    }
}

/// Check the validity of the `arg_idx` for each other window (`alist_check_arg_idx`).
fn alist_check_arg_idx() {
    let cur_al = win_alist_rc(&curwin());
    for tp in for_all_tabpages_ptr() {
        for win in win_iter_ptr(first_win_in_tab(&tp)) {
            if std::rc::Rc::ptr_eq(&win_alist_rc(&win), &cur_al) {
                check_arg_idx(&win);
            }
        }
    }
}

/// Add `files[count]` to the arglist of the current window after arg `after` (`alist_add_list`).
fn alist_add_list(files: Vec<CString>, mut after: i32, will_edit: bool) {
    let old_argcount = argcount();
    if check_arglist_locked() {
        let wp = curwin();
        let al = win_alist_rc(wp.borrow());
        after = after.clamp(0, old_argcount);
        ARGLIST_LOCKED.set(true);

        wp.w_locked.set(wp.w_locked.get() + (1));

        let count = files.len() as i32;
        let mut new_entries = Vec::with_capacity(files.len());
        for f in files {
            let flags = BLN_LISTED | if will_edit { BLN_CURBUF } else { 0 };
            let ae_fname = (!f.as_bytes().is_empty()).then_some(f);
            let ae_fnum = buflist_add(ae_fname.as_deref(), flags);
            new_entries.push(Aentry { ae_fname, ae_fnum });
        }
        let pos = after as usize;

        al.al_ga.borrow_mut().splice(pos..pos, new_entries);

        ARGLIST_LOCKED.set(false);
        {
            wp.w_locked.set(wp.w_locked.get() - (1));
            if old_argcount > 0 && wp.w_arg_idx.get() >= after {
                wp.w_arg_idx.set(wp.w_arg_idx.get() + (count));
            }
        }
    }
}

/// Delete the file names in `alist_ga` from the argument list (`arglist_del_files`).
fn arglist_del_files(alist_ga: &[CString]) {
    let mut regmatch: Regmatch = Regmatch::new();
    regmatch.rm_ic = opt_vars().p_fic.get();

    for orig_p in alist_ga {
        if input_state().got_int.get() {
            break;
        }
        let Some(p) = file_pat_to_reg_pat(orig_p.to_bytes(), None, 0) else {
            break;
        };
        regmatch.set_prog(vim_regcomp(
            p.as_bytes(),
            if opt_vars().p_magic.get() {
                RE_MAGIC
            } else {
                0
            },
        ));
        if regmatch.regprog.is_null() {
            break;
        }

        let mut didone = false;
        let mut match_idx: i32 = 0;
        while match_idx < argcount() {
            let entry = arg_entry(match_idx as usize);
            if vim_regexec(
                &mut regmatch,
                alist_name(&entry).as_deref().map_or(b"", CStr::to_bytes),
                0,
            ) {
                didone = true;
                win_alist_rc(&curwin())
                    .al_ga
                    .borrow_mut()
                    .remove(match_idx as usize);
                if curwin().w_arg_idx.get() > match_idx {
                    curwin().w_arg_idx.set(curwin().w_arg_idx.get() - (1));
                }
                match_idx -= 1;
            }
            match_idx += 1;
        }

        regmatch.free_prog();
        if !didone {
            semsg!(gettext(E_NOMATCH2), orig_p);
        }
    }
}

fn do_arglist(str_cstr: &CStr, what: i32, after: i32, will_edit: bool) -> bool {
    let mut str_bytes = str_cstr.to_bytes();
    let mut new_ga: Vec<CString> = Vec::new();
    let mut exp_files: Vec<CString> = Vec::new();
    let mut arg_escaped = true;

    if !check_arglist_locked() {
        return false;
    }

    let curbuf_fname_bytes;
    if what == AL_ADD && str_bytes.is_empty() {
        if curbuf().b_ffname.get().is_none() {
            return false;
        }
        curbuf_fname_bytes = curbuf().fname_bytes();
        str_bytes = &curbuf_fname_bytes;
        arg_escaped = false;
    }

    get_arglist(&mut new_ga, str_bytes, arg_escaped);

    if what == AL_DEL {
        arglist_del_files(&new_ga);
    } else {
        let ptrs: Vec<&[u8]> = new_ga.iter().map(CString::as_bytes).collect();
        let i = expand_wildcards_vec(
            &ptrs,
            &mut exp_files,
            EW_DIR | EW_FILE | EW_ADDSLASH | EW_NOTFOUND,
        );
        drop(ptrs);
        drop(new_ga);
        if !i || exp_files.is_empty() {
            emsg(gettext(E_NOMATCH));
            return false;
        }

        if what == AL_ADD {
            alist_add_list(exp_files, after, will_edit);
        } else {
            debug_assert_eq!(what, AL_SET);
            alist_set(&win_alist_rc(&curwin()), exp_files, i32::from(will_edit));
        }
    }

    alist_check_arg_idx();
    true
}

/// Redefine the argument list (`set_arglist`).
pub fn set_arglist(str_: &CStr) {
    do_arglist(str_, AL_SET, 0, true);
}

/// Return true if window `win` is editing the file at the current argument index (`editing_arg_idx`).
pub fn editing_arg_idx(win: &WinInfoInfo) -> bool {
    let idx = win.w_arg_idx.get();
    if idx >= wargcount(win) {
        return false;
    }
    let entry = warg_entry(win, idx as usize);
    if win.buf().b_fnum.get() == entry.ae_fnum {
        return true;
    }
    win.buf().ffname_opt().is_some_and(|ffname| {
        path_equal(
            alist_name(&entry).as_deref().map_or(b"", CStr::to_bytes),
            ffname.to_bytes(),
            PathCmp::FileId {
                expand_env: true,
                full_name: true,
            },
        )
    })
}

/// Check if window `win` is editing the `w_arg_idx` file in its argument list (`check_arg_idx`).
pub fn check_arg_idx(win: &WinInfoInfo) {
    let wcount = wargcount(win);
    if wcount > 1 && !editing_arg_idx(win) {
        win.w_arg_idx_invalid.set(true);
        let gcount = gargcount();
        if win.w_arg_idx.get() != wcount - 1
            && !workspace_state().arg_had_last.get()
            && is_global_alist(&win_alist_rc(win))
            && gcount > 0
            && win.w_arg_idx.get() < gcount
        {
            let last_entry = garg_entry((gcount - 1) as usize);
            let buf = win.buf();
            if buf.b_fnum.get() == last_entry.ae_fnum
                || (buf.b_ffname.get().is_some()
                    && path_equal(
                        alist_name(&last_entry)
                            .as_deref()
                            .map_or(b"", CStr::to_bytes),
                        buf.ffname_cstr().to_bytes(),
                        PathCmp::FileId {
                            expand_env: true,
                            full_name: true,
                        },
                    ))
            {
                workspace_state().arg_had_last.set(true);
            }
        }
    } else {
        win.w_arg_idx_invalid.set(false);
        if win.w_arg_idx.get() == wcount - 1 && is_global_alist(&win_alist_rc(win)) {
            workspace_state().arg_had_last.set(true);
        }
    }
}

/// `:args`, `:arglocal` and `:argglobal` (`ex_args`).
pub fn ex_args(eap: &mut Exarg) {
    if eap.cmdidx != Cmdidx::CmdArgs {
        if !check_arglist_locked() {
            return;
        }
        if eap.cmdidx == Cmdidx::CmdArgglobal {
            curwin().w_alist.set(None);
        } else {
            alist_new();
        }
    }

    if !eap.arg.is_empty() {
        if !check_arglist_locked() {
            return;
        }
        ex_next(eap);
        return;
    }

    if eap.cmdidx == Cmdidx::CmdArgs {
        let count = argcount();
        if count <= 0 {
            return;
        }

        gotocmdline(true);

        let entries = win_alist_rc(&curwin()).al_ga.borrow().clone();
        let names: Vec<crate::option_vars::RcCStr> = entries[..(count as usize)]
            .iter()
            .map(|e| alist_name(e).unwrap_or(crate::option_vars::RcCStr::EMPTY))
            .collect();
        let items: Vec<&CStr> = names.iter().map(|s| s.as_cstr()).collect();
        list_in_columns(&items, curwin().w_arg_idx.get());
        return;
    }

    if eap.cmdidx == Cmdidx::CmdArglocal {
        let al = win_alist_rc(&curwin());
        let g_entries = global_alist_rc().al_ga.borrow().clone();
        let mut al_ga = al.al_ga.borrow_mut();
        al_ga.reserve(g_entries.len());

        for ge in &g_entries {
            if ge.ae_fname.is_some() {
                al_ga.push(Aentry {
                    ae_fname: ge.ae_fname.clone(),
                    ae_fnum: ge.ae_fnum,
                });
            }
        }
    }
}

/// `:previous`, `:sprevious`, `:Next` and `:sNext` (`ex_previous`).
pub fn ex_previous(eap: &mut Exarg) {
    let count = argcount();
    let target = if curwin().w_arg_idx.get() - eap.line2 >= count {
        count - 1
    } else {
        curwin().w_arg_idx.get() - eap.line2
    };
    do_argfile(eap, target);
}

/// `:rewind`, `:first`, `:sfirst` and `:srewind` (`ex_rewind`).
pub fn ex_rewind(eap: &mut Exarg) {
    do_argfile(eap, 0);
}

/// `:last` and `:slast` (`ex_last`).
pub fn ex_last(eap: &mut Exarg) {
    do_argfile(eap, argcount() - 1);
}

/// `:argument` and `:sargument` (`ex_argument`).
pub fn ex_argument(eap: &mut Exarg) {
    let i = if eap.addr_count > 0 {
        eap.line2 - 1
    } else {
        curwin().w_arg_idx.get()
    };
    do_argfile(eap, i);
}

/// Edit file `argn` of the argument lists (`do_argfile`).
pub fn do_argfile(eap: &mut Exarg, argn: i32) {
    let is_split_cmd = eap.cmd.first_byte() == b's';
    let old_arg_idx = curwin().w_arg_idx.get();
    let count = argcount();

    if argn < 0 || argn >= count {
        if count <= 1 {
            emsg(gettext(c"E163: There is only one file to edit"));
        } else if argn < 0 {
            emsg(gettext(c"E164: Cannot go before first file"));
        } else {
            emsg(gettext(c"E165: Cannot go beyond last file"));
        }
        return;
    }

    if !is_split_cmd
        && arg_entry(argn as usize).ae_fnum != curbuf().b_fnum.get()
        && !check_can_set_curbuf_forceit(eap.forceit)
    {
        return;
    }

    setpcmark();

    if is_split_cmd || cmdline_state().cmod_tab() != 0 {
        if !win_split(0, 0) {
            return;
        }
        curwin().w_onebuf_opt.wo_scb.set(false);
        curwin().w_onebuf_opt.wo_crb.set(false);
    } else {
        let mut other = true;
        if buf_hide(&curbuf()) {
            let entry = arg_entry(argn as usize);
            let p = fix_fname(alist_name(&entry).as_deref().map(CStr::to_bytes));
            other = otherfile(p.as_deref());
        }
        if (!buf_hide(&curbuf()) || !other)
            && check_changed(
                &curbuf(),
                CCGD_AW
                    | if other { 0 } else { CCGD_MULTWIN }
                    | if eap.forceit { CCGD_FORCEIT } else { 0 }
                    | CCGD_EXCMD,
            )
        {
            return;
        }
    }

    curwin().w_arg_idx.set(argn);
    if argn == argcount() - 1 && is_global_alist(&win_alist_rc(&curwin())) {
        workspace_state().arg_had_last.set(true);
    }

    let cur_entry = arg_entry(curwin().w_arg_idx.get() as usize);
    if !do_ecmd(
        0,
        alist_name(&cur_entry).as_deref(),
        None,
        Some(&*eap),
        ECMD_LAST,
        (if buf_hide(&curwin().buf()) {
            ECMD_HIDE
        } else {
            0
        }) + (if eap.forceit { ECMD_FORCEIT } else { 0 }),
        Some(&curwin()),
    ) {
        curwin().w_arg_idx.set(old_arg_idx);
    } else if eap.cmdidx != Cmdidx::CmdArgdo {
        setmark(b'\'' as i32);
    }
}

/// `:next`, and commands that behave like it (`ex_next`).
pub fn ex_next(eap: &mut Exarg) {
    if buf_hide(&curbuf())
        || eap.cmdidx == Cmdidx::CmdSnextVariant
        || !check_changed(
            &curbuf(),
            CCGD_AW | (if eap.forceit { CCGD_FORCEIT } else { 0 }) | CCGD_EXCMD,
        )
    {
        let i = if !eap.arg.is_empty() {
            if !do_arglist(eap.arg.as_cstr(), AL_SET, 0, true) {
                return;
            }
            0
        } else {
            curwin().w_arg_idx.get() + eap.line2
        };
        do_argfile(eap, i);
    }
}

/// `:argdedupe` (`ex_argdedupe`).
pub fn ex_argdedupe(_eap: &mut Exarg) {
    let mut i: i32 = 0;
    while i < argcount() {
        let first_entry = arg_entry(i as usize);
        let first_fullname = FullName_save(first_entry.fname_cstr().map(CStr::to_bytes), false);
        let mut j = i + 1;
        while j < argcount() {
            let second_entry = arg_entry(j as usize);
            let second_fullname =
                FullName_save(second_entry.fname_cstr().map(CStr::to_bytes), false);
            let dup = path_equal(
                first_fullname.as_deref().map_or(b"", CStr::to_bytes),
                second_fullname.as_deref().map_or(b"", CStr::to_bytes),
                PathCmp::Literal,
            );

            if dup {
                win_alist_rc(&curwin())
                    .al_ga
                    .borrow_mut()
                    .remove(j as usize);

                if curwin().w_arg_idx.get() == j {
                    curwin().w_arg_idx.set(i);
                } else if curwin().w_arg_idx.get() > j {
                    curwin().w_arg_idx.set(curwin().w_arg_idx.get() - (1));
                }

                j -= 1;
            }
            j += 1;
        }

        i += 1;
    }
}

/// `:argedit` (`ex_argedit`).
pub fn ex_argedit(eap: &mut Exarg) {
    let mut i = if eap.addr_count != 0 {
        eap.line2
    } else {
        curwin().w_arg_idx.get() + 1
    };
    let curbuf_is_reusable = curbuf_reusable();

    if !do_arglist(eap.arg.as_cstr(), AL_ADD, i, true) {
        return;
    }
    maketitle();

    if curwin().w_arg_idx.get() == 0
        && (curbuf().b_ml.ml_flags.get() & ML_EMPTY) != 0
        && (curbuf().b_ffname.get().is_none() || curbuf_is_reusable)
    {
        i = 0;
    }
    if i < argcount() {
        do_argfile(eap, i);
    }
}

/// `:argadd` (`ex_argadd`).
pub fn ex_argadd(eap: &mut Exarg) {
    do_arglist(
        eap.arg.as_cstr(),
        AL_ADD,
        if eap.addr_count > 0 {
            eap.line2
        } else {
            curwin().w_arg_idx.get() + 1
        },
        false,
    );
    maketitle();
}

/// `:argdelete` (`ex_argdelete`).
pub fn ex_argdelete(eap: &mut Exarg) {
    if !check_arglist_locked() {
        return;
    }

    if eap.addr_count > 0 || eap.arg.is_empty() {
        if eap.addr_count == 0 {
            if curwin().w_arg_idx.get() >= argcount() {
                emsg(gettext(c"E610: No argument to delete"));
                return;
            }
            eap.line1 = curwin().w_arg_idx.get() + 1;
            eap.line2 = eap.line1;
        } else if eap.line2 > argcount() {
            eap.line2 = argcount();
        }
        let n = eap.line2 - eap.line1 + 1;
        if !eap.arg.is_empty() {
            emsg(gettext(E_INVARG));
            return;
        }
        if n <= 0 {
            if eap.line1 != 1 || eap.line2 != 0 {
                emsg(gettext(E_INVRANGE));
            }
            return;
        }

        win_alist_rc(&curwin())
            .al_ga
            .borrow_mut()
            .drain((eap.line1 as usize - 1)..(eap.line2 as usize));
        if curwin().w_arg_idx.get() >= eap.line2 {
            curwin().w_arg_idx.set(curwin().w_arg_idx.get() - (n));
        } else if curwin().w_arg_idx.get() > eap.line1 {
            curwin().w_arg_idx.set(eap.line1);
        }
    } else {
        do_arglist(eap.arg.as_cstr(), AL_DEL, 0, false);
    }

    let new_len = argcount();
    if new_len == 0 {
        curwin().w_arg_idx.set(0);
    } else if curwin().w_arg_idx.get() >= new_len {
        curwin().w_arg_idx.set(new_len - 1);
    }

    maketitle();
}

/// Obtain the possible arguments of the `argedit` and `argdelete` commands (`get_arglist_name`).
pub fn get_arglist_name(xp: &mut ExpandCtx, idx: i32) -> Option<&CStr> {
    if idx < 0 || idx >= argcount() {
        return None;
    }
    let entry = arg_entry(idx as usize);
    xp.xp_item = alist_name(&entry).as_deref().map(CStr::to_owned);
    xp.xp_item.as_deref()
}

/// Get the file name for an argument list entry (`alist_name`).
pub fn alist_name(aep: &Aentry) -> Option<crate::option_vars::RcCStr> {
    if let Some(bp) = buflist_findnr_opt(aep.ae_fnum)
        && let Some(fname) = bp.fname_opt()
    {
        Some(fname)
    } else {
        aep.ae_fname
            .as_deref()
            .map(crate::option_vars::RcCStr::from_cstr)
    }
}

/// Close all the windows containing files which are not in the argument list (`arg_all_close_unused_windows`).
fn arg_all_close_unused_windows(aall: &mut ArgAllState) {
    let old_curwin = curwin();
    let old_curtab = workspace_state().curtab.get().clone();

    if aall.had_tab > 0 {
        let first_tp = workspace_state().first_tabpage.get().clone();
        goto_tabpage_tp(first_tp.opt(), true, true);
    }

    let _no_tab_move = workspace_state().disallow_tabpage_move();
    loop {
        let mut tpnext = curtab().tp_next.get();
        let mut wp = if lastwin().w_floating.get() {
            workspace_state().lastwin.get()
        } else {
            workspace_state().firstwin.get()
        };
        while !wp.is_null() {
            let mut wpnext = if wp.w_floating.get() {
                if !wp.w_prev.get().is_null() && wp.w_prev.get().w_floating.get() {
                    wp.w_prev.get()
                } else {
                    workspace_state().firstwin.get()
                }
            } else if wp.w_next.get().is_null() || wp.w_next.get().w_floating.get() {
                crate::globals::WinPtr::NULL
            } else {
                wp.w_next.get()
            };
            let buf = wp.w_buffer.get();
            let aall_ref = &mut *aall;
            let opened_len = aall_ref.opened.len() as i32;
            let mut i: i32;
            if buf.b_ffname.get().is_none()
                || (!aall_ref.keep_tabs
                    && (buf.b_nwindows.get() > 1
                        || wp.w_width.get() != screen_state().columns_global.get()
                        || (wp.w_floating.get() && !is_ctx_win(&wp))))
            {
                i = opened_len;
            } else {
                i = 0;
                while i < opened_len {
                    let al = &aall_ref.alist;
                    let entry_opt = al.al_ga.borrow().get(i as usize).cloned();
                    if let Some(ref entry) = entry_opt
                        && (entry.ae_fnum == buf.b_fnum.get()
                            || path_equal(
                                alist_name(entry).as_deref().map_or(b"", CStr::to_bytes),
                                buf.ffname_cstr().to_bytes(),
                                PathCmp::FileId {
                                    expand_env: true,
                                    full_name: true,
                                },
                            ))
                    {
                        let mut weight: i32 = 1;
                        if old_curtab == workspace_state().curtab.get() {
                            weight += 1;
                            if old_curwin == wp {
                                weight += 1;
                            }
                        }

                        if weight > i32::from(aall_ref.opened[i as usize]) {
                            aall_ref.opened[i as usize] = weight as u8;
                            if i == 0 {
                                if !aall_ref.new_curwin.is_null() {
                                    aall_ref.new_curwin.w_arg_idx.set(opened_len);
                                }
                                aall_ref.new_curwin = wp.clone();
                                aall_ref.new_curtab = workspace_state().curtab.get().clone();
                            }
                        } else if aall_ref.keep_tabs {
                            i = opened_len;
                        }

                        if !std::rc::Rc::ptr_eq(&win_alist_rc(&wp), al) {
                            wp.w_alist.set(aall_ref.local_alist.clone());
                        }
                        break;
                    }
                    i += 1;
                }
            }

            wp.w_arg_idx.set(i);

            if i == opened_len
                && !aall_ref.keep_tabs
                && (buf_hide(&buf)
                    || aall_ref.forceit
                    || buf.b_nwindows.get() > 1
                    || !buf_is_changed_fn(&buf))
            {
                if !buf_hide(&buf) && buf.b_nwindows.get() <= 1 && buf_is_changed_fn(&buf) {
                    let mut bufref: Bufref = Bufref::new();
                    set_bufref(&mut bufref, Some(&buf));
                    autowrite(&buf, false);
                    if !win_valid(wp.opt()) || !bufref_valid(Some(&bufref)) {
                        wp = if lastwin().w_floating.get() {
                            workspace_state().lastwin.get()
                        } else {
                            workspace_state().firstwin.get()
                        };
                        continue;
                    }
                }
                if workspace_state().firstwin.get() == workspace_state().lastwin.get()
                    && (crate::globals::first_tabpage().tp_next.get().is_null()
                        || aall.had_tab == 0)
                {
                    aall.use_firstwin = true;
                } else {
                    let close_b = !buf_hide(&buf) && !buf_is_changed_fn(&buf);
                    win_close(wp.borrow(), close_b, false);
                    if !win_valid(wpnext.opt()) {
                        wpnext = if lastwin().w_floating.get() {
                            workspace_state().lastwin.get()
                        } else {
                            workspace_state().firstwin.get()
                        };
                    }
                }
            }
            wp = wpnext;
        }

        if aall.had_tab == 0 || tpnext.is_null() {
            break;
        }

        if !valid_tabpage(tpnext.opt()) {
            tpnext = workspace_state().first_tabpage.get().clone();
        }
        goto_tabpage_tp(tpnext.opt(), true, true);
    }
}

/// Open up to `count` windows for the files in the argument list `aall->alist` (`arg_all_open_windows`).
fn arg_all_open_windows(aall: &mut ArgAllState, count: i32) {
    let mut tab_drop_empty_window = false;

    if aall.keep_tabs
        && buf_is_empty(&curbuf())
        && curbuf().b_nwindows.get() == 1
        && curbuf().b_ffname.get().is_none()
        && curbuf().b_changed.get() == 0
    {
        aall.use_firstwin = true;
        tab_drop_empty_window = true;
    }

    let mut split_ret = true;
    let mut i: i32 = 0;
    while i < count && !input_state().got_int.get() {
        if is_global_alist(&aall.alist) && i == gargcount() - 1 {
            workspace_state().arg_had_last.set(true);
        }
        if aall.opened[i as usize] > 0 {
            if curwin().w_arg_idx.get() != i {
                for wp in for_all_windows_ptr() {
                    if wp.w_arg_idx.get() == i {
                        if aall.keep_tabs {
                            aall.new_curwin = wp;
                            aall.new_curtab = workspace_state().curtab.get().clone();
                        } else if wp.w_floating.get() {
                            break;
                        } else if wp.frame().fr_parent.get() != curwin().frame().fr_parent.get() {
                            emsg(gettext(E_WINDOW_LAYOUT_CHANGED_UNEXPECTEDLY));
                            i = count;
                            break;
                        } else {
                            win_move_after(&wp, &curwin());
                        }
                        break;
                    }
                }
            }
        } else if split_ret {
            if tab_drop_empty_window && i == count - 1 {
                autocmd_state()
                    .autocmd_no_enter
                    .set(autocmd_state().autocmd_no_enter.get() - (1));
            }
            if !aall.use_firstwin {
                let p_ea_save = opt_vars().p_ea.get();
                opt_vars().p_ea.set(true);
                let ok = win_split(0, WSP_ROOM | WSP_BELOW);
                split_ret = ok;
                opt_vars().p_ea.set(p_ea_save);
                if !ok {
                    i += 1;
                    continue;
                }
            } else {
                autocmd_state()
                    .autocmd_no_leave
                    .set(autocmd_state().autocmd_no_leave.get() - (1));
            }

            curwin().w_arg_idx.set(i);
            if i == 0 {
                aall.new_curwin = crate::globals::curwin();
                aall.new_curtab = workspace_state().curtab.get().clone();
            }
            let entry = aall.alist.al_ga.borrow()[i as usize].clone();
            do_ecmd(
                0,
                alist_name(&entry).as_deref(),
                None,
                None,
                ECMD_ONE,
                (if buf_hide(&curwin().buf()) || buf_is_changed_fn(&curwin().buf()) {
                    ECMD_HIDE
                } else {
                    0
                }) + ECMD_OLDBUF,
                Some(&curwin()),
            );
            if tab_drop_empty_window && i == count - 1 {
                autocmd_state()
                    .autocmd_no_enter
                    .set(autocmd_state().autocmd_no_enter.get() + (1));
            }
            if aall.use_firstwin {
                autocmd_state()
                    .autocmd_no_leave
                    .set(autocmd_state().autocmd_no_leave.get() + (1));
            }
            aall.use_firstwin = false;
        }
        os_breakcheck();

        if aall.had_tab > 0 && (tabpage_index(None) as OptInt) <= opt_vars().p_tpm.get() {
            cmdline_state().set_cmod_tab(9999);
        }
        i += 1;
    }
}

/// Open up to `count` windows, one for each argument (`do_arg_all`).
fn do_arg_all(mut count: i32, forceit: bool, keep_tabs: bool) {
    let prev_arglist_locked = ARGLIST_LOCKED.get();
    debug_assert!(!workspace_state().firstwin.get().is_null());

    let acount = argcount();
    if acount <= 0 {
        return;
    }
    setpcmark();

    let mut aall = ArgAllState {
        alist: win_alist_rc(&curwin()),
        local_alist: curwin().w_alist.get().clone(),
        had_tab: cmdline_state().cmod_tab(),
        keep_tabs,
        forceit,
        use_firstwin: false,
        opened: vec![0u8; acount as usize],
        new_curwin: crate::globals::WinPtr::NULL,
        new_curtab: crate::globals::TabpagePtr::NULL,
    };

    ARGLIST_LOCKED.set(true);

    let new_lu_tp = workspace_state().curtab.get().clone();

    reset_visual_and_resel();

    arg_all_close_unused_windows(&mut aall);

    let opened_len = aall.opened.len() as i32;
    if count > opened_len || count <= 0 {
        count = opened_len;
    }

    autocmd_state()
        .autocmd_no_enter
        .set(autocmd_state().autocmd_no_enter.get() + (1));
    autocmd_state()
        .autocmd_no_leave
        .set(autocmd_state().autocmd_no_leave.get() + (1));
    let last_curwin = curwin();
    let last_curtab = workspace_state().curtab.get().clone();
    win_enter(&lastwin_nofloating(None), false);

    arg_all_open_windows(&mut aall, count);

    drop(aall.local_alist.take());
    ARGLIST_LOCKED.set(prev_arglist_locked);

    autocmd_state()
        .autocmd_no_enter
        .set(autocmd_state().autocmd_no_enter.get() - (1));

    if aall.new_curtab != last_curtab {
        if valid_tabpage(last_curtab.opt()) {
            goto_tabpage_tp(last_curtab.opt(), true, true);
        }
        if win_valid(last_curwin.opt()) {
            win_enter(last_curwin.borrow(), false);
        }
    }
    if valid_tabpage(aall.new_curtab.opt()) {
        goto_tabpage_tp(aall.new_curtab.opt(), true, true);
    }

    if valid_tabpage(new_lu_tp.opt()) {
        workspace_state().lastused_tabpage.set(new_lu_tp);
    }

    if win_valid(aall.new_curwin.opt()) {
        win_enter(aall.new_curwin.borrow(), false);
    }

    autocmd_state()
        .autocmd_no_leave
        .set(autocmd_state().autocmd_no_leave.get() - (1));
}

/// `:all` and `:sall` (`ex_all`).
pub fn ex_all(eap: &mut Exarg) {
    if eap.addr_count == 0 {
        eap.line2 = 9999;
    }
    do_arg_all(eap.line2, eap.forceit, eap.cmdidx == Cmdidx::CmdDrop);
}

/// Concatenate all files in the argument list, separated by spaces (`arg_all`).
pub fn arg_all() -> CString {
    let mut bytes: Vec<u8> = Vec::new();
    let entries = win_alist_rc(&curwin()).al_ga.borrow().clone();
    for entry in &entries[..(argcount() as usize).min(entries.len())] {
        let Some(p) = alist_name(entry) else {
            continue;
        };
        if !bytes.is_empty() {
            bytes.push(b' ');
        }
        for &p_byte in p.to_bytes() {
            let ch = p_byte;
            let escape = ch == b' ' || ch == b'`' || (cfg!(not(windows)) && ch == b'\\');
            if escape {
                bytes.push(b'\\');
            }
            bytes.push(ch);
        }
    }
    CString::new(bytes).unwrap_or_default()
}

/// `argc([window id])` function (`f_argc`).
pub fn f_argc(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if argvars[0].var_type() == VarType::VarUnknown {
        rettv.value = crate::eval::typval::TvValue::Number(argcount() as Varnumber);
    } else if argvars[0].var_type() == VarType::VarNumber && tv_get_number(&argvars[0]) == -1 {
        rettv.value = crate::eval::typval::TvValue::Number(gargcount() as Varnumber);
    } else {
        let wp = find_win_by_nr_or_id(&argvars[0]);
        rettv.value = crate::eval::typval::TvValue::Number(if let Some(wp_ref) = wp {
            wargcount(&wp_ref) as Varnumber
        } else {
            -1
        });
    }
}

/// `argidx()` function (`f_argidx`).
pub fn f_argidx(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(curwin().w_arg_idx.get() as Varnumber);
}

/// `arglistid()` function (`f_arglistid`).
pub fn f_arglistid(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(-1);
    if let Some(wp_ref) = find_tabwin(&argvars[0], &argvars[1]) {
        rettv.value =
            crate::eval::typval::TvValue::Number(win_alist_rc(&wp_ref).id.get() as Varnumber);
    }
}

fn get_arglist_as_rettv(entries: Option<&[Aentry]>, rettv: &mut TypVal) {
    let count = entries.map_or(0, <[Aentry]>::len);
    tv_list_alloc_ret(&mut *rettv, count as isize);
    if let Some(entries) = entries {
        for entry in entries {
            tv_list_append_string(rettv.value.list_ref(), alist_name(entry).as_deref(), -1);
        }
    }
}

/// `argv(nr)` function (`f_argv`).
pub fn f_argv(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if argvars[0].var_type() == VarType::VarUnknown {
        let entries = win_alist_rc(&curwin()).al_ga.borrow().clone();
        get_arglist_as_rettv(Some(&entries), rettv);
        return;
    }

    let entries: Option<Vec<Aentry>> = if argvars[1].var_type() == VarType::VarUnknown {
        Some(win_alist_rc(&curwin()).al_ga.borrow().clone())
    } else if argvars[1].var_type() == VarType::VarNumber && tv_get_number(&argvars[1]) == -1 {
        Some(global_alist_rc().al_ga.borrow().clone())
    } else {
        find_win_by_nr_or_id(&argvars[1]).map(|wp_ref| win_alist_rc(&wp_ref).al_ga.borrow().clone())
    };

    tv_set_string(rettv, None);
    let idx = tv_get_number_chk(&argvars[0], None) as i32;
    if let Some(ref entries) = entries
        && idx >= 0
        && (idx as usize) < entries.len()
    {
        tv_set_string(rettv, alist_name(&entries[idx as usize]).as_deref());
    } else if idx == -1 {
        get_arglist_as_rettv(entries.as_deref(), rettv);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alist_init_and_clear_work() {
        let al = Alist::new();
        assert!(al.al_ga.borrow().is_empty());
        alist_clear(&al);
        assert!(al.al_ga.borrow().is_empty());
    }
}
