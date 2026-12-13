#![forbid(unsafe_code)]

//! NFA regular expression engine (`src/nvim/regexp.c`).

use crate::message::{semsg, siemsg};
use std::ffi::CStr;
use std::mem::size_of;
use std::ops::Range;

use super::*;

#[path = "regexp_dfa.rs"]
mod dfa;

pub(super) use self::dfa::{DfaCache, DfaRun};

const NFA_ADD_NL: i32 = 31;

const NFA_SPLIT: i32 = -1024;
const NFA_MATCH: i32 = NFA_SPLIT + 1;
const NFA_EMPTY: i32 = NFA_SPLIT + 2;

const NFA_START_COLL: i32 = NFA_SPLIT + 3;
const NFA_END_COLL: i32 = NFA_SPLIT + 4;
const NFA_START_NEG_COLL: i32 = NFA_SPLIT + 5;
const NFA_END_NEG_COLL: i32 = NFA_SPLIT + 6;
const NFA_RANGE: i32 = NFA_SPLIT + 7;
const NFA_RANGE_MIN: i32 = NFA_SPLIT + 8;
const NFA_RANGE_MAX: i32 = NFA_SPLIT + 9;

const NFA_CONCAT: i32 = NFA_SPLIT + 10;
const NFA_OR: i32 = NFA_SPLIT + 11;
const NFA_STAR: i32 = NFA_SPLIT + 12;
const NFA_STAR_NONGREEDY: i32 = NFA_SPLIT + 13;
const NFA_QUEST: i32 = NFA_SPLIT + 14;
const NFA_QUEST_NONGREEDY: i32 = NFA_SPLIT + 15;

const NFA_BOL: i32 = NFA_SPLIT + 16;
const NFA_EOL: i32 = NFA_SPLIT + 17;
const NFA_BOW: i32 = NFA_SPLIT + 18;
const NFA_EOW: i32 = NFA_SPLIT + 19;
const NFA_BOF: i32 = NFA_SPLIT + 20;
const NFA_EOF: i32 = NFA_SPLIT + 21;
const NFA_NEWL: i32 = NFA_SPLIT + 22;
const NFA_ZSTART: i32 = NFA_SPLIT + 23;
const NFA_ZEND: i32 = NFA_SPLIT + 24;
const NFA_NOPEN: i32 = NFA_SPLIT + 25;
const NFA_NCLOSE: i32 = NFA_SPLIT + 26;
const NFA_START_INVISIBLE: i32 = NFA_SPLIT + 27;
const NFA_START_INVISIBLE_FIRST: i32 = NFA_SPLIT + 28;
const NFA_START_INVISIBLE_NEG: i32 = NFA_SPLIT + 29;
const NFA_START_INVISIBLE_NEG_FIRST: i32 = NFA_SPLIT + 30;
const NFA_START_INVISIBLE_BEFORE: i32 = NFA_SPLIT + 31;
const NFA_START_INVISIBLE_BEFORE_FIRST: i32 = NFA_SPLIT + 32;
const NFA_START_INVISIBLE_BEFORE_NEG: i32 = NFA_SPLIT + 33;
const NFA_START_INVISIBLE_BEFORE_NEG_FIRST: i32 = NFA_SPLIT + 34;
const NFA_START_PATTERN: i32 = NFA_SPLIT + 35;
const NFA_END_INVISIBLE: i32 = NFA_SPLIT + 36;
const NFA_END_INVISIBLE_NEG: i32 = NFA_SPLIT + 37;
const NFA_END_PATTERN: i32 = NFA_SPLIT + 38;
const NFA_COMPOSING: i32 = NFA_SPLIT + 39;
const NFA_END_COMPOSING: i32 = NFA_SPLIT + 40;
const NFA_ANY_COMPOSING: i32 = NFA_SPLIT + 41;
const NFA_OPT_CHARS: i32 = NFA_SPLIT + 42;

const NFA_PREV_ATOM_NO_WIDTH: i32 = NFA_SPLIT + 43;
const NFA_PREV_ATOM_NO_WIDTH_NEG: i32 = NFA_SPLIT + 44;
const NFA_PREV_ATOM_JUST_BEFORE: i32 = NFA_SPLIT + 45;
const NFA_PREV_ATOM_JUST_BEFORE_NEG: i32 = NFA_SPLIT + 46;
const NFA_PREV_ATOM_LIKE_PATTERN: i32 = NFA_SPLIT + 47;

const NFA_BACKREF1: i32 = NFA_SPLIT + 48;
const NFA_BACKREF9: i32 = NFA_SPLIT + 56;
const NFA_ZREF1: i32 = NFA_SPLIT + 57;
const NFA_ZREF9: i32 = NFA_SPLIT + 65;
const NFA_SKIP: i32 = NFA_SPLIT + 66;

const NFA_MOPEN: i32 = NFA_SPLIT + 67;
const NFA_MOPEN1: i32 = NFA_SPLIT + 68;
const NFA_MOPEN9: i32 = NFA_SPLIT + 76;

const NFA_MCLOSE: i32 = NFA_SPLIT + 77;
const NFA_MCLOSE9: i32 = NFA_SPLIT + 86;

const NFA_ZOPEN: i32 = NFA_SPLIT + 87;
const NFA_ZOPEN9: i32 = NFA_SPLIT + 96;

const NFA_ZCLOSE: i32 = NFA_SPLIT + 97;
const NFA_ZCLOSE1: i32 = NFA_SPLIT + 98;
const NFA_ZCLOSE9: i32 = NFA_SPLIT + 106;

const NFA_ANY: i32 = NFA_SPLIT + 107;
const NFA_IDENT: i32 = NFA_SPLIT + 108;
const NFA_SIDENT: i32 = NFA_SPLIT + 109;
const NFA_KWORD: i32 = NFA_SPLIT + 110;
const NFA_SKWORD: i32 = NFA_SPLIT + 111;
const NFA_FNAME: i32 = NFA_SPLIT + 112;
const NFA_SFNAME: i32 = NFA_SPLIT + 113;
const NFA_PRINT: i32 = NFA_SPLIT + 114;
const NFA_SPRINT: i32 = NFA_SPLIT + 115;
const NFA_WHITE: i32 = NFA_SPLIT + 116;
const NFA_NWHITE: i32 = NFA_SPLIT + 117;
const NFA_DIGIT: i32 = NFA_SPLIT + 118;
const NFA_NDIGIT: i32 = NFA_SPLIT + 119;
const NFA_HEX: i32 = NFA_SPLIT + 120;
const NFA_NHEX: i32 = NFA_SPLIT + 121;
const NFA_OCTAL: i32 = NFA_SPLIT + 122;
const NFA_NOCTAL: i32 = NFA_SPLIT + 123;
const NFA_WORD: i32 = NFA_SPLIT + 124;
const NFA_NWORD: i32 = NFA_SPLIT + 125;
const NFA_HEAD: i32 = NFA_SPLIT + 126;
const NFA_NHEAD: i32 = NFA_SPLIT + 127;
const NFA_ALPHA: i32 = NFA_SPLIT + 128;
const NFA_NALPHA: i32 = NFA_SPLIT + 129;
const NFA_LOWER: i32 = NFA_SPLIT + 130;
const NFA_NLOWER: i32 = NFA_SPLIT + 131;
const NFA_UPPER: i32 = NFA_SPLIT + 132;
const NFA_NUPPER: i32 = NFA_SPLIT + 133;
const NFA_LOWER_IC: i32 = NFA_SPLIT + 134;
const NFA_NLOWER_IC: i32 = NFA_SPLIT + 135;
const NFA_UPPER_IC: i32 = NFA_SPLIT + 136;
const NFA_NUPPER_IC: i32 = NFA_SPLIT + 137;

const NFA_FIRST_NL: i32 = NFA_ANY + NFA_ADD_NL;
const NFA_LAST_NL: i32 = NFA_NUPPER_IC + NFA_ADD_NL;

const NFA_CURSOR: i32 = NFA_LAST_NL + 1;
const NFA_LNUM: i32 = NFA_CURSOR + 1;
const NFA_LNUM_GT: i32 = NFA_CURSOR + 2;
const NFA_LNUM_LT: i32 = NFA_CURSOR + 3;
const NFA_COL: i32 = NFA_CURSOR + 4;
const NFA_COL_GT: i32 = NFA_CURSOR + 5;
const NFA_COL_LT: i32 = NFA_CURSOR + 6;
const NFA_VCOL: i32 = NFA_CURSOR + 7;
const NFA_VCOL_GT: i32 = NFA_CURSOR + 8;
const NFA_VCOL_LT: i32 = NFA_CURSOR + 9;
const NFA_MARK: i32 = NFA_CURSOR + 10;
const NFA_MARK_GT: i32 = NFA_CURSOR + 11;
const NFA_MARK_LT: i32 = NFA_CURSOR + 12;
const NFA_VISUAL: i32 = NFA_CURSOR + 13;

const NFA_CLASS_ALNUM: i32 = NFA_CURSOR + 14;
const NFA_CLASS_ALPHA: i32 = NFA_CURSOR + 15;
const NFA_CLASS_BLANK: i32 = NFA_CURSOR + 16;
const NFA_CLASS_CNTRL: i32 = NFA_CURSOR + 17;
const NFA_CLASS_DIGIT: i32 = NFA_CURSOR + 18;
const NFA_CLASS_GRAPH: i32 = NFA_CURSOR + 19;
const NFA_CLASS_LOWER: i32 = NFA_CURSOR + 20;
const NFA_CLASS_PRINT: i32 = NFA_CURSOR + 21;
const NFA_CLASS_PUNCT: i32 = NFA_CURSOR + 22;
const NFA_CLASS_SPACE: i32 = NFA_CURSOR + 23;
const NFA_CLASS_UPPER: i32 = NFA_CURSOR + 24;
const NFA_CLASS_XDIGIT: i32 = NFA_CURSOR + 25;
const NFA_CLASS_TAB: i32 = NFA_CURSOR + 26;
const NFA_CLASS_RETURN: i32 = NFA_CURSOR + 27;
const NFA_CLASS_BACKSPACE: i32 = NFA_CURSOR + 28;
const NFA_CLASS_ESCAPE: i32 = NFA_CURSOR + 29;
const NFA_CLASS_IDENT: i32 = NFA_CURSOR + 30;
const NFA_CLASS_KEYWORD: i32 = NFA_CURSOR + 31;
const NFA_CLASS_FNAME: i32 = NFA_CURSOR + 32;

const NFA_POSTFIX_KEEP: usize = 10000;

const NFA_PIM_UNUSED: i32 = 0;
const NFA_PIM_TODO: i32 = 1;
const NFA_PIM_MATCH: i32 = 2;
const NFA_PIM_NOMATCH: i32 = 3;

const ADDSTATE_HERE_OFFSET: i32 = 10;

static NFA_CLASSCODES: [i32; 27] = [
    NFA_ANY, NFA_IDENT, NFA_SIDENT, NFA_KWORD, NFA_SKWORD, NFA_FNAME, NFA_SFNAME, NFA_PRINT,
    NFA_SPRINT, NFA_WHITE, NFA_NWHITE, NFA_DIGIT, NFA_NDIGIT, NFA_HEX, NFA_NHEX, NFA_OCTAL,
    NFA_NOCTAL, NFA_WORD, NFA_NWORD, NFA_HEAD, NFA_NHEAD, NFA_ALPHA, NFA_NALPHA, NFA_LOWER,
    NFA_NLOWER, NFA_UPPER, NFA_NUPPER,
];

const E_NUL_FOUND: &CStr = c"E865: (NFA) Regexp end encountered prematurely";
const E_MISPLACED: &CStr = c"E866: (NFA regexp) Misplaced %c";
const E_ILL_CHAR_CLASS: &CStr = c"E877: (NFA regexp) Invalid character class: %lld";
const E_VALUE_TOO_LARGE: &CStr = c"E951: \\% value too large";

/// Allocations a thread reuses from one match to the next.
struct RegexpNfaState {
    rec_listbuf: std::cell::RefCell<Vec<[Vec<NfaThread>; 2]>>,
    lastlist_buf: std::cell::RefCell<Vec<[i32; 2]>>,
}

impl RegexpNfaState {
    const fn new() -> Self {
        Self {
            rec_listbuf: std::cell::RefCell::new(Vec::new()),
            lastlist_buf: std::cell::RefCell::new(Vec::new()),
        }
    }
}

std::thread_local! {
    static NFA_STATE: RegexpNfaState = const { RegexpNfaState::new() };
}

#[inline(always)]
fn nfa_st<R>(f: impl FnOnce(&RegexpNfaState) -> R) -> R {
    NFA_STATE.with(f)
}

#[inline(always)]
fn emit_fn(c: i32) {
    POST_VEC.with(|cell| cell.borrow_mut().push(c));
}

#[inline(always)]
fn emit2(c: i32) {
    emit_fn(c);
    emit_fn(NFA_CONCAT);
}

fn nfa_regcomp_start(expr: &[u8], re_flags: i32) {
    RE_STATE.with(|re_s| {
        re_s.nstate.set(0);
        re_s.istate.set(0);
        let nstate_max = (crate::memory::bytes_until_nul(expr).len() + 1) * 25 + 1000;
        POST_VEC.with(|cell| {
            let mut pv = cell.borrow_mut();
            pv.clear();
            pv.reserve(nstate_max);
        });
        re_s.wants_nfa.set(false);
        re_s.nfa_has_zend.set(false);
        re_s.nfa_has_backref.set(false);
        re_s.nfa_reg_parse_depth.set(0);

        regcomp_start(expr, re_flags);
    })
}

fn nfa_get_reganch(states: &[NfaState], start: Option<usize>, depth: i32) -> bool {
    let mut p = start;
    if depth > 4 {
        return false;
    }
    while let Some(idx) = p {
        let st = states[idx];
        match st.c {
            NFA_BOL | NFA_BOF => return true,
            NFA_ZSTART | NFA_ZEND | NFA_CURSOR | NFA_VISUAL | NFA_NOPEN => {
                p = st.out;
            }
            c if (NFA_MOPEN..=NFA_MOPEN9).contains(&c) || (NFA_ZOPEN..=NFA_ZOPEN9).contains(&c) => {
                p = st.out;
            }
            NFA_SPLIT => {
                return nfa_get_reganch(states, st.out, depth + 1)
                    && nfa_get_reganch(states, st.out1, depth + 1);
            }
            _ => return false,
        }
    }
    false
}

fn nfa_get_regstart(states: &[NfaState], start: Option<usize>, depth: i32) -> Option<RegStart> {
    let mut p = start;
    if depth > 4 {
        return None;
    }
    while let Some(idx) = p {
        let st = states[idx];
        match st.c {
            NFA_BOL | NFA_BOF | NFA_BOW | NFA_EOW | NFA_ZSTART | NFA_ZEND | NFA_CURSOR
            | NFA_VISUAL | NFA_LNUM | NFA_LNUM_GT | NFA_LNUM_LT | NFA_COL | NFA_COL_GT
            | NFA_COL_LT | NFA_VCOL | NFA_VCOL_GT | NFA_VCOL_LT | NFA_MARK | NFA_MARK_GT
            | NFA_MARK_LT | NFA_NOPEN => {
                p = st.out;
            }
            c if (NFA_MOPEN..=NFA_MOPEN9).contains(&c) || (NFA_ZOPEN..=NFA_ZOPEN9).contains(&c) => {
                p = st.out;
            }
            NFA_SPLIT => {
                let first = nfa_get_regstart(states, st.out, depth + 1)?;
                let second = nfa_get_regstart(states, st.out1, depth + 1)?;
                return first.union(second);
            }
            c => {
                if c > 0 {
                    return Some(RegStart::Char(c));
                }
                return None;
            }
        }
    }
    None
}

fn nfa_get_match_text(states: &[NfaState], start: Option<usize>) -> Option<std::ffi::CString> {
    let start_idx = start?;
    let mut p = start_idx;
    let mut len: usize = 0;

    if states[p].c != NFA_MOPEN {
        return None;
    }
    p = states[p].out?;
    while states[p].c > 0 {
        len += utf_char2len(states[p].c) as usize;
        p = states[p].out?;
    }
    let out_idx = states[p].out?;
    if states[p].c != NFA_MCLOSE || states[out_idx].c != NFA_MATCH {
        return None;
    }

    let mut ret = vec![0u8; len];
    p = states[states[start_idx].out?].out?;
    let mut actual_len = 0usize;
    while states[p].c > 0 {
        actual_len += utf_char2bytes(states[p].c, &mut ret[actual_len..]) as usize;
        p = states[p].out?;
    }
    ret.truncate(actual_len);
    std::ffi::CString::new(ret).ok()
}

fn nfa_recognize_char_class(slice: &[u8], mut extra_newl: i32) -> Option<i32> {
    let mut newl = false;
    let config = get_char_class_bits(slice, &mut newl);
    if config < 0 {
        return None;
    }
    if extra_newl == 1 {
        newl = true;
    }
    if newl {
        extra_newl = NFA_ADD_NL;
    }
    if config == CLASS_O9 {
        Some(extra_newl + NFA_DIGIT)
    } else if config == (CLASS_NOT | CLASS_O9) {
        Some(extra_newl + NFA_NDIGIT)
    } else if config == (CLASS_AF_CONST | CLASS_AF | CLASS_O9) {
        Some(extra_newl + NFA_HEX)
    } else if config == (CLASS_NOT | CLASS_AF_CONST | CLASS_AF | CLASS_O9) {
        Some(extra_newl + NFA_NHEX)
    } else if config == CLASS_O7 {
        Some(extra_newl + NFA_OCTAL)
    } else if config == (CLASS_NOT | CLASS_O7) {
        Some(extra_newl + NFA_NOCTAL)
    } else if config == (CLASS_AZ_CONST | CLASS_AZ | CLASS_O9 | CLASS_UNDERSCORE) {
        Some(extra_newl + NFA_WORD)
    } else if config == (CLASS_NOT | CLASS_AZ_CONST | CLASS_AZ | CLASS_O9 | CLASS_UNDERSCORE) {
        Some(extra_newl + NFA_NWORD)
    } else if config == (CLASS_AZ_CONST | CLASS_AZ | CLASS_UNDERSCORE) {
        Some(extra_newl + NFA_HEAD)
    } else if config == (CLASS_NOT | CLASS_AZ_CONST | CLASS_AZ | CLASS_UNDERSCORE) {
        Some(extra_newl + NFA_NHEAD)
    } else if config == (CLASS_AZ_CONST | CLASS_AZ) {
        Some(extra_newl + NFA_ALPHA)
    } else if config == (CLASS_NOT | CLASS_AZ_CONST | CLASS_AZ) {
        Some(extra_newl + NFA_NALPHA)
    } else if config == CLASS_AZ_CONST {
        Some(extra_newl + NFA_LOWER_IC)
    } else if config == (CLASS_NOT | CLASS_AZ_CONST) {
        Some(extra_newl + NFA_NLOWER_IC)
    } else if config == CLASS_AZ {
        Some(extra_newl + NFA_UPPER_IC)
    } else if config == (CLASS_NOT | CLASS_AZ) {
        Some(extra_newl + NFA_NUPPER_IC)
    } else {
        None
    }
}

