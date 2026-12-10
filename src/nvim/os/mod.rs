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
#[cfg(windows)]
mod big5;
#[cfg(windows)]
mod chinese;
#[cfg(windows)]
mod cns;
#[cfg(windows)]
mod composing;
#[cfg(windows)]
mod dbcs;
#[cfg(windows)]
mod escaped;
#[cfg(windows)]
mod gb18030;
#[cfg(windows)]
mod hkscs;
#[cfg(windows)]
mod hz;
#[cfg(windows)]
mod ir165;
#[cfg(windows)]
mod iso2022_jp;
#[cfg(windows)]
mod iso2022_shift;
#[cfg(windows)]
mod jis;
#[cfg(windows)]
mod korean;
pub mod shell;
#[cfg(windows)]
mod shift_jis;
#[allow(unsafe_code)]
pub mod signal;
#[cfg(windows)]
mod single_byte;
pub mod stdpaths;
#[allow(unsafe_code)]
pub mod time;
#[allow(unsafe_code)]
pub mod users;
#[cfg(windows)]
mod utf7;
