//! String manipulation functions and Vimscript string builtins (`src/nvim/strings.c`).
#![forbid(unsafe_code)]

use crate::charset::{
    STR2NR_BIN, STR2NR_FORCE, STR2NR_HEX, STR2NR_OCT, STR2NR_OOCT, STR2NR_QUOTE, ascii_iswhite,
    rem_backslash, transstr, vim_str2nr,
};
use crate::errors::*;
use crate::eval::encode::{encode_tv2echo, encode_tv2string};
use crate::eval::typval::{
    EvalFuncData, TvFloat, TvValue, TypVal, VarType, Varnumber, tv_check_for_number_arg,
    tv_check_for_opt_bool_arg, tv_check_for_opt_number_arg, tv_check_for_opt_string_arg,
    tv_check_for_string_arg, tv_get_bool, tv_get_bool_chk, tv_get_number, tv_get_number_chk,
    tv_get_string, tv_get_string_buf_chk, tv_get_string_chk, tv_list_alloc_ret,
    tv_list_append_number,
};
use crate::ex_docmd::find_cmdline_var;
use crate::math::{xisinf, xisnan};
use crate::mbyte::{
    mb_cptr2char_adv, mb_ptr2char_adv, mb_tolower, mb_toupper, utf_char2slice, utf_cluster_info,
    utf_head_off_slice, utf_ptr2cells, utf_ptr2char, utf_ptr2len, utf_slice2_char_info,
    utf_slice2_str_char_info, utf_slice2char, utf_slice2len, utfc_ptr2len, utfc_slice2len,
};
use crate::message::{emsg, semsg};
use crate::option::{csh_like_shell, fish_like_shell};
#[cfg(windows)]
use crate::option_vars::*;
use crate::plines::linetabsize_col;
use std::borrow::Cow;
use std::ffi::{CStr, c_char, c_int, c_long, c_longlong, c_short};
use std::num::NonZero;
use std::ptr;

const CTRL_V: u8 = 0x16;

pub const TYPE_UNKNOWN: i32 = -1;
pub const TYPE_INT: i32 = 0;
pub const TYPE_LONGINT: i32 = 1;
pub const TYPE_LONGLONGINT: i32 = 2;
pub const TYPE_SIGNEDSIZET: i32 = 3;
pub const TYPE_UNSIGNEDINT: i32 = 4;
pub const TYPE_UNSIGNEDLONGINT: i32 = 5;
pub const TYPE_UNSIGNEDLONGLONGINT: i32 = 6;
pub const TYPE_SIZET: i32 = 7;
pub const TYPE_POINTER: i32 = 8;
pub const TYPE_PERCENT: i32 = 9;
pub const TYPE_CHAR: i32 = 10;
pub const TYPE_STRING: i32 = 11;
pub const TYPE_FLOAT: i32 = 12;

pub const MAX_ALLOWED_STRING_WIDTH: u32 = 1_048_576;

const E_PRINTF: &CStr = c"E766: Insufficient arguments for printf()";
const E_CANNOT_MIX_POSITIONAL: &CStr =
    c"E1500: Cannot mix positional and non-positional arguments: %s";
const E_FMT_ARG_NR_UNUSED: &CStr = c"E1501: format argument %d unused in $-style format: %s";
const E_POSITIONAL_FIELD_SPEC_REUSED: &CStr =
    c"E1502: Positional argument %d used as field width reused as different type: %s/%s";
const E_POSITIONAL_OUT_OF_BOUNDS: &CStr = c"E1503: Positional argument %d out of bounds: %s";
const E_POSITIONAL_TYPE_INCONSISTENT: &CStr =
    c"E1504: Positional argument %d type used inconsistently: %s/%s";
const E_INVALID_FORMAT_SPECIFIER: &CStr = c"E1505: Invalid format specifier: %s";

pub use crate::os::lang::{strcoll, strerror};

pub type RawCChar = c_char;

#[inline(always)]
pub fn tr(s: &CStr) -> &CStr {
    gettext(s)
}

#[inline(always)]
pub fn gettext(msgid: &CStr) -> &CStr {
    if crate::os::lang::HAVE_LIBINTL
        && let Some(tr) = crate::os::lang::c_gettext(Some(msgid))
    {
        return tr;
    }
    msgid
}

pub trait IntoNgettextCount {
    fn into_ngettext_count(self) -> u64;
}

impl IntoNgettextCount for u32 {
    #[inline(always)]
    fn into_ngettext_count(self) -> u64 {
        u64::from(self)
    }
}

impl IntoNgettextCount for u64 {
    #[inline(always)]
    fn into_ngettext_count(self) -> u64 {
        self
    }
}

impl IntoNgettextCount for usize {
    #[inline(always)]
    fn into_ngettext_count(self) -> u64 {
        self as u64
    }
}

impl IntoNgettextCount for i32 {
    #[inline(always)]
    fn into_ngettext_count(self) -> u64 {
        self as u64
    }
}

impl IntoNgettextCount for i64 {
    #[inline(always)]
    fn into_ngettext_count(self) -> u64 {
        self as u64
    }
}

impl IntoNgettextCount for isize {
    #[inline(always)]
    fn into_ngettext_count(self) -> u64 {
        self as u64
    }
}

#[inline(always)]
pub fn ngettext<'a, N: IntoNgettextCount>(msgid1: &'a CStr, msgid2: &'a CStr, n: N) -> &'a CStr {
    let count = n.into_ngettext_count();
    if crate::os::lang::HAVE_LIBINTL
        && let Some(tr) = crate::os::lang::c_ngettext(Some(msgid1), count)
    {
        return tr;
    }
    if count == 1 { msgid1 } else { msgid2 }
}

pub fn strtod_slice(bytes: &[u8]) -> (f64, usize) {
    let mut s = bytes;
    while let Some((&b, rest)) = s.split_first() {
        if matches!(b, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c) {
            s = rest;
        } else {
            break;
        }
    }
    let neg = if let Some((&b'-', rest)) = s.split_first() {
        s = rest;
        true
    } else {
        if let Some((&b'+', rest)) = s.split_first() {
            s = rest;
        }
        false
    };

    let starts_with_ci = |p: &[u8], lit: &[u8]| -> bool {
        p.len() >= lit.len() && p[..lit.len()].eq_ignore_ascii_case(lit)
    };

    if starts_with_ci(s, b"inf") {
        s = &s[3..];
        if starts_with_ci(s, b"inity") {
            s = &s[5..];
        }
        let val = if neg { -f64::INFINITY } else { f64::INFINITY };
        return (val, bytes.len() - s.len());
    }

    if starts_with_ci(s, b"nan") {
        s = &s[3..];
        if let Some((&b'(', mut p)) = s.split_first() {
            while let Some((&b, rest)) = p.split_first() {
                if b.is_ascii_alphanumeric() || b == b'_' {
                    p = rest;
                } else {
                    break;
                }
            }
            if let Some((&b')', rest)) = p.split_first() {
                s = rest;
            }
        }
        let val = if neg { -f64::NAN } else { f64::NAN };
        return (val, bytes.len() - s.len());
    }

    if s.first() == Some(&b'0') && matches!(s.get(1), Some(b'x' | b'X')) {
        let mut p = &s[2..];
        let mut mant: f64 = 0.0;
        let mut exp2: i32 = 0;
        let mut any_hex = false;
        while let Some((&b, rest)) = p.split_first() {
            let Some(d) = (b as char).to_digit(16) else {
                break;
            };
            any_hex = true;
            mant = mant * 16.0 + f64::from(d);
            p = rest;
        }
        if let Some((&b'.', rest)) = p.split_first() {
            p = rest;
            while let Some((&b, rest)) = p.split_first() {
                let Some(d) = (b as char).to_digit(16) else {
                    break;
                };
                any_hex = true;
                mant = mant * 16.0 + f64::from(d);
                exp2 = exp2.saturating_sub(4);
                p = rest;
            }
        }
        if any_hex {
            if let Some((&(b'p' | b'P'), mut ep)) = p.split_first() {
                let exp_neg = if let Some((&b'-', rest)) = ep.split_first() {
                    ep = rest;
                    true
                } else {
                    if let Some((&b'+', rest)) = ep.split_first() {
                        ep = rest;
                    }
                    false
                };
                if ep.first().is_some_and(u8::is_ascii_digit) {
                    let mut p_exp: i32 = 0;
                    while let Some((&b, rest)) = ep.split_first() {
                        if !b.is_ascii_digit() {
                            break;
                        }
                        p_exp = p_exp.saturating_mul(10).saturating_add(i32::from(b - b'0'));
                        ep = rest;
                    }
                    exp2 = if exp_neg {
                        exp2.saturating_sub(p_exp)
                    } else {
                        exp2.saturating_add(p_exp)
                    };
                    p = ep;
                }
            }
            let val = mant * 2.0f64.powi(exp2);
            return (if neg { -val } else { val }, bytes.len() - p.len());
        }
    }

    let num_start = s;
    let mut digits = 0usize;
    while let Some((&b, rest)) = s.split_first() {
        if b.is_ascii_digit() {
            s = rest;
            digits += 1;
        } else {
            break;
        }
    }
    if let Some((&b'.', rest)) = s.split_first() {
        s = rest;
        while let Some((&b, rest)) = s.split_first() {
            if b.is_ascii_digit() {
                s = rest;
                digits += 1;
            } else {
                break;
            }
        }
    }
    if digits == 0 {
        return (0.0, 0);
    }
    if let Some((&(b'e' | b'E'), mut ep)) = s.split_first() {
        if let Some((&(b'+' | b'-'), rest)) = ep.split_first() {
            ep = rest;
        }
        if ep.first().is_some_and(u8::is_ascii_digit) {
            while let Some((&b, rest)) = ep.split_first() {
                if b.is_ascii_digit() {
                    ep = rest;
                } else {
                    break;
                }
            }
            s = ep;
        }
    }
    let len = num_start.len() - s.len();
    let num_str = std::str::from_utf8(&num_start[..len]).unwrap_or("");
    let val = num_str.parse::<f64>().unwrap_or(0.0);
    (if neg { -val } else { val }, bytes.len() - s.len())
}

pub fn strtod(nptr: &CStr) -> (f64, &CStr) {
    let (val, consumed) = strtod_slice(nptr.to_bytes());
    (val, &nptr[consumed..])
}

#[inline(always)]
fn write_fmt_to_c_buf(dst: &mut [u8], args: std::fmt::Arguments<'_>) -> usize {
    use std::io::Write;
    if dst.is_empty() {
        return 0;
    }
    let max_bytes = dst.len() - 1;
    let mut cursor = std::io::Cursor::new(&mut dst[..max_bytes]);
    let _ = cursor.write_fmt(args);
    let written = cursor.position() as usize;
    dst[written] = 0;
    written
}

pub fn vim_strsave_escaped(bytes: &[u8], esc_bytes: &[u8]) -> std::ffi::CString {
    vim_strsave_escaped_ext(bytes, esc_bytes, b'\\', false)
}

pub fn vim_strsave_escaped_ext(
    bytes: &[u8],
    esc_bytes: &[u8],
    cc: u8,
    bsl: bool,
) -> std::ffi::CString {
    let bytes = crate::memory::bytes_until_nul(bytes);
    let esc_bytes = crate::memory::bytes_until_nul(esc_bytes);
    let mut escaped = Vec::with_capacity(bytes.len() + 8);
    let mut i = 0usize;
    while i < bytes.len() {
        let l = utfc_slice2len(&bytes[i..]);
        if l > 1 {
            escaped.extend_from_slice(&bytes[i..i + l]);
            i += l;
            continue;
        }
        let b = bytes[i];
        if esc_bytes.contains(&b) || (bsl && rem_backslash(&bytes[i..])) {
            escaped.push(cc);
        }
        escaped.push(b);
        i += 1;
    }

    crate::memory::bytes_to_cstring(&escaped)
}

pub fn vim_strnsave_unquoted(bytes: &[u8]) -> std::ffi::CString {
    let mut ret = Vec::with_capacity(bytes.len());
    let mut inquote = false;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            inquote = !inquote;
        } else if bytes[i] == b'\\'
            && inquote
            && i + 1 < bytes.len()
            && (bytes[i + 1] == b'\\' || bytes[i + 1] == b'"')
        {
            i += 1;
            ret.push(bytes[i]);
        } else {
            ret.push(bytes[i]);
        }
        i += 1;
    }

    crate::memory::bytes_to_cstring(&ret)
}

pub fn vim_strsave_shellescape(
    bytes: &[u8],
    do_special: bool,
    do_newline: bool,
) -> std::ffi::CString {
    let bytes = crate::memory::bytes_until_nul(bytes);
    let csh_like = csh_like_shell();
    let fish_like = fish_like_shell();
    #[cfg(windows)]
    let use_double_quote = !opt_vars().p_ssl.get();
    #[cfg(not(windows))]
    let use_double_quote = false;

    let quote_byte = if use_double_quote { b'"' } else { b'\'' };
    let mut escaped = Vec::with_capacity(bytes.len() + 3);
    escaped.push(quote_byte);

    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if use_double_quote {
            if b == b'"' {
                escaped.extend_from_slice(b"\"\"");
                i += 1;
                continue;
            }
        } else if b == b'\'' {
            escaped.extend_from_slice(b"'\\''");
            i += 1;
            continue;
        }
        if (b == b'\n' && (csh_like || do_newline)) || (b == b'!' && (csh_like || do_special)) {
            escaped.push(b'\\');
            if csh_like && do_special {
                escaped.push(b'\\');
            }
            escaped.push(b);
            i += 1;
            continue;
        }
        let mut l: usize = 0;
        if do_special && find_cmdline_var(&bytes[i..], &mut l).is_some() {
            escaped.push(b'\\');
            escaped.extend_from_slice(&bytes[i..i + l]);
            i += l;
            continue;
        }
        if b == b'\\' && fish_like {
            escaped.push(b'\\');
            escaped.push(b);
            i += 1;
            continue;
        }

        let clen = utfc_slice2len(&bytes[i..]);
        escaped.extend_from_slice(&bytes[i..i + clen]);
        i += clen;
    }

    escaped.push(quote_byte);
    crate::memory::bytes_to_cstring(&escaped)
}

#[cfg(windows)]
pub fn mb_strup_buf(bytes: &[u8], dst: &mut [u8]) -> usize {
    let mut out = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let rest = &bytes[i..];
        let ci = utf_slice2_char_info(rest);
        let c = if ci.value < 0 {
            i32::from(rest[0])
        } else {
            ci.value
        };
        out += utf_char2slice(mb_toupper(c), &mut dst[out..]);
        i += ci.len as usize;
    }
    dst[out] = 0;
    out
}