#[rustfmt::skip]
fn nfa_emit_equi_class(c: i32) {
    match c {
            0x41 | 0xc0 | 0xc1 | 0xc2 | 0xc3 | 0xc4 | 0xc5 | 0x100 | 0x102 | 0x104 | 0x1cd
            | 0x1de | 0x1e0 | 0x1fa | 0x200 | 0x202 | 0x226 | 0x23a | 0x1e00 | 0x1ea0 | 0x1ea2
            | 0x1ea4 | 0x1ea6 | 0x1ea8 | 0x1eaa | 0x1eac | 0x1eae | 0x1eb0 | 0x1eb2 | 0x1eb4
            | 0x1eb6 => {
                emit2(b'A' as i32); emit2(0xc0); emit2(0xc1);
                emit2(0xc2); emit2(0xc3);
                emit2(0xc4); emit2(0xc5);
                emit2(0x100); emit2(0x102); emit2(0x104);
                emit2(0x1cd); emit2(0x1de); emit2(0x1e0);
                emit2(0x1fa); emit2(0x200); emit2(0x202);
                emit2(0x226); emit2(0x23a); emit2(0x1e00);
                emit2(0x1ea0); emit2(0x1ea2); emit2(0x1ea4);
                emit2(0x1ea6); emit2(0x1ea8); emit2(0x1eaa);
                emit2(0x1eac); emit2(0x1eae); emit2(0x1eb0);
                emit2(0x1eb2); emit2(0x1eb6); emit2(0x1eb4);
                return;
            }
            0x42 | 0x181 | 0x243 | 0x1e02 | 0x1e04 | 0x1e06 => {
                emit2(b'B' as i32);
                emit2(0x181); emit2(0x243); emit2(0x1e02);
                emit2(0x1e04); emit2(0x1e06);
                return;
            }
            0x43 | 0xc7 | 0x106 | 0x108 | 0x10a | 0x10c | 0x187 | 0x23b | 0x1e08 | 0xa792 => {
                emit2(b'C' as i32); emit2(0xc7);
                emit2(0x106); emit2(0x108); emit2(0x10a);
                emit2(0x10c); emit2(0x187); emit2(0x23b);
                emit2(0x1e08); emit2(0xa792);
                return;
            }
            0x44 | 0x10e | 0x110 | 0x18a | 0x1e0a | 0x1e0c | 0x1e0e | 0x1e10 | 0x1e12 => {
                emit2(b'D' as i32); emit2(0x10e); emit2(0x110); emit2(0x18a);
                emit2(0x1e0a); emit2(0x1e0c); emit2(0x1e0e);
                emit2(0x1e10); emit2(0x1e12);
                return;
            }
            0x45 | 0xc8 | 0xc9 | 0xca | 0xcb | 0x112 | 0x114 | 0x116 | 0x118 | 0x11a | 0x204
            | 0x206 | 0x228 | 0x246 | 0x1e14 | 0x1e16 | 0x1e18 | 0x1e1a | 0x1e1c | 0x1eb8
            | 0x1eba | 0x1ebc | 0x1ebe | 0x1ec0 | 0x1ec2 | 0x1ec4 | 0x1ec6 => {
                emit2(b'E' as i32); emit2(0xc8); emit2(0xc9);
                emit2(0xca); emit2(0xcb);
                emit2(0x112); emit2(0x114); emit2(0x116);
                emit2(0x118); emit2(0x11a); emit2(0x204);
                emit2(0x206); emit2(0x228); emit2(0x246);
                emit2(0x1e14); emit2(0x1e16); emit2(0x1e18);
                emit2(0x1e1a); emit2(0x1e1c); emit2(0x1eb8);
                emit2(0x1eba); emit2(0x1ebc); emit2(0x1ebe);
                emit2(0x1ec0); emit2(0x1ec2); emit2(0x1ec4);
                emit2(0x1ec6);
                return;
            }
            0x46 | 0x191 | 0x1e1e | 0xa798 => {
                emit2(b'F' as i32); emit2(0x191); emit2(0x1e1e); emit2(0xa798);
                return;
            }
            0x47 | 0x11c | 0x11e | 0x120 | 0x122 | 0x193 | 0x1e4 | 0x1e6 | 0x1f4 | 0x1e20
            | 0xa7a0 => {
                emit2(b'G' as i32); emit2(0x11c); emit2(0x11e); emit2(0x120);
                emit2(0x122); emit2(0x193); emit2(0x1e4);
                emit2(0x1e6); emit2(0x1f4); emit2(0x1e20);
                emit2(0xa7a0);
                return;
            }
            0x48 | 0x124 | 0x126 | 0x21e | 0x1e22 | 0x1e24 | 0x1e26 | 0x1e28 | 0x1e2a | 0x2c67 => {
                emit2(b'H' as i32); emit2(0x124); emit2(0x126); emit2(0x21e);
                emit2(0x1e22); emit2(0x1e24); emit2(0x1e26);
                emit2(0x1e28); emit2(0x1e2a); emit2(0x2c67);
                return;
            }
            0x49 | 0xcc | 0xcd | 0xce | 0xcf | 0x128 | 0x12a | 0x12c | 0x12e | 0x130 | 0x197
            | 0x1cf | 0x208 | 0x20a | 0x1e2c | 0x1e2e | 0x1ec8 | 0x1eca => {
                emit2(b'I' as i32); emit2(0xcc); emit2(0xcd);
                emit2(0xce); emit2(0xcf);
                emit2(0x128); emit2(0x12a); emit2(0x12c);
                emit2(0x12e); emit2(0x130); emit2(0x197);
                emit2(0x1cf); emit2(0x208); emit2(0x20a);
                emit2(0x1e2c); emit2(0x1e2e); emit2(0x1ec8);
                emit2(0x1eca);
                return;
            }
            0x4a | 0x134 | 0x248 => {
                emit2(b'J' as i32); emit2(0x134); emit2(0x248);
                return;
            }
            0x4b | 0x136 | 0x198 | 0x1e8 | 0x1e30 | 0x1e32 | 0x1e34 | 0x2c69 | 0xa740 => {
                emit2(b'K' as i32); emit2(0x136); emit2(0x198); emit2(0x1e8);
                emit2(0x1e30); emit2(0x1e32); emit2(0x1e34);
                emit2(0x2c69); emit2(0xa740);
                return;
            }
            0x4c | 0x139 | 0x13b | 0x13d | 0x13f | 0x141 | 0x23d | 0x1e36 | 0x1e38 | 0x1e3a
            | 0x1e3c | 0x2c60 => {
                emit2(b'L' as i32); emit2(0x139); emit2(0x13b);
                emit2(0x13d); emit2(0x13f); emit2(0x141);
                emit2(0x23d); emit2(0x1e36); emit2(0x1e38);
                emit2(0x1e3a); emit2(0x1e3c); emit2(0x2c60);
                return;
            }
            0x4d | 0x1e3e | 0x1e40 | 0x1e42 => {
                emit2(b'M' as i32); emit2(0x1e3e); emit2(0x1e40);
                emit2(0x1e42);
                return;
            }
            0x4e | 0xd1 | 0x143 | 0x145 | 0x147 | 0x1f8 | 0x1e44 | 0x1e46 | 0x1e48 | 0x1e4a
            | 0xa7a4 => {
                emit2(b'N' as i32); emit2(0xd1);
                emit2(0x143); emit2(0x145); emit2(0x147);
                emit2(0x1f8); emit2(0x1e44); emit2(0x1e46);
                emit2(0x1e48); emit2(0x1e4a); emit2(0xa7a4);
                return;
            }
            0x4f | 0xd2 | 0xd3 | 0xd4 | 0xd5 | 0xd6 | 0xd8 | 0x14c | 0x14e | 0x150 | 0x19f
            | 0x1a0 | 0x1d1 | 0x1ea | 0x1ec | 0x1fe | 0x20c | 0x20e | 0x22a | 0x22c | 0x22e
            | 0x230 | 0x1e4c | 0x1e4e | 0x1e50 | 0x1e52 | 0x1ecc | 0x1ece | 0x1ed0 | 0x1ed2
            | 0x1ed4 | 0x1ed6 | 0x1ed8 | 0x1eda | 0x1edc | 0x1ede | 0x1ee0 | 0x1ee2 => {
                emit2(b'O' as i32); emit2(0xd2); emit2(0xd3);
                emit2(0xd4); emit2(0xd5);
                emit2(0xd6); emit2(0xd8);
                emit2(0x14c); emit2(0x14e); emit2(0x150);
                emit2(0x19f); emit2(0x1a0); emit2(0x1d1);
                emit2(0x1ea); emit2(0x1ec); emit2(0x1fe);
                emit2(0x20c); emit2(0x20e); emit2(0x22a);
                emit2(0x22c); emit2(0x22e); emit2(0x230);
                emit2(0x1e4c); emit2(0x1e4e); emit2(0x1e50);
                emit2(0x1e52); emit2(0x1ecc); emit2(0x1ece);
                emit2(0x1ed0); emit2(0x1ed2); emit2(0x1ed4);
                emit2(0x1ed6); emit2(0x1ed8); emit2(0x1eda);
                emit2(0x1edc); emit2(0x1ede); emit2(0x1ee0);
                emit2(0x1ee2);
                return;
            }
            0x50 | 0x1a4 | 0x1e54 | 0x1e56 | 0x2c63 => {
                emit2(b'P' as i32); emit2(0x1a4); emit2(0x1e54); emit2(0x1e56);
                emit2(0x2c63);
                return;
            }
            0x51 | 0x24a => {
                emit2(b'Q' as i32); emit2(0x24a);
                return;
            }
            0x52 | 0x154 | 0x156 | 0x158 | 0x210 | 0x212 | 0x24c | 0x1e58 | 0x1e5a | 0x1e5c
            | 0x1e5e | 0x2c64 | 0xa7a6 => {
                emit2(b'R' as i32); emit2(0x154); emit2(0x156); emit2(0x158);
                emit2(0x210); emit2(0x212); emit2(0x24c); emit2(0x1e58);
                emit2(0x1e5a); emit2(0x1e5c); emit2(0x1e5e); emit2(0x2c64);
                emit2(0xa7a6);
                return;
            }
            0x53 | 0x15a | 0x15c | 0x15e | 0x160 | 0x218 | 0x1e60 | 0x1e62 | 0x1e64 | 0x1e66
            | 0x1e68 | 0x2c7e | 0xa7a8 => {
                emit2(b'S' as i32); emit2(0x15a); emit2(0x15c); emit2(0x15e);
                emit2(0x160); emit2(0x218); emit2(0x1e60); emit2(0x1e62);
                emit2(0x1e64); emit2(0x1e66); emit2(0x1e68); emit2(0x2c7e);
                emit2(0xa7a8);
                return;
            }
            0x54 | 0x162 | 0x164 | 0x166 | 0x1ac | 0x1ae | 0x21a | 0x23e | 0x1e6a | 0x1e6c
            | 0x1e6e | 0x1e70 => {
                emit2(b'T' as i32); emit2(0x162); emit2(0x164); emit2(0x166);
                emit2(0x1ac); emit2(0x1ae); emit2(0x23e); emit2(0x21a);
                emit2(0x1e6a); emit2(0x1e6c); emit2(0x1e6e); emit2(0x1e70);
                return;
            }
            0x55 | 0xd9 | 0xda | 0xdb | 0xdc | 0x168 | 0x16a | 0x16c | 0x16e | 0x170 | 0x172
            | 0x1af | 0x1d3 | 0x1d5 | 0x1d7 | 0x1d9 | 0x1db | 0x214 | 0x216 | 0x244 | 0x1e72
            | 0x1e74 | 0x1e76 | 0x1e78 | 0x1e7a | 0x1ee4 | 0x1ee6 | 0x1ee8 | 0x1eea | 0x1eec
            | 0x1eee | 0x1ef0 => {
                emit2(b'U' as i32); emit2(0xd9); emit2(0xda);
                emit2(0xdc); emit2(0xdb);
                emit2(0x168); emit2(0x16a);
                emit2(0x16c); emit2(0x16e); emit2(0x170);
                emit2(0x172); emit2(0x1af); emit2(0x1d3);
                emit2(0x1d5); emit2(0x1d7); emit2(0x1d9);
                emit2(0x1db); emit2(0x214); emit2(0x216);
                emit2(0x244); emit2(0x1e72); emit2(0x1e74);
                emit2(0x1e76); emit2(0x1e78); emit2(0x1e7a);
                emit2(0x1ee4); emit2(0x1ee6); emit2(0x1ee8);
                emit2(0x1eea); emit2(0x1eec); emit2(0x1eee);
                emit2(0x1ef0);
                return;
            }
            0x56 | 0x1b2 | 0x1e7c | 0x1e7e => {
                emit2(b'V' as i32); emit2(0x1b2); emit2(0x1e7c); emit2(0x1e7e);
                return;
            }
            0x57 | 0x174 | 0x1e80 | 0x1e82 | 0x1e84 | 0x1e86 | 0x1e88 => {
                emit2(b'W' as i32); emit2(0x174); emit2(0x1e80); emit2(0x1e82);
                emit2(0x1e84); emit2(0x1e86); emit2(0x1e88);
                return;
            }
            0x58 | 0x1e8a | 0x1e8c => {
                emit2(b'X' as i32); emit2(0x1e8a); emit2(0x1e8c);
                return;
            }
            0x59 | 0xdd | 0x176 | 0x178 | 0x1b3 | 0x232 | 0x24e | 0x1e8e | 0x1ef2 | 0x1ef4
            | 0x1ef6 | 0x1ef8 => {
                emit2(b'Y' as i32); emit2(0xdd);
                emit2(0x176); emit2(0x178); emit2(0x1b3);
                emit2(0x232); emit2(0x24e); emit2(0x1e8e);
                emit2(0x1ef2); emit2(0x1ef4); emit2(0x1ef6);
                emit2(0x1ef8);
                return;
            }
            0x5a | 0x179 | 0x17b | 0x17d | 0x1b5 | 0x1e90 | 0x1e92 | 0x1e94 | 0x2c6b => {
                emit2(b'Z' as i32); emit2(0x179); emit2(0x17b); emit2(0x17d);
                emit2(0x1b5); emit2(0x1e90); emit2(0x1e92);
                emit2(0x1e94); emit2(0x2c6b);
                return;
            }
            0x61 | 0xe0 | 0xe1 | 0xe2 | 0xe3 | 0xe4 | 0xe5 | 0x101 | 0x103 | 0x105 | 0x1ce
            | 0x1df | 0x1e1 | 0x1fb | 0x201 | 0x203 | 0x227 | 0x1d8f | 0x1e01 | 0x1e9a
            | 0x1ea1 | 0x1ea3 | 0x1ea5 | 0x1ea7 | 0x1ea9 | 0x1eab | 0x1ead | 0x1eaf | 0x1eb1
            | 0x1eb3 | 0x1eb5 | 0x1eb7 | 0x2c65 => {
                emit2(b'a' as i32); emit2(0xe0); emit2(0xe1);
                emit2(0xe2); emit2(0xe3);
                emit2(0xe4); emit2(0xe5);
                emit2(0x101); emit2(0x103); emit2(0x105);
                emit2(0x1ce); emit2(0x1df); emit2(0x1e1);
                emit2(0x1fb); emit2(0x201); emit2(0x203);
                emit2(0x227); emit2(0x1d8f); emit2(0x1e01);
                emit2(0x1e9a); emit2(0x1ea1); emit2(0x1ea3);
                emit2(0x1ea5); emit2(0x1ea7); emit2(0x1ea9);
                emit2(0x1eab); emit2(0x1ead); emit2(0x1eaf);
                emit2(0x1eb1); emit2(0x1eb3); emit2(0x1eb5);
                emit2(0x1eb7); emit2(0x2c65);
                return;
            }
            0x62 | 0x180 | 0x253 | 0x1d6c | 0x1d80 | 0x1e03 | 0x1e05 | 0x1e07 => {
                emit2(b'b' as i32); emit2(0x180); emit2(0x253); emit2(0x1d6c);
                emit2(0x1d80); emit2(0x1e03); emit2(0x1e05); emit2(0x1e07);
                return;
            }
            0x63 | 0xe7 | 0x107 | 0x109 | 0x10b | 0x10d | 0x188 | 0x23c | 0x1e09 | 0xa793
            | 0xa794 => {
                emit2(b'c' as i32); emit2(0xe7);
                emit2(0x107); emit2(0x109); emit2(0x10b);
                emit2(0x10d); emit2(0x188); emit2(0x23c);
                emit2(0x1e09); emit2(0xa793); emit2(0xa794);
                return;
            }
            0x64 | 0x10f | 0x111 | 0x257 | 0x1d6d | 0x1d81 | 0x1d91 | 0x1e0b | 0x1e0d | 0x1e0f
            | 0x1e11 | 0x1e13 => {
                emit2(b'd' as i32); emit2(0x10f); emit2(0x111);
                emit2(0x257); emit2(0x1d6d); emit2(0x1d81);
                emit2(0x1d91); emit2(0x1e0b); emit2(0x1e0d);
                emit2(0x1e0f); emit2(0x1e11); emit2(0x1e13);
                return;
            }
            0x65 | 0xe8 | 0xe9 | 0xea | 0xeb | 0x113 | 0x115 | 0x117 | 0x119 | 0x11b | 0x205
            | 0x207 | 0x229 | 0x247 | 0x1d92 | 0x1e15 | 0x1e17 | 0x1e19 | 0x1e1b | 0x1e1d
            | 0x1eb9 | 0x1ebb | 0x1ebd | 0x1ebf | 0x1ec1 | 0x1ec3 | 0x1ec5 | 0x1ec7 => {
                emit2(b'e' as i32); emit2(0xe8); emit2(0xe9);
                emit2(0xea); emit2(0xeb);
                emit2(0x113); emit2(0x115);
                emit2(0x117); emit2(0x119); emit2(0x11b);
                emit2(0x205); emit2(0x207); emit2(0x229);
                emit2(0x247); emit2(0x1d92); emit2(0x1e15);
                emit2(0x1e17); emit2(0x1e19); emit2(0x1e1b);
                emit2(0x1e1d); emit2(0x1eb9); emit2(0x1ebb);
                emit2(0x1ebd); emit2(0x1ebf); emit2(0x1ec1);
                emit2(0x1ec3); emit2(0x1ec5); emit2(0x1ec7);
                return;
            }
            0x66 | 0x192 | 0x1d6e | 0x1d82 | 0x1e1f | 0xa799 => {
                emit2(b'f' as i32); emit2(0x192); emit2(0x1d6e); emit2(0x1d82);
                emit2(0x1e1f); emit2(0xa799);
                return;
            }
            0x67 | 0x11d | 0x11f | 0x121 | 0x123 | 0x1e5 | 0x1e7 | 0x1f5 | 0x260 | 0x1d83
            | 0x1e21 | 0xa7a1 => {
                emit2(b'g' as i32); emit2(0x11d); emit2(0x11f); emit2(0x121);
                emit2(0x123); emit2(0x1e5); emit2(0x1e7);
                emit2(0x1f5); emit2(0x260); emit2(0x1d83);
                emit2(0x1e21); emit2(0xa7a1);
                return;
            }
            0x68 | 0x125 | 0x127 | 0x21f | 0x1e23 | 0x1e25 | 0x1e27 | 0x1e29 | 0x1e2b | 0x1e96
            | 0x2c68 | 0xa795 => {
                emit2(b'h' as i32); emit2(0x125); emit2(0x127); emit2(0x21f);
                emit2(0x1e23); emit2(0x1e25); emit2(0x1e27);
                emit2(0x1e29); emit2(0x1e2b); emit2(0x1e96);
                emit2(0x2c68); emit2(0xa795);
                return;
            }
            0x69 | 0xec | 0xed | 0xee | 0xef | 0x129 | 0x12b | 0x12d | 0x12f | 0x1d0 | 0x209
            | 0x20b | 0x268 | 0x1d96 | 0x1e2d | 0x1e2f | 0x1ec9 | 0x1ecb => {
                emit2(b'i' as i32); emit2(0xec); emit2(0xed);
                emit2(0xee); emit2(0xef);
                emit2(0x129); emit2(0x12b); emit2(0x12d);
                emit2(0x12f); emit2(0x1d0); emit2(0x209);
                emit2(0x20b); emit2(0x268); emit2(0x1d96);
                emit2(0x1e2d); emit2(0x1e2f); emit2(0x1ec9);
                emit2(0x1ecb);
                return;
            }
            0x6a | 0x135 | 0x1f0 | 0x249 => {
                emit2(b'j' as i32); emit2(0x135); emit2(0x1f0); emit2(0x249);
                return;
            }
            0x6b | 0x137 | 0x199 | 0x1e9 | 0x1d84 | 0x1e31 | 0x1e33 | 0x1e35 | 0x2c6a | 0xa741 => {
                emit2(b'k' as i32); emit2(0x137); emit2(0x199); emit2(0x1e9);
                emit2(0x1d84); emit2(0x1e31); emit2(0x1e33);
                emit2(0x1e35); emit2(0x2c6a); emit2(0xa741);
                return;
            }
            0x6c | 0x13a | 0x13c | 0x13e | 0x140 | 0x142 | 0x19a | 0x1e37 | 0x1e39 | 0x1e3b
            | 0x1e3d | 0x2c61 => {
                emit2(b'l' as i32); emit2(0x13a); emit2(0x13c);
                emit2(0x13e); emit2(0x140); emit2(0x142);
                emit2(0x19a); emit2(0x1e37); emit2(0x1e39);
                emit2(0x1e3b); emit2(0x1e3d); emit2(0x2c61);
                return;
            }
            0x6d | 0x1d6f | 0x1e3f | 0x1e41 | 0x1e43 => {
                emit2(b'm' as i32); emit2(0x1d6f); emit2(0x1e3f);
                emit2(0x1e41); emit2(0x1e43);
                return;
            }
            0x6e | 0xf1 | 0x144 | 0x146 | 0x148 | 0x149 | 0x1f9 | 0x1d70 | 0x1d87 | 0x1e45
            | 0x1e47 | 0x1e49 | 0x1e4b | 0xa7a5 => {
                emit2(b'n' as i32); emit2(0xf1);
                emit2(0x144); emit2(0x146); emit2(0x148);
                emit2(0x149); emit2(0x1f9); emit2(0x1d70);
                emit2(0x1d87); emit2(0x1e45); emit2(0x1e47);
                emit2(0x1e49); emit2(0x1e4b); emit2(0xa7a5);
                return;
            }
            0x6f | 0xf2 | 0xf3 | 0xf4 | 0xf5 | 0xf6 | 0xf8 | 0x14d | 0x14f | 0x151 | 0x1a1
            | 0x1d2 | 0x1eb | 0x1ed | 0x1ff | 0x20d | 0x20f | 0x22b | 0x22d | 0x22f | 0x231
            | 0x275 | 0x1e4d | 0x1e4f | 0x1e51 | 0x1e53 | 0x1ecd | 0x1ecf | 0x1ed1 | 0x1ed3
            | 0x1ed5 | 0x1ed7 | 0x1ed9 | 0x1edb | 0x1edd | 0x1edf | 0x1ee1 | 0x1ee3 => {
                emit2(b'o' as i32); emit2(0xf2); emit2(0xf3);
                emit2(0xf4); emit2(0xf5);
                emit2(0xf6); emit2(0xf8);
                emit2(0x14d); emit2(0x14f); emit2(0x151);
                emit2(0x1a1); emit2(0x1d2); emit2(0x1eb);
                emit2(0x1ed); emit2(0x1ff); emit2(0x20d);
                emit2(0x20f); emit2(0x22b); emit2(0x22d);
                emit2(0x22f); emit2(0x231); emit2(0x275);
                emit2(0x1e4d); emit2(0x1e4f); emit2(0x1e51);
                emit2(0x1e53); emit2(0x1ecd); emit2(0x1ecf);
                emit2(0x1ed1); emit2(0x1ed3); emit2(0x1ed5);
                emit2(0x1ed7); emit2(0x1ed9); emit2(0x1edb);
                emit2(0x1edd); emit2(0x1edf); emit2(0x1ee1);
                emit2(0x1ee3);
                return;
            }
            0x70 | 0x1a5 | 0x1d71 | 0x1d7d | 0x1d88 | 0x1e55 | 0x1e57 => {
                emit2(b'p' as i32); emit2(0x1a5); emit2(0x1d71); emit2(0x1d7d);
                emit2(0x1d88); emit2(0x1e55); emit2(0x1e57);
                return;
            }
            0x71 | 0x24b | 0x2a0 => {
                emit2(b'q' as i32); emit2(0x24b); emit2(0x2a0);
                return;
            }
            0x72 | 0x155 | 0x157 | 0x159 | 0x211 | 0x213 | 0x24d | 0x27d | 0x1d72 | 0x1d73
            | 0x1d89 | 0x1e59 | 0x1e5b | 0x1e5d | 0x1e5f | 0xa7a7 => {
                emit2(b'r' as i32); emit2(0x155); emit2(0x157); emit2(0x159);
                emit2(0x211); emit2(0x213); emit2(0x24d); emit2(0x27d);
                emit2(0x1d72); emit2(0x1d73); emit2(0x1d89); emit2(0x1e59);
                emit2(0x1e5b); emit2(0x1e5d); emit2(0x1e5f); emit2(0xa7a7);
                return;
            }
            0x73 | 0x15b | 0x15d | 0x15f | 0x161 | 0x219 | 0x23f | 0x1d74 | 0x1d8a | 0x1e61
            | 0x1e63 | 0x1e65 | 0x1e67 | 0x1e69 | 0xa7a9 => {
                emit2(b's' as i32); emit2(0x15b); emit2(0x15d); emit2(0x15f);
                emit2(0x161); emit2(0x219); emit2(0x23f); emit2(0x1d74);
                emit2(0x1d8a); emit2(0x1e61); emit2(0x1e63); emit2(0x1e65);
                emit2(0x1e67); emit2(0x1e69); emit2(0xa7a9);
                return;
            }
            0x74 | 0x163 | 0x165 | 0x167 | 0x1ab | 0x1ad | 0x21b | 0x288 | 0x1d75 | 0x1e6b
            | 0x1e6d | 0x1e6f | 0x1e71 | 0x1e97 | 0x2c66 => {
                emit2(b't' as i32); emit2(0x163); emit2(0x165); emit2(0x167);
                emit2(0x1ab); emit2(0x1ad); emit2(0x21b); emit2(0x288);
                emit2(0x1d75); emit2(0x1e6b); emit2(0x1e6d); emit2(0x1e6f);
                emit2(0x1e71); emit2(0x1e97); emit2(0x2c66);
                return;
            }
            0x75 | 0xf9 | 0xfa | 0xfb | 0xfc | 0x169 | 0x16b | 0x16d | 0x16f | 0x171 | 0x173
            | 0x1b0 | 0x1d4 | 0x1d6 | 0x1d8 | 0x1da | 0x1dc | 0x215 | 0x217 | 0x289 | 0x1d7e
            | 0x1d99 | 0x1e73 | 0x1e75 | 0x1e77 | 0x1e79 | 0x1e7b | 0x1ee5 | 0x1ee7 | 0x1ee9
            | 0x1eeb | 0x1eed | 0x1eef | 0x1ef1 => {
                emit2(b'u' as i32); emit2(0xf9); emit2(0xfa);
                emit2(0xfb); emit2(0xfc);
                emit2(0x169); emit2(0x16b);
                emit2(0x16d); emit2(0x16f); emit2(0x171);
                emit2(0x173); emit2(0x1d6); emit2(0x1d8);
                emit2(0x215); emit2(0x217); emit2(0x1b0);
                emit2(0x1d4); emit2(0x1da); emit2(0x1dc);
                emit2(0x289); emit2(0x1e73); emit2(0x1d7e);
                emit2(0x1d99); emit2(0x1e75); emit2(0x1e77);
                emit2(0x1e79); emit2(0x1e7b); emit2(0x1ee5);
                emit2(0x1ee7); emit2(0x1ee9); emit2(0x1eeb);
                emit2(0x1eed); emit2(0x1eef); emit2(0x1ef1);
                return;
            }
            0x76 | 0x28b | 0x1d8c | 0x1e7d | 0x1e7f => {
                emit2(b'v' as i32); emit2(0x28b); emit2(0x1d8c); emit2(0x1e7d);
                emit2(0x1e7f);
                return;
            }
            0x77 | 0x175 | 0x1e81 | 0x1e83 | 0x1e85 | 0x1e87 | 0x1e89 | 0x1e98 => {
                emit2(b'w' as i32); emit2(0x175); emit2(0x1e81); emit2(0x1e83);
                emit2(0x1e85); emit2(0x1e87); emit2(0x1e89); emit2(0x1e98);
                return;
            }
            0x78 | 0x1e8b | 0x1e8d => {
                emit2(b'x' as i32); emit2(0x1e8b); emit2(0x1e8d);
                return;
            }
            0x79 | 0xfd | 0xff | 0x177 | 0x1b4 | 0x233 | 0x24f | 0x1e8f | 0x1e99 | 0x1ef3
            | 0x1ef5 | 0x1ef7 | 0x1ef9 => {
                emit2(b'y' as i32); emit2(0xfd); emit2(0xff);
                emit2(0x177); emit2(0x1b4); emit2(0x233); emit2(0x24f);
                emit2(0x1e8f); emit2(0x1e99); emit2(0x1ef3);
                emit2(0x1ef5); emit2(0x1ef7); emit2(0x1ef9);
                return;
            }
            0x7a | 0x17a | 0x17c | 0x17e | 0x1b6 | 0x1d76 | 0x1d8e | 0x1e91 | 0x1e93 | 0x1e95
            | 0x2c6c => {
                emit2(b'z' as i32); emit2(0x17a); emit2(0x17c); emit2(0x17e);
                emit2(0x1b6); emit2(0x1d76); emit2(0x1d8e); emit2(0x1e91);
                emit2(0x1e93); emit2(0x1e95); emit2(0x2c6c);
                return;
            }
            _ => {}
        }
        emit2(c);
}

