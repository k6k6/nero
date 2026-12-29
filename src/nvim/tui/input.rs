#![forbid(unsafe_code)]
//! Terminal input stream and key event handling (`src/nvim/tui/input.c`).

use crate::api::private::helpers::{boolean_obj, integer_obj, string_obj};
use crate::api::private::validate::{Array, NvimString};
use crate::event::r#loop::{Loop, loop_schedule_fast};
use crate::event::multiqueue::Event;
use crate::event::rstream::{
    RStream, rstream_available, rstream_consume, rstream_init_fd, rstream_may_close, rstream_start,
    rstream_stop,
};
use crate::event::stream::StreamCbData;
use crate::event::time::UvRawTimer;
use crate::globals::*;
use crate::main_init::os_exit;
use crate::msgpack_rpc::channel::rpc_send_event;
use crate::option_vars::*;
use crate::tui::termkey::driver_csi::{
    TERMKEY_MOUSE_DRAG, TERMKEY_MOUSE_PRESS, TERMKEY_MOUSE_RELEASE, TERMKEY_MOUSE_UNKNOWN,
    TermKeyCsiParam, TermKeyMouseEvent, termkey_interpret_csi, termkey_interpret_csi_param,
    termkey_interpret_modereport, termkey_interpret_mouse,
};
use crate::tui::termkey::driver_ti::{
    TERMKEY_EVENT_PRESS, TERMKEY_EVENT_REPEAT, TERMKEY_KEYMOD_ALT, TERMKEY_KEYMOD_CTRL,
    TERMKEY_KEYMOD_SHIFT, TERMKEY_RES_KEY, TERMKEY_SYM_SUSPEND, TERMKEY_TYPE_APC, TERMKEY_TYPE_DCS,
    TERMKEY_TYPE_FUNCTION, TERMKEY_TYPE_KEYSYM, TERMKEY_TYPE_MODEREPORT, TERMKEY_TYPE_MOUSE,
    TERMKEY_TYPE_OSC, TERMKEY_TYPE_UNICODE, TERMKEY_TYPE_UNKNOWN_CSI, TermKey, TermKeyKey,
    TermKeyResult, TerminfoEntry,
};
use crate::tui::termkey::termkey::{
    TERMKEY_CANON_DELBS, TERMKEY_FLAG_KEEPC0, TERMKEY_FLAG_NOSTART, TERMKEY_FLAG_UTF8,
    TERMKEY_FORMAT_ALTISMETA, TERMKEY_FORMAT_WRAPBRACKET, TermKeyFormat,
    termkey_get_buffer_remaining, termkey_get_buffer_size, termkey_get_canonflags, termkey_getkey,
    termkey_getkey_force, termkey_interpret_string, termkey_new_abstract, termkey_push_bytes,
    termkey_response_pending, termkey_set_buffer_size, termkey_set_canonflags, termkey_start,
    termkey_strfkey,
};
use crate::tui::tui::{
    TUI_KITTY_GRAPHICS_QUERY_ID, TUIData, tui_enable_extended_underline,
    tui_handle_primary_device_attr, tui_handle_term_mode, tui_query_bg_color, tui_set_cell_size,
    tui_set_kitty_graphics, tui_set_size,
};

use crate::channel::STDIN_FILENO;
use crate::option::OptInt;
pub type KeyEncoding = i32;

const INPUT_BUFFER_SIZE: usize = 256;
const KEY_BUFFER_SIZE: usize = 0x1000;

const TERMKEY_FORMAT_VIM: TermKeyFormat = TERMKEY_FORMAT_ALTISMETA | TERMKEY_FORMAT_WRAPBRACKET;

pub(crate) const K_KEY_ENCODING_LEGACY: KeyEncoding = 0;
pub(crate) const K_KEY_ENCODING_KITTY: KeyEncoding = 1;
pub(crate) const K_KEY_ENCODING_XTERM: KeyEncoding = 2;

const KEYMOD_SUPER: i32 = 1 << 3;
const KEYMOD_META: i32 = 1 << 5;
const KEYMOD_RECOGNIZED: i32 =
    TERMKEY_KEYMOD_SHIFT | TERMKEY_KEYMOD_ALT | TERMKEY_KEYMOD_CTRL | KEYMOD_SUPER | KEYMOD_META;

