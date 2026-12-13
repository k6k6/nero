//! Filesystem access and libuv file operations (`src/nvim/os/fs.c`).

use crate::errors::*;

#[cfg(windows)]
use crate::event::r#loop::uv_guess_handle;
use crate::event::r#loop::{
    uv_chdir, uv_cwd, uv_fs_req_cleanup, uv_strerror, uv_translate_sys_error,
};
use crate::globals::*;
#[cfg(unix)]
use crate::log::logmsg;
#[cfg(windows)]
use crate::mbyte::{mb_strnicmp, utf8_to_utf16, utf16_to_utf8};
use crate::message::{emsg, semsg, smsg, verbose_enter, verbose_leave};
#[cfg(windows)]
use crate::option::copy_option_part;
use crate::option_vars::*;
use crate::os::env::os_getenv_cstr;
#[cfg(windows)]
use crate::os::env::{os_env_exists, os_getenv_buf};
use crate::path::{
    FullName_save, append_path, dir_of_file_exists, get_past_head, gettail_dir, path_skip_sep,
    path_tail_with_sep, path_with_url, save_abs_path, to_slash, vim_ispathsep,
};
#[cfg(windows)]
use crate::path::{path_next_component, path_tail, vim_ispathsep_nocolon};
use crate::strings::gettext;
#[cfg(unix)]
use crate::strings::strerror;
use std::ffi::{CStr, c_void};
use std::ptr;

pub(crate) const MAXPATHL: usize = 4096;

