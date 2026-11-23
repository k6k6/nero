//! Mouse input, clicking, dragging, and scrolling (`src/nvim/mouse.c`).
#![forbid(unsafe_code)]

use crate::buffer::{VALID_TOPLINE, VAR_FIXED, bt_prompt, bt_quickfix};
use crate::charset::{ascii_iswhite, vim_iswordc};
use crate::cursor::{Colnr, CursorPos, Linenr, coladvance, equalpos, lt, ltoreq, set_leftcol};
use crate::decoration::{decor_conceal_line, decor_virt_lines};
use crate::diff::diff_check_fill;
use crate::drawscreen::{
    DEFAULT_GRID_HANDLE, FR_LEAF, FR_ROW, UPD_INVERTED, UPD_VALID, VALID_BOTLINE,
    redraw_curbuf_later, redraw_later, redraw_statuslines, setcursor, update_screen,
};
use crate::eval::typval::{
    EvalFuncData, TvValue, TypVal, Varnumber, tv_clear, tv_dict_add_nr, tv_dict_alloc_ret,
};
use crate::eval::vars::{VV_LNUM, VV_VIRTNUM, get_vim_var_nr, set_vim_var_nr};
use crate::eval::{call_vim_function, eval_has_provider};
use crate::ex_docmd::{do_cmdline_cmd, tabpage_close, tabpage_close_other, tabpage_new};
use crate::fold::{close_fold, has_folding, open_fold};
use crate::globals::*;
use crate::grid::get_win_by_grid_handle;
use crate::input::{
    prep_redo, redo_append_char, safe_vgetc, stuff_readbuff, stuffchar_readbuff, stuffnum_readbuff,
    vpeekc, vungetc,
};
use crate::input_cmdatom::{CmdSpec, Cmdarg};
use crate::insert::{
    MOD_MASK_CTRL, MOD_MASK_SHIFT, set_can_cindent, start_arrow, undisplay_dollar,
};
use crate::keycodes::{
    K_LEFTDRAG, K_LEFTMOUSE, K_LEFTMOUSE_NM, K_LEFTRELEASE, K_LEFTRELEASE_NM, K_MIDDLEDRAG,
    K_MIDDLEMOUSE, K_MIDDLERELEASE, K_MOUSEDOWN, K_MOUSELEFT, K_MOUSEMOVE, K_MOUSERIGHT, K_MOUSEUP,
    K_RIGHTDRAG, K_RIGHTMOUSE, K_RIGHTRELEASE, K_X1DRAG, K_X1MOUSE, K_X1RELEASE, K_X2DRAG,
    K_X2MOUSE, K_X2RELEASE, get_mouse_button, key2termcap1,
};
use crate::mbyte::{UTF8LEN_TAB, mb_get_class, utf_cluster_info};
use crate::mcursor::mc_toggle;
use crate::memline::{gchar_pos, inc};
use crate::menu::show_popupmenu;
use crate::message::siemsg;
use crate::r#move::{check_topfill, pagescroll, scroll_redraw, win_col_off, win_col_off2};
use crate::normal::{
    clearop, clearopbeep, end_visual_mode, exec_stuffed, may_start_select, nv_scroll_line,
};
use crate::ops::OP_NOP;
use crate::option::get_scrolloff_value;
use crate::option_vars::*;
use crate::plines::{
    CSType, CharsizeArg, disp_vcol2vcol, getvcol, getvcols, init_charsize_arg, plines_win,
    plines_win_nofill, win_charsize, win_chartabsize, win_get_fill,
};
use crate::popupmenu::pum_visible;
use crate::register::{PUT_CURSEND, PUT_FIXINDENT, do_put, insert_reg, yank_register_mline};
use crate::search::{BACKWARD, FORWARD, findmatch};
use crate::state::{MODE_INSERT, MODE_NORMAL, REPLACE_FLAG, virtual_active};
use crate::statusline::stl_connected;
use crate::textformat::Oparg;
use crate::ui::{ui_check_mouse, ui_cursor_shape, ui_flush, ui_mouse_has};
use crate::ui_compositor::ui_comp_mouse_focus;
use crate::window::{
    VALID_BOTLINE_AP, WinInfoInfo, find_tabpage, global_stl_height, goto_tabpage, tabpage_index,
    tabpage_move, win_drag_status_line, win_drag_vsep_line, win_enter, win_fdccol_count, win_valid,
};
use std::ptr;

use crate::cmdexpand::CTRL_P;
use crate::drawline::{VALID_CROW, VALID_WROW};
use crate::eval::funcs::{MT_CHAR_WISE, MT_LINE_WISE};
use crate::ex_getln::{CTRL_G, CTRL_O, CTRL_R_CONST, CTRL_RSB_CONST, CTRL_T_CONST};
use crate::extmark::K_NONE;
use crate::insexpand::K_WIN_INFO;
use crate::regexp::CTRL_V_CONST;

pub const IN_UNKNOWN: i32 = 0;
pub const IN_BUFFER: i32 = 1;
pub const IN_STATUS_LINE: i32 = 2;
pub const IN_SEP_LINE: i32 = 4;
pub const IN_OTHER_WIN: i32 = 8;
pub const CURSOR_MOVED: i32 = 0x100;
pub const MOUSE_FOLD_CLOSE: i32 = 0x200;
pub const MOUSE_FOLD_OPEN: i32 = 0x400;
pub const MOUSE_WINBAR: i32 = 0x800;
pub const MOUSE_STATUSCOL: i32 = 0x1000;

pub const MOUSE_FOCUS: i32 = 0x01;
pub const MOUSE_MAY_VIS: i32 = 0x02;
pub const MOUSE_DID_MOVE: i32 = 0x04;
pub const MOUSE_SETPOS: i32 = 0x08;
pub const MOUSE_MAY_STOP_VIS: i32 = 0x10;
pub const MOUSE_RELEASED: i32 = 0x20;

pub const MOUSE_LEFT: i32 = 0x00;
pub const MOUSE_MIDDLE: i32 = 0x01;
pub const MOUSE_RIGHT: i32 = 0x02;
pub const MOUSE_RELEASE: i32 = 0x03;
pub const MOUSE_X1: i32 = 0x300;
pub const MOUSE_X2: i32 = 0x400;

pub const MSCR_DOWN: i32 = 0;
pub const MSCR_UP: i32 = 1;
pub const MSCR_LEFT: i32 = -1;
pub const MSCR_RIGHT: i32 = -2;

const MOD_MASK_ALT: i32 = 0x08;
const MOD_MASK_META: i32 = 0x10;
const MOD_MASK_2CLICK: i32 = 0x20;
const MOD_MASK_3CLICK: i32 = 0x40;
const MOD_MASK_4CLICK: i32 = 0x60;
const MOD_MASK_MULTI_CLICK: i32 = MOD_MASK_2CLICK | MOD_MASK_3CLICK | MOD_MASK_4CLICK;

pub(crate) const K_MOUSE_VISUAL: i32 = b'v' as i32;
const ZERO_POS: CursorPos = CursorPos {
    lnum: 0,
    col: 0,
    coladd: 0,
};

pub(crate) const K_STL_CLICK_DISABLED: i32 = 0;
pub(crate) const K_STL_CLICK_TAB_SWITCH: i32 = 1;
pub(crate) const K_STL_CLICK_TAB_CLOSE: i32 = 2;
pub(crate) const K_STL_CLICK_FUNC_RUN: i32 = 3;

#[derive(Clone)]
pub struct StlClickDefinition {
    pub type_: i32,
    pub tabnr: i32,
    pub func: Option<std::ffi::CString>,
}

impl StlClickDefinition {
    pub const fn new() -> Self {
        Self {
            type_: K_STL_CLICK_DISABLED,
            tabnr: 0,
            func: None,
        }
    }
}

impl Default for StlClickDefinition {
    fn default() -> Self {
        Self::new()
    }
}

struct MouseModuleState {
    orig_topline: std::cell::Cell<Linenr>,
    orig_topfill: std::cell::Cell<i32>,
    got_click: std::cell::Cell<bool>,
    dragwin: crate::globals::CloneCell<crate::globals::WinPtr>,
    in_tab_line: std::cell::Cell<bool>,
    orig_cursor: std::cell::Cell<CursorPos>,
    status_line_offset: std::cell::Cell<i32>,
    sep_line_offset: std::cell::Cell<i32>,
    on_status_line: std::cell::Cell<bool>,
    on_sep_line: std::cell::Cell<bool>,
    on_winbar: std::cell::Cell<bool>,
    on_statuscol: std::cell::Cell<bool>,
    prev_row: std::cell::Cell<i32>,
    prev_col: std::cell::Cell<i32>,
    did_drag: std::cell::Cell<i32>,
    mouse_past_bottom: std::cell::Cell<bool>,
    mouse_past_eol: std::cell::Cell<bool>,
}

impl MouseModuleState {
    const fn new() -> Self {
        Self {
            orig_topline: std::cell::Cell::new(0),
            orig_topfill: std::cell::Cell::new(0),
            got_click: std::cell::Cell::new(false),
            dragwin: crate::globals::CloneCell::new(crate::globals::WinPtr::NULL),
            in_tab_line: std::cell::Cell::new(false),
            orig_cursor: std::cell::Cell::new(CursorPos {
                lnum: 0,
                col: 0,
                coladd: 0,
            }),
            status_line_offset: std::cell::Cell::new(0),
            sep_line_offset: std::cell::Cell::new(0),
            on_status_line: std::cell::Cell::new(false),
            on_sep_line: std::cell::Cell::new(false),
            on_winbar: std::cell::Cell::new(false),
            on_statuscol: std::cell::Cell::new(false),
            prev_row: std::cell::Cell::new(-1),
            prev_col: std::cell::Cell::new(-1),
            did_drag: std::cell::Cell::new(0),
            mouse_past_bottom: std::cell::Cell::new(false),
            mouse_past_eol: std::cell::Cell::new(false),
        }
    }
}

std::thread_local! {
    static MOUSE_STATE: MouseModuleState = const { MouseModuleState::new() };
}

#[inline]
fn mouse_st<R>(f: impl FnOnce(&MouseModuleState) -> R) -> R {
    MOUSE_STATE.with(f)
}

/// Get class of a character for selection: same class means same word.
/// 0: blank
/// 1: punctuation groups
/// 2: normal word character
/// >2: multi-byte word character.
fn get_mouse_class(bytes: &[u8]) -> i32 {
    let first = bytes.first().copied().unwrap_or(0);
    if UTF8LEN_TAB[first as usize] > 1 {
        return mb_get_class(bytes);
    }

    let c = i32::from(first);
    if c == b' ' as i32 || c == b'\t' as i32 {
        return 0;
    }
    if vim_iswordc(c) {
        return 2;
    }

    if c != 0 && crate::strings::vim_haschr(c"-+*/%<>&|^!=", c) {
        return 1;
    }
    c
}

