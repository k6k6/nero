#![forbid(unsafe_code)]

//! Log module (`src/nvim/log.c`).
//!
//! How Linux `printk()` handles recursion, buffering, etc.:
//! <https://lwn.net/Articles/780556/>

use crate::eval::vars::{VV_SEND_SERVER, get_vim_var_str};
use crate::event::r#loop::{loop_print_all_handles, uv_strerror};
use crate::fileio::{EOF, fprintf};
use crate::globals::*;
use crate::memory::entered_free_all_mem;
use crate::message::msg_schedule_semsg;
use crate::os::env::{expand_env, os_get_pid, os_getenv_buf, os_setenv};
use crate::os::fs::{CFile, MAXPATHL, os_isdir, os_mkdir_recurse};
use crate::os::stdpaths::{get_xdg_home, stdpaths_user_state_subpath};
use crate::os::time::{Tm, os_gettimeofday_ms, os_localtime, os_strftime};
use crate::path::{concat_fnames_cstr, path_tail};
use crate::strings::strerror;
use std::backtrace::Backtrace;
use std::ffi::{CStr, OsStr, OsString};
use std::fmt::Write as _;
use std::fs::OpenOptions;
use std::io::Write;
use std::panic::PanicHookInfo;
use std::path::{Component, Path, PathBuf};
use std::sync::Once;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

pub const LOGLVL_DBG: i32 = 1;
pub const LOGLVL_INF: i32 = 2;
pub const LOGLVL_WRN: i32 = 3;
pub const LOGLVL_ERR: i32 = 4;

static G_MIN_LOG_LEVEL: AtomicI32 = AtomicI32::new(LOGLVL_WRN);
static DID_LOG_INIT: AtomicBool = AtomicBool::new(false);
static DID_MSG: AtomicBool = AtomicBool::new(false);

