#![deny(unsafe_code)]

//! UI subsystem (`src/nvim/ui.c`).

use crate::api::extmark::describe_ns;
use crate::api::private::helpers::{
    api_error, array_obj, boolean_obj, cstr_as_string, float_obj, integer_obj, string_obj,
    window_obj,
};
use crate::api::private::validate::Dict;
use crate::api::private::validate::{Array, Error, ErrorType, KeyValuePair, NvimString, Object};
use crate::api::ui::{
    K_LINE_FLAG_WRAP, K_UICMDLINE, K_UIEXT_COUNT, K_UIHL_STATE, K_UILINEGRID, K_UIMESSAGES,
    K_UIMULTIGRID, K_UITERM_COLORS, remote_ui_bell, remote_ui_busy_start, remote_ui_busy_stop,
    remote_ui_chdir, remote_ui_default_colors_set, remote_ui_error_exit, remote_ui_event,
    remote_ui_flush, remote_ui_grid_clear, remote_ui_grid_cursor_goto, remote_ui_grid_resize,
    remote_ui_grid_scroll, remote_ui_hl_attr_define, remote_ui_hl_group_set, remote_ui_mode_change,
    remote_ui_mode_info_set, remote_ui_mouse_off, remote_ui_mouse_on, remote_ui_msg_set_pos,
    remote_ui_option_set, remote_ui_raw_line, remote_ui_screenshot, remote_ui_set_icon,
    remote_ui_set_restart_on_crash_exit, remote_ui_set_title, remote_ui_suspend, remote_ui_ui_send,
    remote_ui_update_menu, remote_ui_visual_bell, remote_ui_win_viewport,
    remote_ui_win_viewport_margins,
};
use crate::api::win_config::UIExtension;
use crate::autocmd::do_autocmd_uienter;
use crate::buffer::resettitle;
use crate::context::{CONTEXT_INIT, K_CTX_COUNT, ctx_free, ctx_load, ctx_save};
use crate::cursor_shape::{cursor_get_mode_idx, mode_style_array, shape_table_entry};
use crate::drawscreen::{DEFAULT_GRID_HANDLE, conceal_check_cursor_line, screen_resize};
use crate::event::multiqueue::{Event, multiqueue_free, multiqueue_put_event};
use crate::ex_getln::cmdline_ui_flush;
use crate::globals::*;
use crate::grid::{Sattr, Schar, ScreenGrid, get_win_by_grid_handle};
use crate::highlight::{highlight_use_hlstate, ui_send_all_hls};
use crate::log::{LOGLVL_ERR, logmsg};
use crate::lua::converter::LuaRef;
use crate::lua::executor::{K_RET_NIL_BOOL, api_free_luaref, nlua_call_ref_ctx};
use crate::message::{
    msg, msg_ext_ui_flush, msg_schedule_semsg, msg_schedule_semsg_multiline, msg_scroll_flush,
    msg_source, msg_ui_refresh,
};
use crate::msgpack_rpc::packer::{Integer, ObjHandle};
use crate::option::{K_OPT_CMDHEIGHT, set_option_value, ui_refresh_options};
use crate::option_vars::*;
use crate::os::fs::{MAXPATHL, os_dirname};
use crate::os::time::{os_hrtime, os_sleep};
use crate::strings::gettext;
use crate::ui_compositor::{
    ui_comp_attach, ui_comp_detach, ui_comp_get_grid_at_coord, ui_comp_grid_cursor_goto,
    ui_comp_grid_resize, ui_comp_grid_scroll, ui_comp_init, ui_comp_msg_set_pos, ui_comp_raw_line,
    ui_comp_should_draw,
};
use crate::window::{win_set_inner_size, win_ui_flush};
use crate::winfloat::win_config_float;
use std::ffi::CStr;
use std::ptr;

const MAX_UI_COUNT: usize = 16;
const SHAPE_IDX_N: i32 = 0;
const SHAPE_IDX_R: i32 = 3;

pub(crate) const K_UIGLOBAL_COUNT: usize = K_UILINEGRID;
const K_UIFLOAT_DEBUG: usize = 9;

pub(crate) const K_LINE_FLAG_INVALID: i32 = 2;

const K_OPT_BO_FLAG_ALL: u32 = 0x01;
const K_OPT_RDB_FLAG_LINE: u32 = 0x10;
const K_OPT_RDB_FLAG_FLUSH: u32 = 0x20;

const K_MOUSE_NORMAL: i32 = b'n' as i32;
const K_MOUSE_RETURN: i32 = b'r' as i32;
const K_MOUSE_INSERT: i32 = b'i' as i32;
const K_MOUSE_COMMAND_CONST: i32 = b'c' as i32;
const K_MOUSE_HELP: u8 = b'h';
const MOUSE_A: &CStr = c"nvich";

use crate::change::HLF_W;
use crate::decoration_provider::CB_MAX_ERROR;
#[cfg(debug_assertions)]
use crate::log::LOGLVL_DBG;
use crate::mouse::K_MOUSE_VISUAL;
use crate::msgpack_rpc::channel::RemoteUI;
use crate::state::{
    MODE_ASKMORE, MODE_CMDLINE, MODE_EXTERNCMD, MODE_HITRETURN, MODE_INSERT, MODE_SETWSIZE,
};

struct UIEventCallback {
    cb: LuaRef,
    errors: u8,
    ext_widgets: [bool; K_UIGLOBAL_COUNT],
}

impl Drop for UIEventCallback {
    fn drop(&mut self) {
        api_free_luaref(self.cb);
    }
}

struct UiState {
    uis: std::cell::RefCell<Vec<std::rc::Rc<std::cell::RefCell<RemoteUI>>>>,
    ui_ext: std::cell::Cell<[bool; K_UIEXT_COUNT]>,
    ui_mode_idx: std::cell::Cell<i32>,
    cursor_row: std::cell::Cell<i32>,
    cursor_col: std::cell::Cell<i32>,
    pending_cursor_update: std::cell::Cell<bool>,
    busy: std::cell::Cell<i32>,
    pending_mode_info_update: std::cell::Cell<bool>,
    pending_mode_update: std::cell::Cell<bool>,
    cursor_grid_handle: std::cell::Cell<ObjHandle>,
    ui_event_cbs: std::cell::RefCell<std::collections::BTreeMap<u32, UIEventCallback>>,
    ui_cb_ext: std::cell::Cell<[bool; K_UIEXT_COUNT]>,
    has_mouse: std::cell::Cell<bool>,
    pending_has_mouse: std::cell::Cell<Option<bool>>,
    pending_default_colors: std::cell::Cell<bool>,
    cwd: std::cell::RefCell<Option<std::ffi::CString>>,
    beep_count: std::cell::Cell<i32>,
    beep_start_time: std::cell::Cell<u64>,
    ui_flush_was_busy: std::cell::Cell<bool>,
    ui_flush_cursor_was_obscured: std::cell::Cell<bool>,
    #[cfg(debug_assertions)]
    uilog_seen: std::cell::Cell<usize>,
    #[cfg(debug_assertions)]
    uilog_last_event: std::cell::Cell<Option<&'static std::ffi::CStr>>,
}

