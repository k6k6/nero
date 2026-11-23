//! Regular expression compilation, execution, and substitution (`src/nvim/regexp.c`).
#![forbid(unsafe_code)]

use crate::buffer::FileBuf;
pub(super) use crate::charset::{ascii_isdigit, ascii_iswhite, ascii_isxdigit};
use crate::charset::{getdigits_int, hex2nr, vim_is_idc, vim_isfilec, vim_isprintc};
use crate::cursor::{Colnr, Linenr, Lpos, lt};
use crate::errors::*;
use crate::eval::eval_to_string;
use crate::eval::typval::{
    TvList, TypVal, VarType, tv_clear, tv_list_alloc, tv_list_alloc_static, tv_list_free_contents,
    tv_list_init_static10, tv_set_string, unref_var_list,
};
use crate::eval::userfunc::{Funcexe, UserFunc};
use crate::globals::*;
use crate::keycodes::{BS, CAR, ESC, K_SPECIAL, NL, NUL, TAB};
use crate::mark::mark_get;
use crate::mbyte::{
    GraphemeState, mb_get_class_tab, mb_islower, mb_isupper, mb_ptr2char_adv, mb_strnicmp,
    mb_tolower, mb_toupper, utf_char2bytes, utf_char2len, utf_composinglike, utf_fold,
    utf_iscomposing_legacy, utf_ptr2char, utf_ptr2len, utf_strnicmp, utfc_ptr2len,
};
use crate::memline::ml_get_buf_len;
use crate::message::{emsg, iemsg, internal_error, msg_puts, semsg, verbose_enter, verbose_leave};
use crate::option_vars::*;
use crate::os::input::fast_breakcheck;
use crate::plines::getvvcol;
use crate::profile::{Proftime, profile_passed_limit};
pub(super) use crate::strings::tr;
use crate::window::WinInfoInfo;
use std::ffi::CStr;

#[path = "regexp_bt.rs"]
mod bt;
#[path = "regexp_nfa.rs"]
mod nfa;

use self::bt::*;
use self::nfa::*;

use crate::option::OptInt;
pub type RegMagic = i32;

pub const NSUBEXP: usize = 10;

pub const RE_MAGIC: i32 = 1;
pub const RE_STRING: i32 = 2;
pub const RE_STRICT: i32 = 4;
pub const RE_AUTO: i32 = 8;
pub const RE_NOBREAK: i32 = 16;

pub const REX_SET: i32 = 1;
pub const REX_USE: i32 = 2;
pub const REX_ALL: i32 = REX_SET | REX_USE;

pub const MAGIC_NONE: RegMagic = 1;
pub const MAGIC_OFF: RegMagic = 2;
pub const MAGIC_ON: RegMagic = 3;
pub const MAGIC_ALL: RegMagic = 4;

pub const REGSUB_COPY: i32 = 1;
pub const REGSUB_MAGIC: i32 = 2;
pub const REGSUB_BACKSLASH: i32 = 4;

pub(super) const CTRL_H_CONST: i32 = 0x08;
pub(super) const CTRL_V_CONST: i32 = 0x16;

pub(super) const MAXCOL: Colnr = 0x7fffffff;
pub(super) const NUMBUFLEN: usize = 65;
pub(super) const MB_MAXBYTES: i32 = 30;
pub(super) const MAX_MCO: usize = 6;
pub(super) const GRAPHEME_STATE_INIT: GraphemeState = 0;
pub(super) const K_MARK_BUF_LOCAL: i32 = 0;
pub(super) const K_CPO_LITERAL: i32 = b'l' as i32;

pub(super) const NFA_MAX_STATES: i32 = 100000;
pub(super) const NFA_TOO_EXPENSIVE: i32 = -1;

pub(super) const AUTOMATIC_ENGINE: i32 = 0;
pub(super) const BACKTRACKING_ENGINE: i32 = 1;
pub(super) const NFA_ENGINE: i32 = 2;

pub(super) const REGMAGIC: i32 = 0o234;
pub(super) const MAX_LIMIT: i32 = 32767 << 16;

pub(super) const NOT_MULTI: i32 = 0;
pub(super) const MULTI_ONE: i32 = 1;
pub(super) const MULTI_MULT: i32 = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RegAction {
    Fail,
    Cont,
    Break,
    Match,
    NoMatch,
}

pub(super) const CLASS_ALNUM: i32 = 0;
pub(super) const CLASS_ALPHA: i32 = 1;
pub(super) const CLASS_BLANK: i32 = 2;
pub(super) const CLASS_CNTRL: i32 = 3;
pub(super) const CLASS_DIGIT: i32 = 4;
pub(super) const CLASS_GRAPH: i32 = 5;
pub(super) const CLASS_LOWER: i32 = 6;
pub(super) const CLASS_PRINT: i32 = 7;
pub(super) const CLASS_PUNCT: i32 = 8;
pub(super) const CLASS_SPACE: i32 = 9;
pub(super) const CLASS_UPPER: i32 = 10;
pub(super) const CLASS_XDIGIT: i32 = 11;
pub(super) const CLASS_TAB: i32 = 12;
pub(super) const CLASS_RETURN: i32 = 13;
pub(super) const CLASS_BACKSPACE: i32 = 14;
pub(super) const CLASS_ESCAPE: i32 = 15;
pub(super) const CLASS_IDENT: i32 = 16;
pub(super) const CLASS_KEYWORD: i32 = 17;
pub(super) const CLASS_FNAME: i32 = 18;
pub(super) const CLASS_NONE: i32 = 99;

pub(super) const RI_DIGIT: i16 = 0x01;
pub(super) const RI_HEX: i16 = 0x02;
pub(super) const RI_OCTAL: i16 = 0x04;
pub(super) const RI_WORD: i16 = 0x08;
pub(super) const RI_HEAD: i16 = 0x10;
pub(super) const RI_ALPHA: i16 = 0x20;
pub(super) const RI_LOWER: i16 = 0x40;
pub(super) const RI_UPPER: i16 = 0x80;
pub(super) const RI_WHITE: i16 = 0x100;

pub(super) const RF_ICASE: u32 = 1;
pub(super) const RF_NOICASE: u32 = 2;
pub(super) const RF_HASNL: u32 = 4;
pub(super) const RF_ICOMBINE: u32 = 8;
pub(super) const RF_LOOKBH: u32 = 16;

pub(super) const REG_NOPAREN: i32 = 0;
pub(super) const REG_PAREN: i32 = 1;
pub(super) const REG_ZPAREN: i32 = 2;
pub(super) const REG_NPAREN: i32 = 3;

pub(super) const REG_MAX_PAREN_DEPTH: i32 = 1000;
pub(super) const MAX_REGSUB_NESTING: usize = 4;

pub(super) const CLASS_NOT: i32 = 0x80;
pub(super) const CLASS_AF_CONST: i32 = 0x40;
pub(super) const CLASS_AF: i32 = 0x20;
pub(super) const CLASS_AZ_CONST: i32 = 0x10;
pub(super) const CLASS_AZ: i32 = 0x08;
pub(super) const CLASS_O7: i32 = 0x04;
pub(super) const CLASS_O9: i32 = 0x02;
pub(super) const CLASS_UNDERSCORE: i32 = 0x01;

pub(super) const REGEXP_INRANGE: &CStr = c"]^-n\\";
pub(super) const REGEXP_ABBR: &CStr = c"nrtebdoxuU";
pub(super) const CLASSCHARS: &CStr = c".iIkKfFpPsSdDxXoOwWhHaAlLuU";

pub(super) const E_INVALID_CHARACTER_AFTER_STR_AT: &CStr = c"E59: Invalid character after %s@";
pub(super) const E_INVALID_USE_OF_UNDERSCORE: &CStr = c"E63: Invalid use of \\_";
pub(super) const E_PATTERN_USES_MORE_MEMORY_THAN_MAXMEMPATTERN: &CStr =
    c"E363: Pattern uses more memory than 'maxmempattern'";
pub(super) const E_INVALID_ITEM_IN_STR_BRACKETS: &CStr = c"E369: Invalid item in %s%%[]";
pub(super) const E_MISSING_DELIMITER_AFTER_SEARCH_PATTERN_STR: &CStr =
    c"E654: Missing delimiter after search pattern: %s";
pub(super) const E_MISSINGBRACKET: &CStr = c"E769: Missing ] after %s[";
pub(super) const E_REVERSE_RANGE: &CStr = c"E944: Reverse range in character class";
pub(super) const E_LARGE_CLASS: &CStr = c"E945: Range too large in character class";
pub(super) const E_UNMATCHED_Z: &CStr = c"E52: Unmatched \\z(";
pub(super) const E_UNMATCHED_STR_PERCENT_OPEN: &CStr = c"E53: Unmatched %s%%(";
pub(super) const E_UNMATCHED_STR_OPEN: &CStr = c"E54: Unmatched %s(";
pub(super) const E_UNMATCHED_STR_CLOSE: &CStr = c"E55: Unmatched %s)";
pub(super) const E_Z_NOT_ALLOWED: &CStr = c"E66: \\z( not allowed here";
pub(super) const E_Z1_NOT_ALLOWED: &CStr = c"E67: \\z1 - \\z9 not allowed here";
pub(super) const E_MISSING_SB: &CStr = c"E69: Missing ] after %s%%[";
pub(super) const E_EMPTY_SB: &CStr = c"E70: Empty %s%%[]";
pub(super) const E_RECURSIVE: &CStr = c"E956: Cannot use pattern recursively";
pub(super) const E_REGEXP_NUMBER_AFTER_DOT_POS_SEARCH_CHR: &CStr =
    c"E1204: No Number allowed after .: '\\%%%c'";
pub(super) const E_NFA_REGEXP_MISSING_VALUE_IN_CHR: &CStr =
    c"E1273: (NFA regexp) missing value in '\\%%%c'";
pub(super) const E_ATOM_ENGINE_MUST_BE_AT_START_OF_PATTERN: &CStr =
    c"E1281: Atom '\\%%#=%c' must be at the start of the pattern";
pub(super) const E_SUBSTITUTE_NESTING_TOO_DEEP: &CStr = c"E1290: substitute nesting too deep";
pub(super) const E_UNICODE_VAL_TOO_LARGE: &CStr =
    c"E1541: Value too large, max Unicode codepoint is U+10FFFF";

#[rustfmt::skip]
pub(super) static META_FLAGS: [u8; 127] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
//                 %  &     (  )  *  +        .
    0, 0, 0, 0, 0, 1, 1, 0, 1, 1, 1, 1, 0, 0, 1, 0,
//     1  2  3  4  5  6  7  8  9        <  =  >  ?
    0, 1, 1, 1, 1, 1, 1, 1, 1, 1, 0, 0, 1, 1, 1, 1,
//  @  A     C  D     F     H  I     K  L  M     O
    1, 1, 0, 1, 1, 0, 1, 0, 1, 1, 0, 1, 1, 1, 0, 1,
//  P        S     U  V  W  X     Z  [           _
    1, 0, 0, 1, 0, 1, 1, 1, 1, 0, 1, 1, 0, 0, 0, 1,
//     a     c  d     f     h  i     k  l  m  n  o
    0, 1, 0, 1, 1, 0, 1, 0, 1, 1, 0, 1, 1, 1, 1, 1,
//  p        s     u  v  w  x     z  {  |     ~
    1, 0, 0, 1, 0, 1, 1, 1, 1, 0, 1, 1, 1, 0, 1,
];

pub(super) enum RegProgEngine {
    Bt(BtRegprog),
    Nfa(NfaRegprog),
}

pub struct RegprogInner {
    pub regflags: std::cell::Cell<u32>,
    pub re_engine: std::cell::Cell<u32>,
    pub re_flags: u32,
    pub re_in_use: std::cell::Cell<bool>,
    pub(super) engine: std::cell::RefCell<RegProgEngine>,
}

#[derive(Clone)]
pub struct Regprog(std::rc::Rc<RegprogInner>);

impl Regprog {
    pub(super) fn new(regflags: u32, re_engine: u32, re_flags: u32, engine: RegProgEngine) -> Self {
        Self(std::rc::Rc::new(RegprogInner {
            regflags: std::cell::Cell::new(regflags),
            re_engine: std::cell::Cell::new(re_engine),
            re_flags,
            re_in_use: std::cell::Cell::new(false),
            engine: std::cell::RefCell::new(engine),
        }))
    }

    #[inline(always)]
    pub fn regflags(&self) -> u32 {
        self.0.regflags.get()
    }

    #[inline(always)]
    pub fn re_engine(&self) -> u32 {
        self.0.re_engine.get()
    }

    #[inline(always)]
    pub fn re_flags(&self) -> u32 {
        self.0.re_flags
    }

    #[inline(always)]
    pub fn re_in_use(&self) -> bool {
        self.0.re_in_use.get()
    }

    #[inline(always)]
    pub fn set_re_in_use(&self, val: bool) {
        self.0.re_in_use.set(val);
    }

    #[inline(always)]
    pub fn replace_from(&self, other: &Self) {
        self.0.regflags.set(other.regflags());
        self.0.re_engine.set(other.re_engine());
        let new_eng = match &*other.0.engine.borrow() {
            RegProgEngine::Bt(bt) => RegProgEngine::Bt(bt.clone()),
            RegProgEngine::Nfa(nfa) => RegProgEngine::Nfa(nfa.clone()),
        };
        *self.0.engine.borrow_mut() = new_eng;
    }

    #[inline(always)]
    pub fn nfa_pattern(&self) -> std::ffi::CString {
        match &*self.0.engine.borrow() {
            RegProgEngine::Nfa(nfa) => nfa.pattern.clone(),
            RegProgEngine::Bt(_) => unreachable!(),
        }
    }

    #[inline(always)]
    pub fn bt_magic_wrong(&self) -> bool {
        match &*self.0.engine.borrow() {
            RegProgEngine::Bt(bt) => bt.program.first().copied() != Some(REGMAGIC as u8),
            RegProgEngine::Nfa(_) => false,
        }
    }
}

#[derive(Clone, Default)]
pub struct RegprogPtr(Option<Regprog>);

impl RegprogPtr {
    pub const NULL: Self = Self(None);

    #[inline(always)]
    pub const fn is_null(&self) -> bool {
        self.0.is_none()
    }

    #[inline(always)]
    pub fn opt(&self) -> Option<&Regprog> {
        self.0.as_ref()
    }

    #[inline(always)]
    pub fn from_box(prog: Option<Box<Regprog>>) -> Self {
        Self(prog.map(|b| *b))
    }

    #[inline(always)]
    pub fn from_ref(prog: Option<&Regprog>) -> Self {
        Self(prog.cloned())
    }
}

impl std::ops::Deref for RegprogPtr {
    type Target = Regprog;

    #[inline(always)]
    fn deref(&self) -> &Regprog {
        self.0.as_ref().unwrap()
    }
}

impl PartialEq for RegprogPtr {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(a), Some(b)) => std::rc::Rc::ptr_eq(&a.0, &b.0),
            (None, None) => true,
            _ => false,
        }
    }
}

impl Eq for RegprogPtr {}

#[derive(Clone)]
pub struct Regmmatch {
    pub regprog: RegprogPtr,
    pub startpos: [Lpos; NSUBEXP],
    pub endpos: [Lpos; NSUBEXP],
    pub rmm_matchcol: Colnr,
    pub rmm_ic: bool,
    pub rmm_maxcol: Colnr,
}

impl Regmmatch {
    pub const fn new() -> Self {
        Self {
            regprog: RegprogPtr::NULL,
            startpos: [Lpos::new(); NSUBEXP],
            endpos: [Lpos::new(); NSUBEXP],
            rmm_matchcol: 0,
            rmm_ic: false,
            rmm_maxcol: 0,
        }
    }

    #[inline(always)]
    pub fn set_prog(&mut self, prog: Option<Box<Regprog>>) {
        self.regprog = RegprogPtr::from_box(prog);
    }

    #[inline(always)]
    pub fn borrow_prog(&mut self, prog: Option<&Regprog>) {
        self.regprog = RegprogPtr::from_ref(prog);
    }

    #[inline(always)]
    pub fn free_prog(&mut self) {
        self.regprog = RegprogPtr::NULL;
    }
}

impl Default for Regmmatch {
    #[inline(always)]
    fn default() -> Self {
        Self::new()
    }
}

const REG_LINE_SLOTS: usize = 64;

#[derive(Clone, Copy, Default, Debug)]
pub struct RegLineSlice {
    slot: u8,
    valid: u8,
    off: u32,
    b: [u8; 8],
}

impl PartialEq for RegLineSlice {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        match (self.valid != 0, other.valid != 0) {
            (false, false) => true,
            (true, true) => {
                if self.slot == other.slot {
                    self.off == other.off
                } else {
                    self.addr() == other.addr()
                }
            }
            _ => false,
        }
    }
}

impl Eq for RegLineSlice {}

pub const REG_LINE_NULL: RegLineSlice = RegLineSlice {
    slot: 0,
    valid: 0,
    off: 0,
    b: [0; 8],
};

impl RegLineSlice {
    #[inline(always)]
    pub const fn is_null(self) -> bool {
        self.valid == 0
    }

    #[inline(always)]
    pub fn addr(self) -> usize {
        if self.valid == 0 {
            0
        } else {
            LINE_SLOTS
                .with(|cell| cell.borrow().line_slot_addrs[self.slot as usize])
                .wrapping_add(self.off as usize)
        }
    }

    #[inline(always)]
    pub const fn first_byte(self) -> u8 {
        self.b[0]
    }

    #[inline(always)]
    pub const fn second_byte(self) -> u8 {
        self.b[1]
    }

    #[inline(always)]
    pub const fn lookahead_bytes(&self) -> &[u8] {
        &self.b
    }

    #[inline(always)]
    pub const fn valid_len(self) -> u8 {
        self.valid
    }

    #[inline(always)]
    pub const fn off(self) -> usize {
        self.off as usize
    }

    #[inline(always)]
    pub const fn is_empty(self) -> bool {
        self.b[0] == 0
    }

    #[inline(always)]
    pub fn with_raw_bytes<R>(self, f: impl FnOnce(&[u8]) -> R) -> R {
        if self.valid == 0 {
            return f(&[]);
        }
        LINE_SLOTS.with(|cell| {
            let slots = cell.borrow();
            let b = &slots.line_slots[self.slot as usize];
            let start = (self.off as usize).min(b.len());
            f(&b[start..])
        })
    }

    #[inline(always)]
    pub fn with_bytes<R>(self, f: impl FnOnce(&[u8]) -> R) -> R {
        if self.valid == 0 {
            return f(&[]);
        }
        LINE_SLOTS.with(|cell| {
            let slots = cell.borrow();
            let b = &slots.line_slots[self.slot as usize];
            let end = b.len().saturating_sub(1);
            let start = (self.off as usize).min(end);
            f(&b[start..end])
        })
    }

    #[inline(always)]
    pub fn with_slice<R>(self, len: usize, f: impl FnOnce(&[u8]) -> R) -> R {
        self.with_raw_bytes(|b| f(&b[..len.min(b.len())]))
    }

    #[inline(always)]
    pub fn with_span<R>(self, end: Self, f: impl FnOnce(&[u8]) -> R) -> R {
        self.with_slice(end.offset_from(self), f)
    }

    #[inline(always)]
    pub fn span_to_cstring(self, end: Self) -> Option<std::ffi::CString> {
        self.with_span(end, cstring_from_bytes)
    }

    pub fn win_linetabsize(self, wp: &WinInfoInfo, lnum: Linenr, col: Colnr) -> i32 {
        let mut stack_buf = [0u8; 256];
        let mut heap_buf: Vec<u8> = Vec::new();
        let len = self.with_bytes(|b| {
            let n = b.len();
            if n <= stack_buf.len() {
                stack_buf[..n].copy_from_slice(b);
            } else {
                heap_buf.extend_from_slice(b);
            }
            n
        });
        let slice = if len <= stack_buf.len() {
            &stack_buf[..len]
        } else {
            &heap_buf[..len]
        };
        crate::plines::win_linetabsize_bytes(wp, lnum, slice, col)
    }

    #[inline(always)]
    pub fn wrapping_add(self, n: usize) -> Self {
        if self.valid == 0 {
            return REG_LINE_NULL;
        }
        if n == 0 || self.b[0] == 0 {
            return self;
        }
        if n == 1 && self.valid > 2 {
            return Self {
                slot: self.slot,
                valid: self.valid - 1,
                off: self.off + 1,
                b: (u64::from_le_bytes(self.b) >> 8).to_le_bytes(),
            };
        }
        if n < 7 && (self.valid as usize) > n + 1 {
            let mut actual = 0usize;
            while actual < n && self.b[actual] != 0 {
                actual += 1;
            }
            return Self {
                slot: self.slot,
                valid: self.valid - actual as u8,
                off: self.off + actual as u32,
                b: (u64::from_le_bytes(self.b) >> (actual * 8)).to_le_bytes(),
            };
        }
        LINE_SLOTS.with(|cell| {
            let slots = cell.borrow();
            let slice = &slots.line_slots[self.slot as usize];
            let max_off = slice.len().saturating_sub(1);
            let new_off = ((self.off as usize) + n).min(max_off);
            let rem = &slice[new_off..];
            let mut b = [0u8; 8];
            let copy_len = rem.len().min(8);
            b[..copy_len].copy_from_slice(&rem[..copy_len]);
            Self {
                slot: self.slot,
                valid: 8,
                off: new_off as u32,
                b,
            }
        })
    }

    #[inline(always)]
    pub fn offset_from(self, base: Self) -> usize {
        if self.valid == 0 || base.valid == 0 {
            0
        } else if self.slot == base.slot {
            (self.off as usize).saturating_sub(base.off as usize)
        } else {
            self.addr().saturating_sub(base.addr())
        }
    }

    #[inline(always)]
    pub fn before(self, other: Self) -> bool {
        self.valid != 0
            && other.valid != 0
            && if self.slot == other.slot {
                self.off < other.off
            } else {
                self.addr() < other.addr()
            }
    }
}