std::thread_local! {
    static LOG_RECURSIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

struct LogInnerState {
    log_file_path: [u8; MAXPATHL + 1],
    instance_name: [u8; 32],
}

impl LogInnerState {
    const fn new() -> Self {
        Self {
            log_file_path: [0; MAXPATHL + 1],
            instance_name: [0; 32],
        }
    }
}

static LOG_STATE: std::sync::Mutex<LogInnerState> = std::sync::Mutex::new(LogInnerState::new());

#[inline]
pub(crate) fn min_log_level() -> i32 {
    G_MIN_LOG_LEVEL.load(Ordering::Relaxed)
}

#[inline]
pub(crate) fn set_min_log_level(lvl: i32) {
    G_MIN_LOG_LEVEL.store(lvl, Ordering::Relaxed);
}

pub fn log_get_stdout() -> CFile {
    CFile::stdout()
}

pub fn log_get_stderr() -> CFile {
    CFile::stderr()
}

#[macro_export]
macro_rules! logmsg {
    ($log_level:expr, $context:expr, $func_name:expr, $line_num:expr, $eol:expr, $fmt:expr $(,)?) => {{
        $crate::log::logmsg_str(
            $log_level,
            $context,
            $func_name,
            $line_num,
            $eol,
            $fmt,
        )
    }};
    ($log_level:expr, $context:expr, $func_name:expr, $line_num:expr, $eol:expr, $fmt:expr, $($arg:expr),+ $(,)?) => {{
        let lvl = $log_level;
        if !$crate::log::log_should_log(lvl) {
            false
        } else {
            let fmt_cstr: &::std::ffi::CStr = $fmt;
            let ctx_opt: Option<&::std::ffi::CStr> = $context;
            let fn_opt: Option<&::std::ffi::CStr> = $func_name;
            let mut stack_buf = [0u8; 1024];
            let len = $crate::strings::format_to_buf_fmt(
                &mut stack_buf,
                Some(fmt_cstr),
                &[$($crate::strings::IntoFmtVal::into_fmt_val(&$arg)),+],
            );
            if len >= stack_buf.len() as i32 {
                let cap = (len as usize) + 1;
                let mut heap_buf = vec![0u8; cap];
                $crate::strings::format_to_buf_fmt(
                    &mut heap_buf,
                    Some(fmt_cstr),
                    &[$($crate::strings::IntoFmtVal::into_fmt_val(&$arg)),+],
                );
                let msg_cstr = ::std::ffi::CStr::from_bytes_until_nul(&heap_buf).unwrap_or(c"");
                $crate::log::logmsg_str(
                    lvl,
                    ctx_opt,
                    fn_opt,
                    $line_num,
                    $eol,
                    msg_cstr,
                )
            } else {
                let msg_cstr = ::std::ffi::CStr::from_bytes_until_nul(&stack_buf).unwrap_or(c"");
                $crate::log::logmsg_str(
                    lvl,
                    ctx_opt,
                    fn_opt,
                    $line_num,
                    $eol,
                    msg_cstr,
                )
            }
        }
    }};
}
pub use logmsg;

fn log_try_create(fname: &CStr) -> bool {
    !fname.to_bytes().is_empty() && CFile::open_libc(fname, c"a").is_some()
}

/// Initializes the log file path and sets `$NVIM_LOG_FILE` if empty.
fn log_path_init() {
    let size = MAXPATHL + 1;
    let mut path_buf = [0u8; MAXPATHL + 1];
    expand_env(c"$NVIM_LOG_FILE", &mut path_buf[..size - 1]);
    let path_cstr = CStr::from_bytes_until_nul(&path_buf).unwrap_or(c"");
    let user_set = path_cstr.to_bytes() != b"$NVIM_LOG_FILE";

    if !user_set
        || path_cstr.to_bytes().is_empty()
        || os_isdir(path_cstr)
        || !log_try_create(path_cstr)
    {
        if user_set {
            os_setenv(c"__NVIM_LOG_FILE_WANT", path_cstr, 1);
        }
        let state_home =
            get_xdg_home(crate::os::stdpaths::XDGVarType::XDGStateHome).unwrap_or_default();
        let loghome = concat_fnames_cstr(state_home.as_bytes(), b"logs", true);
        let mut failed_dir: Option<std::ffi::CString> = None;
        let mut log_dir_failure: i32 = 0;
        if !os_isdir(&loghome) {
            log_dir_failure = os_mkdir_recurse(&loghome, 0o700, &mut failed_dir, None);
        }
        drop(loghome);

        let defaultpath = stdpaths_user_state_subpath(c"logs/nvim.log", 0, true);
        let mut len = crate::memory::copy_bytes_to_c_buf(&mut path_buf, defaultpath.as_bytes());
        drop(defaultpath);

        let cur_cstr = CStr::from_bytes_until_nul(&path_buf).unwrap_or(c"");
        if len >= size || !log_try_create(cur_cstr) {
            if !user_set {
                os_setenv(c"__NVIM_LOG_FILE_WANT", cur_cstr, 1);
            }
            len = crate::memory::copy_bytes_to_c_buf(&mut path_buf, b"nvim.log");
        }
        let cur_cstr = CStr::from_bytes_until_nul(&path_buf).unwrap_or(c"");
        if len >= size || !log_try_create(cur_cstr) {
            path_buf[0] = 0;
            LOG_STATE.lock().unwrap().log_file_path = path_buf;
            return;
        }
        os_setenv(c"NVIM_LOG_FILE", cur_cstr, 1);
        LOG_STATE.lock().unwrap().log_file_path = path_buf;
        if log_dir_failure != 0 {
            let err_str = uv_strerror(log_dir_failure);
            let failed_s = match failed_dir {
                None => "(null)",
                Some(ref d) => d.to_str().unwrap_or(""),
            };
            let err_s = err_str.to_str().unwrap_or("");
            let mut msg = Vec::with_capacity(128);
            let _ = write!(
                msg,
                "Failed to create directory {failed_s} for writing logs: {err_s}\0"
            );
            logmsg_str(
                LOGLVL_WRN,
                None,
                Some(c"log_path_init"),
                line!() as i32,
                true,
                CStr::from_bytes_until_nul(&msg).unwrap_or(c""),
            );
        }
    } else {
        LOG_STATE.lock().unwrap().log_file_path = path_buf;
    }
}

pub fn log_init() {
    log_path_init();
    DID_LOG_INIT.store(true, Ordering::Relaxed);
}

pub fn log_should_log(log_level: i32) -> bool {
    if !DID_LOG_INIT.load(Ordering::Relaxed) {
        exc_state()
            .g_stats
            .log_skip
            .set(exc_state().g_stats.log_skip.get() + (1));
        return false;
    }
    log_level >= min_log_level()
}

pub fn logmsg_str(
    log_level: i32,
    context: Option<&CStr>,
    func_name: Option<&CStr>,
    line_num: i32,
    eol: bool,
    msg: &CStr,
) -> bool {
    if !DID_LOG_INIT.load(Ordering::Relaxed) {
        exc_state()
            .g_stats
            .log_skip
            .set(exc_state().g_stats.log_skip.get() + (1));
        return false;
    }
    if log_level < min_log_level() {
        return false;
    }

    if entered_free_all_mem() {
        let stderr = log_get_stderr();
        fprintf!(
            &stderr,
            c"FATAL: error in free_all_mem\n %s %s %d: ",
            context.unwrap_or(c""),
            func_name.unwrap_or(c""),
            line_num,
        );
        fprintf!(&stderr, c"%s", msg);
        if eol {
            fprintf!(&stderr, c"\n");
        }
        std::process::abort();
    }

    if LOG_RECURSIVE.get() {
        if !DID_MSG.swap(true, Ordering::Relaxed) {
            msg_schedule_semsg!(
                c"E5430: %s:%d: recursive log!",
                func_name.or(context).unwrap_or(c""),
                line_num,
            );
        }
        exc_state()
            .g_stats
            .log_skip
            .set(exc_state().g_stats.log_skip.get() + (1));
        return false;
    }
    LOG_RECURSIVE.set(true);
    let mut st = LOG_STATE.lock().unwrap();
    let log_file = open_log_file_inner(&mut st);
    let ret = do_log_to_file_str(
        &mut st, &log_file, log_level, context, func_name, line_num, eol, msg,
    );
    drop(log_file);
    drop(st);
    LOG_RECURSIVE.set(false);
    ret
}

pub fn log_uv_handles(loop_: &mut crate::event::r#loop::uv_loop_t) {
    let mut st = LOG_STATE.lock().unwrap();
    let log_file = open_log_file_inner(&mut st);
    loop_print_all_handles(loop_, &log_file);
    drop(log_file);
}

/// Open the log file for appending.
///
/// @return Log file, or `stderr` on failure
fn open_log_file_inner(st: &mut LogInnerState) -> CFile {
    let path_buf = st.log_file_path;
    let path_cstr = CStr::from_bytes_until_nul(&path_buf).unwrap_or(c"");
    let mut errnum: i32 = 0;
    if !path_cstr.to_bytes().is_empty() {
        if let Some(f) = CFile::open_libc(path_cstr, c"a") {
            return f;
        }
        errnum = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
    }

    let stderr = log_get_stderr();
    let err_s = strerror(errnum).to_str().unwrap_or("");
    let path_s = path_cstr.to_str().unwrap_or("");
    let mut msg = Vec::with_capacity(128);
    let _ = write!(msg, "failed to open $NVIM_LOG_FILE ({err_s}): {path_s}\0");
    do_log_to_file_str(
        st,
        &stderr,
        LOGLVL_ERR,
        None,
        Some(c"open_log_file"),
        line!() as i32,
        true,
        CStr::from_bytes_until_nul(&msg).unwrap_or(c""),
    );
    stderr
}

fn do_log_to_file_str(
    st: &mut LogInnerState,
    log_file: &CFile,
    log_level: i32,
    context: Option<&CStr>,
    func_name: Option<&CStr>,
    line_num: i32,
    eol: bool,
    msg: &CStr,
) -> bool {
    const LOG_LEVELS: [&CStr; 5] = [c"", c"DBG", c"INF", c"WRN", c"ERR"];
    assert!((LOGLVL_DBG..=LOGLVL_ERR).contains(&log_level));

    let mut local_time = Tm { _fields: [0; 16] };
    if os_localtime(&mut local_time).is_none() {
        return false;
    }
    let mut date_time = [0u8; 20];
    if os_strftime(&mut date_time, c"%Y-%m-%dT%H:%M:%S", &local_time) == 0 {
        return false;
    }

    let millis = os_gettimeofday_ms();

    let ui = screen_state().ui_client_channel_id.get() != 0;
    let first_byte = st.instance_name[0];
    let regen = ui || first_byte == 0 || first_byte == b'?';

    if regen {
        let mut parent_buf = [0u8; MAXPATHL];
        let parent = path_tail(
            os_getenv_buf(c"NVIM", &mut parent_buf)
                .unwrap_or(c"")
                .to_bytes(),
        );
        let serv_cow = get_vim_var_str(VV_SEND_SERVER);
        let serv = path_tail(serv_cow.to_bytes());
        let mut formatted = Vec::with_capacity(32);
        if !parent.is_empty() {
            formatted.extend_from_slice(if ui { b"ui/c/" } else { b"c/" });
            formatted.extend_from_slice(parent);
        } else if !serv.is_empty() {
            if ui {
                formatted.extend_from_slice(b"ui/");
            }
            formatted.extend_from_slice(serv);
        } else {
            let pid = os_get_pid();
            let prefix = if ui { "ui" } else { "?" };
            let _ = write!(formatted, "{prefix}.{pid:<5}");
        }
        let copy_len = formatted.len().min(31);
        st.instance_name[..copy_len].copy_from_slice(&formatted[..copy_len]);
        st.instance_name[copy_len] = 0;
    }

    let level_cstr = LOG_LEVELS[log_level as usize];
    let inst_name = st.instance_name;
    let name_cstr = CStr::from_bytes_until_nul(&inst_name).unwrap_or(c"");
    let date_time_cstr = CStr::from_bytes_until_nul(&date_time).unwrap_or(c"");
    let rv = if let Some(func_name) = func_name
        && line_num != -1
    {
        fprintf!(
            log_file,
            c"%s %s.%03d %-10s %s%s:%d: ",
            level_cstr,
            date_time_cstr,
            millis,
            name_cstr,
            context.unwrap_or(c""),
            func_name,
            line_num,
        )
    } else {
        fprintf!(
            log_file,
            c"%s %s.%03d %-10s %s",
            level_cstr,
            date_time_cstr,
            millis,
            name_cstr,
            context.unwrap_or(c"?:"),
        )
    };

    if rv < 0 {
        return false;
    }
    if fprintf!(log_file, c"%s", msg) < 0 {
        return false;
    }
    if eol {
        log_file.putc(b'\n' as i32);
    }
    log_file.flush() != EOF
}

static PANIC_HOOK_INSTALLED: Once = Once::new();

std::thread_local! {
    static IN_PANIC_HOOK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

struct PanicHookGuard;

impl Drop for PanicHookGuard {
    fn drop(&mut self) {
        IN_PANIC_HOOK.set(false);
    }
}

/// Install a process-wide panic hook that appends crash reports (with backtrace)
/// to `panic.log` inside the active log directory before delegating to the
/// previous panic hook.
pub fn install_panic_hook() {
    PANIC_HOOK_INSTALLED.call_once(|| {
        let prev_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let written_path = if IN_PANIC_HOOK.replace(true) {
                None
            } else {
                let _guard = PanicHookGuard;
                let backtrace = Backtrace::force_capture();
                let report = format_panic_report(info, &backtrace);
                let candidates = panic_log_candidates();
                write_panic_report(&report, &candidates)
            };

            prev_hook(info);

            if let Some(path) = written_path {
                let _ = writeln!(
                    std::io::stderr(),
                    "{}: panic log written to {}",
                    crate::branding::EXECUTABLE_NAME,
                    path.display(),
                );
            }
        }));
    });
}

