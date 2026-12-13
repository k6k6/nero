//! Extended marks for plugins (`src/nvim/extmark.c`).
#![forbid(unsafe_code)]

use std::ops::Range;
use std::rc::{Rc, Weak};

use crate::buffer::{FileBuf, K_EXTMARK_NO_UNDO, MAXLNUM};
use crate::buffer_updates::buf_updates_send_splice;
use crate::cursor::{Colnr, CursorPos, Linenr};
use crate::decoration::{
    DecorInline, K_SHUIWATCHED, K_SHUIWATCHED_OVERLAY, buf_decor_remove, buf_put_decor,
    buf_signcols_count_range, decor_free, decor_redraw, decor_state_invalidate, decor_type_flags,
};
use crate::globals::*;
use crate::marktree::{
    DECOR_HIGHLIGHT_INLINE_INIT, DecorInlineData, MT_FLAG_DECOR_HL, MT_FLAG_DECOR_SIGNTEXT,
    MT_FLAG_EXTERNAL_MASK, MT_FLAG_INVALID, MTKey, MTPair, MTPos, MarkTreeIter, RowStarts,
    marktree_clear, marktree_del_itr, marktree_get_alt, marktree_get_altpos,
    marktree_has_marks_between, marktree_itr_current, marktree_itr_get, marktree_itr_get_ext,
    marktree_itr_get_overlap, marktree_itr_next, marktree_itr_step_overlap, marktree_lookup,
    marktree_lookup_ns, marktree_move, marktree_move_region, marktree_move_region_pos,
    marktree_put, marktree_reorder_pos, marktree_reorder_rows, marktree_revise_meta,
    marktree_rows_have_marks, marktree_splice, marktree_splice_pos, mt_decor, mt_decor_any, mt_end,
    mt_flags, mt_invalid, mt_invalidate, mt_lookup_id, mt_lookup_key, mt_no_undo, mt_paired,
    mt_right, mtpair_from,
};
use crate::mcursor::{mc_ns_cleared, mc_ns_clearing, mc_on_extmark_set};
use crate::memline::ml_find_line_or_offset;
use crate::undo::u_force_get_undo_header;

pub type Bcount = isize;
pub type ExtmarkOp = i32;
pub type ExtmarkType = u16;
pub type ExtmarkInfoArray = Vec<MTPair>;
pub type UndoObjectType = i32;
pub type TriState = i32;
pub type ExtmarkUndoVec = Vec<ExtmarkUndoObject>;

pub(crate) const K_EXTMARK_NOOP: ExtmarkOp = 0;
pub(crate) const K_EXTMARK_UNDO: ExtmarkOp = 1;
pub(crate) const K_EXTMARK_NONE: ExtmarkType = 0x1;
pub(crate) const K_EXTMARK_SIGN: ExtmarkType = 0x2;
pub(crate) const K_EXTMARK_VIRT_TEXT: ExtmarkType = 0x8;
pub(crate) const K_EXTMARK_VIRT_LINES: ExtmarkType = 0x10;
pub(crate) const K_EXTMARK_HIGHLIGHT: ExtmarkType = 0x20;
pub(crate) const K_NONE: i32 = -1;
pub(crate) const K_FALSE: i32 = 0;
pub(crate) const K_TRUE: i32 = 1;

pub(crate) const K_EXTMARK_SPLICE: UndoObjectType = 0;
pub(crate) const K_EXTMARK_MOVE: UndoObjectType = 1;
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ExtmarkSplice {
    pub start_row: i32,
    pub start_col: Colnr,
    pub old_row: i32,
    pub old_col: Colnr,
    pub new_row: i32,
    pub new_col: Colnr,
    pub start_byte: Bcount,
    pub old_byte: Bcount,
    pub new_byte: Bcount,
}

impl ExtmarkSplice {
    pub const fn new() -> Self {
        Self {
            start_row: 0,
            start_col: 0,
            old_row: 0,
            old_col: 0,
            new_row: 0,
            new_col: 0,
            start_byte: 0,
            old_byte: 0,
            new_byte: 0,
        }
    }

    pub fn to_ne_bytes(self) -> [u8; size_of::<Self>()] {
        let mut buf = [0u8; size_of::<Self>()];
        let mut off = 0;
        for v in [
            self.start_row,
            self.start_col,
            self.old_row,
            self.old_col,
            self.new_row,
            self.new_col,
        ] {
            buf[off..off + 4].copy_from_slice(&v.to_ne_bytes());
            off += 4;
        }
        let bsz = size_of::<Bcount>();
        for v in [self.start_byte, self.old_byte, self.new_byte] {
            buf[off..off + bsz].copy_from_slice(&v.to_ne_bytes());
            off += bsz;
        }
        buf
    }

    pub fn from_ne_bytes(buf: &[u8; size_of::<Self>()]) -> Self {
        let read_i32 = |o: usize| i32::from_ne_bytes(buf[o..o + 4].try_into().unwrap());
        let bsz = size_of::<Bcount>();
        let read_bcount = |o: usize| Bcount::from_ne_bytes(buf[o..o + bsz].try_into().unwrap());
        Self {
            start_row: read_i32(0),
            start_col: read_i32(4),
            old_row: read_i32(8),
            old_col: read_i32(12),
            new_row: read_i32(16),
            new_col: read_i32(20),
            start_byte: read_bcount(24),
            old_byte: read_bcount(24 + bsz),
            new_byte: read_bcount(24 + 2 * bsz),
        }
    }
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ExtmarkMove {
    pub start_row: i32,
    pub start_col: i32,
    pub extent_row: i32,
    pub extent_col: i32,
    pub new_row: i32,
    pub new_col: i32,
    pub start_byte: Bcount,
    pub extent_byte: Bcount,
    pub new_byte: Bcount,
}

impl ExtmarkMove {
    pub const fn new() -> Self {
        Self {
            start_row: 0,
            start_col: 0,
            extent_row: 0,
            extent_col: 0,
            new_row: 0,
            new_col: 0,
            start_byte: 0,
            extent_byte: 0,
            new_byte: 0,
        }
    }

    pub fn to_ne_bytes(self) -> [u8; size_of::<Self>()] {
        let mut buf = [0u8; size_of::<Self>()];
        let mut off = 0;
        for v in [
            self.start_row,
            self.start_col,
            self.extent_row,
            self.extent_col,
            self.new_row,
            self.new_col,
        ] {
            buf[off..off + 4].copy_from_slice(&v.to_ne_bytes());
            off += 4;
        }
        let bsz = size_of::<Bcount>();
        for v in [self.start_byte, self.extent_byte, self.new_byte] {
            buf[off..off + bsz].copy_from_slice(&v.to_ne_bytes());
            off += bsz;
        }
        buf
    }

