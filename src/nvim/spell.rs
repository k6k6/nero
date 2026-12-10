#![forbid(unsafe_code)]

//! Code for spell checking (`src/nvim/spell.c`).
use std::ffi::CStr;

use crate::api::private::helpers::boolean_obj;
use crate::autocmd::{EVENT_SPELLFILEMISSING, apply_autocmds};
use crate::buffer::{Bufref, FileBuf, buf_is_empty, bufref_valid, set_bufref};
use crate::change::{TAB, inserted_bytes};
use crate::charset::{
    NUL, ascii_isdigit, ascii_iswhite, getwhitecols, skipbin_slice, skipdigits_slice,
    skiphex_slice, vim_is_fname_char,
};
use crate::cursor::{Colnr, CursorPos, Linenr, check_cursor, get_cursor_line_slice};
use crate::decoration::{decor_redraw_col, decor_redraw_line, decor_redraw_reset};
use crate::decoration_provider::decor_providers_invoke_spell;
use crate::drawscreen::{UPD_NOT_VALID, redraw_later};
use crate::errors::*;
use crate::ex_cmds::do_sub_msg;
use crate::ex_docmd::{Exarg, do_cmdline_cmd};
use crate::ex_getln::Hlf;
use crate::extmark::{K_FALSE, K_NONE, K_TRUE, TriState};
use crate::globals::*;
use crate::insexpand::{ins_compl_add_infercase, ins_compl_check_keys, ins_compl_interrupted};
use crate::log::logmsg;
use crate::mbyte::{
    CaseMap, mb_charlen, mb_cptr2char_adv, mb_get_class, mb_islower, mb_isupper, mb_stricmp,
    mb_strnicmp, mb_toupper, utf_char2bytes, utf_class, utf_fold, utf_ptr2char, utfc_ptr2len,
    utfc_slice2len,
};
use crate::memline::{
    ml_append, ml_close, ml_delete, ml_get_buf, ml_get_buf_len, ml_open, ml_open_file, ml_replace,
};
use crate::message::{
    emsg, give_warning, msg_end, msg_ext_set_kind, msg_putchar, msg_puts, msg_start, semsg, smsg,
};
use crate::option::{
    K_OPT_SPELL, K_OPT_SPELLLANG, OPT_LOCAL, copy_option_part, get_option_value, optval_free,
    set_option_value_give_err, shortmess, valid_name,
};
use crate::option_vars::*;
use crate::os::fs::{MAXPATHL, os_remove};
use crate::os::input::{fast_breakcheck, line_breakcheck};
#[cfg(windows)]
use crate::path::path_to_slash;
use crate::path::{PathCmp, path_equal, path_tail};
use crate::regexp::{MAXCOL, RE_MAGIC, Regmatch, Regprog, vim_regexec, vim_regexec_prog};
use crate::runtime::{DIP_ALL, RuntimeCallback, do_in_runtimepath};
use crate::search::{BACKWARD, Direction, FORWARD, K_SHM_SEARCH, do_search};
use crate::spellfile::{MAXREGIONS, spell_load_file};
use crate::spellsuggest::{Idx, Langp, Slang, SlangId, Spelltab, spell_suggest_list};
use crate::strings::{concat_str, format_to_buf, gettext};
use crate::syntax::{syn_get_id, syntax_present};
use crate::undo::{ChangeRefused, Prepared, u_prepare_change, u_save_cursor};
use crate::window::{WinInfoInfo, win_valid_any_tab};
pub type Smt = i32;
use crate::cmdexpand::MB_MAXBYTES;
use crate::drawline::{HLF_COUNT, K_OPT_SPO_FLAG_NOPLAINBUFFER, SMT_ALL};
use crate::eval::funcs::{HLF_SPB, HLF_SPC, HLF_SPL, HLF_SPR, SEARCH_KEEP};
use crate::normal::{SMT_BAD, SMT_RARE};
pub(crate) const MAXWLEN: usize = 254;
const REGION_ALL: i32 = 0xff;
const MAXWORDCOUNT: u16 = 0xffff;
const SY_MAXLEN: usize = 30;
pub(crate) const SP_FORMERROR: i32 = -2;
pub(crate) const WF_REGION: i32 = 0x01;
pub(crate) const WF_ONECAP: i32 = 0x02;
pub(crate) const WF_ALLCAP: i32 = 0x04;
pub(crate) const WF_RARE: i32 = 0x08;
pub(crate) const WF_BANNED: i32 = 0x10;
pub(crate) const WF_FIXCAP: i32 = 0x40;
pub(crate) const WF_KEEPCAP: i32 = 0x80;
pub(crate) const WF_CAPMASK: i32 = WF_ONECAP | WF_ALLCAP | WF_KEEPCAP | WF_FIXCAP;
pub(crate) const WF_HAS_AFF: i32 = 0x0100;
pub(crate) const WF_NEEDCOMP: i32 = 0x0200;
pub(crate) const WF_COMPROOT: i32 = 0x0800;
pub(crate) const WF_NOCOMPBEF: i32 = 0x1000;
pub(crate) const WF_NOCOMPAFT: i32 = 0x2000;
pub(crate) const WFP_RARE: i32 = 0x01;
pub(crate) const WFP_NC: i32 = 0x02;
pub(crate) const WF_RAREPFX: i32 = WFP_RARE << 24;
const WF_PFX_NC: i32 = WFP_NC << 24;
#[repr(i32)]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
enum SpellResult {
    Banned = -1,
    #[default]
    Rare = 0,
    Ok = 1,
    Local = 2,
    Bad = 3,
}
const FIND_FOLDWORD: i32 = 0;
const FIND_KEEPWORD: i32 = 1;
const FIND_PREFIX: i32 = 2;
const FIND_COMPOUND: i32 = 3;
const FIND_KEEPCOMPOUND: i32 = 4;
const CHAR_OTHER: i32 = 0;
const CHAR_UPPER: i32 = 1;
const CHAR_DIGIT: i32 = 2;
const K_OPT_SPO_FLAG_CAMEL: u32 = 0x01;
const DUMPFLAG_KEEPCASE: i32 = 1;
const DUMPFLAG_COUNT: i32 = 2;
const DUMPFLAG_ICASE: i32 = 4;
const DUMPFLAG_ONECAP: i32 = 8;
const DUMPFLAG_ALLCAP: i32 = 16;
struct Matchinf<'a> {
    mi_lp: Langp,
    mi_word: &'a std::ffi::CStr,
    mi_end: usize,
    mi_fend: usize,
    mi_cend: Option<usize>,
    mi_fword: [u8; MAXWLEN + 1],
    mi_fwordlen: i32,
    mi_prefarridx: i32,
    mi_prefcnt: i32,
    mi_prefixlen: i32,
    mi_cprefixlen: i32,
    mi_compoff: i32,
    mi_compflags: [u8; MAXWLEN],
    mi_complen: i32,
    mi_compextra: i32,
    mi_result: SpellResult,
    mi_capflags: i32,
    mi_win: crate::globals::WinPtr,
    mi_result2: SpellResult,
    mi_end2: usize,
}

impl Matchinf<'_> {
    const fn new() -> Self {
        Self {
            mi_lp: Langp::new(),
            mi_word: c"",
            mi_end: 0,
            mi_fend: 0,
            mi_cend: None,
            mi_fword: [0; MAXWLEN + 1],
            mi_fwordlen: 0,
            mi_prefarridx: 0,
            mi_prefcnt: 0,
            mi_prefixlen: 0,
            mi_cprefixlen: 0,
            mi_compoff: 0,
            mi_compflags: [0; MAXWLEN],
            mi_complen: 0,
            mi_compextra: 0,
            mi_result: SpellResult::Rare,
            mi_capflags: 0,
            mi_win: crate::globals::WinPtr::NULL,
            mi_result2: SpellResult::Rare,
            mi_end2: 0,
        }
    }

    #[inline]
    fn win(&self) -> crate::globals::WinPtr {
        assert!(!self.mi_win.is_null());
        self.mi_win.clone()
    }
}

impl Default for Matchinf<'_> {
    fn default() -> Self {
        Self::new()
    }
}
pub struct Spelload {
    sl_lang: [u8; MAXWLEN + 1],
    sl_loaded: bool,
    sl_nobreak: i32,
}
#[derive(Clone, Copy)]
pub struct SylItem {
    sy_chars: [u8; SY_MAXLEN],
    sy_len: i32,
}
pub const E_FORMAT: &std::ffi::CStr = c"E759: Format error in spell file";

pub(crate) struct SpellPrivateState {
    pub(crate) spelltab: std::cell::Cell<Spelltab>,
    pub(crate) did_set_spelltab: std::cell::Cell<bool>,
    parse_spelllang_recursive: std::cell::Cell<bool>,
    spell_expand_need_cap: std::cell::Cell<bool>,
}

impl SpellPrivateState {
    const fn new() -> Self {
        Self {
            spelltab: std::cell::Cell::new(Spelltab {
                st_isw: [false; 256],
                st_isu: [false; 256],
                st_fold: [0; 256],
                st_upper: [0; 256],
            }),
            did_set_spelltab: std::cell::Cell::new(false),
            parse_spelllang_recursive: std::cell::Cell::new(false),
            spell_expand_need_cap: std::cell::Cell::new(false),
        }
    }
}

pub(crate) struct SpellExtState {
    pub(crate) first_lang: std::cell::RefCell<Vec<Option<std::rc::Rc<Slang>>>>,
    pub(crate) int_wordlist: std::cell::RefCell<Option<std::ffi::CString>>,
    pub(crate) repl_from: std::cell::RefCell<Option<std::ffi::CString>>,
    pub(crate) repl_to: std::cell::RefCell<Option<std::ffi::CString>>,
}

impl SpellExtState {
    const fn new() -> Self {
        Self {
            first_lang: std::cell::RefCell::new(Vec::new()),
            int_wordlist: std::cell::RefCell::new(None),
            repl_from: std::cell::RefCell::new(None),
            repl_to: std::cell::RefCell::new(None),
        }
    }
}

thread_local! {
    static SPELL_PRIV_STATE: SpellPrivateState = const { SpellPrivateState::new() };
    static SPELL_EXT_STATE: SpellExtState = const { SpellExtState::new() };
}

#[inline]
pub(crate) fn with_spell_priv<R>(f: impl FnOnce(&SpellPrivateState) -> R) -> R {
    crate::parallel::debug_assert_editor_thread();
    SPELL_PRIV_STATE.with(f)
}

#[inline]
pub(crate) fn with_spell_ext<R>(f: impl FnOnce(&SpellExtState) -> R) -> R {
    crate::parallel::debug_assert_editor_thread();
    SPELL_EXT_STATE.with(f)
}

/// How spelling changes the case of a character: with the spell files' tables below 128 and
/// with 'casemap' above. A value captured on the main thread changes case on a worker thread as
/// the main thread does.
pub(crate) struct SpellCase {
    tab: Spelltab,
    casemap: CaseMap,
}

impl SpellCase {
    /// The current spell tables and 'casemap'.
    pub(crate) fn current() -> Self {
        Self {
            tab: with_spell_priv(|s| s.spelltab.get()),
            casemap: CaseMap::current(),
        }
    }

    pub(crate) fn is_upper(&self, c: i32) -> bool {
        if c >= 128 {
            self.casemap.is_upper(c)
        } else if c >= 0 {
            self.tab.st_isu[c as usize]
        } else {
            false
        }
    }

    pub(crate) fn to_fold(&self, c: i32) -> i32 {
        if c >= 128 {
            utf_fold(c)
        } else if c >= 0 {
            i32::from(self.tab.st_fold[c as usize])
        } else {
            c
        }
    }

    pub(crate) fn to_upper(&self, c: i32) -> i32 {
        if c >= 128 {
            self.casemap.to_upper(c)
        } else if c >= 0 {
            i32::from(self.tab.st_upper[c as usize])
        } else {
            c
        }
    }

    /// Copies `word` to `wcopy` with its first character upper-cased or case-folded.
    pub(crate) fn onecap_copy(&self, word: &[u8], wcopy: &mut [u8], upper: bool) {
        let mut rem = crate::memory::bytes_until_nul(word);
        let mut c = mb_cptr2char_adv(&mut rem);
        c = if upper {
            self.to_upper(c)
        } else {
            self.to_fold(c)
        };
        let l = utf_char2bytes(c, wcopy) as usize;
        let cap = wcopy.len().min(MAXWLEN);
        crate::memory::copy_bytes_to_c_buf(&mut wcopy[l..cap], rem);
    }

    /// Copies `word` to `out` in upper case.
    pub(crate) fn allcap_copy(&self, word: &[u8], out: &mut [u8]) {
        let max_len = out.len().min(MAXWLEN);
        let mut pos: usize = 0;
        let mut rem = crate::memory::bytes_until_nul(word);
        while !rem.is_empty() {
            let mut c = mb_cptr2char_adv(&mut rem);
            if c == 0xdf {
                c = b'S' as i32;
                if pos >= max_len - 1 {
                    break;
                }
                out[pos] = c as u8;
                pos += 1;
            } else {
                c = self.to_upper(c);
            }
            if pos + MB_MAXBYTES > max_len {
                break;
            }
            pos += utf_char2bytes(c, &mut out[pos..]) as usize;
        }
        out[pos] = 0;
    }

    /// Copies case-folded `fword` to `cword` in the case `flags` gives.
    pub(crate) fn make_case_word(&self, fword: &[u8], cword: &mut [u8], flags: i32) {
        if (flags & WF_ALLCAP) != 0 {
            self.allcap_copy(fword, cword);
        } else if (flags & WF_ONECAP) != 0 {
            self.onecap_copy(fword, cword, true);
        } else {
            crate::memory::copy_bytes_to_c_buf(cword, fword);
        }
    }
}