fn bytes_to_pathbuf(bytes: &[u8]) -> Option<PathBuf> {
    if bytes.is_empty() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        Some(PathBuf::from(OsStr::from_bytes(bytes)))
    }
    #[cfg(not(unix))]
    {
        std::str::from_utf8(bytes).ok().map(PathBuf::from)
    }
}

fn is_null_device_path(path: &Path) -> bool {
    let s = path.as_os_str().to_string_lossy();
    #[cfg(target_os = "windows")]
    {
        s.eq_ignore_ascii_case("nul") || s.eq_ignore_ascii_case(r"\\.\nul")
    }
    #[cfg(not(target_os = "windows"))]
    {
        s == "/dev/null"
    }
}

fn panic_log_dir_from_log_file(path: &Path) -> Option<PathBuf> {
    if path.as_os_str().is_empty() || is_null_device_path(path) {
        return None;
    }
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => Some(parent.to_path_buf()),
        Some(_) => Some(PathBuf::from(".")),
        None => None,
    }
}

fn valid_appname_from_env() -> OsString {
    if let Some(val) = std::env::var_os("NVIM_APPNAME")
        && !val.is_empty()
    {
        let p = Path::new(&val);
        if !p.is_absolute() && !p.components().any(|c| matches!(c, Component::ParentDir)) {
            return val;
        }
    }
    OsString::from("nvim")
}

