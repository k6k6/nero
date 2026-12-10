//! Global Neovim API functions (`src/nvim/api/vim.c`).
#![forbid(unsafe_code)]

use crate::api::buffer::{
    INTERNAL_CALL_MASK, KeyDictKeymap, KeyDictKeymapDel, api_buf_ensure_loaded, nvim_buf_del_keymap,
};
use crate::api::deprecated::{KeyDictEmpty, buffer_del_line, buffer_get_line, buffer_set_line};
use crate::api::private::converter::vim_to_object;
use crate::api::private::helpers::{
    ArrayBuilder, HlMessageChunk, TryState, add_c, api_error, api_metadata, api_set_sctx,
    array_obj, boolean_obj, buffer_obj, copy_array, copy_dict, copy_object, copy_string,
    dict_get_value, dict_obj, dict_set_var, find_buffer_by_handle, find_window_by_handle,
    get_default_stl_hl, integer_obj, nil_obj, parse_hl_msg, put_c, set_mark, static_cstr_as_string,
    string_obj, string_to_array, tabpage_obj, try_enter, try_leave, window_obj,
};
use crate::api::private::validate::{
    Array, Dict, Error, ErrorType, KeyValuePair, NvimString, Object, api_err_exp, api_err_invalid,
    api_err_required,
};
use crate::api::tabpage::{Buffer, Tabpage, Window};
use crate::autocmd::{
    EVENT_BUFADD, EVENT_BUFNEW, EVENT_CHANINFO, apply_autocmds, block_autocmds,
    may_trigger_vim_suspend_resume, unblock_autocmds,
};
use crate::buffer::{
    BCO_ENTER, BCO_NOHELP, BLN_LISTED, BLN_NEW, BLN_NOOPT, Bufref, DOBUF_FIRST, DOBUF_GOTO,
    buf_close_terminal, buf_get_changedtick, buflist_new, buflist_nr2name, bufref_valid, do_buffer,
    read_buffer_into, set_bufref,
};
use crate::channel::{
    TerminalOptions, channel_all_info, channel_alloc, channel_decref, channel_event,
    channel_incref, channel_info, channel_send,
};
use crate::charset::{NL, NUL};
use crate::context::{
    CONTEXT_INIT, CtxStateFlags, K_CTX_BUFS, K_CTX_FUNCS, K_CTX_GVARS, K_CTX_JUMPS, K_CTX_REGS,
    K_CTX_SFUNCS, ctx_free, ctx_from_dict, ctx_load, ctx_save, ctx_to_dict,
};
use crate::cursor::{Linenr, get_cursor_rel_lnum};
use crate::decoration::{NS, decor_redraw_signs};
use crate::drawline::use_cursor_line_highlight;
use crate::drawscreen::{
    UPD_CLEAR, UPD_NOT_VALID, UPD_VALID, redraw_all_later, redraw_buf_later,
    redraw_buf_range_later, redraw_later, setcursor_mayforce, update_screen, win_update_cursorline,
};
use crate::eval::typval::tv_dict_find;
use crate::eval::vars::{
    VV_LNUM, VV_RELNUM, VV_VIRTNUM, get_globvar_dict, get_vimvar_dict, set_vim_var_nr,
};
use crate::ex_docmd::{do_chdir, exec_normal};
use crate::ex_eval::aborting;
use crate::ex_getln::Hlf;
use crate::fold::fold_info;
use crate::globals::*;
use crate::grid::{
    Schar, ScreenGrid, get_win_by_grid_handle, schar_cache_clear, schar_get, win_grid_alloc,
};
use crate::highlight::HlAttrs;
use crate::highlight::{
    KeyDictHighlight, OptionalKeys, dict2hlattrs, highlight_use_hlstate, hl_check_ns,
    hl_get_attr_by_id, hl_inspect, hl_ns_get_attrs, ns_hl_def, win_check_ns_hl,
};
use crate::highlight_group::{
    COLOR_NAME_TABLE, KeyDictGetHighlight, name_to_color, ns_get_hl_defs, syn_check_group,
    syn_id2name,
};
use crate::input::{ins_typebuf, paste_store};
use crate::insexpand::get_cot_flags;
use crate::keycodes::{
    KE_LEFTDRAG, KE_LEFTMOUSE, KE_LEFTRELEASE, KE_MIDDLEMOUSE, KE_MOUSEDOWN, KE_MOUSELEFT,
    KE_MOUSEMOVE, KE_MOUSERIGHT, KE_MOUSEUP, KE_RIGHTMOUSE, KE_X1MOUSE, KE_X2MOUSE, REPTERM_DO_LT,
    REPTERM_FROM_PART, REPTERM_NO_SPECIAL, name_to_mod_mask, vim_strsave_escape_ks,
};
use crate::lua::converter::{Boolean, Float, LUA_NOREF, LuaRef};
use crate::lua::executor::{
    K_RET_NIL_BOOL, K_RET_OBJECT, nlua_exec, nlua_get_global_ref_count, nlua_is_deferred_safe,
};
use crate::mapping::{MAPTYPE_MAP, REMAP_NONE, REMAP_YES, keymap_array, modify_keymap};
use crate::mark::mark_get_global;
use crate::math::xpopcount;
use crate::mbyte::{mb_string2cells, utf_cluster_info, utf_slice2_str_char_info};
use crate::memline::ml_open;
use crate::message::{
    msg_ext_no_fast, msg_id_exists, msg_multihl, verbose_enter, verbose_leave, verbose_stop,
};
use crate::r#move::{changed_window_setting, update_topline, validate_cursor, win_col_off};
use crate::msgpack_rpc::channel::{ChannelStreamType, find_channel, rpc_set_client_info};
use crate::msgpack_rpc::packer::{Integer, ObjHandle};
use crate::msgpack_rpc::unpacker::unpack;
use crate::normal::reset_visual_and_resel;
use crate::option::{
    K_OPT_BUFHIDDEN, K_OPT_BUFTYPE, OPT_LOCAL, OptTarget, buf_copy_options, set_option_direct_for,
};
use crate::option_vars::*;
use crate::optionstr::check_stl_option;
use crate::os::input::{input_blocking, input_enqueue, input_enqueue_mouse, input_enqueue_raw};
use crate::os::proc::{ProcessId, os_proc_children};
use crate::popupmenu::{pum_ext_select_item, pum_set_info};
use crate::register::{
    PUT_CURSEND, do_put, finish_yankreg_from_object, prepare_yankreg_from_object,
};
use crate::runtime::{
    DIP_ALL, DIP_DIRFILE, DOSO_NONE, RuntimeCallback, do_in_runtimepath, do_source, get_lib_dir,
    runtime_get_named, runtime_inspect, script_autoload,
};
use crate::search::{BACKWARD, FORWARD};
use crate::state::{MODE_MAX_LENGTH, get_mode};
use crate::statusline::{
    Foldinfo, Statuscol, build_stl_str_hl_slice, draw_tabline, fillchar_status, win_redr_status,
    win_redr_winbar, with_stl_hltab,
};
use crate::terminal::{
    terminal_alloc, terminal_check_size, terminal_open, terminal_running,
    terminal_set_streamed_paste,
};
use crate::ui::{ui_array, ui_call_screenshot, ui_call_set_restart_on_crash_exit, ui_flush};
use crate::window::{
    WinInfoInfo, global_stl_height, goto_tabpage_tp, goto_tabpage_win, win_find_tabpage,
};
use std::ffi::CStr;

#[cfg(windows)]
use crate::os::proc::os_proc_info;

use crate::extmark::{K_FALSE, K_NONE, K_TRUE};
use crate::os::fs::MAXPATHL;

pub(crate) const ERR_BUFLEN: usize = 256;
pub(crate) const SIGN_SHOW_MAX: usize = 9;

pub(crate) const K_CD_SCOPE_GLOBAL: i32 = 3;

pub(crate) const K_OPT_COT_FLAG_POPUP: u32 = 0x200;

pub(crate) const K_CHANNEL_STREAM_INTERNAL: ChannelStreamType = 4;

const K_CTX_ALL: CtxStateFlags =
    K_CTX_REGS | K_CTX_JUMPS | K_CTX_BUFS | K_CTX_GVARS | K_CTX_SFUNCS | K_CTX_FUNCS;

pub(crate) const HLF_N: i32 = 12;
pub(crate) const HLF_LNA: i32 = 13;
pub(crate) const HLF_LNB: i32 = 14;
pub(crate) const HLF_CLN: i32 = 15;
pub(crate) const HLF_CLS: i32 = 16;
pub(crate) const HLF_SC: i32 = 35;

use crate::highlight::{KEYSET_OPTIDX_HIGHLIGHT_UPDATE, KEYSET_OPTIDX_HIGHLIGHT_URL};
use crate::statusline::{STL_FOLDCOL, STL_SIGNCOL};

const KEYSET_OPTIDX_GET_NS_WINID: u32 = 1;
const KEYSET_OPTIDX_ECHO_OPTS_PERCENT: u32 = 8;
const KEYSET_OPTIDX_OPEN_TERM_ON_INPUT: u32 = 1;
const KEYSET_OPTIDX_OPEN_TERM_FORCE_CRLF: u32 = 2;
const KEYSET_OPTIDX_CONTEXT_TYPES: u32 = 1;
const KEYSET_OPTIDX_CHAN_SET_ADDR: u32 = 1;
const KEYSET_OPTIDX_CHAN_SET_DETACH: u32 = 2;
const KEYSET_OPTIDX_CHAN_SET_TRUST: u32 = 3;
const KEYSET_OPTIDX_EVAL_STATUSLINE_FILLCHAR: u32 = 2;
const KEYSET_OPTIDX_EVAL_STATUSLINE_MAXWIDTH: u32 = 3;
const KEYSET_OPTIDX_EVAL_STATUSLINE_USE_STATUSCOL_LNUM: u32 = 7;
const KEYSET_OPTIDX_COMPLETE_SET_INFO: u32 = 1;
const KEYSET_OPTIDX_REDRAW_BUF: u32 = 1;
const KEYSET_OPTIDX_REDRAW_WIN: u32 = 2;
const KEYSET_OPTIDX_REDRAW_FLUSH: u32 = 3;
const KEYSET_OPTIDX_REDRAW_RANGE: u32 = 4;
const KEYSET_OPTIDX_REDRAW_VALID: u32 = 5;

#[derive(Clone, Copy, Default)]
pub struct KeyDictGetNs {
    pub is_set_get_ns: OptionalKeys,
    pub winid: Window,
}

#[derive(Clone, Copy, Default)]
pub struct KeyDictRuntime {
    pub is_lua: Boolean,
    pub do_source: Boolean,
}

#[derive(Clone, Default)]
pub struct KeyDictEchoOpts {
    pub is_set_echo_opts: OptionalKeys,
    pub err: Boolean,
    pub verbose: Boolean,
    pub _truncate: Boolean,
    pub kind: NvimString,
    pub id: Object,
    pub title: NvimString,
    pub status: NvimString,
    pub percent: Integer,
    pub source: NvimString,
    pub data: Dict,
}

#[derive(Clone, Copy, Default)]
pub struct KeyDictOpenTerm {
    pub is_set_open_term: OptionalKeys,
    pub on_input: LuaRef,
    pub force_crlf: Boolean,
}

#[derive(Clone, Default)]
pub struct KeyDictContext {
    pub is_set_context: OptionalKeys,
    pub types: Array,
}

#[derive(Clone, Default)]
pub struct KeyDictChanSet {
    pub is_set_chan_set: OptionalKeys,
    pub addr: NvimString,
    pub detach: Boolean,
    pub trust: Boolean,
}

#[derive(Clone, Default)]
pub struct KeyDictEvalStatusline {
    pub is_set_eval_statusline: OptionalKeys,
    pub winid: Window,
    pub maxwidth: Integer,
    pub fillchar: NvimString,
    pub highlights: Boolean,
    pub use_winbar: Boolean,
    pub use_tabline: Boolean,
    pub use_statuscol_lnum: Integer,
}

#[derive(Clone, Default)]
pub struct KeyDictCompleteSet {
    pub is_set_complete_set: OptionalKeys,
    pub info: NvimString,
}

#[derive(Clone, Default)]
pub struct KeyDictRedraw {
    pub is_set_redraw: OptionalKeys,
    pub flush: Boolean,
    pub cursor: Boolean,
    pub valid: Boolean,
    pub statuscolumn: Boolean,
    pub statusline: Boolean,
    pub tabline: Boolean,
    pub winbar: Boolean,
    pub range: Array,
    pub win: Window,
    pub buf: Buffer,
}

pub type HlMessage = Vec<HlMessageChunk>;
use crate::api::ui::MAX_SCHAR_SIZE;

#[derive(Clone)]
pub struct MessageData {
    pub source: NvimString,
    pub percent: Integer,
    pub title: NvimString,
    pub status: NvimString,
    pub data: Dict,
}