pub fn strcase_save(bytes: &[u8], upper: bool) -> std::ffi::CString {
    let mut res = Vec::<u8>::with_capacity(bytes.len() + 1);
    let mut i = 0usize;

    while i < bytes.len() {
        let rest = &bytes[i..];
        let char_info = utf_slice2_char_info(rest);
        let c = if char_info.value < 0 {
            i32::from(rest[0])
        } else {
            char_info.value
        };
        let newc = if upper { mb_toupper(c) } else { mb_tolower(c) };
        let mut mb = [0u8; MB_MAXBYTES];
        let newl = utf_char2slice(newc, &mut mb);
        res.extend_from_slice(&mb[..newl]);
        i += char_info.len as usize;
    }

    crate::memory::bytes_to_cstring(&res)
}

pub fn del_trailing_spaces(slice: &mut [u8]) {
    let mut q = crate::memory::bytes_until_nul(slice).len();
    while q > 1 {
        q -= 1;
        if ascii_iswhite(slice[q]) && slice[q - 1] != b'\\' && slice[q - 1] != CTRL_V {
            slice[q] = 0;
        } else {
            break;
        }
    }
}

#[inline(always)]
pub fn vim_haschr<C: crate::charset::AsciiInt>(string: &CStr, c: C) -> bool {
    vim_strchr(string, c.into_ascii_int()).is_some()
}

const BYTES_LO: u64 = u64::from_ne_bytes([0x01; 8]);
const BYTES_HI: u64 = u64::from_ne_bytes([0x80; 8]);

/// The high bit of each zero byte of `word`. A byte after a zero byte may also have it, so only
/// the lowest one reliably marks a zero byte.
#[inline(always)]
pub(crate) const fn zero_bytes(word: u64) -> u64 {
    word.wrapping_sub(BYTES_LO) & !word & BYTES_HI
}

/// The offset of the first byte of `hay` that `hit` accepts, testing eight bytes at a time:
/// `mark` gives a word whose lowest set bit is the high bit of the first such byte, or 0.
#[inline(always)]
fn find_in_words(hay: &[u8], mark: impl Fn(u64) -> u64, hit: impl Fn(u8) -> bool) -> Option<usize> {
    let (words, rest) = hay.as_chunks::<8>();
    for (i, word) in words.iter().enumerate() {
        let found = mark(u64::from_le_bytes(*word));
        if found != 0 {
            return Some(i * 8 + found.trailing_zeros() as usize / 8);
        }
    }
    rest.iter()
        .position(|&b| hit(b))
        .map(|i| words.len() * 8 + i)
}

/// The offset of the first byte `needle` in `hay`.
#[inline]
pub fn find_byte(needle: u8, hay: &[u8]) -> Option<usize> {
    let pattern = BYTES_LO * u64::from(needle);
    find_in_words(hay, |w| zero_bytes(w ^ pattern), |b| b == needle)
}

/// The offset of the first byte in `hay` that is `a`, `b` or not ASCII.
#[inline]
pub fn find_pair_or_non_ascii(a: u8, b: u8, hay: &[u8]) -> Option<usize> {
    let (pa, pb) = (BYTES_LO * u64::from(a), BYTES_LO * u64::from(b));
    find_in_words(
        hay,
        |w| zero_bytes(w ^ pa) | zero_bytes(w ^ pb) | (w & BYTES_HI),
        |x| x == a || x == b || !x.is_ascii(),
    )
}

#[inline]
pub fn vim_strchr_pos(hay: &[u8], c: i32) -> Option<usize> {
    if c <= 0 {
        return None;
    }
    if c < 0x80 {
        find_byte(c as u8, hay)
    } else {
        let mut u8char = [0u8; MB_MAXBYTES + 1];
        let len = utf_char2slice(c, &mut u8char);
        let (first, rest) = u8char[..len].split_first()?;
        let mut from = 0;
        while let Some(off) = find_byte(*first, &hay[from..]) {
            let at = from + off;
            if hay[at + 1..].starts_with(rest) {
                return Some(at);
            }
            from = at + 1;
        }
        None
    }
}

pub fn vim_strchr(string: &CStr, c: i32) -> Option<&CStr> {
    vim_strchr_pos(string.to_bytes(), c).map(|pos| &string[pos..])
}

pub fn sort_strings(files: &mut [std::ffi::CString]) {
    if files.len() > 1 {
        files.sort_unstable();
    }
}

pub fn concat_str(b1: &[u8], b2: &[u8]) -> std::ffi::CString {
    let b1 = crate::memory::bytes_until_nul(b1);
    let b2 = crate::memory::bytes_until_nul(b2);
    let mut dest = Vec::with_capacity(b1.len() + b2.len() + 1);
    dest.extend_from_slice(b1);
    dest.extend_from_slice(b2);
    // Both parts end before their first NUL, so "dest" has none.
    std::ffi::CString::new(dest).unwrap_or_default()
}

pub fn tv_nr(tvs: &[TypVal], idxp: &mut i32) -> Varnumber {
    let idx = (*idxp - 1) as usize;
    let mut n: Varnumber = 0;
    let Some(tv) = tvs.get(idx) else {
        emsg(gettext(E_PRINTF));
        return 0;
    };
    if tv.var_type() == VarType::VarUnknown {
        emsg(gettext(E_PRINTF));
    } else {
        *idxp += 1;
        let mut err = false;
        n = tv_get_number_chk(tv, Some(&mut err));
        if err {
            n = 0;
        }
    }
    n
}

/// Takes the text for a `%s` or `%S` conversion. Returns `None` after
/// reporting a missing argument.
pub fn tv_str<'a>(tvs: &'a mut [TypVal], idxp: &mut i32) -> Option<Cow<'a, CStr>> {
    let idx = (*idxp - 1) as usize;
    let Some(tv) = tvs.get_mut(idx) else {
        emsg(gettext(E_PRINTF));
        return None;
    };
    if tv.var_type() == VarType::VarUnknown {
        emsg(gettext(E_PRINTF));
        None
    } else {
        *idxp += 1;
        if tv.var_type() == VarType::VarString {
            Some(Cow::Borrowed(tv.value.string_cstr_or_empty()))
        } else if tv.var_type() == VarType::VarNumber {
            tv_get_string_chk(tv)
        } else {
            Some(Cow::Owned(encode_tv2echo(tv, None)))
        }
    }
}

pub fn tv_ptr(tvs: &[TypVal], idxp: &mut i32) -> usize {
    let idx = (*idxp - 1) as usize;
    let Some(tv) = tvs.get(idx) else {
        emsg(gettext(E_PRINTF));
        return 0;
    };
    if tv.var_type() == VarType::VarUnknown {
        emsg(gettext(E_PRINTF));
        return 0;
    }
    *idxp += 1;
    tv.value.any_addr()
}

pub fn tv_float(tvs: &[TypVal], idxp: &mut i32) -> TvFloat {
    let idx = (*idxp - 1) as usize;
    let mut f: TvFloat = 0.0;
    let Some(tv) = tvs.get(idx) else {
        emsg(gettext(E_PRINTF));
        return 0.0;
    };
    if tv.var_type() == VarType::VarUnknown {
        emsg(gettext(E_PRINTF));
    } else {
        *idxp += 1;
        if tv.var_type() == VarType::VarFloat {
            f = tv.value.float();
        } else if tv.var_type() == VarType::VarNumber {
            f = tv.value.number() as TvFloat;
        } else {
            emsg(gettext(c"E807: Expected Float argument for printf()"));
        }
    }
    f
}

pub fn infinity_str(
    positive: bool,
    fmt_spec: u8,
    force_sign: i32,
    space_for_positive: i32,
) -> &'static CStr {
    const TABLE: [&CStr; 8] = [
        c"-inf", c"inf", c"+inf", c" inf", c"-INF", c"INF", c"+INF", c" INF",
    ];
    let mut idx = if positive {
        (1 + force_sign + force_sign * space_for_positive) as usize
    } else {
        0
    };
    if fmt_spec.is_ascii_uppercase() {
        idx += 4;
    }
    TABLE[idx]
}

/// The C integer type that the length modifier of a numeric conversion
/// names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IntType {
    /// No modifier.
    Int,
    /// `h`.
    Short,
    /// `l`, and the conversions `%D`, `%U` and `%O`.
    Long,
    /// `ll`.
    LongLong,
    /// `z`.
    Size,
}

impl IntType {
    /// Reads the length modifier at the start of `spec`, returning its type
    /// and length.
    fn parse(spec: &[u8]) -> (Self, usize) {
        match spec {
            [b'l', b'l', ..] => (Self::LongLong, 2),
            [b'l', ..] => (Self::Long, 1),
            [b'h', ..] => (Self::Short, 1),
            [b'z', ..] => (Self::Size, 1),
            _ => (Self::Int, 0),
        }
    }

    /// The width of this type when it converts a Vimscript number. `long`
    /// has 32 bits on Windows and 64 bits elsewhere.
    fn bits(self) -> u32 {
        match self {
            Self::Int => c_int::BITS,
            Self::Short => c_short::BITS,
            Self::Long => c_long::BITS,
            Self::LongLong => c_longlong::BITS,
            Self::Size => usize::BITS,
        }
    }

    /// The width of this type when it converts an argument from Rust code.
    /// Rust code formats an `i64` with `%ld` where upstream uses `PRId64`,
    /// which is `ld` on Linux and `lld` on Windows, so `long` has 64 bits.
    fn arg_bits(self) -> u32 {
        match self {
            Self::Long => i64::BITS,
            _ => self.bits(),
        }
    }
}

/// Converts `n` to a signed integer of `bits` bits, as a C cast does.
fn wrap_signed(n: i64, bits: u32) -> i64 {
    let shift = i64::BITS - bits;
    (n << shift) >> shift
}

/// Converts `n` to an unsigned integer of `bits` bits, as a C cast does.
fn wrap_unsigned(n: u64, bits: u32) -> u64 {
    n & (u64::MAX >> (u64::BITS - bits))
}

pub fn format_typeof(bytes: &[u8]) -> i32 {
    let (mut int_type, idx) = IntType::parse(bytes);
    let mut fmt_spec = bytes.get(idx).copied().unwrap_or(0);
    match fmt_spec {
        b'i' => fmt_spec = b'd',
        b'*' => {
            fmt_spec = b'd';
            int_type = IntType::Short;
        }
        b'D' => {
            fmt_spec = b'd';
            int_type = IntType::Long;
        }
        b'U' => {
            fmt_spec = b'u';
            int_type = IntType::Long;
        }
        b'O' => {
            fmt_spec = b'o';
            int_type = IntType::Long;
        }
        _ => {}
    }

    match fmt_spec {
        b'%' => TYPE_PERCENT,
        b'c' => TYPE_CHAR,
        b's' | b'S' => TYPE_STRING,
        b'p' => TYPE_POINTER,
        b'b' | b'B' => TYPE_UNSIGNEDLONGLONGINT,
        b'd' => match int_type {
            IntType::Int | IntType::Short => TYPE_INT,
            IntType::Long => TYPE_LONGINT,
            IntType::LongLong => TYPE_LONGLONGINT,
            IntType::Size => TYPE_SIGNEDSIZET,
        },
        b'u' | b'o' | b'x' | b'X' => match int_type {
            IntType::Int | IntType::Short => TYPE_UNSIGNEDINT,
            IntType::Long => TYPE_UNSIGNEDLONGINT,
            IntType::LongLong => TYPE_UNSIGNEDLONGLONGINT,
            IntType::Size => TYPE_SIZET,
        },
        b'f' | b'F' | b'e' | b'E' | b'g' | b'G' => TYPE_FLOAT,
        _ => TYPE_UNKNOWN,
    }
}

fn format_typename(type_: &[u8]) -> &'static CStr {
    match format_typeof(type_) {
        TYPE_INT => c"int",
        TYPE_LONGINT => c"long int",
        TYPE_LONGLONGINT => c"long long int",
        TYPE_UNSIGNEDINT => c"unsigned int",
        TYPE_SIGNEDSIZET => c"signed size_t",
        TYPE_UNSIGNEDLONGINT => c"unsigned long int",
        TYPE_UNSIGNEDLONGLONGINT => c"unsigned long long int",
        TYPE_SIZET => c"size_t",
        TYPE_POINTER => gettext(c"pointer"),
        TYPE_PERCENT => gettext(c"percent"),
        TYPE_CHAR => c"char",
        TYPE_STRING => gettext(c"string"),
        TYPE_FLOAT => c"float",
        _ => gettext(c"unknown"),
    }
}

fn adjust_types<'a>(ap_types: &mut Vec<Option<&'a CStr>>, arg: i32, type_: &'a CStr) -> bool {
    if arg <= 0 {
        semsg!(gettext(E_INVALID_FORMAT_SPECIFIER), type_);
        return false;
    }

    if (arg as usize) > ap_types.len() {
        ap_types.resize(arg as usize, None);
    }

    if let Some(prev) = ap_types[(arg - 1) as usize] {
        let prev_bytes = prev.to_bytes();
        let type_bytes = type_.to_bytes();
        if prev_bytes.first() == Some(&b'*') || type_bytes.first() == Some(&b'*') {
            let pt_bytes = if type_bytes.first() == Some(&b'*') {
                prev_bytes
            } else {
                type_bytes
            };
            if !matches!(pt_bytes.first(), Some(&b'*' | &b'd' | &b'i')) {
                semsg!(
                    gettext(E_POSITIONAL_FIELD_SPEC_REUSED),
                    arg,
                    format_typename(prev_bytes),
                    format_typename(type_bytes),
                );
                return false;
            }
        } else if format_typeof(type_bytes) != format_typeof(prev_bytes) {
            semsg!(
                gettext(E_POSITIONAL_TYPE_INCONSISTENT),
                arg,
                format_typename(type_bytes),
                format_typename(prev_bytes),
            );
            return false;
        }
    }

    ap_types[(arg - 1) as usize] = Some(type_);
    true
}

pub fn format_overflow_error(pstart: &CStr) {
    let bytes = pstart.to_bytes();
    let dig_len = bytes.iter().take_while(|&&b| b.is_ascii_digit()).count() as i32;
    semsg!(gettext(E_VAL_TOO_LARGE_LEN), dig_len, pstart);
}

pub fn get_unsigned_int(pstart: &CStr, p: &mut &CStr, uj: &mut u32, overflow_err: bool) -> bool {
    let bytes = p.to_bytes();
    let Some(&b0) = bytes.first() else {
        *uj = 0;
        return true;
    };
    *uj = u32::from(b0.wrapping_sub(b'0'));
    let mut adv = 1usize;

    while let Some(&b) = bytes.get(adv) {
        if !b.is_ascii_digit() || *uj >= MAX_ALLOWED_STRING_WIDTH {
            break;
        }
        *uj = 10 * (*uj) + u32::from(b - b'0');
        adv += 1;
    }
    *p = &(*p)[adv..];

    if *uj > MAX_ALLOWED_STRING_WIDTH {
        if overflow_err {
            format_overflow_error(pstart);
            return false;
        }
        *uj = MAX_ALLOWED_STRING_WIDTH;
    }
    true
}

