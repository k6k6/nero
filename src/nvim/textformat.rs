//! Text formatting functions (`src/nvim/textformat.c`).
#![forbid(unsafe_code)]

use crate::change::{
    COM_END, COM_FIRST, COM_MIDDLE, COM_START, OPENLINE_COM_LIST, OPENLINE_DELSPACES,
    OPENLINE_DO_COM, OPENLINE_FORMAT, OPENLINE_KEEPTRAIL, OPENLINE_MARKFIX, del_bytes, del_char,
    get_leader_len, ins_bytes, ins_str, open_line,
};
use crate::charset::{ascii_isspace, ascii_iswhite, char2cells, getwhitecols_curline};
use crate::cursor::{
    Colnr, CursorPos, Linenr, check_cursor, check_cursor_col, coladvance, dec_cursor, gchar_cursor,
    get_cursor_line_len, get_cursor_line_slice, get_cursor_pos_slice, inc_cursor, pchar_cursor,
};
use crate::drawscreen::{UPD_INVERTED, UPD_VALID, redraw_curbuf_later};
use crate::eval::eval_expr_option_number;
use crate::eval::typval::K_CALLBACK_NONE_CONST;
use crate::eval::vars::{
    VV_CHAR, VV_COUNT, VV_LNUM, set_vim_var_char, set_vim_var_nr, set_vim_var_string,
};
use crate::globals::*;
use crate::indent::{
    INDENT_SET, K_FO_QCOMS, SIN_CHANGED, change_indent, get_expr_indent, get_indent,
    get_indent_lnum, get_lisp_indent, get_number_indent, set_indent,
};
use crate::indent_c::{check_linecomment, cindent_on, get_c_indent};
use crate::input::beep_flush;
use crate::insert::{
    INSCHAR_FORMAT, INSCHAR_NO_FEX, K_FO_AUTO, K_FO_INS_BLANK, K_FO_WHITE_PAR,
    backspace_until_column, beginline, get_nolist_virtcol, insertchar, set_can_cindent,
    undisplay_dollar,
};
use crate::mark::mark_col_adjust;
use crate::mbyte::{utf_allow_break, utf_allow_break_before, utf_iscomposing_first};
use crate::memline::{ml_get_len, ml_replace};
use crate::message::msgmore;
use crate::r#move::update_topline;
use crate::ops::do_join;
use crate::option::{K_BUF_OPT_FORMATEXPR, K_OPT_FORMATEXPR, OPT_LOCAL, was_set_insecurely};
use crate::option_vars::*;
use crate::os::input::line_breakcheck;
use crate::textobject::start_ps;
use crate::ui::ui_cursor_shape;
use crate::undo::{u_save, u_save_cursor};
use crate::window::win_fdccol_count;
use std::ffi::CStr;

const INSCHAR_DO_COM: i32 = 2;
const INSCHAR_COM_LIST: i32 = 16;

const K_FO_INS_VI: i32 = b'v' as i32;
const K_FO_MBYTE_BREAK: i32 = b'm' as i32;
const K_FO_ONE_LETTER: i32 = b'1' as i32;
const K_FO_PERIOD_ABBR: i32 = b'p' as i32;
const K_FO_QNUMBER: i32 = b'n' as i32;
const K_FO_QSECOND: i32 = b'2' as i32;
const K_FO_RIGOROUS_TW: i32 = b']' as i32;
const K_FO_WRAP: i32 = b't' as i32;
const K_FO_WRAP_COMS: i32 = b'c' as i32;

pub type InsArrow = i32;
use crate::ex_cmds::{BL_FIX, BL_WHITE};
use crate::ex_docmd::CMOD_LOCKMARKS;
use crate::extmark::TriState;
use crate::regexp::MAXCOL;
use crate::search::FORWARD;
use crate::state::{MODE_INSERT, MODE_NORMAL, VREPLACE_FLAG};

#[derive(Clone, Copy)]
pub struct Oparg {
    pub op_type: i32,
    pub regname: i32,
    pub motion_type: i32,
    pub motion_force: i32,
    pub use_reg_one: bool,
    pub inclusive: bool,
    pub end_adjusted: bool,
    pub start: CursorPos,
    pub end: CursorPos,
    pub cursor_start: CursorPos,
    pub restore_cursor: bool,
    pub line_count: Linenr,
    pub empty: bool,
    pub is_visual: bool,
    pub from_visual: bool,
    pub start_vcol: Colnr,
    pub end_vcol: Colnr,
    pub prev_opcount: i32,
    pub prev_count0: i32,
    pub excl_tr_ws: bool,
}

impl Oparg {
    pub const fn new() -> Self {
        Self {
            op_type: 0,
            regname: 0,
            motion_type: 0,
            motion_force: 0,
            use_reg_one: false,
            inclusive: false,
            end_adjusted: false,
            start: CursorPos::new(),
            end: CursorPos::new(),
            cursor_start: CursorPos::new(),
            restore_cursor: false,
            line_count: 0,
            empty: false,
            is_visual: false,
            from_visual: false,
            start_vcol: 0,
            end_vcol: 0,
            prev_opcount: 0,
            prev_count0: 0,
            excl_tr_ws: false,
        }
    }
}