#[cfg(windows)]
use crate::os::os_win_console::os_redirect_stdin_to_conin;
/// Identifies a file independently of the names that refer to it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FileID {
    pub inode: u64,
    pub device_id: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct uv_timespec_t {
    pub tv_sec: std::ffi::c_long,
    pub tv_nsec: std::ffi::c_long,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct uv_stat_t {
    pub st_dev: u64,
    pub st_mode: u64,
    pub st_nlink: u64,
    pub st_uid: u64,
    pub st_gid: u64,
    pub st_rdev: u64,
    pub st_ino: u64,
    pub st_size: u64,
    pub st_blksize: u64,
    pub st_blocks: u64,
    pub st_flags: u64,
    pub st_gen: u64,
    pub st_atim: uv_timespec_t,
    pub st_mtim: uv_timespec_t,
    pub st_ctim: uv_timespec_t,
    pub st_birthtim: uv_timespec_t,
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FileInfo {
    pub stat: uv_stat_t,
    pub prefix_off: usize,
    pub root_off: usize,
    pub rest_off: usize,
    pub r#type: i32,
}

impl FileInfo {
    #[inline]
    pub const fn new() -> Self {
        Self {
            stat: uv_stat_t {
                st_dev: 0,
                st_mode: 0,
                st_nlink: 0,
                st_uid: 0,
                st_gid: 0,
                st_rdev: 0,
                st_ino: 0,
                st_size: 0,
                st_blksize: 0,
                st_blocks: 0,
                st_flags: 0,
                st_gen: 0,
                st_atim: uv_timespec_t {
                    tv_sec: 0,
                    tv_nsec: 0,
                },
                st_mtim: uv_timespec_t {
                    tv_sec: 0,
                    tv_nsec: 0,
                },
                st_ctim: uv_timespec_t {
                    tv_sec: 0,
                    tv_nsec: 0,
                },
                st_birthtim: uv_timespec_t {
                    tv_sec: 0,
                    tv_nsec: 0,
                },
            },
            prefix_off: 0,
            root_off: 0,
            rest_off: 0,
            r#type: 0,
        }
    }
}
pub type VimAcl = *mut c_void;
#[allow(non_camel_case_types)]
pub type uv_fs_buf_t = [u64; 80];
#[cfg(any(unix, test))]
use crate::event::r#loop::{uv_fs_fchown, uv_gid_t, uv_uid_t};

const NODE_NORMAL: i32 = 0;
pub(crate) const NODE_OTHER: i32 = 2;

const K_PATH_GENERIC: i32 = 1;
#[cfg(windows)]
const K_PATH_DRIVE: i32 = 2;
#[cfg(windows)]
const K_PATH_UNC: i32 = 3;
#[cfg(windows)]
const K_PATH_DEVICE: i32 = 4;

pub(crate) const UV_EOF: i32 = -4095;
pub(crate) const UV_UNKNOWN: i32 = -4094;

pub(crate) const UV_ENOENT: i32 = if cfg!(windows) { -4058 } else { -2 };
pub(crate) const UV_EINTR: i32 = if cfg!(windows) { -4072 } else { -4 };
pub(crate) const UV_EINVAL: i32 = if cfg!(windows) { -4071 } else { -22 };
pub(crate) const UV_EIO: i32 = if cfg!(windows) { -4070 } else { -5 };
pub(crate) const UV_EROFS: i32 = if cfg!(windows) { -4043 } else { -30 };
pub(crate) const UV_ENOTSUP: i32 = if cfg!(windows) {
    -4049
} else if cfg!(target_os = "linux") {
    -95
} else {
    -45
};
pub(crate) const UV_ENOBUFS: i32 = if cfg!(windows) {
    -4060
} else if cfg!(target_os = "linux") {
    -105
} else {
    -55
};
const UV_EAGAIN: i32 = if cfg!(windows) {
    -4088
} else if cfg!(target_os = "linux") {
    -11
} else {
    -35
};

const S_IFBLK: u64 = 0o060000;
pub(crate) const S_IFLNK: u64 = 0o120000;

const R_OK: i32 = 4;
const W_OK: i32 = 2;
#[cfg(unix)]
const X_OK: i32 = 1;

pub(crate) const O_WRONLY: i32 = 1;
pub(crate) const O_RDWR: i32 = 2;
pub(crate) const O_CREAT: i32 = if cfg!(windows) {
    0x0100
} else if cfg!(target_os = "linux") {
    0o100
} else {
    0x0200
};
pub(crate) const O_TRUNC: i32 = if cfg!(any(windows, target_os = "linux")) {
    0x0200
} else {
    0x0400
};
pub(crate) const O_EXCL: i32 = if cfg!(windows) {
    0x0400
} else if cfg!(target_os = "linux") {
    0o200
} else {
    0x0800
};
pub(crate) const O_APPEND: i32 = if cfg!(target_os = "linux") {
    0o2000
} else {
    0x0008
};
pub(crate) const O_NOFOLLOW: i32 = if cfg!(windows) {
    0
} else if cfg!(all(
    target_os = "linux",
    any(target_arch = "arm", target_arch = "aarch64")
)) {
    0o100000
} else if cfg!(target_os = "linux") {
    0o400000
} else {
    0x0100
};
pub(crate) const TEMP_FILE_PATH_MAXLEN: usize = if cfg!(windows) { 260 } else { 256 };
pub(crate) const CASE_INSENSITIVE_FILENAME: bool =
    cfg!(any(target_os = "windows", target_os = "macos"));

#[cfg(windows)]
pub(crate) const O_BINARY: i32 = 0x8000;
pub(crate) const ENV_SEPCHAR: u8 = if cfg!(windows) { b';' } else { b':' };
#[cfg_attr(not(windows), cfg(test))]
pub(crate) const ENV_SEPSTR: &CStr = if cfg!(windows) { c";" } else { c":" };
pub(crate) const PATHSEP: u8 = b'/';
pub(crate) const PATHSEPSTR: &CStr = c"/";
#[cfg(not(windows))]
const F_GETFD: i32 = 1;
#[cfg(not(windows))]
const F_SETFD: i32 = 2;
#[cfg(not(windows))]
const FD_CLOEXEC: i32 = 1;

#[cfg(target_os = "linux")]
const E2BIG: i32 = 7;
#[cfg(target_os = "linux")]
const EACCES: i32 = 13;
#[cfg(target_os = "linux")]
const EPERM: i32 = 1;
#[cfg(target_os = "linux")]
const ERANGE: i32 = 34;
#[cfg(target_os = "linux")]
const ENOTSUP: i32 = 95;
#[repr(C)]
pub struct NvimStats {
    pub fsync: std::cell::Cell<i64>,
    pub redraw: std::cell::Cell<i64>,
    pub log_skip: std::cell::Cell<i16>,
}

#[repr(C)]
pub struct uv_dirent_t {
    pub name: *const u8,
    pub r#type: i32,
}

#[cfg(unix)]
#[repr(C)]
#[derive(Clone, Copy)]
pub struct iovec {
    pub iov_base: *mut c_void,
    pub iov_len: usize,
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy)]
struct GUID {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[cfg(windows)]
static CLSID_SHELL_LINK: GUID = GUID {
    data1: 0x00021401,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

#[cfg(windows)]
static IID_ISHELL_LINK_W: GUID = GUID {
    data1: 0x000214F9,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

#[cfg(windows)]
static IID_IPERSIST_FILE: GUID = GUID {
    data1: 0x0000010b,
    data2: 0x0000,
    data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

#[cfg(windows)]
#[repr(C)]
struct IShellLinkWVtbl {
    query_interface: unsafe extern "system" fn(
        this: *mut IShellLinkW,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> i32,
    add_ref: unsafe extern "system" fn(this: *mut IShellLinkW) -> u32,
    release: unsafe extern "system" fn(this: *mut IShellLinkW) -> u32,
    get_path: unsafe extern "system" fn(
        this: *mut IShellLinkW,
        psz_file: *mut u16,
        cch: i32,
        pfd: *mut c_void,
        f_flags: u32,
    ) -> i32,
}

#[cfg(windows)]
#[repr(C)]
struct IShellLinkW {
    lp_vtbl: *const IShellLinkWVtbl,
}

#[cfg(windows)]
#[repr(C)]
struct IPersistFileVtbl {
    query_interface: unsafe extern "system" fn(
        this: *mut IPersistFile,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> i32,
    add_ref: unsafe extern "system" fn(this: *mut IPersistFile) -> u32,
    release: unsafe extern "system" fn(this: *mut IPersistFile) -> u32,
    get_class_id: *const c_void,
    is_dirty: *const c_void,
    load: unsafe extern "system" fn(
        this: *mut IPersistFile,
        psz_file_name: *const u16,
        dw_mode: u32,
    ) -> i32,
}

#[cfg(windows)]
#[repr(C)]
struct IPersistFile {
    lp_vtbl: *const IPersistFileVtbl,
}

use crate::charset::NUL;

use crate::bufwrite::NODE_WRITABLE;
use crate::channel::STDIN_FILENO;
#[cfg(windows)]
use crate::event::stream::{UV_FILE, UV_TTY};
use crate::fileio::{EINTR, FILE, O_RDONLY, Off, S_IFDIR, S_IFMT, S_IFREG, iconv_t};
#[cfg(windows)]
use crate::memline::K_PATH_DEVICE_UNC;

use crate::event::r#loop::{
    uv_exepath, uv_fs_access, uv_fs_chmod, uv_fs_close, uv_fs_copyfile, uv_fs_fstat, uv_fs_fsync,
    uv_fs_get_path, uv_fs_get_ptr, uv_fs_get_statbuf, uv_fs_lstat, uv_fs_mkdir, uv_fs_mkdtemp,
    uv_fs_open, uv_fs_realpath, uv_fs_rename, uv_fs_rmdir, uv_fs_stat, uv_fs_unlink,
};
#[cfg(unix)]
use crate::event::r#loop::{uv_fs_chown, uv_fs_fchmod, uv_fs_utime};

unsafe extern "C" {
    #[cfg_attr(windows, link_name = "_errno")]
    #[cfg_attr(target_os = "linux", link_name = "__errno_location")]
    #[cfg_attr(all(not(windows), not(target_os = "linux")), link_name = "__error")]
    pub fn errno_ptr() -> *mut i32;

    #[cfg(not(windows))]
    fn readv(fd: i32, iov: *const iovec, iovcnt: i32) -> isize;

    #[cfg(target_os = "linux")]
    fn listxattr(path: *const u8, list: *mut u8, size: usize) -> isize;
    #[cfg(target_os = "linux")]
    fn getxattr(path: *const u8, name: *const u8, value: *mut c_void, size: usize) -> isize;
    #[cfg(target_os = "linux")]
    fn setxattr(
        path: *const u8,
        name: *const u8,
        value: *const c_void,
        size: usize,
        flags: i32,
    ) -> i32;

    #[link_name = "fopen"]
    pub(crate) fn c_fopen(filename: *const u8, mode: *const u8) -> *mut FILE;
    #[link_name = "freopen"]
    fn c_freopen(filename: *const u8, mode: *const u8, stream: *mut c_void) -> *mut c_void;
    pub fn fclose(stream: *mut FILE) -> i32;
    pub fn fread(ptr: *mut c_void, size: usize, nmemb: usize, stream: *mut FILE) -> usize;
    pub fn fwrite(ptr: *const c_void, size: usize, nmemb: usize, stream: *mut FILE) -> usize;
    #[link_name = "fgets"]
    pub(crate) fn c_fgets(s: *mut u8, n: i32, stream: *mut FILE) -> *mut u8;
    #[link_name = "fputs"]
    pub(crate) fn c_fputs(s: *const u8, stream: *mut FILE) -> i32;
    pub fn fgetc(stream: *mut FILE) -> i32;
    pub fn fputc(c: i32, stream: *mut FILE) -> i32;
    pub fn ungetc(c: i32, stream: *mut FILE) -> i32;
    pub fn fflush(stream: *mut FILE) -> i32;
    pub fn setbuf(stream: *mut FILE, buffer: *mut u8);
    pub fn setvbuf(stream: *mut FILE, buffer: *mut u8, mode: i32, size: usize) -> i32;
    pub fn ferror(stream: *mut FILE) -> i32;
    pub fn feof(stream: *mut FILE) -> i32;
    #[cfg(unix)]
    #[link_name = "tcdrain"]
    fn c_tcdrain(fd: i32) -> i32;
    #[cfg(unix)]
    pub fn getppid() -> i32;
    #[cfg(unix)]
    pub fn getpgid(pid: i32) -> i32;
    #[cfg(unix)]
    pub fn getpgrp() -> i32;

    #[cfg(not(windows))]
    #[link_name = "iconv_open"]
    fn c_iconv_open(tocode: *const u8, fromcode: *const u8) -> *mut c_void;
    #[cfg(not(windows))]
    pub fn iconv(
        cd: iconv_t,
        inbuf: *mut *const u8,
        inbytesleft: *mut usize,
        outbuf: *mut *mut u8,
        outbytesleft: *mut usize,
    ) -> usize;
    #[cfg(not(windows))]
    pub fn iconv_close(cd: iconv_t) -> i32;
    #[cfg_attr(windows, link_name = "_close")]
    #[cfg_attr(not(windows), link_name = "close")]
    fn c_close(fd: i32) -> i32;
    #[cfg_attr(windows, link_name = "_dup")]
    #[cfg_attr(not(windows), link_name = "dup")]
    fn c_dup(oldfd: i32) -> i32;
    #[cfg_attr(windows, link_name = "_dup2")]
    #[cfg_attr(not(windows), link_name = "dup2")]
    fn c_dup2(oldfd: i32, newfd: i32) -> i32;
    #[cfg_attr(windows, link_name = "_lseeki64")]
    #[cfg_attr(not(windows), link_name = "lseek")]
    fn c_vim_lseek(fd: i32, offset: Off, whence: i32) -> Off;
    #[cfg_attr(windows, link_name = "_fseeki64")]
    #[cfg_attr(not(windows), link_name = "fseeko")]
    pub fn vim_fseek(stream: *mut FILE, offset: Off, whence: i32) -> i32;
    #[cfg_attr(windows, link_name = "_ftelli64")]
    #[cfg_attr(not(windows), link_name = "ftello")]
    pub fn vim_ftell(stream: *mut FILE) -> Off;
    #[cfg_attr(windows, link_name = "_fdopen")]
    #[cfg_attr(not(windows), link_name = "fdopen")]
    pub(crate) fn c_fdopen(fd: i32, mode: *const u8) -> *mut FILE;
    #[cfg_attr(windows, link_name = "_fileno")]
    pub fn fileno(stream: *mut FILE) -> i32;

    #[cfg(windows)]
    pub fn _get_osfhandle(fd: i32) -> isize;
    #[cfg(windows)]
    pub fn _open_osfhandle(osfhandle: isize, flags: i32) -> i32;
    #[cfg(windows)]
    #[link_name = "_setmode"]
    fn c_setmode(fd: i32, mode: i32) -> i32;
    #[cfg(windows)]
    #[link_name = "_getdrive"]
    fn c_getdrive() -> i32;
    #[cfg(windows)]
    pub fn _read(fd: i32, buf: *mut c_void, count: u32) -> i32;
    #[cfg(windows)]
    pub fn _write(fd: i32, buf: *const c_void, count: u32) -> i32;
    #[cfg(windows)]
    fn _umask(pmode: i32) -> i32;

    #[cfg(not(windows))]
    pub fn fcntl(fd: i32, cmd: i32, ...) -> i32;
    #[cfg(not(windows))]
    #[link_name = "getuid"]
    fn c_getuid() -> u32;
    #[cfg(not(windows))]
    #[link_name = "getgid"]
    fn c_getgid() -> u32;
    #[cfg(not(windows))]
    pub fn read(fd: i32, buf: *mut c_void, count: usize) -> isize;
    #[cfg(not(windows))]
    pub fn write(fd: i32, buf: *const c_void, count: usize) -> isize;
    #[cfg(not(windows))]
    pub fn kill(pid: i32, sig: i32) -> i32;
    #[cfg(not(windows))]
    pub fn umask(mask: u32) -> u32;
    #[cfg(not(windows))]
    pub fn readlink(path: *const u8, buf: *mut u8, bufsiz: usize) -> isize;
    #[cfg(not(windows))]
    fn symlink(target: *const u8, linkpath: *const u8) -> i32;
    #[cfg(not(windows))]
    fn opendir(name: *const u8) -> *mut c_void;
    #[cfg(not(windows))]
    fn closedir(dirp: *mut c_void) -> i32;
    #[cfg(not(windows))]
    fn dirfd(dirp: *mut c_void) -> i32;
    #[cfg(not(windows))]
    fn flock(fd: i32, operation: i32) -> i32;
}

#[inline]
pub fn close(fd: i32) -> i32 {
    unsafe { c_close(fd) }
}

#[inline]
pub fn dup(oldfd: i32) -> i32 {
    unsafe { c_dup(oldfd) }
}

#[inline]
pub fn dup2(oldfd: i32, newfd: i32) -> i32 {
    unsafe { c_dup2(oldfd, newfd) }
}

#[cfg(not(windows))]
#[inline]
pub fn os_dupfd_cloexec(fd: i32, min_fd: i32) -> i32 {
    #[cfg(target_os = "linux")]
    const F_DUPFD_CLOEXEC: i32 = 1030;
    #[cfg(target_os = "macos")]
    const F_DUPFD_CLOEXEC: i32 = 67;
    #[cfg(target_os = "freebsd")]
    const F_DUPFD_CLOEXEC: i32 = 17;
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "freebsd")))]
    const F_DUPFD_CLOEXEC: i32 = 12;
    unsafe { fcntl(fd, F_DUPFD_CLOEXEC, min_fd) }
}

#[inline]
pub fn vim_lseek(fd: i32, offset: Off, whence: i32) -> Off {
    unsafe { c_vim_lseek(fd, offset, whence) }
}

#[cfg(windows)]
#[inline]
pub fn _getdrive() -> i32 {
    unsafe { c_getdrive() }
}

#[cfg(windows)]
#[inline]
pub fn _setmode(fd: i32, mode: i32) -> i32 {
    unsafe { c_setmode(fd, mode) }
}

#[cfg(unix)]
#[inline]
pub fn tcdrain(fd: i32) -> i32 {
    unsafe { c_tcdrain(fd) }
}

#[cfg(not(windows))]
#[inline]
pub fn getuid() -> u32 {
    unsafe { c_getuid() }
}

#[cfg(not(windows))]
#[inline]
pub fn getgid() -> u32 {
    unsafe { c_getgid() }
}

#[cfg(not(windows))]
#[inline]
pub fn os_readlink(path: &CStr, buf: &mut [u8]) -> isize {
    unsafe { readlink(path.as_ptr().cast(), buf.as_mut_ptr(), buf.len()) }
}

#[cfg(not(windows))]
#[inline]
pub fn os_symlink(target: &CStr, linkpath: &CStr) -> i32 {
    unsafe { symlink(target.as_ptr().cast(), linkpath.as_ptr().cast()) }
}

#[inline]
pub fn freopen(filename: &CStr, mode: &CStr, stream: &CFile) -> bool {
    !unsafe {
        c_freopen(
            filename.as_ptr().cast(),
            mode.as_ptr().cast(),
            stream.as_nonnull().as_ptr().cast(),
        )
    }
    .is_null()
}

#[cfg(not(windows))]
#[inline]
pub fn call_iconv_open(tocode: &CStr, fromcode: &CStr) -> iconv_t {
    unsafe { c_iconv_open(tocode.as_ptr().cast(), fromcode.as_ptr().cast()) as iconv_t }
}

#[cfg(windows)]
mod win_iconv {
    use super::*;
    use crate::os::cns::EucTw;
    use crate::os::composing::{self, Composing, Decoded};
    use crate::os::dbcs::{Dbcs, DecodeError};
    use crate::os::escaped::Escaped;
    use crate::os::gb18030::Gb18030;
    use crate::os::hkscs::Hkscs;
    use crate::os::hz::Hz;
    use crate::os::iso2022_jp::{self, Cp50221, Iso2022Jp};
    use crate::os::iso2022_shift::Iso2022Shift;
    use crate::os::single_byte::SingleByte;
    use crate::os::utf7::{self, Utf7};

    const E2BIG: i32 = 7;
    const EINVAL: i32 = 22;
    const EILSEQ: i32 = 42;

    #[derive(Clone, Copy)]
    enum ByteOrder {
        Little,
        Big,
    }

    impl ByteOrder {
        /// The byte order of this machine, which libiconv's internal forms
        /// use.
        const NATIVE: Self = if cfg!(target_endian = "big") {
            Self::Big
        } else {
            Self::Little
        };

        const SWAPPED: Self = match Self::NATIVE {
            Self::Little => Self::Big,
            Self::Big => Self::Little,
        };

        /// The byte order that `unit` gives if it is a byte order mark.
        /// libiconv takes a mark read in the other order, as U+FFFE, for a
        /// switch to that order, so each mark gives one order whatever the
        /// current one.
        fn of_mark(unit: &[u8]) -> Option<Self> {
            match unit {
                [0xfe, 0xff] | [0, 0, 0xfe, 0xff] => Some(Self::Big),
                [0xff, 0xfe] | [0xff, 0xfe, 0, 0] => Some(Self::Little),
                _ => None,
            }
        }

        fn u16(self, bytes: [u8; 2]) -> u16 {
            match self {
                Self::Little => u16::from_le_bytes(bytes),
                Self::Big => u16::from_be_bytes(bytes),
            }
        }

        fn u16_bytes(self, unit: u16) -> [u8; 2] {
            match self {
                Self::Little => unit.to_le_bytes(),
                Self::Big => unit.to_be_bytes(),
            }
        }

        fn u32(self, bytes: [u8; 4]) -> u32 {
            match self {
                Self::Little => u32::from_le_bytes(bytes),
                Self::Big => u32::from_be_bytes(bytes),
            }
        }

        fn u32_bytes(self, unit: u32) -> [u8; 4] {
            match self {
                Self::Little => unit.to_le_bytes(),
                Self::Big => unit.to_be_bytes(),
            }
        }
    }

    #[derive(Clone, Copy)]
    struct Utf8;

    #[derive(Clone, Copy)]
    struct Utf16(ByteOrder);

    #[derive(Clone, Copy)]
    struct Ucs2(ByteOrder);

    /// UCS-4, which holds any 32-bit value.
    #[derive(Clone, Copy)]
    struct Ucs4(ByteOrder);

    #[derive(Clone, Copy)]
    struct Utf32(ByteOrder);

    /// A Unicode form named without a byte order. As in libiconv, text in
    /// it is read big-endian until a byte order mark, which may appear
    /// anywhere, gives the order of the text after it. Text is written
    /// big-endian, after a mark in UTF-16 and UTF-32.
    #[derive(Clone, Copy)]
    struct Marked<F> {
        /// The form in the byte order of the text being read.
        form: F,
        /// Whether text has been written since the start or a reset.
        started: bool,
    }

    /// A Unicode form that `Marked` reads in either byte order.
    trait Form: Decoder + Encoder {
        /// The size of a code unit, and so of a byte order mark.
        const UNIT: usize;
        /// Whether written text starts with a byte order mark.
        const MARKS_TEXT: bool;

        fn in_order(order: ByteOrder) -> Self;

        /// Whether the form holds `value` when named without a byte order.
        fn holds(_value: u32) -> bool {
            true
        }
    }

    // UCS-2 and UTF-16 named without a byte order cannot hold U+FFFE, which
    // reads as a byte order mark in the other order.

    impl Form for Ucs2 {
        const UNIT: usize = 2;
        const MARKS_TEXT: bool = false;

        fn in_order(order: ByteOrder) -> Self {
            Self(order)
        }

        fn holds(value: u32) -> bool {
            value != 0xfffe
        }
    }

    impl Form for Utf16 {
        const UNIT: usize = 2;
        const MARKS_TEXT: bool = true;

        fn in_order(order: ByteOrder) -> Self {
            Self(order)
        }

        fn holds(value: u32) -> bool {
            value != 0xfffe
        }
    }

    impl Form for Ucs4 {
        const UNIT: usize = 4;
        const MARKS_TEXT: bool = false;

        fn in_order(order: ByteOrder) -> Self {
            Self(order)
        }

        /// ISO 10646 gives UCS-4 31 bits.
        fn holds(value: u32) -> bool {
            value <= 0x7fff_ffff
        }
    }

    impl Form for Utf32 {
        const UNIT: usize = 4;
        const MARKS_TEXT: bool = true;

        fn in_order(order: ByteOrder) -> Self {
            Self(order)
        }
    }

    impl<F: Form> Marked<F> {
        fn new() -> Self {
            Self {
                form: F::in_order(ByteOrder::Big),
                started: false,
            }
        }

        /// Starts new text, which repeats any byte order mark. As in
        /// libiconv, the byte order read so far stays.
        fn reset(&mut self) {
            self.started = false;
        }

        /// Writes `value` with `encode`, after the byte order mark that
        /// starts text in UTF-16 and UTF-32.
        #[inline(always)]
        fn write(
            &mut self,
            value: u32,
            buf: &mut [u8; 8],
            encode: impl FnOnce(&mut F, &mut [u8; 8]) -> Option<usize>,
        ) -> Option<usize> {
            if !F::holds(value) {
                return None;
            }
            if F::MARKS_TEXT && !self.started {
                return self.start(buf, encode);
            }
            encode(&mut F::in_order(ByteOrder::Big), buf)
        }

        /// Writes the byte order mark that starts text, then the first
        /// character.
        #[cold]
        #[inline(never)]
        fn start(
            &mut self,
            buf: &mut [u8; 8],
            encode: impl FnOnce(&mut F, &mut [u8; 8]) -> Option<usize>,
        ) -> Option<usize> {
            let mut unit = [0; 8];
            let len = encode(&mut F::in_order(ByteOrder::Big), &mut unit)?;
            buf[..F::UNIT].copy_from_slice(&[0, 0, 0xfe, 0xff][4 - F::UNIT..]);
            buf[F::UNIT..F::UNIT + len].copy_from_slice(&unit[..len]);
            self.started = true;
            Some(F::UNIT + len)
        }
    }

    #[derive(Clone, Copy)]
    enum WinEnc {
        Utf8(Utf8),
        Utf16(Utf16),
        Ucs2(Ucs2),
        Ucs4(Ucs4),
        Utf32(Utf32),
        MarkedUtf16(Marked<Utf16>),
        MarkedUcs2(Marked<Ucs2>),
        MarkedUcs4(Marked<Ucs4>),
        MarkedUtf32(Marked<Utf32>),
        Utf7(Utf7),
        Escaped(Escaped),
        Single(SingleByte),
        Composing(Composing),
        Dbcs(Dbcs),
        Gb18030(Gb18030),
        Hz(Hz),
        Hkscs(Hkscs),
        EucTw(EucTw),
        Iso2022Shift(Iso2022Shift),
        Iso2022Jp(Iso2022Jp),
        Cp50221(Cp50221),
    }

    /// Evaluates `$body` with `$codec` bound to the codec in `$enc`, so the
    /// body is compiled separately for each type of codec.
    macro_rules! with_codec {
        ($enc:expr, |$codec:ident| $body:expr) => {
            match $enc {
                WinEnc::Utf8($codec) => $body,
                WinEnc::Utf16($codec) => $body,
                WinEnc::Ucs2($codec) => $body,
                WinEnc::Ucs4($codec) => $body,
                WinEnc::Utf32($codec) => $body,
                WinEnc::MarkedUtf16($codec) => $body,
                WinEnc::MarkedUcs2($codec) => $body,
                WinEnc::MarkedUcs4($codec) => $body,
                WinEnc::MarkedUtf32($codec) => $body,
                WinEnc::Utf7($codec) => $body,
                WinEnc::Escaped($codec) => $body,
                WinEnc::Single($codec) => $body,
                WinEnc::Composing($codec) => $body,
                WinEnc::Dbcs($codec) => $body,
                WinEnc::Gb18030($codec) => $body,
                WinEnc::Hz($codec) => $body,
                WinEnc::Hkscs($codec) => $body,
                WinEnc::EucTw($codec) => $body,
                WinEnc::Iso2022Shift($codec) => $body,
                WinEnc::Iso2022Jp($codec) => $body,
                WinEnc::Cp50221($codec) => $body,
            }
        };
    }

    impl WinEnc {
        /// The bytes that return text written in this encoding to its
        /// initial state.
        fn reset_sequence(self) -> &'static [u8] {
            match self {
                Self::Utf7(codec) => codec.reset_sequence(),
                Self::Hz(codec) => codec.reset_sequence(),
                Self::Hkscs(codec) => codec.reset_sequence(),
                Self::Iso2022Shift(codec) => codec.reset_sequence(),
                Self::Iso2022Jp(codec) => codec.reset_sequence(),
                Self::Cp50221(codec) => codec.reset_sequence(),
                _ => &[],
            }
        }

        fn reset(&mut self) {
            match self {
                Self::MarkedUtf16(codec) => codec.reset(),
                Self::MarkedUcs2(codec) => codec.reset(),
                Self::MarkedUcs4(codec) => codec.reset(),
                Self::MarkedUtf32(codec) => codec.reset(),
                Self::Utf7(codec) => codec.reset(),
                Self::Hz(codec) => *codec = Hz::default(),
                Self::Hkscs(codec) => codec.reset(),
                Self::Iso2022Shift(codec) => codec.reset(),
                Self::Iso2022Jp(codec) => codec.reset(),
                Self::Cp50221(codec) => codec.reset(),
                _ => {}
            }
        }
    }

    struct WinIconvDesc {
        from: WinEnc,
        to: WinEnc,
        state: LoopState,
    }

    /// What the conversion loop keeps besides the codec states.
    #[derive(Default)]
    struct LoopState {
        /// A decoded character waiting for a combining mark.
        held: Option<char>,
        /// How many characters the current call replaced. The loop counts
        /// here instead of returning the count: a 16-byte result is returned
        /// through memory on Windows, which would cost the loops a register.
        replaced: usize,
    }

    /// Finds a Unicode form by the names libiconv gives it.
    fn unicode_form(name: &str) -> Option<WinEnc> {
        Some(match name {
            "utf-8" => WinEnc::Utf8(Utf8),
            "utf-16" => WinEnc::MarkedUtf16(Marked::new()),
            "utf-16be" => WinEnc::Utf16(Utf16(ByteOrder::Big)),
            "utf-16le" => WinEnc::Utf16(Utf16(ByteOrder::Little)),
            "ucs-2" | "iso-10646-ucs-2" | "csunicode" => WinEnc::MarkedUcs2(Marked::new()),
            "ucs-2be" | "unicodebig" | "unicode-1-1" | "csunicode11" => {
                WinEnc::Ucs2(Ucs2(ByteOrder::Big))
            }
            "ucs-2le" | "unicodelittle" => WinEnc::Ucs2(Ucs2(ByteOrder::Little)),
            "ucs-2-internal" => WinEnc::Ucs2(Ucs2(ByteOrder::NATIVE)),
            "ucs-2-swapped" => WinEnc::Ucs2(Ucs2(ByteOrder::SWAPPED)),
            "ucs-4" | "iso-10646-ucs-4" | "csucs4" => WinEnc::MarkedUcs4(Marked::new()),
            "ucs-4be" => WinEnc::Ucs4(Ucs4(ByteOrder::Big)),
            "ucs-4le" => WinEnc::Ucs4(Ucs4(ByteOrder::Little)),
            "ucs-4-internal" => WinEnc::Ucs4(Ucs4(ByteOrder::NATIVE)),
            "ucs-4-swapped" => WinEnc::Ucs4(Ucs4(ByteOrder::SWAPPED)),
            "utf-32" => WinEnc::MarkedUtf32(Marked::new()),
            "utf-32be" => WinEnc::Utf32(Utf32(ByteOrder::Big)),
            "utf-32le" => WinEnc::Utf32(Utf32(ByteOrder::Little)),
            "utf-7" | "unicode-1-1-utf-7" | "csunicode11utf7" => WinEnc::Utf7(Utf7::default()),
            "c99" => WinEnc::Escaped(Escaped::C99),
            "java" => WinEnc::Escaped(Escaped::Java),
            _ => return None,
        })
    }

    fn parse_win_enc(name: &str) -> Option<WinEnc> {
        let s = name.trim().to_ascii_lowercase();
        let s = s.split("//").next().unwrap_or(&s);
        if matches!(s, "hz" | "hz-gb-2312") {
            return Some(WinEnc::Hz(Hz::default()));
        }
        if matches!(s, "euc-tw" | "euctw" | "cseuctw") {
            return Some(WinEnc::EucTw(EucTw));
        }
        unicode_form(s)
            .or_else(|| Iso2022Shift::from_name(s).map(WinEnc::Iso2022Shift))
            .or_else(|| Hkscs::from_name(s).map(WinEnc::Hkscs))
            .or_else(|| SingleByte::from_name(s).map(WinEnc::Single))
            .or_else(|| Composing::from_name(s).map(WinEnc::Composing))
            .or_else(|| Dbcs::from_name(s).map(WinEnc::Dbcs))
            .or_else(|| Gb18030::from_name(s).map(WinEnc::Gb18030))
            .or_else(|| Iso2022Jp::from_name(s).map(WinEnc::Iso2022Jp))
            .or_else(|| Cp50221::from_name(s).map(WinEnc::Cp50221))
    }

    enum StepResult {
        Char(char, usize),
        /// A value that is not a character, which UCS-4 and UTF-7 can hold
        /// and libiconv passes on.
        Value(u32, usize),
        /// Consume the bytes and hold the character for a combining mark.
        Held(char, usize),
        /// Consume bytes, possibly none, that only change the decoder's
        /// state, such as escape sequences and byte order marks.
        Shift(usize),
        Incomplete,
        Invalid,
        /// Consume bytes that only change the decoder's state, such as
        /// escape sequences or byte order marks, then report the invalid
        /// bytes after them.
        InvalidAfter(usize),
    }

    /// Reads characters in one encoding.
    trait Decoder: Copy {
        const IS_UTF8: bool = false;

        /// Decodes the start of `src`, which is not empty. `held` is a
        /// decoded character waiting for a combining mark.
        fn decode_char(&mut self, held: Option<char>, src: &[u8]) -> StepResult;

        /// Returns to the state `before` a character that could not be
        /// written, so that it is read again.
        #[inline(always)]
        fn unread(&mut self, before: Self) {
            *self = before;
        }
    }

    /// Writes characters in one encoding.
    trait Encoder<const N: usize = 8>: Copy {
        /// Encodes `ch`, updating any shift state.
        fn encode_char(&mut self, ch: char, buf: &mut [u8; N]) -> Option<usize>;

        /// Space required for already buffered text, even when the next
        /// character is not representable.
        fn pending_bytes(&self) -> usize {
            0
        }

        /// Encodes a direct ASCII prefix when the target can copy it without
        /// changing its state.
        #[inline(always)]
        fn copy_utf8_prefix(&self, _src: &[u8], _out: &mut [u8]) -> usize {
            0
        }

        /// Encodes a value that is not a character, which only UCS-4 and
        /// UTF-7 can hold.
        #[inline(always)]
        fn encode_value(&mut self, _value: u32, _buf: &mut [u8; N]) -> Option<usize> {
            None
        }
    }

    // `run` calls `decode_char`, `encode_char`, and `emit` for every
    // character. Calling them out of line made conversions up to 25% slower.

    impl Decoder for Utf8 {
        const IS_UTF8: bool = true;

        #[inline(always)]
        fn decode_char(&mut self, _: Option<char>, src: &[u8]) -> StepResult {
            if src[0].is_ascii() {
                return StepResult::Char(char::from(src[0]), 1);
            }
            let width = match src[0] {
                0xc2..=0xdf => 2,
                0xe0..=0xef => 3,
                0xf0..=0xf4 => 4,
                _ => return StepResult::Invalid,
            };
            match std::str::from_utf8(&src[..src.len().min(width)]) {
                Ok(s) => {
                    let ch = s.chars().next().unwrap();
                    StepResult::Char(ch, width)
                }
                Err(e) if e.error_len().is_none() => StepResult::Incomplete,
                Err(_) => StepResult::Invalid,
            }
        }
    }

    impl Encoder for Utf8 {
        #[inline(always)]
        fn encode_char(&mut self, ch: char, buf: &mut [u8; 8]) -> Option<usize> {
            Some(ch.encode_utf8(buf).len())
        }
    }

    impl Decoder for Utf16 {
        #[inline(always)]
        fn decode_char(&mut self, _: Option<char>, src: &[u8]) -> StepResult {
            if src.len() < 2 {
                return StepResult::Incomplete;
            }
            let u1 = self.0.u16([src[0], src[1]]);
            if (0xD800..=0xDBFF).contains(&u1) {
                if src.len() < 4 {
                    return StepResult::Incomplete;
                }
                let u2 = self.0.u16([src[2], src[3]]);
                if (0xDC00..=0xDFFF).contains(&u2) {
                    let cp = 0x10000 + (((u1 - 0xD800) as u32) << 10) + ((u2 - 0xDC00) as u32);
                    if let Some(ch) = char::from_u32(cp) {
                        return StepResult::Char(ch, 4);
                    }
                }
                StepResult::Invalid
            } else {
                match char::from_u32(u32::from(u1)) {
                    Some(ch) => StepResult::Char(ch, 2),
                    None => StepResult::Invalid,
                }
            }
        }
    }

    impl Encoder for Utf16 {
        #[inline(always)]
        fn encode_char(&mut self, ch: char, buf: &mut [u8; 8]) -> Option<usize> {
            let mut units = [0u16; 2];
            let units = ch.encode_utf16(&mut units);
            for (i, &unit) in units.iter().enumerate() {
                buf[i * 2..i * 2 + 2].copy_from_slice(&self.0.u16_bytes(unit));
            }
            Some(units.len() * 2)
        }
    }

    impl Decoder for Ucs2 {
        #[inline(always)]
        fn decode_char(&mut self, _: Option<char>, src: &[u8]) -> StepResult {
            if src.len() < 2 {
                return StepResult::Incomplete;
            }
            match char::from_u32(u32::from(self.0.u16([src[0], src[1]]))) {
                Some(ch) => StepResult::Char(ch, 2),
                None => StepResult::Invalid,
            }
        }
    }

    impl Encoder for Ucs2 {
        #[inline(always)]
        fn encode_char(&mut self, ch: char, buf: &mut [u8; 8]) -> Option<usize> {
            let unit = u16::try_from(u32::from(ch)).ok()?;
            buf[..2].copy_from_slice(&self.0.u16_bytes(unit));
            Some(2)
        }
    }

    impl Decoder for Ucs4 {
        #[inline(always)]
        fn decode_char(&mut self, _: Option<char>, src: &[u8]) -> StepResult {
            if src.len() < 4 {
                return StepResult::Incomplete;
            }
            let value = self.0.u32([src[0], src[1], src[2], src[3]]);
            match char::from_u32(value) {
                Some(ch) => StepResult::Char(ch, 4),
                None => StepResult::Value(value, 4),
            }
        }
    }

    impl Encoder for Ucs4 {
        #[inline(always)]
        fn encode_char(&mut self, ch: char, buf: &mut [u8; 8]) -> Option<usize> {
            self.encode_value(u32::from(ch), buf)
        }

        #[inline(always)]
        fn encode_value(&mut self, value: u32, buf: &mut [u8; 8]) -> Option<usize> {
            buf[..4].copy_from_slice(&self.0.u32_bytes(value));
            Some(4)
        }
    }

    impl Decoder for Utf32 {
        #[inline(always)]
        fn decode_char(&mut self, _: Option<char>, src: &[u8]) -> StepResult {
            if src.len() < 4 {
                return StepResult::Incomplete;
            }
            match char::from_u32(self.0.u32([src[0], src[1], src[2], src[3]])) {
                Some(ch) => StepResult::Char(ch, 4),
                None => StepResult::Invalid,
            }
        }
    }

    impl Encoder for Utf32 {
        #[inline(always)]
        fn encode_char(&mut self, ch: char, buf: &mut [u8; 8]) -> Option<usize> {
            buf[..4].copy_from_slice(&self.0.u32_bytes(u32::from(ch)));
            Some(4)
        }
    }

    impl<F: Form> Decoder for Marked<F> {
        #[inline(always)]
        fn decode_char(&mut self, held: Option<char>, src: &[u8]) -> StepResult {
            let mut marks = 0;
            while let Some(order) = src.get(marks..marks + F::UNIT).and_then(ByteOrder::of_mark) {
                self.form = F::in_order(order);
                marks += F::UNIT;
            }
            if marks == src.len() {
                return StepResult::Shift(marks);
            }
            match self.form.decode_char(held, &src[marks..]) {
                StepResult::Char(ch, consumed) => StepResult::Char(ch, marks + consumed),
                StepResult::Value(value, consumed) if F::holds(value) => {
                    StepResult::Value(value, marks + consumed)
                }
                StepResult::Value(..) | StepResult::Invalid => StepResult::InvalidAfter(marks),
                StepResult::Incomplete if marks == 0 => StepResult::Incomplete,
                StepResult::Incomplete => StepResult::Shift(marks),
                StepResult::Held(..) | StepResult::Shift(_) | StepResult::InvalidAfter(_) => {
                    unreachable!("Unicode forms read no state of their own")
                }
            }
        }

        /// Keeps the byte order, as libiconv does when it cannot write the
        /// character after a byte order mark.
        #[inline(always)]
        fn unread(&mut self, _: Self) {}
    }

    impl<F: Form> Encoder for Marked<F> {
        #[inline(always)]
        fn encode_char(&mut self, ch: char, buf: &mut [u8; 8]) -> Option<usize> {
            self.write(u32::from(ch), buf, |form, unit| form.encode_char(ch, unit))
        }

        #[inline(always)]
        fn encode_value(&mut self, value: u32, buf: &mut [u8; 8]) -> Option<usize> {
            self.write(value, buf, |form, unit| form.encode_value(value, unit))
        }
    }

    impl Decoder for SingleByte {
        #[inline(always)]
        fn decode_char(&mut self, _: Option<char>, src: &[u8]) -> StepResult {
            match self.decode(src[0]) {
                Some(ch) => StepResult::Char(ch, 1),
                None => StepResult::Invalid,
            }
        }
    }

    impl Encoder for SingleByte {
        #[inline(always)]
        fn encode_char(&mut self, ch: char, buf: &mut [u8; 8]) -> Option<usize> {
            buf[0] = self.encode(ch)?;
            Some(1)
        }
    }

    impl Decoder for Composing {
        #[inline(always)]
        fn decode_char(&mut self, held: Option<char>, src: &[u8]) -> StepResult {
            match self.decode(held, src[0]) {
                Some(Decoded::Held(ch)) => StepResult::Held(ch, 1),
                Some(Decoded::Char(ch, consumed)) => StepResult::Char(ch, consumed),
                None => StepResult::Invalid,
            }
        }
    }

    impl Encoder for Composing {
        #[inline(always)]
        fn encode_char(&mut self, ch: char, buf: &mut [u8; 8]) -> Option<usize> {
            match self.encode(ch)? {
                composing::Encoded::Byte(b) => {
                    buf[0] = b;
                    Some(1)
                }
                composing::Encoded::Sequence(bytes) => {
                    buf[..bytes.len()].copy_from_slice(bytes);
                    Some(bytes.len())
                }
            }
        }
    }

    impl Decoder for Dbcs {
        #[inline(always)]
        fn decode_char(&mut self, _: Option<char>, src: &[u8]) -> StepResult {
            match self.decode(src) {
                Ok((ch, n)) => StepResult::Char(ch, n),
                Err(DecodeError::Invalid) => StepResult::Invalid,
                Err(DecodeError::Incomplete) => StepResult::Incomplete,
            }
        }
    }

    impl Encoder for Dbcs {
        #[inline(always)]
        fn encode_char(&mut self, ch: char, buf: &mut [u8; 8]) -> Option<usize> {
            Some(self.encode(ch)?.write_to(buf))
        }
    }

    impl Decoder for Gb18030 {
        #[inline(always)]
        fn decode_char(&mut self, _: Option<char>, src: &[u8]) -> StepResult {
            match self.decode(src) {
                Ok((ch, n)) => StepResult::Char(ch, n),
                Err(DecodeError::Invalid) => StepResult::Invalid,
                Err(DecodeError::Incomplete) => StepResult::Incomplete,
            }
        }
    }

    impl Encoder for Gb18030 {
        #[inline(always)]
        fn encode_char(&mut self, ch: char, buf: &mut [u8; 8]) -> Option<usize> {
            self.encode(ch, buf)
        }
    }

    impl From<iso2022_jp::Decoded> for StepResult {
        #[inline(always)]
        fn from(decoded: iso2022_jp::Decoded) -> Self {
            match decoded {
                iso2022_jp::Decoded::Char(ch, n) => Self::Char(ch, n),
                iso2022_jp::Decoded::Shift(n) => Self::Shift(n),
                iso2022_jp::Decoded::Incomplete => Self::Incomplete,
                iso2022_jp::Decoded::Invalid(n) => Self::InvalidAfter(n),
            }
        }
    }

    impl Decoder for Iso2022Shift {
        #[inline(always)]
        fn decode_char(&mut self, _: Option<char>, src: &[u8]) -> StepResult {
            self.decode(src).into()
        }
    }

    impl Encoder for Iso2022Shift {
        #[inline(always)]
        fn encode_char(&mut self, ch: char, buf: &mut [u8; 8]) -> Option<usize> {
            self.encode(ch, buf)
        }
    }

    impl Decoder for Hkscs {
        #[inline(always)]
        fn decode_char(&mut self, _: Option<char>, src: &[u8]) -> StepResult {
            match self.decode(src) {
                Ok((ch, n)) => StepResult::Char(ch, n),
                Err(DecodeError::Invalid) => StepResult::Invalid,
                Err(DecodeError::Incomplete) => StepResult::Incomplete,
            }
        }
    }

    impl Encoder for Hkscs {
        #[inline(always)]
        fn encode_char(&mut self, ch: char, buf: &mut [u8; 8]) -> Option<usize> {
            self.encode(ch, buf)
        }
        fn pending_bytes(&self) -> usize {
            self.reset_sequence().len()
        }
    }

    impl Decoder for EucTw {
        #[inline(always)]
        fn decode_char(&mut self, _: Option<char>, src: &[u8]) -> StepResult {
            match EucTw::decode(src) {
                Ok((ch, n)) => StepResult::Char(ch, n),
                Err(DecodeError::Invalid) => StepResult::Invalid,
                Err(DecodeError::Incomplete) => StepResult::Incomplete,
            }
        }
    }

    impl Encoder for EucTw {
        #[inline(always)]
        fn encode_char(&mut self, ch: char, buf: &mut [u8; 8]) -> Option<usize> {
            EucTw::encode(ch, buf)
        }
    }

    impl Decoder for Hz {
        #[inline(always)]
        fn decode_char(&mut self, _: Option<char>, src: &[u8]) -> StepResult {
            self.decode(src).into()
        }
    }

    impl Encoder for Hz {
        #[inline(always)]
        fn encode_char(&mut self, ch: char, buf: &mut [u8; 8]) -> Option<usize> {
            self.encode(ch, buf)
        }
    }

    impl Decoder for Iso2022Jp {
        #[inline(always)]
        fn decode_char(&mut self, _: Option<char>, src: &[u8]) -> StepResult {
            self.decode(src).into()
        }
    }

    impl Encoder for Iso2022Jp {
        #[inline(always)]
        fn encode_char(&mut self, ch: char, buf: &mut [u8; 8]) -> Option<usize> {
            self.encode(ch, buf)
        }
    }

    impl Decoder for Cp50221 {
        #[inline(always)]
        fn decode_char(&mut self, _: Option<char>, src: &[u8]) -> StepResult {
            self.decode(src).into()
        }
    }

    impl Encoder for Cp50221 {
        #[inline(always)]
        fn encode_char(&mut self, ch: char, buf: &mut [u8; 8]) -> Option<usize> {
            self.encode(ch, buf)
        }
    }

    impl From<utf7::Decoded> for StepResult {
        #[inline(always)]
        fn from(decoded: utf7::Decoded) -> Self {
            match decoded {
                utf7::Decoded::Char(ch, n) => Self::Char(ch, n),
                utf7::Decoded::Surrogate(value, n) => Self::Value(value, n),
                utf7::Decoded::Shift(n) => Self::Shift(n),
                utf7::Decoded::Incomplete => Self::Incomplete,
                utf7::Decoded::Invalid(n) => Self::InvalidAfter(n),
            }
        }
    }

    impl Decoder for Utf7 {
        #[inline(always)]
        fn decode_char(&mut self, _: Option<char>, src: &[u8]) -> StepResult {
            self.decode(src).into()
        }
    }

    impl Encoder for Utf7 {
        #[inline(always)]
        fn encode_char(&mut self, ch: char, buf: &mut [u8; 8]) -> Option<usize> {
            self.encode(u32::from(ch), buf)
        }

        #[inline(always)]
        fn copy_utf8_prefix(&self, src: &[u8], out: &mut [u8]) -> usize {
            self.copy_ascii_prefix(src, out)
        }

        #[inline(always)]
        fn encode_value(&mut self, value: u32, buf: &mut [u8; 8]) -> Option<usize> {
            self.encode(value, buf)
        }
    }

    impl Decoder for WinEnc {
        #[inline(always)]
        fn decode_char(&mut self, held: Option<char>, src: &[u8]) -> StepResult {
            with_codec!(self, |codec| codec.decode_char(held, src))
        }

        #[inline(always)]
        fn unread(&mut self, before: Self) {
            match (self, before) {
                (Self::MarkedUtf16(codec), Self::MarkedUtf16(before)) => codec.unread(before),
                (Self::MarkedUcs2(codec), Self::MarkedUcs2(before)) => codec.unread(before),
                (Self::MarkedUcs4(codec), Self::MarkedUcs4(before)) => codec.unread(before),
                (Self::MarkedUtf32(codec), Self::MarkedUtf32(before)) => codec.unread(before),
                (codec, before) => *codec = before,
            }
        }
    }

    impl Decoder for Escaped {
        #[inline(always)]
        fn decode_char(&mut self, _: Option<char>, src: &[u8]) -> StepResult {
            match self.decode(src) {
                Ok((v, n)) => match char::from_u32(v) {
                    Some(ch) => StepResult::Char(ch, n),
                    None => StepResult::Value(v, n),
                },
                Err(DecodeError::Incomplete) => StepResult::Incomplete,
                Err(DecodeError::Invalid) => StepResult::Invalid,
            }
        }
    }

    impl Encoder<12> for Escaped {
        #[inline(always)]
        fn encode_char(&mut self, ch: char, buf: &mut [u8; 12]) -> Option<usize> {
            self.encode(u32::from(ch), buf)
        }

        #[inline(always)]
        fn encode_value(&mut self, value: u32, buf: &mut [u8; 12]) -> Option<usize> {
            self.encode(value, buf)
        }
    }

    impl Encoder<12> for WinEnc {
        fn pending_bytes(&self) -> usize {
            if let Self::Hkscs(codec) = self {
                codec.pending_bytes()
            } else {
                0
            }
        }
        #[inline(always)]
        fn encode_char(&mut self, ch: char, buf: &mut [u8; 12]) -> Option<usize> {
            with_codec!(self, |codec| codec
                .encode_char(ch, buf.first_chunk_mut().unwrap()))
        }

        #[inline(always)]
        fn encode_value(&mut self, value: u32, buf: &mut [u8; 12]) -> Option<usize> {
            with_codec!(self, |codec| codec
                .encode_value(value, buf.first_chunk_mut().unwrap()))
        }
    }

    pub fn open(tocode: &CStr, fromcode: &CStr) -> iconv_t {
        let Ok(to_str) = tocode.to_str() else {
            os_set_errno(EINVAL);
            return -1;
        };
        let Ok(from_str) = fromcode.to_str() else {
            os_set_errno(EINVAL);
            return -1;
        };
        let (Some(to), Some(from)) = (parse_win_enc(to_str), parse_win_enc(from_str)) else {
            os_set_errno(EINVAL);
            return -1;
        };
        let boxed = Box::new(WinIconvDesc {
            from,
            to,
            state: LoopState::default(),
        });
        Box::into_raw(boxed) as iconv_t
    }

    /// Writes `ch` in the target encoding. As in libiconv, a tag character
    /// that the target cannot write is dropped, and any other is replaced by
    /// U+FFFD, if the target can write that, and counted in `replaced`. The
    /// target keeps its state if nothing is written.
    #[inline(always)]
    fn emit<const N: usize, E: Encoder<N>>(
        to: &mut E,
        ch: char,
        outbuf: &mut &mut [u8],
        replaced: &mut usize,
    ) -> Result<(), i32> {
        let mut next = *to;
        let mut encoded = [0u8; N];
        match next.encode_char(ch, &mut encoded) {
            Some(len) => {
                write(outbuf, &encoded[..len])?;
                *to = next;
                Ok(())
            }
            None if to.pending_bytes() > outbuf.len() => Err(E2BIG),
            None if ('\u{e0000}'..='\u{e007f}').contains(&ch) => Ok(()),
            None => emit_replacement(to, outbuf, replaced),
        }
    }

    #[cold]
    #[inline(never)]
    fn emit_replacement<const N: usize, E: Encoder<N>>(
        to: &mut E,
        outbuf: &mut &mut [u8],
        replaced: &mut usize,
    ) -> Result<(), i32> {
        let mut next = *to;
        let mut encoded = [0u8; N];
        let len = next
            .encode_char(char::REPLACEMENT_CHARACTER, &mut encoded)
            .ok_or(EILSEQ)?;
        write(outbuf, &encoded[..len])?;
        *to = next;
        *replaced += 1;
        Ok(())
    }

    /// Writes a value that is not a character, like `emit`.
    #[cold]
    #[inline(never)]
    fn emit_value<const N: usize, E: Encoder<N>>(
        to: &mut E,
        value: u32,
        outbuf: &mut &mut [u8],
        replaced: &mut usize,
    ) -> Result<(), i32> {
        let mut next = *to;
        let mut encoded = [0u8; N];
        match next.encode_value(value, &mut encoded) {
            Some(len) => {
                write(outbuf, &encoded[..len])?;
                *to = next;
                Ok(())
            }
            None if to.pending_bytes() > outbuf.len() => Err(E2BIG),
            None => emit_replacement(to, outbuf, replaced),
        }
    }

    #[inline(always)]
    fn write(outbuf: &mut &mut [u8], bytes: &[u8]) -> Result<(), i32> {
        if bytes.len() > outbuf.len() {
            return Err(E2BIG);
        }
        outbuf[..bytes.len()].copy_from_slice(bytes);
        *outbuf = &mut std::mem::take(outbuf)[bytes.len()..];
        Ok(())
    }

    /// Converts `inbuf` until it ends or a character cannot be converted.
    #[inline(never)]
    fn run<const N: usize, D: Decoder, E: Encoder<N>>(
        from: &mut D,
        to: &mut E,
        state: &mut LoopState,
        inbuf: &mut &[u8],
        outbuf: &mut &mut [u8],
    ) -> Result<(), i32> {
        while !inbuf.is_empty() {
            if D::IS_UTF8 && state.held.is_none() {
                let consumed = to.copy_utf8_prefix(inbuf, outbuf);
                if consumed != 0 {
                    *inbuf = &inbuf[consumed..];
                    *outbuf = &mut std::mem::take(outbuf)[consumed..];
                    continue;
                }
            }
            let before = *from;
            let (emitted, consumed) = match from.decode_char(state.held, inbuf) {
                StepResult::Shift(consumed) => {
                    *inbuf = &inbuf[consumed..];
                    continue;
                }
                StepResult::Held(ch, consumed) => {
                    state.held = Some(ch);
                    *inbuf = &inbuf[consumed..];
                    continue;
                }
                StepResult::Char(_, consumed) | StepResult::Value(_, consumed)
                    if outbuf.is_empty() =>
                {
                    (Err(E2BIG), consumed)
                }
                StepResult::Char(ch, consumed) => {
                    (emit(to, ch, outbuf, &mut state.replaced), consumed)
                }
                StepResult::Value(value, consumed) => {
                    (emit_value(to, value, outbuf, &mut state.replaced), consumed)
                }
                StepResult::Incomplete => return Err(EINVAL),
                StepResult::Invalid => return Err(EILSEQ),
                StepResult::InvalidAfter(consumed) => {
                    *inbuf = &inbuf[consumed..];
                    return Err(EILSEQ);
                }
            };
            if let Err(errno) = emitted {
                // Read the character again, with any escape sequences or
                // byte order marks before it.
                from.unread(before);
                return Err(errno);
            }
            *inbuf = &inbuf[consumed..];
            state.held = None;
        }
        Ok(())
    }

    /// Emits the held character, if any, and returns to the initial state.
    /// As in libiconv, a character that cannot be emitted stays held.
    fn finish(desc: &mut WinIconvDesc, outbuf: &mut &mut [u8]) -> usize {
        let state = &mut desc.state;
        state.replaced = 0;
        if let WinEnc::Hkscs(from) = &mut desc.from
            && let Some(ch) = from.pending()
        {
            if let Err(errno) = emit(&mut desc.to, ch, outbuf, &mut state.replaced) {
                os_set_errno(errno);
                return usize::MAX;
            }
            from.reset();
        }
        if let Some(ch) = state.held {
            if let Err(errno) = emit(&mut desc.to, ch, outbuf, &mut state.replaced) {
                os_set_errno(errno);
                return usize::MAX;
            }
            state.held = None;
        }
        if let Err(errno) = write(outbuf, desc.to.reset_sequence()) {
            os_set_errno(errno);
            return usize::MAX;
        }
        desc.from.reset();
        desc.to.reset();
        desc.state.replaced
    }

    pub fn convert(cd: iconv_t, inbuf: Option<&mut &[u8]>, outbuf: &mut &mut [u8]) -> usize {
        if cd == -1 || cd == 0 {
            os_set_errno(EINVAL);
            return usize::MAX;
        }
        let desc = unsafe { &mut *(cd as *mut WinIconvDesc) };
        let Some(inbuf) = inbuf else {
            return finish(desc, outbuf);
        };
        let WinIconvDesc { from, to, state } = desc;
        state.replaced = 0;
        // Files are converted between their encoding and UTF-8, the only
        // 'encoding'. Each such pair runs a copy of the loop compiled for its
        // codecs, so code for other encodings cannot change how it is
        // optimized. Other pairs, which only iconv() converts, share a loop.
        let converted = match (from, to) {
            (from, WinEnc::Utf8(to)) => {
                with_codec!(from, |from| run(from, to, state, inbuf, outbuf))
            }
            (WinEnc::Utf8(from), to) => with_codec!(to, |to| run(from, to, state, inbuf, outbuf)),
            (from, to) => run(from, to, state, inbuf, outbuf),
        };
        match converted {
            Ok(()) => state.replaced,
            Err(errno) => {
                os_set_errno(errno);
                usize::MAX
            }
        }
    }
    pub fn close(cd: iconv_t) -> i32 {
        if cd != -1 && cd != 0 {
            unsafe {
                drop(Box::from_raw(cd as *mut WinIconvDesc));
            }
        }
        0
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn retries_hkscs_vowels_and_tones_without_losing_either() {
            let cd = open(c"Big5-HKSCS", c"UTF-8");
            let vowel = step(cd, "Ê".as_bytes(), 1);
            let small = step(cd, "🙂".as_bytes(), 1);
            let invalid = step(cd, "🙂".as_bytes(), 2);
            let composed = step(cd, "\u{304}".as_bytes(), 2);
            close(cd);
            assert_eq!(vowel, (0, 0, 2, vec![]));
            assert_eq!(small, (usize::MAX, E2BIG, 0, vec![]));
            assert_eq!(invalid, (usize::MAX, EILSEQ, 0, vec![]));
            assert_eq!(composed, (0, 0, 2, vec![0x88, 0x62]));

            let cd = open(c"UTF-8", c"Big5-HKSCS");
            let base = step(cd, b"\x88\x62", 2);
            let short = finish_into(cd, 1);
            let mark = finish_into(cd, 2);
            close(cd);
            assert_eq!(base, (0, 0, 2, "Ê".as_bytes().to_vec()));
            assert_eq!(short, (usize::MAX, E2BIG, vec![]));
            assert_eq!(mark, (0, 0, "\u{304}".as_bytes().to_vec()));
        }

        #[test]
        fn retries_ignored_tags_after_the_output_buffer_fills() {
            let cd = open(c"CP1252", c"UTF-8");
            assert_ne!(cd, -1);
            let mut input = "A\u{e0040}".as_bytes();
            let mut first = [0];
            let mut out = first.as_mut_slice();
            let rc = convert(cd, Some(&mut input), &mut out);
            let error = os_errno();
            let pending = input;
            let mut next = [0];
            let mut out = next.as_mut_slice();
            let retry = convert(cd, Some(&mut input), &mut out);
            let room = out.len();
            close(cd);

            assert_eq!((rc, error, first), (usize::MAX, E2BIG, *b"A"));
            assert_eq!(pending, "\u{e0040}".as_bytes());
            assert_eq!((retry, input.len(), room), (0, 0, 1));
        }

        #[test]
        fn distinguishes_bad_input_from_no_output_space() {
            let cd = open(c"CP1252", c"UTF-8");
            assert_ne!(cd, -1);
            let result = |bytes: &[u8], mut room: &mut [u8]| {
                let mut input = bytes;
                let rc = convert(cd, Some(&mut input), &mut room);
                (rc, os_errno(), bytes.len() - input.len())
            };
            let unmappable = "\u{1f642}".as_bytes();
            let full = result(unmappable, &mut []);
            let unmapped = result(unmappable, &mut [0]);
            let invalid = result(b"\xff", &mut []);
            let incomplete = result(b"\xe2\x82", &mut []);
            close(cd);
            assert_eq!(full, (usize::MAX, E2BIG, 0));
            assert_eq!(unmapped, (usize::MAX, EILSEQ, 0));
            assert_eq!(invalid, (usize::MAX, EILSEQ, 0));
            assert_eq!(incomplete, (usize::MAX, EINVAL, 0));
        }

        #[test]
        fn preserves_utf8_progress_after_an_ascii_prefix() {
            let cd = open(c"CP1252", c"UTF-8");
            assert_ne!(cd, -1);
            let no_room = step(cd, b"A\xc3\xa9", 0);
            let ascii = step(cd, b"A\xc3\xa9", 1);
            let retry = step(cd, b"\xc3\xa9", 1);
            let incomplete = step(cd, b"A\xe2\x82", 1);
            let invalid = step(cd, b"A\xff", 1);
            close(cd);
            assert_eq!(no_room, (usize::MAX, E2BIG, 0, vec![]));
            assert_eq!(ascii, (usize::MAX, E2BIG, 1, b"A".to_vec()));
            assert_eq!(retry, (0, 0, 2, vec![0xe9]));
            assert_eq!(incomplete, (usize::MAX, EINVAL, 1, b"A".to_vec()));
            assert_eq!(invalid, (usize::MAX, EILSEQ, 1, b"A".to_vec()));
        }

        #[test]
        fn validates_utf8_scalar_boundaries_and_incomplete_prefixes() {
            let cd = open(c"UTF-32LE", c"UTF-8");
            assert_ne!(cd, -1);
            let valid = [
                ("\u{e9}", [0xe9, 0, 0, 0]),
                ("\u{20ac}", [0xac, 0x20, 0, 0]),
                ("\u{1f642}", [0x42, 0xf6, 1, 0]),
            ]
            .map(|(text, expected)| {
                let mut bytes = text.as_bytes().to_vec();
                bytes.push(0xff);
                (text.len(), expected, step(cd, &bytes, 4))
            });
            let errors = [
                (&b"\xc2"[..], EINVAL),
                (b"\xe0\xa0", EINVAL),
                (b"\xf0\x90\x80", EINVAL),
                (b"\xc0\xaf", EILSEQ),
                (b"\xe0\x80", EILSEQ),
                (b"\xed\xa0", EILSEQ),
                (b"\xf4\x90", EILSEQ),
                (b"\xf5", EILSEQ),
            ]
            .map(|(bytes, error)| (error, step(cd, bytes, 4)));
            close(cd);
            for (consumed, expected, result) in valid {
                assert_eq!(result, (usize::MAX, EILSEQ, consumed, expected.to_vec()));
            }
            for (error, result) in errors {
                assert_eq!(result, (usize::MAX, error, 0, vec![]));
            }
        }

        #[test]
        fn replaces_characters_the_target_cannot_write_as_libiconv_does() {
            let cd = open(c"UCS-2BE", c"UTF-8");
            assert_ne!(cd, -1);
            let text = "A\u{10000}\u{e0041}B\u{1f642}";
            let replaced = step(cd, text.as_bytes(), 16);
            let no_room = step(cd, "\u{10000}".as_bytes(), 1);
            close(cd);
            assert_eq!(
                replaced,
                (2, 0, text.len(), b"\0A\xff\xfd\0B\xff\xfd".to_vec())
            );
            assert_eq!(no_room, (usize::MAX, E2BIG, 0, vec![]));
        }

        #[test]
        fn reads_byte_order_marks_anywhere_as_libiconv_does() {
            let cd = open(c"UTF-8", c"UTF-16");
            assert_ne!(cd, -1);
            let switched = step(cd, b"\xff\xfeA\0\xfe\xff\0B\xff\xfe", 8);
            let kept = step(cd, b"C\0", 8);
            let end = finish_into(cd, 8);
            let after_reset = step(cd, b"D\0", 8);
            let consecutive = step(cd, b"\xfe\xff\xff\xfe\xfe\xff\0E", 8);
            let incomplete = step(cd, b"\xff\xfeF", 8);
            close(cd);
            assert_eq!(switched, (0, 0, 10, b"AB".to_vec()));
            assert_eq!(kept, (0, 0, 2, b"C".to_vec()));
            assert_eq!(end, (0, 0, vec![]));
            assert_eq!(after_reset, (0, 0, 2, b"D".to_vec()));
            assert_eq!(consecutive, (0, 0, 8, b"E".to_vec()));
            assert_eq!(incomplete, (usize::MAX, EINVAL, 2, vec![]));

            let cd = open(c"UTF-8", c"csUCS4");
            assert_ne!(cd, -1);
            let marked = step(cd, b"\xff\xfe\0\0A\0\0\0\0\0\xfe\xff\0\0\0B", 8);
            let invalid = step(cd, b"\0\0\xfe\xff\x80\0\0\0", 8);
            close(cd);
            assert_eq!(marked, (0, 0, 16, b"AB".to_vec()));
            assert_eq!(invalid, (usize::MAX, EILSEQ, 4, vec![]));
        }

        #[test]
        fn keeps_the_byte_order_of_a_character_it_cannot_write() {
            let cd = open(c"CP1252", c"UCS-2");
            assert_ne!(cd, -1);
            let full = step(cd, b"\xff\xfeA\0", 0);
            let unwritable = step(cd, b"\xff\xfe\x2d\x4e", 8);
            // The caller skips the character, as Vim's iconv() does.
            let next = step(cd, b"B\0", 8);
            close(cd);
            assert_eq!(full, (usize::MAX, E2BIG, 0, vec![]));
            assert_eq!(unwritable, (usize::MAX, EILSEQ, 0, vec![]));
            assert_eq!(next, (0, 0, 2, b"B".to_vec()));
        }

        #[test]
        fn writes_unicode_forms_as_libiconv_does() {
            let write = |name: &CStr, texts: &[&str]| {
                let cd = open(name, c"UTF-8");
                assert_ne!(cd, -1, "{name:?}");
                let mut outcomes = Vec::new();
                for text in texts {
                    let (rc, error, _, bytes) = step(cd, text.as_bytes(), 8);
                    outcomes.push((rc, error, bytes));
                    if text.is_empty() {
                        finish_into(cd, 8);
                    }
                }
                close(cd);
                outcomes
            };
            assert_eq!(
                write(c"UTF-16", &["A", "B", "", "C"]),
                [
                    (0, 0, b"\xfe\xff\0A".to_vec()),
                    (0, 0, b"\0B".to_vec()),
                    (0, 0, vec![]),
                    (0, 0, b"\xfe\xff\0C".to_vec()),
                ]
            );
            assert_eq!(
                write(c"UTF-32", &["A", "B"]),
                [
                    (0, 0, b"\0\0\xfe\xff\0\0\0A".to_vec()),
                    (0, 0, b"\0\0\0B".to_vec()),
                ]
            );
            // Only the forms named without a byte order cannot hold U+FFFE.
            assert_eq!(
                write(c"UTF-16", &["\u{fffe}"]),
                [(1, 0, b"\xfe\xff\xff\xfd".to_vec())]
            );
            assert_eq!(
                write(c"UCS-2", &["\u{fffe}"]),
                [(1, 0, b"\xff\xfd".to_vec())]
            );
            assert_eq!(
                write(c"UNICODELITTLE", &["\u{fffe}"]),
                [(0, 0, b"\xfe\xff".to_vec())]
            );

            let cd = open(c"UTF-16", c"UTF-8");
            assert_ne!(cd, -1);
            let short = step(cd, b"A", 3);
            let retry = step(cd, b"A", 4);
            close(cd);
            assert_eq!(short, (usize::MAX, E2BIG, 0, vec![]));
            assert_eq!(retry, (0, 0, 1, b"\xfe\xff\0A".to_vec()));
        }

        #[test]
        fn passes_ucs_4_values_on_as_libiconv_does() {
            let convert = |to: &CStr, from: &CStr, bytes: &[u8]| {
                let cd = open(to, from);
                assert_ne!(cd, -1, "{to:?} {from:?}");
                let outcome = step(cd, bytes, 8);
                close(cd);
                outcome
            };
            let beyond = b"\0\x11\0\0";
            assert_eq!(
                convert(c"UCS-4LE", c"UCS-4BE", beyond),
                (0, 0, 4, b"\0\0\x11\0".to_vec())
            );
            assert_eq!(
                convert(c"UCS-4-SWAPPED", c"UCS-4-INTERNAL", b"\0\xd8\0\0"),
                (0, 0, 4, b"\0\0\xd8\0".to_vec())
            );
            assert_eq!(
                convert(c"UTF-8", c"UCS-4BE", beyond),
                (1, 0, 4, b"\xef\xbf\xbd".to_vec())
            );
            assert_eq!(
                convert(c"UCS-4", c"UCS-4BE", b"\x80\0\0\0"),
                (1, 0, 4, b"\0\0\xff\xfd".to_vec())
            );
            assert_eq!(
                convert(c"CP1252", c"UCS-4BE", beyond),
                (usize::MAX, EILSEQ, 0, vec![])
            );
            assert_eq!(
                convert(c"UTF-8", c"UTF-32BE", beyond),
                (usize::MAX, EILSEQ, 0, vec![])
            );
        }

        #[test]
        fn rejects_code_pages_outside_the_reference_converter() {
            for name in [
                c"cp037", c"cp65001", c"cp20127", c"cp54936", c"932", c"936", c"949", c"950",
                c"utf8", c"unicode",
            ] {
                assert_eq!(open(name, c"UTF-8"), -1, "{name:?}");
            }
            for name in [
                c"cp1255", c"cp1258", c"cp1361", c"cp50221", c"cp437", c"CP-GR",
            ] {
                let cd = open(name, c"UTF-8");
                assert_ne!(cd, -1, "{name:?}");
                close(cd);
            }
        }

        #[test]
        fn johab_does_not_encode_a_backslash_as_a_won_sign() {
            let cd = open(c"CP1361", c"UTF-8");
            assert_ne!(cd, -1);
            let mut input = "\u{ac00}\u{20a9}\\".as_bytes();
            let mut bytes = [0; 4];
            let mut out = bytes.as_mut_slice();
            let rc = convert(cd, Some(&mut input), &mut out);
            let err = os_errno();
            let remaining = out.len();
            close(cd);
            assert_eq!((rc, err, input), (usize::MAX, EILSEQ, &b"\\"[..]));
            assert_eq!((bytes, remaining), ([0x88, 0x61, 0x5c, 0], 1));
        }

        #[test]
        fn only_cp936_writes_private_rows_after_the_shared_gbk_prefix() {
            let encode = |name| {
                let cd = open(name, c"UTF-8");
                assert_ne!(cd, -1);
                let mut input = "\u{4e02}\u{e000}".as_bytes();
                let mut bytes = [0; 4];
                let mut out = bytes.as_mut_slice();
                let rc = convert(cd, Some(&mut input), &mut out);
                let err = (rc == usize::MAX).then(os_errno);
                let written = 4 - out.len();
                close(cd);
                (err, input, bytes, written)
            };
            assert_eq!(
                encode(c"GBK"),
                (Some(EILSEQ), "\u{e000}".as_bytes(), [0x81, 0x40, 0, 0], 2)
            );
            assert_eq!(
                encode(c"CP936"),
                (None, &b""[..], [0x81, 0x40, 0xaa, 0xa1], 4)
            );
        }

        #[test]
        fn big5_and_cp950_read_each_pair_as_they_define_it() {
            let read = |encoding: &CStr, bytes: &[u8]| {
                let cd = open(c"UTF-8", encoding);
                assert_ne!(cd, -1, "{encoding:?}");
                let (_, error, _, out) = step(cd, bytes, 8);
                close(cd);
                (error, String::from_utf8(out).unwrap())
            };
            for (bytes, big5, cp950) in [
                (&b"\xa1\x45"[..], (0, "\u{2022}"), (0, "\u{2027}")),
                (b"\xc6\xa1", (0, "\u{30fe}"), (EILSEQ, "")),
                (b"\xa3\xe1", (EILSEQ, ""), (0, "\u{20ac}")),
                (b"\xf9\xf9", (EILSEQ, ""), (0, "\u{2550}")),
                (b"\xfa\x40", (EILSEQ, ""), (0, "\u{e000}")),
                (b"\x8e\x40", (EILSEQ, ""), (0, "\u{e311}")),
                (b"\x81\x40", (EILSEQ, ""), (0, "\u{eeb8}")),
                (b"\x8d\xfe", (EILSEQ, ""), (0, "\u{f6b0}")),
                (b"\x81", (EILSEQ, ""), (EINVAL, "")),
            ] {
                for (encoding, expected) in [(c"BIG5", big5), (c"CP950", cp950)] {
                    let (error, text) = read(encoding, bytes);
                    assert_eq!(
                        (error, text.as_str()),
                        expected,
                        "{encoding:?} {bytes:02x?}"
                    );
                }
            }
        }

        #[test]
        fn cp950_writes_characters_where_libiconv_does() {
            let write = |encoding: &CStr, text: &str| {
                let cd = open(encoding, c"UTF-8");
                assert_ne!(cd, -1, "{encoding:?}");
                let (_, error, _, out) = step(cd, text.as_bytes(), 8);
                close(cd);
                (error, out)
            };
            for (text, big5, cp950) in [
                // CP950 also holds these at A2CC and F9F9.
                ("\u{5341}", (0, &b"\xa4\x51"[..]), (0, &b"\xa4\x51"[..])),
                ("\u{2550}", (0, b"\xa2\xa4"), (0, b"\xa2\xa4")),
                // CP950 reads A244 back as U+FFE5.
                ("\u{a5}", (0, b"\xa2\x44"), (0, b"\xa2\x44")),
                ("\u{a2}", (0, b"\xa2\x46"), (EILSEQ, b"")),
                ("\u{ffe0}", (EILSEQ, b""), (0, b"\xa2\x46")),
                ("\u{e310}", (EILSEQ, b""), (0, b"\xfe\xfe")),
                ("\u{eeb7}", (EILSEQ, b""), (0, b"\xa0\xfe")),
                ("\u{f6b0}", (EILSEQ, b""), (0, b"\x8d\xfe")),
                ("\u{f6b1}", (EILSEQ, b""), (EILSEQ, b"")),
            ] {
                for (encoding, (error, bytes)) in [(c"BIG5", big5), (c"CP950", cp950)] {
                    let expected = (error, bytes.to_vec());
                    assert_eq!(write(encoding, text), expected, "{encoding:?} {text:?}");
                }
            }
        }

        #[test]
        fn gb18030_editions_read_each_sequence_as_libiconv_does() {
            let read = |encoding: &CStr, bytes: &[u8]| {
                let cd = open(c"UTF-8", encoding);
                assert_ne!(cd, -1, "{encoding:?}");
                let (_, error, _, out) = step(cd, bytes, 8);
                close(cd);
                (error, String::from_utf8(out).unwrap())
            };
            for (bytes, v2005, v2022) in [
                (&b"\xa2\xe3"[..], (0, "\u{20ac}"), (0, "\u{20ac}")),
                (b"\xaa\xa1", (0, "\u{e000}"), (0, "\u{e000}")),
                (b"\x81\x30\x84\x36", (0, "\u{a5}"), (0, "\u{a5}")),
                (b"\x94\x39\xfc\x36", (0, "\u{1f600}"), (0, "\u{1f600}")),
                (b"\xe3\x32\x9a\x35", (0, "\u{10ffff}"), (0, "\u{10ffff}")),
                (b"\xfe\x51", (0, "\u{20087}"), (0, "\u{e816}")),
                (b"\x82\x35\x90\x37", (0, "\u{9fb4}"), (0, "\u{e81e}")),
                (b"\x84\x31\x82\x37", (0, "\u{fe11}"), (0, "\u{e78f}")),
                (b"\x81\x30\x81", (EINVAL, ""), (EINVAL, "")),
                (b"\x85\x30", (EILSEQ, ""), (EILSEQ, "")),
                (b"\x84\x31\xa5\x30", (EILSEQ, ""), (EILSEQ, "")),
                (b"\xe3\x32\x9a\x36", (EILSEQ, ""), (EILSEQ, "")),
                (b"\x80", (EILSEQ, ""), (EILSEQ, "")),
            ] {
                for (encoding, expected) in [
                    (c"GB18030", v2005),
                    (c"GB18030:2005", v2005),
                    (c"GB18030:2022", v2022),
                ] {
                    let (error, text) = read(encoding, bytes);
                    assert_eq!(
                        (error, text.as_str()),
                        expected,
                        "{encoding:?} {bytes:02x?}"
                    );
                }
            }
        }

        #[test]
        fn gb18030_editions_write_characters_where_libiconv_does() {
            let write = |encoding: &CStr, text: &str, room| {
                let cd = open(encoding, c"UTF-8");
                assert_ne!(cd, -1, "{encoding:?}");
                let (_, error, _, out) = step(cd, text.as_bytes(), room);
                close(cd);
                (error, out)
            };
            for (text, v2005, v2022) in [
                ("\u{20ac}", &b"\xa2\xe3"[..], &b"\xa2\xe3"[..]),
                ("\u{e5e5}", b"\xa3\xa0", b"\xa3\xa0"),
                ("\u{a5}", b"\x81\x30\x84\x36", b"\x81\x30\x84\x36"),
                ("\u{1f600}", b"\x94\x39\xfc\x36", b"\x94\x39\xfc\x36"),
                // Unlike the other codecs, GB18030 can write tags.
                ("\u{e0041}", b"\xd3\x36\x9c\x33", b"\xd3\x36\x9c\x33"),
                ("\u{20087}", b"\x95\x32\x90\x31", b"\x95\x32\x90\x31"),
                ("\u{e816}", b"\x95\x32\x90\x31", b"\xfe\x51"),
                ("\u{9fb4}", b"\xfe\x59", b"\xfe\x59"),
                ("\u{e81e}", b"\xfe\x59", b"\x82\x35\x90\x37"),
                ("\u{e78e}", b"\xa6\xda", b"\x84\x31\x82\x38"),
            ] {
                for (encoding, bytes) in [(c"GB18030", v2005), (c"GB18030:2022", v2022)] {
                    let expected = (0, bytes.to_vec());
                    assert_eq!(write(encoding, text, 8), expected, "{encoding:?} {text:?}");
                }
            }
            assert_eq!(write(c"GB18030", "\u{1f600}", 3), (E2BIG, Vec::new()));
        }

        #[test]
        fn raw_korean_rows_do_not_accept_euc_kr_bytes() {
            let cd = open(c"UTF-8", c"KSC_5601");
            assert_ne!(cd, -1);
            let mut input: &[u8] = b"\x30\x21\xb0\xa1";
            let mut first = [0; 8];
            let mut out = first.as_mut_slice();
            let rc = convert(cd, Some(&mut input), &mut out);
            let error = os_errno();
            let room = out.len();
            close(cd);

            assert_eq!((rc, error, input), (usize::MAX, EILSEQ, &b"\xb0\xa1"[..]));
            assert_eq!(&first[..first.len() - room], "\u{ac00}".as_bytes());
        }

        #[test]
        fn retries_a_cp932_character_without_consuming_half_a_pair() {
            let cd = open(c"UTF-8", c"CP932");
            assert_ne!(cd, -1);
            let mut input: &[u8] = b"A\x87\x40";
            let mut first = [0; 2];
            let mut out = first.as_mut_slice();
            let rc = convert(cd, Some(&mut input), &mut out);
            let first_result = (rc, os_errno(), out.len(), input);
            let mut next = [0; 3];
            let mut out = next.as_mut_slice();
            let retry = convert(cd, Some(&mut input), &mut out);
            let remaining = out.len();
            close(cd);

            assert_eq!(first_result, (usize::MAX, E2BIG, 1, &b"\x87\x40"[..]));
            assert_eq!(first, *b"A\0");
            assert_eq!((retry, input.len(), remaining), (0, 0, 0));
            assert_eq!(next.as_slice(), "\u{2460}".as_bytes());
        }

        #[test]
        fn distinguishes_an_incomplete_cp932_lead_from_an_invalid_shift_jis_byte() {
            let error_after_ascii = |encoding: &CStr, mut bytes: &[u8]| {
                let cd = open(c"UTF-8", encoding);
                assert_ne!(cd, -1);
                let mut first = [0];
                let size = bytes.len();
                let rc = convert(cd, Some(&mut bytes), &mut first.as_mut_slice());
                let error = os_errno();
                close(cd);
                assert_eq!((rc, first, size - bytes.len()), (usize::MAX, *b"A", 1));
                error
            };
            assert_eq!(error_after_ascii(c"CP932", b"A\xff"), EINVAL);
            assert_eq!(error_after_ascii(c"CP932", b"A\xff\x40"), EILSEQ);
            assert_eq!(error_after_ascii(c"SHIFT_JIS", b"A\xff"), EILSEQ);
            assert_eq!(error_after_ascii(c"SHIFT_JIS", b"A\x87\x40"), EILSEQ);
        }

        #[test]
        fn waits_for_more_jis_bytes_only_where_a_character_can_follow() {
            let first_error = |encoding: &CStr, mut bytes: &[u8]| {
                let cd = open(c"UTF-8", encoding);
                assert_ne!(cd, -1, "{encoding:?}");
                let mut out = [0; 8];
                let rc = convert(cd, Some(&mut bytes), &mut out.as_mut_slice());
                let error = os_errno();
                close(cd);
                assert_eq!(rc, usize::MAX);
                (error, bytes.len())
            };
            assert_eq!(first_error(c"JIS_X0208", b"\x30"), (EINVAL, 1));
            assert_eq!(first_error(c"JIS_X0208", b"\x29"), (EILSEQ, 1));
            assert_eq!(first_error(c"JIS_X0212", b"\x22"), (EINVAL, 1));
            assert_eq!(first_error(c"JIS_X0212", b"\x23"), (EILSEQ, 1));
            assert_eq!(first_error(c"EUC-JP", b"\x8f\xa1"), (EINVAL, 2));
            assert_eq!(first_error(c"EUC-JP", b"\x8f\xa1\x41"), (EILSEQ, 3));
            // Row 13 holds NEC symbols in Windows code page 20932, not in JIS X 0208.
            assert_eq!(first_error(c"EUC-JP", b"\xad\xa1"), (EILSEQ, 2));
        }

        fn step(cd: iconv_t, bytes: &[u8], room: usize) -> (usize, i32, usize, Vec<u8>) {
            let mut input = bytes;
            let mut buf = vec![0; room];
            let mut out = buf.as_mut_slice();
            let rc = convert(cd, Some(&mut input), &mut out);
            let written = room - out.len();
            let error = if rc == usize::MAX { os_errno() } else { 0 };
            buf.truncate(written);
            (rc, error, bytes.len() - input.len(), buf)
        }

        fn finish_into(cd: iconv_t, room: usize) -> (usize, i32, Vec<u8>) {
            let mut buf = vec![0; room];
            let mut out = buf.as_mut_slice();
            let rc = convert(cd, None, &mut out);
            let written = room - out.len();
            let error = if rc == usize::MAX { os_errno() } else { 0 };
            buf.truncate(written);
            (rc, error, buf)
        }

        #[test]
        fn composes_marks_that_arrive_in_later_calls() {
            let cd = open(c"UTF-8", c"CP1255");
            assert_ne!(cd, -1);
            let shin = step(cd, b"\xf9", 8);
            let dagesh = step(cd, b"\xcc", 8);
            let shin_dot = step(cd, b"\xd1", 8);
            let end = finish_into(cd, 8);
            close(cd);
            assert_eq!(shin, (0, 0, 1, vec![]));
            assert_eq!(dagesh, (0, 0, 1, vec![]));
            assert_eq!(shin_dot, (0, 0, 1, "\u{fb2c}".as_bytes().to_vec()));
            assert_eq!(end, (0, 0, vec![]));
        }

        #[test]
        fn keeps_a_held_character_until_it_is_emitted() {
            let cd = open(c"UTF-8", c"CP1255");
            assert_ne!(cd, -1);
            let invalid = step(cd, b"\xf9\xff", 8);
            let full = step(cd, b"A", 0);
            let retry = step(cd, b"A\xf9", 8);
            let no_room = finish_into(cd, 0);
            let end = finish_into(cd, 8);
            let again = finish_into(cd, 8);
            close(cd);
            assert_eq!(invalid, (usize::MAX, EILSEQ, 1, vec![]));
            assert_eq!(full, (usize::MAX, E2BIG, 0, vec![]));
            assert_eq!(retry, (0, 0, 2, "\u{5e9}A".as_bytes().to_vec()));
            assert_eq!(no_room, (usize::MAX, E2BIG, vec![]));
            assert_eq!(end, (0, 0, "\u{5e9}".as_bytes().to_vec()));
            assert_eq!(again, (0, 0, vec![]));
        }

        #[test]
        fn keeps_a_held_character_that_the_target_cannot_encode() {
            let cd = open(c"ASCII", c"CP1255");
            assert_ne!(cd, -1);
            let held = step(cd, b"\xf9", 8);
            let unencodable = step(cd, b"A", 8);
            let first = finish_into(cd, 8);
            let second = finish_into(cd, 0);
            close(cd);
            assert_eq!(held, (0, 0, 1, vec![]));
            assert_eq!(unencodable, (usize::MAX, EILSEQ, 0, vec![]));
            assert_eq!(first, (usize::MAX, EILSEQ, vec![]));
            assert_eq!(second, (usize::MAX, EILSEQ, vec![]));
        }

        #[test]
        fn reads_iso_2022_jp_escapes_with_the_character_after_them() {
            let cd = open(c"UTF-8", c"ISO-2022-JP");
            assert_ne!(cd, -1);
            let full = step(cd, b"\x1b$B0!", 2);
            let ascii = step(cd, b"0!", 8);
            let kanji = step(cd, b"\x1b$B0!", 8);
            let invalid = step(cd, b"\x1b(J\x1b$B\x7f\x21", 8);
            let partial = step(cd, b"\x1b(J\x5c\x1b(", 8);
            let roman = step(cd, b"\x5c", 8);
            close(cd);
            assert_eq!(full, (usize::MAX, E2BIG, 0, vec![]));
            assert_eq!(ascii, (0, 0, 2, b"0!".to_vec()));
            assert_eq!(kanji, (0, 0, 5, "\u{4e9c}".as_bytes().to_vec()));
            assert_eq!(invalid, (usize::MAX, EILSEQ, 6, vec![]));
            assert_eq!(
                partial,
                (usize::MAX, EINVAL, 4, "\u{a5}".as_bytes().to_vec())
            );
            assert_eq!(roman, (0, 0, 1, "\u{a5}".as_bytes().to_vec()));
        }

        #[test]
        fn writes_iso_2022_jp_escapes_only_with_their_character() {
            let cd = open(c"ISO-2022-JP", c"UTF-8");
            assert_ne!(cd, -1);
            let kanji = "\u{4e9c}".as_bytes();
            let full = step(cd, kanji, 4);
            let first = step(cd, kanji, 5);
            let second = step(cd, kanji, 2);
            let no_room = finish_into(cd, 2);
            let end = finish_into(cd, 3);
            let again = finish_into(cd, 3);
            close(cd);
            assert_eq!(full, (usize::MAX, E2BIG, 0, vec![]));
            assert_eq!(first, (0, 0, 3, b"\x1b$B0!".to_vec()));
            assert_eq!(second, (0, 0, 3, b"0!".to_vec()));
            assert_eq!(no_room, (usize::MAX, E2BIG, vec![]));
            assert_eq!(end, (0, 0, b"\x1b(B".to_vec()));
            assert_eq!(again, (0, 0, vec![]));
        }

        #[test]
        fn reads_iso_2022_jp_2_single_shifts_until_a_new_line() {
            let cd = open(c"UTF-8", c"ISO-2022-JP-2");
            assert_ne!(cd, -1);
            let designated = step(cd, b"\x1b.A\x1bNi", 8);
            let kept = step(cd, b"\x1b$B0!\x1bNi\x1b(B\r", 16);
            let ended = step(cd, b"\x1bNi", 8);
            let greek = step(cd, b"\x1b.F\x1bNa", 8);
            close(cd);
            assert_eq!(designated, (0, 0, 6, "\u{e9}".as_bytes().to_vec()));
            assert_eq!(kept, (0, 0, 12, "\u{4e9c}\u{e9}\r".as_bytes().to_vec()));
            assert_eq!(ended, (usize::MAX, EILSEQ, 0, vec![]));
            assert_eq!(greek, (0, 0, 6, "\u{3b1}".as_bytes().to_vec()));
        }

        #[test]
        fn writes_iso_2022_jp_2_in_the_language_of_its_tags() {
            let cd = open(c"ISO-2022-JP-2", c"UTF-8");
            assert_ne!(cd, -1);
            let text = concat!(
                "\u{4e00}",
                "\u{e0001}\u{e006b}\u{e006f}\u{4e00}",
                "\u{e0001}\u{e007a}\u{e0068}\u{4e00}",
                "\u{e0001}\u{e006b}\u{4e00}\u{e006f}\u{4e00}",
                "\u{a0}\u{a0}\n\u{a0}",
            );
            let written = step(cd, text.as_bytes(), 64);
            let end = finish_into(cd, 8);
            close(cd);
            let expected: &[u8] = concat!(
                "\x1b$B0l",
                "\x1b$(Cli",
                "\x1b$AR;",
                "\x1b$B0l0l",
                "\x1b.A\x1bN \x1bN \x1b(B\n\x1b.A\x1bN ",
            )
            .as_bytes();
            assert_eq!(written, (0, 0, text.len(), expected.to_vec()));
            assert_eq!(end, (0, 0, vec![]));
        }

        #[test]
        fn reads_cp50221_extensions_and_shifted_out_katakana() {
            let cd = open(c"UTF-8", c"CP50221");
            assert_ne!(cd, -1);
            let x0208 = step(cd, b"\x1b$B-!-`z6u!", 16);
            let x0212 = step(cd, b"\x1b$(Dtc", 8);
            let empty = step(cd, b"t#", 8);
            let shifted = step(cd, b"\x1b(J\x0e6\x0f\\", 8);
            close(cd);
            let text = "\u{2460}\u{301e}\u{663b}\u{e000}";
            assert_eq!(x0208, (0, 0, 11, text.as_bytes().to_vec()));
            assert_eq!(x0212, (0, 0, 6, "\u{974d}".as_bytes().to_vec()));
            assert_eq!(empty, (usize::MAX, EILSEQ, 0, vec![]));
            assert_eq!(shifted, (0, 0, 7, "\u{ff76}\u{a5}".as_bytes().to_vec()));
        }

        #[test]
        fn writes_cp50221_extensions_in_their_sets() {
            let cd = open(c"CP50221", c"UTF-8");
            assert_ne!(cd, -1);
            let text = "\u{2460}\u{301d}\u{ffe4}\u{2170}\u{974d}\u{e3ac}\u{ff76}";
            let written = step(cd, text.as_bytes(), 32);
            let yen = step(cd, "\u{a5}".as_bytes(), 8);
            let end = finish_into(cd, 8);
            close(cd);
            let expected = b"\x1b$B-!-`||\x1b$(Ds!tcu!\x1b(I6";
            assert_eq!(written, (0, 0, text.len(), expected.to_vec()));
            assert_eq!(yen, (usize::MAX, EILSEQ, 0, vec![]));
            assert_eq!(end, (0, 0, b"\x1b(B".to_vec()));
        }

        #[test]
        fn reads_utf_7_as_libiconv_does() {
            let cd = open(c"UTF-8", c"UTF-7");
            assert_ne!(cd, -1);
            let text = step(cd, b"Hi Mom -+Jjo--! 1+-1", 32);
            let full = step(cd, b"+AKM", 1);
            let started = step(cd, b"+AK", 8);
            let continued = step(cd, b"AKM-+2D3eAA-", 16);
            let ended = step(cd, b"+AKM\xffA", 8);
            let after = step(cd, b"A", 8);
            let split = step(cd, b"+AKM-+", 8);
            let padded = step(cd, b"+AKF-", 8);
            close(cd);
            let text_out = "Hi Mom -\u{263a}-! 1+1".as_bytes().to_vec();
            assert_eq!(text, (0, 0, 20, text_out));
            assert_eq!(full, (usize::MAX, E2BIG, 0, vec![]));
            assert_eq!(started, (usize::MAX, EINVAL, 1, vec![]));
            let continued_out = "\u{a3}\u{1f600}".as_bytes().to_vec();
            assert_eq!(continued, (0, 0, 12, continued_out));
            let pound = "\u{a3}".as_bytes().to_vec();
            assert_eq!(ended, (usize::MAX, EILSEQ, 4, pound.clone()));
            assert_eq!(after, (0, 0, 1, b"A".to_vec()));
            assert_eq!(split, (usize::MAX, EINVAL, 5, pound));
            let inverted = "\u{a1}".as_bytes().to_vec();
            assert_eq!(padded, (usize::MAX, EILSEQ, 4, inverted));

            let cd = open(c"UTF-8", c"UTF-7");
            let lone = step(cd, b"+3AA-", 8);
            let high = step(cd, b"\xc1", 8);
            let partial = step(cd, b"+AA-", 8);
            close(cd);
            assert_eq!(lone, (1, 0, 5, "\u{fffd}".as_bytes().to_vec()));
            assert_eq!(high, (usize::MAX, EILSEQ, 0, vec![]));
            assert_eq!(partial, (usize::MAX, EILSEQ, 1, vec![]));
            let cd = open(c"UCS-4BE", c"UTF-7");
            let value = step(cd, b"+3AA-", 8);
            let unpaired = step(cd, b"+2ADYAA-", 8);
            close(cd);
            assert_eq!(value, (0, 0, 5, vec![0, 0, 0xdc, 0]));
            assert_eq!(unpaired, (usize::MAX, EILSEQ, 1, vec![]));
        }

        #[test]
        fn writes_utf_7_as_libiconv_does() {
            let cd = open(c"UTF-7", c"UTF-8");
            assert_ne!(cd, -1);
            let full = step(cd, "\u{a3}".as_bytes(), 2);
            let pound = step(cd, "\u{a3}".as_bytes(), 3);
            let no_room = finish_into(cd, 1);
            let end = finish_into(cd, 2);
            let text = "a+b!\u{a3}+a\u{e9}\u{20ac}.\u{1f600}";
            let written = step(cd, text.as_bytes(), 32);
            let text_end = finish_into(cd, 8);
            close(cd);
            assert_eq!(full, (usize::MAX, E2BIG, 0, vec![]));
            assert_eq!(pound, (0, 0, 2, b"+AK".to_vec()));
            assert_eq!(no_room, (usize::MAX, E2BIG, vec![]));
            assert_eq!(end, (0, 0, b"M-".to_vec()));
            let expected = b"a+-b+ACEAowAr-a+AOkgrA.+2D3eA".to_vec();
            assert_eq!(written, (0, 0, text.len(), expected));
            assert_eq!(text_end, (0, 0, b"A-".to_vec()));

            let cd = open(c"UTF-7", c"UCS-4BE");
            let values = step(cd, b"\0\0\xdc\0\0\x11\0\0", 16);
            let values_end = finish_into(cd, 8);
            close(cd);
            assert_eq!(values, (1, 0, 8, b"+3AD//".to_vec()));
            assert_eq!(values_end, (0, 0, b"Q-".to_vec()));
        }

        #[test]
        fn copies_direct_utf_7_ascii_in_output_sized_chunks() {
            let cd = open(c"UTF-7", c"UTF-8");
            let first = step(cd, b"abc", 2);
            let second = step(cd, b"c", 1);
            let optional = step(cd, b"!", 3);
            let end = finish_into(cd, 8);
            close(cd);
            assert_eq!(first, (usize::MAX, E2BIG, 2, b"ab".to_vec()));
            assert_eq!(second, (0, 0, 1, b"c".to_vec()));
            assert_eq!(optional, (0, 0, 1, b"+AC".to_vec()));
            assert_eq!(end, (0, 0, b"E-".to_vec()));
        }
    }
}

#[cfg(windows)]
#[inline]
pub fn call_iconv_open(tocode: &CStr, fromcode: &CStr) -> iconv_t {
    win_iconv::open(tocode, fromcode)
}

#[inline]
pub fn call_iconv(cd: iconv_t, inbuf: Option<&mut &[u8]>, outbuf: &mut &mut [u8]) -> usize {
    #[cfg(windows)]
    {
        win_iconv::convert(cd, inbuf, outbuf)
    }
    #[cfg(not(windows))]
    unsafe {
        let mut out_ptr = outbuf.as_mut_ptr();
        let mut out_left: usize = outbuf.len();
        let orig_out_len = out_left;
        let ret = if let Some(inbuf) = inbuf {
            let mut in_ptr = inbuf.as_ptr();
            let mut in_left: usize = inbuf.len();
            let orig_in_len = in_left;
            let r = iconv(
                cd,
                &raw mut in_ptr,
                &raw mut in_left,
                &raw mut out_ptr,
                &raw mut out_left,
            );
            let in_used = orig_in_len.saturating_sub(in_left);
            *inbuf = &inbuf[in_used..];
            r
        } else {
            iconv(
                cd,
                ptr::null_mut(),
                ptr::null_mut(),
                &raw mut out_ptr,
                &raw mut out_left,
            )
        };
        let out_used = orig_out_len.saturating_sub(out_left);
        *outbuf = &mut std::mem::take(outbuf)[out_used..];
        ret
    }
}

#[inline]
pub fn call_iconv_close(cd: iconv_t) -> i32 {
    #[cfg(windows)]
    {
        win_iconv::close(cd)
    }
    #[cfg(not(windows))]
    unsafe {
        iconv_close(cd)
    }
}

#[inline]
pub fn call_umask(mask: u32) -> u32 {
    #[cfg(windows)]
    unsafe {
        _umask(mask as i32) as u32
    }
    #[cfg(not(windows))]
    unsafe {
        umask(mask)
    }
}

/// Version of read() that retries when interrupted by EINTR.
pub fn read_eintr(fd: i32, buf: &mut [u8]) -> isize {
    loop {
        #[cfg(windows)]
        let ret = unsafe { _read(fd, buf.as_mut_ptr().cast(), buf.len() as u32) } as isize;
        #[cfg(not(windows))]
        let ret = unsafe { read(fd, buf.as_mut_ptr().cast(), buf.len()) };
        if ret >= 0 || os_errno() != EINTR {
            return ret;
        }
    }
}

/// Version of write() that retries when interrupted by EINTR.
pub fn write_eintr(fd: i32, buf: &[u8]) -> isize {
    let mut ret: isize = 0;
    let bufsize = buf.len();

    while (ret as usize) < bufsize {
        let rem = &buf[ret as usize..];
        #[cfg(windows)]
        let wlen = unsafe { _write(fd, rem.as_ptr().cast(), rem.len() as u32) } as isize;
        #[cfg(not(windows))]
        let wlen = unsafe { write(fd, rem.as_ptr().cast(), rem.len()) };
        if wlen < 0 {
            if os_errno() != EINTR {
                break;
            }
        } else {
            ret += wlen;
        }
    }
    ret
}

#[cfg(unix)]
pub struct OsLockedDir(std::ptr::NonNull<c_void>);

#[cfg(unix)]
impl OsLockedDir {
    pub fn open_shared(path: &CStr) -> Option<Self> {
        const LOCK_SH: i32 = 1;
        let dp = unsafe { opendir(path.as_ptr().cast()) };
        let nonnull = std::ptr::NonNull::new(dp)?;
        unsafe {
            flock(dirfd(nonnull.as_ptr()), LOCK_SH);
        }
        Some(Self(nonnull))
    }
}

#[cfg(unix)]
impl Drop for OsLockedDir {
    fn drop(&mut self) {
        unsafe {
            closedir(self.0.as_ptr());
        }
    }
}

#[cfg(windows)]
unsafe extern "system" {
    fn SetHandleInformation(hObject: *mut c_void, dwMask: u32, dwFlags: u32) -> i32;
    fn CoInitialize(pvReserved: *mut c_void) -> i32;
    fn CoUninitialize();
    fn CoCreateInstance(
        rclsid: &GUID,
        pUnkOuter: *mut c_void,
        dwClsContext: u32,
        riid: *const GUID,
        ppv: *mut *mut c_void,
    ) -> i32;
    fn GetFileAttributesW(lpFileName: *const u16) -> u32;
}

#[inline]
pub const fn s_isdir(m: u64) -> bool {
    (m & S_IFMT) == S_IFDIR
}

#[inline]
pub const fn s_isreg(m: u64) -> bool {
    (m & S_IFMT) == S_IFREG
}

#[cfg(any(
    target_os = "freebsd",
    target_os = "openbsd",
    target_os = "netbsd",
    target_os = "dragonfly",
    target_os = "macos"
))]
#[inline]
pub const fn s_ischr(m: u64) -> bool {
    (m & S_IFMT) == 0o020000
}

