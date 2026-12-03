#![deny(unsafe_code)]

#[allow(unsafe_code)]
pub mod dl;
#[allow(unsafe_code)]
pub mod env;
pub mod fileio;
#[allow(unsafe_code)]
pub mod fs;
#[cfg(feature = "ghostty-vt")]
#[allow(unsafe_code)]
pub mod ghostty_vt;
pub mod input;
#[allow(unsafe_code)]
pub mod lang;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod libintl_setlocale;
#[allow(unsafe_code)]
pub mod os_win_console;
#[allow(unsafe_code)]
pub mod proc;
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) mod proc_tree;
#[cfg(windows)]
#[allow(unsafe_code)]
mod proc_windows;
#[cfg(windows)]
mod proc_windows_data;
#[allow(unsafe_code)]
pub mod pty_conpty_win;
#[allow(unsafe_code)]
pub mod pty_proc_unix;
#[allow(unsafe_code)]
pub mod pty_proc_win;
#[allow(unsafe_code)]
pub mod scandir;
#[cfg(unix)]
pub use pty_proc_unix as pty_proc;
#[cfg(windows)]
pub use pty_proc_win as pty_proc;
pub mod shell;
#[allow(unsafe_code)]
pub mod signal;
pub mod stdpaths;
#[allow(unsafe_code)]
pub mod time;
#[allow(unsafe_code)]
pub mod users;