impl Default for Oparg {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone)]
pub struct InsState {
    pub start: std::cell::Cell<CursorPos>,
    pub start_orig: std::cell::Cell<CursorPos>,
    pub start_textlen: std::cell::Cell<Colnr>,
    pub start_blank_vcol: std::cell::Cell<Colnr>,
    pub moved: std::cell::Cell<InsArrow>,
    pub stop_insert_mode: std::cell::Cell<bool>,
    pub can_cindent: std::cell::Cell<bool>,
    pub need_undo: std::cell::Cell<bool>,
    pub did_ai: std::cell::Cell<bool>,
    pub ai_col: std::cell::Cell<Colnr>,
    pub end_comment_pending: std::cell::Cell<i32>,
    pub did_si: std::cell::Cell<bool>,
    pub can_si: std::cell::Cell<bool>,
    pub can_si_back: std::cell::Cell<bool>,
    pub update_start_orig: std::cell::Cell<bool>,
    pub new_insert_skip: std::cell::Cell<i32>,
    pub did_restart_edit: std::cell::Cell<i32>,
    pub revins_on: std::cell::Cell<bool>,
    pub revins_chars: std::cell::Cell<i32>,
    pub revins_legal: std::cell::Cell<i32>,
    pub revins_scol: std::cell::Cell<i32>,
    pub dont_sync_undo: std::cell::Cell<TriState>,
    pub o_lnum: std::cell::Cell<Linenr>,
}

impl InsState {
    #[inline]
    pub fn restore_from(&self, other: &Self) {
        self.start.set(other.start.get());
        self.start_orig.set(other.start_orig.get());
        self.start_textlen.set(other.start_textlen.get());
        self.start_blank_vcol.set(other.start_blank_vcol.get());
        self.moved.set(other.moved.get());
        self.stop_insert_mode.set(other.stop_insert_mode.get());
        self.can_cindent.set(other.can_cindent.get());
        self.need_undo.set(other.need_undo.get());
        self.did_ai.set(other.did_ai.get());
        self.ai_col.set(other.ai_col.get());
        self.end_comment_pending
            .set(other.end_comment_pending.get());
        self.did_si.set(other.did_si.get());
        self.can_si.set(other.can_si.get());
        self.can_si_back.set(other.can_si_back.get());
        self.update_start_orig.set(other.update_start_orig.get());
        self.new_insert_skip.set(other.new_insert_skip.get());
        self.did_restart_edit.set(other.did_restart_edit.get());
        self.revins_on.set(other.revins_on.get());
        self.revins_chars.set(other.revins_chars.get());
        self.revins_legal.set(other.revins_legal.get());
        self.revins_scol.set(other.revins_scol.get());
        self.dont_sync_undo.set(other.dont_sync_undo.get());
        self.o_lnum.set(other.o_lnum.get());
    }
}

