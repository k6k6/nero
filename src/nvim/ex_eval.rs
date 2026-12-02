//! Ex command-line evaluation, conditionals, loops, and exception handling (`src/nvim/ex_eval.c`).
#![forbid(unsafe_code)]

use crate::cmdexpand::Cmdidx;
use crate::cursor::Linenr;
use crate::debugger::dbg_check_skipped;
use crate::errors::*;
use crate::eval::typval::{TypVal, tv_clear, tv_list_ref, tv_list_unref};
use crate::eval::userfunc::{do_return, get_return_cmd};
use crate::eval::vars::{
    Evalarg, VV_EXCEPTION, VV_STACKTRACE, VV_THROWPOINT, set_vim_var_list, set_vim_var_string,
};
use crate::eval::{
    Forinfo, eval_for_line, eval_to_bool, eval_to_string_skip, eval0, fill_evalarg_from_eap,
    next_for_item,
};
use crate::ex_docmd::{Exarg, ends_excmd, find_nextcmd, handle_did_throw, modifier_len};
use crate::globals::*;
use crate::message::{emsg, internal_error, msg_puts, semsg, smsg, verbose_enter, verbose_leave};
use crate::option_vars::*;
use crate::regexp::{RE_MAGIC, RE_STRING, Regmatch, skip_regexp_err, vim_regcomp, vim_regexec_nl};
use crate::runtime::{ESTACK_NONE, do_finish, estack_sfile, sourcing_lnum, stacktrace_create};
use crate::strings::{concat_str, format_to_buf, format_to_buf_safelen, gettext};
use std::ffi::{CStr, CString};
use std::ptr;

pub struct ExceptionGlobalState {
    pub g_stats: crate::os::fs::NvimStats,
    pub did_endif: std::cell::Cell<bool>,
    pub ex_exitval: std::cell::Cell<i32>,
    pub ex_nesting_level: std::cell::Cell<i32>,
    pub debug_break_level: std::cell::Cell<i32>,
    pub debug_did_msg: std::cell::Cell<bool>,
    pub debug_tick: std::cell::Cell<i32>,
    pub debug_backtrace_level: std::cell::Cell<i32>,
    pub do_profiling: std::cell::Cell<i32>,
    pub debug_mode: std::cell::Cell<bool>,
    pub current_exception: CloneCell<Option<std::rc::Rc<Except>>>,
    pub did_throw: std::cell::Cell<bool>,
    pub need_rethrow: std::cell::Cell<bool>,
    pub trylevel: std::cell::Cell<i32>,
    pub force_abort: std::cell::Cell<bool>,
    msg_list: std::cell::RefCell<Option<Vec<Msglist>>>,
    pub suppress_errthrow: std::cell::Cell<bool>,
    caught_stack: std::cell::RefCell<Vec<std::rc::Rc<Except>>>,
    pub may_garbage_collect: std::cell::Cell<bool>,
    pub want_garbage_collect: std::cell::Cell<bool>,
    pub garbage_collect_at_exit: std::cell::Cell<bool>,
    pub current_sctx: std::cell::Cell<crate::runtime::Sctx>,
    pub nlua_disable_preload: std::cell::Cell<bool>,
    pub tslua_query_parse_count: std::cell::Cell<u64>,
    pub nvim_testing: std::cell::Cell<bool>,
    pub fenc_default: CloneCell<Option<std::ffi::CString>>,
    pub exiting: std::cell::Cell<bool>,
    pub v_dying: std::cell::Cell<i32>,
    pub stdin_isatty: std::cell::Cell<bool>,
    pub stdout_isatty: std::cell::Cell<bool>,
    pub stderr_isatty: std::cell::Cell<bool>,
    pub stdin_fd: std::cell::Cell<i32>,
    pub embedded_mode: std::cell::Cell<bool>,
    pub headless_mode: std::cell::Cell<bool>,
    pub readonlymode: std::cell::Cell<bool>,
    pub recoverymode: std::cell::Cell<bool>,
    pub windows_version: std::cell::Cell<[u8; 20]>,
    pub didset_vim: std::cell::Cell<bool>,
    pub didset_vimruntime: std::cell::Cell<bool>,
    pub vim_ignored: std::cell::Cell<i32>,
}

impl ExceptionGlobalState {
    pub const fn new() -> Self {
        Self {
            g_stats: crate::os::fs::NvimStats {
                fsync: std::cell::Cell::new(0),
                redraw: std::cell::Cell::new(0),
                log_skip: std::cell::Cell::new(0),
            },
            did_endif: std::cell::Cell::new(false),
            ex_exitval: std::cell::Cell::new(0),
            ex_nesting_level: std::cell::Cell::new(0),
            debug_break_level: std::cell::Cell::new(-1),
            debug_did_msg: std::cell::Cell::new(false),
            debug_tick: std::cell::Cell::new(0),
            debug_backtrace_level: std::cell::Cell::new(0),
            do_profiling: std::cell::Cell::new(PROF_NONE),
            debug_mode: std::cell::Cell::new(false),
            current_exception: CloneCell::new(None),
            did_throw: std::cell::Cell::new(false),
            need_rethrow: std::cell::Cell::new(false),
            trylevel: std::cell::Cell::new(0),
            force_abort: std::cell::Cell::new(false),
            msg_list: std::cell::RefCell::new(None),
            suppress_errthrow: std::cell::Cell::new(false),
            caught_stack: std::cell::RefCell::new(Vec::new()),
            may_garbage_collect: std::cell::Cell::new(false),
            want_garbage_collect: std::cell::Cell::new(false),
            garbage_collect_at_exit: std::cell::Cell::new(false),
            current_sctx: std::cell::Cell::new(crate::runtime::Sctx {
                sc_sid: 0,
                sc_seq: 0,
                sc_lnum: 0,
                sc_chan: 0,
            }),
            nlua_disable_preload: std::cell::Cell::new(false),
            tslua_query_parse_count: std::cell::Cell::new(0),
            nvim_testing: std::cell::Cell::new(false),
            fenc_default: CloneCell::new(None),
            exiting: std::cell::Cell::new(false),
            v_dying: std::cell::Cell::new(0),
            stdin_isatty: std::cell::Cell::new(true),
            stdout_isatty: std::cell::Cell::new(true),
            stderr_isatty: std::cell::Cell::new(true),
            stdin_fd: std::cell::Cell::new(-1),
            embedded_mode: std::cell::Cell::new(false),
            headless_mode: std::cell::Cell::new(false),
            readonlymode: std::cell::Cell::new(false),
            recoverymode: std::cell::Cell::new(false),
            windows_version: std::cell::Cell::new([0u8; 20]),
            didset_vim: std::cell::Cell::new(false),
            didset_vimruntime: std::cell::Cell::new(false),
            vim_ignored: std::cell::Cell::new(0),
        }
    }

    #[inline]
    pub fn push_caught(&self, exc: std::rc::Rc<Except>) {
        self.caught_stack.borrow_mut().push(exc);
    }

    #[inline]
    pub fn pop_caught(&self) -> Option<std::rc::Rc<Except>> {
        self.caught_stack.borrow_mut().pop()
    }

    #[inline]
    pub fn peek_caught(&self) -> Option<std::rc::Rc<Except>> {
        self.caught_stack.borrow().last().cloned()
    }

    #[inline]
    pub fn take_caught_stack(&self) -> Vec<std::rc::Rc<Except>> {
        self.caught_stack.take()
    }

    #[inline]
    pub fn set_caught_stack(&self, stack: Vec<std::rc::Rc<Except>>) {
        let prev = std::mem::replace(&mut *self.caught_stack.borrow_mut(), stack);
        drop(prev);
    }

    #[inline]
    pub fn has_msg_list(&self) -> bool {
        self.msg_list.borrow().is_some()
    }

    #[inline]
    pub fn has_nonempty_msg_list(&self) -> bool {
        self.msg_list
            .borrow()
            .as_ref()
            .is_some_and(|msgs| !msgs.is_empty())
    }

    #[inline]
    pub fn take_msg_list(&self) -> Option<Vec<Msglist>> {
        self.msg_list.take()
    }

    #[inline]
    pub fn take_pending_messages(&self) -> Option<Vec<Msglist>> {
        let mut guard = self.msg_list.borrow_mut();
        let list = guard.as_mut()?;
        if list.is_empty() {
            return None;
        }
        Some(std::mem::take(list))
    }