/// Move "pos" back to the start of the word it's in.
fn find_start_of_word(pos: &mut CursorPos) {
    let line_bytes = crate::memline::ml_get_slice(pos.lnum);
    let cclass = get_mouse_class(line_bytes.get(pos.col as usize..).unwrap_or(&[]));

    while pos.col > 0 {
        let mut col = pos.col - 1;
        col -= crate::mbyte::utf_head_off_slice(&line_bytes, col as usize);
        if get_mouse_class(line_bytes.get(col as usize..).unwrap_or(&[])) != cclass {
            break;
        }
        pos.col = col;
    }
}

/// Move "pos" forward to the end of the word it's in.
/// When 'selection' is "exclusive", the position is just after the word.
fn find_end_of_word(pos: &mut CursorPos) {
    let line_bytes = crate::memline::ml_get_slice(pos.lnum);
    if opt_vars().p_sel.first_byte() == b'e' && pos.col > 0 {
        pos.col -= 1;
        pos.col -= crate::mbyte::utf_head_off_slice(&line_bytes, pos.col as usize);
    }
    let cclass = get_mouse_class(line_bytes.get(pos.col as usize..).unwrap_or(&[]));
    while (pos.col as usize) < line_bytes.len() {
        let col = pos.col + crate::mbyte::utfc_slice2len(&line_bytes[pos.col as usize..]) as i32;
        if get_mouse_class(line_bytes.get(col as usize..).unwrap_or(&[])) != cclass {
            if opt_vars().p_sel.first_byte() == b'e' {
                pos.col = col;
            }
            break;
        }
        pos.col = col;
    }
}

/// Move the current tab to tab in same column as mouse or to end of the
/// tabline if there is no tab there.
fn move_tab_to_mouse() {
    let col = input_state()
        .mouse_col
        .get()
        .clamp(0, screen_state().columns_global.get() - 1) as usize; // A drag may leave the screen.
    let tabnr = screen_state().with_tab_page_click_defs(|defs| defs[col].tabnr);
    if tabnr <= 0 {
        tabpage_move(9999);
    } else if tabnr < tabpage_index(workspace_state().curtab.get().opt()) {
        tabpage_move(tabnr - 1);
    } else {
        tabpage_move(tabnr);
    }
}

/// Close the current or specified tab page.
fn mouse_tab_close(c1: i32) {
    let tp = if c1 == 999 {
        workspace_state().curtab.get().clone()
    } else {
        crate::globals::TabpagePtr::from(find_tabpage(c1))
    };
    if workspace_state().curtab.get() == tp {
        if !crate::globals::first_tabpage().tp_next.get().is_null() {
            tabpage_close(false);
        }
    } else if !tp.is_null() {
        tabpage_close_other(tp.borrow(), false);
    }
}

/// Call click definition function for column "col" in the "click_defs" array for button
/// "which_button".
fn call_click_def_func(click_defs: &[StlClickDefinition], col: i32, which_button: i32) {
    let clicks = if (input_state().mod_mask.get() & MOD_MASK_MULTI_CLICK) == MOD_MASK_4CLICK {
        4
    } else if (input_state().mod_mask.get() & MOD_MASK_MULTI_CLICK) == MOD_MASK_3CLICK {
        3
    } else if (input_state().mod_mask.get() & MOD_MASK_MULTI_CLICK) == MOD_MASK_2CLICK {
        2
    } else {
        1
    };

    let btn_str = if which_button == MOUSE_LEFT {
        c"l"
    } else if which_button == MOUSE_RIGHT {
        c"r"
    } else if which_button == MOUSE_MIDDLE {
        c"m"
    } else if which_button == MOUSE_X1 {
        c"x1"
    } else if which_button == MOUSE_X2 {
        c"x2"
    } else {
        c"?"
    };

    let mod_str: [u8; 5] = [
        if (input_state().mod_mask.get() & MOD_MASK_SHIFT) != 0 {
            b's'
        } else {
            b' '
        },
        if (input_state().mod_mask.get() & MOD_MASK_CTRL) != 0 {
            b'c'
        } else {
            b' '
        },
        if (input_state().mod_mask.get() & MOD_MASK_ALT) != 0 {
            b'a'
        } else {
            b' '
        },
        if (input_state().mod_mask.get() & MOD_MASK_META) != 0 {
            b'm'
        } else {
            b' '
        },
        0,
    ];

    let def = &click_defs[col as usize];
    let mut argv: [TypVal; 4] = [
        TypVal {
            v_lock: VAR_FIXED,
            value: TvValue::Number(Varnumber::from(def.tabnr)),
        },
        TypVal {
            v_lock: VAR_FIXED,
            value: TvValue::Number(clicks),
        },
        TypVal {
            v_lock: VAR_FIXED,
            value: TvValue::from_cstr(btn_str),
        },
        TypVal {
            v_lock: VAR_FIXED,
            value: TvValue::from_cstr(crate::memory::bytes_as_cstr(&mod_str)),
        },
    ];

    let mut rettv: TypVal = TypVal::new();

    call_vim_function(
        def.func.as_deref().map_or(b"", std::ffi::CStr::to_bytes),
        argv.len() as i32,
        &mut argv,
        &mut rettv,
    );

    tv_clear(&mut rettv);
    mouse_st(|st| st.got_click.set(false));
}

/// Whether the mouse is on the global statusline ('laststatus'=3).
fn mouse_in_global_stl() -> bool {
    input_state().mouse_grid.get() <= 1
        && i64::from(input_state().mouse_row.get())
            < i64::from(screen_state().rows_global.get()) - opt_vars().p_ch.get()
        && i64::from(input_state().mouse_row.get())
            >= i64::from(screen_state().rows_global.get())
                - opt_vars().p_ch.get()
                - i64::from(global_stl_height())
}

/// Translate window coordinates to buffer position without any side effects.
/// Returns IN_BUFFER and sets `mpos` (0-based column) when in buffer text.
fn get_fpos_of_mouse(
    mpos: &mut CursorPos,
    wpp: Option<&mut Option<crate::globals::WinPtr>>,
) -> i32 {
    let mut grid = input_state().mouse_grid.get();
    let mut row = input_state().mouse_row.get();
    let mut col = input_state().mouse_col.get();

    if row < 0 || col < 0 {
        return IN_UNKNOWN;
    }

    let Some(wp) = mouse_find_win_inner(&mut grid, &mut row, &mut col) else {
        return IN_UNKNOWN;
    };
    let wpp_is_none = wpp.is_none();
    let wp_ptr = wp.clone();
    if let Some(wpp) = wpp {
        *wpp = Some(wp_ptr);
    }
    let winrow = row;
    let wincol = col;

    // Columns outside the view are the vertical separator or a float border.
    let in_view_col = wincol >= 0 && wincol < wp.w_view_width.get();

    let below_buffer = mouse_comp_pos(&wp, &mut row, &mut col, &mut mpos.lnum);

    if !below_buffer
        && in_view_col
        && winrow >= 0
        && winrow < wp.w_view_height.get()
        && !wp.w_onebuf_opt.wo_stc.is_empty()
        && (if wp.w_onebuf_opt.wo_rl.get() {
            wincol >= wp.w_view_width.get() - win_col_off(&wp)
        } else {
            wincol < win_col_off(&wp)
        })
    {
        return MOUSE_STATUSCOL;
    }

    if winrow >= wp.w_view_height.get() + wp.w_status_height.get() {
        if mouse_in_global_stl() {
            return IN_STATUS_LINE;
        }
        return IN_UNKNOWN;
    } else if winrow >= wp.w_view_height.get() {
        return IN_STATUS_LINE;
    }

    if in_view_col && winrow < 0 && winrow + wp.w_winbar_height.get() >= 0 {
        return MOUSE_WINBAR;
    }

    if wincol >= wp.w_view_width.get() {
        return IN_SEP_LINE;
    }

    if (wpp_is_none && wp != curwin()) || below_buffer {
        return IN_UNKNOWN;
    }

    mpos.col = vcol2col(&wp, mpos.lnum, col, Some(&mut mpos.coladd));
    IN_BUFFER
}

fn do_popup(which_button: i32, m_pos_flag: i32, mut m_pos: CursorPos) -> i32 {
    let mut jump_flags = 0;
    if opt_vars().p_mousem.as_bytes() == b"popup_setpos" {
        if edit_state().visual_global.active.get() {
            if m_pos_flag != IN_BUFFER {
                jump_flags = MOUSE_MAY_STOP_VIS;
            } else if edit_state().visual_global.mode.get() == b'V' as i32 {
                if (curwin().w_cursor.get().lnum <= edit_state().visual_global.start.get().lnum
                    && (m_pos.lnum < curwin().w_cursor.get().lnum
                        || edit_state().visual_global.start.get().lnum < m_pos.lnum))
                    || (edit_state().visual_global.start.get().lnum < curwin().w_cursor.get().lnum
                        && (m_pos.lnum < edit_state().visual_global.start.get().lnum
                            || curwin().w_cursor.get().lnum < m_pos.lnum))
                {
                    jump_flags = MOUSE_MAY_STOP_VIS;
                }
            } else if (ltoreq(
                curwin().w_cursor.get(),
                edit_state().visual_global.start.get(),
            ) && (lt(m_pos, curwin().w_cursor.get())
                || lt(edit_state().visual_global.start.get(), m_pos)))
                || (lt(
                    edit_state().visual_global.start.get(),
                    curwin().w_cursor.get(),
                ) && (lt(m_pos, edit_state().visual_global.start.get())
                    || lt(curwin().w_cursor.get(), m_pos)))
            {
                jump_flags = MOUSE_MAY_STOP_VIS;
            } else if edit_state().visual_global.mode.get() == CTRL_V_CONST {
                let mut leftcol: Colnr = 0;
                let mut rightcol: Colnr = 0;
                let mut cursor = curwin().w_cursor.get();
                let mut vstart = edit_state().visual_global.start.get();
                getvcols(
                    &curwin(),
                    &mut cursor,
                    &mut vstart,
                    &mut leftcol,
                    &mut rightcol,
                    0,
                );
                edit_state().visual_global.start.set(vstart);
                curwin().w_cursor.set(cursor);
                let mut col = m_pos.col;
                getvcol(&curwin(), &mut m_pos, None, Some(&mut col), None, 0);
                m_pos.col = col;
                if m_pos.col < leftcol || m_pos.col > rightcol {
                    jump_flags = MOUSE_MAY_STOP_VIS;
                }
            }
        } else {
            jump_flags = MOUSE_MAY_STOP_VIS;
        }
    }
    if jump_flags != 0 {
        jump_flags = jump_to_mouse(jump_flags, None, which_button);
        redraw_curbuf_later(if edit_state().visual_global.active.get() {
            UPD_INVERTED
        } else {
            UPD_VALID
        });
        update_screen();
        setcursor();
        ui_flush();
    }
    show_popupmenu();
    mouse_st(|st| st.got_click.set(false));
    jump_flags
}