fn default_log_dir_from_env() -> Option<PathBuf> {
    let appname = valid_appname_from_env();

    #[cfg(target_os = "windows")]
    let state_base = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("LOCALAPPDATA")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        })
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .filter(|v| !v.is_empty())
                .map(|home| PathBuf::from(home).join("AppData").join("Local"))
        })?;

    #[cfg(not(target_os = "windows"))]
    let state_base = std::env::var_os("XDG_STATE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|v| !v.is_empty())
                .map(|home| PathBuf::from(home).join(".local").join("state"))
        })?;

    #[cfg(target_os = "windows")]
    let app_dir = {
        let mut s = appname;
        s.push("-data");
        state_base.join(s)
    };
    #[cfg(not(target_os = "windows"))]
    let app_dir = state_base.join(appname);

    Some(app_dir.join("logs"))
}

fn push_unique_path(candidates: &mut Vec<PathBuf>, path: PathBuf) {
    if !candidates.contains(&path) {
        candidates.push(path);
    }
}

fn panic_log_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::with_capacity(4);

    if let Ok(st) = LOG_STATE.try_lock()
        && let Ok(cstr) = CStr::from_bytes_until_nul(&st.log_file_path)
        && let Some(log_path) = bytes_to_pathbuf(cstr.to_bytes())
        && let Some(dir) = panic_log_dir_from_log_file(&log_path)
    {
        push_unique_path(&mut candidates, dir.join("panic.log"));
    }

    if let Some(env_log) = std::env::var_os("NVIM_LOG_FILE")
        && let Some(dir) = panic_log_dir_from_log_file(Path::new(&env_log))
    {
        push_unique_path(&mut candidates, dir.join("panic.log"));
    }

    if let Some(dir) = default_log_dir_from_env() {
        push_unique_path(&mut candidates, dir.join("panic.log"));
    }

    push_unique_path(
        &mut candidates,
        std::env::temp_dir().join(format!("{}-panic.log", crate::branding::EXECUTABLE_NAME)),
    );

    candidates
}