/// What [`parse_fmt_types`] finds in a valid format.
struct FmtLayout {
    /// The number of positional arguments the format uses.
    num_posarg: usize,
    /// About how long the formatted text is. Literal text, field widths and
    /// string and character arguments are counted exactly; other
    /// conversions count the length of their specification.
    len_hint: usize,
}

/// Checks the types of positional arguments in `fmt`, and estimates the
/// length of the text it formats. Errors have been reported on failure.
fn parse_fmt_types(fmt: &CStr, tvs: Option<&[TypVal]>) -> Result<FmtLayout, FormatAborted> {
    let mut ap_types: Vec<Option<&CStr>> = Vec::new();
    let mut any_pos = false;
    let mut any_arg = false;
    let mut len_hint = 0usize;
    // The argument that the next conversion without a position takes.
    let mut next_arg = 0usize;

    let number_arg = |idx: usize| match tvs?.get(idx)?.value {
        TvValue::Number(n) => Some(n),
        _ => None,
    };
    let string_len = |idx: usize| match &tvs?.get(idx)?.value {
        value @ (TvValue::String(_) | TvValue::InlineString(_)) => Some(value.string_bytes().len()),
        _ => None,
    };
    // A `*` width that is too large is an error when formatting.
    let star_width = |idx: usize| {
        number_arg(idx)
            .map(i64::unsigned_abs)
            .filter(|&width| width <= u64::from(MAX_ALLOWED_STRING_WIDTH))
            .map_or(0, |width| width as usize)
    };
    // A negative `.*` precision is ignored.
    let star_precision = |idx: usize| number_arg(idx).and_then(|n| usize::try_from(n).ok());

    macro_rules! check_pos_arg {
        () => {
            if any_pos && any_arg {
                semsg!(gettext(E_CANNOT_MIX_POSITIONAL), fmt);
                return Err(FormatAborted);
            }
        };
    }

    macro_rules! fail {
        () => {
            return Err(FormatAborted);
        };
    }

    let fmt_bytes = fmt.to_bytes();
    let mut idx = 0usize;
    while idx < fmt_bytes.len() {
        if fmt_bytes[idx] != b'%' {
            let start = idx;
            idx += 1;
            while idx < fmt_bytes.len() && fmt_bytes[idx] != b'%' {
                idx += 1;
            }
            len_hint += idx - start;
        } else {
            let spec_start = idx;
            let mut width = 0usize;
            let mut precision: Option<usize> = None;
            let mut pos_arg: i32 = -1;
            idx += 1;
            let mut p = &fmt[idx..];
            let pstart = p;

            let dig_len = fmt_bytes[idx..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            let mut ptype = &fmt[(idx + dig_len).min(fmt_bytes.len())..];

            if fmt_bytes.get(idx + dig_len) == Some(&b'$') {
                if fmt_bytes.get(idx) == Some(&b'0') {
                    semsg!(gettext(E_INVALID_FORMAT_SPECIFIER), fmt);
                    fail!();
                }
                let mut uj: u32 = 0;
                if !get_unsigned_int(pstart, &mut p, &mut uj, tvs.is_some()) {
                    fail!();
                }
                pos_arg = uj as i32;
                any_pos = true;
                check_pos_arg!();
                p = &p[1.min(p.to_bytes().len())..];
                idx = fmt_bytes.len() - p.to_bytes().len();
            }

            while idx < fmt_bytes.len()
                && matches!(fmt_bytes[idx], b'0' | b'-' | b'+' | b' ' | b'#' | b'\'')
            {
                idx += 1;
            }
            p = &fmt[idx..];

            let arg = p;
            if fmt_bytes.get(idx) == Some(&b'*') {
                idx += 1;
                p = &fmt[idx..];
                if fmt_bytes.get(idx).is_some_and(u8::is_ascii_digit) {
                    let mut uj: u32 = 0;
                    if !get_unsigned_int(&arg[1..], &mut p, &mut uj, tvs.is_some()) {
                        fail!();
                    }
                    idx = fmt_bytes.len() - p.to_bytes().len();
                    if fmt_bytes.get(idx) != Some(&b'$') {
                        semsg!(gettext(E_INVALID_FORMAT_SPECIFIER), fmt);
                        fail!();
                    }
                    idx += 1;
                    any_pos = true;
                    check_pos_arg!();
                    if !adjust_types(&mut ap_types, uj as i32, arg) {
                        fail!();
                    }
                    width = star_width(uj as usize - 1);
                } else {
                    any_arg = true;
                    check_pos_arg!();
                    width = star_width(next_arg);
                    next_arg += 1;
                }
            } else if fmt_bytes.get(idx).is_some_and(u8::is_ascii_digit) {
                let digstart = p;
                let mut uj: u32 = 0;
                if !get_unsigned_int(digstart, &mut p, &mut uj, tvs.is_some()) {
                    fail!();
                }
                idx = fmt_bytes.len() - p.to_bytes().len();
                if fmt_bytes.get(idx) == Some(&b'$') {
                    semsg!(gettext(E_INVALID_FORMAT_SPECIFIER), fmt);
                    fail!();
                }
                width = uj as usize;
            }

            if fmt_bytes.get(idx) == Some(&b'.') {
                precision = Some(0);
                idx += 1;
                p = &fmt[idx..];
                let arg = p;
                if fmt_bytes.get(idx) == Some(&b'*') {
                    idx += 1;
                    p = &fmt[idx..];
                    if fmt_bytes.get(idx).is_some_and(u8::is_ascii_digit) {
                        let mut uj: u32 = 0;
                        if !get_unsigned_int(&arg[1..], &mut p, &mut uj, tvs.is_some()) {
                            fail!();
                        }
                        idx = fmt_bytes.len() - p.to_bytes().len();
                        if fmt_bytes.get(idx) == Some(&b'$') {
                            any_pos = true;
                            check_pos_arg!();
                            idx += 1;
                            if !adjust_types(&mut ap_types, uj as i32, arg) {
                                fail!();
                            }
                            precision = star_precision(uj as usize - 1);
                        } else {
                            semsg!(gettext(E_INVALID_FORMAT_SPECIFIER), fmt);
                            fail!();
                        }
                    } else {
                        any_arg = true;
                        check_pos_arg!();
                        precision = star_precision(next_arg);
                        next_arg += 1;
                    }
                } else if fmt_bytes.get(idx).is_some_and(u8::is_ascii_digit) {
                    let digstart = p;
                    let mut uj: u32 = 0;
                    if !get_unsigned_int(digstart, &mut p, &mut uj, tvs.is_some()) {
                        fail!();
                    }
                    idx = fmt_bytes.len() - p.to_bytes().len();
                    if fmt_bytes.get(idx) == Some(&b'$') {
                        semsg!(gettext(E_INVALID_FORMAT_SPECIFIER), fmt);
                        fail!();
                    }
                    precision = Some(uj as usize);
                }
            }

            if pos_arg != -1 {
                any_pos = true;
                check_pos_arg!();
                ptype = &fmt[idx.min(fmt_bytes.len())..];
            }

            if let Some(&lm) = fmt_bytes.get(idx)
                && matches!(lm, b'h' | b'l' | b'z')
            {
                idx += 1;
                if lm == b'l' && fmt_bytes.get(idx) == Some(&b'l') {
                    idx += 1;
                }
            }

            // Checks the argument that a conversion formats, and returns its
            // index.
            macro_rules! take_arg {
                () => {
                    if pos_arg != -1 {
                        if !adjust_types(&mut ap_types, pos_arg, ptype) {
                            fail!();
                        }
                        pos_arg as usize - 1
                    } else {
                        any_arg = true;
                        check_pos_arg!();
                        next_arg += 1;
                        next_arg - 1
                    }
                };
            }

            let spec_len = || (idx + 1).min(fmt_bytes.len()) - spec_start;
            let content = match fmt_bytes.get(idx).copied() {
                // Precision counts cells for `%S`, so this undercounts wide
                // text.
                Some(b's' | b'S') => match string_len(take_arg!()) {
                    Some(len) => precision.map_or(len, |precision| len.min(precision)),
                    None => spec_len(),
                },
                Some(b'c') => {
                    take_arg!();
                    1
                }
                Some(
                    b'i' | b'd' | b'u' | b'o' | b'D' | b'U' | b'O' | b'x' | b'X' | b'b' | b'B'
                    | b'p' | b'f' | b'F' | b'e' | b'E' | b'g' | b'G',
                ) => {
                    take_arg!();
                    spec_len()
                }
                // Formatting copies this `*` without padding and without
                // taking an argument.
                Some(b'*') => {
                    if pos_arg != -1 {
                        if !adjust_types(&mut ap_types, pos_arg, ptype) {
                            fail!();
                        }
                    } else {
                        any_arg = true;
                        check_pos_arg!();
                    }
                    width = 0;
                    1
                }
                conv => {
                    if pos_arg != -1 {
                        semsg!(gettext(E_CANNOT_MIX_POSITIONAL), fmt);
                        fail!();
                    }
                    // Only `%%` is padded; other characters are copied
                    // as they are.
                    if conv != Some(b'%') {
                        width = 0;
                    }
                    usize::from(conv.is_some())
                }
            };
            len_hint += width.max(content);

            if idx < fmt_bytes.len() {
                idx += 1;
            }
        }
    }

    for (arg_idx, ap_type) in ap_types.iter().enumerate() {
        if ap_type.is_none() {
            semsg!(gettext(E_FMT_ARG_NR_UNUSED), (arg_idx + 1) as i32, fmt,);
            fail!();
        }
        if let Some(tvs_slice) = tvs
            && tvs_slice
                .get(arg_idx)
                .is_none_or(|tv| tv.var_type() == VarType::VarUnknown)
        {
            semsg!(
                gettext(E_POSITIONAL_OUT_OF_BOUNDS),
                (arg_idx + 1) as i32,
                fmt,
            );
            fail!();
        }
    }

    Ok(FmtLayout {
        num_posarg: ap_types.len(),
        len_hint,
    })
}

const E_TOO_MANY_ARGS: &CStr = c"E767: Too many arguments to printf()";
const TMP_LEN: usize = 350;

/// Receives the text produced by [`vim_vsnprintf_typval_inner`].
trait FormatSink {
    fn put(&mut self, bytes: &[u8]);
    fn put_fill(&mut self, byte: u8, count: usize);
}

/// A fixed buffer that keeps as much text as fits, as `snprintf()` does,
/// while counting the full length of the text.
struct TruncatingBuf<'a> {
    buf: &'a mut [u8],
    len: usize,
}

impl<'a> TruncatingBuf<'a> {
    fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, len: 0 }
    }

    /// Terminates the kept text with a NUL and returns the full length.
    fn finish(self) -> usize {
        if let Some(last) = self.buf.len().checked_sub(1) {
            self.buf[self.len.min(last)] = 0;
        }
        self.len
    }
}

impl FormatSink for TruncatingBuf<'_> {
    #[inline]
    fn put(&mut self, bytes: &[u8]) {
        if let Some(free) = self.buf.get_mut(self.len..) {
            let kept = bytes.len().min(free.len());
            free[..kept].copy_from_slice(&bytes[..kept]);
        }
        self.len += bytes.len();
    }

    #[inline]
    fn put_fill(&mut self, byte: u8, count: usize) {
        if let Some(free) = self.buf.get_mut(self.len..) {
            let kept = count.min(free.len());
            free[..kept].fill(byte);
        }
        self.len += count;
    }
}

/// The text of a Vimscript string being formatted. As in the C string it
/// becomes, a NUL ends the text: it and everything after it are dropped.
struct CText {
    bytes: Vec<NonZero<u8>>,
    ended: bool,
}

impl CText {
    /// Makes room for `len` bytes of text and the NUL that a `CString`
    /// appends.
    fn with_capacity(len: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(len + 1),
            ended: false,
        }
    }
}

impl FormatSink for CText {
    #[inline]
    fn put(&mut self, bytes: &[u8]) {
        if self.ended {
            return;
        }
        let start = self.bytes.len();
        let mut has_nul = false;
        // Copy and check in one pass; a NUL copied here is cut off below.
        self.bytes.extend(bytes.iter().map(|&byte| {
            has_nul |= byte == 0;
            NonZero::new(byte).unwrap_or(NonZero::<u8>::MIN)
        }));
        if has_nul && let Some(nul) = bytes.iter().position(|&byte| byte == 0) {
            self.bytes.truncate(start + nul);
            self.ended = true;
        }
    }

    #[inline]
    fn put_fill(&mut self, byte: u8, count: usize) {
        if self.ended || count == 0 {
            return;
        }
        match NonZero::new(byte) {
            Some(byte) => self.bytes.resize(self.bytes.len() + count, byte),
            None => self.ended = true,
        }
    }
}

/// Formatting stopped at an invalid format; the error has been reported.
struct FormatAborted;

