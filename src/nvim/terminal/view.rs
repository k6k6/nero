//! Reading positions across terminal reflow and synchronized history replay.

use super::anchor::{CONTEXT_BYTES, ContentAnchor, Found, Matcher};
use super::{TermId, TerminalViewAnchor, with_term};
use crate::buffer::FileBuf;
use crate::context::handle_get_window_opt;
use crate::cursor::{CursorPos, check_cursor_col, check_pos, equalpos};
use crate::globals::{WinPtr, curwin, for_all_tabpages_ptr, for_all_windows_in_tab_ptr};
use crate::mark::mark_mb_adjustpos;
use crate::memline::with_ml_buf_line;
use crate::mouse::vcol2col;
use crate::r#move::{scroll_cursor_bot, set_topline, update_topline};
use crate::normal::edit_state;
use crate::os::ghostty_vt::abi;

/// Only soft-wrap metadata is retained alongside the mirrored buffer, not text
/// or hashes. Ghostty's current grid may already contain the next replay when
/// we capture an anchor from the previous buffer contents.
#[derive(Default)]
pub(super) struct RowWraps(Vec<bool>);

impl RowWraps {
    pub fn get(&self, row: i32) -> bool {
        row.checked_sub(1)
            .and_then(|r| self.0.get(r as usize))
            .copied()
            .unwrap_or(false)
    }

    pub fn set(&mut self, row: usize, wrap: bool) {
        if self.0.len() <= row {
            self.0.resize(row + 1, false);
        }
        self.0[row] = wrap;
    }

    pub fn insert(&mut self, row: usize, wrap: bool) {
        if row < self.0.len() {
            self.0.insert(row, wrap);
        } else {
            self.set(row, wrap);
        }
    }

    pub fn delete(&mut self, count: usize) {
        self.0.drain(..count.min(self.0.len()));
    }

    pub fn truncate(&mut self, count: usize) {
        self.0.truncate(count);
    }
}

fn normalized(line: &[u8], wrap: bool) -> &[u8] {
    if wrap {
        line
    } else {
        // Width-dependent padding is not a content identity. Do not strip
        // spaces at soft breaks, where they are inside the logical text.
        let end = line.iter().rposition(|&b| b != b' ').map_or(0, |i| i + 1);
        &line[..end]
    }
}

fn wrap(term: TermId, row: i32) -> bool {
    with_term(term, |t| t.row_wraps.get(row))
}

fn capture_content(
    term: TermId,
    buf: &FileBuf,
    cursor: CursorPos,
    context: bool,
) -> Option<ContentAnchor> {
    let is_wrap = wrap(term, cursor.lnum);
    let mut before = Vec::with_capacity(CONTEXT_BYTES);
    let mut after = Vec::with_capacity(CONTEXT_BYTES);
    let mut valid = true;
    with_ml_buf_line(buf, cursor.lnum, |line| {
        let line = normalized(line, is_wrap);
        let col = cursor.col.max(0) as usize;
        if col > line.len() || (col == line.len() && is_wrap) {
            valid = false;
            return;
        }
        before.extend_from_slice(&line[col.saturating_sub(CONTEXT_BYTES)..col]);
        after.extend_from_slice(&line[col..(col + CONTEXT_BYTES).min(line.len())]);
        if after.len() < CONTEXT_BYTES && !is_wrap {
            after.push(b'\n');
        }
    });
    if !valid {
        return None;
    }
    if before.len() < CONTEXT_BYTES && cursor.lnum > 1 {
        let prev_wrap = wrap(term, cursor.lnum - 1);
        if !context && !prev_wrap {
            before.insert(0, b'\n');
        } else {
            let left = CONTEXT_BYTES - before.len();
            with_ml_buf_line(buf, cursor.lnum - 1, |line| {
                let line = normalized(line, prev_wrap);
                let size = left.saturating_sub(usize::from(!prev_wrap));
                let mut prefix = line[line.len().saturating_sub(size)..].to_vec();
                if !prev_wrap {
                    prefix.push(b'\n');
                }
                prefix.extend_from_slice(&before);
                before = prefix;
            });
        }
    }
    if after.len() < CONTEXT_BYTES
        && cursor.lnum < buf.b_ml.ml_line_count.get()
        && (context || is_wrap)
    {
        let next_wrap = wrap(term, cursor.lnum + 1);
        with_ml_buf_line(buf, cursor.lnum + 1, |line| {
            let line = normalized(line, next_wrap);
            let size = CONTEXT_BYTES - after.len();
            after.extend_from_slice(&line[..size.min(line.len())]);
            if after.len() < CONTEXT_BYTES && !next_wrap {
                after.push(b'\n');
            }
        });
    }
    let offset = before.len();
    before.extend(after);
    ContentAnchor::new(before, offset)
}