#[inline]
pub const fn s_isblk(m: u64) -> bool {
    cfg!(unix) && (m & S_IFMT) == S_IFBLK
}

#[inline]
pub const fn s_islnk(m: u64) -> bool {
    (m & S_IFMT) == S_IFLNK
}

#[inline]
pub const fn s_isfifo(m: u64) -> bool {
    (m & S_IFMT) == crate::fileio::S_IFIFO
}

#[inline]
pub const fn s_issock(m: u64) -> bool {
    cfg!(unix) && (m & S_IFMT) == crate::fileio::S_IFSOCK
}

#[inline]
pub fn os_errno() -> i32 {
    unsafe { *errno_ptr() }
}

#[inline]
pub fn os_set_errno(val: i32) {
    unsafe {
        *errno_ptr() = val;
    }
}

/// Changes the current directory to `path`.
pub fn os_chdir(path: &CStr) -> i32 {
    if opt_vars().p_verbose.get() >= 5 {
        verbose_enter();
        let _ = smsg!(0, c"chdir(%s)", path);
        verbose_leave();
    }
    unsafe { uv_chdir(path.as_ptr()) }
}

/// Guess the libuv handle type (`UV_TTY`, `UV_FILE`, `UV_NAMED_PIPE`, `UV_TCP`, etc.) for `fd`.
#[inline]
pub fn os_guess_handle(fd: i32) -> i32 {
    unsafe { crate::event::r#loop::uv_guess_handle(fd) }
}

/// Get the name of current directory.
pub fn os_dirname(buf: &mut [u8]) -> bool {
    let mut len = buf.len();
    let error_number = unsafe { uv_cwd(buf.as_mut_ptr().cast(), &mut len) };
    if error_number != 0 {
        crate::memory::copy_bytes_to_c_buf(buf, uv_strerror(error_number).to_bytes());
        return false;
    }
    to_slash(buf);
    true
}

/// Get the current working directory as an owned `CString` (`os_dirname_cstr`).
pub fn os_dirname_cstr() -> Option<std::ffi::CString> {
    let mut cwd = [0u8; MAXPATHL];
    os_dirname(&mut cwd).then(|| crate::memory::cstring_until_nul(&cwd))
}

/// Check if the given path is a directory and not a symlink to a directory.
pub fn os_isrealdir(name: &CStr) -> bool {
    unsafe {
        let mut request: uv_fs_buf_t = [0; 80];
        if uv_fs_lstat(
            ptr::null_mut(),
            &raw mut request,
            name.as_ptr(),
            ptr::null(),
        ) != 0
        {
            uv_fs_req_cleanup((&raw mut request).cast());
            return false;
        }
        let mode = (*uv_fs_get_statbuf(&raw mut request)).st_mode;
        uv_fs_req_cleanup((&raw mut request).cast());
        if s_islnk(mode) {
            return false;
        }
        s_isdir(mode)
    }
}

/// Check if the given path exists and is a directory.
pub fn os_isdir(name: &CStr) -> bool {
    let mode = os_getperm(name);
    if mode < 0 {
        return false;
    }
    s_isdir(mode as u64)
}

/// Check what `name` is (`NODE_NORMAL`, `NODE_WRITABLE`, or `NODE_OTHER`).
pub fn os_nodetype(name: &CStr) -> i32 {
    #[cfg(not(windows))]
    {
        let mut statbuf = uv_stat_t::default();
        if os_stat(name, &mut statbuf) != 0 {
            return NODE_NORMAL;
        }
        if s_isreg(statbuf.st_mode) || s_isdir(statbuf.st_mode) {
            return NODE_NORMAL;
        }
        if s_isblk(statbuf.st_mode) {
            return NODE_OTHER;
        }
        NODE_WRITABLE
    }
    #[cfg(windows)]
    {
        let bytes = name.to_bytes();
        if bytes.starts_with(b"\\\\.\\") {
            return NODE_WRITABLE;
        }
        let fd = os_open(name, O_RDONLY, 0);
        if fd < 0 {
            return NODE_NORMAL;
        }
        let guess = unsafe { uv_guess_handle(fd) };
        let _ = close(fd);
        match guess {
            UV_TTY => NODE_WRITABLE,
            UV_FILE => NODE_NORMAL,
            _ => NODE_OTHER,
        }
    }
}

/// Gets the absolute path of the currently running executable.
pub fn os_exepath(buffer: &mut [u8], size: &mut usize) -> i32 {
    let r = unsafe { uv_exepath(buffer.as_mut_ptr().cast(), size) };
    to_slash(buffer);
    r
}

/// Checks if the file `name` is executable.
pub fn os_can_exe(
    name: &CStr,
    abspath: Option<&mut Option<std::ffi::CString>>,
    use_path: bool,
) -> bool {
    let name_bytes = name.to_bytes();
    if !use_path || gettail_dir(name_bytes).len() != name_bytes.len() {
        #[cfg(windows)]
        return is_executable_ext(name, abspath);
        #[cfg(not(windows))]
        return (use_path || gettail_dir(name_bytes).len() != name_bytes.len())
            && is_executable(name, abspath);
    }
    is_executable_in_path(name, abspath)
}

fn is_executable(name: &CStr, abspath: Option<&mut Option<std::ffi::CString>>) -> bool {
    let mode = os_getperm(name);
    if mode < 0 {
        return false;
    }

    #[cfg(windows)]
    let ok = s_isreg(mode as u64);

    #[cfg(not(windows))]
    let ok = s_isreg(mode as u64)
        && unsafe {
            let mut req: uv_fs_buf_t = [0; 80];
            let r = uv_fs_access(
                ptr::null_mut(),
                &raw mut req,
                name.as_ptr(),
                X_OK,
                ptr::null(),
            );
            uv_fs_req_cleanup((&raw mut req).cast());
            r == 0
        };

    if ok && let Some(out) = abspath {
        *out = save_abs_path(name.to_bytes());
    }
    ok
}

#[cfg(windows)]
fn is_executable_ext_with(
    name_cstr: &CStr,
    mut abspath: Option<&mut Option<std::ffi::CString>>,
    pathext: &[u8],
    is_unix_shell: bool,
) -> bool {
    let name_bytes = name_cstr.to_bytes();
    let nameext = name_bytes
        .iter()
        .rposition(|&b| b == b'.')
        .map_or(&b""[..], |pos| &name_bytes[pos..]);

    let mut cand_buf = [0u8; MAXPATHL];
    let copied_len =
        crate::memory::copy_bytes_to_c_buf(&mut cand_buf, name_bytes).min(MAXPATHL - 1);
    let mut checked_plain = false;
    let mut ext_rem = pathext;
    while !ext_rem.is_empty() {
        if ext_rem.first() == Some(&b'.') && ext_rem.get(1).is_none_or(|&b| b == ENV_SEPCHAR) {
            if !checked_plain {
                checked_plain = true;
                if is_executable(name_cstr, abspath.as_deref_mut()) {
                    return true;
                }
            }
            ext_rem = &ext_rem[1..];
            if !ext_rem.is_empty() {
                ext_rem = &ext_rem[1..];
            }
            continue;
        }

        let ext_start = ext_rem;
        let ext_len = copy_option_part(
            &mut ext_rem,
            &mut cand_buf[copied_len..MAXPATHL],
            ENV_SEPSTR,
        );
        if ext_len != 0 {
            let in_pathext = nameext.len() == ext_len
                && mb_strnicmp(nameext, &ext_start[..ext_len], ext_len) == 0;
            if (in_pathext || is_unix_shell) && !checked_plain {
                checked_plain = true;
                if is_executable(name_cstr, abspath.as_deref_mut()) {
                    return true;
                }
            }
            let cand_end = (copied_len + ext_len).min(MAXPATHL - 1);
            cand_buf[cand_end] = 0;
            let cand_cstr = CStr::from_bytes_with_nul(&cand_buf[..=cand_end])
                .unwrap_or_else(|_| crate::memory::bytes_as_cstr(&cand_buf[..=cand_end]));
            if is_executable(cand_cstr, abspath.as_deref_mut()) {
                return true;
            }
        }
    }
    false
}

#[cfg(windows)]
fn is_executable_ext(name_cstr: &CStr, abspath: Option<&mut Option<std::ffi::CString>>) -> bool {
    let p_sh = opt_vars().p_sh.as_cstr();
    let sh_tail = path_tail(p_sh.to_bytes());
    let has_sub =
        |haystack: &[u8], needle: &[u8]| haystack.windows(needle.len()).any(|w| w == needle);
    let is_unix_shell =
        !has_sub(sh_tail, b"powershell") && !has_sub(sh_tail, b"pwsh") && has_sub(sh_tail, b"sh");
    let mut pathext_buf = [0u8; MAXPATHL];
    let pathext = os_getenv_buf(c"PATHEXT", &mut pathext_buf)
        .unwrap_or(c".com;.exe;.bat;.cmd")
        .to_bytes();
    is_executable_ext_with(name_cstr, abspath, pathext, is_unix_shell)
}

#[cfg(not(windows))]
#[inline]
fn is_executable_ext(name: &CStr, abspath: Option<&mut Option<std::ffi::CString>>) -> bool {
    is_executable(name, abspath)
}

fn is_executable_in_path(
    name_cstr: &CStr,
    mut abspath: Option<&mut Option<std::ffi::CString>>,
) -> bool {
    let Some(path_env) = os_getenv_cstr(c"PATH") else {
        return false;
    };

    #[cfg(windows)]
    let (path_vec, is_unix_shell): (Vec<u8>, bool) = {
        let p_sh = opt_vars().p_sh.as_cstr();
        let sh_tail = path_tail(p_sh.to_bytes());
        let has_sub =
            |haystack: &[u8], needle: &[u8]| haystack.windows(needle.len()).any(|w| w == needle);
        let unix_sh = !has_sub(sh_tail, b"powershell")
            && !has_sub(sh_tail, b"pwsh")
            && has_sub(sh_tail, b"sh");
        let env_bytes = path_env.as_bytes();
        let v = if !os_env_exists(c"NoDefaultCurrentDirectoryInExePath", false)
            && sh_tail.windows(7).any(|w| w == b"cmd.exe")
        {
            let mut v = Vec::with_capacity(env_bytes.len() + 2);
            v.push(b'.');
            v.push(b';');
            v.extend_from_slice(env_bytes);
            v
        } else {
            env_bytes.to_vec()
        };
        (v, unix_sh)
    };
    #[cfg(windows)]
    let mut pathext_buf = [0u8; MAXPATHL];
    #[cfg(windows)]
    let pathext = os_getenv_buf(c"PATHEXT", &mut pathext_buf)
        .unwrap_or(c".com;.exe;.bat;.cmd")
        .to_bytes();
    #[cfg(windows)]
    let path_bytes: &[u8] = &path_vec;
    #[cfg(not(windows))]
    let path_bytes: &[u8] = path_env.as_bytes();

    let bufsize = name_cstr.to_bytes().len() + path_bytes.len() + 2;
    let mut buf_vec = vec![0u8; bufsize];

    let mut rem = path_bytes;
    let mut rv = false;
    loop {
        let seg_len = rem
            .iter()
            .position(|&b| b == ENV_SEPCHAR)
            .unwrap_or(rem.len());
        buf_vec[..seg_len].copy_from_slice(&rem[..seg_len]);
        buf_vec[seg_len] = 0;
        let _ = append_path(&mut buf_vec, name_cstr.to_bytes());

        #[cfg(windows)]
        let found = is_executable_ext_with(
            crate::memory::bytes_as_cstr(&buf_vec),
            abspath.as_deref_mut(),
            pathext,
            is_unix_shell,
        );
        #[cfg(not(windows))]
        let found = is_executable_ext(
            crate::memory::bytes_as_cstr(&buf_vec),
            abspath.as_deref_mut(),
        );
        if found {
            rv = true;
            break;
        }
        if seg_len >= rem.len() {
            break;
        }
        rem = &rem[seg_len + 1..];
    }

    rv
}

/// Opens or creates a file and returns a file descriptor, or negative libuv error code.
pub fn os_open(path: &CStr, flags: i32, mode: i32) -> i32 {
    if path.to_bytes().is_empty() {
        return UV_ENOENT;
    }
    let mut req: uv_fs_buf_t = [0; 80];
    let r = unsafe {
        uv_fs_open(
            ptr::null_mut(),
            &raw mut req,
            path.as_ptr(),
            flags,
            mode,
            ptr::null(),
        )
    };
    unsafe { uv_fs_req_cleanup((&raw mut req).cast()) };
    r
}

pub struct CFile {
    ptr: std::ptr::NonNull<crate::fileio::FILE>,
    owned: bool,
}

impl CFile {
    #[inline]
    pub fn from_raw(ptr: Option<std::ptr::NonNull<crate::fileio::FILE>>) -> Option<Self> {
        ptr.map(|ptr| Self { ptr, owned: true })
    }

    #[inline]
    pub fn from_std_stream(ptr: std::ptr::NonNull<crate::fileio::FILE>) -> Self {
        Self { ptr, owned: false }
    }

    #[inline]
    pub fn stdout() -> Self {
        unsafe extern "C" {
            #[cfg(windows)]
            fn __acrt_iob_func(ix: u32) -> *mut crate::fileio::FILE;
            #[cfg(not(windows))]
            #[cfg_attr(target_os = "linux", link_name = "stdout")]
            #[cfg_attr(not(target_os = "linux"), link_name = "__stdoutp")]
            static C_STDOUT: *mut crate::fileio::FILE;
        }
        #[cfg(windows)]
        let fp = unsafe { __acrt_iob_func(1) };
        #[cfg(not(windows))]
        let fp = unsafe { C_STDOUT };
        Self::from_std_stream(std::ptr::NonNull::new(fp).unwrap())
    }

    #[inline]
    pub fn stderr() -> Self {
        unsafe extern "C" {
            #[cfg(windows)]
            fn __acrt_iob_func(ix: u32) -> *mut crate::fileio::FILE;
            #[cfg(not(windows))]
            #[cfg_attr(target_os = "linux", link_name = "stderr")]
            #[cfg_attr(not(target_os = "linux"), link_name = "__stderrp")]
            static C_STDERR: *mut crate::fileio::FILE;
        }
        #[cfg(windows)]
        let fp = unsafe { __acrt_iob_func(2) };
        #[cfg(not(windows))]
        let fp = unsafe { C_STDERR };
        Self::from_std_stream(std::ptr::NonNull::new(fp).unwrap())
    }

    #[inline]
    pub fn open(path: &CStr, flags: &std::ffi::CStr) -> Option<Self> {
        Self::from_raw(os_fopen(path, flags))
    }

    #[inline]
    pub fn open_libc(path: &CStr, mode: &std::ffi::CStr) -> Option<Self> {
        Self::from_raw(std::ptr::NonNull::new(unsafe {
            crate::fileio::c_fopen(path.as_ptr().cast(), mode.as_ptr().cast())
        }))
    }

    #[inline]
    pub fn from_fd(fd: i32, mode: &std::ffi::CStr) -> Option<Self> {
        Self::from_raw(std::ptr::NonNull::new(unsafe {
            crate::fileio::c_fdopen(fd, mode.as_ptr().cast())
        }))
    }

    #[inline]
    pub fn as_nonnull(&self) -> std::ptr::NonNull<crate::fileio::FILE> {
        self.ptr
    }

    #[inline]
    pub fn close(self) -> i32 {
        let this = std::mem::ManuallyDrop::new(self);
        if this.owned {
            unsafe { crate::fileio::fclose(this.ptr.as_ptr()) }
        } else {
            0
        }
    }

    #[inline]
    pub fn fileno(&self) -> i32 {
        unsafe { crate::fileio::fileno(self.ptr.as_ptr()) }
    }

    #[inline]
    pub fn flush(&self) -> i32 {
        unsafe { crate::fileio::fflush(self.ptr.as_ptr()) }
    }

    #[inline]
    pub fn setvbuf(&self, buf: &mut [u8], mode: i32) -> i32 {
        unsafe {
            crate::fileio::setvbuf(self.ptr.as_ptr(), buf.as_mut_ptr().cast(), mode, buf.len())
        }
    }

    #[inline]
    pub fn set_unbuffered(&self) {
        unsafe { crate::fileio::setbuf(self.ptr.as_ptr(), std::ptr::null_mut()) };
    }

    #[inline]
    pub fn is_eof(&self) -> bool {
        unsafe { crate::fileio::feof(self.ptr.as_ptr()) != 0 }
    }

    #[inline]
    pub fn has_error(&self) -> bool {
        unsafe { crate::fileio::ferror(self.ptr.as_ptr()) != 0 }
    }

    #[inline]
    pub fn ferror(&self) -> i32 {
        unsafe { crate::fileio::ferror(self.ptr.as_ptr()) }
    }

    #[inline]
    pub fn getc(&self) -> i32 {
        unsafe { crate::fileio::fgetc(self.ptr.as_ptr()) }
    }

    #[inline]
    pub fn ungetc(&self, c: i32) -> i32 {
        unsafe { crate::fileio::ungetc(c, self.ptr.as_ptr()) }
    }

    #[inline]
    pub fn putc(&self, c: i32) -> i32 {
        unsafe { crate::fileio::fputc(c, self.ptr.as_ptr()) }
    }

    #[inline]
    pub fn puts(&self, s: &CStr) -> i32 {
        unsafe { crate::fileio::c_fputs(s.as_ptr().cast(), self.ptr.as_ptr()) }
    }

    #[inline]
    pub fn gets(&self, buf: &mut [u8]) -> bool {
        !unsafe { crate::fileio::c_fgets(buf.as_mut_ptr(), buf.len() as i32, self.ptr.as_ptr()) }
            .is_null()
    }

    #[inline]
    pub fn seek(&self, offset: crate::fileio::Off, whence: i32) -> i32 {
        unsafe { crate::fileio::vim_fseek(self.ptr.as_ptr(), offset, whence) }
    }

    #[inline]
    pub fn tell(&self) -> crate::fileio::Off {
        unsafe { crate::fileio::vim_ftell(self.ptr.as_ptr()) }
    }

    #[inline]
    pub fn write_all(&self, bytes: &[u8]) -> bool {
        if bytes.is_empty() {
            return true;
        }
        unsafe {
            crate::fileio::fwrite(bytes.as_ptr().cast(), bytes.len(), 1, self.ptr.as_ptr()) == 1
        }
    }

    #[inline]
    pub fn read_bytes(&self, buf: &mut [u8]) -> usize {
        if buf.is_empty() {
            return 0;
        }
        unsafe { crate::fileio::fread(buf.as_mut_ptr().cast(), 1, buf.len(), self.ptr.as_ptr()) }
    }

    #[inline]
    pub fn read_exact(&self, buf: &mut [u8]) -> bool {
        if buf.is_empty() {
            return true;
        }
        unsafe {
            crate::fileio::fread(buf.as_mut_ptr().cast(), buf.len(), 1, self.ptr.as_ptr()) == 1
        }
    }
}

impl Drop for CFile {
    fn drop(&mut self) {
        if self.owned {
            unsafe {
                crate::fileio::fclose(self.ptr.as_ptr());
            }
        }
    }
}

/// Compatibility wrapper conforming to `fopen(3)`.
fn os_fopen(path: &CStr, flags: &std::ffi::CStr) -> Option<std::ptr::NonNull<crate::fileio::FILE>> {
    let fbytes = flags.to_bytes();
    assert!((1..=2).contains(&fbytes.len()));

    let f0 = fbytes[0];
    let f1 = fbytes.get(1).copied().unwrap_or(0);
    let iflags = if f1 == 0 || f1 == b'b' {
        let base = match f0 {
            b'r' => O_RDONLY,
            b'w' => O_WRONLY | O_CREAT | O_TRUNC,
            b'a' => O_WRONLY | O_CREAT | O_APPEND,
            _ => std::process::abort(),
        };
        #[cfg(windows)]
        {
            if f1 == b'b' { base | O_BINARY } else { base }
        }
        #[cfg(not(windows))]
        {
            base
        }
    } else {
        assert_eq!(f1, b'+');
        match f0 {
            b'r' => O_RDWR,
            b'w' => O_RDWR | O_CREAT | O_TRUNC,
            b'a' => O_RDWR | O_CREAT | O_APPEND,
            _ => std::process::abort(),
        }
    };

    let fd = os_open(path, iflags, 0o666);
    if fd < 0 {
        return None;
    }
    std::ptr::NonNull::new(unsafe { c_fdopen(fd, flags.as_ptr().cast()) })
}

/// Sets file descriptor `fd` to close-on-exec (Unix) or non-inheritable (Windows).
pub fn os_set_cloexec(fd: i32) -> i32 {
    #[cfg(not(windows))]
    unsafe {
        let fdflags = fcntl(fd, F_GETFD);
        if fdflags < 0 {
            let e = *errno_ptr();
            let _ = logmsg!(
                4,
                None,
                Some(c"os_set_cloexec"),
                line!() as i32,
                true,
                c"Failed to get flags on descriptor %d: %s",
                fd,
                strerror(e),
            );
            *errno_ptr() = e;
            return -1;
        }
        if (fdflags & FD_CLOEXEC) == 0 && fcntl(fd, F_SETFD, fdflags | FD_CLOEXEC) == -1 {
            let e = *errno_ptr();
            let _ = logmsg!(
                4,
                None,
                Some(c"os_set_cloexec"),
                line!() as i32,
                true,
                c"Failed to set CLOEXEC on descriptor %d: %s",
                fd,
                strerror(e),
            );
            *errno_ptr() = e;
            return -1;
        }
        0
    }
    #[cfg(windows)]
    unsafe {
        let h = _get_osfhandle(fd);
        if h == -1 || SetHandleInformation(h as *mut c_void, 1, 0) == 0 {
            return -1;
        }
        0
    }
}

/// Close a file.
pub fn os_close(fd: i32) -> i32 {
    unsafe {
        let mut req: uv_fs_buf_t = [0; 80];
        let r = uv_fs_close(ptr::null_mut(), &raw mut req, fd, ptr::null());
        uv_fs_req_cleanup((&raw mut req).cast());
        r
    }
}

/// Duplicate file descriptor.
pub fn os_dup(fd: i32) -> i32 {
    unsafe {
        loop {
            let ret = dup(fd);

            if ret < 0 {
                let ep = errno_ptr();
                let error = uv_translate_sys_error(*ep);
                *ep = 0;
                if error == UV_EINTR {
                    continue;
                }
                return error;
            }
            return ret;
        }
    }
}

/// Duplicates file descriptor `fd` and marks the copy close-on-exec.
#[cfg(windows)]
pub fn os_dup_cloexec(fd: i32) -> i32 {
    let newfd = os_dup(fd);
    if newfd >= 0 {
        let _ = os_set_cloexec(newfd);
    }
    newfd
}

/// Open the file descriptor for stdin.
pub fn os_open_stdin_fd() -> i32 {
    if exc_state().stdin_fd.get() > 0 {
        exc_state().stdin_fd.get()
    } else {
        let fd = os_dup(STDIN_FILENO);
        #[cfg(windows)]
        os_redirect_stdin_to_conin();
        fd
    }
}

/// Read from a file.
pub fn os_read(fd: i32, ret_eof: &mut bool, ret_buf: &mut [u8], non_blocking: bool) -> isize {
    *ret_eof = false;
    let size = ret_buf.len();
    if size == 0 {
        return 0;
    }
    let mut read_bytes: usize = 0;
    while read_bytes != size {
        assert!(size >= read_bytes);
        #[cfg(windows)]
        let cur_read_bytes = unsafe {
            _read(
                fd,
                ret_buf.as_mut_ptr().wrapping_add(read_bytes).cast(),
                (size - read_bytes) as u32,
            )
        } as isize;
        #[cfg(not(windows))]
        let cur_read_bytes = unsafe {
            read(
                fd,
                ret_buf.as_mut_ptr().wrapping_add(read_bytes).cast(),
                size - read_bytes,
            )
        };

        if cur_read_bytes > 0 {
            read_bytes += cur_read_bytes as usize;
        }
        if cur_read_bytes < 0 {
            let error = unsafe {
                let ep = errno_ptr();
                let err = uv_translate_sys_error(*ep);
                *ep = 0;
                err
            };
            if non_blocking && error == UV_EAGAIN {
                break;
            } else if error == UV_EINTR || error == UV_EAGAIN {
                continue;
            } else {
                return error as isize;
            }
        }
        if cur_read_bytes == 0 {
            *ret_eof = true;
            break;
        }
    }
    read_bytes as isize
}

#[cfg(unix)]
pub fn os_readv_two_slices(
    fd: i32,
    ret_eof: &mut bool,
    buf1: &mut [u8],
    buf2: &mut [u8],
    non_blocking: bool,
) -> isize {
    let mut iov = [
        iovec {
            iov_base: buf1.as_mut_ptr().cast::<c_void>(),
            iov_len: buf1.len(),
        },
        iovec {
            iov_base: buf2.as_mut_ptr().cast::<c_void>(),
            iov_len: buf2.len(),
        },
    ];
    os_readv(fd, ret_eof, &mut iov, non_blocking)
}

/// Read from a file to multiple buffers at once.
#[cfg(unix)]
pub fn os_readv(fd: i32, ret_eof: &mut bool, iov_slice: &mut [iovec], non_blocking: bool) -> isize {
    let mut iov = iov_slice.as_mut_ptr();
    let mut iov_size = iov_slice.len();
    unsafe {
        *ret_eof = false;
        #[cfg(not(windows))]
        {
            let mut read_bytes: usize = 0;
            let mut toread: usize = 0;
            for i in 0..iov_size {
                let len = (*iov.add(i)).iov_len;
                assert!(toread <= usize::MAX - len);
                toread += len;
            }
            while read_bytes < toread && iov_size != 0 && !*ret_eof {
                let mut cur_read_bytes = readv(fd, iov, iov_size as i32);
                if cur_read_bytes == 0 {
                    *ret_eof = true;
                }
                if cur_read_bytes > 0 {
                    read_bytes += cur_read_bytes as usize;
                    while iov_size != 0 && cur_read_bytes != 0 {
                        if (cur_read_bytes as usize) < (*iov).iov_len {
                            (*iov).iov_len -= cur_read_bytes as usize;
                            (*iov).iov_base = (*iov)
                                .iov_base
                                .cast::<u8>()
                                .add(cur_read_bytes as usize)
                                .cast();
                            cur_read_bytes = 0;
                        } else {
                            cur_read_bytes -= (*iov).iov_len as isize;
                            iov_size -= 1;
                            iov = iov.add(1);
                        }
                    }
                } else if cur_read_bytes < 0 {
                    let ep = errno_ptr();
                    let error = uv_translate_sys_error(*ep);
                    *ep = 0;
                    if non_blocking && error == UV_EAGAIN {
                        break;
                    } else if error == UV_EINTR || error == UV_EAGAIN {
                        continue;
                    } else {
                        return error as isize;
                    }
                }
            }
            read_bytes as isize
        }
        #[cfg(windows)]
        {
            let _ = (fd, &mut iov, &mut iov_size, non_blocking);
            0
        }
    }
}

/// Write to a file.
pub fn os_write(fd: i32, buf: &[u8], non_blocking: bool) -> isize {
    let size = buf.len();
    if size == 0 {
        return 0;
    }
    let mut written_bytes: usize = 0;
    while written_bytes != size {
        assert!(size >= written_bytes);
        #[cfg(windows)]
        let cur_written_bytes = unsafe {
            _write(
                fd,
                buf.as_ptr().wrapping_add(written_bytes).cast(),
                (size - written_bytes) as u32,
            )
        } as isize;
        #[cfg(not(windows))]
        let cur_written_bytes = unsafe {
            write(
                fd,
                buf.as_ptr().wrapping_add(written_bytes).cast(),
                size - written_bytes,
            )
        };

        if cur_written_bytes > 0 {
            written_bytes += cur_written_bytes as usize;
        }
        if cur_written_bytes < 0 {
            let error = unsafe {
                let ep = errno_ptr();
                let err = uv_translate_sys_error(*ep);
                *ep = 0;
                err
            };
            if non_blocking && error == UV_EAGAIN {
                break;
            } else if error == UV_EINTR || error == UV_EAGAIN {
                continue;
            } else {
                return error as isize;
            }
        }
        if cur_written_bytes == 0 {
            return UV_UNKNOWN as isize;
        }
    }
    written_bytes as isize
}

/// Copies a file from `path` to `new_path`.
pub fn os_copy(path: &CStr, new_path: &CStr, flags: i32) -> i32 {
    let mut req: uv_fs_buf_t = [0; 80];
    let r = unsafe {
        uv_fs_copyfile(
            ptr::null_mut(),
            &raw mut req,
            path.as_ptr(),
            new_path.as_ptr(),
            flags,
            ptr::null(),
        )
    };
    unsafe { uv_fs_req_cleanup((&raw mut req).cast()) };
    r
}

/// Flushes file modifications to disk.
pub fn os_fsync(fd: i32) -> i32 {
    unsafe {
        let mut req: uv_fs_buf_t = [0; 80];
        let r = uv_fs_fsync(ptr::null_mut(), &raw mut req, fd, ptr::null());
        uv_fs_req_cleanup((&raw mut req).cast());
        exc_state()
            .g_stats
            .fsync
            .set(exc_state().g_stats.fsync.get() + (1));
        r
    }
}

fn os_stat(name: &CStr, statbuf: &mut uv_stat_t) -> i32 {
    if name.to_bytes().is_empty() {
        return UV_ENOENT;
    }
    unsafe {
        let mut request: uv_fs_buf_t = [0; 80];
        let result = uv_fs_stat(
            ptr::null_mut(),
            &raw mut request,
            name.as_ptr(),
            ptr::null(),
        );
        if result == 0 {
            *statbuf = *uv_fs_get_statbuf(&raw mut request);
        }
        uv_fs_req_cleanup((&raw mut request).cast());
        result
    }
}

/// Get the file permissions for a given file.
pub fn os_getperm(name: &CStr) -> i32 {
    let mut statbuf = uv_stat_t::default();
    let stat_result = os_stat(name, &mut statbuf);
    if stat_result == 0 {
        statbuf.st_mode as i32
    } else {
        stat_result
    }
}

/// Set the permission of a file.
pub fn os_setperm(name: &CStr, perm: i32) -> bool {
    unsafe {
        let mut req: uv_fs_buf_t = [0; 80];
        let r = uv_fs_chmod(
            ptr::null_mut(),
            &raw mut req,
            name.as_ptr(),
            perm,
            ptr::null(),
        );
        uv_fs_req_cleanup((&raw mut req).cast());
        r == 0
    }
}

/// Set the permission of the file referred to by the open file descriptor.
#[cfg(unix)]
pub fn os_fsetperm(fd: i32, perm: i32) -> bool {
    unsafe {
        let mut req: uv_fs_buf_t = [0; 80];
        let r = uv_fs_fchmod(ptr::null_mut(), &raw mut req, fd, perm, ptr::null());
        uv_fs_req_cleanup((&raw mut req).cast());
        r == 0
    }
}

/// Copy extended attributes `from_file` to `to_file`.
pub fn os_copy_xattr(from_file_opt: Option<&CStr>, to_file_opt: Option<&CStr>) {
    #[cfg(not(target_os = "linux"))]
    let _ = (from_file_opt, to_file_opt);
    #[cfg(target_os = "linux")]
    unsafe {
        let Some(from_file) = from_file_opt else {
            return;
        };
        let to_file_ptr = to_file_opt.map_or(ptr::null(), CStr::as_ptr).cast::<u8>();
        let mut size = listxattr(from_file.as_ptr().cast(), ptr::null_mut(), 0);
        if size <= 0 {
            return;
        }
        let mut xattr_buf = vec![0u8; size as usize];
        size = listxattr(
            from_file.as_ptr().cast(),
            xattr_buf.as_mut_ptr(),
            size as usize,
        );
        let tsize = size;

        let ep = errno_ptr();
        *ep = 0;

        let mut max_vallen: isize = 0;
        let mut val_buf: Vec<u8> = Vec::new();
        let mut errmsg: Option<&CStr> = None;

        'outer: for round in 0..2 {
            let mut key = xattr_buf.as_ptr();
            if round == 1 {
                size = tsize;
            }

            while size > 0 {
                let val_ptr = if round != 0 {
                    val_buf.as_mut_ptr()
                } else {
                    ptr::null_mut()
                };
                let vallen = getxattr(
                    from_file.as_ptr().cast(),
                    key,
                    val_ptr.cast(),
                    if round != 0 { max_vallen as usize } else { 0 },
                );
                if vallen >= 0
                    && round != 0
                    && setxattr(to_file_ptr, key, val_ptr.cast(), vallen as usize, 0) == 0
                {
                } else if *ep != 0 {
                    match *ep {
                        E2BIG => {
                            errmsg = Some(c"E1508: Size of the extended attribute value is larger than the maximum size allowed");
                            break 'outer;
                        }
                        ENOTSUP | EACCES | EPERM => {}
                        ERANGE => {
                            errmsg = Some(c"E1506: Buffer too small to copy xattr value or key");
                            break 'outer;
                        }
                        _ => {
                            errmsg = Some(
                                c"E1509: Error occurred when reading or writing extended attribute",
                            );
                            break 'outer;
                        }
                    }
                }

                if round == 0 && vallen > max_vallen {
                    max_vallen = vallen;
                }

                let keylen = (CStr::from_ptr(key.cast()).to_bytes().len() + 1) as isize;
                size -= keylen;
                key = key.add(keylen as usize);
            }
            if round != 0 {
                break;
            }
            val_buf = vec![0u8; (max_vallen as usize) + 1];
        }

        if let Some(errmsg) = errmsg {
            emsg(gettext(errmsg));
        }
    }
}

