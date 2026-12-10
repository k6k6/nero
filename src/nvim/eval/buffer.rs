//! Buffer related builtin functions (`src/nvim/eval/buffer.c`).
#![forbid(unsafe_code)]

use crate::buffer::{
    FileBuf, K_EXTMARK_NO_UNDO, K_MARK_ADJUST_NORMAL, MAXLNUM, SEA_NONE, bt_cmdwin, bt_nofilename,
    bt_prompt, buf_ensure_loaded, buf_get_changedtick, buflist_add, buflist_findlnum,
    buflist_findname_exp, buflist_findnr, buflist_new, first_win_in_tab,
};
use crate::change::{
    ML_DEL_MESSAGE, appended_lines_mark, changed_lines, deleted_lines_buf, deleted_lines_mark,
    inserted_bytes,
};
use crate::context::{CtxSwitch, ctx_restore, ctx_switch};
use crate::cursor::{Colnr, Linenr, check_cursor_col};
use crate::eval::funcs::{get_buf_arg, tv_get_buf, tv_get_buf_from_arg};
use crate::eval::typval::{
    Callback, EvalFuncData, K_CALLBACK_NONE_CONST, TypVal, VarType, Varnumber, callback_free,
    tv_check_str_or_nr, tv_clear, tv_dict_add_dict, tv_dict_add_list, tv_dict_add_nr,
    tv_dict_add_str, tv_dict_alloc, tv_dict_get_bool, tv_get_bool_chk, tv_get_lnum,
    tv_get_lnum_buf, tv_get_string, tv_get_string_chk, tv_list_alloc, tv_list_alloc_ret,
    tv_list_append_dict, tv_list_append_number, tv_list_item_remove, tv_list_len, tv_set_string,
};
use crate::eval::window::win_has_winnr;
use crate::eval::{
    K_LIST_LEN_MAY_KNOW_CONST, callback_call, callback_from_typval, prompt_get_input,
    typval_tostring,
};
use crate::ex_cmds::check_secure;
use crate::extmark::{K_EXTMARK_UNDO, extmark_splice_cols};
use crate::globals::*;
use crate::insert::buf_prompt_text;
use crate::mark::mark_adjust_buf;
use crate::memline::{
    ml_append, ml_append_buf_cstr, ml_delete_buf, ml_delete_flags, ml_get_buf, ml_replace_buf,
    ml_replace_buf_cstr,
};
use crate::r#move::update_topline;
use crate::path::path_with_url;
use crate::sign::{buf_has_signs, get_buffer_signs};
use crate::strings::concat_str;
use crate::undo::{buf_is_changed_fn, u_clearallandblockfree, u_save, u_savesub, u_sync};

pub(crate) const SEA_READONLY: i32 = 4;

struct Cob {
    cob_curwin_save: crate::globals::WinPtr,
    cob_aco: CtxSwitch,
    cob_using_aco: i32,
    cob_save_visual_active: bool,
}

impl Cob {
    const fn new() -> Self {
        Self {
            cob_curwin_save: crate::globals::WinPtr::NULL,
            cob_aco: CtxSwitch::new(),
            cob_using_aco: 0,
            cob_save_visual_active: false,
        }
    }
}

impl Default for Cob {
    fn default() -> Self {
        Self::new()
    }
}

/// Find a buffer by number or exact name (`find_buffer`).
pub fn find_buffer(avar: &mut TypVal) -> Option<crate::globals::BufPtr> {
    let mut buf = crate::globals::BufPtr::NULL;

    if avar.var_type() == VarType::VarNumber {
        buf = crate::globals::BufPtr::from(buflist_findnr(avar.value.number() as i32));
    } else if avar.var_type() == VarType::VarString && !avar.value.string_is_null() {
        buf = crate::globals::BufPtr::from(buflist_findname_exp(avar.value.string_cstr()));
        if buf.is_null() {
            let target = avar.value.string_bytes();
            for bp in for_all_buffers_ptr() {
                if bp.fname_opt().is_some()
                    && (path_with_url(&bp.fname_bytes()) || bt_nofilename(Some(&bp)))
                    && bp.fname_bytes() == target
                {
                    buf = bp;
                    break;
                }
            }
        }
    }
    (!buf.is_null()).then_some(buf)
}

/// If there is a window for `curbuf`, make it the current window (`find_win_for_curbuf`).
fn find_win_for_curbuf() {
    let target = curbuf().with_wininfo(|wininfo| {
        wininfo
            .iter()
            .find(|wip| {
                wip.win_opt()
                    .is_some_and(|w| w.w_buffer.get() == workspace_state().curbuf.get())
            })
            .map(|wip| wip.wi_win.clone())
    });
    if let Some(win) = target {
        set_curwin(win);
    }
}

