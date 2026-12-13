#![forbid(unsafe_code)]

//! Functions for executing an Ex command line (`src/nvim/ex_docmd.c`).

mod parsed_lines;

pub(crate) use parsed_lines::FuncLines;

use crate::api::command::is_user_cmdidx;
#[cfg(windows)]
use crate::api::private::helpers::api_free_object;
use crate::api::private::helpers::{
    HLF_E, boolean_obj, cstr_as_obj, cstr_as_string, error_init, error_set, integer_obj,
};
use crate::api::private::validate::{Array, Dict, KeyValuePair, Object};
use crate::api::ui::{
    remote_ui_attached, remote_ui_connect, remote_ui_restart, ui_detach_channel, ui_detach_others,
};
use crate::api::vimscript::nvim_command;
use crate::arglist::{
    CCGD_AW, CCGD_EXCMD, CCGD_FORCEIT, CCGD_MULTWIN, ML_EMPTY, arg_all, argcount, check_arg_idx,
    ex_all, ex_argadd, ex_argdedupe, ex_argdelete, ex_argedit, ex_args, ex_argument, ex_last,
    ex_next, ex_previous, ex_rewind,
};
use crate::autocmd::{
    DOCMD_NOWAIT, DOCMD_REPEAT, DOCMD_VERBOSE, EVENT_CHANINFO, EVENT_CMDUNDEFINED, EVENT_EXITPRE,
    EVENT_QUITPRE, EVENT_TABNEWENTERED, HLF_T, K_OPT_EVENTIGNORE, PROF_YES, apply_autocmds,
    apply_autocmds_win, check_nomodeline, do_augroup, do_autocmd, do_doautocmd, ex_doautoall,
    has_event, may_trigger_vim_suspend_resume,
};
use crate::buffer::{
    BF_DUMMY, Bufref, DOBUF_CURRENT, DOBUF_DEL, DOBUF_FIRST, DOBUF_LAST, DOBUF_MOD, DOBUF_UNLOAD,
    DOBUF_WIPE, MAXLNUM, bt_prompt, bt_quickfix, buf_hide, buf_spname, buflist_findnr,
    buflist_findpat, buflist_list, bufref_valid, do_bufdel, do_modelines, ex_buffer_all,
    get_highest_fnum, goto_buffer, maketitle, no_write_message, otherfile, set_bufref, setaltfname,
    setfname,
};
use crate::channel::{
    CallbackReader, K_CHANNEL_STDIN_PIPE_CONST, channel_event, channel_job_start,
};
use crate::charset::{
    CTRL_V_CONST, ascii_isalnum, ascii_isdigit, ascii_isspace, ascii_isupper, ascii_iswhite,
    backslash_halve, getdigits, getdigits_int, getdigits_int32, skipdigits_len,
    skiptowhite_esc_len, skipwhite_slice,
};
use crate::clipboard::{end_batch_changes, start_batch_changes};
use crate::cmdexpand::{
    CmdAddr, Cmdidx, CompleteListItemGetter, EX_NOTRLCOM, EXPAND_FILES, EXPAND_NOTHING,
    K_UICMDLINE, LineGetter, WILD_ADD_SLASH, WILD_EXPAND_FREE, WILD_ICASE, WILD_LIST_NOTFOUND,
    WILD_NOERROR, expand_generic, expand_one,
};
use crate::cmdhist::ex_history;
use crate::context::{CdCause, ctx_did_chdir, is_ctx_win};
use crate::cursor::{CursorPos, Linenr, check_cursor, check_cursor_col};
use crate::debugger::{
    dbg_breakpoint, dbg_check_breakpoint, dbg_find_breakpoint, do_debug, ex_breakadd, ex_breakdel,
    ex_breaklist, ex_debug, ex_debuggreedy,
};
use crate::dialog::{VIM_YES, ask_yesno, vim_dialog_yesno};
use crate::diff::{
    ex_diffgetput, ex_diffoff, ex_diffpatch, ex_diffsplit, ex_diffthis, ex_diffupdate,
};
use crate::digraph::{
    K_BOOL_VAR_FALSE_CONST, K_BOOL_VAR_TRUE_CONST, ex_loadkeymap, listdigraphs, putdigraph,
};
use crate::drawscreen::{
    UPD_CLEAR, UPD_INVERTED, UPD_NOT_VALID, UPD_SOME_VALID, UPD_VALID, clearmode, redraw_all_later,
    redraw_curbuf_later, redraw_later, redraw_statuslines, screen_resize, setcursor_mayforce,
    showmode, status_redraw_all, status_redraw_curbuf, update_screen,
};
use crate::eval::fs::{
    K_CD_SCOPE_BUFFER, K_CD_SCOPE_TABPAGE, K_CD_SCOPE_WINDOW, VALID_HEAD, VALID_PATH, modify_fname,
};
use crate::eval::funcs::{
    DOCMD_KEYTYPED, MT_LINE_WISE, RE_SEARCH, SEARCH_KEEP, VIM_QUESTION, create_environment,
};
use crate::eval::typval::{
    BoolVarValue, Callback, EvalFuncData, TvValue, TypVal, VarType, callback_free, tv_clear,
    tv_dict_add_str, tv_dict_alloc, tv_get_string, tv_list_alloc_ret, tv_list_append_string,
    tv_list_copy, tv_list_find_str, tv_list_free,
};
use crate::eval::userfunc::{
    current_func_returned, do_return, ex_call, ex_delfunction, ex_function, ex_return,
    func_has_abort, func_has_ended, func_level, func_name,
};
use crate::eval::vars::{
    BAD_DROP, BAD_KEEP, ENV_STARTREASON, VV_ARGV, VV_EXITREASON, VV_HLSEARCH, VV_OLDFILES,
    VV_PROGPATH, ex_let, ex_lockvar, ex_unlet, get_vim_var_list, get_vim_var_str, set_vim_var_nr,
    set_vim_var_string, v_exception, v_throwpoint, var_redir_start, var_redir_stop,
};
use crate::eval::window::{win_find_nr, win_has_winnr};
use crate::eval::{
    K_MARK_ALL, callback_call, eval_to_string, ex_echo, ex_echohl, ex_execute, get_copy_id,
    set_ref_in_callback, skip_expr,
};
use crate::event::r#loop::{loop_poll_events, loop_queues, uv_strerror};
use crate::event::multiqueue::{multiqueue_empty, multiqueue_process_events};
use crate::event::proc::{proc_stop, proc_wait};
use crate::ex_cmds::{
    BL_FIX, BL_SOL, BL_WHITE, DIALOG_MSG_SIZE, ECMD_ADDBUF, ECMD_ALTBUF, ECMD_FORCEIT, ECMD_HIDE,
    ECMD_LAST, ECMD_OLDBUF, ECMD_ONE, EXFLAG_LIST, EXFLAG_NR, EXFLAG_PRINT, K_WIN_PREVIEW,
    RE_SUBST, SEARCH_HIS, do_ascii, do_bang, do_ecmd, do_move, do_wqall, do_write, ex_align,
    ex_append, ex_change, ex_copy, ex_file, ex_global, ex_oldfiles, ex_sort, ex_substitute,
    ex_substitute_preview, ex_uniq, ex_update, ex_wnext, ex_write, ex_z, global_exe,
    prepare_tagpreview, print_line, skip_vimgrep_pat,
};
use crate::ex_cmds2::{
    autowrite_all, check_changed, check_changed_any, check_fname, dialog_changed, ex_checktime,
    ex_compiler, ex_drop, ex_listdo, ex_perl, ex_perldo, ex_perlfile, ex_py3file, ex_pydo3,
    ex_python3, ex_ruby, ex_rubydo, ex_rubyfile,
};
use crate::ex_eval::{
    CSF_ACTIVE, CSF_CAUGHT, CSF_FINALLY, CSF_FOR, CSF_THROWN, CSF_TRUE, CSF_TRY, CSF_WHILE,
    CSL_HAD_CONT, CSL_HAD_ENDLOOP, CSL_HAD_FINA, CSL_HAD_LOOP, CSTP_ERROR, CSTP_INTERRUPT,
    CSTP_THROW, Cstack, ET_ERROR, ET_INTERRUPT, ET_USER, ExCleanup, Except, Msglist, PendingVal,
    aborting, cleanup_conditionals, discard_current_exception, do_errthrow, do_intthrow, do_throw,
    enter_cleanup, ex_break, ex_catch, ex_continue, ex_else, ex_endfunction, ex_endif, ex_endtry,
    ex_endwhile, ex_eval, ex_finally, ex_if, ex_throw, ex_try, ex_while, has_loop_cmd,
    leave_cleanup, report_make_pending, rewind_conditionals,
};
use crate::ex_getln::{
    allbuf_locked, cmdpreview_get_bufnr, cmdpreview_get_ns, curbuf_locked, get_text_locked_msg,
    getcmdline, script_get, text_locked, text_locked_msg, text_or_buf_locked,
    ui_ext_cmdline_block_append, ui_ext_cmdline_block_leave,
};
use crate::ex_session::{ex_loadview, ex_mkrc};
use crate::file_search::{
    FNAME_HYP, FNAME_MESS, FfSearchCtx, do_autocmd_dirchanged, file_name_at_cursor,
    find_file_in_path, vim_chdir,
};
use crate::fileio::{readfile, shorten_fnames};
use crate::fold::{fold_create, fold_manual_allowed, has_folding, op_fold_range};
use crate::globals::IOSIZE;
use crate::globals::*;
use crate::help::{ex_exusage, ex_help, ex_helpclose, ex_helptags, ex_viusage};
use crate::highlight_group::{do_highlight, load_colors};
use crate::indent::ex_retab;
use crate::input::{
    beep_flush, flush_buffers, ins_typebuf, restore_typeahead, save_typeahead, stuff_empty,
    typebuf_typed, vpeekc,
};
use crate::insert::beginline;
use crate::log::{LOGLVL_INF, log_should_log, logmsg};
use crate::lua::executor::{ex_lua, ex_luado, ex_luafile, nlua_call_excmd, nlua_call_typval};
use crate::lua::secure::ex_trust;
use crate::main_init::getout;
use crate::mapping::{ex_abbreviate, ex_abclear, ex_map, ex_mapclear, ex_unmap};
use crate::mark::{
    checkpcmark, ex_changes, ex_clearjumps, ex_delmarks, ex_jumps, ex_marks, mark_check, mark_get,
    mark_get_visual, mark_move_to, setmark, setpcmark,
};
use crate::r#match::ex_match;
use crate::mbyte::{get_encoding_name, utf_head_off_slice, utfc_ptr2len, utfc_slice2len};
use crate::memline::{goto_byte, ml_clearmarked, ml_preserve, ml_recover, ml_setmarked};
use crate::memory::bytes_to_cstring;
use crate::menu::{SaveState, ex_emenu, ex_menu, ex_menutranslate};
use crate::message::{
    emsg, emsg_multiline, ex_messages, iemsg, msg, msg_ext_set_kind, msg_make, msg_outtrans,
    msg_putchar, msg_puts, msg_start, redirecting, semsg, smsg, verbose_enter_scroll,
    verbose_leave_scroll, wait_return,
};
use crate::mouse::setmouse;
use crate::r#move::{
    check_cursor_moved, cursor_correct, cursor_valid, scrolldown, scrollup, update_curswant,
    update_topline, validate_cursor,
};
use crate::msgpack_rpc::channel::{find_channel, rpc_send_call};
use crate::msgpack_rpc::packer::{Integer, ObjHandle};
use crate::msgpack_rpc::server::server_start;
use crate::normal::{
    FIND_EVAL, FIND_IDENT, FIND_STRING, do_check_scrollbind, end_visual_mode,
    find_ident_under_cursor, get_vtopline, normal_cmd, set_cursor_for_append_to_line,
};
use crate::ops::{OP_DELETE, OP_LSHIFT, OP_RSHIFT, OP_YANK, do_join, op_delete, op_shift};
use crate::option::{
    K_OPT_FILETYPE, OPT_LOCAL, OptInt, ex_set, get_findfunc, get_option_sctx, get_scrolloff_value,
    set_option_direct, set_option_value_give_err,
};
use crate::option_vars::*;
use crate::optionstr::{check_ff_value, get_fileformat_name};
use crate::os::env::{
    ExpandCtx, expand_env, expand_env_esc, expand_env_save, home_replace, os_getenv_cstr,
};
use crate::os::fs::{CFile, os_chdir, os_dirname, os_mkdir, os_path_exists};
use crate::os::input::{line_breakcheck, os_breakcheck};
use crate::os::lang::ex_language;
use crate::os::shell::shell_build_argv;
use crate::os::time::os_hrtime;
use crate::path::{
    FullName_save, PathCmp, path_equal, path_has_wildcard, path_tail, path_try_shorten_fname,
    to_slash, to_slash_save,
};
use crate::plines::plines_m_win_fill;
use crate::popupmenu::pum_make_popup;
use crate::profile::{
    ex_profile, func_line_end, func_line_exec, func_line_start, script_line_end, script_line_exec,
    script_line_start,
};
use crate::quickfix::{
    ex_cbelow, ex_cbottom, ex_cbuffer, ex_cc, ex_cclose, ex_cexpr, ex_cfile, ex_cnext, ex_copen,
    ex_cwindow, ex_helpgrep, ex_make, ex_vimgrep, grep_internal, qf_age, qf_get_cur_idx,
    qf_get_cur_valid_idx, qf_get_size, qf_get_valid_size, qf_history, qf_list,
};
use crate::regexp::{
    K_MARK_BUF_LOCAL, MAXCOL, NUMBUFLEN, RE_MAGIC, Regmatch, skip_regexp, vim_regcomp,
};
use crate::register::{
    PUT_CURSLINE, PUT_FIXINDENT, PUT_LINE, do_execreg, do_put, ex_display, op_yank, set_expr_line,
    valid_yank_reg, write_reg_contents,
};
use crate::runtime::{
    DIP_ALL, ESTACK_SCRIPT, ESTACK_SFILE, ESTACK_STACK, ETYPE_EXCEPT, SID_NONE, do_finish,
    estack_pop, estack_push, estack_sfile, ex_finish, ex_options, ex_packadd, ex_packloadall,
    ex_runtime, ex_scriptencoding, ex_scriptnames, ex_source, set_sourcing_lnum, source_finished,
    source_level, source_runtime, sourcing_lnum, sourcing_name,
};
use crate::search::{
    do_search, find_pattern_in_path, restore_last_search_pattern, save_last_search_pattern,
    searchit,
};
use crate::shada::{shada_read_everything, shada_write_file};
use crate::sign::ex_sign;
use crate::spell::{ex_spelldump, ex_spellinfo, ex_spellrepall};
use crate::spellfile::{ex_mkspell, ex_spell};
use crate::state::{MODE_CMDLINE, MODE_INSERT, MODE_TERMINAL, may_trigger_modechanged};
use crate::statusline::draw_tabline;
use crate::strings::{
    del_trailing_spaces, format_to_buf, gettext, ngettext, strrep, vim_strchr, vim_strsave_escaped,
};
use crate::syntax::{ex_ownsyntax, ex_syntax, ex_syntime};
use crate::tag::{do_tag, do_tags};
use crate::textformat::Oparg;
use crate::ui::{
    ui_active, ui_busy_start, ui_busy_stop, ui_call_error_exit, ui_call_suspend, ui_flush, ui_has,
};
use crate::undo::{
    UndoTimeUnit, buf_is_changed_fn, curbuf_is_changed_fn, ex_undojoin, ex_undolist, u_clearline,
    u_compute_hash, u_read_undo, u_redo, u_save, u_undo, u_undo_and_forget, u_write_undo,
    undo_time, with_uhp,
};
use crate::usercmd::{
    do_ucmd, ex_comclear, ex_command, ex_delcommand, expand_user_command_name, find_ucmd,
    get_user_command_name,
};
use crate::version::{ex_intro, ex_version};
use crate::window::{
    TabPageInfo, WSP_ABOVE, WSP_BELOW, WSP_BOT, WSP_HOR, WSP_TOP, WSP_VERT, WinInfoInfo,
    check_can_set_curbuf_forceit, close_others, do_window, find_tabpage, goto_tabpage,
    only_one_window, tabpage_index, tabpage_move, trigger_tabclosedpre, update_cwd, valid_tabpage,
    win_close, win_close_othertab, win_enter, win_goto, win_is_focusable, win_new_tabpage,
    win_setheight_win, win_setwidth_win, win_split, win_valid, window_layout_locked,
};
use crate::winfloat::{win_float_close, win_float_remove};
use std::ffi::CStr;
use std::ptr;

#[cfg(windows)]
use crate::lua::executor::{K_RET_OBJECT, nlua_exec};
#[cfg(not(windows))]
use crate::msgpack_rpc::server::server_stop;
#[cfg(unix)]
use crate::os::fs::os_isdir;
#[cfg(windows)]
use crate::path::slash_adjust;

use crate::eval::typval::Varnumber;
use crate::extmark::TriState;
pub type CdScope = i32;
pub type ExFunc = fn(&mut Exarg);
pub type ExPreviewFunc = Option<fn(&mut Exarg, i32, ObjHandle) -> i32>;

pub(crate) const EX_RANGE: u32 = 0x001;
pub(crate) const EX_BANG: u32 = 0x002;
pub(crate) const EX_EXTRA: u32 = 0x004;
pub(crate) const EX_XFILE: u32 = 0x008;
pub(crate) const EX_NOSPC: u32 = 0x010;
pub(crate) const EX_DFLALL: u32 = 0x020;
pub(crate) const EX_NEEDARG: u32 = 0x080;
pub(crate) const EX_TRLBAR: u32 = 0x100;
pub(crate) const EX_REGSTR: u32 = 0x200;
pub(crate) const EX_COUNT: u32 = 0x400;
pub(crate) const EX_ZEROR: u32 = 0x1000;
pub(crate) const EX_CMDARG: u32 = 0x4000;
pub(crate) const EX_ARGOPT: u32 = 0x20000;
pub(crate) const EX_SBOXOK: u32 = 0x40000;
pub(crate) const EX_KEEPSCRIPT: u32 = 0x4000000;
pub(crate) const EX_PREVIEW: u32 = 0x8000000;
pub(crate) const EX_ARGSPACE: u32 = 0x40000000;

pub(crate) const ADDR_LINES: CmdAddr = CmdAddr::Lines;
pub(crate) const ADDR_WINDOWS: CmdAddr = CmdAddr::Windows;
pub(crate) const ADDR_ARGUMENTS: CmdAddr = CmdAddr::Arguments;
pub(crate) const ADDR_LOADED_BUFFERS: CmdAddr = CmdAddr::LoadedBuffers;
pub(crate) const ADDR_BUFFERS: CmdAddr = CmdAddr::Buffers;
pub(crate) const ADDR_TABS: CmdAddr = CmdAddr::Tabs;
pub(crate) const ADDR_QUICKFIX: CmdAddr = CmdAddr::Quickfix;
pub(crate) const ADDR_OTHER: CmdAddr = CmdAddr::Other;
pub(crate) const ADDR_NONE: CmdAddr = CmdAddr::None;

pub(crate) const CMOD_SANDBOX: i32 = 0x0001;
pub(crate) const CMOD_SILENT: i32 = 0x0002;
pub(crate) const CMOD_ERRSILENT: i32 = 0x0004;
pub(crate) const CMOD_UNSILENT: i32 = 0x0008;
pub(crate) const CMOD_NOAUTOCMD: i32 = 0x0010;
pub(crate) const CMOD_HIDE: i32 = 0x0020;
pub(crate) const CMOD_BROWSE: i32 = 0x0040;
pub(crate) const CMOD_CONFIRM: i32 = 0x0080;
pub(crate) const CMOD_KEEPALT: i32 = 0x0100;
pub(crate) const CMOD_KEEPMARKS: i32 = 0x0200;
pub(crate) const CMOD_KEEPJUMPS: i32 = 0x0400;
pub(crate) const CMOD_LOCKMARKS: i32 = 0x0800;
pub(crate) const CMOD_KEEPPATTERNS: i32 = 0x1000;
pub(crate) const CMOD_NOSWAPFILE: i32 = 0x2000;

#[derive(Clone, Copy, Default)]
pub struct ExMagic {
    pub file: bool,
    pub bar: bool,
}

pub struct Exarg<'a> {
    pub arg: crate::option_vars::RcSlice,
    pub args: Vec<crate::option_vars::RcSlice>,
    pub arglens: Vec<usize>,
    pub nextcmd: crate::option_vars::RcSlice,
    pub cmd: crate::option_vars::RcSlice,
    pub cmdline_buf: Vec<u8>,
    pub cmdidx: Cmdidx,
    pub argt: u32,
    pub skip: bool,
    pub forceit: bool,
    pub addr_count: i32,
    pub line1: Linenr,
    pub line2: Linenr,
    pub addr_type: CmdAddr,
    pub flags: i32,
    pub do_ecmd_cmd: Option<std::ffi::CString>,
    pub do_ecmd_lnum: Linenr,
    pub append: bool,
    pub usefilter: bool,
    pub amount: i32,
    pub regname: i32,
    pub force_bin: Option<bool>,
    pub read_edit: bool,
    pub mkdir_p: bool,
    pub force_ff: i32,
    pub force_enc: i32,
    pub bad_char: i32,
    pub useridx: i32,
    pub errmsg: Option<std::borrow::Cow<'static, std::ffi::CStr>>,
    pub ea_getline: LineGetter,
    cstack: CstackSlot<'a>,
    pub magic: ExMagic,
}

/// The condition stack a command uses: the one of the `do_cmdline()` that runs
/// it, or one of its own for a command that runs another way.
enum CstackSlot<'a> {
    Unset,
    Caller(&'a mut crate::ex_eval::Cstack),
    Own(Box<crate::ex_eval::Cstack>),
}

impl Exarg<'_> {
    pub const fn new() -> Self {
        Self {
            arg: crate::option_vars::RcSlice::NULL,
            args: Vec::new(),
            arglens: Vec::new(),
            nextcmd: crate::option_vars::RcSlice::NULL,
            cmd: crate::option_vars::RcSlice::NULL,
            cmdline_buf: Vec::new(),
            cmdidx: Cmdidx::CmdAppend,
            argt: 0,
            skip: false,
            forceit: false,
            addr_count: 0,
            line1: 0,
            line2: 0,
            addr_type: CmdAddr::Lines,
            flags: 0,
            do_ecmd_cmd: None,
            do_ecmd_lnum: 0,
            append: false,
            usefilter: false,
            amount: 0,
            regname: 0,
            force_bin: None,
            read_edit: false,
            mkdir_p: false,
            force_ff: 0,
            force_enc: 0,
            bad_char: 0,
            useridx: 0,
            errmsg: None,
            ea_getline: LineGetter::None,
            cstack: CstackSlot::Unset,
            magic: ExMagic {
                file: false,
                bar: false,
            },
        }
    }

    pub fn set_cmdline_vec(&mut self, new_buf: Vec<u8>) {
        self.cmdline_buf = new_buf;
    }

    pub fn with_arg_cstr_buf_mut<R>(&mut self, f: impl FnOnce(&mut [u8]) -> R) -> R {
        self.arg
            .mutate_in_place(&mut [&mut self.cmd, &mut self.nextcmd], false, f)
    }

    pub fn with_arg_mut_bytes<R>(&mut self, f: impl FnOnce(&mut [u8]) -> R) -> R {
        self.arg
            .mutate_in_place(&mut [&mut self.cmd, &mut self.nextcmd], true, f)
    }

    pub fn set_arg_byte(&mut self, offset: usize, val: u8) {
        self.with_arg_cstr_buf_mut(|buf| {
            if let Some(b) = buf.get_mut(offset) {
                *b = val;
            }
        });
    }

    pub fn set_cmd_byte(&mut self, offset: usize, val: u8) {
        self.cmd
            .mutate_in_place(&mut [&mut self.arg, &mut self.nextcmd], false, |buf| {
                if let Some(b) = buf.get_mut(offset) {
                    *b = val;
                }
            });
    }

    pub fn set_cmd_subslice_lowercased_nul(&mut self, offset: usize, len: usize) {
        self.cmd
            .mutate_in_place(&mut [&mut self.arg, &mut self.nextcmd], false, |v| {
                if offset <= v.len() {
                    let end = (offset + len).min(v.len().saturating_sub(1));
                    for b in &mut v[offset..end] {
                        *b = crate::charset::tolower_asc(i32::from(*b)) as u8;
                    }
                    if end < v.len() {
                        v[end] = 0;
                    }
                }
            });
    }
}

impl<'a> Exarg<'a> {
    /// An `Exarg` for a command that `do_cmdline()` runs with `cstack`.
    #[inline]
    fn with_cstack(cstack: &'a mut crate::ex_eval::Cstack) -> Self {
        Self {
            cstack: CstackSlot::Caller(cstack),
            ..Self::new()
        }
    }

    #[inline]
    pub fn cstack(&self) -> &crate::ex_eval::Cstack {
        match &self.cstack {
            CstackSlot::Caller(cstack) => cstack,
            CstackSlot::Own(cstack) => cstack,
            CstackSlot::Unset => panic!("Exarg::cstack must be set"),
        }
    }

    /// The condition stack, a new one when the command has none.
    #[inline]
    pub fn cstack_mut(&mut self) -> &mut crate::ex_eval::Cstack {
        if matches!(self.cstack, CstackSlot::Unset) {
            self.cstack = CstackSlot::Own(Box::default());
        }
        match &mut self.cstack {
            CstackSlot::Caller(cstack) => cstack,
            CstackSlot::Own(cstack) => cstack,
            CstackSlot::Unset => unreachable!(),
        }
    }

    #[inline]
    pub fn cmdline_ptr(&self) -> crate::option_vars::RcSlice {
        if self.cmdline_buf.is_empty() {
            crate::option_vars::RcSlice::NULL
        } else {
            crate::option_vars::RcSlice::from_bytes(&self.cmdline_buf)
        }
    }

    #[inline]
    pub fn cmdline(&self) -> Option<&CStr> {
        if self.cmdline_buf.is_empty() {
            None
        } else {
            Some(crate::memory::bytes_as_cstr(&self.cmdline_buf))
        }
    }

    #[inline]
    pub fn cmdline_cstr(&self) -> &CStr {
        self.cmdline().unwrap_or(c"")
    }
}

impl Default for Exarg<'_> {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone)]
pub struct Cmdmod {
    pub cmod_flags: i32,
    pub cmod_split: i32,
    pub cmod_tab: i32,
    pub cmod_filter_pat: Option<std::ffi::CString>,
    /// The `:filter` pattern compiled, when it compiled.
    pub cmod_filter_regmatch: Option<Box<Regmatch>>,
    pub cmod_filter_force: bool,
    pub cmod_verbose: i32,
    pub cmod_save_ei: Option<std::ffi::CString>,
    pub cmod_did_sandbox: bool,
    pub cmod_verbose_save: i64,
    pub cmod_save_msg_silent: i32,
    pub cmod_save_msg_scroll: i32,
    pub cmod_did_esilent: i32,
}

impl Cmdmod {
    pub const fn new() -> Self {
        Self {
            cmod_flags: 0,
            cmod_split: 0,
            cmod_tab: 0,
            cmod_filter_pat: None,
            cmod_filter_regmatch: None,
            cmod_filter_force: false,
            cmod_verbose: 0,
            cmod_save_ei: None,
            cmod_did_sandbox: false,
            cmod_verbose_save: 0,
            cmod_save_msg_silent: 0,
            cmod_save_msg_scroll: 0,
            cmod_did_esilent: 0,
        }
    }
}

impl Default for Cmdmod {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}
use crate::api::vim::K_CD_SCOPE_GLOBAL;
use crate::charset::NUL;
use crate::eval::typval::K_CALLBACK_NONE_CONST;
use crate::extmark::{K_FALSE, K_NONE, K_TRUE};
use crate::keycodes::{K_SPECIAL, KS_SPECIAL};
use crate::mapping::{REMAP_NONE, REMAP_YES};
use crate::os::fs::MAXPATHL;
use crate::search::{BACKWARD, FORWARD};

#[derive(Clone, Copy)]
pub struct CommandDefinition {
    pub cmd_name: &'static CStr,
    pub cmd_func: ExFunc,
    pub cmd_preview_func: ExPreviewFunc,
    pub cmd_argt: u32,
    pub cmd_addr_type: CmdAddr,
}

pub(crate) const UNDO_HASH_SIZE: usize = 32;

pub(crate) const DOCMD_EXCRESET: i32 = 0x10;
pub(crate) const DOCMD_KEEPLINE: i32 = 0x20;

const EX_WHOLEFOLD: u32 = 0x040;
const EX_CTRLV: u32 = 0x2000;
pub(crate) const EX_BUFNAME: u32 = 0x8000;
const EX_BUFUNL: u32 = 0x10000;
const EX_BUFLOCK_OK: u32 = 0x80000;
const EX_MODIFY: u32 = 0x100000;
const EX_FLAGS: u32 = 0x200000;
const EX_LOCK_OK: u32 = 0x1000000;

const ADDR_TABS_RELATIVE: CmdAddr = CmdAddr::TabsRelative;
const ADDR_QUICKFIX_VALID: CmdAddr = CmdAddr::QuickfixValid;
const ADDR_UNSIGNED: CmdAddr = CmdAddr::Unsigned;

const CTRL_B: u8 = 2;
pub(crate) const CTRL_C_CONST: u8 = 3;
const CTRL_D: u8 = 4;
const CTRL_F: u8 = 6;
pub(crate) const CTRL_G: u8 = 7;
const CTRL_H: u8 = 8;
const CTRL_I: u8 = 9;
const CTRL_J: u8 = 10;
const CTRL_K: u8 = 11;
const CTRL_L: u8 = 12;
pub(crate) const CAR: u8 = 13;
const CTRL_N_CONST: u8 = 14;
pub(crate) const CTRL_O: u8 = 15;
const CTRL_P_CONST: u8 = 16;
const CTRL_Q: u8 = 17;
const CTRL_R: u8 = 18;
const CTRL_S: u8 = 19;
const CTRL_T: u8 = 20;
const CTRL_W: u8 = 23;
const CTRL_X: u8 = 24;
pub(crate) const CTRL_Z_CONST: u8 = 26;
const CTRL_RSB: u8 = 29;
const CTRL_HAT: u8 = 30;
const CTRL_CONST: u8 = 31;

pub(crate) const K_OPT_FINDFUNC: i32 = 99;

const K_CPO_BAR: i32 = b'b' as i32;
const K_CPO_ALTREAD: i32 = b'a' as i32;
const K_CPO_NOSYMLINKS: i32 = b'~' as i32;
const K_CPO_EXECBUF: i32 = b'e' as i32;

pub(crate) const FLUSH_TYPEAHEAD: i32 = 1;

pub(crate) const K_CD_CAUSE_MANUAL: CdCause = 0;

pub(crate) const KE_FILLER: u8 = b'X';

pub(crate) const FIND_ANY: i32 = 1;
pub(crate) const FIND_DEFINE: i32 = 2;
pub(crate) const CHECK_PATH: i32 = 3;
pub(crate) const ACTION_SHOW: i32 = 1;
pub(crate) const ACTION_GOTO: i32 = 2;
pub(crate) const ACTION_SPLIT: i32 = 3;
pub(crate) const ACTION_SHOW_ALL: i32 = 4;
pub(crate) const SEARCH_MSG: i32 = 0x0c;

pub(crate) const DT_TAG: i32 = 1;
pub(crate) const DT_POP: i32 = 2;
pub(crate) const DT_NEXT: i32 = 3;
pub(crate) const DT_PREV: i32 = 4;
pub(crate) const DT_FIRST: i32 = 5;
pub(crate) const DT_LAST: i32 = 6;
pub(crate) const DT_SELECT: i32 = 7;
pub(crate) const DT_JUMP: i32 = 9;
pub(crate) const DT_LTAG: i32 = 11;

const FILETYPE_FILE: &CStr = c"filetype.lua filetype.vim";
const FTPLUGIN_FILE: &CStr = c"ftplugin.vim";
const INDENT_FILE: &CStr = c"indent.vim";
const FTOFF_FILE: &CStr = c"ftoff.vim";
const FTPLUGOF_FILE: &CStr = c"ftplugof.vim";
const INDOFF_FILE: &CStr = c"indoff.vim";

const E_AMBIGUOUS_USE_OF_USER_DEFINED_COMMAND: &CStr =
    c"E464: Ambiguous use of user-defined command";
const E_NO_CALL_STACK_TO_SUBSTITUTE_FOR_STACK: &CStr =
    c"E489: No call stack to substitute for \"<stack>\"";
const E_NOT_AN_EDITOR_COMMAND: &CStr = c"E492: Not an editor command";
const E_NO_AUTOCOMMAND_FILE_NAME_TO_SUBSTITUTE_FOR_AFILE: &CStr =
    c"E495: No autocommand file name to substitute for \"<afile>\"";
const E_NO_AUTOCOMMAND_BUFFER_NUMBER_TO_SUBSTITUTE_FOR_ABUF: &CStr =
    c"E496: No autocommand buffer number to substitute for \"<abuf>\"";
const E_NO_AUTOCOMMAND_MATCH_NAME_TO_SUBSTITUTE_FOR_AMATCH: &CStr =
    c"E497: No autocommand match name to substitute for \"<amatch>\"";
const E_NO_SOURCE_FILE_NAME_TO_SUBSTITUTE_FOR_SFILE: &CStr =
    c"E498: No :source file name to substitute for \"<sfile>\"";
const E_NO_LINE_NUMBER_TO_USE_FOR_SLNUM: &CStr = c"E842: No line number to use for \"<slnum>\"";
const E_NO_LINE_NUMBER_TO_USE_FOR_SFLNUM: &CStr = c"E961: No line number to use for \"<sflnum>\"";
const E_NO_SCRIPT_FILE_NAME_TO_SUBSTITUTE_FOR_SCRIPT: &CStr =
    c"E1274: No script file name to substitute for \"<script>\"";

use crate::errors::*;

const COMMAND_COUNT: i32 = 564;

struct ExDocmdState {
    quitmore: std::cell::Cell<i32>,
    cmdline_call_depth: std::cell::Cell<i32>,
    filetype_detect: std::cell::Cell<TriState>,
    filetype_plugin: std::cell::Cell<TriState>,
    filetype_indent: std::cell::Cell<TriState>,
    check_cstack: std::cell::Cell<bool>,
    did_emsg_syntax: std::cell::Cell<bool>,
}

impl ExDocmdState {
    const fn new() -> Self {
        Self {
            quitmore: std::cell::Cell::new(0),
            cmdline_call_depth: std::cell::Cell::new(0),
            filetype_detect: std::cell::Cell::new(K_NONE),
            filetype_plugin: std::cell::Cell::new(K_NONE),
            filetype_indent: std::cell::Cell::new(K_NONE),
            check_cstack: std::cell::Cell::new(false),
            did_emsg_syntax: std::cell::Cell::new(false),
        }
    }
}

thread_local! {
    static DOCMD_STATE: ExDocmdState = const { ExDocmdState::new() };
    static PREV_DIR: std::cell::RefCell<Option<std::ffi::CString>> = const {
        std::cell::RefCell::new(None)
    };
}

struct Wcmd {
    line: std::ffi::CString,
    lnum: Linenr,
    /// The line parsed for `parsed_lines` when the loop repeats.
    parsed: std::cell::OnceCell<parsed_lines::Parsed>,
}

pub struct LoopCookie {
    lines: Vec<Wcmd>,
    current_line: i32,
    repeating: i32,
    pub lc_getline: LineGetter,
}

impl LoopCookie {
    const fn new() -> Self {
        Self {
            lines: Vec::new(),
            current_line: 0,
            repeating: 0,
            lc_getline: LineGetter::None,
        }
    }
}

impl Default for LoopCookie {
    fn default() -> Self {
        Self::new()
    }
}

struct DbgStuff {
    trylevel: i32,
    force_abort: i32,
    caught_stack: Vec<std::rc::Rc<Except>>,
    vv_exception: Option<std::ffi::CString>,
    vv_throwpoint: Option<std::ffi::CString>,
    did_emsg: i32,
    got_int: i32,
    did_throw: bool,
    need_rethrow: i32,
    check_cstack: i32,
    current_exception: Option<std::rc::Rc<Except>>,
}

impl DbgStuff {
    const fn new() -> Self {
        Self {
            trylevel: 0,
            force_abort: 0,
            caught_stack: Vec::new(),
            vv_exception: None,
            vv_throwpoint: None,
            did_emsg: 0,
            got_int: 0,
            did_throw: false,
            need_rethrow: 0,
            check_cstack: 0,
            current_exception: None,
        }
    }
}

struct CmdModInfo {
    name: &'static [u8],
    minlen: usize,
    has_count: bool,
}

const CMDMODS: [CmdModInfo; 24] = [
    CmdModInfo {
        name: b"aboveleft",
        minlen: 3,
        has_count: false,
    },
    CmdModInfo {
        name: b"belowright",
        minlen: 3,
        has_count: false,
    },
    CmdModInfo {
        name: b"botright",
        minlen: 2,
        has_count: false,
    },
    CmdModInfo {
        name: b"browse",
        minlen: 3,
        has_count: false,
    },
    CmdModInfo {
        name: b"confirm",
        minlen: 4,
        has_count: false,
    },
    CmdModInfo {
        name: b"filter",
        minlen: 4,
        has_count: false,
    },
    CmdModInfo {
        name: b"hide",
        minlen: 3,
        has_count: false,
    },
    CmdModInfo {
        name: b"horizontal",
        minlen: 3,
        has_count: false,
    },
    CmdModInfo {
        name: b"keepalt",
        minlen: 5,
        has_count: false,
    },
    CmdModInfo {
        name: b"keepjumps",
        minlen: 5,
        has_count: false,
    },
    CmdModInfo {
        name: b"keepmarks",
        minlen: 3,
        has_count: false,
    },
    CmdModInfo {
        name: b"keeppatterns",
        minlen: 5,
        has_count: false,
    },
    CmdModInfo {
        name: b"leftabove",
        minlen: 5,
        has_count: false,
    },
    CmdModInfo {
        name: b"lockmarks",
        minlen: 3,
        has_count: false,
    },
    CmdModInfo {
        name: b"noautocmd",
        minlen: 3,
        has_count: false,
    },
    CmdModInfo {
        name: b"noswapfile",
        minlen: 3,
        has_count: false,
    },
    CmdModInfo {
        name: b"rightbelow",
        minlen: 6,
        has_count: false,
    },
    CmdModInfo {
        name: b"sandbox",
        minlen: 3,
        has_count: false,
    },
    CmdModInfo {
        name: b"silent",
        minlen: 3,
        has_count: false,
    },
    CmdModInfo {
        name: b"tab",
        minlen: 3,
        has_count: true,
    },
    CmdModInfo {
        name: b"topleft",
        minlen: 2,
        has_count: false,
    },
    CmdModInfo {
        name: b"unsilent",
        minlen: 3,
        has_count: false,
    },
    CmdModInfo {
        name: b"verbose",
        minlen: 4,
        has_count: true,
    },
    CmdModInfo {
        name: b"vertical",
        minlen: 4,
        has_count: false,
    },
];

static CMDNAMES: [CommandDefinition; 564] = [
    CommandDefinition {
        cmd_name: c"append",
        cmd_func: ex_append,
        cmd_preview_func: None,
        cmd_argt: 18354435,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"abbreviate",
        cmd_func: ex_abbreviate,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"abclear",
        cmd_func: ex_abclear,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"aboveleft",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 2180,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"all",
        cmd_func: ex_all,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"amenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316101,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"anoremenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316101,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"args",
        cmd_func: ex_args,
        cmd_preview_func: None,
        cmd_argt: 147726,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"argadd",
        cmd_func: ex_argadd,
        cmd_preview_func: None,
        cmd_argt: 4367,
        cmd_addr_type: ADDR_ARGUMENTS,
    },
    CommandDefinition {
        cmd_name: c"argdelete",
        cmd_func: ex_argdelete,
        cmd_preview_func: None,
        cmd_argt: 271,
        cmd_addr_type: ADDR_ARGUMENTS,
    },
    CommandDefinition {
        cmd_name: c"argdo",
        cmd_func: ex_listdo,
        cmd_preview_func: None,
        cmd_argt: 2215,
        cmd_addr_type: ADDR_ARGUMENTS,
    },
    CommandDefinition {
        cmd_name: c"argdedupe",
        cmd_func: ex_argdedupe,
        cmd_preview_func: None,
        cmd_argt: 256,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"argedit",
        cmd_func: ex_argedit,
        cmd_preview_func: None,
        cmd_argt: 151951,
        cmd_addr_type: ADDR_ARGUMENTS,
    },
    CommandDefinition {
        cmd_name: c"argglobal",
        cmd_func: ex_args,
        cmd_preview_func: None,
        cmd_argt: 147726,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"arglocal",
        cmd_func: ex_args,
        cmd_preview_func: None,
        cmd_argt: 147726,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"argument",
        cmd_func: ex_argument,
        cmd_preview_func: None,
        cmd_argt: 148743,
        cmd_addr_type: ADDR_ARGUMENTS,
    },
    CommandDefinition {
        cmd_name: c"ascii",
        cmd_func: do_ascii,
        cmd_preview_func: None,
        cmd_argt: 17563904,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"autocmd",
        cmd_func: ex_autocmd,
        cmd_preview_func: None,
        cmd_argt: 17311750,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"augroup",
        cmd_func: ex_autocmd,
        cmd_preview_func: None,
        cmd_argt: 17301782,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"aunmenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"buffer",
        cmd_func: ex_buffer,
        cmd_preview_func: None,
        cmd_argt: 115975,
        cmd_addr_type: ADDR_BUFFERS,
    },
    CommandDefinition {
        cmd_name: c"bNext",
        cmd_func: ex_bprevious,
        cmd_preview_func: None,
        cmd_argt: 17667,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"ball",
        cmd_func: ex_buffer_all,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"badd",
        cmd_func: ex_edit,
        cmd_preview_func: None,
        cmd_argt: 17318300,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"balt",
        cmd_func: ex_edit,
        cmd_preview_func: None,
        cmd_argt: 17318300,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"bcd",
        cmd_func: ex_cd,
        cmd_preview_func: None,
        cmd_argt: 17301790,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"bchdir",
        cmd_func: ex_cd,
        cmd_preview_func: None,
        cmd_argt: 17301790,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"bdelete",
        cmd_func: ex_bunload,
        cmd_preview_func: None,
        cmd_argt: 34055,
        cmd_addr_type: ADDR_BUFFERS,
    },
    CommandDefinition {
        cmd_name: c"belowright",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 2180,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"bfirst",
        cmd_func: ex_brewind,
        cmd_preview_func: None,
        cmd_argt: 16643,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"blast",
        cmd_func: ex_blast,
        cmd_preview_func: None,
        cmd_argt: 16643,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"bmodified",
        cmd_func: ex_bmodified,
        cmd_preview_func: None,
        cmd_argt: 17667,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"bnext",
        cmd_func: ex_bnext,
        cmd_preview_func: None,
        cmd_argt: 17667,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"botright",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 2180,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"bprevious",
        cmd_func: ex_bprevious,
        cmd_preview_func: None,
        cmd_argt: 17667,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"brewind",
        cmd_func: ex_brewind,
        cmd_preview_func: None,
        cmd_argt: 16643,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"break",
        cmd_func: ex_break,
        cmd_preview_func: None,
        cmd_argt: 17563904,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"breakadd",
        cmd_func: ex_breakadd,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"breakdel",
        cmd_func: ex_breakdel,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"breaklist",
        cmd_func: ex_breaklist,
        cmd_preview_func: None,
        cmd_argt: 17301760,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"browse",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 17303684,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"buffers",
        cmd_func: buflist_list,
        cmd_preview_func: None,
        cmd_argt: 17301766,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"bufdo",
        cmd_func: ex_listdo,
        cmd_preview_func: None,
        cmd_argt: 2215,
        cmd_addr_type: ADDR_BUFFERS,
    },
    CommandDefinition {
        cmd_name: c"bunload",
        cmd_func: ex_bunload,
        cmd_preview_func: None,
        cmd_argt: 34055,
        cmd_addr_type: ADDR_LOADED_BUFFERS,
    },
    CommandDefinition {
        cmd_name: c"bwipeout",
        cmd_func: ex_bunload,
        cmd_preview_func: None,
        cmd_argt: 99591,
        cmd_addr_type: ADDR_BUFFERS,
    },
    CommandDefinition {
        cmd_name: c"change",
        cmd_func: ex_change,
        cmd_preview_func: None,
        cmd_argt: 18351427,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"cNext",
        cmd_func: ex_cnext,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"cNfile",
        cmd_func: ex_cnext,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"cabbrev",
        cmd_func: ex_abbreviate,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"cabclear",
        cmd_func: ex_abclear,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"cabove",
        cmd_func: ex_cbelow,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"caddbuffer",
        cmd_func: ex_cbuffer,
        cmd_preview_func: None,
        cmd_argt: 277,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"caddexpr",
        cmd_func: ex_cexpr,
        cmd_preview_func: None,
        cmd_argt: 2196,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"caddfile",
        cmd_func: ex_cfile,
        cmd_preview_func: None,
        cmd_argt: 284,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"cafter",
        cmd_func: ex_cbelow,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"call",
        cmd_func: ex_call,
        cmd_preview_func: None,
        cmd_argt: 17565829,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"catch",
        cmd_func: ex_catch,
        cmd_preview_func: None,
        cmd_argt: 17563652,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"cbuffer",
        cmd_func: ex_cbuffer,
        cmd_preview_func: None,
        cmd_argt: 279,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"cbefore",
        cmd_func: ex_cbelow,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"cbelow",
        cmd_func: ex_cbelow,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"cbottom",
        cmd_func: ex_cbottom,
        cmd_preview_func: None,
        cmd_argt: 256,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"cc",
        cmd_func: ex_cc,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_QUICKFIX,
    },
    CommandDefinition {
        cmd_name: c"cclose",
        cmd_func: ex_cclose,
        cmd_preview_func: None,
        cmd_argt: 256,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"cd",
        cmd_func: ex_cd,
        cmd_preview_func: None,
        cmd_argt: 17301790,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"cdo",
        cmd_func: ex_listdo,
        cmd_preview_func: None,
        cmd_argt: 2215,
        cmd_addr_type: ADDR_QUICKFIX_VALID,
    },
    CommandDefinition {
        cmd_name: c"center",
        cmd_func: ex_align,
        cmd_preview_func: None,
        cmd_argt: 18350405,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"cexpr",
        cmd_func: ex_cexpr,
        cmd_preview_func: None,
        cmd_argt: 2198,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"cfile",
        cmd_func: ex_cfile,
        cmd_preview_func: None,
        cmd_argt: 286,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"cfdo",
        cmd_func: ex_listdo,
        cmd_preview_func: None,
        cmd_argt: 2215,
        cmd_addr_type: ADDR_QUICKFIX_VALID,
    },
    CommandDefinition {
        cmd_name: c"cfirst",
        cmd_func: ex_cc,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"cgetfile",
        cmd_func: ex_cfile,
        cmd_preview_func: None,
        cmd_argt: 284,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"cgetbuffer",
        cmd_func: ex_cbuffer,
        cmd_preview_func: None,
        cmd_argt: 277,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"cgetexpr",
        cmd_func: ex_cexpr,
        cmd_preview_func: None,
        cmd_argt: 2196,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"chdir",
        cmd_func: ex_cd,
        cmd_preview_func: None,
        cmd_argt: 17301790,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"changes",
        cmd_func: ex_changes,
        cmd_preview_func: None,
        cmd_argt: 17301760,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"checkhealth",
        cmd_func: ex_checkhealth,
        cmd_preview_func: None,
        cmd_argt: 260,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"checkpath",
        cmd_func: ex_checkpath,
        cmd_preview_func: None,
        cmd_argt: 17301762,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"checktime",
        cmd_func: ex_checktime,
        cmd_preview_func: None,
        cmd_argt: 34053,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"chistory",
        cmd_func: qf_history,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"clist",
        cmd_func: qf_list,
        cmd_preview_func: None,
        cmd_argt: 17301766,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"clast",
        cmd_func: ex_cc,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"close",
        cmd_func: ex_close,
        cmd_preview_func: None,
        cmd_argt: 17302787,
        cmd_addr_type: ADDR_WINDOWS,
    },
    CommandDefinition {
        cmd_name: c"clearjumps",
        cmd_func: ex_clearjumps,
        cmd_preview_func: None,
        cmd_argt: 17301760,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"cmap",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"cmapclear",
        cmd_func: ex_mapclear,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"cmenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316101,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"cnext",
        cmd_func: ex_cnext,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"cnewer",
        cmd_func: qf_age,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"cnfile",
        cmd_func: ex_cnext,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"cnoremap",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"cnoreabbrev",
        cmd_func: ex_abbreviate,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"cnoremenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316101,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"copy",
        cmd_func: ex_copymove,
        cmd_preview_func: None,
        cmd_argt: 18350405,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"colder",
        cmd_func: qf_age,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"colorscheme",
        cmd_func: ex_colorscheme,
        cmd_preview_func: None,
        cmd_argt: 17301780,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"command",
        cmd_func: ex_command,
        cmd_preview_func: None,
        cmd_argt: 17311750,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"comclear",
        cmd_func: ex_comclear,
        cmd_preview_func: None,
        cmd_argt: 17301760,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"compiler",
        cmd_func: ex_compiler,
        cmd_preview_func: None,
        cmd_argt: 17301782,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"continue",
        cmd_func: ex_continue,
        cmd_preview_func: None,
        cmd_argt: 17563904,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"confirm",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 17303684,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"connect",
        cmd_func: ex_connect,
        cmd_preview_func: None,
        cmd_argt: 2078,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"const",
        cmd_func: ex_let,
        cmd_preview_func: None,
        cmd_argt: 17565700,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"copen",
        cmd_func: ex_copen,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"cprevious",
        cmd_func: ex_cnext,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"cpfile",
        cmd_func: ex_cnext,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"cquit",
        cmd_func: ex_cquit,
        cmd_preview_func: None,
        cmd_argt: 5379,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"crewind",
        cmd_func: ex_cc,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"cunmap",
        cmd_func: ex_unmap,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"cunabbrev",
        cmd_func: ex_abbreviate,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"cunmenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"cwindow",
        cmd_func: ex_cwindow,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"delete",
        cmd_func: ex_operators,
        cmd_preview_func: None,
        cmd_argt: 18351937,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"delmarks",
        cmd_func: ex_delmarks,
        cmd_preview_func: None,
        cmd_argt: 17301766,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"debug",
        cmd_func: ex_debug,
        cmd_preview_func: None,
        cmd_argt: 17565828,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"debuggreedy",
        cmd_func: ex_debuggreedy,
        cmd_preview_func: None,
        cmd_argt: 17305857,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"defer",
        cmd_func: ex_call,
        cmd_preview_func: None,
        cmd_argt: 17565828,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"delcommand",
        cmd_func: ex_delcommand,
        cmd_preview_func: None,
        cmd_argt: 17301910,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"delfunction",
        cmd_func: ex_delfunction,
        cmd_preview_func: None,
        cmd_argt: 17301654,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"detach",
        cmd_func: ex_detach,
        cmd_preview_func: None,
        cmd_argt: 259,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"display",
        cmd_func: ex_display,
        cmd_preview_func: None,
        cmd_argt: 17565956,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"diffupdate",
        cmd_func: ex_diffupdate,
        cmd_preview_func: None,
        cmd_argt: 258,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"diffget",
        cmd_func: ex_diffgetput,
        cmd_preview_func: None,
        cmd_argt: 1052933,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"diffoff",
        cmd_func: ex_diffoff,
        cmd_preview_func: None,
        cmd_argt: 258,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"diffpatch",
        cmd_func: ex_diffpatch,
        cmd_preview_func: None,
        cmd_argt: 1048860,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"diffput",
        cmd_func: ex_diffgetput,
        cmd_preview_func: None,
        cmd_argt: 4357,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"diffsplit",
        cmd_func: ex_diffsplit,
        cmd_preview_func: None,
        cmd_argt: 284,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"diffthis",
        cmd_func: ex_diffthis,
        cmd_preview_func: None,
        cmd_argt: 256,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"digraphs",
        cmd_func: ex_digraphs,
        cmd_preview_func: None,
        cmd_argt: 17301766,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"djump",
        cmd_func: ex_findpat,
        cmd_preview_func: None,
        cmd_argt: 103,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"dlist",
        cmd_func: ex_findpat,
        cmd_preview_func: None,
        cmd_argt: 17301607,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"doautocmd",
        cmd_func: ex_doautocmd,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"doautoall",
        cmd_func: ex_doautoall,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"drop",
        cmd_func: ex_drop,
        cmd_preview_func: None,
        cmd_argt: 147854,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"dsearch",
        cmd_func: ex_findpat,
        cmd_preview_func: None,
        cmd_argt: 17301607,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"dsplit",
        cmd_func: ex_findpat,
        cmd_preview_func: None,
        cmd_argt: 103,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"edit",
        cmd_func: ex_edit,
        cmd_preview_func: None,
        cmd_argt: 147742,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"earlier",
        cmd_func: ex_later,
        cmd_preview_func: None,
        cmd_argt: 17301780,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"echo",
        cmd_func: ex_echo,
        cmd_preview_func: None,
        cmd_argt: 17565700,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"echoerr",
        cmd_func: ex_execute,
        cmd_preview_func: None,
        cmd_argt: 17565700,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"echohl",
        cmd_func: ex_echohl,
        cmd_preview_func: None,
        cmd_argt: 17563908,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"echomsg",
        cmd_func: ex_execute,
        cmd_preview_func: None,
        cmd_argt: 17565700,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"echon",
        cmd_func: ex_echo,
        cmd_preview_func: None,
        cmd_argt: 17565700,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"else",
        cmd_func: ex_else,
        cmd_preview_func: None,
        cmd_argt: 17563904,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"elseif",
        cmd_func: ex_else,
        cmd_preview_func: None,
        cmd_argt: 17565700,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"emenu",
        cmd_func: ex_emenu,
        cmd_preview_func: None,
        cmd_argt: 17303941,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"endif",
        cmd_func: ex_endif,
        cmd_preview_func: None,
        cmd_argt: 17563904,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"endfunction",
        cmd_func: ex_endfunction,
        cmd_preview_func: None,
        cmd_argt: 17301760,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"endfor",
        cmd_func: ex_endwhile,
        cmd_preview_func: None,
        cmd_argt: 17563904,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"endtry",
        cmd_func: ex_endtry,
        cmd_preview_func: None,
        cmd_argt: 17563904,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"endwhile",
        cmd_func: ex_endwhile,
        cmd_preview_func: None,
        cmd_argt: 17563904,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"enew",
        cmd_func: ex_edit,
        cmd_preview_func: None,
        cmd_argt: 258,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"eval",
        cmd_func: ex_eval,
        cmd_preview_func: None,
        cmd_argt: 17565700,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"ex",
        cmd_func: ex_edit,
        cmd_preview_func: None,
        cmd_argt: 147742,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"execute",
        cmd_func: ex_execute,
        cmd_preview_func: None,
        cmd_argt: 17565700,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"exit",
        cmd_func: ex_exit,
        cmd_preview_func: None,
        cmd_argt: 17432959,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"exmode",
        cmd_func: ex_exmode,
        cmd_preview_func: None,
        cmd_argt: 256,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"exusage",
        cmd_func: ex_exusage,
        cmd_preview_func: None,
        cmd_argt: 256,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"file",
        cmd_func: ex_file,
        cmd_preview_func: None,
        cmd_argt: 4383,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"files",
        cmd_func: buflist_list,
        cmd_preview_func: None,
        cmd_argt: 17301766,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"filetype",
        cmd_func: ex_filetype,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"filter",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 2182,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"find",
        cmd_func: ex_find,
        cmd_preview_func: None,
        cmd_argt: 147871,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"finally",
        cmd_func: ex_finally,
        cmd_preview_func: None,
        cmd_argt: 17563904,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"finish",
        cmd_func: ex_finish,
        cmd_preview_func: None,
        cmd_argt: 17563904,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"first",
        cmd_func: ex_rewind,
        cmd_preview_func: None,
        cmd_argt: 147718,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"fold",
        cmd_func: ex_fold,
        cmd_preview_func: None,
        cmd_argt: 17563969,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"foldclose",
        cmd_func: ex_foldopen,
        cmd_preview_func: None,
        cmd_argt: 17563971,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"folddoopen",
        cmd_func: ex_folddo,
        cmd_preview_func: None,
        cmd_argt: 2213,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"folddoclosed",
        cmd_func: ex_folddo,
        cmd_preview_func: None,
        cmd_argt: 2213,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"foldopen",
        cmd_func: ex_foldopen,
        cmd_preview_func: None,
        cmd_argt: 17563971,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"for",
        cmd_func: ex_while,
        cmd_preview_func: None,
        cmd_argt: 17565700,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"function",
        cmd_func: ex_function,
        cmd_preview_func: None,
        cmd_argt: 17563654,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"fclose",
        cmd_func: ex_fclose,
        cmd_preview_func: None,
        cmd_argt: 259,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"global",
        cmd_func: ex_global,
        cmd_preview_func: None,
        cmd_argt: 17563751,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"goto",
        cmd_func: ex_goto,
        cmd_preview_func: None,
        cmd_argt: 17564929,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"grep",
        cmd_func: ex_make,
        cmd_preview_func: None,
        cmd_argt: 2447,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"grepadd",
        cmd_func: ex_make,
        cmd_preview_func: None,
        cmd_argt: 2447,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"gui",
        cmd_func: ex_nogui,
        cmd_preview_func: None,
        cmd_argt: 17449230,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"gvim",
        cmd_func: ex_nogui,
        cmd_preview_func: None,
        cmd_argt: 17449230,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"help",
        cmd_func: ex_help,
        cmd_preview_func: None,
        cmd_argt: 2054,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"helpclose",
        cmd_func: ex_helpclose,
        cmd_preview_func: None,
        cmd_argt: 256,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"helpgrep",
        cmd_func: ex_helpgrep,
        cmd_preview_func: None,
        cmd_argt: 2180,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"helptags",
        cmd_func: ex_helptags,
        cmd_preview_func: None,
        cmd_argt: 17301900,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"highlight",
        cmd_func: ex_highlight,
        cmd_preview_func: None,
        cmd_argt: 17563910,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"hide",
        cmd_func: ex_hide,
        cmd_preview_func: None,
        cmd_argt: 1287,
        cmd_addr_type: ADDR_WINDOWS,
    },
    CommandDefinition {
        cmd_name: c"history",
        cmd_func: ex_history,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"horizontal",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 2180,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"insert",
        cmd_func: ex_append,
        cmd_preview_func: None,
        cmd_argt: 18350339,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"iabbrev",
        cmd_func: ex_abbreviate,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"iabclear",
        cmd_func: ex_abclear,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"if",
        cmd_func: ex_if,
        cmd_preview_func: None,
        cmd_argt: 17565700,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"ijump",
        cmd_func: ex_findpat,
        cmd_preview_func: None,
        cmd_argt: 103,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"ilist",
        cmd_func: ex_findpat,
        cmd_preview_func: None,
        cmd_argt: 17301607,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"imap",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"imapclear",
        cmd_func: ex_mapclear,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"imenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316101,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"inoremap",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"inoreabbrev",
        cmd_func: ex_abbreviate,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"inoremenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316101,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"intro",
        cmd_func: ex_intro,
        cmd_preview_func: None,
        cmd_argt: 17301760,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"iput",
        cmd_func: ex_iput,
        cmd_preview_func: None,
        cmd_argt: 18355011,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"isearch",
        cmd_func: ex_findpat,
        cmd_preview_func: None,
        cmd_argt: 17301607,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"isplit",
        cmd_func: ex_findpat,
        cmd_preview_func: None,
        cmd_argt: 103,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"iunmap",
        cmd_func: ex_unmap,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"iunabbrev",
        cmd_func: ex_abbreviate,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"iunmenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"join",
        cmd_func: ex_join,
        cmd_preview_func: None,
        cmd_argt: 20448579,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"jumps",
        cmd_func: ex_jumps,
        cmd_preview_func: None,
        cmd_argt: 17301760,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"k",
        cmd_func: ex_mark,
        cmd_preview_func: None,
        cmd_argt: 17563925,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"keepmarks",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 2180,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"keepjumps",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 2180,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"keeppatterns",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 2180,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"keepalt",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 2180,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"list",
        cmd_func: ex_print,
        cmd_preview_func: None,
        cmd_argt: 19400001,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"lNext",
        cmd_func: ex_cnext,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"lNfile",
        cmd_func: ex_cnext,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"last",
        cmd_func: ex_last,
        cmd_preview_func: None,
        cmd_argt: 147718,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"labove",
        cmd_func: ex_cbelow,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"language",
        cmd_func: ex_language,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"laddexpr",
        cmd_func: ex_cexpr,
        cmd_preview_func: None,
        cmd_argt: 2196,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"laddbuffer",
        cmd_func: ex_cbuffer,
        cmd_preview_func: None,
        cmd_argt: 277,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"laddfile",
        cmd_func: ex_cfile,
        cmd_preview_func: None,
        cmd_argt: 284,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lafter",
        cmd_func: ex_cbelow,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"later",
        cmd_func: ex_later,
        cmd_preview_func: None,
        cmd_argt: 17301780,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lbuffer",
        cmd_func: ex_cbuffer,
        cmd_preview_func: None,
        cmd_argt: 279,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"lbefore",
        cmd_func: ex_cbelow,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"lbelow",
        cmd_func: ex_cbelow,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"lbottom",
        cmd_func: ex_cbottom,
        cmd_preview_func: None,
        cmd_argt: 256,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lcd",
        cmd_func: ex_cd,
        cmd_preview_func: None,
        cmd_argt: 17301790,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lchdir",
        cmd_func: ex_cd,
        cmd_preview_func: None,
        cmd_argt: 17301790,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lclose",
        cmd_func: ex_cclose,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"ldo",
        cmd_func: ex_listdo,
        cmd_preview_func: None,
        cmd_argt: 2215,
        cmd_addr_type: ADDR_QUICKFIX_VALID,
    },
    CommandDefinition {
        cmd_name: c"left",
        cmd_func: ex_align,
        cmd_preview_func: None,
        cmd_argt: 18350405,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"leftabove",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 2180,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"let",
        cmd_func: ex_let,
        cmd_preview_func: None,
        cmd_argt: 17565700,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lexpr",
        cmd_func: ex_cexpr,
        cmd_preview_func: None,
        cmd_argt: 2198,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lfile",
        cmd_func: ex_cfile,
        cmd_preview_func: None,
        cmd_argt: 286,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lfdo",
        cmd_func: ex_listdo,
        cmd_preview_func: None,
        cmd_argt: 2215,
        cmd_addr_type: ADDR_QUICKFIX_VALID,
    },
    CommandDefinition {
        cmd_name: c"lfirst",
        cmd_func: ex_cc,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"lgetfile",
        cmd_func: ex_cfile,
        cmd_preview_func: None,
        cmd_argt: 284,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lgetbuffer",
        cmd_func: ex_cbuffer,
        cmd_preview_func: None,
        cmd_argt: 277,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"lgetexpr",
        cmd_func: ex_cexpr,
        cmd_preview_func: None,
        cmd_argt: 2196,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lgrep",
        cmd_func: ex_make,
        cmd_preview_func: None,
        cmd_argt: 2447,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"lgrepadd",
        cmd_func: ex_make,
        cmd_preview_func: None,
        cmd_argt: 2447,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"lhelpgrep",
        cmd_func: ex_helpgrep,
        cmd_preview_func: None,
        cmd_argt: 2180,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lhistory",
        cmd_func: qf_history,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"ll",
        cmd_func: ex_cc,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_QUICKFIX,
    },
    CommandDefinition {
        cmd_name: c"llast",
        cmd_func: ex_cc,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"llist",
        cmd_func: qf_list,
        cmd_preview_func: None,
        cmd_argt: 17301766,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lmap",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lmapclear",
        cmd_func: ex_mapclear,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lmake",
        cmd_func: ex_make,
        cmd_preview_func: None,
        cmd_argt: 2318,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lnoremap",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lnext",
        cmd_func: ex_cnext,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"lnewer",
        cmd_func: qf_age,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"lnfile",
        cmd_func: ex_cnext,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"loadview",
        cmd_func: ex_loadview,
        cmd_preview_func: None,
        cmd_argt: 284,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"loadkeymap",
        cmd_func: ex_loadkeymap,
        cmd_preview_func: None,
        cmd_argt: 17301504,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lockmarks",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 2180,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lockvar",
        cmd_func: ex_lockvar,
        cmd_preview_func: None,
        cmd_argt: 17563782,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"log",
        cmd_func: ex_log,
        cmd_preview_func: None,
        cmd_argt: 260,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lolder",
        cmd_func: qf_age,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"lopen",
        cmd_func: ex_copen,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"lprevious",
        cmd_func: ex_cnext,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"lpfile",
        cmd_func: ex_cnext,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"lrewind",
        cmd_func: ex_cc,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_UNSIGNED,
    },
    CommandDefinition {
        cmd_name: c"ltag",
        cmd_func: ex_tag,
        cmd_preview_func: None,
        cmd_argt: 278,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lunmap",
        cmd_func: ex_unmap,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lua",
        cmd_func: ex_lua,
        cmd_preview_func: None,
        cmd_argt: 17301509,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"luado",
        cmd_func: ex_luado,
        cmd_preview_func: None,
        cmd_argt: 17301669,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"luafile",
        cmd_func: ex_luafile,
        cmd_preview_func: None,
        cmd_argt: 17301661,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"lvimgrep",
        cmd_func: ex_vimgrep,
        cmd_preview_func: None,
        cmd_argt: 16779663,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"lvimgrepadd",
        cmd_func: ex_vimgrep,
        cmd_preview_func: None,
        cmd_argt: 16779663,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"lwindow",
        cmd_func: ex_cwindow,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"ls",
        cmd_func: buflist_list,
        cmd_preview_func: None,
        cmd_argt: 17301766,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"lsp",
        cmd_func: ex_lsp,
        cmd_preview_func: None,
        cmd_argt: 132,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"move",
        cmd_func: ex_copymove,
        cmd_preview_func: None,
        cmd_argt: 18350405,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"mark",
        cmd_func: ex_mark,
        cmd_preview_func: None,
        cmd_argt: 17563925,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"make",
        cmd_func: ex_make,
        cmd_preview_func: None,
        cmd_argt: 2318,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"map",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312006,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"mapclear",
        cmd_func: ex_mapclear,
        cmd_preview_func: None,
        cmd_argt: 17301766,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"marks",
        cmd_func: ex_marks,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"match",
        cmd_func: ex_match,
        cmd_preview_func: None,
        cmd_argt: 17301509,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"menu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316103,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"menutranslate",
        cmd_func: ex_menutranslate,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"messages",
        cmd_func: ex_messages,
        cmd_preview_func: None,
        cmd_argt: 17301765,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"mkexrc",
        cmd_func: ex_mkrc,
        cmd_preview_func: None,
        cmd_argt: 17301790,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"mksession",
        cmd_func: ex_mkrc,
        cmd_preview_func: None,
        cmd_argt: 286,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"mkspell",
        cmd_func: ex_mkspell,
        cmd_preview_func: None,
        cmd_argt: 2446,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"mkvimrc",
        cmd_func: ex_mkrc,
        cmd_preview_func: None,
        cmd_argt: 17301790,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"mkview",
        cmd_func: ex_mkrc,
        cmd_preview_func: None,
        cmd_argt: 286,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"mode",
        cmd_func: ex_mode,
        cmd_preview_func: None,
        cmd_argt: 17301780,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"mzscheme",
        cmd_func: ex_script_ni,
        cmd_preview_func: None,
        cmd_argt: 17563813,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"mzfile",
        cmd_func: ex_ni,
        cmd_preview_func: None,
        cmd_argt: 17301661,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"next",
        cmd_func: ex_next,
        cmd_preview_func: None,
        cmd_argt: 147727,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"new",
        cmd_func: ex_splitview,
        cmd_preview_func: None,
        cmd_argt: 147743,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"nmap",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"nmapclear",
        cmd_func: ex_mapclear,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"nmenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316101,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"nnoremap",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"nnoremenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316101,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"noremap",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312006,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"noautocmd",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 2180,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"nohlsearch",
        cmd_func: ex_nohlsearch,
        cmd_preview_func: None,
        cmd_argt: 17563904,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"noreabbrev",
        cmd_func: ex_abbreviate,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"noremenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316103,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"noswapfile",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 2180,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"normal",
        cmd_func: ex_normal,
        cmd_preview_func: None,
        cmd_argt: 17574023,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"number",
        cmd_func: ex_print,
        cmd_preview_func: None,
        cmd_argt: 19400001,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"nunmap",
        cmd_func: ex_unmap,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"nunmenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"oldfiles",
        cmd_func: ex_oldfiles,
        cmd_preview_func: None,
        cmd_argt: 17563906,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"omap",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"omapclear",
        cmd_func: ex_mapclear,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"omenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316101,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"only",
        cmd_func: ex_only,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_WINDOWS,
    },
    CommandDefinition {
        cmd_name: c"onoremap",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"onoremenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316101,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"options",
        cmd_func: ex_options,
        cmd_preview_func: None,
        cmd_argt: 256,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"ounmap",
        cmd_func: ex_unmap,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"ounmenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"ownsyntax",
        cmd_func: ex_ownsyntax,
        cmd_preview_func: None,
        cmd_argt: 17565700,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"print",
        cmd_func: ex_print,
        cmd_preview_func: None,
        cmd_argt: 19662145,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"packadd",
        cmd_func: ex_packadd,
        cmd_preview_func: None,
        cmd_argt: 17564062,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"packdel",
        cmd_func: ex_packdel,
        cmd_preview_func: None,
        cmd_argt: 390,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"packloadall",
        cmd_func: ex_packloadall,
        cmd_preview_func: None,
        cmd_argt: 17563906,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"packupdate",
        cmd_func: ex_packupdate,
        cmd_preview_func: None,
        cmd_argt: 262,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"pbuffer",
        cmd_func: ex_pbuffer,
        cmd_preview_func: None,
        cmd_argt: 115975,
        cmd_addr_type: ADDR_BUFFERS,
    },
    CommandDefinition {
        cmd_name: c"pclose",
        cmd_func: ex_pclose,
        cmd_preview_func: None,
        cmd_argt: 258,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"perl",
        cmd_func: ex_perl,
        cmd_preview_func: None,
        cmd_argt: 17563813,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"perldo",
        cmd_func: ex_perldo,
        cmd_preview_func: None,
        cmd_argt: 17301669,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"perlfile",
        cmd_func: ex_perlfile,
        cmd_preview_func: None,
        cmd_argt: 17301661,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"pedit",
        cmd_func: ex_pedit,
        cmd_preview_func: None,
        cmd_argt: 147742,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"pop",
        cmd_func: ex_tag,
        cmd_preview_func: None,
        cmd_argt: 5379,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"popup",
        cmd_func: ex_popup,
        cmd_preview_func: None,
        cmd_argt: 17303942,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"ppop",
        cmd_func: ex_ptag,
        cmd_preview_func: None,
        cmd_argt: 5379,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"preserve",
        cmd_func: ex_preserve,
        cmd_preview_func: None,
        cmd_argt: 256,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"previous",
        cmd_func: ex_previous,
        cmd_preview_func: None,
        cmd_argt: 148743,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"profile",
        cmd_func: ex_profile,
        cmd_preview_func: None,
        cmd_argt: 17301766,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"profdel",
        cmd_func: ex_breakdel,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"psearch",
        cmd_func: ex_psearch,
        cmd_preview_func: None,
        cmd_argt: 103,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"ptag",
        cmd_func: ex_ptag,
        cmd_preview_func: None,
        cmd_argt: 4375,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"ptNext",
        cmd_func: ex_ptag,
        cmd_preview_func: None,
        cmd_argt: 4355,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"ptfirst",
        cmd_func: ex_ptag,
        cmd_preview_func: None,
        cmd_argt: 4355,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"ptjump",
        cmd_func: ex_ptag,
        cmd_preview_func: None,
        cmd_argt: 278,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"ptlast",
        cmd_func: ex_ptag,
        cmd_preview_func: None,
        cmd_argt: 258,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"ptnext",
        cmd_func: ex_ptag,
        cmd_preview_func: None,
        cmd_argt: 4355,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"ptprevious",
        cmd_func: ex_ptag,
        cmd_preview_func: None,
        cmd_argt: 4355,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"ptrewind",
        cmd_func: ex_ptag,
        cmd_preview_func: None,
        cmd_argt: 4355,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"ptselect",
        cmd_func: ex_ptag,
        cmd_preview_func: None,
        cmd_argt: 278,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"put",
        cmd_func: ex_put,
        cmd_preview_func: None,
        cmd_argt: 18355011,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"pwd",
        cmd_func: ex_pwd,
        cmd_preview_func: None,
        cmd_argt: 17301760,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"python",
        cmd_func: ex_python3,
        cmd_preview_func: None,
        cmd_argt: 17301637,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"pydo",
        cmd_func: ex_pydo3,
        cmd_preview_func: None,
        cmd_argt: 17301669,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"pyfile",
        cmd_func: ex_py3file,
        cmd_preview_func: None,
        cmd_argt: 17301661,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"py3",
        cmd_func: ex_python3,
        cmd_preview_func: None,
        cmd_argt: 17301637,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"py3do",
        cmd_func: ex_pydo3,
        cmd_preview_func: None,
        cmd_argt: 17301669,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"python3",
        cmd_func: ex_python3,
        cmd_preview_func: None,
        cmd_argt: 17301637,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"py3file",
        cmd_func: ex_py3file,
        cmd_preview_func: None,
        cmd_argt: 17301661,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"pyx",
        cmd_func: ex_python3,
        cmd_preview_func: None,
        cmd_argt: 17301637,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"pyxdo",
        cmd_func: ex_pydo3,
        cmd_preview_func: None,
        cmd_argt: 17301669,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"pythonx",
        cmd_func: ex_python3,
        cmd_preview_func: None,
        cmd_argt: 17301637,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"pyxfile",
        cmd_func: ex_py3file,
        cmd_preview_func: None,
        cmd_argt: 17301661,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"quit",
        cmd_func: ex_quit,
        cmd_preview_func: None,
        cmd_argt: 17302787,
        cmd_addr_type: ADDR_WINDOWS,
    },
    CommandDefinition {
        cmd_name: c"quitall",
        cmd_func: ex_quitall,
        cmd_preview_func: None,
        cmd_argt: 258,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"qall",
        cmd_func: ex_quitall,
        cmd_preview_func: None,
        cmd_argt: 17301762,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"read",
        cmd_func: ex_read,
        cmd_preview_func: None,
        cmd_argt: 18485599,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"recover",
        cmd_func: ex_recover,
        cmd_preview_func: None,
        cmd_argt: 286,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"redo",
        cmd_func: ex_redo,
        cmd_preview_func: None,
        cmd_argt: 17301760,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"redir",
        cmd_func: ex_redir,
        cmd_preview_func: None,
        cmd_argt: 17301774,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"redraw",
        cmd_func: ex_redraw,
        cmd_preview_func: None,
        cmd_argt: 17301762,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"redrawstatus",
        cmd_func: ex_redrawstatus,
        cmd_preview_func: None,
        cmd_argt: 17301762,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"redrawtabline",
        cmd_func: ex_redrawtabline,
        cmd_preview_func: None,
        cmd_argt: 17301760,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"registers",
        cmd_func: ex_display,
        cmd_preview_func: None,
        cmd_argt: 17565956,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"resize",
        cmd_func: ex_resize,
        cmd_preview_func: None,
        cmd_argt: 17301781,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"restart",
        cmd_func: ex_restart,
        cmd_preview_func: None,
        cmd_argt: 18438,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"retab",
        cmd_func: ex_retab,
        cmd_preview_func: None,
        cmd_argt: 18350455,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"return",
        cmd_func: ex_return,
        cmd_preview_func: None,
        cmd_argt: 17565700,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"rewind",
        cmd_func: ex_rewind,
        cmd_preview_func: None,
        cmd_argt: 147718,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"right",
        cmd_func: ex_align,
        cmd_preview_func: None,
        cmd_argt: 18350405,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"rightbelow",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 2180,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"rshada",
        cmd_func: ex_shada,
        cmd_preview_func: None,
        cmd_argt: 17301790,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"runtime",
        cmd_func: ex_runtime,
        cmd_preview_func: None,
        cmd_argt: 17564046,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"rundo",
        cmd_func: ex_rundo,
        cmd_preview_func: None,
        cmd_argt: 156,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"ruby",
        cmd_func: ex_ruby,
        cmd_preview_func: None,
        cmd_argt: 17301637,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"rubydo",
        cmd_func: ex_rubydo,
        cmd_preview_func: None,
        cmd_argt: 17301669,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"rubyfile",
        cmd_func: ex_rubyfile,
        cmd_preview_func: None,
        cmd_argt: 17301661,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"rviminfo",
        cmd_func: ex_shada,
        cmd_preview_func: None,
        cmd_argt: 17301790,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"substitute",
        cmd_func: ex_substitute,
        cmd_preview_func: Some(ex_substitute_preview),
        cmd_argt: 151519301,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"sNext",
        cmd_func: ex_previous,
        cmd_preview_func: None,
        cmd_argt: 148743,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"sargument",
        cmd_func: ex_argument,
        cmd_preview_func: None,
        cmd_argt: 148743,
        cmd_addr_type: ADDR_ARGUMENTS,
    },
    CommandDefinition {
        cmd_name: c"sall",
        cmd_func: ex_all,
        cmd_preview_func: None,
        cmd_argt: 1283,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"sandbox",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 2180,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"saveas",
        cmd_func: ex_write,
        cmd_preview_func: None,
        cmd_argt: 17432862,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"sbuffer",
        cmd_func: ex_buffer,
        cmd_preview_func: None,
        cmd_argt: 115975,
        cmd_addr_type: ADDR_BUFFERS,
    },
    CommandDefinition {
        cmd_name: c"sbNext",
        cmd_func: ex_bprevious,
        cmd_preview_func: None,
        cmd_argt: 17665,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"sball",
        cmd_func: ex_buffer_all,
        cmd_preview_func: None,
        cmd_argt: 17665,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"sbfirst",
        cmd_func: ex_brewind,
        cmd_preview_func: None,
        cmd_argt: 16640,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"sblast",
        cmd_func: ex_blast,
        cmd_preview_func: None,
        cmd_argt: 16640,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"sbmodified",
        cmd_func: ex_bmodified,
        cmd_preview_func: None,
        cmd_argt: 17665,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"sbnext",
        cmd_func: ex_bnext,
        cmd_preview_func: None,
        cmd_argt: 17665,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"sbprevious",
        cmd_func: ex_bprevious,
        cmd_preview_func: None,
        cmd_argt: 17665,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"sbrewind",
        cmd_func: ex_brewind,
        cmd_preview_func: None,
        cmd_argt: 16640,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"scriptnames",
        cmd_func: ex_scriptnames,
        cmd_preview_func: None,
        cmd_argt: 17302799,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"scriptencoding",
        cmd_func: ex_scriptencoding,
        cmd_preview_func: None,
        cmd_argt: 17301780,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"set",
        cmd_func: ex_set,
        cmd_preview_func: None,
        cmd_argt: 17563910,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"setfiletype",
        cmd_func: ex_setfiletype,
        cmd_preview_func: None,
        cmd_argt: 17301892,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"setglobal",
        cmd_func: ex_set,
        cmd_preview_func: None,
        cmd_argt: 17563910,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"setlocal",
        cmd_func: ex_set,
        cmd_preview_func: None,
        cmd_argt: 17563910,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"sfind",
        cmd_func: ex_splitview,
        cmd_preview_func: None,
        cmd_argt: 147871,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"sfirst",
        cmd_func: ex_rewind,
        cmd_preview_func: None,
        cmd_argt: 147718,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"simalt",
        cmd_func: ex_ni,
        cmd_preview_func: None,
        cmd_argt: 17301908,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"sign",
        cmd_func: ex_sign,
        cmd_preview_func: None,
        cmd_argt: 17301637,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"silent",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 17565830,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"sleep",
        cmd_func: ex_sleep,
        cmd_preview_func: None,
        cmd_argt: 17302791,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"slast",
        cmd_func: ex_last,
        cmd_preview_func: None,
        cmd_argt: 147718,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"smagic",
        cmd_func: ex_substitute,
        cmd_preview_func: Some(ex_substitute_preview),
        cmd_argt: 151519301,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"smap",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"smapclear",
        cmd_func: ex_mapclear,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"smenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316101,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"snext",
        cmd_func: ex_next,
        cmd_preview_func: None,
        cmd_argt: 147727,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"snomagic",
        cmd_func: ex_substitute,
        cmd_preview_func: Some(ex_substitute_preview),
        cmd_argt: 151519301,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"snoremap",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"snoremenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316101,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"source",
        cmd_func: ex_source,
        cmd_preview_func: None,
        cmd_argt: 17563967,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"sort",
        cmd_func: ex_sort,
        cmd_preview_func: None,
        cmd_argt: 1050727,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"split",
        cmd_func: ex_splitview,
        cmd_preview_func: None,
        cmd_argt: 147743,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"spellgood",
        cmd_func: ex_spell,
        cmd_preview_func: None,
        cmd_argt: 391,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"spelldump",
        cmd_func: ex_spelldump,
        cmd_preview_func: None,
        cmd_argt: 258,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"spellinfo",
        cmd_func: ex_spellinfo,
        cmd_preview_func: None,
        cmd_argt: 256,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"spellrepall",
        cmd_func: ex_spellrepall,
        cmd_preview_func: None,
        cmd_argt: 256,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"spellrare",
        cmd_func: ex_spell,
        cmd_preview_func: None,
        cmd_argt: 391,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"spellundo",
        cmd_func: ex_spell,
        cmd_preview_func: None,
        cmd_argt: 391,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"spellwrong",
        cmd_func: ex_spell,
        cmd_preview_func: None,
        cmd_argt: 391,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"sprevious",
        cmd_func: ex_previous,
        cmd_preview_func: None,
        cmd_argt: 148743,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"srewind",
        cmd_func: ex_rewind,
        cmd_preview_func: None,
        cmd_argt: 147718,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"stop",
        cmd_func: ex_stop,
        cmd_preview_func: None,
        cmd_argt: 17301762,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"stag",
        cmd_func: ex_stag,
        cmd_preview_func: None,
        cmd_argt: 4375,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"startinsert",
        cmd_func: ex_startinsert,
        cmd_preview_func: None,
        cmd_argt: 17301762,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"startgreplace",
        cmd_func: ex_startinsert,
        cmd_preview_func: None,
        cmd_argt: 17301762,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"startreplace",
        cmd_func: ex_startinsert,
        cmd_preview_func: None,
        cmd_argt: 17301762,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"stopinsert",
        cmd_func: ex_stopinsert,
        cmd_preview_func: None,
        cmd_argt: 17301762,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"stjump",
        cmd_func: ex_stag,
        cmd_preview_func: None,
        cmd_argt: 278,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"stselect",
        cmd_func: ex_stag,
        cmd_preview_func: None,
        cmd_argt: 278,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"sunhide",
        cmd_func: ex_buffer_all,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"sunmap",
        cmd_func: ex_unmap,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"sunmenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"suspend",
        cmd_func: ex_stop,
        cmd_preview_func: None,
        cmd_argt: 17301762,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"sview",
        cmd_func: ex_splitview,
        cmd_preview_func: None,
        cmd_argt: 147743,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"swapname",
        cmd_func: ex_swapname,
        cmd_preview_func: None,
        cmd_argt: 17301760,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"syntax",
        cmd_func: ex_syntax,
        cmd_preview_func: None,
        cmd_argt: 17303556,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"syntime",
        cmd_func: ex_syntime,
        cmd_preview_func: None,
        cmd_argt: 17301908,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"syncbind",
        cmd_func: ex_syncbind,
        cmd_preview_func: None,
        cmd_argt: 256,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"t",
        cmd_func: ex_copymove,
        cmd_preview_func: None,
        cmd_argt: 18350405,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"tcd",
        cmd_func: ex_cd,
        cmd_preview_func: None,
        cmd_argt: 17301790,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"tchdir",
        cmd_func: ex_cd,
        cmd_preview_func: None,
        cmd_argt: 17301790,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"tNext",
        cmd_func: ex_tag,
        cmd_preview_func: None,
        cmd_argt: 4355,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"tag",
        cmd_func: ex_tag,
        cmd_preview_func: None,
        cmd_argt: 4375,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"tags",
        cmd_func: do_tags,
        cmd_preview_func: None,
        cmd_argt: 17301760,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"tab",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 6277,
        cmd_addr_type: ADDR_TABS,
    },
    CommandDefinition {
        cmd_name: c"tabclose",
        cmd_func: ex_tabclose,
        cmd_preview_func: None,
        cmd_argt: 17305879,
        cmd_addr_type: ADDR_TABS,
    },
    CommandDefinition {
        cmd_name: c"tabdo",
        cmd_func: ex_listdo,
        cmd_preview_func: None,
        cmd_argt: 2213,
        cmd_addr_type: ADDR_TABS,
    },
    CommandDefinition {
        cmd_name: c"tabedit",
        cmd_func: ex_splitview,
        cmd_preview_func: None,
        cmd_argt: 151839,
        cmd_addr_type: ADDR_TABS,
    },
    CommandDefinition {
        cmd_name: c"tabfind",
        cmd_func: ex_splitview,
        cmd_preview_func: None,
        cmd_argt: 151967,
        cmd_addr_type: ADDR_TABS,
    },
    CommandDefinition {
        cmd_name: c"tabfirst",
        cmd_func: ex_tabnext,
        cmd_preview_func: None,
        cmd_argt: 256,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"tabmove",
        cmd_func: ex_tabmove,
        cmd_preview_func: None,
        cmd_argt: 4373,
        cmd_addr_type: ADDR_TABS,
    },
    CommandDefinition {
        cmd_name: c"tablast",
        cmd_func: ex_tabnext,
        cmd_preview_func: None,
        cmd_argt: 256,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"tabnext",
        cmd_func: ex_tabnext,
        cmd_preview_func: None,
        cmd_argt: 4373,
        cmd_addr_type: ADDR_TABS,
    },
    CommandDefinition {
        cmd_name: c"tabnew",
        cmd_func: ex_splitview,
        cmd_preview_func: None,
        cmd_argt: 151839,
        cmd_addr_type: ADDR_TABS,
    },
    CommandDefinition {
        cmd_name: c"tabonly",
        cmd_func: ex_tabonly,
        cmd_preview_func: None,
        cmd_argt: 17305879,
        cmd_addr_type: ADDR_TABS,
    },
    CommandDefinition {
        cmd_name: c"tabprevious",
        cmd_func: ex_tabnext,
        cmd_preview_func: None,
        cmd_argt: 4373,
        cmd_addr_type: ADDR_TABS_RELATIVE,
    },
    CommandDefinition {
        cmd_name: c"tabNext",
        cmd_func: ex_tabnext,
        cmd_preview_func: None,
        cmd_argt: 4373,
        cmd_addr_type: ADDR_TABS_RELATIVE,
    },
    CommandDefinition {
        cmd_name: c"tabrewind",
        cmd_func: ex_tabnext,
        cmd_preview_func: None,
        cmd_argt: 256,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"tabs",
        cmd_func: ex_tabs,
        cmd_preview_func: None,
        cmd_argt: 17301760,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"tcl",
        cmd_func: ex_script_ni,
        cmd_preview_func: None,
        cmd_argt: 17301637,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"tcldo",
        cmd_func: ex_ni,
        cmd_preview_func: None,
        cmd_argt: 17301669,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"tclfile",
        cmd_func: ex_ni,
        cmd_preview_func: None,
        cmd_argt: 17301661,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"terminal",
        cmd_func: ex_terminal,
        cmd_preview_func: None,
        cmd_argt: 17301518,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"tfirst",
        cmd_func: ex_tag,
        cmd_preview_func: None,
        cmd_argt: 4355,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"throw",
        cmd_func: ex_throw,
        cmd_preview_func: None,
        cmd_argt: 17563780,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"tjump",
        cmd_func: ex_tag,
        cmd_preview_func: None,
        cmd_argt: 278,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"tlast",
        cmd_func: ex_tag,
        cmd_preview_func: None,
        cmd_argt: 258,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"tlmenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316101,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"tlnoremenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316101,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"tlunmenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"tmenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316101,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"tmap",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"tmapclear",
        cmd_func: ex_mapclear,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"tnext",
        cmd_func: ex_tag,
        cmd_preview_func: None,
        cmd_argt: 4355,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"tnoremap",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"topleft",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 2180,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"tprevious",
        cmd_func: ex_tag,
        cmd_preview_func: None,
        cmd_argt: 4355,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"trewind",
        cmd_func: ex_tag,
        cmd_preview_func: None,
        cmd_argt: 4355,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"trust",
        cmd_func: ex_trust,
        cmd_preview_func: None,
        cmd_argt: 16777500,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"try",
        cmd_func: ex_try,
        cmd_preview_func: None,
        cmd_argt: 17563904,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"tselect",
        cmd_func: ex_tag,
        cmd_preview_func: None,
        cmd_argt: 278,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"tunmenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"tunmap",
        cmd_func: ex_unmap,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"undo",
        cmd_func: ex_undo,
        cmd_preview_func: None,
        cmd_argt: 17306883,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"undojoin",
        cmd_func: ex_undojoin,
        cmd_preview_func: None,
        cmd_argt: 17301760,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"undolist",
        cmd_func: ex_undolist,
        cmd_preview_func: None,
        cmd_argt: 17301760,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"unabbreviate",
        cmd_func: ex_abbreviate,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"unhide",
        cmd_func: ex_buffer_all,
        cmd_preview_func: None,
        cmd_argt: 1281,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"uniq",
        cmd_func: ex_uniq,
        cmd_preview_func: None,
        cmd_argt: 1050727,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"unlet",
        cmd_func: ex_unlet,
        cmd_preview_func: None,
        cmd_argt: 17563782,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"unlockvar",
        cmd_func: ex_lockvar,
        cmd_preview_func: None,
        cmd_argt: 17563782,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"unmap",
        cmd_func: ex_unmap,
        cmd_preview_func: None,
        cmd_argt: 17312006,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"unmenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17312006,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"unsilent",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 17565828,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"update",
        cmd_func: ex_update,
        cmd_preview_func: None,
        cmd_argt: 131455,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"uptime",
        cmd_func: ex_uptime,
        cmd_preview_func: None,
        cmd_argt: 17301504,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"vglobal",
        cmd_func: ex_global,
        cmd_preview_func: None,
        cmd_argt: 17301605,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"version",
        cmd_func: ex_version,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"verbose",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 17565829,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"vertical",
        cmd_func: ex_wrongmodifier,
        cmd_preview_func: None,
        cmd_argt: 2180,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"visual",
        cmd_func: ex_edit,
        cmd_preview_func: None,
        cmd_argt: 147742,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"view",
        cmd_func: ex_edit,
        cmd_preview_func: None,
        cmd_argt: 147742,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"vimgrep",
        cmd_func: ex_vimgrep,
        cmd_preview_func: None,
        cmd_argt: 16779663,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"vimgrepadd",
        cmd_func: ex_vimgrep,
        cmd_preview_func: None,
        cmd_argt: 16779663,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"viusage",
        cmd_func: ex_viusage,
        cmd_preview_func: None,
        cmd_argt: 256,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"vmap",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"vmapclear",
        cmd_func: ex_mapclear,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"vmenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316101,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"vnoremap",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"vnew",
        cmd_func: ex_splitview,
        cmd_preview_func: None,
        cmd_argt: 147743,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"vnoremenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316101,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"vsplit",
        cmd_func: ex_splitview,
        cmd_preview_func: None,
        cmd_argt: 147743,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"vunmap",
        cmd_func: ex_unmap,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"vunmenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"write",
        cmd_func: ex_write,
        cmd_preview_func: None,
        cmd_argt: 17432959,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"wNext",
        cmd_func: ex_wnext,
        cmd_preview_func: None,
        cmd_argt: 131423,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"wall",
        cmd_func: do_wqall,
        cmd_preview_func: None,
        cmd_argt: 17432834,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"while",
        cmd_func: ex_while,
        cmd_preview_func: None,
        cmd_argt: 17565700,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"winsize",
        cmd_func: ex_winsize,
        cmd_preview_func: None,
        cmd_argt: 388,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"wincmd",
        cmd_func: ex_wincmd,
        cmd_preview_func: None,
        cmd_argt: 17302677,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"windo",
        cmd_func: ex_listdo,
        cmd_preview_func: None,
        cmd_argt: 2213,
        cmd_addr_type: ADDR_WINDOWS,
    },
    CommandDefinition {
        cmd_name: c"winpos",
        cmd_func: ex_ni,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"wnext",
        cmd_func: ex_wnext,
        cmd_preview_func: None,
        cmd_argt: 131359,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"wprevious",
        cmd_func: ex_wnext,
        cmd_preview_func: None,
        cmd_argt: 131359,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"wq",
        cmd_func: ex_exit,
        cmd_preview_func: None,
        cmd_argt: 131455,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"wqall",
        cmd_func: do_wqall,
        cmd_preview_func: None,
        cmd_argt: 131358,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"wshada",
        cmd_func: ex_shada,
        cmd_preview_func: None,
        cmd_argt: 17301790,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"wundo",
        cmd_func: ex_wundo,
        cmd_preview_func: None,
        cmd_argt: 158,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"wviminfo",
        cmd_func: ex_shada,
        cmd_preview_func: None,
        cmd_argt: 17301790,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"xit",
        cmd_func: ex_exit,
        cmd_preview_func: None,
        cmd_argt: 17432959,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"xall",
        cmd_func: do_wqall,
        cmd_preview_func: None,
        cmd_argt: 258,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"xmap",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"xmapclear",
        cmd_func: ex_mapclear,
        cmd_preview_func: None,
        cmd_argt: 17301764,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"xmenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316101,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"xnoremap",
        cmd_func: ex_map,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"xnoremenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17316101,
        cmd_addr_type: ADDR_OTHER,
    },
    CommandDefinition {
        cmd_name: c"xunmap",
        cmd_func: ex_unmap,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"xunmenu",
        cmd_func: ex_menu,
        cmd_preview_func: None,
        cmd_argt: 17312004,
        cmd_addr_type: ADDR_NONE,
    },
    CommandDefinition {
        cmd_name: c"yank",
        cmd_func: ex_operators,
        cmd_preview_func: None,
        cmd_argt: 17303361,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"z",
        cmd_func: ex_z,
        cmd_preview_func: None,
        cmd_argt: 19398983,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"!",
        cmd_func: ex_bang,
        cmd_preview_func: None,
        cmd_argt: 17301583,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"#",
        cmd_func: ex_print,
        cmd_preview_func: None,
        cmd_argt: 19400001,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"&",
        cmd_func: ex_substitute,
        cmd_preview_func: None,
        cmd_argt: 18350149,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"<",
        cmd_func: ex_operators,
        cmd_preview_func: None,
        cmd_argt: 20448577,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"=",
        cmd_func: ex_equal,
        cmd_preview_func: None,
        cmd_argt: 17432613,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c">",
        cmd_func: ex_operators,
        cmd_preview_func: None,
        cmd_argt: 20448577,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"@",
        cmd_func: ex_at,
        cmd_preview_func: None,
        cmd_argt: 17301829,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"~",
        cmd_func: ex_substitute,
        cmd_preview_func: None,
        cmd_argt: 18350149,
        cmd_addr_type: ADDR_LINES,
    },
    CommandDefinition {
        cmd_name: c"Next",
        cmd_func: ex_previous,
        cmd_preview_func: None,
        cmd_argt: 148743,
        cmd_addr_type: ADDR_OTHER,
    },
];

const CMDIDXS1: [u16; 26] = [
    0, 20, 45, 111, 135, 157, 173, 179, 187, 206, 208, 213, 276, 294, 311, 322, 363, 366, 388, 453,
    498, 511, 529, 544, 553, 554,
];

const CMDIDXS2: [[u8; 26]; 26] = [
    [
        0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 5, 6, 0, 0, 0, 7, 16, 0, 17, 0, 0, 0, 0, 0,
    ],
    [
        2, 0, 5, 7, 8, 9, 0, 0, 0, 0, 0, 10, 11, 12, 13, 14, 0, 15, 0, 0, 0, 0, 24, 0, 0, 0,
    ],
    [
        3, 12, 16, 18, 20, 22, 25, 0, 0, 0, 0, 34, 38, 41, 47, 58, 60, 61, 0, 0, 62, 0, 65, 0, 0, 0,
    ],
    [
        0, 0, 0, 0, 0, 0, 0, 0, 8, 17, 0, 18, 0, 0, 19, 0, 0, 21, 22, 0, 0, 0, 0, 0, 0, 0,
    ],
    [
        1, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 7, 9, 10, 0, 0, 0, 0, 0, 0, 0, 16, 0, 17, 0, 0,
    ],
    [
        0, 0, 15, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8, 0, 0, 0, 0, 0, 14, 0, 0, 0, 0, 0,
    ],
    [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 2, 0, 0, 4, 5, 0, 0, 0, 0,
    ],
    [
        0, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ],
    [
        1, 0, 0, 0, 0, 3, 0, 0, 0, 4, 0, 5, 6, 0, 0, 13, 0, 0, 14, 0, 16, 0, 0, 0, 0, 0,
    ],
    [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0,
    ],
    [
        0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ],
    [
        3, 11, 15, 18, 19, 23, 26, 31, 0, 0, 0, 33, 36, 39, 43, 50, 0, 52, 61, 53, 54, 58, 60, 0,
        0, 0,
    ],
    [
        1, 0, 0, 0, 7, 0, 0, 0, 0, 0, 10, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 16,
    ],
    [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 5, 7, 0, 0, 0, 0, 0, 14, 0, 0, 0, 0, 0,
    ],
    [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 4, 0, 7, 0, 0, 0, 0, 8, 0, 10, 0, 0, 0,
    ],
    [
        1, 5, 6, 0, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 11, 13, 0, 0, 18, 19, 28, 0, 29, 0, 30, 0,
    ],
    [
        2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ],
    [
        0, 0, 0, 0, 0, 0, 0, 0, 13, 0, 0, 0, 0, 0, 0, 0, 0, 0, 15, 0, 16, 21, 0, 0, 0, 0,
    ],
    [
        2, 6, 15, 0, 17, 21, 0, 0, 23, 0, 0, 26, 28, 32, 36, 38, 0, 47, 0, 48, 0, 60, 61, 0, 62, 0,
    ],
    [
        4, 0, 1, 0, 24, 25, 0, 26, 0, 27, 0, 28, 32, 35, 37, 38, 0, 39, 42, 0, 43, 0, 0, 0, 0, 0,
    ],
    [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 11, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ],
    [
        0, 0, 0, 0, 1, 0, 0, 0, 4, 0, 0, 0, 9, 12, 0, 0, 0, 0, 15, 0, 16, 0, 0, 0, 0, 0,
    ],
    [
        2, 0, 0, 0, 0, 0, 0, 3, 4, 0, 0, 0, 0, 8, 0, 9, 10, 0, 12, 0, 13, 14, 0, 0, 0, 0,
    ],
    [
        1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 5, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0, 0, 0,
    ],
    [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ],
    [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ],
];

fn save_dbg_stuff(dsp: &mut DbgStuff) {
    dsp.trylevel = exc_state().trylevel.get();
    exc_state().trylevel.set(0);
    dsp.force_abort = i32::from(exc_state().force_abort.get());
    exc_state().force_abort.set(false);
    dsp.caught_stack = exc_state().take_caught_stack();
    dsp.vv_exception = v_exception(None);
    dsp.vv_throwpoint = v_throwpoint(None);

    // Necessary for debugging an inactive ":catch", ":finally", ":endtry".
    dsp.did_emsg = msg_state().did_emsg.get();
    msg_state().did_emsg.set(0);
    dsp.got_int = i32::from(input_state().got_int.get());
    input_state().got_int.set(false);
    dsp.did_throw = exc_state().did_throw.get();
    exc_state().did_throw.set(false);
    dsp.need_rethrow = i32::from(exc_state().need_rethrow.get());
    exc_state().need_rethrow.set(false);
    dsp.check_cstack = i32::from(DOCMD_STATE.with(|s| s.check_cstack.replace(false)));
    dsp.current_exception = exc_state().current_exception.take();
}

fn restore_dbg_stuff(dsp: &mut DbgStuff) {
    exc_state().suppress_errthrow.set(false);
    exc_state().trylevel.set(dsp.trylevel);
    exc_state().force_abort.set(dsp.force_abort != 0);
    exc_state().set_caught_stack(std::mem::take(&mut dsp.caught_stack));
    v_exception(dsp.vv_exception.take());
    v_throwpoint(dsp.vv_throwpoint.take());
    msg_state().did_emsg.set(dsp.did_emsg);
    input_state().got_int.set(dsp.got_int != 0);
    exc_state().did_throw.set(dsp.did_throw);
    exc_state().need_rethrow.set(dsp.need_rethrow != 0);
    DOCMD_STATE.with(|s| s.check_cstack.set(dsp.check_cstack != 0));
    exc_state()
        .current_exception
        .set(dsp.current_exception.take());
}

/// Check if ffname differs from fnum.
fn is_other_file(fnum: i32, ffname: Option<&CStr>) -> bool {
    if fnum != 0 {
        if fnum == curbuf().b_fnum.get() {
            return false;
        }
        return true;
    }

    let Some(ffname) = ffname else {
        return true;
    };

    if ffname.to_bytes().is_empty() {
        return false;
    }

    if curbuf().file_id.get().is_none()
        && curbuf().b_sfname.get().is_some()
        && !curbuf().sfname_bytes().is_empty()
    {
        return !path_equal(
            ffname.to_bytes(),
            &curbuf().sfname_bytes(),
            PathCmp::Literal,
        );
    }

    otherfile(Some(ffname))
}

/// Print the executed command for when 'verbose' is set.
fn msg_verbose_cmd(lnum: Linenr, cmd: &CStr) {
    msg_state()
        .no_wait_return
        .set(msg_state().no_wait_return.get() + (1));
    verbose_enter_scroll();

    if lnum == 0 {
        let _ = smsg!(0, gettext(c"Executing: %s"), cmd);
    } else {
        let _ = smsg!(0, gettext(c"line %d: %s"), lnum, cmd);
    }
    if msg_state().msg_silent.get() == 0 {
        msg_puts(c"\n");
    }

    verbose_leave_scroll();
    msg_state()
        .no_wait_return
        .set(msg_state().no_wait_return.get() - (1));
}

/// Start executing an Ex command line.
fn do_cmdline_start() -> bool {
    debug_assert!(DOCMD_STATE.with(|s| s.cmdline_call_depth.get()) >= 0);
    if DOCMD_STATE.with(|s| s.cmdline_call_depth.get()) >= 200
        && OptInt::from(DOCMD_STATE.with(|s| s.cmdline_call_depth.get())) >= opt_vars().p_mfd.get()
    {
        return false;
    }
    DOCMD_STATE.with(|s| s.cmdline_call_depth.set(s.cmdline_call_depth.get() + (1)));
    start_batch_changes();
    true
}

/// End executing an Ex command line.
fn do_cmdline_end() {
    DOCMD_STATE.with(|s| s.cmdline_call_depth.set(s.cmdline_call_depth.get() - (1)));
    debug_assert!(DOCMD_STATE.with(|s| s.cmdline_call_depth.get()) >= 0);
    end_batch_changes();
}

/// Execute a simple command line.  Used for translated commands like "*".
pub fn do_cmdline_cmd(cmd: &[u8]) -> bool {
    do_cmdline(
        Some(cmd),
        LineGetter::None,
        DOCMD_VERBOSE | DOCMD_NOWAIT | DOCMD_KEYTYPED,
    )
}

/// do_cmdline(): execute one Ex command line
pub fn do_cmdline(cmdline: Option<&[u8]>, fgetline: LineGetter, flags: i32) -> bool {
    static RECURSIVE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

    {
        let mut cmdline_buf: Vec<u8> = Vec::new();
        let mut used_getline = false;
        let mut msg_didout_before_start = false;
        let mut count: i32 = 0;
        let mut did_inc = false;
        let mut did_block = false;
        let mut retval = true;
        let mut cstack = Box::<Cstack>::default();
        let mut current_line: i32 = 0;
        let mut fname_opt: Option<&CStr> = None;
        let sname_owned: Option<std::ffi::CString>;
        let mut debug_saved = DbgStuff::new();

        let mut cmd_getline: LineGetter;
        let cmd_loop_cookie = std::rc::Rc::new(std::cell::RefCell::new(LoopCookie::new()));

        let saved_msg_list = exc_state().replace_msg_list(Some(Vec::new()));

        if !do_cmdline_start() {
            let _ = emsg(gettext(E_COMMAND_TOO_RECURSIVE));
            do_errthrow(None, None);
            exc_state().set_msg_list(saved_msg_list);
            return false;
        }

        if let Some(ref fcp) = fgetline.as_func() {
            if exc_state().ex_nesting_level.get() == func_level(fcp) {
                exc_state()
                    .ex_nesting_level
                    .set(exc_state().ex_nesting_level.get() + (1));
            }
            sname_owned = Some(func_name(fcp));
            fname_opt = sname_owned.as_deref();
        } else if fgetline.is_source() {
            sname_owned = sourcing_name();
            fname_opt = sname_owned.as_deref();
        }

        if RECURSIVE.load(std::sync::atomic::Ordering::Relaxed) == 0 {
            exc_state().force_abort.set(false);
            exc_state().suppress_errthrow.set(false);
        }

        if (flags & DOCMD_EXCRESET) != 0 {
            save_dbg_stuff(&mut debug_saved);
        }

        let initial_trylevel = exc_state().trylevel.get();

        exc_state().did_throw.set(false);
        msg_state().did_emsg.set(0);

        if (flags & DOCMD_KEYTYPED) == 0 && !fgetline.is_exline() {
            input_state().key_typed.set(false);
        }

        let mut next_cmdline: Option<&[u8]> = cmdline.map(crate::memory::bytes_until_nul);
        let mut has_cmdline_copy = false;
        loop {
            if next_cmdline.is_none()
                && !exc_state().force_abort.get()
                && cstack.cs_idx < 0
                && !fgetline
                    .as_func()
                    .is_some_and(|fcp| func_has_abort(&fcp) != 0)
            {
                msg_state().did_emsg.set(0);
            }

            let mut replaying = false;
            let mut fetched = false;
            if cstack.cs_looplevel > 0
                && (current_line as usize) < cmd_loop_cookie.borrow().lines.len()
            {
                replaying = true;
                cmdline_buf.clear();

                if let Some(ref fcp) = fgetline.as_func() {
                    if exc_state().do_profiling.get() == PROF_YES {
                        func_line_end(fcp);
                    }
                    if func_has_ended(fcp) != 0 {
                        retval = false;
                        break;
                    }
                } else if exc_state().do_profiling.get() == PROF_YES && fgetline.is_source() {
                    script_line_end();
                }

                if source_finished(&fgetline) {
                    retval = false;
                    break;
                }

                let fname_cstr = fname_opt.unwrap_or(c"");
                if fgetline
                    .dbg_tick_get()
                    .is_some_and(|dt| dt != exc_state().debug_tick.get())
                {
                    fgetline.breakpoint_set(dbg_find_breakpoint(
                        fgetline.is_source(),
                        fname_cstr,
                        sourcing_lnum(),
                    ));
                    fgetline.dbg_tick_set(exc_state().debug_tick.get());
                }

                {
                    let loop_cookie = cmd_loop_cookie.borrow();
                    let wp = &loop_cookie.lines[current_line as usize];
                    cmdline_buf.extend_from_slice(wp.line.to_bytes_with_nul());
                    has_cmdline_copy = true;
                    next_cmdline = Some(b"");
                    set_sourcing_lnum(wp.lnum);
                }

                if fgetline
                    .breakpoint_get()
                    .is_some_and(|bp| bp != 0 && bp <= sourcing_lnum())
                {
                    dbg_breakpoint(fname_opt, sourcing_lnum());
                    fgetline.breakpoint_set(dbg_find_breakpoint(
                        fgetline.is_source(),
                        fname_cstr,
                        sourcing_lnum(),
                    ));
                    fgetline.dbg_tick_set(exc_state().debug_tick.get());
                }
                if exc_state().do_profiling.get() == PROF_YES {
                    if let Some(ref fcp) = fgetline.as_func() {
                        func_line_start(fcp);
                    } else if fgetline.is_source() {
                        script_line_start();
                    }
                }
            }

            if next_cmdline.is_none() {
                let indent = if cstack.cs_idx < 0 {
                    0
                } else {
                    (cstack.cs_idx + 1) * 2
                };

                if count == 1 && fgetline.is_exline() {
                    if ui_has(K_UICMDLINE) {
                        ui_ext_cmdline_block_append(
                            0,
                            cmdline_state()
                                .last_cmdline
                                .get()
                                .as_ref()
                                .map_or(&[][..], |s| s.to_bytes()),
                        );
                        did_block = true;
                    }
                    msg_state().msg_didout.set(true);
                }

                if fgetline.is_none() {
                    if input_state().key_typed.get() && (flags & DOCMD_REPEAT) == 0 {
                        msg_state().need_wait_return.set(false);
                    }
                    retval = false;
                    break;
                }
                let Some(next_cstr) = fgetline.call(b':' as i32, indent, true) else {
                    if input_state().key_typed.get() && (flags & DOCMD_REPEAT) == 0 {
                        msg_state().need_wait_return.set(false);
                    }
                    retval = false;
                    break;
                };
                let bytes = next_cstr.as_bytes_with_nul();
                cmdline_buf.clear();
                cmdline_buf.extend_from_slice(bytes);
                used_getline = true;
                fetched = true;

                if ui_has(K_UICMDLINE) && count > 0 && fgetline.is_exline() {
                    ui_ext_cmdline_block_append(
                        indent as usize,
                        crate::memory::bytes_until_nul(&cmdline_buf),
                    );
                }

                if (flags & DOCMD_KEEPLINE) != 0 {
                    if count == 0 {
                        cmdline_state().repeat_cmdline.set(Some(next_cstr));
                    } else {
                        cmdline_state().repeat_cmdline.set(None);
                    }
                }
            } else if !has_cmdline_copy {
                let nc = next_cmdline.unwrap_or(b"");
                cmdline_buf = Vec::with_capacity(nc.len() + 1);
                cmdline_buf.extend_from_slice(nc);
                cmdline_buf.push(0);
            }

            let mut current_line_before: i32 = 0;
            // has_loop_cmd() stops at the NUL that ends the line.
            let using_loop_cookie = cstack.cs_looplevel > 0 || has_loop_cmd(&cmdline_buf);
            if using_loop_cookie {
                {
                    let mut loop_cookie = cmd_loop_cookie.borrow_mut();
                    loop_cookie.current_line = current_line;
                    loop_cookie.lc_getline = fgetline.clone();
                    loop_cookie.repeating =
                        i32::from((current_line as usize) < loop_cookie.lines.len());

                    if (current_line as usize) == loop_cookie.lines.len() {
                        store_loop_line(
                            &mut loop_cookie.lines,
                            crate::memory::bytes_as_cstr(&cmdline_buf),
                        );
                    }
                }
                cmd_getline = LineGetter::Loop(cmd_loop_cookie.clone());
                current_line_before = current_line;
            } else {
                cmd_getline = fgetline.clone();
            }

            exc_state().did_endif.set(false);

            let prev_count = count;
            count += 1;
            if prev_count == 0
                && (flags & DOCMD_NOWAIT) == 0
                && RECURSIVE.load(std::sync::atomic::Ordering::Relaxed) == 0
            {
                msg_didout_before_start = msg_state().msg_didout.get();
                msg_state().msg_didany.set(false);
                msg_start();
                msg_state().msg_scroll.set(i32::from(true));
                msg_state()
                    .no_wait_return
                    .set(msg_state().no_wait_return.get() + (1));
                screen_state()
                    .redrawing_disabled
                    .set(screen_state().redrawing_disabled.get() + (1));
                did_inc = true;
            }

            if (opt_vars().p_verbose.get() >= 15 && sourcing_name().is_some())
                || opt_vars().p_verbose.get() >= 16
            {
                msg_verbose_cmd(sourcing_lnum(), crate::memory::bytes_as_cstr(&cmdline_buf));
            }

            RECURSIVE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let ran = if replaying {
                parsed_lines::run(parsed_lines::Run {
                    cstack: &mut cstack,
                    cookie: &cmd_loop_cookie,
                    current_line: &mut current_line,
                    count: &mut count,
                    cmdline_buf: &mut cmdline_buf,
                    fgetline: &fgetline,
                })
            } else if fetched && !using_loop_cookie && fgetline.is_func() {
                parsed_lines::run_func(parsed_lines::FuncRun {
                    cstack: &mut cstack,
                    cookie: &cmd_loop_cookie,
                    count: &mut count,
                    cmdline_buf: &mut cmdline_buf,
                    fgetline: &fgetline,
                    flags,
                })
            } else {
                None
            };
            let has_next = match ran {
                Some(parsed_lines::Ran::After { has_next }) => has_next,
                Some(parsed_lines::Ran::Before { has_next }) => {
                    RECURSIVE.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
                    if has_next {
                        has_cmdline_copy = true;
                        next_cmdline = Some(b"");
                    } else {
                        next_cmdline = None;
                        has_cmdline_copy = false;
                    }
                    continue;
                }
                None => do_one_cmd(&mut cmdline_buf, flags, &mut cstack, cmd_getline),
            };
            RECURSIVE.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);

            if using_loop_cookie {
                current_line = cmd_loop_cookie.borrow().current_line;
            }

            if !has_next {
                next_cmdline = None;
                cmdline_buf.clear();
                has_cmdline_copy = false;

                if fgetline.is_exline()
                    && let Some(new_cmd) = cmdline_state().new_last_cmdline.take()
                {
                    cmdline_state().last_cmdline.set(Some(new_cmd));
                }
            } else {
                has_cmdline_copy = true;
                next_cmdline = Some(b"");
            }

            if msg_state().did_emsg.get() != 0
                && !exc_state().force_abort.get()
                && fgetline
                    .as_func()
                    .is_some_and(|fcp| func_has_abort(&fcp) == 0)
            {
                msg_state().did_emsg.set(0);
            }

            if cstack.cs_looplevel > 0 {
                current_line += 1;

                if (cstack.cs_lflags & (CSL_HAD_CONT | CSL_HAD_ENDLOOP)) != 0 {
                    cstack.cs_lflags &= !(CSL_HAD_CONT | CSL_HAD_ENDLOOP);

                    if msg_state().did_emsg.get() == 0
                        && !input_state().got_int.get()
                        && !exc_state().did_throw.get()
                        && cstack.cs_idx >= 0
                        && (cstack.cs_flags[cstack.cs_idx as usize] & (CSF_WHILE | CSF_FOR)) != 0
                        && cstack.cs_line[cstack.cs_idx as usize] >= 0
                        && (cstack.cs_flags[cstack.cs_idx as usize] & CSF_ACTIVE) != 0
                    {
                        current_line = cstack.cs_line[cstack.cs_idx as usize];
                        cstack.cs_lflags |= CSL_HAD_LOOP;
                        line_breakcheck();

                        if fgetline.breakpoint_get().is_some()
                            && cmd_loop_cookie.borrow().lines.len() > current_line as usize
                        {
                            let wp_lnum =
                                cmd_loop_cookie.borrow().lines[current_line as usize].lnum;
                            let fname_cstr = fname_opt.unwrap_or(c"");
                            fgetline.breakpoint_set(dbg_find_breakpoint(
                                fgetline.is_source(),
                                fname_cstr,
                                wp_lnum - 1,
                            ));
                            fgetline.dbg_tick_set(exc_state().debug_tick.get());
                        }
                    } else if cstack.cs_idx >= 0 {
                        let prev_idx = cstack.cs_idx - 1;
                        let mut looplevel = cstack.cs_looplevel;
                        rewind_conditionals(
                            &mut cstack,
                            prev_idx,
                            CSF_WHILE | CSF_FOR,
                            &mut looplevel,
                        );
                        cstack.cs_looplevel = looplevel;
                    }
                } else if (cstack.cs_lflags & CSL_HAD_LOOP) != 0 {
                    cstack.cs_lflags &= !CSL_HAD_LOOP;
                    cstack.cs_line[cstack.cs_idx as usize] = current_line_before;
                }
            }

            if cstack.cs_looplevel == 0 {
                let mut loop_cookie = cmd_loop_cookie.borrow_mut();
                if let Some(wp) = loop_cookie.lines.last() {
                    set_sourcing_lnum(wp.lnum);
                    loop_cookie.lines.clear();
                }
                current_line = 0;
            }

            if (cstack.cs_lflags & CSL_HAD_FINA) != 0 {
                cstack.cs_lflags &= !CSL_HAD_FINA;
                report_make_pending(
                    i32::from(cstack.cs_pending[cstack.cs_idx as usize])
                        & (CSTP_ERROR | CSTP_INTERRUPT | CSTP_THROW),
                    if exc_state().did_throw.get() {
                        PendingVal::Throw(exc_state().current_exception.get().clone())
                    } else {
                        PendingVal::None
                    },
                );
                msg_state().did_emsg.set(0);
                input_state().got_int.set(false);
                exc_state().did_throw.set(false);
                cstack.cs_flags[cstack.cs_idx as usize] |= CSF_ACTIVE | CSF_FINALLY;
            }

            exc_state()
                .trylevel
                .set(initial_trylevel + cstack.cs_trylevel);

            if exc_state().trylevel.get() == 0
                && msg_state().did_emsg.get() == 0
                && !input_state().got_int.get()
                && !exc_state().did_throw.get()
            {
                exc_state().force_abort.set(false);
            }

            do_intthrow(&mut cstack);

            let keep_going = !((input_state().got_int.get()
                || (msg_state().did_emsg.get() != 0 && exc_state().force_abort.get())
                || exc_state().did_throw.get())
                && cstack.cs_trylevel == 0)
                && !(msg_state().did_emsg.get() != 0
                    && (cstack.cs_trylevel == 0 || DOCMD_STATE.with(|s| s.did_emsg_syntax.get()))
                    && used_getline
                    && fgetline.is_exline())
                && (next_cmdline.is_some() || cstack.cs_idx >= 0 || (flags & DOCMD_REPEAT) != 0);
            if !keep_going {
                break;
            }
        }

        drop(cmdline_buf);
        DOCMD_STATE.with(|s| s.did_emsg_syntax.set(false));
        drop(cmd_loop_cookie);

        if cstack.cs_idx >= 0 {
            if !input_state().got_int.get()
                && !exc_state().did_throw.get()
                && !aborting()
                && ((fgetline.is_source() && !source_finished(&fgetline))
                    || fgetline
                        .as_func()
                        .is_some_and(|fcp| func_has_ended(&fcp) == 0))
            {
                let top_flags = cstack.cs_flags[cstack.cs_idx as usize];
                if (top_flags & CSF_TRY) != 0 {
                    let _ = emsg(gettext(E_ENDTRY));
                } else if (top_flags & CSF_WHILE) != 0 {
                    let _ = emsg(gettext(E_ENDWHILE));
                } else if (top_flags & CSF_FOR) != 0 {
                    let _ = emsg(gettext(E_ENDFOR));
                } else {
                    let _ = emsg(gettext(E_ENDIF));
                }
            }

            loop {
                let mut idx = cleanup_conditionals(&mut cstack, 0, true);
                if idx >= 0 {
                    idx -= 1;
                }
                let mut looplevel = cstack.cs_looplevel;
                rewind_conditionals(&mut cstack, idx, CSF_WHILE | CSF_FOR, &mut looplevel);
                cstack.cs_looplevel = looplevel;
                if cstack.cs_idx < 0 {
                    break;
                }
            }
            exc_state().trylevel.set(initial_trylevel);
        }

        do_errthrow(
            Some(&mut cstack),
            fgetline.is_func().then_some(c"endfunction"),
        );

        if exc_state().trylevel.get() == 0 {
            if exc_state().did_throw.get() {
                handle_did_throw();
            } else if input_state().got_int.get()
                || (msg_state().did_emsg.get() != 0 && exc_state().force_abort.get())
            {
                exc_state().suppress_errthrow.set(true);
            }
        }

        if exc_state().did_throw.get() {
            exc_state().need_rethrow.set(true);
        }
        if fgetline
            .as_source()
            .is_some_and(|sp| exc_state().ex_nesting_level.get() > source_level(&sp.borrow()))
            || fgetline
                .as_func()
                .is_some_and(|fcp| exc_state().ex_nesting_level.get() > func_level(&fcp) + 1)
        {
            if !exc_state().did_throw.get() {
                DOCMD_STATE.with(|s| s.check_cstack.set(true));
            }
        } else {
            if fgetline.is_func() {
                exc_state()
                    .ex_nesting_level
                    .set(exc_state().ex_nesting_level.get() - (1));
            }
            if (fgetline.is_source() || fgetline.is_func())
                && exc_state().ex_nesting_level.get() < exc_state().debug_break_level.get()
            {
                do_debug(if fgetline.is_source() {
                    gettext(c"End of sourced file")
                } else {
                    gettext(c"End of function")
                });
            }
        }

        if (flags & DOCMD_EXCRESET) != 0 {
            restore_dbg_stuff(&mut debug_saved);
        }

        exc_state().set_msg_list(saved_msg_list);

        cstack.cs_emsg_silent_list.clear();

        if did_inc {
            screen_state()
                .redrawing_disabled
                .set(screen_state().redrawing_disabled.get() - (1));
            msg_state()
                .no_wait_return
                .set(msg_state().no_wait_return.get() - (1));
            msg_state().msg_scroll.set(0);

            if !retval
                || (exc_state().did_endif.get()
                    && input_state().key_typed.get()
                    && msg_state().did_emsg.get() == 0)
            {
                msg_state().need_wait_return.set(false);
                msg_state().msg_didany.set(false);
            } else if msg_state().need_wait_return.get() {
                msg_state()
                    .msg_didout
                    .set(msg_state().msg_didout.get() | (msg_didout_before_start));
                wait_return(0);
            }
        }

        if did_block {
            ui_ext_cmdline_block_leave();
        }

        exc_state().did_endif.set(false);

        do_cmdline_end();
        retval
    }
}

/// Handle when "did_throw" is set after executing commands.
pub fn handle_did_throw() {
    let cur_excp = exc_state().current_exception.get().clone();
    debug_assert!(cur_excp.is_some());
    let excp = cur_excp.as_ref().unwrap();
    let mut p: Option<std::ffi::CString> = None;
    let mut messages: Vec<Msglist> = Vec::new();

    match excp.r#type {
        ET_USER => {
            let mut iobuff = [0u8; IOSIZE];
            let _ = format_to_buf!(
                &mut iobuff,
                gettext(c"E605: Exception not caught: %s"),
                &excp.value,
            );
            p = Some(crate::memory::cstring_until_nul(&iobuff));
        }
        ET_ERROR => {
            messages = excp.messages.clone();
        }
        ET_INTERRUPT => {}
        _ => {}
    }

    estack_push(
        ETYPE_EXCEPT,
        Some(excp.throw_name.as_c_str()),
        excp.throw_lnum,
    );
    drop(cur_excp);

    discard_current_exception();

    if msg_state().emsg_silent.get() == 0 {
        exc_state().suppress_errthrow.set(true);
        exc_state().force_abort.set(true);
    }

    if !messages.is_empty() {
        for msg in messages {
            let _ = emsg_multiline(msg.msg.as_c_str(), c"emsg", HLF_E, msg.multiline);
        }
    } else if let Some(ref p) = p {
        let _ = emsg(p);
    }
    estack_pop();
}

/// Obtain a line when inside a ":while" or ":for" loop.
pub fn get_loop_line(
    c: i32,
    cookie: &std::cell::RefCell<LoopCookie>,
    indent: i32,
    do_concat: bool,
) -> Option<std::ffi::CString> {
    let (at_end, repeating, lc_getline) = {
        let cp = cookie.borrow();
        (
            (cp.current_line + 1) as usize >= cp.lines.len(),
            cp.repeating != 0,
            cp.lc_getline.clone(),
        )
    };

    if at_end {
        if repeating {
            return None;
        }
        let line = if !lc_getline.is_none() {
            lc_getline.call(c, indent, do_concat)
        } else {
            getcmdline(c, 0, indent, do_concat)
        };
        if let Some(ref l) = line {
            let mut cp = cookie.borrow_mut();
            store_loop_line(&mut cp.lines, l);
            cp.current_line += 1;
        }
        return line;
    }

    input_state().key_typed.set(false);
    let mut cp = cookie.borrow_mut();
    cp.current_line += 1;
    let wp = &cp.lines[cp.current_line as usize];
    set_sourcing_lnum(wp.lnum);
    Some(wp.line.clone())
}

/// Store a line in "gap" so that a ":while" loop can execute it again.
fn store_loop_line(lines: &mut Vec<Wcmd>, line: &CStr) {
    lines.push(Wcmd {
        line: line.to_owned(),
        lnum: sourcing_lnum(),
        parsed: std::cell::OnceCell::new(),
    });
}

fn compute_buffer_local_count(addr_type: CmdAddr, lnum: Linenr, offset: i32) -> i32 {
    let mut count = offset;
    let mut buf = workspace_state().firstbuf.get();
    while !buf.b_next.get().is_null() && buf.b_fnum.get() < lnum {
        buf = buf.b_next.get();
    }
    while count != 0 {
        count += if count < 0 { 1 } else { -1 };
        let mut nextbuf = if offset < 0 {
            buf.b_prev.get()
        } else {
            buf.b_next.get()
        };
        if nextbuf.is_null() {
            break;
        }
        buf = nextbuf;
        if addr_type == ADDR_LOADED_BUFFERS {
            while buf.b_ml.ml_mfp.borrow().is_none() {
                nextbuf = if offset < 0 {
                    buf.b_prev.get()
                } else {
                    buf.b_next.get()
                };
                if nextbuf.is_null() {
                    break;
                }
                buf = nextbuf;
            }
        }
    }
    if addr_type == ADDR_LOADED_BUFFERS {
        while buf.b_ml.ml_mfp.borrow().is_none() {
            let nextbuf = if offset >= 0 {
                buf.b_prev.get()
            } else {
                buf.b_next.get()
            };
            if nextbuf.is_null() {
                break;
            }
            buf = nextbuf;
        }
    }
    buf.b_fnum.get()
}

fn current_win_nr(win: Option<&WinInfoInfo>, cmdarg: Option<&Exarg>) -> i32 {
    let nonnr = cmdarg.is_some() && cmdarg.unwrap().cmdidx != Cmdidx::CmdQuit;
    let mut nr = 0;

    for wp in for_all_windows_ptr() {
        let include_this = nonnr || win_has_winnr(&wp, &curtab());
        nr += i32::from(include_this);
        if win.is_some_and(|w| wp == w) {
            if !include_this {
                return 0;
            }
            break;
        }
    }
    nr
}

fn current_tab_nr(tab: Option<&TabPageInfo>) -> i32 {
    let mut nr = 0;
    for tp in for_all_tabpages_ptr() {
        nr += 1;
        if tab.is_some_and(|t| tp == t) {
            break;
        }
    }
    nr
}

fn get_wincmd_addr_type(arg: &[u8], eap: &mut Exarg) {
    let ch = arg.first().copied().unwrap_or(0);
    match ch {
        b'S' | CTRL_S | b's' | CTRL_N_CONST | b'n' | b'j' | CTRL_J | b'k' | CTRL_K | b'T'
        | CTRL_R | b'r' | b'R' | b'K' | b'J' | b'+' | b'-' | CTRL_CONST | b'_' | b'|' | b']'
        | CTRL_RSB | b'g' | CTRL_G | b'v' | b'h' | CTRL_H | b'l' | CTRL_L | b'H' | b'L' | b'>'
        | b'<' | b'}' | b'f' | b'F' | CTRL_F | b'i' | CTRL_I | b'd' | CTRL_D => {
            eap.addr_type = ADDR_OTHER;
        }
        c if c == CTRL_V_CONST as u8 => {
            eap.addr_type = ADDR_OTHER;
        }
        CTRL_HAT | b'^' => {
            eap.addr_type = ADDR_BUFFERS;
        }
        CTRL_Q | b'q' | CTRL_C_CONST | b'c' | CTRL_O | b'o' | CTRL_W | b'w' | b'W' | b'x'
        | CTRL_X => {
            eap.addr_type = ADDR_WINDOWS;
        }
        CTRL_Z_CONST | b'z' | b'P' | b't' | CTRL_T | b'b' | CTRL_B | b'p' | CTRL_P_CONST | b'='
        | CAR => {
            eap.addr_type = ADDR_NONE;
        }
        _ => {}
    }
}

fn skip_colon_white(mut p: &[u8], skipleadingwhite: bool) -> &[u8] {
    if skipleadingwhite {
        p = crate::charset::skipwhite_slice(p);
    }
    while p.first() == Some(&b':') {
        p = crate::charset::skipwhite_slice(&p[1..]);
    }
    p
}

pub fn set_cmd_addr_type(eap: &mut Exarg, p: Option<&[u8]>) {
    if is_user_cmdidx(eap.cmdidx) {
        return;
    }
    if eap.cmdidx != Cmdidx::CmdSize {
        eap.addr_type = CMDNAMES[eap.cmdidx as usize].cmd_addr_type;
    } else {
        eap.addr_type = ADDR_LINES;
    }
    if eap.cmdidx == Cmdidx::CmdWincmd
        && let Some(p) = p
    {
        get_wincmd_addr_type(
            crate::charset::skipwhite_slice(crate::memory::bytes_until_nul(p)),
            eap,
        );
    }
    if (eap.cmdidx == Cmdidx::CmdCc || eap.cmdidx == Cmdidx::CmdLl)
        && bt_quickfix(Some(&crate::globals::curbuf()))
    {
        eap.addr_type = ADDR_OTHER;
    }
}

pub fn get_cmd_default_range(eap: &mut Exarg) -> Linenr {
    match eap.addr_type {
        ADDR_LINES | ADDR_OTHER => curwin()
            .w_cursor
            .get()
            .lnum
            .min(curbuf().b_ml.ml_line_count.get()),
        ADDR_WINDOWS => current_win_nr(Some(&curwin()), None),
        ADDR_ARGUMENTS => (curwin().w_arg_idx.get() + 1).min(argcount()),
        ADDR_LOADED_BUFFERS | ADDR_BUFFERS => curbuf().b_fnum.get(),
        ADDR_TABS => current_tab_nr(Some(&curtab())),
        ADDR_TABS_RELATIVE | ADDR_UNSIGNED => 1,
        ADDR_QUICKFIX => qf_get_cur_idx(eap) as Linenr,
        ADDR_QUICKFIX_VALID => qf_get_cur_valid_idx(eap),
        _ => 0,
    }
}

pub fn set_cmd_dflall_range(eap: &mut Exarg) {
    eap.line1 = 1;
    match eap.addr_type {
        ADDR_LINES | ADDR_OTHER => {
            eap.line2 = curbuf().b_ml.ml_line_count.get();
        }
        ADDR_LOADED_BUFFERS => {
            let mut buf = workspace_state().firstbuf.get();
            while !buf.b_next.get().is_null() && buf.b_ml.ml_mfp.borrow().is_none() {
                buf = buf.b_next.get();
            }

            eap.line1 = buf.b_fnum.get();

            buf = workspace_state().lastbuf.get();
            while !buf.b_prev.get().is_null() && buf.b_ml.ml_mfp.borrow().is_none() {
                buf = buf.b_prev.get();
            }

            eap.line2 = buf.b_fnum.get();
        }
        ADDR_BUFFERS => {
            eap.line1 = workspace_state().firstbuf.get().b_fnum.get();
            eap.line2 = workspace_state().lastbuf.get().b_fnum.get();
        }
        ADDR_WINDOWS => {
            eap.line2 = current_win_nr(None, Some(&*eap));
        }
        ADDR_TABS => {
            eap.line2 = current_tab_nr(None);
        }
        ADDR_TABS_RELATIVE => {
            eap.line2 = 1;
        }
        ADDR_ARGUMENTS => {
            let ac = argcount();
            if ac == 0 {
                eap.line1 = 0;
                eap.line2 = 0;
            } else {
                eap.line2 = ac;
            }
        }
        ADDR_QUICKFIX_VALID => {
            eap.line2 = qf_get_valid_size(eap) as Linenr;
            if eap.line2 == 0 {
                eap.line2 = 1;
            }
        }
        _ => {
            iemsg(gettext(
                c"INTERNAL: Cannot use EX_DFLALL with ADDR_NONE, ADDR_UNSIGNED or ADDR_QUICKFIX",
            ));
        }
    }
}

fn parse_register(eap: &mut Exarg) {
    let is_user = eap.cmdidx.is_user();
    let arg_len = eap.arg.len();
    let Some(&b0) = eap.arg.as_bytes().first() else {
        return;
    };
    if (eap.argt & EX_REGSTR) != 0
        && (!is_user || b0 != b'=')
        && !((eap.argt & EX_COUNT) != 0 && b0.is_ascii_digit())
        && valid_yank_reg(
            i32::from(b0),
            !is_user && eap.cmdidx != Cmdidx::CmdPut && eap.cmdidx != Cmdidx::CmdIput,
        )
    {
        eap.regname = i32::from(b0);
        eap.arg = eap.arg.wrapping_add(1);
        if b0 == b'=' && arg_len > 1 {
            if !eap.skip {
                set_expr_line(Some(eap.arg.to_cstring()));
            }
            eap.arg = eap.arg.wrapping_add(arg_len - 1);
        }
        let ws_len = crate::charset::skipwhite_len(eap.arg.as_bytes());
        eap.arg = eap.arg.wrapping_add(ws_len);
    }
}

pub fn set_cmd_count(eap: &mut Exarg, count: Linenr, validate: bool) {
    if eap.addr_type != ADDR_LINES {
        eap.line2 = count;
        if eap.addr_count == 0 {
            eap.addr_count = 1;
        }
    } else {
        eap.line1 = eap.line2;
        if eap.line2 >= i32::MAX - (count - 1) {
            eap.line2 = i32::MAX;
        } else {
            eap.line2 += count - 1;
        }
        eap.addr_count += 1;
        if validate && eap.line2 > curbuf().b_ml.ml_line_count.get() {
            eap.line2 = curbuf().b_ml.ml_line_count.get();
        }
    }
}

fn parse_count(
    eap: &mut Exarg,
    errormsg: &mut Option<std::borrow::Cow<'static, std::ffi::CStr>>,
    validate: bool,
) -> bool {
    if (eap.argt & EX_COUNT) != 0 && ascii_isdigit(eap.arg.first_byte()) {
        let p = eap
            .arg
            .wrapping_add(1 + skipdigits_len(eap.arg.wrapping_add(1).as_bytes()));
        if (eap.argt & EX_BUFNAME) == 0 || (p).is_empty() || ascii_iswhite((p).first_byte()) {
            let arg_bytes = eap.arg.as_bytes();
            let mut rem = arg_bytes;
            let n = getdigits_int32(&mut rem, false, i32::MAX);
            let rem = skipwhite_slice(rem);
            let step = arg_bytes.len() - rem.len();
            eap.arg = eap.arg.wrapping_add(step);

            if !eap.args.is_empty() {
                let arg0_off = eap.args[0].offset();
                let arglen0 = eap.arglens[0];
                debug_assert!(eap.arg.offset() >= arg0_off);
                if eap.arg.offset() < arg0_off + arglen0 {
                    eap.arglens[0] -= eap.arg.offset() - arg0_off;
                    eap.args[0] = eap.arg.clone();
                } else {
                    shift_cmd_args(eap);
                }
            }

            if n <= 0 && (eap.argt & EX_ZEROR) == 0 {
                *errormsg = Some(std::borrow::Cow::Borrowed(gettext(E_ZEROCOUNT)));
                return false;
            }
            set_cmd_count(eap, n, validate);
        }
    }
    true
}

pub fn is_cmd_ni(cmdidx: Cmdidx) -> bool {
    if is_user_cmdidx(cmdidx) {
        return false;
    }
    let func = CMDNAMES[cmdidx as usize].cmd_func;
    ptr::fn_addr_eq(func, ex_ni as ExFunc) || ptr::fn_addr_eq(func, ex_script_ni as ExFunc)
}

fn find_excmd_after_range(eap: &mut Exarg) -> crate::option_vars::RcSlice {
    let cmd = eap.cmd.clone();
    eap.cmd = cmd.advance_to_slice(skip_range(cmd.as_bytes(), None));
    let p = find_ex_command(eap, None);
    eap.cmd = cmd;
    p
}

fn parse_bang(eap: &Exarg, p: &mut crate::option_vars::RcSlice) -> bool {
    if p.first_byte() == b'!'
        && eap.cmdidx != Cmdidx::CmdSubstitute
        && eap.cmdidx != Cmdidx::CmdSmagic
        && eap.cmdidx != Cmdidx::CmdSnomagic
    {
        *p = p.wrapping_add(1);
        return true;
    }
    false
}

pub fn cmd_has_expr_args(cmdidx: Cmdidx) -> bool {
    matches!(
        cmdidx,
        Cmdidx::CmdExecute
            | Cmdidx::CmdEcho
            | Cmdidx::CmdEchon
            | Cmdidx::CmdEchomsg
            | Cmdidx::CmdEchoerr
    )
}

pub fn parse_cmdline(
    eap: &mut Exarg,
    cmod: &mut Cmdmod,
    errormsg: &mut Option<std::borrow::Cow<'static, std::ffi::CStr>>,
    skipmods: bool,
) -> bool {
    let mut retval = false;
    let save_cursor = curwin().w_cursor.get();
    save_last_search_pattern();

    let cmdline_buf = std::mem::take(&mut eap.cmdline_buf);
    *cmod = Cmdmod::new();
    *eap = Exarg::new();
    eap.line1 = 1;
    eap.line2 = 1;
    eap.cmdline_buf = cmdline_buf;
    eap.cmd = eap.cmdline_ptr();

    let orig_cmd = eap.cmd.clone();
    let result = if skipmods {
        true
    } else {
        parse_command_modifiers(eap, errormsg, cmod, false)
    };
    let after_modifier = eap.cmd.clone();

    'end: {
        if !result && (errormsg.is_some() || after_modifier == orig_cmd) {
            break 'end;
        }

        let mut p = find_excmd_after_range(eap);
        if p.is_null() {
            *errormsg = Some(std::borrow::Cow::Borrowed(gettext(
                E_AMBIGUOUS_USE_OF_USER_DEFINED_COMMAND,
            )));
            break 'end;
        }

        set_cmd_addr_type(eap, (!p.is_null()).then(|| p.as_bytes()));
        if !parse_cmd_address(eap, errormsg, true) {
            break 'end;
        }

        eap.cmd = eap
            .cmd
            .advance_to_slice(skip_colon_white(eap.cmd.as_bytes(), true));
        if eap.cmd.first_byte() == b'"' {
            break 'end;
        }
        if eap.cmd.is_empty() && eap.addr_count == 0 && after_modifier == orig_cmd {
            break 'end;
        }

        if eap.cmd.is_empty() && eap.cmdidx == Cmdidx::CmdSize {
            eap.arg = eap.cmd.clone();
            if eap.addr_count > 0 {
                eap.argt = EX_RANGE;
            } else {
                eap.argt = 0;
                eap.addr_type = ADDR_NONE;
            }
            retval = true;
            break 'end;
        }

        if eap.cmdidx == Cmdidx::CmdSize {
            let mut iobuff = [0u8; IOSIZE];
            crate::memory::copy_bytes_to_c_buf(
                &mut iobuff,
                gettext(E_NOT_AN_EDITOR_COMMAND).to_bytes(),
            );
            let cmdname = if !after_modifier.is_null() {
                after_modifier
            } else {
                orig_cmd
            };
            append_command(&mut iobuff, (cmdname).as_bytes());
            *errormsg = Some(std::borrow::Cow::Owned(crate::memory::cstring_until_nul(
                &iobuff,
            )));
            break 'end;
        }

        eap.forceit = parse_bang(eap, &mut p);

        if !eap.cmdidx.is_user() {
            eap.argt = CMDNAMES[eap.cmdidx as usize].cmd_argt;
        }
        if skipmods {
            let skip_sp = usize::from(p.first_byte() == b' ');
            eap.arg = p.wrapping_add(skip_sp);
        } else {
            eap.arg = if eap.cmdidx == Cmdidx::CmdBang {
                p
            } else {
                p.skipwhite()
            };
        }

        if eap.cmdidx == Cmdidx::CmdRead && eap.forceit {
            eap.forceit = false;
        }

        if !skipmods && (eap.argt & EX_TRLBAR) != 0 {
            separate_nextcmd(&mut *eap);
        } else if !skipmods && !eap.cmdidx.is_user() && cmd_has_expr_args(eap.cmdidx) {
            let mut arg = eap.arg.clone();
            while !arg.is_empty() && arg.first_byte() != b'|' && arg.first_byte() != b'\n' {
                let start_off = arg.offset();
                {
                    let _skip_emsg = msg_state().skip_emsg();
                    let mut arg_bytes = arg.as_bytes();
                    skip_expr(&mut arg_bytes, None);
                    arg = arg.advance_to_slice(arg_bytes);
                }
                if arg.offset() == start_off {
                    arg = arg.wrapping_add(1);
                }
            }
            if arg.first_byte() == b'|' || arg.first_byte() == b'\n' {
                let split_off = arg.offset_from(&eap.arg);
                eap.nextcmd = arg.advance_to_opt_slice(check_nextcmd(arg.as_bytes()));
                drop(arg);
                eap.set_arg_byte(split_off, NUL as u8);
            }
        }

        if (eap.argt & EX_BANG) == 0 && eap.forceit {
            *errormsg = Some(std::borrow::Cow::Borrowed(gettext(E_NOBANG)));
            break 'end;
        }
        if (eap.argt & EX_RANGE) == 0 && eap.addr_count > 0 {
            *errormsg = Some(std::borrow::Cow::Borrowed(gettext(E_NORANGE)));
            break 'end;
        }
        if (eap.argt & EX_DFLALL) != 0 && eap.addr_count == 0 {
            set_cmd_dflall_range(eap);
        }

        if !skipmods {
            parse_register(eap);
            if !parse_count(eap, errormsg, false) {
                break 'end;
            }
        }

        if !eap.nextcmd.is_null() {
            eap.nextcmd = eap
                .nextcmd
                .advance_to_slice(skip_colon_white(eap.nextcmd.as_bytes(), true));
        }

        eap.magic.file = (eap.argt & EX_XFILE) != 0;
        eap.magic.bar = (eap.argt & EX_TRLBAR) != 0;

        retval = true;
    }

    if !retval {
        undo_cmdmod(cmod);
    }
    curwin().w_cursor.set(save_cursor);
    restore_last_search_pattern();
    retval
}

fn shift_cmd_args(eap: &mut Exarg) {
    debug_assert!(!eap.args.is_empty());

    let oldarg0 = eap.args.remove(0);
    let oldarglen0 = eap.arglens.remove(0);

    eap.arg = if let Some(first_arg) = eap.args.first() {
        first_arg.clone()
    } else {
        oldarg0.wrapping_add(oldarglen0)
    };
}

fn execute_cmd0(
    retv: &mut i32,
    eap: &mut Exarg,
    errormsg: &mut Option<std::borrow::Cow<'static, std::ffi::CStr>>,
    preview: bool,
) -> bool {
    if (eap.argt & EX_XFILE) != 0 && !expand_filename(eap, errormsg) {
        return false;
    }

    if (eap.argt & EX_BUFNAME) != 0
        && !eap.arg.is_empty()
        && eap.addr_count == 0
        && !eap.cmdidx.is_user()
    {
        if eap.args.is_empty() {
            let arg_bytes = eap.arg.as_bytes();
            let p_off = if eap.cmdidx == Cmdidx::CmdBdelete
                || eap.cmdidx == Cmdidx::CmdBwipeout
                || eap.cmdidx == Cmdidx::CmdBunload
            {
                skiptowhite_esc_len(arg_bytes)
            } else {
                let mut len = arg_bytes.len();
                while len > 0 && ascii_iswhite(arg_bytes[len - 1]) {
                    len -= 1;
                }
                len
            };
            eap.line2 = buflist_findpat(
                &arg_bytes[..p_off],
                (eap.argt & EX_BUFUNL) != 0,
                false,
                false,
            );
            eap.addr_count = 1;
            eap.arg = eap.arg.wrapping_add(p_off).skipwhite();
        } else {
            let arglen0 = eap.arglens.as_slice()[0];
            eap.line2 = buflist_findpat(
                eap.args[0].slice(arglen0),
                (eap.argt & EX_BUFUNL) != 0,
                false,
                false,
            );
            eap.addr_count = 1;
            shift_cmd_args(&mut *eap);
        }
        if eap.line2 < 0 {
            return false;
        }
    }

    if eap.cmdidx == Cmdidx::CmdTry && cmdline_state().cmod_did_esilent() > 0 {
        msg_state()
            .emsg_silent
            .set(msg_state().emsg_silent.get() - (cmdline_state().cmod_did_esilent()));
        if msg_state().emsg_silent.get() < 0 {
            msg_state().emsg_silent.set(0);
        }
        cmdline_state().set_cmod_did_esilent(0);
    }

    if eap.cmdidx.is_user() {
        *retv = do_ucmd(eap, preview);
    } else {
        eap.errmsg = None;
        if preview {
            if let Some(preview_fn) = CMDNAMES[eap.cmdidx as usize].cmd_preview_func {
                *retv = preview_fn(&mut *eap, cmdpreview_get_ns(), cmdpreview_get_bufnr());
            }
        } else {
            (CMDNAMES[eap.cmdidx as usize].cmd_func)(&mut *eap);
        }
        if eap.errmsg.is_some() {
            *errormsg = eap.errmsg.clone();
        }
    }

    true
}

pub fn execute_cmd(eap: &mut Exarg, cmod: &mut Cmdmod, preview: bool) -> i32 {
    let mut retv: i32 = 0;
    if !do_cmdline_start() {
        let _ = emsg(gettext(E_COMMAND_TOO_RECURSIVE));
        return retv;
    }

    let mut errormsg: Option<std::borrow::Cow<'static, std::ffi::CStr>> = None;
    let save_cmdmod = cmdline_state().replace_cmdmod(std::mem::take(cmod));

    let mut cur_cmod = cmdline_state().take_cmdmod();
    apply_cmdmod(&mut cur_cmod);
    cmdline_state().set_cmdmod(cur_cmod);

    'end: {
        if !curbuf().b_p_ma.get()
            && (eap.argt & EX_MODIFY) != 0
            && !(!curbuf().terminal.get().is_null()
                && (eap.cmdidx == Cmdidx::CmdPut || eap.cmdidx == Cmdidx::CmdIput))
        {
            errormsg = Some(std::borrow::Cow::Borrowed(gettext(E_MODIFIABLE)));
            break 'end;
        }
        if !eap.cmdidx.is_user() && text_locked() && (eap.argt & EX_LOCK_OK) == 0 {
            errormsg = Some(std::borrow::Cow::Borrowed(gettext(get_text_locked_msg())));
            break 'end;
        }
        if (eap.argt & EX_BUFLOCK_OK) == 0
            && eap.cmdidx != Cmdidx::CmdChecktime
            && eap.cmdidx != Cmdidx::CmdEdit
            && !(eap.cmdidx == Cmdidx::CmdFile && eap.arg.is_empty())
            && !eap.cmdidx.is_user()
            && curbuf_locked()
        {
            break 'end;
        }

        correct_range(eap);
        if eap.cmdidx == Cmdidx::CmdSize && eap.addr_count > 0 {
            errormsg = ex_range_without_command(eap);
            break 'end;
        }

        if ((eap.argt & EX_WHOLEFOLD) != 0 || eap.addr_count >= 2)
            && cmdline_state().global_busy.get() == 0
            && eap.addr_type == ADDR_LINES
        {
            has_folding(&curwin(), eap.line1, Some(&mut eap.line1), None);
            has_folding(&curwin(), eap.line2, None, Some(&mut eap.line2));
        }

        if !parse_count(&mut *eap, &mut errormsg, true) {
            break 'end;
        }

        eap.cstack = CstackSlot::Own(Box::default());

        let _ = execute_cmd0(&mut retv, eap, &mut errormsg, preview);
    }

    if let Some(msg) = errormsg
        && !msg.to_bytes().is_empty()
    {
        let _ = emsg(&msg);
    }

    let mut cur_cmod = cmdline_state().take_cmdmod();
    undo_cmdmod(&mut cur_cmod);
    cmdline_state().set_cmdmod(save_cmdmod);

    do_cmdline_end();
    retv
}

fn profile_cmd(eap: &Exarg, fgetline: &LineGetter) {
    let cstack = eap.cstack();
    if exc_state().do_profiling.get() == PROF_YES
        && (!eap.skip
            || cstack.cs_idx == 0
            || (cstack.cs_idx > 0
                && (cstack.cs_flags[(cstack.cs_idx - 1) as usize] & CSF_ACTIVE) != 0))
    {
        let mut skip = msg_state().did_emsg.get() != 0
            || input_state().got_int.get()
            || exc_state().did_throw.get();

        if eap.cmdidx == Cmdidx::CmdCatch {
            skip = !skip
                && !(cstack.cs_idx >= 0
                    && (cstack.cs_flags[cstack.cs_idx as usize] & CSF_THROWN) != 0
                    && (cstack.cs_flags[cstack.cs_idx as usize] & CSF_CAUGHT) == 0);
        } else if eap.cmdidx == Cmdidx::CmdElse || eap.cmdidx == Cmdidx::CmdElseif {
            skip = skip
                || !(cstack.cs_idx >= 0
                    && (cstack.cs_flags[cstack.cs_idx as usize] & (CSF_ACTIVE | CSF_TRUE)) == 0);
        } else if eap.cmdidx == Cmdidx::CmdFinally {
            skip = false;
        } else if eap.cmdidx != Cmdidx::CmdEndif
            && eap.cmdidx != Cmdidx::CmdEndfor
            && eap.cmdidx != Cmdidx::CmdEndtry
            && eap.cmdidx != Cmdidx::CmdEndwhile
        {
            skip = eap.skip;
        }

        if !skip {
            if let Some(ref fcp) = fgetline.as_func() {
                func_line_exec(fcp);
            } else if fgetline.is_source() {
                script_line_exec();
            }
        }
    }
}

fn skip_cmd(eap: &Exarg) -> bool {
    if eap.skip {
        if !eap.cmdidx.is_builtin() {
            return true;
        }
        let cmdidx = eap.cmdidx;
        match cmdidx {
            Cmdidx::CmdWhile
            | Cmdidx::CmdEndwhile
            | Cmdidx::CmdFor
            | Cmdidx::CmdEndfor
            | Cmdidx::CmdIf
            | Cmdidx::CmdElseif
            | Cmdidx::CmdElse
            | Cmdidx::CmdEndif
            | Cmdidx::CmdTry
            | Cmdidx::CmdCatch
            | Cmdidx::CmdFinally
            | Cmdidx::CmdEndtry
            | Cmdidx::CmdFunction
            | Cmdidx::CmdAppend
            | Cmdidx::CmdChange
            | Cmdidx::CmdInsert
            | Cmdidx::CmdLoadkeymap
            | Cmdidx::CmdAboveleft
            | Cmdidx::CmdAnd
            | Cmdidx::CmdBelowright
            | Cmdidx::CmdBotright
            | Cmdidx::CmdBrowse
            | Cmdidx::CmdCall
            | Cmdidx::CmdConfirm
            | Cmdidx::CmdConst
            | Cmdidx::CmdDelfunction
            | Cmdidx::CmdDjump
            | Cmdidx::CmdDlist
            | Cmdidx::CmdDsearch
            | Cmdidx::CmdDsplit
            | Cmdidx::CmdEcho
            | Cmdidx::CmdEchoerr
            | Cmdidx::CmdEchomsg
            | Cmdidx::CmdEchon
            | Cmdidx::CmdEval
            | Cmdidx::CmdExecute
            | Cmdidx::CmdFilter
            | Cmdidx::CmdHelp
            | Cmdidx::CmdHide
            | Cmdidx::CmdHorizontal
            | Cmdidx::CmdIjump
            | Cmdidx::CmdIlist
            | Cmdidx::CmdIsearch
            | Cmdidx::CmdIsplit
            | Cmdidx::CmdKeepalt
            | Cmdidx::CmdKeepjumps
            | Cmdidx::CmdKeepmarks
            | Cmdidx::CmdKeeppatterns
            | Cmdidx::CmdLeftabove
            | Cmdidx::CmdLet
            | Cmdidx::CmdLockmarks
            | Cmdidx::CmdLockvar
            | Cmdidx::CmdLua
            | Cmdidx::CmdMatch
            | Cmdidx::CmdMzscheme
            | Cmdidx::CmdNoautocmd
            | Cmdidx::CmdNoswapfile
            | Cmdidx::CmdPerl
            | Cmdidx::CmdPsearch
            | Cmdidx::CmdPython
            | Cmdidx::CmdPy3
            | Cmdidx::CmdPython3
            | Cmdidx::CmdPythonx
            | Cmdidx::CmdPyx
            | Cmdidx::CmdReturn
            | Cmdidx::CmdRightbelow
            | Cmdidx::CmdRuby
            | Cmdidx::CmdSilent
            | Cmdidx::CmdSmagic
            | Cmdidx::CmdSnomagic
            | Cmdidx::CmdSubstitute
            | Cmdidx::CmdSyntax
            | Cmdidx::CmdTab
            | Cmdidx::CmdTcl
            | Cmdidx::CmdThrow
            | Cmdidx::CmdTilde
            | Cmdidx::CmdTopleft
            | Cmdidx::CmdUnlet
            | Cmdidx::CmdUnlockvar
            | Cmdidx::CmdVerbose
            | Cmdidx::CmdVertical
            | Cmdidx::CmdWincmd => {}
            _ => return true,
        }
    }
    false
}

fn do_one_cmd(
    cmdline_buf: &mut Vec<u8>,
    flags: i32,
    cstack: &mut Cstack,
    fgetline: LineGetter,
) -> bool {
    let mut errormsg: Option<std::borrow::Cow<'static, std::ffi::CStr>> = None;
    let save_reg_executing = input_state().reg_executing.get();
    let save_pending_end_reg_executing = input_state().pending_end_reg_executing.get();

    let mut ea = Exarg::with_cstack(cstack);
    ea.line1 = 1;
    ea.line2 = 1;
    exc_state()
        .ex_nesting_level
        .set(exc_state().ex_nesting_level.get() + (1));

    if DOCMD_STATE.with(|s| s.quitmore.get()) != 0 && !fgetline.is_func() && !fgetline.is_autocmd()
    {
        DOCMD_STATE.with(|s| s.quitmore.set(s.quitmore.get() - (1)));
    }

    let save_cmdmod = cmdline_state().take_cmdmod();

    'doend: {
        if cmdline_buf.starts_with(b"#!") {
            break 'doend;
        }

        ea.cmdline_buf = std::mem::take(cmdline_buf);
        ea.cmd = ea.cmdline_ptr();
        ea.ea_getline = fgetline.clone();

        let mut cur_cmod = Cmdmod::new();
        let parsed_ok = parse_command_modifiers(&mut ea, &mut errormsg, &mut cur_cmod, false);
        cmdline_state().set_cmdmod(cur_cmod);
        if !parsed_ok {
            break 'doend;
        }
        let mut cur_cmod = cmdline_state().take_cmdmod();
        apply_cmdmod(&mut cur_cmod);
        cmdline_state().set_cmdmod(cur_cmod);

        let after_modifier = ea.cmd.clone();

        ea.skip = msg_state().did_emsg.get() != 0
            || input_state().got_int.get()
            || exc_state().did_throw.get()
            || (ea.cstack().cs_idx >= 0
                && (ea.cstack().cs_flags[ea.cstack().cs_idx as usize] & CSF_ACTIVE) == 0);

        let mut p_opt = find_excmd_after_range(&mut ea);
        profile_cmd(&ea, &fgetline);

        if !exc_state().exiting.get() {
            dbg_check_breakpoint(&mut ea);
        }
        if !ea.skip && input_state().got_int.get() {
            ea.skip = true;
            do_intthrow(ea.cstack_mut());
        }

        set_cmd_addr_type(&mut ea, (!p_opt.is_null()).then(|| p_opt.as_bytes()));

        if !parse_cmd_address(&mut ea, &mut errormsg, false) {
            break 'doend;
        }

        ea.cmd = ea
            .cmd
            .advance_to_slice(skip_colon_white(ea.cmd.as_bytes(), true));

        if ea.cmd.is_empty() || ea.cmd.first_byte() == b'"' || {
            ea.nextcmd = ea
                .cmd
                .advance_to_opt_slice(check_nextcmd(ea.cmd.as_bytes()));
            !ea.nextcmd.is_null()
        } {
            if ea.skip {
                break 'doend;
            }
            debug_assert!(errormsg.is_none());
            errormsg = ex_range_without_command(&mut ea);
            break 'doend;
        }

        if !p_opt.is_null()
            && ea.cmdidx == Cmdidx::CmdSize
            && !ea.skip
            && ascii_isupper(ea.cmd.first_byte())
            && has_event(EVENT_CMDUNDEFINED)
        {
            let cmdlen = ea
                .cmd
                .as_bytes()
                .iter()
                .take_while(|&&b| ascii_isalnum(b))
                .count();
            let cmdname = bytes_to_cstring(ea.cmd.slice(cmdlen));
            let ret = apply_autocmds(
                EVENT_CMDUNDEFINED,
                Some(&cmdname),
                Some(&cmdname),
                true,
                None,
            );
            p_opt = if ret && !aborting() {
                find_ex_command(&mut ea, None)
            } else {
                ea.cmd.clone()
            };
        }

        if p_opt.is_null() {
            if !ea.skip {
                errormsg = Some(std::borrow::Cow::Borrowed(gettext(
                    E_AMBIGUOUS_USE_OF_USER_DEFINED_COMMAND,
                )));
            }
            break 'doend;
        }

        if ea.cmdidx == Cmdidx::CmdSize {
            if !ea.skip {
                let mut iobuff = [0u8; IOSIZE];
                crate::memory::copy_bytes_to_c_buf(
                    &mut iobuff,
                    gettext(E_NOT_AN_EDITOR_COMMAND).to_bytes(),
                );
                let cmdname = if !after_modifier.is_null() {
                    after_modifier.as_bytes()
                } else {
                    ea.cmdline_cstr().to_bytes()
                };
                if (flags & DOCMD_VERBOSE) == 0 {
                    append_command(&mut iobuff, cmdname);
                }
                errormsg = Some(std::borrow::Cow::Owned(crate::memory::cstring_until_nul(
                    &iobuff,
                )));
                DOCMD_STATE.with(|s| s.did_emsg_syntax.set(true));
                verify_command(cmdname);
            }
            break 'doend;
        }

        let ni = is_cmd_ni(ea.cmdidx);

        ea.forceit = parse_bang(&ea, &mut p_opt);

        if !ea.cmdidx.is_user() {
            ea.argt = CMDNAMES[ea.cmdidx as usize].cmd_argt;
        }

        if !ea.skip {
            if input_state().sandbox.get() != 0 && (ea.argt & EX_SBOXOK) == 0 {
                errormsg = Some(std::borrow::Cow::Borrowed(gettext(E_SANDBOX)));
                break 'doend;
            }
            if !curbuf().b_p_ma.get()
                && (ea.argt & EX_MODIFY) != 0
                && !(!curbuf().terminal.get().is_null()
                    && (ea.cmdidx == Cmdidx::CmdPut || ea.cmdidx == Cmdidx::CmdIput))
            {
                errormsg = Some(std::borrow::Cow::Borrowed(gettext(E_MODIFIABLE)));
                break 'doend;
            }

            if !ea.cmdidx.is_user() && text_locked() && (ea.argt & EX_LOCK_OK) == 0 {
                errormsg = Some(std::borrow::Cow::Borrowed(gettext(get_text_locked_msg())));
                break 'doend;
            }

            if (ea.argt & EX_BUFLOCK_OK) == 0
                && ea.cmdidx != Cmdidx::CmdChecktime
                && ea.cmdidx != Cmdidx::CmdEdit
                && ea.cmdidx != Cmdidx::CmdFile
                && !ea.cmdidx.is_user()
                && curbuf_locked()
            {
                break 'doend;
            }

            if !ni && (ea.argt & EX_RANGE) == 0 && ea.addr_count > 0 {
                errormsg = Some(std::borrow::Cow::Borrowed(gettext(E_NORANGE)));
                break 'doend;
            }
        }

        if !ni && (ea.argt & EX_BANG) == 0 && ea.forceit {
            errormsg = Some(std::borrow::Cow::Borrowed(gettext(E_NOBANG)));
            break 'doend;
        }

        if !ea.skip && !ni && (ea.argt & EX_RANGE) != 0 {
            if cmdline_state().global_busy.get() == 0 && ea.line1 > ea.line2 {
                if msg_state().msg_silent.get() == 0 {
                    if (flags & DOCMD_VERBOSE) != 0 || cmdline_state().silent_mode.get() {
                        errormsg = Some(std::borrow::Cow::Borrowed(gettext(
                            c"E493: Backwards range given",
                        )));
                        break 'doend;
                    }
                    if ask_yesno(gettext(c"Backwards range given, OK to swap")) != b'y' as i32 {
                        break 'doend;
                    }
                }
                std::mem::swap(&mut ea.line1, &mut ea.line2);
            }
            errormsg = invalid_range(&mut ea);
            if errormsg.is_some() {
                break 'doend;
            }
        }

        if ea.addr_type == ADDR_OTHER && ea.addr_count == 0 {
            ea.line2 = 1;
        }

        correct_range(&mut ea);

        if ((ea.argt & EX_WHOLEFOLD) != 0 || ea.addr_count >= 2)
            && cmdline_state().global_busy.get() == 0
            && ea.addr_type == ADDR_LINES
        {
            has_folding(&curwin(), ea.line1, Some(&mut ea.line1), None);
            has_folding(&curwin(), ea.line2, None, Some(&mut ea.line2));
        }

        let p_slice = replace_makeprg(&mut ea, p_opt);
        ea.arg = if ea.cmdidx == Cmdidx::CmdBang {
            p_slice
        } else {
            p_slice.skipwhite()
        };

        if ea.cmdidx == Cmdidx::CmdFile && !ea.arg.is_empty() && curbuf_locked() {
            break 'doend;
        }

        if (ea.argt & EX_ARGOPT) != 0 {
            while ea.arg.as_bytes().starts_with(b"++") {
                if !getargopt(&mut ea) && !ni {
                    errormsg = Some(std::borrow::Cow::Borrowed(gettext(E_INVARG)));
                    break 'doend;
                }
            }
        }

        if ea.cmdidx == Cmdidx::CmdWrite || ea.cmdidx == Cmdidx::CmdUpdate {
            if ea.arg.first_byte() == b'>' {
                ea.arg = ea.arg.wrapping_add(1);
                if ea.arg.first_byte() != b'>' {
                    errormsg = Some(std::borrow::Cow::Borrowed(gettext(c"E494: Use w or w>>")));
                    break 'doend;
                }
                ea.arg = ea.arg.wrapping_add(1).skipwhite();
                ea.append = true;
            } else if ea.arg.first_byte() == b'!' && ea.cmdidx == Cmdidx::CmdWrite {
                ea.arg = ea.arg.wrapping_add(1);
                ea.usefilter = true;
            }
        } else if ea.cmdidx == Cmdidx::CmdRead {
            if ea.forceit {
                ea.usefilter = true;
                ea.forceit = false;
            } else if ea.arg.first_byte() == b'!' {
                ea.arg = ea.arg.wrapping_add(1);
                ea.usefilter = true;
            }
        } else if ea.cmdidx == Cmdidx::CmdLshift || ea.cmdidx == Cmdidx::CmdRshift {
            ea.amount = 1;
            let cmd_b = ea.cmd.first_byte();
            while ea.arg.first_byte() == cmd_b {
                ea.arg = ea.arg.wrapping_add(1);
                ea.amount += 1;
            }
            let ws_len = crate::charset::skipwhite_len(ea.arg.as_bytes());
            ea.arg = ea.arg.wrapping_add(ws_len);
        }

        if (ea.argt & EX_CMDARG) != 0 && !ea.usefilter {
            ea.do_ecmd_cmd = getargcmd(&mut ea);
        }

        if (ea.argt & EX_TRLBAR) != 0 && !ea.usefilter {
            separate_nextcmd(&mut ea);
        } else if ea.cmdidx == Cmdidx::CmdBang
            || ea.cmdidx == Cmdidx::CmdTerminal
            || ea.cmdidx == Cmdidx::CmdGlobal
            || ea.cmdidx == Cmdidx::CmdVglobal
            || ea.usefilter
        {
            let mut arg_len = ea.arg.len();
            let mut nextcmd_off = None;
            ea.with_arg_cstr_buf_mut(|arg_slice| {
                let mut idx = 0;
                while idx < arg_len {
                    if arg_slice[idx] == b'\\' && idx + 1 < arg_len && arg_slice[idx + 1] == b'\n' {
                        arg_slice.copy_within(idx + 1..=arg_len, idx);
                        arg_len -= 1;
                    } else if arg_slice[idx] == b'\n' {
                        arg_slice[idx] = 0;
                        nextcmd_off = Some(idx + 1);
                        break;
                    }
                    idx += 1;
                }
            });
            if let Some(off) = nextcmd_off {
                ea.nextcmd = ea.arg.wrapping_add(off);
            }
        }

        if (ea.argt & EX_DFLALL) != 0 && ea.addr_count == 0 {
            set_cmd_dflall_range(&mut ea);
        }

        parse_register(&mut ea);
        if !parse_count(&mut ea, &mut errormsg, true) {
            break 'doend;
        }

        if (ea.argt & EX_FLAGS) != 0 {
            get_flags(&mut ea);
        }
        if !ni
            && (ea.argt & EX_EXTRA) == 0
            && !ea.arg.is_empty()
            && ea.arg.first_byte() != b'"'
            && (ea.arg.first_byte() != b'|' || (ea.argt & EX_TRLBAR) == 0)
        {
            errormsg = Some(ex_errmsg(E_TRAILING_ARG, ea.arg.as_cstr()));
            break 'doend;
        }

        if !ni && (ea.argt & EX_NEEDARG) != 0 && ea.arg.is_empty() {
            errormsg = Some(std::borrow::Cow::Borrowed(gettext(E_ARGREQ)));
            break 'doend;
        }

        if skip_cmd(&ea) {
            break 'doend;
        }

        let mut retv: i32 = 0;
        if !execute_cmd0(&mut retv, &mut ea, &mut errormsg, false) {
            break 'doend;
        }

        after_command(&mut ea, &fgetline);
    }

    if curwin().w_cursor.get().lnum == 0 {
        curwin().w_cursor.set_lnum(1);
        curwin().w_cursor.set_col(0);
    }

    if let Some(mut msg) = errormsg
        && !msg.to_bytes().is_empty()
        && msg_state().did_emsg.get() == 0
    {
        if (flags & DOCMD_VERBOSE) != 0 {
            let mut iobuff = [0u8; IOSIZE];
            crate::memory::copy_bytes_to_c_buf(&mut iobuff, msg.to_bytes());
            append_command(&mut iobuff, ea.cmdline_cstr().to_bytes());
            msg = std::borrow::Cow::Owned(crate::memory::cstring_until_nul(&iobuff));
        }
        let _ = emsg(&msg);
    }
    let cmdname = (ea.cmdidx != Cmdidx::CmdSize && !ea.cmdidx.is_user())
        .then(|| CMDNAMES[ea.cmdidx as usize].cmd_name);
    do_errthrow(Some(ea.cstack_mut()), cmdname);

    let mut cur_cmod = cmdline_state().take_cmdmod();
    undo_cmdmod(&mut cur_cmod);
    cmdline_state().set_cmdmod(save_cmdmod);
    input_state().reg_executing.set(save_reg_executing);
    input_state()
        .pending_end_reg_executing
        .set(save_pending_end_reg_executing);

    if !ea.nextcmd.is_null() && ea.nextcmd.is_empty() {
        ea.nextcmd = crate::option_vars::RcSlice::NULL;
    }

    exc_state()
        .ex_nesting_level
        .set(exc_state().ex_nesting_level.get() - (1));

    if ea.nextcmd.is_null() {
        *cmdline_buf = std::mem::take(&mut ea.cmdline_buf);
        false
    } else {
        let mut buf = std::mem::take(&mut ea.cmdline_buf);
        buf.clear();
        buf.extend_from_slice(ea.nextcmd.as_cstr().to_bytes_with_nul());
        *cmdline_buf = buf;
        true
    }
}

/// What `do_one_cmd()` does after running a command: throw the exception that
/// a nested `do_cmdline()` left to rethrow, or redo the `:finish` or `:return`
/// it left `check_cstack` set for.
fn after_command(eap: &mut Exarg, fgetline: &LineGetter) {
    if exc_state().need_rethrow.get() {
        do_throw(eap.cstack_mut());
    } else if DOCMD_STATE.with(|s| s.check_cstack.get()) {
        if source_finished(fgetline) {
            do_finish(eap, true);
        } else if fgetline.is_func() && current_func_returned() != 0 {
            let _ = do_return(eap, true, false, None);
        }
    }
    exc_state().need_rethrow.set(false);
    DOCMD_STATE.with(|s| s.check_cstack.set(false));
}

fn ex_range_without_command(eap: &mut Exarg) -> Option<std::borrow::Cow<'static, std::ffi::CStr>> {
    let mut errormsg: Option<std::borrow::Cow<'static, std::ffi::CStr>> = None;

    if eap.cmd.first_byte() == b'|' {
        eap.cmdidx = Cmdidx::CmdPrint;
        eap.argt = EX_RANGE | EX_COUNT | EX_TRLBAR;
        errormsg = invalid_range(eap);
        if errormsg.is_none() {
            correct_range(eap);
            ex_print(&mut *eap);
        }
    } else if eap.addr_count != 0 {
        eap.line2 = eap.line2.min(curbuf().b_ml.ml_line_count.get());

        if eap.line2 < 0 {
            errormsg = Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
        } else {
            if eap.line2 == 0 {
                curwin().w_cursor.set_lnum(1);
            } else {
                curwin().w_cursor.set_lnum(eap.line2);
            }
            beginline(BL_SOL | BL_FIX);
        }
    }
    errormsg
}

pub fn parse_command_modifiers(
    eap: &mut Exarg,
    errormsg: &mut Option<std::borrow::Cow<'static, std::ffi::CStr>>,
    cmod: &mut Cmdmod,
    skip_only: bool,
) -> bool {
    let orig_cmd = eap.cmd.clone();
    let mut cmd_start = crate::option_vars::RcSlice::NULL;
    let mut has_visual_range = false;
    *cmod = Cmdmod::new();

    if eap.cmd.as_bytes().starts_with(b"'<,'>") {
        let p = eap.cmd.wrapping_add(5).skipwhite();
        let p0 = (p).first_byte();
        if p0 != 0 && p0 != b'|' {
            eap.cmd = eap.cmd.wrapping_add(5);
            cmd_start = eap.cmd.clone();
            has_visual_range = true;
        }
    }

    loop {
        let skip_ws_colon = eap
            .cmd
            .as_bytes()
            .iter()
            .take_while(|&&b| matches!(b, b' ' | b'\t' | b':'))
            .count();
        eap.cmd = eap.cmd.wrapping_add(skip_ws_colon);

        let Some(&cmd0) = eap.cmd.as_bytes().first() else {
            return false;
        };
        if cmd0 == b'"' {
            eap.nextcmd = eap
                .cmd
                .advance_to_opt_cstr(vim_strchr(eap.cmd.as_cstr(), b'\n' as i32));
            if !eap.nextcmd.is_null() {
                eap.nextcmd = eap.nextcmd.wrapping_add(1);
            }
            return false;
        }
        if cmd0 == b'\n' {
            eap.nextcmd = eap.cmd.wrapping_add(1);
            return false;
        }

        let mut p = eap
            .cmd
            .advance_to_slice(skip_range(eap.cmd.as_bytes(), None));
        match p.first_byte() {
            b'a' => {
                if !checkforcmd(eap.cmd.as_bytes(), b"aboveleft", 3)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    break;
                }
                cmod.cmod_split |= WSP_ABOVE;
                continue;
            }
            b'b' => {
                if checkforcmd(eap.cmd.as_bytes(), b"belowright", 3)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    cmod.cmod_split |= WSP_BELOW;
                    continue;
                }
                if checkforcmd(eap.cmd.as_bytes(), b"browse", 3)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    cmod.cmod_flags |= CMOD_BROWSE;
                    continue;
                }
                if !checkforcmd(eap.cmd.as_bytes(), b"botright", 2)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    break;
                }
                cmod.cmod_split |= WSP_BOT;
                continue;
            }
            b'c' => {
                if !checkforcmd(eap.cmd.as_bytes(), b"confirm", 4)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    break;
                }
                cmod.cmod_flags |= CMOD_CONFIRM;
                continue;
            }
            b'k' => {
                if checkforcmd(eap.cmd.as_bytes(), b"keepmarks", 3)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    cmod.cmod_flags |= CMOD_KEEPMARKS;
                    continue;
                }
                if checkforcmd(eap.cmd.as_bytes(), b"keepalt", 5)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    cmod.cmod_flags |= CMOD_KEEPALT;
                    continue;
                }
                if checkforcmd(eap.cmd.as_bytes(), b"keeppatterns", 5)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    cmod.cmod_flags |= CMOD_KEEPPATTERNS;
                    continue;
                }
                if !checkforcmd(eap.cmd.as_bytes(), b"keepjumps", 5)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    break;
                }
                cmod.cmod_flags |= CMOD_KEEPJUMPS;
                continue;
            }
            b'f' => {
                if !checkforcmd(p.as_bytes(), b"filter", 4)
                    .inspect(|&n| p = p.wrapping_add(n))
                    .is_some()
                    || p.is_empty()
                    || ends_excmd(p.first_byte()) != 0
                {
                    break;
                }
                if p.first_byte() == b'!' {
                    cmod.cmod_filter_force = true;
                    p = p.wrapping_add(1).skipwhite();
                    if p.is_empty() || ends_excmd(p.first_byte()) != 0 {
                        break;
                    }
                }
                let mut reg_pat: Option<std::ffi::CString> = None;
                let p_opt = if skip_only {
                    skip_vimgrep_pat(p.as_cstr(), None, None)
                } else {
                    skip_vimgrep_pat(p.as_cstr(), Some(&mut reg_pat), None)
                };
                p = p.advance_to_opt_cstr(p_opt);
                if p.is_empty() {
                    break;
                }
                if !skip_only {
                    let pat_owned = reg_pat.unwrap_or_default();
                    cmod.cmod_filter_regmatch = None;
                    cmod.cmod_filter_regmatch = filter_regmatch(pat_owned.as_bytes());
                    cmod.cmod_filter_pat = Some(pat_owned);
                    if cmod.cmod_filter_regmatch.is_none() {
                        break;
                    }
                }
                eap.cmd = p;
                continue;
            }
            b'h' => {
                if checkforcmd(eap.cmd.as_bytes(), b"horizontal", 3)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    cmod.cmod_split |= WSP_HOR;
                    continue;
                }
                if !p.same_pos(&eap.cmd)
                    || !checkforcmd(p.as_bytes(), b"hide", 3)
                        .inspect(|&n| p = p.wrapping_add(n))
                        .is_some()
                    || p.is_empty()
                    || ends_excmd(p.first_byte()) != 0
                {
                    break;
                }
                eap.cmd = p;
                cmod.cmod_flags |= CMOD_HIDE;
                continue;
            }
            b'l' => {
                if checkforcmd(eap.cmd.as_bytes(), b"lockmarks", 3)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    cmod.cmod_flags |= CMOD_LOCKMARKS;
                    continue;
                }
                if !checkforcmd(eap.cmd.as_bytes(), b"leftabove", 5)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    break;
                }
                cmod.cmod_split |= WSP_ABOVE;
                continue;
            }
            b'n' => {
                if checkforcmd(eap.cmd.as_bytes(), b"noautocmd", 3)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    cmod.cmod_flags |= CMOD_NOAUTOCMD;
                    continue;
                }
                if !checkforcmd(eap.cmd.as_bytes(), b"noswapfile", 3)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    break;
                }
                cmod.cmod_flags |= CMOD_NOSWAPFILE;
                continue;
            }
            b'r' => {
                if !checkforcmd(eap.cmd.as_bytes(), b"rightbelow", 6)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    break;
                }
                cmod.cmod_split |= WSP_BELOW;
                continue;
            }
            b's' => {
                if checkforcmd(eap.cmd.as_bytes(), b"sandbox", 3)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    cmod.cmod_flags |= CMOD_SANDBOX;
                    continue;
                }
                if !checkforcmd(eap.cmd.as_bytes(), b"silent", 3)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    break;
                }
                cmod.cmod_flags |= CMOD_SILENT;
                let cur_off = eap.cmd.offset_from(&orig_cmd);
                if eap.cmd.first_byte() == b'!'
                    && cur_off > 0
                    && !ascii_iswhite(orig_cmd.byte_at(cur_off - 1))
                {
                    eap.cmd = eap.cmd.wrapping_add(1).skipwhite();
                    cmod.cmod_flags |= CMOD_ERRSILENT;
                }
                continue;
            }
            b't' => {
                if checkforcmd((p).as_bytes(), b"tab", 3)
                    .inspect(|&n| p = p.wrapping_add(n))
                    .is_some()
                {
                    if !skip_only {
                        let skip_flag = eap.skip;
                        let base_cmd = eap.cmd.clone();
                        let mut cmd_opt = (!base_cmd.is_null()).then(|| base_cmd.as_bytes());
                        let tabnr = get_address(
                            Some(eap),
                            &mut cmd_opt,
                            ADDR_TABS,
                            skip_flag,
                            skip_only,
                            0,
                            1,
                            errormsg,
                        );
                        eap.cmd = base_cmd.advance_to_opt_slice(cmd_opt);
                        if eap.cmd.is_null() {
                            return false;
                        }
                        if tabnr == MAXLNUM {
                            cmod.cmod_tab = tabpage_index(workspace_state().curtab.get().opt()) + 1;
                        } else {
                            if tabnr < 0 || tabnr > current_tab_nr(None) {
                                *errormsg = Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
                                return false;
                            }
                            cmod.cmod_tab = tabnr + 1;
                        }
                    }
                    eap.cmd = p;
                    continue;
                }
                if !checkforcmd(eap.cmd.as_bytes(), b"topleft", 2)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    break;
                }
                cmod.cmod_split |= WSP_TOP;
                continue;
            }
            b'u' => {
                if !checkforcmd(eap.cmd.as_bytes(), b"unsilent", 3)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    break;
                }
                cmod.cmod_flags |= CMOD_UNSILENT;
                continue;
            }
            b'v' => {
                if checkforcmd(eap.cmd.as_bytes(), b"vertical", 4)
                    .inspect(|&n| eap.cmd = eap.cmd.wrapping_add(n))
                    .is_some()
                {
                    cmod.cmod_split |= WSP_VERT;
                    continue;
                }
                if !checkforcmd((p).as_bytes(), b"verbose", 4)
                    .inspect(|&n| p = p.wrapping_add(n))
                    .is_some()
                {
                    break;
                }
                if ascii_isdigit(eap.cmd.first_byte()) {
                    cmod.cmod_verbose =
                        crate::charset::parse_i64_prefix(eap.cmd.as_bytes()) as i32 + 1;
                } else {
                    cmod.cmod_verbose = 2;
                }
                eap.cmd = p;
                continue;
            }
            _ => {}
        }
        break;
    }

    if has_visual_range {
        if eap.cmd.offset() > cmd_start.offset() {
            let mod_len = eap.cmd.offset_from(&cmd_start);
            if eap.cmdline_buf.len() >= mod_len + 5 {
                eap.cmdline_buf.copy_within(5..5 + mod_len, 0);
                eap.cmdline_buf[mod_len - 1..mod_len + 5].copy_from_slice(b":'<,'>");
                eap.cmd = eap.cmdline_ptr().wrapping_add(mod_len);
            } else {
                let mut modified = orig_cmd;
                let buf = modified.cstr_buf_mut();
                if buf.len() >= mod_len + 5 {
                    buf.copy_within(5..5 + mod_len, 0);
                    buf[mod_len - 1..mod_len + 5].copy_from_slice(b":'<,'>");
                }
                eap.cmd = modified.wrapping_add(mod_len);
            }
        } else {
            eap.cmd = orig_cmd;
        }
    }

    true
}

pub fn apply_cmdmod(cmod: &mut Cmdmod) {
    if (cmod.cmod_flags & CMOD_SANDBOX) != 0 && !cmod.cmod_did_sandbox {
        input_state().sandbox.set(input_state().sandbox.get() + (1));
        cmod.cmod_did_sandbox = true;
    }
    if cmod.cmod_verbose > 0 {
        if cmod.cmod_verbose_save == 0 {
            cmod.cmod_verbose_save = opt_vars().p_verbose.get() + 1;
        }
        opt_vars()
            .p_verbose
            .set(OptInt::from(cmod.cmod_verbose - 1));
    }

    if (cmod.cmod_flags & (CMOD_SILENT | CMOD_UNSILENT)) != 0 && cmod.cmod_save_msg_silent == 0 {
        cmod.cmod_save_msg_silent = msg_state().msg_silent.get() + 1;
        cmod.cmod_save_msg_scroll = msg_state().msg_scroll.get();
    }
    if (cmod.cmod_flags & CMOD_SILENT) != 0 {
        msg_state()
            .msg_silent
            .set(msg_state().msg_silent.get() + (1));
    }
    if (cmod.cmod_flags & CMOD_UNSILENT) != 0 {
        msg_state().msg_silent.set(0);
    }

    if (cmod.cmod_flags & CMOD_ERRSILENT) != 0 {
        msg_state()
            .emsg_silent
            .set(msg_state().emsg_silent.get() + (1));
        cmod.cmod_did_esilent += 1;
    }

    if (cmod.cmod_flags & CMOD_NOAUTOCMD) != 0 && cmod.cmod_save_ei.is_none() {
        cmod.cmod_save_ei = Some(opt_vars().p_ei.to_owned());
        set_option_direct(K_OPT_EVENTIGNORE, cstr_as_obj(Some(c"all")), 0, SID_NONE);
    }
}

/// The `:filter` pattern `pat` compiled, or `None` after an error.
pub(crate) fn filter_regmatch(pat: &[u8]) -> Option<Box<Regmatch>> {
    let prog = vim_regcomp(pat, RE_MAGIC)?;
    let mut regmatch = Box::new(Regmatch::new());
    regmatch.set_prog(Some(prog));
    Some(regmatch)
}

pub fn undo_cmdmod(cmod: &mut Cmdmod) {
    if cmod.cmod_verbose_save > 0 {
        opt_vars().p_verbose.set(cmod.cmod_verbose_save - 1);
        cmod.cmod_verbose_save = 0;
    }

    if cmod.cmod_did_sandbox {
        input_state().sandbox.set(input_state().sandbox.get() - (1));
        cmod.cmod_did_sandbox = false;
    }

    if let Some(save_ei) = cmod.cmod_save_ei.take() {
        set_option_direct(K_OPT_EVENTIGNORE, cstr_as_obj(Some(&*save_ei)), 0, SID_NONE);
    }

    cmod.cmod_filter_pat = None;
    cmod.cmod_filter_regmatch = None;

    if cmod.cmod_save_msg_silent > 0 {
        if msg_state().did_emsg.get() == 0
            || msg_state().msg_silent.get() > cmod.cmod_save_msg_silent - 1
        {
            msg_state().msg_silent.set(cmod.cmod_save_msg_silent - 1);
        }
        msg_state()
            .emsg_silent
            .set(msg_state().emsg_silent.get() - (cmod.cmod_did_esilent));
        if msg_state().emsg_silent.get() < 0 {
            msg_state().emsg_silent.set(0);
        }
        msg_state().msg_scroll.set(cmod.cmod_save_msg_scroll);

        if redirecting() {
            msg_state().msg_col.set(0);
        }

        cmod.cmod_save_msg_silent = 0;
        cmod.cmod_did_esilent = 0;
    }
}

pub fn parse_cmd_address(
    eap: &mut Exarg,
    errormsg: &mut Option<std::borrow::Cow<'static, std::ffi::CStr>>,
    silent: bool,
) -> bool {
    let mut address_count: i32 = 1;
    let mut lnum: Linenr;
    let mut need_check_cursor = false;
    let mut ret = false;

    'theend: {
        loop {
            eap.line1 = eap.line2;
            eap.line2 = get_cmd_default_range(eap);
            let ws_len = crate::charset::skipwhite_len(eap.cmd.as_bytes());
            eap.cmd = eap.cmd.wrapping_add(ws_len);
            let cur_addr_cnt = address_count;
            address_count += 1;
            let addr_type = eap.addr_type;
            let skip_flag = eap.skip;
            let to_other = i32::from(eap.addr_count == 0);
            let base_cmd = eap.cmd.clone();
            let mut cmd_opt = (!base_cmd.is_null()).then(|| base_cmd.as_bytes());
            lnum = get_address(
                Some(eap),
                &mut cmd_opt,
                addr_type,
                skip_flag,
                silent,
                to_other,
                cur_addr_cnt,
                errormsg,
            );
            eap.cmd = base_cmd.advance_to_opt_slice(cmd_opt);
            if eap.cmd.is_null() {
                break 'theend;
            }
            if lnum == MAXLNUM {
                if eap.cmd.first_byte() == b'%' {
                    eap.cmd = eap.cmd.wrapping_add(1);
                    match eap.addr_type {
                        ADDR_LINES | ADDR_OTHER => {
                            eap.line1 = 1;
                            eap.line2 = curbuf().b_ml.ml_line_count.get();
                        }
                        ADDR_LOADED_BUFFERS => {
                            let mut buf = workspace_state().firstbuf.get();
                            while !buf.b_next.get().is_null() && buf.b_ml.ml_mfp.borrow().is_none()
                            {
                                buf = buf.b_next.get();
                            }

                            eap.line1 = buf.b_fnum.get();

                            buf = workspace_state().lastbuf.get();
                            while !buf.b_prev.get().is_null() && buf.b_ml.ml_mfp.borrow().is_none()
                            {
                                buf = buf.b_prev.get();
                            }

                            eap.line2 = buf.b_fnum.get();
                        }
                        ADDR_BUFFERS => {
                            eap.line1 = workspace_state().firstbuf.get().b_fnum.get();
                            eap.line2 = workspace_state().lastbuf.get().b_fnum.get();
                        }
                        ADDR_WINDOWS | ADDR_TABS => {
                            if eap.cmdidx.is_user() {
                                eap.line1 = 1;
                                eap.line2 = if eap.addr_type == ADDR_WINDOWS {
                                    current_win_nr(None, None)
                                } else {
                                    current_tab_nr(None)
                                };
                            } else {
                                *errormsg = Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
                                break 'theend;
                            }
                        }
                        ADDR_TABS_RELATIVE | ADDR_UNSIGNED | ADDR_QUICKFIX => {
                            *errormsg = Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
                            break 'theend;
                        }
                        ADDR_ARGUMENTS => {
                            let ac = argcount();
                            if ac == 0 {
                                eap.line1 = 0;
                                eap.line2 = 0;
                            } else {
                                eap.line1 = 1;
                                eap.line2 = ac;
                            }
                        }
                        ADDR_QUICKFIX_VALID => {
                            eap.line1 = 1;
                            eap.line2 = qf_get_valid_size(eap) as Linenr;
                            if eap.line2 == 0 {
                                eap.line2 = 1;
                            }
                        }
                        _ => {}
                    }
                    eap.addr_count += 1;
                } else if eap.cmd.first_byte() == b'*' {
                    if eap.addr_type != ADDR_LINES {
                        *errormsg = Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
                        break 'theend;
                    }

                    eap.cmd = eap.cmd.wrapping_add(1);
                    if !eap.skip {
                        let fm1 = mark_get_visual(&curbuf(), b'<' as i32);
                        if !mark_check(fm1.as_ref(), errormsg) {
                            break 'theend;
                        }

                        eap.line1 = fm1.unwrap().mark.lnum;

                        let fm2 = mark_get_visual(&curbuf(), b'>' as i32);
                        if !mark_check(fm2.as_ref(), errormsg) {
                            break 'theend;
                        }

                        eap.line2 = fm2.unwrap().mark.lnum;

                        eap.addr_count += 1;
                    }
                }
            } else {
                eap.line2 = lnum;
            }
            eap.addr_count += 1;

            if eap.cmd.first_byte() == b';' {
                if !eap.skip {
                    curwin().w_cursor.set_lnum(eap.line2);
                    if eap.line2 > 0 {
                        check_cursor(&curwin());
                    } else {
                        check_cursor_col(&curwin());
                    }
                    need_check_cursor = true;
                }
            } else if eap.cmd.first_byte() != b',' {
                break;
            }
            eap.cmd = eap.cmd.wrapping_add(1);
        }

        if eap.addr_count == 1 {
            eap.line1 = eap.line2;
            if lnum == MAXLNUM {
                eap.addr_count = 0;
            }
        }
        ret = true;
    }

    if need_check_cursor {
        check_cursor(&curwin());
    }
    ret
}

pub fn checkforcmd(p_bytes: &[u8], cmd_bytes: &[u8], len: usize) -> Option<usize> {
    let i = p_bytes
        .iter()
        .zip(cmd_bytes)
        .take_while(|(a, b)| a == b)
        .count();
    if i >= len && !p_bytes.get(i).is_some_and(u8::is_ascii_alphabetic) {
        let ws = p_bytes[i..]
            .iter()
            .take_while(|&&b| ascii_iswhite(i32::from(b)))
            .count();
        return Some(i + ws);
    }
    None
}

fn append_command(iobuf: &mut [u8; IOSIZE], cmd: &[u8]) {
    let mut d = iobuf.iter().position(|&b| b == 0).unwrap_or(IOSIZE);
    if d > IOSIZE - 100 {
        d = IOSIZE - 100;
        d -= utf_head_off_slice(iobuf, d) as usize;
        iobuf[d..d + 3].copy_from_slice(b"...");
        d += 3;
    }
    if d + 2 < IOSIZE {
        iobuf[d..d + 2].copy_from_slice(b": ");
        d += 2;
    }
    let mut s = crate::memory::bytes_until_nul(cmd);
    while !s.is_empty() && d + 5 < IOSIZE {
        if s.starts_with(&[0xc2, 0xa0]) {
            s = &s[2..];
            iobuf[d..d + 4].copy_from_slice(b"<a0>");
            d += 4;
        } else {
            let l = utfc_slice2len(s);
            if d + l + 1 >= IOSIZE {
                break;
            }
            iobuf[d..d + l].copy_from_slice(&s[..l]);
            d += l;
            s = &s[l..];
        }
    }
    iobuf[d] = 0;
}

fn one_letter_cmd(bytes: &[u8], idx: &mut Cmdidx) -> bool {
    let b0 = bytes.first().copied().unwrap_or(0);
    let b1 = bytes.get(1).copied().unwrap_or(0);
    let b2 = bytes.get(2).copied().unwrap_or(0);
    let b3 = bytes.get(3).copied().unwrap_or(0);
    let b4 = bytes.get(4).copied().unwrap_or(0);
    if b0 == b'k' && (b1 != b'e' || b2 != b'e') {
        *idx = Cmdidx::CmdK;
        return true;
    }
    if b0 == b's'
        && ((b1 == b'c'
            && (b2 == 0 || (b2 != b's' && b2 != b'r' && (b3 == 0 || (b3 != b'i' && b4 != b'p')))))
            || b1 == b'g'
            || (b1 == b'i' && !matches!(b2, b'm' | b'l' | b'g'))
            || b1 == b'I'
            || (b1 == b'r' && b2 != b'e'))
    {
        *idx = Cmdidx::CmdSubstitute;
        return true;
    }
    false
}

pub fn find_ex_command(
    eap: &mut Exarg,
    mut full: Option<&mut bool>,
) -> crate::option_vars::RcSlice {
    let mut p = eap.cmd.clone();
    let mut cmdidx_out = Cmdidx::CmdAppend;
    let cmd_bytes = p.as_bytes();
    if one_letter_cmd(cmd_bytes, &mut cmdidx_out) {
        eap.cmdidx = cmdidx_out;
        p = p.wrapping_add(1);
        if let Some(ref mut p) = full {
            **p = true;
        }
    } else {
        let mut p_off = cmd_bytes
            .iter()
            .take_while(|&&b| b.is_ascii_alphabetic())
            .count();
        if cmd_bytes.starts_with(b"py") {
            p_off += cmd_bytes[p_off..]
                .iter()
                .take_while(|&&b| b.is_ascii_alphanumeric())
                .count();
        }
        if p_off == 0 && cmd_bytes.first().is_some_and(|b| b"@!=><&~#".contains(b)) {
            p_off = 1;
        }
        let mut len = p_off as i32;

        if cmd_bytes.first() == Some(&b'd')
            && p_off > 0
            && matches!(cmd_bytes[p_off - 1], b'l' | b'p')
            && b"delete".starts_with(&cmd_bytes[..p_off - 1])
            && &cmd_bytes[..p_off] != b"del"
        {
            len -= 1;
            if cmd_bytes[p_off - 1] == b'l' {
                eap.flags |= EXFLAG_LIST;
            } else {
                eap.flags |= EXFLAG_PRINT;
            }
        }

        if let Some(&c1 @ b'a'..=b'z') = cmd_bytes.first() {
            let c2 = if len == 1 { 0u8 } else { cmd_bytes[1] };

            if COMMAND_COUNT != Cmdidx::CmdSize as i32 {
                iemsg(gettext(
                    c"E943: Command table needs to be updated, run 'make'",
                ));
                getout(1);
            }

            let idx1 = (c1 - b'a') as usize;
            let mut idx_raw = i32::from(CMDIDXS1[idx1]);
            if c2.is_ascii_lowercase() {
                idx_raw += i32::from(CMDIDXS2[idx1][(c2 - b'a') as usize]);
            }
            eap.cmdidx = Cmdidx::from_raw(idx_raw);
        } else if cmd_bytes.first().is_some_and(u8::is_ascii_uppercase) {
            eap.cmdidx = Cmdidx::CmdCapNext;
        } else {
            eap.cmdidx = Cmdidx::CmdBang;
        }

        let cmd_prefix = &cmd_bytes[..len as usize];
        if cmd_prefix == b"def" {
            eap.cmdidx = Cmdidx::CmdSize;
        }

        while (eap.cmdidx as i32) < (Cmdidx::CmdSize as i32) {
            let cname_bytes = CMDNAMES[eap.cmdidx as usize].cmd_name.to_bytes();
            if cname_bytes.starts_with(cmd_prefix) {
                if let Some(ref mut full) = full
                    && cname_bytes.len() == cmd_prefix.len()
                {
                    **full = true;
                }
                break;
            }
            eap.cmdidx = Cmdidx::from_raw(eap.cmdidx as i32 + 1);
        }

        if eap.cmdidx == Cmdidx::CmdSize && cmd_bytes.first().is_some_and(u8::is_ascii_uppercase) {
            p_off += cmd_bytes[p_off..]
                .iter()
                .take_while(|&&b| b.is_ascii_alphanumeric())
                .count();
            p = find_ucmd(
                eap,
                p_off,
                (full.is_some()).then(|| &mut *full.unwrap()),
                None,
                None,
            )
            .map_or(crate::option_vars::RcSlice::NULL, |off| {
                eap.cmd.wrapping_add(off)
            });
        } else {
            p = eap.cmd.wrapping_add(p_off);
        }
        if p.same_pos(&eap.cmd) {
            eap.cmdidx = Cmdidx::CmdSize;
        }
    }

    if eap.cmdidx == Cmdidx::CmdHorizontal && p.offset_from(&eap.cmd) == 2 {
        eap.cmdidx = Cmdidx::CmdSize;
    }

    p
}

pub fn modifier_len(bytes: &[u8]) -> i32 {
    let rem = if bytes.first().is_some_and(u8::is_ascii_digit) {
        crate::charset::skipwhite_slice(crate::charset::skipdigits_slice(&bytes[1..]))
    } else {
        bytes
    };
    let Some(&p0) = rem.first() else {
        return 0;
    };
    let p_off = bytes.len() - rem.len();
    for info in &CMDMODS {
        if info.name[0] > p0 {
            break;
        }
        let j = rem
            .iter()
            .zip(info.name)
            .take_while(|(a, b)| a == b)
            .count();
        if j >= info.minlen
            && !rem.get(j).is_some_and(u8::is_ascii_alphabetic)
            && (p_off == 0 || info.has_count)
        {
            return (j + p_off) as i32;
        }
    }
    0
}

pub fn cmd_exists(name: &[u8]) -> i32 {
    let name_bytes = crate::memory::bytes_until_nul(name);
    for info in &CMDMODS {
        if info.name.starts_with(name_bytes) && name_bytes.len() >= info.minlen {
            return if name_bytes.len() == info.name.len() {
                2
            } else {
                1
            };
        }
    }

    let mut ea: Exarg = Exarg::new();
    let name_slice = crate::option_vars::RcSlice::from_bytes(name_bytes);
    ea.cmd = if matches!(name_bytes.first(), Some(&b'2' | &b'3')) {
        name_slice.wrapping_add(1)
    } else {
        name_slice
    };
    ea.cmdidx = Cmdidx::CmdAppend;
    ea.flags = 0;
    let mut full = false;
    let p = find_ex_command(&mut ea, Some(&mut full));
    if p.is_null() {
        return 3;
    }
    if name_bytes.first().is_some_and(u8::is_ascii_digit) && ea.cmdidx != Cmdidx::CmdMatch {
        return 0;
    }
    if !crate::charset::skipwhite_slice(p.as_bytes()).is_empty() {
        return 0;
    }
    if ea.cmdidx == Cmdidx::CmdSize {
        0
    } else if full {
        2
    } else {
        1
    }
}

pub fn f_fullcommand(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut name = crate::option_vars::RcSlice::from_cstr(&tv_get_string(&argvars[0]));

    rettv.value = crate::eval::typval::TvValue::NULL_STRING;

    while name.first_byte() == b':' {
        name = name.wrapping_add(1);
    }
    name = name.advance_to_slice(skip_range(name.as_bytes(), None));

    let mut ea: Exarg = Exarg::new();
    ea.cmd = if name.first_byte() == b'2' || name.first_byte() == b'3' {
        name.wrapping_add(1)
    } else {
        name
    };
    ea.cmdidx = Cmdidx::CmdAppend;
    ea.flags = 0;
    let p = find_ex_command(&mut ea, None);
    if p.is_null() || ea.cmdidx == Cmdidx::CmdSize {
        return;
    }

    let user_name = ea
        .cmdidx
        .is_user()
        .then(|| get_user_command_name(ea.useridx, ea.cmdidx))
        .flatten();
    crate::eval::typval::tv_set_string(
        rettv,
        if ea.cmdidx.is_user() {
            user_name.as_deref()
        } else {
            Some(CMDNAMES[ea.cmdidx as usize].cmd_name)
        },
    );
}

pub fn excmd_get_cmdidx(cmd_bytes: &[u8], len: usize) -> Cmdidx {
    let cmd_prefix = &cmd_bytes[..len.min(cmd_bytes.len())];
    if cmd_prefix == b"def" {
        return Cmdidx::CmdSize;
    }

    let mut idx = Cmdidx::CmdAppend;
    if !one_letter_cmd(cmd_bytes, &mut idx) {
        let mut i: i32 = 0;
        while i < Cmdidx::CmdSize as i32 {
            if CMDNAMES[i as usize]
                .cmd_name
                .to_bytes()
                .starts_with(cmd_prefix)
            {
                break;
            }
            i += 1;
        }
        idx = Cmdidx::from_raw(i);
    }
    idx
}

pub fn excmd_get_argt(idx: Cmdidx) -> u32 {
    CMDNAMES[idx as usize].cmd_argt
}

/// Skips the range at the start of command `cmd_in`, stopping at a NUL as
/// upstream does.
pub fn skip_range<'a>(cmd_in: &'a [u8], mut ctx: Option<&mut i32>) -> &'a [u8] {
    let at_end = |cmd: &[u8]| matches!(cmd.first(), None | Some(0));
    let mut cmd = cmd_in;
    while let Some(&b0) = cmd.first() {
        if !b" \t0123456789.$%'/?-+,;\\".contains(&b0) {
            break;
        }
        if b0 == b'\\' {
            let next = cmd.get(1).copied().unwrap_or(0);
            if matches!(next, b'?' | b'/' | b'&') {
                cmd = &cmd[1..];
            } else {
                break;
            }
        } else if b0 == b'\'' {
            cmd = &cmd[1..];
            if at_end(cmd)
                && let Some(ref mut ctx) = ctx
            {
                **ctx = EXPAND_NOTHING;
            }
        } else if b0 == b'/' || b0 == b'?' {
            let rem = skip_regexp(
                &cmd[1..],
                i32::from(b0),
                i32::from(opt_vars().p_magic.get()),
            );
            cmd = &cmd[crate::memory::offset_in(cmd, rem).unwrap_or(cmd.len())..];
            if at_end(cmd)
                && let Some(ref mut ctx) = ctx
            {
                **ctx = EXPAND_NOTHING;
            }
        }
        if !at_end(cmd) {
            cmd = &cmd[1..];
        }
    }

    cmd = skip_colon_white(cmd, false);

    if cmd.first() == Some(&b'*') {
        cmd = crate::charset::skipwhite_slice(&cmd[1..]);
    }

    cmd
}

fn addr_error(addr_type: CmdAddr) -> &'static std::ffi::CStr {
    if addr_type == ADDR_NONE {
        gettext(E_NORANGE)
    } else {
        gettext(E_INVRANGE)
    }
}

pub fn get_address(
    mut eap: Option<&mut Exarg>,
    cmd_opt: &mut Option<&[u8]>,
    addr_type: CmdAddr,
    skip: bool,
    silent: bool,
    to_other_file: i32,
    address_count: i32,
    errormsg: &mut Option<std::borrow::Cow<'static, std::ffi::CStr>>,
) -> Linenr {
    let orig_opt = *cmd_opt;
    let mut cmd_cur: Option<&[u8]> = orig_opt.map(crate::charset::skipwhite_slice);
    let mut lnum: Linenr = MAXLNUM;

    'error: {
        loop {
            let cmd = cmd_cur.unwrap_or(b"");
            let cmd_b0 = cmd.first().copied().unwrap_or(0);
            match cmd_b0 {
                b'.' => {
                    cmd_cur = cmd_cur.map(|c| &c[1..]);
                    match addr_type {
                        ADDR_LINES | ADDR_OTHER => lnum = curwin().w_cursor.get().lnum,
                        ADDR_WINDOWS => lnum = current_win_nr(Some(&curwin()), None),
                        ADDR_ARGUMENTS => lnum = curwin().w_arg_idx.get() + 1,
                        ADDR_LOADED_BUFFERS | ADDR_BUFFERS => lnum = curbuf().b_fnum.get(),
                        ADDR_TABS => lnum = current_tab_nr(Some(&curtab())),
                        ADDR_NONE | ADDR_TABS_RELATIVE | ADDR_UNSIGNED => {
                            *errormsg = Some(std::borrow::Cow::Borrowed(addr_error(addr_type)));
                            cmd_cur = None;
                            break 'error;
                        }
                        ADDR_QUICKFIX => {
                            lnum = qf_get_cur_idx(eap.as_deref_mut().unwrap()) as Linenr
                        }
                        ADDR_QUICKFIX_VALID => {
                            lnum = qf_get_cur_valid_idx(eap.as_deref_mut().unwrap())
                        }
                    }
                }
                b'$' => {
                    cmd_cur = cmd_cur.map(|c| &c[1..]);
                    match addr_type {
                        ADDR_LINES | ADDR_OTHER => lnum = curbuf().b_ml.ml_line_count.get(),
                        ADDR_WINDOWS => lnum = current_win_nr(None, eap.as_deref()),
                        ADDR_ARGUMENTS => lnum = argcount(),
                        ADDR_LOADED_BUFFERS => {
                            let mut buf = workspace_state().lastbuf.get();
                            while buf.b_ml.ml_mfp.borrow().is_none() {
                                if buf.b_prev.get().is_null() {
                                    break;
                                }

                                buf = buf.b_prev.get();
                            }

                            lnum = buf.b_fnum.get();
                        }
                        ADDR_BUFFERS => lnum = workspace_state().lastbuf.get().b_fnum.get(),
                        ADDR_TABS => lnum = current_tab_nr(None),
                        ADDR_NONE | ADDR_TABS_RELATIVE | ADDR_UNSIGNED => {
                            *errormsg = Some(std::borrow::Cow::Borrowed(addr_error(addr_type)));
                            cmd_cur = None;
                            break 'error;
                        }
                        ADDR_QUICKFIX => {
                            lnum = qf_get_size(eap.as_deref_mut().unwrap()) as Linenr;

                            if lnum == 0 {
                                lnum = 1;
                            }
                        }
                        ADDR_QUICKFIX_VALID => {
                            lnum = qf_get_valid_size(eap.as_deref_mut().unwrap()) as Linenr;

                            if lnum == 0 {
                                lnum = 1;
                            }
                        }
                    }
                }
                b'\'' => {
                    let after_quote = &cmd[1..];
                    if after_quote.is_empty() {
                        cmd_cur = None;
                        break 'error;
                    }
                    if addr_type != ADDR_LINES {
                        *errormsg = Some(std::borrow::Cow::Borrowed(addr_error(addr_type)));
                        cmd_cur = None;
                        break 'error;
                    }
                    if skip {
                        cmd_cur = Some(&after_quote[1..]);
                    } else {
                        let flag = if to_other_file != 0 && after_quote.len() == 1 {
                            K_MARK_ALL
                        } else {
                            K_MARK_BUF_LOCAL
                        };
                        let fm =
                            mark_get(&curbuf(), &curwin(), None, flag, i32::from(after_quote[0]));
                        cmd_cur = Some(&after_quote[1..]);
                        if fm.as_ref().is_some_and(|f| f.fnum != curbuf().b_fnum.get()) {
                            mark_move_to(fm.as_ref(), 0);
                            lnum = curwin().w_cursor.get().lnum;
                        } else {
                            if !mark_check(fm.as_ref(), errormsg) {
                                cmd_cur = None;
                                break 'error;
                            }
                            lnum = fm.unwrap().mark.lnum;
                        }
                    }
                }
                b'/' | b'?' => {
                    let c = i32::from(cmd_b0);
                    let after_delim = &cmd[1..];
                    if addr_type != ADDR_LINES {
                        *errormsg = Some(std::borrow::Cow::Borrowed(addr_error(addr_type)));
                        cmd_cur = None;
                        break 'error;
                    }
                    if skip {
                        let rem = skip_regexp(after_delim, c, i32::from(opt_vars().p_magic.get()));
                        let mut skipped = &after_delim[after_delim.len() - rem.len()..];
                        if skipped.first().copied().map(i32::from) == Some(c) {
                            skipped = &skipped[1..];
                        }
                        cmd_cur = Some(skipped);
                    } else {
                        let pos = curwin().w_cursor.get();
                        if lnum > 0 && lnum != MAXLNUM {
                            curwin()
                                .w_cursor
                                .set_lnum(lnum.min(curbuf().b_ml.ml_line_count.get()));
                        }
                        curwin().w_cursor.set_col(
                            if c == b'/' as i32 && curwin().w_cursor.get().lnum > 0 {
                                MAXCOL
                            } else {
                                0
                            },
                        );
                        search_state().search_global.cmdlen.set(0);
                        let search_flags = if silent {
                            SEARCH_KEEP
                        } else {
                            SEARCH_HIS | SEARCH_MSG
                        };
                        if do_search(
                            None,
                            c,
                            c,
                            Some(after_delim),
                            after_delim.len(),
                            1,
                            search_flags,
                            opt_vars().p_magic.get(),
                            None,
                        ) == 0
                        {
                            curwin().w_cursor.set(pos);
                            cmd_cur = None;
                            break 'error;
                        }
                        lnum = curwin().w_cursor.get().lnum;
                        curwin().w_cursor.set(pos);
                        let step = (search_state().search_global.cmdlen.get() as usize)
                            .min(after_delim.len());
                        cmd_cur = Some(&after_delim[step..]);
                    }
                }
                b'\\' => {
                    let after_bsl = &cmd[1..];
                    if addr_type != ADDR_LINES {
                        *errormsg = Some(std::borrow::Cow::Borrowed(addr_error(addr_type)));
                        cmd_cur = None;
                        break 'error;
                    }
                    let b_next = after_bsl.first().copied().unwrap_or(0);
                    let pat_use = if b_next == b'&' {
                        RE_SUBST
                    } else if b_next == b'?' || b_next == b'/' {
                        RE_SEARCH
                    } else {
                        *errormsg = Some(std::borrow::Cow::Borrowed(gettext(E_BACKSLASH)));
                        cmd_cur = None;
                        break 'error;
                    };
                    if !skip {
                        let mut pos = CursorPos {
                            lnum: if lnum != MAXLNUM {
                                lnum
                            } else {
                                curwin().w_cursor.get().lnum
                            },
                            col: if b_next != b'?' { MAXCOL } else { 0 },
                            coladd: 0,
                        };
                        if searchit(
                            Some(&curwin()),
                            &curbuf(),
                            &mut pos,
                            None,
                            if b_next == b'?' { BACKWARD } else { FORWARD },
                            b"",
                            0,
                            1,
                            SEARCH_MSG,
                            pat_use,
                            opt_vars().p_magic.get(),
                            None,
                        ) != 0
                        {
                            lnum = pos.lnum;
                        } else {
                            cmd_cur = None;
                            break 'error;
                        }
                    }
                    cmd_cur = Some(&after_bsl[1..]);
                }
                _ => {
                    if ascii_isdigit(cmd_b0) {
                        let mut rem = cmd;
                        lnum = getdigits(&mut rem, false, 0) as Linenr;
                        cmd_cur = Some(rem);
                    }
                }
            }

            loop {
                cmd_cur = cmd_cur.map(crate::charset::skipwhite_slice);
                let cur = cmd_cur.unwrap_or(b"");
                let cur_b0 = cur.first().copied().unwrap_or(0);
                if cur_b0 != b'-' && cur_b0 != b'+' && !ascii_isdigit(cur_b0) {
                    break;
                }

                if lnum == MAXLNUM {
                    match addr_type {
                        ADDR_LINES | ADDR_OTHER => lnum = curwin().w_cursor.get().lnum,
                        ADDR_WINDOWS => lnum = current_win_nr(Some(&curwin()), None),
                        ADDR_ARGUMENTS => lnum = curwin().w_arg_idx.get() + 1,
                        ADDR_LOADED_BUFFERS | ADDR_BUFFERS => lnum = curbuf().b_fnum.get(),
                        ADDR_TABS => lnum = current_tab_nr(Some(&curtab())),
                        ADDR_TABS_RELATIVE => lnum = 1,
                        ADDR_QUICKFIX => {
                            lnum = qf_get_cur_idx(eap.as_deref_mut().unwrap()) as Linenr
                        }
                        ADDR_QUICKFIX_VALID => {
                            lnum = qf_get_cur_valid_idx(eap.as_deref_mut().unwrap())
                        }
                        _ => lnum = 0,
                    }
                }

                let op = if ascii_isdigit(cur_b0) {
                    b'+' as i32
                } else {
                    let ch = i32::from(cur_b0);
                    cmd_cur = Some(&cur[1..]);
                    ch
                };
                let cur_after_op = cmd_cur.unwrap_or(b"");
                let n = if !cur_after_op.first().copied().is_some_and(ascii_isdigit) {
                    1
                } else {
                    let mut rem = cur_after_op;
                    let parsed = getdigits_int32(&mut rem, false, MAXLNUM);
                    cmd_cur = Some(rem);
                    if parsed == MAXLNUM {
                        *errormsg = Some(std::borrow::Cow::Borrowed(gettext(
                            E_LINE_NUMBER_OUT_OF_RANGE,
                        )));
                        cmd_cur = None;
                        break 'error;
                    }
                    parsed
                };

                if addr_type == ADDR_TABS_RELATIVE {
                    *errormsg = Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
                    cmd_cur = None;
                    break 'error;
                } else if addr_type == ADDR_LOADED_BUFFERS || addr_type == ADDR_BUFFERS {
                    lnum = compute_buffer_local_count(
                        addr_type,
                        lnum,
                        if op == b'-' as i32 { -n } else { n },
                    );
                } else {
                    if addr_type == ADDR_LINES
                        && (op == b'-' as i32 || op == b'+' as i32)
                        && address_count >= 2
                    {
                        has_folding(&curwin(), lnum, None, Some(&mut lnum));
                    }
                    if op == b'-' as i32 {
                        lnum -= n;
                    } else {
                        if lnum >= 0 && n >= i32::MAX - lnum {
                            *errormsg = Some(std::borrow::Cow::Borrowed(gettext(
                                E_LINE_NUMBER_OUT_OF_RANGE,
                            )));
                            cmd_cur = None;
                            break 'error;
                        }
                        lnum += n;
                    }
                }
            }

            let cur_b0 = cmd_cur.and_then(|c| c.first().copied()).unwrap_or(0);
            if cur_b0 != b'/' && cur_b0 != b'?' {
                break;
            }
        }
    }

    *cmd_opt = match (orig_opt, cmd_cur) {
        (Some(orig), Some(cur)) => {
            let off = orig.len().saturating_sub(cur.len());
            Some(&orig[off..])
        }
        _ => None,
    };

    lnum
}

fn get_flags(eap: &mut Exarg) {
    while crate::strings::vim_haschr(c"lp#", i32::from(eap.arg.first_byte())) {
        if eap.arg.first_byte() == b'l' {
            eap.flags |= EXFLAG_LIST;
        } else if eap.arg.first_byte() == b'p' {
            eap.flags |= EXFLAG_PRINT;
        } else {
            eap.flags |= EXFLAG_NR;
        }
        eap.arg = eap.arg.wrapping_add(1).skipwhite();
    }
}

pub fn ex_ni(eap: &mut Exarg) {
    if !eap.skip {
        eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(
            c"E319: The command is not available in this version",
        )));
    }
}

fn ex_script_ni(eap: &mut Exarg) {
    if !eap.skip {
        ex_ni(eap);
    } else {
        let mut len: usize = 0;
        let _ = script_get(eap, &mut len);
    }
}

pub fn invalid_range(eap: &mut Exarg) -> Option<std::borrow::Cow<'static, std::ffi::CStr>> {
    if eap.line1 < 0 || eap.line2 < 0 || eap.line1 > eap.line2 {
        return Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
    }

    if (eap.argt & EX_RANGE) != 0 {
        let addr_type = eap.addr_type;
        match addr_type {
            ADDR_LINES => {
                let extra = Linenr::from(
                    eap.cmdidx == Cmdidx::CmdDiffget || eap.cmdidx == Cmdidx::CmdDiffput,
                );
                if eap.line2 > curbuf().b_ml.ml_line_count.get() + extra {
                    return Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
                }
            }
            ADDR_ARGUMENTS => {
                let ac = argcount();
                if eap.line2 > ac + i32::from(ac == 0) {
                    return Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
                }
            }
            ADDR_BUFFERS => {
                if eap.line1 < 1 || eap.line2 > get_highest_fnum() {
                    return Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
                }
            }
            ADDR_LOADED_BUFFERS => {
                let Some(first_loaded) =
                    for_all_buffers_ptr().find(|b| b.b_ml.ml_mfp.borrow().is_some())
                else {
                    return Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
                };
                if eap.line1 < first_loaded.b_fnum.get() {
                    return Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
                }
                let Some(last_loaded) =
                    for_all_buffers_rev_ptr().find(|b| b.b_ml.ml_mfp.borrow().is_some())
                else {
                    return Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
                };
                if eap.line2 > last_loaded.b_fnum.get() {
                    return Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
                }
            }
            ADDR_WINDOWS => {
                if eap.line2 > current_win_nr(None, Some(&*eap)) {
                    return Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
                }
            }
            ADDR_TABS => {
                if eap.line2 > current_tab_nr(None) {
                    return Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
                }
            }
            ADDR_TABS_RELATIVE | ADDR_OTHER => {}
            ADDR_QUICKFIX => {
                if eap.line2 <= 0 {
                    if eap.addr_count == 0 {
                        return Some(std::borrow::Cow::Borrowed(gettext(E_NO_ERRORS)));
                    }
                    return Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
                }
            }
            ADDR_QUICKFIX_VALID
                if (eap.line2 != 1 && (eap.line2 as usize) > qf_get_valid_size(&mut *eap))
                    || eap.line2 < 0 =>
            {
                return Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
            }
            _ => {}
        }
    }
    None
}

fn correct_range(eap: &mut Exarg) {
    if (eap.argt & EX_ZEROR) == 0 {
        if eap.line1 == 0 {
            eap.line1 = 1;
        }
        if eap.line2 == 0 {
            eap.line2 = 1;
        }
    }
}

fn skip_grep_pat(eap: &Exarg) -> usize {
    if !eap.arg.is_empty()
        && (eap.cmdidx == Cmdidx::CmdVimgrep
            || eap.cmdidx == Cmdidx::CmdLvimgrep
            || eap.cmdidx == Cmdidx::CmdVimgrepadd
            || eap.cmdidx == Cmdidx::CmdLvimgrepadd
            || (!eap.cmdidx.is_user() && grep_internal(eap.cmdidx) != 0))
    {
        let arg_cstr = eap.arg.as_cstr();
        if let Some(after) = skip_vimgrep_pat(arg_cstr, None, None) {
            return (after.as_ptr() as usize) - (arg_cstr.as_ptr() as usize);
        }
    }
    0
}

pub fn replace_makeprg(
    eap: &mut Exarg,
    mut arg: crate::option_vars::RcSlice,
) -> crate::option_vars::RcSlice {
    let isgrep = eap.cmdidx == Cmdidx::CmdGrep
        || eap.cmdidx == Cmdidx::CmdLgrep
        || eap.cmdidx == Cmdidx::CmdGrepadd
        || eap.cmdidx == Cmdidx::CmdLgrepadd;

    if (eap.cmdidx == Cmdidx::CmdMake || eap.cmdidx == Cmdidx::CmdLmake || isgrep)
        && !(!eap.cmdidx.is_user() && grep_internal(eap.cmdidx) != 0)
    {
        let prog_owned = if isgrep {
            if curbuf().b_p_gp.is_empty() {
                opt_vars().p_gp.to_owned()
            } else {
                curbuf().b_p_gp.to_owned()
            }
        } else if curbuf().b_p_mp.is_empty() {
            opt_vars().p_mp.to_owned()
        } else {
            curbuf().b_p_mp.to_owned()
        };
        let prog_b = prog_owned.as_bytes();

        arg = arg.skipwhite();

        let arg_b = arg.as_bytes();
        let new_buf: Vec<u8> = if let Some(rep) = strrep(prog_b, b"$*", arg_b) {
            rep.into_bytes_with_nul()
        } else {
            let mut combined = Vec::with_capacity(prog_b.len() + 1 + arg_b.len() + 1);
            combined.extend_from_slice(prog_b);
            combined.push(b' ');
            combined.extend_from_slice(arg_b);
            combined.push(0);
            combined
        };

        msg_make(arg.as_cstr());

        eap.set_cmdline_vec(new_buf);
        arg = eap.cmdline_ptr();
    }
    arg
}

/// The offset of the first place in `arg` where `expand_filename` may find a
/// special string: `%`, `#`, `<`, or a `` `=expr` `` to skip.
fn find_cmdline_special(arg: &[u8]) -> Option<usize> {
    arg.iter().enumerate().find_map(|(i, &b)| match b {
        b'%' | b'#' | b'<' => Some(i),
        b'`' if arg.get(i + 1) == Some(&b'=') => Some(i),
        _ => None,
    })
}

pub fn expand_filename(
    eap: &mut Exarg,
    errormsgp: &mut Option<std::borrow::Cow<'static, std::ffi::CStr>>,
) -> bool {
    let mut arg_off = skip_grep_pat(eap);
    let mut has_wildcards = path_has_wildcard(eap.arg.wrapping_add(arg_off).as_bytes(), true);

    loop {
        let arg = eap.arg.as_bytes();
        let Some(special) = arg.get(arg_off..).and_then(find_cmdline_special) else {
            break;
        };
        arg_off += special;
        if arg[arg_off] == b'`' {
            // Skip over `=expr`, wildcards in it are not expanded.
            let mut p_bytes = &arg[arg_off + 2..];
            skip_expr(&mut p_bytes, None);
            arg_off = arg.len() - p_bytes.len();
            if p_bytes.first() == Some(&b'`') {
                arg_off += 1;
            }
            continue;
        }

        let mut srclen: usize = 0;
        let mut escaped = false;
        let mut do_ecmd_lnum = eap.do_ecmd_lnum;
        let repl_owned = eap.with_arg_cstr_buf_mut(|arg_mut| {
            eval_vars(
                arg_mut,
                arg_off,
                &mut srclen,
                Some(&mut do_ecmd_lnum),
                errormsgp,
                Some(&mut escaped),
                true,
            )
        });
        eap.do_ecmd_lnum = do_ecmd_lnum;
        if errormsgp.is_some() {
            return false;
        }
        let Some(mut repl_cstr) = repl_owned else {
            arg_off += srclen;
            continue;
        };

        if crate::strings::vim_haschr(&(repl_cstr), b'$' as i32)
            || crate::strings::vim_haschr(&(repl_cstr), b'~' as i32)
        {
            repl_cstr = expand_env_save(&repl_cstr);
        }

        if !eap.usefilter
            && !escaped
            && eap.cmdidx != Cmdidx::CmdBang
            && eap.cmdidx != Cmdidx::CmdGrep
            && eap.cmdidx != Cmdidx::CmdGrepadd
            && eap.cmdidx != Cmdidx::CmdLgrep
            && eap.cmdidx != Cmdidx::CmdLgrepadd
            && eap.cmdidx != Cmdidx::CmdLmake
            && eap.cmdidx != Cmdidx::CmdMake
            && eap.cmdidx != Cmdidx::CmdTerminal
            && (eap.argt & EX_NOSPC) == 0
        {
            #[cfg(windows)]
            let esc_chars = c" \t\"|";
            #[cfg(not(windows))]
            let esc_chars = ESCAPE_CHARS;

            for &b in repl_cstr.as_bytes() {
                if crate::strings::vim_haschr(esc_chars, i32::from(b)) {
                    repl_cstr = vim_strsave_escaped(repl_cstr.as_bytes(), esc_chars.to_bytes());
                    break;
                }
            }
        }

        if (eap.usefilter || eap.cmdidx == Cmdidx::CmdBang || eap.cmdidx == Cmdidx::CmdTerminal)
            && repl_cstr.as_bytes().contains(&b'!')
        {
            repl_cstr = vim_strsave_escaped(repl_cstr.as_bytes(), b"!");
        }

        arg_off = repl_cmdline(eap, arg_off, srclen, repl_cstr.as_bytes());
    }

    if (eap.argt & EX_NOSPC) != 0 && !eap.usefilter {
        if has_wildcards
            && (crate::strings::vim_haschr(eap.arg.as_cstr(), b'$' as i32)
                || crate::strings::vim_haschr(eap.arg.as_cstr(), b'~' as i32))
        {
            #[cfg(windows)]
            let esc_wildcards = c" \t*?[";
            #[cfg(not(windows))]
            let esc_wildcards = c" \t*?[{";
            let mut name_buff = [0u8; crate::os::fs::MAXPATHL];
            expand_env_esc(
                eap.arg.as_cstr(),
                &mut name_buff,
                Some(esc_wildcards),
                true,
                None,
            );
            let expanded = crate::memory::bytes_until_nul(&name_buff);
            has_wildcards = path_has_wildcard(expanded, true);
            repl_cmdline(eap, 0, eap.arg.len(), expanded);
        }

        #[cfg(unix)]
        if !has_wildcards {
            eap.with_arg_cstr_buf_mut(backslash_halve);
        }
        #[cfg(not(unix))]
        {
            eap.with_arg_cstr_buf_mut(backslash_halve);
        }

        if has_wildcards {
            let mut xpc: ExpandCtx = ExpandCtx::new();
            let mut options = WILD_LIST_NOTFOUND | WILD_NOERROR | WILD_ADD_SLASH;

            xpc.xp_context = EXPAND_FILES;
            if opt_vars().p_wic.get() {
                options += WILD_ICASE;
            }
            let Some(expanded) = expand_one(
                &mut xpc,
                eap.arg.as_opt_cstr(),
                None,
                options,
                WILD_EXPAND_FREE,
            ) else {
                return false;
            };
            repl_cmdline(eap, 0, eap.arg.len(), expanded.as_bytes());
        } else {
            eap.with_arg_mut_bytes(to_slash);
        }
    }
    true
}

fn repl_cmdline(eap: &mut Exarg, arg_off: usize, srclen: usize, repl: &[u8]) -> usize {
    let repl_bytes = crate::memory::bytes_until_nul(repl);
    let old_cmdline = eap.cmdline_ptr();
    let cmd_off = eap.cmd.offset();
    let eap_arg_off = eap.arg.offset();
    let offset = eap_arg_off + arg_off;
    let src = eap.arg.wrapping_add(arg_off);
    let len = repl_bytes.len();
    let tail_slice = src.wrapping_add(srclen);
    let tail = tail_slice.as_bytes();
    let tail_len = tail.len();
    let nextcmd_bytes = eap.nextcmd.as_bytes();
    let nextcmd_len = nextcmd_bytes.len();
    let has_nextcmd = !eap.nextcmd.is_null();
    let total = offset + tail_len + len + 3 + nextcmd_len;
    let mut new_buf: Vec<u8> = vec![0; total];
    let mut i = offset;
    new_buf[..i].copy_from_slice(old_cmdline.slice(i));
    new_buf[i..(i + len)].copy_from_slice(repl_bytes);
    i += len;
    new_buf[i..(i + tail_len)].copy_from_slice(tail);
    new_buf[i + tail_len] = 0;
    let nextcmd_off = if has_nextcmd {
        let nc_off = i + tail_len + 1;
        new_buf[nc_off..(nc_off + nextcmd_len)].copy_from_slice(nextcmd_bytes);
        new_buf[nc_off + nextcmd_len] = 0;
        Some(nc_off)
    } else {
        None
    };
    let arg_offs: Vec<usize> = eap.args.iter().map(|a| a.offset()).collect();
    eap.set_cmdline_vec(new_buf);
    let new_cmdline = eap.cmdline_ptr();
    if let Some(nc_off) = nextcmd_off {
        eap.nextcmd = crate::option_vars::RcSlice::from_bytes(&eap.cmdline_buf[nc_off..]);
    }
    eap.cmd = new_cmdline.wrapping_add(cmd_off);
    eap.arg = new_cmdline.wrapping_add(eap_arg_off);

    for (arg_j, arg_off_j) in eap.args.iter_mut().zip(arg_offs) {
        if offset >= arg_off_j {
            *arg_j = new_cmdline.wrapping_add(arg_off_j);
        } else {
            *arg_j = new_cmdline.wrapping_add(arg_off_j.wrapping_add(len).wrapping_sub(srclen));
        }
    }

    arg_off + len
}

pub fn separate_nextcmd(eap: &mut Exarg) {
    let mut idx = skip_grep_pat(eap);
    let arg_off_in_cmdline = if !eap.cmdline_buf.is_empty() {
        Some(eap.arg.offset())
    } else {
        None
    };
    let cmdidx = eap.cmdidx;
    let argt = eap.argt;
    let has_cpo_bar = crate::strings::vim_haschr(&opt_vars().p_cpo.as_cstr(), K_CPO_BAR);
    let mut nextcmd = crate::option_vars::RcSlice::NULL;

    eap.with_arg_cstr_buf_mut(|buf| {
        let mut len = crate::memory::bytes_until_nul(buf).len();
        while idx < len {
            let b0 = buf[idx];
            if b0 == CTRL_V_CONST as u8 {
                if (argt & (EX_CTRLV | EX_XFILE)) != 0 {
                    idx += 1;
                } else {
                    buf.copy_within(idx + 1..=len, idx);
                    len -= 1;
                }
                if idx >= len {
                    break;
                }
            } else if b0 == b'`' && buf.get(idx + 1) == Some(&b'=') && (argt & EX_XFILE) != 0 {
                idx += 2;
                let mut p_slice = &buf[idx..len];
                let start_len = p_slice.len();
                skip_expr(&mut p_slice, None);
                idx += start_len - p_slice.len();
                if idx >= len {
                    break;
                }
            } else if (b0 == b'"'
                && (argt & EX_NOTRLCOM) == 0
                && (cmdidx != Cmdidx::CmdAt || idx != 0)
                && (cmdidx != Cmdidx::CmdRedir || idx != 1 || buf[idx - 1] != b'@'))
                || (b0 == b'|'
                    && cmdidx != Cmdidx::CmdAppend
                    && cmdidx != Cmdidx::CmdChange
                    && cmdidx != Cmdidx::CmdInsert)
                || b0 == b'\n'
            {
                if (!has_cpo_bar || (argt & EX_CTRLV) == 0) && idx > 0 && buf[idx - 1] == b'\\' {
                    buf.copy_within(idx..=len, idx - 1);
                    len -= 1;
                    idx -= 1;
                } else {
                    if let Some(nc) = check_nextcmd(&buf[idx..len]) {
                        nextcmd = crate::option_vars::RcSlice::from_bytes(nc);
                    }
                    buf[idx] = 0;
                    len = idx;
                    break;
                }
            }
            idx += crate::mbyte::utfc_slice2len(&buf[idx..len]).max(1);
        }

        if (argt & EX_NOTRLCOM) == 0 {
            del_trailing_spaces(&mut buf[..=len]);
        }
    });

    if !nextcmd.is_null() {
        eap.nextcmd = nextcmd;
    }
    if let Some(cmd_off) = arg_off_in_cmdline {
        let arg_bytes = eap.arg.as_cstr().to_bytes_with_nul();
        if cmd_off + arg_bytes.len() <= eap.cmdline_buf.len() {
            eap.cmdline_buf[cmd_off..cmd_off + arg_bytes.len()].copy_from_slice(arg_bytes);
        }
    }
}

pub fn getargcmd(eap: &mut Exarg) -> Option<std::ffi::CString> {
    if eap.arg.first_byte() != b'+' {
        return None;
    }
    eap.arg = eap.arg.wrapping_add(1);
    let command = if ascii_isspace(eap.arg.first_byte()) || eap.arg.is_empty() {
        Some(c"$".to_owned())
    } else {
        let (cmd_cstr, off) = eap.with_arg_cstr_buf_mut(|cmd_buf| {
            let off = skip_cmd_arg_mut(cmd_buf);
            (crate::memory::bytes_to_cstring(&cmd_buf[..off]), off)
        });
        eap.arg = eap.arg.wrapping_add(off);
        if !eap.arg.is_empty() {
            eap.arg = eap.arg.wrapping_add(1);
        }
        Some(cmd_cstr)
    };
    eap.arg = eap.arg.skipwhite();
    command
}

fn skip_cmd_arg_mut(buf: &mut [u8]) -> usize {
    let mut len = crate::memory::bytes_until_nul(buf).len();
    let mut idx = 0;
    while idx < len && !ascii_isspace(i32::from(buf[idx])) {
        if buf[idx] == b'\\' && idx + 1 < len {
            buf.copy_within(idx + 1..=len, idx);
            len -= 1;
        }
        if idx < len {
            idx += crate::mbyte::utfc_slice2len(&buf[idx..len]);
        }
    }
    idx
}

pub fn skip_cmd_arg(p: &[u8], _rembs: bool) -> &[u8] {
    let bytes = crate::memory::bytes_until_nul(p);
    let len = bytes.len();
    let mut idx = 0;
    while idx < len && !ascii_isspace(i32::from(bytes[idx])) {
        if bytes[idx] == b'\\' && idx + 1 < len {
            idx += 1;
        }
        if idx < len {
            idx += crate::mbyte::utfc_slice2len(&bytes[idx..len]);
        }
    }
    &bytes[idx..]
}

pub fn get_bad_opt(bytes: &[u8], eap: &mut Exarg) -> bool {
    let bytes = crate::memory::bytes_until_nul(bytes);
    if bytes.eq_ignore_ascii_case(b"keep") {
        eap.bad_char = BAD_KEEP;
    } else if bytes.eq_ignore_ascii_case(b"drop") {
        eap.bad_char = BAD_DROP;
    } else if bytes.len() == 1 && crate::mbyte::utfc_slice2len(bytes) == 1 {
        eap.bad_char = i32::from(bytes[0]);
    } else {
        return false;
    }
    true
}

fn get_bad_name(_xp: &mut ExpandCtx, idx: i32) -> Option<&'static CStr> {
    const P_BAD_VALUES: [&CStr; 3] = [c"?", c"keep", c"drop"];
    (idx >= 0)
        .then(|| P_BAD_VALUES.get(idx as usize).copied())
        .flatten()
}

pub fn getargopt(eap: &mut Exarg) -> bool {
    let mut arg = eap.arg.wrapping_add(2);

    if arg.as_bytes().starts_with(b"bin") || arg.as_bytes().starts_with(b"nobin") {
        if arg.first_byte() == b'n' {
            arg = arg.wrapping_add(2);
            eap.force_bin = Some(false);
        } else {
            eap.force_bin = Some(true);
        }
        if !checkforcmd(arg.as_bytes(), b"binary", 3)
            .inspect(|&n| arg = arg.wrapping_add(n))
            .is_some()
        {
            return false;
        }
        eap.arg = arg.skipwhite();
        return true;
    }

    if arg.as_bytes().starts_with(b"edit")
        && !arg.as_bytes().get(4).is_some_and(u8::is_ascii_alphabetic)
    {
        eap.read_edit = true;
        eap.arg = arg.wrapping_add(4).skipwhite();
        return true;
    }

    if arg.first_byte() == b'p' && !arg.as_bytes().get(1).is_some_and(u8::is_ascii_alphabetic) {
        eap.mkdir_p = true;
        eap.arg = arg.wrapping_add(1).skipwhite();
        return true;
    }

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum ArgOptKind {
        None,
        Ff,
        Enc,
        Bad,
    }
    let mut kind = ArgOptKind::None;
    if arg.as_bytes().starts_with(b"ff") {
        arg = arg.wrapping_add(2);
        kind = ArgOptKind::Ff;
    } else if arg.as_bytes().starts_with(b"fileformat") {
        arg = arg.wrapping_add(10);
        kind = ArgOptKind::Ff;
    } else if arg.as_bytes().starts_with(b"encoding") {
        arg = arg.wrapping_add(8);
        kind = ArgOptKind::Enc;
    } else if arg.as_bytes().starts_with(b"enc") {
        arg = arg.wrapping_add(3);
        kind = ArgOptKind::Enc;
    } else if arg.as_bytes().starts_with(b"bad") {
        arg = arg.wrapping_add(3);
        kind = ArgOptKind::Bad;
    }

    if kind == ArgOptKind::None || arg.first_byte() != b'=' {
        return false;
    }

    arg = arg.wrapping_add(1);
    let opt_off = arg.offset_from(&eap.cmd);
    let val_len = {
        let arg_bytes = arg.as_bytes();
        let after_bytes = skip_cmd_arg(arg_bytes, false);
        arg_bytes.len() - after_bytes.len()
    };
    let end_off = arg.offset_from(&eap.arg) + val_len;
    let next_arg_off = arg.wrapping_add(val_len).skipwhite().offset_from(&eap.arg);

    let ok = match kind {
        ArgOptKind::Ff => {
            let val_cstr = crate::memory::bytes_to_cstring(arg.slice(val_len));
            drop(arg);
            if !check_ff_value(&val_cstr) {
                false
            } else {
                eap.force_ff = i32::from(val_cstr.as_bytes().first().copied().unwrap_or(0));
                true
            }
        }
        ArgOptKind::Enc => {
            drop(arg);
            eap.force_enc = opt_off as i32;
            eap.set_cmd_subslice_lowercased_nul(opt_off, val_len);
            true
        }
        ArgOptKind::Bad => {
            let ok = get_bad_opt(arg.slice(val_len), eap);
            drop(arg);
            ok
        }
        ArgOptKind::None => unreachable!(),
    };
    if ok {
        eap.arg = eap.arg.wrapping_add(next_arg_off);
    } else {
        eap.set_arg_byte(end_off, 0);
    }
    ok
}

fn get_argopt_name(_xp: &mut ExpandCtx, idx: i32) -> Option<&'static CStr> {
    const P_OPT_VALUES: [&CStr; 7] = [
        c"fileformat=",
        c"encoding=",
        c"binary",
        c"nobinary",
        c"bad=",
        c"edit",
        c"p",
    ];
    (idx >= 0)
        .then(|| P_OPT_VALUES.get(idx as usize).copied())
        .flatten()
}

pub fn expand_argopt(
    pat: &CStr,
    xp: &mut ExpandCtx,
    rmp: &mut Regmatch,
    matches: &mut Vec<std::ffi::CString>,
) -> bool {
    let pat_off = xp.xp_pattern.offset_from(&xp.xp_line);
    if pat_off > 0 && xp.xp_line.byte_at(pat_off - 1) == b'=' {
        let mut cb: CompleteListItemGetter = None;
        let name_slice = xp.xp_line.slice(pat_off - 1);
        if name_slice.ends_with(b"ff") || name_slice.ends_with(b"fileformat") {
            cb = Some(get_fileformat_name);
        } else if name_slice.ends_with(b"enc") || name_slice.ends_with(b"encoding") {
            cb = Some(get_encoding_name);
        } else if name_slice.ends_with(b"bad") {
            cb = Some(get_bad_name);
        }

        if cb.is_some() {
            expand_generic(pat, xp, rmp, matches, cb, false);
            return true;
        }
        return false;
    }

    if xp.xp_pattern_len == 2 && xp.xp_pattern.as_bytes().starts_with(b"ff") {
        *matches = vec![c"fileformat=".to_owned()];
        return true;
    }

    expand_generic(pat, xp, rmp, matches, Some(get_argopt_name), false);
    true
}

fn get_tabpage_arg(eap: &mut Exarg) -> i32 {
    let mut tab_number: i32 = 0;
    let unaccept_arg0 = i32::from(eap.cmdidx != Cmdidx::CmdTabmove);
    let last_tab = current_tab_nr(None);

    'theend: {
        if !eap.arg.is_empty() {
            let mut p = eap.arg.clone();
            let mut relative: i32 = 0;

            if (p).first_byte() == b'-' {
                relative = -1;
                p = p.wrapping_add(1);
            } else if (p).first_byte() == b'+' {
                relative = 1;
                p = p.wrapping_add(1);
            }

            let p_save = p.clone();
            let step = {
                let p_bytes = p.as_bytes();
                let mut rem = p_bytes;
                tab_number = getdigits(&mut rem, false, i64::from(tab_number)) as i32;
                p_bytes.len() - rem.len()
            };
            p = p.wrapping_add(step);

            if relative == 0 {
                if (p).as_bytes() == b"$" {
                    tab_number = last_tab;
                } else if (p).as_bytes() == b"#" {
                    if valid_tabpage(workspace_state().lastused_tabpage.get().opt()) {
                        tab_number = tabpage_index(workspace_state().lastused_tabpage.get().opt());
                    } else {
                        eap.errmsg = Some(ex_errmsg(E_INVARGVAL, eap.arg.as_cstr()));
                        tab_number = 0;
                        break 'theend;
                    }
                } else if p.same_pos(&p_save)
                    || (p_save).first_byte() == b'-'
                    || !(p).is_empty()
                    || tab_number > last_tab
                {
                    eap.errmsg = Some(ex_errmsg(E_INVARG2, eap.arg.as_cstr()));
                    break 'theend;
                }
            } else {
                if (p_save).is_empty() {
                    tab_number = 1;
                } else if p.same_pos(&p_save)
                    || (p_save).first_byte() == b'-'
                    || !(p).is_empty()
                    || tab_number == 0
                {
                    eap.errmsg = Some(ex_errmsg(E_INVARG2, eap.arg.as_cstr()));
                    break 'theend;
                }
                tab_number =
                    tab_number * relative + tabpage_index(workspace_state().curtab.get().opt());
                if unaccept_arg0 == 0 && relative == -1 {
                    tab_number -= 1;
                }
            }
            if tab_number < unaccept_arg0 || tab_number > last_tab {
                eap.errmsg = Some(ex_errmsg(E_INVARG2, eap.arg.as_cstr()));
            }
        } else if eap.addr_count > 0 {
            if unaccept_arg0 != 0 && eap.line2 == 0 {
                eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
                tab_number = 0;
            } else {
                tab_number = eap.line2;
                if unaccept_arg0 == 0 {
                    let cmdline = eap.cmdline_ptr();
                    let mut cmd_off = eap.cmd.offset();
                    while {
                        cmd_off = cmd_off.saturating_sub(1);
                        let b = cmdline.byte_at(cmd_off);
                        cmd_off > 0 && (ascii_iswhite(b) || ascii_isdigit(b))
                    } {}
                    if cmdline.byte_at(cmd_off) == b'-' {
                        tab_number -= 1;
                        if tab_number < unaccept_arg0 {
                            eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
                        }
                    }
                }
            }
        } else if eap.cmdidx == Cmdidx::CmdTabnextVariant {
            tab_number = tabpage_index(workspace_state().curtab.get().opt()) + 1;
            if tab_number > last_tab {
                tab_number = 1;
            }
        } else if eap.cmdidx == Cmdidx::CmdTabmove {
            tab_number = last_tab;
        } else {
            tab_number = tabpage_index(workspace_state().curtab.get().opt());
        }
    }

    tab_number
}

fn ex_autocmd(eap: &mut Exarg) {
    if input_state().secure.get() != 0 {
        input_state().secure.set(2);
        eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(E_CURDIR)));
    } else if eap.cmdidx == Cmdidx::CmdAutocmd {
        let arg = eap.arg.to_cstring();
        do_autocmd(eap, &arg, eap.forceit);
    } else {
        do_augroup(eap.arg.as_cstr(), eap.forceit);
    }
}

fn ex_doautocmd(eap: &mut Exarg) {
    let mut arg = eap.arg.as_cstr();
    let call_do_modelines = check_nomodeline(&mut arg);
    let mut did_aucmd = false;

    do_doautocmd(arg, false, Some(&mut did_aucmd));
    if call_do_modelines && did_aucmd {
        do_modelines(0);
    }
}

fn ex_bunload(eap: &mut Exarg) {
    let cmd = if eap.cmdidx == Cmdidx::CmdBdelete {
        DOBUF_DEL
    } else if eap.cmdidx == Cmdidx::CmdBwipeout {
        DOBUF_WIPE
    } else {
        DOBUF_UNLOAD
    };
    eap.errmsg = do_bufdel(
        cmd,
        eap.arg.as_bytes(),
        eap.addr_count,
        eap.line1,
        eap.line2,
        eap.forceit,
    );
}

fn ex_buffer(eap: &mut Exarg) {
    do_exbuffer(eap);
}

fn do_exbuffer(eap: &mut Exarg) {
    if !eap.arg.is_empty() {
        eap.errmsg = Some(ex_errmsg(E_TRAILING_ARG, eap.arg.as_cstr()));
    } else {
        if eap.addr_count == 0 {
            goto_buffer(eap, DOBUF_CURRENT, FORWARD, 0);
        } else {
            goto_buffer(eap, DOBUF_FIRST, FORWARD, eap.line2);
        }
        if let Some(ref cmd) = eap.do_ecmd_cmd {
            do_cmdline_cmd(cmd.as_bytes());
        }
    }
}

fn ex_bmodified(eap: &mut Exarg) {
    goto_buffer(eap, DOBUF_MOD, FORWARD, eap.line2);
    if let Some(ref cmd) = eap.do_ecmd_cmd {
        do_cmdline_cmd(cmd.as_bytes());
    }
}

fn ex_bnext(eap: &mut Exarg) {
    goto_buffer(eap, DOBUF_CURRENT, FORWARD, eap.line2);
    if let Some(ref cmd) = eap.do_ecmd_cmd {
        do_cmdline_cmd(cmd.as_bytes());
    }
}

fn ex_bprevious(eap: &mut Exarg) {
    goto_buffer(eap, DOBUF_CURRENT, BACKWARD, eap.line2);
    if let Some(ref cmd) = eap.do_ecmd_cmd {
        do_cmdline_cmd(cmd.as_bytes());
    }
}

fn ex_brewind(eap: &mut Exarg) {
    goto_buffer(eap, DOBUF_FIRST, FORWARD, 0);
    if let Some(ref cmd) = eap.do_ecmd_cmd {
        do_cmdline_cmd(cmd.as_bytes());
    }
}

fn ex_blast(eap: &mut Exarg) {
    goto_buffer(eap, DOBUF_LAST, BACKWARD, 0);
    if let Some(ref cmd) = eap.do_ecmd_cmd {
        do_cmdline_cmd(cmd.as_bytes());
    }
}

pub fn ends_excmd<C: crate::charset::AsciiInt>(c: C) -> i32 {
    let ch = c.into_ascii_int();
    i32::from(ch == i32::from(NUL) || ch == b'|' as i32 || ch == b'"' as i32 || ch == b'\n' as i32)
}

pub fn find_nextcmd(p: &[u8]) -> Option<&[u8]> {
    let idx = p.iter().position(|&b| matches!(b, b'|' | b'\n' | 0))?;
    (p[idx] != 0).then(|| &p[idx + 1..])
}

pub fn check_nextcmd(p: &[u8]) -> Option<&[u8]> {
    let s = crate::charset::skipwhite_slice(p);
    if matches!(s.first(), Some(&b'|' | &b'\n')) {
        return Some(&s[1..]);
    }
    None
}

fn check_more(message: bool, forceit: bool) -> bool {
    let ac = argcount();
    let n = ac - curwin().w_arg_idx.get() - 1;

    if !forceit
        && only_one_window()
        && ac > 1
        && !workspace_state().arg_had_last.get()
        && n > 0
        && DOCMD_STATE.with(|s| s.quitmore.get()) == 0
    {
        if message {
            if (opt_vars().p_confirm.get() || (cmdline_state().cmod_flags() & CMOD_CONFIRM) != 0)
                && curbuf().fname_opt().is_some()
            {
                let mut buff = [0u8; DIALOG_MSG_SIZE];
                let _ = format_to_buf!(
                    &mut buff,
                    ngettext(
                        c"%d more file to edit.  Quit anyway?",
                        c"%d more files to edit.  Quit anyway?",
                        n as i64,
                    ),
                    n,
                );
                if vim_dialog_yesno(VIM_QUESTION, None, crate::memory::bytes_as_cstr(&buff), 1)
                    == VIM_YES
                {
                    return true;
                }
                return false;
            }
            let _ = semsg!(
                ngettext(
                    c"E173: %d more file to edit",
                    c"E173: %d more files to edit",
                    n as i64,
                ),
                n,
            );
            DOCMD_STATE.with(|s| s.quitmore.set(2));
        }
        return false;
    }
    true
}

pub fn get_command_name(xp: &mut ExpandCtx, idx: i32) -> Option<&CStr> {
    if idx >= Cmdidx::CmdSize as i32 {
        return expand_user_command_name(xp, idx);
    }
    (idx >= 0).then(|| CMDNAMES[idx as usize].cmd_name)
}

fn ex_colorscheme(eap: &mut Exarg) {
    if eap.arg.is_empty() {
        let p = {
            let _emsg_off = msg_state().suppress_emsg();
            eval_to_string(b"g:colors_name", false, false)
        };

        msg_ext_set_kind(c"list_cmd");
        if let Some(ref p) = p {
            let _ = msg(p, 0);
        } else {
            let _ = msg(c"default", 0);
        }
    } else if !load_colors(eap.arg.as_cstr()) {
        let _ = semsg!(gettext(c"E185: Cannot find color scheme '%s'"), eap.arg,);
    }
}

fn ex_highlight(eap: &mut Exarg) {
    if eap.arg.is_empty() && eap.cmd.as_bytes().get(2) == Some(&b'!') {
        let _ = msg(gettext(c"Greetings, Vim user!"), 0);
    }
    do_highlight(eap.arg.as_cstr(), eap.forceit, false);
}

pub fn not_exiting(save_exiting: bool) {
    exc_state().exiting.set(save_exiting);
    set_vim_var_string(VV_EXITREASON, None, -1);
}

pub fn before_quit_autocmds(wp_in: &WinInfoInfo, quit_all: bool, forceit: bool) -> bool {
    let wp = crate::globals::WinPtr::from(wp_in);
    if get_vim_var_str(VV_EXITREASON).is_empty() {
        set_vim_var_string(VV_EXITREASON, Some(c"quit"), 4);
    }

    apply_autocmds_win(
        EVENT_QUITPRE,
        None,
        None,
        false,
        wp.w_buffer.get().opt(),
        wp.opt(),
    );

    if !win_valid(wp.opt())
        || curbuf_locked()
        || (wp.buf().b_nwindows.get() == 1 && wp.buf().b_locked.get() > 0)
    {
        set_vim_var_string(VV_EXITREASON, None, -1);
        return true;
    }

    if quit_all || (check_more(false, forceit) && only_one_window()) {
        apply_autocmds(EVENT_EXITPRE, None, None, false, curbuf_opt().as_deref());
        if !win_valid(wp.opt())
            || curbuf_locked()
            || (curbuf().b_nwindows.get() == 1 && curbuf().b_locked.get() > 0)
        {
            set_vim_var_string(VV_EXITREASON, None, -1);
            return true;
        }
    }

    false
}
fn ex_quit(eap: &mut Exarg) {
    if text_locked() {
        text_locked_msg();
        return;
    }

    let mut wp: crate::globals::WinPtr;
    if eap.addr_count > 0 {
        let mut wnr = eap.line2;
        wp = workspace_state().firstwin.get();
        while !wp.borrow().w_next.get().is_null() {
            wnr -= 1;
            if wnr <= 0 {
                break;
            }
            wp = wp.borrow().w_next.get();
        }
    } else {
        wp = crate::globals::curwin();
    }

    if curbuf_locked() {
        return;
    }

    if before_quit_autocmds(wp.borrow(), false, eap.forceit) {
        return;
    }

    let save_exiting = exc_state().exiting.get();
    if check_more(false, eap.forceit) && only_one_window() {
        exc_state().exiting.set(true);
    }
    if (!buf_hide(&wp.borrow().buf())
        && check_changed(
            &wp.borrow().buf(),
            (if opt_vars().p_awa.get() { CCGD_AW } else { 0 })
                | (if eap.forceit { CCGD_FORCEIT } else { 0 })
                | CCGD_EXCMD,
        ))
        || !check_more(true, eap.forceit)
        || (only_one_window() && check_changed_any(eap.forceit, true))
    {
        not_exiting(save_exiting);
    } else {
        if only_one_window()
            && (workspace_state().firstwin.get() == workspace_state().lastwin.get()
                || eap.addr_count == 0)
        {
            getout(0);
        }
        not_exiting(save_exiting);
        let close_buf = !buf_hide(&wp.borrow().buf()) || eap.forceit;
        win_close(wp.borrow(), close_buf, eap.forceit);
    }
}

fn ex_cquit(eap: &mut Exarg) {
    let status = if eap.addr_count > 0 { eap.line2 } else { 1 };
    ui_call_error_exit(
        Integer::from(status),
        crate::api::private::validate::NvimString::new(),
    );
    getout(status);
}

pub fn before_quit_all(eap: &mut Exarg) -> bool {
    if text_locked() {
        text_locked_msg();
        return false;
    }
    !before_quit_autocmds(&curwin(), true, eap.forceit)
}

fn ex_quitall(eap: &mut Exarg) {
    if !before_quit_all(eap) {
        return;
    }
    let save_exiting = exc_state().exiting.get();
    exc_state().exiting.set(true);
    if eap.forceit || !check_changed_any(false, false) {
        getout(0);
    }
    not_exiting(save_exiting);
}

fn ex_exmode(_eap: &mut Exarg) {
    if cmdline_state().silent_mode.get() {
        return;
    }
    if input_state().ex_normal_busy.get() > 0 || cmdline_state().global_busy.get() != 0 {
        flush_buffers(FLUSH_TYPEAHEAD);
        return;
    }
    let mut args = [TypVal {
        v_lock: 0,
        value: crate::eval::typval::TvValue::Unknown,
    }];
    nlua_call_typval(c"vim._core.exmode", c"open", &mut args, None);
}

fn ex_restart(eap: &mut Exarg) {
    if !eap.forceit {
        let extra_d = tv_dict_alloc();
        tv_dict_add_str(
            &extra_d,
            c"quit_cmd",
            Some(eap.do_ecmd_cmd.as_deref().unwrap_or(c"")),
        );
        let mut extra_tv = TypVal {
            v_lock: 0,
            value: TvValue::Dict(extra_d),
        };
        let cmod = cmdline_state().snapshot_cmdmod();
        nlua_call_excmd(
            c"vim._core.server",
            c"ex_session_restart",
            eap,
            &cmod,
            Some(&mut extra_tv),
        );
        tv_clear(&mut extra_tv);
        return;
    }

    let mut startreason: &CStr = c"restart!";
    let quit_cmd_cstr: std::ffi::CString;
    let mut quit_cmd: &CStr = eap.do_ecmd_cmd.as_deref().unwrap_or(c"qall");
    let mut after_cmd: &CStr = eap.arg.as_cstr();

    if quit_cmd.to_bytes() == b":::" {
        startreason = c"restart";
        if eap.args.len() > 1 {
            let arglen1 = eap.arglens.as_slice()[1];
            quit_cmd_cstr = bytes_to_cstring(eap.args[1].slice(arglen1));
            quit_cmd = quit_cmd_cstr.as_c_str();
            after_cmd = if eap.args.len() > 2 {
                eap.args[2].as_cstr()
            } else {
                c""
            };
        } else {
            let _ = semsg!(E_RESTART_FAILED_CMD_NO_QUIT, quit_cmd);
            return;
        }
    }

    let mut err = error_init();
    let no_ui = ui_active() == 0;
    let exepath = get_vim_var_str(VV_PROGPATH);
    let l = get_vim_var_list(VV_ARGV);
    let argc = l.as_ref().map_or(0, |l| l.lv_len.get());

    let mut argv_vec = Vec::<std::ffi::CString>::with_capacity((argc as usize) + 2);
    let mut listen_arg: Option<std::ffi::CString> = None;

    let mut li = l.map_or(crate::eval::typval::ListitemId::NULL, |l| l.lv_first.get());
    while !li.is_null() {
        let arg = tv_get_string(&li.tv()).into_owned();
        let i = argv_vec.len();
        if i > 0 && (Some(arg.as_bytes()) == Some(b"--")) {
            break;
        }
        if i > 0 && (Some(arg.as_bytes()) == Some(b"-S")) {
            let next_li = li.li_next.get();
            if !next_li.is_null() {
                let next_tv = next_li.tv();
                let next_arg = tv_get_string(&next_tv);
                if next_arg.to_bytes().first().copied().unwrap_or(0) != b'-' {
                    drop(next_tv);
                    li = next_li;
                }
            }

            li = li.li_next.get();

            continue;
        }
        if i > 0 && (Some(arg.as_bytes()) == Some(b"-s")) {
            li = li.li_next.get();

            if !li.is_null() {
                li = li.li_next.get();
            }
            continue;
        }
        if i > 0 && (Some(arg.as_bytes()) == Some(b"--listen")) {
            let next_li = li.li_next.get();
            if let Some(next_li) = next_li.opt() {
                let next_tv = next_li.tv();
                let addr = tv_get_string(&next_tv);
                if addr
                    .to_bytes()
                    .iter()
                    .any(|b| matches!(b, b':' | b'/' | b'\\'))
                {
                    listen_arg = to_slash_save(Some(addr.to_bytes()));
                    #[cfg(windows)]
                    {
                        drop(next_tv);
                        li = next_li.li_next.get();
                        continue;
                    }
                }
            }
        }
        if i == 0
            || (!(Some(arg.as_bytes()) == Some(b"--embed"))
                && !(Some(arg.as_bytes()) == Some(b"--headless"))
                && !(Some(arg.as_bytes()) == Some(b"-")))
        {
            argv_vec.push(arg);
            if argv_vec.len() == 1 {
                argv_vec.push(c"--embed".to_owned());
                if no_ui {
                    argv_vec.push(c"--headless".to_owned());
                }
            }
        }

        li = li.li_next.get();
    }

    #[cfg(windows)]
    let server_stopped = {
        if listen_arg.is_none()
            && let Ok(rv) = nlua_exec(
                cstr_as_string(Some(
                    c"return require('vim._core.server').restart_canonical_addr",
                )),
                None,
                Array::new(),
                K_RET_OBJECT,
            )
        {
            if let Object::String(value) = &rv
                && value.size > 0
            {
                listen_arg = Some(value.to_cstring());
            }
            api_free_object(rv);
        }
        false
    };
    #[cfg(not(windows))]
    let server_stopped = if let Some(ref la) = listen_arg {
        server_stop(la, true)
    } else {
        false
    };

    let env = create_environment(None, false, false, false, None);
    tv_dict_add_str(&env, ENV_STARTREASON, Some(startreason));

    let on_stdout = CallbackReader::none();
    let mut on_err = CallbackReader::none();
    #[cfg(windows)]
    {
        on_err.fwd_err = false;
    }
    #[cfg(not(windows))]
    {
        on_err.fwd_err = true;
    }
    let on_exit = Callback::NONE;
    let mut exit_status: Varnumber = 0;

    let globaldir_owned = workspace_state().globaldir.get();
    let globaldir_opt = globaldir_owned.as_deref();
    let channel = channel_job_start(
        argv_vec,
        Some(&exepath),
        on_stdout,
        on_err,
        on_exit,
        false,
        true,
        true,
        true,
        K_CHANNEL_STDIN_PIPE_CONST,
        globaldir_opt,
        0,
        0,
        Some(env),
        &mut exit_status,
    );
    let Some(channel_ref) = channel else {
        let _ = emsg(c"cannot create a channel job");
        if server_stopped && server_start(listen_arg.as_deref()) != 0 {
            let _ = semsg!(
                c"couldn't resume listening on %s",
                listen_arg.as_deref().unwrap_or(c""),
            );
        }
        return;
    };
    let chan_id = channel_ref.id;
    'fail_2: {
        let mut detach_kv = [KeyValuePair {
            key: cstr_as_string(Some(c"detach")),
            value: boolean_obj(true),
        }];
        let detach_opts = Dict::from_slice(&mut detach_kv[..1]);
        let mut detach_items = [integer_obj(0), Object::Dict(detach_opts)];
        let detach_args = Array::from_slice(&mut detach_items[..2]);
        if let Err(e) = rpc_send_call(chan_id, c"nvim_chan_set", detach_args, -1) {
            err = e;
            break 'fail_2;
        }
        if !after_cmd.to_bytes().is_empty() {
            let mut autocmd_kv = [
                KeyValuePair {
                    key: cstr_as_string(Some(c"once")),
                    value: boolean_obj(true),
                },
                KeyValuePair {
                    key: cstr_as_string(Some(c"nested")),
                    value: boolean_obj(true),
                },
                KeyValuePair {
                    key: cstr_as_string(Some(c"command")),
                    value: cstr_as_obj(Some(after_cmd)),
                },
            ];
            let autocmd_opts = Dict::from_slice(&mut autocmd_kv[..3]);
            let mut autocmd_items = [cstr_as_obj(Some(c"UIEnter")), Object::Dict(autocmd_opts)];
            let autocmd_args = Array::from_slice(&mut autocmd_items[..2]);
            if let Err(e) = rpc_send_call(chan_id, c"nvim_create_autocmd", autocmd_args, -1) {
                err = e;
                break 'fail_2;
            }
        }

        let mut servername_items = [cstr_as_obj(Some(c"servername"))];
        let servername_args = Array::from_slice(&mut servername_items[..1]);
        let result = match rpc_send_call(chan_id, c"nvim_get_vvar", servername_args, -1) {
            Ok(r) => r,
            Err(e) => {
                err = e;
                break 'fail_2;
            }
        };
        let Some(address) = result.as_string().filter(|value| value.size > 0) else {
            let _ = emsg(c"restart failed: could not get listen address from new server");
            break 'fail_2;
        };
        let listen_addr = bytes_to_cstring(address.as_bytes());
        #[cfg(windows)]
        if let Some(ref la) = listen_arg {
            let mut handoff_items = [cstr_as_obj(Some(la)), integer_obj(ui_active() as Integer)];
            let handoff_params = Array::from_slice(&mut handoff_items[..2]);
            let mut lua_items = [
                cstr_as_obj(Some(
                    c"return require('vim._core.server').rebind_after_restart(...)",
                )),
                Object::Array(handoff_params),
            ];
            let lua_args = Array::from_slice(&mut lua_items[..2]);
            if let Err(e) = rpc_send_call(chan_id, c"nvim_exec_lua", lua_args, -1) {
                err = e;
                break 'fail_2;
            }
        }

        let reuse_addr = listen_arg
            .as_deref()
            .is_some_and(|la| la.to_bytes() == listen_addr.to_bytes());
        remote_ui_restart(cstr_as_string(Some(&*listen_addr)), reuse_addr);
        ui_flush();
        drop(listen_addr);

        set_vim_var_string(VV_EXITREASON, Some(startreason), -1);

        let mut quit_cmd_copy: Option<std::ffi::CString> = None;
        if (cmdline_state().cmod_flags() & CMOD_CONFIRM) != 0 {
            let mut bytes = Vec::from(&b"confirm "[..]);
            bytes.extend_from_slice(quit_cmd.to_bytes());
            let cstr = bytes_to_cstring(&bytes);
            quit_cmd_copy = Some(cstr);
            quit_cmd = quit_cmd_copy.as_deref().unwrap_or(c"");
        }
        if let Err(e) = nvim_command(cstr_as_string(Some(quit_cmd))) {
            let _ = emsg(e.msg_cstr().unwrap_or(c""));
        } else if !exc_state().exiting.get() {
            let _ = semsg!(E_RESTART_FAILED_CMD_NO_QUIT, quit_cmd);
        }
        drop(quit_cmd_copy);
    }

    set_vim_var_string(VV_EXITREASON, None, -1);
    if error_set(&err) {
        let _ = emsg(err.msg_cstr().unwrap_or(c""));
        err.clear();
    }
    #[cfg(not(windows))]
    {
        let mut chanclose_items = [cstr_as_obj(Some(c"chanclose(v:stderr)"))];
        let chanclose_args = Array::from_slice(&mut chanclose_items[..1]);
        let _ = rpc_send_call(chan_id, c"nvim_eval", chanclose_args, -1);
    }

    if let Some(chan) = crate::msgpack_rpc::channel::find_channel_opt(chan_id) {
        proc_stop(&chan.uv.proc_);
        if proc_wait(&chan.uv.proc_, -1, None) < 0 {
            let _ = crate::message::semsg!(
                c"killing new %s server failed",
                crate::branding::DISPLAY_NAME.as_bytes(),
            );
        }
    }

    if server_stopped && server_start(listen_arg.as_deref()) != 0 {
        let _ = semsg!(
            c"couldn't resume listening on %s",
            listen_arg.as_deref().unwrap_or(c""),
        );
    }
}

fn ex_close(eap: &mut Exarg) {
    if !text_locked() && !curbuf_locked() {
        let win = if eap.addr_count == 0 {
            curwin()
        } else {
            win_find_nr(eap.line2, Some(&curtab()))
                .unwrap_or_else(|| workspace_state().lastwin.get())
        };
        ex_win_close(eap.forceit, &win, None);
    }
}

fn ex_pclose(eap: &mut Exarg) {
    for win in for_all_windows_ptr() {
        if win.w_onebuf_opt.wo_pvw.get() {
            ex_win_close(eap.forceit, &win, None);
            break;
        }
    }
    win_float_close(K_WIN_PREVIEW);
}

pub fn ex_win_close(forceit: bool, win: &WinInfoInfo, tp_in: Option<&TabPageInfo>) {
    let tp = crate::globals::TabpagePtr::from(tp_in);
    debug_assert!(tp.is_null() || tp != workspace_state().curtab.get());

    if is_ctx_win(win) {
        let _ = emsg(gettext(E_AUTOCMD_CLOSE));
        return;
    }
    if !win.w_floating.get() && window_layout_locked(Cmdidx::CmdClose) {
        return;
    }

    let buf = win.w_buffer.get();

    let mut need_hide = buf_is_changed_fn(&win.buf()) && win.buf().b_nwindows.get() <= 1;
    if need_hide && !buf_hide(&win.buf()) && !forceit {
        if (opt_vars().p_confirm.get() || (cmdline_state().cmod_flags() & CMOD_CONFIRM) != 0)
            && opt_vars().p_write.get()
        {
            let mut bufref: Bufref = Bufref::new();
            set_bufref(&mut bufref, buf.opt());
            dialog_changed(&win.buf(), false);
            if bufref_valid(Some(&bufref)) && bufref.buf_opt().is_some_and(buf_is_changed_fn) {
                return;
            }
            need_hide = false;
        } else {
            no_write_message();
            return;
        }
    }

    if tp.is_null() {
        let close_b = !need_hide && !buf_hide(&win.buf());
        win_close(win, close_b, forceit);
    } else {
        let close_b = i32::from(!need_hide && !buf_hide(&win.buf()));
        win_close_othertab(win, close_b, tp.borrow(), forceit);
    }
}

fn ex_tabclose(eap: &mut Exarg) {
    if crate::globals::first_tabpage().tp_next.get().is_null() {
        let _ = emsg(gettext(c"E784: Cannot close last tab page"));
        return;
    }

    if window_layout_locked(Cmdidx::CmdTabclose) {
        return;
    }

    let tab_number = get_tabpage_arg(eap);
    if eap.errmsg.is_some() {
        return;
    }

    let Some(tp) = find_tabpage(tab_number) else {
        beep_flush();
        return;
    };
    if workspace_state().curtab.get() != tp {
        tabpage_close_other(&tp, eap.forceit);
    } else if !text_locked() && !curbuf_locked() {
        tabpage_close(eap.forceit);
    }
}

fn ex_tabonly(eap: &mut Exarg) {
    if crate::globals::first_tabpage().tp_next.get().is_null() {
        let _ = msg(gettext(c"Already only one tab page"), 0);
        return;
    }

    if window_layout_locked(Cmdidx::CmdTabonly) {
        return;
    }

    let tab_number = get_tabpage_arg(eap);
    if eap.errmsg.is_some() {
        return;
    }

    goto_tabpage(tab_number);
    let mut done: i32 = 0;
    while done < 1000 {
        for tp in for_all_tabpages_ptr() {
            if tp.tp_topframe.get() != workspace_state().topframe.get() {
                tabpage_close_other(tp.borrow(), eap.forceit);
                if valid_tabpage(tp.opt()) {
                    done = 1000;
                }
                break;
            }
        }
        if crate::globals::first_tabpage().tp_next.get().is_null() {
            break;
        }
        done += 1;
    }
}

pub fn tabpage_close(forceit: bool) {
    let mut done: i32 = 0;

    if window_layout_locked(Cmdidx::CmdTabclose) {
        return;
    }

    trigger_tabclosedpre(&curtab());
    curtab().tp_did_tabclosedpre.set(true);
    let save_curtab = workspace_state().curtab.get().clone();

    while curwin().w_floating.get() && {
        done += 1;
        done < 1000
    } {
        ex_win_close(forceit, &curwin(), None);
    }
    if done == 1000 {
        return;
    }

    if workspace_state().firstwin.get() != workspace_state().lastwin.get() {
        close_others(1, forceit, true);
    }
    if workspace_state().firstwin.get() == workspace_state().lastwin.get() {
        ex_win_close(forceit, &curwin(), None);
    }
    if workspace_state().curtab.get() == save_curtab {
        curtab().tp_did_tabclosedpre.set(false);
    }
}

pub fn tabpage_close_other(tp_in: &TabPageInfo, forceit: bool) {
    let tp = crate::globals::TabpagePtr::from(tp_in);
    let mut done: i32 = 0;
    let mut prev_idx = [0u8; NUMBUFLEN];

    debug_assert!(workspace_state().curtab.get() != tp);

    if window_layout_locked(Cmdidx::CmdSize) {
        return;
    }

    trigger_tabclosedpre(tp.borrow());

    tp.tp_did_tabclosedpre.set(true);

    while {
        done += 1;
        done < 1000
    } {
        let _ = format_to_buf!(&mut prev_idx, c"%i", tabpage_index(tp.opt()));
        let wp = tp.tp_lastwin.get();

        if workspace_state().curtab.get() == tp {
            done = 1000;
            break;
        }

        ex_win_close(forceit, wp.borrow(), Some(tp.borrow()));

        if !valid_tabpage(tp.opt()) {
            break;
        }

        if tp.tp_lastwin.get() == wp {
            done = 1000;
            break;
        }
    }
    if done >= 1000 && valid_tabpage(tp.opt()) {
        tp.tp_did_tabclosedpre.set(false);
    }
}

fn ex_only(eap: &mut Exarg) {
    if window_layout_locked(Cmdidx::CmdOnly) {
        return;
    }

    if eap.addr_count > 0 {
        let mut wnr = eap.line2;
        let mut wp = firstwin();
        while {
            wnr -= 1;
            wnr > 0
        } {
            let Some(next) = wp.next_opt() else {
                break;
            };
            wp = next;
        }
        if wp != curwin() {
            win_goto(&wp);
        }
    }
    close_others(1, eap.forceit, false);
}

fn ex_hide(eap: &mut Exarg) {
    if eap.skip {
        return;
    }

    let win = if eap.addr_count == 0 {
        curwin()
    } else {
        win_find_nr(eap.line2, Some(&curtab())).map_or(
            workspace_state().lastwin.get(),
            crate::globals::WinPtr::from,
        )
    };

    if !win.w_floating.get() && window_layout_locked(Cmdidx::CmdHide) {
        return;
    }

    win_close(&win, false, eap.forceit);
}

fn ex_stop(eap: &mut Exarg) {
    if !eap.forceit {
        autowrite_all();
    }
    may_trigger_vim_suspend_resume(true);
    ui_call_suspend();
    ui_flush();
}

fn ex_exit(eap: &mut Exarg) {
    if text_locked() {
        text_locked_msg();
        return;
    }

    let save_exiting = exc_state().exiting.get();
    if check_more(false, eap.forceit) && only_one_window() {
        exc_state().exiting.set(true);
    }
    if ((eap.cmdidx == Cmdidx::CmdWq || curbuf_is_changed_fn()) && !do_write(eap))
        || before_quit_autocmds(&curwin(), false, eap.forceit)
        || !check_more(true, eap.forceit)
        || (only_one_window() && check_changed_any(eap.forceit, false))
    {
        not_exiting(save_exiting);
    } else {
        if only_one_window() {
            getout(0);
        }
        not_exiting(save_exiting);
        let close_b = !buf_hide(&curwin().buf());
        win_close(&curwin(), close_b, eap.forceit);
    }
}

fn ex_print(eap: &mut Exarg) {
    if (curbuf().b_ml.ml_flags.get() & ML_EMPTY) != 0 {
        let _ = emsg(gettext(E_EMPTY_BUFFER));
    } else {
        let mut line = eap.line1;
        while line <= eap.line2 && !input_state().got_int.get() {
            print_line(
                line,
                eap.cmdidx == Cmdidx::CmdNumber
                    || eap.cmdidx == Cmdidx::CmdPound
                    || (eap.flags & EXFLAG_NR) != 0,
                eap.cmdidx == Cmdidx::CmdList || (eap.flags & EXFLAG_LIST) != 0,
                line == eap.line1,
            );
            line += 1;
            line_breakcheck();
        }
        setpcmark();
        curwin().w_cursor.set_lnum(eap.line2);
        beginline(BL_SOL | BL_FIX);
    }
}

fn ex_goto(eap: &mut Exarg) {
    goto_byte(eap.line2);
}

fn ex_preserve(_eap: &mut Exarg) {
    ml_preserve(&curbuf(), true, true);
}

fn ex_recover(eap: &mut Exarg) {
    exc_state().recoverymode.set(true);
    if !check_changed(
        &curbuf(),
        (if opt_vars().p_awa.get() { CCGD_AW } else { 0 })
            | CCGD_MULTWIN
            | (if eap.forceit { CCGD_FORCEIT } else { 0 })
            | CCGD_EXCMD,
    ) && (eap.arg.is_empty() || setfname(&curbuf(), eap.arg.as_opt_cstr(), None, true))
    {
        ml_recover(true);
    }
    exc_state().recoverymode.set(false);
}

fn ex_wrongmodifier(eap: &mut Exarg) {
    eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(E_INVCMD)));
}

fn call_findfunc(pat: &CStr, cmdcomplete: BoolVarValue) -> Option<crate::eval::typval::ListId> {
    let saved_sctx = exc_state().current_sctx.get();

    let mut args = [
        TypVal {
            v_lock: 0,
            value: TvValue::from_cstr(pat),
        },
        TypVal {
            v_lock: 0,
            value: TvValue::Bool((cmdcomplete) == 1),
        },
        TypVal {
            v_lock: 0,
            value: crate::eval::typval::TvValue::Unknown,
        },
    ];

    let mut rettv: TypVal = TypVal::new();
    let retval = {
        let _textlock = input_state().lock_text();
        let ctx = get_option_sctx(K_OPT_FINDFUNC);
        exc_state().current_sctx.set(ctx);

        let cb = get_findfunc();
        let rv = callback_call(&cb, 2, &mut args, &mut rettv);

        exc_state().current_sctx.set(saved_sctx);
        rv
    };

    let mut retlist: Option<crate::eval::typval::ListId> = None;
    if retval {
        if rettv.var_type() == VarType::VarList {
            retlist = tv_list_copy(None, rettv.value.list_opt(), false, get_copy_id());
        } else {
            let _ = emsg(gettext(E_INVALID_RETURN_TYPE_FROM_FINDFUNC));
        }
        tv_clear(&mut rettv);
    }

    retlist
}

pub fn expand_findfunc(xp: &mut ExpandCtx, pat: &CStr, files: &mut Vec<std::ffi::CString>) -> bool {
    files.clear();

    let Some(l) = call_findfunc(pat, K_BOOL_VAR_TRUE_CONST) else {
        return false;
    };

    if l.lv_len.get() == 0 {
        tv_list_free(Some(&l));
        return false;
    }

    crate::cmdexpand::expand_process_user_list(Some(&l), files, xp);
    tv_list_free(Some(&l));

    true
}

fn findfunc_find_file(findarg: &[u8], count: i32) -> Option<std::ffi::CString> {
    let findarg_cstr = bytes_to_cstring(crate::memory::bytes_until_nul(findarg));
    let mut ret_fname: Option<std::ffi::CString> = None;

    let fname_list = call_findfunc(&findarg_cstr, K_BOOL_VAR_FALSE_CONST);
    let fname_count = fname_list.as_ref().map_or(0, |l| l.lv_len.get());

    if fname_count == 0 {
        let _ = semsg!(gettext(E_CANT_FIND_FILE_STR_IN_PATH), &findarg_cstr);
    } else if count > fname_count {
        let _ = semsg!(gettext(E_NO_MORE_FILE_STR_FOUND_IN_PATH), &findarg_cstr);
    } else if let Some(li) = crate::eval::typval::tv_list_find_opt(fname_list.as_deref(), count - 1)
    {
        let tv = li.tv();
        if tv.var_type() == VarType::VarString && !tv.value.string_is_null() {
            ret_fname = Some(tv.value.string_owned());
        } else if tv.var_type() == VarType::VarDict
            && let Some(dict) = tv.value.dict_opt()
        {
            ret_fname = crate::eval::typval::tv_dict_get_cstring(Some(dict), c"word");
        }
    }

    if let Some(l) = fname_list {
        tv_list_free(Some(&l));
    }

    if let Some(ref mut rf) = ret_fname {
        crate::memory::cstring_modify(rf, to_slash);
    }
    ret_fname
}

pub fn free_findfunc_option() {
    callback_free(&opt_vars().p_ffu);
}

pub fn set_ref_in_findfunc(copy_id: i64) -> bool {
    set_ref_in_callback(&opt_vars().p_ffu, copy_id, None, None)
}

fn set_browse_edit_arg(eap: &mut Exarg) {
    if (cmdline_state().cmod_flags() & CMOD_BROWSE) != 0
        && eap.arg.is_empty()
        && (eap.cmdidx == Cmdidx::CmdEdit
            || eap.cmdidx == Cmdidx::CmdSplit
            || eap.cmdidx == Cmdidx::CmdVsplit
            || eap.cmdidx == Cmdidx::CmdTabedit
            || eap.cmdidx == Cmdidx::CmdTabnew)
    {
        eap.arg = crate::option_vars::RcSlice::from_cstr(c".");
    }
}

pub fn ex_splitview(eap: &mut Exarg) {
    set_browse_edit_arg(eap);
    let old_curwin = curwin();
    let mut fname: Option<std::ffi::CString> = None;
    let use_tab = eap.cmdidx == Cmdidx::CmdTabedit
        || eap.cmdidx == Cmdidx::CmdTabfind
        || eap.cmdidx == Cmdidx::CmdTabnew;

    if bt_quickfix(Some(&crate::globals::curbuf())) && cmdline_state().cmod_tab() == 0 {
        if eap.cmdidx == Cmdidx::CmdSplit {
            eap.cmdidx = Cmdidx::CmdNew;
        }
        if eap.cmdidx == Cmdidx::CmdVsplit {
            eap.cmdidx = Cmdidx::CmdVnew;
        }
    }

    'theend: {
        if eap.cmdidx == Cmdidx::CmdSfind || eap.cmdidx == Cmdidx::CmdTabfind {
            if get_findfunc().cb_type() != K_CALLBACK_NONE_CONST {
                fname = findfunc_find_file(
                    eap.arg.as_bytes(),
                    if eap.addr_count > 0 { eap.line2 } else { 1 },
                );
            } else {
                let mut file_to_find: Option<std::ffi::CString> = None;
                let mut search_ctx: Option<FfSearchCtx> = None;
                fname = find_file_in_path(
                    eap.arg.as_bytes(),
                    FNAME_MESS,
                    true,
                    curbuf().ffname_opt().as_deref(),
                    &mut file_to_find,
                    &mut search_ctx,
                );
            }
            let Some(ref f) = fname else {
                break 'theend;
            };
            eap.arg = crate::option_vars::RcSlice::from_cstr(f);
        }

        if use_tab {
            let after = if cmdline_state().cmod_tab() != 0 {
                cmdline_state().cmod_tab()
            } else if eap.addr_count == 0 {
                0
            } else {
                eap.line2 + 1
            };
            let arg_cstr = eap.arg.as_opt_cstr().map(CStr::to_owned);
            if win_new_tabpage(after, arg_cstr.as_deref(), true, None).is_some() {
                do_exedit(eap, old_curwin.opt());
                apply_autocmds(
                    EVENT_TABNEWENTERED,
                    None,
                    None,
                    false,
                    curbuf_opt().as_deref(),
                );

                if curwin() != old_curwin
                    && win_valid(old_curwin.opt())
                    && old_curwin.w_buffer.get() != workspace_state().curbuf.get()
                    && (cmdline_state().cmod_flags() & CMOD_KEEPALT) == 0
                {
                    {
                        old_curwin.w_alt_fnum.set(curbuf().b_fnum.get());
                    }
                }
            }
        } else if win_split(
            if eap.addr_count > 0 { eap.line2 } else { 0 },
            if eap.cmd.first_byte() == b'v' {
                WSP_VERT
            } else {
                0
            },
        ) {
            if !eap.arg.is_empty() {
                curwin().w_onebuf_opt.wo_scb.set(false);
                curwin().w_onebuf_opt.wo_crb.set(false);
            } else {
                do_check_scrollbind(false);
            }
            do_exedit(eap, old_curwin.opt());
        }
    }

    drop(fname);
}

pub fn tabpage_new() {
    let mut ea: Exarg = Exarg::new();
    ea.cmdidx = Cmdidx::CmdTabnew;
    ea.cmd = crate::option_vars::RcSlice::from_cstr(c"tabn");
    ea.arg = crate::option_vars::RcSlice::from_cstr(c"");
    ex_splitview(&mut ea);
}

fn ex_tabnext(eap: &mut Exarg) {
    if eap.cmdidx == Cmdidx::CmdTabfirst || eap.cmdidx == Cmdidx::CmdTabrewind {
        goto_tabpage(1);
    } else if eap.cmdidx == Cmdidx::CmdTablast {
        goto_tabpage(9999);
    } else if eap.cmdidx == Cmdidx::CmdTabprevious || eap.cmdidx == Cmdidx::CmdTabnext {
        let tab_number: i32;
        if !eap.arg.is_empty() {
            let p_bytes = eap.arg.as_bytes();
            let mut rem = p_bytes;
            tab_number = getdigits(&mut rem, false, 0) as i32;
            if rem.len() == p_bytes.len()
                || matches!(p_bytes.first(), Some(&b'-' | &b'+'))
                || !rem.is_empty()
                || tab_number == 0
            {
                eap.errmsg = Some(ex_errmsg(E_INVARG2, eap.arg.as_cstr()));
                return;
            }
        } else if eap.addr_count == 0 {
            tab_number = 1;
        } else {
            tab_number = eap.line2;
            if tab_number < 1 {
                eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(E_INVRANGE)));
                return;
            }
        }
        goto_tabpage(-tab_number);
    } else {
        let tab_number = get_tabpage_arg(eap);
        if eap.errmsg.is_none() {
            goto_tabpage(tab_number);
        }
    }
}

fn ex_tabmove(eap: &mut Exarg) {
    let tab_number = get_tabpage_arg(eap);
    if eap.errmsg.is_none() {
        tabpage_move(tab_number);
    }
}

fn ex_tabs(_eap: &mut Exarg) {
    msg_ext_set_kind(c"list_cmd");
    msg_start();
    msg_state().msg_scroll.set(i32::from(true));

    let lastused_win = if valid_tabpage(workspace_state().lastused_tabpage.get().opt()) {
        workspace_state()
            .lastused_tabpage
            .get()
            .tp_curwin
            .get()
            .as_ptr()
    } else {
        ptr::null_mut()
    };

    for (tabcount, tp) in (1_i32..).zip(for_all_tabpages_ptr()) {
        if input_state().got_int.get() {
            break;
        }

        if msg_state().msg_col.get() > 0 {
            msg_putchar(b'\n' as i32);
        }
        let mut iobuff = [0u8; IOSIZE];
        let _ = format_to_buf!(&mut iobuff, gettext(c"Tab page %d"), tabcount);
        let _ = msg_outtrans(crate::memory::bytes_as_cstr(&iobuff), HLF_T, false);
        os_breakcheck();

        for wp in for_all_windows_in_tab_ptr(&tp) {
            if input_state().got_int.get() {
                break;
            }
            if !win_is_focusable(&wp) {
                continue;
            }

            msg_putchar(b'\n' as i32);
            msg_putchar(if wp == curwin() {
                b'>' as i32
            } else if wp == lastused_win {
                b'#' as i32
            } else {
                b' ' as i32
            });
            msg_putchar(b' ' as i32);
            msg_putchar(if buf_is_changed_fn(&wp.buf()) {
                b'+' as i32
            } else {
                b' ' as i32
            });
            msg_putchar(b' ' as i32);
            if let Some(spname) = buf_spname(&wp.buf()) {
                crate::memory::copy_bytes_to_c_buf(&mut iobuff, spname.to_bytes());
            } else {
                home_replace(
                    wp.buf_opt().as_deref(),
                    wp.buf().fname_opt().as_deref(),
                    &mut iobuff,
                    true,
                );
            }
            let _ = msg_outtrans(crate::memory::bytes_as_cstr(&iobuff), 0, false);
            os_breakcheck();
        }
    }
}

fn ex_detach(eap: &mut Exarg) {
    if !remote_ui_attached(screen_state().current_ui.get()) {
        let _ = emsg(gettext(E_NOUI));
        return;
    }

    if eap.forceit {
        if let Some(chan_ref) = find_channel(screen_state().current_ui.get()) {
            chan_ref.detach.set(true);
            channel_event(&chan_ref, EVENT_CHANINFO);
        }
        let _ = crate::message::smsg!(
            0,
            gettext(c"%s will continue running if the UI disconnects"),
            crate::branding::DISPLAY_NAME.as_bytes(),
        );
        return;
    }

    if eap.addr_count > 0 {
        if eap.line1 != 1 || eap.line2 != curbuf().b_ml.ml_line_count.get() {
            let _ = emsg(gettext(E_INVRANGE));
            return;
        }

        let n = ui_detach_others(screen_state().current_ui.get());
        if n == 0 {
            let _ = msg(gettext(c"No other UIs are attached"), 0);
        } else {
            let _ = smsg!(0, gettext(c"Detached %d non-current UIs"), n as i32,);
        }
        if log_should_log(LOGLVL_INF) {
            logmsg!(
                LOGLVL_INF,
                None,
                Some(c"ex_detach"),
                line!() as i32,
                true,
                c"%%detach current_ui=%llu detached=%zu",
                screen_state().current_ui.get(),
                n,
            );
        }
    } else {
        if let Err(err) = ui_detach_channel(screen_state().current_ui.get()) {
            let _ = emsg(err.msg_cstr().unwrap_or(c""));
            return;
        }
        if log_should_log(LOGLVL_INF) {
            logmsg!(
                LOGLVL_INF,
                None,
                Some(c"ex_detach"),
                line!() as i32,
                true,
                c"detach current_ui=%llu",
                screen_state().current_ui.get(),
            );
        }
    }
}

fn ex_connect(eap: &mut Exarg) {
    let mut addr = eap.arg.clone();
    let mut ssh_rettv = TypVal::new();
    let addr_bytes = addr.as_bytes();
    let is_tcp = crate::event::socket::socket_address_tcp_host_end(addr_bytes).is_some();
    let is_ssh = addr_bytes
        .get(..6)
        .is_some_and(|p| p.eq_ignore_ascii_case(b"ssh://"));
    let mut error: Option<&'static CStr> = None;

    if eap.forceit && (addr_bytes.is_empty() || is_ssh) {
        let _ = emsg(gettext(E_NOBANG));
        return;
    }
    if !remote_ui_attached(screen_state().current_ui.get()) {
        let _ = emsg(gettext(E_NOUI));
        return;
    }
    // Abort if the last UI is not detachable and a buffer has unsaved changes.
    if ui_active() == 1
        && find_channel(screen_state().current_ui.get()).is_some_and(|c| !c.detach.get())
        && check_changed_any(false, false)
    {
        return;
    }

    // No address: let the user select from a menu of known servers.
    if addr_bytes.is_empty() {
        let mut no_args = [TypVal::new()];
        nlua_call_typval(c"vim._core.server", c"select_connect", &mut no_args, None);
        return;
    }

    if is_ssh {
        let mut argvars = [
            TypVal {
                v_lock: 0,
                value: TvValue::from_opt_cstr(addr.as_opt_cstr()),
            },
            TypVal {
                v_lock: 0,
                value: TvValue::Number(screen_state().current_ui.get() as Varnumber),
            },
            TypVal::new(),
        ];

        nlua_call_typval(
            c"vim.net._ssh",
            c"connect",
            &mut argvars,
            Some(&mut ssh_rettv),
        );
        if ssh_rettv.var_type() != VarType::VarString || ssh_rettv.value.string_is_null() {
            tv_clear(&mut ssh_rettv);
            return; // Declined, interrupted (CTRL-C), or failed (E6101 shown).
        }

        addr = crate::option_vars::RcSlice::from_cstr(ssh_rettv.value.string_cstr_or_empty());
    } else {
        if !is_tcp && !crate::path::path_is_absolute(addr_bytes) {
            // Relative to the current directory (not the UI's), like other file args.
            if let Some(full_addr) = crate::path::FullName_save(addr.as_opt_bytes(), true) {
                addr = crate::option_vars::RcSlice::from_cstr(full_addr.as_c_str());
            }
        }
        if !crate::event::socket::socket_alive(
            crate::event::r#loop::main_loop(),
            is_tcp,
            addr.as_cstr(),
            &mut error,
        ) {
            let _ = semsg!(
                gettext(c"E6102: Cannot connect to %s: %s"),
                addr,
                error.unwrap_or(c""),
            );
            return;
        }

        // remote-ssh: UI reconnects through same tunnel, relinked to `addr` (vim.net._ssh.relink()).
        if !is_tcp
            && let Some(chan_addr) =
                find_channel(screen_state().current_ui.get()).and_then(|c| c.addr.get())
        {
            let mut argvars = [
                TypVal {
                    v_lock: 0,
                    value: TvValue::from_opt_cstr(Some(chan_addr.as_c_str())),
                },
                TypVal {
                    v_lock: 0,
                    value: TvValue::from_opt_cstr(addr.as_opt_cstr()),
                },
                TypVal::new(),
            ];
            let mut relinked = TypVal::new();
            nlua_call_typval(
                c"vim.net._ssh",
                c"relink",
                &mut argvars,
                Some(&mut relinked),
            );
            if relinked.var_type() != VarType::VarBool {
                return;
            }
            if relinked.value.boolean() {
                addr = crate::option_vars::RcSlice::from_cstr(chan_addr.as_c_str());
            }
        }
    }

    let stop_server = !is_ssh
        && ui_active() == 1
        && find_channel(screen_state().current_ui.get()).is_some_and(|c| !c.detach.get());

    let connect_res = remote_ui_connect(screen_state().current_ui.get(), addr.as_bytes());
    tv_clear(&mut ssh_rettv);

    if let Err(err) = connect_res {
        let _ = emsg(err.msg_cstr().unwrap_or(c""));
        return;
    }

    ex_detach(&mut crate::ex_docmd::Exarg::new());
    // `stop_server` was decided before connecting; socket_alive() and relink() ran the event loop
    // meanwhile, so re-check unsaved changes before getout().
    if stop_server && !check_changed_any(false, false) {
        exc_state().exiting.set(true);
        getout(0);
    }
}

fn ex_mode(eap: &mut Exarg) {
    if eap.arg.is_empty() {
        screen_state().must_redraw.set(UPD_CLEAR);
        ex_redraw(eap);
    } else {
        let _ = emsg(gettext(E_SCREENMODE));
    }
}

fn ex_resize(eap: &mut Exarg) {
    let mut wp = curwin();

    if eap.addr_count > 0 {
        let mut n = eap.line2;
        wp = firstwin();
        while n > 1
            && let Some(next) = wp.next_opt()
        {
            n -= 1;
            wp = next;
        }
    }

    let mut n = crate::charset::parse_i64_prefix(eap.arg.as_bytes()) as i32;
    if (cmdline_state().cmod_split() & WSP_VERT) != 0 {
        if eap.arg.first_byte() == b'-' || eap.arg.first_byte() == b'+' {
            n += wp.w_width.get();
        } else if n == 0 && eap.arg.is_empty() {
            n = screen_state().columns_global.get();
        }
        win_setwidth_win(n, &wp, true);
    } else {
        if eap.arg.first_byte() == b'-' || eap.arg.first_byte() == b'+' {
            n += wp.w_height.get();
        } else if n == 0 && eap.arg.is_empty() {
            n = screen_state().rows_global.get() - 1;
        }
        win_setheight_win(n, &wp, true);
    }
}

fn ex_find(eap: &mut Exarg) {
    if !check_can_set_curbuf_forceit(eap.forceit) {
        return;
    }

    let mut fname: Option<std::ffi::CString>;
    if get_findfunc().cb_type() != K_CALLBACK_NONE_CONST {
        fname = findfunc_find_file(
            eap.arg.as_bytes(),
            if eap.addr_count > 0 { eap.line2 } else { 1 },
        );
    } else {
        let mut file_to_find: Option<std::ffi::CString> = None;
        let mut search_ctx: Option<FfSearchCtx> = None;
        fname = find_file_in_path(
            eap.arg.as_bytes(),
            FNAME_MESS,
            true,
            curbuf().ffname_opt().as_deref(),
            &mut file_to_find,
            &mut search_ctx,
        );
        if eap.addr_count > 0 {
            let mut count = eap.line2;
            while fname.is_some() && {
                count -= 1;
                count > 0
            } {
                fname = find_file_in_path(
                    &[],
                    FNAME_MESS,
                    false,
                    curbuf().ffname_opt().as_deref(),
                    &mut file_to_find,
                    &mut search_ctx,
                );
            }
        }
    }

    let Some(fname) = fname else {
        return;
    };

    eap.arg = crate::option_vars::RcSlice::from_cstr(&fname);
    do_exedit(eap, None);
}

fn ex_edit(eap: &mut Exarg) {
    set_browse_edit_arg(eap);
    let ffname = if eap.cmdidx == Cmdidx::CmdEnew {
        None
    } else {
        eap.arg.as_opt_cstr()
    };

    if eap.cmdidx != Cmdidx::CmdBadd
        && eap.cmdidx != Cmdidx::CmdBalt
        && is_other_file(0, ffname)
        && !check_can_set_curbuf_forceit(eap.forceit)
    {
        return;
    }

    if bt_prompt(Some(&crate::globals::curbuf()))
        && eap.cmdidx == Cmdidx::CmdEdit
        && eap.arg.is_empty()
    {
        let _ = emsg(c"cannot :edit a prompt buffer");
        return;
    }

    do_exedit(eap, None);
}

pub fn do_exedit(eap: &mut Exarg, old_curwin_in: Option<&WinInfoInfo>) {
    let old_curwin = crate::globals::WinPtr::from(old_curwin_in);
    if (eap.cmdidx == Cmdidx::CmdNew
        || eap.cmdidx == Cmdidx::CmdTabnew
        || eap.cmdidx == Cmdidx::CmdTabedit
        || eap.cmdidx == Cmdidx::CmdVnew)
        && eap.arg.is_empty()
    {
        setpcmark();
        do_ecmd(
            0,
            None,
            None,
            Some(&*eap),
            ECMD_ONE,
            ECMD_HIDE + if eap.forceit { ECMD_FORCEIT } else { 0 },
            old_curwin.is_null().then(curwin).as_deref(),
        );
    } else if (eap.cmdidx != Cmdidx::CmdSplit && eap.cmdidx != Cmdidx::CmdVsplit)
        || !eap.arg.is_empty()
    {
        if !eap.arg.is_empty() && text_or_buf_locked() {
            return;
        }
        let n = exc_state().readonlymode.get();
        if eap.cmdidx == Cmdidx::CmdView || eap.cmdidx == Cmdidx::CmdSview {
            exc_state().readonlymode.set(true);
        } else if eap.cmdidx == Cmdidx::CmdEnew {
            exc_state().readonlymode.set(false);
        }
        if eap.cmdidx != Cmdidx::CmdBalt && eap.cmdidx != Cmdidx::CmdBadd {
            setpcmark();
        }
        let ecmd_flags = (if buf_hide(&curbuf()) { ECMD_HIDE } else { 0 })
            + (if eap.forceit { ECMD_FORCEIT } else { 0 })
            + (if !old_curwin.is_null() {
                ECMD_OLDBUF
            } else {
                0
            })
            + (if eap.cmdidx == Cmdidx::CmdBadd {
                ECMD_ADDBUF
            } else {
                0
            })
            + (if eap.cmdidx == Cmdidx::CmdBalt {
                ECMD_ALTBUF
            } else {
                0
            });
        if !do_ecmd(
            0,
            if eap.cmdidx == Cmdidx::CmdEnew {
                None
            } else {
                eap.arg.as_opt_cstr()
            },
            None,
            Some(&*eap),
            eap.do_ecmd_lnum,
            ecmd_flags,
            old_curwin.is_null().then(curwin).as_deref(),
        ) {
            if !old_curwin.is_null() {
                let need_hide = curbuf_is_changed_fn() && curbuf().b_nwindows.get() <= 1;
                if !need_hide || buf_hide(&curbuf()) {
                    let mut cs: ExCleanup = ExCleanup::new();
                    enter_cleanup(&mut cs);
                    let close_b = !need_hide && !buf_hide(&curbuf());
                    win_close(&curwin(), close_b, false);
                    leave_cleanup(&mut cs);
                }
            }
        } else if exc_state().readonlymode.get() && curbuf().b_nwindows.get() == 1 {
            curbuf().b_p_ro.set(true);
        }
        exc_state().readonlymode.set(n);
    } else {
        if let Some(ref cmd) = eap.do_ecmd_cmd {
            do_cmdline_cmd(cmd.as_bytes());
        }
        let n = curwin().w_arg_idx_invalid.get();
        check_arg_idx(&curwin());
        if n != curwin().w_arg_idx_invalid.get() {
            maketitle();
        }
    }

    if !old_curwin.is_null()
        && !eap.arg.is_empty()
        && old_curwin != curwin()
        && win_valid(old_curwin.opt())
        && old_curwin.w_buffer.get() != workspace_state().curbuf.get()
        && (cmdline_state().cmod_flags() & CMOD_KEEPALT) == 0
    {
        {
            old_curwin.w_alt_fnum.set(curbuf().b_fnum.get());
        }
    }
}

fn ex_nogui(eap: &mut Exarg) {
    let mut message = [0u8; crate::globals::IOSIZE];
    crate::strings::format_to_buf!(
        &mut message,
        gettext(c"E25: %s does not have a built-in GUI"),
        crate::branding::DISPLAY_NAME.as_bytes(),
    );
    eap.errmsg = Some(std::borrow::Cow::Owned(
        crate::memory::bytes_as_cstr(&message).to_owned(),
    ));
}

fn ex_popup(eap: &mut Exarg) {
    pum_make_popup(eap.arg.as_cstr(), eap.forceit);
}

fn ex_swapname(_eap: &mut Exarg) {
    let mf_fname = curbuf().b_ml.mfp_ref().and_then(|m| m.mf_fname.clone());
    if let Some(mf_fname) = mf_fname {
        let _ = msg(&mf_fname, 0);
    } else {
        let _ = msg(gettext(c"No swap file"), 0);
    }
}

fn ex_syncbind(_eap: &mut Exarg) {
    let old_linenr = curwin().w_cursor.get().lnum;
    setpcmark();

    let vtopline = if curwin().w_onebuf_opt.wo_scb.get() {
        let mut vt = get_vtopline(&curwin());
        for wp in for_all_windows_ptr() {
            if wp.w_onebuf_opt.wo_scb.get() && !wp.w_buffer.get().is_null() {
                let y = plines_m_win_fill(&wp, 1, wp.buf().b_ml.ml_line_count.get())
                    - (get_scrolloff_value(&curwin()) as i32);
                vt = vt.min(y);
            }
        }
        vt.max(1)
    } else {
        1
    };

    for wp in for_all_windows_ptr() {
        if wp.w_onebuf_opt.wo_scb.get() {
            let y = vtopline - get_vtopline(&wp);
            if y > 0 {
                scrollup(&wp, y, true);
            } else {
                scrolldown(&wp, -y, true);
            }
            wp.w_scbind_pos.set(vtopline);
            redraw_later(Some(&wp), UPD_VALID);
            cursor_correct(&wp);
            wp.w_redr_status.set(true);
        }
    }

    if curwin().w_onebuf_opt.wo_scb.get() {
        workspace_state().did_syncbind.set(true);
        checkpcmark();
        if old_linenr != curwin().w_cursor.get().lnum {
            let ctrl_o = [CTRL_O, 0];
            let _ = ins_typebuf(
                crate::memory::bytes_as_cstr(&ctrl_o),
                REMAP_NONE,
                0,
                true,
                false,
            );
        }
    }
}

fn ex_read(eap: &mut Exarg) {
    if eap.usefilter {
        do_bang(1, eap, false, false, true);
        return;
    }

    if !u_save(eap.line2, eap.line2 + 1) {
        return;
    }

    let i = if eap.arg.is_empty() {
        if !check_fname() {
            return;
        }
        let ffname_opt = curbuf().ffname_opt();
        let fname_opt = curbuf().fname_opt();
        readfile(
            ffname_opt.as_deref(),
            fname_opt.as_deref(),
            eap.line2,
            0,
            MAXLNUM,
            Some(&*eap),
            0,
            false,
        )
    } else {
        if crate::strings::vim_haschr(&opt_vars().p_cpo.as_cstr(), K_CPO_ALTREAD) {
            let arg_opt = eap.arg.as_opt_cstr();
            setaltfname(arg_opt, arg_opt, 1);
        }
        readfile(
            eap.arg.as_opt_cstr(),
            None,
            eap.line2,
            0,
            MAXLNUM,
            Some(&*eap),
            0,
            false,
        )
    };
    if i != Some(true) {
        if !aborting() {
            let _ = semsg!(gettext(E_NOTOPEN), eap.arg);
        }
    } else {
        redraw_curbuf_later(UPD_VALID);
    }
}

pub fn free_cd_dir() {
    PREV_DIR.with(|cell| *cell.borrow_mut() = None);
    workspace_state().globaldir.set(None);
}

fn get_prevdir(scope: CdScope) -> Option<std::ffi::CString> {
    match scope {
        K_CD_SCOPE_TABPAGE => curtab().tp_prevdir.get(),
        K_CD_SCOPE_BUFFER => curbuf().b_prevdir.get().clone(),
        K_CD_SCOPE_WINDOW => curwin().w_prevdir.get().clone(),
        _ => PREV_DIR.with(|cell| cell.borrow().clone()),
    }
}

fn set_prevdir(scope: CdScope, dir: Option<std::ffi::CString>) {
    match scope {
        K_CD_SCOPE_TABPAGE => curtab().tp_prevdir.set(dir),
        K_CD_SCOPE_BUFFER => curbuf().b_prevdir.set(dir),
        K_CD_SCOPE_WINDOW => curwin().w_prevdir.set(dir),
        _ => PREV_DIR.with(|cell| *cell.borrow_mut() = dir),
    }
}

fn post_chdir(scope: CdScope, trigger_dirchanged: bool) {
    if scope == K_CD_SCOPE_BUFFER {
        curbuf().b_localdir.set(None);
    }
    if scope >= K_CD_SCOPE_WINDOW {
        curwin().w_localdir.set(None);
    }
    if scope >= K_CD_SCOPE_TABPAGE {
        curtab().tp_localdir.set(None);
    }

    if scope < K_CD_SCOPE_GLOBAL {
        let pdir = get_prevdir(scope);
        if workspace_state().globaldir.get().is_none() && pdir.is_some() {
            workspace_state().globaldir.set(pdir);
        }
    }

    let mut cwd = [0u8; MAXPATHL];
    if !os_dirname(&mut cwd) {
        return;
    }
    let cwd_cstr = crate::memory::cstring_until_nul(&cwd);
    match scope {
        K_CD_SCOPE_GLOBAL => {
            workspace_state()
                .globaldir
                .set(if curbuf().b_localdir.get().is_some() {
                    Some(cwd_cstr)
                } else {
                    None
                });
        }
        K_CD_SCOPE_TABPAGE => {
            curtab().tp_localdir.set(Some(cwd_cstr));
        }
        K_CD_SCOPE_BUFFER => {
            curbuf().b_localdir.set(Some(cwd_cstr));
        }
        K_CD_SCOPE_WINDOW => {
            curwin().w_localdir.set(Some(cwd_cstr));
        }
        _ => std::process::abort(),
    }

    workspace_state().last_chdir_reason.set(None);
    shorten_fnames(!crate::strings::vim_haschr(
        &opt_vars().p_cpo.as_cstr(),
        K_CPO_NOSYMLINKS,
    ));

    if trigger_dirchanged {
        do_autocmd_dirchanged(
            crate::memory::bytes_as_cstr(&cwd),
            scope,
            K_CD_CAUSE_MANUAL,
            false,
        );
    }
}

pub fn do_chdir(new_dir: Option<&[u8]>, scope: CdScope) -> bool {
    let Some(new_dir_in) = new_dir else {
        return false;
    };
    if allbuf_locked() {
        return false;
    }
    let new_dir_bytes = crate::memory::bytes_until_nul(new_dir_in);
    let new_dir_in_cstr;
    let mut new_dir_cstr: &CStr = if new_dir_bytes == b"-" {
        let Some(prev) = get_prevdir(scope) else {
            let _ = emsg(gettext(c"E186: No previous directory"));
            return false;
        };
        new_dir_in_cstr = prev;
        &new_dir_in_cstr
    } else {
        new_dir_in_cstr = bytes_to_cstring(new_dir_bytes);
        &new_dir_in_cstr
    };

    let mut name_buff = [0u8; crate::os::fs::MAXPATHL];
    let pdir = if os_dirname(&mut name_buff) {
        Some(crate::memory::cstring_until_nul(&name_buff))
    } else {
        None
    };

    let home_dir_cstr: Option<std::ffi::CString>;
    if new_dir_cstr.to_bytes().is_empty() && opt_vars().p_cdh.get() {
        expand_env(c"$HOME", &mut name_buff);
        home_dir_cstr = Some(crate::memory::cstring_until_nul(&name_buff));
        new_dir_cstr = home_dir_cstr.as_deref().unwrap();
    }

    let new_dir_owned = to_slash_save(Some(new_dir_cstr.to_bytes())).unwrap_or_default();

    let bcd_active = scope != K_CD_SCOPE_BUFFER && curbuf().b_localdir.get().is_some();

    let dir_differs = pdir
        .as_ref()
        .is_none_or(|p| !path_equal(p.as_bytes(), new_dir_owned.as_bytes(), PathCmp::Literal));
    if dir_differs {
        if !bcd_active {
            do_autocmd_dirchanged(&new_dir_owned, scope, K_CD_CAUSE_MANUAL, true);
        }
        if !vim_chdir(&new_dir_owned) {
            let _ = emsg(gettext(E_FAILED));
            return false;
        }
    }
    drop(new_dir_owned);

    set_prevdir(scope, pdir);

    post_chdir(scope, dir_differs && !bcd_active);
    if bcd_active {
        os_chdir(curbuf().b_localdir.get().as_ref().unwrap());
        shorten_fnames(true);
    }
    ctx_did_chdir();

    true
}

fn chdir_clear(scope: CdScope) {
    if scope == K_CD_SCOPE_BUFFER {
        if curbuf().b_localdir.get().is_none() {
            return;
        }
        curbuf().b_localdir.set(None);
    } else if scope == K_CD_SCOPE_WINDOW {
        if curwin().w_localdir.get().is_none() {
            return;
        }
        curwin().w_localdir.set(None);
    } else {
        if curtab().tp_localdir.get().is_none() {
            return;
        }
        curtab().tp_localdir.set(None);
    }
    update_cwd(K_CD_CAUSE_MANUAL);
    ctx_did_chdir();
}

pub fn ex_cd(eap: &mut Exarg) {
    let new_dir = eap.arg.clone();

    let scope = if eap.cmdidx == Cmdidx::CmdTcd || eap.cmdidx == Cmdidx::CmdTchdir {
        K_CD_SCOPE_TABPAGE
    } else if eap.cmdidx == Cmdidx::CmdBcd || eap.cmdidx == Cmdidx::CmdBchdir {
        K_CD_SCOPE_BUFFER
    } else if eap.cmdidx == Cmdidx::CmdLcd || eap.cmdidx == Cmdidx::CmdLchdir {
        K_CD_SCOPE_WINDOW
    } else {
        K_CD_SCOPE_GLOBAL
    };

    if eap.forceit && (new_dir).is_empty() && scope != K_CD_SCOPE_GLOBAL {
        chdir_clear(scope);
        if input_state().key_typed.get() || opt_vars().p_verbose.get() >= 5 {
            ex_pwd(eap);
        }
        return;
    }

    if (new_dir).is_empty() && !opt_vars().p_cdh.get() {
        ex_pwd(&mut crate::ex_docmd::Exarg::new());
        return;
    }

    if do_chdir((!new_dir.is_null()).then(|| new_dir.as_bytes()), scope)
        && (input_state().key_typed.get() || opt_vars().p_verbose.get() >= 5)
    {
        ex_pwd(eap);
    }
}

fn ex_pwd(_eap: &mut Exarg) {
    let mut name_buff = [0u8; crate::os::fs::MAXPATHL];
    if os_dirname(&mut name_buff) {
        #[cfg(windows)]
        slash_adjust(&mut name_buff);
        if opt_vars().p_verbose.get() > 0 {
            let context = if let Some(reason) = workspace_state().last_chdir_reason.get() {
                reason
            } else if curbuf().b_localdir.get().is_some() {
                c"buffer"
            } else if curwin().w_localdir.get().is_some() {
                c"window"
            } else if curtab().tp_localdir.get().is_some() {
                c"tabpage"
            } else {
                c"global"
            };
            let _ = smsg!(0, c"[%s] %s", context, &name_buff);
        } else {
            let _ = msg(crate::memory::bytes_as_cstr(&name_buff), 0);
        }
    } else {
        let _ = emsg(gettext(c"E187: Unknown"));
    }
}

fn ex_equal(eap: &mut Exarg) {
    if !eap.arg.is_empty() && eap.arg.first_byte() != b'|' {
        ex_lua(eap);
    } else {
        eap.nextcmd = eap
            .arg
            .advance_to_opt_slice(find_nextcmd(eap.arg.as_bytes()));
        let _ = smsg!(0, c"%lld", i64::from(eap.line2));
    }
}

fn ex_sleep(eap: &mut Exarg) {
    if cursor_valid(&curwin()) {
        setcursor_mayforce(&curwin(), true);
    }

    let mut len = i64::from(eap.line2);
    match eap.arg.first_byte() {
        b'm' => {}
        0 => len *= 1000,
        _ => {
            let _ = semsg!(gettext(E_INVARG2), eap.arg.as_cstr());
            return;
        }
    }

    do_sleep(len, eap.forceit);
}

pub fn do_sleep(msec: i64, hide_cursor: bool) {
    if crate::event::r#loop::main_loop().is_polling()
        || !crate::lua::executor::nlua_is_deferred_safe()
    {
        // Can't re-enter uv_run() (e.g. from `%{F()}` in api-fast nvim_eval_statusline()).
        // Can't process deferred events in a fast callback (e.g. vim.ui_attach() "msg_show").
        crate::os::time::os_sleep(msec.max(0) as u64);
        return;
    }

    if hide_cursor {
        ui_busy_start();
    }

    ui_flush();
    let events = loop_queues(crate::event::r#loop::main_loop()).events.get();
    let timeout_ms = msec;
    let start = if timeout_ms >= 0 { os_hrtime() } else { 0 };
    let mut remaining = timeout_ms;
    let mut expired = false;
    while !input_state().got_int.get() && !expired {
        if !events.is_null() && !multiqueue_empty(events.borrow()) {
            multiqueue_process_events(events);
        } else {
            loop_poll_events(crate::event::r#loop::main_loop(), remaining);
        }
        if timeout_ms >= 0 {
            remaining = timeout_ms - ((os_hrtime() - start) / 1_000_000) as i64;
            expired = remaining <= 0;
        }
    }

    if hide_cursor {
        ui_busy_stop();
    }
}

fn ex_winsize(eap: &mut Exarg) {
    let arg_bytes = eap.arg.as_bytes();
    if !arg_bytes.first().is_some_and(u8::is_ascii_digit) {
        let _ = semsg!(gettext(E_INVARG2), eap.arg.as_cstr());
        return;
    }
    let mut rem = arg_bytes;
    let w = getdigits_int(&mut rem, false, 10);
    rem = skipwhite_slice(rem);
    let has_h = !rem.is_empty();
    let h = getdigits_int(&mut rem, false, 10);
    if has_h && rem.is_empty() {
        screen_resize(w, h);
    } else {
        let _ = emsg(gettext(c"E465: :winsize requires two number arguments"));
    }
}

fn ex_wincmd(eap: &mut Exarg) {
    let mut xchar: i32 = 0;
    let mut p: crate::option_vars::RcSlice;

    if eap.arg.first_byte() == b'g' || eap.arg.first_byte() == CTRL_G {
        let next_b = eap.arg.as_bytes().get(1).copied().unwrap_or(0);
        if next_b == 0 {
            let _ = emsg(gettext(E_INVARG));
            return;
        }
        xchar = i32::from(next_b);
        p = eap.arg.wrapping_add(2);
    } else {
        p = eap.arg.wrapping_add(1);
    }

    eap.nextcmd = p.advance_to_opt_slice(check_nextcmd(p.as_bytes()));
    p = p.skipwhite();
    if !(p).is_empty() && (p).first_byte() != b'"' && eap.nextcmd.is_null() {
        let _ = emsg(gettext(E_INVARG));
    } else if !eap.skip {
        workspace_state()
            .postponed_split_flags
            .set(cmdline_state().cmod_split());
        workspace_state()
            .postponed_split_tab
            .set(cmdline_state().cmod_tab());
        do_window(
            i32::from(eap.arg.first_byte()),
            if eap.addr_count > 0 { eap.line2 } else { 0 },
            xchar,
        );
        workspace_state().postponed_split_flags.set(0);
        workspace_state().postponed_split_tab.set(0);
    }
}

fn ex_operators(eap: &mut Exarg) {
    let mut oa = Oparg::new();
    oa.regname = eap.regname;
    oa.start.lnum = eap.line1;
    oa.end.lnum = eap.line2;
    oa.line_count = eap.line2 - eap.line1 + 1;
    oa.motion_type = MT_LINE_WISE;
    edit_state().virtual_op.set(K_FALSE);
    if eap.cmdidx != Cmdidx::CmdYank {
        setpcmark();
        curwin().w_cursor.set_lnum(eap.line1);
        beginline(BL_SOL | BL_FIX);
    }

    if edit_state().visual_global.active.get() {
        end_visual_mode();
    }

    if eap.cmdidx == Cmdidx::CmdDelete {
        oa.op_type = OP_DELETE;
        op_delete(&mut oa);
    } else if eap.cmdidx == Cmdidx::CmdYank {
        oa.op_type = OP_YANK;
        op_yank(&mut oa, true);
    } else {
        if (eap.cmdidx == Cmdidx::CmdRshift) ^ (curwin().w_onebuf_opt.wo_rl.get()) {
            oa.op_type = OP_RSHIFT;
        } else {
            oa.op_type = OP_LSHIFT;
        }
        op_shift(&mut oa, false, eap.amount);
    }
    edit_state().virtual_op.set(K_NONE);
    ex_may_print(eap);
}

fn ex_put(eap: &mut Exarg) {
    if eap.line2 == 0 {
        eap.line2 = 1;
        eap.forceit = true;
    }
    curwin().w_cursor.set_lnum(eap.line2);
    check_cursor_col(&curwin());
    do_put(
        eap.regname,
        None,
        if eap.forceit { BACKWARD } else { FORWARD },
        1,
        PUT_LINE | PUT_CURSLINE,
    );
}

fn ex_iput(eap: &mut Exarg) {
    if eap.line2 == 0 {
        eap.line2 = 1;
        eap.forceit = true;
    }
    curwin().w_cursor.set_lnum(eap.line2);
    check_cursor_col(&curwin());
    do_put(
        eap.regname,
        None,
        if eap.forceit { BACKWARD } else { FORWARD },
        1,
        PUT_LINE | PUT_CURSLINE | PUT_FIXINDENT,
    );
}

fn ex_copymove(eap: &mut Exarg) {
    let mut errormsg: Option<std::borrow::Cow<'static, std::ffi::CStr>> = None;
    let addr_type = eap.addr_type;
    let base_arg = eap.arg.clone();
    let mut arg_opt = (!base_arg.is_null()).then(|| base_arg.as_bytes());
    let n = get_address(
        Some(eap),
        &mut arg_opt,
        addr_type,
        false,
        false,
        0,
        1,
        &mut errormsg,
    );
    eap.arg = base_arg.advance_to_opt_slice(arg_opt);
    if eap.arg.is_null() {
        if let Some(msg) = errormsg {
            let _ = emsg(&msg);
        }
        eap.nextcmd = crate::option_vars::RcSlice::NULL;
        return;
    }
    get_flags(eap);

    if eap.arg.first_byte() != 0 {
        semsg!(gettext(E_TRAILING_ARG), eap.arg);
        return;
    }

    if n == MAXLNUM || n < 0 || n > curbuf().b_ml.ml_line_count.get() {
        let _ = emsg(gettext(E_INVRANGE));
        return;
    }

    if eap.cmdidx == Cmdidx::CmdMove {
        if !do_move(eap.line1, eap.line2, n) {
            return;
        }
    } else {
        ex_copy(eap.line1, eap.line2, n);
    }
    u_clearline(&curbuf());
    beginline(BL_SOL | BL_FIX);
    ex_may_print(eap);
}

pub fn ex_may_print(eap: &mut Exarg) {
    if eap.flags != 0 {
        print_line(
            curwin().w_cursor.get().lnum,
            (eap.flags & EXFLAG_NR) != 0,
            (eap.flags & EXFLAG_LIST) != 0,
            true,
        );
    }
}

fn ex_join(eap: &mut Exarg) {
    curwin().w_cursor.set_lnum(eap.line1);
    if eap.line1 == eap.line2 {
        if eap.addr_count >= 2 {
            return;
        }
        if eap.line2 == curbuf().b_ml.ml_line_count.get() {
            beep_flush();
            return;
        }
        eap.line2 += 1;
    }
    do_join(
        ((eap.line2 as isize) - (eap.line1 as isize) + 1) as usize,
        !eap.forceit,
        true,
        true,
        true,
    );
    beginline(BL_WHITE | BL_FIX);
    ex_may_print(eap);
}

fn ex_at(eap: &mut Exarg) {
    let prev_len = input_state().typebuf.tb_len.get();

    curwin().w_cursor.set_lnum(eap.line2);
    check_cursor_col(&curwin());

    let mut c = i32::from(eap.arg.first_byte());
    if c == 0 {
        c = b'@' as i32;
    }

    if !do_execreg(
        c,
        true,
        crate::strings::vim_haschr(&opt_vars().p_cpo.as_cstr(), K_CPO_EXECBUF),
        true,
    ) {
        beep_flush();
        return;
    }

    let save_efr = input_state().exec_from_reg.get();
    input_state().exec_from_reg.set(true);

    while !stuff_empty() || input_state().typebuf.tb_len.get() > prev_len {
        do_cmdline(None, LineGetter::ExLine, DOCMD_NOWAIT | DOCMD_VERBOSE);
    }

    input_state().exec_from_reg.set(save_efr);
}

fn ex_bang(eap: &mut Exarg) {
    do_bang(eap.addr_count, eap, eap.forceit, true, true);
}

fn ex_undo(eap: &mut Exarg) {
    if eap.addr_count != 1 {
        if eap.forceit {
            u_undo_and_forget(1, true);
        } else {
            u_undo(1);
        }
        return;
    }

    let step = eap.line2;

    if eap.forceit {
        if step >= curbuf().b_u_seq_cur.get() {
            let _ = emsg(gettext(E_UNDOBANG_CANNOT_REDO_OR_MOVE_BRANCH));
            return;
        }
        let mut uhp = curbuf().b_u_curhead.get().or(curbuf().b_u_newhead.get());
        let mut count: i32 = 0;
        while let Some(uh) = uhp
            && with_uhp(&curbuf(), uh, |h| h.uh_seq > step)
        {
            uhp = with_uhp(&curbuf(), uh, |h| h.uh_next);
            count += 1;
        }
        if step != 0 && uhp.is_none_or(|uh| with_uhp(&curbuf(), uh, |h| h.uh_seq < step)) {
            let _ = emsg(gettext(E_UNDOBANG_CANNOT_REDO_OR_MOVE_BRANCH));
            return;
        }
        u_undo_and_forget(count, true);
    } else {
        undo_time(step, UndoTimeUnit::Absolute);
    }
}

fn ex_wundo(eap: &mut Exarg) {
    let mut hash = [0u8; UNDO_HASH_SIZE];
    u_compute_hash(&curbuf(), &mut hash);
    u_write_undo(eap.arg.as_opt_cstr(), eap.forceit, &curbuf(), &hash);
}

fn ex_rundo(eap: &mut Exarg) {
    let mut hash = [0u8; UNDO_HASH_SIZE];
    u_compute_hash(&curbuf(), &mut hash);
    u_read_undo(eap.arg.as_opt_cstr(), &hash, None);
}

fn ex_redo(_eap: &mut Exarg) {
    u_redo(1);
}

fn ex_later(eap: &mut Exarg) {
    let mut count: i32 = 0;
    let mut unit = UndoTimeUnit::Changes;
    let mut p = eap.arg.clone();

    if (p).is_empty() {
        count = 1;
    } else if ascii_isdigit((p).first_byte()) {
        let step = {
            let p_bytes = p.as_bytes();
            let mut rem = p_bytes;
            count = getdigits_int(&mut rem, false, 0);
            p_bytes.len() - rem.len()
        };
        p = p.wrapping_add(step);
        match (p).first_byte() {
            b's' => {
                p = p.wrapping_add(1);
                unit = UndoTimeUnit::Seconds;
            }
            b'm' => {
                p = p.wrapping_add(1);
                unit = UndoTimeUnit::Seconds;
                count *= 60;
            }
            b'h' => {
                p = p.wrapping_add(1);
                unit = UndoTimeUnit::Seconds;
                count *= 60 * 60;
            }
            b'd' => {
                p = p.wrapping_add(1);
                unit = UndoTimeUnit::Seconds;
                count *= 24 * 60 * 60;
            }
            b'f' => {
                p = p.wrapping_add(1);
                unit = UndoTimeUnit::Writes;
            }
            _ => {}
        }
    }

    if !(p).is_empty() {
        let _ = semsg!(gettext(E_INVARG2), eap.arg);
    } else {
        undo_time(
            if eap.cmdidx == Cmdidx::CmdEarlier {
                -count
            } else {
                count
            },
            unit,
        );
    }
}

fn ex_redir(eap: &mut Exarg) {
    let arg_base = &eap.arg;
    let arg_bytes = (arg_base).as_bytes();

    if arg_bytes.eq_ignore_ascii_case(b"END") {
        close_redir();
    } else if let Some(after_gt) = arg_bytes.strip_prefix(b">") {
        let (mode, rem) = if let Some(after_gt2) = after_gt.strip_prefix(b">") {
            (c"a", after_gt2)
        } else {
            (c"w", after_gt)
        };
        let rem = skipwhite_slice(rem);
        let arg = arg_base.wrapping_add(arg_bytes.len() - rem.len());

        close_redir();

        let fname = expand_env_save((arg).as_cstr());
        let fd = open_exfile(fname.as_bytes(), eap.forceit, mode);
        msg_state().set_redir_fd(fd);
    } else if let Some(mut rem) = arg_bytes.strip_prefix(b"@") {
        close_redir();
        if let Some((&reg_b, rest)) = rem.split_first()
            && valid_yank_reg(i32::from(reg_b), true)
            && reg_b != b'_'
        {
            msg_state().redir_reg.set(i32::from(reg_b));
            rem = rest;
            if let Some(after_gt2) = rem.strip_prefix(b">>") {
                rem = after_gt2;
            } else {
                if let Some(after_gt) = rem.strip_prefix(b">") {
                    rem = after_gt;
                }
                if rem.is_empty() && !ascii_isupper(msg_state().redir_reg.get()) {
                    write_reg_contents(msg_state().redir_reg.get(), b"", 0, false);
                }
            }
        }
        if !rem.is_empty() {
            msg_state().redir_reg.set(0);
            let _ = semsg!(gettext(E_INVARG2), eap.arg);
        }
    } else if let Some(after_arrow) = arg_bytes.strip_prefix(b"=>") {
        close_redir();
        let (append, rem) = if let Some(after_gt) = after_arrow.strip_prefix(b">") {
            (true, after_gt)
        } else {
            (false, after_arrow)
        };
        let rem = skipwhite_slice(rem);
        let arg = arg_base.wrapping_add(arg_bytes.len() - rem.len());

        if var_redir_start((arg).as_cstr(), append) {
            msg_state().redir_vname.set(true);
        }
    } else {
        let _ = semsg!(gettext(E_INVARG2), eap.arg);
    }

    if has_redir_fd() || msg_state().redir_reg.get() != 0 || msg_state().redir_vname.get() {
        msg_state().redir_off.set(false);
    }
}

fn ex_redraw(eap: &mut Exarg) {
    if cmdline_state().cmdpreview.get() {
        return;
    }
    let r = screen_state().redrawing_disabled.get();
    let p = opt_vars().p_lz.get();

    screen_state().redrawing_disabled.set(0);
    opt_vars().p_lz.set(false);
    validate_cursor(&curwin());
    update_topline(&curwin());
    if eap.forceit {
        redraw_all_later(UPD_NOT_VALID);
        cmdline_state().redraw_cmdline.set(true);
    } else if edit_state().visual_global.active.get() {
        redraw_curbuf_later(UPD_INVERTED);
    }
    if edit_state().state_global.get() != crate::state::MODE_HITRETURN {
        msg_state().need_wait_return.set(false);
    }
    let redrawn = update_screen();
    if screen_state().need_maketitle.get() {
        maketitle();
    }
    screen_state().redrawing_disabled.set(r);
    opt_vars().p_lz.set(p);

    if redrawn {
        msg_state().msg_didout.set(false);
        msg_state().msg_col.set(0);
    }

    ui_flush();
}

fn ex_redrawstatus(eap: &mut Exarg) {
    if cmdline_state().cmdpreview.get() {
        return;
    }
    let r = screen_state().redrawing_disabled.get();
    let p = opt_vars().p_lz.get();

    if eap.forceit {
        status_redraw_all();
    } else {
        status_redraw_curbuf();
    }

    screen_state().redrawing_disabled.set(0);
    opt_vars().p_lz.set(false);
    if (edit_state().state_global.get() & MODE_CMDLINE) != 0 {
        redraw_statuslines();
    } else {
        if edit_state().visual_global.active.get() {
            redraw_curbuf_later(UPD_INVERTED);
        }
        update_screen();
    }
    screen_state().redrawing_disabled.set(r);
    opt_vars().p_lz.set(p);
    ui_flush();
}

fn ex_redrawtabline(_eap: &mut Exarg) {
    let r = screen_state().redrawing_disabled.get();
    let p = opt_vars().p_lz.get();

    screen_state().redrawing_disabled.set(0);
    opt_vars().p_lz.set(false);

    draw_tabline();

    screen_state().redrawing_disabled.set(r);
    opt_vars().p_lz.set(p);
    ui_flush();
}

fn close_redir() {
    msg_state().set_redir_fd(None);
    msg_state().redir_reg.set(0);
    if msg_state().redir_vname.get() {
        var_redir_stop();
        msg_state().redir_vname.set(false);
    }
}

pub fn vim_mkdir_emsg(name: &[u8], prot: i32) -> bool {
    let name_cstr = bytes_to_cstring(crate::memory::bytes_until_nul(name));
    let ret = os_mkdir(&name_cstr, prot);
    if ret != 0 {
        let _ = semsg!(gettext(E_MKDIR), &name_cstr, uv_strerror(ret));
        return false;
    }
    true
}

pub fn open_exfile(fname: &[u8], forceit: bool, mode: &std::ffi::CStr) -> Option<CFile> {
    let fname_cstr = bytes_to_cstring(crate::memory::bytes_until_nul(fname));
    #[cfg(unix)]
    if os_isdir(&fname_cstr) {
        let _ = semsg!(gettext(E_ISADIR2), &fname_cstr);
        return None;
    }

    if !forceit && mode.to_bytes().first() != Some(&b'a') && os_path_exists(&fname_cstr) {
        let _ = semsg!(
            gettext(c"E189: \"%s\" exists (add ! to override)"),
            &fname_cstr
        );
        return None;
    }

    let fd = CFile::open(&fname_cstr, mode);
    if fd.is_none() {
        let _ = semsg!(
            gettext(c"E190: Cannot open \"%s\" for writing"),
            &fname_cstr
        );
    }
    fd
}

fn ex_mark(eap: &mut Exarg) {
    if eap.arg.is_empty() {
        let _ = emsg(gettext(E_ARGREQ));
        return;
    }
    if eap.arg.len() > 1 {
        let _ = semsg!(gettext(E_TRAILING_ARG), eap.arg);
        return;
    }

    let pos = curwin().w_cursor.get();
    curwin().w_cursor.set_lnum(eap.line2);
    beginline(BL_WHITE | BL_FIX);
    if !setmark(i32::from(eap.arg.first_byte())) {
        let _ = emsg(gettext(
            c"E191: Argument must be a letter or forward/backward quote",
        ));
    }
    curwin().w_cursor.set(pos);
}

pub fn update_topline_cursor() {
    check_cursor(&curwin());
    update_topline(&curwin());
    if !curwin().w_onebuf_opt.wo_wrap.get() {
        validate_cursor(&curwin());
    }
    update_curswant();
}

pub fn save_current_state(sst: &mut SaveState) {
    sst.save_msg_scroll = msg_state().msg_scroll.get();
    sst.save_restart_edit = edit_state().restart_edit.get();
    sst.save_msg_didout = msg_state().msg_didout.get();
    sst.save_state = edit_state().state_global.get();
    sst.save_finish_op = edit_state().finish_op.get();
    sst.save_opcount = edit_state().opcount.get();
    sst.save_reg_executing = input_state().reg_executing.get();
    sst.save_pending_end_reg_executing = input_state().pending_end_reg_executing.get();

    msg_state().msg_scroll.set(0);
    edit_state().restart_edit.set(0);

    save_typeahead(&mut sst.tabuf);
}

pub fn restore_current_state(sst: &mut SaveState) {
    restore_typeahead(&mut sst.tabuf);

    msg_state().msg_scroll.set(sst.save_msg_scroll);
    if edit_state().force_restart_edit.get() {
        edit_state().force_restart_edit.set(false);
    } else {
        edit_state().restart_edit.set(sst.save_restart_edit);
    }
    edit_state().finish_op.set(sst.save_finish_op);
    edit_state().opcount.set(sst.save_opcount);
    input_state().reg_executing.set(sst.save_reg_executing);
    input_state()
        .pending_end_reg_executing
        .set(sst.save_pending_end_reg_executing);

    msg_state()
        .msg_didout
        .set(msg_state().msg_didout.get() | (sst.save_msg_didout));

    edit_state().state_global.set(sst.save_state);
    // The keys may have changed the mode: update the mouse and cursor shape.
    setmouse();
}

pub fn expr_map_locked() -> bool {
    input_state().expr_map_lock.get() > 0 && (curbuf().b_flags.get() & BF_DUMMY) == 0
}

fn ex_normal(eap: &mut Exarg) {
    if !curbuf().terminal.get().is_null() && (edit_state().state_global.get() & MODE_TERMINAL) != 0
    {
        let _ = emsg(c"Can't re-enter normal mode from terminal mode");
        return;
    }

    if expr_map_locked() {
        let _ = emsg(gettext(E_SECURE));
        return;
    }

    if OptInt::from(input_state().ex_normal_busy.get()) >= opt_vars().p_mmd.get() {
        let _ = emsg(gettext(c"E192: Recursive use of :normal too deep"));
        return;
    }

    let mut len: usize = 0;
    let mut p = eap.arg.clone();
    while !(p).is_empty() {
        let mut l = utfc_ptr2len(&p) - 1;
        while l > 0 {
            p = p.wrapping_add(1);
            if ((p).first_byte()) == K_SPECIAL {
                len += 2;
            }
            l -= 1;
        }
        p = p.wrapping_add(1);
    }
    let mut arg_vec: Option<Vec<u8>> = None;
    if len > 0 {
        let mut v = Vec::with_capacity(eap.arg.len() + len + 1);
        p = eap.arg.clone();
        while !(p).is_empty() {
            v.push((p).first_byte());
            let mut l = utfc_ptr2len(&p) - 1;
            while l > 0 {
                p = p.wrapping_add(1);
                let b = (p).first_byte();
                v.push(b);
                if b == K_SPECIAL {
                    v.push(KS_SPECIAL);
                    v.push(KE_FILLER);
                }
                l -= 1;
            }
            p = p.wrapping_add(1);
        }
        v.push(0);
        arg_vec = Some(v);
    }

    input_state()
        .ex_normal_busy
        .set(input_state().ex_normal_busy.get() + (1));
    let mut save_state = SaveState::new();
    save_current_state(&mut save_state);

    loop {
        if eap.addr_count != 0 {
            curwin().w_cursor.set_lnum(eap.line1);
            eap.line1 += 1;
            curwin().w_cursor.set_col(0);
            check_cursor_moved(&curwin());
        }

        exec_normal_cmd(
            arg_vec
                .as_ref()
                .map_or_else(|| eap.arg.as_bytes(), |v| &v[..v.len().saturating_sub(1)]),
            if eap.forceit { REMAP_NONE } else { REMAP_YES },
            false,
        );

        if !(eap.addr_count > 0 && eap.line1 <= eap.line2 && !input_state().got_int.get()) {
            break;
        }
    }

    update_topline_cursor();
    restore_current_state(&mut save_state);
    input_state()
        .ex_normal_busy
        .set(input_state().ex_normal_busy.get() - (1));
    // The keys reported each mode they entered: report the return to the caller's mode.
    // Not in restore_current_state(): the multicursor sandbox restores more state after it.
    may_trigger_modechanged();

    drop(arg_vec);
}

fn ex_startinsert(eap: &mut Exarg) {
    if !curbuf().b_p_ma.get() && curbuf().terminal.get().is_null() {
        let _ = emsg(gettext(E_MODIFIABLE));
        return;
    }
    if eap.forceit {
        if curwin().w_cursor.get().lnum == 0 {
            curwin().w_cursor.set_lnum(1);
        }
        set_cursor_for_append_to_line();
    }

    if (edit_state().state_global.get() & MODE_INSERT) != 0 {
        return;
    }

    if eap.cmdidx == Cmdidx::CmdStartinsert {
        edit_state().restart_edit.set(b'a' as i32);
    } else if eap.cmdidx == Cmdidx::CmdStartreplace {
        edit_state().restart_edit.set(b'R' as i32);
    } else {
        edit_state().restart_edit.set(b'V' as i32);
    }

    if !eap.forceit {
        if eap.cmdidx == Cmdidx::CmdStartinsert {
            edit_state().restart_edit.set(b'i' as i32);
        }
        curwin().w_curswant.set(0);
    }

    if edit_state().visual_global.active.get() {
        showmode();
    }
}

fn ex_stopinsert(_eap: &mut Exarg) {
    edit_state().restart_edit.set(0);
    edit_state().ins_global.stop_insert_mode.set(true);
    clearmode();
}

pub fn exec_normal_cmd(cmd: &[u8], remap: i32, silent: bool) {
    let cmd_cstr = bytes_to_cstring(crate::memory::bytes_until_nul(cmd));
    let _ = ins_typebuf(&cmd_cstr, remap, 0, true, silent);
    exec_normal(false, false);
}

pub fn exec_normal(was_typed: bool, use_vpeekc: bool) {
    let mut oa = Oparg::new();
    edit_state().finish_op.set(false);
    while (!stuff_empty()
        || ((was_typed || !typebuf_typed()) && input_state().typebuf.tb_len.get() > 0)
        || (use_vpeekc && {
            let c = vpeekc();
            c != 0 && c != i32::from(CTRL_C_CONST)
        }))
        && !input_state().got_int.get()
    {
        update_topline_cursor();
        normal_cmd(&mut oa, true);
    }
}

fn ex_checkpath(eap: &mut Exarg) {
    find_pattern_in_path(
        &[],
        0,
        false,
        false,
        CHECK_PATH,
        1,
        if eap.forceit {
            ACTION_SHOW_ALL
        } else {
            ACTION_SHOW
        },
        1,
        MAXLNUM,
        eap.forceit,
        false,
    );
}

fn ex_psearch(eap: &mut Exarg) {
    search_state()
        .g_do_tagpreview
        .set(opt_vars().p_pvh.get() as i32);
    ex_findpat(eap);
    search_state().g_do_tagpreview.set(0);
}

fn ex_findpat(eap: &mut Exarg) {
    let mut whole = true;
    let cname = CMDNAMES[eap.cmdidx as usize].cmd_name.to_bytes();
    let action = match cname[2] {
        b'e' => {
            if cname[0] == b'p' {
                ACTION_GOTO
            } else {
                ACTION_SHOW
            }
        }
        b'i' => ACTION_SHOW_ALL,
        b'u' => ACTION_GOTO,
        _ => ACTION_SPLIT,
    };

    let mut n: i32 = 1;
    if ascii_isdigit(eap.arg.first_byte()) {
        let step = {
            let arg_bytes = eap.arg.as_bytes();
            let mut rem = arg_bytes;
            n = getdigits_int(&mut rem, false, 0);
            let rem = skipwhite_slice(rem);
            arg_bytes.len() - rem.len()
        };
        eap.arg = eap.arg.wrapping_add(step);
    }
    if eap.arg.first_byte() == b'/' {
        whole = false;
        eap.arg = eap.arg.wrapping_add(1);
        let pat_len = {
            let arg_bytes = eap.arg.as_bytes();
            let p_rem = skip_regexp(arg_bytes, b'/' as i32, i32::from(opt_vars().p_magic.get()));
            arg_bytes.len() - p_rem.len()
        };
        if eap.arg.byte_at(pat_len) != 0 {
            eap.set_arg_byte(pat_len, NUL as u8);
            let p = eap.arg.wrapping_add(pat_len + 1).skipwhite();

            if ends_excmd(i32::from(p.first_byte())) == 0 {
                eap.errmsg = Some(ex_errmsg(E_TRAILING_ARG, p.as_cstr()));
            } else {
                eap.nextcmd = p.advance_to_opt_slice(check_nextcmd(p.as_bytes()));
            }
        }
    }
    if !eap.skip {
        find_pattern_in_path(
            eap.arg.as_bytes(),
            0,
            whole,
            !eap.forceit,
            if eap.cmd.first_byte() == b'd' {
                FIND_DEFINE
            } else {
                FIND_ANY
            },
            n,
            action,
            eap.line1,
            eap.line2,
            eap.forceit,
            false,
        );
    }
}

fn ex_ptag(eap: &mut Exarg) {
    search_state()
        .g_do_tagpreview
        .set(opt_vars().p_pvh.get() as i32);
    ex_tag_cmd(
        eap,
        crate::memory::CStrSubslice::advance(CMDNAMES[eap.cmdidx as usize].cmd_name, 1),
    );
}

fn ex_pedit(eap: &mut Exarg) {
    let curwin_save = curwin();
    prepare_preview_window();
    do_exedit(eap, None);
    back_to_current_window(curwin_save.opt());
}

fn ex_pbuffer(eap: &mut Exarg) {
    let curwin_save = curwin();
    prepare_preview_window();
    do_exbuffer(eap);
    back_to_current_window(curwin_save.opt());
}

fn prepare_preview_window() {
    search_state()
        .g_do_tagpreview
        .set(opt_vars().p_pvh.get() as i32);
    prepare_tagpreview(true, !opt_vars().p_pvp.is_empty());
}

fn back_to_current_window(curwin_save: Option<&WinInfoInfo>) {
    let curwin_save = crate::globals::WinPtr::from(curwin_save);
    if curwin() != curwin_save && win_valid(curwin_save.opt()) {
        validate_cursor(&curwin());
        redraw_later(Some(&crate::globals::curwin()), UPD_VALID);
        win_enter(curwin_save.borrow(), true);
    }
    search_state().g_do_tagpreview.set(0);
}

fn ex_stag(eap: &mut Exarg) {
    workspace_state().postponed_split.set(-1);
    workspace_state()
        .postponed_split_flags
        .set(cmdline_state().cmod_split());
    workspace_state()
        .postponed_split_tab
        .set(cmdline_state().cmod_tab());
    ex_tag_cmd(
        eap,
        crate::memory::CStrSubslice::advance(CMDNAMES[eap.cmdidx as usize].cmd_name, 1),
    );
    workspace_state().postponed_split_flags.set(0);
    workspace_state().postponed_split_tab.set(0);
}

fn ex_tag(eap: &mut Exarg) {
    ex_tag_cmd(eap, CMDNAMES[eap.cmdidx as usize].cmd_name);
}

fn ex_tag_cmd(eap: &mut Exarg, name: &CStr) {
    let name_bytes = name.to_bytes();
    let mut cmd = match name_bytes.get(1).copied().unwrap_or(0) {
        b'j' => DT_JUMP,
        b's' => DT_SELECT,
        b'p' | b'N' => DT_PREV,
        b'n' => DT_NEXT,
        b'o' => DT_POP,
        b'f' | b'r' => DT_FIRST,
        b'l' => DT_LAST,
        _ => DT_TAG,
    };

    if name_bytes.first() == Some(&b'l') {
        cmd = DT_LTAG;
    }

    do_tag(
        Some(&*eap),
        eap.arg.as_cstr(),
        cmd,
        if eap.addr_count > 0 { eap.line2 } else { 1 },
        eap.forceit,
        true,
    );
}

const SPEC_PERC: isize = 0;
const SPEC_HASH: isize = 1;
const SPEC_CWORD: isize = 2;
const SPEC_CCWORD: isize = 3;
const SPEC_CEXPR: isize = 4;
const SPEC_CFILE: isize = 5;
const SPEC_SFILE: isize = 6;
const SPEC_SLNUM: isize = 7;
const SPEC_STACK: isize = 8;
const SPEC_SCRIPT: isize = 9;
const SPEC_AFILE: isize = 10;
const SPEC_ABUF: isize = 11;
const SPEC_AMATCH: isize = 12;
const SPEC_SFLNUM: isize = 13;
const SPEC_SID: isize = 14;

pub fn find_cmdline_var(src_bytes: &[u8], usedlen: &mut usize) -> Option<isize> {
    const SPEC_STR: [&CStr; 15] = [
        c"%",
        c"#",
        c"<cword>",
        c"<cWORD>",
        c"<cexpr>",
        c"<cfile>",
        c"<sfile>",
        c"<slnum>",
        c"<stack>",
        c"<script>",
        c"<afile>",
        c"<abuf>",
        c"<amatch>",
        c"<sflnum>",
        c"<SID>",
    ];

    for (i, s) in SPEC_STR.iter().enumerate() {
        let s_bytes = s.to_bytes();
        if src_bytes.starts_with(s_bytes) {
            *usedlen = s_bytes.len();
            return Some(i as isize);
        }
    }
    None
}

pub fn eval_vars(
    src_buf: &mut [u8],
    src_off: usize,
    usedlen: &mut usize,
    lnump: Option<&mut Linenr>,
    errormsg: &mut Option<std::borrow::Cow<'static, std::ffi::CStr>>,
    mut escaped: Option<&mut bool>,
    empty_is_error: bool,
) -> Option<std::ffi::CString> {
    let resultbuf: Option<Vec<u8>>;
    let mut resultlen: usize;
    let mut valid = VALID_HEAD | VALID_PATH;
    let mut tilde_file = false;
    let mut skip_mod = false;
    let mut strbuf = [0u8; 30];
    let mut use_shellslash = false;
    let arg_all_cstr: Option<std::ffi::CString>;

    *errormsg = None;
    if let Some(escaped) = escaped.as_deref_mut() {
        *escaped = false;
    }

    let Some(spec_idx) = find_cmdline_var(
        crate::memory::bytes_until_nul(&src_buf[src_off..]),
        &mut *usedlen,
    ) else {
        *usedlen = 1;
        return None;
    };

    if src_off > 0 && src_buf[src_off - 1] == b'\\' {
        *usedlen = 0;
        let tail_len = crate::memory::bytes_until_nul(&src_buf[src_off..]).len();
        src_buf.copy_within(src_off..=src_off + tail_len, src_off - 1);
        return None;
    }

    if spec_idx == SPEC_CWORD || spec_idx == SPEC_CCWORD || spec_idx == SPEC_CEXPR {
        let find_type = if spec_idx == SPEC_CWORD {
            FIND_IDENT | FIND_STRING
        } else if spec_idx == SPEC_CEXPR {
            FIND_IDENT | FIND_STRING | FIND_EVAL
        } else {
            FIND_STRING
        };
        let ident = find_ident_under_cursor(find_type, None);
        if ident.is_empty() {
            *errormsg = Some(std::borrow::Cow::Borrowed(c""));
            return None;
        }
        return Some(bytes_to_cstring(&ident));
    } else {
        let mut result_cstr: Option<&CStr> = None;
        let oldfile_cow;
        let fname_rc;
        match spec_idx {
            SPEC_PERC => {
                if let Some(f) = curbuf().fname_opt() {
                    tilde_file = f.to_bytes() == b"~";
                    fname_rc = f;
                    result_cstr = Some(&fname_rc);
                } else {
                    result_cstr = Some(c"");
                    valid = 0;
                }
                use_shellslash = true;
            }
            SPEC_HASH => {
                let src_bytes = crate::memory::bytes_until_nul(&src_buf[src_off..]);
                if src_bytes.get(1) == Some(&b'#') {
                    arg_all_cstr = Some(arg_all());
                    result_cstr = arg_all_cstr.as_deref();
                    *usedlen = 2;
                    if let Some(escaped) = escaped {
                        *escaped = true;
                    }
                    skip_mod = true;
                } else {
                    use_shellslash = true;
                    let is_lt = src_bytes.get(1) == Some(&b'<');
                    let s_start = 1 + usize::from(is_lt);
                    let mut rem = src_bytes.get(s_start..).unwrap_or(&[]);
                    let i = getdigits_int(&mut rem, false, 0);
                    let mut end_idx = src_bytes.len() - rem.len();
                    if end_idx == 2 && src_bytes.get(1) == Some(&b'-') {
                        end_idx = 1;
                    }
                    *usedlen = end_idx;

                    if is_lt && i != 0 {
                        if *usedlen < 2 {
                            *usedlen = 1;
                            return None;
                        }
                        let Some(oldfile) =
                            tv_list_find_str(get_vim_var_list(VV_OLDFILES).as_deref(), i - 1)
                        else {
                            *errormsg = Some(std::borrow::Cow::Borrowed(c""));
                            return None;
                        };
                        oldfile_cow = oldfile;
                        result_cstr = Some(&oldfile_cow);
                    } else {
                        if i == 0 && is_lt && *usedlen > 1 {
                            *usedlen = 1;
                        }
                        let Some(buf) = buflist_findnr(i) else {
                            *errormsg = Some(std::borrow::Cow::Borrowed(gettext(
                                c"E194: No alternate file name to substitute for '#'",
                            )));
                            return None;
                        };
                        if let Some(lnump) = lnump {
                            *lnump = ECMD_LAST;
                        }
                        if let Some(f) = buf.fname_opt() {
                            tilde_file = f.to_bytes() == b"~";
                            fname_rc = f;
                            result_cstr = Some(&fname_rc);
                        } else {
                            result_cstr = Some(c"");
                            valid = 0;
                        }
                    }
                }
            }
            SPEC_CFILE => {
                let Some(cfile) = file_name_at_cursor(FNAME_MESS | FNAME_HYP, 1, None) else {
                    *errormsg = Some(std::borrow::Cow::Borrowed(c""));
                    return None;
                };
                resultbuf = Some(cfile.into_bytes_with_nul());
                result_cstr = resultbuf.as_deref().map(crate::memory::bytes_as_cstr);
            }
            SPEC_AFILE => {
                use_shellslash = !autocmd_state().autocmd_fname_full.get();
                if !autocmd_state().autocmd_fname_full.get()
                    && let Some(ref cur_fname) = autocmd_state().autocmd_fname.get()
                {
                    autocmd_state().autocmd_fname_full.set(true);
                    if let Some(full) = FullName_save(Some(cur_fname.as_bytes()), false) {
                        autocmd_state().autocmd_fname.set(Some(full));
                    }
                }
                let Some(af) = autocmd_state().autocmd_fname.get() else {
                    *errormsg = Some(std::borrow::Cow::Borrowed(gettext(
                        E_NO_AUTOCOMMAND_FILE_NAME_TO_SUBSTITUTE_FOR_AFILE,
                    )));
                    return None;
                };
                resultbuf = Some(af.into_bytes_with_nul());
                result_cstr = resultbuf.as_deref().and_then(|rb| {
                    let bytes = crate::memory::bytes_until_nul(rb);
                    let short = path_try_shorten_fname(Some(bytes))?;
                    Some(crate::memory::bytes_as_cstr(
                        &rb[bytes.len() - short.len()..],
                    ))
                });
            }
            SPEC_ABUF => {
                if autocmd_state().autocmd_bufnr.get() <= 0 {
                    *errormsg = Some(std::borrow::Cow::Borrowed(gettext(
                        E_NO_AUTOCOMMAND_BUFFER_NUMBER_TO_SUBSTITUTE_FOR_ABUF,
                    )));
                    return None;
                }
                let _ = format_to_buf!(&mut strbuf, c"%d", autocmd_state().autocmd_bufnr.get());
                result_cstr = Some(crate::memory::bytes_as_cstr(&strbuf));
            }
            SPEC_AMATCH => {
                let Some(am) = autocmd_state().autocmd_match.get() else {
                    *errormsg = Some(std::borrow::Cow::Borrowed(gettext(
                        E_NO_AUTOCOMMAND_MATCH_NAME_TO_SUBSTITUTE_FOR_AMATCH,
                    )));
                    return None;
                };
                resultbuf = Some(am.into_bytes_with_nul());
                result_cstr = resultbuf.as_deref().map(crate::memory::bytes_as_cstr);
            }
            SPEC_SFILE => {
                use_shellslash = true;
                let Some(sfile) = estack_sfile(ESTACK_SFILE) else {
                    *errormsg = Some(std::borrow::Cow::Borrowed(gettext(
                        E_NO_SOURCE_FILE_NAME_TO_SUBSTITUTE_FOR_SFILE,
                    )));
                    return None;
                };
                resultbuf = Some(sfile.into_bytes_with_nul());
                result_cstr = resultbuf.as_deref().map(crate::memory::bytes_as_cstr);
            }
            SPEC_STACK => {
                use_shellslash = true;
                let Some(stack) = estack_sfile(ESTACK_STACK) else {
                    *errormsg = Some(std::borrow::Cow::Borrowed(gettext(
                        E_NO_CALL_STACK_TO_SUBSTITUTE_FOR_STACK,
                    )));
                    return None;
                };
                resultbuf = Some(stack.into_bytes_with_nul());
                result_cstr = resultbuf.as_deref().map(crate::memory::bytes_as_cstr);
            }
            SPEC_SCRIPT => {
                use_shellslash = true;
                let Some(script) = estack_sfile(ESTACK_SCRIPT) else {
                    *errormsg = Some(std::borrow::Cow::Borrowed(gettext(
                        E_NO_SCRIPT_FILE_NAME_TO_SUBSTITUTE_FOR_SCRIPT,
                    )));
                    return None;
                };
                resultbuf = Some(script.into_bytes_with_nul());
                result_cstr = resultbuf.as_deref().map(crate::memory::bytes_as_cstr);
            }
            SPEC_SLNUM => {
                if sourcing_name().is_none() || sourcing_lnum() == 0 {
                    *errormsg = Some(std::borrow::Cow::Borrowed(gettext(
                        E_NO_LINE_NUMBER_TO_USE_FOR_SLNUM,
                    )));
                    return None;
                }
                let _ = format_to_buf!(&mut strbuf, c"%d", sourcing_lnum());
                result_cstr = Some(crate::memory::bytes_as_cstr(&strbuf));
            }
            SPEC_SFLNUM => {
                let sflnum = exc_state().current_sctx.get().sc_lnum + sourcing_lnum();
                if sflnum == 0 {
                    *errormsg = Some(std::borrow::Cow::Borrowed(gettext(
                        E_NO_LINE_NUMBER_TO_USE_FOR_SFLNUM,
                    )));
                    return None;
                }
                let _ = format_to_buf!(&mut strbuf, c"%d", sflnum);
                result_cstr = Some(crate::memory::bytes_as_cstr(&strbuf));
            }
            SPEC_SID => {
                if exc_state().current_sctx.get().sc_sid <= 0 {
                    *errormsg = Some(std::borrow::Cow::Borrowed(gettext(E_USINGSID)));
                    return None;
                }
                let _ = format_to_buf!(
                    &mut strbuf,
                    c"<SNR>%d_",
                    exc_state().current_sctx.get().sc_sid
                );
                result_cstr = Some(crate::memory::bytes_as_cstr(&strbuf));
            }
            _ => {
                *errormsg = Some(std::borrow::Cow::Borrowed(c""));
            }
        }

        let mut fbuf = result_cstr.unwrap_or(c"").to_bytes_with_nul().to_vec();
        resultlen = crate::memory::bytes_until_nul(&fbuf).len();
        let mut fname_off = 0usize;
        if src_buf.get(src_off + *usedlen) == Some(&b'<') {
            *usedlen += 1;
            let cur_bytes = &fbuf[..resultlen];
            let tail_off = resultlen - path_tail(cur_bytes).len();
            if let Some(dot_off) = cur_bytes
                .iter()
                .rposition(|&b| b == b'.')
                .filter(|&off| off >= tail_off)
            {
                resultlen = dot_off;
            }
        } else if !skip_mod {
            let src_bytes = crate::memory::bytes_until_nul(&src_buf[src_off..]);
            let mod_res = modify_fname(
                src_bytes,
                tilde_file,
                usedlen,
                &mut fbuf,
                &mut fname_off,
                &mut resultlen,
                use_shellslash,
            );
            if mod_res == -1 {
                *errormsg = Some(std::borrow::Cow::Borrowed(c""));
                return None;
            }
            valid |= mod_res;
        }
        if resultlen > 0 && valid == VALID_HEAD + VALID_PATH {
            return Some(bytes_to_cstring(
                &fbuf[fname_off..(fname_off + resultlen).min(fbuf.len())],
            ));
        }
    }

    if empty_is_error {
        if valid != VALID_HEAD + VALID_PATH {
            *errormsg = Some(std::borrow::Cow::Borrowed(gettext(
                c"E499: Empty file name for '%' or '#', only works with \":p:h\"",
            )));
        } else {
            *errormsg = Some(std::borrow::Cow::Borrowed(gettext(
                c"E500: Evaluates to an empty string",
            )));
        }
    }
    None
}

pub fn expand_sfile(arg: &[u8]) -> Option<std::ffi::CString> {
    let arg_bytes = crate::memory::bytes_until_nul(arg);
    let mut result_vec: Vec<u8> = Vec::with_capacity(arg_bytes.len() + 1);
    result_vec.extend_from_slice(arg_bytes);
    result_vec.push(0);
    let mut idx: usize = 0;

    while result_vec[idx] != 0 {
        if !result_vec[idx..].starts_with(b"<sfile>") {
            idx += 1;
        } else {
            let mut srclen: usize = 0;
            let mut errormsg: Option<std::borrow::Cow<'static, std::ffi::CStr>> = None;
            let repl = eval_vars(
                &mut result_vec,
                idx,
                &mut srclen,
                None,
                &mut errormsg,
                None,
                true,
            );
            if let Some(msg) = errormsg {
                if !msg.to_bytes().is_empty() {
                    let _ = emsg(&msg);
                }
                return None;
            }
            let Some(repl_cstr) = repl else {
                idx += srclen;
                continue;
            };
            let repl_bytes = repl_cstr.as_bytes();
            let tail_slice = &result_vec[(idx + srclen)..];
            let mut new_vec = Vec::with_capacity(idx + repl_bytes.len() + tail_slice.len());
            new_vec.extend_from_slice(&result_vec[..idx]);
            new_vec.extend_from_slice(repl_bytes);
            new_vec.extend_from_slice(tail_slice);
            result_vec = new_vec;
            idx += repl_bytes.len();
        }
    }

    Some(crate::memory::cstring_until_nul(&result_vec))
}

fn ex_shada(eap: &mut Exarg) {
    let save_shada = opt_vars().p_shada.clone();
    if opt_vars().p_shada.is_empty() {
        opt_vars().p_shada.set_option_cstr(c"'100");
    }
    if eap.cmdidx == Cmdidx::CmdRviminfo || eap.cmdidx == Cmdidx::CmdRshada {
        shada_read_everything(eap.arg.as_opt_cstr(), eap.forceit, false);
    } else {
        shada_write_file(eap.arg.as_opt_cstr(), eap.forceit);
    }
    opt_vars().p_shada.set(save_shada);
}

fn ex_filetype(eap: &mut Exarg) {
    if eap.arg.is_empty() {
        let _ = smsg!(
            0,
            c"filetype detection:%s  plugin:%s  indent:%s",
            if DOCMD_STATE.with(|s| s.filetype_detect.get()) == K_TRUE {
                c"ON"
            } else {
                c"OFF"
            },
            if DOCMD_STATE.with(|s| s.filetype_plugin.get()) == K_TRUE {
                if DOCMD_STATE.with(|s| s.filetype_detect.get()) == K_TRUE {
                    c"ON"
                } else {
                    c"(on)"
                }
            } else {
                c"OFF"
            },
            if DOCMD_STATE.with(|s| s.filetype_indent.get()) == K_TRUE {
                if DOCMD_STATE.with(|s| s.filetype_detect.get()) == K_TRUE {
                    c"ON"
                } else {
                    c"(on)"
                }
            } else {
                c"OFF"
            },
        );
        return;
    }

    let mut arg = eap.arg.clone();
    let mut plugin = false;
    let mut indent = false;

    loop {
        let arg_bytes = (arg).as_bytes();
        if arg_bytes.starts_with(b"plugin") {
            plugin = true;
            arg = arg.wrapping_add(6).skipwhite();
            continue;
        }
        if arg_bytes.starts_with(b"indent") {
            indent = true;
            arg = arg.wrapping_add(6).skipwhite();
            continue;
        }
        break;
    }

    if (arg).as_bytes() == b"on" || (arg).as_bytes() == b"detect" {
        if (arg).first_byte() == b'o' || DOCMD_STATE.with(|s| s.filetype_detect.get()) != K_TRUE {
            source_runtime(FILETYPE_FILE, DIP_ALL);
            DOCMD_STATE.with(|s| s.filetype_detect.set(K_TRUE));
            if plugin {
                source_runtime(FTPLUGIN_FILE, DIP_ALL);
                DOCMD_STATE.with(|s| s.filetype_plugin.set(K_TRUE));
            }
            if indent {
                source_runtime(INDENT_FILE, DIP_ALL);
                DOCMD_STATE.with(|s| s.filetype_indent.set(K_TRUE));
            }
        }
        if (arg).first_byte() == b'd' {
            do_doautocmd(c"filetypedetect BufRead", true, None);
            do_modelines(0);
        }
    } else if (arg).as_bytes() == b"off" {
        if plugin || indent {
            if plugin {
                source_runtime(FTPLUGOF_FILE, DIP_ALL);
                DOCMD_STATE.with(|s| s.filetype_plugin.set(K_FALSE));
            }
            if indent {
                source_runtime(INDOFF_FILE, DIP_ALL);
                DOCMD_STATE.with(|s| s.filetype_indent.set(K_FALSE));
            }
        } else {
            source_runtime(FTOFF_FILE, DIP_ALL);
            DOCMD_STATE.with(|s| s.filetype_detect.set(K_FALSE));
        }
    } else {
        let _ = semsg!(gettext(E_INVARG2), arg);
    }
}

pub fn ex_errmsg(
    msg: &std::ffi::CStr,
    arg: &std::ffi::CStr,
) -> std::borrow::Cow<'static, std::ffi::CStr> {
    let mut buf = [0u8; crate::eval::userfunc::MSG_BUF_LEN];
    let _ = format_to_buf!(&mut buf, gettext(msg), arg);
    std::borrow::Cow::Owned(crate::memory::bytes_as_cstr(&buf).to_owned())
}

pub fn filetype_plugin_enable() {
    if DOCMD_STATE.with(|s| s.filetype_plugin.get()) == K_NONE {
        source_runtime(FTPLUGIN_FILE, DIP_ALL);
        DOCMD_STATE.with(|s| s.filetype_plugin.set(K_TRUE));
    }
    if DOCMD_STATE.with(|s| s.filetype_indent.get()) == K_NONE {
        source_runtime(INDENT_FILE, DIP_ALL);
        DOCMD_STATE.with(|s| s.filetype_indent.set(K_TRUE));
    }
}

pub fn filetype_maybe_enable() {
    if DOCMD_STATE.with(|s| s.filetype_detect.get()) == K_NONE {
        source_runtime(FILETYPE_FILE, DIP_ALL);
        DOCMD_STATE.with(|s| s.filetype_detect.set(K_TRUE));
    }
}

fn ex_setfiletype(eap: &mut Exarg) {
    if curbuf().b_did_filetype.get() {
        return;
    }

    let mut arg = eap.arg.clone();
    if (arg).as_bytes().starts_with(b"FALLBACK ") {
        arg = arg.wrapping_add(9);
    }

    set_option_value_give_err(K_OPT_FILETYPE, cstr_as_obj((arg).as_opt_cstr()), OPT_LOCAL);
    if !arg.same_pos(&eap.arg) {
        curbuf().b_did_filetype.set(false);
    }
}

fn ex_digraphs(eap: &mut Exarg) {
    if !eap.arg.is_empty() {
        putdigraph(eap.arg.as_bytes());
    } else {
        listdigraphs(eap.forceit);
    }
}

pub fn set_no_hlsearch(flag: bool) {
    search_state().search_global.no_hlsearch.set(flag);
    set_vim_var_nr(
        VV_HLSEARCH,
        Varnumber::from(!search_state().search_global.no_hlsearch.get() && opt_vars().p_hls.get()),
    );
}

fn ex_nohlsearch(_eap: &mut Exarg) {
    set_no_hlsearch(true);
    redraw_all_later(UPD_SOME_VALID);
}

fn ex_fold(eap: &mut Exarg) {
    if fold_manual_allowed(true) {
        let start = CursorPos {
            lnum: eap.line1,
            col: 1,
            coladd: 0,
        };
        let end = CursorPos {
            lnum: eap.line2,
            col: 1,
            coladd: 0,
        };
        fold_create(&curwin(), start, end);
    }
}

fn ex_foldopen(eap: &mut Exarg) {
    let start = CursorPos {
        lnum: eap.line1,
        col: 1,
        coladd: 0,
    };
    let end = CursorPos {
        lnum: eap.line2,
        col: 1,
        coladd: 0,
    };
    op_fold_range(
        start,
        end,
        eap.cmdidx == Cmdidx::CmdFoldopen,
        eap.forceit,
        false,
    );
}

fn ex_folddo(eap: &mut Exarg) {
    let mut lnum = eap.line1;
    while lnum <= eap.line2 {
        if has_folding(&curwin(), lnum, None, None) == (eap.cmdidx == Cmdidx::CmdFolddoclosed) {
            ml_setmarked(lnum);
        }
        lnum += 1;
    }

    global_exe(eap.arg.as_cstr());
    ml_clearmarked();
}

pub fn is_loclist_cmd(cmdidx: Cmdidx) -> bool {
    if !cmdidx.is_builtin() {
        return false;
    }
    CMDNAMES[cmdidx as usize].cmd_name.to_bytes().first() == Some(&b'l')
}

fn ex_checkhealth(eap: &mut Exarg) {
    let ok = {
        let _emsg_off = msg_state().suppress_emsg();
        let cmod = cmdline_state().snapshot_cmdmod();
        nlua_call_excmd(c"vim.health", c"_check", eap, &cmod, None)
    };
    if ok {
        return;
    }

    let Some(vimruntime_env) = os_getenv_cstr(c"VIMRUNTIME") else {
        let _ = emsg(gettext(c"E5009: $VIMRUNTIME is empty or unset"));
        return;
    };
    let vr_bytes = vimruntime_env.to_bytes();
    let rtp_ok = vr_bytes.is_empty()
        || opt_vars()
            .p_rtp
            .as_bytes()
            .windows(vr_bytes.len())
            .any(|w| w == vr_bytes);
    if rtp_ok {
        let _ = semsg!(gettext(c"E5009: Invalid $VIMRUNTIME: %s"), &vimruntime_env,);
    } else {
        let _ = emsg(gettext(c"E5009: Invalid 'runtimepath'"));
    }
}

fn ex_terminal(eap: &mut Exarg) {
    let scroll_save = msg_state().msg_scroll.get();
    msg_state().msg_scroll.set(0);
    autowrite_all();
    msg_state().msg_scroll.set(scroll_save);

    if !eap.arg.is_empty() {
        let cmod = cmdline_state().snapshot_cmdmod();
        nlua_call_excmd(c"vim._core.ex_cmd", c"ex_terminal", eap, &cmod, None);
    } else {
        if opt_vars().p_sh.is_empty() {
            let _ = emsg(gettext(E_SHELLEMPTY));
            return;
        }
        let argv = shell_build_argv(None, None);
        let mut shell_tv: TypVal = TypVal::new();
        tv_list_alloc_ret(&mut shell_tv, 0);
        for arg in argv {
            tv_list_append_string(
                &shell_tv.value.list(),
                Some(arg.as_c_str()),
                arg.as_bytes().len() as isize,
            );
        }
        let cmod = cmdline_state().snapshot_cmdmod();
        nlua_call_excmd(
            c"vim._core.ex_cmd",
            c"ex_terminal",
            eap,
            &cmod,
            Some(&mut shell_tv),
        );
        tv_clear(&mut shell_tv);
    }
}

fn ex_log(eap: &mut Exarg) {
    let cmod = cmdline_state().snapshot_cmdmod();
    nlua_call_excmd(c"vim._core.ex_cmd", c"ex_log", eap, &cmod, None);
}

fn ex_lsp(eap: &mut Exarg) {
    let cmod = cmdline_state().snapshot_cmdmod();
    nlua_call_excmd(c"vim._core.ex_cmd", c"ex_lsp", eap, &cmod, None);
}

fn ex_packdel(eap: &mut Exarg) {
    let cmod = cmdline_state().snapshot_cmdmod();
    nlua_call_excmd(c"vim._core.ex_cmd", c"ex_packdel", eap, &cmod, None);
}

fn ex_packupdate(eap: &mut Exarg) {
    let cmod = cmdline_state().snapshot_cmdmod();
    nlua_call_excmd(c"vim._core.ex_cmd", c"ex_packupdate", eap, &cmod, None);
}

fn ex_uptime(eap: &mut Exarg) {
    let cmod = cmdline_state().snapshot_cmdmod();
    nlua_call_excmd(c"vim._core.ex_cmd", c"ex_uptime", eap, &cmod, None);
}

fn ex_fclose(eap: &mut Exarg) {
    win_float_remove(eap.forceit, eap.line1);
}

pub fn verify_command(cmd_bytes: &[u8]) {
    const SMILE_LINES: [&CStr; 105] = [
        c" #xxn`          #xnxx`        ,+x@##@Mz;`        .xxxxxxxxxnz+,      znnnnnnnnnnnnnnnn.",
        c" n###z          x####`      :x##########W+`      ,#############M;    W################.",
        c" n####;         x####`    `z##############W:     ,################   W################.",
        c" n####W.        x####`   ,W#################+    ,#################  W################.",
        c" n#####n        x####`   @###################    ,#################i W################.",
        c" n######i       x####`  .#########@W@########*   ,#################W`W################.",
        c" n######@.      x####`  x######W*.  `;n#######:  ,####x,,,,:*M######iW###@:,,,,,,,,,,,`",
        c" n#######n      x####` *######+`       :M#####M  ,####n      `x#####xW###@`",
        c" n########*     x####``@####@;          `x#####i ,####n       ,#####@W###@`",
        c" n########@     x####`*#####i            `M####M ,####n        x#########@`",
        c" n#########     x####`M####z              :#####:,####n        z#########@`",
        c" n#########*    x####,#####.               n####+,####n        n#########@`",
        c" n####@####@,   x####i####x                ;####x,####n       `W#####@####+++++++++++i",
        c" n####*#####M`  x#########*                `####@,####n       i#####MW###############W",
        c" n####.######+  x####z####;                 W####,####n      i@######W###############W",
        c" n####.`W#####: x####n####:                 M####:####@nnnnnW#######,W###############W",
        c" n####. :#####M`x####z####;                 W####,#################z W###############W",
        c" n####.  #######x#########*                `####W,################W` W###############W",
        c" n####.  `M#####W####i####x                ;####x,###############W,  W####+**********i",
        c" n####.   ,##########,#####.               n####+,##############n.   W###@`",
        c" n####.    ##########`M####z              :#####:,###########Wz:     W###@`",
        c" n####.    x#########`*#####i            `M####M ,####x.....`        W###@`",
        c" n####.    ,@########``@####@;          `x#####i ,####n              W###@`",
        c" n####.     *########` *#####@+`       ,M#####M  ,####n              W###@`",
        c" n####.      x#######`  x######W*.  `;n######@:  ,####n              W###@,,,,,,,,,,,,`",
        c" n####.      .@######`  .#########@W@########*   ,####n              W################,",
        c" n####.       i######`   @###################    ,####n              W################,",
        c" n####.        n#####`   ,W#################+    ,####n              W################,",
        c" n####.        .@####`    .n##############W;     ,####n              W################,",
        c" n####.         i####`      :x##########W+`      ,####n              W################,",
        c" +nnnn`          +nnn`        ,+x@##@Mz;`        .nnnn+              zxxxxxxxxxxxxxxxx.",
        c" ",
        c"                                                                                  ,+M@#Mi",
        c"                                                                                 .z########",
        c"                                                                                i@#########i",
        c"                                                                              `############W`",
        c"                                                                             `n#############i",
        c"                                                                            `n##############n",
        c"     ``                                                                     z###############@`",
        c"    `W@z,                                                                  ##################,",
        c"    *#####`                                                               i############@x@###i",
        c"    ######M.                                                             :#############n`,W##+",
        c"    +######@:                                                           .W#########M@##+  *##z",
        c"    :#######@:                                                         `x########@#x###*  ,##n",
        c"    `@#######@;                                                        z#########M*@nW#i  .##x",
        c"     z########@i                                                      *###########WM#@#,  `##x",
        c"     i##########+                                                    ;###########*n###@   `##x",
        c"     `@#MM#######x,                                                 ,@#########zM,`z##M   `@#x",
        c"      n##M#W#######n.               `.:i*+#zzzz##+i:.`             ,W#########Wii,`n@#@` n@##n",
        c"      ;###@#x#######n         `,i#nW@#####@@WWW@@####@Mzi.        ,W##########@z.. ;zM#+i####z",
        c"       x####nz########    .;#x@##@Wn#*;,.`      ``,:*#x@##M+,    ;@########xz@WM+#` `n@#######",
        c"       ,@####M########xi#@##@Mzi,`                     .+x###Mi:n##########Mz```.:i  *@######*",
        c"        *#####W#########ix+:`                             :n#############z:       `*.`M######i",
        c"        i#W##nW@+@##@#M@;                                   ;W@@##########W,        i`x@#####,",
        c"        `@@n@Wn#@iMW*#*:                                     `iz#z@######x.           M######`",
        c"         z##zM###x`*, .`                                          `iW#####W;:`        +#####M",
        c"         ,###nn##n`                                                ,#####x;`        ,;@######",
        c"          x###xz#.                                                  in###+        `:######@.",
        c"          ;####n+                                                    `Mnx##xi`   , zM#######",
        c"          `W####+                i.                                   `.+x###@#. :n,z######:",
        c"           z####@`              ;#:                                     .ii@###@;.*M*z####@`",
        c"           i####M         `   `i@#,           ::                           +#n##@+@##W####n",
        c"           :####x    ,i. ##xzM###@`     i.   .@@,                           .z####x#######*",
        c"           ,###W;   i##Wz#########     :##   z##n                           ,@########x###:",
        c"            n##n   `W###########M`;n,  i#x  ,###@i                           *W########W#@`",
        c"           .@##+  `x###########@. z#+ .M#W``x#####n`                         `;#######@z#x",
        c"           n###z :W############@  z#*  @##xM#######@n;                        `########nW+",
        c"          ;####nW##############W :@#* `@#############*                        :########z@i`",
        c"          M##################### M##:  @#############@:                       *W########M#",
        c"         ;#####################i.##x`  W#############W,                       :n########zx",
        c"         x####################@.`x;    @#############z.                       .@########W#",
        c"        ,######################`       W###############x*,`                    W######zM#i",
        c"        #######################:       z##################@x+*#zzi            `@#########.",
        c"        W########W#z#M#########;       *##########################z            :@#######@`",
        c"       `@#######x`;#z ,x#######;       z###########M###xnM@########*            :M######@",
        c"       i########, x#@`  z######;       *##########i *#@`  `+########+`            n######.",
        c"       n#######@` M##,  `W#####.       *#########z  ###;    z########M:           :W####n",
        c"       M#######M  n##.   x####x        `x########:  z##+    M#########@;           .n###+",
        c"       W#######@` :#W   `@####:         `@######W   i###   ;###########@.            n##n",
        c"       W########z` ,,  .x####z           @######@`  `W#;  `W############*            *###;",
        c"      `@#########Mi,:*n@####W`           W#######*   ..  `n#############i            i###x",
        c"      .#####################z           `@#######@*`    .x############n:`            ;####.",
        c"      :####################x`,,`        `W#########@x#+#@#############i              ,####:",
        c"      ;###################x#@###xi`      *############################:              `####i",
        c"      i##################+########M,      x##########################@`               W###i",
        c"      *################@; @########@,     .W#########################@                x###:",
        c"      .+M#############z.  M#########x      ,W########################@`               ####.",
        c"      *M*;z@########x:    :W#######i        .M########################i               i###:",
        c"      *##@z;#@####x:        :z###@i          `########################x               .###;",
        c"      *#####n;#@##            ;##*             ,x#####################@`               W##*",
        c"      *#######n;*            :M##W*,             *W####################`               n##z",
        c"      i########@.         ,*n#######M*`           `###################M                *##M",
        c"      i########n        `z#####@@#####Wi            ,M################;                ,##@`",
        c"      ;WMWW@###*       .x##@ni.``.:+zW##z`           `n##############z                  @##,",
        c"      .*++*i;;;.      .M#@+`          .##n            `x############x`                  n##i",
        c"      :########*      x#W,              *#+            *###########M`                   +##+",
        c"      ,#########     :#@:                ##:           #nzzzzzzzzzz.                    :##x",
        c"      .#####Wz+`     ##+                 `MM`          .znnnnnnnnn.                     `@#@`",
        c"      `@@ni;*nMz`    @W`                  :#+           .x#######n                       x##,",
        c"       i;z@#####,   .#*                    z#:           ;;;*zW##;                       ###i",
        c"       z########:   :#;                    `Wx          +###Wni;n.                       ;##z",
        c"       n########W:  .#*                     ,#,        ;#######@+                        `@#M",
        c"      .###########n;.MM                      n*        ;iM#######*                        x#@`",
        c"      :#############@;;                      .n`      ,#W*iW#####W`                       +##,",
        c"      ,##############.                        ix.    `x###M;#######                       ,##i",
    ];
    const SMILE_LINES_TAIL: [&CStr; 34] = [
        c"      .#############@`                         x@n**#W######z;M###@.                       W##",
        c"      .##############W:                        .x############@*;zW#;                       z#x",
        c"      ,###############@;                        `##############@n*;.                       i#@",
        c"      ,#################i                         :n##############W`                       .##,",
        c"      ,###################`                         .+W##########W,                        `##i",
        c"      :###################@zi,`                        ;zM@@@WMn*`                          @#z",
        c"      :#######################@x+*i;;:i#M,                 ``                               M#W",
        c"      ;################################@x.                                                  n##,",
        c"      i#####################@W@@@@Wxz*:`                                                    *##+",
        c"      *######################+```                                                           :##M",
        c"      ########################M;                                                            `@##,",
        c"      z#########################x,                                                           z###",
        c"      n###########################n:                                                         ;##W`",
        c"      x#############################Mz#++##*                                                 `W##i",
        c"      M####################################@`                                                 ###x",
        c"      W#####################################`                                                 .###,",
        c"      @####################################M                                                   n##z",
        c"      @##################z*i@WMMMx#x@#####,.                                                   :##@.",
        c"     `#####################@xi`     `::,*                                                       x##+",
        c"     .#####################@#M.                                                                 ;##@`",
        c"     ,#####################:.                                                                    M##i",
        c"     ;###################ni`                                                                     i##M",
        c"     *#################W#`                                                                       `W##,",
        c"     z#################@Wx+.                                                                      +###",
        c"     x######################z.                                                                    .@#@`",
        c"    `@#######################@;                                                                    z##;",
        c"    :##########################:                                                                   :##z",
        c"    +#########################W#                                                                    M#W",
        c"    W################@n+*i;:,`                                                                      +##,",
        c"   :##################WMxz+,                                                                        ,##i",
        c"   n#######################W..,                                                                      W##",
        c"  +#########################WW@+. .:.                                                                z#x",
        c" `@#############################@@###:                                                               *#W",
        c" #################################Wz:                                                                :#@",
    ];
    const SMILE_LINES_END: [&CStr; 3] = [
        c",@###############################i                                                                   .##",
        c"n@@@@@@@#########################+                                                                   `##",
        c"`      `.:.`.,:iii;;;;;;;;iii;;;:`       `.``                                                        `nW",
    ];

    {
        if b"smile" != cmd_bytes {
            return;
        }
        for line in &SMILE_LINES {
            let _ = msg(line, HLF_E);
        }
        for line in &SMILE_LINES_TAIL {
            let _ = msg(line, HLF_E);
        }
        for line in &SMILE_LINES_END {
            let _ = msg(line, HLF_E);
        }
    }
}

pub fn is_map_cmd(cmdidx: Cmdidx) -> bool {
    if is_user_cmdidx(cmdidx) {
        return false;
    }

    let func = CMDNAMES[cmdidx as usize].cmd_func;
    ptr::fn_addr_eq(func, ex_map as ExFunc)
        || ptr::fn_addr_eq(func, ex_unmap as ExFunc)
        || ptr::fn_addr_eq(func, ex_mapclear as ExFunc)
        || ptr::fn_addr_eq(func, ex_abbreviate as ExFunc)
        || ptr::fn_addr_eq(func, ex_abclear as ExFunc)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ends_excmd_identifies_command_terminators() {
        assert_ne!(ends_excmd(0), 0);
        assert_ne!(ends_excmd(b'|' as i32), 0);
        assert_ne!(ends_excmd(b'"' as i32), 0);
        assert_ne!(ends_excmd(b'\n' as i32), 0);
        assert_eq!(ends_excmd(b'a' as i32), 0);
    }

    #[test]
    fn cmd_has_expr_args_identifies_expr_commands() {
        assert!(cmd_has_expr_args(Cmdidx::CmdExecute));
        assert!(cmd_has_expr_args(Cmdidx::CmdEcho));
        assert!(cmd_has_expr_args(Cmdidx::CmdEchon));
        assert!(cmd_has_expr_args(Cmdidx::CmdEchomsg));
        assert!(cmd_has_expr_args(Cmdidx::CmdEchoerr));
        assert!(!cmd_has_expr_args(Cmdidx::CmdEdit));
    }

    #[test]
    fn find_cmdline_var_matches_special_variables() {
        let mut usedlen = 0usize;
        assert_eq!(find_cmdline_var(b"<cword>", &mut usedlen), Some(SPEC_CWORD));
        assert_eq!(usedlen, 7);
        assert_eq!(find_cmdline_var(b"%:p", &mut usedlen), Some(SPEC_PERC));
        assert_eq!(usedlen, 1);
        assert_eq!(find_cmdline_var(b"foo", &mut usedlen), None);
    }

    #[test]
    fn nextcmd_and_cmd_arg_slices() {
        assert_eq!(find_nextcmd(b"echo 1 | echo 2"), Some(&b" echo 2"[..]));
        assert_eq!(find_nextcmd(b"echo 1\necho 2"), Some(&b"echo 2"[..]));
        assert_eq!(find_nextcmd(b"echo 1"), None);
        assert_eq!(find_nextcmd(b"echo 1\0| echo 2"), None);

        assert_eq!(check_nextcmd(b"  | echo 2"), Some(&b" echo 2"[..]));
        assert_eq!(check_nextcmd(b"  echo 2"), None);
        assert_eq!(check_nextcmd(b"  \0| echo 2"), None);

        assert_eq!(skip_colon_white(b"  : :  echo 1", true), b"echo 1");
        let mut ctx = crate::cmdexpand::EXPAND_COMMANDS;
        assert_eq!(skip_range(b"1,'\0'a", Some(&mut ctx)), b"\0'a");
        assert_eq!(ctx, EXPAND_NOTHING);
        assert_eq!(skip_cmd_arg(b"foo\\ bar baz", false), b" baz");

        assert_eq!(checkforcmd(&b"hideextra"[..4], b"hide", 3), Some(4));
        assert_eq!(checkforcmd(b"hideextra", b"hide", 3), None);
        assert_eq!(modifier_len(&b"verticalextra"[..4]), 4);
        assert_eq!(modifier_len(b"verticalextra"), 0);
        assert_eq!(skip_cmd_arg(&b"foo\\ bar baz"[..8], false), b"");

        let _editor = crate::main_init::test_editor();
        assert_eq!(cmd_exists(&b"editextra"[..4]), 2);
        assert_eq!(cmd_exists(b"editextra"), 0);
        assert!(do_cmdline_cmd(&b"let g:ut_ex_subslice = 4299"[..25]));
        assert_eq!(crate::eval::eval_to_number(b"g:ut_ex_subslice", false), 42);
    }
}
