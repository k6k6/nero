//! Locale and message language management (`src/nvim/os/lang.c`).

use crate::buffer::maketitle;
use crate::charset::{buf_init_isk_chartab, init_isf_chartab, init_isi_chartab};
use crate::eval::vars::{
    VV_COLLATE, VV_CTYPE, VV_LANG, VV_LC_TIME, VV_PROGPATH, get_vim_var_str, set_vim_var_string,
};
use crate::ex_docmd::Exarg;
use crate::globals::*;
use crate::mbyte::{Vimconv, convert_setup, mb_strnicmp, string_convert};
use crate::message::{semsg, smsg};
use crate::option::set_helplang_default;
#[cfg(target_os = "macos")]
use crate::os::env::os_env_exists;
use crate::os::env::{ExpandCtx, os_getenv_buf, os_getenv_cstr, os_setenv};
#[cfg(windows)]
use crate::os::libintl_setlocale::{
    Category as LocaleCategory, CrtCategory, Host as LocaleHost, Libintl, display_language_list,
    locale_name_from_langid,
};
#[cfg(unix)]
use crate::os::shell::get_cmd_output;
use crate::path::{path_tail, path_tail_with_sep};
use crate::profile::time_msg;
use crate::strings::gettext;
use std::ffi::{CStr, CString};
use std::path::PathBuf;
use std::ptr;

pub(crate) const HAVE_LIBINTL: bool = match option_env!("NVIM_HAVE_LIBINTL") {
    Some(s) => !matches!(s.as_bytes(), b"0" | b"false" | b"FALSE" | b"off" | b"OFF"),
    None => true,
};

pub(crate) const LC_CTYPE: i32 = if cfg!(target_os = "linux") { 0 } else { 2 };

#[cfg(windows)]
const LC_ALL: i32 = 0;
#[cfg(windows)]
const LC_COLLATE: i32 = 1;
#[cfg(windows)]
const LC_MONETARY: i32 = 3;
#[cfg(windows)]
const LC_NUMERIC: i32 = 4;
#[cfg(windows)]
const LC_TIME: i32 = 5;

#[cfg(target_os = "linux")]
const LC_NUMERIC: i32 = 1;
#[cfg(target_os = "linux")]
const LC_TIME: i32 = 2;
#[cfg(target_os = "linux")]
const LC_COLLATE: i32 = 3;
#[cfg(target_os = "linux")]
const LC_MESSAGES: i32 = 5;
#[cfg(target_os = "linux")]
const LC_ALL: i32 = 6;

#[cfg(not(any(windows, target_os = "linux")))]
const LC_ALL: i32 = 0;
#[cfg(not(any(windows, target_os = "linux")))]
const LC_COLLATE: i32 = 1;
#[cfg(not(any(windows, target_os = "linux")))]
const LC_NUMERIC: i32 = 4;
#[cfg(not(any(windows, target_os = "linux")))]
const LC_TIME: i32 = 5;
#[cfg(not(any(windows, target_os = "linux")))]
const LC_MESSAGES: i32 = 6;

#[cfg(any(target_os = "macos", target_os = "ios"))]
const LC_MESSAGES_MASK: i32 = 1 << 2;
#[cfg(any(target_os = "openbsd", target_os = "netbsd"))]
const LC_MESSAGES_MASK: i32 = 1 << LC_MESSAGES;
#[cfg(not(any(
    windows,
    target_os = "macos",
    target_os = "ios",
    target_os = "openbsd",
    target_os = "netbsd"
)))]
const LC_MESSAGES_MASK: i32 = 1 << 5;

#[cfg(windows)]
#[allow(non_camel_case_types)]
type wint_t = u16;
#[cfg(not(windows))]
#[allow(non_camel_case_types)]
type wint_t = u32;

#[cfg(windows)]
const CP_UTF8: u32 = 65001;
#[cfg(target_os = "linux")]
const CODESET: i32 = 14;
#[cfg(all(unix, not(target_os = "linux")))]
const CODESET: i32 = 0;

unsafe extern "C" {
    pub(crate) fn setlocale(category: i32, locale: *const u8) -> *mut u8;

    #[cfg(unix)]
    pub(crate) fn nl_langinfo(item: i32) -> *mut u8;

    #[cfg(not(windows))]
    fn newlocale(
        category_mask: i32,
        locale: *const std::ffi::c_char,
        base: *mut std::ffi::c_void,
    ) -> *mut std::ffi::c_void;
    #[cfg(not(windows))]
    fn freelocale(locale: *mut std::ffi::c_void);
    #[cfg(windows)]
    fn _create_locale(category: i32, locale: *const std::ffi::c_char) -> *mut std::ffi::c_void;
    #[cfg(windows)]
    fn _free_locale(locale: *mut std::ffi::c_void);

    fn towupper(wc: wint_t) -> wint_t;
    fn towlower(wc: wint_t) -> wint_t;

    #[link_name = "strcoll"]
    fn c_strcoll(s1: *const std::ffi::c_char, s2: *const std::ffi::c_char) -> i32;
    #[link_name = "strerror"]
    fn c_strerror(errnum: i32) -> *mut std::ffi::c_char;
    #[link_name = "isalnum"]
    fn c_isalnum(c: i32) -> i32;
}

#[inline]
pub(crate) fn is_locale_alnum(c: i32) -> bool {
    if !(0..=u8::MAX as i32).contains(&c) {
        return false;
    }
    unsafe { c_isalnum(c) != 0 }
}

#[inline]
pub fn strcoll(s1: &CStr, s2: &CStr) -> i32 {
    unsafe { c_strcoll(s1.as_ptr(), s2.as_ptr()) }
}

#[inline]
pub fn strerror(errnum: i32) -> &'static CStr {
    let p = unsafe { c_strerror(errnum) };
    if p.is_null() {
        c""
    } else {
        unsafe { CStr::from_ptr(p) }
    }
}

