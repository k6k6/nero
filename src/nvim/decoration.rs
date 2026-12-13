//! Buffer decorations, virtual text/lines, and sign/highlight range state (`src/nvim/decoration.c`).
#![forbid(unsafe_code)]

use crate::api::extmark::{ns_in_win, virt_text_to_array};
use crate::api::private::helpers::{array_obj, boolean_obj, cstr_as_obj, integer_obj, string_obj};
use crate::api::private::validate::Array;
use crate::api::private::validate::NvimString;
use crate::api::private::validate::{DictBuilder, Object};
use crate::api::ui::MAX_SCHAR_SIZE;
use crate::buffer::{FileBuf, buf_meta_total};
use crate::change::changed_lines_invalidate_buf;
use crate::cursor::{Colnr, Lpos};
use crate::decoration_provider::decor_providers_invoke_conceal;
use crate::drawscreen::{conceal_cursor_line, redraw_buf_line_later, redraw_buf_range_later};
use crate::extmark::{K_FALSE, K_NONE, K_TRUE, TriState, extmark_set};
use crate::fold::{has_any_folding, has_folding};
use crate::globals::*;
use crate::grid::{
    Schar, schar_from_ascii, schar_from_char, schar_get_bytes, schar_get_first_codepoint,
    schar_high,
};
use crate::highlight::{hl_add_url, hl_combine_attr};
use crate::highlight_group::{syn_id2attr, syn_id2name_string};
use crate::indent::tabstop_padding;
use crate::marktree::{
    DECOR_HIGHLIGHT_INLINE_INIT, DecorHighlightInline, DecorInlineData, K_MTMETA_CONCEAL,
    K_MTMETA_CONCEAL_LINES, K_MTMETA_COUNT, K_MTMETA_LINES, K_MTMETA_SIGN_TEXT,
    MT_FLAG_DECOR_CONCEAL, MT_FLAG_DECOR_CONCEAL_LINES, MT_FLAG_DECOR_EXT, MT_FLAG_DECOR_HL,
    MT_FLAG_DECOR_SIGNTEXT, MTKey, MTPair, MarkTreeIter, marktree_get_altpos, marktree_itr_current,
    marktree_itr_get, marktree_itr_get_filter, marktree_itr_get_overlap, marktree_itr_next,
    marktree_itr_next_filter, marktree_itr_step_out_filter, marktree_itr_step_overlap, mt_decor,
    mt_decor_any, mt_decor_sign, mt_end, mt_invalid,
};
use crate::mbyte::{utf_ptr2cells, utfc_slice2len};
use crate::r#move::{changed_window_setting, win_col_off};
use crate::msgpack_rpc::packer::Integer;
use crate::regexp::MAXCOL;
use crate::sign::{buf_has_signs, describe_sign_text};
use crate::window::WinInfoInfo;
use std::cmp::Ordering;
use std::ffi::CStr;

pub type NS = crate::msgpack_rpc::packer::ObjHandle;
pub type HLGroupID = Integer;
pub type DecorPriority = u16;
pub type DecorPriorityInternal = u32;
pub type VirtTextPos = i32;
pub type VirtLineOverflow = i32;

pub(crate) const DECOR_ID_INVALID: u32 = u32::MAX;
pub(crate) const K_HL_MODE_UNKNOWN: u8 = 0;
pub(crate) const K_VPOS_END_OF_LINE: VirtTextPos = 0;
pub(crate) const K_VPOS_END_OF_LINE_RIGHT_ALIGN: VirtTextPos = 1;
pub(crate) const K_VPOS_INLINE: VirtTextPos = 2;
pub(crate) const K_VPOS_OVERLAY: VirtTextPos = 3;
pub(crate) const K_VPOS_RIGHT_ALIGN: VirtTextPos = 4;
pub(crate) const K_VPOS_WIN_COL: VirtTextPos = 5;

pub(crate) const K_VLLEFTCOL: i32 = 1;

pub(crate) const K_VLOVERFLOW_TRUNC: VirtLineOverflow = 0;
pub(crate) const K_VLOVERFLOW_SCROLL: VirtLineOverflow = 1;
pub(crate) const K_VLOVERFLOW_WRAP: VirtLineOverflow = 2;
pub(crate) const K_VLOVERFLOW_AUTO: VirtLineOverflow = 3;

pub(crate) const K_SHIS_SIGN: u16 = 1;
pub(crate) const K_SHHL_EOL: u16 = 2;
pub(crate) const K_SHUIWATCHED: u16 = 4;
pub(crate) const K_SHUIWATCHED_OVERLAY: u16 = 8;
pub(crate) const K_SHSPELL_ON: u16 = 16;
pub(crate) const K_SHSPELL_OFF: u16 = 32;
pub(crate) const K_SHCONCEAL: u16 = 64;
pub(crate) const K_SHCONCEAL_LINES: u16 = 128;
pub(crate) const K_SHCONCEAL_OFF: u16 = 256;
pub(crate) const K_SHCONCEAL_CONT: u16 = 512;

pub(crate) const K_VTIS_LINES: u8 = 1;
pub(crate) const K_VTHIDE: u8 = 2;
pub(crate) const K_VTLINES_ABOVE: u8 = 4;
pub(crate) const K_VTREPEAT_LINEBREAK: u8 = 8;

#[derive(Clone)]
pub struct DecorSignHighlight {
    pub flags: u16,
    pub priority: DecorPriority,
    pub hl_id: i32,
    pub text: [u32; 2],
    pub sign_name: Option<std::ffi::CString>,
    pub sign_add_id: i32,
    pub number_hl_id: i32,
    pub line_hl_id: i32,
    pub cursorline_hl_id: i32,
    pub next: u32,
    pub url: Option<std::ffi::CString>,
}

pub const DECOR_SIGN_HIGHLIGHT_INIT: DecorSignHighlight = DecorSignHighlight {
    flags: 0,
    priority: crate::marktree::DECOR_PRIORITY_BASE,
    hl_id: 0,
    text: [0, 0],
    sign_name: None,
    sign_add_id: 0,
    number_hl_id: 0,
    line_hl_id: 0,
    cursorline_hl_id: 0,
    next: DECOR_ID_INVALID,
    url: None,
};

#[derive(Clone, Copy)]
pub struct DecorRangeUI {
    pub ns_id: u32,
    pub mark_id: u32,
    pub pos: VirtTextPos,
}

#[repr(transparent)]
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DecorVirtId(pub u32);

impl DecorVirtId {
    pub const NULL: Self = Self(DECOR_ID_INVALID);

    #[inline]
    pub const fn is_null(self) -> bool {
        self.0 == DECOR_ID_INVALID
    }

    #[inline]
    pub fn with_vt<R>(self, f: impl FnOnce(&DecorVirtText) -> R) -> Option<R> {
        if self.is_null() {
            return None;
        }
        VIRT_ITEMS.with(|cell| cell.borrow().get(self.0 as usize).map(f))
    }

    #[inline]
    pub fn with_vt_mut<R>(self, f: impl FnOnce(&mut DecorVirtText) -> R) -> Option<R> {
        if self.is_null() {
            return None;
        }
        VIRT_ITEMS.with(|cell| cell.borrow_mut().get_mut(self.0 as usize).map(f))
    }
}

impl Default for DecorVirtId {
    #[inline]
    fn default() -> Self {
        Self::NULL
    }
}

#[derive(Clone)]
pub enum DecorRangeData {
    Sh(DecorSignHighlight),
    Vt(DecorVirtId),
    VirtLines(DecorVirtId),
    Ui(DecorRangeUI),
}

impl DecorRangeData {
    #[inline]
    pub const fn is_sh(&self) -> bool {
        matches!(self, Self::Sh(_))
    }

    #[inline]
    pub const fn is_vt(&self) -> bool {
        matches!(self, Self::Vt(_))
    }

    #[inline]
    pub const fn is_ui(&self) -> bool {
        matches!(self, Self::Ui(_))
    }

    #[inline]
    pub const fn sh(&self) -> &DecorSignHighlight {
        match self {
            Self::Sh(sh) => sh,
            _ => unreachable!(),
        }
    }

    #[inline]
    pub fn with_vt<R>(&self, f: impl FnOnce(&DecorVirtText) -> R) -> Option<R> {
        match *self {
            Self::Vt(vt) | Self::VirtLines(vt) => vt.with_vt(f),
            _ => None,
        }
    }

    #[inline]
    pub const fn ui(&self) -> DecorRangeUI {
        match self {
            Self::Ui(ui) => *ui,
            _ => unreachable!(),
        }
    }
}

pub struct DecorRange {
    pub start_row: i32,
    pub start_col: i32,
    pub end_row: i32,
    pub end_col: i32,
    pub ordering: i32,
    pub priority_internal: u32,
    pub owned: bool,
    pub data: DecorRangeData,
    pub attr_id: i32,
    pub draw_col: i32,
}

