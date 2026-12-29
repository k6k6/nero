//! Windows PTY process spawning (`src/nvim/os/pty_proc_win.c`).

#[cfg(windows)]
use crate::eval::typval::{TvDict, tv_dict_to_env};
#[cfg(windows)]
use crate::event::r#loop::{
    Loop, ThreadEvent, ThreadSender, uv_req_size, uv_run, uv_translate_sys_error,
};
#[cfg(windows)]
use crate::log::logmsg;
#[cfg(windows)]
use crate::mbyte::utf8_to_utf16;
#[cfg(windows)]
use crate::os::env::os_shell_is_cmdexe;
#[cfg(windows)]
use crate::os::fs::os_can_exe;
#[cfg(windows)]
use std::ffi::{CStr, c_void};
#[cfg(windows)]
use std::ptr;

#[cfg(windows)]
use crate::event::proc::PtyProc;
#[cfg(windows)]
use crate::event::stream::{Stream, uv_stream_t};
#[cfg(windows)]
use crate::os::pty_conpty_win::{Conpty, os_conpty_init, os_conpty_spawn, os_has_conpty_working};

#[cfg(any(test, windows))]
/// Emulate quote_cmd_arg of libuv and quotes command line argument.
pub(crate) fn quote_cmd_arg(dest: &mut Vec<u8>, src_bytes: &[u8]) {
    if src_bytes.is_empty() {
        dest.extend_from_slice(b"\"\"");
        return;
    }

    if !src_bytes
        .iter()
        .any(|&b| b == b' ' || b == b'\t' || b == b'"')
    {
        dest.extend_from_slice(src_bytes);
        return;
    }

    if !src_bytes.iter().any(|&b| b == b'"' || b == b'\\') {
        dest.push(b'"');
        dest.extend_from_slice(src_bytes);
        dest.push(b'"');
        return;
    }

    let start = dest.len();
    let mut quote_hit = true;
    dest.push(b'"');
    for &ch in src_bytes.iter().rev() {
        dest.push(ch);
        if quote_hit && ch == b'\\' {
            dest.push(b'\\');
        } else if ch == b'"' {
            quote_hit = true;
            dest.push(b'\\');
        } else {
            quote_hit = false;
        }
    }
    dest.push(b'"');
    dest[start..].reverse();
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use crate::event::r#loop::{uv_connect_t, uv_pipe_connect, uv_thread_t};
    use crate::os::os_win_console::{
        BOOL, CloseHandle, DWORD, GetLastError, GetProcessId, HANDLE, TerminateProcess,
    };

    type BOOLEAN = u8;
    use crate::event::r#loop::{uv_thread_create, uv_thread_detach};
    type WaitOrTimerCallback =
        Option<unsafe extern "system" fn(lp_parameter: *mut c_void, timer_or_wait_fired: BOOLEAN)>;

    pub struct FinishContext {
        sender: ThreadSender,
        channel: u64,
    }

    fn into_thread_context<T: Send + Sync>(value: T) -> *mut T {
        Box::into_raw(Box::new(value))
    }

    use crate::event::r#loop::{UV_REQ, UV_RUN_ONCE};
    use crate::log::LOGLVL_ERR;
    use crate::os::fs::UV_ENOENT;

    const UV_CONNECT: i32 = 2;
    const UV_ENOSYS: i32 = -4054;

    const WAIT_TIMEOUT: DWORD = 258;
    const INFINITE: DWORD = 0xFFFF_FFFF;
    const WT_EXECUTEDEFAULT: DWORD = 0x0000_0000;
    const WT_EXECUTEONLYONCE: DWORD = 0x0000_0008;

    unsafe extern "system" {
        fn WaitForSingleObject(hHandle: HANDLE, dwMilliseconds: DWORD) -> DWORD;
        fn RegisterWaitForSingleObject(
            phNewWaitObject: *mut HANDLE,
            hObject: HANDLE,
            Callback: WaitOrTimerCallback,
            Context: *mut c_void,
            dwMilliseconds: DWORD,
            dwFlags: DWORD,
        ) -> BOOL;
        fn UnregisterWaitEx(WaitHandle: HANDLE, CompletionEvent: HANDLE) -> BOOL;
        fn GetExitCodeProcess(hProcess: HANDLE, lpExitCode: &mut DWORD) -> BOOL;
    }

    #[inline]
    fn connect_req_has_handle(req: &[u64]) -> bool {
        unsafe {
            !ptr::read_volatile(
                req.as_ptr()
                    .cast::<u8>()
                    .wrapping_add(uv_req_size(UV_REQ) + size_of::<*mut c_void>())
                    .cast::<*mut uv_stream_t>(),
            )
            .is_null()
        }
    }

    unsafe extern "C" fn os_conpty_free_thread(arg: *mut c_void) {
        unsafe {
            if !arg.is_null() {
                drop(Box::from_raw(arg.cast::<Conpty>()));
            }
        }
    }

    unsafe extern "system" fn pty_proc_terminate_cb(context: *mut c_void, _unused: BOOLEAN) {
        let context = unsafe { &*context.cast::<FinishContext>() };
        context.sender.send(ThreadEvent::PtyFinish(context.channel));
    }

    pub(crate) fn pty_proc_close_console(stream: &Stream) {
        unsafe {
            let ptyproc = stream.internal_data.get().as_proc();
            let Some(conpty) = ptyproc.take_conpty() else {
                return;
            };
            if ptyproc.out.num_bytes.get() == 0 {
                TerminateProcess(ptyproc.proc_handle.get(), 0);
            }
            let mut tid: uv_thread_t = 0;
            uv_thread_create(
                &raw mut tid,
                Some(os_conpty_free_thread),
                Box::into_raw(conpty).cast(),
            );
            while !ptyproc.out.did_eof.get()
                && WaitForSingleObject(tid as HANDLE, 0) == WAIT_TIMEOUT
            {
                uv_run(crate::event::r#loop::main_loop().uv_ptr(), UV_RUN_ONCE);
            }
            uv_thread_detach(&raw mut tid);
        }
    }

    /// @returns zero on success, or negative error code.
    pub fn pty_proc_spawn(ptyproc: &PtyProc) -> i32 {
        unsafe {
            let proc_ = ptyproc;
            let hdr = proc_;
            let ptail = proc_;
            let s_in = &proc_.r#in;
            let r_out = &proc_.out;
            let r_err = &proc_.err;
            let argv = hdr.argv.get();
            let proc_cwd = hdr.cwd.get();
            let proc_env = hdr.env.get();
            let mut status: i32;
            let mut conpty_object: Option<Box<Conpty>> = None;
            let mut in_name: Option<std::ffi::CString> = None;
            let mut out_name: Option<std::ffi::CString> = None;
            let mut proc_handle: HANDLE = ptr::null_mut();
            let mut in_req_buf: Option<Vec<u64>> = None;
            let mut out_req_buf: Option<Vec<u64>> = None;
            let mut file: Vec<u16> = Vec::new();
            let mut cmd_line: Vec<u16> = Vec::new();
            let mut cwd: Vec<u16> = Vec::new();
            let mut env: Vec<u16> = Vec::new();
            let mut emsg: Option<&CStr> = None;

            debug_assert!(r_err.s.closed.get());

            'cleanup: {
                if !os_has_conpty_working() {
                    status = UV_ENOSYS;
                    break 'cleanup;
                }
                conpty_object = os_conpty_init(
                    &mut in_name,
                    &mut out_name,
                    ptail.width.get(),
                    ptail.height.get(),
                );
                if conpty_object.is_none() {
                    status = UV_ENOSYS;
                    break 'cleanup;
                }

                if !s_in.closed.get() {
                    let mut buf = vec![0u64; uv_req_size(UV_CONNECT).div_ceil(8)];
                    let in_req = buf.as_mut_ptr().cast();
                    in_req_buf = Some(buf);
                    uv_pipe_connect(
                        in_req,
                        s_in.uv.as_ptr(),
                        in_name.as_ref().unwrap().as_ptr(),
                        Some(pty_proc_connect_cb),
                    );
                }

                if !r_out.s.closed.get() {
                    let mut buf = vec![0u64; uv_req_size(UV_CONNECT).div_ceil(8)];
                    let out_req = buf.as_mut_ptr().cast();
                    out_req_buf = Some(buf);
                    uv_pipe_connect(
                        out_req,
                        r_out.s.uv.as_ptr(),
                        out_name.as_ref().unwrap().as_ptr(),
                        Some(pty_proc_connect_cb),
                    );
                }

                if let Some(ref hdr_cwd) = proc_cwd {
                    status = utf8_to_utf16(hdr_cwd.to_bytes(), -1, &mut cwd);
                    if status != 0 {
                        emsg = Some(c"utf8_to_utf16(proc->cwd) failed");
                        break 'cleanup;
                    }
                }

                let arg0 = &argv[0];
                let is_cmdexe = os_shell_is_cmdexe(arg0);
                if is_cmdexe {
                    let mut path: Option<std::ffi::CString> = None;
                    if !os_can_exe(arg0, Some(&mut path), true) {
                        status = UV_ENOENT;
                        emsg = Some(c"executable not found");
                        break 'cleanup;
                    }
                    status =
                        utf8_to_utf16(path.as_ref().map_or(&[], |s| s.to_bytes()), -1, &mut file);
                    if status != 0 {
                        emsg = Some(c"utf8_to_utf16(proc->argv[0]) failed");
                        break 'cleanup;
                    }
                }
                status = build_cmd_line(&argv, &mut cmd_line, is_cmdexe);
                if status != 0 {
                    emsg = Some(c"build_cmd_line failed");
                    break 'cleanup;
                }

                if !proc_env.is_null() {
                    status = build_env_block(proc_env.opt(), &mut env);
                }

                if status != 0 {
                    emsg = Some(c"build_env_block failed");
                    break 'cleanup;
                }

                if !os_conpty_spawn(
                    conpty_object.as_deref_mut().unwrap(),
                    &mut proc_handle,
                    (!file.is_empty()).then_some(file.as_slice()),
                    &mut cmd_line,
                    (!cwd.is_empty()).then_some(cwd.as_slice()),
                    (!env.is_empty()).then_some(env.as_mut_slice()),
                ) {
                    emsg = Some(c"os_conpty_spawn failed");
                    status = GetLastError() as i32;
                    break 'cleanup;
                }
                hdr.pid.set(GetProcessId(proc_handle) as i32);

                while in_req_buf.as_deref().is_some_and(connect_req_has_handle)
                    || out_req_buf.as_deref().is_some_and(connect_req_has_handle)
                {
                    uv_run(crate::event::r#loop::main_loop().uv_ptr(), UV_RUN_ONCE);
                }

                r_out.s.close_console.set(true);
                ptail.set_conpty(conpty_object.take());
                ptail.proc_handle.set(proc_handle);
                proc_handle = ptr::null_mut();

                // Publish completion only after initialization and pipe polling.
                let context = into_thread_context(FinishContext {
                    sender: crate::event::r#loop::main_loop().thread_sender(),
                    channel: ptyproc.chan_id.get(),
                });
                ptyproc.finish_context.set(context);
                if RegisterWaitForSingleObject(
                    ptail.finish_wait.as_ptr(),
                    ptail.proc_handle.get(),
                    Some(pty_proc_terminate_cb),
                    context.cast(),
                    INFINITE,
                    WT_EXECUTEDEFAULT | WT_EXECUTEONLYONCE,
                ) == 0
                {
                    std::process::abort();
                }
            }

            if status != 0 {
                logmsg!(
                    LOGLVL_ERR,
                    None,
                    Some(c"pty_proc_spawn"),
                    line!() as i32,
                    true,
                    c"pty_proc_spawn(%s): %s: error code: %d",
                    &argv[0],
                    emsg,
                    status,
                );
                status = uv_translate_sys_error(status);
            }
            drop(conpty_object);
            drop(in_name);
            drop(out_name);
            if !proc_handle.is_null() {
                CloseHandle(proc_handle);
            }
            drop(in_req_buf);
            drop(out_req_buf);
            status
        }
    }

    pub fn pty_proc_tty_name(_ptyproc: &PtyProc) -> Option<std::ffi::CString> {
        Some(c"?".to_owned())
    }

    pub fn pty_proc_resize_with_cell_px(
        ptyproc: &PtyProc,
        width: u16,
        height: u16,
        cell_width_px: u32,
        cell_height_px: u32,
    ) {
        ptyproc.cell_width_px.set(cell_width_px);
        ptyproc.cell_height_px.set(cell_height_px);
        ptyproc.resize_conpty(width, height);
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

    pub fn pty_proc_resume(_ptyproc: &PtyProc) {}

    pub fn pty_proc_flush_master(_ptyproc: &PtyProc) {}

    pub fn pty_proc_close(ptyproc: &PtyProc) {
        pty_proc_close_master(ptyproc);

        let wait = ptyproc.finish_wait.replace(ptr::null_mut());
        if !wait.is_null() {
            // Wait for the worker callback before releasing its notification context.
            assert_ne!(unsafe { UnregisterWaitEx(wait, (-1isize) as HANDLE) }, 0);
        }
        let context = ptyproc.finish_context.replace(ptr::null_mut());
        if !context.is_null() {
            drop(unsafe { Box::from_raw(context) });
        }
        if !ptyproc.proc_handle.get().is_null() {
            unsafe { CloseHandle(ptyproc.proc_handle.get()) };
            ptyproc.proc_handle.set(ptr::null_mut());
        }

        if ptyproc.is_spawned() {
            crate::event::proc::proc_decref(ptyproc);
        }
    }

    pub fn pty_proc_close_master(_ptyproc: &PtyProc) {}

    pub fn pty_proc_teardown(_loop_: &Loop) {}

    unsafe extern "C" fn pty_proc_connect_cb(req: *mut uv_connect_t, status: i32) {
        unsafe {
            debug_assert_eq!(status, 0);
            ptr::write_volatile(
                req.cast::<u8>()
                    .wrapping_add(uv_req_size(UV_REQ) + size_of::<*mut c_void>())
                    .cast::<*mut uv_stream_t>(),
                ptr::null_mut(),
            );
        }
    }

    pub fn pty_proc_finish(ptyproc: &PtyProc) {
        if ptyproc.closed.get() || ptyproc.proc_handle.get().is_null() {
            return;
        }
        unsafe {
            let proc_ = ptyproc;
            let hdr = proc_;
            let ptail = proc_;

            let mut exit_code: DWORD = 0;
            GetExitCodeProcess(ptail.proc_handle.get(), &mut exit_code);
            hdr.status.set(if hdr.exit_signal.get() != 0 {
                128 + i32::from(hdr.exit_signal.get())
            } else {
                exit_code as i32
            });

            crate::event::proc::on_proc_exit(proc_);
        }
    }

    fn build_cmd_line(argv: &[std::ffi::CString], cmd_line: &mut Vec<u16>, is_cmdexe: bool) -> i32 {
        let mut utf8_cmd_line: Vec<u8> = Vec::new();

        for (argc, arg_cstr) in argv.iter().enumerate() {
            if argc > 0 {
                utf8_cmd_line.push(b' ');
            }
            if is_cmdexe {
                let src = if argc == 0 {
                    b"cmd.exe" as &[u8]
                } else {
                    arg_cstr.as_bytes()
                };
                utf8_cmd_line.extend_from_slice(src);
            } else {
                quote_cmd_arg(&mut utf8_cmd_line, arg_cstr.as_bytes());
            }
        }
        utf8_cmd_line.push(0);

        utf8_to_utf16(crate::memory::bytes_until_nul(&utf8_cmd_line), -1, cmd_line)
    }

    fn build_env_block(denv: Option<&TvDict>, env_block: &mut Vec<u16>) -> i32 {
        env_block.clear();
        let mut rc: i32 = 0;
        let env = tv_dict_to_env(denv);
        let mut str_utf16: Vec<u16> = Vec::new();

        for entry in &env {
            rc = utf8_to_utf16(entry.to_bytes(), -1, &mut str_utf16);
            if rc != 0 {
                env_block.clear();
                break;
            }
            let len = str_utf16
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(str_utf16.len())
                + 1;
            env_block.extend_from_slice(&str_utf16[..len]);
        }
        if rc == 0 {
            env_block.push(0);
        }

        rc
    }
}

#[cfg(windows)]
pub use win_impl::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quote_cmd_arg_matches_expected_windows_escaping() {
        let cases = [
            ("", "\"\""),
            ("plain", "plain"),
            ("hello world", "\"hello world\""),
            ("hello\"world", "\"hello\\\"world\""),
            ("hello\"\"world", "\"hello\\\"\\\"world\""),
            ("hello\\world", "hello\\world"),
            ("hello\\\\world", "hello\\\\world"),
            ("hello\\\"world", "\"hello\\\\\\\"world\""),
            ("hello\\\\\"world", "\"hello\\\\\\\\\\\"world\""),
            ("hello world\\", "\"hello world\\\\\""),
        ];
        for (input, expected) in cases {
            let mut out = Vec::new();
            quote_cmd_arg(&mut out, input.as_bytes());
            let got = std::str::from_utf8(&out).unwrap();
            assert_eq!(got, expected, "failed for input {input:?}");
        }
    }
}