impl UiState {
    const fn new() -> Self {
        Self {
            uis: std::cell::RefCell::new(Vec::new()),
            ui_ext: std::cell::Cell::new([false; K_UIEXT_COUNT]),
            ui_mode_idx: std::cell::Cell::new(SHAPE_IDX_N),
            cursor_row: std::cell::Cell::new(0),
            cursor_col: std::cell::Cell::new(0),
            pending_cursor_update: std::cell::Cell::new(false),
            busy: std::cell::Cell::new(0),
            pending_mode_info_update: std::cell::Cell::new(false),
            pending_mode_update: std::cell::Cell::new(false),
            cursor_grid_handle: std::cell::Cell::new(DEFAULT_GRID_HANDLE),
            ui_event_cbs: std::cell::RefCell::new(std::collections::BTreeMap::new()),
            ui_cb_ext: std::cell::Cell::new([false; K_UIEXT_COUNT]),
            has_mouse: std::cell::Cell::new(false),
            pending_has_mouse: std::cell::Cell::new(None),
            pending_default_colors: std::cell::Cell::new(false),
            cwd: std::cell::RefCell::new(None),
            beep_count: std::cell::Cell::new(0),
            beep_start_time: std::cell::Cell::new(0),
            ui_flush_was_busy: std::cell::Cell::new(false),
            ui_flush_cursor_was_obscured: std::cell::Cell::new(false),
            #[cfg(debug_assertions)]
            uilog_seen: std::cell::Cell::new(0),
            #[cfg(debug_assertions)]
            uilog_last_event: std::cell::Cell::new(None),
        }
    }
}

std::thread_local! {
    static UI_STATE: UiState = const { UiState::new() };
}

#[inline]
fn ui_state<R>(f: impl FnOnce(&UiState) -> R) -> R {
    UI_STATE.with(f)
}

#[inline]
fn ui_rcs() -> Vec<std::rc::Rc<std::cell::RefCell<RemoteUI>>> {
    ui_state(|st| st.uis.borrow().clone())
}

pub fn ui_init() {
    screen_state().default_grid.handle.set(1);
    msg_state()
        .msg_grid_adj
        .target
        .set(crate::grid::GridTarget::Default);
    ui_comp_init();
}

pub fn ui_free_all_mem() {
    ui_state(|st| {
        st.ui_event_cbs.borrow_mut().clear();
        *st.uis.borrow_mut() = Vec::new();
        *st.cwd.borrow_mut() = None;
    });

    if let Some(events) = screen_state().resize_events.get().opt() {
        multiqueue_free(events);
    }
}

pub fn ui_rgb_attached() -> bool {
    if opt_vars().p_tgc.get() {
        return true;
    }
    for ui_rc in ui_rcs() {
        let ui = ui_rc.borrow();
        let is_tui = ui.stdin_tty || ui.stdout_tty;
        if !is_tui && ui.rgb {
            return true;
        }
    }
    false
}

pub fn ui_gui_attached() -> bool {
    for ui_rc in ui_rcs() {
        let ui = ui_rc.borrow();
        let is_tui = ui.stdin_tty || ui.stdout_tty;
        if !is_tui {
            return true;
        }
    }
    false
}

pub fn ui_override() -> bool {
    for ui_rc in ui_rcs() {
        if ui_rc.borrow().r#override {
            return true;
        }
    }
    false
}

pub fn ui_active() -> usize {
    ui_state(|st| st.uis.borrow().len())
}

pub fn ui_refresh() {
    if screen_state().ui_client_channel_id.get() != 0 {
        std::process::abort();
    }

    let mut width = i32::MAX;
    let mut height = i32::MAX;
    let active = ui_active() != 0;
    let mut ext_widgets = [active; K_UIEXT_COUNT];
    let inclusive = ui_override();
    for ui_rc in ui_rcs() {
        let ui = ui_rc.borrow();
        width = width.min(ui.width);
        height = height.min(ui.height);
        for (j, widget) in ext_widgets.iter_mut().enumerate().take(K_UIEXT_COUNT) {
            *widget &= ui.ui_ext[j] || inclusive;
        }
    }

    let (had_message, ui_cb_ext) = ui_state(|st| {
        st.cursor_row.set(0);
        st.cursor_col.set(0);
        st.pending_cursor_update.set(true);
        (st.ui_ext.get()[K_UIMESSAGES], st.ui_cb_ext.get())
    });

    for (i, &widget) in ext_widgets.iter().enumerate().take(K_UIEXT_COUNT) {
        let val = widget | ui_cb_ext[i];
        ui_state(|st| {
            let mut ext = st.ui_ext.get();
            ext[i] = val;
            st.ui_ext.set(ext);
        });
        if i < K_UIGLOBAL_COUNT {
            ui_call_option_set(cstr_as_string(Some(UI_EXT_NAMES[i])), boolean_obj(val));
        }
    }

    if had_message != ui_state(|st| st.ui_ext.get()[K_UIMESSAGES]) {
        if screen_state().ui_refresh_cmdheight.get() {
            set_option_value(
                K_OPT_CMDHEIGHT,
                integer_obj(Integer::from(had_message)),
                0,
                true,
                None,
            );
            for tp in for_all_tabpages_ptr() {
                tp.tp_ch_used.set(i64::from(had_message));
            }
        }
        msg_scroll_flush();
    }
    msg_ui_refresh();

    if !active {
        return;
    }

    if screen_state().updating_screen.get() {
        ui_schedule_refresh();
        return;
    }

    ui_default_colors_set();

    let save_p_lz = opt_vars().p_lz.get();
    opt_vars().p_lz.set(false);
    screen_resize(width, height);
    opt_vars().p_lz.set(save_p_lz);

    ui_mode_info_set();
    ui_state(|st| st.pending_mode_update.set(true));
    ui_cursor_shape();
    ui_state(|st| st.pending_has_mouse.set(None));
}

pub fn ui_pum_get_height() -> i32 {
    let mut pum_height: i32 = 0;
    for ui_rc in ui_rcs() {
        let ui_pum_height = ui_rc.borrow().pum_nlines;
        if ui_pum_height != 0 {
            pum_height = if pum_height != 0 {
                pum_height.min(ui_pum_height)
            } else {
                ui_pum_height
            };
        }
    }
    pum_height
}

pub fn ui_pum_get_pos(pwidth: &mut f64, pheight: &mut f64, prow: &mut f64, pcol: &mut f64) -> bool {
    for ui_rc in ui_rcs() {
        let ui = ui_rc.borrow();
        if !ui.pum_pos {
            continue;
        }
        *pwidth = ui.pum_width;
        *pheight = ui.pum_height;
        *prow = ui.pum_row;
        *pcol = ui.pum_col;
        return true;
    }
    false
}

pub fn ui_refresh_event() {
    ui_refresh();
}

pub fn ui_schedule_refresh() {
    multiqueue_put_event(screen_state().resize_events.get(), Event::UiRefresh);
}

pub fn ui_default_colors_set() {
    ui_state(|st| st.pending_default_colors.set(true));
    if starting_val() == 0 {
        ui_may_set_default_colors();
    }
}

fn ui_may_set_default_colors() {
    if ui_state(|st| st.pending_default_colors.replace(false)) {
        ui_call_default_colors_set(
            Integer::from(screen_state().normal_fg.get()),
            Integer::from(screen_state().normal_bg.get()),
            Integer::from(screen_state().normal_sp.get()),
            Integer::from(screen_state().cterm_normal_fg_color.get()),
            Integer::from(screen_state().cterm_normal_bg_color.get()),
        );
    }
}

pub fn ui_busy_start() {
    let prev = ui_state(|st| {
        let p = st.busy.get();
        st.busy.set(p + 1);
        p
    });
    if prev == 0 {
        ui_call_busy_start();
    }
}

pub fn ui_busy_stop() {
    let b = ui_state(|st| {
        let b = st.busy.get() - 1;
        st.busy.set(b);
        b
    });
    if b == 0 {
        ui_call_busy_stop();
    }
}

