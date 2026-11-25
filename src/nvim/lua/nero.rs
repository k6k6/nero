//! Private diagnostics bridge. Does not change Neovim's API metadata or wire protocol.
#![forbid(unsafe_code)]

use super::converter::{
    lua_State, lua_createtable_safe, lua_push_bytes, lua_pushboolean_safe, lua_setfield,
};
use std::ffi::CStr;

fn string(lstate: *mut lua_State, key: &CStr, value: &str) {
    lua_push_bytes(lstate, value.as_bytes());
    lua_setfield(lstate, -2, key);
}

pub extern "C-unwind" fn info(lstate: *mut lua_State) -> i32 {
    lua_createtable_safe(lstate, 0, 12);
    for (key, value) in [
        (c"version", env!("CARGO_PKG_VERSION")),
        (c"commit", env!("NERO_COMMIT")),
        (c"source_dirty", env!("NERO_SOURCE_DIRTY")),
        (c"neovim_baseline", env!("NERO_NEOVIM_BASELINE")),
        (c"profile", env!("NERO_PROFILE")),
        (c"target", env!("NERO_TARGET")),
        (c"opt_level", env!("NERO_OPT_LEVEL")),
        (c"rustc", env!("NERO_RUSTC")),
    ] {
        string(lstate, key, value);
    }
    lua_pushboolean_safe(lstate, false);
    lua_setfield(lstate, -2, c"image_rendering");
    #[cfg(not(feature = "ghostty-vt"))]
    string(lstate, c"terminal_backend", "rust-vterm");
    #[cfg(feature = "ghostty-vt")]
    {
        use crate::os::ghostty_vt::{self, GhosttyTerminal};
        string(lstate, c"terminal_backend", "ghostty-vt");
        lua_createtable_safe(lstate, 0, 5);
        string(lstate, c"version", &GhosttyTerminal::version());
        string(lstate, c"link_directory", env!("NERO_GHOSTTY_LINK_DIR"));
        if let Some(path) = ghostty_vt::loaded_library_path() {
            string(lstate, c"loaded_path", &path.to_string_lossy());
        }
        super::converter::lua_pushinteger_safe(lstate, ghostty_vt::compatibility_flags() as isize);
        lua_setfield(lstate, -2, c"compatibility_flags");
        if let Some(value) = ghostty_vt::kitty_graphics_available() {
            lua_pushboolean_safe(lstate, value);
            lua_setfield(lstate, -2, c"kitty_graphics");
        }
        lua_setfield(lstate, -2, c"ghostty");
    }
    1
}