fn scan(
    term: TermId,
    buf: &FileBuf,
    anchors: &[ContentAnchor],
    reflow_anchors: &[ContentAnchor],
    first: i32,
    last: i32,
) -> (Vec<Found>, Vec<Found>) {
    let mut matcher = Matcher::new(anchors);
    let mut reflow_matcher = Matcher::new(reflow_anchors);
    for row in first..=last {
        let is_wrap = wrap(term, row);
        with_ml_buf_line(buf, row, |line| {
            let line = normalized(line, is_wrap);
            for (col, &byte) in line.iter().enumerate() {
                matcher.push(
                    byte,
                    CursorPos {
                        lnum: row,
                        col: col as i32,
                        coladd: 0,
                    },
                );
            }
            if !reflow_anchors.is_empty() {
                let first = line.iter().position(|&b| b != b' ').unwrap_or(line.len());
                let last = line
                    .iter()
                    .rposition(|&b| b != b' ')
                    .map_or(first, |i| i + 1);
                for (col, &byte) in line.iter().enumerate().take(last).skip(first) {
                    reflow_matcher.push(
                        byte,
                        CursorPos {
                            lnum: row,
                            col: col as i32,
                            coladd: 0,
                        },
                    );
                }
            }
            if !is_wrap {
                matcher.push(
                    b'\n',
                    CursorPos {
                        lnum: row,
                        col: line.len() as i32,
                        coladd: 0,
                    },
                );
            }
        });
        if matcher.ambiguous() && reflow_matcher.ambiguous() {
            break;
        }
    }
    (matcher.found, reflow_matcher.found)
}

enum ReadingTarget {
    Window {
        win: WinPtr,
        skipcol: i32,
        leftcol: i32,
        curswant: i32,
        set_curswant: bool,
    },
    Topline(WinPtr),
    WinInfo(WinPtr),
    LastCursor,
}

impl ReadingTarget {
    fn same_target(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Window { win: left, .. }, Self::Window { win: right, .. })
            | (Self::Topline(left), Self::Topline(right))
            | (Self::WinInfo(left), Self::WinInfo(right)) => left == right,
            (Self::LastCursor, Self::LastCursor) => true,
            _ => false,
        }
    }
}

/// Independent neighbors bracket the original logical line without including
/// its text. This remains useful when that line is replaced or deleted. Each
/// anchor is bounded just like the ordinary content anchors; no history copy.
struct ReadingRange {
    before: ContentAnchor,
    after: ContentAnchor,
    offset: usize,
}

fn logical_range(term: TermId, buf: &FileBuf, row: i32) -> (i32, i32) {
    let mut first = row;
    let mut last = row;
    while first > 1 && wrap(term, first - 1) {
        first -= 1;
    }
    while last < buf.b_ml.ml_line_count.get() && wrap(term, last) {
        last += 1;
    }
    (first, last)
}

impl ReadingRange {
    fn capture(term: TermId, buf: &FileBuf, cursor: CursorPos) -> Option<Self> {
        let (first, last) = logical_range(term, buf, cursor.lnum);
        if first <= 1 || last >= buf.b_ml.ml_line_count.get() {
            return None;
        }
        let neighbor = |lnum| {
            capture_content(
                term,
                buf,
                CursorPos {
                    lnum,
                    col: 0,
                    coladd: 0,
                },
                false,
            )
        };
        let mut offset = cursor.col.max(0) as usize;
        for row in first..cursor.lnum {
            with_ml_buf_line(buf, row, |line| offset = offset.saturating_add(line.len()));
        }
        Some(Self {
            before: neighbor(first - 1)?,
            after: neighbor(last + 1)?,
            offset,
        })
    }