impl Drop for DecorRange {
    fn drop(&mut self) {
        if self.owned
            && let DecorRangeData::Vt(vt) | DecorRangeData::VirtLines(vt) = self.data
        {
            decor_free_vt(vt);
        }
    }
}

pub enum DecorRangeSlot {
    Occupied(DecorRange),
    Free(i32),
}

impl DecorRangeSlot {
    #[inline]
    pub const fn range(&self) -> &DecorRange {
        match self {
            Self::Occupied(r) => r,
            Self::Free(_) => unreachable!(),
        }
    }

    #[inline]
    pub fn range_mut(&mut self) -> &mut DecorRange {
        match self {
            Self::Occupied(r) => r,
            Self::Free(_) => unreachable!(),
        }
    }

    #[inline]
    pub const fn next_free_i(&self) -> i32 {
        match self {
            Self::Free(i) => *i,
            Self::Occupied(_) => unreachable!(),
        }
    }
}

pub struct DecorState {
    pub itr: MarkTreeIter,
    pub slots: Vec<DecorRangeSlot>,
    pub ranges_i: Vec<i32>,
    pub current_end: i32,
    pub future_begin: i32,
    pub free_slot_i: i32,
    pub new_range_ordering: i32,
    pub win: crate::globals::WinPtr,
    pub top_row: i32,
    pub row: i32,
    pub col_last: i32,
    pub current: i32,
    pub current_hl_eol: i32,
    pub eol_col: i32,
    pub conceal: i32,
    pub conceal_char: u32,
    pub conceal_attr: i32,
    pub conceal_slot_i: i32,
    pub spell: i32,
    pub running_decor_provider: bool,
    pub itr_valid: bool,
    pub conceal_only: bool,
}

impl DecorState {
    pub const fn new() -> Self {
        Self {
            itr: MarkTreeIter::new(),
            slots: Vec::new(),
            ranges_i: Vec::new(),
            current_end: 0,
            future_begin: 0,
            free_slot_i: 0,
            new_range_ordering: 0,
            win: crate::globals::WinPtr::NULL,
            top_row: 0,
            row: 0,
            col_last: 0,
            current: 0,
            current_hl_eol: 0,
            eol_col: 0,
            conceal: 0,
            conceal_char: 0,
            conceal_attr: 0,
            conceal_slot_i: 0,
            spell: 0,
            running_decor_provider: false,
            itr_valid: false,
            conceal_only: false,
        }
    }
}

#[derive(Clone, Copy)]
pub struct DecorInline {
    pub data: DecorInlineData,
}

impl DecorInline {
    #[inline]
    pub const fn is_ext(&self) -> bool {
        matches!(self.data, DecorInlineData::Ext(_))
    }
}

#[derive(Clone)]
pub struct VirtTextChunk {
    pub text: Option<std::rc::Rc<CStr>>,
    pub hl_id: i32,
}

pub type VirtText = Vec<VirtTextChunk>;

#[derive(Clone)]
pub struct VirtLine {
    pub line: std::rc::Rc<VirtText>,
    pub flags: i32,
    pub overflow: VirtLineOverflow,
}

pub type VirtLines = Vec<VirtLine>;

#[derive(Clone)]
pub enum DecorVirtTextData {
    VirtText(VirtText),
    VirtLines(VirtLines),
}

impl DecorVirtTextData {
    pub const fn empty() -> Self {
        Self::VirtText(Vec::new())
    }

    pub const fn empty_lines() -> Self {
        Self::VirtLines(Vec::new())
    }

    #[inline]
    pub fn virt_text(&self) -> &[VirtTextChunk] {
        match self {
            Self::VirtText(vt) => vt,
            Self::VirtLines(_) => &[],
        }
    }

    #[inline]
    pub fn virt_text_mut(&mut self) -> &mut VirtText {
        if !matches!(self, Self::VirtText(_)) {
            *self = Self::VirtText(Vec::new());
        }
        match self {
            Self::VirtText(vt) => vt,
            Self::VirtLines(_) => unreachable!(),
        }
    }

    #[inline]
    pub fn virt_lines(&self) -> &[VirtLine] {
        match self {
            Self::VirtLines(vl) => vl,
            Self::VirtText(_) => &[],
        }
    }

    #[inline]
    pub fn virt_lines_mut(&mut self) -> &mut VirtLines {
        if !matches!(self, Self::VirtLines(_)) {
            *self = Self::VirtLines(Vec::new());
        }
        match self {
            Self::VirtLines(vl) => vl,
            Self::VirtText(_) => unreachable!(),
        }
    }
}

#[derive(Clone)]
pub struct DecorVirtText {
    pub flags: u8,
    pub hl_mode: u8,
    pub priority: u16,
    pub width: i32,
    pub col: i32,
    pub pos: VirtTextPos,
    pub data: DecorVirtTextData,
    pub next: DecorVirtId,
}

#[inline]
pub fn for_each_virt_text(start: DecorVirtId, mut f: impl FnMut(DecorVirtId, &DecorVirtText)) {
    let mut cur = start;
    while !cur.is_null() {
        let next = VIRT_ITEMS.with(|cell| {
            let items = cell.borrow();
            let vt = &items[cur.0 as usize];
            let next = vt.next;
            f(cur, vt);
            next
        });
        cur = next;
    }
}

#[inline]
pub(crate) fn with_decor_items_mut<R>(f: impl FnOnce(&mut [DecorSignHighlight]) -> R) -> R {
    DECOR_ITEMS.with(|cell| f(&mut cell.borrow_mut()))
}

use crate::extmark::{
    K_EXTMARK_HIGHLIGHT, K_EXTMARK_NONE, K_EXTMARK_SIGN, K_EXTMARK_VIRT_LINES, K_EXTMARK_VIRT_TEXT,
};

pub(crate) const SIGN_WIDTH: usize = 2;
const SIGN_SHOW_MAX: i32 = 9;
pub(crate) const SCL_NUM: i32 = -2;

pub(crate) const K_MTFILTER_SELECT: u32 = u32::MAX;

static SIGN_FILTER: [u32; K_MTMETA_COUNT] = [0, 0, K_MTFILTER_SELECT, K_MTFILTER_SELECT, 0, 0];
static SIGNTEXT_FILTER: [u32; K_MTMETA_COUNT] = [0, 0, 0, K_MTFILTER_SELECT, 0, 0];
static LINES_FILTER: [u32; K_MTMETA_COUNT] = [0, K_MTFILTER_SELECT, 0, 0, 0, 0];

#[derive(Clone, Copy)]
pub struct SignTextAttrs {
    pub text: [Schar; SIGN_WIDTH],
    pub hl_id: i32,
}

#[derive(Clone)]
pub struct SignItem {
    pub sh: DecorSignHighlight,
    pub id: u32,
}

struct DecorationState {
    decor_freelist: std::cell::Cell<u32>,
    virt_freelist: std::cell::Cell<DecorVirtId>,
    to_free_sh: std::cell::Cell<u32>,
    sign_add_id: std::cell::Cell<i32>,
}

impl DecorationState {
    const fn new() -> Self {
        Self {
            decor_freelist: std::cell::Cell::new(u32::MAX),
            virt_freelist: std::cell::Cell::new(DecorVirtId::NULL),
            to_free_sh: std::cell::Cell::new(u32::MAX),
            sign_add_id: std::cell::Cell::new(0),
        }
    }
}

thread_local! {
    static DECOR_MOD_STATE: DecorationState = const { DecorationState::new() };
    static DECOR_ITEMS: std::cell::RefCell<Vec<DecorSignHighlight>> = const {
        std::cell::RefCell::new(Vec::new())
    };
    static VIRT_ITEMS: std::cell::RefCell<Vec<DecorVirtText>> = const {
        std::cell::RefCell::new(Vec::new())
    };
    static TO_FREE_VIRT: std::cell::RefCell<Vec<DecorVirtId>> = const {
        std::cell::RefCell::new(Vec::new())
    };
}

#[inline]
fn mt_decor_virt_id(mark: MTKey) -> DecorVirtId {
    if (mark.flags & MT_FLAG_DECOR_EXT) != 0 {
        mark.decor_data.ext().vt
    } else {
        DecorVirtId::NULL
    }
}

pub fn bufhl_add_hl_pos_offset(
    buf: &FileBuf,
    src_id: i32,
    hl_id: i32,
    pos_start: Lpos,
    pos_end: Lpos,
    offset: Colnr,
) {
    let mut hl_start: Colnr = 0;
    let mut hl_end: Colnr = 0;
    let decor = DecorInline {
        data: DecorInlineData::Hl(DecorHighlightInline {
            hl_id,
            ..DECOR_HIGHLIGHT_INLINE_INIT
        }),
    };

    for lnum in pos_start.lnum..=pos_end.lnum {
        let mut end_off: i32 = 0;
        if pos_start.lnum < lnum && lnum < pos_end.lnum {
            hl_start = (offset - 1).max(0);
            end_off = 1;
            hl_end = 0;
        } else if lnum == pos_start.lnum && lnum < pos_end.lnum {
            hl_start = pos_start.col + offset;
            end_off = 1;
            hl_end = 0;
        } else if pos_start.lnum < lnum && lnum == pos_end.lnum {
            hl_start = (offset - 1).max(0);
            hl_end = pos_end.col + offset;
        } else if pos_start.lnum == lnum && pos_end.lnum == lnum {
            hl_start = pos_start.col + offset;
            hl_end = pos_end.col + offset;
        }

        extmark_set(
            buf,
            src_id as u32,
            None,
            lnum - 1,
            hl_start,
            lnum - 1 + end_off,
            hl_end,
            decor,
            MT_FLAG_DECOR_HL,
            true,
            false,
            true,
            false,
        );
    }
}

