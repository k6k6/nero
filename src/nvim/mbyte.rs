//! Multibyte UTF-8 character and encoding handling (`src/nvim/mbyte.c`).
#![forbid(unsafe_code)]

use crate::arabic::arabic_combine;
use crate::charset::{
    ascii_iswhite, ascii2cells, tolower_asc, toupper_asc, vim_isprintc, vim_iswordc_tab,
};
use crate::cursor::{Colnr, CursorPos, get_cursor_pos_ptr};
use crate::drawscreen::{UPD_NOT_VALID, redraw_all_later};
use crate::errors::*;
use crate::eval::typval::{
    EvalFuncData, TypVal, VarType, Varnumber, tv_check_for_string_arg, tv_get_string,
    tv_get_string_buf, tv_list_alloc, tv_list_alloc_ret, tv_list_append_list,
    tv_list_append_number, tv_list_first, tv_list_len,
};
use crate::fileio::{call_iconv, call_iconv_close, call_iconv_open};
use crate::globals::*;
use crate::grid::CharBoundsOff;
use crate::input::beep_flush;
use crate::mark::mark_mb_adjustpos;
use crate::message::{emsg, msg, semsg};
use crate::r#move::changed_window_setting_all;
use crate::option_vars::*;
use crate::optionstr::check_chars_options;
use crate::os::env::ExpandCtx;
use crate::os::fs::os_errno;
use crate::os::lang::{os_locale_codeset, os_towlower, os_towupper};
#[cfg(windows)]
pub use crate::os::lang::{utf8_to_utf16, utf16_to_utf8};
use crate::utf8proc::{
    UTF8PROC_BOUNDCLASS_CONTROL, UTF8PROC_BOUNDCLASS_CR, UTF8PROC_BOUNDCLASS_EXTENDED_PICTOGRAPHIC,
    UTF8PROC_BOUNDCLASS_OTHER, UTF8PROC_BOUNDCLASS_PREPEND, UTF8PROC_BOUNDCLASS_REGIONAL_INDICATOR,
    UTF8PROC_BOUNDCLASS_SPACINGMARK, UTF8PROC_CASEFOLD, UTF8PROC_CATEGORY_LU, UTF8PROC_CATEGORY_ME,
    UTF8PROC_CATEGORY_MN, UTF8PROC_CATEGORY_NO, UTF8PROC_INDIC_CONJUNCT_BREAK_CONSONANT,
    UTF8PROC_INDIC_CONJUNCT_BREAK_EXTEND, UTF8PROC_INDIC_CONJUNCT_BREAK_LINKER,
    grapheme_break_extended, utf8proc_decompose_char, utf8proc_get_property,
    utf8proc_grapheme_break, utf8proc_grapheme_break_stateful, utf8proc_property_t,
    utf8proc_tolower, utf8proc_toupper,
};
use crate::window::WinInfoInfo;
use std::ffi::CStr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CharInfo {
    pub value: i32,
    pub len: i32,
}

#[derive(Clone, Copy)]
pub struct StrCharInfo<'a> {
    pub ptr: &'a [u8],
    pub chr: CharInfo,
}

impl<'a> StrCharInfo<'a> {
    #[inline]
    pub fn from_cstr(text: &'a CStr) -> Self {
        let ptr = text.to_bytes();
        Self {
            ptr,
            chr: utf_ptr2_char_info(ptr),
        }
    }

    #[inline]
    pub const fn cstr(&self) -> &'a [u8] {
        self.ptr
    }

    #[inline(always)]
    pub const fn is_empty(&self) -> bool {
        self.ptr.is_empty()
    }

    #[inline(always)]
    pub const fn first_byte(&self) -> u8 {
        match self.ptr.first() {
            Some(&b) => b,
            None => 0,
        }
    }

    #[inline(always)]
    pub fn offset_from(&self, base: &[u8]) -> usize {
        (self.ptr.as_ptr() as usize).saturating_sub(base.as_ptr() as usize)
    }

    #[inline(always)]
    pub fn offset_from_bytes(&self, base: &[u8]) -> usize {
        (self.ptr.as_ptr() as usize).saturating_sub(base.as_ptr() as usize)
    }

    #[inline(always)]
    pub fn advance_bytes(self, n: usize) -> Self {
        let ptr = &self.ptr[n..];
        Self {
            ptr,
            chr: utf_ptr2_char_info(ptr),
        }
    }
}

#[derive(Clone, Copy)]
pub struct ClusterInfo<'a> {
    pub next: StrCharInfo<'a>,
    pub cells: i32,
    pub first_compose: bool,
}

pub type GraphemeState = i32;

const MB_MAXCHAR: i32 = 6;

const ENC_8BIT: i32 = 0x01;
const ENC_DBCS: i32 = 0x02;
const ENC_ENDIAN_B: i32 = 0x10;
const ENC_LATIN9: i32 = 0x400;
const ENC_MACROMAN: i32 = 0x800;

const CONV_TO_UTF8: i32 = 1;
const CONV_9_TO_UTF8: i32 = 2;
const CONV_TO_LATIN1: i32 = 3;
const CONV_TO_LATIN9: i32 = 4;
const CONV_ICONV: i32 = 5;

const DBCS_JPN: i32 = 932;
const DBCS_JPNU: i32 = 9932;
const DBCS_KOR: i32 = 949;
const DBCS_KORU: i32 = 9949;
const DBCS_CHS: i32 = 936;
const DBCS_CHSU: i32 = 9936;
const DBCS_CHT: i32 = 950;
const DBCS_CHTU: i32 = 9950;
const DBCS_DEBUG: i32 = -1;

pub(crate) const K_OPT_CMP_FLAG_INTERNAL: u32 = 0x01;
pub(crate) const K_OPT_CMP_FLAG_KEEPASCII: u32 = 0x02;

const ICONV_E2BIG: i32 = 7;
#[cfg(windows)]
const ICONV_EILSEQ: i32 = 42;
#[cfg(target_os = "linux")]
const ICONV_EILSEQ: i32 = 84;
#[cfg(all(not(windows), not(target_os = "linux")))]
const ICONV_EILSEQ: i32 = 92;

#[cfg(windows)]
pub(crate) const CP_UTF8: u32 = 65001;

#[derive(Debug)]
pub struct Vimconv {
    pub vc_type: i32,
    pub vc_factor: i32,
    pub vc_fd: Option<usize>,
    pub vc_fail: bool,
}

impl Vimconv {
    pub const fn new() -> Self {
        Self {
            vc_type: 0,
            vc_factor: 0,
            vc_fd: None,
            vc_fail: false,
        }
    }

    /// Convert one complete value, not one chunk of a stream.
    pub(crate) fn convert_complete(self, src: &[u8]) -> Option<Vec<u8>> {
        let mut len = src.len();
        let mut bytes = string_convert(&self, src, Some(&mut len))?;
        if self.vc_type == CONV_ICONV {
            len += finish_iconv(self.vc_fd? as isize, &mut bytes, len).ok()?;
        }
        bytes.truncate(len);
        Some(bytes)
    }
}

impl Default for Vimconv {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Vimconv {
    fn drop(&mut self) {
        if self.vc_type == CONV_ICONV
            && let Some(fd) = self.vc_fd.take()
        {
            call_iconv_close(fd as isize);
        }
        self.vc_type = CONV_NONE;
        self.vc_fd = None;
    }
}

#[derive(Clone, Copy)]
struct Interval {
    first: i32,
    last: i32,
}

#[derive(Clone, Copy)]
struct ClInterval {
    first: u32,
    last: u32,
    cls: u32,
}

#[derive(Clone, Copy)]
struct CwInterval {
    first: i64,
    last: i64,
    width: i8,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WorkingStatus {
    KUnknown = 0,
    Working = 1,
    KBroken = 2,
}

struct EncCanonEntry {
    name: &'static CStr,
    prop: i32,
    #[expect(dead_code)]
    codepage: i32,
}

struct EncAliasEntry {
    name: &'static CStr,
    canon: usize,
}

const E_LIST_ITEM_NR_IS_NOT_LIST: &CStr = c"E1109: List item %d is not a List";
const E_LIST_ITEM_NR_DOES_NOT_CONTAIN_3_NUMBERS: &CStr =
    c"E1110: List item %d does not contain 3 numbers";
const E_LIST_ITEM_NR_RANGE_INVALID: &CStr = c"E1111: List item %d range invalid";
const E_LIST_ITEM_NR_CELL_WIDTH_INVALID: &CStr = c"E1112: List item %d cell width invalid";
const E_OVERLAPPING_RANGES_FOR_NR: &CStr = c"E1113: Overlapping ranges for 0x%lx";
const E_ONLY_VALUES_OF_0X80_AND_HIGHER_SUPPORTED: &CStr =
    c"E1114: Only values of 0x80 and higher supported";

pub static UTF8LEN_TAB: [u8; 256] = [
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 0?
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 1?
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 2?
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 3?
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 4?
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 5?
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 6?
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 7?
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 8?
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 9?
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // A?
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // B?
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, // C?
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, // D?
    3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, // E?
    4, 4, 4, 4, 4, 4, 4, 4, 5, 5, 5, 5, 6, 6, 1, 1, // F?
];

pub static UTF8LEN_TAB_ZERO: [u8; 256] = [
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 0?
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 1?
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 2?
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 3?
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 4?
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 5?
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 6?
    1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, // 7?
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 8?
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // 9?
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // A?
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, // B?
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, // C?
    2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, 2, // D?
    3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, 3, // E?
    4, 4, 4, 4, 4, 4, 4, 4, 5, 5, 5, 5, 6, 6, 0, 0, // F?
];

const IDX_LATIN_1: usize = 0;
const IDX_ISO_2: usize = 1;
const IDX_ISO_3: usize = 2;
const IDX_ISO_4: usize = 3;
const IDX_ISO_5: usize = 4;
const IDX_ISO_6: usize = 5;
const IDX_ISO_7: usize = 6;
const IDX_ISO_8: usize = 7;
const IDX_ISO_9: usize = 8;
const IDX_ISO_10: usize = 9;
const IDX_ISO_11: usize = 10;
const IDX_ISO_13: usize = 11;
const IDX_ISO_14: usize = 12;
const IDX_ISO_15: usize = 13;
const IDX_UTF8: usize = 16;
const IDX_UCS2: usize = 17;
const IDX_UCS2LE: usize = 18;
const IDX_UTF16: usize = 19;
const IDX_UTF16BE: usize = 20;
const IDX_UTF16LE: usize = 21;
const IDX_UCS4: usize = 22;
const IDX_UCS4LE: usize = 23;
const IDX_EUC_JP: usize = 25;
const IDX_SJIS: usize = 26;
const IDX_EUC_KR: usize = 27;
const IDX_EUC_CN: usize = 28;
const IDX_EUC_TW: usize = 29;
const IDX_BIG5: usize = 30;
const IDX_CP932: usize = 46;
const IDX_CP936: usize = 47;
const IDX_CP949: usize = 48;
const IDX_CP950: usize = 49;
const IDX_MACROMAN: usize = 58;
const IDX_COUNT: usize = 60;

static ENC_CANON_TABLE: [EncCanonEntry; IDX_COUNT] = [
    EncCanonEntry {
        name: c"latin1",
        prop: ENC_8BIT + ENC_LATIN1,
        codepage: 1252,
    },
    EncCanonEntry {
        name: c"iso-8859-2",
        prop: ENC_8BIT,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"iso-8859-3",
        prop: ENC_8BIT,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"iso-8859-4",
        prop: ENC_8BIT,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"iso-8859-5",
        prop: ENC_8BIT,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"iso-8859-6",
        prop: ENC_8BIT,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"iso-8859-7",
        prop: ENC_8BIT,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"iso-8859-8",
        prop: ENC_8BIT,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"iso-8859-9",
        prop: ENC_8BIT,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"iso-8859-10",
        prop: ENC_8BIT,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"iso-8859-11",
        prop: ENC_8BIT,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"iso-8859-13",
        prop: ENC_8BIT,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"iso-8859-14",
        prop: ENC_8BIT,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"iso-8859-15",
        prop: ENC_8BIT + ENC_LATIN9,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"koi8-r",
        prop: ENC_8BIT,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"koi8-u",
        prop: ENC_8BIT,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"utf-8",
        prop: ENC_UNICODE,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"ucs-2",
        prop: ENC_UNICODE + ENC_ENDIAN_B + ENC_2BYTE,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"ucs-2le",
        prop: ENC_UNICODE + ENC_ENDIAN_L + ENC_2BYTE,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"utf-16",
        prop: ENC_UNICODE + ENC_ENDIAN_B + ENC_2WORD,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"utf-16be",
        prop: ENC_UNICODE + ENC_ENDIAN_B + ENC_2WORD,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"utf-16le",
        prop: ENC_UNICODE + ENC_ENDIAN_L + ENC_2WORD,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"ucs-4",
        prop: ENC_UNICODE + ENC_ENDIAN_B + ENC_4BYTE,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"ucs-4le",
        prop: ENC_UNICODE + ENC_ENDIAN_L + ENC_4BYTE,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"debug",
        prop: ENC_DBCS,
        codepage: DBCS_DEBUG,
    },
    EncCanonEntry {
        name: c"euc-jp",
        prop: ENC_DBCS,
        codepage: DBCS_JPNU,
    },
    EncCanonEntry {
        name: c"sjis",
        prop: ENC_DBCS,
        codepage: DBCS_JPN,
    },
    EncCanonEntry {
        name: c"euc-kr",
        prop: ENC_DBCS,
        codepage: DBCS_KORU,
    },
    EncCanonEntry {
        name: c"euc-cn",
        prop: ENC_DBCS,
        codepage: DBCS_CHSU,
    },
    EncCanonEntry {
        name: c"euc-tw",
        prop: ENC_DBCS,
        codepage: DBCS_CHTU,
    },
    EncCanonEntry {
        name: c"big5",
        prop: ENC_DBCS,
        codepage: DBCS_CHT,
    },
    EncCanonEntry {
        name: c"cp437",
        prop: ENC_8BIT,
        codepage: 437,
    },
    EncCanonEntry {
        name: c"cp737",
        prop: ENC_8BIT,
        codepage: 737,
    },
    EncCanonEntry {
        name: c"cp775",
        prop: ENC_8BIT,
        codepage: 775,
    },
    EncCanonEntry {
        name: c"cp850",
        prop: ENC_8BIT,
        codepage: 850,
    },
    EncCanonEntry {
        name: c"cp852",
        prop: ENC_8BIT,
        codepage: 852,
    },
    EncCanonEntry {
        name: c"cp855",
        prop: ENC_8BIT,
        codepage: 855,
    },
    EncCanonEntry {
        name: c"cp857",
        prop: ENC_8BIT,
        codepage: 857,
    },
    EncCanonEntry {
        name: c"cp860",
        prop: ENC_8BIT,
        codepage: 860,
    },
    EncCanonEntry {
        name: c"cp861",
        prop: ENC_8BIT,
        codepage: 861,
    },
    EncCanonEntry {
        name: c"cp862",
        prop: ENC_8BIT,
        codepage: 862,
    },
    EncCanonEntry {
        name: c"cp863",
        prop: ENC_8BIT,
        codepage: 863,
    },
    EncCanonEntry {
        name: c"cp865",
        prop: ENC_8BIT,
        codepage: 865,
    },
    EncCanonEntry {
        name: c"cp866",
        prop: ENC_8BIT,
        codepage: 866,
    },
    EncCanonEntry {
        name: c"cp869",
        prop: ENC_8BIT,
        codepage: 869,
    },
    EncCanonEntry {
        name: c"cp874",
        prop: ENC_8BIT,
        codepage: 874,
    },
    EncCanonEntry {
        name: c"cp932",
        prop: ENC_DBCS,
        codepage: DBCS_JPN,
    },
    EncCanonEntry {
        name: c"cp936",
        prop: ENC_DBCS,
        codepage: DBCS_CHS,
    },
    EncCanonEntry {
        name: c"cp949",
        prop: ENC_DBCS,
        codepage: DBCS_KOR,
    },
    EncCanonEntry {
        name: c"cp950",
        prop: ENC_DBCS,
        codepage: DBCS_CHT,
    },
    EncCanonEntry {
        name: c"cp1250",
        prop: ENC_8BIT,
        codepage: 1250,
    },
    EncCanonEntry {
        name: c"cp1251",
        prop: ENC_8BIT,
        codepage: 1251,
    },
    EncCanonEntry {
        name: c"cp1253",
        prop: ENC_8BIT,
        codepage: 1253,
    },
    EncCanonEntry {
        name: c"cp1254",
        prop: ENC_8BIT,
        codepage: 1254,
    },
    EncCanonEntry {
        name: c"cp1255",
        prop: ENC_8BIT,
        codepage: 1255,
    },
    EncCanonEntry {
        name: c"cp1256",
        prop: ENC_8BIT,
        codepage: 1256,
    },
    EncCanonEntry {
        name: c"cp1257",
        prop: ENC_8BIT,
        codepage: 1257,
    },
    EncCanonEntry {
        name: c"cp1258",
        prop: ENC_8BIT,
        codepage: 1258,
    },
    EncCanonEntry {
        name: c"macroman",
        prop: ENC_8BIT + ENC_MACROMAN,
        codepage: 0,
    },
    EncCanonEntry {
        name: c"hp-roman8",
        prop: ENC_8BIT,
        codepage: 0,
    },
];

static ENC_ALIAS_TABLE: &[EncAliasEntry] = &[
    EncAliasEntry {
        name: c"ansi",
        canon: IDX_LATIN_1,
    },
    EncAliasEntry {
        name: c"iso-8859-1",
        canon: IDX_LATIN_1,
    },
    EncAliasEntry {
        name: c"iso-8859",
        canon: IDX_LATIN_1,
    },
    EncAliasEntry {
        name: c"latin2",
        canon: IDX_ISO_2,
    },
    EncAliasEntry {
        name: c"latin3",
        canon: IDX_ISO_3,
    },
    EncAliasEntry {
        name: c"latin4",
        canon: IDX_ISO_4,
    },
    EncAliasEntry {
        name: c"cyrillic",
        canon: IDX_ISO_5,
    },
    EncAliasEntry {
        name: c"arabic",
        canon: IDX_ISO_6,
    },
    EncAliasEntry {
        name: c"greek",
        canon: IDX_ISO_7,
    },
    EncAliasEntry {
        name: c"hebrew",
        canon: IDX_ISO_8,
    },
    EncAliasEntry {
        name: c"latin5",
        canon: IDX_ISO_9,
    },
    EncAliasEntry {
        name: c"turkish",
        canon: IDX_ISO_9,
    },
    EncAliasEntry {
        name: c"latin6",
        canon: IDX_ISO_10,
    },
    EncAliasEntry {
        name: c"nordic",
        canon: IDX_ISO_10,
    },
    EncAliasEntry {
        name: c"thai",
        canon: IDX_ISO_11,
    },
    EncAliasEntry {
        name: c"latin7",
        canon: IDX_ISO_13,
    },
    EncAliasEntry {
        name: c"latin8",
        canon: IDX_ISO_14,
    },
    EncAliasEntry {
        name: c"latin9",
        canon: IDX_ISO_15,
    },
    EncAliasEntry {
        name: c"utf8",
        canon: IDX_UTF8,
    },
    EncAliasEntry {
        name: c"unicode",
        canon: IDX_UCS2,
    },
    EncAliasEntry {
        name: c"ucs2",
        canon: IDX_UCS2,
    },
    EncAliasEntry {
        name: c"ucs2be",
        canon: IDX_UCS2,
    },
    EncAliasEntry {
        name: c"ucs-2be",
        canon: IDX_UCS2,
    },
    EncAliasEntry {
        name: c"ucs2le",
        canon: IDX_UCS2LE,
    },
    EncAliasEntry {
        name: c"utf16",
        canon: IDX_UTF16,
    },
    EncAliasEntry {
        name: c"utf16be",
        canon: IDX_UTF16BE,
    },
    EncAliasEntry {
        name: c"utf-16be",
        canon: IDX_UTF16BE,
    },
    EncAliasEntry {
        name: c"utf16le",
        canon: IDX_UTF16LE,
    },
    EncAliasEntry {
        name: c"ucs4",
        canon: IDX_UCS4,
    },
    EncAliasEntry {
        name: c"ucs4be",
        canon: IDX_UCS4,
    },
    EncAliasEntry {
        name: c"ucs-4be",
        canon: IDX_UCS4,
    },
    EncAliasEntry {
        name: c"ucs4le",
        canon: IDX_UCS4LE,
    },
    EncAliasEntry {
        name: c"utf32",
        canon: IDX_UCS4,
    },
    EncAliasEntry {
        name: c"utf-32",
        canon: IDX_UCS4,
    },
    EncAliasEntry {
        name: c"utf32be",
        canon: IDX_UCS4,
    },
    EncAliasEntry {
        name: c"utf-32be",
        canon: IDX_UCS4,
    },
    EncAliasEntry {
        name: c"utf32le",
        canon: IDX_UCS4LE,
    },
    EncAliasEntry {
        name: c"utf-32le",
        canon: IDX_UCS4LE,
    },
    EncAliasEntry {
        name: c"932",
        canon: IDX_CP932,
    },
    EncAliasEntry {
        name: c"949",
        canon: IDX_CP949,
    },
    EncAliasEntry {
        name: c"936",
        canon: IDX_CP936,
    },
    EncAliasEntry {
        name: c"gbk",
        canon: IDX_CP936,
    },
    EncAliasEntry {
        name: c"950",
        canon: IDX_CP950,
    },
    EncAliasEntry {
        name: c"eucjp",
        canon: IDX_EUC_JP,
    },
    EncAliasEntry {
        name: c"unix-jis",
        canon: IDX_EUC_JP,
    },
    EncAliasEntry {
        name: c"ujis",
        canon: IDX_EUC_JP,
    },
    EncAliasEntry {
        name: c"shift-jis",
        canon: IDX_SJIS,
    },
    EncAliasEntry {
        name: c"pck",
        canon: IDX_SJIS,
    },
    EncAliasEntry {
        name: c"euckr",
        canon: IDX_EUC_KR,
    },
    EncAliasEntry {
        name: c"5601",
        canon: IDX_EUC_KR,
    },
    EncAliasEntry {
        name: c"euccn",
        canon: IDX_EUC_CN,
    },
    EncAliasEntry {
        name: c"gb2312",
        canon: IDX_EUC_CN,
    },
    EncAliasEntry {
        name: c"euctw",
        canon: IDX_EUC_TW,
    },
    EncAliasEntry {
        name: c"japan",
        canon: IDX_EUC_JP,
    },
    EncAliasEntry {
        name: c"korea",
        canon: IDX_EUC_KR,
    },
    EncAliasEntry {
        name: c"prc",
        canon: IDX_EUC_CN,
    },
    EncAliasEntry {
        name: c"zh-cn",
        canon: IDX_EUC_CN,
    },
    EncAliasEntry {
        name: c"chinese",
        canon: IDX_EUC_CN,
    },
    EncAliasEntry {
        name: c"zh-tw",
        canon: IDX_EUC_TW,
    },
    EncAliasEntry {
        name: c"taiwan",
        canon: IDX_EUC_TW,
    },
    EncAliasEntry {
        name: c"cp950",
        canon: IDX_BIG5,
    },
    EncAliasEntry {
        name: c"950",
        canon: IDX_BIG5,
    },
    EncAliasEntry {
        name: c"mac",
        canon: IDX_MACROMAN,
    },
    EncAliasEntry {
        name: c"mac-roman",
        canon: IDX_MACROMAN,
    },
];

static HAS_CW_TABLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

struct MbyteModuleState {
    cw_table: std::cell::RefCell<Vec<CwInterval>>,
    iconv_working: std::cell::Cell<WorkingStatus>,
}

impl MbyteModuleState {
    const fn new() -> Self {
        Self {
            cw_table: std::cell::RefCell::new(Vec::new()),
            iconv_working: std::cell::Cell::new(WorkingStatus::KUnknown),
        }
    }
}

std::thread_local! {
    static MBYTE_STATE: MbyteModuleState = const { MbyteModuleState::new() };
}

#[inline]
fn mbyte_st<R>(f: impl FnOnce(&MbyteModuleState) -> R) -> R {
    MBYTE_STATE.with(f)
}

use crate::api::ui::MAX_SCHAR_SIZE;
use crate::change::TAB;
use crate::charset::NL;
use crate::fileio::{
    ENC_2BYTE, ENC_2WORD, ENC_4BYTE, ENC_ENDIAN_L, ENC_LATIN1, ENC_UNICODE, ICONV_EINVAL,
};
use crate::globals::IOSIZE;
use crate::keycodes::{K_SPECIAL, KE_FILLER, KS_SPECIAL};
use crate::regexp::{GRAPHEME_STATE_INIT, NUMBUFLEN};
use crate::viml::parser::parser::CONV_NONE;

#[inline]
const fn utf_is_trail_byte(byte: u8) -> bool {
    (byte & 0xC0) == 0x80
}

#[inline]
fn basechar_cells_and_compose(c: CharInfo) -> (i32, bool) {
    if c.value < 0 {
        (4, false)
    } else if c.value < 0x80 {
        (ascii2cells(c.value), false)
    } else {
        let prop = utf8proc_get_property(c.value);
        let bc = prop.boundclass();
        let fc = matches!(
            bc,
            crate::utf8proc::UTF8PROC_BOUNDCLASS_EXTEND
                | crate::utf8proc::UTF8PROC_BOUNDCLASS_ZWJ
                | UTF8PROC_BOUNDCLASS_SPACINGMARK
        );
        (utf_char2cells_with_prop(c.value, prop), fc)
    }
}

#[inline]
pub fn mb_idx_back(bytes: &[u8], idx: &mut usize) {
    if *idx > 0 {
        let prev = *idx - 1;
        let step = 1 + utf_head_off_slice(bytes, prev) as usize;
        *idx = idx.saturating_sub(step);
    }
}

pub trait AsMbyteSlice {
    fn with_char_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R;
    fn with_cluster_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R;
}

impl AsMbyteSlice for &[u8] {
    #[inline]
    fn with_char_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        f(self)
    }
    #[inline]
    fn with_cluster_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        f(self)
    }
}

