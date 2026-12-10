#![forbid(unsafe_code)]

//! Normal and Visual mode command processing (`src/nvim/normal.c`).

use crate::api::private::helpers::{array_obj, boolean_obj, cstr_as_obj, integer_obj};
use crate::api::private::validate::{Array, Object};
use crate::arglist::ML_EMPTY;
use crate::autocmd::{EVENT_CURSORMOVED, EVENT_TEXTCHANGED, apply_autocmds, has_event};
use crate::buffer::{
    GETF_ALT, GETF_SETMARK, K_OPT_JOP_FLAG_VIEW, K_SHM_FILEINFO, K_UIMESSAGES, MAXLNUM,
    buf_get_changedtick, buf_hide, buflist_getfile, fileinfo, modifiable,
};
use crate::change::{
    COM_MAX_LEN, K_OPT_VE_FLAG_ONEMORE, MB_MAXCHAR, ML_DEL_MESSAGE, OPENLINE_DO_COM, changed_lines,
    del_chars, deleted_lines, get_leader_len, ins_char, ins_char_bytes, open_line,
};
use crate::charset::{
    NUL, ascii_isdigit, ascii_iswhite, ascii_iswhite_or_nul, is_special, transchar, vim_isprintc,
    vim_iswordp,
};
use crate::cmdexpand::{CTRL_N, CTRL_P, RE_LAST, SEARCH_OPT, SEARCH_START};
use crate::cmdhist::{HIST_SEARCH, add_to_history, init_history};
use crate::cursor::{
    Colnr, CursorPos, K_OPT_VE_FLAG_ALL, Linenr, adjust_cursor_col, check_cursor, check_cursor_col,
    check_cursor_lnum, clearpos, coladvance, coladvance_force, dec_cursor, equalpos, gchar_cursor,
    get_cursor_line_len, get_cursor_line_ptr, get_cursor_pos_len, get_cursor_pos_ptr, getviscol,
    inc_cursor, lt, set_leftcol,
};
use crate::decoration::{decor_conceal_line, win_lines_concealed};
use crate::diff::{diff_move_to, diff_set_topline, ex_diffupdate, nv_diffgetput};
use crate::digraph::get_digraph;
use crate::drawline::{SMT_ALL, VALID_CROW, VALID_WCOL};
use crate::drawscreen::{
    GETVCOL_END_EXCL_LBR, HLF_MSG, K_OPT_VE_FLAG_BLOCK, UPD_CLEAR, UPD_INVERTED, UPD_NOT_VALID,
    UPD_SOME_VALID, UPD_VALID, conceal_check_cursor_line, redraw_curbuf_later, redraw_later,
    redraw_statuslines, setcursor, show_cursor_info_later, showmode, update_screen,
    win_cursorline_standout,
};
use crate::errors::*;
use crate::eval::K_MARK_ALL;
use crate::eval::buffer::prompt_invoke_callback;
use crate::eval::funcs::{MT_CHAR_WISE, MT_LINE_WISE, MT_UNKNOWN};
use crate::eval::typval::{TvValue, TypVal, VarType, Varnumber, tv_clear};
use crate::eval::vars::{VV_OP, set_reg_var, set_vcount, set_vim_var_string};
use crate::ex_cmds::{
    B_IMODE_LMAP, BL_FIX, BL_SOL, BL_WHITE, CTRL_C_CONST, CTRL_E, CTRL_Y, ECMD_HIDE, ECMD_LAST,
    do_ascii, do_ecmd,
};
use crate::ex_cmds2::autowrite;
use crate::ex_docmd::{
    ACTION_GOTO, ACTION_SHOW, ACTION_SHOW_ALL, DOCMD_KEEPLINE, DT_POP, FIND_ANY, FIND_DEFINE,
    SEARCH_MSG, do_cmdline, do_cmdline_cmd, do_sleep, update_topline_cursor,
};
use crate::ex_eval::discard_current_exception;
use crate::ex_getln::{
    CTRL_A, CTRL_B_CONST, CTRL_BSL, CTRL_CONST_CONST, CTRL_D_CONST, CTRL_F_CONST, CTRL_G,
    CTRL_HAT_CONST, CTRL_K_CONST, CTRL_L_CONST, CTRL_O, CTRL_Q_CONST, CTRL_R_CONST, CTRL_RSB_CONST,
    CTRL_T_CONST, CTRL_U, CTRL_W_CONST, CTRL_Z_CONST, K_EVENT, K_LUA, K_SELECT, VSE_NONE,
    cmdwin_do_action, compute_cmdrow, curbuf_locked, getcmdline, text_locked, text_locked_msg,
    vim_strsave_fnameescape,
};

pub struct EditGlobalState {
    pub state_global: std::cell::Cell<i32>,
    pub last_mode: std::cell::Cell<[u8; crate::state::MODE_MAX_LENGTH]>,
    pub dollar_vcol: std::cell::Cell<Colnr>,
    pub edit_submode: std::cell::Cell<Option<&'static std::ffi::CStr>>,
    pub edit_submode_pre: std::cell::Cell<Option<&'static std::ffi::CStr>>,
    pub edit_submode_extra: crate::globals::CloneCell<Option<std::ffi::CString>>,
    pub edit_submode_highl: std::cell::Cell<crate::ex_getln::Hlf>,
    pub visual_global: VisualState,
    pub km_stopsel: std::cell::Cell<bool>,
    pub km_startsel: std::cell::Cell<bool>,
    pub virtual_op: std::cell::Cell<crate::extmark::TriState>,
    pub where_paste_started: std::cell::Cell<CursorPos>,
    pub old_indent: std::cell::Cell<i32>,
    pub saved_cursor: std::cell::Cell<CursorPos>,
    pub ins_global: crate::textformat::InsState,
    pub orig_line_count: std::cell::Cell<Linenr>,
    pub vr_lines_changed: std::cell::Cell<i32>,
    pub inhibit_delete_count: std::cell::Cell<i32>,
    pub finish_op: std::cell::Cell<bool>,
    pub opcount: std::cell::Cell<i32>,
    pub motion_force: std::cell::Cell<i32>,
    pub no_u_sync: std::cell::Cell<i32>,
    pub u_sync_once: std::cell::Cell<i32>,
    pub force_restart_edit: std::cell::Cell<bool>,
    pub restart_edit: std::cell::Cell<i32>,
    pub ins_at_eol: std::cell::Cell<bool>,
    pub no_abbr: std::cell::Cell<bool>,
    pub replace_offset: std::cell::Cell<i32>,
    last_insert_ga: std::cell::RefCell<Vec<u8>>,
    pub add_last_insert: std::cell::Cell<i32>,
}

impl EditGlobalState {
    pub const fn new() -> Self {
        Self {
            state_global: std::cell::Cell::new(crate::state::MODE_NORMAL),
            last_mode: std::cell::Cell::new([b'n', 0, 0, 0]),
            dollar_vcol: std::cell::Cell::new(-1),
            edit_submode: std::cell::Cell::new(None),
            edit_submode_pre: std::cell::Cell::new(None),
            edit_submode_extra: crate::globals::CloneCell::new(None),
            edit_submode_highl: std::cell::Cell::new(0),
            visual_global: VisualState {
                start: std::cell::Cell::new(CursorPos {
                    lnum: 0,
                    col: 0,
                    coladd: 0,
                }),
                active: std::cell::Cell::new(false),
                select: std::cell::Cell::new(false),
                select_reg: std::cell::Cell::new(0),
                select_exclu_adj: std::cell::Cell::new(false),
                restart_select: std::cell::Cell::new(0),
                need_end: std::cell::Cell::new(false),
                reselect: std::cell::Cell::new(0),
                mode: std::cell::Cell::new(b'v' as i32),
                resel: VisualExtent {
                    mode: std::cell::Cell::new(0),
                    line_count: std::cell::Cell::new(0),
                    vcol: std::cell::Cell::new(0),
                },
            },
            km_stopsel: std::cell::Cell::new(false),
            km_startsel: std::cell::Cell::new(false),
            virtual_op: std::cell::Cell::new(-1),
            where_paste_started: std::cell::Cell::new(CursorPos {
                lnum: 0,
                col: 0,
                coladd: 0,
            }),
            old_indent: std::cell::Cell::new(0),
            saved_cursor: std::cell::Cell::new(CursorPos {
                lnum: 0,
                col: 0,
                coladd: 0,
            }),
            ins_global: crate::textformat::InsState {
                start: std::cell::Cell::new(CursorPos {
                    lnum: 0,
                    col: 0,
                    coladd: 0,
                }),
                start_orig: std::cell::Cell::new(CursorPos {
                    lnum: 0,
                    col: 0,
                    coladd: 0,
                }),
                start_textlen: std::cell::Cell::new(0),
                start_blank_vcol: std::cell::Cell::new(0),
                moved: std::cell::Cell::new(0),
                stop_insert_mode: std::cell::Cell::new(false),
                can_cindent: std::cell::Cell::new(false),
                need_undo: std::cell::Cell::new(false),
                did_ai: std::cell::Cell::new(false),
                ai_col: std::cell::Cell::new(0),
                end_comment_pending: std::cell::Cell::new(0),
                did_si: std::cell::Cell::new(false),
                can_si: std::cell::Cell::new(false),
                can_si_back: std::cell::Cell::new(false),
                update_start_orig: std::cell::Cell::new(false),
                new_insert_skip: std::cell::Cell::new(0),
                did_restart_edit: std::cell::Cell::new(0),
                revins_on: std::cell::Cell::new(false),
                revins_chars: std::cell::Cell::new(0),
                revins_legal: std::cell::Cell::new(0),
                revins_scol: std::cell::Cell::new(0),
                dont_sync_undo: std::cell::Cell::new(crate::extmark::K_FALSE),
                o_lnum: std::cell::Cell::new(0),
            },
            orig_line_count: std::cell::Cell::new(0),
            vr_lines_changed: std::cell::Cell::new(0),
            inhibit_delete_count: std::cell::Cell::new(0),
            finish_op: std::cell::Cell::new(false),
            opcount: std::cell::Cell::new(0),
            motion_force: std::cell::Cell::new(0),
            no_u_sync: std::cell::Cell::new(0),
            u_sync_once: std::cell::Cell::new(0),
            force_restart_edit: std::cell::Cell::new(false),
            restart_edit: std::cell::Cell::new(0),
            ins_at_eol: std::cell::Cell::new(false),
            no_abbr: std::cell::Cell::new(true),
            replace_offset: std::cell::Cell::new(0),
            last_insert_ga: std::cell::RefCell::new(Vec::new()),
            add_last_insert: std::cell::Cell::new(0),
        }
    }

    #[inline]
    pub fn disable_u_sync(&'static self) -> crate::globals::ScopedCellDeltaGuard {
        crate::globals::ScopedCellDeltaGuard::new(&self.no_u_sync, 1)
    }

    #[inline]
    pub fn pause_delete_count(&'static self) -> crate::globals::ScopedCellDeltaGuard {
        crate::globals::ScopedCellDeltaGuard::new(&self.inhibit_delete_count, 1)
    }

    #[inline]
    pub fn append_last_insert(&self, s: &[u8]) {
        if !s.is_empty() {
            self.last_insert_ga.borrow_mut().extend_from_slice(s);
        }
    }

    #[inline]
    pub fn clear_last_insert(&self) {
        let prev = std::mem::take(&mut *self.last_insert_ga.borrow_mut());
        drop(prev);
    }

    #[inline]
    pub fn with_last_insert<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        let borrow = self.last_insert_ga.borrow();
        f(&borrow)
    }
}

thread_local! {
    static EDIT_GLOBAL_STATE: &'static EditGlobalState = {
        crate::parallel::debug_assert_editor_thread();
        Box::leak(Box::new(EditGlobalState::new()))
    };
}

#[inline(always)]
pub fn edit_state() -> &'static EditGlobalState {
    EDIT_GLOBAL_STATE.with(|s| *s)
}
use crate::extmark::{K_FALSE, K_NONE, K_TRUE};
use crate::file_search::grab_file_name;
use crate::fileio::check_timestamps;
use crate::fold::{
    clear_folding, close_fold, close_fold_recurse, delete_fold, fold_adjust_visual,
    fold_check_close, fold_manual_allowed, fold_move_to, fold_open_cursor,
    fold_update_after_insert, foldmethod_is_manual, foldmethod_is_marker, get_deepest_nesting,
    has_any_folding, has_folding, open_fold, open_fold_recurse,
};
use crate::globals::*;
use crate::grid::{grid_line_flush, grid_line_puts, grid_line_start};
use crate::help::ex_help;
use crate::indent_c::{FM_BACKWARD, FM_SKIPCOMM, check_linecomment};
use crate::input::{
    K_INS_NONE, K_PASTE_START, beep_flush, char_avail, gotchars_ignore, langmap_adjust,
    map_execute_lua, paste_repeat, plain_vgetc, prep_redo, readbuf1_empty, redo_append_char,
    redo_append_str, requeue_key, safe_vgetc, start_redo, stuff_empty, stuff_readbuff,
    stuffchar_readbuff, stuffnum_readbuff, typebuf_maplen, typebuf_typed, vgetc, vpeekc, vungetc,
};
use crate::input_cmdatom::{
    CmdSpec, Cmdarg, InsSession, K_VINS_NONE, atom_capture_op, atom_cmd_end, atom_cmd_spec,
    atom_cmd_start, atom_ins_end, atom_ins_start, atom_macro_start, atom_stuff_start,
    atom_suppress, atom_visual_end,
};
use crate::insert::{
    CTRL_S_CONST, CTRL_X_CONST, K_OPT_FDO_FLAG_ALL, K_OPT_FDO_FLAG_HOR, MOD_MASK_CTRL, beginline,
    cursor_down, cursor_down_inner, cursor_up, cursor_up_inner, edit, get_literal, ins_copychar,
    oneleft, oneright, prompt_curpos_editable, set_last_insert,
};
use crate::insexpand::CTRL_I_CONST;
use crate::keycodes::{
    CAR, DEL, ESC, K_BS, K_C_END, K_C_HOME, K_C_LEFT, K_C_RIGHT, K_COMMAND, K_DEL, K_DOWN, K_END,
    K_F1, K_HELP, K_HOME, K_IGNORE, K_INS, K_KDEL, K_KEND, K_KENTER, K_KHOME, K_KINS, K_KPAGEDOWN,
    K_KPAGEUP, K_LEFT, K_LEFTDRAG, K_LEFTMOUSE, K_LEFTMOUSE_NM, K_LEFTRELEASE, K_LEFTRELEASE_NM,
    K_MIDDLEDRAG, K_MIDDLEMOUSE, K_MIDDLERELEASE, K_MOUSEDOWN, K_MOUSELEFT, K_MOUSEMOVE,
    K_MOUSERIGHT, K_MOUSEUP, K_NOP, K_PAGEDOWN, K_PAGEUP, K_RIGHT, K_RIGHTDRAG, K_RIGHTMOUSE,
    K_RIGHTRELEASE, K_S_DOWN, K_S_END, K_S_HOME, K_S_LEFT, K_S_RIGHT, K_S_UP, K_UNDO, K_UP,
    K_X1DRAG, K_X1MOUSE, K_X1RELEASE, K_X2DRAG, K_X2MOUSE, K_X2RELEASE, K_XF1, K_ZERO,
    MOD_MASK_SHIFT, NL, TAB, simplify_key,
};
use crate::lua::executor::nlua_call_typval;
use crate::mapping::add_map;
use crate::mark::{
    Fmark, K_MARK_BEGIN_LINE, K_MARK_CHANGED_CURSOR, K_MARK_CHANGED_LINE, K_MARK_CONTEXT,
    K_MARK_JUMP_LIST, K_MARK_MOVE_FAILED, K_MARK_MOVE_SUCCESS, K_MARK_SET_VIEW,
    K_MARK_SWITCHED_BUF, MarkMove, MarkMoveRes, checkpcmark, get_changelist, get_jumplist,
    getnextmark, mark_get, mark_mb_adjustpos, mark_move_to, pos_to_mark, setmark, setpcmark,
};
use crate::r#match::{HLF_L, HLF_LC};
use crate::math::vim_append_digit_int;
use crate::mbyte::{
    GraphemeState, mb_adjust_cursor, mb_charlen, mb_check_adjust_col, mb_get_class, show_utf8,
    utf_byte2len, utf_char2bytes, utf_char2len, utf_find_illegal, utf_iscomposing, utf_ptr2cells,
    utfc_ptr2len,
};
use crate::mcursor::{
    mc_buf_has_cursors, mc_counter, mc_follow_set, mc_replaying, mc_showcmd, mc_toggle, mc_zq_start,
};
use crate::memline::{goto_byte, inc, ml_delete_flags, ml_get_buf, ml_get_len, ml_get_pos};
use crate::message::{
    NIL_OBJ, emsg, may_clear_sb_text, messaging, msg, msg_delay, msg_ext_set_trigger,
    msg_grid_validate, show_sb_text, wait_return,
};
use crate::mouse::{
    MSCR_DOWN, MSCR_LEFT, MSCR_RIGHT, MSCR_UP, do_mouse, nv_mouse, nv_mousescroll, setmouse,
};
use crate::r#move::{
    adjust_skipcol, changed_window_setting, cursor_correct, cursor_disp_vcol, do_check_cursorbind,
    pagescroll, scroll_cursor_bot, scroll_cursor_halfway, scroll_cursor_top, scroll_redraw,
    scrolldown, scrollup, update_curswant, update_curswant_force, update_topline,
    validate_botline_win, validate_cheight, validate_cursor, validate_virtcol, win_col_off,
    win_col_off2,
};
use crate::ops::{
    OP_CHANGE, OP_COLON, OP_DELETE, OP_FOLD, OP_FORMAT, OP_LOWER, OP_LSHIFT, OP_MCURSOR, OP_NOP,
    OP_NR_ADD, OP_NR_SUB, OP_ROT13, OP_RSHIFT, OP_TILDE, OP_UPPER, OP_YANK, adjust_cursor_eol,
    cursor_pos_info, do_join, do_pending_operator, get_extra_op_char, get_op_char, get_op_type,
    op_addsub, op_is_change, swapchar,
};
use crate::option::{
    OPT_LOCAL, OptInt, copy_option_part, get_showbreak_value, get_sidescrolloff_value,
    get_ve_flags, set_option_value, shortmess,
};
use crate::option_vars::*;
use crate::optionstr::OptIndex;
use crate::os::input::line_breakcheck;
use crate::os::time::{os_time, time_t};
use crate::plines::{
    CharsizeArg, ConcealSpans, conceal_disp_byte, disp_vcol2vcol, getvcol, getvcols, getvvcol,
    init_charsize_arg_extconceal, linetabsize, linetabsize_disp, plines_m_win_fill, plines_win,
    vcol2disp_vcol, win_get_fill,
};
use crate::profile::{time_finish, time_msg};
use crate::quickfix::qf_view_result;
use crate::regexp::{CTRL_H_CONST, CTRL_V_CONST, MAXCOL};
use crate::register::{
    PUT_BLOCK_INNER, PUT_CURSEND, PUT_FIXINDENT, PUT_LINE, PUT_LINE_FORWARD, PUT_LINE_SPLIT,
    Yankreg, copy_register, do_execreg, do_put, do_record, get_default_register_name,
    get_expr_register, valid_yank_reg,
};
use crate::search::{
    BACKWARD, FORWARD, SearchitArg, current_search, do_search, find_pattern_in_path,
    findmatchlimit, reset_search_dir, searchc, searchit,
};
use crate::spell::spell_move_to;
use crate::spellfile::{SPELL_ADD_BAD, SPELL_ADD_GOOD, spell_add_word};
use crate::spellsuggest::spell_suggest;
use crate::state::{
    EditorState, MODE_INSERT, MODE_LANGMAP, MODE_LREPLACE, MODE_NORMAL, MODE_NORMAL_BUSY,
    MODE_REPLACE, MODE_SELECT, MODE_TERMINAL, get_real_state, may_trigger_modechanged,
    may_trigger_safestate, state_enter, state_handle_k_event, state_no_longer_safe, virtual_active,
};
use crate::statusline::{draw_tabline, win_redr_status};
use crate::strings::{format_to_buf, tr, vim_strchr, vim_strsave_shellescape};
use crate::syntax::syn_stack_free_all;
use crate::tag::do_tag;
use crate::terminal::terminal_check_refresh;
use crate::textformat::{Oparg, auto_format, has_format_option};
use crate::textobject::{
    bck_word, bckend_word, current_block, current_line, current_par, current_quote, current_sent,
    current_tagblock, current_word, end_word, findpar, findsent, fwd_word,
};
use crate::ui::{
    ui_call_msg_showcmd, ui_cursor_shape, ui_cursor_shape_no_check_conceal, ui_flush, ui_has,
    vim_beep,
};
use crate::undo::{
    any_buf_is_changed, curbuf_is_changed_fn, u_clearline, u_redo, u_save, u_save_cursor,
    u_savesub, u_undo, u_undoline, undo_time,
};
use crate::window::{
    WinInfoInfo, check_can_set_curbuf_disabled, do_window, goto_tabpage, goto_tabpage_lastused,
    may_make_initial_scroll_size_snapshot, may_trigger_win_scrolled_resized, set_fraction,
    win_setheight,
};
use std::ffi::CStr;

#[derive(Clone, Copy, Default)]
pub struct Visualinfo {
    pub vi_start: CursorPos,
    pub vi_end: CursorPos,
    pub vi_mode: i32,
    pub vi_curswant: i32,
}

impl Visualinfo {
    pub const fn new() -> Self {
        Self {
            vi_start: CursorPos::new(),
            vi_end: CursorPos::new(),
            vi_mode: 0,
            vi_curswant: 0,
        }
    }
}

#[derive(Clone, Default)]
pub struct VisualinfoCell {
    pub vi_start: std::cell::Cell<CursorPos>,
    pub vi_end: std::cell::Cell<CursorPos>,
    pub vi_mode: std::cell::Cell<i32>,
    pub vi_curswant: std::cell::Cell<i32>,
}

impl VisualinfoCell {
    pub const fn new() -> Self {
        Self {
            vi_start: std::cell::Cell::new(CursorPos::new()),
            vi_end: std::cell::Cell::new(CursorPos::new()),
            vi_mode: std::cell::Cell::new(0),
            vi_curswant: std::cell::Cell::new(0),
        }
    }

    #[inline(always)]
    pub fn get(&self) -> Visualinfo {
        Visualinfo {
            vi_start: self.vi_start.get(),
            vi_end: self.vi_end.get(),
            vi_mode: self.vi_mode.get(),
            vi_curswant: self.vi_curswant.get(),
        }
    }

    #[inline(always)]
    pub fn set(&self, v: Visualinfo) {
        self.vi_start.set(v.vi_start);
        self.vi_end.set(v.vi_end);
        self.vi_mode.set(v.vi_mode);
        self.vi_curswant.set(v.vi_curswant);
    }
}

#[derive(Clone, Default)]
pub struct VisualExtent {
    pub mode: std::cell::Cell<i32>,
    pub line_count: std::cell::Cell<Linenr>,
    pub vcol: std::cell::Cell<Colnr>,
}

impl VisualExtent {
    pub const fn new() -> Self {
        Self {
            mode: std::cell::Cell::new(0),
            line_count: std::cell::Cell::new(0),
            vcol: std::cell::Cell::new(0),
        }
    }

    #[inline]
    pub fn restore_from(&self, other: &Self) {
        self.mode.set(other.mode.get());
        self.line_count.set(other.line_count.get());
        self.vcol.set(other.vcol.get());
    }
}

#[derive(Clone, Default)]
pub struct VisualState {
    pub start: std::cell::Cell<CursorPos>,
    pub active: std::cell::Cell<bool>,
    pub select: std::cell::Cell<bool>,
    pub select_reg: std::cell::Cell<i32>,
    pub select_exclu_adj: std::cell::Cell<bool>,
    pub restart_select: std::cell::Cell<i32>,
    pub need_end: std::cell::Cell<bool>,
    pub reselect: std::cell::Cell<i32>,
    pub mode: std::cell::Cell<i32>,
    pub resel: VisualExtent,
}

impl VisualState {
    pub const fn new() -> Self {
        Self {
            start: std::cell::Cell::new(CursorPos::new()),
            active: std::cell::Cell::new(false),
            select: std::cell::Cell::new(false),
            select_reg: std::cell::Cell::new(0),
            select_exclu_adj: std::cell::Cell::new(false),
            restart_select: std::cell::Cell::new(0),
            need_end: std::cell::Cell::new(false),
            reselect: std::cell::Cell::new(0),
            mode: std::cell::Cell::new(0),
            resel: VisualExtent::new(),
        }
    }

    #[inline]
    pub fn restore_from(&self, other: &Self) {
        self.start.set(other.start.get());
        self.active.set(other.active.get());
        self.select.set(other.select.get());
        self.select_reg.set(other.select_reg.get());
        self.select_exclu_adj.set(other.select_exclu_adj.get());
        self.restart_select.set(other.restart_select.get());
        self.need_end.set(other.need_end.get());
        self.reselect.set(other.reselect.get());
        self.mode.set(other.mode.get());
        self.resel.restore_from(&other.resel);
    }
}

pub const FIND_IDENT: i32 = 1;
pub const FIND_STRING: i32 = 2;
pub const FIND_EVAL: i32 = 4;

pub const NV_NCH: u16 = 0x01;
pub const NV_NCH_NOP: u16 = 0x02 | NV_NCH;
pub const NV_NCH_ALW: u16 = 0x04 | NV_NCH;
pub const NV_LANG: u16 = 0x08;
pub const NV_SS: u16 = 0x10;
pub const NV_SSS: u16 = 0x20;
pub const NV_STS: u16 = 0x40;
pub const NV_RL: u16 = 0x80;
pub const NV_KEEPREG: u16 = 0x100;
pub const NV_NCW: u16 = 0x200;
pub const NV_NCH_ARG: u16 = 0x400;
pub const NV_MOTION: u16 = 0x800;
pub const NV_JUMP: u16 = 0x1000;

pub const CA_COMMAND_BUSY: i32 = 1;
pub const CA_NO_ADJ_OP_END: i32 = 2;

pub const REPLACE_CR_NCHAR: i32 = -1;
pub const REPLACE_NL_NCHAR: i32 = -2;

pub const SHOWCMD_COLS: usize = 10;
pub const SHOWCMD_BUFLEN: usize = SHOWCMD_COLS + 1 + 30;

const POUND: i32 = 0xA3;

pub(crate) const K_OPT_FOLDENABLE: OptIndex = 103;
pub(crate) const K_OPT_FOLDLEVEL: OptIndex = 106;

const K_CPO_CHANGEW: i32 = b'_' as i32;
const K_CPO_DIGRAPH: i32 = b'D' as i32;
pub(crate) const K_CPO_MATCH: i32 = b'%' as i32;

const K_FO_OPEN_COMS: i32 = b'o' as i32;

pub(crate) const K_SHM_SEARCHCOUNT: i32 = b'S' as i32;

const K_OPT_BO_FLAG_ESC: u32 = 0x80;
pub(crate) const K_OPT_CB_FLAG_UNNAMED_CONST: u32 = 0x01;
pub(crate) const K_OPT_CB_FLAG_UNNAMEDPLUS_CONST: u32 = 0x02;

const K_OPT_FDO_FLAG_BLOCK: u32 = 0x02;
const K_OPT_FDO_FLAG_MARK: u32 = 0x08;
const K_OPT_FDO_FLAG_PERCENT: u32 = 0x10;
pub(crate) const K_OPT_FDO_FLAG_SEARCH: u32 = 0x40;
const K_OPT_FDO_FLAG_JUMP: u32 = 0x400;

const KMARK_NO_CONTEXT: i32 = 4;

pub(crate) const FM_FORWARD: i32 = 0x02;
pub(crate) const SEARCH_REV: i32 = 0x01;
pub(crate) const SEARCH_ECHO: i32 = 0x02;
pub(crate) const SEARCH_MARK: i32 = 0x200;
pub(crate) const SMT_BAD: i32 = 1;
pub(crate) const SMT_RARE: i32 = 2;

type NvFunc = fn(cap: &mut Cmdarg);

fn nv_scroll_line_cmd(cap: &mut Cmdarg) {
    nv_scroll_line(cap)
}

fn nv_mousescroll_cmd(cap: &mut Cmdarg) {
    nv_mousescroll(cap)
}

fn nv_mouse_cmd(cap: &mut Cmdarg) {
    nv_mouse(cap)
}

struct NormalState {
    command_finished: bool,
    ctrl_w: bool,
    need_flushbuf: bool,
    set_prevcount: bool,
    previous_got_int: bool,
    toplevel: bool,
    ca: Cmdarg,
    mapped_len: i32,
    old_mapped_len: i32,
    idx: i32,
    c: i32,
    old_col: i32,
    old_pos: CursorPos,
}

impl NormalState {
    const fn new() -> Self {
        Self {
            command_finished: false,
            ctrl_w: false,
            need_flushbuf: false,
            set_prevcount: false,
            previous_got_int: false,
            toplevel: false,
            ca: Cmdarg::new(),
            mapped_len: 0,
            old_mapped_len: 0,
            idx: 0,
            c: 0,
            old_col: 0,
            old_pos: CursorPos::new(),
        }
    }
}

impl EditorState for NormalState {
    fn check(&mut self) -> i32 {
        normal_check(self)
    }

    fn execute(&mut self, key: i32) -> i32 {
        normal_execute(self, key)
    }
}

impl Default for NormalState {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy)]
struct NvCmd {
    cmd_char: i32,
    cmd_func: NvFunc,
    cmd_flags: u16,
    cmd_arg: i16,
}

struct NormalModuleState {
    visual_mode_orig: std::cell::Cell<i32>,
    current_oap: std::cell::Cell<Option<Oparg>>,
    showcmd_buf: std::cell::Cell<[u8; SHOWCMD_BUFLEN]>,
    old_showcmd_buf: std::cell::Cell<[u8; SHOWCMD_BUFLEN]>,
    showcmd_is_clear: std::cell::Cell<bool>,
    showcmd_visual: std::cell::Cell<bool>,
    do_check_scrollbind_old_curwin: crate::globals::CloneCell<crate::globals::WinPtr>,
    do_check_scrollbind_old_vtopline: std::cell::Cell<Linenr>,
    do_check_scrollbind_old_buf: crate::globals::CloneCell<crate::globals::BufPtr>,
    do_check_scrollbind_old_leftcol: std::cell::Cell<Colnr>,
    nv_cmd_idx: std::cell::Cell<[i16; NV_CMDS_SIZE]>,
    nv_max_linear: std::cell::Cell<i32>,
}

impl NormalModuleState {
    const fn new() -> Self {
        Self {
            visual_mode_orig: std::cell::Cell::new(0),
            current_oap: std::cell::Cell::new(None),
            showcmd_buf: std::cell::Cell::new([0; SHOWCMD_BUFLEN]),
            old_showcmd_buf: std::cell::Cell::new([0; SHOWCMD_BUFLEN]),
            showcmd_is_clear: std::cell::Cell::new(true),
            showcmd_visual: std::cell::Cell::new(false),
            do_check_scrollbind_old_curwin: crate::globals::CloneCell::new(
                crate::globals::WinPtr::NULL,
            ),
            do_check_scrollbind_old_vtopline: std::cell::Cell::new(0),
            do_check_scrollbind_old_buf: crate::globals::CloneCell::new(
                crate::globals::BufPtr::NULL,
            ),
            do_check_scrollbind_old_leftcol: std::cell::Cell::new(0),
            nv_cmd_idx: std::cell::Cell::new([0; NV_CMDS_SIZE]),
            nv_max_linear: std::cell::Cell::new(0),
        }
    }
}

#[inline]
pub(crate) fn showcmd_buf_bytes() -> [u8; SHOWCMD_BUFLEN] {
    norm_st(|st| st.showcmd_buf.get())
}

std::thread_local! {
    static NORM_STATE: NormalModuleState = const { NormalModuleState::new() };
}