    pub fn from_ne_bytes(buf: &[u8; size_of::<Self>()]) -> Self {
        let read_i32 = |o: usize| i32::from_ne_bytes(buf[o..o + 4].try_into().unwrap());
        let bsz = size_of::<Bcount>();
        let read_bcount = |o: usize| Bcount::from_ne_bytes(buf[o..o + bsz].try_into().unwrap());
        Self {
            start_row: read_i32(0),
            start_col: read_i32(4),
            extent_row: read_i32(8),
            extent_col: read_i32(12),
            new_row: read_i32(16),
            new_col: read_i32(20),
            start_byte: read_bcount(24),
            extent_byte: read_bcount(24 + bsz),
            new_byte: read_bcount(24 + 2 * bsz),
        }
    }
}

#[derive(Clone, Copy)]
pub struct ExtmarkSavePos {
    pub mark: u64,
    pub undo_row: i32,
    pub undo_col: Colnr,
    pub redo_row: i32,
    pub redo_col: Colnr,
    pub invalidated: bool,
}

#[derive(Clone)]
pub enum ExtmarkUndoObject {
    Splice(ExtmarkSplice),
    Move(ExtmarkMove),
    SavePos(ExtmarkSavePos),
    Reorder(ExtmarkReorder),
}

/// How `:sort` and `:uniq` rearrange the whole rows of a range.
pub struct RowOrder {
    /// Rows deleted first, relative to the range, as sorted ranges that
    /// neither overlap nor touch.
    removed: Vec<Range<i32>>,
    /// The row, counted among the rows that remain, that each row of the
    /// result comes from. Empty when the remaining rows keep their order.
    sources: Box<[i32]>,
}

impl RowOrder {
    /// `sources[i]` is the row of the range that becomes row `i` of the
    /// result. Rows of the range that `sources` omits are deleted.
    pub fn new(old_rows: i32, mut sources: Vec<i32>) -> Self {
        let mut removed: Vec<Range<i32>> = Vec::new();
        if sources.windows(2).all(|pair| pair[0] < pair[1]) {
            // The remaining rows keep their order, and the rows between them
            // are removed.
            let mut next = 0;
            for &row in sources.iter().chain([&old_rows]) {
                if row > next {
                    removed.push(next..row);
                }
                next = row + 1;
            }
            return Self {
                removed,
                sources: Box::default(),
            };
        }
        if sources.len() < old_rows as usize {
            let mut remaining: Vec<Option<i32>> = vec![None; old_rows as usize];
            for &row in &sources {
                remaining[row as usize] = Some(0);
            }
            let mut count = 0;
            for (row, slot) in (0..).zip(&mut remaining) {
                if slot.is_some() {
                    *slot = Some(count);
                    count += 1;
                } else {
                    match removed.last_mut() {
                        Some(run) if run.end == row => run.end += 1,
                        _ => removed.push(row..row + 1),
                    }
                }
            }
            for row in &mut sources {
                *row = remaining[*row as usize].expect("a source row remains");
            }
        }
        debug_assert!(
            {
                let mut seen = vec![false; sources.len()];
                sources.iter().all(|&row| {
                    usize::try_from(row)
                        .ok()
                        .and_then(|row| seen.get_mut(row))
                        .is_some_and(|seen| !std::mem::replace(seen, true))
                })
            },
            "each remaining row must go to exactly one row of the result"
        );
        if (0..).zip(&sources).all(|(i, &row)| i == row) {
            sources.clear();
        }
        Self {
            removed,
            sources: sources.into_boxed_slice(),
        }
    }