/// Do the appropriate action for the current mouse click in the current mode.
pub fn do_mouse(
    mut oap: Option<&mut Oparg>,
    c: i32,
    mut dir: i32,
    count: i32,
    fixindent: bool,
) -> bool {
    let mut which_button: i32;
    let mut is_click = false;
    let mut is_drag = false;

    loop {
        which_button = get_mouse_button(key2termcap1(c), &mut is_click, &mut is_drag);
        if is_drag && input_state().key_stuffed.get() == 0 && vpeekc() != 0 {
            let save_mouse_grid = input_state().mouse_grid.get();
            let save_mouse_row = input_state().mouse_row.get();
            let save_mouse_col = input_state().mouse_col.get();

            let nc = safe_vgetc();
            if c == nc {
                continue;
            }
            vungetc(nc);
            input_state().mouse_grid.set(save_mouse_grid);
            input_state().mouse_row.set(save_mouse_row);
            input_state().mouse_col.set(save_mouse_col);
        }
        break;
    }

    if c == K_MOUSEMOVE {
        return false;
    }

    if is_click {
        mouse_st(|st| {
            st.got_click.set(true);
            st.in_tab_line.set(false);
        });
    } else {
        if !mouse_st(|st| st.got_click.get()) {
            return false;
        }
        if !is_drag {
            mouse_st(|st| st.got_click.set(false));
            if mouse_st(|st| st.in_tab_line.replace(false)) {
                return false;
            }
        }
    }

    if is_click
        && (input_state().mod_mask.get() & MOD_MASK_CTRL) != 0
        && which_button == MOUSE_RIGHT
    {
        if (edit_state().state_global.get() & MODE_INSERT) != 0 {
            stuffchar_readbuff(CTRL_O);
        }
        if count > 1 {
            stuffnum_readbuff(count);
        }
        stuffchar_readbuff(CTRL_T_CONST);
        mouse_st(|st| st.got_click.set(false));
        if (edit_state().state_global.get() & MODE_INSERT) == 0 {
            exec_stuffed(None);
        }
        return false;
    }

    if (input_state().mod_mask.get() & MOD_MASK_CTRL) != 0 && which_button != MOUSE_LEFT {
        return false;
    }

    if (input_state().mod_mask.get()
        & (MOD_MASK_SHIFT | MOD_MASK_CTRL | MOD_MASK_ALT | MOD_MASK_META))
        != 0
        && (!is_click
            || (input_state().mod_mask.get() & MOD_MASK_MULTI_CLICK) != 0
            || which_button == MOUSE_MIDDLE)
        && !((input_state().mod_mask.get() & (MOD_MASK_SHIFT | MOD_MASK_ALT)) != 0
            && mouse_model_popup()
            && which_button == MOUSE_LEFT)
        && !((input_state().mod_mask.get() & MOD_MASK_ALT) != 0
            && !mouse_model_popup()
            && which_button == MOUSE_RIGHT)
    {
        return false;
    }

    if !is_click && which_button == MOUSE_MIDDLE {
        return false;
    }

    let mut regname = if oap.is_some() {
        oap.as_deref_mut().unwrap().regname
    } else {
        0
    };
    if which_button == MOUSE_MIDDLE {
        if edit_state().state_global.get() == MODE_NORMAL {
            if oap.is_some() && oap.as_deref_mut().unwrap().op_type != OP_NOP {
                clearopbeep(oap.as_deref_mut().unwrap());
                return false;
            }

            if edit_state().visual_global.active.get() {
                if edit_state().visual_global.select.get() {
                    stuffchar_readbuff(CTRL_G);
                    stuff_readbuff(c"\"+p");
                } else {
                    if regname != 0 {
                        stuffchar_readbuff(b'"' as i32);
                        stuffchar_readbuff(regname);
                    }
                    stuffchar_readbuff(b'y' as i32);
                    stuffchar_readbuff(K_MIDDLEMOUSE);
                }
                exec_stuffed(None);
                return false;
            }
        } else if (edit_state().state_global.get() & MODE_INSERT) == 0 {
            return false;
        }

        if (edit_state().state_global.get() & MODE_INSERT) != 0 {
            if regname == b'.' as i32 {
                insert_reg(regname, None, true);
            } else {
                if regname == 0 && eval_has_provider(b"clipboard", false) {
                    regname = b'*' as i32;
                }
                let mut reg: Option<crate::register::RegIdx> = None;
                if (edit_state().state_global.get() & REPLACE_FLAG) != 0
                    && !yank_register_mline(regname, &mut reg)
                {
                    insert_reg(regname, reg, true);
                } else {
                    do_put(
                        regname,
                        reg.map(crate::register::PutReg::Idx),
                        BACKWARD,
                        1,
                        (if fixindent { PUT_FIXINDENT } else { 0 }) | PUT_CURSEND,
                    );

                    redo_append_char(CTRL_R_CONST);
                    redo_append_char(if fixindent { CTRL_P } else { CTRL_O });
                    redo_append_char(if regname == 0 { b'"' as i32 } else { regname });
                }
            }
            return false;
        }
    }

    let mut jump_flags = if is_click {
        0
    } else {
        MOUSE_FOCUS | MOUSE_DID_MOVE
    };
    let old_curwin = curwin();

    if screen_state().with_tab_page_click_defs(|defs| !defs.is_empty()) {
        if input_state().mouse_grid.get() <= 1
            && input_state().mouse_row.get() == 0
            && firstwin().w_winrow.get() > 0
        {
            if is_drag {
                if mouse_st(|st| st.in_tab_line.get()) {
                    move_tab_to_mouse();
                }
                return false;
            }

            if is_click
                && input_state().mouse_col.get() >= 0
                && input_state().mouse_col.get() < screen_state().columns_global.get()
            {
                let col = input_state().mouse_col.get() as usize;
                let (tabnr, click_type) = screen_state().with_tab_page_click_defs(|defs| {
                    let def = &defs[col];
                    (def.tabnr, def.type_)
                });
                mouse_st(|st| st.in_tab_line.set(true));

                match click_type {
                    K_STL_CLICK_DISABLED => {}
                    K_STL_CLICK_TAB_SWITCH => {
                        if which_button != MOUSE_MIDDLE {
                            if (input_state().mod_mask.get() & MOD_MASK_MULTI_CLICK)
                                == MOD_MASK_2CLICK
                            {
                                end_visual_mode();
                                tabpage_new();
                                tabpage_move(if tabnr == 0 { 9999 } else { tabnr - 1 });
                            } else {
                                goto_tabpage(tabnr);
                                if curwin() != old_curwin {
                                    end_visual_mode();
                                }
                            }
                        } else {
                            mouse_tab_close(tabnr);
                        }
                    }
                    K_STL_CLICK_TAB_CLOSE => {
                        mouse_tab_close(tabnr);
                    }
                    K_STL_CLICK_FUNC_RUN => {
                        let defs_clone =
                            screen_state().with_tab_page_click_defs(<[StlClickDefinition]>::to_vec);
                        call_click_def_func(
                            defs_clone.as_slice(),
                            input_state().mouse_col.get(),
                            which_button,
                        );
                    }
                    _ => {}
                }
            }
            return true;
        } else if is_drag && mouse_st(|st| st.in_tab_line.get()) {
            move_tab_to_mouse();
            return false;
        }
    }

    if is_click && (input_state().mod_mask.get() & MOD_MASK_CTRL) != 0 && which_button == MOUSE_LEFT
    {
        let mut pos = ZERO_POS;
        let mut wp: Option<crate::globals::WinPtr> = None;
        if get_fpos_of_mouse(&mut pos, Some(&mut wp)) == IN_BUFFER
            && let Some(wp) = wp
            && !bt_quickfix(wp.buf_opt().as_deref())
        {
            mouse_st(|st| st.got_click.set(false));
            if (edit_state().state_global.get() & MODE_INSERT) == 0 {
                pos.coladd = 0;

                mc_toggle(&wp.buf(), pos, false, K_NONE);
            }
            return false;
        }
    }

    let mut m_pos_flag = 0;
    let mut m_pos = ZERO_POS;
    if mouse_model_popup() {
        m_pos_flag = get_fpos_of_mouse(&mut m_pos, None);
        if (m_pos_flag & (IN_STATUS_LINE | MOUSE_WINBAR | MOUSE_STATUSCOL)) == 0
            && which_button == MOUSE_RIGHT
            && (input_state().mod_mask.get() & (MOD_MASK_SHIFT | MOD_MASK_CTRL)) == 0
        {
            if !is_click {
                return false;
            }
            return (do_popup(which_button, m_pos_flag, m_pos) & CURSOR_MOVED) != 0;
        }
        if (m_pos_flag & (IN_STATUS_LINE | MOUSE_WINBAR | MOUSE_STATUSCOL)) == 0
            && which_button == MOUSE_LEFT
            && (input_state().mod_mask.get() & (MOD_MASK_SHIFT | MOD_MASK_ALT)) != 0
        {
            which_button = MOUSE_RIGHT;
            input_state()
                .mod_mask
                .set(input_state().mod_mask.get() & (!MOD_MASK_SHIFT));
        }
    }

    let mut end_visual = ZERO_POS;
    let mut start_visual = ZERO_POS;
    let mouse_can_visual = ui_mouse_has(K_MOUSE_VISUAL);
    if (edit_state().state_global.get() & (MODE_NORMAL | MODE_INSERT)) != 0
        && (input_state().mod_mask.get() & (MOD_MASK_SHIFT | MOD_MASK_CTRL)) == 0
    {
        if which_button == MOUSE_LEFT && mouse_can_visual {
            if is_click {
                if edit_state().visual_global.active.get() {
                    jump_flags |= MOUSE_MAY_STOP_VIS;
                }
            } else {
                jump_flags |= MOUSE_MAY_VIS;
            }
        } else if which_button == MOUSE_RIGHT && mouse_can_visual {
            if is_click && edit_state().visual_global.active.get() {
                if lt(
                    curwin().w_cursor.get(),
                    edit_state().visual_global.start.get(),
                ) {
                    start_visual = curwin().w_cursor.get();
                    end_visual = edit_state().visual_global.start.get();
                } else {
                    start_visual = edit_state().visual_global.start.get();
                    end_visual = curwin().w_cursor.get();
                }
            }
            jump_flags |= MOUSE_MAY_VIS;
            jump_flags |= MOUSE_FOCUS;
        } else if which_button == MOUSE_RIGHT {
            jump_flags |= MOUSE_FOCUS;
        }
    }

    if !is_drag && oap.is_some() && oap.as_deref_mut().unwrap().op_type != OP_NOP {
        mouse_st(|st| st.got_click.set(false));
        oap.as_deref_mut().unwrap().motion_type = MT_CHAR_WISE;
    }

    if !is_click && !is_drag {
        jump_flags |= MOUSE_RELEASED;
    }

    let old_active = edit_state().visual_global.active.get();
    let save_cursor = curwin().w_cursor.get();

    if !edit_state().visual_global.active.get() || mouse_can_visual {
        jump_flags = jump_to_mouse(
            jump_flags,
            oap.as_deref_mut().map(|o| &mut o.inclusive),
            which_button,
        );
    }

    if input_state().mod_mask.get() == 0
        && !is_drag
        && (jump_flags & (MOUSE_FOLD_CLOSE | MOUSE_FOLD_OPEN)) != 0
        && which_button == MOUSE_LEFT
    {
        if (jump_flags & MOUSE_FOLD_OPEN) != 0 {
            open_fold(curwin().w_cursor.get(), 1);
        } else {
            close_fold(curwin().w_cursor.get(), 1);
        }
        if curwin() == old_curwin {
            curwin().w_cursor.set(save_cursor);
        }
    }

    let moved = (jump_flags & CURSOR_MOVED) != 0;
    let in_winbar = (jump_flags & MOUSE_WINBAR) != 0;
    let in_statuscol = (jump_flags & MOUSE_STATUSCOL) != 0;
    let in_status_line = (jump_flags & IN_STATUS_LINE) != 0;
    let in_global_stl = in_status_line && mouse_in_global_stl();
    let in_sep_line = (jump_flags & IN_SEP_LINE) != 0;

    if (in_winbar || in_status_line || in_statuscol) && is_click {
        let mut click_grid = input_state().mouse_grid.get();
        let mut click_row = input_state().mouse_row.get();
        let mut click_col = input_state().mouse_col.get();
        let Some(mut wp) = mouse_find_win_inner(&mut click_grid, &mut click_row, &mut click_col)
        else {
            return false;
        };

        if in_global_stl {
            // global statusline is displayed for the current window, and spans the whole screen.
            wp = curwin();
            click_col = input_state().mouse_col.get();
        } else if in_status_line
            && (wp.w_status_height.get() == 0
                || click_row != wp.w_height.get() - wp.w_winbar_height.get())
        {
            // Not on its statusline: cmdline or separator (laststatus=3 or 4).
            return false;
        }

        let click_defs: Option<Vec<StlClickDefinition>> = if in_status_line {
            wp.clone_status_click_defs()
        } else if in_winbar {
            wp.clone_winbar_click_defs()
        } else if in_statuscol {
            if wp.w_onebuf_opt.wo_rl.get() {
                click_col = wp.w_view_width.get() - click_col - 1;
            }
            let lnum = get_vim_var_nr(VV_LNUM) as i32;
            let virtnum = get_vim_var_nr(VV_VIRTNUM) as i32;
            let Some(row_click_defs) = wp.with_statuscol_click_defs(|defs| {
                defs.get(&lnum).and_then(|m| m.get(&virtnum)).cloned()
            }) else {
                return false;
            };
            Some(row_click_defs)
        } else {
            None
        };

        if let Some(ref click_defs) = click_defs
            && click_col >= 0
            && (click_col as usize) < click_defs.len()
        {
            match click_defs[click_col as usize].type_ {
                K_STL_CLICK_DISABLED => {
                    if in_statuscol
                        && mouse_model_popup()
                        && which_button == MOUSE_RIGHT
                        && (input_state().mod_mask.get() & (MOD_MASK_SHIFT | MOD_MASK_CTRL)) == 0
                    {
                        do_popup(which_button, m_pos_flag, m_pos);
                    }
                }
                K_STL_CLICK_FUNC_RUN => {
                    call_click_def_func(click_defs, click_col, which_button);
                }
                _ => {
                    debug_assert!(
                        false,
                        "winbar, statusline and statuscolumn only support %@ for clicks"
                    );
                }
            }
        }
        return false;
    } else if in_winbar || in_statuscol {
        return false;
    }

    if curwin() != old_curwin && oap.is_some() && oap.as_deref_mut().unwrap().op_type != OP_NOP {
        clearop(oap.as_deref_mut().unwrap());
    }

    if edit_state().visual_global.active.get() && is_drag && get_scrolloff_value(&curwin()) != 0 {
        if input_state().mouse_row.get() == 0 {
            input_state().mouse_dragging.set(2);
        } else {
            input_state().mouse_dragging.set(1);
        }
    }

    if is_drag && input_state().mouse_row.get() < 0 && !in_status_line {
        scroll_redraw(0, 1);
        input_state().mouse_row.set(0);
    }

    let old_mode = edit_state().visual_global.mode.get();
    if start_visual.lnum != 0 {
        if (input_state().mod_mask.get() & MOD_MASK_ALT) != 0 {
            edit_state().visual_global.mode.set(CTRL_V_CONST);
        }

        if edit_state().visual_global.mode.get() == CTRL_V_CONST {
            let mut leftcol: Colnr = 0;
            let mut rightcol: Colnr = 0;
            getvcols(
                &curwin(),
                &mut start_visual,
                &mut end_visual,
                &mut leftcol,
                &mut rightcol,
                0,
            );
            if curwin().w_curswant.get() > (leftcol + rightcol) / 2 {
                end_visual.col = leftcol;
            } else {
                end_visual.col = rightcol;
            }
            if curwin().w_cursor.get().lnum >= (start_visual.lnum + end_visual.lnum) / 2 {
                end_visual.lnum = start_visual.lnum;
            }

            start_visual = curwin().w_cursor.get();
            curwin().w_cursor.set(end_visual);
            coladvance(&curwin(), end_visual.col);
            edit_state()
                .visual_global
                .start
                .set(curwin().w_cursor.get());
            curwin().w_cursor.set(start_visual);
        } else if lt(curwin().w_cursor.get(), start_visual) {
            edit_state().visual_global.start.set(end_visual);
        } else if lt(end_visual, curwin().w_cursor.get()) {
            edit_state().visual_global.start.set(start_visual);
        } else if end_visual.lnum == start_visual.lnum {
            if curwin().w_cursor.get().col - start_visual.col
                > end_visual.col - curwin().w_cursor.get().col
            {
                edit_state().visual_global.start.set(start_visual);
            } else {
                edit_state().visual_global.start.set(end_visual);
            }
        } else {
            let diff = (curwin().w_cursor.get().lnum - start_visual.lnum)
                - (end_visual.lnum - curwin().w_cursor.get().lnum);

            if diff > 0 {
                edit_state().visual_global.start.set(start_visual);
            } else if diff < 0
                || curwin().w_cursor.get().col < (start_visual.col + end_visual.col) / 2
            {
                edit_state().visual_global.start.set(end_visual);
            } else {
                edit_state().visual_global.start.set(start_visual);
            }
        }
    } else if (edit_state().state_global.get() & MODE_INSERT) != 0
        && edit_state().visual_global.active.get()
    {
        stuffchar_readbuff(CTRL_O);
    }

    if which_button == MOUSE_MIDDLE {
        if regname == 0 && eval_has_provider(b"clipboard", false) {
            regname = b'*' as i32;
        }
        let mut reg: Option<crate::register::RegIdx> = None;
        if yank_register_mline(regname, &mut reg) {
            if mouse_st(|st| st.mouse_past_bottom.get()) {
                dir = FORWARD;
            }
        } else if mouse_st(|st| st.mouse_past_eol.get()) {
            dir = FORWARD;
        }

        let (c1, c2) = if fixindent {
            (
                if dir == BACKWARD {
                    b'[' as i32
                } else {
                    b']' as i32
                },
                b'p' as i32,
            )
        } else {
            (
                if dir == FORWARD {
                    b'p' as i32
                } else {
                    b'P' as i32
                },
                0,
            )
        };
        prep_redo(
            true,
            false,
            CmdSpec {
                regname,
                count: count as i64,
                cmd: c1,
                cmd2: c2,
                ..CmdSpec::default()
            },
        );

        if edit_state().restart_edit.get() != 0 {
            edit_state()
                .where_paste_started
                .set(curwin().w_cursor.get());
        }
        do_put(
            regname,
            reg.map(crate::register::PutReg::Idx),
            dir,
            count,
            (if fixindent { PUT_FIXINDENT } else { 0 }) | PUT_CURSEND,
        );
    } else if ((input_state().mod_mask.get() & MOD_MASK_CTRL) != 0
        || (input_state().mod_mask.get() & MOD_MASK_MULTI_CLICK) == MOD_MASK_2CLICK)
        && bt_quickfix(Some(&crate::globals::curbuf()))
    {
        if curwin().w_llist_ref.get().is_null() {
            do_cmdline_cmd(b".cc");
        } else {
            do_cmdline_cmd(b".ll");
        }
        mouse_st(|st| st.got_click.set(false));
    } else if curbuf().b_help.get()
        && (input_state().mod_mask.get() & MOD_MASK_MULTI_CLICK) == MOD_MASK_2CLICK
    {
        if (edit_state().state_global.get() & MODE_INSERT) != 0 {
            stuffchar_readbuff(CTRL_O);
        }
        stuffchar_readbuff(CTRL_RSB_CONST);
        mouse_st(|st| st.got_click.set(false));
        if (edit_state().state_global.get() & MODE_INSERT) == 0 {
            exec_stuffed(None);
        }
    } else if (input_state().mod_mask.get() & MOD_MASK_SHIFT) != 0 {
        if (edit_state().state_global.get() & MODE_INSERT) != 0
            || (edit_state().visual_global.active.get() && edit_state().visual_global.select.get())
        {
            stuffchar_readbuff(CTRL_O);
        }
        if which_button == MOUSE_LEFT {
            stuffchar_readbuff(b'*' as i32);
        } else {
            stuffchar_readbuff(b'#' as i32);
        }
        if (edit_state().state_global.get() & MODE_INSERT) == 0 {
            exec_stuffed(None);
        }
    } else if in_status_line || in_sep_line {
        // Do nothing if on status line or vertical separator
    } else if (input_state().mod_mask.get() & MOD_MASK_MULTI_CLICK) != 0
        && (edit_state().state_global.get() & (MODE_NORMAL | MODE_INSERT)) != 0
        && mouse_can_visual
    {
        if is_click || !edit_state().visual_global.active.get() {
            if edit_state().visual_global.active.get() {
                mouse_st(|st| st.orig_cursor.set(edit_state().visual_global.start.get()));
            } else {
                edit_state()
                    .visual_global
                    .start
                    .set(curwin().w_cursor.get());
                mouse_st(|st| st.orig_cursor.set(edit_state().visual_global.start.get()));
                edit_state().visual_global.active.set(true);
                edit_state().visual_global.reselect.set(1);
                may_start_select(b'o' as i32);
                setmouse();
            }
            if (input_state().mod_mask.get() & MOD_MASK_MULTI_CLICK) == MOD_MASK_2CLICK {
                if (input_state().mod_mask.get() & MOD_MASK_ALT) != 0 {
                    edit_state().visual_global.mode.set(CTRL_V_CONST);
                } else {
                    edit_state().visual_global.mode.set(b'v' as i32);
                }
            } else if (input_state().mod_mask.get() & MOD_MASK_MULTI_CLICK) == MOD_MASK_3CLICK {
                edit_state().visual_global.mode.set(b'V' as i32);
            } else if (input_state().mod_mask.get() & MOD_MASK_MULTI_CLICK) == MOD_MASK_4CLICK {
                edit_state().visual_global.mode.set(CTRL_V_CONST);
            }
        }
        if (input_state().mod_mask.get() & MOD_MASK_MULTI_CLICK) == MOD_MASK_2CLICK {
            let mut pos: Option<CursorPos> = None;

            if is_click {
                end_visual = curwin().w_cursor.get();
                while ascii_iswhite(gchar_pos(&mut end_visual)) {
                    inc(&mut end_visual);
                }
                if oap.is_some() {
                    oap.as_deref_mut().unwrap().motion_type = MT_CHAR_WISE;
                }
                if oap.is_some()
                    && edit_state().visual_global.mode.get() == b'v' as i32
                    && !vim_iswordc(gchar_pos(&mut end_visual))
                    && equalpos(
                        curwin().w_cursor.get(),
                        edit_state().visual_global.start.get(),
                    )
                {
                    pos = findmatch(oap.as_deref_mut(), 0);
                    if let Some(p) = pos {
                        curwin().w_cursor.set(p);

                        if oap.unwrap().motion_type == MT_LINE_WISE {
                            edit_state().visual_global.mode.set(b'V' as i32);
                        } else if opt_vars().p_sel.first_byte() == b'e' {
                            if lt(
                                curwin().w_cursor.get(),
                                edit_state().visual_global.start.get(),
                            ) {
                                edit_state().visual_global.start.add_col(1);
                            } else {
                                curwin().w_cursor.add_col(1);
                            }
                        }
                    }
                }
            }
            if pos.is_none() && (is_click || is_drag) {
                if lt(curwin().w_cursor.get(), mouse_st(|st| st.orig_cursor.get())) {
                    curwin().w_cursor.update_mut(find_start_of_word);
                    let mut vstart = edit_state().visual_global.start.get();
                    find_end_of_word(&mut vstart);
                    edit_state().visual_global.start.set(vstart);
                } else {
                    let mut vstart = edit_state().visual_global.start.get();
                    find_start_of_word(&mut vstart);
                    edit_state().visual_global.start.set(vstart);
                    let cur_pos_slice = crate::cursor::get_cursor_pos_slice();
                    if opt_vars().p_sel.first_byte() == b'e' && !cur_pos_slice.is_empty() {
                        curwin()
                            .w_cursor
                            .add_col(crate::mbyte::utfc_slice2len(&cur_pos_slice) as i32);
                    }
                    curwin().w_cursor.update_mut(find_end_of_word);
                }
            }
            curwin().w_set_curswant.set(true);
        }
        if is_click {
            redraw_curbuf_later(UPD_INVERTED);
        }
    } else if edit_state().visual_global.active.get() && !old_active {
        if (input_state().mod_mask.get() & MOD_MASK_ALT) != 0 {
            edit_state().visual_global.mode.set(CTRL_V_CONST);
        } else {
            edit_state().visual_global.mode.set(b'v' as i32);
        }
    }

    if (!edit_state().visual_global.active.get()
        && old_active
        && cmdline_state().mode_displayed.get())
        || (edit_state().visual_global.active.get()
            && opt_vars().p_smd.get()
            && msg_state().msg_silent.get() == 0
            && (!old_active || edit_state().visual_global.mode.get() != old_mode))
    {
        cmdline_state().redraw_cmdline.set(true);
    }

    moved
}