#[inline]
fn norm_st<R>(f: impl FnOnce(&NormalModuleState) -> R) -> R {
    NORM_STATE.with(f)
}

#[inline]
pub fn lineempty(lnum: Linenr) -> bool {
    crate::memline::ml_get_slice(lnum).is_empty()
}

use crate::buffer::{bt_cmdwin, bt_prompt, bt_quickfix};
use crate::highlight::{hl_attr, win_hl_attr};

#[inline]
fn normal_state_init(s: &mut NormalState) {
    *s = NormalState::new();
}

const NV_CMDS_SIZE: usize = 188;

const NV_CMDS: [NvCmd; NV_CMDS_SIZE] = [
    NvCmd {
        cmd_char: NUL as i32,
        cmd_func: nv_error,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_A,
        cmd_func: nv_addsub,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_B_CONST,
        cmd_func: nv_page,
        cmd_flags: NV_STS,
        cmd_arg: BACKWARD as i16,
    },
    NvCmd {
        cmd_char: CTRL_C_CONST,
        cmd_func: nv_esc,
        cmd_flags: 0,
        cmd_arg: 1,
    },
    NvCmd {
        cmd_char: CTRL_D_CONST,
        cmd_func: nv_halfpage,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_E,
        cmd_func: nv_scroll_line_cmd,
        cmd_flags: 0,
        cmd_arg: 1,
    },
    NvCmd {
        cmd_char: CTRL_F_CONST,
        cmd_func: nv_page,
        cmd_flags: NV_STS,
        cmd_arg: FORWARD as i16,
    },
    NvCmd {
        cmd_char: CTRL_G,
        cmd_func: nv_ctrlg,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_H_CONST,
        cmd_func: nv_ctrlh,
        cmd_flags: NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_I_CONST,
        cmd_func: nv_pcmark,
        cmd_flags: NV_JUMP,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: NL,
        cmd_func: nv_down,
        cmd_flags: NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_K_CONST,
        cmd_func: nv_error,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_L_CONST,
        cmd_func: nv_clear,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CAR,
        cmd_func: nv_down,
        cmd_flags: NV_MOTION,
        cmd_arg: 1,
    },
    NvCmd {
        cmd_char: CTRL_N,
        cmd_func: nv_down,
        cmd_flags: NV_STS | NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_O,
        cmd_func: nv_ctrlo,
        cmd_flags: NV_JUMP,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_P,
        cmd_func: nv_up,
        cmd_flags: NV_STS | NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_Q_CONST,
        cmd_func: nv_visual,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_R_CONST,
        cmd_func: nv_redo_or_register,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_S_CONST,
        cmd_func: nv_ignore,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_T_CONST,
        cmd_func: nv_tagpop,
        cmd_flags: NV_NCW | NV_JUMP,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_U,
        cmd_func: nv_halfpage,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_V_CONST,
        cmd_func: nv_visual,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'V' as i32,
        cmd_func: nv_visual,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'v' as i32,
        cmd_func: nv_visual,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_W_CONST,
        cmd_func: nv_window,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_X_CONST,
        cmd_func: nv_addsub,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_Y,
        cmd_func: nv_scroll_line_cmd,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_Z_CONST,
        cmd_func: nv_suspend,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: ESC,
        cmd_func: nv_esc,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_BSL,
        cmd_func: nv_normal,
        cmd_flags: NV_NCH_ALW,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_RSB_CONST,
        cmd_func: nv_ident,
        cmd_flags: NV_NCW,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_HAT_CONST,
        cmd_func: nv_hat,
        cmd_flags: NV_NCW,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: CTRL_CONST_CONST,
        cmd_func: nv_error,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b' ' as i32,
        cmd_func: nv_right,
        cmd_flags: NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'!' as i32,
        cmd_func: nv_operator,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'"' as i32,
        cmd_func: nv_regname,
        cmd_flags: NV_NCH_NOP | NV_NCH_ARG | NV_KEEPREG,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'#' as i32,
        cmd_func: nv_ident,
        cmd_flags: NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'$' as i32,
        cmd_func: nv_dollar,
        cmd_flags: NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'%' as i32,
        cmd_func: nv_percent,
        cmd_flags: NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'&' as i32,
        cmd_func: nv_optrans,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'\'' as i32,
        cmd_func: nv_gomark,
        cmd_flags: NV_NCH_ALW | NV_NCH_ARG,
        cmd_arg: 1,
    },
    NvCmd {
        cmd_char: b'(' as i32,
        cmd_func: nv_brace,
        cmd_flags: NV_MOTION,
        cmd_arg: BACKWARD as i16,
    },
    NvCmd {
        cmd_char: b')' as i32,
        cmd_func: nv_brace,
        cmd_flags: NV_MOTION,
        cmd_arg: FORWARD as i16,
    },
    NvCmd {
        cmd_char: b'*' as i32,
        cmd_func: nv_ident,
        cmd_flags: NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'+' as i32,
        cmd_func: nv_down,
        cmd_flags: NV_MOTION,
        cmd_arg: 1,
    },
    NvCmd {
        cmd_char: b',' as i32,
        cmd_func: nv_csearch,
        cmd_flags: NV_MOTION,
        cmd_arg: 1,
    },
    NvCmd {
        cmd_char: b'-' as i32,
        cmd_func: nv_up,
        cmd_flags: NV_MOTION,
        cmd_arg: 1,
    },
    NvCmd {
        cmd_char: b'.' as i32,
        cmd_func: nv_dot,
        cmd_flags: NV_KEEPREG,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'/' as i32,
        cmd_func: nv_search,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'0' as i32,
        cmd_func: nv_beginline,
        cmd_flags: NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'1' as i32,
        cmd_func: nv_ignore,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'2' as i32,
        cmd_func: nv_ignore,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'3' as i32,
        cmd_func: nv_ignore,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'4' as i32,
        cmd_func: nv_ignore,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'5' as i32,
        cmd_func: nv_ignore,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'6' as i32,
        cmd_func: nv_ignore,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'7' as i32,
        cmd_func: nv_ignore,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'8' as i32,
        cmd_func: nv_ignore,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'9' as i32,
        cmd_func: nv_ignore,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b':' as i32,
        cmd_func: nv_colon,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b';' as i32,
        cmd_func: nv_csearch,
        cmd_flags: NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'<' as i32,
        cmd_func: nv_operator,
        cmd_flags: NV_RL,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'=' as i32,
        cmd_func: nv_operator,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'>' as i32,
        cmd_func: nv_operator,
        cmd_flags: NV_RL,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'?' as i32,
        cmd_func: nv_search,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'@' as i32,
        cmd_func: nv_at,
        cmd_flags: NV_NCH_NOP | NV_NCH_ARG,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'A' as i32,
        cmd_func: nv_edit,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'B' as i32,
        cmd_func: nv_bck_word,
        cmd_flags: NV_MOTION,
        cmd_arg: 1,
    },
    NvCmd {
        cmd_char: b'C' as i32,
        cmd_func: nv_abbrev,
        cmd_flags: NV_KEEPREG,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'D' as i32,
        cmd_func: nv_abbrev,
        cmd_flags: NV_KEEPREG,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'E' as i32,
        cmd_func: nv_wordcmd,
        cmd_flags: NV_MOTION,
        cmd_arg: 1,
    },
    NvCmd {
        cmd_char: b'F' as i32,
        cmd_func: nv_csearch,
        cmd_flags: NV_NCH_ALW | NV_LANG | NV_MOTION,
        cmd_arg: BACKWARD as i16,
    },
    NvCmd {
        cmd_char: b'G' as i32,
        cmd_func: nv_goto,
        cmd_flags: NV_JUMP,
        cmd_arg: 1,
    },
    NvCmd {
        cmd_char: b'H' as i32,
        cmd_func: nv_scroll,
        cmd_flags: NV_JUMP,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'I' as i32,
        cmd_func: nv_edit,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'J' as i32,
        cmd_func: nv_join,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'K' as i32,
        cmd_func: nv_ident,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'L' as i32,
        cmd_func: nv_scroll,
        cmd_flags: NV_JUMP,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'M' as i32,
        cmd_func: nv_scroll,
        cmd_flags: NV_JUMP,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'N' as i32,
        cmd_func: nv_next,
        cmd_flags: NV_MOTION,
        cmd_arg: SEARCH_REV as i16,
    },
    NvCmd {
        cmd_char: b'O' as i32,
        cmd_func: nv_open,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'P' as i32,
        cmd_func: nv_put,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'Q' as i32,
        cmd_func: nv_q_fn,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'R' as i32,
        cmd_func: nv_replace_fn,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'S' as i32,
        cmd_func: nv_subst,
        cmd_flags: NV_KEEPREG,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'T' as i32,
        cmd_func: nv_csearch,
        cmd_flags: NV_NCH_ALW | NV_LANG | NV_MOTION,
        cmd_arg: BACKWARD as i16,
    },
    NvCmd {
        cmd_char: b'U' as i32,
        cmd_func: nv_undo_fn,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'W' as i32,
        cmd_func: nv_wordcmd,
        cmd_flags: NV_MOTION,
        cmd_arg: 1,
    },
    NvCmd {
        cmd_char: b'X' as i32,
        cmd_func: nv_abbrev,
        cmd_flags: NV_KEEPREG,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'Y' as i32,
        cmd_func: nv_abbrev,
        cmd_flags: NV_KEEPREG,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'Z' as i32,
        cmd_func: nv_zet_fn,
        cmd_flags: NV_NCH_NOP | NV_NCW,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'[' as i32,
        cmd_func: nv_brackets,
        cmd_flags: NV_NCH_ALW,
        cmd_arg: BACKWARD as i16,
    },
    NvCmd {
        cmd_char: b'\\' as i32,
        cmd_func: nv_error,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b']' as i32,
        cmd_func: nv_brackets,
        cmd_flags: NV_NCH_ALW,
        cmd_arg: FORWARD as i16,
    },
    NvCmd {
        cmd_char: b'^' as i32,
        cmd_func: nv_beginline,
        cmd_flags: NV_MOTION,
        cmd_arg: (BL_WHITE | BL_FIX) as i16,
    },
    NvCmd {
        cmd_char: b'_' as i32,
        cmd_func: nv_lineop,
        cmd_flags: NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'`' as i32,
        cmd_func: nv_gomark,
        cmd_flags: NV_NCH_ALW | NV_NCH_ARG,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'a' as i32,
        cmd_func: nv_edit,
        cmd_flags: NV_NCH,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'b' as i32,
        cmd_func: nv_bck_word,
        cmd_flags: NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'c' as i32,
        cmd_func: nv_operator,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'd' as i32,
        cmd_func: nv_operator,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'e' as i32,
        cmd_func: nv_wordcmd,
        cmd_flags: NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'f' as i32,
        cmd_func: nv_csearch,
        cmd_flags: NV_NCH_ALW | NV_LANG | NV_MOTION,
        cmd_arg: FORWARD as i16,
    },
    NvCmd {
        cmd_char: b'g' as i32,
        cmd_func: nv_g_cmd,
        cmd_flags: NV_NCH_ALW,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'h' as i32,
        cmd_func: nv_left,
        cmd_flags: NV_RL | NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'i' as i32,
        cmd_func: nv_edit,
        cmd_flags: NV_NCH,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'j' as i32,
        cmd_func: nv_down,
        cmd_flags: NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'k' as i32,
        cmd_func: nv_up,
        cmd_flags: NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'l' as i32,
        cmd_func: nv_right,
        cmd_flags: NV_RL | NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'm' as i32,
        cmd_func: nv_mark,
        cmd_flags: NV_NCH_NOP | NV_NCH_ARG,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'n' as i32,
        cmd_func: nv_next,
        cmd_flags: NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'o' as i32,
        cmd_func: nv_open,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'p' as i32,
        cmd_func: nv_put,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'q' as i32,
        cmd_func: nv_q,
        cmd_flags: NV_NCH | NV_NCH_ARG,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'r' as i32,
        cmd_func: nv_replace,
        cmd_flags: NV_NCH_NOP | NV_LANG,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b's' as i32,
        cmd_func: nv_subst,
        cmd_flags: NV_KEEPREG,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b't' as i32,
        cmd_func: nv_csearch,
        cmd_flags: NV_NCH_ALW | NV_LANG | NV_MOTION,
        cmd_arg: FORWARD as i16,
    },
    NvCmd {
        cmd_char: b'u' as i32,
        cmd_func: nv_undo,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'w' as i32,
        cmd_func: nv_wordcmd,
        cmd_flags: NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'x' as i32,
        cmd_func: nv_abbrev,
        cmd_flags: NV_KEEPREG,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'y' as i32,
        cmd_func: nv_operator,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'z' as i32,
        cmd_func: nv_zet,
        cmd_flags: NV_NCH_ALW,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'{' as i32,
        cmd_func: nv_findpar,
        cmd_flags: NV_MOTION,
        cmd_arg: BACKWARD as i16,
    },
    NvCmd {
        cmd_char: b'|' as i32,
        cmd_func: nv_pipe,
        cmd_flags: NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: b'}' as i32,
        cmd_func: nv_findpar,
        cmd_flags: NV_MOTION,
        cmd_arg: FORWARD as i16,
    },
    NvCmd {
        cmd_char: b'~' as i32,
        cmd_func: nv_tilde,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: POUND,
        cmd_func: nv_ident,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_MOUSEUP,
        cmd_func: nv_mousescroll_cmd,
        cmd_flags: 0,
        cmd_arg: MSCR_UP as i16,
    },
    NvCmd {
        cmd_char: K_MOUSEDOWN,
        cmd_func: nv_mousescroll_cmd,
        cmd_flags: 0,
        cmd_arg: MSCR_DOWN as i16,
    },
    NvCmd {
        cmd_char: K_MOUSELEFT,
        cmd_func: nv_mousescroll_cmd,
        cmd_flags: 0,
        cmd_arg: MSCR_LEFT as i16,
    },
    NvCmd {
        cmd_char: K_MOUSERIGHT,
        cmd_func: nv_mousescroll_cmd,
        cmd_flags: 0,
        cmd_arg: MSCR_RIGHT as i16,
    },
    NvCmd {
        cmd_char: K_LEFTMOUSE,
        cmd_func: nv_mouse_cmd,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_LEFTMOUSE_NM,
        cmd_func: nv_mouse_cmd,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_LEFTDRAG,
        cmd_func: nv_mouse_cmd,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_LEFTRELEASE,
        cmd_func: nv_mouse_cmd,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_LEFTRELEASE_NM,
        cmd_func: nv_mouse_cmd,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_MOUSEMOVE,
        cmd_func: nv_mouse_cmd,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_MIDDLEMOUSE,
        cmd_func: nv_mouse_cmd,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_MIDDLEDRAG,
        cmd_func: nv_mouse_cmd,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_MIDDLERELEASE,
        cmd_func: nv_mouse_cmd,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_RIGHTMOUSE,
        cmd_func: nv_mouse_cmd,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_RIGHTDRAG,
        cmd_func: nv_mouse_cmd,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_RIGHTRELEASE,
        cmd_func: nv_mouse_cmd,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_X1MOUSE,
        cmd_func: nv_mouse_cmd,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_X1DRAG,
        cmd_func: nv_mouse_cmd,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_X1RELEASE,
        cmd_func: nv_mouse_cmd,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_X2MOUSE,
        cmd_func: nv_mouse_cmd,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_X2DRAG,
        cmd_func: nv_mouse_cmd,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_X2RELEASE,
        cmd_func: nv_mouse_cmd,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_IGNORE,
        cmd_func: nv_ignore,
        cmd_flags: NV_KEEPREG,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_NOP,
        cmd_func: nv_nop,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_INS,
        cmd_func: nv_edit,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_KINS,
        cmd_func: nv_edit,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_BS,
        cmd_func: nv_ctrlh,
        cmd_flags: NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_UP,
        cmd_func: nv_up,
        cmd_flags: NV_SSS | NV_STS | NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_S_UP,
        cmd_func: nv_page,
        cmd_flags: NV_SS,
        cmd_arg: BACKWARD as i16,
    },
    NvCmd {
        cmd_char: K_DOWN,
        cmd_func: nv_down,
        cmd_flags: NV_SSS | NV_STS | NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_S_DOWN,
        cmd_func: nv_page,
        cmd_flags: NV_SS,
        cmd_arg: FORWARD as i16,
    },
    NvCmd {
        cmd_char: K_LEFT,
        cmd_func: nv_left,
        cmd_flags: NV_SSS | NV_STS | NV_RL | NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_S_LEFT,
        cmd_func: nv_bck_word,
        cmd_flags: NV_SS | NV_RL | NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_C_LEFT,
        cmd_func: nv_bck_word,
        cmd_flags: NV_SSS | NV_RL | NV_STS | NV_MOTION,
        cmd_arg: 1,
    },
    NvCmd {
        cmd_char: K_RIGHT,
        cmd_func: nv_right,
        cmd_flags: NV_SSS | NV_STS | NV_RL | NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_S_RIGHT,
        cmd_func: nv_wordcmd,
        cmd_flags: NV_SS | NV_RL | NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_C_RIGHT,
        cmd_func: nv_wordcmd,
        cmd_flags: NV_SSS | NV_RL | NV_STS | NV_MOTION,
        cmd_arg: 1,
    },
    NvCmd {
        cmd_char: K_PAGEUP,
        cmd_func: nv_page,
        cmd_flags: NV_SSS | NV_STS,
        cmd_arg: BACKWARD as i16,
    },
    NvCmd {
        cmd_char: K_KPAGEUP,
        cmd_func: nv_page,
        cmd_flags: NV_SSS | NV_STS,
        cmd_arg: BACKWARD as i16,
    },
    NvCmd {
        cmd_char: K_PAGEDOWN,
        cmd_func: nv_page,
        cmd_flags: NV_SSS | NV_STS,
        cmd_arg: FORWARD as i16,
    },
    NvCmd {
        cmd_char: K_KPAGEDOWN,
        cmd_func: nv_page,
        cmd_flags: NV_SSS | NV_STS,
        cmd_arg: FORWARD as i16,
    },
    NvCmd {
        cmd_char: K_END,
        cmd_func: nv_end,
        cmd_flags: NV_SSS | NV_STS | NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_KEND,
        cmd_func: nv_end,
        cmd_flags: NV_SSS | NV_STS | NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_S_END,
        cmd_func: nv_end,
        cmd_flags: NV_SS | NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_C_END,
        cmd_func: nv_end,
        cmd_flags: NV_SSS | NV_STS | NV_MOTION,
        cmd_arg: 1,
    },
    NvCmd {
        cmd_char: K_HOME,
        cmd_func: nv_home,
        cmd_flags: NV_SSS | NV_STS | NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_KHOME,
        cmd_func: nv_home,
        cmd_flags: NV_SSS | NV_STS | NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_S_HOME,
        cmd_func: nv_home,
        cmd_flags: NV_SS | NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_C_HOME,
        cmd_func: nv_goto,
        cmd_flags: NV_SSS | NV_STS | NV_MOTION,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_DEL,
        cmd_func: nv_abbrev,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_KDEL,
        cmd_func: nv_abbrev,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_UNDO,
        cmd_func: nv_kundo,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_HELP,
        cmd_func: nv_help,
        cmd_flags: NV_NCW,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_F1,
        cmd_func: nv_help,
        cmd_flags: NV_NCW,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_XF1,
        cmd_func: nv_help,
        cmd_flags: NV_NCW,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_SELECT,
        cmd_func: nv_select,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_PASTE_START,
        cmd_func: nv_paste,
        cmd_flags: NV_KEEPREG,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_EVENT,
        cmd_func: nv_event,
        cmd_flags: NV_KEEPREG,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_COMMAND,
        cmd_func: nv_colon,
        cmd_flags: 0,
        cmd_arg: 0,
    },
    NvCmd {
        cmd_char: K_LUA,
        cmd_func: nv_colon,
        cmd_flags: 0,
        cmd_arg: 0,
    },
];

static E_CHANGELIST_IS_EMPTY: &CStr = c"E664: Changelist is empty";
static E_CMDLINE_WINDOW_ALREADY_OPEN: &CStr = c"E1292: Command-line window is already open";

/// Initialize the `nv_cmd_idx` table.
pub fn init_normal_cmds() {
    assert!(NV_CMDS_SIZE <= i16::MAX as usize);
    let mut table = [0i16; NV_CMDS_SIZE];

    for (i, slot) in table.iter_mut().enumerate() {
        *slot = i as i16;
    }

    table.sort_unstable_by_key(|&s| NV_CMDS[s as usize].cmd_char.abs());

    let mut i: usize = 0;
    while i < NV_CMDS_SIZE {
        if i as i32 != NV_CMDS[table[i] as usize].cmd_char {
            break;
        }
        i += 1;
    }
    norm_st(|st| {
        st.nv_cmd_idx.set(table);
        st.nv_max_linear.set(i as i32 - 1);
    });
}

/// True if command `cmdchar` has any of the given NV_XX `flags`.
pub fn nv_is(cmdchar: i32, flags: u16) -> bool {
    let idx = find_command(cmdchar);
    idx >= 0 && (NV_CMDS[idx as usize].cmd_flags & flags) != 0
}

fn find_command(mut cmdchar: i32) -> i32 {
    if cmdchar >= 0x100 {
        return -1;
    }
    if cmdchar < 0 {
        cmdchar = -cmdchar;
    }
    let (idx_slice, max_linear) = norm_st(|st| (st.nv_cmd_idx.get(), st.nv_max_linear.get()));
    assert!(max_linear < NV_CMDS_SIZE as i32);
    if cmdchar <= max_linear {
        return i32::from(idx_slice[cmdchar as usize]);
    }

    let mut bot = max_linear + 1;
    let mut top = NV_CMDS_SIZE as i32 - 1;
    let mut idx = -1;
    while bot <= top {
        let i = (top + bot) / 2;
        let mut c = NV_CMDS[idx_slice[i as usize] as usize].cmd_char;
        if c < 0 {
            c = -c;
        }
        if cmdchar == c {
            idx = i32::from(idx_slice[i as usize]);
            break;
        }
        if cmdchar > c {
            bot = i + 1;
        } else {
            top = i - 1;
        }
    }
    idx
}

fn check_text_locked(oap: Option<&mut Oparg>) -> bool {
    if !text_locked() {
        return false;
    }
    if let Some(oap) = oap {
        clearopbeep(oap);
    }
    text_locked_msg();
    true
}

pub fn check_text_or_curbuf_locked(mut oap: Option<&mut Oparg>) -> bool {
    if check_text_locked(oap.as_deref_mut()) {
        return true;
    }
    if !curbuf_locked() {
        return false;
    }
    if let Some(oap) = oap {
        clearop(oap);
    }
    true
}

/// Check if an operator was started but not finished yet.
pub fn op_pending() -> bool {
    !norm_st(|st| st.current_oap.get()).is_some_and(|oap| {
        !edit_state().finish_op.get()
            && oap.prev_opcount == 0
            && oap.prev_count0 == 0
            && oap.op_type == OP_NOP
            && oap.regname == NUL as i32
    })
}

/// Normal state entry point: the main loop. Never returns.
pub fn normal_enter() {
    let mut state = NormalState::new();
    normal_state_init(&mut state);
    let prev_oap = norm_st(|st| st.current_oap.replace(Some(state.ca.oap)));
    state.toplevel = true;
    state_enter(&mut state);
    norm_st(|st| st.current_oap.set(prev_oap));
}

fn normal_prepare(s: &mut NormalState) {
    let oa = s.ca.oap;
    s.ca = Cmdarg::new();
    s.ca.oap = oa;

    s.ca.opcount = edit_state().opcount.get();

    let c = edit_state().finish_op.get();
    edit_state().finish_op.set(s.ca.oap.op_type != OP_NOP);
    if edit_state().finish_op.get() != c {
        ui_cursor_shape();
    }
    may_trigger_modechanged();

    s.set_prevcount = false;
    if !edit_state().finish_op.get() && s.ca.oap.regname == 0 {
        s.ca.opcount = 0;
        s.set_prevcount = true;
    }

    if s.ca.oap.prev_opcount > 0 || s.ca.oap.prev_count0 > 0 {
        s.ca.opcount = s.ca.oap.prev_opcount;
        s.ca.count0 = s.ca.oap.prev_count0;
        s.ca.oap.prev_opcount = 0;
        s.ca.oap.prev_count0 = 0;
    }
    if s.toplevel {
        norm_st(|st| st.current_oap.set(Some(s.ca.oap)));
    }

    s.mapped_len = typebuf_maplen();
    edit_state().state_global.set(MODE_NORMAL_BUSY);

    if s.toplevel && readbuf1_empty() {
        set_vcount_ca(&mut s.ca, &mut s.set_prevcount);
    }
}

fn normal_handle_special_visual_command(s: &mut NormalState) -> bool {
    let flags = NV_CMDS[s.idx as usize].cmd_flags;
    if edit_state().km_stopsel.get()
        && (flags & NV_STS) != 0
        && (input_state().mod_mask.get() & i32::from(MOD_MASK_SHIFT)) == 0
    {
        end_visual_mode();
        redraw_curbuf_later(UPD_INVERTED);
    }

    if edit_state().km_startsel.get() {
        if (flags & NV_SS) != 0 {
            unshift_special(&mut s.ca);
            s.idx = find_command(s.ca.cmdchar);
            if s.idx < 0 {
                clearopbeep(&mut s.ca.oap);
                return true;
            }
        } else if (flags & NV_SSS) != 0
            && (input_state().mod_mask.get() & i32::from(MOD_MASK_SHIFT)) != 0
        {
            input_state()
                .mod_mask
                .set(input_state().mod_mask.get() & (!i32::from(MOD_MASK_SHIFT)));
        }
    }
    false
}

fn normal_need_additional_char(s: &mut NormalState) -> bool {
    let flags = NV_CMDS[s.idx as usize].cmd_flags;
    let pending_op = s.ca.oap.op_type != OP_NOP;
    let cmdchar = s.ca.cmdchar;
    (flags & NV_NCH) != 0
        && (((flags & NV_NCH_NOP) == NV_NCH_NOP && !pending_op)
            || (flags & NV_NCH_ALW) == NV_NCH_ALW
            || (cmdchar == b'q' as i32
                && !pending_op
                && input_state().reg_recording.get() == 0
                && input_state().reg_executing.get() == 0)
            || ((cmdchar == b'a' as i32 || cmdchar == b'i' as i32)
                && (pending_op || edit_state().visual_global.active.get())))
}

fn normal_need_redraw_mode_message(s: &mut NormalState) -> bool {
    ((opt_vars().p_smd.get()
        && msg_state().msg_silent.get() == 0
        && (edit_state().restart_edit.get() != 0
            || (edit_state().visual_global.active.get()
                && s.old_pos.lnum == curwin().w_cursor.get().lnum
                && s.old_pos.col == curwin().w_cursor.get().col))
        && (cmdline_state().clear_cmdline.get() || cmdline_state().redraw_cmdline.get())
        && (msg_state().msg_didout.get()
            || (msg_state().msg_didany.get() && msg_state().msg_scroll.get() != 0))
        && !msg_state().msg_nowait.get()
        && input_state().key_typed.get())
        || (edit_state().restart_edit.get() != 0
            && !edit_state().visual_global.active.get()
            && msg_state().msg_scroll.get() != 0
            && msg_state().emsg_on_display.get()))
        && s.ca.oap.regname == 0
        && (s.ca.retval & CA_COMMAND_BUSY) == 0
        && stuff_empty()
        && typebuf_typed()
        && msg_state().emsg_silent.get() == 0
        && !msg_state().in_assert_fails.get()
        && !msg_state().did_wait_return.get()
        && s.ca.oap.op_type == OP_NOP
}

fn normal_redraw_mode_message(_s: &mut NormalState) {
    let save_state = edit_state().state_global.get();

    if edit_state().restart_edit.get() != 0 {
        edit_state().state_global.set(MODE_INSERT);
    }

    if screen_state().must_redraw.get() != 0
        && msg_state().keep_msg.get().is_some()
        && !msg_state().emsg_on_display.get()
    {
        let kmsg = msg_state().keep_msg.take();
        setcursor();
        update_screen();
        if let Some(kmsg_cstr) = kmsg {
            msg_state().keep_msg.set(Some(kmsg_cstr.clone()));
            msg(&kmsg_cstr, msg_state().keep_msg_hl_id.get());
        }
    }
    setcursor();
    ui_cursor_shape();
    ui_flush();
    if msg_state().msg_scroll.get() != 0 || msg_state().emsg_on_display.get() {
        msg_delay(1003, true);
    }
    msg_delay(3003, false);
    edit_state().state_global.set(save_state);

    msg_state().msg_scroll.set(0);
    msg_state().emsg_on_display.set(false);
}

fn normal_get_additional_char(s: &mut NormalState) {
    let has_cp: bool;
    let is_extra: bool;
    let mut repl = false;
    let mut lit = false;

    input_state()
        .no_mapping
        .set(input_state().no_mapping.get() + (1));
    input_state()
        .allow_keys
        .set(input_state().allow_keys.get() + (1));
    autocmd_state().did_cursorhold.set(true);
    if s.ca.cmdchar == b'g' as i32 {
        s.ca.nchar = plain_vgetc();
        langmap_adjust(&mut s.ca.nchar, true);
        s.need_flushbuf |= add_to_showcmd(s.ca.nchar);
        if s.ca.nchar == b'r' as i32
            || s.ca.nchar == b'\'' as i32
            || s.ca.nchar == b'`' as i32
            || s.ca.nchar == CTRL_BSL
        {
            has_cp = true;
            is_extra = true;
            if s.ca.nchar != b'r' as i32 {
                lit = true;
            } else {
                repl = true;
            }
        } else {
            has_cp = false;
            is_extra = false;
        }
    } else {
        if s.ca.cmdchar == b'r' as i32 {
            repl = true;
        }
        has_cp = true;
        is_extra = false;
    }
    let lang = repl || (NV_CMDS[s.idx as usize].cmd_flags & NV_LANG) != 0;

    if has_cp {
        let mut langmap_active = false;
        if repl {
            edit_state().state_global.set(MODE_REPLACE);
            ui_cursor_shape_no_check_conceal();
        }
        if lang && curbuf().b_p_iminsert.get() == B_IMODE_LMAP {
            input_state()
                .no_mapping
                .set(input_state().no_mapping.get() - (1));
            input_state()
                .allow_keys
                .set(input_state().allow_keys.get() - (1));
            if repl {
                edit_state().state_global.set(MODE_LREPLACE);
            } else {
                edit_state().state_global.set(MODE_LANGMAP);
            }
            langmap_active = true;
        }

        let mut ch = plain_vgetc();

        if langmap_active {
            input_state()
                .no_mapping
                .set(input_state().no_mapping.get() + (1));
            input_state()
                .allow_keys
                .set(input_state().allow_keys.get() + (1));
        }
        edit_state().state_global.set(MODE_NORMAL_BUSY);
        s.need_flushbuf |= add_to_showcmd(ch);

        if !lit {
            if ch == CTRL_K_CONST
                && ((NV_CMDS[s.idx as usize].cmd_flags & NV_LANG) != 0 || is_extra)
                && !crate::strings::vim_haschr(&opt_vars().p_cpo.as_cstr(), K_CPO_DIGRAPH)
            {
                s.c = get_digraph(false);
                if s.c > 0 {
                    ch = s.c;
                    del_from_showcmd(3);
                    s.need_flushbuf |= add_to_showcmd(ch);
                }
            }

            langmap_adjust(&mut ch, !lang);
        }

        if is_extra {
            s.ca.extra_char = ch;
        } else {
            s.ca.nchar = ch;
        }

        if is_extra
            && s.ca.nchar == CTRL_BSL
            && (s.ca.extra_char == CTRL_N || s.ca.extra_char == CTRL_G)
        {
            s.ca.cmdchar = CTRL_BSL;
            s.ca.nchar = s.ca.extra_char;
            s.idx = find_command(s.ca.cmdchar);
        } else if (s.ca.nchar == b'n' as i32 || s.ca.nchar == b'N' as i32)
            && s.ca.cmdchar == b'g' as i32
        {
            s.ca.oap.op_type = get_op_type(ch, NUL as i32);
        } else if ch == CTRL_BSL {
            let mut towait = if opt_vars().p_ttm.get() >= 0 {
                opt_vars().p_ttm.get() as i32
            } else {
                opt_vars().p_tm.get() as i32
            };
            while {
                s.c = vpeekc();
                s.c <= 0 && towait > 0
            } {
                do_sleep(i64::from(if towait > 50 { 50 } else { towait }), false);
                towait -= 50;
            }
            if s.c > 0 {
                s.c = plain_vgetc();
                if s.c != CTRL_N && s.c != CTRL_G {
                    vungetc(s.c);
                } else {
                    s.ca.cmdchar = CTRL_BSL;
                    s.ca.nchar = s.c;
                    s.idx = find_command(s.ca.cmdchar);
                    assert!(s.idx >= 0);
                }
            }
        }

        if lang {
            input_state()
                .no_mapping
                .set(input_state().no_mapping.get() - (1));
            let mut state = GraphemeState::default();
            let mut prev_code = s.ca.nchar;

            while {
                s.c = vpeekc();
                s.c > 0 && (s.c >= 0x100 || utf_byte2len(vpeekc()) > 1)
            } {
                s.c = plain_vgetc();

                if !utf_iscomposing(prev_code, s.c, &mut state) {
                    vungetc(s.c);
                    break;
                }

                if s.ca.nchar_len == 0 {
                    s.ca.nchar_len = utf_char2bytes(s.ca.nchar, &mut s.ca.nchar_composing);
                }

                if ((s.ca.nchar_len + utf_char2len(s.c)) as usize) < s.ca.nchar_composing.len() {
                    let cur_len = s.ca.nchar_len as usize;
                    s.ca.nchar_len += utf_char2bytes(s.c, &mut s.ca.nchar_composing[cur_len..]);
                }
                prev_code = s.c;
            }
            s.ca.nchar_composing[s.ca.nchar_len as usize] = 0;
            input_state()
                .no_mapping
                .set(input_state().no_mapping.get() + (1));
            {
                let _no_u_sync = edit_state().disable_u_sync();
                gotchars_ignore();
            }
        }
    }
    input_state()
        .no_mapping
        .set(input_state().no_mapping.get() - (1));
    input_state()
        .allow_keys
        .set(input_state().allow_keys.get() - (1));
}

