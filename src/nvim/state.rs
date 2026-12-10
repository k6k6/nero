//! Core editor state loop and mode queries (`src/nvim/state.c`).
#![forbid(unsafe_code)]

use crate::autocmd::{
    EVENT_MODECHANGED, EVENT_SAFESTATE, apply_autocmds, apply_autocmds_on_dispatch, has_event,
    is_autocmd_blocked,
};
use crate::drawscreen::{K_OPT_VE_FLAG_BLOCK, setcursor, update_screen};
use crate::eval::typval::{tv_dict_add_str, tv_dict_set_keys_readonly};
use crate::eval::{get_v_event, restore_v_event};
use crate::event::r#loop::main_loop_events;
use crate::event::multiqueue::{multiqueue_empty, multiqueue_get};
use crate::ex_getln::{K_EVENT, cmdline_overstrike, get_cmdline_info};
use crate::globals::*;
use crate::input::{
    char_avail, check_end_reg_executing, may_sync_undo, safe_vgetc, stuff_empty, using_script,
    vpeekc,
};
use crate::insexpand::{ctrl_x_mode_not_defined_yet, ins_compl_active};
use crate::keycodes::get_special_key_name;
use crate::log::{LOGLVL_DBG, logmsg, min_log_level};
use crate::option::get_ve_flags;
use crate::os::input::{input_available, input_get, os_char_avail};
use crate::strings::format_to_buf;
use crate::ui::ui_flush;
use crate::window::WinInfoInfo;
use std::ffi::CStr;

pub const MODE_MAX_LENGTH: usize = 4;

pub const MODE_NORMAL: i32 = 0x01;
pub const MODE_VISUAL: i32 = 0x02;
pub const MODE_OP_PENDING: i32 = 0x04;
pub const MODE_CMDLINE: i32 = 0x08;
pub const MODE_INSERT: i32 = 0x10;
pub const MODE_LANGMAP: i32 = 0x20;
pub const MODE_SELECT: i32 = 0x40;
pub const MODE_TERMINAL: i32 = 0x80;
pub const MAP_ALL_MODES: i32 = 0xff;
pub const REPLACE_FLAG: i32 = 0x100;
pub const MODE_REPLACE: i32 = REPLACE_FLAG | MODE_INSERT;
pub const VREPLACE_FLAG: i32 = 0x200;
pub const MODE_VREPLACE: i32 = REPLACE_FLAG | VREPLACE_FLAG | MODE_INSERT;
pub const MODE_LREPLACE: i32 = REPLACE_FLAG | MODE_LANGMAP;
pub const MODE_NORMAL_BUSY: i32 = 0x1000 | MODE_NORMAL;
pub const MODE_HITRETURN: i32 = 0x2000 | MODE_NORMAL;
pub const MODE_ASKMORE: i32 = 0x3000;
pub const MODE_SETWSIZE: i32 = 0x4000;
pub const MODE_EXTERNCMD: i32 = 0x5000;
pub const MODE_SHOWMATCH: i32 = 0x6000 | MODE_INSERT;

const K_OPT_VE_FLAG_INSERT: u32 = 0x06;

pub trait EditorState {
    fn check(&mut self) -> i32;
    fn execute(&mut self, key: i32) -> i32;
    fn is_prompt(&self) -> bool {
        false
    }
}

use crate::cursor::K_OPT_VE_FLAG_ALL;
use crate::extmark::K_NONE;
use crate::regexp::CTRL_V_CONST;

pub struct SaveVEvent {
    pub sve_did_save: bool,
}

impl SaveVEvent {
    #[inline]
    pub const fn new() -> Self {
        Self {
            sve_did_save: false,
        }
    }
}

