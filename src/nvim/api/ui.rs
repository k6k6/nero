//! Remote UI API and msgpack redraw packing (`src/nvim/api/ui.c`).
#![forbid(unsafe_code)]

use crate::api::private::helpers::{
    api_error, api_typename, array_obj, boolean_obj, cstr_as_obj, cstr_as_string, dict_obj,
    integer_obj, string_obj, window_obj,
};
use crate::api::private::validate::{
    Array, Dict, Error, ErrorType, KeyValuePair, NvimString, Object, ObjectType, api_err_exp,
};
use crate::api::win_config::UIExtension;
use crate::autocmd::{do_autocmd_focusgained, may_trigger_vim_suspend_resume};
use crate::channel::channel_close;
use crate::errors::*;
use crate::event::r#loop::{loop_poll_events, loop_queues};
use crate::event::multiqueue::{multiqueue_empty, multiqueue_process_events};
use crate::event::wstream::wstream_new_vec_buffer;
use crate::globals::*;
use crate::grid::{Sattr, Schar, schar_from_ascii, schar_get_bytes};
use crate::highlight::{HlAttrs, hl_get_url, hlattrs2dict, syn_attr2entry};
use crate::lua::converter::{Boolean, Float};
use crate::mbyte::utf_ambiguous_width;
use crate::msgpack_rpc::channel::{RemoteUI, find_channel_opt, rpc_write_raw};
use crate::msgpack_rpc::packer::{
    Integer, ObjHandle, PackerBuffer, mpack_array, mpack_bool, mpack_object_array, mpack_uint,
    mpack_w,
};
use crate::option::set_tty_option;
use crate::option_vars::*;
use crate::ui::{
    ui_active, ui_attach_impl, ui_call_ui_send, ui_can_attach_more, ui_detach_impl, ui_grid_resize,
    ui_refresh, ui_set_ext_option,
};
use std::ffi::CStr;

#[cfg(windows)]
use crate::channel::K_CHANNEL_STREAM_STDIO;
#[cfg(windows)]
use crate::os::os_win_console::os_detach_ui_console;

pub(crate) const MAX_SCHAR_SIZE: usize = 32;
const UI_BUF_SIZE: usize = 4096;
const EVENT_BUF_SIZE: usize = 256;
pub(crate) const HLATTRS_DICT_SIZE: usize = 24;
pub(crate) const NO_SCREEN: i32 = 2;
pub(crate) const CHAN_STDIO: u64 = 1;

pub(crate) const K_CHANNEL_PART_ALL: i32 = 4;

pub(crate) const K_UICMDLINE: usize = 0;
const K_UIPOPUPMENU: usize = 1;
const K_UIWILDMENU: usize = 3;
pub(crate) const K_UIMESSAGES: usize = 4;
pub(crate) const K_UILINEGRID: usize = 5;
pub(crate) const K_UIMULTIGRID: usize = 6;
pub(crate) const K_UIHL_STATE: usize = 7;
pub(crate) const K_UITERM_COLORS: usize = 8;
pub(crate) const K_UIEXT_COUNT: usize = 10;

pub(crate) const K_LINE_FLAG_WRAP: i32 = 1;

pub(crate) const ARRAY_INIT: Array = Array::new();

const DICT_INIT: Dict = Dict::new();

thread_local! {
    static CONNECTED_UIS: std::cell::RefCell<std::collections::BTreeMap<u64, std::rc::Rc<std::cell::RefCell<RemoteUI>>>> = const {
        std::cell::RefCell::new(std::collections::BTreeMap::new())
    };
}

use crate::msgpack_rpc::packer::{mpack_w2, mpack_w2_at};

#[inline]
fn buf_pos(ui: &RemoteUI) -> usize {
    ui.packer.pos
}

fn get_ui_or_err(channel_id: u64) -> Result<std::rc::Rc<std::cell::RefCell<RemoteUI>>, Error> {
    CONNECTED_UIS
        .with(|cell| cell.borrow().get(&channel_id).cloned())
        .ok_or_else(|| {
            api_error!(
                ErrorType::ErrorTypeException,
                c"UI not attached to channel: %lld",
                channel_id as i64,
            )
        })
}

fn mpack_array_dyn16(buf: &mut PackerBuffer) -> usize {
    mpack_w(buf, 0xdc);
    let off = buf.pos;
    mpack_w2(buf, 0xFFEF);
    off
}

fn mpack_str_small(buf: &mut PackerBuffer, str_: &[u8]) {
    let len = str_.len();
    debug_assert!(len < 0x20);
    mpack_w(buf, (0xa0 | len) as u8);
    buf.owned_buf[buf.pos..buf.pos + len].copy_from_slice(str_);
    buf.pos += len;
}

/// Removes the client on the given channel from the list of UIs.
///
/// @param err  if non-NULL and there is no UI on the channel, set an error
/// @param send_error_exit  send an "error_exit" event with 0 status first
// DLLEXPORT void remote_ui_disconnect(uint64_t channel_id, Error *err, bool send_error_exit);
pub fn remote_ui_disconnect(channel_id: u64, send_error_exit: bool) -> Result<(), Error> {
    let ui_rc = get_ui_or_err(channel_id)?;
    if send_error_exit {
        let send_srv = crate::eval::vars::get_vim_var_str(crate::eval::vars::VV_SEND_SERVER);
        let chan_opt = find_channel_opt(channel_id);
        // Client may reattach via this address.
        let address = chan_opt.and_then(|chan| chan.addr.get());
        let addr = address.as_deref().unwrap_or(send_srv.as_ref());
        let mut args_items: [Object; 2] = [integer_obj(0), cstr_as_obj(Some(addr))];
        let args = Array::from_slice(&mut args_items[..2]);
        let mut ui = ui_rc.borrow_mut();
        push_call(&mut ui, c"error_exit", args);
        ui_flush_buf(&mut ui, false);
    }
    CONNECTED_UIS.with(|cell| cell.borrow_mut().remove(&channel_id));
    ui_detach_impl(&ui_rc, channel_id);
    if let Some(chan) = find_channel_opt(channel_id) {
        chan.rpc.has_ui.set(false);
    }
    Ok(())
}

/// Detaches the UI on channel `chan` (server keeps running). Sets `channel.detach`, sends an
/// "error_exit" UI event, and closes the channel.
///
/// @param chan  UI channel to disconnect.
/// @param[out] err Error details, if any.
// DLLEXPORT void ui_detach_channel(uint64_t chan, Error *err);
pub fn ui_detach_channel(chan: u64) -> Result<(), Error> {
    let Some(c) = find_channel_opt(chan) else {
        return Err(api_error!(ErrorType::ErrorTypeValidation, c"%s", E_INVCHAN));
    };
    #[cfg(windows)]
    let detach_stdio = c.streamtype == K_CHANNEL_STREAM_STDIO;
    c.detach.set(true);
    remote_ui_disconnect(chan, true)?;
    channel_close(chan, K_CHANNEL_PART_ALL, None);
    #[cfg(windows)]
    {
        os_detach_ui_console(detach_stdio);
    }
    Ok(())
}