pub fn ins_mouse(c: i32) {
    let old_curwin = curwin();

    undisplay_dollar();
    let tpos = curwin().w_cursor.get();
    if do_mouse(None, c, BACKWARD, 1, false) {
        let new_curwin = curwin();

        if curwin() != old_curwin && win_valid(old_curwin.opt()) {
            set_curwin(&old_curwin);
            workspace_state().curbuf.set(curwin().w_buffer.get());
            if bt_prompt(Some(&crate::globals::curbuf())) {
                curbuf().b_prompt_insert.set(b'A' as i32);
            }
        }
        start_arrow(
            if curwin() == old_curwin {
                Some(tpos)
            } else {
                None
            },
            true,
            0,
        );
        if curwin() != new_curwin && win_valid(new_curwin.opt()) {
            set_curwin(new_curwin);
            workspace_state().curbuf.set(curwin().w_buffer.get());
        }
        set_can_cindent(true);
    }

    redraw_statuslines();
}

/// Common mouse wheel scrolling, shared between Insert mode and NV modes.
pub fn do_mousescroll(cap: &mut Cmdarg) {
    let shift_or_ctrl = (input_state().mod_mask.get() & (MOD_MASK_SHIFT | MOD_MASK_CTRL)) != 0;

    if cap.arg == MSCR_UP || cap.arg == MSCR_DOWN {
        if (edit_state().state_global.get() & MODE_NORMAL) != 0 && shift_or_ctrl {
            pagescroll(if cap.arg != 0 { FORWARD } else { BACKWARD }, 1, false);
        } else {
            if shift_or_ctrl {
                cap.count1 = curwin().w_botline.get() - curwin().w_topline.get();
            } else {
                cap.count1 = opt_vars().p_mousescroll_vert.get() as i32;
            }
            if cap.count1 > 0 {
                cap.count0 = cap.count1;
                nv_scroll_line(cap);
            }
        }
    } else {
        let step = if shift_or_ctrl {
            curwin().w_view_width.get()
        } else {
            opt_vars().p_mousescroll_hor.get() as i32
        };
        let leftcol =
            (curwin().w_leftcol.get() + if cap.arg == MSCR_RIGHT { -step } else { step }).max(0);
        do_mousescroll_horiz(leftcol);
    }
}