/// Used before making a change in `buf`, which is not the current one (`change_other_buffer_prepare`).
fn change_other_buffer_prepare(cob: &mut Cob, buf: &FileBuf) {
    let buf_ptr = crate::globals::BufPtr::from(buf);
    *cob = Cob::new();

    cob.cob_save_visual_active = edit_state().visual_global.active.get();
    edit_state().visual_global.active.set(false);
    cob.cob_curwin_save = crate::globals::curwin();
    workspace_state().curbuf.set(buf_ptr.clone());
    find_win_for_curbuf();

    if curwin().w_buffer.get() != buf_ptr {
        workspace_state().curbuf.set(curwin().w_buffer.get());
        ctx_switch(&mut cob.cob_aco, None, None, Some(buf), 0);
        cob.cob_using_aco = 1;
    }
}

fn change_other_buffer_restore(cob: &mut Cob) {
    if cob.cob_using_aco != 0 {
        ctx_restore(&mut cob.cob_aco);
    } else {
        set_curwin(cob.cob_curwin_save.clone());
        workspace_state().curbuf.set(curwin().w_buffer.get());
    }
    edit_state()
        .visual_global
        .active
        .set(cob.cob_save_visual_active);
}

/// Set line or list of lines in buffer `buf` to `lines` (`set_buffer_lines`).
fn set_buffer_lines(
    buf: Option<&FileBuf>,
    lnum_arg: Linenr,
    append: bool,
    lines: &mut TypVal,
    rettv: &mut TypVal,
) {
    let mut lnum = lnum_arg + if append { 1 } else { 0 };
    let mut added: i32 = 0;

    let Some(buf) = buf else {
        rettv.value = crate::eval::typval::TvValue::Number(1); // FAIL
        return;
    };
    let buf_ptr = crate::globals::BufPtr::from(buf);
    let is_curbuf = buf_ptr == workspace_state().curbuf.get().as_ptr();
    if (!is_curbuf && buf.b_ml.ml_mfp.borrow().is_none()) || lnum < 1 {
        rettv.value = crate::eval::typval::TvValue::Number(1); // FAIL
        return;
    }

    let mut cob = Cob::new();
    if !is_curbuf {
        change_other_buffer_prepare(&mut cob, buf);
    }

    let append_lnum = if append {
        lnum - 1
    } else {
        curbuf().b_ml.ml_line_count.get()
    };

    let mut l = crate::eval::typval::ListId::NULL;
    let mut li = crate::eval::typval::ListitemId::NULL;
    let mut line: Option<std::ffi::CString> = None;
    if lines.var_type() == VarType::VarList {
        l = lines.value.list();
        if l.is_null() || tv_list_len(l.opt()) == 0 {
            if !is_curbuf {
                change_other_buffer_restore(&mut cob);
            }
            return;
        }

        li = l.lv_first.get();
    } else {
        line = Some(typval_tostring(Some(lines), false));
    }

    loop {
        if lines.var_type() == VarType::VarList {
            if li.is_null() {
                break;
            }

            let mut item_tv = li.tv().clone();
            line = Some(typval_tostring(Some(&mut item_tv), false));

            li = li.li_next.get();
        }

        rettv.value = crate::eval::typval::TvValue::Number(1); // FAIL
        let Some(line_cstring) = line.take() else {
            break;
        };
        if lnum > curbuf().b_ml.ml_line_count.get() + 1 {
            break;
        }

        if edit_state().u_sync_once.get() == 2 {
            edit_state().u_sync_once.set(1);
            u_sync(&curbuf(), true);
        }

        if !append && lnum <= curbuf().b_ml.ml_line_count.get() {
            let new_len = line_cstring.to_bytes().len() as i32;
            if u_savesub(lnum) {
                let old_len = crate::memline::ml_get_len(lnum);
                if ml_replace_buf_cstr(
                    &curbuf(),
                    lnum,
                    crate::option_vars::RcCStr::from_cstring(line_cstring),
                ) {
                    inserted_bytes(lnum, 0, old_len, new_len);
                    if is_curbuf && lnum == curwin().w_cursor.get().lnum {
                        check_cursor_col(&curwin());
                    }
                    rettv.value = crate::eval::typval::TvValue::Number(0); // OK
                }
            }
        } else if added > 0 || u_save(lnum - 1, lnum) {
            added += 1;
            if ml_append_buf_cstr(
                &curbuf(),
                lnum - 1,
                crate::option_vars::RcCStr::from_cstring(line_cstring),
                false,
            ) {
                rettv.value = crate::eval::typval::TvValue::Number(0); // OK
            }
        }

        if l.is_null() {
            break;
        }
        lnum += 1;
    }
    drop(line);

    if added > 0 {
        appended_lines_mark(append_lnum, added);

        for tp in for_all_tabpages_ptr() {
            for wp in win_iter_ptr(first_win_in_tab(&tp)) {
                if wp.w_buffer.get() == buf_ptr
                    && (wp.w_buffer.get() != workspace_state().curbuf.get() || wp == curwin())
                    && wp.w_cursor.get().lnum > append_lnum
                {
                    wp.w_cursor.add_lnum(added as Linenr);
                }
            }
        }
        check_cursor_col(&curwin());
        update_topline(&curwin());
    }

    if !is_curbuf {
        change_other_buffer_restore(&mut cob);
    }
}