pub fn decor_redraw(buf: &FileBuf, row1: i32, row2: i32, col1: i32, decor: DecorInline) {
    if decor.is_ext() {
        for_each_virt_text(decor.data.ext().vt, |_, vt| {
            let below = (vt.flags & K_VTIS_LINES) != 0 && (vt.flags & K_VTLINES_ABOVE) == 0;
            let vt_lnum = row1 + 1 + i32::from(below);
            redraw_buf_line_later(buf, vt_lnum, true);
            if (vt.flags & K_VTIS_LINES) != 0 || vt.pos == K_VPOS_INLINE {
                let vt_col = if (vt.flags & K_VTIS_LINES) != 0 {
                    0
                } else {
                    col1
                };
                changed_lines_invalidate_buf(buf, vt_lnum, vt_col, vt_lnum + 1, 0);
            }
        });

        let mut idx = decor.data.ext().sh_idx;
        while idx != DECOR_ID_INVALID {
            let sh = DECOR_ITEMS.with(|cell| cell.borrow()[idx as usize].clone());
            let next = sh.next;
            decor_redraw_sh(buf, row1, row2, sh);
            idx = next;
        }
    } else {
        decor_redraw_sh(buf, row1, row2, decor_sh_from_inline(decor.data.hl()));
    }
}

pub fn decor_redraw_sh(buf: &FileBuf, row1: i32, row2: i32, sh: DecorSignHighlight) {
    if (sh.hl_id != 0
        || sh.url.is_some()
        || (sh.flags
            & (K_SHIS_SIGN | K_SHSPELL_ON | K_SHSPELL_OFF | K_SHCONCEAL | K_SHCONCEAL_OFF))
            != 0)
        && row2 >= row1
    {
        redraw_buf_range_later(buf, row1 + 1, row2 + 1);
        if (sh.flags & (K_SHCONCEAL | K_SHCONCEAL_OFF)) != 0 {
            changed_lines_invalidate_buf(buf, row1 + 1, 0, row2 + 2, 0);
        }
    }
    if (sh.flags & K_SHCONCEAL_LINES) != 0 {
        for wp in for_all_windows_ptr() {
            if wp.w_buffer.get() == buf {
                changed_window_setting(&wp);
            }
        }
    }
    if (sh.flags & K_SHUIWATCHED) != 0 {
        redraw_buf_line_later(buf, row1 + 1, false);
    }
}

pub fn decor_put_sh(item: DecorSignHighlight) -> u32 {
    DECOR_ITEMS.with(|cell| {
        let mut items = cell.borrow_mut();
        let pos = DECOR_MOD_STATE.with(|s| s.decor_freelist.get());
        if pos != u32::MAX {
            let next_free = items[pos as usize].next;
            DECOR_MOD_STATE.with(|s| s.decor_freelist.set(next_free));
            items[pos as usize] = item;
            pos
        } else {
            let pos = items.len() as u32;
            items.push(item);
            pos
        }
    })
}

pub fn decor_put_vt(mut vt: DecorVirtText, next: DecorVirtId) -> DecorVirtId {
    vt.next = next;
    VIRT_ITEMS.with(|cell| {
        let mut items = cell.borrow_mut();
        let fl = DECOR_MOD_STATE.with(|s| s.virt_freelist.get());
        if !fl.is_null() {
            let next_free = items[fl.0 as usize].next;
            DECOR_MOD_STATE.with(|s| s.virt_freelist.set(next_free));
            items[fl.0 as usize] = vt;
            fl
        } else {
            let pos = items.len() as u32;
            items.push(vt);
            DecorVirtId(pos)
        }
    })
}

fn decor_free_vt(first: DecorVirtId) {
    VIRT_ITEMS.with(|cell| {
        let mut items = cell.borrow_mut();
        let mut cur = first;
        while !cur.is_null() {
            let vt = &mut items[cur.0 as usize];
            let next = vt.next;
            vt.data = DecorVirtTextData::empty();
            vt.flags = 0;
            if next.is_null() {
                vt.next = DECOR_MOD_STATE.with(|s| s.virt_freelist.get());
                DECOR_MOD_STATE.with(|s| s.virt_freelist.set(first));
                break;
            }
            cur = next;
        }
    });
}

pub fn decor_sh_from_inline(item: DecorHighlightInline) -> DecorSignHighlight {
    assert!((item.flags & K_SHIS_SIGN) == 0);
    DecorSignHighlight {
        flags: item.flags,
        priority: item.priority,
        hl_id: item.hl_id,
        text: [item.conceal_char, 0],
        sign_name: None,
        sign_add_id: 0,
        number_hl_id: 0,
        line_hl_id: 0,
        cursorline_hl_id: 0,
        next: DECOR_ID_INVALID,
        url: None,
    }
}

pub fn buf_put_decor(buf: &FileBuf, decor: DecorInline, row: i32, mut row2: i32) {
    if decor.is_ext() && row < buf.b_ml.ml_line_count.get() {
        let mut idx = decor.data.ext().sh_idx;
        row2 = row2.min(buf.b_ml.ml_line_count.get() - 1);
        while idx != DECOR_ID_INVALID {
            let (mut sh, next) = DECOR_ITEMS.with(|cell| {
                let items = cell.borrow();
                let sh = items[idx as usize].clone();
                let next = sh.next;
                (sh, next)
            });
            buf_put_decor_sh(buf, &mut sh, row, row2);
            DECOR_ITEMS.with(|cell| cell.borrow_mut()[idx as usize].sign_add_id = sh.sign_add_id);
            idx = next;
        }
    }
}

fn may_force_numberwidth_recompute(buf: &FileBuf, unplace: bool) {
    for tp in for_all_tabpages_ptr() {
        for wp in win_iter_ptr(if workspace_state().curtab.get() == tp {
            workspace_state().firstwin.get()
        } else {
            tp.tp_firstwin.get()
        }) {
            if wp.w_buffer.get() == buf
                && wp.w_minscwidth.get() == SCL_NUM
                && (wp.w_onebuf_opt.wo_nu.get() || wp.w_onebuf_opt.wo_rnu.get())
                && (unplace || wp.w_nrwidth_width.get() < 2)
            {
                wp.w_nrwidth_line_count.set(0);
            }
        }
    }
}

pub fn buf_put_decor_sh(buf: &FileBuf, sh: &mut DecorSignHighlight, row1: i32, row2: i32) {
    if (sh.flags & K_SHIS_SIGN) != 0 {
        sh.sign_add_id = DECOR_MOD_STATE.with(|s| s.sign_add_id.get());
        DECOR_MOD_STATE.with(|s| s.sign_add_id.set(s.sign_add_id.get() + (1)));
        if sh.text[0] != 0 {
            buf_signcols_count_range(buf, row1, row2, 1, K_FALSE);
            may_force_numberwidth_recompute(buf, false);
        }
    }
}

pub fn buf_decor_remove(
    buf: &FileBuf,
    row1: i32,
    mut row2: i32,
    col1: i32,
    decor: DecorInline,
    free: bool,
) {
    decor_redraw(buf, row1, row2, col1, decor);
    if decor.is_ext() && row1 < buf.b_ml.ml_line_count.get() {
        let mut idx = decor.data.ext().sh_idx;
        row2 = row2.min(buf.b_ml.ml_line_count.get() - 1);
        while idx != DECOR_ID_INVALID {
            let sh = DECOR_ITEMS.with(|cell| cell.borrow()[idx as usize].clone());
            let next = sh.next;
            buf_remove_decor_sh(buf, row1, row2, &sh);
            idx = next;
        }
    }
    if free {
        decor_free(decor);
    }
}

pub fn buf_remove_decor_sh(buf: &FileBuf, row1: i32, row2: i32, sh: &DecorSignHighlight) {
    if (sh.flags & K_SHIS_SIGN) != 0 && sh.text[0] != 0 {
        if buf_meta_total(buf, K_MTMETA_SIGN_TEXT) != 0 {
            buf_signcols_count_range(buf, row1, row2, -1, K_FALSE);
        } else {
            may_force_numberwidth_recompute(buf, true);
            buf.b_signcols.count[0].set(0);
            buf.b_signcols.max.set(0);
        }
    }
}