const START_PASTE: &[u8; 6] = b"\x1b[200~";
const END_PASTE: &[u8; 6] = b"\x1b[201~";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PrimaryDeviceAttrAction {
    SetKeyEncoding,
    Stop,
    #[cfg(unix)]
    Suspend,
}

pub struct TermInput {
    pub in_fd: i32,
    pub paste: i8,
    pub ttimeout: bool,
    pub primary_device_attr: Option<PrimaryDeviceAttrAction>,
    pub key_encoding: KeyEncoding,
    pub ttimeoutlen: OptInt,
    pub tk: Option<TermKey>,
    pub timer_handle: UvRawTimer,
    pub bg_query_timer: UvRawTimer,
    pub has_loop: bool,
    pub read_stream: RStream,
    pub key_buffer: [u8; KEY_BUFFER_SIZE],
    pub key_buffer_len: usize,
}

impl TermInput {
    pub fn new() -> Self {
        Self {
            in_fd: 0,
            paste: 0,
            ttimeout: false,
            primary_device_attr: None,
            key_encoding: K_KEY_ENCODING_LEGACY,
            ttimeoutlen: 0,
            tk: None,
            timer_handle: UvRawTimer::new(),
            bg_query_timer: UvRawTimer::new(),
            has_loop: false,
            read_stream: RStream::new(),
            key_buffer: [0; KEY_BUFFER_SIZE],
            key_buffer_len: 0,
        }
    }

    #[inline]
    fn tk(&self) -> &TermKey {
        self.tk.as_ref().unwrap()
    }

    #[inline]
    fn tk_mut(&mut self) -> &mut TermKey {
        self.tk.as_mut().unwrap()
    }
}

std::thread_local! {
    static LAST_PRESSED_BUTTON: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

#[inline]
const fn kitty_key_name(key: i32) -> Option<&'static str> {
    match key {
        57344 => Some("Esc"),
        57345 => Some("CR"),
        57346 => Some("Tab"),
        57347 => Some("BS"),
        57348 => Some("Insert"),
        57349 => Some("Del"),
        57350 => Some("Left"),
        57351 => Some("Right"),
        57352 => Some("Up"),
        57353 => Some("Down"),
        57354 => Some("PageUp"),
        57355 => Some("PageDown"),
        57356 => Some("Home"),
        57357 => Some("End"),
        57364 => Some("F1"),
        57365 => Some("F2"),
        57366 => Some("F3"),
        57367 => Some("F4"),
        57368 => Some("F5"),
        57369 => Some("F6"),
        57370 => Some("F7"),
        57371 => Some("F8"),
        57372 => Some("F9"),
        57373 => Some("F10"),
        57374 => Some("F11"),
        57375 => Some("F12"),
        57376 => Some("F13"),
        57377 => Some("F14"),
        57378 => Some("F15"),
        57379 => Some("F16"),
        57380 => Some("F17"),
        57381 => Some("F18"),
        57382 => Some("F19"),
        57383 => Some("F20"),
        57384 => Some("F21"),
        57385 => Some("F22"),
        57386 => Some("F23"),
        57387 => Some("F24"),
        57388 => Some("F25"),
        57389 => Some("F26"),
        57390 => Some("F27"),
        57391 => Some("F28"),
        57392 => Some("F29"),
        57393 => Some("F30"),
        57394 => Some("F31"),
        57395 => Some("F32"),
        57396 => Some("F33"),
        57397 => Some("F34"),
        57398 => Some("F35"),
        57399 => Some("k0"),
        57400 => Some("k1"),
        57401 => Some("k2"),
        57402 => Some("k3"),
        57403 => Some("k4"),
        57404 => Some("k5"),
        57405 => Some("k6"),
        57406 => Some("k7"),
        57407 => Some("k8"),
        57408 => Some("k9"),
        57409 => Some("kPoint"),
        57410 => Some("kDivide"),
        57411 => Some("kMultiply"),
        57412 => Some("kMinus"),
        57413 => Some("kPlus"),
        57414 => Some("kEnter"),
        57415 => Some("kEqual"),
        57417 => Some("kLeft"),
        57418 => Some("kRight"),
        57419 => Some("kUp"),
        57420 => Some("kDown"),
        57421 => Some("kPageUp"),
        57422 => Some("kPageDown"),
        57423 => Some("kHome"),
        57424 => Some("kEnd"),
        57425 => Some("kInsert"),
        57426 => Some("kDel"),
        57427 => Some("kOrigin"),
        _ => None,
    }
}