#[cfg(windows)]
unsafe extern "system" {
    fn GetThreadLocale() -> u32;
    fn GetUserPreferredUILanguages(
        dwFlags: u32,
        pulNumLanguages: *mut u32,
        pwszLanguagesBuffer: *mut u16,
        pcchLanguagesBuffer: *mut u32,
    ) -> i32;
    fn GetUserDefaultUILanguage() -> u16;
    fn MultiByteToWideChar(
        CodePage: u32,
        dwFlags: u32,
        lpMultiByteStr: *const u8,
        cbMultiByte: i32,
        lpWideCharStr: *mut u16,
        cchWideChar: i32,
    ) -> i32;
    fn WideCharToMultiByte(
        CodePage: u32,
        dwFlags: u32,
        lpWideCharStr: *const u16,
        cchWideChar: i32,
        lpMultiByteStr: *mut u8,
        cbMultiByte: i32,
        lpDefaultChar: *const u8,
        lpUsedDefaultChar: *mut i32,
    ) -> i32;
}

#[inline]
pub(crate) fn os_towupper(a: i32) -> i32 {
    unsafe { towupper(a as wint_t) as i32 }
}

#[inline]
pub(crate) fn os_towlower(a: i32) -> i32 {
    unsafe { towlower(a as wint_t) as i32 }
}

pub(crate) fn os_locale_codeset(env_buf: &mut [u8; 64]) -> Option<&CStr> {
    #[inline]
    fn ptr_opt_cstr<'b>(p: *const u8) -> Option<&'b CStr> {
        if p.is_null() {
            None
        } else {
            Some(unsafe { CStr::from_ptr(p.cast()) })
        }
    }

    #[cfg(unix)]
    let mut s_opt: Option<&CStr> = ptr_opt_cstr(unsafe { nl_langinfo(CODESET) });
    #[cfg(not(unix))]
    let mut s_opt: Option<&CStr> = None;

    if s_opt.is_none_or(|s| s.to_bytes().is_empty()) {
        s_opt = ptr_opt_cstr(unsafe { setlocale(LC_CTYPE, ptr::null()) });
    }
    if let Some(s) = s_opt
        && !s.to_bytes().is_empty()
    {
        return Some(s);
    }
    for var in [c"LC_ALL", c"LC_CTYPE", c"LANG"] {
        if os_getenv_buf(var, env_buf).is_some() {
            return Some(crate::memory::bytes_as_cstr(env_buf));
        }
    }
    None
}

#[cfg(windows)]
pub fn utf8_to_utf16(utf8: &[u8], utf8len: i32, utf16: &mut Vec<u16>) -> i32 {
    use crate::event::r#loop::uv_translate_sys_error;
    use crate::os::os_win_console::GetLastError;

    let utf8_ptr = utf8.as_ptr();
    utf16.clear();
    let mut bufsize =
        unsafe { MultiByteToWideChar(CP_UTF8, 0, utf8_ptr, utf8len, ptr::null_mut(), 0) };
    if bufsize == 0 {
        return unsafe { uv_translate_sys_error(GetLastError() as i32) };
    }

    utf16.resize((bufsize as usize) + 1, 0);
    bufsize =
        unsafe { MultiByteToWideChar(CP_UTF8, 0, utf8_ptr, utf8len, utf16.as_mut_ptr(), bufsize) };
    if bufsize == 0 {
        utf16.clear();
        return unsafe { uv_translate_sys_error(GetLastError() as i32) };
    }

    utf16[bufsize as usize] = 0;
    0
}

#[cfg(windows)]
pub fn utf16_to_utf8(utf16: &[u16], utf16len: i32, utf8: &mut Option<CString>) -> i32 {
    use crate::event::r#loop::uv_translate_sys_error;
    use crate::os::os_win_console::GetLastError;

    let utf16_ptr = utf16.as_ptr();
    let mut bufsize = unsafe {
        WideCharToMultiByte(
            CP_UTF8,
            0,
            utf16_ptr,
            utf16len,
            ptr::null_mut(),
            0,
            ptr::null(),
            ptr::null_mut(),
        )
    };
    if bufsize == 0 {
        *utf8 = None;
        return unsafe { uv_translate_sys_error(GetLastError() as i32) };
    }

    let mut vec = vec![0u8; (bufsize as usize) + 1];
    bufsize = unsafe {
        WideCharToMultiByte(
            CP_UTF8,
            0,
            utf16_ptr,
            utf16len,
            vec.as_mut_ptr(),
            bufsize,
            ptr::null(),
            ptr::null_mut(),
        )
    };
    if bufsize == 0 {
        *utf8 = None;
        return unsafe { uv_translate_sys_error(GetLastError() as i32) };
    }

    vec[bufsize as usize] = 0;
    *utf8 = Some(crate::memory::cstring_until_nul(&vec));
    0
}

struct MoEntry {
    msgid: Box<[u8]>,
    forms: Box<[&'static CStr]>,
}

struct MoCatalog {
    path: PathBuf,
    plural_expr: Box<[u8]>,
    entries: Box<[MoEntry]>,
}

struct LangModuleState {
    locales: std::cell::RefCell<Vec<CString>>,
    #[cfg(not(windows))]
    did_init_locales: std::cell::Cell<bool>,
    #[cfg(windows)]
    libintl: std::cell::RefCell<Libintl<SystemHost>>,
    locale_dir: std::cell::RefCell<[u8; MAXPATHL]>,
    locale_dir_len: std::cell::Cell<usize>,
    catalogs: std::cell::RefCell<Vec<std::rc::Rc<MoCatalog>>>,
    active_catalogs: std::cell::RefCell<Vec<usize>>,
    catalog_valid: std::cell::Cell<bool>,
    /// The variables when the active catalogs were selected.
    catalog_env: std::cell::RefCell<MessageEnv>,
    /// [`messages_locale_env()`] when the process locale was last set, `None` until
    /// [`init_locale()`]. While the variables keep this value, messages use the process locale.
    process_locale_env: std::cell::RefCell<Option<Vec<u8>>>,
    #[cfg(windows)]
    display_languages: std::cell::OnceCell<Option<String>>,
}

impl LangModuleState {
    const fn new() -> Self {
        Self {
            locales: std::cell::RefCell::new(Vec::new()),
            #[cfg(not(windows))]
            did_init_locales: std::cell::Cell::new(false),
            #[cfg(windows)]
            libintl: std::cell::RefCell::new(Libintl::new(SystemHost)),
            locale_dir: std::cell::RefCell::new([0; MAXPATHL]),
            locale_dir_len: std::cell::Cell::new(0),
            catalogs: std::cell::RefCell::new(Vec::new()),
            active_catalogs: std::cell::RefCell::new(Vec::new()),
            catalog_valid: std::cell::Cell::new(false),
            catalog_env: std::cell::RefCell::new(MessageEnv {
                language: Vec::new(),
                locale: Vec::new(),
            }),
            process_locale_env: std::cell::RefCell::new(None),
            #[cfg(windows)]
            display_languages: std::cell::OnceCell::new(),
        }
    }