impl AsMbyteSlice for &mut [u8] {
    #[inline]
    fn with_char_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        f(self)
    }
    #[inline]
    fn with_cluster_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        f(self)
    }
}

impl<const N: usize> AsMbyteSlice for &[u8; N] {
    #[inline]
    fn with_char_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        f(*self)
    }
    #[inline]
    fn with_cluster_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        f(*self)
    }
}

impl<const N: usize> AsMbyteSlice for &mut [u8; N] {
    #[inline]
    fn with_char_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        f(*self)
    }
    #[inline]
    fn with_cluster_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        f(*self)
    }
}

impl AsMbyteSlice for &CStr {
    #[inline]
    fn with_char_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        f(self.to_bytes())
    }
    #[inline]
    fn with_cluster_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        f(self.to_bytes())
    }
}

impl AsMbyteSlice for crate::option_vars::RcSlice {
    #[inline]
    fn with_char_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        f(self.as_slice())
    }
    #[inline]
    fn with_cluster_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        f(self.as_slice())
    }
}

impl AsMbyteSlice for &crate::option_vars::RcSlice {
    #[inline]
    fn with_char_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        f(self.as_slice())
    }
    #[inline]
    fn with_cluster_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        f(self.as_slice())
    }
}

impl AsMbyteSlice for crate::option_vars::RcCStr {
    #[inline]
    fn with_char_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        f(self.to_bytes())
    }
    #[inline]
    fn with_cluster_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        f(self.to_bytes())
    }
}

impl AsMbyteSlice for &crate::option_vars::RcCStr {
    #[inline]
    fn with_char_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        f(self.to_bytes())
    }
    #[inline]
    fn with_cluster_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        f(self.to_bytes())
    }
}

#[inline]
pub fn utf_ptr2_char_info(bytes: impl AsMbyteSlice) -> CharInfo {
    bytes.with_char_bytes(|bytes| {
        let b0 = bytes.first().copied().unwrap_or(0);
        if b0 < 0x80 {
            return CharInfo {
                value: i32::from(b0),
                len: 1,
            };
        }
        utf_slice2_char_info(bytes)
    })
}

#[inline(always)]
pub fn utf_slice2_str_char_info(ptr: &[u8]) -> StrCharInfo<'_> {
    utf_slice2_str_char_info_no_nul(crate::memory::bytes_until_nul(ptr))
}

/// Decode text whose end is already known, without searching for a NUL.
///
/// `ptr` must exclude the terminating NUL and contain no embedded NULs. In
/// particular, a `CStr::to_bytes()` slice and all its suffixes meet this
/// contract. Keep the scanning entry point for arbitrary byte buffers.
#[inline(always)]
pub fn utf_slice2_str_char_info_no_nul(ptr: &[u8]) -> StrCharInfo<'_> {
    StrCharInfo {
        ptr,
        chr: utf_ptr2_char_info(ptr),
    }
}

#[inline]
pub fn utf_ptr2_char_info_len(bytes: &[u8], size: i32) -> CharInfo {
    assert!(size >= 0);
    if size == 0 {
        return CharInfo { value: -1, len: 1 };
    }
    let max_len = (size as usize).min(MB_MAXCHAR as usize).min(bytes.len());
    let slice = &bytes[..max_len];
    let b0 = slice.first().copied().unwrap_or(0);
    if b0 < 0x80 {
        return CharInfo {
            value: i32::from(b0),
            len: 1,
        };
    }
    utf_slice2_char_info(slice)
}

#[inline]
pub fn utf_slice2_char_info(bytes: &[u8]) -> CharInfo {
    let Some(&first) = bytes.first() else {
        return CharInfo { value: -1, len: 1 };
    };
    if first < 0x80 {
        CharInfo {
            value: i32::from(first),
            len: 1,
        }
    } else {
        let len = usize::from(UTF8LEN_TAB[first as usize]);
        let Some(chunk) = bytes.get(..len) else {
            return CharInfo { value: -1, len: 1 };
        };
        let code_point = utf_slice2_char_info_impl(chunk);
        CharInfo {
            value: code_point,
            len: if code_point < 0 { 1 } else { len as i32 },
        }
    }
}

#[inline]
pub fn utf_cluster_cells(bytes: &[u8]) -> i32 {
    if bytes.is_empty() {
        return opt_vars().dy_escape_width.get();
    }
    let ci = utf_ptr2_str_char_info_len(bytes, bytes.len() as i32);
    let mut scratch = bytes.len() as i32;
    utf_cluster_info_len(ci, &mut scratch).cells
}

/// Returns the code point at the start of `bytes`: the byte itself if it is
/// not the start of a complete multibyte sequence, or 0 if `bytes` is empty.
#[inline]
pub fn utf_slice2char(bytes: &[u8]) -> i32 {
    match bytes.first() {
        None => 0,
        Some(&b0) if b0 < 0x80 => i32::from(b0),
        Some(&b0) => decode_multibyte(bytes).map_or(i32::from(b0), |(c, _)| c),
    }
}

/// Returns the code point at the start of `bytes` like [`utf_slice2char`],
/// or `None` if `bytes` is empty or starts with an illegal byte, which
/// `utf_slice2char` returns as its own value.
#[inline]
pub(crate) fn utf_slice2legal_char(bytes: &[u8]) -> Option<i32> {
    match *bytes.first()? {
        b0 if b0 < 0x80 => Some(i32::from(b0)),
        _ => decode_multibyte(bytes).map(|(c, _)| c),
    }
}

/// Decodes the multibyte sequence at the start of `bytes`, returning its code
/// point and length, or `None` if `bytes` does not start with a complete
/// sequence of two to six bytes. Overlong sequences are decoded.
#[inline]
fn decode_multibyte(bytes: &[u8]) -> Option<(i32, usize)> {
    let len = usize::from(UTF8LEN_TAB[usize::from(*bytes.first()?)]);
    let s = bytes.get(..len).filter(|_| len >= 2)?;
    if !s[1..].iter().all(|&b| (b & 0xC0) == 0x80) {
        return None;
    }
    let v0 = u32::from(s[0]);
    let v1 = u32::from(s[1]);
    let c = match len {
        2 => ((v0 << 6) + v1 - ((0xC0 << 6) + 0x80)) as i32,
        3 => {
            let v2 = u32::from(s[2]);
            ((v0 << 12) + (v1 << 6) + v2 - ((0xE0 << 12) + (0x80 << 6) + 0x80)) as i32
        }
        4 => {
            let v2 = u32::from(s[2]);
            let v3 = u32::from(s[3]);
            ((v0 << 18) + (v1 << 12) + (v2 << 6) + v3
                - ((0xF0 << 18) + (0x80 << 12) + (0x80 << 6) + 0x80)) as i32
        }
        5 => {
            let v2 = u32::from(s[2]);
            let v3 = u32::from(s[3]);
            let v4 = u32::from(s[4]);
            ((v0 << 24) + (v1 << 18) + (v2 << 12) + (v3 << 6) + v4
                - ((0xF8 << 24) + (0x80 << 18) + (0x80 << 12) + (0x80 << 6) + 0x80))
                as i32
        }
        _ => {
            let v2 = u32::from(s[2]);
            let v3 = u32::from(s[3]);
            let v4 = u32::from(s[4]);
            let v5 = u32::from(s[5]);
            ((v0 << 30)
                .wrapping_add(v1 << 24)
                .wrapping_add(v2 << 18)
                .wrapping_add(v3 << 12)
                .wrapping_add(v4 << 6)
                .wrapping_add(v5)
                .wrapping_sub((0x80 << 24) + (0x80 << 18) + (0x80 << 12) + (0x80 << 6) + 0x80))
                as i32
        }
    };
    Some((c, len))
}

#[inline]
pub fn utf_slice2len(bytes: &[u8]) -> usize {
    let Some(&b0) = bytes.first() else {
        return 0;
    };
    if b0 == 0 {
        return 0;
    }
    let len = usize::from(UTF8LEN_TAB[b0 as usize]);
    if bytes
        .get(1..len)
        .is_some_and(|tail| tail.iter().all(|&b| (b & 0xc0) == 0x80))
    {
        len
    } else {
        1
    }
}

#[inline]
pub fn utf_ptr2_str_char_info_len(bytes: &[u8], size: i32) -> StrCharInfo<'_> {
    let n = (size.max(0) as usize).min(bytes.len());
    let ptr = &bytes[..n];
    StrCharInfo {
        ptr,
        chr: utf_ptr2_char_info_len(bytes, size),
    }
}

#[inline]
pub fn utf_cluster_info(cur: StrCharInfo<'_>) -> ClusterInfo<'_> {
    if cur.is_empty() {
        return ClusterInfo {
            next: cur,
            cells: opt_vars().dy_escape_width.get(),
            first_compose: false,
        };
    }
    let adv = (cur.chr.len.max(0) as usize).min(cur.ptr.len());
    let next = &cur.ptr[adv..];
    let next_b = next.first().copied().unwrap_or(0);
    if next_b < 0x80 {
        let (cells, first_compose) = basechar_cells_and_compose(cur.chr);
        return ClusterInfo {
            next: StrCharInfo {
                ptr: next,
                chr: CharInfo {
                    value: i32::from(next_b),
                    len: 1,
                },
            },
            cells,
            first_compose,
        };
    }
    let mut scratch = i32::MAX;
    utf_cluster_info_impl(cur, &mut scratch)
}

#[inline]
pub fn utf_cluster_info_len<'a>(cur: StrCharInfo<'a>, size: &mut i32) -> ClusterInfo<'a> {
    *size -= cur.chr.len;
    let adv = (cur.chr.len.max(0) as usize).min(cur.ptr.len());
    let nextptr = &cur.ptr[adv..];
    let nextval = if *size == 0 {
        -1
    } else {
        i32::from(nextptr.first().copied().unwrap_or(0))
    };
    if nextval < 0x80 {
        let (cells, first_compose) = basechar_cells_and_compose(cur.chr);
        return ClusterInfo {
            next: StrCharInfo {
                ptr: nextptr,
                chr: CharInfo {
                    value: nextval,
                    len: 1,
                },
            },
            cells,
            first_compose,
        };
    }
    utf_cluster_info_impl(cur, size)
}