pub fn os_get_acl(_fname: &CStr) -> VimAcl {
    ptr::null_mut()
}

pub fn os_set_acl(_fname: &CStr, _aclent: VimAcl) {}

pub fn os_free_acl(_aclent: VimAcl) {}

/// Checks if the current user owns a file.
pub fn os_file_owned(fname: &CStr) -> bool {
    #[cfg(not(windows))]
    {
        let uid = u64::from(getuid());
        let mut finfo = FileInfo::new();
        let file_owned = os_fileinfo(fname, &mut finfo) && finfo.stat.st_uid == uid;
        let link_owned = os_fileinfo_link(fname, &mut finfo) && finfo.stat.st_uid == uid;
        file_owned && link_owned
    }
    #[cfg(windows)]
    {
        let _ = fname;
        true
    }
}

/// Changes the owner and group of a file, like `chown(2)`.
#[cfg(unix)]
pub fn os_chown(path: &CStr, owner: uv_uid_t, group: uv_gid_t) -> i32 {
    unsafe {
        let mut req: uv_fs_buf_t = [0; 80];
        let r = uv_fs_chown(
            ptr::null_mut(),
            &raw mut req,
            path.as_ptr(),
            owner,
            group,
            ptr::null(),
        );
        uv_fs_req_cleanup((&raw mut req).cast());
        r
    }
}