#[derive(Clone)]
pub enum FmtVal<'a> {
    Signed(i64),
    Unsigned(u64),
    Float(f64),
    CStr(Option<&'a CStr>),
    Bytes(Option<&'a [u8]>),
    RcCStr(Option<crate::option_vars::RcCStr>),
    RcSlice(crate::option_vars::RcSlice),
}

impl<'a> FmtVal<'a> {
    #[inline(always)]
    fn as_i64(&self) -> i64 {
        match self {
            Self::Signed(v) => *v,
            Self::Unsigned(v) => *v as i64,
            Self::Float(v) => *v as i64,
            Self::CStr(s) => s.map_or(0, |c| c.as_ptr() as usize as i64),
            Self::Bytes(b) => b.map_or(0, |s| s.as_ptr() as usize as i64),
            Self::RcCStr(s) => s.as_deref().map_or(0, |c| c.as_ptr() as usize as i64),
            Self::RcSlice(b) => b.as_slice().as_ptr() as usize as i64,
        }
    }

    #[inline(always)]
    fn as_u64(&self) -> u64 {
        match self {
            Self::Signed(v) => *v as u64,
            Self::Unsigned(v) => *v,
            Self::Float(v) => *v as u64,
            Self::CStr(s) => s.map_or(0, |c| c.as_ptr() as usize as u64),
            Self::Bytes(b) => b.map_or(0, |s| s.as_ptr() as usize as u64),
            Self::RcCStr(s) => s.as_deref().map_or(0, |c| c.as_ptr() as usize as u64),
            Self::RcSlice(b) => b.as_slice().as_ptr() as usize as u64,
        }
    }

    #[inline(always)]
    fn as_f64(&self) -> f64 {
        match self {
            Self::Float(v) => *v,
            Self::Signed(v) => *v as f64,
            Self::Unsigned(v) => *v as f64,
            Self::CStr(_) | Self::Bytes(_) | Self::RcCStr(_) | Self::RcSlice(_) => 0.0,
        }
    }

    #[inline(always)]
    fn as_addr(&self) -> usize {
        match self {
            Self::CStr(s) => s.map_or(0, |c| c.as_ptr() as usize),
            Self::Bytes(b) => b.map_or(0, |s| s.as_ptr() as usize),
            Self::RcCStr(s) => s.as_deref().map_or(0, |c| c.as_ptr() as usize),
            Self::RcSlice(b) => b.as_slice().as_ptr() as usize,
            Self::Signed(v) => *v as usize,
            Self::Unsigned(v) => *v as usize,
            Self::Float(_) => 0,
        }
    }

    #[inline(always)]
    pub fn as_cstr(&self) -> Option<&CStr> {
        match self {
            Self::CStr(s) => *s,
            Self::Bytes(b) => b.map(crate::memory::bytes_as_cstr),
            Self::RcCStr(s) => s.as_deref(),
            Self::RcSlice(b) => b.as_opt_cstr(),
            Self::Signed(_) | Self::Unsigned(_) | Self::Float(_) => None,
        }
    }

    #[inline(always)]
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::CStr(s) => s.map(CStr::to_bytes),
            Self::Bytes(b) => b.map(crate::memory::bytes_until_nul),
            Self::RcCStr(s) => s.as_ref().map(crate::option_vars::RcCStr::to_bytes),
            Self::RcSlice(b) => b.as_opt_bytes(),
            Self::Signed(_) | Self::Unsigned(_) | Self::Float(_) => None,
        }
    }
}

#[derive(Clone, Copy)]
pub struct InlineCStr<const N: usize>(pub [u8; N]);

impl<const N: usize> InlineCStr<N> {
    #[inline(always)]
    pub const fn new() -> Self {
        Self([0; N])
    }

    #[inline(always)]
    pub const fn from_cstr(s: &CStr) -> Self {
        let bytes = s.to_bytes();
        let mut buf = [0u8; N];
        let max_len = if bytes.len() < N - 1 {
            bytes.len()
        } else {
            N - 1
        };
        let mut i = 0;
        while i < max_len {
            buf[i] = bytes[i];
            i += 1;
        }
        Self(buf)
    }

    #[inline(always)]
    pub const fn as_cstr(&self) -> &CStr {
        match CStr::from_bytes_until_nul(&self.0) {
            Ok(s) => s,
            Err(_) => c"",
        }
    }
}

impl<const N: usize> Default for InlineCStr<N> {
    #[inline(always)]
    fn default() -> Self {
        Self::new()
    }
}

impl<const N: usize> std::ops::Deref for InlineCStr<N> {
    type Target = CStr;

    #[inline(always)]
    fn deref(&self) -> &CStr {
        self.as_cstr()
    }
}

impl<const N: usize> AsRef<CStr> for InlineCStr<N> {
    #[inline(always)]
    fn as_ref(&self) -> &CStr {
        self.as_cstr()
    }
}

pub trait IntoFmtVal<'a> {
    fn into_fmt_val(self) -> FmtVal<'a>;
}

impl<'a, const N: usize> IntoFmtVal<'a> for &'a InlineCStr<N> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(Some(self.as_cstr()))
    }
}

impl<'a, const N: usize> IntoFmtVal<'a> for &&'a InlineCStr<N> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(Some(self.as_cstr()))
    }
}

impl<'a> IntoFmtVal<'a> for &'a crate::option_vars::OptString {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::RcCStr(Some(self.as_cstr()))
    }
}

impl<'a> IntoFmtVal<'a> for &&'a crate::option_vars::OptString {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::RcCStr(Some(self.as_cstr()))
    }
}

impl<'a> IntoFmtVal<'a> for &'a mut crate::option_vars::OptString {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::RcCStr(Some(self.as_cstr()))
    }
}

impl<'a> IntoFmtVal<'a> for &'a &'a mut crate::option_vars::OptString {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::RcCStr(Some(self.as_cstr()))
    }
}

impl<'a> IntoFmtVal<'a> for crate::option_vars::RcCStr {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::RcCStr(Some(self))
    }
}

impl<'a> IntoFmtVal<'a> for &'a crate::option_vars::RcCStr {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(Some(self.as_cstr()))
    }
}

impl<'a> IntoFmtVal<'a> for &&'a crate::option_vars::RcCStr {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(Some(self.as_cstr()))
    }
}

impl<'a> IntoFmtVal<'a> for Option<crate::option_vars::RcCStr> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::RcCStr(self)
    }
}

impl<'a> IntoFmtVal<'a> for &'a Option<crate::option_vars::RcCStr> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(self.as_deref())
    }
}

impl<'a> IntoFmtVal<'a> for &&'a Option<crate::option_vars::RcCStr> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(self.as_deref())
    }
}

impl<'a> IntoFmtVal<'a> for crate::option_vars::RcSlice {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::RcSlice(self)
    }
}

impl<'a> IntoFmtVal<'a> for &'a crate::option_vars::RcSlice {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::Bytes(self.as_opt_bytes())
    }
}

impl<'a> IntoFmtVal<'a> for &&'a crate::option_vars::RcSlice {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::Bytes(self.as_opt_bytes())
    }
}

impl<'a> IntoFmtVal<'a> for &'a mut crate::option_vars::RcSlice {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::Bytes(self.as_opt_bytes())
    }
}

impl<'a> IntoFmtVal<'a> for &'a &'a mut crate::option_vars::RcSlice {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::Bytes(self.as_opt_bytes())
    }
}

impl<'a> IntoFmtVal<'a> for FmtVal<'a> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        self
    }
}

impl<'a> IntoFmtVal<'a> for &FmtVal<'a> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        self.clone()
    }
}

macro_rules! impl_into_fmt_val_prim {
    ($($t:ty => $variant:ident($cast:ty)),* $(,)?) => {
        $(
            impl IntoFmtVal<'_> for $t {
                #[inline(always)]
                fn into_fmt_val(self) -> FmtVal<'static> {
                    FmtVal::$variant(self as $cast)
                }
            }
            impl IntoFmtVal<'_> for &$t {
                #[inline(always)]
                fn into_fmt_val(self) -> FmtVal<'static> {
                    FmtVal::$variant((*self) as $cast)
                }
            }
            impl IntoFmtVal<'_> for &mut $t {
                #[inline(always)]
                fn into_fmt_val(self) -> FmtVal<'static> {
                    FmtVal::$variant((*self) as $cast)
                }
            }
        )*
    };
}

impl_into_fmt_val_prim!(
    i8 => Signed(i64),
    i16 => Signed(i64),
    i32 => Signed(i64),
    i64 => Signed(i64),
    isize => Signed(i64),
    u8 => Unsigned(u64),
    u16 => Unsigned(u64),
    u32 => Unsigned(u64),
    u64 => Unsigned(u64),
    usize => Unsigned(u64),
    bool => Unsigned(u64),
    f32 => Float(f64),
    f64 => Float(f64),
);

impl<'a> IntoFmtVal<'a> for &'a CStr {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(Some(self))
    }
}

impl<'a> IntoFmtVal<'a> for &&'a CStr {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(Some(*self))
    }
}

impl<'a> IntoFmtVal<'a> for &'a std::borrow::Cow<'a, CStr> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(Some(self.as_ref()))
    }
}

impl<'a> IntoFmtVal<'a> for &'a &'a std::borrow::Cow<'a, CStr> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(Some(self.as_ref()))
    }
}

impl<'a> IntoFmtVal<'a> for &'a Vec<u8> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::Bytes(Some(self))
    }
}

impl<'a> IntoFmtVal<'a> for &&'a Vec<u8> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::Bytes(Some(self))
    }
}

impl<'a> IntoFmtVal<'a> for &'a mut Vec<u8> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::Bytes(Some(self))
    }
}

impl<'a> IntoFmtVal<'a> for &'a &'a mut Vec<u8> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::Bytes(Some(self))
    }
}

impl<'a> IntoFmtVal<'a> for Option<&'a CStr> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(self)
    }
}

impl<'a> IntoFmtVal<'a> for &'a Option<&'a CStr> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(*self)
    }
}

impl<'a> IntoFmtVal<'a> for &'a &'a Option<&'a CStr> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(**self)
    }
}

impl<'a> IntoFmtVal<'a> for &'a Option<std::ffi::CString> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(self.as_deref())
    }
}

impl<'a> IntoFmtVal<'a> for &'a std::ffi::CString {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(Some(self.as_c_str()))
    }
}

impl<'a> IntoFmtVal<'a> for &&'a std::ffi::CString {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(Some(self.as_c_str()))
    }
}

impl<'a> IntoFmtVal<'a> for Option<&'a std::ffi::CString> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(self.map(std::ffi::CString::as_c_str))
    }
}

impl<'a> IntoFmtVal<'a> for &'a Option<&'a std::ffi::CString> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(self.map(std::ffi::CString::as_c_str))
    }
}

impl<'a> IntoFmtVal<'a> for &'a [u8] {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::Bytes(Some(self))
    }
}

impl<'a> IntoFmtVal<'a> for &&'a [u8] {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::Bytes(Some(self))
    }
}

impl<'a> IntoFmtVal<'a> for &'a mut [u8] {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::Bytes(Some(self))
    }
}

impl<'a> IntoFmtVal<'a> for &'a &'a mut [u8] {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::Bytes(Some(self))
    }
}

impl<'a, const N: usize> IntoFmtVal<'a> for &'a [u8; N] {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::Bytes(Some(self))
    }
}

impl<'a, const N: usize> IntoFmtVal<'a> for &&'a [u8; N] {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::Bytes(Some(self.as_slice()))
    }
}

impl<'a, const N: usize> IntoFmtVal<'a> for &'a mut [u8; N] {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::Bytes(Some(self))
    }
}

impl<'a, const N: usize> IntoFmtVal<'a> for &'a &'a mut [u8; N] {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::Bytes(Some(self.as_slice()))
    }
}

impl<'a> IntoFmtVal<'a> for Option<&'a [u8]> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::Bytes(self)
    }
}

impl<'a> IntoFmtVal<'a> for &'a Option<&'a [u8]> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::Bytes(*self)
    }
}

impl<'a> IntoFmtVal<'a> for &&'a Option<&'a [u8]> {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::Bytes(**self)
    }
}

impl<'a> IntoFmtVal<'a> for &'a crate::api::private::validate::NvimString {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(self.as_opt_cstr())
    }
}

impl<'a> IntoFmtVal<'a> for &&'a crate::api::private::validate::NvimString {
    #[inline(always)]
    fn into_fmt_val(self) -> FmtVal<'a> {
        FmtVal::CStr(self.as_opt_cstr())
    }
}

#[inline(always)]
fn fmt_arg_val<'b, 'a>(args: &'b [FmtVal<'a>], arg_idx: &mut i32) -> &'b FmtVal<'a> {
    const ZERO: FmtVal<'static> = FmtVal::Signed(0);
    let idx = (*arg_idx - 1) as usize;
    *arg_idx += 1;
    args.get(idx).unwrap_or(&ZERO)
}