/// Detaches every UI except `keep_chan` (server keeps running).
///
/// @param keep_chan  UI channel to preserve.
/// @return Number of UIs detached.
// DLLEXPORT size_t ui_detach_others(uint64_t keep_chan);
pub fn ui_detach_others(keep_chan: u64) -> usize {
    let mut chans = Vec::<u64>::new();
    CONNECTED_UIS.with(|cell| {
        for &chan in cell.borrow().keys() {
            if chan != keep_chan {
                chans.push(chan);
            }
        }
    });

    let mut detached: usize = 0;
    for chan in chans {
        if ui_detach_channel(chan).is_ok() {
            detached += 1;
        }
    }

    detached
}

// DLLEXPORT void remote_ui_free_all_mem(void);
pub fn remote_ui_free_all_mem() {
    CONNECTED_UIS.with(|cell| cell.borrow_mut().clear());
}

/// Wait until UI has connected.
// DLLEXPORT void remote_ui_wait_for_attach(void);
pub fn remote_ui_wait_for_attach() {
    while ui_active() == 0 {
        let events = loop_queues(crate::event::r#loop::main_loop()).events.get();
        if !multiqueue_empty(events.borrow()) {
            multiqueue_process_events(events);
        } else {
            loop_poll_events(crate::event::r#loop::main_loop(), -1);

            multiqueue_process_events(events);
        }
    }
}

/// Activates UI events on the channel.
///
/// Entry point of all UI clients.  Allows |--embed| to continue startup.
/// Implies that the client is ready to show the UI.  Adds the client to the
/// list of UIs. |nvim_list_uis()|
///
/// @note If multiple UI clients are attached, the global screen dimensions
///       degrade to the smallest client. E.g. if client A requests 80x40 but
///       client B requests 200x100, the global screen has size 80x40.
///
/// @param channel_id
/// @param width  Requested screen columns
/// @param height  Requested screen rows
/// @param options  |ui-option| map
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_ui_attach(uint64_t channel_id, Integer width, Integer height, Dict options,
//                               Error *err) FUNC_API_SINCE(1) FUNC_API_REMOTE_ONLY;
pub fn nvim_ui_attach(
    channel_id: u64,
    width: Integer,
    height: Integer,
    options: Dict,
) -> Result<(), Error> {
    if CONNECTED_UIS.with(|cell| cell.borrow().contains_key(&channel_id)) {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"UI already attached to channel: %lld",
            channel_id as i64,
        ));
    }
    if !ui_can_attach_more() {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Maximum UI count reached",
        ));
    }
    if width <= 0 || height <= 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"Expected width > 0 and height > 0",
        ));
    }

    let mut ui_box = Box::new(RemoteUI {
        rgb: true,
        r#override: false,
        composed: false,
        ui_ext: [false; K_UIEXT_COUNT],
        width: width as i32,
        height: height as i32,
        pum_nlines: 0,
        pum_pos: false,
        pum_row: -1.0,
        pum_col: -1.0,
        pum_height: 0.0,
        pum_width: 0.0,
        term_name: None,
        term_colors: 0,
        stdin_tty: false,
        stdout_tty: false,
        cell_width_px: 0,
        cell_height_px: 0,
        kitty_graphics: false,
        kitty_unicode_placeholders: false,
        terminal_mouse_shape: None,
        channel_id,
        packer: crate::msgpack_rpc::packer::PackerBuffer::new(),
        hl_id: 0,
        cursor_row: 0,
        cursor_col: 0,
        client_row: 0,
        client_col: -1,
        wildmenu_active: false,
    });
    let ui: &mut RemoteUI = &mut ui_box;

    for item in options.as_slice() {
        ui_set_option(ui, true, item.key.clone(), item.value.clone())?;
    }

    if ui.ui_ext[K_UIHL_STATE] || ui.ui_ext[K_UIMULTIGRID] {
        ui.ui_ext[K_UILINEGRID] = true;
    }
    if ui.ui_ext[K_UIMESSAGES] {
        ui.ui_ext[K_UILINEGRID] = true;
        ui.ui_ext[K_UICMDLINE] = true;
    }

    ui.hl_id = 0;
    ui.client_col = -1;
    ui.packer = PackerBuffer {
        anydata: crate::msgpack_rpc::packer::PackerData::Ui(channel_id),
        ..PackerBuffer::new()
    };
    ui.wildmenu_active = false;
    let ui_rc = std::rc::Rc::new(std::cell::RefCell::new(*ui_box));
    CONNECTED_UIS.with(|cell| {
        cell.borrow_mut()
            .insert(channel_id, std::rc::Rc::clone(&ui_rc));
    });

    screen_state().current_ui.set(channel_id);
    ui_attach_impl(&ui_rc, channel_id);

    if let Some(chan) = find_channel_opt(channel_id) {
        chan.rpc.has_ui.set(true);
    }

    may_trigger_vim_suspend_resume(false);
    Ok(())
}

/// @deprecated
// DLLEXPORT void ui_attach(uint64_t channel_id, Integer width, Integer height, Boolean enable_rgb,
//                          Error *err) FUNC_API_DEPRECATED_SINCE(1);
pub fn ui_attach(
    channel_id: u64,
    width: Integer,
    height: Integer,
    enable_rgb: Boolean,
) -> Result<(), Error> {
    let mut opts_items: [KeyValuePair; 1] = [KeyValuePair {
        key: cstr_as_string(Some(c"rgb")),
        value: boolean_obj(enable_rgb),
    }];
    let opts = Dict::from_slice(&mut opts_items[..1]);
    nvim_ui_attach(channel_id, width, height, opts)
}

/// Tells the nvim server if focus was gained or lost by the GUI
// DLLEXPORT void nvim_ui_set_focus(uint64_t channel_id, Boolean gained, Error *error)
//   FUNC_API_SINCE(11) FUNC_API_REMOTE_ONLY;
pub fn nvim_ui_set_focus(channel_id: u64, gained: Boolean) -> Result<(), Error> {
    get_ui_or_err(channel_id)?;
    if gained {
        screen_state().current_ui.set(channel_id);
        may_trigger_vim_suspend_resume(false);
    }
    do_autocmd_focusgained(gained);
    Ok(())
}

/// Deactivates UI events on the channel.
///
/// Removes the client from the list of UIs. |nvim_list_uis()|
///
/// @param channel_id
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_ui_detach(uint64_t channel_id, Error *err)
//   FUNC_API_SINCE(1) FUNC_API_REMOTE_ONLY;
pub fn nvim_ui_detach(channel_id: u64) -> Result<(), Error> {
    remote_ui_disconnect(channel_id, false)
}

/// Checks that a UI is attached on channel `channel_id`.
pub fn remote_ui_attached(channel_id: u64) -> bool {
    CONNECTED_UIS.with(|cell| cell.borrow().contains_key(&channel_id))
}

// DLLEXPORT void remote_ui_connect(uint64_t channel_id, char *server_addr, Error *err);
pub fn remote_ui_connect(channel_id: u64, server_addr: &[u8]) -> Result<(), Error> {
    let ui_rc = get_ui_or_err(channel_id)?;
    let mut args_items: [Object; 1] = [string_obj(NvimString::from_bytes(server_addr))];
    let args = Array::from_slice(&mut args_items[..1]);
    push_call(&mut ui_rc.borrow_mut(), c"connect", args);
    Ok(())
}