#[inline]
pub fn spell_isupper(c: i32) -> bool {
    SpellCase::current().is_upper(c)
}
#[inline]
pub fn spell_toupper(c: i32) -> i32 {
    SpellCase::current().to_upper(c)
}
/// Main spell-checking function.
pub fn spell_check(
    wp: &WinInfoInfo,
    ptr_cstr: &std::ffi::CStr,
    attrp: &mut Hlf,
    mut capcol: Option<&mut i32>,
    docount: bool,
) -> usize {
    let ptr_bytes = ptr_cstr.to_bytes();
    if ptr_bytes.first().copied().unwrap_or(0) <= b' ' {
        return 1;
    }
    let w_s = wp.w_s_ptr();
    if w_s.b_langp.borrow().is_empty() {
        return 1;
    }
    let mut nrlen: usize = 0;
    let mut wrongcaplen: usize = 0;
    let mut count_word = docount;
    let use_camel_case = (w_s.b_p_spo_flags.get() & K_OPT_SPO_FLAG_CAMEL) != 0;
    let mut is_camel_case = false;
    let mut mi = Matchinf::new();
    if ptr_bytes.first().is_some_and(u8::is_ascii_digit) {
        let rem = if ptr_bytes[0] == b'0' && matches!(ptr_bytes.get(1), Some(b'b' | b'B')) {
            skipbin_slice(&ptr_bytes[2..])
        } else if ptr_bytes[0] == b'0' && matches!(ptr_bytes.get(1), Some(b'x' | b'X')) {
            skiphex_slice(&ptr_bytes[2..])
        } else {
            skipdigits_slice(ptr_bytes)
        };
        nrlen = ptr_bytes.len() - rem.len();
        mi.mi_end = nrlen;
    }
    mi.mi_word = ptr_cstr;
    mi.mi_fend = 0;
    if spell_iswordp(ptr_bytes, wp) {
        if use_camel_case {
            mi.mi_fend = advance_camelcase_word(ptr_bytes, wp, &mut is_camel_case);
        } else {
            loop {
                mi.mi_fend += crate::mbyte::utfc_ptr2len(&ptr_bytes[mi.mi_fend..]) as usize;
                if mi.mi_fend >= ptr_bytes.len() || !spell_iswordp(&ptr_bytes[mi.mi_fend..], wp) {
                    break;
                }
            }
        }
        if capcol.is_some()
            && *capcol.as_deref_mut().unwrap() == 0
            && w_s.b_cap_prog.borrow().is_some()
        {
            let c = utf_ptr2char(ptr_bytes);
            if !spell_isupper(c) {
                wrongcaplen = mi.mi_fend;
            }
        }
    }
    if let Some(ref mut p) = capcol {
        **p = -1;
    }
    mi.mi_end = mi.mi_fend;
    mi.mi_capflags = 0;
    mi.mi_cend = None;
    mi.mi_win = crate::globals::WinPtr::from(wp);
    if mi.mi_fend < ptr_bytes.len() {
        mi.mi_fend += crate::mbyte::utfc_ptr2len(&ptr_bytes[mi.mi_fend..]) as usize;
    }
    let fold_len = mi.mi_fend;
    spell_casefold(wp, &ptr_bytes[..fold_len], &mut mi.mi_fword);
    mi.mi_fwordlen = crate::memory::bytes_as_cstr(&mi.mi_fword).to_bytes().len() as i32;
    if is_camel_case && mi.mi_fwordlen > 0 {
        mi.mi_fword[mi.mi_fwordlen as usize - 1] = b' ';
    }
    mi.mi_result = SpellResult::Bad;
    mi.mi_result2 = SpellResult::Bad;
    for lpi in 0..w_s.b_langp.borrow().len() {
        mi.mi_lp = w_s.b_langp.borrow()[lpi];
        if mi.mi_lp.slang().sl_fidxs.is_empty() {
            continue;
        }
        find_word(&mut mi, FIND_FOLDWORD);
        find_word(&mut mi, FIND_KEEPWORD);
        find_prefix(&mut mi, FIND_FOLDWORD);
        if mi.mi_lp.slang().sl_nobreak.get()
            && mi.mi_result == SpellResult::Bad
            && mi.mi_result2 != SpellResult::Bad
        {
            mi.mi_result = mi.mi_result2;
            mi.mi_end = mi.mi_end2;
        }
        if count_word && mi.mi_result == SpellResult::Ok {
            count_common_word(&mi.mi_lp.slang(), ptr_bytes, mi.mi_end as i32, 1);
            count_word = false;
        }
    }
    if mi.mi_result != SpellResult::Ok {
        if nrlen > 0 {
            if mi.mi_result == SpellResult::Bad || mi.mi_result == SpellResult::Banned {
                return nrlen;
            }
        } else if !spell_iswordp_nmw(ptr_bytes, wp) {
            if let Some(capcol) = capcol
                && w_s.b_cap_prog.borrow().is_some()
            {
                let mut regmatch = Regmatch::new();
                regmatch.borrow_prog(w_s.b_cap_prog.borrow().as_deref());
                regmatch.rm_ic = false;
                let r = vim_regexec(&mut regmatch, ptr_bytes, 0);
                if r {
                    *capcol = regmatch.match_end() as i32;
                }
            }
            return utfc_ptr2len(ptr_bytes) as usize;
        } else if mi.mi_end == 0 {
            mi.mi_end += crate::mbyte::utfc_ptr2len(&ptr_bytes[mi.mi_end..]) as usize;
        } else if mi.mi_result == SpellResult::Bad
            && w_s.b_langp.borrow()[0].slang().sl_nobreak.get()
        {
            let save_result = mi.mi_result;
            mi.mi_lp = w_s.b_langp.borrow()[0];
            if !mi.mi_lp.slang().sl_fidxs.is_empty() {
                let mut p_off = 0usize;
                let mut fp_off = 0usize;
                loop {
                    p_off += crate::mbyte::utfc_ptr2len(&ptr_bytes[p_off..]) as usize;
                    fp_off += crate::mbyte::utfc_ptr2len(&mi.mi_fword[fp_off..]) as usize;
                    if p_off >= mi.mi_end {
                        break;
                    }
                    mi.mi_compoff = fp_off as i32;
                    find_word(&mut mi, FIND_COMPOUND);
                    if mi.mi_result != SpellResult::Bad {
                        mi.mi_end = p_off;
                        break;
                    }
                }
                mi.mi_result = save_result;
            }
        }
        if mi.mi_result == SpellResult::Bad || mi.mi_result == SpellResult::Banned {
            *attrp = HLF_SPB;
        } else if mi.mi_result == SpellResult::Rare {
            *attrp = HLF_SPR;
        } else {
            *attrp = HLF_SPL;
        }
    }
    if wrongcaplen > 0 && (mi.mi_result == SpellResult::Ok || mi.mi_result == SpellResult::Rare) {
        *attrp = HLF_SPC;
        return wrongcaplen;
    }
    mi.mi_end
}
fn get_char_type(case: &SpellCase, c: i32) -> i32 {
    if ascii_isdigit(c) {
        return CHAR_DIGIT;
    }
    if case.is_upper(c) {
        return CHAR_UPPER;
    }
    CHAR_OTHER
}
fn advance_camelcase_word(str_bytes: &[u8], wp: &WinInfoInfo, is_camel_case: &mut bool) -> usize {
    let bytes = crate::memory::bytes_until_nul(str_bytes);
    *is_camel_case = false;
    if bytes.is_empty() {
        return 0;
    }
    let case = SpellCase::current();
    let mut end = 0;
    let mut c = crate::mbyte::utf_slice2char(&bytes[end..]);
    end += utfc_slice2len(&bytes[end..]).max(1).min(bytes.len() - end);
    let mut last_last_type: i32 = -1;
    let mut last_type = get_char_type(&case, c);
    while end < bytes.len() && spell_iswordp(&bytes[end..], wp) {
        c = crate::mbyte::utf_slice2char(&bytes[end..]);
        let this_type = get_char_type(&case, c);
        if last_last_type == CHAR_UPPER && last_type == CHAR_UPPER && this_type == CHAR_OTHER {
            *is_camel_case = true;
            crate::mbyte::mb_idx_back(bytes, &mut end);
            break;
        } else if (this_type == CHAR_UPPER && last_type == CHAR_OTHER)
            || (this_type != last_type && (this_type == CHAR_DIGIT || last_type == CHAR_DIGIT))
        {
            *is_camel_case = true;
            break;
        }
        last_last_type = last_type;
        last_type = this_type;
        end += utfc_slice2len(&bytes[end..]).max(1).min(bytes.len() - end);
    }
    end
}
fn find_word(mip: &mut Matchinf<'_>, mode: i32) {
    fn get_ptr_b<'a>(mip: &'a Matchinf<'a>, ptr_is_mi_word: bool) -> &'a [u8] {
        if ptr_is_mi_word {
            mip.mi_word.to_bytes()
        } else {
            crate::memory::bytes_until_nul(&mip.mi_fword)
        }
    }
    let mut wlen: i32 = 0;
    let mut flen: i32;
    let ptr_is_mi_word = mode == FIND_KEEPWORD || mode == FIND_KEEPCOMPOUND;
    let slang = mip.mi_lp.slang();
    let byts: &[u8];
    let idxs: &[Idx];
    if ptr_is_mi_word {
        if slang.sl_kbyts.is_empty() {
            return;
        }
        flen = 9999;
        byts = &slang.sl_kbyts;
        idxs = &slang.sl_kidxs;
        if mode == FIND_KEEPCOMPOUND {
            wlen += mip.mi_compoff;
        }
    } else {
        if slang.sl_fbyts.is_empty() {
            return;
        }
        flen = mip.mi_fwordlen;
        byts = &slang.sl_fbyts;
        idxs = &slang.sl_fidxs;
        if mode == FIND_PREFIX {
            wlen = mip.mi_prefixlen;
            flen -= mip.mi_prefixlen;
        } else if mode == FIND_COMPOUND {
            wlen = mip.mi_compoff;
            flen -= mip.mi_compoff;
        }
    }
    let mut arridx: Idx = 0;
    let mut endlen: [i32; MAXWLEN] = [0; MAXWLEN];
    let mut endidx: [Idx; MAXWLEN] = [0; MAXWLEN];
    let mut endidxcnt: usize = 0;
    loop {
        if flen <= 0 && mip.mi_fend < mip.mi_word.to_bytes().len() {
            flen = fold_more(mip);
        }
        let mut len = i32::from(byts[arridx as usize]);
        arridx += 1;
        if byts[arridx as usize] == 0 {
            if endidxcnt == MAXWLEN {
                emsg(gettext(E_FORMAT));
                return;
            }
            endlen[endidxcnt] = wlen;
            endidx[endidxcnt] = arridx;
            endidxcnt += 1;
            arridx += 1;
            len -= 1;
            while len > 0 && byts[arridx as usize] == 0 {
                arridx += 1;
                len -= 1;
            }
            if len == 0 {
                break;
            }
        }
        let cur_b = get_ptr_b(mip, ptr_is_mi_word)
            .get(wlen as usize)
            .copied()
            .unwrap_or(0);
        if cur_b == 0 {
            break;
        }
        let mut c = i32::from(cur_b);
        if c == i32::from(TAB) {
            c = b' ' as i32;
        }
        let mut lo = arridx;
        let mut hi = arridx + len - 1;
        while lo < hi {
            let m = (lo + hi) / 2;
            if i32::from(byts[m as usize]) > c {
                hi = m - 1;
            } else if i32::from(byts[m as usize]) < c {
                lo = m + 1;
            } else {
                lo = m;
                hi = m;
                break;
            }
        }
        if hi < lo || i32::from(byts[lo as usize]) != c {
            break;
        }
        arridx = idxs[lo as usize];
        wlen += 1;
        flen -= 1;
        if c == b' ' as i32 {
            loop {
                if flen <= 0 && mip.mi_fend < mip.mi_word.to_bytes().len() {
                    flen = fold_more(mip);
                }
                let ch = get_ptr_b(mip, ptr_is_mi_word)
                    .get(wlen as usize)
                    .copied()
                    .unwrap_or(0);
                if ch != b' ' && ch != TAB {
                    break;
                }
                wlen += 1;
                flen -= 1;
            }
        }
    }
    while endidxcnt > 0 {
        endidxcnt -= 1;
        arridx = endidx[endidxcnt];
        wlen = endlen[endidxcnt];
        if crate::mbyte::utf_head_off_slice(get_ptr_b(mip, ptr_is_mi_word), wlen as usize) > 0 {
            continue;
        }
        let word_ends = if spell_iswordp(
            get_ptr_b(mip, ptr_is_mi_word)
                .get(wlen as usize..)
                .unwrap_or(&[]),
            &mip.win(),
        ) {
            if slang.sl_compprog.is_none() && !slang.sl_nobreak.get() {
                continue;
            }
            false
        } else {
            true
        };
        let mut prefix_found = false;
        if mode != FIND_KEEPWORD {
            let mut p_off = 0usize;
            let ptr_b = get_ptr_b(mip, ptr_is_mi_word);
            let p_b = mip.mi_word.to_bytes();
            if ptr_b[..(wlen as usize).min(ptr_b.len())] != p_b[..(wlen as usize).min(p_b.len())] {
                let mut s_off = 0usize;
                let s_end = wlen as usize;
                while s_off < s_end {
                    p_off += crate::mbyte::utfc_ptr2len(&p_b[p_off..]) as usize;
                    s_off += crate::mbyte::utfc_ptr2len(&ptr_b[s_off..]) as usize;
                }
                wlen = p_off as i32;
            }
        }
        let mut len = i32::from(byts[(arridx - 1) as usize]);
        while len > 0 && byts[arridx as usize] == 0 {
            let mut flags = idxs[arridx as usize] as u32;
            len -= 1;
            arridx += 1;
            if mode == FIND_FOLDWORD {
                if mip.mi_cend != Some(wlen as usize) {
                    mip.mi_cend = Some(wlen as usize);
                    mip.mi_capflags = captype(&mip.mi_word.to_bytes()[..wlen as usize]);
                }
                if mip.mi_capflags == WF_KEEPCAP || !spell_valid_case(mip.mi_capflags, flags as i32)
                {
                    continue;
                }
            } else if mode == FIND_PREFIX && !prefix_found {
                let c = valid_word_prefix(
                    mip.mi_prefcnt,
                    mip.mi_prefarridx,
                    flags as i32,
                    &mip.mi_word[mip.mi_cprefixlen as usize..],
                    &slang,
                    false,
                );
                if c == 0 {
                    continue;
                }
                if (c & WF_RAREPFX) != 0 {
                    flags |= WF_RARE as u32;
                }
                prefix_found = true;
            }
            if slang.sl_nobreak.get() {
                if (mode == FIND_COMPOUND || mode == FIND_KEEPCOMPOUND)
                    && (flags & WF_BANNED as u32) == 0
                {
                    mip.mi_result = SpellResult::Ok;
                    break;
                }
            } else if mode == FIND_COMPOUND || mode == FIND_KEEPCOMPOUND || !word_ends {
                if (flags >> 24) == 0 || wlen - mip.mi_compoff < slang.sl_compminlen {
                    continue;
                }
                if slang.sl_compminlen > 0 {
                    let word_b = &mip.mi_word.to_bytes()[mip.mi_compoff as usize..];
                    let max_n = (wlen - mip.mi_compoff).max(0) as usize;
                    if mb_charlen(&word_b[..max_n.min(word_b.len())]) < slang.sl_compminlen {
                        continue;
                    }
                }
                if !word_ends
                    && mip.mi_complen + mip.mi_compextra + 2 > slang.sl_compmax
                    && slang.sl_compsylmax == MAXWLEN as i32
                {
                    continue;
                }
                if mip.mi_complen > 0 && (flags & WF_NOCOMPBEF as u32) != 0 {
                    continue;
                }
                if !word_ends && (flags & WF_NOCOMPAFT as u32) != 0 {
                    continue;
                }
                let flags_cstr = if mip.mi_complen == 0 {
                    &slang.sl_compstartflags
                } else {
                    &slang.sl_compallflags
                };
                if !byte_in_str(flags_cstr.as_deref(), (flags >> 24) as i32) {
                    continue;
                }
                if match_checkcompoundpattern(
                    get_ptr_b(mip, ptr_is_mi_word),
                    wlen,
                    &slang.sl_comppat,
                ) {
                    continue;
                }
                if mode == FIND_COMPOUND {
                    let mut p_off: usize;
                    let compoff = mip.mi_compoff as usize;
                    let ptr_b = get_ptr_b(mip, ptr_is_mi_word);
                    let word_b = mip.mi_word.to_bytes();
                    if ptr_b[..compoff.min(ptr_b.len())] != word_b[..compoff.min(word_b.len())] {
                        p_off = 0;
                        let mut s_off = 0usize;
                        while s_off < compoff {
                            p_off += crate::mbyte::utfc_ptr2len(&word_b[p_off..]) as usize;
                            s_off += crate::mbyte::utfc_ptr2len(&ptr_b[s_off..]) as usize;
                        }
                    } else {
                        p_off = compoff;
                    }
                    let word_end = wlen as usize;
                    let cap_len = word_end.saturating_sub(p_off);
                    let capflags = captype(&word_b[p_off..p_off + cap_len]);
                    if capflags == WF_KEEPCAP
                        || (capflags == WF_ALLCAP && (flags & WF_FIXCAP as u32) != 0)
                    {
                        continue;
                    }
                    if capflags != WF_ALLCAP {
                        p_off -= 1 + crate::mbyte::utf_head_off_slice(word_b, p_off - 1) as usize;
                        if if spell_iswordp_nmw(&word_b[p_off..], &mip.win()) {
                            capflags == WF_ONECAP
                        } else {
                            (flags & WF_ONECAP as u32) != 0 && capflags != WF_ONECAP
                        } {
                            continue;
                        }
                    }
                }
                mip.mi_compflags[mip.mi_complen as usize] = (flags >> 24) as u8;
                mip.mi_compflags[mip.mi_complen as usize + 1] = 0;
                if word_ends {
                    let mut fword: [u8; MAXWLEN] = [0; MAXWLEN];
                    if slang.sl_compsylmax < MAXWLEN as i32 {
                        if ptr_is_mi_word {
                            spell_casefold(
                                &mip.win(),
                                &mip.mi_word.to_bytes()[..wlen as usize],
                                &mut fword,
                            );
                        } else {
                            let elen = endlen[endidxcnt] as usize;
                            fword[..elen].copy_from_slice(&mip.mi_fword[..elen]);
                            fword[elen] = 0;
                        }
                    }
                    if !can_compound(&slang, &fword, &mip.mi_compflags) {
                        continue;
                    }
                } else if slang.sl_comprules.is_some()
                    && !match_compoundrule(&slang, &mip.mi_compflags)
                {
                    continue;
                }
            } else if (flags & WF_NEEDCOMP as u32) != 0 {
                continue;
            }
            let mut nobreak_result = SpellResult::Ok;
            if !word_ends {
                let save_result = mip.mi_result;
                let save_end = mip.mi_end;
                let save_lp = mip.mi_lp;
                if slang.sl_nobreak.get() {
                    mip.mi_result = SpellResult::Bad;
                }
                mip.mi_compoff = endlen[endidxcnt];
                if mode == FIND_KEEPWORD {
                    let ptr_b = get_ptr_b(mip, ptr_is_mi_word);
                    let p_b = crate::memory::bytes_until_nul(&mip.mi_fword);
                    if ptr_b[..(wlen as usize).min(ptr_b.len())]
                        != p_b[..(wlen as usize).min(p_b.len())]
                    {
                        let mut s_off = 0usize;
                        let mut p_off = 0usize;
                        while s_off < wlen as usize {
                            p_off += crate::mbyte::utfc_ptr2len(p_b.get(p_off..).unwrap_or(&[]))
                                as usize;
                            s_off += crate::mbyte::utfc_ptr2len(ptr_b.get(s_off..).unwrap_or(&[]))
                                as usize;
                        }
                        mip.mi_compoff = p_off as i32;
                    }
                }
                mip.mi_complen += 1;
                if (flags & WF_COMPROOT as u32) != 0 {
                    mip.mi_compextra += 1;
                }
                let w_s = mip.win().w_s_ptr();
                for lpi in 0..w_s.b_langp.borrow().len() {
                    if slang.sl_nobreak.get() {
                        mip.mi_lp = w_s.b_langp.borrow()[lpi];
                        if mip.mi_lp.slang().sl_fidxs.is_empty()
                            || !mip.mi_lp.slang().sl_nobreak.get()
                        {
                            continue;
                        }
                    }
                    find_word(mip, FIND_COMPOUND);
                    if !slang.sl_nobreak.get() || mip.mi_result == SpellResult::Bad {
                        mip.mi_compoff = wlen;
                        find_word(mip, FIND_KEEPCOMPOUND);
                    }
                    if !slang.sl_nobreak.get() {
                        break;
                    }
                }
                mip.mi_complen -= 1;
                if (flags & WF_COMPROOT as u32) != 0 {
                    mip.mi_compextra -= 1;
                }
                mip.mi_lp = save_lp;
                if slang.sl_nobreak.get() {
                    nobreak_result = mip.mi_result;
                    mip.mi_result = save_result;
                    mip.mi_end = save_end;
                } else {
                    if mip.mi_result == SpellResult::Ok {
                        break;
                    }
                    continue;
                }
            }
            let res = if (flags & WF_BANNED as u32) != 0 {
                SpellResult::Banned
            } else if (flags & WF_REGION as u32) != 0 {
                if ((mip.mi_lp.lp_region as u32) & (flags >> 16)) != 0 {
                    SpellResult::Ok
                } else {
                    SpellResult::Local
                }
            } else if (flags & WF_RARE as u32) != 0 {
                SpellResult::Rare
            } else {
                SpellResult::Ok
            };
            let new_end = wlen as usize;
            if nobreak_result == SpellResult::Bad {
                if mip.mi_result2 > res {
                    mip.mi_result2 = res;
                    mip.mi_end2 = new_end;
                } else if mip.mi_result2 == res && mip.mi_end2 < new_end {
                    mip.mi_end2 = new_end;
                }
            } else if mip.mi_result > res {
                mip.mi_result = res;
                mip.mi_end = new_end;
            } else if mip.mi_result == res && mip.mi_end < new_end {
                mip.mi_end = new_end;
            }
            if mip.mi_result == SpellResult::Ok {
                break;
            }
        }
        if mip.mi_result == SpellResult::Ok {
            break;
        }
    }
}
pub fn match_checkcompoundpattern(ptr: &[u8], wlen: i32, gap: &[std::ffi::CString]) -> bool {
    let mut i: usize = 0;
    let ptr_b = crate::memory::bytes_until_nul(ptr);
    while i + 1 < gap.len() {
        let p2_b = gap[i + 1].as_bytes();
        if ptr_b
            .get(wlen as usize..)
            .is_some_and(|s| s.starts_with(p2_b))
        {
            let p1_b = gap[i].as_bytes();
            let len = p1_b.len() as i32;
            if len <= wlen
                && ptr_b
                    .get((wlen - len) as usize..)
                    .is_some_and(|s| s.starts_with(p1_b))
            {
                return true;
            }
        }
        i += 2;
    }
    false
}
pub fn can_compound(slang: &Slang, word: &[u8], flags: &[u8]) -> bool {
    let mut uflags: [u8; MAXWLEN * 2] = [0; MAXWLEN * 2];
    if slang.sl_compprog.is_none() {
        return false;
    }
    let flags_bytes = crate::memory::bytes_until_nul(flags);
    let mut p_idx = 0usize;
    for &b in flags_bytes {
        p_idx += utf_char2bytes(i32::from(b), &mut uflags[p_idx..p_idx + 6]) as usize;
    }
    if !vim_regexec_prog(slang.sl_compprog.as_deref(), false, &uflags[..p_idx], 0) {
        return false;
    }
    if slang.sl_compsylmax < MAXWLEN as i32 && count_syllables(slang, word) > slang.sl_compsylmax {
        return (flags_bytes.len() as i32) < slang.sl_compmax;
    }
    true
}
pub fn match_compoundrule(slang: &Slang, compflags: &[u8]) -> bool {
    let Some(ref rules) = slang.sl_comprules else {
        return false;
    };
    let comp_slice = crate::memory::bytes_until_nul(compflags);
    for rule in rules.to_bytes().split(|&b| b == b'/') {
        if rule.is_empty() && !comp_slice.is_empty() {
            continue;
        }
        let mut p = rule;
        let mut matched_all = true;
        for &c in comp_slice {
            let Some((&b0, rest)) = p.split_first() else {
                matched_all = false;
                break;
            };
            if b0 == b'[' {
                let end_br = rest.iter().position(|&b| b == b']').unwrap_or(rest.len());
                if !rest[..end_br].contains(&c) {
                    matched_all = false;
                    break;
                }
                p = &rest[(end_br + 1).min(rest.len())..];
            } else if b0 != c {
                matched_all = false;
                break;
            } else {
                p = rest;
            }
        }
        if matched_all {
            return true;
        }
    }
    false
}
pub fn valid_word_prefix(
    totprefcnt: i32,
    arridx: i32,
    flags: i32,
    word: &std::ffi::CStr,
    slang: &Slang,
    cond_req: bool,
) -> i32 {
    let prefid = ((flags as u32) >> 24) as i32;
    let mut prefcnt = totprefcnt - 1;
    while prefcnt >= 0 {
        let pidx = (&slang.sl_pidxs)[(arridx + prefcnt) as usize];
        prefcnt -= 1;
        if prefid != (pidx & 0xff) {
            continue;
        }
        if (flags & WF_HAS_AFF) != 0 && (pidx & WF_PFX_NC) != 0 {
            continue;
        }
        let rp = &(&slang.sl_prefprog)[(((pidx as u32) >> 8) & 0xffff) as usize];
        if rp.is_some() {
            if !vim_regexec_prog(rp.as_deref(), false, word.to_bytes(), 0) {
                continue;
            }
        } else if cond_req {
            continue;
        }
        return pidx;
    }
    0
}
fn find_prefix(mip: &mut Matchinf<'_>, mode: i32) {
    let mut arridx: Idx = 0;
    let mut wlen: i32 = 0;
    let slang = mip.mi_lp.slang();
    if slang.sl_pbyts.is_empty() {
        return;
    }
    let byts = &slang.sl_pbyts;
    let ptr_off = if mode == FIND_COMPOUND {
        mip.mi_compoff as usize
    } else {
        0
    };
    let mut flen = mip.mi_fwordlen - (ptr_off as i32);
    let idxs = &slang.sl_pidxs;
    loop {
        if flen == 0 && mip.mi_fend < mip.mi_word.to_bytes().len() {
            flen = fold_more(mip);
        }
        let mut len = i32::from(byts[arridx as usize]);
        arridx += 1;
        if byts[arridx as usize] == 0 {
            mip.mi_prefarridx = arridx;
            mip.mi_prefcnt = len;
            while len > 0 && byts[arridx as usize] == 0 {
                arridx += 1;
                len -= 1;
            }
            mip.mi_prefcnt -= len;
            mip.mi_prefixlen = wlen;
            if mode == FIND_COMPOUND {
                mip.mi_prefixlen += mip.mi_compoff;
            }
            mip.mi_cprefixlen = nofold_len(&mip.mi_fword, mip.mi_prefixlen, mip.mi_word.to_bytes());
            find_word(mip, FIND_PREFIX);
            if len == 0 {
                break;
            }
        }
        let cur_b = mip.mi_fword[ptr_off + (wlen as usize)];
        if cur_b == 0 {
            break;
        }
        let c = i32::from(cur_b);
        let mut lo = arridx;
        let mut hi = arridx + len - 1;
        while lo < hi {
            let m = (lo + hi) / 2;
            if i32::from(byts[m as usize]) > c {
                hi = m - 1;
            } else if i32::from(byts[m as usize]) < c {
                lo = m + 1;
            } else {
                lo = m;
                hi = m;
                break;
            }
        }
        if hi < lo || i32::from(byts[lo as usize]) != c {
            break;
        }
        arridx = idxs[lo as usize];
        wlen += 1;
        flen -= 1;
    }
}
fn fold_more(mip: &mut Matchinf<'_>) -> i32 {
    let p_off = mip.mi_fend;
    let win = mip.win();
    let word_bytes = mip.mi_word.to_bytes();
    loop {
        mip.mi_fend += crate::mbyte::utfc_ptr2len(&word_bytes[mip.mi_fend..]) as usize;
        if mip.mi_fend >= word_bytes.len() || !spell_iswordp(&word_bytes[mip.mi_fend..], &win) {
            break;
        }
    }
    if mip.mi_fend < word_bytes.len() {
        mip.mi_fend += crate::mbyte::utfc_ptr2len(&word_bytes[mip.mi_fend..]) as usize;
    }
    let fold_len = mip.mi_fend - p_off;
    let fword_off = mip.mi_fwordlen as usize;
    spell_casefold(
        &win,
        &word_bytes[p_off..p_off + fold_len],
        &mut mip.mi_fword[fword_off..MAXWLEN],
    );
    let flen = crate::memory::bytes_as_cstr(&mip.mi_fword[fword_off..])
        .to_bytes()
        .len() as i32;
    mip.mi_fwordlen += flen;
    flen
}
pub fn spell_valid_case(wordflags: i32, treeflags: i32) -> bool {
    (wordflags == WF_ALLCAP && (treeflags & WF_FIXCAP) == 0)
        || ((treeflags & (WF_ALLCAP | WF_KEEPCAP)) == 0
            && ((treeflags & WF_ONECAP) == 0 || (wordflags & WF_ONECAP) != 0))
}
pub fn spell_check_window(wp: &WinInfoInfo) -> bool {
    let w_s = wp.w_s_ptr();
    wp.w_onebuf_opt.wo_spell.get()
        && !w_s.b_p_spl.is_empty()
        && !w_s.b_langp.borrow().is_empty()
        && !w_s.b_langp.borrow()[0].lp_slang.is_null()
}
pub fn no_spell_checking(wp: &WinInfoInfo) -> bool {
    let w_s = wp.w_s_ptr();
    if !wp.w_onebuf_opt.wo_spell.get() || w_s.b_p_spl.is_empty() || w_s.b_langp.borrow().is_empty()
    {
        emsg(gettext(E_NO_SPELL));
        return true;
    }
    false
}
fn decor_spell_nav_col(
    wp: &WinInfoInfo,
    lnum: Linenr,
    decor_lnum: &mut Linenr,
    col: i32,
) -> TriState {
    if *decor_lnum != lnum {
        screen_state().with_decor_state_mut(|ds| decor_redraw_reset(wp, ds));
        decor_providers_invoke_spell(wp, lnum - 1, col, lnum - 1, -1);
        screen_state().with_decor_state_mut(|ds| decor_redraw_line(wp, lnum - 1, ds));
        *decor_lnum = lnum;
    }
    screen_state().with_decor_state_mut(|ds| {
        decor_redraw_col(wp, col, 0, false, ds, MAXCOL);
        ds.spell
    })
}
#[inline]
fn can_syn_spell(wp: &WinInfoInfo, lnum: Linenr, col: i32) -> bool {
    let mut can_spell = false;
    let _ = syn_get_id(wp, lnum, col, 0, Some(&mut can_spell), 0);
    can_spell
}
pub fn spell_move_to(
    wp: &WinInfoInfo,
    dir: i32,
    behaviour: Smt,
    curline: bool,
    attrp: Option<&mut Hlf>,
) -> usize {
    if no_spell_checking(wp) {
        return 0;
    }
    let mut found_pos = CursorPos {
        lnum: 0,
        col: 0,
        coladd: 0,
    };
    let mut found_len: usize = 0;
    let mut attr: Hlf = HLF_COUNT;
    let has_syntax = syntax_present(wp);
    let mut buf_vec: Vec<u8> = Vec::new();
    let mut buflen: usize = 0;
    let mut skip: i32 = 0;
    let mut capcol: Colnr = -1;
    let mut found_one = false;
    let mut wrapped = false;
    let mut ret: usize = 0;
    let mut lnum = wp.w_cursor.get().lnum;
    let saved_decor_start =
        screen_state().replace_decor_state(crate::decoration::DecorState::new());
    let mut decor_lnum: Linenr = -1;
    'theend: {
        while !input_state().got_int.get() {
            let mut line_cstr = ml_get_buf(&wp.buf(), lnum);
            let mut len = ml_get_buf_len(&wp.buf(), lnum) as usize;
            if buflen < len + MAXWLEN + 2 {
                buflen = len + MAXWLEN + 2;
                buf_vec = vec![0; buflen];
            }
            if lnum == 1 {
                capcol = 0;
            }
            if capcol == 0 {
                capcol = getwhitecols(line_cstr.to_bytes()) as Colnr;
            } else if curline && wp == curwin() {
                let col = getwhitecols(line_cstr.to_bytes()) as Colnr;
                if check_need_cap(&curwin(), lnum, col) {
                    capcol = col;
                }
                line_cstr = ml_get_buf(&wp.buf(), lnum);
            }
            let line_bytes = line_cstr.to_bytes_with_nul();
            let empty_line =
                crate::charset::skipwhite_slice(&line_bytes[..line_bytes.len() - 1]).is_empty();
            buf_vec[..line_bytes.len()].copy_from_slice(line_bytes);
            if lnum < wp.buf().b_ml.ml_line_count.get() {
                let cur_len = line_bytes.len() - 1;
                let next_line = crate::memline::ml_get_buf_slice(&wp.buf(), lnum + 1);
                spell_cat_line(&mut buf_vec[cur_len..cur_len + MAXWLEN], &next_line);
            }
            let mut p_off = skip.max(0) as usize;
            let end_off = len;
            while p_off < end_off {
                if dir == BACKWARD
                    && lnum == wp.w_cursor.get().lnum
                    && !wrapped
                    && (p_off as Colnr) >= wp.w_cursor.get().col
                {
                    break;
                }
                attr = HLF_COUNT;
                let p_cstr = crate::memory::bytes_as_cstr(&buf_vec[p_off..]);
                len = spell_check(wp, p_cstr, &mut attr, Some(&mut capcol), false);
                if attr != HLF_COUNT
                    && (behaviour == SMT_ALL
                        || (behaviour == SMT_BAD && attr == HLF_SPB)
                        || (behaviour == SMT_RARE && attr == HLF_SPR))
                {
                    let check_col = if curline {
                        (p_off + len) as Colnr
                    } else {
                        p_off as Colnr
                    };
                    if dir == BACKWARD
                        || lnum != wp.w_cursor.get().lnum
                        || wrapped
                        || check_col > wp.w_cursor.get().col
                    {
                        let col = p_off as Colnr;
                        let w_s = wp.w_s_ptr();
                        let no_plain_buffer =
                            (w_s.b_p_spo_flags.get() & K_OPT_SPO_FLAG_NOPLAINBUFFER) != 0;
                        let mut can_spell = !no_plain_buffer;
                        match decor_spell_nav_col(wp, lnum, &mut decor_lnum, col) {
                            K_TRUE => can_spell = true,
                            K_FALSE => can_spell = false,
                            K_NONE if has_syntax => {
                                can_spell = can_syn_spell(wp, lnum, col);
                            }
                            _ => {}
                        }
                        if !can_spell {
                            attr = HLF_COUNT;
                        } else {
                            found_one = true;
                            found_pos = CursorPos {
                                lnum,
                                col,
                                coladd: 0,
                            };
                            if dir == FORWARD {
                                wp.w_cursor.set(found_pos);
                                if let Some(attrp_ref) = attrp {
                                    *attrp_ref = attr;
                                }
                                ret = len;
                                break 'theend;
                            } else if curline {
                                found_pos.col += len as i32;
                            }
                            found_len = len;
                        }
                    } else {
                        found_one = true;
                    }
                }
                p_off += len;
                capcol -= len as i32;
            }
            if dir == BACKWARD && found_pos.lnum != 0 {
                wp.w_cursor.set(found_pos);
                ret = found_len;
                break 'theend;
            }
            if curline {
                break;
            }
            if lnum == wp.w_cursor.get().lnum && wrapped {
                break;
            }
            if dir == BACKWARD {
                if lnum > 1 {
                    lnum -= 1;
                } else if !opt_vars().p_ws.get() {
                    break;
                } else {
                    lnum = wp.buf().b_ml.ml_line_count.get();
                    wrapped = true;
                    if !shortmess(K_SHM_SEARCH) {
                        give_warning(gettext(TOP_BOT_MSG), true, false);
                    }
                }
                capcol = -1;
            } else {
                if lnum < wp.buf().b_ml.ml_line_count.get() {
                    lnum += 1;
                } else if !opt_vars().p_ws.get() {
                    break;
                } else {
                    lnum = 1;
                    wrapped = true;
                    if !shortmess(K_SHM_SEARCH) {
                        give_warning(gettext(BOT_TOP_MSG), true, false);
                    }
                }
                if lnum == wp.w_cursor.get().lnum && !found_one {
                    break;
                }
                if attr == HLF_COUNT {
                    skip = p_off.saturating_sub(end_off) as i32;
                } else {
                    skip = 0;
                }
                capcol -= 1;
                if empty_line {
                    capcol = 0;
                }
            }
            line_breakcheck();
        }
    }
    screen_state().set_decor_state(saved_decor_start);
    ret
}
pub fn spell_cat_line(buf: &mut [u8], line: &[u8]) {
    let line_bytes = crate::memory::bytes_until_nul(line);
    let mut rem = crate::charset::skipwhite_slice(line_bytes);
    while let Some((&b, next)) = rem.split_first()
        && crate::strings::vim_haschr(c"*#/\"\t", i32::from(b))
    {
        rem = crate::charset::skipwhite_slice(next);
    }
    if rem.is_empty() {
        return;
    }
    let n = (line_bytes.len() - rem.len()) + 1;
    if n + 1 < buf.len() {
        buf[..n].fill(b' ');
        crate::memory::copy_bytes_to_c_buf(&mut buf[n..], rem);
    }
}
fn spell_load_lang(lang_cstr: &std::ffi::CStr) {
    let lang_opt = Some(lang_cstr);
    let mut fname_enc: [u8; 85] = [0; 85];
    let mut r = false;
    let mut sl = Spelload {
        sl_lang: [0; MAXWLEN + 1],
        sl_loaded: false,
        sl_nobreak: 0,
    };
    let lang_bytes = lang_cstr.to_bytes_with_nul();
    sl.sl_lang[..lang_bytes.len()].copy_from_slice(lang_bytes);
    curbuf().b_locked.set(curbuf().b_locked.get() + (1));
    for round in 1..=2 {
        let max_len = fname_enc.len() - 5;
        format_to_buf!(
            &mut fname_enc[..max_len],
            c"spell/%s.%s.spl",
            lang_cstr,
            &spell_enc(),
        );
        let ok = do_in_runtimepath(
            crate::memory::bytes_as_cstr(&fname_enc),
            0,
            &mut RuntimeCallback::SpellLoad(&mut sl),
        );
        r = ok;
        if !ok && sl.sl_lang[0] != 0 {
            format_to_buf!(&mut fname_enc[..max_len], c"spell/%s.ascii.spl", lang_cstr);
            let ok2 = do_in_runtimepath(
                crate::memory::bytes_as_cstr(&fname_enc),
                0,
                &mut RuntimeCallback::SpellLoad(&mut sl),
            );
            r = ok2;
            if !ok2
                && sl.sl_lang[0] != 0
                && round == 1
                && apply_autocmds(
                    EVENT_SPELLFILEMISSING,
                    lang_opt,
                    curbuf().fname_opt().as_deref(),
                    false,
                    curbuf_opt().as_deref(),
                )
            {
                continue;
            }
            break;
        }
        break;
    }
    if !r {
        if starting_val() != 0 {
            let mut autocmd_buf: [u8; 512] = [0; 512];
            format_to_buf!(
                &mut autocmd_buf[..],
                c"autocmd VimEnter * call v:lua.require'nvim.spellfile'.get('%s')|set spell",
                lang_cstr,
            );
            do_cmdline_cmd(&autocmd_buf);
        } else {
            smsg!(
                0,
                gettext(c"Warning: Cannot find word list \"%s.%s.spl\" or \"%s.ascii.spl\"",),
                lang_cstr,
                &spell_enc(),
                lang_cstr,
            );
        }
    } else if sl.sl_loaded {
        let fn_len = crate::memory::bytes_until_nul(&fname_enc).len();
        fname_enc[fn_len - 3..fn_len + 5].copy_from_slice(b"add.spl\0");
        do_in_runtimepath(
            crate::memory::bytes_as_cstr(&fname_enc),
            DIP_ALL,
            &mut RuntimeCallback::SpellLoad(&mut sl),
        );
    }
    curbuf().b_locked.set(curbuf().b_locked.get() - (1));
}
pub fn spell_enc() -> std::ffi::CString {
    if opt_vars().p_enc.as_bytes().len() < 60 && (opt_vars().p_enc.as_bytes() != b"iso-8859-15") {
        return opt_vars().p_enc.to_owned();
    }
    c"latin1".to_owned()
}
fn int_wordlist_spl(fname: &mut [u8; MAXPATHL]) {
    let wl = with_spell_ext(|ext| ext.int_wordlist.borrow().clone());
    format_to_buf!(
        &mut fname[..],
        c"%s.%s.spl",
        wl.as_deref().unwrap_or(c""),
        &spell_enc(),
    );
}
pub fn slang_alloc(lang: Option<&std::ffi::CStr>) -> Box<Slang> {
    Box::new(Slang {
        sl_name: lang.map(std::ffi::CStr::to_owned),
        sl_fname: None,
        sl_add: false,
        sl_fbyts: Vec::new(),
        sl_fidxs: Vec::new(),
        sl_kbyts: Vec::new(),
        sl_kidxs: Vec::new(),
        sl_pbyts: Vec::new(),
        sl_pidxs: Vec::new(),
        sl_info: None,
        sl_regions: [0; MAXREGIONS * 2 + 1],
        sl_midword: None,
        sl_wordcount: std::cell::RefCell::new(crate::memory::fx_hashmap()),
        sl_compmax: MAXWLEN as i32,
        sl_compminlen: 0,
        sl_compsylmax: MAXWLEN as i32,
        sl_compoptions: 0,
        sl_comppat: Vec::new(),
        sl_compprog: None,
        sl_comprules: None,
        sl_compstartflags: None,
        sl_compallflags: None,
        sl_nobreak: std::cell::Cell::new(false),
        sl_syllable: None,
        sl_syl_items: Vec::new(),
        sl_prefprog: Vec::new(),
        sl_rep: Vec::new(),
        sl_rep_first: [0; 256],
        sl_sal: Vec::new(),
        sl_sofo_sal: Vec::new(),
        sl_sal_first: [0; 256],
        sl_followup: false,
        sl_collapse: false,
        sl_rem_accents: false,
        sl_sofo: false,
        sl_repsal: Vec::new(),
        sl_repsal_first: [0; 256],
        sl_nosplitsugs: false,
        sl_nocompoundsugs: bool::default(),
        sl_sugtime: 0,
        sl_sbyts: Vec::new(),
        sl_sidxs: Vec::new(),
        sl_sugbuf: std::cell::RefCell::new(None),
        sl_sugloaded: false,
        sl_has_map: false,
        sl_map_hash: crate::memory::fx_hashmap(),
        sl_map_array: [0; 256],
        sl_sounddone: std::cell::RefCell::new(crate::memory::fx_hashmap()),
    })
}
pub fn slang_clear(lp: &mut Slang) {
    lp.sl_fbyts = Vec::new();
    lp.sl_kbyts = Vec::new();
    lp.sl_pbyts = Vec::new();
    lp.sl_fidxs = Vec::new();
    lp.sl_kidxs = Vec::new();
    lp.sl_pidxs = Vec::new();
    lp.sl_rep = Vec::new();
    lp.sl_repsal = Vec::new();
    lp.sl_sal = Vec::new();
    lp.sl_sofo_sal = Vec::new();
    lp.sl_prefprog = Vec::new();
    lp.sl_info = None;
    lp.sl_midword = None;
    lp.sl_compprog = None;
    lp.sl_comprules = None;
    lp.sl_compstartflags = None;
    lp.sl_compallflags = None;
    lp.sl_syllable = None;
    lp.sl_syl_items = Vec::new();
    lp.sl_comppat = Vec::new();
    lp.sl_wordcount.borrow_mut().clear();
    lp.sl_map_hash.clear();
    slang_clear_sug(lp);
    lp.sl_compmax = MAXWLEN as i32;
    lp.sl_compminlen = 0;
    lp.sl_compsylmax = MAXWLEN as i32;
    lp.sl_regions[0] = 0;
}
pub fn slang_clear_sug(lp: &mut Slang) {
    lp.sl_sbyts = Vec::new();
    lp.sl_sidxs = Vec::new();
    close_spellbuf(&mut lp.sl_sugbuf.borrow_mut());
    lp.sl_sugloaded = false;
    lp.sl_sugtime = 0;
}
pub fn spell_load_cb(fnames: &[std::ffi::CString], all: bool, slp: &mut Spelload) -> bool {
    for fname in fnames {
        let Some(slang_id) = spell_load_file(fname.as_c_str(), Some(&mut slp.sl_lang), false)
        else {
            continue;
        };
        let slang = slang_id.rc();
        if slp.sl_nobreak != 0 && slang.sl_add {
            slang.sl_nobreak.set(true);
        } else if slang.sl_nobreak.get() {
            slp.sl_nobreak = 1;
        }
        slp.sl_loaded = true;
        if !all {
            break;
        }
    }
    !fnames.is_empty()
}
pub fn count_common_word(lp: &Slang, word: &[u8], len: i32, count: u8) {
    if len >= MAXWLEN as i32 {
        return;
    }
    let word_bytes = crate::memory::bytes_until_nul(word);
    let bytes = if len == -1 {
        word_bytes
    } else {
        &word_bytes[..(len.max(0) as usize).min(word_bytes.len())]
    };
    let mut wordcount = lp.sl_wordcount.borrow_mut();
    let entry = wordcount.entry(bytes.to_vec()).or_insert(0);
    let (new_count, overflow) = (*entry).overflowing_add(count as u16);
    *entry = if overflow { MAXWORDCOUNT } else { new_count };
}
pub fn byte_in_str(str_: Option<&std::ffi::CStr>, n: i32) -> bool {
    str_.is_some_and(|s| s.to_bytes().contains(&(n as u8)))
}
pub fn init_syl_tab(slang: &mut Slang) -> bool {
    let syl_items = &mut slang.sl_syl_items;
    syl_items.clear();
    let Some(ref syl_cstr) = slang.sl_syllable else {
        return true;
    };
    let syl_bytes = syl_cstr.as_bytes();
    let Some(first_slash) = syl_bytes.iter().position(|&b| b == b'/') else {
        return true;
    };
    let rest = &syl_bytes[first_slash + 1..];
    if !rest.is_empty() {
        for part in rest.split(|&b| b == b'/') {
            if part.is_empty() {
                break;
            }
            if part.len() >= SY_MAXLEN {
                return false;
            }
            let mut syl = SylItem {
                sy_chars: [0; SY_MAXLEN],
                sy_len: part.len() as i32,
            };
            syl.sy_chars[..part.len()].copy_from_slice(part);
            syl_items.push(syl);
        }
    }
    let prefix = syl_bytes[..first_slash].to_vec();
    slang.sl_syllable = Some(std::ffi::CString::new(prefix).unwrap());
    true
}
fn count_syllables(slang: &Slang, word: &[u8]) -> i32 {
    let Some(ref sl_syllable) = slang.sl_syllable else {
        return 0;
    };
    let mut cnt: i32 = 0;
    let mut skip = false;
    let mut p_bytes = crate::memory::bytes_until_nul(word);
    while !p_bytes.is_empty() {
        if p_bytes[0] == b' ' {
            p_bytes = &p_bytes[1..];
            cnt = 0;
            continue;
        }
        let mut len: usize = 0;
        for syl in &slang.sl_syl_items {
            if syl.sy_len as usize > len
                && p_bytes.starts_with(&syl.sy_chars[..syl.sy_len as usize])
            {
                len = syl.sy_len as usize;
            }
        }
        if len != 0 {
            cnt += 1;
            skip = false;
        } else {
            let c = crate::mbyte::utf_slice2char(p_bytes);
            len = utfc_slice2len(p_bytes).max(1);
            if !crate::strings::vim_haschr(sl_syllable, c) {
                skip = false;
            } else if !skip {
                cnt += 1;
                skip = true;
            }
        }
        p_bytes = &p_bytes[len.min(p_bytes.len())..];
    }
    cnt
}
pub fn parse_spelllang(wp: &WinInfoInfo) -> Option<&'static std::ffi::CStr> {
    let mut lang: [u8; MAXWLEN + 1] = [0; MAXWLEN + 1];
    let mut spf_name: [u8; MAXPATHL] = [0; MAXPATHL];
    let mut use_region: Option<[u8; 3]> = None;
    let mut dont_use_region = false;
    let mut nobreak = false;
    let mut ret_msg: Option<&'static std::ffi::CStr> = None;
    let mut bufref = Bufref {
        br_buf: crate::globals::BufPtr::NULL,
        br_fnum: 0,
        br_buf_free_count: 0,
    };
    set_bufref(&mut bufref, wp.w_buffer.get().opt());
    if with_spell_priv(|s| s.parse_spelllang_recursive.get()) {
        return None;
    }
    with_spell_priv(|s| s.parse_spelllang_recursive.set(true));
    let mut ga: Vec<Langp> = Vec::with_capacity(2);
    clear_midword(wp);
    let w_s = wp.w_s_ptr();
    let spl_copy = w_s.b_p_spl.to_owned();
    w_s.b_cjk.set(0);
    'theend: {
        let mut splp = spl_copy.as_bytes();
        while !splp.is_empty() {
            let len = copy_option_part(&mut splp, &mut lang[..MAXWLEN], c",") as i32;
            let mut region: Option<[u8; 3]> = None;
            let lang_cstr = crate::memory::bytes_as_cstr(&lang);
            if !valid_spelllang(lang_cstr) {
                continue;
            }
            if lang_cstr.to_bytes() == b"cjk" {
                w_s.b_cjk.set(1);
                continue;
            }
            let (filename, slang) = if len > 4
                && path_equal(
                    &lang[(len - 4) as usize..len as usize],
                    b".spl",
                    PathCmp::Literal,
                ) {
                let lang_bytes = &lang[..len as usize];
                let tail_bytes = path_tail(lang_bytes);
                if let Some(u_pos) = tail_bytes.iter().position(|&b| b == b'_') {
                    let p_bytes = &tail_bytes[u_pos..];
                    if p_bytes.get(1).is_some_and(u8::is_ascii_alphabetic)
                        && p_bytes.get(2).is_some_and(u8::is_ascii_alphabetic)
                        && !p_bytes.get(3).is_some_and(u8::is_ascii_alphabetic)
                    {
                        let region_cp = [p_bytes[1], p_bytes[2], 0];
                        let p_off = (len as usize) - p_bytes.len();
                        let move_len = (len as usize) - p_off - 2;
                        lang.copy_within(p_off + 3..p_off + 3 + move_len, p_off);
                        region = Some(region_cp);
                    } else {
                        dont_use_region = true;
                    }
                } else {
                    dont_use_region = true;
                }
                let lang_bytes = crate::memory::bytes_until_nul(&lang);
                let slang = with_spell_ext(|ext| {
                    ext.first_lang
                        .borrow()
                        .iter()
                        .enumerate()
                        .rev()
                        .find(|(_, s)| {
                            s.as_ref().is_some_and(|s| {
                                s.sl_fname.as_ref().is_some_and(|f| {
                                    path_equal(
                                        lang_bytes,
                                        f.as_bytes(),
                                        PathCmp::FileId {
                                            expand_env: true,
                                            full_name: false,
                                        },
                                    )
                                })
                            })
                        })
                        .map_or(SlangId::NULL, |(idx, _)| SlangId::from_slot(idx))
                });
                (true, slang)
            } else {
                if len > 3 && lang[(len - 3) as usize] == b'_' {
                    region = Some([lang[(len - 2) as usize], lang[(len - 1) as usize], 0]);
                    lang[(len - 3) as usize] = 0;
                } else {
                    dont_use_region = true;
                }
                let lang_bytes = crate::memory::bytes_until_nul(&lang);
                let slang = with_spell_ext(|ext| {
                    ext.first_lang
                        .borrow()
                        .iter()
                        .enumerate()
                        .rev()
                        .find(|(_, s)| {
                            s.as_ref().is_some_and(|s| {
                                s.sl_name
                                    .as_ref()
                                    .is_some_and(|n| mb_stricmp(lang_bytes, n.as_bytes()) == 0)
                            })
                        })
                        .map_or(SlangId::NULL, |(idx, _)| SlangId::from_slot(idx))
                });
                (false, slang)
            };
            if let Some(reg) = region {
                if let Some(prev_reg) = use_region
                    && reg != prev_reg
                {
                    dont_use_region = true;
                }
                use_region = Some(reg);
            }
            if slang.is_null() {
                if filename {
                    let fname_cstr =
                        crate::memory::bytes_to_cstring(crate::memory::bytes_until_nul(&lang));
                    let _ = spell_load_file(fname_cstr.as_c_str(), Some(&mut lang), false);
                } else {
                    spell_load_lang(crate::memory::bytes_as_cstr(&lang));
                    if !bufref_valid(Some(&bufref)) || !win_valid_any_tab(Some(wp)) {
                        ret_msg = Some(c"E797: SpellFileMissing autocommand deleted buffer");
                        break 'theend;
                    }
                }
            }
            let lang_bytes = crate::memory::bytes_until_nul(&lang);
            let matched_slangs: Vec<SlangId> = with_spell_ext(|ext| {
                ext.first_lang
                    .borrow()
                    .iter()
                    .enumerate()
                    .rev()
                    .filter(|(_, slang)| {
                        let Some(slang) = slang else {
                            return false;
                        };
                        if filename {
                            slang.sl_fname.as_ref().is_some_and(|f| {
                                path_equal(
                                    lang_bytes,
                                    f.as_bytes(),
                                    PathCmp::FileId {
                                        expand_env: true,
                                        full_name: false,
                                    },
                                )
                            })
                        } else {
                            slang
                                .sl_name
                                .as_ref()
                                .is_some_and(|n| mb_stricmp(lang_bytes, n.as_bytes()) == 0)
                        }
                    })
                    .map(|(idx, _)| SlangId::from_slot(idx))
                    .collect()
            });
            for slang_id in matched_slangs {
                let slang = slang_id.rc();
                let mut region_mask = REGION_ALL;
                if !filename && let Some(ref reg) = region {
                    let c = find_region(&slang.sl_regions, &reg[..2]);
                    if c == REGION_ALL {
                        if slang.sl_add {
                            if slang.sl_regions[0] != 0 {
                                region_mask = 0;
                            }
                        } else {
                            smsg!(
                                0,
                                gettext(c"Warning: region %s not supported"),
                                crate::memory::bytes_as_cstr(reg),
                            );
                        }
                    } else {
                        region_mask = 1 << c;
                    }
                }
                if region_mask != 0 {
                    ga.push(Langp {
                        lp_slang: slang_id,
                        lp_sallang: SlangId::NULL,
                        lp_replang: SlangId::NULL,
                        lp_region: region_mask,
                    });
                    use_midword(&slang, wp);
                    if slang.sl_nobreak.get() {
                        nobreak = true;
                    }
                }
            }
        }
        let cur_w_s = curwin().w_s_ptr();
        let spf_rc = cur_w_s.b_p_spf.as_bytes();
        let mut spf_bytes = spf_rc.as_slice();
        let mut round = 0;
        while round == 0 || !spf_bytes.is_empty() {
            let cur_round = round;
            round += 1;
            if cur_round == 0 {
                if with_spell_ext(|ext| ext.int_wordlist.borrow().is_none()) {
                    continue;
                }
                int_wordlist_spl(&mut spf_name);
            } else {
                let len = copy_option_part(&mut spf_bytes, &mut spf_name[..MAXPATHL - 4], c",");
                spf_name[len..len + 5].copy_from_slice(b".spl\0");
                let spf_b = &spf_name[..len + 4];
                let mut c = 0;
                while c < ga.len() {
                    if ga[c].lp_slang.rc().sl_fname.as_ref().is_some_and(|p| {
                        path_equal(
                            spf_b,
                            p.as_bytes(),
                            PathCmp::FileId {
                                expand_env: true,
                                full_name: false,
                            },
                        )
                    }) {
                        break;
                    }
                    c += 1;
                }
                if c < ga.len() {
                    continue;
                }
            }
            let spf_b = crate::memory::bytes_until_nul(&spf_name);
            let mut slang_id = with_spell_ext(|ext| {
                ext.first_lang
                    .borrow()
                    .iter()
                    .enumerate()
                    .rev()
                    .find(|(_, s)| {
                        s.as_ref().is_some_and(|s| {
                            s.sl_fname.as_ref().is_some_and(|f| {
                                path_equal(
                                    spf_b,
                                    f.as_bytes(),
                                    PathCmp::FileId {
                                        expand_env: true,
                                        full_name: false,
                                    },
                                )
                            })
                        })
                    })
                    .map_or(SlangId::NULL, |(idx, _)| SlangId::from_slot(idx))
            });
            if slang_id.is_null() {
                if cur_round == 0 {
                    lang[..18].copy_from_slice(b"internal wordlist\0");
                } else {
                    let tail = path_tail(spf_b);
                    let dot_pos = tail.iter().position(|&b| b == b'.').unwrap_or(tail.len());
                    crate::memory::copy_bytes_to_c_buf(&mut lang, &tail[..dot_pos]);
                }
                slang_id = spell_load_file(
                    crate::memory::bytes_as_cstr(&spf_name),
                    Some(&mut lang),
                    true,
                )
                .unwrap_or(SlangId::NULL);
                if !slang_id.is_null() && nobreak {
                    slang_id.rc().sl_nobreak.set(true);
                }
            }
            if let Some(slang) = slang_id.opt_rc() {
                let mut region_mask = REGION_ALL;
                if let Some(ref reg) = use_region
                    && !dont_use_region
                {
                    let c = find_region(&slang.sl_regions, &reg[..2]);
                    if c != REGION_ALL {
                        region_mask = 1 << c;
                    } else if slang.sl_regions[0] != 0 {
                        region_mask = 0;
                    }
                }
                if region_mask != 0 {
                    ga.push(Langp {
                        lp_slang: slang_id,
                        lp_sallang: SlangId::NULL,
                        lp_replang: SlangId::NULL,
                        lp_region: region_mask,
                    });
                    use_midword(&slang, wp);
                }
            }
        }
        for i in 0..ga.len() {
            let lp_slang_id = ga[i].lp_slang;
            let lp_slang = lp_slang_id.rc();
            let lp_b = lp_slang.sl_name.as_ref().map_or(&b""[..], |s| s.as_bytes());
            if lp_slang.has_sal() {
                ga[i].lp_sallang = lp_slang_id;
            } else {
                for lp2 in &ga {
                    let lp2_slang = lp2.lp_slang.rc();
                    let lp2_b = lp2_slang
                        .sl_name
                        .as_ref()
                        .map_or(&b""[..], |s| s.as_bytes());
                    if lp2_slang.has_sal()
                        && lp_b[..2.min(lp_b.len())] == lp2_b[..2.min(lp2_b.len())]
                    {
                        ga[i].lp_sallang = lp2.lp_slang;
                        break;
                    }
                }
            }
            if !lp_slang.sl_rep.is_empty() {
                ga[i].lp_replang = lp_slang_id;
            } else {
                for lp2 in &ga {
                    let lp2_slang = lp2.lp_slang.rc();
                    let lp2_b = lp2_slang
                        .sl_name
                        .as_ref()
                        .map_or(&b""[..], |s| s.as_bytes());
                    if !lp2_slang.sl_rep.is_empty()
                        && lp_b[..2.min(lp_b.len())] == lp2_b[..2.min(lp2_b.len())]
                    {
                        ga[i].lp_replang = lp2.lp_slang;
                        break;
                    }
                }
            }
        }
        *w_s.b_langp.borrow_mut() = ga;
        redraw_later(Some(wp), UPD_NOT_VALID);
    }
    with_spell_priv(|s| s.parse_spelllang_recursive.set(false));
    ret_msg
}
fn clear_midword(wp: &WinInfoInfo) {
    let w_s = wp.w_s_ptr();
    for cell in &w_s.b_spell_ismw {
        cell.set(false);
    }
    w_s.b_spell_ismw_mb.set(None);
}
fn use_midword(lp: &Slang, wp: &WinInfoInfo) {
    let Some(ref sl_midword) = lp.sl_midword else {
        return;
    };
    let w_s = wp.w_s_ptr();
    let mut p = sl_midword.as_bytes();
    while !p.is_empty() {
        let c = crate::mbyte::utf_slice2char(p);
        let l = crate::mbyte::utfc_slice2len(p);
        if (0..256).contains(&c) && l <= 2 {
            w_s.b_spell_ismw[c as usize].set(true);
        } else {
            let mut bytes = w_s
                .b_spell_ismw_mb
                .take()
                .map_or_else(Vec::new, |cs| cs.into_bytes());
            bytes.extend_from_slice(&p[..l]);
            w_s.b_spell_ismw_mb
                .set(Some(std::ffi::CString::new(bytes).unwrap_or_default()));
        }
        p = &p[l..];
    }
}
fn find_region(rp: &[u8], region: &[u8]) -> i32 {
    let rp_bytes = crate::memory::bytes_until_nul(rp);
    let reg_bytes = crate::memory::bytes_until_nul(region);
    if reg_bytes.len() < 2 {
        return REGION_ALL;
    }
    let mut i: usize = 0;
    while i + 1 < rp_bytes.len() {
        if rp_bytes[i] == reg_bytes[0] && rp_bytes[i + 1] == reg_bytes[1] {
            return (i / 2) as i32;
        }
        i += 2;
    }
    REGION_ALL
}
pub fn captype(word: &[u8]) -> i32 {
    let mut rem = crate::memory::bytes_until_nul(word);
    while !rem.is_empty() && !spell_iswordp_nmw_slice(rem, &curwin()) {
        let step = utfc_slice2len(rem).max(1);
        rem = &rem[step.min(rem.len())..];
    }
    if rem.is_empty() {
        return 0;
    }
    let case = SpellCase::current();
    let mut c = mb_cptr2char_adv(&mut rem);
    let mut allcap = case.is_upper(c);
    let firstcap = allcap;
    let mut past_second = false;
    while !rem.is_empty() {
        if spell_iswordp_nmw_slice(rem, &curwin()) {
            c = crate::mbyte::utf_slice2char(rem);
            if !case.is_upper(c) {
                if past_second && allcap {
                    return WF_KEEPCAP;
                }
                allcap = false;
            } else if !allcap {
                return WF_KEEPCAP;
            }
            past_second = true;
        }
        let step = utfc_slice2len(rem).max(1);
        rem = &rem[step.min(rem.len())..];
    }
    if allcap {
        return WF_ALLCAP;
    }
    if firstcap {
        return WF_ONECAP;
    }
    0
}
pub fn spell_delete_wordlist() {
    let Some(wl) = with_spell_ext(|ext| ext.int_wordlist.borrow().clone()) else {
        return;
    };
    let mut fname: [u8; MAXPATHL] = [0; MAXPATHL];
    let _ = os_remove(&wl);
    int_wordlist_spl(&mut fname);
    let _ = os_remove(crate::memory::bytes_as_cstr(&fname));
    with_spell_ext(|ext| *ext.int_wordlist.borrow_mut() = None);
}
pub fn spell_free_all() {
    for buf in for_all_buffers_ptr() {
        buf.b_s.b_langp.borrow_mut().clear();
    }
    with_spell_ext(|ext| *ext.first_lang.borrow_mut() = Vec::new());
    spell_delete_wordlist();
    with_spell_ext(|ext| {
        *ext.repl_to.borrow_mut() = None;
        *ext.repl_from.borrow_mut() = None;
    });
}
pub fn spell_reload() {
    init_spell_chartab();
    spell_free_all();
    for wp in for_all_windows_ptr() {
        let w_s = (*wp).w_s_ptr();
        if !w_s.b_p_spl.is_empty() && wp.w_onebuf_opt.wo_spell.get() {
            let _ = parse_spelllang(&wp);
            break;
        }
    }
}
pub fn open_spellbuf() -> std::rc::Rc<FileBuf> {
    let buf = FileBuf::new_rc();
    buf.b_spell.set(true);
    buf.b_p_swf.set(true);
    if !ml_open(&buf) {
        let _ = logmsg!(
            3,
            None,
            Some(c"open_spellbuf"),
            1878,
            true,
            c"Error opening a new memline",
        );
    }
    ml_open_file(&buf);
    buf
}
pub fn close_spellbuf(buf: &mut Option<std::rc::Rc<FileBuf>>) {
    if let Some(b) = buf.take() {
        ml_close(&b, 1);
    }
}
pub fn clear_spell_chartab(sp: &mut Spelltab) {
    sp.st_isw = [false; 256];
    sp.st_isu = [false; 256];
    for i in 0..256 {
        sp.st_fold[i] = i as u8;
        sp.st_upper[i] = i as u8;
    }
    sp.st_isw[(b'0' as usize)..=(b'9' as usize)].fill(true);
    for i in (b'A' as usize)..=(b'Z' as usize) {
        sp.st_isw[i] = true;
        sp.st_isu[i] = true;
        sp.st_fold[i] = (i + 0x20) as u8;
    }
    for i in (b'a' as usize)..=(b'z' as usize) {
        sp.st_isw[i] = true;
        sp.st_upper[i] = (i - 0x20) as u8;
    }
}
pub fn init_spell_chartab() {
    with_spell_priv(|st| {
        st.did_set_spelltab.set(false);
        let mut tab = st.spelltab.get();
        clear_spell_chartab(&mut tab);
        for i in 128..256 {
            let f = utf_fold(i as i32);
            let u = mb_toupper(i as i32);
            let isu = mb_isupper(i as i32);
            tab.st_isu[i] = isu;
            tab.st_isw[i] = isu || mb_islower(i as i32);
            tab.st_fold[i] = if f < 256 { f as u8 } else { i as u8 };
            tab.st_upper[i] = if u < 256 { u as u8 } else { i as u8 };
        }
        st.spelltab.set(tab);
    });
}
pub fn spell_iswordp(bytes: &[u8], wp: &WinInfoInfo) -> bool {
    spell_iswordp_slice(bytes, wp)
}
pub fn spell_iswordp_slice(bytes: &[u8], wp: &WinInfoInfo) -> bool {
    let bytes = crate::memory::bytes_until_nul(bytes);
    if bytes.is_empty() {
        return false;
    }
    let w_s = wp.w_s_ptr();
    let l = utfc_slice2len(bytes);
    let mut s_bytes = bytes;
    if l == 1 {
        if w_s.b_spell_ismw[bytes[0] as usize].get() {
            s_bytes = &bytes[1..];
        }
    } else {
        let c = crate::mbyte::utf_slice2char(bytes);
        if if (0..256).contains(&c) {
            w_s.b_spell_ismw[c as usize].get()
        } else {
            w_s.b_spell_ismw_mb
                .get()
                .as_ref()
                .is_some_and(|mb| crate::strings::vim_haschr(mb, c))
        } {
            s_bytes = &bytes[l.min(bytes.len())..];
        }
    }
    if s_bytes.is_empty() {
        return false;
    }
    let c = crate::mbyte::utf_slice2char(s_bytes);
    if c > 255 {
        return spell_mb_isword_class(mb_get_class(s_bytes), wp);
    }
    c >= 0 && with_spell_priv(|s| s.spelltab.get()).st_isw[c as usize]
}
pub fn spell_iswordp_nmw(bytes: &[u8], wp: &WinInfoInfo) -> bool {
    spell_iswordp_nmw_slice(bytes, wp)
}
pub fn spell_iswordp_nmw_slice(bytes: &[u8], wp: &WinInfoInfo) -> bool {
    let p_bytes = crate::memory::bytes_until_nul(bytes);
    if p_bytes.is_empty() {
        return false;
    }
    let c = crate::mbyte::utf_slice2char(p_bytes);
    if c > 255 {
        return spell_mb_isword_class(mb_get_class(p_bytes), wp);
    }
    c >= 0 && with_spell_priv(|s| s.spelltab.get()).st_isw[c as usize]
}
fn spell_mb_isword_class(cl: i32, wp: &WinInfoInfo) -> bool {
    let w_s = wp.w_s_ptr();
    if w_s.b_cjk.get() != 0 {
        return cl == 2 || cl == 0x2800;
    }
    cl >= 2 && cl != 0x2070 && cl != 0x2080 && cl != 3
}
fn spell_iswordp_w(p: &[i32], wp: &WinInfoInfo) -> bool {
    let w_s = wp.w_s_ptr();
    let c0 = p[0];
    let idx = usize::from(if (0..256).contains(&c0) {
        w_s.b_spell_ismw[c0 as usize].get()
    } else {
        w_s.b_spell_ismw_mb
            .get()
            .as_ref()
            .is_some_and(|mb| crate::strings::vim_haschr(mb, c0))
    });
    let cs = p.get(idx).copied().unwrap_or(0);
    if cs > 255 {
        return spell_mb_isword_class(utf_class(cs), wp);
    }
    cs >= 0 && with_spell_priv(|s| s.spelltab.get()).st_isw[cs as usize]
}
pub fn spell_casefold(wp: &WinInfoInfo, str_: &[u8], out: &mut [u8]) -> bool {
    let slice = crate::memory::bytes_until_nul(str_);
    let buflen = out.len();
    if slice.len() >= buflen {
        if !out.is_empty() {
            out[0] = 0;
        }
        return false;
    }
    let case = SpellCase::current();
    let mut outi: usize = 0;
    let mut rem = slice;
    while !rem.is_empty() {
        if outi + MB_MAXBYTES > buflen {
            out[outi] = 0;
            return false;
        }
        let mut c = mb_cptr2char_adv(&mut rem);
        if c == 0x03a3 || c == 0x03c2 {
            if rem.is_empty() || !spell_iswordp_slice(rem, wp) {
                c = 0x03c2;
            } else {
                c = 0x03c3;
            }
        } else {
            c = case.to_fold(c);
        }
        outi += utf_char2bytes(c, &mut out[outi..]) as usize;
    }
    out[outi] = 0;
    true
}
pub fn check_need_cap(wp: &WinInfoInfo, lnum: Linenr, col: Colnr) -> bool {
    let w_s = wp.w_s_ptr();
    if w_s.b_cap_prog.borrow().is_none() {
        return false;
    }
    let mut need_cap = false;
    let init_line = (col != 0).then(|| ml_get_buf(&wp.buf(), lnum));
    let prev_cstr;
    let mut line_cstr: Option<&CStr> = init_line.as_deref();
    let mut line_copy: Option<std::ffi::CString> = None;
    let mut endcol: Colnr = 0;
    if col == 0 || (getwhitecols(line_cstr.unwrap_or(c"").to_bytes()) as Colnr) >= col {
        if lnum == 1 {
            need_cap = true;
        } else {
            prev_cstr = ml_get_buf(&wp.buf(), lnum - 1);
            let prev_slice = prev_cstr.to_bytes();
            line_cstr = Some(&prev_cstr);
            if crate::charset::skipwhite_slice(prev_slice).is_empty() {
                need_cap = true;
            } else {
                let len = prev_slice.len() as Colnr;
                line_copy = Some(concat_str(prev_slice, b" "));
                line_cstr = line_copy.as_deref();
                endcol = len + 1;
            }
        }
    } else {
        let len = ml_get_buf_len(&wp.buf(), lnum);
        endcol = col.min(len);
    }
    if endcol > 0 {
        let mut regmatch = Regmatch::new();
        regmatch.borrow_prog(w_s.b_cap_prog.borrow().as_deref());
        regmatch.rm_ic = false;
        let line_cstr = line_cstr.unwrap_or(c"");
        let line_bytes = line_cstr.to_bytes();
        let mut p_idx = endcol as usize;
        loop {
            p_idx = p_idx - 1 - crate::mbyte::utf_head_off_slice(line_bytes, p_idx - 1) as usize;
            let p_bytes = &line_bytes[p_idx..];
            if p_idx == 0 || spell_iswordp_nmw(p_bytes, wp) {
                break;
            }
            if vim_regexec(&mut regmatch, p_bytes, 0)
                && p_idx + regmatch.match_end() == endcol as usize
            {
                need_cap = true;
                break;
            }
        }
    }
    drop(line_copy);
    need_cap
}
pub fn ex_spellrepall(_eap: &mut Exarg) {
    let (Some(from), Some(to)) =
        with_spell_ext(|ext| (ext.repl_from.borrow().clone(), ext.repl_to.borrow().clone()))
    else {
        emsg(gettext(c"E752: No previous spell replacement"));
        return;
    };
    let pos = curwin().w_cursor.get();
    let save_ws = opt_vars().p_ws.replace(false);
    let result = repeat_spell_replacement(&from, to.as_bytes());
    opt_vars().p_ws.set(save_ws);
    curwin().w_cursor.set(pos);
    check_cursor(&curwin());
    if let Ok((subs, lines)) = result {
        search_state().sub_nsubs.set(subs);
        search_state().sub_nlines.set(lines);
        if subs == 0 {
            semsg!(gettext(c"E753: Not found: %s"), &from);
        } else {
            do_sub_msg(false);
        }
    }
}