    #[inline]
    pub fn replace_msg_list(&self, list: Option<Vec<Msglist>>) -> Option<Vec<Msglist>> {
        self.msg_list.replace(list)
    }

    #[inline]
    pub fn set_msg_list(&self, list: Option<Vec<Msglist>>) {
        let prev = std::mem::replace(&mut *self.msg_list.borrow_mut(), list);
        drop(prev);
    }

    #[inline]
    pub fn clear_msg_list(&self) {
        if let Some(ref mut list) = *self.msg_list.borrow_mut() {
            list.clear();
        }
    }

    pub fn with_msg_list_mut<R>(&self, f: impl FnOnce(Option<&mut Vec<Msglist>>) -> R) -> R {
        let mut guard = self.msg_list.borrow_mut();
        f(guard.as_mut())
    }
}

thread_local! {
    static EXC_GLOBAL_STATE: &'static ExceptionGlobalState = {
        crate::parallel::debug_assert_editor_thread();
        Box::leak(Box::new(ExceptionGlobalState::new()))
    };
}

#[inline(always)]
pub fn exc_state() -> &'static ExceptionGlobalState {
    EXC_GLOBAL_STATE.with(|s| *s)
}

pub(crate) const CSTACK_LEN: usize = 50;

pub const CSF_TRUE: i32 = 0x0001;
pub const CSF_ACTIVE: i32 = 0x0002;
pub const CSF_ELSE: i32 = 0x0004;
pub const CSF_WHILE: i32 = 0x0008;
pub const CSF_FOR: i32 = 0x0010;
pub const CSF_TRY: i32 = 0x0100;
pub const CSF_FINALLY: i32 = 0x0200;
pub const CSF_THROWN: i32 = 0x0800;
pub const CSF_CAUGHT: i32 = 0x1000;
pub const CSF_FINISHED: i32 = 0x2000;
pub const CSF_SILENT: i32 = 0x4000;

pub const CSTP_NONE: i32 = 0;
pub const CSTP_ERROR: i32 = 1;
pub const CSTP_INTERRUPT: i32 = 2;
pub const CSTP_THROW: i32 = 4;
pub const CSTP_BREAK: i32 = 8;
pub const CSTP_CONTINUE: i32 = 16;
pub const CSTP_RETURN: i32 = 24;
pub const CSTP_FINISH: i32 = 32;

pub const CSL_HAD_LOOP: i32 = 1;
pub const CSL_HAD_ENDLOOP: i32 = 2;
pub const CSL_HAD_CONT: i32 = 4;
pub const CSL_HAD_FINA: i32 = 8;

pub const ET_USER: i32 = 0;
pub const ET_ERROR: i32 = 1;
pub const ET_INTERRUPT: i32 = 2;
pub type ExceptType = i32;

const RP_MAKE: i32 = 0;
const RP_RESUME: i32 = 1;
const RP_DISCARD: i32 = 2;

use crate::errors::{
    E_ARGREQ, E_ENDFOR, E_ENDIF, E_ENDTRY, E_ENDWHILE, E_FOR, E_INVARG2, E_INVEXPR2,
    E_STR_NOT_INSIDE_FUNCTION, E_TRAILING_ARG, E_WHILE,
};

const E_MULTIPLE_ELSE: &CStr = c"E583: Multiple :else";
const E_MULTIPLE_FINALLY: &CStr = c"E607: Multiple :finally";

pub struct Cstack {
    pub cs_flags: [i32; CSTACK_LEN],
    pub cs_pending: [u8; CSTACK_LEN],
    pub cs_rettv: [Option<TypVal>; CSTACK_LEN],
    pub cs_exception: [Option<std::rc::Rc<Except>>; CSTACK_LEN],
    pub cs_forinfo: [Option<Box<Forinfo>>; CSTACK_LEN],
    pub cs_line: [i32; CSTACK_LEN],
    pub cs_idx: i32,
    pub cs_looplevel: i32,
    pub cs_trylevel: i32,
    pub cs_emsg_silent_list: Vec<i32>,
    pub cs_lflags: i32,
}

impl Default for Cstack {
    fn default() -> Self {
        Self {
            cs_flags: [0; CSTACK_LEN],
            cs_pending: [0; CSTACK_LEN],
            cs_rettv: [const { None }; CSTACK_LEN],
            cs_exception: [const { None }; CSTACK_LEN],
            cs_forinfo: [const { None }; CSTACK_LEN],
            cs_line: [0; CSTACK_LEN],
            cs_idx: -1,
            cs_looplevel: 0,
            cs_trylevel: 0,
            cs_emsg_silent_list: Vec::new(),
            cs_lflags: 0,
        }
    }
}

#[derive(Clone)]
pub struct Msglist {
    pub msg: CString,
    pub throw_idx: usize,
    pub throw_off: usize,
    pub sfile: Option<CString>,
    pub slnum: Linenr,
    pub multiline: bool,
}

pub struct Except {
    pub r#type: ExceptType,
    pub value: CString,
    pub messages: Vec<Msglist>,
    pub throw_name: CString,
    pub throw_lnum: Linenr,
    pub stacktrace: crate::eval::typval::ListId,
}

impl Drop for Except {
    fn drop(&mut self) {
        tv_list_unref(self.stacktrace.opt());
    }
}

#[derive(Clone)]
pub enum PendingVal {
    None,
    Return(Option<TypVal>),
    Throw(Option<std::rc::Rc<Except>>),
}

pub struct ExCleanup {
    pub pending: i32,
    pub exception: Option<std::rc::Rc<Except>>,
}

impl ExCleanup {
    #[inline]
    pub const fn new() -> Self {
        Self {
            pending: 0,
            exception: None,
        }
    }
}