/// `append(lnum, string/list)` function (`f_append`).
pub fn f_append(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let did_emsg_before = msg_state().did_emsg.get();
    let lnum = tv_get_lnum(&argvars[0]);
    if msg_state().did_emsg.get() == did_emsg_before {
        set_buffer_lines(
            workspace_state().curbuf.get().opt(),
            lnum,
            true,
            &mut argvars[1],
            rettv,
        );
    } else {
        rettv.value = crate::eval::typval::TvValue::Number(1);
    }
}

/// Set or append lines to a buffer (`buf_set_append_line`).
fn buf_set_append_line(argvars: &mut [TypVal], rettv: &mut TypVal, append: bool) {
    let did_emsg_before = msg_state().did_emsg.get();
    let Some(buf) = tv_get_buf(&mut argvars[0], 0) else {
        rettv.value = crate::eval::typval::TvValue::Number(1); // FAIL
        return;
    };
    let lnum = tv_get_lnum_buf(&argvars[1], Some(&buf));
    if msg_state().did_emsg.get() == did_emsg_before {
        set_buffer_lines(Some(&buf), lnum, append, &mut argvars[2], rettv);
    } else {
        rettv.value = crate::eval::typval::TvValue::Number(1);
    }
}

/// `appendbufline(buf, lnum, string/list)` function (`f_appendbufline`).
pub fn f_appendbufline(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    buf_set_append_line(argvars, rettv, true);
}

/// Trim lines above the prompt to enforce `'scrollback'` limit (`prompt_trim_scrollback`).
fn prompt_trim_scrollback(buf: &FileBuf) {
    if buf.b_p_scbk.get() <= 0 {
        return;
    }

    let prompt_line = buf.b_prompt_start.mark.get().lnum;
    let above_prompt = prompt_line - 1;
    if above_prompt <= buf.b_p_scbk.get() as Linenr {
        return;
    }

    let to_delete = above_prompt - buf.b_p_scbk.get() as Linenr;
    for _ in 0..to_delete {
        ml_delete_buf(buf, 1, false);
    }
    mark_adjust_buf(
        buf,
        1,
        to_delete,
        MAXLNUM,
        -to_delete,
        true,
        K_MARK_ADJUST_NORMAL,
        K_EXTMARK_UNDO,
    );
    deleted_lines_buf(buf, 1, to_delete);

    for tp in for_all_tabpages_ptr() {
        for wp in win_iter_ptr(first_win_in_tab(&tp)) {
            if wp.w_buffer.get() == buf {
                wp.w_cursor
                    .set_lnum(if wp.w_cursor.get().lnum <= to_delete {
                        1
                    } else {
                        wp.w_cursor.get().lnum - to_delete
                    });
                if wp.w_cursor.get().lnum > wp.buf().b_ml.ml_line_count.get() {
                    wp.w_cursor.set_lnum(wp.buf().b_ml.ml_line_count.get());
                }
            }
        }
    }
    check_cursor_col(&curwin());
}

/// Invokes the user-defined callback defined for the current prompt-buffer (`prompt_invoke_callback`).
pub fn prompt_invoke_callback() {
    let lnum = curbuf().b_ml.ml_line_count.get();
    let Some(user_input) = prompt_get_input(&curbuf()) else {
        return;
    };

    ml_append(lnum, (c"").to_bytes(), 0, false);
    appended_lines_mark(lnum, 1);
    curwin().w_cursor.set_lnum(lnum + 1);
    curwin().w_cursor.set_col(0);
    curbuf().b_prompt_start.mark.set_lnum(lnum + 1);

    if curbuf().b_prompt_callback.cb_type() != K_CALLBACK_NONE_CONST {
        let mut rettv = TypVal {
            v_lock: 0,
            value: crate::eval::typval::TvValue::Unknown,
        };
        let mut argv = [
            TypVal {
                v_lock: 0,
                value: crate::eval::typval::TvValue::Unknown,
            },
            TypVal {
                v_lock: 0,
                value: crate::eval::typval::TvValue::Unknown,
            },
        ];
        tv_set_string(&mut argv[0], Some(user_input.as_c_str()));

        callback_call(&curbuf().b_prompt_callback, 1, &mut argv, &mut rettv);
        tv_clear(&mut argv[0]);
        tv_clear(&mut rettv);
    }

    u_clearallandblockfree(&curbuf());

    curbuf()
        .b_prompt_start
        .mark
        .set_lnum(curbuf().b_ml.ml_line_count.get());
    curbuf().b_prompt_append_new_line.set(true);

    prompt_trim_scrollback(&curbuf());
}