/// Sends a "restart" event to all UIs. (Not autogenerated because of per-channel decisions.)
///
/// @param listen_addr New server address.
/// @param reuse_addr The new server reused the --listen address, so UIs can connect via their
/// channel-stored `addr` (which may be e.g. a tunnel to that address: |remote-ssh|).
// DLLEXPORT void remote_ui_restart(String listen_addr, bool reuse_addr);
pub fn remote_ui_restart(listen_addr: NvimString, reuse_addr: bool) {
    let ui_rcs: Vec<std::rc::Rc<std::cell::RefCell<RemoteUI>>> =
        CONNECTED_UIS.with(|cell| cell.borrow().values().cloned().collect());
    for ui_rc in ui_rcs {
        let mut ui = ui_rc.borrow_mut();
        let chan = find_channel_opt(ui.channel_id).unwrap();
        let address = chan.addr.get();
        let addr = address.as_deref();
        let mut cfg_items: [KeyValuePair; 2] = [const { KeyValuePair::new() }; 2];
        let mut chan_config = Dict::from_buf(&mut cfg_items);
        *chan_config.next_slot_mut() = KeyValuePair {
            key: cstr_as_string(Some(c"detach")),
            value: boolean_obj(chan.detach.get()),
        };
        chan_config.size += 1;
        if let Some(addr_cstr) = addr {
            *chan_config.next_slot_mut() = KeyValuePair {
                key: cstr_as_string(Some(c"addr")),
                value: cstr_as_obj(Some(addr_cstr)),
            };
            chan_config.size += 1;
        }
        let via_addr = reuse_addr
            && addr.is_some_and(|a| !crate::msgpack_rpc::server::server_owns_pipe_address(a));
        let mut args_items: [Object; 2] = [
            if via_addr {
                cstr_as_obj(addr)
            } else {
                string_obj(listen_addr.clone())
            },
            dict_obj(chan_config),
        ];
        let args = Array::from_slice(&mut args_items[..2]);
        push_call(&mut ui, c"restart", args);
    }
}

// DLLEXPORT void nvim_ui_try_resize(uint64_t channel_id, Integer width, Integer height, Error *err)
//   FUNC_API_SINCE(1) FUNC_API_REMOTE_ONLY;
pub fn nvim_ui_try_resize(channel_id: u64, width: Integer, height: Integer) -> Result<(), Error> {
    let ui_rc = get_ui_or_err(channel_id)?;
    if width <= 0 || height <= 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"Expected width > 0 and height > 0",
        ));
    }
    {
        let mut ui = ui_rc.borrow_mut();
        ui.width = width as i32;
        ui.height = height as i32;
    }
    ui_refresh();
    Ok(())
}

// DLLEXPORT void nvim_ui_set_option(uint64_t channel_id, String name, Object value, Error *error)
//   FUNC_API_SINCE(1) FUNC_API_REMOTE_ONLY;
pub fn nvim_ui_set_option(channel_id: u64, name: NvimString, value: Object) -> Result<(), Error> {
    let ui_rc = get_ui_or_err(channel_id)?;
    ui_set_option_rc(&ui_rc, name, value)
}

fn ui_set_option_rc(
    ui_rc: &std::rc::Rc<std::cell::RefCell<RemoteUI>>,
    name: NvimString,
    value: Object,
) -> Result<(), Error> {
    let mut need_refresh = false;
    let mut need_ext: Option<(UIExtension, bool)> = None;
    let mut rgb_changed = false;
    let mut became_rgb = false;
    let mut res = Ok(());
    {
        let mut ui = ui_rc.borrow_mut();
        let name_bytes = name.cstr_bytes();
        if name_bytes == b"rgb" {
            let Object::Boolean(enabled) = &value else {
                return Err(api_err_exp(
                    c"rgb",
                    api_typename(ObjectType::ObjectTypeBoolean),
                    Some(api_typename(value.obj_type())),
                ));
            };
            if ui.rgb != *enabled {
                rgb_changed = true;
                became_rgb = !ui.rgb && *enabled;
            }
            ui.rgb = *enabled;
            if !ui.ui_ext[K_UILINEGRID] {
                need_refresh = true;
            }
        } else {
            let is_popupmenu = name_bytes == b"popupmenu_external";
            let mut matched_ext = None;
            for (i, ext_name) in UI_EXT_NAMES.iter().enumerate().take(K_UIEXT_COUNT) {
                if (!name.data.is_null() && name_bytes == ext_name.to_bytes())
                    || (i == K_UIPOPUPMENU && is_popupmenu)
                {
                    matched_ext = Some(i);
                    break;
                }
            }
            if let Some(i) = matched_ext {
                let Object::Boolean(boolval) = &value else {
                    return Err(api_err_exp(
                        name.as_cstr(),
                        c"Boolean",
                        Some(api_typename(value.obj_type())),
                    ));
                };
                let boolval = *boolval;
                if i == K_UILINEGRID && boolval != ui.ui_ext[i] {
                    res = Err(api_error!(
                        ErrorType::ErrorTypeValidation,
                        c"ext_linegrid option cannot be changed",
                    ));
                }
                ui.ui_ext[i] = boolval;
                need_ext = Some((i as UIExtension, boolval));
            } else {
                ui_set_option(&mut ui, false, name, value)?;
            }
        }
    }
    if rgb_changed {
        crate::terminal::terminal_on_ui_graphics_change(became_rgb);
    }
    if need_refresh {
        ui_refresh();
    } else if let Some((ext, boolval)) = need_ext {
        ui_set_ext_option(ui_rc, ext, boolval);
    }
    res
}