/// Formats `fmt`, whose [`FmtLayout`] is `layout`.
fn vim_vsnprintf_typval_inner<S: FormatSink>(
    out: &mut S,
    fmt: &CStr,
    layout: &FmtLayout,
    mut tvs: Option<&mut [TypVal]>,
    fmt_args: &[FmtVal<'_>],
) -> Result<(), FormatAborted> {
    let mut p: &CStr = fmt;
    let mut arg_idx: i32 = 1;

    let mut had_error = false;

    'fmt_loop: while !p.to_bytes().is_empty() {
        let p_bytes = p.to_bytes();
        if p_bytes[0] != b'%' {
            let rem = &p_bytes[1..];
            let n = 1 + rem.iter().position(|&b| b == b'%').unwrap_or(rem.len());
            out.put(&p_bytes[..n]);
            p = &p[n..];
        } else {
            let mut min_field_width: usize = 0;
            let mut precision: usize = 0;
            let mut zero_padding = false;
            let mut precision_specified = false;
            let mut justify_left = false;
            let mut alternate_form = false;
            let mut force_sign = false;
            let mut space_for_positive: i32 = 1;
            // Only numeric conversions use this, so text conversions skip
            // clearing it.
            let mut tmp: [u8; TMP_LEN];
            let uchar_arg: [u8; 1];
            let mut str_arg_slice: &[u8] = b"";
            let mut str_arg_l: usize;
            let mut number_of_zeros_to_pad: usize = 0;
            let mut zero_padding_insertion_ind: usize = 0;
            let arg_text: Option<Cow<'_, CStr>>;
            let mut pos_arg: i32 = -1;

            p = &p[1..];

            let dig_count = p
                .to_bytes()
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .count();
            if p.to_bytes().get(dig_count) == Some(&b'$') {
                let digstart = p;
                let mut uj: u32 = 0;
                if !get_unsigned_int(digstart, &mut p, &mut uj, tvs.is_some()) {
                    had_error = true;
                    break 'fmt_loop;
                }
                pos_arg = uj as i32;
                p = &p[1.min(p.to_bytes().len())..];
            }

            loop {
                match p.to_bytes().first().copied().unwrap_or(0) {
                    b'0' => {
                        zero_padding = true;
                        p = &p[1..];
                    }
                    b'-' => {
                        justify_left = true;
                        p = &p[1..];
                    }
                    b'+' => {
                        force_sign = true;
                        space_for_positive = 0;
                        p = &p[1..];
                    }
                    b' ' => {
                        force_sign = true;
                        p = &p[1..];
                    }
                    b'#' => {
                        alternate_form = true;
                        p = &p[1..];
                    }
                    b'\'' => {
                        p = &p[1..];
                    }
                    _ => break,
                }
            }

            if p.to_bytes().first() == Some(&b'*') {
                let digstart = &p[1..];
                p = digstart;

                if p.to_bytes().first().is_some_and(u8::is_ascii_digit) {
                    let mut uj: u32 = 0;
                    if !get_unsigned_int(digstart, &mut p, &mut uj, tvs.is_some()) {
                        had_error = true;
                        break 'fmt_loop;
                    }
                    arg_idx = uj as i32;
                    p = &p[1.min(p.to_bytes().len())..];
                }

                let mut j = if let Some(ref tvs_slice) = tvs {
                    tv_nr(tvs_slice, &mut arg_idx) as i32
                } else {
                    fmt_arg_val(fmt_args, &mut arg_idx).as_i64() as i32
                };

                if j > MAX_ALLOWED_STRING_WIDTH as i32 {
                    if tvs.is_some() {
                        format_overflow_error(digstart);
                        had_error = true;
                        break 'fmt_loop;
                    } else {
                        j = MAX_ALLOWED_STRING_WIDTH as i32;
                    }
                }

                if j >= 0 {
                    min_field_width = j as usize;
                } else {
                    min_field_width = (-j) as usize;
                    justify_left = true;
                }
            } else if p.to_bytes().first().is_some_and(u8::is_ascii_digit) {
                let digstart = p;
                let mut uj: u32 = 0;
                if !get_unsigned_int(digstart, &mut p, &mut uj, tvs.is_some()) {
                    had_error = true;
                    break 'fmt_loop;
                }
                min_field_width = uj as usize;
            }

            if p.to_bytes().first() == Some(&b'.') {
                p = &p[1..];
                precision_specified = true;

                if p.to_bytes().first().is_some_and(u8::is_ascii_digit) {
                    let digstart = p;
                    let mut uj: u32 = 0;
                    if !get_unsigned_int(digstart, &mut p, &mut uj, tvs.is_some()) {
                        had_error = true;
                        break 'fmt_loop;
                    }
                    precision = uj as usize;
                } else if p.to_bytes().first() == Some(&b'*') {
                    let digstart = p;
                    p = &p[1..];

                    if p.to_bytes().first().is_some_and(u8::is_ascii_digit) {
                        let mut uj: u32 = 0;
                        if !get_unsigned_int(digstart, &mut p, &mut uj, tvs.is_some()) {
                            had_error = true;
                            break 'fmt_loop;
                        }
                        arg_idx = uj as i32;
                        p = &p[1.min(p.to_bytes().len())..];
                    }

                    let mut j = if let Some(ref tvs_slice) = tvs {
                        tv_nr(tvs_slice, &mut arg_idx) as i32
                    } else {
                        fmt_arg_val(fmt_args, &mut arg_idx).as_i64() as i32
                    };

                    if j > MAX_ALLOWED_STRING_WIDTH as i32 {
                        if tvs.is_some() {
                            format_overflow_error(digstart);
                            had_error = true;
                            break 'fmt_loop;
                        } else {
                            j = MAX_ALLOWED_STRING_WIDTH as i32;
                        }
                    }

                    if j >= 0 {
                        precision = j as usize;
                    } else {
                        precision_specified = false;
                        precision = 0;
                    }
                }
            }

            let (mut int_type, modifier_len) = IntType::parse(p.to_bytes());
            p = &p[modifier_len..];

            let mut fmt_spec: u8 = p.to_bytes().first().copied().unwrap_or(0);
            match fmt_spec {
                b'i' => fmt_spec = b'd',
                b'D' => {
                    fmt_spec = b'd';
                    int_type = IntType::Long;
                }
                b'U' => {
                    fmt_spec = b'u';
                    int_type = IntType::Long;
                }
                b'O' => {
                    fmt_spec = b'o';
                    int_type = IntType::Long;
                }
                _ => {}
            }

            // A Vimscript number keeps its 64 bits unless a modifier says
            // otherwise.
            if matches!(fmt_spec, b'd' | b'u' | b'o' | b'x' | b'X')
                && tvs.is_some()
                && int_type == IntType::Int
            {
                int_type = IntType::LongLong;
            }

            if pos_arg != -1 {
                arg_idx = pos_arg;
            }

            match fmt_spec {
                b'%' | b'c' | b's' | b'S' => {
                    str_arg_l = 1;
                    match fmt_spec {
                        b'%' => {
                            str_arg_slice = p.to_bytes();
                        }
                        b'c' => {
                            let j = if let Some(ref tvs_slice) = tvs {
                                tv_nr(tvs_slice, &mut arg_idx) as i32
                            } else {
                                fmt_arg_val(fmt_args, &mut arg_idx).as_i64() as i32
                            };
                            uchar_arg = [j as u8];
                            str_arg_slice = &uchar_arg;
                        }
                        b's' | b'S' => {
                            let str_arg_opt: Option<&[u8]> = if let Some(ref mut tvs_slice) = tvs {
                                arg_text = tv_str(tvs_slice, &mut arg_idx);
                                arg_text.as_deref().map(CStr::to_bytes)
                            } else {
                                fmt_arg_val(fmt_args, &mut arg_idx).as_bytes()
                            };

                            if let Some(s_bytes) = str_arg_opt {
                                str_arg_slice = s_bytes;
                                if !precision_specified {
                                    str_arg_l = str_arg_slice.len();
                                } else if precision == 0 {
                                    str_arg_l = 0;
                                } else {
                                    str_arg_l = str_arg_slice.len().min(precision.min(0x7fffffff));
                                }
                            } else {
                                str_arg_slice = b"[NULL]";
                                str_arg_l = 6;
                            }

                            if fmt_spec == b'S' {
                                let mut off: usize = 0;
                                let mut i: usize = 0;
                                while off < str_arg_slice.len() {
                                    let cell = utf_ptr2cells(&str_arg_slice[off..]) as usize;
                                    if precision_specified && i + cell > precision {
                                        break;
                                    }
                                    i += cell;
                                    off += utfc_ptr2len(&str_arg_slice[off..]) as usize;
                                }
                                str_arg_l = off;
                                if min_field_width != 0 {
                                    min_field_width =
                                        min_field_width.wrapping_add(str_arg_l).wrapping_sub(i);
                                }
                            }
                        }
                        _ => {}
                    }
                }
                b'd' | b'u' | b'b' | b'B' | b'o' | b'x' | b'X' | b'p' => {
                    tmp = [0; TMP_LEN];
                    let mut arg_sign: i32 = 0;
                    let mut arg: i64 = 0;
                    let mut uarg: u64 = 0;
                    let mut ptr_arg: usize = 0;

                    if fmt_spec == b'p' {
                        ptr_arg = if let Some(ref tvs_slice) = tvs {
                            tv_ptr(tvs_slice, &mut arg_idx)
                        } else {
                            fmt_arg_val(fmt_args, &mut arg_idx).as_addr()
                        };
                        if ptr_arg != 0 {
                            arg_sign = 1;
                        }
                    } else if fmt_spec == b'b' || fmt_spec == b'B' {
                        uarg = if let Some(ref tvs_slice) = tvs {
                            tv_nr(tvs_slice, &mut arg_idx) as u64
                        } else {
                            fmt_arg_val(fmt_args, &mut arg_idx).as_u64()
                        };
                        arg_sign = i32::from(uarg != 0);
                    } else if fmt_spec == b'd' {
                        arg = if let Some(ref tvs_slice) = tvs {
                            wrap_signed(tv_nr(tvs_slice, &mut arg_idx), int_type.bits())
                        } else {
                            let n = fmt_arg_val(fmt_args, &mut arg_idx).as_i64();
                            wrap_signed(n, int_type.arg_bits())
                        };
                        if arg > 0 {
                            arg_sign = 1;
                        } else if arg < 0 {
                            arg_sign = -1;
                        }
                    } else {
                        uarg = if let Some(ref tvs_slice) = tvs {
                            let n = tv_nr(tvs_slice, &mut arg_idx) as u64;
                            wrap_unsigned(n, int_type.bits())
                        } else {
                            let n = fmt_arg_val(fmt_args, &mut arg_idx).as_u64();
                            wrap_unsigned(n, int_type.arg_bits())
                        };
                        arg_sign = i32::from(uarg != 0);
                    }

                    str_arg_l = 0;

                    if precision_specified {
                        zero_padding = false;
                    }

                    if fmt_spec == b'd' {
                        if force_sign && arg_sign >= 0 {
                            tmp[str_arg_l] = if space_for_positive != 0 { b' ' } else { b'+' };
                            str_arg_l += 1;
                        }
                    } else if alternate_form
                        && arg_sign != 0
                        && matches!(fmt_spec, b'x' | b'X' | b'b' | b'B')
                    {
                        tmp[str_arg_l] = b'0';
                        str_arg_l += 1;
                        tmp[str_arg_l] = fmt_spec;
                        str_arg_l += 1;
                    }

                    zero_padding_insertion_ind = str_arg_l;
                    if !precision_specified {
                        precision = 1;
                    }
                    if precision == 0 && arg_sign == 0 {
                        // empty
                    } else {
                        match fmt_spec {
                            b'p' => {
                                if ptr_arg == 0 {
                                    #[cfg(target_os = "linux")]
                                    let nil_s = "(nil)";
                                    #[cfg(not(target_os = "linux"))]
                                    let nil_s = "0x0";
                                    str_arg_l += write_fmt_to_c_buf(
                                        &mut tmp[str_arg_l..],
                                        format_args!("{nil_s}"),
                                    );
                                } else {
                                    str_arg_l += write_fmt_to_c_buf(
                                        &mut tmp[str_arg_l..],
                                        format_args!("{ptr_arg:#x}"),
                                    );
                                }
                            }
                            b'd' => {
                                str_arg_l += write_fmt_to_c_buf(
                                    &mut tmp[str_arg_l..],
                                    format_args!("{arg}"),
                                );
                            }
                            b'b' | b'B' => {
                                let mut bits = 64usize;
                                while bits > 0 {
                                    if ((uarg >> (bits - 1)) & 1) != 0 {
                                        break;
                                    }
                                    bits -= 1;
                                }
                                while bits > 0 {
                                    bits -= 1;
                                    tmp[str_arg_l] = if ((uarg >> bits) & 1) != 0 {
                                        b'1'
                                    } else {
                                        b'0'
                                    };
                                    str_arg_l += 1;
                                }
                            }
                            b'o' => {
                                str_arg_l += write_fmt_to_c_buf(
                                    &mut tmp[str_arg_l..],
                                    format_args!("{uarg:o}"),
                                );
                            }
                            b'x' => {
                                str_arg_l += write_fmt_to_c_buf(
                                    &mut tmp[str_arg_l..],
                                    format_args!("{uarg:x}"),
                                );
                            }
                            b'X' => {
                                str_arg_l += write_fmt_to_c_buf(
                                    &mut tmp[str_arg_l..],
                                    format_args!("{uarg:X}"),
                                );
                            }
                            _ => {
                                str_arg_l += write_fmt_to_c_buf(
                                    &mut tmp[str_arg_l..],
                                    format_args!("{uarg}"),
                                );
                            }
                        }

                        if zero_padding_insertion_ind < str_arg_l
                            && tmp[zero_padding_insertion_ind] == b'-'
                        {
                            zero_padding_insertion_ind += 1;
                        }
                        if zero_padding_insertion_ind + 1 < str_arg_l
                            && tmp[zero_padding_insertion_ind] == b'0'
                            && matches!(
                                tmp[zero_padding_insertion_ind + 1],
                                b'x' | b'X' | b'b' | b'B'
                            )
                        {
                            zero_padding_insertion_ind += 2;
                        }
                    }

                    {
                        let num_of_digits = str_arg_l - zero_padding_insertion_ind;
                        if alternate_form
                            && fmt_spec == b'o'
                            && !(zero_padding_insertion_ind < str_arg_l
                                && tmp[zero_padding_insertion_ind] == b'0')
                            && (!precision_specified || precision < num_of_digits + 1)
                        {
                            precision = num_of_digits + 1;
                        }
                        if num_of_digits < precision {
                            number_of_zeros_to_pad = precision - num_of_digits;
                        }
                    }

                    if !justify_left && zero_padding {
                        let n = (min_field_width as isize)
                            - ((str_arg_l + number_of_zeros_to_pad) as isize);
                        if n > 0 {
                            number_of_zeros_to_pad += n as usize;
                        }
                    }
                    str_arg_slice = &tmp;
                }
                b'f' | b'F' | b'e' | b'E' | b'g' | b'G' => {
                    tmp = [0; TMP_LEN];
                    let mut remove_trailing_zeroes = false;

                    let f = if let Some(ref tvs_slice) = tvs {
                        tv_float(tvs_slice, &mut arg_idx)
                    } else {
                        fmt_arg_val(fmt_args, &mut arg_idx).as_f64()
                    };

                    let abs_f = f.abs();

                    if fmt_spec == b'g' || fmt_spec == b'G' {
                        if (0.001..10_000_000.0).contains(&abs_f) || abs_f == 0.0 {
                            fmt_spec = if fmt_spec.is_ascii_uppercase() {
                                b'F'
                            } else {
                                b'f'
                            };
                        } else {
                            fmt_spec = if fmt_spec == b'g' { b'e' } else { b'E' };
                        }
                        remove_trailing_zeroes = true;
                    }

                    if xisinf(f) || (matches!(fmt_spec, b'f' | b'F') && abs_f > 1.0e307) {
                        crate::memory::copy_bytes_to_c_buf(
                            &mut tmp,
                            infinity_str(
                                f > 0.0,
                                fmt_spec,
                                i32::from(force_sign),
                                space_for_positive,
                            )
                            .to_bytes(),
                        );
                        str_arg_l = crate::memory::bytes_until_nul(&tmp).len();
                        zero_padding = false;
                    } else if xisnan(f) {
                        let nan_s = if fmt_spec.is_ascii_uppercase() {
                            b"NAN\0"
                        } else {
                            b"nan\0"
                        };
                        tmp[..4].copy_from_slice(nan_s);
                        str_arg_l = 3;
                        zero_padding = false;
                    } else {
                        let sign_prefix = if f.is_sign_negative() {
                            "-"
                        } else if force_sign {
                            if space_for_positive != 0 { " " } else { "+" }
                        } else {
                            ""
                        };
                        let eff_prec = if precision_specified {
                            let mut max_prec = TMP_LEN - 10;
                            if matches!(fmt_spec, b'f' | b'F') && abs_f > 1.0 {
                                max_prec -= abs_f.log10() as usize;
                            }
                            precision.min(max_prec)
                        } else {
                            6
                        };

                        if matches!(fmt_spec, b'f' | b'F') {
                            str_arg_l = write_fmt_to_c_buf(
                                &mut tmp,
                                format_args!("{sign_prefix}{abs_f:.eff_prec$}"),
                            );
                        } else {
                            let sci = format!("{abs_f:.eff_prec$e}");
                            let (mantissa, exp_str) = sci.split_once('e').unwrap_or((&sci, "0"));
                            let exp: i32 = exp_str.parse().unwrap_or(0);
                            let e_ch = if fmt_spec == b'E' { 'E' } else { 'e' };
                            str_arg_l = write_fmt_to_c_buf(
                                &mut tmp,
                                format_args!("{sign_prefix}{mantissa}{e_ch}{exp:+03}"),
                            );
                        }

                        if remove_trailing_zeroes {
                            let tp_idx = if matches!(fmt_spec, b'f' | b'F') {
                                Some(str_arg_l - 1)
                            } else {
                                let e_byte = if fmt_spec == b'e' { b'e' } else { b'E' };
                                if let Some(e_pos) =
                                    tmp[..str_arg_l].iter().position(|&b| b == e_byte)
                                {
                                    if tmp.get(e_pos + 1) == Some(&b'+') {
                                        tmp.copy_within(e_pos + 2..=str_arg_l, e_pos + 1);
                                        str_arg_l -= 1;
                                    }
                                    let i = if tmp.get(e_pos + 1) == Some(&b'-') {
                                        e_pos + 2
                                    } else {
                                        e_pos + 1
                                    };
                                    while i < str_arg_l && tmp[i] == b'0' {
                                        tmp.copy_within(i + 1..=str_arg_l, i);
                                        str_arg_l -= 1;
                                    }
                                    e_pos.checked_sub(1)
                                } else {
                                    None
                                }
                            };

                            if let Some(mut tp) = tp_idx
                                && !precision_specified
                            {
                                while tp > 2 && tmp[tp] == b'0' && tmp[tp - 1] != b'.' {
                                    tmp.copy_within(tp + 1..=str_arg_l, tp);
                                    tp -= 1;
                                    str_arg_l -= 1;
                                }
                            }
                        } else {
                            let e_byte = if fmt_spec == b'e' { b'e' } else { b'E' };
                            if let Some(tp) = tmp[..str_arg_l].iter().position(|&b| b == e_byte)
                                && matches!(tmp.get(tp + 1), Some(b'+' | b'-'))
                                && tmp.get(tp + 2) == Some(&b'0')
                                && tmp.get(tp + 3).is_some_and(u8::is_ascii_digit)
                                && tmp.get(tp + 4).is_some_and(u8::is_ascii_digit)
                            {
                                tmp.copy_within(tp + 3..=str_arg_l, tp + 2);
                                str_arg_l -= 1;
                            }
                        }
                    }

                    if zero_padding && min_field_width > str_arg_l && (tmp[0] == b'-' || force_sign)
                    {
                        number_of_zeros_to_pad = min_field_width - str_arg_l;
                        zero_padding_insertion_ind = 1;
                    }
                    str_arg_slice = &tmp;
                }
                _ => {
                    zero_padding = false;
                    justify_left = true;
                    min_field_width = 0;
                    str_arg_slice = p.to_bytes();
                    str_arg_l = usize::from(!str_arg_slice.is_empty());
                }
            }

            if !p.to_bytes().is_empty() {
                p = &p[1..];
            }

            if !justify_left && min_field_width > str_arg_l + number_of_zeros_to_pad {
                let pn = min_field_width - (str_arg_l + number_of_zeros_to_pad);
                out.put_fill(if zero_padding { b'0' } else { b' ' }, pn);
            }

            if number_of_zeros_to_pad == 0 {
                zero_padding_insertion_ind = 0;
            } else {
                out.put(&str_arg_slice[..zero_padding_insertion_ind]);
                out.put_fill(b'0', number_of_zeros_to_pad);
            }

            if str_arg_l > zero_padding_insertion_ind {
                out.put(&str_arg_slice[zero_padding_insertion_ind..str_arg_l]);
            }

            if justify_left && min_field_width > str_arg_l + number_of_zeros_to_pad {
                let pn = min_field_width - (str_arg_l + number_of_zeros_to_pad);
                out.put_fill(b' ', pn);
            }
        }
    }

    if had_error {
        return Err(FormatAborted);
    }

    if let Some(ref tvs_slice) = tvs {
        let check_idx = if layout.num_posarg != 0 {
            layout.num_posarg
        } else {
            (arg_idx - 1) as usize
        };
        if tvs_slice
            .get(check_idx)
            .is_some_and(|tv| tv.var_type() != VarType::VarUnknown)
        {
            emsg(gettext(E_TOO_MANY_ARGS));
        }
    }

    Ok(())
}

