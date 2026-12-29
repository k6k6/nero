//! Unix PTY process spawning (`src/nvim/os/pty_proc_unix.c`).

#[cfg(unix)]
use crate::eval::typval::tv_dict_to_env;
#[cfg(unix)]
use crate::event::libuv_proc::proc_get_exepath;
#[cfg(unix)]
use crate::event::r#loop::{uv_disable_stdio_inheritance, uv_strerror};
#[cfg(unix)]
use crate::log::logmsg;
#[cfg(unix)]
use crate::os::fs::{os_errno, os_set_cloexec};
#[cfg(unix)]
use crate::strings::strerror;
#[cfg(any(unix, test))]
#[cfg(unix)]
use std::ffi::{c_ulong, c_ushort};
#[cfg(unix)]
use std::ptr;

#[cfg(unix)]
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct winsize {
    pub ws_row: c_ushort,
    pub ws_col: c_ushort,
    pub ws_xpixel: c_ushort,
    pub ws_ypixel: c_ushort,
}

#[cfg(any(unix, test))]
#[inline]
pub const fn wifstopped(stat: i32) -> bool {
    (stat & 0xff) == 0x7f
}

#[cfg(any(unix, test))]
#[inline]
pub const fn wifcontinued(stat: i32) -> bool {
    stat == 0xffff
}

#[cfg(any(unix, test))]
#[inline]
pub const fn wifexited(stat: i32) -> bool {
    (stat & 0x7f) == 0
}

#[cfg(any(unix, test))]
#[inline]
pub const fn wexitstatus(stat: i32) -> i32 {
    (stat >> 8) & 0xff
}

#[cfg(any(unix, test))]
#[inline]
pub const fn wifsignaled(stat: i32) -> bool {
    (((stat & 0x7f) + 1) as i8 >> 1) > 0
}

#[cfg(any(unix, test))]
#[inline]
pub const fn wtermsig(stat: i32) -> i32 {
    stat & 0x7f
}

#[cfg(unix)]
mod unix_impl {
    use super::*;
    use crate::event::r#loop::{Loop, loop_children_watcher, uv_signal_t};
    use crate::event::proc::PtyProc;
    use crate::event::stream::uv_pipe_t;

    #[cfg(target_os = "linux")]
    #[allow(non_camel_case_types)]
    type tcflag_t = u32;
    #[cfg(not(target_os = "linux"))]
    #[allow(non_camel_case_types)]
    type tcflag_t = c_ulong;

    #[cfg(target_os = "linux")]
    #[allow(non_camel_case_types)]
    type speed_t = u32;
    #[cfg(not(target_os = "linux"))]
    #[allow(non_camel_case_types)]
    type speed_t = c_ulong;

    use crate::fileio::EINTR;
    use crate::log::LOGLVL_ERR;
    use crate::os::signal::{SIGHUP, SIGINT, SIGKILL, SIGQUIT, SIGTERM};

    const SIGALRM: i32 = 14;
    #[cfg(target_os = "linux")]
    const SIGCHLD: i32 = 17;
    #[cfg(not(target_os = "linux"))]
    const SIGCHLD: i32 = 20;
    #[cfg(target_os = "linux")]
    const SIGCONT: i32 = 18;
    #[cfg(not(target_os = "linux"))]
    const SIGCONT: i32 = 19;

    const SIG_DFL: usize = 0;

    const F_GETFL: i32 = 3;
    const F_SETFL: i32 = 4;
    #[cfg(target_os = "linux")]
    const O_NONBLOCK: i32 = 0o4000;
    #[cfg(not(target_os = "linux"))]
    const O_NONBLOCK: i32 = 0x0004;

    #[cfg(target_os = "linux")]
    const POLLIN: i16 = 1;

    const WNOHANG: i32 = 1;
    const WUNTRACED: i32 = 2;
    #[cfg(target_os = "linux")]
    const WCONTINUED: i32 = 8;
    #[cfg(not(target_os = "linux"))]
    const WCONTINUED: i32 = 0x10;

