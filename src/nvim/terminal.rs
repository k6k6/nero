//! VT220/xterm-like terminal emulator (`src/nvim/terminal.c`), powered by libghostty-vt.
#![forbid(unsafe_code)]

use std::cell::{Cell, RefCell};
use std::ffi::CString;
use std::rc::Rc;

mod anchor;
mod kitty_graphics;
mod view;

use crate::api::private::helpers::{
    api_free_object, dict_get_value, dict_set_var, integer_obj, string_obj,
};
use crate::api::private::validate::{Array, Dict, KeyValuePair, NvimString, Object};
use crate::api::tabpage::Buffer;
use crate::api::ui::MAX_SCHAR_SIZE;
use crate::arglist::ML_EMPTY;
use crate::autocmd::{
    AUGROUP_ALL, EVENT_TERMCLOSE, EVENT_TERMENTER, EVENT_TERMLEAVE, EVENT_TERMOPEN,
    EVENT_TERMREQUEST, EVENT_TEXTCHANGEDT, apply_autocmds, apply_autocmds_group, block_autocmds,
    has_event, is_autocmd_blocked, unblock_autocmds,
};
use crate::buffer::{DOBUF_FIRST, DOBUF_WIPE, FileBuf, MAXLNUM, buf_get_changedtick, do_buffer};
use crate::change::{appended_lines_buf, changed_lines, deleted_lines_buf};
use crate::channel::{
    TerminalOptions, channel_term_close, channel_term_read_pause, channel_term_resize_with_cell_px,
    channel_term_resume, channel_term_write,
};
use crate::charset::is_special;
use crate::cmdexpand::{CTRL_N, MB_MAXBYTES};
use crate::context::{
    CtxSwitch, ctx_restore, ctx_switch, handle_get_buffer, handle_get_buffer_opt,
    handle_get_window_opt, is_ctx_win,
};
use crate::cursor::{Colnr, CursorPos, Linenr, coladvance};
use crate::cursor_shape::{
    CursorShape, SHAPE_CURSOR, SHAPE_IDX_TERM, parse_shape_opt, shape_table_entry,
    shape_table_with_mut,
};
use crate::drawline::{HL_OVERLINE, HL_STRIKETHROUGH, K_OPT_CULOPT_FLAG_NUMBER};
use crate::drawscreen::{
    UPD_NOT_VALID, UPD_SOME_VALID, UPD_VALID, redraw_buf_later, redraw_buf_line_later,
    redraw_later, redraw_statuslines, setcursor, show_cursor_info_later, showmode,
    status_redraw_buf, unshowmode, update_screen,
};
use crate::eval::funcs::{
    HL_BLINK, HL_BOLD, HL_CONCEALED, HL_DIM, HL_INVERSE, HL_ITALIC, HL_UNDERCURL, HL_UNDERDASHED,
    HL_UNDERDOTTED, HL_UNDERDOUBLE, HL_UNDERLINE,
};
use crate::eval::typval::{
    tv_dict_add_nr, tv_dict_set_keys_readonly, tv_list_alloc, tv_list_append_bytes,
    tv_list_append_list,
};
use crate::eval::vars::{VV_TERMREQUEST, get_globvar_dict, set_vim_var_bytes};
use crate::eval::{K_LIST_LEN_MAY_KNOW_CONST, eval_call_provider, get_v_event, restore_v_event};
use crate::event::r#loop::loop_queues;
use crate::event::multiqueue::{
    Event, MultiQueue, multiqueue_free, multiqueue_move_events, multiqueue_new,
    multiqueue_new_child, multiqueue_process_events, multiqueue_put_event,
};
use crate::event::time::{
    TimeWatcher, TimeWatcherData, time_watcher_close, time_watcher_init, time_watcher_start,
    time_watcher_stop,
};
use crate::ex_docmd::do_cmdline;
use crate::ex_getln::{CTRL_BSL, CTRL_O, K_EVENT, K_LUA};
use crate::extmark::K_EXTMARK_UNDO;
use crate::globals::*;
use crate::highlight::{
    HL_BG_INDEXED, HL_FG_INDEXED, HlAttrs, hl_add_url, hl_combine_attr, hl_get_term_attr,
    syn_attr2entry,
};
use crate::highlight_group::{name_to_color, syn_id2attr};
use crate::input::{K_PASTE_START, map_execute_lua, merge_modifiers, paste_repeat, requeue_key};
use crate::input_cmdatom::{Cmdarg, atom_term_enter};
use crate::keycodes::{
    DEL, ESC, K_BS, K_COMMAND, K_DEL, K_DOWN, K_END, K_F1, K_F2, K_F3, K_F4, K_F5, K_F6, K_F7,
    K_F8, K_F9, K_F10, K_F11, K_F12, K_F13, K_F14, K_F15, K_F16, K_F17, K_F18, K_F19, K_F20, K_F21,
    K_F22, K_F23, K_F24, K_F25, K_HOME, K_IGNORE, K_INS, K_K0, K_K1, K_K2, K_K3, K_K4, K_K5, K_K6,
    K_K7, K_K8, K_K9, K_KCOMMA, K_KDEL, K_KDIVIDE, K_KDOWN, K_KEND, K_KENTER, K_KEQUAL, K_KHOME,
    K_KINS, K_KLEFT, K_KMINUS, K_KMULTIPLY, K_KORIGIN, K_KPAGEDOWN, K_KPAGEUP, K_KPLUS, K_KPOINT,
    K_KRIGHT, K_KUP, K_LEFT, K_LEFTDRAG, K_LEFTMOUSE, K_LEFTRELEASE, K_MIDDLEDRAG, K_MIDDLEMOUSE,
    K_MIDDLERELEASE, K_MOUSEDOWN, K_MOUSELEFT, K_MOUSEMOVE, K_MOUSERIGHT, K_MOUSEUP, K_NOP,
    K_PAGEDOWN, K_PAGEUP, K_RIGHT, K_RIGHTDRAG, K_RIGHTMOUSE, K_RIGHTRELEASE, K_TAB, K_UP,
    K_X1DRAG, K_X1MOUSE, K_X1RELEASE, K_X2DRAG, K_X2MOUSE, K_X2RELEASE, K_ZERO, MOD_MASK_ALT,
    MOD_MASK_CMD, MOD_MASK_CTRL, MOD_MASK_SHIFT, TAB, unsimplify_key,
};
use crate::mark::{K_MARK_ADJUST_TERM, mark_adjust_buf};
use crate::mbyte::{
    mb_check_adjust_col, utf_char2bytes, utf_cluster_info_len, utf_cp_bounds,
    utf_slice2_str_char_info_no_nul, utf_slice2char, utf_slice2len,
};
use crate::memline::{ml_append_buf, ml_delete_buf, ml_replace_buf};
use crate::mouse::{
    MSCR_DOWN, MSCR_LEFT, MSCR_RIGHT, MSCR_UP, do_mousescroll, mouse_find_win_inner,
};
use crate::r#move::{curs_columns, set_topline, validate_cursor, win_col_off};
use crate::msgpack_rpc::packer::ObjHandle;
use crate::option::{K_OPT_BUFTYPE, OPT_LOCAL, OptInt, SB_MAX, set_option_value};
use crate::option_vars::*;
use crate::os::ghostty_vt::{
    self, Color, GhosttyTerminal, GridRef, Point, PointCoordinate, RawCell, RenderRowCells, Rgb,
    Style, TrackedGridRef, WriteStop, abi,
};
use crate::plines::getvcol;
use crate::search::FORWARD;
use crate::state::{
    EditorState, MODE_TERMINAL, SaveVEvent, may_trigger_modechanged, state_enter,
    state_handle_k_event,
};
use crate::strings::format_to_buf;
use crate::ui::{
    ui_busy_start, ui_busy_stop, ui_cursor_shape, ui_flush, ui_mode_info_set, vim_beep,
};
use crate::window::{WinInfoInfo, Winopt, may_trigger_win_scrolled_resized, win_valid};

const REFRESH_DELAY: u64 = 10;
const TEXTBUF_SIZE: usize = 0x1fff;
const DEFAULT_KITTY_IMAGE_STORAGE_LIMIT: u64 = 64 * 1024 * 1024;

const K_OPT_BO_FLAG_TERM: u32 = 0x40000;

const K_OPT_TPF_FLAG_BS: u32 = 0x01;
const K_OPT_TPF_FLAG_HT: u32 = 0x02;
const K_OPT_TPF_FLAG_FF: u32 = 0x04;
const K_OPT_TPF_FLAG_ESC: u32 = 0x08;
const K_OPT_TPF_FLAG_DEL: u32 = 0x10;
const K_OPT_TPF_FLAG_C0: u32 = 0x20;
const K_OPT_TPF_FLAG_C1: u32 = 0x40;

const CTRL_AT: i32 = 0;
const CTRL_M: i32 = 13;

const TERM_ATTRS_MAX: i32 = 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TermId(u32);

impl TermId {
    pub const NULL: Self = Self(0);

    #[inline(always)]
    pub const fn is_null(self) -> bool {
        self.0 == 0
    }

    #[inline(always)]
    pub const fn borrow(self) -> Self {
        self
    }