pub fn format_to_buf_fmt(str_out: &mut [u8], fmt: Option<&CStr>, args: &[FmtVal<'_>]) -> i32 {
    let fmt = fmt.unwrap_or(c"");
    let Ok(layout) = parse_fmt_types(fmt, None) else {
        return 0;
    };
    let mut out = TruncatingBuf::new(str_out);
    match vim_vsnprintf_typval_inner(&mut out, fmt, &layout, None, args) {
        Ok(()) => out.finish() as i32,
        Err(FormatAborted) => 0,
    }
}

pub fn format_to_buf_add_fmt(str_out: &mut [u8], fmt: Option<&CStr>, args: &[FmtVal<'_>]) -> i32 {
    let len = crate::memory::bytes_until_nul(str_out).len();
    if len >= str_out.len() {
        return 0;
    }
    format_to_buf_fmt(&mut str_out[len..], fmt, args)
}

pub fn format_to_buf_safelen_fmt(
    str_out: &mut [u8],
    fmt: Option<&CStr>,
    args: &[FmtVal<'_>],
) -> usize {
    if str_out.is_empty() {
        return 0;
    }
    let str_l = format_to_buf_fmt(str_out, fmt, args);
    if str_l < 0 {
        str_out[0] = 0;
        return 0;
    }
    let len = str_l as usize;
    if len >= str_out.len() {
        str_out.len() - 1
    } else {
        len
    }
}

#[macro_export]
macro_rules! format_to_buf {
    ($str_out:expr, $fmt:expr $(, $arg:expr)* $(,)?) => {
        match (
            $crate::strings::IntoFmtVal::into_fmt_val(&$fmt),
            [$($crate::strings::IntoFmtVal::into_fmt_val(&$arg)),*],
        ) {
            (ref fmt_val, ref args_val) => {
                $crate::strings::format_to_buf_fmt($str_out, fmt_val.as_cstr(), args_val)
            }
        }
    };
}
pub use format_to_buf;

#[macro_export]
macro_rules! format_to_buf_add {
    ($str_out:expr, $fmt:expr $(, $arg:expr)* $(,)?) => {
        match (
            $crate::strings::IntoFmtVal::into_fmt_val(&$fmt),
            [$($crate::strings::IntoFmtVal::into_fmt_val(&$arg)),*],
        ) {
            (ref fmt_val, ref args_val) => {
                $crate::strings::format_to_buf_add_fmt($str_out, fmt_val.as_cstr(), args_val)
            }
        }
    };
}
pub use format_to_buf_add;

#[macro_export]
macro_rules! format_to_buf_safelen {
    ($str_out:expr, $fmt:expr $(, $arg:expr)* $(,)?) => {
        match (
            $crate::strings::IntoFmtVal::into_fmt_val(&$fmt),
            [$($crate::strings::IntoFmtVal::into_fmt_val(&$arg)),*],
        ) {
            (ref fmt_val, ref args_val) => {
                $crate::strings::format_to_buf_safelen_fmt($str_out, fmt_val.as_cstr(), args_val)
            }
        }
    };
}
use crate::cmdexpand::MB_MAXBYTES;
use crate::eval::K_LIST_LEN_UNKNOWN_CONST;
use crate::regexp::NUMBUFLEN;
pub use format_to_buf_safelen;

/// Formats `fmt` with Vimscript arguments, as `printf()` does. The text
/// ends at the first NUL, which only `%c` can produce.
///
/// Errors are reported as messages, and the text formatted before an error
/// is returned; `printf()` decides from `did_emsg` whether to use it.
pub fn format_typval(fmt: &CStr, tvs: &mut [TypVal]) -> Vec<NonZero<u8>> {
    let Ok(layout) = parse_fmt_types(fmt, Some(tvs)) else {
        return Vec::new();
    };
    let mut out = CText::with_capacity(layout.len_hint);
    let _ = vim_vsnprintf_typval_inner(&mut out, fmt, &layout, Some(tvs), &[]);
    out.bytes
}

pub fn reverse_text(bytes: &[u8]) -> std::ffi::CString {
    let len = bytes.len();
    let mut rev = vec![0u8; len];
    let mut s_i: usize = 0;
    let mut rev_i: usize = len;
    while s_i < len {
        let mb_len = utfc_slice2len(&bytes[s_i..]);
        rev_i -= mb_len;
        rev[rev_i..rev_i + mb_len].copy_from_slice(&bytes[s_i..s_i + mb_len]);
        s_i += mb_len;
    }
    crate::memory::bytes_to_cstring(&rev)
}

pub fn strrep(src_bytes: &[u8], what_bytes: &[u8], rep_bytes: &[u8]) -> Option<std::ffi::CString> {
    if what_bytes.is_empty() {
        return None;
    }

    let mut count: usize = 0;
    let mut idx: usize = 0;
    while idx + what_bytes.len() <= src_bytes.len() {
        if let Some(rel) = src_bytes[idx..]
            .windows(what_bytes.len())
            .position(|w| w == what_bytes)
        {
            count += 1;
            idx += rel + what_bytes.len();
        } else {
            break;
        }
    }

    if count == 0 {
        return None;
    }

    let total_len = (src_bytes.len() + count * rep_bytes.len()) - count * what_bytes.len();
    let mut ret = Vec::with_capacity(total_len);
    let mut cur: usize = 0;
    while cur + what_bytes.len() <= src_bytes.len() {
        if let Some(rel) = src_bytes[cur..]
            .windows(what_bytes.len())
            .position(|w| w == what_bytes)
        {
            ret.extend_from_slice(&src_bytes[cur..cur + rel]);
            ret.extend_from_slice(rep_bytes);
            cur += rel + what_bytes.len();
        } else {
            break;
        }
    }
    ret.extend_from_slice(&src_bytes[cur..]);

    Some(crate::memory::bytes_to_cstring(&ret))
}

fn byteidx_common(argvars: &mut [TypVal], rettv: &mut TypVal, comp: bool) {
    rettv.value = crate::eval::typval::TvValue::Number(-1);

    let str_ = tv_get_string_chk(&argvars[0]);
    let mut idx = tv_get_number_chk(&argvars[1], None);
    let Some(str_cstr) = str_ else {
        return;
    };
    if idx < 0 {
        return;
    }
    let bytes = str_cstr.to_bytes();

    let mut utf16idx: Varnumber = 0;
    if argvars[2].var_type() != VarType::VarUnknown {
        let mut error = false;
        utf16idx = tv_get_bool_chk(&argvars[2], Some(&mut error));
        if error {
            return;
        }
        if !(0..=1).contains(&utf16idx) {
            semsg!(gettext(E_USING_NUMBER_AS_BOOL_NR), utf16idx,);
            return;
        }
    }

    let slice2len: fn(&[u8]) -> usize = if comp { utf_slice2len } else { utfc_slice2len };

    let mut off = 0usize;
    while idx > 0 {
        if off >= bytes.len() {
            return;
        }
        let rest = &bytes[off..];
        if utf16idx != 0 {
            let clen = slice2len(rest);
            let c = if clen > 1 {
                utf_slice2char(rest)
            } else {
                i32::from(rest[0])
            };
            if c > 0xFFFF {
                idx -= 1;
            }
            if idx > 0 {
                off += clen;
            }
        } else {
            off += slice2len(rest);
        }
        idx -= 1;
    }
    rettv.value = crate::eval::typval::TvValue::Number(off as Varnumber);
}

pub fn f_byteidx(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    byteidx_common(argvars, rettv, false);
}

pub fn f_byteidxcomp(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    byteidx_common(argvars, rettv, true);
}

pub fn f_charidx(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(-1);

    if !tv_check_for_string_arg(argvars, 0)
        || !tv_check_for_number_arg(argvars, 1)
        || !tv_check_for_opt_bool_arg(argvars, 2)
        || (argvars[2].var_type() != VarType::VarUnknown && !tv_check_for_opt_bool_arg(argvars, 3))
    {
        return;
    }

    let str_ = tv_get_string_chk(&argvars[0]);
    let mut idx = tv_get_number_chk(&argvars[1], None);
    let Some(str_cstr) = str_ else {
        return;
    };
    if idx < 0 {
        return;
    }
    let bytes = str_cstr.to_bytes();

    let mut countcc: Varnumber = 0;
    let mut utf16idx: Varnumber = 0;
    if argvars[2].var_type() != VarType::VarUnknown {
        countcc = tv_get_bool(&argvars[2]);
        if argvars[3].var_type() != VarType::VarUnknown {
            utf16idx = tv_get_bool(&argvars[3]);
        }
    }

    let slice2len: fn(&[u8]) -> usize = if countcc != 0 {
        utf_slice2len
    } else {
        utfc_slice2len
    };

    let mut off = 0usize;
    let mut len: i32 = 0;
    while if utf16idx != 0 {
        idx >= 0
    } else {
        off <= idx as usize
    } {
        if off >= bytes.len() {
            if if utf16idx != 0 {
                idx == 0
            } else {
                off == idx as usize
            } {
                rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(len));
            }
            return;
        }
        let rest = &bytes[off..];
        if utf16idx != 0 {
            idx -= 1;
            let clen = slice2len(rest);
            let c = if clen > 1 {
                utf_slice2char(rest)
            } else {
                i32::from(rest[0])
            };
            if c > 0xFFFF {
                idx -= 1;
            }
        }
        off += slice2len(rest);
        len += 1;
    }

    rettv.value =
        crate::eval::typval::TvValue::Number(if len > 0 { Varnumber::from(len - 1) } else { 0 });
}

pub fn f_str2list(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    tv_list_alloc_ret(rettv, K_LIST_LEN_UNKNOWN_CONST);
    let s_cow = tv_get_string(&argvars[0]);
    let mut p = s_cow.to_bytes();
    while !p.is_empty() {
        tv_list_append_number(rettv.value.list_ref(), Varnumber::from(utf_ptr2char(p)));
        let step = (utf_ptr2len(p) as usize).min(p.len());
        p = &p[step..];
    }
}

pub fn f_str2nr(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut base: i32 = 10;
    let mut what: i32 = 0;

    if argvars[1].var_type() != VarType::VarUnknown {
        base = tv_get_number(&argvars[1]) as i32;
        if !matches!(base, 2 | 8 | 10 | 16) {
            emsg(gettext(E_INVARG));
            return;
        }
        if argvars[2].var_type() != VarType::VarUnknown && tv_get_bool(&argvars[2]) != 0 {
            what |= STR2NR_QUOTE;
        }
    }

    let s_cow = tv_get_string(&argvars[0]);
    let mut p = crate::charset::skipwhite_slice(s_cow.to_bytes());
    let isneg = p.first() == Some(&b'-');
    if matches!(p.first(), Some(b'+' | b'-')) {
        p = crate::charset::skipwhite_slice(&p[1..]);
    }
    match base {
        2 => what |= STR2NR_BIN | STR2NR_FORCE,
        8 => what |= STR2NR_OCT | STR2NR_OOCT | STR2NR_FORCE,
        16 => what |= STR2NR_HEX | STR2NR_FORCE,
        _ => {}
    }
    let mut n: Varnumber = 0;
    vim_str2nr(p, None, None, what, Some(&mut n), None, 0, false, None);
    rettv.value = crate::eval::typval::TvValue::Number(if isneg { -n } else { n });
}

pub fn f_strgetchar(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(-1);

    let Some(str_cstr) = tv_get_string_chk(&argvars[0]) else {
        return;
    };
    let mut error = false;
    let mut charidx = tv_get_number_chk(&argvars[1], Some(&mut error));
    if error {
        return;
    }

    let str_bytes = str_cstr.to_bytes();
    let len = str_bytes.len();
    let mut byteidx: usize = 0;
    while charidx >= 0 && byteidx < len {
        if charidx == 0 {
            rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(utf_ptr2char(
                &str_bytes[byteidx..],
            )));
            break;
        }
        charidx -= 1;
        byteidx += utf_ptr2len(&str_bytes[byteidx..]) as usize;
    }
}

pub fn f_stridx(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(-1);

    let mut buf = [0u8; NUMBUFLEN];
    let needle = tv_get_string_chk(&argvars[1]);
    let Some(haystack_cstr) = tv_get_string_buf_chk(&argvars[0], &mut buf) else {
        return;
    };
    let Some(needle) = needle else {
        return;
    };
    let hay_full = haystack_cstr.to_bytes();
    let mut start_off = 0usize;
    if argvars[2].var_type() != VarType::VarUnknown {
        let mut error = false;
        let start_idx = tv_get_number_chk(&argvars[2], Some(&mut error)) as isize;
        if error || start_idx >= hay_full.len() as isize {
            return;
        }
        if start_idx >= 0 {
            start_off = start_idx as usize;
        }
    }

    let hay_bytes = &hay_full[start_off..];
    let needle_bytes = needle.to_bytes();
    if needle_bytes.is_empty() {
        rettv.value = crate::eval::typval::TvValue::Number(start_off as Varnumber);
    } else if let Some(pos) = hay_bytes
        .windows(needle_bytes.len())
        .position(|w| w == needle_bytes)
    {
        rettv.value = crate::eval::typval::TvValue::Number((start_off + pos) as Varnumber);
    }
}

pub fn f_string(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let encoded = encode_tv2string(&mut argvars[0], None);
    crate::eval::typval::tv_set_string(rettv, Some(encoded.as_c_str()));
}

pub fn f_strlen(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(
        tv_get_string(&argvars[0]).to_bytes().len() as Varnumber
    );
}

fn strchar_common(argvars: &mut [TypVal], rettv: &mut TypVal, skipcc: bool) {
    let s_cow = tv_get_string(&argvars[0]);
    let mut s = s_cow.to_bytes();
    let mut len: Varnumber = 0;
    let func_mb_ptr2char_adv: fn(&mut &[u8]) -> i32 = if skipcc {
        mb_ptr2char_adv
    } else {
        mb_cptr2char_adv
    };
    while !s.is_empty() {
        func_mb_ptr2char_adv(&mut s);
        len += 1;
    }
    rettv.value = crate::eval::typval::TvValue::Number(len);
}

pub fn f_strcharlen(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    strchar_common(argvars, rettv, true);
}

pub fn f_strchars(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut skipcc: Varnumber = 0;
    if argvars[1].var_type() != VarType::VarUnknown {
        let mut error = false;
        skipcc = tv_get_bool_chk(&argvars[1], Some(&mut error));
        if error {
            return;
        }
        if !(0..=1).contains(&skipcc) {
            semsg!(gettext(E_USING_NUMBER_AS_BOOL_NR), skipcc,);
            return;
        }
    }
    strchar_common(argvars, rettv, skipcc != 0);
}

pub fn f_strutf16len(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(-1);

    if !tv_check_for_string_arg(argvars, 0) || !tv_check_for_opt_bool_arg(argvars, 1) {
        return;
    }

    let mut countcc: Varnumber = 0;
    if argvars[1].var_type() != VarType::VarUnknown {
        countcc = tv_get_bool(&argvars[1]);
    }

    let s_cow = tv_get_string(&argvars[0]);
    let mut s = s_cow.to_bytes();
    let mut len: Varnumber = 0;
    let func_mb_ptr2char_adv: fn(&mut &[u8]) -> i32 = if countcc != 0 {
        mb_cptr2char_adv
    } else {
        mb_ptr2char_adv
    };
    while !s.is_empty() {
        let ch = func_mb_ptr2char_adv(&mut s);
        if ch > 0xFFFF {
            len += 1;
        }
        len += 1;
    }
    rettv.value = crate::eval::typval::TvValue::Number(len);
}

pub fn f_strdisplaywidth(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let s = tv_get_string(&argvars[0]);
    let mut col: i32 = 0;
    if argvars[1].var_type() != VarType::VarUnknown {
        col = tv_get_number(&argvars[1]) as i32;
    }
    rettv.value =
        crate::eval::typval::TvValue::Number(Varnumber::from(linetabsize_col(col, &s) - col));
}

pub fn f_strwidth(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let s = tv_get_string(&argvars[0]);
    let mut width = 0;
    let mut ci = utf_slice2_str_char_info(s.to_bytes());
    while !ci.ptr.is_empty() {
        let cli = utf_cluster_info(ci);
        // Unlike display width, strwidth() counts controls and invalid bytes as one cell.
        width += Varnumber::from(if ci.chr.value < 0x80 { 1 } else { cli.cells });
        ci = cli.next;
    }
    rettv.value = crate::eval::typval::TvValue::Number(width);
}

pub fn f_strcharpart(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let p_cstr = tv_get_string(&argvars[0]);
    let p_bytes = p_cstr.to_bytes();
    let slen = p_bytes.len();

    let mut nbyte: i32 = 0;
    let mut skipcc: Varnumber = 0;
    let mut error = false;
    let mut nchar = tv_get_number_chk(&argvars[1], Some(&mut error));
    if !error {
        if argvars[2].var_type() != VarType::VarUnknown
            && argvars[3].var_type() != VarType::VarUnknown
        {
            skipcc = tv_get_bool_chk(&argvars[3], Some(&mut error));
            if error {
                return;
            }
            if !(0..=1).contains(&skipcc) {
                semsg!(gettext(E_USING_NUMBER_AS_BOOL_NR), skipcc,);
                return;
            }
        }

        if nchar > 0 {
            while nchar > 0 && (nbyte as usize) < slen {
                if skipcc != 0 {
                    nbyte += utfc_ptr2len(&p_bytes[nbyte as usize..]);
                } else {
                    nbyte += utf_ptr2len(&p_bytes[nbyte as usize..]);
                }
                nchar -= 1;
            }
        } else {
            nbyte = nchar as i32;
        }
    }
    let mut len: i32 = 0;
    if argvars[2].var_type() != VarType::VarUnknown {
        let mut charlen = tv_get_number(&argvars[2]) as i32;
        while charlen > 0 && nbyte + len < slen as i32 {
            let off = nbyte + len;
            if off < 0 {
                len += 1;
            } else if skipcc != 0 {
                len += utfc_ptr2len(&p_bytes[off as usize..]);
            } else {
                len += utf_ptr2len(&p_bytes[off as usize..]);
            }
            charlen -= 1;
        }
    } else {
        len = (slen as i32) - nbyte;
    }

    if nbyte < 0 {
        len += nbyte;
        nbyte = 0;
    } else if (nbyte as usize) > slen {
        nbyte = slen as i32;
    }
    if len < 0 {
        len = 0;
    } else if nbyte + len > slen as i32 {
        len = (slen as i32) - nbyte;
    }

    crate::eval::typval::tv_set_string_len(
        rettv,
        Some(&p_bytes[nbyte as usize..(nbyte + len) as usize]),
    );
}

pub fn f_strpart(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut error = false;
    let p_cstr = tv_get_string(&argvars[0]);
    let p_bytes = p_cstr.to_bytes();
    let slen = p_bytes.len() as Varnumber;

    let mut n = tv_get_number_chk(&argvars[1], Some(&mut error));
    let mut len = if error {
        0
    } else if argvars[2].var_type() != VarType::VarUnknown {
        tv_get_number(&argvars[2])
    } else {
        slen - n
    };

    if n < 0 {
        len += n;
        n = 0;
    } else if n > slen {
        n = slen;
    }
    if len < 0 {
        len = 0;
    } else if n + len > slen {
        len = slen - n;
    }

    if argvars[2].var_type() != VarType::VarUnknown && argvars[3].var_type() != VarType::VarUnknown
    {
        let mut off = n;
        while off < slen && len > 0 {
            off += Varnumber::from(utfc_ptr2len(&p_bytes[off as usize..]));
            len -= 1;
        }
        len = off - n;
    }

    crate::eval::typval::tv_set_string_len(rettv, Some(&p_bytes[n as usize..(n + len) as usize]));
}

pub fn f_strridx(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut buf = [0u8; NUMBUFLEN];
    let needle = tv_get_string_chk(&argvars[1]);
    let haystack = tv_get_string_buf_chk(&argvars[0], &mut buf);

    rettv.value = crate::eval::typval::TvValue::Number(-1);
    let Some(haystack) = haystack else {
        return;
    };
    let Some(needle) = needle else {
        return;
    };

    let hay_bytes = haystack.to_bytes();
    let needle_bytes = needle.to_bytes();
    let haystack_len = hay_bytes.len();
    let end_idx: isize = if argvars[2].var_type() != VarType::VarUnknown {
        let idx = tv_get_number_chk(&argvars[2], None) as isize;
        if idx < 0 {
            return;
        }
        idx
    } else {
        haystack_len as isize
    };

    if needle_bytes.is_empty() {
        rettv.value =
            crate::eval::typval::TvValue::Number(end_idx.min(haystack_len as isize) as Varnumber);
        return;
    }

    let max_start = (end_idx as usize).min(haystack_len);
    let mut lastmatch: Option<usize> = None;
    let mut cur: usize = 0;
    while cur <= max_start && cur + needle_bytes.len() <= haystack_len {
        if let Some(rel) = hay_bytes[cur..]
            .windows(needle_bytes.len())
            .position(|w| w == needle_bytes)
        {
            let pos = cur + rel;
            if pos > max_start {
                break;
            }
            lastmatch = Some(pos);
            cur = pos + 1;
        } else {
            break;
        }
    }

    if let Some(pos) = lastmatch {
        rettv.value = crate::eval::typval::TvValue::Number(pos as Varnumber);
    }
}

pub fn f_strtrans(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let trans = transstr(tv_get_string(&argvars[0]).to_bytes(), true);
    crate::eval::typval::tv_set_string(rettv, Some(trans.as_c_str()));
}

pub fn f_utf16idx(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::Number(-1);

    if !tv_check_for_string_arg(argvars, 0)
        || !tv_check_for_opt_number_arg(argvars, 1)
        || !tv_check_for_opt_bool_arg(argvars, 2)
        || (argvars[2].var_type() != VarType::VarUnknown && !tv_check_for_opt_bool_arg(argvars, 3))
    {
        return;
    }

    let str_ = tv_get_string_chk(&argvars[0]);
    let mut idx = tv_get_number_chk(&argvars[1], None);
    let Some(str_cstr) = str_ else {
        return;
    };
    if idx < 0 {
        return;
    }
    let bytes = str_cstr.to_bytes();

    let mut countcc: Varnumber = 0;
    let mut charidx: Varnumber = 0;
    if argvars[2].var_type() != VarType::VarUnknown {
        countcc = tv_get_bool(&argvars[2]);
        if argvars[3].var_type() != VarType::VarUnknown {
            charidx = tv_get_bool(&argvars[3]);
        }
    }

    let slice2len: fn(&[u8]) -> usize = if countcc != 0 {
        utf_slice2len
    } else {
        utfc_slice2len
    };

    let mut off = 0usize;
    let mut len: i32 = 0;
    let mut utf16idx: i32 = 0;
    while if charidx != 0 {
        idx >= 0
    } else {
        off <= idx as usize
    } {
        if off >= bytes.len() {
            if if charidx != 0 {
                idx == 0
            } else {
                off == idx as usize
            } {
                rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(len));
            }
            return;
        }
        let rest = &bytes[off..];
        utf16idx = len;
        let clen = slice2len(rest);
        let c = if clen > 1 {
            utf_slice2char(rest)
        } else {
            i32::from(rest[0])
        };
        if c > 0xFFFF {
            len += 1;
        }
        off += clen;
        if charidx != 0 {
            idx -= 1;
        }
        len += 1;
    }

    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(utf16idx));
}