pub fn tinput_init(input: &mut TermInput, loop_: &Loop, ti: &TerminfoEntry) {
    assert!(!input.has_loop);
    input.has_loop = true;

    input.paste = 0;
    input.in_fd = STDIN_FILENO;
    {
        input.ttimeout = opt_vars().p_ttimeout.get();
        input.ttimeoutlen = opt_vars().p_ttm.get();
    }

    rstream_init_fd(loop_, &input.read_stream, input.in_fd);

    input.tk = termkey_new_abstract(
        Some(ti),
        TERMKEY_FLAG_UTF8 | TERMKEY_FLAG_NOSTART | TERMKEY_FLAG_KEEPC0,
    );
    termkey_set_buffer_size(input.tk_mut(), INPUT_BUFFER_SIZE);
    let mut tk = input.tk.take().unwrap();
    termkey_start(&mut tk, Some(ti), Some(&mut *input));
    input.tk = Some(tk);

    let curflags = termkey_get_canonflags(input.tk_mut());
    termkey_set_canonflags(input.tk_mut(), curflags | TERMKEY_CANON_DELBS);

    input.timer_handle.init(loop_);
    input.bg_query_timer.init(loop_);
}

pub fn tinput_destroy(input: &mut TermInput) {
    input.timer_handle.close();
    input.bg_query_timer.close();
    rstream_may_close(&input.read_stream);
    input.tk = None;
    input.has_loop = false;
}

pub fn tinput_start(input: &mut TermInput) {
    rstream_start(&input.read_stream, StreamCbData::Input);
}

pub fn tinput_stop(input: &mut TermInput) {
    rstream_stop(&input.read_stream);
    input.timer_handle.stop();
    input.bg_query_timer.stop();
}

pub fn tinput_done_event() {
    crate::ui_client::ui_client_stop(0);
    os_exit(1);
}

/// Send all pending input in key buffer to Nvim server.
fn tinput_flush(input: &mut TermInput) {
    let keys = NvimString::from_bytes(&input.key_buffer[..input.key_buffer_len]);
    if input.paste != 0 {
        let mut items = [
            string_obj(keys),
            boolean_obj(true),
            integer_obj(i64::from(input.paste)),
        ];
        let args = Array::from_slice(&mut items[..3]);
        rpc_send_event(
            screen_state().ui_client_channel_id.get(),
            c"nvim_paste",
            args,
        );
        if input.paste == 1 {
            input.paste = 2;
        }
    } else if input.key_buffer_len > 0 {
        let mut items = [string_obj(keys)];
        let args = Array::from_slice(&mut items[..1]);
        rpc_send_event(
            screen_state().ui_client_channel_id.get(),
            c"nvim_input",
            args,
        );
    }
    input.key_buffer_len = 0;
}

fn tinput_enqueue(input: &mut TermInput, buf: &[u8]) {
    let size = buf.len();
    if input.key_buffer_len > KEY_BUFFER_SIZE.saturating_sub(size) {
        tinput_flush(input);
    }
    let to_copy = size.min(KEY_BUFFER_SIZE - input.key_buffer_len);
    input.key_buffer[input.key_buffer_len..input.key_buffer_len + to_copy]
        .copy_from_slice(&buf[..to_copy]);
    input.key_buffer_len += to_copy;
}

#[inline]
fn push_termkey_modifiers(modifiers: i32, out: &mut String) {
    if (modifiers & TERMKEY_KEYMOD_SHIFT) != 0 {
        out.push_str("S-");
    }
    if (modifiers & TERMKEY_KEYMOD_ALT) != 0 {
        out.push_str("A-");
    }
    if (modifiers & TERMKEY_KEYMOD_CTRL) != 0 {
        out.push_str("C-");
    }
}

#[inline]
fn push_more_modifiers(modifiers: i32, out: &mut String) {
    if (modifiers & KEYMOD_SUPER) != 0 {
        out.push_str("D-");
    }
    if (modifiers & KEYMOD_META) != 0 {
        out.push_str("T-");
    }
}

