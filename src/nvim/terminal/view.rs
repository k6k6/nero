//! Reading positions across a synchronized clear-and-replay of terminal history.

use super::TermId;
use crate::buffer::FileBuf;
use crate::context::handle_get_window_opt;
use crate::cursor::{CursorPos, check_cursor_col, check_pos, equalpos};
use crate::globals::{WinPtr, curwin, for_all_tabpages_ptr, for_all_windows_in_tab_ptr};
use crate::mark::{Fmarkv, mark_mb_adjustpos, mark_view_make};
use crate::r#move::set_topline;
use crate::normal::edit_state;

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
    cursor: CursorPos,
    after_delete: CursorPos,
}

pub(super) struct ReadingViews(Vec<ReadingPosition>);

impl ReadingViews {
    pub(super) fn capture(term: TermId, buf: &FileBuf, deleted: i32) -> Self {
        let mut positions = Vec::new();
        let last = buf.b_ml.ml_line_count.get();
        let mut save = |target, cursor: CursorPos| {
            // Last-line positions follow output; unset marks are not reading positions.
            if !(1..last).contains(&cursor.lnum) {
                return;
            }
            // Mirror mark_adjust_buf so a callback's explicit cursor move wins.
            let mut after_delete = cursor;
            if cursor.lnum > deleted {
                after_delete.lnum -= deleted;
            } else if matches!(target, ReadingTarget::LastCursor) {
                after_delete.lnum = 0;
            } else {
                after_delete.lnum = 1;
                after_delete.col = 0;
            }
            positions.push(ReadingPosition {
                target,
                cursor,
                after_delete,
            });
        };
        for tab in for_all_tabpages_ptr() {
            for win in for_all_windows_in_tab_ptr(&tab) {
                if win.w_buffer.get() != buf
                    || (win == curwin()
                        && (super::is_focused(term) || edit_state().visual_global.active.get()))
                {
                    continue;
                }
                let cursor = win.w_cursor.get();
                save(
                    ReadingTarget::Window {
                        view: mark_view_make(&win, cursor),
                        leftcol: win.w_leftcol.get(),
                        curswant: win.w_curswant.get(),
                        set_curswant: win.w_set_curswant.get(),
                        win,
                    },
                    cursor,
                );
            }
        }
        buf.with_wininfo(|info| {
            for entry in info {
                save(
                    ReadingTarget::WinInfo(entry.wi_win.clone()),
                    entry.wi_mark.mark,
                );
            }
        });
        save(ReadingTarget::LastCursor, buf.b_last_cursor.mark.get());
        Self(positions)
    }

    pub(super) fn unmoved(mut self, term: TermId, buf: &FileBuf) -> Self {
        self.0.retain(|position| {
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
            current.is_some_and(|cursor| equalpos(cursor, position.after_delete))
        });
        self
    }

    pub(super) fn restore(self, buf: &FileBuf) {
        for position in self.0 {
            let mut cursor = position.cursor;
            check_pos(buf, &mut cursor);
            mark_mb_adjustpos(buf, &mut cursor);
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
                    check_cursor_col(&win);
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