fn ui_set_option(
    ui: &mut RemoteUI,
    init: bool,
    name: NvimString,
    value: Object,
) -> Result<(), Error> {
    let name_bytes = name.cstr_bytes();
    if name_bytes == b"override" {
        let Object::Boolean(enabled) = &value else {
            return Err(api_err_exp(
                c"override",
                api_typename(ObjectType::ObjectTypeBoolean),
                Some(api_typename(value.obj_type())),
            ));
        };
        ui.r#override = *enabled;
        return Ok(());
    }

    if name_bytes == b"rgb" {
        let Object::Boolean(enabled) = &value else {
            return Err(api_err_exp(
                c"rgb",
                api_typename(ObjectType::ObjectTypeBoolean),
                Some(api_typename(value.obj_type())),
            ));
        };
        ui.rgb = *enabled;
        if !init && !ui.ui_ext[K_UILINEGRID] {
            ui_refresh();
        }
        return Ok(());
    }

    if name_bytes == b"term_name" {
        let Object::String(s) = &value else {
            return Err(api_err_exp(
                c"term_name",
                api_typename(ObjectType::ObjectTypeString),
                Some(api_typename(value.obj_type())),
            ));
        };
        let term_cstr = std::ffi::CString::new(s.as_bytes()).unwrap();
        set_tty_option(c"term", Some(term_cstr.clone()));
        ui.term_name = Some(term_cstr);
        return Ok(());
    }

    if name_bytes == b"term_colors" {
        let Object::Integer(colors) = &value else {
            return Err(api_err_exp(
                c"term_colors",
                api_typename(ObjectType::ObjectTypeInteger),
                Some(api_typename(value.obj_type())),
            ));
        };
        screen_state().t_colors.set(*colors as i32);
        ui.term_colors = *colors as i32;
        return Ok(());
    }

    if name_bytes == b"stdin_fd" {
        let Object::Integer(fd) = &value else {
            return Err(api_err_exp(
                c"stdin_fd",
                api_typename(ObjectType::ObjectTypeInteger),
                Some(api_typename(value.obj_type())),
            ));
        };
        if *fd < 0 {
            return Err(api_error!(
                ErrorType::ErrorTypeValidation,
                c"Invalid stdin_fd: %lld",
                *fd,
            ));
        }
        if starting_val() != NO_SCREEN {
            return Err(api_error!(
                ErrorType::ErrorTypeValidation,
                c"%s",
                c"stdin_fd can only be used with first attached UI",
            ));
        }
        exc_state().stdin_fd.set(*fd as i32);
        return Ok(());
    }

    if name_bytes == b"stdin_tty" {
        let Object::Boolean(is_tty) = &value else {
            return Err(api_err_exp(
                c"stdin_tty",
                api_typename(ObjectType::ObjectTypeBoolean),
                Some(api_typename(value.obj_type())),
            ));
        };
        if ui.channel_id == CHAN_STDIO {
            exc_state().stdin_isatty.set(*is_tty);
        }
        ui.stdin_tty = *is_tty;
        return Ok(());
    }

    if name_bytes == b"stdout_tty" {
        let Object::Boolean(is_tty) = &value else {
            return Err(api_err_exp(
                c"stdout_tty",
                api_typename(ObjectType::ObjectTypeBoolean),
                Some(api_typename(value.obj_type())),
            ));
        };
        if ui.channel_id == CHAN_STDIO {
            exc_state().stdout_isatty.set(*is_tty);
        }
        ui.stdout_tty = *is_tty;
        return Ok(());
    }

    let is_popupmenu = name_bytes == b"popupmenu_external";
    for (i, ext_name) in UI_EXT_NAMES.iter().enumerate().take(K_UIEXT_COUNT) {
        if (!name.data.is_null() && name_bytes == ext_name.to_bytes())
            || (i == K_UIPOPUPMENU && is_popupmenu)
        {
            let Object::Boolean(boolval) = &value else {
                return Err(api_err_exp(
                    name.as_cstr(),
                    c"Boolean",
                    Some(api_typename(value.obj_type())),
                ));
            };
            let boolval = *boolval;
            let mut res = Ok(());
            if !init && i == K_UILINEGRID && boolval != ui.ui_ext[i] {
                res = Err(api_error!(
                    ErrorType::ErrorTypeValidation,
                    c"ext_linegrid option cannot be changed",
                ));
            }
            ui.ui_ext[i] = boolval;
            return res;
        }
    }

    Err(api_error!(
        ErrorType::ErrorTypeValidation,
        c"Invalid UI option: '%s'",
        name,
    ))
}

/// Tell Nvim to resize a grid. Triggers a grid_resize event with the requested
/// grid size or the maximum size if it exceeds size limits.
///
/// On invalid grid handle, fails with error.
///
/// @param channel_id
/// @param grid    The handle of the grid to be changed.
/// @param width   The new requested width.
/// @param height  The new requested height.
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_ui_try_resize_grid(uint64_t channel_id, Integer grid, Integer width,
//                                        Integer height, Error *err)
//   FUNC_API_SINCE(6) FUNC_API_REMOTE_ONLY;
pub fn nvim_ui_try_resize_grid(
    channel_id: u64,
    grid: Integer,
    width: Integer,
    height: Integer,
) -> Result<(), Error> {
    get_ui_or_err(channel_id)?;
    if grid == Integer::from(crate::drawscreen::DEFAULT_GRID_HANDLE) {
        nvim_ui_try_resize(channel_id, width, height)
    } else {
        ui_grid_resize(grid as ObjHandle, width as i32, height as i32)
    }
}

/// Tells Nvim the number of elements displaying in the popupmenu, to decide
/// [<PageUp>] and [<PageDown>] movement.
///
/// @param channel_id
/// @param height  Popupmenu height, must be greater than zero.
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_ui_pum_set_height(uint64_t channel_id, Integer height, Error *err)
//   FUNC_API_SINCE(6) FUNC_API_REMOTE_ONLY;
pub fn nvim_ui_pum_set_height(channel_id: u64, height: Integer) -> Result<(), Error> {
    let ui_rc = get_ui_or_err(channel_id)?;
    let mut ui = ui_rc.borrow_mut();
    if height <= 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"Expected pum height > 0",
        ));
    }
    if !ui.ui_ext[K_UIPOPUPMENU] {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"UI must support the ext_popupmenu option",
        ));
    }
    ui.pum_nlines = height as i32;
    Ok(())
}

/// Tells Nvim the geometry of the popupmenu, to align floating windows with an
/// external popup menu.
///
/// Note that this method is not to be confused with |nvim_ui_pum_set_height()|,
/// which sets the number of visible items in the popup menu, while this
/// function sets the bounding box of the popup menu, including visual
/// elements such as borders and sliders. Floats need not use the same font
/// size, nor be anchored to exact grid corners, so one can set floating-point
/// numbers to the popup menu geometry.
///
/// @param channel_id
/// @param width   Popupmenu width.
/// @param height  Popupmenu height.
/// @param row     Popupmenu row.
/// @param col     Popupmenu height.
/// @param[out] err Error details, if any.
// DLLEXPORT void nvim_ui_pum_set_bounds(uint64_t channel_id, Float width, Float height, Float row,
//                                       Float col, Error *err)
//   FUNC_API_SINCE(7) FUNC_API_REMOTE_ONLY;
pub fn nvim_ui_pum_set_bounds(
    channel_id: u64,
    width: Float,
    height: Float,
    row: Float,
    col: Float,
) -> Result<(), Error> {
    let ui_rc = get_ui_or_err(channel_id)?;
    let mut ui = ui_rc.borrow_mut();
    if !ui.ui_ext[K_UIPOPUPMENU] {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"UI must support the ext_popupmenu option",
        ));
    }
    if width <= 0.0 {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"Expected width > 0",
        ));
    } else if height <= 0.0 {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"Expected height > 0",
        ));
    }
    ui.pum_row = row;
    ui.pum_col = col;
    ui.pum_width = width;
    ui.pum_height = height;
    ui.pum_pos = true;
    Ok(())
}

fn flush_event(ui: &mut RemoteUI) {
    if ui.packer.cur_event.is_some() {
        if let Some(off) = ui.packer.ncalls_pos {
            let ncalls = 1 + ui.packer.ncalls;
            mpack_w2_at(&mut ui.packer, off, ncalls);
        }
        ui.packer.cur_event = None;
        ui.packer.ncalls_pos = None;
        ui.packer.ncalls = 0;
    }
}

fn ui_alloc_buf(ui: &mut RemoteUI) {
    ui.packer.owned_buf = vec![0; UI_BUF_SIZE];
    ui.packer.pos = 0;
}

fn prepare_call(ui: &mut RemoteUI, name: &'static CStr) {
    if !ui.packer.owned_buf.is_empty()
        && (buf_pos(ui) > UI_BUF_SIZE - EVENT_BUF_SIZE || ui.packer.ncells_pending >= 500)
    {
        ui_flush_buf(ui, false);
    }

    if ui.packer.owned_buf.is_empty() {
        ui_alloc_buf(ui);
    }

    if ui.packer.cur_event != Some(name) {
        if ui.packer.nevents_pos.is_none() {
            mpack_array(&mut ui.packer, 3);
            mpack_uint(&mut ui.packer, 2);
            mpack_str_small(&mut ui.packer, b"redraw");
            ui.packer.nevents_pos = Some(mpack_array_dyn16(&mut ui.packer));
            debug_assert!(ui.packer.cur_event.is_none());
        }
        flush_event(ui);
        ui.packer.cur_event = Some(name);
        ui.packer.ncalls_pos = Some(mpack_array_dyn16(&mut ui.packer));
        mpack_str_small(&mut ui.packer, name.to_bytes());
        ui.packer.nevents += 1;
        ui.packer.ncalls = 1;
    } else {
        ui.packer.ncalls += 1;
    }
}

