#![forbid(unsafe_code)]

//! Buffer file writing, encoding conversion, and backup management (`src/nvim/bufwrite.c`).

use crate::autocmd::{
    EVENT_BUFWRITECMD, EVENT_BUFWRITEPOST, EVENT_BUFWRITEPRE, EVENT_FILEAPPENDCMD,
    EVENT_FILEAPPENDPOST, EVENT_FILEAPPENDPRE, EVENT_FILEWRITECMD, EVENT_FILEWRITEPOST,
    EVENT_FILEWRITEPRE, EVENT_FILTERWRITEPOST, EVENT_FILTERWRITEPRE, apply_autocmds_exarg,
};
#[cfg(unix)]
use crate::buffer::buf_set_file_id;
use crate::buffer::{
    BF_NEW, BF_WRITE_MASK, Bufref, FileBuf, bt_nofilename, buf_get_changedtick, bufref_valid,
    set_bufref,
};
use crate::change::unchanged;
use crate::context::{CtxSwitch, ctx_restore, ctx_switch};
use crate::cursor::{CursorPos, Linenr};
use crate::dialog::ask_yesno;
use crate::drawscreen::status_redraw_all;
use crate::errors::*;
use crate::eval::vars::eval_charconvert;
use crate::event::r#loop::uv_strerror;
#[cfg(unix)]
use crate::event::r#loop::{uv_gid_t, uv_uid_t};
use crate::ex_cmds::check_secure;
use crate::ex_docmd::{CMOD_LOCKMARKS, Exarg, UNDO_HASH_SIZE};
use crate::ex_eval::{aborting, should_abort};
use crate::fileio::{
    EOL_DOS, EOL_UNIX, FIO_ENDIAN_L, FIO_LATIN1, FIO_NOCONVERT, FIO_UCS2, FIO_UCS4, FIO_UTF8,
    FIO_UTF16, K_SHM_OVER, WRITEBUFSIZE, add_quoted_fname, buf_store_file_info, filemess_bufwrite,
    fname_msg_id, get_fio_flags, match_file_list, modname, msg_add_fileformat, msg_add_lines,
    need_conversion, set_rw_fname, slow_io_ns, time_differs, vim_rename, vim_tempname, write_eintr,
};
#[cfg(not(windows))]
use crate::fileio::{getgid, getuid};
use crate::globals::IOSIZE;
use crate::globals::*;
use crate::mbyte::{FileIconv, IconvError, enc_canonize, utf_ptr2char, utf_ptr2len_len};
use crate::memline::{
    get_file_in_dir, make_percent_swname, ml_bytes_exceed, ml_preserve, ml_timestamp,
    with_ml_buf_bytes_with_nul,
};
use crate::message::{emsg, msg, msg_progress, msg_puts_hl, msg_with_id, semsg, set_keep_msg};
use crate::option::{copy_option_part, get_bkc_flags, get_fileformat_force, shortmess};
use crate::option_vars::*;
use crate::os::fs::{
    FileInfo, MAXPATHL, O_APPEND, O_CREAT, O_EXCL, O_NOFOLLOW, O_TRUNC, O_WRONLY, VimAcl, os_close,
    os_copy, os_copy_xattr, os_file_is_writable, os_fileinfo, os_fileinfo_hardlinks,
    os_fileinfo_id_equal, os_fileinfo_link, os_free_acl, os_fsync, os_get_acl, os_getperm,
    os_isdir, os_mkdir_recurse, os_nodetype, os_open, os_path_exists, os_remove, os_set_acl,
    os_setperm,
};
#[cfg(unix)]
use crate::os::fs::{os_chown, os_fchown, os_file_settime, os_fsetperm, s_isdir, s_isreg};
use crate::os::input::os_breakcheck;
use crate::os::time::os_hrtime;
use crate::path::{PathCmp, after_pathsep, path_equal, path_tail, path_try_shorten_fname};
use crate::sha256::ContextSha256;
use crate::strings::{format_to_buf, format_to_buf_add, gettext};
use crate::ui::{ui_busy_start, ui_busy_stop, ui_flush};
use crate::undo::{curbuf_is_changed_fn, u_unchanged, u_update_save_nr, u_write_undo};
use std::ffi::CStr;
use std::ptr;

use crate::api::private::helpers::HLF_E;
use crate::arglist::ML_EMPTY;
use crate::charset::EOL_MAC;
use crate::eval::typval::K_CALLBACK_NONE_CONST;
use crate::optionstr::{K_OPT_BKC_FLAG_AUTO, K_OPT_BKC_FLAG_YES};
#[cfg(windows)]
use crate::os::fs::NODE_OTHER;

const NL: u32 = b'\n' as u32;
const NL_CHAR: u8 = b'\n';
const CAR_CHAR: u8 = b'\r';

const ICONV_MULT: usize = 8;
const LARGE_WRITEBUFSIZE: usize = 64 * 1024;

pub(crate) const NODE_WRITABLE: i32 = 1;

#[cfg(unix)]
const K_OPT_BKC_FLAG_BREAKSYMLINK: u32 = 0x08;
#[cfg(unix)]
const K_OPT_BKC_FLAG_BREAKHARDLINK: u32 = 0x10;

const K_CPO_FNAMEAPP: i32 = b'P' as i32;
const K_CPO_FNAMEW: i32 = b'F' as i32;
const K_CPO_FWRITE: i32 = b'W' as i32;
const K_CPO_KEEPRO: i32 = b'Z' as i32;
const K_CPO_PLUS: i32 = b'+' as i32;

const K_SHM_WRI: i32 = b'w' as i32;
const K_SHM_WRITE: i32 = b'W' as i32;

const UV_FS_COPYFILE_FICLONE: i32 = 0x0002;

use crate::os::fs::UV_ENOTSUP;

struct BwError {
    num: Option<&'static CStr>,
    msg: Option<std::ffi::CString>,
    arg: i32,
}

struct BwInfo {
    bw_fd: i32,
    bw_buf: Vec<u8>,
    /// Number of bytes at the start of `bw_buf` waiting to be written.
    bw_len: usize,
    bw_flags: i32,
    bw_conv_buf: Vec<u8>,
    bw_conv_error: i32,
    bw_conv_error_lnum: Linenr,
    bw_start_lnum: Linenr,
    encoder: Option<FileIconv>,
}

/// Convert a Unicode character to bytes.
fn ucs2bytes(mut c: u32, out: &mut [u8], pos: &mut usize, flags: i32) -> bool {
    let mut p = *pos;
    let mut error = false;

    if (flags & FIO_UCS4) != 0 {
        if (flags & FIO_ENDIAN_L) != 0 {
            out[p] = c as u8;
            out[p + 1] = (c >> 8) as u8;
            out[p + 2] = (c >> 16) as u8;
            out[p + 3] = (c >> 24) as u8;
        } else {
            out[p] = (c >> 24) as u8;
            out[p + 1] = (c >> 16) as u8;
            out[p + 2] = (c >> 8) as u8;
            out[p + 3] = c as u8;
        }
        p += 4;
    } else if (flags & (FIO_UCS2 | FIO_UTF16)) != 0 {
        if c >= 0x10000 {
            if (flags & FIO_UTF16) != 0 {
                c -= 0x10000;
                if c >= 0x100000 {
                    error = true;
                }
                let cc = ((c >> 10) & 0x3ff) + 0xd800;
                if (flags & FIO_ENDIAN_L) != 0 {
                    out[p] = cc as u8;
                    out[p + 1] = (cc >> 8) as u8;
                } else {
                    out[p] = (cc >> 8) as u8;
                    out[p + 1] = cc as u8;
                }
                p += 2;
                c = (c & 0x3ff) + 0xdc00;
            } else {
                error = true;
            }
        }
        if (flags & FIO_ENDIAN_L) != 0 {
            out[p] = c as u8;
            out[p + 1] = (c >> 8) as u8;
        } else {
            out[p] = (c >> 8) as u8;
            out[p + 1] = c as u8;
        }
        p += 2;
    } else if c >= 0x100 {
        error = true;
        out[p] = 0xbf;
        p += 1;
    } else {
        out[p] = c as u8;
        p += 1;
    }

    *pos = p;
    error
}

/// Where `buf_write_convert` left the bytes to write.
#[derive(Clone, Copy)]
enum Staged {
    /// The first `n` bytes of `bw_buf`.
    WriteBuf(usize),
    /// The first `n` bytes of `bw_conv_buf`.
    ConvBuf(usize),
}

impl BwInfo {
    fn staged(&self, staged: Staged) -> &[u8] {
        match staged {
            Staged::WriteBuf(n) => &self.bw_buf[..n],
            Staged::ConvBuf(n) => &self.bw_conv_buf[..n],
        }
    }

    /// Appends as much of a line's text to `bw_buf` as fits, writing NL as NUL
    /// and, for 'fileformat' "mac", CR as NL. Returns the number of bytes
    /// appended.
    fn append_text(&mut self, text: &[u8], mac: bool) -> usize {
        let start = self.bw_len;
        let n = text.len().min(self.bw_buf.len() - start);
        let pairs = self.bw_buf[start..start + n].iter_mut().zip(&text[..n]);
        if mac {
            for (out, &c) in pairs {
                *out = match c {
                    NL_CHAR => 0,
                    CAR_CHAR => NL_CHAR,
                    c => c,
                };
            }
        } else {
            for (out, &c) in pairs {
                *out = if c == NL_CHAR { 0 } else { c };
            }
        }
        self.bw_len += n;
        n
    }

    fn push(&mut self, byte: u8) {
        self.bw_buf[self.bw_len] = byte;
        self.bw_len += 1;
    }

    fn is_full(&self) -> bool {
        self.bw_len == self.bw_buf.len()
    }
}