pub fn vim_beep(val: u32) {
    if msg_state().emsg_silent.get() != 0 || msg_state().in_assert_fails.get() {
        msg_state()
            .did_beep_silent
            .set(msg_state().did_beep_silent.get() + (1));
        return;
    }
    msg_state().did_beep.set(msg_state().did_beep.get() + (1));

    if (opt_vars().bo_flags.get() & val) == 0
        && (opt_vars().bo_flags.get() & K_OPT_BO_FLAG_ALL) == 0
    {
        let now = os_hrtime();
        let count = ui_state(|st| {
            let start = st.beep_start_time.get();
            if start == 0 || now.wrapping_sub(start) > 500_000_000 {
                st.beep_count.set(0);
                st.beep_start_time.set(now);
            }
            let c = st.beep_count.get() + 1;
            st.beep_count.set(c);
            c
        });
        if count <= 3 {
            if opt_vars().p_vb.get() {
                ui_call_visual_bell();
            } else {
                ui_call_bell();
            }
        }
    }

    if crate::strings::vim_haschr(&opt_vars().p_debug.as_cstr(), b'e' as i32) {
        msg_source(HLF_W);
        msg(gettext(c"Beep!"), HLF_W);
    }
}

pub fn do_autocmd_uienter_all() {
    for ui_rc in ui_rcs() {
        let chan_id = ui_rc.borrow().channel_id;
        do_autocmd_uienter(chan_id, true);
    }
}

pub fn ui_can_attach_more() -> bool {
    ui_state(|st| st.uis.borrow().len()) < MAX_UI_COUNT
}

pub fn ui_attach_impl(ui_rc: &std::rc::Rc<std::cell::RefCell<RemoteUI>>, chanid: u64) {
    if ui_state(|st| st.uis.borrow().len()) >= MAX_UI_COUNT {
        std::process::abort();
    }
    {
        let mut ui = ui_rc.borrow_mut();
        if !ui.ui_ext[K_UIMULTIGRID]
            && !ui.ui_ext[K_UIFLOAT_DEBUG]
            && screen_state().ui_client_channel_id.get() == 0
        {
            ui_comp_attach(&mut ui);
        }
    }

    ui_state(|st| st.uis.borrow_mut().push(std::rc::Rc::clone(ui_rc)));
    ui_refresh_options();
    resettitle();

    ui_state(|st| *st.cwd.borrow_mut() = None);

    let ui_ext = ui_rc.borrow().ui_ext;
    for (i, &ext_val) in ui_ext
        .iter()
        .enumerate()
        .take(K_UIEXT_COUNT)
        .skip(K_UIGLOBAL_COUNT)
    {
        ui_set_ext_option(ui_rc, i as UIExtension, ext_val);
    }

    let mut sent = false;
    if ui_ext[K_UIHL_STATE] {
        sent = highlight_use_hlstate();
    }
    if !sent {
        ui_send_all_hls(&mut ui_rc.borrow_mut());
    }

    // Resend window grids; the new UI has never seen their contents.
    if ui_ext[K_UIMULTIGRID] {
        for tp in for_all_tabpages_ptr() {
            for wp in for_all_windows_in_tab_ptr(&tp) {
                wp.w_grid_alloc.valid.set(false);
            }
        }
    }
    ui_refresh();

    do_autocmd_uienter(chanid, true);
    crate::terminal::terminal_on_ui_graphics_change(false);
}

pub fn ui_detach_impl(ui_rc: &std::rc::Rc<std::cell::RefCell<RemoteUI>>, chanid: u64) {
    let is_empty = ui_state(|st| {
        let mut uis = st.uis.borrow_mut();
        if uis.len() > MAX_UI_COUNT {
            std::process::abort();
        }
        let Some(shift_index) = uis.iter().position(|u| std::rc::Rc::ptr_eq(u, ui_rc)) else {
            std::process::abort();
        };
        uis.remove(shift_index);
        uis.is_empty()
    });

    if !is_empty && !exc_state().exiting.get() {
        ui_schedule_refresh();
    }

    {
        let mut ui = ui_rc.borrow_mut();
        if !ui.ui_ext[K_UIMULTIGRID] && !ui.ui_ext[K_UIFLOAT_DEBUG] {
            ui_comp_detach(&mut ui);
        }
    }

    do_autocmd_uienter(chanid, false);
    crate::terminal::terminal_on_ui_graphics_change(false);
}

pub fn ui_set_cell_size(channel_id: u64, cell_width_px: u32, cell_height_px: u32) {
    let changed = ui_state(|st| {
        let uis = st.uis.borrow();
        let Some(ui_rc) = uis.iter().find(|u| u.borrow().channel_id == channel_id) else {
            return false;
        };
        let mut ui = ui_rc.borrow_mut();
        if ui.cell_width_px == cell_width_px && ui.cell_height_px == cell_height_px {
            return false;
        }
        ui.cell_width_px = cell_width_px;
        ui.cell_height_px = cell_height_px;
        true
    });
    if changed {
        crate::terminal::terminal_on_ui_graphics_change(false);
    }
}

pub fn ui_set_kitty_graphics(channel_id: u64, supported: bool, unicode_placeholders: bool) {
    let (changed, became_capable) = ui_state(|st| {
        let uis = st.uis.borrow();
        let Some(ui_rc) = uis.iter().find(|u| u.borrow().channel_id == channel_id) else {
            return (false, false);
        };
        let mut ui = ui_rc.borrow_mut();
        if ui.kitty_graphics == supported && ui.kitty_unicode_placeholders == unicode_placeholders {
            return (false, false);
        }
        let was_capable = ui.kitty_graphics && ui.kitty_unicode_placeholders;
        ui.kitty_graphics = supported;
        ui.kitty_unicode_placeholders = unicode_placeholders;
        let now_capable = supported && unicode_placeholders;
        (true, !was_capable && now_capable)
    });
    if changed {
        crate::terminal::terminal_on_ui_graphics_change(became_capable);
    }
}

pub fn ui_cell_pixel_size() -> (u32, u32) {
    ui_state(|st| {
        for ui_rc in st.uis.borrow().iter() {
            let ui = ui_rc.borrow();
            if ui.cell_width_px > 0 && ui.cell_height_px > 0 {
                return (ui.cell_width_px, ui.cell_height_px);
            }
        }
        (0, 0)
    })
}

pub fn ui_host_kitty_graphics() -> (bool, bool) {
    ui_state(|st| {
        let mut any_supported = false;
        let mut any_unicode_placeholders = false;
        for ui_rc in st.uis.borrow().iter() {
            let ui = ui_rc.borrow();
            if !ui.stdout_tty || !ui.rgb {
                continue;
            }
            if ui.kitty_graphics {
                any_supported = true;
                if ui.kitty_unicode_placeholders {
                    any_unicode_placeholders = true;
                }
            }
        }
        (any_supported, any_unicode_placeholders)
    })
}

pub fn ui_kitty_graphics_capable() -> bool {
    crate::os::ghostty_vt::kitty_graphics_available() == Some(true)
        && ui_host_kitty_graphics() == (true, true)
}

/// Whether local temp-file (`t=t`) image transport to the host terminal is safe.
pub fn ui_kitty_temp_file_allowed() -> bool {
    #[cfg(unix)]
    {
        if crate::os::env::os_env_exists(c"SSH_CONNECTION", true)
            || crate::os::env::os_env_exists(c"SSH_TTY", true)
            || crate::os::env::os_env_exists(c"SSH_CLIENT", true)
        {
            return false;
        }
        ui_state(|st| {
            let uis = st.uis.borrow();
            let mut count = 0usize;
            let mut is_stdio = false;
            for ui_rc in uis.iter() {
                let ui = ui_rc.borrow();
                if ui.stdout_tty && ui.rgb && ui.kitty_graphics && ui.kitty_unicode_placeholders {
                    count += 1;
                    is_stdio = ui.channel_id == crate::api::ui::CHAN_STDIO;
                }
            }
            count == 1 && is_stdio
        })
    }
    #[cfg(not(unix))]
    {
        false
    }
}