/// Return true when the interrupt callback was invoked (`invoke_prompt_interrupt`).
pub fn invoke_prompt_interrupt() -> bool {
    if curbuf().b_prompt_interrupt.cb_type() == K_CALLBACK_NONE_CONST {
        return false;
    }
    let mut rettv = TypVal {
        v_lock: 0,
        value: crate::eval::typval::TvValue::Unknown,
    };
    let mut argv = [TypVal {
        v_lock: 0,
        value: crate::eval::typval::TvValue::Unknown,
    }];

    let ret = callback_call(&curbuf().b_prompt_interrupt, 0, &mut argv, &mut rettv);
    tv_clear(&mut rettv);
    ret
}

/// `prompt_appendbuf({buffer}, string/list)` function (`f_prompt_appendbuf`).
pub fn f_prompt_appendbuf(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let did_emsg_before = msg_state().did_emsg.get();

    rettv.value = crate::eval::typval::TvValue::Number(1);

    let Some(buf_ref) = tv_get_buf_from_arg(&mut argvars[0]) else {
        return;
    };
    let buf = buf_ref;
    if !bt_prompt(buf.opt()) {
        return;
    }

    let lnum = (buf.b_prompt_start.mark.get().lnum - 1).max(0);
    let lines = &mut argvars[1];
    let mut did_concat = false;

    if !buf.b_prompt_append_new_line.get() {
        let text = if lnum > 0 {
            ml_get_buf(buf.borrow(), lnum)
        } else {
            crate::option_vars::RcCStr::EMPTY
        };
        if lines.var_type() == VarType::VarList {
            let l = lines.value.list();
            if !l.is_null() && tv_list_len(l.opt()) > 0 {
                let li = l.lv_first.get();
                let new_str = {
                    let li_tv = li.tv();
                    let str_ = tv_get_string(&li_tv);
                    concat_str(text.to_bytes(), str_.to_bytes())
                };
                crate::eval::typval::tv_set_string(&mut li.tv_mut(), Some(new_str.as_c_str()));
                did_concat = true;
            }
        } else if lines.var_type() == VarType::VarString {
            let str_ = tv_get_string(&*lines);
            let new_str = concat_str(text.to_bytes(), str_.to_bytes());
            crate::eval::typval::tv_set_string(&mut *lines, Some(new_str.as_c_str()));
        }
    }

    if msg_state().did_emsg.get() == did_emsg_before {
        if did_concat && tv_list_len(lines.value.list().opt()) > 1 {
            let l = lines.value.list();
            let li = l.lv_first.get();
            let mut first_tv = li.tv().clone();

            set_buffer_lines(buf.opt(), lnum, false, &mut first_tv, &mut *rettv);

            if rettv.value.number() == 0 {
                tv_list_item_remove(&l, &li);

                set_buffer_lines(buf.opt(), lnum, true, &mut *lines, &mut *rettv);
            }
        } else {
            let append_new = buf.b_prompt_append_new_line.get();
            set_buffer_lines(buf.opt(), lnum, append_new, &mut *lines, &mut *rettv);
        }
    }

    if rettv.value.number() == 0 {
        buf.b_prompt_append_new_line.set(false);

        if lines.var_type() == VarType::VarList {
            let l = lines.value.list();
            if !l.is_null() && tv_list_len(l.opt()) > 0 {
                let li = l.lv_last.get();
                let li_tv = li.tv();
                let str_ = tv_get_string(&li_tv);
                let bytes = str_.to_bytes();
                if bytes.last() == Some(&b'\n') {
                    buf.b_prompt_append_new_line.set(true);
                }
            }
        } else if lines.var_type() == VarType::VarString {
            let str_ = tv_get_string(&*lines);
            let bytes = str_.to_bytes();
            if bytes.last() == Some(&b'\n') {
                buf.b_prompt_append_new_line.set(true);
            }
        }

        prompt_trim_scrollback(buf.borrow());
    }
}

/// `bufadd(expr)` function (`f_bufadd`).
pub fn f_bufadd(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let name = tv_get_string(&argvars[0]);
    rettv.value = crate::eval::typval::TvValue::Number(buflist_add(
        (!name.is_empty()).then_some(&name),
        0,
    ) as Varnumber);
}

/// `bufexists(expr)` function (`f_bufexists`).
pub fn f_bufexists(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(
        find_buffer(&mut argvars[0]).is_some(),
    ));
}

/// `buflisted(expr)` function (`f_buflisted`).
pub fn f_buflisted(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let buf = find_buffer(&mut argvars[0]);
    rettv.value =
        crate::eval::typval::TvValue::Number(Varnumber::from(buf.is_some_and(|b| b.b_p_bl.get())));
}