    #[cfg(target_os = "linux")]
    const TIOCGWINSZ: c_ulong = 0x5413;
    #[cfg(not(target_os = "linux"))]
    const TIOCGWINSZ: c_ulong = 0x4008_7468;
    #[cfg(target_os = "linux")]
    const TIOCSWINSZ: c_ulong = 0x5414;
    #[cfg(not(target_os = "linux"))]
    const TIOCSWINSZ: c_ulong = 0x8008_7467;

    fn winsize_with_cell_px(
        width: u16,
        height: u16,
        cell_width_px: u32,
        cell_height_px: u32,
    ) -> winsize {
        let ws_xpixel = if cell_width_px > 0 {
            u32::from(width)
                .saturating_mul(cell_width_px)
                .min(u32::from(u16::MAX)) as c_ushort
        } else {
            0
        };
        let ws_ypixel = if cell_height_px > 0 {
            u32::from(height)
                .saturating_mul(cell_height_px)
                .min(u32::from(u16::MAX)) as c_ushort
        } else {
            0
        };
        winsize {
            ws_row: height,
            ws_col: width,
            ws_xpixel,
            ws_ypixel,
        }
    }

    pub fn tty_get_winsize_px(fd: i32) -> Option<(u16, u16, u16, u16)> {
        let mut ws = winsize::default();
        let ret = unsafe { ioctl(fd, TIOCGWINSZ, &raw mut ws) };
        (ret == 0 && ws.ws_col > 0 && ws.ws_row > 0).then_some((
            ws.ws_col,
            ws.ws_row,
            ws.ws_xpixel,
            ws.ws_ypixel,
        ))
    }

    #[cfg(target_os = "linux")]
    mod termios_consts {
        use super::tcflag_t;
        pub const NCCS: usize = 32;
        pub const ICRNL: tcflag_t = 0o000400;
        pub const IXON: tcflag_t = 0o002000;
        pub const IUTF8: tcflag_t = 0o040000;
        pub const OPOST: tcflag_t = 0o000001;
        pub const ONLCR: tcflag_t = 0o000004;
        pub const CS8: tcflag_t = 0o000060;
        pub const CREAD: tcflag_t = 0o000200;
        pub const ISIG: tcflag_t = 0o000001;
        pub const ICANON: tcflag_t = 0o000002;
        pub const ECHO: tcflag_t = 0o000010;
        pub const ECHOE: tcflag_t = 0o000020;
        pub const ECHOK: tcflag_t = 0o000040;
        pub const ECHOCTL: tcflag_t = 0o001000;
        pub const ECHOKE: tcflag_t = 0o004000;
        pub const IEXTEN: tcflag_t = 0o100000;

        pub const VINTR: usize = 0;
        pub const VQUIT: usize = 1;
        pub const VERASE: usize = 2;
        pub const VKILL: usize = 3;
        pub const VEOF: usize = 4;
        pub const VTIME: usize = 5;
        pub const VMIN: usize = 6;
        pub const VSTART: usize = 8;
        pub const VSTOP: usize = 9;
        pub const VSUSP: usize = 10;
        pub const VEOL: usize = 11;
        pub const VREPRINT: usize = 12;
        pub const VWERASE: usize = 14;
        pub const VLNEXT: usize = 15;
        pub const VEOL2: usize = 16;
        pub const POSIX_VDISABLE: u8 = 0;
    }

    #[cfg(not(target_os = "linux"))]
    mod termios_consts {
        use super::tcflag_t;
        pub const NCCS: usize = 20;
        pub const ICRNL: tcflag_t = 0x0000_0100;
        pub const IXON: tcflag_t = 0x0000_0200;
        pub const IUTF8: tcflag_t = 0x0000_4000;
        pub const OPOST: tcflag_t = 0x0000_0001;
        pub const ONLCR: tcflag_t = 0x0000_0002;
        pub const CS8: tcflag_t = 0x0000_0300;
        pub const CREAD: tcflag_t = 0x0000_0800;
        pub const ISIG: tcflag_t = 0x0000_0080;
        pub const ICANON: tcflag_t = 0x0000_0100;
        pub const ECHO: tcflag_t = 0x0000_0008;
        pub const ECHOE: tcflag_t = 0x0000_0002;
        pub const ECHOK: tcflag_t = 0x0000_0004;
        pub const ECHOCTL: tcflag_t = 0x0000_0040;
        pub const ECHOKE: tcflag_t = 0x0000_0001;
        pub const IEXTEN: tcflag_t = 0x0000_0400;

