//! Experimental Ghostty engine adapter. The editor continues to own its buffer,
//! refresh scheduling, and callback dispatch. Native memory stays in os/ghostty_vt.
#![forbid(unsafe_code)]

use crate::api::ui::MAX_SCHAR_SIZE;
use crate::grid::schar_from_bytes;
use crate::os::ghostty_vt::{self as native, GhosttyTerminal, TerminalState};
use crate::terminal::TermId;
use crate::vterm::keyboard::{VTermColor, VTermKey, VTermModifier};
use crate::vterm::mouse::VTermPos;
use crate::vterm::parser::VTermStringFragment;
use crate::vterm::pen::{VTermProp, VTermRect, VTermValue};
use crate::vterm::screen::{VTermScreenCallbacks, VTermScreenCell};
use crate::vterm::state::*;
use crate::vterm::vterm::VTermOutputCallback;

pub type VTermStateFull = VTerm;

pub struct VTerm {
    native: GhosttyTerminal,
    state: TerminalState,
    callbacks: Option<&'static VTermScreenCallbacks>,
    fallbacks: Option<&'static VTermStateFallbacks>,
    selection: Option<&'static VTermSelectionCallbacks>,
    output: VTermOutputCallback,
    user: Option<TermId>,
    palette: [[u8; 3]; 256],
    history_rows: usize,
    string_kind: Option<u8>,
    string_bytes: Vec<u8>,
    mouse_row: i32,
    mouse_col: i32,
    mouse_buttons: u16,
    theme_updates: bool,
    full_damage: bool,
}

impl VTerm {
    pub fn state_ref(&self) -> &Self {
        self
    }
    pub fn screen_ref(&self) -> &Self {
        self
    }
    pub fn screen_mut(&mut self) -> &mut Self {
        self
    }

    fn set_property(&mut self, prop: VTermProp, mut value: VTermValue<'_>) {
        if let Some(cb) = self.callbacks.and_then(|c| c.settermprop) {
            cb(prop, &mut value, self.user.as_mut());
        }
    }

    fn emit(&mut self, bytes: &[u8]) {
        if !bytes.is_empty()
            && let Some(cb) = self.output
        {
            cb(bytes, self.user.as_mut());
        }
    }

    fn cell(&self, row: u32, col: u16, history: bool) -> VTermScreenCell {
        let cell = self
            .native
            .cell(row, col, history)
            .expect("Ghostty cell query");
        let mut result = VTermScreenCell::default();
        let mut text = Vec::new();
        for cp in cell.text {
            if let Some(ch) = char::from_u32(cp) {
                let mut bytes = [0; 4];
                let bytes = ch.encode_utf8(&mut bytes).as_bytes();
                if text.len() >= MAX_SCHAR_SIZE - 4 {
                    break;
                }
                text.extend_from_slice(bytes);
            }
        }
        result.schar = schar_from_bytes(&text);
        result.width = cell.width.max(1) as i8;
        if cell.width == 0 {
            result.schar = 0;
        }
        result.fg = color(cell.style.fg, crate::vterm::pen::VTERM_COLOR_DEFAULT_FG);
        result.bg = color(cell.style.bg, crate::vterm::pen::VTERM_COLOR_DEFAULT_BG);
        let flags = u32::from(cell.style.flags);
        result.attrs.set_bold(flags & 1);
        result.attrs.set_italic((flags >> 1) & 1);
        result.attrs.set_dim((flags >> 2) & 1);
        result.attrs.set_blink((flags >> 3) & 1);
        result.attrs.set_reverse((flags >> 4) & 1);
        result.attrs.set_conceal((flags >> 5) & 1);
        result.attrs.set_strike((flags >> 6) & 1);
        result.attrs.set_overline((flags >> 7) & 1);
        let underline = (flags >> 8) & 7;
        result
            .attrs
            .set_underline(if underline > 3 { 1 } else { underline });
        if !cell.hyperlink.is_empty()
            && let Ok(url) = std::ffi::CString::new(cell.hyperlink)
        {
            result.uri = crate::highlight::hl_add_url(0, &url);
        }
        result
    }

    fn history_line(&self, row: usize) -> Vec<VTermScreenCell> {
        (0..self.state.cols)
            .map(|col| self.cell(row as u32, col, true))
            .collect()
    }