    /// The user's display languages as a `$LANGUAGE` value, read once.
    #[cfg(windows)]
    fn display_languages(&self) -> Option<&str> {
        self.display_languages
            .get_or_init(|| display_language_list(display_language_ids()))
            .as_deref()
    }

    /// Records the variables that name the process locale just set.
    fn set_process_locale_env(&self) {
        self.process_locale_env.replace(Some(messages_locale_env()));
    }

    /// Reports whether messages use the process locale, given the current
    /// [`messages_locale_env()`].
    fn follows_process_locale(&self, locale_env: &[u8]) -> bool {
        self.process_locale_env
            .borrow()
            .as_deref()
            .is_none_or(|process| process == locale_env)
    }

    /// Reports whether `locale` names a locale the system supports.
    fn locale_exists(&self, locale: &str) -> bool {
        #[cfg(windows)]
        {
            self.libintl.borrow().locale_exists(locale.as_bytes())
        }
        #[cfg(not(windows))]
        {
            let Ok(locale) = CString::new(locale) else {
                return false;
            };
            let handle = unsafe { newlocale(LC_MESSAGES_MASK, locale.as_ptr(), ptr::null_mut()) };
            if handle.is_null() {
                return false;
            }
            unsafe { freelocale(handle) };
            true
        }
    }
}

/// The environment variables that choose the message catalogs.
#[derive(PartialEq)]
struct MessageEnv {
    /// `$LANGUAGE`, empty when unset.
    language: Vec<u8>,
    /// [`messages_locale_env()`].
    locale: Vec<u8>,
}

std::thread_local! {
    static LANG_STATE: LangModuleState = const { LangModuleState::new() };
}

fn eval_plural_expr(expr: &[u8], n: u64) -> usize {
    struct Parser<'a> {
        s: &'a [u8],
        pos: usize,
        n: u64,
    }
    impl Parser<'_> {
        fn skip_ws(&mut self) {
            while self.pos < self.s.len()
                && matches!(self.s[self.pos], b' ' | b'\t' | b'\r' | b'\n')
            {
                self.pos += 1;
            }
        }
        fn eat(&mut self, pat: &[u8]) -> bool {
            self.skip_ws();
            if self.s[self.pos..].starts_with(pat) {
                self.pos += pat.len();
                true
            } else {
                false
            }
        }
        fn parse_ternary(&mut self) -> u64 {
            let cond = self.parse_or();
            if self.eat(b"?") {
                let then_v = self.parse_ternary();
                let _ = self.eat(b":");
                let else_v = self.parse_ternary();
                if cond != 0 { then_v } else { else_v }
            } else {
                cond
            }
        }
        fn parse_or(&mut self) -> u64 {
            let mut v = self.parse_and();
            while self.eat(b"||") {
                let rhs = self.parse_and();
                v = u64::from(v != 0 || rhs != 0);
            }
            v
        }
        fn parse_and(&mut self) -> u64 {
            let mut v = self.parse_eq();
            while self.eat(b"&&") {
                let rhs = self.parse_eq();
                v = u64::from(v != 0 && rhs != 0);
            }
            v
        }
        fn parse_eq(&mut self) -> u64 {
            let mut v = self.parse_rel();
            loop {
                if self.eat(b"==") {
                    let rhs = self.parse_rel();
                    v = u64::from(v == rhs);
                } else if self.eat(b"!=") {
                    let rhs = self.parse_rel();
                    v = u64::from(v != rhs);
                } else {
                    break;
                }
            }
            v
        }
        fn parse_rel(&mut self) -> u64 {
            let mut v = self.parse_add();
            loop {
                if self.eat(b"<=") {
                    let rhs = self.parse_add();
                    v = u64::from(v <= rhs);
                } else if self.eat(b">=") {
                    let rhs = self.parse_add();
                    v = u64::from(v >= rhs);
                } else if self.eat(b"<") {
                    let rhs = self.parse_add();
                    v = u64::from(v < rhs);
                } else if self.eat(b">") {
                    let rhs = self.parse_add();
                    v = u64::from(v > rhs);
                } else {
                    break;
                }
            }
            v
        }
        fn parse_add(&mut self) -> u64 {
            let mut v = self.parse_mul();
            loop {
                if self.eat(b"+") {
                    v = v.wrapping_add(self.parse_mul());
                } else if self.eat(b"-") {
                    v = v.wrapping_sub(self.parse_mul());
                } else {
                    break;
                }
            }
            v
        }
        fn parse_mul(&mut self) -> u64 {
            let mut v = self.parse_unary();
            loop {
                if self.eat(b"%") {
                    let rhs = self.parse_unary();
                    v = v.checked_rem(rhs).unwrap_or(0);
                } else if self.eat(b"*") {
                    v = v.wrapping_mul(self.parse_unary());
                } else if self.eat(b"/") {
                    let rhs = self.parse_unary();
                    v = v.checked_div(rhs).unwrap_or(0);
                } else {
                    break;
                }
            }
            v
        }
        fn parse_unary(&mut self) -> u64 {
            self.skip_ws();
            if self.pos < self.s.len()
                && self.s[self.pos] == b'!'
                && self.s.get(self.pos + 1) != Some(&b'=')
            {
                self.pos += 1;
                u64::from(self.parse_unary() == 0)
            } else {
                self.parse_primary()
            }
        }
        fn parse_primary(&mut self) -> u64 {
            self.skip_ws();
            if self.eat(b"(") {
                let v = self.parse_ternary();
                let _ = self.eat(b")");
                return v;
            }
            if self.pos < self.s.len() && self.s[self.pos] == b'n' {
                self.pos += 1;
                return self.n;
            }
            let mut val: u64 = 0;
            while self.pos < self.s.len() && self.s[self.pos].is_ascii_digit() {
                val = val
                    .wrapping_mul(10)
                    .wrapping_add(u64::from(self.s[self.pos] - b'0'));
                self.pos += 1;
            }
            val
        }
    }
    if expr.is_empty() {
        return usize::from(n != 1);
    }
    let mut p = Parser { s: expr, pos: 0, n };
    p.parse_ternary() as usize
}