impl Default for ExCleanup {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

pub struct ExceptionState {
    pub estate_current_exception: Option<std::rc::Rc<Except>>,
    pub estate_did_throw: bool,
    pub estate_need_rethrow: bool,
    pub estate_trylevel: i32,
    pub estate_did_emsg: i32,
}

impl ExceptionState {
    pub const fn new() -> Self {
        Self {
            estate_current_exception: None,
            estate_did_throw: false,
            estate_need_rethrow: false,
            estate_trylevel: 0,
            estate_did_emsg: 0,
        }
    }
}

impl Default for ExceptionState {
    fn default() -> Self {
        Self::new()
    }
}

std::thread_local! {
    static CAUSE_ABORT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[inline]
pub(crate) fn check_skip(cstack: &Cstack) -> bool {
    msg_state().did_emsg.get() != 0
        || input_state().got_int.get()
        || exc_state().did_throw.get()
        || (cstack.cs_idx > 0 && (cstack.cs_flags[(cstack.cs_idx - 1) as usize] & CSF_ACTIVE) == 0)
}

#[inline]
fn discard_pending_return(p: &mut Option<TypVal>) {
    if let Some(ref mut tv) = p.take() {
        tv_clear(tv);
    }
}

pub fn aborting() -> bool {
    (msg_state().did_emsg.get() != 0 && exc_state().force_abort.get())
        || input_state().got_int.get()
        || exc_state().did_throw.get()
}

pub fn update_force_abort() {
    if CAUSE_ABORT.get() {
        exc_state().force_abort.set(true);
    }
}

pub fn should_abort(ok: bool) -> bool {
    (!ok && exc_state().trylevel.get() != 0 && msg_state().emsg_silent.get() == 0) || aborting()
}

pub fn aborted_in_try() -> bool {
    exc_state().force_abort.get()
}

pub fn cause_errthrow(
    mesg: &CStr,
    multiline: bool,
    concat: bool,
    severe: bool,
    ignore: &mut bool,
) -> bool {
    if exc_state().suppress_errthrow.get() {
        return false;
    }

    if msg_state().did_emsg.get() == 0 {
        CAUSE_ABORT.set(exc_state().force_abort.get());
        exc_state().force_abort.set(false);
    }

    if ((exc_state().trylevel.get() == 0 && !CAUSE_ABORT.get())
        || msg_state().emsg_silent.get() != 0)
        && !exc_state().did_throw.get()
    {
        return false;
    }

    if ptr::eq(mesg.as_ptr(), gettext(E_INTERR).as_ptr()) {
        *ignore = true;
        return true;
    }

    CAUSE_ABORT.set(true);

    if exc_state().did_throw.get() {
        if exc_state()
            .current_exception
            .get()
            .as_ref()
            .is_some_and(|e| e.r#type == ET_INTERRUPT)
        {
            input_state().got_int.set(false);
        }
        discard_current_exception();
    }

    let sfile = estack_sfile(ESTACK_NONE);
    let slnum = sourcing_lnum();
    exc_state().with_msg_list_mut(|list_opt| {
        if let Some(list) = list_opt {
            if concat && let Some(last) = list.last_mut() {
                let mut bytes = last.msg.as_bytes().to_vec();
                bytes.extend_from_slice(mesg.to_bytes());
                last.msg = CString::new(bytes).unwrap();
                return;
            }

            let is_first = list.is_empty();
            let tmsg = mesg.to_owned();
            let tmsg_bytes = tmsg.as_bytes();
            let has_vim_e_prefix = tmsg_bytes.len() >= 10
                && tmsg_bytes.starts_with(b"Vim E")
                && tmsg_bytes[5].is_ascii_digit()
                && tmsg_bytes[6].is_ascii_digit()
                && tmsg_bytes[7].is_ascii_digit()
                && tmsg_bytes[8] == b':'
                && tmsg_bytes[9] == b' ';
            list.push(Msglist {
                msg: tmsg,
                throw_idx: 0,
                throw_off: 0,
                sfile,
                slnum,
                multiline,
            });
            if is_first || severe {
                let idx = list.len() - 1;
                list[0].throw_idx = idx;
                list[0].throw_off = if has_vim_e_prefix { 4 } else { 0 };
            }
        }
    });
    true
}

pub fn free_global_msglist() {
    exc_state().clear_msg_list();
}

pub fn do_errthrow(cstack: Option<&mut Cstack>, cmdname: Option<&CStr>) {
    if CAUSE_ABORT.replace(false) {
        exc_state().force_abort.set(true);
    }

    let Some(messages) = exc_state().take_pending_messages() else {
        return;
    };
    if throw_exception(ExceptionValue::Error(messages), cmdname) {
        if let Some(cstack) = cstack {
            do_throw(&mut *cstack);
        } else {
            exc_state().need_rethrow.set(true);
        }
    }
}

pub fn do_intthrow(cstack: &mut Cstack) -> bool {
    if !input_state().got_int.get()
        || (exc_state().trylevel.get() == 0 && !exc_state().did_throw.get())
    {
        return false;
    }

    if exc_state().did_throw.get() {
        if exc_state()
            .current_exception
            .get()
            .as_ref()
            .is_some_and(|e| e.r#type == ET_INTERRUPT)
        {
            return false;
        }
        discard_current_exception();
    }
    if throw_exception(ExceptionValue::Interrupt(c"Vim:Interrupt".to_owned()), None) {
        do_throw(cstack);
    }

    true
}

enum ExceptionValue {
    Error(Vec<Msglist>),
    Interrupt(CString),
    User(CString),
}

pub fn get_error_exception_string(mesg_bytes: &[u8], cmdname: Option<&CStr>) -> CString {
    let mut out: Vec<u8> = Vec::new();
    if let Some(cmdname) = cmdname.filter(|s| !s.to_bytes().is_empty()) {
        out.extend_from_slice(b"Vim(");
        out.extend_from_slice(cmdname.to_bytes());
        out.extend_from_slice(b"):");
    } else {
        out.extend_from_slice(b"Vim:");
    }

    let mut p_idx = 0usize;
    loop {
        let rem = &mesg_bytes[p_idx..];
        let is_err_code = rem.first() == Some(&b'E')
            && rem.get(1).is_some_and(u8::is_ascii_digit)
            && (rem.get(2) == Some(&b':')
                || (rem.get(2).is_some_and(u8::is_ascii_digit)
                    && (rem.get(3) == Some(&b':')
                        || (rem.get(3).is_some_and(u8::is_ascii_digit)
                            && rem.get(4) == Some(&b':')))));
        if rem.is_empty() || is_err_code {
            if rem.is_empty() || p_idx == 0 {
                out.extend_from_slice(mesg_bytes);
            } else {
                if mesg_bytes[0] != b'"'
                    || p_idx < 3
                    || mesg_bytes[p_idx - 2] != b'"'
                    || mesg_bytes[p_idx - 1] != b' '
                {
                    p_idx += 1;
                    continue;
                }

                out.extend_from_slice(rem);
                out.extend_from_slice(b" (");
                out.extend_from_slice(&mesg_bytes[1..p_idx - 2]);
                out.push(b')');
            }
            break;
        }
        p_idx += 1;
    }
    crate::memory::bytes_to_cstring(&out)
}

fn throw_exception(value: ExceptionValue, cmdname: Option<&CStr>) -> bool {
    let (r#type, mut messages, excp_value) = match value {
        ExceptionValue::User(val_str) => {
            let bytes = val_str.as_bytes();
            if bytes.starts_with(b"Vim")
                && (bytes.len() == 3 || bytes[3] == b':' || bytes[3] == b'(')
            {
                emsg(gettext(c"E608: Cannot :throw exceptions with 'Vim' prefix"));
                exc_state().current_exception.set(None);
                return false;
            }
            (ET_USER, Vec::new(), val_str)
        }
        ExceptionValue::Interrupt(val_str) => (ET_INTERRUPT, Vec::new(), val_str),
        ExceptionValue::Error(msgs) => {
            let msg_bytes = msgs[msgs[0].throw_idx].msg.as_bytes();
            let throw_slice = &msg_bytes[msgs[0].throw_off.min(msg_bytes.len())..];
            let excp_cstr = get_error_exception_string(throw_slice, cmdname);
            (ET_ERROR, msgs, excp_cstr)
        }
    };

    let (throw_name, throw_lnum) = if r#type == ET_ERROR && messages[0].sfile.is_some() {
        let sfile = messages[0].sfile.take().unwrap();
        (sfile, messages[0].slnum)
    } else {
        let sfile = estack_sfile(ESTACK_NONE).unwrap_or_default();
        (sfile, sourcing_lnum())
    };

    let stacktrace = stacktrace_create();
    tv_list_ref(Some(&stacktrace));

    let excp = std::rc::Rc::new(Except {
        r#type,
        value: excp_value,
        messages,
        throw_name,
        throw_lnum,
        stacktrace,
    });

    if opt_vars().p_verbose.get() >= 13 || exc_state().debug_break_level.get() > 0 {
        let save_msg_silent = msg_state().msg_silent.get();

        if exc_state().debug_break_level.get() > 0 {
            msg_state().msg_silent.set(0);
        } else {
            verbose_enter();
        }
        {
            let _no_wait = msg_state().suppress_wait_return();
            if exc_state().debug_break_level.get() > 0 || opt_vars().p_vfile.is_empty() {
                msg_state().msg_scroll.set(1);
            }
            smsg!(0, gettext(c"Exception thrown: %s"), &excp.value,);
            msg_puts(c"\n");

            if exc_state().debug_break_level.get() > 0 || opt_vars().p_vfile.is_empty() {
                cmdline_state().cmdline_row.set(msg_state().msg_row.get());
            }
        }
        if exc_state().debug_break_level.get() > 0 {
            msg_state().msg_silent.set(save_msg_silent);
        } else {
            verbose_leave();
        }
    }

    exc_state().current_exception.set(Some(excp));
    true
}

fn discard_exception(excp: Option<std::rc::Rc<Except>>, was_finished: bool) {
    let Some(excp) = excp else {
        internal_error(c"discard_exception()");
        return;
    };
    if exc_state()
        .current_exception
        .get()
        .as_ref()
        .is_some_and(|cur| std::rc::Rc::ptr_eq(cur, &excp))
    {
        exc_state().current_exception.set(None);
    }

    if opt_vars().p_verbose.get() >= 13 || exc_state().debug_break_level.get() > 0 {
        let save_msg_silent = msg_state().msg_silent.get();
        if exc_state().debug_break_level.get() > 0 {
            msg_state().msg_silent.set(0);
        } else {
            verbose_enter();
        }
        {
            let _no_wait = msg_state().suppress_wait_return();
            if exc_state().debug_break_level.get() > 0 || opt_vars().p_vfile.is_empty() {
                msg_state().msg_scroll.set(1);
            }
            let fmt = if was_finished {
                gettext(c"Exception finished: %s")
            } else {
                gettext(c"Exception discarded: %s")
            };
            smsg!(0, fmt, &excp.value);
            msg_puts(c"\n");
            if exc_state().debug_break_level.get() > 0 || opt_vars().p_vfile.is_empty() {
                cmdline_state().cmdline_row.set(msg_state().msg_row.get());
            }
        }
        if exc_state().debug_break_level.get() > 0 {
            msg_state().msg_silent.set(save_msg_silent);
        } else {
            verbose_leave();
        }
    }
    drop(excp);
}

pub fn discard_current_exception() {
    if let Some(excp) = exc_state().current_exception.take() {
        discard_exception(Some(excp), false);
    }
    exc_state().did_throw.set(false);
    exc_state().need_rethrow.set(false);
}

fn catch_exception(excp: &std::rc::Rc<Except>) {
    exc_state().push_caught(excp.clone());
    set_vim_var_string(VV_EXCEPTION, Some(&excp.value), -1);
    set_vim_var_list(VV_STACKTRACE, excp.stacktrace.opt());
    if !excp.throw_name.as_bytes().is_empty() {
        let mut iobuff = [0u8; IOSIZE];
        let iobufflen = if excp.throw_lnum != 0 {
            format_to_buf_safelen!(
                &mut iobuff,
                gettext(c"%s, line %lld"),
                &excp.throw_name,
                i64::from(excp.throw_lnum),
            )
        } else {
            format_to_buf_safelen!(&mut iobuff, c"%s", &excp.throw_name)
        };
        set_vim_var_string(
            VV_THROWPOINT,
            Some(crate::memory::bytes_as_cstr(&iobuff)),
            iobufflen as isize,
        );
    } else {
        set_vim_var_string(VV_THROWPOINT, None, -1);
    }

    if opt_vars().p_verbose.get() >= 13 || exc_state().debug_break_level.get() > 0 {
        let save_msg_silent = msg_state().msg_silent.get();

        if exc_state().debug_break_level.get() > 0 {
            msg_state().msg_silent.set(0);
        } else {
            verbose_enter();
        }
        {
            let _no_wait = msg_state().suppress_wait_return();
            if exc_state().debug_break_level.get() > 0 || opt_vars().p_vfile.is_empty() {
                msg_state().msg_scroll.set(1);
            }
            smsg!(0, gettext(c"Exception caught: %s"), &excp.value,);
            msg_puts(c"\n");

            if exc_state().debug_break_level.get() > 0 || opt_vars().p_vfile.is_empty() {
                cmdline_state().cmdline_row.set(msg_state().msg_row.get());
            }
        }
        if exc_state().debug_break_level.get() > 0 {
            msg_state().msg_silent.set(save_msg_silent);
        } else {
            verbose_leave();
        }
    }
}

fn finish_exception(excp: Option<std::rc::Rc<Except>>) {
    let mismatch = match (exc_state().peek_caught().as_ref(), excp.as_ref()) {
        (Some(last), Some(e)) => !std::rc::Rc::ptr_eq(last, e),
        _ => true,
    };
    if mismatch {
        internal_error(c"finish_exception()");
    }
    let _ = exc_state().pop_caught();
    let top = exc_state().peek_caught();
    if let Some(top) = top {
        set_vim_var_string(VV_EXCEPTION, Some(&top.value), -1);
        set_vim_var_list(VV_STACKTRACE, top.stacktrace.opt());
        if !top.throw_name.as_bytes().is_empty() {
            let mut iobuff = [0u8; IOSIZE];
            let iobufflen = if top.throw_lnum != 0 {
                format_to_buf_safelen!(
                    &mut iobuff,
                    gettext(c"%s, line %lld"),
                    &top.throw_name,
                    i64::from(top.throw_lnum),
                )
            } else {
                format_to_buf_safelen!(&mut iobuff, c"%s", &top.throw_name)
            };
            set_vim_var_string(
                VV_THROWPOINT,
                Some(crate::memory::bytes_as_cstr(&iobuff)),
                iobufflen as isize,
            );
        } else {
            set_vim_var_string(VV_THROWPOINT, None, -1);
        }
    } else {
        set_vim_var_string(VV_EXCEPTION, None, -1);
        set_vim_var_string(VV_THROWPOINT, None, -1);
        set_vim_var_list(VV_STACKTRACE, None);
    }

    discard_exception(excp, true);
}

pub fn exception_state_save(estate: &mut ExceptionState) {
    estate.estate_current_exception = exc_state().current_exception.get().clone();
    estate.estate_did_throw = exc_state().did_throw.get();
    estate.estate_need_rethrow = exc_state().need_rethrow.get();
    estate.estate_trylevel = exc_state().trylevel.get();
    estate.estate_did_emsg = msg_state().did_emsg.get();
}

pub fn exception_state_restore(estate: &mut ExceptionState) {
    if exc_state().did_throw.get() {
        handle_did_throw();
    }
    exc_state()
        .current_exception
        .set(estate.estate_current_exception.take());
    exc_state().did_throw.set(estate.estate_did_throw);
    exc_state().need_rethrow.set(estate.estate_need_rethrow);
    exc_state().trylevel.set(estate.estate_trylevel);
    msg_state().did_emsg.set(estate.estate_did_emsg);
}

pub fn exception_state_clear() {
    exc_state().current_exception.set(None);
    exc_state().did_throw.set(false);
    exc_state().need_rethrow.set(false);
    exc_state().trylevel.set(0);
    msg_state().did_emsg.set(0);
}

fn report_pending(action: i32, pending: i32, value: PendingVal) {
    let mut mesg: &std::ffi::CStr = match action {
        RP_MAKE => gettext(c"%s made pending"),
        RP_RESUME => gettext(c"%s resumed"),
        _ => gettext(c"%s discarded"),
    };

    let s_owned: Option<CString>;
    let mesg_owned: Option<CString>;
    let excp_hold: Option<std::rc::Rc<Except>>;
    let s: &std::ffi::CStr = match pending {
        CSTP_NONE => return,
        CSTP_CONTINUE => c":continue",
        CSTP_BREAK => c":break",
        CSTP_FINISH => c":finish",
        CSTP_RETURN => {
            let rettv = match value {
                PendingVal::Return(tv) => tv,
                _ => None,
            };
            s_owned = Some(get_return_cmd(rettv));
            s_owned.as_deref().unwrap_or(c"")
        }
        _ => {
            if (pending & CSTP_THROW) != 0 {
                excp_hold = match value {
                    PendingVal::Throw(excp) => excp,
                    _ => None,
                };
                let excp = excp_hold.as_ref().unwrap();
                let mut iobuff = [0u8; IOSIZE];
                format_to_buf!(&mut iobuff, mesg, gettext(c"Exception"));
                mesg_owned = Some(concat_str(&iobuff, b": %s"));
                mesg = mesg_owned.as_deref().unwrap_or(c"");
                excp.value.as_c_str()
            } else if (pending & CSTP_ERROR) != 0 && (pending & CSTP_INTERRUPT) != 0 {
                gettext(c"Error and interrupt")
            } else if (pending & CSTP_ERROR) != 0 {
                gettext(c"Error")
            } else {
                gettext(c"Interrupt")
            }
        }
    };

    let save_msg_silent = msg_state().msg_silent.get();
    if exc_state().debug_break_level.get() > 0 {
        msg_state().msg_silent.set(0);
    }
    {
        let _no_wait = msg_state().suppress_wait_return();
        msg_state().msg_scroll.set(1);
        smsg!(0, mesg, s);
        msg_puts(c"\n");
        cmdline_state().cmdline_row.set(msg_state().msg_row.get());
    }
    if exc_state().debug_break_level.get() > 0 {
        msg_state().msg_silent.set(save_msg_silent);
    }
}

pub fn report_make_pending(pending: i32, value: PendingVal) {
    if opt_vars().p_verbose.get() >= 14 || exc_state().debug_break_level.get() > 0 {
        if exc_state().debug_break_level.get() <= 0 {
            verbose_enter();
        }
        report_pending(RP_MAKE, pending, value);
        if exc_state().debug_break_level.get() <= 0 {
            verbose_leave();
        }
    }
}

fn report_resume_pending(pending: i32, value: PendingVal) {
    if opt_vars().p_verbose.get() >= 14 || exc_state().debug_break_level.get() > 0 {
        if exc_state().debug_break_level.get() <= 0 {
            verbose_enter();
        }
        report_pending(RP_RESUME, pending, value);
        if exc_state().debug_break_level.get() <= 0 {
            verbose_leave();
        }
    }
}

fn report_discard_pending(pending: i32, value: PendingVal) {
    if opt_vars().p_verbose.get() >= 14 || exc_state().debug_break_level.get() > 0 {
        if exc_state().debug_break_level.get() <= 0 {
            verbose_enter();
        }
        report_pending(RP_DISCARD, pending, value);
        if exc_state().debug_break_level.get() <= 0 {
            verbose_leave();
        }
    }
}

pub fn ex_eval(eap: &mut Exarg) {
    let mut tv: TypVal = TypVal::new();
    let mut evalarg = Evalarg::new();

    fill_evalarg_from_eap(&mut evalarg, eap.skip);

    let arg = eap.arg.clone();
    if eval0(arg.as_bytes(), &mut tv, Some(&mut *eap), &mut evalarg) {
        tv_clear(&mut tv);
    }
}

pub fn ex_if(eap: &mut Exarg) {
    if eap.cstack_mut().cs_idx == (CSTACK_LEN - 1) as i32 {
        eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(
            c"E579: :if nesting too deep",
        )));
    } else {
        let (idx, skip) = {
            let cstack = eap.cstack_mut();
            cstack.cs_idx += 1;
            let idx = cstack.cs_idx as usize;
            cstack.cs_flags[idx] = 0;
            (idx, check_skip(&*cstack))
        };
        let mut error = false;
        let arg = eap.arg.clone();
        let result = eval_to_bool(arg.as_bytes(), &mut error, eap, skip, false);

        let cstack = eap.cstack_mut();
        if !skip && !error {
            if result {
                cstack.cs_flags[idx] = CSF_ACTIVE | CSF_TRUE;
            }
        } else {
            cstack.cs_flags[idx] = CSF_TRUE;
        }
    }
}

pub fn ex_endif(eap: &mut Exarg) {
    exc_state().did_endif.set(true);
    let cstack = eap.cstack_mut();
    if cstack.cs_idx < 0
        || (cstack.cs_flags[cstack.cs_idx as usize] & (CSF_WHILE | CSF_FOR | CSF_TRY)) != 0
    {
        eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(
            c"E580: :endif without :if",
        )));
    } else {
        if (cstack.cs_flags[cstack.cs_idx as usize] & CSF_TRUE) == 0 && dbg_check_skipped(eap) {
            do_intthrow(eap.cstack_mut());
        }
        eap.cstack_mut().cs_idx -= 1;
    }
}