pub fn decor_free(decor: DecorInline) {
    if !decor.is_ext() {
        return;
    }
    let ext = decor.data.ext();
    let vt = ext.vt;
    let mut idx = ext.sh_idx;

    if screen_state().with_decor_state(|ds| ds.running_decor_provider) {
        if !vt.is_null() {
            TO_FREE_VIRT.with(|cell| cell.borrow_mut().push(vt));
        }
        DECOR_ITEMS.with(|cell| {
            let mut items = cell.borrow_mut();
            while idx != DECOR_ID_INVALID {
                let sh = &mut items[idx as usize];
                if sh.next == DECOR_ID_INVALID {
                    sh.next = DECOR_MOD_STATE.with(|s| s.to_free_sh.get());
                    DECOR_MOD_STATE.with(|s| s.to_free_sh.set(ext.sh_idx));
                    break;
                }
                idx = sh.next;
            }
        });
    } else {
        decor_free_vt(vt);
        decor_free_sh(idx);
    }
}

fn decor_free_sh(first_idx: u32) {
    DECOR_ITEMS.with(|cell| {
        let mut items = cell.borrow_mut();
        let mut idx = first_idx;
        while idx != DECOR_ID_INVALID {
            let sh = &mut items[idx as usize];
            sh.sign_name = None;
            sh.flags = 0;
            sh.url = None;
            if sh.next == DECOR_ID_INVALID {
                sh.next = DECOR_MOD_STATE.with(|s| s.decor_freelist.get());
                DECOR_MOD_STATE.with(|s| s.decor_freelist.set(first_idx));
                break;
            }
            idx = sh.next;
        }
    });
}

pub fn decor_state_invalidate(buf: &FileBuf) {
    let same_buf = screen_state()
        .with_decor_state(|ds| ds.win.opt().is_some_and(|win| win.w_buffer.get() == buf));
    if same_buf {
        screen_state().with_decor_state_mut(|ds| ds.itr_valid = false);
    }
}

pub fn conceal_replacement(wp: &WinInfoInfo, is_start: bool, cchar: Schar) -> Schar {
    if !is_start
        || wp.w_onebuf_opt.wo_cole.get() == 3
        || (cchar == 0 && wp.w_onebuf_opt.wo_cole.get() != 1)
    {
        return 0;
    }
    if cchar != 0 {
        return cchar;
    }
    if wp.w_p_lcs_chars.conceal.get() != 0 {
        wp.w_p_lcs_chars.conceal.get()
    } else {
        schar_from_ascii(b' ')
    }
}

pub fn decor_conceal_char(wp: &WinInfoInfo, state: &DecorState) -> Schar {
    conceal_replacement(wp, state.conceal > 1, state.conceal_char)
}

pub fn decor_extconceal_char(
    wp: &WinInfoInfo,
    state: &DecorState,
    col: i32,
    mut attr: Option<&mut i32>,
) -> Schar {
    if let Some(ref mut a) = attr {
        **a = 0;
    }
    if state.conceal_slot_i < 0 {
        return 0;
    }
    let r = (&state.slots)[state.conceal_slot_i as usize].range();
    let is_start = r.start_row == state.row
        && r.start_col == col
        && (r.data.sh().flags & K_SHCONCEAL_CONT) == 0;
    let replacement = conceal_replacement(wp, is_start, r.data.sh().text[0]);
    if let Some(a) = attr
        && replacement != 0
        && r.data.sh().text[0] != 0
    {
        *a = r.attr_id;
    }
    replacement
}

pub fn decor_check_to_be_deleted() {
    assert!(!screen_state().with_decor_state(|ds| ds.running_decor_provider));
    while let Some(vt) = TO_FREE_VIRT.with(|cell| cell.borrow_mut().pop()) {
        decor_free_vt(vt);
    }
    decor_free_sh(DECOR_MOD_STATE.with(|s| s.to_free_sh.get()));
    DECOR_MOD_STATE.with(|s| s.to_free_sh.set(DECOR_ID_INVALID));
    screen_state().with_decor_state_mut(|ds| ds.win = crate::globals::WinPtr::NULL);
}

pub fn decor_check_invalid_glyphs() {
    DECOR_ITEMS.with(|cell| {
        for it in cell.borrow_mut().iter_mut() {
            let width = if (it.flags & K_SHIS_SIGN) != 0 {
                SIGN_WIDTH
            } else if (it.flags & K_SHCONCEAL) != 0 {
                1
            } else {
                0
            };
            for ch in &mut it.text[..width] {
                if schar_high(*ch) {
                    *ch = schar_from_char(schar_get_first_codepoint(*ch));
                }
            }
        }
    });
}

pub fn next_virt_text_chunk<'a>(
    vt: &'a [VirtTextChunk],
    pos: &mut usize,
    attr: &mut i32,
) -> Option<&'a CStr> {
    let mut text: Option<&'a CStr> = None;
    while text.is_none() && *pos < vt.len() {
        let chunk = &vt[*pos];
        text = chunk.text.as_deref();
        let hl_id = chunk.hl_id;
        if hl_id >= 0 {
            *attr = (*attr).max(0);
            if hl_id > 0 {
                *attr = hl_combine_attr(*attr, syn_id2attr(hl_id));
            }
        }
        *pos += 1;
    }
    text
}

pub fn decor_find_virttext(buf: &FileBuf, row: i32, ns_id: u64) -> Option<DecorVirtId> {
    buf.with_marktree(|b| {
        let mut itr = MarkTreeIter::new();
        marktree_itr_get(b, row, 0, &mut itr);
        loop {
            let mark = marktree_itr_current(b, &itr);
            if mark.pos.row < 0 || mark.pos.row > row {
                break;
            } else if !mt_invalid(mark) {
                let mut found = None;
                for_each_virt_text(mt_decor_virt_id(mark), |id, d| {
                    if found.is_none() && (d.flags & K_VTIS_LINES) == 0 {
                        found = Some(id);
                    }
                });
                if (ns_id == 0 || ns_id == u64::from(mark.ns))
                    && let Some(id) = found
                {
                    return Some(id);
                }
            }
            marktree_itr_next(b, &mut itr);
        }
        None
    })
}

pub fn decor_redraw_reset(wp: &WinInfoInfo, state: &mut DecorState) -> bool {
    state.row = -1;
    state.win = crate::globals::WinPtr::from(wp);

    state.slots.clear();
    state.ranges_i.clear();
    state.free_slot_i = -1;
    state.current_end = 0;
    state.future_begin = 0;
    state.new_range_ordering = 0;

    wp.with_buf(|buf| buf.marktree_n_keys() != 0)
}

pub fn decor_virt_pos(decor: &DecorRange) -> bool {
    decor.data.is_vt() || decor.data.is_ui()
}

pub fn decor_virt_pos_kind(decor: &DecorRange) -> VirtTextPos {
    match decor.data {
        DecorRangeData::Vt(vt) => vt.with_vt(|v| v.pos).unwrap(),
        DecorRangeData::Ui(ui) => ui.pos,
        _ => K_VPOS_END_OF_LINE,
    }
}

pub fn decor_redraw_start(wp: &WinInfoInfo, top_row: i32, state: &mut DecorState) -> bool {
    state.top_row = top_row;
    state.itr_valid = true;

    wp.with_buf(|buf| {
        buf.with_marktree(|b| {
            if !marktree_itr_get_overlap(b, top_row, 0, &mut state.itr) {
                return false;
            }
            let mut pair: MTPair = MTPair::new();

            while marktree_itr_step_overlap(b, &mut state.itr, &mut pair) {
                let m = pair.start;
                if mt_invalid(m) || !mt_decor_any(m) || !ns_in_win(m.ns, wp) {
                    continue;
                }

                decor_range_add_from_inline(
                    state,
                    pair.start.pos.row,
                    pair.start.pos.col,
                    pair.end_pos.row,
                    pair.end_pos.col,
                    mt_decor(m),
                    false,
                    m.ns,
                    m.id,
                );
            }

            true
        })
    })
}

fn decor_state_pack(state: &mut DecorState) {
    let mut count = state.ranges_i.len() as i32;
    let cur_end = state.current_end;
    let mut fut_beg = state.future_begin;

    if fut_beg == count {
        fut_beg = cur_end;
        count = cur_end;
    } else if fut_beg != cur_end {
        state
            .ranges_i
            .copy_within(fut_beg as usize..count as usize, cur_end as usize);
        count = cur_end + (count - fut_beg);
        fut_beg = cur_end;
    }

    state.ranges_i.truncate(count as usize);
    state.future_begin = fut_beg;
}

pub fn decor_redraw_line(wp: &WinInfoInfo, row: i32, state: &mut DecorState) {
    decor_state_pack(state);

    if state.row == -1 {
        decor_redraw_start(wp, row, state);
    } else if !state.itr_valid {
        wp.with_buf(|buf| {
            buf.with_marktree(|mt| marktree_itr_get(mt, row, 0, &mut state.itr));
        });
        state.itr_valid = true;
    }

    state.row = row;
    state.col_last = -1;
    state.eol_col = -1;
    state.conceal = 0;
    state.conceal_slot_i = -1;
    state.conceal_char = 0;
    state.conceal_attr = 0;
}