fn parse_mo_header(header: &[u8]) -> (Option<Vec<u8>>, Vec<u8>) {
    let mut charset = None;
    let mut plural_expr = Vec::new();
    for line in header.split(|&b| b == b'\n') {
        if line.len() >= 13 && line[..13].eq_ignore_ascii_case(b"content-type:") {
            if let Some(pos) = line
                .windows(8)
                .position(|w| w.eq_ignore_ascii_case(b"charset="))
            {
                let rest = &line[pos + 8..];
                let end = rest
                    .iter()
                    .position(|&b| matches!(b, b' ' | b'\t' | b'\r' | b';'))
                    .unwrap_or(rest.len());
                charset = Some(rest[..end].to_vec());
            }
        } else if line.len() >= 13
            && line[..13].eq_ignore_ascii_case(b"plural-forms:")
            && let Some(pos) = line
                .windows(7)
                .position(|w| w.eq_ignore_ascii_case(b"plural="))
        {
            let rest = &line[pos + 7..];
            let end = rest
                .iter()
                .position(|&b| b == b';' || b == b'\r')
                .unwrap_or(rest.len());
            plural_expr = rest[..end].to_vec();
        }
    }
    (charset, plural_expr)
}

fn convert_mo_bytes_to_utf8(bytes: &[u8], charset: Option<&[u8]>) -> Vec<u8> {
    let Some(cs) = charset else {
        return bytes.to_vec();
    };
    if cs.eq_ignore_ascii_case(b"utf-8")
        || cs.eq_ignore_ascii_case(b"utf8")
        || cs.eq_ignore_ascii_case(b"us-ascii")
        || cs.eq_ignore_ascii_case(b"ascii")
    {
        return bytes.to_vec();
    }
    if cs.eq_ignore_ascii_case(b"iso-8859-1")
        || cs.eq_ignore_ascii_case(b"iso_8859-1")
        || cs.eq_ignore_ascii_case(b"latin1")
    {
        let mut out = Vec::with_capacity(bytes.len());
        for &b in bytes {
            if b < 0x80 {
                out.push(b);
            } else {
                out.push(0xC0 | (b >> 6));
                out.push(0x80 | (b & 0x3F));
            }
        }
        return out;
    }
    if !cs.contains(&0) {
        let mut vc = Vimconv::new();
        if convert_setup(&mut vc, Some(cs), Some(b"utf-8")) && vc.vc_type != 0 {
            let mut len = bytes.len();
            if let Some(mut slice) = string_convert(&vc, bytes, Some(&mut len)) {
                slice.truncate(len);
                return slice;
            }
        }
    }
    bytes.to_vec()
}

fn parse_mo_catalog(path: PathBuf, data: &[u8]) -> Option<MoCatalog> {
    if data.len() < 28 {
        return None;
    }
    let magic = u32::from_le_bytes(data[0..4].try_into().ok()?);
    let read_u32 = |off: usize| -> Option<u32> {
        let b: [u8; 4] = data.get(off..off + 4)?.try_into().ok()?;
        if magic == 0x9504_12de {
            Some(u32::from_le_bytes(b))
        } else if magic == 0xde12_0495 {
            Some(u32::from_be_bytes(b))
        } else {
            None
        }
    };
    let rev = read_u32(4)?;
    if (rev >> 16) > 1 {
        return None;
    }
    let nstrings = read_u32(8)? as usize;
    let orig_tab = read_u32(12)? as usize;
    let trans_tab = read_u32(16)? as usize;

    let mut raw_entries = Vec::with_capacity(nstrings);
    let mut charset = None;
    let mut plural_expr = Vec::new();

    for i in 0..nstrings {
        let o_len = read_u32(orig_tab.checked_add(i * 8)?)? as usize;
        let o_off = read_u32(orig_tab.checked_add(i * 8 + 4)?)? as usize;
        let t_len = read_u32(trans_tab.checked_add(i * 8)?)? as usize;
        let t_off = read_u32(trans_tab.checked_add(i * 8 + 4)?)? as usize;
        let orig = data.get(o_off..o_off.checked_add(o_len)?)?;
        let trans = data.get(t_off..t_off.checked_add(t_len)?)?;
        let msgid = orig.split(|&b| b == 0).next().unwrap_or(b"");
        if msgid.is_empty() {
            let (cs, pe) = parse_mo_header(trans);
            charset = cs;
            plural_expr = pe;
        } else if !trans.is_empty() {
            raw_entries.push((msgid, trans));
        }
    }

    let mut entries = Vec::with_capacity(raw_entries.len());
    for (msgid, trans) in raw_entries {
        let mut forms = Vec::new();
        for form_bytes in trans.split(|&b| b == 0) {
            let utf8 = convert_mo_bytes_to_utf8(form_bytes, charset.as_deref());
            if let Ok(cstr) = CString::new(utf8) {
                forms.push(&*Box::leak(cstr.into_boxed_c_str()));
            }
        }
        if !forms.is_empty() {
            entries.push(MoEntry {
                msgid: msgid.into(),
                forms: forms.into_boxed_slice(),
            });
        }
    }
    entries.sort_by(|a, b| a.msgid.cmp(&b.msgid));

    Some(MoCatalog {
        path,
        plural_expr: plural_expr.into_boxed_slice(),
        entries: entries.into_boxed_slice(),
    })
}

fn push_unique_str(vec: &mut Vec<String>, s: String) {
    if !s.is_empty() && !vec.contains(&s) {
        vec.push(s);
    }
}