fn nfa_regatom() -> bool {
    RE_STATE.with(|re_s| {
        let mut old_regparse_off = re_s.regparse_off.get();
        let mut extra: i32 = 0;
        let mut startc: i32 = -1;
        let save_prev_at_start = re_s.prev_at_start.get();

        let mut c = getchr();
        let mut goto_collection = false;
        let mut goto_multibyte = false;

        if c == NUL as i32 {
            emsg(tr(E_NUL_FOUND));
            msg_state().rc_did_emsg.set(true);
            return false;
        } else if c == magic_fn(b'^' as i32) {
            emit_fn(NFA_BOL);
            return true;
        } else if c == magic_fn(b'$' as i32) {
            emit_fn(NFA_EOL);
            re_s.had_eol.set(true);
            return true;
        } else if c == magic_fn(b'<' as i32) {
            emit_fn(NFA_BOW);
            return true;
        } else if c == magic_fn(b'>' as i32) {
            emit_fn(NFA_EOW);
            return true;
        } else if c == magic_fn(b'_' as i32) {
            c = no_magic(getchr());
            if c == NUL as i32 {
                emsg(tr(E_NUL_FOUND));
                msg_state().rc_did_emsg.set(true);
                return false;
            }
            if c == b'^' as i32 {
                emit_fn(NFA_BOL);
                return true;
            }
            if c == b'$' as i32 {
                emit_fn(NFA_EOL);
                re_s.had_eol.set(true);
                return true;
            }
            extra = NFA_ADD_NL;
            if c == b'[' as i32 {
                goto_collection = true;
            } else {
                let p = vim_strchr(CLASSCHARS, no_magic(c))
                    .map_or(std::ptr::null_mut(), |s| s.as_ptr().cast_mut())
                    .cast::<u8>();
                if p.is_null() {
                    if extra == NFA_ADD_NL {
                        semsg!(tr(E_ILL_CHAR_CLASS), i64::from(c));
                        msg_state().rc_did_emsg.set(true);
                        return false;
                    }
                    siemsg!(c"INTERNAL: Unknown character class char: %d", c);
                    return false;
                }
                if c == magic_fn(b'.' as i32) && utf_iscomposing_legacy(peekchr()) {
                    old_regparse_off = re_s.regparse_off.get();
                    c = getchr();
                    goto_multibyte = true;
                } else {
                    let idx = (p as usize) - (CLASSCHARS.as_ptr() as usize);
                    emit_fn(NFA_CLASSCODES[idx]);
                    if extra == NFA_ADD_NL {
                        emit_fn(NFA_NEWL);
                        emit_fn(NFA_OR);
                        re_s.regflags.set(re_s.regflags.get() | (RF_HASNL));
                    }
                    return true;
                }
            }
        }

        if !goto_collection && !goto_multibyte {
            if matches!(
                c,
                x if x == magic_fn(b'.' as i32)
                    || x == magic_fn(b'i' as i32)
                    || x == magic_fn(b'I' as i32)
                    || x == magic_fn(b'k' as i32)
                    || x == magic_fn(b'K' as i32)
                    || x == magic_fn(b'f' as i32)
                    || x == magic_fn(b'F' as i32)
                    || x == magic_fn(b'p' as i32)
                    || x == magic_fn(b'P' as i32)
                    || x == magic_fn(b's' as i32)
                    || x == magic_fn(b'S' as i32)
                    || x == magic_fn(b'd' as i32)
                    || x == magic_fn(b'D' as i32)
                    || x == magic_fn(b'x' as i32)
                    || x == magic_fn(b'X' as i32)
                    || x == magic_fn(b'o' as i32)
                    || x == magic_fn(b'O' as i32)
                    || x == magic_fn(b'w' as i32)
                    || x == magic_fn(b'W' as i32)
                    || x == magic_fn(b'h' as i32)
                    || x == magic_fn(b'H' as i32)
                    || x == magic_fn(b'a' as i32)
                    || x == magic_fn(b'A' as i32)
                    || x == magic_fn(b'l' as i32)
                    || x == magic_fn(b'L' as i32)
                    || x == magic_fn(b'u' as i32)
                    || x == magic_fn(b'U' as i32)
            ) {
                let p = vim_strchr(CLASSCHARS, no_magic(c))
                    .map_or(std::ptr::null_mut(), |s| s.as_ptr().cast_mut())
                    .cast::<u8>();
                if p.is_null() {
                    if extra == NFA_ADD_NL {
                        semsg!(tr(E_ILL_CHAR_CLASS), i64::from(c));
                        msg_state().rc_did_emsg.set(true);
                        return false;
                    }
                    siemsg!(c"INTERNAL: Unknown character class char: %d", c);
                    return false;
                }
                if c == magic_fn(b'.' as i32) && utf_iscomposing_legacy(peekchr()) {
                    old_regparse_off = re_s.regparse_off.get();
                    c = getchr();
                } else {
                    let idx = (p as usize) - (CLASSCHARS.as_ptr() as usize);
                    emit_fn(NFA_CLASSCODES[idx]);
                    if extra == NFA_ADD_NL {
                        emit_fn(NFA_NEWL);
                        emit_fn(NFA_OR);
                        re_s.regflags.set(re_s.regflags.get() | (RF_HASNL));
                    }
                    return true;
                }
            } else if c == magic_fn(b'n' as i32) {
                if re_s.reg_string.get() != 0 {
                    emit_fn(NL);
                } else {
                    emit_fn(NFA_NEWL);
                    re_s.regflags.set(re_s.regflags.get() | (RF_HASNL));
                }
                return true;
            } else if c == magic_fn(b'(' as i32) {
                if !nfa_reg(REG_PAREN) {
                    return false;
                }
                return true;
            } else if c == magic_fn(b'|' as i32)
                || c == magic_fn(b'&' as i32)
                || c == magic_fn(b')' as i32)
                || c == magic_fn(b'=' as i32)
                || c == magic_fn(b'?' as i32)
                || c == magic_fn(b'+' as i32)
                || c == magic_fn(b'@' as i32)
                || c == magic_fn(b'*' as i32)
                || c == magic_fn(b'{' as i32)
            {
                semsg!(tr(E_MISPLACED), no_magic(c));
                return false;
            } else if c == magic_fn(b'~' as i32) {
                let Some(prev_sub) = reg_prev_sub_ref() else {
                    emsg(tr(E_NOPRESUB));
                    return false;
                };
                let prev_bytes = prev_sub.to_bytes();
                let mut off = 0usize;
                while off < prev_bytes.len() {
                    emit_fn(crate::mbyte::utf_slice2char(&prev_bytes[off..]));
                    if off != 0 {
                        emit_fn(NFA_CONCAT);
                    }
                    off += crate::mbyte::utf_slice2len(&prev_bytes[off..]).max(1);
                }
                emit_fn(NFA_NOPEN);
                return true;
            } else if (magic_fn(b'1' as i32)..=magic_fn(b'9' as i32)).contains(&c) {
                let refnum = no_magic(c) - b'1' as i32;
                if !seen_endbrace(refnum + 1) {
                    return false;
                }
                emit_fn(NFA_BACKREF1 + refnum);
                re_s.nfa_has_backref.set(true);
                return true;
            } else if c == magic_fn(b'z' as i32) {
                c = no_magic(getchr());
                match c as u8 {
                    b's' => {
                        emit_fn(NFA_ZSTART);
                        if !re_mult_next(c"\\zs") {
                            return false;
                        }
                        return true;
                    }
                    b'e' => {
                        emit_fn(NFA_ZEND);
                        re_s.nfa_has_zend.set(true);
                        if !re_mult_next(c"\\ze") {
                            return false;
                        }
                        return true;
                    }
                    b'1'..=b'9' => {
                        if (re_s.reg_do_extmatch.get() & REX_USE) == 0 {
                            emsg(tr(E_Z1_NOT_ALLOWED));
                            msg_state().rc_did_emsg.set(true);
                            return false;
                        }
                        emit_fn(NFA_ZREF1 + (no_magic(c) - b'1' as i32));
                        re_s.re_has_z.set(REX_USE);
                        return true;
                    }
                    b'(' => {
                        if re_s.reg_do_extmatch.get() != REX_SET {
                            emsg(tr(E_Z_NOT_ALLOWED));
                            msg_state().rc_did_emsg.set(true);
                            return false;
                        }
                        if !nfa_reg(REG_ZPAREN) {
                            return false;
                        }
                        re_s.re_has_z.set(REX_SET);
                        return true;
                    }
                    _ => {
                        semsg!(tr(c"E867: (NFA) Unknown operator '\\z%c'"), no_magic(c),);
                        return false;
                    }
                }
            } else if c == magic_fn(b'%' as i32) {
                c = no_magic(getchr());
                if c == b'(' as i32 {
                    if !nfa_reg(REG_NPAREN) {
                        return false;
                    }
                    emit_fn(NFA_NOPEN);
                    return true;
                }
                return nfa_regatom_percent(c, save_prev_at_start);
            } else if c == magic_fn(b'[' as i32) {
                goto_collection = true;
            }
        }

        if goto_collection {
            let mut mb_c = c;
            if let Some(ok) = nfa_regatom_collection(&mut extra, &mut startc, &mut mb_c) {
                return ok;
            }
            c = mb_c;
        }

        let plen = REGPARSE_BASE.with(|cell| {
            let base = cell.borrow();
            let old_slice = base.get(old_regparse_off..).unwrap_or(&[]);
            utfc_ptr2len(old_slice)
        });
        if utf_char2len(c) != plen || utf_iscomposing_legacy(c) {
            let mut i: i32 = 0;
            loop {
                emit_fn(c);
                if i > 0 {
                    emit_fn(NFA_CONCAT);
                }
                i += utf_char2len(c);
                if i >= plen {
                    break;
                }
                c = REGPARSE_BASE.with(|cell| {
                    let base = cell.borrow();
                    let old_slice = base.get(old_regparse_off..).unwrap_or(&[]);
                    utf_ptr2char(&old_slice[i as usize..])
                });
            }
            emit_fn(NFA_COMPOSING);
            re_s.regparse_off.set(old_regparse_off + plen as usize);
        } else {
            c = no_magic(c);
            emit_fn(c);
        }
        true
    })
}

#[inline(never)]
fn nfa_regatom_percent(mut c: i32, save_prev_at_start: i32) -> bool {
    match c as u8 {
        b'd' | b'o' | b'x' | b'u' | b'U' => {
            let nr = match c as u8 {
                b'd' => getdecchrs(),
                b'o' => getoctchrs(),
                b'x' => gethexchrs(2),
                b'u' => gethexchrs(4),
                b'U' => gethexchrs(8),
                _ => -1,
            };
            if nr < 0 || nr > i64::from(i32::MAX) {
                semsg!(
                    tr(c"E678: Invalid character after %s%%[dxouU]"),
                    if RE_STATE.with(|s| s.reg_magic.get()) == MAGIC_ALL {
                        c""
                    } else {
                        c"\\"
                    },
                );
                msg_state().rc_did_emsg.set(true);
                return false;
            }
            emit_fn(if nr == 0 { 0x0a } else { nr as i32 });
            true
        }
        b'^' => {
            emit_fn(NFA_BOF);
            true
        }
        b'$' => {
            emit_fn(NFA_EOF);
            true
        }
        b'#' => {
            if re_st().regparse_byte() == b'='
                && (b'0'..=b'2').contains(&re_st().regparse_byte_at(1))
            {
                semsg!(
                    tr(E_ATOM_ENGINE_MUST_BE_AT_START_OF_PATTERN),
                    i32::from(re_st().regparse_byte_at(1)),
                );
                return false;
            }
            emit_fn(NFA_CURSOR);
            true
        }
        b'V' => {
            emit_fn(NFA_VISUAL);
            true
        }
        b'C' => {
            emit_fn(NFA_ANY_COMPOSING);
            true
        }
        b'[' => {
            let mut n: i32 = 0;
            loop {
                c = peekchr();
                if c == b']' as i32 {
                    break;
                }
                if c == NUL as i32 {
                    semsg!(
                        tr(E_MISSING_SB),
                        if RE_STATE.with(|s| s.reg_magic.get()) == MAGIC_ALL {
                            c""
                        } else {
                            c"\\"
                        },
                    );
                    msg_state().rc_did_emsg.set(true);
                    return false;
                }
                if !nfa_regatom() {
                    return false;
                }
                n += 1;
            }
            let _ = getchr();
            if n == 0 {
                semsg!(
                    tr(E_EMPTY_SB),
                    if RE_STATE.with(|s| s.reg_magic.get()) == MAGIC_ALL {
                        c""
                    } else {
                        c"\\"
                    },
                );
                msg_state().rc_did_emsg.set(true);
                return false;
            }
            emit_fn(NFA_OPT_CHARS);
            emit_fn(n);
            emit_fn(NFA_NOPEN);
            true
        }
        _ => {
            let mut n: i64 = 0;
            let cmp = c;
            let mut cur = false;
            let mut got_digit = false;

            if c == b'<' as i32 || c == b'>' as i32 {
                c = getchr();
            }
            if no_magic(c) == b'.' as i32 {
                cur = true;
                c = getchr();
            }
            while ascii_isdigit(c) {
                if cur {
                    semsg!(tr(E_REGEXP_NUMBER_AFTER_DOT_POS_SEARCH_CHR), no_magic(c),);
                    return false;
                }
                if n > i64::from(i32::MAX - (c - b'0' as i32)) / 10 {
                    emsg(tr(E_VALUE_TOO_LARGE));
                    return false;
                }
                n = n * 10 + i64::from(c - b'0' as i32);
                c = getchr();
                got_digit = true;
            }
            if c == b'l' as i32 || c == b'c' as i32 || c == b'v' as i32 {
                let mut limit = i32::MAX;
                if !cur && !got_digit {
                    semsg!(tr(E_NFA_REGEXP_MISSING_VALUE_IN_CHR), no_magic(c));
                    return false;
                }
                if c == b'l' as i32 {
                    if cur {
                        n = i64::from(crate::globals::curwin().w_cursor.get().lnum);
                    }
                    emit_fn(if cmp == b'<' as i32 {
                        NFA_LNUM_LT
                    } else if cmp == b'>' as i32 {
                        NFA_LNUM_GT
                    } else {
                        NFA_LNUM
                    });
                    if save_prev_at_start != 0 {
                        RE_STATE.with(|s| s.at_start.set(1));
                    }
                } else if c == b'c' as i32 {
                    if cur {
                        n = i64::from(crate::globals::curwin().w_cursor.get().col) + 1;
                    }
                    emit_fn(if cmp == b'<' as i32 {
                        NFA_COL_LT
                    } else if cmp == b'>' as i32 {
                        NFA_COL_GT
                    } else {
                        NFA_COL
                    });
                } else {
                    if cur {
                        let mut vcol: Colnr = 0;
                        let mut cursor = crate::globals::curwin().w_cursor.get();
                        getvvcol(
                            &crate::globals::curwin(),
                            &mut cursor,
                            None,
                            None,
                            Some(&mut vcol),
                            0,
                        );
                        crate::globals::curwin().w_cursor.set(cursor);
                        vcol += 1;
                        n = i64::from(vcol);
                    }
                    emit_fn(if cmp == b'<' as i32 {
                        NFA_VCOL_LT
                    } else if cmp == b'>' as i32 {
                        NFA_VCOL_GT
                    } else {
                        NFA_VCOL
                    });
                    limit = i32::MAX / MB_MAXBYTES;
                }
                if n >= i64::from(limit) {
                    emsg(tr(E_VALUE_TOO_LARGE));
                    return false;
                }
                emit_fn(n as i32);
                return true;
            } else if no_magic(c) == b'\'' as i32 && n == 0 {
                emit_fn(if cmp == b'<' as i32 {
                    NFA_MARK_LT
                } else if cmp == b'>' as i32 {
                    NFA_MARK_GT
                } else {
                    NFA_MARK
                });
                emit_fn(getchr());
                return true;
            }
            semsg!(tr(c"E867: (NFA) Unknown operator '\\%%%c'"), no_magic(c),);
            false
        }
    }
}

#[inline(never)]
fn nfa_regatom_collection(extra: &mut i32, startc: &mut i32, c: &mut i32) -> Option<bool> {
    RE_STATE.with(|re_s| {
        let (len, is_closing, class_res) = re_st().with_regparse_bytes(|p_bytes| {
            let rem_bytes = skip_anyof_slice(p_bytes);
            let len = p_bytes.len() - rem_bytes.len();
            let is_closing = rem_bytes.first() == Some(&b']');
            let class_res = if is_closing {
                nfa_recognize_char_class(&p_bytes[..len + 1], i32::from(*extra == NFA_ADD_NL))
            } else {
                None
            };
            (len, is_closing, class_res)
        });
        let end_off = re_s.regparse_off.get() + len;
        if is_closing {
            if let Some(result) = class_res {
                if (NFA_FIRST_NL..=NFA_LAST_NL).contains(&result) {
                    emit_fn(result - NFA_ADD_NL);
                    emit_fn(NFA_NEWL);
                    emit_fn(NFA_OR);
                    re_s.regflags.set(re_s.regflags.get() | RF_HASNL);
                } else {
                    emit_fn(result);
                }
                re_s.regparse_off.set(end_off);
                re_st().regparse_mb_adv();
                return Some(true);
            }

            let mut negated = false;
            if re_st().regparse_byte() == b'^' {
                negated = true;
                re_st().regparse_mb_adv();
                emit_fn(NFA_START_NEG_COLL);
            } else {
                emit_fn(NFA_START_COLL);
            }
            if re_st().regparse_byte() == b'-' {
                *startc = b'-' as i32;
                emit_fn(*startc);
                emit_fn(NFA_CONCAT);
                re_st().regparse_mb_adv();
            }

            let mut emit_range = false;
            while re_s.regparse_off.get() < end_off {
                let oldstartc = *startc;
                let mut range_endpoint = false;
                *startc = -1;
                let mut got_coll_char = false;

                if re_st().regparse_byte() == b'[' {
                    let mut equiclass: i32 = 0;
                    let mut collclass: i32 = 0;
                    // As in the backtracking engine, the end of a range can be a collating
                    // element but not a class.
                    let charclass = if emit_range {
                        CLASS_NONE
                    } else {
                        re_st().regparse_get_char_class()
                    };
                    if charclass == CLASS_NONE {
                        if !emit_range {
                            equiclass = re_st().regparse_get_equi_class();
                        }
                        if equiclass == 0 {
                            collclass = re_st().regparse_get_coll_element();
                        }
                    }

                    if charclass != CLASS_NONE {
                        match charclass {
                            CLASS_ALNUM => emit_fn(NFA_CLASS_ALNUM),
                            CLASS_ALPHA => emit_fn(NFA_CLASS_ALPHA),
                            CLASS_BLANK => emit_fn(NFA_CLASS_BLANK),
                            CLASS_CNTRL => emit_fn(NFA_CLASS_CNTRL),
                            CLASS_DIGIT => emit_fn(NFA_CLASS_DIGIT),
                            CLASS_GRAPH => emit_fn(NFA_CLASS_GRAPH),
                            CLASS_LOWER => {
                                re_s.wants_nfa.set(true);
                                emit_fn(NFA_CLASS_LOWER);
                            }
                            CLASS_PRINT => emit_fn(NFA_CLASS_PRINT),
                            CLASS_PUNCT => emit_fn(NFA_CLASS_PUNCT),
                            CLASS_SPACE => emit_fn(NFA_CLASS_SPACE),
                            CLASS_UPPER => {
                                re_s.wants_nfa.set(true);
                                emit_fn(NFA_CLASS_UPPER);
                            }
                            CLASS_XDIGIT => emit_fn(NFA_CLASS_XDIGIT),
                            CLASS_TAB => emit_fn(NFA_CLASS_TAB),
                            CLASS_RETURN => emit_fn(NFA_CLASS_RETURN),
                            CLASS_BACKSPACE => emit_fn(NFA_CLASS_BACKSPACE),
                            CLASS_ESCAPE => emit_fn(NFA_CLASS_ESCAPE),
                            CLASS_IDENT => emit_fn(NFA_CLASS_IDENT),
                            CLASS_KEYWORD => emit_fn(NFA_CLASS_KEYWORD),
                            CLASS_FNAME => emit_fn(NFA_CLASS_FNAME),
                            _ => {}
                        }
                        emit_fn(NFA_CONCAT);
                        continue;
                    }
                    if equiclass != 0 {
                        nfa_emit_equi_class(equiclass);
                        continue;
                    }
                    if collclass != 0 {
                        *startc = collclass;
                    }
                }

                if re_st().regparse_byte() == b'-' && oldstartc != -1 {
                    emit_range = true;
                    *startc = oldstartc;
                    re_st().regparse_mb_adv();
                    continue;
                }

                if re_st().regparse_byte() == b'\\'
                    && re_s.regparse_off.get() < end_off
                    && (crate::strings::vim_haschr(
                        REGEXP_INRANGE,
                        i32::from(re_st().regparse_byte_at(1)),
                    ) || (re_s.reg_cpo_lit.get() == 0
                        && crate::strings::vim_haschr(
                            REGEXP_ABBR,
                            i32::from(re_st().regparse_byte_at(1)),
                        )))
                {
                    re_st().regparse_mb_adv();
                    if re_st().regparse_byte() == b'n' {
                        *startc = if re_s.reg_string.get() != 0
                            || emit_range
                            || re_st().regparse_byte_at(1) == b'-'
                        {
                            NL
                        } else {
                            NFA_NEWL
                        };
                    } else if matches!(re_st().regparse_byte(), b'd' | b'o' | b'x' | b'u' | b'U') {
                        *startc = coll_get_char();
                        if *startc == i32::MAX {
                            emsg(tr(E_UNICODE_VAL_TOO_LARGE));
                            msg_state().rc_did_emsg.set(true);
                            return Some(false);
                        }
                        got_coll_char = true;
                        re_st().regparse_prev_char();
                    } else {
                        *startc = backslash_trans(i32::from(re_st().regparse_byte()));
                    }
                }

                if *startc == -1 {
                    *startc = re_st().with_regparse_bytes(|b| utf_ptr2char(b));
                }

                if emit_range {
                    let endc = *startc;
                    range_endpoint = true;
                    *startc = oldstartc;
                    if *startc > endc {
                        emsg(tr(E_REVERSE_RANGE));
                        msg_state().rc_did_emsg.set(true);
                        return Some(false);
                    }
                    if endc > *startc + 2 {
                        if *startc == 0 {
                            emit_fn(1);
                        } else {
                            POST_VEC.with(|cell| cell.borrow_mut().pop());
                        }
                        emit_fn(endc);
                        emit_fn(NFA_RANGE);
                        emit_fn(NFA_CONCAT);
                    } else {
                        for ch in (*startc + 1)..=endc {
                            emit_fn(ch);
                            emit_fn(NFA_CONCAT);
                        }
                    }
                    emit_range = false;
                    *startc = -1;
                } else if *startc == NFA_NEWL {
                    if !negated {
                        *extra = NFA_ADD_NL;
                    }
                } else if got_coll_char && *startc == 0 {
                    emit_fn(0x0a);
                    emit_fn(NFA_CONCAT);
                } else {
                    emit_fn(*startc);
                    let same_len = re_st().with_regparse_bytes(|cur_bytes| {
                        utf_ptr2len(cur_bytes) == utfc_ptr2len(cur_bytes)
                    });
                    if same_len {
                        emit_fn(NFA_CONCAT);
                    }
                }

                let (plen, i_init) = re_st().with_regparse_bytes(|cur_bytes| {
                    (utfc_ptr2len(cur_bytes), utf_ptr2len(cur_bytes))
                });
                if !range_endpoint && i_init != plen {
                    let mut i = i_init;
                    *c = re_st()
                        .with_regparse_bytes(|cur_bytes| utf_ptr2char(&cur_bytes[i as usize..]));
                    loop {
                        if *c == 0 {
                            emit_fn(1);
                        } else {
                            emit_fn(*c);
                        }
                        emit_fn(NFA_CONCAT);
                        i += utf_char2len(*c);
                        if i >= plen {
                            break;
                        }
                        *c = re_st().with_regparse_bytes(|cur_bytes| {
                            utf_ptr2char(&cur_bytes[i as usize..])
                        });
                    }
                    emit_fn(NFA_COMPOSING);
                    emit_fn(NFA_CONCAT);
                }
                re_st().regparse_mb_adv();
            }

            re_st().regparse_prev_char();
            if re_st().regparse_byte() == b'-' {
                emit_fn(b'-' as i32);
                emit_fn(NFA_CONCAT);
            }

            re_s.regparse_off.set(end_off);
            re_st().regparse_mb_adv();

            if negated {
                emit_fn(NFA_END_NEG_COLL);
            } else {
                emit_fn(NFA_END_COLL);
            }

            if *extra == NFA_ADD_NL {
                emit_fn(if re_s.reg_string.get() != 0 {
                    NL
                } else {
                    NFA_NEWL
                });
                emit_fn(NFA_OR);
                re_s.regflags.set(re_s.regflags.get() | RF_HASNL);
            }

            return Some(true);
        }

        if re_s.reg_strict.get() != 0 {
            emsg(tr(E_MISSINGBRACKET));
            msg_state().rc_did_emsg.set(true);
            return Some(false);
        }
        None
    })
}