    fn sync(&mut self) {
        let state = self.native.snapshot().expect("Ghostty state query");
        let previous = self.state;
        self.state = state;
        if state.cols != previous.cols
            || state.rows != previous.rows
            || state.alternate != previous.alternate
        {
            self.full_damage = true;
        }
        if state.alternate != previous.alternate {
            self.set_property(
                crate::vterm::screen::VTERM_PROP_ALTSCREEN,
                VTermValue::Boolean(state.alternate.into()),
            );
        }
        if !state.alternate || native::has_compatibility() {
            // A page can be evicted while a new row enters history, decreasing
            // the native row count without restoring anything to the screen.
            // Follow the last mirrored row instead of comparing total counts.
            let mirrored_end = if self.history_rows == 0 {
                0
            } else if let Some(row) = self
                .native
                .last_history_position()
                .expect("Ghostty history position")
            {
                row as usize + 1
            } else {
                if state.alternate
                    && let Some(user) = self.user
                {
                    // The usual clear callback implements ED 3 and deliberately
                    // ignores alternate-screen requests. This is instead a
                    // rebuild of the primary mirror after native row eviction.
                    crate::terminal::terminal_clear_primary_scrollback(user);
                } else if let Some(cb) = self.callbacks.and_then(|c| c.sb_clear) {
                    cb(self.user.as_mut());
                }
                0
            };
            if state.scrollback_rows > mirrored_end {
                for row in mirrored_end..state.scrollback_rows {
                    let cells = self.history_line(row);
                    if let Some(cb) = self.callbacks.and_then(|c| c.sb_pushline) {
                        cb(&cells, self.user.as_mut());
                    }
                }
            } else {
                for _ in state.scrollback_rows..mirrored_end {
                    if let Some(cb) = self.callbacks.and_then(|c| c.sb_popline) {
                        let mut cells = vec![VTermScreenCell::default(); state.cols as usize];
                        cb(&mut cells, self.user.as_mut());
                    }
                }
            }
            if mirrored_end != state.scrollback_rows || state.scrollback_rows == 0 {
                self.native
                    .track_last_history(state.scrollback_rows)
                    .expect("track Ghostty history");
            }
            self.history_rows = state.scrollback_rows;
        }
        for (prop, old, new) in [
            (
                VTERM_PROP_CURSORVISIBLE,
                previous.cursor_visible,
                state.cursor_visible,
            ),
            (
                VTERM_PROP_CURSORBLINK,
                previous.cursor_blink,
                state.cursor_blink,
            ),
        ] {
            if old != new {
                self.set_property(prop, VTermValue::Boolean(new.into()));
            }
        }
        if previous.cursor_style != state.cursor_style {
            self.set_property(
                VTERM_PROP_CURSORSHAPE,
                VTermValue::Number(cursor_shape(state.cursor_style)),
            );
        }
        if previous.mouse_tracking != state.mouse_tracking {
            self.set_property(
                VTERM_PROP_MOUSE,
                VTermValue::Number(state.mouse_tracking.into()),
            );
        }
        let theme = self.native.mode(2031, true).unwrap_or(false);
        if theme != self.theme_updates {
            self.theme_updates = theme;
            self.set_property(VTERM_PROP_THEMEUPDATES, VTermValue::Boolean(theme.into()));
        }
        if let Some(cb) = self.callbacks.and_then(|c| c.movecursor) {
            cb(
                VTermPos {
                    row: state.cursor_y.into(),
                    col: state.cursor_x.into(),
                },
                VTermPos {
                    row: previous.cursor_y.into(),
                    col: previous.cursor_x.into(),
                },
                state.cursor_visible.into(),
                self.user.as_mut(),
            );
        }
        let palette = self.native.palette().expect("Ghostty palette query");
        self.full_damage |= palette != self.palette;
        self.palette = palette;
    }

    fn dispatch(&mut self, suppress_color_reply: bool) {
        for event in self.native.take_events() {
            match event {
                native::Event::Output(bytes) => {
                    if !suppress_color_reply {
                        self.emit(&bytes);
                    }
                }
                native::Event::Bell => {
                    if let Some(cb) = self.callbacks.and_then(|c| c.bell) {
                        cb(self.user.as_mut());
                    }
                }
                native::Event::Title(bytes) => {
                    self.set_property(
                        VTERM_PROP_TITLE,
                        VTermValue::String(VTermStringFragment::new(&bytes, true, true, 0)),
                    );
                }
                native::Event::Clipboard { selection, data } => {
                    if let Some(cb) = self.selection.and_then(|c| c.set) {
                        let mask = if selection == 0 {
                            VTERM_SELECTION_CLIPBOARD
                        } else {
                            VTERM_SELECTION_PRIMARY
                        };
                        cb(
                            mask.into(),
                            VTermStringFragment::new(&data, true, true, 0),
                            self.user.as_mut(),
                        );
                    }
                }
                native::Event::RenderHold(held) => {
                    self.set_property(VTERM_PROP_SYNCOUTPUT, VTermValue::Boolean(held.into()))
                }
            }
        }
    }