/// Converts the first `len` bytes of `bw_buf` into `bw_conv_buf` with iconv.
///
/// See `buf_write_convert` for the result.
fn buf_write_convert_with_iconv(ip: &mut BwInfo, len: usize) -> Option<(usize, Staged)> {
    let conv_buflen = ip.bw_conv_buf.len();
    let mut from: &[u8] = &ip.bw_buf[..len];
    let mut to: &mut [u8] = &mut ip.bw_conv_buf[..];

    if !matches!(
        ip.encoder.as_mut()?.convert(&mut from, &mut to),
        Ok(()) | Err(IconvError::Incomplete)
    ) {
        ip.bw_conv_error = 1;
        return None;
    }

    Some((len - from.len(), Staged::ConvBuf(conv_buflen - to.len())))
}

/// Converts the first `len` bytes of `bw_buf` from UTF-8 to 'fileencoding'.
///
/// Returns how many of those bytes were consumed, which is fewer than `len`
/// when they end with an incomplete character, and where the converted bytes
/// are. Returns `None` when iconv fails.
fn buf_write_convert(ip: &mut BwInfo, len: usize) -> Option<(usize, Staged)> {
    let flags = ip.bw_flags;
    if (flags & (FIO_UCS4 | FIO_UTF16 | FIO_UCS2 | FIO_LATIN1)) == 0 {
        // iconv is only opened for an encoding without a built-in conversion.
        return if ip.encoder.is_none() {
            Some((len, Staged::WriteBuf(len)))
        } else {
            buf_write_convert_with_iconv(ip, len)
        };
    }

    // Select the output once, rather than checking encoding flags for every
    // character. Other flag bits cannot affect a Latin-1 byte.
    if (flags & (FIO_UCS4 | FIO_UTF16 | FIO_UCS2 | FIO_LATIN1)) == FIO_LATIN1 {
        if ip.bw_buf[..len].is_ascii() {
            // ASCII already has its Latin-1 representation.
            ip.bw_start_lnum +=
                ip.bw_buf[..len].iter().filter(|&&b| b == NL_CHAR).count() as Linenr;
            return Some((len, Staged::WriteBuf(len)));
        }
        return buf_write_convert_builtin::<true>(ip, len, FIO_LATIN1);
    }
    if (flags & FIO_LATIN1) != 0 {
        // Preserve the original flag precedence even for combined targets.
        buf_write_convert_builtin::<true>(ip, len, flags)
    } else {
        buf_write_convert_builtin::<false>(ip, len, flags)
    }
}

#[inline(always)]
fn buf_write_convert_builtin<const LATIN1: bool>(
    ip: &mut BwInfo,
    len: usize,
    flags: i32,
) -> Option<(usize, Staged)> {
    let conv_buflen = ip.bw_conv_buf.len();
    let mut out = 0usize;
    let mut consumed = 0usize;
    while consumed < len {
        let pending = &ip.bw_buf[consumed..len];
        let n = utf_ptr2len_len(pending);
        if n > pending.len() {
            // Keep an incomplete character for the next call.
            break;
        }
        let c: u32 = if n > 1 {
            utf_ptr2char(&pending[..n]) as u32
        } else {
            u32::from(pending[0])
        };

        if !LATIN1 {
            let need = if (flags & FIO_UCS4) != 0 || ((flags & FIO_UTF16) != 0 && c >= 0x10000) {
                4
            } else {
                2
            };
            if out + need > conv_buflen {
                break;
            }
        }

        let err = if LATIN1 {
            ucs2bytes(c, &mut ip.bw_buf, &mut out, flags)
        } else {
            ucs2bytes(c, &mut ip.bw_conv_buf, &mut out, flags)
        };
        if err && ip.bw_conv_error == 0 {
            ip.bw_conv_error = 1;
            ip.bw_conv_error_lnum = ip.bw_start_lnum;
        }
        if c == NL {
            ip.bw_start_lnum += 1;
        }
        consumed += n;
    }

    let staged = if LATIN1 {
        Staged::WriteBuf(out)
    } else {
        Staged::ConvBuf(out)
    };
    Some((consumed, staged))
}

/// Writes the pending bytes of `bw_buf`, converted to 'fileencoding' unless
/// `FIO_NOCONVERT` is set, and moves any bytes it could not convert yet to the
/// start of `bw_buf`.
///
/// Returns how many pending bytes were consumed, or `None` on failure.
fn buf_write_bytes(ip: &mut BwInfo) -> Option<usize> {
    let len = ip.bw_len;
    let (consumed, staged) = if (ip.bw_flags & FIO_NOCONVERT) != 0 {
        (len, Staged::WriteBuf(len))
    } else {
        buf_write_convert(ip, len)?
    };
    if consumed == 0 && len == ip.bw_buf.len() {
        // A full buffer holds complete characters; converting none of them
        // would stall the write.
        ip.bw_conv_error = 1;
        return None;
    }
    ip.bw_len = len - consumed;

    if ip.bw_fd >= 0 {
        let out = ip.staged(staged);
        if usize::try_from(write_eintr(ip.bw_fd, out)).ok() != Some(out.len()) {
            return None;
        }
    }

    ip.bw_buf.copy_within(consumed..len, 0);
    Some(consumed)
}

/// Asks before overwriting a file changed since it was read. Missing file
/// info counts as a change.
fn check_mtime(buf: &FileBuf, file_info: Option<&FileInfo>) -> bool {
    if buf.b_mtime_read.get() != 0
        && file_info.is_none_or(|file_info| {
            time_differs(file_info, buf.b_mtime_read.get(), buf.b_mtime_read_ns.get())
        })
    {
        msg_state().msg_scroll.set(1);
        msg_state().msg_silent.set(0);
        msg(
            gettext(c"WARNING: The file has been changed since reading it!!!"),
            HLF_E,
        );
        if ask_yesno(gettext(c"Do you really want to write to it")) == b'n' as i32 {
            return false;
        }
        msg_state().msg_scroll.set(0);
    }
    true
}

fn make_bom(buf_in: &mut [u8], name: &CStr) -> usize {
    let flags = get_fio_flags(Some(name));

    if flags == FIO_LATIN1 || flags == 0 {
        return 0;
    }
    if flags == FIO_UTF8 {
        buf_in[0] = 0xef;
        buf_in[1] = 0xbb;
        buf_in[2] = 0xbf;
        return 3;
    }
    let mut pos = 0usize;
    let _ = ucs2bytes(0xfeff, buf_in, &mut pos, flags);
    pos
}

struct BufWriteNames {
    fname: Option<std::ffi::CString>,
    sfname: Option<std::ffi::CString>,
    ffname: Option<std::ffi::CString>,
    buf_ffname: bool,
    buf_sfname: bool,
    buf_fname_f: bool,
    buf_fname_s: bool,
}

fn autocmd_write_name<'a>(
    ctx: &CtxSwitch,
    name: Option<&'a CStr>,
    full: Option<&'a CStr>,
) -> Option<&'a CStr> {
    if ctx.cs_entered_dir.is_some()
        && let Some(full) = full
        && let Some(short) = path_try_shorten_fname(Some(full.to_bytes()))
    {
        return Some(&full[full.to_bytes().len() - short.len()..]);
    }
    name
}