    fn resolve(
        &self,
        term: TermId,
        buf: &FileBuf,
        before: Found,
        after: Found,
    ) -> Option<CursorPos> {
        // Both neighbors must be unique across ALL history, and remain in
        // order. A short local match or a single surviving neighbor is not
        // evidence of a replacement interval.
        let first = logical_range(term, buf, before.unique()?.lnum).1 + 1;
        let next = logical_range(term, buf, after.unique()?.lnum).0;
        if first > next {
            return None;
        }
        let last = if first == next {
            // Deleted line: land on the following logical line, as an ordinary
            // buffer deletion does, retaining the original logical byte column.
            logical_range(term, buf, next).1
        } else {
            let last = logical_range(term, buf, first).1;
            // Several new logical lines leave multiple plausible targets. Do
            // not interpolate their row numbers or choose a nearest match.
            if last + 1 != next {
                return None;
            }
            last
        };
        let mut offset = self.offset;
        let mut row = first;
        while row < last {
            let size = with_ml_buf_line(buf, row, |line| line.len());
            if offset < size {
                break;
            }
            offset -= size;
            row += 1;
        }
        Some(CursorPos {
            lnum: row,
            col: offset.min(i32::MAX as usize) as i32,
            coladd: 0,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ResizePhase {
    AwaitingResize,
    AwaitingRedraw,
    Replaying,
    Restored,
}

struct ResizeReading {
    original: CursorPos,
    phase: ResizePhase,
    generation: u64,
    topline: i32,
}

struct ReadingPosition {
    target: ReadingTarget,
    cursor: CursorPos,
    after_delete: CursorPos,
    content: Option<(ContentAnchor, ContentAnchor)>,
    range: Option<ReadingRange>,
    grid_top: Option<i32>,
    resize: Option<ResizeReading>,
}

pub(super) struct ReadingViews {
    positions: Vec<ReadingPosition>,
    reflow: bool,
}

impl ReadingViews {
    pub(super) fn capture(term: TermId, buf: &FileBuf, reflow: bool) -> Self {
        let mut targets = Vec::new();
        let last = buf.b_ml.ml_line_count.get();
        for tab in for_all_tabpages_ptr() {
            for win in for_all_windows_in_tab_ptr(&tab) {
                if win.w_buffer.get() != buf
                    || (win == curwin()
                        && (super::is_focused(term) || edit_state().visual_global.active.get()))
                {
                    continue;
                }
                let cursor = win.w_cursor.get();
                if !(1..last).contains(&cursor.lnum) {
                    continue;
                }
                targets.push((
                    ReadingTarget::Window {
                        skipcol: win.w_skipcol.get(),
                        leftcol: win.w_leftcol.get(),
                        curswant: win.w_curswant.get(),
                        set_curswant: win.w_set_curswant.get(),
                        win: win.clone(),
                    },
                    cursor,
                ));
                targets.push((
                    ReadingTarget::Topline(win.clone()),
                    CursorPos {
                        lnum: win.w_topline.get(),
                        col: 0,
                        coladd: 0,
                    },
                ));
            }
        }
        // Release WinInfo's borrow before reading any buffer text.
        buf.with_wininfo(|info| {
            targets.extend(info.iter().map(|entry| {
                (
                    ReadingTarget::WinInfo(entry.wi_win.clone()),
                    entry.wi_mark.mark,
                )
            }));
        });
        targets.push((ReadingTarget::LastCursor, buf.b_last_cursor.mark.get()));
        Self {
            positions: targets
                .into_iter()
                .filter_map(|(target, cursor)| {
                    // Tail positions keep following output; unset marks are not readers.
                    (1..last).contains(&cursor.lnum).then(|| ReadingPosition {
                        content: capture_content(term, buf, cursor, false)
                            .zip(capture_content(term, buf, cursor, true)),
                        range: ReadingRange::capture(term, buf, cursor),
                        target,
                        cursor,
                        after_delete: cursor,
                        grid_top: None,
                        resize: None,
                    })
                })
                .collect(),
            reflow,
        }
    }

    pub(super) fn resized_window(
        &mut self,
        term: TermId,
        buf: &FileBuf,
        win: WinPtr,
        generation: u64,
    ) {
        self.unmoved(term, buf);
        let original = self.positions.iter().find_map(|position| {
            if matches!(&position.target, ReadingTarget::Window { win: saved, .. } if *saved == win)
            {
                position
                    .resize
                    .as_ref()
                    .filter(|resize| resize.phase != ResizePhase::Restored)
                    .map(|resize| resize.original)
            } else {
                None
            }
        });
        self.positions.retain(|position| {
            !matches!(&position.target,
                ReadingTarget::Window { win: saved, .. } | ReadingTarget::Topline(saved)
                if *saved == win)
        });
        let cursor = win.w_cursor.get();
        let topline = win.w_topline.get();
        self.positions.push(ReadingPosition {
            target: ReadingTarget::Window {
                skipcol: win.w_skipcol.get(),
                leftcol: win.w_leftcol.get(),
                curswant: win.w_curswant.get(),
                set_curswant: win.w_set_curswant.get(),
                win,
            },
            cursor,
            after_delete: cursor,
            content: None,
            range: None,
            grid_top: None,
            resize: Some(ResizeReading {
                original: original.unwrap_or(cursor),
                phase: ResizePhase::AwaitingResize,
                generation,
                topline,
            }),
        });
    }

    pub(super) fn pending_resize(&self) -> bool {
        self.positions.iter().any(|position| {
            position
                .resize
                .as_ref()
                .is_some_and(|resize| resize.phase != ResizePhase::Restored)
        })
    }

    pub(super) fn resize_applied(&mut self) {
        for position in &mut self.positions {
            if let Some(resize) = &mut position.resize
                && resize.phase == ResizePhase::AwaitingResize
            {
                resize.phase = ResizePhase::AwaitingRedraw;
            }
        }
    }

    /// Keep the numeric viewport selected by normal window geometry rules,
    /// not a content anchor. An intermediate ED3 must not replace it by row 1.
    pub(super) fn save_resize_topline(&mut self) {
        for position in &mut self.positions {
            if let Some(resize) = &mut position.resize
                && resize.phase == ResizePhase::AwaitingRedraw
                && let ReadingTarget::Window { win, .. } = &position.target
            {
                resize.topline = win.w_topline.get();
            }
        }
    }

    /// A mode-2026 frame may only redraw the input area before the actual
    /// resize response. Do not consume numeric rows until history is replayed.
    pub(super) fn resize_redraw(&mut self, changed: bool, finished: bool) {
        for position in &mut self.positions {
            if let Some(resize) = &mut position.resize {
                if changed && resize.phase != ResizePhase::AwaitingResize {
                    resize.phase = ResizePhase::Replaying;
                }
                if finished && resize.phase == ResizePhase::Replaying {
                    resize.phase = ResizePhase::Restored;
                }
            }
        }
    }

    /// Plain output after pure reflow is independent of a history redraw.
    /// Relinquish its waiting resize policy before ordinary tail following;
    /// positions already inside an ED3 replay still retain their original row.
    pub(super) fn release_for_plain_output(&mut self) {
        self.positions.retain(|position| {
            position
                .resize
                .as_ref()
                .is_none_or(|resize| resize.phase != ResizePhase::AwaitingRedraw)
        });
    }

    pub(super) fn resizing_window(&self, win: &WinPtr) -> bool {
        self.positions.iter().any(|position| {
            position.resize.is_some()
                && matches!(&position.target, ReadingTarget::Window { win: reader, .. } if reader.handle == win.handle)
        })
    }

    pub(super) fn resize_generation(&self) -> Option<u64> {
        self.positions
            .iter()
            .filter_map(|position| position.resize.as_ref().map(|resize| resize.generation))
            .max()
    }

    pub(super) fn forget_window(&mut self, window: &WinPtr) {
        self.positions.retain(|position| {
            !matches!(&position.target,
                ReadingTarget::Window { win, .. } | ReadingTarget::Topline(win)
                if win == window)
        });
    }

    pub(super) fn retain_resized(&mut self) {
        self.positions.retain(|position| position.resize.is_some());
    }

    /// A window can become a reader after leaving Terminal mode or opening a
    /// split. Retain existing replay snapshots, but do not let those snapshots
    /// prevent newly eligible windows from using their grid anchors on resize.
    pub(super) fn capture_new(&mut self, term: TermId, buf: &FileBuf, reflow: bool) {
        self.unmoved(term, buf);
        let current = Self::capture(term, buf, reflow);
        for position in current.positions {
            if matches!(&position.target, ReadingTarget::Topline(win)
                if self.positions.iter().any(|saved| saved.resize.is_some()
                    && matches!(&saved.target, ReadingTarget::Window { win: reader, .. } if reader == win)))
            {
                continue;
            }
            if !self
                .positions
                .iter()
                .any(|saved| saved.target.same_target(&position.target))
            {
                self.positions.push(position);
            }
        }
        self.reflow |= reflow;
    }

    /// Mirror actual head deletions, including those caused by reflow, before
    /// mark_adjust_buf invokes callbacks. Callback moves always take priority.
    pub(super) fn deleted(&mut self, count: i32) {
        for position in &mut self.positions {
            let cursor = &mut position.after_delete;
            if cursor.lnum > count {
                cursor.lnum -= count;
            } else if matches!(position.target, ReadingTarget::LastCursor) {
                cursor.lnum = 0;
            } else {
                cursor.lnum = 1;
                cursor.col = 0;
            }
        }
    }

    pub(super) fn unmoved(&mut self, term: TermId, buf: &FileBuf) {
        self.positions.retain(|position| {
            let current = match &position.target {
                ReadingTarget::Window { win, .. } => {
                    if handle_get_window_opt(win.handle).as_ref() != Some(win)
                        || win.w_buffer.get() != buf
                        || (*win == curwin()
                            && (super::is_focused(term) || edit_state().visual_global.active.get()))
                    {
                        return false;
                    }
                    Some(win.w_cursor.get())
                }
                ReadingTarget::Topline(win) => {
                    let Some(win) = handle_get_window_opt(win.handle) else {
                        return false;
                    };
                    if win.w_buffer.get() != buf {
                        return false;
                    }
                    Some(CursorPos {
                        lnum: win.w_topline.get(),
                        col: 0,
                        coladd: 0,
                    })
                }
                ReadingTarget::WinInfo(win) => buf.with_wininfo(|info| {
                    info.iter()
                        .find(|entry| entry.wi_win == *win)
                        .map(|entry| entry.wi_mark.mark)
                }),
                ReadingTarget::LastCursor => Some(buf.b_last_cursor.mark.get()),
            };
            current.is_some_and(|cursor| equalpos(cursor, position.after_delete))
        });
        // A callback/user cursor move also relinquishes this window's view.
        let windows: Vec<_> = self
            .positions
            .iter()
            .filter_map(|position| {
                if let ReadingTarget::Window { win, .. } = &position.target {
                    Some(win.handle)
                } else {
                    None
                }
            })
            .collect();
        self.positions.retain(|position| {
            !matches!(&position.target, ReadingTarget::Topline(win) if !windows.contains(&win.handle))
        });
    }

    pub(super) fn resolve(
        mut self,
        term: TermId,
        buf: &FileBuf,
        grids: &[TerminalViewAnchor],
        trust_grid: bool,
    ) -> Self {
        self.unmoved(term, buf);
        self.reflow |= trust_grid;

        let mut anchors = Vec::new();
        let mut pending = Vec::new();
        for (i, position) in self.positions.iter_mut().enumerate() {
            position.grid_top = None;
            if position.resize.is_some() {
                // A resized window keeps its numeric row through the replay,
                // including forced partial refreshes, never its old text pin.
                continue;
            }
            if trust_grid
                && let ReadingTarget::Window { win, .. } = &position.target
                && let Some(grid) = grids.iter().find(|g| g.win == win.handle)
                && let Ok(Some(cursor)) = grid.cursor.point(abi::POINT_TAG_SCREEN)
            {
                let lnum = (cursor.y as i32 + 1).min(buf.b_ml.ml_line_count.get());
                position.cursor = CursorPos {
                    lnum,
                    col: vcol2col(win, lnum, i32::from(cursor.x), None),
                    coladd: 0,
                };
                position.grid_top = grid
                    .topline
                    .point(abi::POINT_TAG_SCREEN)
                    .ok()
                    .flatten()
                    .map(|p| p.y as i32 + 1);
                continue;
            }
            if trust_grid
                && let ReadingTarget::Topline(win) = &position.target
                && let Some(grid) = grids.iter().find(|g| g.win == win.handle)
                && let Ok(Some(topline)) = grid.topline.point(abi::POINT_TAG_SCREEN)
            {
                position.cursor.lnum = (topline.y as i32 + 1).min(buf.b_ml.ml_line_count.get());
                continue;
            }
            let Some((core, context)) = &position.content else {
                continue;
            };
            // Common pi repaint: the bounded content is still at the saved
            // position. No relocation or history traversal is needed, even if
            // identical contexts also exist elsewhere.
            if position.cursor.lnum <= buf.b_ml.ml_line_count.get()
                && capture_content(term, buf, position.cursor, false).as_ref() == Some(core)
            {
                continue;
            }
            let mut keys = [0; 2];
            for (key, content) in keys.iter_mut().zip([core, context]) {
                *key = anchors
                    .iter()
                    .position(|a| a == content)
                    .unwrap_or_else(|| {
                        anchors.push(content.clone());
                        anchors.len() - 1
                    });
            }
            let range_keys = position.range.as_ref().map(|range| {
                let mut keys = [0; 2];
                for (key, content) in keys.iter_mut().zip([&range.before, &range.after]) {
                    *key = anchors
                        .iter()
                        .position(|a| a == content)
                        .unwrap_or_else(|| {
                            anchors.push(content.clone());
                            anchors.len() - 1
                        });
                }
                keys
            });
            pending.push((i, keys, range_keys));
        }
        if pending.is_empty() {
            return self;
        }

        // A local match only bypasses the global scan if it keeps the original
        // position. Relocation requires uniqueness across all history; a local
        // occurrence must not hide an identical, distant one.
        let last = buf.b_ml.ml_line_count.get();
        let mut ranges: Vec<_> = pending
            .iter()
            .map(|&(i, _, _)| {
                let row = self.positions[i].cursor.lnum.min(last);
                ((row - 16).max(1), (row + 16).min(last))
            })
            .collect();
        ranges.sort_unstable();
        let mut local = vec![Found::default(); anchors.len()];
        let mut merged: Vec<(i32, i32)> = Vec::new();
        for (first, stop) in ranges {
            if let Some(previous) = merged.last_mut()
                && first <= previous.1 + 1
            {
                previous.1 = previous.1.max(stop);
            } else {
                merged.push((first, stop));
            }
        }
        for (first, stop) in merged {
            let (found, _) = scan(term, buf, &anchors, &[], first, stop);
            for (target, found) in local.iter_mut().zip(found) {
                if target.first.is_none() {
                    target.first = found.first;
                }
                if target.second.is_none() {
                    target.second = found.second;
                }
            }
        }
        pending.retain(|&(i, keys, _)| {
            !keys
                .into_iter()
                .flat_map(|key| [local[key].first, local[key].second])
                .flatten()
                .any(|p| equalpos(p, self.positions[i].cursor))
        });
        if !pending.is_empty() {
            // The strict and application-reflow representations share one
            // full buffer traversal, rather than one search per window.
            let reflow: Vec<_> = if self.reflow {
                anchors.iter().map(ContentAnchor::without_layout).collect()
            } else {
                vec![None; anchors.len()]
            };
            let reflow_keys: Vec<_> = reflow
                .iter()
                .enumerate()
                .filter_map(|(i, anchor)| anchor.as_ref().map(|_| i))
                .collect();
            let reflow_anchors: Vec<_> = reflow.into_iter().flatten().collect();
            let (found, reflow_found) = scan(term, buf, &anchors, &reflow_anchors, 1, last);
            let reflow_found: Vec<_> = (0..anchors.len())
                .map(|i| {
                    reflow_keys
                        .iter()
                        .position(|&key| key == i)
                        .map_or_else(Found::default, |index| reflow_found[index])
                })
                .collect();
            for (i, [core, context], range_keys) in pending {
                let cursor = found[core]
                    .unique()
                    .or_else(|| found[core].second.and_then(|_| found[context].unique()))
                    .or_else(|| {
                        // Repeated exact lines may have a unique context once
                        // application layout is removed. Require that context
                        // AND the unchanged exact line, not a looser short match.
                        found[core].second?;
                        let cursor = reflow_found[context].unique()?;
                        (capture_content(term, buf, cursor, false).as_ref() == Some(&anchors[core]))
                            .then_some(cursor)
                    })
                    .or_else(|| {
                        // A looser short match still cannot override an
                        // ambiguous exact match without that unique context.
                        if found[core].first.is_some() {
                            return None;
                        }
                        reflow_found[core].unique().or_else(|| {
                            reflow_found[core]
                                .second
                                .and_then(|_| reflow_found[context].unique())
                        })
                    })
                    .or_else(|| {
                        let [before, after] = range_keys?;
                        self.positions[i].range.as_ref()?.resolve(
                            term,
                            buf,
                            found[before],
                            found[after],
                        )
                    });
                if let Some(mut cursor) = cursor {
                    cursor.coladd = self.positions[i].cursor.coladd;
                    self.positions[i].cursor = cursor;
                }
                // Without a unique content match or a proven single-line
                // replacement/deletion interval, deliberately keep the old row.
            }
        }
        self
    }

    pub(super) fn restore(&mut self, buf: &FileBuf) {
        for position in &mut self.positions {
            let mut cursor = position
                .resize
                .as_ref()
                .map_or(position.cursor, |resize| resize.original);
            check_pos(buf, &mut cursor);
            mark_mb_adjustpos(buf, &mut cursor);
            position.after_delete = cursor;
            match &position.target {
                ReadingTarget::Window {
                    win,
                    skipcol,
                    leftcol,
                    curswant,
                    set_curswant,
                } => {
                    win.w_cursor.set(cursor);
                    win.w_skipcol.set(*skipcol);
                    win.w_leftcol.set(*leftcol);
                    win.w_curswant.set(*curswant);
                    win.w_set_curswant
                        .set(*set_curswant || position.grid_top.is_some());
                    check_cursor_col(win);
                    position.after_delete = win.w_cursor.get();
                    if let Some(resize) = &position.resize {
                        if resize.phase == ResizePhase::Replaying {
                            set_topline(win, resize.topline.min(buf.b_ml.ml_line_count.get()));
                        }
                        update_topline(win);
                        if resize.original.lnum > buf.b_ml.ml_line_count.get() {
                            scroll_cursor_bot(win, 0, true);
                        }
                    }
                }
                ReadingTarget::Topline(win) => {
                    set_topline(win, cursor.lnum);
                    position.after_delete = CursorPos {
                        lnum: win.w_topline.get(),
                        col: 0,
                        coladd: 0,
                    };
                }
                ReadingTarget::WinInfo(win) => buf.with_wininfo_mut(|info| {
                    if let Some(entry) = info.iter_mut().find(|entry| entry.wi_win == *win) {
                        entry.wi_mark.mark = cursor;
                    }
                }),
                ReadingTarget::LastCursor => buf.b_last_cursor.mark.set(cursor),
            }
        }
    }
}