fn handle_kitty_key_protocol(input: &mut TermInput, key: &TermKeyKey) {
    if let Some(name) = kitty_key_name(key.code.codepoint) {
        let mut buf = String::with_capacity(32);
        buf.push('<');
        push_termkey_modifiers(key.modifiers, &mut buf);
        push_more_modifiers(key.modifiers, &mut buf);
        buf.push_str(name);
        buf.push('>');
        tinput_enqueue(input, buf.as_bytes());
    }
}

fn forward_simple_utf8(input: &mut TermInput, key: &TermKeyKey) {
    let cp = key.code.codepoint;
    if (0xE000..=0xF8FF).contains(&cp) && kitty_key_name(cp).is_some() {
        handle_kitty_key_protocol(input, key);
        return;
    }

    let mut buf = [0u8; 64];
    let mut len: usize = 0;
    for &b in key.utf8_bytes() {
        if b == b'<' {
            buf[len..len + 4].copy_from_slice(b"<lt>");
            len += 4;
        } else {
            buf[len] = b;
            len += 1;
        }
        assert!(len < buf.len());
    }

    tinput_enqueue(input, &buf[..len]);
}

fn forward_modified_utf8(input: &mut TermInput, key: &mut TermKeyKey) {
    let mut buf = [0u8; 64];
    let mut len: usize;

    if key.r#type == TERMKEY_TYPE_KEYSYM && key.code.sym == TERMKEY_SYM_SUSPEND {
        buf[..6].copy_from_slice(b"<C-Z>\0");
        len = 5;
    } else if key.r#type != TERMKEY_TYPE_UNICODE {
        len = termkey_strfkey(input.tk(), &mut buf, key, TERMKEY_FORMAT_VIM);
    } else {
        assert!(key.modifiers != 0);
        let cp = key.code.codepoint;
        if (0xE000..=0xF8FF).contains(&cp) && kitty_key_name(cp).is_some() {
            handle_kitty_key_protocol(input, key);
            return;
        }
        len = termkey_strfkey(input.tk(), &mut buf, key, TERMKEY_FORMAT_VIM);
        if (key.modifiers & TERMKEY_KEYMOD_CTRL) != 0
            && (key.modifiers & TERMKEY_KEYMOD_SHIFT) == 0
            && (b'A' as i32..=b'Z' as i32).contains(&cp)
        {
            assert!(len + 2 < buf.len());
            buf.copy_within(1..len, 3);
            buf[1] = b'S';
            buf[2] = b'-';
            len += 2;
        }
    }

    let mut more_str = String::new();
    push_more_modifiers(key.modifiers, &mut more_str);
    let more_len = more_str.len();
    if more_len > 0 {
        assert!(len + more_len < buf.len());
        buf.copy_within(1..len, 1 + more_len);
        buf[1..1 + more_len].copy_from_slice(more_str.as_bytes());
        len += more_len;
    }

    assert!(len < buf.len());
    tinput_enqueue(input, &buf[..len]);
}

fn forward_mouse_event(input: &mut TermInput, key: &TermKeyKey) {
    let mut button: i32 = 0;
    let mut row: i32 = 0;
    let mut col: i32 = 0;
    let mut ev: TermKeyMouseEvent = TERMKEY_MOUSE_UNKNOWN;

    termkey_interpret_mouse(input.tk(), key, &mut ev, &mut button, &mut row, &mut col);

    if (ev == TERMKEY_MOUSE_RELEASE || ev == TERMKEY_MOUSE_DRAG) && button == 0 {
        button = LAST_PRESSED_BUTTON.get();
    }

    if (button == 0 && ev != TERMKEY_MOUSE_RELEASE)
        || (ev != TERMKEY_MOUSE_PRESS && ev != TERMKEY_MOUSE_DRAG && ev != TERMKEY_MOUSE_RELEASE)
    {
        return;
    }

    row -= 1;
    col -= 1;

    let mut buf = String::with_capacity(64);
    buf.push('<');
    push_termkey_modifiers(key.modifiers, &mut buf);

    match button {
        1 => buf.push_str("Left"),
        2 => buf.push_str("Middle"),
        3 => buf.push_str("Right"),
        8 => buf.push_str("X1"),
        9 => buf.push_str("X2"),
        _ => {}
    }

    match ev {
        TERMKEY_MOUSE_PRESS => match button {
            4 => buf.push_str("ScrollWheelUp"),
            5 => buf.push_str("ScrollWheelDown"),
            6 => buf.push_str("ScrollWheelLeft"),
            7 => buf.push_str("ScrollWheelRight"),
            _ => {
                buf.push_str("Mouse");
                LAST_PRESSED_BUTTON.set(button);
            }
        },
        TERMKEY_MOUSE_DRAG => {
            buf.push_str("Drag");
        }
        TERMKEY_MOUSE_RELEASE => {
            buf.push_str(if button != 0 { "Release" } else { "MouseMove" });
            LAST_PRESSED_BUTTON.set(0);
        }
        _ => std::process::abort(),
    }

    use std::fmt::Write as _;
    let _ = write!(buf, "><{col},{row}>");
    assert!(buf.len() < 64);
    tinput_enqueue(input, buf.as_bytes());
}