std::thread_local! {
    static PASTE_CANCELLED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[inline]
fn validate_int(cond: bool, name: &std::ffi::CStr, val: i64) -> Result<(), Error> {
    if !cond {
        Err(api_err_invalid(name, None, val, false))
    } else {
        Ok(())
    }
}

#[inline]
fn validate_s(
    cond: bool,
    name: &std::ffi::CStr,
    val: Option<&std::ffi::CStr>,
) -> Result<(), Error> {
    if !cond {
        Err(api_err_invalid(name, val, 0, true))
    } else {
        Ok(())
    }
}

#[inline]
fn validate_r(cond: bool, name: &std::ffi::CStr) -> Result<(), Error> {
    if !cond {
        Err(api_err_required(name))
    } else {
        Ok(())
    }
}

#[inline]
fn validate_range(cond: bool, name: &std::ffi::CStr) -> Result<(), Error> {
    if !cond {
        Err(api_err_invalid(name, Some(c"out of range"), 0, false))
    } else {
        Ok(())
    }
}

#[inline]
pub const fn is_internal_call(channel_id: u64) -> bool {
    (channel_id & INTERNAL_CALL_MASK) != 0
}

/// Gets a highlight group by name
///
/// similar to |hlID()|, but allocates a new ID if not present.
/// @param[out] err Error details, if any
// DLLEXPORT Integer nvim_get_hl_id_by_name(String name, Error *err) FUNC_API_SINCE(7);
pub fn nvim_get_hl_id_by_name(name: NvimString) -> Result<Integer, Error> {
    let mut tstate = TryState::new();
    try_enter(&mut tstate);
    let ret = syn_check_group(name.as_bytes());
    try_leave(&tstate)?;
    Ok(Integer::from(ret))
}

/// Gets all or specific highlight groups in a namespace.
///
/// @note When the `link` attribute is defined in the highlight definition
///       map, other attributes will not be taking effect (see |:hi-link|).
///
/// @param ns_id Get highlight groups for namespace ns_id |nvim_get_namespaces()|.
///              Use 0 to get global highlight groups |:highlight|.
/// @param opts  Options dict:
///                 - create: (boolean, default true) When highlight group doesn't exist create it.
///                 - id: (integer) Get a highlight definition by id.
///                 - link: (boolean, default true) Show linked group name instead of effective definition |:hi-link|.
///                 - name: (string) Get a highlight definition by name.
///
/// @param[out] err Error details, if any.
/// @return Highlight groups as a map from group name to a highlight definition map as in |nvim_set_hl()|,
///                   or only a single highlight definition map if requested by name or id.
// DLLEXPORT DictAs(get_hl_info) nvim_get_hl(Integer ns_id, Dict(get_highlight) *opts, Arena *arena,
//                                           Error *err) FUNC_API_SINCE(11);
pub fn nvim_get_hl(ns_id: Integer, opts: &mut KeyDictGetHighlight) -> Result<Dict, Error> {
    ns_get_hl_defs(ns_id as NS, &mut *opts)
}

/// Sets a highlight group. By default, replaces the entire definition (e.g. `nvim_set_hl(0, 'Visual', {})`
/// will clear the "Visual" group), unless `update` is specified.
///
/// @note The fg and bg keys also accept the string values `"fg"` or `"bg"`
///       which act as aliases to the corresponding foreground and background
///       values of the Normal group. If the Normal group has not been defined,
///       using these values results in an error.
///
/// @note If `link` is used in combination with other attributes; only the
///       `link` will take effect (see |:hi-link|).
///
/// @param ns_id Namespace id for this highlight |nvim_create_namespace()|.
///              Use 0 to set a highlight group globally |:highlight|.
///              Highlights from non-global namespaces are not active by default, use
///              |nvim_set_hl_ns()| or |nvim_win_set_hl_ns()| to activate them.
/// @param name  Highlight group name, e.g. "ErrorMsg"
/// @param val   Highlight definition map, accepts the following keys:
///                - altfont: boolean
///                - bg: color name or "#RRGGBB", see note.
///                - bg_indexed: boolean. If true, `bg` is an RGB approximation of `ctermbg`
///                  (a palette index). UIs rendering cterm natively may prefer `ctermbg`.
///                - blend: integer between 0 and 100
///                - blink: boolean
///                - bold: boolean
///                - conceal: boolean Concealment at the UI level (terminal SGR), unrelated to |:syn-conceal|.
///                - cterm: cterm attribute map, like |highlight-args|. If not set, cterm attributes
///                  will match those from the attribute map documented above.
///                - ctermbg: Sets background of cterm color |ctermbg|
///                - ctermfg: Sets foreground of cterm color |ctermfg|
///                - default: boolean Don't override existing definition |:hi-default|
///                - dim: boolean
///                - fg: Color name or "#RRGGBB", see note.
///                - fg_indexed: boolean. Same as `bg_indexed`, for `fg` and `ctermfg`.
///                - font: GUI font name (string). Sets |highlight-font|. Use "NONE" to clear.
///                - force: (boolean, default: false) Update the highlight group even if it already exists.
///                - italic: boolean
///                - link: Name of highlight group to link to. |:hi-link|
///                - link_global: Like "link", but always resolved in the global namespace (ns=0).
///                - nocombine: boolean
///                - overline: boolean
///                - reverse: boolean
///                - sp: Color name or "#RRGGBB"
///                - standout: boolean
///                - strikethrough: boolean
///                - undercurl: boolean
///                - underdashed: boolean
///                - underdotted: boolean
///                - underdouble: boolean
///                - underline: boolean
///                - update: (boolean, default: false) Update specified attributes only, leave others unchanged.
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_set_hl(uint64_t channel_id, Integer ns_id, String name, Dict(highlight) *val,
//                            Error *err) FUNC_API_SINCE(7);
pub fn nvim_set_hl(
    channel_id: u64,
    ns_id: Integer,
    name: NvimString,
    val: &mut KeyDictHighlight,
) -> Result<(), Error> {
    let mut tstate = TryState::new();
    try_enter(&mut tstate);
    let hl_id = syn_check_group(name.as_bytes());
    try_leave(&tstate)?;
    if hl_id == 0 {
        return Ok(());
    }
    let mut link_id: i32 = -1;

    if (val.is_set_highlight & (1u64 << KEYSET_OPTIDX_HIGHLIGHT_URL)) != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"Invalid key: 'url'",
        ));
    }

    let update =
        (val.is_set_highlight & (1u64 << KEYSET_OPTIDX_HIGHLIGHT_UPDATE)) != 0 && val.update;
    let mut base_attrs = HlAttrs::default();
    let has_base = update && hl_ns_get_attrs(ns_id as i32, hl_id, None, &mut base_attrs);

    let attrs = dict2hlattrs(
        val,
        true,
        Some(&mut link_id),
        has_base.then_some(&base_attrs),
    )?;
    let save_current_sctx = api_set_sctx(channel_id);
    ns_hl_def(ns_id as NS, hl_id, attrs, link_id, Some(val));
    exc_state().current_sctx.set(save_current_sctx);
    Ok(())
}

/// Gets the active highlight namespace.
///
/// @param opts Optional parameters
///           - winid: (number) |window-ID| for retrieving a window's highlight
///             namespace. A value of -1 is returned when |nvim_win_set_hl_ns()|
///             has not been called for the window (or was called with a namespace
///             of -1).
/// @param[out] err Error details, if any
/// @return Namespace id, or -1
// DLLEXPORT Integer nvim_get_hl_ns(Dict(get_ns) *opts, Error *err) FUNC_API_SINCE(12);
pub fn nvim_get_hl_ns(opts: &mut KeyDictGetNs) -> Result<Integer, Error> {
    if (opts.is_set_get_ns & (1u64 << KEYSET_OPTIDX_GET_NS_WINID)) != 0 {
        let win = crate::api::private::helpers::find_window_by_handle(opts.winid)?;
        Ok(Integer::from(win.w_ns_hl.get()))
    } else {
        Ok(Integer::from(screen_state().ns_hl_global.get()))
    }
}

/// Set active namespace for highlights defined with |nvim_set_hl()|. This can be set for
/// a single window, see |nvim_win_set_hl_ns()|.
///
/// @param ns_id the namespace to use
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_set_hl_ns(Integer ns_id, Error *err) FUNC_API_SINCE(10);
pub fn nvim_set_hl_ns(ns_id: Integer) -> Result<(), Error> {
    validate_int(ns_id >= 0, c"namespace", ns_id)?;
    screen_state().ns_hl_global.set(ns_id as NS);
    hl_check_ns();
    redraw_all_later(UPD_NOT_VALID);
    Ok(())
}

/// Set active namespace for highlights defined with |nvim_set_hl()| while redrawing.
///
/// This function is meant to be called while redrawing, primarily from
/// |nvim_set_decoration_provider()| on_win and on_line callbacks, which
/// are allowed to change the namespace during a redraw cycle.
///
/// @param ns_id the namespace to activate
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_set_hl_ns_fast(Integer ns_id, Error *err) FUNC_API_SINCE(10) FUNC_API_FAST;
pub fn nvim_set_hl_ns_fast(ns_id: Integer) -> Result<(), Error> {
    screen_state().ns_hl_fast.set(ns_id as NS);
    hl_check_ns();
    Ok(())
}

/// Sends input-keys to Nvim, subject to various quirks controlled by `mode` flags. This is
/// a blocking call, unlike |nvim_input()|.
///
/// On execution error: does not fail, but updates v:errmsg.
///
/// To input keycodes like [<C-o>], pass the result of |nvim_replace_termcodes()|:
///
/// ```vim
/// :let key = nvim_replace_termcodes('<C-o>', v:true, v:false, v:true)
/// :call nvim_feedkeys(key, 'n', v:false)
/// ```
///
/// @param keys         Keys to send as input.
/// @param mode         Behavior flags, see |feedkeys()|.
/// @param escape_ks    If true, escape K_SPECIAL bytes in `keys`. Should be false if you used
///                     |nvim_replace_termcodes()|, else true.
/// @see feedkeys()
/// @see vim_strsave_escape_ks
// DLLEXPORT void nvim_feedkeys(String keys, String mode, Boolean escape_ks) FUNC_API_SINCE(1);
pub fn nvim_feedkeys(keys: NvimString, mode: NvimString, escape_ks: Boolean) {
    let mut remap = true;
    let mut insert = false;
    let mut typed = false;
    let mut execute = false;
    let mut dangerous = false;
    let mut lowlevel = false;

    for &b in mode.as_bytes() {
        match b {
            b'n' => remap = false,
            b'm' => remap = true,
            b't' => typed = true,
            b'i' => insert = true,
            b'x' => execute = true,
            b'!' => dangerous = true,
            b'L' => lowlevel = true,
            _ => {}
        }
    }

    if keys.size == 0 && !execute {
        return;
    }

    let owned_keys_esc = if escape_ks {
        Some(vim_strsave_escape_ks(keys.as_bytes()))
    } else {
        None
    };
    let keys_cstr = owned_keys_esc.as_deref().unwrap_or_else(|| keys.as_cstr());
    if lowlevel {
        input_enqueue_raw(keys_cstr.to_bytes());
    } else {
        ins_typebuf(
            keys_cstr,
            if remap { REMAP_YES } else { REMAP_NONE },
            if insert {
                0
            } else {
                input_state().typebuf.tb_len.get()
            },
            !typed,
            false,
        );
        if input_state().vgetc_busy.get() != 0 {
            input_state().typebuf_was_filled.set(true);
        }
    }
    drop(owned_keys_esc);

    if execute {
        let save_msg_scroll = msg_state().msg_scroll.get();
        msg_state().msg_scroll.set(0);
        if !dangerous {
            input_state()
                .ex_normal_busy
                .set(input_state().ex_normal_busy.get() + (1));
        }
        exec_normal(true, lowlevel);
        if !dangerous {
            input_state()
                .ex_normal_busy
                .set(input_state().ex_normal_busy.get() - (1));
        }
        msg_state()
            .msg_scroll
            .set(msg_state().msg_scroll.get() | (save_msg_scroll));
    }
}

/// Queues raw user-input. Unlike |nvim_feedkeys()|, this uses a low-level input buffer and the call
/// is non-blocking (input is processed asynchronously by the eventloop).
///
/// To input blocks of text, |nvim_paste()| is much faster and should be preferred.
///
/// On execution error: does not fail, but updates v:errmsg.
///
/// @note |keycodes| like [<CR>] are translated, so "<" is special.
///       To input a literal "<", send [<LT>].
///
/// @note For mouse events use |nvim_input_mouse()|. The pseudokey form
///       `<LeftMouse><col,row>` is deprecated since |api-level| 6.
///
/// @param keys to be typed
/// @return Number of bytes actually written (can be fewer than
///         requested if the buffer becomes full).
// DLLEXPORT Integer nvim_input(uint64_t channel_id, String keys) FUNC_API_SINCE(1) FUNC_API_FAST;
pub fn nvim_input(channel_id: u64, keys: NvimString) -> Integer {
    may_trigger_vim_suspend_resume(false);
    input_enqueue(channel_id, keys) as Integer
}

/// Send mouse event from GUI.
///
/// Non-blocking: does not wait on any result, but queues the event to be
/// processed soon by the event loop.
///
/// @note Currently this doesn't support "scripting" multiple mouse events
///       by calling it multiple times in a loop: the intermediate mouse
///       positions will be ignored. It should be used to implement real-time
///       mouse input in a GUI. The deprecated pseudokey form
///       (`<LeftMouse><col,row>`) of |nvim_input()| has the same limitation.
///
/// @param button Mouse button: one of "left", "right", "middle", "wheel", "move",
///               "x1", "x2".
/// @param action For ordinary buttons, one of "press", "drag", "release".
///               For the wheel, one of "up", "down", "left", "right". Ignored for "move".
/// @param modifier String of modifiers each represented by a single char.
///                 The same specifiers are used as for a key press, except
///                 that the "-" separator is optional, so "C-A-", "c-a"
///                 and "CA" can all be used to specify Ctrl+Alt+click.
/// @param grid Grid number (used by |ui-multigrid| client), or 0 to let Nvim decide positioning of
///             windows. For more information, see [dev-ui-multigrid]
/// @param row Mouse row-position (zero-based, like redraw events)
/// @param col Mouse column-position (zero-based, like redraw events)
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_input_mouse(String button, String action, String modifier, Integer grid,
//                                 Integer row, Integer col, Error *err) FUNC_API_SINCE(6)
//   FUNC_API_FAST;
pub fn nvim_input_mouse(
    button: NvimString,
    action: NvimString,
    modifier: NvimString,
    grid: Integer,
    row: Integer,
    col: Integer,
) -> Result<(), Error> {
    may_trigger_vim_suspend_resume(false);

    let valid = 'check: {
        if button.data.is_null() || action.data.is_null() {
            break 'check None;
        }

        let mut code: i32 = match button.cstr_bytes() {
            b"left" => i32::from(KE_LEFTMOUSE),
            b"middle" => i32::from(KE_MIDDLEMOUSE),
            b"right" => i32::from(KE_RIGHTMOUSE),
            b"wheel" => i32::from(KE_MOUSEDOWN),
            b"x1" => i32::from(KE_X1MOUSE),
            b"x2" => i32::from(KE_X2MOUSE),
            b"move" => i32::from(KE_MOUSEMOVE),
            _ => break 'check None,
        };

        if code == i32::from(KE_MOUSEDOWN) {
            match action.cstr_bytes() {
                b"down" => code = i32::from(KE_MOUSEUP),
                b"up" => {}
                b"left" => code = i32::from(KE_MOUSERIGHT),
                b"right" => code = i32::from(KE_MOUSELEFT),
                _ => break 'check None,
            }
        } else if code != i32::from(KE_MOUSEMOVE) {
            match action.cstr_bytes() {
                b"press" => {}
                b"drag" => code += i32::from(KE_LEFTDRAG) - i32::from(KE_LEFTMOUSE),
                b"release" => code += i32::from(KE_LEFTRELEASE) - i32::from(KE_LEFTMOUSE),
                _ => break 'check None,
            }
        }

        Some(code)
    };

    let Some(code) = valid else {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"invalid button or action",
        ));
    };

    let mut modmask: i32 = 0;
    for &byte in modifier.as_bytes() {
        if byte == b'-' {
            continue;
        }
        let m = name_to_mod_mask(i32::from(byte));
        if m == 0 {
            return Err(api_error!(
                ErrorType::ErrorTypeValidation,
                c"Invalid modifier: %c",
                i32::from(byte),
            ));
        }
        modmask |= m;
    }

    input_enqueue_mouse(code, modmask as u8, grid as i32, row as i32, col as i32);
    Ok(())
}