fn normal_invert_horizontal(s: &mut NormalState) {
    s.ca.cmdchar = match s.ca.cmdchar {
        c if c == b'l' as i32 => b'h' as i32,
        K_RIGHT => K_LEFT,
        K_S_RIGHT => K_S_LEFT,
        K_C_RIGHT => K_C_LEFT,
        c if c == b'h' as i32 => b'l' as i32,
        K_LEFT => K_RIGHT,
        K_S_LEFT => K_S_RIGHT,
        K_C_LEFT => K_C_RIGHT,
        c if c == b'>' as i32 => b'<' as i32,
        c if c == b'<' as i32 => b'>' as i32,
        c => c,
    };
    s.idx = find_command(s.ca.cmdchar);
}

fn normal_get_command_count(s: &mut NormalState) -> bool {
    if edit_state().visual_global.active.get() && edit_state().visual_global.select.get() {
        return false;
    }
    while (s.c >= b'1' as i32 && s.c <= b'9' as i32)
        || (s.ca.count0 != 0 && (s.c == K_DEL || s.c == K_KDEL || s.c == b'0' as i32))
    {
        if s.c == K_DEL || s.c == K_KDEL {
            s.ca.count0 /= 10;
            del_from_showcmd(4);
        } else if s.ca.count0 > 99_999_999 {
            s.ca.count0 = 999_999_999;
        } else {
            s.ca.count0 = s.ca.count0 * 10 + (s.c - b'0' as i32);
        }

        if s.toplevel && readbuf1_empty() {
            set_vcount_ca(&mut s.ca, &mut s.set_prevcount);
        }

        if s.ctrl_w {
            input_state()
                .no_mapping
                .set(input_state().no_mapping.get() + (1));
            input_state()
                .allow_keys
                .set(input_state().allow_keys.get() + (1));
        }

        input_state()
            .no_zero_mapping
            .set(input_state().no_zero_mapping.get() + (1));
        s.c = plain_vgetc();
        langmap_adjust(&mut s.c, true);
        input_state()
            .no_zero_mapping
            .set(input_state().no_zero_mapping.get() - (1));
        if s.ctrl_w {
            input_state()
                .no_mapping
                .set(input_state().no_mapping.get() - (1));
            input_state()
                .allow_keys
                .set(input_state().allow_keys.get() - (1));
        }
        s.need_flushbuf |= add_to_showcmd(s.c);
    }

    if s.c == CTRL_W_CONST && !s.ctrl_w && s.ca.oap.op_type == OP_NOP {
        s.ctrl_w = true;
        s.ca.opcount = s.ca.count0;
        s.ca.count0 = 0;
        input_state()
            .no_mapping
            .set(input_state().no_mapping.get() + (1));
        input_state()
            .allow_keys
            .set(input_state().allow_keys.get() + (1));
        s.c = plain_vgetc();
        langmap_adjust(&mut s.c, true);
        input_state()
            .no_mapping
            .set(input_state().no_mapping.get() - (1));
        input_state()
            .allow_keys
            .set(input_state().allow_keys.get() - (1));
        s.need_flushbuf |= add_to_showcmd(s.c);
        return true;
    }

    false
}

fn normal_finish_command(s: &mut NormalState) {
    let mut did_visual_op = false;

    if !s.command_finished {
        if !edit_state().finish_op.get()
            && s.ca.oap.op_type == 0
            && (s.idx < 0 || (NV_CMDS[s.idx as usize].cmd_flags & NV_KEEPREG) == 0)
        {
            clearop(&mut s.ca.oap);
            set_reg_var(get_default_register_name());
        }

        if s.old_mapped_len > 0 {
            s.old_mapped_len = typebuf_maplen();
        }

        if s.ca.cmdchar != K_IGNORE && s.ca.cmdchar != K_MOUSEMOVE {
            did_visual_op = edit_state().visual_global.active.get()
                && s.ca.oap.op_type != OP_NOP
                && s.ca.oap.op_type != OP_COLON;
            do_pending_operator(&mut s.ca, s.old_col, false);
        }

        if normal_need_redraw_mode_message(s) {
            normal_redraw_mode_message(s);
        }
    }

    if edit_state().visual_global.need_end.get() {
        edit_state().visual_global.need_end.set(false);
        reset_visual();
    }

    msg_state().msg_nowait.set(false);

    if edit_state().finish_op.get() || did_visual_op {
        set_reg_var(get_default_register_name());
    }

    let prev_finish_op = edit_state().finish_op.get();
    if s.ca.oap.op_type == OP_NOP {
        edit_state().finish_op.set(false);
        may_trigger_modechanged();
    }
    if prev_finish_op
        || s.ca.cmdchar == b'r' as i32
        || (s.ca.cmdchar == b'g' as i32 && s.ca.nchar == b'r' as i32)
    {
        ui_cursor_shape();
    }

    checkpcmark();
    mb_check_adjust_col(&curwin());

    if curwin().w_onebuf_opt.wo_scb.get() && s.toplevel {
        validate_cursor(&curwin());
        do_check_scrollbind(true);
    }

    if curwin().w_onebuf_opt.wo_crb.get() && s.toplevel {
        validate_cursor(&curwin());
        do_check_cursorbind();
    }

    if s.ca.oap.op_type == OP_NOP
        && ((edit_state().restart_edit.get() != 0
            && !edit_state().visual_global.active.get()
            && s.old_mapped_len == 0)
            || edit_state().visual_global.restart_select.get() == 1)
        && (s.ca.retval & CA_COMMAND_BUSY) == 0
        && stuff_empty()
        && s.ca.oap.regname == 0
    {
        if edit_state().visual_global.restart_select.get() == 1 {
            edit_state().visual_global.select.set(true);
            edit_state().visual_global.select_reg.set(0);
            may_trigger_modechanged();
            showmode();
            edit_state().visual_global.restart_select.set(0);
        }
        if edit_state().restart_edit.get() != 0
            && !edit_state().visual_global.active.get()
            && s.old_mapped_len == 0
        {
            edit(edit_state().restart_edit.get(), false, 1);
        }
    }

    if edit_state().visual_global.restart_select.get() == 2 {
        edit_state().visual_global.restart_select.set(1);
    }

    edit_state().opcount.set(s.ca.opcount);

    atom_cmd_end(&mut s.ca);

    if s.ca.oap.op_type == OP_NOP && s.ca.oap.regname == 0 && s.ca.cmdchar != K_EVENT {
        clear_showcmd();
    }
    if s.toplevel {
        norm_st(|st| st.current_oap.set(Some(s.ca.oap)));
    }
}

fn normal_execute(s: &mut NormalState, key: i32) -> i32 {
    atom_cmd_start(key);

    s.command_finished = false;
    s.ctrl_w = false;
    s.old_col = curwin().w_curswant.get();
    s.c = key;

    langmap_adjust(&mut s.c, get_real_state() != MODE_SELECT);

    if edit_state().restart_edit.get() == 0 {
        s.old_mapped_len = 0;
    } else if s.old_mapped_len != 0
        || (edit_state().visual_global.active.get() && s.mapped_len == 0 && typebuf_maplen() > 0)
    {
        s.old_mapped_len = typebuf_maplen();
    }

    if s.c == NUL as i32 {
        s.c = K_ZERO;
    }

    if edit_state().visual_global.active.get()
        && edit_state().visual_global.select.get()
        && (vim_isprintc(s.c) || s.c == NL || s.c == CAR || s.c == K_KENTER)
    {
        requeue_key(
            input_state().vgetc_char.get(),
            input_state().vgetc_mod_mask.get(),
            0,
            true,
        );
        if edit_state().restart_edit.get() != 0 {
            s.c = b'd' as i32;
        } else {
            s.c = b'c' as i32;
        }
        msg_state().msg_nowait.set(true);
        s.old_mapped_len = 0;
    }

    s.need_flushbuf = add_to_showcmd(s.c);

    while normal_get_command_count(s) {}

    if s.c == K_EVENT {
        s.ca.oap.prev_opcount = s.ca.opcount;
        s.ca.oap.prev_count0 = s.ca.count0;
    } else if s.ca.opcount != 0 {
        if s.ca.count0 != 0 {
            if s.ca.opcount >= 999_999_999 / s.ca.count0 {
                s.ca.count0 = 999_999_999;
            } else {
                s.ca.count0 *= s.ca.opcount;
            }
        } else {
            s.ca.count0 = s.ca.opcount;
        }
    }

    s.ca.opcount = s.ca.count0;
    s.ca.count1 = if s.ca.count0 == 0 { 1 } else { s.ca.count0 };

    if s.toplevel && readbuf1_empty() {
        set_vcount(
            i64::from(s.ca.count0),
            i64::from(s.ca.count1),
            s.set_prevcount,
        );
    }

    if s.ctrl_w {
        s.ca.nchar = s.c;
        s.ca.cmdchar = CTRL_W_CONST;
    } else {
        s.ca.cmdchar = s.c;
    }

    s.idx = find_command(s.ca.cmdchar);

    'finish: {
        if s.idx < 0 {
            clearopbeep(&mut s.ca.oap);
            s.command_finished = true;
            break 'finish;
        }

        if (NV_CMDS[s.idx as usize].cmd_flags & NV_NCW) != 0
            && check_text_or_curbuf_locked(Some(&mut s.ca.oap))
        {
            s.command_finished = true;
            break 'finish;
        }

        if edit_state().visual_global.active.get() && normal_handle_special_visual_command(s) {
            s.command_finished = true;
            break 'finish;
        }

        if curwin().w_onebuf_opt.wo_rl.get()
            && input_state().key_typed.get()
            && input_state().key_stuffed.get() == 0
            && (NV_CMDS[s.idx as usize].cmd_flags & NV_RL) != 0
        {
            normal_invert_horizontal(s);
        }

        if normal_need_additional_char(s) {
            normal_get_additional_char(s);
        }

        if s.need_flushbuf {
            ui_flush();
        }

        if s.ca.cmdchar != K_IGNORE && s.ca.cmdchar != K_EVENT {
            autocmd_state().did_cursorhold.set(false);
        }

        edit_state().state_global.set(MODE_NORMAL);

        if s.ca.nchar == ESC || s.ca.extra_char == ESC {
            clearop(&mut s.ca.oap);
            s.command_finished = true;
            break 'finish;
        }

        if s.ca.cmdchar != K_IGNORE {
            msg_state().msg_didout.set(false);
            msg_state().msg_col.set(0);
        }

        s.old_pos = curwin().w_cursor.get();

        if !edit_state().visual_global.active.get() && edit_state().km_startsel.get() {
            let flags = NV_CMDS[s.idx as usize].cmd_flags;
            if (flags & NV_SS) != 0 {
                start_selection();
                unshift_special(&mut s.ca);
                s.idx = find_command(s.ca.cmdchar);
                assert!(s.idx >= 0);
            } else if (flags & NV_SSS) != 0
                && (input_state().mod_mask.get() & i32::from(MOD_MASK_SHIFT)) != 0
            {
                start_selection();
                input_state()
                    .mod_mask
                    .set(input_state().mod_mask.get() & (!i32::from(MOD_MASK_SHIFT)));
            }
        }

        s.ca.arg = i32::from(NV_CMDS[s.idx as usize].cmd_arg);
        if s.toplevel {
            norm_st(|st| st.current_oap.set(Some(s.ca.oap)));
        }
        (NV_CMDS[s.idx as usize].cmd_func)(&mut s.ca);
    }

    normal_finish_command(s);
    s.ca.searchbuf = None;
    1
}

fn normal_check_stuff_buffer(_s: &mut NormalState) {
    if stuff_empty() {
        workspace_state().did_check_timestamps.set(false);

        if workspace_state().need_check_timestamps.get() {
            check_timestamps(0);
        }

        if msg_state().need_wait_return.get() {
            wait_return(0);
        }
    }
}

fn normal_check_interrupt(s: &mut NormalState) {
    if input_state().got_int.get() {
        if !msg_state().quit_more.get() {
            vgetc();
        }
        input_state().got_int.set(false);
        s.previous_got_int = true;
    } else {
        s.previous_got_int = false;
    }
}

fn normal_check_window_scrolled(_s: &mut NormalState) {
    if !edit_state().finish_op.get() {
        may_trigger_win_scrolled_resized();
    }
}

fn normal_check_cursor_moved(_s: &mut NormalState) {
    if !edit_state().finish_op.get()
        && has_event(EVENT_CURSORMOVED)
        && (autocmd_state().last_cursormoved_win.get() != curwin()
            || !equalpos(
                autocmd_state().last_cursormoved.get(),
                curwin().w_cursor.get(),
            ))
    {
        apply_autocmds(
            EVENT_CURSORMOVED,
            None,
            None,
            false,
            curbuf_opt().as_deref(),
        );
        autocmd_state()
            .last_cursormoved_win
            .set(crate::globals::curwin());
        autocmd_state()
            .last_cursormoved
            .set(curwin().w_cursor.get());
    }
}

fn normal_check_text_changed(_s: &mut NormalState) {
    if !edit_state().finish_op.get()
        && has_event(EVENT_TEXTCHANGED)
        && curbuf().b_last_changedtick.get() != buf_get_changedtick(&curbuf())
    {
        apply_autocmds(
            EVENT_TEXTCHANGED,
            None,
            None,
            false,
            curbuf_opt().as_deref(),
        );
        curbuf()
            .b_last_changedtick
            .set(buf_get_changedtick(&curbuf()));
    }
}

fn normal_check_safe_state(_s: &mut NormalState) {
    may_trigger_safestate(!op_pending() && edit_state().restart_edit.get() == 0);
}

fn normal_check_folds(_s: &mut NormalState) {
    fold_adjust_visual();

    if has_any_folding(&curwin()) && !char_avail() {
        fold_check_close();

        if (opt_vars().fdo_flags.get() & K_OPT_FDO_FLAG_ALL) != 0 {
            fold_open_cursor();
        }
    }
}

fn normal_redraw(_s: &mut NormalState) {
    update_topline(&curwin());
    validate_cursor(&curwin());

    show_cursor_info_later(false);

    if screen_state().must_redraw.get() != 0 {
        update_screen();
    } else {
        redraw_statuslines();
        if cmdline_state().redraw_cmdline.get()
            || cmdline_state().clear_cmdline.get()
            || cmdline_state().redraw_mode.get()
        {
            showmode();
        }
    }

    curbuf().b_last_used.set(os_time() as time_t);

    if let Some(p) = msg_state().keep_msg.get().clone() {
        msg_state().msg_hist_off.set(true);
        msg(&p, msg_state().keep_msg_hl_id.get());
        msg_state().msg_hist_off.set(false);
    }

    if msg_state().need_fileinfo.get() && !shortmess(K_SHM_FILEINFO) {
        fileinfo(0, 1, false);
        msg_state().need_fileinfo.set(false);
    }

    msg_state().emsg_on_display.set(false);
    msg_state().did_emsg.set(0);
    msg_state().msg_didany.set(false);
    may_clear_sb_text();

    setcursor();
}

fn normal_check(s: &mut NormalState) -> i32 {
    normal_check_stuff_buffer(s);
    normal_check_interrupt(s);

    if exc_state().did_throw.get() && input_state().ex_normal_busy.get() == 0 {
        discard_current_exception();
    }

    msg_state().msg_scroll.set(0);
    msg_state().quit_more.set(false);

    state_no_longer_safe(None);

    if screen_state().skip_redraw.get() {
        screen_state().skip_redraw.set(false);
        setcursor();
    } else if screen_state().do_redraw.get() || stuff_empty() {
        terminal_check_refresh();

        update_topline(&curwin());
        validate_cursor(&curwin());

        normal_check_cursor_moved(s);
        normal_check_text_changed(s);
        normal_check_window_scrolled(s);
        normal_check_safe_state(s);

        if curtab().tp_diff_update.get() != 0 || curtab().tp_diff_invalid.get() != 0 {
            ex_diffupdate(&mut crate::ex_docmd::Exarg::new());
            curtab().tp_diff_update.set(0);
        }

        if workspace_state().diff_need_scrollbind.get() {
            check_scrollbind(0, 0);
            workspace_state().diff_need_scrollbind.set(false);
        }

        normal_check_folds(s);
        normal_redraw(s);
        screen_state().do_redraw.set(false);

        if has_time_fd() {
            time_msg(c"first screen update", None);
            time_finish();
        }
        may_make_initial_scroll_size_snapshot();
    }

    exc_state().may_garbage_collect.set(true);
    update_curswant();

    normal_prepare(s);
    1
}

fn set_vcount_ca(cap: &mut Cmdarg, set_prevcount: &mut bool) {
    let mut count = i64::from(cap.count0);
    if cap.opcount != 0 {
        count = i64::from(cap.opcount) * if count == 0 { 1 } else { count };
    }
    set_vcount(count, if count == 0 { 1 } else { count }, *set_prevcount);
    *set_prevcount = false;
}

pub fn visualinfo() -> Visualinfo {
    Visualinfo {
        vi_start: edit_state().visual_global.start.get(),
        vi_end: curwin().w_cursor.get(),
        vi_mode: edit_state().visual_global.mode.get(),
        vi_curswant: curwin().w_curswant.get(),
    }
}

pub fn end_visual_mode() {
    edit_state().visual_global.select_exclu_adj.set(false);
    edit_state().visual_global.active.set(false);
    setmouse();
    input_state().mouse_dragging.set(0);

    curbuf().b_visual.set(visualinfo());
    curbuf()
        .b_visual_mode_eval
        .set(edit_state().visual_global.mode.get());
    if !virtual_active(&curwin()) {
        curwin().w_cursor.set_coladd(0);
    }

    may_clear_cmdline();

    adjust_cursor_eol();
    may_trigger_modechanged();
}

pub fn reset_visual_and_resel() {
    if edit_state().visual_global.active.get() {
        end_visual_mode();
        redraw_curbuf_later(UPD_INVERTED);
    }
    edit_state().visual_global.reselect.set(0);
}

pub fn reset_visual() {
    if edit_state().visual_global.active.get() {
        end_visual_mode();
        redraw_curbuf_later(UPD_INVERTED);
        edit_state().visual_global.reselect.set(0);
    }
}

pub fn restore_visual_mode() {
    let orig = norm_st(|st| st.visual_mode_orig.replace(NUL as i32));
    if orig != NUL as i32 {
        curbuf().b_visual.vi_mode.set(orig);
    }
}

fn find_is_eval_item(
    line_bytes: &[u8],
    idx: usize,
    colp: &mut i32,
    bnp: &mut i32,
    dir: i32,
) -> bool {
    let b0 = line_bytes.get(idx).copied().unwrap_or(0);
    if (b0 == b']' && dir == BACKWARD) || (b0 == b'[' && dir == FORWARD) {
        *bnp += 1;
    }
    if *bnp > 0 {
        if (b0 == b'[' && dir == BACKWARD) || (b0 == b']' && dir == FORWARD) {
            *bnp -= 1;
        }
        return true;
    }

    if b0 == b'.' {
        return true;
    }

    let gt_idx = if dir == BACKWARD { idx } else { idx + 1 };
    let dash_idx = if dir == BACKWARD {
        idx.wrapping_sub(1)
    } else {
        idx
    };
    if line_bytes.get(gt_idx) == Some(&b'>') && line_bytes.get(dash_idx) == Some(&b'-') {
        *colp += dir;
        return true;
    }
    false
}

pub fn find_ident_under_cursor(find_type: i32, textcol_out: Option<&mut i32>) -> Vec<u8> {
    let mut textcol: i32 = 0;
    let has_textcol = textcol_out.is_some();
    let ident = find_ident_at_pos(
        &curwin(),
        curwin().w_cursor.get().lnum,
        curwin().w_cursor.get().col,
        if has_textcol {
            Some(&mut textcol)
        } else {
            None
        },
        find_type,
    );
    if let Some(out) = textcol_out {
        *out = textcol;
    }
    ident
}

pub fn find_ident_at_pos(
    wp: &WinInfoInfo,
    lnum: Linenr,
    mut startcol: Colnr,
    textcol: Option<&mut i32>,
    find_type: i32,
) -> Vec<u8> {
    let mut col: i32 = 0;
    let mut this_class: i32 = 0;
    let mut prev_class: i32;
    let mut prevcol: i32;
    let mut bn: i32;

    let line_cstr = ml_get_buf(&wp.buf(), lnum);
    let line_bytes = line_cstr.to_bytes_with_nul();
    let mut i = if (find_type & FIND_IDENT) != 0 { 0 } else { 1 };
    while i < 2 {
        col = startcol;
        while line_bytes.get(col as usize).copied().unwrap_or(0) != 0 {
            if (find_type & FIND_EVAL) != 0 && line_bytes[col as usize] == b']' {
                break;
            }
            this_class = mb_get_class(&line_bytes[col as usize..]);
            if this_class != 0 && (i == 1 || this_class != 1) {
                break;
            }
            col += utfc_ptr2len(&line_bytes[col as usize..]);
        }

        let at_rbracket = line_bytes.get(col as usize) == Some(&b']');
        bn = i32::from(at_rbracket);

        if (find_type & FIND_EVAL) != 0 && at_rbracket {
            this_class = mb_get_class(b"a");
        } else {
            this_class = mb_get_class(&line_bytes[col as usize..]);
        }
        while col > 0 && this_class != 0 {
            prevcol = col - 1 - crate::mbyte::utf_head_off_slice(line_bytes, (col - 1) as usize);
            prev_class = mb_get_class(&line_bytes[prevcol as usize..]);
            if this_class != prev_class
                && (i == 0 || prev_class == 0 || (find_type & FIND_IDENT) != 0)
                && ((find_type & FIND_EVAL) == 0
                    || prevcol == 0
                    || !find_is_eval_item(
                        line_bytes,
                        prevcol as usize,
                        &mut prevcol,
                        &mut bn,
                        BACKWARD,
                    ))
            {
                break;
            }
            col = prevcol;
        }

        this_class = this_class.min(2);
        if (find_type & FIND_STRING) == 0 || this_class == 2 {
            break;
        }
        i += 1;
    }

    if line_bytes.get(col as usize).copied().unwrap_or(0) == 0 || (i == 0 && this_class != 2) {
        if (find_type & FIND_STRING) != 0 {
            emsg(tr(c"E348: No string under cursor"));
        } else {
            emsg(tr(E_NOIDENT));
        }
        return Vec::new();
    }
    let ptr_bytes = &line_bytes[col as usize..];
    if let Some(textcol) = textcol {
        *textcol = col;
    }

    bn = 0;
    startcol -= col;
    col = 0;
    this_class = mb_get_class(ptr_bytes);
    while (col as usize) < ptr_bytes.len()
        && ((if i == 0 {
            mb_get_class(&ptr_bytes[col as usize..]) == this_class
        } else {
            mb_get_class(&ptr_bytes[col as usize..]) != 0
        }) || ((find_type & FIND_EVAL) != 0
            && col <= startcol
            && find_is_eval_item(ptr_bytes, col as usize, &mut col, &mut bn, FORWARD)))
    {
        col += crate::mbyte::utfc_slice2len(&ptr_bytes[col as usize..]) as Colnr;
    }

    assert!(col >= 0);
    ptr_bytes[..(col as usize).min(ptr_bytes.len())].to_vec()
}

fn prep_redo_cmd(cap: &mut Cmdarg) {
    let composing = cap.nchar_len > 0;
    prep_redo(true, composing, atom_cmd_spec(cap));
    if composing {
        redo_append_str(crate::memory::bytes_until_nul(&cap.nchar_composing));
    }
}

fn checkclearop(oap: &mut Oparg) -> bool {
    if oap.op_type == OP_NOP {
        return false;
    }
    clearopbeep(&mut *oap);
    true
}

fn checkclearopq(oap: &mut Oparg) -> bool {
    if oap.op_type == OP_NOP && !edit_state().visual_global.active.get() {
        return false;
    }
    clearopbeep(&mut *oap);
    true
}

pub fn clearop(oap: &mut Oparg) {
    oap.op_type = OP_NOP;
    oap.regname = 0;
    oap.motion_force = NUL as i32;
    oap.use_reg_one = false;
    oap.restore_cursor = false;
    edit_state().motion_force.set(NUL as i32);
}

pub fn clearopbeep(oap: &mut Oparg) {
    if oap.op_type == OP_MCURSOR && oap.motion_type != MT_UNKNOWN {
        return;
    }
    clearop(&mut *oap);
    beep_flush();
}

fn unshift_special(cap: &mut Cmdarg) {
    cap.cmdchar = match cap.cmdchar {
        K_S_RIGHT => K_RIGHT,
        K_S_LEFT => K_LEFT,
        K_S_UP => K_UP,
        K_S_DOWN => K_DOWN,
        K_S_HOME => K_HOME,
        K_S_END => K_END,
        c => c,
    };
    let mut mm = input_state().mod_mask.get();
    cap.cmdchar = simplify_key(cap.cmdchar, &mut mm);
    input_state().mod_mask.set(mm);
}

pub fn may_clear_cmdline() {
    if cmdline_state().mode_displayed.get() {
        cmdline_state().clear_cmdline.set(true);
    } else {
        clear_showcmd();
    }
}

pub fn clear_showcmd() {
    if !opt_vars().p_sc.get() {
        return;
    }

    if edit_state().visual_global.active.get() && !char_avail() {
        let cursor_bot = lt(
            edit_state().visual_global.start.get(),
            curwin().w_cursor.get(),
        );
        let mut leftcol: Colnr = 0;
        let mut rightcol: Colnr = 0;
        let mut top: Linenr;
        let mut bot: Linenr;

        if cursor_bot {
            top = edit_state().visual_global.start.get().lnum;
            bot = curwin().w_cursor.get().lnum;
        } else {
            top = curwin().w_cursor.get().lnum;
            bot = edit_state().visual_global.start.get().lnum;
        }
        has_folding(&curwin(), top, Some(&mut top), None);
        has_folding(&curwin(), bot, None, Some(&mut bot));
        let lines = bot - top + 1;

        let mut sc_buf = [0u8; SHOWCMD_BUFLEN];
        if edit_state().visual_global.mode.get() == CTRL_V_CONST {
            let saved_sbr = opt_vars().p_sbr.take();
            let saved_w_sbr = curwin().w_onebuf_opt.wo_sbr.take();

            let mut cursor = curwin().w_cursor.get();
            let mut v_start = edit_state().visual_global.start.get();
            getvcols(
                &curwin(),
                &mut cursor,
                &mut v_start,
                &mut leftcol,
                &mut rightcol,
                GETVCOL_END_EXCL_LBR,
            );
            curwin().w_cursor.set(cursor);
            edit_state().visual_global.start.set(v_start);
            opt_vars().p_sbr.set(saved_sbr);
            curwin().w_onebuf_opt.wo_sbr.set(saved_w_sbr);
            format_to_buf!(
                &mut sc_buf,
                c"%lldx%lld",
                lines as i64,
                (i64::from(rightcol) - i64::from(leftcol) + 1) as i64,
            );
        } else if edit_state().visual_global.mode.get() == b'V' as i32
            || edit_state().visual_global.start.get().lnum != curwin().w_cursor.get().lnum
        {
            format_to_buf!(&mut sc_buf, c"%lld", lines as i64);
        } else {
            let (s_cstr, e_cstr) = if cursor_bot {
                (
                    ml_get_pos(&edit_state().visual_global.start.get()),
                    get_cursor_pos_ptr(),
                )
            } else {
                (
                    get_cursor_pos_ptr(),
                    ml_get_pos(&edit_state().visual_global.start.get()),
                )
            };
            let mut bytes: i32 = 0;
            let mut chars: i32 = 0;
            let s_addr = s_cstr.as_ptr() as usize;
            let e_addr = e_cstr.as_ptr() as usize;
            let inclusive = opt_vars().p_sel.first_byte() != b'e';
            let mut off = 0usize;

            while if inclusive {
                s_addr.wrapping_add(off) <= e_addr
            } else {
                s_addr.wrapping_add(off) < e_addr
            } {
                let l = utfc_ptr2len(&s_cstr[off.min(s_cstr.to_bytes().len())..]);
                if l == 0 {
                    bytes += 1;
                    chars += 1;
                    break;
                }
                bytes += l;
                chars += 1;
                off += l as usize;
            }
            if bytes == chars {
                format_to_buf!(&mut sc_buf, c"%d", chars);
            } else {
                format_to_buf!(&mut sc_buf, c"%d-%d", chars, bytes);
            }
        }
        let limit = if ui_has(K_UIMESSAGES) {
            SHOWCMD_BUFLEN - 1
        } else {
            SHOWCMD_COLS
        };
        sc_buf[limit] = 0;
        norm_st(|st| {
            st.showcmd_buf.set(sc_buf);
            st.showcmd_visual.set(true);
        });
    } else {
        norm_st(|st| {
            let mut sc_buf = st.showcmd_buf.get();
            sc_buf[0] = 0;
            st.showcmd_buf.set(sc_buf);
            st.showcmd_visual.set(false);
        });

        if norm_st(|st| st.showcmd_is_clear.get()) {
            return;
        }
    }

    display_showcmd();
}