/// `bufload(expr)` function (`f_bufload`).
pub fn f_bufload(argvars: &mut [TypVal], _unused: &mut TypVal, _fptr: EvalFuncData) {
    if let Some(buf) = get_buf_arg(&mut argvars[0]) {
        if workspace_state().swap_exists_action.get() != SEA_READONLY {
            workspace_state().swap_exists_action.set(SEA_NONE);
        }
        buf_ensure_loaded(&buf);
    }
}

/// `bufloaded(expr)` function (`f_bufloaded`).
pub fn f_bufloaded(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let buf = find_buffer(&mut argvars[0]);
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(
        buf.is_some_and(|b| b.b_ml.ml_mfp.borrow().is_some()),
    ));
}

/// `bufname(expr)` function (`f_bufname`).
pub fn f_bufname(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    tv_set_string(rettv, None);
    let buf = if argvars[0].var_type() == VarType::VarUnknown {
        workspace_state().curbuf.get()
    } else {
        crate::globals::BufPtr::from(tv_get_buf_from_arg(&mut argvars[0]))
    };
    if let Some(buf) = buf.opt()
        && buf.fname_opt().is_some()
    {
        tv_set_string(rettv, buf.fname_opt().as_deref());
    }
}

/// `bufnr(expr)` function (`f_bufnr`).
pub fn f_bufnr(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut error = false;

    rettv.value = crate::eval::typval::TvValue::Number(-1);

    let mut buf = if argvars[0].var_type() == VarType::VarUnknown {
        workspace_state().curbuf.get()
    } else {
        if !tv_check_str_or_nr(&argvars[0]) {
            return;
        }
        let _emsg_off = msg_state().suppress_emsg();
        crate::globals::BufPtr::from(tv_get_buf(&mut argvars[0], 0))
    };

    if buf.is_null()
        && argvars[1].var_type() != VarType::VarUnknown
        && tv_get_bool_chk(&argvars[1], Some(&mut error)) != 0
        && !error
        && let Some(name) = tv_get_string_chk(&argvars[0])
    {
        buf = crate::globals::BufPtr::from(buflist_new(Some(&name), None, 1, 0));
    }

    if let Some(buf_ref) = buf.opt() {
        rettv.value = crate::eval::typval::TvValue::Number(buf_ref.b_fnum.get() as Varnumber);
    }
}

fn buf_win_common(argvars: &mut [TypVal], rettv: &mut TypVal, get_nr: bool) {
    let buf = crate::globals::BufPtr::from(tv_get_buf_from_arg(&mut argvars[0]));
    if buf.is_null() {
        rettv.value = crate::eval::typval::TvValue::Number(-1);
        return;
    }

    let mut winnr: i32 = 0;
    let mut winid: i32 = 0;
    let mut found_buf = false;
    for wp in for_all_windows_ptr() {
        winnr += i32::from(win_has_winnr(&wp, &curtab()));
        if wp.w_buffer.get() == buf && (!get_nr || win_has_winnr(&wp, &curtab())) {
            found_buf = true;
            winid = wp.handle;
            break;
        }
    }
    rettv.value = crate::eval::typval::TvValue::Number(if found_buf {
        (if get_nr { winnr } else { winid }) as Varnumber
    } else {
        -1
    });
}

/// `bufwinid(nr)` function (`f_bufwinid`).
pub fn f_bufwinid(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    buf_win_common(argvars, rettv, false);
}

/// `bufwinnr(nr)` function (`f_bufwinnr`).
pub fn f_bufwinnr(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    buf_win_common(argvars, rettv, true);
}

/// `deletebufline()` function (`f_deletebufline`).
pub fn f_deletebufline(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let did_emsg_before = msg_state().did_emsg.get();
    rettv.value = crate::eval::typval::TvValue::Number(1); // FAIL by default
    let Some(buf) = tv_get_buf(&mut argvars[0], 0) else {
        return;
    };

    let first = tv_get_lnum_buf(&argvars[1], Some(&buf));
    if msg_state().did_emsg.get() > did_emsg_before {
        return;
    }
    let mut last = if argvars[2].var_type() != VarType::VarUnknown {
        tv_get_lnum_buf(&argvars[2], Some(&buf))
    } else {
        first
    };

    if buf.b_ml.ml_mfp.borrow().is_none()
        || first < 1
        || first > buf.b_ml.ml_line_count.get()
        || last < first
    {
        return;
    }

    let buf_ptr = buf.clone();
    let is_curbuf = workspace_state().curbuf.get() == buf_ptr;
    let mut cob = Cob::new();
    if !is_curbuf {
        change_other_buffer_prepare(&mut cob, &buf);
    }

    if last > curbuf().b_ml.ml_line_count.get() {
        last = curbuf().b_ml.ml_line_count.get();
    }
    let count: i32 = last - first + 1;

    if edit_state().u_sync_once.get() == 2 {
        edit_state().u_sync_once.set(1);
        u_sync(&curbuf(), true);
    }

    if u_save(first - 1, last + 1) {
        for _ in first..=last {
            ml_delete_flags(first, ML_DEL_MESSAGE);
        }

        for tp in for_all_tabpages_ptr() {
            for wp in win_iter_ptr(first_win_in_tab(&tp)) {
                if wp.w_buffer.get() == buf_ptr {
                    if wp.w_cursor.get().lnum > last {
                        wp.w_cursor.sub_lnum(count as Linenr);
                    } else if wp.w_cursor.get().lnum > first {
                        wp.w_cursor.set_lnum(first);
                    }
                    if wp.w_cursor.get().lnum > wp.buf().b_ml.ml_line_count.get() {
                        wp.w_cursor.set_lnum(wp.buf().b_ml.ml_line_count.get());
                    }
                }
            }
        }
        check_cursor_col(&curwin());
        deleted_lines_mark(first, count);
        rettv.value = crate::eval::typval::TvValue::Number(0); // OK
    }

    if !is_curbuf {
        change_other_buffer_restore(&mut cob);
    }
}