    fn string_finished(&mut self, ending: u32) {
        let kind = self.string_kind.take();
        let bytes = std::mem::take(&mut self.string_bytes);
        if ending == 2 || ending == 3 {
            return;
        } // cancelled or aborted
        let terminator = if ending == 4 { 0 } else { 1 };
        let Some(fallbacks) = self.fallbacks else {
            return;
        };
        match kind {
            Some(b']') => {
                if let Some(sep) = bytes.iter().position(|b| *b == b';')
                    && let Ok(command) = std::str::from_utf8(&bytes[..sep])
                        .unwrap_or("")
                        .parse::<i32>()
                {
                    if let Some(cb) = fallbacks.osc {
                        cb(
                            command,
                            VTermStringFragment::new(&bytes[sep + 1..], true, true, terminator),
                            self.user.as_mut(),
                        );
                    }
                    if command == 8
                        && let Some(user) = self.user
                    {
                        let _ = crate::terminal::take_pending_uri_attr(user);
                    }
                }
            }
            Some(b'P') => {
                // The libvterm callback separates the CSI-shaped DCS header.
                if let Some(end) = bytes.iter().position(|b| (0x40..=0x7e).contains(b))
                    && &bytes[..=end] != b"$q"
                    && let Some(cb) = fallbacks.dcs
                {
                    cb(
                        &bytes[..=end],
                        VTermStringFragment::new(&bytes[end + 1..], true, true, terminator),
                        self.user.as_mut(),
                    );
                }
            }
            Some(b'_') => {
                if let Some(cb) = fallbacks.apc {
                    cb(
                        VTermStringFragment::new(&bytes, true, true, terminator),
                        self.user.as_mut(),
                    );
                }
            }
            _ => {}
        }
    }
}

fn color(value: native::Color, default: u8) -> VTermColor {
    VTermColor {
        bytes: match value {
            native::Color::Default => [default, 0, 0, 0],
            native::Color::Indexed(index) => [crate::vterm::pen::VTERM_COLOR_INDEXED, index, 0, 0],
            native::Color::Rgb([r, g, b]) => [0, r, g, b],
        },
    }
}

fn cursor_shape(native: u32) -> i32 {
    match native {
        0 => VTERM_PROP_CURSORSHAPE_BAR_LEFT,
        2 => VTERM_PROP_CURSORSHAPE_UNDERLINE,
        _ => VTERM_PROP_CURSORSHAPE_BLOCK,
    }
}

pub fn vterm_new(rows: i32, cols: i32) -> VTerm {
    let mut native = GhosttyTerminal::new(
        cols.try_into().expect("terminal width"),
        rows.try_into().expect("terminal height"),
    )
    .expect("initialize libghostty-vt (see vterm/GHOSTTY.md)");
    native
        .set_identity(&vterm_primary_device_attr, b"libvterm(0.3)")
        .expect("set terminal identity");
    native
        .set_palette_all(&crate::vterm::pen::default_palette())
        .expect("set Neovim terminal palette");
    let state = native.snapshot().expect("initial Ghostty state");
    let palette = native.palette().expect("initial Ghostty palette");
    VTerm {
        native,
        state,
        palette,
        callbacks: None,
        fallbacks: None,
        selection: None,
        output: None,
        user: None,
        history_rows: 0,
        string_kind: None,
        string_bytes: Vec::new(),
        mouse_row: 0,
        mouse_col: 0,
        mouse_buttons: 0,
        theme_updates: false,
        full_damage: true,
    }
}