/// Converts terminal codes and |keycodes| ([<CR>], [<Esc>], …) in a key sequence, to the internal
/// representation. See also Lua |vim.keycode()|.
///
/// @see replace_termcodes
/// @see cpoptions
///
/// @param str        String to be converted.
/// @param from_part  Legacy Vim parameter. Usually true.
/// @param do_lt      Also translate [<lt>]. Ignored if `special` is false.
/// @param special    Replace |keycodes|, e.g. [<CR>] becomes a "\r" char.
// DLLEXPORT String nvim_replace_termcodes(String str, Boolean from_part, Boolean do_lt,
//                                         Boolean special) FUNC_API_SINCE(1) FUNC_API_FAST
//   FUNC_API_RET_ALLOC;
pub fn nvim_replace_termcodes(
    str_: NvimString,
    from_part: Boolean,
    do_lt: Boolean,
    special: Boolean,
) -> NvimString {
    if str_.size == 0 {
        return NvimString::new();
    }

    let mut flags: i32 = 0;
    if from_part {
        flags |= REPTERM_FROM_PART;
    }
    if do_lt {
        flags |= REPTERM_DO_LT;
    }
    if !special {
        flags |= REPTERM_NO_SPECIAL;
    }

    let mut out = opt_vars()
        .p_cpo
        .with_bytes(|cpo| {
            crate::keycodes::replace_termcodes_vec(str_.as_bytes(), false, 0, flags, None, cpo)
        })
        .unwrap_or_default();
    if let Some(nul_pos) = out.iter().position(|&b| b == 0) {
        out.truncate(nul_pos + 1);
    } else {
        out.push(0);
    }
    NvimString::from_vec_with_nul(out)
}

/// Executes Lua code. Arguments are available as `...` inside the chunk. The chunk can return
/// a value.
///
/// Only statements are executed. To evaluate an expression, prefix it with "return": `return
/// my_function(...)`
///
/// Example:
/// ```lua
/// local peer = vim.fn.jobstart({ vim.v.progpath, '--clean', '--embed' }, { rpc=true })
/// vim.print(vim.rpcrequest(peer, 'nvim_exec_lua', [[
///       local a, b = ...
///       return ('result: %s'):format(a + b)
///     ]],
///     { 1, 3 }
///   )
/// )
/// ```
///
/// @param code       Lua code to execute.
/// @param args       Arguments to the Lua code.
/// @param[out] err   Lua error raised while parsing or executing the Lua code.
///
/// @return           Value returned by the Lua code (if any), or NIL.
// DLLEXPORT Object nvim_exec_lua(String code, Array args, Arena *arena,
//                                Error *err) FUNC_API_SINCE(7) FUNC_API_REMOTE_ONLY;
pub fn nvim_exec_lua(code: NvimString, args: Array) -> Result<Object, Error> {
    nlua_exec(code, None, args, K_RET_OBJECT)
}

/// Like |nvim_exec_lua()|, but can be called during |api-fast| contexts.
///
/// Execute Lua code. Parameters (if any) are available as `...` inside the
/// chunk. The chunk can return a value.
///
/// Only statements are executed. To evaluate an expression, prefix it
/// with `return`: return my_function(...)
///
/// @param code       Lua code to execute
/// @param args       Arguments to the code
/// @param[out] err   Details of an error encountered while parsing
///                   or executing the Lua code.
///
/// @return           Return value of Lua code if present or NIL.
// DLLEXPORT Object nvim__exec_lua_fast(String code, Array args, Arena *arena,
//                                      Error *err) FUNC_API_SINCE(14) FUNC_API_REMOTE_ONLY
//   FUNC_API_FAST;
pub fn nvim_exec_lua_fast(code: NvimString, args: Array) -> Result<Object, Error> {
    nvim_exec_lua(code, args)
}

/// Calculates the number of display cells occupied by `text`.
///
/// The width of unprintable chars is the same as the replacement
/// text generated by |strtrans()|, including for TAB characters.
/// These are 2 or 4 cells for unprintable bytes, and up to 6 cells
/// for unprintable unicode chars.
///
/// 'ambiwidth' option and 'display' `uhex` flag apply, as well
/// as overrides set with |setcellwidths()|
///
/// @param text       Some text
/// @param[out] err   Error details, if any
/// @return Number of cells
// DLLEXPORT Integer nvim_strwidth(String text, Error *err) FUNC_API_SINCE(1);
pub fn nvim_strwidth(text: NvimString) -> Result<Integer, Error> {
    validate_s(
        text.size <= (i32::MAX as usize),
        c"text length",
        Some(c"(too long)"),
    )?;
    Ok(mb_string2cells(text.as_bytes()) as Integer)
}

/// Gets the paths contained in |runtime-search-path|.
///
/// @return List of paths
// DLLEXPORT ArrayOf(String) nvim_list_runtime_paths(Arena *arena, Error *err) FUNC_API_SINCE(1);
pub fn nvim_list_runtime_paths() -> Result<Array, Error> {
    nvim_get_runtime_file(NvimString::new(), true)
}

/// @nodoc
// DLLEXPORT Array nvim__runtime_inspect(Arena *arena);
pub fn nvim_runtime_inspect() -> Array {
    runtime_inspect()
}

/// Finds files in runtime directories, in 'runtimepath' order.
///
/// "name" can contain wildcards. For example
/// `nvim_get_runtime_file("colors/*.{vim,lua}", true)` will return all color
/// scheme files. Always use forward slashes (/) in the search pattern for
/// subdirectories regardless of platform.
///
/// It is not an error to not find any files. An empty array is returned then.
///
/// @param name pattern of files to search for
/// @param all whether to return all matches or only the first
/// @return list of absolute paths to the found files
// DLLEXPORT ArrayOf(String) nvim_get_runtime_file(String name, Boolean all, Arena *arena,
//                                                 Error *err) FUNC_API_SINCE(7) FUNC_API_FAST;
pub fn nvim_get_runtime_file(name: NvimString, all: Boolean) -> Result<Array, Error> {
    let mut files: Vec<std::ffi::CString> = Vec::new();

    let flags = DIP_DIRFILE | if all { DIP_ALL } else { 0 };
    let mut tstate = TryState::new();
    try_enter(&mut tstate);
    do_in_runtimepath(
        if name.size != 0 { name.as_cstr() } else { c"" },
        flags,
        &mut RuntimeCallback::FindRuntime(&mut files),
    );
    try_leave(&tstate)?;

    let mut rv = ArrayBuilder::new();
    for fname in &files {
        rv.push(crate::api::private::helpers::cstr_to_nonnull_obj(Some(
            fname.as_c_str(),
        )));
    }
    Ok(crate::api::private::helpers::take_arraybuilder(&mut rv))
}

/// @nodoc
// DLLEXPORT String nvim__get_lib_dir(void) FUNC_API_RET_ALLOC;
pub fn nvim_get_lib_dir() -> NvimString {
    get_lib_dir().map_or(NvimString::new(), |s| {
        crate::api::private::helpers::cstr_to_string(Some(s.as_c_str()))
    })
}

/// Find files in runtime directories
///
/// @param pat pattern of files to search for
/// @param all whether to return all matches or only the first
/// @param opts is_lua: only search Lua subdirs
/// @return list of absolute paths to the found files
// DLLEXPORT ArrayOf(String) nvim__get_runtime(ArrayOf(String) pat, Boolean all, Dict(runtime) *opts,
//                                             Arena *arena, Error *err) FUNC_API_SINCE(8)
//   FUNC_API_FAST;
pub fn nvim_get_runtime(
    pat: Array,
    all: Boolean,
    opts: &mut KeyDictRuntime,
) -> Result<Array, Error> {
    if opts.do_source && !nlua_is_deferred_safe() {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"%s",
            c"'do_source' used in fast callback",
        ));
    }

    let res = runtime_get_named(opts.is_lua, pat, all);
    if opts.do_source {
        for i in 0..res.size {
            let name = res[i].as_string().expect("string Object").clone();
            do_source(name.as_cstr(), false, DOSO_NONE, None);
        }
    }
    Ok(res)
}

/// Changes the global working directory.
///
/// @param dir      Directory path
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_set_current_dir(String dir, Error *err) FUNC_API_SINCE(1);
pub fn nvim_set_current_dir(dir: NvimString) -> Result<(), Error> {
    validate_s(dir.size < MAXPATHL, c"directory name", Some(c"(too long)"))?;
    let mut tstate = TryState::new();
    try_enter(&mut tstate);
    do_chdir(
        (!dir.data.is_null()).then(|| dir.as_bytes()),
        K_CD_SCOPE_GLOBAL,
    );
    try_leave(&tstate)
}

/// Gets the current line.
///
/// @param[out] err Error details, if any
/// @return Current line string
// DLLEXPORT String nvim_get_current_line(Arena *arena, Error *err) FUNC_API_SINCE(1);
pub fn nvim_get_current_line() -> Result<NvimString, Error> {
    buffer_get_line(
        curbuf().b_fnum.get(),
        Integer::from(curwin().w_cursor.get().lnum - 1),
    )
}

/// Sets the text on the current line.
///
/// @param line     Line contents
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_set_current_line(String line, Arena *arena,
//                                      Error *err) FUNC_API_SINCE(1) FUNC_API_TEXTLOCK;
pub fn nvim_set_current_line(line: NvimString) -> Result<(), Error> {
    buffer_set_line(
        curbuf().b_fnum.get(),
        Integer::from(curwin().w_cursor.get().lnum - 1),
        line,
    )
}

/// Deletes the current line.
///
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_del_current_line(Arena *arena, Error *err) FUNC_API_SINCE(1) FUNC_API_TEXTLOCK;
pub fn nvim_del_current_line() -> Result<(), Error> {
    buffer_del_line(
        curbuf().b_fnum.get(),
        Integer::from(curwin().w_cursor.get().lnum - 1),
    )
}

/// Gets a global (g:) variable.
///
/// @param name     Variable name
/// @param[out] err Error details, if any
/// @return Variable value
// DLLEXPORT Object nvim_get_var(String name, Arena *arena, Error *err) FUNC_API_SINCE(1);
pub fn nvim_get_var(name: NvimString) -> Result<Object, Error> {
    let name_cstr = name.as_opt_cstr().unwrap_or(c"");
    let mut di = tv_dict_find(Some(&*get_globvar_dict()), name_cstr, name.size as isize);
    if di.is_none() {
        let found = script_autoload(name.as_bytes(), false) && !aborting();
        if !found {
            return Err(api_error!(
                ErrorType::ErrorTypeValidation,
                c"Key not found: %s",
                name,
            ));
        }
        di = tv_dict_find(Some(&*get_globvar_dict()), name_cstr, name.size as isize);
    }
    let Some(di) = di else {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"Key not found: %s",
            name,
        ));
    };
    Ok(vim_to_object(&di.tv()))
}

/// Sets a global (g:) variable.
///
/// @param name     Variable name
/// @param value    Variable value
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_set_var(String name, Object value, Error *err) FUNC_API_SINCE(1);
pub fn nvim_set_var(name: NvimString, value: Object) -> Result<(), Error> {
    dict_set_var(&get_globvar_dict(), name, value, false, false)?;
    Ok(())
}

/// Removes a global (g:) variable.
///
/// @param name     Variable name
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_del_var(String name, Error *err) FUNC_API_SINCE(1);
pub fn nvim_del_var(name: NvimString) -> Result<(), Error> {
    dict_set_var(&get_globvar_dict(), name, nil_obj(), true, false)?;
    Ok(())
}

/// Gets a v: variable.
///
/// @param name     Variable name
/// @param[out] err Error details, if any
/// @return         Variable value
// DLLEXPORT Object nvim_get_vvar(String name, Arena *arena, Error *err) FUNC_API_SINCE(1);
pub fn nvim_get_vvar(name: NvimString) -> Result<Object, Error> {
    dict_get_value(Some(&get_vimvar_dict()), name)
}

/// Sets a v: variable, if it is not readonly.
///
/// @param name     Variable name
/// @param value    Variable value
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_set_vvar(String name, Object value, Error *err) FUNC_API_SINCE(6);
pub fn nvim_set_vvar(name: NvimString, value: Object) -> Result<(), Error> {
    dict_set_var(&get_vimvar_dict(), name, value, false, false)?;
    Ok(())
}