fn enc_canon_search(bytes: &[u8]) -> Option<usize> {
    ENC_CANON_TABLE
        .iter()
        .position(|entry| bytes == entry.name.to_bytes())
}

pub fn enc_canon_props(bytes: &[u8]) -> i32 {
    if let Some(i) = enc_canon_search(bytes) {
        return ENC_CANON_TABLE[i].prop;
    }
    if bytes.starts_with(b"2byte-") {
        ENC_DBCS
    } else if bytes.starts_with(b"8bit-") || bytes.starts_with(b"iso-8859-") {
        ENC_8BIT
    } else {
        0
    }
}

pub fn bomb_size() -> i32 {
    let mut n = 0;
    if curbuf().b_p_bomb.get() && !curbuf().b_p_bin.get() {
        let fenc = curbuf().b_p_fenc.as_bytes();
        if fenc.is_empty() || fenc == b"utf-8" {
            n = 3;
        } else if fenc.starts_with(b"ucs-2") || fenc.starts_with(b"utf-16") {
            n = 2;
        } else if fenc.starts_with(b"ucs-4") {
            n = 4;
        }
    }
    n
}

pub fn remove_bom(buf: &mut [u8]) {
    let mut len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    let mut i = 0usize;
    while i < len {
        if buf[i..len].starts_with(&[0xef, 0xbb, 0xbf]) {
            buf.copy_within(i + 3..len, i);
            len -= 3;
            buf[len] = 0;
        } else {
            i += 1;
        }
    }
}

pub fn mb_get_class(bytes: &[u8]) -> i32 {
    mb_get_class_tab(bytes, &curbuf().b_chartab.get())
}

pub fn mb_get_class_tab(bytes: &[u8], chartab: &[u64; 4]) -> i32 {
    let b0 = bytes.first().copied().unwrap_or(0);
    if UTF8LEN_TAB[b0 as usize] == 1 {
        return byte_class(b0, chartab);
    }
    utf_class_tab(utf_slice2char(bytes), chartab)
}

/// The class of a character that is a single byte.
#[inline]
fn byte_class(b: u8, chartab: &[u64; 4]) -> i32 {
    if b == 0 || ascii_iswhite(i32::from(b)) {
        0
    } else if vim_iswordc_tab(i32::from(b), chartab) {
        2
    } else {
        1
    }
}

/// Classifies characters like [`mb_get_class()`] and [`vim_iswordp()`] with
/// one buffer's 'iskeyword', which is looked up only once.
///
/// [`vim_iswordp()`]: crate::charset::vim_iswordp
#[derive(Clone, Copy, Debug)]
pub struct CharClasses {
    chartab: [u64; 4],
}

/// A character with its composing characters, classified by
/// [`CharClasses`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClassifiedChar {
    /// The length in bytes ([`utfc_slice2len()`]).
    pub len: usize,
    /// The class ([`mb_get_class()`]).
    pub class: i32,
    /// The first code point.
    c: i32,
}

impl CharClasses {
    pub fn new(chartab: [u64; 4]) -> Self {
        Self { chartab }
    }

    /// The classes for the current buffer.
    pub fn of_curbuf() -> Self {
        Self::new(curbuf().b_chartab.get())
    }

    /// The character at the start of `bytes`, or `None` at the end of
    /// `bytes` or at a NUL byte. Each code point is decoded once.
    #[inline]
    pub fn char_at(&self, bytes: &[u8]) -> Option<ClassifiedChar> {
        let mut chars = cluster_indices(bytes);
        let (_, c) = chars.next()?;
        let class = if UTF8LEN_TAB[usize::from(bytes[0])] == 1 {
            byte_class(bytes[0], &self.chartab)
        } else {
            utf_class_tab(c, &self.chartab)
        };
        Some(ClassifiedChar {
            len: chars.offset,
            class,
            c,
        })
    }

    /// Whether `ch` is a word character.
    #[inline]
    pub fn is_word(&self, ch: ClassifiedChar) -> bool {
        // Above 0xFF, a code point is a word character if its class is.
        if ch.c >= 0x100 {
            ch.class >= 2
        } else {
            vim_iswordc_tab(ch.c, &self.chartab)
        }
    }
}

#[inline]
fn prop_is_emojilike(prop: &utf8proc_property_t) -> bool {
    let bc = prop.boundclass();
    bc == UTF8PROC_BOUNDCLASS_EXTENDED_PICTOGRAPHIC || bc == UTF8PROC_BOUNDCLASS_REGIONAL_INDICATOR
}

#[inline]
fn utf_char2cells_with_prop(c: i32, prop: &utf8proc_property_t) -> i32 {
    if !vim_isprintc(c) {
        assert!(c <= 0xFFFF);
        return if c > 0xFF { 6 } else { 4 };
    }

    let n = cw_value(c);
    if n != 0 {
        return n;
    }

    if prop.charwidth() == 2 {
        return 2;
    }
    if prop.ambiguous_width() && opt_vars().p_ambw.first_byte() == b'd' {
        return 2;
    }

    if c >= 0x1f000
        && !prop.ambiguous_width()
        && prop_is_emojilike(prop)
        && opt_vars().p_emoji.get()
    {
        return 2;
    }

    1
}

pub fn utf_char2cells(c: i32) -> i32 {
    if c < 0x80 {
        return 1;
    }
    utf_char2cells_with_prop(c, utf8proc_get_property(c))
}

#[inline]
pub fn slice2cells(s: &[u8]) -> i32 {
    utf_cluster_cells(s)
}

#[inline]
pub fn mb_slice2char_adv(s: &mut &[u8]) -> i32 {
    let c = utf_slice2char(s);
    let len = utfc_slice2len(s).max(1).min(s.len());
    *s = &s[len..];
    c
}

#[inline]
pub fn mb_cslice2char_adv(s: &mut &[u8]) -> i32 {
    let c = utf_slice2char(s);
    let len = utf_slice2len(s).max(1).min(s.len());
    *s = &s[len..];
    c
}

pub fn ptr2cells(bytes: impl AsMbyteSlice) -> i32 {
    bytes.with_cluster_bytes(|bytes| {
        if let Some(&b0) = bytes.first()
            && b0 != 0
            && b0 < 0x80
            && bytes.get(1).is_none_or(|&b1| b1 < 0x80)
        {
            return ascii2cells(i32::from(b0));
        }
        let max_cluster = bytes.len().min(64);
        slice2cells(crate::memory::bytes_until_nul(&bytes[..max_cluster]))
    })
}

/// Return the number of display cells the character at the start of `bytes` occupies.
///
/// Every ASCII byte is one cell wide, including the NUL that ends a line; an empty slice is
/// that end of the line. Use [`ptr2cells`] for 'display' style widths of unprintable ASCII.
pub fn utf_ptr2cells(bytes: impl AsMbyteSlice) -> i32 {
    bytes.with_cluster_bytes(|bytes| {
        if bytes.first().is_none_or(|&b| b < 0x80) {
            return 1;
        }
        utf_cluster_cells(bytes)
    })
}

#[inline]
pub fn utf_slice2_char_info_impl(bytes: &[u8]) -> i32 {
    match *bytes {
        [b0, b1] => {
            if (b1 & 0xC0) != 0x80 {
                return -1;
            }
            ((u32::from(b0) << 6)
                .wrapping_add(u32::from(b1))
                .wrapping_sub(0x80u32 + (0xC0u32 << 6))) as i32
        }
        [b0, b1, b2] => {
            if (b1 & 0xC0) != 0x80 || (b2 & 0xC0) != 0x80 {
                return -1;
            }
            ((u32::from(b0) << 12)
                .wrapping_add(u32::from(b1) << 6)
                .wrapping_add(u32::from(b2))
                .wrapping_sub(0x80u32 + (0x80u32 << 6) + (0xE0u32 << 12))) as i32
        }
        [b0, b1, b2, b3] => {
            if (b1 & 0xC0) != 0x80 || (b2 & 0xC0) != 0x80 || (b3 & 0xC0) != 0x80 {
                return -1;
            }
            ((u32::from(b0) << 18)
                .wrapping_add(u32::from(b1) << 12)
                .wrapping_add(u32::from(b2) << 6)
                .wrapping_add(u32::from(b3))
                .wrapping_sub(0x80u32 + (0x80u32 << 6) + (0x80u32 << 12) + (0xF0u32 << 18)))
                as i32
        }
        [b0, b1, b2, b3, b4] => {
            if (b1 & 0xC0) != 0x80
                || (b2 & 0xC0) != 0x80
                || (b3 & 0xC0) != 0x80
                || (b4 & 0xC0) != 0x80
            {
                return -1;
            }
            ((u32::from(b0) << 24)
                .wrapping_add(u32::from(b1) << 18)
                .wrapping_add(u32::from(b2) << 12)
                .wrapping_add(u32::from(b3) << 6)
                .wrapping_add(u32::from(b4))
                .wrapping_sub(
                    0x80u32 + (0x80u32 << 6) + (0x80u32 << 12) + (0x80u32 << 18) + (0xF8u32 << 24),
                )) as i32
        }
        [b0, b1, b2, b3, b4, b5] => {
            if (b1 & 0xC0) != 0x80
                || (b2 & 0xC0) != 0x80
                || (b3 & 0xC0) != 0x80
                || (b4 & 0xC0) != 0x80
                || (b5 & 0xC0) != 0x80
            {
                return -1;
            }
            ((u32::from(b0) << 30)
                .wrapping_add(u32::from(b1) << 24)
                .wrapping_add(u32::from(b2) << 18)
                .wrapping_add(u32::from(b3) << 12)
                .wrapping_add(u32::from(b4) << 6)
                .wrapping_add(u32::from(b5))
                .wrapping_sub(
                    0x80u32 + (0x80u32 << 6) + (0x80u32 << 12) + (0x80u32 << 18) + (0x80u32 << 24),
                )) as i32
        }
        _ => -1,
    }
}

/// Count display cells up to the first NUL, using `strtrans()` widths for
/// unprintable characters. Honors 'display', 'ambiwidth' and `setcellwidths()`.
pub fn mb_string2cells(bytes: &[u8]) -> i32 {
    let mut width = 0;
    let mut bytes = crate::memory::bytes_until_nul(bytes);
    while let Some((&first, rest)) = bytes.split_first() {
        // A non-ASCII byte may continue the preceding ASCII character's grapheme.
        if first < 0x80 && rest.first().is_none_or(|&next| next < 0x80) {
            width += ascii2cells(i32::from(first));
            bytes = rest;
        } else {
            let ci = StrCharInfo {
                ptr: bytes,
                chr: utf_ptr2_char_info(bytes),
            };
            let cli = utf_cluster_info(ci);
            width += cli.cells;
            bytes = cli.next.ptr;
        }
    }
    width
}

/// Count display cells in the entire slice, including embedded NUL bytes.
pub fn mb_string2cells_len(bytes: &[u8]) -> i32 {
    let mut clen = 0;
    let mut len = bytes.len() as i32;
    if len <= 0 {
        return 0;
    }
    let mut ci = utf_ptr2_str_char_info_len(bytes, len);
    while len > 0 {
        let cli = utf_cluster_info_len(ci, &mut len);
        clen += cli.cells;
        ci = cli.next;
    }
    clen
}

#[inline]
pub fn utf_ptr2char(bytes: impl AsMbyteSlice) -> i32 {
    bytes.with_char_bytes(utf_slice2char)
}

pub(crate) fn utf_safe_read_char_adv(s: &mut &[u8]) -> i32 {
    let Some(&b0) = s.first() else {
        return 0;
    };
    if b0 == 0 {
        return 0;
    }

    let k = usize::from(UTF8LEN_TAB_ZERO[b0 as usize]);
    if k == 1 {
        *s = &s[1..];
        return i32::from(b0);
    }

    if k > 0 && k <= s.len() {
        let c = utf_slice2char(s);
        if c != i32::from(b0) || (c == 0xC3 && s.get(1) == Some(&0x83)) {
            *s = &s[k..];
            return c;
        }
    }

    -1
}

pub fn mb_ptr2char_adv(s: &mut &[u8]) -> i32 {
    mb_slice2char_adv(s)
}

pub fn mb_cptr2char_adv(s: &mut &[u8]) -> i32 {
    mb_cslice2char_adv(s)
}

#[inline]
pub fn utf_iscomposing_first(c: i32) -> bool {
    c >= 128 && !utf8proc_grapheme_break(b' ' as i32, c)
}

pub fn utf_composinglike_slice(p1: &[u8], p2: &[u8], state: Option<&mut GraphemeState>) -> bool {
    if p2.first().is_none_or(|&b| b < 128) {
        return false;
    }
    let first = utf_slice2char(p1);
    let second = utf_slice2char(p2);
    if !utf8proc_grapheme_break_stateful(first, second, state) {
        return true;
    }
    arabic_combine(first, second)
}

pub fn utf_composinglike(p1: &[u8], p2: &[u8], state: Option<&mut GraphemeState>) -> bool {
    let b1 = crate::memory::bytes_until_nul(&p1[..p1.len().min(MB_MAXCHAR as usize)]);
    let b2 = crate::memory::bytes_until_nul(&p2[..p2.len().min(MB_MAXCHAR as usize)]);
    utf_composinglike_slice(b1, b2, state)
}

pub fn utf_iscomposing(c1: i32, c2: i32, state: &mut GraphemeState) -> bool {
    !utf8proc_grapheme_break_stateful(c1, c2, Some(state)) || arabic_combine(c1, c2)
}

#[inline(always)]
pub fn utf_ptr2len(bytes: impl AsMbyteSlice) -> i32 {
    bytes.with_char_bytes(|bytes| utf_slice2len(bytes) as i32)
}

pub fn utf_byte2len(b: i32) -> i32 {
    i32::from(UTF8LEN_TAB[(b as u8) as usize])
}

/// Returns the length of the UTF-8 sequence at the start of `bytes`, reading
/// no further than the end of `bytes`.
///
/// Returns 1 for an empty slice, a NUL, an ASCII or illegal byte, or a
/// sequence interrupted by a byte that is not a continuation byte. A sequence
/// cut off by the end of `bytes` returns the length its lead byte announces,
/// which is then greater than `bytes.len()`.
#[inline]
pub fn utf_ptr2len_len(bytes: &[u8]) -> usize {
    let Some(&b0) = bytes.first() else {
        return 1;
    };
    let len = usize::from(UTF8LEN_TAB[b0 as usize]);
    if len == 1 {
        return 1;
    }
    let m = len.min(bytes.len());
    if bytes[1..m].iter().all(|&b| (b & 0xc0) == 0x80) {
        len
    } else {
        1
    }
}

#[inline(always)]
pub fn utfc_ptr2len(bytes: impl AsMbyteSlice) -> i32 {
    bytes.with_cluster_bytes(|bytes| {
        if let Some(&b0) = bytes.first()
            && b0 != 0
            && b0 < 0x80
            && bytes.get(1).is_none_or(|&b1| b1 < 0x80)
        {
            return 1;
        }
        utfc_slice2len(bytes) as i32
    })
}

/// Returns the length of the character at the start of `bytes`, including its
/// composing characters, or 0 at the end of `bytes` or at a NUL byte.
pub fn utfc_slice2len(bytes: &[u8]) -> usize {
    match *bytes {
        [] | [0, ..] => 0,
        // An ASCII byte that no code point composes with.
        [1..0x80] | [1..0x80, 0..0x80, ..] => 1,
        _ => Cluster::decode(bytes).len,
    }
}

/// A decoded code point with the properties that decide whether the code
/// point after it composes with it.
#[derive(Clone, Copy, Debug)]
struct CodePoint {
    c: i32,
    len: usize,
    boundclass: u32,
    indic_conjunct_break: u32,
}

impl CodePoint {
    #[inline]
    fn new(c: i32, len: usize) -> Self {
        let property = utf8proc_get_property(c);
        Self {
            c,
            len,
            boundclass: property.boundclass(),
            indic_conjunct_break: property.indic_conjunct_break(),
        }
    }

    /// Decodes the multibyte sequence at the start of `bytes`, like
    /// [`decode_multibyte`]. The two- and three-byte sequences that most
    /// multibyte text consists of are decoded inline.
    #[inline(always)]
    fn decode_multibyte(bytes: &[u8]) -> Option<Self> {
        let payload = |b: u8| i32::from(b & 0x3F);
        let (c, len) = match *bytes {
            [b0 @ 0xC0..0xE0, b1 @ 0x80..0xC0, ..] => {
                ((i32::from(b0 & 0x1F) << 6) | payload(b1), 2)
            }
            [b0 @ 0xE0..0xF0, b1 @ 0x80..0xC0, b2 @ 0x80..0xC0, ..] => (
                (i32::from(b0 & 0x0F) << 12) | (payload(b1) << 6) | payload(b2),
                3,
            ),
            _ => decode_multibyte(bytes)?,
        };
        Some(Self::new(c, len))
    }
}

/// A character that starts with a multibyte sequence or with an ASCII byte
/// followed by one.
struct Cluster {
    /// The first code point.
    c: i32,
    /// The length, including composing characters.
    len: usize,
}

impl Cluster {
    /// Decodes the character at the start of `bytes`, which must start with a
    /// multibyte sequence or with an ASCII byte followed by one: callers step
    /// over other characters themselves. Kept out of line so that the callers
    /// stay small enough to inline and keep their state in registers.
    #[inline(never)]
    fn decode(bytes: &[u8]) -> Self {
        let first = match *bytes {
            [b0 @ 1..0x80, ..] => Some(CodePoint::new(i32::from(b0), 1)),
            _ => CodePoint::decode_multibyte(bytes),
        };
        match first {
            Some(first) => Self {
                c: first.c,
                len: compose(bytes, first),
            },
            // A byte that does not start a complete multibyte sequence is a
            // character by itself.
            None => Self {
                c: i32::from(bytes[0]),
                len: 1,
            },
        }
    }
}

