//! C-ABI entry points used by LuaJIT plugins, separate from safe editor APIs.

use crate::globals::WinPtr;
use crate::statusline::Foldinfo;
use crate::window::WinInfoInfo;

/// # Safety
/// A non-null pointer must denote a live window on the owning editor thread,
/// as returned by `find_window_by_handle`. No Rust layout is exposed to Lua.
#[unsafe(export_name = "fold_info")]
pub unsafe extern "C" fn fold_info_ffi(wp: *const WinInfoInfo, lnum: i32) -> Foldinfo {
    // Retain the window: evaluating folds can call back into Lua and close it.
    let owner = WinPtr::from(unsafe { wp.as_ref() });
    owner
        .opt()
        .map_or_else(Foldinfo::new, |win| crate::fold::fold_info(win, lnum))
}