pub fn ex_else(eap: &mut Exarg) {
    let mut skip = check_skip(eap.cstack_mut());
    let cs_idx = eap.cstack_mut().cs_idx;
    if cs_idx < 0
        || (eap.cstack_mut().cs_flags[cs_idx as usize] & (CSF_WHILE | CSF_FOR | CSF_TRY)) != 0
    {
        if eap.cmdidx == Cmdidx::CmdElse {
            eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(
                c"E581: :else without :if",
            )));
            return;
        }
        eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(
            c"E582: :elseif without :if",
        )));
        skip = true;
    } else if (eap.cstack_mut().cs_flags[cs_idx as usize] & CSF_ELSE) != 0 {
        if eap.cmdidx == Cmdidx::CmdElse {
            eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(E_MULTIPLE_ELSE)));
            return;
        }
        eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(
            c"E584: :elseif after :else",
        )));
        skip = true;
    }

    let idx = cs_idx as usize;
    if skip || (eap.cstack_mut().cs_flags[idx] & CSF_TRUE) != 0 {
        if eap.errmsg.is_none() {
            eap.cstack_mut().cs_flags[idx] = CSF_TRUE;
        }
        skip = true;
    } else {
        eap.cstack_mut().cs_flags[idx] = CSF_ACTIVE;
    }

    if !skip && dbg_check_skipped(eap) && input_state().got_int.get() {
        do_intthrow(eap.cstack_mut());
        skip = true;
    }

    if eap.cmdidx == Cmdidx::CmdElseif {
        let mut result = false;
        let mut error = false;
        if skip && eap.arg.first_byte() != b'"' && ends_excmd(i32::from(eap.arg.first_byte())) != 0
        {
            semsg!(gettext(E_INVEXPR2), eap.arg);
        } else {
            let arg = eap.arg.clone();
            result = eval_to_bool(arg.as_bytes(), &mut error, eap, skip, false);
        }

        if !skip && !error {
            if result {
                eap.cstack_mut().cs_flags[idx] = CSF_ACTIVE | CSF_TRUE;
            } else {
                eap.cstack_mut().cs_flags[idx] = 0;
            }
        } else if eap.errmsg.is_none() {
            eap.cstack_mut().cs_flags[idx] = CSF_TRUE;
        }
    } else {
        eap.cstack_mut().cs_flags[idx] |= CSF_ELSE;
    }
}