pub fn decor_has_more_decorations(state: &mut DecorState, row: i32) -> bool {
    if state.current_end != 0 || state.future_begin != state.ranges_i.len() as i32 {
        return true;
    }

    let k = state
        .win
        .with_buf(|buf| buf.with_marktree(|mt| marktree_itr_current(mt, &state.itr)));
    k.pos.row >= 0 && k.pos.row <= row
}

fn decor_range_add_from_inline(
    state: &mut DecorState,
    start_row: i32,
    start_col: i32,
    end_row: i32,
    end_col: i32,
    decor: DecorInline,
    owned: bool,
    ns: u32,
    mark_id: u32,
) {
    if decor.is_ext() {
        let vt_start = if state.conceal_only {
            DecorVirtId::NULL
        } else {
            decor.data.ext().vt
        };
        for_each_virt_text(vt_start, |vt_id, _| {
            decor_range_add_virt(state, start_row, start_col, end_row, end_col, vt_id, owned);
        });
        let mut idx = decor.data.ext().sh_idx;
        while idx != DECOR_ID_INVALID {
            let sh = DECOR_ITEMS.with(|cell| cell.borrow()[idx as usize].clone());
            let next = sh.next;
            decor_range_add_sh(
                state, start_row, start_col, end_row, end_col, &sh, owned, ns, mark_id, 0,
            );
            idx = next;
        }
    } else {
        let sh = decor_sh_from_inline(decor.data.hl());
        decor_range_add_sh(
            state, start_row, start_col, end_row, end_col, &sh, owned, ns, mark_id, 0,
        );
    }
}

fn decor_range_insert(state: &mut DecorState, mut range: DecorRange) {
    let row = range.start_row;
    let col = range.start_col;
    range.ordering = state.new_range_ordering;
    state.new_range_ordering += 1;

    let index: i32;
    if state.free_slot_i >= 0 {
        index = state.free_slot_i;
        let slot = &mut (&mut state.slots)[index as usize];
        state.free_slot_i = slot.next_free_i();
        *slot = DecorRangeSlot::Occupied(range);
    } else {
        index = state.slots.len() as i32;
        state.slots.push(DecorRangeSlot::Occupied(range));
    }

    let count = state.ranges_i.len() as i32;

    let mut begin = state.future_begin;
    let mut end = count;
    while begin < end {
        let mid = begin + ((end - begin) >> 1);
        let mid_idx = (&state.ranges_i)[mid as usize] as usize;
        let mr = (&state.slots)[mid_idx].range();

        let mrow = mr.start_row;
        let mcol = mr.start_col;
        if mrow < row || (mrow == row && mcol <= col) {
            begin = mid + 1;
            if mrow == row && mcol == col {
                break;
            }
        } else {
            end = mid;
        }
    }

    state.ranges_i.insert(begin as usize, index);
}

pub fn decor_range_add_virt(
    state: &mut DecorState,
    start_row: i32,
    start_col: i32,
    end_row: i32,
    end_col: i32,
    vt_id: DecorVirtId,
    owned: bool,
) {
    let (is_lines, priority) = vt_id
        .with_vt(|vt| ((vt.flags & K_VTIS_LINES) != 0, vt.priority))
        .unwrap();
    let range = DecorRange {
        start_row,
        start_col,
        end_row,
        end_col,
        ordering: 0,
        priority_internal: DecorPriorityInternal::from(priority) << 16,
        owned,
        data: if is_lines {
            DecorRangeData::VirtLines(vt_id)
        } else {
            DecorRangeData::Vt(vt_id)
        },
        attr_id: 0,
        draw_col: -10,
    };
    decor_range_insert(state, range);
}

pub fn decor_range_add_sh(
    state: &mut DecorState,
    start_row: i32,
    start_col: i32,
    end_row: i32,
    end_col: i32,
    sh: &DecorSignHighlight,
    owned: bool,
    ns: u32,
    mark_id: u32,
    subpriority: DecorPriority,
) {
    if (sh.flags & K_SHIS_SIGN) != 0
        || (state.conceal_only && (sh.flags & (K_SHCONCEAL | K_SHCONCEAL_OFF)) == 0)
    {
        return;
    }

    let priority_internal =
        (DecorPriorityInternal::from(sh.priority) << 16) + DecorPriorityInternal::from(subpriority);

    if sh.hl_id != 0
        || sh.url.is_some()
        || (sh.flags & (K_SHCONCEAL_OFF | K_SHCONCEAL | K_SHSPELL_ON | K_SHSPELL_OFF)) != 0
    {
        let attr_id = if sh.hl_id != 0 {
            syn_id2attr(sh.hl_id)
        } else {
            0
        };
        decor_range_insert(
            state,
            DecorRange {
                start_row,
                start_col,
                end_row,
                end_col,
                ordering: 0,
                priority_internal,
                owned,
                data: DecorRangeData::Sh(sh.clone()),
                attr_id,
                draw_col: -10,
            },
        );
    }

    if (sh.flags & K_SHUIWATCHED) != 0 && !state.conceal_only {
        decor_range_insert(
            state,
            DecorRange {
                start_row,
                start_col,
                end_row,
                end_col,
                ordering: 0,
                priority_internal,
                owned: false,
                data: DecorRangeData::Ui(DecorRangeUI {
                    ns_id: ns,
                    mark_id,
                    pos: if (sh.flags & K_SHUIWATCHED_OVERLAY) != 0 {
                        K_VPOS_OVERLAY
                    } else {
                        K_VPOS_END_OF_LINE
                    },
                }),
                attr_id: 0,
                draw_col: -10,
            },
        );
    }
}

pub fn decor_init_draw_col(win_col: i32, hidden: bool, item: &mut DecorRange) {
    let is_hidden = item.data.is_vt()
        && item
            .data
            .with_vt(|v| (v.flags & K_VTHIDE) != 0)
            .unwrap_or(false);
    let pos = decor_virt_pos_kind(item);
    if win_col < 0 && pos != K_VPOS_INLINE {
        item.draw_col = win_col;
    } else if pos == K_VPOS_OVERLAY {
        item.draw_col = if is_hidden && hidden {
            i32::MIN
        } else {
            win_col
        };
    } else {
        item.draw_col = -1;
    }
}

pub fn decor_recheck_draw_col(win_col: i32, hidden: bool, state: &mut DecorState) {
    let end = state.current_end;

    for i in 0..end {
        let slot_idx = (&state.ranges_i)[i as usize] as usize;
        let r = (&mut state.slots)[slot_idx].range_mut();
        if r.draw_col == -3 {
            decor_init_draw_col(win_col, hidden, r);
        }
    }
}