/// Pushes data into RemoteUI, to be consumed later by remote_ui_flush().
// DLLEXPORT void push_call(RemoteUI *ui, const char *name, Array args);
pub fn push_call(ui: &mut RemoteUI, name: &'static CStr, args: Array) {
    prepare_call(ui, name);
    mpack_object_array(args, &mut ui.packer);
}

pub(crate) fn ui_flush_callback(packer: &mut PackerBuffer) {
    let crate::msgpack_rpc::packer::PackerData::Ui(channel_id) = packer.anydata else {
        unreachable!()
    };
    if !packer.owned_buf.is_empty() && packer.pos != 0 {
        packer.incomplete_event = true;
        if packer.cur_event.is_some() {
            if let Some(off) = packer.ncalls_pos {
                let ncalls = 1 + packer.ncalls;
                mpack_w2_at(packer, off, ncalls);
            }
            packer.cur_event = None;
            packer.ncalls_pos = None;
            packer.ncalls = 0;
        }
        if let Some(off) = packer.nevents_pos {
            let nevents = packer.nevents;
            mpack_w2_at(packer, off, nevents);
            packer.nevents = 0;
            packer.nevents_pos = None;
        }
        let len = packer.pos;
        let mut vec = std::mem::take(&mut packer.owned_buf);
        vec.truncate(len);
        let buf = wstream_new_vec_buffer(vec);
        rpc_write_raw(channel_id, buf);
        packer.flushed_events = true;
        packer.ncells_pending = 0;
    }
    packer.owned_buf = vec![0; UI_BUF_SIZE];
    packer.pos = 0;
}

// DLLEXPORT void remote_ui_grid_clear(RemoteUI *ui, Integer grid);
pub fn remote_ui_grid_clear(ui: &mut RemoteUI, grid: Integer) {
    let mut args_items: [Object; 1] = [integer_obj(grid)];
    let args = Array::from_slice(&mut args_items[..usize::from(ui.ui_ext[K_UILINEGRID])]);
    let name = if ui.ui_ext[K_UILINEGRID] {
        c"grid_clear"
    } else {
        c"clear"
    };
    push_call(ui, name, args);
}

// DLLEXPORT void remote_ui_grid_resize(RemoteUI *ui, Integer grid, Integer width, Integer height);
pub fn remote_ui_grid_resize(ui: &mut RemoteUI, grid: Integer, width: Integer, height: Integer) {
    let mut args_items = [const { Object::new() }; 3];
    let mut size = 0;
    if ui.ui_ext[K_UILINEGRID] {
        args_items[size] = integer_obj(grid);
        size += 1;
    } else {
        ui.client_col = -1;
    }
    args_items[size] = integer_obj(width);
    size += 1;
    args_items[size] = integer_obj(height);
    size += 1;
    let args = Array::from_slice(&mut args_items[..size]);
    let name = if ui.ui_ext[K_UILINEGRID] {
        c"grid_resize"
    } else {
        c"resize"
    };
    push_call(ui, name, args);
}

// DLLEXPORT void remote_ui_grid_scroll(RemoteUI *ui, Integer grid, Integer top, Integer bot,
//                                      Integer left, Integer right, Integer rows, Integer cols);
pub fn remote_ui_grid_scroll(
    ui: &mut RemoteUI,
    grid: Integer,
    top: Integer,
    bot: Integer,
    left: Integer,
    right: Integer,
    rows: Integer,
    cols: Integer,
) {
    if ui.ui_ext[K_UILINEGRID] {
        let mut args_items: [Object; 7] = [
            integer_obj(grid),
            integer_obj(top),
            integer_obj(bot),
            integer_obj(left),
            integer_obj(right),
            integer_obj(rows),
            integer_obj(cols),
        ];
        let args = Array::from_slice(&mut args_items[..7]);
        push_call(ui, c"grid_scroll", args);
    } else {
        let mut args_items: [Object; 4] = [
            integer_obj(top),
            integer_obj(bot - 1),
            integer_obj(left),
            integer_obj(right - 1),
        ];
        push_call(
            ui,
            c"set_scroll_region",
            Array::from_slice(&mut args_items[..4]),
        );

        args_items[0] = integer_obj(rows);
        push_call(ui, c"scroll", Array::from_slice(&mut args_items[..1]));

        args_items[0] = integer_obj(0);
        args_items[1] = integer_obj(Integer::from(ui.height - 1));
        args_items[2] = integer_obj(0);
        args_items[3] = integer_obj(Integer::from(ui.width - 1));
        push_call(
            ui,
            c"set_scroll_region",
            Array::from_slice(&mut args_items[..4]),
        );
    }
}

// DLLEXPORT void remote_ui_default_colors_set(RemoteUI *ui, Integer rgb_fg, Integer rgb_bg,
//                                             Integer rgb_sp, Integer cterm_fg, Integer cterm_bg);
pub fn remote_ui_default_colors_set(
    ui: &mut RemoteUI,
    mut rgb_fg: Integer,
    mut rgb_bg: Integer,
    mut rgb_sp: Integer,
    cterm_fg: Integer,
    cterm_bg: Integer,
) {
    if !ui.ui_ext[K_UITERM_COLORS] {
        let dark = opt_vars().p_bg.first_byte() == b'd';
        if rgb_fg == -1 {
            rgb_fg = if dark { 0xFFFFFF } else { 0x000000 };
        }
        if rgb_bg == -1 {
            rgb_bg = if dark { 0x000000 } else { 0xFFFFFF };
        }
        if rgb_sp == -1 {
            rgb_sp = 0xFF0000;
        }
    }
    let mut args_items: [Object; 5] = [
        integer_obj(rgb_fg),
        integer_obj(rgb_bg),
        integer_obj(rgb_sp),
        integer_obj(cterm_fg),
        integer_obj(cterm_bg),
    ];
    push_call(
        ui,
        c"default_colors_set",
        Array::from_slice(&mut args_items[..5]),
    );

    if !ui.ui_ext[K_UILINEGRID] {
        args_items[0] = integer_obj(if ui.rgb { rgb_fg } else { cterm_fg - 1 });
        push_call(ui, c"update_fg", Array::from_slice(&mut args_items[..1]));

        args_items[0] = integer_obj(if ui.rgb { rgb_bg } else { cterm_bg - 1 });
        push_call(ui, c"update_bg", Array::from_slice(&mut args_items[..1]));

        args_items[0] = integer_obj(if ui.rgb { rgb_sp } else { -1 });
        push_call(ui, c"update_sp", Array::from_slice(&mut args_items[..1]));
    }
}