pub fn ui_set_ext_option(
    ui_rc: &std::rc::Rc<std::cell::RefCell<RemoteUI>>,
    ext: UIExtension,
    active: bool,
) {
    let idx = ext as usize;
    if idx < K_UIGLOBAL_COUNT {
        ui_refresh();
        return;
    }
    let name = UI_EXT_NAMES[idx];
    if name.to_bytes().first() != Some(&b'_') || active {
        remote_ui_option_set(
            &mut ui_rc.borrow_mut(),
            cstr_as_string(Some(name)),
            boolean_obj(active),
        );
    }
    if idx == K_UITERM_COLORS {
        ui_default_colors_set();
    }
}

// Own the cells across UI dispatch, which may re-enter the editor.
fn ui_line_snapshot(
    grid: &ScreenGrid,
    row: i32,
    startcol: i32,
    endcol: i32,
) -> (Vec<Schar>, Vec<Sattr>) {
    let off = grid.line_offset.borrow()[row as usize] + startcol as usize;
    // Consumers synthesize the cleared cells between endcol and clearcol.
    let ncells = (endcol - startcol) as usize;
    (
        grid.chars.borrow()[off..off + ncells].to_vec(),
        grid.attrs.borrow()[off..off + ncells].to_vec(),
    )
}

pub fn ui_line(
    grid: &ScreenGrid,
    row: i32,
    invalid_row: bool,
    startcol: i32,
    endcol: i32,
    clearcol: i32,
    clearattr: i32,
    wrap: bool,
) {
    debug_assert!(0 <= row && row < grid.rows.get());
    let mut flags = if wrap { K_LINE_FLAG_WRAP } else { 0 };
    if startcol == 0 && invalid_row {
        flags |= K_LINE_FLAG_INVALID;
    }

    ui_may_set_default_colors();

    let (chars_slice, attrs_slice) = ui_line_snapshot(grid, row, startcol, endcol);
    ui_call_raw_line(
        Integer::from(grid.handle.get()),
        Integer::from(row),
        Integer::from(startcol),
        Integer::from(endcol),
        Integer::from(clearcol),
        Integer::from(clearattr),
        flags,
        &chars_slice,
        &attrs_slice,
    );

    if opt_vars().p_wd.get() != 0 && (opt_vars().rdb_flags.get() & K_OPT_RDB_FLAG_LINE) != 0 {
        ui_call_grid_cursor_goto(
            Integer::from(grid.handle.get()),
            Integer::from(row),
            Integer::from(clearcol.min(grid.cols.get() - 1)),
        );
        ui_call_flush();
        os_sleep(opt_vars().p_wd.get().unsigned_abs());
        ui_state(|st| st.pending_cursor_update.set(true));
    }
}

pub fn ui_cursor_goto(new_row: i32, new_col: i32) {
    ui_grid_cursor_goto(DEFAULT_GRID_HANDLE, new_row, new_col);
}

pub fn ui_grid_cursor_goto(grid_handle: ObjHandle, new_row: i32, new_col: i32) {
    ui_state(|st| {
        if new_row == st.cursor_row.get()
            && new_col == st.cursor_col.get()
            && grid_handle == st.cursor_grid_handle.get()
        {
            return;
        }
        st.cursor_row.set(new_row);
        st.cursor_col.set(new_col);
        st.cursor_grid_handle.set(grid_handle);
        st.pending_cursor_update.set(true);
    });
}

pub fn ui_check_cursor_grid(grid_handle: ObjHandle) {
    ui_state(|st| {
        if st.cursor_grid_handle.get() == grid_handle {
            st.pending_cursor_update.set(true);
        }
    });
}

pub fn ui_mode_info_set() {
    ui_state(|st| st.pending_mode_info_update.set(true));
}

pub fn ui_current_row() -> i32 {
    ui_state(|st| st.cursor_row.get())
}

pub fn ui_current_col() -> i32 {
    ui_state(|st| st.cursor_col.get())
}

pub fn ui_flush() {
    debug_assert!(screen_state().ui_client_channel_id.get() == 0);
    if ui_active() == 0 {
        return;
    }

    if (edit_state().state_global.get() & MODE_CMDLINE) == 0
        && curwin().w_floating.get()
        && curwin().config_hide()
    {
        if !ui_state(|st| st.ui_flush_was_busy.replace(true)) {
            ui_call_busy_start();
        }
    } else if ui_state(|st| st.ui_flush_was_busy.replace(false)) {
        ui_call_busy_stop();
    }

    win_ui_flush(false);
    if input_state().textlock.get() == 0 && input_state().expr_map_lock.get() == 0 {
        cmdline_ui_flush();
        msg_ext_ui_flush();
    }
    msg_scroll_flush();

    if ui_state(|st| st.pending_cursor_update.get()) {
        let (grid_handle, row, col) = ui_state(|st| {
            (
                st.cursor_grid_handle.get(),
                st.cursor_row.get(),
                st.cursor_col.get(),
            )
        });
        ui_call_grid_cursor_goto(
            Integer::from(grid_handle),
            Integer::from(row),
            Integer::from(col),
        );
        ui_state(|st| st.pending_cursor_update.set(false));
        win_ui_flush(false);
    }
    if ui_state(|st| st.pending_mode_info_update.get()) {
        let style = mode_style_array();
        let enabled = !opt_vars().p_guicursor.is_empty();
        ui_call_mode_info_set(enabled, style);
        ui_state(|st| st.pending_mode_info_update.set(false));
    }

    let mut cwd = [0u8; MAXPATHL];
    if os_dirname(&mut cwd) {
        let cwd = crate::memory::bytes_as_cstr(&cwd);
        let changed = ui_state(|st| {
            let mut last_cwd = st.cwd.borrow_mut();
            if last_cwd.as_deref() == Some(cwd) {
                false
            } else {
                *last_cwd = Some(cwd.to_owned());
                true
            }
        });
        if changed {
            ui_call_chdir(cstr_as_string(Some(cwd)));
        }
    }

    let cursor_obscured = ui_cursor_is_behind_floatwin();
    let (was_obscured, pending_mode, mode_idx) = ui_state(|st| {
        (
            st.ui_flush_cursor_was_obscured.get(),
            st.pending_mode_update.get(),
            st.ui_mode_idx.get(),
        )
    });
    if (cursor_obscured != was_obscured || pending_mode) && starting_val() == 0 {
        let idx = if cursor_obscured {
            SHAPE_IDX_R
        } else {
            mode_idx
        };
        let full_name = shape_table_entry(idx as usize).full_name;
        ui_call_mode_change(cstr_as_string(Some(full_name)), Integer::from(idx));
        ui_state(|st| {
            st.pending_mode_update.set(false);
            st.ui_flush_cursor_was_obscured.set(cursor_obscured);
        });
    }

    let (pending_has_mouse, has_mouse) =
        ui_state(|st| (st.pending_has_mouse.get(), st.has_mouse.get()));
    if pending_has_mouse != Some(has_mouse) {
        if has_mouse {
            ui_call_mouse_on();
        } else {
            ui_call_mouse_off();
        }
        ui_state(|st| st.pending_has_mouse.set(Some(has_mouse)));
    }

    let mouse_shape = if cursor_obscured {
        None
    } else {
        crate::terminal::terminal_mouse_shape()
    };
    ui_call_flush_with_mouse_shape(mouse_shape);

    if opt_vars().p_wd.get() != 0 && (opt_vars().rdb_flags.get() & K_OPT_RDB_FLAG_FLUSH) != 0 {
        os_sleep(opt_vars().p_wd.get().unsigned_abs());
    }
}