fn nfa_regpiece() -> bool {
    RE_STATE.with(|_re_s| {
        let mut old_state = ParseState::new();

        save_parse_state(&mut old_state);
        let my_post_start = POST_VEC.with(|cell| cell.borrow().len());

        if !nfa_regatom() {
            return false;
        }
        let op = peekchr();
        if re_multi_type(op) == NOT_MULTI {
            return true;
        }

        nfa_regpiece_multi(op, &mut old_state, my_post_start)
    })
}

#[inline(never)]
fn nfa_regpiece_multi(op: i32, old_state: &mut ParseState, my_post_start: usize) -> bool {
    let mut minval: i32 = 0;
    let mut maxval: i32 = 0;
    let mut new_state = ParseState::new();
    skipchr();
    if op == magic_fn(b'*' as i32) {
        emit_fn(NFA_STAR);
    } else if op == magic_fn(b'+' as i32) {
        restore_parse_state(&mut *old_state);
        RE_STATE.with(|s| s.curchr.set(-1));
        if !nfa_regatom() {
            return false;
        }
        emit_fn(NFA_STAR);
        emit_fn(NFA_CONCAT);
        skipchr();
    } else if op == magic_fn(b'@' as i32) {
        let c2 = get_at_limit();
        let mut op2 = no_magic(getchr());
        let mut i: i32 = 0;
        match op2 as u8 {
            b'=' => i = NFA_PREV_ATOM_NO_WIDTH,
            b'!' => i = NFA_PREV_ATOM_NO_WIDTH_NEG,
            b'<' => {
                op2 = no_magic(getchr());
                if op2 == b'=' as i32 {
                    i = NFA_PREV_ATOM_JUST_BEFORE;
                } else if op2 == b'!' as i32 {
                    i = NFA_PREV_ATOM_JUST_BEFORE_NEG;
                }
            }
            b'>' => i = NFA_PREV_ATOM_LIKE_PATTERN,
            _ => {}
        }
        if i == 0 {
            semsg!(tr(c"E869: (NFA) Unknown operator '\\@%c'"), op2);
            return false;
        }
        emit_fn(i);
        if i == NFA_PREV_ATOM_JUST_BEFORE || i == NFA_PREV_ATOM_JUST_BEFORE_NEG {
            emit_fn(c2);
        }
    } else if op == magic_fn(b'?' as i32) || op == magic_fn(b'=' as i32) {
        emit_fn(NFA_QUEST);
    } else if op == magic_fn(b'{' as i32) {
        let mut greedy = true;
        let c2 = peekchr();
        if c2 == b'-' as i32 || c2 == magic_fn(b'-' as i32) {
            skipchr();
            greedy = false;
        }
        if !read_limits(&mut minval, &mut maxval) {
            emsg(tr(c"E870: (NFA regexp) Error reading repetition limits"));
            msg_state().rc_did_emsg.set(true);
            return false;
        }
        if minval == 0 && maxval == MAX_LIMIT {
            if greedy {
                emit_fn(NFA_STAR);
            } else {
                emit_fn(NFA_STAR_NONGREEDY);
            }
        } else if maxval == 0 {
            POST_VEC.with(|cell| cell.borrow_mut().truncate(my_post_start));
            emit_fn(NFA_EMPTY);
            return true;
        } else {
            if (RE_STATE.with(|s| s.nfa_re_flags.get()) & RE_AUTO) != 0
                && (maxval > 500 || maxval > minval + 200)
                && (maxval != MAX_LIMIT && minval < 200)
                && !RE_STATE.with(|s| s.wants_nfa.get())
            {
                return false;
            }
            POST_VEC.with(|cell| cell.borrow_mut().truncate(my_post_start));
            save_parse_state(&mut new_state);

            let quest = if greedy {
                NFA_QUEST
            } else {
                NFA_QUEST_NONGREEDY
            };
            for i in 0..maxval {
                restore_parse_state(&mut *old_state);
                let old_post_pos = POST_VEC.with(|cell| cell.borrow().len());
                if !nfa_regatom() {
                    return false;
                }
                if i + 1 > minval {
                    if maxval == MAX_LIMIT {
                        if greedy {
                            emit_fn(NFA_STAR);
                        } else {
                            emit_fn(NFA_STAR_NONGREEDY);
                        }
                    } else {
                        emit_fn(quest);
                    }
                }
                if old_post_pos != my_post_start {
                    emit_fn(NFA_CONCAT);
                }
                if i + 1 > minval && maxval == MAX_LIMIT {
                    break;
                }
            }
            restore_parse_state(&mut new_state);
            RE_STATE.with(|s| s.curchr.set(-1));
        }
    }

    if re_multi_type(peekchr()) != NOT_MULTI {
        emsg(tr(c"E871: (NFA regexp) Can't have a multi follow a multi"));
        msg_state().rc_did_emsg.set(true);
        return false;
    }

    true
}

fn nfa_regconcat() -> bool {
    RE_STATE.with(|re_s| {
        let mut cont = true;
        let mut first = true;

        while cont {
            let p = peekchr();
            if p == NUL as i32
                || p == magic_fn(b'|' as i32)
                || p == magic_fn(b'&' as i32)
                || p == magic_fn(b')' as i32)
            {
                cont = false;
            } else if p == magic_fn(b'Z' as i32) {
                re_s.regflags.set(re_s.regflags.get() | (RF_ICOMBINE));
                skipchr_keepstart();
            } else if p == magic_fn(b'c' as i32) {
                re_s.regflags.set(re_s.regflags.get() | (RF_ICASE));
                skipchr_keepstart();
            } else if p == magic_fn(b'C' as i32) {
                re_s.regflags.set(re_s.regflags.get() | (RF_NOICASE));
                skipchr_keepstart();
            } else if p == magic_fn(b'v' as i32) {
                re_s.reg_magic.set(MAGIC_ALL);
                skipchr_keepstart();
                re_s.curchr.set(-1);
            } else if p == magic_fn(b'm' as i32) {
                re_s.reg_magic.set(MAGIC_ON);
                skipchr_keepstart();
                re_s.curchr.set(-1);
            } else if p == magic_fn(b'M' as i32) {
                re_s.reg_magic.set(MAGIC_OFF);
                skipchr_keepstart();
                re_s.curchr.set(-1);
            } else if p == magic_fn(b'V' as i32) {
                re_s.reg_magic.set(MAGIC_NONE);
                skipchr_keepstart();
                re_s.curchr.set(-1);
            } else {
                if !nfa_regpiece() {
                    return false;
                }
                if !first {
                    emit_fn(NFA_CONCAT);
                } else {
                    first = false;
                }
            }
        }

        true
    })
}

fn nfa_regbranch() -> bool {
    RE_STATE.with(|_re_s| {
        let mut old_post_pos = POST_VEC.with(|cell| cell.borrow().len());
        if !nfa_regconcat() {
            return false;
        }
        while peekchr() == magic_fn(b'&' as i32) {
            skipchr();
            if old_post_pos == POST_VEC.with(|cell| cell.borrow().len()) {
                emit_fn(NFA_EMPTY);
            }
            emit_fn(NFA_NOPEN);
            emit_fn(NFA_PREV_ATOM_NO_WIDTH);
            old_post_pos = POST_VEC.with(|cell| cell.borrow().len());
            if !nfa_regconcat() {
                return false;
            }
            if old_post_pos == POST_VEC.with(|cell| cell.borrow().len()) {
                emit_fn(NFA_EMPTY);
            }
            emit_fn(NFA_CONCAT);
        }
        if old_post_pos == POST_VEC.with(|cell| cell.borrow().len()) {
            emit_fn(NFA_EMPTY);
        }
        true
    })
}

fn nfa_reg(paren: i32) -> bool {
    RE_STATE.with(|re_s| {
        let mut parno: i32 = 0;

        if paren == REG_PAREN {
            if re_s.regnpar.get() >= NSUBEXP as i32 {
                emsg(tr(c"E872: (NFA regexp) Too many '('"));
                msg_state().rc_did_emsg.set(true);
                return false;
            }
            parno = re_s.regnpar.get();
            re_s.regnpar.set(re_s.regnpar.get() + (1));
        } else if paren == REG_ZPAREN {
            if re_s.regnzpar.get() >= NSUBEXP as i32 {
                emsg(tr(c"E879: (NFA regexp) Too many \\z("));
                msg_state().rc_did_emsg.set(true);
                return false;
            }
            parno = re_s.regnzpar.get();
            re_s.regnzpar.set(re_s.regnzpar.get() + (1));
        }

        if re_s.nfa_reg_parse_depth.get() >= REG_MAX_PAREN_DEPTH {
            emsg(tr(E_COMMAND_TOO_COMPLEX));
            msg_state().rc_did_emsg.set(true);
            return false;
        }
        re_s.nfa_reg_parse_depth
            .set(re_s.nfa_reg_parse_depth.get() + (1));

        if !nfa_regbranch() {
            re_s.nfa_reg_parse_depth
                .set(re_s.nfa_reg_parse_depth.get() - (1));
            return false;
        }
        while peekchr() == magic_fn(b'|' as i32) {
            skipchr();
            if !nfa_regbranch() {
                re_s.nfa_reg_parse_depth
                    .set(re_s.nfa_reg_parse_depth.get() - (1));
                return false;
            }
            emit_fn(NFA_OR);
        }

        if paren != REG_NOPAREN && getchr() != magic_fn(b')' as i32) {
            if paren == REG_NPAREN {
                semsg!(
                    tr(E_UNMATCHED_STR_PERCENT_OPEN),
                    if re_s.reg_magic.get() == MAGIC_ALL {
                        c""
                    } else {
                        c"\\"
                    },
                );
            } else {
                semsg!(
                    tr(E_UNMATCHED_STR_OPEN),
                    if re_s.reg_magic.get() == MAGIC_ALL {
                        c""
                    } else {
                        c"\\"
                    },
                );
            }
            msg_state().rc_did_emsg.set(true);
            re_s.nfa_reg_parse_depth
                .set(re_s.nfa_reg_parse_depth.get() - (1));
            return false;
        } else if paren == REG_NOPAREN && peekchr() != NUL as i32 {
            if peekchr() == magic_fn(b')' as i32) {
                semsg!(
                    tr(E_UNMATCHED_STR_CLOSE),
                    if re_s.reg_magic.get() == MAGIC_ALL {
                        c""
                    } else {
                        c"\\"
                    },
                );
            } else {
                emsg(tr(c"E873: (NFA regexp) proper termination error"));
            }
            msg_state().rc_did_emsg.set(true);
            re_s.nfa_reg_parse_depth
                .set(re_s.nfa_reg_parse_depth.get() - (1));
            return false;
        }

        if paren == REG_PAREN {
            re_s.had_endbrace[parno as usize].set(1);
            emit_fn(NFA_MOPEN + parno);
        } else if paren == REG_ZPAREN {
            emit_fn(NFA_ZOPEN + parno);
        }

        re_s.nfa_reg_parse_depth
            .set(re_s.nfa_reg_parse_depth.get() - (1));
        true
    })
}

fn re2post() -> bool {
    if !nfa_reg(REG_NOPAREN) {
        return false;
    }
    emit_fn(NFA_MOPEN);
    true
}

fn alloc_state(
    states: &mut [NfaState],
    c: i32,
    out: Option<usize>,
    out1: Option<usize>,
) -> Option<usize> {
    RE_STATE.with(|re_s| {
        if re_s.istate.get() >= re_s.nstate.get() {
            return None;
        }
        let idx = re_s.istate.get() as usize;
        re_s.istate.set(re_s.istate.get() + (1));
        states[idx] = NfaState {
            c,
            out,
            out1,
            val: 0,
        };
        Some(idx)
    })
}

#[inline(always)]
fn frag(start: Option<usize>, out: crate::regexp::FragOut) -> Frag {
    Frag { start, out }
}

#[inline(always)]
fn list1(slot: NfaOutSlot) -> crate::regexp::FragOut {
    crate::regexp::FragOut::from_one(slot)
}

#[inline(always)]
fn patch(states: &mut [NfaState], l: crate::regexp::FragOut, s: Option<usize>) {
    l.patch(states, s);
}

#[inline(always)]
fn append(mut l1: crate::regexp::FragOut, l2: crate::regexp::FragOut) -> crate::regexp::FragOut {
    l1.extend(l2);
    l1
}

fn st_error() {
    emsg(tr(c"E874: (NFA) Could not pop the stack!"));
}

fn nfa_max_width(states: &[NfaState], startstate: Option<usize>, depth: i32) -> i32 {
    let mut state = startstate;
    let mut len: i32 = 0;

    if depth > 4 {
        return -1;
    }

    while let Some(idx) = state {
        let st = states[idx];
        match st.c {
            NFA_END_INVISIBLE | NFA_END_INVISIBLE_NEG => return len,
            NFA_SPLIT => {
                let l = nfa_max_width(states, st.out, depth + 1);
                let r = nfa_max_width(states, st.out1, depth + 1);
                if l < 0 || r < 0 {
                    return -1;
                }
                return len + l.max(r);
            }
            NFA_ANY | NFA_START_COLL | NFA_START_NEG_COLL => {
                len += MB_MAXBYTES;
                if st.c != NFA_ANY {
                    let Some(out1_idx) = st.out1 else {
                        return -1;
                    };
                    if states[out1_idx].out.is_none() {
                        return -1;
                    }
                    state = states[out1_idx].out;
                    continue;
                }
            }
            NFA_DIGIT | NFA_WHITE | NFA_HEX | NFA_OCTAL => {
                len += 1;
            }
            NFA_IDENT | NFA_SIDENT | NFA_KWORD | NFA_SKWORD | NFA_FNAME | NFA_SFNAME
            | NFA_PRINT | NFA_SPRINT | NFA_NWHITE | NFA_NDIGIT | NFA_NHEX | NFA_NOCTAL
            | NFA_WORD | NFA_NWORD | NFA_HEAD | NFA_NHEAD | NFA_ALPHA | NFA_NALPHA | NFA_LOWER
            | NFA_NLOWER | NFA_UPPER | NFA_NUPPER | NFA_LOWER_IC | NFA_NLOWER_IC | NFA_UPPER_IC
            | NFA_NUPPER_IC | NFA_ANY_COMPOSING => {
                len += 3;
            }
            NFA_START_INVISIBLE
            | NFA_START_INVISIBLE_NEG
            | NFA_START_INVISIBLE_BEFORE
            | NFA_START_INVISIBLE_BEFORE_NEG => {
                state = st.out1.and_then(|o1| states[o1].out);
                continue;
            }
            c if (NFA_BACKREF1..=NFA_ZREF9).contains(&c) || c == NFA_NEWL || c == NFA_SKIP => {
                return -1;
            }
            c if matches!(
                c,
                NFA_BOL
                    | NFA_EOL
                    | NFA_BOF
                    | NFA_EOF
                    | NFA_BOW
                    | NFA_EOW
                    | NFA_NOPEN
                    | NFA_NCLOSE
                    | NFA_LNUM_GT
                    | NFA_LNUM_LT
                    | NFA_COL_GT
                    | NFA_COL_LT
                    | NFA_VCOL_GT
                    | NFA_VCOL_LT
                    | NFA_MARK_GT
                    | NFA_MARK_LT
                    | NFA_VISUAL
                    | NFA_LNUM
                    | NFA_CURSOR
                    | NFA_COL
                    | NFA_VCOL
                    | NFA_MARK
                    | NFA_ZSTART
                    | NFA_ZEND
                    | NFA_OPT_CHARS
                    | NFA_EMPTY
                    | NFA_START_PATTERN
                    | NFA_END_PATTERN
                    | NFA_COMPOSING
                    | NFA_END_COMPOSING
            ) || (NFA_MOPEN..=NFA_ZCLOSE9).contains(&c) => {}
            c => {
                if c < 0 {
                    return -1;
                }
                len += utf_char2len(c);
            }
        }
        state = st.out;
    }
    -1
}

fn post2nfa(states: &mut [NfaState], postfix: &[i32], nfa_calc_size: bool) -> Option<usize> {
    RE_STATE.with(|re_s| {
    if postfix.is_empty() {
        return None;
    }

    let max_stack = if !nfa_calc_size {
        re_s.nstate.get() as usize + 1
    } else {
        0
    };
    let mut stack: Vec<Frag> = Vec::with_capacity(max_stack);

    macro_rules! push {
        ($s:expr) => {
            if stack.len() < max_stack {
                stack.push($s);
            }
        };
    }
    macro_rules! pop {
        ($p:ident) => {{
            let Some(val) = stack.pop() else {
                st_error();
                return None;
            };
            val
        }};
    }

    let mut idx = 0;
    while idx < postfix.len() {
        match postfix[idx] {
            NFA_CONCAT => {
                if !nfa_calc_size {
                    let e2 = pop!(p);
                    let e1 = pop!(p);
                    patch(states, e1.out, e2.start);
                    push!(frag(e1.start, e2.out));
                }
            }
            NFA_OR => {
                if nfa_calc_size {
                    re_s.nstate.set(re_s.nstate.get() + (1));
                } else {
                    let e2 = pop!(p);
                    let e1 = pop!(p);
                    let s = alloc_state(states, NFA_SPLIT, e1.start, e2.start)?;
                    push!(frag(Some(s), append(e1.out, e2.out)));
                }
            }
            NFA_STAR => {
                if nfa_calc_size {
                    re_s.nstate.set(re_s.nstate.get() + (1));
                } else {
                    let e = pop!(p);
                    let s = alloc_state(states, NFA_SPLIT, e.start, None)?;
                    patch(states, e.out, Some(s));
                    push!(frag(Some(s), list1(NfaOutSlot::Out1(s))));
                }
            }
            NFA_STAR_NONGREEDY => {
                if nfa_calc_size {
                    re_s.nstate.set(re_s.nstate.get() + (1));
                } else {
                    let e = pop!(p);
                    let s = alloc_state(states, NFA_SPLIT, None, e.start)?;
                    patch(states, e.out, Some(s));
                    push!(frag(Some(s), list1(NfaOutSlot::Out(s))));
                }
            }
            NFA_QUEST => {
                if nfa_calc_size {
                    re_s.nstate.set(re_s.nstate.get() + (1));
                } else {
                    let e = pop!(p);
                    let s = alloc_state(states, NFA_SPLIT, e.start, None)?;
                    push!(frag(Some(s), append(list1(NfaOutSlot::Out1(s)), e.out)));
                }
            }
            NFA_QUEST_NONGREEDY => {
                if nfa_calc_size {
                    re_s.nstate.set(re_s.nstate.get() + (1));
                } else {
                    let e = pop!(p);
                    let s = alloc_state(states, NFA_SPLIT, None, e.start)?;
                    push!(frag(Some(s), append(list1(NfaOutSlot::Out(s)), e.out)));
                }
            }
            NFA_END_COLL | NFA_END_NEG_COLL => {
                if nfa_calc_size {
                    re_s.nstate.set(re_s.nstate.get() + (1));
                } else {
                    let e = pop!(p);
                    let s = alloc_state(states, NFA_END_COLL, None, None)?;
                    patch(states, e.out, Some(s));
                    if let Some(estart) = e.start {
                        states[estart].out1 = Some(s);
                    }
                    push!(frag(e.start, list1(NfaOutSlot::Out(s))));
                }
            }
            NFA_RANGE => {
                if !nfa_calc_size {
                    let e2 = pop!(p);
                    let e1 = pop!(p);
                    let s2 = e2.start.unwrap();
                    let s1 = e1.start.unwrap();
                    states[s2].val = states[s2].c;
                    states[s2].c = NFA_RANGE_MAX;
                    states[s1].val = states[s1].c;
                    states[s1].c = NFA_RANGE_MIN;
                    patch(states, e1.out, e2.start);
                    push!(frag(e1.start, e2.out));
                }
            }
            NFA_EMPTY => {
                if nfa_calc_size {
                    re_s.nstate.set(re_s.nstate.get() + (1));
                } else {
                    let s = alloc_state(states, NFA_EMPTY, None, None)?;
                    push!(frag(Some(s), list1(NfaOutSlot::Out(s))));
                }
            }
            NFA_OPT_CHARS => {
                idx += 1;
                let mut n = postfix[idx];
                if nfa_calc_size {
                    re_s.nstate.set(re_s.nstate.get() + (n));
                } else {
                    let mut s: Option<usize> = None;
                    let mut e1 = Frag::new();
                    let mut s1: Option<usize> = None;
                    while n > 0 {
                        n -= 1;
                        let e = pop!(p);
                        let cur_s = alloc_state(states, NFA_SPLIT, e.start, None)?;
                        s = Some(cur_s);
                        if e1.out.is_empty() {
                            e1 = e;
                        } else {
                            patch(states, e.out, s1);
                        }
                        e1.out.push(NfaOutSlot::Out1(cur_s));
                        s1 = Some(cur_s);
                    }
                    push!(frag(s, e1.out));
                }
            }
            NFA_PREV_ATOM_NO_WIDTH
            | NFA_PREV_ATOM_NO_WIDTH_NEG
            | NFA_PREV_ATOM_JUST_BEFORE
            | NFA_PREV_ATOM_JUST_BEFORE_NEG
            | NFA_PREV_ATOM_LIKE_PATTERN => {
                let op = postfix[idx];
                let before = op == NFA_PREV_ATOM_JUST_BEFORE || op == NFA_PREV_ATOM_JUST_BEFORE_NEG;
                let pattern = op == NFA_PREV_ATOM_LIKE_PATTERN;
                let (start_state, end_state) = match op {
                    NFA_PREV_ATOM_NO_WIDTH => (NFA_START_INVISIBLE, NFA_END_INVISIBLE),
                    NFA_PREV_ATOM_NO_WIDTH_NEG => (NFA_START_INVISIBLE_NEG, NFA_END_INVISIBLE_NEG),
                    NFA_PREV_ATOM_JUST_BEFORE => (NFA_START_INVISIBLE_BEFORE, NFA_END_INVISIBLE),
                    NFA_PREV_ATOM_JUST_BEFORE_NEG => {
                        (NFA_START_INVISIBLE_BEFORE_NEG, NFA_END_INVISIBLE_NEG)
                    }
                    _ => (NFA_START_PATTERN, NFA_END_PATTERN),
                };
                let mut n: i32 = 0;
                if before {
                    idx += 1;
                    n = postfix[idx];
                }
                if nfa_calc_size {
                    re_s.nstate.set(re_s.nstate.get() + (if pattern { 3 } else { 2 }));
                } else {
                    let e = pop!(p);
                    let s1 = alloc_state(states, end_state, None, None)?;
                    let s = alloc_state(states, start_state, e.start, Some(s1))?;
                    patch(states, e.out, Some(s1));
                    if pattern {
                        let skip = alloc_state(states, NFA_SKIP, None, None)?;
                        states[s1].out = Some(skip);
                        push!(frag(Some(s), list1(NfaOutSlot::Out(skip))));
                    } else {
                        push!(frag(Some(s), list1(NfaOutSlot::Out(s1))));
                        if before {
                            if n <= 0 {
                                n = nfa_max_width(states, e.start, 0);
                            }
                            states[s].val = n;
                        }
                    }
                }
            }
            op if op == NFA_COMPOSING
                || op == NFA_NOPEN
                || (NFA_MOPEN..=NFA_MOPEN9).contains(&op)
                || (NFA_ZOPEN..=NFA_ZOPEN9).contains(&op) =>
            {
                if nfa_calc_size {
                    re_s.nstate.set(re_s.nstate.get() + (2));
                } else {
                    let mopen = op;
                    let mclose = match op {
                        NFA_NOPEN => NFA_NCLOSE,
                        NFA_COMPOSING => NFA_END_COMPOSING,
                        c if (NFA_ZOPEN..=NFA_ZOPEN9).contains(&c) => NFA_ZCLOSE + (c - NFA_ZOPEN),
                        c => c + NSUBEXP as i32,
                    };
                    if stack.is_empty() {
                        let s = alloc_state(states, mopen, None, None)?;
                        let s1 = alloc_state(states, mclose, None, None)?;
                        patch(states, list1(NfaOutSlot::Out(s)), Some(s1));
                        push!(frag(Some(s), list1(NfaOutSlot::Out(s1))));
                    } else {
                        let e = pop!(p);
                        let s = alloc_state(states, mopen, e.start, None)?;
                        let s1 = alloc_state(states, mclose, None, None)?;
                        patch(states, e.out, Some(s1));
                        if mopen == NFA_COMPOSING {
                            patch(states, list1(NfaOutSlot::Out1(s)), Some(s1));
                        }
                        push!(frag(Some(s), list1(NfaOutSlot::Out(s1))));
                    }
                }
            }
            op if (NFA_BACKREF1..=NFA_ZREF9).contains(&op) => {
                if nfa_calc_size {
                    re_s.nstate.set(re_s.nstate.get() + (2));
                } else {
                    let s = alloc_state(states, op, None, None)?;
                    let s1 = alloc_state(states, NFA_SKIP, None, None)?;
                    patch(states, list1(NfaOutSlot::Out(s)), Some(s1));
                    push!(frag(Some(s), list1(NfaOutSlot::Out(s1))));
                }
            }
            NFA_LNUM | NFA_LNUM_GT | NFA_LNUM_LT | NFA_VCOL | NFA_VCOL_GT | NFA_VCOL_LT
            | NFA_COL | NFA_COL_GT | NFA_COL_LT | NFA_MARK | NFA_MARK_GT | NFA_MARK_LT => {
                let op = postfix[idx];
                idx += 1;
                let n = postfix[idx];
                if nfa_calc_size {
                    re_s.nstate.set(re_s.nstate.get() + (1));
                } else {
                    let s = alloc_state(states, op, None, None)?;
                    states[s].val = n;
                    push!(frag(Some(s), list1(NfaOutSlot::Out(s))));
                }
            }
            op => {
                if nfa_calc_size {
                    re_s.nstate.set(re_s.nstate.get() + (1));
                } else {
                    let s = alloc_state(states, op, None, None)?;
                    push!(frag(Some(s), list1(NfaOutSlot::Out(s))));
                }
            }
        }
        idx += 1;
    }

    if nfa_calc_size {
        re_s.nstate.set(re_s.nstate.get() + (1));
        return None;
    }

    let e = pop!(p);
    if !stack.is_empty() {
        emsg(tr(
                c"E875: (NFA regexp) (While converting from postfix to NFA),too many states left on stack",
            ));
        msg_state().rc_did_emsg.set(true);
        return None;
    }

    if re_s.istate.get() >= re_s.nstate.get() {
        emsg(tr(
            c"E876: (NFA regexp) Not enough space to store the whole NFA ",
        ));
        msg_state().rc_did_emsg.set(true);
        return None;
    }

    let match_idx = re_s.istate.get() as usize;
    re_s.istate.set(re_s.istate.get() + (1));
    states[match_idx].c = NFA_MATCH;
    states[match_idx].out = None;
    states[match_idx].out1 = None;

    patch(states, e.out, Some(match_idx));
    e.start
    })
}