pub fn decor_redraw_col_impl(
    wp: &WinInfoInfo,
    col: i32,
    win_col: i32,
    hidden: bool,
    state: &mut DecorState,
    max_col_last: i32,
) -> i32 {
    let row = state.row;
    let mut col_last = max_col_last;

    wp.with_buf(|buf| {
        buf.with_marktree(|b| {
            if !state.itr_valid {
                marktree_itr_get(b, row, state.col_last + 1, &mut state.itr);
                state.itr_valid = true;
            }

            loop {
                let mark = marktree_itr_current(b, &state.itr);
                if mark.pos.row < 0 || mark.pos.row > row {
                    break;
                } else if mark.pos.row == row && mark.pos.col > col {
                    col_last = col_last.min(mark.pos.col - 1);
                    break;
                }

                if !mt_invalid(mark)
                    && !mt_end(mark)
                    && mt_decor_any(mark)
                    && ns_in_win(mark.ns, wp)
                {
                    let endpos = marktree_get_altpos(b, mark, None);
                    decor_range_add_from_inline(
                        state,
                        mark.pos.row,
                        mark.pos.col,
                        endpos.row,
                        endpos.col,
                        mt_decor(mark),
                        false,
                        mark.ns,
                        mark.id,
                    );
                }

                marktree_itr_next(b, &mut state.itr);
            }
        });
    });

    let mut count = state.ranges_i.len() as i32;
    let mut cur_end = state.current_end;
    let mut fut_beg = state.future_begin;

    while fut_beg < count {
        let index = (&state.ranges_i)[fut_beg as usize];
        let r = (&state.slots)[index as usize].range();
        if r.start_row > row || (r.start_row == row && r.start_col > col) {
            break;
        }
        let ordering = r.ordering;
        let priority = r.priority_internal;

        let mut begin: i32 = 0;
        let mut end = cur_end;
        while begin < end {
            let mid = begin + ((end - begin) >> 1);
            let mi = (&state.ranges_i)[mid as usize] as usize;
            let mr = (&state.slots)[mi].range();
            if mr.priority_internal < priority
                || (mr.priority_internal == priority && mr.ordering < ordering)
            {
                begin = mid + 1;
            } else {
                end = mid;
            }
        }

        state
            .ranges_i
            .copy_within(begin as usize..cur_end as usize, (begin + 1) as usize);
        (&mut state.ranges_i)[begin as usize] = index;
        cur_end += 1;
        fut_beg += 1;
    }

    if fut_beg < count {
        let r_idx = (&state.ranges_i)[fut_beg as usize] as usize;
        let r = (&state.slots)[r_idx].range();
        if r.start_row == row {
            col_last = col_last.min(r.start_col - 1);
        }
    }

    let mut new_cur_end: i32 = 0;

    let mut attr: i32 = 0;
    let mut hl_eol_attr: i32 = 0;
    let mut conceal: i32 = 0;
    let mut conceal_slot_i: i32 = -1;
    let mut conceal_char: Schar = 0;
    let mut conceal_attr: i32 = 0;
    let mut spell: TriState = K_NONE;

    for i in 0..cur_end {
        let index = (&state.ranges_i)[i as usize];
        let keep: bool;
        {
            let r = (&mut state.slots)[index as usize].range_mut();
            if r.end_row < row || (r.end_row == row && r.end_col <= col) {
                keep = r.start_row >= row && decor_virt_pos(r);
            } else {
                keep = true;

                if r.end_row == row && r.end_col > col {
                    col_last = col_last.min(r.end_col - 1);
                }

                if r.attr_id > 0 {
                    attr = hl_combine_attr(attr, r.attr_id);
                    if r.data.is_sh() && (r.data.sh().flags & K_SHHL_EOL) != 0 {
                        hl_eol_attr = hl_combine_attr(hl_eol_attr, r.attr_id);
                    }
                }

                if r.data.is_sh() && (r.data.sh().flags & K_SHCONCEAL) != 0 {
                    conceal = 1;
                    if !r.owned {
                        conceal_slot_i = index;
                    }
                    if r.start_row == row
                        && r.start_col == col
                        && (r.data.sh().flags & K_SHCONCEAL_CONT) == 0
                    {
                        conceal = 2;
                        conceal_char = r.data.sh().text[0];
                        col_last = col_last.min(r.start_col);
                        conceal_attr = r.attr_id;
                    }
                }

                if r.data.is_sh() && (r.data.sh().flags & K_SHCONCEAL_OFF) != 0 {
                    conceal = 0;
                    if !r.owned {
                        conceal_slot_i = -1;
                    }
                }

                if r.data.is_sh() {
                    if (r.data.sh().flags & K_SHSPELL_ON) != 0 {
                        spell = K_TRUE;
                    } else if (r.data.sh().flags & K_SHSPELL_OFF) != 0 {
                        spell = K_FALSE;
                    }
                    if let Some(ref url) = r.data.sh().url {
                        attr = hl_add_url(attr, url);
                    }
                }
            }

            if r.start_row == row && r.start_col <= col && decor_virt_pos(r) && r.draw_col == -10 {
                decor_init_draw_col(win_col, hidden, r);
            }
        }

        if keep {
            (&mut state.ranges_i)[new_cur_end as usize] = index;
            new_cur_end += 1;
        } else {
            (&mut state.slots)[index as usize] = DecorRangeSlot::Free(state.free_slot_i);
            state.free_slot_i = index;
        }
    }
    cur_end = new_cur_end;

    if fut_beg == count {
        fut_beg = cur_end;
        count = cur_end;
    }

    state.ranges_i.truncate(count as usize);
    state.future_begin = fut_beg;
    state.current_end = cur_end;
    state.col_last = col_last;

    state.current = attr;
    state.current_hl_eol = hl_eol_attr;
    state.conceal = conceal;
    state.conceal_slot_i = conceal_slot_i;
    state.conceal_char = conceal_char;
    state.conceal_attr = conceal_attr;
    state.spell = spell;
    attr
}

fn decor_row_has_mark(wp: &WinInfoInfo, row: i32, meta: usize, flag: u32) -> bool {
    if buf_meta_total(&(*wp).buf(), meta) == 0 {
        return false;
    }
    let mut filter = [0u32; K_MTMETA_COUNT];
    filter[meta] = K_MTFILTER_SELECT;

    let mut pair: MTPair = MTPair::new();
    let mut itr = MarkTreeIter::new();
    let wp_buf = (*wp).buf();
    wp_buf.with_marktree(|b| {
        marktree_itr_get_overlap(b, row, 0, &mut itr);
        while marktree_itr_step_overlap(b, &mut itr, &mut pair) {
            if !mt_invalid(pair.start)
                && (pair.start.flags & flag) != 0
                && ns_in_win(pair.start.ns, wp)
            {
                return true;
            }
        }

        marktree_itr_step_out_filter(b, &mut itr, &filter);

        while itr.x.is_some() {
            let mark = marktree_itr_current(b, &itr);
            if mark.pos.row > row {
                break;
            }
            if !mt_invalid(mark) && (mark.flags & flag) != 0 && ns_in_win(mark.ns, wp) {
                return true;
            }
            marktree_itr_next_filter(b, &mut itr, row + 1, 0, &filter);
        }

        false
    })
}

pub fn decor_row_has_conceal(wp: &WinInfoInfo, row: i32) -> bool {
    decor_row_has_mark(wp, row, K_MTMETA_CONCEAL, MT_FLAG_DECOR_CONCEAL)
}

pub fn decor_conceal_line(wp: &WinInfoInfo, row: i32, check_cursor: bool) -> bool {
    if row < 0
        || wp.w_onebuf_opt.wo_cole.get() < 2
        || row >= wp.with_buf(|buf| buf.b_ml.ml_line_count.get())
        || (!check_cursor
            && wp == curwin()
            && row + 1 == wp.w_cursor.get().lnum
            && !conceal_cursor_line(wp))
    {
        return false;
    }

    decor_providers_invoke_conceal(wp, row, true);
    decor_row_has_mark(wp, row, K_MTMETA_CONCEAL_LINES, MT_FLAG_DECOR_CONCEAL_LINES)
}

pub fn win_lines_concealed(wp: &WinInfoInfo) -> bool {
    has_any_folding(wp) || wp.w_onebuf_opt.wo_cole.get() >= 2
}

pub fn sign_item_cmp(s1: &SignItem, s2: &SignItem) -> Ordering {
    let p1 = s1.sh.priority;
    let p2 = s2.sh.priority;
    if p1 != p2 {
        return if p1 < p2 {
            Ordering::Greater
        } else {
            Ordering::Less
        };
    }
    if s1.id != s2.id {
        return if s1.id < s2.id {
            Ordering::Greater
        } else {
            Ordering::Less
        };
    }
    let a1 = s1.sh.sign_add_id;
    let a2 = s2.sh.sign_add_id;
    if a1 != a2 {
        return if a1 < a2 {
            Ordering::Greater
        } else {
            Ordering::Less
        };
    }
    Ordering::Equal
}

pub fn decor_redraw_signs(
    wp: &WinInfoInfo,
    buf: &FileBuf,
    row: i32,
    mut sattrs: Option<&mut [SignTextAttrs]>,
    mut line_id: Option<&mut i32>,
    mut cul_id: Option<&mut i32>,
    mut num_id: Option<&mut i32>,
) {
    if !buf_has_signs(buf) {
        return;
    }

    let mut pair: MTPair = MTPair::new();
    let mut num_text: i32 = 0;
    let mut itr = MarkTreeIter::new();
    let mut signs: Vec<SignItem> = Vec::new();
    buf.with_marktree(|b| {
        marktree_itr_get_overlap(b, row, 0, &mut itr);
        while marktree_itr_step_overlap(b, &mut itr, &mut pair) {
            if !mt_invalid(pair.start) && mt_decor_sign(pair.start) && ns_in_win(pair.start.ns, wp)
            {
                let sh = decor_find_sign(mt_decor(pair.start)).unwrap();
                num_text += i32::from(sh.text[0] != 0);
                signs.push(SignItem {
                    sh,
                    id: pair.start.id,
                });
            }
        }

        marktree_itr_step_out_filter(b, &mut itr, &SIGN_FILTER);

        while itr.x.is_some() {
            let mark = marktree_itr_current(b, &itr);
            if mark.pos.row != row {
                break;
            }
            if !mt_invalid(mark) && !mt_end(mark) && mt_decor_sign(mark) && ns_in_win(mark.ns, wp) {
                let sh = decor_find_sign(mt_decor(mark)).unwrap();
                num_text += i32::from(sh.text[0] != 0);
                signs.push(SignItem { sh, id: mark.id });
            }

            marktree_itr_next_filter(b, &mut itr, row + 1, 0, &SIGN_FILTER);
        }
    });

    if !signs.is_empty() {
        let width = if wp.w_minscwidth.get() == SCL_NUM {
            1
        } else {
            wp.w_scwidth.get()
        };
        let len = width.min(num_text);
        let mut idx: usize = 0;
        signs.sort_by(sign_item_cmp);

        for item in &signs {
            let sh = &item.sh;
            if let Some(ref mut sattrs) = sattrs
                && (idx as i32) < len
                && sh.text[0] != 0
            {
                sattrs[idx].text = sh.text;
                sattrs[idx].hl_id = sh.hl_id;
                idx += 1;
            }
            if num_id.is_some() && *num_id.as_deref_mut().unwrap() <= 0 {
                *num_id.as_deref_mut().unwrap() = sh.number_hl_id;
            }
            if line_id.is_some() && *line_id.as_deref_mut().unwrap() <= 0 {
                *line_id.as_deref_mut().unwrap() = sh.line_hl_id;
            }
            if cul_id.is_some() && *cul_id.as_deref_mut().unwrap() <= 0 {
                *cul_id.as_deref_mut().unwrap() = sh.cursorline_hl_id;
            }
        }
    }
}