pub fn add_to_showcmd(c: i32) -> bool {
    const IGNORE: &[i32] = &[
        K_IGNORE,
        K_LEFTMOUSE,
        K_LEFTDRAG,
        K_LEFTRELEASE,
        K_MOUSEMOVE,
        K_MIDDLEMOUSE,
        K_MIDDLEDRAG,
        K_MIDDLERELEASE,
        K_RIGHTMOUSE,
        K_RIGHTDRAG,
        K_RIGHTRELEASE,
        K_MOUSEDOWN,
        K_MOUSEUP,
        K_MOUSELEFT,
        K_MOUSERIGHT,
        K_X1MOUSE,
        K_X1DRAG,
        K_X1RELEASE,
        K_X2MOUSE,
        K_X2DRAG,
        K_X2RELEASE,
        K_EVENT,
        K_COMMAND,
        K_LUA,
    ];

    if !opt_vars().p_sc.get()
        || msg_state().msg_silent.get() != 0
        || input_state().ex_normal_busy.get() != 0
        || input_state().key_stuffed.get() != 0
    {
        return false;
    }

    if norm_st(|st| st.showcmd_visual.replace(false)) {
        norm_st(|st| {
            let mut sc_buf = st.showcmd_buf.get();
            sc_buf[0] = 0;
            st.showcmd_buf.set(sc_buf);
        });
    }

    if is_special(c) && IGNORE.contains(&c) {
        return false;
    }

    let mut mbyte_buf: [u8; MB_MAXCHAR + 1] = [0; MB_MAXCHAR + 1];
    let tc;
    let p_cstr: &CStr = if c <= 0x7f || !vim_isprintc(c) {
        tc = transchar(c);
        if tc.to_bytes() == b" " { c"<20>" } else { &tc }
    } else {
        let len = utf_char2bytes(c, &mut mbyte_buf) as usize;
        mbyte_buf[len] = 0;
        crate::memory::bytes_as_cstr(&mbyte_buf)
    };

    let mut sc_buf = norm_st(|st| st.showcmd_buf.get());
    let old_len = crate::memory::bytes_until_nul(&sc_buf).len();
    let p_bytes = p_cstr.to_bytes_with_nul();
    let extra_len = p_bytes.len() - 1;
    let limit = if ui_has(K_UIMESSAGES) {
        SHOWCMD_BUFLEN - 1
    } else {
        SHOWCMD_COLS
    };
    let dst_pos = if old_len + extra_len > limit {
        let overflow = old_len + extra_len - limit;
        sc_buf.copy_within(overflow..=old_len, 0);
        old_len - overflow
    } else {
        old_len
    };
    sc_buf[dst_pos..dst_pos + p_bytes.len()].copy_from_slice(p_bytes);
    norm_st(|st| st.showcmd_buf.set(sc_buf));

    if char_avail() {
        return false;
    }

    display_showcmd();
    true
}

pub fn add_to_showcmd_c(c: i32) {
    add_to_showcmd(c);
    setcursor();
}

fn del_from_showcmd(mut len: i32) {
    if !opt_vars().p_sc.get() {
        return;
    }
    norm_st(|st| {
        let mut sc_buf = st.showcmd_buf.get();
        let old_len = crate::memory::bytes_until_nul(&sc_buf).len() as i32;
        len = len.min(old_len);
        sc_buf[(old_len - len) as usize] = 0;
        st.showcmd_buf.set(sc_buf);
    });

    if !char_avail() {
        display_showcmd();
    }
}

pub fn push_showcmd() {
    if opt_vars().p_sc.get() {
        norm_st(|st| st.old_showcmd_buf.set(st.showcmd_buf.get()));
    }
}

pub fn pop_showcmd() {
    if !opt_vars().p_sc.get() {
        return;
    }
    norm_st(|st| st.showcmd_buf.set(st.old_showcmd_buf.get()));
    display_showcmd();
}

pub fn showcmd_update_clear_state() {
    norm_st(|st| st.showcmd_is_clear.set(st.showcmd_buf.get()[0] == 0));
}

pub fn display_showcmd() {
    if mc_replaying() {
        return;
    }

    showcmd_update_clear_state();
    let is_clear = norm_st(|st| st.showcmd_is_clear.get());

    if opt_vars().p_sloc.first_byte() == b's' {
        if is_clear && input_state().vgetc_busy.get() == 0 {
            curwin().w_redr_status.set(true);
        } else {
            win_redr_status(&curwin());
            setcursor();
        }
        return;
    }
    if opt_vars().p_sloc.first_byte() == b't' {
        if is_clear && input_state().vgetc_busy.get() == 0 {
            workspace_state().redraw_tabline.set(true);
        } else {
            draw_tabline();
            setcursor();
        }
        return;
    }

    let mut mc_buf: [u8; 16] = [0; 16];
    let mc_len = mc_showcmd(&mut mc_buf);
    let sc_buf = norm_st(|st| st.showcmd_buf.get());
    let sc_cstr = crate::memory::bytes_as_cstr(&sc_buf);

    if ui_has(K_UIMESSAGES) {
        let mut content_items: [Object; 1] = [NIL_OBJ];
        let mut chunk_items: [Object; 3] = [NIL_OBJ; 3];
        let mut ext_buf: [u8; 16 + SHOWCMD_BUFLEN] = [0; 16 + SHOWCMD_BUFLEN];
        ext_buf[..mc_len].copy_from_slice(&mc_buf[..mc_len]);
        crate::memory::copy_bytes_to_c_buf(
            &mut ext_buf[mc_len..],
            if is_clear { b"" } else { sc_cstr.to_bytes() },
        );
        let mut size = 0;
        if ext_buf[0] != 0 {
            chunk_items[0] = integer_obj(0);
            chunk_items[1] = cstr_as_obj(Some(crate::memory::bytes_as_cstr(&ext_buf)));
            chunk_items[2] = integer_obj(0);
            let chunk = Array::from_slice(&mut chunk_items[..3]);
            content_items[0] = array_obj(chunk);
            size = 1;
        }
        let content = Array::from_slice(&mut content_items[..size]);
        ui_call_msg_showcmd(content);
        return;
    }
    if opt_vars().p_ch.get() == 0 {
        return;
    }

    msg_grid_validate();
    let showcmd_row = screen_state().rows_global.get() - 1;
    grid_line_start(&msg_state().msg_grid_adj, showcmd_row);

    let mut len = if mc_len > 0 {
        grid_line_puts(
            screen_state().sc_col.get(),
            CStr::from_bytes_until_nul(&mc_buf).unwrap_or(c""),
            -1,
            0,
        )
    } else {
        0
    };
    if !is_clear {
        len += grid_line_puts(
            screen_state().sc_col.get() + len,
            sc_cstr,
            -1,
            hl_attr(HLF_MSG as i32),
        );
    }
    len = len.min(SHOWCMD_COLS as i32);

    grid_line_puts(
        screen_state().sc_col.get() + len,
        crate::memory::bytes_as_cstr(&b"          \0"[len as usize..]),
        -1,
        hl_attr(HLF_MSG as i32),
    );

    grid_line_flush();
}

pub fn get_vtopline(wp: &WinInfoInfo) -> i32 {
    plines_m_win_fill(wp, 1, wp.w_topline.get()) - wp.w_topfill.get()
}

pub fn do_check_scrollbind(check: bool) {
    let vtopline = get_vtopline(&curwin());

    if check && curwin().w_onebuf_opt.wo_scb.get() {
        let (old_curwin, old_buf, old_vtopline, old_leftcol) = norm_st(|st| {
            (
                st.do_check_scrollbind_old_curwin.get(),
                st.do_check_scrollbind_old_buf.get(),
                st.do_check_scrollbind_old_vtopline.get(),
                st.do_check_scrollbind_old_leftcol.get(),
            )
        });
        if workspace_state().did_syncbind.get() {
            workspace_state().did_syncbind.set(false);
        } else if old_curwin == curwin() {
            if (old_buf == curwin().w_buffer.get() || curwin().w_onebuf_opt.wo_diff.get())
                && (vtopline != old_vtopline || curwin().w_leftcol.get() != old_leftcol)
            {
                check_scrollbind(
                    vtopline - old_vtopline,
                    curwin().w_leftcol.get() - old_leftcol,
                );
            }
        } else if crate::strings::vim_haschr(&opt_vars().p_sbo.as_cstr(), b'j' as i32) {
            check_scrollbind(vtopline - curwin().w_scbind_pos.get(), 0);
        }
        curwin().w_scbind_pos.set(vtopline);
    }

    let cwin = crate::globals::curwin();
    let cbuf = curwin().w_buffer.get();
    let lcol = curwin().w_leftcol.get();
    norm_st(|st| {
        st.do_check_scrollbind_old_curwin.set(cwin);
        st.do_check_scrollbind_old_vtopline.set(vtopline);
        st.do_check_scrollbind_old_buf.set(cbuf);
        st.do_check_scrollbind_old_leftcol.set(lcol);
    });
}

pub fn check_scrollbind(vtopline_diff: Linenr, leftcol_diff: i32) {
    let old_curwin = curwin();
    let old_curbuf = workspace_state().curbuf.get();
    let old_visual_select = edit_state().visual_global.select.get();
    let old_visual_active = edit_state().visual_global.active.get();
    let tgt_leftcol = old_curwin.w_leftcol.get();

    let want_ver = old_curwin.w_onebuf_opt.wo_diff.get()
        || (crate::strings::vim_haschr(&opt_vars().p_sbo.as_cstr(), b'v' as i32)
            && vtopline_diff != 0);
    let want_hor = crate::strings::vim_haschr(&opt_vars().p_sbo.as_cstr(), b'h' as i32)
        && (leftcol_diff != 0 || vtopline_diff != 0);

    edit_state().visual_global.select.set(false);
    edit_state().visual_global.active.set(false);
    for wp in for_all_windows_ptr() {
        set_curwin(wp);
        workspace_state().curbuf.set(curwin().w_buffer.get());
        if curwin() != old_curwin && curwin().w_onebuf_opt.wo_scb.get() {
            if want_ver {
                if old_curwin.w_onebuf_opt.wo_diff.get() && curwin().w_onebuf_opt.wo_diff.get() {
                    diff_set_topline(&old_curwin, &curwin());
                } else {
                    curwin()
                        .w_scbind_pos
                        .set(curwin().w_scbind_pos.get() + (vtopline_diff));
                    let curr_vtopline = get_vtopline(&curwin());
                    let max_vtopline = curr_vtopline
                        + curwin().w_topfill.get()
                        + plines_m_win_fill(
                            &crate::globals::curwin(),
                            curwin().w_topline.get() + 1,
                            curbuf().b_ml.ml_line_count.get(),
                        );
                    let new_vtopline = curwin().w_scbind_pos.get().min(max_vtopline).max(1);
                    let y = new_vtopline - curr_vtopline;
                    if y > 0 {
                        scrollup(&curwin(), y, false);
                    } else {
                        scrolldown(&curwin(), -y, false);
                    }
                }

                redraw_later(Some(&crate::globals::curwin()), UPD_VALID);
                cursor_correct(&curwin());
                curwin().w_redr_status.set(true);
            }

            if want_hor {
                set_leftcol(tgt_leftcol);
            }
        }
    }

    edit_state().visual_global.select.set(old_visual_select);
    edit_state().visual_global.active.set(old_visual_active);
    set_curwin(old_curwin);
    workspace_state().curbuf.set(old_curbuf);
}

fn nv_ignore(cap: &mut Cmdarg) {
    cap.retval |= CA_COMMAND_BUSY;
}

fn nv_nop(_cap: &mut Cmdarg) {}

fn nv_error(cap: &mut Cmdarg) {
    clearopbeep(&mut cap.oap);
}

fn nv_help(cap: &mut Cmdarg) {
    if !checkclearopq(&mut cap.oap) {
        ex_help(&mut crate::ex_docmd::Exarg::new());
    }
}

fn nv_addsub(cap: &mut Cmdarg) {
    if bt_prompt(Some(&crate::globals::curbuf())) && !prompt_curpos_editable() {
        clearopbeep(&mut cap.oap);
    } else if !edit_state().visual_global.active.get() && cap.oap.op_type == OP_NOP {
        prep_redo_cmd(cap);
        cap.oap.op_type = if cap.cmdchar == CTRL_A {
            OP_NR_ADD
        } else {
            OP_NR_SUB
        };
        op_addsub(&mut cap.oap, cap.count1, cap.arg != 0);
        cap.oap.op_type = OP_NOP;
    } else if edit_state().visual_global.active.get() {
        nv_operator(cap);
    } else {
        clearop(&mut cap.oap);
    }
}

fn nv_page(cap: &mut Cmdarg) {
    if checkclearop(&mut cap.oap) {
        return;
    }

    if (input_state().mod_mask.get() & MOD_MASK_CTRL) != 0 {
        if cap.arg == BACKWARD {
            goto_tabpage(-cap.count1);
        } else {
            goto_tabpage(cap.count0);
        }
    } else {
        pagescroll(cap.arg, cap.count1, false);
    }
}

fn nv_gd(oap: &mut Oparg, nchar: i32, thisblock: i32) {
    let ident = find_ident_under_cursor(FIND_IDENT, None);
    if ident.is_empty() || !find_decl(&ident, nchar == b'd' as i32, thisblock != 0, SEARCH_START) {
        clearopbeep(&mut *oap);
        return;
    }

    if (opt_vars().fdo_flags.get() & K_OPT_FDO_FLAG_SEARCH) != 0
        && input_state().key_typed.get()
        && oap.op_type == OP_NOP
    {
        fold_open_cursor();
    }
    if messaging() && msg_state().msg_silent.get() == 0 && !shortmess(K_SHM_SEARCHCOUNT) {
        cmdline_state().clear_cmdline.set(true);
    }
}

fn is_ident(line_b: &[u8], offset: i32) -> bool {
    let mut incomment = false;
    let mut instring: i32 = 0;
    let mut prev: i32 = 0;

    for &cur_b in &line_b[..(offset.max(0) as usize).min(line_b.len())] {
        let cur = i32::from(cur_b);
        if instring != 0 {
            if prev != b'\\' as i32 && cur == instring {
                instring = 0;
            }
        } else if (cur == b'"' as i32 || cur == b'\'' as i32) && !incomment {
            instring = cur;
        } else if incomment {
            if prev == b'*' as i32 && cur == b'/' as i32 {
                incomment = false;
            }
        } else if prev == b'/' as i32 && cur == b'*' as i32 {
            incomment = true;
        } else if prev == b'/' as i32 && cur == b'/' as i32 {
            return false;
        }

        prev = cur;
    }

    !incomment && instring == 0
}

pub fn find_decl(ptr_bytes: &[u8], locally: bool, thisblock: bool, flags_arg: i32) -> bool {
    let len = ptr_bytes.len();
    {
        let par_pos: CursorPos;
        let mut found_pos: CursorPos = CursorPos {
            lnum: 0,
            col: 0,
            coladd: 0,
        };
        let mut t: bool;
        let mut retval = true;
        let mut incll = false;
        let mut searchflags = flags_arg;

        let patsize = len + 7;
        let mut pat_vec = vec![0u8; patsize];

        assert!(patsize <= i32::MAX as usize);
        let patlen = format_to_buf!(
            &mut pat_vec,
            if vim_iswordp(ptr_bytes) {
                c"\\V\\<%.*s\\>"
            } else {
                c"\\V%.*s"
            },
            len as i32,
            ptr_bytes,
        ) as usize;
        let pat_cstr = crate::memory::bytes_as_cstr(&pat_vec);

        let old_pos = curwin().w_cursor.get();
        let save_p_ws = opt_vars().p_ws.get();
        let save_p_scs = opt_vars().p_scs.get();
        opt_vars().p_ws.set(false);
        opt_vars().p_scs.set(false);

        if !locally || !findpar(&mut incll, BACKWARD, 1, b'{' as i32, false) {
            setpcmark();
            curwin().w_cursor.set_lnum(1);
            par_pos = curwin().w_cursor.get();
        } else {
            par_pos = curwin().w_cursor.get();
            while curwin().w_cursor.get().lnum > 1
                && !crate::charset::skipwhite_slice(&crate::cursor::get_cursor_line_slice())
                    .is_empty()
            {
                curwin().w_cursor.sub_lnum(1);
            }
        }
        curwin().w_cursor.set_col(0);

        clearpos(&mut found_pos);
        loop {
            let mut cursor_pos = curwin().w_cursor.get();
            t = searchit(
                Some(&curwin()),
                &curbuf(),
                &mut cursor_pos,
                None,
                FORWARD,
                pat_cstr.to_bytes(),
                patlen,
                1,
                searchflags,
                RE_LAST,
                false,
                None,
            ) != 0;
            curwin().w_cursor.set(cursor_pos);
            if curwin().w_cursor.get().lnum >= old_pos.lnum {
                t = false;
            }

            if thisblock && t {
                let maxtravel = i64::from(old_pos.lnum - curwin().w_cursor.get().lnum + 1);
                if let Some(pos) = findmatchlimit(None, b'}' as i32, FM_FORWARD, maxtravel)
                    && pos.lnum < old_pos.lnum
                {
                    curwin().w_cursor.set(pos);
                    continue;
                }
            }

            if !t {
                if found_pos.lnum != 0 {
                    curwin().w_cursor.set(found_pos);
                    t = true;
                }
                break;
            }
            if get_leader_len(&crate::cursor::get_cursor_line_slice(), None, false, true) > 0 {
                curwin().w_cursor.add_lnum(1);
                curwin().w_cursor.set_col(0);
                continue;
            }
            let valid = is_ident(
                &crate::cursor::get_cursor_line_slice(),
                curwin().w_cursor.get().col,
            );

            if !valid && found_pos.lnum != 0 {
                curwin().w_cursor.set(found_pos);
                break;
            }
            if valid && !locally {
                break;
            }
            if valid && curwin().w_cursor.get().lnum >= par_pos.lnum {
                if found_pos.lnum != 0 {
                    curwin().w_cursor.set(found_pos);
                }
                break;
            }

            if !valid {
                clearpos(&mut found_pos);
            } else {
                found_pos = curwin().w_cursor.get();
            }
            searchflags &= !SEARCH_START;
        }

        if !t {
            retval = false;
            curwin().w_cursor.set(old_pos);
        } else {
            curwin().w_set_curswant.set(true);
            reset_search_dir();
        }

        drop(pat_vec);
        opt_vars().p_ws.set(save_p_ws);
        opt_vars().p_scs.set(save_p_scs);

        retval
    }
}

pub fn nv_screengo(oap: &mut Oparg, dir: i32, mut dist: i32, skip_conceal: bool) -> bool {
    let mut linelen = linetabsize_disp(&curwin(), curwin().w_cursor.get().lnum);
    let mut retval = true;
    let mut atend = false;

    oap.motion_type = MT_CHAR_WISE;
    oap.inclusive = curwin().w_curswant.get() == MAXCOL;

    let mut want = vcol2disp_vcol(
        &curwin(),
        curwin().w_cursor.get().lnum,
        curwin().w_curswant.get(),
    );

    let col_off1 = win_col_off(&curwin());
    let col_off2 = col_off1 - win_col_off2(&curwin());
    let width1 = curwin().w_view_width.get() - col_off1;
    let mut width2 = curwin().w_view_width.get() - col_off2;

    if width2 == 0 {
        width2 = 1;
    }

    if curwin().w_view_width.get() != 0 {
        let mut n: i32;
        if want == MAXCOL {
            atend = true;
            validate_virtcol(&curwin());
            let virtcol = cursor_disp_vcol(&curwin());
            if width1 <= 0 {
                want = 0;
            } else {
                want = width1 - 1;
                if virtcol > want {
                    want += ((virtcol - want - 1) / width2 + 1) * width2;
                }
            }
        } else {
            if linelen > width1 {
                n = ((linelen - width1 - 1) / width2 + 1) * width2 + width1;
            } else {
                n = width1;
            }
            want = want.min(n - 1);
        }

        while dist > 0 {
            dist -= 1;
            if dir == BACKWARD {
                let cursor_lnum = curwin().w_cursor.get().lnum;
                if want >= width1 && !has_folding(&curwin(), cursor_lnum, None, None) {
                    want -= width2;
                } else {
                    if curwin().w_cursor.get().lnum <= 1 {
                        retval = false;
                        break;
                    }
                    cursor_up_inner(&curwin(), 1, skip_conceal);

                    linelen = linetabsize_disp(&curwin(), curwin().w_cursor.get().lnum);
                    if linelen > width1 {
                        let w = (((linelen - width1 - 1) / width2) + 1) * width2;
                        assert!(w <= 0 || want <= i32::MAX - w);
                        want += w;
                    }
                }
            } else {
                if linelen > width1 {
                    n = ((linelen - width1 - 1) / width2 + 1) * width2 + width1;
                } else {
                    n = width1;
                }
                let cursor_lnum = curwin().w_cursor.get().lnum;
                if want + width2 < n && !has_folding(&curwin(), cursor_lnum, None, None) {
                    want += width2;
                } else {
                    if curwin().w_cursor.get().lnum >= curwin().buf().b_ml.ml_line_count.get() {
                        retval = false;
                        break;
                    }
                    cursor_down_inner(&curwin(), 1, skip_conceal);
                    want %= width2;

                    if want >= width1 {
                        want -= width2;
                    }
                    linelen = linetabsize_disp(&curwin(), curwin().w_cursor.get().lnum);
                }
            }
        }
    }

    let want_vcol = if virtual_active(&curwin()) && atend {
        MAXCOL
    } else {
        disp_vcol2vcol(&curwin(), curwin().w_cursor.get().lnum, want)
    };
    coladvance(&curwin(), want_vcol);

    if curwin().w_cursor.get().col > 0 && curwin().w_onebuf_opt.wo_wrap.get() {
        validate_virtcol(&curwin());
        let mut virtcol = cursor_disp_vcol(&curwin());
        if virtcol > width1 && !get_showbreak_value(&curwin()).is_empty() {
            virtcol -= crate::mbyte::mb_string2cells(get_showbreak_value(&curwin()).as_bytes());
        }

        let c = crate::mbyte::utf_slice2char(&crate::cursor::get_cursor_pos_slice());
        if dir == FORWARD && virtcol < want && want <= width1 && !vim_isprintc(c) && c > 255 {
            oneright();
        }

        if virtcol > want
            && (if want < width1 {
                want > width1 / 2
            } else {
                (want - width1) % width2 > width2 / 2
            })
        {
            curwin().w_cursor.sub_col(1);
        }
    }

    curwin()
        .w_curswant
        .set(if atend { MAXCOL } else { want_vcol });
    adjust_skipcol();

    retval
}

pub fn nv_scroll_line(cap: &mut Cmdarg) {
    if !checkclearop(&mut cap.oap) {
        scroll_redraw(cap.arg, cap.count1);
    }
}

fn nv_z_get_count(cap: &mut Cmdarg, nchar_arg: &mut i32) -> bool {
    let mut nchar = *nchar_arg;

    if checkclearop(&mut cap.oap) {
        return false;
    }
    let mut n = nchar - b'0' as i32;

    loop {
        input_state()
            .no_mapping
            .set(input_state().no_mapping.get() + (1));
        input_state()
            .allow_keys
            .set(input_state().allow_keys.get() + (1));
        nchar = plain_vgetc();
        langmap_adjust(&mut nchar, true);
        input_state()
            .no_mapping
            .set(input_state().no_mapping.get() - (1));
        input_state()
            .allow_keys
            .set(input_state().allow_keys.get() - (1));
        add_to_showcmd(nchar);

        if nchar == K_DEL || nchar == K_KDEL {
            n /= 10;
        } else if ascii_isdigit(nchar) {
            if !vim_append_digit_int(&mut n, nchar - b'0' as i32) {
                clearopbeep(&mut cap.oap);
                break;
            }
        } else if nchar == CAR {
            win_setheight(n);
            break;
        } else if nchar == b'l' as i32
            || nchar == b'h' as i32
            || nchar == K_LEFT
            || nchar == K_RIGHT
        {
            cap.count1 = if n != 0 { n * cap.count1 } else { cap.count1 };
            *nchar_arg = nchar;
            return true;
        } else {
            clearopbeep(&mut cap.oap);
            break;
        }
    }
    cap.oap.op_type = OP_NOP;
    false
}

fn nv_zg_zw(cap: &mut Cmdarg, mut nchar: i32) -> bool {
    let mut undo = false;

    if nchar == b'u' as i32 {
        input_state()
            .no_mapping
            .set(input_state().no_mapping.get() + (1));
        input_state()
            .allow_keys
            .set(input_state().allow_keys.get() + (1));
        nchar = plain_vgetc();
        langmap_adjust(&mut nchar, true);
        input_state()
            .no_mapping
            .set(input_state().no_mapping.get() - (1));
        input_state()
            .allow_keys
            .set(input_state().allow_keys.get() - (1));
        add_to_showcmd(nchar);

        if !crate::strings::vim_haschr(c"gGwW", nchar) {
            clearopbeep(&mut cap.oap);
            return true;
        }
        undo = true;
    }

    if checkclearop(&mut cap.oap) {
        return true;
    }
    let mut word_opt: Option<(crate::option_vars::RcSlice, usize)> = None;
    if edit_state().visual_global.active.get() {
        let Some((vis_cstr, vis_len)) = get_visual_text(Some(cap)) else {
            return false;
        };
        word_opt = Some((vis_cstr.to_bytes_with_nul_slice(), vis_len));
    }
    if word_opt.is_none() {
        let pos = curwin().w_cursor.get();

        let len = {
            let _emsg_off = msg_state().suppress_emsg();
            spell_move_to(&curwin(), FORWARD, SMT_ALL, true, None)
        };
        if len != 0 && curwin().w_cursor.get().col <= pos.col {
            word_opt = Some((
                ml_get_pos(&curwin().w_cursor.get()).to_bytes_with_nul_slice(),
                len,
            ));
        }
        curwin().w_cursor.set(pos);
    }

    let ident;
    let (word_buf, len): (&[u8], usize) = if let Some((ref wl, l)) = word_opt {
        (wl.as_slice(), l)
    } else {
        ident = find_ident_under_cursor(FIND_IDENT, None);
        if ident.is_empty() {
            return false;
        }
        (ident.as_slice(), ident.len())
    };
    assert!(len <= i32::MAX as usize);
    spell_add_word(
        &word_buf[..len.min(word_buf.len())],
        if nchar == b'w' as i32 || nchar == b'W' as i32 {
            SPELL_ADD_BAD
        } else {
            SPELL_ADD_GOOD
        },
        if nchar == b'G' as i32 || nchar == b'W' as i32 {
            0
        } else {
            cap.count1
        },
        undo,
    );

    true
}

fn nv_zet(cap: &mut Cmdarg) {
    let mut col: Colnr = 0;
    let mut nchar = cap.nchar;
    let mut foldlevel: OptInt = -1;
    let mut foldenable: i32 = K_NONE;

    let siso = get_sidescrolloff_value(&curwin());

    if ascii_isdigit(nchar) && !nv_z_get_count(cap, &mut nchar) {
        return;
    }

    if cap.nchar != b'f' as i32
        && cap.nchar != b'F' as i32
        && !(edit_state().visual_global.active.get()
            && crate::strings::vim_haschr(c"dcCoO", cap.nchar))
        && cap.nchar != b'j' as i32
        && cap.nchar != b'k' as i32
        && checkclearop(&mut cap.oap)
    {
        return;
    }

    if crate::strings::vim_haschr(c"+\r\nt.z^-b", nchar)
        && cap.count0 != 0
        && cap.count0 != curwin().w_cursor.get().lnum
    {
        setpcmark();
        if cap.count0 > curbuf().b_ml.ml_line_count.get() {
            curwin()
                .w_cursor
                .set_lnum(curbuf().b_ml.ml_line_count.get());
        } else {
            curwin().w_cursor.set_lnum(cap.count0);
        }
        check_cursor_col(&curwin());
    }

    match nchar {
        c if c == b'+' as i32 || c == NL || c == CAR || c == K_KENTER || c == b't' as i32 => {
            if nchar == b'+' as i32 && cap.count0 == 0 {
                validate_botline_win(&curwin());
                curwin().w_cursor.set_lnum(
                    curwin()
                        .w_botline
                        .get()
                        .min(curbuf().b_ml.ml_line_count.get()),
                );
            }
            if nchar != b't' as i32 {
                beginline(BL_WHITE | BL_FIX);
            }
            scroll_cursor_top(&curwin(), 0, 1);
            redraw_later(Some(&crate::globals::curwin()), UPD_VALID);
            set_fraction(&curwin());
        }
        c if c == b'.' as i32 || c == b'z' as i32 => {
            if nchar == b'.' as i32 {
                beginline(BL_WHITE | BL_FIX);
            }
            scroll_cursor_halfway(&curwin(), true, false);
            redraw_later(Some(&crate::globals::curwin()), UPD_VALID);
            set_fraction(&curwin());
        }
        c if c == b'^' as i32 || c == b'-' as i32 || c == b'b' as i32 => {
            if nchar == b'^' as i32 {
                if cap.count0 != 0 {
                    scroll_cursor_bot(&curwin(), 0, true);
                    curwin().w_cursor.set_lnum(curwin().w_topline.get());
                } else if curwin().w_topline.get() == 1 {
                    curwin().w_cursor.set_lnum(1);
                } else {
                    curwin().w_cursor.set_lnum(curwin().w_topline.get() - 1);
                }
            }
            if nchar != b'b' as i32 {
                beginline(BL_WHITE | BL_FIX);
            }
            scroll_cursor_bot(&curwin(), 0, true);
            redraw_later(Some(&crate::globals::curwin()), UPD_VALID);
            set_fraction(&curwin());
        }
        c if c == b'H' as i32 || c == b'h' as i32 || c == K_LEFT => {
            if nchar == b'H' as i32 {
                cap.count1 *= curwin().w_view_width.get() / 2;
            }
            if !curwin().w_onebuf_opt.wo_wrap.get() {
                set_leftcol(if cap.count1 > curwin().w_leftcol.get() {
                    0
                } else {
                    curwin().w_leftcol.get() - cap.count1
                });
            }
        }
        c if c == b'L' as i32 || c == b'l' as i32 || c == K_RIGHT => {
            if nchar == b'L' as i32 {
                cap.count1 *= curwin().w_view_width.get() / 2;
            }
            if !curwin().w_onebuf_opt.wo_wrap.get() {
                set_leftcol(curwin().w_leftcol.get() + cap.count1);
            }
        }
        c if c == b's' as i32 => {
            if !curwin().w_onebuf_opt.wo_wrap.get() {
                let cursor_lnum = curwin().w_cursor.get().lnum;
                if has_folding(&curwin(), cursor_lnum, None, None) {
                    col = 0;
                } else {
                    let mut cursor = curwin().w_cursor.get();
                    getvcol(&curwin(), &mut cursor, Some(&mut col), None, None, 0);
                    curwin().w_cursor.set(cursor);
                }
                if i64::from(col) > siso {
                    col -= siso as Colnr;
                } else {
                    col = 0;
                }
                if curwin().w_leftcol.get() != col {
                    curwin().w_leftcol.set(col);
                    redraw_later(Some(&crate::globals::curwin()), UPD_NOT_VALID);
                }
            }
        }
        c if c == b'e' as i32 => {
            if !curwin().w_onebuf_opt.wo_wrap.get() {
                let cursor_lnum = curwin().w_cursor.get().lnum;
                if has_folding(&curwin(), cursor_lnum, None, None) {
                    col = 0;
                } else {
                    let mut cursor = curwin().w_cursor.get();
                    getvcol(&curwin(), &mut cursor, None, None, Some(&mut col), 0);
                    curwin().w_cursor.set(cursor);
                }
                let n = i64::from(curwin().w_view_width.get() - win_col_off(&curwin()));
                if i64::from(col) + siso < n {
                    col = 0;
                } else if siso - n < i64::from(i32::MAX - col) {
                    col = (i64::from(col) + siso - n + 1) as Colnr;
                } else {
                    col = i32::MAX;
                }
                if curwin().w_leftcol.get() != col {
                    curwin().w_leftcol.set(col);
                    redraw_later(Some(&crate::globals::curwin()), UPD_NOT_VALID);
                }
            }
        }
        c if c == b'P' as i32 || c == b'p' as i32 => {
            nv_put(cap);
        }
        c if c == b'y' as i32 => {
            nv_operator(cap);
        }
        c if c == b'q' as i32 => {
            if input_state().reg_recording.get() != 0 || input_state().reg_executing.get() != 0 {
                clearopbeep(&mut cap.oap);
            } else {
                mc_zq_start(cap);
                nv_operator(cap);
            }
        }
        c if c == b'F' as i32 || c == b'f' as i32 => {
            if fold_manual_allowed(true) {
                cap.nchar = b'f' as i32;
                nv_operator(cap);
                foldenable = 1;
            } else {
                clearopbeep(&mut cap.oap);
            }
        }
        c if c == b'd' as i32 || c == b'D' as i32 => {
            if fold_manual_allowed(false) {
                if edit_state().visual_global.active.get() {
                    nv_operator(cap);
                } else {
                    delete_fold(
                        &curwin(),
                        curwin().w_cursor.get().lnum,
                        curwin().w_cursor.get().lnum,
                        i32::from(nchar == b'D' as i32),
                        false,
                    );
                }
            }
        }
        c if c == b'E' as i32 => {
            if foldmethod_is_manual(&curwin()) {
                clear_folding(&curwin());
                changed_window_setting(&curwin());
            } else if foldmethod_is_marker(&curwin()) {
                delete_fold(&curwin(), 1, curbuf().b_ml.ml_line_count.get(), 1, false);
            } else {
                emsg(tr(c"E352: Cannot erase folds with current 'foldmethod'"));
            }
        }
        c if c == b'n' as i32 => {
            foldenable = 0;
        }
        c if c == b'N' as i32 => {
            foldenable = 1;
        }
        c if c == b'i' as i32 => {
            foldenable = i32::from(!curwin().w_onebuf_opt.wo_fen.get());
        }
        c if c == b'a' as i32 => {
            let cursor_lnum = curwin().w_cursor.get().lnum;
            if has_folding(&curwin(), cursor_lnum, None, None) {
                open_fold(curwin().w_cursor.get(), cap.count1);
            } else {
                close_fold(curwin().w_cursor.get(), cap.count1);
                foldenable = 1;
            }
        }
        c if c == b'A' as i32 => {
            let cursor_lnum = curwin().w_cursor.get().lnum;
            if has_folding(&curwin(), cursor_lnum, None, None) {
                open_fold_recurse(curwin().w_cursor.get());
            } else {
                close_fold_recurse(curwin().w_cursor.get());
                foldenable = 1;
            }
        }
        c if c == b'o' as i32 => {
            if edit_state().visual_global.active.get() {
                nv_operator(cap);
            } else {
                open_fold(curwin().w_cursor.get(), cap.count1);
            }
        }
        c if c == b'O' as i32 => {
            if edit_state().visual_global.active.get() {
                nv_operator(cap);
            } else {
                open_fold_recurse(curwin().w_cursor.get());
            }
        }
        c if c == b'c' as i32 => {
            if edit_state().visual_global.active.get() {
                nv_operator(cap);
            } else {
                close_fold(curwin().w_cursor.get(), cap.count1);
            }
            foldenable = 1;
        }
        c if c == b'C' as i32 => {
            if edit_state().visual_global.active.get() {
                nv_operator(cap);
            } else {
                close_fold_recurse(curwin().w_cursor.get());
            }
            foldenable = 1;
        }
        c if c == b'v' as i32 => {
            fold_open_cursor();
        }
        c if c == b'x' as i32 || c == b'X' as i32 => {
            foldenable = 1;
            curwin().w_foldinvalid.set(true);
            foldlevel = curwin().w_onebuf_opt.wo_fdl.get();
        }
        c if c == b'm' as i32 => {
            foldlevel = (curwin().w_onebuf_opt.wo_fdl.get() - i64::from(cap.count1)).max(0);
            foldenable = 1;
        }
        c if c == b'M' as i32 => {
            foldlevel = 0;
            foldenable = 1;
        }
        c if c == b'r' as i32 => {
            let depth = i64::from(get_deepest_nesting(&curwin()));
            let level = (curwin().w_onebuf_opt.wo_fdl.get() + i64::from(cap.count1)).min(depth);
            if level != curwin().w_onebuf_opt.wo_fdl.get() {
                foldlevel = level;
            }
        }
        c if c == b'R' as i32 => {
            foldlevel = i64::from(get_deepest_nesting(&curwin()));
        }
        c if c == b'j' as i32 || c == b'k' as i32 => {
            if !fold_move_to(
                true,
                if nchar == b'j' as i32 {
                    FORWARD
                } else {
                    BACKWARD
                },
                cap.count1,
            ) {
                clearopbeep(&mut cap.oap);
            }
        }
        c if c == b'u' as i32
            || c == b'g' as i32
            || c == b'w' as i32
            || c == b'G' as i32
            || c == b'W' as i32 =>
        {
            if !nv_zg_zw(cap, nchar) {
                return;
            }
        }
        c if c == b'=' as i32 => {
            if !checkclearop(&mut cap.oap) {
                spell_suggest(cap.count0);
            }
        }
        _ => {
            clearopbeep(&mut cap.oap);
        }
    }

    let win_handle = curwin().handle;
    let buf_handle = curbuf().b_fnum.get();
    if foldenable != K_NONE && (foldenable != 0) != curwin().w_onebuf_opt.wo_fen.get() {
        set_option_value(
            K_OPT_FOLDENABLE,
            boolean_obj(foldenable != 0),
            OPT_LOCAL,
            true,
            None,
        );
        if curwin().handle != win_handle || curbuf().b_fnum.get() != buf_handle {
            clearop(&mut cap.oap);
            return;
        }
    }
    if nchar == b'F' as i32 && cap.oap.op_type == OP_FOLD {
        nv_operator(cap);
        edit_state().finish_op.set(true);
    }
    if foldlevel >= 0 {
        set_option_value(
            K_OPT_FOLDLEVEL,
            integer_obj(foldlevel),
            OPT_LOCAL,
            true,
            None,
        );
    }
    if nchar == b'x' as i32 && curwin().handle == win_handle && curbuf().b_fnum.get() == buf_handle
    {
        fold_open_cursor();
    }
}