        pub const VEOF: usize = 0;
        pub const VEOL: usize = 1;
        pub const VEOL2: usize = 2;
        pub const VERASE: usize = 3;
        pub const VWERASE: usize = 4;
        pub const VKILL: usize = 5;
        pub const VREPRINT: usize = 6;
        pub const VINTR: usize = 8;
        pub const VQUIT: usize = 9;
        pub const VSUSP: usize = 10;
        pub const VSTART: usize = 12;
        pub const VSTOP: usize = 13;
        pub const VLNEXT: usize = 14;
        pub const VMIN: usize = 16;
        pub const VTIME: usize = 17;
        pub const POSIX_VDISABLE: u8 = 0xff;
    }

    pub use termios_consts::*;

    #[repr(C)]
    pub struct termios {
        pub c_iflag: tcflag_t,
        pub c_oflag: tcflag_t,
        pub c_cflag: tcflag_t,
        pub c_lflag: tcflag_t,
        #[cfg(target_os = "linux")]
        pub c_line: u8,
        pub c_cc: [u8; NCCS],
        pub c_ispeed: speed_t,
        pub c_ospeed: speed_t,
    }

    impl termios {
        const ZERO: Self = Self {
            c_iflag: 0,
            c_oflag: 0,
            c_cflag: 0,
            c_lflag: 0,
            #[cfg(target_os = "linux")]
            c_line: 0,
            c_cc: [0; NCCS],
            c_ispeed: 0,
            c_ospeed: 0,
        };

        pub const fn new() -> Self {
            Self::ZERO
        }
    }

    impl Default for termios {
        fn default() -> Self {
            Self::ZERO
        }
    }

    #[cfg(target_os = "linux")]
    #[repr(C)]
    struct pollfd {
        fd: i32,
        events: i16,
        revents: i16,
    }

    static TERMIOS_DEFAULT: std::sync::OnceLock<termios> = std::sync::OnceLock::new();

    use crate::event::r#loop::{uv_chdir, uv_pipe_open, uv_signal_start, uv_signal_stop};
    use crate::fileio::{close, dup, fcntl, kill};
    use crate::os::env::os_environ_ptr;
    use crate::os::signal::signal;

    unsafe extern "C" {
        fn forkpty(
            amaster: *mut i32,
            name: *mut u8,
            termp: *const termios,
            winp: *const winsize,
        ) -> i32;
        fn ptsname(fd: i32) -> *mut u8;
        fn cfsetispeed(termios_p: *mut termios, speed: speed_t) -> i32;
        fn cfsetospeed(termios_p: *mut termios, speed: speed_t) -> i32;
        pub fn tcgetattr(fd: i32, termios_p: *mut termios) -> i32;
        fn ioctl(fd: i32, request: c_ulong, ...) -> i32;
        fn killpg(pgrp: i32, sig: i32) -> i32;
        fn waitpid(pid: i32, wstatus: *mut i32, options: i32) -> i32;
        fn setsid() -> i32;
        fn execvp(file: *const u8, argv: *const *mut u8) -> i32;
        fn _exit(status: i32) -> !;
        #[cfg(target_os = "linux")]
        fn poll(fds: *mut pollfd, nfds: c_ulong, timeout: i32) -> i32;
    }