fn buf_write_do_autocmds(
    bufref: &mut Bufref,
    names: &mut BufWriteNames,
    start: Linenr,
    endp: &mut Linenr,
    eap: Option<&Exarg>,
    append: bool,
    filtering: bool,
    reset_changed: bool,
    overwriting: bool,
    whole: bool,
    orig_start: CursorPos,
    orig_end: CursorPos,
) -> Option<bool> {
    let mut buf = bufref.br_buf.clone();
    let old_line_count = buf.b_ml.ml_line_count.get();
    let msg_save = msg_state().msg_scroll.get();

    let mut aco: CtxSwitch = CtxSwitch::new();
    let mut did_cmd = false;
    let mut nofile_err = false;
    let empty_memline = buf.b_ml.ml_mfp.borrow().is_none();

    let _ = ctx_switch(&mut aco, None, None, buf.opt(), 0);
    set_bufref(bufref, buf.opt());

    let sfname_opt = autocmd_write_name(&aco, names.sfname.as_deref(), names.ffname.as_deref());
    if append {
        did_cmd = apply_autocmds_exarg(
            EVENT_FILEAPPENDCMD,
            sfname_opt,
            sfname_opt,
            false,
            curbuf_opt().as_deref(),
            eap,
        );
        if !did_cmd {
            if overwriting && bt_nofilename(Some(&crate::globals::curbuf())) {
                nofile_err = true;
            } else {
                let _ = apply_autocmds_exarg(
                    EVENT_FILEAPPENDPRE,
                    sfname_opt,
                    sfname_opt,
                    false,
                    curbuf_opt().as_deref(),
                    eap,
                );
            }
        }
    } else if filtering {
        let _ = apply_autocmds_exarg(
            EVENT_FILTERWRITEPRE,
            None,
            sfname_opt,
            false,
            curbuf_opt().as_deref(),
            eap,
        );
    } else if reset_changed && whole {
        let was_changed = curbuf_is_changed_fn();
        did_cmd = apply_autocmds_exarg(
            EVENT_BUFWRITECMD,
            sfname_opt,
            sfname_opt,
            false,
            curbuf_opt().as_deref(),
            eap,
        );
        if did_cmd {
            if was_changed && !curbuf_is_changed_fn() {
                u_unchanged(&curbuf());
                u_update_save_nr(&curbuf());
            }
        } else if overwriting && bt_nofilename(Some(&crate::globals::curbuf())) {
            nofile_err = true;
        } else {
            let _ = apply_autocmds_exarg(
                EVENT_BUFWRITEPRE,
                sfname_opt,
                sfname_opt,
                false,
                curbuf_opt().as_deref(),
                eap,
            );
        }
    } else {
        did_cmd = apply_autocmds_exarg(
            EVENT_FILEWRITECMD,
            sfname_opt,
            sfname_opt,
            false,
            curbuf_opt().as_deref(),
            eap,
        );
        if !did_cmd {
            if overwriting && bt_nofilename(Some(&crate::globals::curbuf())) {
                nofile_err = true;
            } else {
                let _ = apply_autocmds_exarg(
                    EVENT_FILEWRITEPRE,
                    sfname_opt,
                    sfname_opt,
                    false,
                    curbuf_opt().as_deref(),
                    eap,
                );
            }
        }
    }

    ctx_restore(&mut aco);

    if !bufref_valid(Some(bufref)) {
        buf = crate::globals::BufPtr::NULL;
        bufref.br_buf = crate::globals::BufPtr::NULL;
    }
    if buf.is_null()
        || (buf.b_ml.ml_mfp.borrow().is_none() && !empty_memline)
        || did_cmd
        || nofile_err
        || aborting()
    {
        if let Some(b) = buf.opt()
            && (cmdline_state().cmod_flags() & CMOD_LOCKMARKS) != 0
        {
            b.b_op_start.set(orig_start);
            b.b_op_end.set(orig_end);
        }

        msg_state()
            .no_wait_return
            .set(msg_state().no_wait_return.get() - (1));
        msg_state().msg_scroll.set(msg_save);
        if nofile_err {
            let _ = semsg!(
                gettext(c"E676: No matching autocommands for buftype=%s buffer"),
                &curbuf().b_p_bt,
            );
        }

        if nofile_err || aborting() {
            return Some(false);
        }
        if did_cmd {
            let Some(b) = buf.opt() else {
                return Some(true);
            };
            if overwriting {
                ml_timestamp(b);
                if append {
                    b.b_flags.set(b.b_flags.get() & (!BF_NEW));
                } else {
                    b.b_flags.set(b.b_flags.get() & (!BF_WRITE_MASK));
                }
            }
            if reset_changed
                && b.b_changed.get() != 0
                && !append
                && (overwriting
                    || crate::strings::vim_haschr(&opt_vars().p_cpo.as_cstr(), K_CPO_PLUS))
            {
                return Some(false);
            }
            return Some(true);
        }
        if !aborting() {
            emsg(gettext(
                c"E203: Autocommands deleted or unloaded buffer to be written",
            ));
        }
        return Some(false);
    }

    let b = buf.borrow();
    if b.b_ml.ml_line_count.get() != old_line_count {
        if whole {
            *endp = b.b_ml.ml_line_count.get();
        } else if b.b_ml.ml_line_count.get() > old_line_count {
            *endp += b.b_ml.ml_line_count.get() - old_line_count;
        } else {
            *endp -= old_line_count - b.b_ml.ml_line_count.get();
            if *endp < start {
                msg_state()
                    .no_wait_return
                    .set(msg_state().no_wait_return.get() - (1));
                msg_state().msg_scroll.set(msg_save);
                emsg(gettext(
                    c"E204: Autocommand changed number of lines in unexpected way",
                ));
                return Some(false);
            }
        }
    }

    // If buffer was renamed, write to its new name. If ":0file" unnamed it, write to old name.
    if names.buf_ffname
        && let Some(new_ffname) = b.b_ffname.get()
    {
        names.ffname = Some(CStr::to_owned(&new_ffname));
    }
    if names.buf_sfname
        && let Some(new_fname) = b.fname_opt()
    {
        names.sfname = Some(CStr::to_owned(&new_fname));
    }
    if names.buf_fname_f
        && let Some(new_ffname) = b.b_ffname.get()
    {
        names.fname = Some(CStr::to_owned(&new_ffname));
    }
    if names.buf_fname_s
        && let Some(new_fname) = b.fname_opt()
    {
        names.fname = Some(CStr::to_owned(&new_fname));
    }
    None
}

fn buf_write_do_post_autocmds(
    buf: &FileBuf,
    fname: Option<&CStr>,
    ffname: Option<&CStr>,
    eap: Option<&Exarg>,
    append: bool,
    filtering: bool,
    reset_changed: bool,
    whole: bool,
) {
    let mut aco: CtxSwitch = CtxSwitch::new();
    curbuf().b_no_eol_lnum.set(0);

    let _ = ctx_switch(&mut aco, None, None, Some(buf), 0);

    let fname_opt = autocmd_write_name(&aco, fname, ffname);
    if append {
        let _ = apply_autocmds_exarg(
            EVENT_FILEAPPENDPOST,
            fname_opt,
            fname_opt,
            false,
            curbuf_opt().as_deref(),
            eap,
        );
    } else if filtering {
        let _ = apply_autocmds_exarg(
            EVENT_FILTERWRITEPOST,
            None,
            fname_opt,
            false,
            curbuf_opt().as_deref(),
            eap,
        );
    } else if reset_changed && whole {
        let _ = apply_autocmds_exarg(
            EVENT_BUFWRITEPOST,
            fname_opt,
            fname_opt,
            false,
            curbuf_opt().as_deref(),
            eap,
        );
    } else {
        let _ = apply_autocmds_exarg(
            EVENT_FILEWRITEPOST,
            fname_opt,
            fname_opt,
            false,
            curbuf_opt().as_deref(),
            eap,
        );
    }

    ctx_restore(&mut aco);
}

#[inline]
fn set_err_num(num: &'static CStr, msg: &CStr) -> BwError {
    BwError {
        num: Some(num),
        msg: Some(msg.to_owned()),
        arg: 0,
    }
}

#[inline]
fn set_err(msg: Option<&CStr>) -> BwError {
    BwError {
        num: None,
        msg: msg.map(CStr::to_owned),
        arg: 0,
    }
}

#[inline]
fn set_err_arg(msg: &CStr, arg: i32) -> BwError {
    BwError {
        num: None,
        msg: Some(msg.to_owned()),
        arg,
    }
}

fn emit_err(e: &mut BwError, iobuff: &[u8], msg_id: Option<&CStr>) {
    let mut errmsg = [0u8; IOSIZE];
    let msg_cstr = e.msg.as_deref().unwrap_or(c"");
    if let Some(num) = e.num {
        if e.arg != 0 {
            let _ = format_to_buf!(
                &mut errmsg,
                c"%s: %s%s: %s",
                num,
                iobuff,
                msg_cstr,
                uv_strerror(e.arg),
            );
        } else {
            let _ = format_to_buf!(&mut errmsg, c"%s: %s%s", num, iobuff, msg_cstr);
        }
    } else if e.arg != 0 {
        let _ = format_to_buf!(&mut errmsg, msg_cstr, uv_strerror(e.arg));
    } else {
        crate::memory::copy_bytes_to_c_buf(&mut errmsg, msg_cstr.to_bytes());
    }

    if let Some(id) = msg_id {
        let _ = msg_progress(
            Some(&mut errmsg),
            id,
            c"failed",
            -1,
            HLF_E,
            false,
            false,
            true,
        );
    } else {
        emsg(crate::memory::bytes_as_cstr(&errmsg));
    }
    e.msg = None;
}

/// What [`get_fileinfo`] found at the write target.
#[derive(Default)]
struct WriteTarget {
    /// The existing file's info, if read. Windows reads it only when
    /// overwriting.
    file_info: Option<FileInfo>,
    /// Permissions of an existing regular file.
    perm: Option<i32>,
    /// The target is a writable device.
    device: bool,
    /// The existing file is not writable.
    readonly: bool,
}

impl WriteTarget {
    /// Whether the write creates the file. Writing to a device counts too.
    fn is_new(&self) -> bool {
        self.perm.is_none()
    }
}

fn read_file_info(fname: &CStr) -> Option<FileInfo> {
    let mut file_info = FileInfo::new();
    os_fileinfo(fname, &mut file_info).then_some(file_info)
}

#[cfg(not(windows))]
fn get_fileinfo_os(fname: Option<&CStr>, _overwriting: bool) -> Result<WriteTarget, BwError> {
    let fname = fname.unwrap_or(c"");
    let Some(file_info) = read_file_info(fname) else {
        return Ok(WriteTarget::default());
    };
    let mode = file_info.stat.st_mode;
    if s_isreg(mode) {
        Ok(WriteTarget {
            file_info: Some(file_info),
            perm: Some(mode as i32),
            ..WriteTarget::default()
        })
    } else if s_isdir(mode) {
        Err(set_err_num(c"E502", gettext(c"is a directory")))
    } else if os_nodetype(fname) != NODE_WRITABLE {
        Err(set_err_num(
            c"E503",
            gettext(c"is not a file or writable device"),
        ))
    } else {
        Ok(WriteTarget {
            file_info: Some(file_info),
            device: true,
            ..WriteTarget::default()
        })
    }
}

#[cfg(windows)]
fn get_fileinfo_os(fname: Option<&CStr>, overwriting: bool) -> Result<WriteTarget, BwError> {
    let (fname, nodetype) = match fname.map(|f| (f, os_nodetype(f))) {
        Some((f, nodetype)) if nodetype != NODE_OTHER => (f, nodetype),
        _ => {
            return Err(set_err_num(
                c"E503",
                gettext(c"is not a file or writable device"),
            ));
        }
    };
    if nodetype == NODE_WRITABLE {
        return Ok(WriteTarget {
            device: true,
            ..WriteTarget::default()
        });
    }
    let perm = Some(os_getperm(fname)).filter(|&perm| perm >= 0);
    if perm.is_some() && os_isdir(fname) {
        return Err(set_err_num(c"E502", gettext(c"is a directory")));
    }
    Ok(WriteTarget {
        file_info: overwriting.then(|| read_file_info(fname)).flatten(),
        perm,
        ..WriteTarget::default()
    })
}