fn nfa_postprocess(prog: &mut NfaRegprog) {
    let mut seen = Vec::new();
    let mut todo = Vec::new();
    for i in 0..prog.nstate as usize {
        let st = prog.state[i];
        let c = st.c;
        if c == NFA_START_INVISIBLE
            || c == NFA_START_INVISIBLE_NEG
            || c == NFA_START_INVISIBLE_BEFORE
            || c == NFA_START_INVISIBLE_BEFORE_NEG
        {
            let out1_out = st.out1.and_then(|o1| prog.state[o1].out);
            let directly = if match_follows(&prog.state, out1_out, 0) {
                true
            } else if (c == NFA_START_INVISIBLE || c == NFA_START_INVISIBLE_BEFORE)
                && sets_match_bounds(&prog.state, i, &mut seen, &mut todo)
            {
                // A postponed match would apply its \zs or \ze after those that follow it.
                true
            } else {
                let ch_invisible = failure_chance(&prog.state, st.out, 0);
                let ch_follows = failure_chance(&prog.state, out1_out, 0);
                if c == NFA_START_INVISIBLE_BEFORE || c == NFA_START_INVISIBLE_BEFORE_NEG {
                    if st.val <= 0 && ch_follows > 0 {
                        false
                    } else {
                        ch_follows * 10 < ch_invisible
                    }
                } else {
                    ch_follows < ch_invisible
                }
            };
            if directly {
                prog.state[i].c += 1;
            }
        }
    }
}

/// Whether the body of the look-around at `start` contains `\zs` or `\ze`. A state visited
/// by this walk is marked `start + 1` in `seen`, so walks need not clear it.
fn sets_match_bounds(
    states: &[NfaState],
    start: usize,
    seen: &mut Vec<usize>,
    todo: &mut Vec<usize>,
) -> bool {
    seen.resize(states.len(), 0);
    let end = states[start].out1;
    todo.clear();
    todo.extend(states[start].out);
    while let Some(i) = todo.pop() {
        if Some(i) == end || std::mem::replace(&mut seen[i], start + 1) == start + 1 {
            continue;
        }
        let st = states[i];
        if st.c == NFA_ZSTART || st.c == NFA_ZEND {
            return true;
        }
        todo.extend(st.out);
        todo.extend(st.out1);
    }
    false
}

#[inline(always)]
fn copy_pim(rex: &Regexec<'_>, to: &mut NfaPim, from: &mut NfaPim) {
    to.result = from.result;
    to.state = from.state;
    copy_sub(rex, &mut to.subs.norm, &mut from.subs.norm);
    if rex.nfa_has_zsubexpr {
        copy_sub(rex, &mut to.subs.synt, &mut from.subs.synt);
    }
    to.end = from.end;
}

fn clear_sub(rex: &Regexec<'_>, sub: &mut Regsub) {
    let n = (rex.nfa_nsubexpr as usize).min(NSUBEXP);
    sub.list[..n].fill(MultiPos::empty());
    sub.in_use = 0;
}

#[inline(always)]
fn copy_sub(rex: &Regexec<'_>, to: &mut Regsub, from: &mut Regsub) {
    let in_use = from.in_use;
    to.in_use = in_use;
    if in_use <= 0 {
        return;
    }
    if rex.reg_multi() {
        to.orig_start_col = from.orig_start_col;
    }
    if in_use == 1 {
        to.list[0] = from.list[0];
    } else {
        let n = (in_use as usize).min(NSUBEXP);
        to.list[..n].copy_from_slice(&from.list[..n]);
    }
}

#[inline(always)]
fn copy_sub_off(_rex: &Regexec<'_>, to: &mut Regsub, from: &mut Regsub) {
    if to.in_use < from.in_use {
        to.in_use = from.in_use;
    }
    if from.in_use <= 1 {
        return;
    }
    let n = (from.in_use as usize).min(NSUBEXP);
    to.list[1..n].copy_from_slice(&from.list[1..n]);
}

#[inline(always)]
fn sub_equal(rex: &Regexec<'_>, sub1: &Regsub, sub2: &Regsub) -> bool {
    let todo = sub1.in_use.max(sub2.in_use) as usize;
    let has_backref = rex.nfa_has_backref;
    if todo == 1 && sub1.in_use == 1 && sub2.in_use == 1 && !has_backref {
        let m1 = sub1.list[0];
        let m2 = sub1_vs_sub2_first(m1, sub2.list[0]);
        return m2;
    }
    let m1 = &sub1.list;
    let m2 = &sub2.list;
    for i in 0..todo {
        let s1 = if (i as i32) < sub1.in_use {
            m1[i].start_lnum
        } else {
            -1
        };
        let s2 = if (i as i32) < sub2.in_use {
            m2[i].start_lnum
        } else {
            -1
        };
        if s1 != s2 {
            return false;
        }
        if s1 != -1 && m1[i].start_col != m2[i].start_col {
            return false;
        }
        if has_backref {
            let e1 = if (i as i32) < sub1.in_use {
                m1[i].end_lnum
            } else {
                -1
            };
            let e2 = if (i as i32) < sub2.in_use {
                m2[i].end_lnum
            } else {
                -1
            };
            if e1 != e2 {
                return false;
            }
            if e1 != -1 && m1[i].end_col != m2[i].end_col {
                return false;
            }
        }
    }
    true
}

#[inline(always)]
fn sub1_vs_sub2_first(m1: MultiPos, m2: MultiPos) -> bool {
    m1.start_lnum == m2.start_lnum && (m1.start_lnum == -1 || m1.start_col == m2.start_col)
}

#[inline(always)]
fn has_state_with_pos(
    rex: &Regexec<'_>,
    l: &NfaList,
    state: usize,
    subs: &Regsubs,
    pim: Option<&NfaPim>,
    skip: Range<usize>,
) -> bool {
    let has_zsub = rex.nfa_has_zsubexpr;
    for (i, thread) in l.t[..l.n as usize].iter().enumerate() {
        if !skip.contains(&i)
            && thread.target == ThreadTarget::at_input(state)
            && (l.expanding == Some(i)
                || (sub_equal(rex, &thread.subs.norm, &subs.norm)
                    && (!has_zsub || sub_equal(rex, &thread.subs.synt, &subs.synt))))
            && pim_equal(rex, Some(&thread.pim), pim)
        {
            return true;
        }
    }
    false
}

#[inline(always)]
fn pim_equal(rex: &Regexec<'_>, one: Option<&NfaPim>, two: Option<&NfaPim>) -> bool {
    let one_unused = one.is_none() || one.unwrap().result == NFA_PIM_UNUSED;
    let two_unused = two.is_none() || two.unwrap().result == NFA_PIM_UNUSED;
    if one_unused {
        return two_unused;
    }
    if two_unused {
        return false;
    }
    if one.unwrap().state != two.unwrap().state {
        return false;
    }
    if rex.reg_multi() {
        let p1 = one.unwrap().end.pos();
        let p2 = two.unwrap().end.pos();
        p1.lnum == p2.lnum && p1.col == p2.col
    } else {
        one.unwrap().end.ptr == two.unwrap().end.ptr
    }
}

fn match_follows(states: &[NfaState], startstate: Option<usize>, depth: i32) -> bool {
    let mut state = startstate;
    if depth > 10 {
        return false;
    }
    while let Some(idx) = state {
        let st = states[idx];
        match st.c {
            NFA_MATCH
            | NFA_MCLOSE
            | NFA_END_INVISIBLE
            | NFA_END_INVISIBLE_NEG
            | NFA_END_PATTERN => return true,
            NFA_SPLIT => {
                return match_follows(states, st.out, depth + 1)
                    || match_follows(states, st.out1, depth + 1);
            }
            NFA_START_INVISIBLE
            | NFA_START_INVISIBLE_FIRST
            | NFA_START_INVISIBLE_BEFORE
            | NFA_START_INVISIBLE_BEFORE_FIRST
            | NFA_START_INVISIBLE_NEG
            | NFA_START_INVISIBLE_NEG_FIRST
            | NFA_START_INVISIBLE_BEFORE_NEG
            | NFA_START_INVISIBLE_BEFORE_NEG_FIRST
            | NFA_COMPOSING => {
                state = st.out1.and_then(|o1| states[o1].out);
                continue;
            }
            NFA_ANY | NFA_ANY_COMPOSING | NFA_IDENT | NFA_SIDENT | NFA_KWORD | NFA_SKWORD
            | NFA_FNAME | NFA_SFNAME | NFA_PRINT | NFA_SPRINT | NFA_WHITE | NFA_NWHITE
            | NFA_DIGIT | NFA_NDIGIT | NFA_HEX | NFA_NHEX | NFA_OCTAL | NFA_NOCTAL | NFA_WORD
            | NFA_NWORD | NFA_HEAD | NFA_NHEAD | NFA_ALPHA | NFA_NALPHA | NFA_LOWER
            | NFA_NLOWER | NFA_UPPER | NFA_NUPPER | NFA_LOWER_IC | NFA_NLOWER_IC | NFA_UPPER_IC
            | NFA_NUPPER_IC | NFA_START_COLL | NFA_START_NEG_COLL | NFA_NEWL => return false,
            c => {
                if c > 0 {
                    return false;
                }
            }
        }
        state = st.out;
    }
    false
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn addstate(
    rex: &Regexec<'_>,
    states: &[NfaState],
    lastlist: &mut [[i32; 2]],
    l: &mut NfaList,
    state: Option<usize>,
    subs: &mut Regsubs,
    pim: Option<&mut NfaPim>,
    off_arg: i32,
    depth: i32,
) -> Result<(), TooExpensive> {
    let Some(state_idx) = state else {
        return if depth < 5000 {
            Ok(())
        } else {
            Err(TooExpensive::Recursion)
        };
    };
    addstate_idx(
        rex, states, lastlist, l, state_idx, subs, pim, off_arg, depth,
    )
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn addstate_idx(
    rex: &Regexec<'_>,
    states_slice: &[NfaState],
    lastlist: &mut [[i32; 2]],
    l: &mut NfaList,
    state_idx: usize,
    subs: &mut Regsubs,
    mut pim: Option<&mut NfaPim>,
    off_arg: i32,
    depth: i32,
) -> Result<(), TooExpensive> {
    if depth >= 5000 {
        return Err(TooExpensive::Recursion);
    }

    let st_c = states_slice[state_idx].c;
    match st_c {
        NFA_NCLOSE
        | NFA_MOPEN
        | NFA_ZEND
        | NFA_SPLIT
        | NFA_EMPTY
        | NFA_MCLOSE..=NFA_MCLOSE9
        | NFA_ZCLOSE1..=NFA_ZCLOSE9 => addstate_eps(
            rex,
            states_slice,
            lastlist,
            l,
            state_idx,
            st_c,
            subs,
            pim,
            off_arg,
            depth,
        ),
        c => {
            if (c == NFA_BOL || c == NFA_BOF)
                && rex.input > 0
                && rex.input_byte() != NUL
                && (rex.nfa_endp.is_none()
                    || !rex.reg_multi()
                    || rex.lnum == rex.nfa_endp.unwrap().se_u.pos().lnum)
            {
                return Ok(());
            }

            let ll_idx = rex.nfa_ll_index;
            if lastlist[state_idx][ll_idx] == l.id && st_c != NFA_SKIP {
                // The index of the thread that addstate_here() inserts at.
                let here = (off_arg <= -ADDSTATE_HERE_OFFSET)
                    .then(|| -(off_arg + ADDSTATE_HERE_OFFSET) as usize);
                // This state is already in the list, don't add it again, unless it is
                // an MOPEN that is used for a backreference or when there is a PIM.
                // For NFA_MATCH check the position, lower position is preferred.
                if !rex.nfa_has_backref && pim.is_none() && !l.has_pim && st_c != NFA_MATCH {
                    // When called from addstate_here() do insert before existing states.
                    let found = here.is_some_and(|listindex| {
                        let limit = (l.n as usize).min(listindex);
                        l.t[..limit]
                            .iter()
                            .any(|t| t.target == ThreadTarget::at_input(state_idx))
                    });
                    if here.is_none() || found {
                        return Ok(());
                    }
                }

                // Do not add the state again when it exists with the same positions. A thread
                // queued behind an addstate_here() insertion has a lower priority, so a copy of
                // the state there must not stop the insertion.
                let queued = here.map_or(0..0, |listindex| listindex + 1..l.queued_end);
                if has_state_with_pos(rex, l, state_idx, subs, pim.as_deref(), queued) {
                    return Ok(());
                }
            }

            push_thread(
                rex,
                l,
                ThreadTarget::at_input(state_idx),
                subs,
                pim.as_deref_mut(),
            )?;
            lastlist[state_idx][ll_idx] = l.id;

            if matches!(
                st_c,
                NFA_NOPEN
                    | NFA_ZSTART
                    | NFA_ZCLOSE
                    | NFA_MOPEN1..=NFA_MOPEN9
                    | NFA_ZOPEN..=NFA_ZOPEN9
            ) {
                return addstate_eps(
                    rex,
                    states_slice,
                    lastlist,
                    l,
                    state_idx,
                    st_c,
                    subs,
                    pim,
                    off_arg,
                    depth,
                );
            }
            Ok(())
        }
    }
}

#[inline(always)]
fn push_thread<'a>(
    rex: &Regexec<'_>,
    l: &'a mut NfaList,
    target: ThreadTarget,
    subs: &mut Regsubs,
    pim: Option<&mut NfaPim>,
) -> Result<&'a mut NfaThread, TooExpensive> {
    if l.n as usize == l.len {
        let newlen = l.len * 3 / 2 + 50;
        if rex
            .env
            .exceeds_maxmempattern(newlen * size_of::<NfaThread>())
        {
            return Err(TooExpensive::MaxMemPattern);
        }
        if let Some(h) = l.expanding.take() {
            l.t[h].subs = *subs;
        }
        l.len = newlen;
        l.t.reserve(newlen.saturating_sub(l.t.len()));
    }
    let idx = l.n as usize;
    l.n += 1;
    if idx == l.t.len() {
        l.t.push(NfaThread::new(target));
    }
    let thread = &mut l.t[idx];
    thread.target = target;
    if let Some(pim) = pim {
        copy_pim(rex, &mut thread.pim, pim);
        l.has_pim = true;
    } else {
        thread.pim.result = NFA_PIM_UNUSED;
    }
    copy_sub(rex, &mut thread.subs.norm, &mut subs.norm);
    if rex.nfa_has_zsubexpr {
        copy_sub(rex, &mut thread.subs.synt, &mut subs.synt);
    }
    Ok(thread)
}

#[allow(clippy::too_many_arguments)]
fn addstate_eps(
    rex: &Regexec<'_>,
    states_slice: &[NfaState],
    lastlist: &mut [[i32; 2]],
    l: &mut NfaList,
    state_idx: usize,
    st_c: i32,
    subs: &mut Regsubs,
    mut pim: Option<&mut NfaPim>,
    off_arg: i32,
    depth: i32,
) -> Result<(), TooExpensive> {
    let off = if off_arg <= -ADDSTATE_HERE_OFFSET {
        0
    } else {
        off_arg
    };
    let st_out = states_slice[state_idx].out;
    let st_out1 = states_slice[state_idx].out1;
    match st_c {
        NFA_MATCH => {}
        NFA_SPLIT => {
            if let Some(o) = st_out {
                addstate_idx(
                    rex,
                    states_slice,
                    lastlist,
                    l,
                    o,
                    subs,
                    pim.as_deref_mut(),
                    off_arg,
                    depth + 1,
                )?;
            }
            if let Some(o1) = st_out1 {
                addstate_idx(
                    rex,
                    states_slice,
                    lastlist,
                    l,
                    o1,
                    subs,
                    pim,
                    off_arg,
                    depth + 1,
                )?;
            }
        }
        NFA_EMPTY | NFA_NOPEN | NFA_NCLOSE => {
            if let Some(o) = st_out {
                return addstate_idx(
                    rex,
                    states_slice,
                    lastlist,
                    l,
                    o,
                    subs,
                    pim,
                    off_arg,
                    depth + 1,
                );
            }
        }
        c @ (NFA_MOPEN..=NFA_MOPEN9 | NFA_ZOPEN..=NFA_ZOPEN9 | NFA_ZSTART) => {
            let subidx = if c == NFA_ZSTART {
                0usize
            } else if (NFA_ZOPEN..=NFA_ZOPEN9).contains(&c) {
                (c - NFA_ZOPEN) as usize
            } else {
                (c - NFA_MOPEN) as usize
            };

            let mut save_multipos = MultiPos::new();
            let save_in_use: i32;

            {
                let sub = if (NFA_ZOPEN..=NFA_ZOPEN9).contains(&c) {
                    &mut subs.synt
                } else {
                    &mut subs.norm
                };
                let multi = &mut sub.list;
                if (subidx as i32) < sub.in_use {
                    save_multipos = multi[subidx];
                    save_in_use = -1;
                } else {
                    save_in_use = sub.in_use;
                    for item in &mut multi[sub.in_use as usize..subidx] {
                        *item = MultiPos::empty();
                    }
                    if !rex.reg_multi() {
                        multi[subidx] = MultiPos::empty();
                    }
                    sub.in_use = subidx as i32 + 1;
                }
                if rex.reg_multi() {
                    if off == -1 {
                        multi[subidx].start_lnum = rex.lnum + 1;
                        multi[subidx].start_col = 0;
                    } else {
                        multi[subidx].start_lnum = rex.lnum;
                        multi[subidx].start_col = rex.input_col() + off;
                    }
                    multi[subidx].end_lnum = -1;
                } else {
                    multi[subidx].start_lnum = 0;
                    multi[subidx].start_col = (rex.input_col() + off).max(0);
                }
            }

            if let Some(o) = st_out {
                addstate_idx(
                    rex,
                    states_slice,
                    lastlist,
                    l,
                    o,
                    subs,
                    pim,
                    off_arg,
                    depth + 1,
                )?;
            }
            let sub = if (NFA_ZOPEN..=NFA_ZOPEN9).contains(&st_c) {
                &mut subs.synt
            } else {
                &mut subs.norm
            };
            if save_in_use == -1 {
                sub.list[subidx] = save_multipos;
            } else {
                sub.in_use = save_in_use;
            }
        }
        c @ (NFA_MCLOSE..=NFA_MCLOSE9 | NFA_ZCLOSE..=NFA_ZCLOSE9 | NFA_ZEND) => {
            if c == NFA_MCLOSE && rex.nfa_has_zend && subs.norm.list[0].end_lnum >= 0 {
                if let Some(o) = st_out {
                    return addstate_idx(
                        rex,
                        states_slice,
                        lastlist,
                        l,
                        o,
                        subs,
                        pim,
                        off_arg,
                        depth + 1,
                    );
                }
            } else {
                let subidx = if c == NFA_ZEND {
                    0usize
                } else if (NFA_ZCLOSE..=NFA_ZCLOSE9).contains(&c) {
                    (c - NFA_ZCLOSE) as usize
                } else {
                    (c - NFA_MCLOSE) as usize
                };

                let save_in_use: i32;
                let save_multipos: MultiPos;
                {
                    let sub = if (NFA_ZCLOSE..=NFA_ZCLOSE9).contains(&c) {
                        &mut subs.synt
                    } else {
                        &mut subs.norm
                    };
                    save_in_use = sub.in_use;
                    if sub.in_use <= subidx as i32 {
                        sub.in_use = subidx as i32 + 1;
                    }
                    let multi = &mut sub.list;
                    save_multipos = multi[subidx];
                    if rex.reg_multi() {
                        if off == -1 {
                            multi[subidx].end_lnum = rex.lnum + 1;
                            multi[subidx].end_col = 0;
                        } else {
                            multi[subidx].end_lnum = rex.lnum;
                            multi[subidx].end_col = rex.input_col() + off;
                        }
                    } else {
                        multi[subidx].end_lnum = 0;
                        multi[subidx].end_col = (rex.input_col() + off).max(0);
                    }
                }

                if let Some(o) = st_out {
                    addstate_idx(
                        rex,
                        states_slice,
                        lastlist,
                        l,
                        o,
                        subs,
                        pim,
                        off_arg,
                        depth + 1,
                    )?;
                }
                let sub = if (NFA_ZCLOSE..=NFA_ZCLOSE9).contains(&st_c) {
                    &mut subs.synt
                } else {
                    &mut subs.norm
                };
                sub.list[subidx] = save_multipos;
                sub.in_use = save_in_use;
            }
        }
        _ => {}
    }
    Ok(())
}