    /// @returns zero on success, or negative error code
    pub fn pty_proc_spawn(ptyproc: &PtyProc) -> i32 {
        unsafe {
            let termios_default = TERMIOS_DEFAULT.get_or_init(|| {
                let mut t = termios::ZERO;
                init_termios(&mut t);
                t
            });

            let proc_ = ptyproc;
            let hdr = proc_;
            let ptail = proc_;
            let s_in = &proc_.r#in;
            let r_out = &proc_.out;
            let r_err = &proc_.err;
            debug_assert!(r_err.s.closed.get());
            uv_signal_start(
                loop_children_watcher(crate::event::r#loop::main_loop()),
                Some(chld_handler),
                SIGCHLD,
            );
            let size = winsize_with_cell_px(
                ptail.width.get(),
                ptail.height.get(),
                ptail.cell_width_px.get(),
                ptail.cell_height_px.get(),
            );
            ptail.winsize.set(size);
            uv_disable_stdio_inheritance();
            let prog = proc_get_exepath(proc_);
            let env = hdr.env.get();
            let argv = hdr.argv.get();
            let cwd = hdr.cwd.get();
            debug_assert!(!env.is_null());
            let new_env = tv_dict_to_env(env.opt());
            let mut new_env_ptrs: Vec<*mut u8> = new_env
                .iter()
                .map(|s| s.as_ptr().cast_mut().cast())
                .chain(std::iter::once(ptr::null_mut()))
                .collect();
            let argv_ptrs: Vec<*mut u8> = argv
                .iter()
                .map(|s| s.as_ptr().cast_mut().cast())
                .chain(std::iter::once(ptr::null_mut()))
                .collect();
            let mut master: i32 = -1;
            let pid = forkpty(
                &raw mut master,
                ptr::null_mut(),
                &raw const *termios_default,
                &raw const size,
            );

            if pid < 0 {
                let err = os_errno();
                let status = -err;
                logmsg!(
                    LOGLVL_ERR,
                    None,
                    Some(c"pty_proc_spawn"),
                    line!() as i32,
                    true,
                    c"forkpty failed: %s",
                    strerror(err),
                );
                return status;
            } else if pid == 0 {
                setsid();

                signal(SIGCHLD, SIG_DFL);
                signal(SIGHUP, SIG_DFL);
                signal(SIGINT, SIG_DFL);
                signal(SIGQUIT, SIG_DFL);
                signal(SIGTERM, SIG_DFL);
                signal(SIGALRM, SIG_DFL);

                if let Some(ref cwd) = cwd {
                    let err = uv_chdir(cwd.as_ptr());
                    if err != 0 {
                        logmsg!(
                            LOGLVL_ERR,
                            None,
                            Some(c"init_child"),
                            line!() as i32,
                            true,
                            c"chdir(%s) failed: %s",
                            cwd,
                            uv_strerror(err),
                        );
                        _exit(122);
                    }
                }

                *os_environ_ptr() = new_env_ptrs.as_mut_ptr().cast();
                execvp(prog.as_ptr().cast(), argv_ptrs.as_ptr());
                let err = os_errno();
                logmsg!(
                    LOGLVL_ERR,
                    None,
                    Some(c"init_child"),
                    line!() as i32,
                    true,
                    c"execvp(%s) failed: %s",
                    prog,
                    strerror(err),
                );
                _exit(122);
            }
            drop(new_env_ptrs);
            drop(new_env);
            drop(argv_ptrs);

            let mut status: i32;
            'error: {
                let master_status_flags = fcntl(master, F_GETFL);
                if master_status_flags == -1 {
                    let err = os_errno();
                    status = -err;
                    logmsg!(
                        LOGLVL_ERR,
                        None,
                        Some(c"pty_proc_spawn"),
                        line!() as i32,
                        true,
                        c"Failed to get master descriptor status flags: %s",
                        strerror(err),
                    );
                    break 'error;
                }
                if fcntl(master, F_SETFL, master_status_flags | O_NONBLOCK) == -1 {
                    let err = os_errno();
                    status = -err;
                    logmsg!(
                        LOGLVL_ERR,
                        None,
                        Some(c"pty_proc_spawn"),
                        line!() as i32,
                        true,
                        c"Failed to make master descriptor non-blocking: %s",
                        strerror(err),
                    );
                    break 'error;
                }

                if os_set_cloexec(master) == -1 {
                    status = -os_errno();
                    logmsg!(
                        LOGLVL_ERR,
                        None,
                        Some(c"pty_proc_spawn"),
                        line!() as i32,
                        true,
                        c"Failed to set CLOEXEC on ptmx file descriptor",
                    );
                    break 'error;
                }

                if !s_in.closed.get() {
                    status = set_duplicating_descriptor(master, s_in.uv.as_ptr());
                    if status != 0 {
                        break 'error;
                    }
                }
                if !r_out.s.closed.get() {
                    status = set_duplicating_descriptor(master, r_out.s.uv.as_ptr());
                    if status != 0 {
                        break 'error;
                    }
                }

                ptail.tty_fd.set(master);
                hdr.pid.set(pid);
                return 0;
            }

            close(master);
            kill(pid, SIGKILL);
            waitpid(pid, ptr::null_mut(), 0);
            status
        }
    }