fn locale_candidates(locale: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in locale.split(':') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        // gettext stops at a C entry: the untranslated message wins.
        if is_c_locale(part) {
            break;
        }
        let no_mod = part.split('@').next().unwrap_or(part);
        let (base, codeset) = match no_mod.split_once('.') {
            Some((b, c)) => (b, Some(c)),
            None => (no_mod, None),
        };
        let ll = base.split('_').next().unwrap_or(base);
        push_unique_str(&mut out, part.to_string());
        push_unique_str(&mut out, no_mod.to_string());
        if let Some(cs) = codeset
            && (cs.eq_ignore_ascii_case("utf-8") || cs.eq_ignore_ascii_case("utf8"))
        {
            push_unique_str(&mut out, format!("{base}.UTF-8"));
            push_unique_str(&mut out, format!("{ll}.UTF-8"));
        }
        push_unique_str(&mut out, base.to_string());
        push_unique_str(&mut out, ll.to_string());
    }
    out
}

fn is_c_locale(locale: &str) -> bool {
    matches!(locale.split(['.', '@']).next(), Some("C" | "POSIX"))
}

fn message_locale_candidates(message_locale: &str, language: Option<&str>) -> Vec<String> {
    if is_c_locale(message_locale) {
        return Vec::new();
    }
    locale_candidates(language.filter(|s| !s.is_empty()).unwrap_or(message_locale))
}

/// Returns the value of environment variable `name`, or an empty vector when it is unset.
fn env_value(name: &CStr) -> Vec<u8> {
    let mut buf = [0u8; 256];
    let capacity = buf.len();
    match os_getenv_buf(name, &mut buf) {
        None => Vec::new(),
        Some(value) if value.to_bytes().len() + 1 < capacity => value.to_bytes().to_vec(),
        // The value may not have fit.
        Some(_) => os_getenv_cstr(name)
            .map(CString::into_bytes)
            .unwrap_or_default(),
    }
}

/// Returns the first nonempty value of `$LC_ALL`, `$LC_MESSAGES` and `$LANG`, which name the
/// messages locale, or an empty vector when none is set.
fn messages_locale_env() -> Vec<u8> {
    [c"LC_ALL", c"LC_MESSAGES", c"LANG"]
        .into_iter()
        .map(env_value)
        .find(|value| !value.is_empty())
        .unwrap_or_default()
}

/// Returns the messages locale and whether it is known to exist: the process locale while the
/// variables keep the value they had when it was set, otherwise the locale they name. With no
/// variable set, Windows names the display languages as a `$LANGUAGE` value instead.
fn message_locale(st: &LangModuleState, locale_env: &[u8]) -> Option<(String, bool)> {
    #[cfg(windows)]
    if locale_env.is_empty()
        && let Some(languages) = st.display_languages()
    {
        return Some((languages.to_owned(), true));
    }
    if st.follows_process_locale(locale_env) {
        let locale = get_mess_env()?.into_string().ok()?;
        // On Windows, gettext's setlocale() does not check the messages locale.
        return Some((locale, cfg!(not(windows))));
    }
    let locale = if locale_env.is_empty() {
        #[cfg(windows)]
        let locale = SystemHost.default_locale_name();
        #[cfg(not(windows))]
        let locale = b"C".to_vec();
        locale
    } else {
        locale_env.to_vec()
    };
    Some((String::from_utf8(locale).ok()?, false))
}

fn ensure_catalogs_loaded(st: &LangModuleState) {
    // Like $LANGUAGE for gettext, a change to the variables applies at once.
    let env = MessageEnv {
        language: env_value(c"LANGUAGE"),
        locale: messages_locale_env(),
    };
    if st.catalog_valid.get() && *st.catalog_env.borrow() == env {
        return;
    }
    st.catalog_valid.set(true);
    st.active_catalogs.borrow_mut().clear();
    let locale = message_locale(st, &env.locale);
    let candidates = locale.as_ref().map_or_else(Vec::new, |(locale, _)| {
        message_locale_candidates(locale, std::str::from_utf8(&env.language).ok())
    });
    st.catalog_env.replace(env);
    if candidates.is_empty() {
        return;
    }

    let base_dir = {
        let locale_dir = st.locale_dir.borrow();
        let dir_len = st.locale_dir_len.get();
        if dir_len == 0 {
            return;
        }
        let Ok(dir_str) = std::str::from_utf8(&locale_dir[..dir_len]) else {
            return;
        };
        PathBuf::from(dir_str)
    };

    let mut catalogs = st.catalogs.borrow_mut();
    let mut active_catalogs = st.active_catalogs.borrow_mut();
    for candidate in candidates {
        let mo_path = base_dir.join(candidate).join("LC_MESSAGES").join("nvim.mo");
        let idx = if let Some(idx) = catalogs.iter().position(|c| c.path == mo_path) {
            Some(idx)
        } else if let Ok(bytes) = std::fs::read(&mo_path)
            && let Some(catalog) = parse_mo_catalog(mo_path, &bytes)
        {
            let idx = catalogs.len();
            catalogs.push(std::rc::Rc::new(catalog));
            Some(idx)
        } else {
            None
        };
        if let Some(idx) = idx
            && !active_catalogs.contains(&idx)
        {
            active_catalogs.push(idx);
        }
    }

    // As when the locale cannot be set at startup, a missing locale leaves messages
    // untranslated. Checked only when a catalog would be used, since the check can be slow.
    if let Some((locale, false)) = &locale
        && !active_catalogs.is_empty()
        && !st.locale_exists(locale)
    {
        active_catalogs.clear();
    }
}

fn find_gettext<'a>(
    catalogs: impl IntoIterator<Item = &'a MoCatalog>,
    key: &[u8],
) -> Option<&'static CStr> {
    catalogs.into_iter().find_map(|catalog| {
        let idx = catalog
            .entries
            .binary_search_by(|entry| entry.msgid.as_ref().cmp(key))
            .ok()?;
        catalog.entries[idx].forms.first().copied()
    })
}

fn find_ngettext<'a>(
    catalogs: impl IntoIterator<Item = &'a MoCatalog>,
    key: &[u8],
    n: u64,
) -> Option<&'static CStr> {
    catalogs.into_iter().find_map(|catalog| {
        let idx = catalog
            .entries
            .binary_search_by(|entry| entry.msgid.as_ref().cmp(key))
            .ok()?;
        let forms = &catalog.entries[idx].forms;
        let form_idx = eval_plural_expr(&catalog.plural_expr, n);
        forms.get(form_idx).or_else(|| forms.first()).copied()
    })
}