// DLLEXPORT void remote_ui_hl_attr_define(RemoteUI *ui, Integer id, HlAttrs rgb_attrs,
//                                         HlAttrs cterm_attrs, Array info);
pub fn remote_ui_hl_attr_define(
    ui: &mut RemoteUI,
    id: Integer,
    rgb_attrs: HlAttrs,
    _cterm_attrs: HlAttrs,
    info: Array,
) {
    if !ui.ui_ext[K_UILINEGRID] {
        return;
    }

    let mut rgb_items = [const { KeyValuePair::new() }; HLATTRS_DICT_SIZE];
    let mut rgb = Dict::from_buf(&mut rgb_items);
    let mut cterm_items = [const { KeyValuePair::new() }; HLATTRS_DICT_SIZE];
    let mut cterm = Dict::from_buf(&mut cterm_items);
    hlattrs2dict(&mut rgb, None, rgb_attrs, true, false);
    hlattrs2dict(&mut cterm, None, rgb_attrs, false, false);

    let url_owned;
    if rgb_attrs.url >= 0 {
        url_owned = hl_get_url(rgb_attrs.url as u32);
        *rgb.next_slot_mut() = KeyValuePair {
            key: cstr_as_string(Some(c"url")),
            value: string_obj(cstr_as_string(Some(&url_owned))),
        };
        rgb.size += 1;
    }

    let mut args_items: [Object; 4] = [
        integer_obj(id),
        dict_obj(rgb),
        dict_obj(cterm),
        array_obj(if ui.ui_ext[K_UIHL_STATE] {
            info
        } else {
            ARRAY_INIT
        }),
    ];
    let args = Array::from_slice(&mut args_items[..4]);
    push_call(ui, c"hl_attr_define", args);
}

// DLLEXPORT void remote_ui_highlight_set(RemoteUI *ui, int id);
pub fn remote_ui_highlight_set(ui: &mut RemoteUI, id: i32) {
    if ui.hl_id == id {
        return;
    }
    ui.hl_id = id;
    let mut dict_items = [const { KeyValuePair::new() }; HLATTRS_DICT_SIZE];
    let mut dict = Dict::from_buf(&mut dict_items);
    hlattrs2dict(&mut dict, None, syn_attr2entry(id), ui.rgb, false);
    let mut args_items: [Object; 1] = [dict_obj(dict)];
    let args = Array::from_slice(&mut args_items[..1]);
    push_call(ui, c"highlight_set", args);
}

/// "true" cursor used only for input focus
// DLLEXPORT void remote_ui_grid_cursor_goto(RemoteUI *ui, Integer grid, Integer row, Integer col);
pub fn remote_ui_grid_cursor_goto(ui: &mut RemoteUI, grid: Integer, row: Integer, col: Integer) {
    if ui.ui_ext[K_UILINEGRID] {
        let mut args_items: [Object; 3] = [integer_obj(grid), integer_obj(row), integer_obj(col)];
        let args = Array::from_slice(&mut args_items[..3]);
        push_call(ui, c"grid_cursor_goto", args);
    } else {
        ui.cursor_row = row;
        ui.cursor_col = col;
        remote_ui_cursor_goto(ui, row, col);
    }
}

/// emulated cursor used both for drawing and for input focus
// DLLEXPORT void remote_ui_cursor_goto(RemoteUI *ui, Integer row, Integer col);
pub fn remote_ui_cursor_goto(ui: &mut RemoteUI, row: Integer, col: Integer) {
    if ui.client_row == row && ui.client_col == col {
        return;
    }
    ui.client_row = row;
    ui.client_col = col;
    let mut args_items: [Object; 2] = [integer_obj(row), integer_obj(col)];
    let args = Array::from_slice(&mut args_items[..2]);
    push_call(ui, c"cursor_goto", args);
}

// DLLEXPORT void remote_ui_put(RemoteUI *ui, const char *cell);
pub fn remote_ui_put(ui: &mut RemoteUI, cell: &[u8]) {
    ui.client_col += 1;
    let mut args_items: [Object; 1] = [string_obj(NvimString::from_bytes(cell))];
    let args = Array::from_slice(&mut args_items[..1]);
    push_call(ui, c"put", args);
}

// DLLEXPORT void remote_ui_raw_line(RemoteUI *ui, Integer grid, Integer row, Integer startcol,
//                                   Integer endcol, Integer clearcol, Integer clearattr,
//                                   LineFlags flags, const Schar *chunk, const Sattr *attrs);
pub fn remote_ui_raw_line(
    ui: &mut RemoteUI,
    grid: Integer,
    row: Integer,
    startcol: Integer,
    endcol: Integer,
    clearcol: Integer,
    clearattr: Integer,
    flags: i32,
    chunk: &[Schar],
    attrs: &[Sattr],
) {
    if ui.ui_ext[K_UILINEGRID] {
        prepare_call(ui, c"grid_line");

        mpack_array(&mut ui.packer, 5);
        mpack_uint(&mut ui.packer, grid as u32);
        mpack_uint(&mut ui.packer, row as u32);
        mpack_uint(&mut ui.packer, startcol as u32);
        let mut lenpos = mpack_array_dyn16(&mut ui.packer);

        let mut repeat: u32 = 0;
        let ncells = (endcol - startcol) as usize;
        let mut last_hl: i32 = -1;
        let mut nelem: u32 = 0;
        let mut was_space = false;

        for i in 0..ncells {
            repeat += 1;
            if i == ncells - 1 || attrs[i] != attrs[i + 1] || chunk[i] != chunk[i + 1] {
                if UI_BUF_SIZE - buf_pos(ui) < 2 * (1 + 2 + MAX_SCHAR_SIZE + 5 + 5) + 1
                    || ui.packer.ncells_pending >= 500
                {
                    if was_space {
                        nelem += 1;
                        ui.packer.ncells_pending += 1;
                        mpack_array(&mut ui.packer, 3);
                        mpack_str_small(&mut ui.packer, b" ");
                        mpack_uint(&mut ui.packer, clearattr as u32);
                        mpack_uint(&mut ui.packer, 0);
                    }
                    mpack_w2_at(&mut ui.packer, lenpos, nelem);
                    mpack_bool(&mut ui.packer, false);
                    ui_flush_buf(ui, false);

                    prepare_call(ui, c"grid_line");
                    mpack_array(&mut ui.packer, 5);
                    mpack_uint(&mut ui.packer, grid as u32);
                    mpack_uint(&mut ui.packer, row as u32);
                    mpack_uint(&mut ui.packer, (startcol as u32) + (i as u32) - repeat + 1);
                    lenpos = mpack_array_dyn16(&mut ui.packer);
                    nelem = 0;
                    last_hl = -1;
                }
                let csize: u32 = if repeat > 1 {
                    3
                } else if attrs[i] != last_hl {
                    2
                } else {
                    1
                };
                nelem += 1;
                mpack_array(&mut ui.packer, csize);
                let size_pos = ui.packer.pos;
                ui.packer.pos += 1;
                let mut cell_buf = [0u8; MAX_SCHAR_SIZE];
                let len = schar_get_bytes(&mut cell_buf, chunk[i]);

                ui.packer.owned_buf[ui.packer.pos..ui.packer.pos + len]
                    .copy_from_slice(&cell_buf[..len]);
                ui.packer.owned_buf[size_pos] = (0xa0 | len) as u8;
                ui.packer.pos += len;

                if csize >= 2 {
                    mpack_uint(&mut ui.packer, attrs[i] as u32);

                    if csize >= 3 {
                        mpack_uint(&mut ui.packer, repeat);
                    }
                }
                ui.packer.ncells_pending += repeat.min(2) as usize;

                last_hl = attrs[i];

                repeat = 0;

                was_space = chunk[i] == schar_from_ascii(b' ');
            }
        }

        if endcol < clearcol || was_space {
            nelem += 1;
            ui.packer.ncells_pending += 1;
            mpack_array(&mut ui.packer, 3);
            mpack_str_small(&mut ui.packer, b" ");
            mpack_uint(&mut ui.packer, clearattr as u32);
            mpack_uint(&mut ui.packer, (clearcol - endcol) as u32);
        }
        mpack_w2_at(&mut ui.packer, lenpos, nelem);
        mpack_bool(&mut ui.packer, (flags & K_LINE_FLAG_WRAP) != 0);
    } else {
        let count = (endcol - startcol) as usize;
        for i in 0..count {
            remote_ui_cursor_goto(ui, row, startcol + i as Integer);

            remote_ui_highlight_set(ui, attrs[i]);

            let mut sc_buf = [0u8; MAX_SCHAR_SIZE];
            let len = schar_get_bytes(&mut sc_buf, chunk[i]);
            remote_ui_put(ui, &sc_buf[..len]);
            if utf_ambiguous_width(&sc_buf[..len]) {
                ui.client_col = -1;
            }
        }
        if endcol < clearcol {
            remote_ui_cursor_goto(ui, row, endcol);
            remote_ui_highlight_set(ui, clearattr as i32);
            if clearattr == 0 && clearcol == Integer::from(screen_state().columns_global.get()) {
                push_call(ui, c"eol_clear", ARRAY_INIT);
            } else {
                let mut c = endcol;
                while c < clearcol {
                    remote_ui_put(ui, b" ");
                    c += 1;
                }
            }
        }
    }
}