pub fn ui_check_mouse() {
    ui_state(|st| st.has_mouse.set(false));
    if opt_vars().p_mouse.is_empty() {
        return;
    }

    let checkfor = if edit_state().visual_global.active.get() {
        K_MOUSE_VISUAL
    } else if edit_state().state_global.get() == MODE_HITRETURN
        || edit_state().state_global.get() == MODE_ASKMORE
        || edit_state().state_global.get() == MODE_SETWSIZE
    {
        K_MOUSE_RETURN
    } else if (edit_state().state_global.get() & MODE_INSERT) != 0 {
        K_MOUSE_INSERT
    } else if (edit_state().state_global.get() & MODE_CMDLINE) != 0 {
        K_MOUSE_COMMAND_CONST
    } else if edit_state().state_global.get() == MODE_EXTERNCMD {
        b' ' as i32
    } else {
        K_MOUSE_NORMAL
    };

    if ui_mouse_has(checkfor) {
        ui_state(|st| st.has_mouse.set(true));
    }
}

pub fn ui_mouse_has(mode: i32) -> bool {
    for &p_byte in &opt_vars().p_mouse.as_bytes() {
        if p_byte == b'a' {
            if crate::strings::vim_haschr(MOUSE_A, mode) {
                return true;
            }
        } else if p_byte == K_MOUSE_HELP {
            if mode != K_MOUSE_RETURN && curbuf().b_help.get() {
                return true;
            }
        } else if mode == i32::from(p_byte as i8) {
            return true;
        }
    }
    false
}

pub fn ui_cursor_shape_no_check_conceal() {
    let new_mode_idx = cursor_get_mode_idx();
    ui_state(|st| {
        if new_mode_idx != st.ui_mode_idx.get() {
            st.ui_mode_idx.set(new_mode_idx);
            st.pending_mode_update.set(true);
        }
    });
}

pub fn ui_cursor_shape() {
    ui_cursor_shape_no_check_conceal();
    conceal_check_cursor_line();
}

fn ui_cursor_is_behind_floatwin() -> bool {
    if (edit_state().state_global.get() & MODE_CMDLINE) != 0 || !ui_comp_should_draw() {
        return false;
    }

    let crow = curwin().w_winrow.get() + curwin().w_winrow_off.get() + curwin().w_wrow.get();
    let ccol = curwin().w_wincol.get()
        + curwin().w_wincol_off.get()
        + if curwin().w_onebuf_opt.wo_rl.get() {
            curwin().w_view_width.get() - curwin().w_wcol.get() - 1
        } else {
            curwin().w_wcol.get()
        };

    let top_grid = ui_comp_get_grid_at_coord(crow, ccol);
    !ptr::eq(&*top_grid, &raw const curwin().w_grid_alloc)
        && !ptr::eq(&*top_grid, &raw const screen_state().default_grid)
        && top_grid.zindex.get() >= curwin().w_grid_alloc.zindex.get() + 50
}

pub fn ui_has(ext: UIExtension) -> bool {
    ui_state(|st| st.ui_ext.get()[ext as usize])
}

pub fn ui_array() -> Array {
    let mut all_uis = Array::with_capacity(ui_state(|st| st.uis.borrow().len()));

    for ui_rc in ui_rcs() {
        let ui = ui_rc.borrow();
        let mut info = Dict::with_capacity(10 + K_UIEXT_COUNT);
        let mut put_info = |k: &std::ffi::CStr, v: Object| {
            *info.next_slot_mut() = KeyValuePair {
                key: cstr_as_string(Some(k)),
                value: v,
            };
            info.size += 1;
        };

        put_info(c"width", integer_obj(Integer::from(ui.width)));
        put_info(c"height", integer_obj(Integer::from(ui.height)));
        put_info(c"rgb", boolean_obj(ui.rgb));
        put_info(c"override", boolean_obj(ui.r#override));
        put_info(
            c"term_name",
            Object::String(cstr_as_string(ui.term_name.as_deref())),
        );
        put_info(c"term_background", Object::String(NvimString::empty_cstr()));
        put_info(c"term_colors", integer_obj(Integer::from(ui.term_colors)));
        put_info(c"stdin_tty", boolean_obj(ui.stdin_tty));
        put_info(c"stdout_tty", boolean_obj(ui.stdout_tty));

        for (j, ext_name) in UI_EXT_NAMES.iter().enumerate().take(K_UIEXT_COUNT) {
            if ext_name.to_bytes().first() != Some(&b'_') || ui.ui_ext[j] {
                put_info(ext_name, boolean_obj(ui.ui_ext[j]));
            }
        }
        put_info(c"chan", integer_obj(ui.channel_id as Integer));

        *all_uis.next_slot_mut() = Object::Dict(info);
        all_uis.size += 1;
    }
    all_uis
}

pub fn ui_grid_resize(grid_handle: ObjHandle, width: i32, height: i32) -> Result<(), Error> {
    if grid_handle == DEFAULT_GRID_HANDLE {
        screen_resize(width, height);
        return Ok(());
    }

    let Some(wp) = get_win_by_grid_handle(grid_handle) else {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"Invalid window handle: %lld",
            i64::from(grid_handle),
        ));
    };

    if wp.w_floating.get() {
        if width != wp.w_width.get() || height != wp.w_height.get() {
            let cfg = wp.with_config_mut(|cfg| {
                cfg.width = width.max(1);
                cfg.height = height.max(1);
                cfg.clone()
            });
            win_config_float(&wp, cfg);
        }
    } else {
        wp.w_height_request.set(height.max(0));
        wp.w_width_request.set(width.max(0));
        win_set_inner_size(&wp, true);
    }
    Ok(())
}

fn ui_attach_error(ns_id: u32, name: &CStr, msg: Option<&CStr>) {
    let ns = describe_ns(ns_id as i32, c"(UNKNOWN PLUGIN)");
    logmsg!(
        LOGLVL_ERR,
        None,
        Some(c"ui_attach_error"),
        785,
        true,
        c"Error in \"%s\" UI event handler (ns=%s):\n%s",
        name,
        ns,
        msg,
    );
    msg_schedule_semsg_multiline!(
        c"Error in \"%s\" UI event handler (ns=%s):\n%s",
        name,
        ns,
        msg,
    );
}

pub fn ui_call_event(name: &'static std::ffi::CStr, args: Array) {
    let mut ctx = CONTEXT_INIT;
    ctx_save(&mut ctx, K_CTX_COUNT);
    let mut handled = false;
    {
        let save_expr_map_lock = input_state().expr_map_lock.get();
        let _save_textlock = input_state().override_textlock(0);
        input_state().expr_map_lock.set(0);

        let fast = msg_state().msg_ext_fast.get() && name == c"msg_show";
        let entries: Vec<(u32, LuaRef)> = ui_state(|st| {
            st.ui_event_cbs
                .borrow()
                .iter()
                .map(|(&k, v)| (k, v.cb))
                .collect()
        });
        for (ns_id, cb_ref) in entries {
            if !ui_state(|st| st.ui_event_cbs.borrow().contains_key(&ns_id)) {
                continue;
            }
            screen_state().ui_event_ns_id.set(ns_id);
            let res = nlua_call_ref_ctx(fast, cb_ref, Some(name), args.clone(), K_RET_NIL_BOOL);
            screen_state().ui_event_ns_id.set(0);
            match res {
                Ok(res) => {
                    if matches!(res, Object::Boolean(true)) {
                        handled = true;
                    }
                }
                Err(err) => {
                    ui_attach_error(ns_id, name, err.msg.as_deref());
                    ui_remove_cb(ns_id, true);
                }
            }
        }
        input_state().expr_map_lock.set(save_expr_map_lock);
    }
    ctx_load(&mut ctx, K_CTX_COUNT, 0);
    ctx_free(&mut ctx);

    if !handled {
        for ui_rc in ui_rcs() {
            remote_ui_event(&mut ui_rc.borrow_mut(), name, args.clone());
        }
    }
}

