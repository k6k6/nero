//! Owned, main-thread-only binding to the official libghostty-vt 1.1+ C ABI.
//!
//! Native callbacks only copy effects into an owned queue or answer pure
//! read-only queries. No callback re-enters the editor, and no native grid
//! pointer or borrowed string escapes this module's lifetime bounds.

use std::cell::{Cell as ScalarCell, RefCell};
use std::ffi::{CStr, c_char, c_void};
use std::marker::PhantomData;
use std::ops::Range;
use std::ptr::{self, NonNull};
use std::rc::Rc;
use std::sync::atomic::{AtomicI32, Ordering};

/// Whether to include OSC 52/clipboard support in Ghostty's DA1 response.
/// Functional tests toggle this via LuaJIT `ffi.C.terminal_da_clipboard` to
/// force the runtime OSC 52 detection path to fall back to XTGETTCAP.
#[unsafe(no_mangle)]
pub static terminal_da_clipboard: AtomicI32 = AtomicI32::new(1);

/// Official libghostty-vt 1.1 C ABI constants (matching `<ghostty/vt/*.h>`).
#[allow(dead_code)]
pub mod abi {
    // GhosttyResult
    pub const RESULT_SUCCESS: i32 = 0;
    pub const RESULT_OUT_OF_MEMORY: i32 = -1;
    pub const RESULT_INVALID_VALUE: i32 = -2;
    pub const RESULT_OUT_OF_SPACE: i32 = -3;
    pub const RESULT_NO_VALUE: i32 = -4;
    pub const RESULT_IO_ERROR: i32 = -5;
    pub const RESULT_LIMIT_EXCEEDED: i32 = -6;
    pub const RESULT_REJECTED: i32 = -7;
    pub const RESULT_UNSUPPORTED: i32 = -8;

    // GhosttyTerminalOption
    pub const TERMINAL_OPT_USERDATA: u32 = 1;
    pub const TERMINAL_OPT_WRITE_PTY: u32 = 2;
    pub const TERMINAL_OPT_BELL: u32 = 3;
    pub const TERMINAL_OPT_XTVERSION: u32 = 5;
    pub const TERMINAL_OPT_TITLE_CHANGED: u32 = 6;
    pub const TERMINAL_OPT_COLOR_SCHEME: u32 = 8;
    pub const TERMINAL_OPT_DEVICE_ATTRIBUTES: u32 = 9;
    pub const TERMINAL_OPT_COLOR_FOREGROUND: u32 = 12;
    pub const TERMINAL_OPT_COLOR_BACKGROUND: u32 = 13;
    pub const TERMINAL_OPT_COLOR_CURSOR: u32 = 14;
    pub const TERMINAL_OPT_COLOR_PALETTE: u32 = 15;
    pub const TERMINAL_OPT_KITTY_IMAGE_STORAGE_LIMIT: u32 = 16;
    pub const TERMINAL_OPT_DEFAULT_CURSOR_STYLE: u32 = 23;
    pub const TERMINAL_OPT_DEFAULT_CURSOR_BLINK: u32 = 24;
    pub const TERMINAL_OPT_CLIPBOARD_WRITE: u32 = 27;
    pub const TERMINAL_OPT_SCROLLBACK_MAX_BYTES: u32 = 28;
    pub const TERMINAL_OPT_SCROLLBACK_MAX_LINES: u32 = 29;
    pub const TERMINAL_OPT_MODE_DEFAULT: u32 = 34;
    pub const TERMINAL_OPT_CLIPBOARD_READ: u32 = 39;
    pub const TERMINAL_OPT_RENDER_HOLD: u32 = 42;

    // GhosttyTerminalData
    pub const TERMINAL_DATA_COLS: u32 = 1;
    pub const TERMINAL_DATA_ROWS: u32 = 2;
    pub const TERMINAL_DATA_CURSOR_X: u32 = 3;
    pub const TERMINAL_DATA_CURSOR_Y: u32 = 4;
    pub const TERMINAL_DATA_ACTIVE_SCREEN: u32 = 6;
    pub const TERMINAL_DATA_MOUSE_TRACKING: u32 = 11;
    pub const TERMINAL_DATA_TITLE: u32 = 12;
    pub const TERMINAL_DATA_SCROLLBACK_ROWS: u32 = 15;
    pub const TERMINAL_DATA_COLOR_PALETTE_DEFAULT: u32 = 25;
    pub const TERMINAL_DATA_MODE: u32 = 37;
    pub const TERMINAL_DATA_MEMORY_USAGE: u32 = 42;

    // GhosttyTerminalScreen
    pub const TERMINAL_SCREEN_PRIMARY: u32 = 0;
    pub const TERMINAL_SCREEN_ALTERNATE: u32 = 1;

    // GhosttyTerminalBoundary
    pub const BOUNDARY_APC_START: u32 = 1 << 1;
    pub const BOUNDARY_APC_END: u32 = 1 << 2;
    pub const BOUNDARY_DCS_START: u32 = 1 << 3;
    pub const BOUNDARY_DCS_END: u32 = 1 << 4;
    pub const BOUNDARY_OSC_START: u32 = 1 << 5;
    pub const BOUNDARY_OSC_END: u32 = 1 << 6;
    pub const TERMREQUEST_START: u32 = BOUNDARY_OSC_START | BOUNDARY_DCS_START | BOUNDARY_APC_START;
    pub const TERMREQUEST_END: u32 = BOUNDARY_OSC_END | BOUNDARY_DCS_END | BOUNDARY_APC_END;

    // GhosttyTerminalStringEnd
    pub const STRING_END_CANCELLED: u32 = 2;
    pub const STRING_END_ABORTED: u32 = 3;
    pub const STRING_END_BEL: u32 = 4;

    // GhosttyTerminalScrollViewportTag
    pub const SCROLL_VIEWPORT_BOTTOM: u32 = 1;
    pub const SCROLL_VIEWPORT_ROW: u32 = 3;

    // GhosttyPointTag
    pub const POINT_TAG_ACTIVE: u32 = 0;
    pub const POINT_TAG_SCREEN: u32 = 2;

    // GhosttyMode (DEC private modes have bit 15 clear; ANSI modes have bit 15 set)
    pub const fn mode_new(value: u16, ansi: bool) -> u16 {
        (value & 0x7FFF) | ((ansi as u16) << 15)
    }
    pub const MODE_MOUSE_EVENT_X10: u16 = mode_new(9, false);
    pub const MODE_MOUSE_EVENT_NORMAL: u16 = mode_new(1000, false);
    pub const MODE_MOUSE_EVENT_BUTTON: u16 = mode_new(1002, false);
    pub const MODE_MOUSE_EVENT_ANY: u16 = mode_new(1003, false);
    pub const MODE_FOCUS_EVENT: u16 = mode_new(1004, false);
    pub const MODE_MOUSE_FORMAT_UTF8: u16 = mode_new(1005, false);
    pub const MODE_MOUSE_FORMAT_SGR: u16 = mode_new(1006, false);
    pub const MODE_MOUSE_FORMAT_URXVT: u16 = mode_new(1015, false);
    pub const MODE_MOUSE_FORMAT_SGR_PIXELS: u16 = mode_new(1016, false);
    pub const MODE_BRACKETED_PASTE: u16 = mode_new(2004, false);
    pub const MODE_GRAPHEME_CLUSTER: u16 = mode_new(2027, false);
    pub const MODE_REPORT_COLOR_SCHEME: u16 = mode_new(2031, false);

    // GhosttyCursorStyle
    pub const CURSOR_STYLE_BAR: u32 = 0;
    pub const CURSOR_STYLE_BLOCK: u32 = 1;
    pub const CURSOR_STYLE_UNDERLINE: u32 = 2;
    pub const CURSOR_STYLE_BLOCK_HOLLOW: u32 = 3;

    // GhosttyColorScheme
    pub const COLOR_SCHEME_LIGHT: u32 = 0;
    pub const COLOR_SCHEME_DARK: u32 = 1;

    // GhosttyFocusEvent
    pub const FOCUS_GAINED: u32 = 0;
    pub const FOCUS_LOST: u32 = 1;

    // Device Attributes (device.h)
    pub const DA_CONFORMANCE_VT220: u16 = 62;
    pub const DA_FEATURE_ANSI_COLOR: u16 = 22;
    pub const DA_FEATURE_CLIPBOARD: u16 = 52;
    pub const DA_DEVICE_TYPE_VT220: u16 = 1;

    // GhosttyStyleColorTag
    pub const STYLE_COLOR_NONE: u8 = 0;
    pub const STYLE_COLOR_PALETTE: u8 = 1;
    pub const STYLE_COLOR_RGB: u8 = 2;

    // GhosttyStyleFlags
    pub const STYLE_FLAG_BOLD: u16 = 1 << 0;
    pub const STYLE_FLAG_ITALIC: u16 = 1 << 1;
    pub const STYLE_FLAG_FAINT: u16 = 1 << 2;
    pub const STYLE_FLAG_BLINK: u16 = 1 << 3;
    pub const STYLE_FLAG_INVERSE: u16 = 1 << 4;
    pub const STYLE_FLAG_INVISIBLE: u16 = 1 << 5;
    pub const STYLE_FLAG_STRIKETHROUGH: u16 = 1 << 6;
    pub const STYLE_FLAG_OVERLINE: u16 = 1 << 7;
    pub const STYLE_UNDERLINE_SHIFT: u16 = 8;
    pub const STYLE_UNDERLINE_MASK: u16 = 0x7 << STYLE_UNDERLINE_SHIFT;

    // GhosttySgrUnderline
    pub const SGR_UNDERLINE_NONE: u16 = 0;
    pub const SGR_UNDERLINE_SINGLE: u16 = 1;
    pub const SGR_UNDERLINE_DOUBLE: u16 = 2;
    pub const SGR_UNDERLINE_CURLY: u16 = 3;
    pub const SGR_UNDERLINE_DOTTED: u16 = 4;
    pub const SGR_UNDERLINE_DASHED: u16 = 5;

    // GhosttyCellContentTag
    pub const CELL_CONTENT_CODEPOINT: u32 = 0;
    pub const CELL_CONTENT_BG_COLOR_PALETTE: u32 = 2;
    pub const CELL_CONTENT_BG_COLOR_RGB: u32 = 3;