fn get_fileinfo(
    buf: &FileBuf,
    fname: Option<&CStr>,
    overwriting: bool,
    forceit: bool,
) -> Result<WriteTarget, BwError> {
    let mut target = get_fileinfo_os(fname, overwriting)?;
    if target.is_new() {
        return Ok(target);
    }

    target.readonly = os_file_is_writable(fname.unwrap_or(c"")) == 0;
    if !forceit && target.readonly {
        return Err(
            if crate::strings::vim_haschr(&opt_vars().p_cpo.as_cstr(), K_CPO_FWRITE) {
                set_err_num(
                    c"E504",
                    gettext(c"is read-only (cannot override: \"W\" in 'cpoptions')"),
                )
            } else {
                set_err_num(c"E505", gettext(c"is read-only (add ! to override)"))
            },
        );
    }

    // Declining to overwrite a changed file aborts without an error.
    if overwriting && !forceit && !check_mtime(buf, target.file_info.as_ref()) {
        return Err(set_err(None));
    }
    Ok(target)
}

pub fn buf_get_backup_name(
    fname: &CStr,
    dirp: &mut &CStr,
    no_prepend_dot: bool,
    backup_ext: &CStr,
) -> Option<std::ffi::CString> {
    let fname_opt = Some(fname);
    let mut backup: Option<std::ffi::CString> = None;
    let mut dirp_bytes = dirp.to_bytes();
    let old_len = dirp_bytes.len();
    let mut iobuff = [0u8; IOSIZE];
    let dir_len = copy_option_part(&mut dirp_bytes, &mut iobuff, c",");
    *dirp = crate::memory::CStrSubslice::advance(*dirp, old_len - dirp_bytes.len());
    let iobuff_cstr = crate::memory::bytes_as_cstr(&iobuff);
    if dirp.to_bytes().is_empty() && !os_isdir(iobuff_cstr) {
        let mut failed_dir: Option<std::ffi::CString> = None;
        let ret = os_mkdir_recurse(iobuff_cstr, 0o755, &mut failed_dir, None);
        if ret != 0 {
            let _ = semsg!(
                gettext(c"E303: Unable to create directory \"%s\" for backup file: %s",),
                failed_dir.as_deref().unwrap_or(c""),
                uv_strerror(ret),
            );
        }
    }
    if dir_len > 1
        && after_pathsep(&iobuff[..dir_len])
        && iobuff[dir_len - 1] == iobuff[dir_len - 2]
        && let Some(swname) = make_percent_swname(&iobuff[..dir_len - 1], fname_opt)
    {
        backup = modname(Some(&swname), backup_ext, no_prepend_dot);
    }
    if backup.is_none()
        && let Some(rootname) = get_file_in_dir(fname_opt, iobuff_cstr)
    {
        backup = modname(Some(&rootname), backup_ext, no_prepend_dot);
    }
    backup
}

fn buf_write_make_backup(
    fname_cstr: &CStr,
    append: bool,
    file_info_old: Option<&FileInfo>,
    acl: VimAcl,
    perm: i32,
    bkc: u32,
    file_readonly: bool,
    forceit: bool,
    backup_copyp: &mut bool,
    backupp: &mut Option<std::ffi::CString>,
    err: &mut BwError,
) -> bool {
    let mut file_info = FileInfo::new();
    let no_prepend_dot = false;

    if (bkc & K_OPT_BKC_FLAG_YES) != 0 || append {
        *backup_copyp = true;
    } else if (bkc & K_OPT_BKC_FLAG_AUTO) != 0 {
        // Only the examined file at "fname", without other links, may be
        // renamed.
        if let Some(old) = file_info_old
            && os_fileinfo_hardlinks(old) <= 1
            && os_fileinfo_link(fname_cstr, &mut file_info)
            && os_fileinfo_id_equal(&file_info, old)
        {
            let fname_bytes = fname_cstr.to_bytes();
            let dirlen = fname_bytes.len() - path_tail(fname_bytes).len();
            assert!(dirlen < MAXPATHL);
            let mut tmp_fname = [0u8; MAXPATHL];
            tmp_fname[..dirlen].copy_from_slice(&fname_bytes[..dirlen]);
            let mut i: i32 = 4913;
            loop {
                let suffix = format!(".{i}.swp\0");
                tmp_fname[dirlen..dirlen + suffix.len()].copy_from_slice(suffix.as_bytes());
                if !os_fileinfo_link(crate::memory::bytes_as_cstr(&tmp_fname), &mut file_info) {
                    break;
                }
                i += 123;
            }
            let fd = os_open(
                crate::memory::bytes_as_cstr(&tmp_fname),
                O_CREAT | O_WRONLY | O_EXCL | O_NOFOLLOW,
                perm,
            );
            if fd < 0 {
                *backup_copyp = true;
            } else {
                #[cfg(not(windows))]
                {
                    let _ = os_fchown(fd, old.stat.st_uid as uv_uid_t, old.stat.st_gid as uv_gid_t);
                    let _ = os_fsetperm(fd, perm);
                    if !os_fileinfo(crate::memory::bytes_as_cstr(&tmp_fname), &mut file_info)
                        || file_info.stat.st_uid != old.stat.st_uid
                        || file_info.stat.st_gid != old.stat.st_gid
                        || (file_info.stat.st_mode as i32) != perm
                    {
                        *backup_copyp = true;
                    }
                }
                os_close(fd);
                let _ = os_remove(crate::memory::bytes_as_cstr(&tmp_fname));
            }
        } else {
            *backup_copyp = true;
        }
    }

    #[cfg(not(windows))]
    if (bkc & (K_OPT_BKC_FLAG_BREAKSYMLINK | K_OPT_BKC_FLAG_BREAKHARDLINK)) != 0 {
        let file_info_link_ok = os_fileinfo_link(fname_cstr, &mut file_info);
        if (bkc & K_OPT_BKC_FLAG_BREAKSYMLINK) != 0
            && file_info_link_ok
            && file_info_old.is_none_or(|old| !os_fileinfo_id_equal(&file_info, old))
        {
            *backup_copyp = false;
        }
        if (bkc & K_OPT_BKC_FLAG_BREAKHARDLINK) != 0
            && file_info_old.is_some_and(|old| {
                os_fileinfo_hardlinks(old) > 1
                    && (!file_info_link_ok || os_fileinfo_id_equal(&file_info, old))
            })
        {
            *backup_copyp = false;
        }
    }

    let p_bex = opt_vars().p_bex.to_owned();
    let backup_ext_cstr = if p_bex.is_empty() {
        c".bak"
    } else {
        p_bex.as_c_str()
    };

    if *backup_copyp {
        let mut some_error = false;
        let p_bdir = opt_vars().p_bdir.to_owned();
        let mut dirp = p_bdir.as_c_str();
        'nobackup: {
            while !dirp.to_bytes().is_empty() {
                *backupp =
                    buf_get_backup_name(fname_cstr, &mut dirp, no_prepend_dot, backup_ext_cstr);
                let Some(bk_cstr) = backupp.take() else {
                    some_error = true;
                    break 'nobackup;
                };
                let mut bk_vec: Vec<u8> = bk_cstr.into_bytes_with_nul();
                let mut keep_bk = true;

                let mut file_info_new = FileInfo::new();
                if os_fileinfo(crate::memory::bytes_as_cstr(&bk_vec), &mut file_info_new) {
                    if file_info_old.is_some_and(|old| os_fileinfo_id_equal(&file_info_new, old)) {
                        keep_bk = false;
                    } else if !opt_vars().p_bk.get() {
                        let blen = crate::memory::bytes_until_nul(&bk_vec).len();
                        let extlen = backup_ext_cstr.to_bytes().len();
                        let wp_idx = if blen > extlen + 1 {
                            blen - 1 - extlen
                        } else {
                            0
                        };
                        bk_vec[wp_idx] = b'z';
                        while bk_vec[wp_idx] > b'a'
                            && os_fileinfo(
                                crate::memory::bytes_as_cstr(&bk_vec),
                                &mut file_info_new,
                            )
                        {
                            bk_vec[wp_idx] -= 1;
                        }
                        if bk_vec[wp_idx] == b'a' {
                            keep_bk = false;
                        }
                    }
                }

                if keep_bk {
                    let bk_cstr = crate::memory::bytes_as_cstr(&bk_vec);
                    let _ = os_remove(bk_cstr);
                    if os_copy(fname_cstr, bk_cstr, UV_FS_COPYFILE_FICLONE) != 0 {
                        *err = set_err(Some(gettext(
                            c"E509: Cannot create backup file (add ! to override)",
                        )));
                        continue;
                    }

                    let _ = os_setperm(bk_cstr, perm & 0o777);

                    #[cfg(not(windows))]
                    if let Some(old) = file_info_old {
                        if file_info_new.stat.st_gid != old.stat.st_gid
                            && os_chown(bk_cstr, u32::MAX as uv_uid_t, old.stat.st_gid as uv_gid_t)
                                != 0
                        {
                            let _ = os_setperm(bk_cstr, (perm & 0o707) | ((perm & 0o7) << 3));
                        }
                        let _ = os_file_settime(
                            bk_cstr,
                            old.stat.st_atim.tv_sec as f64,
                            old.stat.st_mtim.tv_sec as f64,
                        );
                    }

                    os_set_acl(bk_cstr, acl);
                    os_copy_xattr(Some(fname_cstr), Some(bk_cstr));
                    *backupp = Some(bk_cstr.to_owned());
                    *err = set_err(None);
                    break;
                }
            }
        }

        if backupp.is_none() && err.msg.is_none() {
            *err = set_err(Some(gettext(
                c"E509: Cannot create backup file (add ! to override)",
            )));
        }
        if (some_error || err.msg.is_some()) && !forceit {
            return false;
        }
        *err = set_err(None);
    } else {
        if file_readonly && crate::strings::vim_haschr(&opt_vars().p_cpo.as_cstr(), K_CPO_FWRITE) {
            *err = set_err_num(
                c"E504",
                gettext(c"is read-only (cannot override: \"W\" in 'cpoptions')"),
            );
            return false;
        }

        let p_bdir = opt_vars().p_bdir.to_owned();
        let mut dirp = p_bdir.as_c_str();
        while !dirp.to_bytes().is_empty() {
            *backupp = buf_get_backup_name(fname_cstr, &mut dirp, no_prepend_dot, backup_ext_cstr);
            if let Some(bk_cstr) = backupp.take() {
                let mut bk_vec: Vec<u8> = bk_cstr.into_bytes_with_nul();
                let mut keep_bk = true;
                if !opt_vars().p_bk.get() && os_path_exists(crate::memory::bytes_as_cstr(&bk_vec)) {
                    let blen = crate::memory::bytes_until_nul(&bk_vec).len();
                    let extlen = backup_ext_cstr.to_bytes().len();
                    let p_idx = if blen > extlen + 1 {
                        blen - 1 - extlen
                    } else {
                        0
                    };
                    bk_vec[p_idx] = b'z';
                    while bk_vec[p_idx] > b'a'
                        && os_path_exists(crate::memory::bytes_as_cstr(&bk_vec))
                    {
                        bk_vec[p_idx] -= 1;
                    }
                    if bk_vec[p_idx] == b'a' {
                        keep_bk = false;
                    }
                }
                if keep_bk && vim_rename(fname_cstr, crate::memory::bytes_as_cstr(&bk_vec)) {
                    *backupp = Some(crate::memory::cstring_until_nul(&bk_vec));
                    break;
                }
            }
        }
        if backupp.is_none() && !forceit {
            *err = set_err(Some(gettext(
                c"E510: Can't make backup file (add ! to override)",
            )));
            return false;
        }
    }
    true
}