pub fn f_tolower(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let lower = strcase_save(tv_get_string(&argvars[0]).to_bytes(), false);
    crate::eval::typval::tv_set_string(rettv, Some(lower.as_c_str()));
}

pub fn f_toupper(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let upper = strcase_save(tv_get_string(&argvars[0]).to_bytes(), true);
    crate::eval::typval::tv_set_string(rettv, Some(upper.as_c_str()));
}

pub fn f_tr(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut buf = [0u8; NUMBUFLEN];
    let mut buf2 = [0u8; NUMBUFLEN];

    let in_str_cow = tv_get_string(&argvars[0]);
    let mut in_str = in_str_cow.to_bytes();
    let fromstr_cstr = tv_get_string_buf_chk(&argvars[1], &mut buf);
    let tostr_cstr = tv_get_string_buf_chk(&argvars[2], &mut buf2);

    rettv.value = crate::eval::typval::TvValue::NULL_STRING;
    let (Some(fromstr_cstr), Some(tostr_cstr)) = (fromstr_cstr, tostr_cstr) else {
        return;
    };
    let fromstr = fromstr_cstr.to_bytes();
    let tostr = tostr_cstr.to_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(80);

    let mut first = true;
    while !in_str.is_empty() {
        let mut cpstr = in_str;
        let inlen = (utfc_ptr2len(in_str) as usize).min(in_str.len());
        let mut cplen = inlen;
        let mut idx: i32 = 0;
        let mut p = fromstr;
        while !p.is_empty() {
            let fromlen = (utfc_ptr2len(p) as usize).min(p.len());
            let in_slice = &in_str[..inlen];
            let p_slice = &p[..fromlen];
            if fromlen == inlen && in_slice == p_slice {
                let mut tp = tostr;
                while !tp.is_empty() {
                    let tolen = (utfc_ptr2len(tp) as usize).min(tp.len());
                    if idx == 0 {
                        idx -= 1;
                        cplen = tolen;
                        cpstr = tp;
                        break;
                    }
                    idx -= 1;
                    tp = &tp[tolen..];
                }
                if tp.is_empty() {
                    semsg!(gettext(E_INVARG2), fromstr_cstr);
                    return;
                }
                break;
            }
            idx += 1;
            p = &p[fromlen..];
        }

        if first && ptr::eq(cpstr.as_ptr(), in_str.as_ptr()) {
            first = false;
            let mut tp = tostr;
            while !tp.is_empty() {
                let tolen = (utfc_ptr2len(tp) as usize).min(tp.len());
                idx -= 1;
                tp = &tp[tolen..];
            }
            if idx != 0 {
                semsg!(gettext(E_INVARG2), fromstr_cstr);
                return;
            }
        }

        out.extend_from_slice(&cpstr[..cplen.min(cpstr.len())]);

        in_str = &in_str[inlen..];
    }

    crate::eval::typval::tv_set_string_len(rettv, Some(&out));
}