    // GhosttyCellWide
    pub const CELL_WIDE_NARROW: u32 = 0;
    pub const CELL_WIDE_WIDE: u32 = 1;
    pub const CELL_WIDE_SPACER_TAIL: u32 = 2;

    // GhosttyCellData
    pub const CELL_DATA_CONTENT_TAG: u32 = 2;
    pub const CELL_DATA_WIDE: u32 = 3;
    pub const CELL_DATA_HAS_HYPERLINK: u32 = 7;
    pub const CELL_DATA_COLOR_PALETTE: u32 = 10;
    pub const CELL_DATA_COLOR_RGB: u32 = 11;

    // GhosttyRenderStateData
    pub const RENDER_STATE_DATA_ROW_ITERATOR: u32 = 4;
    pub const RENDER_STATE_DATA_CURSOR: u32 = 18;
    pub const RENDER_STATE_DATA_COLORS: u32 = 19;

    // GhosttyRenderStateRowData / GhosttyRowData
    pub const RENDER_STATE_ROW_DATA_RAW: u32 = 2;
    pub const RENDER_STATE_ROW_DATA_CELLS: u32 = 3;
    pub const ROW_DATA_WRAP: u32 = 1;

    // GhosttyRenderStateRowCellsData
    pub const RENDER_STATE_ROW_CELLS_DATA_RAW: u32 = 1;
    pub const RENDER_STATE_ROW_CELLS_DATA_STYLE: u32 = 2;
    pub const RENDER_STATE_ROW_CELLS_DATA_HAS_STYLING: u32 = 8;
    pub const RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_UTF8: u32 = 9;

    // GhosttyClipboardLocation & GhosttyClipboardWriteResult
    pub const CLIPBOARD_LOCATION_PRIMARY: u32 = 2;
    pub const CLIPBOARD_WRITE_RESULT_SUCCESS: u32 = 0;

    // GhosttyBuildInfo
    pub const BUILD_INFO_KITTY_GRAPHICS: u32 = 2;

    // GhosttyKeyAction & GhosttyMods
    pub const KEY_ACTION_PRESS: u32 = 1;
    pub const MODS_SHIFT: u16 = 1 << 0;
    pub const MODS_CTRL: u16 = 1 << 1;
    pub const MODS_ALT: u16 = 1 << 2;
    pub const MODS_SUPER: u16 = 1 << 3;

    // GhosttyKeyEncoderOption & GhosttyOptionAsAlt
    pub const KEY_ENCODER_OPT_MACOS_OPTION_AS_ALT: u32 = 7;
    pub const OPTION_AS_ALT_TRUE: u32 = 1;

    // GhosttyKey (W3C UI Events code)
    pub const KEY_UNIDENTIFIED: u32 = 0;
    pub const KEY_BACKSPACE: u32 = 53;
    pub const KEY_ENTER: u32 = 58;
    pub const KEY_TAB: u32 = 64;
    pub const KEY_DELETE: u32 = 68;
    pub const KEY_END: u32 = 69;
    pub const KEY_HOME: u32 = 71;
    pub const KEY_INSERT: u32 = 72;
    pub const KEY_PAGE_DOWN: u32 = 73;
    pub const KEY_PAGE_UP: u32 = 74;
    pub const KEY_ARROW_DOWN: u32 = 75;
    pub const KEY_ARROW_LEFT: u32 = 76;
    pub const KEY_ARROW_RIGHT: u32 = 77;
    pub const KEY_ARROW_UP: u32 = 78;
    pub const KEY_NUMPAD_0: u32 = 80;
    pub const KEY_NUMPAD_1: u32 = 81;
    pub const KEY_NUMPAD_2: u32 = 82;
    pub const KEY_NUMPAD_3: u32 = 83;
    pub const KEY_NUMPAD_4: u32 = 84;
    pub const KEY_NUMPAD_5: u32 = 85;
    pub const KEY_NUMPAD_6: u32 = 86;
    pub const KEY_NUMPAD_7: u32 = 87;
    pub const KEY_NUMPAD_8: u32 = 88;
    pub const KEY_NUMPAD_9: u32 = 89;
    pub const KEY_NUMPAD_ADD: u32 = 90;
    pub const KEY_NUMPAD_COMMA: u32 = 94;
    pub const KEY_NUMPAD_DECIMAL: u32 = 95;
    pub const KEY_NUMPAD_DIVIDE: u32 = 96;
    pub const KEY_NUMPAD_ENTER: u32 = 97;
    pub const KEY_NUMPAD_EQUAL: u32 = 98;
    pub const KEY_NUMPAD_MULTIPLY: u32 = 104;
    pub const KEY_NUMPAD_SUBTRACT: u32 = 107;
    pub const KEY_ESCAPE: u32 = 120;
    pub const KEY_F1: u32 = 121;
    pub const KEY_F2: u32 = 122;
    pub const KEY_F3: u32 = 123;
    pub const KEY_F4: u32 = 124;
    pub const KEY_F5: u32 = 125;
    pub const KEY_F6: u32 = 126;
    pub const KEY_F7: u32 = 127;
    pub const KEY_F8: u32 = 128;
    pub const KEY_F9: u32 = 129;
    pub const KEY_F10: u32 = 130;
    pub const KEY_F11: u32 = 131;
    pub const KEY_F12: u32 = 132;
    pub const KEY_F13: u32 = 133;
    pub const KEY_F14: u32 = 134;
    pub const KEY_F15: u32 = 135;
    pub const KEY_F16: u32 = 136;
    pub const KEY_F17: u32 = 137;
    pub const KEY_F18: u32 = 138;
    pub const KEY_F19: u32 = 139;
    pub const KEY_F20: u32 = 140;
    pub const KEY_F21: u32 = 141;
    pub const KEY_F22: u32 = 142;
    pub const KEY_F23: u32 = 143;
    pub const KEY_F24: u32 = 144;
    pub const KEY_F25: u32 = 145;

    // GhosttyMouseAction
    pub const MOUSE_ACTION_PRESS: u32 = 0;
    pub const MOUSE_ACTION_RELEASE: u32 = 1;
    pub const MOUSE_ACTION_MOTION: u32 = 2;

    // GhosttyMouseButton
    pub const MOUSE_BUTTON_UNKNOWN: u32 = 0;
    pub const MOUSE_BUTTON_LEFT: u32 = 1;
    pub const MOUSE_BUTTON_RIGHT: u32 = 2;
    pub const MOUSE_BUTTON_MIDDLE: u32 = 3;
    pub const MOUSE_BUTTON_FOUR: u32 = 4;
    pub const MOUSE_BUTTON_FIVE: u32 = 5;
    pub const MOUSE_BUTTON_SIX: u32 = 6;
    pub const MOUSE_BUTTON_SEVEN: u32 = 7;
    pub const MOUSE_BUTTON_EIGHT: u32 = 8;
    pub const MOUSE_BUTTON_NINE: u32 = 9;
    pub const MOUSE_BUTTON_TEN: u32 = 10;
    pub const MOUSE_BUTTON_ELEVEN: u32 = 11;

    // GhosttyMouseEncoderOption
    pub const MOUSE_ENCODER_OPT_SIZE: u32 = 3;
    pub const MOUSE_ENCODER_OPT_ANY_BUTTON_PRESSED: u32 = 4;
    pub const MOUSE_ENCODER_OPT_TRACK_LAST_CELL: u32 = 5;

    pub const MOUSE_TRACKING_MODES: [u16; 8] = [
        MODE_MOUSE_EVENT_X10,
        MODE_MOUSE_EVENT_NORMAL,
        MODE_MOUSE_EVENT_BUTTON,
        MODE_MOUSE_EVENT_ANY,
        MODE_MOUSE_FORMAT_UTF8,
        MODE_MOUSE_FORMAT_SGR,
        MODE_MOUSE_FORMAT_URXVT,
        MODE_MOUSE_FORMAT_SGR_PIXELS,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error(pub i32);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0 == -1000 {
            return f.write_str("incompatible libghostty-vt ABI (requires >= 1.1.0, < 2.0.0)");
        }
        write!(f, "libghostty-vt error {}", self.0)
    }
}

impl std::error::Error for Error {}