/// Changes the owner and group of an open file descriptor, like `fchown(2)`.
#[cfg_attr(not(unix), cfg(test))]
pub fn os_fchown(fd: i32, owner: uv_uid_t, group: uv_gid_t) -> i32 {
    unsafe {
        let mut req: uv_fs_buf_t = [0; 80];
        let r = uv_fs_fchown(ptr::null_mut(), &raw mut req, fd, owner, group, ptr::null());
        uv_fs_req_cleanup((&raw mut req).cast());
        r
    }
}

/// Check if a path exists.
pub fn os_path_exists(path: &CStr) -> bool {
    let mut statbuf = uv_stat_t::default();
    os_stat(path, &mut statbuf) == 0
}

/// Sets file access and modification times.
#[cfg(unix)]
pub fn os_file_settime(path: &CStr, atime: f64, mtime: f64) -> i32 {
    unsafe {
        let mut req: uv_fs_buf_t = [0; 80];
        let r = uv_fs_utime(
            ptr::null_mut(),
            &raw mut req,
            path.as_ptr(),
            atime,
            mtime,
            ptr::null(),
        );
        uv_fs_req_cleanup((&raw mut req).cast());
        r
    }
}

/// Check if a file is readable.
pub fn os_file_is_readable(name: &CStr) -> bool {
    unsafe {
        let mut req: uv_fs_buf_t = [0; 80];
        let r = uv_fs_access(
            ptr::null_mut(),
            &raw mut req,
            name.as_ptr(),
            R_OK,
            ptr::null(),
        );
        uv_fs_req_cleanup((&raw mut req).cast());
        r == 0
    }
}