fn nv_q_fn(cap: &mut Cmdarg) {
    if input_state().reg_recording.get() != 0
        || input_state().reg_executing.get() != 0
        || (!edit_state().visual_global.active.get() && cap.count0 > 2)
    {
        vim_beep(0);
    } else if !checkclearop(&mut cap.oap) {
        if edit_state().visual_global.active.get() {
            do_cmdline_cmd(b"normal! zqj");
            mc_follow_set(K_TRUE);
        } else {
            mc_toggle(
                &curbuf(),
                curwin().w_cursor.get(),
                true,
                if cap.count0 == 0 {
                    K_NONE
                } else if cap.count0 == 1 {
                    K_TRUE
                } else {
                    K_FALSE
                },
            );
        }
    }
}

fn nv_colon(cap: &mut Cmdarg) {
    let is_cmdkey = cap.cmdchar == K_COMMAND;
    let is_lua = cap.cmdchar == K_LUA;

    if edit_state().visual_global.active.get() && !is_cmdkey && !is_lua {
        nv_operator(cap);
        return;
    }

    if cap.oap.op_type != OP_NOP {
        cap.oap.motion_type = MT_CHAR_WISE;
        cap.oap.inclusive = false;
    } else if cap.count0 != 0 && !is_cmdkey && !is_lua {
        stuffchar_readbuff(b'.' as i32);
        if cap.count0 > 1 {
            stuff_readbuff(c",.+");
            stuffnum_readbuff(cap.count0 - 1);
        }
    }

    if input_state().key_typed.get() {
        msg_ext_set_trigger(c"typed_cmd");
        compute_cmdrow();
    }

    let cmd_result = if is_lua {
        map_execute_lua(true, false)
    } else {
        do_cmdline(
            None,
            if is_cmdkey {
                crate::cmdexpand::LineGetter::CmdKeyCmd
            } else {
                crate::cmdexpand::LineGetter::ExLine
            },
            if cap.oap.op_type != OP_NOP {
                DOCMD_KEEPLINE
            } else {
                0
            },
        )
    };
    msg_ext_set_trigger(c"");

    if !cmd_result {
        clearop(&mut cap.oap);
    } else if cap.oap.op_type != OP_NOP
        && (cap.oap.start.lnum > curbuf().b_ml.ml_line_count.get()
            || cap.oap.start.col > ml_get_len(cap.oap.start.lnum)
            || msg_state().did_emsg.get() != 0)
    {
        clearopbeep(&mut cap.oap);
    }
}

fn nv_ctrlg(cap: &mut Cmdarg) {
    if edit_state().visual_global.active.get() {
        let sel = !edit_state().visual_global.select.get();
        edit_state().visual_global.select.set(sel);
        may_trigger_modechanged();
        showmode();
    } else if !checkclearop(&mut cap.oap) {
        fileinfo(cap.count0, 0, true);
    }
}

fn nv_ctrlh(cap: &mut Cmdarg) {
    if edit_state().visual_global.active.get() && edit_state().visual_global.select.get() {
        cap.cmdchar = b'x' as i32;
        v_visop(cap);
    } else {
        nv_left(cap);
    }
}

fn nv_clear(cap: &mut Cmdarg) {
    if checkclearop(&mut cap.oap) {
        return;
    }

    syn_stack_free_all(&curwin().w_s_ptr());
    for wp in for_all_windows_ptr() {
        wp.w_s_ptr().b_syn_slow.set(false);
    }
    redraw_later(Some(&crate::globals::curwin()), UPD_CLEAR);
}

fn nv_ctrlo(cap: &mut Cmdarg) {
    if edit_state().visual_global.active.get() && edit_state().visual_global.select.get() {
        edit_state().visual_global.select.set(false);
        may_trigger_modechanged();
        showmode();
        edit_state().visual_global.restart_select.set(2);
    } else {
        cap.count1 = -cap.count1;
        nv_pcmark(cap);
    }
}

fn nv_hat(cap: &mut Cmdarg) {
    if !checkclearopq(&mut cap.oap) {
        buflist_getfile(cap.count0, 0, GETF_SETMARK | GETF_ALT, 0);
    }
}

fn nv_zet_fn(cap: &mut Cmdarg) {
    if checkclearopq(&mut cap.oap) {
        return;
    }

    match cap.nchar {
        c if c == b'Z' as i32 => {
            do_cmdline_cmd(b"x");
        }
        c if c == b'Q' as i32 => {
            do_cmdline_cmd(b"q!");
        }
        c if c == b'R' as i32 => {
            if cap.count0 >= 1 && cap.count0 <= 8 {
                do_cmdline_cmd(b"restart!");
            } else if cap.count0 == 9 {
                do_cmdline_cmd(b"restart! +qall!");
            } else {
                do_cmdline_cmd(b"restart");
            }
        }
        _ => {
            clearopbeep(&mut cap.oap);
        }
    }
}

pub fn do_nv_ident(c1: i32, c2: i32) {
    let mut ca = Cmdarg::new();
    ca.cmdchar = c1;
    ca.nchar = c2;
    nv_ident(&mut ca);
}

fn nv_k_getcmd(
    cap: &mut Cmdarg,
    kp: &CStr,
    kp_help: bool,
    kp_ex: bool,
    ident_slice: &mut &[u8],
    buf_slice: &mut [u8],
    buflen: &mut usize,
) -> bool {
    let kp_bytes = kp.to_bytes();
    if kp_help {
        buf_slice[..7].copy_from_slice(b"help! \0");
        *buflen = 6;
        return true;
    }

    if kp_ex {
        *buflen = format_to_buf!(&mut *buf_slice, c"%s ", kp) as usize;
        if cap.count0 != 0 {
            *buflen +=
                format_to_buf!(&mut buf_slice[*buflen..], c"%lld ", cap.count0 as i64) as usize;
        }
        return true;
    }

    while ident_slice.first() == Some(&b'-') {
        *ident_slice = &ident_slice[1..];
    }
    if ident_slice.is_empty() {
        emsg(tr(E_NOIDENT));
        return false;
    }

    let isman = kp_bytes == b"man";
    let isman_s = kp_bytes == b"man -s";
    if cap.count0 != 0 && !(isman || isman_s) {
        *buflen = format_to_buf!(&mut *buf_slice, c".,.+%lld", (cap.count0 - 1) as i64) as usize;
    }

    do_cmdline_cmd(b"tabnew");
    *buflen += format_to_buf!(&mut buf_slice[*buflen..], c"terminal ") as usize;
    if cap.count0 == 0 && isman_s {
        *buflen += format_to_buf!(&mut buf_slice[*buflen..], c"man ") as usize;
    } else {
        *buflen += format_to_buf!(&mut buf_slice[*buflen..], c"%s ", kp) as usize;
    }
    if cap.count0 != 0 && (isman || isman_s) {
        *buflen += format_to_buf!(&mut buf_slice[*buflen..], c"%lld ", cap.count0 as i64) as usize;
    }

    true
}

fn nv_ident(cap: &mut Cmdarg) {
    let mut ident_slice: &[u8] = &[];
    let mut has_ident = false;
    let mut cmdchar: i32;
    let g_cmd: bool;
    let mut tag_cmd = false;

    if cap.cmdchar == b'g' as i32 {
        cmdchar = cap.nchar;
        g_cmd = true;
    } else {
        cmdchar = cap.cmdchar;
        g_cmd = false;
    }

    if cmdchar == POUND {
        cmdchar = b'#' as i32;
    }

    let vis_cstr;
    let ident;
    let mut visual_sel = false;
    if cmdchar == b']' as i32 || cmdchar == CTRL_RSB_CONST || cmdchar == b'K' as i32 {
        if edit_state().visual_global.active.get() {
            let Some((vc, vis_len)) = get_visual_text(Some(cap)) else {
                return;
            };
            vis_cstr = vc;
            ident_slice = &vis_cstr.to_bytes()[..vis_len.min(vis_cstr.to_bytes().len())];
            has_ident = true;
        }
        visual_sel = has_ident;
        if checkclearopq(&mut cap.oap) {
            return;
        }
    }

    let mut ident_offset: i32 = 0;
    if !has_ident {
        ident = find_ident_under_cursor(
            if cmdchar == b'*' as i32 || cmdchar == b'#' as i32 {
                FIND_IDENT | FIND_STRING
            } else {
                FIND_IDENT
            },
            Some(&mut ident_offset),
        );
        if ident.is_empty() {
            clearop(&mut cap.oap);
            return;
        }
        ident_slice = &ident;
    }

    let kp_owned = if curbuf().b_p_kp.is_empty() {
        opt_vars().p_kp.to_owned()
    } else {
        curbuf().b_p_kp.to_owned()
    };
    let kp_cstr = kp_owned.as_c_str();
    let kp_bytes = kp_cstr.to_bytes();
    let kp_helpbang = kp_bytes == b":help!";
    let kp_help = kp_helpbang || kp_bytes.is_empty() || kp_bytes == b":he" || kp_bytes == b":help";
    if kp_help && !kp_helpbang && crate::charset::skipwhite_slice(ident_slice).is_empty() {
        emsg(tr(E_NOIDENT));
        return;
    }
    let kp_ex = kp_bytes.first() == Some(&b':');
    let bufsize = ident_slice.len() * 2 + 30 + kp_bytes.len();
    let mut buf_vec = vec![0u8; bufsize];
    let mut buflen: usize = 0;

    match cmdchar {
        c if c == b'*' as i32 || c == b'#' as i32 => {
            setpcmark();
            curwin().w_cursor.set_col(ident_offset);

            if !g_cmd && vim_iswordp(ident_slice) {
                buf_vec[..3].copy_from_slice(b"\\<\0");
                buflen = 2;
            }
            search_state().search_global.no_smartcase.set(true);
        }
        c if c == b'K' as i32 => {
            if !nv_k_getcmd(
                cap,
                kp_cstr,
                kp_help,
                kp_ex,
                &mut ident_slice,
                &mut buf_vec,
                &mut buflen,
            ) {
                return;
            }
        }
        c if c == b']' as i32 => {
            tag_cmd = true;
            buf_vec[..9].copy_from_slice(b"tselect \0");
            buflen = 8;
        }
        _ => {
            tag_cmd = true;
            if curbuf().b_help.get() {
                buf_vec[..7].copy_from_slice(b"help! \0");
                buflen = 6;
            } else if g_cmd {
                buf_vec[..7].copy_from_slice(b"tjump \0");
                buflen = 6;
            } else if cap.count0 == 0 {
                buf_vec[..5].copy_from_slice(b"tag \0");
                buflen = 4;
            } else {
                buflen = format_to_buf!(&mut buf_vec, c":%lldtag ", cap.count0 as i64) as usize;
            }
        }
    }

    let mut ptr_rem = ident_slice;
    let mut n: usize = ident_slice.len();
    if cmdchar == b'K' as i32 && kp_helpbang && !visual_sel {
        buf_vec[..6].copy_from_slice(b"help!\0");
        buflen = 5;
    } else if cmdchar == b'K' as i32 && !kp_help {
        let ptr_cstr = std::ffi::CString::new(ident_slice).unwrap_or_default();
        let p = if kp_ex {
            vim_strsave_fnameescape(ptr_cstr.as_bytes(), VSE_NONE)
        } else {
            vim_strsave_shellescape(ptr_cstr.as_bytes(), true, true)
        };
        let p_bytes = p.to_bytes_with_nul();
        let plen = p_bytes.len() - 1;
        buf_vec.resize(buflen + plen + 1, 0);
        buf_vec[buflen..buflen + p_bytes.len()].copy_from_slice(p_bytes);
        buflen += plen;
    } else {
        let aux_cstr = if cmdchar == b'*' as i32 {
            if opt_vars().p_magic.get() {
                c"/.*~[^$\\"
            } else {
                c"/^$\\"
            }
        } else if cmdchar == b'#' as i32 {
            if opt_vars().p_magic.get() {
                c"/?.*~[^$\\"
            } else {
                c"/?^$\\"
            }
        } else if tag_cmd {
            if curbuf().b_p_ft.as_bytes() == b"help" {
                c""
            } else {
                c"\\|\"\n["
            }
        } else {
            c"\\|\"\n*?["
        };

        let mut p_idx = buflen;
        while n > 0 {
            n -= 1;
            let first = ptr_rem.first().copied().unwrap_or(0);
            if crate::strings::vim_haschr(aux_cstr, i32::from(first)) {
                buf_vec[p_idx] = b'\\';
                p_idx += 1;
            }
            let len = (utfc_ptr2len(ptr_rem) - 1) as usize;
            let mut i = 0;
            while i < len && n > 0 {
                buf_vec[p_idx] = ptr_rem.first().copied().unwrap_or(0);
                p_idx += 1;
                ptr_rem = &ptr_rem[1.min(ptr_rem.len())..];
                i += 1;
                n -= 1;
            }
            buf_vec[p_idx] = ptr_rem.first().copied().unwrap_or(0);
            p_idx += 1;
            ptr_rem = &ptr_rem[1.min(ptr_rem.len())..];
        }
        buf_vec[p_idx] = 0;
        buflen = p_idx;
    }

    if cmdchar == b'*' as i32 || cmdchar == b'#' as i32 {
        let last_char_slice = if !ident_slice.is_empty() {
            let off = crate::mbyte::utf_head_off_slice(ident_slice, ident_slice.len() - 1) as usize;
            &ident_slice[ident_slice.len() - 1 - off..]
        } else {
            &[][..]
        };
        if !g_cmd && vim_iswordp(last_char_slice) {
            buf_vec[buflen..buflen + 3].copy_from_slice(b"\\>\0");
            buflen += 2;
        }

        init_history();
        add_to_history(HIST_SEARCH, &buf_vec[..buflen], true, NUL as i32);

        normal_search(
            cap,
            if cmdchar == b'*' as i32 {
                b'/' as i32
            } else {
                b'?' as i32
            },
            Some(&buf_vec[..buflen]),
            0,
            None,
        );
    } else {
        search_state().g_tag_at_cursor.set(true);
        do_cmdline_cmd(&buf_vec);
        search_state().g_tag_at_cursor.set(false);

        if cmdchar == b'K' as i32 && !kp_ex && !kp_help {
            edit_state().restart_edit.set(b'i' as i32);
            add_map(c"<esc>", c"<Cmd>bdelete!<CR>", MODE_TERMINAL, true);
        }
    }
}

pub fn get_visual_text(cap: Option<&mut Cmdarg>) -> Option<(crate::option_vars::RcCStr, usize)> {
    if edit_state().visual_global.mode.get() != b'V' as i32 {
        unadjust_for_sel();
    }
    if edit_state().visual_global.start.get().lnum != curwin().w_cursor.get().lnum {
        if let Some(cap) = cap {
            clearopbeep(&mut cap.oap);
        }
        return None;
    }
    let (p, len) = if edit_state().visual_global.mode.get() == b'V' as i32 {
        (get_cursor_line_ptr(), get_cursor_line_len() as usize)
    } else {
        let (p, mut len) = if lt(
            curwin().w_cursor.get(),
            edit_state().visual_global.start.get(),
        ) {
            (
                ml_get_pos(&curwin().w_cursor.get()),
                (edit_state().visual_global.start.get().col - curwin().w_cursor.get().col + 1)
                    as usize,
            )
        } else {
            (
                ml_get_pos(&edit_state().visual_global.start.get()),
                (curwin().w_cursor.get().col - edit_state().visual_global.start.get().col + 1)
                    as usize,
            )
        };
        if p.is_empty() {
            len = 0;
        }
        if len > 0 {
            let p_bytes = p.to_bytes();
            let tail = p_bytes.get(len - 1..).unwrap_or(&[]);
            len = len.wrapping_add_signed(crate::mbyte::utfc_slice2len(tail) as isize - 1);
        }
        (p, len)
    };
    reset_visual_and_resel();
    Some((p, len))
}

fn nv_tagpop(cap: &mut Cmdarg) {
    if !checkclearopq(&mut cap.oap) {
        do_tag(None, c"", DT_POP, cap.count1, false, true);
    }
}

fn nv_scroll(cap: &mut Cmdarg) {
    let mut n: i32;
    let mut lnum: Linenr = 0;

    cap.oap.motion_type = MT_LINE_WISE;
    setpcmark();

    if cap.cmdchar == b'L' as i32 {
        validate_botline_win(&curwin());
        curwin().w_cursor.set_lnum(curwin().w_botline.get() - 1);
        if cap.count1 > curwin().w_cursor.get().lnum {
            curwin().w_cursor.set_lnum(1);
        } else if win_lines_concealed(&curwin()) {
            n = cap.count1 - 1;
            while n > 0 && curwin().w_cursor.get().lnum > curwin().w_topline.get() {
                let mut cur_lnum = curwin().w_cursor.get().lnum;
                has_folding(&curwin(), cur_lnum, Some(&mut cur_lnum), None);
                curwin().w_cursor.set_lnum(cur_lnum);
                n += i32::from(decor_conceal_line(
                    &curwin(),
                    curwin().w_cursor.get().lnum,
                    true,
                ));
                if curwin().w_cursor.get().lnum > curwin().w_topline.get() {
                    curwin().w_cursor.sub_lnum(1);
                }
                n -= 1;
            }
        } else {
            curwin().w_cursor.sub_lnum(cap.count1 - 1);
        }
    } else {
        if cap.cmdchar == b'M' as i32 {
            let mut used = -(win_get_fill(&crate::globals::curwin(), curwin().w_topline.get())
                - curwin().w_topfill.get());
            validate_botline_win(&curwin());
            let half = (curwin().w_view_height.get() - curwin().w_empty_rows.get() + 1) / 2;
            n = 0;
            while curwin().w_topline.get() + n < curbuf().b_ml.ml_line_count.get() {
                if n > 0
                    && used
                        + win_get_fill(&crate::globals::curwin(), curwin().w_topline.get() + n) / 2
                        >= half
                {
                    n -= 1;
                    break;
                }
                used += plines_win(&curwin(), curwin().w_topline.get() + n, true);
                if used >= half {
                    break;
                }
                let tl_n = curwin().w_topline.get() + n;
                if has_folding(&curwin(), tl_n, None, Some(&mut lnum)) {
                    n = lnum - curwin().w_topline.get();
                }
                n += 1;
            }
            if n > 0 && used > curwin().w_view_height.get() {
                n -= 1;
            }
        } else {
            n = cap.count1 - 1;
            if win_lines_concealed(&curwin()) {
                lnum = curwin().w_topline.get();
                while (decor_conceal_line(&curwin(), lnum - 1, true) || {
                    let prev = n;
                    n -= 1;
                    prev > 0
                }) && lnum < curwin().w_botline.get() - 1
                {
                    has_folding(&curwin(), lnum, None, Some(&mut lnum));
                    lnum += 1;
                }
                n = lnum - curwin().w_topline.get();
            }
        }
        curwin()
            .w_cursor
            .set_lnum((curwin().w_topline.get() + n).min(curbuf().b_ml.ml_line_count.get()));
    }

    if cap.oap.op_type == OP_NOP {
        cursor_correct(&curwin());
    }
    beginline(BL_SOL | BL_FIX);
}

fn nv_right(cap: &mut Cmdarg) {
    if (input_state().mod_mask.get() & (i32::from(MOD_MASK_SHIFT) | MOD_MASK_CTRL)) != 0 {
        if (input_state().mod_mask.get() & MOD_MASK_CTRL) != 0 {
            cap.arg = 1;
        }
        nv_wordcmd(cap);
        return;
    }

    cap.oap.motion_type = MT_CHAR_WISE;
    cap.oap.inclusive = false;
    let mut past_line =
        edit_state().visual_global.active.get() && opt_vars().p_sel.first_byte() != b'o';

    if virtual_active(&curwin()) {
        past_line = false;
    }

    let mut n = cap.count1;
    while n > 0 {
        if (!past_line && !oneright())
            || (past_line && crate::cursor::get_cursor_pos_slice().is_empty())
        {
            if ((cap.cmdchar == b' ' as i32
                && crate::strings::vim_haschr(&opt_vars().p_ww.as_cstr(), b's' as i32))
                || (cap.cmdchar == b'l' as i32
                    && crate::strings::vim_haschr(&opt_vars().p_ww.as_cstr(), b'l' as i32))
                || (cap.cmdchar == K_RIGHT
                    && crate::strings::vim_haschr(&opt_vars().p_ww.as_cstr(), b'>' as i32)))
                && curwin().w_cursor.get().lnum < curbuf().b_ml.ml_line_count.get()
            {
                if cap.oap.op_type != OP_NOP
                    && !cap.oap.inclusive
                    && !lineempty(curwin().w_cursor.get().lnum)
                {
                    cap.oap.inclusive = true;
                } else {
                    curwin().w_cursor.add_lnum(1);
                    curwin().w_cursor.set_col(0);
                    curwin().w_cursor.set_coladd(0);
                    curwin().w_set_curswant.set(true);
                    cap.oap.inclusive = false;
                }
                n -= 1;
                continue;
            }
            if cap.oap.op_type == OP_NOP {
                if n == cap.count1 {
                    beep_flush();
                }
            } else if !lineempty(curwin().w_cursor.get().lnum) {
                cap.oap.inclusive = true;
            }
            break;
        } else if past_line {
            curwin().w_set_curswant.set(true);
            if virtual_active(&curwin()) {
                oneright();
            } else {
                curwin().w_cursor.add_col(crate::mbyte::utfc_slice2len(
                    &crate::cursor::get_cursor_pos_slice(),
                ) as Colnr);
            }
        }
        n -= 1;
    }
    if n != cap.count1
        && (opt_vars().fdo_flags.get() & K_OPT_FDO_FLAG_HOR) != 0
        && input_state().key_typed.get()
        && cap.oap.op_type == OP_NOP
    {
        fold_open_cursor();
    }
}

fn nv_left(cap: &mut Cmdarg) {
    if (input_state().mod_mask.get() & (i32::from(MOD_MASK_SHIFT) | MOD_MASK_CTRL)) != 0 {
        if (input_state().mod_mask.get() & MOD_MASK_CTRL) != 0 {
            cap.arg = 1;
        }
        nv_bck_word(cap);
        return;
    }

    cap.oap.motion_type = MT_CHAR_WISE;
    cap.oap.inclusive = false;
    let mut n = cap.count1;
    while n > 0 {
        if !oneleft() {
            if (((cap.cmdchar == K_BS || cap.cmdchar == CTRL_H_CONST)
                && crate::strings::vim_haschr(&opt_vars().p_ww.as_cstr(), b'b' as i32))
                || (cap.cmdchar == b'h' as i32
                    && crate::strings::vim_haschr(&opt_vars().p_ww.as_cstr(), b'h' as i32))
                || (cap.cmdchar == K_LEFT
                    && crate::strings::vim_haschr(&opt_vars().p_ww.as_cstr(), b'<' as i32)))
                && curwin().w_cursor.get().lnum > 1
            {
                curwin().w_cursor.sub_lnum(1);
                coladvance(&curwin(), MAXCOL);
                curwin().w_set_curswant.set(true);

                if (cap.oap.op_type == OP_DELETE || cap.oap.op_type == OP_CHANGE)
                    && !lineempty(curwin().w_cursor.get().lnum)
                {
                    let cp = crate::cursor::get_cursor_pos_slice();
                    if !cp.is_empty() {
                        curwin()
                            .w_cursor
                            .add_col(crate::mbyte::utfc_slice2len(&cp) as Colnr);
                    }
                    cap.retval |= CA_NO_ADJ_OP_END;
                }
                n -= 1;
                continue;
            } else if cap.oap.op_type == OP_NOP && n == cap.count1 {
                beep_flush();
            }
            break;
        }
        n -= 1;
    }
    if n != cap.count1
        && (opt_vars().fdo_flags.get() & K_OPT_FDO_FLAG_HOR) != 0
        && input_state().key_typed.get()
        && cap.oap.op_type == OP_NOP
    {
        fold_open_cursor();
    }
}

fn nv_up(cap: &mut Cmdarg) {
    if (input_state().mod_mask.get() & i32::from(MOD_MASK_SHIFT)) != 0 {
        cap.arg = BACKWARD;
        nv_page(cap);
        return;
    }

    cap.oap.motion_type = MT_LINE_WISE;
    if !cursor_up(cap.count1, cap.oap.op_type == OP_NOP) {
        clearopbeep(&mut cap.oap);
    } else if cap.arg != 0 {
        beginline(BL_WHITE | BL_FIX);
    }
}

fn nv_down(cap: &mut Cmdarg) {
    if (input_state().mod_mask.get() & i32::from(MOD_MASK_SHIFT)) != 0 {
        cap.arg = FORWARD;
        nv_page(cap);
    } else if bt_cmdwin(workspace_state().curbuf.get().opt()) && cap.cmdchar == CAR {
        cmdwin_do_action(c"confirm");
    } else if bt_quickfix(Some(&crate::globals::curbuf())) && cap.cmdchar == CAR {
        qf_view_result(false);
    } else if bt_prompt(Some(&crate::globals::curbuf()))
        && cap.cmdchar == CAR
        && curwin().w_cursor.get().lnum == curbuf().b_ml.ml_line_count.get()
    {
        prompt_invoke_callback();
        if edit_state().restart_edit.get() == 0 {
            edit_state().restart_edit.set(b'a' as i32);
        }
    } else {
        cap.oap.motion_type = MT_LINE_WISE;
        if !cursor_down(cap.count1, cap.oap.op_type == OP_NOP) {
            clearopbeep(&mut cap.oap);
        } else if cap.arg != 0 {
            beginline(BL_WHITE | BL_FIX);
        }
    }
}

fn nv_gotofile(cap: &mut Cmdarg) {
    let mut lnum: Linenr = -1;

    if check_text_or_curbuf_locked(Some(&mut cap.oap)) {
        return;
    }

    if !check_can_set_curbuf_disabled() {
        return;
    }

    if let Some(fname_cstr) = grab_file_name(cap.count1, &mut lnum) {
        if curbuf_is_changed_fn() && curbuf().b_nwindows.get() <= 1 && !buf_hide(&curbuf()) {
            autowrite(&curbuf(), false);
        }
        setpcmark();
        if do_ecmd(
            0,
            Some(fname_cstr.as_c_str()),
            None,
            None,
            ECMD_LAST,
            if buf_hide(&curbuf()) { ECMD_HIDE } else { 0 },
            Some(&curwin()),
        ) && cap.nchar == b'F' as i32
            && lnum >= 0
        {
            curwin().w_cursor.set_lnum(lnum);
            check_cursor_lnum(&curwin());
            beginline(BL_SOL | BL_FIX);
        }
    } else {
        clearop(&mut cap.oap);
    }
}