pub fn vterm_get_size(vt: &VTerm, rows: &mut i32, cols: &mut i32) {
    *rows = vt.state.rows.into();
    *cols = vt.state.cols.into();
}
pub fn vterm_set_size(vt: &mut VTerm, rows: i32, cols: i32) {
    let cols: u16 = cols.try_into().expect("terminal width");
    let rows: u16 = rows.try_into().expect("terminal height");
    let retained = vt
        .user
        .map_or(vt.history_rows, crate::terminal::terminal_scrollback_len);
    let reflow = vt
        .native
        .history_reflow(cols, retained)
        .expect("track Ghostty history reflow");
    if cols == vt.state.cols
        && rows > vt.state.rows
        && ((!vt.state.alternate && vt.state.cursor_y + 1 == vt.state.rows)
            || (vt.state.alternate && native::has_compatibility()))
        && let Some(user) = vt.user
    {
        // Native history may contain rows already evicted by the editor's
        // exact limit. Reveal only retained rows, then append blank space.
        // This also bounds the inactive primary screen: the alternate cursor
        // says nothing about whether the primary cursor can pull history.
        let retained = crate::terminal::terminal_scrollback_len(user);
        let pull_rows = (rows - vt.state.rows).min(retained.min(u16::MAX as usize) as u16);
        vt.native
            .resize_growth(cols, rows, pull_rows)
            .expect("resize Ghostty terminal with retained history");
    } else {
        vt.native
            .resize(cols, rows)
            .expect("resize Ghostty terminal");
    }
    if let Some(reflow) = reflow {
        // A tracked tail alone cannot describe reflow: already mirrored rows
        // may split or join, including a line crossing into the active screen.
        // Return the changed suffix before copying its new physical rows.
        let history = vt
            .native
            .snapshot()
            .expect("Ghostty resized state")
            .scrollback_rows;
        let start = if let Some(start) = reflow.start_row().expect("Ghostty reflow position") {
            let start = start as usize;
            if let Some(cb) = vt.callbacks.and_then(|c| c.sb_popline) {
                let mut cells = vec![VTermScreenCell::default(); vt.state.cols as usize];
                // A simultaneous height increase can also restore unchanged
                // rows before the suffix into the active area.
                for _ in 0..(reflow.rows + start.saturating_sub(history)).min(retained) {
                    cb(&mut cells, vt.user.as_mut());
                }
            }
            start
        } else {
            // Reflow can evict the beginning of the suffix while its old tail
            // remains tracked. Neither that tail nor the old mirror is usable.
            if vt.state.alternate
                && let Some(user) = vt.user
            {
                crate::terminal::terminal_clear_primary_scrollback(user);
            } else if let Some(cb) = vt.callbacks.and_then(|c| c.sb_clear) {
                cb(vt.user.as_mut());
            }
            0
        };
        vt.history_rows = start.min(history);
        vt.native
            .track_last_history(vt.history_rows)
            .expect("track unchanged Ghostty history");
    }
    vt.sync();
    vt.dispatch(false);
}
pub fn vterm_set_utf8(_: &mut VTerm, _: i32) {} // Ghostty always parses UTF-8.
pub fn vterm_obtain_state(vt: &mut VTerm) -> &mut VTerm {
    vt
}
pub fn vterm_obtain_screen(vt: &mut VTerm) -> &mut VTerm {
    vt
}
pub fn vterm_screen_enable_altscreen(_: &mut VTerm, _: i32) {}
pub fn vterm_screen_enable_reflow(_: &mut VTerm, _: bool) {}
pub fn vterm_screen_set_damage_merge(_: &mut VTerm, _: i32) {}
pub fn vterm_screen_set_callbacks(
    vt: &mut VTerm,
    callbacks: Option<&'static VTermScreenCallbacks>,
    user: Option<TermId>,
) {
    vt.callbacks = callbacks;
    vt.user = user;
}
pub fn vterm_screen_set_unrecognised_fallbacks(
    vt: &mut VTerm,
    fallbacks: Option<&'static VTermStateFallbacks>,
    _: Option<TermId>,
) {
    vt.fallbacks = fallbacks;
}
pub fn vterm_output_set_callback(vt: &mut VTerm, output: VTermOutputCallback, _: Option<TermId>) {
    vt.output = output;
}
pub fn vterm_state_set_selection_callbacks(
    vt: &mut VTerm,
    callbacks: Option<&'static VTermSelectionCallbacks>,
    _: Option<TermId>,
    _: usize,
) {
    vt.selection = callbacks;
}
pub fn vterm_screen_reset(vt: &mut VTerm, _: i32) {
    vt.native.reset();
    vt.full_damage = true;
    vt.sync();
    // The editor starts with an invisible cursor. Registration must publish
    // native defaults even when reset did not change the native state.
    vt.set_property(
        VTERM_PROP_CURSORVISIBLE,
        VTermValue::Boolean(vt.state.cursor_visible.into()),
    );
    vt.dispatch(false);
    vterm_screen_flush_damage(vt);
}
pub fn vterm_screen_flush_damage(vt: &mut VTerm) {
    let Some(cb) = vt.callbacks.and_then(|c| c.damage) else {
        return;
    };
    let rows = if vt.full_damage {
        Some(0..vt.state.rows)
    } else {
        vt.native.damaged_rows().expect("Ghostty damage query")
    };
    let Some(rows) = rows else {
        return;
    };
    // Only owned coordinates cross the callback. A synchronized update still
    // hands damage to the editor, which accumulates it until the hold ends.
    if cb(
        VTermRect {
            start_row: rows.start.into(),
            end_row: rows.end.into(),
            start_col: 0,
            end_col: vt.state.cols.into(),
        },
        vt.user.as_mut(),
    ) != 0
    {
        vt.native
            .clear_damage()
            .expect("acknowledge Ghostty damage");
        vt.full_damage = false;
    }
}
pub fn vterm_screen_get_cell(vt: &VTerm, pos: VTermPos, cell: &mut VTermScreenCell) -> i32 {
    if pos.row < 0
        || pos.col < 0
        || pos.row >= vt.state.rows.into()
        || pos.col >= vt.state.cols.into()
    {
        return 0;
    }
    *cell = vt.cell(pos.row as u32, pos.col as u16, false);
    1
}
pub fn vterm_state_set_palette_color(vt: &mut VTerm, index: i32, color: &VTermColor) {
    if let Ok(index) = u8::try_from(index) {
        let rgb = [color.bytes[1], color.bytes[2], color.bytes[3]];
        vt.native
            .set_palette(index, rgb)
            .expect("set Ghostty palette");
        vt.palette[index as usize] = rgb;
        vt.full_damage = true;
    }
}
pub fn vterm_state_convert_color_to_rgb(vt: &VTerm, color: &mut VTermColor) {
    if color.bytes[0] & crate::vterm::pen::VTERM_COLOR_INDEXED != 0 {
        let [r, g, b] = vt.palette[color.bytes[1] as usize];
        color.bytes = [0, r, g, b];
    }
}
pub fn vterm_state_set_termprop(
    vt: &mut VTerm,
    prop: VTermProp,
    value: &mut VTermValue<'_>,
) -> i32 {
    let mut shape = vt.state.cursor_style;
    let mut blink = vt.state.cursor_blink;
    match prop {
        VTERM_PROP_CURSORSHAPE => {
            shape = match value.number() {
                VTERM_PROP_CURSORSHAPE_BAR_LEFT => 0,
                VTERM_PROP_CURSORSHAPE_UNDERLINE => 2,
                _ => 1,
            }
        }
        VTERM_PROP_CURSORBLINK => blink = value.boolean(),
        _ => return 0,
    }
    vt.native
        .set_cursor_defaults(shape, blink)
        .expect("set Ghostty cursor");
    vt.set_property(prop, *value);
    vt.sync();
    1
}