pub(crate) fn c_gettext(msgid: Option<&CStr>) -> Option<&'static CStr> {
    let msgid = msgid?;
    if msgid.to_bytes().is_empty() {
        return None;
    }
    LANG_STATE.with(|st| {
        ensure_catalogs_loaded(st);
        let active_catalogs = st.active_catalogs.borrow();
        let catalogs = st.catalogs.borrow();
        find_gettext(
            active_catalogs
                .iter()
                .filter_map(|idx| catalogs.get(*idx).map(std::rc::Rc::as_ref)),
            msgid.to_bytes(),
        )
    })
}

pub(crate) fn c_ngettext(msgid1: Option<&CStr>, n: u64) -> Option<&'static CStr> {
    let msgid1 = msgid1?;
    if msgid1.to_bytes().is_empty() {
        return None;
    }
    LANG_STATE.with(|st| {
        ensure_catalogs_loaded(st);
        let active_catalogs = st.active_catalogs.borrow();
        let catalogs = st.catalogs.borrow();
        find_ngettext(
            active_catalogs
                .iter()
                .filter_map(|idx| catalogs.get(*idx).map(std::rc::Rc::as_ref)),
            msgid1.to_bytes(),
            n,
        )
    })
}

#[inline]
pub fn bind_textdomain_codeset(_domainname: &CStr, _codeset: Option<&CStr>) {}

#[cfg(unix)]
use crate::diff::K_SHELL_OPT_SILENT;
use crate::os::fs::MAXPATHL;