pub fn ex_while(eap: &mut Exarg) {
    let mut error = false;
    let is_while = eap.cmdidx == Cmdidx::CmdWhile;

    if eap.cstack_mut().cs_idx == (CSTACK_LEN - 1) as i32 {
        eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(
            c"E585: :while/:for nesting too deep",
        )));
    } else {
        let (idx, skip, had_loop) = {
            let cstack = eap.cstack_mut();
            if (cstack.cs_lflags & CSL_HAD_LOOP) == 0 {
                cstack.cs_idx += 1;
                cstack.cs_looplevel += 1;
                cstack.cs_line[cstack.cs_idx as usize] = -1;
            }
            let idx = cstack.cs_idx as usize;
            cstack.cs_flags[idx] = if is_while { CSF_WHILE } else { CSF_FOR };
            (
                idx,
                check_skip(&*cstack),
                (cstack.cs_lflags & CSL_HAD_LOOP) != 0,
            )
        };

        let arg = eap.arg.clone();
        let result = if is_while {
            eval_to_bool(arg.as_bytes(), &mut error, eap, skip, false)
        } else {
            let mut evalarg = Evalarg::new();
            fill_evalarg_from_eap(&mut evalarg, skip);
            if had_loop {
                error = false;
            } else {
                let fi = eval_for_line(arg.as_bytes(), &mut error, eap, &mut evalarg);
                (&mut eap.cstack_mut().cs_forinfo)[idx] = Some(fi);
            }

            let cstack = eap.cstack_mut();
            let res = if !error && !skip {
                if let Some(fi) = (&mut cstack.cs_forinfo)[idx].as_deref_mut() {
                    next_for_item(fi, arg.as_bytes())
                } else {
                    false
                }
            } else {
                false
            };

            if !res {
                (&mut cstack.cs_forinfo)[idx] = None;
            }
            res
        };

        let cstack = eap.cstack_mut();
        if !skip && !error && result {
            cstack.cs_flags[idx] |= CSF_ACTIVE | CSF_TRUE;
            cstack.cs_lflags ^= CSL_HAD_LOOP;
        } else {
            cstack.cs_lflags &= !CSL_HAD_LOOP;
            if !skip && !error {
                cstack.cs_flags[idx] |= CSF_TRUE;
            }
        }
    }
}

pub fn ex_continue(eap: &mut Exarg) {
    if eap.cstack_mut().cs_looplevel <= 0 || eap.cstack_mut().cs_idx < 0 {
        eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(
            c"E586: :continue without :while or :for",
        )));
    } else {
        let cstack = eap.cstack_mut();
        let idx = cleanup_conditionals(&mut *cstack, CSF_WHILE | CSF_FOR, false);
        assert!(idx >= 0);
        if (cstack.cs_flags[idx as usize] & (CSF_WHILE | CSF_FOR)) != 0 {
            let mut trylevel = cstack.cs_trylevel;
            rewind_conditionals(cstack, idx, CSF_TRY, &mut trylevel);
            cstack.cs_trylevel = trylevel;
            cstack.cs_lflags |= CSL_HAD_CONT;
        } else {
            cstack.cs_pending[idx as usize] = CSTP_CONTINUE as u8;
            report_make_pending(CSTP_CONTINUE, PendingVal::None);
        }
    }
}

pub fn ex_break(eap: &mut Exarg) {
    if eap.cstack_mut().cs_looplevel <= 0 || eap.cstack_mut().cs_idx < 0 {
        eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(
            c"E587: :break without :while or :for",
        )));
    } else {
        let cstack = eap.cstack_mut();
        let idx = cleanup_conditionals(&mut *cstack, CSF_WHILE | CSF_FOR, true);
        if idx >= 0 && (cstack.cs_flags[idx as usize] & (CSF_WHILE | CSF_FOR)) == 0 {
            cstack.cs_pending[idx as usize] = CSTP_BREAK as u8;
            report_make_pending(CSTP_BREAK, PendingVal::None);
        }
    }
}