    /// The row of the result that each remaining row moves to.
    fn destinations(&self) -> Box<[i32]> {
        let mut rows = vec![0; self.sources.len()].into_boxed_slice();
        for (to, &row) in (0..).zip(&self.sources) {
            rows[row as usize] = to;
        }
        rows
    }
}

/// A [`RowOrder`] change, recorded for undo.
#[derive(Clone)]
pub struct ExtmarkReorder {
    /// The change as `on_bytes` reports it, and as undo files record it.
    pub splice: ExtmarkSplice,
    order: Rc<RowOrder>,
}

/// Records a raw mark's position in the open undo block, for `extmark_apply_undo()` to replay.
fn extmark_push_savepos(
    buf: &FileBuf,
    mark: u64,
    undo_row: i32,
    undo_col: Colnr,
    redo_row: i32,
    redo_col: Colnr,
) {
    let Some(uh) = u_force_get_undo_header(buf) else {
        return;
    };
    crate::undo::with_uhp_mut(buf, uh, |h| {
        h.uh_extmark
            .push(ExtmarkUndoObject::SavePos(ExtmarkSavePos {
                mark,
                undo_row,
                undo_col,
                redo_row,
                redo_col,
                invalidated: false,
            }));
    });
}

/// Create or update an extmark (`extmark_set`).
pub fn extmark_set(
    buf: &FileBuf,
    ns_id: u32,
    mut idp: Option<&mut u32>,
    row: i32,
    col: Colnr,
    end_row: i32,
    end_col: Colnr,
    decor: DecorInline,
    decor_flags: u32,
    right_gravity: bool,
    end_right_gravity: bool,
    no_undo: bool,
    invalidate: bool,
) {
    let mut id = if idp.is_some() {
        *idp.as_deref_mut().unwrap()
    } else {
        0
    };
    let mut created = true;

    let flags = mt_flags(right_gravity, no_undo, invalidate, decor.is_ext()) | decor_flags;
    let mut revised_in_place = false;
    if id == 0 {
        buf.with_extmark_ns_mut(|ns_map| {
            let ns = ns_map.entry(ns_id).or_insert(0);
            *ns += 1;
            id = *ns;
        });
    } else {
        let mut itr = MarkTreeIter::new();
        let old_mark =
            buf.with_marktree(|mt| marktree_lookup_ns(mt, ns_id, id, false, Some(&mut itr)));
        if old_mark.id != 0 {
            created = false;
            if !no_undo
                && !buf.b_u_synced.get()
                && (old_mark.pos.row != row || old_mark.pos.col != col)
            {
                extmark_push_savepos(
                    buf,
                    mt_lookup_key(old_mark),
                    old_mark.pos.row,
                    old_mark.pos.col,
                    row,
                    col,
                );
            }
            if mt_paired(old_mark) || end_row > -1 {
                extmark_del_id(buf, ns_id, id);
            } else {
                debug_assert!(itr.x.is_some());
                if old_mark.pos.row == row && old_mark.pos.col == col {
                    if !mt_invalid(old_mark) && mt_decor_any(old_mark) {
                        buf.with_marktree_mut(|mt| {
                            mt.key_mut(&itr).flags &= !MT_FLAG_EXTERNAL_MASK;
                        });
                        buf_decor_remove(buf, row, row, col, mt_decor(old_mark), true);
                    }
                    buf.with_marktree_mut(|mt| {
                        mt.key_mut(&itr).flags |= flags;
                        mt.key_mut(&itr).decor_data = decor.data;
                        marktree_revise_meta(mt, &itr, old_mark);
                    });
                    revised_in_place = true;
                } else {
                    buf.with_marktree_mut(|mt| {
                        marktree_del_itr(mt, &mut itr, false);
                    });
                    if !mt_invalid(old_mark) {
                        buf_decor_remove(
                            buf,
                            old_mark.pos.row,
                            old_mark.pos.row,
                            old_mark.pos.col,
                            mt_decor(old_mark),
                            true,
                        );
                    }
                }
            }
        } else {
            buf.with_extmark_ns_mut(|ns_map| {
                let ns = ns_map.entry(ns_id).or_insert(0);
                *ns = (*ns).max(id);
            });
        }
    }

    if !revised_in_place {
        let mark = MTKey {
            pos: MTPos { row, col },
            ns: ns_id,
            id,
            flags,
            decor_data: decor.data,
        };

        buf.with_marktree_mut(|mt| {
            marktree_put(mt, mark, end_row, end_col, end_right_gravity);
        });
        decor_state_invalidate(buf);

        if created && !no_undo && !buf.b_u_synced.get() {
            extmark_push_savepos(buf, mt_lookup_id(ns_id, id, false), -1, 0, row, col);
            if end_row > -1 {
                extmark_push_savepos(buf, mt_lookup_id(ns_id, id, true), -1, 0, end_row, end_col);
            }
        }
    }

    if decor_flags != 0 || decor.is_ext() {
        let r2 = if end_row > -1 { end_row } else { row };
        buf_put_decor(buf, decor, row, r2);
        decor_redraw(buf, row, r2, col, decor);
    }

    if let Some(ref mut p) = idp {
        **p = id;
    }

    if created {
        mc_on_extmark_set(
            buf,
            ns_id,
            id,
            CursorPos {
                lnum: row + 1,
                col,
                coladd: 0,
            },
        );
    }
}

/// Moves a raw mark back to a recorded position (`extmark_setraw`).
fn extmark_setraw(buf: &FileBuf, mark: u64, row: i32, col: Colnr, revive: bool) {
    let mut itr = MarkTreeIter::new();
    let key = buf.with_marktree(|mt| marktree_lookup(mt, mark, Some(&mut itr)));
    let move_ = key.pos.row != row || key.pos.col != col;
    let invalid = revive && mt_invalid(key);
    if key.pos.row < 0 || (!move_ && !invalid) {
        return;
    }

    if !invalid && mt_decor_any(key) && key.pos.row != row {
        decor_redraw(buf, key.pos.row, key.pos.row, key.pos.col, mt_decor(key));
    }

    let mut row1: i32 = 0;
    let mut row2: i32 = 0;
    let mut altitr = itr;
    let alt = buf.with_marktree(|mt| marktree_get_alt(mt, key, Some(&mut altitr)));

    if invalid {
        buf.with_marktree_mut(|mt| {
            mt.key_mut(&itr).flags &= !MT_FLAG_INVALID;
            mt.key_mut(&altitr).flags &= !MT_FLAG_INVALID;
            marktree_revise_meta(
                mt,
                if mt_end(key) { &altitr } else { &itr },
                if mt_end(key) { alt } else { key },
            );
        });
    } else if !mt_invalid(key)
        && (key.flags & MT_FLAG_DECOR_SIGNTEXT) != 0
        && buf.b_signcols.autom.get()
    {
        row1 = alt.pos.row.min(key.pos.row.min(row));
        row2 = alt.pos.row.max(key.pos.row.max(row));
        buf_signcols_count_range(
            buf,
            row1,
            (curbuf().b_ml.ml_line_count.get() - 1).min(row2),
            0,
            K_TRUE,
        );
    }

    if move_ {
        buf.with_marktree_mut(|mt| marktree_move(mt, &mut itr, row, col));
    }

    if invalid {
        buf_put_decor(
            buf,
            mt_decor(key),
            row.min(alt.pos.row),
            row.max(alt.pos.row),
        );
    } else if !mt_invalid(key)
        && (key.flags & MT_FLAG_DECOR_SIGNTEXT) != 0
        && buf.b_signcols.autom.get()
    {
        buf_signcols_count_range(
            buf,
            row1,
            (curbuf().b_ml.ml_line_count.get() - 1).min(row2),
            0,
            K_NONE,
        );
    }
}

/// Remove an extmark in `ns_id` by `id` (`extmark_del_id`).
pub fn extmark_del_id(buf: &FileBuf, ns_id: u32, id: u32) -> bool {
    let mut itr = MarkTreeIter::new();
    let key = buf.with_marktree(|mt| marktree_lookup_ns(mt, ns_id, id, false, Some(&mut itr)));
    if key.id != 0 {
        extmark_del(buf, &mut itr, key, false);
    }
    key.id > 0
}

/// Remove a (paired) extmark `key` pointed to by `itr` (`extmark_del`).
pub fn extmark_del(buf: &FileBuf, itr: &mut MarkTreeIter, mut key: MTKey, restore: bool) {
    debug_assert!(key.pos.row >= 0);

    let mut key2 = key;
    let other = buf.with_marktree_mut(|mt| marktree_del_itr(mt, itr, false));
    if other != 0 {
        key2 = buf.with_marktree(|mt| marktree_lookup(mt, other, Some(itr)));
        debug_assert!(key2.pos.row >= 0);
        buf.with_marktree_mut(|mt| {
            marktree_del_itr(mt, itr, false);
            if restore {
                marktree_itr_get(mt, key.pos.row, key.pos.col, itr);
            }
        });
    }

    if mt_decor_any(key) {
        if mt_invalid(key) {
            decor_free(mt_decor(key));
        } else {
            if mt_end(key) {
                std::mem::swap(&mut key, &mut key2);
            }
            buf_decor_remove(
                buf,
                key.pos.row,
                key2.pos.row,
                key.pos.col,
                mt_decor(key),
                true,
            );
        }
    }

    decor_state_invalidate(buf);
}

/// Free extmarks in a ns between lines (`extmark_clear`).
pub fn extmark_clear(
    buf: &FileBuf,
    ns_id: u32,
    l_row: i32,
    l_col: Colnr,
    u_row: i32,
    u_col: Colnr,
) -> bool {
    if buf.extmark_ns_is_empty() {
        return false;
    }

    mc_ns_clearing(buf, ns_id);

    let all_ns = ns_id == 0;
    if !all_ns && !buf.extmark_ns_contains(ns_id) {
        return false;
    }

    let mut marks_cleared_any = false;
    let mut marks_cleared_all = l_row == 0 && l_col == 0;

    let mut itr = MarkTreeIter::new();
    buf.with_marktree(|mt| marktree_itr_get(mt, l_row, l_col, &mut itr));
    loop {
        let mark = buf.with_marktree(|mt| marktree_itr_current(mt, &itr));
        if mark.pos.row < 0
            || mark.pos.row > u_row
            || (mark.pos.row == u_row && mark.pos.col > u_col)
        {
            if mark.pos.row >= 0 {
                marks_cleared_all = false;
            }
            break;
        }
        if mark.ns == ns_id || all_ns {
            marks_cleared_any = true;
            extmark_del(buf, &mut itr, mark, true);
        } else {
            buf.with_marktree(|mt| marktree_itr_next(mt, &mut itr));
        }
    }

    if marks_cleared_all {
        buf.with_extmark_ns_mut(|ns_map| {
            if all_ns {
                ns_map.clear();
            } else {
                ns_map.remove(&ns_id);
            }
        });
    }

    if marks_cleared_any {
        decor_state_invalidate(buf);
        mc_ns_cleared(buf, ns_id);
    }

    marks_cleared_any
}

/// Return the position of marks between a range (`extmark_get`).
pub fn extmark_get(
    buf: &FileBuf,
    ns_id: u32,
    l_row: i32,
    l_col: Colnr,
    u_row: i32,
    u_col: Colnr,
    amount: i64,
    type_filter: ExtmarkType,
    overlap: bool,
) -> ExtmarkInfoArray {
    let mut array = ExtmarkInfoArray::new();
    let mut itr = MarkTreeIter::new();

    buf.with_marktree(|mt| {
        if overlap {
            if !marktree_itr_get_overlap(mt, l_row, l_col, &mut itr) {
                return;
            }

            while (array.len() as i64) < amount {
                let mut pair = MTPair::new();
                if !marktree_itr_step_overlap(mt, &mut itr, &mut pair) {
                    break;
                }
                if mark_matches(pair.start, ns_id, type_filter) {
                    array.push(pair);
                }
            }
        } else {
            marktree_itr_get_ext(
                mt,
                MTPos {
                    row: l_row,
                    col: l_col,
                },
                &mut itr,
                false,
                false,
                None,
                None,
            );
        }

        while (array.len() as i64) < amount {
            let mark = marktree_itr_current(mt, &itr);
            if mark.pos.row < 0
                || mark.pos.row > u_row
                || (mark.pos.row == u_row && mark.pos.col > u_col)
            {
                break;
            }
            if !mt_end(mark) && mark_matches(mark, ns_id, type_filter) {
                let end = marktree_get_alt(mt, mark, None);
                array.push(mtpair_from(mark, end));
            }
            marktree_itr_next(mt, &mut itr);
        }
    });
    array
}

fn mark_matches(mark: MTKey, ns_id: u32, type_filter: ExtmarkType) -> bool {
    if !(ns_id == u32::MAX || mark.ns == ns_id) {
        return false;
    }
    if type_filter != K_EXTMARK_NONE {
        if !mt_decor_any(mark) {
            return false;
        }
        let type_flags = decor_type_flags(mt_decor(mark));
        if (type_flags & type_filter) == 0 {
            return false;
        }
    }
    true
}

/// Lookup an extmark by id (`extmark_from_id`).
pub fn extmark_from_id(buf: &FileBuf, ns_id: u32, id: u32) -> MTPair {
    buf.with_marktree(|mt| {
        let mark = marktree_lookup_ns(mt, ns_id, id, false, None);
        if mark.id == 0 {
            return mtpair_from(mark, mark);
        }
        debug_assert!(mark.pos.row >= 0);
        let end = marktree_get_alt(mt, mark, None);

        mtpair_from(mark, end)
    })
}

/// Creates or updates point extmark (`extmark_set_pos`).
pub fn extmark_set_pos(
    buf: &FileBuf,
    ns_id: u32,
    mark: &mut u32,
    pos: CursorPos,
    right_gravity: bool,
    no_undo: bool,
    ui_watched: bool,
) {
    let mut decor = DecorInline {
        data: DecorInlineData::Hl(DECOR_HIGHLIGHT_INLINE_INIT),
    };
    if ui_watched {
        decor.data.hl_mut().flags = K_SHUIWATCHED | K_SHUIWATCHED_OVERLAY;
    }
    extmark_set(
        buf,
        ns_id,
        Some(&mut *mark),
        pos.lnum - 1,
        pos.col,
        -1,
        0,
        decor,
        if ui_watched { MT_FLAG_DECOR_HL } else { 0 },
        right_gravity,
        false,
        no_undo,
        false,
    );
}

/// Gets the position of an extmark, shifted by buffer edits since it was set (`extmark_get_pos`).
pub fn extmark_get_pos(buf: &FileBuf, ns_id: u32, id: u32, pos: &mut CursorPos) -> bool {
    let mtp = extmark_from_id(buf, ns_id, id);
    if mtp.start.id == 0 {
        return false;
    }
    pos.lnum = mtp.start.pos.row + 1;
    pos.col = mtp.start.pos.col;
    true
}

/// Free extmarks from the buffer (`extmark_free_all`).
pub fn extmark_free_all(buf: &FileBuf) {
    let mut itr = MarkTreeIter::new();
    buf.with_marktree_mut(|mt| {
        marktree_itr_get(mt, 0, 0, &mut itr);
        loop {
            let mark = marktree_itr_current(mt, &itr);
            if mark.pos.row < 0 {
                break;
            }

            if !(mt_paired(mark) && mt_end(mark)) {
                decor_free(mt_decor(mark));
            }

            marktree_itr_next(mt, &mut itr);
        }

        marktree_clear(mt);
    });

    buf.b_signcols.max.set(0);
    for c in &buf.b_signcols.count {
        c.set(0);
    }

    buf.with_extmark_ns_mut(|ns_map| ns_map.clear());
    buf.with_splice_trackers_mut(|trackers| trackers.sets.clear());
}

/// Invalidate extmarks between range and copy to undo header (`extmark_splice_delete`).
pub fn extmark_splice_delete(
    buf: &FileBuf,
    l_row: i32,
    l_col: Colnr,
    u_row: i32,
    u_col: Colnr,
    mut uvp: Option<&mut ExtmarkUndoVec>,
    only_copy: bool,
    op: ExtmarkOp,
) {
    let uhp = if !only_copy && uvp.is_none() && op == K_EXTMARK_UNDO {
        u_force_get_undo_header(buf)
    } else {
        None
    };
    let mut itr = MarkTreeIter::new();
    buf.with_marktree(|mt| marktree_itr_get(mt, l_row, l_col, &mut itr));
    loop {
        let mark = buf.with_marktree(|mt| marktree_itr_current(mt, &itr));
        if mark.pos.row < 0 || mark.pos.row > u_row {
            break;
        }

        let mut copy = true;
        if mark.pos.row == l_row && mark.pos.col - i32::from(!mt_right(mark)) < l_col {
            copy = false;
        } else if mark.pos.row == u_row {
            if mark.pos.col > u_col + 1 {
                break;
            } else if mark.pos.col + i32::from(mt_right(mark)) > u_col {
                copy = false;
            }
        }

        let mut invalidated = false;
        if !only_copy && !mt_invalid(mark) && mt_invalidate(mark) && !mt_end(mark) {
            let mut enditr = itr;
            let endpos = buf.with_marktree(|mt| marktree_get_altpos(mt, mark, Some(&mut enditr)));
            if (!mt_paired(mark) && mark.pos.row < u_row)
                || (mt_paired(mark)
                    && (mark.pos.row > l_row || (mark.pos.row == l_row && mark.pos.col >= l_col))
                    && (endpos.row < u_row || (endpos.row == u_row && endpos.col <= u_col)))
            {
                if mt_no_undo(mark) {
                    extmark_del(buf, &mut itr, mark, true);
                    continue;
                } else {
                    copy = true;
                    invalidated = true;
                    buf.with_marktree_mut(|mt| {
                        mt.key_mut(&itr).flags |= MT_FLAG_INVALID;
                        mt.key_mut(&enditr).flags |= MT_FLAG_INVALID;
                        marktree_revise_meta(mt, &itr, mark);
                    });
                    buf_decor_remove(
                        buf,
                        mark.pos.row,
                        endpos.row,
                        mark.pos.col,
                        mt_decor(mark),
                        false,
                    );
                }
            }
        }

        if copy
            && (only_copy
                || ((uvp.is_some() || uhp.is_some()) && op == K_EXTMARK_UNDO && !mt_no_undo(mark)))
        {
            let pos = ExtmarkSavePos {
                mark: mt_lookup_key(mark),
                invalidated,
                undo_row: mark.pos.row,
                undo_col: mark.pos.col,
                redo_row: -1,
                redo_col: -1,
            };
            if let Some(uvp) = uvp.as_deref_mut() {
                uvp.push(ExtmarkUndoObject::SavePos(pos));
            } else if let Some(uh) = uhp {
                crate::undo::with_uhp_mut(buf, uh, |h| {
                    h.uh_extmark.push(ExtmarkUndoObject::SavePos(pos));
                });
            }
        }

        buf.with_marktree(|mt| marktree_itr_next(mt, &mut itr));
    }
}

/// Undo or redo an extmark operation (`extmark_apply_undo`).
pub fn extmark_apply_undo(undo_info: ExtmarkUndoObject, undo: bool) {
    match undo_info {
        ExtmarkUndoObject::Splice(splice) => {
            if undo {
                extmark_splice_impl(
                    &curbuf(),
                    splice.start_row,
                    splice.start_col,
                    splice.start_byte,
                    splice.new_row,
                    splice.new_col,
                    splice.new_byte,
                    splice.old_row,
                    splice.old_col,
                    splice.old_byte,
                    K_EXTMARK_NO_UNDO,
                );
            } else {
                extmark_splice_impl(
                    &curbuf(),
                    splice.start_row,
                    splice.start_col,
                    splice.start_byte,
                    splice.old_row,
                    splice.old_col,
                    splice.old_byte,
                    splice.new_row,
                    splice.new_col,
                    splice.new_byte,
                    K_EXTMARK_NO_UNDO,
                );
            }
        }
        ExtmarkUndoObject::SavePos(pos) => {
            if undo && pos.undo_row >= 0 {
                extmark_setraw(
                    &curbuf(),
                    pos.mark,
                    pos.undo_row,
                    pos.undo_col,
                    pos.invalidated,
                );
            } else if !undo && pos.redo_row >= 0 {
                extmark_setraw(&curbuf(), pos.mark, pos.redo_row, pos.redo_col, true);
            }
        }
        ExtmarkUndoObject::Reorder(reorder) => {
            reorder_rows(&curbuf(), &reorder, !undo, None);
        }
        ExtmarkUndoObject::Move(move_) => {
            if undo {
                extmark_move_region(
                    &curbuf(),
                    move_.new_row,
                    move_.new_col,
                    move_.new_byte,
                    move_.extent_row,
                    move_.extent_col,
                    move_.extent_byte,
                    move_.start_row,
                    move_.start_col,
                    move_.start_byte,
                    K_EXTMARK_NO_UNDO,
                );
            } else {
                extmark_move_region(
                    &curbuf(),
                    move_.start_row,
                    move_.start_col,
                    move_.start_byte,
                    move_.extent_row,
                    move_.extent_col,
                    move_.extent_byte,
                    move_.new_row,
                    move_.new_col,
                    move_.new_byte,
                    K_EXTMARK_NO_UNDO,
                );
            }
        }
    }
}

/// Adjust extmark row for inserted/deleted rows (`extmark_adjust`).
pub fn extmark_adjust(
    buf: &FileBuf,
    line1: Linenr,
    line2: Linenr,
    amount: Linenr,
    amount_after: Linenr,
    undo: ExtmarkOp,
) {
    if workspace_state().curbuf_splice_pending.get() != 0 {
        return;
    }
    let start_byte = ml_find_line_or_offset(buf, line1, None, true) as Bcount;
    let mut old_byte: Bcount = 0;
    let mut new_byte: Bcount = 0;
    let old_row: i32;
    let new_row: i32;
    if amount == MAXLNUM {
        old_row = line2 - line1 + 1;
        old_byte = buf.deleted_bytes2.get() as Bcount;
        new_row = amount_after + old_row;
    } else {
        debug_assert_eq!(line2, MAXLNUM);
        old_row = 0;
        new_row = amount;
    }
    if new_row > 0 {
        new_byte =
            (ml_find_line_or_offset(buf, line1 + new_row, None, true) as Bcount) - start_byte;
    }
    extmark_splice_impl(
        buf,
        line1 - 1,
        0,
        start_byte,
        old_row,
        0,
        old_byte,
        new_row,
        0,
        new_byte,
        undo,
    );
}

/// Adjusts extmarks after a text edit, and emits the `on_bytes` event (`extmark_splice`).
pub fn extmark_splice(
    buf: &FileBuf,
    start_row: i32,
    start_col: Colnr,
    old_row: i32,
    old_col: Colnr,
    old_byte: Bcount,
    new_row: i32,
    new_col: Colnr,
    new_byte: Bcount,
    undo: ExtmarkOp,
) {
    let mut offset = ml_find_line_or_offset(buf, start_row + 1, None, true);
    if offset < 0 && !buf.b_ml.has_chunks() {
        offset = 0;
    }
    extmark_splice_impl(
        buf,
        start_row,
        start_col,
        (offset + start_col) as Bcount,
        old_row,
        old_col,
        old_byte,
        new_row,
        new_col,
        new_byte,
        undo,
    );
}

pub fn extmark_splice_impl(
    buf: &FileBuf,
    start_row: i32,
    start_col: Colnr,
    start_byte: Bcount,
    old_row: i32,
    old_col: Colnr,
    old_byte: Bcount,
    new_row: i32,
    new_col: Colnr,
    new_byte: Bcount,
    undo: ExtmarkOp,
) {
    buf.deleted_bytes2.set(0);
    buf_updates_send_splice(
        buf, start_row, start_col, start_byte, old_row, old_col, old_byte, new_row, new_col,
        new_byte,
    );

    if old_row > 0 || old_col > 0 {
        let end_row = start_row + old_row;
        let end_col = (if old_row != 0 { 0 } else { start_col }) + old_col;
        extmark_splice_delete(
            buf, start_row, start_col, end_row, end_col, None, false, undo,
        );
    }

    if old_row > 0 || new_row > 0 {
        let count = if buf.b_prev_line_count.get() > 0 {
            buf.b_prev_line_count.get()
        } else {
            buf.b_ml.ml_line_count.get()
        };
        buf_signcols_count_range(
            buf,
            start_row,
            (count - 1).min(start_row + old_row),
            0,
            K_TRUE,
        );
        buf.b_prev_line_count.set(0);
    }

    splice_tree(
        buf,
        MTPos {
            row: start_row,
            col: start_col,
        },
        MTPos {
            row: old_row,
            col: old_col,
        },
        MTPos {
            row: new_row,
            col: new_col,
        },
    );

    if old_row > 0 || new_row > 0 {
        let row2 = (buf.b_ml.ml_line_count.get() - 1).min(start_row + new_row);
        buf_signcols_count_range(buf, start_row, row2, 0, K_NONE);
    }

    if undo == K_EXTMARK_UNDO {
        let Some(uh) = u_force_get_undo_header(buf) else {
            return;
        };

        crate::undo::with_uhp_mut(buf, uh, |h| {
            let mut merged = false;
            if old_row == 0
                && new_row == 0
                && let Some(ExtmarkUndoObject::Splice(splice)) = h.uh_extmark.last_mut()
                && splice.start_row == start_row
                && splice.old_row == 0
                && splice.new_row == 0
            {
                if old_col == 0
                    && start_col >= splice.start_col
                    && start_col <= splice.start_col + splice.new_col
                {
                    splice.new_col += new_col;
                    splice.new_byte += new_byte;
                    merged = true;
                } else if new_col == 0 && start_col == splice.start_col + splice.new_col {
                    splice.old_col += old_col;
                    splice.old_byte += old_byte;
                    merged = true;
                } else if new_col == 0 && start_col + old_col == splice.start_col {
                    splice.start_col = start_col;
                    splice.start_byte = start_byte;
                    splice.old_col += old_col;
                    splice.old_byte += old_byte;
                    merged = true;
                }
            }

            if !merged {
                let splice = ExtmarkSplice {
                    start_row,
                    start_col,
                    old_row,
                    old_col,
                    new_row,
                    new_col,
                    start_byte,
                    old_byte,
                    new_byte,
                };
                h.uh_extmark.push(ExtmarkUndoObject::Splice(splice));
            }
        });
    }
}

/// Moves the extmarks and tracked positions for a splice.
fn splice_tree(buf: &FileBuf, start: MTPos, old_extent: MTPos, new_extent: MTPos) {
    buf.with_marktree_mut(|mt| {
        marktree_splice(
            mt,
            start.row,
            start.col,
            old_extent.row,
            old_extent.col,
            new_extent.row,
            new_extent.col,
        );
    });
    move_tracked(
        buf,
        Edit::Splice {
            start,
            old_extent,
            new_extent,
        },
    );
}

/// Reports that `:sort` or `:uniq` replaced rows `start_row..start_row +
/// old_row` with the `new_row` rows that `order` makes of them, and moves
/// the extmarks with their rows. A mark on a removed row moves as if the
/// row had been deleted before the others were reordered.
pub fn extmark_reorder(
    buf: &FileBuf,
    start_row: i32,
    old_row: i32,
    old_byte: Bcount,
    new_row: i32,
    new_byte: Bcount,
    order: RowOrder,
    undo: ExtmarkOp,
) {
    let mut offset = ml_find_line_or_offset(buf, start_row + 1, None, true);
    if offset < 0 && !buf.b_ml.has_chunks() {
        offset = 0;
    }
    let reorder = ExtmarkReorder {
        splice: ExtmarkSplice {
            start_row,
            old_row,
            new_row,
            start_byte: offset as Bcount,
            old_byte,
            new_byte,
            ..ExtmarkSplice::new()
        },
        order: Rc::new(order),
    };
    let mut saved = ExtmarkUndoVec::new();
    reorder_rows(
        buf,
        &reorder,
        true,
        (undo == K_EXTMARK_UNDO).then_some(&mut saved),
    );
    if undo == K_EXTMARK_UNDO
        && let Some(uh) = u_force_get_undo_header(buf)
    {
        // Undo restores the removed marks after it moves the other marks back.
        crate::undo::with_uhp_mut(buf, uh, |h| {
            h.uh_extmark.append(&mut saved);
            h.uh_extmark.push(ExtmarkUndoObject::Reorder(reorder));
        });
    }
}

/// Reports a [`RowOrder`] change, or its reverse, and moves the extmarks.
/// `saved` collects the positions of the marks on removed rows for undo.
fn reorder_rows(
    buf: &FileBuf,
    reorder: &ExtmarkReorder,
    forward: bool,
    mut saved: Option<&mut ExtmarkUndoVec>,
) {
    let s = reorder.splice;
    let order = &*reorder.order;
    let (from_rows, to_rows) = if forward {
        (s.old_row, s.new_row)
    } else {
        (s.new_row, s.old_row)
    };
    buf.deleted_bytes2.set(0);
    if forward {
        buf_updates_send_splice(
            buf,
            s.start_row,
            0,
            s.start_byte,
            s.old_row,
            0,
            s.old_byte,
            s.new_row,
            0,
            s.new_byte,
        );
    } else {
        buf_updates_send_splice(
            buf,
            s.start_row,
            0,
            s.start_byte,
            s.new_row,
            0,
            s.new_byte,
            s.old_row,
            0,
            s.old_byte,
        );
    }

    let row = |row| MTPos {
        row: s.start_row + row,
        col: 0,
    };
    // Without marks or tracked positions from the start of the range to its
    // end, removing rows moves only the marks after it, as removing as many
    // rows at its end does.
    let at_end;
    let removed: &[Range<i32>] = if !order.removed.is_empty()
        && buf.with_splice_trackers(|trackers| trackers.sets.is_empty())
        && !buf.with_marktree(|mt| marktree_has_marks_between(mt, row(0), row(from_rows)))
    {
        at_end = s.new_row..s.old_row;
        std::slice::from_ref(&at_end)
    } else {
        &order.removed
    };
    if forward {
        let op = if saved.is_some() {
            K_EXTMARK_UNDO
        } else {
            K_EXTMARK_NO_UNDO
        };
        for run in removed.iter().rev() {
            extmark_splice_delete(
                buf,
                s.start_row + run.start,
                0,
                s.start_row + run.end,
                0,
                saved.as_deref_mut(),
                false,
                op,
            );
        }
    }

    let lines = buf.b_ml.ml_line_count.get();
    let prev_lines = match buf.b_prev_line_count.replace(0) {
        0 => lines - to_rows + from_rows,
        count => count,
    };
    buf_signcols_count_range(
        buf,
        s.start_row,
        (prev_lines - 1).min(s.start_row + from_rows),
        0,
        K_TRUE,
    );
    let rows = |run: &Range<i32>| MTPos {
        row: run.end - run.start,
        col: 0,
    };
    if forward {
        for run in removed.iter().rev() {
            splice_tree(buf, row(run.start), rows(run), MTPos::default());
        }
        reorder_tree(buf, s.start_row, order, true);
    } else {
        reorder_tree(buf, s.start_row, order, false);
        for run in removed {
            splice_tree(buf, row(run.start), MTPos::default(), rows(run));
        }
    }
    buf_signcols_count_range(
        buf,
        s.start_row,
        (lines - 1).min(s.start_row + to_rows),
        0,
        K_NONE,
    );
}

/// Moves the extmarks and tracked positions of the rows that `order`
/// reorders, or moves them back.
fn reorder_tree(buf: &FileBuf, start_row: i32, order: &RowOrder, forward: bool) {
    let n = order.sources.len() as i32;
    if n == 0
        || !buf.with_marktree(|mt| marktree_rows_have_marks(mt, start_row, n))
            && buf.with_splice_trackers(|trackers| trackers.sets.is_empty())
    {
        return;
    }
    let destinations;
    let rows: &[i32] = if forward {
        destinations = order.destinations();
        &destinations
    } else {
        &order.sources
    };
    buf.with_marktree_mut(|mt| marktree_reorder_rows(mt, start_row, rows));
    move_tracked(buf, Edit::Reorder { start_row, rows });
}

pub fn extmark_splice_cols(
    buf: &FileBuf,
    start_row: i32,
    start_col: Colnr,
    old_col: Colnr,
    new_col: Colnr,
    undo: ExtmarkOp,
) {
    extmark_splice(
        buf,
        start_row,
        start_col,
        0,
        old_col,
        old_col as Bcount,
        0,
        new_col,
        new_col as Bcount,
        undo,
    );
}

pub fn extmark_move_region(
    buf: &FileBuf,
    start_row: i32,
    start_col: Colnr,
    start_byte: Bcount,
    extent_row: i32,
    extent_col: Colnr,
    extent_byte: Bcount,
    new_row: i32,
    new_col: Colnr,
    new_byte: Bcount,
    undo: ExtmarkOp,
) {
    buf.deleted_bytes2.set(0);
    buf_updates_send_splice(
        buf,
        start_row,
        start_col,
        start_byte,
        extent_row,
        extent_col,
        extent_byte,
        0,
        0,
        0,
    );

    let row1 = start_row.min(new_row);
    let row2 = start_row.max(new_row) + extent_row;
    buf_signcols_count_range(buf, row1, row2, 0, K_TRUE);

    buf.with_marktree_mut(|mt| {
        marktree_move_region(
            mt, start_row, start_col, extent_row, extent_col, new_row, new_col,
        );
    });
    move_tracked(
        buf,
        Edit::MoveRegion {
            start: MTPos {
                row: start_row,
                col: start_col,
            },
            extent: MTPos {
                row: extent_row,
                col: extent_col,
            },
            new: MTPos {
                row: new_row,
                col: new_col,
            },
        },
    );

    buf_signcols_count_range(buf, row1, row2, 0, K_NONE);

    buf_updates_send_splice(
        buf,
        new_row,
        new_col,
        new_byte,
        0,
        0,
        0,
        extent_row,
        extent_col,
        extent_byte,
    );

    if undo == K_EXTMARK_UNDO {
        let Some(uh) = u_force_get_undo_header(buf) else {
            return;
        };

        let move_ = ExtmarkMove {
            start_row,
            start_col,
            extent_row,
            extent_col,
            new_row,
            new_col,
            start_byte,
            extent_byte,
            new_byte,
        };
        crate::undo::with_uhp_mut(buf, uh, |h| {
            h.uh_extmark.push(ExtmarkUndoObject::Move(move_));
        });
    }
}

/// Which way a [`SpliceTracker`] position moves when text is inserted at
/// it, like an extmark's `right_gravity`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gravity {
    /// Stays before the inserted text.
    Left,
    /// Moves after the inserted text.
    Right,
}