#[inline]
fn tk_getkey(tk: &mut TermKey, key: &mut TermKeyKey, force: bool) -> TermKeyResult {
    if force {
        termkey_getkey_force(tk, key)
    } else {
        termkey_getkey(tk, key)
    }
}

fn tk_getkeys(tui: &mut TUIData, force: bool) {
    let mut key = TermKeyKey::new();

    while tk_getkey(tui.input.tk_mut(), &mut key, force) == TERMKEY_RES_KEY {
        if key.event != TERMKEY_EVENT_PRESS && key.event != TERMKEY_EVENT_REPEAT {
            continue;
        }

        if key.r#type == TERMKEY_TYPE_UNICODE && (key.modifiers & KEYMOD_RECOGNIZED) == 0 {
            forward_simple_utf8(&mut tui.input, &key);
        } else if key.r#type == TERMKEY_TYPE_UNICODE
            || key.r#type == TERMKEY_TYPE_FUNCTION
            || key.r#type == TERMKEY_TYPE_KEYSYM
        {
            forward_modified_utf8(&mut tui.input, &mut key);
        } else if key.r#type == TERMKEY_TYPE_MOUSE {
            forward_mouse_event(&mut tui.input, &key);
        } else if key.r#type == TERMKEY_TYPE_MODEREPORT {
            handle_modereport(tui, &key);
        } else if key.r#type == TERMKEY_TYPE_UNKNOWN_CSI {
            handle_unknown_csi(tui, &key);
        } else if key.r#type == TERMKEY_TYPE_OSC
            || key.r#type == TERMKEY_TYPE_DCS
            || key.r#type == TERMKEY_TYPE_APC
        {
            handle_term_response(tui, &key);
        }
    }
}

fn tinput_timer_cb() {
    crate::ui_client::with_tui_mut(|tui| {
        let size = rstream_available(&tui.input.read_stream);
        if size != 0 {
            let bytes = tui.input.read_stream.read_snapshot();
            let consumed = handle_raw_buffer(tui, true, &bytes);
            rstream_consume(&tui.input.read_stream, consumed);
        }
        tk_getkeys(tui, true);
        tinput_flush(&mut tui.input);
    });
}

fn bg_query_timer_cb() {
    crate::ui_client::with_tui_mut(tui_query_bg_color);
}

fn handle_focus_event(input: &mut TermInput, bytes: &[u8]) -> usize {
    if bytes.len() >= 3 && (&bytes[..3] == b"\x1b[I" || &bytes[..3] == b"\x1b[O") {
        tinput_flush(input);
        let focus_gained = bytes[2] == b'I';
        let mut items = [boolean_obj(focus_gained)];
        let args = Array::from_slice(&mut items[..1]);
        rpc_send_event(
            screen_state().ui_client_channel_id.get(),
            c"nvim_ui_set_focus",
            args,
        );
        return 3;
    }
    0
}

fn handle_bracketed_paste(input: &mut TermInput, bytes: &[u8], incomplete: &mut bool) -> usize {
    let size = bytes.len();
    if size >= 6 && (&bytes[..6] == START_PASTE || &bytes[..6] == END_PASTE) {
        let enable = bytes[4] == b'0';
        if input.paste != 0 && enable {
            return 0;
        }

        if (input.paste != 0) == enable {
            return 6;
        }

        if enable {
            tinput_flush(input);
            input.paste = 1;
        } else if input.paste != 0 {
            input.paste = if input.paste == 2 { 3 } else { -1 };
            tinput_flush(input);
            input.paste = 0;
        }
        return 6;
    } else if size < 6 && (bytes == &START_PASTE[..size] || bytes == &END_PASTE[..size]) {
        *incomplete = true;
        return 0;
    }
    0
}