/// Prints a message given by a list of `[text, hl_group]` "chunks". Emits a |Progress| event if
/// `kind='progress'`.
///
/// Returns a message-id, which can be given in later calls to update an existing message. The
/// message-id is an autogenerated integer, or a user-defined string. The id "address space" is
/// global, so plugins specifying a string id should use qualified names such as "my.msg.id" to
/// avoid unintentional conflicts.
///
/// Example:
/// ```lua
/// vim.api.nvim_echo({ { 'chunk1-line1\nchunk1-line2\n' }, { 'chunk2-line1' } }, true)
/// ```
///
/// @param chunks List of `[text, hl_group]` pairs, where each is a `text` string highlighted by
///               the (optional) name or ID `hl_group`.
/// @param history  if true, add to |message-history|.
/// @param opts  Optional parameters.
///          - data (`table?`) Dict of arbitrary data, available in |Progress| |event-data|.
///          - err (`boolean?`)  Treat the message like `:echoerr`. Sets `hl_group` to |hl-ErrorMsg| by default.
///          - id (`integer|string?`) Message-id returned by a previous `nvim_echo` call, or
///            a user-defined id (string). If existing message has this id, it will be updated
///            instead of creating a new message.
///          - kind (`string?`) Decides the |ui-messages| kind in the emitted message. Set "progress"
///            to emit a |progress-message|.
///          - percent (`integer?`) |progress-message| percentage, or nil to signal "unknown progress".
///          - source (`string?`) |progress-message| source.
///          - status (`string?`) |progress-message| status:
///            - "success": Process completed successfully.
///            - "running": Process is ongoing.
///            - "failed": Process failed.
///            - "cancel": Process should be cancelled. Progress owner must handle the |Progress|
///              event to perform the cancellation.
///          - title (`string?`) Message title. Only for |progress-message| currently.
///          - verbose (`boolean?`) Message is controlled by the 'verbose' option. `nero -V3log` will write the
///            message to the "log" file instead of standard output.
/// @return Message-id, or -1 if message wasn't shown.
// DLLEXPORT Union(Integer, String) nvim_echo(ArrayOf(Tuple(String, *HLGroupID)) chunks,
//                                            Boolean history, Dict(echo_opts) *opts,
//                                            Error *err) FUNC_API_SINCE(7);
pub fn nvim_echo(
    chunks: Array,
    history: Boolean,
    opts: &mut KeyDictEchoOpts,
) -> Result<Object, Error> {
    let mut hl_msg = parse_hl_msg(chunks, opts.err)?;

    let mut kind = opts.kind.as_opt_cstr();
    if opts.verbose {
        verbose_enter();
    } else if kind.is_none() {
        kind = Some(if opts.err {
            c"echoerr"
        } else if history {
            c"echomsg"
        } else {
            c"echo"
        });
    }

    let is_progress = kind.map(std::ffi::CStr::to_bytes) == Some(b"progress");
    let mut needs_clear = !history;
    let has_percent = (opts.is_set_echo_opts & (1u64 << KEYSET_OPTIDX_ECHO_OPTS_PERCENT)) != 0;

    if !is_progress
        && (opts.status.size != 0
            || opts.title.size != 0
            || has_percent
            || opts.data.size != 0
            || opts.source.size != 0)
    {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"Conflict: title/source/status/percent/data not allowed with kind='%s'",
            kind,
        ));
    }

    if is_progress
        && !matches!(
            opts.status.cstr_bytes(),
            b"success" | b"failed" | b"running" | b"cancel"
        )
    {
        return Err(api_err_exp(
            c"status",
            c"success|failed|running|cancel",
            opts.status.as_opt_cstr(),
        ));
    }

    validate_range(
        !is_progress || !has_percent || (opts.percent >= 0 && opts.percent <= 100),
        c"percent",
    )?;

    validate_r(!is_progress || opts.source.size != 0, c"opts.source")?;

    validate_s(
        !is_progress || opts.source.cstr_bytes() != b"nvim",
        c"source",
        opts.source.as_opt_cstr(),
    )?;

    if let Object::Integer(id) = &opts.id {
        validate_int(msg_id_exists(*id), c"id", *id)?;
    }

    let mut msg_data = MessageData {
        source: opts.source.clone(),
        percent: if has_percent { opts.percent } else { -1 },
        title: opts.title.clone(),
        status: opts.status.clone(),
        data: opts.data.clone(),
    };

    let save_nwr = msg_state().need_wait_return.get();
    let save_lines_left = msg_state().lines_left.get();
    let save_msg_didany = msg_state().msg_didany.get();
    if opts._truncate {
        msg_state()
            .no_wait_return
            .set(msg_state().no_wait_return.get() + (1));
        msg_state().lines_left.set(0);
        msg_state().msg_didany.set(true);
        msg_state().msg_no_more.set(true);
    }
    msg_ext_no_fast();
    let id = msg_multihl(
        opts.id.clone(),
        &mut hl_msg,
        kind,
        history,
        opts.err,
        Some(&mut msg_data),
        &mut needs_clear,
        false,
    );
    if opts._truncate {
        msg_state().msg_no_more.set(false);
        msg_state().msg_didany.set(save_msg_didany);
        msg_state().lines_left.set(save_lines_left);
        msg_state()
            .no_wait_return
            .set(msg_state().no_wait_return.get() - (1));
        msg_state().need_wait_return.set(save_nwr);
    }

    if opts.verbose {
        verbose_leave();
        verbose_stop();
    }

    Ok(id)
}

/// Gets the current list of buffers.
///
/// Includes unlisted (unloaded/deleted) buffers, like `:ls!`.
/// Use |nvim_buf_is_loaded()| to check if a buffer is loaded.
///
/// @return List of buffer ids
// DLLEXPORT ArrayOf(Buffer) nvim_list_bufs(Arena *arena) FUNC_API_SINCE(1);
pub fn nvim_list_bufs() -> Array {
    let n = for_all_buffers_ptr().count();
    let mut rv = Array::with_capacity(n);
    for b in for_all_buffers_ptr() {
        add_c(&mut rv, buffer_obj(b.b_fnum.get()));
    }
    rv
}

/// Gets the current buffer.
///
/// @return Buffer id
// DLLEXPORT Buffer nvim_get_current_buf(void) FUNC_API_SINCE(1);
pub fn nvim_get_current_buf() -> Buffer {
    curbuf().b_fnum.get()
}

/// Sets the current window's buffer to `buf`.
///
/// @param buf   Buffer id
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_set_current_buf(Buffer buf, Error *err) FUNC_API_SINCE(1) FUNC_API_TEXTLOCK;
pub fn nvim_set_current_buf(buf: Buffer) -> Result<(), Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;
    let mut tstate = TryState::new();
    try_enter(&mut tstate);
    do_buffer(DOBUF_GOTO, DOBUF_FIRST, FORWARD, b.b_fnum.get(), 0);
    try_leave(&tstate)
}

/// Gets the current list of all |window-ID|s in all tabpages.
///
/// @return List of |window-ID|s
// DLLEXPORT ArrayOf(Window) nvim_list_wins(Arena *arena) FUNC_API_SINCE(1);
pub fn nvim_list_wins() -> Array {
    let mut n = 0usize;
    for tp in for_all_tabpages_ptr() {
        for _wp in for_all_windows_in_tab_ptr(&tp) {
            n += 1;
        }
    }

    let mut rv = Array::with_capacity(n);
    for tp in for_all_tabpages_ptr() {
        for wp in for_all_windows_in_tab_ptr(&tp) {
            add_c(&mut rv, window_obj(wp.handle));
        }
    }
    rv
}

/// Gets the current window.
///
/// @return |window-ID|
// DLLEXPORT Window nvim_get_current_win(void) FUNC_API_SINCE(1);
pub fn nvim_get_current_win() -> Window {
    curwin().handle
}

/// Navigates to the given window (and tabpage, implicitly).
///
/// @param win |window-ID| to focus
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_set_current_win(Window win, Error *err) FUNC_API_SINCE(1) FUNC_API_TEXTLOCK;
pub fn nvim_set_current_win(win: Window) -> Result<(), Error> {
    let w = crate::api::private::helpers::find_window_by_handle(win)?;
    let mut tstate = TryState::new();
    try_enter(&mut tstate);
    if w.w_buffer.get() != workspace_state().curbuf.get() {
        reset_visual_and_resel();
    }
    goto_tabpage_win(&win_find_tabpage(&w).unwrap(), &w);
    try_leave(&tstate)
}

/// Creates a new, empty, unnamed buffer.
///
/// @param listed Sets 'buflisted'
/// @param scratch Creates a "throwaway" |scratch-buffer| for temporary work
///                (always 'nomodified'). Also sets 'nomodeline' on the buffer.
/// @param[out] err Error details, if any
/// @return Buffer id, or 0 on error
// DLLEXPORT Buffer nvim_create_buf(Boolean listed, Boolean scratch, Error *err) FUNC_API_SINCE(6);
pub fn nvim_create_buf(listed: Boolean, scratch: Boolean) -> Result<Buffer, Error> {
    let mut ret: Buffer = 0;
    let mut tstate = TryState::new();
    try_enter(&mut tstate);
    'create: {
        block_autocmds();
        let Some(buf) = buflist_new(
            None,
            None,
            0,
            BLN_NOOPT | BLN_NEW | if listed { BLN_LISTED } else { 0 },
        ) else {
            unblock_autocmds();
            break 'create;
        };
        if !ml_open(&buf) {
            unblock_autocmds();
            break 'create;
        }
        let tick = buf_get_changedtick(&buf);
        buf.b_last_changedtick.set(tick);
        buf.b_last_changedtick_i.set(tick);
        buf.b_last_changedtick_pum.set(tick);

        buf_copy_options(&buf, BCO_ENTER | BCO_NOHELP);

        if scratch {
            set_option_direct_for(
                K_OPT_BUFHIDDEN,
                string_obj(static_cstr_as_string(c"hide")),
                OPT_LOCAL,
                0,
                OptTarget::Buf(buf.clone()),
            );
            set_option_direct_for(
                K_OPT_BUFTYPE,
                string_obj(static_cstr_as_string(c"nofile")),
                OPT_LOCAL,
                0,
                OptTarget::Buf(buf.clone()),
            );
            assert!(buf.b_ml.ml_mfp.borrow().as_ref().unwrap().mf_fd < 0);
            buf.b_p_swf.set(false);
            buf.b_p_ml.set(false);
        }

        unblock_autocmds();

        let buf_ptr = buf;
        let mut bufref = Bufref::new();
        set_bufref(&mut bufref, buf_ptr.opt());
        if apply_autocmds(EVENT_BUFNEW, None, None, false, buf_ptr.opt())
            && !bufref_valid(Some(&bufref))
        {
            break 'create;
        }
        if listed
            && apply_autocmds(EVENT_BUFADD, None, None, false, buf_ptr.opt())
            && !bufref_valid(Some(&bufref))
        {
            break 'create;
        }

        ret = buf_ptr.b_fnum.get();
    }
    try_leave(&tstate)?;

    if ret == 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Failed to create buffer",
        ));
    }
    Ok(ret)
}

/// Open a terminal instance in a buffer
///
/// By default (and currently the only option) the terminal will not be
/// connected to an external process. Instead, input sent on the channel
/// will be echoed directly by the terminal. This is useful to display
/// ANSI terminal sequences returned as part of an RPC message, or similar.
///
/// Note: |:ls| reports the buffer as "R" (running) until the channel is closed. |chanclose()|
///
/// Note: To initialize the terminal size, display the buffer in a window first. E.g. for a floating display,
/// 1. Create an empty buffer using |nvim_create_buf()|.
/// 2. Display it with |nvim_open_win()|.
/// 3. Call nvim_open_term().
/// 4. Then calling |nvim_chan_send()| will process sequences in a virtual terminal with the
///    intended size (defined by the window width/height).
///
/// Example: this `TermHl` command can be used to display and highlight raw ANSI termcodes, so you
/// can use Nvim as a "scrollback pager" (for terminals like kitty): [ansi-colorize]()
/// [terminal-scrollback-pager]()
///
/// ```lua
/// vim.api.nvim_create_user_command('TermHl', function()
///   vim.api.nvim_open_term(0)
/// end, { desc = 'Highlights ANSI termcodes in curbuf' })
/// ```
///
/// @param buf Buffer which displays the PTY output. The initial buffer contents (if any) will be
///            written to the PTY.
/// @param opts   Optional parameters.
///          - force_crlf: (boolean, default: true) Convert "\n" to "\r\n".
///          - on_input: (`fun("input", chan: integer, buf: integer, data: string)`) Function invoked
///            when the terminal emits bytes, see above. |textlock| applies. May call
///            |nvim_chan_send()| directly.
/// @param[out] err Error details, if any
/// @return Channel id, or 0 on error
// DLLEXPORT Integer nvim_open_term(Buffer buf, Dict(open_term) *opts,
//                                  Error *err) FUNC_API_SINCE(7) FUNC_API_TEXTLOCK;
pub fn nvim_open_term(buf: Buffer, opts: &mut KeyDictOpenTerm) -> Result<Integer, Error> {
    let b = api_buf_ensure_loaded(buf)?;

    let mut may_read_buffer = true;
    if !b.terminal.get().is_null() {
        if terminal_running(b.terminal.get().borrow()) {
            return Err(api_error!(
                ErrorType::ErrorTypeException,
                c"Terminal already connected to buffer %d",
                b.b_fnum.get(),
            ));
        }

        buf_close_terminal(&b);

        may_read_buffer = false;
    }

    let mut cb = LUA_NOREF;
    if (opts.is_set_open_term & (1u64 << KEYSET_OPTIDX_OPEN_TERM_ON_INPUT)) != 0 {
        cb = opts.on_input;
        opts.on_input = LUA_NOREF;
    }

    let force_crlf = if (opts.is_set_open_term & (1u64 << KEYSET_OPTIDX_OPEN_TERM_FORCE_CRLF)) != 0
    {
        opts.force_crlf
    } else {
        true
    };

    let chan = channel_alloc(K_CHANNEL_STREAM_INTERNAL);
    chan.internal
        .set(crate::channel::InternalState { cb, closed: false });
    let topts = TerminalOptions {
        chan_id: chan.id,
        width: (curwin().w_view_width.get() - win_col_off(&curwin())).max(0) as u16,
        height: curwin().w_view_height.get() as u16,
        force_crlf,
    };

    let mut contents: Vec<u8> = Vec::new();
    if may_read_buffer {
        let line_count = b.b_ml.ml_line_count.get();
        read_buffer_into(Some(&b), 1, line_count, &mut contents);
    }

    channel_incref(&chan);

    chan.term.set(terminal_alloc(&b, topts));

    terminal_open(chan.term.get(), &b);

    if !chan.term.get().is_null() {
        terminal_check_size(chan.term.get());
    }

    let chan_id = chan.id;
    channel_decref(&chan);

    if !contents.is_empty() {
        let mut error = None;

        channel_send(chan_id, contents, &mut error);

        if let Some(err_str) = error {
            return Err(api_error!(ErrorType::ErrorTypeValidation, c"%s", err_str));
        }
    }

    Ok(chan_id as Integer)
}