struct TrackedSet {
    id: u64,
    points: Vec<(MTPos, Gravity)>,
    rows: Vec<RowStarts>,
}

/// The positions that [`SpliceTracker`]s keep in a buffer.
#[derive(Default)]
pub struct SpliceTrackers {
    next_id: u64,
    sets: Vec<TrackedSet>,
}

/// Keeps positions in a buffer where extmarks would be: `N` points with
/// their own gravity, and the starts of a range of rows with right gravity.
///
/// The positions follow every splice of the buffer's text, including the
/// ones undo and redo make, until the tracker is dropped. They are not
/// marks: the extmark API, decorations and `on_bytes` do not see them, and
/// undo does not restore a position inside deleted text. Freeing the
/// buffer's extmarks forgets them.
#[must_use]
pub struct SpliceTracker<const N: usize> {
    buf: Weak<FileBuf>,
    id: u64,
}

impl<const N: usize> SpliceTracker<N> {
    pub fn new(buf: &FileBuf, points: [(MTPos, Gravity); N], rows: Range<i32>) -> Self {
        debug_assert!(
            std::ptr::eq(buf.self_weak.as_ptr(), buf),
            "tracked buffer is not shared"
        );
        let rows = (!rows.is_empty())
            .then(|| RowStarts {
                start: MTPos {
                    row: rows.start,
                    col: 0,
                },
                len: rows.end - rows.start,
            })
            .into_iter()
            .collect();
        let id = buf.with_splice_trackers_mut(|trackers| {
            let id = trackers.next_id;
            trackers.next_id += 1;
            trackers.sets.push(TrackedSet {
                id,
                points: Vec::from(points),
                rows,
            });
            id
        });
        Self {
            buf: buf.self_weak.clone(),
            id,
        }
    }