fn format_panic_timestamp() -> String {
    let mut local_time = Tm { _fields: [0; 16] };
    if os_localtime(&mut local_time).is_some() {
        let mut date_time = [0u8; 20];
        if os_strftime(&mut date_time, c"%Y-%m-%dT%H:%M:%S", &local_time) != 0
            && let Ok(dt) = CStr::from_bytes_until_nul(&date_time)
            && let Ok(dt_str) = dt.to_str()
        {
            let millis = os_gettimeofday_ms();
            return format!("{dt_str}.{millis:03}");
        }
    }
    let unix_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!("unix:{unix_secs}")
}

fn panic_payload_message(payload: &(dyn std::any::Any + Send)) -> &str {
    if let Some(s) = payload.downcast_ref::<&str>() {
        s
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.as_str()
    } else {
        "<non-string panic payload>"
    }
}

fn format_panic_report(info: &PanicHookInfo<'_>, backtrace: &Backtrace) -> String {
    let location = info.location().map_or_else(
        || "<unknown>".to_owned(),
        |loc| format!("{}:{}:{}", loc.file(), loc.line(), loc.column()),
    );
    let message = panic_payload_message(info.payload());
    format_panic_report_parts(
        &format_panic_timestamp(),
        std::process::id(),
        std::thread::current().name().unwrap_or("<unnamed>"),
        &format!("{:?}", std::thread::current().id()),
        env!("NVIM_VERSION_LONG"),
        &std::env::current_exe()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| "<unknown>".to_owned()),
        &std::env::args_os()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>(),
        &location,
        message,
        &backtrace.to_string(),
    )
}