pub fn vterm_input_write(vt: &mut VTerm, bytes: &[u8]) -> usize {
    let mut offset = 0;
    while offset < bytes.len() {
        // Update history before the next line can scroll, and preserve the
        // state at string boundaries for TermRequest's cursor snapshot.
        let rest = &bytes[offset..];
        let length = rest
            .iter()
            .enumerate()
            .find_map(|(i, b)| {
                if *b == b'\n' || *b == 0x1b || *b == 0x9b {
                    Some(i + 1)
                } else {
                    None
                }
            })
            .unwrap_or(rest.len())
            .min(4096);
        let part = &rest[..length];
        let stop = vt
            .native
            .write_until(part, native::STRING_BOUNDARIES)
            .expect("parse Ghostty stream");
        assert!(stop.consumed > 0, "Ghostty stream made no progress");
        let end = stop.reached & ((1 << 2) | (1 << 4) | (1 << 6)) != 0;
        if vt.string_kind.is_some() {
            let content = stop.consumed - usize::from(end);
            vt.string_bytes.extend_from_slice(&part[..content]);
        }
        vt.sync();
        let suppress_color_reply = end
            && vt.string_kind == Some(b']')
            && [b"4;".as_slice(), b"10;", b"11;"]
                .iter()
                .any(|prefix| vt.string_bytes.starts_with(prefix));
        vt.dispatch(suppress_color_reply);
        if end {
            vt.string_finished(stop.end);
        }
        if stop.reached & ((1 << 1) | (1 << 3) | (1 << 5)) != 0 {
            vt.string_kind = Some(match stop.byte {
                0x9d => b']',
                0x90 => b'P',
                0x9f => b'_',
                b => b,
            });
            vt.string_bytes.clear();
        }
        offset += stop.consumed;
    }
    bytes.len()
}