pub fn ex_endwhile(eap: &mut Exarg) {
    let (err, csf) = if eap.cmdidx == Cmdidx::CmdEndwhile {
        (E_WHILE, CSF_WHILE)
    } else {
        (E_FOR, CSF_FOR)
    };

    if eap.cstack().cs_looplevel <= 0 || eap.cstack().cs_idx < 0 {
        eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(err)));
    } else {
        let mut fl = eap.cstack().cs_flags[eap.cstack().cs_idx as usize];
        if (fl & csf) == 0 {
            if (fl & CSF_WHILE) != 0 {
                eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(
                    c"E732: Using :endfor with :while",
                )));
            } else if (fl & CSF_FOR) != 0 {
                eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(
                    c"E733: Using :endwhile with :for",
                )));
            }
        }
        if (fl & (CSF_WHILE | CSF_FOR)) == 0 {
            if (fl & CSF_TRY) == 0 {
                eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(E_ENDIF)));
            } else if (fl & CSF_FINALLY) != 0 {
                eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(E_ENDTRY)));
            }
            let mut idx = eap.cstack().cs_idx;
            while idx > 0 {
                fl = eap.cstack().cs_flags[idx as usize];
                if (fl & CSF_TRY) != 0 && (fl & CSF_FINALLY) == 0 {
                    eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(err)));
                    return;
                }
                if (fl & csf) != 0 {
                    break;
                }
                idx -= 1;
            }
            let cstack = eap.cstack_mut();
            cleanup_conditionals(&mut *cstack, CSF_WHILE | CSF_FOR, false);
            let mut trylevel = cstack.cs_trylevel;
            rewind_conditionals(cstack, idx, CSF_TRY, &mut trylevel);
            cstack.cs_trylevel = trylevel;
        } else if (eap.cstack().cs_flags[eap.cstack().cs_idx as usize] & CSF_TRUE) != 0
            && (eap.cstack().cs_flags[eap.cstack().cs_idx as usize] & CSF_ACTIVE) == 0
            && dbg_check_skipped(eap)
        {
            do_intthrow(eap.cstack_mut());
        }

        eap.cstack_mut().cs_lflags |= CSL_HAD_ENDLOOP;
    }
}

pub fn ex_throw(eap: &mut Exarg) {
    let arg = eap.arg.clone();
    let value = if !(arg).is_empty() && (arg).first_byte() != b'|' && (arg).first_byte() != b'\n' {
        eval_to_string_skip((arg).as_bytes(), eap, eap.skip)
    } else {
        emsg(gettext(E_ARGREQ));
        None
    };

    if let Some(val_cstr) = value
        && !eap.skip
        && throw_exception(ExceptionValue::User(val_cstr), None)
    {
        do_throw(eap.cstack_mut());
    }
}

pub fn do_throw(cstack: &mut Cstack) {
    let idx = cleanup_conditionals(&mut *cstack, 0, false);
    if idx >= 0 {
        let u_idx = idx as usize;
        if (cstack.cs_flags[u_idx] & CSF_CAUGHT) == 0 {
            if (cstack.cs_flags[u_idx] & CSF_ACTIVE) != 0 {
                cstack.cs_flags[u_idx] |= CSF_THROWN;
            } else {
                cstack.cs_flags[u_idx] &= !CSF_THROWN;
            }
        }
        cstack.cs_flags[u_idx] &= !CSF_ACTIVE;
        (&mut cstack.cs_exception)[u_idx] = exc_state().current_exception.get().clone();
    }

    exc_state().did_throw.set(true);
}

pub fn ex_try(eap: &mut Exarg) {
    if eap.cstack_mut().cs_idx == (CSTACK_LEN - 1) as i32 {
        eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(
            c"E601: :try nesting too deep",
        )));
    } else {
        let cstack = eap.cstack_mut();
        cstack.cs_idx += 1;
        cstack.cs_trylevel += 1;
        let idx = cstack.cs_idx as usize;
        cstack.cs_flags[idx] = CSF_TRY;
        cstack.cs_pending[idx] = CSTP_NONE as u8;

        let skip = check_skip(&*cstack);
        if !skip {
            cstack.cs_flags[idx] |= CSF_ACTIVE | CSF_TRUE;

            if msg_state().emsg_silent.get() != 0 {
                cstack
                    .cs_emsg_silent_list
                    .push(msg_state().emsg_silent.get());
                cstack.cs_flags[idx] |= CSF_SILENT;
                msg_state().emsg_silent.set(0);
            }
        }
    }
}

pub fn ex_catch(eap: &mut Exarg) {
    let mut idx: i32 = 0;
    let mut give_up = false;
    let mut skip = false;

    if eap.cstack().cs_trylevel <= 0 || eap.cstack().cs_idx < 0 {
        eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(
            c"E603: :catch without :try",
        )));
        give_up = true;
    } else {
        if (eap.cstack().cs_flags[eap.cstack().cs_idx as usize] & CSF_TRY) == 0 {
            let msg = get_end_emsg(eap.cstack());
            eap.errmsg = Some(std::borrow::Cow::Borrowed(msg));
            skip = true;
        }
        idx = eap.cstack().cs_idx;
        while idx > 0 {
            if (eap.cstack().cs_flags[idx as usize] & CSF_TRY) != 0 {
                break;
            }
            idx -= 1;
        }
        if (eap.cstack().cs_flags[idx as usize] & CSF_FINALLY) != 0 {
            eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(
                c"E604: :catch after :finally",
            )));
            give_up = true;
        } else {
            let cstack = eap.cstack_mut();
            let mut looplevel = cstack.cs_looplevel;
            rewind_conditionals(cstack, idx, CSF_WHILE | CSF_FOR, &mut looplevel);
            cstack.cs_looplevel = looplevel;
        }
    }

    let (pat, end) = if ends_excmd(i32::from(eap.arg.first_byte())) != 0 {
        eap.nextcmd = eap
            .arg
            .advance_to_opt_slice(find_nextcmd(eap.arg.as_bytes()));
        (crate::option_vars::RcSlice::from_cstr(c".*"), None)
    } else {
        let pat = eap.arg.wrapping_add(1);
        let pat_bytes = pat.as_bytes();
        let end_opt = skip_regexp_err(pat_bytes, i32::from(eap.arg.first_byte()), 1)
            .map(|s| pat.wrapping_add(pat_bytes.len() - s.len()));
        if end_opt.is_none() {
            give_up = true;
        }
        (pat, end_opt)
    };

    if !give_up {
        let mut caught = false;
        let u_idx = idx as usize;
        if !exc_state().did_throw.get() || (eap.cstack_mut().cs_flags[u_idx] & CSF_TRUE) == 0 {
            skip = true;
        }

        if !skip
            && (eap.cstack_mut().cs_flags[u_idx] & CSF_THROWN) != 0
            && (eap.cstack_mut().cs_flags[u_idx] & CSF_CAUGHT) == 0
        {
            if let Some(ref end_slice) = end
                && !end_slice.is_empty()
                && ends_excmd(i32::from(
                    crate::charset::skipwhite_slice(&end_slice.as_bytes()[1..])
                        .first()
                        .copied()
                        .unwrap_or(0),
                )) == 0
            {
                semsg!(gettext(E_TRAILING_ARG), end_slice);
                return;
            }

            if !dbg_check_skipped(eap) || !do_intthrow(eap.cstack_mut()) {
                let pat_bytes = if let Some(ref end_slice) = end {
                    pat.slice(end_slice.offset_from(&pat))
                } else {
                    pat.as_bytes()
                };
                let save_cpo = opt_vars().p_cpo.take();
                let mut regmatch: Regmatch = Regmatch::new();
                {
                    let _emsg_off = msg_state().suppress_emsg();
                    regmatch.set_prog(vim_regcomp(pat_bytes, RE_MAGIC + RE_STRING));
                }
                regmatch.rm_ic = false;
                opt_vars().p_cpo.set(save_cpo);
                if regmatch.regprog.is_null() {
                    let pat_err = crate::memory::bytes_to_cstring(pat_bytes);
                    semsg!(gettext(E_INVARG2), pat_err.as_c_str());
                } else {
                    let prev_got_int = input_state().got_int.get();
                    input_state().got_int.set(false);
                    let cur_excp = exc_state().current_exception.get().unwrap();
                    let val_cstr = cur_excp.value.as_c_str();
                    caught = vim_regexec_nl(&mut regmatch, val_cstr.to_bytes(), 0);
                    input_state()
                        .got_int
                        .set(input_state().got_int.get() | (prev_got_int));
                    regmatch.free_prog();
                }
            }
        }

        let cstack = eap.cstack_mut();
        if caught {
            cstack.cs_flags[u_idx] |= CSF_ACTIVE | CSF_CAUGHT;
            msg_state().did_emsg.set(0);
            input_state().got_int.set(false);
            exc_state().did_throw.set(false);
            if let Some(ref excp) = cstack.cs_exception[u_idx] {
                catch_exception(excp);
            } else {
                internal_error(c"catch_exception()");
            }
            if !match (
                cstack.cs_exception[cstack.cs_idx as usize].as_ref(),
                exc_state().current_exception.get().as_ref(),
            ) {
                (Some(a), Some(b)) => std::rc::Rc::ptr_eq(a, b),
                (None, None) => true,
                _ => false,
            } {
                internal_error(c"ex_catch()");
            }
        } else {
            cleanup_conditionals(&mut *cstack, CSF_TRY, true);
        }
    }

    if let Some(ref end_slice) = end {
        eap.nextcmd = end_slice.advance_to_opt_slice(find_nextcmd(end_slice.as_bytes()));
    }
}