pub fn f_trim(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut buf1 = [0u8; NUMBUFLEN];
    let mut buf2 = [0u8; NUMBUFLEN];
    let head_opt = tv_get_string_buf_chk(&argvars[0], &mut buf1);
    let mut mask: Option<&[u8]> = None;
    let mut dir: i32 = 0;

    rettv.value = crate::eval::typval::TvValue::NULL_STRING;
    let Some(head_cstr) = head_opt else {
        return;
    };
    let bytes = head_cstr.to_bytes();

    if !tv_check_for_opt_string_arg(argvars, 1) {
        return;
    }

    if argvars[1].var_type() == VarType::VarString {
        if let Some(m) = tv_get_string_buf_chk(&argvars[1], &mut buf2)
            && !m.to_bytes().is_empty()
        {
            mask = Some(m.to_bytes());
        }

        if argvars[2].var_type() != VarType::VarUnknown {
            let mut error = false;
            dir = tv_get_number_chk(&argvars[2], Some(&mut error)) as i32;
            if error {
                return;
            }
            if !(0..=2).contains(&dir) {
                semsg!(gettext(E_INVARG2), tv_get_string(&argvars[2]),);
                return;
            }
        }
    }

    let matches_mask = |c1: i32| -> bool {
        if let Some(m) = mask {
            let mut i = 0usize;
            while i < m.len() {
                if c1 == utf_slice2char(&m[i..]) {
                    return true;
                }
                i += utfc_slice2len(&m[i..]);
            }
            false
        } else {
            c1 <= b' ' as i32 || c1 == 0xa0
        }
    };

    let mut start = 0usize;
    if dir == 0 || dir == 1 {
        while start < bytes.len() {
            let rest = &bytes[start..];
            let c1 = utf_slice2char(rest);
            if !matches_mask(c1) {
                break;
            }
            start += utfc_slice2len(rest);
        }
    }

    let tail_slice = &bytes[start..];
    let mut end = tail_slice.len();
    if dir == 0 || dir == 2 {
        while end > 0 {
            let prev = end - (utf_head_off_slice(tail_slice, end - 1) as usize + 1);
            let c1 = utf_slice2char(&tail_slice[prev..]);
            if !matches_mask(c1) {
                break;
            }
            end = prev;
        }
    }
    let trimmed = &tail_slice[..end];
    crate::eval::typval::tv_set_string_len(rettv, Some(trimmed));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both searches find what a byte-by-byte search finds, wherever the hit is in a word or in
    /// the bytes after the last word, among bytes that a word-at-a-time test could mistake.
    #[test]
    fn find_byte_and_find_pair_or_non_ascii_match_a_plain_search() {
        let (a, b) = (b's', b'S');
        let fillers = [0x00, a - 1, a + 1, a ^ 0x80, a ^ 0x81, b + 1, 0x7f, 0xff];
        for len in 0usize..=19 {
            for fill in fillers {
                for hit in [a, b, 0x80] {
                    for at in 0..=len {
                        for last_a in [false, true] {
                            let mut hay = vec![fill; len];
                            if at < len {
                                hay[at] = hit;
                            }
                            if last_a && len > 0 {
                                hay[len - 1] = a;
                            }
                            let plain = hay.iter().position(|&x| x == a);
                            assert_eq!(find_byte(a, &hay), plain, "{hay:?}");
                            let plain = hay.iter().position(|&x| x == a || x == b || !x.is_ascii());
                            assert_eq!(find_pair_or_non_ascii(a, b, &hay), plain, "{hay:?}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn wrap_keeps_the_low_bits_as_a_c_cast_does() {
        assert_eq!(wrap_signed(0x1_0000_0001, 32), 1);
        assert_eq!(wrap_signed(0x8000_0000, 32), -0x8000_0000);
        assert_eq!(wrap_signed(-0x8000_0001, 32), 0x7fff_ffff);
        assert_eq!(wrap_signed(0x1_8001, 16), -32767);
        assert_eq!(wrap_signed(i64::MIN, 64), i64::MIN);
        assert_eq!(wrap_unsigned(u64::MAX, 32), 0xffff_ffff);
        assert_eq!(wrap_unsigned(u64::MAX, 16), 0xffff);
        assert_eq!(wrap_unsigned(u64::MAX, 64), u64::MAX);
    }

    #[test]
    fn vim_strnsave_unquoted_and_strrep_and_format_typeof_work() {
        let unquoted = vim_strnsave_unquoted(b"\"/bin/sh\"");
        assert_eq!(unquoted.to_str().unwrap(), "/bin/sh");

        let rep = strrep(b"foo bar foo", b"foo", b"baz").unwrap();
        assert_eq!(rep.to_str().unwrap(), "baz bar baz");

        let cat = concat_str(b"hello ", b"world");
        assert_eq!(cat.to_str().unwrap(), "hello world");

        assert_eq!(format_typeof(b"lld"), TYPE_LONGLONGINT);
        assert_eq!(format_typeof(b"zu"), TYPE_SIZET);

        assert_eq!(crate::charset::parse_i64_prefix(b"  -1234px"), -1234);
        assert_eq!(crate::charset::parse_i64_prefix(b" +56789"), 56789);
        let (v, end) = strtod(c"  -12.5e2px");
        assert_eq!(v, -1250.0);
        assert_eq!(end.to_bytes()[0], b'p');
        assert_eq!(strtod(c"0x1.8p+2").0, 6.0);
        assert!(strtod(c"-INF").0.is_infinite());
        assert!(strtod(c"NaN").0.is_nan());
    }

    #[test]
    fn format_to_buf_macros_format_correctly() {
        let mut buf = [0u8; 64];
        let n = format_to_buf!(
            &mut buf[..],
            c"%s %d %x %06b",
            c"val",
            -42,
            0xdeadbeef_u32,
            12_u64,
        );
        assert_eq!(n, 23);
        assert_eq!(
            crate::memory::bytes_as_cstr(&buf).to_str().unwrap(),
            "val -42 deadbeef 001100"
        );

        let added = format_to_buf_add!(&mut buf[..], c" %2$s %1$d", 7, c"ok");
        assert_eq!(added, 5);
        assert_eq!(
            crate::memory::bytes_as_cstr(&buf).to_str().unwrap(),
            "val -42 deadbeef 001100 ok 7"
        );

        let mut small = [0u8; 5];
        let safelen = format_to_buf_safelen!(&mut small[..], c"hello world",);
        assert_eq!(safelen, 4);
        assert_eq!(
            crate::memory::bytes_as_cstr(&small).to_str().unwrap(),
            "hell"
        );
    }

    #[test]
    fn rc_slice_shared_cursor_and_mutation() {
        use crate::option_vars::RcSlice;
        let base = RcSlice::from_cstr(c"  setlocal number | echo 1");
        let after_ws = base.skipwhite();
        assert_eq!(after_ws.first_byte(), b's');
        assert_eq!(after_ws.offset_from(&base), 2);
        assert_eq!(after_ws.as_bytes(), b"setlocal number | echo 1");

        let mut arg = after_ws.skiptowhite().skipwhite();
        assert_eq!(arg.as_cstr(), c"number | echo 1");
        let sub_cstr = &base.as_cstr()[11..];
        let advanced = base.advance_to_cstr(sub_cstr);
        assert!(advanced.shares_buf(&base));
        assert!(advanced.same_pos(&arg));
        assert_eq!(advanced.offset(), 11);
        assert_eq!(advanced.offset_from(&after_ws), 9);

        let sub_bytes = &base.as_bytes()[11..];
        let advanced_bytes = base.advance_to_slice(sub_bytes);
        assert!(advanced_bytes.shares_buf(&base));
        assert!(advanced_bytes.same_pos(&arg));

        arg.cstr_buf_mut()[6] = 0;
        assert_eq!(arg.as_cstr(), c"number");
        assert_eq!(arg.as_bytes(), b"number");
        assert_eq!(base.as_cstr(), c"  setlocal number | echo 1");

        let mut cmd = RcSlice::from_cstr(c"edit ++enc=utf-16be ++bad=_ Xfile");
        let mut eap_arg = cmd.wrapping_add(5);
        let mut nextcmd = RcSlice::NULL;
        cmd.mutate_in_place(&mut [&mut eap_arg, &mut nextcmd], false, |v| {
            v[11..19].make_ascii_lowercase();
            v[19] = 0;
        });
        assert!(eap_arg.shares_buf(&cmd));
        eap_arg = eap_arg.wrapping_add(15);
        assert_eq!(eap_arg.offset_from(&cmd), 20);
        assert_eq!(eap_arg.as_bytes(), b"++bad=_ Xfile");
    }

    #[test]
    fn vim_strsave_escaped_unquoted_strchr_strcase_and_reverse() {
        let _guard = crate::globals::TEST_GLOBAL_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        {
            crate::option_vars::opt_vars().cmp_flags.set(
                crate::mbyte::K_OPT_CMP_FLAG_INTERNAL | crate::mbyte::K_OPT_CMP_FLAG_KEEPASCII,
            );

            for (s, esc, expected) in [
                (b"abcd" as &[u8], b"abcd" as &[u8], "\\a\\b\\c\\d"),
                (b"abcd", b"ab", "\\a\\bcd"),
                (b"text \n text", b"", "text \n text"),
                (b"", b"\r", ""),
                (b"some text", b"a", "some text"),
            ] {
                let res = vim_strsave_escaped(s, esc);
                assert_eq!(res.to_str().unwrap(), expected);
            }

            for (s, len, expected) in [
                (c"-c", 2usize, "-c"),
                (c"", 0, ""),
                (c"-c", 0, ""),
                (c"-c", 1, "-"),
                (c"\"-c", 2, "-"),
                (c"\"/bin/sh\"", 9, "/bin/sh"),
                (c"/Program\" \"Files/sh", 19, "/Program Files/sh"),
                (c"/\"\"Program\" \"Files/sh", 21, "/Program Files/sh"),
                (
                    c"/\"\\\"\"Program Files\"\\\"\"/sh",
                    25,
                    "/\"Program Files\"/sh",
                ),
                (
                    c"/\"\\\\\"Program Files\"\\\\foo\"/sh",
                    28,
                    "/\\Program Files\\foo/sh",
                ),
                (c"/Program\" Files/sh", 18, "/Program Files/sh"),
                (c"\"", 1, ""),
                (c"/Program\" Files/sh\\", 19, "/Program Files/sh\\"),
                (c"/Program\\ Files/sh\\", 19, "/Program\\ Files/sh\\"),
                (c"/Program\"\\n\"Files/sh", 20, "/Program\\nFiles/sh"),
            ] {
                let res = vim_strnsave_unquoted(&s.to_bytes()[..len]);
                assert_eq!(res.to_str().unwrap(), expected);
            }

            let s_abc = c"abc";
            assert!(!crate::strings::vim_haschr(s_abc, 0));
            assert!(!crate::strings::vim_haschr(s_abc, -1));
            assert_eq!(vim_strchr(s_abc, b'b' as i32).unwrap().to_bytes(), b"bc");
            let s_utf = c"„«»“";
            assert_eq!(
                vim_strchr(s_utf, 0xAB).unwrap().to_bytes(),
                "«»“".as_bytes()
            );
            assert_eq!(
                vim_strchr(s_utf, 0x201C).unwrap().to_bytes(),
                "“".as_bytes()
            );
            assert!(!crate::strings::vim_haschr(s_utf, 0x201D));

            let overlong = b"\xc1\x81";
            let up = strcase_save(overlong, true);
            let lo = strcase_save(overlong, false);
            assert_eq!(up.to_str().unwrap(), "A");
            assert_eq!(lo.to_str().unwrap(), "a");

            for (inp, exp) in [
                (b"\0" as &[u8], b"" as &[u8]),
                (b"a\0", b"a"),
                (b"ab\0", b"ba"),
                ("öy nötöY\0".as_bytes(), "Yötön yö".as_bytes()),
                (b"ab\xc0\0", b"\xc0ba"),
                (b"ab\xc2\0", b"\xc2ba"),
            ] {
                let rev = reverse_text(CStr::from_bytes_with_nul(inp).unwrap().to_bytes());
                assert_eq!(rev.as_bytes(), exp);
            }
        }
    }

    /// Text whose length the format and its string arguments determine is
    /// formatted into one allocation of exactly the size a `CString` needs.
    #[test]
    fn format_typval_reserves_the_text_once() {
        let num = |n| TypVal {
            v_lock: 0,
            value: TvValue::Number(n),
        };
        let text = |s: &[u8]| TypVal {
            v_lock: 0,
            value: TvValue::from_bytes(s),
        };
        let long = [b'x'; 1000];
        let null = TypVal {
            v_lock: 0,
            value: TvValue::NULL_STRING,
        };
        let cases: [(&CStr, Vec<TypVal>, usize); 7] = [
            (c"%s", vec![text(&long)], 1000),
            (c"[%1500s]", vec![text(b"pad")], 1502),
            (c"%-20s %5d|", vec![text(b"name"), num(42)], 27),
            (
                c"%*s|%-*s",
                vec![num(30), text(b"a"), num(-40), text(b"b")],
                71,
            ),
            (c"%2$.*1$s", vec![num(3), text(&long)], 3),
            (c"%.0s%5%%%", vec![text(&long)], 6),
            (c"%s|", vec![null], 1),
        ];
        for (fmt, mut tvs, len) in cases {
            tvs.push(TypVal::new());
            let out = format_typval(fmt, &mut tvs);
            assert_eq!(out.len(), len, "{fmt:?}");
            assert_eq!(out.capacity(), len + 1, "{fmt:?}");
        }

        // Formatting rejects this width, so nothing is reserved for it.
        let tvs = [num(2_000_000_000), text(b"x")];
        let layout = parse_fmt_types(c"%*s", Some(&tvs));
        assert_eq!(layout.ok().map(|layout| layout.len_hint), Some(1));
    }
}