    fn with_set<R>(&self, buf: &FileBuf, f: impl FnOnce(&TrackedSet) -> R) -> Option<R> {
        if !std::ptr::eq(self.buf.as_ptr(), buf) {
            return None;
        }
        buf.with_splice_trackers(|trackers| {
            trackers.sets.iter().find(|set| set.id == self.id).map(f)
        })
    }

    /// Returns the points, or `None` when `buf` is not the tracked buffer or
    /// its extmarks were freed.
    pub fn positions(&self, buf: &FileBuf) -> Option<[MTPos; N]> {
        self.with_set(buf, |set| std::array::from_fn(|i| set.points[i].0))
    }

    /// Returns the rows that the row starts are on, as sorted ranges that
    /// neither overlap nor touch, or `None` like [`Self::positions`].
    pub fn rows(&self, buf: &FileBuf) -> Option<Vec<Range<i32>>> {
        self.with_set(buf, |set| {
            let mut rows: Vec<Range<i32>> = set
                .rows
                .iter()
                .map(|part| part.start.row..part.start.row + part.len)
                .collect();
            rows.sort_unstable_by_key(|rows| rows.start);
            rows.dedup_by(|next, prev| {
                let joined = next.start <= prev.end;
                if joined {
                    prev.end = prev.end.max(next.end);
                }
                joined
            });
            rows
        })
    }
}