fn send_termresponse(response: &[u8]) {
    let mut items = [
        string_obj(NvimString::from_bytes(b"termresponse")),
        string_obj(NvimString::from_bytes(response)),
    ];
    let args = Array::from_slice(&mut items[..2]);
    rpc_send_event(
        screen_state().ui_client_channel_id.get(),
        c"nvim_ui_term_event",
        args,
    );
}

/// Returns `Some(ok)` when `s_bytes` is the APC payload for Nero's internal Kitty graphics query.
fn parse_internal_kitty_query_reply(s_bytes: &[u8]) -> Option<bool> {
    let body = s_bytes.strip_prefix(b"G")?;
    let (header, status) = body.split_at(body.iter().position(|&b| b == b';')?);
    let status = status[1..].trim_ascii();
    let matches_id = header.split(|&b| b == b',').any(|field| {
        field
            .strip_prefix(b"i=")
            .and_then(|v| std::str::from_utf8(v).ok())
            .and_then(|v| v.parse::<u32>().ok())
            == Some(TUI_KITTY_GRAPHICS_QUERY_ID)
    });
    matches_id.then_some(status == b"OK")
}

fn handle_term_response(tui: &mut TUIData, key: &TermKeyKey) {
    let Some(s_bytes) = termkey_interpret_string(tui.input.tk(), key) else {
        return;
    };
    if key.r#type == TERMKEY_TYPE_APC
        && let Some(supported) = parse_internal_kitty_query_reply(s_bytes)
    {
        tui_set_kitty_graphics(tui, supported);
        return;
    }
    let enable_undercurl = key.r#type == TERMKEY_TYPE_DCS
        && (s_bytes.starts_with(b"1$r4:3m") || s_bytes.starts_with(b"1$r0;4:3m"));

    let prefix: &[u8] = match key.r#type {
        TERMKEY_TYPE_OSC => b"\x1b]",
        TERMKEY_TYPE_DCS => b"\x1bP",
        TERMKEY_TYPE_APC => b"\x1b_",
        _ => std::process::abort(),
    };

    let mut response = Vec::with_capacity(prefix.len() + s_bytes.len());
    response.extend_from_slice(prefix);
    response.extend_from_slice(s_bytes);

    if enable_undercurl {
        tui_enable_extended_underline(tui);
    }

    send_termresponse(&response);
}

fn handle_primary_device_attr(tui: &mut TUIData, params: &[TermKeyCsiParam], nparams: usize) {
    if let Some(action) = tui.input.primary_device_attr.take() {
        tui_handle_primary_device_attr(tui, action);
    }

    if nparams == 0 || exc_state().exiting.get() {
        // when DA1 is sent by tui_stop(), the RPC channel is already closing
        return;
    }

    let mut response = String::from("\x1b[?");
    for (i, &param) in params.iter().enumerate().take(nparams) {
        let mut arg: i32 = 0;
        if termkey_interpret_csi_param(param, &mut arg, None, None) != TERMKEY_RES_KEY {
            return;
        }
        use std::fmt::Write as _;
        let _ = write!(response, "{arg}");
        if i < nparams - 1 {
            response.push(';');
        }
    }
    response.push('c');
    let mut bytes = response.into_bytes();
    bytes.push(0);
    send_termresponse(&bytes[..bytes.len() - 1]);
}

fn handle_modereport(tui: &mut TUIData, key: &TermKeyKey) {
    let mut initial: i32 = 0;
    let mut mode: i32 = 0;
    let mut value: i32 = 0;
    if termkey_interpret_modereport(tui.input.tk(), key, &mut initial, &mut mode, &mut value)
        == TERMKEY_RES_KEY
    {
        tui_handle_term_mode(tui, mode, value);
    }
}

