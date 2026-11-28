//! Owned, main-thread-only binding to the libghostty-vt 1.0 C ABI.
//!
//! Native callbacks only copy effects into an owned queue. No callback enters
//! the editor, and no native grid pointer or borrowed string leaves this module.

use std::cell::{Cell as ScalarCell, RefCell};
use std::ffi::{CStr, c_char, c_void};
use std::ops::Range;
use std::ptr::{self, NonNull};
use std::rc::Rc;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

const NO_VALUE: i32 = -4;
const OUT_OF_SPACE: i32 = -3;
const UNSUPPORTED: i32 = -8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error(pub i32);

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.0 == -1000 {
            return f.write_str("incompatible libghostty-vt ABI (requires >= 1.0.1, < 2.0.0)");
        }
        write!(f, "libghostty-vt error {}", self.0)
    }
}

impl std::error::Error for Error {}

fn check(result: i32) -> Result<(), Error> {
    if result == 0 {
        Ok(())
    } else {
        Err(Error(result))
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
    /// Bits 0..7: bold, italic, faint, blink, inverse, invisible, strike,
    /// overline. Bits 8..10: underline style (0 none, 1 single, 2 double,
    /// 3 curly, 4 dotted, 5 dashed). This is a documented public ABI layout.
    pub flags: u16,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Cell {
    pub text: Vec<u32>,
    /// Zero denotes the trailing cell of a wide character.
    pub width: u8,
    pub style: Style,
    pub hyperlink: Vec<u8>,
    pub wrapped: bool,
    pub continuation: bool,
    pub protected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Output(Vec<u8>),
    Bell,
    Title(Vec<u8>),
    /// Selection: 0 standard clipboard, 1 selection, 2 primary selection.
    Clipboard {
        selection: u32,
        data: Vec<u8>,
    },
    RenderHold(bool),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalState {
    pub cols: u16,
    pub rows: u16,
    pub cursor_x: u16,
    pub cursor_y: u16,
    pub cursor_visible: bool,
    pub cursor_blink: bool,
    /// Native styles: 0 bar, 1 block, 2 underline, 3 hollow block.
    pub cursor_style: u32,
    pub alternate: bool,
    pub mouse_tracking: bool,
    pub scrollback_rows: usize,
}

/// Boundary flags use the public GhosttyTerminalBoundary ABI values.
pub const STRING_BOUNDARIES: u32 = 0b1111110;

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
#[derive(Clone, Copy, Default)]
struct NativeColor {
    tag: u8,
    value: [u8; 3],
}

impl NativeColor {
    fn color(self) -> Color {
        match self.tag {
            0 => Color::Default,
            1 => Color::Indexed(self.value[0]),
            2 => Color::Rgb(self.value),
            _ => unreachable!("invalid Ghostty style color"),
        }
    }
}

#[repr(C)]
#[derive(Default)]
struct NativeStyle {
    fg: NativeColor,
    bg: NativeColor,
    underline: NativeColor,
    flags: u16,
    reserved: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Coordinate {
    x: u16,
    y: u32,
}

#[repr(C)]
union PointValue {
    coordinate: Coordinate,
    padding: [u64; 2],
}

#[repr(C)]
struct Point {
    tag: u32,
    value: PointValue,
}

#[repr(C)]
#[derive(Default)]
struct GridRef {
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
    primary: ScalarCell<&'static [AtomicU8]>,
    version: ScalarCell<&'static [u8]>,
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

/// Private, versioned-by-symbol extension supplied by the external Nero patch.
/// Resolve the complete interface from the already linked library; an ordinary
/// libghostty-vt remains usable without guessing future upstream option keys.
struct CompatApi {
    flags: u32,
    feff_width: Option<unsafe extern "C" fn(*const GridRef, *mut u8) -> i32>,
    set: unsafe extern "C" fn(Raw, u32) -> i32,
    history_rows: unsafe extern "C" fn(Raw, *mut usize) -> i32,
    grid_ref: unsafe extern "C" fn(Raw, Point, *mut GridRef) -> i32,
    track: unsafe extern "C" fn(Raw, Point, *mut Raw) -> i32,
}

impl CompatApi {
    fn get() -> Option<&'static Self> {
        static API: OnceLock<Option<CompatApi>> = OnceLock::new();
        API.get_or_init(|| {
            let set = compat_symbol(c"ghostty_nero_terminal_set_compat")?;
            let history_rows = compat_symbol(c"ghostty_nero_terminal_primary_history_rows")?;
            let grid_ref = compat_symbol(c"ghostty_nero_terminal_primary_grid_ref")?;
            let track = compat_symbol(c"ghostty_nero_terminal_primary_grid_ref_track")?;
            let feff_width = compat_symbol(c"ghostty_nero_grid_ref_feff_width");
            // SAFETY: these private symbols have the exact published signatures
            // in the companion patch. The linked dependency cannot be unloaded
            // while this executable runs, so their addresses remain valid.
            let mut api = unsafe {
                Self {
                    flags: 0,
                    feff_width: feff_width.map(|symbol| {
                        std::mem::transmute::<
                            Raw,
                            unsafe extern "C" fn(*const GridRef, *mut u8) -> i32,
                        >(symbol)
                    }),
                    set: std::mem::transmute::<Raw, unsafe extern "C" fn(Raw, u32) -> i32>(set),
                    history_rows: std::mem::transmute::<
                        Raw,
                        unsafe extern "C" fn(Raw, *mut usize) -> i32,
                    >(history_rows),
                    grid_ref: std::mem::transmute::<
                        Raw,
                        unsafe extern "C" fn(Raw, Point, *mut GridRef) -> i32,
                    >(grid_ref),
                    track: std::mem::transmute::<
                        Raw,
                        unsafe extern "C" fn(Raw, Point, *mut Raw) -> i32,
                    >(track),
                }
            };
            api.flags = api.supported_flags()?;
            Some(api)
        })
        .as_ref()
    }

    fn supported_flags(&self) -> Option<u32> {
        // Feature-reduced native builds still export functions that return
        // UNSUPPORTED. Probe the complete extension once, with separate owned
        // storage, before reporting or enabling it on an editor terminal.
        let mut raw = ptr::null_mut();
        // SAFETY: this directly uses the linked constructor, avoiding recursion
        // through GhosttyTerminal::new/CompatApi::get. Every allocation below
        // has its matching RAII owner, including the early-return paths.
        unsafe {
            if ghostty_terminal_new(ptr::null(), &mut raw, 1, 1) != 0 {
                return None;
            }
            let ptr = NonNull::new(raw)?;
            let terminal = Handle {
                ptr,
                free: ghostty_terminal_free,
            };
            // Older companion patches implement the first two flags only.
            // Probe on this isolated terminal before enabling newer behavior.
            let flags = if self.feff_width.is_some() && (self.set)(terminal.raw(), 15) == 0 {
                15
            } else if (self.set)(terminal.raw(), 3) == 0 {
                3
            } else {
                return None;
            };
            let mut rows = usize::MAX;
            let point = || Point {
                tag: 0,
                value: PointValue {
                    coordinate: Coordinate { x: 0, y: 0 },
                },
            };
            let mut grid = GridRef::default();
            if (self.history_rows)(terminal.raw(), &mut rows) != 0
                || rows != 0
                || (self.grid_ref)(terminal.raw(), point(), &mut grid) != 0
            {
                return None;
            }
            if flags & 4 != 0 {
                let mut width = 0;
                if (self.feff_width?)(&grid, &mut width) != 0 || width != 1 {
                    return None;
                }
            }
            let mut tracked = ptr::null_mut();
            if (self.track)(terminal.raw(), point(), &mut tracked) != 0 {
                return None;
            }
            let ptr = NonNull::new(tracked)?;
            let _tracked = Handle {
                ptr,
                free: ghostty_tracked_grid_ref_free,
            };
            Some(flags)
        }
    }
}

#[cfg(unix)]
fn compat_symbol(name: &CStr) -> Option<Raw> {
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
        fn dlopen(name: *const c_char, flags: i32) -> Raw;
        fn dlsym(handle: Raw, name: *const c_char) -> Raw;
        fn dlclose(handle: Raw) -> i32;
    }
    // SAFETY: resolve in the DSO that owns the linked constructor, never in the
    // process-wide namespace: another globally loaded Ghostty must not receive
    // this library's opaque handles. dladdr returns borrowed loader strings;
    // the normal executable dependency keeps that DSO loaded throughout.
    unsafe {
        let mut owner = DlInfo::default();
        if dladdr(
            ghostty_terminal_new as *const () as *const c_void,
            &mut owner,
        ) == 0
            || owner.filename.is_null()
        {
            return None;
        }
        // RTLD_LAZY is 1 on the supported Unix targets.
        let handle = dlopen(owner.filename, 1);
        if handle.is_null() {
            return None;
        }
        let symbol = dlsym(handle, name.as_ptr());
        let mut resolved = DlInfo::default();
        let same_library =
            !symbol.is_null() && dladdr(symbol, &mut resolved) != 0 && resolved.base == owner.base;
        // Release only this temporary loader reference. The linked dependency
        // retains the owner; a symbol from any other DSO is rejected.
        dlclose(handle);
        same_library.then_some(symbol)
    }
}

#[cfg(windows)]
fn compat_symbol(name: &CStr) -> Option<Raw> {
    unsafe extern "system" {
        fn GetModuleHandleExW(flags: u32, address: *const u16, module: *mut Raw) -> i32;
        fn GetProcAddress(module: Raw, name: *const c_char) -> Raw;
    }
    let mut module = ptr::null_mut();
    // SAFETY: FROM_ADDRESS treats the second argument as an address in the
    // loaded DLL, not a UTF-16 string. UNCHANGED_REFCOUNT borrows that module;
    // the normal import dependency keeps it loaded for this process's lifetime.
    unsafe {
        if GetModuleHandleExW(
            4 | 2,
            ghostty_terminal_new as *const () as *const u16,
            &mut module,
        ) == 0
        {
            return None;
        }
        let symbol = NonNull::new(GetProcAddress(module, name.as_ptr()))?;
        let mut resolved_module = ptr::null_mut();
        // GetProcAddress can follow a forwarded export into another DLL.
        // Require the actual implementation to belong to the constructor's
        // owner before passing that library's opaque handles to it.
        if GetModuleHandleExW(4 | 2, symbol.as_ptr().cast(), &mut resolved_module) == 0
            || resolved_module != module
        {
            return None;
        }
        Some(symbol.as_ptr())
    }
}

pub fn has_compatibility() -> bool {
    CompatApi::get().is_some()
}

pub fn compatibility_flags() -> u32 {
    CompatApi::get().map_or(0, |api| api.flags)
}

pub fn kitty_graphics_available() -> Option<bool> {
    let symbol = compat_symbol(c"ghostty_build_info")?;
    let mut available = false;
    // SAFETY: the official build-info API writes a C bool for key 2. Resolve
    // only in the DSO owning our terminal constructor, as with the extensions.
    unsafe {
        let query = std::mem::transmute::<Raw, unsafe extern "C" fn(u32, Raw) -> i32>(symbol);
        (query(2, (&mut available as *mut bool).cast()) == 0).then_some(available)
    }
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
    fn ghostty_terminal_new(allocator: *const c_void, out: *mut Raw, cols: u16, rows: u16) -> i32;
    fn ghostty_terminal_free(terminal: Raw);
    fn ghostty_terminal_reset(terminal: Raw);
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
    fn ghostty_terminal_grid_ref(terminal: Raw, point: Point, out: *mut GridRef) -> i32;
    fn ghostty_terminal_grid_ref_track(terminal: Raw, point: Point, out: *mut Raw) -> i32;
    fn ghostty_tracked_grid_ref_free(reference: Raw);
    fn ghostty_tracked_grid_ref_point(reference: Raw, tag: u32, out: *mut Coordinate) -> i32;
    fn ghostty_tracked_grid_ref_snapshot(reference: Raw, out: *mut GridRef) -> i32;
    fn ghostty_tracked_grid_ref_set(reference: Raw, terminal: Raw, point: Point) -> i32;
    fn ghostty_grid_ref_cell(grid: *const GridRef, out: *mut u64) -> i32;
    fn ghostty_grid_ref_row(grid: *const GridRef, out: *mut u64) -> i32;
    fn ghostty_grid_ref_style(grid: *const GridRef, out: *mut NativeStyle) -> i32;
    fn ghostty_grid_ref_graphemes(
        grid: *const GridRef,
        buf: *mut u32,
        len: usize,
        written: *mut usize,
    ) -> i32;
    fn ghostty_grid_ref_hyperlink_uri(
        grid: *const GridRef,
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
    fn ghostty_render_state_row_iterator_next_dirty(iterator: Raw, y: *mut u16) -> bool;
    fn ghostty_key_encoder_new(allocator: *const c_void, out: *mut Raw) -> i32;
    fn ghostty_key_encoder_free(encoder: Raw);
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
            ptr: NonNull::new(raw).ok_or(Error(-1))?,
            free,
        })
    }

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

/// All methods are synchronous. Rc keeps the callback allocation address-stable
/// and also makes this owner neither Send nor Sync. It outlives native teardown.
#[must_use]
pub struct GhosttyTerminal {
    terminal: Handle,
    compat: Option<&'static CompatApi>,
    // The tracked handle may outlive the terminal: native teardown invalidates
    // it, and its destructor remains valid. Never retain an untracked grid ref.
    history_marker: Option<Handle>,
    render: Handle,
    key_encoder: Handle,
    key_event: Handle,
    mouse_encoder: Handle,
    mouse_event: Handle,
    mouse_modes: Option<[bool; 8]>,
    mouse_size: Option<(u16, u16)>,
    // The key event borrows UTF-8. This owned buffer also keeps that borrow
    // valid if allocation while encoding unwinds and the caller recovers.
    key_text: String,
    events: Rc<CallbackState>,
}

/// A history suffix whose physical rows may change during a width resize.
/// The owned reference follows its first cell through native reflow/pruning.
pub struct HistoryReflow {
    pub rows: usize,
    start: Handle,
}

impl HistoryReflow {
    pub fn start_row(&self) -> Result<Option<u32>, Error> {
        GhosttyTerminal::tracked_history_position(&self.start)
    }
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
        let patch = parts.next().and_then(|s| s.parse::<u32>().ok());
        if !matches!((major, minor, patch), (Some(1), Some(minor), Some(patch)) if minor > 0 || patch >= 1)
        {
            return Err(Error(-1000));
        }
        let mut raw = ptr::null_mut();
        // SAFETY: out is writable, dimensions are validated by the library.
        check(unsafe { ghostty_terminal_new(ptr::null(), &mut raw, cols, rows) })?;
        let terminal = Handle {
            ptr: NonNull::new(raw).ok_or(Error(-1))?,
            free: ghostty_terminal_free,
        };
        // SAFETY: each constructor/destructor pair has the documented ABI.
        let mut this = unsafe {
            Self {
                terminal,
                compat: CompatApi::get(),
                history_marker: None,
                render: Handle::create(ghostty_render_state_new, ghostty_render_state_free)?,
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
        // SAFETY: userdata and callbacks are passed by value, not by reference
        // to a pointer. No callback borrows the Rust wrapper itself.
        unsafe {
            check(ghostty_terminal_set(
                raw,
                1,
                Rc::as_ptr(&this.events).cast(),
            ))?;
            check(ghostty_terminal_set(
                raw,
                2,
                output_callback as *const () as *const c_void,
            ))?;
            check(ghostty_terminal_set(
                raw,
                3,
                bell_callback as *const () as *const c_void,
            ))?;
            check(ghostty_terminal_set(
                raw,
                6,
                title_callback as *const () as *const c_void,
            ))?;
            check(ghostty_terminal_set(
                raw,
                27,
                clipboard_callback as *const () as *const c_void,
            ))?;
            check(ghostty_terminal_set(
                raw,
                42,
                hold_callback as *const () as *const c_void,
            ))?;
        }
        // Bound native history independently of the editor's queue. Native
        // limits are page-granular; copied rows remain owned by the editor.
        this.set_scrollback_limit(100_000)?;
        check(unsafe {
            ghostty_mouse_encoder_set(this.mouse_encoder.raw(), 5, (&true as *const bool).cast())
        })?;
        this.set_option(41, &true)?;
        // Match Neovim's extended grapheme clusters by default, including
        // after RIS. The default-mode option still permits explicit DEC 2027
        // changes from terminal applications.
        this.set_option(
            34,
            &ModeConfig {
                mode: 2027,
                value: true,
            },
        )?;
        if let Some(api) = this.compat {
            // SAFETY: the handle is owned and live; the isolated capability
            // probe accepted these exact flags in the companion ABI.
            check(unsafe { (api.set)(this.terminal.raw(), api.flags) })?;
        }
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
        // All uses are private and use the header's exact input type. The
        // library copies scalar options synchronously and never retains value.
        check(unsafe { ghostty_terminal_set(self.terminal.raw(), key, (value as *const T).cast()) })
    }

    #[cfg(test)]
    pub fn write(&mut self, bytes: &[u8]) {
        unsafe { ghostty_terminal_vt_write(self.terminal.raw(), bytes.as_ptr(), bytes.len()) }
    }

    pub fn write_until(&mut self, bytes: &[u8], boundaries: u32) -> Result<WriteStop, Error> {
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
        if result != NO_VALUE {
            check(result)?;
        }
        Ok(stop)
    }

    pub fn resize(&mut self, cols: u16, rows: u16) -> Result<(), Error> {
        check(unsafe { ghostty_terminal_resize(self.terminal.raw(), cols, rows, 1, 1) })
    }

    /// Find the first retained history row that can change on a width resize.
    /// Short, unwrapped rows before it need no editor-buffer replacement.
    pub fn history_reflow(
        &self,
        cols: u16,
        retained: usize,
    ) -> Result<Option<HistoryReflow>, Error> {
        // SAFETY: these data keys return the documented dimension/screen types.
        let old_cols = unsafe { self.get::<u16>(1)? };
        if cols == old_cols
            || retained == 0
            || (self.compat.is_none() && unsafe { self.get::<u32>(6)? } == 1)
        {
            return Ok(None);
        }
        let rows = self.history_rows()?;
        let grid_ref = self.compat.map_or(
            ghostty_terminal_grid_ref as unsafe extern "C" fn(Raw, Point, *mut GridRef) -> i32,
            |api| api.grid_ref,
        );
        for row in rows.saturating_sub(retained)..rows {
            let point = |x| Point {
                tag: 3,
                value: PointValue {
                    coordinate: Coordinate { x, y: row as u32 },
                },
            };
            let mut grid = GridRef::default();
            let mut raw_row = 0;
            let mut changes = false;
            // SAFETY: all references are local read-only snapshots. No terminal
            // mutation occurs while querying the row and its in-bounds cells.
            unsafe {
                check(grid_ref(self.terminal.raw(), point(0), &mut grid))?;
                check(ghostty_grid_ref_row(&grid, &mut raw_row))?;
                check(ghostty_row_get(
                    raw_row,
                    1,
                    (&mut changes as *mut bool).cast(),
                ))?;
                if !changes {
                    check(ghostty_row_get(
                        raw_row,
                        2,
                        (&mut changes as *mut bool).cast(),
                    ))?;
                }
                if !changes {
                    for col in cols..old_cols {
                        let mut cell = 0;
                        check(grid_ref(self.terminal.raw(), point(col), &mut grid))?;
                        check(ghostty_grid_ref_cell(&grid, &mut cell))?;
                        check(ghostty_cell_get(
                            cell,
                            4,
                            (&mut changes as *mut bool).cast(),
                        ))?;
                        if !changes && col == cols {
                            // A wide glyph straddling the new right edge has
                            // no text in its spacer tail, but still reflows.
                            let mut wide = 0u32;
                            check(ghostty_cell_get(cell, 3, (&mut wide as *mut u32).cast()))?;
                            changes = wide == 2;
                        }
                        if changes {
                            break;
                        }
                    }
                }
            }
            if changes {
                let mut raw = ptr::null_mut();
                let track = self.compat.map_or(
                    ghostty_terminal_grid_ref_track
                        as unsafe extern "C" fn(Raw, Point, *mut Raw) -> i32,
                    |api| api.track,
                );
                // SAFETY: this validated point belongs to the live primary
                // screen. The returned allocation has one RAII owner.
                check(unsafe { track(self.terminal.raw(), point(0), &mut raw) })?;
                return Ok(Some(HistoryReflow {
                    rows: rows - row,
                    start: Handle {
                        ptr: NonNull::new(raw).ok_or(Error(-1))?,
                        free: ghostty_tracked_grid_ref_free,
                    },
                }));
            }
        }
        Ok(None)
    }

    /// Grow a primary screen at the same width, restoring at most `pull_rows`
    /// from native history. Remaining new rows are blank so history already
    /// discarded by the editor cannot reappear.
    pub fn resize_growth(&mut self, cols: u16, rows: u16, pull_rows: u16) -> Result<(), Error> {
        // SAFETY: these data keys return the documented u16 dimensions.
        let (old_cols, old_rows) = unsafe { (self.get::<u16>(1)?, self.get::<u16>(2)?) };
        let growth = rows.checked_sub(old_rows).ok_or(Error(-2))?;
        if cols != old_cols || growth == 0 || pull_rows > growth {
            return Err(Error(-2));
        }
        if pull_rows == growth {
            return self.resize(cols, rows);
        }

        if pull_rows > 0 {
            let reports_size = self.mode(2048, true)?;
            if reports_size {
                self.set_option(
                    35,
                    &ModeConfig {
                        mode: 2048,
                        value: false,
                    },
                )?;
            }
            let resized = self.resize(cols, old_rows + pull_rows);
            // Restore reporting even on a failed intermediate resize. Direct
            // mode configuration does not itself emit a size response.
            let restored = if reports_size {
                self.set_option(
                    35,
                    &ModeConfig {
                        mode: 2048,
                        value: true,
                    },
                )
            } else {
                Ok(())
            };
            resized.and(restored)?;
        }

        // The owner initializes resize-pull to true and no other method changes
        // it. Both resizes dispatch only into the owned event queue: a render
        // hold ends once, before the one final-size response is delivered.
        self.set_option(41, &false)?;
        let resized = self.resize(cols, rows);
        let restored = self.set_option(41, &true);
        resized.and(restored)
    }

    pub fn reset(&mut self) {
        unsafe { ghostty_terminal_reset(self.terminal.raw()) }
        self.mouse_modes = None;
        self.mouse_size = None;
    }

    pub fn set_scrollback_limit(&mut self, lines: usize) -> Result<(), Error> {
        self.set_option(28, &usize::MAX)?;
        self.set_option(29, &lines)
    }

    fn history_rows(&self) -> Result<usize, Error> {
        if let Some(api) = self.compat {
            let mut rows = 0;
            // SAFETY: the extension copies the primary screen's row count.
            check(unsafe { (api.history_rows)(self.terminal.raw(), &mut rows) })?;
            Ok(rows)
        } else {
            // Without the extension, callers synchronize only on primary.
            unsafe { self.get(15) }
        }
    }

    /// Position of the last marked history row in the primary screen's full
    /// grid, including history. A discarded/reset marker returns `None`.
    /// The coordinate is copied; no native grid reference leaves this call.
    pub fn last_history_position(&self) -> Result<Option<u32>, Error> {
        let Some(marker) = &self.history_marker else {
            return Ok(None);
        };
        let mut marker_grid = GridRef::default();
        // SAFETY: snapshot the live tracked reference immediately before these
        // read-only queries. No write, resize or render update occurs while the
        // untracked references are in use, and neither escapes this method.
        let result = unsafe { ghostty_tracked_grid_ref_snapshot(marker.raw(), &mut marker_grid) };
        if result == NO_VALUE {
            return Ok(None);
        }
        // Some native builds omit snapshot support while still providing
        // tracked coordinates. Keep the optimization optional on those builds.
        if result == UNSUPPORTED {
            return Self::tracked_history_position(marker);
        }
        check(result)?;
        let mut active_top = GridRef::default();
        let point = Point {
            tag: 0,
            value: PointValue {
                coordinate: Coordinate { x: 0, y: 0 },
            },
        };
        // SAFETY: ACTIVE (0, 0) exists for every initialized terminal. GridRef's
        // documented read-only node/y fields identify a page and row within it.
        let grid_ref = self.compat.map_or(
            ghostty_terminal_grid_ref as unsafe extern "C" fn(Raw, Point, *mut GridRef) -> i32,
            |api| api.grid_ref,
        );
        check(unsafe { grid_ref(self.terminal.raw(), point, &mut active_top) })?;
        if marker_grid.node == active_top.node {
            // Most history-tail queries are on the active area's first page.
            // Derive their absolute row without walking all historical pages.
            let history = i64::try_from(self.history_rows()?).map_err(|_| Error(-2))?;
            let offset = i64::from(marker_grid.y) - i64::from(active_top.y);
            let row = history
                .checked_add(offset)
                .and_then(|y| u32::try_from(y).ok())
                .ok_or(Error(-2))?;
            return Ok(Some(row));
        }
        Self::tracked_history_position(marker)
    }

    fn tracked_history_position(marker: &Handle) -> Result<Option<u32>, Error> {
        let mut coordinate = Coordinate { x: 0, y: 0 };
        // SAFETY: the unique tracked handle is live, including after a native
        // reset. Tag 2 requests screen coordinates; the output has the ABI type.
        let result = unsafe { ghostty_tracked_grid_ref_point(marker.raw(), 2, &mut coordinate) };
        if result == NO_VALUE {
            return Ok(None);
        }
        check(result)?;
        Ok(Some(coordinate.y))
    }

    /// Mark the newest primary history row after it is mirrored into the
    /// editor. Accessing it while alternate is active requires the extension.
    pub fn track_last_history(&mut self, rows: usize) -> Result<(), Error> {
        let Some(row) = rows.checked_sub(1) else {
            self.history_marker = None;
            return Ok(());
        };
        let point = Point {
            tag: 3,
            value: PointValue {
                coordinate: Coordinate {
                    x: 0,
                    y: row.try_into().map_err(|_| Error(-2))?,
                },
            },
        };
        // The upstream retarget API always selects the active screen. A resize
        // on alternate needs a fresh handle explicitly attached to primary.
        let alternate = self.compat.is_some() && unsafe { self.get::<u32>(6)? } == 1;
        if !alternate && let Some(marker) = &self.history_marker {
            // SAFETY: the handle was created by this same terminal. Resetting
            // an invalidated marker is supported and restores its value.
            return check(unsafe {
                ghostty_tracked_grid_ref_set(marker.raw(), self.terminal.raw(), point)
            });
        }
        let mut raw = ptr::null_mut();
        // SAFETY: the terminal is live and out receives one owned handle.
        // Native validation rejects out-of-range history coordinates.
        let track = self.compat.map_or(
            ghostty_terminal_grid_ref_track as unsafe extern "C" fn(Raw, Point, *mut Raw) -> i32,
            |api| api.track,
        );
        check(unsafe { track(self.terminal.raw(), point, &mut raw) })?;
        self.history_marker = Some(Handle {
            ptr: NonNull::new(raw).ok_or(Error(-1))?,
            free: ghostty_tracked_grid_ref_free,
        });
        Ok(())
    }

    pub fn set_cursor_defaults(&mut self, style: u32, blink: bool) -> Result<(), Error> {
        self.set_option(23, &style)?;
        self.set_option(24, &blink)
    }

    /// Keep Neovim's protocol identity independently of the implementation.
    /// The atomics let the existing LuaJIT DA1 compatibility shim stay live.
    pub fn set_identity(
        &mut self,
        primary: &'static [AtomicU8],
        version: &'static [u8],
    ) -> Result<(), Error> {
        self.events.primary.set(primary);
        self.events.version.set(version);
        unsafe {
            check(ghostty_terminal_set(
                self.terminal.raw(),
                9,
                device_callback as *const () as *const c_void,
            ))?;
            check(ghostty_terminal_set(
                self.terminal.raw(),
                5,
                version_callback as *const () as *const c_void,
            ))
        }
    }

    pub fn palette(&self) -> Result<[[u8; 3]; 256], Error> {
        let mut palette = [[0u8; 3]; 256];
        check(unsafe {
            ghostty_terminal_get(self.terminal.raw(), 21, palette.as_mut_ptr().cast())
        })?;
        Ok(palette)
    }

    pub fn set_palette(&mut self, index: u8, color: [u8; 3]) -> Result<(), Error> {
        let mut palette = self.palette()?;
        palette[usize::from(index)] = color;
        self.set_option(15, &palette)
    }

    pub fn set_palette_all(&mut self, palette: &[[u8; 3]; 256]) -> Result<(), Error> {
        self.set_option(15, palette)
    }

    pub fn mode(&self, number: u16, dec: bool) -> Result<bool, Error> {
        if number > 0x7fff {
            return Err(Error(-2));
        }
        let mut config = ModeConfig {
            mode: number | if dec { 0 } else { 0x8000 },
            value: false,
        };
        check(unsafe {
            ghostty_terminal_get(
                self.terminal.raw(),
                37,
                (&mut config as *mut ModeConfig).cast(),
            )
        })?;
        Ok(config.value)
    }

    pub fn snapshot(&self) -> Result<TerminalState, Error> {
        let mut cursor_style = 0u32;
        let mut cursor_blink = false;
        // SAFETY: exact output types for each public data key; no grid refs are
        // alive while the render cache is updated.
        unsafe {
            check(ghostty_render_state_update(
                self.render.raw(),
                self.terminal.raw(),
            ))?;
            check(ghostty_render_state_get(
                self.render.raw(),
                10,
                (&mut cursor_style as *mut u32).cast(),
            ))?;
            check(ghostty_render_state_get(
                self.render.raw(),
                12,
                (&mut cursor_blink as *mut bool).cast(),
            ))?;
            Ok(TerminalState {
                cols: self.get(1)?,
                rows: self.get(2)?,
                cursor_x: self.get(3)?,
                cursor_y: self.get(4)?,
                cursor_visible: self.get(7)?,
                cursor_blink,
                cursor_style,
                alternate: self.get::<u32>(6)? == 1,
                mouse_tracking: self.get(11)?,
                scrollback_rows: self.history_rows()?,
            })
        }
    }

    /// The smallest row range containing all damage since `clear_damage`.
    /// Render updates accumulate damage, including updates made at parser
    /// boundaries before a screen flush. The editor uses one invalid interval,
    /// so separate dirty rows deliberately include intervening clean rows.
    pub fn damaged_rows(&self) -> Result<Option<Range<u16>>, Error> {
        let mut dirty = 0u32;
        // SAFETY: these keys have the exact scalar/handle output types below.
        // The temporary iterator is dropped before returning, so no borrowed
        // row data survives a render update or an editor callback.
        unsafe {
            check(ghostty_render_state_get(
                self.render.raw(),
                3,
                (&mut dirty as *mut u32).cast(),
            ))?;
            match dirty {
                0 => Ok(None),
                2 => {
                    let mut rows = 0u16;
                    check(ghostty_render_state_get(
                        self.render.raw(),
                        2,
                        (&mut rows as *mut u16).cast(),
                    ))?;
                    Ok(Some(0..rows))
                }
                1 => {
                    let iterator = Handle::create(
                        ghostty_render_state_row_iterator_new,
                        ghostty_render_state_row_iterator_free,
                    )?;
                    // The getter populates the supplied iterator handle; it
                    // does not return a new allocation through this pointer.
                    let mut raw = iterator.raw();
                    check(ghostty_render_state_get(
                        self.render.raw(),
                        4,
                        (&mut raw as *mut Raw).cast(),
                    ))?;
                    let mut row = 0u16;
                    if !ghostty_render_state_row_iterator_next_dirty(iterator.raw(), &mut row) {
                        return Ok(None);
                    }
                    let start = row;
                    let mut end = row + 1;
                    while ghostty_render_state_row_iterator_next_dirty(iterator.raw(), &mut row) {
                        end = row + 1;
                    }
                    Ok(Some(start..end))
                }
                _ => Err(Error(-2)),
            }
        }
    }

    /// Acknowledge damage only after the editor has accepted the complete
    /// invalid interval. This never clears writes not yet captured by snapshot.
    pub fn clear_damage(&mut self) -> Result<(), Error> {
        // SAFETY: the render owner is live and no iterator remains borrowed.
        check(unsafe { ghostty_render_state_clean(self.render.raw()) })
    }

    pub fn cell(&self, row: u32, col: u16, history: bool) -> Result<Cell, Error> {
        let point = Point {
            tag: if history { 3 } else { 0 },
            value: PointValue {
                coordinate: Coordinate { x: col, y: row },
            },
        };
        let mut grid = GridRef::default();
        let mut raw_cell = 0;
        let mut raw_row = 0;
        let mut native_style = NativeStyle::default();
        let mut wide = 0u32;
        let mut content = 0u32;
        let mut wrapped = false;
        let mut continuation = false;
        let mut protected = false;
        // SAFETY: grid refs remain local to this nonmutating method. Every
        // getter receives the precise type documented for its key.
        unsafe {
            if history && let Some(api) = self.compat {
                check((api.grid_ref)(self.terminal.raw(), point, &mut grid))?;
            } else {
                check(ghostty_terminal_grid_ref(
                    self.terminal.raw(),
                    point,
                    &mut grid,
                ))?;
            }
            check(ghostty_grid_ref_cell(&grid, &mut raw_cell))?;
            check(ghostty_grid_ref_row(&grid, &mut raw_row))?;
            check(ghostty_grid_ref_style(&grid, &mut native_style))?;
            check(ghostty_cell_get(
                raw_cell,
                3,
                (&mut wide as *mut u32).cast(),
            ))?;
            check(ghostty_cell_get(
                raw_cell,
                2,
                (&mut content as *mut u32).cast(),
            ))?;
            check(ghostty_cell_get(
                raw_cell,
                8,
                (&mut protected as *mut bool).cast(),
            ))?;
            check(ghostty_row_get(
                raw_row,
                1,
                (&mut wrapped as *mut bool).cast(),
            ))?;
            check(ghostty_row_get(
                raw_row,
                2,
                (&mut continuation as *mut bool).cast(),
            ))?;
        }
        let mut text = vec![0u32; 8];
        let mut count = 0;
        let result =
            unsafe { ghostty_grid_ref_graphemes(&grid, text.as_mut_ptr(), text.len(), &mut count) };
        if result == OUT_OF_SPACE {
            text.resize(count, 0);
            check(unsafe {
                ghostty_grid_ref_graphemes(&grid, text.as_mut_ptr(), text.len(), &mut count)
            })?;
        } else {
            check(result)?;
        }
        text.truncate(count);
        let mut hyperlink = Vec::new();
        let mut size = 0;
        let result =
            unsafe { ghostty_grid_ref_hyperlink_uri(&grid, ptr::null_mut(), 0, &mut size) };
        if result == OUT_OF_SPACE {
            hyperlink.resize(size, 0);
            check(unsafe {
                ghostty_grid_ref_hyperlink_uri(
                    &grid,
                    hyperlink.as_mut_ptr(),
                    hyperlink.len(),
                    &mut size,
                )
            })?;
            hyperlink.truncate(size);
        } else {
            check(result)?;
        }
        let mut style = Style {
            fg: native_style.fg.color(),
            bg: native_style.bg.color(),
            underline: native_style.underline.color(),
            flags: native_style.flags,
        };
        if content == 2 {
            let mut index = 0u8;
            check(unsafe { ghostty_cell_get(raw_cell, 10, (&mut index as *mut u8).cast()) })?;
            style.bg = Color::Indexed(index);
        } else if content == 3 {
            let mut rgb = [0u8; 3];
            check(unsafe { ghostty_cell_get(raw_cell, 11, rgb.as_mut_ptr().cast()) })?;
            style.bg = Color::Rgb(rgb);
        }
        let mut width = match wide {
            1 => 2,
            2 => 0,
            _ => 1,
        };
        if text.first() == Some(&0xfeff)
            && let Some(api) = self.compat.filter(|api| api.flags & 4 != 0)
            && let Some(feff_width) = api.feff_width
        {
            // SAFETY: the private getter reads this live local grid reference.
            // Its span excludes cells whose reserved positions were overwritten,
            // so the editor cannot hide ordinary text after the FEFF scalar.
            check(unsafe { feff_width(&grid, &mut width) })?;
            if !(1..=6).contains(&width) {
                return Err(Error(-2));
            }
        }
        Ok(Cell {
            text,
            width,
            style,
            hyperlink,
            wrapped,
            continuation,
            protected,
        })
    }

    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut *self.events.events.borrow_mut())
    }

    /// `key` and `mods` are the public GhosttyKey / GhosttyMods values.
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
        unsafe {
            check(ghostty_key_encoder_set_from_terminal(
                self.key_encoder.raw(),
                self.terminal.raw(),
            ))?;
            check(ghostty_key_event_set_action(self.key_event.raw(), 1))?;
            check(ghostty_key_event_set_key(self.key_event.raw(), key))?;
            check(ghostty_key_event_set_mods(self.key_event.raw(), mods))?;
            check(ghostty_key_event_set_unshifted_codepoint(
                self.key_event.raw(),
                unshifted,
            ))?;
            // The event borrows owned bytes which outlive it. Clear its text
            // after encoding as well as before any future buffer mutation.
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

    /// Native mouse actions: 0 press, 1 release, 2 motion. Buttons: 1 left,
    /// 2 right, 3 middle, 4/5 wheel up/down. Coordinates are zero-based cells.
    pub fn encode_mouse(
        &mut self,
        action: u32,
        button: Option<u32>,
        row: u16,
        col: u16,
        mods: u16,
        any_pressed: bool,
    ) -> Result<Vec<u8>, Error> {
        let cols = unsafe { self.get::<u16>(1)? };
        let rows = unsafe { self.get::<u16>(2)? };
        let mut modes = [false; 8];
        for (slot, number) in modes
            .iter_mut()
            .zip([9, 1000, 1002, 1003, 1005, 1006, 1015, 1016])
        {
            *slot = self.mode(number, true)?;
        }
        let size = MouseSize {
            size: size_of::<MouseSize>(),
            screen_width: u32::from(cols),
            screen_height: u32::from(rows),
            cell_width: 1,
            cell_height: 1,
            padding_top: 0,
            padding_bottom: 0,
            padding_right: 0,
            padding_left: 0,
        };
        unsafe {
            // 1.0.1 clears motion deduplication even if setters do not change
            // values. Only resynchronize when terminal modes or size change.
            if self.mouse_modes != Some(modes) {
                check(ghostty_mouse_encoder_set_from_terminal(
                    self.mouse_encoder.raw(),
                    self.terminal.raw(),
                ))?;
                self.mouse_modes = Some(modes);
            }
            if self.mouse_size != Some((cols, rows)) {
                check(ghostty_mouse_encoder_set(
                    self.mouse_encoder.raw(),
                    3,
                    (&size as *const MouseSize).cast(),
                ))?;
                self.mouse_size = Some((cols, rows));
            }
            check(ghostty_mouse_encoder_set(
                self.mouse_encoder.raw(),
                4,
                (&any_pressed as *const bool).cast(),
            ))?;
            check(ghostty_mouse_event_set_action(
                self.mouse_event.raw(),
                action,
            ))?;
            if let Some(button) = button {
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
    if result == OUT_OF_SPACE {
        bytes.resize(count, 0);
        check(encode(bytes.as_mut_ptr(), bytes.len(), &mut count))?;
    } else {
        check(result)?;
    }
    bytes.truncate(count);
    Ok(bytes)
}

// Native callbacks execute on the calling thread, with the userdata allocation
// alive. The queue is never borrowed across a native call; callbacks cannot
// invoke user code. Abort on an unexpected panic instead of unwinding into Zig.
fn callback(f: impl FnOnce()) {
    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).is_err() {
        std::process::abort();
    }
}

unsafe fn push(user: Raw, event: Event) {
    unsafe { &*user.cast::<CallbackState>() }
        .events
        .borrow_mut()
        .push(event);
}

unsafe extern "C" fn version_callback(_: Raw, user: Raw) -> NativeString {
    let version = unsafe { &*user.cast::<CallbackState>() }.version.get();
    NativeString {
        ptr: version.as_ptr(),
        len: version.len(),
    }
}

unsafe extern "C" fn device_callback(_: Raw, user: Raw, out: *mut DeviceAttributes) -> bool {
    // The library zeroes the complete output object. Parse only numeric DA1
    // fields into its frozen layout, never retaining an editor-state borrow.
    let state = unsafe { &*user.cast::<CallbackState>() };
    let out = unsafe { &mut *out };
    let mut field = 0usize;
    let mut number = 0u16;
    for byte in state
        .primary
        .get()
        .iter()
        .map(|b| b.load(Ordering::Relaxed))
        .chain(std::iter::once(0))
    {
        match byte {
            b'0'..=b'9' => {
                number = number
                    .saturating_mul(10)
                    .saturating_add(u16::from(byte - b'0'))
            }
            b';' | 0 => {
                if field == 0 {
                    out.primary.conformance_level = number;
                } else if field <= 64 {
                    out.primary.features[field - 1] = number;
                    out.primary.num_features = field;
                }
                field += 1;
                number = 0;
                if byte == 0 {
                    break;
                }
            }
            _ => return false,
        }
    }
    out.secondary.device_type = 0;
    out.secondary.firmware_version = 100;
    out.secondary.rom_cartridge = 0;
    true
}

unsafe extern "C" fn output_callback(_: Raw, user: Raw, bytes: *const u8, len: usize) {
    callback(|| unsafe { push(user, Event::Output(NativeString { ptr: bytes, len }.copy())) });
}

unsafe extern "C" fn bell_callback(_: Raw, user: Raw) {
    callback(|| unsafe { push(user, Event::Bell) });
}

unsafe extern "C" fn title_callback(terminal: Raw, user: Raw) {
    callback(|| unsafe {
        let mut title = NativeString::default();
        if ghostty_terminal_get(terminal, 12, (&mut title as *mut NativeString).cast()) == 0 {
            push(user, Event::Title(title.copy()));
        }
    });
}

unsafe extern "C" fn hold_callback(_: Raw, user: Raw, held: bool) {
    callback(|| unsafe { push(user, Event::RenderHold(held)) });
}

unsafe extern "C" fn clipboard_callback(_: Raw, user: Raw, write: *const ClipboardWrite) {
    callback(|| unsafe {
        let write = &*write;
        let contents = if write.contents_len == 0 {
            &[]
        } else {
            std::slice::from_raw_parts(write.contents, write.contents_len)
        };
        let content = contents
            .iter()
            .find(|c| c.mime.copy().starts_with(b"text/plain"));
        if contents.is_empty() || content.is_some() {
            push(
                user,
                Event::Clipboard {
                    selection: write.location,
                    data: content.map(|c| c.data.copy()).unwrap_or_default(),
                },
            );
        }
        // Defer the editor/provider operation. OSC 52 has no acknowledgement;
        // protocols requiring synchronous success must receive UNSUPPORTED.
        let reply = ClipboardReply {
            size: size_of::<ClipboardReply>(),
            result: 2,
            remember: false,
        };
        (write.reply)(write, &reply);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn render_damage_accumulates_until_acknowledged() {
        let mut terminal = GhosttyTerminal::new(12, 5).unwrap();
        terminal.snapshot().unwrap();
        assert_eq!(terminal.damaged_rows().unwrap(), Some(0..5));
        terminal.clear_damage().unwrap();
        assert_eq!(terminal.damaged_rows().unwrap(), None);

        // Ghostty conservatively dirties the old cursor row when it moves.
        terminal.write(b"\x1b[2;1H");
        terminal.snapshot().unwrap();
        terminal.clear_damage().unwrap();
        terminal.write(b"one");
        terminal.snapshot().unwrap();
        assert_eq!(terminal.damaged_rows().unwrap(), Some(1..2));
        // Parser/string boundaries can update the render cache more than
        // once without any intervening display acknowledgement.
        terminal.snapshot().unwrap();
        terminal.write(b"\x1b[4;1Htwo");
        terminal.snapshot().unwrap();
        assert_eq!(terminal.damaged_rows().unwrap(), Some(1..4));
        terminal.clear_damage().unwrap();

        terminal.write(b"\x1b[1;1H");
        terminal.snapshot().unwrap();
        terminal.clear_damage().unwrap();
        terminal.write(b"\x1b]2;title\x07");
        terminal.snapshot().unwrap();
        assert_eq!(terminal.damaged_rows().unwrap(), None);
        // Cleaning a captured frame must not acknowledge a later write that
        // has not yet been copied into the render state.
        terminal.write(b"x");
        terminal.clear_damage().unwrap();
        terminal.snapshot().unwrap();
        assert_eq!(terminal.damaged_rows().unwrap(), Some(0..1));
    }

    #[test]
    fn palette_resize_alternate_screen_and_reset_require_full_damage() {
        let mut terminal = GhosttyTerminal::new(12, 5).unwrap();
        terminal.snapshot().unwrap();
        terminal.clear_damage().unwrap();
        terminal.set_palette(1, [12, 34, 56]).unwrap();
        terminal.snapshot().unwrap();
        assert_eq!(terminal.damaged_rows().unwrap(), Some(0..5));
        terminal.clear_damage().unwrap();

        for data in [b"\x1b[?1049h".as_slice(), b"\x1b[?1049l"] {
            terminal.write(data);
            terminal.snapshot().unwrap();
            assert_eq!(terminal.damaged_rows().unwrap(), Some(0..5));
            terminal.clear_damage().unwrap();
        }
        terminal.resize(14, 6).unwrap();
        terminal.snapshot().unwrap();
        assert_eq!(terminal.damaged_rows().unwrap(), Some(0..6));
        terminal.clear_damage().unwrap();
        terminal.reset();
        terminal.snapshot().unwrap();
        assert_eq!(terminal.damaged_rows().unwrap(), Some(0..6));
    }

    #[test]
    fn split_utf8_wide_cells_and_owned_snapshots() {
        let mut terminal = GhosttyTerminal::new(8, 3).unwrap();
        let bytes = "你e\u{301}".as_bytes();
        for byte in bytes {
            terminal.write(&[*byte]);
        }
        let wide = terminal.cell(0, 0, false).unwrap();
        assert_eq!(wide.text, vec!['你' as u32]);
        assert_eq!(wide.width, 2);
        assert_eq!(terminal.cell(0, 1, false).unwrap().width, 0);
        assert_eq!(
            terminal.cell(0, 2, false).unwrap().text,
            vec!['e' as u32, 0x301]
        );
        terminal.reset();
        drop(terminal);
        assert_eq!(wide.text, vec!['你' as u32]);
    }

    #[test]
    fn callbacks_and_string_boundaries_preserve_owned_data() {
        let mut terminal = GhosttyTerminal::new(8, 3).unwrap();
        let bytes = b"hi\x1b]2;title\x07\x1b[6n";
        let start = terminal.write_until(bytes, STRING_BOUNDARIES).unwrap();
        assert_eq!(start.reached, 1 << 5);
        let end = terminal
            .write_until(&bytes[start.consumed..], STRING_BOUNDARIES)
            .unwrap();
        assert_eq!(end.reached, 1 << 6);
        assert_eq!(end.end, 4);
        terminal.write(&bytes[start.consumed + end.consumed..]);
        let events = terminal.take_events();
        drop(terminal);
        assert!(events.contains(&Event::Title(b"title".to_vec())));
        assert!(events.contains(&Event::Output(b"\x1b[1;3R".to_vec())));
    }

    #[test]
    fn invalid_dimensions_and_live_mode_key_encoding() {
        assert!(GhosttyTerminal::new(0, 3).is_err());
        let mut terminal = GhosttyTerminal::new(8, 3).unwrap();
        assert_eq!(terminal.encode_key(78, 0, "", 0).unwrap(), b"\x1b[A");
        terminal.write(b"\x1b[?1h");
        assert_eq!(terminal.encode_key(78, 0, "", 0).unwrap(), b"\x1bOA");
        terminal.resize(10, 4).unwrap();
        assert_eq!(terminal.snapshot().unwrap().rows, 4);
    }

    #[test]
    fn native_styles_links_history_and_clipboard_are_owned() {
        let mut terminal = GhosttyTerminal::new(8, 2).unwrap();
        terminal.write(b"\x1b[1;38;5;2;48;2;10;20;30m\x1b]8;;https://example.com\x07x\x1b]8;;\x07\r\nsecond\r\nthird");
        assert_eq!(terminal.snapshot().unwrap().scrollback_rows, 1);
        let cell = terminal.cell(0, 0, true).unwrap();
        assert_eq!(cell.style.fg, Color::Indexed(2));
        assert_eq!(cell.style.bg, Color::Rgb([10, 20, 30]));
        assert_ne!(cell.style.flags & 1, 0);
        assert_eq!(cell.hyperlink, b"https://example.com");
        terminal.write(b"\x1b]52;c;aGVsbG8=\x07");
        assert!(terminal.take_events().contains(&Event::Clipboard {
            selection: 0,
            data: b"hello".to_vec()
        }));
        drop(terminal);
        assert_eq!(cell.text, vec!['x' as u32]);
    }

    #[test]
    fn history_reflow_tracks_changed_suffix_and_releases_invalidated_references() {
        let mut terminal = GhosttyTerminal::new(12, 4).unwrap();
        terminal.write(b"one\r\nabcdefghijklmnopqrstuvwx\r\nx\r\ny\r\n> ");
        let reflow = terminal.history_reflow(6, 100).unwrap().unwrap();
        assert_eq!(reflow.rows, 1);
        assert_eq!(reflow.start_row().unwrap(), Some(1));
        terminal.resize(6, 4).unwrap();
        assert_eq!(reflow.start_row().unwrap(), Some(1));
        assert_eq!(terminal.snapshot().unwrap().scrollback_rows, 4);
        terminal.reset();
        assert_eq!(reflow.start_row().unwrap(), None);
        drop(terminal);
        assert_eq!(reflow.start_row().unwrap(), None);
    }

    #[test]
    fn history_reflow_detects_a_wide_tail_but_keeps_short_rows() {
        let mut terminal = GhosttyTerminal::new(12, 4).unwrap();
        terminal.write("one\r\nabcd界\r\nx\r\ny\r\nz\r\n> ".as_bytes());
        assert!(terminal.history_reflow(12, 100).unwrap().is_none());
        assert!(terminal.history_reflow(6, 100).unwrap().is_none());
        assert!(terminal.history_reflow(5, 0).unwrap().is_none());
        let reflow = terminal.history_reflow(5, 100).unwrap().unwrap();
        assert_eq!(reflow.rows, 1);
        assert_eq!(reflow.start_row().unwrap(), Some(1));
        terminal.resize(5, 4).unwrap();
        assert_eq!(terminal.cell(2, 0, true).unwrap().text, vec!['界' as u32]);
    }

    #[test]
    fn history_marker_distinguishes_page_eviction_from_rows_restored_on_resize() {
        let mut terminal = GhosttyTerminal::new(80, 3).unwrap();
        terminal.set_scrollback_limit(1000).unwrap();
        terminal.write(b"1\r\n2\r\n3\r\n");
        let mut previous = terminal.snapshot().unwrap().scrollback_rows;
        let mut saw_eviction = false;
        for _ in 0..10_000 {
            terminal.track_last_history(previous).unwrap();
            terminal.write(b"x\r\n");
            let current = terminal.snapshot().unwrap().scrollback_rows;
            let marker = terminal.last_history_position().unwrap().unwrap() as usize;
            // Exactly one row was appended, even if native pruning removed
            // a complete page at the opposite end of history.
            assert_eq!(current - (marker + 1), 1);
            if current < previous {
                saw_eviction = true;
                break;
            }
            previous = current;
        }
        assert!(saw_eviction, "test must cross a native page eviction");

        let before = terminal.snapshot().unwrap().scrollback_rows;
        terminal.track_last_history(before).unwrap();
        terminal.resize(80, 5).unwrap();
        let after = terminal.snapshot().unwrap().scrollback_rows;
        assert_eq!(before - after, 2);
        assert_eq!(
            terminal.last_history_position().unwrap(),
            Some(after as u32 + 1)
        );
    }

    #[test]
    fn history_marker_is_invalidated_by_clear_and_reset_and_outlives_terminal() {
        let mut terminal = GhosttyTerminal::new(8, 3).unwrap();
        terminal.write(b"1\r\n2\r\n3\r\n");
        terminal.track_last_history(1).unwrap();
        terminal.write(b"\x1b[?1049h");
        assert_eq!(terminal.last_history_position().unwrap(), Some(0));
        terminal.write(b"\x1b[?1049l\x1b[3J4\r\n");
        assert_eq!(terminal.snapshot().unwrap().scrollback_rows, 1);
        assert_eq!(terminal.last_history_position().unwrap(), None);

        terminal.track_last_history(1).unwrap();
        assert_eq!(terminal.last_history_position().unwrap(), Some(0));
        terminal.reset();
        assert_eq!(terminal.last_history_position().unwrap(), None);
        terminal.write(b"a\r\nb\r\nc\r\n");
        terminal.track_last_history(1).unwrap();
        // Failed retargeting must leave the previous marker usable.
        assert!(terminal.track_last_history(usize::MAX).is_err());
        assert_eq!(terminal.last_history_position().unwrap(), Some(0));

        let marker = terminal.history_marker.take().unwrap();
        drop(terminal);
        let mut coordinate = Coordinate { x: 0, y: 0 };
        // SAFETY: the C ABI explicitly supports querying/freeing tracked refs
        // after their terminal is freed. No untracked reference is created.
        assert_eq!(
            unsafe { ghostty_tracked_grid_ref_point(marker.raw(), 2, &mut coordinate) },
            NO_VALUE
        );
        drop(marker);
    }

    #[test]
    fn limited_history_growth_keeps_old_rows_hidden_and_reports_only_final_size() {
        for pull_rows in [0, 2, 5] {
            let mut terminal = GhosttyTerminal::new(8, 3).unwrap();
            for line in 1..=10 {
                terminal.write(format!("{line}\r\n").as_bytes());
            }
            assert_eq!(terminal.snapshot().unwrap().scrollback_rows, 8);
            terminal.write(b"\x1b[?2048h\x1b[?2026h");
            terminal.take_events();
            terminal.resize_growth(8, 8, pull_rows).unwrap();
            let state = terminal.snapshot().unwrap();
            assert_eq!((state.cols, state.rows), (8, 8));
            assert_eq!(state.scrollback_rows, usize::from(8 - pull_rows));
            for row in 0..8 {
                let actual: String = (0..8)
                    .flat_map(|col| terminal.cell(row, col, false).unwrap().text)
                    .filter_map(char::from_u32)
                    .collect();
                let first = 9 - pull_rows;
                let expected = if row < u32::from(pull_rows + 2) {
                    (u32::from(first) + row).to_string()
                } else {
                    String::new()
                };
                assert_eq!(actual, expected);
            }
            assert!(terminal.mode(2048, true).unwrap());
            assert!(!terminal.mode(2026, true).unwrap());
            assert_eq!(
                terminal.take_events(),
                vec![
                    Event::RenderHold(false),
                    Event::Output(b"\x1b[48;8;8;8;8t".to_vec()),
                ]
            );

            // The temporary no-pull option must not leak into later resizes.
            terminal.write(b"\x1b[8;1H");
            terminal.resize(8, 9).unwrap();
            assert_eq!(
                terminal.snapshot().unwrap().scrollback_rows,
                usize::from(7 - pull_rows)
            );
        }
    }

    #[test]
    fn protocol_identity_reads_live_atoms_and_mouse_deduplicates() {
        static PRIMARY: [AtomicU8; 9] = [
            AtomicU8::new(b'6'),
            AtomicU8::new(b'1'),
            AtomicU8::new(b';'),
            AtomicU8::new(b'2'),
            AtomicU8::new(b'2'),
            AtomicU8::new(b';'),
            AtomicU8::new(b'5'),
            AtomicU8::new(b'2'),
            AtomicU8::new(0),
        ];
        let mut terminal = GhosttyTerminal::new(8, 3).unwrap();
        terminal.set_identity(&PRIMARY, b"libvterm(0.3)").unwrap();
        terminal.write(b"\x1b[c\x1b[>c\x1b[>q");
        let outputs: Vec<u8> = terminal
            .take_events()
            .into_iter()
            .flat_map(|e| match e {
                Event::Output(v) => v,
                _ => Vec::new(),
            })
            .collect();
        assert_eq!(
            outputs,
            b"\x1b[?61;22;52c\x1b[>0;100;0c\x1bP>|libvterm(0.3)\x1b\\"
        );
        PRIMARY[1].store(b'2', Ordering::Relaxed);
        terminal.write(b"\x1b[c");
        assert!(
            terminal
                .take_events()
                .contains(&Event::Output(b"\x1b[?62;22;52c".to_vec()))
        );
        terminal.write(b"\x1b[?1003h\x1b[?1006h");
        assert_eq!(
            terminal.encode_mouse(2, None, 1, 2, 0, false).unwrap(),
            b"\x1b[<35;3;2M"
        );
        assert!(
            terminal
                .encode_mouse(2, None, 1, 2, 0, false)
                .unwrap()
                .is_empty()
        );
        assert!(
            !terminal
                .encode_mouse(2, None, 1, 3, 0, false)
                .unwrap()
                .is_empty()
        );
    }
}