#[inline(always)]
fn copy_thread(rex: &Regexec<'_>, dst: &mut NfaThread, src: &mut NfaThread) {
    dst.target = src.target;
    dst.skip_end = src.skip_end;
    if src.pim.result == NFA_PIM_UNUSED {
        dst.pim.result = NFA_PIM_UNUSED;
    } else {
        copy_pim(rex, &mut dst.pim, &mut src.pim);
    }
    copy_sub(rex, &mut dst.subs.norm, &mut src.subs.norm);
    if rex.nfa_has_zsubexpr {
        copy_sub(rex, &mut dst.subs.synt, &mut src.subs.synt);
    }
}

#[allow(clippy::too_many_arguments)]
fn addstate_here(
    rex: &Regexec<'_>,
    states: &[NfaState],
    lastlist: &mut [[i32; 2]],
    l: &mut NfaList,
    state: Option<usize>,
    pim: Option<&mut NfaPim>,
    temp_subs: &mut Regsubs,
    ip: &mut i32,
) -> Result<(), TooExpensive> {
    let tlen = l.n;
    let listidx = *ip;
    copy_sub(
        rex,
        &mut temp_subs.norm,
        &mut l.t[listidx as usize].subs.norm,
    );
    if rex.nfa_has_zsubexpr {
        copy_sub(
            rex,
            &mut temp_subs.synt,
            &mut l.t[listidx as usize].subs.synt,
        );
    }

    // Threads after `listidx` stay queued behind the states inserted here.
    l.queued_end = tlen as usize;
    l.expanding = Some(listidx as usize);
    let added = addstate(
        rex,
        states,
        lastlist,
        l,
        state,
        temp_subs,
        pim,
        -listidx - ADDSTATE_HERE_OFFSET,
        0,
    );
    l.queued_end = 0;
    l.expanding = None;
    added?;
    if listidx + 1 == tlen {
        return Ok(());
    }
    let count = l.n - tlen;
    if count == 0 {
        return Ok(());
    }
    if count == 1 {
        let src_idx = (l.n - 1) as usize;
        let dst_idx = listidx as usize;
        if dst_idx != src_idx {
            let (left, right) = l.t.split_at_mut(src_idx);
            copy_thread(rex, &mut left[dst_idx], &mut right[0]);
        }
    } else if count > 1 {
        let needed = (l.n + count - 1) as usize;
        if needed >= l.len {
            let newlen = l.len * 3 / 2 + 50;
            if rex
                .env
                .exceeds_maxmempattern(newlen * size_of::<NfaThread>())
            {
                return Err(TooExpensive::MaxMemPattern);
            }
            l.len = newlen;
        }
        if needed > l.t.len() {
            l.t.resize(needed, l.t[listidx as usize]);
        }
        l.t.copy_within(
            (listidx as usize + 1)..(l.n as usize),
            (listidx + count) as usize,
        );
        l.t.copy_within(
            ((l.n - 1) as usize)..((l.n - 1 + count) as usize),
            listidx as usize,
        );
    }
    l.n -= 1;
    *ip = listidx - 1;
    Ok(())
}

/// Returns whether character `curc` matches the character `c` of a pattern, with `reg_ic` for
/// 'ignorecase'.
#[inline(always)]
fn char_matches(c: i32, curc: i32, reg_ic: bool) -> bool {
    c == curc || (reg_ic && utf_fold(c) == utf_fold(curc))
}

/// Returns whether the collection `coll`, a `[]` or `[^]`, matches character `curc`, which is
/// not NUL. The caller supplies the input-dependent test for an item with composing marks.
#[inline(always)]
fn collection_matches(
    states: &[NfaState],
    coll: &NfaState,
    curc: i32,
    reg_ic: bool,
    env: &MatchEnv,
    mut composing_matches: impl FnMut(Option<usize>) -> bool,
) -> bool {
    let result_if_matched = coll.c == NFA_START_COLL;
    let mut state = coll.out;
    while let Some(s_idx) = state {
        let st = states[s_idx];
        if st.c == NFA_COMPOSING {
            if composing_matches(st.out) {
                return result_if_matched;
            }
            state = st.out1.and_then(|end| states[end].out);
            continue;
        }
        if st.c == NFA_END_COLL {
            return !result_if_matched;
        }
        if st.c == NFA_RANGE_MIN {
            let mut c1 = st.val;
            let next_st = states[st.out.unwrap()];
            let c2 = next_st.val;
            if curc >= c1 && curc <= c2 {
                return result_if_matched;
            }
            if reg_ic {
                let curc_low = utf_fold(curc);
                while c1 <= c2 {
                    if utf_fold(c1) == curc_low {
                        return result_if_matched;
                    }
                    c1 += 1;
                }
            }
            state = next_st.out;
            continue;
        }
        let listed = if st.c < 0 {
            check_char_class(st.c, curc, env)
        } else {
            char_matches(st.c, curc, reg_ic)
        };
        if listed {
            return result_if_matched;
        }
        state = st.out;
    }
    false
}

/// Returns whether character `curc` is in the class that state `c` tests: `\i` to `\U`, and the
/// `[a-z]`-like collections compiled to a class.
// Not inlined: when it is, LLVM moves every class test out of the loop over the states, so each
// character pays for every test, used by the pattern or not.
#[inline(never)]
fn class_matches(rex: &Regexec<'_>, c: i32, curc: i32) -> bool {
    class_test(c, curc, rex.reg_ic, &rex.env)
}

/// The test of [`class_matches`], with `reg_ic` for 'ignorecase' and the options in `env`.
#[inline(always)]
fn class_test(c: i32, curc: i32, reg_ic: bool, env: &MatchEnv) -> bool {
    let nul = NUL as i32;
    match c {
        NFA_IDENT => env.is_idc(curc),
        NFA_SIDENT => !ascii_isdigit(curc) && env.is_idc(curc),
        NFA_KWORD => env.iswordc(curc),
        NFA_SKWORD => !ascii_isdigit(curc) && env.iswordc(curc),
        NFA_FNAME => env.isfilec(curc),
        NFA_SFNAME => !ascii_isdigit(curc) && env.isfilec(curc),
        NFA_PRINT => vim_isprintc(curc),
        NFA_SPRINT => !ascii_isdigit(curc) && vim_isprintc(curc),
        NFA_WHITE => ascii_iswhite(curc),
        NFA_NWHITE => curc != nul && !ascii_iswhite(curc),
        NFA_DIGIT => ri_digit(curc),
        NFA_NDIGIT => curc != nul && !ri_digit(curc),
        NFA_HEX => ri_hex(curc),
        NFA_NHEX => curc != nul && !ri_hex(curc),
        NFA_OCTAL => ri_octal(curc),
        NFA_NOCTAL => curc != nul && !ri_octal(curc),
        NFA_WORD => ri_word(curc),
        NFA_NWORD => curc != nul && !ri_word(curc),
        NFA_HEAD => ri_head(curc),
        NFA_NHEAD => curc != nul && !ri_head(curc),
        NFA_ALPHA => ri_alpha(curc),
        NFA_NALPHA => curc != nul && !ri_alpha(curc),
        NFA_LOWER => ri_lower(curc),
        NFA_NLOWER => curc != nul && !ri_lower(curc),
        NFA_UPPER => ri_upper(curc),
        NFA_NUPPER => curc != nul && !ri_upper(curc),
        NFA_LOWER_IC => ri_lower(curc) || (reg_ic && ri_upper(curc)),
        NFA_NLOWER_IC => curc != nul && !(ri_lower(curc) || (reg_ic && ri_upper(curc))),
        NFA_UPPER_IC => ri_upper(curc) || (reg_ic && ri_lower(curc)),
        NFA_NUPPER_IC => curc != nul && !(ri_upper(curc) || (reg_ic && ri_lower(curc))),
        _ => unreachable!("state {c} is not a character class"),
    }
}

/// Returns whether character `c` is in the `[:name:]` class `cls` of a collection, with the
/// options in `env`.
// Not inlined, like class_matches().
#[inline(never)]
fn check_char_class(cls: i32, c: i32, env: &MatchEnv) -> bool {
    match cls {
        NFA_CLASS_ALNUM => {
            if (1..128).contains(&c) && (c as u8).is_ascii_alphanumeric() {
                return true;
            }
        }
        NFA_CLASS_ALPHA => {
            if (1..128).contains(&c) && (c as u8).is_ascii_alphabetic() {
                return true;
            }
        }
        NFA_CLASS_BLANK => {
            if c == b' ' as i32 || c == b'\t' as i32 {
                return true;
            }
        }
        NFA_CLASS_CNTRL => {
            if (1..=127).contains(&c) && (c as u8).is_ascii_control() {
                return true;
            }
        }
        NFA_CLASS_DIGIT => {
            if ascii_isdigit(c) {
                return true;
            }
        }
        NFA_CLASS_GRAPH => {
            if (1..=127).contains(&c) && (c as u8).is_ascii_graphic() {
                return true;
            }
        }
        NFA_CLASS_LOWER => {
            if env.casemap().is_lower(c) && c != 170 && c != 186 {
                return true;
            }
        }
        NFA_CLASS_PRINT => {
            if vim_isprintc(c) {
                return true;
            }
        }
        NFA_CLASS_PUNCT => {
            if (1..128).contains(&c) && (c as u8).is_ascii_punctuation() {
                return true;
            }
        }
        NFA_CLASS_SPACE => {
            if (9..=13).contains(&c) || c == b' ' as i32 {
                return true;
            }
        }
        NFA_CLASS_UPPER => {
            if env.casemap().is_upper(c) {
                return true;
            }
        }
        NFA_CLASS_XDIGIT => {
            if ascii_isxdigit(c) {
                return true;
            }
        }
        NFA_CLASS_TAB => {
            if c == b'\t' as i32 {
                return true;
            }
        }
        NFA_CLASS_RETURN => {
            if c == b'\r' as i32 {
                return true;
            }
        }
        NFA_CLASS_BACKSPACE => {
            if c == BS {
                return true;
            }
        }
        NFA_CLASS_ESCAPE => {
            if c == ESC {
                return true;
            }
        }
        NFA_CLASS_IDENT => {
            if env.is_idc(c) {
                return true;
            }
        }
        NFA_CLASS_KEYWORD => {
            if env.iswordc(c) {
                return true;
            }
        }
        NFA_CLASS_FNAME => {
            if env.isfilec(c) {
                return true;
            }
        }
        _ => {
            siemsg!(tr(E_ILL_CHAR_CLASS), i64::from(cls));
            return false;
        }
    }
    false
}

fn line_replay_end(rex: &Regexec<'_>, text: &[u8], mut len: i32) -> Option<Lpos> {
    (rex.cstrncmp(text, rex.rest(), &mut len) == 0).then(|| Lpos {
        lnum: rex.lnum,
        col: rex.input_col().saturating_add(len),
    })
}

fn match_backref(rex: &Regexec<'_>, sub: &Regsub, subidx: i32) -> Option<Lpos> {
    if sub.in_use <= subidx {
        return Some(rex.cur_pos());
    }
    let mpos = sub.list[subidx as usize];
    if mpos.start_lnum < 0 || mpos.end_lnum < 0 {
        return Some(rex.cur_pos());
    }
    if mpos.start_lnum == rex.lnum && mpos.end_lnum == rex.lnum {
        return line_replay_end(
            rex,
            rex.line_from(mpos.start_col as usize),
            mpos.end_col - mpos.start_col,
        );
    }
    if !rex.reg_multi() {
        return None;
    }
    rex.replay_end(
        Lpos {
            lnum: mpos.start_lnum,
            col: mpos.start_col,
        },
        Lpos {
            lnum: mpos.end_lnum,
            col: mpos.end_col,
        },
    )
    .ok()
}

fn match_zref(rex: &mut Regexec<'_>, subidx: i32) -> Option<Lpos> {
    rex.cleanup_zsubexpr();
    let Some(ref em) = RE_STATE.with(|s| s.re_extmatch_in.get()) else {
        return Some(rex.cur_pos());
    };
    let Some(ref m_cstr) = em.matches[subidx as usize] else {
        return Some(rex.cur_pos());
    };
    line_replay_end(rex, m_cstr.to_bytes(), m_cstr.as_bytes().len() as i32)
}
fn nfa_save_listids(lastlist: &mut [[i32; 2]], list: &mut [i32]) {
    for (dst, st) in list.iter_mut().zip(lastlist.iter_mut()) {
        *dst = st[1];
        st[1] = 0;
    }
}

fn nfa_restore_listids(lastlist: &mut [[i32; 2]], list: &[i32]) {
    for (st, &src) in lastlist.iter_mut().zip(list) {
        st[1] = src;
    }
}

#[inline(always)]
fn nfa_re_num_cmp(val: u64, op: i32, pos: u64) -> bool {
    if op == 1 {
        pos > val
    } else if op == 2 {
        pos < val
    } else {
        val == pos
    }
}

#[allow(clippy::too_many_arguments)]
fn recursive_regmatch(
    rex: &mut Regexec<'_>,
    nfa_s: &RegexpNfaState,
    state: usize,
    pim: Option<&NfaPim>,
    prog: &NfaRegprog,
    lastlist: &mut [[i32; 2]],
    submatch: &mut Regsubs,
    m: &mut Regsubs,
    m_end: Option<&mut Lpos>,
    listids: &mut Vec<i32>,
) -> Result<bool, TooExpensive> {
    let save_reginput = rex.input;
    let save_reglnum = rex.lnum;
    let save_regline = rex.line.clone();
    let save_nfa_match = rex.nfa_match;
    let save_nfa_listid = rex.nfa_listid;
    let save_nfa_endp = rex.nfa_endp;
    let mut endpos = SaveSe::new();
    let mut endposp: Option<SaveSe> = None;
    let mut need_restore = false;

    if let Some(pim) = pim {
        // Start at the position where the postponed match was.
        if rex.reg_multi() {
            rex.set_input(pim.end.pos().col as usize);
        } else if let Some(ptr) = pim.end.ptr {
            rex.set_input(ptr);
        }
    }

    let st = (&prog.state)[state];
    if st.c == NFA_START_INVISIBLE_BEFORE
        || st.c == NFA_START_INVISIBLE_BEFORE_FIRST
        || st.c == NFA_START_INVISIBLE_BEFORE_NEG
        || st.c == NFA_START_INVISIBLE_BEFORE_NEG_FIRST
    {
        // The recursive match must end at the current position, which `pim` gives when it
        // is set.
        if let Some(pim) = pim {
            endpos.se_u = pim.end;
        } else if rex.reg_multi() {
            endpos.se_u = RegPos::from_pos(rex.cur_pos());
        } else {
            endpos.se_u.ptr = Some(rex.input);
        }
        endposp = Some(endpos);

        // Go back the specified number of characters, or as far as the start of the previous
        // line, to try matching "\@<=" or not matching "\@<!".
        // The earliest start that matches wins, while the backtracking engine tries the nearest
        // start first, so their groups can differ: `\%(\(.\)\|\)\@<=b` on "ab" gives group 1 "a"
        // here and "" there. Upstream does the same, and `:help /\@<=` says the engines differ.
        if st.val <= 0 {
            if rex.reg_multi() {
                rex.lnum -= 1;
                match rex.getline(rex.lnum) {
                    Some(line) => rex.line = line,
                    // Can't go before the first line.
                    None => rex.lnum += 1,
                }
            }
            rex.input = 0;
        } else {
            let (col, back) = rex.chars_before(rex.input_col(), st.val);
            rex.input = col as usize;
            if back < st.val && rex.reg_multi() {
                // Not enough characters in this line: go back from the end of the previous line.
                rex.lnum -= 1;
                match rex.getline(rex.lnum) {
                    Some(line) => {
                        rex.line = line;
                        let end = rex.line().len() as Colnr;
                        rex.input = rex.chars_before(end, st.val).0 as usize;
                    }
                    // Can't go before the first line.
                    None => rex.lnum += 1,
                }
            }
        }
    }
    if rex.nfa_ll_index == 1 {
        let nstate_len = prog.nstate as usize;
        if listids.len() < nstate_len {
            listids.resize(nstate_len, 0);
        }
        nfa_save_listids(&mut lastlist[..nstate_len], listids);
        need_restore = true;
    } else {
        rex.nfa_ll_index += 1;
        if rex.nfa_listid <= rex.nfa_alt_listid {
            rex.nfa_listid = rex.nfa_alt_listid;
        }
    }

    rex.nfa_endp = endposp;
    let result = nfa_regmatch_ctx(
        rex,
        nfa_s,
        prog,
        lastlist,
        st.out,
        &mut *submatch,
        &mut *m,
        m_end,
    );

    if need_restore {
        nfa_restore_listids(&mut lastlist[..prog.nstate as usize], listids);
    } else {
        rex.nfa_ll_index -= 1;
        rex.nfa_alt_listid = rex.nfa_listid;
    }

    // Restore the position in the text.
    rex.lnum = save_reglnum;
    rex.line = save_regline;
    rex.input = save_reginput;
    if result.is_ok() {
        rex.nfa_match = save_nfa_match;
        rex.nfa_listid = save_nfa_listid;
    }
    rex.nfa_endp = save_nfa_endp;

    result
}

fn failure_chance(states: &[NfaState], state: Option<usize>, depth: i32) -> i32 {
    let Some(state_idx) = state else {
        return 1;
    };
    let st = states[state_idx];
    let c = st.c;
    if depth > 4 {
        return 1;
    }
    match c {
        NFA_SPLIT => {
            if st.out.is_some_and(|o| states[o].c == NFA_SPLIT)
                || st.out1.is_some_and(|o1| states[o1].c == NFA_SPLIT)
            {
                return 1;
            }
            let l = failure_chance(states, st.out, depth + 1);
            let r = failure_chance(states, st.out1, depth + 1);
            l.min(r)
        }
        NFA_ANY => 1,
        NFA_MATCH | NFA_MCLOSE | NFA_ANY_COMPOSING => 0,
        NFA_START_INVISIBLE
        | NFA_START_INVISIBLE_FIRST
        | NFA_START_INVISIBLE_NEG
        | NFA_START_INVISIBLE_NEG_FIRST
        | NFA_START_INVISIBLE_BEFORE
        | NFA_START_INVISIBLE_BEFORE_FIRST
        | NFA_START_INVISIBLE_BEFORE_NEG
        | NFA_START_INVISIBLE_BEFORE_NEG_FIRST
        | NFA_START_PATTERN => 5,
        NFA_BOL | NFA_EOL | NFA_BOF | NFA_EOF | NFA_NEWL => 99,
        NFA_BOW | NFA_EOW => 90,
        x if (NFA_MOPEN..=NFA_ZCLOSE9).contains(&x) || x == NFA_NOPEN || x == NFA_NCLOSE => {
            failure_chance(states, st.out, depth + 1)
        }
        x if (NFA_BACKREF1..=NFA_ZREF9).contains(&x) => 94,
        NFA_LNUM_GT | NFA_LNUM_LT | NFA_COL_GT | NFA_COL_LT | NFA_VCOL_GT | NFA_VCOL_LT
        | NFA_MARK_GT | NFA_MARK_LT | NFA_VISUAL => 85,
        NFA_LNUM => 90,
        NFA_CURSOR | NFA_COL | NFA_VCOL | NFA_MARK => 98,
        NFA_COMPOSING => 95,
        x if x > 0 => 95,
        _ => 50,
    }
}

fn skip_to_start(rex: &Regexec<'_>, start: RegStart, col: Colnr) -> Option<Colnr> {
    start
        .find(rex.line_from(col as usize), rex.reg_ic)
        .map(|off| col + off as Colnr)
}

pub(crate) fn find_match_text_in_bytes(
    line_bytes: &[u8],
    col: &mut Colnr,
    regstart: i32,
    match_text: &[u8],
    reg_ic: bool,
) -> Option<Colnr> {
    loop {
        let mut matched = true;
        let mut s1 = match_text;
        let cur_off = (*col as usize).min(line_bytes.len());
        let regstart_len2 = crate::mbyte::utf_slice2len(&line_bytes[cur_off..]);
        let mut s2_off = (cur_off + regstart_len2).min(line_bytes.len());
        if !reg_ic {
            if let Some(rest) = line_bytes.get(s2_off..)
                && rest.starts_with(match_text)
            {
                s2_off += match_text.len();
            } else {
                matched = false;
            }
        } else {
            while !s1.is_empty() {
                let c1_len = crate::mbyte::utf_slice2len(s1);
                let c1 = crate::mbyte::utf_slice2char(s1);
                let rem = &line_bytes[s2_off..];
                if rem.is_empty() {
                    matched = false;
                    break;
                }
                let c2_len = crate::mbyte::utf_slice2len(rem);
                let c2 = crate::mbyte::utf_slice2char(rem);
                if c1 != c2 && utf_fold(c1) != utf_fold(c2) {
                    matched = false;
                    break;
                }
                s1 = &s1[c1_len..];
                s2_off += c2_len;
            }
        }
        if matched && at_literal_end(&line_bytes[cur_off..], s2_off - cur_off) {
            return Some(s2_off as Colnr);
        }

        *col += crate::mbyte::utfc_slice2len(&line_bytes[cur_off..]) as Colnr;
        let next_off = (*col as usize).min(line_bytes.len());
        let off = find_regstart(&line_bytes[next_off..], regstart, reg_ic)?;
        *col += off as Colnr;
    }
}

fn find_match_text(
    rex: &mut Regexec<'_>,
    startcol: &mut Colnr,
    regstart: i32,
    match_text: &[u8],
) -> i32 {
    let mut col = *startcol;
    let found_end_col =
        find_match_text_in_bytes(rex.line(), &mut col, regstart, match_text, rex.reg_ic);
    *startcol = col;
    let Some(end_col) = found_end_col else {
        return 0;
    };
    rex.cleanup_subexpr();
    if rex.reg_multi() {
        rex.rmm_startpos[0] = Lpos {
            lnum: rex.lnum,
            col,
        };
        rex.rmm_endpos[0] = Lpos {
            lnum: rex.lnum,
            col: end_col,
        };
    } else {
        rex.rm_startp[0] = Some(col as usize);
        rex.rm_endp[0] = Some(end_col as usize);
    }
    1
}

fn match_composing(
    rex: &Regexec<'_>,
    states: &[NfaState],
    sta: Option<usize>,
    curc: i32,
    clen: i32,
) -> bool {
    let Some(sta_idx) = sta else {
        return false;
    };
    if !rex.reg_icombine
        && utf_char2len(curc) >= clen
        && states[sta_idx]
            .out
            .is_some_and(|next| states[next].c != NFA_END_COMPOSING)
    {
        // A required mark cannot match a character with no composing tail.
        return false;
    }
    let base = states[sta_idx].c;
    let has_base = !utf_iscomposing_legacy(base);
    if has_base {
        if !char_matches(base, curc, rex.reg_ic) {
            return false;
        }
        if rex.reg_icombine {
            return true;
        }
    }
    let Some(text) = rex.rest().get(..clen as usize) else {
        return false;
    };
    let tail = &text[crate::mbyte::utf_slice2len(text)..];
    let first = if has_base { states[sta_idx].out } else { sta };
    let mut pattern = std::iter::successors(first, |&i| states[i].out)
        .map(|i| states[i].c)
        .take_while(|&c| c != NFA_END_COMPOSING);
    if has_base {
        cluster_tail_matches(pattern, tail, false, rex.reg_ic)
    } else {
        // A leading composing mark searches *within* the character, even with \Z.
        pattern.all(|need| codepoints(tail).any(|got| got == need))
    }
}

fn nfa_did_time_out(rex: &mut Regexec<'_>) -> bool {
    let limit = rex.nfa_time_limit;
    if limit.is_some_and(profile_passed_limit) {
        rex.nfa_timed_out = true;
        return true;
    }
    false
}