impl Default for SaveVEvent {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

std::thread_local! {
    static WAS_SAFE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Blocks until a key is typed or an event (vim.schedule(), timer, RPC request) is queued.
///
/// @return  true if a key is available, false if only an event is.
fn wait_key_or_event() -> bool {
    ui_flush(); // Flush screen updates before blocking.
    input_get(
        None,
        -1,
        input_state().typebuf.tb_change_cnt.get(),
        Some(main_loop_events()),
    );
    input_available() != 0 || multiqueue_empty(main_loop_events())
}

pub fn state_enter<S: EditorState>(s: &mut S) {
    loop {
        // check() counts as waiting: it may peek for typed keys, e.g. ins_redraw().
        let waiting = !s.is_prompt() && is_safe_now();
        let save_state_waiting = input_state().state_waiting.replace(waiting);
        let check_result = s.check();
        input_state().state_waiting.set(save_state_waiting);

        if check_result == 0 {
            break;
        } else if check_result == -1 {
            continue;
        }

        'getkey: loop {
            input_state().state_waiting.set(waiting);
            let key = loop {
                if vpeekc() != 0 || input_state().typebuf.tb_len.get() > 0 {
                    break safe_vgetc();
                } else if !multiqueue_empty(main_loop_events()) {
                    ui_flush();
                    break K_EVENT;
                } else {
                    if screen_state().must_redraw.get() != 0
                        && !msg_state().need_wait_return.get()
                        && (edit_state().state_global.get() & MODE_CMDLINE) == 0
                    {
                        update_screen();
                        setcursor();
                    }
                    if !wait_key_or_event() {
                        break K_EVENT;
                    }
                }
            };
            input_state().state_waiting.set(save_state_waiting);
            if waiting {
                input_state().got_int.set(false); // Absorb the interrupt (see got_int).
            }

            if key == K_EVENT {
                check_end_reg_executing(true);
                may_sync_undo();
            }

            if min_log_level() <= LOGLVL_DBG {
                let special_name;
                let keyname: &CStr = if key == K_EVENT {
                    c"K_EVENT"
                } else {
                    special_name = get_special_key_name(key, input_state().mod_mask.get());
                    &special_name
                };
                logmsg!(
                    LOGLVL_DBG,
                    None,
                    Some(c"state_enter"),
                    97,
                    true,
                    c"input: %s",
                    keyname,
                );
            }

            let execute_result = s.execute(key);
            if execute_result == 0 {
                return;
            } else if execute_result == -1 {
                continue 'getkey;
            }
            break 'getkey;
        }
    }
}

pub fn state_handle_k_event(prompt: bool) {
    loop {
        multiqueue_get(main_loop_events()).dispatch();

        if multiqueue_empty(main_loop_events()) || input_state().got_int.get() {
            return;
        }

        let save_state_waiting = input_state()
            .state_waiting
            .replace(!prompt && is_safe_now()); // Still waiting for user input.
        os_char_avail();
        input_state().state_waiting.set(save_state_waiting);
        if input_available() != 0 {
            return;
        }
    }
}

/// Waits for a key, meanwhile processing events (vim.schedule(), timers, RPC requests), for a prompt
/// that gets keys outside of state_enter() (which passes events to the state as K_EVENT).
///
/// Legacy ui (not ui2/ext_messages): messages from events overwrite the prompt (last message line)
/// and don't prompt again.
///
/// @return  true if a key is available, false if events were processed instead (caller must restore
///          its prompt and call again).
pub fn state_wait_key() -> bool {
    if char_avail() || wait_key_or_event() {
        return true;
    }
    cmdline_state().cmdline_row.set(msg_state().msg_row.get());
    exc_state().may_garbage_collect.set(false); // See nv_event().
    {
        let _no_wait = msg_state().suppress_wait_return();
        state_handle_k_event(true);
    }
    false
}

pub fn virtual_active(wp: &WinInfoInfo) -> bool {
    if (edit_state().state_global.get() & MODE_TERMINAL) != 0 {
        return true;
    }

    let cur_ve_flags = get_ve_flags(wp);

    if cur_ve_flags == K_OPT_VE_FLAG_ALL
        || ((cur_ve_flags & K_OPT_VE_FLAG_INSERT) != 0
            && (edit_state().state_global.get() & MODE_INSERT) != 0)
    {
        return true;
    }

    if edit_state().virtual_op.get() != K_NONE {
        return edit_state().virtual_op.get() != 0;
    }
    (cur_ve_flags & K_OPT_VE_FLAG_BLOCK) != 0
        && edit_state().visual_global.active.get()
        && edit_state().visual_global.mode.get() == CTRL_V_CONST
}

pub fn get_real_state() -> i32 {
    if (edit_state().state_global.get() & MODE_NORMAL) != 0 {
        if edit_state().visual_global.active.get() {
            if edit_state().visual_global.select.get() {
                return MODE_SELECT;
            }
            return MODE_VISUAL;
        } else if edit_state().finish_op.get() {
            return MODE_OP_PENDING;
        }
    }
    edit_state().state_global.get()
}

pub fn get_mode(buf: &mut [u8; MODE_MAX_LENGTH]) -> usize {
    *buf = [0; MODE_MAX_LENGTH];
    let mut i: usize = 0;

    if edit_state().state_global.get() == MODE_HITRETURN
        || edit_state().state_global.get() == MODE_ASKMORE
        || edit_state().state_global.get() == MODE_SETWSIZE
        || ((edit_state().state_global.get() & MODE_CMDLINE) != 0
            && get_cmdline_info().one_key.get())
    {
        buf[i] = b'r';
        i += 1;
        if edit_state().state_global.get() == MODE_ASKMORE {
            buf[i] = b'm';
            i += 1;
        } else if (edit_state().state_global.get() & MODE_CMDLINE) != 0 {
            buf[i] = b'?';
            i += 1;
        }
    } else if edit_state().state_global.get() == MODE_EXTERNCMD {
        buf[i] = b'!';
        i += 1;
    } else if (edit_state().state_global.get() & MODE_INSERT) != 0 {
        if (edit_state().state_global.get() & VREPLACE_FLAG) != 0 {
            buf[i] = b'R';
            i += 1;
            buf[i] = b'v';
            i += 1;
        } else if (edit_state().state_global.get() & REPLACE_FLAG) != 0 {
            buf[i] = b'R';
            i += 1;
        } else {
            buf[i] = b'i';
            i += 1;
        }
        if ins_compl_active() {
            buf[i] = b'c';
            i += 1;
        } else if ctrl_x_mode_not_defined_yet() {
            buf[i] = b'x';
            i += 1;
        }
    } else if (edit_state().state_global.get() & MODE_CMDLINE) != 0
        || cmdline_state().exmode_active.get()
    {
        buf[i] = b'c';
        i += 1;
        if cmdline_state().exmode_active.get() {
            buf[i] = b'v';
            i += 1;
        }
        if (edit_state().state_global.get() & MODE_CMDLINE) != 0 && cmdline_overstrike() {
            buf[i] = b'r';
            i += 1;
        }
    } else if (edit_state().state_global.get() & MODE_TERMINAL) != 0 {
        buf[i] = b't';
        i += 1;
    } else if edit_state().visual_global.active.get() {
        if edit_state().visual_global.select.get() {
            buf[i] = (edit_state().visual_global.mode.get() + (b's' as i32) - (b'v' as i32)) as u8;
            i += 1;
        } else {
            buf[i] = edit_state().visual_global.mode.get() as u8;
            i += 1;
            if edit_state().visual_global.restart_select.get() != 0 {
                buf[i] = b's';
                i += 1;
            }
        }
    } else {
        buf[i] = b'n';
        i += 1;
        if edit_state().finish_op.get() {
            buf[i] = b'o';
            i += 1;
            if edit_state().motion_force.get() != 0 {
                buf[i] = edit_state().motion_force.get() as u8;
                i += 1;
            }
        } else if !curbuf().terminal.get().is_null() {
            buf[i] = b't';
            i += 1;
            if edit_state().restart_edit.get() == b'I' as i32 {
                buf[i] = b'T';
                i += 1;
            }
        } else if edit_state().restart_edit.get() == b'I' as i32
            || edit_state().restart_edit.get() == b'R' as i32
            || edit_state().restart_edit.get() == b'V' as i32
        {
            buf[i] = b'i';
            i += 1;
            buf[i] = edit_state().restart_edit.get() as u8;
            i += 1;
        }
    }

    buf[i] = 0;
    i
}

pub fn may_trigger_modechanged() {
    // Postpone the event (see below) where it cannot run: while interrupted
    // or while autocommands are blocked.
    if !has_event(EVENT_MODECHANGED) || input_state().got_int.get() || is_autocmd_blocked() {
        return;
    }

    let mut curr_mode: [u8; MODE_MAX_LENGTH] = [0; MODE_MAX_LENGTH];
    let mut pattern_buf: [u8; 2 * MODE_MAX_LENGTH] = [0; 2 * MODE_MAX_LENGTH];

    get_mode(&mut curr_mode);
    let old_mode = edit_state().last_mode.get();
    if curr_mode == old_mode {
        return;
    }

    let curr_cstr = CStr::from_bytes_until_nul(&curr_mode).unwrap_or(c"");
    let old_cstr = CStr::from_bytes_until_nul(&old_mode).unwrap_or(c"");

    let mut save_v_event: SaveVEvent = SaveVEvent::new();
    let v_event = get_v_event(&mut save_v_event);
    tv_dict_add_str(&v_event, c"new_mode", Some(curr_cstr));
    tv_dict_add_str(&v_event, c"old_mode", Some(old_cstr));
    tv_dict_set_keys_readonly(&v_event);

    format_to_buf!(&mut pattern_buf[..], c"%s:%s", old_cstr, curr_cstr,);

    // `old_mode` is the mode that the last event reported (`:help
    // ModeChanged`). Record the mode only when the event runs, and before its
    // autocommands, which can change the mode and report it again. A skipped
    // event is postponed: the next call reports the net change, so changes
    // undone in between are not reported.
    apply_autocmds_on_dispatch(
        EVENT_MODECHANGED,
        Some(crate::memory::bytes_as_cstr(&pattern_buf)),
        None,
        false,
        curbuf_opt().as_deref(),
        &|| edit_state().last_mode.set(curr_mode),
    );

    restore_v_event(&v_event, &mut save_v_event);
}

#[inline]
fn is_safe_now() -> bool {
    stuff_empty()
        && input_state().typebuf.tb_len.get() == 0
        && !using_script()
        && cmdline_state().global_busy.get() == 0
        && input_state().ex_normal_busy.get() == 0
        && !exc_state().debug_mode.get()
}

pub fn may_trigger_safestate(safe: bool) {
    let is_safe = safe && is_safe_now();

    if WAS_SAFE.get() != is_safe && min_log_level() <= LOGLVL_DBG {
        let msg: &CStr = if is_safe {
            c"SafeState: Start triggering"
        } else {
            c"SafeState: Stop triggering"
        };
        logmsg!(
            LOGLVL_DBG,
            None,
            Some(c"may_trigger_safestate"),
            307,
            true,
            c"%s",
            msg,
        );
    }
    if is_safe {
        apply_autocmds(EVENT_SAFESTATE, None, None, false, curbuf_opt().as_deref());
    }
    WAS_SAFE.set(is_safe);
}

pub fn state_no_longer_safe(reason: Option<&CStr>) {
    if WAS_SAFE.get()
        && let Some(reason) = reason
        && min_log_level() <= LOGLVL_DBG
    {
        logmsg!(
            LOGLVL_DBG,
            None,
            Some(c"state_no_longer_safe"),
            320,
            true,
            c"SafeState reset: %s",
            reason,
        );
    }
    WAS_SAFE.set(false);
}

pub fn get_was_safe_state() -> bool {
    WAS_SAFE.get()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_state_reset_clears_was_safe() {
        state_no_longer_safe(None);
        assert!(!get_was_safe_state());
    }
}