fn nv_end(cap: &mut Cmdarg) {
    if cap.arg != 0 || (input_state().mod_mask.get() & MOD_MASK_CTRL) != 0 {
        cap.arg = 1;
        nv_goto(cap);
        cap.count1 = 1;
    }
    nv_dollar(cap);
}

fn nv_dollar(cap: &mut Cmdarg) {
    cap.oap.motion_type = MT_CHAR_WISE;
    cap.oap.inclusive = true;
    if !virtual_active(&curwin()) || gchar_cursor() != NUL as i32 || cap.oap.op_type == OP_NOP {
        curwin().w_curswant.set(MAXCOL);
    }
    if !cursor_down(cap.count1 - 1, cap.oap.op_type == OP_NOP) {
        clearopbeep(&mut cap.oap);
    } else if (opt_vars().fdo_flags.get() & K_OPT_FDO_FLAG_HOR) != 0
        && input_state().key_typed.get()
        && cap.oap.op_type == OP_NOP
    {
        fold_open_cursor();
    }
}

fn nv_search(cap: &mut Cmdarg) {
    let save_cursor = curwin().w_cursor.get();

    if cap.cmdchar == b'?' as i32 && cap.oap.op_type == OP_ROT13 {
        cap.cmdchar = b'g' as i32;
        cap.nchar = b'?' as i32;
        nv_operator(cap);
        return;
    }

    cap.searchbuf = getcmdline(cap.cmdchar, cap.count1, 0, true);

    let Some(sbuf) = cap.searchbuf.clone() else {
        clearop(&mut cap.oap);
        return;
    };
    let cmdchar = cap.cmdchar;
    let arg = cap.arg;
    normal_search(
        cap,
        cmdchar,
        Some(sbuf.to_bytes()),
        if arg != 0 || !equalpos(save_cursor, curwin().w_cursor.get()) {
            0
        } else {
            SEARCH_MARK
        },
        None,
    );
}

fn nv_next(cap: &mut Cmdarg) {
    let old = curwin().w_cursor.get();
    let mut wrapped: i32 = 0;
    let i = normal_search(cap, 0, None, SEARCH_MARK | cap.arg, Some(&mut wrapped));

    if i == 1 && wrapped == 0 && equalpos(old, curwin().w_cursor.get()) {
        cap.count1 += 1;
        normal_search(cap, 0, None, SEARCH_MARK | cap.arg, None);
        cap.count1 -= 1;
    }

    if i > 0
        && opt_vars().p_hls.get()
        && !search_state().search_global.no_hlsearch.get()
        && win_hl_attr(&curwin(), HLF_LC as i32) != win_hl_attr(&curwin(), HLF_L as i32)
    {
        redraw_later(Some(&crate::globals::curwin()), UPD_SOME_VALID);
    }
}

fn normal_search(
    cap: &mut Cmdarg,
    dir: i32,
    pat_opt: Option<&[u8]>,
    opt: i32,
    wrapped: Option<&mut i32>,
) -> i32 {
    let pat_cstr = pat_opt
        .map(|b| std::ffi::CString::new(crate::memory::bytes_until_nul(b)).unwrap_or_default());
    let patlen = pat_opt.map_or(0, <[u8]>::len);
    {
        let mut sia = SearchitArg::new();
        let prev_cursor = curwin().w_cursor.get();

        cap.oap.motion_type = MT_CHAR_WISE;
        cap.oap.inclusive = false;
        cap.oap.use_reg_one = true;
        curwin().w_set_curswant.set(true);

        let i = do_search(
            Some(&mut cap.oap),
            dir,
            dir,
            pat_cstr.as_deref().map(CStr::to_bytes),
            patlen,
            cap.count1,
            opt | SEARCH_OPT | SEARCH_ECHO | SEARCH_MSG,
            opt_vars().p_magic.get(),
            Some(&mut sia),
        );
        if let Some(wrapped) = wrapped {
            *wrapped = sia.sa_wrapped;
        }
        if i == 0 {
            clearop(&mut cap.oap);
        } else {
            if i == 2 {
                cap.oap.motion_type = MT_LINE_WISE;
            }
            curwin().w_cursor.set_coladd(0);
            if cap.oap.op_type == OP_NOP
                && (opt_vars().fdo_flags.get() & K_OPT_FDO_FLAG_SEARCH) != 0
                && input_state().key_typed.get()
            {
                fold_open_cursor();
            }
        }
        if !equalpos(curwin().w_cursor.get(), prev_cursor)
            && opt_vars().p_hls.get()
            && !search_state().search_global.no_hlsearch.get()
            && win_hl_attr(&curwin(), HLF_LC as i32) != win_hl_attr(&curwin(), HLF_L as i32)
        {
            redraw_later(Some(&crate::globals::curwin()), UPD_SOME_VALID);
        }

        check_cursor(&curwin());
        i
    }
}

fn nv_csearch(cap: &mut Cmdarg) {
    let mut cursor_dec = false;

    if opt_vars().p_sel.first_byte() == b'e'
        && edit_state().visual_global.active.get()
        && edit_state().visual_global.mode.get() == b'v' as i32
        && edit_state().visual_global.select_exclu_adj.get()
    {
        unadjust_for_sel();
        cursor_dec = true;
    }

    let t_cmd = cap.cmdchar == b't' as i32 || cap.cmdchar == b'T' as i32;

    cap.oap.motion_type = MT_CHAR_WISE;
    if is_special(cap.nchar) || !searchc(cap, t_cmd) {
        clearopbeep(&mut cap.oap);
        if cursor_dec {
            adjust_for_sel(cap);
        }
        return;
    }

    curwin().w_set_curswant.set(true);
    if gchar_cursor() == TAB
        && virtual_active(&curwin())
        && cap.arg == FORWARD
        && (t_cmd || cap.oap.op_type != OP_NOP)
    {
        let mut scol: Colnr = 0;
        let mut ecol: Colnr = 0;
        let mut cursor = curwin().w_cursor.get();
        getvcol(
            &curwin(),
            &mut cursor,
            Some(&mut scol),
            None,
            Some(&mut ecol),
            0,
        );
        curwin().w_cursor.set(cursor);
        curwin().w_cursor.set_coladd(ecol - scol);
    } else {
        curwin().w_cursor.set_coladd(0);
    }
    adjust_for_sel(cap);
    if (opt_vars().fdo_flags.get() & K_OPT_FDO_FLAG_HOR) != 0
        && input_state().key_typed.get()
        && cap.oap.op_type == OP_NOP
    {
        fold_open_cursor();
    }
}

fn nv_bracket_block(cap: &mut Cmdarg, old_pos: &CursorPos) {
    let mut new_pos = CursorPos {
        lnum: 0,
        col: 0,
        coladd: 0,
    };
    let mut pos: Option<CursorPos> = None;
    let mut prev_pos = CursorPos {
        lnum: 0,
        col: 0,
        coladd: 0,
    };
    let mut n: i32;
    let findc: i32;

    if cap.nchar == b'*' as i32 {
        cap.nchar = b'/' as i32;
    }
    if cap.nchar == b'm' as i32 || cap.nchar == b'M' as i32 {
        if cap.cmdchar == b'[' as i32 {
            findc = b'{' as i32;
        } else {
            findc = b'}' as i32;
        }
        n = 9999;
    } else {
        findc = cap.nchar;
        n = cap.count1;
    }
    while n > 0 {
        pos = findmatchlimit(
            Some(&mut cap.oap),
            findc,
            if cap.cmdchar == b'[' as i32 {
                FM_BACKWARD
            } else {
                FM_FORWARD
            },
            0,
        );
        if let Some(p) = pos {
            prev_pos = new_pos;
            curwin().w_cursor.set(p);
            new_pos = p;
            n -= 1;
        } else {
            if new_pos.lnum == 0 {
                if cap.nchar != b'm' as i32 && cap.nchar != b'M' as i32 {
                    clearopbeep(&mut cap.oap);
                }
            } else {
                pos = Some(new_pos);
            }
            break;
        }
    }
    curwin().w_cursor.set(*old_pos);

    if cap.nchar == b'm' as i32 || cap.nchar == b'M' as i32 {
        let norm = (findc == b'{' as i32) == (cap.nchar == b'm' as i32);

        n = cap.count1;
        if prev_pos.lnum != 0 {
            pos = Some(prev_pos);
            curwin().w_cursor.set(prev_pos);
            if norm {
                n -= 1;
            }
        } else {
            pos = None;
        }
        while n > 0 {
            loop {
                let step_res = if findc == b'{' as i32 {
                    dec_cursor()
                } else {
                    inc_cursor()
                };
                if step_res < 0 {
                    if pos.is_none() {
                        clearopbeep(&mut cap.oap);
                    }
                    n = 0;
                    break;
                }
                let c = gchar_cursor();
                if c == b'{' as i32 || c == b'}' as i32 {
                    if (c == findc && norm) || (n == 1 && !norm) {
                        new_pos = curwin().w_cursor.get();
                        pos = Some(new_pos);
                        n = 0;
                    } else if new_pos.lnum == 0 {
                        new_pos = curwin().w_cursor.get();
                        pos = Some(new_pos);
                    } else {
                        pos = findmatchlimit(
                            Some(&mut cap.oap),
                            findc,
                            if cap.cmdchar == b'[' as i32 {
                                FM_BACKWARD
                            } else {
                                FM_FORWARD
                            },
                            0,
                        );
                        if let Some(p) = pos {
                            curwin().w_cursor.set(p);
                        } else {
                            n = 0;
                        }
                    }
                    break;
                }
            }
            n -= 1;
        }
        curwin().w_cursor.set(*old_pos);
        if pos.is_none() && new_pos.lnum != 0 {
            clearopbeep(&mut cap.oap);
        }
    }
    if let Some(p) = pos {
        setpcmark();
        curwin().w_cursor.set(p);
        curwin().w_set_curswant.set(true);
        if (opt_vars().fdo_flags.get() & K_OPT_FDO_FLAG_BLOCK) != 0
            && input_state().key_typed.get()
            && cap.oap.op_type == OP_NOP
        {
            fold_open_cursor();
        }
    }
}

fn nv_brackets(cap: &mut Cmdarg) {
    cap.oap.motion_type = MT_CHAR_WISE;
    cap.oap.inclusive = false;
    let old_pos = curwin().w_cursor.get();
    curwin().w_cursor.set_coladd(0);

    if cap.nchar == b'f' as i32 {
        nv_gotofile(cap);
    } else if crate::strings::vim_haschr(c"iI\t\x04dD", cap.nchar) {
        let ident = find_ident_under_cursor(FIND_IDENT, None);
        if ident.is_empty() {
            clearop(&mut cap.oap);
        } else {
            let is_upper = (cap.nchar as u8).is_ascii_uppercase();
            let is_lower = (cap.nchar as u8).is_ascii_lowercase();
            find_pattern_in_path(
                &ident,
                0,
                true,
                if cap.count0 == 0 { !is_upper } else { false },
                if (cap.nchar & 0xf) == (b'd' as i32 & 0xf) {
                    FIND_DEFINE
                } else {
                    FIND_ANY
                },
                cap.count1,
                if is_upper {
                    ACTION_SHOW_ALL
                } else if is_lower {
                    ACTION_SHOW
                } else {
                    ACTION_GOTO
                },
                if cap.cmdchar == b']' as i32 {
                    curwin().w_cursor.get().lnum + 1
                } else {
                    1
                },
                MAXLNUM,
                false,
                false,
            );
            curwin().w_set_curswant.set(true);
        }
    } else if (cap.cmdchar == b'[' as i32
        && !vim_strchr(c"{(*/#mM", cap.nchar)
            .map_or(std::ptr::null_mut(), |s| s.as_ptr().cast_mut())
            .is_null())
        || (cap.cmdchar == b']' as i32
            && !vim_strchr(c"})*/#mM", cap.nchar)
                .map_or(std::ptr::null_mut(), |s| s.as_ptr().cast_mut())
                .is_null())
    {
        nv_bracket_block(cap, &old_pos);
    } else if cap.nchar == b'[' as i32 || cap.nchar == b']' as i32 {
        let flag = if cap.nchar == cap.cmdchar {
            b'{' as i32
        } else {
            b'}' as i32
        };
        curwin().w_set_curswant.set(true);
        if !findpar(
            &mut cap.oap.inclusive,
            cap.arg,
            cap.count1,
            flag,
            cap.oap.op_type != OP_NOP && cap.arg == FORWARD && flag == b'{' as i32,
        ) {
            clearopbeep(&mut cap.oap);
        } else {
            if cap.oap.op_type == OP_NOP {
                beginline(BL_WHITE | BL_FIX);
            }
            if (opt_vars().fdo_flags.get() & K_OPT_FDO_FLAG_BLOCK) != 0
                && input_state().key_typed.get()
                && cap.oap.op_type == OP_NOP
            {
                fold_open_cursor();
            }
        }
    } else if cap.nchar == b'p' as i32 || cap.nchar == b'P' as i32 {
        nv_put_opt(cap, true);
    } else if cap.nchar == b'\'' as i32 || cap.nchar == b'`' as i32 {
        let mut fm = Some(pos_to_mark(&curbuf(), None, curwin().w_cursor.get()));
        let mut prev_fm: Option<Fmark> = None;
        let mut n = cap.count1;
        while n > 0 {
            prev_fm = fm.clone();
            let mut cur_mark = fm.as_ref().unwrap().mark;
            fm = getnextmark(
                &mut cur_mark,
                if cap.cmdchar == b'[' as i32 {
                    BACKWARD
                } else {
                    FORWARD
                },
                i32::from(cap.nchar == b'\'' as i32),
            );
            if fm.is_none() {
                break;
            }
            n -= 1;
        }
        if fm.is_none() {
            fm = prev_fm;
        }
        let mut flags = K_MARK_CONTEXT;
        if cap.nchar == b'\'' as i32 {
            flags |= K_MARK_BEGIN_LINE;
        }
        nv_mark_move_to(cap, flags, fm.as_ref());
    } else if cap.nchar >= K_RIGHTRELEASE && cap.nchar <= K_LEFTMOUSE {
        do_mouse(
            Some(&mut cap.oap),
            cap.nchar,
            if cap.cmdchar == b']' as i32 {
                FORWARD
            } else {
                BACKWARD
            },
            cap.count1,
            PUT_FIXINDENT != 0,
        );
    } else if cap.nchar == b'z' as i32 {
        if !fold_move_to(
            false,
            if cap.cmdchar == b']' as i32 {
                FORWARD
            } else {
                BACKWARD
            },
            cap.count1,
        ) {
            clearopbeep(&mut cap.oap);
        }
    } else if cap.nchar == b'c' as i32 {
        if !diff_move_to(
            if cap.cmdchar == b']' as i32 {
                FORWARD
            } else {
                BACKWARD
            },
            cap.count1,
        ) {
            clearopbeep(&mut cap.oap);
        }
    } else if cap.nchar == b'C' as i32 {
        if cap.oap.op_type != OP_NOP && mc_buf_has_cursors(&curbuf()) {
            clearopbeep(&mut cap.oap);
        } else {
            let mut tv_args: [TypVal; 3] = [
                TypVal {
                    v_lock: 0,
                    value: TvValue::Bool(cap.cmdchar == b']' as i32),
                },
                TypVal {
                    v_lock: 0,
                    value: TvValue::Number(Varnumber::from(cap.count1)),
                },
                TypVal {
                    v_lock: 0,
                    value: crate::eval::typval::TvValue::Unknown,
                },
            ];
            let mut rettv = TypVal {
                v_lock: 0,
                value: crate::eval::typval::TvValue::Unknown,
            };
            nlua_call_typval(
                c"vim._core.mcursor",
                c"jump",
                &mut tv_args,
                Some(&mut rettv),
            );
            if rettv.var_type() != VarType::VarBool || !rettv.value.boolean() {
                clearopbeep(&mut cap.oap);
            }
            tv_clear(&mut rettv);
        }
    } else if cap.nchar == b'r' as i32 || cap.nchar == b's' as i32 || cap.nchar == b'S' as i32 {
        setpcmark();
        for _ in 0..cap.count1 {
            if spell_move_to(
                &curwin(),
                if cap.cmdchar == b']' as i32 {
                    FORWARD
                } else {
                    BACKWARD
                },
                if cap.nchar == b's' as i32 {
                    SMT_ALL
                } else if cap.nchar == b'r' as i32 {
                    SMT_RARE
                } else {
                    SMT_BAD
                },
                false,
                None,
            ) == 0
            {
                clearopbeep(&mut cap.oap);
                break;
            }
            curwin().w_set_curswant.set(true);
        }
        if cap.oap.op_type == OP_NOP
            && (opt_vars().fdo_flags.get() & K_OPT_FDO_FLAG_SEARCH) != 0
            && input_state().key_typed.get()
        {
            fold_open_cursor();
        }
    } else {
        clearopbeep(&mut cap.oap);
    }
}

fn buf_has_cstyle_comments() -> bool {
    let mut part_buf: [u8; COM_MAX_LEN] = [0; COM_MAX_LEN];
    let com_rc = curbuf().b_p_com.as_bytes();
    let mut list = com_rc.as_slice();
    while !list.is_empty() {
        let len = copy_option_part(&mut list, &mut part_buf, c",");
        let part_slice = &part_buf[..len];
        if let Some(colon_pos) = part_slice.iter().position(|&b| b == b':')
            && let Some(after) = part_slice.get(colon_pos + 1..)
            && (after.starts_with(b"//") || after.starts_with(b"/*"))
        {
            return true;
        }
    }
    false
}

fn nv_percent(cap: &mut Cmdarg) {
    let lnum = curwin().w_cursor.get().lnum;

    cap.oap.inclusive = true;
    if cap.count0 != 0 {
        if cap.count0 > 100 {
            clearopbeep(&mut cap.oap);
        } else {
            cap.oap.motion_type = MT_LINE_WISE;
            setpcmark();
            if curbuf().b_ml.ml_line_count.get() >= 21_474_836 {
                curwin()
                    .w_cursor
                    .set_lnum((curbuf().b_ml.ml_line_count.get() + 99) / 100 * cap.count0);
            } else {
                curwin()
                    .w_cursor
                    .set_lnum((curbuf().b_ml.ml_line_count.get() * cap.count0 + 99) / 100);
            }
            curwin().w_cursor.set_lnum(
                curwin()
                    .w_cursor
                    .get()
                    .lnum
                    .max(1)
                    .min(curbuf().b_ml.ml_line_count.get()),
            );
            beginline(BL_SOL | BL_FIX);
        }
    } else {
        let mut flags = 0;
        if !crate::strings::vim_haschr(&opt_vars().p_cpo.as_cstr(), K_CPO_MATCH)
            && buf_has_cstyle_comments()
        {
            let comment_col = check_linecomment(&crate::cursor::get_cursor_line_slice());
            if comment_col == MAXCOL || curwin().w_cursor.get().col < comment_col {
                flags = FM_SKIPCOMM;
            }
        }

        cap.oap.motion_type = MT_CHAR_WISE;
        cap.oap.use_reg_one = true;
        if let Some(pos) = findmatchlimit(Some(&mut cap.oap), NUL as i32, flags, 0) {
            setpcmark();
            curwin().w_cursor.set(pos);
            curwin().w_set_curswant.set(true);
            curwin().w_cursor.set_coladd(0);
            adjust_for_sel(cap);
        } else {
            clearopbeep(&mut cap.oap);
        }
    }
    if cap.oap.op_type == OP_NOP
        && lnum != curwin().w_cursor.get().lnum
        && (opt_vars().fdo_flags.get() & K_OPT_FDO_FLAG_PERCENT) != 0
        && input_state().key_typed.get()
    {
        fold_open_cursor();
    }
}

fn nv_brace(cap: &mut Cmdarg) {
    cap.oap.motion_type = MT_CHAR_WISE;
    cap.oap.use_reg_one = true;
    cap.oap.inclusive = false;
    curwin().w_set_curswant.set(true);

    if !findsent(cap.arg, cap.count1) {
        clearopbeep(&mut cap.oap);
        return;
    }

    adjust_cursor(&mut cap.oap);
    curwin().w_cursor.set_coladd(0);
    if (opt_vars().fdo_flags.get() & K_OPT_FDO_FLAG_BLOCK) != 0
        && input_state().key_typed.get()
        && cap.oap.op_type == OP_NOP
    {
        fold_open_cursor();
    }
}

fn nv_mark(cap: &mut Cmdarg) {
    if checkclearop(&mut cap.oap) {
        return;
    }

    if !setmark(cap.nchar) {
        clearopbeep(&mut cap.oap);
    }
}

fn nv_findpar(cap: &mut Cmdarg) {
    cap.oap.motion_type = MT_CHAR_WISE;
    cap.oap.inclusive = false;
    cap.oap.use_reg_one = true;
    curwin().w_set_curswant.set(true);
    if !findpar(
        &mut cap.oap.inclusive,
        cap.arg,
        cap.count1,
        NUL as i32,
        false,
    ) {
        clearopbeep(&mut cap.oap);
        return;
    }

    curwin().w_cursor.set_coladd(0);
    if (opt_vars().fdo_flags.get() & K_OPT_FDO_FLAG_BLOCK) != 0
        && input_state().key_typed.get()
        && cap.oap.op_type == OP_NOP
    {
        fold_open_cursor();
    }
}

fn nv_undo(cap: &mut Cmdarg) {
    if cap.oap.op_type == OP_LOWER || edit_state().visual_global.active.get() {
        cap.cmdchar = b'g' as i32;
        cap.nchar = b'u' as i32;
        nv_operator(cap);
    } else {
        nv_kundo(cap);
    }
}

fn nv_kundo(cap: &mut Cmdarg) {
    if checkclearopq(&mut cap.oap) {
        return;
    }

    u_undo(cap.count1);
    curwin().w_set_curswant.set(true);
}

fn nv_replace(cap: &mut Cmdarg) {
    let mut had_ctrl_v: i32;

    if checkclearop(&mut cap.oap) {
        return;
    }
    if bt_prompt(Some(&crate::globals::curbuf())) && !prompt_curpos_editable() {
        clearopbeep(&mut cap.oap);
        return;
    }

    if cap.nchar == CTRL_V_CONST || cap.nchar == CTRL_Q_CONST {
        had_ctrl_v = CTRL_V_CONST;
        cap.nchar = get_literal(false);
        if cap.nchar > DEL {
            had_ctrl_v = NUL as i32;
        }
    } else {
        had_ctrl_v = NUL as i32;
    }

    if is_special(cap.nchar) {
        clearopbeep(&mut cap.oap);
        return;
    }

    if edit_state().visual_global.active.get() {
        if input_state().got_int.get() {
            input_state().got_int.set(false);
        }
        if had_ctrl_v != 0 {
            if cap.nchar == CAR {
                cap.nchar = REPLACE_CR_NCHAR;
            } else if cap.nchar == NL {
                cap.nchar = REPLACE_NL_NCHAR;
            }
        }
        nv_operator(cap);
        return;
    }

    if virtual_active(&curwin()) {
        if !u_save_cursor() {
            return;
        }
        if gchar_cursor() == NUL as i32 {
            coladvance_force(getviscol() + cap.count1);
            curwin().w_cursor.sub_col(cap.count1);
        } else if gchar_cursor() == TAB {
            coladvance_force(getviscol());
        }
    }

    if (get_cursor_pos_len() as usize) < (cap.count1 as u32 as usize)
        || mb_charlen(&crate::cursor::get_cursor_pos_slice()) < cap.count1
    {
        clearopbeep(&mut cap.oap);
        return;
    }

    if had_ctrl_v != CTRL_V_CONST
        && cap.nchar == b'\t' as i32
        && (curbuf().b_p_et.get() || opt_vars().p_sta.get())
    {
        stuffnum_readbuff(cap.count1);
        stuffchar_readbuff(b'R' as i32);
        stuffchar_readbuff(b'\t' as i32);
        stuffchar_readbuff(ESC);
        exec_stuffed(Some(cap));
        return;
    }

    if !u_save_cursor() {
        return;
    }

    if had_ctrl_v != CTRL_V_CONST && (cap.nchar == b'\r' as i32 || cap.nchar == b'\n' as i32) {
        del_chars(cap.count1, 0);
        stuffchar_readbuff(b'\r' as i32);
        stuffchar_readbuff(ESC);

        invoke_edit(cap, 1, b'r' as i32, 0);
    } else {
        let mut spec = CmdSpec::new();
        spec.regname = cap.oap.regname;
        spec.count = i64::from(cap.count1);
        spec.cmd = b'r' as i32;
        spec.cmdarg = cap.nchar;
        prep_redo(true, true, spec);
        if had_ctrl_v != NUL as i32 {
            redo_append_char(had_ctrl_v);
        }

        curbuf().b_op_start.set(curwin().w_cursor.get());
        let old_state = edit_state().state_global.get();

        if cap.nchar_len > 0 {
            redo_append_str(crate::memory::bytes_until_nul(&cap.nchar_composing));
        } else {
            redo_append_char(cap.nchar);
        }

        let mut n = cap.count1;
        while n > 0 {
            edit_state().state_global.set(MODE_REPLACE);
            if cap.nchar == CTRL_E || cap.nchar == CTRL_Y {
                let c = ins_copychar(
                    curwin().w_cursor.get().lnum + if cap.nchar == CTRL_Y { -1 } else { 1 },
                );
                if c != NUL as i32 {
                    ins_char(c);
                } else {
                    curwin().w_cursor.add_col(1);
                }
            } else if cap.nchar_len != 0 {
                ins_char_bytes(&cap.nchar_composing, cap.nchar_len as usize);
            } else {
                ins_char(cap.nchar);
            }
            edit_state().state_global.set(old_state);
            n -= 1;
        }
        curwin().w_cursor.sub_col(1);
        mb_adjust_cursor();
        curbuf().b_op_end.set(curwin().w_cursor.get());
        curwin().w_set_curswant.set(true);
        set_last_insert(cap.nchar);
    }

    fold_update_after_insert();
}

fn v_swap_corners(cmdchar: i32) {
    if cmdchar == b'O' as i32 && edit_state().visual_global.mode.get() == CTRL_V_CONST {
        let mut left: Colnr = 0;
        let mut right: Colnr = 0;
        let mut old_cursor = curwin().w_cursor.get();
        let mut vstart = edit_state().visual_global.start.get();
        getvcols(
            &curwin(),
            &mut old_cursor,
            &mut vstart,
            &mut left,
            &mut right,
            0,
        );
        edit_state().visual_global.start.set(vstart);
        curwin()
            .w_cursor
            .set_lnum(edit_state().visual_global.start.get().lnum);
        coladvance(&curwin(), left);
        edit_state()
            .visual_global
            .start
            .set(curwin().w_cursor.get());

        curwin().w_cursor.set_lnum(old_cursor.lnum);
        curwin().w_curswant.set(right);
        if old_cursor.lnum >= edit_state().visual_global.start.get().lnum
            && opt_vars().p_sel.first_byte() == b'e'
        {
            curwin().w_curswant.set(curwin().w_curswant.get() + (1));
        }
        coladvance(&curwin(), curwin().w_curswant.get());
        if curwin().w_cursor.get().col == old_cursor.col
            && (!virtual_active(&curwin()) || curwin().w_cursor.get().coladd == old_cursor.coladd)
        {
            curwin()
                .w_cursor
                .set_lnum(edit_state().visual_global.start.get().lnum);
            if old_cursor.lnum <= edit_state().visual_global.start.get().lnum
                && opt_vars().p_sel.first_byte() == b'e'
            {
                right += 1;
            }
            coladvance(&curwin(), right);
            edit_state()
                .visual_global
                .start
                .set(curwin().w_cursor.get());

            curwin().w_cursor.set_lnum(old_cursor.lnum);
            coladvance(&curwin(), left);
            curwin().w_curswant.set(left);
        }
    } else {
        let cur = curwin()
            .w_cursor
            .replace(edit_state().visual_global.start.get());
        edit_state().visual_global.start.set(cur);
        curwin().w_set_curswant.set(true);
    }
}

fn nv_replace_fn(cap: &mut Cmdarg) {
    if edit_state().visual_global.active.get() {
        cap.cmdchar = b'c' as i32;
        cap.nchar = NUL as i32;
        norm_st(|st| {
            st.visual_mode_orig
                .set(edit_state().visual_global.mode.get())
        });
        edit_state().visual_global.mode.set(b'V' as i32);
        nv_operator(cap);
        return;
    }

    if checkclearopq(&mut cap.oap) {
        return;
    }

    if !modifiable(&curbuf()) {
        emsg(tr(E_MODIFIABLE));
    } else {
        if virtual_active(&curwin()) {
            coladvance(&curwin(), getviscol());
        }
        invoke_edit(
            cap,
            0,
            if cap.arg != 0 {
                b'V' as i32
            } else {
                b'R' as i32
            },
            0,
        );
    }
}

fn nv_vreplace(cap: &mut Cmdarg) {
    if edit_state().visual_global.active.get() {
        cap.cmdchar = b'r' as i32;
        cap.nchar = cap.extra_char;
        nv_replace(cap);
        return;
    }

    if checkclearopq(&mut cap.oap) {
        return;
    }

    if !modifiable(&curbuf()) {
        emsg(tr(E_MODIFIABLE));
    } else {
        if cap.extra_char == CTRL_V_CONST || cap.extra_char == CTRL_Q_CONST {
            cap.extra_char = get_literal(false);
        }
        if cap.extra_char < b' ' as i32 {
            stuffchar_readbuff(CTRL_V_CONST);
        }
        stuffchar_readbuff(cap.extra_char);
        stuffchar_readbuff(ESC);
        if virtual_active(&curwin()) {
            coladvance(&curwin(), getviscol());
        }
        invoke_edit(cap, 1, b'v' as i32, 0);
    }
}

fn n_swapchar(cap: &mut Cmdarg) {
    let mut did_change = false;

    if checkclearopq(&mut cap.oap) {
        return;
    }

    if lineempty(curwin().w_cursor.get().lnum)
        && !crate::strings::vim_haschr(&opt_vars().p_ww.as_cstr(), b'~' as i32)
    {
        clearopbeep(&mut cap.oap);
        return;
    }

    prep_redo_cmd(cap);

    if !u_save_cursor() {
        return;
    }

    let startpos = curwin().w_cursor.get();
    let mut n = cap.count1;
    while n > 0 {
        did_change |= curwin()
            .w_cursor
            .update_mut(|c| swapchar(cap.oap.op_type, c));
        inc_cursor();
        if gchar_cursor() == NUL as i32 {
            if crate::strings::vim_haschr(&opt_vars().p_ww.as_cstr(), b'~' as i32)
                && curwin().w_cursor.get().lnum < curbuf().b_ml.ml_line_count.get()
            {
                curwin().w_cursor.add_lnum(1);
                curwin().w_cursor.set_col(0);
                if n > 1 {
                    if !u_savesub(curwin().w_cursor.get().lnum) {
                        break;
                    }
                    u_clearline(&curbuf());
                }
            } else {
                break;
            }
        }
        n -= 1;
    }

    check_cursor(&curwin());
    curwin().w_set_curswant.set(true);
    if did_change {
        changed_lines(
            &curbuf(),
            startpos.lnum,
            startpos.col,
            curwin().w_cursor.get().lnum + 1,
            0,
            true,
        );
        curbuf().b_op_start.set(startpos);
        curbuf().b_op_end.set(curwin().w_cursor.get());
        if curbuf().b_op_end.get().col > 0 {
            curbuf().b_op_end.sub_col(1);
        }
    }
}