impl Regexec<'_> {
    /// Stops the NFA match, for the reason `why`.
    fn nfa_give_up(&mut self, why: TooExpensive) {
        if why == TooExpensive::MaxMemPattern {
            self.nfa_e363 += 1;
        }
        self.nfa_match = Err(why);
    }
}

fn nfa_regmatch(
    rex: &mut Regexec<'_>,
    prog: &NfaRegprog,
    lastlist: &mut [[i32; 2]],
    start: Option<usize>,
    submatch: &mut Regsubs,
    m: &mut Regsubs,
) -> Result<bool, TooExpensive> {
    NFA_STATE.with(|nfa_s| nfa_regmatch_ctx(rex, nfa_s, prog, lastlist, start, submatch, m, None))
}

/// Visit the interior of a character only if a literal or replay might end there. A zero-width
/// assertion can expose another state at the current position through addstate_here().
#[inline]
fn input_step(rex: &Regexec<'_>, prog: &NfaRegprog, list: &NfaList, curc: i32, clen: i32) -> i32 {
    if clen <= 1 || rex.reg_icombine {
        return clen;
    }
    let base_len = utf_ptr2len(rex.rest());
    if base_len < clen
        && list.t[..list.n as usize].iter().any(|t| {
            if t.target.arrival != Arrival::AtInput {
                return false;
            }
            match prog.state[t.target.state].c {
                NFA_ANY
                | NFA_START_COLL
                | NFA_START_NEG_COLL
                | NFA_COMPOSING
                | NFA_NEWL
                | NFA_IDENT..=NFA_NUPPER_IC => false,
                NFA_SKIP => t.skip_end.lnum == rex.lnum && t.skip_end.col < rex.input_col() + clen,
                c if c > 0 => char_matches(c, curc, rex.reg_ic),
                _ => true,
            }
        })
    {
        base_len
    } else {
        clen
    }
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn queue_transition(
    rex: &Regexec<'_>,
    states: &[NfaState],
    lastlist: &mut [[i32; 2]],
    next: &mut NfaList,
    state: usize,
    subs: &mut Regsubs,
    pim: Option<&mut NfaPim>,
    off: i32,
    skip_end: Option<Lpos>,
    after_character: bool,
) -> Result<(), TooExpensive> {
    if after_character {
        let target = ThreadTarget {
            state,
            arrival: Arrival::AfterCharacter {
                capture_col: rex.input_col() + off,
            },
        };
        let thread = push_thread(rex, next, target, subs, pim)?;
        if let Some(end) = skip_end {
            thread.skip_end = end;
        }
    } else {
        addstate_idx(rex, states, lastlist, next, state, subs, pim, off, 0)?;
        if let Some(end) = skip_end {
            next.t[(next.n - 1) as usize].skip_end = end;
        }
    }
    Ok(())
}

/// Runs the NFA from `start` with the submatches in `m`. A match of the whole pattern is stored
/// in `submatch`. A match of a look-around or `\@>` sub-pattern replaces `m` and stores where
/// it ended in `m_end`.
#[allow(clippy::too_many_arguments)]
fn nfa_regmatch_ctx(
    rex: &mut Regexec<'_>,
    nfa_s: &RegexpNfaState,
    prog: &NfaRegprog,
    lastlist: &mut [[i32; 2]],
    start: Option<usize>,
    submatch: &mut Regsubs,
    m: &mut Regsubs,
    mut m_end: Option<&mut Lpos>,
) -> Result<bool, TooExpensive> {
    let Some(start_idx) = start else {
        return Ok(false);
    };
    let mut flag: usize = 0;
    let mut character_end: Option<usize> = None;
    let mut go_to_nextline = false;
    let mut loop_count: u32 = 0;
    let mut listids: Vec<i32> = Vec::new();
    let toplevel = (&prog.state)[start_idx].c == NFA_MOPEN;
    let mut start_hint = prog
        .start_hint(rex.reg_ic)
        .filter(|hint| rex.reg_maxcol == 0 || matches!(hint, RegStart::Char(_)));

    if toplevel {
        rex.breakcheck();
    }
    if rex.got_int() || nfa_did_time_out(rex) {
        return Ok(false);
    }

    rex.nfa_match = Ok(false);

    let init_len = prog.nstate as usize + 1;
    let (mut t0, mut t1) = if let Some([b0, b1]) = nfa_s.rec_listbuf.borrow_mut().pop() {
        (b0, b1)
    } else {
        (Vec::with_capacity(init_len), Vec::with_capacity(init_len))
    };
    if t0.capacity() < init_len {
        t0.reserve(init_len - t0.len());
    }
    if t1.capacity() < init_len {
        t1.reserve(init_len - t1.len());
    }
    let mut list: [NfaList; 2] = [
        NfaList {
            t: t0,
            n: 0,
            len: init_len,
            id: rex.nfa_listid + 1,
            has_pim: false,
            queued_end: 0,
            expanding: None,
        },
        NfaList {
            t: t1,
            n: 0,
            len: init_len,
            id: 0,
            has_pim: false,
            queued_end: 0,
            expanding: None,
        },
    ];

    let r = if toplevel {
        let start_col = rex.input_col();
        m.norm.list[0].start_lnum = rex.lnum;
        m.norm.list[0].start_col = start_col;
        m.norm.orig_start_col = start_col;
        m.norm.in_use = 1;
        let start_out = (&prog.state)[start_idx].out;
        addstate(
            rex,
            &prog.state,
            lastlist,
            &mut list[0],
            start_out,
            m,
            None,
            0,
            0,
        )
    } else {
        addstate(
            rex,
            &prog.state,
            lastlist,
            &mut list[0],
            start,
            m,
            None,
            0,
            0,
        )
    };
    if let Err(why) = r {
        rex.nfa_give_up(why);
        return finish_nfa_regmatch(rex, nfa_s, &mut list);
    }

    loop {
        let (curc, mut clen) = if let Some(end) = character_end {
            (utf_ptr2char(rex.rest()), (end - rex.input) as i32)
        } else {
            match rex.rest() {
                [] => (NUL as i32, 0),
                [b0, after @ ..] if *b0 < 0x80 && after.first().is_none_or(|&b| b < 0x80) => {
                    (i32::from(*b0), 1)
                }
                rest => (utf_ptr2char(rest), utfc_ptr2len(rest)),
            }
        };
        if curc == NUL as i32 {
            clen = 0;
            go_to_nextline = false;
        }
        if matches!(start_hint, Some(RegStart::AsciiPair(_))) && (curc >= 0x80 || clen > 1) {
            start_hint = None;
        }

        let this_idx = flag;
        flag ^= 1;
        rex.nfa_listid += 1;
        if prog.re_engine == AUTOMATIC_ENGINE as u32 && rex.nfa_listid >= NFA_MAX_STATES {
            rex.nfa_give_up(TooExpensive::TooManyStates);
            return finish_nfa_regmatch(rex, nfa_s, &mut list);
        }

        let [ref mut l0, ref mut l1] = list;
        let (thislist, nextlist) = if this_idx == 0 { (l0, l1) } else { (l1, l0) };
        nextlist.n = 0;
        nextlist.has_pim = false;

        thislist.id = rex.nfa_listid;
        nextlist.id = rex.nfa_listid + 1;

        if thislist.n == 0 {
            break;
        }
        let step = input_step(rex, prog, thislist, curc, clen);

        let mut goto_nextchar = false;
        let mut listidx: i32 = 0;
        while listidx < thislist.n {
            loop_count = loop_count.wrapping_add(1);
            if (loop_count & 63) == 0 {
                rex.breakcheck();
            }
            if rex.got_int() {
                break;
            }
            let check_timeout = {
                if rex.nfa_time_limit.is_some() {
                    let c = rex.nfa_time_count + 1;
                    if c == 20 {
                        rex.nfa_time_count = 0;
                        true
                    } else {
                        rex.nfa_time_count = c;
                        false
                    }
                } else {
                    false
                }
            };
            if check_timeout && nfa_did_time_out(rex) {
                break;
            }
            let t_idx = listidx as usize;
            let t_state_idx = thislist.t[t_idx].target.state;
            // Only a step into this character can have queued a delayed successor.
            if character_end.is_some() {
                if let Arrival::AfterCharacter { capture_col } = thislist.t[t_idx].target.arrival {
                    let t = &mut thislist.t[t_idx];
                    let pim = (t.pim.result != NFA_PIM_UNUSED).then_some(&mut t.pim);
                    let r = queue_transition(
                        rex,
                        &prog.state,
                        lastlist,
                        nextlist,
                        t_state_idx,
                        &mut t.subs,
                        pim,
                        (capture_col - rex.input_col()).max(0),
                        (prog.state[t_state_idx].c == NFA_SKIP).then_some(t.skip_end),
                        step < clen,
                    );
                    if let Err(why) = r {
                        rex.nfa_give_up(why);
                        return finish_nfa_regmatch(rex, nfa_s, &mut list);
                    }
                    listidx += 1;
                    continue;
                }
                if matches!(
                    prog.state[t_state_idx].c,
                    NFA_ANY | NFA_START_COLL | NFA_START_NEG_COLL | NFA_IDENT..=NFA_NUPPER_IC
                ) {
                    listidx += 1;
                    continue;
                }
            }
            let t_st = &prog.state[t_state_idx];

            let mut add_state: Option<usize> = None;
            let mut add_here = false;
            let mut skip = None;
            let mut next_skip_end = None;
            let mut add_off: i32 = 0;

            match t_st.c {
                NFA_MATCH | NFA_END_INVISIBLE | NFA_END_INVISIBLE_NEG | NFA_END_PATTERN
                    if !rex.reg_icombine && rex.input != 0 && utf_iscomposing_legacy(curc) => {}
                NFA_MATCH => {
                    rex.nfa_match = Ok(true);
                    copy_sub(rex, &mut submatch.norm, &mut thislist.t[t_idx].subs.norm);
                    if rex.nfa_has_zsubexpr {
                        copy_sub(rex, &mut submatch.synt, &mut thislist.t[t_idx].subs.synt);
                    }
                    if nextlist.n == 0 {
                        clen = 0;
                    }
                    goto_nextchar = true;
                    break;
                }
                NFA_END_INVISIBLE | NFA_END_INVISIBLE_NEG | NFA_END_PATTERN => {
                    if let Some(endp) = rex.nfa_endp
                        && if rex.reg_multi() {
                            let end_pos = endp.se_u.pos();

                            rex.lnum != end_pos.lnum || rex.input_col() != end_pos.col
                        } else {
                            endp.se_u.ptr != Some(rex.input)
                        }
                    {
                        listidx += 1;
                        continue;
                    }
                    if t_st.c != NFA_END_INVISIBLE_NEG {
                        copy_sub(rex, &mut m.norm, &mut thislist.t[t_idx].subs.norm);
                        if rex.nfa_has_zsubexpr {
                            copy_sub(rex, &mut m.synt, &mut thislist.t[t_idx].subs.synt);
                        }
                        if let Some(end) = m_end.as_deref_mut() {
                            *end = Lpos {
                                lnum: rex.lnum,
                                col: rex.input_col(),
                            };
                        }
                    }
                    rex.nfa_match = Ok(true);
                    if nextlist.n == 0 {
                        clen = 0;
                    }
                    goto_nextchar = true;
                    break;
                }
                NFA_START_INVISIBLE
                | NFA_START_INVISIBLE_FIRST
                | NFA_START_INVISIBLE_NEG
                | NFA_START_INVISIBLE_NEG_FIRST
                | NFA_START_INVISIBLE_BEFORE
                | NFA_START_INVISIBLE_BEFORE_FIRST
                | NFA_START_INVISIBLE_BEFORE_NEG
                | NFA_START_INVISIBLE_BEFORE_NEG_FIRST => {
                    let st_c = t_st.c;
                    let out1_out = t_st.out1.and_then(|o1| (&prog.state)[o1].out);
                    if thislist.t[t_idx].pim.result != NFA_PIM_UNUSED
                        || st_c == NFA_START_INVISIBLE_FIRST
                        || st_c == NFA_START_INVISIBLE_NEG_FIRST
                        || st_c == NFA_START_INVISIBLE_BEFORE_FIRST
                        || st_c == NFA_START_INVISIBLE_BEFORE_NEG_FIRST
                    {
                        // Match on a copy of this thread's submatches: a buffer shared between
                        // threads leaks the groups one look-around sets into the next.
                        let mut sub_m = thislist.t[t_idx].subs;
                        let res = match recursive_regmatch(
                            rex,
                            nfa_s,
                            t_state_idx,
                            None,
                            prog,
                            lastlist,
                            &mut *submatch,
                            &mut sub_m,
                            None,
                            &mut listids,
                        ) {
                            Ok(res) => res,
                            Err(why) => {
                                rex.nfa_match = Err(why);
                                return finish_nfa_regmatch(rex, nfa_s, &mut list);
                            }
                        };
                        let is_neg = st_c == NFA_START_INVISIBLE_NEG
                            || st_c == NFA_START_INVISIBLE_NEG_FIRST
                            || st_c == NFA_START_INVISIBLE_BEFORE_NEG
                            || st_c == NFA_START_INVISIBLE_BEFORE_NEG_FIRST;
                        if res != is_neg {
                            if !is_neg {
                                // Continue with what the look-around matched, \zs and \ze too.
                                thislist.t[t_idx].subs = sub_m;
                            }
                            add_here = true;
                            add_state = out1_out;
                        }
                    } else {
                        let mut scratch_pim = NfaPim::new();
                        let mut temp_subs = Regsubs::new();
                        scratch_pim.state = Some(t_state_idx);
                        scratch_pim.result = NFA_PIM_TODO;
                        scratch_pim.subs.norm.in_use = 0;
                        scratch_pim.subs.synt.in_use = 0;
                        if rex.reg_multi() {
                            scratch_pim.end = RegPos::from_pos(rex.cur_pos());
                        } else {
                            scratch_pim.end.ptr = Some(rex.input);
                        }
                        if let Err(why) = addstate_here(
                            rex,
                            &prog.state,
                            lastlist,
                            &mut *thislist,
                            out1_out,
                            Some(&mut scratch_pim),
                            &mut temp_subs,
                            &mut listidx,
                        ) {
                            rex.nfa_give_up(why);
                            return finish_nfa_regmatch(rex, nfa_s, &mut list);
                        }
                    }
                }
                NFA_START_PATTERN => {
                    let out1_out = t_st.out1.and_then(|o1| (&prog.state)[o1].out);
                    // As for a look-around, match on a copy of this thread's submatches.
                    let mut sub_m = thislist.t[t_idx].subs;
                    let mut atom_end = Lpos::default();
                    let res = match recursive_regmatch(
                        rex,
                        nfa_s,
                        t_state_idx,
                        None,
                        prog,
                        lastlist,
                        &mut *submatch,
                        &mut sub_m,
                        Some(&mut atom_end),
                        &mut listids,
                    ) {
                        Ok(res) => res,
                        Err(why) => {
                            rex.nfa_match = Err(why);
                            return finish_nfa_regmatch(rex, nfa_s, &mut list);
                        }
                    };
                    if res {
                        thislist.t[t_idx].subs = sub_m;
                        skip = out1_out.map(|state| (state, atom_end));
                    }
                }
                NFA_BOL => {
                    if rex.input == 0 {
                        add_here = true;
                        add_state = t_st.out;
                    }
                }
                NFA_EOL => {
                    if curc == NUL as i32 {
                        add_here = true;
                        add_state = t_st.out;
                    }
                }
                NFA_BOW => {
                    if curc != NUL as i32 {
                        let this_class = rex.env.class_of(rex.rest());
                        if this_class > 1 && rex.prev_class() != this_class {
                            add_here = true;
                            add_state = t_st.out;
                        }
                    }
                }
                NFA_EOW => {
                    if rex.input != 0 {
                        let this_class = rex.env.class_of(rex.rest());
                        let prev_class = rex.prev_class();
                        if this_class != prev_class && prev_class != 0 && prev_class != 1 {
                            add_here = true;
                            add_state = t_st.out;
                        }
                    }
                }
                NFA_BOF => {
                    if rex.lnum == 0
                        && rex.input == 0
                        && (!rex.reg_multi() || rex.reg_firstlnum == 1)
                    {
                        add_here = true;
                        add_state = t_st.out;
                    }
                }
                NFA_EOF => {
                    if rex.lnum == rex.reg_maxline && curc == NUL as i32 {
                        add_here = true;
                        add_state = t_st.out;
                    }
                }
                NFA_COMPOSING => {
                    if match_composing(rex, &prog.state, t_st.out, curc, clen) {
                        add_state = t_st.out1.and_then(|o1| (&prog.state)[o1].out);
                        add_off = clen;
                    }
                }
                NFA_NEWL => {
                    if curc == NUL as i32
                        && !rex.reg_line_lbr
                        && rex.reg_multi()
                        && rex.lnum <= rex.reg_maxline
                    {
                        go_to_nextline = true;
                        add_state = t_st.out;
                        add_off = -1;
                    } else if curc == b'\n' as i32 && rex.reg_line_lbr {
                        add_state = t_st.out;
                        add_off = 1;
                    }
                }
                NFA_START_COLL | NFA_START_NEG_COLL => {
                    if curc != NUL as i32
                        && collection_matches(
                            &prog.state,
                            t_st,
                            curc,
                            rex.reg_ic,
                            &rex.env,
                            |first| {
                                // The parser emits a composing collection item only for a base
                                // plus a tail; a one-byte input cannot contain that tail.
                                (clen > 1 || rex.reg_icombine)
                                    && match_composing(rex, &prog.state, first, curc, clen)
                            },
                        )
                    {
                        add_state = t_st.out1.and_then(|o1| (&prog.state)[o1].out);
                        add_off = clen;
                    }
                }
                NFA_ANY => {
                    if curc > 0 {
                        add_state = t_st.out;
                        add_off = clen;
                    }
                }
                NFA_ANY_COMPOSING => {
                    if utf_iscomposing_legacy(curc) {
                        add_off = clen;
                    } else {
                        add_here = true;
                        add_off = 0;
                    }
                    add_state = t_st.out;
                }
                c @ NFA_IDENT..=NFA_NUPPER_IC => {
                    if class_matches(rex, c, curc) {
                        add_state = t_st.out;
                        add_off = clen;
                    }
                }
                c @ NFA_BACKREF1..=NFA_ZREF9 => {
                    let end = if (NFA_BACKREF1..=NFA_BACKREF9).contains(&c) {
                        let subidx = c - NFA_BACKREF1 + 1;
                        match_backref(rex, &thislist.t[t_idx].subs.norm, subidx)
                    } else {
                        let subidx = c - NFA_ZREF1 + 1;
                        match_zref(rex, subidx)
                    };
                    skip = t_st.out.zip(end);
                }
                NFA_SKIP => {
                    skip = Some((t_state_idx, thislist.t[t_idx].skip_end));
                }
                NFA_LNUM | NFA_LNUM_GT | NFA_LNUM_LT => {
                    if rex.reg_multi()
                        && nfa_re_num_cmp(
                            t_st.val as u64,
                            t_st.c - NFA_LNUM,
                            (rex.lnum as u64).wrapping_add(rex.reg_firstlnum as u64),
                        )
                    {
                        add_here = true;
                        add_state = t_st.out;
                    }
                }
                NFA_COL | NFA_COL_GT | NFA_COL_LT => {
                    if nfa_re_num_cmp(t_st.val as u64, t_st.c - NFA_COL, (rex.input + 1) as u64) {
                        add_here = true;
                        add_state = t_st.out;
                    }
                }
                NFA_VCOL | NFA_VCOL_GT | NFA_VCOL_LT => {
                    let op = t_st.c - NFA_VCOL;
                    let col = rex.input_col();
                    if !(op != 1 && col > t_st.val * MB_MAXBYTES) {
                        let mut matched = false;
                        let wp_mut = if rex.reg_win.is_null() {
                            crate::globals::curwin()
                        } else {
                            rex.reg_win.clone()
                        };
                        if op == 1 && col - 1 > t_st.val && col > 100 {
                            let mut ts = wp_mut.buf().b_p_ts.get();
                            if ts < 4 {
                                ts = 4;
                            }
                            matched = i64::from(col) > i64::from(t_st.val) * ts;
                        }
                        if !matched {
                            let mut lnum = if rex.reg_multi() {
                                rex.reg_firstlnum + rex.lnum
                            } else {
                                1
                            };
                            if rex.reg_multi()
                                && (lnum <= 0 || lnum > wp_mut.buf().b_ml.ml_line_count.get())
                            {
                                lnum = 1;
                            }
                            let vcol = crate::plines::win_linetabsize_bytes(
                                &wp_mut,
                                lnum,
                                rex.line(),
                                col,
                            );
                            matched =
                                nfa_re_num_cmp(t_st.val as u64, op, (vcol as u64).wrapping_add(1));
                        }
                        if matched {
                            add_here = true;
                            add_state = t_st.out;
                        }
                    }
                }
                NFA_MARK | NFA_MARK_GT | NFA_MARK_LT => {
                    let fm = mark_get(
                        &rex.reg_buf,
                        &crate::globals::curwin(),
                        None,
                        K_MARK_BUF_LOCAL,
                        t_st.val,
                    );
                    if let Some(fm) = fm
                        && fm.mark.lnum > 0
                    {
                        let pos = &fm.mark;
                        let pos_col =
                            if pos.lnum == rex.lnum + rex.reg_firstlnum && pos.col == MAXCOL {
                                rex.getline_len(pos.lnum - rex.reg_firstlnum)
                            } else {
                                pos.col
                            };
                        let cur_col = rex.input_col();
                        let st_c = t_st.c;
                        let matched = if pos.lnum == rex.lnum + rex.reg_firstlnum {
                            if pos_col == cur_col {
                                st_c == NFA_MARK
                            } else if pos_col < cur_col {
                                st_c == NFA_MARK_GT
                            } else {
                                st_c == NFA_MARK_LT
                            }
                        } else if pos.lnum < rex.lnum + rex.reg_firstlnum {
                            st_c == NFA_MARK_GT
                        } else {
                            st_c == NFA_MARK_LT
                        };
                        if matched {
                            add_here = true;
                            add_state = t_st.out;
                        }
                    }
                }
                NFA_CURSOR => {
                    if rex.reg_win_cursor.is_some_and(|cur| {
                        rex.lnum + rex.reg_firstlnum == cur.lnum && rex.input_col() == cur.col
                    }) {
                        add_here = true;
                        add_state = t_st.out;
                    }
                }
                NFA_VISUAL => {
                    if rex.match_visual() {
                        add_here = true;
                        add_state = t_st.out;
                    }
                }
                NFA_MOPEN1..=NFA_MOPEN9 | NFA_ZOPEN..=NFA_ZOPEN9 | NFA_NOPEN | NFA_ZSTART => {}
                c => {
                    if char_matches(c, curc, rex.reg_ic) {
                        add_state = t_st.out;
                        add_off = step;
                    }
                }
            }

            if let Some((state, end)) = skip {
                let here = rex.cur_pos();
                if here.lnum == end.lnum && here.col == end.col {
                    add_state = prog.state[state].out;
                    add_here = true;
                } else {
                    let reaches_end = if curc == NUL as i32 {
                        if !rex.reg_multi() || rex.reg_line_lbr || here.lnum >= end.lnum {
                            listidx += 1;
                            continue;
                        }
                        go_to_nextline = true;
                        add_off = -1;
                        here.lnum + 1 == end.lnum && end.col == 0
                    } else {
                        add_off = if here.lnum == end.lnum && end.col < here.col + clen {
                            step
                        } else {
                            clen
                        };
                        here.lnum == end.lnum && here.col + add_off >= end.col
                    };
                    if reaches_end {
                        add_state = prog.state[state].out;
                    } else {
                        add_state = Some(state);
                        next_skip_end = Some(end);
                    }
                }
            }
            if let Some(add_state_idx) = add_state {
                let mut has_pim = thislist.t[t_idx].pim.result != NFA_PIM_UNUSED;

                if has_pim && (clen == 0 || match_follows(&prog.state, add_state, 0)) {
                    let pim_state_idx = thislist.t[t_idx].pim.state.unwrap();
                    let pim_c = (&prog.state)[pim_state_idx].c;
                    let is_neg = pim_c == NFA_START_INVISIBLE_NEG
                        || pim_c == NFA_START_INVISIBLE_NEG_FIRST
                        || pim_c == NFA_START_INVISIBLE_BEFORE_NEG
                        || pim_c == NFA_START_INVISIBLE_BEFORE_NEG_FIRST;
                    let res = if thislist.t[t_idx].pim.result == NFA_PIM_TODO {
                        // Start from this thread's submatches, as a direct look-around does, so
                        // copying the result back cannot clear groups set before it.
                        let mut sub_m = thislist.t[t_idx].subs;
                        let r = recursive_regmatch(
                            rex,
                            nfa_s,
                            pim_state_idx,
                            Some(&thislist.t[t_idx].pim),
                            prog,
                            lastlist,
                            &mut *submatch,
                            &mut sub_m,
                            None,
                            &mut listids,
                        );
                        // A postponed look-around that gives up counts as matching, while
                        // `rex.nfa_match` keeps why it gave up: the match fails unless a thread
                        // reaches the end of the pattern after it.
                        let matched = r != Ok(false);

                        thislist.t[t_idx].pim.result = if matched {
                            NFA_PIM_MATCH
                        } else {
                            NFA_PIM_NOMATCH
                        };

                        if matched != is_neg {
                            copy_sub_off(
                                rex,
                                &mut thislist.t[t_idx].pim.subs.norm,
                                &mut sub_m.norm,
                            );

                            if rex.nfa_has_zsubexpr {
                                copy_sub_off(
                                    rex,
                                    &mut thislist.t[t_idx].pim.subs.synt,
                                    &mut sub_m.synt,
                                );
                            }
                        }
                        matched
                    } else {
                        thislist.t[t_idx].pim.result == NFA_PIM_MATCH
                    };

                    if res != is_neg {
                        let t_cur = &mut thislist.t[t_idx];
                        copy_sub_off(rex, &mut t_cur.subs.norm, &mut t_cur.pim.subs.norm);

                        if rex.nfa_has_zsubexpr {
                            copy_sub_off(rex, &mut t_cur.subs.synt, &mut t_cur.pim.subs.synt);
                        }
                    } else {
                        listidx += 1;
                        continue;
                    }
                    has_pim = false;
                }

                let mut scratch_pim;
                let pim_arg = if has_pim {
                    scratch_pim = NfaPim::new();
                    copy_pim(rex, &mut scratch_pim, &mut thislist.t[t_idx].pim);
                    Some(&mut scratch_pim)
                } else {
                    None
                };

                let r = if add_here {
                    let mut temp_subs = Regsubs::new();
                    addstate_here(
                        rex,
                        &prog.state,
                        lastlist,
                        &mut *thislist,
                        add_state,
                        pim_arg,
                        &mut temp_subs,
                        &mut listidx,
                    )
                } else {
                    queue_transition(
                        rex,
                        &prog.state,
                        lastlist,
                        nextlist,
                        add_state_idx,
                        &mut thislist.t[t_idx].subs,
                        pim_arg,
                        add_off,
                        next_skip_end,
                        step < clen && add_off != step,
                    )
                };
                if let Err(why) = r {
                    rex.nfa_give_up(why);
                    return finish_nfa_regmatch(rex, nfa_s, &mut list);
                }
            }

            listidx += 1;
        }

        let inside = step < clen && nextlist.n != 0;
        if !inside
            && !goto_nextchar
            && rex.nfa_match == Ok(false)
            && ((toplevel
                && rex.lnum == 0
                && clen != 0
                && (rex.reg_maxcol == 0 || rex.input_col() < rex.reg_maxcol))
                || rex.nfa_endp.is_some_and(|endp| {
                    if rex.reg_multi() {
                        let end_pos = endp.se_u.pos();
                        rex.lnum < end_pos.lnum
                            || (rex.lnum == end_pos.lnum && rex.input_col() < end_pos.col)
                    } else {
                        endp.se_u.ptr.is_some_and(|end| rex.input < end)
                    }
                }))
        {
            if toplevel {
                let mut add = true;
                if let Some(start) = start_hint
                    && clen != 0
                {
                    if nextlist.n == 0 {
                        if matches!(start, RegStart::AsciiPair(_)) {
                            let text = rex.line_from(rex.input + clen as usize);
                            let next = start.find(text, rex.reg_ic);
                            if next.is_some_and(|at| !text[at].is_ascii()) {
                                start_hint = None;
                            } else {
                                let skipped = next.unwrap_or(text.len());
                                // Skipping ASCII positions must not postpone automatic
                                // fallback: the two engines can produce different matches.
                                if prog.re_engine == AUTOMATIC_ENGINE as u32 {
                                    if skipped >= (NFA_MAX_STATES - rex.nfa_listid - 1) as usize {
                                        rex.nfa_give_up(TooExpensive::TooManyStates);
                                        return finish_nfa_regmatch(rex, nfa_s, &mut list);
                                    }
                                    rex.nfa_listid += skipped as i32;
                                    nextlist.id = rex.nfa_listid + 1;
                                }
                                let Some(off) = next else {
                                    break;
                                };
                                rex.set_input(rex.input + off);
                            }
                        } else {
                            let Some(col) = skip_to_start(rex, start, rex.input_col() + clen)
                            else {
                                break;
                            };
                            rex.set_input((col - clen) as usize);
                        }
                    } else {
                        // Checking if the required start character matches is cheaper than
                        // adding a state that won't match.
                        let c = utf_ptr2char(rex.line_from(rex.input + clen as usize));
                        if !start.matches(c, rex.reg_ic) {
                            add = false;
                        }
                    }
                }
                if add {
                    let start_col = rex.input_col() + clen;
                    m.norm.list[0].start_col = start_col;
                    m.norm.orig_start_col = start_col;
                    let start_out = (&prog.state)[start_idx].out;
                    if let Err(why) = addstate(
                        rex,
                        &prog.state,
                        lastlist,
                        &mut *nextlist,
                        start_out,
                        m,
                        None,
                        clen,
                        0,
                    ) {
                        rex.nfa_give_up(why);
                        return finish_nfa_regmatch(rex, nfa_s, &mut list);
                    }
                }
            } else {
                let mut saved = None;
                // At the end of a line the match can only start on the next line: use that
                // position instead of the line break.
                if rex.reg_multi()
                    && clen == 0
                    && rex
                        .nfa_endp
                        .is_some_and(|endp| rex.lnum < endp.se_u.pos().lnum)
                    && let Some(next_line) = rex.getline(rex.lnum + 1)
                {
                    saved = Some((
                        std::mem::replace(&mut rex.line, next_line),
                        rex.input,
                        rex.lnum,
                    ));
                    rex.input = 0;
                    rex.lnum += 1;
                }

                let r = addstate_idx(
                    rex,
                    &prog.state,
                    lastlist,
                    &mut *nextlist,
                    start_idx,
                    m,
                    None,
                    clen,
                    0,
                );

                if let Some((line, input, lnum)) = saved {
                    rex.line = line;
                    rex.input = input;
                    rex.lnum = lnum;
                }

                if let Err(why) = r {
                    rex.nfa_give_up(why);
                    return finish_nfa_regmatch(rex, nfa_s, &mut list);
                }
            }
        }

        character_end = inside.then(|| rex.input + clen as usize);
        if clen != 0 {
            rex.advance_input(if inside { step } else { clen } as usize);
        } else if go_to_nextline
            || (rex.reg_multi()
                && rex
                    .nfa_endp
                    .is_some_and(|endp| rex.lnum < endp.se_u.pos().lnum))
        {
            rex.nextline();
        } else {
            break;
        }

        loop_count = loop_count.wrapping_add(1);
        if (loop_count & 63) == 0 {
            rex.breakcheck();
        }
        if rex.got_int() {
            break;
        }
        let check_timeout = {
            if rex.nfa_time_limit.is_some() {
                let c = rex.nfa_time_count + 1;
                if c == 20 {
                    rex.nfa_time_count = 0;
                    true
                } else {
                    rex.nfa_time_count = c;
                    false
                }
            } else {
                false
            }
        };
        if check_timeout && nfa_did_time_out(rex) {
            break;
        }
    }

    finish_nfa_regmatch(rex, nfa_s, &mut list)
}

fn finish_nfa_regmatch(
    rex: &Regexec<'_>,
    nfa_s: &RegexpNfaState,
    list: &mut [NfaList; 2],
) -> Result<bool, TooExpensive> {
    if list[0].t.capacity() > 0 && list[1].t.capacity() > 0 {
        let mut rec = nfa_s.rec_listbuf.borrow_mut();
        if rec.len() < 16 {
            let pair = [
                std::mem::take(&mut list[0].t),
                std::mem::take(&mut list[1].t),
            ];
            rec.push(pair);
        }
    }
    rex.nfa_match
}

/// Tries to match `prog` at column `col` of the current line; returns 0 for no match, else
/// one more than the number of the line the match ends in.
fn nfa_regtry(
    rex: &mut Regexec<'_>,
    prog: &NfaRegprog,
    lastlist: &mut [[i32; 2]],
    col: Colnr,
    tm: Option<Proftime>,
    timed_out: Option<&mut i32>,
) -> Result<i32, TooExpensive> {
    let mut subs = Regsubs::new();
    let mut m = Regsubs::new();

    rex.set_input(col as usize);
    rex.nfa_time_limit = tm;
    rex.nfa_timed_out = false;
    rex.nfa_time_count = 0;

    clear_sub(rex, &mut subs.norm);
    clear_sub(rex, &mut m.norm);
    if rex.nfa_has_zsubexpr {
        clear_sub(rex, &mut subs.synt);
        clear_sub(rex, &mut m.synt);
    }

    let result = nfa_regmatch(rex, prog, lastlist, prog.start, &mut subs, &mut m);
    if rex.nfa_timed_out
        && let Some(timed_out) = timed_out
    {
        *timed_out = 1;
    }
    if !result? {
        return Ok(0);
    }

    rex.cleanup_subexpr();
    let groups = &subs.norm.list[..subs.norm.in_use as usize];
    if rex.reg_multi() {
        for (i, item) in groups.iter().enumerate() {
            rex.rmm_startpos[i] = Lpos {
                lnum: item.start_lnum,
                col: item.start_col,
            };
            rex.rmm_endpos[i] = Lpos {
                lnum: item.end_lnum,
                col: item.end_col,
            };
        }
        rex.rmm_matchcol = subs.norm.orig_start_col;
        if rex.rmm_startpos[0].lnum < 0 {
            rex.rmm_startpos[0] = Lpos { lnum: 0, col };
        }
        if rex.rmm_endpos[0].lnum < 0 {
            rex.rmm_endpos[0] = rex.cur_pos();
        } else {
            // Use the line number of "\ze".
            rex.lnum = rex.rmm_endpos[0].lnum;
        }
    } else {
        let len = rex.line().len();
        let at =
            |lnum: Linenr, col: Colnr| (lnum >= 0 && col >= 0).then(|| (col as usize).min(len));
        for (i, item) in groups.iter().enumerate() {
            rex.rm_startp[i] = at(item.start_lnum, item.start_col);
            rex.rm_endp[i] = at(item.end_lnum, item.end_col);
        }
        if rex.rm_startp[0].is_none() {
            rex.rm_startp[0] = Some((col as usize).min(len));
        }
        if rex.rm_endp[0].is_none() {
            rex.rm_endp[0] = Some(rex.input);
        }
    }

    RE_STATE.with(|s| s.re_extmatch_out.set(None));

    if prog.reghasz == REX_SET {
        rex.cleanup_zsubexpr();
        let mut extmatch = RegExtmatch::default();
        // Only accept valid single-line matches.
        for i in 1..subs.synt.in_use as usize {
            let mpos = subs.synt.list[i];
            if rex.reg_multi() {
                if mpos.start_lnum >= 0
                    && mpos.start_lnum == mpos.end_lnum
                    && mpos.end_col >= mpos.start_col
                    && let Some(line) = rex.getline(mpos.start_lnum)
                {
                    let line = line.bytes();
                    let start = (mpos.start_col as usize).min(line.len());
                    let end = (mpos.end_col as usize).min(line.len());
                    extmatch.matches[i] = cstring_from_bytes(&line[start..end]);
                }
            } else if mpos.start_lnum >= 0 && mpos.end_lnum >= 0 && mpos.end_col >= mpos.start_col {
                let text = rex.line_from(mpos.start_col as usize);
                let len = (mpos.end_col - mpos.start_col) as usize;
                extmatch.matches[i] = cstring_from_bytes(&text[..len.min(text.len())]);
            }
        }
        RE_STATE.with(|s| s.re_extmatch_out.set(Some(std::rc::Rc::new(extmatch))));
    }

    Ok(1 + rex.lnum)
}

/// Matches `prog` from column `startcol` of the line or string `rex` matches. `Err` means the
/// match gave up, and the automatic engine has to fall back to backtracking.
pub(super) fn nfa_regexec_both(
    prog: &NfaRegprog,
    rex: &mut Regexec<'_>,
    startcol: Colnr,
    tm: Option<Proftime>,
    timed_out: Option<&mut i32>,
) -> Result<i32, TooExpensive> {
    let mut retval: i32 = 0;
    let mut col = startcol;

    // If the pattern contains "\c" or "\C": overrule the value of reg_ic.
    if (prog.regflags & RF_ICASE) != 0 {
        rex.reg_ic = true;
    } else if (prog.regflags & RF_NOICASE) != 0 {
        rex.reg_ic = false;
    }

    // If the pattern contains "\Z": overrule the value of reg_icombine.
    if (prog.regflags & RF_ICOMBINE) != 0 {
        rex.reg_icombine = true;
    }

    // A pattern anchored at the start of the line can't match further on.
    if prog.reganch && col > 0 {
        return Ok(0);
    }

    rex.lnum = 0;
    rex.nfa_has_zend = prog.has_zend;
    rex.nfa_has_backref = prog.has_backref;
    rex.nfa_nsubexpr = prog.nsubexp;
    rex.nfa_listid = 1;
    rex.nfa_alt_listid = 2;
    rex.need_clear_subexpr = true;
    rex.nfa_has_zsubexpr = prog.reghasz == REX_SET;
    rex.need_clear_zsubexpr = rex.nfa_has_zsubexpr;

    if rex.reg_multi() {
        let Some(line) = rex.getline(0) else {
            iemsg(tr(E_NULL));
            return Ok(finish_nfa_regexec(rex, retval, col));
        };
        rex.line = line;
    }

    if let Some(start) = prog.initial_start_hint(rex.reg_ic) {
        let Some(start_col) = skip_to_start(rex, start, col) else {
            return Ok(0);
        };
        col = start_col;
        // With match_text the pattern is just that text: look for it, no need to run the NFA.
        if let (RegStart::Char(c), Some(mt)) = (start, prog.match_text.as_ref())
            && !mt.as_bytes().is_empty()
            && !rex.reg_icombine
        {
            retval = find_match_text(rex, &mut col, c, mt.as_bytes());
            if rex.reg_multi() {
                rex.rmm_matchcol = col;
            } else {
                rex.rm_matchcol = col;
            }
            return Ok(retval);
        }
    }

    // If the start column is past the maximum column: no need to try.
    if rex.reg_maxcol > 0 && col >= rex.reg_maxcol {
        return Ok(finish_nfa_regexec(rex, retval, col));
    }

    let nstate_len = prog.nstate as usize;
    let mut lastlist = nfa_st(|st| std::mem::take(&mut *st.lastlist_buf.borrow_mut()));
    if lastlist.len() < nstate_len {
        lastlist.resize(nstate_len, [0; 2]);
    }
    lastlist[..nstate_len].fill([0; 2]);

    let result = nfa_regtry(rex, prog, &mut lastlist[..nstate_len], col, tm, timed_out);
    nfa_st(|st| {
        let mut b = st.lastlist_buf.borrow_mut();
        if b.capacity() < lastlist.capacity() {
            *b = lastlist;
        }
    });
    for _ in 0..std::mem::take(&mut rex.nfa_e363) {
        emsg(tr(E_PATTERN_USES_MORE_MEMORY_THAN_MAXMEMPATTERN));
    }
    Ok(finish_nfa_regexec(rex, result?, col))
}

fn finish_nfa_regexec(rex: &mut Regexec<'_>, retval: i32, col: Colnr) -> i32 {
    if retval > 0 {
        // Make sure the end is never before the start; "\zs" and "\ze" can do that.
        if rex.reg_multi() {
            let start = rex.rmm_startpos[0];
            let end = rex.rmm_endpos[0];
            if end.lnum < start.lnum || (end.lnum == start.lnum && end.col < start.col) {
                rex.rmm_endpos[0] = start;
            }
        } else {
            if let (Some(start), Some(end)) = (rex.rm_startp[0], rex.rm_endp[0])
                && end < start
            {
                rex.rm_endp[0] = Some(start);
            }
            rex.rm_matchcol = col;
        }
    }
    retval
}
pub(super) fn nfa_regcomp(expr: &[u8], re_flags: i32) -> Option<NfaRegprog> {
    RE_STATE.with(|re_s| {
        re_s.nfa_re_flags.set(re_flags);
        nfa_regcomp_start(expr, re_flags);

        if !re2post() {
            return cleanup_nfa_regcomp(None);
        }

        let postfix = POST_VEC.with(|cell| std::mem::take(&mut *cell.borrow_mut()));
        post2nfa(&mut [], &postfix, true);

        let mut prog = NfaRegprog {
            regflags: 0,
            re_engine: 0,
            start: None,
            reganch: false,
            regstart: None,
            match_text: None,
            has_zend: false,
            has_backref: false,
            reghasz: 0,
            pattern: std::ffi::CString::default(),
            nsubexp: 0,
            nstate: 0,
            state: vec![NfaState::new(); re_s.nstate.get() as usize],
        };

        prog.start = post2nfa(&mut prog.state, &postfix, false);
        POST_VEC.with(|cell| *cell.borrow_mut() = postfix);
        if prog.start.is_none() {
            return cleanup_nfa_regcomp(None);
        }
        prog.regflags = re_s.regflags.get();
        prog.nstate = re_s.nstate.get();
        prog.has_zend = re_s.nfa_has_zend.get();
        prog.has_backref = re_s.nfa_has_backref.get();
        prog.nsubexp = re_s.regnpar.get();

        nfa_postprocess(&mut prog);

        prog.reganch = nfa_get_reganch(&prog.state, prog.start, 0);
        prog.regstart = nfa_get_regstart(&prog.state, prog.start, 0);
        prog.match_text = nfa_get_match_text(&prog.state, prog.start);
        prog.reghasz = re_s.re_has_z.get();
        prog.pattern = crate::memory::bytes_to_cstring(expr);

        cleanup_nfa_regcomp(Some(prog))
    })
}

impl NfaRegprog {
    #[inline]
    pub(super) fn start_hint(&self, reg_ic: bool) -> Option<RegStart> {
        self.regstart.and_then(|start| start.for_case(reg_ic))
    }

    #[inline]
    pub(super) fn initial_start_hint(&self, reg_ic: bool) -> Option<RegStart> {
        // Pair skipping belongs inside execution, where its fallback budget is known.
        self.start_hint(reg_ic)
            .filter(|start| matches!(start, RegStart::Char(_)))
    }

    #[inline]
    pub(crate) fn is_pure_single_line(&self) -> bool {
        (self.regflags & RF_HASNL) == 0
            && self.reghasz != REX_SET
            && !self.state[..self.nstate as usize].iter().any(|st| {
                let c = st.c;
                matches!(c, NFA_BOF | NFA_EOF | NFA_NEWL)
                    || (NFA_START_INVISIBLE..=NFA_END_PATTERN).contains(&c)
                    || (NFA_ZREF1..=NFA_ZREF9).contains(&c)
                    || (NFA_FIRST_NL..=NFA_VISUAL).contains(&c)
            })
    }

    #[inline]
    pub(crate) fn fast_literal_params(&self, default_ic: bool) -> Option<(i32, &[u8], bool)> {
        if self.reganch || (self.regflags & RF_ICOMBINE) != 0 {
            return None;
        }
        let RegStart::Char(c) = self.regstart? else {
            return None;
        };
        let mt = self.match_text.as_ref()?.as_bytes();
        if mt.is_empty() {
            return None;
        }
        let reg_ic = if (self.regflags & RF_ICASE) != 0 {
            true
        } else if (self.regflags & RF_NOICASE) != 0 {
            false
        } else {
            default_ic
        };
        Some((c, mt, reg_ic))
    }
}

/// Matches `prog`, a pure single-line program, in `line` from column `col`, as in a line of a
/// buffer, with the options in `env`; returns the columns of the match. It runs on worker
/// threads: `Err` means the match gave up, and the line has to be matched on the main thread,
/// which gives the errors and falls back to backtracking as a match there does.
pub(crate) fn nfa_match_line_slice(
    prog: &NfaRegprog,
    line: &[u8],
    mut col: Colnr,
    default_ic: bool,
    maxcol: Colnr,
    env: &MatchEnv,
) -> Result<Option<(Colnr, Colnr)>, TooExpensive> {
    if prog.reganch && col > 0 {
        return Ok(None);
    }
    let reg_ic = if (prog.regflags & RF_ICASE) != 0 {
        true
    } else if (prog.regflags & RF_NOICASE) != 0 {
        false
    } else {
        default_ic
    };
    let reg_icombine = (prog.regflags & RF_ICOMBINE) != 0;

    if let Some(start) = prog.initial_start_hint(reg_ic) {
        let start_off = (col as usize).min(line.len());
        let Some(off) = start.find(&line[start_off..], reg_ic) else {
            return Ok(None);
        };
        col += off as Colnr;
        if let (RegStart::Char(c), Some(mt)) = (start, prog.match_text.as_ref())
            && !mt.as_bytes().is_empty()
            && !reg_icombine
        {
            return Ok(
                find_match_text_in_bytes(line, &mut col, c, mt.as_bytes(), reg_ic)
                    .map(|end_col| (col, end_col)),
            );
        }
    }

    if maxcol > 0 && col >= maxcol {
        return Ok(None);
    }

    let mut rex = Regexec::new(Target::Lines, RegLine::Str(line), *env, Interrupt::Never);
    rex.reg_maxcol = maxcol;
    rex.reg_ic = reg_ic;
    rex.reg_icombine = reg_icombine;
    rex.nfa_has_zend = prog.has_zend;
    rex.nfa_has_backref = prog.has_backref;
    rex.nfa_nsubexpr = prog.nsubexp;
    rex.nfa_listid = 1;
    rex.nfa_alt_listid = 2;
    rex.need_clear_subexpr = true;
    rex.set_input(col as usize);

    NFA_STATE.with(|nfa_s| {
        let nstate_len = prog.nstate as usize;
        let mut lastlist = std::mem::take(&mut *nfa_s.lastlist_buf.borrow_mut());
        if lastlist.len() < nstate_len {
            lastlist.resize(nstate_len, [0; 2]);
        }
        lastlist[..nstate_len].fill([0; 2]);

        let mut subs = Regsubs::new();
        let mut m = Regsubs::new();
        clear_sub(&rex, &mut subs.norm);
        clear_sub(&rex, &mut m.norm);

        let result = nfa_regmatch_ctx(
            &mut rex,
            nfa_s,
            prog,
            &mut lastlist[..nstate_len],
            prog.start,
            &mut subs,
            &mut m,
            None,
        );
        {
            let mut b = nfa_s.lastlist_buf.borrow_mut();
            if b.capacity() < lastlist.capacity() {
                *b = lastlist;
            }
        }
        if rex.nfa_e363 > 0 {
            return Err(TooExpensive::MaxMemPattern);
        }
        if !result? {
            return Ok(None);
        }

        let whole = (subs.norm.in_use > 0).then_some(subs.norm.list[0]);
        let start = whole
            .filter(|w| w.start_lnum >= 0)
            .map_or(col, |w| w.start_col);
        let end = whole
            .filter(|w| w.end_lnum >= 0)
            .map_or(rex.input_col(), |w| w.end_col);
        // "\zs" and "\ze" can put the end before the start.
        Ok(Some((start, end.max(start))))
    })
}
fn cleanup_nfa_regcomp(prog: Option<NfaRegprog>) -> Option<NfaRegprog> {
    POST_VEC.with(|cell| {
        let mut pv = cell.borrow_mut();
        if pv.capacity() > NFA_POSTFIX_KEEP {
            *pv = Vec::new();
        } else {
            pv.clear();
        }
    });
    prog
}