fn check(result: i32) -> Result<(), Error> {
    if result == abi::RESULT_SUCCESS {
        Ok(())
    } else {
        Err(Error(result))
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    #[inline]
    pub const fn to_rgb_i32(self) -> i32 {
        ((self.r as i32) << 16) | ((self.g as i32) << 8) | (self.b as i32)
    }

    #[inline]
    pub const fn from_rgb_i32(value: i32) -> Self {
        Self {
            r: ((value >> 16) & 0xff) as u8,
            g: ((value >> 8) & 0xff) as u8,
            b: (value & 0xff) as u8,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Color {
    #[default]
    Default,
    Indexed(u8),
    Rgb([u8; 3]),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Style {
    pub fg: Color,
    pub bg: Color,
    pub underline: Color,
    /// Bits 0..7: `abi::STYLE_FLAG_*`. Bits 8..10: `abi::SGR_UNDERLINE_*`.
    pub flags: u16,
}

impl Style {
    #[inline]
    pub const fn underline_style(self) -> u16 {
        (self.flags & abi::STYLE_UNDERLINE_MASK) >> abi::STYLE_UNDERLINE_SHIFT
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Output(Vec<u8>),
    Bell,
    Title(Vec<u8>),
    /// Selection: `abi::CLIPBOARD_LOCATION_*`.
    Clipboard {
        selection: u32,
        data: Vec<u8>,
    },
    RenderHold(bool),
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct WriteStop {
    size: usize,
    pub consumed: usize,
    pub reached: u32,
    pub kind: u32,
    pub introducer: u32,
    pub end: u32,
    pub byte: u8,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct RenderStateCursor {
    size: usize,
    pub viewport_has_value: bool,
    pub viewport_x: u16,
    pub viewport_y: u16,
    pub wide_tail: bool,
    pub visible: bool,
    pub blinking: bool,
    pub password_input: bool,
    pub visual_style: u32,
}

impl Default for RenderStateCursor {
    fn default() -> Self {
        Self {
            size: size_of::<Self>(),
            viewport_has_value: false,
            viewport_x: 0,
            viewport_y: 0,
            wide_tail: false,
            visible: false,
            blinking: false,
            password_input: false,
            visual_style: abi::CURSOR_STYLE_BLOCK,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RenderStateColors {
    size: usize,
    pub background: Rgb,
    pub foreground: Rgb,
    pub cursor: Rgb,
    pub cursor_has_value: bool,
    pub palette: [Rgb; 256],
}

impl Default for RenderStateColors {
    fn default() -> Self {
        Self {
            size: size_of::<Self>(),
            background: Rgb::default(),
            foreground: Rgb::default(),
            cursor: Rgb::default(),
            cursor_has_value: false,
            palette: [Rgb::default(); 256],
        }
    }
}

/// Result of a single render-state refresh pass.
#[derive(Debug, Clone)]
pub struct RenderUpdate {
    pub cursor: RenderStateCursor,
    pub in_altscreen: bool,
    pub dirty_rows: Option<Range<u16>>,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct TerminalMemoryUsage {
    size: usize,
    pub compression_supported: bool,
    pub primary_pages: u64,
    pub primary_virtual_bytes: u64,
    pub primary_resident_bytes: u64,
    pub primary_compressed_pages: u64,
    pub primary_compressed_bytes: u64,
    pub primary_image_bytes: u64,
    pub alternate_pages: u64,
    pub alternate_virtual_bytes: u64,
    pub alternate_resident_bytes: u64,
    pub alternate_compressed_pages: u64,
    pub alternate_compressed_bytes: u64,
    pub alternate_image_bytes: u64,
}

impl Default for TerminalMemoryUsage {
    fn default() -> Self {
        Self {
            size: size_of::<Self>(),
            compression_supported: false,
            primary_pages: 0,
            primary_virtual_bytes: 0,
            primary_resident_bytes: 0,
            primary_compressed_pages: 0,
            primary_compressed_bytes: 0,
            primary_image_bytes: 0,
            alternate_pages: 0,
            alternate_virtual_bytes: 0,
            alternate_resident_bytes: 0,
            alternate_compressed_pages: 0,
            alternate_compressed_bytes: 0,
            alternate_image_bytes: 0,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PointCoordinate {
    pub x: u16,
    pub y: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
union PointValue {
    coordinate: PointCoordinate,
    padding: [u64; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Point {
    tag: u32,
    value: PointValue,
}

impl Point {
    #[inline]
    pub const fn active(x: u16, y: u32) -> Self {
        Self::new(abi::POINT_TAG_ACTIVE, x, y)
    }

    #[inline]
    pub const fn screen(x: u16, y: u32) -> Self {
        Self::new(abi::POINT_TAG_SCREEN, x, y)
    }

    #[inline]
    pub const fn new(tag: u32, x: u16, y: u32) -> Self {
        Self {
            tag,
            value: PointValue {
                coordinate: PointCoordinate { x, y },
            },
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
union ScrollViewportValue {
    delta: isize,
    row: usize,
    padding: [u64; 2],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ScrollViewport {
    tag: u32,
    value: ScrollViewportValue,
}

#[repr(C)]
#[derive(Default)]
struct NativeString {
    ptr: *const u8,
    len: usize,
}

impl NativeString {
    // SAFETY: only called with a live native string during its documented borrow.
    unsafe fn copy(&self) -> Vec<u8> {
        if self.len == 0 {
            Vec::new()
        } else {
            unsafe { std::slice::from_raw_parts(self.ptr, self.len) }.to_vec()
        }
    }
}

#[repr(C)]
struct NativeBuffer {
    ptr: *mut u8,
    cap: usize,
    len: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct NativeColor {
    tag: u8,
    value: [u8; 3],
}

impl NativeColor {
    fn color(self) -> Color {
        match self.tag {
            abi::STYLE_COLOR_NONE => Color::Default,
            abi::STYLE_COLOR_PALETTE => Color::Indexed(self.value[0]),
            abi::STYLE_COLOR_RGB => Color::Rgb(self.value),
            _ => unreachable!("invalid Ghostty style color"),
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct NativeStyle {
    fg: NativeColor,
    bg: NativeColor,
    underline: NativeColor,
    flags: u16,
    reserved: u16,
}

impl NativeStyle {
    fn to_style(self) -> Style {
        Style {
            fg: self.fg.color(),
            bg: self.bg.color(),
            underline: self.underline.color(),
            flags: self.flags,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RawGridRef {
    node: *mut c_void,
    x: u16,
    y: u16,
}

#[repr(C)]
struct ModeConfig {
    mode: u16,
    value: bool,
}

#[repr(C)]
struct ClipboardContent {
    mime: NativeString,
    data: NativeString,
}

#[repr(C)]
struct ClipboardWrite {
    location: u32,
    contents: *const ClipboardContent,
    contents_len: usize,
    name: NativeString,
    granted: bool,
    can_remember: bool,
    ctx: *const c_void,
    reply: unsafe extern "C" fn(*const ClipboardWrite, *const ClipboardReply),
}

#[repr(C)]
struct ClipboardReply {
    size: usize,
    result: u32,
    remember: bool,
}

#[repr(C)]
struct DevicePrimary {
    conformance_level: u16,
    features: [u16; 64],
    num_features: usize,
}

#[repr(C)]
struct DeviceSecondary {
    device_type: u16,
    firmware_version: u16,
    rom_cartridge: u16,
}

#[repr(C)]
struct DeviceAttributes {
    primary: DevicePrimary,
    secondary: DeviceSecondary,
    tertiary: u32,
}

#[derive(Default)]
struct CallbackState {
    events: RefCell<Vec<Event>>,
    color_scheme_dark: ScalarCell<Option<fn() -> bool>>,
}

#[repr(C)]
struct MousePosition {
    x: f32,
    y: f32,
}

#[repr(C)]
struct MouseSize {
    size: usize,
    screen_width: u32,
    screen_height: u32,
    cell_width: u32,
    cell_height: u32,
    padding_top: u32,
    padding_bottom: u32,
    padding_right: u32,
    padding_left: u32,
}

type Raw = *mut c_void;

pub fn kitty_graphics_available() -> Option<bool> {
    let mut available = false;
    // SAFETY: official 1.1 API writes a C bool for GHOSTTY_BUILD_INFO_KITTY_GRAPHICS.
    let res = unsafe {
        ghostty_build_info(
            abi::BUILD_INFO_KITTY_GRAPHICS,
            (&mut available as *mut bool).cast(),
        )
    };
    (res == abi::RESULT_SUCCESS).then_some(available)
}

/// The module owning the linked constructor, not a guessed pkg-config path.
#[cfg(unix)]
pub fn loaded_library_path() -> Option<std::path::PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    #[repr(C)]
    #[derive(Default)]
    struct DlInfo {
        filename: *const c_char,
        base: Raw,
        symbol_name: *const c_char,
        symbol_address: Raw,
    }
    unsafe extern "C" {
        fn dladdr(address: *const c_void, info: *mut DlInfo) -> i32;
    }
    let mut info = DlInfo::default();
    // SAFETY: dladdr writes the four native fields. The dependency retains
    // the loader's filename; copy its bytes before returning to callers.
    unsafe {
        if dladdr(
            ghostty_terminal_new as *const () as *const c_void,
            &mut info,
        ) == 0
            || info.filename.is_null()
        {
            return None;
        }
        let path = std::path::PathBuf::from(std::ffi::OsStr::from_bytes(
            CStr::from_ptr(info.filename).to_bytes(),
        ));
        Some(path.canonicalize().unwrap_or(path))
    }
}

#[cfg(windows)]
pub fn loaded_library_path() -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    unsafe extern "system" {
        fn GetModuleHandleExW(flags: u32, address: *const u16, module: *mut Raw) -> i32;
        fn GetModuleFileNameW(module: Raw, filename: *mut u16, size: u32) -> u32;
    }
    let mut module = ptr::null_mut();
    let mut name = vec![0_u16; 32768];
    // SAFETY: borrow the module containing the constructor, then copy its
    // filename into owned UTF-16 storage. No module reference is transferred.
    unsafe {
        if GetModuleHandleExW(
            4 | 2,
            ghostty_terminal_new as *const () as *const u16,
            &mut module,
        ) == 0
        {
            return None;
        }
        let len = GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) as usize;
        if len == 0 || len >= name.len() {
            return None;
        }
        Some(std::ffi::OsString::from_wide(&name[..len]).into())
    }
}

unsafe extern "C" {
    fn ghostty_version() -> *const c_char;
    fn ghostty_build_info(data: u32, out: *mut c_void) -> i32;
    fn ghostty_terminal_new(allocator: *const c_void, out: *mut Raw, cols: u16, rows: u16) -> i32;
    fn ghostty_terminal_free(terminal: Raw);
    fn ghostty_terminal_resize(terminal: Raw, cols: u16, rows: u16, width: u32, height: u32)
    -> i32;
    fn ghostty_terminal_set(terminal: Raw, option: u32, value: *const c_void) -> i32;
    fn ghostty_terminal_get(terminal: Raw, data: u32, out: *mut c_void) -> i32;
    #[cfg(test)]
    fn ghostty_terminal_vt_write(terminal: Raw, bytes: *const u8, len: usize);
    fn ghostty_terminal_vt_write_until(
        terminal: Raw,
        bytes: *const u8,
        len: usize,
        boundaries: u32,
        out: *mut WriteStop,
    ) -> i32;
    fn ghostty_terminal_scroll_viewport(terminal: Raw, behavior: ScrollViewport) -> i32;
    fn ghostty_terminal_grid_ref(terminal: Raw, point: Point, out: *mut RawGridRef) -> i32;
    fn ghostty_terminal_grid_ref_track(terminal: Raw, point: Point, out: *mut Raw) -> i32;
    fn ghostty_tracked_grid_ref_free(reference: Raw);
    #[cfg(test)]
    fn ghostty_tracked_grid_ref_has_value(reference: Raw) -> bool;
    fn ghostty_tracked_grid_ref_point(reference: Raw, tag: u32, out: *mut PointCoordinate) -> i32;
    fn ghostty_tracked_grid_ref_set(reference: Raw, terminal: Raw, point: Point) -> i32;
    fn ghostty_grid_ref_cell(grid: *const RawGridRef, out: *mut u64) -> i32;
    fn ghostty_grid_ref_style(grid: *const RawGridRef, out: *mut NativeStyle) -> i32;
    fn ghostty_grid_ref_hyperlink_uri(
        grid: *const RawGridRef,
        buf: *mut u8,
        len: usize,
        written: *mut usize,
    ) -> i32;
    fn ghostty_cell_get(cell: u64, data: u32, out: *mut c_void) -> i32;
    fn ghostty_row_get(row: u64, data: u32, out: *mut c_void) -> i32;
    fn ghostty_render_state_new(allocator: *const c_void, out: *mut Raw) -> i32;
    fn ghostty_render_state_free(state: Raw);
    fn ghostty_render_state_update(state: Raw, terminal: Raw) -> i32;
    fn ghostty_render_state_get(state: Raw, data: u32, out: *mut c_void) -> i32;
    fn ghostty_render_state_clean(state: Raw) -> i32;
    fn ghostty_render_state_row_iterator_new(allocator: *const c_void, out: *mut Raw) -> i32;
    fn ghostty_render_state_row_iterator_free(iterator: Raw);
    fn ghostty_render_state_row_iterator_next(iterator: Raw) -> bool;
    fn ghostty_render_state_row_iterator_next_dirty(iterator: Raw, y: *mut u16) -> bool;
    fn ghostty_render_state_row_get(iterator: Raw, data: u32, out: *mut c_void) -> i32;
    fn ghostty_render_state_row_cells_new(allocator: *const c_void, out: *mut Raw) -> i32;
    fn ghostty_render_state_row_cells_free(cells: Raw);
    fn ghostty_render_state_row_cells_next(cells: Raw) -> bool;
    fn ghostty_render_state_row_cells_select(cells: Raw, x: u16) -> i32;
    fn ghostty_render_state_row_cells_get(cells: Raw, data: u32, out: *mut c_void) -> i32;
    fn ghostty_focus_encode(
        event: u32,
        buf: *mut u8,
        buf_len: usize,
        out_written: *mut usize,
    ) -> i32;
    fn ghostty_key_encoder_new(allocator: *const c_void, out: *mut Raw) -> i32;
    fn ghostty_key_encoder_free(encoder: Raw);
    fn ghostty_key_encoder_set(encoder: Raw, option: u32, value: *const c_void) -> i32;
    fn ghostty_key_encoder_set_from_terminal(encoder: Raw, terminal: Raw) -> i32;
    fn ghostty_key_encoder_encode(
        encoder: Raw,
        event: Raw,
        buf: *mut u8,
        len: usize,
        written: *mut usize,
    ) -> i32;
    fn ghostty_key_event_new(allocator: *const c_void, out: *mut Raw) -> i32;
    fn ghostty_key_event_free(event: Raw);
    fn ghostty_key_event_set_action(event: Raw, action: u32) -> i32;
    fn ghostty_key_event_set_key(event: Raw, key: u32) -> i32;
    fn ghostty_key_event_set_mods(event: Raw, mods: u16) -> i32;
    fn ghostty_key_event_set_utf8(event: Raw, text: NativeString) -> i32;
    fn ghostty_key_event_set_unshifted_codepoint(event: Raw, codepoint: u32) -> i32;
    fn ghostty_mouse_encoder_new(allocator: *const c_void, out: *mut Raw) -> i32;
    fn ghostty_mouse_encoder_free(encoder: Raw);
    fn ghostty_mouse_encoder_set_from_terminal(encoder: Raw, terminal: Raw) -> i32;
    fn ghostty_mouse_encoder_set(encoder: Raw, option: u32, value: *const c_void) -> i32;
    fn ghostty_mouse_encoder_encode(
        encoder: Raw,
        event: Raw,
        buf: *mut u8,
        len: usize,
        written: *mut usize,
    ) -> i32;
    fn ghostty_mouse_event_new(allocator: *const c_void, out: *mut Raw) -> i32;
    fn ghostty_mouse_event_free(event: Raw);
    fn ghostty_mouse_event_set_action(event: Raw, action: u32) -> i32;
    fn ghostty_mouse_event_set_button(event: Raw, button: u32) -> i32;
    fn ghostty_mouse_event_clear_button(event: Raw) -> i32;
    fn ghostty_mouse_event_set_mods(event: Raw, mods: u16) -> i32;
    fn ghostty_mouse_event_set_position(event: Raw, position: MousePosition) -> i32;
}

/// A unique native owner. Failure partway through terminal construction drops
/// every earlier successful allocation through its matching destructor.
struct Handle {
    ptr: NonNull<c_void>,
    free: unsafe extern "C" fn(Raw),
}

impl Handle {
    unsafe fn create(
        new: unsafe extern "C" fn(*const c_void, *mut Raw) -> i32,
        free: unsafe extern "C" fn(Raw),
    ) -> Result<Self, Error> {
        let mut raw = ptr::null_mut();
        check(unsafe { new(ptr::null(), &mut raw) })?;
        Ok(Self {
            ptr: NonNull::new(raw).ok_or(Error(abi::RESULT_OUT_OF_MEMORY))?,
            free,
        })
    }

    #[inline]
    fn raw(&self) -> Raw {
        self.ptr.as_ptr()
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: this owner is unique and all native calls are synchronous.
        unsafe { (self.free)(self.raw()) }
    }
}

/// Owned tracked reference that follows a cell across scroll, prune, and reflow.
/// Safe to query or drop even after the owning `GhosttyTerminal` is dropped.
#[must_use]
pub struct TrackedGridRef {
    handle: Handle,
}

impl TrackedGridRef {
    #[cfg(test)]
    pub fn has_value(&self) -> bool {
        unsafe { ghostty_tracked_grid_ref_has_value(self.handle.raw()) }
    }

    pub fn point(&self, tag: u32) -> Result<Option<PointCoordinate>, Error> {
        let mut coord = PointCoordinate::default();
        let res = unsafe { ghostty_tracked_grid_ref_point(self.handle.raw(), tag, &mut coord) };
        if res == abi::RESULT_NO_VALUE {
            return Ok(None);
        }
        check(res)?;
        Ok(Some(coord))
    }

    pub fn set(&mut self, terminal: &GhosttyTerminal, point: Point) -> Result<(), Error> {
        check(unsafe {
            ghostty_tracked_grid_ref_set(self.handle.raw(), terminal.terminal.raw(), point)
        })
    }
}

/// Untracked grid reference borrowed from an immutable `&GhosttyTerminal`.
/// Rust's borrow checker ensures this cannot outlive or alias any terminal mutation.
pub struct GridRef<'a> {
    raw: RawGridRef,
    _borrow: PhantomData<&'a GhosttyTerminal>,
}

impl<'a> GridRef<'a> {
    /// Move along the same page row when the caller has already validated the row's width.
    #[inline]
    pub fn set_x(&mut self, col: u16) {
        self.raw.x = col;
    }

    #[inline]
    pub fn raw_cell(&self) -> Result<RawCell, Error> {
        let mut cell = 0u64;
        check(unsafe { ghostty_grid_ref_cell(&self.raw, &mut cell) })?;
        Ok(RawCell(cell))
    }

    #[inline]
    pub fn style(&self) -> Result<Style, Error> {
        let mut style = NativeStyle::default();
        check(unsafe { ghostty_grid_ref_style(&self.raw, &mut style) })?;
        Ok(style.to_style())
    }

    /// Copy the cell's OSC 8 hyperlink URI into a fresh owned `Vec<u8>`, or `None` if absent.
    pub fn hyperlink_uri(&self) -> Result<Option<Vec<u8>>, Error> {
        let mut len = 0usize;
        let res =
            unsafe { ghostty_grid_ref_hyperlink_uri(&self.raw, ptr::null_mut(), 0, &mut len) };
        if res == abi::RESULT_SUCCESS && len == 0 {
            return Ok(None);
        }
        if res != abi::RESULT_OUT_OF_SPACE {
            check(res)?;
        }
        let mut uri = vec![0u8; len];
        check(unsafe {
            ghostty_grid_ref_hyperlink_uri(&self.raw, uri.as_mut_ptr(), uri.len(), &mut len)
        })?;
        uri.truncate(len);
        Ok(Some(uri))
    }
}

/// Opaque packed native `GhosttyCell` value with typed query helpers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RawCell(pub u64);

impl RawCell {
    #[inline]
    pub fn wide(self) -> Result<u32, Error> {
        let mut wide = abi::CELL_WIDE_NARROW;
        check(unsafe {
            ghostty_cell_get(self.0, abi::CELL_DATA_WIDE, (&mut wide as *mut u32).cast())
        })?;
        Ok(wide)
    }

    #[inline]
    pub fn has_hyperlink(self) -> Result<bool, Error> {
        let mut has = false;
        check(unsafe {
            ghostty_cell_get(
                self.0,
                abi::CELL_DATA_HAS_HYPERLINK,
                (&mut has as *mut bool).cast(),
            )
        })?;
        Ok(has)
    }

    /// Resolve background color, falling back to content-tag bg color for bg-only cells.
    #[inline]
    pub fn resolve_bg_color(self, style_bg: Color) -> Result<Color, Error> {
        if style_bg != Color::Default {
            return Ok(style_bg);
        }
        let mut tag = abi::CELL_CONTENT_CODEPOINT;
        check(unsafe {
            ghostty_cell_get(
                self.0,
                abi::CELL_DATA_CONTENT_TAG,
                (&mut tag as *mut u32).cast(),
            )
        })?;
        match tag {
            abi::CELL_CONTENT_BG_COLOR_PALETTE => {
                let mut index = 0u8;
                check(unsafe {
                    ghostty_cell_get(
                        self.0,
                        abi::CELL_DATA_COLOR_PALETTE,
                        (&mut index as *mut u8).cast(),
                    )
                })?;
                Ok(Color::Indexed(index))
            }
            abi::CELL_CONTENT_BG_COLOR_RGB => {
                let mut rgb = [0u8; 3];
                check(unsafe {
                    ghostty_cell_get(self.0, abi::CELL_DATA_COLOR_RGB, rgb.as_mut_ptr().cast())
                })?;
                Ok(Color::Rgb(rgb))
            }
            _ => Ok(Color::Default),
        }
    }
}

/// Borrowed cursor over the cells of a single row in `GhosttyRenderState`.
/// Uses the terminal's pre-allocated `row_cells` handle with zero allocations.
pub struct RenderRowCells<'a> {
    raw: Raw,
    _borrow: PhantomData<&'a GhosttyTerminal>,
}

impl<'a> RenderRowCells<'a> {
    #[inline]
    pub fn next_cell(&mut self) -> bool {
        unsafe { ghostty_render_state_row_cells_next(self.raw) }
    }

    #[inline]
    pub fn select(&mut self, col: u16) -> Result<(), Error> {
        check(unsafe { ghostty_render_state_row_cells_select(self.raw, col) })
    }

    #[inline]
    pub fn raw_cell(&self) -> Result<RawCell, Error> {
        let mut cell = 0u64;
        check(unsafe {
            ghostty_render_state_row_cells_get(
                self.raw,
                abi::RENDER_STATE_ROW_CELLS_DATA_RAW,
                (&mut cell as *mut u64).cast(),
            )
        })?;
        Ok(RawCell(cell))
    }

    #[inline]
    pub fn style(&self) -> Result<Style, Error> {
        let mut style = NativeStyle::default();
        check(unsafe {
            ghostty_render_state_row_cells_get(
                self.raw,
                abi::RENDER_STATE_ROW_CELLS_DATA_STYLE,
                (&mut style as *mut NativeStyle).cast(),
            )
        })?;
        Ok(style.to_style())
    }

    #[inline]
    pub fn has_styling(&self) -> Result<bool, Error> {
        let mut styled = false;
        check(unsafe {
            ghostty_render_state_row_cells_get(
                self.raw,
                abi::RENDER_STATE_ROW_CELLS_DATA_HAS_STYLING,
                (&mut styled as *mut bool).cast(),
            )
        })?;
        Ok(styled)
    }

    /// Encode the current cell's full grapheme cluster as UTF-8 into `dst`.
    /// Returns `Ok(Ok(written))` on fit, or `Ok(Err(required_len))` if `dst` was too small.
    #[inline]
    pub fn graphemes_utf8(&self, dst: &mut [u8]) -> Result<Result<usize, usize>, Error> {
        let mut buf = NativeBuffer {
            ptr: dst.as_mut_ptr(),
            cap: dst.len(),
            len: 0,
        };
        let res = unsafe {
            ghostty_render_state_row_cells_get(
                self.raw,
                abi::RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_UTF8,
                (&mut buf as *mut NativeBuffer).cast(),
            )
        };
        if res == abi::RESULT_OUT_OF_SPACE {
            return Ok(Err(buf.len));
        }
        check(res)?;
        Ok(Ok(buf.len))
    }
}

/// Encode a focus gained/lost event (mode 1004) into a stack buffer.
pub fn encode_focus(gained: bool) -> Result<([u8; 4], usize), Error> {
    let mut buf = [0u8; 4];
    let mut written = 0usize;
    let event = if gained {
        abi::FOCUS_GAINED
    } else {
        abi::FOCUS_LOST
    };
    check(unsafe { ghostty_focus_encode(event, buf.as_mut_ptr(), buf.len(), &mut written) })?;
    Ok((buf, written))
}

/// All methods are synchronous. `Rc` keeps the callback allocation address-stable
/// and also makes this owner neither `Send` nor `Sync`. It outlives native teardown.
#[must_use]
pub struct GhosttyTerminal {
    terminal: Handle,
    render: Handle,
    row_iterator: Handle,
    row_cells: Handle,
    key_encoder: Handle,
    key_event: Handle,
    mouse_encoder: Handle,
    mouse_event: Handle,
    mouse_modes: Option<u32>,
    mouse_size: Option<(u16, u16)>,
    // The key event borrows UTF-8. This owned buffer keeps that borrow valid
    // across encoding and clears the pointer afterwards.
    key_text: String,
    events: Rc<CallbackState>,
}

impl GhosttyTerminal {
    pub fn version() -> String {
        // SAFETY: the library returns a static NUL-terminated version string.
        unsafe { CStr::from_ptr(ghostty_version()) }
            .to_string_lossy()
            .into_owned()
    }

    pub fn new(cols: u16, rows: u16) -> Result<Self, Error> {
        let version = Self::version();
        let mut parts = version.split(['.', '-', '+']);
        let major = parts.next().and_then(|s| s.parse::<u32>().ok());
        let minor = parts.next().and_then(|s| s.parse::<u32>().ok());
        if !matches!((major, minor), (Some(1), Some(minor)) if minor >= 1) {
            return Err(Error(-1000));
        }

        let mut raw = ptr::null_mut();
        // SAFETY: out is writable, dimensions are validated by the library.
        check(unsafe { ghostty_terminal_new(ptr::null(), &mut raw, cols, rows) })?;
        let terminal = Handle {
            ptr: NonNull::new(raw).ok_or(Error(abi::RESULT_OUT_OF_MEMORY))?,
            free: ghostty_terminal_free,
        };
        // SAFETY: each constructor/destructor pair has the documented ABI.
        let mut this = unsafe {
            Self {
                terminal,
                render: Handle::create(ghostty_render_state_new, ghostty_render_state_free)?,
                row_iterator: Handle::create(
                    ghostty_render_state_row_iterator_new,
                    ghostty_render_state_row_iterator_free,
                )?,
                row_cells: Handle::create(
                    ghostty_render_state_row_cells_new,
                    ghostty_render_state_row_cells_free,
                )?,
                key_encoder: Handle::create(ghostty_key_encoder_new, ghostty_key_encoder_free)?,
                key_event: Handle::create(ghostty_key_event_new, ghostty_key_event_free)?,
                mouse_encoder: Handle::create(
                    ghostty_mouse_encoder_new,
                    ghostty_mouse_encoder_free,
                )?,
                mouse_event: Handle::create(ghostty_mouse_event_new, ghostty_mouse_event_free)?,
                mouse_modes: None,
                mouse_size: None,
                key_text: String::new(),
                events: Rc::new(CallbackState::default()),
            }
        };

        // SAFETY: userdata and callbacks are passed by value. No callback
        // borrows the Rust wrapper itself.
        unsafe {
            check(ghostty_terminal_set(
                raw,
                abi::TERMINAL_OPT_USERDATA,
                Rc::as_ptr(&this.events).cast(),
            ))?;
            check(ghostty_terminal_set(
                raw,
                abi::TERMINAL_OPT_WRITE_PTY,
                output_callback as *const () as *const c_void,
            ))?;
            check(ghostty_terminal_set(
                raw,
                abi::TERMINAL_OPT_BELL,
                bell_callback as *const () as *const c_void,
            ))?;
            check(ghostty_terminal_set(
                raw,
                abi::TERMINAL_OPT_XTVERSION,
                xtversion_callback as *const () as *const c_void,
            ))?;
            check(ghostty_terminal_set(
                raw,
                abi::TERMINAL_OPT_TITLE_CHANGED,
                title_callback as *const () as *const c_void,
            ))?;
            check(ghostty_terminal_set(
                raw,
                abi::TERMINAL_OPT_COLOR_SCHEME,
                color_scheme_callback as *const () as *const c_void,
            ))?;
            check(ghostty_terminal_set(
                raw,
                abi::TERMINAL_OPT_DEVICE_ATTRIBUTES,
                device_callback as *const () as *const c_void,
            ))?;
            check(ghostty_terminal_set(
                raw,
                abi::TERMINAL_OPT_CLIPBOARD_WRITE,
                clipboard_write_callback as *const () as *const c_void,
            ))?;
            check(ghostty_terminal_set(
                raw,
                abi::TERMINAL_OPT_CLIPBOARD_READ,
                clipboard_read_callback as *const () as *const c_void,
            ))?;
            check(ghostty_terminal_set(
                raw,
                abi::TERMINAL_OPT_RENDER_HOLD,
                hold_callback as *const () as *const c_void,
            ))?;
        }

        // Disable Kitty graphics so support queries get no reply; plugins can
        // still handle Kitty graphics APC sequences via TermRequest.
        let kitty_limit = 0u64;
        let kitty_res = unsafe {
            ghostty_terminal_set(
                raw,
                abi::TERMINAL_OPT_KITTY_IMAGE_STORAGE_LIMIT,
                (&kitty_limit as *const u64).cast(),
            )
        };
        if kitty_res != abi::RESULT_UNSUPPORTED {
            check(kitty_res)?;
        }

        // Set grapheme cluster mode 2027 as the reset default so RIS preserves it.
        this.set_option(
            abi::TERMINAL_OPT_MODE_DEFAULT,
            &ModeConfig {
                mode: abi::MODE_GRAPHEME_CLUSTER,
                value: true,
            },
        )?;

        this.set_mouse_encoder_size(cols, rows)?;
        check(unsafe {
            ghostty_mouse_encoder_set(
                this.mouse_encoder.raw(),
                abi::MOUSE_ENCODER_OPT_TRACK_LAST_CELL,
                (&true as *const bool).cast(),
            )
        })?;
        Ok(this)
    }

    // SAFETY: callers in this module pair the key with its exact ABI type.
    unsafe fn get<T: Default>(&self, key: u32) -> Result<T, Error> {
        let mut value = T::default();
        check(unsafe {
            ghostty_terminal_get(self.terminal.raw(), key, (&mut value as *mut T).cast())
        })?;
        Ok(value)
    }

    fn set_option<T>(&mut self, key: u32, value: &T) -> Result<(), Error> {
        check(unsafe { ghostty_terminal_set(self.terminal.raw(), key, (value as *const T).cast()) })
    }

    fn clear_option(&mut self, key: u32) -> Result<(), Error> {
        check(unsafe { ghostty_terminal_set(self.terminal.raw(), key, ptr::null()) })
    }

    pub fn set_color_scheme_query(&self, query: fn() -> bool) {
        self.events.color_scheme_dark.set(Some(query));
    }

    #[cfg(test)]
    pub fn write(&mut self, bytes: &[u8]) {
        unsafe { ghostty_terminal_vt_write(self.terminal.raw(), bytes.as_ptr(), bytes.len()) }
    }

    /// Write bytes until a boundary is reached (`Ok(Some(stop))`) or all bytes
    /// are consumed without reaching a boundary (`Ok(None)`).
    pub fn write_until(
        &mut self,
        bytes: &[u8],
        boundaries: u32,
    ) -> Result<Option<WriteStop>, Error> {
        let mut stop = WriteStop {
            size: size_of::<WriteStop>(),
            consumed: 0,
            reached: 0,
            kind: 0,
            introducer: 0,
            end: 0,
            byte: 0,
        };
        let result = unsafe {
            ghostty_terminal_vt_write_until(
                self.terminal.raw(),
                bytes.as_ptr(),
                bytes.len(),
                boundaries,
                &mut stop,
            )
        };
        if result == abi::RESULT_NO_VALUE {
            return Ok(None);
        }
        check(result)?;
        Ok(Some(stop))
    }

    pub fn resize(&mut self, cols: u16, rows: u16) -> Result<(), Error> {
        check(unsafe { ghostty_terminal_resize(self.terminal.raw(), cols, rows, 0, 0) })
    }

    pub fn cols(&self) -> Result<u16, Error> {
        unsafe { self.get(abi::TERMINAL_DATA_COLS) }
    }

    pub fn rows(&self) -> Result<u16, Error> {
        unsafe { self.get(abi::TERMINAL_DATA_ROWS) }
    }

    pub fn cursor_pos(&self) -> Result<(u16, u16), Error> {
        let x: u16 = unsafe { self.get(abi::TERMINAL_DATA_CURSOR_X)? };
        let y: u16 = unsafe { self.get(abi::TERMINAL_DATA_CURSOR_Y)? };
        Ok((y, x))
    }

    pub fn in_altscreen(&self) -> Result<bool, Error> {
        let screen: u32 = unsafe { self.get(abi::TERMINAL_DATA_ACTIVE_SCREEN)? };
        Ok(screen == abi::TERMINAL_SCREEN_ALTERNATE)
    }

    pub fn mouse_tracking(&self) -> Result<bool, Error> {
        unsafe { self.get(abi::TERMINAL_DATA_MOUSE_TRACKING) }
    }

    pub fn scrollback_rows(&self) -> Result<usize, Error> {
        unsafe { self.get(abi::TERMINAL_DATA_SCROLLBACK_ROWS) }
    }

    pub fn memory_usage(&self) -> Result<TerminalMemoryUsage, Error> {
        let mut usage = TerminalMemoryUsage::default();
        check(unsafe {
            ghostty_terminal_get(
                self.terminal.raw(),
                abi::TERMINAL_DATA_MEMORY_USAGE,
                (&mut usage as *mut TerminalMemoryUsage).cast(),
            )
        })?;
        Ok(usage)
    }

    pub fn set_scrollback_max_bytes(&mut self, max_bytes: usize) -> Result<(), Error> {
        self.set_option(abi::TERMINAL_OPT_SCROLLBACK_MAX_BYTES, &max_bytes)
    }

    pub fn mode_enabled(&self, mode: u16) -> Result<bool, Error> {
        let mut config = ModeConfig { mode, value: false };
        check(unsafe {
            ghostty_terminal_get(
                self.terminal.raw(),
                abi::TERMINAL_DATA_MODE,
                (&mut config as *mut ModeConfig).cast(),
            )
        })?;
        Ok(config.value)
    }

    pub fn set_default_colors(
        &mut self,
        fg: Rgb,
        bg: Rgb,
        cursor: Option<Rgb>,
    ) -> Result<(), Error> {
        self.set_option(abi::TERMINAL_OPT_COLOR_FOREGROUND, &fg)?;
        self.set_option(abi::TERMINAL_OPT_COLOR_BACKGROUND, &bg)?;
        match cursor {
            Some(c) => self.set_option(abi::TERMINAL_OPT_COLOR_CURSOR, &c),
            None => self.clear_option(abi::TERMINAL_OPT_COLOR_CURSOR),
        }
    }

    pub fn set_default_cursor(&mut self, style: u32, blink: bool) -> Result<(), Error> {
        self.set_option(abi::TERMINAL_OPT_DEFAULT_CURSOR_STYLE, &style)?;
        self.set_option(abi::TERMINAL_OPT_DEFAULT_CURSOR_BLINK, &blink)
    }

    pub fn default_palette(&self) -> Result<[Rgb; 256], Error> {
        let mut palette = [Rgb::default(); 256];
        check(unsafe {
            ghostty_terminal_get(
                self.terminal.raw(),
                abi::TERMINAL_DATA_COLOR_PALETTE_DEFAULT,
                palette.as_mut_ptr().cast(),
            )
        })?;
        Ok(palette)
    }

    pub fn set_palette_rgb(&mut self, palette: &[Rgb; 256]) -> Result<(), Error> {
        self.set_option(abi::TERMINAL_OPT_COLOR_PALETTE, palette)
    }

    pub fn scroll_viewport_row(&mut self, row: usize) -> Result<(), Error> {
        let behavior = ScrollViewport {
            tag: abi::SCROLL_VIEWPORT_ROW,
            value: ScrollViewportValue { row },
        };
        check(unsafe { ghostty_terminal_scroll_viewport(self.terminal.raw(), behavior) })
    }

    pub fn scroll_viewport_bottom(&mut self) -> Result<(), Error> {
        let behavior = ScrollViewport {
            tag: abi::SCROLL_VIEWPORT_BOTTOM,
            value: ScrollViewportValue { row: 0 },
        };
        check(unsafe { ghostty_terminal_scroll_viewport(self.terminal.raw(), behavior) })
    }

    /// Update the render state once, collect cursor, active screen, and dirty row
    /// range, and clear Ghostty's dirty flags.
    pub fn update_render_state(&mut self) -> Result<RenderUpdate, Error> {
        check(unsafe { ghostty_render_state_update(self.render.raw(), self.terminal.raw()) })?;
        let mut cursor = RenderStateCursor::default();
        check(unsafe {
            ghostty_render_state_get(
                self.render.raw(),
                abi::RENDER_STATE_DATA_CURSOR,
                (&mut cursor as *mut RenderStateCursor).cast(),
            )
        })?;
        let in_altscreen = self.in_altscreen()?;

        let mut raw_iter = self.row_iterator.raw();
        check(unsafe {
            ghostty_render_state_get(
                self.render.raw(),
                abi::RENDER_STATE_DATA_ROW_ITERATOR,
                (&mut raw_iter as *mut Raw).cast(),
            )
        })?;
        let mut dirty_rows: Option<Range<u16>> = None;
        let mut row = 0u16;
        while unsafe {
            ghostty_render_state_row_iterator_next_dirty(self.row_iterator.raw(), &mut row)
        } {
            match &mut dirty_rows {
                None => dirty_rows = Some(row..(row + 1)),
                Some(range) => range.end = row + 1,
            }
        }
        check(unsafe { ghostty_render_state_clean(self.render.raw()) })?;
        Ok(RenderUpdate {
            cursor,
            in_altscreen,
            dirty_rows,
        })
    }

    /// Refresh the render state without collecting damage (used during viewport scrolling).
    pub fn refresh_render_state_only(&mut self, clean: bool) -> Result<(), Error> {
        check(unsafe { ghostty_render_state_update(self.render.raw(), self.terminal.raw()) })?;
        if clean {
            check(unsafe { ghostty_render_state_clean(self.render.raw()) })?;
        }
        Ok(())
    }

    pub fn render_colors(&self) -> Result<RenderStateColors, Error> {
        let mut colors = RenderStateColors::default();
        check(unsafe {
            ghostty_render_state_get(
                self.render.raw(),
                abi::RENDER_STATE_DATA_COLORS,
                (&mut colors as *mut RenderStateColors).cast(),
            )
        })?;
        Ok(colors)
    }

    /// Visit sequential rows `[start_row..end_row)` in the current render state.
    pub fn for_each_render_row(
        &self,
        start_row: u16,
        end_row: u16,
        mut f: impl FnMut(u16, bool, Option<&mut RenderRowCells<'_>>),
    ) -> Result<(), Error> {
        let mut raw_iter = self.row_iterator.raw();
        check(unsafe {
            ghostty_render_state_get(
                self.render.raw(),
                abi::RENDER_STATE_DATA_ROW_ITERATOR,
                (&mut raw_iter as *mut Raw).cast(),
            )
        })?;
        let mut has_row = true;
        for r in 0..end_row {
            if has_row {
                has_row =
                    unsafe { ghostty_render_state_row_iterator_next(self.row_iterator.raw()) };
            }
            if r < start_row {
                continue;
            }
            if has_row {
                let mut raw_cells = self.row_cells.raw();
                check(unsafe {
                    ghostty_render_state_row_get(
                        self.row_iterator.raw(),
                        abi::RENDER_STATE_ROW_DATA_CELLS,
                        (&mut raw_cells as *mut Raw).cast(),
                    )
                })?;
                let mut cells = RenderRowCells {
                    raw: raw_cells,
                    _borrow: PhantomData,
                };
                let mut row = 0u64;
                let mut wrap = false;
                // SAFETY: the iterator is on a live render row. Both C APIs
                // copy scalar values into correctly sized stack storage.
                check(unsafe {
                    ghostty_render_state_row_get(
                        self.row_iterator.raw(),
                        abi::RENDER_STATE_ROW_DATA_RAW,
                        (&mut row as *mut u64).cast(),
                    )
                })?;
                check(unsafe {
                    ghostty_row_get(row, abi::ROW_DATA_WRAP, (&mut wrap as *mut bool).cast())
                })?;
                f(r, wrap, Some(&mut cells));
            } else {
                f(r, false, None);
            }
        }
        Ok(())
    }

    /// Position the reusable `row_cells` handle on `row` of the current render state.
    pub fn with_render_row_cells<R>(
        &self,
        row: u16,
        f: impl FnOnce(&mut RenderRowCells<'_>) -> R,
    ) -> Result<Option<R>, Error> {
        let mut raw_iter = self.row_iterator.raw();
        check(unsafe {
            ghostty_render_state_get(
                self.render.raw(),
                abi::RENDER_STATE_DATA_ROW_ITERATOR,
                (&mut raw_iter as *mut Raw).cast(),
            )
        })?;
        for _ in 0..=row {
            if !unsafe { ghostty_render_state_row_iterator_next(self.row_iterator.raw()) } {
                return Ok(None);
            }
        }
        let mut raw_cells = self.row_cells.raw();
        check(unsafe {
            ghostty_render_state_row_get(
                self.row_iterator.raw(),
                abi::RENDER_STATE_ROW_DATA_CELLS,
                (&mut raw_cells as *mut Raw).cast(),
            )
        })?;
        let mut cells = RenderRowCells {
            raw: raw_cells,
            _borrow: PhantomData,
        };
        Ok(Some(f(&mut cells)))
    }

    /// Resolve a grid point to an untracked `GridRef` tied to `&self`'s lifetime.
    pub fn grid_ref(&self, point: Point) -> Result<Option<GridRef<'_>>, Error> {
        let mut raw = RawGridRef::default();
        let res = unsafe { ghostty_terminal_grid_ref(self.terminal.raw(), point, &mut raw) };
        if res == abi::RESULT_INVALID_VALUE || res == abi::RESULT_NO_VALUE {
            return Ok(None);
        }
        check(res)?;
        Ok(Some(GridRef {
            raw,
            _borrow: PhantomData,
        }))
    }

    /// Create a tracked grid reference following `point` across scroll, prune, and reflow.
    pub fn track_point(&self, point: Point) -> Result<Option<TrackedGridRef>, Error> {
        let mut raw = ptr::null_mut();
        let res = unsafe { ghostty_terminal_grid_ref_track(self.terminal.raw(), point, &mut raw) };
        if res == abi::RESULT_INVALID_VALUE || res == abi::RESULT_NO_VALUE {
            return Ok(None);
        }
        check(res)?;
        Ok(Some(TrackedGridRef {
            handle: Handle {
                ptr: NonNull::new(raw).ok_or(Error(abi::RESULT_OUT_OF_MEMORY))?,
                free: ghostty_tracked_grid_ref_free,
            },
        }))
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut *self.events.events.borrow_mut())
    }

    pub fn set_mouse_encoder_size(&mut self, width: u16, height: u16) -> Result<(), Error> {
        let w = width.max(1);
        let h = height.max(1);
        if self.mouse_size == Some((w, h)) {
            return Ok(());
        }
        let size = MouseSize {
            size: size_of::<MouseSize>(),
            screen_width: u32::from(w),
            screen_height: u32::from(h),
            cell_width: 1,
            cell_height: 1,
            padding_top: 0,
            padding_bottom: 0,
            padding_right: 0,
            padding_left: 0,
        };
        check(unsafe {
            ghostty_mouse_encoder_set(
                self.mouse_encoder.raw(),
                abi::MOUSE_ENCODER_OPT_SIZE,
                (&size as *const MouseSize).cast(),
            )
        })?;
        self.mouse_size = Some((w, h));
        Ok(())
    }

    pub fn sync_mouse_encoder(&mut self) -> Result<(), Error> {
        let mut modes = 0u32;
        for (i, &mode) in abi::MOUSE_TRACKING_MODES.iter().enumerate() {
            if self.mode_enabled(mode)? {
                modes |= 1u32 << i;
            }
        }
        if self.mouse_modes == Some(modes) {
            return Ok(());
        }
        check(unsafe {
            ghostty_mouse_encoder_set_from_terminal(self.mouse_encoder.raw(), self.terminal.raw())
        })?;
        self.mouse_modes = Some(modes);
        Ok(())
    }

    /// Encode a key event into a terminal escape sequence.
    /// `key` is `abi::KEY_*`, `mods` is `abi::MODS_*`.
    pub fn encode_key(
        &mut self,
        key: u32,
        mods: u16,
        text: &str,
        unshifted: u32,
    ) -> Result<Vec<u8>, Error> {
        check(unsafe {
            ghostty_key_event_set_utf8(self.key_event.raw(), NativeString::default())
        })?;
        self.key_text.clear();
        self.key_text.push_str(text);
        let option_as_alt = abi::OPTION_AS_ALT_TRUE;
        unsafe {
            check(ghostty_key_encoder_set_from_terminal(
                self.key_encoder.raw(),
                self.terminal.raw(),
            ))?;
            check(ghostty_key_encoder_set(
                self.key_encoder.raw(),
                abi::KEY_ENCODER_OPT_MACOS_OPTION_AS_ALT,
                (&option_as_alt as *const u32).cast(),
            ))?;
            check(ghostty_key_event_set_action(
                self.key_event.raw(),
                abi::KEY_ACTION_PRESS,
            ))?;
            check(ghostty_key_event_set_key(self.key_event.raw(), key))?;
            check(ghostty_key_event_set_mods(self.key_event.raw(), mods))?;
            check(ghostty_key_event_set_unshifted_codepoint(
                self.key_event.raw(),
                unshifted,
            ))?;
            check(ghostty_key_event_set_utf8(
                self.key_event.raw(),
                NativeString {
                    ptr: self.key_text.as_ptr(),
                    len: self.key_text.len(),
                },
            ))?;
        }
        let result = encode_buffer(|buf, len, count| unsafe {
            ghostty_key_encoder_encode(
                self.key_encoder.raw(),
                self.key_event.raw(),
                buf,
                len,
                count,
            )
        });
        check(unsafe {
            ghostty_key_event_set_utf8(self.key_event.raw(), NativeString::default())
        })?;
        result
    }

    /// Encode a mouse event into a terminal escape sequence.
    /// `action` is `abi::MOUSE_ACTION_*`, `button` is `abi::MOUSE_BUTTON_*`.
    pub fn encode_mouse(
        &mut self,
        action: u32,
        button: Option<u32>,
        row: u16,
        col: u16,
        mods: u16,
        any_pressed: bool,
    ) -> Result<Vec<u8>, Error> {
        let cols = self.cols()?;
        let rows = self.rows()?;
        self.sync_mouse_encoder()?;
        self.set_mouse_encoder_size(cols, rows)?;
        unsafe {
            check(ghostty_mouse_encoder_set(
                self.mouse_encoder.raw(),
                abi::MOUSE_ENCODER_OPT_ANY_BUTTON_PRESSED,
                (&any_pressed as *const bool).cast(),
            ))?;
            check(ghostty_mouse_event_set_action(
                self.mouse_event.raw(),
                action,
            ))?;
            if let Some(button) = button.filter(|&b| b != abi::MOUSE_BUTTON_UNKNOWN) {
                check(ghostty_mouse_event_set_button(
                    self.mouse_event.raw(),
                    button,
                ))?;
            } else {
                check(ghostty_mouse_event_clear_button(self.mouse_event.raw()))?;
            }
            check(ghostty_mouse_event_set_mods(self.mouse_event.raw(), mods))?;
            check(ghostty_mouse_event_set_position(
                self.mouse_event.raw(),
                MousePosition {
                    x: f32::from(col),
                    y: f32::from(row),
                },
            ))?;
        }
        encode_buffer(|buf, len, count| unsafe {
            ghostty_mouse_encoder_encode(
                self.mouse_encoder.raw(),
                self.mouse_event.raw(),
                buf,
                len,
                count,
            )
        })
    }
}

fn encode_buffer(
    mut encode: impl FnMut(*mut u8, usize, *mut usize) -> i32,
) -> Result<Vec<u8>, Error> {
    let mut bytes = vec![0u8; 128];
    let mut count = 0;
    let result = encode(bytes.as_mut_ptr(), bytes.len(), &mut count);
    if result == abi::RESULT_OUT_OF_SPACE {
        bytes.resize(count, 0);
        check(encode(bytes.as_mut_ptr(), bytes.len(), &mut count))?;
    } else {
        check(result)?;
    }
    bytes.truncate(count);
    Ok(bytes)
}

fn callback(f: impl FnOnce()) {
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).is_err() {
        std::process::abort();
    }
}

fn callback_ret<T>(f: impl FnOnce() -> T) -> T {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
        .unwrap_or_else(|_| std::process::abort())
}

unsafe fn push(user: Raw, event: Event) {
    unsafe { &*user.cast::<CallbackState>() }
        .events
        .borrow_mut()
        .push(event);
}

unsafe extern "C" fn color_scheme_callback(_: Raw, user: Raw, out: *mut u32) -> bool {
    callback_ret(|| unsafe {
        let state = &*user.cast::<CallbackState>();
        let Some(query) = state.color_scheme_dark.get() else {
            return false;
        };
        *out = if query() {
            abi::COLOR_SCHEME_DARK
        } else {
            abi::COLOR_SCHEME_LIGHT
        };
        true
    })
}

unsafe extern "C" fn device_callback(_: Raw, _: Raw, out: *mut DeviceAttributes) -> bool {
    callback_ret(|| unsafe {
        let out = &mut *out;
        out.primary.conformance_level = abi::DA_CONFORMANCE_VT220;
        out.primary.features[0] = abi::DA_FEATURE_ANSI_COLOR;
        out.primary.num_features = 1;
        if terminal_da_clipboard.load(Ordering::Relaxed) != 0 {
            out.primary.features[out.primary.num_features] = abi::DA_FEATURE_CLIPBOARD;
            out.primary.num_features += 1;
        }
        out.secondary.device_type = abi::DA_DEVICE_TYPE_VT220;
        out.secondary.firmware_version = 10;
        out.secondary.rom_cartridge = 0;
        out.tertiary = 0;
        true
    })
}

unsafe extern "C" fn output_callback(_: Raw, user: Raw, bytes: *const u8, len: usize) {
    callback(|| unsafe { push(user, Event::Output(NativeString { ptr: bytes, len }.copy())) });
}

const XTVERSION: &[u8] = concat!(
    "Neovim ",
    env!("NVIM_VERSION_MAJOR"),
    ".",
    env!("NVIM_VERSION_MINOR"),
    ".",
    env!("NVIM_VERSION_PATCH"),
    env!("NVIM_VERSION_PRERELEASE"),
)
.as_bytes();

unsafe extern "C" fn xtversion_callback(_: Raw, _: Raw) -> NativeString {
    NativeString {
        ptr: XTVERSION.as_ptr(),
        len: XTVERSION.len(),
    }
}

unsafe extern "C" fn bell_callback(_: Raw, user: Raw) {
    callback(|| unsafe { push(user, Event::Bell) });
}

unsafe extern "C" fn title_callback(terminal: Raw, user: Raw) {
    callback(|| unsafe {
        let mut title = NativeString::default();
        if ghostty_terminal_get(
            terminal,
            abi::TERMINAL_DATA_TITLE,
            (&mut title as *mut NativeString).cast(),
        ) == abi::RESULT_SUCCESS
        {
            push(user, Event::Title(title.copy()));
        }
    });
}

unsafe extern "C" fn hold_callback(_: Raw, user: Raw, held: bool) {
    callback(|| unsafe { push(user, Event::RenderHold(held)) });
}

unsafe extern "C" fn clipboard_write_callback(_: Raw, user: Raw, write: *const ClipboardWrite) {
    callback(|| unsafe {
        let write = &*write;
        let contents = if write.contents_len == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(write.contents, write.contents_len)
        };
        let content = contents.iter().find(|c| {
            c.mime.len == 10
                && !c.mime.ptr.is_null()
                && std::slice::from_raw_parts(c.mime.ptr, c.mime.len) == b"text/plain"
        });
        // Zero contents means clear. Otherwise, returning without a reply denies the write.
        if !contents.is_empty() && content.is_none() {
            return;
        }
        push(
            user,
            Event::Clipboard {
                selection: write.location,
                data: content.map(|c| c.data.copy()).unwrap_or_default(),
            },
        );
        let reply = ClipboardReply {
            size: size_of::<ClipboardReply>(),
            result: abi::CLIPBOARD_WRITE_RESULT_SUCCESS,
            remember: false,
        };
        (write.reply)(write, &reply);
    });
}

/// Empty OSC 52 read callback: returning without replying answers OSC 52 "?"
/// with an empty clipboard (security policy, avoiding 10s timeouts in child apps).
unsafe extern "C" fn clipboard_read_callback(_: Raw, _: Raw, _: Raw) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abi_struct_sizes_match_headers() {
        assert_eq!(size_of::<NativeColor>(), 4);
        assert_eq!(size_of::<NativeStyle>(), 16);
        assert_eq!(size_of::<Rgb>(), 3);
        let expected_colors =
            (size_of::<usize>() + 3 + 3 + 3 + 1 + 256 * 3).next_multiple_of(align_of::<usize>());
        assert_eq!(size_of::<RenderStateColors>(), expected_colors);
        assert_eq!(Rgb::from_rgb_i32(0x123456).to_rgb_i32(), 0x123456);
    }

    #[test]
    fn default_colors_palette_grid_ref_and_row_iteration_work() {
        let mut terminal = GhosttyTerminal::new(12, 4).unwrap();
        terminal
            .set_default_colors(
                Rgb::from_rgb_i32(0x112233),
                Rgb::from_rgb_i32(0x445566),
                Some(Rgb::from_rgb_i32(0x778899)),
            )
            .unwrap();
        let mut palette = terminal.default_palette().unwrap();
        palette[1] = Rgb::from_rgb_i32(0xaabbcc);
        terminal.set_palette_rgb(&palette).unwrap();
        terminal.write(b"\x1b[31mA\x1b[0m\xe7\x95\x8c");
        assert_eq!(terminal.cursor_pos().unwrap(), (0, 3));

        let mut anchor = terminal.track_point(Point::active(0, 0)).unwrap().unwrap();
        anchor.set(&terminal, Point::screen(1, 0)).unwrap();
        assert_eq!(
            anchor.point(abi::POINT_TAG_SCREEN).unwrap(),
            Some(PointCoordinate { x: 1, y: 0 })
        );

        let mut gref = terminal.grid_ref(Point::screen(0, 0)).unwrap().unwrap();
        assert_eq!(gref.style().unwrap().fg, Color::Indexed(1));
        assert_eq!(
            gref.raw_cell().unwrap().wide().unwrap(),
            abi::CELL_WIDE_NARROW
        );
        gref.set_x(1);
        assert_eq!(
            gref.raw_cell().unwrap().wide().unwrap(),
            abi::CELL_WIDE_WIDE
        );

        terminal.update_render_state().unwrap();
        let mut visited = 0;
        terminal
            .for_each_render_row(0, 2, |row, wrap, cells| {
                assert!(!wrap);
                visited += 1;
                if row == 0 {
                    let cells = cells.unwrap();
                    cells.select(0).unwrap();
                    assert!(cells.has_styling().unwrap());
                    assert_eq!(
                        cells.raw_cell().unwrap().wide().unwrap(),
                        abi::CELL_WIDE_NARROW
                    );
                }
            })
            .unwrap();
        assert_eq!(visited, 2);

        terminal
            .set_default_colors(
                Rgb::from_rgb_i32(0xffffff),
                Rgb::from_rgb_i32(0x000000),
                None,
            )
            .unwrap();
    }

    #[test]
    fn render_state_update_iterates_cells_colors_and_cursor() {
        let mut terminal = GhosttyTerminal::new(12, 4).unwrap();
        let initial = terminal.update_render_state().unwrap();
        assert_eq!(initial.dirty_rows, Some(0..4));
        assert!(!initial.in_altscreen);
        assert!(initial.cursor.visible);

        let clean = terminal.update_render_state().unwrap();
        assert_eq!(clean.dirty_rows, None);

        terminal.write(b"\x1b[2;1H\x1b[1;4:3;58:2::240:143:104mHi\x1b[0m");
        let update = terminal.update_render_state().unwrap();
        assert_eq!(update.dirty_rows, Some(0..2));
        assert!(update.cursor.viewport_has_value);
        assert_eq!((update.cursor.viewport_y, update.cursor.viewport_x), (1, 2));

        let mut text = Vec::new();
        let mut style_at_0 = Style::default();
        terminal
            .with_render_row_cells(1, |cells| {
                let mut col = 0;
                while cells.next_cell() {
                    let mut buf = [0u8; 32];
                    let len = cells.graphemes_utf8(&mut buf).unwrap().unwrap();
                    if col == 0 {
                        style_at_0 = cells.style().unwrap();
                    }
                    if len > 0 {
                        text.extend_from_slice(&buf[..len]);
                    }
                    col += 1;
                }
            })
            .unwrap()
            .unwrap();
        assert_eq!(text, b"Hi");
        assert_ne!(style_at_0.flags & abi::STYLE_FLAG_BOLD, 0);
        assert_eq!(style_at_0.underline_style(), abi::SGR_UNDERLINE_CURLY);
        assert_eq!(style_at_0.underline, Color::Rgb([240, 143, 104]));

        let colors = terminal.render_colors().unwrap();
        let default_palette = terminal.default_palette().unwrap();
        assert_eq!(colors.palette, default_palette);
    }

    #[test]
    fn kitty_graphics_disabled_and_osc52_read_returns_empty_clipboard() {
        let mut terminal = GhosttyTerminal::new(20, 4).unwrap();
        terminal.write(b"\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\");
        assert!(terminal.take_events().is_empty());

        terminal.write(b"\x1b[>q");
        let expected_xtversion = format!(
            "\x1bP>|{}\x1b\\",
            std::str::from_utf8(XTVERSION).expect("XTVERSION is UTF-8")
        );
        assert_eq!(
            terminal.take_events(),
            vec![Event::Output(expected_xtversion.into_bytes())]
        );

        terminal.write(b"\x1b]52;c;?\x1b\\");
        assert_eq!(
            terminal.take_events(),
            vec![Event::Output(b"\x1b]52;c;\x1b\\".to_vec())]
        );
    }

    #[test]
    fn color_scheme_query_and_da_clipboard_toggle() {
        fn dark() -> bool {
            true
        }
        let mut terminal = GhosttyTerminal::new(20, 4).unwrap();
        terminal.set_color_scheme_query(dark);
        terminal.write(b"\x1b[?996n");
        assert_eq!(
            terminal.take_events(),
            vec![Event::Output(b"\x1b[?997;1n".to_vec())]
        );

        terminal_da_clipboard.store(1, Ordering::Relaxed);
        terminal.write(b"\x1b[c");
        assert_eq!(
            terminal.take_events(),
            vec![Event::Output(b"\x1b[?62;22;52c".to_vec())]
        );

        terminal_da_clipboard.store(0, Ordering::Relaxed);
        terminal.write(b"\x1b[c");
        assert_eq!(
            terminal.take_events(),
            vec![Event::Output(b"\x1b[?62;22c".to_vec())]
        );
        terminal_da_clipboard.store(1, Ordering::Relaxed);
    }

    #[test]
    fn focus_super_key_and_memory_usage_work() {
        let (buf, len) = encode_focus(true).unwrap();
        assert_eq!(&buf[..len], b"\x1b[I");
        let (buf, len) = encode_focus(false).unwrap();
        assert_eq!(&buf[..len], b"\x1b[O");

        let mut terminal = GhosttyTerminal::new(20, 4).unwrap();
        assert_eq!(
            terminal
                .encode_key(abi::KEY_ARROW_LEFT, abi::MODS_SUPER, "", 0)
                .unwrap(),
            b"\x1b[1;9D"
        );
        assert_eq!(
            terminal
                .encode_key(abi::KEY_UNIDENTIFIED, abi::MODS_ALT, "a", b'a' as u32)
                .unwrap(),
            b"\x1ba"
        );

        let mem = terminal.memory_usage().unwrap();
        assert!(mem.primary_pages > 0);
        assert!(mem.primary_resident_bytes > 0);
        terminal.set_scrollback_max_bytes(usize::MAX).unwrap();
    }

    #[test]
    fn tracked_grid_ref_and_viewport_scrolling_mirror_history() {
        let mut terminal = GhosttyTerminal::new(10, 3).unwrap();
        terminal.write(b"row0\r\nrow1\r\nrow2\r\nrow3\r\nrow4");
        assert_eq!(terminal.scrollback_rows().unwrap(), 2);

        let anchor = terminal.track_point(Point::active(0, 0)).unwrap().unwrap();
        assert_eq!(
            anchor.point(abi::POINT_TAG_SCREEN).unwrap(),
            Some(PointCoordinate { x: 0, y: 2 })
        );

        terminal.scroll_viewport_row(0).unwrap();
        terminal.refresh_render_state_only(false).unwrap();
        let mut first_history = Vec::new();
        terminal
            .with_render_row_cells(0, |cells| {
                while cells.next_cell() {
                    let mut b = [0u8; 16];
                    let n = cells.graphemes_utf8(&mut b).unwrap().unwrap();
                    first_history.extend_from_slice(&b[..n]);
                }
            })
            .unwrap()
            .unwrap();
        assert_eq!(first_history, b"row0");

        terminal.scroll_viewport_bottom().unwrap();
        terminal.refresh_render_state_only(true).unwrap();

        drop(terminal);
        assert!(!anchor.has_value());
        assert_eq!(anchor.point(abi::POINT_TAG_SCREEN).unwrap(), None);
    }
}