    pub fn pty_proc_tty_name(ptyproc: &PtyProc) -> Option<std::ffi::CString> {
        let p = unsafe { ptsname(ptyproc.tty_fd.get()) };
        (!p.is_null()).then(|| unsafe { std::ffi::CStr::from_ptr(p.cast()).to_owned() })
    }

    pub fn pty_proc_resize_with_cell_px(
        ptyproc: &PtyProc,
        width: u16,
        height: u16,
        cell_width_px: u32,
        cell_height_px: u32,
    ) {
        ptyproc.width.set(width);
        ptyproc.height.set(height);
        ptyproc.cell_width_px.set(cell_width_px);
        ptyproc.cell_height_px.set(cell_height_px);
        let size = winsize_with_cell_px(width, height, cell_width_px, cell_height_px);
        ptyproc.winsize.set(size);
        let tty_fd = ptyproc.tty_fd.get();
        if tty_fd >= 0 {
            unsafe {
                ioctl(tty_fd, TIOCSWINSZ, &raw const size);
            }
        }
    }

    pub fn pty_proc_resize(ptyproc: &PtyProc, width: u16, height: u16) {
        pty_proc_resize_with_cell_px(
            ptyproc,
            width,
            height,
            ptyproc.cell_width_px.get(),
            ptyproc.cell_height_px.get(),
        );
    }

    pub fn pty_proc_resume(ptyproc: &PtyProc) {
        unsafe {
            killpg(ptyproc.pid.get(), SIGCONT);
        }
    }