/// Check if a file is writable (`0` = not writable, `1` = writable file, `2` = writable dir).
pub fn os_file_is_writable(name: &CStr) -> i32 {
    let mut req: uv_fs_buf_t = [0; 80];
    let r = unsafe {
        uv_fs_access(
            ptr::null_mut(),
            &raw mut req,
            name.as_ptr(),
            W_OK,
            ptr::null(),
        )
    };
    unsafe { uv_fs_req_cleanup((&raw mut req).cast()) };
    if r == 0 {
        if os_isdir(name) { 2 } else { 1 }
    } else {
        0
    }
}

/// Rename a file or directory.
pub fn os_rename(path: &CStr, new_path: &CStr) -> bool {
    unsafe {
        let mut req: uv_fs_buf_t = [0; 80];
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut r = uv_fs_rename(
            ptr::null_mut(),
            &raw mut req,
            path.as_ptr(),
            new_path.as_ptr(),
            ptr::null(),
        );
        uv_fs_req_cleanup((&raw mut req).cast());
        #[cfg(windows)]
        {
            const UV_EPERM: i32 = -4048;
            const UV_EBUSY: i32 = -4082;
            let mut ms: u64 = 1;
            while (r == UV_EPERM || r == UV_EBUSY) && ms <= 64 {
                crate::os::time::os_sleep(ms);
                r = uv_fs_rename(
                    ptr::null_mut(),
                    &raw mut req,
                    path.as_ptr(),
                    new_path.as_ptr(),
                    ptr::null(),
                );
                uv_fs_req_cleanup((&raw mut req).cast());
                ms *= 4;
            }
        }
        r == 0
    }
}