pub fn ex_finally(eap: &mut Exarg) {
    let mut pending = CSTP_NONE;

    let mut idx = eap.cstack_mut().cs_idx;
    while idx >= 0 {
        if (eap.cstack_mut().cs_flags[idx as usize] & CSF_TRY) != 0 {
            break;
        }
        idx -= 1;
    }
    if eap.cstack_mut().cs_trylevel <= 0 || idx < 0 {
        eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(
            c"E606: :finally without :try",
        )));
        return;
    }

    if (eap.cstack().cs_flags[eap.cstack().cs_idx as usize] & CSF_TRY) == 0 {
        let msg = get_end_emsg(eap.cstack());
        eap.errmsg = Some(std::borrow::Cow::Borrowed(msg));
        pending = CSTP_ERROR;
    }

    if (eap.cstack_mut().cs_flags[idx as usize] & CSF_FINALLY) != 0 {
        eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(E_MULTIPLE_FINALLY)));
        return;
    }
    let mut looplevel = eap.cstack_mut().cs_looplevel;
    rewind_conditionals(eap.cstack_mut(), idx, CSF_WHILE | CSF_FOR, &mut looplevel);
    eap.cstack_mut().cs_looplevel = looplevel;

    let cur_idx = eap.cstack_mut().cs_idx as usize;
    let skip = (eap.cstack_mut().cs_flags[cur_idx] & CSF_TRUE) == 0;

    if !skip {
        if dbg_check_skipped(eap) {
            do_intthrow(eap.cstack_mut());
        }

        let cstack = eap.cstack_mut();
        cleanup_conditionals(&mut *cstack, CSF_TRY, false);

        let cur_idx = cstack.cs_idx as usize;
        if pending == CSTP_ERROR
            || msg_state().did_emsg.get() != 0
            || input_state().got_int.get()
            || exc_state().did_throw.get()
        {
            if i32::from(cstack.cs_pending[cur_idx]) == CSTP_RETURN {
                report_discard_pending(
                    CSTP_RETURN,
                    PendingVal::Return(cstack.cs_rettv[cur_idx].clone()),
                );
                discard_pending_return(&mut (&mut cstack.cs_rettv)[cur_idx]);
            }
            if (pending == CSTP_ERROR && msg_state().did_emsg.get() == 0)
                || exc_state().did_throw.get()
            {
                pending |= CSTP_THROW;
            }
            if msg_state().did_emsg.get() != 0 {
                pending |= CSTP_ERROR;
            }
            if input_state().got_int.get() {
                pending |= CSTP_INTERRUPT;
            }
            cstack.cs_pending[cur_idx] = pending as u8;

            if exc_state().did_throw.get()
                && !match (
                    cstack.cs_exception[cur_idx].as_ref(),
                    exc_state().current_exception.get().as_ref(),
                ) {
                    (Some(a), Some(b)) => std::rc::Rc::ptr_eq(a, b),
                    (None, None) => true,
                    _ => false,
                }
            {
                internal_error(c"ex_finally()");
            }
        }

        cstack.cs_lflags |= CSL_HAD_FINA;
    }
}

pub fn ex_endtry(eap: &mut Exarg) {
    let mut rethrow = false;
    let mut pending: i32 = CSTP_NONE;
    let mut rettv: Option<TypVal> = None;

    let mut idx = eap.cstack_mut().cs_idx;
    while idx >= 0 {
        if (eap.cstack_mut().cs_flags[idx as usize] & CSF_TRY) != 0 {
            break;
        }
        idx -= 1;
    }
    if eap.cstack_mut().cs_trylevel <= 0 || idx < 0 {
        eap.errmsg = Some(std::borrow::Cow::Borrowed(gettext(
            c"E602: :endtry without :try",
        )));
        return;
    }

    let mut skip = msg_state().did_emsg.get() != 0
        || input_state().got_int.get()
        || exc_state().did_throw.get()
        || (eap.cstack().cs_flags[eap.cstack().cs_idx as usize] & CSF_TRUE) == 0;

    if (eap.cstack().cs_flags[eap.cstack().cs_idx as usize] & CSF_TRY) == 0 {
        let msg = get_end_emsg(eap.cstack());
        eap.errmsg = Some(std::borrow::Cow::Borrowed(msg));
        let cstack = eap.cstack_mut();
        let mut looplevel = cstack.cs_looplevel;
        rewind_conditionals(cstack, idx, CSF_WHILE | CSF_FOR, &mut looplevel);
        cstack.cs_looplevel = looplevel;
        skip = true;

        if exc_state().did_throw.get() {
            discard_current_exception();
        }

        msg_state().did_emsg.set(0);
    } else {
        idx = eap.cstack_mut().cs_idx;
        if exc_state().did_throw.get()
            && (eap.cstack_mut().cs_flags[idx as usize] & CSF_TRUE) != 0
            && (eap.cstack_mut().cs_flags[idx as usize] & CSF_FINALLY) == 0
        {
            rethrow = true;
        }
    }

    let u_idx = idx as usize;
    if (rethrow
        || (!skip
            && (eap.cstack_mut().cs_flags[u_idx] & CSF_FINALLY) == 0
            && eap.cstack_mut().cs_pending[u_idx] == 0))
        && dbg_check_skipped(eap)
        && input_state().got_int.get()
    {
        skip = true;
        let cstack = eap.cstack_mut();
        do_intthrow(cstack);
        rethrow = exc_state().did_throw.get() && (cstack.cs_flags[u_idx] & CSF_FINALLY) == 0;
    }

    {
        let cstack = eap.cstack_mut();
        if !skip {
            pending = i32::from(cstack.cs_pending[u_idx]);
            cstack.cs_pending[u_idx] = CSTP_NONE as u8;
            if pending == CSTP_RETURN {
                rettv = (&mut cstack.cs_rettv)[u_idx].take();
            } else if (pending & CSTP_THROW) != 0 {
                exc_state()
                    .current_exception
                    .set((&mut cstack.cs_exception)[u_idx].take());
            }
        }

        cleanup_conditionals(&mut *cstack, CSF_TRY | CSF_SILENT, true);

        if cstack.cs_idx >= 0 && (cstack.cs_flags[cstack.cs_idx as usize] & CSF_TRY) != 0 {
            cstack.cs_idx -= 1;
        }
        cstack.cs_trylevel -= 1;
    }

    if !skip {
        let report_val = if pending == CSTP_RETURN {
            PendingVal::Return(rettv.clone())
        } else if (pending & CSTP_THROW) != 0 {
            PendingVal::Throw(exc_state().current_exception.get().clone())
        } else {
            PendingVal::None
        };
        report_resume_pending(pending, report_val);
        match pending {
            CSTP_NONE => {}
            CSTP_CONTINUE => ex_continue(eap),
            CSTP_BREAK => ex_break(eap),
            CSTP_RETURN => {
                do_return(eap, false, false, rettv);
            }
            CSTP_FINISH => do_finish(eap, false),
            _ => {
                if (pending & CSTP_ERROR) != 0 {
                    msg_state().did_emsg.set(1);
                }
                if (pending & CSTP_INTERRUPT) != 0 {
                    input_state().got_int.set(true);
                }
                if (pending & CSTP_THROW) != 0 {
                    rethrow = true;
                }
            }
        }
    }

    if rethrow {
        do_throw(eap.cstack_mut());
    }
}