fn format_panic_report_parts(
    timestamp: &str,
    pid: u32,
    thread_name: &str,
    thread_id: &str,
    version: &str,
    exe: &str,
    args: &[String],
    location: &str,
    message: &str,
    backtrace: &str,
) -> String {
    let mut out = String::with_capacity(1024 + backtrace.len());
    let _ = writeln!(
        out,
        "================================================================================"
    );
    let _ = writeln!(
        out,
        "PANIC {timestamp} pid={pid} thread={thread_name:?} ({thread_id})"
    );
    let _ = writeln!(out, "version: {version}");
    let _ = writeln!(out, "exe: {exe}");
    let _ = writeln!(out, "args: {args:?}");
    let _ = writeln!(out, "location: {location}");
    let _ = writeln!(out, "message: {message}");
    let _ = writeln!(out, "backtrace:");
    let _ = write!(out, "{backtrace}");
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

fn write_panic_report(report: &str, candidates: &[PathBuf]) -> Option<PathBuf> {
    for path in candidates {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path)
            && file.write_all(report.as_bytes()).is_ok()
            && file.flush().is_ok()
        {
            return Some(path.clone());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_levels_and_should_log_in_test_mode() {
        assert_eq!(LOGLVL_DBG, 1);
        assert_eq!(LOGLVL_INF, 2);
        assert_eq!(LOGLVL_WRN, 3);
        assert_eq!(LOGLVL_ERR, 4);
        assert!(!log_should_log(LOGLVL_ERR));
        assert!(!log_try_create(c""));
    }

    #[test]
    fn panic_log_dir_from_log_file_handles_paths() {
        assert_eq!(
            panic_log_dir_from_log_file(Path::new("/tmp/logs/nvim.log")),
            Some(PathBuf::from("/tmp/logs"))
        );
        assert_eq!(
            panic_log_dir_from_log_file(Path::new("nvim.log")),
            Some(PathBuf::from("."))
        );
        assert_eq!(panic_log_dir_from_log_file(Path::new("")), None);
        #[cfg(not(target_os = "windows"))]
        assert_eq!(panic_log_dir_from_log_file(Path::new("/dev/null")), None);
    }

    #[test]
    fn format_and_write_panic_report_appends_and_falls_back() {
        let base =
            std::env::temp_dir().join(format!("nero-panic-hook-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);

        // Use a regular file as a fake parent directory so the first candidate fails.
        std::fs::create_dir_all(&base).unwrap();
        let blocker = base.join("not-a-dir");
        std::fs::write(&blocker, b"x").unwrap();

        let bad_candidate = blocker.join("panic.log");
        let good_candidate = base.join("logs").join("panic.log");
        let candidates = [bad_candidate, good_candidate.clone()];

        let report1 = format_panic_report_parts(
            "2026-12-17T15:35:00.000",
            1234,
            "main",
            "ThreadId(1)",
            "NVIM test",
            "/usr/bin/nero",
            &["nero".to_owned(), "--embed".to_owned()],
            "src/nvim/foo.rs:10:5",
            "first panic",
            "   0: frame_a\n",
        );
        let report2 = format_panic_report_parts(
            "2026-12-17T15:36:00.000",
            1235,
            "worker",
            "ThreadId(2)",
            "NVIM test",
            "/usr/bin/nero",
            &["nero".to_owned()],
            "src/nvim/bar.rs:20:3",
            "second panic",
            "   0: frame_b",
        );

        assert_eq!(
            write_panic_report(&report1, &candidates),
            Some(good_candidate.clone())
        );
        assert_eq!(
            write_panic_report(&report2, &candidates),
            Some(good_candidate.clone())
        );

        let contents = std::fs::read_to_string(&good_candidate).unwrap();
        assert!(contents.contains("PANIC 2026-12-17T15:35:00.000 pid=1234"));
        assert!(contents.contains("location: src/nvim/foo.rs:10:5"));
        assert!(contents.contains("message: first panic"));
        assert!(contents.contains("0: frame_a"));
        assert!(contents.contains("PANIC 2026-12-17T15:36:00.000 pid=1235"));
        assert!(contents.contains("message: second panic"));
        assert!(contents.contains("0: frame_b\n"));

        let _ = std::fs::remove_dir_all(&base);
    }
}