/// Make a directory.
pub fn os_mkdir(path: &CStr, mode: i32) -> i32 {
    unsafe {
        let mut req: uv_fs_buf_t = [0; 80];
        let r = uv_fs_mkdir(
            ptr::null_mut(),
            &raw mut req,
            path.as_ptr(),
            mode,
            ptr::null(),
        );
        uv_fs_req_cleanup((&raw mut req).cast());
        r
    }
}

/// Make a directory, with higher levels when needed.
pub fn os_mkdir_recurse(
    dir: &CStr,
    mode: i32,
    failed_dir: &mut Option<std::ffi::CString>,
    mut created: Option<&mut Option<std::ffi::CString>>,
) -> i32 {
    let dir_bytes = dir.to_bytes();
    let dirlen = dir_bytes.len();
    let mut curdir_vec: Vec<u8> = dir.to_bytes_with_nul().to_vec();
    let past_head_idx = dirlen - get_past_head(dir_bytes).len();
    let mut e_idx = dirlen;
    let past_head_save = curdir_vec[past_head_idx];

    while !os_isdir(crate::memory::bytes_as_cstr(&curdir_vec)) {
        let cur_bytes = &curdir_vec[..e_idx];
        e_idx = cur_bytes.len() - path_tail_with_sep(cur_bytes).len();
        if e_idx <= past_head_idx {
            curdir_vec[past_head_idx] = 0;
            break;
        }
        curdir_vec[e_idx] = 0;
    }
    while e_idx < dirlen {
        if e_idx > past_head_idx {
            curdir_vec[e_idx] = PATHSEP;
        } else {
            curdir_vec[past_head_idx] = past_head_save;
        }
        let component_len = crate::memory::bytes_until_nul(&curdir_vec[e_idx..]).len();
        e_idx += component_len;
        if e_idx == dirlen
            && component_len > 0
            && curdir_vec[e_idx - component_len..e_idx]
                .iter()
                .all(|&b| b == PATHSEP)
        {
            break;
        }
        let curdir_cstr = crate::memory::bytes_as_cstr(&curdir_vec);
        let ret = os_mkdir(curdir_cstr, mode);
        if ret != 0 {
            *failed_dir = Some(curdir_cstr.to_owned());
            return ret;
        } else if let Some(ref mut c_out) = created
            && c_out.is_none()
        {
            **c_out = FullName_save(Some(curdir_cstr.to_bytes()), false);
        }
    }
    0
}

/// Create the parent directory of a file if it does not exist.
pub fn os_file_mkdir(fname_in: &CStr, mode: i32) -> i32 {
    let fname_bytes = fname_in.to_bytes();
    let mut fname_vec = fname_in.to_bytes_with_nul().to_vec();
    if !dir_of_file_exists(fname_bytes) {
        let tail_off = fname_bytes.len() - path_tail_with_sep(fname_bytes).len();
        if fname_vec.len() >= 2 && vim_ispathsep(i32::from(fname_vec[fname_vec.len() - 2])) {
            emsg(gettext(E_NONAME));
            return -1;
        }
        let c = fname_vec[tail_off];
        fname_vec[tail_off] = (NUL) as u8;
        let mut failed_dir: Option<std::ffi::CString> = None;
        let r = os_mkdir_recurse(
            crate::memory::bytes_as_cstr(&fname_vec),
            mode,
            &mut failed_dir,
            None,
        );
        if r < 0 {
            let _ = semsg!(gettext(E_MKDIR), failed_dir.as_deref(), uv_strerror(r));
        }
        fname_vec[tail_off] = c;
        return r;
    }
    0
}

/// Create a unique temporary directory.
pub fn os_mkdtemp(templ: &CStr, path: &mut [u8]) -> i32 {
    let mut request: uv_fs_buf_t = [0; 80];
    let result = unsafe {
        uv_fs_mkdtemp(
            ptr::null_mut(),
            &raw mut request,
            templ.as_ptr(),
            ptr::null(),
        )
    };
    if result == 0 {
        let res_path = unsafe { uv_fs_get_path(&raw const request) };
        let res_bytes = if res_path.is_null() {
            &[][..]
        } else {
            unsafe { CStr::from_ptr(res_path).to_bytes() }
        };
        crate::memory::copy_bytes_to_c_buf(path, res_bytes);
        to_slash(path);
    }
    unsafe { uv_fs_req_cleanup((&raw mut request).cast()) };
    result
}

/// Remove a directory.
pub fn os_rmdir(path: &CStr) -> i32 {
    unsafe {
        let mut req: uv_fs_buf_t = [0; 80];
        let r = uv_fs_rmdir(ptr::null_mut(), &raw mut req, path.as_ptr(), ptr::null());
        uv_fs_req_cleanup((&raw mut req).cast());
        r
    }
}

/// Remove a file.
pub fn os_remove(path: &CStr) -> i32 {
    unsafe {
        let mut req: uv_fs_buf_t = [0; 80];
        let r = uv_fs_unlink(ptr::null_mut(), &raw mut req, path.as_ptr(), ptr::null());
        uv_fs_req_cleanup((&raw mut req).cast());
        r
    }
}