    pub fn pty_proc_flush_master(ptyproc: &PtyProc) {
        #[cfg(target_os = "linux")]
        unsafe {
            let mut pfd = pollfd {
                fd: ptyproc.tty_fd.get(),
                events: POLLIN,
                revents: 0,
            };
            loop {
                let n = poll(&raw mut pfd, 1, 0);
                if !(n < 0 && os_errno() == EINTR) {
                    break;
                }
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = ptyproc;
    }

    pub fn pty_proc_close(ptyproc: &PtyProc) {
        pty_proc_close_master(ptyproc);
        if ptyproc.is_spawned() {
            crate::event::proc::proc_decref(ptyproc);
        }
    }

    pub fn pty_proc_close_master(ptyproc: &PtyProc) {
        if ptyproc.tty_fd.get() >= 0 {
            close(ptyproc.tty_fd.get());
            ptyproc.tty_fd.set(-1);
        }
    }

    pub fn pty_proc_teardown(loop_: &Loop) {
        unsafe {
            uv_signal_stop(loop_children_watcher(loop_));
        }
    }

    fn init_termios(t: &mut termios) {
        unsafe {
            t.c_iflag = ICRNL | IXON | IUTF8;
            t.c_oflag = OPOST | ONLCR;
            t.c_cflag = CS8 | CREAD;
            t.c_lflag = ISIG | ICANON | IEXTEN | ECHO | ECHOE | ECHOK | ECHOCTL | ECHOKE;

            cfsetispeed(&raw mut *t, 38400);
            cfsetospeed(&raw mut *t, 38400);

            t.c_cc[VINTR] = 0x1f & b'C';
            t.c_cc[VQUIT] = 0x1f & b'\\';
            t.c_cc[VERASE] = 0x7f;
            t.c_cc[VKILL] = 0x1f & b'U';
            t.c_cc[VEOF] = 0x1f & b'D';
            t.c_cc[VEOL] = POSIX_VDISABLE;
            t.c_cc[VEOL2] = POSIX_VDISABLE;
            t.c_cc[VSTART] = 0x1f & b'Q';
            t.c_cc[VSTOP] = 0x1f & b'S';
            t.c_cc[VSUSP] = 0x1f & b'Z';
            t.c_cc[VREPRINT] = 0x1f & b'R';
            t.c_cc[VWERASE] = 0x1f & b'W';
            t.c_cc[VLNEXT] = 0x1f & b'V';
            t.c_cc[VMIN] = 1;
            t.c_cc[VTIME] = 0;
        }
    }

    fn set_duplicating_descriptor(fd: i32, pipe: *mut uv_pipe_t) -> i32 {
        unsafe {
            let fd_dup = dup(fd);
            if fd_dup < 0 {
                let err = os_errno();
                logmsg!(
                    LOGLVL_ERR,
                    None,
                    Some(c"set_duplicating_descriptor"),
                    line!() as i32,
                    true,
                    c"Failed to dup descriptor %d: %s",
                    fd,
                    strerror(err),
                );
                return -err;
            }

            let status: i32;
            'error: {
                if os_set_cloexec(fd_dup) == -1 {
                    status = -os_errno();
                    logmsg!(
                        LOGLVL_ERR,
                        None,
                        Some(c"set_duplicating_descriptor"),
                        line!() as i32,
                        true,
                        c"Failed to set CLOEXEC on duplicate fd",
                    );
                    break 'error;
                }

                status = uv_pipe_open(pipe, fd_dup);
                if status != 0 {
                    logmsg!(
                        LOGLVL_ERR,
                        None,
                        Some(c"set_duplicating_descriptor"),
                        line!() as i32,
                        true,
                        c"Failed to set pipe to descriptor %d: %s",
                        fd_dup,
                        uv_strerror(status),
                    );
                    break 'error;
                }
                return status;
            }

            close(fd_dup);
            status
        }
    }

    unsafe extern "C" fn chld_handler(_handle: *mut uv_signal_t, _signum: i32) {
        unsafe {
            let mut stat: i32 = 0;
            for proc_ in crate::event::r#loop::main_loop().children() {
                let mut pid: i32;
                loop {
                    pid = waitpid(
                        proc_.pid.get(),
                        &raw mut stat,
                        WNOHANG | WUNTRACED | WCONTINUED,
                    );
                    if !(pid < 0 && os_errno() == EINTR) {
                        break;
                    }
                }

                if pid <= 0 {
                    continue;
                }

                if wifstopped(stat) {
                    if proc_.chan_id.get() != 0
                        && let Some(chan) =
                            crate::msgpack_rpc::channel::find_channel_opt(proc_.chan_id.get())
                    {
                        crate::channel::channel_proc_state_cb(&proc_, true, &chan);
                    }
                    continue;
                }
                if wifcontinued(stat) {
                    if proc_.chan_id.get() != 0
                        && let Some(chan) =
                            crate::msgpack_rpc::channel::find_channel_opt(proc_.chan_id.get())
                    {
                        crate::channel::channel_proc_state_cb(&proc_, false, &chan);
                    }
                    continue;
                }

                if wifexited(stat) {
                    proc_.status.set(wexitstatus(stat));
                } else if wifsignaled(stat) {
                    proc_.status.set(128 + wtermsig(stat));
                }
                crate::event::proc::on_proc_exit(&proc_);
            }
        }
    }
}

#[cfg(unix)]
pub use unix_impl::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wait_status_macros_decode_exit_signal_and_stop() {
        // Exited with code 42 -> (42 << 8)
        let exited = 42 << 8;
        assert!(wifexited(exited));
        assert!(!wifsignaled(exited));
        assert!(!wifstopped(exited));
        assert_eq!(wexitstatus(exited), 42);

        // Killed by SIGTERM (15)
        let signaled = 15;
        assert!(!wifexited(signaled));
        assert!(wifsignaled(signaled));
        assert!(!wifstopped(signaled));
        assert_eq!(wtermsig(signaled), 15);

        // Stopped (0x7f | (19 << 8))
        let stopped = 0x7f | (19 << 8);
        assert!(wifstopped(stopped));
        assert!(!wifexited(stopped));
        assert!(!wifsignaled(stopped));

        // Continued (0xffff)
        assert!(wifcontinued(0xffff));
    }
}