fn ui_flush_buf(ui: &mut RemoteUI, incomplete_event: bool) {
    if ui.packer.owned_buf.is_empty() || buf_pos(ui) == 0 {
        return;
    }
    ui.packer.incomplete_event = incomplete_event;

    flush_event(ui);
    if let Some(off) = ui.packer.nevents_pos {
        let nevents = ui.packer.nevents;
        mpack_w2_at(&mut ui.packer, off, nevents);
        ui.packer.nevents = 0;
        ui.packer.nevents_pos = None;
    }

    let len = buf_pos(ui);
    let mut vec = std::mem::take(&mut ui.packer.owned_buf);
    vec.truncate(len);
    let buf = wstream_new_vec_buffer(vec);
    rpc_write_raw(ui.channel_id, buf);

    ui.packer.pos = 0;

    ui.packer.flushed_events = true;
    ui.packer.ncells_pending = 0;
}

pub(crate) fn remote_ui_flush_if_incomplete(channel_id: u64) {
    if let Ok(ui_rc) = get_ui_or_err(channel_id) {
        let mut ui = ui_rc.borrow_mut();
        if ui.packer.incomplete_event {
            remote_ui_flush_pending_data(&mut ui);
        }
    }
}

/// An intentional flush (vsync) when Nvim is finished redrawing the screen
///
/// Clients can know this happened by a final "flush" event at the end of the
/// "redraw" batch.
// DLLEXPORT void remote_ui_flush(RemoteUI *ui);
pub fn remote_ui_flush(ui: &mut RemoteUI) {
    if ui.packer.nevents > 0 || ui.packer.flushed_events {
        if !ui.ui_ext[K_UILINEGRID] {
            remote_ui_cursor_goto(ui, ui.cursor_row, ui.cursor_col);
        }
        push_call(ui, c"flush", ARRAY_INIT);
        ui_flush_buf(ui, false);
        ui.packer.flushed_events = false;
    }
}

// DLLEXPORT void remote_ui_ui_send(RemoteUI *ui, String content);
pub fn remote_ui_ui_send(ui: &mut RemoteUI, content: NvimString) {
    if !ui.stdout_tty {
        return;
    }
    let mut args_items: [Object; 1] = [string_obj(content)];
    let args = Array::from_slice(&mut args_items[..1]);
    push_call(ui, c"ui_send", args);
}

// DLLEXPORT void remote_ui_flush_pending_data(RemoteUI *ui);
pub fn remote_ui_flush_pending_data(ui: &mut RemoteUI) {
    ui_flush_buf(ui, false);
}

fn translate_contents(ui: &mut RemoteUI, contents: Array) -> Array {
    let mut new_contents = Array::with_capacity(contents.size);
    for i in 0..contents.size {
        let item = contents[i].as_array().expect("array Object").clone();
        let mut new_item = Array::with_capacity(2);
        let attr = item[0].as_integer().expect("integer Object") as i32;
        if attr != 0 {
            let mut rgb_attrs = Dict::with_capacity(HLATTRS_DICT_SIZE);
            hlattrs2dict(&mut rgb_attrs, None, syn_attr2entry(attr), ui.rgb, false);
            new_item[0] = dict_obj(rgb_attrs);
        } else {
            new_item[0] = dict_obj(DICT_INIT);
        }
        new_item[1] = item[1].clone();
        new_item.size = 2;
        new_contents[i] = array_obj(new_item);
    }
    new_contents.size = contents.size;
    new_contents
}

fn translate_firstarg(ui: &mut RemoteUI, args: Array) -> Array {
    let mut new_args = Array::with_capacity(args.size);
    let contents = args[0].as_array().expect("array Object").clone();
    new_args[0] = array_obj(translate_contents(ui, contents));
    for i in 1..args.size {
        new_args[i] = args[i].clone();
    }
    new_args.size = args.size;
    new_args
}

// DLLEXPORT void remote_ui_event(RemoteUI *ui, char *name, Array args);
pub fn remote_ui_event(ui: &mut RemoteUI, mut name: &'static CStr, args: Array) {
    if !ui.ui_ext[K_UILINEGRID] {
        if name == c"cmdline_show" {
            let new_args = translate_firstarg(ui, args);
            push_call(ui, name, new_args);
            return;
        } else if name == c"cmdline_block_show" {
            let block = args[0].as_array().expect("array Object").clone();
            let mut new_block = Array::with_capacity(block.size);
            for i in 0..block.size {
                new_block[i] = array_obj(translate_contents(
                    ui,
                    block[i].as_array().expect("array Object").clone(),
                ));
            }
            new_block.size = block.size;
            let mut new_args_items: [Object; 1] = [array_obj(new_block)];
            let new_args = Array::from_slice(&mut new_args_items[..1]);
            push_call(ui, name, new_args);
            return;
        } else if name == c"cmdline_block_append" {
            let new_args = translate_firstarg(ui, args);
            push_call(ui, name, new_args);
            return;
        }
    }

    if ui.ui_ext[K_UIWILDMENU] {
        if name == c"popupmenu_show" {
            ui.wildmenu_active =
                args[4].as_integer().expect("integer Object") == -1 || !ui.ui_ext[K_UIPOPUPMENU];
            if ui.wildmenu_active {
                let items = args[0].as_array().expect("array Object").clone();
                let mut new_items = Array::with_capacity(items.size);
                for i in 0..items.size {
                    new_items[i] = items[i].as_array().expect("array Object").clone()[0].clone();
                }
                new_items.size = items.size;
                let mut new_args_items: [Object; 1] = [array_obj(new_items)];
                push_call(
                    ui,
                    c"wildmenu_show",
                    Array::from_slice(&mut new_args_items[..1]),
                );
                if args[1].as_integer().expect("integer Object") != -1 {
                    new_args_items[0] = args[1].clone();
                    push_call(
                        ui,
                        c"wildmenu_select",
                        Array::from_slice(&mut new_args_items[..1]),
                    );
                }
                return;
            }
        } else if name == c"popupmenu_select" {
            if ui.wildmenu_active {
                name = c"wildmenu_select";
            }
        } else if name == c"popupmenu_hide" && ui.wildmenu_active {
            name = c"wildmenu_hide";
        }
    }

    push_call(ui, name, args);
}