fn write_buf_size(converted: bool, device: bool, filtering: bool, large_buffer: bool) -> usize {
    if !converted && !device && !filtering && large_buffer {
        LARGE_WRITEBUFSIZE
    } else {
        WRITEBUFSIZE
    }
}

/// Write to file `fname` lines `start` through `end`.
pub fn buf_write(
    buf_arg: &FileBuf,
    fname_arg: Option<&CStr>,
    sfname_arg: Option<&CStr>,
    mut start: Linenr,
    mut end: Linenr,
    eap: Option<&Exarg>,
    append: bool,
    forceit: bool,
    reset_changed: bool,
    filtering: bool,
) -> bool {
    let mut buf = crate::globals::BufPtr::from(buf_arg);
    #[cfg_attr(windows, allow(unused_mut))]
    let mut fname = fname_arg;
    let mut sfname = sfname_arg;
    let mut retval = true;
    let msg_save = msg_state().msg_scroll.get();
    let mut prev_got_int = input_state().got_int.get();
    let whole = start == 1 && end == buf.b_ml.ml_line_count.get();
    let mut write_undo_file = false;
    let mut sha_ctx = ContextSha256::new();
    let bkc = get_bkc_flags(buf.borrow());

    if fname_arg.is_none_or(CStr::is_empty) {
        return false;
    }
    if buf.b_ml.ml_mfp.borrow().is_none() {
        emsg(gettext(E_EMPTY_BUFFER));
        return false;
    }
    if check_secure() {
        return false;
    }
    if fname_arg.is_some_and(|s| s.to_bytes().len() >= MAXPATHL) {
        emsg(gettext(E_LONGNAME));
        return false;
    }

    let mut write_info = BwInfo {
        bw_fd: 0,
        bw_buf: Vec::new(),
        bw_len: 0,
        bw_flags: 0,
        bw_conv_buf: Vec::new(),
        bw_conv_error: 0,
        bw_conv_error_lnum: 0,
        bw_start_lnum: 0,
        encoder: None,
    };

    if buf.b_ffname.get().is_none()
        && reset_changed
        && whole
        && buf == workspace_state().curbuf.get().as_ptr()
        && !bt_nofilename(buf.opt())
        && !filtering
        && (!append || crate::strings::vim_haschr(&opt_vars().p_cpo.as_cstr(), K_CPO_FNAMEAPP))
        && crate::strings::vim_haschr(&opt_vars().p_cpo.as_cstr(), K_CPO_FNAMEW)
    {
        if !set_rw_fname(fname, sfname) {
            return false;
        }
        buf = workspace_state().curbuf.get();
    }
    if sfname.is_none() {
        sfname = fname;
    }

    let ffname = fname;
    #[cfg(not(windows))]
    {
        fname = sfname;
    }

    let mut overwriting = buf.ffname_opt().is_some_and(|bf| {
        path_equal(
            ffname.map_or(b"", CStr::to_bytes),
            bf.to_bytes(),
            PathCmp::Literal,
        )
    });

    msg_state()
        .no_wait_return
        .set(msg_state().no_wait_return.get() + (1));

    let orig_start = buf.b_op_start.get();
    let orig_end = buf.b_op_end.get();

    buf.b_op_start.set_lnum(start);
    buf.b_op_start.set_col(0);
    buf.b_op_end.set_lnum(end);
    buf.b_op_end.set_col(0);

    let mut bufref = Bufref {
        br_buf: buf.clone(),
        br_fnum: 0,
        br_buf_free_count: 0,
    };
    let same_cstr_ptr = |a: Option<&CStr>, b: Option<&CStr>| matches!((a, b), (Some(a), Some(b)) if ptr::eq(a.as_ptr(), b.as_ptr()));
    let buf_ffname_opt = buf.ffname_opt();
    let buf_sfname_opt = buf.sfname_opt();
    let mut names = BufWriteNames {
        fname: fname.map(CStr::to_owned),
        sfname: sfname.map(CStr::to_owned),
        ffname: ffname.map(CStr::to_owned),
        buf_ffname: same_cstr_ptr(ffname, buf_ffname_opt.as_deref()),
        buf_sfname: same_cstr_ptr(sfname, buf_sfname_opt.as_deref()),
        buf_fname_f: same_cstr_ptr(fname, buf_ffname_opt.as_deref()),
        buf_fname_s: same_cstr_ptr(fname, buf_sfname_opt.as_deref()),
    };
    let res = buf_write_do_autocmds(
        &mut bufref,
        &mut names,
        start,
        &mut end,
        eap,
        append,
        filtering,
        reset_changed,
        overwriting,
        whole,
        orig_start,
        orig_end,
    );
    if let Some(ok) = res {
        return ok;
    }
    let buf = bufref.br_buf.borrow();

    let fname_copy = names.fname;
    let sfname_copy = names.sfname;
    let ffname_copy = names.ffname;
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut fname = fname_copy.as_deref();
    let sfname = sfname_copy.as_deref();
    let ffname = ffname_copy.as_deref();

    // Autocmds may have renamed the buffer, or ":0file" unnamed it (stays modified).
    overwriting = buf.ffname_opt().is_some_and(|bf| {
        path_equal(
            ffname.map_or(b"", CStr::to_bytes),
            bf.to_bytes(),
            PathCmp::Literal,
        )
    });

    if (cmdline_state().cmod_flags() & CMOD_LOCKMARKS) != 0 {
        buf.b_op_start.set(orig_start);
        buf.b_op_end.set(orig_end);
    }

    msg_state().msg_scroll.set(i32::from(
        !(shortmess(K_SHM_OVER) && !exc_state().exiting.get()),
    ));

    let mut msg_id = [0u8; MAXPATHL + 32];
    #[cfg(windows)]
    let msgname_opt = sfname;
    #[cfg(not(windows))]
    let msgname_opt = fname;

    fname_msg_id(&mut msg_id, c"nvim.bufwrite", Some(buf), msgname_opt);

    let show_msg = !filtering && msg_state().msg_silent.get() == 0;
    if show_msg {
        ui_busy_start();
    }
    if !filtering {
        filemess_bufwrite(
            Some(buf),
            msgname_opt,
            Some(crate::memory::bytes_as_cstr(&msg_id)),
        );
    }

    let mut progress: i32 = -1;
    let mut progress_nchars: i64 = 0;
    let write_start = os_hrtime();
    let write_tick = buf_get_changedtick(buf);
    msg_state().msg_scroll.set(0);

    let mut err = set_err(None);
    let mut backup: Option<std::ffi::CString> = None;
    let fenc_tofree: Option<std::ffi::CString>;
    let mut acl: VimAcl = ptr::null_mut();

    'nofail: {
        'fail: {
            let target = match get_fileinfo(buf, fname, overwriting, forceit) {
                Ok(target) => target,
                Err(e) => {
                    err = e;
                    break 'fail;
                }
            };
            let newfile = target.is_new();
            #[cfg_attr(windows, allow(unused_mut))]
            let WriteTarget {
                file_info: file_info_old,
                mut perm,
                device,
                readonly: file_readonly,
            } = target;

            if !newfile {
                acl = os_get_acl(fname.unwrap_or(c""));
            }

            let mut dobackup =
                opt_vars().p_wb.get() || opt_vars().p_bk.get() || !opt_vars().p_pm.is_empty();
            if dobackup
                && !opt_vars().p_bsk.is_empty()
                && match_file_list(&opt_vars().p_bsk.as_cstr(), sfname, ffname.unwrap_or(c""))
            {
                dobackup = false;
            }

            let mut backup_copy = false;
            prev_got_int = input_state().got_int.get();
            input_state().got_int.set(false);
            buf.b_saving.set(true);

            if !(append && opt_vars().p_pm.is_empty())
                && !filtering
                && let Some(perm) = perm
                && dobackup
                && !buf_write_make_backup(
                    fname.unwrap_or(c""),
                    append,
                    file_info_old.as_ref(),
                    acl,
                    perm,
                    bkc,
                    file_readonly,
                    forceit,
                    &mut backup_copy,
                    &mut backup,
                    &mut err,
                )
            {
                retval = false;
                break 'fail;
            }

            #[cfg(not(windows))]
            let mut made_writable = false;
            #[cfg(not(windows))]
            if forceit
                && let Some(perm) = &mut perm
                && (*perm & 0o200) == 0
                && file_info_old
                    .as_ref()
                    .is_some_and(|old| old.stat.st_uid == u64::from(getuid()))
                && !crate::strings::vim_haschr(&opt_vars().p_cpo.as_cstr(), K_CPO_FWRITE)
            {
                *perm |= 0o200;
                let _ = os_setperm(fname.unwrap_or(c""), *perm);
                made_writable = true;
            }

            if forceit
                && overwriting
                && !crate::strings::vim_haschr(&opt_vars().p_cpo.as_cstr(), K_CPO_KEEPRO)
            {
                buf.b_p_ro.set(false);
                screen_state().need_maketitle.set(true);
                status_redraw_all();
            }

            end = end.min(buf.b_ml.ml_line_count.get());
            if (buf.b_ml.ml_flags.get() & ML_EMPTY) != 0 {
                start = end + 1;
            }

            let mut wfname = fname;
            let mut wfname_owned: Option<std::ffi::CString> = None;

            'restore_backup: {
                if reset_changed
                    && !newfile
                    && overwriting
                    && !(exc_state().exiting.get() && backup.is_some())
                {
                    let fsync_opt = buf.b_p_fs.get().unwrap_or(opt_vars().p_fs.get());
                    ml_preserve(buf, false, fsync_opt);
                    if input_state().got_int.get() {
                        err = set_err(Some(gettext(E_INTERR)));
                        break 'restore_backup;
                    }
                }

                fenc_tofree = Some(
                    if let Some(eap) = eap
                        && eap.force_enc != 0
                    {
                        enc_canonize(eap.cmd.wrapping_add(eap.force_enc as usize).as_bytes())
                    } else {
                        buf.b_p_fenc.as_cstr().to_owned().as_cstr().to_owned()
                    },
                );
                let fenc = fenc_tofree.as_deref().unwrap_or(c"");
                let fenc_opt = Some(fenc);
                let converted = need_conversion(fenc_opt);
                let mut wb_flags: i32 = 0;

                if converted {
                    wb_flags = get_fio_flags(fenc_opt);
                    if (wb_flags & (FIO_UCS2 | FIO_UCS4 | FIO_UTF16 | FIO_UTF8)) != 0 {
                        let conv_buflen = if (wb_flags & (FIO_UCS2 | FIO_UTF16 | FIO_UTF8)) != 0 {
                            WRITEBUFSIZE * 2
                        } else {
                            WRITEBUFSIZE * 4
                        };
                        write_info.bw_conv_buf = vec![0; conv_buflen];
                    }
                }

                if converted && wb_flags == 0 {
                    write_info.encoder = FileIconv::open(fenc.to_bytes(), b"utf-8");
                    if write_info.encoder.is_some() {
                        write_info.bw_conv_buf = vec![0; WRITEBUFSIZE * ICONV_MULT];
                    } else if crate::eval::typval::Callback::raw_cb_type(&opt_vars().p_ccv)
                        != K_CALLBACK_NONE_CONST
                    {
                        wfname_owned = vim_tempname();
                        match wfname_owned {
                            Some(ref wf) => wfname = Some(wf.as_c_str()),
                            None => {
                                err = set_err(Some(gettext(
                                    c"E214: Can't find temp file for writing",
                                )));
                                break 'restore_backup;
                            }
                        }
                    }
                }

                let mut notconverted = false;
                if converted
                    && wb_flags == 0
                    && write_info.encoder.is_none()
                    && wfname_owned.is_none()
                {
                    if !forceit {
                        err = set_err(Some(gettext(
                            c"E213: Cannot convert (add ! to write without conversion)",
                        )));
                        break 'restore_backup;
                    }
                    notconverted = true;
                }

                let buf_size = write_buf_size(
                    converted,
                    device,
                    filtering,
                    ml_bytes_exceed(buf, WRITEBUFSIZE),
                );
                write_info.bw_buf = vec![0; buf_size];

                let mut no_eol = false;
                let mut nchars: i64;
                let mut lnum: Linenr;
                let mut fileformat: i32;
                let mut checking_conversion = true;
                let mut fd: i32;

                loop {
                    if !converted || dobackup {
                        checking_conversion = false;
                    }

                    if checking_conversion {
                        fd = -1;
                        write_info.bw_fd = fd;
                    } else {
                        let fflags = O_WRONLY
                            | if append {
                                if forceit {
                                    O_APPEND | O_CREAT
                                } else {
                                    O_APPEND
                                }
                            } else {
                                O_CREAT | O_TRUNC
                            };
                        let mode = perm.map_or(0o666, |perm| perm & 0o777);

                        loop {
                            fd = os_open(wfname.unwrap_or(c""), fflags, mode);
                            if fd >= 0 {
                                break;
                            }
                            if err.msg.is_none() {
                                #[cfg(not(windows))]
                                {
                                    let mut file_info = FileInfo::new();
                                    if (!newfile
                                        && file_info_old
                                            .as_ref()
                                            .is_some_and(|old| os_fileinfo_hardlinks(old) > 1))
                                        || (os_fileinfo_link(fname.unwrap_or(c""), &mut file_info)
                                            && file_info_old.as_ref().is_none_or(|old| {
                                                !os_fileinfo_id_equal(&file_info, old)
                                            }))
                                    {
                                        err = set_err(Some(gettext(
                                            c"E166: Can't open linked file for writing",
                                        )));
                                    } else {
                                        err = set_err_arg(
                                            gettext(c"E212: Can't open file for writing: %s"),
                                            fd,
                                        );
                                        if forceit
                                            && !crate::strings::vim_haschr(
                                                &opt_vars().p_cpo.as_cstr(),
                                                K_CPO_FWRITE,
                                            )
                                            && let Some(perm) = &mut perm
                                        {
                                            if (*perm & 0o200) == 0 {
                                                made_writable = true;
                                            }
                                            *perm |= 0o200;
                                            if file_info_old.as_ref().is_none_or(|old| {
                                                old.stat.st_uid != u64::from(getuid())
                                                    || old.stat.st_gid != u64::from(getgid())
                                            }) {
                                                *perm &= 0o777;
                                            }
                                            if !append {
                                                let _ = os_remove(wfname.unwrap_or(c""));
                                            }
                                            continue;
                                        }
                                    }
                                }
                                #[cfg(windows)]
                                {
                                    err = set_err_arg(
                                        gettext(c"E212: Can't open file for writing: %s"),
                                        fd,
                                    );
                                    if forceit
                                        && !crate::strings::vim_haschr(
                                            &opt_vars().p_cpo.as_cstr(),
                                            K_CPO_FWRITE,
                                        )
                                        && perm.is_some()
                                    {
                                        if !append {
                                            let _ = os_remove(wfname.unwrap_or(c""));
                                        }
                                        continue;
                                    }
                                }
                            }
                            break 'restore_backup;
                        }
                        write_info.bw_fd = fd;
                    }
                    err = set_err(None);

                    nchars = 0;

                    let write_bin = if let Some(eap) = eap
                        && let Some(bin) = eap.force_bin
                    {
                        bin
                    } else {
                        buf.b_p_bin.get()
                    };

                    if buf.b_p_bomb.get() && !write_bin && (!append || perm.is_none()) {
                        write_info.bw_len = make_bom(&mut write_info.bw_buf, fenc);
                        if write_info.bw_len > 0 {
                            write_info.bw_flags = FIO_NOCONVERT | wb_flags;
                            // Like upstream, the written byte count excludes the BOM.
                            if buf_write_bytes(&mut write_info).is_none() {
                                end = 0;
                            }
                        }
                    }
                    write_info.bw_start_lnum = start;

                    write_undo_file = buf.b_p_udf.get()
                        && overwriting
                        && !append
                        && !filtering
                        && reset_changed
                        && !checking_conversion;
                    if write_undo_file {
                        sha_ctx = ContextSha256::new();
                    }

                    write_info.bw_len = 0;
                    write_info.bw_flags = wb_flags;
                    fileformat = get_fileformat_force(buf, (eap.is_some()).then(|| eap.unwrap()));
                    let mac = fileformat == EOL_MAC;
                    lnum = start;
                    while lnum <= end {
                        with_ml_buf_bytes_with_nul(buf, lnum, |line_with_nul| {
                            if write_undo_file {
                                sha_ctx.update(line_with_nul);
                            }
                            let mut text = &line_with_nul[..line_with_nul.len().saturating_sub(1)];
                            while !text.is_empty() {
                                text = &text[write_info.append_text(text, mac)..];
                                if !write_info.is_full() {
                                    continue;
                                }
                                let Some(written) = buf_write_bytes(&mut write_info) else {
                                    end = 0;
                                    break;
                                };
                                nchars += written as i64;
                                write_info.bw_start_lnum = lnum;
                            }
                        });
                        if end == 0
                            || (lnum == end
                                && (write_bin || !buf.b_p_fixeol.get())
                                && ((write_bin && lnum == buf.b_no_eol_lnum.get())
                                    || (lnum == buf.b_ml.ml_line_count.get()
                                        && !buf.b_p_eol.get())))
                        {
                            lnum += 1;
                            no_eol = true;
                            break;
                        }
                        if fileformat == EOL_UNIX {
                            write_info.push(NL_CHAR);
                        } else {
                            write_info.push(CAR_CHAR);
                            if fileformat == EOL_DOS {
                                if write_info.is_full() {
                                    let Some(written) = buf_write_bytes(&mut write_info) else {
                                        end = 0;
                                        break;
                                    };
                                    nchars += written as i64;
                                }
                                write_info.push(NL_CHAR);
                            }
                        }
                        if write_info.is_full() {
                            let Some(written) = buf_write_bytes(&mut write_info) else {
                                end = 0;
                                break;
                            };
                            nchars += written as i64;

                            os_breakcheck();
                            if input_state().got_int.get() {
                                end = 0;
                                break;
                            }
                        }

                        if show_msg && nchars != progress_nchars {
                            progress_nchars = nchars;
                            let percent =
                                (i64::from(lnum - start) * 100 / i64::from(end - start + 1)) as i32;
                            if percent != progress
                                && (progress >= 0 || os_hrtime() - write_start > slow_io_ns())
                            {
                                progress = percent;
                                let mut iob = [0u8; IOSIZE];
                                add_quoted_fname(&mut iob, Some(buf), msgname_opt);
                                let _ = msg_progress(
                                    Some(&mut iob),
                                    crate::memory::bytes_as_cstr(&msg_id),
                                    c"running",
                                    progress,
                                    0,
                                    false,
                                    true,
                                    false,
                                );
                                if buf_get_changedtick(buf) != write_tick {
                                    err = set_err(Some(gettext(E_BUFFER_CHANGED_UNEXPECTEDLY)));
                                    end = 0;
                                    break;
                                }
                            }
                        }

                        lnum += 1;
                    }
                    if write_info.bw_len > 0 && end > 0 {
                        match buf_write_bytes(&mut write_info) {
                            Some(written) => nchars += written as i64,
                            None => end = 0,
                        }
                    }

                    if end != 0 && write_info.bw_len > 0 {
                        write_info.bw_conv_error = 1;
                        write_info.bw_conv_error_lnum = end;
                        end = 0;
                    }

                    if end != 0
                        && let Some(encoder) = &mut write_info.encoder
                    {
                        match encoder.finish(&mut write_info.bw_conv_buf, 0) {
                            Ok(n) if !checking_conversion && n > 0 => {
                                let tail = &write_info.bw_conv_buf[..n];
                                if usize::try_from(write_eintr(write_info.bw_fd, tail)).ok()
                                    != Some(n)
                                {
                                    end = 0;
                                }
                            }
                            Ok(_) => (),
                            Err(_) => {
                                write_info.bw_conv_error = 1;
                                write_info.bw_conv_error_lnum = end;
                                end = 0;
                            }
                        }
                    }

                    if !buf.b_p_fixeol.get() && buf.b_p_eof.get() {
                        let _ = write_eintr(write_info.bw_fd, b"\x1a");
                    }

                    if !checking_conversion || end == 0 {
                        break;
                    }
                    checking_conversion = false;
                }

                if !checking_conversion {
                    let do_fsync = buf.b_p_fs.get().unwrap_or(opt_vars().p_fs.get());
                    if do_fsync {
                        let error = os_fsync(fd);
                        if error != 0 && error != UV_ENOTSUP && !device {
                            err = set_err_arg(E_FSYNC, error);
                            end = 0;
                        }
                    }

                    if !backup_copy {
                        os_copy_xattr(backup.as_deref(), wfname);
                    }

                    #[cfg(not(windows))]
                    if backup.is_some() && !backup_copy {
                        let wfname_cstr = wfname.unwrap_or(c"");
                        if let Some(old) = &file_info_old
                            && read_file_info(wfname_cstr).is_none_or(|written| {
                                written.stat.st_uid != old.stat.st_uid
                                    || written.stat.st_gid != old.stat.st_gid
                            })
                        {
                            let _ = os_fchown(
                                fd,
                                old.stat.st_uid as uv_uid_t,
                                old.stat.st_gid as uv_gid_t,
                            );
                            if let Some(perm) = perm {
                                let _ = os_setperm(wfname_cstr, perm);
                            }
                        }
                        buf_set_file_id(buf);
                    } else if buf.file_id.get().is_none() {
                        buf_set_file_id(buf);
                    }

                    let close_err = os_close(fd);
                    if close_err != 0 {
                        err = set_err_arg(gettext(c"E512: Close failed: %s"), close_err);
                        end = 0;
                    }

                    #[cfg(not(windows))]
                    if made_writable && let Some(perm) = &mut perm {
                        *perm &= !0o200;
                    }
                    if let Some(perm) = perm {
                        let _ = os_setperm(wfname.unwrap_or(c""), perm);
                    }
                    if !backup_copy {
                        os_set_acl(wfname.unwrap_or(c""), acl);
                    }

                    if wfname_owned.is_some() {
                        if end != 0
                            && !eval_charconvert(
                                b"utf-8",
                                fenc.to_bytes(),
                                wfname.map_or(b"", CStr::to_bytes),
                                fname.map_or(b"", CStr::to_bytes),
                            )
                        {
                            write_info.bw_conv_error = 1;
                            end = 0;
                        }
                        let _ = os_remove(wfname.unwrap_or(c""));
                        drop(wfname_owned.take());
                    }
                }

                if end == 0 {
                    if err.msg.is_none() {
                        if write_info.bw_conv_error != 0 {
                            if write_info.bw_conv_error_lnum == 0 {
                                err = set_err(Some(gettext(
                                        c"E513: Write error, conversion failed (make 'fenc' empty to override)",
                                    )));
                            } else {
                                let mut alloc_msg: Vec<u8> = vec![0; 300];
                                let _ = format_to_buf!(
                                    &mut alloc_msg,
                                    gettext(
                                        c"E513: Write error, conversion failed in line %d (make 'fenc' empty to override)",
                                    ),
                                        write_info.bw_conv_error_lnum,
                                    );
                                err = BwError {
                                    num: None,
                                    msg: Some(crate::memory::cstring_until_nul(&alloc_msg)),
                                    arg: 0,
                                };
                            }
                        } else if input_state().got_int.get() {
                            err = set_err(Some(gettext(E_INTERR)));
                        } else {
                            err = set_err(Some(gettext(c"E514: Write error (file system full?)")));
                        }
                    }

                    if let Some(ref bk) = backup {
                        let fname_cstr = fname.unwrap_or(c"");
                        if backup_copy {
                            if input_state().got_int.get() {
                                msg(gettext(E_INTERR), 0);
                                ui_flush();
                            }
                            if os_copy(bk, fname_cstr, UV_FS_COPYFILE_FICLONE) == 0 {
                                end = 1;
                            }
                        } else if vim_rename(bk, fname_cstr) {
                            end = 1;
                        }
                    }
                    break 'fail;
                }

                lnum -= start;
                msg_state()
                    .no_wait_return
                    .set(msg_state().no_wait_return.get() - (1));

                #[cfg(windows)]
                {
                    fname = sfname;
                }
                if !filtering {
                    let mut iob = [0u8; IOSIZE];
                    add_quoted_fname(&mut iob, Some(buf), fname);
                    let mut insert_space = false;
                    if write_info.bw_conv_error != 0 {
                        crate::memory::append_bytes_to_c_buf(
                            &mut iob,
                            gettext(c" CONVERSION ERROR").to_bytes(),
                        );
                        insert_space = true;
                        if write_info.bw_conv_error_lnum != 0 {
                            let _ = format_to_buf_add!(
                                &mut iob,
                                gettext(c" in line %lld;"),
                                i64::from(write_info.bw_conv_error_lnum),
                            );
                        }
                    } else if notconverted {
                        crate::memory::append_bytes_to_c_buf(
                            &mut iob,
                            gettext(c"[NOT converted]").to_bytes(),
                        );
                        insert_space = true;
                    } else if converted {
                        crate::memory::append_bytes_to_c_buf(
                            &mut iob,
                            gettext(c"[converted]").to_bytes(),
                        );
                        insert_space = true;
                    }
                    if device {
                        crate::memory::append_bytes_to_c_buf(
                            &mut iob,
                            gettext(c"[Device]").to_bytes(),
                        );
                        insert_space = true;
                    } else if newfile {
                        crate::memory::append_bytes_to_c_buf(
                            &mut iob,
                            gettext(c"[New]").to_bytes(),
                        );
                        insert_space = true;
                    }
                    if no_eol {
                        crate::memory::append_bytes_to_c_buf(
                            &mut iob,
                            gettext(c"[noeol]").to_bytes(),
                        );
                        insert_space = true;
                    }
                    if msg_add_fileformat(&mut iob, fileformat) {
                        insert_space = true;
                    }
                    msg_add_lines(&mut iob, i32::from(insert_space), lnum, nchars);
                    if !shortmess(K_SHM_WRITE) {
                        if append {
                            crate::memory::append_bytes_to_c_buf(
                                &mut iob,
                                if shortmess(K_SHM_WRI) {
                                    gettext(c" [a]")
                                } else {
                                    gettext(c" appended")
                                }
                                .to_bytes(),
                            );
                        } else {
                            crate::memory::append_bytes_to_c_buf(
                                &mut iob,
                                if shortmess(K_SHM_WRI) {
                                    gettext(c" [w]")
                                } else {
                                    gettext(c" written")
                                }
                                .to_bytes(),
                            );
                        }
                    }
                    let keep = if progress >= 0 {
                        msg_progress(
                            Some(&mut iob),
                            crate::memory::bytes_as_cstr(&msg_id),
                            c"success",
                            -1,
                            0,
                            true,
                            true,
                            false,
                        )
                    } else {
                        msg_with_id(
                            Some(&mut iob),
                            crate::memory::bytes_as_cstr(&msg_id),
                            c"bufwrite",
                            None,
                            0,
                            true,
                            true,
                            false,
                        )
                    };
                    set_keep_msg(keep, 0);
                }

                if reset_changed
                    && whole
                    && !append
                    && write_info.bw_conv_error == 0
                    && (overwriting
                        || crate::strings::vim_haschr(&opt_vars().p_cpo.as_cstr(), K_CPO_PLUS))
                    && buf_get_changedtick(buf) == write_tick
                {
                    unchanged(buf, true, false);
                    let changedtick = buf_get_changedtick(buf);
                    if buf.b_last_changedtick.get() + 1 == changedtick {
                        buf.b_last_changedtick.set(changedtick);
                    }
                    u_unchanged(buf);
                    u_update_save_nr(buf);
                }

                if overwriting {
                    ml_timestamp(buf);
                    if append {
                        buf.b_flags.set(buf.b_flags.get() & (!BF_NEW));
                    } else {
                        buf.b_flags.set(buf.b_flags.get() & (!BF_WRITE_MASK));
                    }
                }

                if !opt_vars().p_pm.is_empty() && dobackup {
                    let org = modname(fname, &opt_vars().p_pm.as_cstr(), false);
                    if let Some(ref bk) = backup {
                        match org {
                            None => {
                                emsg(gettext(c"E205: Patchmode: can't save original file"));
                            }
                            Some(ref org) if !os_path_exists(org) => {
                                let _ = vim_rename(bk, org);
                                backup = None;
                                #[cfg(not(windows))]
                                if let Some(old) = &file_info_old {
                                    let _ = os_file_settime(
                                        org,
                                        old.stat.st_atim.tv_sec as f64,
                                        old.stat.st_mtim.tv_sec as f64,
                                    );
                                }
                            }
                            Some(_) => {}
                        }
                    } else {
                        let empty_fd = match org {
                            None => -1,
                            Some(ref org) => os_open(
                                org,
                                O_CREAT | O_EXCL | O_NOFOLLOW,
                                perm.map_or(0o666, |perm| perm & 0o777),
                            ),
                        };
                        if empty_fd < 0 {
                            emsg(gettext(c"E206: Patchmode: can't touch empty original file"));
                        } else {
                            os_close(empty_fd);
                        }
                    }
                    if let Some(ref org) = org {
                        let _ = os_setperm(org, os_getperm(fname.unwrap_or(c"")) & 0o777);
                    }
                }

                if !opt_vars().p_bk.get()
                    && let Some(ref bk) = backup
                    && write_info.bw_conv_error == 0
                    && os_remove(bk) != 0
                {
                    emsg(gettext(c"E207: Can't delete backup file"));
                }

                break 'nofail;
            } // 'restore_backup

            if let Some(ref bk) = backup
                && wfname_owned.is_none()
            {
                let fname_cstr = fname.unwrap_or(c"");
                if backup_copy {
                    if !os_path_exists(fname_cstr) {
                        let _ = vim_rename(bk, fname_cstr);
                    }
                    if os_path_exists(fname_cstr) {
                        let _ = os_remove(bk);
                    }
                } else {
                    let _ = vim_rename(bk, fname_cstr);
                }
            }
            if !newfile && !os_path_exists(fname.unwrap_or(c"")) {
                end = 0;
            }
            drop(wfname_owned);
        } // 'fail

        msg_state()
            .no_wait_return
            .set(msg_state().no_wait_return.get() - (1));
    } // 'nofail

    if show_msg {
        ui_busy_stop();
    }

    drop(backup);
    os_free_acl(acl);

    if err.msg.is_some() {
        let mut iobuff = [0u8; IOSIZE];
        add_quoted_fname(&mut iobuff[..IOSIZE - 100], Some(buf), msgname_opt);
        emit_err(
            &mut err,
            &iobuff,
            (progress >= 0).then(|| crate::memory::bytes_as_cstr(&msg_id)),
        );

        retval = false;
        if end == 0 {
            msg_puts_hl(
                gettext(c"\nWARNING: Original file may be lost or damaged\n"),
                HLF_E,
                true,
            );
            msg_puts_hl(
                gettext(c"don't quit the editor until the file is successfully written!"),
                HLF_E,
                true,
            );

            if let Some(mut file_info) = read_file_info(fname.unwrap_or(c"")) {
                buf_store_file_info(buf, &mut file_info);
                buf.b_mtime_read.set(buf.b_mtime.get());
                buf.b_mtime_read_ns.set(buf.b_mtime_ns.get());
            }
        }
    }

    buf.b_saving.set(false);
    msg_state().msg_scroll.set(msg_save);

    if retval && write_undo_file {
        let mut hash = [0u8; UNDO_HASH_SIZE];
        sha_ctx.finish_into(&mut hash);
        u_write_undo(None, false, buf, &hash);
    }

    if !should_abort(retval) {
        buf_write_do_post_autocmds(
            buf,
            fname,
            ffname,
            eap,
            append,
            filtering,
            reset_changed,
            whole,
        );
        if aborting() {
            retval = false;
        }
    }

    input_state()
        .got_int
        .set(input_state().got_int.get() | (prev_got_int));

    drop(fname_copy);
    drop(sfname_copy);
    drop(ffname_copy);

    retval
}