/// Implementation for scrolling in Insert mode in direction "dir", which is one
/// of the MSCR_ values.
pub fn ins_mousescroll(dir: i32) {
    let mut cap = Cmdarg::new();
    cap.arg = dir;

    match dir {
        MSCR_UP => cap.cmdchar = K_MOUSEUP,
        MSCR_DOWN => cap.cmdchar = K_MOUSEDOWN,
        MSCR_LEFT => cap.cmdchar = K_MOUSELEFT,
        MSCR_RIGHT => cap.cmdchar = K_MOUSERIGHT,
        _ => siemsg!(c"Invalid ins_mousescroll() argument: %d", dir),
    }

    let old_curwin = curwin();
    if input_state().mouse_row.get() >= 0 && input_state().mouse_col.get() >= 0 {
        let mut grid = input_state().mouse_grid.get();
        let mut row = input_state().mouse_row.get();
        let mut col = input_state().mouse_col.get();
        let Some(wp) = mouse_find_win_inner(&mut grid, &mut row, &mut col) else {
            return;
        };
        set_curwin(wp);
        workspace_state().curbuf.set(curwin().w_buffer.get());
    }

    if curwin() == old_curwin {
        if pum_visible() {
            return;
        }

        undisplay_dollar();
    }

    let orig_cursor = curwin().w_cursor.get();

    do_mousescroll(&mut cap);

    curwin().w_redr_status.set(true);
    set_curwin(old_curwin);
    workspace_state().curbuf.set(curwin().w_buffer.get());

    if !equalpos(curwin().w_cursor.get(), orig_cursor) {
        start_arrow(Some(orig_cursor), true, 0);
        set_can_cindent(true);
    }
}

/// Command-line mode implementation for scrolling in direction "dir", which is
/// one of the MSCR_ values. Scrolls the completion info popup when the mouse
/// pointer is on top of it.
/// Returns true when the info popup was scrolled.
pub fn cmdline_mousescroll(dir: i32) -> bool {
    let mut cap = Cmdarg::new();
    cap.arg = dir;

    match dir {
        MSCR_UP => cap.cmdchar = K_MOUSEUP,
        MSCR_DOWN => cap.cmdchar = K_MOUSEDOWN,
        MSCR_LEFT => cap.cmdchar = K_MOUSELEFT,
        MSCR_RIGHT => cap.cmdchar = K_MOUSERIGHT,
        _ => {}
    }

    if input_state().mouse_row.get() < 0 || input_state().mouse_col.get() < 0 {
        return false;
    }

    let mut grid = input_state().mouse_grid.get();
    let mut row = input_state().mouse_row.get();
    let mut col = input_state().mouse_col.get();

    let Some(wp) = mouse_find_win_inner_opt(&mut grid, &mut row, &mut col) else {
        return false;
    };
    if wp.w_kind.get() != K_WIN_INFO {
        return false;
    }

    let old_curwin = curwin();

    set_curwin(&wp);
    workspace_state().curbuf.set(wp.w_buffer.get());
    do_mousescroll(&mut cap);
    set_curwin(old_curwin);
    workspace_state().curbuf.set(curwin().w_buffer.get());

    update_screen();
    true
}

/// Return true if "c" is a mouse key.
pub fn is_mouse_key(c: i32) -> bool {
    matches!(
        c,
        K_LEFTMOUSE
            | K_LEFTMOUSE_NM
            | K_LEFTDRAG
            | K_LEFTRELEASE
            | K_LEFTRELEASE_NM
            | K_MOUSEMOVE
            | K_MIDDLEMOUSE
            | K_MIDDLEDRAG
            | K_MIDDLERELEASE
            | K_RIGHTMOUSE
            | K_RIGHTDRAG
            | K_RIGHTRELEASE
            | K_MOUSEDOWN
            | K_MOUSEUP
            | K_MOUSELEFT
            | K_MOUSERIGHT
            | K_X1MOUSE
            | K_X1DRAG
            | K_X1RELEASE
            | K_X2MOUSE
            | K_X2DRAG
            | K_X2RELEASE
    )
}

/// Return true when 'mousemodel' is set to "popup" or "popup_setpos".
fn mouse_model_popup() -> bool {
    opt_vars().p_mousem.first_byte() == b'p'
}

/// Reset the window being dragged. To be called when switching tab page.
pub fn reset_dragwin() {
    mouse_st(|st| st.dragwin.set(crate::globals::WinPtr::NULL));
}