/// Buffer options, variables and other attributes in a dictionary (`get_buffer_info`).
fn get_buffer_info(buf: &FileBuf) -> crate::eval::typval::DictId {
    let dict = tv_dict_alloc();

    tv_dict_add_nr(&dict, c"bufnr", buf.b_fnum.get() as Varnumber);
    tv_dict_add_str(&dict, c"name", Some(&buf.ffname_cstr()));
    let lnum = if workspace_state().curbuf.get() == buf {
        curwin().w_cursor.get().lnum
    } else {
        buflist_findlnum(buf)
    };
    tv_dict_add_nr(&dict, c"lnum", lnum as Varnumber);
    tv_dict_add_nr(
        &dict,
        c"linecount",
        buf.b_ml.ml_line_count.get() as Varnumber,
    );
    tv_dict_add_nr(
        &dict,
        c"loaded",
        Varnumber::from(buf.b_ml.ml_mfp.borrow().is_some()),
    );
    tv_dict_add_nr(&dict, c"listed", buf.b_p_bl.get() as Varnumber);
    tv_dict_add_nr(&dict, c"changed", Varnumber::from(buf_is_changed_fn(buf)));
    tv_dict_add_nr(&dict, c"changedtick", buf_get_changedtick(buf));
    tv_dict_add_nr(
        &dict,
        c"hidden",
        Varnumber::from(buf.b_ml.ml_mfp.borrow().is_some() && buf.b_nwindows.get() == 0),
    );
    tv_dict_add_nr(&dict, c"command", Varnumber::from(bt_cmdwin(Some(buf))));

    tv_dict_add_dict(&dict, c"variables", Some(&buf.b_vars()));

    let windows = tv_list_alloc(K_LIST_LEN_MAY_KNOW_CONST);
    for tp in for_all_tabpages_ptr() {
        for wp in win_iter_ptr(first_win_in_tab(&tp)) {
            if wp.w_buffer.get() == buf {
                tv_list_append_number(&windows, wp.handle as Varnumber);
            }
        }
    }
    tv_dict_add_list(&dict, c"windows", Some(&windows));

    if buf_has_signs(buf) {
        tv_dict_add_list(&dict, c"signs", Some(&get_buffer_signs(buf)));
    }

    tv_dict_add_nr(&dict, c"lastused", buf.b_last_used.get());

    dict
}

/// `getbufinfo()` function (`f_getbufinfo`).
pub fn f_getbufinfo(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut argbuf = crate::globals::BufPtr::NULL;
    let mut filtered = false;
    let mut sel_buflisted = false;
    let mut sel_bufloaded = false;
    let mut sel_bufmodified = false;

    tv_list_alloc_ret(rettv, K_LIST_LEN_MAY_KNOW_CONST);

    if argvars[0].var_type() == VarType::VarDict {
        if let Some(sel_d) = argvars[0].value.dict_opt() {
            filtered = true;
            sel_buflisted = tv_dict_get_bool(Some(sel_d), c"buflisted", 0) != 0;
            sel_bufloaded = tv_dict_get_bool(Some(sel_d), c"bufloaded", 0) != 0;
            sel_bufmodified = tv_dict_get_bool(Some(sel_d), c"bufmodified", 0) != 0;
        }
    } else if argvars[0].var_type() != VarType::VarUnknown {
        argbuf = crate::globals::BufPtr::from(tv_get_buf_from_arg(&mut argvars[0]));
        if argbuf.is_null() {
            return;
        }
    }

    for buf in for_all_buffers_ptr() {
        if !argbuf.is_null() && argbuf != buf {
            continue;
        }
        if filtered
            && ((sel_bufloaded && buf.b_ml.ml_mfp.borrow().is_none())
                || (sel_buflisted && !buf.b_p_bl.get())
                || (sel_bufmodified && buf.b_changed.get() == 0))
        {
            continue;
        }

        let d = get_buffer_info(&buf);
        tv_list_append_dict(rettv.value.list_ref(), Some(&d));
        if !argbuf.is_null() {
            return;
        }
    }
}