fn mods(value: VTermModifier) -> u16 {
    ((value & 1) | ((value & 2) << 1) | ((value & 4) >> 1)) as u16
}

pub fn vterm_keyboard_key(vt: &mut VTerm, key: VTermKey, modifiers: VTermModifier) {
    use crate::vterm::keyboard::*;
    let key = match key {
        VTERM_KEY_ENTER => 58,
        VTERM_KEY_TAB => 64,
        VTERM_KEY_BACKSPACE => 53,
        4 => 120,
        5 => 78,
        6 => 75,
        7 => 76,
        8 => 77,
        9 => 72,
        10 => 68,
        11 => 71,
        12 => 69,
        13 => 74,
        14 => 73,
        k if k > VTERM_KEY_FUNCTION_0 && k <= VTERM_KEY_FUNCTION_0 + 25 => {
            (120 + k - VTERM_KEY_FUNCTION_0) as u32
        }
        k if (VTERM_KEY_KP_0..VTERM_KEY_KP_0 + 18).contains(&k) => [
            80, 81, 82, 83, 84, 85, 86, 87, 88, 89, 104, 90, 94, 107, 95, 96, 97, 98,
        ][(k - VTERM_KEY_KP_0) as usize],
        _ => return,
    };
    let bytes = vt
        .native
        .encode_key(key, mods(modifiers), "", 0)
        .expect("Ghostty keyboard encoding");
    vt.emit(&bytes);
}
pub fn vterm_keyboard_unichar(vt: &mut VTerm, cp: u32, modifiers: VTermModifier) {
    let Some(ch) = char::from_u32(cp) else {
        return;
    };
    let mut bytes = [0; 4];
    let text = ch.encode_utf8(&mut bytes);
    let key = match ch {
        'a'..='z' => 20 + cp - 'a' as u32,
        'A'..='Z' => 20 + cp - 'A' as u32,
        '0'..='9' => 6 + cp - '0' as u32,
        ' ' => 63,
        '`' | '~' => 1,
        '\\' | '|' => 2,
        '[' | '{' => 3,
        ']' | '}' => 4,
        ',' | '<' => 5,
        '=' | '+' => 16,
        '-' | '_' => 46,
        '.' | '>' => 47,
        '\'' | '"' => 48,
        ';' | ':' => 49,
        '/' | '?' => 50,
        _ => 0,
    };
    let bytes = vt
        .native
        .encode_key(key, mods(modifiers), text, ch.to_ascii_lowercase() as u32)
        .expect("Ghostty text encoding");
    vt.emit(&bytes);
}
pub fn vterm_keyboard_start_paste(vt: &mut VTerm) {
    if vt.native.mode(2004, true).unwrap_or(false) {
        vt.emit(b"\x1b[200~");
    }
}
pub fn vterm_keyboard_end_paste(vt: &mut VTerm) {
    if vt.native.mode(2004, true).unwrap_or(false) {
        vt.emit(b"\x1b[201~");
    }
}
pub fn vterm_state_focus_in(vt: &mut VTerm) {
    if vt.native.mode(1004, true).unwrap_or(false) {
        vt.emit(b"\x1b[I");
    }
}
pub fn vterm_state_focus_out(vt: &mut VTerm) {
    if vt.native.mode(1004, true).unwrap_or(false) {
        vt.emit(b"\x1b[O");
    }
}
pub fn vterm_mouse_move(vt: &mut VTerm, row: i32, col: i32, modifiers: VTermModifier) {
    if (row, col) == (vt.mouse_row, vt.mouse_col) {
        return;
    }
    vt.mouse_row = row;
    vt.mouse_col = col;
    let button = if vt.mouse_buttons == 0 {
        None
    } else {
        // Keep libvterm's button priority; Ghostty numbers middle and right
        // differently. Motion must identify the held button for drag reports.
        Some(match vt.mouse_buttons.trailing_zeros() + 1 {
            2 => 3,
            3 => 2,
            button => button,
        })
    };
    let bytes = vt
        .native
        .encode_mouse(
            2,
            button,
            row.clamp(0, u16::MAX as i32) as u16,
            col.clamp(0, u16::MAX as i32) as u16,
            mods(modifiers),
            vt.mouse_buttons != 0,
        )
        .expect("Ghostty mouse motion");
    vt.emit(&bytes);
}
pub fn vterm_mouse_button(vt: &mut VTerm, button: i32, pressed: bool, modifiers: VTermModifier) {
    if !(1..=9).contains(&button) {
        return;
    }
    if matches!(button, 1..=3 | 8..=9) {
        let previous = vt.mouse_buttons;
        let mask = 1 << (button - 1);
        if pressed {
            vt.mouse_buttons |= mask;
        } else {
            vt.mouse_buttons &= !mask;
        }
        // Nero calls this for both a button press and every subsequent drag.
        // Wheel events have no matching release and never become held buttons.
        if vt.mouse_buttons == previous {
            return;
        }
    }
    let button = match button {
        2 => 3,
        3 => 2,
        button => button as u32,
    };
    let bytes = vt
        .native
        .encode_mouse(
            u32::from(!pressed),
            Some(button),
            vt.mouse_row.clamp(0, u16::MAX as i32) as u16,
            vt.mouse_col.clamp(0, u16::MAX as i32) as u16,
            mods(modifiers),
            vt.mouse_buttons != 0,
        )
        .expect("Ghostty mouse button");
    vt.emit(&bytes);
}