fn nv_mark_move_to(cap: &mut Cmdarg, flags: MarkMove, fm: Option<&Fmark>) -> MarkMoveRes {
    let res = mark_move_to(fm, flags);
    if (res & K_MARK_MOVE_FAILED) != 0 {
        clearop(&mut cap.oap);
    }
    cap.oap.motion_type = if (flags & K_MARK_BEGIN_LINE) != 0 {
        MT_LINE_WISE
    } else {
        MT_CHAR_WISE
    };
    if cap.cmdchar == b'`' as i32 {
        cap.oap.use_reg_one = true;
    }
    cap.oap.inclusive = false;
    curwin().w_set_curswant.set(true);
    res
}

fn v_visop(cap: &mut Cmdarg) {
    const TRANS: &[u8] = b"YyDdCcxdXdAAIIrr";

    if (cap.cmdchar as u8).is_ascii_uppercase() {
        if edit_state().visual_global.mode.get() != CTRL_V_CONST {
            norm_st(|st| {
                st.visual_mode_orig
                    .set(edit_state().visual_global.mode.get())
            });
            edit_state().visual_global.mode.set(b'V' as i32);
        } else if cap.cmdchar == b'C' as i32 || cap.cmdchar == b'D' as i32 {
            curwin().w_curswant.set(MAXCOL);
        }
    }
    let idx = TRANS.iter().position(|&b| b == cap.cmdchar as u8).unwrap();
    cap.cmdchar = i32::from(TRANS[idx + 1]);
    nv_operator(cap);
}

fn nv_subst(cap: &mut Cmdarg) {
    if bt_prompt(Some(&crate::globals::curbuf())) && !prompt_curpos_editable() {
        clearopbeep(&mut cap.oap);
        return;
    }
    if edit_state().visual_global.active.get() {
        if cap.cmdchar == b'S' as i32 {
            norm_st(|st| {
                st.visual_mode_orig
                    .set(edit_state().visual_global.mode.get())
            });
            edit_state().visual_global.mode.set(b'V' as i32);
        }
        cap.cmdchar = b'c' as i32;
        nv_operator(cap);
    } else {
        nv_optrans(cap);
    }
}

fn nv_abbrev(cap: &mut Cmdarg) {
    if cap.cmdchar == K_DEL || cap.cmdchar == K_KDEL {
        cap.cmdchar = b'x' as i32;
    }
    if edit_state().visual_global.active.get() {
        v_visop(cap);
    } else {
        nv_optrans(cap);
    }
}

fn nv_optrans(cap: &mut Cmdarg) {
    const AR: [&CStr; 8] = [c"dl", c"dh", c"d$", c"c$", c"cl", c"cc", c"yy", c":s\r"];

    if !checkclearopq(&mut cap.oap) {
        if cap.count0 != 0 {
            stuffnum_readbuff(cap.count0);
        }
        let idx = b"xXDCsSY&"
            .iter()
            .position(|&b| b == cap.cmdchar as u8)
            .unwrap();
        stuff_readbuff(AR[idx]);
        exec_stuffed(Some(cap));
    }
    cap.opcount = 0;
}

fn nv_gomark(cap: &mut Cmdarg) {
    let mut flags: MarkMove = if (opt_vars().jop_flags.get() & K_OPT_JOP_FLAG_VIEW) != 0 {
        K_MARK_SET_VIEW
    } else {
        0
    };
    if cap.oap.op_type != OP_NOP {
        flags = 0;
    }
    let old_key_typed = input_state().key_typed.get();

    let name = if cap.cmdchar == b'g' as i32 {
        flags |= KMARK_NO_CONTEXT;
        cap.extra_char
    } else {
        flags |= K_MARK_CONTEXT;
        cap.nchar
    };
    if cap.arg != 0 {
        flags |= K_MARK_BEGIN_LINE;
    }
    if cap.count0 != 0 {
        flags |= K_MARK_SET_VIEW;
    }

    let fm = mark_get(&curbuf(), &curwin(), None, K_MARK_ALL, name);
    let move_res = nv_mark_move_to(cap, flags, fm.as_ref());

    if !virtual_active(&curwin()) {
        curwin().w_cursor.set_coladd(0);
    }

    if cap.oap.op_type == OP_NOP
        && (move_res & K_MARK_MOVE_SUCCESS) != 0
        && ((move_res & K_MARK_SWITCHED_BUF) != 0 || (move_res & K_MARK_CHANGED_CURSOR) != 0)
        && (opt_vars().fdo_flags.get() & K_OPT_FDO_FLAG_MARK) != 0
        && old_key_typed
    {
        fold_open_cursor();
    }
}

fn nv_pcmark(cap: &mut Cmdarg) {
    let mut flags: MarkMove = if (opt_vars().jop_flags.get() & K_OPT_JOP_FLAG_VIEW) != 0 {
        K_MARK_SET_VIEW
    } else {
        0
    };
    let mut move_res: MarkMoveRes = 0;
    let old_key_typed = input_state().key_typed.get();

    if checkclearopq(&mut cap.oap) {
        return;
    }

    if cap.cmdchar == TAB && input_state().mod_mask.get() == MOD_MASK_CTRL {
        if !goto_tabpage_lastused() {
            clearopbeep(&mut cap.oap);
        }
        return;
    }

    let fm = if cap.cmdchar == b'g' as i32 {
        get_changelist(&curbuf(), &curwin(), cap.count1)
    } else {
        flags |= KMARK_NO_CONTEXT | K_MARK_JUMP_LIST;
        get_jumplist(crate::globals::curwin(), cap.count1)
    };

    if let Some(ref fm) = fm {
        move_res = nv_mark_move_to(cap, flags, Some(fm));
    } else if cap.cmdchar == b'g' as i32 {
        if curbuf().b_changelistlen.get() == 0 {
            emsg(tr(E_CHANGELIST_IS_EMPTY));
        } else if cap.count1 < 0 {
            emsg(tr(c"E662: At start of changelist"));
        } else {
            emsg(tr(c"E663: At end of changelist"));
        }
    } else {
        clearopbeep(&mut cap.oap);
    }

    if cap.oap.op_type == OP_NOP
        && ((move_res & K_MARK_SWITCHED_BUF) != 0 || (move_res & K_MARK_CHANGED_LINE) != 0)
        && (opt_vars().fdo_flags.get() & K_OPT_FDO_FLAG_MARK) != 0
        && old_key_typed
    {
        fold_open_cursor();
    }
}

fn nv_regname(cap: &mut Cmdarg) {
    if checkclearop(&mut cap.oap) {
        return;
    }
    if cap.nchar == b'=' as i32 {
        cap.nchar = get_expr_register();
    }
    if cap.nchar != NUL as i32 && valid_yank_reg(cap.nchar, false) {
        cap.oap.regname = cap.nchar;
        cap.opcount = cap.count0;
        set_reg_var(cap.oap.regname);
    } else {
        clearopbeep(&mut cap.oap);
    }
}

fn nv_visual(cap: &mut Cmdarg) {
    if cap.cmdchar == CTRL_Q_CONST {
        cap.cmdchar = CTRL_V_CONST;
    }

    if cap.oap.op_type != OP_NOP {
        cap.oap.motion_force = cap.cmdchar;
        edit_state().motion_force.set(cap.cmdchar);
        edit_state().finish_op.set(false);
        return;
    }

    edit_state().visual_global.select.set(cap.arg != 0);
    if edit_state().visual_global.active.get() {
        if edit_state().visual_global.mode.get() == cap.cmdchar {
            end_visual_mode();
        } else {
            edit_state().visual_global.mode.set(cap.cmdchar);
            showmode();
            may_trigger_modechanged();
        }
        redraw_curbuf_later(UPD_INVERTED);
    } else if cap.count0 > 0 && edit_state().visual_global.resel.mode.get() != NUL as i32 {
        edit_state()
            .visual_global
            .start
            .set(curwin().w_cursor.get());

        edit_state().visual_global.active.set(true);
        edit_state().visual_global.reselect.set(1);
        if cap.arg == 0 {
            may_start_select(b'c' as i32);
        }
        setmouse();
        if opt_vars().p_smd.get() && msg_state().msg_silent.get() == 0 {
            cmdline_state().redraw_cmdline.set(true);
        }
        if edit_state().visual_global.resel.mode.get() != b'v' as i32
            || edit_state().visual_global.resel.line_count.get() > 1
        {
            curwin()
                .w_cursor
                .add_lnum(edit_state().visual_global.resel.line_count.get() * cap.count0 - 1);
            check_cursor(&curwin());
        }
        let resel_mode = edit_state().visual_global.resel.mode.get();
        edit_state().visual_global.mode.set(resel_mode);
        if edit_state().visual_global.mode.get() == b'v' as i32 {
            if edit_state().visual_global.resel.line_count.get() <= 1 {
                update_curswant_force();
                curwin().w_curswant.set(
                    curwin().w_curswant.get()
                        + (edit_state().visual_global.resel.vcol.get() * cap.count0),
                );
                if opt_vars().p_sel.first_byte() != b'e' {
                    curwin().w_curswant.set(curwin().w_curswant.get() - (1));
                }
            } else {
                curwin()
                    .w_curswant
                    .set(edit_state().visual_global.resel.vcol.get());
            }
            coladvance(&curwin(), curwin().w_curswant.get());
        }
        if edit_state().visual_global.resel.vcol.get() == MAXCOL {
            curwin().w_curswant.set(MAXCOL);
            coladvance(&curwin(), MAXCOL);
        } else if edit_state().visual_global.mode.get() == CTRL_V_CONST {
            let tmp_cursor = curwin().w_cursor.get();
            curwin()
                .w_cursor
                .set(edit_state().visual_global.start.get());
            update_curswant_force();
            curwin().w_curswant.set(
                curwin().w_curswant.get()
                    + (edit_state().visual_global.resel.vcol.get() * cap.count0 - 1),
            );
            curwin().w_cursor.set(tmp_cursor);
            if opt_vars().p_sel.first_byte() == b'e' {
                curwin().w_curswant.set(curwin().w_curswant.get() + (1));
            }
            coladvance(&curwin(), curwin().w_curswant.get());
        } else {
            curwin().w_set_curswant.set(true);
        }
        redraw_curbuf_later(UPD_INVERTED);
    } else {
        if cap.arg == 0 {
            may_start_select(b'c' as i32);
        }
        n_start_visual_mode(cap.cmdchar);
        if edit_state().visual_global.mode.get() != b'V' as i32
            && opt_vars().p_sel.first_byte() == b'e'
        {
            cap.count1 += 1;
        } else {
            edit_state().visual_global.select_exclu_adj.set(false);
        }
        if cap.count0 > 0 {
            cap.count1 -= 1;
            if cap.count1 > 0 {
                if edit_state().visual_global.mode.get() == b'v' as i32
                    || edit_state().visual_global.mode.get() == CTRL_V_CONST
                {
                    nv_right(cap);
                } else if edit_state().visual_global.mode.get() == b'V' as i32 {
                    nv_down(cap);
                }
            }
        }
    }
}

pub fn start_selection() {
    may_start_select(b'k' as i32);
    n_start_visual_mode(b'v' as i32);
}

pub fn may_start_select(c: i32) {
    let sel = (c == b'o' as i32 || (stuff_empty() && typebuf_typed()))
        && crate::strings::vim_haschr(&opt_vars().p_slm.as_cstr(), c);
    edit_state().visual_global.select.set(sel);
}

fn n_start_visual_mode(c: i32) {
    edit_state().visual_global.mode.set(c);
    edit_state().visual_global.active.set(true);
    edit_state().visual_global.reselect.set(1);
    if c == CTRL_V_CONST
        && (get_ve_flags(&curwin()) & K_OPT_VE_FLAG_BLOCK) != 0
        && gchar_cursor() == TAB
    {
        validate_virtcol(&curwin());
        coladvance(&curwin(), curwin().w_virtcol.get());
    }
    edit_state()
        .visual_global
        .start
        .set(curwin().w_cursor.get());

    fold_adjust_visual();

    may_trigger_modechanged();
    setmouse();
    conceal_check_cursor_line();

    if opt_vars().p_smd.get() && msg_state().msg_silent.get() == 0 {
        cmdline_state().redraw_cmdline.set(true);
    }
    if curwin().w_redr_type.get() < UPD_INVERTED {
        curwin().w_old_cursor_lnum.set(curwin().w_cursor.get().lnum);
        curwin().w_old_visual_lnum.set(curwin().w_cursor.get().lnum);
    }
    redraw_curbuf_later(UPD_VALID);
}

fn nv_window(cap: &mut Cmdarg) {
    if cap.nchar == b':' as i32 {
        cap.cmdchar = b':' as i32;
        cap.nchar = NUL as i32;
        nv_colon(cap);
    } else if !checkclearop(&mut cap.oap) {
        do_window(cap.nchar, cap.count0, NUL as i32);
    }
}

fn nv_suspend(cap: &mut Cmdarg) {
    clearop(&mut cap.oap);
    if edit_state().visual_global.active.get() {
        end_visual_mode();
    }
    do_cmdline_cmd(b"stop");
}

fn nv_gv_cmd(cap: &mut Cmdarg) {
    if curbuf().b_visual.vi_start.get().lnum == 0
        || curbuf().b_visual.vi_start.get().lnum > curbuf().b_ml.ml_line_count.get()
        || curbuf().b_visual.vi_end.get().lnum == 0
    {
        beep_flush();
        return;
    }

    let prev = curbuf().b_visual.get();
    if edit_state().visual_global.active.get() {
        curbuf().b_visual.set(visualinfo());
        curbuf()
            .b_visual_mode_eval
            .set(edit_state().visual_global.mode.get());
    }
    edit_state().visual_global.mode.set(prev.vi_mode);
    curwin().w_curswant.set(prev.vi_curswant);
    let tpos = prev.vi_end;
    curwin().w_cursor.set(prev.vi_start);

    edit_state().visual_global.active.set(true);
    edit_state().visual_global.reselect.set(1);

    check_cursor(&curwin());
    edit_state()
        .visual_global
        .start
        .set(curwin().w_cursor.get());
    curwin().w_cursor.set(tpos);
    check_cursor(&curwin());
    update_topline(&curwin());

    if cap.arg != 0 {
        edit_state().visual_global.select.set(true);
        edit_state().visual_global.select_reg.set(0);
    } else {
        may_start_select(b'c' as i32);
    }
    setmouse();
    redraw_curbuf_later(UPD_INVERTED);
    showmode();
}

pub fn nv_g_home_m_cmd(cap: &mut Cmdarg) {
    let mut i: i32;
    let flag = cap.nchar == b'^' as i32;

    cap.oap.motion_type = MT_CHAR_WISE;
    cap.oap.inclusive = false;
    if curwin().w_onebuf_opt.wo_wrap.get() && curwin().w_view_width.get() != 0 {
        let width1 = curwin().w_view_width.get() - win_col_off(&curwin());
        let width2 = width1 + win_col_off2(&curwin());

        validate_virtcol(&curwin());
        let disp_vcol = cursor_disp_vcol(&curwin());
        i = 0;
        if disp_vcol >= width1 && width2 > 0 {
            i = (disp_vcol - width1) / width2 * width2 + width1;
        }

        if curwin().w_skipcol.get() > 0 && curwin().w_cursor.get().lnum == curwin().w_topline.get()
        {
            let overlap =
                crate::r#move::sms_marker_overlap(&curwin(), curwin().w_view_width.get() - width2);
            if overlap > 0 && i == curwin().w_skipcol.get() {
                i += overlap;
            }
        }
    } else {
        i = curwin().w_leftcol.get();
    }
    if cap.nchar == b'm' as i32 {
        i += (curwin().w_view_width.get() - win_col_off(&curwin())
            + if curwin().w_onebuf_opt.wo_wrap.get() && i > 0 {
                win_col_off2(&curwin())
            } else {
                0
            })
            / 2;
    }
    coladvance(
        &curwin(),
        disp_vcol2vcol(&curwin(), curwin().w_cursor.get().lnum, i),
    );
    if flag {
        let wp = curwin();
        let mut csarg = CharsizeArg::new();
        let mut spans = ConcealSpans::new();
        init_charsize_arg_extconceal(&mut csarg, &wp, wp.w_cursor.get().lnum, &mut spans);
        loop {
            i = gchar_cursor();
            csarg.line = crate::plines::CsLine::Rc(get_cursor_line_ptr());
            if !(i != i32::from(NUL)
                && ascii_iswhite_or_nul(conceal_disp_byte(&csarg, curwin().w_cursor.get().col))
                && oneright())
            {
                break;
            }
        }
        curwin().w_valid.set(curwin().w_valid.get() & (!VALID_WCOL));
    }
    curwin().w_set_curswant.set(true);
    if has_any_folding(&curwin()) {
        validate_cheight(&curwin());
        if curwin().w_cline_folded.get() {
            update_curswant_force();
        }
    }
    adjust_skipcol();
}

fn nv_g_underscore_cmd(cap: &mut Cmdarg) {
    cap.oap.motion_type = MT_CHAR_WISE;
    cap.oap.inclusive = true;
    curwin().w_curswant.set(MAXCOL);
    if !cursor_down(cap.count1 - 1, cap.oap.op_type == OP_NOP) {
        clearopbeep(&mut cap.oap);
        return;
    }

    let ptr_bytes = crate::cursor::get_cursor_line_slice();
    if curwin().w_cursor.get().col > 0 && (curwin().w_cursor.get().col as usize) >= ptr_bytes.len()
    {
        curwin().w_cursor.sub_col(1);
    }

    while curwin().w_cursor.get().col > 0
        && ptr_bytes
            .get(curwin().w_cursor.get().col as usize)
            .is_some_and(|&b| ascii_iswhite(i32::from(b)))
    {
        curwin().w_cursor.sub_col(1);
    }
    curwin().w_set_curswant.set(true);
    adjust_for_sel(cap);
}

fn nv_g_dollar_cmd(cap: &mut Cmdarg) {
    let mut i: i32;
    let col_off = win_col_off(&curwin());
    let flag = cap.nchar == K_END || cap.nchar == K_KEND;

    cap.oap.motion_type = MT_CHAR_WISE;
    cap.oap.inclusive = true;
    if curwin().w_onebuf_opt.wo_wrap.get() && curwin().w_view_width.get() != 0 {
        curwin().w_curswant.set(MAXCOL);
        if cap.count1 == 1 {
            let width1 = curwin().w_view_width.get() - col_off;
            let width2 = width1 + win_col_off2(&curwin());

            validate_virtcol(&curwin());
            let disp_vcol = cursor_disp_vcol(&curwin());
            i = width1 - 1;
            if disp_vcol >= width1 {
                i += ((disp_vcol - width1) / width2 + 1) * width2;
            }
            coladvance(
                &curwin(),
                disp_vcol2vcol(&curwin(), curwin().w_cursor.get().lnum, i),
            );

            update_curswant_force();
            if curwin().w_cursor.get().col > 0
                && curwin().w_onebuf_opt.wo_wrap.get()
                && cursor_disp_vcol(&curwin()) > i
            {
                curwin().w_cursor.sub_col(1);
            }
        } else if !nv_screengo(&mut cap.oap, FORWARD, cap.count1 - 1, false) {
            clearopbeep(&mut cap.oap);
        }
    } else {
        if cap.count1 > 1 {
            cursor_down(cap.count1 - 1, false);
        }
        i = curwin().w_leftcol.get() + curwin().w_view_width.get() - col_off - 1;
        coladvance(&curwin(), i);

        if curwin().w_cursor.get().col > 0 && utf_ptr2cells(get_cursor_pos_ptr()) > 1 {
            let mut vcol: Colnr = 0;
            let mut cursor = curwin().w_cursor.get();
            getvvcol(&curwin(), &mut cursor, None, None, Some(&mut vcol), 0);
            curwin().w_cursor.set(cursor);
            if vcol >= curwin().w_leftcol.get() + curwin().w_view_width.get() - col_off {
                curwin().w_cursor.sub_col(1);
            }
        }

        update_curswant_force();
    }
    if flag {
        loop {
            i = gchar_cursor();
            if !(ascii_iswhite_or_nul(i) && oneleft()) {
                break;
            }
        }
        curwin().w_valid.set(curwin().w_valid.get() & (!VALID_WCOL));
    }
}

fn nv_gi_cmd(cap: &mut Cmdarg) {
    if curbuf().b_last_insert.mark.get().lnum != 0 {
        curwin().w_cursor.set(curbuf().b_last_insert.mark.get());
        check_cursor_lnum(&curwin());
        let i = get_cursor_line_len();
        if curwin().w_cursor.get().col > i {
            if virtual_active(&curwin()) {
                curwin()
                    .w_cursor
                    .add_coladd(curwin().w_cursor.get().col - i);
            }
            curwin().w_cursor.set_col(i);
        }
    }
    cap.cmdchar = b'i' as i32;
    nv_edit(cap);
}

fn nv_g_cmd(cap: &mut Cmdarg) {
    match cap.nchar {
        CTRL_A | CTRL_X_CONST => {
            if edit_state().visual_global.active.get() {
                cap.arg = 1;
                cap.cmdchar = cap.nchar;
                cap.nchar = NUL as i32;
                nv_addsub(cap);
            } else if cap.nchar == CTRL_A
                && cap.oap.op_type == OP_NOP
                && mc_buf_has_cursors(&curbuf())
            {
                mc_counter(i64::from(cap.count1));
            } else {
                clearopbeep(&mut cap.oap);
            }
        }
        c if c == b'R' as i32 => {
            cap.arg = 1;
            nv_replace_fn(cap);
        }
        c if c == b'r' as i32 => {
            nv_vreplace(cap);
        }
        c if c == b'&' as i32 => {
            do_cmdline_cmd(b"%s//~/&");
        }
        c if c == b'v' as i32 => {
            nv_gv_cmd(cap);
        }
        c if c == b'V' as i32 => {
            edit_state().visual_global.reselect.set(0);
        }
        c if c == b'Q' as i32 => {
            if input_state().reg_recording.get() != 0 || input_state().reg_executing.get() != 0 {
                vim_beep(0);
            } else {
                let mut tv_args: [TypVal; 1] = [TypVal {
                    v_lock: 0,
                    value: crate::eval::typval::TvValue::Unknown,
                }];
                nlua_call_typval(c"vim._core.mcursor", c"restore", &mut tv_args, None);
            }
        }
        K_BS => {
            cap.nchar = CTRL_H_CONST;
            cap.cmdchar = cap.nchar + (b'v' as i32 - b'h' as i32);
            cap.arg = 1;
            nv_visual(cap);
        }
        c if c == b'h' as i32 || c == b'H' as i32 || c == CTRL_H_CONST => {
            cap.cmdchar = cap.nchar + (b'v' as i32 - b'h' as i32);
            cap.arg = 1;
            nv_visual(cap);
        }
        c if c == b'N' as i32 || c == b'n' as i32 => {
            if !current_search(cap.count1, cap.nchar == b'n' as i32) {
                clearopbeep(&mut cap.oap);
            }
        }
        c if c == b'j' as i32 || c == K_DOWN => {
            let ok = if !curwin().w_onebuf_opt.wo_wrap.get() {
                cap.oap.motion_type = MT_LINE_WISE;
                cursor_down(cap.count1, cap.oap.op_type == OP_NOP)
            } else {
                nv_screengo(&mut cap.oap, FORWARD, cap.count1, false)
            };
            if !ok {
                clearopbeep(&mut cap.oap);
            }
        }
        c if c == b'k' as i32 || c == K_UP => {
            let ok = if !curwin().w_onebuf_opt.wo_wrap.get() {
                cap.oap.motion_type = MT_LINE_WISE;
                cursor_up(cap.count1, cap.oap.op_type == OP_NOP)
            } else {
                nv_screengo(&mut cap.oap, BACKWARD, cap.count1, false)
            };
            if !ok {
                clearopbeep(&mut cap.oap);
            }
        }
        c if c == b'J' as i32 => {
            nv_join(cap);
        }
        c if c == b'^' as i32
            || c == b'0' as i32
            || c == b'm' as i32
            || c == K_HOME
            || c == K_KHOME =>
        {
            nv_g_home_m_cmd(cap);
        }
        c if c == b'M' as i32 => {
            cap.oap.motion_type = MT_CHAR_WISE;
            cap.oap.inclusive = false;
            let i = linetabsize(&curwin(), curwin().w_cursor.get().lnum);
            if cap.count0 > 0 && cap.count0 <= 100 {
                coladvance(&curwin(), i * cap.count0 / 100);
            } else {
                coladvance(&curwin(), i / 2);
            }
            curwin().w_set_curswant.set(true);
        }
        c if c == b'_' as i32 => {
            nv_g_underscore_cmd(cap);
        }
        c if c == b'$' as i32 || c == K_END || c == K_KEND => {
            nv_g_dollar_cmd(cap);
        }
        c if c == b'*' as i32
            || c == b'#' as i32
            || c == POUND
            || c == CTRL_RSB_CONST
            || c == b']' as i32 =>
        {
            nv_ident(cap);
        }
        c if c == b'e' as i32 || c == b'E' as i32 => {
            cap.oap.motion_type = MT_CHAR_WISE;
            curwin().w_set_curswant.set(true);
            cap.oap.inclusive = true;
            if !bckend_word(cap.count1, cap.nchar == b'E' as i32, false) {
                clearopbeep(&mut cap.oap);
            }
        }
        CTRL_G => {
            cursor_pos_info(None);
        }
        c if c == b'i' as i32 => {
            nv_gi_cmd(cap);
        }
        c if c == b'I' as i32 => {
            beginline(0);
            if !checkclearopq(&mut cap.oap) {
                invoke_edit(cap, 0, b'g' as i32, 0);
            }
        }
        c if c == b'f' as i32 || c == b'F' as i32 => {
            nv_gotofile(cap);
        }
        c if c == b'\'' as i32 => {
            cap.arg = 1;
            nv_gomark(cap);
        }
        c if c == b'`' as i32 => {
            nv_gomark(cap);
        }
        c if c == b's' as i32 => {
            do_sleep(i64::from(cap.count1) * 1000, false);
        }
        c if c == b'a' as i32 => {
            do_ascii(&mut crate::ex_docmd::Exarg::new());
        }
        c if c == b'8' as i32 => {
            if cap.count0 == 8 {
                utf_find_illegal();
            } else {
                show_utf8();
            }
        }
        c if c == b'<' as i32 => {
            show_sb_text();
        }
        c if c == b'g' as i32 => {
            cap.arg = 0;
            nv_goto(cap);
        }
        c if c == b'q' as i32 || c == b'w' as i32 => {
            cap.oap.cursor_start = curwin().w_cursor.get();
            nv_operator(cap);
        }
        c if c == b'~' as i32
            || c == b'u' as i32
            || c == b'U' as i32
            || c == b'?' as i32
            || c == b'@' as i32 =>
        {
            nv_operator(cap);
        }
        c if c == b'd' as i32 || c == b'D' as i32 => {
            nv_gd(&mut cap.oap, cap.nchar, cap.count0);
        }
        K_LEFTMOUSE => {
            if do_mouse(Some(&mut cap.oap), cap.nchar, BACKWARD, cap.count1, false) {
                stuffchar_readbuff(CTRL_RSB_CONST);
                exec_stuffed(Some(cap));
            }
        }
        K_MIDDLEMOUSE | K_MIDDLEDRAG | K_MIDDLERELEASE | K_LEFTDRAG | K_LEFTRELEASE
        | K_MOUSEMOVE | K_RIGHTMOUSE | K_RIGHTDRAG | K_RIGHTRELEASE | K_X1MOUSE | K_X1DRAG
        | K_X1RELEASE | K_X2MOUSE | K_X2DRAG | K_X2RELEASE => {
            input_state().mod_mask.set(MOD_MASK_CTRL);
            do_mouse(Some(&mut cap.oap), cap.nchar, BACKWARD, cap.count1, false);
        }
        K_IGNORE => {}
        c if c == b'p' as i32 || c == b'P' as i32 => {
            nv_put(cap);
        }
        c if c == b'o' as i32 => {
            cap.oap.inclusive = false;
            goto_byte(cap.count0);
        }
        c if c == b',' as i32 => {
            nv_pcmark(cap);
        }
        c if c == b';' as i32 => {
            cap.count1 = -cap.count1;
            nv_pcmark(cap);
        }
        c if c == b't' as i32 => {
            if !checkclearop(&mut cap.oap) {
                goto_tabpage(cap.count0);
            }
        }
        c if c == b'T' as i32 => {
            if !checkclearop(&mut cap.oap) {
                goto_tabpage(-cap.count1);
            }
        }
        TAB => {
            if !checkclearop(&mut cap.oap) && !goto_tabpage_lastused() {
                clearopbeep(&mut cap.oap);
            }
        }
        c if c == b'+' as i32 || c == b'-' as i32 => {
            if !checkclearopq(&mut cap.oap) {
                undo_time(
                    if cap.nchar == b'-' as i32 {
                        -cap.count1
                    } else {
                        cap.count1
                    },
                    false,
                    false,
                    false,
                );
            }
        }
        _ => {
            clearopbeep(&mut cap.oap);
        }
    }
}

fn n_opencmd(cap: &mut Cmdarg) {
    if checkclearopq(&mut cap.oap) {
        return;
    }

    let mut cur_lnum = curwin().w_cursor.get().lnum;
    if cap.cmdchar == b'O' as i32 {
        has_folding(&curwin(), cur_lnum, Some(&mut cur_lnum), None);
    } else {
        has_folding(&curwin(), cur_lnum, None, Some(&mut cur_lnum));
    }
    curwin().w_cursor.set_lnum(cur_lnum);
    curbuf()
        .b_last_changedtick_i
        .set(buf_get_changedtick(&curbuf()));
    if u_save(
        curwin().w_cursor.get().lnum - i32::from(cap.cmdchar == b'O' as i32),
        curwin().w_cursor.get().lnum + i32::from(cap.cmdchar == b'o' as i32),
    ) && open_line(
        if cap.cmdchar == b'O' as i32 {
            BACKWARD
        } else {
            FORWARD
        },
        if has_format_option(K_FO_OPEN_COMS) {
            OPENLINE_DO_COM
        } else {
            0
        },
        0,
        None,
    ) {
        if win_cursorline_standout(&curwin()) {
            curwin().w_valid.set(curwin().w_valid.get() & (!VALID_CROW));
        }
        invoke_edit(cap, 0, cap.cmdchar, 1);
    }
}

fn nv_dot(cap: &mut Cmdarg) {
    if checkclearopq(&mut cap.oap) {
        return;
    }

    if !start_redo(
        cap.count0,
        edit_state().restart_edit.get() != 0 && edit_state().ins_global.moved.get() == K_INS_NONE,
    ) {
        clearopbeep(&mut cap.oap);
        return;
    }
    exec_stuffed(Some(cap));
}

fn nv_redo_or_register(cap: &mut Cmdarg) {
    if edit_state().visual_global.select.get() && edit_state().visual_global.active.get() {
        input_state()
            .no_mapping
            .set(input_state().no_mapping.get() + (1));
        let mut reg = plain_vgetc();
        langmap_adjust(&mut reg, true);
        input_state()
            .no_mapping
            .set(input_state().no_mapping.get() - (1));

        if reg == b'"' as i32 {
            reg = 0;
        }

        edit_state()
            .visual_global
            .select_reg
            .set(if valid_yank_reg(reg, true) { reg } else { 0 });
        return;
    }

    if checkclearopq(&mut cap.oap) {
        return;
    }

    u_redo(cap.count1);
    curwin().w_set_curswant.set(true);
}

fn nv_undo_fn(cap: &mut Cmdarg) {
    if cap.oap.op_type == OP_UPPER || edit_state().visual_global.active.get() {
        cap.cmdchar = b'g' as i32;
        cap.nchar = b'U' as i32;
        nv_operator(cap);
        return;
    }

    if checkclearopq(&mut cap.oap) {
        return;
    }

    u_undoline();
    curwin().w_set_curswant.set(true);
}