/// Returns the length of the character in `bytes` that starts with `first`,
/// including the code points that compose with it.
#[inline(always)]
fn compose(bytes: &[u8], first: CodePoint) -> usize {
    let mut len = first.len;
    let mut prev = first;
    let mut state: GraphemeState = GRAPHEME_STATE_INIT;
    while let Some(next) = bytes
        .get(len..)
        .filter(|rest| rest.first().is_some_and(|&b| b >= 0x80))
        .and_then(CodePoint::decode_multibyte)
    {
        let joins = !grapheme_break_extended(
            prev.boundclass,
            next.boundclass,
            prev.indic_conjunct_break,
            next.indic_conjunct_break,
            Some(&mut state),
        ) || arabic_combine(prev.c, next.c);
        if !joins {
            break;
        }
        len += next.len;
        prev = next;
    }
    len
}

/// Iterates over the characters of `text` the way `MB_PTR_ADV()` steps
/// through them. A character includes its composing characters. Each item
/// is the character's byte offset and its first code point. Iteration stops
/// at the end of `text` or at a NUL byte.
#[derive(Clone, Debug)]
pub struct ClusterIndices<'a> {
    text: &'a [u8],
    offset: usize,
}

/// Returns an iterator over the characters of `text`; see [`ClusterIndices`].
pub fn cluster_indices(text: &[u8]) -> ClusterIndices<'_> {
    ClusterIndices { text, offset: 0 }
}

impl Iterator for ClusterIndices<'_> {
    type Item = (usize, i32);

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let start = self.offset;
        let rest = &self.text[start..];
        let c = match *rest {
            [] | [0, ..] => return None,
            // An ASCII byte that no code point composes with.
            [b0 @ 1..0x80] | [b0 @ 1..0x80, 0..0x80, ..] => {
                self.offset += 1;
                i32::from(b0)
            }
            _ => {
                let cluster = Cluster::decode(rest);
                self.offset += cluster.len;
                cluster.c
            }
        };
        Some((start, c))
    }
}

impl std::iter::FusedIterator for ClusterIndices<'_> {}

impl ClusterIndices<'_> {
    /// Returns the next character whose first code point is `a` or `b`, like
    /// `self.find(|&(_, c)| c == a || c == b)`.
    ///
    /// Only bytes where an encoding of `a` or `b` can start are decoded, eight
    /// bytes at a time. Every ASCII byte starts a character, so other matches
    /// are confirmed by stepping to them from the last ASCII byte before them.
    pub fn find_char(&mut self, a: i32, b: i32) -> Option<(usize, i32)> {
        let ascii = |c: i32| u8::try_from(c).ok().filter(u8::is_ascii);
        match (ascii(a), ascii(b)) {
            (Some(x), Some(y)) => match BytePattern::either(x, y) {
                Some(both) => self.find_char_from(a, b, CharStarts([both])),
                None => self.find_char_from(a, b, CharStarts([x, y].map(BytePattern::exact))),
            },
            _ => {
                // The lead byte of the shortest encoding, and the code point
                // itself, which a byte that is not valid UTF-8 decodes to.
                let starts = |c: i32| {
                    let mut buf = [0; 6];
                    utf_char2slice(c, &mut buf);
                    [buf[0], u8::try_from(c).unwrap_or(buf[0])].map(BytePattern::exact)
                };
                let ([lead_a, raw_a], [lead_b, raw_b]) = (starts(a), starts(b));
                self.find_char_from(a, b, CharStarts([lead_a, raw_a, lead_b, raw_b]))
            }
        }
    }

    #[inline(always)]
    fn find_char_from<const N: usize>(
        &mut self,
        a: i32,
        b: i32,
        starts: CharStarts<N>,
    ) -> Option<(usize, i32)> {
        let is_target = |c: i32| c == a || c == b;
        let text = self.text;
        let mut from = self.offset;
        loop {
            let found = starts.position(text, from, |i| match text[i] {
                0 => true,
                byte @ 1..0x80 => is_target(i32::from(byte)),
                _ => is_target(utf_slice2char(&text[i..])),
            });
            let Some(i) = found else {
                self.offset = text.len();
                return None;
            };
            if text[i] < 0x80 {
                // NUL ends the text; any other ASCII byte found is `a` or `b`.
                self.offset = i;
                return self.next();
            }
            if let Some(ascii) = text[self.offset..=i].iter().rposition(|&byte| byte < 0x80) {
                self.offset += ascii;
            }
            while self.offset <= i {
                let item = self.next()?;
                if is_target(item.1) {
                    return Some(item);
                }
            }
            from = self.offset;
        }
    }
}

const HIGH_BITS: u64 = u64::from_le_bytes([0x80; 8]);

const fn splat(byte: u8) -> u64 {
    u64::from_le_bytes([byte; 8])
}

/// Sets the high bit of each zero byte of `word`. A borrow can also set it
/// in bytes after a zero byte, but never before the first one.
#[inline(always)]
const fn zero_bytes(word: u64) -> u64 {
    word.wrapping_sub(splat(1)) & !word & HIGH_BITS
}

/// A test `byte & mask == value` for each byte of a `u64`.
#[derive(Clone, Copy, Debug)]
struct BytePattern {
    mask: u64,
    value: u64,
}

impl BytePattern {
    const fn new(mask: u8, value: u8) -> Self {
        Self {
            mask: splat(mask),
            value: splat(value & mask),
        }
    }

    const fn exact(byte: u8) -> Self {
        Self::new(0xFF, byte)
    }

    /// Matches only `x` and `y`, if they differ in at most one bit.
    fn either(x: u8, y: u8) -> Option<Self> {
        let diff = x ^ y;
        (diff & diff.wrapping_sub(1) == 0).then(|| Self::new(!diff, x))
    }

    /// Sets the high bit of the bytes of `word` that match, like [`zero_bytes`].
    #[inline(always)]
    const fn matches(self, word: u64) -> u64 {
        zero_bytes((word & self.mask) ^ self.value)
    }
}

/// Sets the high bit of the bytes of `word` that can start an overlong
/// encoding, given the byte after `word`, like [`zero_bytes`]: C0 and C1, F8
/// to FF, and E0 and F0 before a continuation byte too low for the shortest
/// encoding (80 to 9F after E0, 80 to 8F after F0).
#[inline(always)]
const fn overlong_starts(word: u64, next: u8) -> u64 {
    const C0_C1: BytePattern = BytePattern::new(0xFE, 0xC0);
    const F8_TO_FF: BytePattern = BytePattern::new(0xF8, 0xF8);
    let following = (word >> 8) | (next as u64) << 56;
    // Bit 4 tells E0 from F0, and adds bit 4 to the continuation byte mask.
    let e0_f0 = (word & splat(0xEF)) ^ splat(0xE0);
    let low = (following & (splat(0xE0) | (word & splat(0x10)))) ^ splat(0x80);
    C0_C1.matches(word) | F8_TO_FF.matches(word) | zero_bytes(e0_f0 | low)
}

/// The bytes where [`utf_slice2char`] can decode either of two code points:
/// NUL, which ends the text, overlong encodings, and the given patterns.
#[derive(Clone, Copy, Debug)]
struct CharStarts<const N: usize>([BytePattern; N]);

impl<const N: usize> CharStarts<N> {
    /// Sets the high bit of the bytes of `word` that can start a code point,
    /// given the byte after `word`, like [`zero_bytes`].
    #[inline(always)]
    fn candidates(&self, word: u64, next: u8) -> u64 {
        let mut found = zero_bytes(word);
        for pattern in self.0 {
            found |= pattern.matches(word);
        }
        if word & HIGH_BITS != 0 {
            found |= overlong_starts(word, next);
        }
        found
    }

    /// Returns the first index from `from` on where a code point can start
    /// and `accept` returns true, searching eight bytes at a time.
    #[inline(always)]
    fn position(
        &self,
        text: &[u8],
        from: usize,
        mut accept: impl FnMut(usize) -> bool,
    ) -> Option<usize> {
        let mut first_accepted = |base: usize, mut found: u64| {
            while found != 0 {
                let i = base + (found.trailing_zeros() / 8) as usize;
                if accept(i) {
                    return Some(i);
                }
                found &= found - 1;
            }
            None
        };
        let mut pos = from;
        while let Some((word, &[next, ..])) = text[pos..].split_first_chunk::<8>() {
            let found = self.candidates(u64::from_le_bytes(*word), next);
            if found != 0
                && let Some(i) = first_accepted(pos, found)
            {
                return Some(i);
            }
            pos += 8;
        }
        if pos == text.len() {
            return None;
        }
        // Search the last eight bytes, or the whole text padded with NULs,
        // ignoring the bytes before `pos` and the padding.
        let (base, word) = match text.last_chunk::<8>() {
            Some(last) => (text.len() - 8, *last),
            None => {
                let mut padded = [0; 8];
                padded[..text.len()].copy_from_slice(text);
                (0, padded)
            }
        };
        let lanes = (!0 << (8 * (pos - base))) & (!0 >> (8 * (8 - (text.len() - base))));
        first_accepted(base, self.candidates(u64::from_le_bytes(word), 0) & lanes)
    }
}

pub fn mb_copy_slice_char(src: &[u8], dst: &mut [u8]) -> usize {
    let l = utfc_slice2len(src).min(src.len());
    dst[..l].copy_from_slice(&src[..l]);
    l
}

pub fn utfc_ptr2len_len(bytes: &[u8], size: i32) -> i32 {
    if size < 1 || bytes.is_empty() {
        return 0;
    }
    let b0 = bytes[0];
    if b0 == 0 {
        return 0;
    }
    if b0 < 0x80 && (size == 1 || bytes.get(1).is_none_or(|&b1| b1 < 0x80)) {
        return 1;
    }
    let m = (size as usize).min(bytes.len());
    utfc_slice2len(&bytes[..m]) as i32
}

pub const fn utf_char2len(c: i32) -> i32 {
    if c < 0x80 {
        1
    } else if c < 0x800 {
        2
    } else if c < 0x10000 {
        3
    } else if c < 0x200000 {
        4
    } else if c < 0x4000000 {
        5
    } else {
        6
    }
}

pub fn utf_char2slice(c: i32, buf: &mut [u8]) -> usize {
    let u = c as u32;
    if c < 0x80 {
        buf[0] = c as u8;
        1
    } else if c < 0x800 {
        buf[0] = (0xc0 + (u >> 6)) as u8;
        buf[1] = (0x80 + (u & 0x3f)) as u8;
        2
    } else if c < 0x10000 {
        buf[0] = (0xe0 + (u >> 12)) as u8;
        buf[1] = (0x80 + ((u >> 6) & 0x3f)) as u8;
        buf[2] = (0x80 + (u & 0x3f)) as u8;
        3
    } else if c < 0x200000 {
        buf[0] = (0xf0 + (u >> 18)) as u8;
        buf[1] = (0x80 + ((u >> 12) & 0x3f)) as u8;
        buf[2] = (0x80 + ((u >> 6) & 0x3f)) as u8;
        buf[3] = (0x80 + (u & 0x3f)) as u8;
        4
    } else if c < 0x4000000 {
        buf[0] = (0xf8 + (u >> 24)) as u8;
        buf[1] = (0x80 + ((u >> 18) & 0x3f)) as u8;
        buf[2] = (0x80 + ((u >> 12) & 0x3f)) as u8;
        buf[3] = (0x80 + ((u >> 6) & 0x3f)) as u8;
        buf[4] = (0x80 + (u & 0x3f)) as u8;
        5
    } else {
        buf[0] = (0xfc + (u >> 30)) as u8;
        buf[1] = (0x80 + ((u >> 24) & 0x3f)) as u8;
        buf[2] = (0x80 + ((u >> 18) & 0x3f)) as u8;
        buf[3] = (0x80 + ((u >> 12) & 0x3f)) as u8;
        buf[4] = (0x80 + ((u >> 6) & 0x3f)) as u8;
        buf[5] = (0x80 + (u & 0x3f)) as u8;
        6
    }
}

pub fn utf_char2bytes(c: i32, buf: &mut [u8]) -> i32 {
    utf_char2slice(c, buf) as i32
}

pub fn utf_iscomposing_legacy(c: i32) -> bool {
    let prop = utf8proc_get_property(c);
    prop.category == UTF8PROC_CATEGORY_MN || prop.category == UTF8PROC_CATEGORY_ME
}

pub fn utf_isalnum(c: i32) -> bool {
    let prop = utf8proc_get_property(c);
    prop.category >= UTF8PROC_CATEGORY_LU && prop.category <= UTF8PROC_CATEGORY_NO
}

fn intable(table: &[Interval], c: i32) -> bool {
    if c < table[0].first {
        return false;
    }
    let mut bot = 0usize;
    let mut top = table.len();
    while top > bot {
        let mid = (bot + top) >> 1;
        if table[mid].last < c {
            bot = mid + 1;
        } else if table[mid].first > c {
            top = mid;
        } else {
            return true;
        }
    }
    false
}

pub fn utf_printable(c: i32) -> bool {
    if !(0x070f..=0xffff).contains(&c) {
        return true;
    }
    const NONPRINT: &[Interval] = &[
        Interval {
            first: 0x070f,
            last: 0x070f,
        },
        Interval {
            first: 0x180b,
            last: 0x180e,
        },
        Interval {
            first: 0x200b,
            last: 0x200f,
        },
        Interval {
            first: 0x202a,
            last: 0x202e,
        },
        Interval {
            first: 0x2060,
            last: 0x206f,
        },
        Interval {
            first: 0xd800,
            last: 0xdfff,
        },
        Interval {
            first: 0xfeff,
            last: 0xfeff,
        },
        Interval {
            first: 0xfff9,
            last: 0xfffb,
        },
        Interval {
            first: 0xfffe,
            last: 0xffff,
        },
    ];
    !intable(NONPRINT, c)
}

pub fn utf_class(c: i32) -> i32 {
    utf_class_tab(c, &curbuf().b_chartab.get())
}

pub fn utf_class_tab(c: i32, chartab: &[u64; 4]) -> i32 {
    const CLASSES: &[ClInterval] = &[
        ClInterval {
            first: 0x037e,
            last: 0x037e,
            cls: 1,
        },
        ClInterval {
            first: 0x0387,
            last: 0x0387,
            cls: 1,
        },
        ClInterval {
            first: 0x055a,
            last: 0x055f,
            cls: 1,
        },
        ClInterval {
            first: 0x0589,
            last: 0x0589,
            cls: 1,
        },
        ClInterval {
            first: 0x05be,
            last: 0x05be,
            cls: 1,
        },
        ClInterval {
            first: 0x05c0,
            last: 0x05c0,
            cls: 1,
        },
        ClInterval {
            first: 0x05c3,
            last: 0x05c3,
            cls: 1,
        },
        ClInterval {
            first: 0x05f3,
            last: 0x05f4,
            cls: 1,
        },
        ClInterval {
            first: 0x060c,
            last: 0x060c,
            cls: 1,
        },
        ClInterval {
            first: 0x061b,
            last: 0x061b,
            cls: 1,
        },
        ClInterval {
            first: 0x061f,
            last: 0x061f,
            cls: 1,
        },
        ClInterval {
            first: 0x066a,
            last: 0x066d,
            cls: 1,
        },
        ClInterval {
            first: 0x06d4,
            last: 0x06d4,
            cls: 1,
        },
        ClInterval {
            first: 0x0700,
            last: 0x070d,
            cls: 1,
        },
        ClInterval {
            first: 0x0964,
            last: 0x0965,
            cls: 1,
        },
        ClInterval {
            first: 0x0970,
            last: 0x0970,
            cls: 1,
        },
        ClInterval {
            first: 0x0df4,
            last: 0x0df4,
            cls: 1,
        },
        ClInterval {
            first: 0x0e4f,
            last: 0x0e4f,
            cls: 1,
        },
        ClInterval {
            first: 0x0e5a,
            last: 0x0e5b,
            cls: 1,
        },
        ClInterval {
            first: 0x0f04,
            last: 0x0f12,
            cls: 1,
        },
        ClInterval {
            first: 0x0f3a,
            last: 0x0f3d,
            cls: 1,
        },
        ClInterval {
            first: 0x0f85,
            last: 0x0f85,
            cls: 1,
        },
        ClInterval {
            first: 0x104a,
            last: 0x104f,
            cls: 1,
        },
        ClInterval {
            first: 0x10fb,
            last: 0x10fb,
            cls: 1,
        },
        ClInterval {
            first: 0x1361,
            last: 0x1368,
            cls: 1,
        },
        ClInterval {
            first: 0x166d,
            last: 0x166e,
            cls: 1,
        },
        ClInterval {
            first: 0x1680,
            last: 0x1680,
            cls: 0,
        },
        ClInterval {
            first: 0x169b,
            last: 0x169c,
            cls: 1,
        },
        ClInterval {
            first: 0x16eb,
            last: 0x16ed,
            cls: 1,
        },
        ClInterval {
            first: 0x1735,
            last: 0x1736,
            cls: 1,
        },
        ClInterval {
            first: 0x17d4,
            last: 0x17dc,
            cls: 1,
        },
        ClInterval {
            first: 0x1800,
            last: 0x180a,
            cls: 1,
        },
        ClInterval {
            first: 0x2000,
            last: 0x200b,
            cls: 0,
        },
        ClInterval {
            first: 0x200c,
            last: 0x2027,
            cls: 1,
        },
        ClInterval {
            first: 0x2028,
            last: 0x2029,
            cls: 0,
        },
        ClInterval {
            first: 0x202a,
            last: 0x202e,
            cls: 1,
        },
        ClInterval {
            first: 0x202f,
            last: 0x202f,
            cls: 0,
        },
        ClInterval {
            first: 0x2030,
            last: 0x205e,
            cls: 1,
        },
        ClInterval {
            first: 0x205f,
            last: 0x205f,
            cls: 0,
        },
        ClInterval {
            first: 0x2060,
            last: 0x206f,
            cls: 1,
        },
        ClInterval {
            first: 0x2070,
            last: 0x207f,
            cls: 0x2070,
        },
        ClInterval {
            first: 0x2080,
            last: 0x2094,
            cls: 0x2080,
        },
        ClInterval {
            first: 0x20a0,
            last: 0x27ff,
            cls: 1,
        },
        ClInterval {
            first: 0x2800,
            last: 0x28ff,
            cls: 0x2800,
        },
        ClInterval {
            first: 0x2900,
            last: 0x2998,
            cls: 1,
        },
        ClInterval {
            first: 0x29d8,
            last: 0x29db,
            cls: 1,
        },
        ClInterval {
            first: 0x29fc,
            last: 0x29fd,
            cls: 1,
        },
        ClInterval {
            first: 0x2e00,
            last: 0x2e7f,
            cls: 1,
        },
        ClInterval {
            first: 0x3000,
            last: 0x3000,
            cls: 0,
        },
        ClInterval {
            first: 0x3001,
            last: 0x3020,
            cls: 1,
        },
        ClInterval {
            first: 0x3030,
            last: 0x3030,
            cls: 1,
        },
        ClInterval {
            first: 0x303d,
            last: 0x303d,
            cls: 1,
        },
        ClInterval {
            first: 0x3040,
            last: 0x309f,
            cls: 0x3040,
        },
        ClInterval {
            first: 0x30a0,
            last: 0x30ff,
            cls: 0x30a0,
        },
        ClInterval {
            first: 0x3300,
            last: 0x9fff,
            cls: 0x4e00,
        },
        ClInterval {
            first: 0xac00,
            last: 0xd7a3,
            cls: 0xac00,
        },
        ClInterval {
            first: 0xf900,
            last: 0xfaff,
            cls: 0x4e00,
        },
        ClInterval {
            first: 0xfd3e,
            last: 0xfd3f,
            cls: 1,
        },
        ClInterval {
            first: 0xfe30,
            last: 0xfe6b,
            cls: 1,
        },
        ClInterval {
            first: 0xff00,
            last: 0xff0f,
            cls: 1,
        },
        ClInterval {
            first: 0xff1a,
            last: 0xff20,
            cls: 1,
        },
        ClInterval {
            first: 0xff3b,
            last: 0xff40,
            cls: 1,
        },
        ClInterval {
            first: 0xff5b,
            last: 0xff65,
            cls: 1,
        },
        ClInterval {
            first: 0x1d000,
            last: 0x1d24f,
            cls: 1,
        },
        ClInterval {
            first: 0x1d400,
            last: 0x1d7ff,
            cls: 1,
        },
        ClInterval {
            first: 0x1f000,
            last: 0x1f2ff,
            cls: 1,
        },
        ClInterval {
            first: 0x1f300,
            last: 0x1f9ff,
            cls: 1,
        },
        ClInterval {
            first: 0x20000,
            last: 0x2a6df,
            cls: 0x4e00,
        },
        ClInterval {
            first: 0x2a700,
            last: 0x2b73f,
            cls: 0x4e00,
        },
        ClInterval {
            first: 0x2b740,
            last: 0x2b81f,
            cls: 0x4e00,
        },
        ClInterval {
            first: 0x2f800,
            last: 0x2fa1f,
            cls: 0x4e00,
        },
    ];

    if c < 0x100 {
        if c == b' ' as i32 || c == b'\t' as i32 || c == 0 || c == 0xa0 {
            return 0;
        }
        if vim_iswordc_tab(c, chartab) {
            return 2;
        }
        return 1;
    }

    let prop = utf8proc_get_property(c);
    if prop_is_emojilike(prop) {
        return 3;
    }

    let cu = c as u32;
    let mut bot: isize = 0;
    let mut top: isize = (CLASSES.len() as isize) - 1;
    while top >= bot {
        let mid = ((bot + top) / 2) as usize;
        if CLASSES[mid].last < cu {
            bot = (mid as isize) + 1;
        } else if CLASSES[mid].first > cu {
            top = (mid as isize) - 1;
        } else {
            return CLASSES[mid].cls as i32;
        }
    }

    2
}

