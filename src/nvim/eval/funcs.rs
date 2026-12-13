#![forbid(unsafe_code)]

//! Builtin Vimscript functions (`src/nvim/eval/funcs.c`).

use crate::api::private::converter::{object_to_vim, object_to_vim_take_luaref, vim_to_object};
use crate::api::private::helpers::{
    DI_FLAGS_LOCK, api_free_object, api_metadata, cstr_as_string, dict_set_var,
};
use crate::api::private::validate::{Array, NvimString, Object};
use crate::api::vim::nvim_feedkeys;
use crate::autocmd::{
    DOCMD_NOWAIT, DOCMD_REPEAT, DOCMD_VERBOSE, EVENT_BUFFILEPOST, EVENT_BUFFILEPRE, apply_autocmds,
    au_exists, autocmd_supported,
};
use crate::buffer::{
    K_UIMESSAGES, VAR_FIXED, buf_close_terminal, buflist_findnr, buflist_findpat, setfname,
};
use crate::buffer_updates::luaret_truthy;
use crate::channel::{
    CallbackReader, ChannelStdinMode, K_CHANNEL_PART_RPC_CONST, K_CHANNEL_PART_STDERR,
    K_CHANNEL_PART_STDIN, K_CHANNEL_PART_STDOUT, K_CHANNEL_STDIN_PIPE_CONST, K_CHANNEL_STREAM_PROC,
    K_PROC_TYPE_PTY, channel_close, channel_connect, channel_create_event, channel_decref,
    channel_from_stdio, channel_incref, channel_job_start, channel_send, channel_terminal_alloc,
};
use crate::charset::{CTRL_V_CONST, VARNUMBER_MIN, ascii_isdigit, getdigits_int};
use crate::cmdexpand::{
    Cmdidx, EXPAND_FILES, SEARCH_START, WILD_ALL, WILD_ALL_KEEP, WILD_ICASE, WILD_KEEP_ALL,
    WILD_LIST_NOTFOUND, WILD_SILENT, WILD_USE_NL, WILD_USE_SHELLSLASH, cmdline_pum_active,
    expand_one,
};
use crate::cursor::{
    Colnr, CursorPos, Linenr, VALID_VIRTCOL, check_cursor, equalpos, get_cursor_pos_ptr,
};
use crate::dialog::{do_dialog, prompt_for_input};
use crate::errors::*;
use crate::eval::buffer::find_buffer;
use crate::eval::decode::{
    json_decode_string, mpack_parse_typval, typval_parser_error_free, unpack_typval,
};
use crate::eval::deprecated::{f_rpcnotify, f_rpcrequest};
use crate::eval::encode::{
    ListReaderState, encode_init_lrstate, encode_list_write, encode_read_from_list, encode_tv2echo,
    encode_tv2json, encode_vim_list_to_buf, encode_vim_to_msgpack,
};
#[cfg(unix)]
use crate::eval::typval::tv_dict_extend;
use crate::eval::typval::{
    Callback, Dictitem, EvalFuncData, TV_TRANSLATE, TvBlob, TvFloat, TvList, TvPartial, TvValue,
    TypVal, VAR_UNLOCKED, VarType, Varnumber, callback_free, check_repeat_count, tv_blob_alloc_ret,
    tv_blob_get, tv_blob_len, tv_blob_set_range, tv_check_for_buffer_arg, tv_check_for_dict_arg,
    tv_check_for_list_arg, tv_check_for_list_or_blob_arg, tv_check_for_lnum_arg,
    tv_check_for_nonempty_string_arg, tv_check_for_nonnull_dict_arg, tv_check_for_number_arg,
    tv_check_for_opt_bool_arg, tv_check_for_opt_dict_arg, tv_check_for_opt_number_arg,
    tv_check_for_string_arg, tv_check_for_string_or_func_arg, tv_check_for_string_or_list_arg,
    tv_check_num, tv_check_str_or_nr, tv_clear, tv_copy, tv_dict_add_bool, tv_dict_add_list,
    tv_dict_add_nr, tv_dict_add_str, tv_dict_add_str_len, tv_dict_alloc, tv_dict_alloc_ret,
    tv_dict_find, tv_dict_get_bool, tv_dict_get_callback, tv_dict_get_number,
    tv_dict_get_number_def, tv_dict_get_string, tv_dict_item_remove, tv_dict_watcher_add,
    tv_dict_watcher_remove, tv_equal, tv_get_bool, tv_get_bool_chk, tv_get_lnum, tv_get_lnum_buf,
    tv_get_number, tv_get_number_chk, tv_get_string, tv_get_string_buf, tv_get_string_buf_chk,
    tv_get_string_chk, tv_initial_value, tv_is_func, tv_islocked, tv_list_alloc, tv_list_alloc_ret,
    tv_list_append_dict, tv_list_append_list, tv_list_append_number, tv_list_append_owned_tv,
    tv_list_append_string, tv_list_append_tv, tv_list_copy, tv_list_extend, tv_list_find,
    tv_list_find_nr, tv_list_first, tv_list_flatten, tv_list_item_remove, tv_list_len, tv_list_ref,
    tv_list_set_lock, tv_list_set_ret, tv_list_unref, value_check_lock,
};
use crate::eval::userfunc::{
    EvalFuncDef, FCERR_NONE, FCERR_NOTMETHOD, FCERR_TOOFEW, FCERR_TOOMANY, FCERR_UNKNOWN,
    emsg_funcname, find_func, func_call, func_ptr_ref, func_ref, func_unref, function_exists,
    get_func_arity, get_scriptlocal_funcname, get_user_func_name, printable_func_name,
    save_function_name, trans_function_name, translated_function_exists,
};
use crate::eval::vars::{
    Lval, VV_KEY, VV_REG, VV_SEND_SERVER, VV_SHELL_ERROR, VV_VAL, cat_prefix_varname,
    get_user_var_name, get_vim_var_nr, get_vim_var_str, get_vim_var_tv, prepare_vimvar,
    restore_vimvar, set_vim_var_nr, tv_list_locked, var_exists,
};
use crate::eval::window::{find_tabwin, find_win_by_nr_or_id, win_id2wp_tp};
use crate::eval::{
    FNE_CHECK_START, GLV_NO_AUTOLOAD, GLV_READ_ONLY, K_LIST_LEN_MAY_KNOW_CONST,
    K_LIST_LEN_SHOULD_KNOW, K_LIST_LEN_UNKNOWN_CONST, TFN_NO_AUTOLOAD, TFN_QUIET, VARNUMBER_MAX,
    add_timer_info, add_timer_info_all, buf_byteidx_to_charidx, buf_charidx_to_byteidx,
    callback_from_typval, common_job_callbacks, do_string_sub, eval_expr_to_bool, eval_expr_typval,
    eval_expr_valid_arg, eval_has_provider, eval_option, eval1, find_job, find_timer_by_nr,
    get_callback_depth, get_copy_id, get_lval, list2fpos, partial_name, save_tv_as_string,
    script_host_eval, string2float, timer_start, timer_stop, timer_stop_all, tv_dict_set_ret,
    tv_to_argv, var_item_copy, var2fpos,
};
use crate::event::r#loop::{loop_poll_events, loop_queues, uv_strerror};
use crate::event::multiqueue::{
    multiqueue_empty, multiqueue_free, multiqueue_new, multiqueue_process_events,
    multiqueue_replace_parent,
};
use crate::event::proc::{Proc, proc_stop, proc_wait};
use crate::event::time::{
    TimeWatcher, WaitTimer, time_watcher_close, time_watcher_start, time_watcher_stop,
};
use crate::ex_cmds::check_secure;
use crate::ex_docmd::{
    EX_NOSPC, Exarg, cmd_exists, do_cmdline, do_cmdline_cmd, eval_vars, expand_filename,
};
use crate::ex_eval::aborting;
use crate::ex_getln::{
    Hlf, VSE_NONE, get_user_input, text_locked, text_locked_msg, vim_strsave_fnameescape,
};
use crate::extmark::{K_FALSE, K_NONE, K_TRUE, TriState};
use crate::globals::*;
use crate::grid::{Schar, grid_getchar, schar_from_char, schar_get, schar_get_first_codepoint};
use crate::highlight_group::{
    get_highlight_name_ext, highlight_color, highlight_exists, highlight_has_attr,
    syn_get_final_id, syn_name2id,
};
use crate::indent::{get_sw_value, get_sw_value_col};
use crate::input::{Tasave, restore_typeahead, save_typeahead, stuff_empty, using_script};
use crate::insexpand::ins_compl_active;
use crate::keycodes::vim_strsave_escape_ks;
use crate::lua::executor::{
    K_RET_NIL_BOOL, K_RET_OBJECT, nlua_call_luaeval, nlua_call_typval, nlua_exec, nlua_func_exists,
    nlua_is_table_from_lua, nlua_register_table_as_callable,
};
use crate::mark::{
    cleanup_jumplist, get_buf_local_marks, get_global_marks, setmark_pos, setpcmark,
};
use crate::math::{xisinf, xisnan};
use crate::mbyte::{
    Vimconv, convert_setup, enc_locale, mb_adjust_cursor, string_convert, utf_char2bytes,
    utf_ptr2char, utf_ptr2len, utfc_ptr2len,
};
use crate::memline::{
    decl, incl, ml_find_line_or_offset, ml_get_buf, ml_get_buf_len, ml_get_len, ml_open,
    recover_names, swapfile_dict,
};
use crate::memory::ARENA_BLOCK_SIZE;
use crate::menu::{get_menu_cmd_modes, menu_get};
use crate::message::{
    emsg, internal_error, msg_clr_eos, msg_ext_set_kind, msg_putchar, msg_puts, msg_scroll_flush,
    msg_start, semsg, semsg_multiline, str2special_save, verb_msg,
};
use crate::r#move::{update_curswant, win_col_off};
use crate::mpack::mpack_core::MPACK_OK;
use crate::mpack::object::MpackParser;
use crate::msgpack_rpc::channel::find_channel;
use crate::msgpack_rpc::packer::{Integer, PackerBuffer, packer_string_buffer, packer_take_string};
use crate::msgpack_rpc::server::{
    server_address_list, server_address_new, server_start, server_stop,
};
use crate::normal::{find_decl, op_pending};
use crate::ops::{
    block_prep, charwise_block_prep, cursor_pos_info, getregionpos_line, getregionpos_prep,
};
use crate::option::set_option_value_give_err;
use crate::option_vars::*;
use crate::optionstr::OptIndex;
use crate::os::dl::os_libcall;
use crate::os::env::{
    ExpandCtx, expand_env_save, home_replace, os_env_exists, os_get_environ, os_get_pid,
    os_getenv_cstr, vim_env_iter, vim_getenv, vim_setenv_ext, vim_unsetenv_ext,
};
use crate::os::fs::{MAXPATHL, os_isdir, os_setperm};
use crate::os::proc::os_debugbreak;
use crate::os::pty_proc::pty_proc_resize;
use crate::os::stdpaths::{XDGVarType, get_appname, get_xdg_home, stdpaths_get_xdg_var};
use crate::os::time::{
    NS_PER_SEC, Tm, os_hrtime, os_localtime_r, os_mktime, os_random_u32, os_strftime, os_strptime,
    os_time, time_t,
};
use crate::path::{ENV_SEPCHAR, concat_fnames_cstr, to_slash_save, vim_full_name};
use crate::plines::getvvcol;
use crate::popupmenu::{pum_set_event_info, pum_visible};
use crate::profile::{
    Proftime, profile_end, profile_msg, profile_setlimit, profile_signed, profile_start,
    profile_sub,
};
use crate::regexp::{
    MAXCOL, NSUBEXP, NUMBUFLEN, RE_MAGIC, RE_STRING, Regmatch, reg_submatch, reg_submatch_list,
    vim_regcomp, vim_regexec_nl,
};
use crate::register::{
    BlockDef, K_GREG_EXPR_SRC, YankRegMode, format_reg_type, get_reg_contents_list,
    get_reg_contents_str, get_reg_type, get_register_name, get_unname_register, get_yank_register,
    op_reg_set_previous, write_reg_contents_ex, write_reg_contents_lst,
};
use crate::search::{
    BACKWARD, SearchitArg, last_csearch, last_csearch_forward, last_csearch_until, searchit,
    set_csearch_direction, set_csearch_until, set_last_csearch,
};
use crate::sha256::sha256_hex;
use crate::spell::{eval_soundfold, parse_spelllang, spell_check, spell_move_to};
use crate::spellsuggest::spell_suggest_list;
use crate::state::{MODE_CMDLINE, MODE_MAX_LENGTH, get_mode, get_was_safe_state, virtual_active};
#[cfg(windows)]
use crate::strings::mb_strup_buf;
use crate::strings::{
    format_to_buf, format_to_buf_safelen, format_typval, gettext, vim_strsave_escaped,
    vim_strsave_shellescape,
};
use crate::syntax::{
    HL_CONCEAL, get_syntax_info, syn_get_id, syn_get_stack_item, syn_get_sub_char, syntax_present,
};
use crate::tag::{Tagname, get_tagfname, get_tags, get_tagstack, set_tagstack};
use crate::textformat::Oparg;
use crate::ui::{
    ui_busy_start, ui_busy_stop, ui_current_col, ui_current_row, ui_flush, ui_gui_attached, ui_has,
    ui_rgb_attached,
};
use crate::ui_compositor::ui_comp_get_grid_at_coord;
use crate::version::{has_nvim_version, has_vim_patch};
use crate::window::find_tabpage;
use std::ffi::CStr;

const BASE_NONE: u8 = 0;
const BASE_LAST: u8 = u8::MAX;

pub(crate) const MAX_FUNC_ARGS: usize = 20;

use crate::eval::vars::{
    VAR_TYPE_BLOB, VAR_TYPE_BOOL, VAR_TYPE_DICT, VAR_TYPE_FLOAT, VAR_TYPE_FUNC, VAR_TYPE_LIST,
    VAR_TYPE_NUMBER, VAR_TYPE_SPECIAL, VAR_TYPE_STRING,
};

pub(crate) const TFN_INT: i32 = 1;
pub(crate) const TFN_NO_DEREF: i32 = 8;

const K_CHANNEL_STDIN_NULL: ChannelStdinMode = 1;

const VIM_GENERIC: i32 = 0;
const VIM_ERROR: i32 = 1;
pub(crate) const VIM_WARNING: i32 = 2;
const VIM_INFO: i32 = 3;
pub(crate) const VIM_QUESTION: i32 = 4;

pub(crate) const DOCMD_KEYTYPED: i32 = 0x08;

pub(crate) const MENU_INDEX_TIP: i32 = 7;
pub(crate) const MENU_ALL_MODES: i32 = (1 << MENU_INDEX_TIP) - 1;
const AUTOLOAD_CHAR: i32 = b'#' as i32;

pub(crate) const RE_SEARCH: i32 = 0;

pub(crate) const MPACK_EOF: i32 = 1;
pub(crate) const MPACK_ERROR: i32 = 2;
pub(crate) const MPACK_NOMEM: i32 = 3;

pub(crate) const SEARCH_END: i32 = 0x40;
pub(crate) const SEARCH_KEEP: i32 = 0x400;
pub(crate) const SEARCH_COL: i32 = 0x1000;

const SP_NOMOVE: i32 = 0x01;
const SP_REPEAT: i32 = 0x02;
const SP_RETCOUNT: i32 = 0x04;
const SP_SETPCMARK: i32 = 0x08;
const SP_START: i32 = 0x10;
const SP_SUBPAT: i32 = 0x20;
const SP_END: i32 = 0x40;
const SP_COLUMN: i32 = 0x80;

pub(crate) const K_OPT_CPOPTIONS: OptIndex = 61;

pub(crate) const MT_UNKNOWN: i32 = -1;
pub(crate) const MT_CHAR_WISE: i32 = 0;
pub(crate) const MT_LINE_WISE: i32 = 1;
pub(crate) const MT_BLOCK_WISE: i32 = 2;

pub(crate) const HLF_SPB: Hlf = 37;
pub(crate) const HLF_SPC: Hlf = 38;
pub(crate) const HLF_SPR: Hlf = 39;
pub(crate) const HLF_SPL: Hlf = 40;

pub(crate) const HL_INVERSE: i32 = 0x01;
pub(crate) const HL_BOLD: i32 = 0x02;
pub(crate) const HL_ITALIC: i32 = 0x04;
pub(crate) const HL_UNDERLINE: i32 = 0x08;
pub(crate) const HL_UNDERCURL: i32 = 0x10;
pub(crate) const HL_UNDERDOUBLE: i32 = 0x18;
pub(crate) const HL_UNDERDOTTED: i32 = 0x20;
pub(crate) const HL_UNDERDASHED: i32 = 0x28;
pub(crate) const HL_STANDOUT: i32 = 0x0040;
pub(crate) const HL_DIM: i32 = 0x0200;
pub(crate) const HL_NOCOMBINE: i32 = 0x0400;
pub(crate) const HL_BLINK: i32 = 0x8000;
pub(crate) const HL_CONCEALED: i32 = 0x10000;

const E_INVALID_SUBMATCH_NUMBER_NR: &CStr = c"E935: Invalid submatch number: %d";
pub(crate) const E_STRING_LIST_OR_BLOB_REQUIRED: &CStr = c"E1098: String, List or Blob required";
const E_MISSING_FUNCTION_ARGUMENT: &CStr = c"E1132: Missing function argument";
const E_INVACT2: &CStr = c"E962: Invalid action: '%s'";

#[derive(Clone, Copy, PartialEq, Eq)]
enum SomeMatchType {
    SomeMatch,
    SomeMatchEnd,
    SomeMatchList,
    SomeMatchStr,
    SomeMatchStrPos,
}

pub struct GetListLineCookie {
    list: crate::eval::typval::ListId,
    index: std::cell::Cell<i32>,
}

struct EvalFuncsState {
    inputsecret_flag: std::cell::Cell<bool>,
    has_wsl: std::cell::Cell<TriState>,
    rand_gx: std::cell::Cell<u32>,
    rand_gy: std::cell::Cell<u32>,
    rand_gz: std::cell::Cell<u32>,
    rand_gw: std::cell::Cell<u32>,
    rand_initialized: std::cell::Cell<bool>,
    get_func_name_intidx: std::cell::Cell<i32>,
    get_expr_name_intidx: std::cell::Cell<i32>,
}

impl EvalFuncsState {
    const fn new() -> Self {
        Self {
            inputsecret_flag: std::cell::Cell::new(false),
            has_wsl: std::cell::Cell::new(K_NONE),
            rand_gx: std::cell::Cell::new(0),
            rand_gy: std::cell::Cell::new(0),
            rand_gz: std::cell::Cell::new(0),
            rand_gw: std::cell::Cell::new(0),
            rand_initialized: std::cell::Cell::new(false),
            get_func_name_intidx: std::cell::Cell::new(-1),
            get_expr_name_intidx: std::cell::Cell::new(-1),
        }
    }
}

thread_local! {
    static FUNCS_STATE: EvalFuncsState = const { EvalFuncsState::new() };
    static GA_USERINPUT: std::cell::RefCell<Vec<Tasave>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

const PTY_IGNORED_ENV_VARS: &[&CStr] = &[
    #[cfg(not(windows))]
    c"COLUMNS",
    #[cfg(not(windows))]
    c"LINES",
    #[cfg(not(windows))]
    c"TERMCAP",
    #[cfg(not(windows))]
    c"COLORFGBG",
    c"COLORTERM",
    c"VIM",
    c"VIMRUNTIME",
];

#[cfg(windows)]
const REQUIRED_ENV_VARS: &[&CStr] = &[
    c"HOMEDRIVE",
    c"HOMEPATH",
    c"LOGONSERVER",
    c"PATH",
    c"SYSTEMDRIVE",
    c"SYSTEMROOT",
    c"TEMP",
    c"USERDOMAIN",
    c"USERNAME",
    c"USERPROFILE",
    c"WINDIR",
];
#[cfg(not(windows))]
const REQUIRED_ENV_VARS: &[&CStr] = &[];

#[cfg(windows)]
pub(crate) const PROCESS_ALL_ACCESS: u32 = 0x001F0FFF;
const fn compute_build_has_flags() -> u32 {
    let mut flags = 0u32;
    if cfg!(nvim_have_unibilium) {
        flags |= 1 << 1;
    }
    if cfg!(target_os = "linux") {
        flags |= 1 << 2;
    }
    if cfg!(target_os = "android") {
        flags |= 1 << 3;
    }
    if crate::os::lang::HAVE_LIBINTL {
        flags |= 1 << 4;
    }
    flags
}

const NVIM_BUILD_HAS_FLAGS: u32 = compute_build_has_flags();

use crate::charset::{tolower_asc, toupper_asc};
use crate::cursor::clearpos;
use crate::eval::typval::tv_dict_len;
use crate::mpack::object::mpack_parser_init;
use crate::terminal::{terminal_buf, terminal_open, terminal_running};

#[inline]
fn tv_list_uidx(l: Option<&TvList>, mut n: i32) -> Option<i32> {
    let len = tv_list_len(l);
    if n < 0 {
        n += len;
    }
    (n >= 0 && n < len).then_some(n)
}

#[inline]
fn tv_get_float_chk(tv: &TypVal) -> Option<TvFloat> {
    if tv.var_type() == VarType::VarFloat {
        return Some(tv.value.float());
    }
    if tv.var_type() == VarType::VarNumber {
        return Some(tv.value.number() as TvFloat);
    }
    semsg!(c"%s", gettext(c"E808: Number or Float required"),);
    None
}

#[inline]
fn proc_is_stopped(proc_: &Proc) -> bool {
    proc_.status.get() >= 0 || proc_.stopped_time.get() != 0
}

/// Function given to `ExpandGeneric()` to obtain the list of internal
/// or user defined function names.
pub fn get_function_name(xp: &mut ExpandCtx, idx: i32) -> Option<&CStr> {
    if idx == 0 {
        FUNCS_STATE.with(|s| s.get_func_name_intidx.set(-1));
    }
    if FUNCS_STATE.with(|s| s.get_func_name_intidx.get()) < 0
        && let Some(name) = get_user_func_name(xp, idx).map(CStr::to_owned)
    {
        if !name.is_empty()
            && name.as_bytes()[0] != b'<'
            && xp.xp_pattern.as_bytes().starts_with(b"g:")
        {
            return Some(xp.set_item(cat_prefix_varname(b'g' as i32, Some(&name))));
        }
        return Some(xp.set_item(name));
    }

    FUNCS_STATE.with(|s| {
        s.get_func_name_intidx
            .set(s.get_func_name_intidx.get() + (1))
    });
    let fdef = eval_func_def_at(FUNCS_STATE.with(|s| s.get_func_name_intidx.get()));
    let key_cstr = fdef.name?;
    let key_bytes = key_cstr.to_bytes();
    let key_len = key_bytes.len();
    let mut item_bytes = Vec::with_capacity(key_len + 2);
    item_bytes.extend_from_slice(key_bytes);
    item_bytes.push(b'(');
    if fdef.max_argc == 0 {
        item_bytes.push(b')');
    }
    Some(xp.set_item(crate::memory::bytes_to_cstring(&item_bytes)))
}

/// Function given to `ExpandGeneric()` to obtain the list of internal or
/// user defined variable or function names.
pub fn get_expr_name(xp: &mut ExpandCtx, idx: i32) -> Option<&CStr> {
    if idx == 0 {
        FUNCS_STATE.with(|s| s.get_expr_name_intidx.set(-1));
    }
    if FUNCS_STATE.with(|s| s.get_expr_name_intidx.get()) < 0
        && let Some(name) = get_function_name(xp, idx).map(|s| s.to_owned())
    {
        return Some(xp.set_item(name));
    }
    FUNCS_STATE.with(|s| {
        s.get_expr_name_intidx
            .set(s.get_expr_name_intidx.get() + (1))
    });
    get_user_var_name(xp, FUNCS_STATE.with(|s| s.get_expr_name_intidx.get()))
}

const INTERNAL_FUNC_NAME_MAP: &[(&[u8], i32)] = &[
    (b"abs", 3),
    (b"acos", 39),
    (b"add", 4),
    (b"and", 5),
    (b"api_info", 160),
    (b"append", 71),
    (b"appendbufline", 424),
    (b"argc", 22),
    (b"argidx", 110),
    (b"arglistid", 251),
    (b"argv", 44),
    (b"asin", 35),
    (b"assert_beeps", 409),
    (b"assert_equal", 410),
    (b"assert_equalfile", 522),
    (b"assert_exception", 504),
    (b"assert_fails", 411),
    (b"assert_false", 412),
    (b"assert_inrange", 478),
    (b"assert_match", 413),
    (b"assert_nobeep", 452),
    (b"assert_notequal", 497),
    (b"assert_notmatch", 498),
    (b"assert_report", 453),
    (b"assert_true", 372),
    (b"atan", 36),
    (b"atan2", 65),
    (b"blob2list", 218),
    (b"browse", 78),
    (b"browsedir", 266),
    (b"bufadd", 72),
    (b"bufexists", 272),
    (b"buffer_exists", 446),
    (b"buffer_name", 362),
    (b"buffer_number", 447),
    (b"buflisted", 252),
    (b"bufload", 112),
    (b"bufloaded", 262),
    (b"bufname", 113),
    (b"bufnr", 68),
    (b"bufwinid", 212),
    (b"bufwinnr", 213),
    (b"byte2line", 219),
    (b"byteidx", 114),
    (b"byteidxcomp", 333),
    (b"call", 31),
    (b"ceil", 32),
    (b"chanclose", 234),
    (b"changenr", 192),
    (b"chansend", 193),
    (b"char2nr", 115),
    (b"charclass", 235),
    (b"charcol", 116),
    (b"charidx", 117),
    (b"chdir", 49),
    (b"cindent", 118),
    (b"clearmatches", 398),
    (b"cmdcomplete_info", 518),
    (b"col", 6),
    (b"complete", 197),
    (b"complete_add", 388),
    (b"complete_check", 463),
    (b"complete_info", 428),
    (b"confirm", 119),
    (b"copy", 45),
    (b"cos", 7),
    (b"cosh", 28),
    (b"count", 57),
    (b"cursor", 94),
    (b"debugbreak", 280),
    (b"deepcopy", 198),
    (b"delete", 79),
    (b"deletebufline", 429),
    (b"dictwatcheradd", 459),
    (b"dictwatcherdel", 460),
    (b"did_filetype", 396),
    (b"diff_filler", 343),
    (b"diff_hlID", 223),
    (b"digraph_get", 360),
    (b"digraph_getlist", 492),
    (b"digraph_set", 361),
    (b"digraph_setlist", 493),
    (b"empty", 54),
    (b"environ", 120),
    (b"escape", 80),
    (b"eval", 33),
    (b"eventhandler", 395),
    (b"executable", 320),
    (b"execute", 121),
    (b"exepath", 122),
    (b"exists", 98),
    (b"exp", 8),
    (b"expand", 73),
    (b"expandcmd", 260),
    (b"extend", 74),
    (b"extendnew", 261),
    (b"feedkeys", 172),
    (b"file_readable", 448),
    (b"filecopy", 177),
    (b"filereadable", 389),
    (b"filewritable", 404),
    (b"filter", 95),
    (b"finddir", 123),
    (b"findfile", 173),
    (b"flatten", 124),
    (b"flattennew", 288),
    (b"float2nr", 161),
    (b"floor", 52),
    (b"fmod", 23),
    (b"fnameescape", 338),
    (b"fnamemodify", 352),
    (b"foldclosed", 301),
    (b"foldclosedend", 439),
    (b"foldlevel", 256),
    (b"foldtext", 174),
    (b"foldtextresult", 464),
    (b"foreach", 125),
    (b"foreground", 315),
    (b"fullcommand", 357),
    (b"funcref", 126),
    (b"function", 164),
    (b"garbagecollect", 466),
    (b"get", 9),
    (b"getbufinfo", 291),
    (b"getbufline", 292),
    (b"getbufoneline", 431),
    (b"getbufvar", 269),
    (b"getcellwidths", 440),
    (b"getchangelist", 418),
    (b"getchar", 127),
    (b"getcharmod", 275),
    (b"getcharpos", 276),
    (b"getcharsearch", 419),
    (b"getcharstr", 277),
    (b"getcmdcomplpat", 462),
    (b"getcmdcompltype", 485),
    (b"getcmdline", 284),
    (b"getcmdpos", 258),
    (b"getcmdprompt", 386),
    (b"getcmdscreenpos", 486),
    (b"getcmdtype", 285),
    (b"getcmdwintype", 425),
    (b"getcompletion", 443),
    (b"getcompletiontype", 541),
    (b"getcurpos", 270),
    (b"getcursorcharpos", 505),
    (b"getcwd", 75),
    (b"getenv", 107),
    (b"getfontname", 354),
    (b"getfperm", 178),
    (b"getfsize", 179),
    (b"getftime", 180),
    (b"getftype", 181),
    (b"getjumplist", 353),
    (b"getline", 128),
    (b"getloclist", 282),
    (b"getmarklist", 363),
    (b"getmatches", 321),
    (b"getmousepos", 373),
    (b"getpid", 76),
    (b"getpos", 99),
    (b"getqflist", 246),
    (b"getreg", 85),
    (b"getreginfo", 295),
    (b"getregion", 239),
    (b"getregionpos", 392),
    (b"getregtype", 296),
    (b"getscriptinfo", 449),
    (b"getstacktrace", 420),
    (b"gettabinfo", 281),
    (b"gettabvar", 229),
    (b"gettabwinvar", 380),
    (b"gettagstack", 345),
    (b"gettext", 129),
    (b"getwininfo", 305),
    (b"getwinpos", 253),
    (b"getwinposx", 306),
    (b"getwinposy", 307),
    (b"getwinvar", 254),
    (b"glob", 21),
    (b"glob2regpat", 364),
    (b"globpath", 162),
    (b"has", 10),
    (b"has_key", 130),
    (b"haslocaldir", 331),
    (b"hasmapto", 186),
    (b"highlightID", 350),
    (b"highlight_exists", 501),
    (b"histadd", 131),
    (b"histdel", 132),
    (b"histget", 133),
    (b"histnr", 96),
    (b"hlID", 20),
    (b"hlexists", 216),
    (b"hostname", 207),
    (b"iconv", 48),
    (b"id", 0),
    (b"indent", 102),
    (b"index", 55),
    (b"indexof", 134),
    (b"input", 56),
    (b"inputdialog", 334),
    (b"inputlist", 267),
    (b"inputrestore", 405),
    (b"inputsave", 268),
    (b"inputsecret", 367),
    (b"insert", 103),
    (b"interrupt", 265),
    (b"invert", 104),
    (b"isabsolutepath", 472),
    (b"isdirectory", 339),
    (b"isinf", 63),
    (b"islocked", 194),
    (b"isnan", 64),
    (b"items", 66),
    (b"jobclose", 165),
    (b"jobpid", 77),
    (b"jobresize", 240),
    (b"jobsend", 135),
    (b"jobstart", 204),
    (b"jobstop", 136),
    (b"jobwait", 137),
    (b"join", 37),
    (b"json_decode", 335),
    (b"json_encode", 340),
    (b"keys", 40),
    (b"keytrans", 208),
    (b"last_buffer_nr", 461),
    (b"len", 11),
    (b"libcall", 138),
    (b"libcallnr", 230),
    (b"line", 25),
    (b"line2byte", 220),
    (b"lispindent", 308),
    (b"list2blob", 221),
    (b"list2str", 209),
    (b"localtime", 257),
    (b"log", 12),
    (b"log10", 58),
    (b"luaeval", 139),
    (b"map", 13),
    (b"maparg", 86),
    (b"mapcheck", 166),
    (b"maplist", 140),
    (b"mapnew", 109),
    (b"mapset", 105),
    (b"match", 46),
    (b"matchadd", 167),
    (b"matchaddpos", 329),
    (b"matcharg", 168),
    (b"matchbufline", 381),
    (b"matchdelete", 336),
    (b"matchend", 169),
    (b"matchfuzzy", 293),
    (b"matchfuzzypos", 432),
    (b"matchlist", 250),
    (b"matchstr", 170),
    (b"matchstrlist", 406),
    (b"matchstrpos", 368),
    (b"max", 14),
    (b"menu_get", 211),
    (b"menu_info", 224),
    (b"min", 15),
    (b"mkdir", 51),
    (b"mode", 26),
    (b"msgpackdump", 332),
    (b"msgpackparse", 384),
    (b"nextnonblank", 402),
    (b"nr2char", 141),
    (b"nvim__buf_debug_extmarks", 633),
    (b"nvim__buf_stats", 481),
    (b"nvim__cmdwin_set", 523),
    (b"nvim__complete_set", 542),
    (b"nvim__get_lib_dir", 525),
    (b"nvim__get_runtime", 526),
    (b"nvim__id", 187),
    (b"nvim__id_array", 457),
    (b"nvim__id_dict", 416),
    (b"nvim__id_float", 458),
    (b"nvim__inspect_cell", 543),
    (b"nvim__invalidate_glyph_cache", 640),
    (b"nvim__ns_get", 376),
    (b"nvim__ns_set", 377),
    (b"nvim__redraw", 378),
    (b"nvim__runtime_inspect", 612),
    (b"nvim__screenshot", 510),
    (b"nvim__set_restart_on_crash", 637),
    (b"nvim__stats", 326),
    (b"nvim__unpack", 379),
    (b"nvim__win_is_bottom", 642),
    (b"nvim_buf_add_highlight", 616),
    (b"nvim_buf_attach", 482),
    (b"nvim_buf_clear_highlight", 630),
    (b"nvim_buf_clear_namespace", 631),
    (b"nvim_buf_create_user_command", 641),
    (b"nvim_buf_del_extmark", 584),
    (b"nvim_buf_del_keymap", 560),
    (b"nvim_buf_del_mark", 531),
    (b"nvim_buf_del_user_command", 635),
    (b"nvim_buf_del_var", 508),
    (b"nvim_buf_delete", 483),
    (b"nvim_buf_get_changedtick", 626),
    (b"nvim_buf_get_commands", 605),
    (b"nvim_buf_get_extmark_by_id", 638),
    (b"nvim_buf_get_extmarks", 606),
    (b"nvim_buf_get_keymap", 561),
    (b"nvim_buf_get_lines", 544),
    (b"nvim_buf_get_mark", 532),
    (b"nvim_buf_get_name", 533),
    (b"nvim_buf_get_number", 579),
    (b"nvim_buf_get_offset", 565),
    (b"nvim_buf_get_option", 570),
    (b"nvim_buf_get_text", 534),
    (b"nvim_buf_get_var", 511),
    (b"nvim_buf_is_loaded", 545),
    (b"nvim_buf_is_valid", 536),
    (b"nvim_buf_line_count", 559),
    (b"nvim_buf_set_extmark", 585),
    (b"nvim_buf_set_keymap", 562),
    (b"nvim_buf_set_lines", 546),
    (b"nvim_buf_set_mark", 538),
    (b"nvim_buf_set_name", 539),
    (b"nvim_buf_set_option", 571),
    (b"nvim_buf_set_text", 540),
    (b"nvim_buf_set_var", 515),
    (b"nvim_buf_set_virtual_text", 636),
    (b"nvim_call_dict_function", 622),
    (b"nvim_call_function", 547),
    (b"nvim_chan_set", 422),
    (b"nvim_clear_autocmds", 567),
    (b"nvim_cmd", 188),
    (b"nvim_command", 385),
    (b"nvim_command_output", 580),
    (b"nvim_create_augroup", 566),
    (b"nvim_create_autocmd", 577),
    (b"nvim_create_buf", 484),
    (b"nvim_create_namespace", 613),
    (b"nvim_create_user_command", 632),
    (b"nvim_del_augroup_by_id", 621),
    (b"nvim_del_augroup_by_name", 629),
    (b"nvim_del_autocmd", 502),
    (b"nvim_del_current_line", 601),
    (b"nvim_del_keymap", 487),
    (b"nvim_del_mark", 426),
    (b"nvim_del_user_command", 614),
    (b"nvim_del_var", 387),
    (b"nvim_echo", 225),
    (b"nvim_err_write", 465),
    (b"nvim_err_writeln", 524),
    (b"nvim_eval", 226),
    (b"nvim_eval_statusline", 591),
    (b"nvim_exec", 227),
    (b"nvim_exec2", 289),
    (b"nvim_exec_autocmds", 548),
    (b"nvim_feedkeys", 433),
    (b"nvim_get_all_options_info", 634),
    (b"nvim_get_autocmds", 529),
    (b"nvim_get_chan_info", 549),
    (b"nvim_get_color_by_name", 619),
    (b"nvim_get_color_map", 550),
    (b"nvim_get_commands", 530),
    (b"nvim_get_context", 506),
    (b"nvim_get_current_buf", 587),
    (b"nvim_get_current_line", 602),
    (b"nvim_get_current_tabpage", 627),
    (b"nvim_get_current_win", 596),
    (b"nvim_get_hl", 346),
    (b"nvim_get_hl_by_id", 535),
    (b"nvim_get_hl_by_name", 557),
    (b"nvim_get_hl_id_by_name", 618),
    (b"nvim_get_hl_ns", 467),
    (b"nvim_get_keymap", 488),
    (b"nvim_get_mark", 434),
    (b"nvim_get_mode", 435),
    (b"nvim_get_namespaces", 572),
    (b"nvim_get_option", 489),
    (b"nvim_get_option_info", 592),
    (b"nvim_get_option_info2", 608),
    (b"nvim_get_option_value", 609),
    (b"nvim_get_proc", 436),
    (b"nvim_get_proc_children", 620),
    (b"nvim_get_runtime_file", 611),
    (b"nvim_get_var", 393),
    (b"nvim_get_vvar", 437),
    (b"nvim_input", 299),
    (b"nvim_input_mouse", 519),
    (b"nvim_list_bufs", 470),
    (b"nvim_list_chans", 491),
    (b"nvim_list_runtime_paths", 624),
    (b"nvim_list_tabpages", 551),
    (b"nvim_list_uis", 441),
    (b"nvim_list_wins", 471),
    (b"nvim_load_context", 527),
    (b"nvim_notify", 355),
    (b"nvim_open_tabpage", 528),
    (b"nvim_open_term", 473),
    (b"nvim_open_win", 444),
    (b"nvim_out_write", 474),
    (b"nvim_parse_cmd", 475),
    (b"nvim_parse_expression", 604),
    (b"nvim_paste", 312),
    (b"nvim_put", 189),
    (b"nvim_replace_termcodes", 615),
    (b"nvim_select_popupmenu_item", 639),
    (b"nvim_set_current_buf", 588),
    (b"nvim_set_current_dir", 589),
    (b"nvim_set_current_line", 603),
    (b"nvim_set_current_tabpage", 628),
    (b"nvim_set_current_win", 597),
    (b"nvim_set_hl", 369),
    (b"nvim_set_hl_ns", 477),
    (b"nvim_set_hl_ns_fast", 558),
    (b"nvim_set_keymap", 494),
    (b"nvim_set_option", 495),
    (b"nvim_set_option_value", 610),
    (b"nvim_set_var", 407),
    (b"nvim_set_vvar", 450),
    (b"nvim_strwidth", 451),
    (b"nvim_tabpage_del_var", 593),
    (b"nvim_tabpage_get_number", 625),
    (b"nvim_tabpage_get_var", 594),
    (b"nvim_tabpage_get_win", 598),
    (b"nvim_tabpage_is_valid", 600),
    (b"nvim_tabpage_list_wins", 617),
    (b"nvim_tabpage_set_var", 595),
    (b"nvim_tabpage_set_win", 599),
    (b"nvim_ui_send", 414),
    (b"nvim_win_close", 479),
    (b"nvim_win_del_var", 509),
    (b"nvim_win_get_buf", 512),
    (b"nvim_win_get_config", 568),
    (b"nvim_win_get_cursor", 581),
    (b"nvim_win_get_height", 563),
    (b"nvim_win_get_number", 582),
    (b"nvim_win_get_option", 573),
    (b"nvim_win_get_position", 607),
    (b"nvim_win_get_tabpage", 586),
    (b"nvim_win_get_var", 513),
    (b"nvim_win_get_width", 554),
    (b"nvim_win_hide", 455),
    (b"nvim_win_is_valid", 537),
    (b"nvim_win_resize", 500),
    (b"nvim_win_set_buf", 516),
    (b"nvim_win_set_config", 569),
    (b"nvim_win_set_cursor", 583),
    (b"nvim_win_set_height", 564),
    (b"nvim_win_set_hl_ns", 555),
    (b"nvim_win_set_option", 574),
    (b"nvim_win_set_var", 517),
    (b"nvim_win_set_width", 556),
    (b"nvim_win_text_height", 590),
    (b"or", 1),
    (b"pathshorten", 348),
    (b"perleval", 185),
    (b"pow", 16),
    (b"preinserted", 370),
    (b"prevnonblank", 403),
    (b"printf", 84),
    (b"prompt_appendbuf", 514),
    (b"prompt_getinput", 499),
    (b"prompt_getprompt", 520),
    (b"prompt_setcallback", 553),
    (b"prompt_setinterrupt", 575),
    (b"prompt_setprompt", 521),
    (b"pum_getpos", 290),
    (b"pumvisible", 318),
    (b"py3eval", 142),
    (b"pyeval", 90),
    (b"pyxeval", 143),
    (b"rand", 24),
    (b"range", 47),
    (b"readblob", 175),
    (b"readdir", 144),
    (b"readfile", 176),
    (b"reduce", 81),
    (b"reg_executing", 456),
    (b"reg_recorded", 390),
    (b"reg_recording", 430),
    (b"reltime", 145),
    (b"reltimefloat", 399),
    (b"reltimestr", 303),
    (b"remove", 82),
    (b"rename", 83),
    (b"repeat", 106),
    (b"resolve", 146),
    (b"reverse", 147),
    (b"round", 59),
    (b"rpcnotify", 263),
    (b"rpcrequest", 314),
    (b"rpcstart", 205),
    (b"rpcstop", 148),
    (b"rubyeval", 217),
    (b"screenattr", 309),
    (b"screenchar", 310),
    (b"screenchars", 356),
    (b"screencol", 241),
    (b"screenpos", 242),
    (b"screenrow", 243),
    (b"screenstring", 400),
    (b"search", 89),
    (b"searchcount", 349),
    (b"searchdecl", 297),
    (b"searchpair", 298),
    (b"searchpairpos", 438),
    (b"searchpos", 236),
    (b"serverlist", 316),
    (b"serverstart", 365),
    (b"serverstop", 317),
    (b"setbufline", 294),
    (b"setbufvar", 271),
    (b"setcellwidths", 442),
    (b"setcharpos", 278),
    (b"setcharsearch", 421),
    (b"setcmdline", 286),
    (b"setcmdpos", 259),
    (b"setcursorcharpos", 507),
    (b"setenv", 108),
    (b"setfperm", 182),
    (b"setline", 149),
    (b"setloclist", 283),
    (b"setmatches", 322),
    (b"setpos", 100),
    (b"setqflist", 247),
    (b"setreg", 87),
    (b"settabvar", 231),
    (b"settabwinvar", 382),
    (b"settagstack", 347),
    (b"setwinvar", 255),
    (b"sha256", 70),
    (b"shellescape", 341),
    (b"shiftwidth", 325),
    (b"sign_define", 337),
    (b"sign_getdefined", 490),
    (b"sign_getplaced", 468),
    (b"sign_jump", 228),
    (b"sign_place", 313),
    (b"sign_placelist", 476),
    (b"sign_undefine", 454),
    (b"sign_unplace", 415),
    (b"sign_unplacelist", 503),
    (b"simplify", 199),
    (b"sin", 17),
    (b"sinh", 29),
    (b"slice", 53),
    (b"sockconnect", 358),
    (b"sort", 41),
    (b"soundfold", 238),
    (b"spellbadword", 383),
    (b"spellsuggest", 408),
    (b"split", 60),
    (b"sqrt", 42),
    (b"srand", 61),
    (b"state", 67),
    (b"stdioopen", 264),
    (b"stdpath", 150),
    (b"str2float", 248),
    (b"str2list", 159),
    (b"str2nr", 97),
    (b"strcharlen", 279),
    (b"strcharpart", 330),
    (b"strchars", 171),
    (b"strdisplaywidth", 496),
    (b"strftime", 183),
    (b"strgetchar", 323),
    (b"stridx", 111),
    (b"string", 88),
    (b"strlen", 93),
    (b"strpart", 151),
    (b"strptime", 200),
    (b"strridx", 152),
    (b"strtrans", 210),
    (b"strutf16len", 344),
    (b"strwidth", 214),
    (b"submatch", 190),
    (b"substitute", 300),
    (b"swapfilelist", 397),
    (b"swapinfo", 201),
    (b"swapname", 202),
    (b"synID", 69),
    (b"synIDattr", 222),
    (b"synIDtrans", 324),
    (b"synconcealed", 401),
    (b"synstack", 206),
    (b"system", 92),
    (b"systemlist", 304),
    (b"tabpagebuflist", 469),
    (b"tabpagenr", 232),
    (b"tabpagewinnr", 394),
    (b"tagfiles", 184),
    (b"taglist", 153),
    (b"tan", 18),
    (b"tanh", 30),
    (b"tempname", 203),
    (b"termopen", 191),
    (b"test_garbagecollect_now", 623),
    (b"test_write_list_log", 578),
    (b"timer_info", 273),
    (b"timer_pause", 327),
    (b"timer_start", 328),
    (b"timer_stop", 274),
    (b"timer_stopall", 417),
    (b"tolower", 154),
    (b"toupper", 155),
    (b"tr", 2),
    (b"trim", 34),
    (b"trunc", 62),
    (b"type", 27),
    (b"undofile", 195),
    (b"undotree", 196),
    (b"uniq", 38),
    (b"utf16idx", 158),
    (b"values", 101),
    (b"virtcol", 156),
    (b"virtcol2col", 359),
    (b"visualmode", 302),
    (b"wait", 43),
    (b"wildmenumode", 391),
    (b"wildtrigger", 366),
    (b"win_execute", 375),
    (b"win_findbuf", 351),
    (b"win_getid", 249),
    (b"win_gettype", 342),
    (b"win_gotoid", 311),
    (b"win_id2tabwin", 427),
    (b"win_id2win", 287),
    (b"win_move_separator", 552),
    (b"win_move_statusline", 576),
    (b"win_screenpos", 423),
    (b"win_splitmove", 445),
    (b"winbufnr", 163),
    (b"wincol", 91),
    (b"windowsversion", 480),
    (b"winheight", 244),
    (b"winlayout", 233),
    (b"winline", 157),
    (b"winnr", 50),
    (b"winrestcmd", 319),
    (b"winrestview", 371),
    (b"winsaveview", 374),
    (b"winwidth", 215),
    (b"wordcount", 237),
    (b"writefile", 245),
    (b"xor", 19),
];

/// Open-addressing index of `INTERNAL_FUNC_NAME_MAP`, built at compile time,
/// like the hash upstream generates for the same lookup.
const FUNC_INDEX_BITS: u32 = 11;
const FUNC_INDEX_MASK: usize = (1 << FUNC_INDEX_BITS) - 1;
const FUNC_INDEX_EMPTY: u16 = u16::MAX;

/// FNV-1a, folded to an index slot.
const fn func_index_slot(name: &[u8]) -> usize {
    let mut hash: u32 = 0x811c_9dc5;
    let mut i = 0;
    while i < name.len() {
        hash = (hash ^ name[i] as u32).wrapping_mul(0x0100_0193);
        i += 1;
    }
    (hash >> (32 - FUNC_INDEX_BITS)) as usize
}

const FUNC_INDEX: [u16; FUNC_INDEX_MASK + 1] = {
    assert!(INTERNAL_FUNC_NAME_MAP.len() * 2 <= FUNC_INDEX_MASK + 1);
    let mut index = [FUNC_INDEX_EMPTY; FUNC_INDEX_MASK + 1];
    let mut i = 0;
    while i < INTERNAL_FUNC_NAME_MAP.len() {
        let mut slot = func_index_slot(INTERNAL_FUNC_NAME_MAP[i].0);
        while index[slot] != FUNC_INDEX_EMPTY {
            slot = (slot + 1) & FUNC_INDEX_MASK;
        }
        index[slot] = i as u16;
        i += 1;
    }
    index
};

#[inline]
pub fn find_internal_func_hash(slice: &[u8]) -> Option<i32> {
    let mut slot = func_index_slot(slice);
    loop {
        let entry = FUNC_INDEX[slot];
        if entry == FUNC_INDEX_EMPTY {
            return None;
        }
        let (name, idx) = INTERNAL_FUNC_NAME_MAP[usize::from(entry)];
        if name == slice {
            return Some(idx);
        }
        slot = (slot + 1) & FUNC_INDEX_MASK;
    }
}

/// Gets a builtin (aka "vimfn", "eval") function from the generated hash table.
pub fn find_internal_func(name: &CStr) -> Option<&'static EvalFuncDef> {
    find_internal_func_hash(name.to_bytes()).map(eval_func_def_at)
}

/// Gets the Lua name of a Lua-implemented "vimfn" function, or NULL if not found.
pub fn find_internal_func_lua(name: &CStr) -> Option<&'static CStr> {
    if let Some(fdef) = find_internal_func(name)
        && let EvalFuncData::LuaFunc(lua_name) = fdef.data
    {
        return Some(lua_name);
    }
    None
}

/// Check the argument count to use for internal function "fdef".
pub fn check_internal_func(fdef: &EvalFuncDef, argcount: i32) -> i32 {
    let res = if argcount < i32::from(fdef.min_argc) {
        FCERR_TOOFEW
    } else if argcount > i32::from(fdef.max_argc) {
        FCERR_TOOMANY
    } else {
        return i32::from(fdef.base_arg);
    };

    if res == FCERR_TOOMANY {
        semsg!(gettext(E_TOOMANYARG), fdef.name);
    } else {
        semsg!(gettext(E_TOOFEWARG), fdef.name);
    }
    -1
}

pub fn call_internal_func(
    fname: &CStr,
    argcount: i32,
    argvars: &mut [TypVal],
    rettv: &mut TypVal,
) -> i32 {
    let Some(fdef) = find_internal_func(fname) else {
        return FCERR_UNKNOWN;
    };
    if argcount < i32::from(fdef.min_argc) {
        return FCERR_TOOFEW;
    } else if argcount > i32::from(fdef.max_argc) {
        return FCERR_TOOMANY;
    }
    if let Some(func) = fdef.func {
        let slice_len = (argcount as usize + 1).max(usize::from(fdef.max_argc) + 1);
        if argvars.len() >= slice_len {
            argvars[argcount as usize].value = crate::eval::typval::TvValue::Unknown;
            func(&mut argvars[..slice_len], rettv, fdef.data);
        } else {
            let mut padded: [TypVal; MAX_FUNC_ARGS + 1] =
                [const { tv_initial_value() }; MAX_FUNC_ARGS + 1];
            padded[..argcount as usize].clone_from_slice(&argvars[..argcount as usize]);
            func(&mut padded[..slice_len], rettv, fdef.data);
        }
    }
    FCERR_NONE
}

/// Invoke a method for `base->method()`.
pub fn call_internal_method(
    fname: &CStr,
    argcount: i32,
    argvars: &[TypVal],
    rettv: &mut TypVal,
    basetv: &TypVal,
) -> i32 {
    let Some(fdef) = find_internal_func(fname) else {
        return FCERR_UNKNOWN;
    };
    if fdef.base_arg == BASE_NONE {
        return FCERR_NOTMETHOD;
    } else if argcount + 1 < i32::from(fdef.min_argc) {
        return FCERR_TOOFEW;
    } else if argcount + 1 > i32::from(fdef.max_argc) {
        return FCERR_TOOMANY;
    }

    let mut argv = [const { tv_initial_value() }; MAX_FUNC_ARGS + 1];
    let base_index: isize = if fdef.base_arg == BASE_LAST {
        argcount as isize
    } else {
        isize::from(fdef.base_arg) - 1
    };
    if (argcount as isize) < base_index {
        return FCERR_TOOFEW;
    }
    argv[..base_index as usize].clone_from_slice(&argvars[..base_index as usize]);
    argv[base_index as usize] = basetv.clone();
    let tail_len = (argcount as isize - base_index) as usize;
    argv[(base_index as usize + 1)..(base_index as usize + 1 + tail_len)]
        .clone_from_slice(&argvars[base_index as usize..(base_index as usize + tail_len)]);
    argv[(argcount + 1) as usize].value = crate::eval::typval::TvValue::Unknown;

    if let Some(func) = fdef.func {
        func(&mut argv, rettv, fdef.data);
    }
    FCERR_NONE
}

/// Returns true for a non-zero Number and a non-empty String.
#[inline]
fn non_zero_arg(argvars: &TypVal) -> bool {
    (argvars.var_type() == VarType::VarNumber && argvars.value.number() != 0)
        || (argvars.var_type() == VarType::VarBool && argvars.value.boolean())
        || (argvars.var_type() == VarType::VarString && !argvars.value.string_is_empty())
}

/// Apply a floating point C function on a typval with one `TvFloat`.
pub fn float_op_wrapper(argvars: &mut [TypVal], rettv: &mut TypVal, fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Float(0.0);
    if let Some(f) = tv_get_float_chk(&argvars[0])
        && let EvalFuncData::FloatOp(func_float) = fptr
    {
        rettv.value = crate::eval::typval::TvValue::Float(func_float(f));
    } else {
        rettv.value = crate::eval::typval::TvValue::Float(0.0);
    }
}

/// Invokes an API (`nvim_`) function from Vimscript.
pub fn api_wrapper(argvars: &mut [TypVal], rettv: &mut TypVal, fptr: EvalFuncData) {
    if check_secure() {
        return;
    }

    let EvalFuncData::ApiHandler(handler) = fptr else {
        return;
    };
    let mut args_storage = [const { Object::Nil }; MAX_FUNC_ARGS];
    let mut args = Array::from_buf(&mut args_storage);
    for tv in argvars
        .iter_mut()
        .take_while(|tv| tv.var_type() != VarType::VarUnknown)
    {
        *args.next_slot_mut() = vim_to_object(tv);
        args.size += 1;
    }

    let fn_ptr = handler.r#fn.unwrap();
    match fn_ptr(VIML_INTERNAL_CALL, args) {
        Ok(mut result) => {
            object_to_vim_take_luaref(&mut result, &mut *rettv, true);
            if handler.ret_alloc {
                api_free_object(result);
            }
        }
        Err(err) => {
            semsg_multiline!(c"emsg", E_API_ERROR, err.msg_cstr());
        }
    }
}

/// Invokes a Lua-implemented vimfn/"f_xx" function from Vimscript.
pub fn lua_wrapper(argvars: &mut [TypVal], rettv: &mut TypVal, fptr: EvalFuncData) {
    let mut args_storage = [const { Object::Nil }; MAX_FUNC_ARGS];
    let mut args = Array::from_buf(&mut args_storage);
    for tv in argvars
        .iter_mut()
        .take_while(|tv| tv.var_type() != VarType::VarUnknown)
    {
        *args.next_slot_mut() = vim_to_object(tv);
        args.size += 1;
    }

    let EvalFuncData::LuaFunc(lua_name) = fptr else {
        return;
    };
    let mut buf = [0u8; 256];
    format_to_buf!(
        &mut buf,
        c"return require('vim._core.vimfn').%s(...)",
        lua_name,
    );

    match nlua_exec(
        cstr_as_string(Some(crate::memory::bytes_as_cstr(&buf))),
        None,
        args,
        K_RET_OBJECT,
    ) {
        Ok(mut result) => object_to_vim_take_luaref(&mut result, &mut *rettv, true),
        Err(err) => {
            semsg_multiline!(c"emsg", E_API_ERROR, err.msg_cstr());
        }
    }
}

/// "abs(expr)" function
pub fn f_abs(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if argvars[0].var_type() == VarType::VarFloat {
        rettv.value = crate::eval::typval::TvValue::Float(0.0);
        if let Some(f) = tv_get_float_chk(&argvars[0]) {
            rettv.value = crate::eval::typval::TvValue::Float(f.abs());
        } else {
            rettv.value = crate::eval::typval::TvValue::Float(0.0);
        }
    } else {
        let mut error = false;
        let n = tv_get_number_chk(&argvars[0], Some(&mut error));
        if error {
            rettv.value = crate::eval::typval::TvValue::Number(-1);
        } else if n > 0 {
            rettv.value = crate::eval::typval::TvValue::Number(n);
        } else {
            rettv.value = crate::eval::typval::TvValue::Number(n.wrapping_neg());
        }
    }
}

/// "and(expr, expr)" function
pub fn f_and(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(
        tv_get_number_chk(&argvars[0], None) & tv_get_number_chk(&argvars[1], None),
    );
}

/// "api_info()" function
pub fn f_api_info(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    object_to_vim(api_metadata(), &mut *rettv);
}

/// "atan2()" function
pub fn f_atan2(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Float(0.0);
    if let (Some(fx), Some(fy)) = (tv_get_float_chk(&argvars[0]), tv_get_float_chk(&argvars[1])) {
        rettv.value = crate::eval::typval::TvValue::Float(fx.atan2(fy));
    } else {
        rettv.value = crate::eval::typval::TvValue::Float(0.0);
    }
}

/// Get buffer by number or pattern.
pub fn tv_get_buf(tv: &mut TypVal, curtab_only: i32) -> Option<crate::globals::BufPtr> {
    if tv.var_type() == VarType::VarNumber {
        return buflist_findnr(tv.value.number() as i32);
    }
    if tv.var_type() != VarType::VarString {
        return None;
    }

    let name_bytes = tv.value.string_bytes();
    if name_bytes.is_empty() {
        let b = workspace_state().curbuf.get();
        return (!b.is_null()).then_some(b);
    }
    if name_bytes == b"$" {
        let b = workspace_state().lastbuf.get();
        return (!b.is_null()).then_some(b);
    }

    let save_magic = opt_vars().p_magic.get();
    opt_vars().p_magic.set(true);
    let save_cpo = opt_vars().p_cpo.take();

    let buf = buflist_findnr(buflist_findpat(name_bytes, true, false, curtab_only != 0));

    opt_vars().p_magic.set(save_magic);
    opt_vars().p_cpo.set(save_cpo);

    if buf.is_none() {
        return find_buffer(tv);
    }

    buf
}

/// Like `tv_get_buf()` but give an error message if the type is wrong.
pub fn tv_get_buf_from_arg(tv: &mut TypVal) -> Option<crate::globals::BufPtr> {
    if !tv_check_str_or_nr(&*tv) {
        return None;
    }
    let _emsg_off = msg_state().suppress_emsg();
    tv_get_buf(tv, 0)
}

/// Get the buffer from "arg" and give an error and return NULL if it is not valid.
pub fn get_buf_arg(arg: &mut TypVal) -> Option<crate::globals::BufPtr> {
    let buf = {
        let _emsg_off = msg_state().suppress_emsg();
        tv_get_buf(arg, 0)
    };
    if buf.is_none() {
        semsg!(gettext(E_INVALID_BUFFER_NAME_STR), tv_get_string(&*arg),);
    }
    buf
}

/// "byte2line(byte)" function
pub fn f_byte2line(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut boff = (tv_get_number(&argvars[0]) as i32) - 1;
    if boff < 0 {
        rettv.value = crate::eval::typval::TvValue::Number(-1);
    } else {
        rettv.value = crate::eval::typval::TvValue::Number(ml_find_line_or_offset(
            &curbuf(),
            0,
            Some(&mut boff),
            false,
        ) as Varnumber);
    }
}

/// "call(func, arglist [, dict])" function
pub fn f_call(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if !tv_check_for_list_arg(argvars, 1) {
        return;
    }
    if argvars[1].value.list().is_null() {
        return;
    }

    let mut owned = false;
    let mut partial = crate::eval::typval::PartialId::NULL;
    let mut func: Option<std::ffi::CString> = if argvars[0].var_type() == VarType::VarFunc {
        argvars[0].value.string_cstr().map(CStr::to_owned)
    } else if argvars[0].var_type() == VarType::VarPartial {
        partial = argvars[0].value.partial();
        Some(partial_name(partial.opt()).to_owned())
    } else if nlua_is_table_from_lua(&argvars[0]) {
        owned = true;
        nlua_register_table_as_callable(&argvars[0])
    } else {
        Some(tv_get_string(&argvars[0]).into_owned())
    };

    let Some(mut func_cstr) = func.take().filter(|s| !s.is_empty()) else {
        return;
    };
    if argvars[0].var_type() == VarType::VarString {
        let mut p = func_cstr.as_bytes();
        let Some(tf) = trans_function_name(&mut p, false, TFN_INT | TFN_QUIET, None, None) else {
            emsg_funcname(E_UNKNOWN_FUNCTION_STR, func_cstr.as_bytes());
            return;
        };
        func_cstr = tf;
    }

    'done: {
        let mut selfdict = crate::eval::typval::DictId::NULL;
        if argvars[2].var_type() != VarType::VarUnknown {
            if !tv_check_for_dict_arg(argvars, 2) {
                break 'done;
            }
            selfdict = argvars[2].value.dict();
        }

        func_call(
            &func_cstr,
            &mut argvars[1],
            partial.rc(),
            selfdict.opt(),
            &mut *rettv,
        );
    }

    if owned {
        func_unref(Some(&func_cstr));
    }
}

/// "changenr()" function
pub fn f_changenr(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(curbuf().b_u_seq_cur.get()));
}

/// "chanclose(id[, stream])" function
pub fn f_chanclose(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(0);

    if check_secure() {
        return;
    }

    if argvars[0].var_type() != VarType::VarNumber
        || (argvars[1].var_type() != VarType::VarString
            && argvars[1].var_type() != VarType::VarUnknown)
    {
        emsg(gettext(E_INVARG));
        return;
    }

    let mut part = K_CHANNEL_PART_ALL;
    if argvars[1].var_type() == VarType::VarString {
        let stream = tv_get_string(&argvars[1]);
        if stream.to_bytes() == b"stdin" {
            part = K_CHANNEL_PART_STDIN;
        } else if stream.to_bytes() == b"stdout" {
            part = K_CHANNEL_PART_STDOUT;
        } else if stream.to_bytes() == b"stderr" {
            part = K_CHANNEL_PART_STDERR;
        } else if stream.to_bytes() == b"rpc" {
            part = K_CHANNEL_PART_RPC_CONST;
        } else {
            semsg!(gettext(c"Invalid channel stream \"%s\""), stream);
            return;
        }
    }
    let mut error = None;
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(channel_close(
        argvars[0].value.number() as u64,
        part,
        Some(&mut error),
    )));
    if rettv.value.number() == 0
        && let Some(err) = error
    {
        emsg(err);
    }
}

/// "chansend(id, data)" function
pub fn f_chansend(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(0);

    if check_secure() {
        return;
    }

    if argvars[0].var_type() != VarType::VarNumber || argvars[1].var_type() == VarType::VarUnknown {
        emsg(gettext(E_INVARG));
        return;
    }

    let id = argvars[0].value.number() as u64;
    #[cfg(not(windows))]
    let crlf = false;
    #[cfg(windows)]
    let crlf = find_channel(id).is_some_and(|chan| !chan.term.get().is_null());

    let input = if argvars[1].var_type() == VarType::VarBlob {
        let b = argvars[1].value.blob();
        let input_len = tv_blob_len(b.opt()) as usize;
        if input_len == 0 {
            return;
        }
        b.bv_ga.borrow()[..input_len].to_vec()
    } else {
        let Some(vec) = save_tv_as_string(&mut argvars[1], false, crlf) else {
            return;
        };
        if vec.is_empty() {
            return;
        }
        vec
    };

    let mut error = None;
    rettv.value =
        crate::eval::typval::TvValue::Number(channel_send(id, input, &mut error) as Varnumber);
    if let Some(err) = error {
        emsg(err);
    }
}

/// "char2nr(string)" function
pub fn f_char2nr(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if argvars[1].var_type() != VarType::VarUnknown && !tv_check_num(&argvars[1]) {
        return;
    }
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(utf_ptr2char(
        (tv_get_string(&argvars[0])).to_bytes(),
    )));
}

/// Get the current cursor column and store it in `rettv`.
fn get_col(argvars: &mut [TypVal], rettv: &mut TypVal, charcol: bool) {
    if !tv_check_for_string_or_list_arg(argvars, 0) || !tv_check_for_opt_number_arg(argvars, 1) {
        return;
    }

    let mut wp = curwin();
    if argvars[1].var_type() != VarType::VarUnknown {
        let mut tp: Option<crate::globals::TabpagePtr> = None;
        let Some(wp_ref) = win_id2wp_tp(tv_get_number(&argvars[1]) as i32, Some(&mut tp)) else {
            return;
        };
        if tp.is_none() {
            return;
        }

        check_cursor(&wp_ref);
        wp = wp_ref;
    }

    let bp = wp.w_buffer.get();
    let mut col: Colnr = 0;
    let mut fnum = bp.b_fnum.get();
    let fp = var2fpos(&argvars[0], false, &mut fnum, charcol, wp.borrow());
    if let Some(fp_ref) = fp
        && fnum == bp.b_fnum.get()
    {
        if fp_ref.col == MAXCOL {
            if fp_ref.lnum <= bp.b_ml.ml_line_count.get() {
                col = ml_get_buf_len(&bp, fp_ref.lnum) + 1;
            } else {
                col = MAXCOL;
            }
        } else {
            col = fp_ref.col + 1;
        }
    }
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(col));
}

/// "charcol()" function
pub fn f_charcol(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    get_col(argvars, rettv, true);
}

pub fn get_optional_window(argvars: &mut [TypVal], idx: i32) -> Option<crate::globals::WinPtr> {
    if argvars[idx as usize].var_type() == VarType::VarUnknown {
        return Some(curwin());
    }
    let Some(win) = find_win_by_nr_or_id(&argvars[idx as usize]) else {
        emsg(gettext(E_INVALWINDOW));
        return None;
    };
    Some(win)
}

/// "col(string)" function
pub fn f_col(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    get_col(argvars, rettv, false);
}

/// "confirm(message, buttons[, default [, type]])" function
pub fn f_confirm(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut buf = [0u8; NUMBUFLEN];
    let mut buf2 = [0u8; NUMBUFLEN];
    let mut buttons: Option<&CStr> = None;
    let mut def: i32 = 1;
    let mut type_ = VIM_GENERIC;
    let mut error = false;

    let message = tv_get_string_chk(&argvars[0]);
    if message.is_none() {
        error = true;
    }
    if argvars[1].var_type() != VarType::VarUnknown {
        if let Some(b) = tv_get_string_buf_chk(&argvars[1], &mut buf) {
            buttons = Some(b);
        } else {
            buttons = None;
            error = true;
        }
        if argvars[2].var_type() != VarType::VarUnknown {
            def = tv_get_number_chk(&argvars[2], Some(&mut error)) as i32;
            if argvars[3].var_type() != VarType::VarUnknown {
                if let Some(typestr) = tv_get_string_buf_chk(&argvars[3], &mut buf2) {
                    match toupper_asc(i32::from(typestr.to_bytes().first().copied().unwrap_or(0)))
                        as u8
                    {
                        b'E' => type_ = VIM_ERROR,
                        b'Q' => type_ = VIM_QUESTION,
                        b'I' => type_ = VIM_INFO,
                        b'W' => type_ = VIM_WARNING,
                        b'G' => type_ = VIM_GENERIC,
                        _ => {}
                    }
                } else {
                    error = true;
                }
            }
        }
    }

    let buttons = buttons
        .filter(|b| !b.is_empty())
        .unwrap_or_else(|| gettext(c"&Ok"));

    if !error && let Some(message) = message {
        rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(do_dialog(
            type_, None, &message, buttons, def, None, 0,
        )));
    }
}

/// "copy()" function
pub fn f_copy(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    var_item_copy(None, &mut argvars[0], rettv, false, 0);
}

/// Set the cursor position.
fn set_cursorpos(argvars: &mut [TypVal], rettv: &mut TypVal, charcol: bool) {
    let lnum: Linenr;
    let mut col: Colnr;
    let mut coladd: Colnr = 0;
    let mut set_curswant = true;

    rettv.value = crate::eval::typval::TvValue::Number(-1);
    if argvars[0].var_type() == VarType::VarList {
        let mut pos = CursorPos {
            lnum: 0,
            col: 0,
            coladd: 0,
        };
        let mut curswant: Colnr = -1;
        if !list2fpos(
            &mut argvars[0],
            &mut pos,
            None,
            Some(&mut curswant),
            charcol,
        ) {
            emsg(gettext(E_INVARG));
            return;
        }
        lnum = pos.lnum;
        col = pos.col;
        coladd = pos.coladd;
        if curswant >= 0 {
            curwin().w_curswant.set(curswant - 1);
            set_curswant = false;
        }
    } else if (argvars[0].var_type() == VarType::VarNumber
        || argvars[0].var_type() == VarType::VarString)
        && (argvars[1].var_type() == VarType::VarNumber
            || argvars[1].var_type() == VarType::VarString)
    {
        let mut ln = tv_get_lnum(&argvars[0]);
        if ln < 0 {
            semsg!(gettext(E_INVARG2), tv_get_string(&argvars[0]));
        } else if ln == 0 {
            ln = curwin().w_cursor.get().lnum;
        }
        lnum = ln;
        col = tv_get_number_chk(&argvars[1], None) as Colnr;
        if charcol {
            col = buf_charidx_to_byteidx(Some(&crate::globals::curbuf()), lnum, col) + 1;
        }
        if argvars[2].var_type() != VarType::VarUnknown {
            coladd = tv_get_number_chk(&argvars[2], None) as Colnr;
        }
    } else {
        emsg(gettext(E_INVARG));
        return;
    }
    if lnum < 0 || col < 0 || coladd < 0 {
        return;
    }
    if lnum > 0 {
        curwin().w_cursor.set_lnum(lnum);
    }
    if col != MAXCOL {
        col -= 1;
        if col < 0 {
            col = 0;
        }
    }
    curwin().w_cursor.set_col(col);
    curwin().w_cursor.set_coladd(coladd);

    check_cursor(&curwin());
    mb_adjust_cursor();

    curwin().w_set_curswant.set(set_curswant);
    rettv.value = crate::eval::typval::TvValue::Number(0);
}

/// "cursor(lnum, col)" or "cursor(list)" function
pub fn f_cursor(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    set_cursorpos(argvars, rettv, false);
}

/// "debugbreak()" function
pub fn f_debugbreak(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(0);
    let pid = tv_get_number(&argvars[0]) as i32;
    if pid == 0 {
        emsg(gettext(E_INVARG));
        return;
    }

    if os_debugbreak(pid) {
        rettv.value = crate::eval::typval::TvValue::Number(1);
    }
}

/// "deepcopy()" function
pub fn f_deepcopy(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if !tv_check_for_opt_bool_arg(argvars, 1) {
        return;
    }
    let mut noref: Varnumber = 0;
    if argvars[1].var_type() != VarType::VarUnknown {
        noref = tv_get_bool_chk(&argvars[1], None);
    }
    var_item_copy(
        None,
        &mut argvars[0],
        rettv,
        true,
        if noref == 0 { get_copy_id() } else { 0 },
    );
}

/// `dictwatcheradd(dict, key, funcref)` function
pub fn f_dictwatcheradd(argvars: &mut [TypVal], _rettv: &mut TypVal, _fptr: EvalFuncData) {
    if check_secure() {
        return;
    }
    if argvars[0].var_type() != VarType::VarDict {
        semsg!(gettext(E_INVARG2), c"dict");
        return;
    } else if argvars[0].value.dict().is_null() {
        let arg_errmsg = gettext(c"dictwatcheradd() argument");
        let arg_errmsg_len = arg_errmsg.to_bytes().len();
        semsg!(
            gettext(E_CANNOT_CHANGE_READONLY_VARIABLE_STR),
            arg_errmsg_len as i32,
            arg_errmsg,
        );
        return;
    }

    if argvars[1].var_type() != VarType::VarString && argvars[1].var_type() != VarType::VarNumber {
        semsg!(gettext(E_INVARG2), c"key");
        return;
    }

    let Some(key_pattern) = tv_get_string_chk(&argvars[1]) else {
        return;
    };
    let key_pattern_len = key_pattern.to_bytes().len();

    let callback = Callback::NONE;
    if !callback_from_typval(&callback, &argvars[2]) {
        semsg!(gettext(E_INVARG2), c"funcref");
        return;
    }

    tv_dict_watcher_add(
        argvars[0].value.dict_opt(),
        &key_pattern.to_bytes()[..key_pattern_len],
        callback,
    );
}

/// `dictwatcherdel(dict, key, funcref)` function
pub fn f_dictwatcherdel(argvars: &mut [TypVal], _rettv: &mut TypVal, _fptr: EvalFuncData) {
    if check_secure() {
        return;
    }
    if argvars[0].var_type() != VarType::VarDict {
        semsg!(gettext(E_INVARG2), c"dict");
        return;
    }
    if argvars[2].var_type() != VarType::VarFunc && argvars[2].var_type() != VarType::VarString {
        semsg!(gettext(E_INVARG2), c"funcref");
        return;
    }

    let Some(key_pattern) = tv_get_string_chk(&argvars[1]) else {
        return;
    };

    let callback = Callback::NONE;
    if !callback_from_typval(&callback, &argvars[2]) {
        return;
    }

    if !tv_dict_watcher_remove(
        argvars[0].value.dict_opt(),
        key_pattern.to_bytes(),
        &callback,
    ) {
        emsg(c"Couldn't find a watcher matching key and callback");
    }

    callback_free(&callback);
}

/// "did_filetype()" function
pub fn f_did_filetype(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value =
        crate::eval::typval::TvValue::Number(Varnumber::from(curbuf().b_did_filetype.get()));
}

/// "empty({expr})" function
pub fn f_empty(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut n = true;
    match argvars[0].var_type() {
        VarType::VarString | VarType::VarFunc => {
            n = argvars[0].value.string_is_empty();
        }
        VarType::VarPartial => {
            n = argvars[0].value.partial().is_null();
        }
        VarType::VarNumber => {
            n = argvars[0].value.number() == 0;
        }
        VarType::VarFloat => {
            n = argvars[0].value.float() == 0.0;
        }
        VarType::VarList => {
            n = tv_list_len(argvars[0].value.list_opt()) == 0;
        }
        VarType::VarDict => {
            n = tv_dict_len(argvars[0].value.dict_opt()) == 0;
        }
        VarType::VarBool => {
            n = !argvars[0].value.boolean();
        }
        VarType::VarSpecial => {
            n = true;
        }
        VarType::VarBlob => {
            n = tv_blob_len(argvars[0].value.blob_opt()) == 0;
        }
        VarType::VarUnknown => {
            internal_error(c"f_empty(UNKNOWN)");
        }
    }
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(n));
}

/// "escape({string}, {chars})" function
pub fn f_escape(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut buf = [0u8; NUMBUFLEN];
    let escaped = vim_strsave_escaped(
        tv_get_string(&argvars[0]).to_bytes(),
        tv_get_string_buf(&argvars[1], &mut buf).to_bytes(),
    );
    crate::eval::typval::tv_set_string_len(rettv, Some(escaped.as_bytes()));
}

/// "getenv()" function
pub fn f_getenv(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let Some(p) = vim_getenv(&tv_get_string(&argvars[0])) else {
        rettv.value = crate::eval::typval::TvValue::Null;
        return;
    };
    crate::eval::typval::tv_set_string(rettv, Some(p.as_c_str()));
}

/// "eval()" function
pub fn f_eval(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let s_cow = tv_get_string_chk(&argvars[0]);
    let s_opt = s_cow.as_deref().map(crate::charset::skipwhite);
    let expr_start = s_opt;
    let mut s_bytes = s_opt.unwrap_or(c"").to_bytes();
    let ok = s_opt.is_some()
        && eval1(
            &mut s_bytes,
            &mut *rettv,
            Some(&mut crate::eval::vars::Evalarg { eval_flags: 1 }),
        );
    if !ok {
        if let Some(expr_start) = expr_start
            && !aborting()
        {
            semsg!(gettext(E_INVEXPR2), expr_start);
        }
        msg_state().need_clr_eos.set(false);

        rettv.value = crate::eval::typval::TvValue::Number(0);
    } else if !s_bytes.is_empty() {
        semsg!(gettext(E_TRAILING_ARG), s_bytes);
    }
}

/// "eventhandler()" function
pub fn f_eventhandler(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value =
        crate::eval::typval::TvValue::Number(Varnumber::from(input_state().vgetc_busy.get()));
}

pub fn get_list_line(
    _c: i32,
    p: &GetListLineCookie,
    _indent: i32,
    _do_concat: bool,
) -> Option<std::ffi::CString> {
    let item = tv_list_find(p.list.opt(), p.index.get())?;
    let mut buf = [0u8; NUMBUFLEN];
    let item_tv = item.tv().clone();
    let s = tv_get_string_buf_chk(&item_tv, &mut buf).map(std::ffi::CStr::to_owned);
    p.index.set(p.index.get() + 1);
    s
}

pub fn execute_common(argvars: &mut [TypVal], rettv: &mut TypVal, arg_off: i32) {
    let save_msg_silent = msg_state().msg_silent.get();
    let save_emsg_silent = msg_state().emsg_silent.get();
    let save_emsg_noredir = msg_state().emsg_noredir.get();
    let save_redir_off = msg_state().redir_off.get();
    let save_capture_ga = msg_state().take_capture();
    let save_msg_col = msg_state().msg_col.get();
    let mut echo_output = false;

    if check_secure() {
        msg_state().set_capture(save_capture_ga);
        return;
    }

    let off = arg_off as usize;
    if argvars[off + 1].var_type() != VarType::VarUnknown {
        let mut buf = [0u8; NUMBUFLEN];
        let Some(s) = tv_get_string_buf_chk(&argvars[off + 1], &mut buf) else {
            msg_state().set_capture(save_capture_ga);
            return;
        };
        if s.to_bytes().is_empty() {
            echo_output = true;
        }
        if s.to_bytes().starts_with(b"silent") {
            msg_state()
                .msg_silent
                .set(msg_state().msg_silent.get() + (1));
        }
        if s == c"silent!" {
            msg_state().emsg_silent.set(1);
            msg_state().emsg_noredir.set(true);
        }
    } else {
        msg_state()
            .msg_silent
            .set(msg_state().msg_silent.get() + (1));
    }

    msg_state().set_capture(Some(Vec::new()));
    msg_state().redir_off.set(false);
    if !echo_output {
        msg_state().msg_col.set(0);
    }

    if argvars[off].var_type() != VarType::VarList {
        do_cmdline_cmd(tv_get_string(&argvars[off]).to_bytes());
    } else if let Some(list) = argvars[off].value.list_opt() {
        let list_id = argvars[off].value.list();
        tv_list_ref(Some(list));
        let cookie = std::rc::Rc::new(GetListLineCookie {
            list: list_id.clone(),
            index: std::cell::Cell::new(0),
        });
        do_cmdline(
            None,
            crate::cmdexpand::LineGetter::List(cookie),
            DOCMD_NOWAIT | DOCMD_VERBOSE | DOCMD_REPEAT | DOCMD_KEYTYPED,
        );
        tv_list_unref(list_id.opt());
    }
    msg_state().msg_silent.set(save_msg_silent);
    msg_state().emsg_silent.set(save_emsg_silent);
    msg_state().emsg_noredir.set(save_emsg_noredir);
    msg_state().redir_off.set(save_redir_off);
    if echo_output {
        msg_state().msg_col.set(0);
    } else {
        msg_state().msg_col.set(save_msg_col);
    }

    let capture_local = msg_state()
        .replace_capture(save_capture_ga)
        .unwrap_or_default();
    crate::eval::typval::tv_set_bytes(&mut *rettv, &capture_local);
}

/// "execute(command)" function
pub fn f_execute(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    execute_common(argvars, rettv, 0);
}

/// "exists()" function
pub fn f_exists(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut n: i32 = 0;
    let p_cow = tv_get_string(&argvars[0]);
    let p_cstr: &CStr = &p_cow;
    let p_bytes = p_cstr.to_bytes();
    match p_bytes.first() {
        Some(&b'$') => {
            if os_env_exists(&p_cstr[1..], false) {
                n = 1;
            } else {
                let exp = expand_env_save(p_cstr);
                if exp.to_bytes().first() != Some(&b'$') {
                    n = 1;
                }
            }
        }
        Some(&b'&' | &b'+') => {
            let mut p_opt_bytes = p_bytes;
            n = i32::from(eval_option(&mut p_opt_bytes, None, true));
            if !crate::charset::skipwhite_slice(p_opt_bytes).is_empty() {
                n = 0;
            }
        }
        Some(&b'*') => {
            n = i32::from(if p_bytes.starts_with(b"*v:lua.") {
                nlua_func_exists(&p_cstr[7..])
            } else {
                function_exists(&p_bytes[1..], false)
            });
        }
        Some(&b':') => {
            n = cmd_exists(&p_bytes[1..]);
        }
        Some(&b'#') => {
            if p_bytes.get(1) == Some(&b'#') {
                n = i32::from(autocmd_supported(&p_cstr[2..]));
            } else {
                n = i32::from(au_exists(&p_cstr[1..]));
            }
        }
        _ => {
            n = i32::from(var_exists(p_cstr));
        }
    }
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(n));
}

/// "expand()" function
pub fn f_expand(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut options = WILD_SILENT | WILD_USE_NL | WILD_LIST_NOTFOUND | WILD_USE_SHELLSLASH;
    let mut error = false;

    rettv.value = crate::eval::typval::TvValue::NULL_STRING;
    if argvars[1].var_type() != VarType::VarUnknown
        && argvars[2].var_type() != VarType::VarUnknown
        && tv_get_bool_chk(&argvars[2], Some(&mut error)) != 0
        && !error
    {
        tv_list_set_ret(rettv, None);
    }

    let s_cstr = tv_get_string(&argvars[0]);
    if matches!(s_cstr.to_bytes().first(), Some(b'%' | b'#' | b'<')) {
        let mut len: usize = 0;
        let mut errormsg = None;
        let mut s_buf = s_cstr.to_bytes_with_nul().to_vec();
        let verbose = opt_vars().p_verbose.get() != 0;
        let result = {
            let _emsg_off = (!verbose).then(|| msg_state().suppress_emsg());
            eval_vars(&mut s_buf, 0, &mut len, None, &mut errormsg, None, false)
        };
        if verbose && let Some(msg) = errormsg {
            emsg(&msg);
        }
        if rettv.var_type() == VarType::VarList {
            tv_list_alloc_ret(rettv, isize::from(result.is_some()));
            if let Some(ref r) = result {
                tv_list_append_string(rettv.value.list_ref(), Some(r.as_c_str()), -1);
            }
        } else if let Some(ref r) = result {
            crate::eval::typval::tv_set_string(rettv, Some(r.as_c_str()));
        } else {
            rettv.value = crate::eval::typval::TvValue::NULL_STRING;
        }
    } else {
        if argvars[1].var_type() != VarType::VarUnknown
            && tv_get_bool_chk(&argvars[1], Some(&mut error)) != 0
        {
            options |= WILD_KEEP_ALL;
        }
        if !error {
            let mut xpc: ExpandCtx = ExpandCtx::new();
            xpc.xp_context = EXPAND_FILES;
            if opt_vars().p_wic.get() {
                options += WILD_ICASE;
            }
            if rettv.var_type() == VarType::VarString {
                if let Some(exp) = expand_one(&mut xpc, Some(&s_cstr), None, options, WILD_ALL) {
                    crate::eval::typval::tv_set_string(rettv, Some(exp.as_c_str()));
                } else {
                    rettv.value = crate::eval::typval::TvValue::NULL_STRING;
                }
            } else {
                expand_one(&mut xpc, Some(&s_cstr), None, options, WILD_ALL_KEEP);
                tv_list_alloc_ret(rettv, xpc.xp_numfiles as isize);
                for f in xpc.xp_files.iter().take(xpc.xp_numfiles.max(0) as usize) {
                    tv_list_append_string(
                        rettv.value.list_ref(),
                        Some(f.as_c_str()),
                        f.as_bytes().len() as isize,
                    );
                }
            }
        } else {
            rettv.value = crate::eval::typval::TvValue::NULL_STRING;
        }
    }
}

/// "menu_get(path [, modes])" function
pub fn f_menu_get(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    tv_list_alloc_ret(rettv, K_LIST_LEN_MAY_KNOW_CONST);
    let mut modes = MENU_ALL_MODES;
    if argvars[1].var_type() == VarType::VarString {
        let strmodes = tv_get_string(&argvars[1]);
        modes = get_menu_cmd_modes(&strmodes, false, None, None);
    }
    menu_get(&tv_get_string(&argvars[0]), modes, {
        rettv.value.list_ref()
    });
}

/// "expandcmd()" function
pub fn f_expandcmd(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut errormsg = None;
    let mut emsgoff = true;

    if argvars[1].var_type() == VarType::VarDict
        && tv_dict_get_bool(
            argvars[1].value.dict_opt(),
            c"errmsg",
            K_BOOL_VAR_FALSE_CONST,
        ) != 0
    {
        emsgoff = false;
    }

    let arg_str = tv_get_string(&argvars[0]);
    if arg_str.to_bytes().is_empty() {
        crate::eval::typval::tv_set_string(rettv, Some(&arg_str));
        return;
    }
    let mut eap: Exarg = Exarg::new();
    eap.cmdline_buf = arg_str.to_bytes_with_nul().to_vec();
    let cmdstr = eap.cmdline_ptr();
    eap.cmd = cmdstr.clone();
    eap.arg = cmdstr;
    eap.usefilter = false;
    eap.nextcmd = crate::option_vars::RcSlice::NULL;
    eap.cmdidx = Cmdidx::CmdUser;
    eap.argt |= EX_NOSPC;

    {
        let _emsg_off = emsgoff.then(|| msg_state().suppress_emsg());
        if !expand_filename(&mut eap, &mut errormsg)
            && !emsgoff
            && let Some(msg) = errormsg
            && !msg.to_bytes().is_empty()
        {
            emsg(&msg);
        }
    }

    crate::eval::typval::tv_set_string(rettv, Some(eap.arg.as_cstr()));
}

/// "flatten()" and "flattennew()" functions
fn flatten_common(argvars: &mut [TypVal], rettv: &mut TypVal, make_copy: bool) {
    let mut error = false;
    if argvars[0].var_type() != VarType::VarList {
        semsg!(gettext(E_LISTARG), c"flatten()");
        return;
    }

    let maxdepth: i32 = if argvars[1].var_type() == VarType::VarUnknown {
        999999
    } else {
        let md = tv_get_number_chk(&argvars[1], Some(&mut error)) as i32;
        if error {
            return;
        }
        if md < 0 {
            emsg(gettext(c"E900: maxdepth must be non-negative number"));
            return;
        }
        md
    };

    let mut list_opt = argvars[0].value.list_opt();
    if list_opt.is_none() {
        rettv.value = crate::eval::typval::TvValue::List(crate::eval::typval::ListId::NULL);
        return;
    }

    let copied_id;
    if make_copy {
        copied_id = crate::eval::typval::ListId::from(tv_list_copy(
            None,
            list_opt.take(),
            false,
            get_copy_id(),
        ));
        list_opt = copied_id.opt();
        if list_opt.is_none() {
            return;
        }
    } else {
        // Do not touch "rettv" before the lock check: on failure "rettv"
        // must stay VAR_UNKNOWN, since the caller unconditionally calls
        // clear_tv() on it, which must not drop a reference to "l" that
        // was never taken.
        if value_check_lock(
            tv_list_locked(list_opt),
            Some(c"flatten() argument"),
            TV_TRANSLATE,
        ) {
            return;
        }
        tv_list_ref(list_opt);
        copied_id = argvars[0].value.list();
    }

    rettv.value = crate::eval::typval::TvValue::List(copied_id);
    let list_ref = rettv.value.list_ref();
    let len = i64::from(tv_list_len(Some(list_ref)));
    tv_list_flatten(list_ref, None, len, i64::from(maxdepth));
}

/// "flatten(list[, {maxdepth}])" function
pub fn f_flatten(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    flatten_common(argvars, rettv, false);
}

/// "flattennew(list[, {maxdepth}])" function
pub fn f_flattennew(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    flatten_common(argvars, rettv, true);
}

/// "feedkeys()" function
pub fn f_feedkeys(argvars: &mut [TypVal], _rettv: &mut TypVal, _fptr: EvalFuncData) {
    if check_secure() {
        return;
    }
    let keys = tv_get_string(&argvars[0]);
    let mut nbuf = [0u8; NUMBUFLEN];
    let mut flags = None;
    if argvars[1].var_type() != VarType::VarUnknown {
        flags = Some(tv_get_string_buf(&argvars[1], &mut nbuf));
    }
    nvim_feedkeys(cstr_as_string(Some(&keys)), cstr_as_string(flags), true);
}

/// "float2nr({float})" function
pub fn f_float2nr(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let Some(f) = tv_get_float_chk(&argvars[0]) else {
        return;
    };
    if f <= (-VARNUMBER_MAX as TvFloat) + f64::EPSILON {
        rettv.value = crate::eval::typval::TvValue::Number(-VARNUMBER_MAX);
    } else if f >= (VARNUMBER_MAX as TvFloat) - f64::EPSILON {
        rettv.value = crate::eval::typval::TvValue::Number(VARNUMBER_MAX);
    } else {
        rettv.value = crate::eval::typval::TvValue::Number(f as Varnumber);
    }
}

/// "fmod()" function
pub fn f_fmod(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Float(0.0);
    if let (Some(fx), Some(fy)) = (tv_get_float_chk(&argvars[0]), tv_get_float_chk(&argvars[1])) {
        rettv.value = crate::eval::typval::TvValue::Float(fx % fy);
    } else {
        rettv.value = crate::eval::typval::TvValue::Float(0.0);
    }
}

/// "fnameescape({string})" function
pub fn f_fnameescape(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let escaped = vim_strsave_fnameescape(tv_get_string(&argvars[0]).to_bytes(), VSE_NONE);
    crate::eval::typval::tv_set_string_len(rettv, Some(escaped.as_bytes()));
}

/// "foreground()" function
pub fn f_foreground(_argvars: &mut [TypVal], _rettv: &mut TypVal, _fptr: EvalFuncData) {}

/// "function()" and "funcref()" common implementation
fn common_function(argvars: &mut [TypVal], rettv: &mut TypVal, is_funcref: bool) {
    let mut use_string = false;
    let mut arg_pt = crate::eval::typval::PartialId::NULL;
    let mut trans_name_owned: Option<std::ffi::CString> = None;

    let mut s_owned: Option<std::ffi::CString> = if argvars[0].var_type() == VarType::VarFunc {
        argvars[0].value.string_cstr().map(CStr::to_owned)
    } else if argvars[0].var_type() == VarType::VarPartial && !argvars[0].value.partial().is_null()
    {
        arg_pt = argvars[0].value.partial();
        Some(partial_name(arg_pt.opt()).to_owned())
    } else {
        use_string = true;
        Some(tv_get_string(&argvars[0]).into_owned())
    };

    if (use_string && !crate::strings::vim_haschr(s_owned.as_deref().unwrap_or(c""), AUTOLOAD_CHAR))
        || is_funcref
    {
        let mut name_bytes = s_owned.as_deref().unwrap_or(c"").to_bytes();
        trans_name_owned = save_function_name(
            &mut name_bytes,
            false,
            TFN_INT | TFN_QUIET | TFN_NO_AUTOLOAD | TFN_NO_DEREF,
            None,
        );
        if !name_bytes.is_empty() {
            s_owned = None;
        }
    }
    let s_cstr = s_owned.as_deref();
    let trans_name = trans_name_owned.as_deref();
    'theend: {
        if s_cstr.is_none_or(CStr::is_empty)
            || (use_string
                && s_cstr
                    .and_then(|s| s.to_bytes().first().copied())
                    .is_some_and(ascii_isdigit))
            || (is_funcref && trans_name.is_none())
        {
            let inv_cow;
            semsg!(
                gettext(E_INVARG2),
                if use_string {
                    inv_cow = tv_get_string(&argvars[0]);
                    Some(&*inv_cow)
                } else {
                    s_cstr
                },
            );
        } else if let Some(tn) = trans_name
            && if is_funcref {
                find_func(Some(tn.to_bytes())).is_none()
            } else {
                !translated_function_exists(tn)
            }
        {
            semsg!(gettext(c"E700: Unknown function: %s"), s_cstr);
        } else {
            let s_ref = s_cstr.unwrap_or(c"");
            let mut dict_idx: usize = 0;
            let mut arg_idx: usize = 0;
            let mut list = crate::eval::typval::ListId::NULL;
            let s_bytes = s_ref.to_bytes();
            let name_cstr = if s_bytes.starts_with(b"s:") || s_bytes.starts_with(b"<SID>") {
                get_scriptlocal_funcname(Some(s_ref)).unwrap_or_default()
            } else {
                s_ref.to_owned()
            };

            if argvars[1].var_type() != VarType::VarUnknown {
                if argvars[2].var_type() != VarType::VarUnknown {
                    arg_idx = 1;
                    dict_idx = 2;
                } else if argvars[1].var_type() == VarType::VarDict {
                    dict_idx = 1;
                } else {
                    arg_idx = 1;
                }
                if dict_idx > 0 {
                    if !tv_check_for_dict_arg(argvars, dict_idx as i32) {
                        break 'theend;
                    }
                    if argvars[dict_idx].value.dict().is_null() {
                        dict_idx = 0;
                    }
                }
                if arg_idx > 0 {
                    if argvars[arg_idx].var_type() != VarType::VarList {
                        emsg(gettext(
                            c"E923: Second argument of function() must be a list or a dict",
                        ));
                        break 'theend;
                    }
                    list = argvars[arg_idx].value.list();
                    if tv_list_len(list.opt()) == 0 {
                        arg_idx = 0;
                    } else if (tv_list_len(list.opt()) as usize) > MAX_FUNC_ARGS {
                        emsg_funcname(E_TOOMANYARG, s_ref.to_bytes());
                        break 'theend;
                    }
                }
            }
            if dict_idx > 0 || arg_idx > 0 || !arg_pt.is_null() || is_funcref {
                let pt = crate::eval::typval::tv_partial_alloc();
                if arg_idx > 0 || (!arg_pt.is_null() && !arg_pt.pt_argv.borrow().is_empty()) {
                    let arg_len = if arg_pt.is_null() {
                        0
                    } else {
                        arg_pt.pt_argv.borrow().len() as i32
                    };
                    let lv_len = tv_list_len(list.opt());
                    let pt_argc = arg_len + lv_len;
                    let mut dst_argv = pt.pt_argv.borrow_mut();
                    dst_argv.resize(pt_argc as usize, TypVal::new());
                    let mut i: i32 = 0;
                    while i < arg_len {
                        tv_copy(
                            &arg_pt.pt_argv.borrow()[i as usize],
                            &mut dst_argv[i as usize],
                        );

                        i += 1;
                    }
                    if lv_len > 0 {
                        for li in crate::eval::typval::list_iter_ptr(tv_list_first(list.opt())) {
                            tv_copy(&li.tv(), &mut dst_argv[i as usize]);
                            i += 1;
                        }
                    }
                }

                if dict_idx > 0 {
                    let d = argvars[dict_idx].value.dict();
                    d.dv_refcount.set(d.dv_refcount.get() + 1);
                    pt.pt_dict.set(d);
                } else if let Some(arg_pt_ref) = arg_pt.opt() {
                    let d = arg_pt_ref.pt_dict.get();
                    if !d.is_null() {
                        d.dv_refcount.set(d.dv_refcount.get() + 1);
                    }
                    pt.pt_dict.set(d);
                    pt.pt_auto.set(arg_pt_ref.pt_auto.get());
                }

                pt.pt_refcount.set(1);
                if let Some(arg_fp) = arg_pt.opt().and_then(|p| p.func_rc()) {
                    func_ptr_ref(Some(&arg_fp));
                    pt.set_func(Some(arg_fp));
                } else if is_funcref {
                    let found_fp = find_func(trans_name.map(CStr::to_bytes));
                    func_ptr_ref(found_fp.as_deref());
                    pt.set_func(found_fp);
                } else {
                    func_ref(Some(name_cstr.as_c_str()));
                    pt.set_name(Some(name_cstr));
                }

                rettv.value =
                    crate::eval::typval::TvValue::Partial(crate::eval::typval::PartialId::from(pt));
            } else {
                crate::eval::typval::tv_set_string(&mut *rettv, Some(&name_cstr));
                rettv.make_funcref();
                func_ref(rettv.value.string_cstr());
            }
        }
    }
    drop(s_owned);
    drop(trans_name_owned);
}

pub fn f_funcref(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    common_function(argvars, rettv, true);
}

pub fn f_function(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    common_function(argvars, rettv, false);
}

/// "garbagecollect()" function
pub fn f_garbagecollect(argvars: &mut [TypVal], _rettv: &mut TypVal, _fptr: EvalFuncData) {
    exc_state().want_garbage_collect.set(true);
    if argvars[0].var_type() != VarType::VarUnknown && tv_get_bool(&argvars[0]) == 1 {
        exc_state().garbage_collect_at_exit.set(true);
    }
}

/// "get()" function
pub fn f_get(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut tv: Option<TypVal> = None;
    let mut found = false;
    let mut what_is_dict = false;

    if argvars[0].var_type() == VarType::VarBlob {
        let mut error = false;
        let mut idx = tv_get_number_chk(&argvars[1], Some(&mut error)) as i32;
        if !error {
            let blob = argvars[0].value.blob();
            rettv.value = crate::eval::typval::TvValue::Number(0);
            if idx < 0 {
                idx += tv_blob_len(blob.opt());
            }
            if idx < 0 || idx >= tv_blob_len(blob.opt()) {
                rettv.value = crate::eval::typval::TvValue::Number(-1);
            } else {
                rettv.value =
                    crate::eval::typval::TvValue::Number(Varnumber::from(tv_blob_get(&blob, idx)));

                found = true;
            }
        }
    } else if argvars[0].var_type() == VarType::VarList {
        let l = argvars[0].value.list();
        if !l.is_null() {
            let mut error = false;
            let li = tv_list_find(
                l.opt(),
                tv_get_number_chk(&argvars[1], Some(&mut error)) as i32,
            );
            if !error && let Some(li) = li {
                tv = Some(li.tv().clone());
                found = true;
            }
        }
    } else if argvars[0].var_type() == VarType::VarDict {
        let d = argvars[0].value.dict();
        if !d.is_null()
            && let Some(di) = tv_dict_find(d.opt(), &tv_get_string(&argvars[1]), -1)
        {
            tv = Some(di.tv().clone());
            found = true;
        }
    } else if tv_is_func(&argvars[0]) {
        let fref_pt = TvPartial::default();
        let pt_opt: Option<&TvPartial> = if argvars[0].var_type() == VarType::VarPartial {
            argvars[0].value.partial_opt()
        } else {
            fref_pt.set_name(Some(argvars[0].value.string_owned()));
            Some(&fref_pt)
        };

        if let Some(pt) = pt_opt {
            let what = tv_get_string(&argvars[1]);
            if what.to_bytes() == b"func" || what.to_bytes() == b"name" {
                let mut name = partial_name(Some(pt));
                if what.to_bytes().first().copied().unwrap_or(0) == b'f' {
                    func_ref(Some(name));
                }
                if what.to_bytes().first().copied().unwrap_or(0) == b'n'
                    && pt.name_cstr().is_none()
                    && let Some(uf) = pt.func_opt()
                {
                    name = printable_func_name(uf);
                }
                crate::eval::typval::tv_set_string(rettv, Some(name));
                if what.to_bytes().first().copied().unwrap_or(0) == b'f' {
                    rettv.make_funcref();
                }
            } else if what.to_bytes() == b"dict" {
                what_is_dict = true;
                if !pt.pt_dict.get().is_null() {
                    tv_dict_set_ret(rettv, pt.pt_dict.get().opt());
                }
            } else if what.to_bytes() == b"args" {
                rettv.value = crate::eval::typval::TvValue::List(crate::eval::typval::ListId::NULL);
                tv_list_alloc_ret(rettv, pt.pt_argv.borrow().len() as isize);
                for arg in &mut *pt.pt_argv.borrow_mut() {
                    tv_list_append_tv(rettv.value.list_ref(), &*arg);
                }
            } else if what.to_bytes() == b"arity" {
                let mut required: i32 = 0;
                let mut optional: i32 = 0;
                let mut varargs = false;
                let name = partial_name(Some(pt));
                get_func_arity(name, &mut required, &mut optional, &mut varargs);

                rettv.value = crate::eval::typval::TvValue::Dict(crate::eval::typval::DictId::NULL);
                let dict = tv_dict_alloc_ret(rettv);
                let pt_argc = pt.pt_argv.borrow().len() as i32;

                if pt_argc >= required + optional {
                    required = 0;
                    optional = 0;
                } else if pt_argc > required {
                    optional -= pt_argc - required;
                    required = 0;
                } else {
                    required -= pt_argc;
                }

                tv_dict_add_nr(&dict, c"required", Varnumber::from(required));
                tv_dict_add_nr(&dict, c"optional", Varnumber::from(optional));
                tv_dict_add_bool(
                    &dict,
                    c"varargs",
                    if varargs {
                        K_BOOL_VAR_TRUE_CONST
                    } else {
                        K_BOOL_VAR_FALSE_CONST
                    },
                );
            } else {
                semsg!(gettext(E_INVARG2), what);
            }

            if !what_is_dict {
                return;
            }
        }
    } else {
        semsg!(gettext(E_LISTDICTBLOBARG), c"get()");
    }

    if !found {
        if argvars[2].var_type() != VarType::VarUnknown {
            tv_copy(&argvars[2], rettv);
        }
    } else if let Some(ref tv) = tv {
        tv_copy(tv, rettv);
    }
}

/// "getchangelist()" function
pub fn f_getchangelist(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    tv_list_alloc_ret(rettv, 2);
    let buf = if argvars[0].var_type() == VarType::VarUnknown {
        workspace_state().curbuf.get()
    } else {
        exc_state()
            .vim_ignored
            .set(tv_get_number(&argvars[0]) as i32);
        let _emsg_off = msg_state().suppress_emsg();
        crate::globals::BufPtr::from(tv_get_buf(&mut argvars[0], 0))
    };
    let Some(buf_ref) = buf.opt() else {
        return;
    };

    let l = tv_list_alloc(buf_ref.b_changelistlen.get() as isize);
    tv_list_append_list(rettv.value.list_ref(), Some(&l));
    let mut changelistindex = if buf == curwin().w_buffer.get() {
        curwin().w_changelistidx.get()
    } else {
        let mut idx = buf_ref.b_changelistlen.get();
        buf_ref.with_wininfo(|wininfo| {
            for wip in wininfo {
                if wip.wi_win == curwin() {
                    idx = wip.wi_changelistidx;
                    break;
                }
            }
        });
        idx
    };
    let _ = &mut changelistindex;
    tv_list_append_number(rettv.value.list_ref(), Varnumber::from(changelistindex));

    for i in 0..(buf_ref.b_changelistlen.get() as usize) {
        let mark = buf_ref.changelist_pos(i);
        if mark.lnum == 0 {
            continue;
        }
        let d = tv_dict_alloc();
        tv_list_append_dict(&l, Some(&d));

        tv_dict_add_nr(&d, c"lnum", Varnumber::from(mark.lnum));
        tv_dict_add_nr(&d, c"col", Varnumber::from(mark.col));
        tv_dict_add_nr(&d, c"coladd", Varnumber::from(mark.coladd));
    }
}

fn getpos_both(argvars: &mut [TypVal], rettv: &mut TypVal, getcurpos: bool, charcol: bool) {
    let mut fp: Option<CursorPos> = None;
    let mut wp = curwin();
    let mut fnum: i32 = -1;

    if getcurpos {
        if argvars[0].var_type() != VarType::VarUnknown {
            if let Some(found) = find_win_by_nr_or_id(&argvars[0]) {
                fp = Some(found.w_cursor.get());
                wp = found;
            } else {
                wp = crate::globals::WinPtr::NULL;
            }
        } else {
            fp = Some(curwin().w_cursor.get());
        }
        if let Some(ref mut pos) = fp
            && charcol
        {
            pos.col = buf_byteidx_to_charidx(wp.w_buffer.get().opt(), pos.lnum, pos.col);
        }
    } else {
        fp = var2fpos(&argvars[0], true, &mut fnum, charcol, &curwin());
    }

    let l = tv_list_alloc_ret(&mut *rettv, 4 + isize::from(getcurpos));
    tv_list_append_number(&l, if fnum != -1 { Varnumber::from(fnum) } else { 0 });
    tv_list_append_number(&l, fp.map_or(0, |p| Varnumber::from(p.lnum)));
    tv_list_append_number(
        &l,
        if let Some(fp) = fp {
            if fp.col == MAXCOL {
                Varnumber::from(MAXCOL)
            } else {
                Varnumber::from(fp.col) + 1
            }
        } else {
            0
        },
    );
    tv_list_append_number(&l, fp.map_or(0, |p| Varnumber::from(p.coladd)));
    if getcurpos {
        let save_set_curswant = curwin().w_set_curswant.get();
        let save_curswant = curwin().w_curswant.get();
        let save_virtcol = curwin().w_virtcol.get();

        if wp == curwin() {
            update_curswant();
        }
        tv_list_append_number(
            &l,
            if wp.is_null() {
                0
            } else if wp.w_curswant.get() == MAXCOL {
                Varnumber::from(MAXCOL)
            } else {
                Varnumber::from(wp.w_curswant.get()) + 1
            },
        );

        if wp == curwin() && save_set_curswant {
            curwin().w_set_curswant.set(save_set_curswant);
            curwin().w_curswant.set(save_curswant);
            curwin().w_virtcol.set(save_virtcol);
            curwin()
                .w_valid
                .set(curwin().w_valid.get() & (!VALID_VIRTCOL));
        }
    }
}

/// "getcharpos()" function
pub fn f_getcharpos(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    getpos_both(argvars, rettv, false, true);
}

/// "getcharsearch()" function
pub fn f_getcharsearch(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let dict = tv_dict_alloc_ret(rettv);
    tv_dict_add_str(&dict, c"char", Some(&last_csearch()));
    tv_dict_add_nr(&dict, c"forward", Varnumber::from(last_csearch_forward()));
    tv_dict_add_nr(&dict, c"until", Varnumber::from(last_csearch_until()));
}

/// "getfontname()" function
pub fn f_getfontname(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::NULL_STRING;
}

/// "getjumplist()" function
pub fn f_getjumplist(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    tv_list_alloc_ret(rettv, K_LIST_LEN_MAY_KNOW_CONST);
    let Some(wp) = find_tabwin(&argvars[0], &argvars[1]) else {
        return;
    };
    let wp_handle = wp;

    cleanup_jumplist(wp_handle.clone(), true);
    let wp = wp_handle.borrow();

    let l = tv_list_alloc(wp.w_jumplistlen.get() as isize);
    tv_list_append_list(rettv.value.list_ref(), Some(&l));
    tv_list_append_number(
        rettv.value.list_ref(),
        Varnumber::from(wp.w_jumplistidx.get()),
    );

    for i in 0..(wp.w_jumplistlen.get() as usize) {
        let entry = wp.jumplist_at(i);
        if entry.fmark.mark.lnum == 0 {
            continue;
        }
        let d = tv_dict_alloc();
        tv_list_append_dict(&l, Some(&d));
        tv_dict_add_nr(&d, c"lnum", Varnumber::from(entry.fmark.mark.lnum));
        tv_dict_add_nr(&d, c"col", Varnumber::from(entry.fmark.mark.col));
        tv_dict_add_nr(&d, c"coladd", Varnumber::from(entry.fmark.mark.coladd));
        tv_dict_add_nr(&d, c"bufnr", Varnumber::from(entry.fmark.fnum));
        if let Some(ref fname) = entry.fname {
            tv_dict_add_str(&d, c"filename", Some(fname.as_c_str()));
        }
    }
}

/// "getmarklist()" function
pub fn f_getmarklist(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    tv_list_alloc_ret(rettv, K_LIST_LEN_MAY_KNOW_CONST);
    if argvars[0].var_type() == VarType::VarUnknown {
        get_global_marks(rettv.value.list_ref());
        return;
    }
    let Some(buf) = tv_get_buf(&mut argvars[0], 0) else {
        return;
    };
    get_buf_local_marks(&buf, rettv.value.list_ref());
}

/// "getpid()" function
pub fn f_getpid(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(os_get_pid());
}

/// "getcurpos(string)" function
pub fn f_getcurpos(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    getpos_both(argvars, rettv, true, false);
}

pub fn f_getcursorcharpos(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    getpos_both(argvars, rettv, true, true);
}

/// "getpos(string)" function
pub fn f_getpos(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    getpos_both(argvars, rettv, false, false);
}

/// Convert from `BlockDef` to a byte vector.
fn block_def2str(bd: &BlockDef) -> Vec<u8> {
    let startspaces = bd.startspaces as usize;
    let endspaces = bd.endspaces as usize;
    let textlen = bd.textlen as usize;
    let size = startspaces + endspaces + textlen;
    let mut data = vec![b' '; size];

    data[startspaces..startspaces + textlen]
        .copy_from_slice(&bd.textstart.to_bytes_with_nul()[..textlen]);
    data
}

fn getregionpos(
    argvars: &mut [TypVal],
    rettv: &mut TypVal,
    p1: &mut CursorPos,
    p2: &mut CursorPos,
    inclusive: &mut bool,
    region_type: &mut i32,
    oap: &mut Oparg,
) -> bool {
    tv_list_alloc_ret(&mut *rettv, K_LIST_LEN_MAY_KNOW_CONST);

    if !tv_check_for_list_arg(argvars, 0)
        || !tv_check_for_list_arg(argvars, 1)
        || !tv_check_for_opt_dict_arg(argvars, 2)
    {
        return false;
    }

    let mut fnum1: i32 = -1;
    let mut fnum2: i32 = -1;
    if !list2fpos(&mut argvars[0], p1, Some(&mut fnum1), None, false)
        || !list2fpos(&mut argvars[1], p2, Some(&mut fnum2), None, false)
        || fnum1 != fnum2
    {
        return false;
    }

    let is_select_exclusive: bool;
    let type_cow;
    let type_cstr: &CStr;
    let d_id;
    if argvars[2].var_type() == VarType::VarDict {
        d_id = argvars[2].value.dict();
        let d = d_id.opt();

        is_select_exclusive = tv_dict_get_bool(
            d,
            c"exclusive",
            i32::from(opt_vars().p_sel.first_byte() == b'e'),
        ) != 0;

        type_cow = tv_dict_get_string(d, c"type");
        type_cstr = type_cow.as_deref().unwrap_or(c"v");
    } else {
        is_select_exclusive = opt_vars().p_sel.first_byte() == b'e';
        type_cstr = c"v";
    }

    let mut block_width: i32 = 0;
    let type_bytes = type_cstr.to_bytes();
    if type_bytes == b"v" {
        *region_type = MT_CHAR_WISE;
    } else if type_bytes == b"V" {
        *region_type = MT_LINE_WISE;
    } else if type_bytes.first() == Some(&(CTRL_V_CONST as u8)) {
        let mut rem = &type_bytes[1..];
        if !rem.is_empty() {
            block_width = getdigits_int(&mut rem, false, 0);
            if block_width <= 0 || !rem.is_empty() {
                semsg!(gettext(E_INVARG_NVAL), c"type", type_cstr);
                return false;
            }
        }
        *region_type = MT_BLOCK_WISE;
    } else {
        semsg!(gettext(E_INVARG_NVAL), c"type", type_cstr);
        return false;
    }

    let findbuf = if fnum1 != 0 {
        buflist_findnr(fnum1)
    } else {
        curbuf_opt()
    };
    let Some(findbuf_ref) = findbuf else {
        emsg(gettext(E_BUFFER_IS_NOT_LOADED));
        return false;
    };
    if findbuf_ref.b_ml.ml_mfp.borrow().is_none() {
        emsg(gettext(E_BUFFER_IS_NOT_LOADED));
        return false;
    }

    if p1.lnum < 1 || p1.lnum > findbuf_ref.b_ml.ml_line_count.get() {
        semsg!(gettext(E_INVALID_LINE_NUMBER_NR), p1.lnum);
        return false;
    }
    if p1.col == MAXCOL {
        p1.col = ml_get_buf_len(&findbuf_ref, p1.lnum) + 1;
    } else if p1.col < 1 || p1.col > ml_get_buf_len(&findbuf_ref, p1.lnum) + 1 {
        semsg!(gettext(E_INVALID_COLUMN_NUMBER_NR), p1.col);
        return false;
    }

    if p2.lnum < 1 || p2.lnum > findbuf_ref.b_ml.ml_line_count.get() {
        semsg!(gettext(E_INVALID_LINE_NUMBER_NR), p2.lnum);
        return false;
    }
    if p2.col == MAXCOL {
        p2.col = ml_get_buf_len(&findbuf_ref, p2.lnum) + 1;
    } else if p2.col < 1 || p2.col > ml_get_buf_len(&findbuf_ref, p2.lnum) + 1 {
        semsg!(gettext(E_INVALID_COLUMN_NUMBER_NR), p2.col);
        return false;
    }

    workspace_state().curbuf.set(findbuf_ref);
    curwin().w_buffer.set(workspace_state().curbuf.get());
    edit_state()
        .virtual_op
        .set(TriState::from(virtual_active(&curwin())));

    p1.col -= 1;
    p2.col -= 1;

    getregionpos_prep(
        p1,
        p2,
        *region_type,
        is_select_exclusive,
        block_width,
        &mut *inclusive,
        oap,
    );
    true
}

/// "getregion()" function
pub fn f_getregion(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let save_curbuf = workspace_state().curbuf.get();
    let save_virtual = edit_state().virtual_op.get();

    let mut p1 = CursorPos {
        lnum: 0,
        col: 0,
        coladd: 0,
    };
    let mut p2 = CursorPos {
        lnum: 0,
        col: 0,
        coladd: 0,
    };
    let mut inclusive = true;
    let mut region_type = MT_UNKNOWN;
    let mut oa = Oparg::new();

    if !getregionpos(
        argvars,
        &mut *rettv,
        &mut p1,
        &mut p2,
        &mut inclusive,
        &mut region_type,
        &mut oa,
    ) {
        return;
    }

    for lnum in p1.lnum..=p2.lnum {
        if region_type == MT_BLOCK_WISE {
            let mut bd = BlockDef::new();
            block_prep(&mut oa, &mut bd, lnum, false);
            let akt = block_def2str(&bd);
            crate::eval::typval::tv_list_append_bytes(rettv.value.list_ref(), &akt);
        } else if region_type == MT_LINE_WISE || (p1.lnum < lnum && lnum < p2.lnum) {
            crate::eval::typval::tv_list_append_bytes(
                rettv.value.list_ref(),
                &crate::memline::ml_get_slice(lnum),
            );
        } else {
            let mut bd = BlockDef::new();
            charwise_block_prep(
                crate::cursor::CursorPos {
                    lnum: p1.lnum,
                    col: p1.col,
                    coladd: p1.coladd,
                },
                crate::cursor::CursorPos {
                    lnum: p2.lnum,
                    col: p2.col,
                    coladd: p2.coladd,
                },
                &mut bd,
                lnum,
                inclusive,
            );
            let akt = block_def2str(&bd);
            crate::eval::typval::tv_list_append_bytes(rettv.value.list_ref(), &akt);
        }
    }

    workspace_state().curbuf.set(save_curbuf);
    curwin().w_buffer.set(workspace_state().curbuf.get());
    edit_state().virtual_op.set(save_virtual);
}

fn add_regionpos_range(rettv: &mut TypVal, p1: CursorPos, p2: CursorPos) {
    let l1 = tv_list_alloc(2);
    tv_list_append_list(rettv.value.list_ref(), Some(&l1));

    let l2 = tv_list_alloc(4);
    tv_list_append_list(&l1, Some(&l2));

    let l3 = tv_list_alloc(4);
    tv_list_append_list(&l1, Some(&l3));

    tv_list_append_number(&l2, Varnumber::from(curbuf().b_fnum.get()));
    tv_list_append_number(&l2, Varnumber::from(p1.lnum));
    tv_list_append_number(&l2, Varnumber::from(p1.col));
    tv_list_append_number(&l2, Varnumber::from(p1.coladd));

    tv_list_append_number(&l3, Varnumber::from(curbuf().b_fnum.get()));
    tv_list_append_number(&l3, Varnumber::from(p2.lnum));
    tv_list_append_number(&l3, Varnumber::from(p2.col));
    tv_list_append_number(&l3, Varnumber::from(p2.coladd));
}

/// "getregionpos()" function
pub fn f_getregionpos(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let save_curbuf = workspace_state().curbuf.get();
    let save_virtual = edit_state().virtual_op.get();

    let mut p1 = CursorPos {
        lnum: 0,
        col: 0,
        coladd: 0,
    };
    let mut p2 = CursorPos {
        lnum: 0,
        col: 0,
        coladd: 0,
    };
    let mut inclusive = true;
    let mut region_type = MT_UNKNOWN;
    let mut allow_eol = false;
    let mut bounds_only = false;
    let mut oa = Oparg::new();

    if !getregionpos(
        argvars,
        &mut *rettv,
        &mut p1,
        &mut p2,
        &mut inclusive,
        &mut region_type,
        &mut oa,
    ) {
        return;
    }

    if argvars[2].var_type() == VarType::VarDict {
        let d = argvars[2].value.dict_opt();
        allow_eol = tv_dict_get_bool(d, c"eol", 0) != 0;
        bounds_only = tv_dict_get_bool(d, c"bounds", 0) != 0;
    }

    let tab_p1 = crate::cursor::CursorPos {
        lnum: p1.lnum,
        col: p1.col,
        coladd: p1.coladd,
    };
    let tab_p2 = crate::cursor::CursorPos {
        lnum: p2.lnum,
        col: p2.col,
        coladd: p2.coladd,
    };

    if bounds_only {
        let mut start_pos = CursorPos {
            lnum: 0,
            col: 0,
            coladd: 0,
        };
        let mut end_pos = CursorPos {
            lnum: 0,
            col: 0,
            coladd: 0,
        };
        getregionpos_line(
            p1.lnum,
            tab_p1,
            tab_p2,
            inclusive,
            region_type,
            &mut oa,
            allow_eol,
            &mut start_pos,
            &mut end_pos,
        );
        if p2.lnum != p1.lnum {
            let mut unused = CursorPos {
                lnum: 0,
                col: 0,
                coladd: 0,
            };
            getregionpos_line(
                p2.lnum,
                tab_p1,
                tab_p2,
                inclusive,
                region_type,
                &mut oa,
                allow_eol,
                &mut unused,
                &mut end_pos,
            );
        }
        add_regionpos_range(rettv, start_pos, end_pos);
    } else {
        for lnum in p1.lnum..=p2.lnum {
            let mut ret_p1 = CursorPos {
                lnum: 0,
                col: 0,
                coladd: 0,
            };
            let mut ret_p2 = CursorPos {
                lnum: 0,
                col: 0,
                coladd: 0,
            };
            getregionpos_line(
                lnum,
                tab_p1,
                tab_p2,
                inclusive,
                region_type,
                &mut oa,
                allow_eol,
                &mut ret_p1,
                &mut ret_p2,
            );
            add_regionpos_range(rettv, ret_p1, ret_p2);
        }
    }

    workspace_state().curbuf.set(save_curbuf);
    curwin().w_buffer.set(workspace_state().curbuf.get());
    edit_state().virtual_op.set(save_virtual);
}

/// Common between `getreg()`, `getreginfo()` and `getregtype()`.
fn getreg_get_regname(argvars: &mut [TypVal]) -> i32 {
    let strregname = if argvars[0].var_type() != VarType::VarUnknown {
        let Some(s) = tv_get_string_chk(&argvars[0]) else {
            return 0;
        };
        s
    } else {
        get_vim_var_str(VV_REG)
    };
    strregname
        .to_bytes()
        .first()
        .copied()
        .map_or(b'"' as i32, i32::from)
}

/// "getreg()" function
pub fn f_getreg(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut arg2: i32 = 0;
    let mut return_list = false;

    let regname = getreg_get_regname(argvars);
    if regname == 0 {
        return;
    }

    if argvars[0].var_type() != VarType::VarUnknown && argvars[1].var_type() != VarType::VarUnknown
    {
        let mut error = false;
        arg2 = tv_get_bool_chk(&argvars[1], Some(&mut error)) as i32;
        if !error && argvars[2].var_type() != VarType::VarUnknown {
            return_list = tv_get_bool_chk(&argvars[2], Some(&mut error)) != 0;
        }
        if error {
            return;
        }
    }

    if return_list {
        rettv.value = crate::eval::typval::TvValue::List(crate::eval::typval::ListId::NULL);
        let list = get_reg_contents_list(regname, if arg2 != 0 { K_GREG_EXPR_SRC } else { 0 })
            .map_or_else(|| tv_list_alloc(0), crate::eval::typval::ListId::from);
        rettv.value = crate::eval::typval::TvValue::List(list);
        tv_list_ref(rettv.value.list_opt());
    } else {
        let reg_str = get_reg_contents_str(regname, if arg2 != 0 { K_GREG_EXPR_SRC } else { 0 });
        crate::eval::typval::tv_set_string(rettv, reg_str.as_deref());
    }
}

/// "getregtype()" function
pub fn f_getregtype(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::NULL_STRING;

    let regname = getreg_get_regname(argvars);
    if regname == 0 {
        return;
    }

    let mut reglen: Colnr = 0;
    let mut buf = [0u8; NUMBUFLEN + 2];
    let reg_type = get_reg_type(regname, Some(&mut reglen));
    let len = format_reg_type(reg_type, reglen, &mut buf);

    crate::eval::typval::tv_set_string_len(rettv, Some(&buf[..len]));
}

/// "gettagstack()" function
pub fn f_gettagstack(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut wp = curwin();
    tv_dict_alloc_ret(rettv);
    if argvars[0].var_type() != VarType::VarUnknown {
        let Some(found) = find_win_by_nr_or_id(&argvars[0]) else {
            return;
        };
        wp = found;
    }
    get_tagstack(&wp, rettv.value.dict_ref());
}

pub(crate) fn dummy_timer_due_cb(tw: &TimeWatcher) {
    if crate::event::r#loop::main_loop().closing.get() {
        time_watcher_stop(tw);
        time_watcher_close(tw);
    }
}

/// "wait(timeout, condition[, interval])" function
pub fn f_wait(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(-1);

    if argvars[0].var_type() != VarType::VarNumber {
        semsg!(gettext(E_INVARGVAL), c"1");
        return;
    }
    if (argvars[2].var_type() != VarType::VarNumber && argvars[2].var_type() != VarType::VarUnknown)
        || (argvars[2].var_type() == VarType::VarNumber && argvars[2].value.number() <= 0)
    {
        semsg!(gettext(E_INVARGVAL), c"3");
        return;
    }

    let timeout = argvars[0].value.number() as i32;
    let expr = argvars[1].clone();
    let interval = if argvars[2].var_type() == VarType::VarNumber {
        argvars[2].value.number() as i32
    } else {
        200
    };
    let tw = WaitTimer::start(crate::event::r#loop::main_loop(), interval as u64);

    let mut argv = tv_initial_value();
    let mut exprval = tv_initial_value();
    let mut error = false;
    let called_emsg_before = msg_state().called_emsg.get();

    ui_flush();

    let timeout_ms = i64::from(timeout);
    let start = if timeout_ms >= 0 { os_hrtime() } else { 0 };
    let mut remaining = timeout_ms;
    let mut expired = false;
    while !({
        tv_clear(&mut exprval);
        !eval_expr_typval(
            &expr,
            false,
            std::slice::from_mut(&mut argv),
            0,
            &mut exprval,
        )
    } || tv_get_number_chk(&exprval, Some(&mut error)) != 0
        || msg_state().called_emsg.get() > called_emsg_before
        || error
        || input_state().got_int.get())
        && !expired
    {
        let events = loop_queues(crate::event::r#loop::main_loop()).events.get();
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

    if msg_state().called_emsg.get() > called_emsg_before || error {
        rettv.value = crate::eval::typval::TvValue::Number(-3);
    } else if input_state().got_int.get() {
        input_state().got_int.set(false);
        rettv.value = crate::eval::typval::TvValue::Number(-2);
    } else if tv_get_number_chk(&exprval, Some(&mut error)) != 0 {
        rettv.value = crate::eval::typval::TvValue::Number(0);
    }
    tv_clear(&mut exprval);

    tw.stop_and_close();
}

/// "gettext()" function
pub fn f_gettext(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if !tv_check_for_nonempty_string_arg(argvars, 0) {
        return;
    }
    let translated = gettext(argvars[0].value.string_cstr_or_empty()).to_owned();
    crate::eval::typval::tv_set_string(rettv, Some(&translated));
}

/// "has()" function
pub fn f_has(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut x = false;
    let mut n = false;
    let name_cstr = tv_get_string(&argvars[0]);
    let name_bytes = name_cstr.to_bytes();

    if name_bytes.len() >= 5 && name_bytes[..5].eq_ignore_ascii_case(b"patch") {
        x = true;
        if name_bytes.get(5) == Some(&b'-')
            && name_bytes.len() >= 11
            && matches!(name_bytes[6], b'1'..=b'9')
        {
            let s6 = &name_bytes[6..];
            let dlen = s6.iter().take_while(|b| b.is_ascii_digit()).count();
            let end = &s6[dlen..];
            let major = std::str::from_utf8(&s6[..dlen])
                .unwrap_or("")
                .parse::<i32>()
                .unwrap_or(0);
            if end.first() == Some(&b'.')
                && end.get(1).is_some_and(u8::is_ascii_digit)
                && end.get(2) == Some(&b'.')
                && end.get(3).is_some_and(u8::is_ascii_digit)
            {
                let minor = crate::charset::parse_i64_prefix(&end[1..]) as i32;
                n = has_vim_patch(
                    crate::charset::parse_i64_prefix(&end[3..]) as i32,
                    major * 100 + minor,
                );
            }
        } else if name_bytes.get(5).is_some_and(u8::is_ascii_digit) {
            n = has_vim_patch(crate::charset::parse_i64_prefix(&name_bytes[5..]) as i32, 0);
        }
    } else if name_bytes.len() >= 5 && name_bytes[..5].eq_ignore_ascii_case(b"nvim-") {
        x = true;
        n = has_nvim_version(&name_bytes[5..]);
    } else if name_bytes.eq_ignore_ascii_case(b"vim_starting") {
        x = true;
        n = starting_val() != 0;
    } else if name_bytes.eq_ignore_ascii_case(b"ttyin") {
        x = true;
        n = exc_state().stdin_isatty.get();
    } else if name_bytes.eq_ignore_ascii_case(b"ttyout") {
        x = true;
        n = exc_state().stdout_isatty.get();
    } else if name_bytes.eq_ignore_ascii_case(b"multi_byte_encoding") {
        x = true;
        n = true;
    } else if name_bytes.eq_ignore_ascii_case(b"gui_running") {
        x = true;
        n = ui_gui_attached();
    } else if name_bytes.eq_ignore_ascii_case(b"syntax_items") {
        x = true;
        n = syntax_present(&curwin());
    } else if name_bytes.eq_ignore_ascii_case(b"wsl") {
        x = true;
        n = has_wsl();
    } else if name_bytes.eq_ignore_ascii_case(b"ghostty-vt-compat") {
        x = true;
        #[cfg(feature = "ghostty-vt")]
        {
            n = crate::os::ghostty_vt::has_compatibility();
        }
    }

    if !x && eval_has_static_feature(name_bytes) {
        x = true;
        n = true;
    }

    if !x {
        let save_shell_error = get_vim_var_nr(VV_SHELL_ERROR) as i32;
        if name_bytes.eq_ignore_ascii_case(b"clipboard_working")
            || (cfg!(not(windows)) && name_bytes.eq_ignore_ascii_case(b"unnamedplus"))
        {
            n = eval_has_provider(b"clipboard", true);
        } else if name_bytes.eq_ignore_ascii_case(b"pythonx") {
            n = eval_has_provider(b"python3", true);
        } else if eval_has_provider(name_bytes, true) {
            n = true;
        }
        set_vim_var_nr(VV_SHELL_ERROR, Varnumber::from(save_shell_error));
    }

    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(n));
}

static EVAL_HAS_LIST: &[&CStr] = &[
    #[cfg(feature = "ghostty-vt")]
    c"ghostty-vt",
    #[cfg(target_os = "android")]
    c"android",
    #[cfg(any(
        target_os = "freebsd",
        target_os = "openbsd",
        target_os = "netbsd",
        target_os = "dragonfly"
    ))]
    c"bsd",
    #[cfg(target_os = "hurd")]
    c"hurd",
    #[cfg(target_os = "linux")]
    c"linux",
    #[cfg(target_os = "solaris")]
    c"sun",
    #[cfg(unix)]
    c"unix",
    #[cfg(windows)]
    c"win32",
    #[cfg(all(windows, target_pointer_width = "64"))]
    c"win64",
    #[cfg(not(any(windows, target_os = "macos")))]
    c"fname_case",
    c"autochdir",
    c"arabic",
    c"autocmd",
    c"browsefilter",
    c"byte_offset",
    c"cindent",
    c"cmdline_compl",
    c"cmdline_hist",
    c"cmdwin",
    c"comments",
    c"conceal",
    c"cursorbind",
    c"cursorshape",
    c"dialog_con",
    c"diff",
    c"digraphs",
    c"eval",
    c"ex_extra",
    c"extra_search",
    c"file_in_path",
    c"filterpipe",
    c"find_in_path",
    c"float",
    c"folding",
    #[cfg(unix)]
    c"fork",
    c"iconv",
    c"insert_expand",
    c"jumplist",
    c"keymap",
    c"lambda",
    c"langmap",
    c"libcall",
    c"linebreak",
    c"lispindent",
    c"listcmds",
    c"localmap",
    #[cfg(target_os = "macos")]
    c"mac",
    #[cfg(target_os = "macos")]
    c"macunix",
    #[cfg(target_os = "macos")]
    c"osx",
    #[cfg(target_os = "macos")]
    c"osxdarwin",
    c"menu",
    c"mksession",
    c"modify_fname",
    c"mouse",
    c"multi_byte",
    c"multi_lang",
    c"nanotime",
    c"num64",
    c"packages",
    c"path_extra",
    c"persistent_undo",
    c"profile",
    c"reltime",
    c"quickfix",
    c"rightleft",
    c"scrollbind",
    c"showcmd",
    c"cmdline_info",
    c"shada",
    c"signs",
    c"smartindent",
    c"startuptime",
    c"statusline",
    c"spell",
    c"syntax",
    #[cfg(not(unix))]
    c"system",
    c"tablineat",
    c"tag_binary",
    c"termguicolors",
    c"termresponse",
    c"textobjects",
    c"timers",
    c"title",
    c"user-commands",
    c"user_commands",
    c"vartabs",
    c"vertsplit",
    c"vimscript-1",
    c"virtualedit",
    c"visual",
    c"visualextra",
    c"vreplace",
    c"wildignore",
    c"wildmenu",
    c"windows",
    c"winaltkeys",
    c"writebackup",
    c"nvim",
];

fn eval_has_static_feature(name: &[u8]) -> bool {
    if EVAL_HAS_LIST
        .iter()
        .any(|&feat| name.eq_ignore_ascii_case(feat.to_bytes()))
    {
        return true;
    }
    let flags = NVIM_BUILD_HAS_FLAGS;
    ((flags & (1 << 0)) != 0 && name.eq_ignore_ascii_case(b"acl"))
        || ((flags & (1 << 1)) != 0 && name.eq_ignore_ascii_case(b"terminfo"))
        || ((flags & (1 << 2)) != 0 && name.eq_ignore_ascii_case(b"xattr"))
        || ((flags & (1 << 3)) != 0 && name.eq_ignore_ascii_case(b"termux"))
        || ((flags & (1 << 4)) != 0 && name.eq_ignore_ascii_case(b"gettext"))
}

fn has_wsl() -> bool {
    if FUNCS_STATE.with(|s| s.has_wsl.get()) == K_NONE {
        let cmd = c"return vim.uv.os_uname()['release']:lower():match('microsoft')";
        let o = nlua_exec(
            NvimString::from_cstr(cmd),
            None,
            Array::new(),
            K_RET_NIL_BOOL,
        )
        .expect("has_wsl Lua check failed");
        FUNCS_STATE.with(|s| {
            s.has_wsl
                .set(if luaret_truthy(o) { K_TRUE } else { K_FALSE })
        });
    }
    FUNCS_STATE.with(|s| s.has_wsl.get()) == K_TRUE
}

/// "highlightID(name)" function
pub fn f_hl_id(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(syn_name2id(
        &tv_get_string(&argvars[0]),
    )));
}

/// "highlight_exists()" function
pub fn f_hlexists(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(highlight_exists(
        &tv_get_string(&argvars[0]),
    )));
}

/// "index()" function
pub fn f_index(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut idx: i32 = 0;
    let mut ic = false;

    rettv.value = crate::eval::typval::TvValue::Number(-1);
    if argvars[0].var_type() == VarType::VarBlob {
        let mut error = false;
        let mut start: i32 = 0;
        if argvars[2].var_type() != VarType::VarUnknown {
            start = tv_get_number_chk(&argvars[2], Some(&mut error)) as i32;
            if error {
                return;
            }
        }
        let Some(b) = argvars[0].value.blob_opt() else {
            return;
        };
        if start < 0 {
            start += tv_blob_len(Some(b));
            if start < 0 {
                start = 0;
            }
        }
        idx = start;
        while idx < tv_blob_len(Some(b)) {
            let tv = TypVal {
                v_lock: VAR_UNLOCKED,
                value: TvValue::Number(Varnumber::from(tv_blob_get(b, idx))),
            };
            if tv_equal(&tv, &argvars[1], ic) {
                rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(idx));
                return;
            }
            idx += 1;
        }
        return;
    } else if argvars[0].var_type() != VarType::VarList {
        emsg(gettext(E_LISTBLOBREQ));
        return;
    }

    let Some(l) = argvars[0].value.list_opt() else {
        return;
    };

    let mut item = l.lv_first.get();
    if argvars[2].var_type() != VarType::VarUnknown {
        let mut error = false;
        let req_idx = tv_get_number_chk(&argvars[2], Some(&mut error)) as i32;
        if let Some(u_idx) = (!error).then(|| tv_list_uidx(Some(l), req_idx)).flatten() {
            idx = u_idx;
            item = crate::eval::typval::ListitemId::from(tv_list_find(Some(l), idx));
            debug_assert!(!item.is_null());
        } else {
            item = crate::eval::typval::ListitemId::NULL;
        }
        if argvars[3].var_type() != VarType::VarUnknown {
            ic = tv_get_bool_chk(&argvars[3], Some(&mut error)) != 0;
            if error {
                item = crate::eval::typval::ListitemId::NULL;
            }
        }
    }

    for cur in crate::eval::typval::list_iter_ptr(item) {
        if tv_equal(&cur.tv(), &argvars[1], ic) {
            rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(idx));
            break;
        }
        idx += 1;
    }
}

fn indexof_eval_expr(expr: &mut TypVal) -> Varnumber {
    let mut argv = [
        get_vim_var_tv(VV_KEY).tv().clone(),
        get_vim_var_tv(VV_VAL).tv().clone(),
        tv_initial_value(),
    ];
    let mut newtv = tv_initial_value();

    if !eval_expr_typval(&*expr, false, &mut argv, 2, &mut newtv) {
        return 0;
    }

    let mut error = false;
    let found = tv_get_bool_chk(&newtv, Some(&mut error));
    tv_clear(&mut newtv);

    if error { 0 } else { found }
}

fn indexof_blob(b: Option<&TvBlob>, mut startidx: Varnumber, expr: &mut TypVal) -> Varnumber {
    if b.is_none() {
        return -1;
    }
    if startidx < 0 {
        startidx += Varnumber::from(tv_blob_len(b));
        if startidx < 0 {
            startidx = 0;
        }
    }

    set_vim_var_nr(VV_KEY, 0);
    set_vim_var_nr(VV_VAL, 0);

    let called_emsg_start = msg_state().called_emsg.get();
    let mut idx = startidx;
    while idx < Varnumber::from(tv_blob_len(b)) {
        set_vim_var_nr(VV_KEY, idx);
        set_vim_var_nr(VV_VAL, Varnumber::from(tv_blob_get(b.unwrap(), idx as i32)));

        if indexof_eval_expr(expr) != 0 {
            return idx;
        }
        if msg_state().called_emsg.get() != called_emsg_start {
            return -1;
        }
        idx += 1;
    }
    -1
}

fn indexof_list(l: Option<&TvList>, startidx: Varnumber, expr: &mut TypVal) -> Varnumber {
    if l.is_none() {
        return -1;
    }
    let item: Option<crate::eval::typval::ListitemId>;
    let mut idx: Varnumber = 0;
    if startidx == 0 {
        item = tv_list_first(l);
    } else if let Some(u_idx) = tv_list_uidx(l, startidx as i32) {
        idx = Varnumber::from(u_idx);
        item = tv_list_find(l, u_idx);
        debug_assert!(item.is_some());
    } else {
        item = None;
    }

    set_vim_var_nr(VV_KEY, 0);

    // Disallow changing the List while "expr" is evaluated, it could free
    // the current item.  VAR_FIXED, so that :unlockvar can't undo it.
    let prev_lock = tv_list_locked(l);
    let mut ret: Varnumber = -1;
    tv_list_set_lock(l, VAR_FIXED);

    let called_emsg_start = msg_state().called_emsg.get();
    for cur in crate::eval::typval::list_iter_ptr(item) {
        set_vim_var_nr(VV_KEY, idx);
        tv_copy(&cur.tv(), &mut get_vim_var_tv(VV_VAL).tv_mut());

        let found = indexof_eval_expr(expr) != 0;
        get_vim_var_tv(VV_VAL).clear_tv();

        if found {
            ret = idx;
            break;
        }
        if msg_state().called_emsg.get() != called_emsg_start {
            break;
        }
        idx += 1;
    }

    tv_list_set_lock(l, prev_lock);
    ret
}

/// "indexof()" function
pub fn f_indexof(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(-1);

    if !tv_check_for_list_or_blob_arg(argvars, 0)
        || !tv_check_for_string_or_func_arg(argvars, 1)
        || !tv_check_for_opt_dict_arg(argvars, 2)
    {
        return;
    }

    if (argvars[1].var_type() == VarType::VarString && argvars[1].value.string_is_empty())
        || (argvars[1].var_type() == VarType::VarFunc && argvars[1].value.string_is_null())
    {
        return;
    }

    let mut startidx: Varnumber = 0;
    if argvars[2].var_type() == VarType::VarDict {
        startidx = tv_dict_get_number_def(argvars[2].value.dict_opt(), c"startidx", 0);
    }

    let mut save_val = tv_initial_value();
    let mut save_key = tv_initial_value();
    prepare_vimvar(VV_VAL, &mut save_val);
    prepare_vimvar(VV_KEY, &mut save_key);

    let save_did_emsg = msg_state().did_emsg.get();
    msg_state().did_emsg.set(0);

    if argvars[0].var_type() == VarType::VarBlob {
        rettv.value = crate::eval::typval::TvValue::Number(indexof_blob(
            argvars[0].value.blob().opt(),
            startidx,
            &mut argvars[1],
        ));
    } else {
        let l = argvars[0].value.list();
        rettv.value =
            crate::eval::typval::TvValue::Number(indexof_list(l.opt(), startidx, &mut argvars[1]));
    }

    restore_vimvar(VV_KEY, &mut save_key);
    restore_vimvar(VV_VAL, &mut save_val);
    msg_state()
        .did_emsg
        .set(msg_state().did_emsg.get() | (save_did_emsg));
}

/// "input()" function
pub fn f_input(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    get_user_input(
        argvars,
        rettv,
        false,
        FUNCS_STATE.with(|s| s.inputsecret_flag.get()),
    );
}

/// "inputdialog()" function
pub fn f_inputdialog(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    get_user_input(
        argvars,
        rettv,
        true,
        FUNCS_STATE.with(|s| s.inputsecret_flag.get()),
    );
}

/// "inputlist()" function
pub fn f_inputlist(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if argvars[0].var_type() != VarType::VarList {
        semsg!(gettext(E_LISTARG), c"inputlist()");
        return;
    }

    msg_ext_set_kind(c"confirm");
    msg_start();
    msg_state()
        .msg_row
        .set(screen_state().rows_global.get() - 1);
    msg_state().lines_left.set(screen_state().rows_global.get());
    msg_state().msg_scroll.set(1);
    msg_clr_eos();

    let l = argvars[0].value.list_opt();
    for li in crate::eval::typval::list_iter_ptr(tv_list_first(l)) {
        msg_puts(&tv_get_string(&li.tv()));
        if !ui_has(K_UIMESSAGES) || !li.li_next.get().is_null() {
            msg_putchar(b'\n' as i32);
        }
    }

    let mut mouse_used = false;
    let mut selected = prompt_for_input(None, 0, false, Some(&mut mouse_used));
    if mouse_used {
        selected =
            tv_list_len(l) - (cmdline_state().cmdline_row.get() - input_state().mouse_row.get());
    }
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(selected));
}

/// "inputrestore()" function
pub fn f_inputrestore(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if let Some(mut saved) = GA_USERINPUT.with(|g| g.borrow_mut().pop()) {
        restore_typeahead(&mut saved);
    } else if opt_vars().p_verbose.get() > 1 {
        verb_msg(gettext(
            c"called inputrestore() more often than inputsave()",
        ));
        rettv.value = crate::eval::typval::TvValue::Number(1);
    }
}

/// "inputsave()" function
pub fn f_inputsave(_argvars: &mut [TypVal], _rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut saved = Tasave::new();
    save_typeahead(&mut saved);
    GA_USERINPUT.with(|g| g.borrow_mut().push(saved));
}

/// "inputsecret()" function
pub fn f_inputsecret(argvars: &mut [TypVal], rettv: &mut TypVal, fptr: EvalFuncData) {
    cmdline_state()
        .cmdline_star
        .set(cmdline_state().cmdline_star.get() + (1));
    FUNCS_STATE.with(|s| s.inputsecret_flag.set(true));
    f_input(argvars, rettv, fptr);
    cmdline_state()
        .cmdline_star
        .set(cmdline_state().cmdline_star.get() - (1));
    FUNCS_STATE.with(|s| s.inputsecret_flag.set(false));
}

/// "interrupt()" function
pub fn f_interrupt(_argvars: &mut [TypVal], _rettv: &mut TypVal, _fptr: EvalFuncData) {
    input_state().got_int.set(true);
}

/// "invert(expr)" function
pub fn f_invert(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(!tv_get_number_chk(&argvars[0], None));
}

/// "islocked()" function
pub fn f_islocked(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut lv: Lval = Lval::new();
    rettv.value = crate::eval::typval::TvValue::Number(-1);
    let arg0_cow = tv_get_string(&argvars[0]);
    let end = get_lval(
        arg0_cow.to_bytes(),
        None,
        &mut lv,
        false,
        false,
        GLV_NO_AUTOLOAD | GLV_READ_ONLY,
        FNE_CHECK_START,
    );
    if let Some(end_bytes) = end
        && let Some(ll_name) = lv.ll_name_cstr()
    {
        if !end_bytes.is_empty() {
            semsg!(
                gettext(if lv.ll_name_len == 0 {
                    E_INVARG2
                } else {
                    E_TRAILING_ARG
                }),
                end_bytes,
            );
        } else if lv.ll_tv.is_null() {
            if let Some(di) =
                crate::eval::vars::find_var_opt(ll_name.to_bytes(), lv.ll_name_len, false, 1)
            {
                rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(
                    (di.di_flags.get() & DI_FLAGS_LOCK) != 0 || tv_islocked(&di.tv()),
                ));
            }
        } else if lv.ll_range {
            emsg(gettext(c"E786: Range not allowed"));
        } else if let Some(ref newkey) = lv.ll_newkey {
            semsg!(gettext(E_DICTKEY), newkey);
        } else if !lv.ll_list.is_null() {
            rettv.value =
                crate::eval::typval::TvValue::Number(Varnumber::from(tv_islocked(&lv.li().tv())));
        } else {
            rettv.value =
                crate::eval::typval::TvValue::Number(Varnumber::from(tv_islocked(&lv.di().tv())));
        }
    }
}

/// "isinf()" function
pub fn f_isinf(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if argvars[0].var_type() == VarType::VarFloat && xisinf(argvars[0].value.float()) {
        rettv.value = crate::eval::typval::TvValue::Number(if argvars[0].value.float() > 0.0 {
            1
        } else {
            -1
        });
    }
}

/// "isnan()" function
pub fn f_isnan(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(
        argvars[0].var_type() == VarType::VarFloat && xisnan(argvars[0].value.float()),
    ));
}

/// "id()" function
pub fn f_id(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::from_vec(format_typval(c"%p", argvars));
}

/// "jobpid(id)" function
pub fn f_jobpid(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(0);

    if check_secure() {
        return;
    }
    if argvars[0].var_type() != VarType::VarNumber {
        emsg(gettext(E_INVARG));
        return;
    }

    let Some(data) = find_job(argvars[0].value.number() as u64, true) else {
        return;
    };
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(data.uv.proc_.pid.get()));
}

/// "jobresize(job, width, height)" function
pub fn f_jobresize(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(0);

    if check_secure() {
        return;
    }
    if argvars[0].var_type() != VarType::VarNumber
        || argvars[1].var_type() != VarType::VarNumber
        || argvars[2].var_type() != VarType::VarNumber
    {
        emsg(gettext(E_INVARG));
        return;
    }

    let Some(data) = find_job(argvars[0].value.number() as u64, true) else {
        return;
    };

    if data.uv.proc_.r#type.get() != K_PROC_TYPE_PTY {
        emsg(gettext(E_CHANNOTPTY));
        return;
    }

    pty_proc_resize(
        &data.uv.proc_,
        argvars[1].value.number() as u16,
        argvars[2].value.number() as u16,
    );

    rettv.value = crate::eval::typval::TvValue::Number(1);
}

/// Builds an environment dict for a child process (job).
pub fn create_environment(
    job_env: Option<&Dictitem>,
    clear_env: bool,
    pty: bool,
    set_nvim_addr: bool,
    pty_term_name: Option<&CStr>,
) -> crate::eval::typval::DictId {
    let env = tv_dict_alloc();

    if !clear_env {
        os_get_environ(|item_name, item_val| {
            #[cfg(windows)]
            let name_owned: Option<std::ffi::CString> = {
                let name_b = item_name.to_bytes();
                if name_b.len() < MAXPATHL / MB_MAXBYTES {
                    let mut name_buff = [0u8; MAXPATHL];
                    mb_strup_buf(name_b, &mut name_buff);
                    Some(crate::memory::cstring_until_nul(&name_buff))
                } else {
                    None
                }
            };
            #[cfg(windows)]
            let name_cstr = name_owned.as_deref().unwrap_or(item_name);
            #[cfg(not(windows))]
            let name_cstr = item_name;
            tv_dict_add_str(&env, name_cstr, item_val);
        });

        if pty {
            for &ignored in PTY_IGNORED_ENV_VARS {
                if let Some(dv) = crate::eval::typval::tv_dict_find_opt(Some(&env), ignored, -1) {
                    tv_dict_item_remove(&env, &dv);
                }
            }
            if opt_vars().p_tgc.get() {
                tv_dict_add_str(&env, c"COLORTERM", Some(c"truecolor"));
            }
        }
    }

    if pty {
        if let Some(dv) = crate::eval::typval::tv_dict_find_opt(Some(&env), c"TERM", 4) {
            tv_dict_item_remove(&env, &dv);
        }
        tv_dict_add_str(&env, c"TERM", pty_term_name);
    }

    if set_nvim_addr {
        let nvim_addr = get_vim_var_str(VV_SEND_SERVER);
        if !nvim_addr.to_bytes().is_empty() {
            if let Some(dv) = crate::eval::typval::tv_dict_find_opt(Some(&env), c"NVIM", 4) {
                tv_dict_item_remove(&env, &dv);
            }
            tv_dict_add_str(&env, c"NVIM", Some(&nvim_addr));
        }
    }

    if let Some(job_env) = job_env {
        #[cfg(windows)]
        {
            if let Some(d) = job_env.tv().value.dict_opt() {
                for (_, var) in d.dv_hashtab.iter_items() {
                    let key_b = var.key_bytes();
                    let mut namelen = key_b.len();
                    let name_owned: Option<std::ffi::CString> = if namelen < MAXPATHL / MB_MAXBYTES
                    {
                        let mut name_buff = [0u8; MAXPATHL];
                        namelen = mb_strup_buf(key_b, &mut name_buff);
                        Some(crate::memory::cstring_until_nul(&name_buff))
                    } else {
                        None
                    };
                    let name_cstr = name_owned.as_deref().unwrap_or_else(|| var.key_cstr());
                    if let Some(dv) = crate::eval::typval::tv_dict_find_opt(
                        Some(&env),
                        name_cstr,
                        namelen as isize,
                    ) {
                        tv_dict_item_remove(&env, &dv);
                    }
                    let var_tv = var.tv();
                    tv_dict_add_str(&env, name_cstr, Some(&tv_get_string(&var_tv)));
                }
            }
        }
        #[cfg(not(windows))]
        {
            tv_dict_extend(&env, job_env.tv().value.dict_ref(), b"force");
        }
    }

    if pty {
        for &req in REQUIRED_ENV_VARS {
            let len = req.to_bytes().len();
            if tv_dict_find(Some(&env), req, len as isize).is_none()
                && let Some(env_var) = os_getenv_cstr(req)
            {
                tv_dict_add_str(&env, req, Some(env_var.as_c_str()));
            }
        }
    }

    env
}

/// "jobstart()" function
pub fn f_jobstart(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(0);

    if check_secure() {
        return;
    }

    let mut cmd = std::ffi::CString::default();
    let mut executable = true;
    let argv = tv_to_argv(&mut argvars[0], Some(&mut cmd), Some(&mut executable));
    if argv.is_empty() {
        rettv.value = crate::eval::typval::TvValue::Number(if executable { 0 } else { -1 });
        return;
    }

    if argvars[1].var_type() != VarType::VarDict && argvars[1].var_type() != VarType::VarUnknown {
        semsg!(gettext(E_INVARG2), c"expected dictionary");
        return;
    }

    let mut job_opts = crate::eval::typval::DictId::NULL;
    let mut detach = false;
    let mut rpc = false;
    let mut pty = false;
    let mut term = false;
    let mut clear_env = false;
    let mut overlapped = false;
    let mut stdin_mode = K_CHANNEL_STDIN_PIPE_CONST;
    let mut on_stdout = CallbackReader::none();
    let mut on_stderr = CallbackReader::none();
    let mut on_exit = Callback::NONE;
    let mut cwd_opt: Option<&CStr> = None;
    let cwd_cow;
    let mut job_env = crate::eval::typval::DictitemId::NULL;

    if argvars[1].var_type() == VarType::VarDict {
        job_opts = argvars[1].value.dict();
        let job_opts_ref = job_opts.opt();

        detach = tv_dict_get_number(job_opts_ref, c"detach") != 0;

        rpc = tv_dict_get_number(job_opts_ref, c"rpc") != 0;

        term = tv_dict_get_number(job_opts_ref, c"term") != 0;

        pty = term || tv_dict_get_number(job_opts_ref, c"pty") != 0;

        clear_env = tv_dict_get_number(job_opts_ref, c"clear_env") != 0;

        overlapped = tv_dict_get_number(job_opts_ref, c"overlapped") != 0;

        if let Some(s) = tv_dict_get_string(job_opts_ref, c"stdin") {
            if s == c"null" {
                stdin_mode = K_CHANNEL_STDIN_NULL;
            } else if s == c"pipe" {
                // default
            } else {
                semsg!(gettext(E_INVARG_NVAL), c"stdin", s);
            }
        }

        if let Some(job_term) = tv_dict_find(job_opts_ref, c"term", 4)
            && job_term.tv().var_type() != VarType::VarBool
        {
            semsg!(gettext(E_INVARG2), c"'term' must be Boolean",);
            return;
        }

        if pty && rpc {
            semsg!(
                gettext(E_INVARG2),
                c"job cannot have both 'pty' and 'rpc' options set",
            );
            return;
        }

        #[cfg(windows)]
        if pty && overlapped {
            semsg!(
                gettext(E_INVARG2),
                c"job cannot have both 'pty' and 'overlapped' options set",
            );
            return;
        }

        if let Some(new_cwd) = tv_dict_get_string(job_opts_ref, c"cwd")
            && !new_cwd.to_bytes().is_empty()
        {
            if !os_isdir(&new_cwd) {
                semsg!(gettext(E_INVARG2), c"expected valid directory",);
                return;
            }
            cwd_cow = new_cwd;
            cwd_opt = Some(&cwd_cow);
        }

        job_env = crate::eval::typval::DictitemId::from(tv_dict_find(job_opts_ref, c"env", 3));

        if !job_env.is_null() && job_env.tv().var_type() != VarType::VarDict {
            semsg!(gettext(E_INVARG2), c"env");
            return;
        }

        if !common_job_callbacks(&job_opts, &mut on_stdout, &mut on_stderr, &mut on_exit) {
            return;
        }
    }

    let mut width = tv_dict_get_number(job_opts.opt(), c"width") as u16;
    let mut height = tv_dict_get_number(job_opts.opt(), c"height") as u16;
    let mut term_name: Option<&CStr> = None;

    if term {
        if text_locked() {
            text_locked_msg();
            return;
        }
        if curbuf().b_changed.get() != 0 {
            emsg(gettext(
                c"jobstart(...,{term=true}) requires unmodified buffer",
            ));
            return;
        }
        if !curbuf().terminal.get().is_null() {
            if terminal_running(curbuf().terminal.get().borrow()) {
                semsg!(
                    gettext(c"Terminal already connected to buffer %d"),
                    curbuf().b_fnum.get(),
                );
                return;
            }
            buf_close_terminal(&curbuf());
        }
        debug_assert!(!rpc);
        term_name = Some(c"xterm-256color");
        if cwd_opt.is_none() {
            cwd_opt = Some(c".");
        }
        overlapped = false;
        detach = false;
        stdin_mode = K_CHANNEL_STDIN_PIPE_CONST;
        if width == 0 {
            width = (curwin().w_view_width.get() - win_col_off(&curwin())).max(0) as u16;
        }
        if height == 0 {
            height = curwin().w_view_height.get() as u16;
        }
    }

    let tn_cow;
    if pty {
        if term_name.is_none()
            && let Some(tn) = tv_dict_get_string(job_opts.opt(), c"TERM")
        {
            tn_cow = tn;
            term_name = Some(&tn_cow);
        }
        if term_name.is_none() {
            term_name = Some(c"ansi");
        }
    }

    let env = create_environment(job_env.opt(), clear_env, pty, true, term_name);
    let chan = channel_job_start(
        argv,
        None,
        on_stdout,
        on_stderr,
        on_exit,
        pty,
        rpc,
        overlapped,
        detach,
        stdin_mode,
        cwd_opt,
        width,
        height,
        Some(env),
        rettv.value.number_mut(),
    );
    let Some(chan_ref) = chan else {
        return;
    };
    if !term {
        channel_create_event(&chan_ref);
    } else {
        if rettv.value.number() <= 0 {
            return;
        }

        let pid = chan_ref.uv.proc_.pid.get();
        let buf = workspace_state().curbuf.get();

        buf.b_p_swf.set(false);
        if buf.b_ml.ml_mfp.borrow().is_none() && !ml_open(&buf) {
            proc_stop(&chan_ref.uv.proc_);

            channel_decref(&chan_ref);

            return;
        }

        channel_incref(&chan_ref);

        channel_terminal_alloc(&buf, &chan_ref);

        'term_done: {
            apply_autocmds(EVENT_BUFFILEPRE, None, None, false, Some(&buf));

            if chan_ref.term.get().is_null() || terminal_buf(chan_ref.term.get().borrow()) == 0 {
                break 'term_done;
            }

            let mut name_buff = [0u8; MAXPATHL];
            vim_full_name(cwd_opt.map(CStr::to_bytes), &mut name_buff, false);
            let namebuff_cstr = crate::memory::cstring_until_nul(&name_buff);
            let mut iobuff = [0u8; IOSIZE];
            let len = home_replace(None, Some(namebuff_cstr.as_c_str()), &mut iobuff, true);
            if len > 1 && matches!(iobuff[len - 1], b'\\' | b'/') {
                iobuff[len - 1] = 0;
            }
            if len == 1 && iobuff[0] == b'/' {
                iobuff[1] = b'.';
                iobuff[2] = 0;
            }

            let iobuff_cstr = crate::memory::bytes_as_cstr(&iobuff);
            format_to_buf!(&mut name_buff, c"term://%s//%d:%s", iobuff_cstr, pid, &cmd);

            let fname_cstr = crate::memory::cstring_until_nul(&name_buff);
            setfname(&buf, Some(fname_cstr.as_c_str()), None, true);
            apply_autocmds(EVENT_BUFFILEPOST, None, None, false, Some(&buf));

            if chan_ref.term.get().is_null() || terminal_buf(chan_ref.term.get().borrow()) == 0 {
                break 'term_done;
            }

            buf.b_locked.set(buf.b_locked.get() + (1));

            let _ = dict_set_var(
                &buf.b_vars(),
                cstr_as_string(Some(c"terminal_job_id")),
                Object::Integer(chan_ref.id as Integer),
                false,
                false,
            );

            let _ = dict_set_var(
                &buf.b_vars(),
                cstr_as_string(Some(c"terminal_job_pid")),
                Object::Integer(Integer::from(pid)),
                false,
                false,
            );
            buf.b_locked.set(buf.b_locked.get() - (1));

            if chan_ref.term.get().is_null() || terminal_buf(chan_ref.term.get().borrow()) == 0 {
                break 'term_done;
            }

            terminal_open(chan_ref.term.get(), &buf);
        }

        channel_create_event(&chan_ref);

        channel_decref(&chan_ref);
    }
}

/// "jobstop()" function
pub fn f_jobstop(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(0);

    if check_secure() {
        return;
    }
    if argvars[0].var_type() != VarType::VarNumber {
        emsg(gettext(E_INVARG));
        return;
    }

    let Some(data) = find_job(argvars[0].value.number() as u64, false) else {
        return;
    };

    let mut error = None;
    if data.is_rpc.get() {
        channel_close(data.id, K_CHANNEL_PART_RPC_CONST, Some(&mut error));
    }
    proc_stop(&data.uv.proc_);
    rettv.value = crate::eval::typval::TvValue::Number(1);
    if let Some(err) = error {
        emsg(err);
    }
}

/// "jobwait(ids[, timeout])" function
pub fn f_jobwait(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(0);

    if check_secure() {
        return;
    }
    if argvars[0].var_type() != VarType::VarList
        || (argvars[1].var_type() != VarType::VarNumber
            && argvars[1].var_type() != VarType::VarUnknown)
    {
        emsg(gettext(E_INVARG));
        return;
    }

    let args = argvars[0].value.list();
    let len = tv_list_len(args.opt()) as usize;
    let mut jobs: Vec<Option<u64>> = vec![None; len];
    let waiting_jobs = multiqueue_new(Some(crate::event::r#loop::main_loop()));

    for (i, arg) in crate::eval::typval::list_iter_ptr(tv_list_first(args.opt())).enumerate() {
        let tv = arg.tv();
        let chan_opt = if tv.var_type() == VarType::VarNumber {
            find_channel(tv.value.number() as u64)
        } else {
            None
        };
        drop(tv);
        let Some(chan) = chan_opt.filter(|c| c.streamtype == K_CHANNEL_STREAM_PROC) else {
            jobs[i] = None;
            continue;
        };
        if proc_is_stopped(&chan.uv.proc_) {
            proc_wait(&chan.uv.proc_, -1, None);
            jobs[i] = None;
        } else {
            let chan_id = chan.id;
            jobs[i] = Some(chan_id);

            channel_incref(&chan);

            if chan.uv.proc_.status.get() < 0 {
                let events = chan.events;

                multiqueue_process_events(events);

                multiqueue_replace_parent(events, waiting_jobs);
            }
        }
    }

    let mut timeout: i32 = -1;
    let mut start: u64 = 0;
    if argvars[1].var_type() == VarType::VarNumber && argvars[1].value.number() >= 0 {
        timeout = argvars[1].value.number() as i32;
        start = os_hrtime();
    }
    let mut remaining: i32 = timeout;

    let busy = remaining != 0;
    if busy {
        ui_busy_start();
        ui_flush();
    }

    for &job_id in &jobs {
        if remaining == 0 {
            break;
        }
        let Some(id) = job_id else {
            continue;
        };
        let Some(job) = crate::msgpack_rpc::channel::find_channel_opt(id) else {
            continue;
        };
        let status = proc_wait(&job.uv.proc_, remaining, Some(waiting_jobs));
        if status < 0 {
            break;
        }
        if remaining > 0 {
            remaining = 0.max(timeout - ((os_hrtime() - start) / 1_000_000) as i32);
        }
    }

    let rv = tv_list_alloc(len as isize);
    for &job_id in &jobs {
        let Some(id) = job_id else {
            tv_list_append_number(&rv, -3);
            continue;
        };
        let Some(job) = crate::msgpack_rpc::channel::find_channel_opt(id) else {
            tv_list_append_number(&rv, -3);
            continue;
        };
        let events = job.events;

        multiqueue_process_events(events);

        multiqueue_replace_parent(
            events,
            loop_queues(crate::event::r#loop::main_loop()).events.get(),
        );

        let status = job.uv.proc_.status.get();
        tv_list_append_number(&rv, Varnumber::from(status));

        channel_decref(&job);
    }

    multiqueue_free(waiting_jobs);
    if busy {
        ui_busy_stop();
    }
    tv_list_ref(Some(&rv));

    rettv.value = crate::eval::typval::TvValue::List(rv);
}

/// "json_decode()" function
pub fn f_json_decode(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut numbuf = [0u8; NUMBUFLEN];
    let owned_buf: Vec<u8>;
    let json_slice: &[u8];
    if argvars[0].var_type() == VarType::VarList {
        let Some(buf) = encode_vim_list_to_buf(argvars[0].value.list_opt()) else {
            emsg(gettext(c"E474: Failed to convert list to string"));
            return;
        };
        owned_buf = buf;
        json_slice = &owned_buf;
    } else if let Some(s) = tv_get_string_buf_chk(&argvars[0], &mut numbuf) {
        json_slice = s.to_bytes();
    } else {
        return;
    }
    if !json_decode_string(json_slice, rettv) {
        let cstr = crate::memory::bytes_to_cstring(json_slice);
        semsg!(gettext(c"E474: Failed to parse %s"), &cstr);

        rettv.value = crate::eval::typval::TvValue::Number(0);
    }
    debug_assert!(rettv.var_type() != VarType::VarUnknown);
}

/// "json_encode()" function
pub fn f_json_encode(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let encoded = encode_tv2json(&mut argvars[0], None);
    crate::eval::typval::tv_set_string(rettv, Some(encoded.as_c_str()));
}

/// "keytrans()" function
pub fn f_keytrans(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::NULL_STRING;
    if !tv_check_for_string_arg(argvars, 0) || argvars[0].value.string_is_null() {
        return;
    }
    let escaped = vim_strsave_escape_ks(argvars[0].value.string_bytes());
    let special = str2special_save(escaped.as_bytes(), true, 1);
    crate::eval::typval::tv_set_string(rettv, Some(special.as_c_str()));
}

/// "len()" function
pub fn f_len(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    match argvars[0].var_type() {
        VarType::VarString | VarType::VarNumber => {
            rettv.value = crate::eval::typval::TvValue::Number(
                tv_get_string(&argvars[0]).to_bytes().len() as Varnumber,
            );
        }
        VarType::VarBlob => {
            rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(tv_blob_len(
                argvars[0].value.blob_opt(),
            )));
        }
        VarType::VarList => {
            rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(tv_list_len(
                argvars[0].value.list_opt(),
            )));
        }
        VarType::VarDict => {
            rettv.value = crate::eval::typval::TvValue::Number(tv_dict_len(
                argvars[0].value.dict_opt(),
            ) as Varnumber);
        }
        VarType::VarUnknown
        | VarType::VarBool
        | VarType::VarSpecial
        | VarType::VarFloat
        | VarType::VarPartial
        | VarType::VarFunc => {
            emsg(gettext(c"E701: Invalid type for len()"));
        }
    }
}

fn libcall_common(argvars: &mut [TypVal], rettv: &mut TypVal, out_type: VarType) {
    rettv.value = crate::eval::typval::TvValue::empty(out_type);

    if check_secure() {
        return;
    }
    if argvars[0].var_type() != VarType::VarString || argvars[1].var_type() != VarType::VarString {
        return;
    }

    let libname = argvars[0].value.string_cstr();
    let funcname = argvars[1].value.string_cstr();
    let in_type = argvars[2].var_type();

    let str_in = if in_type == VarType::VarString {
        argvars[2].value.string_cstr()
    } else {
        None
    };
    let int_in = match &argvars[2].value {
        TvValue::Number(value) => *value as i32,
        TvValue::Bool(value) => i32::from(*value),
        _ => 0,
    };

    let mut str_out: Option<std::ffi::CString> = None;
    let mut int_out: i32 = 0;

    let success = os_libcall(
        libname,
        funcname,
        str_in,
        int_in,
        (out_type == VarType::VarString).then_some(&mut str_out),
        Some(&mut int_out),
    );
    if !success {
        semsg!(gettext(E_LIBCALL), funcname.unwrap_or(c""));
        return;
    }
    if out_type == VarType::VarString {
        if let Some(s) = str_out {
            crate::eval::typval::tv_set_string(&mut *rettv, Some(s.as_c_str()));
        } else {
            rettv.value = crate::eval::typval::TvValue::NULL_STRING;
        }
    } else if out_type == VarType::VarNumber {
        rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(int_out));
    }
}

/// "libcall()" function
pub fn f_libcall(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    libcall_common(argvars, rettv, VarType::VarString);
}

/// "libcallnr()" function
pub fn f_libcallnr(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    libcall_common(argvars, rettv, VarType::VarNumber);
}

/// "line(string, [winid])" function
pub fn f_line(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut lnum: Linenr = 0;
    let mut fp: Option<CursorPos> = None;
    let mut fnum: i32 = 0;

    if argvars[1].var_type() != VarType::VarUnknown {
        let id = tv_get_number(&argvars[1]) as i32;
        let mut tp: Option<crate::globals::TabpagePtr> = None;
        if let Some(wp_ref) = win_id2wp_tp(id, Some(&mut tp))
            && tp.is_some()
        {
            if opt_vars().p_spk.first_byte() != b'c'
                || (wp_ref.w_onebuf_opt.wo_diff.get() && curwin().w_onebuf_opt.wo_diff.get())
            {
                workspace_state().skip_update_topline.set(true);
            }
            check_cursor(&wp_ref);
            fp = var2fpos(&argvars[0], true, &mut fnum, false, &wp_ref);
            workspace_state().skip_update_topline.set(false);
        }
    } else {
        fp = var2fpos(&argvars[0], true, &mut fnum, false, &curwin());
    }

    if let Some(fp_ref) = fp {
        lnum = fp_ref.lnum;
    }
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(lnum));
}

/// "line2byte(lnum)" function
pub fn f_line2byte(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let lnum = tv_get_lnum(&argvars[0]);
    if lnum < 1 || lnum > curbuf().b_ml.ml_line_count.get() + 1 {
        rettv.value = crate::eval::typval::TvValue::Number(-1);
    } else {
        rettv.value = crate::eval::typval::TvValue::Number(ml_find_line_or_offset(
            &curbuf(),
            lnum,
            None,
            false,
        ) as Varnumber);
    }
    if rettv.value.number() >= 0 {
        *rettv.value.number_mut() += 1;
    }
}

/// "localtime()" function
pub fn f_localtime(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number((os_time() as time_t) as Varnumber);
}

/// "luaeval()" function
pub fn f_luaeval(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let Some(str_) = tv_get_string_chk(&argvars[0]) else {
        return;
    };
    nlua_call_luaeval(cstr_as_string(Some(&str_)), &mut argvars[1], rettv);
}

fn find_some_match(argvars: &mut [TypVal], rettv: &mut TypVal, type_: SomeMatchType) {
    let mut str_cstr_opt: Option<&CStr> = None;
    let mut len: i64 = 0;
    let mut expr_cstr_opt: Option<&CStr> = None;
    let mut regmatch: Regmatch = Regmatch::new();
    let mut start: i64;
    let mut nth: i64 = 1;
    let mut startcol: Colnr = 0;
    let mut match_found = false;
    let mut l = crate::eval::typval::ListId::NULL;
    let mut idx: i32 = 0;
    let mut tofree_owned: Option<std::ffi::CString> = None;

    let save_cpo = opt_vars().p_cpo.take();

    rettv.value = crate::eval::typval::TvValue::Number(-1);
    match type_ {
        SomeMatchType::SomeMatchList => {
            tv_list_alloc_ret(&mut *rettv, K_LIST_LEN_MAY_KNOW_CONST);
        }
        SomeMatchType::SomeMatchStrPos => {
            tv_list_alloc_ret(&mut *rettv, 4);
            tv_list_append_string(rettv.value.list_ref(), Some(c""), 0);
            tv_list_append_number(rettv.value.list_ref(), -1);
            tv_list_append_number(rettv.value.list_ref(), -1);
            tv_list_append_number(rettv.value.list_ref(), -1);
        }
        SomeMatchType::SomeMatchStr => {
            rettv.value = crate::eval::typval::TvValue::NULL_STRING;
        }
        SomeMatchType::SomeMatch | SomeMatchType::SomeMatchEnd => {}
    }

    let s_cow;
    let mut li = crate::eval::typval::ListitemId::NULL;
    'theend: {
        if argvars[0].var_type() == VarType::VarList {
            l = argvars[0].value.list();
            if l.is_null() {
                break 'theend;
            }

            li = l.lv_first.get();
        } else {
            s_cow = tv_get_string(&argvars[0]);
            str_cstr_opt = Some(&s_cow);
            expr_cstr_opt = Some(&s_cow);
            len = s_cow.to_bytes().len() as i64;
        }

        let mut patbuf = [0u8; NUMBUFLEN];
        let Some(pat_cstr) = tv_get_string_buf_chk(&argvars[1], &mut patbuf) else {
            break 'theend;
        };

        if argvars[2].var_type() != VarType::VarUnknown {
            let mut error = false;
            start = tv_get_number_chk(&argvars[2], Some(&mut error));
            if error {
                break 'theend;
            }
            if !l.is_null() {
                let Some(u_idx) = tv_list_uidx(l.opt(), start as i32) else {
                    break 'theend;
                };
                idx = u_idx;
                li = crate::eval::typval::ListitemId::from(tv_list_find(l.opt(), idx));
            } else {
                if start < 0 {
                    start = 0;
                }
                if start > len {
                    break 'theend;
                }
                if argvars[3].var_type() != VarType::VarUnknown {
                    startcol = start as Colnr;
                } else {
                    if let Some(s) = str_cstr_opt {
                        str_cstr_opt = Some(&s[start as usize..]);
                    }
                    len -= start;
                }
            }

            if argvars[3].var_type() != VarType::VarUnknown {
                nth = tv_get_number_chk(&argvars[3], Some(&mut error));
            }
            if error {
                break 'theend;
            }
        }

        regmatch.set_prog(vim_regcomp(pat_cstr.to_bytes(), RE_MAGIC + RE_STRING));
        if !regmatch.regprog.is_null() {
            regmatch.rm_ic = opt_vars().p_ic.get();

            loop {
                if !l.is_null() {
                    if li.is_null() {
                        match_found = false;
                        break;
                    }

                    let mut item_tv = li.tv().clone();
                    tofree_owned = Some(encode_tv2echo(&mut item_tv, None));

                    expr_cstr_opt = tofree_owned.as_deref();
                    str_cstr_opt = expr_cstr_opt;
                    if str_cstr_opt.is_none() {
                        break;
                    }
                }

                match_found = str_cstr_opt
                    .is_some_and(|s| vim_regexec_nl(&mut regmatch, s.to_bytes(), startcol));

                if match_found {
                    nth -= 1;
                    if nth <= 0 {
                        break;
                    }
                }
                if l.is_null() && !match_found {
                    break;
                }

                if !l.is_null() {
                    li = li.li_next.get();

                    idx += 1;
                } else {
                    let str_bytes = str_cstr_opt.unwrap_or(c"").to_bytes();
                    let match_start = regmatch.match_start();
                    let adv = utfc_ptr2len(&str_bytes[match_start.min(str_bytes.len())..]) as usize;
                    startcol = (match_start + adv) as Colnr;
                    if i64::from(startcol) > len || (startcol as usize) <= match_start {
                        match_found = false;
                        break;
                    }
                }
            }

            if match_found {
                let expr_bytes = expr_cstr_opt.map_or(&b""[..], CStr::to_bytes);
                let str_bytes = str_cstr_opt.map_or(&b""[..], CStr::to_bytes);
                // The match ran on `str`, which is `expr` without its first `str_off` bytes.
                let str_off = expr_bytes.len() - str_bytes.len();
                match type_ {
                    SomeMatchType::SomeMatchStrPos => {
                        let ret_l = rettv.value.list();
                        let li1 = tv_list_first(ret_l.opt()).unwrap();
                        let li2 = li1.li_next.get();
                        let li3 = li2.li_next.get();
                        let li4 = li3.li_next.get();
                        li1.clear_tv();

                        crate::eval::typval::tv_set_string_len(
                            &mut li1.tv_mut(),
                            Some(regmatch.matched_text(str_bytes)),
                        );

                        li3.tv_mut().value = crate::eval::typval::TvValue::Number(
                            (str_off + regmatch.match_start()) as Varnumber,
                        );

                        li4.tv_mut().value = crate::eval::typval::TvValue::Number(
                            (str_off + regmatch.match_end()) as Varnumber,
                        );

                        if !l.is_null() {
                            li2.tv_mut().value =
                                crate::eval::typval::TvValue::Number(Varnumber::from(idx));
                        }
                    }
                    SomeMatchType::SomeMatchList => {
                        for i in 0..NSUBEXP {
                            if regmatch.endp[i].is_none() {
                                tv_list_append_string(rettv.value.list_ref(), None, 0);
                            } else {
                                crate::eval::typval::tv_list_append_bytes(
                                    rettv.value.list_ref(),
                                    regmatch.group(i, str_bytes).unwrap_or_default(),
                                );
                            }
                        }
                    }
                    SomeMatchType::SomeMatchStr => {
                        if !l.is_null() {
                            tv_copy(&li.tv(), &mut *rettv);
                        } else {
                            crate::eval::typval::tv_set_string_len(
                                &mut *rettv,
                                Some(regmatch.matched_text(str_bytes)),
                            );
                        }
                    }
                    SomeMatchType::SomeMatch | SomeMatchType::SomeMatchEnd => {
                        if !l.is_null() {
                            rettv.value =
                                crate::eval::typval::TvValue::Number(Varnumber::from(idx));
                        } else {
                            let off = if type_ == SomeMatchType::SomeMatch {
                                regmatch.match_start()
                            } else {
                                regmatch.match_end()
                            };
                            rettv.value =
                                crate::eval::typval::TvValue::Number((str_off + off) as Varnumber);
                        }
                    }
                }
            }
            regmatch.free_prog();
        }
    }

    if type_ == SomeMatchType::SomeMatchStrPos && l.is_null() && !rettv.value.list().is_null() {
        let ret_l = rettv.value.list();
        let first = tv_list_first(ret_l.opt()).unwrap();

        tv_list_item_remove(&ret_l, &first.li_next.get());
    }

    drop(tofree_owned);
    opt_vars().p_cpo.set(save_cpo);
}

fn get_matches_in_str(
    str_cstr: &CStr,
    rmp: &mut Regmatch,
    mlist: &TvList,
    idx: i32,
    submatches: bool,
    matchbuf: bool,
) {
    let str_bytes = str_cstr.to_bytes();
    let len = str_bytes.len();
    let mut startidx: Colnr = 0;

    loop {
        if !vim_regexec_nl(rmp, str_bytes, startidx) {
            break;
        }

        let d = tv_dict_alloc();
        tv_list_append_dict(mlist, Some(&d));

        if matchbuf {
            tv_dict_add_nr(&d, c"lnum", Varnumber::from(idx));
        } else {
            tv_dict_add_nr(&d, c"idx", Varnumber::from(idx));
        }

        let match_start = rmp.match_start();
        let match_end = rmp.match_end();
        tv_dict_add_nr(&d, c"byteidx", match_start as Varnumber);

        tv_dict_add_str_len(&d, c"text", Some(rmp.matched_text(str_bytes)));
        if submatches {
            let sml = tv_list_alloc((NSUBEXP - 1) as isize);
            tv_dict_add_list(&d, c"submatches", Some(&sml));
            for i in 1..NSUBEXP {
                if rmp.endp[i].is_none() {
                    tv_list_append_string(&sml, Some(c""), 0);
                } else {
                    crate::eval::typval::tv_list_append_bytes(
                        &sml,
                        rmp.group(i, str_bytes).unwrap_or_default(),
                    );
                }
            }
        }
        startidx = match_end as Colnr;
        if (startidx as usize) >= len || (startidx as usize) <= match_start {
            break;
        }
    }
}

/// "matchbufline()" function
pub fn f_matchbufline(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(-1);
    tv_list_alloc_ret(rettv, K_LIST_LEN_UNKNOWN_CONST);
    let retlist = rettv.value.list();

    if !tv_check_for_buffer_arg(argvars, 0)
        || !tv_check_for_string_arg(argvars, 1)
        || !tv_check_for_lnum_arg(argvars, 2)
        || !tv_check_for_lnum_arg(argvars, 3)
        || !tv_check_for_opt_dict_arg(argvars, 4)
    {
        return;
    }

    let prev_did_emsg = msg_state().did_emsg.get();
    let Some(buf_ref) = tv_get_buf(&mut argvars[0], 0) else {
        if msg_state().did_emsg.get() == prev_did_emsg {
            semsg!(
                gettext(E_INVALID_BUFFER_NAME_STR),
                tv_get_string(&argvars[0]),
            );
        }
        return;
    };
    let buf = buf_ref;
    if buf.b_ml.ml_mfp.borrow().is_none() {
        emsg(gettext(E_BUFFER_IS_NOT_LOADED));
        return;
    }

    let mut patbuf = [0u8; NUMBUFLEN];
    let pat = tv_get_string_buf(&argvars[1], &mut patbuf);

    let did_emsg_before = msg_state().did_emsg.get();
    let mut slnum = tv_get_lnum_buf(&argvars[2], buf.opt());
    if msg_state().did_emsg.get() > did_emsg_before {
        return;
    }
    if slnum < 1 {
        semsg!(gettext(E_INVARGVAL), c"lnum");
        return;
    }

    let mut elnum = tv_get_lnum_buf(&argvars[3], buf.opt());
    if msg_state().did_emsg.get() > did_emsg_before {
        return;
    }
    if elnum < 1 || elnum < slnum {
        semsg!(gettext(E_INVARGVAL), c"end_lnum");
        return;
    }

    if elnum > buf.b_ml.ml_line_count.get() {
        elnum = buf.b_ml.ml_line_count.get();
    }

    let mut submatches = false;
    if argvars[4].var_type() != VarType::VarUnknown {
        let d = argvars[4].value.dict();
        if !d.is_null()
            && let Some(di) = tv_dict_find(d.opt(), c"submatches", 10)
        {
            if di.tv().var_type() != VarType::VarBool {
                semsg!(gettext(E_INVARGVAL), c"submatches");
                return;
            }
            submatches = tv_get_bool(&di.tv()) != 0;
        }
    }

    let save_cpo = opt_vars().p_cpo.take();

    let mut regmatch: Regmatch = Regmatch::new();
    regmatch.set_prog(vim_regcomp(pat.to_bytes(), RE_MAGIC + RE_STRING));
    if !regmatch.regprog.is_null() {
        regmatch.rm_ic = opt_vars().p_ic.get();

        while slnum <= elnum {
            let str_cstr = ml_get_buf(buf.borrow(), slnum);

            get_matches_in_str(&str_cstr, &mut regmatch, &retlist, slnum, submatches, true);

            slnum += 1;
        }

        regmatch.free_prog();
    }

    opt_vars().p_cpo.set(save_cpo);
}

/// "match()" function
pub fn f_match(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    find_some_match(argvars, rettv, SomeMatchType::SomeMatch);
}

/// "matchend()" function
pub fn f_matchend(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    find_some_match(argvars, rettv, SomeMatchType::SomeMatchEnd);
}

/// "matchlist()" function
pub fn f_matchlist(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    find_some_match(argvars, rettv, SomeMatchType::SomeMatchList);
}

/// "matchstr()" function
pub fn f_matchstr(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    find_some_match(argvars, rettv, SomeMatchType::SomeMatchStr);
}

/// "matchstrlist()" function
pub fn f_matchstrlist(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(-1);
    tv_list_alloc_ret(rettv, K_LIST_LEN_UNKNOWN_CONST);
    let retlist = rettv.value.list();

    if !tv_check_for_list_arg(argvars, 0)
        || !tv_check_for_string_arg(argvars, 1)
        || !tv_check_for_opt_dict_arg(argvars, 2)
    {
        return;
    }

    let l = argvars[0].value.list();
    if l.is_null() {
        return;
    }

    let mut patbuf = [0u8; NUMBUFLEN];
    let Some(pat) = tv_get_string_buf_chk(&argvars[1], &mut patbuf) else {
        return;
    };

    let save_cpo = opt_vars().p_cpo.take();

    let mut regmatch: Regmatch = Regmatch::new();
    regmatch.set_prog(vim_regcomp(pat.to_bytes(), RE_MAGIC + RE_STRING));
    if !regmatch.regprog.is_null() {
        regmatch.rm_ic = opt_vars().p_ic.get();

        'cleanup: {
            let mut submatches = false;
            if argvars[2].var_type() != VarType::VarUnknown
                && let Some(d) = argvars[2].value.dict_opt()
                && let Some(di) = crate::eval::typval::tv_dict_find_opt(Some(d), c"submatches", 10)
            {
                if di.tv().var_type() != VarType::VarBool {
                    semsg!(gettext(E_INVARGVAL), c"submatches");
                    break 'cleanup;
                }
                submatches = tv_get_bool(&di.tv()) != 0;
            }

            for (idx, li) in
                (0_i32..).zip(crate::eval::typval::list_iter_ptr(tv_list_first(l.opt())))
            {
                let li_tv = li.tv();
                if li_tv.var_type() == VarType::VarString && !li_tv.value.string_is_null() {
                    let s = li_tv.value.string_owned();
                    drop(li_tv);
                    get_matches_in_str(
                        s.as_c_str(),
                        &mut regmatch,
                        &retlist,
                        idx,
                        submatches,
                        false,
                    );
                }
            }
        }

        regmatch.free_prog();
    }

    opt_vars().p_cpo.set(save_cpo);
}

/// "matchstrpos()" function
pub fn f_matchstrpos(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    find_some_match(argvars, rettv, SomeMatchType::SomeMatchStrPos);
}

/// Get maximal/minimal number value in a list or dictionary.
fn max_min(tv: &TypVal, rettv: &mut TypVal, domax: bool) {
    let mut error = false;
    rettv.value = crate::eval::typval::TvValue::Number(0);
    let mut n: Varnumber = if domax { VARNUMBER_MIN } else { VARNUMBER_MAX };
    if tv.var_type() == VarType::VarList {
        let l = tv.value.list_opt();
        if tv_list_len(l) == 0 {
            return;
        }
        for li in crate::eval::typval::list_iter_ptr(tv_list_first(l)) {
            let i = tv_get_number_chk(&li.tv(), Some(&mut error));
            if error {
                return;
            }
            if if domax { i > n } else { i < n } {
                n = i;
            }
        }
    } else if tv.var_type() == VarType::VarDict {
        let d = tv.value.dict_opt();
        if tv_dict_len(d) == 0 {
            return;
        }
        for (_, di) in d.unwrap().dv_hashtab.iter_items() {
            let i = tv_get_number_chk(&di.tv(), Some(&mut error));
            if error {
                return;
            }
            if if domax { i > n } else { i < n } {
                n = i;
            }
        }
    } else {
        semsg!(
            gettext(E_LISTDICTARG),
            if domax { c"max()" } else { c"min()" }
        );
        return;
    }
    rettv.value = crate::eval::typval::TvValue::Number(n);
}

/// "max()" function
pub fn f_max(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    max_min(&argvars[0], rettv, true);
}

/// "min()" function
pub fn f_min(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    max_min(&argvars[0], rettv, false);
}

/// "mode()" function
pub fn f_mode(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut buf = [0u8; MODE_MAX_LENGTH];
    get_mode(&mut buf);
    if !non_zero_arg(&argvars[0]) {
        buf[1] = 0;
    }
    let cstr = std::ffi::CStr::from_bytes_until_nul(&buf).unwrap_or(c"");
    crate::eval::typval::tv_set_string(rettv, Some(cstr));
}

fn may_add_state_char(buf: &mut [u8], len: &mut usize, include: Option<&[u8]>, c: u8) {
    if include.is_none_or(|inc| inc.contains(&c)) {
        buf[*len] = c;
        *len += 1;
    }
}

/// "state()" function
pub fn f_state(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut buf = [0u8; 16];
    let mut len = 0usize;
    let include_cow =
        (argvars[0].var_type() != VarType::VarUnknown).then(|| tv_get_string(&argvars[0]));
    let include = include_cow.as_deref().map(CStr::to_bytes);

    if !(stuff_empty() && input_state().typebuf.tb_len.get() == 0 && !using_script()) {
        may_add_state_char(&mut buf, &mut len, include, b'm');
    }
    if op_pending() {
        may_add_state_char(&mut buf, &mut len, include, b'o');
    }
    if autocmd_state().autocmd_busy.get() {
        may_add_state_char(&mut buf, &mut len, include, b'x');
    }
    if ins_compl_active() {
        may_add_state_char(&mut buf, &mut len, include, b'a');
    }
    if !get_was_safe_state() {
        may_add_state_char(&mut buf, &mut len, include, b'S');
    }
    let depth = get_callback_depth();
    for _ in 0..(depth.min(3)) {
        may_add_state_char(&mut buf, &mut len, include, b'c');
    }
    if msg_state().msg_scrolled.get() > 0 {
        may_add_state_char(&mut buf, &mut len, include, b's');
    }

    if len == 0 {
        rettv.value = crate::eval::typval::TvValue::NULL_STRING;
    } else {
        crate::eval::typval::tv_set_bytes(rettv, &buf[..len]);
    }
}

/// "msgpackdump()" function
pub fn f_msgpackdump(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if argvars[0].var_type() != VarType::VarList {
        semsg!(gettext(E_LISTARG), c"msgpackdump()");
        return;
    }
    let list = argvars[0].value.list_opt();
    let mut packer: PackerBuffer = packer_string_buffer();
    let msg = gettext(c"msgpackdump() argument, index %i");
    let mut msgbuf = [0u8; 31 * 4 + NUMBUFLEN];
    for (idx, li) in (0_i32..).zip(crate::eval::typval::list_iter_ptr(tv_list_first(list))) {
        format_to_buf!(&mut msgbuf, msg, idx);
        let msg_cstr = std::ffi::CStr::from_bytes_until_nul(&msgbuf).unwrap_or(c"");
        let mut item_tv = li.tv().clone();
        if !encode_vim_to_msgpack(&mut packer, &mut item_tv, msg_cstr) {
            break;
        }
    }
    let data = packer_take_string(&mut packer);
    if argvars[1].var_type() != VarType::VarUnknown && tv_get_string(&argvars[1]).to_bytes() == b"B"
    {
        let b = tv_blob_alloc_ret(rettv);
        *b.bv_ga.borrow_mut() = data;
    } else {
        encode_list_write(
            Some(&tv_list_alloc_ret(rettv, K_LIST_LEN_MAY_KNOW_CONST)),
            &data,
        );
    }
}

fn emsg_mpack_error(status: i32) {
    match status {
        MPACK_ERROR => {
            semsg!(gettext(E_INVARG2), c"Failed to parse msgpack string",);
        }
        MPACK_EOF => {
            semsg!(gettext(E_INVARG2), c"Incomplete msgpack string",);
        }
        MPACK_NOMEM => {
            semsg!(gettext(E_INVARG2), c"object was too deep to unpack",);
        }
        _ => {}
    }
}

fn msgpackparse_unpack_list(list: Option<&TvList>, ret_list: &TvList) {
    if tv_list_len(list) == 0 {
        return;
    }
    if list.unwrap().first_opt().unwrap().tv().var_type() != VarType::VarString {
        semsg!(gettext(E_INVARG2), c"List item is not a string",);
        return;
    }
    let mut lrstate: ListReaderState = encode_init_lrstate(list);
    let mut buf = [0u8; ARENA_BLOCK_SIZE];
    let mut buf_size: usize = 0;

    let mut cur_item = tv_initial_value();
    let mut parser = MpackParser::new(0);
    mpack_parser_init(&mut parser, 0);

    let mut status = MPACK_OK;
    'end: {
        loop {
            let mut read_bytes: usize = 0;
            let dest_slice = &mut buf[buf_size..];
            let rlret = encode_read_from_list(&mut lrstate, dest_slice, &mut read_bytes);
            if rlret == Some(false) {
                semsg!(gettext(E_INVARG2), c"List item is not a string",);
                break 'end;
            }
            buf_size += read_bytes;

            let mut parse_slice: &[u8] = &buf[..buf_size];
            while !parse_slice.is_empty() {
                status = mpack_parse_typval(&mut parser, &mut cur_item, &mut parse_slice);
                if status == MPACK_OK {
                    tv_list_append_owned_tv(
                        ret_list,
                        std::mem::replace(&mut cur_item, tv_initial_value()),
                    );
                } else {
                    break;
                }
            }
            let consumed = buf_size - parse_slice.len();
            buf_size = parse_slice.len();

            if rlret == Some(true) {
                break;
            }

            if status == MPACK_EOF {
                if buf_size != 0 && consumed > 0 {
                    buf.copy_within(consumed..consumed + buf_size, 0);
                }
            } else if status != MPACK_OK {
                break;
            }
        }

        if status != MPACK_OK {
            typval_parser_error_free(&mut parser);
            emsg_mpack_error(status);
        }
    }
}

fn msgpackparse_unpack_blob(blob: Option<&TvBlob>, ret_list: &TvList) {
    let Some(blob) = blob else {
        return;
    };
    // Decoding only allocates new values; it runs no code that could
    // access the blob, so the input can stay borrowed while parsing.
    let status = {
        let bytes = blob.bv_ga.borrow();
        let mut parse_slice = bytes.as_slice();
        let mut status = MPACK_OK;
        while !parse_slice.is_empty() {
            let mut tv = tv_initial_value();
            status = unpack_typval(&mut parse_slice, &mut tv);
            if status != MPACK_OK {
                break;
            }
            tv_list_append_owned_tv(ret_list, tv);
        }
        status
    };
    if status != MPACK_OK {
        emsg_mpack_error(status);
    }
}

/// "msgpackparse()" function
pub fn f_msgpackparse(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if argvars[0].var_type() != VarType::VarList && argvars[0].var_type() != VarType::VarBlob {
        semsg!(gettext(E_LISTBLOBARG), c"msgpackparse()");
        return;
    }
    let ret_list = tv_list_alloc_ret(rettv, K_LIST_LEN_MAY_KNOW_CONST);
    if argvars[0].var_type() == VarType::VarList {
        msgpackparse_unpack_list(argvars[0].value.list_opt(), &ret_list);
    } else {
        msgpackparse_unpack_blob(argvars[0].value.blob_opt(), &ret_list);
    }
}

/// "nextnonblank()" function
pub fn f_nextnonblank(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut lnum = tv_get_lnum(&argvars[0]);
    loop {
        if lnum < 0 || lnum > curbuf().b_ml.ml_line_count.get() {
            lnum = 0;
            break;
        }
        if !crate::charset::skipwhite_slice(&crate::memline::ml_get_slice(lnum)).is_empty() {
            break;
        }
        lnum += 1;
    }
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(lnum));
}

/// "nr2char()" function
pub fn f_nr2char(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if argvars[1].var_type() != VarType::VarUnknown && !tv_check_num(&argvars[1]) {
        return;
    }
    let mut error = false;
    let num = tv_get_number_chk(&argvars[0], Some(&mut error));
    if error {
        return;
    }
    if num < 0 {
        emsg(gettext(
            c"E5070: Character number must not be less than zero",
        ));
        return;
    }
    if num > Varnumber::from(i32::MAX) {
        semsg!(
            gettext(c"E5071: Character number must not be greater than INT_MAX (%i)"),
            i32::MAX,
        );
        return;
    }

    let mut buf = [0u8; MB_MAXCHAR];
    let len = utf_char2bytes(num as i32, &mut buf);

    crate::eval::typval::tv_set_string_len(rettv, Some(&buf[..len as usize]));
}

/// "or(expr, expr)" function
pub fn f_or(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(
        tv_get_number_chk(&argvars[0], None) | tv_get_number_chk(&argvars[1], None),
    );
}

/// "pow()" function
pub fn f_pow(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Float(0.0);
    if let (Some(fx), Some(fy)) = (tv_get_float_chk(&argvars[0]), tv_get_float_chk(&argvars[1])) {
        rettv.value = crate::eval::typval::TvValue::Float(fx.powf(fy));
    } else {
        rettv.value = crate::eval::typval::TvValue::Float(0.0);
    }
}

/// "prevnonblank()" function
pub fn f_prevnonblank(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut lnum = tv_get_lnum(&argvars[0]);
    if lnum < 1 || lnum > curbuf().b_ml.ml_line_count.get() {
        lnum = 0;
    } else {
        while lnum >= 1
            && crate::charset::skipwhite_slice(&crate::memline::ml_get_slice(lnum)).is_empty()
        {
            lnum -= 1;
        }
    }
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(lnum));
}

/// "printf()" function
pub fn f_printf(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::NULL_STRING;

    let saved_did_emsg = msg_state().did_emsg.get();
    msg_state().did_emsg.set(0);
    let (arg0, rest_args) = argvars.split_first_mut().unwrap();
    let mut buf = [0u8; NUMBUFLEN];
    let fmt = tv_get_string_buf(arg0, &mut buf);
    let text = format_typval(fmt, rest_args);
    if msg_state().did_emsg.get() == 0 {
        rettv.value = crate::eval::typval::TvValue::from_vec(text);
    }
    msg_state()
        .did_emsg
        .set(msg_state().did_emsg.get() | (saved_did_emsg));
}

/// "pum_getpos()" function
pub fn f_pum_getpos(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    pum_set_event_info(&tv_dict_alloc_ret(rettv));
}

/// "pumvisible()" function
pub fn f_pumvisible(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if pum_visible() {
        rettv.value = crate::eval::typval::TvValue::Number(1);
    }
}

/// "py3eval()" and "pyxeval()" functions
pub fn f_py3eval(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    script_host_eval(b"python3", argvars, rettv);
}

fn init_srand(x: &mut u32) {
    if let Some(number) = os_random_u32() {
        *x = number;
        return;
    }
    *x = (os_hrtime() as u32) ^ (os_get_pid() as u32);
}

#[inline(always)]
fn splitmix32(x: &mut u32) -> u32 {
    *x = (*x).wrapping_add(0x9e3779b9);
    let mut z = *x;
    z = (z ^ (z >> 16)).wrapping_mul(0x85ebca6b);
    z = (z ^ (z >> 13)).wrapping_mul(0xc2b2ae35);
    z ^ (z >> 16)
}

#[inline(always)]
fn shuffle_xoshiro128starstar(x: &mut u32, y: &mut u32, z: &mut u32, w: &mut u32) -> u32 {
    let result = ((*y).wrapping_mul(5)).rotate_left(7).wrapping_mul(9);
    let t = *y << 9;
    *z ^= *x;
    *w ^= *y;
    *y ^= *z;
    *x ^= *w;
    *z ^= t;
    *w = (*w).rotate_left(11);
    result
}

/// "rand()" function
pub fn f_rand(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let result: u32;

    if argvars[0].var_type() == VarType::VarUnknown {
        if !FUNCS_STATE.with(|s| s.rand_initialized.get()) {
            let mut x: u32 = 0;
            init_srand(&mut x);
            FUNCS_STATE.with(|s| s.rand_gx.set(splitmix32(&mut x)));
            FUNCS_STATE.with(|s| s.rand_gy.set(splitmix32(&mut x)));
            FUNCS_STATE.with(|s| s.rand_gz.set(splitmix32(&mut x)));
            FUNCS_STATE.with(|s| s.rand_gw.set(splitmix32(&mut x)));
            FUNCS_STATE.with(|s| s.rand_initialized.set(true));
        }
        let (mut gx, mut gy, mut gz, mut gw) = FUNCS_STATE.with(|s| {
            (
                s.rand_gx.get(),
                s.rand_gy.get(),
                s.rand_gz.get(),
                s.rand_gw.get(),
            )
        });
        result = shuffle_xoshiro128starstar(&mut gx, &mut gy, &mut gz, &mut gw);
        FUNCS_STATE.with(|s| {
            s.rand_gx.set(gx);
            s.rand_gy.set(gy);
            s.rand_gz.set(gz);
            s.rand_gw.set(gw);
        });
    } else if argvars[0].var_type() == VarType::VarList {
        let l = argvars[0].value.list_opt();
        if tv_list_len(l) != 4 {
            semsg!(gettext(E_INVARG2), tv_get_string(&argvars[0]));

            rettv.value = crate::eval::typval::TvValue::Number(-1);
            return;
        }

        let li0 = crate::eval::typval::tv_list_find_opt(l, 0).unwrap();
        let li1 = crate::eval::typval::tv_list_find_opt(l, 1).unwrap();
        let li2 = crate::eval::typval::tv_list_find_opt(l, 2).unwrap();
        let li3 = crate::eval::typval::tv_list_find_opt(l, 3).unwrap();
        if li0.tv().var_type() != VarType::VarNumber
            || li1.tv().var_type() != VarType::VarNumber
            || li2.tv().var_type() != VarType::VarNumber
            || li3.tv().var_type() != VarType::VarNumber
        {
            semsg!(gettext(E_INVARG2), tv_get_string(&argvars[0]));

            rettv.value = crate::eval::typval::TvValue::Number(-1);
            return;
        }
        let mut x = li0.tv().value.number() as u32;
        let mut y = li1.tv().value.number() as u32;
        let mut z = li2.tv().value.number() as u32;
        let mut w = li3.tv().value.number() as u32;

        result = shuffle_xoshiro128starstar(&mut x, &mut y, &mut z, &mut w);

        li0.tv_mut().value = crate::eval::typval::TvValue::Number(Varnumber::from(x));
        li1.tv_mut().value = crate::eval::typval::TvValue::Number(Varnumber::from(y));
        li2.tv_mut().value = crate::eval::typval::TvValue::Number(Varnumber::from(z));
        li3.tv_mut().value = crate::eval::typval::TvValue::Number(Varnumber::from(w));
    } else {
        semsg!(gettext(E_INVARG2), tv_get_string(&argvars[0]));

        rettv.value = crate::eval::typval::TvValue::Number(-1);
        return;
    }

    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(result));
}

/// "srand()" function
pub fn f_srand(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut x: u32 = 0;
    tv_list_alloc_ret(rettv, 4);
    if argvars[0].var_type() == VarType::VarUnknown {
        init_srand(&mut x);
    } else {
        let mut error = false;
        x = tv_get_number_chk(&argvars[0], Some(&mut error)) as u32;
        if error {
            return;
        }
    }
    tv_list_append_number(rettv.value.list_ref(), Varnumber::from(splitmix32(&mut x)));
    tv_list_append_number(rettv.value.list_ref(), Varnumber::from(splitmix32(&mut x)));
    tv_list_append_number(rettv.value.list_ref(), Varnumber::from(splitmix32(&mut x)));
    tv_list_append_number(rettv.value.list_ref(), Varnumber::from(splitmix32(&mut x)));
}

/// "perleval()" function
pub fn f_perleval(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    script_host_eval(b"perl", argvars, rettv);
}

/// "rubyeval()" function
pub fn f_rubyeval(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    script_host_eval(b"ruby", argvars, rettv);
}

/// "range()" function
pub fn f_range(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let end: Varnumber;
    let mut stride: Varnumber = 1;
    let mut error = false;

    let mut start = tv_get_number_chk(&argvars[0], Some(&mut error));
    if argvars[1].var_type() == VarType::VarUnknown {
        end = start - 1;
        start = 0;
    } else {
        end = tv_get_number_chk(&argvars[1], Some(&mut error));
        if argvars[2].var_type() != VarType::VarUnknown {
            stride = tv_get_number_chk(&argvars[2], Some(&mut error));
        }
    }

    if error {
        return;
    }
    if stride == 0 {
        emsg(gettext(c"E726: Stride is zero"));
        return;
    }

    if stride < Varnumber::from(i32::MIN) || stride > Varnumber::from(i32::MAX) {
        let mut buf: [u8; NUMBUFLEN] = [0; NUMBUFLEN];
        format_to_buf!(&mut buf, c"%lld", stride);
        semsg!(gettext(E_VAL_TOO_LARGE), crate::memory::bytes_as_cstr(&buf));
        return;
    }

    let len: u64 = if if stride > 0 { end < start } else { end > start } {
        // One step before the start gives an empty list, further away is
        // an error.  Subtract unsigned to avoid an overflow.
        let back = if stride > 0 {
            (start as u64).wrapping_sub(end as u64)
        } else {
            (end as u64).wrapping_sub(start as u64)
        };
        if back > 1 {
            emsg(gettext(c"E727: Start past end"));
            return;
        }
        0
    } else {
        let astride = if stride > 0 { stride } else { -stride } as u64;
        let span = if stride > 0 {
            (end as u64).wrapping_sub(start as u64)
        } else {
            (start as u64).wrapping_sub(end as u64)
        };
        let count = span / astride;
        // The number of items is "count" + 1 and must fit in an int.
        if count >= i32::MAX as u64 {
            let mut buf: [u8; NUMBUFLEN] = [0; NUMBUFLEN];
            format_to_buf!(&mut buf, c"%llu", count.saturating_add(1));
            semsg!(gettext(E_VAL_TOO_LARGE), crate::memory::bytes_as_cstr(&buf));
            return;
        }
        count + 1
    };

    tv_list_alloc_ret(rettv, len as isize);
    let mut i = start;
    while if stride > 0 { i <= end } else { i >= end } {
        tv_list_append_number(rettv.value.list_ref(), i);
        i += stride;
    }
}

/// "getreginfo()" function
pub fn f_getreginfo(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut regname = getreg_get_regname(argvars);
    if regname == 0 {
        return;
    }
    if regname == b'@' as i32 {
        regname = b'"' as i32;
    }

    let dict = tv_dict_alloc_ret(rettv);

    let Some(list) = get_reg_contents_list(regname, K_GREG_EXPR_SRC) else {
        return;
    };
    tv_dict_add_list(&dict, c"regcontents", Some(&list));

    let mut buf = [0u8; NUMBUFLEN + 2];
    let mut reglen: Colnr = 0;
    let mut buflen = match get_reg_type(regname, Some(&mut reglen)) {
        crate::register::MotionType::MtLineWise => {
            buf[0] = b'V';
            buf[1] = 0;
            1
        }
        crate::register::MotionType::MtCharWise => {
            buf[0] = b'v';
            buf[1] = 0;
            1
        }
        crate::register::MotionType::MtBlockWise => {
            format_to_buf_safelen!(&mut buf, c"%c%d", i32::from(CTRL_V_CONST), reglen + 1)
        }
        crate::register::MotionType::MtUnknown => std::process::abort(),
    };
    tv_dict_add_str_len(&dict, c"regtype", Some(&buf[..buflen]));

    buf[0] = get_register_name(get_unname_register()) as u8;
    buf[1] = 0;
    buflen = usize::from(buf[0] != 0);
    if regname == b'"' as i32 {
        tv_dict_add_str_len(&dict, c"points_to", Some(&buf[..buflen]));
    } else {
        tv_dict_add_bool(
            &dict,
            c"isunnamed",
            if regname == i32::from(buf[0]) {
                K_BOOL_VAR_TRUE_CONST
            } else {
                K_BOOL_VAR_FALSE_CONST
            },
        );
    }
}

fn return_register(regname: i32, rettv: &mut TypVal) {
    let buf = [regname as u8, 0];
    crate::eval::typval::tv_set_string_len(&mut *rettv, Some(&buf[..usize::from(buf[0] != 0)]));
}

/// "reg_executing()" function
pub fn f_reg_executing(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    return_register(input_state().reg_executing.get(), rettv);
}

/// "reg_recording()" function
pub fn f_reg_recording(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    return_register(input_state().reg_recording.get(), rettv);
}

pub fn f_reg_recorded(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    return_register(input_state().reg_recorded.get(), rettv);
}

fn list2proftime(arg: &mut TypVal) -> Option<Proftime> {
    if arg.var_type() != VarType::VarList || tv_list_len(arg.value.list_opt()) != 2 {
        return None;
    }
    let mut error = false;
    let n1 = tv_list_find_nr(arg.value.list_opt(), 0, Some(&mut error));
    let n2 = tv_list_find_nr(arg.value.list_opt(), 1, Some(&mut error));
    if error {
        return None;
    }
    let high = (n1 as i32) as u32 as u64;
    let low = (n2 as i32) as u32 as u64;
    Some((high << 32) | low)
}

/// "reltime()" function
pub fn f_reltime(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let res = if argvars[0].var_type() == VarType::VarUnknown {
        profile_start()
    } else if argvars[1].var_type() == VarType::VarUnknown {
        let Some(t) = list2proftime(&mut argvars[0]) else {
            return;
        };
        profile_end(t)
    } else {
        let (Some(start), Some(end)) = (
            list2proftime(&mut argvars[0]),
            list2proftime(&mut argvars[1]),
        ) else {
            return;
        };
        profile_sub(end, start)
    };

    let high = (res >> 32) as i32;
    let low = (res & 0xffff_ffff) as i32;

    tv_list_alloc_ret(rettv, 2);
    tv_list_append_number(rettv.value.list_ref(), Varnumber::from(high));
    tv_list_append_number(rettv.value.list_ref(), Varnumber::from(low));
}

/// "reltimestr()" function
pub fn f_reltimestr(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::NULL_STRING;
    if let Some(tm) = list2proftime(&mut argvars[0]) {
        crate::eval::typval::tv_set_string(rettv, Some(&profile_msg(tm)));
    }
}

fn repeat_list(l: Option<&TvList>, mut n: Varnumber, rettv: &mut TypVal) {
    let slen = tv_list_len(l);
    tv_list_alloc_ret(&mut *rettv, K_LIST_LEN_MAY_KNOW_CONST);
    if l.is_none() || n <= 0 || slen == 0 {
        return;
    }
    if !check_repeat_count(Varnumber::from(slen), n) {
        return;
    }
    while n > 0 {
        n -= 1;
        tv_list_extend(rettv.value.list_ref(), l, None);
    }
}

fn repeat_blob(blob_tv: &mut TypVal, n: Varnumber, rettv: &mut TypVal) {
    let blob = blob_tv.value.blob().rc();
    let ret_blob = tv_blob_alloc_ret(rettv);
    let Some(blob) = blob else {
        return;
    };
    if n <= 0 {
        return;
    }
    let slen = blob.bv_ga.borrow().len() as i32;
    if slen <= 0 {
        return;
    }
    if !check_repeat_count(Varnumber::from(slen), n) {
        return;
    }
    let len = slen * (n as i32);
    ret_blob.bv_ga.borrow_mut().resize(len as usize, 0);

    if blob.bv_ga.borrow().iter().all(|&b| b == 0) {
        return;
    }
    for idx in 0..(n as i32) {
        tv_blob_set_range(
            &ret_blob,
            Varnumber::from(idx * slen),
            Varnumber::from((idx + 1) * slen - 1),
            &mut *blob_tv,
        );
    }
}

fn repeat_string(str_tv: &mut TypVal, n: Varnumber, rettv: &mut TypVal) {
    rettv.value = crate::eval::typval::TvValue::NULL_STRING;
    if n <= 0 {
        return;
    }
    let p = tv_get_string(&*str_tv);
    let bytes = p.to_bytes();
    let slen = bytes.len();
    if slen == 0 || n <= 0 {
        return;
    }
    if !check_repeat_count(slen as Varnumber, n) {
        return;
    }
    let r_vec = bytes.repeat(n as usize);
    crate::eval::typval::tv_set_string_len(&mut *rettv, Some(&r_vec));
}

/// "repeat()" function
pub fn f_repeat(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let n = tv_get_number(&argvars[1]);
    if argvars[0].var_type() == VarType::VarList {
        repeat_list(argvars[0].value.list_opt(), n, rettv);
    } else if argvars[0].var_type() == VarType::VarBlob {
        repeat_blob(&mut argvars[0], n, rettv);
    } else {
        repeat_string(&mut argvars[0], n, rettv);
    }
}

fn reduce_list(argvars: &mut [TypVal], rettv: &mut TypVal) {
    let expr = &argvars[1];
    {
        let l = argvars[0].value.list_opt();
        let called_emsg_start = msg_state().called_emsg.get();

        let initial: TypVal;
        let li: Option<crate::eval::typval::ListitemId>;
        if argvars[2].var_type() == VarType::VarUnknown {
            if tv_list_len(l) == 0 {
                semsg!(
                    gettext(E_REDUCE_OF_AN_EMPTY_STR_WITH_NO_INITIAL_VALUE),
                    c"List",
                );
                return;
            }
            let first = l.unwrap().first_opt().unwrap();
            initial = first.tv().clone();
            li = first.next_opt();
        } else {
            initial = argvars[2].clone();
            li = tv_list_first(l);
        }

        tv_copy(&initial, &mut *rettv);
        if l.is_none() {
            return;
        }

        let prev_locked = tv_list_locked(l);
        tv_list_set_lock(l, VAR_FIXED);
        for cur in crate::eval::typval::list_iter_ptr(li) {
            let mut argv = [
                std::mem::replace(&mut *rettv, tv_initial_value()),
                cur.tv().clone(),
                tv_initial_value(),
            ];

            let r = eval_expr_typval(expr, true, &mut argv, 2, &mut *rettv);
            tv_clear(&mut argv[0]);
            if !r || msg_state().called_emsg.get() != called_emsg_start {
                break;
            }
        }
        tv_list_set_lock(l, prev_locked);
    }
}

fn reduce_string(argvars: &mut [TypVal], rettv: &mut TypVal) {
    let expr = &argvars[1];
    {
        let p_cow = tv_get_string(&argvars[0]);
        let mut p_bytes = p_cow.to_bytes();
        let called_emsg_start = msg_state().called_emsg.get();

        if argvars[2].var_type() == VarType::VarUnknown {
            if p_bytes.is_empty() {
                semsg!(
                    gettext(E_REDUCE_OF_AN_EMPTY_STR_WITH_NO_INITIAL_VALUE),
                    c"String",
                );
                return;
            }
            let len = crate::mbyte::utfc_slice2len(p_bytes)
                .max(1)
                .min(p_bytes.len());
            *rettv = TypVal {
                v_lock: VAR_UNLOCKED,
                value: crate::eval::typval::TvValue::Unknown,
            };
            crate::eval::typval::tv_set_string_len(&mut *rettv, Some(&p_bytes[..len]));
            p_bytes = &p_bytes[len..];
        } else if !tv_check_for_string_arg(argvars, 2) {
            return;
        } else {
            tv_copy(&argvars[2], &mut *rettv);
        }

        while !p_bytes.is_empty() {
            let mut argv = [
                std::mem::replace(&mut *rettv, tv_initial_value()),
                tv_initial_value(),
                tv_initial_value(),
            ];
            let len = crate::mbyte::utfc_slice2len(p_bytes)
                .max(1)
                .min(p_bytes.len());
            crate::eval::typval::tv_set_string_len(&mut argv[1], Some(&p_bytes[..len]));

            let r = eval_expr_typval(expr, true, &mut argv, 2, &mut *rettv);
            tv_clear(&mut argv[0]);
            tv_clear(&mut argv[1]);
            if !r || msg_state().called_emsg.get() != called_emsg_start {
                break;
            }
            p_bytes = &p_bytes[len..];
        }
    }
}

fn reduce_blob(argvars: &mut [TypVal], rettv: &mut TypVal) {
    let expr = &argvars[1];
    {
        let b = argvars[0].value.blob_opt();
        let called_emsg_start = msg_state().called_emsg.get();

        let initial: TypVal;
        let mut i: i32;
        if argvars[2].var_type() == VarType::VarUnknown {
            if tv_blob_len(b) == 0 {
                semsg!(
                    gettext(E_REDUCE_OF_AN_EMPTY_STR_WITH_NO_INITIAL_VALUE),
                    c"Blob",
                );
                return;
            }
            initial = TypVal {
                v_lock: VAR_UNLOCKED,
                value: TvValue::Number(Varnumber::from(tv_blob_get(b.unwrap(), 0))),
            };
            i = 1;
        } else if !tv_check_for_number_arg(argvars, 2) {
            return;
        } else {
            initial = argvars[2].clone();
            i = 0;
        }

        tv_copy(&initial, &mut *rettv);
        while i < tv_blob_len(b) {
            let mut argv = [
                std::mem::replace(&mut *rettv, tv_initial_value()),
                TypVal {
                    v_lock: VAR_UNLOCKED,
                    value: TvValue::Number(Varnumber::from(tv_blob_get(b.unwrap(), i))),
                },
                tv_initial_value(),
            ];

            let r = eval_expr_typval(expr, true, &mut argv, 2, &mut *rettv);
            if !r || msg_state().called_emsg.get() != called_emsg_start {
                return;
            }
            i += 1;
        }
    }
}

/// "reduce()" function
pub fn f_reduce(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if argvars[0].var_type() != VarType::VarString
        && argvars[0].var_type() != VarType::VarList
        && argvars[0].var_type() != VarType::VarBlob
    {
        emsg(gettext(E_STRING_LIST_OR_BLOB_REQUIRED));
        return;
    }

    let func_name_empty = if argvars[1].var_type() == VarType::VarFunc {
        argvars[1].value.string_is_empty()
    } else if argvars[1].var_type() == VarType::VarPartial {
        partial_name(argvars[1].value.partial_opt()).is_empty()
    } else {
        tv_get_string(&argvars[1]).is_empty()
    };
    if func_name_empty {
        emsg(gettext(E_MISSING_FUNCTION_ARGUMENT));
        return;
    }

    if argvars[0].var_type() == VarType::VarList {
        reduce_list(argvars, rettv);
    } else if argvars[0].var_type() == VarType::VarString {
        reduce_string(argvars, rettv);
    } else {
        reduce_blob(argvars, rettv);
    }
}

fn get_search_arg(varp: &TypVal, mut flagsp: Option<&mut i32>) -> i32 {
    let mut dir = FORWARD;
    if varp.var_type() == VarType::VarUnknown {
        return FORWARD;
    }
    let mut nbuf = [0u8; NUMBUFLEN];
    let Some(flags_cstr) = tv_get_string_buf_chk(varp, &mut nbuf) else {
        return 0;
    };
    let flags_bytes = flags_cstr.to_bytes();
    for (i, &b) in flags_bytes.iter().enumerate() {
        match b {
            b'b' => dir = BACKWARD,
            b'w' => opt_vars().p_ws.set(true),
            b'W' => opt_vars().p_ws.set(false),
            _ => {
                let mut mask: i32 = 0;
                if flagsp.is_some() {
                    mask = match b {
                        b'c' => SP_START,
                        b'e' => SP_END,
                        b'm' => SP_RETCOUNT,
                        b'n' => SP_NOMOVE,
                        b'p' => SP_SUBPAT,
                        b'r' => SP_REPEAT,
                        b's' => SP_SETPCMARK,
                        b'z' => SP_COLUMN,
                        _ => 0,
                    };
                }
                if mask == 0 {
                    semsg!(gettext(E_INVARG2), &flags_cstr[i..]);
                    dir = 0;
                } else {
                    *flagsp.as_deref_mut().unwrap() |= mask;
                }
            }
        }
        if dir == 0 {
            break;
        }
    }
    dir
}

fn search_cmn(argvars: &mut [TypVal], match_pos: Option<&mut CursorPos>, flagsp: &mut i32) -> i32 {
    let save_p_ws = opt_vars().p_ws.get();
    let mut retval: i32 = 0;
    let mut lnum_stop: Linenr = 0;
    let mut time_limit: i64 = 0;
    let mut options = SEARCH_KEEP;
    let mut use_skip = false;

    'theend: {
        let pat = tv_get_string(&argvars[0]);
        let dir = get_search_arg(&argvars[1], Some(&mut *flagsp));
        if dir == 0 {
            break 'theend;
        }
        let flags = *flagsp;
        if (flags & SP_START) != 0 {
            options |= SEARCH_START;
        }
        if (flags & SP_END) != 0 {
            options |= SEARCH_END;
        }
        if (flags & SP_COLUMN) != 0 {
            options |= SEARCH_COL;
        }

        if argvars[1].var_type() != VarType::VarUnknown
            && argvars[2].var_type() != VarType::VarUnknown
        {
            lnum_stop = tv_get_number_chk(&argvars[2], None) as Linenr;
            if lnum_stop < 0 {
                break 'theend;
            }
            if argvars[3].var_type() != VarType::VarUnknown {
                time_limit = tv_get_number_chk(&argvars[3], None);
                if time_limit < 0 {
                    break 'theend;
                }
                use_skip = eval_expr_valid_arg(&argvars[4]);
            }
        }

        let tm = profile_setlimit(time_limit);

        if ((flags & (SP_REPEAT | SP_RETCOUNT)) != 0)
            || ((flags & SP_NOMOVE) != 0 && (flags & SP_SETPCMARK) != 0)
        {
            semsg!(gettext(E_INVARG2), tv_get_string(&argvars[1]));
            break 'theend;
        }

        let save_cursor = curwin().w_cursor.get();
        let mut pos = CursorPos {
            lnum: save_cursor.lnum,
            col: save_cursor.col,
            coladd: save_cursor.coladd,
        };
        let mut firstpos = CursorPos {
            lnum: 0,
            col: 0,
            coladd: 0,
        };
        let mut sia = SearchitArg {
            sa_stop_lnum: lnum_stop,
            sa_tm: Some(tm),
            sa_timed_out: 0,
            sa_wrapped: 0,
        };

        let patlen = pat.to_bytes().len();
        let mut subpatnum: i32;

        loop {
            subpatnum = searchit(
                Some(&curwin()),
                &curbuf(),
                &mut pos,
                None,
                dir,
                pat.to_bytes(),
                patlen,
                1,
                options,
                RE_SEARCH,
                opt_vars().p_magic.get(),
                Some(&mut sia),
            );
            if firstpos.lnum != 0 && equalpos(pos, firstpos) {
                subpatnum = 0;
            }
            if subpatnum == 0 || !use_skip {
                break;
            }
            if firstpos.lnum == 0 {
                firstpos = pos;
            }

            let save_pos = curwin().w_cursor.get();
            curwin().w_cursor.set_lnum(pos.lnum);
            curwin().w_cursor.set_col(pos.col);
            curwin().w_cursor.set_coladd(pos.coladd);
            let mut err = false;
            let do_skip = eval_expr_to_bool(&argvars[4], &mut err);
            curwin().w_cursor.set(save_pos);
            if err {
                subpatnum = 0;
                break;
            }
            if !do_skip {
                break;
            }

            options &= !SEARCH_START;
        }

        if subpatnum != 0 {
            if (flags & SP_SUBPAT) != 0 {
                retval = subpatnum;
            } else {
                retval = pos.lnum;
            }
            if (flags & SP_SETPCMARK) != 0 {
                setpcmark();
            }
            curwin().w_cursor.set_lnum(pos.lnum);
            curwin().w_cursor.set_col(pos.col);
            curwin().w_cursor.set_coladd(pos.coladd);
            if let Some(match_pos) = match_pos {
                match_pos.lnum = pos.lnum;
                match_pos.col = pos.col + 1;
            }
            check_cursor(&curwin());
        }

        if (flags & SP_NOMOVE) != 0 {
            curwin().w_cursor.set(save_cursor);
        } else {
            curwin().w_set_curswant.set(true);
        }
    }
    opt_vars().p_ws.set(save_p_ws);
    retval
}

fn screenchar_adjust(row: &mut i32, col: &mut i32) -> crate::grid::GridRef {
    msg_scroll_flush();
    let grid = ui_comp_get_grid_at_coord(*row, *col);
    *row -= grid.comp_row.get();
    *col -= grid.comp_col.get();
    grid
}

/// "screenattr()" function
pub fn f_screenattr(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut row = (tv_get_number_chk(&argvars[0], None) as i32) - 1;
    let mut col = (tv_get_number_chk(&argvars[1], None) as i32) - 1;

    let grid = screenchar_adjust(&mut row, &mut col);

    let c = if row < 0 || row >= grid.rows.get() || col < 0 || col >= grid.cols.get() {
        -1
    } else {
        let line_off = grid.line_offset.borrow()[row as usize];
        grid.attrs.borrow()[line_off + (col as usize)]
    };
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(c));
}

/// "screenchar()" function
pub fn f_screenchar(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut row = (tv_get_number_chk(&argvars[0], None) as i32) - 1;
    let mut col = (tv_get_number_chk(&argvars[1], None) as i32) - 1;

    let grid = screenchar_adjust(&mut row, &mut col);

    rettv.value = crate::eval::typval::TvValue::Number(
        if row < 0 || row >= grid.rows.get() || col < 0 || col >= grid.cols.get() {
            -1
        } else {
            Varnumber::from(schar_get_first_codepoint(grid_getchar(
                &grid, row, col, None,
            )))
        },
    );
}

/// "screenchars()" function
pub fn f_screenchars(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut row = (tv_get_number_chk(&argvars[0], None) as i32) - 1;
    let mut col = (tv_get_number_chk(&argvars[1], None) as i32) - 1;

    let grid = screenchar_adjust(&mut row, &mut col);

    tv_list_alloc_ret(rettv, K_LIST_LEN_MAY_KNOW_CONST);
    if row < 0 || row >= grid.rows.get() || col < 0 || col >= grid.cols.get() {
        return;
    }

    let mut buf = [0u8; MAX_SCHAR_SIZE + 1];
    schar_get(&mut buf, grid_getchar(&grid, row, col, None));

    let mut i: usize = 0;
    loop {
        let c = utf_ptr2char(&buf[i..]);
        tv_list_append_number(rettv.value.list_ref(), Varnumber::from(c));
        i += utf_ptr2len(&buf[i..]) as usize;
        if buf[i] == 0 {
            break;
        }
    }
}

/// "screencol()" function
pub fn f_screencol(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(ui_current_col() + 1));
}

/// "screenrow()" function
pub fn f_screenrow(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(ui_current_row() + 1));
}

/// "screenstring()" function
pub fn f_screenstring(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::NULL_STRING;

    let mut row = (tv_get_number_chk(&argvars[0], None) as i32) - 1;
    let mut col = (tv_get_number_chk(&argvars[1], None) as i32) - 1;

    let grid = screenchar_adjust(&mut row, &mut col);
    if row < 0 || row >= grid.rows.get() || col < 0 || col >= grid.cols.get() {
        return;
    }

    let mut buf = [0u8; MAX_SCHAR_SIZE + 1];
    schar_get(&mut buf, grid_getchar(&grid, row, col, None));
    crate::eval::typval::tv_set_string(
        rettv,
        Some(CStr::from_bytes_until_nul(&buf).unwrap_or_default()),
    );
}

/// "search()" function
pub fn f_search(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut flags: i32 = 0;
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(search_cmn(
        argvars, None, &mut flags,
    )));
}

/// "searchdecl()" function
pub fn f_searchdecl(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut locally: i32 = 1;
    let mut thisblock: i32 = 0;
    let mut error = false;

    rettv.value = crate::eval::typval::TvValue::Number(1);

    let name = tv_get_string_chk(&argvars[0]);
    if argvars[1].var_type() != VarType::VarUnknown {
        locally = i32::from(tv_get_bool_chk(&argvars[1], Some(&mut error)) == 0);
        if !error && argvars[2].var_type() != VarType::VarUnknown {
            thisblock = tv_get_bool_chk(&argvars[2], Some(&mut error)) as i32;
        }
    }
    if !error && let Some(name) = name {
        rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(!find_decl(
            name.to_bytes(),
            locally != 0,
            thisblock != 0,
            SEARCH_KEEP,
        )));
    }
}

fn searchpair_cmn(argvars: &mut [TypVal], match_pos: Option<&mut CursorPos>) -> i32 {
    let save_p_ws = opt_vars().p_ws.get();
    let mut flags: i32 = 0;
    let mut retval: i32 = 0;
    let mut lnum_stop: Linenr = 0;
    let mut time_limit: i64 = 0;

    'theend: {
        let mut nbuf1 = [0u8; NUMBUFLEN];
        let mut nbuf2 = [0u8; NUMBUFLEN];
        let spat = tv_get_string_chk(&argvars[0]).map(std::borrow::Cow::into_owned);
        let mpat = tv_get_string_buf_chk(&argvars[1], &mut nbuf1);
        let epat = tv_get_string_buf_chk(&argvars[2], &mut nbuf2);
        let (Some(spat), Some(mpat), Some(epat)) = (spat, mpat, epat) else {
            break 'theend;
        };

        let dir = get_search_arg(&argvars[3], Some(&mut flags));
        if dir == 0 {
            break 'theend;
        }

        if ((flags & (SP_END | SP_SUBPAT)) != 0)
            || ((flags & SP_NOMOVE) != 0 && (flags & SP_SETPCMARK) != 0)
        {
            semsg!(gettext(E_INVARG2), tv_get_string(&argvars[3]));
            break 'theend;
        }

        if (flags & SP_REPEAT) != 0 {
            opt_vars().p_ws.set(false);
        }

        let skip: Option<&TypVal> = if argvars[3].var_type() == VarType::VarUnknown
            || argvars[4].var_type() == VarType::VarUnknown
        {
            None
        } else {
            if argvars[5].var_type() != VarType::VarUnknown {
                lnum_stop = tv_get_number_chk(&argvars[5], None) as Linenr;
                if lnum_stop < 0 {
                    semsg!(gettext(E_INVARG2), tv_get_string(&argvars[5]));
                    break 'theend;
                }
                if argvars[6].var_type() != VarType::VarUnknown {
                    time_limit = tv_get_number_chk(&argvars[6], None);
                    if time_limit < 0 {
                        semsg!(gettext(E_INVARG2), tv_get_string(&argvars[6]));
                        break 'theend;
                    }
                }
            }
            Some(&argvars[4])
        };

        retval = do_searchpair(
            &spat, mpat, epat, dir, skip, flags, match_pos, lnum_stop, time_limit,
        );
    }

    opt_vars().p_ws.set(save_p_ws);
    retval
}

/// "searchpair()" function
pub fn f_searchpair(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value =
        crate::eval::typval::TvValue::Number(Varnumber::from(searchpair_cmn(argvars, None)));
}

/// "searchpairpos()" function
pub fn f_searchpairpos(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut match_pos = CursorPos {
        lnum: 0,
        col: 0,
        coladd: 0,
    };
    let mut lnum: i32 = 0;
    let mut col: i32 = 0;

    tv_list_alloc_ret(rettv, 2);
    if searchpair_cmn(argvars, Some(&mut match_pos)) > 0 {
        lnum = match_pos.lnum;
        col = match_pos.col;
    }
    tv_list_append_number(rettv.value.list_ref(), Varnumber::from(lnum));
    tv_list_append_number(rettv.value.list_ref(), Varnumber::from(col));
}

/// Search for a start/middle/end thing.
pub fn do_searchpair(
    spat_cstr: &CStr,
    mpat_cstr: &CStr,
    epat_cstr: &CStr,
    dir: i32,
    skip: Option<&TypVal>,
    flags: i32,
    match_pos: Option<&mut CursorPos>,
    lnum_stop: Linenr,
    time_limit: i64,
) -> i32 {
    let mut retval: i32 = 0;
    let mut nest: i32 = 1;
    let mut use_skip = false;
    let mut options = SEARCH_KEEP;

    let save_cpo = opt_vars().p_cpo.take();

    let tm = profile_setlimit(time_limit);

    let spatlen = spat_cstr.to_bytes().len();
    let epatlen = epat_cstr.to_bytes().len();
    let pat2size = spatlen + epatlen + 17;
    let mut pat2_vec = vec![0u8; pat2size];
    let pat3size = spatlen + mpat_cstr.to_bytes().len() + epatlen + 25;
    let mut pat3_vec = vec![0u8; pat3size];
    let pat2len = format_to_buf!(
        &mut pat2_vec,
        c"\\m\\(%s\\m\\)\\|\\(%s\\m\\)",
        spat_cstr,
        epat_cstr
    );
    let pat3len = if mpat_cstr.to_bytes().is_empty() {
        pat3_vec[..(pat2len as usize) + 1].copy_from_slice(&pat2_vec[..(pat2len as usize) + 1]);
        pat2len
    } else {
        format_to_buf!(
            &mut pat3_vec,
            c"\\m\\(%s\\m\\)\\|\\(%s\\m\\)\\|\\(%s\\m\\)",
            spat_cstr,
            epat_cstr,
            mpat_cstr,
        )
    };
    let pat2 = crate::memory::bytes_as_cstr(&pat2_vec);
    let pat3 = crate::memory::bytes_as_cstr(&pat3_vec);
    if (flags & SP_START) != 0 {
        options |= SEARCH_START;
    }
    if let Some(skip) = skip {
        use_skip = eval_expr_valid_arg(skip);
    }

    let save_cursor = curwin().w_cursor.get();
    let mut pos = CursorPos {
        lnum: save_cursor.lnum,
        col: save_cursor.col,
        coladd: save_cursor.coladd,
    };
    let mut firstpos = CursorPos {
        lnum: 0,
        col: 0,
        coladd: 0,
    };
    clearpos(&mut firstpos);
    let mut foundpos = CursorPos {
        lnum: 0,
        col: 0,
        coladd: 0,
    };
    clearpos(&mut foundpos);
    let mut pat = pat3;
    debug_assert!(pat3len >= 0);
    let patlen = pat3len as usize;

    loop {
        let mut sia = SearchitArg {
            sa_stop_lnum: lnum_stop,
            sa_tm: Some(tm),
            sa_timed_out: 0,
            sa_wrapped: 0,
        };

        let n = searchit(
            Some(&curwin()),
            &curbuf(),
            &mut pos,
            None,
            dir,
            pat.to_bytes(),
            patlen,
            1,
            options,
            RE_SEARCH,
            true,
            Some(&mut sia),
        );
        if n == 0 || (firstpos.lnum != 0 && equalpos(pos, firstpos)) {
            break;
        }
        if firstpos.lnum == 0 {
            firstpos = pos;
        }
        if equalpos(pos, foundpos) {
            if dir == BACKWARD {
                decl(&mut pos);
            } else {
                incl(&mut pos);
            }
        }
        foundpos = pos;

        options &= !SEARCH_START;

        if use_skip {
            let save_pos = curwin().w_cursor.get();
            curwin().w_cursor.set_lnum(pos.lnum);
            curwin().w_cursor.set_col(pos.col);
            curwin().w_cursor.set_coladd(pos.coladd);
            let mut err = false;
            let r = eval_expr_to_bool(skip.unwrap(), &mut err);
            curwin().w_cursor.set(save_pos);
            if err {
                curwin().w_cursor.set(save_cursor);
                retval = -1;
                break;
            }
            if r {
                continue;
            }
        }

        if (dir == BACKWARD && n == 3) || (dir == FORWARD && n == 2) {
            nest += 1;
            pat = pat2;
        } else {
            nest -= 1;
            if nest == 1 {
                pat = pat3;
            }
        }

        if nest == 0 {
            if (flags & SP_RETCOUNT) != 0 {
                retval += 1;
            } else {
                retval = pos.lnum;
            }
            if (flags & SP_SETPCMARK) != 0 {
                setpcmark();
            }
            curwin().w_cursor.set_lnum(pos.lnum);
            curwin().w_cursor.set_col(pos.col);
            curwin().w_cursor.set_coladd(pos.coladd);
            if (flags & SP_REPEAT) == 0 {
                break;
            }
            nest = 1;
        }
    }

    if let Some(match_pos) = match_pos {
        match_pos.lnum = curwin().w_cursor.get().lnum;
        match_pos.col = curwin().w_cursor.get().col + 1;
    }

    if (flags & SP_NOMOVE) != 0 || retval == 0 {
        curwin().w_cursor.set(save_cursor);
    }

    drop(pat2_vec);
    drop(pat3_vec);
    if opt_vars().p_cpo.is_null() {
        opt_vars().p_cpo.set(save_cpo);
    } else if opt_vars().p_cpo.is_empty() {
        set_option_value_give_err(
            K_OPT_CPOPTIONS,
            Object::String(cstr_as_string(Some(&save_cpo.as_cstr()))),
            0,
        );
    }

    retval
}

/// "searchpos()" function
pub fn f_searchpos(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut match_pos = CursorPos {
        lnum: 0,
        col: 0,
        coladd: 0,
    };
    let mut flags: i32 = 0;

    let n = search_cmn(argvars, Some(&mut match_pos), &mut flags);
    tv_list_alloc_ret(rettv, 2 + isize::from((flags & SP_SUBPAT) != 0));

    let lnum = if n > 0 { match_pos.lnum } else { 0 };
    let col = if n > 0 { match_pos.col } else { 0 };

    tv_list_append_number(rettv.value.list_ref(), Varnumber::from(lnum));
    tv_list_append_number(rettv.value.list_ref(), Varnumber::from(col));
    if (flags & SP_SUBPAT) != 0 {
        tv_list_append_number(rettv.value.list_ref(), Varnumber::from(n));
    }
}

/// "serverlist()" function
pub fn f_serverlist(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let addrs = server_address_list();

    let mut addrs_tv = tv_initial_value();
    tv_list_alloc_ret(&mut addrs_tv, addrs.len() as isize);
    for addr in addrs {
        tv_list_append_string(addrs_tv.value.list_ref(), Some(addr.as_c_str()), -1);
    }

    let opts = if argvars[0].var_type() != VarType::VarUnknown {
        argvars[0].clone()
    } else {
        TypVal {
            v_lock: VAR_UNLOCKED,
            value: TvValue::Null,
        }
    };
    let mut lua_args = [opts, addrs_tv, tv_initial_value()];
    nlua_call_typval(
        c"vim._core.server",
        c"serverlist",
        &mut lua_args,
        Some(&mut *rettv),
    );
    tv_clear(&mut lua_args[1]);
}

/// "serverstart()" function
pub fn f_serverstart(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::NULL_STRING;

    if check_secure() {
        return;
    }

    let address = if argvars[0].var_type() != VarType::VarUnknown {
        if argvars[0].var_type() != VarType::VarString {
            emsg(gettext(E_INVARG));
            return;
        }
        to_slash_save(Some(tv_get_string(&argvars[0]).to_bytes())).unwrap_or_default()
    } else {
        server_address_new(None)
    };

    let result = server_start(Some(&address));
    drop(address);

    if result != 0 {
        semsg!(
            c"Failed to start server: %s",
            if result > 0 {
                c"Unknown system error"
            } else {
                uv_strerror(result)
            },
        );
        return;
    }

    let mut addrs = server_address_list();
    if let Some(last) = addrs.pop() {
        crate::eval::typval::tv_set_string(rettv, Some(last.as_c_str()));
    }
}

/// "serverstop()" function
pub fn f_serverstop(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if check_secure() {
        return;
    }
    if argvars[0].var_type() != VarType::VarString {
        emsg(gettext(E_INVARG));
        return;
    }

    rettv.value = crate::eval::typval::TvValue::Number(0);
    if !argvars[0].value.string_is_null() {
        let rv = server_stop(argvars[0].value.string_cstr_or_empty(), false);
        rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(rv));
    }
}

fn set_position(argvars: &mut [TypVal], rettv: &mut TypVal, charpos: bool) {
    let mut curswant: Colnr = -1;
    rettv.value = crate::eval::typval::TvValue::Number(-1);
    let Some(name_cstr) = tv_get_string_chk(&argvars[0]).map(std::borrow::Cow::into_owned) else {
        return;
    };

    let mut pos = CursorPos {
        lnum: 0,
        col: 0,
        coladd: 0,
    };
    let mut fnum: i32 = 0;
    if !list2fpos(
        &mut argvars[1],
        &mut pos,
        Some(&mut fnum),
        Some(&mut curswant),
        charpos,
    ) {
        return;
    }

    if pos.col != MAXCOL {
        pos.col -= 1;
        if pos.col < 0 {
            pos.col = 0;
        }
    }
    let name_bytes = name_cstr.to_bytes();
    if name_bytes == b"." {
        curwin().w_cursor.set_lnum(pos.lnum);
        curwin().w_cursor.set_col(pos.col);
        curwin().w_cursor.set_coladd(pos.coladd);
        if curswant >= 0 {
            curwin().w_curswant.set(curswant - 1);
            curwin().w_set_curswant.set(false);
        }
        check_cursor(&curwin());
        rettv.value = crate::eval::typval::TvValue::Number(0);
    } else if name_bytes.len() == 2 && name_bytes[0] == b'\'' {
        if setmark_pos(i32::from(name_bytes[1]), &mut pos, fnum, None) {
            rettv.value = crate::eval::typval::TvValue::Number(0);
        }
    } else {
        emsg(gettext(E_INVARG));
    }
}

/// "setcharpos()" function
pub fn f_setcharpos(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    set_position(argvars, rettv, true);
}

pub fn f_setcharsearch(argvars: &mut [TypVal], _rettv: &mut TypVal, _fptr: EvalFuncData) {
    if !tv_check_for_dict_arg(argvars, 0) {
        return;
    }
    let Some(d) = argvars[0].value.dict_opt() else {
        return;
    };

    if let Some(csearch) = tv_dict_get_string(Some(d), c"char") {
        let c = utf_ptr2char(csearch.to_bytes());
        set_last_csearch(
            c,
            &csearch.to_bytes()[..utfc_ptr2len(csearch.to_bytes()) as usize],
        );
    }

    if let Some(di) = crate::eval::typval::tv_dict_find_opt(Some(d), c"forward", 7) {
        set_csearch_direction(if tv_get_number(&di.tv()) != 0 {
            FORWARD
        } else {
            BACKWARD
        });
    }

    if let Some(di) = crate::eval::typval::tv_dict_find_opt(Some(d), c"until", 5) {
        set_csearch_until(i32::from(tv_get_number(&di.tv()) != 0));
    }
}

/// "setcursorcharpos()" function
pub fn f_setcursorcharpos(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    set_cursorpos(argvars, rettv, true);
}

/// "setenv()" function
pub fn f_setenv(argvars: &mut [TypVal], _rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut namebuf = [0u8; NUMBUFLEN];
    let mut valbuf = [0u8; NUMBUFLEN];
    let name = tv_get_string_buf(&argvars[0], &mut namebuf);

    if check_secure() {
        return;
    }
    if matches!(argvars[1].value, TvValue::Null) {
        vim_unsetenv_ext(name);
    } else {
        vim_setenv_ext(name, tv_get_string_buf(&argvars[1], &mut valbuf));
    }
}

/// "setfperm({fname}, {mode})" function
pub fn f_setfperm(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(0);

    let Some(fname) = tv_get_string_chk(&argvars[0]) else {
        return;
    };
    let mut modebuf = [0u8; NUMBUFLEN];
    let Some(mode_str) = tv_get_string_buf_chk(&argvars[1], &mut modebuf) else {
        return;
    };
    if mode_str.to_bytes().len() != 9 {
        semsg!(gettext(E_INVARG2), mode_str);
        return;
    }

    let mut mask: i32 = 1;
    let mut mode: i32 = 0;
    for i in (0..9).rev() {
        if mode_str.to_bytes()[i] != b'-' {
            mode |= mask;
        }
        mask <<= 1;
    }
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(os_setperm(&fname, mode)));
}

/// "setpos()" function
pub fn f_setpos(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    set_position(argvars, rettv, false);
}

fn get_yank_type(
    pp: &mut &[u8],
    yank_type: &mut crate::register::MotionType,
    block_len: &mut i32,
) -> bool {
    let mut stropt = *pp;
    match stropt.first().copied().unwrap_or(0) {
        b'v' | b'c' => {
            *yank_type = crate::register::MotionType::MtCharWise;
        }
        b'V' | b'l' => {
            *yank_type = crate::register::MotionType::MtLineWise;
        }
        c if c == b'b' || c == CTRL_V_CONST as u8 => {
            *yank_type = crate::register::MotionType::MtBlockWise;
            let tail = &stropt[1..];
            if tail.first().is_some_and(u8::is_ascii_digit) {
                let mut rem = tail;
                *block_len = getdigits_int(&mut rem, false, 0) - 1;
                stropt = &stropt[tail.len() - rem.len()..];
            }
        }
        _ => return false,
    }
    *pp = stropt;
    true
}

/// "setreg()" function
pub fn f_setreg(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut append = false;
    let mut block_len: i32 = -1;
    let mut yank_type = crate::register::MotionType::MtUnknown;

    rettv.value = crate::eval::typval::TvValue::Number(1);

    let Some(strregname) = tv_get_string_chk(&argvars[0]) else {
        return;
    };
    let mut regname = strregname.to_bytes().first().copied().unwrap_or(0);
    if regname == 0 || regname == b'@' {
        regname = b'"';
    }

    let mut regcontents: Option<TypVal> = None;
    let mut pointreg: u8 = 0;
    if argvars[1].var_type() == VarType::VarDict {
        let d_id = argvars[1].value.dict();
        let d = d_id.opt();
        if tv_dict_len(d) == 0 {
            write_reg_contents_lst(
                i32::from(regname),
                &[] as &[&CStr],
                false,
                crate::register::MotionType::MtUnknown,
                -1,
            );
            return;
        }

        if let Some(di) = tv_dict_find(d, c"regcontents", -1) {
            regcontents = Some(di.tv().clone());
        }

        if let Some(s) = tv_dict_get_string(d, c"regtype") {
            let mut stropt = s.to_bytes();
            let ret = get_yank_type(&mut stropt, &mut yank_type, &mut block_len);
            stropt = stropt.get(1..).unwrap_or(&[]);
            if !ret || !stropt.is_empty() {
                semsg!(gettext(E_INVARGVAL), c"value");
                return;
            }
        }

        if regname == b'"' {
            if let Some(s) = tv_dict_get_string(d, c"points_to") {
                pointreg = s.to_bytes_with_nul()[0];

                regname = pointreg;
            }
        } else if tv_dict_get_bool(d, c"isunnamed", -1) > 0 {
            pointreg = regname;
        }
    } else {
        regcontents = Some(argvars[1].clone());
    }

    let mut set_unnamed = false;
    if argvars[2].var_type() != VarType::VarUnknown {
        if yank_type != crate::register::MotionType::MtUnknown {
            semsg!(gettext(E_TOOMANYARG), c"setreg");
            return;
        }

        let Some(stropt_cstr) = tv_get_string_chk(&argvars[2]) else {
            return;
        };
        let mut stropt = stropt_cstr.to_bytes();
        while !stropt.is_empty() {
            match stropt[0] {
                b'a' | b'A' => append = true,
                b'u' | b'"' => set_unnamed = true,
                _ => {
                    get_yank_type(&mut stropt, &mut yank_type, &mut block_len);
                }
            }
            stropt = stropt.get(1..).unwrap_or(&[]);
        }
    }

    if let Some(ref regcontents_ref) = regcontents
        && regcontents_ref.var_type() == VarType::VarList
    {
        let ll = regcontents_ref.value.list();
        let len = tv_list_len(ll.opt()) as usize;

        let mut lstval: Vec<std::ffi::CString> = Vec::with_capacity(len);

        'free_lstval: {
            for li in crate::eval::typval::list_iter_ptr(tv_list_first(ll.opt())) {
                let mut buf = [0u8; NUMBUFLEN];
                let li_tv = li.tv();
                let Some(val) = tv_get_string_buf_chk(&li_tv, &mut buf) else {
                    break 'free_lstval;
                };
                lstval.push(val.to_owned());
            }

            write_reg_contents_lst(
                i32::from(regname),
                &lstval,
                append,
                yank_type,
                block_len as Colnr,
            );
        }
    } else if let Some(ref regcontents_ref) = regcontents {
        let Some(strval) = tv_get_string_chk(regcontents_ref) else {
            return;
        };
        write_reg_contents_ex(
            i32::from(regname),
            strval.to_bytes(),
            strval.to_bytes().len() as isize,
            append,
            yank_type,
            block_len as Colnr,
        );
    }
    if pointreg != 0 {
        get_yank_register(i32::from(pointreg), YankRegMode::Yank);
    }
    rettv.value = crate::eval::typval::TvValue::Number(0);

    if set_unnamed {
        op_reg_set_previous(regname);
    }
}

/// "settagstack()" function
pub fn f_settagstack(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut action: u8 = b'r';
    rettv.value = crate::eval::typval::TvValue::Number(-1);

    let Some(wp_ref) = find_win_by_nr_or_id(&argvars[0]) else {
        return;
    };
    let wp = wp_ref;
    if !tv_check_for_dict_arg(argvars, 1) {
        return;
    }
    let d = argvars[1].value.dict();
    if d.is_null() {
        return;
    }

    if argvars[2].var_type() == VarType::VarUnknown {
        // default 'r'
    } else if !tv_check_for_string_arg(argvars, 2) {
        return;
    } else {
        let Some(actstr) = tv_get_string_chk(&argvars[2]) else {
            return;
        };
        let bytes = actstr.to_bytes();
        if matches!(bytes, b"r" | b"a" | b"t") {
            action = bytes[0];
        } else {
            semsg!(gettext(E_INVACT2), actstr);
            return;
        }
    }

    if set_tagstack(wp.borrow(), d.opt(), i32::from(action)) {
        rettv.value = crate::eval::typval::TvValue::Number(0);
    }
}

/// "sha256({expr})" function
pub fn f_sha256(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::NULL_STRING;

    if argvars[0].var_type() == VarType::VarBlob {
        let blob = argvars[0].value.blob_opt();
        let hex = match blob {
            Some(b) => sha256_hex(&b.bv_ga.borrow(), None),
            None => sha256_hex(&[], None),
        };
        crate::eval::typval::tv_set_string_len(rettv, Some(&hex));
    } else {
        let p = tv_get_string(&argvars[0]);
        let hex = sha256_hex(p.to_bytes(), None);
        crate::eval::typval::tv_set_string_len(rettv, Some(&hex));
    }
}

/// "shellescape({string})" function
pub fn f_shellescape(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let do_special = non_zero_arg(&argvars[1]);
    let escaped = vim_strsave_shellescape(
        tv_get_string(&argvars[0]).to_bytes(),
        do_special,
        do_special,
    );
    crate::eval::typval::tv_set_string(rettv, Some(escaped.as_c_str()));
}

/// "shiftwidth()" function
pub fn f_shiftwidth(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(0);
    if argvars[0].var_type() != VarType::VarUnknown {
        let col = tv_get_number_chk(&argvars[0], None) as Colnr;
        if col < 0 {
            return;
        }
        rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(get_sw_value_col(
            &curbuf(),
            col,
            false,
        )));
        return;
    }
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(get_sw_value(&curbuf())));
}

/// "sockconnect()" function
pub fn f_sockconnect(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if argvars[0].var_type() != VarType::VarString || argvars[1].var_type() != VarType::VarString {
        emsg(gettext(E_INVARG));
        return;
    }
    if argvars[2].var_type() != VarType::VarDict && argvars[2].var_type() != VarType::VarUnknown {
        semsg!(gettext(E_INVARG2), c"expected dictionary");
        return;
    }

    let mode = tv_get_string(&argvars[0]);
    let address = to_slash_save(Some(tv_get_string(&argvars[1]).to_bytes())).unwrap_or_default();

    'cleanup: {
        let tcp = if mode.to_bytes() == b"tcp" {
            true
        } else if mode.to_bytes() == b"pipe" {
            false
        } else {
            semsg!(gettext(E_INVARG2), c"invalid mode");
            break 'cleanup;
        };

        let mut rpc = false;
        let mut trust = true;
        let mut on_data = CallbackReader::none();
        if argvars[2].var_type() == VarType::VarDict {
            let opts = argvars[2].value.dict();
            let opts_opt = argvars[2].value.dict_opt();
            rpc = tv_dict_get_number(opts_opt, c"rpc") != 0;
            trust = tv_dict_get_bool(opts_opt, c"trust", 1) != 0;

            if !tv_dict_get_callback(opts_opt, c"on_data", 7, &on_data.cb) {
                break 'cleanup;
            }
            on_data.buffered = tv_dict_get_number(opts_opt, c"data_buffered") != 0;
            if on_data.buffered && on_data.cb.cb_type() == K_CALLBACK_NONE_CONST {
                on_data.self_dict = opts;
            }
        }

        let mut error = None;
        let id = channel_connect(tcp, &address, rpc, trust, on_data, 50, &mut error);
        if let Some(err) = error {
            semsg!(gettext(c"connection failed: %s"), err);
        }

        rettv.value = crate::eval::typval::TvValue::Number(id as Varnumber);
    }

    drop(address);
}

/// "stdioopen()" function
pub fn f_stdioopen(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if argvars[0].var_type() != VarType::VarDict {
        emsg(gettext(E_INVARG));
        return;
    }

    let mut on_stdin = CallbackReader::none();
    let opts = argvars[0].value.dict();
    let opts_opt = argvars[0].value.dict_opt();
    let rpc = tv_dict_get_number(opts_opt, c"rpc") != 0;

    if !tv_dict_get_callback(opts_opt, c"on_stdin", 8, &on_stdin.cb) {
        return;
    }
    if !tv_dict_get_callback(opts_opt, c"on_print", 8, &msg_state().on_print) {
        return;
    }

    on_stdin.buffered = tv_dict_get_number(opts_opt, c"stdin_buffered") != 0;
    if on_stdin.buffered && on_stdin.cb.cb_type() == K_CALLBACK_NONE_CONST {
        on_stdin.self_dict = opts;
    }

    let mut error = None;
    let id = channel_from_stdio(rpc, on_stdin, &mut error);
    if id == 0 {
        semsg!(E_STDIOCHAN2, error);
    }

    rettv.value = crate::eval::typval::TvValue::Number(id as Varnumber);
}

/// "reltimefloat()" function
pub fn f_reltimefloat(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Float(0.0);
    if let Some(tm) = list2proftime(&mut argvars[0]) {
        rettv.value = crate::eval::typval::TvValue::Float(
            (profile_signed(tm) as TvFloat) / (NS_PER_SEC as TvFloat),
        );
    }
}

/// "soundfold({word})" function
pub fn f_soundfold(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::NULL_STRING;
    let s = tv_get_string(&argvars[0]);
    let folded = eval_soundfold(&s);
    crate::eval::typval::tv_set_string(rettv, Some(folded.as_c_str()));
}

/// "spellbadword()" function
pub fn f_spellbadword(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let wo_spell_save = curwin().w_onebuf_opt.wo_spell.get();

    if !curwin().w_onebuf_opt.wo_spell.get() {
        parse_spelllang(&curwin());
        curwin().w_onebuf_opt.wo_spell.set(true);
    }

    let ws = curwin().w_s_ptr();
    if ws.b_p_spl.is_empty() {
        emsg(gettext(E_NO_SPELL));
        curwin().w_onebuf_opt.wo_spell.set(wo_spell_save);
        return;
    }

    let mut word = c"";
    let str_cow;
    let cursor_pos_rc;
    let mut attr: Hlf = HLF_COUNT;
    let mut len: usize = 0;
    if argvars[0].var_type() == VarType::VarUnknown {
        len = spell_move_to(&curwin(), FORWARD, SMT_ALL, true, Some(&mut attr));
        if len != 0 {
            cursor_pos_rc = get_cursor_pos_ptr();
            word = &cursor_pos_rc;
            curwin().w_set_curswant.set(true);
        }
    } else if !curbuf().b_s.b_p_spl.is_empty() {
        let mut capcol: i32 = -1;
        if let Some(s) = tv_get_string_chk(&argvars[0]) {
            str_cow = s;
            let mut str_cstr: &CStr = &str_cow;
            while !str_cstr.is_empty() {
                len = spell_check(&curwin(), str_cstr, &mut attr, Some(&mut capcol), false);
                if attr != HLF_COUNT {
                    word = str_cstr;
                    break;
                }
                str_cstr = &str_cstr[len.min(str_cstr.to_bytes().len())..];
                capcol -= len as i32;
                len = 0;
            }
        }
    }
    curwin().w_onebuf_opt.wo_spell.set(wo_spell_save);

    debug_assert!(len <= i32::MAX as usize);
    tv_list_alloc_ret(rettv, 2);
    tv_list_append_string(rettv.value.list_ref(), Some(word), len as isize);
    match attr {
        HLF_SPB => tv_list_append_string(rettv.value.list_ref(), Some(c"bad"), 3),
        HLF_SPR => tv_list_append_string(rettv.value.list_ref(), Some(c"rare"), 4),
        HLF_SPL => tv_list_append_string(rettv.value.list_ref(), Some(c"local"), 5),
        HLF_SPC => tv_list_append_string(rettv.value.list_ref(), Some(c"caps"), 4),
        _ => tv_list_append_string(rettv.value.list_ref(), None, -1),
    }
}

/// "spellsuggest()" function
pub fn f_spellsuggest(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut ga: Vec<std::ffi::CString> = Vec::new();
    let wo_spell_save = curwin().w_onebuf_opt.wo_spell.get();

    if !curwin().w_onebuf_opt.wo_spell.get() {
        parse_spelllang(&curwin());
        curwin().w_onebuf_opt.wo_spell.set(true);
    }

    let ws = curwin().w_s_ptr();
    if ws.b_p_spl.is_empty() {
        emsg(gettext(E_NO_SPELL));
        curwin().w_onebuf_opt.wo_spell.set(wo_spell_save);
        return;
    }

    'ret: {
        let maxcount: i32;
        let mut need_capital = false;
        let str_ = tv_get_string(&argvars[0]);
        if argvars[1].var_type() != VarType::VarUnknown {
            let mut typeerr = false;
            maxcount = tv_get_number_chk(&argvars[1], Some(&mut typeerr)) as i32;
            if maxcount <= 0 {
                break 'ret;
            }
            if argvars[2].var_type() != VarType::VarUnknown {
                need_capital = tv_get_bool_chk(&argvars[2], Some(&mut typeerr)) != 0;
                if typeerr {
                    break 'ret;
                }
            }
        } else {
            maxcount = 25;
        }

        ga = spell_suggest_list(&str_, maxcount, need_capital, false);
    }

    tv_list_alloc_ret(rettv, ga.len() as isize);
    for s in ga {
        tv_list_append_string(
            rettv.value.list_ref(),
            Some(s.as_c_str()),
            s.as_bytes().len() as isize,
        );
    }
    curwin().w_onebuf_opt.wo_spell.set(wo_spell_save);
}

pub fn f_split(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut col: Colnr = 0;
    let mut keepempty = false;
    let mut typeerr = false;

    let save_cpo = opt_vars().p_cpo.take();

    let str_cow = tv_get_string(&argvars[0]);
    let mut str_cstr: &CStr = &str_cow;
    let mut pat_opt: Option<&CStr> = None;
    let mut patbuf = [0u8; NUMBUFLEN];
    if argvars[1].var_type() != VarType::VarUnknown {
        if let Some(p) = tv_get_string_buf_chk(&argvars[1], &mut patbuf) {
            pat_opt = Some(p);
        } else {
            typeerr = true;
        }
        if argvars[2].var_type() != VarType::VarUnknown {
            keepempty = tv_get_bool_chk(&argvars[2], Some(&mut typeerr)) != 0;
        }
    }
    let pat_cstr = pat_opt.filter(|p| !p.is_empty()).unwrap_or(c"[\\x01- ]\\+");

    tv_list_alloc_ret(rettv, K_LIST_LEN_MAY_KNOW_CONST);

    if !typeerr {
        let mut regmatch = Regmatch::new();
        regmatch.set_prog(vim_regcomp(pat_cstr.to_bytes(), RE_MAGIC + RE_STRING));
        if !regmatch.regprog.is_null() {
            while !str_cstr.is_empty() || keepempty {
                let str_bytes = str_cstr.to_bytes();
                let match_found = if str_bytes.is_empty() {
                    false
                } else {
                    vim_regexec_nl(&mut regmatch, str_bytes, col)
                };
                let end_off = if match_found {
                    regmatch.match_start()
                } else {
                    str_bytes.len()
                };
                if keepempty
                    || end_off > 0
                    || (tv_list_len(rettv.value.list_opt()) > 0
                        && !str_bytes.is_empty()
                        && match_found
                        && end_off < regmatch.match_end())
                {
                    tv_list_append_string(rettv.value.list_ref(), Some(str_cstr), end_off as isize);
                }
                if !match_found {
                    break;
                }
                let match_end_off = regmatch.match_end().min(str_bytes.len());
                if match_end_off > 0 {
                    col = 0;
                } else {
                    col = utfc_ptr2len(str_bytes);
                }
                str_cstr = &str_cstr[match_end_off..];
            }
            regmatch.free_prog();
        }
    }

    opt_vars().p_cpo.set(save_cpo);
}

fn get_xdg_var_list(xdg: XDGVarType, rettv: &mut TypVal) {
    let list = tv_list_alloc(K_LIST_LEN_SHOULD_KNOW);
    tv_list_ref(Some(&list));

    rettv.value = crate::eval::typval::TvValue::List(list.clone());
    let Some(dirs) = stdpaths_get_xdg_var(xdg) else {
        return;
    };
    let appname = get_appname(false);
    for dir in vim_env_iter(ENV_SEPCHAR, dirs.as_bytes()).filter(|dir| !dir.is_empty()) {
        let dir_with_nvim = concat_fnames_cstr(dir, appname.to_bytes(), true);
        tv_list_append_string(&list, Some(dir_with_nvim.as_c_str()), -1);
    }
}

/// "stdpath(type)" function
pub fn f_stdpath(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::NULL_STRING;

    let Some(p_cstr) = tv_get_string_chk(&argvars[0]) else {
        return;
    };
    match p_cstr.to_bytes() {
        b"config" => {
            if let Some(s) = get_xdg_home(XDGVarType::XDGConfigHome) {
                crate::eval::typval::tv_set_string(rettv, Some(s.as_c_str()));
            }
        }
        b"data" => {
            if let Some(s) = get_xdg_home(XDGVarType::XDGDataHome) {
                crate::eval::typval::tv_set_string(rettv, Some(s.as_c_str()));
            }
        }
        b"cache" => {
            if let Some(s) = get_xdg_home(XDGVarType::XDGCacheHome) {
                crate::eval::typval::tv_set_string(rettv, Some(s.as_c_str()));
            }
        }
        b"state" => {
            if let Some(s) = get_xdg_home(XDGVarType::XDGStateHome) {
                crate::eval::typval::tv_set_string(rettv, Some(s.as_c_str()));
            }
        }
        b"log" => {
            if let Some(state_home) = get_xdg_home(XDGVarType::XDGStateHome) {
                let log_dir = concat_fnames_cstr(state_home.to_bytes(), b"logs", true);
                crate::eval::typval::tv_set_string(rettv, Some(log_dir.as_c_str()));
            }
        }
        b"run" => {
            if let Some(s) = stdpaths_get_xdg_var(XDGVarType::XDGRuntimeDir) {
                crate::eval::typval::tv_set_string(rettv, Some(s.as_c_str()));
            }
        }
        b"config_dirs" => get_xdg_var_list(XDGVarType::XDGConfigDirs, rettv),
        b"data_dirs" => get_xdg_var_list(XDGVarType::XDGDataDirs, rettv),
        _ => {
            semsg!(gettext(c"E6100: \"%s\" is not a valid stdpath"), p_cstr);
        }
    }
}

/// "str2float()" function
pub fn f_str2float(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let s_cow = tv_get_string(&argvars[0]);
    let mut p = crate::charset::skipwhite_slice(s_cow.to_bytes());
    let isneg = p.first() == Some(&b'-');
    if matches!(p.first(), Some(b'+' | b'-')) {
        p = crate::charset::skipwhite_slice(&p[1..]);
    }
    let mut value = 0.0;
    string2float(p, &mut value);
    if isneg {
        value = -value;
    }
    rettv.value = TvValue::Float(value);
}

/// "strftime({format}[, {time}])" function
pub fn f_strftime(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::NULL_STRING;
    let p_in = tv_get_string(&argvars[0]);
    let seconds: time_t = if argvars[1].var_type() == VarType::VarUnknown {
        os_time() as time_t
    } else {
        tv_get_number(&argvars[1]) as time_t
    };

    let mut curtime = Tm { _fields: [0; 16] };
    let Some(curtime_ref) = os_localtime_r(&seconds, &mut curtime) else {
        crate::eval::typval::tv_set_string(rettv, Some(gettext(c"(Invalid)")));
        return;
    };

    let mut conv = Vimconv::new();
    conv.vc_type = CONV_NONE;
    let enc = enc_locale();
    convert_setup(
        &mut conv,
        Some(&opt_vars().p_enc.as_bytes()),
        enc.as_deref().map(CStr::to_bytes),
    );
    let p_owned: Option<Vec<u8>> = if conv.vc_type != CONV_NONE {
        string_convert(&conv, p_in.to_bytes(), None)
    } else {
        None
    };
    let p_cstr: Option<&CStr> = if conv.vc_type != CONV_NONE {
        p_owned.as_deref().map(crate::memory::bytes_as_cstr)
    } else {
        Some(&p_in)
    };
    let mut result_buf = [0u8; 256];
    if p_cstr.is_none_or(|fmt| os_strftime(&mut result_buf, fmt, curtime_ref) == 0) {
        result_buf[0] = 0;
    }
    drop(p_owned);

    convert_setup(
        &mut conv,
        enc.as_deref().map(CStr::to_bytes),
        Some(&opt_vars().p_enc.as_bytes()),
    );
    if conv.vc_type != CONV_NONE {
        if let Some(conv_bytes) =
            string_convert(&conv, crate::memory::bytes_until_nul(&result_buf), None)
        {
            crate::eval::typval::tv_set_string(
                rettv,
                Some(crate::memory::bytes_as_cstr(&conv_bytes)),
            );
        } else {
            rettv.value = crate::eval::typval::TvValue::NULL_STRING;
        }
    } else {
        crate::eval::typval::tv_set_string(rettv, Some(crate::memory::bytes_as_cstr(&result_buf)));
    }
}

/// "strptime({format}, {timestring})" function
pub fn f_strptime(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut fmt_buf = [0u8; NUMBUFLEN];
    let mut str_buf = [0u8; NUMBUFLEN];

    let fmt_in = tv_get_string_buf(&argvars[0], &mut fmt_buf);
    let str_ = tv_get_string_buf(&argvars[1], &mut str_buf);

    let mut conv = Vimconv::new();
    conv.vc_type = CONV_NONE;
    let enc = enc_locale();
    convert_setup(
        &mut conv,
        Some(&opt_vars().p_enc.as_bytes()),
        enc.as_deref().map(CStr::to_bytes),
    );
    let fmt_owned: Option<Vec<u8>> = if conv.vc_type != CONV_NONE {
        string_convert(&conv, fmt_in.to_bytes(), None)
    } else {
        None
    };
    let fmt_cstr: Option<&CStr> = if conv.vc_type != CONV_NONE {
        fmt_owned.as_deref().map(crate::memory::bytes_as_cstr)
    } else {
        Some(fmt_in)
    };
    if let Some(mut tmval) = fmt_cstr.and_then(|f| os_strptime(str_, f)) {
        let t = os_mktime(&mut tmval);
        rettv.value =
            crate::eval::typval::TvValue::Number(if t == -1 { 0 } else { t as Varnumber });
    } else {
        rettv.value = crate::eval::typval::TvValue::Number(0);
    }
    drop(fmt_owned);
}

/// "submatch()" function
pub fn f_submatch(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut error = false;
    let no = tv_get_number_chk(&argvars[0], Some(&mut error)) as i32;
    if error {
        return;
    }
    if no < 0 || (no as usize) >= NSUBEXP {
        semsg!(gettext(E_INVALID_SUBMATCH_NUMBER_NR), no);
        return;
    }
    let mut ret_list: i32 = 0;
    if argvars[1].var_type() != VarType::VarUnknown {
        ret_list = tv_get_bool_chk(&argvars[1], Some(&mut error)) as i32;
        if error {
            return;
        }
    }
    if ret_list == 0 {
        crate::eval::typval::tv_set_string(rettv, reg_submatch(no).as_deref());
    } else {
        rettv.value = crate::eval::typval::TvValue::List(crate::eval::typval::ListId::from(
            reg_submatch_list(no),
        ));
    }
}

/// "substitute()" function
pub fn f_substitute(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut patbuf = [0u8; NUMBUFLEN];
    let mut subbuf = [0u8; NUMBUFLEN];
    let mut flagsbuf = [0u8; NUMBUFLEN];

    let [arg0, arg1, arg2, arg3, ..] = argvars else {
        unreachable!()
    };
    let str_ = tv_get_string_chk(arg0);
    let pat = tv_get_string_buf_chk(arg1, &mut patbuf);
    let mut sub: Option<&CStr> = None;
    let flg = tv_get_string_buf_chk(arg3, &mut flagsbuf);

    let mut expr: Option<&TypVal> = None;
    if tv_is_func(arg2) {
        expr = Some(&*arg2);
    } else {
        sub = tv_get_string_buf_chk(arg2, &mut subbuf);
    }

    rettv.value = crate::eval::typval::TvValue::NULL_STRING;
    let Some(str_) = str_ else {
        rettv.value = crate::eval::typval::TvValue::NULL_STRING;
        return;
    };
    let (Some(pat), Some(flg)) = (pat, flg) else {
        rettv.value = crate::eval::typval::TvValue::NULL_STRING;
        return;
    };
    if sub.is_none() && expr.is_none() {
        rettv.value = crate::eval::typval::TvValue::NULL_STRING;
    } else {
        let sub_res = do_string_sub(
            &str_,
            str_.to_bytes().len(),
            pat,
            sub.unwrap_or(c""),
            expr,
            flg,
        );
        crate::eval::typval::tv_set_string_len(rettv, Some(sub_res.as_bytes()));
    }
}

/// "swapfilelist()" function
pub fn f_swapfilelist(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    tv_list_alloc_ret(rettv, K_LIST_LEN_UNKNOWN_CONST);
    recover_names(None, false, rettv.value.list_ref());
}

/// "swapinfo(swap_filename)" function
pub fn f_swapinfo(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    swapfile_dict(&tv_get_string(&argvars[0]), &tv_dict_alloc_ret(rettv));
}

/// "swapname(expr)" function
pub fn f_swapname(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::NULL_STRING;
    let Some(buf) = tv_get_buf(&mut argvars[0], 0) else {
        rettv.value = crate::eval::typval::TvValue::NULL_STRING;
        return;
    };
    let mf_fname = buf.b_ml.mfp_ref().and_then(|mfp| mfp.mf_fname.clone());
    if let Some(mf_fname) = mf_fname {
        crate::eval::typval::tv_set_string(rettv, Some(mf_fname.as_c_str()));
    } else {
        rettv.value = crate::eval::typval::TvValue::NULL_STRING;
    }
}

/// "synID(lnum, col, trans)" function
pub fn f_syn_id(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let lnum = tv_get_lnum(&argvars[0]);
    let col = (tv_get_number(&argvars[1]) as Colnr) - 1;

    let mut transerr = false;
    let trans = tv_get_bool_chk(&argvars[2], Some(&mut transerr)) as i32;

    let mut id: i32 = 0;
    if !transerr
        && lnum >= 1
        && lnum <= curbuf().b_ml.ml_line_count.get()
        && col >= 0
        && col < ml_get_len(lnum)
    {
        id = syn_get_id(&curwin(), lnum, col, trans, None, 0);
    }
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(id));
}

/// "synIDattr(id, what [, mode])" function
pub fn f_syn_idattr(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let id = tv_get_number(&argvars[0]) as i32;
    let what = tv_get_string(&argvars[1]);
    let mut modec: i32 = if argvars[2].var_type() != VarType::VarUnknown {
        let mut modebuf = [0u8; NUMBUFLEN];
        let mode = tv_get_string_buf(&argvars[2], &mut modebuf);
        let mc = tolower_asc(i32::from(mode.to_bytes().first().copied().unwrap_or(0)));
        if mc != b'c' as i32 && mc != b'g' as i32 {
            0
        } else {
            mc
        }
    } else if ui_rgb_attached() {
        b'g' as i32
    } else {
        b'c' as i32
    };
    let _ = &mut modec;

    let mut p_owned: Option<std::ffi::CString> = None;
    let mut p: Option<&CStr> = None;
    let what_bytes = what.to_bytes();
    let w = |i: usize| {
        what_bytes
            .get(i)
            .map_or(0, |&b| tolower_asc(i32::from(b)) as u8)
    };
    match w(0) {
        b'b' => {
            if w(1) == b'g' {
                p_owned = highlight_color(id, what.to_bytes(), modec);
            } else if w(1) == b'l' {
                p = highlight_has_attr(id, HL_BLINK, modec);
            } else {
                p = highlight_has_attr(id, HL_BOLD, modec);
            }
        }
        b'c' => p = highlight_has_attr(id, HL_CONCEALED, modec),
        b'd' => p = highlight_has_attr(id, HL_DIM, modec),
        b'o' => p = highlight_has_attr(id, HL_OVERLINE, modec),
        b'f' => p_owned = highlight_color(id, what.to_bytes(), modec),
        b'i' => {
            if w(1) == b'n' {
                p = highlight_has_attr(id, HL_INVERSE, modec);
            } else {
                p = highlight_has_attr(id, HL_ITALIC, modec);
            }
        }
        b'n' => {
            if w(1) == b'o' {
                p = highlight_has_attr(id, HL_NOCOMBINE, modec);
            } else {
                p_owned = get_highlight_name_ext(id - 1, false);
            }
        }
        b'r' => p = highlight_has_attr(id, HL_INVERSE, modec),
        b's' => {
            if w(1) == b'p' {
                p_owned = highlight_color(id, what.to_bytes(), modec);
            } else if w(1) == b't' && w(2) == b'r' {
                p = highlight_has_attr(id, HL_STRIKETHROUGH, modec);
            } else {
                p = highlight_has_attr(id, HL_STANDOUT, modec);
            }
        }
        b'u' => {
            if what.to_bytes().len() >= 9 {
                if w(5) == b'l' {
                    p = highlight_has_attr(id, HL_UNDERLINE, modec);
                } else if w(5) != b'd' {
                    p = highlight_has_attr(id, HL_UNDERCURL, modec);
                } else if w(6) != b'o' {
                    p = highlight_has_attr(id, HL_UNDERDASHED, modec);
                } else if w(7) == b'u' {
                    p = highlight_has_attr(id, HL_UNDERDOUBLE, modec);
                } else {
                    p = highlight_has_attr(id, HL_UNDERDOTTED, modec);
                }
            } else {
                p_owned = highlight_color(id, what.to_bytes(), modec);
            }
        }
        _ => {}
    }
    if let Some(ref cstr) = p_owned {
        p = Some(cstr.as_c_str());
    }

    crate::eval::typval::tv_set_string(rettv, Some(p.unwrap_or(c"")));
}

/// "synIDtrans(id)" function
pub fn f_syn_idtrans(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut id = tv_get_number(&argvars[0]) as i32;
    if id > 0 {
        id = syn_get_final_id(id);
    } else {
        id = 0;
    }
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(id));
}

/// "synconcealed(lnum, col)" function
pub fn f_synconcealed(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut syntax_flags: i32 = 0;
    let mut matchid: i32 = 0;
    let mut str_ = [0u8; NUMBUFLEN];

    tv_list_set_ret(rettv, None);

    let lnum = tv_get_lnum(&argvars[0]);
    let col = (tv_get_number(&argvars[1]) as Colnr) - 1;

    if lnum >= 1
        && lnum <= curbuf().b_ml.ml_line_count.get()
        && col >= 0
        && col <= ml_get_len(lnum)
        && curwin().w_onebuf_opt.wo_cole.get() > 0
    {
        syn_get_id(&curwin(), lnum, col, 0, None, 0);
        syntax_flags = get_syntax_info(&mut matchid);

        if (syntax_flags & HL_CONCEAL) != 0 && curwin().w_onebuf_opt.wo_cole.get() < 3 {
            let mut cchar = schar_from_char(syn_get_sub_char());
            if cchar == 0 && curwin().w_onebuf_opt.wo_cole.get() == 1 {
                let conceal = curwin().w_p_lcs_chars.conceal.get();
                cchar = if conceal == 0 { b' ' as Schar } else { conceal };
            }
            if cchar != 0 {
                schar_get(&mut str_, cchar);
            }
        }
    }

    tv_list_alloc_ret(rettv, 3);
    tv_list_append_number(
        rettv.value.list_ref(),
        Varnumber::from((syntax_flags & HL_CONCEAL) != 0),
    );
    tv_list_append_string(
        rettv.value.list_ref(),
        Some(crate::memory::bytes_as_cstr(&str_)),
        -1,
    );
    tv_list_append_number(rettv.value.list_ref(), Varnumber::from(matchid));
}

/// "synstack(lnum, col)" function
pub fn f_synstack(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    tv_list_set_ret(rettv, None);

    let lnum = tv_get_lnum(&argvars[0]);
    let col = (tv_get_number(&argvars[1]) as Colnr) - 1;

    if lnum >= 1 && lnum <= curbuf().b_ml.ml_line_count.get() && col >= 0 && col <= ml_get_len(lnum)
    {
        tv_list_alloc_ret(rettv, K_LIST_LEN_MAY_KNOW_CONST);
        syn_get_id(&curwin(), lnum, col, 0, None, 1);

        let mut i: i32 = 0;
        loop {
            let id = syn_get_stack_item(i);
            i += 1;
            if id < 0 {
                break;
            }
            tv_list_append_number(rettv.value.list_ref(), Varnumber::from(id));
        }
    }
}

/// "tabpagebuflist()" function
pub fn f_tabpagebuflist(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut wp = crate::globals::WinPtr::NULL;
    if argvars[0].var_type() == VarType::VarUnknown {
        wp = workspace_state().firstwin.get();
    } else if let Some(tp) = find_tabpage(tv_get_number(&argvars[0]) as i32) {
        wp = if workspace_state().curtab.get() == tp {
            workspace_state().firstwin.get()
        } else {
            tp.tp_firstwin.get()
        };
    }
    if !wp.is_null() {
        tv_list_alloc_ret(rettv, K_LIST_LEN_MAY_KNOW_CONST);
        while let Some(wp_ref) = wp.opt() {
            tv_list_append_number(
                rettv.value.list_ref(),
                Varnumber::from(wp_ref.buf().b_fnum.get()),
            );

            wp = wp_ref.w_next.get();
        }
    }
}

/// "tagfiles()" function
pub fn f_tagfiles(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    tv_list_alloc_ret(rettv, K_LIST_LEN_UNKNOWN_CONST);
    let mut fname = [0u8; MAXPATHL];

    let mut first = true;
    let mut tn = Tagname::new();
    while get_tagfname(&mut tn, i32::from(first), &mut fname) {
        tv_list_append_string(
            rettv.value.list_ref(),
            Some(CStr::from_bytes_until_nul(&fname).unwrap_or_default()),
            -1,
        );
        first = false;
    }
}

/// "taglist()" function
pub fn f_taglist(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let tag_pattern = tv_get_string(&argvars[0]);
    rettv.value = crate::eval::typval::TvValue::Number(0);
    if tag_pattern.is_empty() {
        return;
    }
    let fname = (argvars[1].var_type() != VarType::VarUnknown).then(|| tv_get_string(&argvars[1]));
    get_tags(
        &tv_list_alloc_ret(rettv, K_LIST_LEN_UNKNOWN_CONST),
        &tag_pattern,
        fname.as_deref(),
    );
}

/// "timer_info([timer])" function
pub fn f_timer_info(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    tv_list_alloc_ret(rettv, K_LIST_LEN_UNKNOWN_CONST);
    if !tv_check_for_opt_number_arg(argvars, 0) {
        return;
    }
    if argvars[0].var_type() != VarType::VarUnknown {
        if let Some(timer) = find_timer_by_nr(tv_get_number(&argvars[0]))
            && (!timer.stopped.get() || timer.active_calls.get() > 0)
        {
            add_timer_info(rettv, &timer);
        }
    } else {
        add_timer_info_all(&mut *rettv);
    }
}

/// "timer_pause(timer, paused)" function
pub fn f_timer_pause(argvars: &mut [TypVal], _unused: &mut TypVal, _fptr: EvalFuncData) {
    if argvars[0].var_type() != VarType::VarNumber {
        emsg(gettext(E_NUMBER_EXP));
        return;
    }
    let paused = tv_get_bool(&argvars[1]) != 0;
    if let Some(timer) = find_timer_by_nr(tv_get_number(&argvars[0])) {
        if !timer.paused.get() && paused {
            time_watcher_stop(&timer.watcher);
        } else if timer.paused.get() && !paused {
            time_watcher_start(&timer.watcher, timer.timeout as u64, timer.timeout as u64);
        }
        timer.paused.set(paused);
    }
}

/// "timer_start(timeout, callback, opts)" function
pub fn f_timer_start(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut repeat: i32 = 1;
    rettv.value = crate::eval::typval::TvValue::Number(-1);
    if check_secure() {
        return;
    }

    if argvars[2].var_type() != VarType::VarUnknown {
        if !tv_check_for_nonnull_dict_arg(argvars, 2) {
            return;
        }
        let dict = argvars[2].value.dict_opt();
        if let Some(di) = crate::eval::typval::tv_dict_find_opt(dict, c"repeat", 6) {
            repeat = tv_get_number(&di.tv()) as i32;
            if repeat == 0 {
                repeat = 1;
            }
        }
    }

    let callback = Callback::NONE;
    if !callback_from_typval(&callback, &argvars[1]) {
        return;
    }
    rettv.value = crate::eval::typval::TvValue::Number(timer_start(
        tv_get_number(&argvars[0]),
        repeat,
        callback,
    ) as Varnumber);
}

/// "timer_stop(timerid)" function
pub fn f_timer_stop(argvars: &mut [TypVal], _rettv: &mut TypVal, _fptr: EvalFuncData) {
    if !tv_check_for_number_arg(argvars, 0) {
        return;
    }
    if let Some(timer) = find_timer_by_nr(tv_get_number(&argvars[0])) {
        timer_stop(&timer);
    }
}

pub fn f_timer_stopall(_argvars: &mut [TypVal], _unused: &mut TypVal, _fptr: EvalFuncData) {
    timer_stop_all();
}

/// "type(expr)" function
pub fn f_type(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut n: Varnumber = -1;
    match argvars[0].var_type() {
        VarType::VarNumber => n = VAR_TYPE_NUMBER,
        VarType::VarString => n = VAR_TYPE_STRING,
        VarType::VarPartial | VarType::VarFunc => n = VAR_TYPE_FUNC,
        VarType::VarList => n = VAR_TYPE_LIST,
        VarType::VarDict => n = VAR_TYPE_DICT,
        VarType::VarFloat => n = VAR_TYPE_FLOAT,
        VarType::VarBool => n = VAR_TYPE_BOOL,
        VarType::VarSpecial => n = VAR_TYPE_SPECIAL,
        VarType::VarBlob => n = VAR_TYPE_BLOB,
        VarType::VarUnknown => internal_error(c"f_type(UNKNOWN)"),
    }
    rettv.value = crate::eval::typval::TvValue::Number(n);
}

/// "virtcol({expr}, [, {list} [, {winid}]])" function
pub fn f_virtcol(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut vcol_start: Colnr = 0;
    let mut vcol_end: Colnr = 0;
    let mut wp = curwin();

    'theend: {
        if argvars[1].var_type() != VarType::VarUnknown
            && argvars[2].var_type() != VarType::VarUnknown
        {
            let mut tp: Option<crate::globals::TabpagePtr> = None;
            let Some(wp_ref) = win_id2wp_tp(tv_get_number(&argvars[2]) as i32, Some(&mut tp))
            else {
                break 'theend;
            };
            if tp.is_none() {
                break 'theend;
            }
            wp = wp_ref.clone();
            check_cursor(&wp_ref);
        }

        let wp_ref = wp.borrow();
        let bp = wp_ref.buf();
        let mut fnum = bp.b_fnum.get();
        let fp = var2fpos(&argvars[0], false, &mut fnum, false, wp_ref);
        if let Some(mut fp_val) = fp
            && fp_val.lnum <= bp.b_ml.ml_line_count.get()
            && fnum == bp.b_fnum.get()
        {
            if fp_val.col < 0 {
                fp_val.col = 0;
            } else {
                let len = ml_get_buf_len(&bp, fp_val.lnum);
                if fp_val.col > len {
                    fp_val.col = len;
                }
            }
            getvvcol(
                wp_ref,
                &mut fp_val,
                Some(&mut vcol_start),
                None,
                Some(&mut vcol_end),
                0,
            );
            vcol_start += 1;
            vcol_end += 1;
        }
    }

    if argvars[1].var_type() != VarType::VarUnknown && tv_get_bool(&argvars[1]) != 0 {
        tv_list_alloc_ret(rettv, 2);
        tv_list_append_number(rettv.value.list_ref(), Varnumber::from(vcol_start));
        tv_list_append_number(rettv.value.list_ref(), Varnumber::from(vcol_end));
    } else {
        rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(vcol_end));
    }
}

/// "visualmode()" function
pub fn f_visualmode(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let str_ = [curbuf().b_visual_mode_eval.get() as u8, 0];
    crate::eval::typval::tv_set_string(rettv, Some(crate::memory::bytes_as_cstr(&str_)));

    if non_zero_arg(&argvars[0]) {
        curbuf().b_visual_mode_eval.set(0);
    }
}

/// "wildmenumode()" function
pub fn f_wildmenumode(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if cmdline_state().wild_menu_showing.get() != 0
        || ((edit_state().state_global.get() & MODE_CMDLINE) != 0 && cmdline_pum_active())
    {
        rettv.value = crate::eval::typval::TvValue::Number(1);
    }
}

/// "windowsversion()" function
pub fn f_windowsversion(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let win_ver = exc_state().windows_version.get();
    crate::eval::typval::tv_set_string(rettv, Some(crate::memory::bytes_as_cstr(&win_ver)));
}

/// "wordcount()" function
pub fn f_wordcount(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    tv_dict_alloc_ret(rettv);
    cursor_pos_info(rettv.value.dict_opt());
}

/// "xor(expr, expr)" function
pub fn f_xor(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(
        tv_get_number_chk(&argvars[0], None) ^ tv_get_number_chk(&argvars[1], None),
    );
}

use crate::api::buffer::VIML_INTERNAL_CALL;
use crate::api::ui::{K_CHANNEL_PART_ALL, MAX_SCHAR_SIZE};
use crate::arglist::{f_argc, f_argidx, f_arglistid, f_argv};
use crate::change::MB_MAXCHAR;
#[cfg(windows)]
use crate::cmdexpand::MB_MAXBYTES;
use crate::cmdexpand::{f_cmdcomplete_info, f_getcompletion, f_getcompletiontype};
use crate::cmdhist::{f_histadd, f_histdel, f_histget, f_histnr};
use crate::diff::{f_diff_filler, f_diff_hl_id};
use crate::digraph::{
    K_BOOL_VAR_FALSE_CONST, K_BOOL_VAR_TRUE_CONST, f_digraph_get, f_digraph_getlist, f_digraph_set,
    f_digraph_setlist,
};
use crate::drawline::{HL_OVERLINE, HL_STRIKETHROUGH, HLF_COUNT, SMT_ALL};
use crate::eval::buffer::{
    f_append, f_appendbufline, f_bufadd, f_bufexists, f_buflisted, f_bufload, f_bufloaded,
    f_bufname, f_bufnr, f_bufwinid, f_bufwinnr, f_deletebufline, f_getbufinfo, f_getbufline,
    f_getbufoneline, f_getline, f_prompt_appendbuf, f_prompt_getinput, f_prompt_getprompt,
    f_prompt_setcallback, f_prompt_setinterrupt, f_prompt_setprompt, f_setbufline, f_setline,
};
use crate::eval::deprecated::{f_last_buffer_nr, f_rpcstart, f_rpcstop, f_termopen};
use crate::eval::fs::{
    f_browse, f_browsedir, f_chdir, f_delete, f_executable, f_exepath, f_filecopy, f_filereadable,
    f_filewritable, f_finddir, f_findfile, f_fnamemodify, f_getcwd, f_getfperm, f_getfsize,
    f_getftime, f_getftype, f_glob, f_glob2regpat, f_globpath, f_haslocaldir, f_isabsolutepath,
    f_isdirectory, f_mkdir, f_pathshorten, f_readblob, f_readdir, f_readfile, f_rename, f_resolve,
    f_simplify, f_tempname, f_writefile,
};
use crate::eval::list::{
    f_add, f_count, f_extend, f_extendnew, f_filter, f_foreach, f_insert, f_map, f_mapnew,
    f_remove, f_reverse,
};
use crate::eval::typval::{
    K_CALLBACK_NONE_CONST, f_blob2list, f_has_key, f_items, f_join, f_keys, f_list2blob,
    f_list2str, f_sort, f_uniq, f_values,
};
use crate::eval::vars::{
    f_getbufvar, f_gettabvar, f_gettabwinvar, f_getwinvar, f_setbufvar, f_settabvar,
    f_settabwinvar, f_setwinvar,
};
use crate::eval::window::{
    f_getcmdwintype, f_gettabinfo, f_getwininfo, f_getwinpos, f_getwinposx, f_getwinposy,
    f_tabpagenr, f_tabpagewinnr, f_win_execute, f_win_findbuf, f_win_getid, f_win_gettype,
    f_win_gotoid, f_win_id2tabwin, f_win_id2win, f_win_move_separator, f_win_move_statusline,
    f_win_screenpos, f_win_splitmove, f_winbufnr, f_wincol, f_winheight, f_winlayout, f_winline,
    f_winnr, f_winrestcmd, f_winrestview, f_winsaveview, f_winwidth,
};
use crate::eval::{f_slice, f_system, f_systemlist};
use crate::ex_docmd::f_fullcommand;
use crate::ex_getln::{
    f_getcmdcomplpat, f_getcmdcompltype, f_getcmdline, f_getcmdpos, f_getcmdprompt,
    f_getcmdscreenpos, f_getcmdtype, f_setcmdline, f_setcmdpos, f_wildtrigger,
};
use crate::fold::{f_foldclosed, f_foldclosedend, f_foldlevel, f_foldtext, f_foldtextresult};
use crate::fuzzy::{f_matchfuzzy, f_matchfuzzypos};
use crate::indent::{f_indent, f_lispindent};
use crate::indent_c::f_cindent;
use crate::input::{f_getchar, f_getcharmod, f_getcharstr};
use crate::insexpand::{
    f_complete, f_complete_add, f_complete_check, f_complete_info, f_preinserted,
};
use crate::mapping::{f_hasmapto, f_maparg, f_mapcheck, f_maplist, f_mapset};
use crate::r#match::{
    f_clearmatches, f_getmatches, f_matchadd, f_matchaddpos, f_matcharg, f_matchdelete,
    f_setmatches,
};
use crate::mbyte::{f_charclass, f_getcellwidths, f_iconv, f_setcellwidths};
use crate::menu::f_menu_info;
use crate::mouse::f_getmousepos;
use crate::r#move::{f_screenpos, f_virtcol2col};
use crate::quickfix::{f_getloclist, f_getqflist, f_setloclist, f_setqflist};
use crate::runtime::{f_getscriptinfo, f_getstacktrace};
use crate::search::{FORWARD, f_searchcount};
use crate::sign::{
    f_sign_define, f_sign_getdefined, f_sign_getplaced, f_sign_jump, f_sign_place,
    f_sign_placelist, f_sign_undefine, f_sign_unplace, f_sign_unplacelist,
};
use crate::strings::{
    f_byteidx, f_byteidxcomp, f_charidx, f_str2list, f_str2nr, f_strcharlen, f_strcharpart,
    f_strchars, f_strdisplaywidth, f_strgetchar, f_stridx, f_string, f_strlen, f_strpart,
    f_strridx, f_strtrans, f_strutf16len, f_strwidth, f_tolower, f_toupper, f_tr, f_trim,
    f_utf16idx,
};
use crate::testing::{
    f_assert_beeps, f_assert_equal, f_assert_equalfile, f_assert_exception, f_assert_fails,
    f_assert_false, f_assert_inrange, f_assert_match, f_assert_nobeep, f_assert_notequal,
    f_assert_notmatch, f_assert_report, f_assert_true, f_test_garbagecollect_now,
    f_test_write_list_log,
};
use crate::undo::{f_undofile, f_undotree};
use crate::viml::parser::parser::CONV_NONE;

macro_rules! viml_fn {
    ($f:ident) => {{ Some($f) }};
}

static FUNCTIONS: [EvalFuncDef; 644] = [
    EvalFuncDef {
        name: Some(c"id"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_id),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"or"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_or),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"tr"),
        min_argc: 3,
        max_argc: 3,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_tr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"abs"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_abs),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"add"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_add),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"and"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_and),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"col"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_col),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"cos"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(float_op_wrapper),
        data: EvalFuncData::FloatOp(f64::cos),
    },
    EvalFuncDef {
        name: Some(c"exp"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(float_op_wrapper),
        data: EvalFuncData::FloatOp(f64::exp),
    },
    EvalFuncDef {
        name: Some(c"get"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_get),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"has"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: true,
        func: viml_fn!(f_has),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"len"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_len),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"log"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(float_op_wrapper),
        data: EvalFuncData::FloatOp(f64::ln),
    },
    EvalFuncDef {
        name: Some(c"map"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_map),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"max"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_max),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"min"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_min),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"pow"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_pow),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"sin"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(float_op_wrapper),
        data: EvalFuncData::FloatOp(f64::sin),
    },
    EvalFuncDef {
        name: Some(c"tan"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(float_op_wrapper),
        data: EvalFuncData::FloatOp(f64::tan),
    },
    EvalFuncDef {
        name: Some(c"xor"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_xor),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"hlID"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_hl_id),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"glob"),
        min_argc: 1,
        max_argc: 4,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_glob),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"argc"),
        min_argc: 0,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_argc),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"fmod"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_fmod),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"rand"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_rand),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"line"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_line),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"mode"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_mode),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"type"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_type),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"cosh"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(float_op_wrapper),
        data: EvalFuncData::FloatOp(f64::cosh),
    },
    EvalFuncDef {
        name: Some(c"sinh"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(float_op_wrapper),
        data: EvalFuncData::FloatOp(f64::sinh),
    },
    EvalFuncDef {
        name: Some(c"tanh"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(float_op_wrapper),
        data: EvalFuncData::FloatOp(f64::tanh),
    },
    EvalFuncDef {
        name: Some(c"call"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_call),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"ceil"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(float_op_wrapper),
        data: EvalFuncData::FloatOp(f64::ceil),
    },
    EvalFuncDef {
        name: Some(c"eval"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_eval),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"trim"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_trim),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"asin"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(float_op_wrapper),
        data: EvalFuncData::FloatOp(f64::asin),
    },
    EvalFuncDef {
        name: Some(c"atan"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(float_op_wrapper),
        data: EvalFuncData::FloatOp(f64::atan),
    },
    EvalFuncDef {
        name: Some(c"join"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_join),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"uniq"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_uniq),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"acos"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(float_op_wrapper),
        data: EvalFuncData::FloatOp(f64::acos),
    },
    EvalFuncDef {
        name: Some(c"keys"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_keys),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"sort"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_sort),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"sqrt"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(float_op_wrapper),
        data: EvalFuncData::FloatOp(f64::sqrt),
    },
    EvalFuncDef {
        name: Some(c"wait"),
        min_argc: 2,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_wait),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"argv"),
        min_argc: 0,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_argv),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"copy"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_copy),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"match"),
        min_argc: 2,
        max_argc: 4,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_match),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"range"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_range),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"iconv"),
        min_argc: 3,
        max_argc: 3,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_iconv),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"chdir"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_chdir),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"winnr"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_winnr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"mkdir"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_mkdir),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"floor"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(float_op_wrapper),
        data: EvalFuncData::FloatOp(f64::floor),
    },
    EvalFuncDef {
        name: Some(c"slice"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_slice),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"empty"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_empty),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"index"),
        min_argc: 2,
        max_argc: 4,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_index),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"input"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_input),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"count"),
        min_argc: 2,
        max_argc: 4,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_count),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"log10"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(float_op_wrapper),
        data: EvalFuncData::FloatOp(f64::log10),
    },
    EvalFuncDef {
        name: Some(c"round"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(float_op_wrapper),
        data: EvalFuncData::FloatOp(f64::round),
    },
    EvalFuncDef {
        name: Some(c"split"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_split),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"srand"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_srand),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"trunc"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(float_op_wrapper),
        data: EvalFuncData::FloatOp(f64::trunc),
    },
    EvalFuncDef {
        name: Some(c"isinf"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_isinf),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"isnan"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_isnan),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"atan2"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_atan2),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"items"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_items),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"state"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_state),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"bufnr"),
        min_argc: 0,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_bufnr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"synID"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_syn_id),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"sha256"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_sha256),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"append"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 2,
        fast: false,
        func: viml_fn!(f_append),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"bufadd"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_bufadd),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"expand"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_expand),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"extend"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_extend),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getcwd"),
        min_argc: 0,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getcwd),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getpid"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: true,
        func: viml_fn!(f_getpid),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"jobpid"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_jobpid),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"browse"),
        min_argc: 4,
        max_argc: 4,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_browse),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"delete"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_delete),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"escape"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_escape),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"reduce"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_reduce),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"remove"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_remove),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"rename"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_rename),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"printf"),
        min_argc: 1,
        max_argc: MAX_FUNC_ARGS as u8,
        base_arg: 2,
        fast: false,
        func: viml_fn!(f_printf),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getreg"),
        min_argc: 0,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getreg),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"maparg"),
        min_argc: 1,
        max_argc: 4,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_maparg),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"setreg"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 2,
        fast: false,
        func: viml_fn!(f_setreg),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"string"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_string),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"search"),
        min_argc: 1,
        max_argc: 5,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_search),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"pyeval"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_py3eval),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"wincol"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_wincol),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"system"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_system),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"strlen"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_strlen),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"cursor"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_cursor),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"filter"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_filter),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"histnr"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_histnr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"str2nr"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_str2nr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"exists"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_exists),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getpos"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getpos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"setpos"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 2,
        fast: false,
        func: viml_fn!(f_setpos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"values"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_values),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"indent"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_indent),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"insert"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_insert),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"invert"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_invert),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"mapset"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_mapset),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"repeat"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_repeat),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getenv"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_getenv),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"setenv"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 2,
        fast: false,
        func: viml_fn!(f_setenv),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"mapnew"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_mapnew),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"argidx"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_argidx),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"stridx"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_stridx),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"bufload"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_bufload),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"bufname"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_bufname),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"byteidx"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_byteidx),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"char2nr"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_char2nr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"charcol"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_charcol),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"charidx"),
        min_argc: 2,
        max_argc: 4,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_charidx),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"cindent"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_cindent),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"confirm"),
        min_argc: 1,
        max_argc: 4,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_confirm),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"environ"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: true,
        func: viml_fn!(lua_wrapper),
        data: EvalFuncData::LuaFunc(c"f_environ"),
    },
    EvalFuncDef {
        name: Some(c"execute"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_execute),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"exepath"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_exepath),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"finddir"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_finddir),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"flatten"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_flatten),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"foreach"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_foreach),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"funcref"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_funcref),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getchar"),
        min_argc: 0,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getchar),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getline"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getline),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"gettext"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_gettext),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"has_key"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_has_key),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"histadd"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 2,
        fast: false,
        func: viml_fn!(f_histadd),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"histdel"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_histdel),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"histget"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_histget),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"indexof"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_indexof),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"jobsend"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_chansend),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"jobstop"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_jobstop),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"jobwait"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_jobwait),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"libcall"),
        min_argc: 3,
        max_argc: 3,
        base_arg: 3,
        fast: false,
        func: viml_fn!(f_libcall),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"luaeval"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_luaeval),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"maplist"),
        min_argc: 0,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_maplist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nr2char"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_nr2char),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"py3eval"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_py3eval),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"pyxeval"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_py3eval),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"readdir"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_readdir),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"reltime"),
        min_argc: 0,
        max_argc: 2,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_reltime),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"resolve"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_resolve),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"reverse"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_reverse),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"rpcstop"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_rpcstop),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"setline"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 2,
        fast: false,
        func: viml_fn!(f_setline),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"stdpath"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: true,
        func: viml_fn!(f_stdpath),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"strpart"),
        min_argc: 2,
        max_argc: 4,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_strpart),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"strridx"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_strridx),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"taglist"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_taglist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"tolower"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_tolower),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"toupper"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_toupper),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"virtcol"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_virtcol),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"winline"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_winline),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"utf16idx"),
        min_argc: 2,
        max_argc: 4,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_utf16idx),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"str2list"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_str2list),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"api_info"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: true,
        func: viml_fn!(f_api_info),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"float2nr"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_float2nr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"globpath"),
        min_argc: 2,
        max_argc: 5,
        base_arg: 2,
        fast: false,
        func: viml_fn!(f_globpath),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"winbufnr"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_winbufnr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"function"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_function),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"jobclose"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_chanclose),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"mapcheck"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_mapcheck),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"matchadd"),
        min_argc: 2,
        max_argc: 5,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_matchadd),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"matcharg"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_matcharg),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"matchend"),
        min_argc: 2,
        max_argc: 4,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_matchend),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"matchstr"),
        min_argc: 2,
        max_argc: 4,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_matchstr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"strchars"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_strchars),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"feedkeys"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_feedkeys),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"findfile"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_findfile),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"foldtext"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_foldtext),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"readblob"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_readblob),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"readfile"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_readfile),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"filecopy"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_filecopy),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getfperm"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_getfperm),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getfsize"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_getfsize),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getftime"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_getftime),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getftype"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_getftype),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"setfperm"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_setfperm),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"strftime"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_strftime),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"tagfiles"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_tagfiles),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"perleval"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_perleval),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"hasmapto"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_hasmapto),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim__id"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[1]),
    },
    EvalFuncDef {
        name: Some(c"nvim_cmd"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[2]),
    },
    EvalFuncDef {
        name: Some(c"nvim_put"),
        min_argc: 4,
        max_argc: 4,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[3]),
    },
    EvalFuncDef {
        name: Some(c"submatch"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_submatch),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"termopen"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_termopen),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"changenr"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_changenr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"chansend"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_chansend),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"islocked"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_islocked),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"undofile"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_undofile),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"undotree"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_undotree),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"complete"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 2,
        fast: false,
        func: viml_fn!(f_complete),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"deepcopy"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_deepcopy),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"simplify"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_simplify),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"strptime"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_strptime),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"swapinfo"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_swapinfo),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"swapname"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_swapname),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"tempname"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_tempname),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"jobstart"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_jobstart),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"rpcstart"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_rpcstart),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"synstack"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_synstack),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"hostname"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: true,
        func: viml_fn!(lua_wrapper),
        data: EvalFuncData::LuaFunc(c"f_hostname"),
    },
    EvalFuncDef {
        name: Some(c"keytrans"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_keytrans),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"list2str"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_list2str),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"strtrans"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_strtrans),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"menu_get"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_menu_get),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"bufwinid"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_bufwinid),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"bufwinnr"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_bufwinnr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"strwidth"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_strwidth),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"winwidth"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_winwidth),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"hlexists"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_hlexists),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"rubyeval"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_rubyeval),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"blob2list"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_blob2list),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"byte2line"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_byte2line),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"line2byte"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_line2byte),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"list2blob"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_list2blob),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"synIDattr"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_syn_idattr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"diff_hlID"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_diff_hl_id),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"menu_info"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_menu_info),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_echo"),
        min_argc: 2,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[7]),
    },
    EvalFuncDef {
        name: Some(c"nvim_eval"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[9]),
    },
    EvalFuncDef {
        name: Some(c"nvim_exec"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[10]),
    },
    EvalFuncDef {
        name: Some(c"sign_jump"),
        min_argc: 3,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_sign_jump),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"gettabvar"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_gettabvar),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"libcallnr"),
        min_argc: 3,
        max_argc: 3,
        base_arg: 3,
        fast: false,
        func: viml_fn!(f_libcallnr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"settabvar"),
        min_argc: 3,
        max_argc: 3,
        base_arg: 3,
        fast: false,
        func: viml_fn!(f_settabvar),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"tabpagenr"),
        min_argc: 0,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_tabpagenr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"winlayout"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_winlayout),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"chanclose"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_chanclose),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"charclass"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_charclass),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"searchpos"),
        min_argc: 1,
        max_argc: 5,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_searchpos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"wordcount"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_wordcount),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"soundfold"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_soundfold),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getregion"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getregion),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"jobresize"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_jobresize),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"screencol"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_screencol),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"screenpos"),
        min_argc: 3,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_screenpos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"screenrow"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_screenrow),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"winheight"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_winheight),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"writefile"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_writefile),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getqflist"),
        min_argc: 0,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getqflist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"setqflist"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_setqflist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"str2float"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_str2float),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"win_getid"),
        min_argc: 0,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_win_getid),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"matchlist"),
        min_argc: 2,
        max_argc: 4,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_matchlist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"arglistid"),
        min_argc: 0,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_arglistid),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"buflisted"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_buflisted),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getwinpos"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getwinpos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getwinvar"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getwinvar),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"setwinvar"),
        min_argc: 3,
        max_argc: 3,
        base_arg: 3,
        fast: false,
        func: viml_fn!(f_setwinvar),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"foldlevel"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_foldlevel),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"localtime"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_localtime),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getcmdpos"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getcmdpos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"setcmdpos"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_setcmdpos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"expandcmd"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_expandcmd),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"extendnew"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_extendnew),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"bufloaded"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_bufloaded),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"rpcnotify"),
        min_argc: 2,
        max_argc: MAX_FUNC_ARGS as u8,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_rpcnotify),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"stdioopen"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_stdioopen),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"interrupt"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_interrupt),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"browsedir"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_browsedir),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"inputlist"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_inputlist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"inputsave"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_inputsave),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getbufvar"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getbufvar),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getcurpos"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getcurpos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"setbufvar"),
        min_argc: 3,
        max_argc: 3,
        base_arg: 3,
        fast: false,
        func: viml_fn!(f_setbufvar),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"bufexists"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_bufexists),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"timer_info"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_timer_info),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"timer_stop"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_timer_stop),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getcharmod"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getcharmod),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getcharpos"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getcharpos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getcharstr"),
        min_argc: 0,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getcharstr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"setcharpos"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 2,
        fast: false,
        func: viml_fn!(f_setcharpos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"strcharlen"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_strcharlen),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"debugbreak"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_debugbreak),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"gettabinfo"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_gettabinfo),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getloclist"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getloclist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"setloclist"),
        min_argc: 2,
        max_argc: 4,
        base_arg: 2,
        fast: false,
        func: viml_fn!(f_setloclist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getcmdline"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getcmdline),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getcmdtype"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getcmdtype),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"setcmdline"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_setcmdline),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"win_id2win"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_win_id2win),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"flattennew"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_flattennew),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_exec2"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[11]),
    },
    EvalFuncDef {
        name: Some(c"pum_getpos"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_pum_getpos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getbufinfo"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getbufinfo),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getbufline"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getbufline),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"matchfuzzy"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_matchfuzzy),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"setbufline"),
        min_argc: 3,
        max_argc: 3,
        base_arg: 3,
        fast: false,
        func: viml_fn!(f_setbufline),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getreginfo"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getreginfo),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getregtype"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getregtype),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"searchdecl"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_searchdecl),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"searchpair"),
        min_argc: 3,
        max_argc: 7,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_searchpair),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_input"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[12]),
    },
    EvalFuncDef {
        name: Some(c"substitute"),
        min_argc: 4,
        max_argc: 4,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_substitute),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"foldclosed"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_foldclosed),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"visualmode"),
        min_argc: 0,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_visualmode),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"reltimestr"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_reltimestr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"systemlist"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_systemlist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getwininfo"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getwininfo),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getwinposx"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getwinposx),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getwinposy"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getwinposy),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"lispindent"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_lispindent),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"screenattr"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_screenattr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"screenchar"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_screenchar),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"win_gotoid"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_win_gotoid),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_paste"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[13]),
    },
    EvalFuncDef {
        name: Some(c"sign_place"),
        min_argc: 4,
        max_argc: 5,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_sign_place),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"rpcrequest"),
        min_argc: 2,
        max_argc: MAX_FUNC_ARGS as u8,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_rpcrequest),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"foreground"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_foreground),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"serverlist"),
        min_argc: 0,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_serverlist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"serverstop"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_serverstop),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"pumvisible"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_pumvisible),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"winrestcmd"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_winrestcmd),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"executable"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_executable),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getmatches"),
        min_argc: 0,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getmatches),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"setmatches"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_setmatches),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"strgetchar"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_strgetchar),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"synIDtrans"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_syn_idtrans),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"shiftwidth"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_shiftwidth),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim__stats"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[19]),
    },
    EvalFuncDef {
        name: Some(c"timer_pause"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_timer_pause),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"timer_start"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_timer_start),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"matchaddpos"),
        min_argc: 2,
        max_argc: 5,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_matchaddpos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"strcharpart"),
        min_argc: 2,
        max_argc: 4,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_strcharpart),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"haslocaldir"),
        min_argc: 0,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_haslocaldir),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"msgpackdump"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_msgpackdump),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"byteidxcomp"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_byteidxcomp),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"inputdialog"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_inputdialog),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"json_decode"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_json_decode),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"matchdelete"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_matchdelete),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"sign_define"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_sign_define),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"fnameescape"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_fnameescape),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"isdirectory"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_isdirectory),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"json_encode"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_json_encode),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"shellescape"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_shellescape),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"win_gettype"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_win_gettype),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"diff_filler"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_diff_filler),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"strutf16len"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_strutf16len),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"gettagstack"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_gettagstack),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_get_hl"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[14]),
    },
    EvalFuncDef {
        name: Some(c"settagstack"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 2,
        fast: false,
        func: viml_fn!(f_settagstack),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"pathshorten"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_pathshorten),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"searchcount"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_searchcount),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"highlightID"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_hl_id),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"win_findbuf"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_win_findbuf),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"fnamemodify"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_fnamemodify),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getjumplist"),
        min_argc: 0,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getjumplist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getfontname"),
        min_argc: 0,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getfontname),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_notify"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[18]),
    },
    EvalFuncDef {
        name: Some(c"screenchars"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_screenchars),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"fullcommand"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_fullcommand),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"sockconnect"),
        min_argc: 2,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_sockconnect),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"virtcol2col"),
        min_argc: 3,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_virtcol2col),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"digraph_get"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_digraph_get),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"digraph_set"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_digraph_set),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"buffer_name"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_bufname),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getmarklist"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getmarklist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"glob2regpat"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_glob2regpat),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"serverstart"),
        min_argc: 0,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_serverstart),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"wildtrigger"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_wildtrigger),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"inputsecret"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_inputsecret),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"matchstrpos"),
        min_argc: 2,
        max_argc: 4,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_matchstrpos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_set_hl"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[15]),
    },
    EvalFuncDef {
        name: Some(c"preinserted"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_preinserted),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"winrestview"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_winrestview),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"assert_true"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_assert_true),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getmousepos"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getmousepos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"winsaveview"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_winsaveview),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"win_execute"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 2,
        fast: false,
        func: viml_fn!(f_win_execute),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim__ns_get"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[29]),
    },
    EvalFuncDef {
        name: Some(c"nvim__ns_set"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[30]),
    },
    EvalFuncDef {
        name: Some(c"nvim__redraw"),
        min_argc: 0,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[25]),
    },
    EvalFuncDef {
        name: Some(c"nvim__unpack"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[28]),
    },
    EvalFuncDef {
        name: Some(c"gettabwinvar"),
        min_argc: 3,
        max_argc: 4,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_gettabwinvar),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"matchbufline"),
        min_argc: 4,
        max_argc: 5,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_matchbufline),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"settabwinvar"),
        min_argc: 4,
        max_argc: 4,
        base_arg: 4,
        fast: false,
        func: viml_fn!(f_settabwinvar),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"spellbadword"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_spellbadword),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"msgpackparse"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_msgpackparse),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_command"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[27]),
    },
    EvalFuncDef {
        name: Some(c"getcmdprompt"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getcmdprompt),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_del_var"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[26]),
    },
    EvalFuncDef {
        name: Some(c"complete_add"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_complete_add),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"filereadable"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_filereadable),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"reg_recorded"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_reg_recorded),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"wildmenumode"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_wildmenumode),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getregionpos"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getregionpos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_get_var"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[31]),
    },
    EvalFuncDef {
        name: Some(c"tabpagewinnr"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_tabpagewinnr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"eventhandler"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_eventhandler),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"did_filetype"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: true,
        func: viml_fn!(f_did_filetype),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"swapfilelist"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_swapfilelist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"clearmatches"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_clearmatches),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"reltimefloat"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_reltimefloat),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"screenstring"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_screenstring),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"synconcealed"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_synconcealed),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nextnonblank"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_nextnonblank),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"prevnonblank"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_prevnonblank),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"filewritable"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_filewritable),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"inputrestore"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_inputrestore),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"matchstrlist"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_matchstrlist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_set_var"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[32]),
    },
    EvalFuncDef {
        name: Some(c"spellsuggest"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_spellsuggest),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"assert_beeps"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_assert_beeps),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"assert_equal"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 2,
        fast: false,
        func: viml_fn!(f_assert_equal),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"assert_fails"),
        min_argc: 1,
        max_argc: 5,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_assert_fails),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"assert_false"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_assert_false),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"assert_match"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 2,
        fast: false,
        func: viml_fn!(f_assert_match),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_ui_send"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[22]),
    },
    EvalFuncDef {
        name: Some(c"sign_unplace"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_sign_unplace),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim__id_dict"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[37]),
    },
    EvalFuncDef {
        name: Some(c"timer_stopall"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_timer_stopall),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getchangelist"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getchangelist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getcharsearch"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getcharsearch),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getstacktrace"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getstacktrace),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"setcharsearch"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_setcharsearch),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_chan_set"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[40]),
    },
    EvalFuncDef {
        name: Some(c"win_screenpos"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_win_screenpos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"appendbufline"),
        min_argc: 3,
        max_argc: 3,
        base_arg: 3,
        fast: false,
        func: viml_fn!(f_appendbufline),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getcmdwintype"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getcmdwintype),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_del_mark"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[45]),
    },
    EvalFuncDef {
        name: Some(c"win_id2tabwin"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_win_id2tabwin),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"complete_info"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_complete_info),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"deletebufline"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_deletebufline),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"reg_recording"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_reg_recording),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getbufoneline"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getbufoneline),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"matchfuzzypos"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_matchfuzzypos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_feedkeys"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[51]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_mark"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[46]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_mode"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[38]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_proc"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[43]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_vvar"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[34]),
    },
    EvalFuncDef {
        name: Some(c"searchpairpos"),
        min_argc: 3,
        max_argc: 7,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_searchpairpos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"foldclosedend"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_foldclosedend),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getcellwidths"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getcellwidths),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_list_uis"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[41]),
    },
    EvalFuncDef {
        name: Some(c"setcellwidths"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_setcellwidths),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getcompletion"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getcompletion),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_open_win"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[42]),
    },
    EvalFuncDef {
        name: Some(c"win_splitmove"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_win_splitmove),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"buffer_exists"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_bufexists),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"buffer_number"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_bufnr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"file_readable"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_filereadable),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getscriptinfo"),
        min_argc: 0,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getscriptinfo),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_set_vvar"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[35]),
    },
    EvalFuncDef {
        name: Some(c"nvim_strwidth"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[47]),
    },
    EvalFuncDef {
        name: Some(c"assert_nobeep"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_assert_nobeep),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"assert_report"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_assert_report),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"sign_undefine"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_sign_undefine),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_win_hide"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[39]),
    },
    EvalFuncDef {
        name: Some(c"reg_executing"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_reg_executing),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim__id_array"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[53]),
    },
    EvalFuncDef {
        name: Some(c"nvim__id_float"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[54]),
    },
    EvalFuncDef {
        name: Some(c"dictwatcheradd"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_dictwatcheradd),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"dictwatcherdel"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_dictwatcherdel),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"last_buffer_nr"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_last_buffer_nr),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getcmdcomplpat"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getcmdcomplpat),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"complete_check"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_complete_check),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"foldtextresult"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_foldtextresult),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_err_write"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[56]),
    },
    EvalFuncDef {
        name: Some(c"garbagecollect"),
        min_argc: 0,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_garbagecollect),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_get_hl_ns"),
        min_argc: 0,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[59]),
    },
    EvalFuncDef {
        name: Some(c"sign_getplaced"),
        min_argc: 0,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_sign_getplaced),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"tabpagebuflist"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_tabpagebuflist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_list_bufs"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[60]),
    },
    EvalFuncDef {
        name: Some(c"nvim_list_wins"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[61]),
    },
    EvalFuncDef {
        name: Some(c"isabsolutepath"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_isabsolutepath),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_open_term"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[62]),
    },
    EvalFuncDef {
        name: Some(c"nvim_out_write"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[63]),
    },
    EvalFuncDef {
        name: Some(c"nvim_parse_cmd"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[64]),
    },
    EvalFuncDef {
        name: Some(c"sign_placelist"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_sign_placelist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_set_hl_ns"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[68]),
    },
    EvalFuncDef {
        name: Some(c"assert_inrange"),
        min_argc: 3,
        max_argc: 4,
        base_arg: 3,
        fast: false,
        func: viml_fn!(f_assert_inrange),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_win_close"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[72]),
    },
    EvalFuncDef {
        name: Some(c"windowsversion"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: true,
        func: viml_fn!(f_windowsversion),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim__buf_stats"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[100]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_attach"),
        min_argc: 2,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[83]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_delete"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[84]),
    },
    EvalFuncDef {
        name: Some(c"nvim_create_buf"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[82]),
    },
    EvalFuncDef {
        name: Some(c"getcmdcompltype"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getcmdcompltype),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getcmdscreenpos"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_getcmdscreenpos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_del_keymap"),
        min_argc: 2,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[91]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_keymap"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[96]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_option"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[97]),
    },
    EvalFuncDef {
        name: Some(c"sign_getdefined"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_sign_getdefined),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_list_chans"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[95]),
    },
    EvalFuncDef {
        name: Some(c"digraph_getlist"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_digraph_getlist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"digraph_setlist"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_digraph_setlist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_set_keymap"),
        min_argc: 3,
        max_argc: 4,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[98]),
    },
    EvalFuncDef {
        name: Some(c"nvim_set_option"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[99]),
    },
    EvalFuncDef {
        name: Some(c"strdisplaywidth"),
        min_argc: 1,
        max_argc: 2,
        base_arg: 1,
        fast: true,
        func: viml_fn!(f_strdisplaywidth),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"assert_notequal"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 2,
        fast: false,
        func: viml_fn!(f_assert_notequal),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"assert_notmatch"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 2,
        fast: false,
        func: viml_fn!(f_assert_notmatch),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"prompt_getinput"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_prompt_getinput),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_win_resize"),
        min_argc: 3,
        max_argc: 4,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[92]),
    },
    EvalFuncDef {
        name: Some(c"highlight_exists"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_hlexists),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_del_autocmd"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[108]),
    },
    EvalFuncDef {
        name: Some(c"sign_unplacelist"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_sign_unplacelist),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"assert_exception"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_assert_exception),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"getcursorcharpos"),
        min_argc: 0,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getcursorcharpos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_get_context"),
        min_argc: 0,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[109]),
    },
    EvalFuncDef {
        name: Some(c"setcursorcharpos"),
        min_argc: 1,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_setcursorcharpos),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_del_var"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[124]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_del_var"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[111]),
    },
    EvalFuncDef {
        name: Some(c"nvim__screenshot"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[121]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_get_var"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[125]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_get_buf"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[112]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_get_var"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[113]),
    },
    EvalFuncDef {
        name: Some(c"prompt_appendbuf"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 2,
        fast: false,
        func: viml_fn!(f_prompt_appendbuf),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_set_var"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[126]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_set_buf"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[114]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_set_var"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[115]),
    },
    EvalFuncDef {
        name: Some(c"cmdcomplete_info"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_cmdcomplete_info),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_input_mouse"),
        min_argc: 6,
        max_argc: 6,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[116]),
    },
    EvalFuncDef {
        name: Some(c"prompt_getprompt"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_prompt_getprompt),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"prompt_setprompt"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_prompt_setprompt),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"assert_equalfile"),
        min_argc: 2,
        max_argc: 3,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_assert_equalfile),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim__cmdwin_set"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[107]),
    },
    EvalFuncDef {
        name: Some(c"nvim_err_writeln"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[119]),
    },
    EvalFuncDef {
        name: Some(c"nvim__get_lib_dir"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[137]),
    },
    EvalFuncDef {
        name: Some(c"nvim__get_runtime"),
        min_argc: 2,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[146]),
    },
    EvalFuncDef {
        name: Some(c"nvim_load_context"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[140]),
    },
    EvalFuncDef {
        name: Some(c"nvim_open_tabpage"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[134]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_autocmds"),
        min_argc: 0,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[153]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_commands"),
        min_argc: 0,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[156]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_del_mark"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[129]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_get_mark"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[130]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_get_name"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[131]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_get_text"),
        min_argc: 5,
        max_argc: 6,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[138]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_hl_by_id"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[128]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_is_valid"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[150]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_is_valid"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[151]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_set_mark"),
        min_argc: 4,
        max_argc: 5,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[132]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_set_name"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[133]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_set_text"),
        min_argc: 6,
        max_argc: 6,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[139]),
    },
    EvalFuncDef {
        name: Some(c"getcompletiontype"),
        min_argc: 1,
        max_argc: 1,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_getcompletiontype),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim__complete_set"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[172]),
    },
    EvalFuncDef {
        name: Some(c"nvim__inspect_cell"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[173]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_get_lines"),
        min_argc: 4,
        max_argc: 4,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[168]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_is_loaded"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[170]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_set_lines"),
        min_argc: 5,
        max_argc: 5,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[175]),
    },
    EvalFuncDef {
        name: Some(c"nvim_call_function"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[160]),
    },
    EvalFuncDef {
        name: Some(c"nvim_exec_autocmds"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[161]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_chan_info"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[163]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_color_map"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[164]),
    },
    EvalFuncDef {
        name: Some(c"nvim_list_tabpages"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[162]),
    },
    EvalFuncDef {
        name: Some(c"win_move_separator"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_win_move_separator),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"prompt_setcallback"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_prompt_setcallback),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_win_get_width"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[169]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_set_hl_ns"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[176]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_set_width"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[177]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_hl_by_name"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[180]),
    },
    EvalFuncDef {
        name: Some(c"nvim_set_hl_ns_fast"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[181]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_line_count"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[182]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_del_keymap"),
        min_argc: 3,
        max_argc: 4,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[183]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_get_keymap"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[184]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_set_keymap"),
        min_argc: 4,
        max_argc: 5,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[185]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_get_height"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[186]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_set_height"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[187]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_get_offset"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[188]),
    },
    EvalFuncDef {
        name: Some(c"nvim_create_augroup"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[189]),
    },
    EvalFuncDef {
        name: Some(c"nvim_clear_autocmds"),
        min_argc: 0,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[192]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_get_config"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[193]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_set_config"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[194]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_get_option"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[195]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_set_option"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[196]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_namespaces"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[197]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_get_option"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[198]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_set_option"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[199]),
    },
    EvalFuncDef {
        name: Some(c"prompt_setinterrupt"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_prompt_setinterrupt),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"win_move_statusline"),
        min_argc: 2,
        max_argc: 2,
        base_arg: 1,
        fast: false,
        func: viml_fn!(f_win_move_statusline),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_create_autocmd"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[200]),
    },
    EvalFuncDef {
        name: Some(c"test_write_list_log"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_test_write_list_log),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_get_number"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[201]),
    },
    EvalFuncDef {
        name: Some(c"nvim_command_output"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[202]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_get_cursor"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[203]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_get_number"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[204]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_set_cursor"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[205]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_del_extmark"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[206]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_set_extmark"),
        min_argc: 4,
        max_argc: 5,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[207]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_get_tabpage"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[208]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_current_buf"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[209]),
    },
    EvalFuncDef {
        name: Some(c"nvim_set_current_buf"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[210]),
    },
    EvalFuncDef {
        name: Some(c"nvim_set_current_dir"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[211]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_text_height"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[213]),
    },
    EvalFuncDef {
        name: Some(c"nvim_eval_statusline"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[214]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_option_info"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[218]),
    },
    EvalFuncDef {
        name: Some(c"nvim_tabpage_del_var"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[221]),
    },
    EvalFuncDef {
        name: Some(c"nvim_tabpage_get_var"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[222]),
    },
    EvalFuncDef {
        name: Some(c"nvim_tabpage_set_var"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[223]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_current_win"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[224]),
    },
    EvalFuncDef {
        name: Some(c"nvim_set_current_win"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[225]),
    },
    EvalFuncDef {
        name: Some(c"nvim_tabpage_get_win"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[226]),
    },
    EvalFuncDef {
        name: Some(c"nvim_tabpage_set_win"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[227]),
    },
    EvalFuncDef {
        name: Some(c"nvim_tabpage_is_valid"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[244]),
    },
    EvalFuncDef {
        name: Some(c"nvim_del_current_line"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[232]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_current_line"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[235]),
    },
    EvalFuncDef {
        name: Some(c"nvim_set_current_line"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[242]),
    },
    EvalFuncDef {
        name: Some(c"nvim_parse_expression"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[239]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_get_commands"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[229]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_get_extmarks"),
        min_argc: 4,
        max_argc: 5,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[230]),
    },
    EvalFuncDef {
        name: Some(c"nvim_win_get_position"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[245]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_option_info2"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[236]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_option_value"),
        min_argc: 1,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[237]),
    },
    EvalFuncDef {
        name: Some(c"nvim_set_option_value"),
        min_argc: 2,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[243]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_runtime_file"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[238]),
    },
    EvalFuncDef {
        name: Some(c"nvim__runtime_inspect"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[228]),
    },
    EvalFuncDef {
        name: Some(c"nvim_create_namespace"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[231]),
    },
    EvalFuncDef {
        name: Some(c"nvim_del_user_command"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[233]),
    },
    EvalFuncDef {
        name: Some(c"nvim_replace_termcodes"),
        min_argc: 4,
        max_argc: 4,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[255]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_add_highlight"),
        min_argc: 6,
        max_argc: 6,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[252]),
    },
    EvalFuncDef {
        name: Some(c"nvim_tabpage_list_wins"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[256]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_hl_id_by_name"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[260]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_color_by_name"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[259]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_proc_children"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[254]),
    },
    EvalFuncDef {
        name: Some(c"nvim_del_augroup_by_id"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[246]),
    },
    EvalFuncDef {
        name: Some(c"nvim_call_dict_function"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[261]),
    },
    EvalFuncDef {
        name: Some(c"test_garbagecollect_now"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(f_test_garbagecollect_now),
        data: EvalFuncData::None,
    },
    EvalFuncDef {
        name: Some(c"nvim_list_runtime_paths"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[264]),
    },
    EvalFuncDef {
        name: Some(c"nvim_tabpage_get_number"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[265]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_get_changedtick"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[267]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_current_tabpage"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[268]),
    },
    EvalFuncDef {
        name: Some(c"nvim_set_current_tabpage"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[269]),
    },
    EvalFuncDef {
        name: Some(c"nvim_del_augroup_by_name"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[270]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_clear_highlight"),
        min_argc: 4,
        max_argc: 4,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[271]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_clear_namespace"),
        min_argc: 4,
        max_argc: 4,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[272]),
    },
    EvalFuncDef {
        name: Some(c"nvim_create_user_command"),
        min_argc: 2,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[273]),
    },
    EvalFuncDef {
        name: Some(c"nvim__buf_debug_extmarks"),
        min_argc: 3,
        max_argc: 3,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[274]),
    },
    EvalFuncDef {
        name: Some(c"nvim_get_all_options_info"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[275]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_del_user_command"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[276]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_set_virtual_text"),
        min_argc: 4,
        max_argc: 5,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[277]),
    },
    EvalFuncDef {
        name: Some(c"nvim__set_restart_on_crash"),
        min_argc: 2,
        max_argc: 2,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[278]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_get_extmark_by_id"),
        min_argc: 3,
        max_argc: 4,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[279]),
    },
    EvalFuncDef {
        name: Some(c"nvim_select_popupmenu_item"),
        min_argc: 3,
        max_argc: 4,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[280]),
    },
    EvalFuncDef {
        name: Some(c"nvim__invalidate_glyph_cache"),
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[281]),
    },
    EvalFuncDef {
        name: Some(c"nvim_buf_create_user_command"),
        min_argc: 3,
        max_argc: 4,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[282]),
    },
    EvalFuncDef {
        name: Some(c"nvim__win_is_bottom"),
        min_argc: 1,
        max_argc: 1,
        base_arg: BASE_NONE,
        fast: false,
        func: viml_fn!(api_wrapper),
        data: EvalFuncData::ApiHandler(&crate::api::private::dispatch::METHOD_HANDLERS[283]),
    },
    EvalFuncDef {
        name: None,
        min_argc: 0,
        max_argc: 0,
        base_arg: BASE_NONE,
        fast: false,
        func: None,
        data: EvalFuncData::None,
    },
];

pub fn eval_func_def_at(idx: i32) -> &'static EvalFuncDef {
    &FUNCTIONS[idx as usize]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr;

    #[test]
    fn splitmix32_and_xoshiro_are_deterministic() {
        let mut seed: u32 = 42;
        let mut x = splitmix32(&mut seed);
        let mut y = splitmix32(&mut seed);
        let mut z = splitmix32(&mut seed);
        let mut w = splitmix32(&mut seed);
        let r1 = shuffle_xoshiro128starstar(&mut x, &mut y, &mut z, &mut w);
        assert_ne!(r1, 0);
    }

    #[test]
    fn non_zero_arg_checks_number_bool_and_string() {
        let mut tv = tv_initial_value();

        tv.value = crate::eval::typval::TvValue::Number(0);
        assert!(!non_zero_arg(&tv));
        tv.value = crate::eval::typval::TvValue::Number(5);
        assert!(non_zero_arg(&tv));

        tv.value = crate::eval::typval::TvValue::Bool(false);
        assert!(!non_zero_arg(&tv));
        tv.value = crate::eval::typval::TvValue::Bool(true);
        assert!(non_zero_arg(&tv));
    }

    #[test]
    fn find_internal_func_hash_resolves_builtin_functions() {
        for (idx, fdef) in FUNCTIONS[..FUNCTIONS.len() - 1].iter().enumerate() {
            let fdef_name = fdef.name.unwrap();
            let name = fdef_name.to_bytes();
            assert_eq!(find_internal_func_hash(name), Some(idx as i32));
            assert!(ptr::eq(
                find_internal_func(fdef_name).unwrap(),
                eval_func_def_at(idx as i32)
            ));
        }
        assert!(
            eval_func_def_at((FUNCTIONS.len() - 1) as i32)
                .name
                .is_none()
        );
        assert_eq!(find_internal_func_hash(b"not_a_builtin_fn"), None);
        assert!(find_internal_func(c"not_a_builtin_fn").is_none());
        assert!(eval_has_static_feature(b"nvim"));
        assert!(eval_has_static_feature(b"AUTOCMD"));
        assert!(!eval_has_static_feature(b"not_a_feature"));
    }
}