impl<const N: usize> Drop for SpliceTracker<N> {
    fn drop(&mut self) {
        if let Some(buf) = self.buf.upgrade() {
            buf.with_splice_trackers_mut(|trackers| {
                trackers.sets.retain(|set| set.id != self.id);
            });
        }
    }
}

/// A change that moves extmarks.
#[derive(Clone, Copy)]
enum Edit<'a> {
    Splice {
        start: MTPos,
        old_extent: MTPos,
        new_extent: MTPos,
    },
    MoveRegion {
        start: MTPos,
        extent: MTPos,
        new: MTPos,
    },
    Reorder {
        start_row: i32,
        rows: &'a [i32],
    },
}

impl Edit<'_> {
    fn pos(self, pos: MTPos, gravity: Gravity) -> MTPos {
        let right_gravity = gravity == Gravity::Right;
        match self {
            Self::Splice {
                start,
                old_extent,
                new_extent,
            } => marktree_splice_pos(pos, right_gravity, start, old_extent, new_extent),
            Self::MoveRegion { start, extent, new } => {
                marktree_move_region_pos(pos, right_gravity, start, extent, new)
            }
            Self::Reorder { start_row, rows } => {
                marktree_reorder_pos(pos, right_gravity, start_row, rows)
            }
        }
    }

    fn row_starts(self, starts: RowStarts, emit: &mut impl FnMut(RowStarts)) {
        match self {
            Self::Splice {
                start,
                old_extent,
                new_extent,
            } => starts.splice(start, old_extent, new_extent, emit),
            Self::MoveRegion { start, extent, new } => {
                starts.move_region(start, extent, new, emit);
            }
            Self::Reorder { start_row, rows } => starts.reorder(start_row, rows, emit),
        }
    }
}