#[cfg(test)]
mod damage_tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    thread_local! {
        static DAMAGE: RefCell<Vec<(i32, i32, i32, i32)>> = const { RefCell::new(Vec::new()) };
        static ACCEPT_DAMAGE: Cell<bool> = const { Cell::new(true) };
    }

    fn record_damage(rect: VTermRect, _: Option<&mut TermId>) -> i32 {
        DAMAGE.with_borrow_mut(|damage| {
            damage.push((rect.start_row, rect.end_row, rect.start_col, rect.end_col));
        });
        ACCEPT_DAMAGE.get().into()
    }

    static CALLBACKS: VTermScreenCallbacks = VTermScreenCallbacks {
        damage: Some(record_damage),
        moverect: None,
        movecursor: None,
        settermprop: None,
        bell: None,
        resize: None,
        theme: None,
        sb_pushline: None,
        sb_popline: None,
        sb_clear: None,
    };

    fn take_damage() -> Vec<(i32, i32, i32, i32)> {
        DAMAGE.with_borrow_mut(std::mem::take)
    }

    fn terminal() -> VTerm {
        ACCEPT_DAMAGE.set(true);
        take_damage();
        let mut vt = vterm_new(5, 12);
        vterm_screen_set_callbacks(&mut vt, Some(&CALLBACKS), None);
        vterm_screen_reset(&mut vt, 1);
        assert_eq!(take_damage(), vec![(0, 5, 0, 12)]);
        // Native cursor movement conservatively dirties its old row. Start
        // the local-update tests with the cursor already on the target row.
        vterm_input_write(&mut vt, b"\x1b[2;1H");
        vterm_screen_flush_damage(&mut vt);
        take_damage();
        vt
    }

    #[test]
    fn local_updates_damage_only_affected_rows_and_empty_flushes_do_nothing() {
        let mut vt = terminal();
        vterm_screen_flush_damage(&mut vt);
        assert!(take_damage().is_empty());

        vterm_input_write(&mut vt, b"\x1b[2;1Hone");
        vterm_screen_flush_damage(&mut vt);
        assert_eq!(take_damage(), vec![(1, 2, 0, 12)]);
        vterm_screen_flush_damage(&mut vt);
        assert!(take_damage().is_empty());

        vterm_input_write(&mut vt, b"\x1b]2;title\x07");
        vterm_screen_flush_damage(&mut vt);
        assert!(take_damage().is_empty());
    }

    #[test]
    fn multiple_parser_updates_and_unaccepted_damage_survive_until_flush() {
        let mut vt = terminal();
        vterm_input_write(&mut vt, b"\x1b[2;1Hone\x1b[4;1Htwo");
        ACCEPT_DAMAGE.set(false);
        vterm_screen_flush_damage(&mut vt);
        assert_eq!(take_damage(), vec![(1, 4, 0, 12)]);
        vterm_input_write(&mut vt, b"\x1b]2;title\x07");
        ACCEPT_DAMAGE.set(true);
        vterm_screen_flush_damage(&mut vt);
        assert_eq!(take_damage(), vec![(1, 4, 0, 12)]);
        vterm_screen_flush_damage(&mut vt);
        assert!(take_damage().is_empty());
    }

    #[test]
    fn full_invalidations_survive_later_partial_parser_updates() {
        let mut vt = terminal();
        for bytes in [
            b"\x1b[?1049h\x1b[3;1Hx".as_slice(),
            b"\x1b[?1049l\x1b[3;1Hy",
            b"\x1b]4;1;rgb:12/34/56\x07\x1b[3;1Hz",
            b"\x1bc\x1b[3;1Hr",
        ] {
            vterm_input_write(&mut vt, bytes);
            vterm_screen_flush_damage(&mut vt);
            assert_eq!(take_damage(), vec![(0, 5, 0, 12)]);
        }
        vterm_set_size(&mut vt, 6, 14);
        vterm_input_write(&mut vt, b"\x1b[3;1Hs");
        vterm_screen_flush_damage(&mut vt);
        assert_eq!(take_damage(), vec![(0, 6, 0, 14)]);

        vterm_state_set_palette_color(
            &mut vt,
            1,
            &VTermColor {
                bytes: [0, 56, 34, 12],
            },
        );
        // An editor palette setter does not need another input write before
        // the next flush can invalidate the displayed indexed colors.
        vterm_screen_flush_damage(&mut vt);
        assert_eq!(take_damage(), vec![(0, 6, 0, 14)]);
    }

    #[test]
    fn synchronized_output_still_hands_each_changed_interval_to_the_editor() {
        let mut vt = terminal();
        vterm_input_write(&mut vt, b"\x1b[?2026h\x1b[2;1Hone");
        vterm_screen_flush_damage(&mut vt);
        assert_eq!(take_damage(), vec![(1, 2, 0, 12)]);
        vterm_input_write(&mut vt, b"\x1b[4;1Htwo");
        vterm_screen_flush_damage(&mut vt);
        assert_eq!(take_damage(), vec![(1, 4, 0, 12)]);
        vterm_input_write(&mut vt, b"\x1b[?2026l");
        vterm_screen_flush_damage(&mut vt);
        assert!(take_damage().is_empty());
    }
}

