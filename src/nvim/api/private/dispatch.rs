#![forbid(unsafe_code)]

//! API Msgpack-RPC request handler lookup and dispatch wrappers (`src/nvim/api/private/dispatch.c`).

use crate::api::autocmd::{
    KeyDictClearAutocmds, KeyDictCreateAugroup, KeyDictCreateAutocmd, KeyDictExecAutocmds,
    KeyDictGetAutocmds, nvim_clear_autocmds, nvim_create_augroup, nvim_create_autocmd,
    nvim_del_augroup_by_id, nvim_del_augroup_by_name, nvim_del_autocmd, nvim_exec_autocmds,
    nvim_get_autocmds,
};
use crate::api::buffer::{
    KeyDictBufAttach, KeyDictBufDelete, KeyDictKeymap, KeyDictKeymapDel, LUA_INTERNAL_CALL,
    nvim_buf_attach, nvim_buf_call, nvim_buf_del_keymap, nvim_buf_del_mark, nvim_buf_del_var,
    nvim_buf_delete, nvim_buf_detach, nvim_buf_get_changedtick, nvim_buf_get_keymap,
    nvim_buf_get_lines, nvim_buf_get_mark, nvim_buf_get_name, nvim_buf_get_offset,
    nvim_buf_get_text, nvim_buf_get_var, nvim_buf_is_loaded, nvim_buf_is_valid,
    nvim_buf_line_count, nvim_buf_set_keymap, nvim_buf_set_lines, nvim_buf_set_mark,
    nvim_buf_set_name, nvim_buf_set_text, nvim_buf_set_var, nvim_buf_stats,
};
use crate::api::command::{
    KeyDictCmd, KeyDictCmdMagic, KeyDictCmdMods, KeyDictCmdModsFilter, KeyDictCmdOpts,
    KeyDictGetCommands, KeyDictUserCommand, nvim_buf_create_user_command,
    nvim_buf_del_user_command, nvim_buf_get_commands, nvim_cmd, nvim_create_user_command,
    nvim_del_user_command, nvim_get_commands, nvim_parse_cmd,
};
use crate::api::deprecated::{
    KeyDictEmpty, buffer_del_line, buffer_del_var, buffer_get_line, buffer_get_line_slice,
    buffer_insert, buffer_set_line, buffer_set_line_slice, buffer_set_var, nvim_buf_add_highlight,
    nvim_buf_clear_highlight, nvim_buf_get_number, nvim_buf_get_option, nvim_buf_set_option,
    nvim_buf_set_virtual_text, nvim_call_atomic, nvim_command_output, nvim_err_write,
    nvim_err_writeln, nvim_exec, nvim_execute_lua, nvim_get_hl_by_id, nvim_get_hl_by_name,
    nvim_get_option, nvim_get_option_info, nvim_notify, nvim_out_write, nvim_set_option,
    nvim_subscribe, nvim_unsubscribe, nvim_win_get_option, nvim_win_set_height,
    nvim_win_set_option, nvim_win_set_width, tabpage_del_var, tabpage_set_var, vim_del_var,
    vim_set_var, window_del_var, window_set_var,
};
use crate::api::events::{nvim_error_event, nvim_ui_term_event};
use crate::api::extmark::{
    KeyDictGetExtmark, KeyDictGetExtmarks, KeyDictNsOpts, KeyDictSetDecorationProvider,
    KeyDictSetExtmark, nvim_buf_clear_namespace, nvim_buf_debug_extmarks, nvim_buf_del_extmark,
    nvim_buf_get_extmark_by_id, nvim_buf_get_extmarks, nvim_buf_set_conceal_provider,
    nvim_buf_set_extmark, nvim_create_namespace, nvim_get_namespaces, nvim_ns_get, nvim_ns_set,
    nvim_set_decoration_provider,
};
use crate::api::options::{
    KeyDictOption, nvim_get_all_options_info, nvim_get_option_info2, nvim_get_option_value,
    nvim_option_to_object, nvim_set_option_value,
};
use crate::api::private::helpers::{
    OBJECT_NIL, api_dict_to_keydict, api_error, api_error_str, api_free_dict, api_free_object,
    api_free_string, api_keydict_to_dict, api_luarefs_free_keydict, api_luarefs_free_object,
    array_obj, boolean_obj, buffer_obj, dict_obj, float_obj, integer_obj, string_obj, tabpage_obj,
    window_obj,
};
use crate::api::private::validate::{
    Array, Dict, Error, ErrorType, NvimString, Object, ObjectType,
};
use crate::api::tabpage::{
    Buffer, KeyDictTabpageConfig, Tabpage, Window, nvim_open_tabpage, nvim_tabpage_del_var,
    nvim_tabpage_get_number, nvim_tabpage_get_var, nvim_tabpage_get_win, nvim_tabpage_is_valid,
    nvim_tabpage_list_wins, nvim_tabpage_set_var, nvim_tabpage_set_win,
};
use crate::api::ui::{
    nvim_ui_attach, nvim_ui_detach, nvim_ui_pum_set_bounds, nvim_ui_pum_set_height, nvim_ui_send,
    nvim_ui_set_focus, nvim_ui_set_option, nvim_ui_try_resize, nvim_ui_try_resize_grid, ui_attach,
};
use crate::api::vim::{
    KeyDictChanSet, KeyDictCompleteSet, KeyDictContext, KeyDictEchoOpts, KeyDictEvalStatusline,
    KeyDictGetNs, KeyDictOpenTerm, KeyDictRedraw, KeyDictRuntime, nvim__id_float, nvim_chan_send,
    nvim_chan_set, nvim_cmdwin_set, nvim_complete_set, nvim_create_buf, nvim_del_current_line,
    nvim_del_keymap, nvim_del_mark, nvim_del_var, nvim_echo, nvim_eval_statusline, nvim_exec_lua,
    nvim_exec_lua_fast, nvim_feedkeys, nvim_get_api_info, nvim_get_chan_info,
    nvim_get_color_by_name, nvim_get_color_map, nvim_get_context, nvim_get_current_buf,
    nvim_get_current_line, nvim_get_current_tabpage, nvim_get_current_win, nvim_get_hl,
    nvim_get_hl_id_by_name, nvim_get_hl_ns, nvim_get_keymap, nvim_get_lib_dir, nvim_get_mark,
    nvim_get_mode, nvim_get_proc, nvim_get_proc_children, nvim_get_runtime, nvim_get_runtime_file,
    nvim_get_var, nvim_get_vvar, nvim_id, nvim_id_array, nvim_id_dict, nvim_input,
    nvim_input_mouse, nvim_inspect_cell, nvim_invalidate_glyph_cache, nvim_list_bufs,
    nvim_list_chans, nvim_list_runtime_paths, nvim_list_tabpages, nvim_list_uis, nvim_list_wins,
    nvim_load_context, nvim_open_term, nvim_paste, nvim_put, nvim_redraw, nvim_replace_termcodes,
    nvim_runtime_inspect, nvim_screenshot, nvim_select_popupmenu_item, nvim_set_client_info,
    nvim_set_current_buf, nvim_set_current_dir, nvim_set_current_line, nvim_set_current_tabpage,
    nvim_set_current_win, nvim_set_hl, nvim_set_hl_ns, nvim_set_hl_ns_fast, nvim_set_keymap,
    nvim_set_restart_on_crash, nvim_set_var, nvim_set_vvar, nvim_stats, nvim_strwidth, nvim_unpack,
};
use crate::api::vimscript::{
    KeyDictExecOpts, nvim_call_dict_function, nvim_call_function, nvim_command, nvim_eval,
    nvim_exec2, nvim_parse_expression,
};
use crate::api::win_config::{
    KeyDictWinConfig, nvim_open_win, nvim_win_get_config, nvim_win_set_config,
};
use crate::api::window::{
    KeyDictWinResize, KeyDictWinTextHeight, nvim_win_call, nvim_win_close, nvim_win_del_var,
    nvim_win_get_buf, nvim_win_get_cursor, nvim_win_get_height, nvim_win_get_number,
    nvim_win_get_position, nvim_win_get_tabpage, nvim_win_get_var, nvim_win_get_width,
    nvim_win_hide, nvim_win_is_bottom, nvim_win_is_valid, nvim_win_resize, nvim_win_set_buf,
    nvim_win_set_cursor, nvim_win_set_hl_ns, nvim_win_set_var, nvim_win_text_height,
};
use crate::ex_getln::{get_text_locked_msg, text_locked};
use crate::highlight::{KeyDictHighlight, KeyDictHighlightCterm};
use crate::highlight_group::KeyDictGetHighlight;
use crate::lua::converter::{
    Boolean, FieldHashfn, Float, KeyDict, KeyField, KeySetLink, LuaRef, nlua_pop_array,
    nlua_pop_boolean, nlua_pop_dict, nlua_pop_float, nlua_pop_handle as nlua_pop_Buffer,
    nlua_pop_handle as nlua_pop_Tabpage, nlua_pop_handle as nlua_pop_Window, nlua_pop_integer,
    nlua_pop_keydict, nlua_pop_lua_ref, nlua_pop_object, nlua_pop_string, nlua_push_array,
    nlua_push_boolean, nlua_push_dict, nlua_push_float, nlua_push_handle as nlua_push_Buffer,
    nlua_push_handle as nlua_push_Tabpage, nlua_push_handle as nlua_push_Window, nlua_push_integer,
    nlua_push_keydict, nlua_push_object, nlua_push_string,
};
use crate::lua::xdiff::KeyDictXdlDiff;
use crate::msgpack_rpc::packer::{Integer, ObjHandle};
use crate::shada::{
    KeyDictShadaBuflistItem, KeyDictShadaMark, KeyDictShadaRegister, KeyDictShadaSearchPat,
};
use crate::ui_client::handle_ui_client_redraw;

const K_UNPACK_TYPE_STRING_ARRAY_CONST: i32 = -1;

pub type ApiDispatchWrapper = Option<fn(channel_id: u64, args: Array) -> Result<Object, Error>>;

#[derive(Copy, Clone)]
pub struct MsgpackRpcRequestHandler {
    pub name: &'static std::ffi::CStr,
    pub r#fn: ApiDispatchWrapper,
    pub fast: bool,
    pub ret_alloc: bool,
}

#[inline]
fn dlog_internal_call(channel_id: u64, func_name: &std::ffi::CStr, msg: &std::ffi::CStr) {
    #[cfg(debug_assertions)]
    {
        if (channel_id & (1u64 << 63)) != 0 {
            let _ =
                crate::log::logmsg_str(crate::log::LOGLVL_DBG, None, Some(func_name), 0, true, msg);
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = (channel_id, func_name.as_ptr(), msg.as_ptr());
}

#[inline]
fn extract_keydict<T: Default + KeyDict>(
    item: Object,
    get_field: FieldHashfn<T>,
    wrong_type_msg: &std::ffi::CStr,
) -> Result<T, Error> {
    match item {
        Object::Dict(dict) => {
            let mut out = T::default();
            api_dict_to_keydict(&mut out, get_field, dict)?;
            Ok(out)
        }
        Object::Array(array) if array.size == 0 => Ok(T::default()),
        _ => Err(api_error_str(ErrorType::ErrorTypeException, wrong_type_msg)),
    }
}

#[inline]
fn extract_handle(
    item: Object,
    expected: ObjectType,
    wrong_type_msg: &std::ffi::CStr,
) -> Result<ObjHandle, Error> {
    let kind = item.obj_type();
    match item {
        Object::Integer(value) if value >= 0 => Ok(value as ObjHandle),
        Object::Buffer(value) | Object::Window(value) | Object::Tabpage(value)
            if kind == expected && value >= 0 =>
        {
            Ok(value as ObjHandle)
        }
        _ => Err(api_error_str(ErrorType::ErrorTypeException, wrong_type_msg)),
    }
}

#[inline]
fn extract_boolean(item: Object, wrong_type_msg: &std::ffi::CStr) -> Result<Boolean, Error> {
    match item {
        Object::Boolean(value) => Ok(value),
        Object::Integer(value) if value >= 0 => Ok((value as ObjHandle) != 0),
        _ => Err(api_error_str(ErrorType::ErrorTypeException, wrong_type_msg)),
    }
}

#[inline]
fn extract_float(item: Object, wrong_type_msg: &std::ffi::CStr) -> Result<Float, Error> {
    match item {
        Object::Float(value) => Ok(value),
        Object::Integer(value) => Ok(value as Float),
        _ => Err(api_error_str(ErrorType::ErrorTypeException, wrong_type_msg)),
    }
}

#[inline]
fn extract_dict(item: Object, wrong_type_msg: &std::ffi::CStr) -> Result<Dict, Error> {
    match item {
        Object::Dict(value) => Ok(value),
        Object::Array(value) if value.size == 0 => Ok(Dict::new()),
        _ => Err(api_error_str(ErrorType::ErrorTypeException, wrong_type_msg)),
    }
}

#[inline]
fn extract_integer(item: Object, wrong_type_msg: &std::ffi::CStr) -> Result<Integer, Error> {
    match item {
        Object::Integer(value) => Ok(value),
        _ => Err(api_error_str(ErrorType::ErrorTypeException, wrong_type_msg)),
    }
}

#[inline]
fn extract_string(item: Object, wrong_type_msg: &std::ffi::CStr) -> Result<NvimString, Error> {
    match item {
        Object::String(value) => Ok(value),
        _ => Err(api_error_str(ErrorType::ErrorTypeException, wrong_type_msg)),
    }
}

#[inline]
fn extract_array(item: Object, wrong_type_msg: &std::ffi::CStr) -> Result<Array, Error> {
    match item {
        Object::Array(value) => Ok(value),
        _ => Err(api_error_str(ErrorType::ErrorTypeException, wrong_type_msg)),
    }
}

macro_rules! impl_keydict {
    ($ty:ty, $field:ident) => {
        impl KeyDict for $ty {
            #[inline]
            fn is_set_mask(&self) -> u64 {
                self.$field
            }
            #[inline]
            fn mark_set_bit(&mut self, bit: u32) {
                self.$field |= 1u64 << bit;
            }
        }
    };
    ($ty:ty) => {
        impl KeyDict for $ty {
            #[inline]
            fn is_set_mask(&self) -> u64 {
                u64::MAX
            }
            #[inline]
            fn mark_set_bit(&mut self, _bit: u32) {}
        }
    };
}
impl_keydict!(KeyDictShadaBuflistItem, is_set_shada_buflist_item);
impl_keydict!(KeyDictShadaMark, is_set_shada_mark);
impl_keydict!(KeyDictShadaRegister, is_set_shada_register);
impl_keydict!(KeyDictShadaSearchPat, is_set_shada_search_pat);
impl_keydict!(KeyDictBufAttach, is_set_buf_attach);
impl_keydict!(KeyDictBufDelete, is_set_buf_delete);
impl_keydict!(KeyDictChanSet, is_set_chan_set);
impl_keydict!(KeyDictClearAutocmds, is_set_clear_autocmds);
impl_keydict!(KeyDictCmd, is_set_cmd);
impl_keydict!(KeyDictCmdMagic, is_set_cmd_magic);
impl_keydict!(KeyDictCmdMods, is_set_cmd_mods);
impl_keydict!(KeyDictCmdModsFilter, is_set_cmd_mods_filter);
impl_keydict!(KeyDictCmdOpts);
impl_keydict!(KeyDictCompleteSet, is_set_complete_set);
impl_keydict!(KeyDictContext, is_set_context);
impl_keydict!(KeyDictCreateAugroup, is_set_create_augroup);
impl_keydict!(KeyDictCreateAutocmd, is_set_create_autocmd);
impl_keydict!(KeyDictEchoOpts, is_set_echo_opts);
impl_keydict!(KeyDictEvalStatusline, is_set_eval_statusline);
impl_keydict!(KeyDictExecAutocmds, is_set_exec_autocmds);
impl_keydict!(KeyDictExecOpts);
impl_keydict!(KeyDictGetAutocmds, is_set_get_autocmds);
impl_keydict!(KeyDictGetCommands);
impl_keydict!(KeyDictGetExtmark, is_set_get_extmark);
impl_keydict!(KeyDictGetExtmarks, is_set_get_extmarks);
impl_keydict!(KeyDictGetHighlight, is_set_get_highlight);
impl_keydict!(KeyDictGetNs, is_set_get_ns);
impl_keydict!(KeyDictHighlight, is_set_highlight);
impl_keydict!(KeyDictHighlightCterm);
impl_keydict!(KeyDictKeymap, is_set_keymap);
impl_keydict!(KeyDictKeymapDel, is_set_keymap_del);
impl_keydict!(KeyDictNsOpts, is_set_ns_opts);
impl_keydict!(KeyDictOpenTerm, is_set_open_term);
impl_keydict!(KeyDictOption, is_set_option);
impl_keydict!(KeyDictRedraw, is_set_redraw);
impl_keydict!(KeyDictRuntime);
impl_keydict!(KeyDictSetDecorationProvider, is_set_set_decoration_provider);
impl_keydict!(KeyDictSetExtmark, is_set_set_extmark);
impl_keydict!(KeyDictTabpageConfig, is_set_tabpage_config);
impl_keydict!(KeyDictUserCommand, is_set_user_command);
impl_keydict!(KeyDictWinConfig, is_set_win_config);
impl_keydict!(KeyDictWinResize, is_set_win_resize);
impl_keydict!(KeyDictWinTextHeight, is_set_win_text_height);
impl_keydict!(KeyDictXdlDiff, is_set_xdl_diff);
impl_keydict!(KeyDictEmpty, is_set_empty);

pub static _SHADA_BUFLIST_ITEM_TABLE: [KeySetLink<KeyDictShadaBuflistItem>; 4] = [
    KeySetLink {
        str: Some(c"c"),
        field: KeyField::Integer(
            |d: &KeyDictShadaBuflistItem| &d.c,
            |d: &mut KeyDictShadaBuflistItem| &mut d.c,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"f"),
        field: KeyField::String(
            |d: &KeyDictShadaBuflistItem| &d.f,
            |d: &mut KeyDictShadaBuflistItem| &mut d.f,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"l"),
        field: KeyField::Integer(
            |d: &KeyDictShadaBuflistItem| &d.l,
            |d: &mut KeyDictShadaBuflistItem| &mut d.l,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn _shada_buflist_item_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"c" => Some(0),
        b"f" => Some(1),
        b"l" => Some(2),
        _ => None,
    }
}

pub fn key_dict_shada_buflist_item_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictShadaBuflistItem>> {
    _shada_buflist_item_hash(key).map(|h| &_SHADA_BUFLIST_ITEM_TABLE[h])
}

pub static _SHADA_MARK_TABLE: [KeySetLink<KeyDictShadaMark>; 5] = [
    KeySetLink {
        str: Some(c"c"),
        field: KeyField::Integer(
            |d: &KeyDictShadaMark| &d.c,
            |d: &mut KeyDictShadaMark| &mut d.c,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"f"),
        field: KeyField::String(
            |d: &KeyDictShadaMark| &d.f,
            |d: &mut KeyDictShadaMark| &mut d.f,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"l"),
        field: KeyField::Integer(
            |d: &KeyDictShadaMark| &d.l,
            |d: &mut KeyDictShadaMark| &mut d.l,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"n"),
        field: KeyField::Integer(
            |d: &KeyDictShadaMark| &d.n,
            |d: &mut KeyDictShadaMark| &mut d.n,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn _shada_mark_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"c" => Some(0),
        b"f" => Some(1),
        b"l" => Some(2),
        b"n" => Some(3),
        _ => None,
    }
}

pub fn key_dict_shada_mark_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictShadaMark>> {
    _shada_mark_hash(key).map(|h| &_SHADA_MARK_TABLE[h])
}

pub static _SHADA_REGISTER_TABLE: [KeySetLink<KeyDictShadaRegister>; 6] = [
    KeySetLink {
        str: Some(c"n"),
        field: KeyField::Integer(
            |d: &KeyDictShadaRegister| &d.n,
            |d: &mut KeyDictShadaRegister| &mut d.n,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"rc"),
        field: KeyField::StringArray(
            |d: &KeyDictShadaRegister| &d.rc,
            |d: &mut KeyDictShadaRegister| &mut d.rc,
        ),
        key_type: K_UNPACK_TYPE_STRING_ARRAY_CONST,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"rt"),
        field: KeyField::Integer(
            |d: &KeyDictShadaRegister| &d.rt,
            |d: &mut KeyDictShadaRegister| &mut d.rt,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"ru"),
        field: KeyField::Boolean(
            |d: &KeyDictShadaRegister| &d.ru,
            |d: &mut KeyDictShadaRegister| &mut d.ru,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"rw"),
        field: KeyField::Integer(
            |d: &KeyDictShadaRegister| &d.rw,
            |d: &mut KeyDictShadaRegister| &mut d.rw,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn _shada_register_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"n" => Some(0),
        b"rc" => Some(1),
        b"rt" => Some(2),
        b"ru" => Some(3),
        b"rw" => Some(4),
        _ => None,
    }
}

pub fn key_dict_shada_register_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictShadaRegister>> {
    _shada_register_hash(key).map(|h| &_SHADA_REGISTER_TABLE[h])
}

pub static _SHADA_SEARCH_PAT_TABLE: [KeySetLink<KeyDictShadaSearchPat>; 11] = [
    KeySetLink {
        str: Some(c"sb"),
        field: KeyField::Boolean(
            |d: &KeyDictShadaSearchPat| &d.search_backward,
            |d: &mut KeyDictShadaSearchPat| &mut d.search_backward,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"sc"),
        field: KeyField::Boolean(
            |d: &KeyDictShadaSearchPat| &d.smartcase,
            |d: &mut KeyDictShadaSearchPat| &mut d.smartcase,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"se"),
        field: KeyField::Boolean(
            |d: &KeyDictShadaSearchPat| &d.place_cursor_at_end,
            |d: &mut KeyDictShadaSearchPat| &mut d.place_cursor_at_end,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"sh"),
        field: KeyField::Boolean(
            |d: &KeyDictShadaSearchPat| &d.highlighted,
            |d: &mut KeyDictShadaSearchPat| &mut d.highlighted,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"sl"),
        field: KeyField::Boolean(
            |d: &KeyDictShadaSearchPat| &d.has_line_offset,
            |d: &mut KeyDictShadaSearchPat| &mut d.has_line_offset,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"sm"),
        field: KeyField::Boolean(
            |d: &KeyDictShadaSearchPat| &d.magic,
            |d: &mut KeyDictShadaSearchPat| &mut d.magic,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 6,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"so"),
        field: KeyField::Integer(
            |d: &KeyDictShadaSearchPat| &d.offset,
            |d: &mut KeyDictShadaSearchPat| &mut d.offset,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 7,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"sp"),
        field: KeyField::String(
            |d: &KeyDictShadaSearchPat| &d.pat,
            |d: &mut KeyDictShadaSearchPat| &mut d.pat,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 8,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"ss"),
        field: KeyField::Boolean(
            |d: &KeyDictShadaSearchPat| &d.is_substitute_pattern,
            |d: &mut KeyDictShadaSearchPat| &mut d.is_substitute_pattern,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 9,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"su"),
        field: KeyField::Boolean(
            |d: &KeyDictShadaSearchPat| &d.is_last_used,
            |d: &mut KeyDictShadaSearchPat| &mut d.is_last_used,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 10,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn _shada_search_pat_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"sb" => Some(0),
        b"sc" => Some(1),
        b"se" => Some(2),
        b"sh" => Some(3),
        b"sl" => Some(4),
        b"sm" => Some(5),
        b"so" => Some(6),
        b"sp" => Some(7),
        b"ss" => Some(8),
        b"su" => Some(9),
        _ => None,
    }
}

pub fn key_dict_shada_search_pat_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictShadaSearchPat>> {
    _shada_search_pat_hash(key).map(|h| &_SHADA_SEARCH_PAT_TABLE[h])
}

pub static BUF_ATTACH_TABLE: [KeySetLink<KeyDictBufAttach>; 8] = [
    KeySetLink {
        str: Some(c"preview"),
        field: KeyField::Boolean(
            |d: &KeyDictBufAttach| &d.preview,
            |d: &mut KeyDictBufAttach| &mut d.preview,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"on_bytes"),
        field: KeyField::I32(
            |d: &KeyDictBufAttach| &d.on_bytes,
            |d: &mut KeyDictBufAttach| &mut d.on_bytes,
        ),
        key_type: ObjectType::ObjectTypeLuaRef as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"on_lines"),
        field: KeyField::I32(
            |d: &KeyDictBufAttach| &d.on_lines,
            |d: &mut KeyDictBufAttach| &mut d.on_lines,
        ),
        key_type: ObjectType::ObjectTypeLuaRef as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"utf_sizes"),
        field: KeyField::Boolean(
            |d: &KeyDictBufAttach| &d.utf_sizes,
            |d: &mut KeyDictBufAttach| &mut d.utf_sizes,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"on_detach"),
        field: KeyField::I32(
            |d: &KeyDictBufAttach| &d.on_detach,
            |d: &mut KeyDictBufAttach| &mut d.on_detach,
        ),
        key_type: ObjectType::ObjectTypeLuaRef as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"on_reload"),
        field: KeyField::I32(
            |d: &KeyDictBufAttach| &d.on_reload,
            |d: &mut KeyDictBufAttach| &mut d.on_reload,
        ),
        key_type: ObjectType::ObjectTypeLuaRef as i32,
        opt_index: 6,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"on_changedtick"),
        field: KeyField::I32(
            |d: &KeyDictBufAttach| &d.on_changedtick,
            |d: &mut KeyDictBufAttach| &mut d.on_changedtick,
        ),
        key_type: ObjectType::ObjectTypeLuaRef as i32,
        opt_index: 7,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn buf_attach_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"preview" => Some(0),
        b"on_bytes" => Some(1),
        b"on_lines" => Some(2),
        b"utf_sizes" => Some(3),
        b"on_detach" => Some(4),
        b"on_reload" => Some(5),
        b"on_changedtick" => Some(6),
        _ => None,
    }
}

pub fn key_dict_buf_attach_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictBufAttach>> {
    buf_attach_hash(key).map(|h| &BUF_ATTACH_TABLE[h])
}

pub static BUF_DELETE_TABLE: [KeySetLink<KeyDictBufDelete>; 3] = [
    KeySetLink {
        str: Some(c"force"),
        field: KeyField::Boolean(
            |d: &KeyDictBufDelete| &d.force,
            |d: &mut KeyDictBufDelete| &mut d.force,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"unload"),
        field: KeyField::Boolean(
            |d: &KeyDictBufDelete| &d.unload,
            |d: &mut KeyDictBufDelete| &mut d.unload,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn buf_delete_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"force" => Some(0),
        b"unload" => Some(1),
        _ => None,
    }
}

pub fn key_dict_buf_delete_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictBufDelete>> {
    buf_delete_hash(key).map(|h| &BUF_DELETE_TABLE[h])
}

pub static CHAN_SET_TABLE: [KeySetLink<KeyDictChanSet>; 4] = [
    KeySetLink {
        str: Some(c"addr"),
        field: KeyField::String(
            |d: &KeyDictChanSet| &d.addr,
            |d: &mut KeyDictChanSet| &mut d.addr,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"detach"),
        field: KeyField::Boolean(
            |d: &KeyDictChanSet| &d.detach,
            |d: &mut KeyDictChanSet| &mut d.detach,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"trust"),
        field: KeyField::Boolean(
            |d: &KeyDictChanSet| &d.trust,
            |d: &mut KeyDictChanSet| &mut d.trust,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn chan_set_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"addr" => Some(0),
        b"detach" => Some(1),
        b"trust" => Some(2),
        _ => None,
    }
}

pub fn key_dict_chan_set_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictChanSet>> {
    chan_set_hash(key).map(|h| &CHAN_SET_TABLE[h])
}

pub static CLEAR_AUTOCMDS_TABLE: [KeySetLink<KeyDictClearAutocmds>; 6] = [
    KeySetLink {
        str: Some(c"buf"),
        field: KeyField::I32(
            |d: &KeyDictClearAutocmds| &d.buf,
            |d: &mut KeyDictClearAutocmds| &mut d.buf,
        ),
        key_type: ObjectType::ObjectTypeBuffer as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"event"),
        field: KeyField::Object(
            |d: &KeyDictClearAutocmds| &d.event,
            |d: &mut KeyDictClearAutocmds| &mut d.event,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"group"),
        field: KeyField::Object(
            |d: &KeyDictClearAutocmds| &d.group,
            |d: &mut KeyDictClearAutocmds| &mut d.group,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"buffer"),
        field: KeyField::I32(
            |d: &KeyDictClearAutocmds| &d.buffer,
            |d: &mut KeyDictClearAutocmds| &mut d.buffer,
        ),
        key_type: ObjectType::ObjectTypeBuffer as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"pattern"),
        field: KeyField::Object(
            |d: &KeyDictClearAutocmds| &d.pattern,
            |d: &mut KeyDictClearAutocmds| &mut d.pattern,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn clear_autocmds_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"buf" => Some(0),
        b"event" => Some(1),
        b"group" => Some(2),
        b"buffer" => Some(3),
        b"pattern" => Some(4),
        _ => None,
    }
}

pub fn key_dict_clear_autocmds_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictClearAutocmds>> {
    clear_autocmds_hash(key).map(|h| &CLEAR_AUTOCMDS_TABLE[h])
}

pub static CMD_TABLE: [KeySetLink<KeyDictCmd>; 12] = [
    KeySetLink {
        str: Some(c"cmd"),
        field: KeyField::String(|d: &KeyDictCmd| &d.cmd, |d: &mut KeyDictCmd| &mut d.cmd),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"reg"),
        field: KeyField::String(|d: &KeyDictCmd| &d.reg, |d: &mut KeyDictCmd| &mut d.reg),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"bang"),
        field: KeyField::Boolean(|d: &KeyDictCmd| &d.bang, |d: &mut KeyDictCmd| &mut d.bang),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"addr"),
        field: KeyField::String(|d: &KeyDictCmd| &d.addr, |d: &mut KeyDictCmd| &mut d.addr),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"mods"),
        field: KeyField::Dict(|d: &KeyDictCmd| &d.mods, |d: &mut KeyDictCmd| &mut d.mods),
        key_type: ObjectType::ObjectTypeDict as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"args"),
        field: KeyField::Array(|d: &KeyDictCmd| &d.args, |d: &mut KeyDictCmd| &mut d.args),
        key_type: ObjectType::ObjectTypeArray as i32,
        opt_index: 6,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"count"),
        field: KeyField::Integer(|d: &KeyDictCmd| &d.count, |d: &mut KeyDictCmd| &mut d.count),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 7,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"magic"),
        field: KeyField::Dict(|d: &KeyDictCmd| &d.magic, |d: &mut KeyDictCmd| &mut d.magic),
        key_type: ObjectType::ObjectTypeDict as i32,
        opt_index: 8,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"nargs"),
        field: KeyField::Object(|d: &KeyDictCmd| &d.nargs, |d: &mut KeyDictCmd| &mut d.nargs),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 9,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"range"),
        field: KeyField::Array(|d: &KeyDictCmd| &d.range, |d: &mut KeyDictCmd| &mut d.range),
        key_type: ObjectType::ObjectTypeArray as i32,
        opt_index: 10,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"nextcmd"),
        field: KeyField::String(
            |d: &KeyDictCmd| &d.nextcmd,
            |d: &mut KeyDictCmd| &mut d.nextcmd,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 11,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn cmd_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"cmd" => Some(0),
        b"reg" => Some(1),
        b"bang" => Some(2),
        b"addr" => Some(3),
        b"mods" => Some(4),
        b"args" => Some(5),
        b"count" => Some(6),
        b"magic" => Some(7),
        b"nargs" => Some(8),
        b"range" => Some(9),
        b"nextcmd" => Some(10),
        _ => None,
    }
}

pub fn key_dict_cmd_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictCmd>> {
    cmd_hash(key).map(|h| &CMD_TABLE[h])
}

pub static CMD_MAGIC_TABLE: [KeySetLink<KeyDictCmdMagic>; 3] = [
    KeySetLink {
        str: Some(c"bar"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdMagic| &d.bar,
            |d: &mut KeyDictCmdMagic| &mut d.bar,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"file"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdMagic| &d.file,
            |d: &mut KeyDictCmdMagic| &mut d.file,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn cmd_magic_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"bar" => Some(0),
        b"file" => Some(1),
        _ => None,
    }
}

pub fn key_dict_cmd_magic_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictCmdMagic>> {
    cmd_magic_hash(key).map(|h| &CMD_MAGIC_TABLE[h])
}

pub static CMD_MODS_TABLE: [KeySetLink<KeyDictCmdMods>; 21] = [
    KeySetLink {
        str: Some(c"tab"),
        field: KeyField::Integer(
            |d: &KeyDictCmdMods| &d.tab,
            |d: &mut KeyDictCmdMods| &mut d.tab,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"hide"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdMods| &d.hide,
            |d: &mut KeyDictCmdMods| &mut d.hide,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"split"),
        field: KeyField::String(
            |d: &KeyDictCmdMods| &d.split,
            |d: &mut KeyDictCmdMods| &mut d.split,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"browse"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdMods| &d.browse,
            |d: &mut KeyDictCmdMods| &mut d.browse,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"filter"),
        field: KeyField::Dict(
            |d: &KeyDictCmdMods| &d.filter,
            |d: &mut KeyDictCmdMods| &mut d.filter,
        ),
        key_type: ObjectType::ObjectTypeDict as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"silent"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdMods| &d.silent,
            |d: &mut KeyDictCmdMods| &mut d.silent,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 6,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"confirm"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdMods| &d.confirm,
            |d: &mut KeyDictCmdMods| &mut d.confirm,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 7,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"keepalt"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdMods| &d.keepalt,
            |d: &mut KeyDictCmdMods| &mut d.keepalt,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 8,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"sandbox"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdMods| &d.sandbox,
            |d: &mut KeyDictCmdMods| &mut d.sandbox,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 9,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"verbose"),
        field: KeyField::Integer(
            |d: &KeyDictCmdMods| &d.verbose,
            |d: &mut KeyDictCmdMods| &mut d.verbose,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 10,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"unsilent"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdMods| &d.unsilent,
            |d: &mut KeyDictCmdMods| &mut d.unsilent,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 11,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"vertical"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdMods| &d.vertical,
            |d: &mut KeyDictCmdMods| &mut d.vertical,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 12,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"keepjumps"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdMods| &d.keepjumps,
            |d: &mut KeyDictCmdMods| &mut d.keepjumps,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 13,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"keepmarks"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdMods| &d.keepmarks,
            |d: &mut KeyDictCmdMods| &mut d.keepmarks,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 14,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"lockmarks"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdMods| &d.lockmarks,
            |d: &mut KeyDictCmdMods| &mut d.lockmarks,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 15,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"noautocmd"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdMods| &d.noautocmd,
            |d: &mut KeyDictCmdMods| &mut d.noautocmd,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 16,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"horizontal"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdMods| &d.horizontal,
            |d: &mut KeyDictCmdMods| &mut d.horizontal,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 17,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"noswapfile"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdMods| &d.noswapfile,
            |d: &mut KeyDictCmdMods| &mut d.noswapfile,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 18,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"emsg_silent"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdMods| &d.emsg_silent,
            |d: &mut KeyDictCmdMods| &mut d.emsg_silent,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 19,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"keeppatterns"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdMods| &d.keeppatterns,
            |d: &mut KeyDictCmdMods| &mut d.keeppatterns,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 20,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn cmd_mods_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"tab" => Some(0),
        b"hide" => Some(1),
        b"split" => Some(2),
        b"browse" => Some(3),
        b"filter" => Some(4),
        b"silent" => Some(5),
        b"confirm" => Some(6),
        b"keepalt" => Some(7),
        b"sandbox" => Some(8),
        b"verbose" => Some(9),
        b"unsilent" => Some(10),
        b"vertical" => Some(11),
        b"keepjumps" => Some(12),
        b"keepmarks" => Some(13),
        b"lockmarks" => Some(14),
        b"noautocmd" => Some(15),
        b"horizontal" => Some(16),
        b"noswapfile" => Some(17),
        b"emsg_silent" => Some(18),
        b"keeppatterns" => Some(19),
        _ => None,
    }
}

pub fn key_dict_cmd_mods_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictCmdMods>> {
    cmd_mods_hash(key).map(|h| &CMD_MODS_TABLE[h])
}

pub static CMD_MODS_FILTER_TABLE: [KeySetLink<KeyDictCmdModsFilter>; 3] = [
    KeySetLink {
        str: Some(c"force"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdModsFilter| &d.force,
            |d: &mut KeyDictCmdModsFilter| &mut d.force,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"pattern"),
        field: KeyField::String(
            |d: &KeyDictCmdModsFilter| &d.pattern,
            |d: &mut KeyDictCmdModsFilter| &mut d.pattern,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn cmd_mods_filter_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"force" => Some(0),
        b"pattern" => Some(1),
        _ => None,
    }
}

pub fn key_dict_cmd_mods_filter_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictCmdModsFilter>> {
    cmd_mods_filter_hash(key).map(|h| &CMD_MODS_FILTER_TABLE[h])
}

pub static CMD_OPTS_TABLE: [KeySetLink<KeyDictCmdOpts>; 2] = [
    KeySetLink {
        str: Some(c"output"),
        field: KeyField::Boolean(
            |d: &KeyDictCmdOpts| &d.output,
            |d: &mut KeyDictCmdOpts| &mut d.output,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn cmd_opts_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"output" => Some(0),
        _ => None,
    }
}

pub fn key_dict_cmd_opts_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictCmdOpts>> {
    cmd_opts_hash(key).map(|h| &CMD_OPTS_TABLE[h])
}

pub static COMPLETE_SET_TABLE: [KeySetLink<KeyDictCompleteSet>; 2] = [
    KeySetLink {
        str: Some(c"info"),
        field: KeyField::String(
            |d: &KeyDictCompleteSet| &d.info,
            |d: &mut KeyDictCompleteSet| &mut d.info,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn complete_set_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"info" => Some(0),
        _ => None,
    }
}

pub fn key_dict_complete_set_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictCompleteSet>> {
    complete_set_hash(key).map(|h| &COMPLETE_SET_TABLE[h])
}

pub static CONTEXT_TABLE: [KeySetLink<KeyDictContext>; 2] = [
    KeySetLink {
        str: Some(c"types"),
        field: KeyField::Array(
            |d: &KeyDictContext| &d.types,
            |d: &mut KeyDictContext| &mut d.types,
        ),
        key_type: ObjectType::ObjectTypeArray as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn context_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"types" => Some(0),
        _ => None,
    }
}

pub fn key_dict_context_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictContext>> {
    context_hash(key).map(|h| &CONTEXT_TABLE[h])
}

pub static CREATE_AUGROUP_TABLE: [KeySetLink<KeyDictCreateAugroup>; 2] = [
    KeySetLink {
        str: Some(c"clear"),
        field: KeyField::Boolean(
            |d: &KeyDictCreateAugroup| &d.clear,
            |d: &mut KeyDictCreateAugroup| &mut d.clear,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn create_augroup_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"clear" => Some(0),
        _ => None,
    }
}

pub fn key_dict_create_augroup_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictCreateAugroup>> {
    create_augroup_hash(key).map(|h| &CREATE_AUGROUP_TABLE[h])
}

pub static CREATE_AUTOCMD_TABLE: [KeySetLink<KeyDictCreateAutocmd>; 10] = [
    KeySetLink {
        str: Some(c"buf"),
        field: KeyField::I32(
            |d: &KeyDictCreateAutocmd| &d.buf,
            |d: &mut KeyDictCreateAutocmd| &mut d.buf,
        ),
        key_type: ObjectType::ObjectTypeBuffer as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"desc"),
        field: KeyField::String(
            |d: &KeyDictCreateAutocmd| &d.desc,
            |d: &mut KeyDictCreateAutocmd| &mut d.desc,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"once"),
        field: KeyField::Boolean(
            |d: &KeyDictCreateAutocmd| &d.once,
            |d: &mut KeyDictCreateAutocmd| &mut d.once,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"group"),
        field: KeyField::Object(
            |d: &KeyDictCreateAutocmd| &d.group,
            |d: &mut KeyDictCreateAutocmd| &mut d.group,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"buffer"),
        field: KeyField::I32(
            |d: &KeyDictCreateAutocmd| &d.buffer,
            |d: &mut KeyDictCreateAutocmd| &mut d.buffer,
        ),
        key_type: ObjectType::ObjectTypeBuffer as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"nested"),
        field: KeyField::Boolean(
            |d: &KeyDictCreateAutocmd| &d.nested,
            |d: &mut KeyDictCreateAutocmd| &mut d.nested,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 6,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"command"),
        field: KeyField::String(
            |d: &KeyDictCreateAutocmd| &d.command,
            |d: &mut KeyDictCreateAutocmd| &mut d.command,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 7,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"pattern"),
        field: KeyField::Object(
            |d: &KeyDictCreateAutocmd| &d.pattern,
            |d: &mut KeyDictCreateAutocmd| &mut d.pattern,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 8,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"callback"),
        field: KeyField::Object(
            |d: &KeyDictCreateAutocmd| &d.callback,
            |d: &mut KeyDictCreateAutocmd| &mut d.callback,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 9,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn create_autocmd_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"buf" => Some(0),
        b"desc" => Some(1),
        b"once" => Some(2),
        b"group" => Some(3),
        b"buffer" => Some(4),
        b"nested" => Some(5),
        b"command" => Some(6),
        b"pattern" => Some(7),
        b"callback" => Some(8),
        _ => None,
    }
}

pub fn key_dict_create_autocmd_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictCreateAutocmd>> {
    create_autocmd_hash(key).map(|h| &CREATE_AUTOCMD_TABLE[h])
}

pub static ECHO_OPTS_TABLE: [KeySetLink<KeyDictEchoOpts>; 11] = [
    KeySetLink {
        str: Some(c"id"),
        field: KeyField::Object(
            |d: &KeyDictEchoOpts| &d.id,
            |d: &mut KeyDictEchoOpts| &mut d.id,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"err"),
        field: KeyField::Boolean(
            |d: &KeyDictEchoOpts| &d.err,
            |d: &mut KeyDictEchoOpts| &mut d.err,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"data"),
        field: KeyField::Dict(
            |d: &KeyDictEchoOpts| &d.data,
            |d: &mut KeyDictEchoOpts| &mut d.data,
        ),
        key_type: ObjectType::ObjectTypeDict as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"kind"),
        field: KeyField::String(
            |d: &KeyDictEchoOpts| &d.kind,
            |d: &mut KeyDictEchoOpts| &mut d.kind,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"title"),
        field: KeyField::String(
            |d: &KeyDictEchoOpts| &d.title,
            |d: &mut KeyDictEchoOpts| &mut d.title,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"source"),
        field: KeyField::String(
            |d: &KeyDictEchoOpts| &d.source,
            |d: &mut KeyDictEchoOpts| &mut d.source,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 6,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"status"),
        field: KeyField::String(
            |d: &KeyDictEchoOpts| &d.status,
            |d: &mut KeyDictEchoOpts| &mut d.status,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 7,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"percent"),
        field: KeyField::Integer(
            |d: &KeyDictEchoOpts| &d.percent,
            |d: &mut KeyDictEchoOpts| &mut d.percent,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 8,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"verbose"),
        field: KeyField::Boolean(
            |d: &KeyDictEchoOpts| &d.verbose,
            |d: &mut KeyDictEchoOpts| &mut d.verbose,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 9,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"_truncate"),
        field: KeyField::Boolean(
            |d: &KeyDictEchoOpts| &d._truncate,
            |d: &mut KeyDictEchoOpts| &mut d._truncate,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 10,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn echo_opts_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"id" => Some(0),
        b"err" => Some(1),
        b"data" => Some(2),
        b"kind" => Some(3),
        b"title" => Some(4),
        b"source" => Some(5),
        b"status" => Some(6),
        b"percent" => Some(7),
        b"verbose" => Some(8),
        b"_truncate" => Some(9),
        _ => None,
    }
}

pub fn key_dict_echo_opts_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictEchoOpts>> {
    echo_opts_hash(key).map(|h| &ECHO_OPTS_TABLE[h])
}

pub static EMPTY_TABLE: [KeySetLink<KeyDictEmpty>; 1] = [KeySetLink {
    str: None,
    field: KeyField::None,
    key_type: ObjectType::ObjectTypeNil as i32,
    opt_index: -1,
    is_hlgroup: false,
}];

pub fn empty_hash(key: &[u8]) -> Option<usize> {
    let _ = key;
    None
}

pub fn key_dict_empty_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictEmpty>> {
    empty_hash(key).map(|h| &EMPTY_TABLE[h])
}

pub static EVAL_STATUSLINE_TABLE: [KeySetLink<KeyDictEvalStatusline>; 8] = [
    KeySetLink {
        str: Some(c"winid"),
        field: KeyField::I32(
            |d: &KeyDictEvalStatusline| &d.winid,
            |d: &mut KeyDictEvalStatusline| &mut d.winid,
        ),
        key_type: ObjectType::ObjectTypeWindow as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"fillchar"),
        field: KeyField::String(
            |d: &KeyDictEvalStatusline| &d.fillchar,
            |d: &mut KeyDictEvalStatusline| &mut d.fillchar,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"maxwidth"),
        field: KeyField::Integer(
            |d: &KeyDictEvalStatusline| &d.maxwidth,
            |d: &mut KeyDictEvalStatusline| &mut d.maxwidth,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"highlights"),
        field: KeyField::Boolean(
            |d: &KeyDictEvalStatusline| &d.highlights,
            |d: &mut KeyDictEvalStatusline| &mut d.highlights,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"use_winbar"),
        field: KeyField::Boolean(
            |d: &KeyDictEvalStatusline| &d.use_winbar,
            |d: &mut KeyDictEvalStatusline| &mut d.use_winbar,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"use_tabline"),
        field: KeyField::Boolean(
            |d: &KeyDictEvalStatusline| &d.use_tabline,
            |d: &mut KeyDictEvalStatusline| &mut d.use_tabline,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 6,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"use_statuscol_lnum"),
        field: KeyField::Integer(
            |d: &KeyDictEvalStatusline| &d.use_statuscol_lnum,
            |d: &mut KeyDictEvalStatusline| &mut d.use_statuscol_lnum,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 7,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn eval_statusline_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"winid" => Some(0),
        b"fillchar" => Some(1),
        b"maxwidth" => Some(2),
        b"highlights" => Some(3),
        b"use_winbar" => Some(4),
        b"use_tabline" => Some(5),
        b"use_statuscol_lnum" => Some(6),
        _ => None,
    }
}

pub fn key_dict_eval_statusline_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictEvalStatusline>> {
    eval_statusline_hash(key).map(|h| &EVAL_STATUSLINE_TABLE[h])
}

pub static EXEC_AUTOCMDS_TABLE: [KeySetLink<KeyDictExecAutocmds>; 7] = [
    KeySetLink {
        str: Some(c"buf"),
        field: KeyField::I32(
            |d: &KeyDictExecAutocmds| &d.buf,
            |d: &mut KeyDictExecAutocmds| &mut d.buf,
        ),
        key_type: ObjectType::ObjectTypeBuffer as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"data"),
        field: KeyField::Object(
            |d: &KeyDictExecAutocmds| &d.data,
            |d: &mut KeyDictExecAutocmds| &mut d.data,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"group"),
        field: KeyField::Object(
            |d: &KeyDictExecAutocmds| &d.group,
            |d: &mut KeyDictExecAutocmds| &mut d.group,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"buffer"),
        field: KeyField::I32(
            |d: &KeyDictExecAutocmds| &d.buffer,
            |d: &mut KeyDictExecAutocmds| &mut d.buffer,
        ),
        key_type: ObjectType::ObjectTypeBuffer as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"pattern"),
        field: KeyField::Object(
            |d: &KeyDictExecAutocmds| &d.pattern,
            |d: &mut KeyDictExecAutocmds| &mut d.pattern,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"modeline"),
        field: KeyField::Boolean(
            |d: &KeyDictExecAutocmds| &d.modeline,
            |d: &mut KeyDictExecAutocmds| &mut d.modeline,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 6,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn exec_autocmds_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"buf" => Some(0),
        b"data" => Some(1),
        b"group" => Some(2),
        b"buffer" => Some(3),
        b"pattern" => Some(4),
        b"modeline" => Some(5),
        _ => None,
    }
}

pub fn key_dict_exec_autocmds_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictExecAutocmds>> {
    exec_autocmds_hash(key).map(|h| &EXEC_AUTOCMDS_TABLE[h])
}

pub static EXEC_OPTS_TABLE: [KeySetLink<KeyDictExecOpts>; 2] = [
    KeySetLink {
        str: Some(c"output"),
        field: KeyField::Boolean(
            |d: &KeyDictExecOpts| &d.output,
            |d: &mut KeyDictExecOpts| &mut d.output,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn exec_opts_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"output" => Some(0),
        _ => None,
    }
}

pub fn key_dict_exec_opts_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictExecOpts>> {
    exec_opts_hash(key).map(|h| &EXEC_OPTS_TABLE[h])
}

pub static GET_AUTOCMDS_TABLE: [KeySetLink<KeyDictGetAutocmds>; 7] = [
    KeySetLink {
        str: Some(c"id"),
        field: KeyField::Integer(
            |d: &KeyDictGetAutocmds| &d.id,
            |d: &mut KeyDictGetAutocmds| &mut d.id,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"buf"),
        field: KeyField::Object(
            |d: &KeyDictGetAutocmds| &d.buf,
            |d: &mut KeyDictGetAutocmds| &mut d.buf,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"event"),
        field: KeyField::Object(
            |d: &KeyDictGetAutocmds| &d.event,
            |d: &mut KeyDictGetAutocmds| &mut d.event,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"group"),
        field: KeyField::Object(
            |d: &KeyDictGetAutocmds| &d.group,
            |d: &mut KeyDictGetAutocmds| &mut d.group,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"buffer"),
        field: KeyField::Object(
            |d: &KeyDictGetAutocmds| &d.buffer,
            |d: &mut KeyDictGetAutocmds| &mut d.buffer,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"pattern"),
        field: KeyField::Object(
            |d: &KeyDictGetAutocmds| &d.pattern,
            |d: &mut KeyDictGetAutocmds| &mut d.pattern,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 6,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn get_autocmds_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"id" => Some(0),
        b"buf" => Some(1),
        b"event" => Some(2),
        b"group" => Some(3),
        b"buffer" => Some(4),
        b"pattern" => Some(5),
        _ => None,
    }
}

pub fn key_dict_get_autocmds_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictGetAutocmds>> {
    get_autocmds_hash(key).map(|h| &GET_AUTOCMDS_TABLE[h])
}

pub static GET_COMMANDS_TABLE: [KeySetLink<KeyDictGetCommands>; 2] = [
    KeySetLink {
        str: Some(c"builtin"),
        field: KeyField::Boolean(
            |d: &KeyDictGetCommands| &d.builtin,
            |d: &mut KeyDictGetCommands| &mut d.builtin,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn get_commands_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"builtin" => Some(0),
        _ => None,
    }
}

pub fn key_dict_get_commands_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictGetCommands>> {
    get_commands_hash(key).map(|h| &GET_COMMANDS_TABLE[h])
}

pub static GET_EXTMARK_TABLE: [KeySetLink<KeyDictGetExtmark>; 3] = [
    KeySetLink {
        str: Some(c"details"),
        field: KeyField::Boolean(
            |d: &KeyDictGetExtmark| &d.details,
            |d: &mut KeyDictGetExtmark| &mut d.details,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"hl_name"),
        field: KeyField::Boolean(
            |d: &KeyDictGetExtmark| &d.hl_name,
            |d: &mut KeyDictGetExtmark| &mut d.hl_name,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn get_extmark_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"details" => Some(0),
        b"hl_name" => Some(1),
        _ => None,
    }
}

pub fn key_dict_get_extmark_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictGetExtmark>> {
    get_extmark_hash(key).map(|h| &GET_EXTMARK_TABLE[h])
}

pub static GET_EXTMARKS_TABLE: [KeySetLink<KeyDictGetExtmarks>; 6] = [
    KeySetLink {
        str: Some(c"type"),
        field: KeyField::String(
            |d: &KeyDictGetExtmarks| &d.type_,
            |d: &mut KeyDictGetExtmarks| &mut d.type_,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"limit"),
        field: KeyField::Integer(
            |d: &KeyDictGetExtmarks| &d.limit,
            |d: &mut KeyDictGetExtmarks| &mut d.limit,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"details"),
        field: KeyField::Boolean(
            |d: &KeyDictGetExtmarks| &d.details,
            |d: &mut KeyDictGetExtmarks| &mut d.details,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"hl_name"),
        field: KeyField::Boolean(
            |d: &KeyDictGetExtmarks| &d.hl_name,
            |d: &mut KeyDictGetExtmarks| &mut d.hl_name,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"overlap"),
        field: KeyField::Boolean(
            |d: &KeyDictGetExtmarks| &d.overlap,
            |d: &mut KeyDictGetExtmarks| &mut d.overlap,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn get_extmarks_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"type" => Some(0),
        b"limit" => Some(1),
        b"details" => Some(2),
        b"hl_name" => Some(3),
        b"overlap" => Some(4),
        _ => None,
    }
}

pub fn key_dict_get_extmarks_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictGetExtmarks>> {
    get_extmarks_hash(key).map(|h| &GET_EXTMARKS_TABLE[h])
}

pub static GET_HIGHLIGHT_TABLE: [KeySetLink<KeyDictGetHighlight>; 5] = [
    KeySetLink {
        str: Some(c"id"),
        field: KeyField::Integer(
            |d: &KeyDictGetHighlight| &d.id,
            |d: &mut KeyDictGetHighlight| &mut d.id,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"link"),
        field: KeyField::Boolean(
            |d: &KeyDictGetHighlight| &d.link,
            |d: &mut KeyDictGetHighlight| &mut d.link,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"name"),
        field: KeyField::String(
            |d: &KeyDictGetHighlight| &d.name,
            |d: &mut KeyDictGetHighlight| &mut d.name,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"create"),
        field: KeyField::Boolean(
            |d: &KeyDictGetHighlight| &d.create,
            |d: &mut KeyDictGetHighlight| &mut d.create,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn get_highlight_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"id" => Some(0),
        b"link" => Some(1),
        b"name" => Some(2),
        b"create" => Some(3),
        _ => None,
    }
}

pub fn key_dict_get_highlight_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictGetHighlight>> {
    get_highlight_hash(key).map(|h| &GET_HIGHLIGHT_TABLE[h])
}

pub static GET_NS_TABLE: [KeySetLink<KeyDictGetNs>; 2] = [
    KeySetLink {
        str: Some(c"winid"),
        field: KeyField::I32(
            |d: &KeyDictGetNs| &d.winid,
            |d: &mut KeyDictGetNs| &mut d.winid,
        ),
        key_type: ObjectType::ObjectTypeWindow as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn get_ns_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"winid" => Some(0),
        _ => None,
    }
}

pub fn key_dict_get_ns_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictGetNs>> {
    get_ns_hash(key).map(|h| &GET_NS_TABLE[h])
}

pub static HIGHLIGHT_TABLE: [KeySetLink<KeyDictHighlight>; 37] = [
    KeySetLink {
        str: Some(c"bg"),
        field: KeyField::Object(
            |d: &KeyDictHighlight| &d.bg,
            |d: &mut KeyDictHighlight| &mut d.bg,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"fg"),
        field: KeyField::Object(
            |d: &KeyDictHighlight| &d.fg,
            |d: &mut KeyDictHighlight| &mut d.fg,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"sp"),
        field: KeyField::Object(
            |d: &KeyDictHighlight| &d.sp,
            |d: &mut KeyDictHighlight| &mut d.sp,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"dim"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.dim,
            |d: &mut KeyDictHighlight| &mut d.dim,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"url"),
        field: KeyField::String(
            |d: &KeyDictHighlight| &d.url,
            |d: &mut KeyDictHighlight| &mut d.url,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"bold"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.bold,
            |d: &mut KeyDictHighlight| &mut d.bold,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 6,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"font"),
        field: KeyField::String(
            |d: &KeyDictHighlight| &d.font,
            |d: &mut KeyDictHighlight| &mut d.font,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 7,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"link"),
        field: KeyField::Integer(
            |d: &KeyDictHighlight| &d.link,
            |d: &mut KeyDictHighlight| &mut d.link,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 8,
        is_hlgroup: true,
    },
    KeySetLink {
        str: Some(c"blend"),
        field: KeyField::Integer(
            |d: &KeyDictHighlight| &d.blend,
            |d: &mut KeyDictHighlight| &mut d.blend,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 9,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"force"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.force,
            |d: &mut KeyDictHighlight| &mut d.force,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 10,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"blink"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.blink,
            |d: &mut KeyDictHighlight| &mut d.blink,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 11,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"cterm"),
        field: KeyField::Dict(
            |d: &KeyDictHighlight| &d.cterm,
            |d: &mut KeyDictHighlight| &mut d.cterm,
        ),
        key_type: ObjectType::ObjectTypeDict as i32,
        opt_index: 12,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"italic"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.italic,
            |d: &mut KeyDictHighlight| &mut d.italic,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 13,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"update"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.update,
            |d: &mut KeyDictHighlight| &mut d.update,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 14,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"reverse"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.reverse,
            |d: &mut KeyDictHighlight| &mut d.reverse,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 15,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"default"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.default_,
            |d: &mut KeyDictHighlight| &mut d.default_,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 16,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"altfont"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.altfont,
            |d: &mut KeyDictHighlight| &mut d.altfont,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 17,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"conceal"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.conceal,
            |d: &mut KeyDictHighlight| &mut d.conceal,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 18,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"special"),
        field: KeyField::Object(
            |d: &KeyDictHighlight| &d.special,
            |d: &mut KeyDictHighlight| &mut d.special,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 19,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"ctermfg"),
        field: KeyField::Object(
            |d: &KeyDictHighlight| &d.ctermfg,
            |d: &mut KeyDictHighlight| &mut d.ctermfg,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 20,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"ctermbg"),
        field: KeyField::Object(
            |d: &KeyDictHighlight| &d.ctermbg,
            |d: &mut KeyDictHighlight| &mut d.ctermbg,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 21,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"fallback"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.fallback,
            |d: &mut KeyDictHighlight| &mut d.fallback,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 22,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"overline"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.overline,
            |d: &mut KeyDictHighlight| &mut d.overline,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 23,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"standout"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.standout,
            |d: &mut KeyDictHighlight| &mut d.standout,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 24,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"nocombine"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.nocombine,
            |d: &mut KeyDictHighlight| &mut d.nocombine,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 25,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"undercurl"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.undercurl,
            |d: &mut KeyDictHighlight| &mut d.undercurl,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 26,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"underline"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.underline,
            |d: &mut KeyDictHighlight| &mut d.underline,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 27,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"background"),
        field: KeyField::Object(
            |d: &KeyDictHighlight| &d.background,
            |d: &mut KeyDictHighlight| &mut d.background,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 28,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"bg_indexed"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.bg_indexed,
            |d: &mut KeyDictHighlight| &mut d.bg_indexed,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 29,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"foreground"),
        field: KeyField::Object(
            |d: &KeyDictHighlight| &d.foreground,
            |d: &mut KeyDictHighlight| &mut d.foreground,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 30,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"fg_indexed"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.fg_indexed,
            |d: &mut KeyDictHighlight| &mut d.fg_indexed,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 31,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"link_global"),
        field: KeyField::Integer(
            |d: &KeyDictHighlight| &d.link_global,
            |d: &mut KeyDictHighlight| &mut d.link_global,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 32,
        is_hlgroup: true,
    },
    KeySetLink {
        str: Some(c"underdashed"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.underdashed,
            |d: &mut KeyDictHighlight| &mut d.underdashed,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 33,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"underdotted"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.underdotted,
            |d: &mut KeyDictHighlight| &mut d.underdotted,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 34,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"underdouble"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.underdouble,
            |d: &mut KeyDictHighlight| &mut d.underdouble,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 35,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"strikethrough"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlight| &d.strikethrough,
            |d: &mut KeyDictHighlight| &mut d.strikethrough,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 36,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn highlight_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"bg" => Some(0),
        b"fg" => Some(1),
        b"sp" => Some(2),
        b"dim" => Some(3),
        b"url" => Some(4),
        b"bold" => Some(5),
        b"font" => Some(6),
        b"link" => Some(7),
        b"blend" => Some(8),
        b"force" => Some(9),
        b"blink" => Some(10),
        b"cterm" => Some(11),
        b"italic" => Some(12),
        b"update" => Some(13),
        b"reverse" => Some(14),
        b"default" => Some(15),
        b"altfont" => Some(16),
        b"conceal" => Some(17),
        b"special" => Some(18),
        b"ctermfg" => Some(19),
        b"ctermbg" => Some(20),
        b"fallback" => Some(21),
        b"overline" => Some(22),
        b"standout" => Some(23),
        b"nocombine" => Some(24),
        b"undercurl" => Some(25),
        b"underline" => Some(26),
        b"background" => Some(27),
        b"bg_indexed" => Some(28),
        b"foreground" => Some(29),
        b"fg_indexed" => Some(30),
        b"link_global" => Some(31),
        b"underdashed" => Some(32),
        b"underdotted" => Some(33),
        b"underdouble" => Some(34),
        b"strikethrough" => Some(35),
        _ => None,
    }
}

pub fn key_dict_highlight_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictHighlight>> {
    highlight_hash(key).map(|h| &HIGHLIGHT_TABLE[h])
}

pub static HIGHLIGHT_CTERM_TABLE: [KeySetLink<KeyDictHighlightCterm>; 17] = [
    KeySetLink {
        str: Some(c"dim"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlightCterm| &d.dim,
            |d: &mut KeyDictHighlightCterm| &mut d.dim,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"bold"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlightCterm| &d.bold,
            |d: &mut KeyDictHighlightCterm| &mut d.bold,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"blink"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlightCterm| &d.blink,
            |d: &mut KeyDictHighlightCterm| &mut d.blink,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"italic"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlightCterm| &d.italic,
            |d: &mut KeyDictHighlightCterm| &mut d.italic,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"altfont"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlightCterm| &d.altfont,
            |d: &mut KeyDictHighlightCterm| &mut d.altfont,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"conceal"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlightCterm| &d.conceal,
            |d: &mut KeyDictHighlightCterm| &mut d.conceal,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"reverse"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlightCterm| &d.reverse,
            |d: &mut KeyDictHighlightCterm| &mut d.reverse,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"overline"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlightCterm| &d.overline,
            |d: &mut KeyDictHighlightCterm| &mut d.overline,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"standout"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlightCterm| &d.standout,
            |d: &mut KeyDictHighlightCterm| &mut d.standout,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"nocombine"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlightCterm| &d.nocombine,
            |d: &mut KeyDictHighlightCterm| &mut d.nocombine,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"undercurl"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlightCterm| &d.undercurl,
            |d: &mut KeyDictHighlightCterm| &mut d.undercurl,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"underline"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlightCterm| &d.underline,
            |d: &mut KeyDictHighlightCterm| &mut d.underline,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"underdashed"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlightCterm| &d.underdashed,
            |d: &mut KeyDictHighlightCterm| &mut d.underdashed,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"underdotted"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlightCterm| &d.underdotted,
            |d: &mut KeyDictHighlightCterm| &mut d.underdotted,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"underdouble"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlightCterm| &d.underdouble,
            |d: &mut KeyDictHighlightCterm| &mut d.underdouble,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"strikethrough"),
        field: KeyField::Boolean(
            |d: &KeyDictHighlightCterm| &d.strikethrough,
            |d: &mut KeyDictHighlightCterm| &mut d.strikethrough,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn highlight_cterm_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"dim" => Some(0),
        b"bold" => Some(1),
        b"blink" => Some(2),
        b"italic" => Some(3),
        b"altfont" => Some(4),
        b"conceal" => Some(5),
        b"reverse" => Some(6),
        b"overline" => Some(7),
        b"standout" => Some(8),
        b"nocombine" => Some(9),
        b"undercurl" => Some(10),
        b"underline" => Some(11),
        b"underdashed" => Some(12),
        b"underdotted" => Some(13),
        b"underdouble" => Some(14),
        b"strikethrough" => Some(15),
        _ => None,
    }
}

pub fn key_dict_highlight_cterm_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictHighlightCterm>> {
    highlight_cterm_hash(key).map(|h| &HIGHLIGHT_CTERM_TABLE[h])
}

pub static KEYMAP_TABLE: [KeySetLink<KeyDictKeymap>; 10] = [
    KeySetLink {
        str: Some(c"desc"),
        field: KeyField::String(
            |d: &KeyDictKeymap| &d.desc,
            |d: &mut KeyDictKeymap| &mut d.desc,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"expr"),
        field: KeyField::Boolean(
            |d: &KeyDictKeymap| &d.expr,
            |d: &mut KeyDictKeymap| &mut d.expr,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"script"),
        field: KeyField::Boolean(
            |d: &KeyDictKeymap| &d.script,
            |d: &mut KeyDictKeymap| &mut d.script,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"silent"),
        field: KeyField::Boolean(
            |d: &KeyDictKeymap| &d.silent,
            |d: &mut KeyDictKeymap| &mut d.silent,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"unique"),
        field: KeyField::Boolean(
            |d: &KeyDictKeymap| &d.unique,
            |d: &mut KeyDictKeymap| &mut d.unique,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"nowait"),
        field: KeyField::Boolean(
            |d: &KeyDictKeymap| &d.nowait,
            |d: &mut KeyDictKeymap| &mut d.nowait,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 6,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"noremap"),
        field: KeyField::Boolean(
            |d: &KeyDictKeymap| &d.noremap,
            |d: &mut KeyDictKeymap| &mut d.noremap,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 7,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"callback"),
        field: KeyField::I32(
            |d: &KeyDictKeymap| &d.callback,
            |d: &mut KeyDictKeymap| &mut d.callback,
        ),
        key_type: ObjectType::ObjectTypeLuaRef as i32,
        opt_index: 8,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"replace_keycodes"),
        field: KeyField::Boolean(
            |d: &KeyDictKeymap| &d.replace_keycodes,
            |d: &mut KeyDictKeymap| &mut d.replace_keycodes,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 9,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn keymap_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"desc" => Some(0),
        b"expr" => Some(1),
        b"script" => Some(2),
        b"silent" => Some(3),
        b"unique" => Some(4),
        b"nowait" => Some(5),
        b"noremap" => Some(6),
        b"callback" => Some(7),
        b"replace_keycodes" => Some(8),
        _ => None,
    }
}

pub fn key_dict_keymap_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictKeymap>> {
    keymap_hash(key).map(|h| &KEYMAP_TABLE[h])
}

pub static KEYMAP_DEL_TABLE: [KeySetLink<KeyDictKeymapDel>; 2] = [
    KeySetLink {
        str: Some(c"lhs"),
        field: KeyField::Boolean(
            |d: &KeyDictKeymapDel| &d.lhs,
            |d: &mut KeyDictKeymapDel| &mut d.lhs,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn keymap_del_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"lhs" => Some(0),
        _ => None,
    }
}

pub fn key_dict_keymap_del_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictKeymapDel>> {
    keymap_del_hash(key).map(|h| &KEYMAP_DEL_TABLE[h])
}

pub static NS_OPTS_TABLE: [KeySetLink<KeyDictNsOpts>; 2] = [
    KeySetLink {
        str: Some(c"wins"),
        field: KeyField::Array(
            |d: &KeyDictNsOpts| &d.wins,
            |d: &mut KeyDictNsOpts| &mut d.wins,
        ),
        key_type: ObjectType::ObjectTypeArray as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn ns_opts_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"wins" => Some(0),
        _ => None,
    }
}

pub fn key_dict_ns_opts_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictNsOpts>> {
    ns_opts_hash(key).map(|h| &NS_OPTS_TABLE[h])
}

pub static OPEN_TERM_TABLE: [KeySetLink<KeyDictOpenTerm>; 3] = [
    KeySetLink {
        str: Some(c"on_input"),
        field: KeyField::I32(
            |d: &KeyDictOpenTerm| &d.on_input,
            |d: &mut KeyDictOpenTerm| &mut d.on_input,
        ),
        key_type: ObjectType::ObjectTypeLuaRef as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"force_crlf"),
        field: KeyField::Boolean(
            |d: &KeyDictOpenTerm| &d.force_crlf,
            |d: &mut KeyDictOpenTerm| &mut d.force_crlf,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn open_term_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"on_input" => Some(0),
        b"force_crlf" => Some(1),
        _ => None,
    }
}

pub fn key_dict_open_term_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictOpenTerm>> {
    open_term_hash(key).map(|h| &OPEN_TERM_TABLE[h])
}

pub static OPTION_TABLE: [KeySetLink<KeyDictOption>; 8] = [
    KeySetLink {
        str: Some(c"buf"),
        field: KeyField::I32(
            |d: &KeyDictOption| &d.buf,
            |d: &mut KeyDictOption| &mut d.buf,
        ),
        key_type: ObjectType::ObjectTypeBuffer as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"tab"),
        field: KeyField::I32(
            |d: &KeyDictOption| &d.tab,
            |d: &mut KeyDictOption| &mut d.tab,
        ),
        key_type: ObjectType::ObjectTypeTabpage as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"win"),
        field: KeyField::I32(
            |d: &KeyDictOption| &d.win,
            |d: &mut KeyDictOption| &mut d.win,
        ),
        key_type: ObjectType::ObjectTypeWindow as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"scope"),
        field: KeyField::String(
            |d: &KeyDictOption| &d.scope,
            |d: &mut KeyDictOption| &mut d.scope,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"dry_run"),
        field: KeyField::Boolean(
            |d: &KeyDictOption| &d.dry_run,
            |d: &mut KeyDictOption| &mut d.dry_run,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"filetype"),
        field: KeyField::String(
            |d: &KeyDictOption| &d.filetype,
            |d: &mut KeyDictOption| &mut d.filetype,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 6,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"operation"),
        field: KeyField::String(
            |d: &KeyDictOption| &d.operation,
            |d: &mut KeyDictOption| &mut d.operation,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 7,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn option_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"buf" => Some(0),
        b"tab" => Some(1),
        b"win" => Some(2),
        b"scope" => Some(3),
        b"dry_run" => Some(4),
        b"filetype" => Some(5),
        b"operation" => Some(6),
        _ => None,
    }
}

pub fn key_dict_option_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictOption>> {
    option_hash(key).map(|h| &OPTION_TABLE[h])
}

pub static REDRAW_TABLE: [KeySetLink<KeyDictRedraw>; 11] = [
    KeySetLink {
        str: Some(c"buf"),
        field: KeyField::I32(
            |d: &KeyDictRedraw| &d.buf,
            |d: &mut KeyDictRedraw| &mut d.buf,
        ),
        key_type: ObjectType::ObjectTypeBuffer as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"win"),
        field: KeyField::I32(
            |d: &KeyDictRedraw| &d.win,
            |d: &mut KeyDictRedraw| &mut d.win,
        ),
        key_type: ObjectType::ObjectTypeWindow as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"flush"),
        field: KeyField::Boolean(
            |d: &KeyDictRedraw| &d.flush,
            |d: &mut KeyDictRedraw| &mut d.flush,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"range"),
        field: KeyField::Array(
            |d: &KeyDictRedraw| &d.range,
            |d: &mut KeyDictRedraw| &mut d.range,
        ),
        key_type: ObjectType::ObjectTypeArray as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"valid"),
        field: KeyField::Boolean(
            |d: &KeyDictRedraw| &d.valid,
            |d: &mut KeyDictRedraw| &mut d.valid,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"cursor"),
        field: KeyField::Boolean(
            |d: &KeyDictRedraw| &d.cursor,
            |d: &mut KeyDictRedraw| &mut d.cursor,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 6,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"winbar"),
        field: KeyField::Boolean(
            |d: &KeyDictRedraw| &d.winbar,
            |d: &mut KeyDictRedraw| &mut d.winbar,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 7,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"tabline"),
        field: KeyField::Boolean(
            |d: &KeyDictRedraw| &d.tabline,
            |d: &mut KeyDictRedraw| &mut d.tabline,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 8,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"statusline"),
        field: KeyField::Boolean(
            |d: &KeyDictRedraw| &d.statusline,
            |d: &mut KeyDictRedraw| &mut d.statusline,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 9,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"statuscolumn"),
        field: KeyField::Boolean(
            |d: &KeyDictRedraw| &d.statuscolumn,
            |d: &mut KeyDictRedraw| &mut d.statuscolumn,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 10,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn redraw_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"buf" => Some(0),
        b"win" => Some(1),
        b"flush" => Some(2),
        b"range" => Some(3),
        b"valid" => Some(4),
        b"cursor" => Some(5),
        b"winbar" => Some(6),
        b"tabline" => Some(7),
        b"statusline" => Some(8),
        b"statuscolumn" => Some(9),
        _ => None,
    }
}

pub fn key_dict_redraw_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictRedraw>> {
    redraw_hash(key).map(|h| &REDRAW_TABLE[h])
}

pub static RUNTIME_TABLE: [KeySetLink<KeyDictRuntime>; 3] = [
    KeySetLink {
        str: Some(c"is_lua"),
        field: KeyField::Boolean(
            |d: &KeyDictRuntime| &d.is_lua,
            |d: &mut KeyDictRuntime| &mut d.is_lua,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"do_source"),
        field: KeyField::Boolean(
            |d: &KeyDictRuntime| &d.do_source,
            |d: &mut KeyDictRuntime| &mut d.do_source,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn runtime_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"is_lua" => Some(0),
        b"do_source" => Some(1),
        _ => None,
    }
}

pub fn key_dict_runtime_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictRuntime>> {
    runtime_hash(key).map(|h| &RUNTIME_TABLE[h])
}

pub static SET_DECORATION_PROVIDER_TABLE: [KeySetLink<KeyDictSetDecorationProvider>; 11] = [
    KeySetLink {
        str: Some(c"on_buf"),
        field: KeyField::I32(
            |d: &KeyDictSetDecorationProvider| &d.on_buf,
            |d: &mut KeyDictSetDecorationProvider| &mut d.on_buf,
        ),
        key_type: ObjectType::ObjectTypeLuaRef as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"on_end"),
        field: KeyField::I32(
            |d: &KeyDictSetDecorationProvider| &d.on_end,
            |d: &mut KeyDictSetDecorationProvider| &mut d.on_end,
        ),
        key_type: ObjectType::ObjectTypeLuaRef as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"on_win"),
        field: KeyField::I32(
            |d: &KeyDictSetDecorationProvider| &d.on_win,
            |d: &mut KeyDictSetDecorationProvider| &mut d.on_win,
        ),
        key_type: ObjectType::ObjectTypeLuaRef as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"on_line"),
        field: KeyField::I32(
            |d: &KeyDictSetDecorationProvider| &d.on_line,
            |d: &mut KeyDictSetDecorationProvider| &mut d.on_line,
        ),
        key_type: ObjectType::ObjectTypeLuaRef as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"on_range"),
        field: KeyField::I32(
            |d: &KeyDictSetDecorationProvider| &d.on_range,
            |d: &mut KeyDictSetDecorationProvider| &mut d.on_range,
        ),
        key_type: ObjectType::ObjectTypeLuaRef as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"on_start"),
        field: KeyField::I32(
            |d: &KeyDictSetDecorationProvider| &d.on_start,
            |d: &mut KeyDictSetDecorationProvider| &mut d.on_start,
        ),
        key_type: ObjectType::ObjectTypeLuaRef as i32,
        opt_index: 6,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"_on_hl_def"),
        field: KeyField::I32(
            |d: &KeyDictSetDecorationProvider| &d._on_hl_def,
            |d: &mut KeyDictSetDecorationProvider| &mut d._on_hl_def,
        ),
        key_type: ObjectType::ObjectTypeLuaRef as i32,
        opt_index: 7,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"_on_spell_nav"),
        field: KeyField::I32(
            |d: &KeyDictSetDecorationProvider| &d._on_spell_nav,
            |d: &mut KeyDictSetDecorationProvider| &mut d._on_spell_nav,
        ),
        key_type: ObjectType::ObjectTypeLuaRef as i32,
        opt_index: 8,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"_on_conceal_line"),
        field: KeyField::I32(
            |d: &KeyDictSetDecorationProvider| &d._on_conceal_line,
            |d: &mut KeyDictSetDecorationProvider| &mut d._on_conceal_line,
        ),
        key_type: ObjectType::ObjectTypeLuaRef as i32,
        opt_index: 9,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"_on_conceal"),
        field: KeyField::I32(
            |d: &KeyDictSetDecorationProvider| &d._on_conceal,
            |d: &mut KeyDictSetDecorationProvider| &mut d._on_conceal,
        ),
        key_type: ObjectType::ObjectTypeLuaRef as i32,
        opt_index: 10,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn set_decoration_provider_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"on_buf" => Some(0),
        b"on_end" => Some(1),
        b"on_win" => Some(2),
        b"on_line" => Some(3),
        b"on_range" => Some(4),
        b"on_start" => Some(5),
        b"_on_hl_def" => Some(6),
        b"_on_spell_nav" => Some(7),
        b"_on_conceal_line" => Some(8),
        b"_on_conceal" => Some(9),
        _ => None,
    }
}

pub fn key_dict_set_decoration_provider_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictSetDecorationProvider>> {
    set_decoration_provider_hash(key).map(|h| &SET_DECORATION_PROVIDER_TABLE[h])
}

pub static SET_EXTMARK_TABLE: [KeySetLink<KeyDictSetExtmark>; 37] = [
    KeySetLink {
        str: Some(c"id"),
        field: KeyField::Integer(
            |d: &KeyDictSetExtmark| &d.id,
            |d: &mut KeyDictSetExtmark| &mut d.id,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"url"),
        field: KeyField::String(
            |d: &KeyDictSetExtmark| &d.url,
            |d: &mut KeyDictSetExtmark| &mut d.url,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"spell"),
        field: KeyField::Boolean(
            |d: &KeyDictSetExtmark| &d.spell,
            |d: &mut KeyDictSetExtmark| &mut d.spell,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"scoped"),
        field: KeyField::Boolean(
            |d: &KeyDictSetExtmark| &d.scoped,
            |d: &mut KeyDictSetExtmark| &mut d.scoped,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"hl_eol"),
        field: KeyField::Boolean(
            |d: &KeyDictSetExtmark| &d.hl_eol,
            |d: &mut KeyDictSetExtmark| &mut d.hl_eol,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"strict"),
        field: KeyField::Boolean(
            |d: &KeyDictSetExtmark| &d.strict,
            |d: &mut KeyDictSetExtmark| &mut d.strict,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 6,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"end_col"),
        field: KeyField::Integer(
            |d: &KeyDictSetExtmark| &d.end_col,
            |d: &mut KeyDictSetExtmark| &mut d.end_col,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 7,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"conceal"),
        field: KeyField::Object(
            |d: &KeyDictSetExtmark| &d.conceal,
            |d: &mut KeyDictSetExtmark| &mut d.conceal,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 8,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"hl_mode"),
        field: KeyField::String(
            |d: &KeyDictSetExtmark| &d.hl_mode,
            |d: &mut KeyDictSetExtmark| &mut d.hl_mode,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 9,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"end_row"),
        field: KeyField::Integer(
            |d: &KeyDictSetExtmark| &d.end_row,
            |d: &mut KeyDictSetExtmark| &mut d.end_row,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 10,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"end_line"),
        field: KeyField::Integer(
            |d: &KeyDictSetExtmark| &d.end_line,
            |d: &mut KeyDictSetExtmark| &mut d.end_line,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 11,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"hl_group"),
        field: KeyField::Object(
            |d: &KeyDictSetExtmark| &d.hl_group,
            |d: &mut KeyDictSetExtmark| &mut d.hl_group,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 12,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"priority"),
        field: KeyField::Integer(
            |d: &KeyDictSetExtmark| &d.priority,
            |d: &mut KeyDictSetExtmark| &mut d.priority,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 13,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"ephemeral"),
        field: KeyField::Boolean(
            |d: &KeyDictSetExtmark| &d.ephemeral,
            |d: &mut KeyDictSetExtmark| &mut d.ephemeral,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 14,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"sign_text"),
        field: KeyField::String(
            |d: &KeyDictSetExtmark| &d.sign_text,
            |d: &mut KeyDictSetExtmark| &mut d.sign_text,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 15,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"virt_text"),
        field: KeyField::Array(
            |d: &KeyDictSetExtmark| &d.virt_text,
            |d: &mut KeyDictSetExtmark| &mut d.virt_text,
        ),
        key_type: ObjectType::ObjectTypeArray as i32,
        opt_index: 16,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"invalidate"),
        field: KeyField::Boolean(
            |d: &KeyDictSetExtmark| &d.invalidate,
            |d: &mut KeyDictSetExtmark| &mut d.invalidate,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 17,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"ui_watched"),
        field: KeyField::Boolean(
            |d: &KeyDictSetExtmark| &d.ui_watched,
            |d: &mut KeyDictSetExtmark| &mut d.ui_watched,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 18,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"virt_lines"),
        field: KeyField::Array(
            |d: &KeyDictSetExtmark| &d.virt_lines,
            |d: &mut KeyDictSetExtmark| &mut d.virt_lines,
        ),
        key_type: ObjectType::ObjectTypeArray as i32,
        opt_index: 19,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"_subpriority"),
        field: KeyField::Integer(
            |d: &KeyDictSetExtmark| &d._subpriority,
            |d: &mut KeyDictSetExtmark| &mut d._subpriority,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 20,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"undo_restore"),
        field: KeyField::Boolean(
            |d: &KeyDictSetExtmark| &d.undo_restore,
            |d: &mut KeyDictSetExtmark| &mut d.undo_restore,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 21,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"conceal_lines"),
        field: KeyField::String(
            |d: &KeyDictSetExtmark| &d.conceal_lines,
            |d: &mut KeyDictSetExtmark| &mut d.conceal_lines,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 22,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"line_hl_group"),
        field: KeyField::Integer(
            |d: &KeyDictSetExtmark| &d.line_hl_group,
            |d: &mut KeyDictSetExtmark| &mut d.line_hl_group,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 23,
        is_hlgroup: true,
    },
    KeySetLink {
        str: Some(c"right_gravity"),
        field: KeyField::Boolean(
            |d: &KeyDictSetExtmark| &d.right_gravity,
            |d: &mut KeyDictSetExtmark| &mut d.right_gravity,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 24,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"sign_hl_group"),
        field: KeyField::Integer(
            |d: &KeyDictSetExtmark| &d.sign_hl_group,
            |d: &mut KeyDictSetExtmark| &mut d.sign_hl_group,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 25,
        is_hlgroup: true,
    },
    KeySetLink {
        str: Some(c"virt_text_pos"),
        field: KeyField::String(
            |d: &KeyDictSetExtmark| &d.virt_text_pos,
            |d: &mut KeyDictSetExtmark| &mut d.virt_text_pos,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 26,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"virt_text_hide"),
        field: KeyField::Boolean(
            |d: &KeyDictSetExtmark| &d.virt_text_hide,
            |d: &mut KeyDictSetExtmark| &mut d.virt_text_hide,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 27,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"number_hl_group"),
        field: KeyField::Integer(
            |d: &KeyDictSetExtmark| &d.number_hl_group,
            |d: &mut KeyDictSetExtmark| &mut d.number_hl_group,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 28,
        is_hlgroup: true,
    },
    KeySetLink {
        str: Some(c"virt_lines_above"),
        field: KeyField::Boolean(
            |d: &KeyDictSetExtmark| &d.virt_lines_above,
            |d: &mut KeyDictSetExtmark| &mut d.virt_lines_above,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 29,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"end_right_gravity"),
        field: KeyField::Boolean(
            |d: &KeyDictSetExtmark| &d.end_right_gravity,
            |d: &mut KeyDictSetExtmark| &mut d.end_right_gravity,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 30,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"virt_text_win_col"),
        field: KeyField::Integer(
            |d: &KeyDictSetExtmark| &d.virt_text_win_col,
            |d: &mut KeyDictSetExtmark| &mut d.virt_text_win_col,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 31,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"virt_lines_leftcol"),
        field: KeyField::Boolean(
            |d: &KeyDictSetExtmark| &d.virt_lines_leftcol,
            |d: &mut KeyDictSetExtmark| &mut d.virt_lines_leftcol,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 32,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"cursorline_hl_group"),
        field: KeyField::Integer(
            |d: &KeyDictSetExtmark| &d.cursorline_hl_group,
            |d: &mut KeyDictSetExtmark| &mut d.cursorline_hl_group,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 33,
        is_hlgroup: true,
    },
    KeySetLink {
        str: Some(c"virt_lines_overflow"),
        field: KeyField::String(
            |d: &KeyDictSetExtmark| &d.virt_lines_overflow,
            |d: &mut KeyDictSetExtmark| &mut d.virt_lines_overflow,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 34,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"virt_text_repeat_linebreak"),
        field: KeyField::Boolean(
            |d: &KeyDictSetExtmark| &d.virt_text_repeat_linebreak,
            |d: &mut KeyDictSetExtmark| &mut d.virt_text_repeat_linebreak,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 35,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"_conceal_continuation"),
        field: KeyField::Boolean(
            |d: &KeyDictSetExtmark| &d._conceal_continuation,
            |d: &mut KeyDictSetExtmark| &mut d._conceal_continuation,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 36,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn set_extmark_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"id" => Some(0),
        b"url" => Some(1),
        b"spell" => Some(2),
        b"scoped" => Some(3),
        b"hl_eol" => Some(4),
        b"strict" => Some(5),
        b"end_col" => Some(6),
        b"conceal" => Some(7),
        b"hl_mode" => Some(8),
        b"end_row" => Some(9),
        b"end_line" => Some(10),
        b"hl_group" => Some(11),
        b"priority" => Some(12),
        b"ephemeral" => Some(13),
        b"sign_text" => Some(14),
        b"virt_text" => Some(15),
        b"invalidate" => Some(16),
        b"ui_watched" => Some(17),
        b"virt_lines" => Some(18),
        b"_subpriority" => Some(19),
        b"undo_restore" => Some(20),
        b"conceal_lines" => Some(21),
        b"line_hl_group" => Some(22),
        b"right_gravity" => Some(23),
        b"sign_hl_group" => Some(24),
        b"virt_text_pos" => Some(25),
        b"virt_text_hide" => Some(26),
        b"number_hl_group" => Some(27),
        b"virt_lines_above" => Some(28),
        b"end_right_gravity" => Some(29),
        b"virt_text_win_col" => Some(30),
        b"virt_lines_leftcol" => Some(31),
        b"cursorline_hl_group" => Some(32),
        b"virt_lines_overflow" => Some(33),
        b"virt_text_repeat_linebreak" => Some(34),
        b"_conceal_continuation" => Some(35),
        _ => None,
    }
}

pub fn key_dict_set_extmark_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictSetExtmark>> {
    set_extmark_hash(key).map(|h| &SET_EXTMARK_TABLE[h])
}

pub static TABPAGE_CONFIG_TABLE: [KeySetLink<KeyDictTabpageConfig>; 2] = [
    KeySetLink {
        str: Some(c"after"),
        field: KeyField::Integer(
            |d: &KeyDictTabpageConfig| &d.after,
            |d: &mut KeyDictTabpageConfig| &mut d.after,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn tabpage_config_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"after" => Some(0),
        _ => None,
    }
}

pub fn key_dict_tabpage_config_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictTabpageConfig>> {
    tabpage_config_hash(key).map(|h| &TABPAGE_CONFIG_TABLE[h])
}

pub static USER_COMMAND_TABLE: [KeySetLink<KeyDictUserCommand>; 13] = [
    KeySetLink {
        str: Some(c"bar"),
        field: KeyField::Boolean(
            |d: &KeyDictUserCommand| &d.bar,
            |d: &mut KeyDictUserCommand| &mut d.bar,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"addr"),
        field: KeyField::Object(
            |d: &KeyDictUserCommand| &d.addr,
            |d: &mut KeyDictUserCommand| &mut d.addr,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"bang"),
        field: KeyField::Boolean(
            |d: &KeyDictUserCommand| &d.bang,
            |d: &mut KeyDictUserCommand| &mut d.bang,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"desc"),
        field: KeyField::Object(
            |d: &KeyDictUserCommand| &d.desc,
            |d: &mut KeyDictUserCommand| &mut d.desc,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"count"),
        field: KeyField::Object(
            |d: &KeyDictUserCommand| &d.count,
            |d: &mut KeyDictUserCommand| &mut d.count,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"force"),
        field: KeyField::Boolean(
            |d: &KeyDictUserCommand| &d.force,
            |d: &mut KeyDictUserCommand| &mut d.force,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 6,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"nargs"),
        field: KeyField::Object(
            |d: &KeyDictUserCommand| &d.nargs,
            |d: &mut KeyDictUserCommand| &mut d.nargs,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 7,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"range"),
        field: KeyField::Object(
            |d: &KeyDictUserCommand| &d.range,
            |d: &mut KeyDictUserCommand| &mut d.range,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 8,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"preview"),
        field: KeyField::Object(
            |d: &KeyDictUserCommand| &d.preview,
            |d: &mut KeyDictUserCommand| &mut d.preview,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 9,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"complete"),
        field: KeyField::Object(
            |d: &KeyDictUserCommand| &d.complete,
            |d: &mut KeyDictUserCommand| &mut d.complete,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 10,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"register"),
        field: KeyField::Boolean(
            |d: &KeyDictUserCommand| &d.register_,
            |d: &mut KeyDictUserCommand| &mut d.register_,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 11,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"keepscript"),
        field: KeyField::Boolean(
            |d: &KeyDictUserCommand| &d.keepscript,
            |d: &mut KeyDictUserCommand| &mut d.keepscript,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 12,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn user_command_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"bar" => Some(0),
        b"addr" => Some(1),
        b"bang" => Some(2),
        b"desc" => Some(3),
        b"count" => Some(4),
        b"force" => Some(5),
        b"nargs" => Some(6),
        b"range" => Some(7),
        b"preview" => Some(8),
        b"complete" => Some(9),
        b"register" => Some(10),
        b"keepscript" => Some(11),
        _ => None,
    }
}

pub fn key_dict_user_command_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictUserCommand>> {
    user_command_hash(key).map(|h| &USER_COMMAND_TABLE[h])
}

pub static WIN_CONFIG_TABLE: [KeySetLink<KeyDictWinConfig>; 25] = [
    KeySetLink {
        str: Some(c"col"),
        field: KeyField::Float(
            |d: &KeyDictWinConfig| &d.col,
            |d: &mut KeyDictWinConfig| &mut d.col,
        ),
        key_type: ObjectType::ObjectTypeFloat as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"row"),
        field: KeyField::Float(
            |d: &KeyDictWinConfig| &d.row,
            |d: &mut KeyDictWinConfig| &mut d.row,
        ),
        key_type: ObjectType::ObjectTypeFloat as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"win"),
        field: KeyField::I32(
            |d: &KeyDictWinConfig| &d.win,
            |d: &mut KeyDictWinConfig| &mut d.win,
        ),
        key_type: ObjectType::ObjectTypeWindow as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"hide"),
        field: KeyField::Boolean(
            |d: &KeyDictWinConfig| &d.hide,
            |d: &mut KeyDictWinConfig| &mut d.hide,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"width"),
        field: KeyField::Integer(
            |d: &KeyDictWinConfig| &d.width,
            |d: &mut KeyDictWinConfig| &mut d.width,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"split"),
        field: KeyField::String(
            |d: &KeyDictWinConfig| &d.split,
            |d: &mut KeyDictWinConfig| &mut d.split,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 6,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"title"),
        field: KeyField::Object(
            |d: &KeyDictWinConfig| &d.title,
            |d: &mut KeyDictWinConfig| &mut d.title,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 7,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"mouse"),
        field: KeyField::Boolean(
            |d: &KeyDictWinConfig| &d.mouse,
            |d: &mut KeyDictWinConfig| &mut d.mouse,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 8,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"fixed"),
        field: KeyField::Boolean(
            |d: &KeyDictWinConfig| &d.fixed,
            |d: &mut KeyDictWinConfig| &mut d.fixed,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 9,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"style"),
        field: KeyField::String(
            |d: &KeyDictWinConfig| &d.style,
            |d: &mut KeyDictWinConfig| &mut d.style,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 10,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"anchor"),
        field: KeyField::String(
            |d: &KeyDictWinConfig| &d.anchor,
            |d: &mut KeyDictWinConfig| &mut d.anchor,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 11,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"bufpos"),
        field: KeyField::Array(
            |d: &KeyDictWinConfig| &d.bufpos,
            |d: &mut KeyDictWinConfig| &mut d.bufpos,
        ),
        key_type: ObjectType::ObjectTypeArray as i32,
        opt_index: 12,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"height"),
        field: KeyField::Integer(
            |d: &KeyDictWinConfig| &d.height,
            |d: &mut KeyDictWinConfig| &mut d.height,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 13,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"zindex"),
        field: KeyField::Integer(
            |d: &KeyDictWinConfig| &d.zindex,
            |d: &mut KeyDictWinConfig| &mut d.zindex,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 14,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"footer"),
        field: KeyField::Object(
            |d: &KeyDictWinConfig| &d.footer,
            |d: &mut KeyDictWinConfig| &mut d.footer,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 15,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"border"),
        field: KeyField::Object(
            |d: &KeyDictWinConfig| &d.border,
            |d: &mut KeyDictWinConfig| &mut d.border,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 16,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"external"),
        field: KeyField::Boolean(
            |d: &KeyDictWinConfig| &d.external,
            |d: &mut KeyDictWinConfig| &mut d.external,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 17,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"relative"),
        field: KeyField::String(
            |d: &KeyDictWinConfig| &d.relative,
            |d: &mut KeyDictWinConfig| &mut d.relative,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 18,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"vertical"),
        field: KeyField::Boolean(
            |d: &KeyDictWinConfig| &d.vertical,
            |d: &mut KeyDictWinConfig| &mut d.vertical,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 19,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"focusable"),
        field: KeyField::Boolean(
            |d: &KeyDictWinConfig| &d.focusable,
            |d: &mut KeyDictWinConfig| &mut d.focusable,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 20,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"noautocmd"),
        field: KeyField::Boolean(
            |d: &KeyDictWinConfig| &d.noautocmd,
            |d: &mut KeyDictWinConfig| &mut d.noautocmd,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 21,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"title_pos"),
        field: KeyField::String(
            |d: &KeyDictWinConfig| &d.title_pos,
            |d: &mut KeyDictWinConfig| &mut d.title_pos,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 22,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"footer_pos"),
        field: KeyField::String(
            |d: &KeyDictWinConfig| &d.footer_pos,
            |d: &mut KeyDictWinConfig| &mut d.footer_pos,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 23,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"_cmdline_offset"),
        field: KeyField::Integer(
            |d: &KeyDictWinConfig| &d._cmdline_offset,
            |d: &mut KeyDictWinConfig| &mut d._cmdline_offset,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 24,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn win_config_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"col" => Some(0),
        b"row" => Some(1),
        b"win" => Some(2),
        b"hide" => Some(3),
        b"width" => Some(4),
        b"split" => Some(5),
        b"title" => Some(6),
        b"mouse" => Some(7),
        b"fixed" => Some(8),
        b"style" => Some(9),
        b"anchor" => Some(10),
        b"bufpos" => Some(11),
        b"height" => Some(12),
        b"zindex" => Some(13),
        b"footer" => Some(14),
        b"border" => Some(15),
        b"external" => Some(16),
        b"relative" => Some(17),
        b"vertical" => Some(18),
        b"focusable" => Some(19),
        b"noautocmd" => Some(20),
        b"title_pos" => Some(21),
        b"footer_pos" => Some(22),
        b"_cmdline_offset" => Some(23),
        _ => None,
    }
}

pub fn key_dict_win_config_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictWinConfig>> {
    win_config_hash(key).map(|h| &WIN_CONFIG_TABLE[h])
}

pub static WIN_RESIZE_TABLE: [KeySetLink<KeyDictWinResize>; 2] = [
    KeySetLink {
        str: Some(c"anchor"),
        field: KeyField::String(
            |d: &KeyDictWinResize| &d.anchor,
            |d: &mut KeyDictWinResize| &mut d.anchor,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn win_resize_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"anchor" => Some(0),
        _ => None,
    }
}

pub fn key_dict_win_resize_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictWinResize>> {
    win_resize_hash(key).map(|h| &WIN_RESIZE_TABLE[h])
}

pub static WIN_TEXT_HEIGHT_TABLE: [KeySetLink<KeyDictWinTextHeight>; 6] = [
    KeySetLink {
        str: Some(c"end_row"),
        field: KeyField::Integer(
            |d: &KeyDictWinTextHeight| &d.end_row,
            |d: &mut KeyDictWinTextHeight| &mut d.end_row,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"end_vcol"),
        field: KeyField::Integer(
            |d: &KeyDictWinTextHeight| &d.end_vcol,
            |d: &mut KeyDictWinTextHeight| &mut d.end_vcol,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"start_row"),
        field: KeyField::Integer(
            |d: &KeyDictWinTextHeight| &d.start_row,
            |d: &mut KeyDictWinTextHeight| &mut d.start_row,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"max_height"),
        field: KeyField::Integer(
            |d: &KeyDictWinTextHeight| &d.max_height,
            |d: &mut KeyDictWinTextHeight| &mut d.max_height,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"start_vcol"),
        field: KeyField::Integer(
            |d: &KeyDictWinTextHeight| &d.start_vcol,
            |d: &mut KeyDictWinTextHeight| &mut d.start_vcol,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn win_text_height_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"end_row" => Some(0),
        b"end_vcol" => Some(1),
        b"start_row" => Some(2),
        b"max_height" => Some(3),
        b"start_vcol" => Some(4),
        _ => None,
    }
}

pub fn key_dict_win_text_height_get_field(
    key: &[u8],
) -> Option<&'static KeySetLink<KeyDictWinTextHeight>> {
    win_text_height_hash(key).map(|h| &WIN_TEXT_HEIGHT_TABLE[h])
}

pub static XDL_DIFF_TABLE: [KeySetLink<KeyDictXdlDiff>; 13] = [
    KeySetLink {
        str: Some(c"ctxlen"),
        field: KeyField::Integer(
            |d: &KeyDictXdlDiff| &d.ctxlen,
            |d: &mut KeyDictXdlDiff| &mut d.ctxlen,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 1,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"on_hunk"),
        field: KeyField::I32(
            |d: &KeyDictXdlDiff| &d.on_hunk,
            |d: &mut KeyDictXdlDiff| &mut d.on_hunk,
        ),
        key_type: ObjectType::ObjectTypeLuaRef as i32,
        opt_index: 2,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"algorithm"),
        field: KeyField::String(
            |d: &KeyDictXdlDiff| &d.algorithm,
            |d: &mut KeyDictXdlDiff| &mut d.algorithm,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 3,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"linematch"),
        field: KeyField::Object(
            |d: &KeyDictXdlDiff| &d.linematch,
            |d: &mut KeyDictXdlDiff| &mut d.linematch,
        ),
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: 4,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"result_type"),
        field: KeyField::String(
            |d: &KeyDictXdlDiff| &d.result_type,
            |d: &mut KeyDictXdlDiff| &mut d.result_type,
        ),
        key_type: ObjectType::ObjectTypeString as i32,
        opt_index: 5,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"interhunkctxlen"),
        field: KeyField::Integer(
            |d: &KeyDictXdlDiff| &d.interhunkctxlen,
            |d: &mut KeyDictXdlDiff| &mut d.interhunkctxlen,
        ),
        key_type: ObjectType::ObjectTypeInteger as i32,
        opt_index: 6,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"ignore_cr_at_eol"),
        field: KeyField::Boolean(
            |d: &KeyDictXdlDiff| &d.ignore_cr_at_eol,
            |d: &mut KeyDictXdlDiff| &mut d.ignore_cr_at_eol,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 7,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"indent_heuristic"),
        field: KeyField::Boolean(
            |d: &KeyDictXdlDiff| &d.indent_heuristic,
            |d: &mut KeyDictXdlDiff| &mut d.indent_heuristic,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 8,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"ignore_whitespace"),
        field: KeyField::Boolean(
            |d: &KeyDictXdlDiff| &d.ignore_whitespace,
            |d: &mut KeyDictXdlDiff| &mut d.ignore_whitespace,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 9,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"ignore_blank_lines"),
        field: KeyField::Boolean(
            |d: &KeyDictXdlDiff| &d.ignore_blank_lines,
            |d: &mut KeyDictXdlDiff| &mut d.ignore_blank_lines,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 10,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"ignore_whitespace_change"),
        field: KeyField::Boolean(
            |d: &KeyDictXdlDiff| &d.ignore_whitespace_change,
            |d: &mut KeyDictXdlDiff| &mut d.ignore_whitespace_change,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 11,
        is_hlgroup: false,
    },
    KeySetLink {
        str: Some(c"ignore_whitespace_change_at_eol"),
        field: KeyField::Boolean(
            |d: &KeyDictXdlDiff| &d.ignore_whitespace_change_at_eol,
            |d: &mut KeyDictXdlDiff| &mut d.ignore_whitespace_change_at_eol,
        ),
        key_type: ObjectType::ObjectTypeBoolean as i32,
        opt_index: 12,
        is_hlgroup: false,
    },
    KeySetLink {
        str: None,
        field: KeyField::None,
        key_type: ObjectType::ObjectTypeNil as i32,
        opt_index: -1,
        is_hlgroup: false,
    },
];

pub fn xdl_diff_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"ctxlen" => Some(0),
        b"on_hunk" => Some(1),
        b"algorithm" => Some(2),
        b"linematch" => Some(3),
        b"result_type" => Some(4),
        b"interhunkctxlen" => Some(5),
        b"ignore_cr_at_eol" => Some(6),
        b"indent_heuristic" => Some(7),
        b"ignore_whitespace" => Some(8),
        b"ignore_blank_lines" => Some(9),
        b"ignore_whitespace_change" => Some(10),
        b"ignore_whitespace_change_at_eol" => Some(11),
        _ => None,
    }
}

pub fn key_dict_xdl_diff_get_field(key: &[u8]) -> Option<&'static KeySetLink<KeyDictXdlDiff>> {
    xdl_diff_hash(key).map(|h| &XDL_DIFF_TABLE[h])
}

pub fn handle_nvim_get_autocmds(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_autocmds",
        c"API: vim -> nvim_get_autocmds",
    );
    let mut arg_1: KeyDictGetAutocmds = Default::default();
    if args.size > 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting at most 1 but got %zu",
            args.size
        ));
    }
    if args.size >= 1 {
        arg_1 = extract_keydict(args[0].clone(), Some(key_dict_get_autocmds_get_field), c"Wrong type for argument 1 when calling nvim_get_autocmds, expecting Dict(get_autocmds) *")?;
    }
    let rv = nvim_get_autocmds(&mut arg_1)?;
    Ok(array_obj(rv))
}

pub fn handle_nvim_create_autocmd(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_create_autocmd",
        c"API: vim -> nvim_create_autocmd",
    );
    let mut arg_2: KeyDictCreateAutocmd = Default::default();
    if args.size < 1 || args.size > 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 to 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Object = args[0].clone();
    if args.size >= 2 {
        arg_2 = extract_keydict(args[1].clone(), Some(key_dict_create_autocmd_get_field), c"Wrong type for argument 2 when calling nvim_create_autocmd, expecting Dict(create_autocmd) *")?;
    }
    let rv = nvim_create_autocmd(channel_id, arg_1, &mut arg_2)?;
    Ok(integer_obj(rv))
}

pub fn handle_nvim_del_autocmd(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_del_autocmd",
        c"API: vim -> nvim_del_autocmd",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_del_autocmd, expecting Integer",
    )?;
    nvim_del_autocmd(arg_1)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_clear_autocmds(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_clear_autocmds",
        c"API: vim -> nvim_clear_autocmds",
    );
    let mut arg_1: KeyDictClearAutocmds = Default::default();
    if args.size > 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting at most 1 but got %zu",
            args.size
        ));
    }
    if args.size >= 1 {
        arg_1 = extract_keydict(args[0].clone(), Some(key_dict_clear_autocmds_get_field), c"Wrong type for argument 1 when calling nvim_clear_autocmds, expecting Dict(clear_autocmds) *")?;
    }
    nvim_clear_autocmds(&mut arg_1)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_create_augroup(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_create_augroup",
        c"API: vim -> nvim_create_augroup",
    );
    let mut arg_2: KeyDictCreateAugroup = Default::default();
    if args.size < 1 || args.size > 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 to 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_create_augroup, expecting String",
    )?;
    if args.size >= 2 {
        arg_2 = extract_keydict(args[1].clone(), Some(key_dict_create_augroup_get_field), c"Wrong type for argument 2 when calling nvim_create_augroup, expecting Dict(create_augroup) *")?;
    }
    let rv = nvim_create_augroup(channel_id, arg_1, &mut arg_2)?;
    Ok(integer_obj(rv))
}

pub fn handle_nvim_del_augroup_by_id(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_del_augroup_by_id",
        c"API: vim -> nvim_del_augroup_by_id",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_del_augroup_by_id, expecting Integer",
    )?;
    nvim_del_augroup_by_id(arg_1)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_del_augroup_by_name(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_del_augroup_by_name",
        c"API: vim -> nvim_del_augroup_by_name",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_del_augroup_by_name, expecting String",
    )?;
    nvim_del_augroup_by_name(arg_1)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_exec_autocmds(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_exec_autocmds",
        c"API: vim -> nvim_exec_autocmds",
    );
    let mut arg_2: KeyDictExecAutocmds = Default::default();
    if args.size < 1 || args.size > 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 to 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Object = args[0].clone();
    if args.size >= 2 {
        arg_2 = extract_keydict(args[1].clone(), Some(key_dict_exec_autocmds_get_field), c"Wrong type for argument 2 when calling nvim_exec_autocmds, expecting Dict(exec_autocmds) *")?;
    }
    nvim_exec_autocmds(arg_1, &mut arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_buf_line_count(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_line_count",
        c"API: vim -> nvim_buf_line_count",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_line_count, expecting Buffer",
    )?;
    let rv = nvim_buf_line_count(arg_1)?;
    Ok(integer_obj(rv))
}

pub fn handle_nvim_buf_attach(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_attach",
        c"API: vim -> nvim_buf_attach",
    );
    let mut arg_3: KeyDictBufAttach = Default::default();
    if args.size < 2 || args.size > 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 to 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_attach, expecting Buffer",
    )?;
    let arg_2: Boolean = extract_boolean(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_attach, expecting Boolean",
    )?;
    if args.size >= 3 {
        arg_3 = extract_keydict(
            args[2].clone(),
            Some(key_dict_buf_attach_get_field),
            c"Wrong type for argument 3 when calling nvim_buf_attach, expecting Dict(buf_attach) *",
        )?;
    }
    let rv = nvim_buf_attach(channel_id, arg_1, arg_2, &mut arg_3)?;
    Ok(boolean_obj(rv))
}

pub fn handle_nvim_buf_detach(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_detach",
        c"API: vim -> nvim_buf_detach",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_detach, expecting Buffer",
    )?;
    let rv = nvim_buf_detach(channel_id, arg_1)?;
    Ok(boolean_obj(rv))
}

pub fn handle_nvim_buf_get_lines(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_get_lines",
        c"API: vim -> nvim_buf_get_lines",
    );
    if args.size != 4 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 4 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_get_lines, expecting Buffer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_get_lines, expecting Integer",
    )?;
    let arg_3: Integer = extract_integer(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_buf_get_lines, expecting Integer",
    )?;
    let arg_4: Boolean = extract_boolean(
        args[3].clone(),
        c"Wrong type for argument 4 when calling nvim_buf_get_lines, expecting Boolean",
    )?;
    let rv = nvim_buf_get_lines(channel_id, arg_1, arg_2, arg_3, arg_4, std::ptr::null_mut())?;
    Ok(array_obj(rv))
}

pub fn handle_nvim_buf_set_lines(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_set_lines",
        c"API: vim -> nvim_buf_set_lines",
    );
    if args.size != 5 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 5 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_set_lines, expecting Buffer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_set_lines, expecting Integer",
    )?;
    let arg_3: Integer = extract_integer(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_buf_set_lines, expecting Integer",
    )?;
    let arg_4: Boolean = extract_boolean(
        args[3].clone(),
        c"Wrong type for argument 4 when calling nvim_buf_set_lines, expecting Boolean",
    )?;
    let arg_5: Object = args[4].clone();
    if text_locked() {
        return Err(api_error_str(
            ErrorType::ErrorTypeException,
            get_text_locked_msg(),
        ));
    }
    nvim_buf_set_lines(channel_id, arg_1, arg_2, arg_3, arg_4, arg_5)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_buf_set_text(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_set_text",
        c"API: vim -> nvim_buf_set_text",
    );
    if args.size != 6 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 6 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_set_text, expecting Buffer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_set_text, expecting Integer",
    )?;
    let arg_3: Integer = extract_integer(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_buf_set_text, expecting Integer",
    )?;
    let arg_4: Integer = extract_integer(
        args[3].clone(),
        c"Wrong type for argument 4 when calling nvim_buf_set_text, expecting Integer",
    )?;
    let arg_5: Integer = extract_integer(
        args[4].clone(),
        c"Wrong type for argument 5 when calling nvim_buf_set_text, expecting Integer",
    )?;
    let arg_6: Object = args[5].clone();
    if text_locked() {
        return Err(api_error_str(
            ErrorType::ErrorTypeException,
            get_text_locked_msg(),
        ));
    }
    nvim_buf_set_text(channel_id, arg_1, arg_2, arg_3, arg_4, arg_5, arg_6)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_buf_get_text(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_get_text",
        c"API: vim -> nvim_buf_get_text",
    );
    let mut arg_6: KeyDictEmpty = Default::default();
    if args.size < 5 || args.size > 6 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 5 to 6 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_get_text, expecting Buffer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_get_text, expecting Integer",
    )?;
    let arg_3: Integer = extract_integer(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_buf_get_text, expecting Integer",
    )?;
    let arg_4: Integer = extract_integer(
        args[3].clone(),
        c"Wrong type for argument 4 when calling nvim_buf_get_text, expecting Integer",
    )?;
    let arg_5: Integer = extract_integer(
        args[4].clone(),
        c"Wrong type for argument 5 when calling nvim_buf_get_text, expecting Integer",
    )?;
    if args.size >= 6 {
        arg_6 = extract_keydict(
            args[5].clone(),
            Some(key_dict_empty_get_field),
            c"Wrong type for argument 6 when calling nvim_buf_get_text, expecting Dict(empty) *",
        )?;
    }
    let rv = nvim_buf_get_text(
        channel_id,
        arg_1,
        arg_2,
        arg_3,
        arg_4,
        arg_5,
        &mut arg_6,
        std::ptr::null_mut(),
    )?;
    Ok(array_obj(rv))
}

pub fn handle_nvim_buf_get_offset(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_get_offset",
        c"API: vim -> nvim_buf_get_offset",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_get_offset, expecting Buffer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_get_offset, expecting Integer",
    )?;
    let rv = nvim_buf_get_offset(arg_1, arg_2)?;
    Ok(integer_obj(rv))
}

pub fn handle_nvim_buf_get_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_get_var",
        c"API: vim -> nvim_buf_get_var",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_get_var, expecting Buffer",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_get_var, expecting String",
    )?;
    let rv = nvim_buf_get_var(arg_1, arg_2)?;
    Ok(rv)
}

pub fn handle_nvim_buf_get_changedtick(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_get_changedtick",
        c"API: vim -> nvim_buf_get_changedtick",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_get_changedtick, expecting Buffer",
    )?;
    let rv = nvim_buf_get_changedtick(arg_1)?;
    Ok(integer_obj(rv))
}

pub fn handle_nvim_buf_get_keymap(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_get_keymap",
        c"API: vim -> nvim_buf_get_keymap",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_get_keymap, expecting Buffer",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_get_keymap, expecting String",
    )?;
    let rv = nvim_buf_get_keymap(arg_1, arg_2)?;
    Ok(array_obj(rv))
}

pub fn handle_nvim_buf_set_keymap(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_set_keymap",
        c"API: vim -> nvim_buf_set_keymap",
    );
    let mut arg_5: KeyDictKeymap = Default::default();
    if args.size < 4 || args.size > 5 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 4 to 5 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_set_keymap, expecting Buffer",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_set_keymap, expecting String",
    )?;
    let arg_3: NvimString = extract_string(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_buf_set_keymap, expecting String",
    )?;
    let arg_4: NvimString = extract_string(
        args[3].clone(),
        c"Wrong type for argument 4 when calling nvim_buf_set_keymap, expecting String",
    )?;
    if args.size >= 5 {
        arg_5 = extract_keydict(
            args[4].clone(),
            Some(key_dict_keymap_get_field),
            c"Wrong type for argument 5 when calling nvim_buf_set_keymap, expecting Dict(keymap) *",
        )?;
    }
    nvim_buf_set_keymap(channel_id, arg_1, arg_2, arg_3, arg_4, &mut arg_5)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_buf_del_keymap(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_del_keymap",
        c"API: vim -> nvim_buf_del_keymap",
    );
    let mut arg_4: KeyDictKeymapDel = Default::default();
    if args.size < 3 || args.size > 4 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 to 4 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_del_keymap, expecting Buffer",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_del_keymap, expecting String",
    )?;
    let arg_3: NvimString = extract_string(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_buf_del_keymap, expecting String",
    )?;
    if args.size >= 4 {
        arg_4 = extract_keydict(args[3].clone(), Some(key_dict_keymap_del_get_field), c"Wrong type for argument 4 when calling nvim_buf_del_keymap, expecting Dict(keymap_del) *")?;
    }
    nvim_buf_del_keymap(channel_id, arg_1, arg_2, arg_3, &mut arg_4)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_buf_set_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_set_var",
        c"API: vim -> nvim_buf_set_var",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_set_var, expecting Buffer",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_set_var, expecting String",
    )?;
    let arg_3: Object = args[2].clone();
    nvim_buf_set_var(arg_1, arg_2, arg_3)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_buf_del_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_del_var",
        c"API: vim -> nvim_buf_del_var",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_del_var, expecting Buffer",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_del_var, expecting String",
    )?;
    nvim_buf_del_var(arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_buf_get_name(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_get_name",
        c"API: vim -> nvim_buf_get_name",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_get_name, expecting Buffer",
    )?;
    let rv = nvim_buf_get_name(arg_1)?;
    Ok(string_obj(rv))
}

pub fn handle_nvim_buf_set_name(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_set_name",
        c"API: vim -> nvim_buf_set_name",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_set_name, expecting Buffer",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_set_name, expecting String",
    )?;
    nvim_buf_set_name(arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_buf_is_loaded(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_is_loaded",
        c"API: vim -> nvim_buf_is_loaded",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_is_loaded, expecting Buffer",
    )?;
    let rv = nvim_buf_is_loaded(arg_1);
    Ok(boolean_obj(rv))
}

pub fn handle_nvim_buf_delete(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_delete",
        c"API: vim -> nvim_buf_delete",
    );
    let mut arg_2: KeyDictBufDelete = Default::default();
    if args.size < 1 || args.size > 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 to 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_delete, expecting Buffer",
    )?;
    if args.size >= 2 {
        arg_2 = extract_keydict(
            args[1].clone(),
            Some(key_dict_buf_delete_get_field),
            c"Wrong type for argument 2 when calling nvim_buf_delete, expecting Dict(buf_delete) *",
        )?;
    }
    if text_locked() {
        return Err(api_error_str(
            ErrorType::ErrorTypeException,
            get_text_locked_msg(),
        ));
    }
    nvim_buf_delete(arg_1, &mut arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_buf_is_valid(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_is_valid",
        c"API: vim -> nvim_buf_is_valid",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_is_valid, expecting Buffer",
    )?;
    let rv = nvim_buf_is_valid(arg_1);
    Ok(boolean_obj(rv))
}

pub fn handle_nvim_buf_del_mark(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_del_mark",
        c"API: vim -> nvim_buf_del_mark",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_del_mark, expecting Buffer",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_del_mark, expecting String",
    )?;
    let rv = nvim_buf_del_mark(arg_1, arg_2)?;
    Ok(boolean_obj(rv))
}

pub fn handle_nvim_buf_set_mark(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_set_mark",
        c"API: vim -> nvim_buf_set_mark",
    );
    let mut arg_5: KeyDictEmpty = Default::default();
    if args.size < 4 || args.size > 5 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 4 to 5 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_set_mark, expecting Buffer",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_set_mark, expecting String",
    )?;
    let arg_3: Integer = extract_integer(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_buf_set_mark, expecting Integer",
    )?;
    let arg_4: Integer = extract_integer(
        args[3].clone(),
        c"Wrong type for argument 4 when calling nvim_buf_set_mark, expecting Integer",
    )?;
    if args.size >= 5 {
        arg_5 = extract_keydict(
            args[4].clone(),
            Some(key_dict_empty_get_field),
            c"Wrong type for argument 5 when calling nvim_buf_set_mark, expecting Dict(empty) *",
        )?;
    }
    let rv = nvim_buf_set_mark(arg_1, arg_2, arg_3, arg_4, &mut arg_5)?;
    Ok(boolean_obj(rv))
}

pub fn handle_nvim_buf_get_mark(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_get_mark",
        c"API: vim -> nvim_buf_get_mark",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_get_mark, expecting Buffer",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_get_mark, expecting String",
    )?;
    let rv = nvim_buf_get_mark(arg_1, arg_2)?;
    Ok(array_obj(rv))
}

pub fn handle_nvim_buf_stats(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__buf_stats",
        c"API: vim -> nvim__buf_stats",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim__buf_stats, expecting Buffer",
    )?;
    let rv = nvim_buf_stats(arg_1)?;
    Ok(dict_obj(rv))
}

pub fn handle_nvim_parse_cmd(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_parse_cmd",
        c"API: vim -> nvim_parse_cmd",
    );
    let mut arg_2: KeyDictEmpty = Default::default();
    if args.size < 1 || args.size > 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 to 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_parse_cmd, expecting String",
    )?;
    if args.size >= 2 {
        arg_2 = extract_keydict(
            args[1].clone(),
            Some(key_dict_empty_get_field),
            c"Wrong type for argument 2 when calling nvim_parse_cmd, expecting Dict(empty) *",
        )?;
    }
    let rv = nvim_parse_cmd(arg_1, &mut arg_2)?;
    Ok(dict_obj(api_keydict_to_dict(
        &rv,
        &CMD_TABLE,
        CMD_TABLE.len(),
    )))
}

pub fn handle_nvim_cmd(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(channel_id, c"handle_nvim_cmd", c"API: vim -> nvim_cmd");
    let mut arg_2: KeyDictCmdOpts = Default::default();
    if args.size < 1 || args.size > 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 to 2 but got %zu",
            args.size
        ));
    }
    let mut arg_1: KeyDictCmd = extract_keydict(
        args[0].clone(),
        Some(key_dict_cmd_get_field),
        c"Wrong type for argument 1 when calling nvim_cmd, expecting Dict(cmd) *",
    )?;
    if args.size >= 2 {
        arg_2 = extract_keydict(
            args[1].clone(),
            Some(key_dict_cmd_opts_get_field),
            c"Wrong type for argument 2 when calling nvim_cmd, expecting Dict(cmd_opts) *",
        )?;
    }
    let rv = nvim_cmd(channel_id, &mut arg_1, &mut arg_2)?;
    Ok(string_obj(rv))
}

pub fn handle_nvim_create_user_command(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_create_user_command",
        c"API: vim -> nvim_create_user_command",
    );
    let mut arg_3: KeyDictUserCommand = Default::default();
    if args.size < 2 || args.size > 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 to 3 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_create_user_command, expecting String",
    )?;
    let arg_2: Object = args[1].clone();
    if args.size >= 3 {
        arg_3 = extract_keydict(args[2].clone(), Some(key_dict_user_command_get_field), c"Wrong type for argument 3 when calling nvim_create_user_command, expecting Dict(user_command) *")?;
    }
    nvim_create_user_command(channel_id, arg_1, arg_2, &mut arg_3)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_del_user_command(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_del_user_command",
        c"API: vim -> nvim_del_user_command",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_del_user_command, expecting String",
    )?;
    nvim_del_user_command(arg_1)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_buf_create_user_command(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_create_user_command",
        c"API: vim -> nvim_buf_create_user_command",
    );
    let mut arg_4: KeyDictUserCommand = Default::default();
    if args.size < 3 || args.size > 4 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 to 4 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_create_user_command, expecting Buffer",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_create_user_command, expecting String",
    )?;
    let arg_3: Object = args[2].clone();
    if args.size >= 4 {
        arg_4 = extract_keydict(args[3].clone(), Some(key_dict_user_command_get_field), c"Wrong type for argument 4 when calling nvim_buf_create_user_command, expecting Dict(user_command) *")?;
    }
    nvim_buf_create_user_command(channel_id, arg_1, arg_2, arg_3, &mut arg_4)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_buf_del_user_command(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_del_user_command",
        c"API: vim -> nvim_buf_del_user_command",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_del_user_command, expecting Buffer",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_del_user_command, expecting String",
    )?;
    nvim_buf_del_user_command(arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_get_commands(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_commands",
        c"API: vim -> nvim_get_commands",
    );
    let mut arg_1: KeyDictGetCommands = Default::default();
    if args.size > 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting at most 1 but got %zu",
            args.size
        ));
    }
    if args.size >= 1 {
        arg_1 = extract_keydict(args[0].clone(), Some(key_dict_get_commands_get_field), c"Wrong type for argument 1 when calling nvim_get_commands, expecting Dict(get_commands) *")?;
    }
    let rv = nvim_get_commands(&mut arg_1)?;
    Ok(dict_obj(rv))
}

pub fn handle_nvim_buf_get_commands(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_get_commands",
        c"API: vim -> nvim_buf_get_commands",
    );
    let mut arg_2: KeyDictGetCommands = Default::default();
    if args.size < 1 || args.size > 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 to 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_get_commands, expecting Buffer",
    )?;
    if args.size >= 2 {
        arg_2 = extract_keydict(args[1].clone(), Some(key_dict_get_commands_get_field), c"Wrong type for argument 2 when calling nvim_buf_get_commands, expecting Dict(get_commands) *")?;
    }
    let rv = nvim_buf_get_commands(arg_1, &mut arg_2)?;
    Ok(dict_obj(rv))
}

pub fn handle_nvim_exec(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(channel_id, c"handle_nvim_exec", c"API: vim -> nvim_exec");
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_exec, expecting String",
    )?;
    let arg_2: Boolean = extract_boolean(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_exec, expecting Boolean",
    )?;
    let rv = nvim_exec(channel_id, arg_1, arg_2)?;
    Ok(string_obj(rv))
}

pub fn handle_nvim_command_output(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_command_output",
        c"API: vim -> nvim_command_output",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_command_output, expecting String",
    )?;
    let rv = nvim_command_output(channel_id, arg_1)?;
    Ok(string_obj(rv))
}

pub fn handle_nvim_execute_lua(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_execute_lua",
        c"API: vim -> nvim_execute_lua",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_execute_lua, expecting String",
    )?;
    let arg_2: Array = extract_array(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_execute_lua, expecting Array",
    )?;
    let rv = nvim_execute_lua(arg_1, arg_2)?;
    Ok(rv)
}

pub fn handle_nvim_buf_get_number(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_get_number",
        c"API: vim -> nvim_buf_get_number",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_get_number, expecting Buffer",
    )?;
    let rv = nvim_buf_get_number(arg_1)?;
    Ok(integer_obj(rv))
}

pub fn handle_nvim_buf_clear_highlight(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_clear_highlight",
        c"API: vim -> nvim_buf_clear_highlight",
    );
    if args.size != 4 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 4 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_clear_highlight, expecting Buffer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_clear_highlight, expecting Integer",
    )?;
    let arg_3: Integer = extract_integer(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_buf_clear_highlight, expecting Integer",
    )?;
    let arg_4: Integer = extract_integer(
        args[3].clone(),
        c"Wrong type for argument 4 when calling nvim_buf_clear_highlight, expecting Integer",
    )?;
    nvim_buf_clear_highlight(arg_1, arg_2, arg_3, arg_4)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_buf_add_highlight(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_add_highlight",
        c"API: vim -> nvim_buf_add_highlight",
    );
    if args.size != 6 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 6 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_add_highlight, expecting Buffer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_add_highlight, expecting Integer",
    )?;
    let arg_3: NvimString = extract_string(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_buf_add_highlight, expecting String",
    )?;
    let arg_4: Integer = extract_integer(
        args[3].clone(),
        c"Wrong type for argument 4 when calling nvim_buf_add_highlight, expecting Integer",
    )?;
    let arg_5: Integer = extract_integer(
        args[4].clone(),
        c"Wrong type for argument 5 when calling nvim_buf_add_highlight, expecting Integer",
    )?;
    let arg_6: Integer = extract_integer(
        args[5].clone(),
        c"Wrong type for argument 6 when calling nvim_buf_add_highlight, expecting Integer",
    )?;
    let rv = nvim_buf_add_highlight(arg_1, arg_2, arg_3, arg_4, arg_5, arg_6)?;
    Ok(integer_obj(rv))
}

pub fn handle_nvim_buf_set_virtual_text(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_set_virtual_text",
        c"API: vim -> nvim_buf_set_virtual_text",
    );
    let mut arg_5: KeyDictEmpty = Default::default();
    if args.size < 4 || args.size > 5 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 4 to 5 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_set_virtual_text, expecting Buffer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_set_virtual_text, expecting Integer",
    )?;
    let arg_3: Integer = extract_integer(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_buf_set_virtual_text, expecting Integer",
    )?;
    let arg_4: Array = extract_array(
        args[3].clone(),
        c"Wrong type for argument 4 when calling nvim_buf_set_virtual_text, expecting Array",
    )?;
    if args.size >= 5 {
        arg_5 = extract_keydict(args[4].clone(), Some(key_dict_empty_get_field), c"Wrong type for argument 5 when calling nvim_buf_set_virtual_text, expecting Dict(empty) *")?;
    }
    let rv = nvim_buf_set_virtual_text(arg_1, arg_2, arg_3, arg_4, &mut arg_5)?;
    Ok(integer_obj(rv))
}

pub fn handle_nvim_get_hl_by_id(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_hl_by_id",
        c"API: vim -> nvim_get_hl_by_id",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_get_hl_by_id, expecting Integer",
    )?;
    let arg_2: Boolean = extract_boolean(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_get_hl_by_id, expecting Boolean",
    )?;
    let rv = nvim_get_hl_by_id(arg_1, arg_2)?;
    Ok(dict_obj(rv))
}

pub fn handle_nvim_get_hl_by_name(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_hl_by_name",
        c"API: vim -> nvim_get_hl_by_name",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_get_hl_by_name, expecting String",
    )?;
    let arg_2: Boolean = extract_boolean(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_get_hl_by_name, expecting Boolean",
    )?;
    let rv = nvim_get_hl_by_name(arg_1, arg_2)?;
    Ok(dict_obj(rv))
}

pub fn handle_buffer_insert(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_buffer_insert",
        c"API: vim -> buffer_insert",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling buffer_insert, expecting Buffer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling buffer_insert, expecting Integer",
    )?;
    let arg_3: Array = extract_array(
        args[2].clone(),
        c"Wrong type for argument 3 when calling buffer_insert, expecting ArrayOf(String)",
    )?;
    buffer_insert(arg_1, arg_2, arg_3)?;
    Ok(OBJECT_NIL)
}

pub fn handle_buffer_get_line(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_buffer_get_line",
        c"API: vim -> buffer_get_line",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling buffer_get_line, expecting Buffer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling buffer_get_line, expecting Integer",
    )?;
    let rv = buffer_get_line(arg_1, arg_2)?;
    Ok(string_obj(rv))
}

pub fn handle_buffer_set_line(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_buffer_set_line",
        c"API: vim -> buffer_set_line",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling buffer_set_line, expecting Buffer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling buffer_set_line, expecting Integer",
    )?;
    let arg_3: NvimString = extract_string(
        args[2].clone(),
        c"Wrong type for argument 3 when calling buffer_set_line, expecting String",
    )?;
    buffer_set_line(arg_1, arg_2, arg_3)?;
    Ok(OBJECT_NIL)
}

pub fn handle_buffer_del_line(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_buffer_del_line",
        c"API: vim -> buffer_del_line",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling buffer_del_line, expecting Buffer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling buffer_del_line, expecting Integer",
    )?;
    buffer_del_line(arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_buffer_get_line_slice(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_buffer_get_line_slice",
        c"API: vim -> buffer_get_line_slice",
    );
    if args.size != 5 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 5 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling buffer_get_line_slice, expecting Buffer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling buffer_get_line_slice, expecting Integer",
    )?;
    let arg_3: Integer = extract_integer(
        args[2].clone(),
        c"Wrong type for argument 3 when calling buffer_get_line_slice, expecting Integer",
    )?;
    let arg_4: Boolean = extract_boolean(
        args[3].clone(),
        c"Wrong type for argument 4 when calling buffer_get_line_slice, expecting Boolean",
    )?;
    let arg_5: Boolean = extract_boolean(
        args[4].clone(),
        c"Wrong type for argument 5 when calling buffer_get_line_slice, expecting Boolean",
    )?;
    let rv = buffer_get_line_slice(arg_1, arg_2, arg_3, arg_4, arg_5)?;
    Ok(array_obj(rv))
}

pub fn handle_buffer_set_line_slice(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_buffer_set_line_slice",
        c"API: vim -> buffer_set_line_slice",
    );
    if args.size != 6 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 6 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling buffer_set_line_slice, expecting Buffer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling buffer_set_line_slice, expecting Integer",
    )?;
    let arg_3: Integer = extract_integer(
        args[2].clone(),
        c"Wrong type for argument 3 when calling buffer_set_line_slice, expecting Integer",
    )?;
    let arg_4: Boolean = extract_boolean(
        args[3].clone(),
        c"Wrong type for argument 4 when calling buffer_set_line_slice, expecting Boolean",
    )?;
    let arg_5: Boolean = extract_boolean(
        args[4].clone(),
        c"Wrong type for argument 5 when calling buffer_set_line_slice, expecting Boolean",
    )?;
    let arg_6: Array = extract_array(
        args[5].clone(),
        c"Wrong type for argument 6 when calling buffer_set_line_slice, expecting ArrayOf(String)",
    )?;
    buffer_set_line_slice(arg_1, arg_2, arg_3, arg_4, arg_5, arg_6)?;
    Ok(OBJECT_NIL)
}

pub fn handle_buffer_set_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_buffer_set_var",
        c"API: vim -> buffer_set_var",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling buffer_set_var, expecting Buffer",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling buffer_set_var, expecting String",
    )?;
    let arg_3: Object = args[2].clone();
    let rv = buffer_set_var(arg_1, arg_2, arg_3)?;
    Ok(rv)
}

pub fn handle_buffer_del_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_buffer_del_var",
        c"API: vim -> buffer_del_var",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling buffer_del_var, expecting Buffer",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling buffer_del_var, expecting String",
    )?;
    let rv = buffer_del_var(arg_1, arg_2)?;
    Ok(rv)
}

pub fn handle_window_set_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_window_set_var",
        c"API: vim -> window_set_var",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling window_set_var, expecting Window",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling window_set_var, expecting String",
    )?;
    let arg_3: Object = args[2].clone();
    let rv = window_set_var(arg_1, arg_2, arg_3)?;
    Ok(rv)
}

pub fn handle_window_del_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_window_del_var",
        c"API: vim -> window_del_var",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling window_del_var, expecting Window",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling window_del_var, expecting String",
    )?;
    let rv = window_del_var(arg_1, arg_2)?;
    Ok(rv)
}

pub fn handle_tabpage_set_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_tabpage_set_var",
        c"API: vim -> tabpage_set_var",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Tabpage = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeTabpage,
        c"Wrong type for argument 1 when calling tabpage_set_var, expecting Tabpage",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling tabpage_set_var, expecting String",
    )?;
    let arg_3: Object = args[2].clone();
    let rv = tabpage_set_var(arg_1, arg_2, arg_3)?;
    Ok(rv)
}

pub fn handle_tabpage_del_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_tabpage_del_var",
        c"API: vim -> tabpage_del_var",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Tabpage = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeTabpage,
        c"Wrong type for argument 1 when calling tabpage_del_var, expecting Tabpage",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling tabpage_del_var, expecting String",
    )?;
    let rv = tabpage_del_var(arg_1, arg_2)?;
    Ok(rv)
}

pub fn handle_vim_set_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_vim_set_var",
        c"API: vim -> vim_set_var",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling vim_set_var, expecting String",
    )?;
    let arg_2: Object = args[1].clone();
    let rv = vim_set_var(arg_1, arg_2)?;
    Ok(rv)
}

pub fn handle_vim_del_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_vim_del_var",
        c"API: vim -> vim_del_var",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling vim_del_var, expecting String",
    )?;
    let rv = vim_del_var(arg_1)?;
    Ok(rv)
}

pub fn handle_nvim_get_option_info(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_option_info",
        c"API: vim -> nvim_get_option_info",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_get_option_info, expecting String",
    )?;
    let rv = nvim_get_option_info(arg_1)?;
    Ok(dict_obj(rv))
}

pub fn handle_nvim_set_option(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_set_option",
        c"API: vim -> nvim_set_option",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_set_option, expecting String",
    )?;
    let arg_2: Object = args[1].clone();
    nvim_set_option(channel_id, arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_get_option(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_option",
        c"API: vim -> nvim_get_option",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_get_option, expecting String",
    )?;
    let rv = nvim_get_option(arg_1)?;
    Ok(rv)
}

pub fn handle_nvim_buf_get_option(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_get_option",
        c"API: vim -> nvim_buf_get_option",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_get_option, expecting Buffer",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_get_option, expecting String",
    )?;
    let rv = nvim_buf_get_option(arg_1, arg_2)?;
    Ok(rv)
}

pub fn handle_nvim_buf_set_option(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_set_option",
        c"API: vim -> nvim_buf_set_option",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_set_option, expecting Buffer",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_set_option, expecting String",
    )?;
    let arg_3: Object = args[2].clone();
    nvim_buf_set_option(channel_id, arg_1, arg_2, arg_3)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_win_get_option(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_get_option",
        c"API: vim -> nvim_win_get_option",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_get_option, expecting Window",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_win_get_option, expecting String",
    )?;
    let rv = nvim_win_get_option(arg_1, arg_2)?;
    Ok(rv)
}

pub fn handle_nvim_win_set_option(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_set_option",
        c"API: vim -> nvim_win_set_option",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_set_option, expecting Window",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_win_set_option, expecting String",
    )?;
    let arg_3: Object = args[2].clone();
    nvim_win_set_option(channel_id, arg_1, arg_2, arg_3)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_call_atomic(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_call_atomic",
        c"API: vim -> nvim_call_atomic",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Array = extract_array(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_call_atomic, expecting Array",
    )?;
    let rv = nvim_call_atomic(channel_id, arg_1)?;
    Ok(array_obj(rv))
}

pub fn handle_nvim_subscribe(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_subscribe",
        c"API: vim -> nvim_subscribe",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_subscribe, expecting String",
    )?;
    nvim_subscribe(channel_id, arg_1);
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_unsubscribe(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_unsubscribe",
        c"API: vim -> nvim_unsubscribe",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_unsubscribe, expecting String",
    )?;
    nvim_unsubscribe(channel_id, arg_1);
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_out_write(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_out_write",
        c"API: vim -> nvim_out_write",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_out_write, expecting String",
    )?;
    nvim_out_write(arg_1);
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_err_write(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_err_write",
        c"API: vim -> nvim_err_write",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_err_write, expecting String",
    )?;
    nvim_err_write(arg_1);
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_err_writeln(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_err_writeln",
        c"API: vim -> nvim_err_writeln",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_err_writeln, expecting String",
    )?;
    nvim_err_writeln(arg_1);
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_notify(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_notify",
        c"API: vim -> nvim_notify",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_notify, expecting String",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_notify, expecting Integer",
    )?;
    let arg_3: Dict = extract_dict(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_notify, expecting Dict",
    )?;
    let rv = nvim_notify(arg_1, arg_2, arg_3)?;
    Ok(rv)
}

pub fn handle_nvim_win_set_height(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_set_height",
        c"API: vim -> nvim_win_set_height",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_set_height, expecting Window",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_win_set_height, expecting Integer",
    )?;
    nvim_win_set_height(arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_win_set_width(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_set_width",
        c"API: vim -> nvim_win_set_width",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_set_width, expecting Window",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_win_set_width, expecting Integer",
    )?;
    nvim_win_set_width(arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_error_event(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_error_event",
        c"API: vim -> nvim_error_event",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_error_event, expecting Integer",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_error_event, expecting String",
    )?;
    nvim_error_event(channel_id, arg_1, arg_2);
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_ui_term_event(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_ui_term_event",
        c"API: vim -> nvim_ui_term_event",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_ui_term_event, expecting String",
    )?;
    let arg_2: Object = args[1].clone();
    nvim_ui_term_event(channel_id, arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_create_namespace(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_create_namespace",
        c"API: vim -> nvim_create_namespace",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_create_namespace, expecting String",
    )?;
    let rv = nvim_create_namespace(arg_1);
    Ok(integer_obj(rv))
}

pub fn handle_nvim_get_namespaces(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_namespaces",
        c"API: vim -> nvim_get_namespaces",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    let rv = nvim_get_namespaces();
    Ok(dict_obj(rv))
}

pub fn handle_nvim_buf_get_extmark_by_id(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_get_extmark_by_id",
        c"API: vim -> nvim_buf_get_extmark_by_id",
    );
    let mut arg_4: KeyDictGetExtmark = Default::default();
    if args.size < 3 || args.size > 4 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 to 4 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_get_extmark_by_id, expecting Buffer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_get_extmark_by_id, expecting Integer",
    )?;
    let arg_3: Integer = extract_integer(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_buf_get_extmark_by_id, expecting Integer",
    )?;
    if args.size >= 4 {
        arg_4 = extract_keydict(args[3].clone(), Some(key_dict_get_extmark_get_field), c"Wrong type for argument 4 when calling nvim_buf_get_extmark_by_id, expecting Dict(get_extmark) *")?;
    }
    let rv = nvim_buf_get_extmark_by_id(arg_1, arg_2, arg_3, &mut arg_4)?;
    Ok(array_obj(rv))
}

pub fn handle_nvim_buf_get_extmarks(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_get_extmarks",
        c"API: vim -> nvim_buf_get_extmarks",
    );
    let mut arg_5: KeyDictGetExtmarks = Default::default();
    if args.size < 4 || args.size > 5 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 4 to 5 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_get_extmarks, expecting Buffer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_get_extmarks, expecting Integer",
    )?;
    let arg_3: Object = args[2].clone();
    let arg_4: Object = args[3].clone();
    if args.size >= 5 {
        arg_5 = extract_keydict(args[4].clone(), Some(key_dict_get_extmarks_get_field), c"Wrong type for argument 5 when calling nvim_buf_get_extmarks, expecting Dict(get_extmarks) *")?;
    }
    let rv = nvim_buf_get_extmarks(arg_1, arg_2, arg_3, arg_4, &mut arg_5)?;
    Ok(array_obj(rv))
}

pub fn handle_nvim_buf_set_extmark(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_set_extmark",
        c"API: vim -> nvim_buf_set_extmark",
    );
    let mut arg_5: KeyDictSetExtmark = Default::default();
    if args.size < 4 || args.size > 5 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 4 to 5 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_set_extmark, expecting Buffer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_set_extmark, expecting Integer",
    )?;
    let arg_3: Integer = extract_integer(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_buf_set_extmark, expecting Integer",
    )?;
    let arg_4: Integer = extract_integer(
        args[3].clone(),
        c"Wrong type for argument 4 when calling nvim_buf_set_extmark, expecting Integer",
    )?;
    if args.size >= 5 {
        arg_5 = extract_keydict(args[4].clone(), Some(key_dict_set_extmark_get_field), c"Wrong type for argument 5 when calling nvim_buf_set_extmark, expecting Dict(set_extmark) *")?;
    }
    let rv = nvim_buf_set_extmark(arg_1, arg_2, arg_3, arg_4, &mut arg_5)?;
    Ok(integer_obj(rv))
}

pub fn handle_nvim_buf_del_extmark(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_del_extmark",
        c"API: vim -> nvim_buf_del_extmark",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_del_extmark, expecting Buffer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_del_extmark, expecting Integer",
    )?;
    let arg_3: Integer = extract_integer(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_buf_del_extmark, expecting Integer",
    )?;
    let rv = nvim_buf_del_extmark(arg_1, arg_2, arg_3)?;
    Ok(boolean_obj(rv))
}

pub fn handle_nvim_buf_clear_namespace(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_buf_clear_namespace",
        c"API: vim -> nvim_buf_clear_namespace",
    );
    if args.size != 4 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 4 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_buf_clear_namespace, expecting Buffer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_buf_clear_namespace, expecting Integer",
    )?;
    let arg_3: Integer = extract_integer(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_buf_clear_namespace, expecting Integer",
    )?;
    let arg_4: Integer = extract_integer(
        args[3].clone(),
        c"Wrong type for argument 4 when calling nvim_buf_clear_namespace, expecting Integer",
    )?;
    nvim_buf_clear_namespace(arg_1, arg_2, arg_3, arg_4)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_buf_debug_extmarks(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__buf_debug_extmarks",
        c"API: vim -> nvim__buf_debug_extmarks",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim__buf_debug_extmarks, expecting Buffer",
    )?;
    let arg_2: Boolean = extract_boolean(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim__buf_debug_extmarks, expecting Boolean",
    )?;
    let arg_3: Boolean = extract_boolean(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim__buf_debug_extmarks, expecting Boolean",
    )?;
    let rv = nvim_buf_debug_extmarks(arg_1, arg_2, arg_3)?;
    Ok(string_obj(rv))
}

pub fn handle_nvim_ns_set(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__ns_set",
        c"API: vim -> nvim__ns_set",
    );
    let mut arg_2: KeyDictNsOpts = Default::default();
    if args.size < 1 || args.size > 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 to 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim__ns_set, expecting Integer",
    )?;
    if args.size >= 2 {
        arg_2 = extract_keydict(
            args[1].clone(),
            Some(key_dict_ns_opts_get_field),
            c"Wrong type for argument 2 when calling nvim__ns_set, expecting Dict(ns_opts) *",
        )?;
    }
    nvim_ns_set(arg_1, &mut arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_ns_get(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__ns_get",
        c"API: vim -> nvim__ns_get",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim__ns_get, expecting Integer",
    )?;
    let rv = nvim_ns_get(arg_1)?;
    Ok(dict_obj(api_keydict_to_dict(
        &rv,
        &NS_OPTS_TABLE,
        NS_OPTS_TABLE.len(),
    )))
}

pub fn handle_nvim_get_option_value(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_option_value",
        c"API: vim -> nvim_get_option_value",
    );
    let mut arg_2: KeyDictOption = Default::default();
    if args.size < 1 || args.size > 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 to 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_get_option_value, expecting String",
    )?;
    if args.size >= 2 {
        arg_2 = extract_keydict(args[1].clone(), Some(key_dict_option_get_field), c"Wrong type for argument 2 when calling nvim_get_option_value, expecting Dict(option) *")?;
    }
    let rv = nvim_get_option_value(arg_1, &mut arg_2)?;
    Ok(rv)
}

pub fn handle_nvim_set_option_value(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_set_option_value",
        c"API: vim -> nvim_set_option_value",
    );
    let mut arg_3: KeyDictOption = Default::default();
    if args.size < 2 || args.size > 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 to 3 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_set_option_value, expecting String",
    )?;
    let arg_2: Object = args[1].clone();
    if args.size >= 3 {
        arg_3 = extract_keydict(args[2].clone(), Some(key_dict_option_get_field), c"Wrong type for argument 3 when calling nvim_set_option_value, expecting Dict(option) *")?;
    }
    let rv = nvim_set_option_value(channel_id, arg_1, arg_2, &mut arg_3)?;
    Ok(rv)
}

pub fn handle_nvim_get_all_options_info(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_all_options_info",
        c"API: vim -> nvim_get_all_options_info",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    let rv = nvim_get_all_options_info()?;
    Ok(dict_obj(rv))
}

pub fn handle_nvim_get_option_info2(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_option_info2",
        c"API: vim -> nvim_get_option_info2",
    );
    let mut arg_2: KeyDictOption = Default::default();
    if args.size < 1 || args.size > 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 to 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_get_option_info2, expecting String",
    )?;
    if args.size >= 2 {
        arg_2 = extract_keydict(args[1].clone(), Some(key_dict_option_get_field), c"Wrong type for argument 2 when calling nvim_get_option_info2, expecting Dict(option) *")?;
    }
    let rv = nvim_get_option_info2(arg_1, &mut arg_2)?;
    Ok(dict_obj(rv))
}

pub fn handle_nvim_tabpage_list_wins(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_tabpage_list_wins",
        c"API: vim -> nvim_tabpage_list_wins",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Tabpage = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeTabpage,
        c"Wrong type for argument 1 when calling nvim_tabpage_list_wins, expecting Tabpage",
    )?;
    let rv = nvim_tabpage_list_wins(arg_1)?;
    Ok(array_obj(rv))
}

pub fn handle_nvim_tabpage_get_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_tabpage_get_var",
        c"API: vim -> nvim_tabpage_get_var",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Tabpage = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeTabpage,
        c"Wrong type for argument 1 when calling nvim_tabpage_get_var, expecting Tabpage",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_tabpage_get_var, expecting String",
    )?;
    let rv = nvim_tabpage_get_var(arg_1, arg_2)?;
    Ok(rv)
}

pub fn handle_nvim_tabpage_set_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_tabpage_set_var",
        c"API: vim -> nvim_tabpage_set_var",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Tabpage = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeTabpage,
        c"Wrong type for argument 1 when calling nvim_tabpage_set_var, expecting Tabpage",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_tabpage_set_var, expecting String",
    )?;
    let arg_3: Object = args[2].clone();
    nvim_tabpage_set_var(arg_1, arg_2, arg_3)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_tabpage_del_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_tabpage_del_var",
        c"API: vim -> nvim_tabpage_del_var",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Tabpage = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeTabpage,
        c"Wrong type for argument 1 when calling nvim_tabpage_del_var, expecting Tabpage",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_tabpage_del_var, expecting String",
    )?;
    nvim_tabpage_del_var(arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_tabpage_get_win(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_tabpage_get_win",
        c"API: vim -> nvim_tabpage_get_win",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Tabpage = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeTabpage,
        c"Wrong type for argument 1 when calling nvim_tabpage_get_win, expecting Tabpage",
    )?;
    let rv = nvim_tabpage_get_win(arg_1)?;
    Ok(window_obj(rv))
}

pub fn handle_nvim_tabpage_set_win(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_tabpage_set_win",
        c"API: vim -> nvim_tabpage_set_win",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Tabpage = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeTabpage,
        c"Wrong type for argument 1 when calling nvim_tabpage_set_win, expecting Tabpage",
    )?;
    let arg_2: Window = extract_handle(
        args[1].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 2 when calling nvim_tabpage_set_win, expecting Window",
    )?;
    nvim_tabpage_set_win(arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_tabpage_get_number(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_tabpage_get_number",
        c"API: vim -> nvim_tabpage_get_number",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Tabpage = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeTabpage,
        c"Wrong type for argument 1 when calling nvim_tabpage_get_number, expecting Tabpage",
    )?;
    let rv = nvim_tabpage_get_number(arg_1)?;
    Ok(integer_obj(rv))
}

pub fn handle_nvim_tabpage_is_valid(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_tabpage_is_valid",
        c"API: vim -> nvim_tabpage_is_valid",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Tabpage = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeTabpage,
        c"Wrong type for argument 1 when calling nvim_tabpage_is_valid, expecting Tabpage",
    )?;
    let rv = nvim_tabpage_is_valid(arg_1);
    Ok(boolean_obj(rv))
}

pub fn handle_nvim_open_tabpage(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_open_tabpage",
        c"API: vim -> nvim_open_tabpage",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_open_tabpage, expecting Buffer",
    )?;
    let arg_2: Boolean = extract_boolean(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_open_tabpage, expecting Boolean",
    )?;
    let mut arg_3: KeyDictTabpageConfig = extract_keydict(args[2].clone(), Some(key_dict_tabpage_config_get_field), c"Wrong type for argument 3 when calling nvim_open_tabpage, expecting Dict(tabpage_config) *")?;
    if text_locked() {
        return Err(api_error_str(
            ErrorType::ErrorTypeException,
            get_text_locked_msg(),
        ));
    }
    let rv = nvim_open_tabpage(arg_1, arg_2, &mut arg_3)?;
    Ok(tabpage_obj(rv))
}

pub fn handle_nvim_ui_attach(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_ui_attach",
        c"API: vim -> nvim_ui_attach",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_ui_attach, expecting Integer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_ui_attach, expecting Integer",
    )?;
    let arg_3: Dict = extract_dict(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_ui_attach, expecting Dict",
    )?;
    nvim_ui_attach(channel_id, arg_1, arg_2, arg_3)?;
    Ok(OBJECT_NIL)
}

pub fn handle_ui_attach(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(channel_id, c"handle_ui_attach", c"API: vim -> ui_attach");
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling ui_attach, expecting Integer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling ui_attach, expecting Integer",
    )?;
    let arg_3: Boolean = extract_boolean(
        args[2].clone(),
        c"Wrong type for argument 3 when calling ui_attach, expecting Boolean",
    )?;
    ui_attach(channel_id, arg_1, arg_2, arg_3)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_ui_set_focus(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_ui_set_focus",
        c"API: vim -> nvim_ui_set_focus",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Boolean = extract_boolean(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_ui_set_focus, expecting Boolean",
    )?;
    nvim_ui_set_focus(channel_id, arg_1)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_ui_detach(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_ui_detach",
        c"API: vim -> nvim_ui_detach",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    nvim_ui_detach(channel_id)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_ui_try_resize(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_ui_try_resize",
        c"API: vim -> nvim_ui_try_resize",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_ui_try_resize, expecting Integer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_ui_try_resize, expecting Integer",
    )?;
    nvim_ui_try_resize(channel_id, arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_ui_set_option(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_ui_set_option",
        c"API: vim -> nvim_ui_set_option",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_ui_set_option, expecting String",
    )?;
    let arg_2: Object = args[1].clone();
    nvim_ui_set_option(channel_id, arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_ui_try_resize_grid(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_ui_try_resize_grid",
        c"API: vim -> nvim_ui_try_resize_grid",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_ui_try_resize_grid, expecting Integer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_ui_try_resize_grid, expecting Integer",
    )?;
    let arg_3: Integer = extract_integer(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_ui_try_resize_grid, expecting Integer",
    )?;
    nvim_ui_try_resize_grid(channel_id, arg_1, arg_2, arg_3)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_ui_pum_set_height(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_ui_pum_set_height",
        c"API: vim -> nvim_ui_pum_set_height",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_ui_pum_set_height, expecting Integer",
    )?;
    nvim_ui_pum_set_height(channel_id, arg_1)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_ui_pum_set_bounds(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_ui_pum_set_bounds",
        c"API: vim -> nvim_ui_pum_set_bounds",
    );
    if args.size != 4 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 4 but got %zu",
            args.size
        ));
    }
    let arg_1: Float = extract_float(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_ui_pum_set_bounds, expecting Float",
    )?;
    let arg_2: Float = extract_float(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_ui_pum_set_bounds, expecting Float",
    )?;
    let arg_3: Float = extract_float(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_ui_pum_set_bounds, expecting Float",
    )?;
    let arg_4: Float = extract_float(
        args[3].clone(),
        c"Wrong type for argument 4 when calling nvim_ui_pum_set_bounds, expecting Float",
    )?;
    nvim_ui_pum_set_bounds(channel_id, arg_1, arg_2, arg_3, arg_4)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_ui_send(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_ui_send",
        c"API: vim -> nvim_ui_send",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_ui_send, expecting String",
    )?;
    nvim_ui_send(channel_id, arg_1)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_get_hl_id_by_name(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_hl_id_by_name",
        c"API: vim -> nvim_get_hl_id_by_name",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_get_hl_id_by_name, expecting String",
    )?;
    let rv = nvim_get_hl_id_by_name(arg_1)?;
    Ok(integer_obj(rv))
}

pub fn handle_nvim_get_hl(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_hl",
        c"API: vim -> nvim_get_hl",
    );
    let mut arg_2: KeyDictGetHighlight = Default::default();
    if args.size < 1 || args.size > 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 to 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_get_hl, expecting Integer",
    )?;
    if args.size >= 2 {
        arg_2 = extract_keydict(
            args[1].clone(),
            Some(key_dict_get_highlight_get_field),
            c"Wrong type for argument 2 when calling nvim_get_hl, expecting Dict(get_highlight) *",
        )?;
    }
    let rv = nvim_get_hl(arg_1, &mut arg_2)?;
    Ok(dict_obj(rv))
}

pub fn handle_nvim_set_hl(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_set_hl",
        c"API: vim -> nvim_set_hl",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_set_hl, expecting Integer",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_set_hl, expecting String",
    )?;
    let mut arg_3: KeyDictHighlight = extract_keydict(
        args[2].clone(),
        Some(key_dict_highlight_get_field),
        c"Wrong type for argument 3 when calling nvim_set_hl, expecting Dict(highlight) *",
    )?;
    nvim_set_hl(channel_id, arg_1, arg_2, &mut arg_3)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_get_hl_ns(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_hl_ns",
        c"API: vim -> nvim_get_hl_ns",
    );
    let mut arg_1: KeyDictGetNs = Default::default();
    if args.size > 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting at most 1 but got %zu",
            args.size
        ));
    }
    if args.size >= 1 {
        arg_1 = extract_keydict(
            args[0].clone(),
            Some(key_dict_get_ns_get_field),
            c"Wrong type for argument 1 when calling nvim_get_hl_ns, expecting Dict(get_ns) *",
        )?;
    }
    let rv = nvim_get_hl_ns(&mut arg_1)?;
    Ok(integer_obj(rv))
}

pub fn handle_nvim_set_hl_ns(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_set_hl_ns",
        c"API: vim -> nvim_set_hl_ns",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_set_hl_ns, expecting Integer",
    )?;
    nvim_set_hl_ns(arg_1)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_set_hl_ns_fast(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_set_hl_ns_fast",
        c"API: vim -> nvim_set_hl_ns_fast",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_set_hl_ns_fast, expecting Integer",
    )?;
    nvim_set_hl_ns_fast(arg_1)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_feedkeys(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_feedkeys",
        c"API: vim -> nvim_feedkeys",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_feedkeys, expecting String",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_feedkeys, expecting String",
    )?;
    let arg_3: Boolean = extract_boolean(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_feedkeys, expecting Boolean",
    )?;
    nvim_feedkeys(arg_1, arg_2, arg_3);
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_input(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(channel_id, c"handle_nvim_input", c"API: vim -> nvim_input");
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_input, expecting String",
    )?;
    let rv = nvim_input(channel_id, arg_1);
    Ok(integer_obj(rv))
}

pub fn handle_nvim_input_mouse(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_input_mouse",
        c"API: vim -> nvim_input_mouse",
    );
    if args.size != 6 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 6 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_input_mouse, expecting String",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_input_mouse, expecting String",
    )?;
    let arg_3: NvimString = extract_string(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_input_mouse, expecting String",
    )?;
    let arg_4: Integer = extract_integer(
        args[3].clone(),
        c"Wrong type for argument 4 when calling nvim_input_mouse, expecting Integer",
    )?;
    let arg_5: Integer = extract_integer(
        args[4].clone(),
        c"Wrong type for argument 5 when calling nvim_input_mouse, expecting Integer",
    )?;
    let arg_6: Integer = extract_integer(
        args[5].clone(),
        c"Wrong type for argument 6 when calling nvim_input_mouse, expecting Integer",
    )?;
    nvim_input_mouse(arg_1, arg_2, arg_3, arg_4, arg_5, arg_6)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_replace_termcodes(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_replace_termcodes",
        c"API: vim -> nvim_replace_termcodes",
    );
    if args.size != 4 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 4 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_replace_termcodes, expecting String",
    )?;
    let arg_2: Boolean = extract_boolean(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_replace_termcodes, expecting Boolean",
    )?;
    let arg_3: Boolean = extract_boolean(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_replace_termcodes, expecting Boolean",
    )?;
    let arg_4: Boolean = extract_boolean(
        args[3].clone(),
        c"Wrong type for argument 4 when calling nvim_replace_termcodes, expecting Boolean",
    )?;
    let rv = nvim_replace_termcodes(arg_1, arg_2, arg_3, arg_4);
    Ok(string_obj(rv))
}

pub fn handle_nvim_exec_lua(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_exec_lua",
        c"API: vim -> nvim_exec_lua",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_exec_lua, expecting String",
    )?;
    let arg_2: Array = extract_array(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_exec_lua, expecting Array",
    )?;
    let rv = nvim_exec_lua(arg_1, arg_2)?;
    Ok(rv)
}

pub fn handle_nvim_exec_lua_fast(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__exec_lua_fast",
        c"API: vim -> nvim__exec_lua_fast",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim__exec_lua_fast, expecting String",
    )?;
    let arg_2: Array = extract_array(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim__exec_lua_fast, expecting Array",
    )?;
    let rv = nvim_exec_lua_fast(arg_1, arg_2)?;
    Ok(rv)
}

pub fn handle_nvim_strwidth(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_strwidth",
        c"API: vim -> nvim_strwidth",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_strwidth, expecting String",
    )?;
    let rv = nvim_strwidth(arg_1)?;
    Ok(integer_obj(rv))
}

pub fn handle_nvim_list_runtime_paths(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_list_runtime_paths",
        c"API: vim -> nvim_list_runtime_paths",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    let rv = nvim_list_runtime_paths()?;
    Ok(array_obj(rv))
}

pub fn handle_nvim_runtime_inspect(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__runtime_inspect",
        c"API: vim -> nvim__runtime_inspect",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    let rv = nvim_runtime_inspect();
    Ok(array_obj(rv))
}

pub fn handle_nvim_get_runtime_file(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_runtime_file",
        c"API: vim -> nvim_get_runtime_file",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_get_runtime_file, expecting String",
    )?;
    let arg_2: Boolean = extract_boolean(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_get_runtime_file, expecting Boolean",
    )?;
    let rv = nvim_get_runtime_file(arg_1, arg_2)?;
    Ok(array_obj(rv))
}

pub fn handle_nvim_get_lib_dir(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__get_lib_dir",
        c"API: vim -> nvim__get_lib_dir",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    let rv = nvim_get_lib_dir();
    Ok(string_obj(rv))
}

pub fn handle_nvim_get_runtime(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__get_runtime",
        c"API: vim -> nvim__get_runtime",
    );
    let mut arg_3: KeyDictRuntime = Default::default();
    if args.size < 2 || args.size > 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 to 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Array = extract_array(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim__get_runtime, expecting ArrayOf(String)",
    )?;
    let arg_2: Boolean = extract_boolean(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim__get_runtime, expecting Boolean",
    )?;
    if args.size >= 3 {
        arg_3 = extract_keydict(
            args[2].clone(),
            Some(key_dict_runtime_get_field),
            c"Wrong type for argument 3 when calling nvim__get_runtime, expecting Dict(runtime) *",
        )?;
    }
    let rv = nvim_get_runtime(arg_1, arg_2, &mut arg_3)?;
    Ok(array_obj(rv))
}

pub fn handle_nvim_set_current_dir(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_set_current_dir",
        c"API: vim -> nvim_set_current_dir",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_set_current_dir, expecting String",
    )?;
    nvim_set_current_dir(arg_1)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_get_current_line(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_current_line",
        c"API: vim -> nvim_get_current_line",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    let rv = nvim_get_current_line()?;
    Ok(string_obj(rv))
}

pub fn handle_nvim_set_current_line(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_set_current_line",
        c"API: vim -> nvim_set_current_line",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_set_current_line, expecting String",
    )?;
    if text_locked() {
        return Err(api_error_str(
            ErrorType::ErrorTypeException,
            get_text_locked_msg(),
        ));
    }
    nvim_set_current_line(arg_1)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_del_current_line(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_del_current_line",
        c"API: vim -> nvim_del_current_line",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    if text_locked() {
        return Err(api_error_str(
            ErrorType::ErrorTypeException,
            get_text_locked_msg(),
        ));
    }
    nvim_del_current_line()?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_get_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_var",
        c"API: vim -> nvim_get_var",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_get_var, expecting String",
    )?;
    let rv = nvim_get_var(arg_1)?;
    Ok(rv)
}

pub fn handle_nvim_set_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_set_var",
        c"API: vim -> nvim_set_var",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_set_var, expecting String",
    )?;
    let arg_2: Object = args[1].clone();
    nvim_set_var(arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_del_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_del_var",
        c"API: vim -> nvim_del_var",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_del_var, expecting String",
    )?;
    nvim_del_var(arg_1)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_get_vvar(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_vvar",
        c"API: vim -> nvim_get_vvar",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_get_vvar, expecting String",
    )?;
    let rv = nvim_get_vvar(arg_1)?;
    Ok(rv)
}

pub fn handle_nvim_set_vvar(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_set_vvar",
        c"API: vim -> nvim_set_vvar",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_set_vvar, expecting String",
    )?;
    let arg_2: Object = args[1].clone();
    nvim_set_vvar(arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_echo(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(channel_id, c"handle_nvim_echo", c"API: vim -> nvim_echo");
    let mut arg_3: KeyDictEchoOpts = Default::default();
    if args.size < 2 || args.size > 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 to 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Array = extract_array(args[0].clone(), c"Wrong type for argument 1 when calling nvim_echo, expecting ArrayOf(Tuple(String, *HLGroupID))")?;
    let arg_2: Boolean = extract_boolean(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_echo, expecting Boolean",
    )?;
    if args.size >= 3 {
        arg_3 = extract_keydict(
            args[2].clone(),
            Some(key_dict_echo_opts_get_field),
            c"Wrong type for argument 3 when calling nvim_echo, expecting Dict(echo_opts) *",
        )?;
    }
    let rv = nvim_echo(arg_1, arg_2, &mut arg_3)?;
    Ok(rv)
}

pub fn handle_nvim_list_bufs(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_list_bufs",
        c"API: vim -> nvim_list_bufs",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    let rv = nvim_list_bufs();
    Ok(array_obj(rv))
}

pub fn handle_nvim_get_current_buf(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_current_buf",
        c"API: vim -> nvim_get_current_buf",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    let rv = nvim_get_current_buf();
    Ok(buffer_obj(rv))
}

pub fn handle_nvim_set_current_buf(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_set_current_buf",
        c"API: vim -> nvim_set_current_buf",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_set_current_buf, expecting Buffer",
    )?;
    if text_locked() {
        return Err(api_error_str(
            ErrorType::ErrorTypeException,
            get_text_locked_msg(),
        ));
    }
    nvim_set_current_buf(arg_1)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_list_wins(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_list_wins",
        c"API: vim -> nvim_list_wins",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    let rv = nvim_list_wins();
    Ok(array_obj(rv))
}

pub fn handle_nvim_get_current_win(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_current_win",
        c"API: vim -> nvim_get_current_win",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    let rv = nvim_get_current_win();
    Ok(window_obj(rv))
}

pub fn handle_nvim_set_current_win(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_set_current_win",
        c"API: vim -> nvim_set_current_win",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_set_current_win, expecting Window",
    )?;
    if text_locked() {
        return Err(api_error_str(
            ErrorType::ErrorTypeException,
            get_text_locked_msg(),
        ));
    }
    nvim_set_current_win(arg_1)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_create_buf(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_create_buf",
        c"API: vim -> nvim_create_buf",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Boolean = extract_boolean(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_create_buf, expecting Boolean",
    )?;
    let arg_2: Boolean = extract_boolean(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_create_buf, expecting Boolean",
    )?;
    let rv = nvim_create_buf(arg_1, arg_2)?;
    Ok(buffer_obj(rv))
}

pub fn handle_nvim_open_term(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_open_term",
        c"API: vim -> nvim_open_term",
    );
    let mut arg_2: KeyDictOpenTerm = Default::default();
    if args.size < 1 || args.size > 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 to 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_open_term, expecting Buffer",
    )?;
    if args.size >= 2 {
        arg_2 = extract_keydict(
            args[1].clone(),
            Some(key_dict_open_term_get_field),
            c"Wrong type for argument 2 when calling nvim_open_term, expecting Dict(open_term) *",
        )?;
    }
    if text_locked() {
        return Err(api_error_str(
            ErrorType::ErrorTypeException,
            get_text_locked_msg(),
        ));
    }
    let rv = nvim_open_term(arg_1, &mut arg_2)?;
    Ok(integer_obj(rv))
}

pub fn handle_nvim_chan_send(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_chan_send",
        c"API: vim -> nvim_chan_send",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_chan_send, expecting Integer",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_chan_send, expecting String",
    )?;
    nvim_chan_send(arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_list_tabpages(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_list_tabpages",
        c"API: vim -> nvim_list_tabpages",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    let rv = nvim_list_tabpages();
    Ok(array_obj(rv))
}

pub fn handle_nvim_get_current_tabpage(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_current_tabpage",
        c"API: vim -> nvim_get_current_tabpage",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    let rv = nvim_get_current_tabpage();
    Ok(tabpage_obj(rv))
}

pub fn handle_nvim_set_current_tabpage(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_set_current_tabpage",
        c"API: vim -> nvim_set_current_tabpage",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Tabpage = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeTabpage,
        c"Wrong type for argument 1 when calling nvim_set_current_tabpage, expecting Tabpage",
    )?;
    if text_locked() {
        return Err(api_error_str(
            ErrorType::ErrorTypeException,
            get_text_locked_msg(),
        ));
    }
    nvim_set_current_tabpage(arg_1)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_paste(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(channel_id, c"handle_nvim_paste", c"API: vim -> nvim_paste");
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_paste, expecting String",
    )?;
    let arg_2: Boolean = extract_boolean(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_paste, expecting Boolean",
    )?;
    let arg_3: Integer = extract_integer(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_paste, expecting Integer",
    )?;
    if text_locked() {
        return Err(api_error_str(
            ErrorType::ErrorTypeException,
            get_text_locked_msg(),
        ));
    }
    let rv = nvim_paste(channel_id, arg_1, arg_2, arg_3)?;
    Ok(boolean_obj(rv))
}

pub fn handle_nvim_put(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(channel_id, c"handle_nvim_put", c"API: vim -> nvim_put");
    if args.size != 4 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 4 but got %zu",
            args.size
        ));
    }
    let arg_1: Object = args[0].clone();
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_put, expecting String",
    )?;
    let arg_3: Boolean = extract_boolean(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_put, expecting Boolean",
    )?;
    let arg_4: Boolean = extract_boolean(
        args[3].clone(),
        c"Wrong type for argument 4 when calling nvim_put, expecting Boolean",
    )?;
    if text_locked() {
        return Err(api_error_str(
            ErrorType::ErrorTypeException,
            get_text_locked_msg(),
        ));
    }
    nvim_put(arg_1, arg_2, arg_3, arg_4)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_get_color_by_name(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_color_by_name",
        c"API: vim -> nvim_get_color_by_name",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_get_color_by_name, expecting String",
    )?;
    let rv = nvim_get_color_by_name(arg_1);
    Ok(integer_obj(rv))
}

pub fn handle_nvim_get_color_map(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_color_map",
        c"API: vim -> nvim_get_color_map",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    let rv = nvim_get_color_map();
    Ok(dict_obj(rv))
}

pub fn handle_nvim_get_context(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_context",
        c"API: vim -> nvim_get_context",
    );
    let mut arg_1: KeyDictContext = Default::default();
    if args.size > 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting at most 1 but got %zu",
            args.size
        ));
    }
    if args.size >= 1 {
        arg_1 = extract_keydict(
            args[0].clone(),
            Some(key_dict_context_get_field),
            c"Wrong type for argument 1 when calling nvim_get_context, expecting Dict(context) *",
        )?;
    }
    let rv = nvim_get_context(&mut arg_1)?;
    Ok(dict_obj(rv))
}

pub fn handle_nvim_load_context(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_load_context",
        c"API: vim -> nvim_load_context",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Dict = extract_dict(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_load_context, expecting Dict",
    )?;
    let rv = nvim_load_context(arg_1)?;
    Ok(rv)
}

pub fn handle_nvim_get_mode(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_mode",
        c"API: vim -> nvim_get_mode",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    let rv = nvim_get_mode();
    Ok(dict_obj(rv))
}

pub fn handle_nvim_get_keymap(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_keymap",
        c"API: vim -> nvim_get_keymap",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_get_keymap, expecting String",
    )?;
    let rv = nvim_get_keymap(arg_1);
    Ok(array_obj(rv))
}

pub fn handle_nvim_set_keymap(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_set_keymap",
        c"API: vim -> nvim_set_keymap",
    );
    let mut arg_4: KeyDictKeymap = Default::default();
    if args.size < 3 || args.size > 4 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 to 4 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_set_keymap, expecting String",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_set_keymap, expecting String",
    )?;
    let arg_3: NvimString = extract_string(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_set_keymap, expecting String",
    )?;
    if args.size >= 4 {
        arg_4 = extract_keydict(
            args[3].clone(),
            Some(key_dict_keymap_get_field),
            c"Wrong type for argument 4 when calling nvim_set_keymap, expecting Dict(keymap) *",
        )?;
    }
    nvim_set_keymap(channel_id, arg_1, arg_2, arg_3, &mut arg_4)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_del_keymap(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_del_keymap",
        c"API: vim -> nvim_del_keymap",
    );
    let mut arg_3: KeyDictKeymapDel = Default::default();
    if args.size < 2 || args.size > 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 to 3 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_del_keymap, expecting String",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_del_keymap, expecting String",
    )?;
    if args.size >= 3 {
        arg_3 = extract_keydict(
            args[2].clone(),
            Some(key_dict_keymap_del_get_field),
            c"Wrong type for argument 3 when calling nvim_del_keymap, expecting Dict(keymap_del) *",
        )?;
    }
    nvim_del_keymap(channel_id, arg_1, arg_2, &mut arg_3)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_get_api_info(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_api_info",
        c"API: vim -> nvim_get_api_info",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    let rv = nvim_get_api_info(channel_id);
    Ok(array_obj(rv))
}

pub fn handle_nvim_set_client_info(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_set_client_info",
        c"API: vim -> nvim_set_client_info",
    );
    if args.size != 5 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 5 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_set_client_info, expecting String",
    )?;
    let arg_2: Dict = extract_dict(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_set_client_info, expecting Dict",
    )?;
    let arg_3: NvimString = extract_string(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_set_client_info, expecting String",
    )?;
    let arg_4: Dict = extract_dict(
        args[3].clone(),
        c"Wrong type for argument 4 when calling nvim_set_client_info, expecting Dict",
    )?;
    let arg_5: Dict = extract_dict(
        args[4].clone(),
        c"Wrong type for argument 5 when calling nvim_set_client_info, expecting Dict",
    )?;
    nvim_set_client_info(channel_id, arg_1, arg_2, arg_3, arg_4, arg_5)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_chan_set(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_chan_set",
        c"API: vim -> nvim_chan_set",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_chan_set, expecting Integer",
    )?;
    let mut arg_2: KeyDictChanSet = extract_keydict(
        args[1].clone(),
        Some(key_dict_chan_set_get_field),
        c"Wrong type for argument 2 when calling nvim_chan_set, expecting Dict(chan_set) *",
    )?;
    nvim_chan_set(channel_id, arg_1, &mut arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_cmdwin_set(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__cmdwin_set",
        c"API: vim -> nvim__cmdwin_set",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim__cmdwin_set, expecting String",
    )?;
    let arg_2: Buffer = extract_handle(
        args[1].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 2 when calling nvim__cmdwin_set, expecting Buffer",
    )?;
    nvim_cmdwin_set(arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_get_chan_info(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_chan_info",
        c"API: vim -> nvim_get_chan_info",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_get_chan_info, expecting Integer",
    )?;
    let rv = nvim_get_chan_info(channel_id, arg_1)?;
    Ok(dict_obj(rv))
}

pub fn handle_nvim_list_chans(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_list_chans",
        c"API: vim -> nvim_list_chans",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    let rv = nvim_list_chans();
    Ok(array_obj(rv))
}

pub fn handle_nvim_id(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(channel_id, c"handle_nvim__id", c"API: vim -> nvim__id");
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Object = args[0].clone();
    let rv = nvim_id(arg_1);
    Ok(rv)
}

pub fn handle_nvim_id_array(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__id_array",
        c"API: vim -> nvim__id_array",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Array = extract_array(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim__id_array, expecting Array",
    )?;
    let rv = nvim_id_array(arg_1);
    Ok(array_obj(rv))
}

pub fn handle_nvim_id_dict(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__id_dict",
        c"API: vim -> nvim__id_dict",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Dict = extract_dict(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim__id_dict, expecting Dict",
    )?;
    let rv = nvim_id_dict(arg_1);
    Ok(dict_obj(rv))
}

pub fn handle_nvim_id_float(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__id_float",
        c"API: vim -> nvim__id_float",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Float = extract_float(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim__id_float, expecting Float",
    )?;
    let rv = nvim__id_float(arg_1);
    Ok(float_obj(rv))
}

pub fn handle_nvim_stats(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__stats",
        c"API: vim -> nvim__stats",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    let rv = nvim_stats();
    Ok(dict_obj(rv))
}

pub fn handle_nvim_list_uis(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_list_uis",
        c"API: vim -> nvim_list_uis",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    let rv = nvim_list_uis();
    Ok(array_obj(rv))
}

pub fn handle_nvim_get_proc_children(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_proc_children",
        c"API: vim -> nvim_get_proc_children",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_get_proc_children, expecting Integer",
    )?;
    let rv = nvim_get_proc_children(arg_1)?;
    Ok(array_obj(rv))
}

pub fn handle_nvim_get_proc(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_proc",
        c"API: vim -> nvim_get_proc",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_get_proc, expecting Integer",
    )?;
    let rv = nvim_get_proc(arg_1)?;
    Ok(rv)
}

pub fn handle_nvim_select_popupmenu_item(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_select_popupmenu_item",
        c"API: vim -> nvim_select_popupmenu_item",
    );
    let mut arg_4: KeyDictEmpty = Default::default();
    if args.size < 3 || args.size > 4 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 to 4 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_select_popupmenu_item, expecting Integer",
    )?;
    let arg_2: Boolean = extract_boolean(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_select_popupmenu_item, expecting Boolean",
    )?;
    let arg_3: Boolean = extract_boolean(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_select_popupmenu_item, expecting Boolean",
    )?;
    if args.size >= 4 {
        arg_4 = extract_keydict(args[3].clone(), Some(key_dict_empty_get_field), c"Wrong type for argument 4 when calling nvim_select_popupmenu_item, expecting Dict(empty) *")?;
    }
    nvim_select_popupmenu_item(arg_1, arg_2, arg_3, &mut arg_4)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_inspect_cell(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__inspect_cell",
        c"API: vim -> nvim__inspect_cell",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim__inspect_cell, expecting Integer",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim__inspect_cell, expecting Integer",
    )?;
    let arg_3: Integer = extract_integer(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim__inspect_cell, expecting Integer",
    )?;
    let rv = nvim_inspect_cell(arg_1, arg_2, arg_3)?;
    Ok(array_obj(rv))
}

pub fn handle_nvim_screenshot(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__screenshot",
        c"API: vim -> nvim__screenshot",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim__screenshot, expecting String",
    )?;
    nvim_screenshot(arg_1);
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_invalidate_glyph_cache(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__invalidate_glyph_cache",
        c"API: vim -> nvim__invalidate_glyph_cache",
    );
    if args.size != 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 0 but got %zu",
            args.size
        ));
    }
    nvim_invalidate_glyph_cache();
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_unpack(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__unpack",
        c"API: vim -> nvim__unpack",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim__unpack, expecting String",
    )?;
    let rv = nvim_unpack(arg_1)?;
    Ok(rv)
}

pub fn handle_nvim_del_mark(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_del_mark",
        c"API: vim -> nvim_del_mark",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_del_mark, expecting String",
    )?;
    let rv = nvim_del_mark(arg_1)?;
    Ok(boolean_obj(rv))
}

pub fn handle_nvim_get_mark(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_get_mark",
        c"API: vim -> nvim_get_mark",
    );
    let mut arg_2: KeyDictEmpty = Default::default();
    if args.size < 1 || args.size > 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 to 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_get_mark, expecting String",
    )?;
    if args.size >= 2 {
        arg_2 = extract_keydict(
            args[1].clone(),
            Some(key_dict_empty_get_field),
            c"Wrong type for argument 2 when calling nvim_get_mark, expecting Dict(empty) *",
        )?;
    }
    let rv = nvim_get_mark(arg_1, &mut arg_2)?;
    Ok(array_obj(rv))
}

pub fn handle_nvim_eval_statusline(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_eval_statusline",
        c"API: vim -> nvim_eval_statusline",
    );
    let mut arg_2: KeyDictEvalStatusline = Default::default();
    if args.size < 1 || args.size > 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 to 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_eval_statusline, expecting String",
    )?;
    if args.size >= 2 {
        arg_2 = extract_keydict(args[1].clone(), Some(key_dict_eval_statusline_get_field), c"Wrong type for argument 2 when calling nvim_eval_statusline, expecting Dict(eval_statusline) *")?;
    }
    let rv = nvim_eval_statusline(arg_1, &mut arg_2)?;
    Ok(dict_obj(rv))
}

pub fn handle_nvim_complete_set(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__complete_set",
        c"API: vim -> nvim__complete_set",
    );
    let mut arg_2: KeyDictCompleteSet = Default::default();
    if args.size < 1 || args.size > 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 to 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Integer = extract_integer(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim__complete_set, expecting Integer",
    )?;
    if args.size >= 2 {
        arg_2 = extract_keydict(args[1].clone(), Some(key_dict_complete_set_get_field), c"Wrong type for argument 2 when calling nvim__complete_set, expecting Dict(complete_set) *")?;
    }
    let rv = nvim_complete_set(arg_1, &mut arg_2)?;
    Ok(dict_obj(rv))
}

pub fn handle_nvim_redraw(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__redraw",
        c"API: vim -> nvim__redraw",
    );
    let mut arg_1: KeyDictRedraw = Default::default();
    if args.size > 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting at most 1 but got %zu",
            args.size
        ));
    }
    if args.size >= 1 {
        arg_1 = extract_keydict(
            args[0].clone(),
            Some(key_dict_redraw_get_field),
            c"Wrong type for argument 1 when calling nvim__redraw, expecting Dict(redraw) *",
        )?;
    }
    nvim_redraw(&mut arg_1)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_set_restart_on_crash(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__set_restart_on_crash",
        c"API: vim -> nvim__set_restart_on_crash",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim__set_restart_on_crash, expecting String",
    )?;
    let arg_2: Array = extract_array(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim__set_restart_on_crash, expecting Array",
    )?;
    nvim_set_restart_on_crash(arg_1, arg_2);
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_exec2(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(channel_id, c"handle_nvim_exec2", c"API: vim -> nvim_exec2");
    let mut arg_2: KeyDictExecOpts = Default::default();
    if args.size < 1 || args.size > 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 to 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_exec2, expecting String",
    )?;
    if args.size >= 2 {
        arg_2 = extract_keydict(
            args[1].clone(),
            Some(key_dict_exec_opts_get_field),
            c"Wrong type for argument 2 when calling nvim_exec2, expecting Dict(exec_opts) *",
        )?;
    }
    let rv = nvim_exec2(channel_id, arg_1, &mut arg_2)?;
    Ok(dict_obj(rv))
}

pub fn handle_nvim_command(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_command",
        c"API: vim -> nvim_command",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_command, expecting String",
    )?;
    nvim_command(arg_1)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_eval(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(channel_id, c"handle_nvim_eval", c"API: vim -> nvim_eval");
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_eval, expecting String",
    )?;
    let rv = nvim_eval(arg_1)?;
    Ok(rv)
}

pub fn handle_nvim_call_function(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_call_function",
        c"API: vim -> nvim_call_function",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_call_function, expecting String",
    )?;
    let arg_2: Array = extract_array(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_call_function, expecting Array",
    )?;
    let rv = nvim_call_function(channel_id, arg_1, arg_2)?;
    Ok(rv)
}

pub fn handle_nvim_call_dict_function(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_call_dict_function",
        c"API: vim -> nvim_call_dict_function",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Object = args[0].clone();
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_call_dict_function, expecting String",
    )?;
    let arg_3: Array = extract_array(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_call_dict_function, expecting Array",
    )?;
    let rv = nvim_call_dict_function(channel_id, arg_1, arg_2, arg_3)?;
    Ok(rv)
}

pub fn handle_nvim_parse_expression(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_parse_expression",
        c"API: vim -> nvim_parse_expression",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: NvimString = extract_string(
        args[0].clone(),
        c"Wrong type for argument 1 when calling nvim_parse_expression, expecting String",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_parse_expression, expecting String",
    )?;
    let arg_3: Boolean = extract_boolean(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_parse_expression, expecting Boolean",
    )?;
    let rv = nvim_parse_expression(arg_1, arg_2, arg_3)?;
    Ok(dict_obj(rv))
}

pub fn handle_nvim_open_win(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_open_win",
        c"API: vim -> nvim_open_win",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Buffer = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 1 when calling nvim_open_win, expecting Buffer",
    )?;
    let arg_2: Boolean = extract_boolean(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_open_win, expecting Boolean",
    )?;
    let mut arg_3: KeyDictWinConfig = extract_keydict(
        args[2].clone(),
        Some(key_dict_win_config_get_field),
        c"Wrong type for argument 3 when calling nvim_open_win, expecting Dict(win_config) *",
    )?;
    if text_locked() {
        return Err(api_error_str(
            ErrorType::ErrorTypeException,
            get_text_locked_msg(),
        ));
    }
    let rv = nvim_open_win(arg_1, arg_2, &mut arg_3)?;
    Ok(window_obj(rv))
}

pub fn handle_nvim_win_set_config(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_set_config",
        c"API: vim -> nvim_win_set_config",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_set_config, expecting Window",
    )?;
    let mut arg_2: KeyDictWinConfig = extract_keydict(
        args[1].clone(),
        Some(key_dict_win_config_get_field),
        c"Wrong type for argument 2 when calling nvim_win_set_config, expecting Dict(win_config) *",
    )?;
    nvim_win_set_config(arg_1, &mut arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_win_get_config(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_get_config",
        c"API: vim -> nvim_win_get_config",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_get_config, expecting Window",
    )?;
    let rv = nvim_win_get_config(arg_1)?;
    Ok(dict_obj(api_keydict_to_dict(
        &rv,
        &WIN_CONFIG_TABLE,
        WIN_CONFIG_TABLE.len(),
    )))
}

pub fn handle_nvim_win_get_buf(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_get_buf",
        c"API: vim -> nvim_win_get_buf",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_get_buf, expecting Window",
    )?;
    let rv = nvim_win_get_buf(arg_1)?;
    Ok(buffer_obj(rv))
}

pub fn handle_nvim_win_set_buf(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_set_buf",
        c"API: vim -> nvim_win_set_buf",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_set_buf, expecting Window",
    )?;
    let arg_2: Buffer = extract_handle(
        args[1].clone(),
        ObjectType::ObjectTypeBuffer,
        c"Wrong type for argument 2 when calling nvim_win_set_buf, expecting Buffer",
    )?;
    if text_locked() {
        return Err(api_error_str(
            ErrorType::ErrorTypeException,
            get_text_locked_msg(),
        ));
    }
    nvim_win_set_buf(arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_win_get_cursor(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_get_cursor",
        c"API: vim -> nvim_win_get_cursor",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_get_cursor, expecting Window",
    )?;
    let rv = nvim_win_get_cursor(arg_1)?;
    Ok(array_obj(rv))
}

pub fn handle_nvim_win_set_cursor(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_set_cursor",
        c"API: vim -> nvim_win_set_cursor",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_set_cursor, expecting Window",
    )?;
    let arg_2: Array = extract_array(args[1].clone(), c"Wrong type for argument 2 when calling nvim_win_set_cursor, expecting ArrayOf(Integer, 2)")?;
    nvim_win_set_cursor(arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_win_get_height(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_get_height",
        c"API: vim -> nvim_win_get_height",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_get_height, expecting Window",
    )?;
    let rv = nvim_win_get_height(arg_1)?;
    Ok(integer_obj(rv))
}

pub fn handle_nvim_win_get_width(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_get_width",
        c"API: vim -> nvim_win_get_width",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_get_width, expecting Window",
    )?;
    let rv = nvim_win_get_width(arg_1)?;
    Ok(integer_obj(rv))
}

pub fn handle_nvim_win_get_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_get_var",
        c"API: vim -> nvim_win_get_var",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_get_var, expecting Window",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_win_get_var, expecting String",
    )?;
    let rv = nvim_win_get_var(arg_1, arg_2)?;
    Ok(rv)
}

pub fn handle_nvim_win_set_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_set_var",
        c"API: vim -> nvim_win_set_var",
    );
    if args.size != 3 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_set_var, expecting Window",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_win_set_var, expecting String",
    )?;
    let arg_3: Object = args[2].clone();
    nvim_win_set_var(arg_1, arg_2, arg_3)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_win_del_var(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_del_var",
        c"API: vim -> nvim_win_del_var",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_del_var, expecting Window",
    )?;
    let arg_2: NvimString = extract_string(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_win_del_var, expecting String",
    )?;
    nvim_win_del_var(arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_win_get_position(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_get_position",
        c"API: vim -> nvim_win_get_position",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_get_position, expecting Window",
    )?;
    let rv = nvim_win_get_position(arg_1)?;
    Ok(array_obj(rv))
}

pub fn handle_nvim_win_get_tabpage(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_get_tabpage",
        c"API: vim -> nvim_win_get_tabpage",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_get_tabpage, expecting Window",
    )?;
    let rv = nvim_win_get_tabpage(arg_1)?;
    Ok(tabpage_obj(rv))
}

pub fn handle_nvim_win_get_number(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_get_number",
        c"API: vim -> nvim_win_get_number",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_get_number, expecting Window",
    )?;
    let rv = nvim_win_get_number(arg_1)?;
    Ok(integer_obj(rv))
}

pub fn handle_nvim_win_is_bottom(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim__win_is_bottom",
        c"API: vim -> nvim__win_is_bottom",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim__win_is_bottom, expecting Window",
    )?;
    let rv = nvim_win_is_bottom(arg_1)?;
    Ok(boolean_obj(rv))
}

pub fn handle_nvim_win_is_valid(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_is_valid",
        c"API: vim -> nvim_win_is_valid",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_is_valid, expecting Window",
    )?;
    let rv = nvim_win_is_valid(arg_1);
    Ok(boolean_obj(rv))
}

pub fn handle_nvim_win_hide(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_hide",
        c"API: vim -> nvim_win_hide",
    );
    if args.size != 1 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_hide, expecting Window",
    )?;
    if text_locked() {
        return Err(api_error_str(
            ErrorType::ErrorTypeException,
            get_text_locked_msg(),
        ));
    }
    nvim_win_hide(arg_1)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_win_close(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_close",
        c"API: vim -> nvim_win_close",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_close, expecting Window",
    )?;
    let arg_2: Boolean = extract_boolean(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_win_close, expecting Boolean",
    )?;
    if text_locked() {
        return Err(api_error_str(
            ErrorType::ErrorTypeException,
            get_text_locked_msg(),
        ));
    }
    nvim_win_close(arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_win_set_hl_ns(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_set_hl_ns",
        c"API: vim -> nvim_win_set_hl_ns",
    );
    if args.size != 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_set_hl_ns, expecting Window",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_win_set_hl_ns, expecting Integer",
    )?;
    nvim_win_set_hl_ns(arg_1, arg_2)?;
    Ok(OBJECT_NIL)
}

pub fn handle_nvim_win_text_height(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_text_height",
        c"API: vim -> nvim_win_text_height",
    );
    let mut arg_2: KeyDictWinTextHeight = Default::default();
    if args.size < 1 || args.size > 2 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 1 to 2 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_text_height, expecting Window",
    )?;
    if args.size >= 2 {
        arg_2 = extract_keydict(args[1].clone(), Some(key_dict_win_text_height_get_field), c"Wrong type for argument 2 when calling nvim_win_text_height, expecting Dict(win_text_height) *")?;
    }
    let rv = nvim_win_text_height(arg_1, &mut arg_2)?;
    Ok(dict_obj(rv))
}

pub fn handle_nvim_win_resize(channel_id: u64, args: Array) -> Result<Object, Error> {
    dlog_internal_call(
        channel_id,
        c"handle_nvim_win_resize",
        c"API: vim -> nvim_win_resize",
    );
    let mut arg_4: KeyDictWinResize = Default::default();
    if args.size < 3 || args.size > 4 {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Wrong number of arguments: expecting 3 to 4 but got %zu",
            args.size
        ));
    }
    let arg_1: Window = extract_handle(
        args[0].clone(),
        ObjectType::ObjectTypeWindow,
        c"Wrong type for argument 1 when calling nvim_win_resize, expecting Window",
    )?;
    let arg_2: Integer = extract_integer(
        args[1].clone(),
        c"Wrong type for argument 2 when calling nvim_win_resize, expecting Integer",
    )?;
    let arg_3: Integer = extract_integer(
        args[2].clone(),
        c"Wrong type for argument 3 when calling nvim_win_resize, expecting Integer",
    )?;
    if args.size >= 4 {
        arg_4 = extract_keydict(
            args[3].clone(),
            Some(key_dict_win_resize_get_field),
            c"Wrong type for argument 4 when calling nvim_win_resize, expecting Dict(win_resize) *",
        )?;
    }
    nvim_win_resize(arg_1, arg_2, arg_3, &mut arg_4)?;
    Ok(OBJECT_NIL)
}

macro_rules! rpc_fn {
    ($f:ident) => {{ Some($f) }};
}

pub static METHOD_HANDLERS: [MsgpackRpcRequestHandler; 284] = [
    MsgpackRpcRequestHandler {
        name: c"redraw",
        r#fn: rpc_fn!(handle_ui_client_redraw),
        fast: true,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__id",
        r#fn: rpc_fn!(handle_nvim_id),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_cmd",
        r#fn: rpc_fn!(handle_nvim_cmd),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_put",
        r#fn: rpc_fn!(handle_nvim_put),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_eval",
        r#fn: rpc_fn!(handle_nvim_eval),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"ui_attach",
        r#fn: rpc_fn!(handle_ui_attach),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"ui_detach",
        r#fn: rpc_fn!(handle_nvim_ui_detach),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_echo",
        r#fn: rpc_fn!(handle_nvim_echo),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_input",
        r#fn: rpc_fn!(handle_nvim_input),
        fast: true,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_eval",
        r#fn: rpc_fn!(handle_nvim_eval),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_exec",
        r#fn: rpc_fn!(handle_nvim_exec),
        fast: false,
        ret_alloc: true,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_exec2",
        r#fn: rpc_fn!(handle_nvim_exec2),
        fast: false,
        ret_alloc: true,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_input",
        r#fn: rpc_fn!(handle_nvim_input),
        fast: true,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_paste",
        r#fn: rpc_fn!(handle_nvim_paste),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_hl",
        r#fn: rpc_fn!(handle_nvim_get_hl),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_set_hl",
        r#fn: rpc_fn!(handle_nvim_set_hl),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_del_var",
        r#fn: rpc_fn!(handle_vim_del_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_command",
        r#fn: rpc_fn!(handle_nvim_command),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_notify",
        r#fn: rpc_fn!(handle_nvim_notify),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__stats",
        r#fn: rpc_fn!(handle_nvim_stats),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_get_var",
        r#fn: rpc_fn!(handle_nvim_get_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_set_var",
        r#fn: rpc_fn!(handle_vim_set_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_ui_send",
        r#fn: rpc_fn!(handle_nvim_ui_send),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_get_vvar",
        r#fn: rpc_fn!(handle_nvim_get_vvar),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_feedkeys",
        r#fn: rpc_fn!(handle_nvim_feedkeys),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__redraw",
        r#fn: rpc_fn!(handle_nvim_redraw),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_del_var",
        r#fn: rpc_fn!(handle_nvim_del_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_command",
        r#fn: rpc_fn!(handle_nvim_command),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__unpack",
        r#fn: rpc_fn!(handle_nvim_unpack),
        fast: true,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__ns_get",
        r#fn: rpc_fn!(handle_nvim_ns_get),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__ns_set",
        r#fn: rpc_fn!(handle_nvim_ns_set),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_var",
        r#fn: rpc_fn!(handle_nvim_get_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_set_var",
        r#fn: rpc_fn!(handle_nvim_set_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_strwidth",
        r#fn: rpc_fn!(handle_nvim_strwidth),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_vvar",
        r#fn: rpc_fn!(handle_nvim_get_vvar),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_set_vvar",
        r#fn: rpc_fn!(handle_nvim_set_vvar),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_subscribe",
        r#fn: rpc_fn!(handle_nvim_subscribe),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__id_dict",
        r#fn: rpc_fn!(handle_nvim_id_dict),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_mode",
        r#fn: rpc_fn!(handle_nvim_get_mode),
        fast: true,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_hide",
        r#fn: rpc_fn!(handle_nvim_win_hide),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_chan_set",
        r#fn: rpc_fn!(handle_nvim_chan_set),
        fast: true,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_list_uis",
        r#fn: rpc_fn!(handle_nvim_list_uis),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_open_win",
        r#fn: rpc_fn!(handle_nvim_open_win),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_proc",
        r#fn: rpc_fn!(handle_nvim_get_proc),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_insert",
        r#fn: rpc_fn!(handle_buffer_insert),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_del_mark",
        r#fn: rpc_fn!(handle_nvim_del_mark),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_mark",
        r#fn: rpc_fn!(handle_nvim_get_mark),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_strwidth",
        r#fn: rpc_fn!(handle_nvim_strwidth),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_err_write",
        r#fn: rpc_fn!(handle_nvim_err_write),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_out_write",
        r#fn: rpc_fn!(handle_nvim_out_write),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_exec_lua",
        r#fn: rpc_fn!(handle_nvim_exec_lua),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_feedkeys",
        r#fn: rpc_fn!(handle_nvim_feedkeys),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"ui_try_resize",
        r#fn: rpc_fn!(handle_nvim_ui_try_resize),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__id_array",
        r#fn: rpc_fn!(handle_nvim_id_array),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__id_float",
        r#fn: rpc_fn!(handle_nvim_id_float),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_chan_send",
        r#fn: rpc_fn!(handle_nvim_chan_send),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_err_write",
        r#fn: rpc_fn!(handle_nvim_err_write),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_get_option",
        r#fn: rpc_fn!(handle_nvim_get_option),
        fast: false,
        ret_alloc: true,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_set_option",
        r#fn: rpc_fn!(handle_nvim_set_option),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_hl_ns",
        r#fn: rpc_fn!(handle_nvim_get_hl_ns),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_list_bufs",
        r#fn: rpc_fn!(handle_nvim_list_bufs),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_list_wins",
        r#fn: rpc_fn!(handle_nvim_list_wins),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_open_term",
        r#fn: rpc_fn!(handle_nvim_open_term),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_out_write",
        r#fn: rpc_fn!(handle_nvim_out_write),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_parse_cmd",
        r#fn: rpc_fn!(handle_nvim_parse_cmd),
        fast: true,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_del_var",
        r#fn: rpc_fn!(handle_buffer_del_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_get_var",
        r#fn: rpc_fn!(handle_nvim_buf_get_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_set_var",
        r#fn: rpc_fn!(handle_buffer_set_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_set_hl_ns",
        r#fn: rpc_fn!(handle_nvim_set_hl_ns),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_subscribe",
        r#fn: rpc_fn!(handle_nvim_subscribe),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_ui_attach",
        r#fn: rpc_fn!(handle_nvim_ui_attach),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_ui_detach",
        r#fn: rpc_fn!(handle_nvim_ui_detach),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_close",
        r#fn: rpc_fn!(handle_nvim_win_close),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"window_del_var",
        r#fn: rpc_fn!(handle_window_del_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"window_get_var",
        r#fn: rpc_fn!(handle_nvim_win_get_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"window_set_var",
        r#fn: rpc_fn!(handle_window_set_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"tabpage_del_var",
        r#fn: rpc_fn!(handle_tabpage_del_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"tabpage_get_var",
        r#fn: rpc_fn!(handle_nvim_tabpage_get_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"tabpage_set_var",
        r#fn: rpc_fn!(handle_tabpage_set_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_get_buffers",
        r#fn: rpc_fn!(handle_nvim_list_bufs),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_get_windows",
        r#fn: rpc_fn!(handle_nvim_list_wins),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_del_line",
        r#fn: rpc_fn!(handle_buffer_del_line),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_create_buf",
        r#fn: rpc_fn!(handle_nvim_create_buf),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_attach",
        r#fn: rpc_fn!(handle_nvim_buf_attach),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_delete",
        r#fn: rpc_fn!(handle_nvim_buf_delete),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_detach",
        r#fn: rpc_fn!(handle_nvim_buf_detach),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_get_line",
        r#fn: rpc_fn!(handle_buffer_get_line),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_get_mark",
        r#fn: rpc_fn!(handle_nvim_buf_get_mark),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_get_name",
        r#fn: rpc_fn!(handle_nvim_buf_get_name),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_is_valid",
        r#fn: rpc_fn!(handle_nvim_buf_is_valid),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"window_is_valid",
        r#fn: rpc_fn!(handle_nvim_win_is_valid),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_del_keymap",
        r#fn: rpc_fn!(handle_nvim_del_keymap),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_resize",
        r#fn: rpc_fn!(handle_nvim_win_resize),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_set_line",
        r#fn: rpc_fn!(handle_buffer_set_line),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_set_name",
        r#fn: rpc_fn!(handle_nvim_buf_set_name),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_list_chans",
        r#fn: rpc_fn!(handle_nvim_list_chans),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_keymap",
        r#fn: rpc_fn!(handle_nvim_get_keymap),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_option",
        r#fn: rpc_fn!(handle_nvim_get_option),
        fast: false,
        ret_alloc: true,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_set_keymap",
        r#fn: rpc_fn!(handle_nvim_set_keymap),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_set_option",
        r#fn: rpc_fn!(handle_nvim_set_option),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__buf_stats",
        r#fn: rpc_fn!(handle_nvim_buf_stats),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_unsubscribe",
        r#fn: rpc_fn!(handle_nvim_unsubscribe),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_get_lines",
        r#fn: rpc_fn!(handle_nvim_buf_get_lines),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_set_lines",
        r#fn: rpc_fn!(handle_nvim_buf_set_lines),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"window_get_width",
        r#fn: rpc_fn!(handle_nvim_win_get_width),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"window_set_width",
        r#fn: rpc_fn!(handle_nvim_win_set_width),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_call_atomic",
        r#fn: rpc_fn!(handle_nvim_call_atomic),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__cmdwin_set",
        r#fn: rpc_fn!(handle_nvim_cmdwin_set),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_del_autocmd",
        r#fn: rpc_fn!(handle_nvim_del_autocmd),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_context",
        r#fn: rpc_fn!(handle_nvim_get_context),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"tabpage_is_valid",
        r#fn: rpc_fn!(handle_nvim_tabpage_is_valid),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_del_var",
        r#fn: rpc_fn!(handle_nvim_win_del_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_get_buf",
        r#fn: rpc_fn!(handle_nvim_win_get_buf),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_get_var",
        r#fn: rpc_fn!(handle_nvim_win_get_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_set_buf",
        r#fn: rpc_fn!(handle_nvim_win_set_buf),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_set_var",
        r#fn: rpc_fn!(handle_nvim_win_set_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_input_mouse",
        r#fn: rpc_fn!(handle_nvim_input_mouse),
        fast: true,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_unsubscribe",
        r#fn: rpc_fn!(handle_nvim_unsubscribe),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_report_error",
        r#fn: rpc_fn!(handle_nvim_err_writeln),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_err_writeln",
        r#fn: rpc_fn!(handle_nvim_err_writeln),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_error_event",
        r#fn: rpc_fn!(handle_nvim_error_event),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__screenshot",
        r#fn: rpc_fn!(handle_nvim_screenshot),
        fast: true,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_get_api_info",
        r#fn: rpc_fn!(handle_nvim_get_api_info),
        fast: true,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_get_tabpages",
        r#fn: rpc_fn!(handle_nvim_list_tabpages),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_del_var",
        r#fn: rpc_fn!(handle_nvim_buf_del_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_get_var",
        r#fn: rpc_fn!(handle_nvim_buf_get_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_set_var",
        r#fn: rpc_fn!(handle_nvim_buf_set_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_execute_lua",
        r#fn: rpc_fn!(handle_nvim_execute_lua),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_hl_by_id",
        r#fn: rpc_fn!(handle_nvim_get_hl_by_id),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_del_mark",
        r#fn: rpc_fn!(handle_nvim_buf_del_mark),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_get_mark",
        r#fn: rpc_fn!(handle_nvim_buf_get_mark),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_get_name",
        r#fn: rpc_fn!(handle_nvim_buf_get_name),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_set_mark",
        r#fn: rpc_fn!(handle_nvim_buf_set_mark),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_set_name",
        r#fn: rpc_fn!(handle_nvim_buf_set_name),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_open_tabpage",
        r#fn: rpc_fn!(handle_nvim_open_tabpage),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_get_number",
        r#fn: rpc_fn!(handle_nvim_buf_get_number),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_ui_set_focus",
        r#fn: rpc_fn!(handle_nvim_ui_set_focus),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__get_lib_dir",
        r#fn: rpc_fn!(handle_nvim_get_lib_dir),
        fast: false,
        ret_alloc: true,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_get_text",
        r#fn: rpc_fn!(handle_nvim_buf_get_text),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_set_text",
        r#fn: rpc_fn!(handle_nvim_buf_set_text),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_load_context",
        r#fn: rpc_fn!(handle_nvim_load_context),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"window_get_buffer",
        r#fn: rpc_fn!(handle_nvim_win_get_buf),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"window_get_height",
        r#fn: rpc_fn!(handle_nvim_win_get_height),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"window_set_height",
        r#fn: rpc_fn!(handle_nvim_win_set_height),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_get_option",
        r#fn: rpc_fn!(handle_nvim_buf_get_option),
        fast: false,
        ret_alloc: true,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_set_option",
        r#fn: rpc_fn!(handle_nvim_buf_set_option),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__get_runtime",
        r#fn: rpc_fn!(handle_nvim_get_runtime),
        fast: true,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_call_function",
        r#fn: rpc_fn!(handle_nvim_call_function),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"window_get_option",
        r#fn: rpc_fn!(handle_nvim_win_get_option),
        fast: false,
        ret_alloc: true,
    },
    MsgpackRpcRequestHandler {
        name: c"window_set_option",
        r#fn: rpc_fn!(handle_nvim_win_set_option),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_is_valid",
        r#fn: rpc_fn!(handle_nvim_buf_is_valid),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_is_valid",
        r#fn: rpc_fn!(handle_nvim_win_is_valid),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_name_to_color",
        r#fn: rpc_fn!(handle_nvim_get_color_by_name),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_autocmds",
        r#fn: rpc_fn!(handle_nvim_get_autocmds),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_get_color_map",
        r#fn: rpc_fn!(handle_nvim_get_color_map),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_api_info",
        r#fn: rpc_fn!(handle_nvim_get_api_info),
        fast: true,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_commands",
        r#fn: rpc_fn!(handle_nvim_get_commands),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"window_get_cursor",
        r#fn: rpc_fn!(handle_nvim_win_get_cursor),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"window_set_cursor",
        r#fn: rpc_fn!(handle_nvim_win_set_cursor),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_line_count",
        r#fn: rpc_fn!(handle_nvim_buf_line_count),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_call_function",
        r#fn: rpc_fn!(handle_nvim_call_function),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_exec_autocmds",
        r#fn: rpc_fn!(handle_nvim_exec_autocmds),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_list_tabpages",
        r#fn: rpc_fn!(handle_nvim_list_tabpages),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_chan_info",
        r#fn: rpc_fn!(handle_nvim_get_chan_info),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_color_map",
        r#fn: rpc_fn!(handle_nvim_get_color_map),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_ui_set_option",
        r#fn: rpc_fn!(handle_nvim_ui_set_option),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_ui_term_event",
        r#fn: rpc_fn!(handle_nvim_ui_term_event),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"tabpage_get_window",
        r#fn: rpc_fn!(handle_nvim_tabpage_get_win),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_get_lines",
        r#fn: rpc_fn!(handle_nvim_buf_get_lines),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_get_width",
        r#fn: rpc_fn!(handle_nvim_win_get_width),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_is_loaded",
        r#fn: rpc_fn!(handle_nvim_buf_is_loaded),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_command_output",
        r#fn: rpc_fn!(handle_nvim_command_output),
        fast: false,
        ret_alloc: true,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__complete_set",
        r#fn: rpc_fn!(handle_nvim_complete_set),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__inspect_cell",
        r#fn: rpc_fn!(handle_nvim_inspect_cell),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_ui_try_resize",
        r#fn: rpc_fn!(handle_nvim_ui_try_resize),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_set_lines",
        r#fn: rpc_fn!(handle_nvim_buf_set_lines),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_set_hl_ns",
        r#fn: rpc_fn!(handle_nvim_win_set_hl_ns),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_set_width",
        r#fn: rpc_fn!(handle_nvim_win_set_width),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"window_get_tabpage",
        r#fn: rpc_fn!(handle_nvim_win_get_tabpage),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__exec_lua_fast",
        r#fn: rpc_fn!(handle_nvim_exec_lua_fast),
        fast: true,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_hl_by_name",
        r#fn: rpc_fn!(handle_nvim_get_hl_by_name),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_set_hl_ns_fast",
        r#fn: rpc_fn!(handle_nvim_set_hl_ns_fast),
        fast: true,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_line_count",
        r#fn: rpc_fn!(handle_nvim_buf_line_count),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_del_keymap",
        r#fn: rpc_fn!(handle_nvim_buf_del_keymap),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_get_keymap",
        r#fn: rpc_fn!(handle_nvim_buf_get_keymap),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_set_keymap",
        r#fn: rpc_fn!(handle_nvim_buf_set_keymap),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_get_height",
        r#fn: rpc_fn!(handle_nvim_win_get_height),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_set_height",
        r#fn: rpc_fn!(handle_nvim_win_set_height),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_get_offset",
        r#fn: rpc_fn!(handle_nvim_buf_get_offset),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_create_augroup",
        r#fn: rpc_fn!(handle_nvim_create_augroup),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"window_get_position",
        r#fn: rpc_fn!(handle_nvim_win_get_position),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"tabpage_get_windows",
        r#fn: rpc_fn!(handle_nvim_tabpage_list_wins),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_clear_autocmds",
        r#fn: rpc_fn!(handle_nvim_clear_autocmds),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_get_config",
        r#fn: rpc_fn!(handle_nvim_win_get_config),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_set_config",
        r#fn: rpc_fn!(handle_nvim_win_set_config),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_get_option",
        r#fn: rpc_fn!(handle_nvim_buf_get_option),
        fast: false,
        ret_alloc: true,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_set_option",
        r#fn: rpc_fn!(handle_nvim_buf_set_option),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_namespaces",
        r#fn: rpc_fn!(handle_nvim_get_namespaces),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_get_option",
        r#fn: rpc_fn!(handle_nvim_win_get_option),
        fast: false,
        ret_alloc: true,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_set_option",
        r#fn: rpc_fn!(handle_nvim_win_set_option),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_create_autocmd",
        r#fn: rpc_fn!(handle_nvim_create_autocmd),
        fast: true,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_get_number",
        r#fn: rpc_fn!(handle_nvim_buf_get_number),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_command_output",
        r#fn: rpc_fn!(handle_nvim_command_output),
        fast: false,
        ret_alloc: true,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_get_cursor",
        r#fn: rpc_fn!(handle_nvim_win_get_cursor),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_get_number",
        r#fn: rpc_fn!(handle_nvim_win_get_number),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_set_cursor",
        r#fn: rpc_fn!(handle_nvim_win_set_cursor),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_del_extmark",
        r#fn: rpc_fn!(handle_nvim_buf_del_extmark),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_set_extmark",
        r#fn: rpc_fn!(handle_nvim_buf_set_extmark),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_get_tabpage",
        r#fn: rpc_fn!(handle_nvim_win_get_tabpage),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_current_buf",
        r#fn: rpc_fn!(handle_nvim_get_current_buf),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_set_current_buf",
        r#fn: rpc_fn!(handle_nvim_set_current_buf),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_set_current_dir",
        r#fn: rpc_fn!(handle_nvim_set_current_dir),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_add_highlight",
        r#fn: rpc_fn!(handle_nvim_buf_add_highlight),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_text_height",
        r#fn: rpc_fn!(handle_nvim_win_text_height),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_eval_statusline",
        r#fn: rpc_fn!(handle_nvim_eval_statusline),
        fast: true,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_del_current_line",
        r#fn: rpc_fn!(handle_nvim_del_current_line),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_get_current_line",
        r#fn: rpc_fn!(handle_nvim_get_current_line),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_set_current_line",
        r#fn: rpc_fn!(handle_nvim_set_current_line),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_option_info",
        r#fn: rpc_fn!(handle_nvim_get_option_info),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_set_client_info",
        r#fn: rpc_fn!(handle_nvim_set_client_info),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_change_directory",
        r#fn: rpc_fn!(handle_nvim_set_current_dir),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_tabpage_del_var",
        r#fn: rpc_fn!(handle_nvim_tabpage_del_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_tabpage_get_var",
        r#fn: rpc_fn!(handle_nvim_tabpage_get_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_tabpage_set_var",
        r#fn: rpc_fn!(handle_nvim_tabpage_set_var),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_current_win",
        r#fn: rpc_fn!(handle_nvim_get_current_win),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_set_current_win",
        r#fn: rpc_fn!(handle_nvim_set_current_win),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_tabpage_get_win",
        r#fn: rpc_fn!(handle_nvim_tabpage_get_win),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_tabpage_set_win",
        r#fn: rpc_fn!(handle_nvim_tabpage_set_win),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__runtime_inspect",
        r#fn: rpc_fn!(handle_nvim_runtime_inspect),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_get_commands",
        r#fn: rpc_fn!(handle_nvim_buf_get_commands),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_get_extmarks",
        r#fn: rpc_fn!(handle_nvim_buf_get_extmarks),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_create_namespace",
        r#fn: rpc_fn!(handle_nvim_create_namespace),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_del_current_line",
        r#fn: rpc_fn!(handle_nvim_del_current_line),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_del_user_command",
        r#fn: rpc_fn!(handle_nvim_del_user_command),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_replace_termcodes",
        r#fn: rpc_fn!(handle_nvim_replace_termcodes),
        fast: true,
        ret_alloc: true,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_current_line",
        r#fn: rpc_fn!(handle_nvim_get_current_line),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_option_info2",
        r#fn: rpc_fn!(handle_nvim_get_option_info2),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_option_value",
        r#fn: rpc_fn!(handle_nvim_get_option_value),
        fast: false,
        ret_alloc: true,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_runtime_file",
        r#fn: rpc_fn!(handle_nvim_get_runtime_file),
        fast: true,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_parse_expression",
        r#fn: rpc_fn!(handle_nvim_parse_expression),
        fast: true,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_get_line_slice",
        r#fn: rpc_fn!(handle_buffer_get_line_slice),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_set_line_slice",
        r#fn: rpc_fn!(handle_buffer_set_line_slice),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_set_current_line",
        r#fn: rpc_fn!(handle_nvim_set_current_line),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_set_option_value",
        r#fn: rpc_fn!(handle_nvim_set_option_value),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_tabpage_is_valid",
        r#fn: rpc_fn!(handle_nvim_tabpage_is_valid),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_win_get_position",
        r#fn: rpc_fn!(handle_nvim_win_get_position),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_del_augroup_by_id",
        r#fn: rpc_fn!(handle_nvim_del_augroup_by_id),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_list_runtime_paths",
        r#fn: rpc_fn!(handle_nvim_list_runtime_paths),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_ui_pum_set_bounds",
        r#fn: rpc_fn!(handle_nvim_ui_pum_set_bounds),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_get_current_buffer",
        r#fn: rpc_fn!(handle_nvim_get_current_buf),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_set_current_buffer",
        r#fn: rpc_fn!(handle_nvim_set_current_buf),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"buffer_clear_highlight",
        r#fn: rpc_fn!(handle_nvim_buf_clear_highlight),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_add_highlight",
        r#fn: rpc_fn!(handle_nvim_buf_add_highlight),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_ui_pum_set_height",
        r#fn: rpc_fn!(handle_nvim_ui_pum_set_height),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_proc_children",
        r#fn: rpc_fn!(handle_nvim_get_proc_children),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_replace_termcodes",
        r#fn: rpc_fn!(handle_nvim_replace_termcodes),
        fast: true,
        ret_alloc: true,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_tabpage_list_wins",
        r#fn: rpc_fn!(handle_nvim_tabpage_list_wins),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_get_current_window",
        r#fn: rpc_fn!(handle_nvim_get_current_win),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_set_current_window",
        r#fn: rpc_fn!(handle_nvim_set_current_win),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_color_by_name",
        r#fn: rpc_fn!(handle_nvim_get_color_by_name),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_hl_id_by_name",
        r#fn: rpc_fn!(handle_nvim_get_hl_id_by_name),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_call_dict_function",
        r#fn: rpc_fn!(handle_nvim_call_dict_function),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_get_current_tabpage",
        r#fn: rpc_fn!(handle_nvim_get_current_tabpage),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"vim_set_current_tabpage",
        r#fn: rpc_fn!(handle_nvim_set_current_tabpage),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_list_runtime_paths",
        r#fn: rpc_fn!(handle_nvim_list_runtime_paths),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_tabpage_get_number",
        r#fn: rpc_fn!(handle_nvim_tabpage_get_number),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_ui_try_resize_grid",
        r#fn: rpc_fn!(handle_nvim_ui_try_resize_grid),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_get_changedtick",
        r#fn: rpc_fn!(handle_nvim_buf_get_changedtick),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_current_tabpage",
        r#fn: rpc_fn!(handle_nvim_get_current_tabpage),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_set_current_tabpage",
        r#fn: rpc_fn!(handle_nvim_set_current_tabpage),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_del_augroup_by_name",
        r#fn: rpc_fn!(handle_nvim_del_augroup_by_name),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_clear_highlight",
        r#fn: rpc_fn!(handle_nvim_buf_clear_highlight),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_clear_namespace",
        r#fn: rpc_fn!(handle_nvim_buf_clear_namespace),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_create_user_command",
        r#fn: rpc_fn!(handle_nvim_create_user_command),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__buf_debug_extmarks",
        r#fn: rpc_fn!(handle_nvim_buf_debug_extmarks),
        fast: false,
        ret_alloc: true,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_get_all_options_info",
        r#fn: rpc_fn!(handle_nvim_get_all_options_info),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_del_user_command",
        r#fn: rpc_fn!(handle_nvim_buf_del_user_command),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_set_virtual_text",
        r#fn: rpc_fn!(handle_nvim_buf_set_virtual_text),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__set_restart_on_crash",
        r#fn: rpc_fn!(handle_nvim_set_restart_on_crash),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_get_extmark_by_id",
        r#fn: rpc_fn!(handle_nvim_buf_get_extmark_by_id),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_select_popupmenu_item",
        r#fn: rpc_fn!(handle_nvim_select_popupmenu_item),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__invalidate_glyph_cache",
        r#fn: rpc_fn!(handle_nvim_invalidate_glyph_cache),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim_buf_create_user_command",
        r#fn: rpc_fn!(handle_nvim_buf_create_user_command),
        fast: false,
        ret_alloc: false,
    },
    MsgpackRpcRequestHandler {
        name: c"nvim__win_is_bottom",
        r#fn: rpc_fn!(handle_nvim_win_is_bottom),
        fast: false,
        ret_alloc: false,
    },
];

pub fn msgpack_rpc_get_handler_for_hash(key: &[u8]) -> Option<usize> {
    match key {
        b"redraw" => Some(0),
        b"nvim__id" => Some(1),
        b"nvim_cmd" => Some(2),
        b"nvim_put" => Some(3),
        b"vim_eval" => Some(4),
        b"ui_attach" => Some(5),
        b"ui_detach" => Some(6),
        b"nvim_echo" => Some(7),
        b"vim_input" => Some(8),
        b"nvim_eval" => Some(9),
        b"nvim_exec" => Some(10),
        b"nvim_exec2" => Some(11),
        b"nvim_input" => Some(12),
        b"nvim_paste" => Some(13),
        b"nvim_get_hl" => Some(14),
        b"nvim_set_hl" => Some(15),
        b"vim_del_var" => Some(16),
        b"vim_command" => Some(17),
        b"nvim_notify" => Some(18),
        b"nvim__stats" => Some(19),
        b"vim_get_var" => Some(20),
        b"vim_set_var" => Some(21),
        b"nvim_ui_send" => Some(22),
        b"vim_get_vvar" => Some(23),
        b"vim_feedkeys" => Some(24),
        b"nvim__redraw" => Some(25),
        b"nvim_del_var" => Some(26),
        b"nvim_command" => Some(27),
        b"nvim__unpack" => Some(28),
        b"nvim__ns_get" => Some(29),
        b"nvim__ns_set" => Some(30),
        b"nvim_get_var" => Some(31),
        b"nvim_set_var" => Some(32),
        b"vim_strwidth" => Some(33),
        b"nvim_get_vvar" => Some(34),
        b"nvim_set_vvar" => Some(35),
        b"vim_subscribe" => Some(36),
        b"nvim__id_dict" => Some(37),
        b"nvim_get_mode" => Some(38),
        b"nvim_win_hide" => Some(39),
        b"nvim_chan_set" => Some(40),
        b"nvim_list_uis" => Some(41),
        b"nvim_open_win" => Some(42),
        b"nvim_get_proc" => Some(43),
        b"buffer_insert" => Some(44),
        b"nvim_del_mark" => Some(45),
        b"nvim_get_mark" => Some(46),
        b"nvim_strwidth" => Some(47),
        b"vim_err_write" => Some(48),
        b"vim_out_write" => Some(49),
        b"nvim_exec_lua" => Some(50),
        b"nvim_feedkeys" => Some(51),
        b"ui_try_resize" => Some(52),
        b"nvim__id_array" => Some(53),
        b"nvim__id_float" => Some(54),
        b"nvim_chan_send" => Some(55),
        b"nvim_err_write" => Some(56),
        b"vim_get_option" => Some(57),
        b"vim_set_option" => Some(58),
        b"nvim_get_hl_ns" => Some(59),
        b"nvim_list_bufs" => Some(60),
        b"nvim_list_wins" => Some(61),
        b"nvim_open_term" => Some(62),
        b"nvim_out_write" => Some(63),
        b"nvim_parse_cmd" => Some(64),
        b"buffer_del_var" => Some(65),
        b"buffer_get_var" => Some(66),
        b"buffer_set_var" => Some(67),
        b"nvim_set_hl_ns" => Some(68),
        b"nvim_subscribe" => Some(69),
        b"nvim_ui_attach" => Some(70),
        b"nvim_ui_detach" => Some(71),
        b"nvim_win_close" => Some(72),
        b"window_del_var" => Some(73),
        b"window_get_var" => Some(74),
        b"window_set_var" => Some(75),
        b"tabpage_del_var" => Some(76),
        b"tabpage_get_var" => Some(77),
        b"tabpage_set_var" => Some(78),
        b"vim_get_buffers" => Some(79),
        b"vim_get_windows" => Some(80),
        b"buffer_del_line" => Some(81),
        b"nvim_create_buf" => Some(82),
        b"nvim_buf_attach" => Some(83),
        b"nvim_buf_delete" => Some(84),
        b"nvim_buf_detach" => Some(85),
        b"buffer_get_line" => Some(86),
        b"buffer_get_mark" => Some(87),
        b"buffer_get_name" => Some(88),
        b"buffer_is_valid" => Some(89),
        b"window_is_valid" => Some(90),
        b"nvim_del_keymap" => Some(91),
        b"nvim_win_resize" => Some(92),
        b"buffer_set_line" => Some(93),
        b"buffer_set_name" => Some(94),
        b"nvim_list_chans" => Some(95),
        b"nvim_get_keymap" => Some(96),
        b"nvim_get_option" => Some(97),
        b"nvim_set_keymap" => Some(98),
        b"nvim_set_option" => Some(99),
        b"nvim__buf_stats" => Some(100),
        b"vim_unsubscribe" => Some(101),
        b"buffer_get_lines" => Some(102),
        b"buffer_set_lines" => Some(103),
        b"window_get_width" => Some(104),
        b"window_set_width" => Some(105),
        b"nvim_call_atomic" => Some(106),
        b"nvim__cmdwin_set" => Some(107),
        b"nvim_del_autocmd" => Some(108),
        b"nvim_get_context" => Some(109),
        b"tabpage_is_valid" => Some(110),
        b"nvim_win_del_var" => Some(111),
        b"nvim_win_get_buf" => Some(112),
        b"nvim_win_get_var" => Some(113),
        b"nvim_win_set_buf" => Some(114),
        b"nvim_win_set_var" => Some(115),
        b"nvim_input_mouse" => Some(116),
        b"nvim_unsubscribe" => Some(117),
        b"vim_report_error" => Some(118),
        b"nvim_err_writeln" => Some(119),
        b"nvim_error_event" => Some(120),
        b"nvim__screenshot" => Some(121),
        b"vim_get_api_info" => Some(122),
        b"vim_get_tabpages" => Some(123),
        b"nvim_buf_del_var" => Some(124),
        b"nvim_buf_get_var" => Some(125),
        b"nvim_buf_set_var" => Some(126),
        b"nvim_execute_lua" => Some(127),
        b"nvim_get_hl_by_id" => Some(128),
        b"nvim_buf_del_mark" => Some(129),
        b"nvim_buf_get_mark" => Some(130),
        b"nvim_buf_get_name" => Some(131),
        b"nvim_buf_set_mark" => Some(132),
        b"nvim_buf_set_name" => Some(133),
        b"nvim_open_tabpage" => Some(134),
        b"buffer_get_number" => Some(135),
        b"nvim_ui_set_focus" => Some(136),
        b"nvim__get_lib_dir" => Some(137),
        b"nvim_buf_get_text" => Some(138),
        b"nvim_buf_set_text" => Some(139),
        b"nvim_load_context" => Some(140),
        b"window_get_buffer" => Some(141),
        b"window_get_height" => Some(142),
        b"window_set_height" => Some(143),
        b"buffer_get_option" => Some(144),
        b"buffer_set_option" => Some(145),
        b"nvim__get_runtime" => Some(146),
        b"vim_call_function" => Some(147),
        b"window_get_option" => Some(148),
        b"window_set_option" => Some(149),
        b"nvim_buf_is_valid" => Some(150),
        b"nvim_win_is_valid" => Some(151),
        b"vim_name_to_color" => Some(152),
        b"nvim_get_autocmds" => Some(153),
        b"vim_get_color_map" => Some(154),
        b"nvim_get_api_info" => Some(155),
        b"nvim_get_commands" => Some(156),
        b"window_get_cursor" => Some(157),
        b"window_set_cursor" => Some(158),
        b"buffer_line_count" => Some(159),
        b"nvim_call_function" => Some(160),
        b"nvim_exec_autocmds" => Some(161),
        b"nvim_list_tabpages" => Some(162),
        b"nvim_get_chan_info" => Some(163),
        b"nvim_get_color_map" => Some(164),
        b"nvim_ui_set_option" => Some(165),
        b"nvim_ui_term_event" => Some(166),
        b"tabpage_get_window" => Some(167),
        b"nvim_buf_get_lines" => Some(168),
        b"nvim_win_get_width" => Some(169),
        b"nvim_buf_is_loaded" => Some(170),
        b"vim_command_output" => Some(171),
        b"nvim__complete_set" => Some(172),
        b"nvim__inspect_cell" => Some(173),
        b"nvim_ui_try_resize" => Some(174),
        b"nvim_buf_set_lines" => Some(175),
        b"nvim_win_set_hl_ns" => Some(176),
        b"nvim_win_set_width" => Some(177),
        b"window_get_tabpage" => Some(178),
        b"nvim__exec_lua_fast" => Some(179),
        b"nvim_get_hl_by_name" => Some(180),
        b"nvim_set_hl_ns_fast" => Some(181),
        b"nvim_buf_line_count" => Some(182),
        b"nvim_buf_del_keymap" => Some(183),
        b"nvim_buf_get_keymap" => Some(184),
        b"nvim_buf_set_keymap" => Some(185),
        b"nvim_win_get_height" => Some(186),
        b"nvim_win_set_height" => Some(187),
        b"nvim_buf_get_offset" => Some(188),
        b"nvim_create_augroup" => Some(189),
        b"window_get_position" => Some(190),
        b"tabpage_get_windows" => Some(191),
        b"nvim_clear_autocmds" => Some(192),
        b"nvim_win_get_config" => Some(193),
        b"nvim_win_set_config" => Some(194),
        b"nvim_buf_get_option" => Some(195),
        b"nvim_buf_set_option" => Some(196),
        b"nvim_get_namespaces" => Some(197),
        b"nvim_win_get_option" => Some(198),
        b"nvim_win_set_option" => Some(199),
        b"nvim_create_autocmd" => Some(200),
        b"nvim_buf_get_number" => Some(201),
        b"nvim_command_output" => Some(202),
        b"nvim_win_get_cursor" => Some(203),
        b"nvim_win_get_number" => Some(204),
        b"nvim_win_set_cursor" => Some(205),
        b"nvim_buf_del_extmark" => Some(206),
        b"nvim_buf_set_extmark" => Some(207),
        b"nvim_win_get_tabpage" => Some(208),
        b"nvim_get_current_buf" => Some(209),
        b"nvim_set_current_buf" => Some(210),
        b"nvim_set_current_dir" => Some(211),
        b"buffer_add_highlight" => Some(212),
        b"nvim_win_text_height" => Some(213),
        b"nvim_eval_statusline" => Some(214),
        b"vim_del_current_line" => Some(215),
        b"vim_get_current_line" => Some(216),
        b"vim_set_current_line" => Some(217),
        b"nvim_get_option_info" => Some(218),
        b"nvim_set_client_info" => Some(219),
        b"vim_change_directory" => Some(220),
        b"nvim_tabpage_del_var" => Some(221),
        b"nvim_tabpage_get_var" => Some(222),
        b"nvim_tabpage_set_var" => Some(223),
        b"nvim_get_current_win" => Some(224),
        b"nvim_set_current_win" => Some(225),
        b"nvim_tabpage_get_win" => Some(226),
        b"nvim_tabpage_set_win" => Some(227),
        b"nvim__runtime_inspect" => Some(228),
        b"nvim_buf_get_commands" => Some(229),
        b"nvim_buf_get_extmarks" => Some(230),
        b"nvim_create_namespace" => Some(231),
        b"nvim_del_current_line" => Some(232),
        b"nvim_del_user_command" => Some(233),
        b"vim_replace_termcodes" => Some(234),
        b"nvim_get_current_line" => Some(235),
        b"nvim_get_option_info2" => Some(236),
        b"nvim_get_option_value" => Some(237),
        b"nvim_get_runtime_file" => Some(238),
        b"nvim_parse_expression" => Some(239),
        b"buffer_get_line_slice" => Some(240),
        b"buffer_set_line_slice" => Some(241),
        b"nvim_set_current_line" => Some(242),
        b"nvim_set_option_value" => Some(243),
        b"nvim_tabpage_is_valid" => Some(244),
        b"nvim_win_get_position" => Some(245),
        b"nvim_del_augroup_by_id" => Some(246),
        b"vim_list_runtime_paths" => Some(247),
        b"nvim_ui_pum_set_bounds" => Some(248),
        b"vim_get_current_buffer" => Some(249),
        b"vim_set_current_buffer" => Some(250),
        b"buffer_clear_highlight" => Some(251),
        b"nvim_buf_add_highlight" => Some(252),
        b"nvim_ui_pum_set_height" => Some(253),
        b"nvim_get_proc_children" => Some(254),
        b"nvim_replace_termcodes" => Some(255),
        b"nvim_tabpage_list_wins" => Some(256),
        b"vim_get_current_window" => Some(257),
        b"vim_set_current_window" => Some(258),
        b"nvim_get_color_by_name" => Some(259),
        b"nvim_get_hl_id_by_name" => Some(260),
        b"nvim_call_dict_function" => Some(261),
        b"vim_get_current_tabpage" => Some(262),
        b"vim_set_current_tabpage" => Some(263),
        b"nvim_list_runtime_paths" => Some(264),
        b"nvim_tabpage_get_number" => Some(265),
        b"nvim_ui_try_resize_grid" => Some(266),
        b"nvim_buf_get_changedtick" => Some(267),
        b"nvim_get_current_tabpage" => Some(268),
        b"nvim_set_current_tabpage" => Some(269),
        b"nvim_del_augroup_by_name" => Some(270),
        b"nvim_buf_clear_highlight" => Some(271),
        b"nvim_buf_clear_namespace" => Some(272),
        b"nvim_create_user_command" => Some(273),
        b"nvim__buf_debug_extmarks" => Some(274),
        b"nvim_get_all_options_info" => Some(275),
        b"nvim_buf_del_user_command" => Some(276),
        b"nvim_buf_set_virtual_text" => Some(277),
        b"nvim__set_restart_on_crash" => Some(278),
        b"nvim_buf_get_extmark_by_id" => Some(279),
        b"nvim_select_popupmenu_item" => Some(280),
        b"nvim__invalidate_glyph_cache" => Some(281),
        b"nvim_buf_create_user_command" => Some(282),
        b"nvim__win_is_bottom" => Some(283),
        _ => None,
    }
}

pub fn msgpack_rpc_get_handler_at(hash: usize) -> MsgpackRpcRequestHandler {
    METHOD_HANDLERS[hash]
}

pub fn msgpack_rpc_get_handler_for(key_bytes: &[u8]) -> Result<MsgpackRpcRequestHandler, Error> {
    let Some(hash) = msgpack_rpc_get_handler_for_hash(key_bytes) else {
        let mut msg = b"Invalid method: ".to_vec();
        if key_bytes.is_empty() {
            msg.extend_from_slice(b"<empty>");
        } else {
            msg.extend_from_slice(key_bytes);
        }
        return Err(Error {
            err_type: ErrorType::ErrorTypeException,
            msg: Some(crate::memory::bytes_to_cstring(&msg)),
        });
    };
    Ok(msgpack_rpc_get_handler_at(hash))
}

use crate::lua::converter::{
    lua_State, nlua_fast_api_disabled_error, nlua_finish_api_call, nlua_gettop,
    nlua_register_api_table,
};
use crate::lua::executor::{
    active_lstate, api_free_luaref, nlua_is_deferred_safe, set_active_lstate,
};

const K_NLUA_PUSH_SPECIAL_CONST: i32 = 0x01;
const K_NLUA_PUSH_FREE_REFS_CONST: i32 = 0x02;

extern "C-unwind" fn nlua_api_nvim_get_autocmds(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg1: KeyDictGetAutocmds = Default::default();
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) > 1 {
                err = api_error_str(
                    ErrorType::ErrorTypeValidation,
                    c"Expected at most 1 argument",
                );
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_get_autocmds");
            }
            if nlua_gettop(lstate) == 1
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg1,
                    Some(key_dict_get_autocmds_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_get_autocmds(&mut arg1) {
                Ok(ret) => nlua_push_array(
                    lstate,
                    ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg1, &GET_AUTOCMDS_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_create_autocmd(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictCreateAutocmd = Default::default();
    let arg1: Object;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) < 1 || nlua_gettop(lstate) > 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 to 2 arguments");
                break 'exit_0;
            }
            if nlua_gettop(lstate) == 2
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg2,
                    Some(key_dict_create_autocmd_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            arg1 = match nlua_pop_object(lstate, true) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"event");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_create_autocmd(LUA_INTERNAL_CALL, arg1.clone(), &mut arg2) {
                Ok(ret) => nlua_push_integer(
                    lstate,
                    ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
            api_luarefs_free_object(arg1);
        }
        api_luarefs_free_keydict(&arg2, &CREATE_AUTOCMD_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_del_autocmd(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Integer;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_del_autocmd");
        }
        arg1 = match nlua_pop_integer(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"id");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        if let Err(e) = nvim_del_autocmd(arg1) {
            err = e;
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_clear_autocmds(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg1: KeyDictClearAutocmds = Default::default();
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) > 1 {
                err = api_error_str(
                    ErrorType::ErrorTypeValidation,
                    c"Expected at most 1 argument",
                );
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_clear_autocmds");
            }
            if nlua_gettop(lstate) == 1
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg1,
                    Some(key_dict_clear_autocmds_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_clear_autocmds(&mut arg1) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg1, &CLEAR_AUTOCMDS_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_create_augroup(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictCreateAugroup = Default::default();
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) < 1 || nlua_gettop(lstate) > 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 to 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_create_augroup");
            }
            if nlua_gettop(lstate) == 2
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg2,
                    Some(key_dict_create_augroup_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            arg1 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_create_augroup(LUA_INTERNAL_CALL, arg1, &mut arg2) {
                Ok(ret) => nlua_push_integer(
                    lstate,
                    ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg2, &CREATE_AUGROUP_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_del_augroup_by_id(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Integer;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_del_augroup_by_id");
        }
        arg1 = match nlua_pop_integer(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"id");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        if let Err(e) = nvim_del_augroup_by_id(arg1) {
            err = e;
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_del_augroup_by_name(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_del_augroup_by_name");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"name");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        if let Err(e) = nvim_del_augroup_by_name(arg1) {
            err = e;
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_exec_autocmds(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictExecAutocmds = Default::default();
    let arg1: Object;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) < 1 || nlua_gettop(lstate) > 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 to 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_exec_autocmds");
            }
            if nlua_gettop(lstate) == 2
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg2,
                    Some(key_dict_exec_autocmds_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            arg1 = match nlua_pop_object(lstate, true) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"event");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_exec_autocmds(arg1.clone(), &mut arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
            api_luarefs_free_object(arg1);
        }
        api_luarefs_free_keydict(&arg2, &EXEC_AUTOCMDS_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_buf_line_count(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Buffer;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_buf_line_count");
        }
        arg1 = match nlua_pop_Buffer(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"buf");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_buf_line_count(arg1) {
            Ok(ret) => nlua_push_integer(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_attach(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg3: KeyDictBufAttach = Default::default();
    let arg2: Boolean;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) < 2 || nlua_gettop(lstate) > 3 {
                    err =
                        api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 to 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim_buf_attach");
                }
                if nlua_gettop(lstate) == 3
                    && let Err(e) = nlua_pop_keydict(
                        lstate,
                        &mut arg3,
                        Some(key_dict_buf_attach_get_field),
                        &mut err_param,
                    )
                {
                    err = e;
                    break 'exit_1;
                }
                arg2 = nlua_pop_boolean(lstate);
                arg1 = match nlua_pop_Buffer(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"buf");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                match nvim_buf_attach(LUA_INTERNAL_CALL, arg1, arg2, &mut arg3) {
                    Ok(ret) => nlua_push_boolean(
                        lstate,
                        ret,
                        K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                    ),
                    Err(e) => err = e,
                }
                set_active_lstate(save_active_lstate);
            }
        }
        api_luarefs_free_keydict(&arg3, &BUF_ATTACH_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_get_lines(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg4: Boolean;
    let arg3: Integer;
    let arg2: Integer;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                'exit_3: {
                    if nlua_gettop(lstate) != 4 {
                        err =
                            api_error_str(ErrorType::ErrorTypeValidation, c"Expected 4 arguments");
                        break 'exit_0;
                    }
                    if !nlua_is_deferred_safe() {
                        return nlua_fast_api_disabled_error(lstate, c"nvim_buf_get_lines");
                    }
                    arg4 = nlua_pop_boolean(lstate);
                    arg3 = match nlua_pop_integer(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"end");
                            break 'exit_1;
                        }
                    };
                    arg2 = match nlua_pop_integer(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"start");
                            break 'exit_2;
                        }
                    };
                    arg1 = match nlua_pop_Buffer(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"buf");
                            break 'exit_3;
                        }
                    };
                    let save_active_lstate = active_lstate();
                    set_active_lstate(lstate);
                    let pretop = nlua_gettop(lstate);
                    if let Err(e) =
                        nvim_buf_get_lines(LUA_INTERNAL_CALL, arg1, arg2, arg3, arg4, lstate)
                    {
                        err = e;
                    }
                    debug_assert!(
                        err.err_type != ErrorType::ErrorTypeNone
                            || nlua_gettop(lstate) == pretop + 1
                    );
                    set_active_lstate(save_active_lstate);
                }
            }
        }
    }
    nlua_finish_api_call(lstate, err, err_param, -1)
}

extern "C-unwind" fn nlua_api_nvim_buf_set_lines(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg5: Object;
    let arg4: Boolean;
    let arg3: Integer;
    let arg2: Integer;
    let arg1: Buffer;
    'exit_0: {
        {
            'exit_2: {
                'exit_3: {
                    'exit_4: {
                        if nlua_gettop(lstate) != 5 {
                            err = api_error_str(
                                ErrorType::ErrorTypeValidation,
                                c"Expected 5 arguments",
                            );
                            break 'exit_0;
                        }
                        if !nlua_is_deferred_safe() {
                            return nlua_fast_api_disabled_error(lstate, c"nvim_buf_set_lines");
                        }
                        if text_locked() {
                            err =
                                api_error_str(ErrorType::ErrorTypeException, get_text_locked_msg());
                            break 'exit_0;
                        }
                        arg5 = match nlua_pop_object(lstate, true) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"lines");
                                break 'exit_0;
                            }
                        };
                        arg4 = nlua_pop_boolean(lstate);
                        arg3 = match nlua_pop_integer(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"end");
                                break 'exit_2;
                            }
                        };
                        arg2 = match nlua_pop_integer(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"start");
                                break 'exit_3;
                            }
                        };
                        arg1 = match nlua_pop_Buffer(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"buf");
                                break 'exit_4;
                            }
                        };
                        let save_active_lstate = active_lstate();
                        set_active_lstate(lstate);
                        if let Err(e) = nvim_buf_set_lines(
                            LUA_INTERNAL_CALL,
                            arg1,
                            arg2,
                            arg3,
                            arg4,
                            arg5.clone(),
                        ) {
                            err = e;
                        }
                        set_active_lstate(save_active_lstate);
                    }
                }
            }
        }
        api_luarefs_free_object(arg5);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_buf_set_text(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg6: Object;
    let arg5: Integer;
    let arg4: Integer;
    let arg3: Integer;
    let arg2: Integer;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                'exit_3: {
                    'exit_4: {
                        'exit_5: {
                            if nlua_gettop(lstate) != 6 {
                                err = api_error_str(
                                    ErrorType::ErrorTypeValidation,
                                    c"Expected 6 arguments",
                                );
                                break 'exit_0;
                            }
                            if !nlua_is_deferred_safe() {
                                return nlua_fast_api_disabled_error(lstate, c"nvim_buf_set_text");
                            }
                            if text_locked() {
                                err = api_error_str(
                                    ErrorType::ErrorTypeException,
                                    get_text_locked_msg(),
                                );
                                break 'exit_0;
                            }
                            arg6 = match nlua_pop_object(lstate, true) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"text");
                                    break 'exit_0;
                                }
                            };
                            arg5 = match nlua_pop_integer(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"end_col");
                                    break 'exit_1;
                                }
                            };
                            arg4 = match nlua_pop_integer(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"end_row");
                                    break 'exit_2;
                                }
                            };
                            arg3 = match nlua_pop_integer(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"start_col");
                                    break 'exit_3;
                                }
                            };
                            arg2 = match nlua_pop_integer(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"start_row");
                                    break 'exit_4;
                                }
                            };
                            arg1 = match nlua_pop_Buffer(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"buf");
                                    break 'exit_5;
                                }
                            };
                            let save_active_lstate = active_lstate();
                            set_active_lstate(lstate);
                            if let Err(e) = nvim_buf_set_text(
                                LUA_INTERNAL_CALL,
                                arg1,
                                arg2,
                                arg3,
                                arg4,
                                arg5,
                                arg6.clone(),
                            ) {
                                err = e;
                            }
                            set_active_lstate(save_active_lstate);
                        }
                    }
                }
            }
        }
        api_luarefs_free_object(arg6);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_buf_get_text(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg6: KeyDictEmpty = Default::default();
    let arg5: Integer;
    let arg4: Integer;
    let arg3: Integer;
    let arg2: Integer;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                'exit_3: {
                    'exit_4: {
                        'exit_5: {
                            if nlua_gettop(lstate) < 5 || nlua_gettop(lstate) > 6 {
                                err = api_error_str(
                                    ErrorType::ErrorTypeValidation,
                                    c"Expected 5 to 6 arguments",
                                );
                                break 'exit_0;
                            }
                            if !nlua_is_deferred_safe() {
                                return nlua_fast_api_disabled_error(lstate, c"nvim_buf_get_text");
                            }
                            if nlua_gettop(lstate) == 6
                                && let Err(e) = nlua_pop_keydict(
                                    lstate,
                                    &mut arg6,
                                    Some(key_dict_empty_get_field),
                                    &mut err_param,
                                )
                            {
                                err = e;
                                break 'exit_1;
                            }
                            arg5 = match nlua_pop_integer(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"end_col");
                                    break 'exit_1;
                                }
                            };
                            arg4 = match nlua_pop_integer(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"end_row");
                                    break 'exit_2;
                                }
                            };
                            arg3 = match nlua_pop_integer(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"start_col");
                                    break 'exit_3;
                                }
                            };
                            arg2 = match nlua_pop_integer(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"start_row");
                                    break 'exit_4;
                                }
                            };
                            arg1 = match nlua_pop_Buffer(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"buf");
                                    break 'exit_5;
                                }
                            };
                            let save_active_lstate = active_lstate();
                            set_active_lstate(lstate);
                            let pretop = nlua_gettop(lstate);
                            if let Err(e) = nvim_buf_get_text(
                                LUA_INTERNAL_CALL,
                                arg1,
                                arg2,
                                arg3,
                                arg4,
                                arg5,
                                &mut arg6,
                                lstate,
                            ) {
                                err = e;
                            }
                            debug_assert!(
                                err.err_type != ErrorType::ErrorTypeNone
                                    || nlua_gettop(lstate) == pretop + 1
                            );
                            set_active_lstate(save_active_lstate);
                        }
                    }
                }
            }
        }
        api_luarefs_free_keydict(&arg6, &EMPTY_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, -1)
}

extern "C-unwind" fn nlua_api_nvim_buf_get_offset(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Integer;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_buf_get_offset");
            }
            arg2 = match nlua_pop_integer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"index");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Buffer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"buf");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_buf_get_offset(arg1, arg2) {
                Ok(ret) => nlua_push_integer(
                    lstate,
                    ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_get_var(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: NvimString;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_buf_get_var");
            }
            arg2 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Buffer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"buf");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_buf_get_var(arg1, arg2) {
                Ok(mut ret) => nlua_push_object(
                    lstate,
                    &mut ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_get_changedtick(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Buffer;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_buf_get_changedtick");
        }
        arg1 = match nlua_pop_Buffer(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"buf");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_buf_get_changedtick(arg1) {
            Ok(ret) => nlua_push_integer(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_get_keymap(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: NvimString;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_buf_get_keymap");
            }
            arg2 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"mode");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Buffer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"buf");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_buf_get_keymap(arg1, arg2) {
                Ok(ret) => nlua_push_array(
                    lstate,
                    ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_set_keymap(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg5: KeyDictKeymap = Default::default();
    let arg4: NvimString;
    let arg3: NvimString;
    let arg2: NvimString;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                'exit_3: {
                    'exit_4: {
                        if nlua_gettop(lstate) < 4 || nlua_gettop(lstate) > 5 {
                            err = api_error_str(
                                ErrorType::ErrorTypeValidation,
                                c"Expected 4 to 5 arguments",
                            );
                            break 'exit_0;
                        }
                        if !nlua_is_deferred_safe() {
                            return nlua_fast_api_disabled_error(lstate, c"nvim_buf_set_keymap");
                        }
                        if nlua_gettop(lstate) == 5
                            && let Err(e) = nlua_pop_keydict(
                                lstate,
                                &mut arg5,
                                Some(key_dict_keymap_get_field),
                                &mut err_param,
                            )
                        {
                            err = e;
                            break 'exit_1;
                        }
                        arg4 = match nlua_pop_string(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"rhs");
                                break 'exit_1;
                            }
                        };
                        arg3 = match nlua_pop_string(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"lhs");
                                break 'exit_2;
                            }
                        };
                        arg2 = match nlua_pop_string(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"mode");
                                break 'exit_3;
                            }
                        };
                        arg1 = match nlua_pop_Buffer(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"buf");
                                break 'exit_4;
                            }
                        };
                        let save_active_lstate = active_lstate();
                        set_active_lstate(lstate);
                        if let Err(e) = nvim_buf_set_keymap(
                            LUA_INTERNAL_CALL,
                            arg1,
                            arg2,
                            arg3,
                            arg4,
                            &mut arg5,
                        ) {
                            err = e;
                        }
                        set_active_lstate(save_active_lstate);
                    }
                }
            }
        }
        api_luarefs_free_keydict(&arg5, &KEYMAP_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_buf_del_keymap(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg4: KeyDictKeymapDel = Default::default();
    let arg3: NvimString;
    let arg2: NvimString;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                'exit_3: {
                    if nlua_gettop(lstate) < 3 || nlua_gettop(lstate) > 4 {
                        err = api_error_str(
                            ErrorType::ErrorTypeValidation,
                            c"Expected 3 to 4 arguments",
                        );
                        break 'exit_0;
                    }
                    if !nlua_is_deferred_safe() {
                        return nlua_fast_api_disabled_error(lstate, c"nvim_buf_del_keymap");
                    }
                    if nlua_gettop(lstate) == 4
                        && let Err(e) = nlua_pop_keydict(
                            lstate,
                            &mut arg4,
                            Some(key_dict_keymap_del_get_field),
                            &mut err_param,
                        )
                    {
                        err = e;
                        break 'exit_1;
                    }
                    arg3 = match nlua_pop_string(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"lhs");
                            break 'exit_1;
                        }
                    };
                    arg2 = match nlua_pop_string(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"mode");
                            break 'exit_2;
                        }
                    };
                    arg1 = match nlua_pop_Buffer(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"buf");
                            break 'exit_3;
                        }
                    };
                    let save_active_lstate = active_lstate();
                    set_active_lstate(lstate);
                    if let Err(e) =
                        nvim_buf_del_keymap(LUA_INTERNAL_CALL, arg1, arg2, arg3, &mut arg4)
                    {
                        err = e;
                    }
                    set_active_lstate(save_active_lstate);
                }
            }
        }
        api_luarefs_free_keydict(&arg4, &KEYMAP_DEL_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_buf_set_var(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg3: Object;
    let arg2: NvimString;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) != 3 {
                    err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim_buf_set_var");
                }
                arg3 = match nlua_pop_object(lstate, true) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"value");
                        break 'exit_0;
                    }
                };
                arg2 = match nlua_pop_string(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"name");
                        break 'exit_1;
                    }
                };
                arg1 = match nlua_pop_Buffer(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"buf");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                if let Err(e) = nvim_buf_set_var(arg1, arg2, arg3.clone()) {
                    err = e;
                }
                set_active_lstate(save_active_lstate);
            }
        }
        api_luarefs_free_object(arg3);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_buf_del_var(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: NvimString;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_buf_del_var");
            }
            arg2 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Buffer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"buf");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_buf_del_var(arg1, arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_buf_get_name(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Buffer;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_buf_get_name");
        }
        arg1 = match nlua_pop_Buffer(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"buf");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_buf_get_name(arg1) {
            Ok(ret) => nlua_push_string(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_set_name(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: NvimString;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_buf_set_name");
            }
            arg2 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Buffer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"buf");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_buf_set_name(arg1, arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_buf_is_loaded(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Buffer;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_buf_is_loaded");
        }
        arg1 = match nlua_pop_Buffer(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"buf");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_buf_is_loaded(arg1);
        nlua_push_boolean(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_delete(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictBufDelete = Default::default();
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) < 1 || nlua_gettop(lstate) > 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 to 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_buf_delete");
            }
            if text_locked() {
                err = api_error_str(ErrorType::ErrorTypeException, get_text_locked_msg());
                break 'exit_0;
            }
            if nlua_gettop(lstate) == 2
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg2,
                    Some(key_dict_buf_delete_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            arg1 = match nlua_pop_Buffer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"buf");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_buf_delete(arg1, &mut arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg2, &BUF_DELETE_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_buf_is_valid(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Buffer;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_buf_is_valid");
        }
        arg1 = match nlua_pop_Buffer(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"buf");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_buf_is_valid(arg1);
        nlua_push_boolean(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_del_mark(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: NvimString;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_buf_del_mark");
            }
            arg2 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Buffer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"buf");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_buf_del_mark(arg1, arg2) {
                Ok(ret) => nlua_push_boolean(
                    lstate,
                    ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_set_mark(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg5: KeyDictEmpty = Default::default();
    let arg4: Integer;
    let arg3: Integer;
    let arg2: NvimString;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                'exit_3: {
                    'exit_4: {
                        if nlua_gettop(lstate) < 4 || nlua_gettop(lstate) > 5 {
                            err = api_error_str(
                                ErrorType::ErrorTypeValidation,
                                c"Expected 4 to 5 arguments",
                            );
                            break 'exit_0;
                        }
                        if !nlua_is_deferred_safe() {
                            return nlua_fast_api_disabled_error(lstate, c"nvim_buf_set_mark");
                        }
                        if nlua_gettop(lstate) == 5
                            && let Err(e) = nlua_pop_keydict(
                                lstate,
                                &mut arg5,
                                Some(key_dict_empty_get_field),
                                &mut err_param,
                            )
                        {
                            err = e;
                            break 'exit_1;
                        }
                        arg4 = match nlua_pop_integer(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"col");
                                break 'exit_1;
                            }
                        };
                        arg3 = match nlua_pop_integer(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"line");
                                break 'exit_2;
                            }
                        };
                        arg2 = match nlua_pop_string(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"name");
                                break 'exit_3;
                            }
                        };
                        arg1 = match nlua_pop_Buffer(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"buf");
                                break 'exit_4;
                            }
                        };
                        let save_active_lstate = active_lstate();
                        set_active_lstate(lstate);
                        match nvim_buf_set_mark(arg1, arg2, arg3, arg4, &mut arg5) {
                            Ok(ret) => nlua_push_boolean(
                                lstate,
                                ret,
                                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                            ),
                            Err(e) => err = e,
                        }
                        set_active_lstate(save_active_lstate);
                    }
                }
            }
        }
        api_luarefs_free_keydict(&arg5, &EMPTY_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_get_mark(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: NvimString;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_buf_get_mark");
            }
            arg2 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Buffer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"buf");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_buf_get_mark(arg1, arg2) {
                Ok(ret) => nlua_push_array(
                    lstate,
                    ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_call(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: LuaRef;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_buf_call");
            }
            arg2 = nlua_pop_lua_ref(lstate);
            arg1 = match nlua_pop_Buffer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"buf");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_buf_call(arg1, arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
        api_free_luaref(arg2);
    }
    nlua_finish_api_call(lstate, err, err_param, -1)
}

extern "C-unwind" fn nlua_api_nvim_buf_stats(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Buffer;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim__buf_stats");
        }
        arg1 = match nlua_pop_Buffer(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"buf");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_buf_stats(arg1) {
            Ok(ret) => nlua_push_dict(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_parse_cmd(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictEmpty = Default::default();
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) < 1 || nlua_gettop(lstate) > 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 to 2 arguments");
                break 'exit_0;
            }
            if nlua_gettop(lstate) == 2
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg2,
                    Some(key_dict_empty_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            arg1 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"str");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_parse_cmd(arg1, &mut arg2) {
                Ok(ret) => nlua_push_keydict(lstate, &ret, &CMD_TABLE),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg2, &EMPTY_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_cmd(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictCmdOpts = Default::default();
    let mut arg1: KeyDictCmd = Default::default();
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) < 1 || nlua_gettop(lstate) > 2 {
                    err =
                        api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 to 2 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim_cmd");
                }
                if nlua_gettop(lstate) == 2
                    && let Err(e) = nlua_pop_keydict(
                        lstate,
                        &mut arg2,
                        Some(key_dict_cmd_opts_get_field),
                        &mut err_param,
                    )
                {
                    err = e;
                    break 'exit_1;
                }
                if let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg1,
                    Some(key_dict_cmd_get_field),
                    &mut err_param,
                ) {
                    err = e;
                    break 'exit_2;
                }
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                match nvim_cmd(LUA_INTERNAL_CALL, &mut arg1, &mut arg2) {
                    Ok(ret) => nlua_push_string(
                        lstate,
                        ret,
                        K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                    ),
                    Err(e) => err = e,
                }
                set_active_lstate(save_active_lstate);
            }
            api_luarefs_free_keydict(&arg1, &CMD_TABLE);
        }
        api_luarefs_free_keydict(&arg2, &CMD_OPTS_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_create_user_command(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg3: KeyDictUserCommand = Default::default();
    let arg2: Object;
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) < 2 || nlua_gettop(lstate) > 3 {
                    err =
                        api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 to 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim_create_user_command");
                }
                if nlua_gettop(lstate) == 3
                    && let Err(e) = nlua_pop_keydict(
                        lstate,
                        &mut arg3,
                        Some(key_dict_user_command_get_field),
                        &mut err_param,
                    )
                {
                    err = e;
                    break 'exit_1;
                }
                arg2 = match nlua_pop_object(lstate, true) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"cmd");
                        break 'exit_1;
                    }
                };
                arg1 = match nlua_pop_string(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"name");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                if let Err(e) =
                    nvim_create_user_command(LUA_INTERNAL_CALL, arg1, arg2.clone(), &mut arg3)
                {
                    err = e;
                }
                set_active_lstate(save_active_lstate);
            }
            api_luarefs_free_object(arg2);
        }
        api_luarefs_free_keydict(&arg3, &USER_COMMAND_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_del_user_command(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_del_user_command");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"name");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        if let Err(e) = nvim_del_user_command(arg1) {
            err = e;
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_buf_create_user_command(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg4: KeyDictUserCommand = Default::default();
    let arg3: Object;
    let arg2: NvimString;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                'exit_3: {
                    if nlua_gettop(lstate) < 3 || nlua_gettop(lstate) > 4 {
                        err = api_error_str(
                            ErrorType::ErrorTypeValidation,
                            c"Expected 3 to 4 arguments",
                        );
                        break 'exit_0;
                    }
                    if !nlua_is_deferred_safe() {
                        return nlua_fast_api_disabled_error(
                            lstate,
                            c"nvim_buf_create_user_command",
                        );
                    }
                    if nlua_gettop(lstate) == 4
                        && let Err(e) = nlua_pop_keydict(
                            lstate,
                            &mut arg4,
                            Some(key_dict_user_command_get_field),
                            &mut err_param,
                        )
                    {
                        err = e;
                        break 'exit_1;
                    }
                    arg3 = match nlua_pop_object(lstate, true) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"cmd");
                            break 'exit_1;
                        }
                    };
                    arg2 = match nlua_pop_string(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"name");
                            break 'exit_2;
                        }
                    };
                    arg1 = match nlua_pop_Buffer(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"buf");
                            break 'exit_3;
                        }
                    };
                    let save_active_lstate = active_lstate();
                    set_active_lstate(lstate);
                    if let Err(e) = nvim_buf_create_user_command(
                        LUA_INTERNAL_CALL,
                        arg1,
                        arg2,
                        arg3.clone(),
                        &mut arg4,
                    ) {
                        err = e;
                    }
                    set_active_lstate(save_active_lstate);
                }
            }
            api_luarefs_free_object(arg3);
        }
        api_luarefs_free_keydict(&arg4, &USER_COMMAND_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_buf_del_user_command(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: NvimString;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_buf_del_user_command");
            }
            arg2 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Buffer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"buf");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_buf_del_user_command(arg1, arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_get_commands(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg1: KeyDictGetCommands = Default::default();
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) > 1 {
                err = api_error_str(
                    ErrorType::ErrorTypeValidation,
                    c"Expected at most 1 argument",
                );
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_get_commands");
            }
            if nlua_gettop(lstate) == 1
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg1,
                    Some(key_dict_get_commands_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_get_commands(&mut arg1) {
                Ok(ret) => nlua_push_dict(
                    lstate,
                    ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg1, &GET_COMMANDS_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_get_commands(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictGetCommands = Default::default();
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) < 1 || nlua_gettop(lstate) > 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 to 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_buf_get_commands");
            }
            if nlua_gettop(lstate) == 2
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg2,
                    Some(key_dict_get_commands_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            arg1 = match nlua_pop_Buffer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"buf");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_buf_get_commands(arg1, &mut arg2) {
                Ok(ret) => nlua_push_dict(
                    lstate,
                    ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg2, &GET_COMMANDS_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_exec(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Boolean;
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_exec");
            }
            arg2 = nlua_pop_boolean(lstate);
            arg1 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"src");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_exec(LUA_INTERNAL_CALL, arg1, arg2) {
                Ok(ret) => {
                    nlua_push_string(
                        lstate,
                        ret.clone(),
                        K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                    );
                    api_free_string(ret);
                }
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_command_output(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_command_output");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"command");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_command_output(LUA_INTERNAL_CALL, arg1) {
            Ok(ret) => {
                nlua_push_string(
                    lstate,
                    ret.clone(),
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                );
                api_free_string(ret);
            }
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_get_number(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Buffer;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_buf_get_number");
        }
        arg1 = match nlua_pop_Buffer(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"buffer");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_buf_get_number(arg1) {
            Ok(ret) => nlua_push_integer(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_clear_highlight(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg4: Integer;
    let arg3: Integer;
    let arg2: Integer;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                'exit_3: {
                    if nlua_gettop(lstate) != 4 {
                        err =
                            api_error_str(ErrorType::ErrorTypeValidation, c"Expected 4 arguments");
                        break 'exit_0;
                    }
                    if !nlua_is_deferred_safe() {
                        return nlua_fast_api_disabled_error(lstate, c"nvim_buf_clear_highlight");
                    }
                    arg4 = match nlua_pop_integer(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"line_end");
                            break 'exit_0;
                        }
                    };
                    arg3 = match nlua_pop_integer(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"line_start");
                            break 'exit_1;
                        }
                    };
                    arg2 = match nlua_pop_integer(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"ns_id");
                            break 'exit_2;
                        }
                    };
                    arg1 = match nlua_pop_Buffer(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"buffer");
                            break 'exit_3;
                        }
                    };
                    let save_active_lstate = active_lstate();
                    set_active_lstate(lstate);
                    if let Err(e) = nvim_buf_clear_highlight(arg1, arg2, arg3, arg4) {
                        err = e;
                    }
                    set_active_lstate(save_active_lstate);
                }
            }
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_buf_add_highlight(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg6: Integer;
    let arg5: Integer;
    let arg4: Integer;
    let arg3: NvimString;
    let arg2: Integer;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                'exit_3: {
                    'exit_4: {
                        'exit_5: {
                            if nlua_gettop(lstate) != 6 {
                                err = api_error_str(
                                    ErrorType::ErrorTypeValidation,
                                    c"Expected 6 arguments",
                                );
                                break 'exit_0;
                            }
                            if !nlua_is_deferred_safe() {
                                return nlua_fast_api_disabled_error(
                                    lstate,
                                    c"nvim_buf_add_highlight",
                                );
                            }
                            arg6 = match nlua_pop_integer(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"col_end");
                                    break 'exit_0;
                                }
                            };
                            arg5 = match nlua_pop_integer(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"col_start");
                                    break 'exit_1;
                                }
                            };
                            arg4 = match nlua_pop_integer(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"line");
                                    break 'exit_2;
                                }
                            };
                            arg3 = match nlua_pop_string(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"hl_group");
                                    break 'exit_3;
                                }
                            };
                            arg2 = match nlua_pop_integer(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"ns_id");
                                    break 'exit_4;
                                }
                            };
                            arg1 = match nlua_pop_Buffer(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"buffer");
                                    break 'exit_5;
                                }
                            };
                            let save_active_lstate = active_lstate();
                            set_active_lstate(lstate);
                            match nvim_buf_add_highlight(arg1, arg2, arg3, arg4, arg5, arg6) {
                                Ok(ret) => nlua_push_integer(
                                    lstate,
                                    ret,
                                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                                ),
                                Err(e) => err = e,
                            }
                            set_active_lstate(save_active_lstate);
                        }
                    }
                }
            }
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_set_virtual_text(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg5: KeyDictEmpty = Default::default();
    let arg4: Array;
    let arg3: Integer;
    let arg2: Integer;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                'exit_3: {
                    'exit_4: {
                        if nlua_gettop(lstate) < 4 || nlua_gettop(lstate) > 5 {
                            err = api_error_str(
                                ErrorType::ErrorTypeValidation,
                                c"Expected 4 to 5 arguments",
                            );
                            break 'exit_0;
                        }
                        if !nlua_is_deferred_safe() {
                            return nlua_fast_api_disabled_error(
                                lstate,
                                c"nvim_buf_set_virtual_text",
                            );
                        }
                        if nlua_gettop(lstate) == 5
                            && let Err(e) = nlua_pop_keydict(
                                lstate,
                                &mut arg5,
                                Some(key_dict_empty_get_field),
                                &mut err_param,
                            )
                        {
                            err = e;
                            break 'exit_1;
                        }
                        arg4 = match nlua_pop_array(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"chunks");
                                break 'exit_1;
                            }
                        };
                        arg3 = match nlua_pop_integer(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"line");
                                break 'exit_2;
                            }
                        };
                        arg2 = match nlua_pop_integer(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"src_id");
                                break 'exit_3;
                            }
                        };
                        arg1 = match nlua_pop_Buffer(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"buffer");
                                break 'exit_4;
                            }
                        };
                        let save_active_lstate = active_lstate();
                        set_active_lstate(lstate);
                        match nvim_buf_set_virtual_text(arg1, arg2, arg3, arg4, &mut arg5) {
                            Ok(ret) => nlua_push_integer(
                                lstate,
                                ret,
                                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                            ),
                            Err(e) => err = e,
                        }
                        set_active_lstate(save_active_lstate);
                    }
                }
            }
        }
        api_luarefs_free_keydict(&arg5, &EMPTY_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_hl_by_id(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Boolean;
    let arg1: Integer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_get_hl_by_id");
            }
            arg2 = nlua_pop_boolean(lstate);
            arg1 = match nlua_pop_integer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"hl_id");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_get_hl_by_id(arg1, arg2) {
                Ok(ret) => nlua_push_dict(
                    lstate,
                    ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_hl_by_name(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Boolean;
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_get_hl_by_name");
            }
            arg2 = nlua_pop_boolean(lstate);
            arg1 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_get_hl_by_name(arg1, arg2) {
                Ok(ret) => nlua_push_dict(
                    lstate,
                    ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_option_info(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_get_option_info");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"name");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_get_option_info(arg1) {
            Ok(ret) => nlua_push_dict(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_set_option(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Object;
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_set_option");
            }
            arg2 = match nlua_pop_object(lstate, true) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"value");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_set_option(LUA_INTERNAL_CALL, arg1, arg2.clone()) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_object(arg2);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_get_option(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_get_option");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"name");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_get_option(arg1) {
            Ok(mut ret) => {
                nlua_push_object(
                    lstate,
                    &mut ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                );
                api_free_object(ret);
            }
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_get_option(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: NvimString;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_buf_get_option");
            }
            arg2 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Buffer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"buffer");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_buf_get_option(arg1, arg2) {
                Ok(mut ret) => {
                    nlua_push_object(
                        lstate,
                        &mut ret,
                        K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                    );
                    api_free_object(ret);
                }
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_set_option(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg3: Object;
    let arg2: NvimString;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) != 3 {
                    err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim_buf_set_option");
                }
                arg3 = match nlua_pop_object(lstate, true) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"value");
                        break 'exit_0;
                    }
                };
                arg2 = match nlua_pop_string(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"name");
                        break 'exit_1;
                    }
                };
                arg1 = match nlua_pop_Buffer(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"buffer");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                if let Err(e) = nvim_buf_set_option(LUA_INTERNAL_CALL, arg1, arg2, arg3.clone()) {
                    err = e;
                }
                set_active_lstate(save_active_lstate);
            }
        }
        api_luarefs_free_object(arg3);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_win_get_option(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: NvimString;
    let arg1: Window;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_win_get_option");
            }
            arg2 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Window(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"window");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_win_get_option(arg1, arg2) {
                Ok(mut ret) => {
                    nlua_push_object(
                        lstate,
                        &mut ret,
                        K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                    );
                    api_free_object(ret);
                }
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_win_set_option(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg3: Object;
    let arg2: NvimString;
    let arg1: Window;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) != 3 {
                    err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim_win_set_option");
                }
                arg3 = match nlua_pop_object(lstate, true) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"value");
                        break 'exit_0;
                    }
                };
                arg2 = match nlua_pop_string(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"name");
                        break 'exit_1;
                    }
                };
                arg1 = match nlua_pop_Window(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"window");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                if let Err(e) = nvim_win_set_option(LUA_INTERNAL_CALL, arg1, arg2, arg3.clone()) {
                    err = e;
                }
                set_active_lstate(save_active_lstate);
            }
        }
        api_luarefs_free_object(arg3);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_out_write(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_out_write");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"str");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        nvim_out_write(arg1);
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_err_write(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_err_write");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"str");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        nvim_err_write(arg1);
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_err_writeln(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_err_writeln");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"str");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        nvim_err_writeln(arg1);
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_notify(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg3: Dict;
    let arg2: Integer;
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) != 3 {
                    err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim_notify");
                }
                arg3 = match nlua_pop_dict(lstate, false) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"opts");
                        break 'exit_0;
                    }
                };
                arg2 = match nlua_pop_integer(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"log_level");
                        break 'exit_1;
                    }
                };
                arg1 = match nlua_pop_string(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"msg");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                match nvim_notify(arg1, arg2, arg3) {
                    Ok(mut ret) => nlua_push_object(
                        lstate,
                        &mut ret,
                        K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                    ),
                    Err(e) => err = e,
                }
                set_active_lstate(save_active_lstate);
            }
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_win_set_height(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Integer;
    let arg1: Window;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_win_set_height");
            }
            arg2 = match nlua_pop_integer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"height");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Window(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"win");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_win_set_height(arg1, arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_win_set_width(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Integer;
    let arg1: Window;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_win_set_width");
            }
            arg2 = match nlua_pop_integer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"width");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Window(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"win");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_win_set_width(arg1, arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_create_namespace(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_create_namespace");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"name");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_create_namespace(arg1);
        nlua_push_integer(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_namespaces(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    'exit_0: {
        if nlua_gettop(lstate) != 0 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 0 arguments");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_get_namespaces");
        }
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_get_namespaces();
        nlua_push_dict(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_get_extmark_by_id(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg4: KeyDictGetExtmark = Default::default();
    let arg3: Integer;
    let arg2: Integer;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                'exit_3: {
                    if nlua_gettop(lstate) < 3 || nlua_gettop(lstate) > 4 {
                        err = api_error_str(
                            ErrorType::ErrorTypeValidation,
                            c"Expected 3 to 4 arguments",
                        );
                        break 'exit_0;
                    }
                    if !nlua_is_deferred_safe() {
                        return nlua_fast_api_disabled_error(lstate, c"nvim_buf_get_extmark_by_id");
                    }
                    if nlua_gettop(lstate) == 4
                        && let Err(e) = nlua_pop_keydict(
                            lstate,
                            &mut arg4,
                            Some(key_dict_get_extmark_get_field),
                            &mut err_param,
                        )
                    {
                        err = e;
                        break 'exit_1;
                    }
                    arg3 = match nlua_pop_integer(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"id");
                            break 'exit_1;
                        }
                    };
                    arg2 = match nlua_pop_integer(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"ns_id");
                            break 'exit_2;
                        }
                    };
                    arg1 = match nlua_pop_Buffer(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"buf");
                            break 'exit_3;
                        }
                    };
                    let save_active_lstate = active_lstate();
                    set_active_lstate(lstate);
                    match nvim_buf_get_extmark_by_id(arg1, arg2, arg3, &mut arg4) {
                        Ok(ret) => nlua_push_array(
                            lstate,
                            ret,
                            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                        ),
                        Err(e) => err = e,
                    }
                    set_active_lstate(save_active_lstate);
                }
            }
        }
        api_luarefs_free_keydict(&arg4, &GET_EXTMARK_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_get_extmarks(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg5: KeyDictGetExtmarks = Default::default();
    let arg4: Object;
    let arg3: Object;
    let arg2: Integer;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                'exit_3: {
                    'exit_4: {
                        if nlua_gettop(lstate) < 4 || nlua_gettop(lstate) > 5 {
                            err = api_error_str(
                                ErrorType::ErrorTypeValidation,
                                c"Expected 4 to 5 arguments",
                            );
                            break 'exit_0;
                        }
                        if !nlua_is_deferred_safe() {
                            return nlua_fast_api_disabled_error(lstate, c"nvim_buf_get_extmarks");
                        }
                        if nlua_gettop(lstate) == 5
                            && let Err(e) = nlua_pop_keydict(
                                lstate,
                                &mut arg5,
                                Some(key_dict_get_extmarks_get_field),
                                &mut err_param,
                            )
                        {
                            err = e;
                            break 'exit_1;
                        }
                        arg4 = match nlua_pop_object(lstate, true) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"end");
                                break 'exit_1;
                            }
                        };
                        arg3 = match nlua_pop_object(lstate, true) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"start");
                                break 'exit_2;
                            }
                        };
                        arg2 = match nlua_pop_integer(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"ns_id");
                                break 'exit_3;
                            }
                        };
                        arg1 = match nlua_pop_Buffer(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"buf");
                                break 'exit_4;
                            }
                        };
                        let save_active_lstate = active_lstate();
                        set_active_lstate(lstate);
                        match nvim_buf_get_extmarks(
                            arg1,
                            arg2,
                            arg3.clone(),
                            arg4.clone(),
                            &mut arg5,
                        ) {
                            Ok(ret) => nlua_push_array(
                                lstate,
                                ret,
                                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                            ),
                            Err(e) => err = e,
                        }
                        set_active_lstate(save_active_lstate);
                    }
                }
                api_luarefs_free_object(arg3);
            }
            api_luarefs_free_object(arg4);
        }
        api_luarefs_free_keydict(&arg5, &GET_EXTMARKS_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_set_extmark(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg5: KeyDictSetExtmark = Default::default();
    let arg4: Integer;
    let arg3: Integer;
    let arg2: Integer;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                'exit_3: {
                    'exit_4: {
                        if nlua_gettop(lstate) < 4 || nlua_gettop(lstate) > 5 {
                            err = api_error_str(
                                ErrorType::ErrorTypeValidation,
                                c"Expected 4 to 5 arguments",
                            );
                            break 'exit_0;
                        }
                        if !nlua_is_deferred_safe() {
                            return nlua_fast_api_disabled_error(lstate, c"nvim_buf_set_extmark");
                        }
                        if nlua_gettop(lstate) == 5
                            && let Err(e) = nlua_pop_keydict(
                                lstate,
                                &mut arg5,
                                Some(key_dict_set_extmark_get_field),
                                &mut err_param,
                            )
                        {
                            err = e;
                            break 'exit_1;
                        }
                        arg4 = match nlua_pop_integer(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"col");
                                break 'exit_1;
                            }
                        };
                        arg3 = match nlua_pop_integer(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"line");
                                break 'exit_2;
                            }
                        };
                        arg2 = match nlua_pop_integer(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"ns_id");
                                break 'exit_3;
                            }
                        };
                        arg1 = match nlua_pop_Buffer(lstate) {
                            Ok(v) => v,
                            Err(e) => {
                                err = e;
                                err_param = Some(c"buf");
                                break 'exit_4;
                            }
                        };
                        let save_active_lstate = active_lstate();
                        set_active_lstate(lstate);
                        match nvim_buf_set_extmark(arg1, arg2, arg3, arg4, &mut arg5) {
                            Ok(ret) => nlua_push_integer(
                                lstate,
                                ret,
                                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                            ),
                            Err(e) => err = e,
                        }
                        set_active_lstate(save_active_lstate);
                    }
                }
            }
        }
        api_luarefs_free_keydict(&arg5, &SET_EXTMARK_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_del_extmark(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg3: Integer;
    let arg2: Integer;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) != 3 {
                    err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim_buf_del_extmark");
                }
                arg3 = match nlua_pop_integer(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"id");
                        break 'exit_0;
                    }
                };
                arg2 = match nlua_pop_integer(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"ns_id");
                        break 'exit_1;
                    }
                };
                arg1 = match nlua_pop_Buffer(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"buf");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                match nvim_buf_del_extmark(arg1, arg2, arg3) {
                    Ok(ret) => nlua_push_boolean(
                        lstate,
                        ret,
                        K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                    ),
                    Err(e) => err = e,
                }
                set_active_lstate(save_active_lstate);
            }
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_buf_clear_namespace(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg4: Integer;
    let arg3: Integer;
    let arg2: Integer;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                'exit_3: {
                    if nlua_gettop(lstate) != 4 {
                        err =
                            api_error_str(ErrorType::ErrorTypeValidation, c"Expected 4 arguments");
                        break 'exit_0;
                    }
                    if !nlua_is_deferred_safe() {
                        return nlua_fast_api_disabled_error(lstate, c"nvim_buf_clear_namespace");
                    }
                    arg4 = match nlua_pop_integer(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"line_end");
                            break 'exit_0;
                        }
                    };
                    arg3 = match nlua_pop_integer(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"line_start");
                            break 'exit_1;
                        }
                    };
                    arg2 = match nlua_pop_integer(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"ns_id");
                            break 'exit_2;
                        }
                    };
                    arg1 = match nlua_pop_Buffer(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"buf");
                            break 'exit_3;
                        }
                    };
                    let save_active_lstate = active_lstate();
                    set_active_lstate(lstate);
                    if let Err(e) = nvim_buf_clear_namespace(arg1, arg2, arg3, arg4) {
                        err = e;
                    }
                    set_active_lstate(save_active_lstate);
                }
            }
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_set_decoration_provider(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictSetDecorationProvider = Default::default();
    let arg1: Integer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) < 1 || nlua_gettop(lstate) > 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 to 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_set_decoration_provider");
            }
            if nlua_gettop(lstate) == 2
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg2,
                    Some(key_dict_set_decoration_provider_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            arg1 = match nlua_pop_integer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"ns_id");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_set_decoration_provider(arg1, &mut arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg2, &SET_DECORATION_PROVIDER_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_buf_set_conceal_provider(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Boolean;
    let arg1: Buffer;
    'exit_0: {
        if nlua_gettop(lstate) != 2 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim__buf_set_conceal_provider");
        }
        arg2 = nlua_pop_boolean(lstate);
        arg1 = match nlua_pop_Buffer(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"buf");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        if let Err(e) = nvim_buf_set_conceal_provider(arg1, arg2) {
            err = e;
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_buf_debug_extmarks(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg3: Boolean;
    let arg2: Boolean;
    let arg1: Buffer;
    'exit_0: {
        {
            'exit_2: {
                if nlua_gettop(lstate) != 3 {
                    err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim__buf_debug_extmarks");
                }
                arg3 = nlua_pop_boolean(lstate);
                arg2 = nlua_pop_boolean(lstate);
                arg1 = match nlua_pop_Buffer(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"buf");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                match nvim_buf_debug_extmarks(arg1, arg2, arg3) {
                    Ok(ret) => {
                        nlua_push_string(
                            lstate,
                            ret.clone(),
                            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                        );
                        api_free_string(ret);
                    }
                    Err(e) => err = e,
                }
                set_active_lstate(save_active_lstate);
            }
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_ns_set(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictNsOpts = Default::default();
    let arg1: Integer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) < 1 || nlua_gettop(lstate) > 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 to 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim__ns_set");
            }
            if nlua_gettop(lstate) == 2
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg2,
                    Some(key_dict_ns_opts_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            arg1 = match nlua_pop_integer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"ns_id");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_ns_set(arg1, &mut arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg2, &NS_OPTS_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_ns_get(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Integer;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim__ns_get");
        }
        arg1 = match nlua_pop_integer(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"ns_id");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_ns_get(arg1) {
            Ok(ret) => nlua_push_keydict(lstate, &ret, &NS_OPTS_TABLE),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_option_to_object(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Object;
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim__option_to_object");
            }
            arg2 = match nlua_pop_object(lstate, true) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"value");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_option_to_object(arg1, arg2.clone()) {
                Ok(mut ret) => nlua_push_object(lstate, &mut ret, K_NLUA_PUSH_FREE_REFS_CONST),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_object(arg2);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_option_value(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictOption = Default::default();
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) < 1 || nlua_gettop(lstate) > 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 to 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_get_option_value");
            }
            if nlua_gettop(lstate) == 2
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg2,
                    Some(key_dict_option_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            arg1 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_get_option_value(arg1, &mut arg2) {
                Ok(mut ret) => {
                    nlua_push_object(
                        lstate,
                        &mut ret,
                        K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                    );
                    api_free_object(ret);
                }
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg2, &OPTION_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_set_option_value(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg3: KeyDictOption = Default::default();
    let arg2: Object;
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) < 2 || nlua_gettop(lstate) > 3 {
                    err =
                        api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 to 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim_set_option_value");
                }
                if nlua_gettop(lstate) == 3
                    && let Err(e) = nlua_pop_keydict(
                        lstate,
                        &mut arg3,
                        Some(key_dict_option_get_field),
                        &mut err_param,
                    )
                {
                    err = e;
                    break 'exit_1;
                }
                arg2 = match nlua_pop_object(lstate, true) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"value");
                        break 'exit_1;
                    }
                };
                arg1 = match nlua_pop_string(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"name");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                match nvim_set_option_value(LUA_INTERNAL_CALL, arg1, arg2.clone(), &mut arg3) {
                    Ok(mut ret) => nlua_push_object(
                        lstate,
                        &mut ret,
                        K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                    ),
                    Err(e) => err = e,
                }
                set_active_lstate(save_active_lstate);
            }
            api_luarefs_free_object(arg2);
        }
        api_luarefs_free_keydict(&arg3, &OPTION_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_all_options_info(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    'exit_0: {
        if nlua_gettop(lstate) != 0 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 0 arguments");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_get_all_options_info");
        }
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_get_all_options_info() {
            Ok(ret) => nlua_push_dict(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_option_info2(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictOption = Default::default();
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) < 1 || nlua_gettop(lstate) > 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 to 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_get_option_info2");
            }
            if nlua_gettop(lstate) == 2
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg2,
                    Some(key_dict_option_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            arg1 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_get_option_info2(arg1, &mut arg2) {
                Ok(ret) => nlua_push_dict(lstate, ret, K_NLUA_PUSH_FREE_REFS_CONST),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg2, &OPTION_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_tabpage_list_wins(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Tabpage;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_tabpage_list_wins");
        }
        arg1 = match nlua_pop_Tabpage(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"tabpage");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_tabpage_list_wins(arg1) {
            Ok(ret) => nlua_push_array(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_tabpage_get_var(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: NvimString;
    let arg1: Tabpage;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_tabpage_get_var");
            }
            arg2 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Tabpage(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"tabpage");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_tabpage_get_var(arg1, arg2) {
                Ok(mut ret) => nlua_push_object(
                    lstate,
                    &mut ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_tabpage_set_var(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg3: Object;
    let arg2: NvimString;
    let arg1: Tabpage;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) != 3 {
                    err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim_tabpage_set_var");
                }
                arg3 = match nlua_pop_object(lstate, true) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"value");
                        break 'exit_0;
                    }
                };
                arg2 = match nlua_pop_string(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"name");
                        break 'exit_1;
                    }
                };
                arg1 = match nlua_pop_Tabpage(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"tabpage");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                if let Err(e) = nvim_tabpage_set_var(arg1, arg2, arg3.clone()) {
                    err = e;
                }
                set_active_lstate(save_active_lstate);
            }
        }
        api_luarefs_free_object(arg3);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_tabpage_del_var(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: NvimString;
    let arg1: Tabpage;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_tabpage_del_var");
            }
            arg2 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Tabpage(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"tabpage");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_tabpage_del_var(arg1, arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_tabpage_get_win(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Tabpage;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_tabpage_get_win");
        }
        arg1 = match nlua_pop_Tabpage(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"tabpage");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_tabpage_get_win(arg1) {
            Ok(ret) => nlua_push_Window(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_tabpage_set_win(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Window;
    let arg1: Tabpage;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_tabpage_set_win");
            }
            arg2 = match nlua_pop_Window(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"win");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Tabpage(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"tabpage");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_tabpage_set_win(arg1, arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_tabpage_get_number(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Tabpage;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_tabpage_get_number");
        }
        arg1 = match nlua_pop_Tabpage(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"tabpage");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_tabpage_get_number(arg1) {
            Ok(ret) => nlua_push_integer(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_tabpage_is_valid(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Tabpage;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_tabpage_is_valid");
        }
        arg1 = match nlua_pop_Tabpage(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"tabpage");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_tabpage_is_valid(arg1);
        nlua_push_boolean(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_open_tabpage(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg3: KeyDictTabpageConfig = Default::default();
    let arg2: Boolean;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) != 3 {
                    err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim_open_tabpage");
                }
                if text_locked() {
                    err = api_error_str(ErrorType::ErrorTypeException, get_text_locked_msg());
                    break 'exit_0;
                }
                if let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg3,
                    Some(key_dict_tabpage_config_get_field),
                    &mut err_param,
                ) {
                    err = e;
                    break 'exit_1;
                }
                arg2 = nlua_pop_boolean(lstate);
                arg1 = match nlua_pop_Buffer(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"buf");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                match nvim_open_tabpage(arg1, arg2, &mut arg3) {
                    Ok(ret) => nlua_push_Tabpage(lstate, ret, K_NLUA_PUSH_FREE_REFS_CONST),
                    Err(e) => err = e,
                }
                set_active_lstate(save_active_lstate);
            }
        }
        api_luarefs_free_keydict(&arg3, &TABPAGE_CONFIG_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_ui_send(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_ui_send");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"content");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        if let Err(e) = nvim_ui_send(LUA_INTERNAL_CALL, arg1) {
            err = e;
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_get_hl_id_by_name(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_get_hl_id_by_name");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"name");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_get_hl_id_by_name(arg1) {
            Ok(ret) => nlua_push_integer(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_hl(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictGetHighlight = Default::default();
    let arg1: Integer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) < 1 || nlua_gettop(lstate) > 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 to 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_get_hl");
            }
            if nlua_gettop(lstate) == 2
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg2,
                    Some(key_dict_get_highlight_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            arg1 = match nlua_pop_integer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"ns_id");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_get_hl(arg1, &mut arg2) {
                Ok(ret) => nlua_push_dict(lstate, ret, K_NLUA_PUSH_FREE_REFS_CONST),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg2, &GET_HIGHLIGHT_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_set_hl(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg3: KeyDictHighlight = Default::default();
    let arg2: NvimString;
    let arg1: Integer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) != 3 {
                    err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim_set_hl");
                }
                if let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg3,
                    Some(key_dict_highlight_get_field),
                    &mut err_param,
                ) {
                    err = e;
                    break 'exit_1;
                }
                arg2 = match nlua_pop_string(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"name");
                        break 'exit_1;
                    }
                };
                arg1 = match nlua_pop_integer(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"ns_id");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                if let Err(e) = nvim_set_hl(LUA_INTERNAL_CALL, arg1, arg2, &mut arg3) {
                    err = e;
                }
                set_active_lstate(save_active_lstate);
            }
        }
        api_luarefs_free_keydict(&arg3, &HIGHLIGHT_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_get_hl_ns(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg1: KeyDictGetNs = Default::default();
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) > 1 {
                err = api_error_str(
                    ErrorType::ErrorTypeValidation,
                    c"Expected at most 1 argument",
                );
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_get_hl_ns");
            }
            if nlua_gettop(lstate) == 1
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg1,
                    Some(key_dict_get_ns_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_get_hl_ns(&mut arg1) {
                Ok(ret) => nlua_push_integer(lstate, ret, K_NLUA_PUSH_FREE_REFS_CONST),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg1, &GET_NS_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_set_hl_ns(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Integer;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_set_hl_ns");
        }
        arg1 = match nlua_pop_integer(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"ns_id");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        if let Err(e) = nvim_set_hl_ns(arg1) {
            err = e;
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_set_hl_ns_fast(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Integer;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        arg1 = match nlua_pop_integer(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"ns_id");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        if let Err(e) = nvim_set_hl_ns_fast(arg1) {
            err = e;
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_feedkeys(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg3: Boolean;
    let arg2: NvimString;
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) != 3 {
                    err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim_feedkeys");
                }
                arg3 = nlua_pop_boolean(lstate);
                arg2 = match nlua_pop_string(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"mode");
                        break 'exit_1;
                    }
                };
                arg1 = match nlua_pop_string(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"keys");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                nvim_feedkeys(arg1, arg2, arg3);
                set_active_lstate(save_active_lstate);
            }
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_input(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"keys");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_input(LUA_INTERNAL_CALL, arg1);
        nlua_push_integer(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_input_mouse(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg6: Integer;
    let arg5: Integer;
    let arg4: Integer;
    let arg3: NvimString;
    let arg2: NvimString;
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                'exit_3: {
                    'exit_4: {
                        'exit_5: {
                            if nlua_gettop(lstate) != 6 {
                                err = api_error_str(
                                    ErrorType::ErrorTypeValidation,
                                    c"Expected 6 arguments",
                                );
                                break 'exit_0;
                            }
                            arg6 = match nlua_pop_integer(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"col");
                                    break 'exit_0;
                                }
                            };
                            arg5 = match nlua_pop_integer(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"row");
                                    break 'exit_1;
                                }
                            };
                            arg4 = match nlua_pop_integer(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"grid");
                                    break 'exit_2;
                                }
                            };
                            arg3 = match nlua_pop_string(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"modifier");
                                    break 'exit_3;
                                }
                            };
                            arg2 = match nlua_pop_string(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"action");
                                    break 'exit_4;
                                }
                            };
                            arg1 = match nlua_pop_string(lstate) {
                                Ok(v) => v,
                                Err(e) => {
                                    err = e;
                                    err_param = Some(c"button");
                                    break 'exit_5;
                                }
                            };
                            let save_active_lstate = active_lstate();
                            set_active_lstate(lstate);
                            if let Err(e) = nvim_input_mouse(arg1, arg2, arg3, arg4, arg5, arg6) {
                                err = e;
                            }
                            set_active_lstate(save_active_lstate);
                        }
                    }
                }
            }
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_replace_termcodes(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg4: Boolean;
    let arg3: Boolean;
    let arg2: Boolean;
    let arg1: NvimString;
    'exit_0: {
        {
            {
                'exit_3: {
                    if nlua_gettop(lstate) != 4 {
                        err =
                            api_error_str(ErrorType::ErrorTypeValidation, c"Expected 4 arguments");
                        break 'exit_0;
                    }
                    arg4 = nlua_pop_boolean(lstate);
                    arg3 = nlua_pop_boolean(lstate);
                    arg2 = nlua_pop_boolean(lstate);
                    arg1 = match nlua_pop_string(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"str");
                            break 'exit_3;
                        }
                    };
                    let save_active_lstate = active_lstate();
                    set_active_lstate(lstate);
                    let ret = nvim_replace_termcodes(arg1, arg2, arg3, arg4);
                    nlua_push_string(
                        lstate,
                        ret.clone(),
                        K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                    );
                    set_active_lstate(save_active_lstate);
                    api_free_string(ret);
                }
            }
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_strwidth(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_strwidth");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"text");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_strwidth(arg1) {
            Ok(ret) => nlua_push_integer(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_list_runtime_paths(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    'exit_0: {
        if nlua_gettop(lstate) != 0 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 0 arguments");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_list_runtime_paths");
        }
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_list_runtime_paths() {
            Ok(ret) => nlua_push_array(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_runtime_inspect(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    'exit_0: {
        if nlua_gettop(lstate) != 0 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 0 arguments");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim__runtime_inspect");
        }
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_runtime_inspect();
        nlua_push_array(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_runtime_file(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Boolean;
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            arg2 = nlua_pop_boolean(lstate);
            arg1 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_get_runtime_file(arg1, arg2) {
                Ok(ret) => nlua_push_array(
                    lstate,
                    ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_lib_dir(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    'exit_0: {
        if nlua_gettop(lstate) != 0 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 0 arguments");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim__get_lib_dir");
        }
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_get_lib_dir();
        nlua_push_string(
            lstate,
            ret.clone(),
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
        api_free_string(ret);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_runtime(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg3: KeyDictRuntime = Default::default();
    let arg2: Boolean;
    let arg1: Array;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) < 2 || nlua_gettop(lstate) > 3 {
                    err =
                        api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 to 3 arguments");
                    break 'exit_0;
                }
                if nlua_gettop(lstate) == 3
                    && let Err(e) = nlua_pop_keydict(
                        lstate,
                        &mut arg3,
                        Some(key_dict_runtime_get_field),
                        &mut err_param,
                    )
                {
                    err = e;
                    break 'exit_1;
                }
                arg2 = nlua_pop_boolean(lstate);
                arg1 = match nlua_pop_array(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"pat");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                match nvim_get_runtime(arg1, arg2, &mut arg3) {
                    Ok(ret) => nlua_push_array(
                        lstate,
                        ret,
                        K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                    ),
                    Err(e) => err = e,
                }
                set_active_lstate(save_active_lstate);
            }
        }
        api_luarefs_free_keydict(&arg3, &RUNTIME_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_set_current_dir(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_set_current_dir");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"dir");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        if let Err(e) = nvim_set_current_dir(arg1) {
            err = e;
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_get_current_line(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    'exit_0: {
        if nlua_gettop(lstate) != 0 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 0 arguments");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_get_current_line");
        }
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_get_current_line() {
            Ok(ret) => nlua_push_string(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_set_current_line(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_set_current_line");
        }
        if text_locked() {
            err = api_error_str(ErrorType::ErrorTypeException, get_text_locked_msg());
            break 'exit_0;
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"line");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        if let Err(e) = nvim_set_current_line(arg1) {
            err = e;
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_del_current_line(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    'exit_0: {
        if nlua_gettop(lstate) != 0 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 0 arguments");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_del_current_line");
        }
        if text_locked() {
            err = api_error_str(ErrorType::ErrorTypeException, get_text_locked_msg());
            break 'exit_0;
        }
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        if let Err(e) = nvim_del_current_line() {
            err = e;
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_get_var(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_get_var");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"name");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_get_var(arg1) {
            Ok(mut ret) => nlua_push_object(
                lstate,
                &mut ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_set_var(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Object;
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_set_var");
            }
            arg2 = match nlua_pop_object(lstate, true) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"value");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_set_var(arg1, arg2.clone()) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_object(arg2);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_del_var(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_del_var");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"name");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        if let Err(e) = nvim_del_var(arg1) {
            err = e;
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_get_vvar(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_get_vvar");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"name");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_get_vvar(arg1) {
            Ok(mut ret) => nlua_push_object(
                lstate,
                &mut ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_set_vvar(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Object;
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_set_vvar");
            }
            arg2 = match nlua_pop_object(lstate, true) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"value");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_set_vvar(arg1, arg2.clone()) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_object(arg2);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_echo(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg3: KeyDictEchoOpts = Default::default();
    let arg2: Boolean;
    let arg1: Array;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) < 2 || nlua_gettop(lstate) > 3 {
                    err =
                        api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 to 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim_echo");
                }
                if nlua_gettop(lstate) == 3
                    && let Err(e) = nlua_pop_keydict(
                        lstate,
                        &mut arg3,
                        Some(key_dict_echo_opts_get_field),
                        &mut err_param,
                    )
                {
                    err = e;
                    break 'exit_1;
                }
                arg2 = nlua_pop_boolean(lstate);
                arg1 = match nlua_pop_array(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"chunks");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                match nvim_echo(arg1, arg2, &mut arg3) {
                    Ok(mut ret) => nlua_push_object(
                        lstate,
                        &mut ret,
                        K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                    ),
                    Err(e) => err = e,
                }
                set_active_lstate(save_active_lstate);
            }
        }
        api_luarefs_free_keydict(&arg3, &ECHO_OPTS_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_list_bufs(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    'exit_0: {
        if nlua_gettop(lstate) != 0 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 0 arguments");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_list_bufs");
        }
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_list_bufs();
        nlua_push_array(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_current_buf(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    'exit_0: {
        if nlua_gettop(lstate) != 0 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 0 arguments");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_get_current_buf");
        }
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_get_current_buf();
        nlua_push_Buffer(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_set_current_buf(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Buffer;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_set_current_buf");
        }
        if text_locked() {
            err = api_error_str(ErrorType::ErrorTypeException, get_text_locked_msg());
            break 'exit_0;
        }
        arg1 = match nlua_pop_Buffer(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"buf");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        if let Err(e) = nvim_set_current_buf(arg1) {
            err = e;
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_list_wins(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    'exit_0: {
        if nlua_gettop(lstate) != 0 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 0 arguments");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_list_wins");
        }
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_list_wins();
        nlua_push_array(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_current_win(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    'exit_0: {
        if nlua_gettop(lstate) != 0 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 0 arguments");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_get_current_win");
        }
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_get_current_win();
        nlua_push_Window(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_set_current_win(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Window;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_set_current_win");
        }
        if text_locked() {
            err = api_error_str(ErrorType::ErrorTypeException, get_text_locked_msg());
            break 'exit_0;
        }
        arg1 = match nlua_pop_Window(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"win");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        if let Err(e) = nvim_set_current_win(arg1) {
            err = e;
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_create_buf(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Boolean;
    let arg1: Boolean;
    'exit_0: {
        {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_create_buf");
            }
            arg2 = nlua_pop_boolean(lstate);
            arg1 = nlua_pop_boolean(lstate);
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_create_buf(arg1, arg2) {
                Ok(ret) => nlua_push_Buffer(
                    lstate,
                    ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_open_term(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictOpenTerm = Default::default();
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) < 1 || nlua_gettop(lstate) > 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 to 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_open_term");
            }
            if text_locked() {
                err = api_error_str(ErrorType::ErrorTypeException, get_text_locked_msg());
                break 'exit_0;
            }
            if nlua_gettop(lstate) == 2
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg2,
                    Some(key_dict_open_term_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            arg1 = match nlua_pop_Buffer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"buf");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_open_term(arg1, &mut arg2) {
                Ok(ret) => nlua_push_integer(
                    lstate,
                    ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg2, &OPEN_TERM_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_chan_send(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: NvimString;
    let arg1: Integer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_chan_send");
            }
            arg2 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"data");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_integer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"chan");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_chan_send(arg1, arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_list_tabpages(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    'exit_0: {
        if nlua_gettop(lstate) != 0 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 0 arguments");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_list_tabpages");
        }
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_list_tabpages();
        nlua_push_array(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_current_tabpage(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    'exit_0: {
        if nlua_gettop(lstate) != 0 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 0 arguments");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_get_current_tabpage");
        }
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_get_current_tabpage();
        nlua_push_Tabpage(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_set_current_tabpage(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Tabpage;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_set_current_tabpage");
        }
        if text_locked() {
            err = api_error_str(ErrorType::ErrorTypeException, get_text_locked_msg());
            break 'exit_0;
        }
        arg1 = match nlua_pop_Tabpage(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"tabpage");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        if let Err(e) = nvim_set_current_tabpage(arg1) {
            err = e;
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_paste(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg3: Integer;
    let arg2: Boolean;
    let arg1: NvimString;
    'exit_0: {
        {
            'exit_2: {
                if nlua_gettop(lstate) != 3 {
                    err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim_paste");
                }
                if text_locked() {
                    err = api_error_str(ErrorType::ErrorTypeException, get_text_locked_msg());
                    break 'exit_0;
                }
                arg3 = match nlua_pop_integer(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"phase");
                        break 'exit_0;
                    }
                };
                arg2 = nlua_pop_boolean(lstate);
                arg1 = match nlua_pop_string(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"data");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                match nvim_paste(LUA_INTERNAL_CALL, arg1, arg2, arg3) {
                    Ok(ret) => nlua_push_boolean(
                        lstate,
                        ret,
                        K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                    ),
                    Err(e) => err = e,
                }
                set_active_lstate(save_active_lstate);
            }
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_put(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg4: Boolean;
    let arg3: Boolean;
    let arg2: NvimString;
    let arg1: Object;
    'exit_0: {
        {
            'exit_2: {
                'exit_3: {
                    if nlua_gettop(lstate) != 4 {
                        err =
                            api_error_str(ErrorType::ErrorTypeValidation, c"Expected 4 arguments");
                        break 'exit_0;
                    }
                    if !nlua_is_deferred_safe() {
                        return nlua_fast_api_disabled_error(lstate, c"nvim_put");
                    }
                    if text_locked() {
                        err = api_error_str(ErrorType::ErrorTypeException, get_text_locked_msg());
                        break 'exit_0;
                    }
                    arg4 = nlua_pop_boolean(lstate);
                    arg3 = nlua_pop_boolean(lstate);
                    arg2 = match nlua_pop_string(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"type");
                            break 'exit_2;
                        }
                    };
                    arg1 = match nlua_pop_object(lstate, true) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"lines");
                            break 'exit_3;
                        }
                    };
                    let save_active_lstate = active_lstate();
                    set_active_lstate(lstate);
                    if let Err(e) = nvim_put(arg1.clone(), arg2, arg3, arg4) {
                        err = e;
                    }
                    set_active_lstate(save_active_lstate);
                    api_luarefs_free_object(arg1);
                }
            }
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_get_color_by_name(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_get_color_by_name");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"name");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_get_color_by_name(arg1);
        nlua_push_integer(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_color_map(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    'exit_0: {
        if nlua_gettop(lstate) != 0 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 0 arguments");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_get_color_map");
        }
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_get_color_map();
        nlua_push_dict(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_context(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg1: KeyDictContext = Default::default();
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) > 1 {
                err = api_error_str(
                    ErrorType::ErrorTypeValidation,
                    c"Expected at most 1 argument",
                );
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_get_context");
            }
            if nlua_gettop(lstate) == 1
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg1,
                    Some(key_dict_context_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_get_context(&mut arg1) {
                Ok(ret) => nlua_push_dict(
                    lstate,
                    ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg1, &CONTEXT_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_load_context(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Dict;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_load_context");
        }
        arg1 = match nlua_pop_dict(lstate, false) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"dict");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_load_context(arg1) {
            Ok(mut ret) => nlua_push_object(
                lstate,
                &mut ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_mode(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    'exit_0: {
        if nlua_gettop(lstate) != 0 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 0 arguments");
            break 'exit_0;
        }
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_get_mode();
        nlua_push_dict(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_keymap(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_get_keymap");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"mode");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_get_keymap(arg1);
        nlua_push_array(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_set_keymap(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg4: KeyDictKeymap = Default::default();
    let arg3: NvimString;
    let arg2: NvimString;
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                'exit_3: {
                    if nlua_gettop(lstate) < 3 || nlua_gettop(lstate) > 4 {
                        err = api_error_str(
                            ErrorType::ErrorTypeValidation,
                            c"Expected 3 to 4 arguments",
                        );
                        break 'exit_0;
                    }
                    if !nlua_is_deferred_safe() {
                        return nlua_fast_api_disabled_error(lstate, c"nvim_set_keymap");
                    }
                    if nlua_gettop(lstate) == 4
                        && let Err(e) = nlua_pop_keydict(
                            lstate,
                            &mut arg4,
                            Some(key_dict_keymap_get_field),
                            &mut err_param,
                        )
                    {
                        err = e;
                        break 'exit_1;
                    }
                    arg3 = match nlua_pop_string(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"rhs");
                            break 'exit_1;
                        }
                    };
                    arg2 = match nlua_pop_string(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"lhs");
                            break 'exit_2;
                        }
                    };
                    arg1 = match nlua_pop_string(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"mode");
                            break 'exit_3;
                        }
                    };
                    let save_active_lstate = active_lstate();
                    set_active_lstate(lstate);
                    if let Err(e) = nvim_set_keymap(LUA_INTERNAL_CALL, arg1, arg2, arg3, &mut arg4)
                    {
                        err = e;
                    }
                    set_active_lstate(save_active_lstate);
                }
            }
        }
        api_luarefs_free_keydict(&arg4, &KEYMAP_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_del_keymap(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg3: KeyDictKeymapDel = Default::default();
    let arg2: NvimString;
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) < 2 || nlua_gettop(lstate) > 3 {
                    err =
                        api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 to 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim_del_keymap");
                }
                if nlua_gettop(lstate) == 3
                    && let Err(e) = nlua_pop_keydict(
                        lstate,
                        &mut arg3,
                        Some(key_dict_keymap_del_get_field),
                        &mut err_param,
                    )
                {
                    err = e;
                    break 'exit_1;
                }
                arg2 = match nlua_pop_string(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"lhs");
                        break 'exit_1;
                    }
                };
                arg1 = match nlua_pop_string(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"mode");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                if let Err(e) = nvim_del_keymap(LUA_INTERNAL_CALL, arg1, arg2, &mut arg3) {
                    err = e;
                }
                set_active_lstate(save_active_lstate);
            }
        }
        api_luarefs_free_keydict(&arg3, &KEYMAP_DEL_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_chan_set(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictChanSet = Default::default();
    let arg1: Integer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if let Err(e) = nlua_pop_keydict(
                lstate,
                &mut arg2,
                Some(key_dict_chan_set_get_field),
                &mut err_param,
            ) {
                err = e;
                break 'exit_1;
            }
            arg1 = match nlua_pop_integer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"chan");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_chan_set(LUA_INTERNAL_CALL, arg1, &mut arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg2, &CHAN_SET_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_cmdwin_set(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Buffer;
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim__cmdwin_set");
            }
            arg2 = match nlua_pop_Buffer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"buf");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"type");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_cmdwin_set(arg1, arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_get_chan_info(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Integer;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_get_chan_info");
        }
        arg1 = match nlua_pop_integer(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"chan");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_get_chan_info(LUA_INTERNAL_CALL, arg1) {
            Ok(ret) => nlua_push_dict(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_list_chans(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    'exit_0: {
        if nlua_gettop(lstate) != 0 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 0 arguments");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_list_chans");
        }
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_list_chans();
        nlua_push_array(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_id(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Object;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim__id");
        }
        arg1 = match nlua_pop_object(lstate, true) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"obj");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let mut ret = nvim_id(arg1.clone());
        nlua_push_object(
            lstate,
            &mut ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
        api_luarefs_free_object(arg1);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_id_array(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Array;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim__id_array");
        }
        arg1 = match nlua_pop_array(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"arr");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_id_array(arg1);
        nlua_push_array(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_id_dict(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Dict;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim__id_dict");
        }
        arg1 = match nlua_pop_dict(lstate, false) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"dct");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_id_dict(arg1);
        nlua_push_dict(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_id_float(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Float;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim__id_float");
        }
        arg1 = match nlua_pop_float(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"flt");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim__id_float(arg1);
        nlua_push_float(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_stats(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    'exit_0: {
        if nlua_gettop(lstate) != 0 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 0 arguments");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim__stats");
        }
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_stats();
        nlua_push_dict(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_list_uis(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    'exit_0: {
        if nlua_gettop(lstate) != 0 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 0 arguments");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_list_uis");
        }
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_list_uis();
        nlua_push_array(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_proc_children(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Integer;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_get_proc_children");
        }
        arg1 = match nlua_pop_integer(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"pid");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_get_proc_children(arg1) {
            Ok(ret) => nlua_push_array(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_proc(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Integer;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_get_proc");
        }
        arg1 = match nlua_pop_integer(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"pid");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_get_proc(arg1) {
            Ok(mut ret) => nlua_push_object(
                lstate,
                &mut ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_select_popupmenu_item(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg4: KeyDictEmpty = Default::default();
    let arg3: Boolean;
    let arg2: Boolean;
    let arg1: Integer;
    'exit_0: {
        'exit_1: {
            {
                'exit_3: {
                    if nlua_gettop(lstate) < 3 || nlua_gettop(lstate) > 4 {
                        err = api_error_str(
                            ErrorType::ErrorTypeValidation,
                            c"Expected 3 to 4 arguments",
                        );
                        break 'exit_0;
                    }
                    if !nlua_is_deferred_safe() {
                        return nlua_fast_api_disabled_error(lstate, c"nvim_select_popupmenu_item");
                    }
                    if nlua_gettop(lstate) == 4
                        && let Err(e) = nlua_pop_keydict(
                            lstate,
                            &mut arg4,
                            Some(key_dict_empty_get_field),
                            &mut err_param,
                        )
                    {
                        err = e;
                        break 'exit_1;
                    }
                    arg3 = nlua_pop_boolean(lstate);
                    arg2 = nlua_pop_boolean(lstate);
                    arg1 = match nlua_pop_integer(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"item");
                            break 'exit_3;
                        }
                    };
                    let save_active_lstate = active_lstate();
                    set_active_lstate(lstate);
                    if let Err(e) = nvim_select_popupmenu_item(arg1, arg2, arg3, &mut arg4) {
                        err = e;
                    }
                    set_active_lstate(save_active_lstate);
                }
            }
        }
        api_luarefs_free_keydict(&arg4, &EMPTY_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_inspect_cell(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg3: Integer;
    let arg2: Integer;
    let arg1: Integer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) != 3 {
                    err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim__inspect_cell");
                }
                arg3 = match nlua_pop_integer(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"col");
                        break 'exit_0;
                    }
                };
                arg2 = match nlua_pop_integer(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"row");
                        break 'exit_1;
                    }
                };
                arg1 = match nlua_pop_integer(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"grid");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                match nvim_inspect_cell(arg1, arg2, arg3) {
                    Ok(ret) => nlua_push_array(
                        lstate,
                        ret,
                        K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                    ),
                    Err(e) => err = e,
                }
                set_active_lstate(save_active_lstate);
            }
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_screenshot(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"path");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        nvim_screenshot(arg1);
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_invalidate_glyph_cache(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let err_param: Option<&'static std::ffi::CStr> = None;
    'exit_0: {
        if nlua_gettop(lstate) != 0 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 0 arguments");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim__invalidate_glyph_cache");
        }
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        nvim_invalidate_glyph_cache();
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_unpack(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"str");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_unpack(arg1) {
            Ok(mut ret) => nlua_push_object(
                lstate,
                &mut ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_del_mark(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_del_mark");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"name");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_del_mark(arg1) {
            Ok(ret) => nlua_push_boolean(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_get_mark(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictEmpty = Default::default();
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) < 1 || nlua_gettop(lstate) > 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 to 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_get_mark");
            }
            if nlua_gettop(lstate) == 2
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg2,
                    Some(key_dict_empty_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            arg1 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_get_mark(arg1, &mut arg2) {
                Ok(ret) => nlua_push_array(
                    lstate,
                    ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg2, &EMPTY_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_eval_statusline(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictEvalStatusline = Default::default();
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) < 1 || nlua_gettop(lstate) > 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 to 2 arguments");
                break 'exit_0;
            }
            if nlua_gettop(lstate) == 2
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg2,
                    Some(key_dict_eval_statusline_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            arg1 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"str");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_eval_statusline(arg1, &mut arg2) {
                Ok(ret) => nlua_push_dict(
                    lstate,
                    ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg2, &EVAL_STATUSLINE_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_complete_set(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictCompleteSet = Default::default();
    let arg1: Integer;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) < 1 || nlua_gettop(lstate) > 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 to 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim__complete_set");
            }
            if nlua_gettop(lstate) == 2
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg2,
                    Some(key_dict_complete_set_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            arg1 = match nlua_pop_integer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"index");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_complete_set(arg1, &mut arg2) {
                Ok(ret) => nlua_push_dict(
                    lstate,
                    ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg2, &COMPLETE_SET_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_redraw(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg1: KeyDictRedraw = Default::default();
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) > 1 {
                err = api_error_str(
                    ErrorType::ErrorTypeValidation,
                    c"Expected at most 1 argument",
                );
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim__redraw");
            }
            if nlua_gettop(lstate) == 1
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg1,
                    Some(key_dict_redraw_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_redraw(&mut arg1) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg1, &REDRAW_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_set_restart_on_crash(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Array;
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim__set_restart_on_crash");
            }
            arg2 = match nlua_pop_array(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"argv");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"progpath");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            nvim_set_restart_on_crash(arg1, arg2);
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_exec2(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictExecOpts = Default::default();
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) < 1 || nlua_gettop(lstate) > 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 to 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_exec2");
            }
            if nlua_gettop(lstate) == 2
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg2,
                    Some(key_dict_exec_opts_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            arg1 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"src");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_exec2(LUA_INTERNAL_CALL, arg1, &mut arg2) {
                Ok(ret) => {
                    nlua_push_dict(lstate, ret.clone(), K_NLUA_PUSH_FREE_REFS_CONST);
                    api_free_dict(ret);
                }
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg2, &EXEC_OPTS_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_command(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_command");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"cmd");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        if let Err(e) = nvim_command(arg1) {
            err = e;
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_eval(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: NvimString;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_eval");
        }
        arg1 = match nlua_pop_string(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"expr");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_eval(arg1) {
            Ok(mut ret) => nlua_push_object(
                lstate,
                &mut ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_call_function(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Array;
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_call_function");
            }
            arg2 = match nlua_pop_array(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"args");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"fn");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_call_function(LUA_INTERNAL_CALL, arg1, arg2) {
                Ok(mut ret) => nlua_push_object(
                    lstate,
                    &mut ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_call_dict_function(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg3: Array;
    let arg2: NvimString;
    let arg1: Object;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) != 3 {
                    err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim_call_dict_function");
                }
                arg3 = match nlua_pop_array(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"args");
                        break 'exit_0;
                    }
                };
                arg2 = match nlua_pop_string(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"fn");
                        break 'exit_1;
                    }
                };
                arg1 = match nlua_pop_object(lstate, true) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"dict");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                match nvim_call_dict_function(LUA_INTERNAL_CALL, arg1.clone(), arg2, arg3) {
                    Ok(mut ret) => nlua_push_object(
                        lstate,
                        &mut ret,
                        K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                    ),
                    Err(e) => err = e,
                }
                set_active_lstate(save_active_lstate);
                api_luarefs_free_object(arg1);
            }
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_parse_expression(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg3: Boolean;
    let arg2: NvimString;
    let arg1: NvimString;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) != 3 {
                    err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 3 arguments");
                    break 'exit_0;
                }
                arg3 = nlua_pop_boolean(lstate);
                arg2 = match nlua_pop_string(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"flags");
                        break 'exit_1;
                    }
                };
                arg1 = match nlua_pop_string(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"expr");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                match nvim_parse_expression(arg1, arg2, arg3) {
                    Ok(ret) => nlua_push_dict(
                        lstate,
                        ret,
                        K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                    ),
                    Err(e) => err = e,
                }
                set_active_lstate(save_active_lstate);
            }
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_open_win(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg3: KeyDictWinConfig = Default::default();
    let arg2: Boolean;
    let arg1: Buffer;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) != 3 {
                    err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim_open_win");
                }
                if text_locked() {
                    err = api_error_str(ErrorType::ErrorTypeException, get_text_locked_msg());
                    break 'exit_0;
                }
                if let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg3,
                    Some(key_dict_win_config_get_field),
                    &mut err_param,
                ) {
                    err = e;
                    break 'exit_1;
                }
                arg2 = nlua_pop_boolean(lstate);
                arg1 = match nlua_pop_Buffer(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"buf");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                match nvim_open_win(arg1, arg2, &mut arg3) {
                    Ok(ret) => nlua_push_Window(
                        lstate,
                        ret,
                        K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                    ),
                    Err(e) => err = e,
                }
                set_active_lstate(save_active_lstate);
            }
        }
        api_luarefs_free_keydict(&arg3, &WIN_CONFIG_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_win_set_config(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictWinConfig = Default::default();
    let arg1: Window;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_win_set_config");
            }
            if let Err(e) = nlua_pop_keydict(
                lstate,
                &mut arg2,
                Some(key_dict_win_config_get_field),
                &mut err_param,
            ) {
                err = e;
                break 'exit_1;
            }
            arg1 = match nlua_pop_Window(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"win");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_win_set_config(arg1, &mut arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg2, &WIN_CONFIG_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_win_get_config(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Window;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_win_get_config");
        }
        arg1 = match nlua_pop_Window(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"win");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_win_get_config(arg1) {
            Ok(ret) => nlua_push_keydict(lstate, &ret, &WIN_CONFIG_TABLE),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_win_get_buf(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Window;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_win_get_buf");
        }
        arg1 = match nlua_pop_Window(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"win");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_win_get_buf(arg1) {
            Ok(ret) => nlua_push_Buffer(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_win_set_buf(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Buffer;
    let arg1: Window;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_win_set_buf");
            }
            if text_locked() {
                err = api_error_str(ErrorType::ErrorTypeException, get_text_locked_msg());
                break 'exit_0;
            }
            arg2 = match nlua_pop_Buffer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"buf");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Window(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"win");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_win_set_buf(arg1, arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_win_get_cursor(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Window;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_win_get_cursor");
        }
        arg1 = match nlua_pop_Window(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"win");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_win_get_cursor(arg1) {
            Ok(ret) => nlua_push_array(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_win_set_cursor(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Array;
    let arg1: Window;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_win_set_cursor");
            }
            arg2 = match nlua_pop_array(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"pos");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Window(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"win");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_win_set_cursor(arg1, arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_win_get_height(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Window;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_win_get_height");
        }
        arg1 = match nlua_pop_Window(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"win");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_win_get_height(arg1) {
            Ok(ret) => nlua_push_integer(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_win_get_width(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Window;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_win_get_width");
        }
        arg1 = match nlua_pop_Window(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"win");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_win_get_width(arg1) {
            Ok(ret) => nlua_push_integer(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_win_get_var(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: NvimString;
    let arg1: Window;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_win_get_var");
            }
            arg2 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Window(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"win");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_win_get_var(arg1, arg2) {
                Ok(mut ret) => nlua_push_object(
                    lstate,
                    &mut ret,
                    K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
                ),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_win_set_var(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg3: Object;
    let arg2: NvimString;
    let arg1: Window;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                if nlua_gettop(lstate) != 3 {
                    err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 3 arguments");
                    break 'exit_0;
                }
                if !nlua_is_deferred_safe() {
                    return nlua_fast_api_disabled_error(lstate, c"nvim_win_set_var");
                }
                arg3 = match nlua_pop_object(lstate, true) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"value");
                        break 'exit_0;
                    }
                };
                arg2 = match nlua_pop_string(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"name");
                        break 'exit_1;
                    }
                };
                arg1 = match nlua_pop_Window(lstate) {
                    Ok(v) => v,
                    Err(e) => {
                        err = e;
                        err_param = Some(c"win");
                        break 'exit_2;
                    }
                };
                let save_active_lstate = active_lstate();
                set_active_lstate(lstate);
                if let Err(e) = nvim_win_set_var(arg1, arg2, arg3.clone()) {
                    err = e;
                }
                set_active_lstate(save_active_lstate);
            }
        }
        api_luarefs_free_object(arg3);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_win_del_var(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: NvimString;
    let arg1: Window;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_win_del_var");
            }
            arg2 = match nlua_pop_string(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"name");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Window(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"win");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_win_del_var(arg1, arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_win_get_position(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Window;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_win_get_position");
        }
        arg1 = match nlua_pop_Window(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"win");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_win_get_position(arg1) {
            Ok(ret) => nlua_push_array(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_win_get_tabpage(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Window;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_win_get_tabpage");
        }
        arg1 = match nlua_pop_Window(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"win");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_win_get_tabpage(arg1) {
            Ok(ret) => nlua_push_Tabpage(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_win_get_number(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Window;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_win_get_number");
        }
        arg1 = match nlua_pop_Window(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"win");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_win_get_number(arg1) {
            Ok(ret) => nlua_push_integer(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_win_is_bottom(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Window;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim__win_is_bottom");
        }
        arg1 = match nlua_pop_Window(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"win");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        match nvim_win_is_bottom(arg1) {
            Ok(ret) => nlua_push_boolean(
                lstate,
                ret,
                K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
            ),
            Err(e) => err = e,
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_win_is_valid(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Window;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_win_is_valid");
        }
        arg1 = match nlua_pop_Window(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"win");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        let ret = nvim_win_is_valid(arg1);
        nlua_push_boolean(
            lstate,
            ret,
            K_NLUA_PUSH_SPECIAL_CONST | K_NLUA_PUSH_FREE_REFS_CONST,
        );
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_win_hide(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg1: Window;
    'exit_0: {
        if nlua_gettop(lstate) != 1 {
            err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 argument");
            break 'exit_0;
        }
        if !nlua_is_deferred_safe() {
            return nlua_fast_api_disabled_error(lstate, c"nvim_win_hide");
        }
        if text_locked() {
            err = api_error_str(ErrorType::ErrorTypeException, get_text_locked_msg());
            break 'exit_0;
        }
        arg1 = match nlua_pop_Window(lstate) {
            Ok(v) => v,
            Err(e) => {
                err = e;
                err_param = Some(c"win");
                break 'exit_0;
            }
        };
        let save_active_lstate = active_lstate();
        set_active_lstate(lstate);
        if let Err(e) = nvim_win_hide(arg1) {
            err = e;
        }
        set_active_lstate(save_active_lstate);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_win_close(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Boolean;
    let arg1: Window;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_win_close");
            }
            if text_locked() {
                err = api_error_str(ErrorType::ErrorTypeException, get_text_locked_msg());
                break 'exit_0;
            }
            arg2 = nlua_pop_boolean(lstate);
            arg1 = match nlua_pop_Window(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"win");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_win_close(arg1, arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_win_call(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: LuaRef;
    let arg1: Window;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_win_call");
            }
            arg2 = nlua_pop_lua_ref(lstate);
            arg1 = match nlua_pop_Window(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"win");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_win_call(arg1, arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
        api_free_luaref(arg2);
    }
    nlua_finish_api_call(lstate, err, err_param, -1)
}

extern "C-unwind" fn nlua_api_nvim_win_set_hl_ns(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let arg2: Integer;
    let arg1: Window;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) != 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_win_set_hl_ns");
            }
            arg2 = match nlua_pop_integer(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"ns_id");
                    break 'exit_0;
                }
            };
            arg1 = match nlua_pop_Window(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"win");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            if let Err(e) = nvim_win_set_hl_ns(arg1, arg2) {
                err = e;
            }
            set_active_lstate(save_active_lstate);
        }
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

extern "C-unwind" fn nlua_api_nvim_win_text_height(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg2: KeyDictWinTextHeight = Default::default();
    let arg1: Window;
    'exit_0: {
        'exit_1: {
            if nlua_gettop(lstate) < 1 || nlua_gettop(lstate) > 2 {
                err = api_error_str(ErrorType::ErrorTypeValidation, c"Expected 1 to 2 arguments");
                break 'exit_0;
            }
            if !nlua_is_deferred_safe() {
                return nlua_fast_api_disabled_error(lstate, c"nvim_win_text_height");
            }
            if nlua_gettop(lstate) == 2
                && let Err(e) = nlua_pop_keydict(
                    lstate,
                    &mut arg2,
                    Some(key_dict_win_text_height_get_field),
                    &mut err_param,
                )
            {
                err = e;
                break 'exit_1;
            }
            arg1 = match nlua_pop_Window(lstate) {
                Ok(v) => v,
                Err(e) => {
                    err = e;
                    err_param = Some(c"win");
                    break 'exit_1;
                }
            };
            let save_active_lstate = active_lstate();
            set_active_lstate(lstate);
            match nvim_win_text_height(arg1, &mut arg2) {
                Ok(ret) => nlua_push_dict(lstate, ret, K_NLUA_PUSH_FREE_REFS_CONST),
                Err(e) => err = e,
            }
            set_active_lstate(save_active_lstate);
        }
        api_luarefs_free_keydict(&arg2, &WIN_TEXT_HEIGHT_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 1)
}

extern "C-unwind" fn nlua_api_nvim_win_resize(lstate: *mut lua_State) -> i32 {
    let mut err = Error::new();
    let mut err_param: Option<&'static std::ffi::CStr> = None;
    let mut arg4: KeyDictWinResize = Default::default();
    let arg3: Integer;
    let arg2: Integer;
    let arg1: Window;
    'exit_0: {
        'exit_1: {
            'exit_2: {
                'exit_3: {
                    if nlua_gettop(lstate) < 3 || nlua_gettop(lstate) > 4 {
                        err = api_error_str(
                            ErrorType::ErrorTypeValidation,
                            c"Expected 3 to 4 arguments",
                        );
                        break 'exit_0;
                    }
                    if !nlua_is_deferred_safe() {
                        return nlua_fast_api_disabled_error(lstate, c"nvim_win_resize");
                    }
                    if nlua_gettop(lstate) == 4
                        && let Err(e) = nlua_pop_keydict(
                            lstate,
                            &mut arg4,
                            Some(key_dict_win_resize_get_field),
                            &mut err_param,
                        )
                    {
                        err = e;
                        break 'exit_1;
                    }
                    arg3 = match nlua_pop_integer(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"height");
                            break 'exit_1;
                        }
                    };
                    arg2 = match nlua_pop_integer(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"width");
                            break 'exit_2;
                        }
                    };
                    arg1 = match nlua_pop_Window(lstate) {
                        Ok(v) => v,
                        Err(e) => {
                            err = e;
                            err_param = Some(c"win");
                            break 'exit_3;
                        }
                    };
                    let save_active_lstate = active_lstate();
                    set_active_lstate(lstate);
                    if let Err(e) = nvim_win_resize(arg1, arg2, arg3, &mut arg4) {
                        err = e;
                    }
                    set_active_lstate(save_active_lstate);
                }
            }
        }
        api_luarefs_free_keydict(&arg4, &WIN_RESIZE_TABLE);
    }
    nlua_finish_api_call(lstate, err, err_param, 0)
}

pub extern "C-unwind" fn nlua_add_api_functions(lstate: *mut lua_State) {
    type ApiLuaFn = extern "C-unwind" fn(*mut lua_State) -> i32;
    const API_FUNCTIONS: &[(&std::ffi::CStr, ApiLuaFn)] = &[
        (c"nvim_get_autocmds", nlua_api_nvim_get_autocmds),
        (c"nvim_create_autocmd", nlua_api_nvim_create_autocmd),
        (c"nvim_del_autocmd", nlua_api_nvim_del_autocmd),
        (c"nvim_clear_autocmds", nlua_api_nvim_clear_autocmds),
        (c"nvim_create_augroup", nlua_api_nvim_create_augroup),
        (c"nvim_del_augroup_by_id", nlua_api_nvim_del_augroup_by_id),
        (
            c"nvim_del_augroup_by_name",
            nlua_api_nvim_del_augroup_by_name,
        ),
        (c"nvim_exec_autocmds", nlua_api_nvim_exec_autocmds),
        (c"nvim_buf_line_count", nlua_api_nvim_buf_line_count),
        (c"nvim_buf_attach", nlua_api_nvim_buf_attach),
        (c"nvim_buf_get_lines", nlua_api_nvim_buf_get_lines),
        (c"nvim_buf_set_lines", nlua_api_nvim_buf_set_lines),
        (c"nvim_buf_set_text", nlua_api_nvim_buf_set_text),
        (c"nvim_buf_get_text", nlua_api_nvim_buf_get_text),
        (c"nvim_buf_get_offset", nlua_api_nvim_buf_get_offset),
        (c"nvim_buf_get_var", nlua_api_nvim_buf_get_var),
        (
            c"nvim_buf_get_changedtick",
            nlua_api_nvim_buf_get_changedtick,
        ),
        (c"nvim_buf_get_keymap", nlua_api_nvim_buf_get_keymap),
        (c"nvim_buf_set_keymap", nlua_api_nvim_buf_set_keymap),
        (c"nvim_buf_del_keymap", nlua_api_nvim_buf_del_keymap),
        (c"nvim_buf_set_var", nlua_api_nvim_buf_set_var),
        (c"nvim_buf_del_var", nlua_api_nvim_buf_del_var),
        (c"nvim_buf_get_name", nlua_api_nvim_buf_get_name),
        (c"nvim_buf_set_name", nlua_api_nvim_buf_set_name),
        (c"nvim_buf_is_loaded", nlua_api_nvim_buf_is_loaded),
        (c"nvim_buf_delete", nlua_api_nvim_buf_delete),
        (c"nvim_buf_is_valid", nlua_api_nvim_buf_is_valid),
        (c"nvim_buf_del_mark", nlua_api_nvim_buf_del_mark),
        (c"nvim_buf_set_mark", nlua_api_nvim_buf_set_mark),
        (c"nvim_buf_get_mark", nlua_api_nvim_buf_get_mark),
        (c"nvim_buf_call", nlua_api_nvim_buf_call),
        (c"nvim__buf_stats", nlua_api_nvim_buf_stats),
        (c"nvim_parse_cmd", nlua_api_nvim_parse_cmd),
        (c"nvim_cmd", nlua_api_nvim_cmd),
        (
            c"nvim_create_user_command",
            nlua_api_nvim_create_user_command,
        ),
        (c"nvim_del_user_command", nlua_api_nvim_del_user_command),
        (
            c"nvim_buf_create_user_command",
            nlua_api_nvim_buf_create_user_command,
        ),
        (
            c"nvim_buf_del_user_command",
            nlua_api_nvim_buf_del_user_command,
        ),
        (c"nvim_get_commands", nlua_api_nvim_get_commands),
        (c"nvim_buf_get_commands", nlua_api_nvim_buf_get_commands),
        (c"nvim_exec", nlua_api_nvim_exec),
        (c"nvim_command_output", nlua_api_nvim_command_output),
        (c"nvim_buf_get_number", nlua_api_nvim_buf_get_number),
        (
            c"nvim_buf_clear_highlight",
            nlua_api_nvim_buf_clear_highlight,
        ),
        (c"nvim_buf_add_highlight", nlua_api_nvim_buf_add_highlight),
        (
            c"nvim_buf_set_virtual_text",
            nlua_api_nvim_buf_set_virtual_text,
        ),
        (c"nvim_get_hl_by_id", nlua_api_nvim_get_hl_by_id),
        (c"nvim_get_hl_by_name", nlua_api_nvim_get_hl_by_name),
        (c"nvim_get_option_info", nlua_api_nvim_get_option_info),
        (c"nvim_set_option", nlua_api_nvim_set_option),
        (c"nvim_get_option", nlua_api_nvim_get_option),
        (c"nvim_buf_get_option", nlua_api_nvim_buf_get_option),
        (c"nvim_buf_set_option", nlua_api_nvim_buf_set_option),
        (c"nvim_win_get_option", nlua_api_nvim_win_get_option),
        (c"nvim_win_set_option", nlua_api_nvim_win_set_option),
        (c"nvim_out_write", nlua_api_nvim_out_write),
        (c"nvim_err_write", nlua_api_nvim_err_write),
        (c"nvim_err_writeln", nlua_api_nvim_err_writeln),
        (c"nvim_notify", nlua_api_nvim_notify),
        (c"nvim_win_set_height", nlua_api_nvim_win_set_height),
        (c"nvim_win_set_width", nlua_api_nvim_win_set_width),
        (c"nvim_create_namespace", nlua_api_nvim_create_namespace),
        (c"nvim_get_namespaces", nlua_api_nvim_get_namespaces),
        (
            c"nvim_buf_get_extmark_by_id",
            nlua_api_nvim_buf_get_extmark_by_id,
        ),
        (c"nvim_buf_get_extmarks", nlua_api_nvim_buf_get_extmarks),
        (c"nvim_buf_set_extmark", nlua_api_nvim_buf_set_extmark),
        (c"nvim_buf_del_extmark", nlua_api_nvim_buf_del_extmark),
        (
            c"nvim_buf_clear_namespace",
            nlua_api_nvim_buf_clear_namespace,
        ),
        (
            c"nvim_set_decoration_provider",
            nlua_api_nvim_set_decoration_provider,
        ),
        (
            c"nvim__buf_set_conceal_provider",
            nlua_api_nvim_buf_set_conceal_provider,
        ),
        (
            c"nvim__buf_debug_extmarks",
            nlua_api_nvim_buf_debug_extmarks,
        ),
        (c"nvim__ns_set", nlua_api_nvim_ns_set),
        (c"nvim__ns_get", nlua_api_nvim_ns_get),
        (c"nvim_get_option_value", nlua_api_nvim_get_option_value),
        (c"nvim__option_to_object", nlua_api_nvim_option_to_object),
        (c"nvim_set_option_value", nlua_api_nvim_set_option_value),
        (
            c"nvim_get_all_options_info",
            nlua_api_nvim_get_all_options_info,
        ),
        (c"nvim_get_option_info2", nlua_api_nvim_get_option_info2),
        (c"nvim_tabpage_list_wins", nlua_api_nvim_tabpage_list_wins),
        (c"nvim_tabpage_get_var", nlua_api_nvim_tabpage_get_var),
        (c"nvim_tabpage_set_var", nlua_api_nvim_tabpage_set_var),
        (c"nvim_tabpage_del_var", nlua_api_nvim_tabpage_del_var),
        (c"nvim_tabpage_get_win", nlua_api_nvim_tabpage_get_win),
        (c"nvim_tabpage_set_win", nlua_api_nvim_tabpage_set_win),
        (c"nvim_tabpage_get_number", nlua_api_nvim_tabpage_get_number),
        (c"nvim_tabpage_is_valid", nlua_api_nvim_tabpage_is_valid),
        (c"nvim_open_tabpage", nlua_api_nvim_open_tabpage),
        (c"nvim_ui_send", nlua_api_nvim_ui_send),
        (c"nvim_get_hl_id_by_name", nlua_api_nvim_get_hl_id_by_name),
        (c"nvim_get_hl", nlua_api_nvim_get_hl),
        (c"nvim_set_hl", nlua_api_nvim_set_hl),
        (c"nvim_get_hl_ns", nlua_api_nvim_get_hl_ns),
        (c"nvim_set_hl_ns", nlua_api_nvim_set_hl_ns),
        (c"nvim_set_hl_ns_fast", nlua_api_nvim_set_hl_ns_fast),
        (c"nvim_feedkeys", nlua_api_nvim_feedkeys),
        (c"nvim_input", nlua_api_nvim_input),
        (c"nvim_input_mouse", nlua_api_nvim_input_mouse),
        (c"nvim_replace_termcodes", nlua_api_nvim_replace_termcodes),
        (c"nvim_strwidth", nlua_api_nvim_strwidth),
        (c"nvim_list_runtime_paths", nlua_api_nvim_list_runtime_paths),
        (c"nvim__runtime_inspect", nlua_api_nvim_runtime_inspect),
        (c"nvim_get_runtime_file", nlua_api_nvim_get_runtime_file),
        (c"nvim__get_lib_dir", nlua_api_nvim_get_lib_dir),
        (c"nvim__get_runtime", nlua_api_nvim_get_runtime),
        (c"nvim_set_current_dir", nlua_api_nvim_set_current_dir),
        (c"nvim_get_current_line", nlua_api_nvim_get_current_line),
        (c"nvim_set_current_line", nlua_api_nvim_set_current_line),
        (c"nvim_del_current_line", nlua_api_nvim_del_current_line),
        (c"nvim_get_var", nlua_api_nvim_get_var),
        (c"nvim_set_var", nlua_api_nvim_set_var),
        (c"nvim_del_var", nlua_api_nvim_del_var),
        (c"nvim_get_vvar", nlua_api_nvim_get_vvar),
        (c"nvim_set_vvar", nlua_api_nvim_set_vvar),
        (c"nvim_echo", nlua_api_nvim_echo),
        (c"nvim_list_bufs", nlua_api_nvim_list_bufs),
        (c"nvim_get_current_buf", nlua_api_nvim_get_current_buf),
        (c"nvim_set_current_buf", nlua_api_nvim_set_current_buf),
        (c"nvim_list_wins", nlua_api_nvim_list_wins),
        (c"nvim_get_current_win", nlua_api_nvim_get_current_win),
        (c"nvim_set_current_win", nlua_api_nvim_set_current_win),
        (c"nvim_create_buf", nlua_api_nvim_create_buf),
        (c"nvim_open_term", nlua_api_nvim_open_term),
        (c"nvim_chan_send", nlua_api_nvim_chan_send),
        (c"nvim_list_tabpages", nlua_api_nvim_list_tabpages),
        (
            c"nvim_get_current_tabpage",
            nlua_api_nvim_get_current_tabpage,
        ),
        (
            c"nvim_set_current_tabpage",
            nlua_api_nvim_set_current_tabpage,
        ),
        (c"nvim_paste", nlua_api_nvim_paste),
        (c"nvim_put", nlua_api_nvim_put),
        (c"nvim_get_color_by_name", nlua_api_nvim_get_color_by_name),
        (c"nvim_get_color_map", nlua_api_nvim_get_color_map),
        (c"nvim_get_context", nlua_api_nvim_get_context),
        (c"nvim_load_context", nlua_api_nvim_load_context),
        (c"nvim_get_mode", nlua_api_nvim_get_mode),
        (c"nvim_get_keymap", nlua_api_nvim_get_keymap),
        (c"nvim_set_keymap", nlua_api_nvim_set_keymap),
        (c"nvim_del_keymap", nlua_api_nvim_del_keymap),
        (c"nvim_chan_set", nlua_api_nvim_chan_set),
        (c"nvim__cmdwin_set", nlua_api_nvim_cmdwin_set),
        (c"nvim_get_chan_info", nlua_api_nvim_get_chan_info),
        (c"nvim_list_chans", nlua_api_nvim_list_chans),
        (c"nvim__id", nlua_api_nvim_id),
        (c"nvim__id_array", nlua_api_nvim_id_array),
        (c"nvim__id_dict", nlua_api_nvim_id_dict),
        (c"nvim__id_float", nlua_api_nvim_id_float),
        (c"nvim__stats", nlua_api_nvim_stats),
        (c"nvim_list_uis", nlua_api_nvim_list_uis),
        (c"nvim_get_proc_children", nlua_api_nvim_get_proc_children),
        (c"nvim_get_proc", nlua_api_nvim_get_proc),
        (
            c"nvim_select_popupmenu_item",
            nlua_api_nvim_select_popupmenu_item,
        ),
        (c"nvim__inspect_cell", nlua_api_nvim_inspect_cell),
        (c"nvim__screenshot", nlua_api_nvim_screenshot),
        (
            c"nvim__invalidate_glyph_cache",
            nlua_api_nvim_invalidate_glyph_cache,
        ),
        (c"nvim__unpack", nlua_api_nvim_unpack),
        (c"nvim_del_mark", nlua_api_nvim_del_mark),
        (c"nvim_get_mark", nlua_api_nvim_get_mark),
        (c"nvim_eval_statusline", nlua_api_nvim_eval_statusline),
        (c"nvim__complete_set", nlua_api_nvim_complete_set),
        (c"nvim__redraw", nlua_api_nvim_redraw),
        (
            c"nvim__set_restart_on_crash",
            nlua_api_nvim_set_restart_on_crash,
        ),
        (c"nvim_exec2", nlua_api_nvim_exec2),
        (c"nvim_command", nlua_api_nvim_command),
        (c"nvim_eval", nlua_api_nvim_eval),
        (c"nvim_call_function", nlua_api_nvim_call_function),
        (c"nvim_call_dict_function", nlua_api_nvim_call_dict_function),
        (c"nvim_parse_expression", nlua_api_nvim_parse_expression),
        (c"nvim_open_win", nlua_api_nvim_open_win),
        (c"nvim_win_set_config", nlua_api_nvim_win_set_config),
        (c"nvim_win_get_config", nlua_api_nvim_win_get_config),
        (c"nvim_win_get_buf", nlua_api_nvim_win_get_buf),
        (c"nvim_win_set_buf", nlua_api_nvim_win_set_buf),
        (c"nvim_win_get_cursor", nlua_api_nvim_win_get_cursor),
        (c"nvim_win_set_cursor", nlua_api_nvim_win_set_cursor),
        (c"nvim_win_get_height", nlua_api_nvim_win_get_height),
        (c"nvim_win_get_width", nlua_api_nvim_win_get_width),
        (c"nvim_win_get_var", nlua_api_nvim_win_get_var),
        (c"nvim_win_set_var", nlua_api_nvim_win_set_var),
        (c"nvim_win_del_var", nlua_api_nvim_win_del_var),
        (c"nvim_win_get_position", nlua_api_nvim_win_get_position),
        (c"nvim_win_get_tabpage", nlua_api_nvim_win_get_tabpage),
        (c"nvim_win_get_number", nlua_api_nvim_win_get_number),
        (c"nvim_win_is_valid", nlua_api_nvim_win_is_valid),
        (c"nvim__win_is_bottom", nlua_api_nvim_win_is_bottom),
        (c"nvim_win_hide", nlua_api_nvim_win_hide),
        (c"nvim_win_close", nlua_api_nvim_win_close),
        (c"nvim_win_call", nlua_api_nvim_win_call),
        (c"nvim_win_set_hl_ns", nlua_api_nvim_win_set_hl_ns),
        (c"nvim_win_text_height", nlua_api_nvim_win_text_height),
        (c"nvim_win_resize", nlua_api_nvim_win_resize),
    ];
    nlua_register_api_table(lstate, API_FUNCTIONS);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rpc_handler_lookup_resolves_all_methods() {
        for (idx, handler) in METHOD_HANDLERS.iter().enumerate() {
            let name = handler.name.to_bytes();
            assert_eq!(msgpack_rpc_get_handler_for_hash(name), Some(idx));
            let got = msgpack_rpc_get_handler_at(idx);
            assert_eq!(got.name, handler.name);
            assert_eq!(got.fast, handler.fast);
            assert_eq!(got.ret_alloc, handler.ret_alloc);
        }
        assert_eq!(msgpack_rpc_get_handler_for_hash(b"not_a_method"), None);
        assert_eq!(msgpack_rpc_get_handler_for_hash(b""), None);
    }

    #[test]
    fn keyset_lookup_resolves_known_and_unknown_fields() {
        let link = key_dict_get_autocmds_get_field(b"event").unwrap();
        assert_eq!(link.str.unwrap().to_bytes(), b"event");
        assert!(key_dict_get_autocmds_get_field(b"nonexistent").is_none());
    }
}