pub fn utf_ambiguous_width(bytes: &[u8]) -> bool {
    if bytes.len() < 2 || bytes[0] == 0 || bytes[1] == 0 {
        return false;
    }
    let c = utf_slice2char(bytes);
    let len = utf_slice2len(bytes);
    if c >= 0x80 {
        let prop = utf8proc_get_property(c);
        if prop.ambiguous_width() || prop_is_emojilike(prop) {
            return true;
        }
    }
    bytes.get(len..len + 3) == Some(&[0xef, 0xb8, 0x8f])
}

pub fn utf_fold(a: i32) -> i32 {
    if a < 0x80 {
        return if (0x41..=0x5a).contains(&a) {
            a + 32
        } else {
            a
        };
    }
    if a == 0xdf || a == 0x130 {
        return a;
    }
    let mut result: [i32; 1] = [0];
    let res = utf8proc_decompose_char(a, &mut result, UTF8PROC_CASEFOLD, None);
    if res == 1 { result[0] } else { a }
}

/// How 'casemap' changes the case of a character. A value captured on the main thread changes
/// case on a worker thread as the main thread does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaseMap {
    /// "internal": use the builtin case tables instead of the C library.
    internal: bool,
    /// "keepascii": change the case of ASCII characters with ASCII rules only.
    keepascii: bool,
}

impl CaseMap {
    /// The current value of 'casemap'.
    #[inline]
    pub fn current() -> Self {
        let flags = opt_vars().cmp_flags.get();
        Self {
            internal: (flags & K_OPT_CMP_FLAG_INTERNAL) != 0,
            keepascii: (flags & K_OPT_CMP_FLAG_KEEPASCII) != 0,
        }
    }

    pub fn to_upper(self, a: i32) -> i32 {
        if a < 128 && self.keepascii {
            toupper_asc(a)
        } else if !self.internal {
            os_towupper(a)
        } else if a < 128 {
            toupper_asc(a)
        } else {
            utf8proc_toupper(a)
        }
    }

    pub fn to_lower(self, a: i32) -> i32 {
        if a < 128 && self.keepascii {
            tolower_asc(a)
        } else if !self.internal {
            os_towlower(a)
        } else if a < 128 {
            tolower_asc(a)
        } else {
            utf8proc_tolower(a)
        }
    }

    pub fn is_lower(self, a: i32) -> bool {
        self.to_upper(a) != a
    }

    pub fn is_upper(self, a: i32) -> bool {
        self.to_lower(a) != a
    }
}

pub fn mb_toupper(a: i32) -> i32 {
    CaseMap::current().to_upper(a)
}

pub fn mb_islower(a: i32) -> bool {
    CaseMap::current().is_lower(a)
}

pub fn mb_tolower(a: i32) -> i32 {
    CaseMap::current().to_lower(a)
}

pub fn mb_isupper(a: i32) -> bool {
    CaseMap::current().is_upper(a)
}

#[cfg(unix)]
pub fn mb_isalpha(a: i32) -> bool {
    mb_islower(a) || mb_isupper(a)
}

pub fn utf_strnicmp_slice(mut b1: &[u8], mut b2: &[u8]) -> i32 {
    let mut c1: i32;
    let mut c2: i32;
    let mut buffer = [0u8; 6];

    loop {
        c1 = utf_safe_read_char_adv(&mut b1);
        c2 = utf_safe_read_char_adv(&mut b2);
        if c1 <= 0 || c2 <= 0 {
            break;
        }
        if c1 == c2 {
            continue;
        }
        let cdiff = utf_fold(c1) - utf_fold(c2);
        if cdiff != 0 {
            return cdiff;
        }
    }

    if c1 == 0 || c2 == 0 {
        if c1 == 0 && c2 == 0 {
            return 0;
        }
        return if c1 == 0 { -1 } else { 1 };
    }

    let (mut r1, mut r2) = if c1 != -1 && c2 == -1 {
        let n1 = utf_char2slice(utf_fold(c1), &mut buffer);
        (&buffer[..n1], b2)
    } else if c2 != -1 && c1 == -1 {
        let n2 = utf_char2slice(utf_fold(c2), &mut buffer);
        (b1, &buffer[..n2])
    } else {
        (b1, b2)
    };

    while let (Some(&x1), Some(&x2)) = (r1.first(), r2.first()) {
        if x1 == 0 || x2 == 0 {
            break;
        }
        let cdiff = i32::from(x1) - i32::from(x2);
        if cdiff != 0 {
            return cdiff;
        }
        r1 = &r1[1..];
        r2 = &r2[1..];
    }

    let r1_empty = r1.first().is_none_or(|&b| b == 0);
    let r2_empty = r2.first().is_none_or(|&b| b == 0);
    if r1_empty && r2_empty {
        return 0;
    }
    if r1_empty { -1 } else { 1 }
}

pub fn utf_strnicmp(s1: &[u8], s2: &[u8], n1: usize, n2: usize) -> i32 {
    let b1 = crate::memory::bytes_until_nul(&s1[..n1.min(s1.len())]);
    let b2 = crate::memory::bytes_until_nul(&s2[..n2.min(s2.len())]);
    utf_strnicmp_slice(b1, b2)
}

pub fn mb_utflen(bytes: &[u8], len: usize, codepoints: &mut usize, codeunits: &mut usize) {
    let target = len.min(bytes.len());
    let mut count = 0usize;
    let mut extra = 0usize;
    let mut i = 0usize;
    while i < target {
        let clen = utf_ptr2len_len(&bytes[i..target]);
        let c = if clen > 1 {
            utf_slice2char(&bytes[i..])
        } else {
            i32::from(bytes[i])
        };
        count += 1;
        if c > 0xFFFF {
            extra += 1;
        }
        i += clen;
    }
    *codepoints += count;
    *codeunits += count + extra;
}

pub fn mb_utf_index_to_bytes(bytes: &[u8], index: usize, use_utf16_units: bool) -> Option<usize> {
    if index == 0 {
        return Some(0);
    }
    let len = bytes.len();
    let mut count = 0usize;
    let mut i = 0usize;
    while i < len {
        let rest = &bytes[i..];
        let clen = utf_ptr2len_len(rest);
        let c = if clen > 1 {
            utf_slice2char(rest)
        } else {
            i32::from(rest[0])
        };
        count += 1;
        if use_utf16_units && c > 0xFFFF {
            count += 1;
        }
        if count >= index {
            return Some((i + clen).min(len));
        }
        i += clen;
    }
    None
}

pub fn mb_strnicmp(s1: &[u8], s2: &[u8], nn: usize) -> i32 {
    utf_strnicmp(s1, s2, nn, nn)
}

pub fn mb_stricmp(s1: &[u8], s2: &[u8]) -> i32 {
    utf_strnicmp_slice(
        crate::memory::bytes_until_nul(s1),
        crate::memory::bytes_until_nul(s2),
    )
}

pub fn show_utf8() {
    let line = crate::cursor::get_cursor_pos_slice();
    let len = utfc_slice2len(&line);
    if len == 0 {
        msg(c"NUL", 0);
        return;
    }

    let mut out = String::new();
    let mut clen = 0usize;
    for i in 0..len {
        if clen == 0 {
            if i > 0 {
                out.push_str("+ ");
            }
            clen = utf_slice2len(&line[i..]);
        }
        let b = line[i];
        let byte_val: u8 = if b == NL as u8 { 0 } else { b };
        use std::fmt::Write as _;
        let _ = write!(out, "{byte_val:02x} ");
        clen -= 1;
        if out.len() > IOSIZE - 20 {
            break;
        }
    }

    let copy_len = out.len().min(IOSIZE - 1);
    let msg_cstr = crate::memory::bytes_to_cstring(&out.as_bytes()[..copy_len]);
    msg(msg_cstr.as_c_str(), 0);
}

#[inline]
const fn always_break(bc: u32) -> bool {
    bc == UTF8PROC_BOUNDCLASS_CONTROL
}

#[inline]
const fn always_break_two(bc1: u32, bc2: u32, icb1: u32, icb2: u32) -> bool {
    // GB9c may join a consonant after a linker and intervening Extend characters.
    let indic_context = icb2 == UTF8PROC_INDIC_CONJUNCT_BREAK_CONSONANT
        && (icb1 == UTF8PROC_INDIC_CONJUNCT_BREAK_LINKER
            || icb1 == UTF8PROC_INDIC_CONJUNCT_BREAK_EXTEND);
    (bc1 != UTF8PROC_BOUNDCLASS_PREPEND && bc2 == UTF8PROC_BOUNDCLASS_OTHER && !indic_context)
        || (bc1 >= UTF8PROC_BOUNDCLASS_CR && bc1 <= UTF8PROC_BOUNDCLASS_CONTROL)
        || (bc2 == UTF8PROC_BOUNDCLASS_EXTENDED_PICTOGRAPHIC
            && (bc1 == UTF8PROC_BOUNDCLASS_OTHER
                || bc1 == UTF8PROC_BOUNDCLASS_EXTENDED_PICTOGRAPHIC))
}

pub fn utf_head_off_slice(bytes: &[u8], idx: usize) -> i32 {
    if bytes.get(idx).is_none_or(|&b| b < 0x80) {
        return 0;
    }

    let mut start = idx;
    while start > 0 && (bytes[start] & 0xc0) == 0x80 && idx - start < 6 {
        start -= 1;
    }

    let last_len = usize::from(UTF8LEN_TAB[bytes[start] as usize]);
    let Some(last_chunk) = bytes.get(start..start + last_len) else {
        return 0;
    };
    let mut cur_code = utf_slice2_char_info_impl(last_chunk);
    if cur_code < 0 || idx - start >= last_len {
        return 0;
    }
    let safe_end = start + last_len;

    let mut cur_prop = utf8proc_get_property(cur_code);
    if always_break(cur_prop.boundclass()) || start == 0 {
        return (idx - start) as i32;
    }

    let mut cur_pos = start;
    let p_start = start;

    loop {
        if bytes[start - 1] == 0 {
            break;
        }
        start -= 1;
        if bytes[start] < 0x80 {
            break;
        }

        while start > 0 && (bytes[start] & 0xc0) == 0x80 && cur_pos - start < 6 {
            start -= 1;
        }

        let prev_len = usize::from(UTF8LEN_TAB[bytes[start] as usize]);
        let prev_code = bytes
            .get(start..start + prev_len)
            .map_or(-1, utf_slice2_char_info_impl);
        if prev_code < 0 || prev_len < cur_pos - start {
            start = cur_pos;
            break;
        }

        let prev_prop = utf8proc_get_property(prev_code);
        if always_break_two(
            prev_prop.boundclass(),
            cur_prop.boundclass(),
            prev_prop.indic_conjunct_break(),
            cur_prop.indic_conjunct_break(),
        ) && !arabic_combine(prev_code, cur_code)
        {
            start = cur_pos;
            break;
        } else if start == 0 {
            break;
        }
        cur_pos = start;
        cur_prop = prev_prop;
        cur_code = prev_code;
    }

    if start == p_start && last_len > idx - start {
        return (idx - start) as i32;
    }

    let mut q = start;
    while q < idx {
        let len = utfc_slice2len(&bytes[q..safe_end]);
        if q + len > idx {
            return (idx - q) as i32;
        }
        q += len;
    }

    0
}

pub fn utf_head_off(base: &[u8], idx: usize) -> i32 {
    utf_head_off_slice(base, idx)
}

/// Rounds a candidate byte offset up to a character boundary in this subject.
pub(crate) fn ceil_cluster_boundary(text: &[u8], at: usize) -> usize {
    let (prefix, rest) = text.split_at(at);
    if prefix.is_empty() || rest.first().is_none_or(u8::is_ascii) {
        return at;
    }

    // An ASCII byte is a known head. Probe only a cache line for one:
    // on long non-ASCII lines, seek by grapheme context, not line length.
    let from = at.saturating_sub(64);
    let mut pos = match prefix[from..].iter().rposition(u8::is_ascii) {
        Some(i) => from + i,
        None if from == 0 => 0,
        None => at - utf_head_off_slice(text, at) as usize,
    };
    while pos < at {
        pos += utfc_slice2len(&text[pos..]).max(1);
    }
    pos
}

pub fn utf_cluster_info_impl<'a>(base: StrCharInfo<'a>, max_len: &mut i32) -> ClusterInfo<'a> {
    let (mut cells, first_compose, mut prev_bc, mut prev_icb) = if base.chr.value < 0 {
        (4, false, UTF8PROC_BOUNDCLASS_OTHER, 0)
    } else if base.chr.value < 0x80 {
        (
            ascii2cells(base.chr.value),
            false,
            if (0x20..0x7f).contains(&base.chr.value) {
                UTF8PROC_BOUNDCLASS_OTHER
            } else {
                utf8proc_get_property(base.chr.value).boundclass()
            },
            0,
        )
    } else {
        let prop = utf8proc_get_property(base.chr.value);
        let bc = prop.boundclass();
        let fc = matches!(
            bc,
            crate::utf8proc::UTF8PROC_BOUNDCLASS_EXTEND
                | crate::utf8proc::UTF8PROC_BOUNDCLASS_ZWJ
                | UTF8PROC_BOUNDCLASS_SPACINGMARK
        );
        (
            utf_char2cells_with_prop(base.chr.value, prop),
            fc,
            bc,
            prop.indic_conjunct_break(),
        )
    };
    let mut prev_code = base.chr.value;
    let adv = (base.chr.len.max(0) as usize).min(base.ptr.len());
    let mut next = &base.ptr[adv..];
    let mut state: GraphemeState = GRAPHEME_STATE_INIT;
    assert!(*max_len > 0);
    let mut cluster_len = base.chr.len;

    loop {
        if *max_len <= 0 {
            return ClusterInfo {
                next: StrCharInfo {
                    ptr: next,
                    chr: CharInfo { value: -1, len: 1 },
                },
                cells,
                first_compose,
            };
        }
        let b0 = next.first().copied().unwrap_or(0);
        if b0 < 0x80 {
            return ClusterInfo {
                next: StrCharInfo {
                    ptr: next,
                    chr: CharInfo {
                        value: i32::from(b0),
                        len: 1,
                    },
                },
                cells,
                first_compose,
            };
        }

        let next_len = UTF8LEN_TAB[b0 as usize];
        if i32::from(next_len) > *max_len {
            return ClusterInfo {
                next: StrCharInfo {
                    ptr: next,
                    chr: CharInfo { value: -1, len: 1 },
                },
                cells,
                first_compose,
            };
        }

        let next_code = match next.get(..usize::from(next_len)) {
            Some(s) => utf_slice2_char_info_impl(s),
            None => -1,
        };
        if next_code < 0 {
            return ClusterInfo {
                next: StrCharInfo {
                    ptr: next,
                    chr: CharInfo { value: -1, len: 1 },
                },
                cells,
                first_compose,
            };
        }
        let next_prop = utf8proc_get_property(next_code);
        let next_bc = next_prop.boundclass();
        let next_icb = next_prop.indic_conjunct_break();
        let composing = !crate::utf8proc::grapheme_break_extended(
            prev_bc,
            next_bc,
            prev_icb,
            next_icb,
            Some(&mut state),
        ) || arabic_combine(prev_code, next_code);
        if !composing {
            return ClusterInfo {
                next: StrCharInfo {
                    ptr: next,
                    chr: CharInfo {
                        value: next_code,
                        len: i32::from(next_len),
                    },
                },
                cells,
                first_compose,
            };
        }

        if cluster_len == base.chr.len
            && next_code == 0xFE0F
            && cells == 1
            && prop_is_emojilike(utf8proc_get_property(base.chr.value))
            && opt_vars().p_emoji.get()
        {
            cells = 2;
        }

        cluster_len += i32::from(next_len);
        if cells == 1
            && (next_bc == UTF8PROC_BOUNDCLASS_SPACINGMARK || (next_code & !1) == 0xFF9E)
            && base.chr.len != 1
            && (cluster_len as usize) < MAX_SCHAR_SIZE - 1 - usize::from(first_compose)
        {
            cells = 2;
        }

        prev_code = next_code;
        prev_bc = next_bc;
        prev_icb = next_icb;
        next = &next[usize::from(next_len).min(next.len())..];
        *max_len -= i32::from(next_len);
    }
}