#[inline(always)]
fn reg_line_from_bytes_inner(
    fnum: i32,
    tick: u64,
    firstlnum: Linenr,
    bytes: &[u8],
    has_trailing_nul: bool,
) -> RegLineSlice {
    let clean = if has_trailing_nul {
        &bytes[..bytes.len().saturating_sub(1)]
    } else {
        crate::memory::bytes_until_nul(bytes)
    };
    let len = clean.len() + 1;
    let addr = clean.as_ptr() as usize;
    let mut b = [0u8; 8];
    let copy_len = clean.len().min(8);
    b[..copy_len].copy_from_slice(&clean[..copy_len]);
    let (slot, evicted) = LINE_SLOTS.with(|cell| {
        let mut st = cell.borrow_mut();
        let cur_gen = st.cur_gen;
        let cur = st.cur_line_slot;
        for step in 0..8 {
            let idx = (cur + REG_LINE_SLOTS - step) % REG_LINE_SLOTS;
            if st.line_slot_addrs[idx] == addr
                && st.line_slots[idx].len() == len
                && (st.line_slot_gens[idx] == cur_gen
                    || (fnum > 0
                        && st.line_slot_fnums[idx] == fnum
                        && st.line_slot_ticks[idx] == tick
                        && st.line_slot_lnums[idx] == firstlnum)
                    || &st.line_slots[idx][..clean.len()] == clean)
            {
                st.line_slot_gens[idx] = cur_gen;
                return (idx as u8, false);
            }
        }
        let next = (cur + 1) % REG_LINE_SLOTS;
        st.cur_line_slot = next;
        st.line_slot_gens[next] = cur_gen;
        st.line_slot_addrs[next] = addr;
        st.line_slot_fnums[next] = fnum;
        st.line_slot_ticks[next] = tick;
        st.line_slot_lnums[next] = firstlnum;
        st.line_slots[next].clear();
        if has_trailing_nul {
            st.line_slots[next].extend_from_slice(bytes);
        } else {
            st.line_slots[next].extend_from_slice(clean);
            st.line_slots[next].push(0);
        }
        (next as u8, true)
    });
    if evicted {
        RE_STATE.with(|s| {
            if s.rex.chunk.get().slot == slot {
                s.rex.chunk.set(RegLineChunk::new());
            }
        });
    }
    RegLineSlice {
        slot,
        valid: 8,
        off: 0,
        b,
    }
}

#[inline(always)]
pub(super) fn reg_line_from_clean_bytes_with_nul(
    re_s: &RegexpState,
    bytes_with_nul: &[u8],
) -> RegLineSlice {
    let clean_len = bytes_with_nul.len().saturating_sub(1);
    let mut b = [0u8; 8];
    let copy_len = clean_len.min(8);
    b[..copy_len].copy_from_slice(&bytes_with_nul[..copy_len]);
    LINE_SLOTS.with(|cell| {
        let mut st = cell.borrow_mut();
        st.cur_gen = st.cur_gen.wrapping_add(1);
        st.cur_line_slot = 0;
        st.line_slot_gens[0] = st.cur_gen;
        st.line_slot_addrs[0] = bytes_with_nul.as_ptr() as usize;
        st.line_slot_fnums[0] = 0;
        st.line_slots[0].clear();
        st.line_slots[0].extend_from_slice(bytes_with_nul);
    });
    re_s.rex.chunk.set(RegLineChunk::new());
    RegLineSlice {
        slot: 0,
        valid: 8,
        off: 0,
        b,
    }
}

#[inline(always)]
pub fn reg_line_from_bytes_with_nul(bytes: &[u8]) -> RegLineSlice {
    reg_line_from_bytes_inner(0, 0, 0, bytes, true)
}

#[inline(always)]
pub fn reg_line_from_bytes(bytes: &[u8]) -> RegLineSlice {
    reg_line_from_bytes_inner(0, 0, 0, bytes, false)
}

#[inline(always)]
pub fn reg_line_from_opt_bytes(s: Option<&[u8]>) -> RegLineSlice {
    match s {
        Some(s) => reg_line_from_bytes(s),
        None => REG_LINE_NULL,
    }
}

#[derive(Clone)]
pub struct Regmatch {
    pub regprog: RegprogPtr,
    pub startp: [RegLineSlice; NSUBEXP],
    pub endp: [RegLineSlice; NSUBEXP],
    pub rm_matchcol: Colnr,
    pub rm_ic: bool,
}

impl Regmatch {
    pub const fn new() -> Self {
        Self {
            regprog: RegprogPtr::NULL,
            startp: [REG_LINE_NULL; NSUBEXP],
            endp: [REG_LINE_NULL; NSUBEXP],
            rm_matchcol: 0,
            rm_ic: false,
        }
    }

    #[inline(always)]
    pub fn span_len(&self, idx: usize) -> usize {
        self.endp[idx].offset_from(self.startp[idx])
    }

    #[inline(always)]
    pub fn span_bytes(&self, idx: usize) -> Vec<u8> {
        self.startp[idx].with_span(self.endp[idx], <[u8]>::to_vec)
    }

    #[inline(always)]
    pub fn start_offset(&self, idx: usize, base: &[u8]) -> usize {
        self.startp[idx]
            .addr()
            .saturating_sub(base.as_ptr() as usize)
    }

    #[inline(always)]
    pub fn end_offset(&self, idx: usize, base: &[u8]) -> usize {
        self.endp[idx].addr().saturating_sub(base.as_ptr() as usize)
    }

    #[inline(always)]
    pub fn set_prog(&mut self, prog: Option<Box<Regprog>>) {
        self.regprog = RegprogPtr::from_box(prog);
    }

    #[inline(always)]
    pub fn borrow_prog(&mut self, prog: Option<&Regprog>) {
        self.regprog = RegprogPtr::from_ref(prog);
    }

    #[inline(always)]
    pub fn free_prog(&mut self) {
        self.regprog = RegprogPtr::NULL;
    }
}

impl Default for Regmatch {
    #[inline(always)]
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Default)]
pub struct RegExtmatch {
    pub matches: [Option<std::ffi::CString>; NSUBEXP],
}

#[inline(always)]
pub(super) fn cstring_from_bytes(bytes: &[u8]) -> Option<std::ffi::CString> {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    std::ffi::CString::new(&bytes[..end]).ok()
}

#[derive(Clone)]
pub(super) struct BtRegprog {
    pub regflags: u32,
    pub regstart: i32,
    pub regstart_class: i16,
    pub reganch: u8,
    pub regmust_off: Option<usize>,
    pub regmlen: i32,
    pub reghasz: u8,
    pub program: Vec<u8>,
}

#[derive(Clone, Copy)]
pub(super) enum NfaOutSlot {
    Out(usize),
    Out1(usize),
}