std::thread_local! {
    static DID_ADD_SPACE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[inline]
fn whitechar<C: crate::charset::AsciiInt>(cc: C) -> bool {
    ascii_iswhite(cc)
        && !utf_iscomposing_first(crate::mbyte::utf_slice2char(
            crate::cursor::get_cursor_pos_slice()
                .get(1..)
                .unwrap_or(&[]),
        ))
}

/// Return true if format option `x` is in effect (`has_format_option`).
pub fn has_format_option(x: i32) -> bool {
    if opt_vars().p_paste.get() {
        return false;
    }
    crate::strings::vim_haschr(&curbuf().b_p_fo.as_cstr(), x)
}

/// Format text at the current insert position (`internal_format`).
pub fn internal_format(
    textwidth: i32,
    mut second_indent: i32,
    flags: i32,
    format_only: bool,
    c: i32,
) {
    let mut cc: i32;
    let mut save_char: u8 = 0;
    let mut haveto_redraw = false;
    let fo_ins_blank = has_format_option(K_FO_INS_BLANK);
    let fo_multibyte = has_format_option(K_FO_MBYTE_BREAK);
    let fo_rigor_tw = has_format_option(K_FO_RIGOROUS_TW);
    let fo_white_par = has_format_option(K_FO_WHITE_PAR);
    let mut first_line = true;
    let mut leader_len: Colnr;
    let mut no_leader = false;
    let mut do_comments = (flags & INSCHAR_DO_COM) != 0;
    let has_lbr = curwin().w_onebuf_opt.wo_lbr.get();

    curwin().w_onebuf_opt.wo_lbr.set(false);

    if !curbuf().b_p_ai.get() && (edit_state().state_global.get() & VREPLACE_FLAG) == 0 {
        cc = gchar_cursor();
        if ascii_iswhite(cc) {
            save_char = cc as u8;
            pchar_cursor(b'x');
        }
    }

    while !input_state().got_int.get() {
        let mut startcol: i32;
        let mut foundcol: i32;
        let mut end_foundcol: i32 = 0;
        let mut orig_col: i32 = 0;
        let mut saved_text: Vec<u8> = Vec::new();
        let mut col: Colnr;
        let mut did_do_comment = false;

        let virtcol = get_nolist_virtcol() + char2cells(if c != 0 { c } else { gchar_cursor() });
        if virtcol <= textwidth {
            break;
        }

        if no_leader {
            do_comments = false;
        } else if (flags & INSCHAR_FORMAT) == 0 && has_format_option(K_FO_WRAP_COMS) {
            do_comments = true;
        }

        if do_comments {
            let line = crate::cursor::get_cursor_line_slice();
            leader_len = get_leader_len(&line, None, false, true);
            if leader_len == 0
                && curbuf().b_p_cin.get()
                && let Some(comment_start) = check_linecomment(&line)
            {
                leader_len = get_leader_len(
                    &line[(comment_start as usize).min(line.len())..],
                    None,
                    false,
                    true,
                );
                if leader_len != 0 {
                    leader_len += comment_start;
                }
            }
        } else {
            leader_len = 0;
        }

        if leader_len == 0 {
            no_leader = true;
        }
        if (flags & INSCHAR_FORMAT) == 0 && leader_len == 0 && !has_format_option(K_FO_WRAP) {
            break;
        }
        startcol = curwin().w_cursor.get().col;
        if startcol == 0 {
            break;
        }

        coladvance(&curwin(), textwidth);
        let wantcol = curwin().w_cursor.get().col;

        curwin().w_cursor.set_col(startcol);
        foundcol = 0;
        let mut skip_pos: i32 = 0;

        while (!fo_ins_blank && !has_format_option(K_FO_INS_VI))
            || (flags & INSCHAR_FORMAT) != 0
            || curwin().w_cursor.get().lnum != edit_state().ins_global.start.get().lnum
            || curwin().w_cursor.get().col >= edit_state().ins_global.start.get().col
        {
            if curwin().w_cursor.get().col == startcol && c != 0 {
                cc = c;
            } else {
                cc = gchar_cursor();
            }
            if whitechar(cc) {
                let end_col = curwin().w_cursor.get().col;

                let mut wcc = 0;
                while curwin().w_cursor.get().col > 0 && whitechar(cc) {
                    dec_cursor();
                    cc = gchar_cursor();

                    if wcc < 2 {
                        wcc += 1;
                    }
                }
                if curwin().w_cursor.get().col == 0 && whitechar(cc) {
                    break;
                }

                if has_format_option(K_FO_PERIOD_ABBR) && cc == b'.' as i32 && wcc < 2 {
                    continue;
                }

                if curwin().w_cursor.get().col < leader_len {
                    break;
                }

                if has_format_option(K_FO_ONE_LETTER) {
                    if curwin().w_cursor.get().col == 0 {
                        break;
                    }
                    if curwin().w_cursor.get().col <= leader_len {
                        break;
                    }
                    col = curwin().w_cursor.get().col;
                    dec_cursor();
                    cc = gchar_cursor();

                    if whitechar(cc) {
                        continue;
                    }
                    curwin().w_cursor.set_col(col);
                }

                inc_cursor();

                end_foundcol = end_col + 1;
                foundcol = curwin().w_cursor.get().col;
                if curwin().w_cursor.get().col <= wantcol {
                    break;
                }
            } else if (cc >= 0x100 || !utf_allow_break_before(cc)) && fo_multibyte {
                let mut ncc: i32;
                let mut allow_break: bool;

                if curwin().w_cursor.get().col != startcol {
                    if curwin().w_cursor.get().col < leader_len {
                        break;
                    }
                    col = curwin().w_cursor.get().col;
                    inc_cursor();
                    ncc = gchar_cursor();
                    allow_break = utf_allow_break(cc, ncc);

                    if curwin().w_cursor.get().col != skip_pos && allow_break {
                        foundcol = curwin().w_cursor.get().col;
                        end_foundcol = foundcol;
                        if curwin().w_cursor.get().col <= wantcol {
                            break;
                        }
                    }
                    curwin().w_cursor.set_col(col);
                }

                if curwin().w_cursor.get().col == 0 {
                    break;
                }

                ncc = cc;
                col = curwin().w_cursor.get().col;

                dec_cursor();
                cc = gchar_cursor();

                if whitechar(cc) {
                    continue;
                }
                if curwin().w_cursor.get().col < leader_len {
                    break;
                }

                curwin().w_cursor.set_col(col);
                skip_pos = curwin().w_cursor.get().col;

                allow_break = utf_allow_break(cc, ncc);

                if allow_break {
                    foundcol = curwin().w_cursor.get().col;
                    end_foundcol = foundcol;
                }
                if curwin().w_cursor.get().col <= wantcol {
                    let ncc_allow_break = utf_allow_break_before(ncc);

                    if allow_break {
                        break;
                    }
                    if !ncc_allow_break && !fo_rigor_tw {
                        if curwin().w_cursor.get().col == startcol {
                            end_foundcol = 0;
                            foundcol = 0;
                            break;
                        }

                        col = curwin().w_cursor.get().col;

                        inc_cursor();
                        cc = ncc;
                        ncc = gchar_cursor();
                        ncc = if ncc != 0 { ncc } else { c };

                        allow_break = utf_allow_break(cc, ncc);

                        if allow_break {
                            foundcol = if ncc == 0 {
                                0
                            } else {
                                curwin().w_cursor.get().col
                            };
                            end_foundcol = foundcol;
                            break;
                        }
                        curwin().w_cursor.set_col(col);
                    }
                }
            }
            if curwin().w_cursor.get().col == 0 {
                break;
            }
            dec_cursor();
        }

        if foundcol == 0 {
            curwin().w_cursor.set_col(startcol);
            break;
        }

        undisplay_dollar();

        if (edit_state().state_global.get() & VREPLACE_FLAG) != 0 {
            orig_col = startcol;
        } else {
            edit_state().replace_offset.set(startcol - end_foundcol);
        }

        curwin().w_cursor.set_col(foundcol);
        while {
            cc = gchar_cursor();
            whitechar(cc)
        } && (!fo_white_par || curwin().w_cursor.get().col < startcol)
        {
            inc_cursor();
        }
        startcol -= curwin().w_cursor.get().col;
        startcol = startcol.max(0);

        if (edit_state().state_global.get() & VREPLACE_FLAG) != 0 {
            let rem = get_cursor_pos_slice();
            let keep_len = (startcol as usize).min(rem.len());
            saved_text.reserve_exact(keep_len + 1);
            saved_text.extend_from_slice(&rem[..keep_len]);
            saved_text.push(0);
            curwin().w_cursor.set_col(orig_col);

            if !fo_white_par {
                backspace_until_column(foundcol);
            }
        } else if !fo_white_par {
            curwin().w_cursor.set_col(foundcol);
        }

        open_line(
            FORWARD,
            OPENLINE_DELSPACES
                + OPENLINE_MARKFIX
                + if fo_white_par { OPENLINE_KEEPTRAIL } else { 0 }
                + if do_comments { OPENLINE_DO_COM } else { 0 }
                + OPENLINE_FORMAT
                + if (flags & INSCHAR_COM_LIST) != 0 {
                    OPENLINE_COM_LIST
                } else {
                    0
                },
            if (flags & INSCHAR_COM_LIST) != 0 {
                second_indent
            } else {
                edit_state().old_indent.get()
            },
            Some(&mut did_do_comment),
        );
        if (flags & INSCHAR_COM_LIST) == 0 {
            edit_state().old_indent.set(0);
        }

        if did_do_comment {
            no_leader = false;
        }

        edit_state().replace_offset.set(0);
        if first_line {
            if (flags & INSCHAR_COM_LIST) == 0 {
                if second_indent < 0 && has_format_option(K_FO_QNUMBER) {
                    second_indent = get_number_indent(curwin().w_cursor.get().lnum - 1);
                }
                if second_indent >= 0 {
                    if (edit_state().state_global.get() & VREPLACE_FLAG) != 0 {
                        change_indent(INDENT_SET, second_indent, 0, true);
                    } else if leader_len > 0 && second_indent - leader_len > 0 {
                        let padding = second_indent - leader_len;
                        for _ in 0..padding {
                            ins_str(b" ", 1);
                        }
                    } else {
                        set_indent(second_indent, SIN_CHANGED);
                    }
                }
            }
            first_line = false;
        }

        if (edit_state().state_global.get() & VREPLACE_FLAG) != 0 {
            ins_bytes(&saved_text);
        } else {
            curwin().w_cursor.add_col(startcol);
            let len = get_cursor_line_len();
            curwin()
                .w_cursor
                .set_col(curwin().w_cursor.get().col.min(len));
        }

        haveto_redraw = true;
        set_can_cindent(true);
        edit_state().ins_global.did_ai.set(false);
        edit_state().ins_global.did_si.set(false);
        edit_state().ins_global.can_si.set(false);
        edit_state().ins_global.can_si_back.set(false);
        line_breakcheck();
    }

    if save_char != 0 {
        pchar_cursor(save_char);
    }

    curwin().w_onebuf_opt.wo_lbr.set(has_lbr);

    if !format_only && haveto_redraw {
        update_topline(&curwin());
        redraw_curbuf_later(UPD_VALID);
    }
}

fn fmt_check_par(
    lnum: Linenr,
    leader_len: &mut i32,
    leader_flags: &mut Option<crate::option_vars::RcCStr>,
    do_comments: bool,
) -> bool {
    let line_slice = crate::memline::ml_get_slice(lnum);
    if do_comments {
        *leader_flags = None;
        *leader_len = get_leader_len(&line_slice, Some(leader_flags), false, true);
    } else {
        *leader_len = 0;
        *leader_flags = None;
    }

    let mut is_com_end = false;
    if *leader_len > 0
        && let Some(ref flags_cstr) = *leader_flags
    {
        let flags_bytes = flags_cstr.to_bytes();
        let idx = flags_bytes
            .iter()
            .position(|&b| b == b':' || b == COM_END)
            .unwrap_or(flags_bytes.len());
        is_com_end = flags_bytes.get(idx) == Some(&COM_END);
    }

    let rem = &line_slice[(*leader_len as usize).min(line_slice.len())..];
    crate::charset::skipwhite_slice(rem).is_empty()
        || (*leader_len > 0 && is_com_end)
        || start_ps(lnum, 0, false)
}

fn ends_in_white(lnum: Linenr) -> bool {
    crate::memline::ml_get_slice(lnum)
        .last()
        .is_some_and(|&b| ascii_iswhite(i32::from(b)))
}

fn same_leader(
    lnum: Linenr,
    leader1_len: i32,
    leader1_flags: Option<&CStr>,
    leader2_len: i32,
    leader2_flags: Option<&CStr>,
) -> bool {
    if leader1_len == 0 {
        return leader2_len == 0;
    }

    if let Some(f1) = leader1_flags {
        for &b in f1.to_bytes() {
            if b == b':' {
                break;
            }
            if b == COM_FIRST {
                return leader2_len == 0;
            }
            if b == COM_END {
                return false;
            }
            if b == COM_START {
                let line_len = ml_get_len(lnum);
                if line_len <= leader1_len {
                    return false;
                }
                let Some(f2) = leader2_flags.filter(|_| leader2_len != 0) else {
                    return false;
                };
                for &b2 in f2.to_bytes() {
                    if b2 == b':' {
                        break;
                    }
                    if b2 == COM_MIDDLE {
                        return true;
                    }
                }
                return false;
            }
        }
    }

    let mut line1 = crate::memline::ml_get_slice(lnum).to_vec();
    line1.push(0);
    let mut idx1: i32 = 0;
    while ascii_iswhite(i32::from(line1[idx1 as usize])) {
        idx1 += 1;
    }
    let line2_slice = &crate::memline::ml_get_slice(lnum + 1)[..leader2_len.max(0) as usize];
    let mut idx2: i32 = 0;
    while idx2 < leader2_len {
        let b2 = line2_slice[idx2 as usize];
        if !ascii_iswhite(b2) {
            let c1 = line1[idx1 as usize];
            idx1 += 1;
            if c1 != b2 {
                break;
            }
        } else {
            while ascii_iswhite(i32::from(line1[idx1 as usize])) {
                idx1 += 1;
            }
        }
        idx2 += 1;
    }

    idx2 == leader2_len && idx1 == leader1_len
}

fn paragraph_start(lnum: Linenr) -> bool {
    let mut leader_len: i32 = 0;
    let mut leader_flags: Option<crate::option_vars::RcCStr> = None;
    let mut next_leader_len: i32 = 0;
    let mut next_leader_flags: Option<crate::option_vars::RcCStr> = None;

    if lnum <= 1 {
        return true;
    }
    if crate::memline::ml_get_slice(lnum - 1).is_empty() {
        return true;
    }
    let do_comments = has_format_option(K_FO_QCOMS);
    if fmt_check_par(lnum - 1, &mut leader_len, &mut leader_flags, do_comments) {
        return true;
    }

    if fmt_check_par(
        lnum,
        &mut next_leader_len,
        &mut next_leader_flags,
        do_comments,
    ) {
        return true;
    }

    if has_format_option(K_FO_WHITE_PAR) && !ends_in_white(lnum - 1) {
        return true;
    }
    if has_format_option(K_FO_QNUMBER) && get_number_indent(lnum) > 0 {
        return true;
    }
    if !same_leader(
        lnum - 1,
        leader_len,
        leader_flags.as_deref(),
        next_leader_len,
        next_leader_flags.as_deref(),
    ) {
        return true;
    }
    false
}

/// Auto-format from the current line until the end of the paragraph (`auto_format`).
pub fn auto_format(trailblank: bool, prev_line: bool) {
    if !has_format_option(K_FO_AUTO) {
        return;
    }

    let pos = curwin().w_cursor.get();
    let old_bytes = crate::cursor::get_cursor_line_slice();

    check_auto_format(false);

    let wasatend = pos.col == get_cursor_line_len();
    if !old_bytes.is_empty() && !trailblank && wasatend {
        dec_cursor();
        let mut cc = gchar_cursor();
        if !whitechar(cc) && curwin().w_cursor.get().col > 0 && has_format_option(K_FO_ONE_LETTER) {
            dec_cursor();
        }
        cc = gchar_cursor();
        if whitechar(cc) {
            curwin().w_cursor.set(pos);
            return;
        }
        curwin().w_cursor.set(pos);
    }

    if !old_bytes.is_empty()
        && !trailblank
        && !wasatend
        && pos.col > 0
        && (edit_state().state_global.get() & MODE_INSERT) != 0
        && crate::cursor::get_cursor_line_slice()
            .get((pos.col - 1) as usize)
            .is_some_and(|&b| whitechar(b))
    {
        curwin().w_cursor.set(pos);
        return;
    }

    if has_format_option(K_FO_WRAP_COMS)
        && !has_format_option(K_FO_WRAP)
        && get_leader_len(&crate::cursor::get_cursor_line_slice(), None, false, true) == 0
    {
        return;
    }

    if prev_line && !paragraph_start(curwin().w_cursor.get().lnum) {
        curwin().w_cursor.sub_lnum(1);
        if !u_save_cursor() {
            return;
        }
    }

    edit_state().saved_cursor.set(pos);
    format_lines(-1, false);
    curwin().w_cursor.set(edit_state().saved_cursor.get());
    {
        let mut v = edit_state().saved_cursor.get();
        v.lnum = 0;
        edit_state().saved_cursor.set(v);
    }

    if curwin().w_cursor.get().lnum > curbuf().b_ml.ml_line_count.get() {
        curwin()
            .w_cursor
            .set_lnum(curbuf().b_ml.ml_line_count.get());
        coladvance(&curwin(), MAXCOL);
    } else {
        check_cursor_col(&curwin());
    }

    if !wasatend && has_format_option(K_FO_WHITE_PAR) {
        let len = get_cursor_line_len();
        if curwin().w_cursor.get().col == len {
            let mut pline = Vec::with_capacity(len as usize + 2);
            pline.extend_from_slice(&get_cursor_line_slice());
            pline.push(b' ');
            pline.push(0);
            ml_replace(
                curwin().w_cursor.get().lnum,
                crate::memory::bytes_until_nul(&pline),
                true,
            );
            DID_ADD_SPACE.set(true);
        } else {
            check_auto_format(false);
        }
    }

    check_cursor(&curwin());
}

/// Delete extra space added to continue a paragraph for auto-formatting (`check_auto_format`).
pub fn check_auto_format(end_insert: bool) {
    if !DID_ADD_SPACE.get() {
        return;
    }

    let cc = gchar_cursor();
    if !whitechar(cc) {
        DID_ADD_SPACE.set(false);
    } else {
        let mut c = b' ' as i32;
        if !end_insert {
            inc_cursor();
            c = gchar_cursor();
            dec_cursor();
        }
        if c != 0 {
            del_char(false);
            DID_ADD_SPACE.set(false);
        }
    }
}

/// Find out textwidth to be used for formatting (`comp_textwidth`).
pub fn comp_textwidth(ff: bool) -> i32 {
    let mut textwidth = curbuf().b_p_tw.get() as i32;
    if textwidth == 0 && curbuf().b_p_wm.get() != 0 {
        textwidth = curwin().w_view_width.get() - curbuf().b_p_wm.get() as i32;
        textwidth -= win_fdccol_count(&curwin());
        textwidth -= curwin().w_scwidth.get();

        if curwin().w_onebuf_opt.wo_nu.get() || curwin().w_onebuf_opt.wo_rnu.get() {
            textwidth -= 8;
        }
    }
    textwidth = textwidth.max(0);
    if ff && textwidth == 0 {
        textwidth = (curwin().w_view_width.get() - 1).min(79);
    }
    textwidth
}

/// Implementation of the format operator `gq` (`op_format`).
pub fn op_format(oap: &mut Oparg, keep_cursor: bool) {
    let mut old_line_count = curbuf().b_ml.ml_line_count.get();

    curwin().w_cursor.set(oap.cursor_start);

    if !u_save(oap.start.lnum - 1, oap.end.lnum + 1) {
        return;
    }
    curwin().w_cursor.set(oap.start);

    if oap.is_visual {
        redraw_curbuf_later(UPD_INVERTED);
    }

    if (cmdline_state().cmod_flags() & CMOD_LOCKMARKS) == 0 {
        curbuf().b_op_start.set(oap.start);
    }

    if keep_cursor {
        edit_state().saved_cursor.set(oap.cursor_start);
    }

    format_lines(oap.line_count, keep_cursor);

    if oap.end_adjusted && curwin().w_cursor.get().lnum < curbuf().b_ml.ml_line_count.get() {
        curwin().w_cursor.add_lnum(1);
    }
    beginline(BL_WHITE | BL_FIX);
    old_line_count = curbuf().b_ml.ml_line_count.get() - old_line_count;
    msgmore(old_line_count);

    if (cmdline_state().cmod_flags() & CMOD_LOCKMARKS) == 0 {
        curbuf().b_op_end.set(curwin().w_cursor.get());
    }

    if keep_cursor {
        curwin().w_cursor.set(edit_state().saved_cursor.get());
        {
            let mut v = edit_state().saved_cursor.get();
            v.lnum = 0;
            edit_state().saved_cursor.set(v);
        }
        check_cursor(&curwin());
    }

    if oap.is_visual {
        for wp in for_all_windows_ptr() {
            if wp.w_old_cursor_lnum.get() != 0 {
                if wp.w_old_cursor_lnum.get() > wp.w_old_visual_lnum.get() {
                    wp.w_old_cursor_lnum
                        .set(wp.w_old_cursor_lnum.get() + (old_line_count));
                } else {
                    wp.w_old_visual_lnum
                        .set(wp.w_old_visual_lnum.get() + (old_line_count));
                }
            }
        }
    }
}

/// Implementation of the format operator `gq` for when using `'formatexpr'` (`op_formatexpr`).
pub fn op_formatexpr(oap: &mut Oparg) {
    if oap.is_visual {
        redraw_curbuf_later(UPD_INVERTED);
    }

    if fex_format(oap.start.lnum, i64::from(oap.line_count), 0) != 0 {
        op_format(oap, false);
    }
}

/// Evaluate `'formatexpr'` (`fex_format`).
pub fn fex_format(lnum: Linenr, count: i64, c: i32) -> i32 {
    let use_sandbox =
        was_set_insecurely(Some(&crate::globals::curwin()), K_OPT_FORMATEXPR, OPT_LOCAL);
    let save_sctx = exc_state().current_sctx.get();

    set_vim_var_nr(VV_LNUM, i64::from(lnum));
    set_vim_var_nr(VV_COUNT, count as _);
    set_vim_var_char(c);

    exc_state()
        .current_sctx
        .set(curbuf().b_p_script_ctx[K_BUF_OPT_FORMATEXPR].get());

    let r = eval_expr_option_number(&curbuf().b_p_fex, use_sandbox);

    set_vim_var_string(VV_CHAR, None, -1);
    exc_state().current_sctx.set(save_sctx);

    r
}

/// Format `line_count` lines starting at the cursor position (`format_lines`).
pub fn format_lines(line_count: Linenr, avoid_fex: bool) {
    let mut is_not_par: bool;
    let mut next_is_not_par: bool;
    let mut is_end_par: bool;
    let mut prev_is_end_par: bool;
    let mut next_is_start_par = false;
    let mut leader_len: i32 = 0;
    let mut next_leader_len: i32 = 0;
    let mut leader_flags: Option<crate::option_vars::RcCStr> = None;
    let mut next_leader_flags: Option<crate::option_vars::RcCStr> = None;
    let mut advance = true;
    let mut second_indent: i32 = -1;
    let mut first_par_line = true;
    let mut need_set_indent = true;
    let first_line = curwin().w_cursor.get().lnum;
    let mut force_format = false;
    let old_state = edit_state().state_global.get();

    let max_len = comp_textwidth(true) * 3;

    let do_comments = has_format_option(K_FO_QCOMS);
    let mut do_comments_list: i32 = 0;
    let do_second_indent = has_format_option(K_FO_QSECOND);
    let do_number_indent = has_format_option(K_FO_QNUMBER);
    let do_trail_white = has_format_option(K_FO_WHITE_PAR);

    if curwin().w_cursor.get().lnum > 1 {
        is_not_par = fmt_check_par(
            curwin().w_cursor.get().lnum - 1,
            &mut leader_len,
            &mut leader_flags,
            do_comments,
        );
    } else {
        is_not_par = true;
    }
    next_is_not_par = fmt_check_par(
        curwin().w_cursor.get().lnum,
        &mut next_leader_len,
        &mut next_leader_flags,
        do_comments,
    );
    is_end_par = is_not_par || next_is_not_par;
    if !is_end_par && do_trail_white {
        is_end_par = !ends_in_white(curwin().w_cursor.get().lnum - 1);
    }

    curwin().w_cursor.sub_lnum(1);
    let mut count = i64::from(line_count);
    while count != 0 && !input_state().got_int.get() {
        if advance {
            curwin().w_cursor.add_lnum(1);
            prev_is_end_par = is_end_par;
            is_not_par = next_is_not_par;
            leader_len = next_leader_len;
            leader_flags = next_leader_flags.clone();
        } else {
            prev_is_end_par = is_end_par;
        }

        if count == 1 || curwin().w_cursor.get().lnum == curbuf().b_ml.ml_line_count.get() {
            next_is_not_par = true;
            next_leader_len = 0;
            next_leader_flags = None;
        } else {
            next_is_not_par = fmt_check_par(
                curwin().w_cursor.get().lnum + 1,
                &mut next_leader_len,
                &mut next_leader_flags,
                do_comments,
            );
            if do_number_indent {
                next_is_start_par = get_number_indent(curwin().w_cursor.get().lnum + 1) > 0;
            }
        }
        advance = true;
        is_end_par = is_not_par || next_is_not_par || next_is_start_par;
        if !is_end_par && do_trail_white {
            is_end_par = !ends_in_white(curwin().w_cursor.get().lnum);
        }

        if is_not_par {
            if line_count < 0 {
                break;
            }
        } else {
            if first_par_line
                && (do_second_indent || do_number_indent)
                && prev_is_end_par
                && curwin().w_cursor.get().lnum < curbuf().b_ml.ml_line_count.get()
            {
                if do_second_indent
                    && !crate::memline::ml_get_slice(curwin().w_cursor.get().lnum + 1).is_empty()
                {
                    if leader_len == 0 && next_leader_len == 0 {
                        second_indent = get_indent_lnum(curwin().w_cursor.get().lnum + 1);
                    } else {
                        second_indent = next_leader_len;
                        do_comments_list = 1;
                    }
                } else if do_number_indent {
                    if leader_len == 0 && next_leader_len == 0 {
                        second_indent = get_number_indent(curwin().w_cursor.get().lnum);
                    } else {
                        second_indent = get_number_indent(curwin().w_cursor.get().lnum);
                        do_comments_list = 1;
                    }
                }
            }

            if (curwin().w_cursor.get().lnum >= curbuf().b_ml.ml_line_count.get()
                || !same_leader(
                    curwin().w_cursor.get().lnum,
                    leader_len,
                    leader_flags.as_deref(),
                    next_leader_len,
                    next_leader_flags.as_deref(),
                ))
                && (!next_leader_flags
                    .as_ref()
                    .is_some_and(|f| f.to_bytes().starts_with(b"://"))
                    || check_linecomment(&crate::cursor::get_cursor_line_slice()).is_none())
            {
                is_end_par = true;
            }

            if is_end_par || force_format {
                if need_set_indent {
                    let indent = if curwin().w_cursor.get().lnum == first_line {
                        get_indent()
                    } else if curbuf().b_p_lisp.get() {
                        get_lisp_indent()
                    } else if cindent_on() {
                        if curbuf().b_p_inde.cb_type() != K_CALLBACK_NONE_CONST {
                            get_expr_indent()
                        } else {
                            get_c_indent()
                        }
                    } else {
                        get_indent()
                    };
                    set_indent(indent, SIN_CHANGED);
                }

                edit_state().state_global.set(MODE_NORMAL);
                coladvance(&curwin(), MAXCOL);
                while curwin().w_cursor.get().col != 0 && ascii_isspace(gchar_cursor()) {
                    dec_cursor();
                }

                edit_state().state_global.set(MODE_INSERT);
                let smd_save = opt_vars().p_smd.get();
                opt_vars().p_smd.set(false);

                insertchar(
                    0,
                    INSCHAR_FORMAT
                        + if do_comments { INSCHAR_DO_COM } else { 0 }
                        + if do_comments && do_comments_list != 0 {
                            INSCHAR_COM_LIST
                        } else {
                            0
                        }
                        + if avoid_fex { INSCHAR_NO_FEX } else { 0 },
                    second_indent,
                );

                edit_state().state_global.set(old_state);
                opt_vars().p_smd.set(smd_save);
                ui_cursor_shape();

                second_indent = -1;
                need_set_indent = is_end_par;
                if is_end_par {
                    if line_count < 0 {
                        break;
                    }
                    first_par_line = true;
                }
                force_format = false;
            }

            if !is_end_par {
                advance = false;
                curwin().w_cursor.add_lnum(1);
                curwin().w_cursor.set_col(0);
                if line_count < 0 && !u_save_cursor() {
                    break;
                }
                if next_leader_len > 0 {
                    del_bytes(next_leader_len, false, false);
                    mark_col_adjust(curwin().w_cursor.get().lnum, 0, 0, -next_leader_len, 0);
                } else if second_indent > 0 {
                    let indent = getwhitecols_curline() as i32;
                    if indent > 0 {
                        del_bytes(indent, false, false);
                        mark_col_adjust(curwin().w_cursor.get().lnum, 0, 0, -indent, 0);
                    }
                }
                curwin().w_cursor.sub_lnum(1);
                if !do_join(2, true, false, false, false) {
                    beep_flush();
                    break;
                }
                first_par_line = false;
                force_format = get_cursor_line_len() > max_len;
            }
        }
        line_breakcheck();
        count -= 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ins_state_restore_from_preserves_all_fields() {
        let _guard = crate::globals::TEST_GLOBAL_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let edit = crate::normal::EditGlobalState::new();
        edit.ins_global.start.set_lnum(12);
        edit.ins_global.start_textlen.set(7);
        edit.ins_global.need_undo.set(true);
        edit.ins_global.did_ai.set(true);
        edit.ins_global.revins_chars.set(3);
        let snap = edit.ins_global.clone();

        edit.ins_global.start.set_lnum(1);
        edit.ins_global.start_textlen.set(0);
        edit.ins_global.need_undo.set(false);
        edit.ins_global.did_ai.set(false);
        edit.ins_global.revins_chars.set(0);

        edit.ins_global.restore_from(&snap);
        assert_eq!(edit.ins_global.start.get().lnum, 12);
        assert_eq!(edit.ins_global.start_textlen.get(), 7);
        assert!(edit.ins_global.need_undo.get());
        assert!(edit.ins_global.did_ai.get());
        assert_eq!(edit.ins_global.revins_chars.get(), 3);
    }
}
