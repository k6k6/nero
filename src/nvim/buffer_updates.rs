//! Buffer update event notifications and Lua callbacks (`src/nvim/buffer_updates.c`).
#![forbid(unsafe_code)]

use crate::api::buffer::{LUA_INTERNAL_CALL, buf_collect_lines};
use crate::api::private::helpers::{OBJECT_NIL, array_obj, boolean_obj, buffer_obj, integer_obj};
use crate::api::private::validate::{Array, Object};
use crate::buffer::{BufUpdateCallbacks, FileBuf, buf_get_changedtick};
use crate::cursor::{Colnr, Linenr};
use crate::extmark::Bcount;
use crate::globals::*;
use crate::log::logmsg;
use crate::lua::converter::LUA_NOREF;
use crate::lua::executor::{K_RET_NIL_BOOL, nlua_call_ref_log_err};
use crate::memline::ml_flush_deleted_bytes;
use crate::msgpack_rpc::channel::rpc_send_event;
use crate::msgpack_rpc::packer::Integer;

const LOG_ERROR: i32 = 3;

#[inline]
pub fn luaret_truthy(res: Object) -> bool {
    matches!(res, Object::Boolean(true))
}

fn textlock_wrap<F: FnOnce()>(f: F) {
    let save_cursor = curwin().w_cursor.get();
    {
        let _textlock = input_state().lock_text();
        f();
    }
    curwin().w_cursor.set(save_cursor);
}

pub fn buf_updates_register(
    buf: &FileBuf,
    channel_id: u64,
    cb: BufUpdateCallbacks,
    send_buffer: bool,
) -> bool {
    if buf.b_ml.ml_mfp.borrow().is_none() {
        return false;
    }

    if channel_id == LUA_INTERNAL_CALL {
        let utf_sizes = cb.utf_sizes;
        buf.push_update_callback(cb);
        if utf_sizes {
            buf.update_need_codepoints.set(true);
        }
        return true;
    }

    if buf.update_channels_contains(channel_id) {
        return true;
    }

    buf.push_update_channel(channel_id);

    if send_buffer {
        let line_count = buf.b_ml.ml_line_count.get() as usize;
        let mut linedata = Array::new();
        if line_count > 0 {
            linedata = Array::with_push_capacity(line_count);
            buf_collect_lines(
                buf,
                line_count,
                1,
                0,
                true,
                &mut linedata,
                std::ptr::null_mut(),
            );
        }

        let mut items = [
            buffer_obj(buf.b_fnum.get()),
            integer_obj(buf_get_changedtick(buf)),
            integer_obj(0),
            integer_obj(-1),
            array_obj(linedata),
            boolean_obj(false),
        ];
        let args = Array::from_slice(&mut items[..6]);

        rpc_send_event(channel_id, c"nvim_buf_lines_event", args);
    } else {
        buf_updates_changedtick_single(buf, channel_id);
    }

    true
}

pub fn buf_updates_active(buf: &FileBuf) -> bool {
    buf.has_update_channels() || buf.has_update_callbacks()
}

pub fn buf_updates_send_end(buf: &FileBuf, channelid: u64) {
    let mut items = [buffer_obj(buf.b_fnum.get())];
    let args = Array::from_slice(&mut items[..1]);
    rpc_send_event(channelid, c"nvim_buf_detach_event", args);
}

pub fn buf_updates_unregister(buf: &FileBuf, channelid: u64) {
    let size = buf.update_channels_len();
    if size == 0 {
        return;
    }

    buf.with_update_channels_mut(|channels| channels.retain(|&id| id != channelid));
    if buf.update_channels_len() < size {
        buf_updates_send_end(buf, channelid);
        if !buf.has_update_channels() {
            buf.clear_update_channels();
        }
    }
}

pub fn buf_free_callbacks(buf: &FileBuf) {
    buf.clear_update_channels();
    buf.clear_update_callbacks();
}

pub fn buf_updates_unload(buf: &FileBuf, can_reload: bool) {
    let channels = buf.take_update_channels();
    for channelid in channels {
        buf_updates_send_end(buf, channelid);
    }

    let mut i = 0usize;
    while let Some((on_reload, on_detach)) =
        buf.with_update_callback_at(i, |cb| (cb.on_reload, cb.on_detach))
    {
        let mut thecb = LUA_NOREF;
        let mut keep = false;

        if can_reload && on_reload != LUA_NOREF {
            keep = true;
            thecb = on_reload;
        } else if on_detach != LUA_NOREF {
            thecb = on_detach;
        }

        if thecb != LUA_NOREF {
            let mut items = [buffer_obj(buf.b_fnum.get())];
            let args = Array::from_slice(&mut items[..1]);

            textlock_wrap(|| {
                nlua_call_ref_log_err(
                    thecb,
                    Some(if keep { c"reload" } else { c"detach" }),
                    args,
                    0,
                );
            });
        }

        if keep {
            i += 1;
        } else {
            buf.remove_update_callback(i);
        }
    }
    if !buf.has_update_callbacks() {
        buf.clear_update_callbacks();
    }
}

