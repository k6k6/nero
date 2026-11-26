//! Reading positions across a synchronized clear-and-replay of terminal history.

use super::TermId;
use crate::buffer::FileBuf;
use crate::context::handle_get_window_opt;
use crate::cursor::{CursorPos, equalpos};
use crate::globals::{WinPtr, curwin, for_all_tabpages_ptr, for_all_windows_in_tab_ptr};
use crate::mark::{Fmarkv, mark_view_make};
use crate::mbyte::mb_check_adjust_col;
use crate::memline::{ml_get_buf_shared, with_ml_buf_line};
use crate::r#move::set_topline;
use crate::normal::edit_state;
use crate::option_vars::RcCStr;

struct ReadingAnchor {
    cursor: CursorPos,
    lines: Vec<RcCStr>,
    offset: i32,
}

impl ReadingAnchor {
    fn capture(buf: &FileBuf, cursor: CursorPos) -> Option<Self> {
        // Last-line positions follow output, including saved positions in hidden
        // buffers. Unset marks do not identify a reading position.
        if cursor.lnum < 1 || cursor.lnum >= buf.b_ml.ml_line_count.get() {
            return None;
        }
        let first = (cursor.lnum - 1).max(1);
        let anchor = Self {
            cursor,
            lines: (first..=cursor.lnum + 1)
                .map(|row| ml_get_buf_shared(buf, row))
                .collect(),
            offset: cursor.lnum - first,
        };
        // Repeated prompts/blank lines cannot identify which occurrence was read.
        anchor.find(buf)?;
        Some(anchor)
    }

    fn find(&self, buf: &FileBuf) -> Option<i32> {
        let mut found = None;
        let last = buf.b_ml.ml_line_count.get() - self.lines.len() as i32 + 1;
        for first in 1..=last {
            if self.lines.iter().enumerate().all(|(index, text)| {
                with_ml_buf_line(buf, first + index as i32, |line| line == text.to_bytes())
            }) {
                if found.is_some() {
                    return None;
                }
                found = Some(first + self.offset);
            }
        }
        found
    }
}

enum ReadingTarget {
    Window {
        win: WinPtr,
        view: Fmarkv,
        leftcol: i32,
        curswant: i32,
        set_curswant: bool,
    },
    WinInfo(WinPtr),
    LastCursor,
}

struct ReadingPosition {
    target: ReadingTarget,
    anchor: ReadingAnchor,
    after_delete: CursorPos,
}

pub(super) struct ReadingViews(Vec<ReadingPosition>);

impl ReadingViews {
    pub(super) fn capture(term: TermId, buf: &FileBuf, deleted: i32) -> Self {
        let mut positions = Vec::new();
        for tab in for_all_tabpages_ptr() {
            for win in for_all_windows_in_tab_ptr(&tab) {
                if win.w_buffer.get() != buf
                    || (win == curwin()
                        && (super::is_focused(term) || edit_state().visual_global.active.get()))
                {
                    continue;
                }
                positions.push((
                    ReadingTarget::Window {
                        view: mark_view_make(&win, win.w_cursor.get()),
                        leftcol: win.w_leftcol.get(),
                        curswant: win.w_curswant.get(),
                        set_curswant: win.w_set_curswant.get(),
                        win: win.clone(),
                    },
                    win.w_cursor.get(),
                ));
            }
        }
        // Release the WinInfo borrow before reading buffer text.
        buf.with_wininfo(|info| {
            positions.extend(info.iter().map(|entry| {
                (
                    ReadingTarget::WinInfo(entry.wi_win.clone()),
                    entry.wi_mark.mark,
                )
            }));
        });
        positions.push((ReadingTarget::LastCursor, buf.b_last_cursor.mark.get()));
        Self(
            positions
                .into_iter()
                .filter_map(|(target, cursor)| {
                    let anchor = ReadingAnchor::capture(buf, cursor)?;
                    // Mirror mark_adjust_buf's deletion rules solely to detect
                    // later cursor moves by buffer update callbacks. Do not undo
                    // a callback's explicit move when restoring the reading view.
                    let mut after_delete = cursor;
                    if cursor.lnum <= deleted {
                        if matches!(target, ReadingTarget::LastCursor) {
                            after_delete.lnum = 0;
                        } else {
                            after_delete.lnum = 1;
                            after_delete.col = 0;
                        }
                    } else {
                        after_delete.lnum -= deleted;
                    }
                    Some(ReadingPosition {
                        target,
                        anchor,
                        after_delete,
                    })
                })
                .collect(),
        )
    }

    pub(super) fn resolve(mut self, term: TermId, buf: &FileBuf) -> Self {
        self.0.retain_mut(|position| {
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
                ReadingTarget::WinInfo(win) => buf.with_wininfo(|info| {
                    info.iter()
                        .find(|entry| entry.wi_win == *win)
                        .map(|entry| entry.wi_mark.mark)
                }),
                ReadingTarget::LastCursor => Some(buf.b_last_cursor.mark.get()),
            };
            if !current.is_some_and(|cursor| equalpos(cursor, position.after_delete)) {
                return false;
            }
            let Some(row) = position.anchor.find(buf) else {
                return false;
            };
            position.anchor.cursor.lnum = row;
            true
        });
        self
    }

    pub(super) fn restore(self, buf: &FileBuf) {
        for position in self.0 {
            let cursor = position.anchor.cursor;
            match position.target {
                ReadingTarget::Window {
                    win,
                    view,
                    leftcol,
                    curswant,
                    set_curswant,
                } => {
                    win.w_cursor.set(cursor);
                    set_topline(&win, (cursor.lnum - view.topline_offset).max(1));
                    win.w_skipcol.set(view.skipcol);
                    win.w_leftcol.set(leftcol);
                    win.w_curswant.set(curswant);
                    win.w_set_curswant.set(set_curswant);
                    mb_check_adjust_col(&win);
                }
                ReadingTarget::WinInfo(win) => buf.with_wininfo_mut(|info| {
                    if let Some(entry) = info.iter_mut().find(|entry| entry.wi_win == win) {
                        entry.wi_mark.mark = cursor;
                    }
                }),
                ReadingTarget::LastCursor => buf.b_last_cursor.mark.set(cursor),
            }
        }
    }
}