/// Get the file information for a given path.
pub fn os_fileinfo(path: &CStr, file_info: &mut FileInfo) -> bool {
    *file_info = FileInfo::new();
    os_stat(path, &mut file_info.stat) == 0
}

/// Parses `path` into a `FileInfo` structure.
pub fn os_fileinfo2(path: &CStr, info: &mut FileInfo) -> bool {
    *info = FileInfo::new();
    let path_bytes = path.to_bytes();
    if path_with_url(path_bytes) {
        return true;
    }
    #[cfg(windows)]
    let mut p = path_skip_sep(path_bytes, false);
    #[cfg(not(windows))]
    let p = path_skip_sep(path_bytes, false);
    let path_len = path_bytes.len();
    let leading_slashes = path_len - p.len();

    #[cfg(windows)]
    {
        let p0 = p.first().copied().unwrap_or(0);
        let p1 = p.get(1).copied().unwrap_or(0);
        if leading_slashes == 0 && p0.is_ascii_alphabetic() && p1 == b':' {
            info.r#type = K_PATH_DRIVE;
            p = path_skip_sep(&p[2..], false);
            info.rest_off = path_len - p.len();
            return true;
        }
        if leading_slashes >= 2 && (p0 == b'?' || p0 == b'.') {
            if !vim_ispathsep_nocolon(i32::from(p1)) {
                return true;
            }
            info.r#type = K_PATH_DEVICE;
            info.prefix_off = leading_slashes - 2;
            p = path_skip_sep(&p[2..], false);
            if p.get(..3).is_some_and(|s| s.eq_ignore_ascii_case(b"unc"))
                && p.get(3)
                    .is_some_and(|&b| vim_ispathsep_nocolon(i32::from(b)))
            {
                info.r#type = K_PATH_DEVICE_UNC;
                p = path_skip_sep(&p[4..], false);
                info.root_off = path_len - p.len();
                p = path_skip_sep(path_next_component(p), false);
                p = path_skip_sep(path_next_component(p), false);
                info.rest_off = path_len - p.len();
                return true;
            }
            info.root_off = path_len - p.len();
            if p.first().is_some_and(u8::is_ascii_alphabetic) && p.get(1) == Some(&b':') {
                p = &p[2..];
            }
            p = path_skip_sep(path_next_component(p), false);
            info.rest_off = path_len - p.len();
            return true;
        }
        if leading_slashes == 2 {
            info.r#type = K_PATH_UNC;
            p = path_skip_sep(path_next_component(p), false);
            p = path_skip_sep(path_next_component(p), false);
            info.rest_off = path_len - p.len();
            return true;
        }
    }

    info.r#type = K_PATH_GENERIC;
    info.rest_off = leading_slashes;
    info.root_off = if leading_slashes > 2 {
        leading_slashes - 1
    } else {
        0
    };
    info.prefix_off = info.root_off;
    true
}

/// Get the file information for a given path without following links.
pub fn os_fileinfo_link(path: &CStr, file_info: &mut FileInfo) -> bool {
    *file_info = FileInfo::new();
    if path.to_bytes().is_empty() {
        return false;
    }
    unsafe {
        let mut request: uv_fs_buf_t = [0; 80];
        let ok = uv_fs_lstat(
            ptr::null_mut(),
            &raw mut request,
            path.as_ptr(),
            ptr::null(),
        ) == 0;
        if ok {
            file_info.stat = *uv_fs_get_statbuf(&raw mut request);
        }
        uv_fs_req_cleanup((&raw mut request).cast());
        ok
    }
}

/// Get the file information for a given file descriptor.
pub fn os_fileinfo_fd(file_descriptor: i32, file_info: &mut FileInfo) -> bool {
    *file_info = FileInfo::new();
    {
        let mut request: uv_fs_buf_t = [0; 80];
        let ok = unsafe {
            uv_fs_fstat(
                ptr::null_mut(),
                &raw mut request,
                file_descriptor,
                ptr::null(),
            )
        } == 0;
        if ok {
            file_info.stat = unsafe { *uv_fs_get_statbuf(&raw mut request) };
        }
        unsafe { uv_fs_req_cleanup((&raw mut request).cast()) };
        ok
    }
}

/// Compare the inodes of two `FileInfo`s.
pub fn os_fileinfo_id_equal(file_info_1: &FileInfo, file_info_2: &FileInfo) -> bool {
    file_info_1.stat.st_ino == file_info_2.stat.st_ino
        && file_info_1.stat.st_dev == file_info_2.stat.st_dev
}

/// Get the `FileID` of a `FileInfo`.
#[cfg(test)]
pub fn os_fileinfo_id(file_info: &FileInfo) -> FileID {
    FileID {
        inode: file_info.stat.st_ino,
        device_id: file_info.stat.st_dev,
    }
}

/// Get the inode of a `FileInfo`.
pub fn os_fileinfo_inode(file_info: &FileInfo) -> u64 {
    file_info.stat.st_ino
}

/// Get the size of a file from a `FileInfo`.
pub fn os_fileinfo_size(file_info: &FileInfo) -> u64 {
    file_info.stat.st_size
}

/// Get the number of hardlinks from a `FileInfo`.
pub fn os_fileinfo_hardlinks(file_info: &FileInfo) -> u64 {
    file_info.stat.st_nlink
}

/// Get the blocksize from a `FileInfo`.
pub fn os_fileinfo_blocksize(file_info: &FileInfo) -> u64 {
    file_info.stat.st_blksize
}

/// Get the `FileID` for a given path, or `None` if the file cannot be found.
pub fn os_fileid(path: &CStr) -> Option<FileID> {
    let mut statbuf = uv_stat_t::default();
    (os_stat(path, &mut statbuf) == 0).then_some(FileID {
        inode: statbuf.st_ino,
        device_id: statbuf.st_dev,
    })
}

/// Return the canonicalized absolute pathname.
pub fn os_realpath<'a>(name: &CStr, buf: &'a mut [u8]) -> Option<&'a CStr> {
    unsafe {
        let mut request: uv_fs_buf_t = [0; 80];
        let result = uv_fs_realpath(
            ptr::null_mut(),
            &raw mut request,
            name.as_ptr(),
            ptr::null(),
        );
        if result == 0 {
            let res_ptr = uv_fs_get_ptr(&raw const request).cast::<std::ffi::c_char>();
            let res_bytes = if res_ptr.is_null() {
                &[][..]
            } else {
                CStr::from_ptr(res_ptr).to_bytes()
            };
            crate::memory::copy_bytes_to_c_buf(buf, res_bytes);
            to_slash(buf);
        }
        uv_fs_req_cleanup((&raw mut request).cast());
        (result == 0).then(|| crate::memory::bytes_as_cstr(buf))
    }
}

#[cfg(windows)]
pub fn os_realpath_cstr(name: &CStr, len: usize) -> Option<std::ffi::CString> {
    let mut buf = vec![0u8; len];
    os_realpath(name, &mut buf).map(CStr::to_owned)
}

#[cfg(windows)]
pub fn os_resolve_shortcut(fname_opt: Option<&CStr>) -> Option<std::ffi::CString> {
    let fname = fname_opt?;
    #[cfg(windows)]
    unsafe {
        let bytes = fname.to_bytes();
        if bytes.len() <= 4 || !bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".lnk") {
            return None;
        }

        let mut rfname: Option<std::ffi::CString> = None;
        let mut pslw: *mut IShellLinkW = ptr::null_mut();
        let mut ppf: *mut IPersistFile = ptr::null_mut();

        let _ = CoInitialize(ptr::null_mut());

        let hr = CoCreateInstance(
            &CLSID_SHELL_LINK,
            ptr::null_mut(),
            1, // CLSCTX_INPROC_SERVER
            &raw const IID_ISHELL_LINK_W,
            (&raw mut pslw).cast(),
        );
        if hr == 0 {
            let mut p: Vec<u16> = Vec::new();
            let r = utf8_to_utf16(bytes, -1, &mut p);
            if r != 0 {
                semsg!(c"utf8_to_utf16 failed: %d", r);
            } else if !p.is_empty() {
                let hr2 = ((*(*pslw).lp_vtbl).query_interface)(
                    pslw,
                    &raw const IID_IPERSIST_FILE,
                    (&raw mut ppf).cast(),
                );
                if hr2 == 0 {
                    let hr3 = ((*(*ppf).lp_vtbl).load)(ppf, p.as_ptr(), 0);
                    if hr3 == 0 {
                        let mut wsz = [0u16; 260];
                        let mut ffdw = [0u8; 600];
                        let hr4 = ((*(*pslw).lp_vtbl).get_path)(
                            pslw,
                            wsz.as_mut_ptr(),
                            260,
                            ffdw.as_mut_ptr().cast(),
                            0,
                        );
                        if hr4 == 0 && wsz[0] != 0 {
                            let mut rfname_cstr: Option<std::ffi::CString> = None;
                            let r2 = utf16_to_utf8(&wsz, -1, &mut rfname_cstr);
                            if r2 != 0 {
                                semsg!(c"utf16_to_utf8 failed: %d", r2);
                            } else if let Some(cstr) = rfname_cstr {
                                let mut v = cstr.into_bytes_with_nul();
                                to_slash(&mut v);
                                rfname = Some(std::ffi::CString::from_vec_with_nul(v).unwrap());
                            }
                        }
                    }
                }
            }
        }

        if !ppf.is_null() {
            let _ = ((*(*ppf).lp_vtbl).release)(ppf);
        }
        if !pslw.is_null() {
            let _ = ((*(*pslw).lp_vtbl).release)(pslw);
        }

        CoUninitialize();
        rfname
    }
    #[cfg(not(windows))]
    {
        let _ = fname;
        None
    }
}

#[cfg(windows)]
pub fn os_is_reparse_point_include(path: &CStr) -> bool {
    #[cfg(windows)]
    {
        let mut utf16_vec: Vec<u16> = Vec::new();
        let r = utf8_to_utf16(path.to_bytes(), -1, &mut utf16_vec);
        if r != 0 {
            semsg!(c"utf8_to_utf16 failed: %d", r);
            return false;
        }

        let is_sep = |c: u16| c == (b'\\' as u16) || c == (b'/' as u16);
        let mut p_idx = 0usize;
        let c_at = |idx: usize| utf16_vec.get(idx).copied().unwrap_or(0);
        let p0 = (c_at(0) & 0xff) as u8;
        if p0.is_ascii_alphabetic() && c_at(1) == (b':' as u16) && is_sep(c_at(2)) {
            p_idx = 3;
        } else if is_sep(c_at(0)) && is_sep(c_at(1)) {
            p_idx = 2;
        }

        let mut buf = [0u16; 260];
        let mut result = false;

        while c_at(p_idx) != 0 {
            let mut q_idx = p_idx;
            while c_at(q_idx) != 0 && !is_sep(c_at(q_idx)) {
                q_idx += 1;
            }
            if c_at(q_idx) == 0 {
                p_idx = q_idx;
            } else {
                p_idx = q_idx + 1;
            }
            let len = q_idx;
            if len >= 260 {
                break;
            }
            buf[..len].copy_from_slice(&utf16_vec[..len]);
            buf[len] = 0;
            let attr = unsafe { GetFileAttributesW(buf.as_ptr()) };
            if attr != 0xffff_ffff && (attr & 0x0400) != 0 {
                result = true;
                break;
            }
        }
        result
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    #[test]
    fn directory_scan_survives_moves_and_early_drop() {
        use crate::os::scandir::Directory;

        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let source = CString::new(root.join("src").to_str().unwrap()).unwrap();
        let manifest = CString::new(root.join("Cargo.toml").to_str().unwrap()).unwrap();
        let mut scan = Directory::open(&source).unwrap();
        let first = scan.next_entry().unwrap().to_owned();
        let mut scan = Box::new(scan);
        let mut entries = vec![first];
        while let Some(entry) = scan.next_entry() {
            entries.push(entry.to_owned());
        }
        assert!(entries.iter().any(|entry| entry == c"nvim"));
        assert!(scan.next_entry().is_none());
        drop(scan);

        let mut partial = Directory::open(&source).unwrap();
        assert!(partial.next_entry().is_some());
        drop(partial);
        assert!(Directory::open(&manifest).is_err());
    }

    #[test]
    fn fileinfo_and_fileid_accessors_work() {
        let mut fi1 = FileInfo::new();
        fi1.stat.st_ino = 42;
        fi1.stat.st_dev = 7;
        fi1.stat.st_size = 1234;
        fi1.stat.st_nlink = 2;
        fi1.stat.st_blksize = 4096;

        let fi2 = fi1;
        assert!(os_fileinfo_id_equal(&fi1, &fi2));
        assert_eq!(os_fileinfo_inode(&fi1), 42);
        assert_eq!(os_fileinfo_size(&fi1), 1234);
        assert_eq!(os_fileinfo_hardlinks(&fi1), 2);
        assert_eq!(os_fileinfo_blocksize(&fi1), 4096);

        assert_eq!(
            os_fileinfo_id(&fi1),
            FileID {
                inode: 42,
                device_id: 7,
            }
        );
    }

    #[test]
    fn dirname_chdir_isdir_nodetype_and_can_exe() {
        let _guard = crate::globals::TEST_GLOBAL_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        {
            let mut cwd = [0u8; MAXPATHL];
            assert!(os_dirname(&mut cwd));
            let cwd_len = crate::memory::bytes_until_nul(&cwd).len();
            assert!(cwd_len > 0);
            let mut tiny = [0u8; 4];
            assert!(!os_dirname(&mut tiny[..cwd_len.min(3)]));

            // os_chdir("~") fails and leaves cwd unchanged
            assert!(!os_isdir(c"~"));
            assert_ne!(os_chdir(c"~"), 0);
            assert_ne!(os_chdir(c"~/"), 0);

            assert!(!os_isdir(c""));
            assert!(!os_isdir(c"non-existing-directory-xyz"));
            assert!(!os_isdir(c"/non-existing-directory-xyz"));
            assert!(os_isdir(c"."));
            assert!(os_isdir(c".."));
            assert!(os_isdir(crate::memory::bytes_as_cstr(&cwd)));

            assert_eq!(os_nodetype(c"non-existing-file-xyz"), NODE_NORMAL);
            #[cfg(not(windows))]
            assert_eq!(os_nodetype(c"/dev/stderr"), NODE_WRITABLE);

            let mut abspath: Option<CString> = None;
            assert!(!os_can_exe(c".", Some(&mut abspath), true));
            assert!(abspath.is_none());
            assert!(!os_can_exe(
                c"does-not-exist.file",
                Some(&mut abspath),
                true
            ));
            assert!(abspath.is_none());

            #[cfg(windows)]
            let tool = c"cmd";
            #[cfg(not(windows))]
            let tool = c"sh";
            assert!(os_can_exe(tool, Some(&mut abspath), true));
            let abspath_cstr = abspath.unwrap();
            assert!(crate::path::path_is_absolute(abspath_cstr.to_bytes()));
        }
    }

    #[test]
    fn open_read_write_rename_remove_mkdir_and_permissions() {
        let _guard = crate::globals::TEST_GLOBAL_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        {
            let mut cwd_buf = [0u8; MAXPATHL];
            assert!(os_dirname(&mut cwd_buf));
            let cwd = crate::memory::bytes_as_cstr(&cwd_buf).to_str().unwrap();
            let base = format!("{cwd}/target/ut_fs_{}", std::process::id());
            let _ = std::fs::remove_dir_all(&base);

            let base_c = CString::new(base.clone()).unwrap();
            assert_eq!(os_mkdir(base_c.as_c_str(), 0o700), 0);
            assert_ne!(os_mkdir(base_c.as_c_str(), 0o700), 0);
            assert!(os_isdir(base_c.as_c_str()));
            assert!(os_path_exists(base_c.as_c_str()));
            assert!(!os_path_exists(c"non-existing-file-xyz"));
            assert_eq!(os_getperm(c"non-existing-file-xyz"), UV_ENOENT);
            assert!(os_getperm(base_c.as_c_str()) > 0);
            assert!(!os_setperm(c"non-existing-file-xyz", 0o700));
            assert_eq!(os_file_is_writable(base_c.as_c_str()), 2);

            // os_open / os_write / os_read / os_close
            assert_eq!(os_open(c"non-existing-file-xyz", O_RDWR, 0), UV_ENOENT);
            assert!(os_close(-1) < 0);

            let fpath = format!("{base}/test.dat");
            let fpath_c = CString::new(fpath.clone()).unwrap();
            let fd = os_open(fpath_c.as_c_str(), O_CREAT | O_RDWR, 0o600);
            assert!(fd >= 0);
            assert_eq!(
                os_open(fpath_c.as_c_str(), O_CREAT | O_EXCL, 0o600),
                if cfg!(windows) { -4075 } else { -17 }
            );

            let mut payload = Vec::with_capacity(4096);
            for _ in 0..16 {
                for b in 0..=255u8 {
                    payload.push(b);
                }
            }
            assert_eq!(os_write(fd, &[], false), 0);
            assert_eq!(os_write(fd, &payload, false), payload.len() as isize);
            assert_eq!(os_fchown(fd, uv_uid_t::MAX, uv_gid_t::MAX), 0);

            let mut fi_fd = FileInfo::new();
            assert!(!os_fileinfo_fd(-1, &mut fi_fd));
            assert!(os_fileinfo_fd(fd, &mut fi_fd));
            assert_eq!(os_fileinfo_size(&fi_fd), payload.len() as u64);
            assert_eq!(os_close(fd), 0);

            assert!(os_file_is_readable(fpath_c.as_c_str()));
            assert_eq!(os_file_is_writable(fpath_c.as_c_str()), 1);

            let rfd = os_open(fpath_c.as_c_str(), O_RDONLY, 0);
            assert!(rfd >= 0);
            let mut eof = true;
            assert_eq!(os_read(rfd, &mut eof, &mut [], false), 0);
            assert!(!eof);

            let mut rbuf = vec![0u8; payload.len()];
            assert_eq!(
                os_read(rfd, &mut eof, &mut rbuf, false),
                payload.len() as isize
            );
            assert!(!eof);
            assert_eq!(rbuf, payload);
            assert_eq!(os_read(rfd, &mut eof, &mut rbuf[..16], false), 0);
            assert!(eof);
            assert_eq!(os_close(rfd), 0);

            // os_fileinfo & os_fileid
            let mut fi = FileInfo::new();
            assert!(!os_fileinfo(c"", &mut fi));
            assert!(!os_fileinfo(c"/non-existent-xyz", &mut fi));
            assert!(os_fileinfo(fpath_c.as_c_str(), &mut fi));
            assert!(os_fileinfo_link(fpath_c.as_c_str(), &mut fi));
            assert_eq!(os_fileinfo_size(&fi), payload.len() as u64);
            assert!(os_fileinfo_blocksize(&fi) > 0);

            assert_eq!(os_fileid(c"/non-existent-xyz"), None);
            let fid = os_fileid(fpath_c.as_c_str());
            assert!(fid.is_some());
            assert_eq!(os_fileid(fpath_c.as_c_str()), fid);

            // os_rename & os_remove
            let renamed = format!("{base}/renamed.dat");
            let renamed_c = CString::new(renamed.clone()).unwrap();
            assert!(os_rename(fpath_c.as_c_str(), renamed_c.as_c_str()));
            assert!(!os_path_exists(fpath_c.as_c_str()));
            assert!(os_path_exists(renamed_c.as_c_str()));
            assert!(!os_rename(fpath_c.as_c_str(), renamed_c.as_c_str()));

            // os_mkdir_recurse & os_rmdir
            let mut failed_dir: Option<CString> = None;
            let mut created_dir: Option<CString> = None;
            let nested = CString::new(format!("{base}/nested/1/2///")).unwrap();
            assert_eq!(
                os_mkdir_recurse(
                    nested.as_c_str(),
                    0o700,
                    &mut failed_dir,
                    Some(&mut created_dir)
                ),
                0
            );
            assert!(failed_dir.is_none());
            assert!(created_dir.is_some());

            // Cannot mkdir over an existing file
            let conflict = CString::new(format!("{renamed}/sub")).unwrap();
            assert_ne!(
                os_mkdir_recurse(conflict.as_c_str(), 0o700, &mut failed_dir, None),
                0
            );
            assert!(failed_dir.is_some());

            assert_eq!(os_remove(renamed_c.as_c_str()), 0);
            assert_ne!(os_remove(renamed_c.as_c_str()), 0);

            let d2 = CString::new(format!("{base}/nested/1/2")).unwrap();
            let d1 = CString::new(format!("{base}/nested/1")).unwrap();
            let d0 = CString::new(format!("{base}/nested")).unwrap();
            assert_eq!(os_rmdir(d2.as_c_str()), 0);
            assert_eq!(os_rmdir(d1.as_c_str()), 0);
            assert_eq!(os_rmdir(d0.as_c_str()), 0);
            assert_eq!(os_rmdir(base_c.as_c_str()), 0);
            assert_ne!(os_rmdir(base_c.as_c_str()), 0);
        }
    }
}