#[inline]
fn jump_to_mouse_retnomove(
    flags: i32,
    status_line_offset: i32,
    sep_line_offset: i32,
    on_winbar: bool,
    on_statuscol: bool,
) -> i32 {
    if status_line_offset != 0 {
        return IN_STATUS_LINE;
    }
    if sep_line_offset != 0 {
        return IN_SEP_LINE;
    }
    if on_winbar {
        return IN_OTHER_WIN | MOUSE_WINBAR;
    }
    if on_statuscol {
        return IN_OTHER_WIN | MOUSE_STATUSCOL;
    }
    if (flags & MOUSE_MAY_STOP_VIS) != 0 {
        end_visual_mode();
        redraw_curbuf_later(UPD_INVERTED);
    }
    IN_BUFFER
}

/// Move the cursor to the specified row and column on the screen.
/// Change current window if necessary. Returns an integer with the
/// CURSOR_MOVED bit set if the cursor has moved or unset otherwise.
pub fn jump_to_mouse(mut flags: i32, inclusive: Option<&mut bool>, which_button: i32) -> i32 {
    let mut row = input_state().mouse_row.get();
    let mut col = input_state().mouse_col.get();
    let mut grid = input_state().mouse_grid.get();
    let keep_focus = (flags & MOUSE_FOCUS) != 0;

    mouse_st(|st| {
        st.mouse_past_bottom.set(false);
        st.mouse_past_eol.set(false);
    });

    if (flags & MOUSE_RELEASED) != 0 {
        mouse_st(|st| {
            if !st.dragwin.get().is_null() && st.did_drag.get() == 0 {
                flags &= !(MOUSE_FOCUS | MOUSE_DID_MOVE);
            }
            st.dragwin.set(crate::globals::WinPtr::NULL);
            st.did_drag.set(0);
        });
    }

    if (flags & MOUSE_DID_MOVE) != 0
        && mouse_st(|st| {
            st.prev_row.get() == input_state().mouse_row.get()
                && st.prev_col.get() == input_state().mouse_col.get()
        })
    {
        let (stl_off, sep_off, winbar, stcol) = mouse_st(|st| {
            (
                st.status_line_offset.get(),
                st.sep_line_offset.get(),
                st.on_winbar.get(),
                st.on_statuscol.get(),
            )
        });
        return jump_to_mouse_retnomove(flags, stl_off, sep_off, winbar, stcol);
    }

    mouse_st(|st| {
        st.prev_row.set(input_state().mouse_row.get());
        st.prev_col.set(input_state().mouse_col.get());
    });

    if (flags & MOUSE_SETPOS) != 0 {
        let (stl_off, sep_off, winbar, stcol) = mouse_st(|st| {
            (
                st.status_line_offset.get(),
                st.sep_line_offset.get(),
                st.on_winbar.get(),
                st.on_statuscol.get(),
            )
        });
        return jump_to_mouse_retnomove(flags, stl_off, sep_off, winbar, stcol);
    }

    if row < 0 || col < 0 {
        return IN_UNKNOWN;
    }

    let Some(wp) = mouse_find_win_inner_opt(&mut grid, &mut row, &mut col) else {
        return IN_UNKNOWN;
    };

    let below_window =
        grid == DEFAULT_GRID_HANDLE && row + wp.w_winbar_height.get() >= wp.w_height.get();
    let mut on_status_line =
        below_window && row + wp.w_winbar_height.get() - wp.w_height.get() + 1 == 1;
    let mut on_sep_line =
        grid == DEFAULT_GRID_HANDLE && col >= wp.w_width.get() && col - wp.w_width.get() + 1 == 1;
    // Columns outside the view are e.g. the vertical separator or a float border.
    let in_view_col = col >= 0 && col < wp.w_view_width.get();
    let on_winbar = in_view_col && row < 0 && row + wp.w_winbar_height.get() >= 0;
    let on_statuscol = in_view_col
        && row >= 0
        && row < wp.w_view_height.get()
        && !wp.w_onebuf_opt.wo_stc.is_empty()
        && (if wp.w_onebuf_opt.wo_rl.get() {
            col >= wp.w_view_width.get() - win_col_off(&wp)
        } else {
            col < win_col_off(&wp)
        });

    if on_status_line && on_sep_line {
        if stl_connected(&wp) {
            on_sep_line = false;
        } else {
            on_status_line = false;
        }
    }

    mouse_st(|st| {
        st.on_status_line.set(on_status_line);
        st.on_sep_line.set(on_sep_line);
        st.on_winbar.set(on_winbar);
        st.on_statuscol.set(on_statuscol);
    });

    if keep_focus {
        row = input_state().mouse_row.get();
        col = input_state().mouse_col.get();
        grid = input_state().mouse_grid.get();
    }

    let old_curwin = curwin();
    let old_cursor = curwin().w_cursor.get();
    let mut resolved = crate::globals::WinPtr::NULL;
    let mut lnum: Linenr = 0;
    let mut vcol: Colnr = 0;
    let mut mouse_fold_flags: i32 = 0;
    if !keep_focus {
        if on_winbar {
            return IN_OTHER_WIN | MOUSE_WINBAR;
        }

        if !on_statuscol {
            let fdc = win_fdccol_count(&wp);
            let mut dragwin = crate::globals::WinPtr::NULL;

            let mut status_line_offset = if below_window {
                dragwin = wp.clone().clone().clone();
                row + wp.w_winbar_height.get() - wp.w_height.get() + 1
            } else {
                0
            };

            let mut sep_line_offset = if grid == DEFAULT_GRID_HANDLE && col >= wp.w_width.get() {
                dragwin = wp.clone().clone().clone();
                col - wp.w_width.get() + 1
            } else {
                0
            };

            if status_line_offset != 0 && sep_line_offset != 0 {
                if stl_connected(&wp) {
                    sep_line_offset = 0;
                } else {
                    status_line_offset = 0;
                }
            }

            mouse_st(|st| {
                st.dragwin.set(dragwin);
                st.status_line_offset.set(status_line_offset);
                st.sep_line_offset.set(sep_line_offset);
            });

            let stop_visual = edit_state().visual_global.active.get()
                && (wp.w_buffer.get() != curwin().w_buffer.get()
                    || (status_line_offset == 0
                        && sep_line_offset == 0
                        && (if wp.w_onebuf_opt.wo_rl.get() {
                            col < wp.w_view_width.get() - fdc
                        } else {
                            col >= fdc
                        })
                        && (flags & MOUSE_MAY_STOP_VIS) != 0));
            if status_line_offset == 0 && sep_line_offset == 0 {
                resolved = wp.clone().clone();
                let past_bottom =
                    mouse_resolve(&wp, row, col, &mut lnum, &mut vcol, &mut mouse_fold_flags);
                mouse_st(|st| st.mouse_past_bottom.set(past_bottom));
            }
            if stop_visual {
                end_visual_mode();
                redraw_curbuf_later(UPD_INVERTED);
            }

            if mouse_st(|st| st.dragwin.get().is_null()) || (flags & MOUSE_RELEASED) != 0 {
                win_enter(&wp, true);
            }
            if curwin() != old_curwin {
                set_mouse_topline(&curwin());
            }
            if mouse_st(|st| st.status_line_offset.get()) != 0 {
                if curwin() == old_curwin {
                    return IN_STATUS_LINE;
                }
                return IN_STATUS_LINE | CURSOR_MOVED;
            }
            if mouse_st(|st| st.sep_line_offset.get()) != 0 {
                if curwin() == old_curwin {
                    return IN_SEP_LINE;
                }
                return IN_SEP_LINE | CURSOR_MOVED;
            }
        }
    } else if mouse_st(|st| st.status_line_offset.get()) != 0 {
        if which_button == MOUSE_LEFT
            && let Some(dragwin) = mouse_st(|st| st.dragwin.get()).opt()
        {
            let count = row - dragwin.w_winrow.get() - dragwin.w_height.get() + 1
                - mouse_st(|st| st.status_line_offset.get());
            win_drag_status_line(dragwin, count);
            mouse_st(|st| st.did_drag.set(st.did_drag.get() | count));
        }
        return IN_STATUS_LINE;
    } else if mouse_st(|st| st.sep_line_offset.get()) != 0 && which_button == MOUSE_LEFT {
        if let Some(dragwin) = mouse_st(|st| st.dragwin.get()).opt() {
            let count = col - dragwin.w_wincol.get() - dragwin.w_width.get() + 1
                - mouse_st(|st| st.sep_line_offset.get());
            win_drag_vsep_line(dragwin, count);
            mouse_st(|st| st.did_drag.set(st.did_drag.get() | count));
        }
        return IN_SEP_LINE;
    } else if on_status_line && which_button == MOUSE_RIGHT {
        return IN_STATUS_LINE;
    } else if on_winbar && which_button == MOUSE_RIGHT {
        return IN_OTHER_WIN | MOUSE_WINBAR;
    } else if on_statuscol && which_button == MOUSE_RIGHT {
        return IN_OTHER_WIN | MOUSE_STATUSCOL;
    } else {
        if (flags & MOUSE_MAY_STOP_VIS) != 0 {
            end_visual_mode();
            redraw_curbuf_later(UPD_INVERTED);
        }

        if grid == 0 {
            row -= curwin().w_grid_alloc.comp_row.get() + curwin().w_grid.row_offset.get();
            col -= curwin().w_grid_alloc.comp_col.get() + curwin().w_grid.col_offset.get();
        } else if grid != DEFAULT_GRID_HANDLE {
            row -= curwin().w_grid.row_offset.get();
            col -= curwin().w_grid.col_offset.get();
        }

        if row < 0 {
            let mut count = 0;
            let mut first = true;
            while curwin().w_topline.get() > 1 {
                if curwin().w_topfill.get()
                    < win_get_fill(&crate::globals::curwin(), curwin().w_topline.get())
                {
                    count += 1;
                } else {
                    count += plines_win(&curwin(), curwin().w_topline.get() - 1, true);
                }
                if !first && count > -row {
                    break;
                }
                first = false;
                let mut topline = curwin().w_topline.get();
                has_folding(&curwin(), topline, Some(&mut topline), None);
                curwin().w_topline.set(topline);
                if curwin().w_topfill.get()
                    < win_get_fill(&crate::globals::curwin(), curwin().w_topline.get())
                {
                    curwin().w_topfill.set(curwin().w_topfill.get() + (1));
                } else {
                    curwin().w_topline.set(curwin().w_topline.get() - (1));
                    curwin().w_topfill.set(0);
                }
            }
            check_topfill(&curwin(), false);
            curwin().w_valid.set(
                curwin().w_valid.get()
                    & (!(VALID_WROW | VALID_CROW | VALID_BOTLINE | VALID_BOTLINE_AP)),
            );
            redraw_later(Some(&crate::globals::curwin()), UPD_VALID);
            row = 0;
        } else if row >= curwin().w_view_height.get() {
            let mut count = 0;
            let mut first = true;
            while curwin().w_topline.get() < curbuf().b_ml.ml_line_count.get() {
                if curwin().w_topfill.get() > 0 {
                    count += 1;
                } else {
                    count += plines_win(&curwin(), curwin().w_topline.get(), true);
                }

                if !first && count > row - curwin().w_view_height.get() + 1 {
                    break;
                }
                first = false;

                if curwin().w_topfill.get() > 0 {
                    curwin().w_topfill.set(curwin().w_topfill.get() - (1));
                } else {
                    let mut topline = curwin().w_topline.get();
                    let folded = has_folding(&curwin(), topline, None, Some(&mut topline));
                    curwin().w_topline.set(topline);
                    if folded && curwin().w_topline.get() == curbuf().b_ml.ml_line_count.get() {
                        break;
                    }
                    curwin().w_topline.set(curwin().w_topline.get() + (1));
                    curwin().w_topfill.set(win_get_fill(
                        &crate::globals::curwin(),
                        curwin().w_topline.get(),
                    ));
                }
            }
            check_topfill(&curwin(), false);
            redraw_later(Some(&crate::globals::curwin()), UPD_VALID);
            curwin().w_valid.set(
                curwin().w_valid.get()
                    & (!(VALID_WROW | VALID_CROW | VALID_BOTLINE | VALID_BOTLINE_AP)),
            );
            row = curwin().w_view_height.get() - 1;
        } else if row == 0
            && input_state().mouse_dragging.get() > 0
            && curwin().w_cursor.get().lnum == curwin().buf().b_ml.ml_line_count.get()
            && curwin().w_cursor.get().lnum == curwin().w_topline.get()
        {
            curwin()
                .w_valid
                .set(curwin().w_valid.get() & (!VALID_TOPLINE));
        }
    }

    if resolved.is_null() || resolved != curwin() || lnum > curbuf().b_ml.ml_line_count.get() {
        mouse_fold_flags = 0;
        let past_bottom = mouse_resolve(
            &curwin(),
            row,
            col,
            &mut lnum,
            &mut vcol,
            &mut mouse_fold_flags,
        );
        mouse_st(|st| st.mouse_past_bottom.set(past_bottom));
    }
    curwin().w_cursor.set_lnum(lnum);

    if (flags & MOUSE_MAY_VIS) != 0 && !edit_state().visual_global.active.get() {
        edit_state().visual_global.start.set(old_cursor);
        edit_state().visual_global.active.set(true);
        edit_state().visual_global.reselect.set(1);
        may_start_select(b'o' as i32);
        setmouse();

        if opt_vars().p_smd.get() && msg_state().msg_silent.get() == 0 {
            cmdline_state().redraw_cmdline.set(true);
        }
    }

    curwin().w_curswant.set(vcol);
    curwin().w_set_curswant.set(false);
    if !coladvance(&curwin(), vcol) {
        if let Some(inclusive) = inclusive {
            *inclusive = true;
        }
        mouse_st(|st| st.mouse_past_eol.set(true));
    } else if let Some(inclusive) = inclusive {
        *inclusive = false;
    }

    let mut count = if mouse_st(|st| st.on_statuscol.get()) {
        IN_OTHER_WIN | MOUSE_STATUSCOL
    } else {
        IN_BUFFER
    };
    if curwin() != old_curwin
        || curwin().w_cursor.get().lnum != old_cursor.lnum
        || curwin().w_cursor.get().col != old_cursor.col
    {
        count |= CURSOR_MOVED;
    }

    count |= mouse_fold_flags;

    count
}