/// Sends raw data to channel `chan`. |channel-bytes|
/// - For a job, it writes it to the stdin of the process.
/// - For the stdio channel |channel-stdio|, it writes to Nvim's stdout.
/// - For an internal terminal instance (|nvim_open_term()|) it writes directly to terminal output.
///
/// This function writes raw data, not RPC messages. Use |vim.rpcrequest()| and |vim.rpcnotify()| if
/// the channel expects RPC messages (i.e. it was created with `rpc=true`).
///
/// To write data to the |TUI| host terminal, see |nvim_ui_send()|.
///
/// @param chan Channel id
/// @param data Data to write. |api-string|
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_chan_send(Integer chan, String data,
//                               Error *err) FUNC_API_SINCE(7) FUNC_API_REMOTE_ONLY FUNC_API_LUA_ONLY;
pub fn nvim_chan_send(chan: Integer, data: NvimString) -> Result<(), Error> {
    if data.size == 0 {
        return Ok(());
    }
    let mut error = None;
    let buf = data.as_bytes().to_vec();
    channel_send(chan as u64, buf, &mut error);
    if let Some(err_str) = error {
        return Err(api_error!(ErrorType::ErrorTypeValidation, c"%s", err_str));
    }
    Ok(())
}

/// Gets the current list of |tab-ID|s.
///
/// @return List of |tab-ID|s
// DLLEXPORT ArrayOf(Tabpage) nvim_list_tabpages(Arena *arena) FUNC_API_SINCE(1);
pub fn nvim_list_tabpages() -> Array {
    let n = for_all_tabpages_ptr().count();
    let mut rv = Array::with_capacity(n);
    for tp in for_all_tabpages_ptr() {
        add_c(&mut rv, tabpage_obj(tp.handle));
    }
    rv
}

/// Gets the current tabpage.
///
/// @return |tab-ID|
// DLLEXPORT Tabpage nvim_get_current_tabpage(void) FUNC_API_SINCE(1);
pub fn nvim_get_current_tabpage() -> Tabpage {
    curtab().handle
}

/// Sets the current tabpage.
///
/// @param tabpage  |tab-ID| to focus
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_set_current_tabpage(Tabpage tabpage,
//                                         Error *err) FUNC_API_SINCE(1) FUNC_API_TEXTLOCK;
pub fn nvim_set_current_tabpage(tabpage: Tabpage) -> Result<(), Error> {
    let tp = crate::api::private::helpers::find_tab_by_handle(tabpage)?;

    let mut tstate = TryState::new();
    try_enter(&mut tstate);
    goto_tabpage_tp(Some(&tp), true, true);
    try_leave(&tstate)
}

/// Pastes at cursor (in any mode), and sets "redo" so dot (|.|) will repeat the input. UIs call
/// this to implement "paste", but it's also intended for use by scripts to input large,
/// dot-repeatable blocks of text (as opposed to |nvim_input()| which is subject to mappings/events
/// and is thus much slower).
///
/// Invokes the |vim.paste()| handler, which handles each mode appropriately.
///
/// Errors ('nomodifiable', `vim.paste()` failure, …) are reflected in `err` but do not affect the
/// return value (which is strictly decided by `vim.paste()`).  On error or cancel, subsequent calls
/// are ignored ("drained") until the next paste is initiated (phase 1 or -1).
///
/// Useful in mappings and scripts to insert multiline text. Example:
///
/// ```lua
/// vim.keymap.set('n', 'x', function()
///   vim.api.nvim_paste([[
///     line1
///     line2
///     line3
///   ]], false, -1)
/// end, { buf = 0 })
/// ```
///
/// @param data  Input text. |api-string|
/// @param crlf  Also break lines at CR and CRLF.
/// @param phase  -1: paste in a single call (i.e. without streaming).
///               To "stream" a paste, call `nvim_paste` sequentially with
///               these `phase` values:
///                 - 1: starts the paste (exactly once)
///                 - 2: continues the paste (zero or more times)
///                 - 3: ends the paste (exactly once)
/// @param[out] err Error details, if any
/// @return
///     - true: Client may continue pasting.
///     - false: Client should cancel the paste.
// DLLEXPORT Boolean nvim_paste(uint64_t channel_id, String data, Boolean crlf, Integer phase,
//                              Arena *arena, Error *err) FUNC_API_SINCE(6) FUNC_API_TEXTLOCK;
pub fn nvim_paste(
    channel_id: u64,
    data: NvimString,
    crlf: Boolean,
    phase: Integer,
) -> Result<Boolean, Error> {
    validate_int((-1..=3).contains(&phase), c"phase", phase)?;
    if phase == -1 || phase == 1 {
        PASTE_CANCELLED.set(false);
        if let Some(term) = curbuf().terminal_opt() {
            terminal_set_streamed_paste(term, true);
        }
    } else if PASTE_CANCELLED.get() {
        let retval = !PASTE_CANCELLED.get();
        if phase == 3 {
            PASTE_CANCELLED.set(false);
        }
        return Ok(retval);
    }

    let lines = string_to_array(data.clone(), crlf);
    let mut args_items = [array_obj(lines), integer_obj(phase)];
    let args = Array::from_slice(&mut args_items[..2]);
    let rv_res = nlua_exec(
        static_cstr_as_string(c"return vim.paste(...)"),
        None,
        args,
        K_RET_NIL_BOOL,
    );
    match &rv_res {
        Err(_) => PASTE_CANCELLED.set(true),
        Ok(Object::Boolean(false)) => {
            PASTE_CANCELLED.set(true);
        }
        Ok(_) => {}
    }
    if (phase == -1 || phase == 3 || PASTE_CANCELLED.get())
        && let Some(term) = curbuf().terminal_opt()
    {
        terminal_set_streamed_paste(term, false);
    }
    let null_str = NvimString::new();
    if !PASTE_CANCELLED.get() && (phase == -1 || phase == 1) {
        paste_store(channel_id, K_FALSE, null_str.clone(), crlf);
    }
    if !PASTE_CANCELLED.get() {
        paste_store(channel_id, K_NONE, data, crlf);
    }
    if phase == 3 || phase == (if PASTE_CANCELLED.get() { 2 } else { -1 }) {
        paste_store(channel_id, K_TRUE, null_str, crlf);
    }

    let retval = !PASTE_CANCELLED.get();
    if phase == -1 || phase == 3 {
        PASTE_CANCELLED.set(false);
    }
    rv_res.map(|_| retval)
}

/// Puts text at cursor, in any mode. For dot-repeatable input, use |nvim_paste()|.
///
/// Compare |:put| and |p| which are always linewise.
///
/// @param lines  Input text: List of lines (|api-lines| binary mode), or a multiline String |api-string|
///               (split like |setreg()|).
/// @param type  Edit behavior: any |getregtype()| result, or:
///              - "b" |blockwise-visual| mode (may include width, e.g. "b3")
///              - "c" |charwise| mode
///              - "l" |linewise| mode
///              - ""  guess by contents, see |setreg()|
/// @param after  If true insert after cursor (like |p|), or before (like |P|).
/// @param follow  If true place cursor at end of inserted text.
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_put(Union(String, ArrayOf(String)) lines, String type, Boolean after,
//                         Boolean follow, Arena *arena, Error *err) FUNC_API_SINCE(6) FUNC_API_TEXTLOCK;
pub fn nvim_put(
    lines: Object,
    reg_type: NvimString,
    after: Boolean,
    follow: Boolean,
) -> Result<(), Error> {
    let mut reg = crate::register::Yankreg::empty();
    validate_s(
        prepare_yankreg_from_object(&mut reg, reg_type.clone()),
        c"type",
        reg_type.as_opt_cstr(),
    )?;
    let binary = reg.y_type == crate::register::MotionType::MtCharWise
        || reg.y_type == crate::register::MotionType::MtUnknown;
    let arr = crate::api::private::helpers::api_object_to_lines(lines, c"lines", false, binary)?;
    if arr.size == 0 {
        return Ok(());
    }

    let mut y_array = Vec::with_capacity(arr.size);
    reg.y_allocated = true;
    for item in arr.as_slice() {
        let line = item.as_string().expect("string Object").clone();
        let line_size = line.size;
        let mut copied = copy_string(line);
        if line_size > 0 {
            for b in &mut copied.as_bytes_with_nul_mut()[..line_size] {
                if *b == NUL as u8 {
                    *b = NL as u8;
                }
            }
        }
        y_array.push(copied);
    }
    reg.y_array = y_array.into();

    finish_yankreg_from_object(&mut reg, false);

    let mut tstate = TryState::new();
    try_enter(&mut tstate);
    let visual_was_active = edit_state().visual_global.active.get();
    msg_state()
        .msg_silent
        .set(msg_state().msg_silent.get() + (1));
    do_put(
        b'_' as i32,
        Some(crate::register::PutReg::Ref(&reg)),
        if after { FORWARD } else { BACKWARD },
        1,
        if follow { PUT_CURSEND } else { 0 },
    );
    msg_state()
        .msg_silent
        .set(msg_state().msg_silent.get() - (1));
    edit_state().visual_global.active.set(visual_was_active);
    try_leave(&tstate)
}

/// Returns the 24-bit RGB value of a |nvim_get_color_map()| color name or
/// "#rrggbb" hexadecimal string.
///
/// Example:
///
/// ```vim
/// :echo nvim_get_color_by_name("Pink")
/// :echo nvim_get_color_by_name("#cbcbcb")
/// ```
///
/// @param name Color name or "#rrggbb" string
/// @return 24-bit RGB value, or -1 for invalid argument.
// DLLEXPORT Integer nvim_get_color_by_name(String name) FUNC_API_SINCE(1);
pub fn nvim_get_color_by_name(name: NvimString) -> Integer {
    let mut dummy: i32 = 0;
    Integer::from(name_to_color(name.as_cstr(), &mut dummy))
}

/// Returns a map of color names and RGB values.
///
/// Keys are color names (e.g. "Aqua") and values are 24-bit RGB color values
/// (e.g. 65535).
///
/// @return Map of color names and RGB values.
// DLLEXPORT DictOf(Integer) nvim_get_color_map(Arena *arena) FUNC_API_SINCE(1);
pub fn nvim_get_color_map() -> Dict {
    let mut colors = Dict::with_capacity(COLOR_NAME_TABLE.len());
    for entry in &COLOR_NAME_TABLE {
        put_c(
            &mut colors,
            entry.name,
            integer_obj(Integer::from(entry.color)),
        );
    }
    colors
}

/// Gets a map (msgpack encoding) of the current editor state:
///
/// - "bufs"    [buffer-list]
/// - "funcs"   Vimscript global and [script-local] functions
/// - "gvars"   [global-variable]s
/// - "jumps"   [jumplist]
/// - "regs"    [registers]
/// - "sfuncs"  Vimscript [script-local] functions
///
/// @param opts  Optional parameters.
///               - types:  List of context types (see above) to gather, or empty for "all".
/// @param[out]  err  Error details, if any
///
/// @return Editor state as a msgpack-encoded map.
// DLLEXPORT Dict nvim_get_context(Dict(context) *opts, Arena *arena, Error *err) FUNC_API_SINCE(6);
pub fn nvim_get_context(opts: &mut KeyDictContext) -> Result<Dict, Error> {
    let types = if (opts.is_set_context & (1u64 << KEYSET_OPTIDX_CONTEXT_TYPES)) != 0 {
        opts.types.clone()
    } else {
        Array::new()
    };

    let mut int_types: CtxStateFlags = if types.size > 0 { 0 } else { K_CTX_ALL };
    if types.size > 0 {
        for item in types.as_slice() {
            if let Object::String(s) = item {
                match s.cstr_bytes() {
                    b"regs" => int_types |= K_CTX_REGS,
                    b"jumps" => int_types |= K_CTX_JUMPS,
                    b"bufs" => int_types |= K_CTX_BUFS,
                    b"gvars" => int_types |= K_CTX_GVARS,
                    b"sfuncs" => int_types |= K_CTX_SFUNCS,
                    b"funcs" => int_types |= K_CTX_FUNCS,
                    _ => {
                        validate_s(false, c"type", s.as_opt_cstr())?;
                        return Ok(Dict::new());
                    }
                }
            }
        }
    }

    let mut ctx = CONTEXT_INIT;
    ctx_save(&mut ctx, int_types);
    let dict = ctx_to_dict(&mut ctx);
    ctx_free(&mut ctx);
    Ok(dict)
}

/// Sets the current editor state from the given map.
///
/// @param dict  Msgpack-encoded editor state, in the form returned by [nvim_get_context()].
// DLLEXPORT Object nvim_load_context(Dict dict, Error *err) FUNC_API_SINCE(6);
pub fn nvim_load_context(dict: Dict) -> Result<Object, Error> {
    let mut ctx = CONTEXT_INIT;
    let save_did_emsg = msg_state().did_emsg.get();
    msg_state().did_emsg.set(0);

    let res = ctx_from_dict(dict, &mut ctx);
    if res.is_ok() {
        ctx_load(&mut ctx, K_CTX_ALL, 0);
    }

    ctx_free(&mut ctx);
    msg_state().did_emsg.set(save_did_emsg);
    res?;
    Ok(nil_obj())
}

/// Gets the current |mode()|. "blocking" is true if Nvim is waiting for input.
///
/// @see |state()|
///
/// @returns Dict { "mode": String, "blocking": Boolean }
// DLLEXPORT DictAs(get_mode) nvim_get_mode(Arena *arena) FUNC_API_SINCE(2) FUNC_API_FAST;
pub fn nvim_get_mode() -> Dict {
    let mut rv = Dict::with_capacity(2);
    let mut mode = [0u8; MODE_MAX_LENGTH];
    let len = get_mode(&mut mode);
    let blocked = input_blocking();

    put_c(
        &mut rv,
        c"mode",
        string_obj(NvimString::from_bytes(&mode[..len])),
    );
    put_c(&mut rv, c"blocking", boolean_obj(blocked));
    rv
}

/// Gets a list of global (non-buffer-local) |mapping| definitions.
///
/// @param  mode       Mode short-name ("n", "i", "v", ...)
/// @returns Array of |maparg()|-like dictionaries describing mappings.
///          The "buf" key is always zero.
// DLLEXPORT ArrayOf(DictAs(get_keymap)) nvim_get_keymap(String mode, Arena *arena) FUNC_API_SINCE(3);
pub fn nvim_get_keymap(mode: NvimString) -> Array {
    keymap_array(mode, None)
}

/// Sets a global |mapping| for the given mode.
///
/// To set a buffer-local mapping, use |nvim_buf_set_keymap()|.
///
/// Unlike |:map|, leading/trailing whitespace is accepted as part of the {lhs} or {rhs}.
/// Empty {rhs} is [<Nop>]. |keycodes| are replaced as usual.
///
/// Example:
///
/// ```vim
/// call nvim_set_keymap('n', ' <NL>', '', {'nowait': v:true})
/// ```
///
/// is equivalent to:
///
/// ```vim
/// nmap <nowait> <Space><NL> <Nop>
/// ```
///
/// @param channel_id Channel id (implicit dispatcher arg)
/// @param  mode  Mode short-name (map command prefix: "n", "i", "v", "x", …)
///               or "!" for |:map!|, or empty string for |:map|.
///               "ia", "ca" or "!a" for abbreviation in Insert mode, Cmdline mode, or both, respectively
/// @param  lhs   Left-hand-side |{lhs}| of the mapping.
/// @param  rhs   Right-hand-side |{rhs}| of the mapping.
/// @param  opts  Optional parameters map: Accepts all |:map-arguments| as keys except [<buffer>],
///               values are booleans (default false). Also:
///               - "callback" Lua function called in place of {rhs}.
///               - "desc" human-readable description.
///               - "noremap" disables |recursive_mapping|, like |:noremap|
///               - "replace_keycodes" (boolean) When "expr" is true, replace keycodes in the
///                 resulting string (see |nvim_replace_termcodes()|). Returning nil from the Lua
///                 "callback" is equivalent to returning an empty string.
/// @param[out]   err   Error details, if any.
// DLLEXPORT void nvim_set_keymap(uint64_t channel_id, String mode, String lhs, String rhs,
//                                Dict(keymap) *opts, Error *err) FUNC_API_SINCE(6);
pub fn nvim_set_keymap(
    channel_id: u64,
    mode: NvimString,
    lhs: NvimString,
    rhs: NvimString,
    opts: &mut KeyDictKeymap,
) -> Result<(), Error> {
    modify_keymap(channel_id, -1, MAPTYPE_MAP, mode, lhs, rhs, Some(opts))
}

/// Unmaps a global |mapping| for the given mode.
///
/// To unmap a buffer-local mapping, use |nvim_buf_del_keymap()|.
///
/// @param  mode  Mode short-name ("n", "i", "v", ...)
/// @param  lhs   Left-hand-side |{lhs}| of the mapping.
/// @param  opts  Optional parameters.
///               - lhs: When true, only match {lhs}, not {rhs}.
///
/// @see |nvim_set_keymap()|
// DLLEXPORT void nvim_del_keymap(uint64_t channel_id, String mode, String lhs, Dict(keymap_del) *opts,
//                                Error *err) FUNC_API_SINCE(6);
pub fn nvim_del_keymap(
    channel_id: u64,
    mode: NvimString,
    lhs: NvimString,
    opts: &mut KeyDictKeymapDel,
) -> Result<(), Error> {
    nvim_buf_del_keymap(channel_id, -1, mode, lhs, opts)
}

/// Returns a 2-tuple (Array), where item 0 is the current channel id and item
/// 1 is the |api-metadata| map (Dict).
///
/// @returns 2-tuple `[{channel-id}, {api-metadata}]`
// DLLEXPORT ArrayOf(Object, 2) nvim_get_api_info(uint64_t channel_id,
//                                                Arena *arena) FUNC_API_SINCE(1) FUNC_API_FAST
//   FUNC_API_REMOTE_ONLY;
pub fn nvim_get_api_info(channel_id: u64) -> Array {
    let mut rv = Array::with_capacity(2);
    assert!(channel_id <= (i64::MAX as u64));
    add_c(&mut rv, integer_obj(channel_id as i64));
    add_c(&mut rv, api_metadata());
    rv
}

/// Self-identifies the client, and sets optional flags on the channel. Defines the `client` object
/// returned by |nvim_get_chan_info()|.
///
/// Clients should call this just after connecting, to provide hints for debugging and
/// orchestration. (Note: Something is better than nothing! Fields are optional, but at least set
/// `name`.)
///
/// Can be called more than once; caller should merge old info if appropriate. Example: a library
/// first identifies the channel, then a plugin using that library later identifies itself.
///
/// @param channel_id Channel id (implicit dispatcher arg)
/// @param name Client short-name. Sets the `client.name` field of |nvim_get_chan_info()|.
/// @param version  Dict describing the version, with these
///     (optional) keys:
///     - "commit" hash or similar identifier of commit
///     - "major" major version (defaults to 0 if not set, for no release yet)
///     - "minor" minor version
///     - "patch" patch number
///     - "prerelease" string describing a prerelease, like "dev" or "beta1"
/// @param type Must be one of the following values. Client libraries should
///     default to "remote" unless overridden by the user.
///     - "embedder" application using Nvim as a component (for example,
///                  IDE/editor implementing a vim mode).
///     - "host" plugin host, typically started by nvim
///     - "msgpack-rpc" remote client connected to Nvim via fully MessagePack-RPC
///                     compliant protocol.
///     - "plugin" single plugin, started by nvim
///     - "remote" remote client connected "Nvim flavored" MessagePack-RPC (responses
///                must be in reverse order of requests). |msgpack-rpc|
///     - "ui" gui frontend
/// @param methods Builtin methods in the client. For a host, this does not
///     include plugin methods which will be discovered later.
///     The key should be the method name, the values are dicts with
///     these (optional) keys (more keys may be added in future
///     versions of Nvim, thus unknown keys are ignored. Clients
///     must only use keys defined in this or later versions of
///     Nvim):
///     - "async"  if true, send as a notification. If false or unspecified,
///                use a blocking request
///     - "nargs" Number of arguments. Could be a single integer or an array
///                of two integers, minimum and maximum inclusive.
///
/// @param attributes Arbitrary string:string map of informal client properties.
///     Suggested keys:
///     - "license": License description ("Apache 2", "GPLv3", "MIT", …)
///     - "logo":    URI or path to image, preferably small logo or icon.
///                  .png or .svg format is preferred.
///     - "pid":     Process id.
///     - "website": Client homepage URL (e.g. GitHub repository)
///
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_set_client_info(uint64_t channel_id, String name, Dict version, String type,
//                                     Dict methods, Dict attributes, Arena *arena,
//                                     Error *err) FUNC_API_SINCE(4) FUNC_API_REMOTE_ONLY;
pub fn nvim_set_client_info(
    channel_id: u64,
    name: NvimString,
    mut version: Dict,
    client_type: NvimString,
    methods: Dict,
    attributes: Dict,
) -> Result<(), Error> {
    let mut info_items = [const { KeyValuePair::new() }; 5];
    let mut info = Dict::from_buf(&mut info_items);
    put_c(&mut info, c"name", string_obj(name));

    let mut has_major = false;
    for i in 0..version.size {
        if version[i].key.cstr_bytes() == b"major" {
            has_major = true;
            break;
        }
    }
    if !has_major {
        let mut v = Dict::with_capacity(version.size + 1);
        if version.size != 0 {
            v.as_mut_slice().clone_from_slice(version.as_slice());
            v.size = version.size;
        }
        put_c(&mut v, c"major", integer_obj(0));
        version = v;
    }
    put_c(&mut info, c"version", dict_obj(version));
    put_c(&mut info, c"type", string_obj(client_type));
    put_c(&mut info, c"methods", dict_obj(methods));
    put_c(&mut info, c"attributes", dict_obj(attributes));

    rpc_set_client_info(channel_id, copy_dict(info));
    Ok(())
}

/// Sets channel properties.
///
/// @param chan Channel id, or 0 for current (RPC) channel.
/// @param config Properties:
///     - addr: (string) Address the peer uses to reach this server. Client-side hint, for when the
///       peer is on another system and can't directly reach |serverlist()| addresses (e.g.
///       a |remote-ssh| tunnel). |:restart| emits this to reconnect remote UIs.
///     - detach: (boolean, default: true) Closing the channel does not self-exit Nvim. Nvim
///       self-exits when the last `detach=false` |RPC| channel closes. See also |:detach!|.
///     - trust: (boolean, default: true) Trust the peer: allow its incoming |RPC| |API| calls. Set
///       to false for untrusted (remote) peers.
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_chan_set(uint64_t channel_id, Integer chan, Dict(chan_set) *config,
//                              Error *err) FUNC_API_SINCE(15) FUNC_API_FAST;
pub fn nvim_chan_set(
    channel_id: u64,
    mut chan: Integer,
    config: &mut KeyDictChanSet,
) -> Result<(), Error> {
    if chan == 0 && !is_internal_call(channel_id) {
        chan = channel_id as Integer;
    }
    let channel = find_channel(chan as u64);
    validate_int(channel.is_some(), c"chan", chan)?;
    let channel = channel.unwrap();
    if (config.is_set_chan_set & (1u64 << KEYSET_OPTIDX_CHAN_SET_DETACH)) != 0 {
        channel.detach.set(config.detach);
    }
    if (config.is_set_chan_set & (1u64 << KEYSET_OPTIDX_CHAN_SET_TRUST)) != 0 {
        channel.trust.set(config.trust);
    }
    if (config.is_set_chan_set & (1u64 << KEYSET_OPTIDX_CHAN_SET_ADDR)) != 0 {
        channel
            .addr
            .set((config.addr.size > 0).then(|| config.addr.to_cstring()));
    }
    if (config.is_set_chan_set
        & ((1u64 << KEYSET_OPTIDX_CHAN_SET_DETACH)
            | (1u64 << KEYSET_OPTIDX_CHAN_SET_TRUST)
            | (1u64 << KEYSET_OPTIDX_CHAN_SET_ADDR)))
        != 0
    {
        channel_event(&channel, EVENT_CHANINFO);
    }
    Ok(())
}

/// Records the cmdwin scratchbuf and type, or clears both when type="" / buf=0. Internal use only.
///
/// @param type  ':', '/', '?' (first char only); empty to clear.
/// @param buf   cmdwin buffer id, or 0 to clear.
/// @param[out] err Error details, if any.
// DLLEXPORT void nvim__cmdwin_set(String type, Buffer buf, Error *err) FUNC_API_SINCE(14);
pub fn nvim_cmdwin_set(type_str: NvimString, buf: Buffer) -> Result<(), Error> {
    if type_str.size == 0 || buf == 0 {
        cmdline_state().cmdwin_type.set(0);
        cmdline_state().cmdwin_buf.set(crate::globals::BufPtr::NULL);
        return Ok(());
    }
    let b = find_buffer_by_handle(buf)?;
    cmdline_state()
        .cmdwin_type
        .set(i32::from(type_str.first_byte()));
    cmdline_state().cmdwin_buf.set(b);
    Ok(())
}

/// Gets information about a channel.
///
/// The docs for |nvim_list_uis()| show an example.
///
/// @param chan Channel id, or 0 for current (RPC) channel
/// @returns Channel info dict with these keys:
///    - "addr"     (optional) Address the peer/client uses to reach this server. |nvim_chan_set()|
///    - "argv"     (optional) Job arguments list.
///    - "buf"      (optional) Buffer connected to |terminal| instance.
///    - "buffer"   (optional) Deprecated alias for `buf`.
///    - "client"   (optional) Info about the peer (client on the other end of the channel), as set
///                 by |nvim_set_client_info()|.
///    - "detach"   (optional) Closing the |RPC| channel does not exit Nvim. |nvim_chan_set()|
///    - "exitcode" (optional) Exit code of the |terminal| process.
///    - "id"       Channel id.
///    - "internal" (optional) In-process channel (stream=socket).
///    - "mode"     How data received on the channel is interpreted.
///         - "bytes"      Send and receive raw bytes.
///         - "terminal"   |terminal| instance interprets ASCII sequences.
///         - "rpc"        |RPC| communication on the channel is active.
///    - "pty"      (optional) Name of pseudoterminal. On a POSIX system this is a device path like
///                 "/dev/pts/1". If unknown, the key will still be present if a pty is used (e.g.
///                 for conpty on Windows).
///    - "stream"   Stream underlying the channel.
///         - "stdio"      stdin and stdout of this Nvim instance
///         - "stderr"     stderr of this Nvim instance
///         - "socket"     TCP/IP socket or named pipe
///         - "job"        Job with communication over its stdio.
///    - "trust"    (optional) Trust the peer: allow its incoming |RPC| |API| calls. |nvim_chan_set()|
// DLLEXPORT Dict nvim_get_chan_info(uint64_t channel_id, Integer chan, Arena *arena,
//                                   Error *err) FUNC_API_SINCE(4);
pub fn nvim_get_chan_info(channel_id: u64, mut chan: Integer) -> Result<Dict, Error> {
    if chan < 0 {
        return Ok(Dict::new());
    }
    if chan == 0 && !is_internal_call(channel_id) {
        assert!(channel_id <= (i64::MAX as u64));
        chan = channel_id as Integer;
    }
    Ok(channel_info(chan as u64))
}

/// Get information about all open channels.
///
/// @returns Array of Dictionaries, each describing a channel with
///          the format specified at |nvim_get_chan_info()|.
// DLLEXPORT ArrayOf(Dict) nvim_list_chans(Arena *arena) FUNC_API_SINCE(4);
pub fn nvim_list_chans() -> Array {
    channel_all_info()
}

/// Returns object given as argument.
///
/// This API function is used for testing. One should not rely on its presence
/// in plugins.
///
/// @param[in]  obj  Object to return.
///
/// @return its argument.
// DLLEXPORT Object nvim__id(Object obj, Arena *arena);
pub fn nvim_id(obj: Object) -> Object {
    copy_object(obj)
}

/// Returns array given as argument.
///
/// This API function is used for testing. One should not rely on its presence
/// in plugins.
///
/// @param[in]  arr  Array to return.
///
/// @return its argument.
// DLLEXPORT Array nvim__id_array(Array arr, Arena *arena);
pub fn nvim_id_array(arr: Array) -> Array {
    copy_array(arr)
}

/// Returns dict given as argument.
///
/// This API function is used for testing. One should not rely on its presence
/// in plugins.
///
/// @param[in]  dct  Dict to return.
///
/// @return its argument.
// DLLEXPORT Dict nvim__id_dict(Dict dct, Arena *arena);
pub fn nvim_id_dict(dct: Dict) -> Dict {
    copy_dict(dct)
}

/// Returns floating-point value given as argument.
///
/// This API function is used for testing. One should not rely on its presence
/// in plugins.
///
/// @param[in]  flt  Value to return.
///
/// @return its argument.
// DLLEXPORT Float nvim__id_float(Float flt);
#[allow(non_snake_case)]
pub fn nvim__id_float(flt: Float) -> Float {
    flt
}

/// Gets internal stats.
///
/// @return Map of various internal stats.
// DLLEXPORT Dict nvim__stats(Arena *arena);
pub fn nvim_stats() -> Dict {
    let mut rv = Dict::with_capacity(6);
    put_c(
        &mut rv,
        c"fsync",
        integer_obj(exc_state().g_stats.fsync.get()),
    );
    put_c(
        &mut rv,
        c"log_skip",
        integer_obj(Integer::from(exc_state().g_stats.log_skip.get())),
    );
    put_c(
        &mut rv,
        c"lua_refcount",
        integer_obj(Integer::from(nlua_get_global_ref_count())),
    );
    put_c(
        &mut rv,
        c"redraw",
        integer_obj(exc_state().g_stats.redraw.get()),
    );
    put_c(&mut rv, c"arena_alloc_count", integer_obj(0));
    put_c(
        &mut rv,
        c"ts_query_parse_count",
        integer_obj(exc_state().tslua_query_parse_count.get() as Integer),
    );
    rv
}

/// Gets a list of dictionaries representing attached UIs.
///
/// Example: The Nvim builtin |TUI| sets its channel info as described in |startup-tui|. In
/// particular, it sets `client.name` to "nvim-tui". So you can check if the TUI is running by
/// inspecting the client name of each UI:
///
/// ```lua
/// vim.print(vim.api.nvim_get_chan_info(vim.api.nvim_list_uis()[1].chan).client.name)
/// ```
///
/// @return Array of UI dictionaries, each with these keys:
///   - "height"  Requested height of the UI
///   - "width"   Requested width of the UI
///   - "rgb"     true if the UI uses RGB colors (false implies |cterm-colors|)
///   - "ext_..." Requested UI extensions, see |ui-option|
///   - "chan"    |channel-id| of remote UI
// DLLEXPORT ArrayOf(Dict) nvim_list_uis(Arena *arena) FUNC_API_SINCE(4);
pub fn nvim_list_uis() -> Array {
    ui_array()
}

/// Gets the immediate children of process `pid`.
///
/// @return Array of child process ids, empty if process not found.
// DLLEXPORT Array nvim_get_proc_children(Integer pid, Arena *arena, Error *err) FUNC_API_SINCE(4);
pub fn nvim_get_proc_children(pid: Integer) -> Result<Array, Error> {
    let process_id = ProcessId::try_from(pid)
        .map_err(|_| api_error!(ErrorType::ErrorTypeValidation, c"Invalid 'pid': %lld", pid,))?;

    let fallback_code = match os_proc_children(process_id) {
        Ok(Some(children)) => {
            let mut rvobj = Array::with_capacity(children.len());
            for child_pid in children {
                add_c(&mut rvobj, integer_obj(Integer::from(child_pid.get())));
            }
            return Ok(rvobj);
        }
        Ok(None) if cfg!(windows) => return Ok(Array::new()),
        Err(error) if cfg!(windows) => {
            return Err(api_error!(
                ErrorType::ErrorTypeException,
                c"Failed to get process children. pid=%lld error=%s",
                pid,
                error.to_string().as_bytes(),
            ));
        }
        // Preserve the existing non-Windows fallback and its diagnostic codes.
        Ok(None) => 1,
        Err(_) => 2,
    };
    let mut a_items = [integer_obj(pid)];
    let a = Array::from_slice(&mut a_items[..1]);
    let o = nlua_exec(
        static_cstr_as_string(c"return vim._os_proc_children(...)"),
        None,
        a,
        K_RET_OBJECT,
    )?;
    if let Object::Array(array) = o {
        Ok(array)
    } else {
        Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Failed to get process children. pid=%lld error=%d",
            pid,
            fallback_code,
        ))
    }
}

/// Gets info describing process `pid`.
///
/// @return Map of process properties, or NIL if process not found.
// DLLEXPORT Object nvim_get_proc(Integer pid, Arena *arena, Error *err) FUNC_API_SINCE(4);
pub fn nvim_get_proc(pid: Integer) -> Result<Object, Error> {
    validate_int(pid > 0 && pid <= Integer::from(i32::MAX), c"pid", pid)?;

    #[cfg(windows)]
    {
        let info = os_proc_info(pid as i32);
        if info.size == 0 {
            return Ok(nil_obj());
        }
        Ok(dict_obj(info))
    }
    #[cfg(not(windows))]
    {
        let mut a_items = [integer_obj(pid)];
        let a = Array::from_slice(&mut a_items[..1]);
        let o = nlua_exec(
            static_cstr_as_string(c"return vim._os_proc_info(...)"),
            None,
            a,
            K_RET_OBJECT,
        )?;
        match o {
            Object::Array(array) if array.size == 0 => Ok(nil_obj()),
            Object::Dict(_) => Ok(o),
            _ => Err(api_error!(
                ErrorType::ErrorTypeException,
                c"Failed to get process info. pid=%lld",
                pid,
            )),
        }
    }
}

/// Selects an item in the completion popup menu.
///
/// If neither |ins-completion| nor |cmdline-completion| popup menu is active
/// this API call is silently ignored.
/// Useful for an external UI using |ui-popupmenu| to control the popup menu with the mouse.
/// Can also be used in a mapping; use [<Cmd>] |:map-cmd| or a Lua mapping to ensure the mapping
/// doesn't end completion mode.
///
/// @param item    Index (zero-based) of the item to select. Value of -1 selects nothing
///                and restores the original text.
/// @param insert  For |ins-completion|, whether the selection should be inserted in the buffer.
///                Ignored for |cmdline-completion|.
/// @param finish  Finish the completion and dismiss the popup menu. Implies {insert}.
/// @param opts    Optional parameters. Reserved for future use.
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_select_popupmenu_item(Integer item, Boolean insert, Boolean finish,
//                                           Dict(empty) *opts, Error *err) FUNC_API_SINCE(6);
pub fn nvim_select_popupmenu_item(
    item: Integer,
    mut insert: Boolean,
    finish: Boolean,
    _opts: &mut KeyDictEmpty,
) -> Result<(), Error> {
    if finish {
        insert = true;
    }
    pum_ext_select_item(item as i32, insert, finish);
    Ok(())
}

/// NB: if your UI doesn't use hlstate, this will not return hlstate first time.
// DLLEXPORT Array nvim__inspect_cell(Integer grid, Integer row, Integer col, Arena *arena,
//                                    Error *err);
pub fn nvim_inspect_cell(grid: Integer, row: Integer, col: Integer) -> Result<Array, Error> {
    let mut ret = Array::new();
    let g: &ScreenGrid = if grid == Integer::from(screen_state().pum_grid.handle.get()) {
        &screen_state().pum_grid
    } else if grid > 1 {
        let wp = get_win_by_grid_handle(grid as ObjHandle);
        validate_int(
            wp.clone()
                .is_some_and(|w| !w.w_grid_alloc.chars.borrow().is_empty()),
            c"grid handle",
            grid,
        )?;

        &wp.unwrap().w_grid_alloc
    } else {
        &screen_state().default_grid
    };

    if row < 0
        || row >= Integer::from(g.rows.get())
        || col < 0
        || col >= Integer::from(g.cols.get())
    {
        return Ok(ret);
    }
    ret = Array::with_capacity(3);
    let off = g.line_offset.borrow()[row as usize] + (col as usize);
    let mut sc_buf = [0u8; MAX_SCHAR_SIZE];
    let sc_len = schar_get(&mut sc_buf, g.chars.borrow()[off]);
    add_c(
        &mut ret,
        string_obj(NvimString::from_bytes(&sc_buf[..sc_len])),
    );
    let attr = g.attrs.borrow()[off];
    add_c(
        &mut ret,
        dict_obj(hl_get_attr_by_id(Integer::from(attr), true)?),
    );
    if !highlight_use_hlstate() {
        add_c(&mut ret, array_obj(hl_inspect(attr)));
    }
    Ok(ret)
}

/// @nodoc
// DLLEXPORT void nvim__screenshot(String path) FUNC_API_FAST;
pub fn nvim_screenshot(path: NvimString) {
    ui_call_screenshot(path);
}

/// For testing. The condition in schar_cache_clear_if_full is hard to
/// reach, so this function can be used to force a cache clear in a test.
// DLLEXPORT void nvim__invalidate_glyph_cache(void);
pub fn nvim_invalidate_glyph_cache() {
    schar_cache_clear();
    screen_state().must_redraw.set(UPD_CLEAR);
}

/// @nodoc
// DLLEXPORT Object nvim__unpack(String str, Arena *arena, Error *err) FUNC_API_FAST;
pub fn nvim_unpack(str_: NvimString) -> Result<Object, Error> {
    unpack(str_.as_bytes())
}

/// Deletes an uppercase/file named mark. See |mark-motions|.
///
/// @note Lowercase name (or other buffer-local mark) is an error.
/// @param name       Mark name
/// @return true if the mark was deleted, else false.
/// @see |nvim_buf_del_mark()|
/// @see |nvim_get_mark()|
// DLLEXPORT Boolean nvim_del_mark(String name, Error *err) FUNC_API_SINCE(8);
pub fn nvim_del_mark(name: NvimString) -> Result<Boolean, Error> {
    validate_s(
        name.size == 1,
        c"mark name (must be a single char)",
        name.as_opt_cstr(),
    )?;
    let ch = name.first_byte();
    validate_s(
        ch.is_ascii_uppercase() || ch.is_ascii_digit(),
        c"mark name (must be file/uppercase)",
        name.as_opt_cstr(),
    )?;
    set_mark(None, name, 0, 0)
}

/// Returns a `(row, col, buffer, buffername)` tuple representing the position
/// of the uppercase/file named mark. "End of line" column position is returned
/// as |v:maxcol| (big number). See |mark-motions|.
///
/// Marks are (1,0)-indexed. |api-indexing|
///
/// @note Lowercase name (or other buffer-local mark) is an error.
/// @param name       Mark name
/// @param opts       Optional parameters. Reserved for future use.
/// @return 4-tuple (row, col, buffer, buffername), (0, 0, 0, '') if the mark is
/// not set.
/// @see |nvim_buf_set_mark()|
/// @see |nvim_del_mark()|
// DLLEXPORT Tuple(Integer, Integer, Buffer, String) nvim_get_mark(String name, Dict(empty) *opts,
//                                                                 Arena *arena,
//                                                                 Error *err) FUNC_API_SINCE(8);
pub fn nvim_get_mark(name: NvimString, _opts: &mut KeyDictEmpty) -> Result<Array, Error> {
    validate_s(
        name.size == 1,
        c"mark name (must be a single char)",
        name.as_opt_cstr(),
    )?;
    let ch = name.first_byte();
    validate_s(
        ch.is_ascii_uppercase() || ch.is_ascii_digit(),
        c"mark name (must be file/uppercase)",
        name.as_opt_cstr(),
    )?;

    let mark = mark_get_global(false, i32::from(name.first_byte()));
    let pos = mark.fmark.mark;
    let mut bufnr: i32;

    let owned_filename = if mark.fmark.fnum != 0 {
        bufnr = mark.fmark.fnum;
        buflist_nr2name(bufnr, 1, 1)
    } else {
        bufnr = 0;
        None
    };
    let mut filename: Option<&CStr> = if mark.fmark.fnum != 0 {
        owned_filename.as_deref()
    } else {
        mark.fname_cstr()
    };

    let exists = filename.is_some();
    let row: Integer;
    let col: Integer;

    if !exists || pos.lnum <= 0 {
        filename = Some(c"");
        bufnr = 0;
        row = 0;
        col = 0;
    } else {
        row = Integer::from(pos.lnum);
        col = Integer::from(pos.col);
    }

    let mut rv = Array::with_capacity(4);
    add_c(&mut rv, integer_obj(row));
    add_c(&mut rv, integer_obj(col));
    add_c(&mut rv, integer_obj(Integer::from(bufnr)));
    add_c(
        &mut rv,
        crate::api::private::helpers::cstr_to_nonnull_obj(filename),
    );

    Ok(rv)
}

/// Evaluates statusline string.
///
/// @param str Statusline string (see 'statusline').
/// @param opts Optional parameters.
///           - fillchar: (string) Single-width character to fill blank spaces in the statusline
///                                (see 'fillchars').
///           - highlights: (boolean) Return highlight information.
///           - maxwidth: (number) Maximum width of statusline.
///           - use_statuscol_lnum: (number) Evaluate statuscolumn for this line number instead of statusline.
///           - use_tabline: (boolean) Evaluate tabline instead of statusline. When true, {winid}
///                                    is ignored. Mutually exclusive with {use_winbar}.
///           - use_winbar: (boolean) Evaluate winbar instead of statusline.
///           - winid: (number) |window-ID| of the window to use as context for statusline.
///
/// @param[out] err Error details, if any.
/// @return Dict containing statusline information, with these keys:
///       - str: (string) Characters that will be displayed on the statusline.
///       - width: (number) Display width of the statusline.
///       - highlights: Array containing highlight information of the statusline. Only included when
///                     the "highlights" key in {opts} is true. Each element of the array is a
///                     |Dict| with these keys:
///           - start: (number) Byte index (0-based) of first character that uses the highlight.
///           - group: (string) Deprecated. Use `groups` instead.
///           - groups: (array) Names of stacked highlight groups (highest priority last).
// DLLEXPORT DictAs(eval_statusline_ret) nvim_eval_statusline(String str, Dict(eval_statusline) *opts,
//                                                            Arena *arena,
//                                                            Error *err) FUNC_API_SINCE(8)
//   FUNC_API_FAST;
pub fn nvim_eval_statusline(
    str_: NvimString,
    opts: &mut KeyDictEvalStatusline,
) -> Result<Dict, Error> {
    let mut fillchar: Schar = 0;
    let mut statuscol_lnum: i32 = 0;

    let str_bytes = str_.as_bytes();
    if !str_bytes.starts_with(b"%!") {
        let mut raw_errbuf = [0u8; ERR_BUFLEN];
        if let Some(errmsg) = check_stl_option(str_bytes, Some(&mut raw_errbuf)) {
            return Err(api_error!(ErrorType::ErrorTypeValidation, c"%s", errmsg));
        }
    }

    let window = opts.winid;

    if (opts.is_set_eval_statusline & (1u64 << KEYSET_OPTIDX_EVAL_STATUSLINE_FILLCHAR)) != 0 {
        let ci = utf_slice2_str_char_info(opts.fillchar.as_bytes());
        let cli = utf_cluster_info(ci);
        if ci.ptr.is_empty() || !cli.next.ptr.is_empty() || cli.cells != 1 {
            return Err(api_err_exp(
                c"fillchar",
                c"one single-width character",
                None,
            ));
        }
        fillchar = crate::grid::schar_from_cluster(ci, cli);
    }

    let mut use_bools = i32::from(opts.use_winbar) + i32::from(opts.use_tabline);

    let wp = if opts.use_tabline {
        curwin()
    } else {
        find_window_by_handle(window)?
    };

    if (opts.is_set_eval_statusline & (1u64 << KEYSET_OPTIDX_EVAL_STATUSLINE_USE_STATUSCOL_LNUM))
        != 0
    {
        statuscol_lnum = opts.use_statuscol_lnum as i32;
        validate_range(
            statuscol_lnum > 0 && statuscol_lnum <= wp.buf().b_ml.ml_line_count.get(),
            c"use_statuscol_lnum",
        )?;
        use_bools += 1;
    }
    if use_bools > 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"%s",
            c"Can only use one of 'use_winbar', 'use_tabline' and 'use_statuscol_lnum'",
        ));
    }

    let mut stc_hl_id: i32 = 0;
    let mut scl_hl_id: i32 = 0;
    let mut statuscol = Statuscol::new();

    if statuscol_lnum != 0 {
        let mut line_id: i32 = 0;
        let mut cul_id: i32 = 0;
        let mut num_id: i32 = 0;
        let lnum = statuscol_lnum as Linenr;
        let mut cursorline_fi = Foldinfo::new();
        let wp_buf = wp.w_buffer.get();
        decor_redraw_signs(
            wp.borrow(),
            &wp_buf,
            lnum - 1,
            Some(&mut statuscol.sattrs),
            Some(&mut line_id),
            Some(&mut cul_id),
            Some(&mut num_id),
        );

        statuscol.foldinfo = fold_info(wp.borrow(), lnum);
        win_update_cursorline(wp.borrow(), &mut cursorline_fi);
        let use_cul = use_cursor_line_highlight(wp.borrow(), lnum);
        statuscol.sign_cul_id = if use_cul { cul_id } else { 0 };
        scl_hl_id = if use_cul { HLF_CLS } else { HLF_SC };

        if num_id != 0 {
            stc_hl_id = num_id;
        } else if use_cul {
            stc_hl_id = HLF_CLN;
        } else if wp.w_onebuf_opt.wo_rnu.get() {
            stc_hl_id = if lnum < wp.w_cursor.get().lnum {
                HLF_LNA
            } else {
                HLF_LNB
            };
        } else {
            stc_hl_id = HLF_N;
        }

        set_vim_var_nr(VV_LNUM, i64::from(lnum));
        let rel = get_cursor_rel_lnum(wp.borrow(), lnum);
        set_vim_var_nr(VV_RELNUM, (rel as i64).abs());
        set_vim_var_nr(VV_VIRTNUM, 0);
    } else if fillchar == 0 && !opts.use_tabline {
        if opts.use_winbar {
            fillchar = wp.w_p_fcs_chars.get().wbr;
        } else {
            let mut group: Hlf = 0;
            fillchar = fillchar_status(&mut group, wp.borrow());
        }
    }

    let maxwidth =
        if (opts.is_set_eval_statusline & (1u64 << KEYSET_OPTIDX_EVAL_STATUSLINE_MAXWIDTH)) != 0 {
            opts.maxwidth as i32
        } else if statuscol_lnum != 0 {
            win_col_off(wp.borrow())
        } else if opts.use_tabline || (!opts.use_winbar && global_stl_height() > 0) {
            screen_state().columns_global.get()
        } else {
            wp.w_width.get()
        };

    let mut result = Dict::with_capacity(3);
    let mut buf_vec = [0u8; MAXPATHL];
    let mut hltab_len: usize = 0;

    let p_crb_save = wp.w_onebuf_opt.wo_crb.get();
    wp.w_onebuf_opt.wo_crb.set(false);

    let width = build_stl_str_hl_slice(
        wp.clone(),
        &mut buf_vec,
        str_.as_opt_cstr(),
        -1,
        0,
        fillchar,
        maxwidth,
        opts.highlights,
        Some(&mut hltab_len),
        false,
        (statuscol_lnum != 0).then_some(&mut statuscol),
    );

    put_c(&mut result, c"width", integer_obj(Integer::from(width)));

    wp.w_onebuf_opt.wo_crb.set(p_crb_save);

    if opts.highlights {
        let mut hl_values = Array::with_capacity(hltab_len + 1);
        let dfltname = get_default_stl_hl(
            (!opts.use_tabline).then_some(&*wp),
            opts.use_winbar,
            stc_hl_id,
        );
        with_stl_hltab(|hltab_slice| {
            if hltab_slice.first().is_none_or(|r| r.start_off != Some(0)) {
                let mut hl_info = Dict::with_capacity(3);
                put_c(&mut hl_info, c"start", integer_obj(0));
                put_c(
                    &mut hl_info,
                    c"group",
                    crate::api::private::helpers::cstr_to_nonnull_obj(Some(&dfltname)),
                );
                let mut groups = Array::with_capacity(1);
                add_c(
                    &mut groups,
                    crate::api::private::helpers::cstr_to_nonnull_obj(Some(&dfltname)),
                );
                put_c(&mut hl_info, c"groups", array_obj(groups));
                add_c(&mut hl_values, dict_obj(hl_info));
            }

            for sp_ref in hltab_slice {
                let Some(sp_off) = sp_ref.start_off else {
                    break;
                };
                const USER_HLS: [&CStr; 9] = [
                    c"User1", c"User2", c"User3", c"User4", c"User5", c"User6", c"User7", c"User8",
                    c"User9",
                ];
                let grpname_owned = if sp_ref.userhl == 0 {
                    get_default_stl_hl(
                        (!opts.use_tabline).then_some(&*wp),
                        opts.use_winbar,
                        stc_hl_id,
                    )
                } else if sp_ref.userhl < 0 {
                    syn_id2name(-sp_ref.userhl)
                } else {
                    USER_HLS[(sp_ref.userhl - 1) as usize].to_owned()
                };
                let grpname = grpname_owned.as_c_str();

                let scl_name_owned =
                    (sp_ref.item == i32::from(STL_SIGNCOL)).then(|| syn_id2name(scl_hl_id));
                let combine: &CStr = if let Some(ref scl_name) = scl_name_owned {
                    scl_name.as_c_str()
                } else if sp_ref.item == i32::from(STL_FOLDCOL) {
                    grpname
                } else {
                    dfltname.as_c_str()
                };
                let mut hl_info = Dict::with_capacity(3);

                put_c(&mut hl_info, c"start", integer_obj(sp_off as Integer));

                put_c(
                    &mut hl_info,
                    c"group",
                    crate::api::private::helpers::cstr_to_nonnull_obj(Some(grpname)),
                );
                let diff_group = combine != grpname;
                let mut groups = Array::with_capacity(1 + usize::from(diff_group));
                if diff_group {
                    add_c(
                        &mut groups,
                        crate::api::private::helpers::cstr_to_nonnull_obj(Some(combine)),
                    );
                }
                add_c(
                    &mut groups,
                    crate::api::private::helpers::cstr_to_nonnull_obj(Some(grpname)),
                );
                put_c(&mut hl_info, c"groups", array_obj(groups));
                add_c(&mut hl_values, dict_obj(hl_info));
            }
        });
        put_c(&mut result, c"highlights", array_obj(hl_values));
    }
    put_c(
        &mut result,
        c"str",
        string_obj(NvimString::from_bytes(crate::memory::bytes_until_nul(
            &buf_vec,
        ))),
    );

    Ok(result)
}

/// Sets info for the completion item at the given index. If the info text was shown in a window,
/// returns the window and buffer ids, or empty dict if not shown.
///
/// @param index  Completion candidate index
/// @param opts   Optional parameters.
///       - info: (string) info text.
/// @return Dict containing these keys:
///       - winid: (integer) floating window id
///       - bufnr: (integer) buffer id in floating window
// DLLEXPORT DictOf(Integer) nvim__complete_set(Integer index, Dict(complete_set) *opts, Arena *arena,
//                                              Error *err);
pub fn nvim_complete_set(index: Integer, opts: &mut KeyDictCompleteSet) -> Result<Dict, Error> {
    let mut rv = Dict::with_capacity(2);
    if (get_cot_flags() & K_OPT_COT_FLAG_POPUP) == 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"completeopt option does not include popup",
        ));
    }
    if (opts.is_set_complete_set & (1u64 << KEYSET_OPTIDX_COMPLETE_SET_INFO)) != 0
        && let Some(wp) = pum_set_info(index as i32, Some(opts.info.as_bytes()))
    {
        put_c(&mut rv, c"winid", window_obj(wp.handle));
        put_c(&mut rv, c"bufnr", buffer_obj(wp.buf().b_fnum.get()));
    }
    Ok(rv)
}