pub fn decor_find_sign(decor: DecorInline) -> Option<DecorSignHighlight> {
    if !decor.is_ext() {
        return None;
    }
    DECOR_ITEMS.with(|cell| {
        let items = cell.borrow();
        let mut decor_id = decor.data.ext().sh_idx;
        loop {
            if decor_id == DECOR_ID_INVALID {
                return None;
            }
            let sh = &items[decor_id as usize];
            if (sh.flags & K_SHIS_SIGN) != 0 {
                return Some(sh.clone());
            }
            decor_id = sh.next;
        }
    })
}

pub fn buf_signcols_count_range(buf: &FileBuf, row1: i32, row2: i32, add: i32, clear: TriState) {
    if !buf.b_signcols.autom.get() || row2 < row1 || buf_meta_total(buf, K_MTMETA_SIGN_TEXT) == 0 {
        return;
    }

    let mut count = vec![0_i32; (row2 + 1 - row1) as usize];
    let mut itr = MarkTreeIter::new();
    let mut pair: MTPair = MTPair::new();
    buf.with_marktree(|b| {
        marktree_itr_get_overlap(b, row1, 0, &mut itr);
        while marktree_itr_step_overlap(b, &mut itr, &mut pair) {
            if (pair.start.flags & MT_FLAG_DECOR_SIGNTEXT) != 0 && !mt_invalid(pair.start) {
                for i in row1..=row2.min(pair.end_pos.row) {
                    count[(i - row1) as usize] += 1;
                }
            }
        }

        marktree_itr_step_out_filter(b, &mut itr, &SIGNTEXT_FILTER);

        while itr.x.is_some() {
            let mark = marktree_itr_current(b, &itr);
            if mark.pos.row > row2 {
                break;
            }
            if (mark.flags & MT_FLAG_DECOR_SIGNTEXT) != 0 && !mt_invalid(mark) && !mt_end(mark) {
                let end = marktree_get_altpos(b, mark, None);
                for i in mark.pos.row..=row2.min(end.row) {
                    count[(i - row1) as usize] += 1;
                }
            }

            marktree_itr_next_filter(b, &mut itr, row2 + 1, 0, &SIGNTEXT_FILTER);
        }
    });

    for &c_val in &count {
        let prevwidth = SIGN_SHOW_MAX.min(c_val - add);
        if clear != K_NONE && prevwidth > 0 {
            let cell = &buf.b_signcols.count[(prevwidth - 1) as usize];
            cell.set(cell.get() - 1);
        }
        let width = SIGN_SHOW_MAX.min(c_val);
        if clear != K_TRUE && width > 0 {
            let cell = &buf.b_signcols.count[(width - 1) as usize];
            cell.set(cell.get() + 1);
            if width > buf.b_signcols.max.get() {
                buf.b_signcols.max.set(width);
            }
        }
    }
}

#[inline]
pub fn decor_redraw_col(
    wp: &WinInfoInfo,
    col: i32,
    win_col: i32,
    hidden: bool,
    state: &mut DecorState,
    max_col_last: i32,
) -> i32 {
    if col <= state.col_last {
        return state.current;
    }
    decor_redraw_col_impl(wp, col, win_col, hidden, state, max_col_last)
}

pub fn decor_redraw_eol(
    wp: &WinInfoInfo,
    state: &mut DecorState,
    eol_attr: &mut i32,
    eol_col: i32,
) -> bool {
    decor_redraw_col(wp, MAXCOL, MAXCOL, false, state, MAXCOL);
    state.eol_col = eol_col;

    let count = state.current_end;

    let mut has_virt_pos = false;
    for i in 0..count {
        let slot_idx = (&state.ranges_i)[i as usize] as usize;
        let r = (&state.slots)[slot_idx].range();
        has_virt_pos |= r.start_row == state.row && decor_virt_pos(r);

        if r.data.is_sh() && (r.data.sh().flags & K_SHHL_EOL) != 0 {
            *eol_attr = hl_combine_attr(*eol_attr, r.attr_id);
        }
    }
    has_virt_pos
}

#[inline]
fn decor_virt_line_wrap(wp: &WinInfoInfo, overflow: VirtLineOverflow) -> bool {
    overflow == K_VLOVERFLOW_WRAP
        || (overflow == K_VLOVERFLOW_AUTO && wp.w_onebuf_opt.wo_wrap.get())
}

pub fn decor_virt_line_rows(
    wp: &WinInfoInfo,
    vl: &VirtLine,
    target_row: i32,
    mut skip_cells: Option<&mut i32>,
) -> i32 {
    if let Some(ref mut p) = skip_cells {
        **p = 0;
    }
    if !decor_virt_line_wrap(wp, vl.overflow) {
        return 1;
    }
    let row_width = wp.w_view_width.get()
        - if (vl.flags & K_VLLEFTCOL) != 0 {
            0
        } else {
            win_col_off(wp)
        };
    if row_width <= 0 {
        return 1;
    }
    let vt: &[VirtTextChunk] = &vl.line;
    let buf = wp.buf();
    let mut vcol: i32 = 0;
    let mut row_cells: i32 = 0;
    let mut row: i32 = 0;
    for chunk in vt {
        let Some(ref text) = chunk.text else {
            continue;
        };
        let bytes = text.to_bytes();
        let mut off = 0usize;
        while off < bytes.len() {
            let bytes_to_next_char = utfc_slice2len(&bytes[off..]);
            let cells = if bytes[off] == b'\t' {
                tabstop_padding(vcol, buf.b_p_ts.get(), &buf.vts_array())
            } else {
                utf_ptr2cells(&bytes[off..])
            };
            off += bytes_to_next_char;
            if row_cells + cells > row_width {
                row += 1;
                if skip_cells.is_some() && row == target_row {
                    *skip_cells.as_deref_mut().unwrap() = vcol;
                }
                row_cells = 0;
            }
            row_cells += cells;
            vcol += cells;
        }
    }

    row + 1
}

pub fn decor_virt_lines(
    wp: &WinInfoInfo,
    start_row: i32,
    end_row: i32,
    mut num_below: Option<&mut i32>,
    mut lines: Option<&mut VirtLines>,
    apply_folds: bool,
) -> i32 {
    let buf = wp.w_buffer.get();
    if buf_meta_total(&buf, K_MTMETA_LINES) == 0 {
        return 0;
    }

    let mut itr = MarkTreeIter::new();
    if !buf.with_marktree(|b| {
        marktree_itr_get_filter(
            b,
            (start_row - 1).max(0),
            0,
            end_row,
            0,
            &LINES_FILTER,
            &mut itr,
        )
    }) {
        return 0;
    }

    assert!(start_row >= 0);

    let mut n_virt_lines: i32 = 0;
    loop {
        let mark = buf.with_marktree(|b| marktree_itr_current(b, &itr));
        if !mt_invalid(mark) && ns_in_win(mark.ns, wp) {
            for_each_virt_text(mt_decor_virt_id(mark), |_, vt_ref| {
                let virt_lines = vt_ref.data.virt_lines();
                if (vt_ref.flags & K_VTIS_LINES) != 0 && !virt_lines.is_empty() {
                    let above = (vt_ref.flags & K_VTLINES_ABOVE) != 0;
                    let mrow = mark.pos.row;
                    let draw_row = mrow + if above { 0 } else { 1 };
                    if draw_row >= start_row
                        && draw_row < end_row
                        && (!apply_folds
                            || !(has_folding(wp, mrow + 1, None, None)
                                || decor_conceal_line(wp, mrow, false)))
                    {
                        if decor_virt_line_wrap(wp, virt_lines[0].overflow) {
                            for item in virt_lines {
                                let rows = decor_virt_line_rows(wp, item, 0, None);
                                n_virt_lines += rows;
                                if num_below.is_some() && !above {
                                    *num_below.as_deref_mut().unwrap() += rows;
                                }
                            }
                        } else {
                            n_virt_lines += virt_lines.len() as i32;
                            if num_below.is_some() && !above {
                                *num_below.as_deref_mut().unwrap() += virt_lines.len() as i32;
                            }
                        }
                        if lines.is_some() {
                            lines.as_deref_mut().unwrap().extend_from_slice(virt_lines);
                        }
                    }
                }
            });
        }

        if !buf.with_marktree(|b| marktree_itr_next_filter(b, &mut itr, end_row, 0, &LINES_FILTER))
        {
            break;
        }
    }

    n_virt_lines
}