fn ui_cb_update_ext() {
    ui_state(|st| {
        let mut cb_ext = [false; K_UIEXT_COUNT];
        let cbs = st.ui_event_cbs.borrow();
        for (i, ext) in cb_ext.iter_mut().enumerate().take(K_UIGLOBAL_COUNT) {
            for event_cb in cbs.values() {
                if event_cb.ext_widgets[i] {
                    *ext = true;
                    break;
                }
            }
        }
        st.ui_cb_ext.set(cb_ext);
    });
}

pub fn ui_add_cb(ns_id: u32, cb: LuaRef, ext_widgets: &[bool; K_UIGLOBAL_COUNT]) {
    let mut event_cb = UIEventCallback {
        cb,
        errors: 0,
        ext_widgets: *ext_widgets,
    };
    if event_cb.ext_widgets[K_UIMESSAGES] {
        event_cb.ext_widgets[K_UICMDLINE] = true;
    }

    ui_state(|st| {
        st.ui_event_cbs.borrow_mut().insert(ns_id, event_cb);
    });

    ui_cb_update_ext();
    ui_refresh();
}

pub fn ui_remove_cb(ns_id: u32, checkerr: bool) {
    let should_remove = ui_state(|st| {
        let mut cbs = st.ui_event_cbs.borrow_mut();
        let should_remove = if let Some(item) = cbs.get_mut(&ns_id) {
            if !checkerr {
                true
            } else {
                item.errors += 1;
                item.errors > CB_MAX_ERROR
            }
        } else {
            false
        };
        if should_remove {
            cbs.remove(&ns_id);
        }
        should_remove
    });
    if should_remove {
        ui_cb_update_ext();
        ui_refresh();
        if checkerr {
            let ns = describe_ns(ns_id as i32, c"(UNKNOWN PLUGIN)");
            msg_schedule_semsg!(c"Excessive errors in vim.ui_attach() callback (ns=%s)", ns,);
        }
    }
}

pub fn ui_log(funname: &'static std::ffi::CStr) {
    #[cfg(not(debug_assertions))]
    let _ = funname;
    #[cfg(debug_assertions)]
    {
        if crate::memory::entered_free_all_mem() {
            return;
        }

        let (same, seen, last_event) = ui_state(|st| {
            let last = st.uilog_last_event.get();
            if last == Some(funname) {
                let s = st.uilog_seen.get() + 1;
                st.uilog_seen.set(s);
                (true, s, last)
            } else {
                let s = st.uilog_seen.replace(0);
                st.uilog_last_event.set(Some(funname));
                (false, s, last)
            }
        });
        if !same {
            if seen > 0 {
                logmsg!(
                    LOGLVL_DBG,
                    Some(c"UI: "),
                    None,
                    -1,
                    true,
                    c"%s (+%zu times...)",
                    last_event,
                    seen,
                );
            }
            logmsg!(LOGLVL_DBG, Some(c"UI: "), None, -1, true, c"%s", funname,);
        }
    }
}

const NOARGS_ARRAY: Array = Array::new();

#[inline]
const fn buf_obj(b: ObjHandle) -> Object {
    Object::Buffer(b as Integer)
}

#[inline]
const fn tab_obj(t: ObjHandle) -> Object {
    Object::Tabpage(t as Integer)
}

macro_rules! ui_call_loop {
    ($cond:expr, $funname:literal, |$ui:ident| $call:expr) => {{
        let mut any_call = false;
        for ui_rc in ui_rcs() {
            let $ui = &mut *ui_rc.borrow_mut();
            if $cond {
                $call;
                any_call = true;
            }
        }
        if any_call {
            ui_log($funname);
        }
    }};
}

macro_rules! ui_call_event_guarded {
    ($event:literal) => {{
        static ENTERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !ENTERED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            ui_call_event($event, NOARGS_ARRAY);
            ENTERED.store(false, std::sync::atomic::Ordering::Relaxed);
        }
    }};
    ($event:literal, [$($item:expr),+ $(,)?]) => {{
        static ENTERED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !ENTERED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            let mut items = [$($item),+];
            let len = items.len();
            let args = Array::from_slice(&mut items[..len]);
            ui_call_event($event, args);
            ENTERED.store(false, std::sync::atomic::Ordering::Relaxed);
        }
    }};
}

pub fn ui_call_mode_info_set(enabled: bool, cursor_styles: Array) {
    ui_call_loop!(true, c"mode_info_set", |ui| {
        remote_ui_mode_info_set(ui, enabled, cursor_styles.clone())
    });
}

pub fn ui_call_update_menu() {
    ui_call_loop!(true, c"update_menu", |ui| remote_ui_update_menu(ui));
}

pub fn ui_call_busy_start() {
    ui_call_loop!(true, c"busy_start", |ui| remote_ui_busy_start(ui));
}

pub fn ui_call_busy_stop() {
    ui_call_loop!(true, c"busy_stop", |ui| remote_ui_busy_stop(ui));
}

pub fn ui_call_mouse_on() {
    ui_call_loop!(true, c"mouse_on", |ui| remote_ui_mouse_on(ui));
}

pub fn ui_call_mouse_off() {
    ui_call_loop!(true, c"mouse_off", |ui| remote_ui_mouse_off(ui));
}

pub fn ui_call_mode_change(mode: NvimString, mode_idx: Integer) {
    ui_call_loop!(true, c"mode_change", |ui| {
        remote_ui_mode_change(ui, mode.clone(), mode_idx)
    });
}

pub fn ui_call_bell() {
    ui_call_loop!(true, c"bell", |ui| remote_ui_bell(ui));
}

pub fn ui_call_visual_bell() {
    ui_call_loop!(true, c"visual_bell", |ui| remote_ui_visual_bell(ui));
}

pub fn ui_call_flush() {
    ui_call_loop!(true, c"flush", |ui| remote_ui_flush(ui));
}

fn ui_call_flush_with_mouse_shape(mouse_shape: Option<&'static str>) {
    ui_call_loop!(true, c"flush", |ui| {
        if ui.stdout_tty && ui.terminal_mouse_shape != mouse_shape {
            let sequence = format!("\x1b]22;{}\x1b\\", mouse_shape.unwrap_or(""));
            remote_ui_ui_send(ui, NvimString::from_bytes(sequence.as_bytes()));
            ui.terminal_mouse_shape = mouse_shape;
        }
        remote_ui_flush(ui);
    });
}