fn nv_tilde(cap: &mut Cmdarg) {
    if !opt_vars().p_to.get()
        && !edit_state().visual_global.active.get()
        && cap.oap.op_type != OP_TILDE
    {
        if bt_prompt(Some(&crate::globals::curbuf())) && !prompt_curpos_editable() {
            clearopbeep(&mut cap.oap);
            return;
        }
        n_swapchar(cap);
    } else {
        nv_operator(cap);
    }
}

fn nv_operator(cap: &mut Cmdarg) {
    let op_type = get_op_type(cap.cmdchar, cap.nchar);

    if bt_prompt(Some(&crate::globals::curbuf()))
        && op_is_change(op_type)
        && !prompt_curpos_editable()
    {
        clearopbeep(&mut cap.oap);
        return;
    }

    if op_type == cap.oap.op_type {
        nv_lineop(cap);
    } else if !checkclearop(&mut cap.oap) {
        cap.oap.start = curwin().w_cursor.get();
        cap.oap.op_type = op_type;
        set_op_var(op_type);
    }
}

fn set_op_var(optype: i32) {
    if optype == OP_NOP {
        set_vim_var_string(VV_OP, None, 0);
    } else {
        let opchar0 = get_op_char(optype);
        assert!((0..=u8::MAX as i32).contains(&opchar0));
        let opchar1 = get_extra_op_char(optype);
        assert!((0..=u8::MAX as i32).contains(&opchar1));
        let opchars: [u8; 3] = [opchar0 as u8, opchar1 as u8, 0];
        set_vim_var_string(VV_OP, Some(crate::memory::bytes_as_cstr(&opchars)), 2);
    }
}

fn nv_lineop(cap: &mut Cmdarg) {
    cap.oap.motion_type = MT_LINE_WISE;
    if !cursor_down(cap.count1 - 1, cap.oap.op_type == OP_NOP) {
        clearopbeep(&mut cap.oap);
    } else if (cap.oap.op_type == OP_DELETE
        && cap.oap.motion_force != b'v' as i32
        && cap.oap.motion_force != CTRL_V_CONST)
        || cap.oap.op_type == OP_LSHIFT
        || cap.oap.op_type == OP_RSHIFT
    {
        beginline(BL_SOL | BL_FIX);
    } else if cap.oap.op_type != OP_YANK {
        beginline(BL_WHITE | BL_FIX);
    }
}

fn nv_home(cap: &mut Cmdarg) {
    if (input_state().mod_mask.get() & MOD_MASK_CTRL) != 0 {
        nv_goto(cap);
    } else {
        cap.count0 = 1;
        nv_pipe(cap);
    }
    edit_state().ins_at_eol.set(false);
}

fn nv_pipe(cap: &mut Cmdarg) {
    cap.oap.motion_type = MT_CHAR_WISE;
    cap.oap.inclusive = false;
    curwin().w_cursor.set_col(0);
    curwin().w_cursor.set_coladd(0);
    if cap.count0 > 0 {
        coladvance(&curwin(), cap.count0 - 1);
        curwin().w_curswant.set(cap.count0 - 1);
    } else {
        curwin().w_curswant.set(0);
    }
    curwin().w_set_curswant.set(false);
    adjust_skipcol();
}

fn nv_bck_word(cap: &mut Cmdarg) {
    cap.oap.motion_type = MT_CHAR_WISE;
    cap.oap.inclusive = false;
    curwin().w_set_curswant.set(true);
    if !bck_word(cap.count1, cap.arg != 0, false) {
        clearopbeep(&mut cap.oap);
    } else if (opt_vars().fdo_flags.get() & K_OPT_FDO_FLAG_HOR) != 0
        && input_state().key_typed.get()
        && cap.oap.op_type == OP_NOP
    {
        fold_open_cursor();
    }
}

fn nv_wordcmd(cap: &mut Cmdarg) {
    let mut word_end = cap.cmdchar == b'e' as i32 || cap.cmdchar == b'E' as i32;
    let mut flag = false;
    let startpos = curwin().w_cursor.get();

    cap.oap.inclusive = word_end;

    if !word_end && cap.oap.op_type == OP_CHANGE {
        let n = gchar_cursor();
        if n != NUL as i32 && !ascii_iswhite(n) {
            if crate::strings::vim_haschr(&opt_vars().p_cpo.as_cstr(), K_CPO_CHANGEW) {
                cap.oap.inclusive = true;
                word_end = true;
            }
            flag = true;
        }
    }

    cap.oap.motion_type = MT_CHAR_WISE;
    curwin().w_set_curswant.set(true);
    let n = if word_end {
        end_word(cap.count1, cap.arg != 0, flag, false)
    } else {
        fwd_word(cap.count1, cap.arg != 0, cap.oap.op_type != OP_NOP)
    };

    if lt(startpos, curwin().w_cursor.get()) {
        adjust_cursor(&mut cap.oap);
    }

    if !n && cap.oap.op_type == OP_NOP {
        clearopbeep(&mut cap.oap);
    } else {
        adjust_for_sel(cap);
        if (opt_vars().fdo_flags.get() & K_OPT_FDO_FLAG_HOR) != 0
            && input_state().key_typed.get()
            && cap.oap.op_type == OP_NOP
        {
            fold_open_cursor();
        }
    }
}

fn adjust_cursor(oap: &mut Oparg) {
    if curwin().w_cursor.get().col > 0
        && gchar_cursor() == NUL as i32
        && (!edit_state().visual_global.active.get() || opt_vars().p_sel.first_byte() == b'o')
        && !virtual_active(&curwin())
        && (get_ve_flags(&curwin()) & K_OPT_VE_FLAG_ONEMORE) == 0
    {
        curwin().w_cursor.sub_col(1);
        mb_adjust_cursor();
        oap.inclusive = true;
    }
}

fn nv_beginline(cap: &mut Cmdarg) {
    cap.oap.motion_type = MT_CHAR_WISE;
    cap.oap.inclusive = false;
    beginline(cap.arg);
    if (opt_vars().fdo_flags.get() & K_OPT_FDO_FLAG_HOR) != 0
        && input_state().key_typed.get()
        && cap.oap.op_type == OP_NOP
    {
        fold_open_cursor();
    }
    edit_state().ins_at_eol.set(false);
}

fn adjust_for_sel(cap: &mut Cmdarg) {
    if edit_state().visual_global.active.get()
        && cap.oap.inclusive
        && opt_vars().p_sel.first_byte() == b'e'
        && gchar_cursor() != NUL as i32
        && lt(
            edit_state().visual_global.start.get(),
            curwin().w_cursor.get(),
        )
    {
        inc_cursor();
        cap.oap.inclusive = false;
        edit_state().visual_global.select_exclu_adj.set(true);
    }
}

pub fn unadjust_for_sel() -> bool {
    if opt_vars().p_sel.first_byte() == b'e'
        && !equalpos(
            edit_state().visual_global.start.get(),
            curwin().w_cursor.get(),
        )
    {
        if lt(
            edit_state().visual_global.start.get(),
            curwin().w_cursor.get(),
        ) {
            let mut cursor = curwin().w_cursor.get();
            let rc = unadjust_for_sel_inner(&mut cursor);
            curwin().w_cursor.set(cursor);
            return rc;
        }
        let mut start = edit_state().visual_global.start.get();
        let rc = unadjust_for_sel_inner(&mut start);
        edit_state().visual_global.start.set(start);
        return rc;
    }
    false
}

pub fn unadjust_for_sel_inner(pp: &mut CursorPos) -> bool {
    edit_state().visual_global.select_exclu_adj.set(false);

    if pp.coladd > 0 {
        pp.coladd -= 1;
    } else if pp.col > 0 {
        pp.col -= 1;
        mark_mb_adjustpos(&curbuf(), pp);
        if virtual_active(&curwin()) {
            let mut cs: Colnr = 0;
            let mut ce: Colnr = 0;
            getvcol(&curwin(), pp, Some(&mut cs), None, Some(&mut ce), 0);
            pp.coladd = ce - cs;
        }
    } else if pp.lnum > 1 {
        pp.lnum -= 1;
        pp.col = ml_get_len(pp.lnum);
        return true;
    }

    false
}

fn nv_select(cap: &mut Cmdarg) {
    if edit_state().visual_global.active.get() {
        edit_state().visual_global.select.set(true);
        edit_state().visual_global.select_reg.set(0);
    } else if edit_state().visual_global.reselect.get() != 0 {
        cap.nchar = b'v' as i32;
        cap.arg = 1;
        nv_g_cmd(cap);
    }
}

fn nv_goto(cap: &mut Cmdarg) {
    let mut lnum = if cap.arg != 0 {
        curbuf().b_ml.ml_line_count.get()
    } else {
        1
    };
    cap.oap.motion_type = MT_LINE_WISE;
    setpcmark();

    if cap.count0 != 0 {
        lnum = cap.count0;
    }
    lnum = lnum.max(1).min(curbuf().b_ml.ml_line_count.get());
    curwin().w_cursor.set_lnum(lnum);
    beginline(BL_SOL | BL_FIX);
    if (opt_vars().fdo_flags.get() & K_OPT_FDO_FLAG_JUMP) != 0
        && input_state().key_typed.get()
        && cap.oap.op_type == OP_NOP
    {
        fold_open_cursor();
    }
}

fn nv_normal(cap: &mut Cmdarg) {
    if cap.nchar == CTRL_N || cap.nchar == CTRL_G {
        clearop(&mut cap.oap);
        if edit_state().restart_edit.get() != 0 && cmdline_state().mode_displayed.get() {
            cmdline_state().clear_cmdline.set(true);
        }
        edit_state().restart_edit.set(0);
        if edit_state().visual_global.active.get() {
            end_visual_mode();
            redraw_curbuf_later(UPD_INVERTED);
        }
    } else {
        clearopbeep(&mut cap.oap);
    }
}

fn nv_esc(cap: &mut Cmdarg) {
    let no_reason =
        cap.oap.op_type == OP_NOP && cap.opcount == 0 && cap.count0 == 0 && cap.oap.regname == 0;
    let cmdwin_cancel = cap.arg != 0 && bt_cmdwin(workspace_state().curbuf.get().opt());

    if cmdwin_cancel {
        cmdwin_do_action(c"cancel");
    } else if cap.arg != 0 {
        if edit_state().restart_edit.get() == 0
            && !edit_state().visual_global.active.get()
            && no_reason
        {
            if any_buf_is_changed() {
                crate::message::smsg!(
                    0,
                    tr(c"Type  :qa!  and press <Enter> to abandon all changes and exit %s"),
                    crate::branding::DISPLAY_NAME.as_bytes(),
                );
            } else {
                crate::message::smsg!(
                    0,
                    tr(c"Type  :qa  and press <Enter> to exit %s"),
                    crate::branding::DISPLAY_NAME.as_bytes(),
                );
            }
        }

        if edit_state().restart_edit.get() != 0 {
            cmdline_state().redraw_mode.set(true);
        }

        edit_state().restart_edit.set(0);
    }

    if edit_state().visual_global.active.get() {
        end_visual_mode();
        check_cursor_col(&curwin());
        curwin().w_set_curswant.set(true);
        redraw_curbuf_later(UPD_INVERTED);
    } else if no_reason && !cmdwin_cancel {
        vim_beep(K_OPT_BO_FLAG_ESC);
    }
    clearop(&mut cap.oap);
}

pub fn set_cursor_for_append_to_line() {
    curwin().w_set_curswant.set(true);
    if get_ve_flags(&curwin()) == K_OPT_VE_FLAG_ALL {
        let save_state = edit_state().state_global.get();
        edit_state().state_global.set(MODE_INSERT);
        coladvance(&curwin(), MAXCOL);
        edit_state().state_global.set(save_state);
    } else {
        curwin()
            .w_cursor
            .add_col(crate::cursor::get_cursor_pos_slice().len() as Colnr);
    }
}

fn nv_edit(cap: &mut Cmdarg) {
    if cap.cmdchar == K_INS || cap.cmdchar == K_KINS {
        cap.cmdchar = b'i' as i32;
    }

    if edit_state().visual_global.active.get()
        && (cap.cmdchar == b'A' as i32 || cap.cmdchar == b'I' as i32)
    {
        v_visop(cap);
    } else if (cap.cmdchar == b'a' as i32 || cap.cmdchar == b'i' as i32)
        && (cap.oap.op_type != OP_NOP || edit_state().visual_global.active.get())
    {
        nv_object(cap);
    } else if !curbuf().b_p_ma.get() && curbuf().terminal.get().is_null() {
        emsg(tr(E_MODIFIABLE));
        clearop(&mut cap.oap);
    } else if !checkclearopq(&mut cap.oap) {
        match cap.cmdchar {
            c if c == b'A' as i32 => {
                set_cursor_for_append_to_line();
            }
            c if c == b'I' as i32 => {
                beginline(BL_WHITE);
            }
            c if c == b'a' as i32 => {
                if virtual_active(&curwin())
                    && (curwin().w_cursor.get().coladd > 0
                        || crate::cursor::get_cursor_pos_slice()
                            .first()
                            .is_none_or(|&b| b == b'\t'))
                {
                    curwin().w_cursor.add_coladd(1);
                } else if !crate::cursor::get_cursor_pos_slice().is_empty() {
                    inc_cursor();
                }
            }
            _ => {}
        }

        if curwin().w_cursor.get().coladd != 0 && cap.cmdchar != b'A' as i32 {
            let save_state = edit_state().state_global.get();
            edit_state().state_global.set(MODE_INSERT);
            coladvance(&curwin(), getviscol());
            edit_state().state_global.set(save_state);
        }

        invoke_edit(cap, 0, cap.cmdchar, 0);
    }
}

fn invoke_edit(cap: &mut Cmdarg, repl: i32, cmd: i32, startln: i32) {
    let restart_edit_save = if repl != 0 || !stuff_empty() {
        edit_state().restart_edit.get()
    } else {
        0
    };

    edit_state().restart_edit.set(0);

    if cap.cmdchar != b'O' as i32 && cap.cmdchar != b'o' as i32 {
        curbuf()
            .b_last_changedtick_i
            .set(buf_get_changedtick(&curbuf()));
    }
    let mut session: InsSession = atom_ins_start(cmd, i64::from(cap.count1), K_VINS_NONE, false);
    let busy = edit(cmd, startln != 0, cap.count1);
    if busy {
        cap.retval |= CA_COMMAND_BUSY;
    }

    if edit_state().restart_edit.get() == 0 {
        edit_state().restart_edit.set(restart_edit_save);
    }

    atom_ins_end(&mut session, busy);
}

fn nv_object(cap: &mut Cmdarg) {
    let include = cap.cmdchar != b'i' as i32;
    let mps_save = curbuf()
        .b_p_mps
        .replace(OptString::from_cstr(c"(:),{:},[:],<:>"));

    let flag = match cap.nchar {
        c if c == b'w' as i32 => current_word(&mut cap.oap, cap.count1, include, false),
        c if c == b'W' as i32 => current_word(&mut cap.oap, cap.count1, include, true),
        c if c == b'b' as i32 || c == b'(' as i32 || c == b')' as i32 => {
            current_block(&mut cap.oap, cap.count1, include, b'(' as i32, b')' as i32)
        }
        c if c == b'B' as i32 || c == b'{' as i32 || c == b'}' as i32 => {
            current_block(&mut cap.oap, cap.count1, include, b'{' as i32, b'}' as i32)
        }
        c if c == b'[' as i32 || c == b']' as i32 => {
            current_block(&mut cap.oap, cap.count1, include, b'[' as i32, b']' as i32)
        }
        c if c == b'<' as i32 || c == b'>' as i32 => {
            current_block(&mut cap.oap, cap.count1, include, b'<' as i32, b'>' as i32)
        }
        c if c == b't' as i32 => {
            cap.retval |= CA_NO_ADJ_OP_END;
            current_tagblock(&mut cap.oap, cap.count1, include)
        }
        c if c == b'p' as i32 => current_par(&mut cap.oap, cap.count1, include, b'p' as i32),
        c if c == b'l' as i32 => current_line(&mut cap.oap, include),
        c if c == b's' as i32 => current_sent(&mut cap.oap, cap.count1, include),
        c if c == b'"' as i32 || c == b'\'' as i32 || c == b'`' as i32 => {
            current_quote(&mut cap.oap, cap.count1, include, cap.nchar)
        }
        _ => false,
    };

    curbuf().b_p_mps.set(mps_save);
    if !flag {
        clearopbeep(&mut cap.oap);
    }
    adjust_cursor_col();
    curwin().w_set_curswant.set(true);
}

fn nv_q(cap: &mut Cmdarg) {
    if cap.oap.op_type == OP_FORMAT {
        cap.cmdchar = b'g' as i32;
        cap.nchar = b'q' as i32;
        nv_operator(cap);
        return;
    }

    if checkclearop(&mut cap.oap) {
        return;
    }

    if cap.nchar == b'=' as i32 && cap.count0 > 2 {
        clearopbeep(&mut cap.oap);
    } else if cap.nchar == b'=' as i32 {
        mc_follow_set(if cap.count0 == 0 {
            K_NONE
        } else if cap.count0 == 1 {
            K_TRUE
        } else {
            K_FALSE
        });
    } else if cap.nchar == b':' as i32 || cap.nchar == b'/' as i32 || cap.nchar == b'?' as i32 {
        if !cmdline_state().cmdwin_buf.get().is_null() {
            emsg(tr(E_CMDLINE_WINDOW_ALREADY_OPEN));
            return;
        }
        if cap.nchar == b':' as i32 && cap.count0 > 0 {
            do_cmdline_cmd(b"exmode");
            return;
        }
        let insert_range = edit_state().visual_global.active.get() && cap.nchar == b':' as i32;
        let fc: [u8; 2] = [cap.nchar as u8, 0];
        let mut tv_args: [TypVal; 4] = [
            TypVal {
                v_lock: 0,
                value: TvValue::from_cstr(crate::memory::bytes_as_cstr(&fc)),
            },
            TypVal {
                v_lock: 0,
                value: TvValue::from_cstr(if insert_range { c"'<,'>" } else { c"" }),
            },
            TypVal {
                v_lock: 0,
                value: TvValue::Number(if insert_range { 5 } else { 1 }),
            },
            TypVal {
                v_lock: 0,
                value: crate::eval::typval::TvValue::Unknown,
            },
        ];
        nlua_call_typval(c"vim._core.cmdwin", c"open", &mut tv_args, None);
    } else if input_state().reg_executing.get() == 0 && !do_record(cap.nchar) {
        clearopbeep(&mut cap.oap);
    }
}

fn nv_at(cap: &mut Cmdarg) {
    if checkclearop(&mut cap.oap) {
        return;
    }
    if cap.nchar == b'=' as i32 && get_expr_register() == NUL as i32 {
        return;
    }
    atom_macro_start(cap.nchar);
    while {
        let prev = cap.count1;
        cap.count1 -= 1;
        prev != 0 && !input_state().got_int.get()
    } {
        if !do_execreg(cap.nchar, false, false, false) {
            clearopbeep(&mut cap.oap);
            break;
        }
        line_breakcheck();
    }
}

fn nv_halfpage(cap: &mut Cmdarg) {
    if !checkclearop(&mut cap.oap) {
        pagescroll(
            if cap.cmdchar == CTRL_D_CONST {
                FORWARD
            } else {
                BACKWARD
            },
            cap.count0,
            true,
        );
    }
}

fn nv_join(cap: &mut Cmdarg) {
    if edit_state().visual_global.active.get() {
        nv_operator(cap);
        return;
    }

    if checkclearop(&mut cap.oap) {
        return;
    }

    cap.count0 = cap.count0.max(2);

    if curwin().w_cursor.get().lnum + cap.count0 - 1 > curbuf().b_ml.ml_line_count.get() {
        if cap.count0 <= 2 {
            clearopbeep(&mut cap.oap);
            return;
        }
        cap.count0 = curbuf().b_ml.ml_line_count.get() - curwin().w_cursor.get().lnum + 1;
    }

    prep_redo_cmd(cap);
    do_join(
        cap.count0 as usize,
        cap.nchar == NUL as i32,
        true,
        true,
        true,
    );
}

fn nv_put(cap: &mut Cmdarg) {
    nv_put_opt(cap, false);
}

fn nv_put_opt(cap: &mut Cmdarg, fix_indent: bool) {
    let mut savereg: Option<Yankreg> = None;
    let mut empty = false;
    let mut was_visual = false;
    let mut dir: i32;
    let mut flags: i32 = 0;
    let save_fen = curwin().w_onebuf_opt.wo_fen.get();

    if cap.oap.op_type != OP_NOP {
        if cap.oap.op_type == OP_DELETE && cap.cmdchar == b'p' as i32 {
            atom_capture_op(cap, false);
            clearop(&mut cap.oap);
            assert!(cap.opcount >= 0);
            nv_diffgetput(true, cap.opcount as usize);
        } else {
            clearopbeep(&mut cap.oap);
        }
        return;
    }

    if bt_prompt(Some(&crate::globals::curbuf())) && !prompt_curpos_editable() {
        if curwin().w_cursor.get().lnum == curbuf().b_prompt_start.mark.get().lnum {
            curwin()
                .w_cursor
                .set_col(curbuf().b_prompt_start.mark.get().col);
            cap.cmdchar = b'P' as i32;
        } else {
            clearopbeep(&mut cap.oap);
            return;
        }
    }

    if fix_indent {
        dir = if cap.cmdchar == b']' as i32 && cap.nchar == b'p' as i32 {
            FORWARD
        } else {
            BACKWARD
        };
        flags |= PUT_FIXINDENT;
    } else {
        dir = if cap.cmdchar == b'P' as i32
            || ((cap.cmdchar == b'g' as i32 || cap.cmdchar == b'z' as i32)
                && cap.nchar == b'P' as i32)
        {
            BACKWARD
        } else {
            FORWARD
        };
    }
    let mut vatom_prepped = false;
    if edit_state().visual_global.active.get() {
        let mut spec = CmdSpec::new();
        spec.regname = cap.oap.regname;
        spec.count = i64::from(cap.count0);
        spec.cmd = cap.cmdchar;
        spec.cmd2 = cap.nchar;
        vatom_prepped = atom_visual_end(spec, true);
    }
    if !vatom_prepped {
        prep_redo_cmd(cap);
    }
    if cap.cmdchar == b'g' as i32 {
        flags |= PUT_CURSEND;
    } else if cap.cmdchar == b'z' as i32 {
        flags |= PUT_BLOCK_INNER;
    }

    if edit_state().visual_global.active.get() {
        was_visual = true;
        let regname = cap.oap.regname;
        let keep_registers = cap.cmdchar == b'P' as i32;
        let clipoverwrite = (regname == b'+' as i32 || regname == b'*' as i32)
            && (opt_vars().cb_flags.get()
                & (K_OPT_CB_FLAG_UNNAMED_CONST | K_OPT_CB_FLAG_UNNAMEDPLUS_CONST))
                != 0;
        if regname == 0
            || regname == b'"' as i32
            || clipoverwrite
            || ascii_isdigit(regname)
            || regname == b'-' as i32
        {
            savereg = Some(copy_register(regname));
        }

        curwin().w_onebuf_opt.wo_fen.set(false);

        if !edit_state().visual_global.active.get()
            || edit_state().visual_global.mode.get() == b'V' as i32
            || regname != b'.' as i32
        {
            cap.cmdchar = b'd' as i32;
            cap.nchar = NUL as i32;
            cap.oap.regname = if keep_registers {
                b'_' as i32
            } else {
                NUL as i32
            };
            msg_state()
                .msg_silent
                .set(msg_state().msg_silent.get() + (1));
            atom_suppress(true);
            nv_operator(cap);
            do_pending_operator(cap, 0, false);
            atom_suppress(false);
            empty = (curbuf().b_ml.ml_flags.get() & ML_EMPTY) != 0;
            msg_state()
                .msg_silent
                .set(msg_state().msg_silent.get() - (1));

            cap.oap.regname = regname;
        }

        if edit_state().visual_global.mode.get() == b'V' as i32 {
            flags |= PUT_LINE;
        } else if edit_state().visual_global.mode.get() == b'v' as i32 {
            flags |= PUT_LINE_SPLIT;
        }
        if edit_state().visual_global.mode.get() == CTRL_V_CONST && dir == FORWARD {
            flags |= PUT_LINE_FORWARD;
        }
        dir = BACKWARD;
        if (edit_state().visual_global.mode.get() != b'V' as i32
            && curwin().w_cursor.get().col < curbuf().b_op_start.get().col)
            || (edit_state().visual_global.mode.get() == b'V' as i32
                && curwin().w_cursor.get().lnum < curbuf().b_op_start.get().lnum)
        {
            dir = FORWARD;
        }
        edit_state().visual_global.active.set(true);
    }
    do_put(
        cap.oap.regname,
        savereg.as_ref().map(crate::register::PutReg::Ref),
        dir,
        cap.count1,
        flags,
    );
    drop(savereg);

    if was_visual {
        if save_fen {
            curwin().w_onebuf_opt.wo_fen.set(true);
        }
        curbuf().b_visual.vi_start.set(curbuf().b_op_start.get());
        curbuf().b_visual.vi_end.set(curbuf().b_op_end.get());
        if opt_vars().p_sel.first_byte() == b'e' {
            curbuf().b_visual.vi_end.update_mut(inc);
        }
    }

    if empty && crate::memline::ml_get_slice(curbuf().b_ml.ml_line_count.get()).is_empty() {
        ml_delete_flags(curbuf().b_ml.ml_line_count.get(), ML_DEL_MESSAGE);
        deleted_lines(curbuf().b_ml.ml_line_count.get() + 1, 1);

        if curwin().w_cursor.get().lnum > curbuf().b_ml.ml_line_count.get() {
            curwin()
                .w_cursor
                .set_lnum(curbuf().b_ml.ml_line_count.get());
            coladvance(&curwin(), MAXCOL);
        }
    }
    auto_format(false, true);
}

fn nv_open(cap: &mut Cmdarg) {
    if cap.oap.op_type == OP_DELETE && cap.cmdchar == b'o' as i32 {
        atom_capture_op(cap, false);
        clearop(&mut cap.oap);
        assert!(cap.opcount >= 0);
        nv_diffgetput(false, cap.opcount as usize);
    } else if edit_state().visual_global.active.get() {
        v_swap_corners(cap.cmdchar);
    } else if bt_prompt(Some(&crate::globals::curbuf()))
        && curwin().w_cursor.get().lnum < curbuf().b_prompt_start.mark.get().lnum
    {
        clearopbeep(&mut cap.oap);
    } else {
        n_opencmd(cap);
    }
}

fn nv_paste(cap: &mut Cmdarg) {
    paste_repeat(cap.count1);
}

fn nv_event(cap: &mut Cmdarg) {
    exc_state().may_garbage_collect.set(false);
    let may_restart = edit_state().restart_edit.get() != 0
        || edit_state().visual_global.restart_select.get() != 0;
    state_handle_k_event(false);
    edit_state().finish_op.set(false);
    if may_restart {
        cap.retval |= CA_COMMAND_BUSY;
    }
}

pub fn normal_cmd(oap: &mut Oparg, toplevel: bool) {
    let mut s = NormalState::new();
    normal_state_init(&mut s);
    s.toplevel = toplevel;
    s.ca.oap = *oap;
    normal_prepare(&mut s);
    normal_execute(&mut s, safe_vgetc());
    *oap = s.ca.oap;
}

pub fn exec_stuffed(mut cap: Option<&mut Cmdarg>) {
    if let Some(ref cap) = cap {
        atom_stuff_start(cap);
        edit_state().opcount.set(0); // Stuffed keys hold the count: 2"ax => 2dl, not 4dl.
    }
    if text_locked() || curbuf_locked() {
        return;
    }
    let mut oa = Oparg::new();
    let oap = if let Some(ref mut cap) = cap {
        &mut cap.oap
    } else {
        &mut oa
    };
    edit_state().finish_op.set(false);
    while !stuff_empty() && !input_state().got_int.get() {
        update_topline_cursor();
        normal_cmd(&mut *oap, true);
    }
    edit_state().finish_op.set(false);
    if let Some(ref mut cap) = cap
        && edit_state().restart_edit.get() != 0
    {
        cap.retval |= CA_COMMAND_BUSY;
    }
}

/// Runs the stuffed keys like `exec_stuffed(None)`, from any mode, and then restores the state of
/// the caller as `:normal` does: its mode, pending operator and `i_CTRL-O` Insert restart, which
/// the keys run without, and its message scrolling. A restart that the keys request for a terminal
/// buffer under `:normal` is left for `:normal` to restore.
pub fn exec_stuffed_nested() {
    let es = edit_state();
    let ms = msg_state();
    let save_state = es.state_global.get();
    let save_finish_op = es.finish_op.get();
    let save_opcount = es.opcount.get();
    let save_motion_force = es.motion_force.get();
    let save_restart_edit = es.restart_edit.get();
    let save_force_restart_edit = es.force_restart_edit.get();
    let save_msg_scroll = ms.msg_scroll.get();
    let save_msg_didout = ms.msg_didout.get();

    es.restart_edit.set(0);
    es.force_restart_edit.set(false);
    ms.msg_scroll.set(0);

    exec_stuffed(None);

    ms.msg_scroll.set(save_msg_scroll);
    ms.msg_didout.set(ms.msg_didout.get() || save_msg_didout);
    if !es.force_restart_edit.get() {
        es.restart_edit.set(save_restart_edit);
        es.force_restart_edit.set(save_force_restart_edit);
    }
    es.finish_op.set(save_finish_op);
    es.opcount.set(save_opcount);
    es.motion_force.set(save_motion_force);
    es.state_global.set(save_state);

    setmouse();
    may_trigger_modechanged();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pos_helpers() {
        let mut p1 = CursorPos {
            lnum: 1,
            col: 5,
            coladd: 0,
        };
        let p2 = CursorPos {
            lnum: 2,
            col: 0,
            coladd: 0,
        };
        assert!(lt(p1, p2));
        assert!(!equalpos(p1, p2));
        clearpos(&mut p1);
        assert_eq!(p1.lnum, 0);
        assert_eq!(p1.col, 0);
        assert_eq!(p1.coladd, 0);
        assert!(ascii_iswhite(b' ' as i32));
        assert!(ascii_isdigit(b'5' as i32));
    }

    #[test]
    fn test_is_ident() {
        let line = b"int foo = 1; /* bar */ // baz";
        assert!(is_ident(line, 4));
        assert!(!is_ident(line, 16));
        assert!(!is_ident(line, 26));
    }

    #[test]
    fn showcmd_buf_and_visual_state_restore_work() {
        let _guard = crate::globals::TEST_GLOBAL_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        norm_st(|st| {
            let mut sc = st.showcmd_buf.get();
            sc[..3].copy_from_slice(b"di\0");
            st.showcmd_buf.set(sc);
        });
        assert_eq!(&showcmd_buf_bytes()[..3], b"di\0");
        showcmd_update_clear_state();
        assert!(!norm_st(|st| st.showcmd_is_clear.get()));

        norm_st(|st| st.old_showcmd_buf.set(st.showcmd_buf.get()));
        norm_st(|st| st.showcmd_buf.set([0; SHOWCMD_BUFLEN]));
        showcmd_update_clear_state();
        assert!(norm_st(|st| st.showcmd_is_clear.get()));
        norm_st(|st| st.showcmd_buf.set(st.old_showcmd_buf.get()));
        assert_eq!(&showcmd_buf_bytes()[..3], b"di\0");
        norm_st(|st| st.showcmd_buf.set([0; SHOWCMD_BUFLEN]));

        let edit = EditGlobalState::new();
        edit.visual_global.active.set(true);
        edit.visual_global.start.set_lnum(3);
        edit.visual_global.resel.vcol.set(8);
        let snap = edit.visual_global.clone();
        edit.visual_global.active.set(false);
        edit.visual_global.start.set_lnum(99);
        edit.visual_global.resel.vcol.set(42);
        edit.visual_global.restore_from(&snap);
        assert!(edit.visual_global.active.get());
        assert_eq!(edit.visual_global.start.get().lnum, 3);
        assert_eq!(edit.visual_global.resel.vcol.get(), 8);
    }
}