pub fn utf_eat_space(cc: i32) -> bool {
    (0x2000..=0x206F).contains(&cc)
        || (0x2e00..=0x2e7f).contains(&cc)
        || (0x3000..=0x303f).contains(&cc)
        || (0xff01..=0xff0f).contains(&cc)
        || (0xff1a..=0xff20).contains(&cc)
        || (0xff3b..=0xff40).contains(&cc)
        || (0xff5b..=0xff65).contains(&cc)
}

pub fn utf_allow_break_before(cc: i32) -> bool {
    const BOL_PROHIBITION_PUNCT: &[i32] = &[
        b'!' as i32,
        b'%' as i32,
        b')' as i32,
        b',' as i32,
        b':' as i32,
        b';' as i32,
        b'>' as i32,
        b'?' as i32,
        b']' as i32,
        b'}' as i32,
        0x2019,
        0x201d,
        0x2020,
        0x2021,
        0x2026,
        0x2030,
        0x2031,
        0x203c,
        0x2047,
        0x2048,
        0x2049,
        0x2103,
        0x2109,
        0x3001,
        0x3002,
        0x3009,
        0x300b,
        0x300d,
        0x300f,
        0x3011,
        0x3015,
        0x3017,
        0x3019,
        0x301b,
        0xff01,
        0xff09,
        0xff0c,
        0xff0e,
        0xff1a,
        0xff1b,
        0xff1f,
        0xff3d,
        0xff5d,
    ];
    BOL_PROHIBITION_PUNCT.binary_search(&cc).is_err()
}

pub fn utf_allow_break_after(cc: i32) -> bool {
    const EOL_PROHIBITION_PUNCT: &[i32] = &[
        b'(' as i32,
        b'<' as i32,
        b'[' as i32,
        b'`' as i32,
        b'{' as i32,
        0x2018,
        0x201c,
        0x3008,
        0x300a,
        0x300c,
        0x300e,
        0x3010,
        0x3014,
        0x3016,
        0x3018,
        0x301a,
        0xff08,
        0xff3b,
        0xff5b,
    ];
    EOL_PROHIBITION_PUNCT.binary_search(&cc).is_err()
}

pub fn utf_allow_break(cc: i32, ncc: i32) -> bool {
    if cc == ncc && (cc == 0x2014 || cc == 0x2026) {
        return false;
    }
    utf_allow_break_after(cc) && utf_allow_break_before(ncc)
}

pub fn mb_copy_char(fp: &mut &[u8], out: &mut Vec<u8>) {
    let l = utfc_slice2len(fp).min(fp.len());
    out.extend_from_slice(&fp[..l]);
    *fp = &fp[l..];
}

pub fn mb_off_next(base: &[u8], idx: usize) -> i32 {
    let head_off = utf_head_off_slice(base, idx);
    if head_off == 0 {
        return 0;
    }
    let start = idx - (head_off as usize);
    (utfc_slice2len(&base[start..]) as i32) - head_off
}

pub fn utf_cp_bounds(bytes: &[u8], idx: usize) -> CharBoundsOff {
    if bytes.get(idx).is_none_or(|&b| b < 0x80) {
        return CharBoundsOff {
            begin_off: 0,
            end_off: 1,
        };
    }

    let max_back = idx.min((MB_MAXCHAR - 1) as usize);
    let mut back = 0usize;
    while utf_is_trail_byte(bytes[idx - back]) {
        if back == max_back {
            return CharBoundsOff {
                begin_off: 0,
                end_off: 1,
            };
        }
        back += 1;
    }

    let lead_idx = idx - back;
    let cp_len = usize::from(UTF8LEN_TAB[bytes[lead_idx] as usize]);
    if cp_len <= back || lead_idx + cp_len > bytes.len() {
        return CharBoundsOff {
            begin_off: 0,
            end_off: 1,
        };
    }

    if !bytes[idx + 1..lead_idx + cp_len]
        .iter()
        .copied()
        .all(utf_is_trail_byte)
    {
        return CharBoundsOff {
            begin_off: 0,
            end_off: 1,
        };
    }

    CharBoundsOff {
        begin_off: back as i8,
        end_off: (cp_len - back) as i8,
    }
}

pub fn utf_find_illegal() {
    let pos: CursorPos = curwin().w_cursor.get();
    let mut vimconv = Vimconv {
        vc_type: CONV_NONE,
        vc_factor: 1,
        vc_fd: None,
        vc_fail: false,
    };
    let mut tofree: Option<Vec<u8>> = None;

    if (enc_canon_props(&curbuf().b_p_fenc.as_bytes()) & ENC_8BIT) != 0 {
        convert_setup(
            &mut vimconv,
            Some(&opt_vars().p_enc.as_bytes()),
            Some(&curbuf().b_p_fenc.as_bytes()),
        );
    }

    curwin().w_cursor.set_coladd(0);
    'search: loop {
        let cursor_slice = crate::cursor::get_cursor_pos_slice();
        let search_bytes: &[u8] = if vimconv.vc_type != CONV_NONE {
            tofree = string_convert(&vimconv, get_cursor_pos_ptr().to_bytes(), None);
            let Some(ref tf) = tofree else {
                break;
            };
            let nul_pos = tf.iter().position(|&b| b == 0).unwrap_or(tf.len());
            &tf[..nul_pos]
        } else {
            &cursor_slice
        };

        let mut idx = 0usize;
        while idx < search_bytes.len() && search_bytes[idx] != 0 {
            let rest = &search_bytes[idx..];
            let len = utf_slice2len(rest);
            if rest[0] >= 0x80 && (len == 1 || utf_char2len(utf_slice2char(rest)) as usize != len) {
                if vimconv.vc_type == CONV_NONE {
                    curwin().w_cursor.add_col(idx as Colnr);
                } else {
                    let mut rem = idx as i32;
                    let mut cur_idx = 0usize;
                    while cur_idx < cursor_slice.len() && cursor_slice[cur_idx] != 0 && rem > 0 {
                        rem -= 1;
                        let l = utf_slice2len(&cursor_slice[cur_idx..]);
                        curwin().w_cursor.add_col(l as Colnr);
                        cur_idx += l;
                    }
                }
                curwin().w_set_curswant.set(true);
                break 'search;
            }
            idx += len;
        }
        if curwin().w_cursor.get().lnum == curbuf().b_ml.ml_line_count.get() {
            curwin().w_cursor.set(pos);
            beep_flush();
            break;
        }
        curwin().w_cursor.add_lnum(1);
        curwin().w_cursor.set_col(0);
    }

    if vimconv.vc_type != CONV_NONE && tofree.is_none() {
        curwin().w_cursor.set(pos);
        beep_flush();
    }
}

pub fn utf_valid_string(bytes: &[u8]) -> bool {
    let mut i = 0usize;
    while i < bytes.len() {
        let l = usize::from(UTF8LEN_TAB_ZERO[bytes[i] as usize]);
        if l == 0 || i + l > bytes.len() {
            return false;
        }
        if !bytes[i + 1..i + l].iter().all(|&b| (b & 0xc0) == 0x80) {
            return false;
        }
        i += l;
    }
    true
}

pub fn mb_adjust_cursor() {
    curwin()
        .w_cursor
        .update_mut(|c| mark_mb_adjustpos(&curbuf(), c));
}

pub fn mb_check_adjust_col(win: &WinInfoInfo) {
    let oldcol = win.w_cursor.get().col;

    if oldcol != 0 {
        let line = crate::memline::ml_get_buf_slice(&win.buf(), win.w_cursor.get().lnum);
        let len = line.len() as Colnr;

        if len == 0 || oldcol < 0 {
            win.w_cursor.set_col(0);
        } else {
            if oldcol > len {
                win.w_cursor.set_col(len - 1);
            }
            win.w_cursor
                .sub_col(utf_head_off_slice(&line, win.w_cursor.get().col as usize) as Colnr);
        }

        let cur_col = win.w_cursor.get().col as usize;
        if win.w_cursor.get().coladd == 1
            && let Some(rem) = line.get(cur_col..)
            && !rem.is_empty()
            && rem[0] != TAB
            && vim_isprintc(utf_slice2char(rem))
            && slice2cells(rem) > 1
        {
            win.w_cursor.set_coladd(0);
        }
    }
}

pub fn mb_charlen(mut rem: &[u8]) -> i32 {
    let mut count = 0;
    while !rem.is_empty() {
        let l = utfc_slice2len(rem).max(1);
        rem = &rem[l..];
        count += 1;
    }
    count
}

pub fn mb_unescape(s: &mut &[u8]) -> Option<crate::strings::InlineCStr<6>> {
    let bytes = *s;
    let &b0 = bytes.first()?;
    if b0 < 0x80 || (b0 == K_SPECIAL && bytes.get(1) != Some(&KS_SPECIAL)) {
        return None;
    }
    let mut buf = crate::strings::InlineCStr::<6>::new();
    let mut buf_idx = 0usize;
    let mut str_idx = 0usize;

    while str_idx < bytes.len() && bytes[str_idx] != 0 && buf_idx < 4 {
        if bytes[str_idx] == K_SPECIAL
            && bytes.get(str_idx + 1) == Some(&KS_SPECIAL)
            && bytes.get(str_idx + 2) == Some(&KE_FILLER)
        {
            buf.0[buf_idx] = K_SPECIAL;
            buf_idx += 1;
            str_idx += 2;
        } else if bytes[str_idx] == K_SPECIAL {
            break;
        } else {
            buf.0[buf_idx] = bytes[str_idx];
            buf_idx += 1;
        }
        buf.0[buf_idx] = 0;

        if utf_slice2len(&buf.0[..buf_idx]) > 1 {
            *s = &bytes[str_idx + 1..];
            return Some(buf);
        }

        if buf.0[0] < 128 {
            break;
        }
        str_idx += 1;
    }
    None
}

pub fn enc_skip(p: &[u8]) -> &[u8] {
    let bytes = crate::memory::bytes_until_nul(p);
    bytes
        .strip_prefix(b"2byte-")
        .or_else(|| bytes.strip_prefix(b"8bit-"))
        .unwrap_or(bytes)
}

fn enc_alias_search(bytes: &[u8]) -> Option<usize> {
    for entry in ENC_ALIAS_TABLE {
        if bytes == entry.name.to_bytes() {
            return Some(entry.canon);
        }
    }
    None
}

/// Find the canonical name for encoding `enc`.
///
/// Unknown names are returned lower-cased with `_` replaced by `-`, keeping
/// any "8bit-" or "2byte-" prefix.
pub fn enc_canonize(enc: &[u8]) -> std::ffi::CString {
    let enc_bytes = crate::memory::bytes_until_nul(enc);
    if enc_bytes == b"default" {
        return exc_state().fenc_default.get().clone().unwrap_or_default();
    }

    let lowered: Vec<u8> = enc_bytes
        .iter()
        .map(|&b| {
            if b == b'_' {
                b'-'
            } else {
                tolower_asc(i32::from(b)) as u8
            }
        })
        .collect();
    let (prefix, name) = lowered.split_at(lowered.len() - enc_skip(&lowered).len());

    let mut name = name.to_vec();
    if name.starts_with(b"microsoft-cp") {
        name.drain(..10);
    }

    if name.starts_with(b"iso8859") {
        name.insert(3, b'-');
    }

    if name.starts_with(b"iso-8859") && name.get(8).is_some_and(u8::is_ascii_digit) {
        name.insert(8, b'-');
    }

    if name.starts_with(b"latin-") {
        name.remove(5);
    }

    if enc_canon_search(&name).is_some() {
        return crate::memory::vec_to_cstring(name);
    }
    if let Some(i) = enc_alias_search(&name) {
        return ENC_CANON_TABLE[i].name.to_owned();
    }
    crate::memory::vec_to_cstring([prefix, &name].concat())
}

pub fn enc_locale() -> Option<std::ffi::CString> {
    let mut env_buf = [0u8; 64];
    let s = os_locale_codeset(&mut env_buf)?;

    let mut buf = [0u8; 50];
    let mut s_full = s.to_bytes();
    if let Some(dot_idx) = s_full.iter().position(|&b| b == b'.') {
        let p_bytes = &s_full[dot_idx..];
        if dot_idx > 2
            && p_bytes.len() >= 4
            && p_bytes[1..4].eq_ignore_ascii_case(b"EUC")
            && !p_bytes.get(4).is_some_and(u8::is_ascii_alphanumeric)
            && p_bytes.get(4) != Some(&b'-')
            && s_full[dot_idx - 3] == b'_'
        {
            buf[..4].copy_from_slice(b"euc-");
            let c2 = s_full[dot_idx - 2];
            let c1 = s_full[dot_idx - 1];
            buf[4] = if c2.is_ascii_alphanumeric() {
                tolower_asc(i32::from(c2)) as u8
            } else {
                0
            };
            buf[5] = if c1.is_ascii_alphanumeric() {
                tolower_asc(i32::from(c1)) as u8
            } else {
                0
            };
            buf[6] = 0;
            return Some(enc_canonize(&buf));
        }
        s_full = &s_full[dot_idx + 1..];
    }

    let s_bytes = &s_full[..(buf.len() - 1).min(s_full.len())];
    let mut i = 0usize;
    while i < s_bytes.len() {
        let ch = s_bytes[i];
        if ch == b'_' || ch == b'-' {
            buf[i] = b'-';
        } else if ch.is_ascii_alphanumeric() {
            buf[i] = tolower_asc(i32::from(ch)) as u8;
        } else {
            break;
        }
        i += 1;
    }
    buf[i] = 0;

    Some(enc_canonize(&buf[..i]))
}

pub fn my_iconv_open(to: &[u8], from: &[u8]) -> Option<usize> {
    const ICONV_TESTLEN: usize = 400;
    if mbyte_st(|st| st.iconv_working.get()) == WorkingStatus::KBroken {
        return None;
    }
    let mut to_buf = [0u8; 64];
    let mut from_buf = [0u8; 64];
    crate::memory::copy_bytes_to_c_buf(&mut to_buf, enc_skip(to));
    crate::memory::copy_bytes_to_c_buf(&mut from_buf, enc_skip(from));
    let fd = call_iconv_open(
        crate::memory::bytes_as_cstr(&to_buf),
        crate::memory::bytes_as_cstr(&from_buf),
    );
    if fd != -1 && mbyte_st(|st| st.iconv_working.get()) == WorkingStatus::KUnknown {
        let mut tobuf = [0u8; ICONV_TESTLEN];
        let mut to_rem: &mut [u8] = &mut tobuf;
        call_iconv(fd, None, &mut to_rem);
        mbyte_st(|st| st.iconv_working.set(WorkingStatus::Working));
    }
    (fd != -1).then_some(fd as usize)
}

pub(crate) struct FileIconv(isize);

#[derive(PartialEq, Eq)]
pub(crate) enum IconvError {
    Incomplete,
    OutputFull,
    Failed,
}

impl FileIconv {
    pub(crate) fn open(to: &[u8], from: &[u8]) -> Option<Self> {
        my_iconv_open(to, from).map(|fd| Self(fd as isize))
    }

    pub(crate) fn convert(
        &mut self,
        from: &mut &[u8],
        to: &mut &mut [u8],
    ) -> Result<(), IconvError> {
        iconv_status(call_iconv(self.0, Some(from), to))
    }

    /// Emit the pending characters or shift sequence and return to the initial state.
    pub(crate) fn finish(&mut self, buf: &mut Vec<u8>, start: usize) -> Result<usize, IconvError> {
        finish_iconv(self.0, buf, start)
    }
}

fn iconv_status(result: usize) -> Result<(), IconvError> {
    if result != usize::MAX {
        return Ok(());
    }
    Err(match os_errno() {
        ICONV_EINVAL => IconvError::Incomplete,
        ICONV_E2BIG => IconvError::OutputFull,
        _ => IconvError::Failed,
    })
}

fn finish_iconv(fd: isize, buf: &mut Vec<u8>, start: usize) -> Result<usize, IconvError> {
    let mut pos = start;
    loop {
        let len = buf.len();
        let mut out = &mut buf[pos..];
        let status = iconv_status(call_iconv(fd, None, &mut out));
        pos = len - out.len();
        match status {
            Ok(()) => return Ok(pos - start),
            Err(IconvError::OutputFull) => buf.resize(len + (len - start).max(16), 0),
            Err(e) => return Err(e),
        }
    }
}

impl Drop for FileIconv {
    fn drop(&mut self) {
        call_iconv_close(self.0);
    }
}

/// Consume the rejected character and return whether the next conversion
/// needs a larger buffer to retain its two reserved bytes.
fn replace_iconv_input(src: &mut &[u8], dst: &mut [u8], done: &mut usize) -> bool {
    let marks = if utf_ptr2cells(*src) > 1 { 2 } else { 1 };
    dst[*done..*done + marks].fill(b'?');
    *done += marks;
    // The string-length helper treats a NUL as a terminator. Here the
    // input is counted, and a rejected NUL is one byte.
    let n = (utfc_ptr2len_len(src, src.len() as i32) as usize).max(1);
    *src = &src[n.min(src.len())..];
    dst.len() - *done < 2
}