pub fn buf_updates_send_changes(
    buf: &FileBuf,
    firstline: Linenr,
    num_added: i64,
    num_removed: i64,
) {
    let mut deleted_codepoints: usize = 0;
    let mut deleted_codeunits: usize = 0;
    let deleted_bytes =
        ml_flush_deleted_bytes(buf, &mut deleted_codepoints, &mut deleted_codeunits);

    if !buf_updates_active(buf) {
        return;
    }

    let send_tick = !(cmdline_state().cmdpreview.get()
        && (std::ptr::from_ref(buf).cast_mut()) == workspace_state().curbuf.get().as_ptr());
    let mut badchannelid: u64 = 0;
    let mut linedata = Array::new();
    if num_added > 0 && buf.has_update_channels() {
        linedata = Array::with_push_capacity(num_added as usize);
        buf_collect_lines(
            buf,
            num_added as usize,
            firstline,
            0,
            true,
            &mut linedata,
            std::ptr::null_mut(),
        );
    }

    let channels = buf.clone_update_channels();
    for &channelid in &channels {
        let mut items = [
            buffer_obj(buf.b_fnum.get()),
            if send_tick {
                integer_obj(buf_get_changedtick(buf))
            } else {
                OBJECT_NIL
            },
            integer_obj(i64::from(firstline - 1)),
            integer_obj(i64::from(firstline - 1) + num_removed),
            array_obj(linedata.clone()),
            boolean_obj(false),
        ];
        let args = Array::from_slice(&mut items[..6]);
        if !rpc_send_event(channelid, c"nvim_buf_lines_event", args) {
            badchannelid = channelid;
        }
    }

    if badchannelid != 0 {
        logmsg!(
            LOG_ERROR,
            None,
            Some(c"buf_updates_send_changes"),
            268,
            true,
            c"Disabling buffer updates for dead channel %llu",
            badchannelid,
        );
        buf_updates_unregister(buf, badchannelid);
    }
    let mut i = 0usize;
    while let Some((on_lines, preview, utf_sizes)) =
        buf.with_update_callback_at(i, |cb| (cb.on_lines, cb.preview, cb.utf_sizes))
    {
        let mut keep = true;
        if on_lines != LUA_NOREF && (preview || !cmdline_state().cmdpreview.get()) {
            let mut items = [
                buffer_obj(buf.b_fnum.get()),
                if send_tick {
                    integer_obj(buf_get_changedtick(buf))
                } else {
                    OBJECT_NIL
                },
                integer_obj(i64::from(firstline - 1)),
                integer_obj(i64::from(firstline - 1) + num_removed),
                integer_obj(i64::from(firstline - 1) + num_added),
                integer_obj(deleted_bytes as Integer),
                integer_obj(deleted_codepoints as Integer),
                integer_obj(deleted_codeunits as Integer),
            ];
            let args = Array::from_slice(&mut items[..if utf_sizes { 8 } else { 6 }]);

            let mut res = OBJECT_NIL;
            textlock_wrap(|| {
                res = nlua_call_ref_log_err(on_lines, Some(c"lines"), args, K_RET_NIL_BOOL);
            });

            if luaret_truthy(res) {
                keep = false;
            }
        }
        if keep {
            i += 1;
        } else {
            buf.remove_update_callback(i);
        }
    }
}

pub fn buf_updates_send_splice(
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
) {
    if !buf_updates_active(buf) || (old_byte == 0 && new_byte == 0) {
        return;
    }

    let mut i = 0usize;
    while let Some((on_bytes, preview)) =
        buf.with_update_callback_at(i, |cb| (cb.on_bytes, cb.preview))
    {
        let mut keep = true;
        if on_bytes != LUA_NOREF && (preview || !cmdline_state().cmdpreview.get()) {
            let mut items = [
                buffer_obj(buf.b_fnum.get()),
                integer_obj(buf_get_changedtick(buf)),
                integer_obj(i64::from(start_row)),
                integer_obj(i64::from(start_col)),
                integer_obj(start_byte as Integer),
                integer_obj(i64::from(old_row)),
                integer_obj(i64::from(old_col)),
                integer_obj(old_byte as Integer),
                integer_obj(i64::from(new_row)),
                integer_obj(i64::from(new_col)),
                integer_obj(new_byte as Integer),
            ];
            let args = Array::from_slice(&mut items[..11]);

            let mut res = OBJECT_NIL;
            textlock_wrap(|| {
                res = nlua_call_ref_log_err(on_bytes, Some(c"bytes"), args, K_RET_NIL_BOOL);
            });

            if luaret_truthy(res) {
                keep = false;
            }
        }
        if keep {
            i += 1;
        } else {
            buf.remove_update_callback(i);
        }
    }
}

pub fn buf_updates_changedtick(buf: &FileBuf) {
    let len = buf.update_channels_len();
    for idx in 0..len {
        let channel_id = buf.update_channel_at(idx);
        buf_updates_changedtick_single(buf, channel_id);
    }

    let mut i = 0usize;
    while let Some(on_changedtick) = buf.with_update_callback_at(i, |cb| cb.on_changedtick) {
        let mut keep = true;
        if on_changedtick != LUA_NOREF {
            let mut items = [
                buffer_obj(buf.b_fnum.get()),
                integer_obj(buf_get_changedtick(buf)),
            ];
            let args = Array::from_slice(&mut items[..2]);

            let mut res = OBJECT_NIL;
            textlock_wrap(|| {
                res = nlua_call_ref_log_err(
                    on_changedtick,
                    Some(c"changedtick"),
                    args,
                    K_RET_NIL_BOOL,
                );
            });

            if luaret_truthy(res) {
                keep = false;
            }
        }
        if keep {
            i += 1;
        } else {
            buf.remove_update_callback(i);
        }
    }
}

pub fn buf_updates_changedtick_single(buf: &FileBuf, channel_id: u64) {
    let mut items = [
        buffer_obj(buf.b_fnum.get()),
        integer_obj(buf_get_changedtick(buf)),
    ];
    let args = Array::from_slice(&mut items[..2]);
    rpc_send_event(channel_id, c"nvim_buf_changedtick_event", args);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn luaret_truthy_checks_boolean_true() {
        assert!(luaret_truthy(boolean_obj(true)));
        assert!(!luaret_truthy(boolean_obj(false)));
        assert!(!luaret_truthy(OBJECT_NIL));
        assert!(!luaret_truthy(integer_obj(1)));
    }
}