fn handle_unknown_csi(tui: &mut TUIData, key: &TermKeyKey) {
    let mut params = [TermKeyCsiParam::new(); 16];
    let mut nparams: usize = 16;
    let mut cmd: u32 = 0;
    if termkey_interpret_csi(tui.input.tk(), key, &mut params, &mut nparams, &mut cmd)
        != TERMKEY_RES_KEY
    {
        return;
    }

    let intermediate = ((cmd >> 16) & 0xff) as u8;
    let initial = ((cmd >> 8) & 0xff) as u8;
    let command = (cmd & 0xff) as u8;

    match command {
        b'q' => {
            if initial == b'>' && intermediate == b' ' {
                let mut response = String::from("\x1b[>");
                for (i, param) in params.iter().enumerate().take(nparams) {
                    let mut arg: i32 = 0;
                    if termkey_interpret_csi_param(*param, &mut arg, None, None) != TERMKEY_RES_KEY
                    {
                        return;
                    }
                    use std::fmt::Write as _;
                    let _ = write!(response, "{arg}");
                    if i < nparams - 1 {
                        response.push(';');
                    }
                }
                response.push_str(" q");
                let mut bytes = response.into_bytes();
                bytes.push(0);
                send_termresponse(&bytes[..bytes.len() - 1]);
            }
        }
        b'u' => {
            if initial == b'?' {
                tui.input.key_encoding = K_KEY_ENCODING_KITTY;
            }
        }
        b'c' => {
            if initial == b'?' {
                handle_primary_device_attr(tui, &params, nparams);
            }
        }
        b't' => {
            if nparams == 5 {
                let mut args = [0_i32; 5];
                for i in 0..args.len() {
                    if termkey_interpret_csi_param(params[i], &mut args[i], None, None)
                        != TERMKEY_RES_KEY
                    {
                        return;
                    }
                }
                if args[0] == 48 {
                    let height_chars = args[1];
                    let width_chars = args[2];
                    let height_px = args[3];
                    let width_px = args[4];
                    if width_chars > 0 && height_chars > 0 && width_px > 0 && height_px > 0 {
                        let cell_w =
                            (width_px as u32 + width_chars as u32 / 2) / width_chars as u32;
                        let cell_h =
                            (height_px as u32 + height_chars as u32 / 2) / height_chars as u32;
                        tui_set_cell_size(tui, cell_w, cell_h);
                    }
                    tui_set_size(tui, width_chars, height_chars);
                }
            } else if nparams == 3 {
                let mut args = [0_i32; 3];
                for i in 0..args.len() {
                    if termkey_interpret_csi_param(params[i], &mut args[i], None, None)
                        != TERMKEY_RES_KEY
                    {
                        return;
                    }
                }
                if args[0] == 6 && args[1] > 0 && args[2] > 0 {
                    tui_set_cell_size(tui, args[2] as u32, args[1] as u32);
                }
            }
        }
        b'n' => {
            if nparams == 1 {
                let mut arg: i32 = 0;
                if termkey_interpret_csi_param(params[0], &mut arg, None, None) != TERMKEY_RES_KEY {
                    return;
                }
                let mut bytes = format!("\x1b[{arg}n").into_bytes();
                bytes.push(0);
                send_termresponse(&bytes[..bytes.len() - 1]);
            } else if nparams == 2 {
                let mut args = [0_i32; 2];
                for i in 0..args.len() {
                    if termkey_interpret_csi_param(params[i], &mut args[i], None, None)
                        != TERMKEY_RES_KEY
                    {
                        return;
                    }
                }
                if args[0] == 997 {
                    if tui.input.bg_query_timer.due_in() > 0 {
                        return;
                    }
                    tui.input.bg_query_timer.start(bg_query_timer_cb, 100, 0);
                }
            }
        }
        _ => {}
    }
}