fn repeat_spell_replacement(
    from: &CStr,
    repl_to_slice: &[u8],
) -> Result<(i32, Linenr), ChangeRefused> {
    let repl_from_len = from.to_bytes().len();
    let repl_to_len = repl_to_slice.len();
    let addlen = repl_to_len as i64 - repl_from_len as i64;
    let frompatsize = repl_from_len + 7;
    let mut frompat_vec: Vec<u8> = vec![0; frompatsize];
    let frompatlen =
        format_to_buf!(&mut frompat_vec[..frompatsize], c"\\V\\<%s\\>", from,) as usize;
    let mut subs = 0;
    let mut lines = 0;
    let mut prev_lnum = 0;
    let mut restarted = false;
    curwin().w_cursor.set_lnum(0);
    while !input_state().got_int.get() {
        let frompat_bytes = &frompat_vec[..frompatlen];
        if do_search(
            None,
            b'/' as i32,
            b'/' as i32,
            Some(frompat_bytes),
            frompatlen,
            1,
            SEARCH_KEEP,
            false,
            None,
        ) == 0
        {
            break;
        }
        let pos = curwin().w_cursor.get();
        let line_slice = get_cursor_line_slice();
        let col = pos.col as usize;
        if addlen <= 0
            || &line_slice[col..(col + repl_to_len).min(line_slice.len())] != repl_to_slice
        {
            // This is a whole-buffer search: a checkout may move the first
            // occurrence to an earlier line, or remove every occurrence.
            if u_prepare_change(&curbuf(), 0)? == Prepared::TextChanged {
                if restarted {
                    emsg(gettext(E_AU_RECURSIVE));
                    return Err(ChangeRefused);
                }
                restarted = true;
                opt_vars().p_ws.set(false);
                curwin().w_cursor.set_lnum(0);
                continue;
            }
            curwin().w_cursor.set(pos);
            if !u_save_cursor() {
                return Err(ChangeRefused);
            }
            let mut p_vec: Vec<u8> =
                Vec::with_capacity((line_slice.len() as i64 + addlen + 1) as usize);
            p_vec.extend_from_slice(&line_slice[..col]);
            p_vec.extend_from_slice(repl_to_slice);
            p_vec.extend_from_slice(&line_slice[col + repl_from_len..]);
            p_vec.push(0);
            let _ = ml_replace(
                curwin().w_cursor.get().lnum,
                crate::memory::bytes_until_nul(&p_vec),
                true,
            );
            inserted_bytes(
                curwin().w_cursor.get().lnum,
                curwin().w_cursor.get().col,
                repl_from_len as i32,
                repl_to_len as i32,
            );
            if pos.lnum != prev_lnum {
                lines += 1;
                prev_lnum = pos.lnum;
            }
            subs += 1;
        }
        curwin().w_cursor.add_col(repl_to_len as Colnr);
    }
    Ok((subs, lines))
}
pub fn onecap_copy(word: &[u8], wcopy: &mut [u8], upper: bool) {
    SpellCase::current().onecap_copy(word, wcopy, upper);
}
pub fn nofold_len(fword: &[u8], flen: i32, word: &[u8]) -> i32 {
    let fword_bytes = crate::memory::bytes_until_nul(fword);
    let f_slice = &fword_bytes[..(flen.max(0) as usize).min(fword_bytes.len())];
    let mut f_rem = f_slice;
    let mut i: i32 = 0;
    while !f_rem.is_empty() {
        i += 1;
        let step = utfc_slice2len(f_rem).max(1);
        f_rem = &f_rem[step.min(f_rem.len())..];
    }
    let word_bytes = crate::memory::bytes_until_nul(word);
    let mut w_rem = word_bytes;
    while i > 0 && !w_rem.is_empty() {
        i -= 1;
        let step = utfc_slice2len(w_rem).max(1);
        w_rem = &w_rem[step.min(w_rem.len())..];
    }
    (word_bytes.len() - w_rem.len()) as i32
}
pub fn make_case_word(fword: &[u8], cword: &mut [u8], flags: i32) {
    SpellCase::current().make_case_word(fword, cword, flags);
}
pub fn eval_soundfold(word: &std::ffi::CStr) -> std::ffi::CString {
    let w_s = curwin().w_s_ptr();
    if curwin().w_onebuf_opt.wo_spell.get() && !w_s.b_p_spl.is_empty() {
        for lp in &*w_s.b_langp.borrow() {
            let slang = lp.slang();
            if slang.has_sal() {
                let mut sound: [u8; MAXWLEN] = [0; MAXWLEN];
                spell_soundfold(&slang, word.to_bytes(), false, &mut sound);
                return crate::memory::bytes_as_cstr(&sound).to_owned();
            }
        }
    }
    word.to_owned()
}
pub fn spell_soundfold(slang: &Slang, inword: &[u8], folded: bool, res: &mut [u8; MAXWLEN]) {
    let inword = crate::memory::bytes_until_nul(inword);
    if slang.sl_sofo {
        spell_soundfold_sofo(slang, inword, res);
    } else if folded {
        spell_soundfold_wsal(slang, inword, res);
    } else {
        let mut fword: [u8; MAXWLEN] = [0; MAXWLEN];
        spell_casefold(&curwin(), inword, &mut fword);
        spell_soundfold_wsal(slang, &fword, res);
    }
}
fn spell_soundfold_sofo(slang: &Slang, inword: &[u8], res: &mut [u8; MAXWLEN]) {
    let mut ri: usize = 0;
    let mut prevc: i32 = 0;
    let mut rem = crate::memory::bytes_until_nul(inword);
    while !rem.is_empty() {
        let mut c = mb_cptr2char_adv(&mut rem);
        if utf_class(c) == 0 {
            c = b' ' as i32;
        } else if (0..256).contains(&c) {
            c = slang.sl_sal_first[c as usize];
        } else {
            c = (&slang.sl_sofo_sal)[(c & 0xff) as usize]
                .iter()
                .find(|&&(k, _)| k == c)
                .map_or(NUL as i32, |&(_, v)| v);
        }
        if c != NUL as i32 && c != prevc {
            ri += utf_char2bytes(c, &mut res[ri..]) as usize;
            if ri + MB_MAXBYTES > MAXWLEN {
                break;
            }
            prevc = c;
        }
    }
    res[ri] = 0;
}
fn spell_soundfold_wsal(slang: &Slang, inword: &[u8], res: &mut [u8; MAXWLEN]) {
    let mut word: [i32; MAXWLEN] = [0; MAXWLEN];
    let mut did_white = false;
    let mut wordlen: usize = 0;
    let mut rem = crate::memory::bytes_until_nul(inword);
    while !rem.is_empty() {
        let cur = rem;
        let mut c = mb_cptr2char_adv(&mut rem);
        if slang.sl_rem_accents {
            if utf_class(c) == 0 {
                if did_white {
                    continue;
                }
                c = b' ' as i32;
                did_white = true;
            } else {
                did_white = false;
                if !spell_iswordp_nmw_slice(cur, &curwin()) {
                    continue;
                }
            }
        }
        if wordlen < MAXWLEN - 1 {
            word[wordlen] = c;
            wordlen += 1;
        }
    }
    word[wordlen] = 0;
    let smp = &slang.sl_sal;
    let sl_sal_len = smp.len() as i32;
    let mut wres: [i32; MAXWLEN] = [0; MAXWLEN];
    let mut k: usize = 0;
    let mut p0: i32 = -333;
    let mut i: usize = 0;
    let mut reslen: usize = 0;
    let mut z: i32 = 0;
    while word[i] != 0 {
        let mut c = word[i];
        let mut n = slang.sl_sal_first[(c & 0xff) as usize];
        let mut z0: i32 = 0;
        if n >= 0 {
            while n < sl_sal_len {
                let cur_n = n as usize;
                let ws = &smp[cur_n].sm_lead_w;
                if (ws[0] & 0xff) != (c & 0xff) || ws[0] == 0 {
                    break;
                }
                n += 1;
                if c != ws[0] {
                    continue;
                }
                k = smp[cur_n].sm_leadlen as usize;
                if k > 1 && word[i + 1..i + k] != ws[1..k] {
                    continue;
                }
                let pf = &smp[cur_n].sm_oneof_w;
                if !pf.is_empty() {
                    let target = word[i + k];
                    if !pf.iter().take_while(|&&ch| ch != 0).any(|&ch| ch == target) {
                        continue;
                    }
                    k += 1;
                }
                let mut sr_rem = smp[cur_n].sm_rules.as_bytes();
                let mut pri: i32 = 5;
                p0 = sr_rem.first().copied().unwrap_or(0) as i32;
                let mut k0 = k;
                while sr_rem.first() == Some(&b'-') && k > 1 {
                    k -= 1;
                    sr_rem = &sr_rem[1..];
                }
                if let Some(rest) = sr_rem.strip_prefix(b"<") {
                    sr_rem = rest;
                }
                if let Some((&d, rest)) = sr_rem.split_first()
                    && d.is_ascii_digit()
                {
                    pri = (d - b'0') as i32;
                    sr_rem = rest;
                }
                if sr_rem.starts_with(b"^^") {
                    sr_rem = &sr_rem[1..];
                }
                if sr_rem.is_empty()
                    || (sr_rem.first() == Some(&b'^')
                        && (i == 0
                            || !(word[i - 1] == b' ' as i32
                                || spell_iswordp_w(&word[i - 1..], &curwin())))
                        && (sr_rem.get(1) != Some(&b'$')
                            || !spell_iswordp_w(&word[i + k0..], &curwin())))
                    || (sr_rem.first() == Some(&b'$')
                        && i > 0
                        && spell_iswordp_w(&word[i - 1..], &curwin())
                        && !spell_iswordp_w(&word[i + k0..], &curwin()))
                {
                    let c0 = word[i + k - 1];
                    let mut n0 = slang.sl_sal_first[(c0 & 0xff) as usize];
                    if slang.sl_followup
                        && k > 1
                        && n0 >= 0
                        && p0 != b'-' as i32
                        && word[i + k] != 0
                    {
                        while (smp[n0 as usize].sm_lead_w[0] & 0xff) == (c0 & 0xff) {
                            let cur_n0 = n0 as usize;
                            let ws0 = &smp[cur_n0].sm_lead_w;
                            if c0 != ws0[0] {
                                n0 += 1;
                                continue;
                            }
                            k0 = smp[cur_n0].sm_leadlen as usize;
                            if k0 > 1 && word[i + k..i + k + k0 - 1] != ws0[1..k0] {
                                n0 += 1;
                                continue;
                            }
                            k0 += k - 1;
                            let pf0 = &smp[cur_n0].sm_oneof_w;
                            if !pf0.is_empty() {
                                let target = word[i + k0];
                                if !pf0
                                    .iter()
                                    .take_while(|&&ch| ch != 0)
                                    .any(|&ch| ch == target)
                                {
                                    n0 += 1;
                                    continue;
                                }
                                k0 += 1;
                            }
                            p0 = 5;
                            let mut sr0 = smp[cur_n0].sm_rules.as_bytes();
                            while let Some(rest) = sr0.strip_prefix(b"-") {
                                sr0 = rest;
                            }
                            if let Some(rest) = sr0.strip_prefix(b"<") {
                                sr0 = rest;
                            }
                            if let Some((&d, rest)) = sr0.split_first()
                                && d.is_ascii_digit()
                            {
                                p0 = (d - b'0') as i32;
                                sr0 = rest;
                            }
                            if sr0.is_empty()
                                || (sr0.first() == Some(&b'$')
                                    && !spell_iswordp_w(&word[i + k0..], &curwin()))
                            {
                                if k0 == k || p0 < pri {
                                    n0 += 1;
                                    continue;
                                }
                                break;
                            }
                            n0 += 1;
                        }
                        if p0 >= pri && (smp[n0 as usize].sm_lead_w[0] & 0xff) == (c0 & 0xff) {
                            continue;
                        }
                    }
                    let to_w = &smp[cur_n].sm_to_w;
                    let sr_bytes = smp[cur_n].sm_rules.as_bytes();
                    p0 = i32::from(sr_bytes.contains(&b'<'));
                    if p0 == 1 && z == 0 {
                        let first_to = to_w.first().copied().unwrap_or(0);
                        if reslen > 0
                            && first_to != 0
                            && (wres[reslen - 1] == c || wres[reslen - 1] == first_to)
                        {
                            reslen -= 1;
                        }
                        z0 = 1;
                        z = 1;
                        k0 = 0;
                        for &ch in to_w.iter().take_while(|&&ch| ch != 0) {
                            if word[i + k0] == 0 {
                                break;
                            }
                            word[i + k0] = ch;
                            k0 += 1;
                        }
                        if k > k0 {
                            word.copy_within(i + k..=wordlen, i + k0);
                        }
                        c = word[i];
                    } else {
                        i += k - 1;
                        z = 0;
                        let mut to_idx = 0;
                        while to_idx + 1 < to_w.len()
                            && to_w[to_idx] != 0
                            && to_w[to_idx + 1] != 0
                            && reslen < MAXWLEN
                        {
                            if reslen == 0 || wres[reslen - 1] != to_w[to_idx] {
                                wres[reslen] = to_w[to_idx];
                                reslen += 1;
                            }
                            to_idx += 1;
                        }
                        c = to_w.get(to_idx).copied().unwrap_or(0);
                        if sr_bytes.windows(2).any(|w| w == b"^^") {
                            if c != 0 && reslen < MAXWLEN {
                                wres[reslen] = c;
                                reslen += 1;
                            }
                            word.copy_within(i + 1..=wordlen, 0);
                            i = 0;
                            z0 = 1;
                        }
                    }
                    break;
                }
            }
        } else if ascii_iswhite(c) {
            c = b' ' as i32;
            k = 1;
        }
        if z0 == 0 {
            if k != 0
                && p0 == 0
                && reslen < MAXWLEN
                && c != 0
                && (!slang.sl_collapse || reslen == 0 || wres[reslen - 1] != c)
            {
                wres[reslen] = c;
                reslen += 1;
            }
            i += 1;
            z = 0;
            k = 0;
        }
    }
    let mut l: usize = 0;
    for &wc in wres.iter().take(reslen) {
        l += utf_char2bytes(wc, &mut res[l..]) as usize;
        if l + MB_MAXBYTES > MAXWLEN {
            break;
        }
    }
    res[l] = 0;
}
pub fn ex_spellinfo(_eap: &mut Exarg) {
    if no_spell_checking(&curwin()) {
        return;
    }
    msg_ext_set_kind(c"list_cmd");
    msg_start();
    let w_s = curwin().w_s_ptr();
    let len = w_s.b_langp.borrow().len();
    let mut lpi: usize = 0;
    while lpi < len && !input_state().got_int.get() {
        let lp = w_s.b_langp.borrow()[lpi];
        let slang = lp.slang();
        msg_puts(c"file: ");
        msg_puts(slang.sl_fname.as_deref().unwrap_or(c""));
        let sl_info = slang.sl_info.clone();
        if lpi < len || sl_info.is_some() {
            msg_putchar(b'\n' as i32);
        }
        if let Some(ref info) = sl_info {
            msg_puts(info);
            if lpi + 1 < len {
                msg_putchar(b'\n' as i32);
            }
        }
        lpi += 1;
    }
    msg_end();
}
pub fn ex_spelldump(eap: &mut Exarg) {
    if no_spell_checking(&curwin()) {
        return;
    }
    let spl = get_option_value(K_OPT_SPELLLANG, OPT_LOCAL);
    do_cmdline_cmd(b"new");
    set_option_value_give_err(K_OPT_SPELL, boolean_obj(true), OPT_LOCAL);
    set_option_value_give_err(K_OPT_SPELLLANG, spl.clone(), OPT_LOCAL);
    optval_free(spl);
    if !buf_is_empty(&curbuf()) {
        return;
    }
    spell_dump_compl(None, 0, None, if eap.forceit { DUMPFLAG_COUNT } else { 0 });
    if curbuf().b_ml.ml_line_count.get() > 1 {
        let _ = ml_delete(curbuf().b_ml.ml_line_count.get());
    }
    redraw_later(Some(&crate::globals::curwin()), UPD_NOT_VALID);
}
pub fn spell_dump_compl(
    pat: Option<&std::ffi::CStr>,
    ic: i32,
    mut dir: Option<&mut Direction>,
    dumpflags_arg: i32,
) {
    let mut arridx: [Idx; MAXWLEN] = [0; MAXWLEN];
    let mut curi: [i32; MAXWLEN] = [0; MAXWLEN];
    let mut word: [u8; MAXWLEN] = [0; MAXWLEN];
    let mut lnum: Linenr = 0;
    let mut region_names: Option<[u8; MAXREGIONS * 2 + 1]> = None;
    let mut do_region = true;
    let mut dumpflags = dumpflags_arg;
    if let Some(pat_cstr) = pat {
        if ic != 0 {
            dumpflags |= DUMPFLAG_ICASE;
        } else {
            let pat_bytes = pat_cstr.to_bytes();
            let n = captype(pat_bytes);
            if n == WF_ONECAP {
                dumpflags |= DUMPFLAG_ONECAP;
            } else if n == WF_ALLCAP && pat_bytes.len() > utfc_slice2len(pat_bytes) {
                dumpflags |= DUMPFLAG_ALLCAP;
            }
        }
    }
    let w_s = curwin().w_s_ptr();
    for lp in &*w_s.b_langp.borrow() {
        let slang = lp.slang();
        if slang.sl_regions[0] != 0 {
            let p_bytes = crate::memory::bytes_until_nul(&slang.sl_regions);
            if let Some(ref rn) = region_names {
                if crate::memory::bytes_until_nul(rn) != p_bytes {
                    do_region = false;
                    break;
                }
            } else {
                region_names = Some(slang.sl_regions);
            }
        }
    }
    if do_region
        && let Some(ref rn) = region_names
        && pat.is_none()
    {
        let mut iobuff = [0u8; IOSIZE];
        format_to_buf!(
            &mut iobuff,
            c"/regions=%s",
            crate::memory::bytes_as_cstr(rn),
        );
        let _ = ml_append(lnum, &iobuff, 0, false);
        lnum += 1;
    } else {
        do_region = false;
    }
    let langps = w_s.b_langp.borrow().clone();
    for lp in &langps {
        let slang = lp.slang();
        if slang.sl_fbyts.is_empty() {
            continue;
        }
        if pat.is_none() {
            let mut iobuff = [0u8; IOSIZE];
            format_to_buf!(
                &mut iobuff,
                c"# file: %s",
                slang.sl_fname.as_deref().unwrap_or(c""),
            );
            let _ = ml_append(lnum, &iobuff, 0, false);
            lnum += 1;
        }
        let patlen: isize = if let Some(pat_cstr) = pat
            && slang.sl_pbyts.is_empty()
        {
            pat_cstr.to_bytes().len() as isize
        } else {
            -1
        };
        for round in 1..=2 {
            let (byts, idxs): (&[u8], &[Idx]) = if round == 1 {
                dumpflags &= !DUMPFLAG_KEEPCASE;
                if slang.sl_fbyts.is_empty() {
                    continue;
                }
                (&slang.sl_fbyts, &slang.sl_fidxs)
            } else {
                dumpflags |= DUMPFLAG_KEEPCASE;
                if slang.sl_kbyts.is_empty() {
                    continue;
                }
                (&slang.sl_kbyts, &slang.sl_kidxs)
            };
            let mut depth: isize = 0;
            arridx[0] = 0;
            curi[0] = 1;
            while depth >= 0
                && !input_state().got_int.get()
                && (pat.is_none() || !ins_compl_interrupted())
            {
                let udepth = depth as usize;
                if curi[udepth] > i32::from(byts[arridx[udepth] as usize]) {
                    depth -= 1;
                    fast_breakcheck();
                    ins_compl_check_keys(50, false);
                } else {
                    let n = arridx[udepth] + curi[udepth];
                    curi[udepth] += 1;
                    let mut c = i32::from(byts[n as usize]);
                    if c == 0 || udepth >= MAXWLEN - 1 {
                        let mut flags = idxs[n as usize];
                        if (round == 2 || (flags & WF_KEEPCAP) == 0)
                            && (flags & WF_NEEDCOMP) == 0
                            && (do_region
                                || (flags & WF_REGION) == 0
                                || (((flags as u32) >> 16) & (lp.lp_region as u32)) != 0)
                        {
                            word[udepth] = 0;
                            if !do_region {
                                flags &= !WF_REGION;
                            }
                            c = ((flags as u32) >> 24) as i32;
                            if c == 0 || curi[udepth] == 2 {
                                dump_word(
                                    &slang,
                                    crate::memory::bytes_as_cstr(&word),
                                    pat,
                                    (dir.is_some()).then(|| dir.as_deref_mut().unwrap()),
                                    dumpflags,
                                    flags,
                                    lnum,
                                );
                                if pat.is_none() {
                                    lnum += 1;
                                }
                            }
                            if c != 0 {
                                lnum = dump_prefixes(
                                    &slang,
                                    crate::memory::bytes_as_cstr(&word),
                                    pat,
                                    (dir.is_some()).then(|| dir.as_deref_mut().unwrap()),
                                    dumpflags,
                                    flags,
                                    lnum,
                                );
                            }
                        }
                    } else {
                        word[udepth] = c as u8;
                        depth += 1;
                        arridx[depth as usize] = idxs[n as usize];
                        curi[depth as usize] = 1;
                        if depth <= patlen
                            && let Some(pat_cstr) = pat
                            && mb_strnicmp(
                                crate::memory::bytes_until_nul(&word),
                                pat_cstr.to_bytes(),
                                depth as usize,
                            ) != 0
                        {
                            depth -= 1;
                        }
                    }
                }
            }
        }
    }
}
fn dump_word(
    slang: &Slang,
    word_cstr: &std::ffi::CStr,
    pat: Option<&std::ffi::CStr>,
    mut dir: Option<&mut Direction>,
    dumpflags: i32,
    wordflags: i32,
    lnum: Linenr,
) {
    let mut keepcap = false;
    let mut cword: [u8; MAXWLEN] = [0; MAXWLEN];
    let mut badword: [u8; MAXWLEN + 10] = [0; MAXWLEN + 10];
    let mut flags = wordflags;
    if (dumpflags & DUMPFLAG_ONECAP) != 0 {
        flags |= WF_ONECAP;
    }
    if (dumpflags & DUMPFLAG_ALLCAP) != 0 {
        flags |= WF_ALLCAP;
    }
    let word_bytes = word_cstr.to_bytes();
    let tw_cstr = if (dumpflags & DUMPFLAG_KEEPCASE) == 0 && (flags & WF_CAPMASK) != 0 {
        make_case_word(word_bytes, &mut cword, flags);
        crate::memory::bytes_as_cstr(&cword)
    } else {
        if (dumpflags & DUMPFLAG_KEEPCASE) != 0
            && ((captype(word_bytes) & WF_KEEPCAP) == 0 || (flags & WF_FIXCAP) != 0)
        {
            keepcap = true;
        }
        word_cstr
    };
    let mut p_cstr = tw_cstr;
    if let Some(pat_cstr) = pat {
        let pat_bytes = pat_cstr.to_bytes();
        let p_bytes = p_cstr.to_bytes();
        if (if (dumpflags & DUMPFLAG_ICASE) != 0 {
            mb_strnicmp(p_bytes, pat_bytes, pat_bytes.len()) == 0
        } else {
            p_bytes.starts_with(pat_bytes)
        }) && ins_compl_add_infercase(
            p_bytes,
            p_bytes.len() as i32,
            opt_vars().p_ic.get(),
            None,
            *dir.as_deref_mut().unwrap(),
            false,
            0,
        ) == Some(true)
        {
            *dir.unwrap() = FORWARD;
        }
    } else {
        if (flags & (WF_BANNED | WF_RARE | WF_REGION)) != 0 || keepcap {
            let p_bytes = p_cstr.to_bytes();
            badword[..p_bytes.len()].copy_from_slice(p_bytes);
            let mut bw_len = p_bytes.len();
            badword[bw_len] = b'/';
            bw_len += 1;
            if keepcap {
                badword[bw_len] = b'=';
                bw_len += 1;
            }
            if (flags & WF_BANNED) != 0 {
                badword[bw_len] = b'!';
                bw_len += 1;
            } else if (flags & WF_RARE) != 0 {
                badword[bw_len] = b'?';
                bw_len += 1;
            }
            badword[bw_len] = 0;
            if (flags & WF_REGION) != 0 {
                for i in 0..7 {
                    if (flags & (0x10000 << i)) != 0 {
                        let badword_len = crate::memory::bytes_until_nul(&badword).len();
                        format_to_buf!(&mut badword[badword_len..], c"%d", i + 1,);
                    }
                }
            }
            p_cstr = crate::memory::bytes_as_cstr(&badword);
        }
        let iob_owned: std::ffi::CString;
        if (dumpflags & DUMPFLAG_COUNT) != 0
            && let Some(&wc_count) = slang.sl_wordcount.borrow().get(tw_cstr.to_bytes())
        {
            let mut iobuff = [0u8; IOSIZE];
            format_to_buf!(&mut iobuff, c"%s\t%d", tw_cstr, wc_count as i32,);
            iob_owned = crate::memory::cstring_until_nul(&iobuff);
            p_cstr = &iob_owned;
        }
        let _ = ml_append(lnum, p_cstr.to_bytes(), 0, false);
    }
}
fn dump_prefixes(
    slang: &Slang,
    word: &std::ffi::CStr,
    pat: Option<&std::ffi::CStr>,
    mut dir: Option<&mut Direction>,
    dumpflags: i32,
    flags: i32,
    startlnum: Linenr,
) -> Linenr {
    let mut arridx: [Idx; MAXWLEN] = [0; MAXWLEN];
    let mut curi: [i32; MAXWLEN] = [0; MAXWLEN];
    let mut prefix: [u8; MAXWLEN] = [0; MAXWLEN];
    let mut word_up: [u8; MAXWLEN] = [0; MAXWLEN];
    let mut has_word_up = false;
    let mut lnum = startlnum;
    let mut c = utf_ptr2char(word);
    if spell_toupper(c) != c {
        onecap_copy(word.to_bytes(), &mut word_up, true);
        has_word_up = true;
    }
    if !slang.sl_pbyts.is_empty() {
        let byts: &[u8] = &slang.sl_pbyts;
        let idxs: &[Idx] = &slang.sl_pidxs;
        let mut depth: isize = 0;
        arridx[0] = 0;
        curi[0] = 1;
        while depth >= 0 && !input_state().got_int.get() {
            let udepth = depth as usize;
            let mut n = arridx[udepth];
            let len = i32::from(byts[n as usize]);
            if curi[udepth] > len {
                depth -= 1;
                fast_breakcheck();
            } else {
                n += curi[udepth];
                curi[udepth] += 1;
                c = i32::from(byts[n as usize]);
                if c == 0 {
                    let mut i: i32 = 1;
                    while i < len {
                        if byts[(n + i) as usize] != 0 {
                            break;
                        }
                        i += 1;
                    }
                    curi[udepth] += i - 1;
                    c = valid_word_prefix(i, n, flags, word, slang, false);
                    if c != 0 {
                        crate::memory::copy_bytes_to_c_buf(&mut prefix[udepth..], word.to_bytes());
                        dump_word(
                            slang,
                            crate::memory::bytes_as_cstr(&prefix),
                            pat,
                            (dir.is_some()).then(|| dir.as_deref_mut().unwrap()),
                            dumpflags,
                            if (c & WF_RAREPFX) != 0 {
                                flags | WF_RARE
                            } else {
                                flags
                            },
                            lnum,
                        );
                        if lnum != 0 {
                            lnum += 1;
                        }
                    }
                    if has_word_up {
                        c = valid_word_prefix(
                            i,
                            n,
                            flags,
                            crate::memory::bytes_as_cstr(&word_up),
                            slang,
                            true,
                        );
                        if c != 0 {
                            crate::memory::copy_bytes_to_c_buf(&mut prefix[udepth..], &word_up);
                            dump_word(
                                slang,
                                crate::memory::bytes_as_cstr(&prefix),
                                pat,
                                (dir.is_some()).then(|| dir.as_deref_mut().unwrap()),
                                dumpflags,
                                if (c & WF_RAREPFX) != 0 {
                                    flags | WF_RARE
                                } else {
                                    flags
                                },
                                lnum,
                            );
                            if lnum != 0 {
                                lnum += 1;
                            }
                        }
                    }
                } else if udepth < MAXWLEN - 1 {
                    prefix[udepth] = c as u8;
                    depth += 1;
                    arridx[depth as usize] = idxs[n as usize];
                    curi[depth as usize] = 1;
                }
            }
        }
    }
    lnum
}
pub fn spell_to_word_end(start: &[u8], win: &WinInfoInfo) -> usize {
    let bytes = crate::memory::bytes_until_nul(start);
    let mut idx = 0;
    while idx < bytes.len() && spell_iswordp(&bytes[idx..], win) {
        idx += utfc_slice2len(&bytes[idx..]).max(1).min(bytes.len() - idx);
    }
    idx
}
pub fn spell_word_start(startcol: i32) -> i32 {
    if no_spell_checking(&curwin()) {
        return startcol;
    }
    let line_bytes = get_cursor_line_slice();
    let mut p_idx = (startcol as usize).min(line_bytes.len());
    while p_idx > 0 {
        crate::mbyte::mb_idx_back(&line_bytes, &mut p_idx);
        if spell_iswordp_nmw(&line_bytes[p_idx..], &curwin()) {
            break;
        }
    }
    let mut col: i32 = 0;
    while p_idx > 0 {
        col = p_idx as i32;
        crate::mbyte::mb_idx_back(&line_bytes, &mut p_idx);
        if !spell_iswordp(&line_bytes[p_idx..], &curwin()) {
            break;
        }
        col = 0;
    }
    col
}
pub fn spell_expand_check_cap(col: Colnr) {
    with_spell_priv(|s| {
        s.spell_expand_need_cap
            .set(check_need_cap(&curwin(), curwin().w_cursor.get().lnum, col))
    });
}
pub fn expand_spelling(_lnum: Linenr, pat: &std::ffi::CStr, matches: &mut Vec<std::ffi::CString>) {
    *matches = spell_suggest_list(
        pat,
        100,
        with_spell_priv(|s| s.spell_expand_need_cap.get()),
        true,
    );
}
pub fn valid_spelllang(val: &std::ffi::CStr) -> bool {
    valid_name(val.to_bytes(), b".-_,@")
}
pub fn valid_spellfile(val: &std::ffi::CStr) -> bool {
    let mut spf_name: [u8; MAXPATHL] = [0; MAXPATHL];
    let mut spf = val.to_bytes();
    while !spf.is_empty() {
        let l = copy_option_part(&mut spf, &mut spf_name, c",");
        if !(4..(MAXPATHL - 4)).contains(&l) || &spf_name[l - 4..l] != b".add" {
            return false;
        }
        #[cfg(windows)]
        {
            path_to_slash(&mut spf_name);
        }
        for &s_byte in crate::memory::bytes_until_nul(&spf_name) {
            if !vim_is_fname_char(s_byte as i32) {
                return false;
            }
        }
    }
    true
}
pub fn did_set_spell_option() -> Option<&'static std::ffi::CStr> {
    let mut errmsg = None;
    for wp in for_all_windows_ptr() {
        if wp.w_buffer.get() == workspace_state().curbuf.get() && wp.w_onebuf_opt.wo_spell.get() {
            errmsg = parse_spelllang(&wp);
            break;
        }
    }
    errmsg
}
pub fn compile_cap_prog(
    value: &std::ffi::CStr,
    prog: &mut Option<Box<Regprog>>,
) -> Option<&'static std::ffi::CStr> {
    let mut rp: Option<Box<Regprog>> = None;
    if !value.to_bytes().is_empty() {
        let re = concat_str(b"^", value.to_bytes());
        rp = crate::regexp::vim_regcomp_box(re.as_bytes(), RE_MAGIC);
        if rp.is_none() {
            return Some(E_INVARG);
        }
    }
    *prog = rp;
    None
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn byte_in_str_and_spell_valid_case_work() {
        assert!(byte_in_str(Some(c"abc"), b'b' as i32));
        assert!(!byte_in_str(Some(c"abc"), b'z' as i32));
        assert!(!byte_in_str(None, b'a' as i32));
        assert!(spell_valid_case(WF_ALLCAP, 0));
        assert!(!spell_valid_case(WF_ALLCAP, WF_KEEPCAP | WF_FIXCAP));
        assert!(spell_valid_case(WF_ONECAP, WF_ONECAP));
        assert!(!spell_valid_case(0, WF_ONECAP));
    }
}