#[cfg(test)]
mod tests {
    use super::*;

    fn latin1_info(text: &[u8]) -> BwInfo {
        BwInfo {
            bw_fd: -1,
            bw_buf: text.to_vec(),
            bw_len: text.len(),
            bw_flags: FIO_LATIN1,
            bw_conv_buf: Vec::new(),
            bw_conv_error: 0,
            bw_conv_error_lnum: 0,
            bw_start_lnum: 7,
            encoder: None,
        }
    }

    #[test]
    fn latin1_ascii_runs_preserve_text_and_error_lines() {
        for (input, expected, error_line, end_line) in [
            (
                &b"one\0two\n\nthree\n"[..],
                &b"one\0two\n\nthree\n"[..],
                0,
                10,
            ),
            (
                "first\né\0tail\nÿ\n".as_bytes(),
                &b"first\n\xe9\0tail\n\xff\n"[..],
                0,
                10,
            ),
            (
                "a\nb\nĀASCII\nmoreĀ\n".as_bytes(),
                &b"a\nb\n\xbfASCII\nmore\xbf\n"[..],
                9,
                11,
            ),
            (
                &b"ascii\n\x80 \xff \xc3broken\n"[..],
                &b"ascii\n\x80 \xff \xc3broken\n"[..],
                0,
                9,
            ),
        ] {
            let mut info = latin1_info(input);
            let (consumed, staged) = buf_write_convert(&mut info, input.len()).unwrap();
            assert_eq!(consumed, input.len());
            assert_eq!(info.staged(staged), expected);
            assert_eq!(info.bw_conv_error, i32::from(error_line != 0));
            assert_eq!(info.bw_conv_error_lnum, error_line);
            assert_eq!(info.bw_start_lnum, end_line);
        }
    }