/// Moves the positions tracked in `buf` like its extmarks.
fn move_tracked(buf: &FileBuf, edit: Edit<'_>) {
    buf.with_splice_trackers_mut(|trackers| {
        for set in &mut trackers.sets {
            set.follow(edit);
        }
    });
}

impl TrackedSet {
    /// Moves the positions like `edit` moves extmarks. Every splice calls
    /// [`move_tracked`], and few have trackers, so this stays out of line.
    #[inline(never)]
    fn follow(&mut self, edit: Edit<'_>) {
        for (pos, gravity) in &mut self.points {
            *pos = edit.pos(*pos, *gravity);
        }
        let parts = self.rows.len();
        for i in 0..parts {
            let mut first = true;
            edit.row_starts(self.rows[i], &mut |part| {
                if std::mem::take(&mut first) {
                    self.rows[i] = part;
                } else {
                    self.rows.push(part);
                }
            });
        }
        if self.rows.len() > parts {
            RowStarts::merge(&mut self.rows);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marktree::marktree_put_test;

    #[test]
    fn extmark_undo_vec_and_map_destroy_work() {
        let v: ExtmarkUndoVec = vec![ExtmarkUndoObject::SavePos(ExtmarkSavePos {
            mark: 10,
            undo_row: 1,
            undo_col: 2,
            redo_row: 3,
            redo_col: 4,
            invalidated: false,
        })];
        assert_eq!(v.len(), 1);
        drop(v);
    }

    const ROWS: i32 = 5;
    const COLS: i32 = 4;
    const POINTS: usize = (ROWS * COLS * 2) as usize;

    /// A point of each gravity at every position of a grid.
    fn grid_points() -> [(MTPos, Gravity); POINTS] {
        std::array::from_fn(|i| {
            let cell = i as i32 / 2;
            let pos = MTPos {
                row: cell / COLS,
                col: cell % COLS,
            };
            (pos, [Gravity::Left, Gravity::Right][i % 2])
        })
    }

    fn mark_positions(buf: &FileBuf) -> [MTPos; POINTS] {
        buf.with_marktree(|mt| {
            std::array::from_fn(|i| marktree_lookup_ns(mt, 1, i as u32 + 1, false, None).pos)
        })
    }

    fn splice(buf: &FileBuf, start: (i32, Colnr), old: (i32, Colnr), new: (i32, Colnr)) {
        extmark_splice_impl(
            buf,
            start.0,
            start.1,
            0,
            old.0,
            old.1,
            0,
            new.0,
            new.1,
            0,
            K_EXTMARK_NO_UNDO,
        );
    }

    fn move_region(buf: &FileBuf, start: (i32, Colnr), extent: (i32, Colnr), new: (i32, Colnr)) {
        extmark_move_region(
            buf,
            start.0,
            start.1,
            0,
            extent.0,
            extent.1,
            0,
            new.0,
            new.1,
            0,
            K_EXTMARK_NO_UNDO,
        );
    }

    fn tracked_sets(buf: &FileBuf) -> usize {
        buf.with_splice_trackers(|trackers| trackers.sets.len())
    }

    /// The rows of the right-gravity marks at the start of `rows`, as sorted
    /// ranges that neither overlap nor touch.
    fn mark_rows(buf: &FileBuf, rows: Range<i32>) -> Vec<Range<i32>> {
        let mut rows: Vec<i32> = buf.with_marktree(|mt| {
            rows.map(|row| {
                let id = (row * COLS * 2 + 2) as u32;
                marktree_lookup_ns(mt, 1, id, false, None).pos.row
            })
            .collect()
        });
        rows.sort_unstable();
        rows.dedup();
        let mut runs: Vec<Range<i32>> = Vec::new();
        for row in rows {
            match runs.last_mut() {
                Some(run) if run.end == row => run.end += 1,
                _ => runs.push(row..row + 1),
            }
        }
        runs
    }

    #[test]
    fn row_order_finds_removed_rows_and_sources() {
        let order = RowOrder::new(6, vec![1, 2, 4]);
        assert_eq!(order.removed, vec![0..1, 3..4, 5..6]);
        assert!(order.sources.is_empty());

        let order = RowOrder::new(3, Vec::new());
        assert_eq!(order.removed, vec![0..3]);

        let order = RowOrder::new(5, vec![4, 1, 3]);
        assert_eq!(order.removed, vec![0..1, 2..3]);
        assert_eq!(*order.sources, [2, 0, 1]);
        assert_eq!(*order.destinations(), [1, 2, 0]);

        let order = RowOrder::new(3, vec![0, 1, 2]);
        assert!(order.removed.is_empty() && order.sources.is_empty());
    }

    #[test]
    fn tracked_positions_follow_extmarks() {
        let buf = FileBuf::new_rc();
        let points = grid_points();
        buf.with_marktree_mut(|mt| {
            for (i, (pos, gravity)) in points.iter().enumerate() {
                let right_gravity = *gravity == Gravity::Right;
                marktree_put_test(
                    mt,
                    1,
                    i as u32 + 1,
                    pos.row,
                    pos.col,
                    right_gravity,
                    -1,
                    -1,
                    false,
                    false,
                );
            }
        });
        let tracker = SpliceTracker::new(&buf, points, 1..ROWS);
        let check = |edit: &str| {
            assert_eq!(
                tracker.positions(&buf),
                Some(mark_positions(&buf)),
                "after {edit}"
            );
            assert_eq!(
                tracker.rows(&buf),
                Some(mark_rows(&buf, 1..ROWS)),
                "rows after {edit}"
            );
        };

        check("nothing");
        reorder_tree(&buf, 1, &RowOrder::new(3, vec![1, 2, 0]), true);
        check("reorder rows");
        reorder_tree(&buf, 1, &RowOrder::new(3, vec![1, 2, 0]), false);
        check("reorder rows back");
        reorder_tree(&buf, 1, &RowOrder::new(3, vec![1, 2, 0]), true);
        check("reorder rows again");
        splice(&buf, (1, 1), (0, 0), (0, 2));
        check("insert");
        splice(&buf, (2, 0), (0, 0), (2, 0));
        check("add rows");
        splice(&buf, (2, 2), (0, 0), (1, 0));
        check("split");
        move_region(&buf, (3, 0), (1, 0), (0, 0));
        check("move a row to the top");
        splice(&buf, (0, 3), (1, 0), (0, 0));
        check("join");
        splice(&buf, (1, 1), (2, 1), (0, 0));
        check("delete rows");
        splice(&buf, (0, 1), (1, 2), (2, 1));
        check("replace");
        move_region(&buf, (0, 0), (1, 0), (2, 0));
        check("move down");
        move_region(&buf, (2, 1), (1, 2), (0, 2));
        check("move up");
        reorder_tree(&buf, 0, &RowOrder::new(2, vec![1, 0]), false);
        check("swap rows");
        splice(&buf, (0, 0), (4, 0), (0, 0));
        check("delete all rows");
    }

    #[test]
    fn trackers_follow_only_their_buffer() {
        let buf = FileBuf::new_rc();
        let other = FileBuf::new_rc();
        let pos = MTPos { row: 1, col: 1 };
        let tracker = SpliceTracker::new(&buf, [(pos, Gravity::Left)], 0..2);
        let other_tracker = SpliceTracker::new(&other, [(pos, Gravity::Left)], 0..2);
        let other_rows = other_tracker.rows(&other);

        splice(&buf, (1, 0), (0, 0), (1, 0));
        assert_eq!(tracker.positions(&buf), Some([MTPos { row: 2, col: 1 }]));
        assert_eq!(tracker.rows(&buf), Some(vec![0..1, 2..3]));
        assert_eq!(tracker.positions(&other), None);
        assert_eq!(tracker.rows(&other), None);
        assert_eq!(other_tracker.positions(&other), Some([pos]));
        assert_eq!(other_tracker.rows(&other), other_rows);
    }

    #[test]
    fn dropping_a_tracker_forgets_only_its_positions() {
        let buf = FileBuf::new_rc();
        let pos = MTPos { row: 0, col: 0 };
        let outer = SpliceTracker::new(&buf, [(pos, Gravity::Right)], 0..0);
        {
            let inner = SpliceTracker::new(&buf, [(pos, Gravity::Left)], 0..0);
            assert_eq!(tracked_sets(&buf), 2);
            splice(&buf, (0, 0), (0, 0), (0, 2));
            assert_eq!(inner.positions(&buf), Some([pos]));
        }
        assert_eq!(tracked_sets(&buf), 1);
        splice(&buf, (0, 0), (0, 0), (0, 1));
        assert_eq!(outer.positions(&buf), Some([MTPos { row: 0, col: 3 }]));
        assert_eq!(outer.rows(&buf), Some(vec![]));
        drop(outer);
        assert_eq!(tracked_sets(&buf), 0);
    }

    #[test]
    fn freeing_extmarks_forgets_tracked_positions() {
        let buf = FileBuf::new_rc();
        let other = FileBuf::new_rc();
        let pos = MTPos { row: 0, col: 0 };
        let tracker = SpliceTracker::new(&buf, [(pos, Gravity::Left)], 0..1);
        let other_tracker = SpliceTracker::new(&other, [(pos, Gravity::Left)], 0..1);

        extmark_free_all(&buf);
        assert_eq!(tracker.positions(&buf), None);
        assert_eq!(tracker.rows(&buf), None);
        assert_eq!(other_tracker.positions(&other), Some([pos]));
    }
}