#[inline]
#[cfg(not(windows))]
fn get_locale_val(what: i32) -> Option<&'static CStr> {
    let p = unsafe { setlocale(what, ptr::null()) };
    if p.is_null() {
        None
    } else {
        Some(unsafe { CStr::from_ptr(p.cast()) })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LanguageScope {
    All,
    Messages,
    Ctype,
    Time,
    Collate,
}

#[cfg(windows)]
struct SystemHost;

#[cfg(windows)]
impl LocaleHost for SystemHost {
    fn setlocale(&mut self, category: CrtCategory, locale: Option<&[u8]>) -> Option<Vec<u8>> {
        let category = match category {
            CrtCategory::All => LC_ALL,
            CrtCategory::Collate => LC_COLLATE,
            CrtCategory::Ctype => LC_CTYPE,
            CrtCategory::Monetary => LC_MONETARY,
            CrtCategory::Numeric => LC_NUMERIC,
            CrtCategory::Time => LC_TIME,
        };
        let locale = locale.map(CString::new).transpose().ok()?;
        let locale = locale
            .as_ref()
            .map_or(ptr::null(), |locale| locale.as_ptr().cast());
        let result = unsafe { setlocale(category, locale) };
        if result.is_null() {
            None
        } else {
            Some(unsafe { CStr::from_ptr(result.cast()) }.to_bytes().to_vec())
        }
    }

    fn getenv(&self, name: &CStr) -> Option<Vec<u8>> {
        os_getenv_cstr(name).map(CString::into_bytes)
    }

    fn default_locale_name(&self) -> Vec<u8> {
        // gettext names the thread's regional format, not the display language.
        let langid = (unsafe { GetThreadLocale() } & 0xffff) as u16;
        locale_name_from_langid(langid)
            .unwrap_or("C")
            .as_bytes()
            .to_vec()
    }

    fn locale_exists(&self, locale: &[u8]) -> bool {
        let Ok(locale) = CString::new(locale) else {
            return false;
        };
        let handle = unsafe { _create_locale(LC_ALL, locale.as_ptr()) };
        if handle.is_null() {
            return false;
        }
        unsafe { _free_locale(handle) };
        true
    }
}

/// Returns the language IDs of the user's display languages, most preferred first.
#[cfg(windows)]
fn display_language_ids() -> Vec<u16> {
    const MUI_LANGUAGE_ID: u32 = 0x4;
    let mut count = 0;
    let mut len = 0;
    // SAFETY: a null buffer with zero length asks only for the length.
    unsafe { GetUserPreferredUILanguages(MUI_LANGUAGE_ID, &mut count, ptr::null_mut(), &mut len) };
    let mut buffer = vec![0u16; len as usize];
    // SAFETY: `buffer` holds `len` elements.
    let ids: Vec<u16> = if len > 0
        && unsafe {
            GetUserPreferredUILanguages(MUI_LANGUAGE_ID, &mut count, buffer.as_mut_ptr(), &mut len)
        } != 0
    {
        // NUL-terminated hexadecimal IDs, ended by an empty one.
        buffer
            .split(|&unit| unit == 0)
            .take_while(|id| !id.is_empty())
            .filter_map(|id| u16::from_str_radix(&String::from_utf16(id).ok()?, 16).ok())
            .collect()
    } else {
        Vec::new()
    };
    if ids.is_empty() {
        // SAFETY: takes no arguments.
        vec![unsafe { GetUserDefaultUILanguage() }]
    } else {
        ids
    }
}

#[cfg(windows)]
fn libintl_category(scope: LanguageScope) -> LocaleCategory {
    match scope {
        LanguageScope::All => LocaleCategory::Crt(CrtCategory::All),
        LanguageScope::Messages => LocaleCategory::Messages,
        LanguageScope::Ctype => LocaleCategory::Crt(CrtCategory::Ctype),
        LanguageScope::Time => LocaleCategory::Crt(CrtCategory::Time),
        LanguageScope::Collate => LocaleCategory::Crt(CrtCategory::Collate),
    }
}

#[cfg(not(windows))]
fn native_category(scope: LanguageScope) -> i32 {
    match scope {
        LanguageScope::All => LC_ALL,
        LanguageScope::Messages => LC_MESSAGES,
        LanguageScope::Ctype => LC_CTYPE,
        LanguageScope::Time => LC_TIME,
        LanguageScope::Collate => LC_COLLATE,
    }
}

fn current_locale(scope: LanguageScope) -> Option<CString> {
    #[cfg(windows)]
    {
        let locale = LANG_STATE.with(|state| {
            state
                .libintl
                .borrow_mut()
                .setlocale(libintl_category(scope), None)
        })?;
        CString::new(locale).ok()
    }
    #[cfg(not(windows))]
    {
        get_locale_val(native_category(scope)).map(CStr::to_owned)
    }
}

fn set_locale(scope: LanguageScope, locale: &CStr) -> bool {
    #[cfg(windows)]
    let result = LANG_STATE.with(|state| {
        state
            .libintl
            .borrow_mut()
            .setlocale(libintl_category(scope), Some(locale.to_bytes()))
            .is_some()
    });
    #[cfg(not(windows))]
    let result = !unsafe { setlocale(native_category(scope), locale.as_ptr().cast()) }.is_null();

    let _ = unsafe { setlocale(LC_NUMERIC, c"C".as_ptr().cast()) };
    result
}

#[cfg(windows)]
fn set_messages_locale(locale: &CStr) {
    LANG_STATE.with(|state| {
        let _ = state
            .libintl
            .borrow_mut()
            .setlocale(LocaleCategory::Messages, Some(locale.to_bytes()));
    });
}

#[inline]
fn is_valid_mess_lang(lang: Option<&CStr>) -> bool {
    let Some(lang) = lang else {
        return false;
    };
    let bytes = lang.to_bytes();
    bytes.first().is_some_and(u8::is_ascii_alphabetic)
        && bytes.get(1).is_some_and(u8::is_ascii_alphabetic)
}

/// Obtain the current messages language. Used to set the default for `'helplang'`.
pub fn get_mess_lang() -> Option<CString> {
    get_mess_env().filter(|s| is_valid_mess_lang(Some(s)))
}

fn get_mess_env() -> Option<CString> {
    current_locale(LanguageScope::Messages)
}

/// Set the `v:lang`, `v:lc_time`, `v:collate`, and `v:ctype` variables.
pub fn set_lang_var() {
    let ctype = current_locale(LanguageScope::Ctype);
    set_vim_var_string(VV_CTYPE, ctype.as_deref(), -1);

    let mess_lang = get_mess_env();
    set_vim_var_string(VV_LANG, mess_lang.as_deref(), -1);

    let time = current_locale(LanguageScope::Time);
    set_vim_var_string(VV_LC_TIME, time.as_deref(), -1);

    let collate = current_locale(LanguageScope::Collate);
    set_vim_var_string(VV_COLLATE, collate.as_deref(), -1);
}

/// Setup to use the current locale.
pub fn init_locale() {
    let _ = set_locale(LanguageScope::All, c"");
    LANG_STATE.with(LangModuleState::set_process_locale_env);

    let mut localepath = [0u8; MAXPATHL];
    crate::memory::copy_bytes_to_c_buf(&mut localepath, get_vim_var_str(VV_PROGPATH).to_bytes());
    let lp_bytes = crate::memory::bytes_until_nul(&localepath);
    let trim_idx = lp_bytes.len() - path_tail_with_sep(lp_bytes).len();
    localepath[trim_idx] = 0;
    let lp_bytes = &localepath[..trim_idx];
    let offset = lp_bytes.len() - path_tail(lp_bytes).len();
    crate::memory::copy_bytes_to_c_buf(&mut localepath[offset..], b"share/locale");

    if HAVE_LIBINTL {
        let bytes = crate::memory::bytes_until_nul(&localepath);
        let len = bytes.len().min(MAXPATHL);
        LANG_STATE.with(|st| {
            st.locale_dir.borrow_mut()[..len].copy_from_slice(&bytes[..len]);
            st.locale_dir_len.set(len);
            st.catalog_valid.set(false);
        });
    }

    if has_time_fd() {
        time_msg(c"locale set", None);
    }
}

/// `":language"`: Set the language (locale).
pub fn ex_language(eap: &mut Exarg) {
    let mut what = LanguageScope::All;
    let mut whatstr: &CStr = c"";
    let mut name = eap.arg.clone();

    let arg_len = crate::charset::skiptowhite_len(eap.arg.as_bytes());
    let p = eap.arg.wrapping_add(arg_len);
    if (p.is_empty() || matches!(p.first_byte(), b' ' | b'\t')) && arg_len >= 3 {
        if mb_strnicmp(eap.arg.as_bytes(), (c"messages").to_bytes(), arg_len) == 0 {
            what = LanguageScope::Messages;
            name = p.skipwhite();
            whatstr = c"messages ";
        } else if mb_strnicmp(eap.arg.as_bytes(), (c"ctype").to_bytes(), arg_len) == 0 {
            what = LanguageScope::Ctype;
            name = p.skipwhite();
            whatstr = c"ctype ";
        } else if mb_strnicmp(eap.arg.as_bytes(), (c"time").to_bytes(), arg_len) == 0 {
            what = LanguageScope::Time;
            name = p.skipwhite();
            whatstr = c"time ";
        } else if mb_strnicmp(eap.arg.as_bytes(), (c"collate").to_bytes(), arg_len) == 0 {
            what = LanguageScope::Collate;
            name = p.skipwhite();
            whatstr = c"collate ";
        }
    }

    if name.is_empty() {
        let p_val = current_locale(what)
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| c"Unknown".to_owned());
        let _ = smsg!(
            0,
            gettext(c"Current %slanguage: \"%s\""),
            whatstr,
            p_val.as_c_str(),
        );
    } else {
        if !set_locale(what, name.as_cstr()) {
            let _ = semsg!(gettext(c"E197: Cannot set language to \"%s\""), name,);
        } else {
            let follows_process =
                LANG_STATE.with(|st| st.follows_process_locale(&messages_locale_env()));
            LANG_STATE.with(|st| st.catalog_valid.set(false));
            let _ = os_setenv(c"LC_ALL", c"", 1);

            if what != LanguageScope::Time && what != LanguageScope::Collate {
                if what == LanguageScope::All {
                    let _ = os_setenv(c"LANG", name.as_cstr(), 1);
                    let _ = os_setenv(c"LANGUAGE", c"", 1);
                    #[cfg(windows)]
                    set_messages_locale(name.as_cstr());
                }
                if what != LanguageScope::Ctype {
                    let _ = os_setenv(c"LC_MESSAGES", name.as_cstr(), 1);
                    set_helplang_default(name.as_opt_cstr());
                }
            }
            // `:language` for another category clears $LC_ALL but keeps the messages locale, so
            // messages keep following the process locale or the changed variables.
            if follows_process || matches!(what, LanguageScope::All | LanguageScope::Messages) {
                LANG_STATE.with(LangModuleState::set_process_locale_env);
            }

            set_lang_var();
            maketitle();
        }
    }

    let _ = buf_init_isk_chartab(&curbuf());
    let _ = init_isf_chartab();
    let _ = init_isi_chartab();
}