pub fn enter_cleanup(csp: &mut ExCleanup) {
    let pending = CSTP_NONE;

    if msg_state().did_emsg.get() != 0
        || input_state().got_int.get()
        || exc_state().did_throw.get()
        || exc_state().need_rethrow.get()
    {
        csp.pending = (if msg_state().did_emsg.get() != 0 {
            CSTP_ERROR
        } else {
            0
        }) | (if input_state().got_int.get() {
            CSTP_INTERRUPT
        } else {
            0
        }) | (if exc_state().did_throw.get() || exc_state().need_rethrow.get() {
            CSTP_THROW
        } else {
            0
        });

        if exc_state().did_throw.get() || exc_state().need_rethrow.get() {
            csp.exception = exc_state().current_exception.take();
        } else {
            csp.exception = None;
            if msg_state().did_emsg.get() != 0 {
                exc_state()
                    .force_abort
                    .set(exc_state().force_abort.get() | (CAUSE_ABORT.replace(false)));
            }
        }
        msg_state().did_emsg.set(0);
        input_state().got_int.set(false);
        exc_state().did_throw.set(false);
        exc_state().need_rethrow.set(false);

        report_make_pending(pending, PendingVal::Throw(csp.exception.clone()));
    } else {
        csp.pending = CSTP_NONE;
        csp.exception = None;
    }
}

pub fn leave_cleanup(csp: &mut ExCleanup) {
    let pending = csp.pending;
    if pending == CSTP_NONE {
        return;
    }

    if aborting() || exc_state().need_rethrow.get() {
        if (pending & CSTP_THROW) != 0 {
            discard_exception(csp.exception.take(), false);
        } else {
            report_discard_pending(pending, PendingVal::None);
        }

        if exc_state().has_msg_list() {
            free_global_msglist();
        }
    } else {
        if (pending & CSTP_THROW) != 0 {
            exc_state().current_exception.set(csp.exception.take());
        } else if (pending & CSTP_ERROR) != 0 {
            CAUSE_ABORT.set(exc_state().force_abort.get());
            exc_state().force_abort.set(false);
        }

        if (pending & CSTP_ERROR) != 0 {
            msg_state().did_emsg.set(1);
        }
        if (pending & CSTP_INTERRUPT) != 0 {
            input_state().got_int.set(true);
        }
        if (pending & CSTP_THROW) != 0 {
            exc_state().need_rethrow.set(true);
        }

        report_resume_pending(
            pending,
            if (pending & CSTP_THROW) != 0 {
                PendingVal::Throw(exc_state().current_exception.get().clone())
            } else {
                PendingVal::None
            },
        );
    }
}

pub fn cleanup_conditionals(cstack: &mut Cstack, searched_cond: i32, inclusive: bool) -> i32 {
    let mut idx = cstack.cs_idx;
    let mut stop = false;

    while idx >= 0 {
        let u_idx = idx as usize;
        if (cstack.cs_flags[u_idx] & CSF_TRY) != 0 {
            if msg_state().did_emsg.get() != 0
                || input_state().got_int.get()
                || (cstack.cs_flags[u_idx] & CSF_FINALLY) != 0
            {
                let pend = i32::from(cstack.cs_pending[u_idx]);
                match pend {
                    CSTP_NONE => {}
                    CSTP_CONTINUE | CSTP_BREAK | CSTP_FINISH => {
                        report_discard_pending(pend, PendingVal::None);
                        cstack.cs_pending[u_idx] = CSTP_NONE as u8;
                    }
                    CSTP_RETURN => {
                        report_discard_pending(
                            CSTP_RETURN,
                            PendingVal::Return(cstack.cs_rettv[u_idx].clone()),
                        );
                        discard_pending_return(&mut (&mut cstack.cs_rettv)[u_idx]);
                        cstack.cs_pending[u_idx] = CSTP_NONE as u8;
                    }
                    _ => {
                        if (cstack.cs_flags[u_idx] & CSF_FINALLY) != 0 {
                            if (pend & CSTP_THROW) != 0 && cstack.cs_exception[u_idx].is_some() {
                                discard_exception((&mut cstack.cs_exception)[u_idx].take(), false);
                            } else {
                                report_discard_pending(pend, PendingVal::None);
                            }
                            cstack.cs_pending[u_idx] = CSTP_NONE as u8;
                        }
                    }
                }
            }

            if (cstack.cs_flags[u_idx] & CSF_FINALLY) == 0 {
                if (cstack.cs_flags[u_idx] & CSF_ACTIVE) != 0
                    && (cstack.cs_flags[u_idx] & CSF_CAUGHT) != 0
                    && (cstack.cs_flags[u_idx] & CSF_FINISHED) == 0
                {
                    finish_exception((&mut cstack.cs_exception)[u_idx].take());
                    cstack.cs_flags[u_idx] |= CSF_FINISHED;
                }
                if (cstack.cs_flags[u_idx] & CSF_TRUE) != 0 {
                    if searched_cond == 0 && !inclusive {
                        break;
                    }
                    stop = true;
                }
            }
        }

        if (cstack.cs_flags[u_idx] & searched_cond) != 0 {
            if !inclusive {
                break;
            }
            stop = true;
        }
        cstack.cs_flags[u_idx] &= !CSF_ACTIVE;
        if stop && searched_cond != (CSF_TRY | CSF_SILENT) {
            break;
        }

        if (cstack.cs_flags[u_idx] & CSF_TRY) != 0 && (cstack.cs_flags[u_idx] & CSF_SILENT) != 0 {
            if let Some(saved) = cstack.cs_emsg_silent_list.pop() {
                msg_state().emsg_silent.set(saved);
            }
            cstack.cs_flags[u_idx] &= !CSF_SILENT;
        }
        if stop {
            break;
        }
        idx -= 1;
    }
    idx
}

fn get_end_emsg(cstack: &Cstack) -> &'static CStr {
    let fl = cstack.cs_flags[cstack.cs_idx as usize];
    if (fl & CSF_WHILE) != 0 {
        return gettext(E_ENDWHILE);
    }
    if (fl & CSF_FOR) != 0 {
        return gettext(E_ENDFOR);
    }
    gettext(E_ENDIF)
}

pub fn rewind_conditionals(cstack: &mut Cstack, idx: i32, cond_type: i32, cond_level: &mut i32) {
    while cstack.cs_idx > idx {
        let cur_idx = cstack.cs_idx as usize;
        if (cstack.cs_flags[cur_idx] & cond_type) != 0 {
            *cond_level -= 1;
        }
        if (cstack.cs_flags[cur_idx] & CSF_FOR) != 0 {
            (&mut cstack.cs_forinfo)[cur_idx] = None;
        }
        cstack.cs_idx -= 1;
    }
}

pub fn ex_endfunction(_eap: &mut Exarg) {
    semsg!(gettext(E_STR_NOT_INSIDE_FUNCTION), c":endfunction",);
}

pub fn has_loop_cmd(mut rem: &[u8]) -> bool {
    loop {
        let skip = rem
            .iter()
            .take_while(|&&b| matches!(b, b' ' | b'\t' | b':'))
            .count();
        rem = &rem[skip..];
        let len = modifier_len(rem);
        if len == 0 {
            break;
        }
        rem = &rem[(len as usize).min(rem.len())..];
    }
    rem.starts_with(b"wh") || rem.starts_with(b"for")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn do_errthrow_releases_msg_list_borrow_before_throw() {
        let _guard = crate::globals::TEST_GLOBAL_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        crate::runtime::estack_init();
        let saved_trylevel = exc_state().trylevel.replace(1);
        let saved_msg_list = exc_state().replace_msg_list(Some(Vec::new()));
        let saved_excp = exc_state().current_exception.take();

        let mut ignore = false;
        assert!(cause_errthrow(
            c"test error: foo",
            false,
            false,
            false,
            &mut ignore,
        ));
        assert!(exc_state().has_nonempty_msg_list());

        // Taking pending messages must drop the RefMut guard so subsequent
        // msg_list accesses (e.g. from verbose/UI callbacks during throw) succeed.
        do_errthrow(None, Some(c"test"));
        assert!(!exc_state().has_nonempty_msg_list());
        assert!(cause_errthrow(
            c"test error: follow-up",
            false,
            false,
            false,
            &mut ignore,
        ));
        free_global_msglist();

        discard_current_exception();
        exc_state().set_msg_list(saved_msg_list);
        exc_state().current_exception.set(saved_excp);
        exc_state().trylevel.set(saved_trylevel);
    }
}