impl NfaOutSlot {
    #[inline(always)]
    pub(super) fn set(self, states: &mut [NfaState], target: Option<usize>) {
        match self {
            Self::Out(idx) => states[idx].out = target,
            Self::Out1(idx) => states[idx].out1 = target,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct NfaState {
    pub c: i32,
    pub out: Option<usize>,
    pub out1: Option<usize>,
    pub val: i32,
}

impl NfaState {
    pub(super) const fn new() -> Self {
        Self {
            c: 0,
            out: None,
            out1: None,
            val: 0,
        }
    }
}

impl Default for NfaState {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone)]
pub(super) struct NfaRegprog {
    pub regflags: u32,
    pub re_engine: u32,
    pub start: Option<usize>,
    pub reganch: bool,
    pub regstart: i32,
    pub match_text: Option<std::ffi::CString>,
    pub has_zend: bool,
    pub has_backref: bool,
    pub reghasz: i32,
    pub pattern: std::ffi::CString,
    pub nsubexp: i32,
    pub nstate: i32,
    pub state: Vec<NfaState>,
}

#[derive(Clone, Copy)]
pub(super) struct RegPos {
    pub ptr: RegLineSlice,
    pub pos: Lpos,
}

impl RegPos {
    pub(super) const fn new() -> Self {
        Self {
            ptr: REG_LINE_NULL,
            pos: Lpos::new(),
        }
    }

    #[inline(always)]
    pub(super) const fn from_pos(pos: Lpos) -> Self {
        Self {
            ptr: REG_LINE_NULL,
            pos,
        }
    }

    #[inline(always)]
    pub(super) const fn pos(self) -> Lpos {
        self.pos
    }

    #[inline(always)]
    pub(super) const fn pos_mut(&mut self) -> &mut Lpos {
        &mut self.pos
    }
}

impl Default for RegPos {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Regsave {
    pub rs_u: RegPos,
    pub rs_len: i32,
}

impl Regsave {
    pub(super) const fn new() -> Self {
        Self {
            rs_u: RegPos::new(),
            rs_len: 0,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct SaveSe {
    pub se_u: RegPos,
}

impl SaveSe {
    pub(super) const fn new() -> Self {
        Self {
            se_u: RegPos::new(),
        }
    }
}

pub(super) type Regstate = i32;
pub(super) const RS_NOPEN: Regstate = 0;
pub(super) const RS_MOPEN: Regstate = 1;
pub(super) const RS_MCLOSE: Regstate = 2;
pub(super) const RS_ZOPEN: Regstate = 3;
pub(super) const RS_ZCLOSE: Regstate = 4;
pub(super) const RS_BRANCH: Regstate = 5;
pub(super) const RS_BRCPLX_MORE: Regstate = 6;
pub(super) const RS_BRCPLX_LONG: Regstate = 7;
pub(super) const RS_BRCPLX_SHORT: Regstate = 8;
pub(super) const RS_NOMATCH: Regstate = 9;
pub(super) const RS_BEHIND1: Regstate = 10;
pub(super) const RS_BEHIND2: Regstate = 11;
pub(super) const RS_STAR_LONG: Regstate = 12;
pub(super) const RS_STAR_SHORT: Regstate = 13;

#[derive(Clone, Copy)]
pub(super) enum RegItemSave {
    Se(SaveSe),
    Reg(Regsave),
}

impl RegItemSave {
    pub(super) const fn new() -> Self {
        Self::Se(SaveSe::new())
    }

    #[inline(always)]
    pub(super) fn sesave(&self) -> &SaveSe {
        match self {
            Self::Se(s) => s,
            Self::Reg(_) => unreachable!(),
        }
    }

    #[inline(always)]
    pub(super) fn sesave_mut(&mut self) -> &mut SaveSe {
        if !matches!(*self, Self::Se(_)) {
            *self = Self::Se(SaveSe::new());
        }
        match self {
            Self::Se(s) => s,
            Self::Reg(_) => unreachable!(),
        }
    }

    #[inline(always)]
    pub(super) fn regsave(&self) -> &Regsave {
        match self {
            Self::Reg(r) => r,
            Self::Se(_) => unreachable!(),
        }
    }

    #[inline(always)]
    pub(super) fn regsave_mut(&mut self) -> &mut Regsave {
        if !matches!(*self, Self::Reg(_)) {
            *self = Self::Reg(Regsave::new());
        }
        match self {
            Self::Reg(r) => r,
            Self::Se(_) => unreachable!(),
        }
    }
}

impl Default for RegItemSave {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy)]
pub(super) struct Regitem {
    pub rs_state: Regstate,
    pub rs_no: i16,
    pub rs_scan: Option<usize>,
    pub rs_un: RegItemSave,
}

impl Regitem {
    pub(super) const fn new() -> Self {
        Self {
            rs_state: 0,
            rs_no: 0,
            rs_scan: None,
            rs_un: RegItemSave::new(),
        }
    }
}

impl Default for Regitem {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Regbehind {
    pub save_after: Regsave,
    pub save_behind: Regsave,
    pub save_need_clear_subexpr: bool,
    pub save_start: [SaveSe; NSUBEXP],
    pub save_end: [SaveSe; NSUBEXP],
}

pub(super) struct FragOut {
    inline: [NfaOutSlot; 2],
    len: usize,
    overflow: Vec<NfaOutSlot>,
}

impl FragOut {
    #[inline(always)]
    pub(super) const fn new() -> Self {
        Self {
            inline: [NfaOutSlot::Out(0); 2],
            len: 0,
            overflow: Vec::new(),
        }
    }

    #[inline(always)]
    pub(super) const fn from_one(slot: NfaOutSlot) -> Self {
        Self {
            inline: [slot, NfaOutSlot::Out(0)],
            len: 1,
            overflow: Vec::new(),
        }
    }

    #[inline(always)]
    pub(super) const fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[inline(always)]
    pub(super) fn push(&mut self, slot: NfaOutSlot) {
        if self.len < 2 {
            self.inline[self.len] = slot;
        } else {
            self.overflow.push(slot);
        }
        self.len += 1;
    }

    #[inline(always)]
    pub(super) fn extend(&mut self, other: Self) {
        for &slot in &other.inline[..other.len.min(2)] {
            self.push(slot);
        }
        if !other.overflow.is_empty() {
            if self.len < 2 {
                for slot in other.overflow {
                    self.push(slot);
                }
            } else {
                self.len += other.overflow.len();
                self.overflow.extend(other.overflow);
            }
        }
    }

    #[inline(always)]
    pub(super) fn patch(self, states: &mut [NfaState], target: Option<usize>) {
        for &slot in &self.inline[..self.len.min(2)] {
            slot.set(states, target);
        }
        for slot in self.overflow {
            slot.set(states, target);
        }
    }
}

pub(super) struct Frag {
    pub start: Option<usize>,
    pub out: FragOut,
}

impl Frag {
    pub(super) const fn new() -> Self {
        Self {
            start: None,
            out: FragOut::new(),
        }
    }
}

impl Default for Frag {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct MultiPos {
    pub start_lnum: Linenr,
    pub end_lnum: Linenr,
    pub start_col: Colnr,
    pub end_col: Colnr,
}

impl MultiPos {
    #[inline(always)]
    pub(super) const fn new() -> Self {
        Self {
            start_lnum: 0,
            end_lnum: 0,
            start_col: 0,
            end_col: 0,
        }
    }

    #[inline(always)]
    pub(super) const fn empty() -> Self {
        Self {
            start_lnum: -1,
            end_lnum: -1,
            start_col: -1,
            end_col: -1,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Regsub {
    pub in_use: i32,
    pub orig_start_col: Colnr,
    pub list: [MultiPos; NSUBEXP],
}

impl Regsub {
    #[inline(always)]
    pub(super) const fn new() -> Self {
        Self {
            in_use: 0,
            orig_start_col: 0,
            list: [MultiPos::new(); NSUBEXP],
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Regsubs {
    pub norm: Regsub,
    pub synt: Regsub,
}

impl Regsubs {
    #[inline(always)]
    pub(super) const fn new() -> Self {
        Self {
            norm: Regsub::new(),
            synt: Regsub::new(),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct NfaPim {
    pub result: i32,
    pub state: Option<usize>,
    pub subs: Regsubs,
    pub end: RegPos,
}

impl NfaPim {
    #[inline(always)]
    pub(super) const fn new() -> Self {
        Self {
            result: 0,
            state: None,
            subs: Regsubs::new(),
            end: RegPos::new(),
        }
    }
}

impl Default for NfaPim {
    #[inline(always)]
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy)]
pub(super) struct NfaThread {
    pub state: Option<usize>,
    pub count: i32,
    pub pim: NfaPim,
    pub subs: Regsubs,
}

impl NfaThread {
    #[inline(always)]
    pub(super) const fn new() -> Self {
        Self {
            state: None,
            count: 0,
            pim: NfaPim::new(),
            subs: Regsubs::new(),
        }
    }
}

impl Default for NfaThread {
    fn default() -> Self {
        Self::new()
    }
}

pub(super) struct NfaList {
    pub t: Vec<NfaThread>,
    pub n: i32,
    pub id: i32,
    pub has_pim: bool,
}

#[derive(Clone, Copy)]
enum CaseConv {
    Upper,
    Lower,
}

impl CaseConv {
    #[inline(always)]
    fn apply(self, c: i32) -> i32 {
        match self {
            Self::Upper => mb_toupper(c),
            Self::Lower => mb_tolower(c),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct ParseState {
    pub regparse_off: usize,
    pub prevchr_len: i32,
    pub curchr: i32,
    pub prevchr: i32,
    pub prevprevchr: i32,
    pub nextchr: i32,
    pub at_start: i32,
    pub prev_at_start: i32,
    pub regnpar: i32,
}

impl ParseState {
    pub(super) const fn new() -> Self {
        Self {
            regparse_off: 0,
            prevchr_len: 0,
            curchr: 0,
            prevchr: 0,
            prevprevchr: 0,
            nextchr: 0,
            at_start: 0,
            prev_at_start: 0,
            regnpar: 0,
        }
    }
}

impl Default for ParseState {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone)]
pub(super) struct Regexec {
    pub has_match: bool,
    pub has_mmatch: bool,
    pub bt_magic_wrong: bool,
    pub rm_startp: [RegLineSlice; NSUBEXP],
    pub rm_endp: [RegLineSlice; NSUBEXP],
    pub rm_matchcol: Colnr,
    pub rmm_startpos: [Lpos; NSUBEXP],
    pub rmm_endpos: [Lpos; NSUBEXP],
    pub rmm_matchcol: Colnr,
    pub reg_win: crate::globals::WinPtr,
    pub reg_win_cursor: Option<crate::cursor::CursorPos>,
    pub reg_buf: crate::globals::BufPtr,
    pub reg_firstlnum: Linenr,
    pub reg_maxline: Linenr,
    pub reg_line_lbr: bool,
    pub lnum: Linenr,
    pub line: RegLineSlice,
    pub input: RegLineSlice,
    pub need_clear_subexpr: bool,
    pub need_clear_zsubexpr: bool,
    pub reg_ic: bool,
    pub reg_icombine: bool,
    pub reg_nobreak: bool,
    pub reg_maxcol: Colnr,
    pub nfa_has_zend: bool,
    pub nfa_has_backref: bool,
    pub nfa_nsubexpr: i32,
    pub nfa_listid: i32,
    pub nfa_alt_listid: i32,
    pub nfa_has_zsubexpr: bool,
}

impl Regexec {
    pub(super) const fn new() -> Self {
        Self {
            has_match: false,
            has_mmatch: false,
            bt_magic_wrong: false,
            rm_startp: [REG_LINE_NULL; NSUBEXP],
            rm_endp: [REG_LINE_NULL; NSUBEXP],
            rm_matchcol: 0,
            rmm_startpos: [Lpos::new(); NSUBEXP],
            rmm_endpos: [Lpos::new(); NSUBEXP],
            rmm_matchcol: 0,
            reg_win: crate::globals::WinPtr::NULL,
            reg_win_cursor: None,
            reg_buf: crate::globals::BufPtr::NULL,
            reg_firstlnum: 0,
            reg_maxline: 0,
            reg_line_lbr: false,
            lnum: 0,
            line: REG_LINE_NULL,
            input: REG_LINE_NULL,
            need_clear_subexpr: false,
            need_clear_zsubexpr: false,
            reg_ic: false,
            reg_icombine: false,
            reg_nobreak: false,
            reg_maxcol: 0,
            nfa_has_zend: false,
            nfa_has_backref: false,
            nfa_nsubexpr: 0,
            nfa_listid: 0,
            nfa_alt_listid: 0,
            nfa_has_zsubexpr: false,
        }
    }
}

impl Default for Regexec {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy)]
pub(super) struct Regsubmatch {
    pub sm_has_match: bool,
    pub sm_startp: [RegLineSlice; NSUBEXP],
    pub sm_endp: [RegLineSlice; NSUBEXP],
    pub sm_startpos: [Lpos; NSUBEXP],
    pub sm_endpos: [Lpos; NSUBEXP],
    pub sm_firstlnum: Linenr,
    pub sm_maxline: Linenr,
    pub sm_line_lbr: i32,
}

impl Regsubmatch {
    pub(super) const fn new() -> Self {
        Self {
            sm_has_match: false,
            sm_startp: [REG_LINE_NULL; NSUBEXP],
            sm_endp: [REG_LINE_NULL; NSUBEXP],
            sm_startpos: [Lpos::new(); NSUBEXP],
            sm_endpos: [Lpos::new(); NSUBEXP],
            sm_firstlnum: 0,
            sm_maxline: 0,
            sm_line_lbr: 0,
        }
    }
}

impl Default for Regsubmatch {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy)]
struct Decomp {
    a: i32,
    b: i32,
    c: i32,
}

static DECOMP_TABLE: [Decomp; 0xfb4f - 0xfb20 + 1] = [
    Decomp {
        a: 0x5e2,
        b: 0,
        c: 0,
    }, // 0xfb20       alt ayin
    Decomp {
        a: 0x5d0,
        b: 0,
        c: 0,
    }, // 0xfb21       alt alef
    Decomp {
        a: 0x5d3,
        b: 0,
        c: 0,
    }, // 0xfb22       alt dalet
    Decomp {
        a: 0x5d4,
        b: 0,
        c: 0,
    }, // 0xfb23       alt he
    Decomp {
        a: 0x5db,
        b: 0,
        c: 0,
    }, // 0xfb24       alt kaf
    Decomp {
        a: 0x5dc,
        b: 0,
        c: 0,
    }, // 0xfb25       alt lamed
    Decomp {
        a: 0x5dd,
        b: 0,
        c: 0,
    }, // 0xfb26       alt mem-sofit
    Decomp {
        a: 0x5e8,
        b: 0,
        c: 0,
    }, // 0xfb27       alt resh
    Decomp {
        a: 0x5ea,
        b: 0,
        c: 0,
    }, // 0xfb28       alt tav
    Decomp {
        a: b'+' as i32,
        b: 0,
        c: 0,
    }, // 0xfb29       alt plus
    Decomp {
        a: 0x5e9,
        b: 0x5c1,
        c: 0,
    }, // 0xfb2a       shin+shin-dot
    Decomp {
        a: 0x5e9,
        b: 0x5c2,
        c: 0,
    }, // 0xfb2b       shin+sin-dot
    Decomp {
        a: 0x5e9,
        b: 0x5c1,
        c: 0x5bc,
    }, // 0xfb2c       shin+shin-dot+dagesh
    Decomp {
        a: 0x5e9,
        b: 0x5c2,
        c: 0x5bc,
    }, // 0xfb2d       shin+sin-dot+dagesh
    Decomp {
        a: 0x5d0,
        b: 0x5b7,
        c: 0,
    }, // 0xfb2e       alef+patah
    Decomp {
        a: 0x5d0,
        b: 0x5b8,
        c: 0,
    }, // 0xfb2f       alef+qamats
    Decomp {
        a: 0x5d0,
        b: 0x5b4,
        c: 0,
    }, // 0xfb30       alef+hiriq
    Decomp {
        a: 0x5d1,
        b: 0x5bc,
        c: 0,
    }, // 0xfb31       bet+dagesh
    Decomp {
        a: 0x5d2,
        b: 0x5bc,
        c: 0,
    }, // 0xfb32       gimel+dagesh
    Decomp {
        a: 0x5d3,
        b: 0x5bc,
        c: 0,
    }, // 0xfb33       dalet+dagesh
    Decomp {
        a: 0x5d4,
        b: 0x5bc,
        c: 0,
    }, // 0xfb34       he+dagesh
    Decomp {
        a: 0x5d5,
        b: 0x5bc,
        c: 0,
    }, // 0xfb35       vav+dagesh
    Decomp {
        a: 0x5d6,
        b: 0x5bc,
        c: 0,
    }, // 0xfb36       zayin+dagesh
    Decomp {
        a: 0xfb37,
        b: 0,
        c: 0,
    }, // 0xfb37 -- UNUSED
    Decomp {
        a: 0x5d8,
        b: 0x5bc,
        c: 0,
    }, // 0xfb38       tet+dagesh
    Decomp {
        a: 0x5d9,
        b: 0x5bc,
        c: 0,
    }, // 0xfb39       yud+dagesh
    Decomp {
        a: 0x5da,
        b: 0x5bc,
        c: 0,
    }, // 0xfb3a       kaf sofit+dagesh
    Decomp {
        a: 0x5db,
        b: 0x5bc,
        c: 0,
    }, // 0xfb3b       kaf+dagesh
    Decomp {
        a: 0x5dc,
        b: 0x5bc,
        c: 0,
    }, // 0xfb3c       lamed+dagesh
    Decomp {
        a: 0xfb3d,
        b: 0,
        c: 0,
    }, // 0xfb3d -- UNUSED
    Decomp {
        a: 0x5de,
        b: 0x5bc,
        c: 0,
    }, // 0xfb3e       mem+dagesh
    Decomp {
        a: 0xfb3f,
        b: 0,
        c: 0,
    }, // 0xfb3f -- UNUSED
    Decomp {
        a: 0x5e0,
        b: 0x5bc,
        c: 0,
    }, // 0xfb40       nun+dagesh
    Decomp {
        a: 0x5e1,
        b: 0x5bc,
        c: 0,
    }, // 0xfb41       samech+dagesh
    Decomp {
        a: 0xfb42,
        b: 0,
        c: 0,
    }, // 0xfb42 -- UNUSED
    Decomp {
        a: 0x5e3,
        b: 0x5bc,
        c: 0,
    }, // 0xfb43       pe sofit+dagesh
    Decomp {
        a: 0x5e4,
        b: 0x5bc,
        c: 0,
    }, // 0xfb44       pe+dagesh
    Decomp {
        a: 0xfb45,
        b: 0,
        c: 0,
    }, // 0xfb45 -- UNUSED
    Decomp {
        a: 0x5e6,
        b: 0x5bc,
        c: 0,
    }, // 0xfb46       tsadi+dagesh
    Decomp {
        a: 0x5e7,
        b: 0x5bc,
        c: 0,
    }, // 0xfb47       qof+dagesh
    Decomp {
        a: 0x5e8,
        b: 0x5bc,
        c: 0,
    }, // 0xfb48       resh+dagesh
    Decomp {
        a: 0x5e9,
        b: 0x5bc,
        c: 0,
    }, // 0xfb49       shin+dagesh
    Decomp {
        a: 0x5ea,
        b: 0x5bc,
        c: 0,
    }, // 0xfb4a       tav+dagesh
    Decomp {
        a: 0x5d5,
        b: 0x5b9,
        c: 0,
    }, // 0xfb4b       vav+holam
    Decomp {
        a: 0x5d1,
        b: 0x5bf,
        c: 0,
    }, // 0xfb4c       bet+rafe
    Decomp {
        a: 0x5db,
        b: 0x5bf,
        c: 0,
    }, // 0xfb4d       kaf+rafe
    Decomp {
        a: 0x5e4,
        b: 0x5bf,
        c: 0,
    }, // 0xfb4e       pe+rafe
    Decomp {
        a: 0x5d0,
        b: 0x5dc,
        c: 0,
    }, // 0xfb4f       alef-lamed
];

struct RegLineSlots {
    line_slots: [Vec<u8>; REG_LINE_SLOTS],
    line_slot_addrs: [usize; REG_LINE_SLOTS],
    line_slot_gens: [u64; REG_LINE_SLOTS],
    line_slot_fnums: [i32; REG_LINE_SLOTS],
    line_slot_ticks: [u64; REG_LINE_SLOTS],
    line_slot_lnums: [Linenr; REG_LINE_SLOTS],
    cur_line_slot: usize,
    cur_gen: u64,
}

impl RegLineSlots {
    const fn new() -> Self {
        Self {
            line_slots: [const { Vec::new() }; REG_LINE_SLOTS],
            line_slot_addrs: [0; REG_LINE_SLOTS],
            line_slot_gens: [0; REG_LINE_SLOTS],
            line_slot_fnums: [0; REG_LINE_SLOTS],
            line_slot_ticks: [0; REG_LINE_SLOTS],
            line_slot_lnums: [0; REG_LINE_SLOTS],
            cur_line_slot: 0,
            cur_gen: 1,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct RegLineChunk {
    slot: u8,
    len: u8,
    base: u32,
    buf: [u8; 72],
}

impl RegLineChunk {
    const fn new() -> Self {
        Self {
            slot: u8::MAX,
            len: 0,
            base: 0,
            buf: [0; 72],
        }
    }
}

pub(super) struct RegexecState {
    pub has_match: std::cell::Cell<bool>,
    pub has_mmatch: std::cell::Cell<bool>,
    pub bt_magic_wrong: std::cell::Cell<bool>,
    pub rm_startp: [std::cell::Cell<RegLineSlice>; NSUBEXP],
    pub rm_endp: [std::cell::Cell<RegLineSlice>; NSUBEXP],
    pub rm_matchcol: std::cell::Cell<Colnr>,
    pub rmm_startpos: [std::cell::Cell<Lpos>; NSUBEXP],
    pub rmm_endpos: [std::cell::Cell<Lpos>; NSUBEXP],
    pub rmm_matchcol: std::cell::Cell<Colnr>,
    pub reg_win: crate::globals::CloneCell<crate::globals::WinPtr>,
    pub reg_win_cursor: std::cell::Cell<Option<crate::cursor::CursorPos>>,
    reg_buf: crate::globals::CloneCell<crate::globals::BufPtr>,
    pub reg_chartab: std::cell::Cell<[u64; 4]>,
    pub reg_firstlnum: std::cell::Cell<Linenr>,
    pub reg_maxline: std::cell::Cell<Linenr>,
    pub reg_line_lbr: std::cell::Cell<bool>,
    pub lnum: std::cell::Cell<Linenr>,
    pub line: std::cell::Cell<RegLineSlice>,
    pub input: std::cell::Cell<RegLineSlice>,
    pub chunk: std::cell::Cell<RegLineChunk>,
    pub cached_lines: std::cell::Cell<[(Linenr, RegLineSlice); 2]>,
    pub need_clear_subexpr: std::cell::Cell<bool>,
    pub need_clear_zsubexpr: std::cell::Cell<bool>,
    pub reg_ic: std::cell::Cell<bool>,
    pub reg_icombine: std::cell::Cell<bool>,
    pub reg_nobreak: std::cell::Cell<bool>,
    pub reg_maxcol: std::cell::Cell<Colnr>,
    pub nfa_has_zend: std::cell::Cell<bool>,
    pub nfa_has_backref: std::cell::Cell<bool>,
    pub nfa_nsubexpr: std::cell::Cell<i32>,
    pub nfa_listid: std::cell::Cell<i32>,
    pub nfa_alt_listid: std::cell::Cell<i32>,
    pub nfa_has_zsubexpr: std::cell::Cell<bool>,
}

impl RegexecState {
    const fn new() -> Self {
        Self {
            has_match: std::cell::Cell::new(false),
            has_mmatch: std::cell::Cell::new(false),
            bt_magic_wrong: std::cell::Cell::new(false),
            rm_startp: [const { std::cell::Cell::new(REG_LINE_NULL) }; NSUBEXP],
            rm_endp: [const { std::cell::Cell::new(REG_LINE_NULL) }; NSUBEXP],
            rm_matchcol: std::cell::Cell::new(0),
            rmm_startpos: [const { std::cell::Cell::new(Lpos::new()) }; NSUBEXP],
            rmm_endpos: [const { std::cell::Cell::new(Lpos::new()) }; NSUBEXP],
            rmm_matchcol: std::cell::Cell::new(0),
            reg_win: crate::globals::CloneCell::new(crate::globals::WinPtr::NULL),
            reg_win_cursor: std::cell::Cell::new(None),
            reg_buf: crate::globals::CloneCell::new(crate::globals::BufPtr::NULL),
            reg_chartab: std::cell::Cell::new([0; 4]),
            reg_firstlnum: std::cell::Cell::new(0),
            reg_maxline: std::cell::Cell::new(0),
            reg_line_lbr: std::cell::Cell::new(false),
            lnum: std::cell::Cell::new(0),
            line: std::cell::Cell::new(REG_LINE_NULL),
            input: std::cell::Cell::new(REG_LINE_NULL),
            chunk: std::cell::Cell::new(RegLineChunk::new()),
            cached_lines: std::cell::Cell::new([(Linenr::MIN, REG_LINE_NULL); 2]),
            need_clear_subexpr: std::cell::Cell::new(false),
            need_clear_zsubexpr: std::cell::Cell::new(false),
            reg_ic: std::cell::Cell::new(false),
            reg_icombine: std::cell::Cell::new(false),
            reg_nobreak: std::cell::Cell::new(false),
            reg_maxcol: std::cell::Cell::new(0),
            nfa_has_zend: std::cell::Cell::new(false),
            nfa_has_backref: std::cell::Cell::new(false),
            nfa_nsubexpr: std::cell::Cell::new(0),
            nfa_listid: std::cell::Cell::new(0),
            nfa_alt_listid: std::cell::Cell::new(0),
            nfa_has_zsubexpr: std::cell::Cell::new(false),
        }
    }

    #[inline(always)]
    pub fn startp_arr(&self) -> [RegLineSlice; NSUBEXP] {
        std::array::from_fn(|i| self.rm_startp[i].get())
    }

    #[inline(always)]
    pub fn endp_arr(&self) -> [RegLineSlice; NSUBEXP] {
        std::array::from_fn(|i| self.rm_endp[i].get())
    }

    #[inline(always)]
    pub fn startpos_arr(&self) -> [Lpos; NSUBEXP] {
        std::array::from_fn(|i| self.rmm_startpos[i].get())
    }

    #[inline(always)]
    pub fn endpos_arr(&self) -> [Lpos; NSUBEXP] {
        std::array::from_fn(|i| self.rmm_endpos[i].get())
    }

    #[inline(always)]
    pub fn init_match(&self, rmp: &Regmatch) {
        self.has_match.set(true);
        self.has_mmatch.set(false);
        self.rm_matchcol.set(rmp.rm_matchcol);
        self.cached_lines.set([(Linenr::MIN, REG_LINE_NULL); 2]);
    }

    #[inline(always)]
    pub fn load_match(&self, rmp: &Regmatch) {
        self.has_match.set(true);
        self.has_mmatch.set(false);
        for i in 0..NSUBEXP {
            self.rm_startp[i].set(rmp.startp[i]);
            self.rm_endp[i].set(rmp.endp[i]);
        }
        self.rm_matchcol.set(rmp.rm_matchcol);
        self.cached_lines.set([(Linenr::MIN, REG_LINE_NULL); 2]);
    }

    #[inline(always)]
    pub fn save_match(&self, rmp: &mut Regmatch) {
        for i in 0..NSUBEXP {
            rmp.startp[i] = self.rm_startp[i].get();
            rmp.endp[i] = self.rm_endp[i].get();
        }
        rmp.rm_matchcol = self.rm_matchcol.get();
    }

    #[inline(always)]
    pub fn init_mmatch(&self, rmp: &Regmmatch) {
        self.has_match.set(false);
        self.has_mmatch.set(true);
        self.rmm_matchcol.set(rmp.rmm_matchcol);
        self.cached_lines.set([(Linenr::MIN, REG_LINE_NULL); 2]);
    }

    #[inline(always)]
    pub fn load_mmatch(&self, rmp: &Regmmatch) {
        self.has_match.set(false);
        self.has_mmatch.set(true);
        for i in 0..NSUBEXP {
            self.rmm_startpos[i].set(rmp.startpos[i]);
            self.rmm_endpos[i].set(rmp.endpos[i]);
        }
        self.rmm_matchcol.set(rmp.rmm_matchcol);
        self.cached_lines.set([(Linenr::MIN, REG_LINE_NULL); 2]);
    }

    #[inline(always)]
    pub fn save_mmatch(&self, rmp: &mut Regmmatch) {
        for i in 0..NSUBEXP {
            rmp.startpos[i] = self.rmm_startpos[i].get();
            rmp.endpos[i] = self.rmm_endpos[i].get();
        }
        rmp.rmm_matchcol = self.rmm_matchcol.get();
    }

    pub(super) fn snapshot(&self) -> Regexec {
        Regexec {
            has_match: self.has_match.get(),
            has_mmatch: self.has_mmatch.get(),
            bt_magic_wrong: self.bt_magic_wrong.get(),
            rm_startp: self.startp_arr(),
            rm_endp: self.endp_arr(),
            rm_matchcol: self.rm_matchcol.get(),
            rmm_startpos: self.startpos_arr(),
            rmm_endpos: self.endpos_arr(),
            rmm_matchcol: self.rmm_matchcol.get(),
            reg_win: self.reg_win.get(),
            reg_win_cursor: self.reg_win_cursor.get(),
            reg_buf: self.reg_buf.get(),
            reg_firstlnum: self.reg_firstlnum.get(),
            reg_maxline: self.reg_maxline.get(),
            reg_line_lbr: self.reg_line_lbr.get(),
            lnum: self.lnum.get(),
            line: self.line.get(),
            input: self.input.get(),
            need_clear_subexpr: self.need_clear_subexpr.get(),
            need_clear_zsubexpr: self.need_clear_zsubexpr.get(),
            reg_ic: self.reg_ic.get(),
            reg_icombine: self.reg_icombine.get(),
            reg_nobreak: self.reg_nobreak.get(),
            reg_maxcol: self.reg_maxcol.get(),
            nfa_has_zend: self.nfa_has_zend.get(),
            nfa_has_backref: self.nfa_has_backref.get(),
            nfa_nsubexpr: self.nfa_nsubexpr.get(),
            nfa_listid: self.nfa_listid.get(),
            nfa_alt_listid: self.nfa_alt_listid.get(),
            nfa_has_zsubexpr: self.nfa_has_zsubexpr.get(),
        }
    }

    pub(super) fn restore(&self, snap: &Regexec) {
        self.has_match.set(snap.has_match);
        self.has_mmatch.set(snap.has_mmatch);
        self.bt_magic_wrong.set(snap.bt_magic_wrong);
        for i in 0..NSUBEXP {
            self.rm_startp[i].set(snap.rm_startp[i]);
            self.rm_endp[i].set(snap.rm_endp[i]);
            self.rmm_startpos[i].set(snap.rmm_startpos[i]);
            self.rmm_endpos[i].set(snap.rmm_endpos[i]);
        }
        self.rm_matchcol.set(snap.rm_matchcol);
        self.rmm_matchcol.set(snap.rmm_matchcol);
        self.reg_win.set(snap.reg_win.clone());
        self.reg_win_cursor.set(snap.reg_win_cursor);
        self.set_buf(snap.reg_buf.clone());
        self.reg_firstlnum.set(snap.reg_firstlnum);
        self.reg_maxline.set(snap.reg_maxline);
        self.reg_line_lbr.set(snap.reg_line_lbr);
        self.lnum.set(snap.lnum);
        self.line.set(snap.line);
        self.input.set(snap.input);
        self.chunk.set(RegLineChunk::new());
        self.cached_lines.set([(Linenr::MIN, REG_LINE_NULL); 2]);
        self.need_clear_subexpr.set(snap.need_clear_subexpr);
        self.need_clear_zsubexpr.set(snap.need_clear_zsubexpr);
        self.reg_ic.set(snap.reg_ic);
        self.reg_icombine.set(snap.reg_icombine);
        self.reg_nobreak.set(snap.reg_nobreak);
        self.reg_maxcol.set(snap.reg_maxcol);
        self.nfa_has_zend.set(snap.nfa_has_zend);
        self.nfa_has_backref.set(snap.nfa_has_backref);
        self.nfa_nsubexpr.set(snap.nfa_nsubexpr);
        self.nfa_listid.set(snap.nfa_listid);
        self.nfa_alt_listid.set(snap.nfa_alt_listid);
        self.nfa_has_zsubexpr.set(snap.nfa_has_zsubexpr);
    }

    #[inline(always)]
    pub fn set_buf(&self, buf: crate::globals::BufPtr) {
        if !buf.is_null() {
            self.reg_chartab.set(buf.b_chartab.get());
        }
        let same = self.reg_buf.with(|b| *b == buf);
        if !same {
            self.reg_buf.set(buf);
        }
        self.cached_lines.set([(Linenr::MIN, REG_LINE_NULL); 2]);
    }
    #[inline(always)]
    pub fn set_buf_ref(&self, buf: &FileBuf) {
        self.reg_chartab.set(buf.b_chartab.get());
        let same = self
            .reg_buf
            .with(|b| b.opt().is_some_and(|b_ref| std::ptr::eq(b_ref, buf)));
        if !same {
            self.reg_buf.set(crate::globals::BufPtr::from(buf));
        }
        self.cached_lines.set([(Linenr::MIN, REG_LINE_NULL); 2]);
    }
    #[inline(always)]
    pub fn buf(&self) -> crate::globals::BufPtr {
        self.reg_buf.get()
    }
    #[inline(always)]
    pub fn with_buf<R>(&self, f: impl FnOnce(&FileBuf) -> R) -> R {
        self.reg_buf.with(|b| f(b))
    }
    #[inline(always)]
    pub fn win(&self) -> crate::globals::WinPtr {
        self.reg_win.get()
    }
    #[inline(always)]
    pub fn win_cursor(&self) -> Option<crate::cursor::CursorPos> {
        self.reg_win_cursor.get()
    }
    #[inline(always)]
    pub fn buf_chartab(&self) -> [u64; 4] {
        self.reg_chartab.get()
    }
    #[inline(always)]
    pub fn set_line(&self, line: RegLineSlice) {
        self.line.set(line);
    }
    #[inline(always)]
    pub fn get_line_slice(&self, lnum: Linenr) -> RegLineSlice {
        let cached = self.cached_lines.get();
        if cached[0].0 == lnum {
            return cached[0].1;
        }
        if cached[1].0 == lnum {
            self.cached_lines.set([cached[1], cached[0]]);
            return cached[1].1;
        }
        let slice = reg_load_line_slice(lnum);
        self.cached_lines.set([(lnum, slice), cached[0]]);
        slice
    }
    #[inline(always)]
    pub fn load_line(&self, lnum: Linenr) {
        self.line.set(self.get_line_slice(lnum));
    }
    #[inline(always)]
    pub fn line_at(&self, off: usize) -> RegLineSlice {
        let line = self.line.get();
        if line.valid == 0 {
            return REG_LINE_NULL;
        }
        if off == 0 {
            return line;
        }
        let c = self.chunk.get();
        let rel = off.wrapping_sub(c.base as usize);
        if c.slot == line.slot && rel < c.len as usize {
            let mut b = [0u8; 8];
            b.copy_from_slice(&c.buf[rel..rel + 8]);
            return RegLineSlice {
                slot: line.slot,
                valid: 8,
                off: off as u32,
                b,
            };
        }
        self.line_at_slow(line.slot, off, c.slot == line.slot && off < c.base as usize)
    }

    #[cold]
    #[inline(never)]
    fn line_at_slow(&self, slot: u8, off: usize, backward: bool) -> RegLineSlice {
        LINE_SLOTS.with(|cell| {
            let slots = cell.borrow();
            let slice = &slots.line_slots[slot as usize];
            let max_off = slice.len().saturating_sub(1);
            let clamped = off.min(max_off);
            let base = if backward {
                clamped.saturating_sub(48)
            } else {
                clamped
            };
            let rem_base = &slice[base..];
            let mut buf = [0u8; 72];
            let copy_len = rem_base.len().min(72);
            buf[..copy_len].copy_from_slice(&rem_base[..copy_len]);
            let len = rem_base.len().min(64) as u8;
            self.chunk.set(RegLineChunk {
                slot,
                len,
                base: base as u32,
                buf,
            });
            let rel = clamped - base;
            let mut b = [0u8; 8];
            b.copy_from_slice(&buf[rel..rel + 8]);
            RegLineSlice {
                slot,
                valid: 8,
                off: clamped as u32,
                b,
            }
        })
    }

    #[inline(always)]
    pub fn advance_input(&self, n: usize) {
        let inp = self.input.get();
        if inp.valid == 0 || n == 0 || inp.b[0] == 0 {
            return;
        }
        if n == 1 && inp.valid > 2 {
            self.input.set(RegLineSlice {
                slot: inp.slot,
                valid: inp.valid - 1,
                off: inp.off + 1,
                b: (u64::from_le_bytes(inp.b) >> 8).to_le_bytes(),
            });
            return;
        }
        if n < 7 && (inp.valid as usize) > n + 1 {
            let mut actual = 0usize;
            while actual < n && inp.b[actual] != 0 {
                actual += 1;
            }
            self.input.set(RegLineSlice {
                slot: inp.slot,
                valid: inp.valid - actual as u8,
                off: inp.off + actual as u32,
                b: (u64::from_le_bytes(inp.b) >> (actual * 8)).to_le_bytes(),
            });
            return;
        }
        self.input.set(self.line_at((inp.off as usize) + n));
    }

    #[inline(always)]
    pub fn prev_char_col(&self, col: Colnr) -> Colnr {
        if col <= 0 {
            return 0;
        }
        let prev = (col as usize) - 1;
        let line = self.line.get();
        let c = self.chunk.get();
        let rel = prev.wrapping_sub(c.base as usize);
        if c.slot == line.slot && rel < c.len as usize && c.buf[rel] < 0x80 {
            return prev as Colnr;
        }
        self.prev_char_col_slow(line.slot, prev)
    }

    #[cold]
    #[inline(never)]
    fn prev_char_col_slow(&self, slot: u8, prev: usize) -> Colnr {
        let _ = self.line_at_slow(slot, prev, true);
        let c = self.chunk.get();
        let rel = prev.wrapping_sub(c.base as usize);
        if c.slot == slot && rel < c.len as usize && c.buf[rel] < 0x80 {
            return prev as Colnr;
        }
        LINE_SLOTS.with(|cell| {
            let slots = cell.borrow();
            let slice = &slots.line_slots[slot as usize];
            let max_off = slice.len().saturating_sub(1);
            let clamped = prev.min(max_off);
            let head_off = crate::mbyte::utf_head_off_slice(slice, clamped) as usize;
            clamped.saturating_sub(head_off) as Colnr
        })
    }

    #[inline(always)]
    pub fn input_col(&self) -> Colnr {
        self.input.get().off() as Colnr
    }
    #[inline(always)]
    pub fn input_off(&self) -> usize {
        self.input.get().off()
    }
}

pub(super) struct RegexpState {
    pub(super) rex: RegexecState,
    pub(super) regparse_off: std::cell::Cell<usize>,
    pub(super) regnpar: std::cell::Cell<i32>,
    pub(super) wants_nfa: std::cell::Cell<bool>,
    pub(super) regnzpar: std::cell::Cell<i32>,
    pub(super) re_has_z: std::cell::Cell<i32>,
    pub(super) regflags: std::cell::Cell<u32>,
    pub(super) had_eol: std::cell::Cell<bool>,
    pub(super) reg_magic: std::cell::Cell<RegMagic>,
    pub(super) reg_string: std::cell::Cell<i32>,
    pub(super) reg_strict: std::cell::Cell<i32>,
    pub(super) curchr: std::cell::Cell<i32>,
    pub(super) prevchr: std::cell::Cell<i32>,
    pub(super) prevprevchr: std::cell::Cell<i32>,
    pub(super) nextchr: std::cell::Cell<i32>,
    pub(super) prevchr_len: std::cell::Cell<i32>,
    pub(super) at_start: std::cell::Cell<i32>,
    pub(super) prev_at_start: std::cell::Cell<i32>,
    pub(super) peekchr_after_slash: std::cell::Cell<i32>,
    pub(super) reg_cpo_lit: std::cell::Cell<i32>,
    pub(super) rex_in_use: std::cell::Cell<bool>,
    pub(super) can_f_submatch: std::cell::Cell<bool>,
    pub(super) rsm: std::cell::Cell<Regsubmatch>,
    pub(super) reg_startzp: [std::cell::Cell<RegLineSlice>; NSUBEXP],
    pub(super) reg_endzp: [std::cell::Cell<RegLineSlice>; NSUBEXP],
    pub(super) reg_startzpos: [std::cell::Cell<Lpos>; NSUBEXP],
    pub(super) reg_endzpos: [std::cell::Cell<Lpos>; NSUBEXP],
    pub(super) regsub_nesting: std::cell::Cell<usize>,
    pub(super) had_endbrace: [std::cell::Cell<u8>; NSUBEXP],
    pub(super) num_complex_braces: std::cell::Cell<i32>,
    pub(super) regsize: std::cell::Cell<i64>,
    pub(super) reg_toolong: std::cell::Cell<i32>,
    pub(super) bt_reg_parse_depth: std::cell::Cell<i32>,
    pub(super) brace_min: [std::cell::Cell<i64>; 10],
    pub(super) brace_max: [std::cell::Cell<i64>; 10],
    pub(super) brace_count: [std::cell::Cell<i32>; 10],
    pub(super) one_exactly: std::cell::Cell<bool>,
    pub(super) behind_pos: std::cell::Cell<Regsave>,
    pub(super) nfa_re_flags: std::cell::Cell<i32>,
    pub(super) nfa_reg_parse_depth: std::cell::Cell<i32>,
    pub(super) nstate: std::cell::Cell<i32>,
    pub(super) istate: std::cell::Cell<i32>,
    pub(super) nfa_endp: std::cell::Cell<Option<SaveSe>>,
    pub(super) nfa_ll_index: std::cell::Cell<usize>,
    pub(super) regexp_engine: std::cell::Cell<i32>,
    pub(super) reg_do_extmatch: std::cell::Cell<i32>,
    pub(super) re_extmatch_in: crate::globals::CloneCell<Option<std::rc::Rc<RegExtmatch>>>,
    pub(super) re_extmatch_out: crate::globals::CloneCell<Option<std::rc::Rc<RegExtmatch>>>,
}

impl RegexpState {
    const fn new() -> Self {
        Self {
            rex: RegexecState::new(),
            regparse_off: std::cell::Cell::new(0),
            regnpar: std::cell::Cell::new(0),
            wants_nfa: std::cell::Cell::new(false),
            regnzpar: std::cell::Cell::new(0),
            re_has_z: std::cell::Cell::new(0),
            regflags: std::cell::Cell::new(0),
            had_eol: std::cell::Cell::new(false),
            reg_magic: std::cell::Cell::new(0),
            reg_string: std::cell::Cell::new(0),
            reg_strict: std::cell::Cell::new(0),
            curchr: std::cell::Cell::new(0),
            prevchr: std::cell::Cell::new(0),
            prevprevchr: std::cell::Cell::new(0),
            nextchr: std::cell::Cell::new(0),
            prevchr_len: std::cell::Cell::new(0),
            at_start: std::cell::Cell::new(0),
            prev_at_start: std::cell::Cell::new(0),
            peekchr_after_slash: std::cell::Cell::new(0),
            reg_cpo_lit: std::cell::Cell::new(0),
            rex_in_use: std::cell::Cell::new(false),
            can_f_submatch: std::cell::Cell::new(false),
            rsm: std::cell::Cell::new(Regsubmatch::new()),
            reg_startzp: [const { std::cell::Cell::new(REG_LINE_NULL) }; NSUBEXP],
            reg_endzp: [const { std::cell::Cell::new(REG_LINE_NULL) }; NSUBEXP],
            reg_startzpos: [const { std::cell::Cell::new(Lpos { lnum: 0, col: 0 }) }; NSUBEXP],
            reg_endzpos: [const { std::cell::Cell::new(Lpos { lnum: 0, col: 0 }) }; NSUBEXP],
            regsub_nesting: std::cell::Cell::new(0),
            had_endbrace: [const { std::cell::Cell::new(0) }; NSUBEXP],
            num_complex_braces: std::cell::Cell::new(0),
            regsize: std::cell::Cell::new(0),
            reg_toolong: std::cell::Cell::new(0),
            bt_reg_parse_depth: std::cell::Cell::new(0),
            brace_min: [const { std::cell::Cell::new(0) }; 10],
            brace_max: [const { std::cell::Cell::new(0) }; 10],
            brace_count: [const { std::cell::Cell::new(0) }; 10],
            one_exactly: std::cell::Cell::new(false),
            behind_pos: std::cell::Cell::new(Regsave::new()),
            nfa_re_flags: std::cell::Cell::new(0),
            nfa_reg_parse_depth: std::cell::Cell::new(0),
            nstate: std::cell::Cell::new(0),
            istate: std::cell::Cell::new(0),
            nfa_endp: std::cell::Cell::new(None),
            nfa_ll_index: std::cell::Cell::new(0),
            regexp_engine: std::cell::Cell::new(0),
            reg_do_extmatch: std::cell::Cell::new(0),
            re_extmatch_in: crate::globals::CloneCell::new(None),
            re_extmatch_out: crate::globals::CloneCell::new(None),
        }
    }
}

#[inline]
pub(crate) fn set_reg_do_extmatch(v: i32) {
    RE_STATE.with(|s| s.reg_do_extmatch.set(v));
}

#[inline]
pub(crate) fn set_re_extmatch_in(v: Option<std::rc::Rc<RegExtmatch>>) {
    RE_STATE.with(|s| s.re_extmatch_in.set(v));
}

#[inline]
pub(crate) fn take_re_extmatch_out() -> Option<std::rc::Rc<RegExtmatch>> {
    RE_STATE.with(|s| s.re_extmatch_out.take())
}

#[inline]
pub(crate) fn clear_re_extmatch_out() {
    RE_STATE.with(|s| s.re_extmatch_out.set(None));
}

struct CachedRegprog {
    expr: Vec<u8>,
    re_flags: i32,
    engine: i32,
    cpo_lit: bool,
    chartab: [u64; 4],
    had_eol: bool,
    prog: Regprog,
}

thread_local! {
    pub(super) static RE_STATE: RegexpState = const { RegexpState::new() };
    static LAST_REGPROG: std::cell::RefCell<Option<CachedRegprog>> = const {
        std::cell::RefCell::new(None)
    };
    pub(super) static REGPARSE_BASE: std::cell::RefCell<Vec<u8>> = const {
        std::cell::RefCell::new(Vec::new())
    };
    static LINE_SLOTS: std::cell::RefCell<RegLineSlots> = const {
        std::cell::RefCell::new(RegLineSlots::new())
    };
    pub(super) static REG_PREV_SUB: std::cell::RefCell<Option<std::ffi::CString>> = const {
        std::cell::RefCell::new(None)
    };
    pub(super) static EVAL_RESULT: [std::cell::RefCell<Option<std::ffi::CString>>; MAX_REGSUB_NESTING] = const {
        [const { std::cell::RefCell::new(None) }; MAX_REGSUB_NESTING]
    };
    pub(super) static POST_VEC: std::cell::RefCell<Vec<i32>> = const {
        std::cell::RefCell::new(Vec::new())
    };
}

#[inline]
pub(super) fn set_regparse_base(s: &[u8]) {
    REGPARSE_BASE.with(|cell| {
        let mut b = cell.borrow_mut();
        b.clear();
        b.extend_from_slice(crate::memory::bytes_until_nul(s));
    });
}

#[derive(Clone, Copy)]
pub(super) struct ReSt;

#[inline(always)]
pub(super) const fn re_st() -> ReSt {
    ReSt
}

impl ReSt {
    #[inline(always)]
    pub fn with_regparse_bytes<R>(self, f: impl FnOnce(&[u8]) -> R) -> R {
        RE_STATE.with(|s| s.with_regparse_bytes(f))
    }
    #[inline(always)]
    pub fn regparse_byte(self) -> u8 {
        RE_STATE.with(RegexpState::regparse_byte)
    }
    #[inline(always)]
    pub fn regparse_byte_at(self, idx: usize) -> u8 {
        RE_STATE.with(|s| s.regparse_byte_at(idx))
    }
    #[inline(always)]
    pub fn regparse_mb_adv(self) {
        RE_STATE.with(RegexpState::regparse_mb_adv);
    }
    #[inline(always)]
    pub fn regparse_prev_char(self) {
        RE_STATE.with(RegexpState::regparse_prev_char);
    }
    #[inline(always)]
    pub fn regparse_get_char_class(self) -> i32 {
        RE_STATE.with(RegexpState::regparse_get_char_class)
    }
    #[inline(always)]
    pub fn regparse_get_equi_class(self) -> i32 {
        RE_STATE.with(RegexpState::regparse_get_equi_class)
    }
    #[inline(always)]
    pub fn regparse_get_coll_element(self) -> i32 {
        RE_STATE.with(RegexpState::regparse_get_coll_element)
    }
}

#[inline(always)]
pub(super) fn reg_prev_sub_ref() -> Option<std::ffi::CString> {
    REG_PREV_SUB.with(|c| c.borrow().clone())
}

use crate::eval::partial_name;
use crate::eval::typval::tv_get_string_buf_chk;
use crate::eval::userfunc::call_func;
use crate::strings::{vim_strchr, vim_strsave_escaped};

#[inline(always)]
pub(super) fn tv_list_ref(l: Option<&TvList>) {
    if let Some(l) = l {
        l.lv_refcount.set(l.lv_refcount.get() + 1);
    }
}

#[inline(always)]
pub(super) const fn magic_fn(x: i32) -> i32 {
    x - 256
}

#[inline(always)]
pub(super) const fn un_magic(x: i32) -> i32 {
    x + 256
}

#[inline(always)]
pub(super) const fn is_magic_fn(x: i32) -> bool {
    x < 0
}

#[inline(always)]
pub(super) const fn no_magic(x: i32) -> i32 {
    if is_magic_fn(x) { un_magic(x) } else { x }
}

#[inline(always)]
pub(super) const fn toggle_magic(x: i32) -> i32 {
    if is_magic_fn(x) {
        un_magic(x)
    } else {
        magic_fn(x)
    }
}

#[inline(always)]
pub(super) fn reg_multi() -> bool {
    !RE_STATE.with(|s| s.rex.has_match.get())
}

/// Return NOT_MULTI if c is not a "multi" operator.
/// Return MULTI_ONE if c is a single "multi" operator.
/// Return MULTI_MULT if c is a multi "multi" operator.
#[inline(always)]
pub(super) fn re_multi_type(c: i32) -> i32 {
    if c == magic_fn(b'@' as i32) || c == magic_fn(b'=' as i32) || c == magic_fn(b'?' as i32) {
        return MULTI_ONE;
    }
    if c == magic_fn(b'*' as i32) || c == magic_fn(b'+' as i32) || c == magic_fn(b'{' as i32) {
        return MULTI_MULT;
    }
    NOT_MULTI
}

/// Translate `\x` to its control character, except `\n`, which is Magic.
#[inline(always)]
pub(super) fn backslash_trans(c: i32) -> i32 {
    match c as u8 {
        b'r' => CAR,
        b't' => TAB,
        b'e' => ESC,
        b'b' => BS,
        _ => c,
    }
}

/// Check for a character class name `[:name:]`. `rem` starts at the `[`.
pub(super) fn get_char_class(rem: &mut &[u8]) -> i32 {
    const CHAR_CLASS_TAB: &[(i32, &[u8])] = &[
        (CLASS_ALNUM, b"alnum:]"),
        (CLASS_ALPHA, b"alpha:]"),
        (CLASS_BACKSPACE, b"backspace:]"),
        (CLASS_BLANK, b"blank:]"),
        (CLASS_CNTRL, b"cntrl:]"),
        (CLASS_DIGIT, b"digit:]"),
        (CLASS_ESCAPE, b"escape:]"),
        (CLASS_FNAME, b"fname:]"),
        (CLASS_GRAPH, b"graph:]"),
        (CLASS_IDENT, b"ident:]"),
        (CLASS_KEYWORD, b"keyword:]"),
        (CLASS_LOWER, b"lower:]"),
        (CLASS_PRINT, b"print:]"),
        (CLASS_PUNCT, b"punct:]"),
        (CLASS_RETURN, b"return:]"),
        (CLASS_SPACE, b"space:]"),
        (CLASS_TAB, b"tab:]"),
        (CLASS_UPPER, b"upper:]"),
        (CLASS_XDIGIT, b"xdigit:]"),
    ];

    let bytes = *rem;
    if bytes.get(1) == Some(&b':')
        && bytes.get(2).is_some_and(u8::is_ascii_lowercase)
        && bytes.get(3).is_some_and(u8::is_ascii_lowercase)
        && bytes.get(4).is_some_and(u8::is_ascii_lowercase)
    {
        let target = &bytes[2..];
        for &(key, pat) in CHAR_CLASS_TAB {
            if let Some(rest) = target.strip_prefix(pat) {
                *rem = rest;
                return key;
            }
        }
    }
    CLASS_NONE
}

pub(super) const RI_CLASS_TAB: [i16; 256] = {
    let mut tab = [0i16; 256];
    let mut i = 0usize;
    while i < 256 {
        let val = if i >= b'0' as usize && i <= b'7' as usize {
            RI_DIGIT + RI_HEX + RI_OCTAL + RI_WORD
        } else if i >= b'8' as usize && i <= b'9' as usize {
            RI_DIGIT + RI_HEX + RI_WORD
        } else if i >= b'a' as usize && i <= b'f' as usize {
            RI_HEX + RI_WORD + RI_HEAD + RI_ALPHA + RI_LOWER
        } else if i >= b'g' as usize && i <= b'z' as usize {
            RI_WORD + RI_HEAD + RI_ALPHA + RI_LOWER
        } else if i >= b'A' as usize && i <= b'F' as usize {
            RI_HEX + RI_WORD + RI_HEAD + RI_ALPHA + RI_UPPER
        } else if i >= b'G' as usize && i <= b'Z' as usize {
            RI_WORD + RI_HEAD + RI_ALPHA + RI_UPPER
        } else if i == b'_' as usize {
            RI_WORD + RI_HEAD
        } else {
            0
        };
        tab[i] = val;
        i += 1;
    }
    tab[b' ' as usize] |= RI_WHITE;
    tab[b'\t' as usize] |= RI_WHITE;
    tab
};

#[inline(always)]
pub(super) fn ri_digit(c: i32) -> bool {
    (0..0x100).contains(&c) && (RI_CLASS_TAB[c as usize] & RI_DIGIT) != 0
}
#[inline(always)]
pub(super) fn ri_hex(c: i32) -> bool {
    (0..0x100).contains(&c) && (RI_CLASS_TAB[c as usize] & RI_HEX) != 0
}
#[inline(always)]
pub(super) fn ri_octal(c: i32) -> bool {
    (0..0x100).contains(&c) && (RI_CLASS_TAB[c as usize] & RI_OCTAL) != 0
}
#[inline(always)]
pub(super) fn ri_word(c: i32) -> bool {
    (0..0x100).contains(&c) && (RI_CLASS_TAB[c as usize] & RI_WORD) != 0
}
#[inline(always)]
pub(super) fn ri_head(c: i32) -> bool {
    (0..0x100).contains(&c) && (RI_CLASS_TAB[c as usize] & RI_HEAD) != 0
}
#[inline(always)]
pub(super) fn ri_alpha(c: i32) -> bool {
    (0..0x100).contains(&c) && (RI_CLASS_TAB[c as usize] & RI_ALPHA) != 0
}
#[inline(always)]
pub(super) fn ri_lower(c: i32) -> bool {
    (0..0x100).contains(&c) && (RI_CLASS_TAB[c as usize] & RI_LOWER) != 0
}
#[inline(always)]
pub(super) fn ri_upper(c: i32) -> bool {
    (0..0x100).contains(&c) && (RI_CLASS_TAB[c as usize] & RI_UPPER) != 0
}

/// Return true if compiled regular expression `prog` can match a line break.
pub fn re_multiline(prog: &Regprog) -> i32 {
    (prog.regflags() & RF_HASNL) as i32
}

/// Check for an equivalence class name `[=a=]`. `rem` starts at the `[`.
pub(super) fn get_equi_class(rem: &mut &[u8]) -> i32 {
    let bytes = *rem;
    if bytes.len() >= 3 && bytes[1] == b'=' {
        let l = crate::mbyte::utfc_slice2len(&bytes[2..]);
        if bytes.get(l + 2..l + 4) == Some(b"=]") {
            let c = crate::mbyte::utf_slice2char(&bytes[2..]);
            *rem = &bytes[l + 4..];
            return c;
        }
    }
    0
}

/// Check for a collating element `[.a.]`. `rem` starts at the `[`.
pub(super) fn get_coll_element(rem: &mut &[u8]) -> i32 {
    let bytes = *rem;
    if bytes.len() >= 3 && bytes[1] == b'.' {
        let l = crate::mbyte::utfc_slice2len(&bytes[2..]);
        if bytes.get(l + 2..l + 4) == Some(b".]") {
            let c = crate::mbyte::utf_slice2char(&bytes[2..]);
            *rem = &bytes[l + 4..];
            return c;
        }
    }
    0
}

pub(super) fn get_cpo_flags() {
    RE_STATE.with(|s| {
        s.reg_cpo_lit
            .set((crate::strings::vim_haschr(&opt_vars().p_cpo.as_cstr(), K_CPO_LITERAL)) as i32)
    });
}

/// Skip over a `[]` range in a byte slice.
pub(super) fn skip_anyof_slice(bytes: &[u8]) -> &[u8] {
    let mut rem = crate::memory::bytes_until_nul(bytes);
    if let Some(rest) = rem.strip_prefix(b"^") {
        rem = rest;
    }
    if matches!(rem.first(), Some(b']' | b'-')) {
        rem = &rem[1..];
    }
    while let Some(&b0) = rem.first() {
        if b0 == b']' {
            break;
        }
        let l = crate::mbyte::utfc_slice2len(rem);
        if l > 1 {
            rem = &rem[l..];
        } else if b0 == b'-' {
            rem = &rem[1..];
            if let Some(&b1) = rem.first()
                && b1 != b']'
            {
                let step = crate::mbyte::utfc_slice2len(rem);
                rem = &rem[step..];
            }
        } else if b0 == b'\\'
            && let Some(&b1) = rem.get(1)
            && (REGEXP_INRANGE.to_bytes().contains(&b1)
                || (RE_STATE.with(|s| s.reg_cpo_lit.get()) == 0
                    && REGEXP_ABBR.to_bytes().contains(&b1)))
        {
            rem = &rem[2..];
        } else if b0 == b'[' {
            if get_char_class(&mut rem) == CLASS_NONE
                && get_equi_class(&mut rem) == 0
                && get_coll_element(&mut rem) == 0
                && !rem.is_empty()
            {
                rem = &rem[1..];
            }
        } else {
            rem = &rem[1..];
        }
    }
    rem
}

/// Skip past regular expression in a byte slice.
pub fn skip_regexp_slice(start: &[u8], dirc: i32, magic: i32) -> &[u8] {
    let mut rem = crate::memory::bytes_until_nul(start);
    let mut mymagic = if magic != 0 { MAGIC_ON } else { MAGIC_OFF };

    get_cpo_flags();

    while let Some(&b0) = rem.first() {
        if i32::from(b0) == dirc {
            break;
        }
        if (b0 == b'[' && mymagic >= MAGIC_ON) || (rem.starts_with(b"\\[") && mymagic <= MAGIC_OFF)
        {
            rem = skip_anyof_slice(&rem[1..]);
            if rem.is_empty() {
                break;
            }
        } else if b0 == b'\\' && rem.len() > 1 {
            rem = &rem[1..];
            let next_b = rem.first().copied().unwrap_or(0);
            if next_b == b'v' {
                mymagic = MAGIC_ALL;
            } else if next_b == b'V' {
                mymagic = MAGIC_NONE;
            }
        }
        let step = crate::mbyte::utfc_slice2len(rem).max(1);
        rem = &rem[step.min(rem.len())..];
    }
    rem
}

/// Skip past regular expression.
pub fn skip_regexp(start: &[u8], delim: i32, magic: i32) -> &[u8] {
    skip_regexp_slice(start, delim, magic)
}

/// Call `skip_regexp()` and when the delimiter does not match give an error and return `None`.
pub fn skip_regexp_err(start: &[u8], delim: i32, magic: i32) -> Option<&[u8]> {
    let bytes = crate::memory::bytes_until_nul(start);
    let p = skip_regexp_slice(bytes, delim, magic);
    if p.first().copied().unwrap_or(0) as i32 != delim {
        semsg!(
            tr(E_MISSING_DELIMITER_AFTER_SEARCH_PATTERN_STR),
            crate::memory::bytes_to_cstring(bytes).as_c_str(),
        );
        return None;
    }
    Some(p)
}

/// Skip past regular expression without mutating `start`, returning the byte offset and final magic state.
pub fn skip_regexp_magic(
    start: &[u8],
    dirc: i32,
    magic: i32,
    mut magic_val: Option<&mut RegMagic>,
) -> usize {
    let bytes = crate::memory::bytes_until_nul(start);
    let mut rem = bytes;
    let mut mymagic = if magic != 0 { MAGIC_ON } else { MAGIC_OFF };

    get_cpo_flags();

    while let Some(&b0) = rem.first() {
        if i32::from(b0) == dirc {
            break;
        }
        if (b0 == b'[' && mymagic >= MAGIC_ON) || (rem.starts_with(b"\\[") && mymagic <= MAGIC_OFF)
        {
            rem = skip_anyof_slice(&rem[1..]);
            if rem.is_empty() {
                break;
            }
        } else if b0 == b'\\' && rem.len() > 1 {
            rem = &rem[1..];
            let next_b = rem.first().copied().unwrap_or(0);
            if next_b == b'v' {
                mymagic = MAGIC_ALL;
            } else if next_b == b'V' {
                mymagic = MAGIC_NONE;
            }
        }
        let step = crate::mbyte::utfc_slice2len(rem).max(1);
        rem = &rem[step.min(rem.len())..];
    }
    if let Some(ref mut p) = magic_val {
        **p = mymagic;
    }
    bytes.len() - rem.len()
}

/// `skip_regexp()` with in-place backslash-question removal, returning the byte offset.
pub fn skip_regexp_ex(
    start: &mut [u8],
    dirc: i32,
    magic: i32,
    mut copy_buf: Option<&mut Vec<u8>>,
    mut dropped: Option<&mut i32>,
    mut magic_val: Option<&mut RegMagic>,
) -> usize {
    let mut mymagic = if magic != 0 { MAGIC_ON } else { MAGIC_OFF };
    let mut startplen = crate::memory::bytes_until_nul(start).len();
    let mut off: usize = 0;
    let mut use_copy = false;

    get_cpo_flags();

    loop {
        let active: &mut [u8] = if use_copy {
            copy_buf.as_deref_mut().unwrap().as_mut_slice()
        } else {
            start
        };
        let p_bytes = &active[off..startplen];
        let Some(&b0) = p_bytes.first() else {
            break;
        };
        if b0 as i32 == dirc {
            break;
        }
        if (b0 == b'[' && mymagic >= MAGIC_ON)
            || (p_bytes.starts_with(b"\\[") && mymagic <= MAGIC_OFF)
        {
            let rem = skip_anyof_slice(&p_bytes[1..]);
            off += 1 + (p_bytes.len() - 1 - rem.len());
            if rem.is_empty() {
                break;
            }
        } else if b0 == b'\\' && p_bytes.len() > 1 {
            if dirc == b'?' as i32 && p_bytes[1] == b'?' {
                if let Some(buf) = copy_buf.as_deref_mut()
                    && !use_copy
                {
                    buf.clear();
                    buf.extend_from_slice(&start[..=startplen]);
                    use_copy = true;
                }
                if let Some(ref mut p) = dropped {
                    **p += 1;
                }
                let target: &mut [u8] = if use_copy {
                    copy_buf.as_deref_mut().unwrap().as_mut_slice()
                } else {
                    start
                };
                target.copy_within(off + 1..=startplen, off);
                startplen -= 1;
            } else {
                off += 1;
            }
            let target: &[u8] = if use_copy {
                copy_buf.as_deref().unwrap().as_slice()
            } else {
                start
            };
            let next_b = target.get(off).copied().unwrap_or(0);
            if next_b == b'v' {
                mymagic = MAGIC_ALL;
            } else if next_b == b'V' {
                mymagic = MAGIC_NONE;
            }
        }
        let target: &[u8] = if use_copy {
            copy_buf.as_deref().unwrap().as_slice()
        } else {
            start
        };
        let rem = &target[off..startplen];
        if rem.is_empty() {
            break;
        }
        let step = crate::mbyte::utfc_slice2len(rem).max(1).min(rem.len());
        off += step;
    }
    if let Some(ref mut p) = magic_val {
        **p = mymagic;
    }
    off
}

pub(super) fn initchr(str_: &[u8]) {
    set_regparse_base(str_);
    RE_STATE.with(|s| s.regparse_off.set(0));
    RE_STATE.with(|s| s.prevchr_len.set(0));
    RE_STATE.with(|s| s.nextchr.set(-1));
    RE_STATE.with(|s| s.prevchr.set(-1));
    RE_STATE.with(|s| s.prevprevchr.set(-1));
    RE_STATE.with(|s| s.curchr.set(-1));
    RE_STATE.with(|s| s.at_start.set(1));
    RE_STATE.with(|s| s.prev_at_start.set(0));
}

pub(super) fn save_parse_state(ps: &mut ParseState) {
    RE_STATE.with(|re_s| {
        ps.regparse_off = re_s.regparse_off.get();
        ps.prevchr_len = re_s.prevchr_len.get();
        ps.curchr = re_s.curchr.get();
        ps.prevchr = re_s.prevchr.get();
        ps.prevprevchr = re_s.prevprevchr.get();
        ps.nextchr = re_s.nextchr.get();
        ps.at_start = re_s.at_start.get();
        ps.prev_at_start = re_s.prev_at_start.get();
        ps.regnpar = re_s.regnpar.get();
    })
}

pub(super) fn restore_parse_state(ps: &mut ParseState) {
    RE_STATE.with(|re_s| {
        re_s.regparse_off.set(ps.regparse_off);
        re_s.prevchr_len.set(ps.prevchr_len);
        re_s.curchr.set(ps.curchr);
        re_s.prevchr.set(ps.prevchr);
        re_s.prevprevchr.set(ps.prevprevchr);
        re_s.nextchr.set(ps.nextchr);
        re_s.at_start.set(ps.at_start);
        re_s.prev_at_start.set(ps.prev_at_start);
        re_s.regnpar.set(ps.regnpar);
    })
}

pub(super) fn peekchr() -> i32 {
    RE_STATE.with(|re_s| {
        if re_s.curchr.get() != -1 {
            return re_s.curchr.get();
        }

        re_s.curchr.set(re_st().regparse_byte() as i32);
        match re_s.curchr.get() as u8 {
            b'.' | b'[' | b'~' => {
                if re_s.reg_magic.get() >= MAGIC_ON {
                    re_s.curchr.set(magic_fn(re_s.curchr.get()));
                }
            }
            b'(' | b')' | b'{' | b'%' | b'+' | b'=' | b'?' | b'@' | b'!' | b'&' | b'|' | b'<'
            | b'>' | b'#' | b'"' | b'\'' | b',' | b'-' | b':' | b';' | b'`' | b'/' => {
                if re_s.reg_magic.get() == MAGIC_ALL {
                    re_s.curchr.set(magic_fn(re_s.curchr.get()));
                }
            }
            b'*' => {
                if re_s.reg_magic.get() >= MAGIC_ON
                    && re_s.at_start.get() == 0
                    && !(re_s.prev_at_start.get() != 0
                        && re_s.prevchr.get() == magic_fn(b'^' as i32))
                    && (re_s.peekchr_after_slash.get() != 0
                        || (re_s.prevchr.get() != magic_fn(b'(' as i32)
                            && re_s.prevchr.get() != magic_fn(b'&' as i32)
                            && re_s.prevchr.get() != magic_fn(b'|' as i32)))
                {
                    re_s.curchr.set(magic_fn(b'*' as i32));
                }
            }
            b'^' => {
                if re_s.reg_magic.get() >= MAGIC_OFF
                    && (re_s.at_start.get() != 0
                        || re_s.reg_magic.get() == MAGIC_ALL
                        || re_s.prevchr.get() == magic_fn(b'(' as i32)
                        || re_s.prevchr.get() == magic_fn(b'|' as i32)
                        || re_s.prevchr.get() == magic_fn(b'&' as i32)
                        || re_s.prevchr.get() == magic_fn(b'n' as i32)
                        || (no_magic(re_s.prevchr.get()) == b'(' as i32
                            && re_s.prevprevchr.get() == magic_fn(b'%' as i32)))
                {
                    re_s.curchr.set(magic_fn(b'^' as i32));
                    re_s.at_start.set(1);
                    re_s.prev_at_start.set(0);
                }
            }
            b'$' => {
                if re_s.reg_magic.get() >= MAGIC_OFF {
                    let is_eol = re_st().with_regparse_bytes(|rb| {
                        let mut p_bytes = &rb[1..];
                        let mut is_magic_all = re_s.reg_magic.get() == MAGIC_ALL;

                        while let Some(&next_b) = p_bytes.get(1) {
                            if p_bytes[0] != b'\\'
                                || !matches!(next_b, b'c' | b'C' | b'm' | b'M' | b'v' | b'V' | b'Z')
                            {
                                break;
                            }
                            if next_b == b'v' {
                                is_magic_all = true;
                            } else if matches!(next_b, b'm' | b'M' | b'V') {
                                is_magic_all = false;
                            }
                            p_bytes = &p_bytes[2..];
                        }
                        let p_b = p_bytes.first().copied().unwrap_or(0);
                        p_b == NUL
                            || (p_b == b'\\'
                                && p_bytes
                                    .get(1)
                                    .is_some_and(|&b| matches!(b, b'|' | b'&' | b')' | b'n')))
                            || (is_magic_all && matches!(p_b, b'|' | b'&' | b')'))
                            || re_s.reg_magic.get() == MAGIC_ALL
                    });
                    if is_eol {
                        re_s.curchr.set(magic_fn(b'$' as i32));
                    }
                }
            }
            b'\\' => {
                let c = i32::from(re_st().regparse_byte_at(1));
                if c == NUL as i32 {
                    re_s.curchr.set(b'\\' as i32);
                } else if c <= b'~' as i32 && META_FLAGS[c as usize] != 0 {
                    re_s.curchr.set(-1);
                    re_s.prev_at_start.set(re_s.at_start.get());
                    re_s.at_start.set(0);
                    re_s.regparse_off.set(re_s.regparse_off.get() + (1));
                    re_s.peekchr_after_slash
                        .set(re_s.peekchr_after_slash.get() + (1));
                    let _ = peekchr();
                    re_s.regparse_off.set(re_s.regparse_off.get() - (1));
                    re_s.peekchr_after_slash
                        .set(re_s.peekchr_after_slash.get() - (1));
                    RE_STATE.with(|s| s.curchr.set(toggle_magic(re_s.curchr.get())));
                } else if crate::strings::vim_haschr(REGEXP_ABBR, c) {
                    re_s.curchr.set(backslash_trans(c));
                } else if re_s.reg_magic.get() == MAGIC_NONE
                    && (c == b'$' as i32 || c == b'^' as i32)
                {
                    re_s.curchr.set(toggle_magic(c));
                } else {
                    re_s.curchr.set(if c >= 0x80 {
                        re_st().with_regparse_bytes(|rb| utf_ptr2char(&rb[1..]))
                    } else {
                        c
                    });
                }
            }
            _ => {
                if re_s.curchr.get() >= 0x80 {
                    RE_STATE.with(|s| {
                        s.curchr
                            .set(re_st().with_regparse_bytes(|rb| utf_ptr2char(rb)))
                    });
                }
            }
        }

        re_s.curchr.get()
    })
}

pub(super) fn skipchr() {
    RE_STATE.with(|re_s| {
        if re_st().regparse_byte() == b'\\' {
            re_s.prevchr_len.set(1);
        } else {
            re_s.prevchr_len.set(0);
        }
        let next_b = re_st().regparse_byte_at(re_s.prevchr_len.get() as usize);
        if next_b != NUL {
            if next_b < 0x80 {
                re_s.prevchr_len.set(re_s.prevchr_len.get() + (1));
            } else {
                let off = re_s.prevchr_len.get() as usize;
                re_s.prevchr_len.set(
                    re_s.prevchr_len.get()
                        + re_st().with_regparse_bytes(|rb| utf_ptr2len(&rb[off..])),
                );
            }
        }
        RE_STATE.with(|s| {
            s.regparse_off
                .set(s.regparse_off.get() + (re_s.prevchr_len.get() as usize))
        });
        re_s.prev_at_start.set(re_s.at_start.get());
        re_s.at_start.set(0);
        re_s.prevprevchr.set(re_s.prevchr.get());
        re_s.prevchr.set(re_s.curchr.get());
        re_s.curchr.set(re_s.nextchr.get());
        re_s.nextchr.set(-1);
    })
}

pub(super) fn skipchr_keepstart() {
    RE_STATE.with(|re_s| {
        let as_ = re_s.prev_at_start.get();
        let pr = re_s.prevchr.get();
        let prpr = re_s.prevprevchr.get();

        skipchr();
        re_s.at_start.set(as_);
        re_s.prevchr.set(pr);
        re_s.prevprevchr.set(prpr);
    })
}

pub(super) fn getchr() -> i32 {
    let chr = peekchr();
    skipchr();
    chr
}

pub(super) fn ungetchr() {
    RE_STATE.with(|re_s| {
        re_s.nextchr.set(re_s.curchr.get());
        re_s.curchr.set(re_s.prevchr.get());
        re_s.prevchr.set(re_s.prevprevchr.get());
        re_s.at_start.set(re_s.prev_at_start.get());
        re_s.prev_at_start.set(0);
        RE_STATE.with(|s| {
            s.regparse_off
                .set(s.regparse_off.get() - (re_s.prevchr_len.get() as usize))
        });
    })
}

pub(super) fn gethexchrs(maxinputlen: i32) -> i64 {
    let mut nr: i64 = 0;
    let mut i: i32 = 0;
    while i < maxinputlen {
        let c = re_st().regparse_byte() as i32;
        if !ascii_isxdigit(c) {
            break;
        }
        nr <<= 4;
        nr |= i64::from(hex2nr(c));
        RE_STATE.with(|s| s.regparse_off.set(s.regparse_off.get() + (1)));
        i += 1;
    }
    if i == 0 { -1 } else { nr }
}

pub(super) fn getdecchrs() -> i64 {
    let mut nr: i64 = 0;
    let mut i: i32 = 0;
    loop {
        let c = re_st().regparse_byte();
        if !c.is_ascii_digit() {
            break;
        }
        if nr <= i64::from(i32::MAX / 10) {
            nr = nr * 10 + i64::from(c - b'0');
        } else {
            nr = i64::from(i32::MAX) + 1;
        }
        RE_STATE.with(|s| s.regparse_off.set(s.regparse_off.get() + (1)));
        RE_STATE.with(|s| s.curchr.set(-1));
        i += 1;
    }
    if i == 0 { -1 } else { nr }
}

pub(super) fn getoctchrs() -> i64 {
    let mut nr: i64 = 0;
    let mut i: i32 = 0;
    while i < 3 && nr < 0o40 {
        let c = re_st().regparse_byte();
        if !(b'0'..=b'7').contains(&c) {
            break;
        }
        nr <<= 3;
        nr |= i64::from(hex2nr(c as i32));
        RE_STATE.with(|s| s.regparse_off.set(s.regparse_off.get() + (1)));
        i += 1;
    }
    if i == 0 { -1 } else { nr }
}

pub(super) fn read_limits(minval: &mut i32, maxval: &mut i32) -> bool {
    let mut reverse = false;
    if re_st().regparse_byte() == b'-' {
        RE_STATE.with(|s| s.regparse_off.set(s.regparse_off.get() + (1)));
        reverse = true;
    }
    let first_char_b = re_st().regparse_byte();
    {
        let adv = re_st().with_regparse_bytes(|start_bytes| {
            let mut rem = start_bytes;
            *minval = getdigits_int(&mut rem, false, 0);
            start_bytes.len() - rem.len()
        });
        RE_STATE.with(|s| s.regparse_off.set(s.regparse_off.get() + (adv)));
    }
    if re_st().regparse_byte() == b',' {
        RE_STATE.with(|s| s.regparse_off.set(s.regparse_off.get() + (1)));
        if ascii_isdigit(re_st().regparse_byte() as i32) {
            let adv = re_st().with_regparse_bytes(|start_bytes| {
                let mut rem = start_bytes;
                *maxval = getdigits_int(&mut rem, false, MAX_LIMIT);
                start_bytes.len() - rem.len()
            });
            RE_STATE.with(|s| s.regparse_off.set(s.regparse_off.get() + (adv)));
        } else {
            *maxval = MAX_LIMIT;
        }
    } else if ascii_isdigit(first_char_b as i32) {
        *maxval = *minval;
    } else {
        *maxval = MAX_LIMIT;
    }
    if re_st().regparse_byte() == b'\\' {
        RE_STATE.with(|s| s.regparse_off.set(s.regparse_off.get() + (1)));
    }
    if re_st().regparse_byte() != b'}' {
        semsg!(
            tr(c"E554: Syntax error in %s{...}"),
            if RE_STATE.with(|s| s.reg_magic.get()) == MAGIC_ALL {
                c""
            } else {
                c"\\"
            },
        );
        msg_state().rc_did_emsg.set(true);
        return false;
    }
    if (!reverse && *minval > *maxval) || (reverse && *minval < *maxval) {
        std::mem::swap(minval, maxval);
    }
    skipchr();
    true
}

#[inline(always)]
pub(super) fn reg_breakcheck() {
    if !RE_STATE.with(|s| s.rex.reg_nobreak.get()) {
        fast_breakcheck();
    }
}

pub(super) fn reg_iswordc(c: i32) -> bool {
    RE_STATE.with(|s| crate::charset::vim_iswordc_tab(c, &s.rex.reg_chartab.get()))
}

#[inline(always)]
fn reg_getline_bounds(lnum: Linenr, submatch: bool) -> (Linenr, Linenr) {
    RE_STATE.with(|s| {
        if submatch {
            let rsm = s.rsm.get();
            (rsm.sm_firstlnum + lnum, rsm.sm_maxline)
        } else {
            (s.rex.reg_firstlnum.get() + lnum, s.rex.reg_maxline.get())
        }
    })
}

#[inline(always)]
pub(super) fn reg_with_line<R>(lnum: Linenr, f: impl FnOnce(&[u8]) -> R) -> R {
    RE_STATE.with(|s| {
        let firstlnum = s.rex.reg_firstlnum.get() + lnum;
        let maxline = s.rex.reg_maxline.get();
        if firstlnum < 1 || lnum > maxline {
            return f(&[]);
        }
        s.rex
            .with_buf(|buf| crate::memline::with_ml_buf_line(buf, firstlnum, f))
    })
}

#[inline(always)]
pub(super) fn reg_load_line_slice(lnum: Linenr) -> RegLineSlice {
    RE_STATE.with(|s| {
        let firstlnum = s.rex.reg_firstlnum.get() + lnum;
        let maxline = s.rex.reg_maxline.get();
        if firstlnum < 1 {
            return REG_LINE_NULL;
        }
        if lnum > maxline {
            return reg_line_from_bytes_with_nul(b"\0");
        }
        s.rex.with_buf(|buf| {
            let fnum = buf.b_fnum.get();
            let tick = crate::buffer::buf_get_changedtick(buf) as u64;
            crate::memline::with_ml_buf_bytes_with_nul(buf, firstlnum, |bytes| {
                reg_line_from_bytes_inner(fnum, tick, firstlnum, bytes, true)
            })
        })
    })
}

pub(super) fn reg_getline(lnum: Linenr) -> Option<crate::option_vars::RcSlice> {
    RE_STATE.with(|s| {
        let firstlnum = s.rex.reg_firstlnum.get() + lnum;
        if firstlnum < 1 {
            return None;
        }
        if lnum > s.rex.reg_maxline.get() {
            return Some(crate::option_vars::RcSlice::default());
        }
        Some(
            s.rex
                .with_buf(|buf| crate::memline::ml_get_buf_slice(buf, firstlnum)),
        )
    })
}

pub(super) fn reg_getline_len(lnum: Linenr) -> Colnr {
    RE_STATE.with(|s| {
        let firstlnum = s.rex.reg_firstlnum.get() + lnum;
        if firstlnum < 1 || lnum > s.rex.reg_maxline.get() {
            return 0;
        }
        s.rex.with_buf(|buf| ml_get_buf_len(buf, firstlnum))
    })
}

pub(super) fn reg_prev_class() -> i32 {
    RE_STATE.with(|s| {
        let off = s.rex.input_off();
        if off > 0 {
            let chartab = s.rex.reg_chartab.get();
            let prev = off - 1;
            let c = s.rex.chunk.get();
            let line = s.rex.line.get();
            let rel = prev.wrapping_sub(c.base as usize);
            if c.slot == line.slot && rel < c.len as usize && c.buf[rel] < 0x80 {
                return mb_get_class_tab(&c.buf[rel..rel + 2], &chartab);
            }
            return line.with_raw_bytes(|line_bytes| {
                let head_off = prev - crate::mbyte::utf_head_off_slice(line_bytes, prev) as usize;
                mb_get_class_tab(&line_bytes[head_off..], &chartab)
            });
        }
        -1
    })
}

pub(super) fn reg_match_visual() -> bool {
    let reg_win = RE_STATE.with(|s| s.rex.reg_win.get());
    let wp = if reg_win.is_null() { curwin() } else { reg_win };
    if RE_STATE.with(|s| s.rex.reg_buf.get()) != workspace_state().curbuf.get()
        || edit_state().visual_global.start.get().lnum == 0
        || !reg_multi()
    {
        return false;
    }

    let (top, bot, mode, curswant) = if edit_state().visual_global.active.get() {
        let (t, b) = if lt(edit_state().visual_global.start.get(), wp.w_cursor.get()) {
            (edit_state().visual_global.start.get(), wp.w_cursor.get())
        } else {
            (wp.w_cursor.get(), edit_state().visual_global.start.get())
        };
        (
            t,
            b,
            edit_state().visual_global.mode.get(),
            wp.w_curswant.get(),
        )
    } else {
        let vis = curbuf().b_visual.get();
        let (t, mut b) = if lt(vis.vi_start, vis.vi_end) {
            (vis.vi_start, vis.vi_end)
        } else {
            (vis.vi_end, vis.vi_start)
        };
        if b.lnum > curbuf().b_ml.ml_line_count.get() {
            b.lnum = curbuf().b_ml.ml_line_count.get();
        }
        (t, b, vis.vi_mode, vis.vi_curswant)
    };

    let lnum = RE_STATE.with(|s| s.rex.lnum.get()) + RE_STATE.with(|s| s.rex.reg_firstlnum.get());
    if lnum < top.lnum || lnum > bot.lnum {
        return false;
    }

    let col = RE_STATE.with(|s| s.rex.input_col());
    if mode == b'v' as i32 {
        if (lnum == top.lnum && col < top.col)
            || (lnum == bot.lnum
                && col >= bot.col + Colnr::from(opt_vars().p_sel.first_byte() != b'e'))
        {
            return false;
        }
    } else if mode == CTRL_V_CONST {
        let mut start: Colnr = 0;
        let mut end: Colnr = 0;
        let mut start2: Colnr = 0;
        let mut end2: Colnr = 0;
        let mut top_copy = top;
        let mut bot_copy = bot;
        getvvcol(
            &wp,
            &mut top_copy,
            Some(&mut start),
            None,
            Some(&mut end),
            0,
        );
        getvvcol(
            &wp,
            &mut bot_copy,
            Some(&mut start2),
            None,
            Some(&mut end2),
            0,
        );
        if start2 < start {
            start = start2;
        }
        if end2 > end {
            end = end2;
        }
        if top.col == MAXCOL || bot.col == MAXCOL || curswant == MAXCOL {
            end = MAXCOL;
        }

        let cur_lnum = RE_STATE.with(|s| s.rex.lnum.get());
        RE_STATE.with(|s| s.rex.load_line(cur_lnum));
        RE_STATE.with(|s| {
            s.rex.input.set(
                RE_STATE
                    .with(|s| s.rex.line.get())
                    .wrapping_add(col as usize),
            )
        });

        let cols = RE_STATE.with(|s| {
            s.rex.line.get().win_linetabsize(
                wp.borrow(),
                s.rex.reg_firstlnum.get() + s.rex.lnum.get(),
                col,
            )
        });
        if cols < start || cols > end - Colnr::from(opt_vars().p_sel.first_byte() == b'e') {
            return false;
        }
    }
    true
}

pub(super) fn prog_magic_wrong() -> bool {
    if RE_STATE.with(|s| s.rex.bt_magic_wrong.get()) {
        emsg(tr(E_RE_CORR));
        return true;
    }
    false
}

pub(super) fn cleanup_subexpr() {
    if !RE_STATE.with(|s| s.rex.need_clear_subexpr.get()) {
        return;
    }
    if reg_multi() {
        let uninit_pos = Lpos { lnum: -1, col: -1 };
        RE_STATE.with(|s| {
            for i in 0..NSUBEXP {
                s.rex.rmm_startpos[i].set(uninit_pos);
                s.rex.rmm_endpos[i].set(uninit_pos);
            }
        });
    } else {
        RE_STATE.with(|s| {
            for i in 0..NSUBEXP {
                s.rex.rm_startp[i].set(REG_LINE_NULL);
                s.rex.rm_endp[i].set(REG_LINE_NULL);
            }
        });
    }
    RE_STATE.with(|s| s.rex.need_clear_subexpr.set(false));
}

pub(super) fn cleanup_zsubexpr() {
    if !RE_STATE.with(|s| s.rex.need_clear_zsubexpr.get()) {
        return;
    }
    if reg_multi() {
        let uninit_pos = Lpos { lnum: -1, col: -1 };
        RE_STATE.with(|s| {
            for i in 0..NSUBEXP {
                s.reg_startzpos[i].set(uninit_pos);
                s.reg_endzpos[i].set(uninit_pos);
            }
        });
    } else {
        RE_STATE.with(|s| {
            for i in 0..NSUBEXP {
                s.reg_startzp[i].set(REG_LINE_NULL);
                s.reg_endzp[i].set(REG_LINE_NULL);
            }
        });
    }
    RE_STATE.with(|s| s.rex.need_clear_zsubexpr.set(false));
}

pub(super) fn reg_nextline() {
    RE_STATE.with(|s| {
        let cur_lnum = s.rex.lnum.get() + 1;
        s.rex.lnum.set(cur_lnum);
        s.rex.load_line(cur_lnum);
        s.rex.input.set(s.rex.line.get());
    });
    reg_breakcheck();
}

pub(super) fn match_with_backref(
    start_lnum: Linenr,
    start_col: Colnr,
    end_lnum: Linenr,
    end_col: Colnr,
    bytelen: &mut i32,
) -> RegAction {
    let mut clnum = start_lnum;
    let mut ccol = start_col;

    *bytelen = 0;
    loop {
        let p_slice = reg_getline(clnum).unwrap();
        let p_bytes: &[u8] = &p_slice;

        let mut len = if clnum == end_lnum {
            end_col - ccol
        } else {
            reg_getline_len(clnum) - ccol
        };

        let no_match = RE_STATE.with(|s| {
            let reg_ic = s.rex.reg_ic.get();
            s.rex.input.get().with_bytes(|input_bytes| {
                let sub = p_bytes.get(ccol as usize..).unwrap_or(&[]);
                (!reg_ic && cstrncmp(sub, input_bytes, &mut len) != 0)
                    || (reg_ic && mb_strnicmp(sub, input_bytes, len as usize) != 0)
            })
        });
        if no_match {
            return RegAction::NoMatch;
        }
        *bytelen += len;
        if clnum == end_lnum {
            break;
        }
        if RE_STATE.with(|s| s.rex.lnum.get()) >= RE_STATE.with(|s| s.rex.reg_maxline.get()) {
            return RegAction::NoMatch;
        }

        reg_nextline();
        *bytelen = 0;
        clnum += 1;
        ccol = 0;
        if input_state().got_int.get() {
            return RegAction::Fail;
        }
    }
    RegAction::Match
}

pub(super) fn re_mult_next(what: &std::ffi::CStr) -> bool {
    if re_multi_type(peekchr()) == MULTI_MULT {
        semsg!(tr(c"E888: (NFA regexp) cannot repeat %s"), what);
        msg_state().rc_did_emsg.set(true);
        return false;
    }
    true
}

fn mb_decompose(c: i32, c1: &mut i32, c2: &mut i32, c3: &mut i32) {
    if (0xfb20..=0xfb4f).contains(&c) {
        let d = DECOMP_TABLE[(c - 0xfb20) as usize];
        *c1 = d.a;
        *c2 = d.b;
        *c3 = d.c;
    } else {
        *c1 = c;
        *c2 = 0;
        *c3 = 0;
    }
}

pub(super) fn cstrncmp(s1: &[u8], s2: &[u8], n: &mut i32) -> i32 {
    let s1_b = crate::memory::bytes_until_nul(s1);
    let s2_b = crate::memory::bytes_until_nul(s2);
    let mut result = if !RE_STATE.with(|s| s.rex.reg_ic.get()) {
        let max_n = *n as usize;
        if s1_b.len() < max_n && s1_b.len() == s2_b.len() {
            s1_b.cmp(s2_b) as i32
        } else if s1_b.len() < max_n {
            if s2_b.starts_with(s1_b) {
                -1
            } else {
                s1_b.cmp(&s2_b[..s1_b.len().min(s2_b.len())]) as i32
            }
        } else if s2_b.len() < max_n {
            if s1_b.starts_with(s2_b) {
                1
            } else {
                s1_b[..s2_b.len()].cmp(s2_b) as i32
            }
        } else {
            s1_b[..max_n].cmp(&s2_b[..max_n]) as i32
        }
    } else {
        let mut rem1 = s1_b;
        let mut n2: i32 = 0;
        let mut n1 = *n;
        while n1 > 0 && !rem1.is_empty() {
            let step = crate::mbyte::utf_slice2len(rem1);
            n1 -= step as i32;
            rem1 = &rem1[step..];
            n2 += 1;
        }
        let mut rem2 = s2_b;
        while n2 > 0 && !rem2.is_empty() {
            n2 -= 1;
            let step = crate::mbyte::utf_slice2len(rem2);
            rem2 = &rem2[step..];
        }
        n2 = (s2_b.len() - rem2.len()) as i32;
        let r = utf_strnicmp(s1_b, s2_b, *n as usize, n2 as usize);
        if r == 0 {
            *n = n2;
        }
        r
    };

    if result != 0 && RE_STATE.with(|s| s.rex.reg_icombine.get()) {
        let mut rem1 = s1_b;
        let mut rem2 = s2_b;
        let mut c1: i32 = 0;
        let mut c2: i32 = 0;
        let mut c11: i32 = 0;
        let mut c12: i32 = 0;
        let mut junk: i32 = 0;
        let mut junk2: i32 = 0;

        while ((s1_b.len() - rem1.len()) as i32) < *n {
            c1 = mb_ptr2char_adv(&mut rem1);
            c2 = mb_ptr2char_adv(&mut rem2);

            if c1 != c2 && (!RE_STATE.with(|s| s.rex.reg_ic.get()) || utf_fold(c1) != utf_fold(c2))
            {
                mb_decompose(c1, &mut c11, &mut junk, &mut junk2);
                mb_decompose(c2, &mut c12, &mut junk, &mut junk2);
                c1 = c11;
                c2 = c12;
                if c11 != c12
                    && (!RE_STATE.with(|s| s.rex.reg_ic.get()) || utf_fold(c11) != utf_fold(c12))
                {
                    break;
                }
            }
        }
        result = c2 - c1;
        if result == 0 {
            *n = (s2_b.len() - rem2.len()) as i32;
        }
    }

    result
}

#[inline(always)]
pub(super) fn cstrchr(s_bytes: &[u8], c: i32) -> Option<usize> {
    cstrchr_ic(s_bytes, c, RE_STATE.with(|s| s.rex.reg_ic.get()))
}

#[inline(always)]
pub(crate) fn cstrchr_ic(s_bytes: &[u8], c: i32, reg_ic: bool) -> Option<usize> {
    if !reg_ic {
        return crate::strings::vim_strchr_pos(s_bytes, c);
    }

    let (cc, lc) = if c > 0x80 {
        let f = utf_fold(c);
        (f, f)
    } else if (c as u8).is_ascii_uppercase() {
        let l = (c as u8).to_ascii_lowercase() as i32;
        (l, l)
    } else if (c as u8).is_ascii_lowercase() {
        let u = (c as u8).to_ascii_uppercase() as i32;
        (u, c)
    } else {
        return crate::strings::vim_strchr_pos(s_bytes, c);
    };

    let mut idx = 0usize;
    if c < 0x80 {
        let cu = c as u8;
        let ccu = cc as u8;
        while idx < s_bytes.len() {
            let b0 = s_bytes[idx];
            if b0 < 0x80 {
                if b0 == cu || b0 == ccu {
                    return Some(idx);
                }
                idx += 1;
            } else {
                let rem = &s_bytes[idx..];
                let uc = crate::mbyte::utf_slice2char(rem);
                if (uc < 0x80 || uc != i32::from(b0)) && utf_fold(uc) == lc {
                    return Some(idx);
                }
                idx += crate::mbyte::utfc_slice2len(rem);
            }
        }
        return None;
    }

    while idx < s_bytes.len() {
        let rem = &s_bytes[idx..];
        let b0 = s_bytes[idx] as i32;
        let uc = crate::mbyte::utf_slice2char(rem);
        if uc == c || uc == cc {
            return Some(idx);
        }
        if (uc < 0x80 || uc != b0) && utf_fold(uc) == lc {
            return Some(idx);
        }
        idx += crate::mbyte::utfc_slice2len(rem);
    }
    None
}

/// Replace tildes in the pattern by the old pattern.
/// Returns `Some(CString)` if a new string was allocated, or `None` if `source` was modified in place.
pub fn regtilde(source: &mut [u8], magic: i32, preview: bool) -> Option<std::ffi::CString> {
    let mut newsub_vec: Option<Vec<u8>> = None;
    let mut newsublen = crate::memory::bytes_until_nul(source).len();
    let tilde: &[u8] = if magic == 0 { b"\\~" } else { b"~" };
    let tildelen = tilde.len();
    let mut error = false;

    let mut idx = 0usize;
    while idx < newsublen {
        let cur_slice: &[u8] = match newsub_vec {
            Some(ref v) => &v[..newsublen],
            None => &source[..newsublen],
        };
        if cur_slice[idx..].starts_with(tilde) {
            let prefixlen = idx;
            newsublen -= tildelen;
            let postfixlen = newsublen - prefixlen;
            let prev_sub_ref = reg_prev_sub_ref();
            let reg_prev_sublen = prev_sub_ref.as_ref().map_or(0, |s| s.to_bytes().len());
            let tmpsublen = prefixlen + reg_prev_sublen + postfixlen;

            if tmpsublen > 0
                && let Some(prev_sub) = prev_sub_ref
            {
                if tmpsublen > MAXCOL as usize {
                    emsg(tr(E_RESULTING_TEXT_TOO_LONG));
                    error = true;
                    break;
                }

                let mut tmpsub_vec: Vec<u8> = Vec::with_capacity(tmpsublen + 1);
                tmpsub_vec.extend_from_slice(&cur_slice[..prefixlen]);
                tmpsub_vec.extend_from_slice(prev_sub.to_bytes());
                tmpsub_vec.extend_from_slice(&cur_slice[prefixlen + tildelen..]);
                tmpsub_vec.push(0);

                newsub_vec = Some(tmpsub_vec);
                newsublen = tmpsublen;
                idx = prefixlen + reg_prev_sublen;
            } else {
                let buf: &mut [u8] = match newsub_vec {
                    Some(ref mut v) => v.as_mut_slice(),
                    None => source,
                };
                buf.copy_within(
                    prefixlen + tildelen..=prefixlen + tildelen + postfixlen,
                    prefixlen,
                );
            }
            continue;
        }
        if cur_slice[idx] == b'\\' && idx + 1 < newsublen {
            idx += 1;
        }
        idx += crate::mbyte::utfc_slice2len(&cur_slice[idx..]);
    }

    if error {
        return None;
    }

    if !preview {
        let new_prev = if newsublen == 0 {
            None
        } else {
            let cur_slice: &[u8] = match newsub_vec {
                Some(ref v) => &v[..newsublen],
                None => &source[..newsublen],
            };
            cstring_from_bytes(cur_slice)
        };
        REG_PREV_SUB.with(|c| *c.borrow_mut() = new_prev);
    }

    newsub_vec.map(|v| crate::memory::cstring_until_nul(&v))
}

pub(crate) fn fill_submatch_list(
    _argc: i32,
    argv: &mut [TypVal],
    argskip: i32,
    fp: &UserFunc,
) -> i32 {
    if fp.uf_varargs.get() == 0 && (fp.uf_args.borrow().len() as i32) <= argskip {
        return argskip;
    }
    let listarg = &mut argv[argskip as usize];
    tv_list_init_static10(&listarg.value.list());

    let mut li = listarg.value.list().lv_first.get();
    for i in 0..10 {
        let s = RE_STATE.with(|s| s.rsm.get()).sm_startp[i];
        let e = RE_STATE.with(|s| s.rsm.get()).sm_endp[i];
        if s.is_null() || e.is_null() {
            tv_set_string(&mut li.tv_mut(), None);
        } else {
            let cs = s.span_to_cstring(e).unwrap_or_default();

            tv_set_string(&mut li.tv_mut(), Some(cs.as_c_str()));
        }

        li = li.li_next.get();
    }
    argskip + 1
}

pub fn vim_regsub(
    rmp: &mut Regmatch,
    source: &[u8],
    expr: Option<&TypVal>,
    dest: &mut [u8],
    flags: i32,
) -> i32 {
    let mut rex_save = Regexec::new();
    let rex_in_use_save = RE_STATE.with(|s| s.rex_in_use.get());

    if RE_STATE.with(|s| s.rex_in_use.get()) {
        rex_save = RE_STATE.with(|s| s.rex.snapshot());
    }
    RE_STATE.with(|s| s.rex_in_use.set(true));

    RE_STATE.with(|s| {
        s.rex.load_match(rmp);
        s.rex.bt_magic_wrong.set(rmp.regprog.bt_magic_wrong());
    });
    RE_STATE.with(|s| s.rex.reg_maxline.set(0));
    RE_STATE.with(|s| s.rex.set_buf(workspace_state().curbuf.get()));
    RE_STATE.with(|s| s.rex.reg_line_lbr.set(true));
    let result = vim_regsub_both(Some(source), expr, dest, flags);

    RE_STATE.with(|s| s.rex_in_use.set(rex_in_use_save));
    if RE_STATE.with(|s| s.rex_in_use.get()) {
        RE_STATE.with(|s| s.rex.restore(&rex_save));
    }

    result
}

pub fn vim_regsub_multi(
    rmp: &mut Regmmatch,
    lnum: Linenr,
    source: &[u8],
    dest: &mut [u8],
    flags: i32,
) -> i32 {
    let mut rex_save = Regexec::new();
    let rex_in_use_save = RE_STATE.with(|s| s.rex_in_use.get());

    if RE_STATE.with(|s| s.rex_in_use.get()) {
        rex_save = RE_STATE.with(|s| s.rex.snapshot());
    }
    RE_STATE.with(|s| s.rex_in_use.set(true));

    RE_STATE.with(|s| {
        s.rex.load_mmatch(rmp);
        s.rex.bt_magic_wrong.set(rmp.regprog.bt_magic_wrong());
    });
    RE_STATE.with(|s| s.rex.set_buf(workspace_state().curbuf.get()));
    RE_STATE.with(|s| s.rex.reg_firstlnum.set(lnum));
    RE_STATE.with(|s| {
        s.rex
            .reg_maxline
            .set(curbuf().b_ml.ml_line_count.get() - lnum)
    });
    RE_STATE.with(|s| s.rex.reg_line_lbr.set(false));
    let result = vim_regsub_both(Some(source), None, dest, flags);

    RE_STATE.with(|s| s.rex_in_use.set(rex_in_use_save));
    if RE_STATE.with(|s| s.rex_in_use.get()) {
        RE_STATE.with(|s| s.rex.restore(&rex_save));
    }

    result
}

fn vim_regsub_both(
    source: Option<&[u8]>,
    expr: Option<&TypVal>,
    dest: &mut [u8],
    flags: i32,
) -> i32 {
    let mut no: i32 = -1;
    let mut func_all: Option<CaseConv> = None;
    let mut func_one: Option<CaseConv> = None;
    let mut clnum: Linenr = 0;
    let mut len: i32 = 0;
    let copy = (flags & REGSUB_COPY) != 0;

    if source.is_none() && expr.is_none() {
        emsg(tr(E_NULL));
        return 0;
    }
    if prog_magic_wrong() {
        return 0;
    }
    if RE_STATE.with(|s| s.regsub_nesting.get()) == MAX_REGSUB_NESTING {
        emsg(tr(E_SUBSTITUTE_NESTING_TOO_DEEP));
        return 0;
    }
    let nested = RE_STATE.with(|s| s.regsub_nesting.get());
    let max_dst = dest.len();
    let mut dest_slice = copy.then_some(dest);
    let mut dst_off = 0usize;

    let src_opt = source.map(crate::memory::bytes_until_nul);
    if expr.is_some() || src_opt.is_some_and(|s| s.starts_with(b"\\=")) {
        if copy {
            EVAL_RESULT.with(|er| {
                let mut slot = er[nested].borrow_mut();
                if let Some(ref eval_cstr) = *slot {
                    let eval_bytes = eval_cstr.to_bytes_with_nul();
                    let eval_len = eval_bytes.len() - 1;
                    if eval_len < max_dst {
                        if let Some(ref mut out) = dest_slice {
                            out[..eval_bytes.len()].copy_from_slice(eval_bytes);
                        }
                        dst_off += eval_len;
                        *slot = None;
                    }
                }
            });
        } else {
            let prev_can_f_submatch = RE_STATE.with(|s| s.can_f_submatch.get());
            let mut rsm_save = Regsubmatch::new();

            EVAL_RESULT.with(|er| *er[nested].borrow_mut() = None);

            if RE_STATE.with(|s| s.can_f_submatch.get()) {
                rsm_save = RE_STATE.with(|s| s.rsm.get());
            }
            RE_STATE.with(|s| s.can_f_submatch.set(true));
            RE_STATE.with(|s| {
                s.rsm.set(Regsubmatch {
                    sm_has_match: s.rex.has_match.get(),
                    sm_startp: s.rex.startp_arr(),
                    sm_endp: s.rex.endp_arr(),
                    sm_startpos: s.rex.startpos_arr(),
                    sm_endpos: s.rex.endpos_arr(),
                    sm_firstlnum: s.rex.reg_firstlnum.get(),
                    sm_maxline: s.rex.reg_maxline.get(),
                    sm_line_lbr: i32::from(s.rex.reg_line_lbr.get()),
                });
            });

            RE_STATE.with(|s| s.regsub_nesting.set(s.regsub_nesting.get() + (1)));

            if let Some(expr) = expr {
                let mut argv: [TypVal; 2] = [const { TypVal::new() }; 2];
                let mut rettv: TypVal = TypVal::new();
                let match_list_id = tv_list_alloc_static();

                rettv.value = crate::eval::typval::TvValue::NULL_STRING;

                argv[0].value = crate::eval::typval::TvValue::List(match_list_id.clone());
                let mut funcexe = Funcexe {
                    fe_fill_submatch: true,
                    fe_firstline: 0,
                    fe_lastline: 0,
                    fe_doesrange: false,
                    fe_evaluate: true,
                    fe_partial: crate::eval::typval::PartialId::NULL,
                    fe_selfdict: crate::eval::typval::DictId::NULL,
                    fe_basetv: None,
                    fe_found_var: false,
                };
                if expr.var_type() == VarType::VarFunc {
                    let s_bytes = expr.value.string_bytes();
                    call_func(s_bytes, -1, &mut rettv, 1, &mut argv, &mut funcexe);
                } else if expr.var_type() == VarType::VarPartial {
                    let partial = expr.value.partial();
                    let s = partial_name(partial.opt());
                    funcexe.fe_partial = partial.clone();
                    call_func(s.to_bytes(), -1, &mut rettv, 1, &mut argv, &mut funcexe);
                }
                if rettv.var_type() == VarType::VarUnknown {
                    EVAL_RESULT.with(|er| *er[nested].borrow_mut() = None);
                } else {
                    let mut buf = [0u8; NUMBUFLEN];
                    if let Some(s) = tv_get_string_buf_chk(&rettv, &mut buf) {
                        let owned = s.to_owned();
                        EVAL_RESULT.with(|er| *er[nested].borrow_mut() = Some(owned));
                    }
                }
                tv_clear(&mut rettv);
                if let Some(match_list) = match_list_id.opt() {
                    tv_list_free_contents(match_list);
                    unref_var_list(match_list);
                }
            } else if let Some(src) = src_opt {
                let val = eval_to_string(src.get(2..).unwrap_or(&[]), true, false);
                EVAL_RESULT.with(|er| *er[nested].borrow_mut() = val);
            }
            RE_STATE.with(|s| s.regsub_nesting.set(s.regsub_nesting.get() - (1)));

            let eval_cstr_opt = EVAL_RESULT.with(|er| er[nested].borrow_mut().take());
            if let Some(eval_cstr) = eval_cstr_opt {
                let mut eval_bytes = eval_cstr.into_bytes_with_nul();
                let mut had_backslash = false;
                let eval_len = eval_bytes.len().saturating_sub(1);
                let mut s_idx = 0usize;
                while s_idx < eval_len {
                    if eval_bytes[s_idx] == NL as u8
                        && RE_STATE.with(|s| s.rsm.get()).sm_line_lbr == 0
                    {
                        eval_bytes[s_idx] = CAR as u8;
                    } else if eval_bytes[s_idx] == b'\\' && s_idx + 1 < eval_len {
                        s_idx += 1;
                        if eval_bytes[s_idx] == NL as u8
                            && RE_STATE.with(|s| s.rsm.get()).sm_line_lbr == 0
                        {
                            eval_bytes[s_idx] = CAR as u8;
                        }
                        had_backslash = true;
                    }
                    s_idx += crate::mbyte::utfc_slice2len(&eval_bytes[s_idx..eval_len]);
                }
                let final_cstr = if had_backslash && (flags & REGSUB_BACKSLASH) != 0 {
                    vim_strsave_escaped(&eval_bytes, b"\\")
                } else {
                    CStr::from_bytes_with_nul(&eval_bytes)
                        .unwrap_or_default()
                        .to_owned()
                };
                dst_off += final_cstr.to_bytes().len();
                EVAL_RESULT.with(|er| *er[nested].borrow_mut() = Some(final_cstr));
            }

            RE_STATE.with(|s| s.can_f_submatch.set(prev_can_f_submatch));
            if RE_STATE.with(|s| s.can_f_submatch.get()) {
                RE_STATE.with(|s| s.rsm.set(rsm_save));
            }
        }
    } else if let Some(src_bytes) = src_opt {
        let mut idx = 0usize;
        while idx < src_bytes.len() {
            let mut c = src_bytes[idx] as i32;
            idx += 1;
            if c == b'&' as i32 && (flags & REGSUB_MAGIC) != 0 {
                no = 0;
            } else if c == b'\\' as i32
                && let Some(&next_b) = src_bytes.get(idx)
            {
                if next_b == b'&' && (flags & REGSUB_MAGIC) == 0 {
                    idx += 1;
                    no = 0;
                } else if next_b.is_ascii_digit() {
                    no = (next_b - b'0') as i32;
                    idx += 1;
                } else if matches!(next_b, b'u' | b'U' | b'l' | b'L' | b'e' | b'E') {
                    idx += 1;
                    match next_b {
                        b'u' => {
                            func_one = Some(CaseConv::Upper);
                            continue;
                        }
                        b'U' => {
                            func_all = Some(CaseConv::Upper);
                            continue;
                        }
                        b'l' => {
                            func_one = Some(CaseConv::Lower);
                            continue;
                        }
                        b'L' => {
                            func_all = Some(CaseConv::Lower);
                            continue;
                        }
                        b'e' | b'E' => {
                            func_one = None;
                            func_all = None;
                            continue;
                        }
                        _ => {}
                    }
                }
            }
            if no < 0 {
                if c == i32::from(K_SPECIAL) && idx + 2 <= src_bytes.len() {
                    if let Some(ref mut out) = dest_slice {
                        if dst_off + 3 > max_dst {
                            iemsg(c"vim_regsub_both(): not enough space");
                            return 0;
                        }
                        out[dst_off] = c as u8;
                        out[dst_off + 1] = src_bytes[idx];
                        out[dst_off + 2] = src_bytes[idx + 1];
                    }
                    dst_off += 3;
                    idx += 2;
                    continue;
                }

                if c == b'\\' as i32
                    && let Some(&next_b) = src_bytes.get(idx)
                {
                    match next_b {
                        b'r' => {
                            c = CAR;
                            idx += 1;
                        }
                        b'n' => {
                            c = NL;
                            idx += 1;
                        }
                        b't' => {
                            c = TAB;
                            idx += 1;
                        }
                        b'b' => {
                            c = CTRL_H_CONST;
                            idx += 1;
                        }
                        _ => {
                            if (flags & REGSUB_BACKSLASH) != 0 {
                                if let Some(ref mut out) = dest_slice {
                                    if dst_off + 1 > max_dst {
                                        iemsg(c"vim_regsub_both(): not enough space");
                                        return 0;
                                    }
                                    out[dst_off] = b'\\';
                                }
                                dst_off += 1;
                            }
                            c = next_b as i32;
                            idx += 1;
                        }
                    }
                } else {
                    c = crate::mbyte::utf_slice2char(&src_bytes[idx - 1..]);
                }

                let cc = if let Some(f) = func_one.take() {
                    f.apply(c)
                } else if let Some(f) = func_all {
                    f.apply(c)
                } else {
                    c
                };

                let cur_slice = &src_bytes[idx - 1..];
                let totlen = crate::mbyte::utfc_slice2len(cur_slice);
                let charlen = utf_char2len(cc) as usize;

                if let Some(ref mut out) = dest_slice {
                    if dst_off + charlen > max_dst {
                        iemsg(c"vim_regsub_both(): not enough space");
                        return 0;
                    }
                    crate::mbyte::utf_char2slice(cc, &mut out[dst_off..]);
                }
                dst_off = (dst_off + charlen).wrapping_sub(1);
                let clen = crate::mbyte::utf_slice2len(cur_slice);

                if clen < totlen {
                    let extra_len = totlen - clen;
                    if let Some(ref mut out) = dest_slice {
                        if dst_off + extra_len > max_dst {
                            iemsg(c"vim_regsub_both(): not enough space");
                            return 0;
                        }
                        out[dst_off + 1..dst_off + 1 + extra_len]
                            .copy_from_slice(&cur_slice[clen..totlen]);
                    }
                    dst_off += extra_len;
                }
                idx += totlen - 1;
                dst_off = dst_off.wrapping_add(1);
            } else {
                let mut s: RegLineSlice;
                if reg_multi() {
                    let spos = RE_STATE.with(|s| s.rex.rmm_startpos[no as usize].get());
                    let epos = RE_STATE.with(|s| s.rex.rmm_endpos[no as usize].get());
                    clnum = spos.lnum;
                    if clnum < 0 || epos.lnum < 0 {
                        s = REG_LINE_NULL;
                    } else {
                        let line_ptr = reg_load_line_slice(clnum);
                        s = line_ptr.wrapping_add(spos.col as usize);
                        if epos.lnum == clnum {
                            len = epos.col - spos.col;
                        } else {
                            len = reg_getline_len(clnum) - spos.col;
                        }
                    }
                } else {
                    let start_no = RE_STATE.with(|s| s.rex.rm_startp[no as usize].get());
                    let end_no = RE_STATE.with(|s| s.rex.rm_endp[no as usize].get());
                    if start_no.is_null() || end_no.is_null() {
                        s = REG_LINE_NULL;
                    } else {
                        s = start_no;
                        len = end_no.offset_from(start_no) as i32;
                    }
                }
                if !s.is_null() {
                    loop {
                        if len == 0 {
                            if reg_multi() {
                                let epos = RE_STATE.with(|s| s.rex.rmm_endpos[no as usize].get());
                                if epos.lnum == clnum {
                                    break;
                                }
                                if let Some(ref mut out) = dest_slice {
                                    if dst_off + 1 > max_dst {
                                        iemsg(c"vim_regsub_both(): not enough space");
                                        return 0;
                                    }
                                    out[dst_off] = CAR as u8;
                                }
                                dst_off += 1;
                                clnum += 1;
                                s = reg_load_line_slice(clnum);
                                if epos.lnum == clnum {
                                    len = epos.col;
                                } else {
                                    len = reg_getline_len(clnum);
                                }
                            } else {
                                break;
                            }
                        } else if s.is_empty() {
                            if copy {
                                iemsg(tr(E_RE_DAMG));
                            }
                            return (dst_off + 1) as i32;
                        } else {
                            let s_b0 = s.first_byte();
                            if (flags & REGSUB_BACKSLASH) != 0
                                && (s_b0 == CAR as u8 || s_b0 == b'\\')
                            {
                                if let Some(ref mut out) = dest_slice {
                                    if dst_off + 2 > max_dst {
                                        iemsg(c"vim_regsub_both(): not enough space");
                                        return 0;
                                    }
                                    out[dst_off] = b'\\';
                                    out[dst_off + 1] = s_b0;
                                }
                                dst_off += 2;
                            } else {
                                c = utf_ptr2char(s);
                                let cc = if let Some(f) = func_one.take() {
                                    f.apply(c)
                                } else if let Some(f) = func_all {
                                    f.apply(c)
                                } else {
                                    c
                                };

                                let l = utf_ptr2len(s) - 1;
                                s = s.wrapping_add(l as usize);
                                len -= l;
                                let charlen = utf_char2len(cc) as usize;
                                if let Some(ref mut out) = dest_slice {
                                    if dst_off + charlen > max_dst {
                                        iemsg(c"vim_regsub_both(): not enough space");
                                        return 0;
                                    }
                                    crate::mbyte::utf_char2slice(cc, &mut out[dst_off..]);
                                }
                                dst_off += charlen;
                            }
                            s = s.wrapping_add(1);
                            len -= 1;
                        }
                    }
                }
                no = -1;
            }
        }
    }
    if let Some(ref mut out) = dest_slice {
        out[dst_off] = NUL;
    }
    (dst_off + 1) as i32
}

fn reg_getline_submatch_slice(lnum: Linenr) -> Option<crate::option_vars::RcSlice> {
    let (firstlnum, maxline) = reg_getline_bounds(lnum, true);
    if firstlnum < 1 {
        return None;
    }
    if lnum > maxline {
        return Some(crate::option_vars::RcSlice::default());
    }
    let _ = ml_get_buf_len;
    Some(crate::memline::ml_get_buf_slice(
        &RE_STATE.with(|s| s.rex.buf()),
        firstlnum,
    ))
}

pub fn reg_submatch(no: i32) -> Option<std::ffi::CString> {
    if !RE_STATE.with(|s| s.can_f_submatch.get()) || no < 0 {
        return None;
    }
    let no = no as usize;

    let rsm = RE_STATE.with(|s| s.rsm.get());
    if !rsm.sm_has_match {
        let mut lnum = rsm.sm_startpos[no].lnum;
        let end_lnum = rsm.sm_endpos[no].lnum;
        if lnum < 0 || end_lnum < 0 {
            return None;
        }
        let first_line = reg_getline_submatch_slice(lnum)?;
        let scol = (rsm.sm_startpos[no].col as usize).min(first_line.len());
        let ecol = rsm.sm_endpos[no].col as usize;
        let mut buf: Vec<u8> = Vec::new();
        if end_lnum == lnum {
            let end_idx = ecol.min(first_line.len());
            buf.extend_from_slice(&first_line[scol..end_idx.max(scol)]);
        } else {
            buf.extend_from_slice(&first_line[scol..]);
            buf.push(b'\n');
            lnum += 1;
            while lnum < end_lnum {
                let line = reg_getline_submatch_slice(lnum).unwrap_or_default();
                buf.extend_from_slice(&line);
                buf.push(b'\n');
                lnum += 1;
            }
            let src = reg_getline_submatch_slice(lnum).unwrap_or_default();
            buf.extend_from_slice(&src[..ecol.min(src.len())]);
        }
        Some(crate::memory::bytes_to_cstring(&buf))
    } else {
        let s = rsm.sm_startp[no];
        let e = rsm.sm_endp[no];
        if s.is_null() || e.is_null() {
            None
        } else {
            s.span_to_cstring(e)
        }
    }
}

pub fn reg_submatch_list(no: i32) -> Option<crate::eval::typval::ListId> {
    if !RE_STATE.with(|s| s.can_f_submatch.get()) || no < 0 {
        return None;
    }
    let no = no as usize;
    let list: crate::eval::typval::ListId;
    let rsm = RE_STATE.with(|s| s.rsm.get());

    if !rsm.sm_has_match {
        let slnum = rsm.sm_startpos[no].lnum;
        let elnum = rsm.sm_endpos[no].lnum;
        if slnum < 0 || elnum < 0 {
            return None;
        }

        let scol = rsm.sm_startpos[no].col;
        let ecol = rsm.sm_endpos[no].col;

        list = tv_list_alloc((elnum - slnum + 1) as isize);

        let first_line = reg_getline_submatch_slice(slnum).unwrap_or_default();
        let s = &first_line[(scol as usize).min(first_line.len())..];
        if slnum == elnum {
            crate::eval::typval::tv_list_append_bytes(
                &list,
                &s[..((ecol - scol) as usize).min(s.len())],
            );
        } else {
            let max_lnum = elnum - slnum;
            crate::eval::typval::tv_list_append_bytes(&list, s);
            for i in 1..max_lnum {
                let line = reg_getline_submatch_slice(slnum + i).unwrap_or_default();
                crate::eval::typval::tv_list_append_bytes(&list, &line);
            }
            let last_line = reg_getline_submatch_slice(elnum).unwrap_or_default();
            crate::eval::typval::tv_list_append_bytes(
                &list,
                &last_line[..(ecol as usize).min(last_line.len())],
            );
        }
    } else {
        let s = rsm.sm_startp[no];
        let e = rsm.sm_endp[no];
        if s.is_null() || e.is_null() {
            return None;
        }
        list = tv_list_alloc(1);
        s.with_span(e, |bytes| {
            crate::eval::typval::tv_list_append_bytes(&list, bytes);
        });
    }

    tv_list_ref(Some(&list));
    Some(list)
}

pub(super) fn init_regexec_multi(
    rmp: &mut Regmmatch,
    win: Option<&WinInfoInfo>,
    buf: &FileBuf,
    lnum: Linenr,
) {
    let maxline = buf.b_ml.ml_line_count.get() - lnum;
    let rmm_ic = rmp.rmm_ic;
    let nobreak = (rmp.regprog.re_flags() & (RE_NOBREAK as u32)) != 0;
    let maxcol = rmp.rmm_maxcol;
    let win_cursor = win.map(|wp| wp.w_cursor.get());
    RE_STATE.with(|s| {
        s.rex.init_mmatch(rmp);
        s.rex.set_buf_ref(buf);
        let same_win = match win {
            Some(wp) => s
                .rex
                .reg_win
                .with(|w| w.opt().is_some_and(|w_ref| std::ptr::eq(w_ref, wp))),
            None => s.rex.reg_win.with(|w| w.is_null()),
        };
        if !same_win {
            let win_ptr = win.map_or(crate::globals::WinPtr::NULL, crate::globals::WinPtr::from);
            s.rex.reg_win.set(win_ptr);
        }
        s.rex.reg_win_cursor.set(win_cursor);
        s.rex.reg_firstlnum.set(lnum);
        s.rex.reg_maxline.set(maxline);
        s.rex.reg_line_lbr.set(false);
        s.rex.reg_ic.set(rmm_ic);
        s.rex.reg_icombine.set(false);
        s.rex.reg_nobreak.set(nobreak);
        s.rex.reg_maxcol.set(maxcol);
    });
}

pub(super) fn get_char_class_bits(slice: &[u8], newl: &mut bool) -> i32 {
    let mut config: i32 = 0;
    *newl = false;
    let Some((&b']', body)) = slice.split_last() else {
        return -1;
    };
    let len = body.len();
    let mut i = 0;
    if body.first() == Some(&b'^') {
        config |= CLASS_NOT;
        i += 1;
    }

    while i < len {
        if i + 2 < len && body[i + 1] == b'-' {
            match body[i] {
                b'0' => {
                    if body[i + 2] == b'9' {
                        config |= CLASS_O9;
                    } else if body[i + 2] == b'7' {
                        config |= CLASS_O7;
                    } else {
                        return -1;
                    }
                }
                b'a' => {
                    if body[i + 2] == b'z' {
                        config |= CLASS_AZ_CONST;
                    } else if body[i + 2] == b'f' {
                        config |= CLASS_AF_CONST;
                    } else {
                        return -1;
                    }
                }
                b'A' => {
                    if body[i + 2] == b'Z' {
                        config |= CLASS_AZ;
                    } else if body[i + 2] == b'F' {
                        config |= CLASS_AF;
                    } else {
                        return -1;
                    }
                }
                _ => return -1,
            }
            i += 3;
        } else if i + 1 < len && body[i] == b'\\' && body[i + 1] == b'n' {
            *newl = true;
            i += 2;
        } else if body[i] == b'_' {
            config |= CLASS_UNDERSCORE;
            i += 1;
        } else if body[i] == b'\n' {
            *newl = true;
            i += 1;
        } else {
            return -1;
        }
    }

    if i != len {
        return -1;
    }
    if (config & (CLASS_AZ_CONST | CLASS_AZ)) != 0 {
        return -1;
    }
    config
}

pub(super) fn regcomp_start(expr: &[u8], re_flags: i32) {
    RE_STATE.with(|re_s| {
        initchr(expr);
        if (re_flags & RE_MAGIC) != 0 {
            re_s.reg_magic.set(MAGIC_ON);
        } else {
            re_s.reg_magic.set(MAGIC_OFF);
        }
        re_s.reg_string.set(re_flags & RE_STRING);
        re_s.reg_strict.set(re_flags & RE_STRICT);
        get_cpo_flags();

        re_s.num_complex_braces.set(0);
        re_s.regnpar.set(1);
        RE_STATE.with(|s| {
            for c in &s.had_endbrace {
                c.set(0);
            }
        });
        re_s.regnzpar.set(1);
        re_s.re_has_z.set(0);
        re_s.regsize.set(0);
        re_s.reg_toolong.set(0);
        re_s.bt_reg_parse_depth.set(0);
        re_s.regflags.set(0);
        re_s.had_eol.set(false);
    })
}

pub(super) fn seen_endbrace(refnum: i32) -> bool {
    if RE_STATE.with(|s| s.had_endbrace[refnum as usize].get()) == 0 {
        let has_lookbehind = re_st().with_regparse_bytes(|rb| {
            rb.windows(3)
                .any(|w| w[0] == b'@' && w[1] == b'<' && (w[2] == b'!' || w[2] == b'='))
        });
        if !has_lookbehind {
            emsg(tr(c"E65: Illegal back reference"));
            msg_state().rc_did_emsg.set(true);
            return false;
        }
    }
    true
}

pub(super) fn coll_get_char() -> i32 {
    let mut nr: i64 = -1;
    let ch = re_st().regparse_byte();
    RE_STATE.with(|s| s.regparse_off.set(s.regparse_off.get() + (1)));
    match ch {
        b'd' => nr = getdecchrs(),
        b'o' => nr = getoctchrs(),
        b'x' => nr = gethexchrs(2),
        b'u' => nr = gethexchrs(4),
        b'U' => nr = gethexchrs(8),
        _ => {}
    }
    if nr < 0 {
        RE_STATE.with(|s| s.regparse_off.set(s.regparse_off.get() - (1)));
        nr = i64::from(b'\\');
    }
    if nr > i64::from(i32::MAX) {
        nr = i64::from(i32::MAX);
    }
    nr as i32
}

pub fn vim_regcomp_had_eol() -> bool {
    RE_STATE.with(|s| s.had_eol.get())
}

#[inline]
pub fn vim_regcomp_cached(expr_arg: &[u8], re_flags: i32) -> Option<Box<Regprog>> {
    if RE_STATE.with(|s| s.reg_do_extmatch.get()) != 0 || opt_vars().p_verbose.get() != 0 {
        return None;
    }
    let mut expr_bytes = crate::memory::bytes_until_nul(expr_arg);
    let mut engine = opt_vars().p_re.get() as i32;
    if expr_bytes.starts_with(b"\\%#=") {
        let newengine = expr_bytes.get(4).copied().unwrap_or(0).wrapping_sub(b'0') as i32;
        if newengine == AUTOMATIC_ENGINE
            || newengine == BACKTRACKING_ENGINE
            || newengine == NFA_ENGINE
        {
            engine = newengine;
            expr_bytes = &expr_bytes[5..];
        } else {
            return None;
        }
    }
    if expr_bytes.contains(&b'~') || expr_bytes.windows(2).any(|w| w == b"[:") {
        return None;
    }
    let cpo_lit = crate::strings::vim_haschr(&opt_vars().p_cpo.as_cstr(), K_CPO_LITERAL);
    let chartab = curbuf().b_chartab.get();
    let cached = LAST_REGPROG.with(|cell| {
        let borrow = cell.borrow();
        if let Some(ref c) = *borrow
            && std::rc::Rc::strong_count(&c.prog.0) == 1
            && c.re_flags == re_flags
            && c.engine == engine
            && c.cpo_lit == cpo_lit
            && c.chartab == chartab
            && c.expr.as_slice() == expr_bytes
        {
            Some((c.prog.clone(), c.had_eol))
        } else {
            None
        }
    });
    let (prog, had_eol) = cached?;
    RE_STATE.with(|re_s| {
        re_s.regexp_engine.set(engine);
        re_s.rex.set_buf(workspace_state().curbuf.get());
        re_s.had_eol.set(had_eol);
    });
    Some(Box::new(prog))
}

/// Compile a regular expression into internal code.
pub fn vim_regcomp(expr_arg: &[u8], re_flags: i32) -> Option<Box<Regprog>> {
    RE_STATE.with(|re_s| {
    let mut expr_bytes = crate::memory::bytes_until_nul(expr_arg);

    re_s.regexp_engine.set(opt_vars().p_re.get() as i32);

    if expr_bytes.starts_with(b"\\%#=") {
        let newengine = expr_bytes.get(4).copied().unwrap_or(0).wrapping_sub(b'0') as i32;
        if newengine == AUTOMATIC_ENGINE
            || newengine == BACKTRACKING_ENGINE
            || newengine == NFA_ENGINE
        {
            re_s.regexp_engine.set(newengine);
            expr_bytes = &expr_bytes[5..];
        } else {
            emsg(tr(
                c"E864: \\%#= can only be followed by 0, 1, or 2. The automatic engine will be used ",
            ));
            re_s.regexp_engine.set(AUTOMATIC_ENGINE);
        }
    }

    re_s.rex.set_buf(workspace_state().curbuf.get());

    let engine = re_s.regexp_engine.get();
    let cpo_lit = crate::strings::vim_haschr(&opt_vars().p_cpo.as_cstr(), K_CPO_LITERAL);
    let chartab = re_s.rex.reg_chartab.get();
    let can_cache = re_s.reg_do_extmatch.get() == 0
        && opt_vars().p_verbose.get() == 0
        && !expr_bytes.contains(&b'~')
        && !expr_bytes.windows(2).any(|w| w == b"[:");
    if can_cache {
        let cached = LAST_REGPROG.with(|cell| {
            let borrow = cell.borrow();
            if let Some(ref c) = *borrow
                && std::rc::Rc::strong_count(&c.prog.0) == 1
                && c.re_flags == re_flags
                && c.engine == engine
                && c.cpo_lit == cpo_lit
                && c.chartab == chartab
                && c.expr.as_slice() == expr_bytes
            {
                Some((c.prog.clone(), c.had_eol))
            } else {
                None
            }
        });
        if let Some((prog, had_eol)) = cached {
            re_s.had_eol.set(had_eol);
            return Some(Box::new(prog));
        }
    }

    let called_emsg_before = msg_state().called_emsg.get();
    let mut prog_opt = if engine != BACKTRACKING_ENGINE {
        nfa_regcomp(
            expr_bytes,
            re_flags
                + if engine == AUTOMATIC_ENGINE {
                    RE_AUTO
                } else {
                    0
                },
        )
        .map(|mut nfa| {
            nfa.re_engine = re_s.regexp_engine.get() as u32;
            Regprog::new(
                nfa.regflags,
                re_s.regexp_engine.get() as u32,
                re_flags as u32,
                RegProgEngine::Nfa(nfa),
            )
        })
    } else {
        bt_regcomp(expr_bytes, re_flags).map(|bt| {
            Regprog::new(
                bt.regflags,
                re_s.regexp_engine.get() as u32,
                re_flags as u32,
                RegProgEngine::Bt(bt),
            )
        })
    };

    if prog_opt.is_none()
        && re_s.regexp_engine.get() == AUTOMATIC_ENGINE
        && msg_state().called_emsg.get() == called_emsg_before
    {
        re_s.regexp_engine.set(BACKTRACKING_ENGINE);
        report_re_switch(expr_bytes);
        prog_opt = bt_regcomp(expr_bytes, re_flags).map(|bt| {
            Regprog::new(
                bt.regflags,
                re_s.regexp_engine.get() as u32,
                re_flags as u32,
                RegProgEngine::Bt(bt),
            )
        });
    }

    if let Some(ref prog) = prog_opt
        && can_cache
        && msg_state().called_emsg.get() == called_emsg_before
    {
        LAST_REGPROG.with(|cell| {
            *cell.borrow_mut() = Some(CachedRegprog {
                expr: expr_bytes.to_vec(),
                re_flags,
                engine,
                cpo_lit,
                chartab,
                had_eol: re_s.had_eol.get(),
                prog: prog.clone(),
            });
        });
    }

    prog_opt.map(Box::new)
    })
}

#[inline(always)]
pub fn vim_regcomp_box(expr_arg: &[u8], re_flags: i32) -> Option<Box<Regprog>> {
    vim_regcomp(expr_arg, re_flags)
}

pub fn free_regexp_stuff() {
    free_bt_regstack();
    LAST_REGPROG.with(|c| *c.borrow_mut() = None);
    REG_PREV_SUB.with(|c| *c.borrow_mut() = None);
    POST_VEC.with(|c| *c.borrow_mut() = Vec::new());
}

fn report_re_switch(pat: &[u8]) {
    if opt_vars().p_verbose.get() > 0 {
        verbose_enter();
        msg_puts(tr(c"Switching to backtracking RE engine for pattern: "));
        msg_puts(&crate::memory::bytes_to_cstring(pat));
        verbose_leave();
    }
}

fn exec_regmatch_nl(rmp: &mut Regmatch, line: Option<&[u8]>, col: Colnr, nl: bool) -> i32 {
    LINE_SLOTS.with(|cell| {
        let mut st = cell.borrow_mut();
        st.cur_gen = st.cur_gen.wrapping_add(1);
    });
    RE_STATE.with(|s| {
        s.rex.init_match(rmp);
        s.rex.reg_maxline.set(0);
        s.rex.reg_line_lbr.set(nl);
        s.rex.set_buf(workspace_state().curbuf.get());
        s.rex.reg_win.set(crate::globals::WinPtr::NULL);
        s.rex.reg_win_cursor.set(None);
        s.rex.reg_ic.set(rmp.rm_ic);
        s.rex.reg_icombine.set(false);
        s.rex
            .reg_nobreak
            .set((rmp.regprog.re_flags() & (RE_NOBREAK as u32)) != 0);
        s.rex.reg_maxcol.set(0);
    });
    let res = {
        let prog = rmp.regprog.opt().unwrap();
        let eng = prog.0.engine.borrow();
        match &*eng {
            RegProgEngine::Bt(bt) => bt_regexec_both(bt, line, col, None, None),
            RegProgEngine::Nfa(nfa) => nfa_regexec_both(nfa, line, col, None, None),
        }
    };
    RE_STATE.with(|s| {
        if res > 0 {
            s.rex.save_match(rmp);
        } else {
            rmp.rm_matchcol = s.rex.rm_matchcol.get();
        }
    });
    res
}

fn exec_regmmatch_multi(
    rmp: &mut Regmmatch,
    win: Option<&WinInfoInfo>,
    buf: &FileBuf,
    lnum: Linenr,
    mut col: Colnr,
    tm: Option<Proftime>,
    timed_out: Option<&mut i32>,
) -> i32 {
    if lnum >= 1 && lnum <= buf.b_ml.ml_line_count.get() {
        let pre_action = {
            let prog = rmp.regprog.opt().unwrap();
            let eng = prog.0.engine.borrow();
            if let RegProgEngine::Nfa(nfa) = &*eng {
                if nfa.reganch && col > 0 {
                    Some(None)
                } else if nfa.regstart != NUL as i32 {
                    let reg_ic = if (nfa.regflags & RF_ICASE) != 0 {
                        true
                    } else if (nfa.regflags & RF_NOICASE) != 0 {
                        false
                    } else {
                        rmp.rmm_ic
                    };
                    let reg_icombine = (nfa.regflags & RF_ICOMBINE) != 0;
                    let pre = crate::memline::with_ml_buf_line(buf, lnum, |line_bytes| {
                        let start_off = (col as usize).min(line_bytes.len());
                        let off = cstrchr_ic(&line_bytes[start_off..], nfa.regstart, reg_ic)?;
                        let mut mcol = col + off as Colnr;
                        if let Some(ref mt) = nfa.match_text
                            && !mt.as_bytes().is_empty()
                            && !reg_icombine
                        {
                            let end_col = find_match_text_in_bytes(
                                line_bytes,
                                &mut mcol,
                                nfa.regstart,
                                mt.as_bytes(),
                                reg_ic,
                            );
                            return Some((mcol, Some(end_col)));
                        }
                        Some((mcol, None))
                    });
                    match pre {
                        None => Some(None),
                        Some((mcol, Some(None))) => {
                            rmp.rmm_matchcol = mcol;
                            Some(None)
                        }
                        Some((mcol, Some(Some(end_col)))) => {
                            Some(Some((mcol, end_col, nfa.nsubexp)))
                        }
                        Some((mcol, None)) => {
                            col = mcol;
                            None
                        }
                    }
                } else {
                    None
                }
            } else {
                None
            }
        };
        match pre_action {
            Some(None) => return 0,
            Some(Some((mcol, end_col, nsubexp))) => {
                init_regexec_multi(rmp, win, buf, lnum);
                RE_STATE.with(|s| {
                    s.re_extmatch_out.set(None);
                    s.rex.need_clear_subexpr.set(true);
                    s.rex.nfa_nsubexpr.set(nsubexp);
                    cleanup_subexpr();
                    s.rex.rmm_startpos[0].set(Lpos { lnum: 0, col: mcol });
                    s.rex.rmm_endpos[0].set(Lpos {
                        lnum: 0,
                        col: end_col,
                    });
                    s.rex.rmm_matchcol.set(mcol);
                    s.rex.save_mmatch(rmp);
                });
                return 1;
            }
            None => {}
        }
    }

    LINE_SLOTS.with(|cell| {
        let mut st = cell.borrow_mut();
        st.cur_gen = st.cur_gen.wrapping_add(1);
    });
    init_regexec_multi(rmp, win, buf, lnum);
    let res = {
        let prog = rmp.regprog.opt().unwrap();
        let eng = prog.0.engine.borrow();
        match &*eng {
            RegProgEngine::Bt(bt) => bt_regexec_both(bt, None, col, tm, timed_out),
            RegProgEngine::Nfa(nfa) => nfa_regexec_both(nfa, None, col, tm, timed_out),
        }
    };
    RE_STATE.with(|s| {
        if res > 0 {
            s.rex.save_mmatch(rmp);
        } else {
            rmp.rmm_matchcol = s.rex.rmm_matchcol.get();
        }
    });
    res
}

fn vim_regexec_string(rmp: &mut Regmatch, line: Option<&[u8]>, col: Colnr, nl: bool) -> bool {
    let rex_in_use_save = RE_STATE.with(|s| s.rex_in_use.get());

    if rmp.regprog.re_in_use() {
        emsg(tr(E_RECURSIVE));
        return false;
    }
    rmp.regprog.set_re_in_use(true);

    let rex_save = rex_in_use_save.then(|| RE_STATE.with(|s| s.rex.snapshot()));
    RE_STATE.with(|s| s.rex_in_use.set(true));

    let mut result = exec_regmatch_nl(rmp, line, col, nl);
    rmp.regprog.set_re_in_use(false);

    if rmp.regprog.re_engine() == AUTOMATIC_ENGINE as u32 && result == NFA_TOO_EXPENSIVE {
        let save_p_re = opt_vars().p_re.get();
        let re_flags = rmp.regprog.re_flags() as i32;
        let pat_owned = rmp.regprog.nfa_pattern();

        opt_vars().p_re.set(OptInt::from(BACKTRACKING_ENGINE));
        report_re_switch(pat_owned.as_bytes());
        if let Some(new_prog) = vim_regcomp(pat_owned.as_bytes(), re_flags) {
            rmp.regprog.replace_from(&new_prog);
            rmp.regprog.set_re_in_use(true);
            result = exec_regmatch_nl(rmp, line, col, nl);
            rmp.regprog.set_re_in_use(false);
        }

        opt_vars().p_re.set(save_p_re);
    }

    RE_STATE.with(|s| s.rex_in_use.set(rex_in_use_save));
    if let Some(ref rex_save) = rex_save {
        RE_STATE.with(|s| s.rex.restore(rex_save));
    }

    result > 0
}

pub fn vim_regexec_prog(
    prog: Option<&Regprog>,
    ignore_case: bool,
    line: &[u8],
    col: Colnr,
) -> bool {
    let mut regmatch = Regmatch {
        regprog: RegprogPtr::from_ref(prog),
        rm_ic: ignore_case,
        ..Regmatch::new()
    };
    vim_regexec_string(&mut regmatch, Some(line), col, false)
}

pub fn vim_regexec(rmp: &mut Regmatch, line: &[u8], col: Colnr) -> bool {
    vim_regexec_string(rmp, Some(line), col, false)
}

pub fn vim_regexec_nl(rmp: &mut Regmatch, line: Option<&[u8]>, col: Colnr) -> bool {
    vim_regexec_string(rmp, line, col, true)
}

pub fn vim_regexec_multi(
    rmp: &mut Regmmatch,
    win: Option<&WinInfoInfo>,
    buf: &FileBuf,
    lnum: Linenr,
    col: Colnr,
    tm: Option<Proftime>,
    mut timed_out: Option<&mut i32>,
) -> i32 {
    if rmp.regprog.re_in_use() {
        emsg(tr(E_RECURSIVE));
        return 0;
    }
    rmp.regprog.set_re_in_use(true);

    let (rex_in_use_save, rex_save) = RE_STATE.with(|s| {
        let save = s.rex_in_use.replace(true);
        let snap = save.then(|| s.rex.snapshot());
        (save, snap)
    });

    let mut result = exec_regmmatch_multi(rmp, win, buf, lnum, col, tm, timed_out.as_deref_mut());
    rmp.regprog.set_re_in_use(false);

    if rmp.regprog.re_engine() == AUTOMATIC_ENGINE as u32 && result == NFA_TOO_EXPENSIVE {
        let save_p_re = opt_vars().p_re.get();
        let re_flags = rmp.regprog.re_flags() as i32;
        let pat_owned = rmp.regprog.nfa_pattern();

        opt_vars().p_re.set(OptInt::from(BACKTRACKING_ENGINE));

        report_re_switch(pat_owned.as_bytes());
        RE_STATE.with(|s| s.reg_do_extmatch.set(REX_ALL));
        let new_prog = vim_regcomp(pat_owned.as_bytes(), re_flags);
        RE_STATE.with(|s| s.reg_do_extmatch.set(0));

        if let Some(new_prog) = new_prog {
            rmp.regprog.replace_from(&new_prog);

            rmp.regprog.set_re_in_use(true);
            result = exec_regmmatch_multi(rmp, win, buf, lnum, col, tm, timed_out);
            rmp.regprog.set_re_in_use(false);
        }

        opt_vars().p_re.set(save_p_re);
    }

    RE_STATE.with(|s| {
        s.rex_in_use.set(rex_in_use_save);
        if let Some(ref rex_save) = rex_save {
            s.rex.restore(rex_save);
        }
        if result <= 0 {
            s.re_extmatch_out.set(None);
        }
    });

    if result <= 0 { 0 } else { result }
}

pub(crate) use self::nfa::{NfaLineMatcher, find_match_text_in_bytes, nfa_match_line_slice};

#[inline]
pub(crate) fn rex_in_use() -> bool {
    RE_STATE.with(|s| s.rex_in_use.get())
}

#[inline]
pub(crate) fn init_main_regex_buf(buf: &FileBuf) {
    RE_STATE.with(|s| {
        s.rex.set_buf_ref(buf);
    });
}

#[inline]
pub(crate) fn init_worker_regex_env(
    b_chartab: [u64; 4],
    isf_chartab: [u64; 4],
    isi_chartab: [u64; 4],
    p_mmp: OptInt,
) {
    crate::charset::set_global_chartabs(isf_chartab, isi_chartab);
    opt_vars().p_mmp.set(p_mmp);
    RE_STATE.with(|s| {
        s.rex.reg_chartab.set(b_chartab);
    });
}

#[inline]
pub(crate) fn with_pure_nfa_prog<R>(
    regprog: &RegprogPtr,
    f: impl FnOnce(&NfaRegprog) -> R,
) -> Option<R> {
    let prog = regprog.opt()?;
    let eng = prog.0.engine.borrow();
    match &*eng {
        RegProgEngine::Nfa(nfa) if nfa.is_pure_single_line() => Some(f(nfa)),
        _ => None,
    }
}

impl RegexpState {
    #[inline(always)]
    pub fn with_regparse_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        REGPARSE_BASE.with(|cell| {
            let base = cell.borrow();
            f(base.get(self.regparse_off.get()..).unwrap_or(&[]))
        })
    }
    #[inline(always)]
    pub fn regparse_byte(&self) -> u8 {
        self.with_regparse_bytes(|b| b.first().copied().unwrap_or(0))
    }
    #[inline(always)]
    pub fn regparse_byte_at(&self, idx: usize) -> u8 {
        self.with_regparse_bytes(|b| b.get(idx).copied().unwrap_or(0))
    }
    #[inline(always)]
    pub fn regparse_mb_adv(&self) {
        let step = self.with_regparse_bytes(|b| utfc_ptr2len(b)) as usize;
        self.regparse_off.set(self.regparse_off.get() + step);
    }
    #[inline(always)]
    pub fn regparse_prev_char(&self) {
        let off = self.regparse_off.get();
        let step = REGPARSE_BASE.with(|cell| {
            let base = cell.borrow();
            1 + crate::mbyte::utf_head_off_slice(&base, off - 1) as usize
        });
        self.regparse_off.set(off - step);
    }
    #[inline(always)]
    pub fn regparse_get_char_class(&self) -> i32 {
        let (res, adv) = self.with_regparse_bytes(|bytes| {
            let mut rem = bytes;
            let res = get_char_class(&mut rem);
            (res, bytes.len() - rem.len())
        });
        self.regparse_off.set(self.regparse_off.get() + adv);
        res
    }
    #[inline(always)]
    pub fn regparse_get_equi_class(&self) -> i32 {
        let (res, adv) = self.with_regparse_bytes(|bytes| {
            let mut rem = bytes;
            let res = get_equi_class(&mut rem);
            (res, bytes.len() - rem.len())
        });
        self.regparse_off.set(self.regparse_off.get() + adv);
        res
    }
    #[inline(always)]
    pub fn regparse_get_coll_element(&self) -> i32 {
        let (res, adv) = self.with_regparse_bytes(|bytes| {
            let mut rem = bytes;
            let res = get_coll_element(&mut rem);
            (res, bytes.len() - rem.len())
        });
        self.regparse_off.set(self.regparse_off.get() + adv);
        res
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magic_helpers_round_trip() {
        let c = b'*' as i32;
        let m = magic_fn(c);
        assert!(is_magic_fn(m));
        assert_eq!(un_magic(m), c);
        assert_eq!(no_magic(m), c);
        assert_eq!(no_magic(c), c);
        assert_eq!(toggle_magic(c), m);
        assert_eq!(toggle_magic(m), c);
    }

    #[test]
    fn re_multi_type_classifies_operators() {
        assert_eq!(re_multi_type(magic_fn(b'*' as i32)), MULTI_MULT);
        assert_eq!(re_multi_type(magic_fn(b'+' as i32)), MULTI_MULT);
        assert_eq!(re_multi_type(magic_fn(b'{' as i32)), MULTI_MULT);
        assert_eq!(re_multi_type(magic_fn(b'=' as i32)), MULTI_ONE);
        assert_eq!(re_multi_type(magic_fn(b'?' as i32)), MULTI_ONE);
        assert_eq!(re_multi_type(magic_fn(b'@' as i32)), MULTI_ONE);
        assert_eq!(re_multi_type(b'*' as i32), NOT_MULTI);
    }

    #[test]
    fn get_char_class_bits_recognizes_digit_and_hex() {
        let mut newl = false;
        let digits = b"0-9]";
        assert_eq!(get_char_class_bits(digits, &mut newl), CLASS_O9);
        assert!(!newl);

        let hex_nl = b"^0-9a-fA-F\\n]";
        assert_eq!(
            get_char_class_bits(hex_nl, &mut newl),
            CLASS_NOT | CLASS_O9 | CLASS_AF_CONST | CLASS_AF
        );
        assert!(newl);
    }

    #[test]
    fn byte_slice_skip_and_exec_work_without_trailing_nul() {
        let _guard = crate::globals::TEST_GLOBAL_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let raw_cmd = b"foo\\/bar/baz/g";
        let rem = skip_regexp(&raw_cmd[..12], b'/' as i32, 1);
        assert_eq!(rem, b"/baz");
        assert_eq!(
            skip_regexp_err(&raw_cmd[..12], b'/' as i32, 1),
            Some(&b"/baz"[..])
        );

        let pat_buf = b"ba[rz]EXTRA";
        let line_buf = b"xxbarzz";
        let mut rm = Regmatch::new();
        rm.set_prog(vim_regcomp(&pat_buf[..6], RE_MAGIC + RE_STRING));
        assert!(!rm.regprog.is_null());
        assert!(vim_regexec(&mut rm, &line_buf[..5], 0));
        assert_eq!(rm.start_offset(0, &line_buf[..5]), 2);
        assert_eq!(rm.end_offset(0, &line_buf[..5]), 5);
        assert!(!vim_regexec(&mut rm, &line_buf[..4], 0));
        rm.free_prog();
    }

    #[test]
    fn nfa_line_matcher_reuses_snapshot_and_recovers_after_slot_replacement() {
        let _guard = crate::globals::TEST_GLOBAL_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _editor = crate::main_init::test_editor();
        let prog = RegprogPtr::from_box(vim_regcomp(b"\\%#=2a\\+", RE_MAGIC));
        with_pure_nfa_prog(&prog, |nfa| {
            let mut matcher = NfaLineMatcher::new(nfa, b"a-a-a-a\0", false, 0);
            assert_eq!(matcher.find(0), Ok(Some((0, 1))));
            let generation = LINE_SLOTS.with(|cell| cell.borrow().cur_gen);
            assert_eq!(matcher.find(2), Ok(Some((2, 3))));
            assert_eq!(LINE_SLOTS.with(|cell| cell.borrow().cur_gen), generation);

            // Another clean-line match resets the same slot. Reload our own
            // immutable line, rather than matching against the replacement.
            assert_eq!(
                nfa_match_line_slice(nfa, b"aaa\0", 0, false, 0),
                Ok(Some((0, 3)))
            );
            assert_eq!(matcher.find(4), Ok(Some((4, 5))));
            let generation = LINE_SLOTS.with(|cell| cell.borrow().cur_gen);

            // Generic regex input can evict slot zero without changing the
            // generation. Address/length validation must catch this too.
            let other_lines: Vec<_> = (0..REG_LINE_SLOTS)
                .map(|i| format!("other line {i}"))
                .collect();
            for line in &other_lines {
                reg_line_from_bytes(line.as_bytes());
            }
            assert_eq!(LINE_SLOTS.with(|cell| cell.borrow().cur_gen), generation);
            assert_eq!(matcher.find(6), Ok(Some((6, 7))));
            assert_eq!(matcher.find(7), Ok(None));
        })
        .expect("expected pure NFA program");
    }

    #[test]
    fn nfa_line_matcher_preserves_automatic_engine_failure_after_a_match() {
        let _guard = crate::globals::TEST_GLOBAL_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _editor = crate::main_init::test_editor();
        let prog = RegprogPtr::from_box(vim_regcomp(b"\\%#=0a\\+", RE_MAGIC));
        with_pure_nfa_prog(&prog, |nfa| {
            assert_eq!(nfa.re_engine, AUTOMATIC_ENGINE as u32);
            let mut text = b"a-".to_vec();
            text.extend(std::iter::repeat_n(b'a', NFA_MAX_STATES as usize));
            text.push(0);
            let mut matcher = NfaLineMatcher::new(nfa, &text, false, 0);
            assert_eq!(matcher.find(0), Ok(Some((0, 1))));
            let generation = LINE_SLOTS.with(|cell| cell.borrow().cur_gen);
            // The deterministic state-count budget, not a wall-clock limit,
            // asks the caller to discard partial results and retry with BT.
            assert_eq!(matcher.find(2), Err(()));
            assert_eq!(LINE_SLOTS.with(|cell| cell.borrow().cur_gen), generation);
            assert_eq!(matcher.find(0), Ok(Some((0, 1))));
        })
        .expect("expected automatic pure NFA program");
    }

    #[test]
    fn nfa_line_matcher_preserves_scalar_matching_and_limits() {
        let _guard = crate::globals::TEST_GLOBAL_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _editor = crate::main_init::test_editor();
        let cases: &[(&[u8], &[u8], bool)] = &[
            (b"a\\+", b"a-aa-ba", false),
            (b"\\(a\\)\\1", b"a-aa-aaa", false),
            (b"a*", b"ba-a", false),
            (b"$", b"ab", false),
            (b"^a", b"aa", false),
            (b"a-", b"a-a-", false),
            (b"\\ca\\+", b"AaBA", false),
            (b"\\Ca\\+", b"AaBA", true),
            ("漢\\+".as_bytes(), "x漢漢-漢".as_bytes(), false),
            (b".", b"\xff\xe2\x82", false),
        ];
        for &(pattern, text, default_ic) in cases {
            let prog = RegprogPtr::from_box(vim_regcomp(pattern, RE_MAGIC));
            with_pure_nfa_prog(&prog, |nfa| {
                let terminated = crate::memory::bytes_to_cstring(text);
                for bytes in [text, terminated.as_bytes_with_nul()] {
                    for maxcol in [0, 1, 3] {
                        let mut matcher = NfaLineMatcher::new(nfa, bytes, default_ic, maxcol);
                        for col in 0..=text.len() as Colnr {
                            let expected =
                                nfa_match_line_slice(nfa, bytes, col, default_ic, maxcol);
                            assert_eq!(
                                matcher.find(col),
                                expected,
                                "pattern {pattern:?}, col {col}"
                            );
                        }
                    }
                }
            })
            .expect("expected pure NFA program");
        }
    }

    #[test]
    fn nfa_regprog_is_send_sync_and_matches_concurrently_across_threads() {
        let _guard = crate::globals::TEST_GLOBAL_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _editor = crate::main_init::test_editor();

        let prog = vim_regcomp(b"^\\s*fn\\s\\+\\(\\w\\+\\)_item_[0-9]\\+$", RE_MAGIC).unwrap();
        let b_chartab = curbuf().b_chartab.get();
        let (isf_chartab, isi_chartab) = crate::charset::get_global_chartabs();
        let p_mmp = opt_vars().p_mmp.get();

        with_pure_nfa_prog(&RegprogPtr::from_box(Some(prog)), |nfa| {
            let results: Vec<Vec<(usize, Colnr, Colnr)>> = std::thread::scope(|s| {
                let mut handles = Vec::new();
                for t in 0..4usize {
                    handles.push(s.spawn(move || {
                        init_worker_regex_env(b_chartab, isf_chartab, isi_chartab, p_mmp);
                        let mut matches = Vec::new();
                        for i in 0..200usize {
                            let line = if i % 10 == t {
                                format!("  fn worker_{t}_item_{i}")
                            } else {
                                format!("  let non_matching_line = {i};")
                            };
                            if let Ok(Some((sc, ec))) =
                                nfa_match_line_slice(nfa, line.as_bytes(), 0, false, 0)
                            {
                                matches.push((i, sc, ec));
                            }
                        }
                        matches
                    }));
                }
                handles.into_iter().map(|h| h.join().unwrap()).collect()
            });

            for (t, worker_matches) in results.into_iter().enumerate() {
                assert_eq!(worker_matches.len(), 20);
                for (k, (i, sc, ec)) in worker_matches.into_iter().enumerate() {
                    let expected_i = k * 10 + t;
                    let expected_len = format!("  fn worker_{t}_item_{expected_i}").len() as Colnr;
                    assert_eq!(i, expected_i);
                    assert_eq!(sc, 0);
                    assert_eq!(ec, expected_len);
                }
            }
        })
        .expect("expected pure single-line NFA program");
    }
}