#[cfg(not(windows))]
fn find_locales() -> Vec<CString> {
    let Some(locale_a) = get_cmd_output(Some(c"locale -a"), None, K_SHELL_OPT_SILENT) else {
        return Vec::new();
    };
    locale_a
        .as_bytes()
        .split(|&b| b == b'\n')
        .filter(|line| !line.is_empty())
        .filter_map(|line| CString::new(line).ok())
        .collect()
}

fn init_locales() {
    #[cfg(not(windows))]
    {
        if LANG_STATE.with(|st| st.did_init_locales.get()) {
            return;
        }
        let found = find_locales();
        LANG_STATE.with(|st| {
            st.did_init_locales.set(true);
            *st.locales.borrow_mut() = found;
        });
    }
}

pub fn free_locales() {
    LANG_STATE.with(|st| st.locales.borrow_mut().clear());
}

/// Function given to `ExpandGeneric()` to obtain the possible arguments of `":language"`.
pub fn get_lang_arg(xp: &mut ExpandCtx, idx: i32) -> Option<&CStr> {
    match idx {
        0 => Some(c"messages"),
        1 => Some(c"ctype"),
        2 => Some(c"time"),
        3 => Some(c"collate"),
        _ => get_locales(xp, idx - 4),
    }
}

/// Function given to `ExpandGeneric()` to obtain the available locales.
pub fn get_locales(xp: &mut ExpandCtx, idx: i32) -> Option<&CStr> {
    let i = usize::try_from(idx).ok()?;
    init_locales();
    let loc = LANG_STATE.with(|st| st.locales.borrow().get(i).cloned())?;
    Some(xp.set_item(loc))
}

pub fn lang_init() {
    #[cfg(target_os = "macos")]
    unsafe {
        if !os_env_exists(c"LANG", true) {
            let _ = os_setenv(c"LANG", c"C.UTF-8", 1);
            let _ = setlocale(LC_ALL, c"C.UTF-8".as_ptr().cast());
            let _ = setlocale(LC_NUMERIC, c"C".as_ptr().cast());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_valid_mess_lang_and_get_lang_arg_work() {
        assert!(!is_valid_mess_lang(None));
        assert!(!is_valid_mess_lang(Some(c"C")));
        assert!(!is_valid_mess_lang(Some(c"C.UTF-8")));
        assert!(is_valid_mess_lang(Some(c"en_US.UTF-8")));

        assert_eq!(
            get_lang_arg(&mut crate::os::env::ExpandCtx::new(), 0),
            Some(c"messages")
        );
        assert_eq!(
            get_lang_arg(&mut crate::os::env::ExpandCtx::new(), 3),
            Some(c"collate")
        );

        assert_eq!(eval_plural_expr(b"(n != 1)", 1), 0);
        assert_eq!(eval_plural_expr(b"(n != 1)", 2), 1);
        let slavic =
            b"n%10==1 && n%100!=11 ? 0 : n%10>=2 && n%10<=4 && (n%100<10 || n%100>=20) ? 1 : 2";
        assert_eq!(eval_plural_expr(slavic, 1), 0);
        assert_eq!(eval_plural_expr(slavic, 2), 1);
        assert_eq!(eval_plural_expr(slavic, 5), 2);
        assert_eq!(eval_plural_expr(slavic, 11), 2);
        assert_eq!(eval_plural_expr(slavic, 21), 0);

        let cands = locale_candidates("ja_JP.UTF-8");
        assert!(cands.iter().any(|c| c == "ja"));
    }

    #[test]
    fn message_locale_candidates_respect_c_locale_and_language_order() {
        assert!(message_locale_candidates("C", Some("de")).is_empty());
        assert!(message_locale_candidates("C.UTF-8", Some("de")).is_empty());
        assert!(message_locale_candidates("POSIX", Some("de")).is_empty());
        assert!(message_locale_candidates("de_DE", Some("C:de")).is_empty());
        assert!(message_locale_candidates("de_DE", Some("C.UTF-8:de")).is_empty());
        assert_eq!(
            message_locale_candidates("de_DE", Some("fr::POSIX:de")),
            ["fr"]
        );

        let cands = message_locale_candidates("de_DE.UTF-8", Some("fr:de"));
        assert_eq!(cands.first().map(String::as_str), Some("fr"));
        assert!(
            cands.iter().position(|c| c == "de").unwrap()
                > cands.iter().position(|c| c == "fr").unwrap()
        );
    }

    #[test]
    fn gettext_falls_back_to_the_next_catalog_when_a_message_is_missing() {
        let first = MoCatalog {
            path: PathBuf::new(),
            plural_expr: Box::default(),
            entries: Box::default(),
        };
        let second = MoCatalog {
            path: PathBuf::new(),
            plural_expr: Box::default(),
            entries: vec![MoEntry {
                msgid: b"Current language".to_vec().into_boxed_slice(),
                forms: vec![c"Aktuelle Sprache"].into_boxed_slice(),
            }]
            .into_boxed_slice(),
        };

        assert_eq!(
            find_gettext([&first, &second], b"Current language"),
            Some(c"Aktuelle Sprache")
        );

        let plural = MoCatalog {
            path: PathBuf::new(),
            plural_expr: b"(n != 1)".to_vec().into_boxed_slice(),
            entries: vec![MoEntry {
                msgid: b"files".to_vec().into_boxed_slice(),
                forms: vec![c"file", c"files"].into_boxed_slice(),
            }]
            .into_boxed_slice(),
        };
        assert_eq!(
            find_ngettext([&first, &plural], b"files", 2),
            Some(c"files")
        );
    }
}