fn redraw_status(wp: &WinInfoInfo, opts: &mut KeyDictRedraw) {
    if opts.statuscolumn && !wp.w_onebuf_opt.wo_stc.is_empty() {
        wp.w_nrwidth_line_count.set(0);
        changed_window_setting(wp);
    }

    let old_row_offset = wp.w_grid.row_offset.get();
    win_grid_alloc(wp);

    if wp.w_lines_valid.get() == 0 || wp.w_grid.row_offset.get() != old_row_offset {
        opts.flush = true;
    }

    if opts.flush && (opts.statusline || opts.winbar) {
        wp.w_redr_status.set(true);
    } else if opts.statusline || opts.winbar {
        win_check_ns_hl(Some(wp));
        if opts.winbar {
            win_redr_winbar(wp);
        }
        if opts.statusline {
            win_redr_status(wp);
        }
        win_check_ns_hl(None);
    }
}

/// Redraw various components. Unlike |:redraw|, doesn't dismiss messages.
///
/// @see |:redraw|
///
/// @param opts  Optional parameters.
///               - buf: Target a specific buffer number as described below.
///               - cursor: Immediately update cursor position on the screen in
///                 `win` or the current window.
///               - flush: Update the screen with pending updates.
///               - range: Redraw a range in `buf`, the buffer in `win` or the
///                 current buffer (useful for decoration providers). Expects a
///                 tuple `[first, last]` with the first and last line number
///                 of the range, 0-based end-exclusive |api-indexing|.
///               - statuscolumn: Redraw the 'statuscolumn' in `buf`, `win` or
///                 all windows.
///               - statusline: Redraw the 'statusline' in `buf`, `win` or all
///                 windows.
///               - tabline: Redraw the 'tabline'.
///               - valid: When present mark `win`, `buf`, or all windows for
///                 redraw. When `true`, only redraw changed lines (useful for
///                 decoration providers). When `false`, forcefully redraw.
///               - win: Target a specific |window-ID| as described below.
///               - winbar: Redraw the 'winbar' in `buf`, `win` or all windows.
// DLLEXPORT void nvim__redraw(Dict(redraw) *opts, Error *err) FUNC_API_SINCE(12);
pub fn nvim_redraw(opts: &mut KeyDictRedraw) -> Result<(), Error> {
    let mut win = crate::globals::WinPtr::NULL;
    let mut buf = crate::globals::BufPtr::NULL;

    if (opts.is_set_redraw & (1u64 << KEYSET_OPTIDX_REDRAW_WIN)) != 0 {
        win = find_window_by_handle(opts.win)?;
    }

    if (opts.is_set_redraw & (1u64 << KEYSET_OPTIDX_REDRAW_BUF)) != 0 {
        if !win.is_null() {
            return Err(api_error!(
                ErrorType::ErrorTypeValidation,
                c"%s",
                c"cannot use both 'buf' and 'win'",
            ));
        }
        buf = find_buffer_by_handle(opts.buf)?;
    }

    let count = u32::from(!win.is_null()) + u32::from(!buf.is_null());
    if xpopcount(opts.is_set_redraw) <= count {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"%s",
            c"at least one action required",
        ));
    }

    let has_valid = (opts.is_set_redraw & (1u64 << KEYSET_OPTIDX_REDRAW_VALID)) != 0;
    let has_range = (opts.is_set_redraw & (1u64 << KEYSET_OPTIDX_REDRAW_RANGE)) != 0;
    let has_flush = (opts.is_set_redraw & (1u64 << KEYSET_OPTIDX_REDRAW_FLUSH)) != 0;

    if has_valid {
        let rtype = if opts.valid { UPD_VALID } else { UPD_NOT_VALID };
        if !win.is_null() {
            redraw_later(win.opt(), rtype);
        } else if !buf.is_null() {
            redraw_buf_later(buf.borrow(), rtype);
        } else {
            redraw_all_later(rtype);
        }
    }

    if has_range {
        let r = &opts.range;
        let (begin_raw, end_raw) = match r.as_slice() {
            [Object::Integer(begin), Object::Integer(end)] if *begin >= 0 && *end >= -1 => {
                (*begin, *end)
            }
            _ => {
                return Err(api_error!(
                    ErrorType::ErrorTypeValidation,
                    c"%s",
                    c"Invalid 'range': Expected 2-tuple of Integers",
                ));
            }
        };

        let rbuf = if !win.is_null() {
            win.w_buffer.get()
        } else if !buf.is_null() {
            buf.clone()
        } else {
            workspace_state().curbuf.get()
        };
        let line_count = i64::from(rbuf.b_ml.ml_line_count.get());
        let begin = begin_raw.min(line_count) as i32;
        let end = if end_raw == -1 {
            line_count as i32
        } else {
            end_raw.max(i64::from(begin)).min(line_count) as i32
        };

        if begin < end {
            redraw_buf_range_later(&rbuf, 1 + begin, end);
        }
    }

    if has_valid || has_range {
        opts.flush = if has_flush { opts.flush } else { true };
    }

    let mut flush_ui = opts.flush;
    if opts.tabline {
        if workspace_state().redraw_tabline.get() && firstwin().w_lines_valid.get() == 0 {
            opts.flush = true;
        } else {
            draw_tabline();
        }
        flush_ui = true;
    }

    let save_lz = opt_vars().p_lz.get();
    let _save_rd = screen_state().override_redrawing_disabled(0);
    opt_vars().p_lz.set(false);
    if opts.statuscolumn || opts.statusline || opts.winbar {
        if win.is_null() {
            for wp in for_all_windows_ptr() {
                if buf.is_null() || wp.w_buffer.get() == buf {
                    redraw_status(&wp, opts);
                }
            }
        } else {
            redraw_status(win.borrow(), opts);
        }
        flush_ui = true;
    }

    let cwin = if !win.is_null() { win } else { curwin() };
    if opts.cursor
        && cwin
            .w_grid
            .target
            .get()
            .opt()
            .is_none_or(|g| !g.valid.get())
    {
        opts.flush = true;
    }

    if opts.flush && !cmdline_state().cmdpreview.get() {
        if (edit_state().state_global.get() & crate::state::MODE_CMDLINE) == 0 {
            validate_cursor(&curwin());
            update_topline(&curwin());
        }
        update_screen();
    }

    if opts.cursor {
        setcursor_mayforce(cwin.borrow(), true);

        flush_ui = true;
    }

    if flush_ui {
        ui_flush();
    }

    opt_vars().p_lz.set(save_lz);
    Ok(())
}

// DLLEXPORT void nvim__set_restart_on_crash(String progpath, Array argv);
pub fn nvim_set_restart_on_crash(progpath: NvimString, argv: Array) {
    ui_call_set_restart_on_crash_exit(progpath, argv);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_call_and_id_float_work() {
        assert!(is_internal_call(INTERNAL_CALL_MASK));
        assert!(is_internal_call(INTERNAL_CALL_MASK + 1));
        assert!(!is_internal_call(1));
        assert_eq!(nvim__id_float(3.25), 3.25);
    }
}