    #[test]
    fn builtin_conversion_preserves_target_flag_precedence() {
        for (flags, expected, write_buf) in [
            (FIO_LATIN1 | FIO_ENDIAN_L, &b"A"[..], true),
            (FIO_UTF16 | FIO_ENDIAN_L, &b"A\0"[..], false),
            (FIO_LATIN1 | FIO_UTF16 | FIO_ENDIAN_L, &b"A\0"[..], true),
            (FIO_LATIN1 | FIO_UCS4 | FIO_ENDIAN_L, &b"A\0\0\0"[..], true),
        ] {
            let mut info = latin1_info(b"A");
            info.bw_flags = flags;
            info.bw_buf.resize(8, 0);
            info.bw_conv_buf.resize(8, 0);
            let (consumed, staged) = buf_write_convert(&mut info, 1).unwrap();
            assert_eq!(consumed, 1);
            assert_eq!(info.staged(staged), expected);
            assert_eq!(matches!(staged, Staged::WriteBuf(_)), write_buf);
            assert_eq!(info.bw_conv_error, 0);
            assert_eq!(info.bw_start_lnum, 7);
        }
    }

    #[test]
    fn latin1_ascii_run_retains_an_incomplete_character() {
        let mut text = vec![b'x'; WRITEBUFSIZE - 1];
        text.push(0xc3);
        let mut info = latin1_info(&text);
        assert_eq!(buf_write_bytes(&mut info), Some(WRITEBUFSIZE - 1));
        assert_eq!(info.bw_len, 1);
        assert_eq!(info.bw_buf[0], 0xc3);
        assert_eq!(info.bw_conv_error, 0);
        assert_eq!(info.bw_start_lnum, 7);

        info.push(0xa9);
        info.push(b'x');
        info.push(NL_CHAR);
        let len = info.bw_len;
        let (consumed, staged) = buf_write_convert(&mut info, len).unwrap();
        assert_eq!(consumed, len);
        assert_eq!(info.staged(staged), b"\xe9x\n");
        assert_eq!(info.bw_conv_error, 0);
        assert_eq!(info.bw_start_lnum, 8);
    }

    #[test]
    fn ucs2bytes_and_make_bom_encode_utf8_and_utf16() {
        let mut buf = [0u8; 8];
        assert_eq!(make_bom(&mut buf, c"utf-8"), 3);
        assert_eq!([buf[0], buf[1], buf[2]], [0xef, 0xbb, 0xbf]);

        let mut pos = 0usize;
        assert!(!ucs2bytes(
            0xfeff,
            &mut buf,
            &mut pos,
            FIO_UCS2 | FIO_ENDIAN_L
        ));
        assert_eq!([buf[0], buf[1]], [0xff, 0xfe]);
    }

    #[test]
    fn write_buf_size_enlarges_only_large_direct_regular_writes() {
        assert_eq!(
            write_buf_size(false, false, false, true),
            LARGE_WRITEBUFSIZE
        );
        assert_eq!(write_buf_size(false, false, false, false), WRITEBUFSIZE);
        assert_eq!(write_buf_size(true, false, false, true), WRITEBUFSIZE);
        assert_eq!(write_buf_size(false, true, false, true), WRITEBUFSIZE);
        assert_eq!(write_buf_size(false, false, true, true), WRITEBUFSIZE);
    }
}