fn handle_raw_buffer(tui: &mut TUIData, force: bool, mut rest: &[u8]) -> usize {
    let total_len = rest.len();

    while !rest.is_empty() {
        if !force {
            let consumed = handle_focus_event(&mut tui.input, rest);
            if consumed != 0 {
                rest = &rest[consumed..];
                continue;
            }

            let mut incomplete = false;
            let consumed = handle_bracketed_paste(&mut tui.input, rest, &mut incomplete);
            if incomplete {
                assert_eq!(consumed, 0);
                return total_len - rest.len();
            } else if consumed != 0 {
                rest = &rest[consumed..];
                continue;
            }
        }

        let mut count: usize = 0;
        for (i, &b) in rest.iter().enumerate() {
            count = i + 1;
            if b == 0x1b && count > 1 {
                count -= 1;
                break;
            }
        }

        if tui.input.paste != 0 {
            tinput_enqueue(&mut tui.input, &rest[..count]);
            rest = &rest[count..];
            continue;
        }

        let to_use = count.min(rest.len());
        let remaining = termkey_get_buffer_remaining(tui.input.tk());
        if to_use > remaining {
            let delta = to_use - remaining;
            let bufsize = termkey_get_buffer_size(tui.input.tk());
            if !termkey_set_buffer_size(tui.input.tk_mut(), (bufsize + delta).max(bufsize * 2)) {
                std::process::abort();
            }
        }

        let consumed = termkey_push_bytes(tui.input.tk_mut(), &rest[..to_use]);
        assert!(consumed <= to_use);
        rest = &rest[consumed..];

        tk_getkeys(tui, false);
    }

    let tk_size = termkey_get_buffer_size(tui.input.tk());
    let tk_remaining = termkey_get_buffer_remaining(tui.input.tk());
    let tk_count = tk_size - tk_remaining;
    if tk_count < INPUT_BUFFER_SIZE
        && tk_size > INPUT_BUFFER_SIZE
        && !termkey_set_buffer_size(tui.input.tk_mut(), INPUT_BUFFER_SIZE)
    {
        std::process::abort();
    }

    total_len - rest.len()
}

pub(crate) fn tinput_read_cb(bytes: &[u8], tui: &mut TUIData, eof: bool) -> usize {
    let count_ = bytes.len();
    let consumed = handle_raw_buffer(tui, false, bytes);
    tinput_flush(&mut tui.input);

    if eof {
        loop_schedule_fast(crate::event::r#loop::main_loop(), Event::TInputDone);
        return consumed;
    }

    // Wait for the rest of an incomplete sequence (in the raw buffer, or termkey). A response may
    // arrive in fragments with pauses (e.g. over SSH), so wait longer for it than for keys.
    tui.input.timer_handle.stop();
    if consumed < count_
        || termkey_get_buffer_remaining(tui.input.tk()) < termkey_get_buffer_size(tui.input.tk())
    {
        let mut ms = if tui.input.ttimeout {
            tui.input.ttimeoutlen.max(0)
        } else {
            0
        };
        if termkey_response_pending(tui.input.tk()) {
            ms = ms.max(1000); // Like Vim 'osctimeoutlen'.
        }
        tui.input
            .timer_handle
            .start(tinput_timer_cb, u64::from(ms as u32), 0);
    }

    consumed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kitty_key_name_and_modifier_helpers_work() {
        assert_eq!(kitty_key_name(57344), Some("Esc"));
        assert_eq!(kitty_key_name(57364), Some("F1"));
        assert_eq!(kitty_key_name(57398), Some("F35"));
        assert_eq!(kitty_key_name(57427), Some("kOrigin"));
        assert_eq!(kitty_key_name(57358), None);

        let mut mods = String::new();
        push_termkey_modifiers(TERMKEY_KEYMOD_SHIFT | TERMKEY_KEYMOD_CTRL, &mut mods);
        push_more_modifiers(KEYMOD_SUPER | KEYMOD_META, &mut mods);
        assert_eq!(mods, "S-C-D-T-");
    }

    #[test]
    fn parses_internal_kitty_query_reply_without_matching_other_ids() {
        let ok_reply = format!("Gi={TUI_KITTY_GRAPHICS_QUERY_ID};OK");
        assert_eq!(
            parse_internal_kitty_query_reply(ok_reply.as_bytes()),
            Some(true)
        );
        let ok_extra = format!("Gi={TUI_KITTY_GRAPHICS_QUERY_ID},p=1;OK\r\n");
        assert_eq!(
            parse_internal_kitty_query_reply(ok_extra.as_bytes()),
            Some(true)
        );
        let err_reply = format!("Gi={TUI_KITTY_GRAPHICS_QUERY_ID};ENOTSUP:disabled");
        assert_eq!(
            parse_internal_kitty_query_reply(err_reply.as_bytes()),
            Some(false)
        );
        assert_eq!(parse_internal_kitty_query_reply(b"Gi=31;OK"), None);
        assert_eq!(parse_internal_kitty_query_reply(b"Ginvalid"), None);
        assert_eq!(parse_internal_kitty_query_reply(b"not-kitty"), None);
    }
}