fn iconv_string(
    vcp: &Vimconv,
    src: &[u8],
    mut unconvlenp: Option<&mut usize>,
    mut resultlenp: Option<&mut usize>,
) -> Option<Vec<u8>> {
    let mut len = 0usize;
    let mut done = 0usize;
    let mut result_vec: Vec<u8> = Vec::new();
    let fd = vcp.vc_fd? as isize;

    let mut from_rem = src;
    let mut grow = true;
    loop {
        if grow {
            len = len + from_rem.len() * 2 + 40;
            result_vec.resize(len, 0);
        }

        // Keep two bytes for the NUL or for the marks that replace a
        // character.
        let avail = len - done - 2;
        let mut to_rem: &mut [u8] = &mut result_vec[done..done + avail];
        let ok = call_iconv(fd, Some(&mut from_rem), &mut to_rem) != usize::MAX;
        let written = avail - to_rem.len();
        done += written;
        if ok {
            result_vec[done] = 0;
            break;
        }

        let err = os_errno();
        if !vcp.vc_fail && unconvlenp.is_some() && err == ICONV_EINVAL {
            result_vec[done] = 0;
            *unconvlenp.as_deref_mut().unwrap() = from_rem.len();
            break;
        } else if !vcp.vc_fail && (err == ICONV_EILSEQ || err == ICONV_EINVAL) {
            grow = replace_iconv_input(&mut from_rem, &mut result_vec, &mut done);
        } else if err == ICONV_E2BIG {
            grow = true;
        } else {
            return None;
        }
    }

    result_vec.truncate(done);
    result_vec.push(0);
    if let Some(ref mut p) = resultlenp {
        **p = done;
    }
    Some(result_vec)
}

pub fn f_iconv(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    rettv.value = crate::eval::typval::TvValue::NULL_STRING;

    let str_ = tv_get_string(&argvars[0]);
    let mut buf1 = [0u8; NUMBUFLEN];
    let from = enc_canonize(enc_skip(
        tv_get_string_buf(&argvars[1], &mut buf1).to_bytes(),
    ));
    let mut buf2 = [0u8; NUMBUFLEN];
    let to = enc_canonize(enc_skip(
        tv_get_string_buf(&argvars[2], &mut buf2).to_bytes(),
    ));
    let mut vimconv = Vimconv {
        vc_type: CONV_NONE,
        vc_factor: 1,
        vc_fd: None,
        vc_fail: false,
    };
    convert_setup(&mut vimconv, Some(from.as_bytes()), Some(to.as_bytes()));

    if vimconv.vc_type == CONV_NONE {
        crate::eval::typval::tv_set_string(rettv, Some(&str_));
    } else if let Some(bytes) = vimconv.convert_complete(str_.to_bytes()) {
        crate::eval::typval::tv_set_bytes(rettv, crate::memory::bytes_until_nul(&bytes));
    }
}

pub fn convert_setup(vcp: &mut Vimconv, from: Option<&[u8]>, to: Option<&[u8]>) -> bool {
    convert_setup_ext(vcp, from, true, to, true)
}

pub fn convert_setup_ext(
    vcp: &mut Vimconv,
    from_opt: Option<&[u8]>,
    from_unicode_is_utf8: bool,
    to_opt: Option<&[u8]>,
    to_unicode_is_utf8: bool,
) -> bool {
    *vcp = Vimconv {
        vc_type: CONV_NONE,
        vc_factor: 1,
        vc_fd: None,
        vc_fail: false,
    };

    let Some(from) = from_opt.map(crate::memory::bytes_until_nul) else {
        return true;
    };
    let Some(to) = to_opt.map(crate::memory::bytes_until_nul) else {
        return true;
    };
    if from.is_empty() || to.is_empty() || from == to {
        return true;
    }

    let from_prop = enc_canon_props(from);
    let to_prop = enc_canon_props(to);
    let from_is_utf8 = if from_unicode_is_utf8 {
        (from_prop & ENC_UNICODE) != 0
    } else {
        from_prop == ENC_UNICODE
    };
    let to_is_utf8 = if to_unicode_is_utf8 {
        (to_prop & ENC_UNICODE) != 0
    } else {
        to_prop == ENC_UNICODE
    };

    if (from_prop & ENC_LATIN1) != 0 && to_is_utf8 {
        vcp.vc_type = CONV_TO_UTF8;
        vcp.vc_factor = 2;
    } else if (from_prop & ENC_LATIN9) != 0 && to_is_utf8 {
        vcp.vc_type = CONV_9_TO_UTF8;
        vcp.vc_factor = 3;
    } else if from_is_utf8 && (to_prop & ENC_LATIN1) != 0 {
        vcp.vc_type = CONV_TO_LATIN1;
    } else if from_is_utf8 && (to_prop & ENC_LATIN9) != 0 {
        vcp.vc_type = CONV_TO_LATIN9;
    } else {
        let to_arg: &[u8] = if to_is_utf8 { b"utf-8" } else { to };
        let from_arg: &[u8] = if from_is_utf8 { b"utf-8" } else { from };
        vcp.vc_fd = my_iconv_open(to_arg, from_arg);
        if vcp.vc_fd.is_some() {
            vcp.vc_type = CONV_ICONV;
            vcp.vc_factor = 4;
        }
    }

    vcp.vc_type != CONV_NONE
}

pub fn string_convert_slice(vcp: &Vimconv, bytes: &[u8], lenp: &mut usize) -> Option<Vec<u8>> {
    *lenp = bytes.len();
    string_convert(vcp, bytes, Some(lenp))
}

pub fn string_convert(vcp: &Vimconv, src: &[u8], lenp: Option<&mut usize>) -> Option<Vec<u8>> {
    string_convert_ext(vcp, src, lenp, None)
}

pub fn string_convert_ext(
    vcp: &Vimconv,
    src_in: &[u8],
    mut lenp: Option<&mut usize>,
    mut unconvlenp: Option<&mut usize>,
) -> Option<Vec<u8>> {
    let len = if lenp.is_none() {
        crate::memory::bytes_until_nul(src_in).len()
    } else {
        (*lenp.as_deref_mut().unwrap()).min(src_in.len())
    };
    if len == 0 {
        return Some(vec![0]);
    }
    let src = &src_in[..len];

    match vcp.vc_type {
        CONV_TO_UTF8 => {
            let mut out: Vec<u8> = Vec::with_capacity(len * 2 + 1);
            for &c in src {
                if c < 0x80 {
                    out.push(c);
                } else {
                    out.push(0xc0 + (c >> 6));
                    out.push(0x80 + (c & 0x3f));
                }
            }
            if let Some(ref mut p) = lenp {
                **p = out.len();
            }
            out.push(0);
            Some(out)
        }
        CONV_9_TO_UTF8 => {
            let mut out: Vec<u8> = Vec::with_capacity(len * 3 + 1);
            let mut ch_buf = [0u8; MB_MAXCHAR as usize];
            for &b in src {
                let c = match b {
                    0xa4 => 0x20ac,
                    0xa6 => 0x0160,
                    0xa8 => 0x0161,
                    0xb4 => 0x017d,
                    0xb8 => 0x017e,
                    0xbc => 0x0152,
                    0xbd => 0x0153,
                    0xbe => 0x0178,
                    b => i32::from(b),
                };
                let n = utf_char2slice(c, &mut ch_buf);
                out.extend_from_slice(&ch_buf[..n]);
            }
            if let Some(ref mut p) = lenp {
                **p = out.len();
            }
            out.push(0);
            Some(out)
        }
        CONV_TO_LATIN1 | CONV_TO_LATIN9 => {
            let mut out: Vec<u8> = Vec::with_capacity(len + 1);
            let mut i = 0usize;
            while i < len {
                let rest = &src[i..];
                let l = utf_ptr2len_len(rest) as i32;
                if l == 0 {
                    out.push(0);
                } else if l == 1 {
                    let b = rest[0];
                    let l_w = usize::from(UTF8LEN_TAB_ZERO[b as usize]);
                    if l_w == 0 {
                        return None;
                    }
                    if let Some(ref mut ulen) = unconvlenp
                        && l_w > len - i
                    {
                        **ulen = len - i;
                        break;
                    }
                    out.push(b);
                } else {
                    let mut c = utf_slice2char(rest);
                    if vcp.vc_type == CONV_TO_LATIN9 {
                        c = match c {
                            0x20ac => 0xa4,
                            0x0160 => 0xa6,
                            0x0161 => 0xa8,
                            0x017d => 0xb4,
                            0x017e => 0xb8,
                            0x0152 => 0xbc,
                            0x0153 => 0xbd,
                            0x0178 => 0xbe,
                            0xa4 | 0xa6 | 0xa8 | 0xb4 | 0xb8 | 0xbc | 0xbd | 0xbe => 0x100,
                            other => other,
                        };
                    }
                    if !utf_iscomposing_legacy(c) {
                        if c < 0x100 {
                            out.push(c as u8);
                        } else if vcp.vc_fail {
                            return None;
                        } else {
                            out.push(0xbf);
                            if utf_char2cells(c) > 1 {
                                out.push(b'?');
                            }
                        }
                    }
                    i += (l as usize) - 1;
                }
                i += 1;
            }
            if let Some(ref mut p) = lenp {
                **p = out.len();
            }
            out.push(0);
            Some(out)
        }
        CONV_ICONV => iconv_string(vcp, src, unconvlenp, lenp),
        _ => None,
    }
}

#[inline]
fn cw_value(c: i32) -> i32 {
    if !HAS_CW_TABLE.load(std::sync::atomic::Ordering::Relaxed) {
        return 0;
    }
    mbyte_st(|st| {
        let table = st.cw_table.borrow();
        let c64 = i64::from(c);
        table
            .binary_search_by(|entry| {
                if entry.last < c64 {
                    std::cmp::Ordering::Less
                } else if entry.first > c64 {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Equal
                }
            })
            .map_or(0, |idx| i32::from(table[idx].width))
    })
}

pub fn f_setcellwidths(argvars: &mut [TypVal], _rettv: &mut TypVal, _fptr: EvalFuncData) {
    if argvars[0].var_type() != VarType::VarList || argvars[0].value.list().is_null() {
        emsg(crate::strings::gettext(E_LISTREQ));
        return;
    }

    let l = argvars[0].value.list_ref();
    let table_size = tv_list_len(Some(l)) as usize;
    let mut table: Vec<CwInterval> = Vec::with_capacity(table_size);
    if table_size != 0 {
        for (item, li) in (0_i32..).zip(crate::eval::typval::list_iter_ptr(l.first_opt())) {
            let li_tv = li.tv();
            if li_tv.var_type() != VarType::VarList || li_tv.value.list().is_null() {
                semsg!(E_LIST_ITEM_NR_IS_NOT_LIST, item);
                return;
            }

            let li_l = li_tv.value.list_ref();
            let mut i = 0;
            let mut n1: Varnumber = 0;
            let mut n2: Varnumber = 0;
            let mut n3: Varnumber = 0;
            for lili in crate::eval::typval::list_iter_ptr(tv_list_first(Some(li_l))) {
                let lili_tv = lili.tv();
                if lili_tv.var_type() != VarType::VarNumber {
                    break;
                }
                let val = lili_tv.value.number();
                if i == 0 {
                    n1 = val;
                    if n1 < 0x80 {
                        emsg(E_ONLY_VALUES_OF_0X80_AND_HIGHER_SUPPORTED);
                        return;
                    }
                } else if i == 1 {
                    n2 = val;
                    if n2 < n1 {
                        semsg!(E_LIST_ITEM_NR_RANGE_INVALID, item);
                        return;
                    }
                } else if i == 2 {
                    n3 = val;
                    if !(1..=2).contains(&n3) {
                        semsg!(E_LIST_ITEM_NR_CELL_WIDTH_INVALID, item);
                        return;
                    }
                }
                i += 1;
            }

            if i != 3 {
                semsg!(E_LIST_ITEM_NR_DOES_NOT_CONTAIN_3_NUMBERS, item);
                return;
            }
            table.push(CwInterval {
                first: n1,
                last: n2,
                width: n3 as i8,
            });
        }

        table.sort_by_key(|entry| entry.first);

        for pair in table.windows(2) {
            if pair[1].first <= pair[0].last {
                semsg!(E_OVERLAPPING_RANGES_FOR_NR, pair[1].first as usize);
                return;
            }
        }
    }

    let has_entries = !table.is_empty();
    let cw_table_save = mbyte_st(|st| std::mem::replace(&mut *st.cw_table.borrow_mut(), table));
    HAS_CW_TABLE.store(has_entries, std::sync::atomic::Ordering::Relaxed);

    if let Some(error) = check_chars_options() {
        emsg(error);
        let had_entries = !cw_table_save.is_empty();
        mbyte_st(|st| *st.cw_table.borrow_mut() = cw_table_save);
        HAS_CW_TABLE.store(had_entries, std::sync::atomic::Ordering::Relaxed);
        return;
    }

    changed_window_setting_all();
    redraw_all_later(UPD_NOT_VALID);
}

pub fn f_getcellwidths(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let table = mbyte_st(|st| st.cw_table.borrow().clone());
    tv_list_alloc_ret(rettv, table.len() as isize);
    for &entry_data in &table {
        let entry = tv_list_alloc(3);
        tv_list_append_number(&entry, entry_data.first);
        tv_list_append_number(&entry, entry_data.last);
        tv_list_append_number(&entry, Varnumber::from(entry_data.width));
        tv_list_append_list(rettv.value.list_ref(), Some(&entry));
    }
}

pub fn f_charclass(argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    if !tv_check_for_string_arg(argvars, 0) || argvars[0].value.string_is_null() {
        return;
    }
    rettv.value = crate::eval::typval::TvValue::Number(Varnumber::from(mb_get_class(
        argvars[0].value.string_bytes(),
    )));
}

pub fn get_encoding_name(_xp: &mut ExpandCtx, idx: i32) -> Option<&'static CStr> {
    if idx < 0 || (idx as usize) >= ENC_CANON_TABLE.len() {
        return None;
    }
    Some(ENC_CANON_TABLE[idx as usize].name)
}