pub fn ui_call_suspend() {
    ui_call_loop!(true, c"suspend", |ui| remote_ui_suspend(ui));
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CAbiString {
    pub data: *const u8,
    pub size: usize,
}

pub fn ui_call_set_title(title: NvimString) {
    ui_call_loop!(true, c"set_title", |ui| {
        remote_ui_set_title(ui, title.clone())
    });
}

#[allow(unsafe_code)]
#[unsafe(export_name = "ui_call_set_title")]
pub unsafe extern "C" fn ui_call_set_title_ffi(title: CAbiString) {
    let s = if title.data.is_null() {
        NvimString::new()
    } else {
        NvimString::from_bytes(unsafe { std::slice::from_raw_parts(title.data, title.size) })
    };
    ui_call_set_title(s);
}

pub fn ui_call_set_icon(icon: NvimString) {
    ui_call_loop!(true, c"set_icon", |ui| remote_ui_set_icon(ui, icon.clone()));
}

pub fn ui_call_screenshot(path: NvimString) {
    ui_call_loop!(true, c"screenshot", |ui| {
        remote_ui_screenshot(ui, path.clone())
    });
}

pub fn ui_call_option_set(name: NvimString, value: Object) {
    ui_call_loop!(true, c"option_set", |ui| {
        remote_ui_option_set(ui, name.clone(), value.clone())
    });
}

pub fn ui_call_chdir(path: NvimString) {
    ui_call_loop!(true, c"chdir", |ui| remote_ui_chdir(ui, path.clone()));
}

#[allow(unsafe_code)]
#[unsafe(export_name = "ui_call_chdir")]
pub unsafe extern "C" fn ui_call_chdir_ffi(path: CAbiString) {
    let s = if path.data.is_null() {
        NvimString::new()
    } else {
        NvimString::from_bytes(unsafe { std::slice::from_raw_parts(path.data, path.size) })
    };
    ui_call_chdir(s);
}

pub fn ui_call_ui_send(content: NvimString) {
    ui_call_loop!(true, c"ui_send", |ui| {
        remote_ui_ui_send(ui, content.clone())
    });
}

/// Emits a `ui_send` event only to attached UIs capable of Kitty Unicode placeholders.
pub fn ui_call_kitty_send(content: NvimString) {
    for ui_rc in ui_rcs() {
        let mut ui = ui_rc.borrow_mut();
        if ui.stdout_tty && ui.kitty_graphics && ui.kitty_unicode_placeholders {
            remote_ui_ui_send(&mut ui, content.clone());
        }
    }
}

pub fn ui_call_default_colors_set(
    rgb_fg: Integer,
    rgb_bg: Integer,
    rgb_sp: Integer,
    cterm_fg: Integer,
    cterm_bg: Integer,
) {
    ui_call_loop!(true, c"default_colors_set", |ui| {
        remote_ui_default_colors_set(ui, rgb_fg, rgb_bg, rgb_sp, cterm_fg, cterm_bg)
    });
}

pub fn ui_call_hl_attr_define(
    id: Integer,
    rgb_attrs: crate::highlight::HlAttrs,
    cterm_attrs: crate::highlight::HlAttrs,
    info: Array,
) {
    ui_call_loop!(true, c"hl_attr_define", |ui| {
        remote_ui_hl_attr_define(ui, id, rgb_attrs, cterm_attrs, info.clone())
    });
}

pub fn ui_call_hl_group_set(name: NvimString, id: Integer) {
    ui_call_loop!(true, c"hl_group_set", |ui| {
        remote_ui_hl_group_set(ui, name.clone(), id)
    });
}

pub fn ui_call_grid_resize(grid: Integer, width: Integer, height: Integer) {
    ui_comp_grid_resize(grid, width, height);
    ui_call_loop!(!ui.composed, c"grid_resize", |ui| {
        remote_ui_grid_resize(ui, grid, width, height)
    });
}

pub fn ui_composed_call_grid_resize(grid: Integer, width: Integer, height: Integer) {
    ui_call_loop!(ui.composed, c"grid_resize", |ui| {
        remote_ui_grid_resize(ui, grid, width, height)
    });
}

pub fn ui_call_grid_clear(grid: Integer) {
    ui_call_loop!(true, c"grid_clear", |ui| remote_ui_grid_clear(ui, grid));
}

pub fn ui_call_grid_cursor_goto(grid: Integer, row: Integer, col: Integer) {
    ui_comp_grid_cursor_goto(grid, row, col);
    ui_call_loop!(!ui.composed, c"grid_cursor_goto", |ui| {
        remote_ui_grid_cursor_goto(ui, grid, row, col)
    });
}

pub fn ui_composed_call_grid_cursor_goto(grid: Integer, row: Integer, col: Integer) {
    ui_call_loop!(ui.composed, c"grid_cursor_goto", |ui| {
        remote_ui_grid_cursor_goto(ui, grid, row, col)
    });
}

pub fn ui_call_grid_scroll(
    grid: Integer,
    top: Integer,
    bot: Integer,
    left: Integer,
    right: Integer,
    rows: Integer,
    cols: Integer,
) {
    ui_comp_grid_scroll(grid, top, bot, left, right, rows, cols);
    ui_call_loop!(!ui.composed, c"grid_scroll", |ui| {
        remote_ui_grid_scroll(ui, grid, top, bot, left, right, rows, cols)
    });
}

pub fn ui_composed_call_grid_scroll(
    grid: Integer,
    top: Integer,
    bot: Integer,
    left: Integer,
    right: Integer,
    rows: Integer,
    cols: Integer,
) {
    ui_call_loop!(ui.composed, c"grid_scroll", |ui| {
        remote_ui_grid_scroll(ui, grid, top, bot, left, right, rows, cols)
    });
}

pub fn ui_call_grid_destroy(grid: Integer) {
    ui_call_event_guarded!(c"grid_destroy", [integer_obj(grid)]);
}

pub fn ui_call_raw_line(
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
    ui_comp_raw_line(
        grid, row, startcol, endcol, clearcol, clearattr, flags, chunk, attrs,
    );
    ui_call_loop!(!ui.composed, c"raw_line", |ui| {
        remote_ui_raw_line(
            ui, grid, row, startcol, endcol, clearcol, clearattr, flags, chunk, attrs,
        )
    });
}

pub fn ui_composed_call_raw_line(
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
    ui_call_loop!(ui.composed, c"raw_line", |ui| {
        remote_ui_raw_line(
            ui, grid, row, startcol, endcol, clearcol, clearattr, flags, chunk, attrs,
        )
    });
}

pub fn ui_call_win_pos(
    grid: Integer,
    win: ObjHandle,
    startrow: Integer,
    startcol: Integer,
    width: Integer,
    height: Integer,
) {
    ui_call_event_guarded!(
        c"win_pos",
        [
            integer_obj(grid),
            window_obj(win),
            integer_obj(startrow),
            integer_obj(startcol),
            integer_obj(width),
            integer_obj(height),
        ]
    );
}

pub fn ui_call_win_float_pos(
    grid: Integer,
    win: ObjHandle,
    anchor: NvimString,
    anchor_grid: Integer,
    anchor_row: f64,
    anchor_col: f64,
    mouse_enabled: bool,
    zindex: Integer,
    compindex: Integer,
    screen_row: Integer,
    screen_col: Integer,
) {
    ui_call_event_guarded!(
        c"win_float_pos",
        [
            integer_obj(grid),
            window_obj(win),
            string_obj(anchor),
            integer_obj(anchor_grid),
            float_obj(anchor_row),
            float_obj(anchor_col),
            boolean_obj(mouse_enabled),
            integer_obj(zindex),
            integer_obj(compindex),
            integer_obj(screen_row),
            integer_obj(screen_col),
        ]
    );
}

pub fn ui_call_win_external_pos(grid: Integer, win: ObjHandle) {
    ui_call_event_guarded!(c"win_external_pos", [integer_obj(grid), window_obj(win)]);
}

pub fn ui_call_win_hide(grid: Integer) {
    ui_call_event_guarded!(c"win_hide", [integer_obj(grid)]);
}

pub fn ui_call_win_close(grid: Integer) {
    ui_call_event_guarded!(c"win_close", [integer_obj(grid)]);
}

pub fn ui_call_msg_set_pos(
    grid: Integer,
    row: Integer,
    scrolled: bool,
    sep_char: NvimString,
    zindex: Integer,
    compindex: Integer,
) {
    ui_comp_msg_set_pos(grid, row, scrolled, sep_char.clone(), zindex, compindex);
    ui_call_loop!(!ui.composed, c"msg_set_pos", |ui| {
        remote_ui_msg_set_pos(ui, grid, row, scrolled, sep_char.clone(), zindex, compindex)
    });
}

pub fn ui_call_win_viewport(
    grid: Integer,
    win: ObjHandle,
    topline: Integer,
    botline: Integer,
    curline: Integer,
    curcol: Integer,
    line_count: Integer,
    scroll_delta: Integer,
) {
    ui_call_loop!(true, c"win_viewport", |ui| {
        remote_ui_win_viewport(
            ui,
            grid,
            win,
            topline,
            botline,
            curline,
            curcol,
            line_count,
            scroll_delta,
        )
    });
}

pub fn ui_call_win_viewport_margins(
    grid: Integer,
    win: ObjHandle,
    top: Integer,
    bottom: Integer,
    left: Integer,
    right: Integer,
) {
    ui_call_loop!(true, c"win_viewport_margins", |ui| {
        remote_ui_win_viewport_margins(ui, grid, win, top, bottom, left, right)
    });
}

pub fn ui_call_win_extmark(
    grid: Integer,
    win: ObjHandle,
    ns_id: Integer,
    mark_id: Integer,
    row: Integer,
    col: Integer,
) {
    ui_call_event_guarded!(
        c"win_extmark",
        [
            integer_obj(grid),
            window_obj(win),
            integer_obj(ns_id),
            integer_obj(mark_id),
            integer_obj(row),
            integer_obj(col),
        ]
    );
}

pub fn ui_call_popupmenu_show(
    items_arr: Array,
    selected: Integer,
    row: Integer,
    col: Integer,
    grid: Integer,
) {
    ui_call_event_guarded!(
        c"popupmenu_show",
        [
            array_obj(items_arr),
            integer_obj(selected),
            integer_obj(row),
            integer_obj(col),
            integer_obj(grid),
        ]
    );
}

pub fn ui_call_popupmenu_hide() {
    ui_call_event_guarded!(c"popupmenu_hide");
}

pub fn ui_call_popupmenu_select(selected: Integer) {
    ui_call_event_guarded!(c"popupmenu_select", [integer_obj(selected)]);
}

pub fn ui_call_tabline_update(
    current: ObjHandle,
    tabs: Array,
    current_buffer: ObjHandle,
    buffers: Array,
) {
    ui_call_event_guarded!(
        c"tabline_update",
        [
            tab_obj(current),
            array_obj(tabs),
            buf_obj(current_buffer),
            array_obj(buffers),
        ]
    );
}

pub fn ui_call_cmdline_show(
    content: Array,
    pos: Integer,
    firstc: NvimString,
    prompt: NvimString,
    indent: Integer,
    level: Integer,
    hl_id: Integer,
) {
    ui_call_event_guarded!(
        c"cmdline_show",
        [
            array_obj(content),
            integer_obj(pos),
            string_obj(firstc),
            string_obj(prompt),
            integer_obj(indent),
            integer_obj(level),
            integer_obj(hl_id),
        ]
    );
}

pub fn ui_call_cmdline_pos(pos: Integer, level: Integer) {
    ui_call_event_guarded!(c"cmdline_pos", [integer_obj(pos), integer_obj(level)]);
}

pub fn ui_call_cmdline_special_char(c: NvimString, shift: bool, level: Integer) {
    ui_call_event_guarded!(
        c"cmdline_special_char",
        [string_obj(c), boolean_obj(shift), integer_obj(level)]
    );
}

pub fn ui_call_cmdline_hide(level: Integer, abort: bool) {
    ui_call_event_guarded!(c"cmdline_hide", [integer_obj(level), boolean_obj(abort)]);
}

pub fn ui_call_cmdline_block_show(lines: Array) {
    ui_call_event_guarded!(c"cmdline_block_show", [array_obj(lines)]);
}

pub fn ui_call_cmdline_block_append(lines: Array) {
    ui_call_event_guarded!(c"cmdline_block_append", [array_obj(lines)]);
}

pub fn ui_call_cmdline_block_hide() {
    ui_call_event_guarded!(c"cmdline_block_hide");
}

pub fn ui_call_msg_show(
    kind: NvimString,
    content: Array,
    replace_last: bool,
    history: bool,
    append: bool,
    id: Object,
    trigger: NvimString,
) {
    ui_call_event_guarded!(
        c"msg_show",
        [
            string_obj(kind),
            array_obj(content),
            boolean_obj(replace_last),
            boolean_obj(history),
            boolean_obj(append),
            id,
            string_obj(trigger),
        ]
    );
}

pub fn ui_call_msg_clear() {
    ui_call_event_guarded!(c"msg_clear");
}

pub fn ui_call_msg_showcmd(content: Array) {
    ui_call_event_guarded!(c"msg_showcmd", [array_obj(content)]);
}

pub fn ui_call_msg_showmode(content: Array) {
    ui_call_event_guarded!(c"msg_showmode", [array_obj(content)]);
}

pub fn ui_call_msg_ruler(content: Array) {
    ui_call_event_guarded!(c"msg_ruler", [array_obj(content)]);
}

pub fn ui_call_msg_history_show(entries: Array, prev_cmd: bool) {
    ui_call_event_guarded!(
        c"msg_history_show",
        [array_obj(entries), boolean_obj(prev_cmd)]
    );
}

pub fn ui_call_error_exit(status: Integer, addr: NvimString) {
    ui_call_loop!(true, c"error_exit", |ui| {
        remote_ui_error_exit(ui, status, addr.clone())
    });
}

pub fn ui_call_set_restart_on_crash_exit(progpath: NvimString, argv: Array) {
    ui_call_loop!(true, c"_set_restart_on_crash_exit", |ui| {
        remote_ui_set_restart_on_crash_exit(ui, progpath.clone(), argv.clone())
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot_grid() -> ScreenGrid {
        ScreenGrid {
            chars: std::cell::RefCell::new((10..25).collect()),
            attrs: std::cell::RefCell::new((100..115).collect()),
            // Scrolling can reorder the physical rows.
            line_offset: std::cell::RefCell::new(vec![10, 0, 5]),
            rows: std::cell::Cell::new(3),
            cols: std::cell::Cell::new(5),
            ..ScreenGrid::default()
        }
    }

    #[test]
    fn line_snapshot_copies_only_dirty_cells_and_releases_borrows() {
        let grid = snapshot_grid();
        let (chars, attrs) = ui_line_snapshot(&grid, 1, 2, 4);
        assert_eq!(chars, vec![12, 13]);
        assert_eq!(attrs, vec![102, 103]);

        // Model callback-side changes while the dispatched snapshot is alive.
        grid.chars.borrow_mut().fill(0);
        grid.attrs.borrow_mut().fill(-1);
        grid.line_offset.borrow_mut().reverse();
        assert_eq!(chars, vec![12, 13]);
        assert_eq!(attrs, vec![102, 103]);
    }

    #[test]
    fn line_snapshot_handles_clear_only_and_last_cell_updates() {
        let grid = snapshot_grid();
        let (chars, attrs) = ui_line_snapshot(&grid, 0, 2, 2);
        assert!(chars.is_empty());
        assert!(attrs.is_empty());

        let (chars, attrs) = ui_line_snapshot(&grid, 0, 4, 5);
        assert_eq!(chars, vec![24]);
        assert_eq!(attrs, vec![114]);
        let (chars, attrs) = ui_line_snapshot(&grid, 0, 5, 5);
        assert!(chars.is_empty());
        assert!(attrs.is_empty());
    }

    #[test]
    fn line_snapshot_preserves_wide_and_composed_cells() {
        let grid = snapshot_grid();
        let cells = [
            crate::grid::schar_from_bytes("漢".as_bytes()),
            0,
            crate::grid::schar_from_bytes("é".as_bytes()),
            crate::grid::schar_from_bytes("🧑‍🌾".as_bytes()),
            0,
        ];
        grid.chars.borrow_mut()[..5].copy_from_slice(&cells);
        let (chars, attrs) = ui_line_snapshot(&grid, 1, 0, 5);
        assert_eq!(chars, cells);
        assert_eq!(attrs, vec![100, 101, 102, 103, 104]);
    }
}