    #[inline(always)]
    pub const fn opt(self) -> Option<Self> {
        if self.0 == 0 { None } else { Some(self) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TermRequestTerminator {
    Bel,
    St,
}

#[derive(Clone, Copy)]
struct TerminalColorAttrs {
    /// Palette index + 1, or 0 if the color isn't indexed.
    idx: i16,
    /// RGB value, or -1 for the default color.
    rgb: i32,
}

/// The Ghostty cells at the start of a window's top line and under its cursor.
struct TerminalViewAnchor {
    win: ObjHandle,
    topline: TrackedGridRef,
    cursor: TrackedGridRef,
}

struct ScrollbackAnchor {
    ref_: TrackedGridRef,
    /// Screen row when the anchor was set.
    row: usize,
}

struct TerminalState {
    term: TermId,
    save_rd: i32,
    close: bool,
    got_bsl: bool,
    got_bsl_o: bool,
    cursor_visible: bool,
    save_curwin_handle: ObjHandle,
    save_w_p_cul: bool,
    save_w_p_culopt: Option<CString>,
    save_w_p_culopt_flags: u8,
    save_w_p_cuc: bool,
    save_w_p_so: OptInt,
    save_w_p_siso: OptInt,
}

impl TerminalState {
    const fn new() -> Self {
        Self {
            term: TermId::NULL,
            save_rd: 0,
            close: false,
            got_bsl: false,
            got_bsl_o: false,
            cursor_visible: false,
            save_curwin_handle: 0,
            save_w_p_cul: false,
            save_w_p_culopt: None,
            save_w_p_culopt_flags: 0,
            save_w_p_cuc: false,
            save_w_p_so: 0,
            save_w_p_siso: 0,
        }
    }
}

impl EditorState for TerminalState {
    fn check(&mut self) -> i32 {
        terminal_check(self)
    }

    fn execute(&mut self, key: i32) -> i32 {
        terminal_execute(self, key)
    }
}

impl Default for TerminalState {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy)]
struct TermCursor {
    row: i32,
    col: i32,
    shape: u32,
    visible: bool,
    blink: bool,
}

impl TermCursor {
    const fn new() -> Self {
        Self {
            row: 0,
            col: 0,
            shape: abi::CURSOR_STYLE_BLOCK,
            visible: false,
            blink: false,
        }
    }
}

struct TermPending {
    resize: bool,
    width: u16,
    height: u16,
    cursor: bool,
    send: Option<Rc<RefCell<Vec<u8>>>>,
    events: MultiQueue,
}

impl TermPending {
    const fn new() -> Self {
        Self {
            resize: false,
            width: 0,
            height: 0,
            cursor: false,
            send: None,
            events: MultiQueue::NULL,
        }
    }
}

pub struct Terminal {
    opts: TerminalOptions,
    width: i32,
    height: i32,
    cell_width_px: u32,
    cell_height_px: u32,
    /// Held buttons, with bit N set for `abi::MOUSE_BUTTON_*` N.
    mouse_buttons: u32,
    /// Opt in only after OSC 22; ordinary terminals leave the host pointer alone.
    mouse_shape_requested: bool,
    /// First active row and cursor row at the previous refresh.
    scrollback_anchors: [ScrollbackAnchor; 2],
    /// Ghostty history rows mirrored in the nvim buffer.
    scrollback_rows: usize,
    row_wraps: view::RowWraps,
    buf_handle: ObjHandle,
    in_altscreen: bool,
    suspended: bool,
    closed: bool,
    destroy: bool,
    invalid_start: i32,
    invalid_end: i32,
    cursor: TermCursor,
    pending: TermPending,
    streamed_paste: bool,
    synchronized_output: bool,
    sync_flush_pending: bool,
    sync_scrollback_redraw: bool,
    reading_views: Option<view::ReadingViews>,
    resize_generation: u64,
    color_set: [bool; 16],
    termrequest_buffer: Vec<u8>,
    termrequest_active: bool,
    kitty_graphics: kitty_graphics::TerminalKittyGraphics,
    pending_image_placements_generation: u64,
    refcount: usize,
}

impl Terminal {
    #[inline]
    fn channel(&self) -> Rc<crate::channel::Channel> {
        crate::msgpack_rpc::channel::find_channel_opt(self.opts.chan_id).unwrap()
    }

    #[inline]
    fn pending_events(&self) -> MultiQueue {
        self.pending.events
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        if let Some(events) = self.pending.events.opt() {
            multiqueue_free(events);
        }
        self.pending.events = MultiQueue::NULL;
    }
}

thread_local! {
    static REFRESH_TIMER: TimeWatcher = TimeWatcher::new();
    static REFRESH_PENDING: Cell<bool> = const { Cell::new(false) };
    static KITTY_ANIM_TIMER: TimeWatcher = TimeWatcher::new();
    static KITTY_ANIM_TIMER_DUE_MS: Cell<Option<u64>> = const { Cell::new(None) };
    static INVALIDATED_TERMINALS: RefCell<Vec<TermId>> = const { RefCell::new(Vec::new()) };
    static TERMINALS: RefCell<Vec<Option<Terminal>>> = const { RefCell::new(Vec::new()) };
    static GHOSTTYS: RefCell<Vec<Option<GhosttyTerminal>>> = const { RefCell::new(Vec::new()) };
    static FREE_TERM_IDS: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
}

#[inline]
fn with_term<R>(id: TermId, f: impl FnOnce(&Terminal) -> R) -> R {
    TERMINALS.with(|cell| f(cell.borrow()[(id.0 - 1) as usize].as_ref().unwrap()))
}

#[inline]
fn with_term_mut<R>(id: TermId, f: impl FnOnce(&mut Terminal) -> R) -> R {
    TERMINALS.with(|cell| f(cell.borrow_mut()[(id.0 - 1) as usize].as_mut().unwrap()))
}

#[inline]
fn with_ghostty<R>(id: TermId, f: impl FnOnce(&GhosttyTerminal) -> R) -> R {
    GHOSTTYS.with(|cell| f(cell.borrow()[(id.0 - 1) as usize].as_ref().unwrap()))
}

#[inline]
fn with_ghostty_mut<R>(id: TermId, f: impl FnOnce(&mut GhosttyTerminal) -> R) -> R {
    GHOSTTYS.with(|cell| f(cell.borrow_mut()[(id.0 - 1) as usize].as_mut().unwrap()))
}

#[inline]
fn invalidate_terminal_add(term_id: TermId) {
    INVALIDATED_TERMINALS.with(|cell| {
        let mut list = cell.borrow_mut();
        if !list.contains(&term_id) {
            list.push(term_id);
        }
    });
}

#[inline]
fn refresh_timer_events() -> MultiQueue {
    REFRESH_TIMER.with(TimeWatcher::events)
}

#[inline]
fn main_loop_events() -> MultiQueue {
    loop_queues(crate::event::r#loop::main_loop()).events.get()
}

#[inline]
const fn cstr_slice_as_string(bytes: &'static [u8]) -> NvimString {
    NvimString::from_static_bytes_len(bytes, bytes.len() - 1)
}

fn color_scheme_is_dark() -> bool {
    opt_vars().p_bg.first_byte() == b'd'
}

pub struct TermRequestEvent {
    buf_handle: ObjHandle,
    sequence: Vec<u8>,
    pending_send: Rc<RefCell<Vec<u8>>>,
    cursor_ref: TrackedGridRef,
    altscreen: bool,
    terminator: TermRequestTerminator,
}

pub fn emit_termrequest(req: Box<TermRequestEvent>) {
    let buf_handle = req.buf_handle;

    let Some(buf) = handle_get_buffer_opt(buf_handle) else {
        return;
    };
    let term_id = buf.terminal.get();
    if term_id.is_null() {
        return;
    }

    refresh_terminal(term_id);

    // Re-check buffer/terminal after refresh in case a callback closed it.
    let Some(buf) = handle_get_buffer_opt(buf_handle) else {
        return;
    };
    let term_id = buf.terminal.get();
    if term_id.is_null() {
        return;
    }

    let (in_altscreen, scrollback_rows) =
        with_term(term_id, |t| (t.in_altscreen, t.scrollback_rows));
    let mut row: i64 = 0;
    let mut pos = PointCoordinate::default();
    if req.altscreen == in_altscreen
        && let Ok(Some(coord)) = req.cursor_ref.point(abi::POINT_TAG_SCREEN)
    {
        pos = coord;
        row = i64::from(pos.y)
            + 1
            + if req.altscreen {
                scrollback_rows as i64
            } else {
                0
            };
    }

    set_vim_var_bytes(VV_TERMREQUEST, &req.sequence);

    let mut cursor_items = [integer_obj(row), integer_obj(i64::from(pos.x))];
    let cursor = Array::from_slice(&mut cursor_items[..2]);

    let termrequest = NvimString::from_bytes(&req.sequence);
    let term_obj = if req.terminator == TermRequestTerminator::Bel {
        string_obj(cstr_slice_as_string(b"\x07\0"))
    } else {
        string_obj(cstr_slice_as_string(b"\x1b\\\0"))
    };
    let mut data_items = [
        KeyValuePair {
            key: cstr_slice_as_string(b"sequence\0"),
            value: string_obj(termrequest),
        },
        KeyValuePair {
            key: cstr_slice_as_string(b"cursor\0"),
            value: Object::Array(cursor),
        },
        KeyValuePair {
            key: cstr_slice_as_string(b"terminator\0"),
            value: term_obj,
        },
    ];
    let data_obj = Object::Dict(Dict::from_slice(&mut data_items[..3]));

    with_term_mut(term_id, |t| t.refcount += 1);
    apply_autocmds_group(
        EVENT_TERMREQUEST,
        None,
        None,
        true,
        AUGROUP_ALL,
        handle_get_buffer_opt(buf_handle).as_deref(),
        Some(&crate::globals::curwin()),
        None,
        Some(&data_obj),
        false,
    );
    with_term_mut(term_id, |t| t.refcount -= 1);
    let pending_send = req.pending_send.clone();
    drop(req);

    let term_pending_send = with_term_mut(term_id, |t| t.pending.send.take());
    {
        let pending_buf = pending_send.borrow();
        if !pending_buf.is_empty() {
            terminal_send(term_id, &pending_buf);
        }
    }
    if let Some(ref cur_send) = term_pending_send
        && !Rc::ptr_eq(cur_send, &pending_send)
    {
        with_term_mut(term_id, |t| t.pending.send = term_pending_send);
    }

    let should_close = with_term_mut(term_id, |t| {
        if t.buf_handle == 0 && t.refcount == 0 {
            t.destroy = true;
            Some(t.channel())
        } else {
            None
        }
    });
    if let Some(chan) = should_close {
        channel_term_close(&chan);
    }
}

fn schedule_termrequest(term_id: TermId, terminator: TermRequestTerminator) {
    let pending_send = Rc::new(RefCell::new(Vec::new()));
    let (buf_handle, sequence) = with_term_mut(term_id, |term| {
        term.pending.send = Some(pending_send.clone());
        (term.buf_handle, term.termrequest_buffer.clone())
    });

    let (cursor_ref, altscreen) = with_ghostty(term_id, |gt| {
        let (row, col) = gt.cursor_pos().expect("cursor_pos");
        let point = Point::active(col, u32::from(row));
        let cursor_ref = gt
            .track_point(point)
            .expect("track_point")
            .expect("active cursor track_point");
        let altscreen = gt.in_altscreen().expect("in_altscreen");
        (cursor_ref, altscreen)
    });

    let req = Box::new(TermRequestEvent {
        buf_handle,
        sequence,
        pending_send,
        cursor_ref,
        altscreen,
        terminator,
    });
    multiqueue_put_event(main_loop_events(), Event::TermRequest(req));
}

const TERMREQUEST_KITTY_APC_UNLISTED_CAP: usize = 4096;

fn termrequest_append(term: &mut Terminal, data: &[u8]) {
    if !term.termrequest_active || data.is_empty() {
        return;
    }
    let is_kitty_apc = term.termrequest_buffer.starts_with(b"\x1b_G")
        || (term.termrequest_buffer == b"\x1b_" && data.starts_with(b"G"));
    if is_kitty_apc
        && !has_event(EVENT_TERMREQUEST)
        && term.termrequest_buffer.len().saturating_add(data.len())
            > TERMREQUEST_KITTY_APC_UNLISTED_CAP
    {
        term.termrequest_active = false;
        term.termrequest_buffer.clear();
        return;
    }
    term.termrequest_buffer.extend_from_slice(data);
}

fn termrequest_handle_stop(term_id: TermId, data: &[u8], stop: &WriteStop) {
    let mut mouse_shape_request = None;
    let finished_terminator = with_term_mut(term_id, |term| {
        if (stop.reached & abi::TERMREQUEST_END) != 0 && term.termrequest_active {
            // The byte that ended the string isn't part of it.
            let payload_len = stop.consumed.saturating_sub(1).min(data.len());
            termrequest_append(term, &data[..payload_len]);
            let had_listener = term.termrequest_active && has_event(EVENT_TERMREQUEST);
            term.termrequest_active = false;
            let finished =
                stop.end != abi::STRING_END_CANCELLED && stop.end != abi::STRING_END_ABORTED;
            if finished && let Some(value) = term.termrequest_buffer.strip_prefix(b"\x1b]22;") {
                // ST's ESC may precede this boundary in a separate write.
                let value = value.strip_suffix(b"\x1b").unwrap_or(value);
                mouse_shape_request = Some(matches!(value, b"" | b"text" | b"xterm"));
            }
            if finished && had_listener {
                return Some(if stop.end == abi::STRING_END_BEL {
                    TermRequestTerminator::Bel
                } else {
                    TermRequestTerminator::St
                });
            }
        }
        None
    });

    if let Some(text_or_reset) = mouse_shape_request {
        let shape = with_ghostty(term_id, GhosttyTerminal::mouse_shape).expect("mouse_shape");
        // Ghostty ignores invalid names. Its initial shape is text, so an
        // invalid first request must not opt in. Only text, its xterm alias,
        // and an empty reset can validly select that unchanged initial shape.
        if shape != "text" || text_or_reset {
            with_term_mut(term_id, |term| term.mouse_shape_requested = true);
        }
    }

    if let Some(terminator) = finished_terminator {
        schedule_termrequest(term_id, terminator);
    }

    // An 8-bit introducer can end one string and start another, so check for a start too.
    let introducer = if (stop.reached & abi::BOUNDARY_OSC_START) != 0 {
        b']'
    } else if (stop.reached & abi::BOUNDARY_DCS_START) != 0 {
        b'P'
    } else if (stop.reached & abi::BOUNDARY_APC_START) != 0
        && (stop.byte == b'_' || stop.byte == 0x9f)
    {
        // SOS and PM strings also reach this boundary, but aren't requests.
        b'_'
    } else {
        0
    };
    if introducer != 0 {
        with_term_mut(term_id, |term| {
            term.termrequest_active = true;
            term.termrequest_buffer.clear();
            term.termrequest_buffer.push(ESC as u8);
            term.termrequest_buffer.push(introducer);
        });
    }
}

pub fn terminal_init() {
    ghostty_vt::init_sys();
    let main_events = loop_queues(crate::event::r#loop::main_loop()).events.get();
    let events = multiqueue_new_child(main_events);
    REFRESH_TIMER.with(|timer| {
        time_watcher_init(
            crate::event::r#loop::main_loop(),
            timer,
            TimeWatcherData::TerminalRefresh,
        );
        timer.set_events(events);
    });
    let anim_events = multiqueue_new_child(main_events);
    KITTY_ANIM_TIMER.with(|timer| {
        time_watcher_init(
            crate::event::r#loop::main_loop(),
            timer,
            TimeWatcherData::TerminalKittyAnim,
        );
        timer.set_events(anim_events);
    });
}

pub fn terminal_teardown() {
    let mut delete_bytes = Vec::new();
    let term_ids: Vec<TermId> = TERMINALS.with(|terms| {
        terms
            .borrow()
            .iter()
            .enumerate()
            .filter_map(|(i, slot)| slot.as_ref().map(|_| TermId((i + 1) as u32)))
            .collect()
    });
    for term_id in term_ids {
        let bytes = with_term_mut(term_id, |t| t.kitty_graphics.clear_all());
        delete_bytes.extend_from_slice(&bytes);
    }
    if !delete_bytes.is_empty() {
        crate::ui::ui_call_kitty_send(NvimString::from_bytes(&delete_bytes));
    }

    KITTY_ANIM_TIMER_DUE_MS.set(None);
    KITTY_ANIM_TIMER.with(|timer| {
        time_watcher_stop(timer);
        if let Some(events) = timer.events().opt() {
            multiqueue_free(events);
        }
        timer.set_events(MultiQueue::NULL);
        time_watcher_close(timer);
    });
    REFRESH_TIMER.with(|timer| {
        time_watcher_stop(timer);
        if let Some(events) = timer.events().opt() {
            multiqueue_free(events);
        }
        timer.set_events(MultiQueue::NULL);
        time_watcher_close(timer);
    });
    INVALIDATED_TERMINALS.with(|cell| cell.borrow_mut().clear());
}

fn default_cursor_style() -> u32 {
    match shape_table_entry(SHAPE_IDX_TERM).shape {
        CursorShape::ShapeBlock => abi::CURSOR_STYLE_BLOCK,
        CursorShape::ShapeHor => abi::CURSOR_STYLE_UNDERLINE,
        CursorShape::ShapeVer => abi::CURSOR_STYLE_BAR,
    }
}

/// Sets the cursor Ghostty falls back to when the child resets it (DECSCUSR 0) from 'guicursor'.
fn update_default_cursor(term_id: TermId) {
    let style = default_cursor_style();
    let entry = shape_table_entry(SHAPE_IDX_TERM);
    let blink = entry.blinkon != 0 && entry.blinkoff != 0;
    with_ghostty_mut(term_id, |gt| {
        gt.set_default_cursor(style, blink)
            .expect("set_default_cursor");
    });
}

/// Applies a 'guicursor' change to all terminals.
pub fn terminal_update_default_cursor_all() {
    for buf in for_all_buffers_ptr() {
        if let Some(term_id) = buf.terminal.get().opt() {
            update_default_cursor(term_id);
            with_term_mut(term_id, |term| invalidate_terminal(term_id, term, -1, -1));
        }
    }
}

fn get_history_rows(term_id: TermId) -> usize {
    with_ghostty(term_id, |gt| gt.scrollback_rows().expect("scrollback_rows"))
}

/// Returns the held button to report in motion events, or `MOUSE_BUTTON_UNKNOWN` if none is.
fn held_mouse_button(term: &Terminal) -> u32 {
    const BUTTONS: [u32; 7] = [
        abi::MOUSE_BUTTON_LEFT,
        abi::MOUSE_BUTTON_MIDDLE,
        abi::MOUSE_BUTTON_RIGHT,
        abi::MOUSE_BUTTON_EIGHT,
        abi::MOUSE_BUTTON_NINE,
        abi::MOUSE_BUTTON_TEN,
        abi::MOUSE_BUTTON_ELEVEN,
    ];
    for button in BUTTONS {
        if (term.mouse_buttons & (1u32 << button)) != 0 {
            return button;
        }
    }
    abi::MOUSE_BUTTON_UNKNOWN
}

pub fn terminal_alloc(buf: &FileBuf, mut opts: TerminalOptions) -> TermId {
    if opts.width == 0 {
        opts.width = 80;
    }
    if opts.height == 0 {
        opts.height = 24;
    }

    let mut ghostty = GhosttyTerminal::new(opts.width, opts.height).expect("GhosttyTerminal::new");
    let (cell_width_px, cell_height_px) = crate::ui::ui_cell_pixel_size();
    if cell_width_px > 0 && cell_height_px > 0 {
        ghostty
            .resize(opts.width, opts.height, cell_width_px, cell_height_px)
            .expect("ghostty initial resize");
    }
    let kitty_enabled =
        crate::ui::ui_kitty_graphics_capable() && configure_kitty_graphics(&mut ghostty, true);
    ghostty.set_color_scheme_query(color_scheme_is_dark);

    let anchor0 = ghostty
        .track_point(Point::active(0, 0))
        .expect("track_point")
        .expect("initial anchor 0");
    let anchor1 = ghostty
        .track_point(Point::active(0, 0))
        .expect("track_point")
        .expect("initial anchor 1");

    let mut term = Terminal {
        opts,
        width: i32::from(opts.width),
        height: i32::from(opts.height),
        cell_width_px,
        cell_height_px,
        mouse_buttons: 0,
        mouse_shape_requested: false,
        scrollback_anchors: [
            ScrollbackAnchor {
                ref_: anchor0,
                row: 0,
            },
            ScrollbackAnchor {
                ref_: anchor1,
                row: 0,
            },
        ],
        scrollback_rows: 0,
        row_wraps: view::RowWraps::default(),
        buf_handle: buf.b_fnum.get(),
        in_altscreen: false,
        suspended: false,
        closed: false,
        destroy: false,
        invalid_start: 0,
        invalid_end: i32::from(opts.height),
        cursor: TermCursor::new(),
        pending: TermPending::new(),
        streamed_paste: false,
        synchronized_output: false,
        sync_flush_pending: false,
        sync_scrollback_redraw: false,
        reading_views: None,
        resize_generation: 0,
        color_set: [false; 16],
        termrequest_buffer: Vec::new(),
        termrequest_active: false,
        kitty_graphics: kitty_graphics::TerminalKittyGraphics::new(kitty_enabled),
        pending_image_placements_generation: 0,
        refcount: 0,
    };
    term.pending.events = multiqueue_new(None);

    let idx = FREE_TERM_IDS
        .with(|free| free.borrow_mut().pop())
        .unwrap_or_else(|| {
            TERMINALS.with(|terms| {
                let mut terms = terms.borrow_mut();
                let idx = terms.len();
                terms.push(None);
                GHOSTTYS.with(|gts| gts.borrow_mut().push(None));
                idx
            })
        });
    let term_id = TermId((idx + 1) as u32);
    TERMINALS.with(|terms| terms.borrow_mut()[idx] = Some(term));
    GHOSTTYS.with(|gts| gts.borrow_mut()[idx] = Some(ghostty));

    buf.terminal.set(term_id);

    // The real limit is set after TermOpen, which may change 'scrollback'.
    set_scrollback_limit(term_id, SB_MAX as usize, false);
    set_scrollback_anchors(term_id);
    terminal_update_colors(term_id);
    update_default_cursor(term_id);
    update_render_state(term_id);

    // Force an initial refresh so the buffer starts with one line per screen row.
    with_term_mut(term_id, |t| {
        t.invalid_start = 0;
        t.invalid_end = i32::from(opts.height);
    });

    if (buf.b_ml.ml_flags.get() & ML_EMPTY) == 0 {
        let line_count = buf.b_ml.ml_line_count.get();
        loop {
            if (buf.b_ml.ml_flags.get() & ML_EMPTY) != 0 {
                break;
            }
            ml_delete_buf(buf, 1, false);
        }
        deleted_lines_buf(buf, 1, line_count);
    }

    term_id
}

pub fn terminal_open(term_id: TermId, buf: &FileBuf) {
    let buf_handle = with_term(term_id, |t| t.buf_handle);

    let mut aco = CtxSwitch::new();
    ctx_switch(&mut aco, None, None, Some(buf), 0);

    debug_assert!(with_term(term_id, |t| t.invalid_start >= 0));
    refresh_screen(term_id, buf);
    buf.b_locked.set(buf.b_locked.get() + 1);
    set_option_value(
        K_OPT_BUFTYPE,
        string_obj(cstr_slice_as_string(b"terminal\0")),
        OPT_LOCAL,
        true,
        None,
    );
    buf.b_locked.set(buf.b_locked.get() - 1);

    if buf.b_ffname.get().is_some() {
        let ffname_bytes = buf.ffname_bytes().to_vec();
        buf_set_term_title(Some(buf), &ffname_bytes);
    }
    curwin().w_onebuf_opt.wo_scb.set(false);
    curwin().w_onebuf_opt.wo_crb.set(false);
    curwin().w_cursor.set(CursorPos {
        lnum: 1,
        col: 0,
        coladd: 0,
    });

    apply_autocmds(EVENT_TERMOPEN, None, None, false, Some(buf));

    ctx_restore(&mut aco);

    let Some(buf) = handle_get_buffer(buf_handle) else {
        return;
    };
    let Some(term_id) = buf.terminal.get().opt() else {
        return;
    };
    if with_term(term_id, |t| t.buf_handle == 0) {
        return;
    }

    if buf.b_p_scbk.get() < 1 {
        buf.b_p_scbk.set(SB_MAX);
    }
    set_scrollback_limit(term_id, buf.b_p_scbk.get() as usize, false);

    let mut palette = with_ghostty(term_id, |gt| gt.default_palette().expect("default_palette"));
    for (i, slot) in palette.iter_mut().take(16).enumerate() {
        let mut var = [0u8; 64];
        let n = format_to_buf!(&mut var[..], c"terminal_color_%d", i as i32) as usize;
        if let Some(name) = get_config_string(&buf, &var[..n]) {
            let mut dummy: i32 = 0;
            let color_val = name_to_color(&name, &mut dummy);
            if color_val != -1 {
                *slot = Rgb::from_rgb_i32(color_val);
                with_term_mut(term_id, |t| t.color_set[i] = true);
            }
        }
    }
    with_ghostty_mut(term_id, |gt| {
        gt.set_palette_rgb(&palette).expect("set_palette_rgb");
    });

    terminal_update_colors(term_id);
}

pub fn terminal_close(term_id: TermId, status: i32) {
    if with_term(term_id, |t| t.destroy) {
        return;
    }

    let mut only_destroy = false;
    let buf_handle = with_term(term_id, |t| t.buf_handle);

    if with_term(term_id, |t| t.closed) {
        only_destroy = true;
    } else {
        if !exc_state().exiting.get() {
            update_render_state(term_id);
            let (cursor_row, height, width) =
                with_term(term_id, |t| (t.cursor.row, t.height, t.width));
            if status != -1 && cursor_row == height - 1 {
                let has_text = with_ghostty(term_id, |gt| {
                    let mut textbuf = [0u8; TEXTBUF_SIZE];
                    gt.with_render_row_cells(cursor_row as u16, |cells| {
                        fetch_row_cells(cells, width, &mut textbuf) > 0
                    })
                    .expect("with_render_row_cells")
                    .unwrap_or(false)
                });
                if has_text {
                    terminal_receive(term_id, b"\r\n");
                }
            }
            block_autocmds();
            refresh_terminal(term_id);
            unblock_autocmds();
        }
        with_term_mut(term_id, |t| t.closed = true);
    }

    let mut pos =
        handle_get_buffer_opt(buf_handle).map_or(0, |buf| buf.b_ml.ml_line_count.get() - 1);
    if status == -1 || exc_state().exiting.get() {
        with_term_mut(term_id, |t| t.buf_handle = 0);
        if let Some(buf) = handle_get_buffer_opt(buf_handle) {
            buf.terminal.set(TermId::NULL);
        }
        let should_close = with_term_mut(term_id, |t| {
            if t.refcount == 0 {
                t.destroy = true;
                Some(t.channel())
            } else {
                None
            }
        });
        if let Some(chan) = should_close {
            channel_term_close(&chan);
        }
    } else if !only_destroy {
        for wp in for_all_windows_ptr() {
            if !wp.w_buffer.get().is_null() && wp.buf().b_fnum.get() == buf_handle {
                wp.w_redr_status.set(true);
            }
        }
        pos = with_term(term_id, |term| {
            row_to_linenr(term.scrollback_rows, term.cursor.row).min(pos)
        });
    }

    if only_destroy {
        return;
    }

    if status >= 0 {
        workspace_state().did_check_timestamps.set(false);
        workspace_state().need_check_timestamps.set(true);
    }

    if handle_get_buffer_opt(buf_handle).is_some() && !is_autocmd_blocked() {
        let mut save_v_event = SaveVEvent::new();
        let dict = get_v_event(&mut save_v_event);
        tv_dict_add_nr(&dict, c"status", i64::from(status));
        tv_dict_set_keys_readonly(&dict);

        let mut data_items = [KeyValuePair {
            key: cstr_slice_as_string(b"pos\0"),
            value: integer_obj(i64::from(pos)),
        }];
        let data_obj = Object::Dict(Dict::from_slice(&mut data_items[..1]));

        apply_autocmds_group(
            EVENT_TERMCLOSE,
            None,
            None,
            status >= 0,
            AUGROUP_ALL,
            handle_get_buffer_opt(buf_handle).as_deref(),
            Some(&crate::globals::curwin()),
            None,
            Some(&data_obj),
            false,
        );

        restore_v_event(&dict, &mut save_v_event);
    }
}

pub fn terminal_state_change_event(buf_handle: ObjHandle) {
    if let Some(buf) = handle_get_buffer_opt(buf_handle)
        && !buf.terminal.get().is_null()
    {
        redraw_buf_line_later(&buf, buf.b_ml.ml_line_count.get(), false);
    }
}

pub fn terminal_set_state(term_id: TermId, suspended: bool) {
    with_term_mut(term_id, |term| {
        if term.suspended != suspended {
            multiqueue_put_event(
                refresh_timer_events(),
                Event::TermStateChange(term.buf_handle),
            );
        }
        term.suspended = suspended;
    });
}

/// Snapshot the numeric reader row before window geometry changes. This is
/// per-window: a smaller split can resize without changing the shared VT size.
pub(crate) fn terminal_record_window_resize(term_id: TermId, win: &WinInfoInfo) {
    if with_term(term_id, |term| term.closed)
        || (win == curwin() && (is_focused(term_id) || edit_state().visual_global.active.get()))
    {
        return;
    }
    let Some(win) = handle_get_window_opt(win.handle) else {
        return;
    };
    let buf = win.buf();
    let (reading, generation) = with_term_mut(term_id, |term| {
        term.resize_generation = term.resize_generation.wrapping_add(1);
        (term.reading_views.take(), term.resize_generation)
    });
    let mut reading = reading.unwrap_or_else(|| view::ReadingViews::capture(term_id, &buf, false));
    reading.resized_window(term_id, &buf, win, generation);
    with_term_mut(term_id, |term| {
        term.reading_views = Some(reading);
        invalidate_terminal(term_id, term, -1, -1);
    });
}

pub fn terminal_check_size(term_id: TermId) {
    if with_term(term_id, |t| t.closed) {
        return;
    }

    let mut width: u16 = 0;
    let mut height: u16 = 0;

    for tp in for_all_tabpages_ptr() {
        for wp in for_all_windows_in_tab_ptr(&tp) {
            if !is_ctx_win(&wp)
                && !wp.w_buffer.get().is_null()
                && (*wp).buf().terminal.get() == term_id
            {
                let win_width = (wp.w_view_width.get() - win_col_off(&wp)).max(0) as u16;
                width = width.max(win_width);
                height = height.max(wp.w_view_height.get().max(0) as u16);
            }
        }
    }

    with_term_mut(term_id, |term| {
        let old_width = if term.pending.resize {
            term.pending.width
        } else {
            term.width as u16
        };
        let old_height = if term.pending.resize {
            term.pending.height
        } else {
            term.height as u16
        };
        if (old_height == height && old_width == width) || height == 0 || width == 0 {
            return;
        }

        // The Ghostty terminal is resized when refreshing the buffer, after all windows got
        // their new sizes.
        term.pending.width = width;
        term.pending.height = height;
        term.pending.resize = true;
        invalidate_terminal(term_id, term, -1, -1);
    });
}

fn set_terminal_winopts(s: &mut TerminalState) {
    debug_assert!(s.save_curwin_handle == 0);

    s.save_curwin_handle = curwin().handle;
    s.save_w_p_cul = curwin().w_onebuf_opt.wo_cul.get();
    s.save_w_p_culopt = None;
    s.save_w_p_culopt_flags = curwin().w_p_culopt_flags.get();
    s.save_w_p_cuc = curwin().w_onebuf_opt.wo_cuc.get();
    s.save_w_p_so = curwin().w_onebuf_opt.wo_so.get();
    s.save_w_p_siso = curwin().w_onebuf_opt.wo_siso.get();

    if curwin().w_onebuf_opt.wo_cul.get()
        && (curwin().w_p_culopt_flags.get() & K_OPT_CULOPT_FLAG_NUMBER) != 0
    {
        if curwin().w_onebuf_opt.wo_culopt.as_bytes() != b"number" {
            s.save_w_p_culopt = Some(curwin().w_onebuf_opt.wo_culopt.to_owned());
            curwin().w_onebuf_opt.wo_culopt.set_option_cstr(c"number");
        }
        curwin().w_p_culopt_flags.set(K_OPT_CULOPT_FLAG_NUMBER);
    } else {
        curwin().w_onebuf_opt.wo_cul.set(false);
    }
    curwin().w_onebuf_opt.wo_cuc.set(false);
    curwin().w_onebuf_opt.wo_so.set(0);
    curwin().w_onebuf_opt.wo_siso.set(0);

    if curwin().w_onebuf_opt.wo_cuc.get() != s.save_w_p_cuc {
        redraw_later(Some(&crate::globals::curwin()), UPD_SOME_VALID);
    } else if curwin().w_onebuf_opt.wo_cul.get() != s.save_w_p_cul
        || (curwin().w_onebuf_opt.wo_cul.get()
            && curwin().w_p_culopt_flags.get() != s.save_w_p_culopt_flags)
    {
        redraw_later(Some(&crate::globals::curwin()), UPD_VALID);
    }
}

fn unset_terminal_winopts(s: &mut TerminalState) {
    debug_assert!(s.save_curwin_handle != 0);

    let term_buf_handle = with_term(s.term, |t| t.buf_handle);
    if let Some(wp) = handle_get_window_opt(s.save_curwin_handle) {
        let mut restore_winopts = |winopts: &Winopt| {
            if let Some(saved) = s.save_w_p_culopt.take() {
                winopts.wo_culopt.set_option_cstr(saved.as_c_str());
            }
            winopts.wo_cul.set(s.save_w_p_cul);
            winopts.wo_cuc.set(s.save_w_p_cuc);
            winopts.wo_so.set(s.save_w_p_so);
            winopts.wo_siso.set(s.save_w_p_siso);
        };
        if wp.buf().b_fnum.get() != term_buf_handle {
            if let Some(buf) = handle_get_buffer_opt(term_buf_handle) {
                buf.with_wininfo(|wininfo| {
                    for wip in wininfo {
                        if !wip.wi_win.is_null()
                            && wip.wi_win.handle == s.save_curwin_handle
                            && wip.wi_optset
                        {
                            restore_winopts(&wip.wi_opt);
                            break;
                        }
                    }
                });
            }
        } else {
            if win_valid(Some(&wp)) {
                if s.save_w_p_cuc != wp.w_onebuf_opt.wo_cuc.get() {
                    redraw_later(Some(&wp), UPD_SOME_VALID);
                } else if s.save_w_p_cul != wp.w_onebuf_opt.wo_cul.get()
                    || (s.save_w_p_cul && s.save_w_p_culopt_flags != wp.w_p_culopt_flags.get())
                {
                    redraw_later(Some(&wp), UPD_VALID);
                }
            }
            wp.w_p_culopt_flags.set(s.save_w_p_culopt_flags);
            restore_winopts(&wp.w_onebuf_opt);
        }
    }

    s.save_w_p_culopt = None;
    s.save_curwin_handle = 0;
}

pub fn terminal_enter() -> bool {
    let buf = workspace_state().curbuf.get();

    debug_assert!(!buf.terminal.get().is_null());

    let mut s = TerminalState::new();
    s.term = buf.terminal.get();
    s.cursor_visible = true;
    edit_state().ins_global.stop_insert_mode.set(false);

    terminal_check_size(s.term);

    atom_term_enter();
    let save_state = edit_state().state_global.get();
    s.save_rd = screen_state().redrawing_disabled.get();
    edit_state().state_global.set(MODE_TERMINAL);
    screen_state().redrawing_disabled.set(0);

    set_terminal_winopts(&mut s);

    let entering_window = curwin();
    with_term_mut(s.term, |term| {
        if let Some(reading) = &mut term.reading_views {
            reading.forget_window(&entering_window);
        }
        term.pending.cursor = true;
    });
    adjust_topline_cursor(s.term, buf.borrow(), 0, None);
    showmode();
    ui_cursor_shape();

    terminal_focus(s.term, true);
    curbuf()
        .b_last_changedtick_i
        .set(buf_get_changedtick(&curbuf()));

    with_term_mut(s.term, |t| t.refcount += 1);
    apply_autocmds(EVENT_TERMENTER, None, None, false, curbuf_opt().as_deref());
    may_trigger_modechanged();
    let buf_handle = with_term_mut(s.term, |t| {
        t.refcount -= 1;
        t.buf_handle
    });
    if buf_handle == 0 {
        s.close = true;
    }

    state_enter(&mut s);

    if !s.got_bsl_o {
        edit_state().restart_edit.set(0);
    }
    edit_state().state_global.set(save_state);
    screen_state().redrawing_disabled.set(s.save_rd);
    if !s.cursor_visible {
        ui_busy_stop();
    }

    let _ = parse_shape_opt(SHAPE_CURSOR);

    unset_terminal_winopts(&mut s);

    terminal_focus(s.term, false);
    curbuf()
        .b_last_changedtick
        .set(buf_get_changedtick(&curbuf()));

    if s.term == curbuf().terminal.get() && !s.close {
        flush_refresh(s.term);
        terminal_check_cursor();
    }
    if edit_state().restart_edit.get() != 0 {
        showmode();
    } else {
        unshowmode(true);
    }
    ui_cursor_shape();

    if s.close {
        with_term_mut(s.term, |t| t.refcount += 1);
    }
    apply_autocmds(EVENT_TERMLEAVE, None, None, false, curbuf_opt().as_deref());
    if s.close {
        let (buf_handle, chan) = with_term_mut(s.term, |t| {
            t.refcount -= 1;
            t.destroy = true;
            (t.buf_handle, t.channel())
        });

        channel_term_close(&chan);

        if buf_handle != 0 {
            do_buffer(DOBUF_WIPE, DOBUF_FIRST, FORWARD, buf_handle, 1);
        }
    }

    s.got_bsl_o
}

fn terminal_check_cursor() {
    let term_id = curbuf().terminal.get();
    let (lnum_target, suspended) = with_term(term_id, |term| {
        (
            row_to_linenr(term.scrollback_rows, term.cursor.row),
            term.suspended,
        )
    });
    curwin()
        .w_cursor
        .set_lnum(curbuf().b_ml.ml_line_count.get().min(lnum_target));
    let topline = (curbuf().b_ml.ml_line_count.get() - curwin().w_view_height.get() + 1).max(1);
    if topline != curwin().w_topline.get() {
        set_topline(&curwin(), topline);
    }
    if suspended && (edit_state().state_global.get() & MODE_TERMINAL) != 0 {
        curwin().w_cursor.set(CursorPos {
            lnum: curbuf().b_ml.ml_line_count.get(),
            col: 0,
            coladd: 0,
        });
    } else {
        let off = if (edit_state().state_global.get() & MODE_TERMINAL) != 0 {
            0
        } else if curwin().w_onebuf_opt.wo_rl.get() {
            1
        } else {
            -1
        };
        let vcol = cursor_virtcol(term_id);
        coladvance(&curwin(), (vcol + off).max(0));
    }
}

fn terminal_check_focus(s: &mut TerminalState) -> bool {
    if curbuf().terminal.get().is_null() {
        return false;
    }

    if s.save_curwin_handle != curwin().handle {
        unset_terminal_winopts(s);
        set_terminal_winopts(s);
    }
    let cur_term = curbuf().terminal.get();
    if s.term != cur_term {
        terminal_focus(s.term, false);
        if s.close {
            let chan = with_term_mut(s.term, |t| {
                t.destroy = true;
                t.channel()
            });
            channel_term_close(&chan);
            s.close = false;
        }

        s.term = cur_term;
        with_term_mut(s.term, |term| {
            term.pending.cursor = true;
            invalidate_terminal(s.term, term, -1, -1);
        });
        terminal_focus(s.term, true);
    }
    true
}

fn terminal_check(s: &mut TerminalState) -> i32 {
    debug_assert!(
        !s.close || (with_term(s.term, |t| t.buf_handle == 0) && s.term != curbuf().terminal.get())
    );

    if edit_state().ins_global.stop_insert_mode.get() || !terminal_check_focus(s) {
        return 0;
    }

    terminal_check_refresh();

    terminal_check_cursor();
    validate_cursor(&curwin());

    with_term_mut(s.term, |t| t.refcount += 1);
    if has_event(EVENT_TEXTCHANGEDT)
        && curbuf().b_last_changedtick_i.get() != buf_get_changedtick(&curbuf())
    {
        apply_autocmds(
            EVENT_TEXTCHANGEDT,
            None,
            None,
            false,
            curbuf_opt().as_deref(),
        );
        curbuf()
            .b_last_changedtick_i
            .set(buf_get_changedtick(&curbuf()));
    }
    may_trigger_win_scrolled_resized();
    let buf_handle = with_term_mut(s.term, |t| {
        t.refcount -= 1;
        t.buf_handle
    });
    if buf_handle == 0 {
        s.close = true;
    }

    if !terminal_check_focus(s) {
        return 0;
    }
    terminal_check_cursor();
    validate_cursor(&curwin());

    show_cursor_info_later(false);
    if screen_state().must_redraw.get() != 0 {
        update_screen();
    } else {
        redraw_statuslines();
        if cmdline_state().clear_cmdline.get()
            || cmdline_state().redraw_cmdline.get()
            || cmdline_state().redraw_mode.get()
        {
            showmode();
        }
    }

    setcursor();
    refresh_cursor(s.term, &mut s.cursor_visible);
    ui_flush();
    1
}

fn terminal_execute(s: &mut TerminalState, key: i32) -> i32 {
    let key_modifiers = input_state().mod_mask.get();
    let mut tmp_mod_mask = key_modifiers;
    let mod_key = merge_modifiers(key, &mut tmp_mod_mask);

    match mod_key {
        K_LEFTMOUSE | K_LEFTDRAG | K_LEFTRELEASE | K_MIDDLEMOUSE | K_MIDDLEDRAG
        | K_MIDDLERELEASE | K_RIGHTMOUSE | K_RIGHTDRAG | K_RIGHTRELEASE | K_X1MOUSE | K_X1DRAG
        | K_X1RELEASE | K_X2MOUSE | K_X2DRAG | K_X2RELEASE | K_MOUSEDOWN | K_MOUSEUP
        | K_MOUSELEFT | K_MOUSERIGHT | K_MOUSEMOVE => {
            if send_mouse_event(s.term, mod_key, tmp_mod_mask) {
                return 0;
            }
        }
        K_PASTE_START => {
            paste_repeat(1);
        }
        K_EVENT => {
            with_term_mut(s.term, |t| t.refcount += 1);
            state_handle_k_event(false);
            let buf_handle = with_term_mut(s.term, |t| {
                t.refcount -= 1;
                t.buf_handle
            });
            if buf_handle == 0 {
                s.close = true;
            }
        }
        K_COMMAND => {
            do_cmdline(None, crate::cmdexpand::LineGetter::CmdKeyCmd, 0);
        }
        K_LUA => {
            map_execute_lua(false, false);
        }
        K_IGNORE | K_NOP => {}
        _ => {
            if mod_key == CTRL_N && s.got_bsl {
                return 0;
            }
            if mod_key == CTRL_O && s.got_bsl {
                s.got_bsl_o = true;
                edit_state().restart_edit.set(b'I' as i32);
                return 0;
            }
            if mod_key == CTRL_BSL && !s.got_bsl {
                s.got_bsl = true;
                return 1;
            }
            if with_term(s.term, |t| t.suspended) {
                let chan = with_term(s.term, |t| t.channel());
                channel_term_resume(&chan);
                terminal_set_state(s.term, false);
                return 1;
            }
            if with_term(s.term, |t| t.closed) {
                s.close = true;
                return 0;
            }

            s.got_bsl = false;
            terminal_send_key(s.term, key, key_modifiers);
        }
    }

    1
}

pub fn terminal_destroy(chan: &crate::channel::Channel) {
    let term_id = chan.term.get();
    if term_id.is_null() {
        return;
    }
    let buf_handle = with_term_mut(term_id, |t| {
        let bh = t.buf_handle;
        t.buf_handle = 0;
        bh
    });
    if let Some(buf) = handle_get_buffer_opt(buf_handle) {
        buf.terminal.set(TermId::NULL);
    }

    if with_term(term_id, |t| t.refcount == 0) {
        flush_refresh(term_id);
        let delete_bytes = with_term_mut(term_id, |t| t.kitty_graphics.clear_all());
        if !delete_bytes.is_empty() {
            crate::ui::ui_call_kitty_send(NvimString::from_bytes(&delete_bytes));
        }
        let pending_events = with_term(term_id, |t| t.pending_events());
        multiqueue_move_events(main_loop_events(), pending_events);

        chan.term.set(TermId::NULL);

        let idx = (term_id.0 - 1) as usize;
        let removed_term = TERMINALS.with(|terms| terms.borrow_mut()[idx].take());
        let removed_gt = GHOSTTYS.with(|gts| gts.borrow_mut()[idx].take());
        FREE_TERM_IDS.with(|free| free.borrow_mut().push(idx));
        // Free tracked grid refs (in `removed_term`) before freeing the Ghostty terminal.
        drop(removed_term);
        drop(removed_gt);
    }
}

fn terminal_send(term_id: TermId, data: &[u8]) {
    let chan = with_term(term_id, |term| {
        if term.closed {
            return None;
        }
        if let Some(ref send_buf) = term.pending.send {
            if !data.is_empty() {
                send_buf.borrow_mut().extend_from_slice(data);
            }
            return None;
        }
        Some(term.channel())
    });
    if let Some(chan) = chan {
        channel_term_write(data, &chan);
    }
}

fn is_filter_char(c: i32) -> bool {
    let flag = match c {
        0x08 => K_OPT_TPF_FLAG_BS,
        0x09 => K_OPT_TPF_FLAG_HT,
        0x0A | 0x0D => 0,
        0x0C => K_OPT_TPF_FLAG_FF,
        0x1b => K_OPT_TPF_FLAG_ESC,
        0x7F => K_OPT_TPF_FLAG_DEL,
        _ => {
            if c < b' ' as i32 {
                K_OPT_TPF_FLAG_C0
            } else if (0x80..=0x9F).contains(&c) {
                K_OPT_TPF_FLAG_C1
            } else {
                0
            }
        }
    };
    (opt_vars().tpf_flags.get() & flag) != 0
}

fn send_paste_bracket(term_id: TermId, start: bool) {
    let enabled = with_ghostty(term_id, |gt| {
        gt.mode_enabled(abi::MODE_BRACKETED_PASTE)
            .expect("mode_enabled")
    });
    if enabled {
        terminal_send(term_id, if start { b"\x1b[200~" } else { b"\x1b[201~" });
    }
}

pub fn terminal_set_streamed_paste(term_id: TermId, streamed: bool) {
    let changed = with_term_mut(term_id, |term| {
        let changed = term.streamed_paste != streamed;
        term.streamed_paste = streamed;
        changed
    });
    if changed {
        send_paste_bracket(term_id, streamed);
    }
}

pub fn terminal_paste(count: i32, y_slice: &[NvimString]) {
    if y_slice.is_empty() {
        return;
    }
    let cur_term = curbuf().terminal.get();
    if !with_term(cur_term, |t| t.streamed_paste) {
        send_paste_bracket(cur_term, true);
    }
    let mut buff: Vec<u8> = Vec::with_capacity(y_slice[0].size);
    for _ in 0..count {
        for (j, item) in y_slice.iter().enumerate() {
            if j > 0 {
                let term_now = curbuf().terminal.get();
                #[cfg(windows)]
                terminal_send(term_now, b"\r\n");
                #[cfg(not(windows))]
                terminal_send(term_now, b"\n");
            }
            let item_bytes = item.cstr_bytes();
            buff.clear();
            buff.reserve(item.size);
            let mut pos = 0;
            while pos < item_bytes.len() {
                let rem = &item_bytes[pos..];
                let len = utf_slice2len(rem).max(1);
                let c = utf_slice2char(rem);
                if !is_filter_char(c) {
                    buff.extend_from_slice(&rem[..len]);
                }
                pos += len;
            }
            let term_now = curbuf().terminal.get();
            terminal_send(term_now, &buff);
        }
    }
    let term_end = curbuf().terminal.get();
    if !with_term(term_end, |t| t.streamed_paste) {
        send_paste_bracket(term_end, false);
    }
}

fn get_unshifted_codepoint(utf8: &[u8]) -> u32 {
    if utf8.len() != 1 {
        return 0;
    }
    let c = utf8[0];
    if c.is_ascii_uppercase() {
        u32::from(c + (b'a' - b'A'))
    } else if c.is_ascii_lowercase()
        || c.is_ascii_digit()
        || matches!(c, b'[' | b']' | b'\\' | b'/')
    {
        u32::from(c)
    } else {
        0
    }
}

fn numpad_text(key: u32) -> Option<&'static str> {
    match key {
        abi::KEY_NUMPAD_DECIMAL => Some("."),
        abi::KEY_NUMPAD_ADD => Some("+"),
        abi::KEY_NUMPAD_SUBTRACT => Some("-"),
        abi::KEY_NUMPAD_MULTIPLY => Some("*"),
        abi::KEY_NUMPAD_DIVIDE => Some("/"),
        abi::KEY_NUMPAD_COMMA => Some(","),
        abi::KEY_NUMPAD_EQUAL => Some("="),
        abi::KEY_NUMPAD_0 => Some("0"),
        abi::KEY_NUMPAD_1 => Some("1"),
        abi::KEY_NUMPAD_2 => Some("2"),
        abi::KEY_NUMPAD_3 => Some("3"),
        abi::KEY_NUMPAD_4 => Some("4"),
        abi::KEY_NUMPAD_5 => Some("5"),
        abi::KEY_NUMPAD_6 => Some("6"),
        abi::KEY_NUMPAD_7 => Some("7"),
        abi::KEY_NUMPAD_8 => Some("8"),
        abi::KEY_NUMPAD_9 => Some("9"),
        _ => None,
    }
}

fn send_key_event(term_id: TermId, key: u32, mods: u16, utf8: &str) {
    let unshifted = get_unshifted_codepoint(utf8.as_bytes());
    let bytes = with_ghostty_mut(term_id, |gt| {
        gt.encode_key(key, mods, utf8, unshifted)
            .expect("encode_key")
    });
    if !bytes.is_empty() {
        terminal_send(term_id, &bytes);
    }
}

fn terminal_send_key(term_id: TermId, mut c: i32, mut modifiers: i32) {
    if c == K_ZERO {
        c = CTRL_AT;
    }

    c = unsimplify_key(c, &mut modifiers);
    let mods = convert_modifiers(modifiers);
    if (mods & abi::MODS_CTRL) != 0
        && (mods & abi::MODS_SHIFT) == 0
        && (b'A' as i32..=b'Z' as i32).contains(&c)
    {
        c += (b'a' - b'A') as i32;
    }

    let key = convert_key(c);
    if key != abi::KEY_UNIDENTIFIED {
        let utf8 = numpad_text(key).unwrap_or("");
        send_key_event(term_id, key, mods, utf8);
        return;
    }

    if is_special(c) {
        return;
    }

    if c < 0x20 || c == DEL {
        // Simplified control key: Alt is an ESC prefix, e.g. <M-C-a> => "\x1b\x01".
        let seq = [ESC as u8, c as u8];
        let alt = (mods & abi::MODS_ALT) != 0;
        terminal_send(term_id, if alt { &seq[..] } else { &seq[1..] });
        return;
    }

    let mut utf8 = [0u8; MB_MAXBYTES];
    let utf8_len = utf_char2bytes(c, &mut utf8).max(0) as usize;
    if let Ok(text) = std::str::from_utf8(&utf8[..utf8_len]) {
        send_key_event(term_id, abi::KEY_UNIDENTIFIED, mods, text);
    }
}

pub fn on_sync_flush(buf_handle: ObjHandle) {
    if exc_state().exiting.get() {
        return;
    }
    let Some(buf) = handle_get_buffer_opt(buf_handle) else {
        return;
    };
    let term_id = buf.terminal.get();
    if term_id.is_null() || with_term(term_id, |term| term.synchronized_output) {
        return;
    }
    block_autocmds();
    refresh_terminal(term_id);
    unblock_autocmds();
}

fn drain_ghostty_events(term_id: TermId) {
    let events = with_ghostty_mut(term_id, GhosttyTerminal::take_events);
    for event in events {
        match event {
            ghostty_vt::Event::Output(bytes) => {
                terminal_send(term_id, &bytes);
            }
            ghostty_vt::Event::Bell => {
                vim_beep(K_OPT_BO_FLAG_TERM);
            }
            ghostty_vt::Event::Title(title) => {
                let buf_handle = with_term(term_id, |t| t.buf_handle);
                buf_set_term_title(handle_get_buffer_opt(buf_handle).as_deref(), &title);
            }
            ghostty_vt::Event::Clipboard { selection, data } => {
                let regname = if selection == abi::CLIPBOARD_LOCATION_PRIMARY {
                    b'*'
                } else {
                    b'+'
                };
                let end = data.iter().position(|&b| b == 0).unwrap_or(data.len());
                let cstr = CString::new(&data[..end]).unwrap();
                multiqueue_put_event(
                    main_loop_events(),
                    Event::TermClipboardSet {
                        regname,
                        data: cstr,
                    },
                );
            }
            ghostty_vt::Event::RenderHold(held) => {
                with_term_mut(term_id, |term| {
                    if term.synchronized_output && !held {
                        term.sync_flush_pending = true;
                        term.sync_scrollback_redraw = true;
                    }
                    term.synchronized_output = held;
                });
            }
        }
    }
}

fn vt_write(term_id: TermId, data: &[u8]) {
    let mut rest = data;
    while !rest.is_empty() {
        let stop = with_ghostty_mut(term_id, |gt| {
            gt.write_until(rest, abi::TERMREQUEST_START | abi::TERMREQUEST_END)
                .expect("write_until")
        });
        // Drain events produced up to this boundary BEFORE termrequest_handle_stop()
        // sets `term.pending.send`, so replies generated before/by this sequence are
        // dispatched in order while subsequent replies queue behind the TermRequest.
        drain_ghostty_events(term_id);
        match stop {
            None => {
                with_term_mut(term_id, |term| termrequest_append(term, rest));
                break;
            }
            Some(stop) => {
                let consumed = stop.consumed;
                termrequest_handle_stop(term_id, &rest[..consumed], &stop);
                rest = &rest[consumed..];
            }
        }
    }
    with_term_mut(term_id, |term| invalidate_terminal(term_id, term, -1, -1));
}

pub fn terminal_receive(term_id: TermId, data_bytes: &[u8]) {
    if data_bytes.is_empty() {
        return;
    }

    let (force_crlf, resize_buf) = with_term(term_id, |t| {
        (
            t.opts.force_crlf,
            (t.pending.resize && !t.synchronized_output).then_some(t.buf_handle),
        )
    });
    if let Some(buf_handle) = resize_buf {
        // Resize the old grid before accepting the application's next frame.
        // A deferred resize inside an OSC-forced refresh would otherwise end
        // Ghostty's render hold and consume an incomplete history replay.
        flush_refresh(term_id);
        // Buffer-update callbacks are allowed to close/change the terminal.
        if handle_get_buffer_opt(buf_handle).is_none_or(|buf| buf.terminal.get() != term_id) {
            return;
        }
    }
    if force_crlf {
        let mut crlf_data: Vec<u8> = Vec::with_capacity(data_bytes.len());
        for (i, &b) in data_bytes.iter().enumerate() {
            if b == b'\n' && (i == 0 || data_bytes[i - 1] != b'\r') {
                crlf_data.push(b'\r');
            }
            crlf_data.push(b);
        }
        vt_write(term_id, &crlf_data);
    } else {
        vt_write(term_id, data_bytes);
    }

    if with_term(term_id, |t| t.sync_flush_pending) {
        let buf_handle = with_term_mut(term_id, |term| {
            term.sync_flush_pending = false;
            term.invalid_start = 0;
            term.invalid_end = term.height;
            term.buf_handle
        });
        multiqueue_put_event(main_loop_events(), Event::TermSyncFlush(buf_handle));
    }
}

const fn get_underline_hl_flag(underline: u16) -> i32 {
    match underline {
        abi::SGR_UNDERLINE_NONE => 0,
        abi::SGR_UNDERLINE_SINGLE => HL_UNDERLINE,
        abi::SGR_UNDERLINE_DOUBLE => HL_UNDERDOUBLE,
        abi::SGR_UNDERLINE_CURLY => HL_UNDERCURL,
        abi::SGR_UNDERLINE_DOTTED => HL_UNDERDOTTED,
        abi::SGR_UNDERLINE_DASHED => HL_UNDERDASHED,
        _ => HL_UNDERLINE,
    }
}

fn convert_color(palette: &[Rgb; 256], color: Color) -> TerminalColorAttrs {
    match color {
        Color::Indexed(idx) => TerminalColorAttrs {
            idx: i16::from(idx) + 1,
            rgb: palette[usize::from(idx)].to_rgb_i32(),
        },
        Color::Rgb([r, g, b]) => TerminalColorAttrs {
            idx: 0,
            rgb: Rgb { r, g, b }.to_rgb_i32(),
        },
        Color::Default => TerminalColorAttrs { idx: 0, rgb: -1 },
    }
}

fn cell_url_attr(grid_ref: &GridRef<'_>) -> i32 {
    let Ok(Some(uri)) = grid_ref.hyperlink_uri() else {
        return 0;
    };
    let end = uri.iter().position(|&b| b == 0).unwrap_or(uri.len());
    let Ok(cstr) = CString::new(&uri[..end]) else {
        return 0;
    };
    hl_add_url(0, &cstr)
}

fn cell_attr(
    color_set: &[bool; 16],
    cell: RawCell,
    style: Style,
    palette: &[Rgb; 256],
    default_palette: &[Rgb; 256],
    url_attr: i32,
) -> i32 {
    let fg = convert_color(palette, style.fg);
    let bg_color = cell.resolve_bg_color(style.bg).expect("resolve_bg_color");
    let bg = convert_color(palette, bg_color);
    let underline = get_underline_hl_flag(style.underline_style());
    let sp = if underline != 0 {
        convert_color(palette, style.underline).rgb
    } else {
        -1
    };

    let mut hl_attrs = (if (style.flags & abi::STYLE_FLAG_BOLD) != 0 {
        HL_BOLD
    } else {
        0
    }) | (if (style.flags & abi::STYLE_FLAG_FAINT) != 0 {
        HL_DIM
    } else {
        0
    }) | (if (style.flags & abi::STYLE_FLAG_BLINK) != 0 {
        HL_BLINK
    } else {
        0
    }) | (if (style.flags & abi::STYLE_FLAG_INVISIBLE) != 0 {
        HL_CONCEALED
    } else {
        0
    }) | (if (style.flags & abi::STYLE_FLAG_OVERLINE) != 0 {
        HL_OVERLINE
    } else {
        0
    }) | (if (style.flags & abi::STYLE_FLAG_ITALIC) != 0 {
        HL_ITALIC
    } else {
        0
    }) | (if (style.flags & abi::STYLE_FLAG_INVERSE) != 0 {
        HL_INVERSE
    } else {
        0
    }) | underline
        | (if (style.flags & abi::STYLE_FLAG_STRIKETHROUGH) != 0 {
            HL_STRIKETHROUGH
        } else {
            0
        });

    let fg_set = fg.idx != 0
        && ((fg.idx <= 16 && color_set[(fg.idx - 1) as usize])
            || palette[(fg.idx - 1) as usize] != default_palette[(fg.idx - 1) as usize]);
    let bg_set = bg.idx != 0
        && ((bg.idx <= 16 && color_set[(bg.idx - 1) as usize])
            || palette[(bg.idx - 1) as usize] != default_palette[(bg.idx - 1) as usize]);

    if fg.idx != 0 && !fg_set {
        hl_attrs |= HL_FG_INDEXED;
    }
    if bg.idx != 0 && !bg_set {
        hl_attrs |= HL_BG_INDEXED;
    }

    let mut attr_id = 0;
    if hl_attrs != 0 || fg.rgb != -1 || bg.rgb != -1 {
        let mut attrs = HlAttrs {
            cterm_ae_attr: hl_attrs,
            cterm_fg_color: fg.idx,
            cterm_bg_color: bg.idx,
            rgb_ae_attr: hl_attrs,
            rgb_fg_color: fg.rgb,
            rgb_bg_color: bg.rgb,
            rgb_sp_color: sp,
            hl_blend: -1,
            font: 0,
            url: -1,
        };
        attr_id = hl_get_term_attr(&mut attrs);
    }

    if url_attr > 0 {
        hl_combine_attr(attr_id, url_attr)
    } else {
        attr_id
    }
}

fn grid_ref_cell_attr(
    color_set: &[bool; 16],
    grid_ref: &GridRef<'_>,
    palette: &[Rgb; 256],
    default_palette: &[Rgb; 256],
) -> i32 {
    let cell = grid_ref.raw_cell().expect("grid_ref.raw_cell");
    let style = grid_ref.style().expect("grid_ref.style");
    let url_attr = if cell.has_hyperlink().expect("has_hyperlink") {
        cell_url_attr(grid_ref)
    } else {
        0
    };
    cell_attr(color_set, cell, style, palette, default_palette, url_attr)
}

/// Copies the UTF-8 text of the current cell into `dst` (up to `MAX_SCHAR_SIZE - 1` bytes)
/// and returns its length, truncating overlong grapheme clusters at a codepoint boundary.
fn cell_text(cells: &RenderRowCells<'_>, dst: &mut [u8]) -> usize {
    let cap = (MAX_SCHAR_SIZE - 1).min(dst.len());
    match cells
        .graphemes_utf8(&mut dst[..cap])
        .expect("graphemes_utf8")
    {
        Ok(len) => len,
        Err(full_len) => {
            let mut full = vec![0u8; full_len];
            let written = cells
                .graphemes_utf8(&mut full)
                .expect("graphemes_utf8 full")
                .expect("graphemes_utf8 full fit");
            full.truncate(written);
            let mut max_len = cap.min(full.len());
            if max_len < full.len() {
                max_len -= utf_cp_bounds(&full, max_len).begin_off as usize;
            }
            dst[..max_len].copy_from_slice(&full[..max_len]);
            max_len
        }
    }
}

fn cell_display_width(cells: &RenderRowCells<'_>) -> i32 {
    let mut text = [0u8; MAX_SCHAR_SIZE];
    let len = cell_text(cells, &mut text);
    if len == 0 {
        return 1;
    }
    let ci = utf_slice2_str_char_info_no_nul(&text[..len]);
    let mut size = len as i32;
    utf_cluster_info_len(ci, &mut size).cells
}

/// Converts Ghostty's cursor column on the active row to the virtual column in the buffer.
fn cursor_virtcol(term_id: TermId) -> i32 {
    let (cursor_row, cursor_col, width) =
        with_term(term_id, |t| (t.cursor.row, t.cursor.col, t.width));
    if cursor_col <= 0 || cursor_row < 0 {
        return cursor_col.max(0);
    }

    with_ghostty(term_id, |gt| {
        gt.with_render_row_cells(cursor_row as u16, |cells| {
            let mut vcol = 0i32;
            let mut col = 0i32;
            while col < cursor_col && col < width {
                cells.select(col as u16).expect("row_cells_select");
                let cell = cells.raw_cell().expect("raw_cell");
                let wide = cell.wide().expect("cell.wide");
                let cell_width = if wide == abi::CELL_WIDE_WIDE { 2 } else { 1 };
                let next_col = col + cell_width;
                let display_width = cell_display_width(cells);
                if next_col > cursor_col {
                    vcol += display_width.min(cursor_col - col);
                    return vcol;
                }
                vcol += display_width;
                col = next_col;
            }
            vcol + cursor_col - col
        })
        .expect("with_render_row_cells")
        .unwrap_or(cursor_col)
    })
}

pub fn terminal_get_line_attributes(term_id: TermId, linenr: i32, term_attrs: &mut [i32]) {
    debug_assert!(linenr != 0);
    if linenr < 1 {
        return;
    }

    let (scrollback_rows, height, term_width, color_set) = with_term(term_id, |t| {
        (t.scrollback_rows, t.height, t.width, t.color_set)
    });

    let screen_row = (linenr - 1) as usize;
    if screen_row >= scrollback_rows + height.max(0) as usize {
        return;
    }

    let width = term_width.min(TERM_ATTRS_MAX).min(term_attrs.len() as i32);
    if width <= 0 {
        return;
    }

    with_ghostty(term_id, |gt| {
        let colors = gt.render_colors().expect("render_colors");
        let default_palette = gt.default_palette().expect("default_palette");

        if screen_row < scrollback_rows {
            // Grid refs walk scrollback pages; look up the row once at `width - 1` and slide `x`
            // along it unless an incomplete reflow left its page narrower.
            let mut full_ref = gt
                .grid_ref(Point::screen((width - 1) as u16, screen_row as u32))
                .expect("grid_ref");
            for col in 0..width {
                if let Some(ref mut grid_ref) = full_ref {
                    grid_ref.set_x(col as u16);
                    term_attrs[col as usize] =
                        grid_ref_cell_attr(&color_set, grid_ref, &colors.palette, &default_palette);
                } else {
                    let Some(grid_ref) = gt
                        .grid_ref(Point::screen(col as u16, screen_row as u32))
                        .expect("grid_ref")
                    else {
                        break;
                    };
                    term_attrs[col as usize] = grid_ref_cell_attr(
                        &color_set,
                        &grid_ref,
                        &colors.palette,
                        &default_palette,
                    );
                }
            }
            return;
        }

        let row = (screen_row - scrollback_rows) as u16;
        let _ = gt
            .with_render_row_cells(row, |cells| {
                for (col, slot) in term_attrs.iter_mut().take(width as usize).enumerate() {
                    if !cells.next_cell() {
                        break;
                    }
                    let cell = cells.raw_cell().expect("raw_cell");
                    let style = cells.style().expect("style");
                    let url_attr = if cell.has_hyperlink().expect("has_hyperlink") {
                        gt.grid_ref(Point::active(col as u16, u32::from(row)))
                            .expect("grid_ref")
                            .map_or(0, |r| cell_url_attr(&r))
                    } else {
                        0
                    };
                    *slot = cell_attr(
                        &color_set,
                        cell,
                        style,
                        &colors.palette,
                        &default_palette,
                        url_attr,
                    );
                }
            })
            .expect("with_render_row_cells");
    });
}

pub fn terminal_buf(term_id: TermId) -> Buffer {
    with_term(term_id, |t| t.buf_handle)
}

pub fn terminal_running(term_id: TermId) -> bool {
    with_term(term_id, |t| !t.closed)
}

pub fn terminal_suspended(term_id: TermId) -> bool {
    with_term(term_id, |t| t.suspended)
}

pub fn terminal_notify_theme(term_id: TermId, dark: bool) {
    let enabled = with_ghostty(term_id, |gt| {
        gt.mode_enabled(abi::MODE_REPORT_COLOR_SCHEME)
            .expect("mode_enabled")
    });
    if !enabled {
        return;
    }
    let seq: &[u8; 9] = if dark {
        b"\x1b[?997;1n"
    } else {
        b"\x1b[?997;2n"
    };
    terminal_send(term_id, seq);
}

/// Updates the terminal's default foreground, background, and cursor colors.
pub fn terminal_update_colors(term_id: TermId) {
    let dark = opt_vars().p_bg.first_byte() == b'd';
    let tgc = opt_vars().p_tgc.get();
    let normal_fg = screen_state().normal_fg.get();
    let normal_bg = screen_state().normal_bg.get();

    let fg = if tgc && normal_fg >= 0 {
        normal_fg
    } else if dark {
        0xffffff
    } else {
        0x000000
    };
    let bg = if tgc && normal_bg >= 0 {
        normal_bg
    } else if dark {
        0x000000
    } else {
        0xffffff
    };

    let mut cursor = None;
    let term_shape = shape_table_entry(SHAPE_IDX_TERM);
    if opt_vars().p_guicursor.first_byte() != 0 && term_shape.id != 0 {
        let attrs = syn_attr2entry(syn_id2attr(term_shape.id));
        if attrs.hl_blend != 100 && (attrs.rgb_ae_attr & HL_INVERSE) == 0 && attrs.rgb_bg_color >= 0
        {
            cursor = Some(Rgb::from_rgb_i32(attrs.rgb_bg_color));
        }
    }

    with_ghostty_mut(term_id, |gt| {
        gt.set_default_colors(Rgb::from_rgb_i32(fg), Rgb::from_rgb_i32(bg), cursor)
            .expect("set_default_colors");
    });
}

/// Updates the default colors for every open terminal buffer.
pub fn terminal_update_colors_all() {
    for buf in for_all_buffers_ptr() {
        if let Some(term_id) = buf.terminal.get().opt() {
            terminal_update_colors(term_id);
        }
    }
}

fn terminal_focus(term_id: TermId, focus: bool) {
    let enabled = with_ghostty(term_id, |gt| {
        gt.mode_enabled(abi::MODE_FOCUS_EVENT)
            .expect("mode_enabled")
    });
    if !enabled {
        return;
    }
    let (buf, len) = ghostty_vt::encode_focus(focus).expect("encode_focus");
    terminal_send(term_id, &buf[..len]);
}

fn buf_set_term_title(buf: Option<&FileBuf>, title: &[u8]) {
    let Some(buf_ref) = buf else {
        return;
    };

    buf_ref.b_locked.set(buf_ref.b_locked.get() + 1);
    let _ = dict_set_var(
        &buf_ref.b_vars(),
        cstr_slice_as_string(b"term_title\0"),
        string_obj(NvimString::from_bytes(title)),
        false,
        false,
    );
    buf_ref.b_locked.set(buf_ref.b_locked.get() - 1);
    status_redraw_buf(buf_ref);
}

pub fn term_clipboard_set(regname: u8, data: CString) {
    let lines = tv_list_alloc(K_LIST_LEN_MAY_KNOW_CONST);
    for line in data.as_bytes().split(|&b| b == b'\n') {
        tv_list_append_bytes(&lines, line);
    }
    drop(data);

    let args = tv_list_alloc(3);
    tv_list_append_list(&args, Some(&lines));
    tv_list_append_bytes(&args, b"v");
    tv_list_append_bytes(&args, &[regname]);
    eval_call_provider(c"clipboard", c"set", &args, true);
}

fn convert_modifiers(modifiers: i32) -> u16 {
    let mut mods = 0u16;
    if (modifiers & i32::from(MOD_MASK_SHIFT)) != 0 {
        mods |= abi::MODS_SHIFT;
    }
    if (modifiers & i32::from(MOD_MASK_CTRL)) != 0 {
        mods |= abi::MODS_CTRL;
    }
    if (modifiers & i32::from(MOD_MASK_ALT)) != 0 {
        mods |= abi::MODS_ALT;
    }
    if (modifiers & i32::from(MOD_MASK_CMD)) != 0 {
        mods |= abi::MODS_SUPER;
    }
    mods
}

fn convert_key(key: i32) -> u32 {
    match key {
        K_BS => abi::KEY_BACKSPACE,
        K_TAB | TAB => abi::KEY_TAB,
        CTRL_M => abi::KEY_ENTER,
        ESC => abi::KEY_ESCAPE,
        K_UP => abi::KEY_ARROW_UP,
        K_DOWN => abi::KEY_ARROW_DOWN,
        K_LEFT => abi::KEY_ARROW_LEFT,
        K_RIGHT => abi::KEY_ARROW_RIGHT,
        K_INS => abi::KEY_INSERT,
        K_DEL => abi::KEY_DELETE,
        K_HOME => abi::KEY_HOME,
        K_END => abi::KEY_END,
        K_PAGEUP => abi::KEY_PAGE_UP,
        K_PAGEDOWN => abi::KEY_PAGE_DOWN,
        K_K0 | K_KINS => abi::KEY_NUMPAD_0,
        K_K1 | K_KEND => abi::KEY_NUMPAD_1,
        K_K2 | K_KDOWN => abi::KEY_NUMPAD_2,
        K_K3 | K_KPAGEDOWN => abi::KEY_NUMPAD_3,
        K_K4 | K_KLEFT => abi::KEY_NUMPAD_4,
        K_K5 | K_KORIGIN => abi::KEY_NUMPAD_5,
        K_K6 | K_KRIGHT => abi::KEY_NUMPAD_6,
        K_K7 | K_KHOME => abi::KEY_NUMPAD_7,
        K_K8 | K_KUP => abi::KEY_NUMPAD_8,
        K_K9 | K_KPAGEUP => abi::KEY_NUMPAD_9,
        K_KDEL | K_KPOINT => abi::KEY_NUMPAD_DECIMAL,
        K_KENTER => abi::KEY_NUMPAD_ENTER,
        K_KPLUS => abi::KEY_NUMPAD_ADD,
        K_KMINUS => abi::KEY_NUMPAD_SUBTRACT,
        K_KMULTIPLY => abi::KEY_NUMPAD_MULTIPLY,
        K_KDIVIDE => abi::KEY_NUMPAD_DIVIDE,
        K_KCOMMA => abi::KEY_NUMPAD_COMMA,
        K_KEQUAL => abi::KEY_NUMPAD_EQUAL,
        K_F1 => abi::KEY_F1,
        K_F2 => abi::KEY_F2,
        K_F3 => abi::KEY_F3,
        K_F4 => abi::KEY_F4,
        K_F5 => abi::KEY_F5,
        K_F6 => abi::KEY_F6,
        K_F7 => abi::KEY_F7,
        K_F8 => abi::KEY_F8,
        K_F9 => abi::KEY_F9,
        K_F10 => abi::KEY_F10,
        K_F11 => abi::KEY_F11,
        K_F12 => abi::KEY_F12,
        K_F13 => abi::KEY_F13,
        K_F14 => abi::KEY_F14,
        K_F15 => abi::KEY_F15,
        K_F16 => abi::KEY_F16,
        K_F17 => abi::KEY_F17,
        K_F18 => abi::KEY_F18,
        K_F19 => abi::KEY_F19,
        K_F20 => abi::KEY_F20,
        K_F21 => abi::KEY_F21,
        K_F22 => abi::KEY_F22,
        K_F23 => abi::KEY_F23,
        K_F24 => abi::KEY_F24,
        K_F25 => abi::KEY_F25,
        _ => abi::KEY_UNIDENTIFIED,
    }
}

fn send_mouse_report(term_id: TermId, action: u32, button: u32, row: i32, col: i32, mods: u16) {
    let any_pressed =
        with_term(term_id, |t| t.mouse_buttons != 0) || action == abi::MOUSE_ACTION_PRESS;
    let bytes = with_ghostty_mut(term_id, |gt| {
        gt.encode_mouse(
            action,
            (button != abi::MOUSE_BUTTON_UNKNOWN).then_some(button),
            row.max(0) as u16,
            col.max(0) as u16,
            mods,
            any_pressed,
        )
        .expect("encode_mouse")
    });
    if !bytes.is_empty() {
        terminal_send(term_id, &bytes);
    }
}

fn mouse_action(term_id: TermId, button: u32, row: i32, col: i32, pressed: bool, mods: u16) {
    let held = with_term(term_id, held_mouse_button);
    send_mouse_report(term_id, abi::MOUSE_ACTION_MOTION, held, row, col, mods);

    if button == abi::MOUSE_BUTTON_UNKNOWN {
        return;
    }

    // Wheel buttons (4-7) are only pressed; other buttons are held until released.
    if !(abi::MOUSE_BUTTON_FOUR..=abi::MOUSE_BUTTON_SEVEN).contains(&button) {
        let changed = with_term_mut(term_id, |term| {
            let old = term.mouse_buttons;
            let mask = 1u32 << button;
            term.mouse_buttons = if pressed { old | mask } else { old & !mask };
            term.mouse_buttons != old
        });
        if !changed {
            return;
        }
    }

    let action = if pressed {
        abi::MOUSE_ACTION_PRESS
    } else {
        abi::MOUSE_ACTION_RELEASE
    };
    send_mouse_report(term_id, action, button, row, col, mods);
}

fn send_mouse_event(term_id: TermId, c: i32, modifiers: i32) -> bool {
    let mut row = input_state().mouse_row.get();
    let mut col = input_state().mouse_col.get();
    let mut grid = input_state().mouse_grid.get();
    let mut is_term_mouse_win = false;

    if let Some(mouse_win) = mouse_find_win_inner(&mut grid, &mut row, &mut col) {
        is_term_mouse_win = (*mouse_win).buf().terminal.get() == term_id;
        let tracking = with_ghostty(term_id, |gt| gt.mouse_tracking().expect("mouse_tracking"));
        let (suspended, closed) = with_term(term_id, |t| (t.suspended, t.closed));
        let offset: i32;
        if !suspended
            && !closed
            && tracking
            && is_term_mouse_win
            && row >= 0
            && (grid > 1 || row + mouse_win.w_winbar_height.get() < mouse_win.w_height.get())
            && {
                offset = win_col_off(&mouse_win);
                col >= offset
            }
            && (grid > 1 || col < mouse_win.w_width.get())
        {
            let (button, pressed) = match c {
                K_LEFTDRAG | K_LEFTMOUSE => (abi::MOUSE_BUTTON_LEFT, true),
                K_LEFTRELEASE => (abi::MOUSE_BUTTON_LEFT, false),
                K_MIDDLEDRAG | K_MIDDLEMOUSE => (abi::MOUSE_BUTTON_MIDDLE, true),
                K_MIDDLERELEASE => (abi::MOUSE_BUTTON_MIDDLE, false),
                K_RIGHTDRAG | K_RIGHTMOUSE => (abi::MOUSE_BUTTON_RIGHT, true),
                K_RIGHTRELEASE => (abi::MOUSE_BUTTON_RIGHT, false),
                K_X1DRAG | K_X1MOUSE => (abi::MOUSE_BUTTON_EIGHT, true),
                K_X1RELEASE => (abi::MOUSE_BUTTON_EIGHT, false),
                K_X2DRAG | K_X2MOUSE => (abi::MOUSE_BUTTON_NINE, true),
                K_X2RELEASE => (abi::MOUSE_BUTTON_NINE, false),
                K_MOUSEDOWN => (abi::MOUSE_BUTTON_FOUR, true),
                K_MOUSEUP => (abi::MOUSE_BUTTON_FIVE, true),
                K_MOUSERIGHT => (abi::MOUSE_BUTTON_SIX, true),
                K_MOUSELEFT => (abi::MOUSE_BUTTON_SEVEN, true),
                K_MOUSEMOVE => (abi::MOUSE_BUTTON_UNKNOWN, false),
                _ => return false,
            };

            let mods = convert_modifiers(modifiers);
            mouse_action(term_id, button, row, col - offset, pressed, mods);
            return false;
        }

        if c == K_MOUSEUP || c == K_MOUSEDOWN || c == K_MOUSELEFT || c == K_MOUSERIGHT {
            let save_curwin = curwin();
            set_curwin(&mouse_win);
            workspace_state().curbuf.set(curwin().w_buffer.get());

            let mut cap = Cmdarg::new();
            cap.cmdchar = c;
            cap.arg = match c {
                K_MOUSEUP => MSCR_UP,
                K_MOUSEDOWN => MSCR_DOWN,
                K_MOUSELEFT => MSCR_LEFT,
                K_MOUSERIGHT => MSCR_RIGHT,
                _ => unreachable!(),
            };

            do_mousescroll(&mut cap);

            curwin().w_redr_status.set(true);
            set_curwin(save_curwin);
            workspace_state().curbuf.set(curwin().w_buffer.get());
            redraw_later(Some(&mouse_win), UPD_NOT_VALID);
            with_term_mut(term_id, |term| invalidate_terminal(term_id, term, -1, -1));
            return mouse_win == curwin();
        }
    }

    if (c == K_LEFTRELEASE && is_term_mouse_win) || c == K_MOUSEMOVE {
        return false;
    }

    requeue_key(
        input_state().vgetc_char.get(),
        input_state().vgetc_mod_mask.get(),
        0,
        true,
    );
    true
}

/// Copies the text of `cells` into `textbuf` and returns its byte length.
/// Trims trailing blank cells unless they are styled.
fn fetch_row_cells(cells: &mut RenderRowCells<'_>, end_col: i32, textbuf: &mut [u8]) -> usize {
    let mut col = 0i32;
    let mut pos = 0usize;
    let mut line_len = 0usize;
    let limit = textbuf.len().saturating_sub(MAX_SCHAR_SIZE);

    while col < end_col && pos < limit && cells.next_cell() {
        let cell = cells.raw_cell().expect("raw_cell");
        let wide = cell.wide().expect("cell.wide");
        if wide != abi::CELL_WIDE_SPACER_TAIL {
            let len = cell_text(cells, &mut textbuf[pos..]);
            if len > 0 {
                pos += len;
                line_len = pos;
            } else {
                textbuf[pos] = b' ';
                pos += 1;
                if cells.has_styling().expect("has_styling") {
                    line_len = pos;
                }
            }
        }
        col += 1;
    }

    line_len
}

/// Mirrors Ghostty scrollback rows `[row, end)` into `buf`.
fn mirror_scrollback_rows(
    term_id: TermId,
    buf: &FileBuf,
    mut row: usize,
    end: usize,
    insert: bool,
) {
    let (width, height) = with_term(term_id, |t| (t.width, t.height.max(1) as usize));
    let mut textbuf = [0u8; TEXTBUF_SIZE];
    let mut chunk_lines = Vec::with_capacity(height);

    while row < end {
        let chunk_end = (row + height).min(end);
        let chunk_count = (chunk_end - row) as u16;
        chunk_lines.clear();

        with_ghostty_mut(term_id, |gt| {
            gt.scroll_viewport_row(row).expect("scroll_viewport_row");
            gt.refresh_render_state_only(false)
                .expect("refresh_render_state_only");
            gt.for_each_render_row(0, chunk_count, |_, wrap, cells| {
                if let Some(cells) = cells {
                    let len = fetch_row_cells(cells, width, &mut textbuf);
                    chunk_lines.push((textbuf[..len].to_vec(), wrap));
                }
            })
            .expect("for_each_render_row");
        });

        let fetched = chunk_lines.len();
        for (line, wrap) in &chunk_lines {
            let linenr = row as Linenr + 1;
            if insert {
                with_term_mut(term_id, |t| t.row_wraps.insert(row, *wrap));
                ml_append_buf(buf, row as Linenr, line, 0, false);
                appended_lines_buf(buf, row as Linenr, 1);
            } else if linenr <= buf.b_ml.ml_line_count.get() {
                with_term_mut(term_id, |t| t.row_wraps.set(row, *wrap));
                ml_replace_buf(buf, linenr, line, true, false);
            } else {
                let count = buf.b_ml.ml_line_count.get();
                with_term_mut(term_id, |t| t.row_wraps.set(count as usize, *wrap));
                ml_append_buf(buf, count, line, 0, false);
                appended_lines_buf(buf, buf.b_ml.ml_line_count.get(), 1);
            }
            row += 1;
        }
        if fetched < chunk_count as usize {
            break;
        }
    }

    with_ghostty_mut(term_id, |gt| {
        gt.scroll_viewport_bottom().expect("scroll_viewport_bottom");
        gt.refresh_render_state_only(true)
            .expect("refresh_render_state_only");
    });
}

fn invalidate_terminal(term_id: TermId, term: &mut Terminal, start_row: i32, end_row: i32) {
    if start_row != -1 && end_row != -1 {
        term.invalid_start = term.invalid_start.min(start_row);
        term.invalid_end = term.invalid_end.max(end_row);
    }

    // During synchronized output (mode 2026), accumulate damage but defer
    // the actual refresh until the synchronized update ends. A resize ends it.
    if term.synchronized_output && !term.pending.resize {
        return;
    }

    invalidate_terminal_add(term_id);
    if !REFRESH_PENDING.get() {
        REFRESH_TIMER.with(|timer| {
            time_watcher_start(timer, REFRESH_DELAY, 0);
        });
        REFRESH_PENDING.set(true);
    }
}

fn update_render_state(term_id: TermId) {
    let (update, fallback_cursor) = with_ghostty_mut(term_id, |gt| {
        let update = gt.update_render_state().expect("update_render_state");
        let fallback = if update.cursor.viewport_has_value {
            None
        } else {
            Some(gt.cursor_pos().expect("cursor_pos"))
        };
        (update, fallback)
    });

    with_term_mut(term_id, |term| {
        if update.cursor.viewport_has_value {
            term.cursor.col = i32::from(update.cursor.viewport_x);
            term.cursor.row = i32::from(update.cursor.viewport_y);
        } else if let Some((row, col)) = fallback_cursor {
            term.cursor.row = i32::from(row);
            term.cursor.col = i32::from(col);
        }
        if term.cursor.blink != update.cursor.blinking
            || term.cursor.shape != update.cursor.visual_style
        {
            term.pending.cursor = true;
        }
        term.cursor.visible = update.cursor.visible;
        term.cursor.blink = update.cursor.blinking;
        term.cursor.shape = update.cursor.visual_style;
        term.in_altscreen = update.in_altscreen;

        if let Some(dirty) = update.dirty_rows {
            term.invalid_start = term.invalid_start.min(i32::from(dirty.start));
            term.invalid_end = term.invalid_end.max(i32::from(dirty.end));
        }
        term.pending_image_placements_generation = update.image_placements_generation;
    });
}

fn configure_kitty_graphics(gt: &mut GhosttyTerminal, enabled: bool) -> bool {
    if enabled {
        let ok = gt
            .set_kitty_image_storage_limit(DEFAULT_KITTY_IMAGE_STORAGE_LIMIT)
            .unwrap_or(false);
        if ok {
            #[cfg(unix)]
            {
                use std::os::unix::ffi::OsStrExt as _;
                let tmp_dir = std::env::temp_dir();
                let _ =
                    gt.set_kitty_image_mediums(false, Some(tmp_dir.as_os_str().as_bytes()), true);
            }
            #[cfg(not(unix))]
            {
                let _ = gt.set_kitty_image_mediums(false, None, true);
            }
        }
        ok
    } else {
        let _ = gt.set_kitty_image_mediums(false, None, false);
        let _ = gt.set_kitty_image_storage_limit(0);
        false
    }
}

pub fn kitty_contains_delete_all_apc(bytes: &[u8]) -> bool {
    kitty_graphics::contains_delete_all_apc(bytes)
}

pub fn terminal_reupload_all_kitty_images() {
    let buf_terms: Vec<(ObjHandle, TermId)> = for_all_buffers_ptr()
        .filter_map(|buf| buf.terminal.get().opt().map(|t| (buf.b_fnum.get(), t)))
        .collect();
    for (buf_handle, term_id) in buf_terms {
        let Some(buf) = handle_get_buffer_opt(buf_handle) else {
            continue;
        };
        let active = with_term_mut(term_id, |term| {
            if term.closed || !term.kitty_graphics.enabled {
                return false;
            }
            term.kitty_graphics.invalidate_uploads();
            true
        });
        if active {
            sync_terminal_images_mode(term_id, &buf, kitty_graphics::SyncMode::ForceReupload);
        }
    }
}

fn sync_terminal_images_mode(term_id: TermId, buf: &FileBuf, mode: kitty_graphics::SyncMode) {
    let use_temp_file = crate::ui::ui_kitty_temp_file_allowed();
    let (apc_bytes, grid_changed) = with_ghostty(term_id, |gt| {
        with_term_mut(term_id, |term| {
            let placements_gen = term.pending_image_placements_generation;
            let scrollback_rows = term.scrollback_rows;
            term.kitty_graphics
                .sync(gt, placements_gen, scrollback_rows, use_temp_file, mode)
        })
    });
    if !apc_bytes.is_empty() {
        crate::ui::ui_call_kitty_send(NvimString::from_bytes(&apc_bytes));
    }
    if grid_changed {
        redraw_buf_later(buf, UPD_NOT_VALID);
    }
}

fn kitty_anim_now_ms() -> u64 {
    crate::os::time::os_hrtime() / 1_000_000
}

fn buf_visible_in_curtab(buf_handle: ObjHandle) -> bool {
    let tp = crate::globals::curtab();
    for wp in for_all_windows_in_tab_ptr(&tp) {
        if !is_ctx_win(&wp) && !wp.w_buffer.get().is_null() && wp.buf().b_fnum.get() == buf_handle {
            return true;
        }
    }
    false
}

fn stop_kitty_anim_timer() {
    KITTY_ANIM_TIMER.with(time_watcher_stop);
    KITTY_ANIM_TIMER_DUE_MS.set(None);
}

fn reschedule_kitty_anim_timer_at(due_ms: Option<u64>, now_ms: u64) {
    match due_ms {
        None => stop_kitty_anim_timer(),
        Some(target_ms) => {
            let delay = target_ms.saturating_sub(now_ms).max(1);
            KITTY_ANIM_TIMER.with(|timer| time_watcher_start(timer, delay, 0));
            KITTY_ANIM_TIMER_DUE_MS.set(Some(target_ms));
        }
    }
}

fn maybe_advance_kitty_anim_timer(target_ms: u64, now_ms: u64) {
    if KITTY_ANIM_TIMER_DUE_MS
        .get()
        .is_none_or(|cur| target_ms < cur)
    {
        reschedule_kitty_anim_timer_at(Some(target_ms), now_ms);
    }
}

fn schedule_kitty_anim_immediate() {
    if KITTY_ANIM_TIMER_DUE_MS.get().is_none_or(|cur| cur > 0) {
        KITTY_ANIM_TIMER.with(|timer| time_watcher_start(timer, 1, 0));
        KITTY_ANIM_TIMER_DUE_MS.set(Some(0));
    }
}

fn tick_terminal_animation(term_id: TermId, buf: &FileBuf, now_ms: u64) -> Option<u64> {
    let (enabled, destroy, sync_out, was_playing) = with_term_mut(term_id, |term| {
        if !term.kitty_graphics.enabled || term.destroy {
            return (false, term.destroy, false, false);
        }
        if term.synchronized_output {
            term.kitty_graphics.anim_check_needed = true;
            return (true, false, true, term.kitty_graphics.has_playing_animation);
        }
        term.kitty_graphics.anim_check_needed = false;
        (
            true,
            false,
            false,
            term.kitty_graphics.has_playing_animation,
        )
    });
    if !enabled || destroy || sync_out {
        return None;
    }

    let next_ms = with_ghostty_mut(term_id, |gt| {
        gt.tick_kitty_animations(now_ms).unwrap_or(None)
    });
    with_term_mut(term_id, |term| {
        term.kitty_graphics.has_playing_animation = next_ms.is_some();
        term.kitty_graphics.next_anim_ms = next_ms;
    });
    if next_ms.is_some() || was_playing {
        update_render_state(term_id);
        sync_terminal_images_mode(term_id, buf, kitty_graphics::SyncMode::CheckFrames);
    }
    next_ms
}

fn check_terminal_animation_after_refresh(term_id: TermId, buf: &FileBuf) {
    let should_check = with_term(term_id, |term| {
        term.kitty_graphics.enabled
            && !term.destroy
            && (term.kitty_graphics.has_active() || term.kitty_graphics.has_playing_animation)
    });
    if !should_check {
        return;
    }
    if buf_visible_in_curtab(buf.b_fnum.get()) {
        let now = kitty_anim_now_ms();
        if let Some(next_ms) = tick_terminal_animation(term_id, buf, now) {
            maybe_advance_kitty_anim_timer(next_ms, now);
        }
    } else {
        with_term_mut(term_id, |t| {
            t.kitty_graphics.anim_check_needed = true;
            t.kitty_graphics.next_anim_ms = None;
        });
    }
}

pub(crate) fn kitty_anim_timer_cb() {
    KITTY_ANIM_TIMER_DUE_MS.set(None);
    if exc_state().exiting.get()
        || !crate::ui::ui_kitty_graphics_capable()
        || crate::autocmd::is_vim_suspended()
    {
        stop_kitty_anim_timer();
        return;
    }

    let mut visible: Vec<(ObjHandle, TermId)> = Vec::new();
    let tp = crate::globals::curtab();
    for wp in for_all_windows_in_tab_ptr(&tp) {
        if !is_ctx_win(&wp) && !wp.w_buffer.get().is_null() {
            let buf = wp.buf();
            if let Some(term_id) = buf.terminal.get().opt()
                && !visible.iter().any(|&(_, id)| id == term_id)
            {
                visible.push((buf.b_fnum.get(), term_id));
            }
        }
    }

    TERMINALS.with(|terms| {
        for (i, slot) in terms.borrow_mut().iter_mut().enumerate() {
            let Some(term) = slot.as_mut() else {
                continue;
            };
            let term_id = TermId((i + 1) as u32);
            if term.kitty_graphics.has_playing_animation
                && !visible.iter().any(|&(_, id)| id == term_id)
            {
                term.kitty_graphics.anim_check_needed = true;
                term.kitty_graphics.next_anim_ms = None;
            }
        }
    });

    let now = kitty_anim_now_ms();
    let mut earliest_next: Option<u64> = None;

    for (buf_handle, term_id) in visible {
        let Some(buf) = handle_get_buffer_opt(buf_handle) else {
            continue;
        };
        let (should_tick, existing_due) = with_term(term_id, |term| {
            if !term.kitty_graphics.enabled
                || term.destroy
                || term.buf_handle == 0
                || (!term.kitty_graphics.has_playing_animation
                    && !term.kitty_graphics.anim_check_needed
                    && !term.kitty_graphics.has_active())
            {
                return (false, None);
            }
            if !term.kitty_graphics.anim_check_needed
                && let Some(due) = term.kitty_graphics.next_anim_ms
                && due > now
            {
                return (false, Some(due));
            }
            (true, None)
        });
        let due_opt = if should_tick {
            tick_terminal_animation(term_id, &buf, now)
        } else {
            existing_due
        };
        if let Some(due) = due_opt {
            earliest_next = Some(earliest_next.map_or(due, |cur| cur.min(due)));
        }
    }

    reschedule_kitty_anim_timer_at(earliest_next, now);
}

pub fn terminal_has_kitty_images(term_id: TermId) -> bool {
    if term_id.is_null() || !crate::ui::ui_kitty_graphics_capable() {
        return false;
    }
    with_term(term_id, |term| term.kitty_graphics.has_active())
}

/// Overlay Kitty Unicode placeholder glyphs and 24-bit foreground image IDs onto `linebuf`
/// without mutating the underlying terminal buffer text.
pub fn terminal_overlay_kitty_placeholders(
    term_id: TermId,
    lnum: Linenr,
    startcol: i32,
    endcol: i32,
) {
    if !crate::ui::ui_kitty_graphics_capable() {
        return;
    }
    let screen_row = lnum - 1;
    let (matching, check_needed) = with_term(term_id, |term| {
        if !term.kitty_graphics.enabled || screen_row < 0 {
            return (Vec::new(), false);
        }
        let matching = term
            .kitty_graphics
            .active
            .iter()
            .copied()
            .filter(|p| {
                p.screen_row <= screen_row && screen_row < p.screen_row + p.grid_rows as i32
            })
            .collect();
        (matching, term.kitty_graphics.anim_check_needed)
    });
    if check_needed {
        with_term_mut(term_id, |term| {
            term.kitty_graphics.anim_check_needed = false;
        });
        schedule_kitty_anim_immediate();
    }
    if matching.is_empty() {
        return;
    }

    let start = startcol.max(0) as usize;
    let mut updates: Vec<(usize, u32, i32, bool, bool)> = Vec::new();
    screen_state().with_linebuf(|lb| {
        let end = (endcol.max(0) as usize)
            .min(lb.chars.len())
            .min(lb.vcols.len())
            .min(lb.attrs.len());
        for p in &matching {
            let rel_row = p.src_row as usize + (screen_row - p.screen_row) as usize;
            let p_end_col = p.col + p.grid_cols as i32;
            for off in start..end {
                let vcol = lb.vcols[off];
                if vcol < 0 || vcol < p.col || vcol >= p_end_col {
                    continue;
                }
                let rel_col = p.src_col as usize + (vcol - p.col) as usize;
                let Some(sc) =
                    kitty_graphics::encode_placeholder_schar(rel_row, rel_col, p.host_image_id)
                else {
                    continue;
                };
                let clear_prev = lb.chars[off] == 0 && off > start && lb.vcols[off - 1] < p.col;
                let clear_next = off + 1 < end && lb.chars[off + 1] == 0 && vcol + 1 >= p_end_col;
                updates.push((off, sc, p.host_image_id as i32, clear_prev, clear_next));
            }
        }
    });
    if updates.is_empty() {
        return;
    }

    // Compute highlight IDs outside `screen_state().with_linebuf_mut(...)` because
    // `hl_get_term_attr` may emit `hl_attr_define`.
    let mut resolved: Vec<(usize, u32, i32, bool, bool)> = Vec::with_capacity(updates.len());
    for (off, sc, host_id_raw, clear_prev, clear_next) in updates {
        let orig_attr = screen_state().with_linebuf(|lb| lb.attrs[off]);
        let orig = syn_attr2entry(orig_attr);
        let mut attrs = HlAttrs {
            rgb_ae_attr: orig.rgb_ae_attr & HL_BG_INDEXED,
            cterm_ae_attr: 0,
            rgb_fg_color: host_id_raw & 0x00FF_FFFF,
            rgb_bg_color: orig.rgb_bg_color,
            rgb_sp_color: -1,
            cterm_fg_color: 0,
            cterm_bg_color: orig.cterm_bg_color,
            hl_blend: -1,
            url: -1,
            font: -1,
        };
        let attr_id = hl_get_term_attr(&mut attrs);
        resolved.push((off, sc, attr_id, clear_prev, clear_next));
    }

    let space = crate::grid::schar_from_ascii(b' ');
    screen_state().with_linebuf_mut(|lb| {
        for (off, sc, attr_id, clear_prev, clear_next) in resolved {
            if clear_prev {
                lb.chars[off - 1] = space;
            }
            if clear_next {
                lb.chars[off + 1] = space;
            }
            lb.chars[off] = sc;
            lb.attrs[off] = attr_id;
        }
    });
}

fn flush_refresh(term_id: TermId) {
    let was_invalidated = INVALIDATED_TERMINALS.with(|cell| {
        let mut list = cell.borrow_mut();
        if let Some(pos) = list.iter().position(|&t| t == term_id) {
            list.swap_remove(pos);
            true
        } else {
            false
        }
    });
    if was_invalidated {
        block_autocmds();
        refresh_terminal(term_id);
        unblock_autocmds();
    }
}

pub fn terminal_check_refresh() {
    multiqueue_process_events(refresh_timer_events());
}

fn refresh_terminal(term_id: TermId) {
    let buf_handle = with_term(term_id, |t| t.buf_handle);
    let Some(buf) = handle_get_buffer_opt(buf_handle) else {
        return;
    };
    let ml_before = buf.b_ml.ml_line_count.get();
    let history_before = with_term(term_id, |term| term.scrollback_rows);

    let mut anchors = Vec::new();
    let resized = refresh_size(term_id, &buf, &mut anchors);
    update_render_state(term_id);

    let (in_altscreen, sync_redraw, held, mut reading) = with_term_mut(term_id, |term| {
        let sr = std::mem::take(&mut term.sync_scrollback_redraw);
        (
            term.in_altscreen,
            sr,
            term.synchronized_output,
            term.reading_views.take(),
        )
    });
    let dropped = count_dropped_rows(term_id);
    let window_resized = reading
        .as_ref()
        .is_some_and(view::ReadingViews::pending_resize);
    if in_altscreen {
        if let Some(reading) = &mut reading {
            reading.retain_resized();
        }
    } else if !held && !sync_redraw && !resized && !window_resized && dropped > 0 {
        // An ordinary ED 3 must retain its existing deletion semantics.
        reading = None;
    }
    if !in_altscreen {
        if (resized || ((sync_redraw || held) && dropped > 0))
            && let Some(reading) = &mut reading
        {
            reading.capture_new(term_id, &buf, resized);
        } else if reading.is_none() && (resized || ((sync_redraw || held) && dropped > 0)) {
            reading = Some(view::ReadingViews::capture(term_id, &buf, resized));
        }
    }

    if let Some(reading) = &mut reading {
        if !with_term(term_id, |term| term.pending.resize) {
            reading.resize_applied();
        }
        reading.save_resize_topline();
    }
    refresh_scrollback(term_id, &buf, resized, &mut reading);
    sync_terminal_images_mode(term_id, &buf, kitty_graphics::SyncMode::Normal);
    check_terminal_animation_after_refresh(term_id, &buf);
    let history_after = with_term(term_id, |term| term.scrollback_rows);
    let history_changed = !resized && (dropped > 0 || history_after != history_before);
    if let Some(reading) = &mut reading {
        if !held && !sync_redraw && !resized && dropped == 0 && history_changed {
            reading.release_for_plain_output();
        }
        reading.resize_redraw(history_changed, false);
    }
    let protect = reading
        .as_ref()
        .is_some_and(view::ReadingViews::pending_resize)
        || (!in_altscreen && (resized || held || sync_redraw));
    refresh_screen(term_id, &buf);

    // OSC/TermRequest callbacks may force a buffer refresh while mode 2026
    // is still held. Preserve the bounded snapshot through those partial
    // frames instead of consuming it when the target has not been replayed.
    if held || !protect {
        if let Some(reading) = &mut reading {
            reading.unmoved(term_id, &buf);
        }
    } else {
        reading = reading.map(|views| views.resolve(term_id, &buf, &anchors, !sync_redraw));
    }
    let ml_added = buf.b_ml.ml_line_count.get() - ml_before;
    adjust_topline_cursor(term_id, &buf, ml_added, reading.as_ref());
    if protect && let Some(reading) = &mut reading {
        reading.restore(&buf);
    }
    let was_resizing = reading
        .as_ref()
        .is_some_and(view::ReadingViews::pending_resize);
    if let Some(reading) = &mut reading {
        // ED3 and even a completed empty mode-2026 frame may precede the
        // actual history replay. Keep the original row through those frames;
        // completion requires rebuilt history, not merely a preceding 2026l.
        reading.resize_redraw(
            false,
            !held && history_after > 0 && (sync_redraw || history_changed),
        );
    }
    let pending_resize = reading
        .as_ref()
        .is_some_and(view::ReadingViews::pending_resize);
    if was_resizing && !pending_resize {
        // Do not leave numeric-reader policy active for later independent
        // output or ED3. They must take the ordinary terminal paths again.
        reading = None;
    }
    if pending_resize || held || (!sync_redraw && (resized || dropped == 0)) {
        with_term_mut(term_id, |term| {
            if term
                .reading_views
                .as_ref()
                .and_then(view::ReadingViews::resize_generation)
                .is_none_or(|generation| {
                    reading
                        .as_ref()
                        .and_then(view::ReadingViews::resize_generation)
                        .is_some_and(|saved| saved >= generation)
                })
            {
                term.reading_views = reading;
            }
        });
    }

    if resized {
        for tp in for_all_tabpages_ptr() {
            for wp in for_all_windows_in_tab_ptr(&tp) {
                if !wp.w_buffer.get().is_null()
                    && (*wp).buf().b_fnum.get() == buf_handle
                    && wp.w_leftcol.get() != 0
                {
                    wp.w_leftcol.set(0);
                    curs_columns(&wp, true);
                }
            }
        }
    }

    let pending_events = with_term(term_id, |t| t.pending_events());
    multiqueue_move_events(main_loop_events(), pending_events);
}

fn refresh_cursor(term_id: TermId, cursor_visible: &mut bool) {
    if !is_focused(term_id) {
        return;
    }
    let (vis, pending_cursor, blink, shape) = with_term_mut(term_id, |term| {
        let p = term.pending.cursor;
        term.pending.cursor = false;
        (term.cursor.visible, p, term.cursor.blink, term.cursor.shape)
    });
    if vis != *cursor_visible {
        *cursor_visible = vis;
        if *cursor_visible {
            ui_busy_stop();
        } else {
            ui_busy_start();
        }
    }

    if !pending_cursor {
        return;
    }

    shape_table_with_mut(|tbl| {
        if blink {
            tbl[SHAPE_IDX_TERM].blinkon = 500;
            tbl[SHAPE_IDX_TERM].blinkoff = 500;
        } else {
            tbl[SHAPE_IDX_TERM].blinkon = 0;
            tbl[SHAPE_IDX_TERM].blinkoff = 0;
        }

        match shape {
            abi::CURSOR_STYLE_BLOCK | abi::CURSOR_STYLE_BLOCK_HOLLOW => {
                tbl[SHAPE_IDX_TERM].shape = CursorShape::ShapeBlock;
            }
            abi::CURSOR_STYLE_UNDERLINE => {
                tbl[SHAPE_IDX_TERM].shape = CursorShape::ShapeHor;
                tbl[SHAPE_IDX_TERM].percentage = 20;
            }
            abi::CURSOR_STYLE_BAR => {
                tbl[SHAPE_IDX_TERM].shape = CursorShape::ShapeVer;
                tbl[SHAPE_IDX_TERM].percentage = 25;
            }
            _ => unreachable!("invalid GhosttyCursorStyle"),
        }
    });

    ui_mode_info_set();
}

pub(crate) fn refresh_timer_cb() {
    REFRESH_PENDING.set(false);
    if exc_state().exiting.get() {
        return;
    }

    block_autocmds();
    let to_refresh = INVALIDATED_TERMINALS.with(|cell| std::mem::take(&mut *cell.borrow_mut()));

    for term_id in to_refresh {
        if with_term(term_id, |t| !t.synchronized_output || t.pending.resize) {
            refresh_terminal(term_id);
        }
    }

    unblock_autocmds();
}

fn refresh_size(term_id: TermId, buf: &FileBuf, anchors: &mut Vec<TerminalViewAnchor>) -> bool {
    let focused = is_focused(term_id);
    let (cell_w, cell_h) = crate::ui::ui_cell_pixel_size();
    let target = with_term_mut(term_id, |term| {
        let reading_resize = !focused
            && term.synchronized_output
            && term
                .reading_views
                .as_ref()
                .is_some_and(view::ReadingViews::pending_resize);
        if !term.pending.resize || term.closed || reading_resize {
            // Native reflow ends Ghostty's render hold. Let the old held frame
            // finish before applying a newer resize, so that frame cannot
            // consume the new generation's numeric reader snapshot.
            return None;
        }
        term.pending.resize = false;
        let width = term.pending.width;
        let height = term.pending.height;
        if i32::from(width) == term.width
            && i32::from(height) == term.height
            && cell_w == term.cell_width_px
            && cell_h == term.cell_height_px
        {
            return None;
        }
        Some((width, height))
    });
    let Some((width, height)) = target else {
        return false;
    };

    anchor_window_views(term_id, buf, anchors);

    with_ghostty_mut(term_id, |gt| {
        // Reflow changes the "size" of each row; don't prune until the new size is in place.
        gt.set_scrollback_max_bytes(usize::MAX)
            .expect("set_scrollback_max_bytes");
        gt.resize(width, height, cell_w, cell_h)
            .expect("ghostty resize");
    });
    // Flush any DEC 2048 in-band resize report generated synchronously by `gt.resize()`.
    drain_ghostty_events(term_id);

    let chan = with_term_mut(term_id, |term| {
        term.width = i32::from(width);
        term.height = i32::from(height);
        term.cell_width_px = cell_w;
        term.cell_height_px = cell_h;
        term.invalid_start = 0;
        term.invalid_end = term.height;
        term.channel()
    });
    set_scrollback_limit(term_id, buf.b_p_scbk.get() as usize, true);
    channel_term_resize_with_cell_px(width, height, cell_w, cell_h, &chan);
    true
}

/// Propagates attached UI cell pixel geometry and Kitty graphics capability to open terminals.
pub fn terminal_on_ui_graphics_change(reupload: bool) {
    let (cell_w, cell_h) = crate::ui::ui_cell_pixel_size();
    let want_enabled = crate::ui::ui_kitty_graphics_capable();
    if !want_enabled {
        stop_kitty_anim_timer();
    }
    let buf_terms: Vec<(ObjHandle, TermId)> = for_all_buffers_ptr()
        .filter_map(|buf| buf.terminal.get().opt().map(|t| (buf.b_fnum.get(), t)))
        .collect();
    for (buf_handle, term_id) in buf_terms {
        let Some(buf) = handle_get_buffer_opt(buf_handle) else {
            continue;
        };
        let state = with_term(term_id, |term| {
            if term.closed {
                return None;
            }
            Some((
                term.width.max(1) as u16,
                term.height.max(1) as u16,
                term.cell_width_px != cell_w || term.cell_height_px != cell_h,
                term.kitty_graphics.enabled,
                term.channel(),
            ))
        });
        let Some((width, height, px_changed, was_enabled, chan)) = state else {
            continue;
        };
        if px_changed {
            with_ghostty_mut(term_id, |gt| {
                gt.resize(width, height, cell_w, cell_h)
                    .expect("ghostty cell pixel resize");
            });
            drain_ghostty_events(term_id);
            with_term_mut(term_id, |term| {
                term.cell_width_px = cell_w;
                term.cell_height_px = cell_h;
            });
            channel_term_resize_with_cell_px(width, height, cell_w, cell_h, &chan);
        }

        if want_enabled && !was_enabled {
            let enabled = with_ghostty_mut(term_id, |gt| configure_kitty_graphics(gt, true));
            if enabled {
                with_term_mut(term_id, |term| {
                    term.kitty_graphics.enabled = true;
                    term.kitty_graphics.invalidate_uploads();
                });
                update_render_state(term_id);
                sync_terminal_images_mode(term_id, &buf, kitty_graphics::SyncMode::ForceReupload);
                check_terminal_animation_after_refresh(term_id, &buf);
            }
        } else if !want_enabled && was_enabled {
            if crate::autocmd::is_vim_suspended() {
                with_term_mut(term_id, |term| {
                    term.kitty_graphics.invalidate_uploads();
                    term.kitty_graphics.anim_check_needed =
                        term.kitty_graphics.has_playing_animation
                            || term.kitty_graphics.has_active();
                    term.kitty_graphics.next_anim_ms = None;
                });
            } else {
                let delete_bytes = with_term_mut(term_id, |term| {
                    term.kitty_graphics.enabled = false;
                    term.kitty_graphics.clear_all()
                });
                if !delete_bytes.is_empty() {
                    crate::ui::ui_call_kitty_send(NvimString::from_bytes(&delete_bytes));
                }
                with_ghostty_mut(term_id, |gt| {
                    let _ = configure_kitty_graphics(gt, false);
                });
                redraw_buf_later(&buf, UPD_NOT_VALID);
            }
        } else if want_enabled && was_enabled && reupload {
            with_term_mut(term_id, |term| term.kitty_graphics.invalidate_uploads());
            sync_terminal_images_mode(term_id, &buf, kitty_graphics::SyncMode::ForceReupload);
            check_terminal_animation_after_refresh(term_id, &buf);
        }
    }
}

/// Sets Ghostty's scrollback byte limit to fit `lines` rows of history plus the screen,
/// at the widest possible window width (`'columns'`, minimum 80).
fn set_scrollback_limit(term_id: TermId, lines: usize, keep_history: bool) {
    let lines = lines.min(SB_MAX as usize);
    let height = with_term(term_id, |t| t.height);
    with_ghostty_mut(term_id, |gt| {
        let mem = gt.memory_usage().expect("memory_usage");
        debug_assert!(mem.primary_pages > 0);
        let page_bytes = mem.primary_resident_bytes / mem.primary_pages.max(1);
        let cols = u64::from(screen_state().columns_global.get().max(80) as u32);
        let row_bytes = (8 + 8 * cols) * 9 / 8;
        let mut max_bytes = (lines as u64 + height.max(0) as u64) * row_bytes + 2 * page_bytes;
        if keep_history {
            max_bytes = max_bytes.max(mem.primary_resident_bytes);
        }
        gt.set_scrollback_max_bytes(max_bytes.min(usize::MAX as u64) as usize)
            .expect("set_scrollback_max_bytes");
    });
}

pub fn on_scrollback_option_changed(term_id: TermId, limit: usize, force_refresh: bool) {
    set_scrollback_limit(term_id, limit, false);
    if force_refresh {
        refresh_terminal(term_id);
    }
}

fn delete_scrollback_lines(
    term_id: TermId,
    buf: &FileBuf,
    count: usize,
    reading: &mut Option<view::ReadingViews>,
) {
    let max_delete = (buf.b_ml.ml_line_count.get() - 1).max(0) as usize;
    let count = count.min(max_delete);
    if count == 0 {
        return;
    }
    if let Some(reading) = reading {
        reading.deleted(count as i32);
    }
    with_term_mut(term_id, |t| t.row_wraps.delete(count));
    mark_adjust_buf(
        buf,
        1,
        count as Linenr,
        MAXLNUM,
        -(count as Linenr),
        true,
        K_MARK_ADJUST_TERM,
        K_EXTMARK_UNDO,
    );
    for _ in 0..count {
        ml_delete_buf(buf, 1, false);
    }
    deleted_lines_buf(buf, 1, count as Linenr);
}

fn refresh_scrollback(
    term_id: TermId,
    buf: &FileBuf,
    resized: bool,
    reading: &mut Option<view::ReadingViews>,
) {
    let chan = with_term(term_id, |t| t.channel());
    channel_term_read_pause(true, &chan);

    let (in_altscreen, height, prev_scrollback_rows) =
        with_term(term_id, |t| (t.in_altscreen, t.height, t.scrollback_rows));

    if in_altscreen {
        let mut target_line_count = (prev_scrollback_rows + height as usize) as Linenr;
        for tp in for_all_tabpages_ptr() {
            for wp in for_all_windows_in_tab_ptr(&tp) {
                if !is_ctx_win(&wp) && wp.w_buffer.get() == buf {
                    target_line_count = target_line_count.max(
                        (prev_scrollback_rows + wp.w_view_height.get().max(0) as usize) as Linenr,
                    );
                }
            }
        }
        while buf.b_ml.ml_line_count.get() > target_line_count && buf.b_ml.ml_line_count.get() > 1 {
            let last = buf.b_ml.ml_line_count.get();
            with_term_mut(term_id, |t| t.row_wraps.truncate((last - 1) as usize));
            ml_delete_buf(buf, last, false);
            deleted_lines_buf(buf, buf.b_ml.ml_line_count.get(), 1);
        }
        while buf.b_ml.ml_line_count.get() < target_line_count {
            let last = buf.b_ml.ml_line_count.get();
            with_term_mut(term_id, |t| t.row_wraps.set(last as usize, false));
            ml_append_buf(buf, last, b"", 0, false);
            appended_lines_buf(buf, buf.b_ml.ml_line_count.get(), 1);
        }
        channel_term_read_pause(false, &chan);
        return;
    }

    let scrollback_rows = get_history_rows(term_id);
    let mut old_scrollback_rows = prev_scrollback_rows;
    with_term_mut(term_id, |t| t.scrollback_rows = scrollback_rows);

    if !resized {
        let dropped = count_dropped_rows(term_id);
        delete_scrollback_lines(term_id, buf, dropped, reading);
        old_scrollback_rows -= dropped.min(old_scrollback_rows);

        if old_scrollback_rows < scrollback_rows {
            mirror_scrollback_rows(term_id, buf, old_scrollback_rows, scrollback_rows, true);
        } else {
            delete_scrollback_lines(term_id, buf, old_scrollback_rows - scrollback_rows, reading);
        }
    }

    let target_line_count = (scrollback_rows + height as usize) as Linenr;
    while buf.b_ml.ml_line_count.get() < target_line_count {
        let last = buf.b_ml.ml_line_count.get();
        with_term_mut(term_id, |t| t.row_wraps.set(last as usize, false));
        ml_append_buf(buf, last, b"", 0, false);
        appended_lines_buf(buf, buf.b_ml.ml_line_count.get(), 1);
    }
    if resized && scrollback_rows >= old_scrollback_rows {
        while buf.b_ml.ml_line_count.get() > target_line_count {
            let last = buf.b_ml.ml_line_count.get();
            with_term_mut(term_id, |t| t.row_wraps.truncate((last - 1) as usize));
            ml_delete_buf(buf, last, false);
            deleted_lines_buf(buf, buf.b_ml.ml_line_count.get(), 1);
        }
    } else if buf.b_ml.ml_line_count.get() > target_line_count {
        delete_scrollback_lines(
            term_id,
            buf,
            (buf.b_ml.ml_line_count.get() - target_line_count) as usize,
            reading,
        );
    }

    if resized {
        mirror_scrollback_rows(term_id, buf, 0, scrollback_rows, false);
        if scrollback_rows > 0 {
            changed_lines(buf, 1, 0, scrollback_rows as Linenr + 1, 0, true);
        }
    }

    set_scrollback_anchors(term_id);
    channel_term_read_pause(false, &chan);
}

fn set_scrollback_anchors(term_id: TermId) {
    let cursor_row = with_term(term_id, |t| t.cursor.row.max(0) as u32);
    with_ghostty(term_id, |gt| {
        with_term_mut(term_id, |term| {
            for (i, anchor) in term.scrollback_anchors.iter_mut().enumerate() {
                let point = Point::active(0, if i == 0 { 0 } else { cursor_row });
                anchor.ref_.set(gt, point).expect("tracked_grid_ref_set");
                let coord = anchor
                    .ref_
                    .point(abi::POINT_TAG_SCREEN)
                    .expect("tracked_grid_ref_point")
                    .expect("anchor screen point");
                anchor.row = coord.y as usize;
            }
        });
    });
}

fn count_dropped_rows(term_id: TermId) -> usize {
    with_term(term_id, |term| {
        for anchor in &term.scrollback_anchors {
            if let Some(coord) = anchor
                .ref_
                .point(abi::POINT_TAG_SCREEN)
                .expect("tracked_grid_ref_point")
            {
                let cur = coord.y as usize;
                return anchor.row.saturating_sub(cur);
            }
        }
        usize::MAX
    })
}

fn refresh_screen(term_id: TermId, buf: &FileBuf) {
    let Some((start, end, width, scrollback_rows)) = with_term_mut(term_id, |term| {
        term.invalid_end = term.invalid_end.min(term.height);
        if term.invalid_start >= term.invalid_end {
            term.invalid_start = i32::MAX;
            term.invalid_end = -1;
            return None;
        }
        let start = term.invalid_start.max(0);
        let end = term.invalid_end;
        term.invalid_start = i32::MAX;
        term.invalid_end = -1;
        Some((start, end, term.width, term.scrollback_rows))
    }) else {
        return;
    };

    let mut textbuf = [0u8; TEXTBUF_SIZE];
    let mut rows = Vec::with_capacity((end - start) as usize);
    with_ghostty(term_id, |gt| {
        gt.for_each_render_row(start as u16, end as u16, |_, wrap, cells| {
            if let Some(cells) = cells {
                let len = fetch_row_cells(cells, width, &mut textbuf);
                rows.push((textbuf[..len].to_vec(), wrap));
            } else {
                rows.push((Vec::new(), false));
            }
        })
        .expect("for_each_render_row");
    });

    let mut changed = 0i32;
    let mut added = 0i32;
    for (offset, (line, wrap)) in rows.iter().enumerate() {
        let r = start + offset as i32;
        let linenr = row_to_linenr(scrollback_rows, r);
        while buf.b_ml.ml_line_count.get() < linenr - 1 {
            ml_append_buf(buf, buf.b_ml.ml_line_count.get(), b"", 0, false);
            added += 1;
        }
        with_term_mut(term_id, |t| t.row_wraps.set((linenr - 1) as usize, *wrap));
        if linenr <= buf.b_ml.ml_line_count.get() {
            ml_replace_buf(buf, linenr, line, true, false);
            changed += 1;
        } else {
            ml_append_buf(buf, linenr - 1, line, 0, false);
            added += 1;
        }
    }

    let change_start = row_to_linenr(scrollback_rows, start);
    let change_end = change_start + changed;
    changed_lines(buf, change_start, 0, change_end, added, true);
}

fn adjust_topline_cursor(
    term_id: TermId,
    buf: &FileBuf,
    added: i32,
    reading: Option<&view::ReadingViews>,
) {
    let ml_end = buf.b_ml.ml_line_count.get();

    for tp in for_all_tabpages_ptr() {
        for wp in for_all_windows_in_tab_ptr(&tp) {
            if wp.w_buffer.get() == buf {
                if wp == curwin() && is_focused(term_id) {
                    terminal_check_cursor();
                    continue;
                }

                // A temporary clamp during ED3 must not turn a Normal reader
                // into an output follower while the resize history is replayed.
                if reading.is_some_and(|reading| reading.resizing_window(&wp)) {
                    continue;
                }
                let following = ml_end == wp.w_cursor.get().lnum + added;
                if following {
                    wp.w_cursor.set_lnum(ml_end);
                    set_topline(
                        &wp,
                        (wp.w_cursor.get().lnum - wp.w_view_height.get() + 1).max(1),
                    );
                } else {
                    wp.w_cursor.set_lnum(wp.w_cursor.get().lnum.min(ml_end));
                }
                mb_check_adjust_col(&wp);
            }
        }
    }

    if ml_end == buf.b_last_cursor.mark.get().lnum + added {
        buf.b_last_cursor.mark.set_lnum(ml_end);
    }

    buf.with_wininfo_mut(|wininfo| {
        for wip in wininfo {
            if ml_end == wip.wi_mark.mark.lnum + added {
                wip.wi_mark.mark.lnum = ml_end;
            }
        }
    });
}

fn track_buffer_cell(
    term_id: TermId,
    width: i32,
    lnum: Linenr,
    vcol: Colnr,
    dropped: usize,
) -> Option<TrackedGridRef> {
    if dropped == usize::MAX || lnum <= 0 || (lnum as usize) <= dropped {
        return None;
    }
    let x = vcol.clamp(0, (width - 1).max(0)) as u16;
    let y = (lnum as usize - 1 - dropped) as u32;
    with_ghostty(term_id, |gt| {
        gt.track_point(Point::screen(x, y)).ok().flatten()
    })
}

fn anchor_window_views(term_id: TermId, buf: &FileBuf, anchors: &mut Vec<TerminalViewAnchor>) {
    let (in_altscreen, width) = with_term(term_id, |t| (t.in_altscreen, t.width));
    if in_altscreen {
        return;
    }

    let dropped = count_dropped_rows(term_id);
    for tp in for_all_tabpages_ptr() {
        for wp in for_all_windows_in_tab_ptr(&tp) {
            if wp.w_buffer.get() != buf
                || is_ctx_win(&wp)
                || (wp == curwin() && is_focused(term_id))
                || wp.w_cursor.get().lnum == buf.b_ml.ml_line_count.get()
            {
                continue;
            }
            let mut cursor_pos = wp.w_cursor.get();
            let mut cursor_vcol: Colnr = 0;
            getvcol(&wp, &mut cursor_pos, Some(&mut cursor_vcol), None, None, 0);
            if let Some(topline) = track_buffer_cell(term_id, width, wp.w_topline.get(), 0, dropped)
                && let Some(cursor) =
                    track_buffer_cell(term_id, width, cursor_pos.lnum, cursor_vcol, dropped)
            {
                anchors.push(TerminalViewAnchor {
                    win: wp.handle,
                    topline,
                    cursor,
                });
            }
        }
    }
}

#[inline]
fn row_to_linenr(scrollback_rows: usize, row: i32) -> i32 {
    if row != i32::MAX {
        row + scrollback_rows as i32 + 1
    } else {
        i32::MAX
    }
}

/// Pointer override for the focused, live Terminal-mode buffer, if requested.
/// Called at UI flush so mode/window/buffer changes cannot leave a stale shape.
pub(crate) fn terminal_mouse_shape() -> Option<&'static str> {
    if (edit_state().state_global.get() & MODE_TERMINAL) == 0 {
        return None;
    }
    let term_id = curbuf().terminal.get();
    if term_id.is_null() || !with_term(term_id, |term| term.mouse_shape_requested && !term.closed) {
        return None;
    }
    Some(with_ghostty(term_id, GhosttyTerminal::mouse_shape).expect("mouse_shape"))
}

#[inline]
fn is_focused(term_id: TermId) -> bool {
    (edit_state().state_global.get() & MODE_TERMINAL) != 0 && curbuf().terminal.get() == term_id
}

fn get_config_string(buf: &FileBuf, key: &[u8]) -> Option<CString> {
    let key_str = NvimString::from_bytes(key);
    let obj =
        dict_get_value(Some(&*buf.b_vars()), key_str.clone()).unwrap_or_else(|_| Object::new());
    let obj = if matches!(obj, Object::Nil) {
        dict_get_value(Some(&*get_globvar_dict()), key_str).unwrap_or_else(|_| Object::new())
    } else {
        obj
    };
    if let Object::String(value) = &obj {
        return Some(crate::memory::bytes_to_cstring(value.cstr_bytes()));
    }
    api_free_object(obj);
    None
}