/// Get line or list of lines from buffer `buf` into `rettv` (`get_buffer_lines`).
fn get_buffer_lines(
    buf: Option<&FileBuf>,
    mut start: Linenr,
    mut end: Linenr,
    retlist: bool,
    rettv: &mut TypVal,
) {
    rettv.value = crate::eval::typval::TvValue::empty(if retlist {
        VarType::VarList
    } else {
        VarType::VarString
    });
    if buf.is_none() || buf.unwrap().b_ml.ml_mfp.borrow().is_none() || start < 0 || end < start {
        if retlist {
            tv_list_alloc_ret(&mut *rettv, 0);
        }
        return;
    }

    if retlist {
        if start < 1 {
            start = 1;
        }
        if end > buf.unwrap().b_ml.ml_line_count.get() {
            end = buf.unwrap().b_ml.ml_line_count.get();
        }
        tv_list_alloc_ret(&mut *rettv, (end - start + 1) as isize);
        while start <= end {
            crate::memline::with_ml_buf_line(buf.unwrap(), start, |line_bytes| {
                crate::eval::typval::tv_list_append_bytes(rettv.value.list_ref(), line_bytes);
            });
            start += 1;
        }
    } else if start >= 1 && start <= buf.unwrap().b_ml.ml_line_count.get() {
        crate::memline::with_ml_buf_line(buf.unwrap(), start, |line_bytes| {
            crate::eval::typval::tv_set_string_len(&mut *rettv, Some(line_bytes));
        });
    } else {
        rettv.value = crate::eval::typval::TvValue::NULL_STRING;
    }
}

fn getbufline(argvars: &mut [TypVal], rettv: &mut TypVal, retlist: bool) {
    let mut lnum: Linenr = 1;
    let mut end: Linenr = 1;
    let did_emsg_before = msg_state().did_emsg.get();
    let buf = tv_get_buf_from_arg(&mut argvars[0]);
    if let Some(ref buf_ref) = buf {
        lnum = tv_get_lnum_buf(&argvars[1], Some(buf_ref));
        if msg_state().did_emsg.get() > did_emsg_before {
            return;
        }
        end = if argvars[2].var_type() == VarType::VarUnknown {
            lnum
        } else {
            tv_get_lnum_buf(&argvars[2], Some(buf_ref))
        };
    }

    get_buffer_lines(buf.as_deref(), lnum, end, retlist, &mut *rettv);
}

/// `getbufline()` function (`f_getbufline`).
pub fn f_getbufline(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    getbufline(argvars, &mut *rettv, true);
}

/// `getbufoneline()` function (`f_getbufoneline`).
pub fn f_getbufoneline(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    getbufline(argvars, &mut *rettv, false);
}

/// `getline(lnum, [end])` function (`f_getline`).
pub fn f_getline(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let lnum = tv_get_lnum(&argvars[0]);
    let (end, retlist) = if argvars[1].var_type() == VarType::VarUnknown {
        (lnum, false)
    } else {
        (tv_get_lnum(&argvars[1]), true)
    };

    get_buffer_lines(
        Some(&crate::globals::curbuf()),
        lnum,
        end,
        retlist,
        &mut *rettv,
    );
}

/// `setbufline()` function (`f_setbufline`).
pub fn f_setbufline(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    buf_set_append_line(argvars, rettv, false);
}

/// `setline()` function (`f_setline`).
pub fn f_setline(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let did_emsg_before = msg_state().did_emsg.get();
    let lnum = tv_get_lnum(&argvars[0]);
    if msg_state().did_emsg.get() == did_emsg_before {
        set_buffer_lines(
            workspace_state().curbuf.get().opt(),
            lnum,
            false,
            &mut argvars[1],
            rettv,
        );
    } else {
        rettv.value = crate::eval::typval::TvValue::Number(1);
    }
}

/// `prompt_setcallback({buffer}, {callback})` function (`f_prompt_setcallback`).
pub fn f_prompt_setcallback(argvars: &mut [TypVal], _rettv: &mut TypVal, _fptr: EvalFuncData) {
    let prompt_callback = Callback::NONE;

    if check_secure() {
        return;
    }
    let Some(buf) = tv_get_buf(&mut argvars[0], 0) else {
        return;
    };

    if !callback_from_typval(&prompt_callback, &argvars[1]) {
        return;
    }

    callback_free(&buf.b_prompt_callback);
    buf.b_prompt_callback.data.set(prompt_callback.data.get());
}