pub fn decor_to_dict_legacy(dict: &mut DictBuilder<'_>, decor: DecorInline, hl_name: bool) {
    let mut sh_hl = DECOR_SIGN_HIGHLIGHT_INIT;
    let mut sh_sign = DECOR_SIGN_HIGHLIGHT_INIT;
    let mut virt_text = None;
    let mut virt_lines = None;
    let mut priority: i32 = -1;

    if decor.is_ext() {
        for_each_virt_text(decor.data.ext().vt, |id, vt| {
            if (vt.flags & K_VTIS_LINES) != 0 {
                virt_lines = Some(id);
            } else {
                virt_text = Some(id);
            }
        });

        let mut idx = decor.data.ext().sh_idx;
        DECOR_ITEMS.with(|cell| {
            let items = cell.borrow();
            while idx != DECOR_ID_INVALID {
                let sh = &items[idx as usize];
                let next = sh.next;
                if (sh.flags & K_SHIS_SIGN) != 0 {
                    sh_sign = sh.clone();
                } else {
                    sh_hl = sh.clone();
                }
                idx = next;
            }
        });
    } else {
        sh_hl = decor_sh_from_inline(decor.data.hl());
    }

    if sh_hl.hl_id != 0 {
        dict.push_static(c"hl_group", hl_group_name(sh_hl.hl_id, hl_name));
        dict.push_static(c"hl_eol", boolean_obj((sh_hl.flags & K_SHHL_EOL) != 0));
        priority = i32::from(sh_hl.priority);
    }

    if (sh_hl.flags & K_SHCONCEAL_OFF) != 0 {
        dict.push_static(c"conceal", boolean_obj(false));
    } else if (sh_hl.flags & K_SHCONCEAL) != 0 {
        let mut buf = [0u8; MAX_SCHAR_SIZE];
        let len = schar_get_bytes(&mut buf, sh_hl.text[0]);
        dict.push_static(c"conceal", string_obj(NvimString::from_bytes(&buf[..len])));
    }

    if (sh_hl.flags & K_SHCONCEAL_LINES) != 0 {
        dict.push_static(c"conceal_lines", cstr_as_obj(Some(c"")));
    }

    if (sh_hl.flags & K_SHSPELL_ON) != 0 {
        dict.push_static(c"spell", boolean_obj(true));
    } else if (sh_hl.flags & K_SHSPELL_OFF) != 0 {
        dict.push_static(c"spell", boolean_obj(false));
    }

    if (sh_hl.flags & K_SHUIWATCHED) != 0 {
        dict.push_static(c"ui_watched", boolean_obj(true));
    }

    if let Some(ref url) = sh_hl.url {
        dict.push_static(c"url", cstr_as_obj(Some(url.as_c_str())));
    }

    if let Some(id) = virt_text {
        let text_priority = VIRT_ITEMS.with(|cell| {
            let items = cell.borrow();
            let virt_text = &items[id.0 as usize];
            if virt_text.hl_mode != 0 {
                let mode_str = HL_MODE_STR[virt_text.hl_mode as usize];
                dict.push_static(c"hl_mode", cstr_as_obj(Some(mode_str)));
            }

            let chunks = virt_text_to_array(virt_text.data.virt_text(), hl_name);
            dict.push_static(c"virt_text", array_obj(chunks));
            dict.push_static(
                c"virt_text_hide",
                boolean_obj((virt_text.flags & K_VTHIDE) != 0),
            );
            dict.push_static(
                c"virt_text_repeat_linebreak",
                boolean_obj((virt_text.flags & K_VTREPEAT_LINEBREAK) != 0),
            );
            if virt_text.pos == K_VPOS_WIN_COL {
                dict.push_static(
                    c"virt_text_win_col",
                    integer_obj(Integer::from(virt_text.col)),
                );
            }
            let pos_str = VIRT_TEXT_POS_STR[virt_text.pos as usize];
            dict.push_static(c"virt_text_pos", cstr_as_obj(Some(pos_str)));
            virt_text.priority
        });
        priority = i32::from(text_priority);
    }

    if let Some(id) = virt_lines {
        let line_priority = VIRT_ITEMS.with(|cell| {
            let items = cell.borrow();
            let virt_lines = &items[id.0 as usize];
            let vl_vec = virt_lines.data.virt_lines();
            let mut virt_lines_flags: i32 = 0;
            let mut virt_lines_overflow: VirtLineOverflow = K_VLOVERFLOW_TRUNC;
            let all_chunks: Array = vl_vec
                .iter()
                .map(|vl| {
                    virt_lines_flags = vl.flags;
                    virt_lines_overflow = vl.overflow;
                    array_obj(virt_text_to_array(&vl.line, hl_name))
                })
                .collect();
            dict.push_static(c"virt_lines", array_obj(all_chunks));
            dict.push_static(
                c"virt_lines_above",
                boolean_obj((virt_lines.flags & K_VTLINES_ABOVE) != 0),
            );
            dict.push_static(
                c"virt_lines_leftcol",
                boolean_obj((virt_lines_flags & K_VLLEFTCOL) != 0),
            );

            let overflow = match virt_lines_overflow {
                K_VLOVERFLOW_SCROLL => c"scroll",
                K_VLOVERFLOW_WRAP => c"wrap",
                K_VLOVERFLOW_AUTO => c"auto",
                _ => c"trunc",
            };
            dict.push_static(c"virt_lines_overflow", cstr_as_obj(Some(overflow)));
            virt_lines.priority
        });
        priority = i32::from(line_priority);
    }

    if (sh_sign.flags & K_SHIS_SIGN) != 0 {
        if sh_sign.text[0] != 0 {
            let mut buf = [0u8; SIGN_WIDTH * MAX_SCHAR_SIZE];
            let len = describe_sign_text(&mut buf, &sh_sign.text);
            dict.push_static(
                c"sign_text",
                string_obj(NvimString::from_bytes(&buf[..len])),
            );
        }

        if let Some(ref sign_name) = sh_sign.sign_name {
            dict.push_static(c"sign_name", cstr_as_obj(Some(sign_name.as_c_str())));
        }

        let hls = [
            (c"sign_hl_group", sh_sign.hl_id),
            (c"number_hl_group", sh_sign.number_hl_id),
            (c"line_hl_group", sh_sign.line_hl_id),
            (c"cursorline_hl_group", sh_sign.cursorline_hl_id),
        ];
        for (name, val) in hls {
            if val != 0 {
                dict.push_static(name, hl_group_name(val, hl_name));
            }
        }
        priority = i32::from(sh_sign.priority);
    }

    if priority != -1 {
        dict.push_static(c"priority", integer_obj(Integer::from(priority)));
    }
}

pub fn decor_type_flags(decor: DecorInline) -> u16 {
    if decor.is_ext() {
        let mut type_flags: u16 = K_EXTMARK_NONE;
        for_each_virt_text(decor.data.ext().vt, |_, vt| {
            type_flags |= if (vt.flags & K_VTIS_LINES) != 0 {
                K_EXTMARK_VIRT_LINES
            } else {
                K_EXTMARK_VIRT_TEXT
            };
        });
        let mut idx = decor.data.ext().sh_idx;
        DECOR_ITEMS.with(|cell| {
            let items = cell.borrow();
            while idx != DECOR_ID_INVALID {
                let sh = &items[idx as usize];
                type_flags |= if (sh.flags & K_SHIS_SIGN) != 0 {
                    K_EXTMARK_SIGN
                } else {
                    K_EXTMARK_HIGHLIGHT
                };
                idx = sh.next;
            }
        });
        type_flags
    } else if (decor.data.hl().flags & K_SHIS_SIGN) != 0 {
        K_EXTMARK_SIGN
    } else {
        K_EXTMARK_HIGHLIGHT
    }
}

pub fn hl_group_name(hl_id: i32, hl_name: bool) -> Object {
    if hl_name {
        string_obj(syn_id2name_string(hl_id).unwrap_or_else(NvimString::empty_cstr))
    } else {
        integer_obj(Integer::from(hl_id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decor_sh_from_inline_and_type_flags_work() {
        let inline = DecorHighlightInline {
            flags: 0,
            priority: 50,
            hl_id: 7,
            conceal_char: 0x41,
        };
        let sh = decor_sh_from_inline(inline);
        assert_eq!(sh.priority, 50);
        assert_eq!(sh.hl_id, 7);
        assert_eq!(sh.text[0], 0x41);

        let di = DecorInline {
            data: DecorInlineData::Hl(inline),
        };
        assert_eq!(decor_type_flags(di), K_EXTMARK_HIGHLIGHT);
    }
}