/// Make a horizontal scroll to "leftcol".
/// Return true if the cursor moved, false otherwise.
fn do_mousescroll_horiz(leftcol: Colnr) -> bool {
    if curwin().w_onebuf_opt.wo_wrap.get() {
        return false;
    }
    if curwin().w_leftcol.get() == leftcol {
        return false;
    }

    if !virtual_active(&curwin()) && leftcol > scroll_line_len(curwin().w_cursor.get().lnum) {
        curwin().w_cursor.set_lnum(find_longest_lnum());
        curwin().w_cursor.set_col(0);
    }

    set_leftcol(leftcol)
}

/// Normal and Visual modes implementation for scrolling in direction
/// "cap->arg", which is one of the MSCR_ values.
pub fn nv_mousescroll(cap: &mut Cmdarg) {
    let old_curwin = curwin();

    if input_state().mouse_row.get() >= 0 && input_state().mouse_col.get() >= 0 {
        let mut grid = input_state().mouse_grid.get();
        let mut row = input_state().mouse_row.get();
        let mut col = input_state().mouse_col.get();
        let Some(wp) = mouse_find_win_inner(&mut grid, &mut row, &mut col) else {
            return;
        };
        set_curwin(wp);
        workspace_state().curbuf.set(curwin().w_buffer.get());
    }

    do_mousescroll(cap);

    curwin().w_redr_status.set(true);
    set_curwin(old_curwin);
    workspace_state().curbuf.set(curwin().w_buffer.get());
}

/// Mouse clicks and drags.
pub fn nv_mouse(cap: &mut Cmdarg) {
    do_mouse(Some(&mut cap.oap), cap.cmdchar, BACKWARD, cap.count1, false);
}

/// Compute the buffer line position from the screen position "rowp" / "colp" in
/// window "win".
/// Returns true if the position is below the last line.
pub fn mouse_comp_pos(
    win: &WinInfoInfo,
    rowp: &mut i32,
    colp: &mut i32,
    lnump: &mut Linenr,
) -> bool {
    let mut col = *colp;
    let mut row = *rowp;
    let mut retval = false;

    if win.w_onebuf_opt.wo_rl.get() {
        col = win.w_view_width.get() - 1 - col;
    }

    let mut lnum = win.w_topline.get();

    while row > 0 {
        let filler_lines = if lnum == win.w_topline.get() {
            win.w_topfill.get()
        } else {
            win_get_fill(win, lnum)
        };
        let mut count = plines_win_nofill(win, lnum, false);

        if win.w_skipcol.get() > 0 && lnum == win.w_topline.get() {
            let width1 = win.w_view_width.get() - win_col_off(win);

            if width1 > 0 {
                let skip_lines = if win.w_skipcol.get() > width1 {
                    (win.w_skipcol.get() - width1) / (width1 + win_col_off2(win)) + 1
                } else if win.w_skipcol.get() > 0 {
                    1
                } else {
                    0
                };

                count -= skip_lines;
            }
        }

        if count + filler_lines > row {
            break;
        }

        has_folding(win, lnum, None, Some(&mut lnum));

        if lnum == win.buf().b_ml.ml_line_count.get() {
            retval = true;
            break;
        }
        row -= count + filler_lines;
        lnum += 1;
    }

    let mut virt_below: i32 = 0;
    let virt_lines = decor_virt_lines(win, lnum - 1, lnum, Some(&mut virt_below), None, true);
    let diff_fill = diff_check_fill(win, lnum);
    let skip_fill = if lnum == win.w_topline.get() {
        virt_lines + diff_fill - win.w_topfill.get()
    } else {
        0
    };

    let mut virtnum = row - (virt_lines + diff_fill - skip_fill);
    if row < virt_below - skip_fill {
        lnum -= 1;
        let mut virt_below_prev: i32 = 0;
        let virt_lines_prev =
            decor_virt_lines(win, lnum - 1, lnum, Some(&mut virt_below_prev), None, true);
        let diff_fill_prev = diff_check_fill(win, lnum - 1);
        virtnum = -row - 1 - virt_lines_prev - diff_fill_prev + virt_below_prev;
    } else if row < virt_lines + diff_fill - skip_fill {
        virtnum = -row;
    }
    set_vim_var_nr(VV_LNUM, Varnumber::from(lnum));
    set_vim_var_nr(VV_VIRTNUM, Varnumber::from(virtnum));

    row -= virt_lines + diff_fill - skip_fill;

    while lnum < win.buf().b_ml.ml_line_count.get() && decor_conceal_line(win, lnum - 1, false) {
        lnum += 1;
        has_folding(win, lnum, None, Some(&mut lnum));
    }

    if !retval {
        let off = win_col_off(win) - win_col_off2(win);
        col = col.max(off);
        col += row * (win.w_view_width.get() - off);

        if lnum == win.w_topline.get() {
            col += win.w_skipcol.get();
        }
    }

    if !win.w_onebuf_opt.wo_wrap.get() {
        col += win.w_leftcol.get();
    }

    col -= win_col_off(win);
    col = col.max(0);

    *colp = disp_vcol2vcol(win, lnum, col);
    *rowp = row;
    *lnump = lnum;
    retval
}

/// Find the window at "grid" position "*rowp" and "*colp". The positions are
/// updated to become relative to the top-left of the window inner area.
pub fn mouse_find_win_inner(
    gridp: &mut i32,
    rowp: &mut i32,
    colp: &mut i32,
) -> Option<crate::globals::WinPtr> {
    if let Some(wp_grid) = mouse_find_grid_win(&mut *gridp, &mut *rowp, &mut *colp) {
        return Some(wp_grid);
    } else if *gridp > 1 {
        return None;
    }

    let mut fp = topframe();
    *rowp -= firstwin().w_winrow.get();
    loop {
        if fp.fr_layout.get() == FR_LEAF {
            break;
        }
        if fp.fr_layout.get() == FR_ROW {
            fp = fp.child_opt().unwrap();
            while fp.next_opt().is_some() {
                if *colp < fp.fr_width.get() {
                    break;
                }
                *colp -= fp.fr_width.get();
                fp = fp.next_opt().unwrap();
            }
        } else {
            fp = fp.child_opt().unwrap();
            while fp.next_opt().is_some() {
                if *rowp < fp.fr_height.get() {
                    break;
                }
                *rowp -= fp.fr_height.get();
                fp = fp.next_opt().unwrap();
            }
        }
    }

    let fr_win = fp.fr_win.get();
    for wp in for_all_windows_ptr() {
        if fr_win == wp {
            *rowp -= wp.w_winbar_height.get();
            return Some(wp);
        }
    }
    None
}

#[inline]
pub fn mouse_find_win_inner_opt(
    gridp: &mut i32,
    rowp: &mut i32,
    colp: &mut i32,
) -> Option<crate::globals::WinPtr> {
    mouse_find_win_inner(gridp, rowp, colp)
}

/// Find the window at "grid" position "*rowp" and "*colp". The positions are
/// updated to become relative to the top-left of the window.
pub fn mouse_find_win_outer(
    gridp: &mut i32,
    rowp: &mut i32,
    colp: &mut i32,
) -> Option<crate::globals::WinPtr> {
    if let Some(wp) = mouse_find_win_inner(gridp, rowp, colp) {
        *rowp += wp.w_winrow_off.get();
        *colp += wp.w_wincol_off.get();
        Some(wp)
    } else {
        None
    }
}