/// `prompt_setinterrupt({buffer}, {callback})` function (`f_prompt_setinterrupt`).
pub fn f_prompt_setinterrupt(argvars: &mut [TypVal], _rettv: &mut TypVal, _fptr: EvalFuncData) {
    let interrupt_callback = Callback::NONE;

    if check_secure() {
        return;
    }
    let Some(buf) = tv_get_buf(&mut argvars[0], 0) else {
        return;
    };

    if !callback_from_typval(&interrupt_callback, &argvars[1]) {
        return;
    }

    callback_free(&buf.b_prompt_interrupt);
    buf.b_prompt_interrupt
        .data
        .set(interrupt_callback.data.get());
}

/// `prompt_getprompt({buffer})` function (`f_prompt_getprompt`).
pub fn f_prompt_getprompt(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    tv_set_string(rettv, None);

    let Some(buf) = tv_get_buf_from_arg(&mut argvars[0]) else {
        return;
    };
    if !bt_prompt(Some(&buf)) {
        return;
    }

    tv_set_string(rettv, Some(&buf_prompt_text(&buf)));
}

/// `prompt_getinput({buffer})` function (`f_prompt_getinput`).
pub fn f_prompt_getinput(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    tv_set_string(rettv, None);

    let Some(buf) = tv_get_buf_from_arg(&mut argvars[0]) else {
        return;
    };
    if !bt_prompt(Some(&buf)) {
        return;
    }

    tv_set_string(rettv, prompt_get_input(&buf).as_deref());
}

/// `prompt_setprompt({buffer}, {text})` function (`f_prompt_setprompt`).
pub fn f_prompt_setprompt(argvars: &mut [TypVal], _rettv: &mut TypVal, _fptr: EvalFuncData) {
    if check_secure() {
        return;
    }
    let Some(buf) = tv_get_buf(&mut argvars[0], 0) else {
        return;
    };

    let new_prompt = tv_get_string(&argvars[1]);
    let new_prompt_len = new_prompt.to_bytes().len() as i32;

    if bt_prompt(Some(&buf)) && buf.b_ml.ml_mfp.borrow().is_some() {
        let cur_lnum = buf.b_prompt_start.mark.get().lnum;
        if cur_lnum < 1 || cur_lnum > curbuf().b_ml.ml_line_count.get() {
            buf.b_prompt_start
                .mark
                .set_lnum(cur_lnum.min(buf.b_ml.ml_line_count.get()).max(1));
            curbuf().b_prompt_append_new_line.set(true);
        }

        let prompt_pos = buf.b_prompt_start.mark.get();
        let prompt_lno = prompt_pos.lnum;
        let mark_col = prompt_pos.col;
        let old_prompt = buf_prompt_text(&buf);
        let old_prompt_bytes = old_prompt.to_bytes();
        let old_prompt_len = old_prompt_bytes.len() as i32;
        let mut cursor_col = curwin().w_cursor.get().col;

        let old_line_slice = crate::memline::ml_get_buf_slice(&buf, prompt_lno);
        let old_line_len = old_line_slice.len() as Colnr;
        let prefix_matches = mark_col >= old_prompt_len
            && mark_col <= old_line_len
            && old_line_slice
                .get((mark_col - old_prompt_len) as usize..mark_col as usize)
                .is_some_and(|s| s == old_prompt_bytes);

        if !prefix_matches {
            ml_replace_buf(&buf, prompt_lno, new_prompt.to_bytes(), true, false);
            extmark_splice_cols(
                &buf,
                prompt_lno - 1,
                0,
                old_line_len,
                new_prompt_len,
                K_EXTMARK_NO_UNDO,
            );
            cursor_col = new_prompt_len;
        } else {
            let mut new_vec = new_prompt.to_bytes().to_vec();
            if let Some(tail) = old_line_slice.get(mark_col as usize..) {
                new_vec.extend_from_slice(tail);
            }
            let new_line = crate::memory::bytes_to_cstring(&new_vec);
            let _ = ml_replace_buf(&buf, prompt_lno, new_line.to_bytes(), true, false);
            extmark_splice_cols(
                &buf,
                prompt_lno - 1,
                0,
                mark_col,
                new_prompt_len,
                K_EXTMARK_NO_UNDO,
            );
            cursor_col += new_prompt_len - mark_col;
        }

        if curwin().w_buffer.get() == buf && curwin().w_cursor.get().lnum == prompt_lno {
            curwin().w_cursor.set_col(cursor_col);
            check_cursor_col(&curwin());
        }
        changed_lines(&buf, prompt_lno, 0, prompt_lno + 1, 0, true);
        u_clearallandblockfree(&buf);
    }

    buf.b_prompt_text.set(Some(new_prompt.into_owned()));
    buf.b_prompt_start.mark.set_col(new_prompt_len as Colnr);
}