#[cfg(test)]
mod mouse_tests {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    }

    fn record_output(bytes: &[u8], _: Option<&mut TermId>) {
        OUTPUT.with_borrow_mut(|output| output.extend_from_slice(bytes));
    }

    fn take_output() -> Vec<u8> {
        OUTPUT.with_borrow_mut(std::mem::take)
    }

    fn terminal() -> VTerm {
        let mut vt = vterm_new(5, 20);
        vterm_output_set_callback(&mut vt, Some(record_output), None);
        vterm_input_write(&mut vt, b"\x1b[?1002h\x1b[?1006h");
        take_output();
        vt
    }

    #[test]
    fn drag_identifies_button_without_repeating_press() {
        let mut vt = terminal();
        vterm_mouse_button(&mut vt, 1, true, 0);
        vterm_mouse_move(&mut vt, 1, 2, 0);
        vterm_mouse_button(&mut vt, 1, true, 0);
        vterm_mouse_button(&mut vt, 1, false, 0);
        vterm_mouse_move(&mut vt, 2, 3, 0);
        assert_eq!(take_output(), b"\x1b[<0;1;1M\x1b[<32;3;2M\x1b[<0;3;2m");
    }

    #[test]
    fn wheel_does_not_hold_a_button_and_horizontal_wheel_is_encoded() {
        let mut vt = terminal();
        for button in 4..=7 {
            vterm_mouse_button(&mut vt, button, true, 0);
        }
        vterm_mouse_move(&mut vt, 1, 1, 0);
        assert_eq!(vt.mouse_buttons, 0);
        assert_eq!(
            take_output(),
            b"\x1b[<64;1;1M\x1b[<65;1;1M\x1b[<66;1;1M\x1b[<67;1;1M"
        );
    }

    #[test]
    fn side_button_tracks_press_drag_and_release() {
        let mut vt = terminal();
        vterm_mouse_button(&mut vt, 8, true, 0);
        vterm_mouse_move(&mut vt, 1, 2, 0);
        vterm_mouse_button(&mut vt, 8, false, 0);
        assert_eq!(take_output(), b"\x1b[<128;1;1M\x1b[<160;3;2M\x1b[<128;3;2m");
    }
}