/// Sends arbitrary data to a UI. Use this instead of |nvim_chan_send()| or `io.stdout:write()`, if
/// you really want to write to the |TUI| host terminal.
///
/// Emits a "ui_send" event to all UIs with the "stdout_tty" |ui-option| set. UIs are expected to
/// write the received data to a connected TTY if one exists.
///
/// @param channel_id
/// @param content Content to write to the TTY. |api-string|
/// @param[out] err Error details, if any
// DLLEXPORT void nvim_ui_send(uint64_t channel_id, String content, Error *err) FUNC_API_SINCE(14);
pub fn nvim_ui_send(_channel_id: u64, content: NvimString) -> Result<(), Error> {
    let restore_term_images = crate::ui::ui_kitty_graphics_capable()
        && crate::terminal::kitty_contains_delete_all_apc(content.as_bytes());
    ui_call_ui_send(content);
    if restore_term_images {
        crate::terminal::terminal_reupload_all_kitty_images();
    }
    Ok(())
}

pub fn remote_ui_mode_info_set(ui: &mut RemoteUI, enabled: Boolean, cursor_styles: Array) {
    let mut items = [boolean_obj(enabled), array_obj(cursor_styles)];
    let args = Array::from_slice(&mut items[..2]);
    push_call(ui, c"mode_info_set", args);
}

pub fn remote_ui_update_menu(ui: &mut RemoteUI) {
    push_call(ui, c"update_menu", ARRAY_INIT);
}

pub fn remote_ui_busy_start(ui: &mut RemoteUI) {
    push_call(ui, c"busy_start", ARRAY_INIT);
}

pub fn remote_ui_busy_stop(ui: &mut RemoteUI) {
    push_call(ui, c"busy_stop", ARRAY_INIT);
}

pub fn remote_ui_mouse_on(ui: &mut RemoteUI) {
    push_call(ui, c"mouse_on", ARRAY_INIT);
}

pub fn remote_ui_mouse_off(ui: &mut RemoteUI) {
    push_call(ui, c"mouse_off", ARRAY_INIT);
}

pub fn remote_ui_mode_change(ui: &mut RemoteUI, mode: NvimString, mode_idx: Integer) {
    let mut items = [string_obj(mode), integer_obj(mode_idx)];
    let args = Array::from_slice(&mut items[..2]);
    push_call(ui, c"mode_change", args);
}

pub fn remote_ui_bell(ui: &mut RemoteUI) {
    push_call(ui, c"bell", ARRAY_INIT);
}

pub fn remote_ui_visual_bell(ui: &mut RemoteUI) {
    push_call(ui, c"visual_bell", ARRAY_INIT);
}

pub fn remote_ui_suspend(ui: &mut RemoteUI) {
    push_call(ui, c"suspend", ARRAY_INIT);
}

pub fn remote_ui_set_title(ui: &mut RemoteUI, title: NvimString) {
    let mut items = [string_obj(title)];
    let args = Array::from_slice(&mut items[..1]);
    push_call(ui, c"set_title", args);
}

pub fn remote_ui_set_icon(ui: &mut RemoteUI, icon: NvimString) {
    let mut items = [string_obj(icon)];
    let args = Array::from_slice(&mut items[..1]);
    push_call(ui, c"set_icon", args);
}

pub fn remote_ui_screenshot(ui: &mut RemoteUI, path: NvimString) {
    let mut items = [string_obj(path)];
    let args = Array::from_slice(&mut items[..1]);
    push_call(ui, c"screenshot", args);
}

pub fn remote_ui_option_set(ui: &mut RemoteUI, name: NvimString, value: Object) {
    let mut items = [string_obj(name), value];
    let args = Array::from_slice(&mut items[..2]);
    push_call(ui, c"option_set", args);
}

pub fn remote_ui_chdir(ui: &mut RemoteUI, path: NvimString) {
    let mut items = [string_obj(path)];
    let args = Array::from_slice(&mut items[..1]);
    push_call(ui, c"chdir", args);
}

pub fn remote_ui_hl_group_set(ui: &mut RemoteUI, name: NvimString, id: Integer) {
    let mut items = [string_obj(name), integer_obj(id)];
    let args = Array::from_slice(&mut items[..2]);
    push_call(ui, c"hl_group_set", args);
}

pub fn remote_ui_msg_set_pos(
    ui: &mut RemoteUI,
    grid: Integer,
    row: Integer,
    scrolled: Boolean,
    sep_char: NvimString,
    zindex: Integer,
    compindex: Integer,
) {
    let mut items = [
        integer_obj(grid),
        integer_obj(row),
        boolean_obj(scrolled),
        string_obj(sep_char),
        integer_obj(zindex),
        integer_obj(compindex),
    ];
    let args = Array::from_slice(&mut items[..6]);
    push_call(ui, c"msg_set_pos", args);
}

pub fn remote_ui_win_viewport(
    ui: &mut RemoteUI,
    grid: Integer,
    win: ObjHandle,
    topline: Integer,
    botline: Integer,
    curline: Integer,
    curcol: Integer,
    line_count: Integer,
    scroll_delta: Integer,
) {
    let mut items = [
        integer_obj(grid),
        window_obj(win),
        integer_obj(topline),
        integer_obj(botline),
        integer_obj(curline),
        integer_obj(curcol),
        integer_obj(line_count),
        integer_obj(scroll_delta),
    ];
    let args = Array::from_slice(&mut items[..8]);
    push_call(ui, c"win_viewport", args);
}

pub fn remote_ui_win_viewport_margins(
    ui: &mut RemoteUI,
    grid: Integer,
    win: ObjHandle,
    top: Integer,
    bottom: Integer,
    left: Integer,
    right: Integer,
) {
    let mut items = [
        integer_obj(grid),
        window_obj(win),
        integer_obj(top),
        integer_obj(bottom),
        integer_obj(left),
        integer_obj(right),
    ];
    let args = Array::from_slice(&mut items[..6]);
    push_call(ui, c"win_viewport_margins", args);
}

pub fn remote_ui_error_exit(ui: &mut RemoteUI, status: Integer, addr: NvimString) {
    let mut items = [integer_obj(status), string_obj(addr)];
    let args = Array::from_slice(&mut items[..2]);
    push_call(ui, c"error_exit", args);
}

pub fn remote_ui_set_restart_on_crash_exit(ui: &mut RemoteUI, progpath: NvimString, argv: Array) {
    let mut items = [string_obj(progpath), array_obj(argv)];
    let args = Array::from_slice(&mut items[..2]);
    push_call(ui, c"_set_restart_on_crash_exit", args);
}