pub fn mb_strcmp_ic(ic: bool, s1: &[u8], s2: &[u8]) -> i32 {
    if ic {
        mb_stricmp(s1, s2)
    } else {
        match crate::memory::bytes_until_nul(s1).cmp(crate::memory::bytes_until_nul(s2)) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::schar_get;

    #[test]
    fn bounded_text_decoder_preserves_characters_and_graphemes() {
        let _guard = crate::globals::TEST_GLOBAL_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let samples: &[&[u8]] = &[
            b"",
            b"ascii\ttext",
            "漢é🧑‍🌾काｶﾞ".as_bytes(),
            "̊".as_bytes(),
            b"\xff\xe2\x82",
            b"\xf0\x9f\x91",
        ];
        for &sample in samples {
            for offset in 0..=sample.len() {
                let suffix = &sample[offset..];
                let expected = utf_slice2_str_char_info(suffix);
                let actual = utf_slice2_str_char_info_no_nul(suffix);
                assert_eq!(actual.ptr, expected.ptr);
                assert_eq!(actual.chr, expected.chr);
                let expected_cluster = utf_cluster_info(expected);
                let actual_cluster = utf_cluster_info(actual);
                assert_eq!(actual_cluster.next.ptr, expected_cluster.next.ptr);
                assert_eq!(actual_cluster.next.chr, expected_cluster.next.chr);
                assert_eq!(actual_cluster.cells, expected_cluster.cells);
                assert_eq!(actual_cluster.first_compose, expected_cluster.first_compose);
            }
        }

        // Arbitrary buffers still stop at the first NUL, including before a
        // truncated sequence. The bounded entry point is not used for these.
        let ci = utf_slice2_str_char_info(b"\xe2\x82\0ignored");
        assert_eq!(ci.ptr, b"\xe2\x82");
        assert_eq!(ci.chr, CharInfo { value: -1, len: 1 });
        assert!(utf_slice2_str_char_info(b"\0ignored").is_empty());
    }

    #[test]
    fn replacement_consumes_one_character_and_preserves_output_reserve() {
        let _editor = crate::main_init::test_editor();
        let mut out = [0; 5];
        let mut done = 0;
        let mut input = "界A\0B".as_bytes();
        assert!(!replace_iconv_input(&mut input, &mut out, &mut done));
        assert_eq!((&out[..done], input), (&b"??"[..], &b"A\0B"[..]));
        assert!(!replace_iconv_input(&mut input, &mut out, &mut done));
        assert_eq!(input, b"\0B");
        assert!(replace_iconv_input(&mut input, &mut out, &mut done));
        assert_eq!(input, b"B");
        assert!(out[..done].iter().all(|&b| b == b'?'));
    }

    #[test]
    fn ascii_controls_end_grapheme_clusters() {
        let _editor = crate::main_init::test_editor();
        for byte in (1..=31).chain(std::iter::once(127)) {
            let bytes = [byte, 0xcc, 0x80];
            let ci = utf_slice2_str_char_info(&bytes);
            assert_eq!(utf_cluster_info(ci).next.offset_from(&bytes), 1);

            let mut len = bytes.len() as i32;
            let ci = utf_ptr2_str_char_info_len(&bytes, len);
            assert_eq!(
                utf_cluster_info_len(ci, &mut len).next.offset_from(&bytes),
                1
            );
            assert_eq!(len, 2);
        }
    }

    #[test]
    fn utf8_char_encoding_and_bounds_work() {
        let _guard = crate::globals::TEST_GLOBAL_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        {
            let mut buf = [0u8; 8];
            let len = utf_char2bytes(0x20ac, &mut buf);
            assert_eq!(len, 3);
            assert_eq!(utf_ptr2len(&buf), 3);
            assert_eq!(utf_ptr2char(&buf), 0x20ac);
            assert_eq!(utf_slice2len(&buf[..3]), 3);
            assert_eq!(utf_slice2char(&buf[..3]), 0x20ac);
            // Truncated non-NUL-terminated multibyte slices must not overread or panic:
            assert_eq!(utf_slice2len(&[]), 0);
            assert_eq!(utf_slice2char(&[]), 0);
            assert_eq!(utf_slice2len(&[0xe2]), 1);
            assert_eq!(utf_slice2char(&[0xe2]), 0xe2);
            assert_eq!(utf_slice2len(&[0xe2, 0x82]), 1);
            assert_eq!(utf_slice2char(&[0xe2, 0x82]), 0xe2);
            assert_eq!(utfc_slice2len(&[0xe2, 0x82]), 1);
            assert_eq!(
                utf_slice2_char_info(&[0xe2, 0x82]),
                CharInfo { value: -1, len: 1 }
            );
            assert_eq!(
                utf_slice2_char_info(&buf[..3]),
                CharInfo {
                    value: 0x20ac,
                    len: 3
                }
            );
            assert!(utf_valid_string(&buf[..3]));
            assert!(utf_printable(0x20ac));
            assert!(!utf_printable(0xd800));
            assert_eq!(enc_canon_props(b"utf-8"), ENC_UNICODE);

            assert_eq!(utf_fold(0xddfb), 0xddfb);
            assert_eq!(utf_fold(0xd800), 0xd800);
            assert_eq!(utf_fold(9_000_000), 9_000_000);
            assert_eq!(utf_fold(0), 0);

            for (s, exp_cells) in [
                (c"ำ", 1),
                (c"ท", 1),
                (c"ทำ", 2),
                (c"का", 2),
                (c"ｶ", 1),
                (c"ｶﾞ", 2),
                (c"ﾊﾟ", 2),
                (c"ท่", 1),
                (c"é", 1),
                (c"ทำำ", 2),
                (c"漢", 2),
            ] {
                assert_eq!(utf_ptr2cells(s.to_bytes()), exp_cells);
                assert_eq!(mb_string2cells_len(s.to_bytes()), exp_cells);
            }
            assert_eq!(utf_ptr2cells(b"\xff"), 4);

            let mut sbuf = [0u8; 32];
            let (sc, firstc, cells) =
                crate::grid::unittest_schar_from_cluster(c")\xcc\x80\xcc\x81");
            schar_get(&mut sbuf, sc);
            assert_eq!(firstc, 0x29);
            assert_eq!(cells, 1);
            assert_eq!(
                CStr::from_bytes_until_nul(&sbuf).unwrap().to_bytes(),
                b")\xcc\x80\xcc\x81"
            );

            for sample in [c"🏳️‍⚧️🧑‍🌾❤️😂🏴‍☠️", c"क्ष", c"क्‍ष", c"्क", c"़्क", c"a्क"]
            {
                let e_bytes = sample.to_bytes();
                let mut pos = 0usize;
                while pos < e_bytes.len() {
                    let clen = utfc_ptr2len(&e_bytes[pos..]) as usize;
                    for p in pos..(pos + clen) {
                        assert_eq!(utf_head_off(e_bytes, p), (p - pos) as i32);
                    }
                    pos += clen;
                }
            }

            let cp_str = c"iÀⱠ𐀀i";
            let b0 = utf_cp_bounds(&cp_str.to_bytes()[..11], 2);
            assert_eq!((b0.begin_off, b0.end_off), (1, 1));

            let raw = b"2byte-UCS-2LE//TRANSLIT";
            assert_eq!(enc_skip(&raw[..13]), b"UCS-2LE");
            assert_eq!(enc_canonize(&raw[..13]).as_bytes(), b"ucs-2le");
            assert_eq!(mb_stricmp(&b"FoObArBaz"[..6], b"foobar"), 0);
            assert_eq!(mb_strcmp_ic(true, &b"FoObArBaz"[..6], b"foobar"), 0);
            assert_ne!(mb_strcmp_ic(false, &b"FoObArBaz"[..6], b"foobar"), 0);

            let ci = utf_slice2_str_char_info(cp_str.to_bytes());
            let cli = utf_cluster_info(ci);
            assert_eq!(cli.next.offset_from(cp_str.to_bytes()), 1);
        }
    }

    #[test]
    fn string_width_counts_translated_characters_and_bounded_slices() {
        let _editor = crate::main_init::test_editor();
        let buf = b"hello\x01world";
        assert_eq!(mb_string2cells(&buf[..5]), 5);
        assert_eq!(mb_string2cells(&buf[..6]), 7);
        assert_eq!(mb_string2cells_len(&buf[..5]), 5);
        assert_eq!(mb_string2cells_len(&buf[..6]), 7);
        assert_eq!(mb_string2cells(b"\0abc"), 0);
        assert_eq!(mb_string2cells_len(b"\0abc"), 5);
        assert_eq!(mb_string2cells(b"\xff\xc2\x80"), 8);
        assert_eq!(mb_string2cells_len(b"\xe2\x82"), 8);
        for (text, width) in [
            (&b"ae\xcc\x81z"[..], 3),
            (&b"a\t\xcc\x81z"[..], 5),
            (&b"a\xe7\x95\x8cz"[..], 4),
            (&b"a\xffz"[..], 6),
        ] {
            assert_eq!(mb_string2cells(text), width);
            assert_eq!(mb_string2cells_len(text), width);
        }
    }

    #[test]
    fn utf_ptr2cells_counts_the_end_of_a_line_as_one_cell() {
        let _editor = crate::main_init::test_editor();
        assert_eq!(utf_ptr2cells(b""), 1);
        assert_eq!(utf_ptr2cells(b"\0abc"), 1);
        assert_eq!(ptr2cells(b"\0abc"), opt_vars().dy_escape_width.get());
    }

    #[test]
    fn cluster_indices_steps_over_composing_characters() {
        let _editor = crate::main_init::test_editor();
        let collect = |text: &[u8]| cluster_indices(text).collect::<Vec<_>>();
        assert_eq!(collect(b"ab"), [(0, 0x61), (1, 0x62)]);
        assert_eq!(collect("e\u{301}x".as_bytes()), [(0, 0x65), (3, 0x78)]);
        assert_eq!(collect("a\u{301}".as_bytes()), [(0, 0x61)]);
        assert_eq!(
            collect("\u{1f44d}\u{1f3fd}x".as_bytes()),
            [(0, 0x1f44d), (8, 0x78)]
        );
        assert_eq!(collect(b"\xffa"), [(0, 0xff), (1, 0x61)]);
        assert_eq!(collect(b"a\0b"), [(0, 0x61)]);
        assert!(collect(b"").is_empty());
    }

    #[test]
    fn char_classes_agree_with_mb_get_class_and_vim_iswordp() {
        let _editor = crate::main_init::test_editor();
        let pieces: &[&[u8]] = &[
            b"a",
            b"_",
            b"-",
            b" ",
            b"\t",
            b"\0",
            b"\r\n",
            b"\xa0",
            "\u{a0}".as_bytes(),
            "\u{e9}".as_bytes(),
            "e\u{301}".as_bytes(),
            "\u{301}".as_bytes(),
            "\u{65e5}\u{672c}".as_bytes(),
            "\u{3b1}\u{3b2}".as_bytes(),
            "\u{3002}".as_bytes(),
            "\u{2028}".as_bytes(),
            "\u{1f600}".as_bytes(),
            "\u{1f44d}\u{1f3fd}".as_bytes(),
            "\u{928}\u{92e}\u{938}\u{94d}\u{924}\u{947}".as_bytes(),
            b"\xff",
            b"\x81",
            b"\xc3",
            b"\xe2\x82",
            b"\xc0\x80",
        ];
        let default = curbuf().b_chartab.get();
        assert!(crate::charset::vim_iswordc_tab(i32::from(b'a'), &default));
        // A space and U+00A0 are words but have class 0.
        let mut with_blanks = default;
        for c in [b' ', 0xa0] {
            with_blanks[usize::from(c >> 6)] |= 1 << (c & 0x3f);
        }
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut random = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for chartab in [default, with_blanks] {
            curbuf().b_chartab.set(chartab);
            let classes = CharClasses::of_curbuf();
            for _ in 0..2000 {
                let text: Vec<u8> = (0..1 + random(8))
                    .flat_map(|_| pieces[random(pieces.len())])
                    .copied()
                    .collect();
                for start in 0..=text.len() {
                    let rest = &text[start..];
                    let expected = (utfc_slice2len(rest) > 0).then(|| {
                        (
                            utfc_slice2len(rest),
                            mb_get_class(rest),
                            crate::charset::vim_iswordp(rest),
                        )
                    });
                    let actual = classes
                        .char_at(rest)
                        .map(|ch| (ch.len, ch.class, classes.is_word(ch)));
                    assert_eq!(actual, expected, "{rest:x?}");
                }
            }
        }
        curbuf().b_chartab.set(default);
    }

    #[test]
    fn utfc_slice2len_agrees_with_composinglike_steps() {
        let _editor = crate::main_init::test_editor();
        // Upstream's utfc_ptr2len(): extend the character while the next code
        // point composes with the previous one.
        let expected_len = |bytes: &[u8]| -> usize {
            let b0 = match bytes.first() {
                None | Some(0) => return 0,
                Some(&b0) => b0,
            };
            let mut len = utf_ptr2len_len(bytes);
            if (len == 1 && b0 >= 0x80) || len > bytes.len() {
                return 1;
            }
            let mut prevlen = 0;
            let mut state = GRAPHEME_STATE_INIT;
            while let Some(next) = bytes.get(len..).filter(|n| n.first() >= Some(&0x80)) {
                let next_len = utf_ptr2len_len(next);
                if next_len == 1
                    || next_len > next.len()
                    || !utf_composinglike_slice(&bytes[prevlen..], next, Some(&mut state))
                {
                    break;
                }
                prevlen = len;
                len += next_len;
            }
            len
        };
        let expected_char = |bytes: &[u8]| -> i32 {
            let b0 = bytes[0];
            let len = usize::from(UTF8LEN_TAB[usize::from(b0)]);
            match bytes.get(1..len) {
                Some(tail) if len >= 2 && tail.iter().all(|&b| b & 0xC0 == 0x80) => {
                    tail.iter().fold(u32::from(b0) & (0x7F >> len), |c, &b| {
                        c << 6 | u32::from(b & 0x3F)
                    }) as i32
                }
                _ => i32::from(b0),
            }
        };
        let pieces: &[&[u8]] = &[
            b"a",
            b" ",
            b"\0",
            b"\r\n",
            "\u{301}".as_bytes(),
            "\u{938}\u{94d}\u{924}\u{947}".as_bytes(),
            "\u{928}\u{92e}\u{93e}\u{903}".as_bytes(),
            "\u{94d}\u{200d}".as_bytes(),
            "\u{1100}\u{1161}\u{11a8}".as_bytes(),
            "\u{ac00}\u{11a8}".as_bytes(),
            "\u{644}\u{627}".as_bytes(),
            "\u{600}".as_bytes(),
            "\u{e01}\u{e33}".as_bytes(),
            "\u{1f44d}\u{200d}\u{1f468}".as_bytes(),
            "\u{1f44d}\u{1f3fd}".as_bytes(),
            "\u{2764}\u{fe0f}".as_bytes(),
            "\u{1f1fa}\u{1f1f8}\u{1f1ef}".as_bytes(),
            "\u{200d}".as_bytes(),
            b"\xc0\x80",
            b"\xe0\x8c\x81",
            b"\xf8\x80\x80\x81\x81",
            b"\xfd\xbf\xbf\xbf\xbf\xbf",
            b"\xff",
            b"\x81",
            b"\xe2\x82",
            b"\xcc",
        ];
        let mut seed = 0x2545_f491_4f6c_dd1du64;
        let mut random = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for _ in 0..5000 {
            let count = 1 + random(8);
            let text: Vec<u8> = (0..count)
                .flat_map(|_| pieces[random(pieces.len())])
                .copied()
                .collect();
            for start in 0..text.len() {
                let rest = &text[start..];
                assert_eq!(utfc_slice2len(rest), expected_len(rest), "{rest:x?}");
                assert_eq!(utf_slice2char(rest), expected_char(rest), "{rest:x?}");
            }
            let mut expected = Vec::new();
            let mut offset = 0;
            while let len @ 1.. = expected_len(&text[offset..]) {
                expected.push((offset, expected_char(&text[offset..])));
                offset += len;
            }
            assert_eq!(
                cluster_indices(&text).collect::<Vec<_>>(),
                expected,
                "{text:x?}"
            );
        }
    }

    #[test]
    fn cluster_indices_find_char_agrees_with_find() {
        let _editor = crate::main_init::test_editor();
        let pieces: &[&[u8]] = &[
            b"a",
            b"A",
            b" ",
            b"\0",
            b"\xc1\x81",
            b"\xe0\x81\x81",
            b"\xf0\x80\x81\x81",
            b"\xf8\x80\x80\x81\x81",
            b"\xfc\x80\x80\x80\x81\x81",
            b"\xc0\x80",
            b"\xe0\x83\xa9",
            b"\xe0\x8e\xbb",
            "e\u{301}".as_bytes(),
            "\u{301}".as_bytes(),
            "\u{e9}\u{c9}".as_bytes(),
            "\u{3bb}\u{3b1} \u{39b}".as_bytes(),
            "\u{600}".as_bytes(),
            "\u{1f44d}\u{200d}\u{1f468}".as_bytes(),
            "\u{1f44d}\u{1f3fd}".as_bytes(),
            "\u{1f1fa}\u{1f1f8}\u{1f1ef}".as_bytes(),
            "\u{131}I".as_bytes(),
            b"\xff",
            b"\x81",
            b"\xc3",
            b"\xe2\x82",
            b"\xcc",
            b"\xfd\xbf\xbf\xbf\xbf\xbf",
            b"src/nvim/fuzzy.rs",
            b"xxxxxxxxxxxxxxxxxXxxxxxx",
            b"\xe0\x9f\xbf",
            b"\xe0\xa0\x80",
            b"\xf0\x8f\xbf\xbf",
            b"\xf0\x90\x80\x80",
            b"\xf8\x87\xbf\xbf\xbf",
            b"\xf8\x88\x80\x80\x80",
            b"\xfc\x83\xbf\xbf\xbf\xbf",
            b"\xfc\x84\x80\x80\x80\x80",
            "\u{905}".as_bytes(),
            "\u{928}\u{92e}\u{938}\u{94d}\u{924}\u{947}".as_bytes(),
        ];
        let targets = [
            (0x61, 0x41),
            (0, 0),
            (0xe9, 0xc9),
            (0x3bb, 0x39b),
            (0x301, 0x301),
            (0x600, 0x600),
            (0x200d, 0x200d),
            (0x1f468, 0x1f468),
            (0x1f3fd, 0x1f3fd),
            (0x1f1f8, 0x1f1f8),
            (0x131, 0x49),
            (0xff, 0xff),
            (0x81, 0x81),
            (0xc3, 0xc3),
            (0xe2, 0xe2),
            (0x7fff_ffff, 0x7fff_ffff),
            (-1, -200),
            (0x78, 0x58),
            (0x7a, 0x2f),
            (0x7ff, 0x7ff),
            (0x800, 0x800),
            (0xffff, 0xffff),
            (0x10000, 0x10000),
            (0x1f_ffff, 0x1f_ffff),
            (0x20_0000, 0x20_0000),
            (0x3ff_ffff, 0x3ff_ffff),
            (0x400_0000, 0x400_0000),
            (0x905, 0x905),
            (0x928, 0x92e),
            (0x924, 0x924),
        ];
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut random = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        for _ in 0..2000 {
            let count = 1 + random(10);
            let text: Vec<u8> = (0..count)
                .flat_map(|_| pieces[random(pieces.len())])
                .copied()
                .collect();
            for start in 0..text.len() {
                for (a, b) in targets {
                    let mut fast = cluster_indices(&text[start..]);
                    let mut slow = fast.clone();
                    loop {
                        let found = fast.find_char(a, b);
                        let expected = slow.find(|&(_, c)| c == a || c == b);
                        assert_eq!(found, expected, "{text:x?} from {start}, {a:#x} {b:#x}");
                        assert_eq!(fast.offset, slow.offset, "{text:x?} from {start}");
                        if found.is_none() {
                            break;
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn screen_clusters_preserve_characters_and_display_widths() {
        let _editor = crate::main_init::test_editor();
        for byte in 0..=u8::MAX {
            let bytes = [byte, 0];
            let input = CStr::from_bytes_until_nul(&bytes).unwrap();
            let (sc, firstc, cells) = crate::grid::unittest_schar_from_cluster(input);
            let expected = match byte {
                0..=31 | 127 => 2,
                32..=126 => 1,
                _ => 4,
            };
            assert_eq!(cells, expected, "byte {byte}");
            assert_eq!(firstc, if byte < 128 { i32::from(byte) } else { -1 });
            let mut output = [0u8; 32];
            schar_get(&mut output, sc);
            assert_eq!(output[0], if byte < 128 { byte } else { 0 });
        }

        for (input, expected, firstc, cells) in [
            (c"\x7f\xcc\x80", &b"\x7f"[..], 0x7f, 2),
            (c"\xc2\x7f", &b""[..], -1, 4),
            (c"\xc2\x80\xcc", &b"\xc2\x80"[..], 0x80, 4),
            (c"\xc2\x80\xcc\x81", &b"\xc2\x80"[..], 0x80, 4),
            (c"\xe2\x83\x90", &b" \xe2\x83\x90"[..], 0x20d0, 1),
            (c"\xc2\xbc\xcc\x81\xcc", &b"\xc2\xbc\xcc\x81"[..], 0xbc, 1),
            (
                c")\xcc\x80\xcc\x81\xcc\x82\xc2\x80",
                &b")\xcc\x80\xcc\x81\xcc\x82"[..],
                0x29,
                1,
            ),
            (
                c"\xf4\x80\x80\x80\xe1\xaa\xb0\xcc\x81",
                &b"\xf4\x80\x80\x80\xe1\xaa\xb0\xcc\x81"[..],
                0x100000,
                1,
            ),
        ] {
            let (sc, actual_firstc, actual_cells) = crate::grid::unittest_schar_from_cluster(input);
            let mut output = [0u8; 32];
            schar_get(&mut output, sc);
            assert_eq!((actual_firstc, actual_cells), (firstc, cells));
            assert_eq!(
                CStr::from_bytes_until_nul(&output).unwrap().to_bytes(),
                expected
            );
        }
    }
}