fn mouse_find_grid_win(
    gridp: &mut i32,
    rowp: &mut i32,
    colp: &mut i32,
) -> Option<crate::globals::WinPtr> {
    if *gridp == msg_state().msg_grid.handle.get() {
        *rowp += msg_state().msg_grid_pos.get();
        *gridp = DEFAULT_GRID_HANDLE;
    } else if *gridp > 1 {
        if let Some(wp) = get_win_by_grid_handle(*gridp)
            && !wp.w_grid_alloc.chars.borrow().is_empty()
            && !(wp.w_floating.get() && !wp.config_mouse())
        {
            *rowp = (*rowp - wp.w_grid.row_offset.get()).min(wp.w_view_height.get() - 1);
            *colp = (*colp - wp.w_grid.col_offset.get()).min(wp.w_view_width.get() - 1);
            return Some(wp);
        }
    } else if *gridp == 0 {
        if let Some(grid) = ui_comp_mouse_focus(*rowp, *colp) {
            if ptr::eq(&*grid, &raw const screen_state().pum_grid) {
                *gridp = grid.handle.get();
                *rowp -= grid.comp_row.get();
                *colp -= grid.comp_col.get();
                return None;
            } else {
                for wp in for_all_windows_ptr() {
                    if !ptr::eq(&raw const wp.w_grid_alloc, &*grid) {
                        continue;
                    }
                    *gridp = grid.handle.get();
                    *rowp -= wp.w_winrow.get() + wp.w_grid.row_offset.get();
                    *colp -= wp.w_wincol.get() + wp.w_grid.col_offset.get();
                    return Some(wp);
                }
            }
        }

        *gridp = DEFAULT_GRID_HANDLE;
    }
    None
}

/// Convert a virtual (screen) column to a character column.
/// The first column is zero.
pub fn vcol2col(wp: &WinInfoInfo, lnum: Linenr, vcol: Colnr, coladdp: Option<&mut Colnr>) -> Colnr {
    wp.with_buf(|buf| {
        crate::memline::with_ml_buf_line(buf, lnum, |line_bytes| {
            let mut csarg = CharsizeArg::new();
            let cstype: CSType = init_charsize_arg(&mut csarg, wp, lnum, line_bytes);
            let mut ci = crate::mbyte::utf_slice2_str_char_info(line_bytes);
            let mut cur_vcol: i32 = 0;
            while cur_vcol < vcol && !ci.ptr.is_empty() {
                let cli = utf_cluster_info(ci);
                let next_vcol = cur_vcol
                    + win_charsize(
                        cstype,
                        cur_vcol,
                        ci.cstr(),
                        ci.chr.value,
                        &mut csarg,
                        cli.cells,
                    )
                    .width;
                if next_vcol > vcol {
                    break;
                }
                cur_vcol = next_vcol;
                ci = cli.next;
            }

            if let Some(coladdp) = coladdp {
                *coladdp = vcol - cur_vcol;
            }
            ci.offset_from_bytes(line_bytes) as Colnr
        })
    })
}

/// Set UI mouse depending on current mode and 'mouse'.
pub fn setmouse() {
    ui_cursor_shape();
    ui_check_mouse();
}

fn set_mouse_topline(wp: &WinInfoInfo) {
    mouse_st(|st| {
        st.orig_topline.set(wp.w_topline.get());
        st.orig_topfill.set(wp.w_topfill.get());
    });
}

/// Return length of line "lnum" for horizontal scrolling.
fn scroll_line_len(lnum: Linenr) -> Colnr {
    let mut col: Colnr = 0;
    let line_rc = crate::memline::ml_get_slice(lnum);
    let mut line = line_rc.as_slice();
    if !line.is_empty() {
        loop {
            let numchar = win_chartabsize(&curwin(), line, col);
            line = &line[crate::mbyte::utfc_slice2len(line)..];
            if line.is_empty() {
                break;
            }
            col += numchar;
        }
    }
    col
}

/// Find longest visible line number.
fn find_longest_lnum() -> Linenr {
    let mut ret: Linenr = 0;

    if curwin().w_topline.get() <= curwin().w_cursor.get().lnum
        && curwin().w_botline.get() > curwin().w_cursor.get().lnum
        && curwin().w_botline.get() <= curbuf().b_ml.ml_line_count.get() + 1
    {
        let mut max: Colnr = 0;

        for lnum in curwin().w_topline.get()..curwin().w_botline.get() {
            let len = scroll_line_len(lnum);
            if len > max {
                max = len;
                ret = lnum;
            } else if len == max
                && (lnum - curwin().w_cursor.get().lnum).abs()
                    < (ret - curwin().w_cursor.get().lnum).abs()
            {
                ret = lnum;
            }
        }
    } else {
        ret = curwin().w_cursor.get().lnum;
    }

    ret
}

/// Check clicked cell on its grid
fn mouse_check_grid(wp: &WinInfoInfo, vcolp: &mut Colnr, flagsp: &mut i32) {
    let mut click_grid = input_state().mouse_grid.get();
    let mut click_row = input_state().mouse_row.get();
    let mut click_col = input_state().mouse_col.get();

    if !mouse_find_win_inner(&mut click_grid, &mut click_row, &mut click_col)
        .is_some_and(|w| w == wp)
        || wp.w_redr_type.get() != 0
    {
        return;
    }
    let mut start_row: i32 = 0;
    let mut start_col: i32 = 0;
    let Some(gp) = crate::grid::grid_adjust_opt(&wp.w_grid, &mut start_row, &mut start_col) else {
        return;
    };
    if gp.handle.get() != click_grid || gp.chars.borrow().is_empty() {
        return;
    }
    click_row += start_row;
    click_col += start_col;
    if click_row < 0 || click_row >= gp.rows.get() || click_col < 0 || click_col >= gp.cols.get() {
        return;
    }

    let off = gp.line_offset.borrow()[click_row as usize] + click_col as usize;
    let col_from_screen = gp.vcols.borrow()[off];

    if col_from_screen >= 0 {
        *vcolp = col_from_screen;
    }

    if col_from_screen == -2 {
        *flagsp |= MOUSE_FOLD_OPEN;
    } else if col_from_screen == -3 {
        *flagsp |= MOUSE_FOLD_CLOSE;
    }
}

/// Resolves a click at `row`/`col` of `wp` to a buffer line and vcol, as `wp` is drawn.
///
/// @return  Whether the click is below the last line.
fn mouse_resolve(
    wp: &WinInfoInfo,
    mut row: i32,
    mut col: i32,
    lnump: &mut Linenr,
    vcolp: &mut Colnr,
    flagsp: &mut i32,
) -> bool {
    let mut col_from_screen: Colnr = -1;
    mouse_check_grid(wp, &mut col_from_screen, flagsp);
    let past_bottom = mouse_comp_pos(wp, &mut row, &mut col, lnump);
    *vcolp = if col_from_screen >= 0 {
        disp_vcol2vcol(wp, *lnump, col_from_screen)
    } else {
        col
    };
    past_bottom
}

/// "getmousepos()" function
pub fn f_getmousepos(_argvars: &mut [TypVal], rettv: &mut TypVal, _fptr: EvalFuncData) {
    let mut row = input_state().mouse_row.get();
    let mut col = input_state().mouse_col.get();
    let mut grid = input_state().mouse_grid.get();
    let mut winid: Varnumber = 0;
    let mut winrow: Varnumber = 0;
    let mut wincol: Varnumber = 0;
    let mut lnum: Linenr = 0;
    let mut column: Varnumber = 0;
    let mut coladd: Colnr = 0;

    let d = tv_dict_alloc_ret(rettv);

    tv_dict_add_nr(
        &d,
        c"screenrow",
        Varnumber::from(input_state().mouse_row.get()) + 1,
    );
    tv_dict_add_nr(
        &d,
        c"screencol",
        Varnumber::from(input_state().mouse_col.get()) + 1,
    );

    if let Some(wp) = mouse_find_win_inner_opt(&mut grid, &mut row, &mut col) {
        let height = wp.w_height.get() + wp.w_hsep_height.get() + wp.w_status_height.get();
        if row < height + wp.w_border_adj[2].get() {
            winid = Varnumber::from(wp.handle);
            winrow = Varnumber::from(row + 1 + wp.w_winrow_off.get());
            wincol = Varnumber::from(col + 1 + wp.w_wincol_off.get());
            if row >= 0 && row < wp.w_height.get() && col >= 0 && col < wp.w_width.get() {
                mouse_comp_pos(&wp, &mut row, &mut col, &mut lnum);
                col = vcol2col(&wp, lnum, col, Some(&mut coladd));
                column = Varnumber::from(col) + 1;
            }
        }
    }
    tv_dict_add_nr(&d, c"winid", winid);
    tv_dict_add_nr(&d, c"winrow", winrow);
    tv_dict_add_nr(&d, c"wincol", wincol);
    tv_dict_add_nr(&d, c"line", Varnumber::from(lnum));
    tv_dict_add_nr(&d, c"column", column);
    tv_dict_add_nr(&d, c"coladd", Varnumber::from(coladd));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_mouse_key_identifies_mouse_events() {
        assert!(is_mouse_key(K_LEFTMOUSE));
        assert!(is_mouse_key(K_LEFTMOUSE_NM));
        assert!(is_mouse_key(K_LEFTDRAG));
        assert!(is_mouse_key(K_LEFTRELEASE));
        assert!(is_mouse_key(K_MOUSEMOVE));
        assert!(is_mouse_key(K_MIDDLEMOUSE));
        assert!(is_mouse_key(K_RIGHTMOUSE));
        assert!(is_mouse_key(K_MOUSEDOWN));
        assert!(is_mouse_key(K_MOUSEUP));
        assert!(is_mouse_key(K_MOUSELEFT));
        assert!(is_mouse_key(K_MOUSERIGHT));
        assert!(is_mouse_key(K_X1MOUSE));
        assert!(is_mouse_key(K_X2RELEASE));
        assert!(!is_mouse_key(b'a' as i32));
        assert!(!is_mouse_key(0));
    }

    #[test]
    fn pos_comparisons_respect_lnum_col_coladd() {
        let p1 = CursorPos {
            lnum: 1,
            col: 2,
            coladd: 0,
        };
        let p2 = CursorPos {
            lnum: 1,
            col: 2,
            coladd: 1,
        };
        let p3 = CursorPos {
            lnum: 2,
            col: 0,
            coladd: 0,
        };
        assert!(lt(p1, p2));
        assert!(lt(p2, p3));
        assert!(!lt(p2, p1));
        assert!(equalpos(p1, p1));
        assert!(ltoreq(p1, p1));
        assert!(ltoreq(p1, p2));
    }
}
