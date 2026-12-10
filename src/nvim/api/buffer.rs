#![forbid(unsafe_code)]

//! Buffer API functions (`src/nvim/api/buffer.c`).

use crate::api::deprecated::KeyDictEmpty;
use crate::api::private::helpers::{
    MAXLNUM, OBJECT_NIL, add_c, api_error, boolean_obj, buf_get_text, cstr_as_string,
    dict_get_value, dict_set_var, find_buffer_by_handle, has_key, integer_obj, normalize_index,
    put_c, set_mark, static_cstr_as_obj, string_obj, try_wrap, try_wrap_err,
};
use crate::api::private::validate::{
    Array, Dict, Error, ErrorType, NvimString, Object, api_err_invalid, api_err_range,
};
use crate::api::tabpage::Buffer;
use crate::buffer::{
    BufUpdateCallbacks, DOBUF_FIRST, DOBUF_UNLOAD, DOBUF_WIPE, FileBuf, buf_ensure_loaded,
    do_buffer,
};
use crate::buffer_updates::{buf_updates_register, buf_updates_unregister};
use crate::change::changed_lines;
use crate::context::{CtxSwitch, ctx_restore, ctx_switch};
use crate::cursor::{
    Colnr, CursorPos, Linenr, check_cursor_col, check_cursor_lnum, check_visual_pos,
};
use crate::eval::vars::MAXCOL;
use crate::ex_cmds::rename_buffer;
use crate::extmark::{Bcount, K_EXTMARK_NOOP, K_EXTMARK_UNDO, extmark_splice};
use crate::globals::*;
use crate::highlight::OptionalKeys;
use crate::lua::converter::{Boolean, LUA_NOREF, LuaRef, lua_State, lua_push_bytes};
use crate::lua::executor::{K_RET_MULTI_STACK, nlua_call_ref};
use crate::mapping::{MAPTYPE_MAP, MAPTYPE_UNMAP, MAPTYPE_UNMAP_LHS, keymap_array, modify_keymap};
use crate::mark::{K_MARK_ADJUST_API, K_MARK_ALL_NO_RESOLVE, mark_adjust_buf, mark_get};
use crate::marktree::K_MTMETA_LINES;
use crate::memline::{
    ML_LINE_DIRTY, ml_append_buf, ml_delete_buf, ml_find_line_or_offset, ml_get_buf_len,
    ml_get_buf_shared,
};
use crate::r#move::{changed_cline_bef_curs, invalidate_botline_win, update_topline};
use crate::msgpack_rpc::packer::Integer;
use crate::ops::get_region_bytecount;
use crate::option_vars::*;
use crate::path::fix_fname;
use crate::undo::{ChangeRefused, Prepared, u_prepare_change, u_save_buf, with_uhp};
use crate::window::{VALID_BOTLINE_AP, WinInfoInfo};

use crate::search::FORWARD;

pub(crate) const INTERNAL_CALL_MASK: u64 = 1u64 << 63;
pub(crate) const VIML_INTERNAL_CALL: u64 = INTERNAL_CALL_MASK;
pub(crate) const LUA_INTERNAL_CALL: u64 = VIML_INTERNAL_CALL + 1;

const KEYSET_OPTIDX_BUF_ATTACH_ON_BYTES: u64 = 2;
const KEYSET_OPTIDX_BUF_ATTACH_ON_LINES: u64 = 3;
const KEYSET_OPTIDX_BUF_ATTACH_ON_DETACH: u64 = 5;
const KEYSET_OPTIDX_BUF_ATTACH_ON_RELOAD: u64 = 6;
const KEYSET_OPTIDX_BUF_ATTACH_ON_CHANGEDTICK: u64 = 7;

#[derive(Default)]
pub struct KeyDictBufAttach {
    pub is_set_buf_attach: OptionalKeys,
    pub on_lines: LuaRef,
    pub on_bytes: LuaRef,
    pub on_changedtick: LuaRef,
    pub on_detach: LuaRef,
    pub on_reload: LuaRef,
    pub utf_sizes: Boolean,
    pub preview: Boolean,
}

#[derive(Default)]
pub struct KeyDictKeymap {
    pub is_set_keymap: OptionalKeys,
    pub noremap: Boolean,
    pub nowait: Boolean,
    pub silent: Boolean,
    pub script: Boolean,
    pub expr: Boolean,
    pub unique: Boolean,
    pub callback: LuaRef,
    pub desc: NvimString,
    pub replace_keycodes: Boolean,
}

#[derive(Default)]
pub struct KeyDictKeymapDel {
    pub is_set_keymap_del: OptionalKeys,
    pub lhs: Boolean,
}

#[derive(Default)]
pub struct KeyDictBufDelete {
    pub is_set_buf_delete: OptionalKeys,
    pub force: Boolean,
    pub unload: Boolean,
}

use crate::regexp::CTRL_V_CONST;
use crate::state::MODE_INSERT;

// @brief <pre>help
// For more information on buffers, see |buffers|.
//
// Unloaded Buffers: ~
//
// Buffers may be unloaded by the |:bunload| command or the buffer's
// 'bufhidden' option. When a buffer is unloaded its file contents are freed
// from memory and vim cannot operate on the buffer lines until it is reloaded
// (usually by opening the buffer again in a new window). API methods such as
// |nvim_buf_get_lines()| and |nvim_buf_line_count()| will be affected.
//
// You can use |nvim_buf_is_loaded()| or |nvim_buf_line_count()| to check
// whether a buffer is loaded.
// </pre>

/// Ensures that a buffer is loaded.
// DLLEXPORT FileBuf *api_buf_ensure_loaded(Buffer buf, Error *err);
pub fn api_buf_ensure_loaded(buf: Buffer) -> Result<crate::globals::BufPtr, Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;

    if b.b_ml.ml_mfp.borrow().is_none() && !buf_ensure_loaded(&b) {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Failed to load buffer",
        ));
    }

    Ok(b)
}

/// Returns the number of lines in the given buffer.
///
/// @param buf   Buffer id, or 0 for current buffer
/// @param[out] err Error details, if any
/// @return Line count, or 0 for unloaded buffer. |api-buffer|
// DLLEXPORT Integer nvim_buf_line_count(Buffer buf, Error *err)
//   FUNC_API_SINCE(1);
pub fn nvim_buf_line_count(buf: Buffer) -> Result<Integer, Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;
    if b.b_ml.ml_mfp.borrow().is_none() {
        return Ok(0);
    }
    Ok(i64::from(b.b_ml.ml_line_count.get()))
}

/// Activates |api-buffer-updates| events on a channel, or as Lua callbacks.
///
/// Example (Lua): capture buffer updates in a global `events` variable
/// (use "vim.print(events)" to see its contents):
///
/// ```lua
/// events = {}
/// vim.api.nvim_buf_attach(0, false, {
///   on_lines = function(...)
///     table.insert(events, {...})
///   end,
/// })
/// ```
///
/// @see |nvim_buf_detach()|
/// @see |api-buffer-updates-lua|
///
/// @param channel_id
/// @param buf Buffer id, or 0 for current buffer
/// @param send_buffer True if the initial notification should contain the
///        whole buffer: first notification will be `nvim_buf_lines_event`.
///        Else the first notification will be `nvim_buf_changedtick_event`.
///        Not for Lua callbacks.
/// @param  opts  Optional parameters.
///             - on_bytes: Called on granular changes (compared to on_lines). Not called on buffer
///               reload (`:checktime`, `:edit`, …), see `on_reload`. Returning [lua-truthy] deletes
///               the callback. Args:
///               - the string "bytes"
///               - buffer id
///               - b:changedtick
///               - start row of the changed text (zero-indexed)
///               - start column of the changed text
///               - byte offset of the changed text (from the start of
///                   the buffer)
///               - old end row of the changed text (offset from start row)
///               - old end column of the changed text
///                 (if old end row = 0, offset from start column)
///               - old end byte length of the changed text
///               - new end row of the changed text (offset from start row)
///               - new end column of the changed text
///                 (if new end row = 0, offset from start column)
///               - new end byte length of the changed text
///             - on_changedtick: Called on [changetick] increment without text change. Args:
///               - the string "changedtick"
///               - buffer id
///               - b:changedtick
///             - on_detach: Called on detach, or when the buffer is unloaded or deleted. Not called
///               when a callback returns [lua-truthy] to delete itself. Args:
///               - the string "detach"
///               - buffer id
///             - on_lines: Called on linewise changes. Not called on buffer reload (`:checktime`,
///               `:edit`, …), see `on_reload`. Returning [lua-truthy] deletes the callback. Args:
///               - the string "lines"
///               - buffer id
///               - b:changedtick
///               - first line that changed (zero-indexed)
///               - last line that was changed
///               - last line in the updated range
///               - byte count of previous contents
///               - deleted_codepoints (if `utf_sizes` is true)
///               - deleted_codeunits (if `utf_sizes` is true)
///             - on_reload: Called on whole-buffer load (`:checktime`, `:edit`, …). Clients should
///               typically re-fetch the entire buffer contents. Args:
///               - the string "reload"
///               - buffer id
///             - preview: also attach to command preview (i.e. 'inccommand')
///               events.
///             - utf_sizes: include UTF-32 and UTF-16 size of the replaced
///               region, as args to `on_lines`.
/// @param[out] err Error details, if any
/// @return False if attach failed (invalid parameter, or buffer isn't loaded);
///         otherwise True.
// DLLEXPORT Boolean nvim_buf_attach(uint64_t channel_id, Buffer buf, Boolean send_buffer,
//                                   Dict(buf_attach) *opts, Error *err)
//   FUNC_API_SINCE(4);
pub fn nvim_buf_attach(
    channel_id: u64,
    buf: Buffer,
    send_buffer: Boolean,
    opts: &mut KeyDictBufAttach,
) -> Result<Boolean, Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;

    let mut cb = BufUpdateCallbacks {
        on_lines: LUA_NOREF,
        on_bytes: LUA_NOREF,
        on_changedtick: LUA_NOREF,
        on_detach: LUA_NOREF,
        on_reload: LUA_NOREF,
        utf_sizes: false,
        preview: false,
    };

    if channel_id == LUA_INTERNAL_CALL {
        let mask = opts.is_set_buf_attach;
        if has_key(mask, KEYSET_OPTIDX_BUF_ATTACH_ON_LINES) {
            cb.on_lines = opts.on_lines;
            opts.on_lines = LUA_NOREF;
        }
        if has_key(mask, KEYSET_OPTIDX_BUF_ATTACH_ON_BYTES) {
            cb.on_bytes = opts.on_bytes;
            opts.on_bytes = LUA_NOREF;
        }
        if has_key(mask, KEYSET_OPTIDX_BUF_ATTACH_ON_CHANGEDTICK) {
            cb.on_changedtick = opts.on_changedtick;
            opts.on_changedtick = LUA_NOREF;
        }
        if has_key(mask, KEYSET_OPTIDX_BUF_ATTACH_ON_DETACH) {
            cb.on_detach = opts.on_detach;
            opts.on_detach = LUA_NOREF;
        }
        if has_key(mask, KEYSET_OPTIDX_BUF_ATTACH_ON_RELOAD) {
            cb.on_reload = opts.on_reload;
            opts.on_reload = LUA_NOREF;
        }
        cb.utf_sizes = opts.utf_sizes;
        cb.preview = opts.preview;
    }

    Ok(buf_updates_register(&b, channel_id, cb, send_buffer))
}

/// Deactivates buffer-update events on the channel.
///
/// @see |nvim_buf_attach()|
/// @see |api-lua-detach| for detaching Lua callbacks
///
/// @param channel_id
/// @param buf Buffer id, or 0 for current buffer
/// @param[out] err Error details, if any
/// @return False if detach failed (because the buffer isn't loaded);
///         otherwise True.
// DLLEXPORT Boolean nvim_buf_detach(uint64_t channel_id, Buffer buf, Error *err)
//   FUNC_API_SINCE(4) FUNC_API_REMOTE_ONLY;
pub fn nvim_buf_detach(channel_id: u64, buf: Buffer) -> Result<Boolean, Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;
    buf_updates_unregister(&b, channel_id);
    Ok(true)
}

/// Gets a line-range from the buffer.
///
/// Indexing is zero-based, end-exclusive. Negative indices are interpreted
/// as length+1+index: -1 refers to the index past the end. So to get the
/// last element use start=-2 and end=-1.
///
/// Out-of-bounds indices are clamped to the nearest valid value, unless
/// `strict_indexing` is set.
///
/// @see |nvim_buf_get_text()|
///
/// @param channel_id
/// @param buf           Buffer id, or 0 for current buffer
/// @param start            First line index
/// @param end              Last line index, exclusive
/// @param strict_indexing  Whether out-of-bounds should be an error.
/// @param[out] err         Error details, if any
/// @return Lines, or empty array for unloaded buffer. |api-lines|
// DLLEXPORT ArrayOf(String) nvim_buf_get_lines(uint64_t channel_id, Buffer buf, Integer start,
//                                              Integer end, Boolean strict_indexing, Arena *arena,
//                                              lua_State *lstate, Error *err)
//   FUNC_API_SINCE(1);
pub fn nvim_buf_get_lines(
    channel_id: u64,
    buf: Buffer,
    mut start: Integer,
    mut end: Integer,
    strict_indexing: Boolean,
    lstate: *mut lua_State,
) -> Result<Array, Error> {
    let mut rv = Array::new();
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;

    if b.b_ml.ml_mfp.borrow().is_none() {
        init_line_array(lstate, &mut rv, 0);
        return Ok(rv);
    }

    let mut oob = false;
    start = normalize_index(&b, start, true, &mut oob);
    end = normalize_index(&b, end, true, &mut oob);

    if strict_indexing && oob {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"%s",
            c"Index out of bounds",
        ));
    }

    let size = if end >= start {
        (end - start) as usize
    } else {
        0
    };

    init_line_array(lstate, &mut rv, size);

    buf_collect_lines(
        &b,
        size,
        start as Linenr,
        0,
        channel_id != VIML_INTERNAL_CALL,
        &mut rv,
        lstate,
    );

    Ok(rv)
}

/// Sets (replaces) a line-range in the buffer.
///
/// Indexing is zero-based, end-exclusive. Negative indices are interpreted
/// as length+1+index: -1 refers to the index past the end. So to change
/// or delete the last line use start=-2 and end=-1.
///
/// To insert lines at a given index, set `start` and `end` to the same index.
/// To delete a range of lines, set `lines` to an empty array.
///
/// Out-of-bounds indices are clamped to the nearest valid value, unless
/// `strict_indexing` is set.
///
/// @see |nvim_buf_set_text()|
///
/// @param channel_id
/// @param buf           Buffer id, or 0 for current buffer
/// @param start            First line index
/// @param end              Last line index, exclusive
/// @param strict_indexing  Whether out-of-bounds should be an error.
/// @param lines            List of lines |api-lines|, or a multiline String |api-string|: `"a\nb\n"` => `{ "a", "b" }`.
/// @param[out] err         Error details, if any
// DLLEXPORT void nvim_buf_set_lines(uint64_t channel_id, Buffer buf, Integer start, Integer end,
//                                   Boolean strict_indexing, Union(String, ArrayOf(String)) lines,
//                                   Arena *arena, Error *err)
//   FUNC_API_SINCE(1)
//   FUNC_API_TEXTLOCK;
pub fn nvim_buf_set_lines(
    channel_id: u64,
    buf: Buffer,
    mut start: Integer,
    mut end: Integer,
    strict_indexing: Boolean,
    lines: Object,
) -> Result<(), Error> {
    let b = api_buf_ensure_loaded(buf)?;

    let mut oob = false;
    start = normalize_index(&b, start, true, &mut oob);
    end = normalize_index(&b, end, true, &mut oob);

    if strict_indexing && oob {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"%s",
            c"Index out of bounds",
        ));
    }
    if start > end {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"%s",
            c"'start' is higher than 'end'",
        ));
    }

    enum ReplLines<'a> {
        Slices(Vec<&'a [u8]>),
        Objects(&'a [Object]),
    }

    let disallow_nl = channel_id != VIML_INTERNAL_CALL;
    let repl_lines = match &lines {
        Object::String(str_) => {
            let mut bytes = str_.as_bytes();
            if bytes.is_empty() {
                ReplLines::Slices(Vec::new())
            } else {
                if bytes.last() == Some(&b'\n') {
                    bytes = &bytes[..bytes.len() - 1];
                }
                let count = 1 + bytes.iter().filter(|&&b| b == b'\n').count();
                let mut slices = Vec::with_capacity(count);
                for line in bytes.split(|&b| b == b'\n') {
                    slices.push(line);
                }
                ReplLines::Slices(slices)
            }
        }
        Object::Array(arr) => {
            crate::api::private::validate::check_string_array(arr, c"lines", disallow_nl)?;
            ReplLines::Objects(arr.as_slice())
        }
        other => {
            return Err(crate::api::private::validate::api_err_exp(
                c"lines",
                c"String or Array",
                Some(crate::api::private::helpers::api_typename(other.obj_type())),
            ));
        }
    };

    let new_len = match &repl_lines {
        ReplLines::Slices(s) => s.len(),
        ReplLines::Objects(o) => o.len(),
    };
    let old_len = (end - start) as usize;
    let mut extra: isize = 0;

    try_wrap_err(|| {
        if !b.b_p_ma.get() {
            return Err(api_error!(
                ErrorType::ErrorTypeException,
                c"Buffer is not 'modifiable'",
            ));
        }

        if !u_save_buf(&b, (start - 1) as Linenr, end as Linenr) {
            return Err(api_error!(
                ErrorType::ErrorTypeException,
                c"Failed to save undo information",
            ));
        }

        let deleted_bytes = get_region_bytecount(&b, start as Linenr, end as Linenr, 0, 0);

        let to_delete = old_len.saturating_sub(new_len);
        for _ in 0..to_delete {
            if !ml_delete_buf(&b, start as Linenr, false) {
                return Err(api_error!(
                    ErrorType::ErrorTypeException,
                    c"Failed to delete line",
                ));
            }
        }

        if to_delete > 0 {
            extra -= to_delete as isize;
        }

        let to_replace = old_len.min(new_len);
        let mut inserted_bytes: Bcount = 0;
        let mut scratch: Vec<u8> = Vec::new();
        for i in 0..to_replace {
            let lnum = start + (i as i64);
            if lnum >= MAXLNUM {
                return Err(api_error!(
                    ErrorType::ErrorTypeValidation,
                    c"%s",
                    c"Index out of bounds",
                ));
            }

            let raw: &[u8] = match &repl_lines {
                ReplLines::Slices(s) => s[i],
                ReplLines::Objects(o) => {
                    let item = &o[i];
                    if let Some(rc_cstr) = item
                        .as_string()
                        .and_then(|value| value.to_rc_cstr_if_clean())
                    {
                        let len = rc_cstr.to_bytes().len();
                        if !crate::memline::ml_replace_buf_cstr(&b, lnum as Linenr, rc_cstr) {
                            return Err(api_error!(
                                ErrorType::ErrorTypeException,
                                c"Failed to replace line",
                            ));
                        }
                        inserted_bytes += len as Bcount + 1;
                        continue;
                    }
                    item.as_string().expect("string Object").as_bytes()
                }
            };

            let line: &[u8] = if raw.contains(&0) {
                scratch.clear();
                scratch.extend_from_slice(raw);
                for byte in &mut scratch {
                    if *byte == 0 {
                        *byte = b'\n';
                    }
                }
                &scratch
            } else {
                raw
            };

            if !crate::memline::ml_replace_buf_len(
                &b,
                lnum as Linenr,
                line,
                line.len(),
                false,
                true,
            ) {
                return Err(api_error!(
                    ErrorType::ErrorTypeException,
                    c"Failed to replace line",
                ));
            }

            inserted_bytes += line.len() as Bcount + 1;
        }

        for i in to_replace..new_len {
            let lnum = start + (i as i64) - 1;
            if lnum >= MAXLNUM {
                return Err(api_error!(
                    ErrorType::ErrorTypeValidation,
                    c"%s",
                    c"Index out of bounds",
                ));
            }

            let raw: &[u8] = match &repl_lines {
                ReplLines::Slices(s) => s[i],
                ReplLines::Objects(o) => {
                    let item = &o[i];
                    if let Some(rc_cstr) = item
                        .as_string()
                        .and_then(|value| value.to_rc_cstr_if_clean())
                    {
                        let len = rc_cstr.to_bytes().len();
                        if !crate::memline::ml_append_buf_cstr(&b, lnum as Linenr, rc_cstr, false) {
                            return Err(api_error!(
                                ErrorType::ErrorTypeException,
                                c"Failed to insert line",
                            ));
                        }
                        inserted_bytes += len as Bcount + 1;
                        extra += 1;
                        continue;
                    }
                    item.as_string().expect("string Object").as_bytes()
                }
            };

            let line: &[u8] = if raw.contains(&0) {
                scratch.clear();
                scratch.extend_from_slice(raw);
                for byte in &mut scratch {
                    if *byte == 0 {
                        *byte = b'\n';
                    }
                }
                &scratch
            } else {
                raw
            };

            if !ml_append_buf(&b, lnum as Linenr, line, (line.len() + 1) as Colnr, false) {
                return Err(api_error!(
                    ErrorType::ErrorTypeException,
                    c"Failed to insert line",
                ));
            }

            inserted_bytes += line.len() as Bcount + 1;
            extra += 1;
        }

        let adjust = if end > start { MAXLNUM as Linenr } else { 0 };
        mark_adjust_buf(
            &b,
            start as Linenr,
            (end - 1) as Linenr,
            adjust,
            extra as Linenr,
            true,
            K_MARK_ADJUST_API,
            K_EXTMARK_NOOP,
        );

        if edit_state().visual_global.active.get()
            && workspace_state().curbuf.get() == b
            && edit_state().visual_global.start.get().lnum >= (start as Linenr)
        {
            if edit_state().visual_global.start.get().lnum >= (end as Linenr) {
                edit_state().visual_global.start.add_lnum(extra as Linenr);
            }
            check_visual_pos();
        }

        extmark_splice(
            &b,
            (start as i32) - 1,
            0,
            (end - start) as i32,
            0,
            deleted_bytes,
            new_len as i32,
            0,
            inserted_bytes,
            K_EXTMARK_UNDO,
        );

        changed_lines(&b, start as Linenr, 0, end as Linenr, extra as Linenr, true);

        for tp in for_all_tabpages_ptr() {
            for win in for_all_windows_in_tab_ptr(&tp) {
                if win.w_buffer.get() == b {
                    fix_cursor(&win, start as Linenr, end as Linenr, extra as Linenr);
                }
            }
        }
        Ok(())
    })
}

/// Sets (replaces) a range in the buffer
///
/// This is recommended over |nvim_buf_set_lines()| when only modifying parts of
/// a line, as extmarks will be preserved on non-modified parts of the touched
/// lines.
///
/// Indexing is zero-based. Row indices are end-inclusive, and column indices
/// are end-exclusive.
///
/// To insert text at a given `(row, column)` location, use `start_row = end_row
/// = row` and `start_col = end_col = col`. To delete the text in a range, use
/// `text = {}`.
///
/// @note Prefer |nvim_buf_set_lines()| (for performance) to add or delete entire lines.
/// @note Prefer |nvim_paste()| or |nvim_put()| to insert (instead of replace) text at cursor.
///
/// @param channel_id
/// @param buf           Buffer id, or 0 for current buffer
/// @param start_row        First line index
/// @param start_col        Starting column (byte offset) on first line
/// @param end_row          Last line index, inclusive
/// @param end_col          Ending column (byte offset) on last line, exclusive
/// @param text             List of lines (|api-lines| binary mode), or a multiline String
///                         |api-string|: `"a\nb"` => `{ "a", "b" }`, `"a\n"` => `{ "a", "" }`.
/// @param[out] err         Error details, if any
// DLLEXPORT void nvim_buf_set_text(uint64_t channel_id, Buffer buf, Integer start_row,
//                                  Integer start_col, Integer end_row, Integer end_col,
//                                  Union(String, ArrayOf(String)) text, Arena *arena, Error *err)
//   FUNC_API_SINCE(7)
//   FUNC_API_TEXTLOCK;
pub fn nvim_buf_set_text(
    channel_id: u64,
    buf: Buffer,
    start_row: Integer,
    start_col: Integer,
    end_row: Integer,
    end_col: Integer,
    text: Object,
) -> Result<(), Error> {
    let disallow_nl = channel_id != VIML_INTERNAL_CALL;
    let repl = crate::api::private::helpers::api_object_to_lines(text, c"text", disallow_nl, true)?;
    let scratch_items = [static_cstr_as_obj(c"")];
    let replacement_slice: &[Object] = if repl.size == 0 {
        &scratch_items
    } else {
        repl.as_slice()
    };

    let b = api_buf_ensure_loaded(buf)?;
    let b_ptr = b.clone();

    let mut oob = false;

    let start_row = normalize_index(&b, start_row, false, &mut oob);

    if oob {
        return Err(api_err_range(c"start_row"));
    }

    let end_row = normalize_index(&b, end_row, false, &mut oob);

    if oob {
        return Err(api_err_range(c"end_row"));
    }

    let change = TextChange::resolve(
        &b,
        start_row as Linenr,
        start_col,
        end_row as Linenr,
        end_col,
        replacement_slice,
    )?;

    try_wrap_err(|| {
        let undo_failed = || {
            api_error!(
                ErrorType::ErrorTypeException,
                c"Failed to save undo information",
            )
        };

        if !b.b_p_ma.get() {
            return Err(api_error!(
                ErrorType::ErrorTypeException,
                c"Buffer is not 'modifiable'",
            ));
        }

        let change = match u_prepare_change(&b, end_row as Linenr) {
            Ok(Prepared::Unchanged) => change,
            Ok(Prepared::TextChanged) => TextChange::resolve(
                &b,
                start_row as Linenr,
                start_col,
                end_row as Linenr,
                end_col,
                replacement_slice,
            )?,
            Err(ChangeRefused) => return Err(undo_failed()),
        };

        if !u_save_buf(&b, (start_row as Linenr) - 1, (end_row as Linenr) + 1) {
            return Err(undo_failed());
        }

        let new_len = change.lines.len();
        let mut extra: isize = 0;
        let old_len = (end_row - start_row + 1) as usize;

        let to_delete = old_len.saturating_sub(new_len);
        for _ in 0..to_delete {
            if !ml_delete_buf(&b, start_row as Linenr, false) {
                return Err(api_error!(
                    ErrorType::ErrorTypeException,
                    c"Failed to delete line",
                ));
            }
        }

        if to_delete > 0 {
            extra -= to_delete as isize;
        }

        let to_replace = old_len.min(new_len);
        for (i, line) in change.lines.iter().enumerate().take(to_replace) {
            let lnum = start_row + (i as i64);
            if lnum >= MAXLNUM {
                return Err(api_error!(
                    ErrorType::ErrorTypeValidation,
                    c"%s",
                    c"Index out of bounds",
                ));
            }

            if !crate::memline::ml_replace_buf_len(
                &b,
                lnum as Linenr,
                line,
                line.len(),
                false,
                true,
            ) {
                return Err(api_error!(
                    ErrorType::ErrorTypeException,
                    c"Failed to replace line",
                ));
            }
        }

        for (i, line) in change.lines.iter().enumerate().skip(to_replace) {
            let lnum = start_row + (i as i64) - 1;
            if lnum >= MAXLNUM {
                return Err(api_error!(
                    ErrorType::ErrorTypeValidation,
                    c"%s",
                    c"Index out of bounds",
                ));
            }

            if !ml_append_buf(&b, lnum as Linenr, line, (line.len() + 1) as Colnr, false) {
                return Err(api_error!(
                    ErrorType::ErrorTypeException,
                    c"Failed to insert line",
                ));
            }

            extra += 1;
        }

        let col_extent = if end_row == start_row {
            change.end_col - change.start_col
        } else {
            change.end_col
        };

        let adjust = if end_row >= start_row {
            MAXLNUM as Linenr
        } else {
            0
        };

        mark_adjust_buf(
            &b,
            start_row as Linenr,
            (end_row as Linenr) - 1,
            adjust,
            extra as Linenr,
            true,
            K_MARK_ADJUST_API,
            K_EXTMARK_NOOP,
        );

        if edit_state().visual_global.active.get()
            && b_ptr == workspace_state().curbuf.get().as_ptr()
            && edit_state().visual_global.mode.get() != CTRL_V_CONST
        {
            let mut vstart = edit_state().visual_global.start.get();
            fix_pos_col(
                &b,
                &mut vstart,
                start_row as Linenr,
                change.start_col,
                end_row as Linenr,
                change.end_col,
                new_len as Linenr,
                change.new_cols_at_end_row,
                1,
            );
            edit_state().visual_global.start.set(vstart);

            check_visual_pos();
        }

        extmark_splice(
            &b,
            (start_row as i32) - 1,
            change.start_col,
            (end_row - start_row) as i32,
            col_extent,
            change.old_byte,
            (new_len as i32) - 1,
            change.new_cols_at_end_row,
            change.new_byte,
            K_EXTMARK_UNDO,
        );

        changed_lines(
            &b,
            start_row as Linenr,
            change.start_col,
            (end_row as Linenr) + 1,
            extra as Linenr,
            true,
        );

        for tp in for_all_tabpages_ptr() {
            for win in for_all_windows_in_tab_ptr(&tp) {
                if win.w_buffer.get() == b_ptr {
                    if i64::from(win.w_cursor.get().lnum) >= start_row
                        && i64::from(win.w_cursor.get().lnum) <= end_row
                    {
                        fix_cursor_cols(
                            &win,
                            start_row as Linenr,
                            change.start_col,
                            end_row as Linenr,
                            change.end_col,
                            new_len as Linenr,
                            change.new_cols_at_end_row,
                        );
                    } else {
                        fix_cursor(
                            &win,
                            start_row as Linenr,
                            end_row as Linenr,
                            extra as Linenr,
                        );
                    }
                }
            }
        }
        Ok(())
    })
}

/// Gets a range from the buffer (may be partial lines, unlike |nvim_buf_get_lines()|).
///
/// Indexing is zero-based. Row indices are end-inclusive, and column indices
/// are end-exclusive.
///
/// Prefer |nvim_buf_get_lines()| when retrieving entire lines.
///
/// @param channel_id
/// @param buf     Buffer id, or 0 for current buffer
/// @param start_row  First line index
/// @param start_col  Starting column (byte offset) on first line
/// @param end_row    Last line index, inclusive
/// @param end_col    Ending column (byte offset) on last line, exclusive
/// @param opts       Optional parameters. Currently unused.
/// @param[out] err   Error details, if any
/// @return Lines (|api-lines| binary mode), or empty array for unloaded buffer.
// DLLEXPORT ArrayOf(String) nvim_buf_get_text(uint64_t channel_id, Buffer buf, Integer start_row,
//                                             Integer start_col, Integer end_row, Integer end_col,
//                                             Dict(empty) *opts, Arena *arena, lua_State *lstate,
//                                             Error *err)
//   FUNC_API_SINCE(9);
pub fn nvim_buf_get_text(
    channel_id: u64,
    buf: Buffer,
    mut start_row: Integer,
    start_col: Integer,
    mut end_row: Integer,
    end_col: Integer,
    _opts: &mut KeyDictEmpty,
    lstate: *mut lua_State,
) -> Result<Array, Error> {
    let mut rv = Array::new();
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;

    if b.b_ml.ml_mfp.borrow().is_none() {
        init_line_array(lstate, &mut rv, 0);
        return Ok(rv);
    }

    let mut oob = false;
    start_row = normalize_index(&b, start_row, false, &mut oob);
    end_row = normalize_index(&b, end_row, false, &mut oob);

    if oob {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"%s",
            c"Index out of bounds",
        ));
    }

    if start_row > end_row {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"%s",
            c"'start' is higher than 'end'",
        ));
    }

    let replace_nl = channel_id != VIML_INTERNAL_CALL;
    let size = ((end_row - start_row) as usize) + 1;

    init_line_array(lstate, &mut rv, size);

    if start_row == end_row {
        let line = buf_get_text(&b, start_row, start_col, end_col)?;
        push_linestr(lstate, &mut rv, line, 0, replace_nl);
        return Ok(rv);
    }

    let mut str_val = buf_get_text(&b, start_row, start_col, MAXCOL - 1)?;

    push_linestr(lstate, &mut rv, str_val, 0, replace_nl);

    if size > 2 {
        buf_collect_lines(
            &b,
            size - 2,
            (start_row as Linenr) + 1,
            1,
            replace_nl,
            &mut rv,
            lstate,
        );
    }

    str_val = buf_get_text(&b, end_row, 0, end_col)?;

    push_linestr(lstate, &mut rv, str_val, (size - 1) as i32, replace_nl);

    Ok(rv)
}

/// Returns the byte offset of a line (0-indexed). |api-indexing|
///
/// Line 1 (index=0) has offset 0. UTF-8 bytes are counted. EOL is one byte.
/// 'fileformat' and 'fileencoding' are ignored. The line index just after the
/// last line gives the total byte-count of the buffer. A final EOL byte is
/// counted if it would be written, see 'eol'.
///
/// Unlike |line2byte()|, throws error for out-of-bounds indexing.
/// Returns -1 for unloaded buffer.
///
/// @param buf     Buffer id, or 0 for current buffer
/// @param index      Line index
/// @param[out] err   Error details, if any
/// @return Integer byte offset, or -1 for unloaded buffer.
// DLLEXPORT Integer nvim_buf_get_offset(Buffer buf, Integer index, Error *err)
//   FUNC_API_SINCE(5);
pub fn nvim_buf_get_offset(buf: Buffer, index: Integer) -> Result<Integer, Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;

    if b.b_ml.ml_mfp.borrow().is_none() {
        return Ok(-1);
    }

    if index < 0 || index > i64::from(b.b_ml.ml_line_count.get()) {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"%s",
            c"Index out of bounds",
        ));
    }

    Ok(i64::from(ml_find_line_or_offset(
        &b,
        (index as Linenr) + 1,
        None,
        true,
    )))
}

/// Gets a buffer-scoped (b:) variable.
///
/// @param buf     Buffer id, or 0 for current buffer
/// @param name       Variable name
/// @param[out] err   Error details, if any
/// @return Variable value
// DLLEXPORT Object nvim_buf_get_var(Buffer buf, String name, Arena *arena, Error *err)
//   FUNC_API_SINCE(1);
pub fn nvim_buf_get_var(buf: Buffer, name: NvimString) -> Result<Object, Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;
    dict_get_value(Some(&*b.b_vars()), name)
}

/// Gets a changed tick of a buffer
///
/// @param[in]  buf  Buffer id, or 0 for current buffer
/// @param[out] err     Error details, if any
///
/// @return `b:changedtick` value.
// DLLEXPORT Integer nvim_buf_get_changedtick(Buffer buf, Error *err)
//   FUNC_API_SINCE(2);
pub fn nvim_buf_get_changedtick(buf: Buffer) -> Result<Integer, Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;
    Ok(b.changedtick_di.tv().value.number())
}

/// Gets a list of buffer-local |mapping| definitions.
///
/// @param  buf     Buffer id, or 0 for current buffer
/// @param  mode       Mode short-name ("n", "i", "v", ...)
/// @param[out]  err   Error details, if any
/// @returns Array of |maparg()|-like dictionaries describing mappings.
///          The "buf" key holds the associated buffer id.
// DLLEXPORT ArrayOf(DictAs(get_keymap)) nvim_buf_get_keymap(Buffer buf, String mode, Arena *arena,
//                                                           Error *err)
//   FUNC_API_SINCE(3);
pub fn nvim_buf_get_keymap(buf: Buffer, mode: NvimString) -> Result<Array, Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;
    Ok(keymap_array(mode, Some(&b)))
}

/// Sets a buffer-local |mapping| for the given mode.
///
/// @see |nvim_set_keymap()|
///
/// @param  buf  Buffer id, or 0 for current buffer
// DLLEXPORT void nvim_buf_set_keymap(uint64_t channel_id, Buffer buf, String mode, String lhs,
//                                    String rhs, Dict(keymap) *opts, Error *err)
//   FUNC_API_SINCE(6);
pub fn nvim_buf_set_keymap(
    channel_id: u64,
    buf: Buffer,
    mode: NvimString,
    lhs: NvimString,
    rhs: NvimString,
    opts: &mut KeyDictKeymap,
) -> Result<(), Error> {
    modify_keymap(channel_id, buf, MAPTYPE_MAP, mode, lhs, rhs, Some(opts))
}

/// Unmaps a buffer-local |mapping| for the given mode.
///
/// @see |nvim_del_keymap()|
///
/// @param  buf   Buffer id, or 0 for current buffer
/// @param  mode  Mode short-name ("n", "i", "v", ...)
/// @param  lhs   Left-hand-side |{lhs}| of the mapping.
/// @param  opts  Optional parameters.
///               - lhs: When true, only match {lhs}, not {rhs}.
// DLLEXPORT void nvim_buf_del_keymap(uint64_t channel_id, Buffer buf, String mode, String lhs,
//                                    Dict(keymap_del) *opts, Error *err)
//   FUNC_API_SINCE(6);
pub fn nvim_buf_del_keymap(
    channel_id: u64,
    buf: Buffer,
    mode: NvimString,
    lhs: NvimString,
    opts: &mut KeyDictKeymapDel,
) -> Result<(), Error> {
    let rhs = NvimString::from_bytes(b"");
    let maptype = if opts.lhs {
        MAPTYPE_UNMAP_LHS
    } else {
        MAPTYPE_UNMAP
    };
    modify_keymap(channel_id, buf, maptype, mode, lhs, rhs, None)
}

/// Sets a buffer-scoped (b:) variable
///
/// @param buf     Buffer id, or 0 for current buffer
/// @param name       Variable name
/// @param value      Variable value
/// @param[out] err   Error details, if any
// DLLEXPORT void nvim_buf_set_var(Buffer buf, String name, Object value, Error *err)
//   FUNC_API_SINCE(1);
pub fn nvim_buf_set_var(buf: Buffer, name: NvimString, value: Object) -> Result<(), Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;
    dict_set_var(&b.b_vars(), name, value, false, false)?;
    Ok(())
}

/// Removes a buffer-scoped (b:) variable
///
/// @param buf     Buffer id, or 0 for current buffer
/// @param name       Variable name
/// @param[out] err   Error details, if any
// DLLEXPORT void nvim_buf_del_var(Buffer buf, String name, Error *err)
//   FUNC_API_SINCE(1);
pub fn nvim_buf_del_var(buf: Buffer, name: NvimString) -> Result<(), Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;
    dict_set_var(&b.b_vars(), name, OBJECT_NIL, true, false)?;
    Ok(())
}

/// Gets the full/absolute filepath of the buffer, or the buffer name for non-file buffers.
///
/// If the buffer represents a directory, the name ends with a path separator,
/// unless it was changed by |:file| or |nvim_buf_set_name()|.
///
/// @param buf     Buffer id, or 0 for current buffer
/// @param[out] err   Error details, if any
/// @return Buffer name
// DLLEXPORT String nvim_buf_get_name(Buffer buf, Error *err)
//   FUNC_API_SINCE(1);
pub fn nvim_buf_get_name(buf: Buffer) -> Result<NvimString, Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;
    if b.b_ffname.get().is_none() {
        return Ok(NvimString::new());
    }
    Ok(cstr_as_string(b.ffname_opt().as_deref()))
}

/// Sets the full file name for a buffer, like |:file_f|
///
/// @param buf     Buffer id, or 0 for current buffer
/// @param name       Buffer name
/// @param[out] err   Error details, if any
// DLLEXPORT void nvim_buf_set_name(Buffer buf, String name, Error *err)
//   FUNC_API_SINCE(1);
pub fn nvim_buf_set_name(buf: Buffer, name: NvimString) -> Result<(), Error> {
    let b = find_buffer_by_handle(buf)?;
    let b_fnum = b.b_fnum.get();

    let mut ren_ret = true;
    try_wrap(|| {
        let is_curbuf = b_fnum == curbuf().b_fnum.get();
        let save_acd = opt_vars().p_acd.get();
        let _redraw_off = (!is_curbuf).then(|| screen_state().disable_redrawing());
        if !is_curbuf {
            opt_vars().p_acd.set(false);
        }

        let ffname = name
            .as_opt_cstr()
            .filter(|name| !name.is_empty())
            .and_then(|name| fix_fname(Some(name.to_bytes())));
        let mut aco: CtxSwitch = CtxSwitch::new();
        ctx_switch(&mut aco, None, None, Some(&b), 0);
        let name = if aco.cs_entered_dir.is_some() {
            ffname.as_deref().or(name.as_opt_cstr())
        } else {
            name.as_opt_cstr()
        };
        ren_ret = rename_buffer(name);
        ctx_restore(&mut aco);

        if !is_curbuf {
            opt_vars().p_acd.set(save_acd);
        }
    })?;

    if !ren_ret {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Failed to rename buffer",
        ));
    }
    Ok(())
}

/// Checks if a buffer is valid and loaded. See |api-buffer| for more info
/// about unloaded buffers.
///
/// @param buf Buffer id, or 0 for current buffer
/// @return true if the buffer is valid and loaded, false otherwise.
// DLLEXPORT Boolean nvim_buf_is_loaded(Buffer buf)
//   FUNC_API_SINCE(5);
pub fn nvim_buf_is_loaded(buf: Buffer) -> Boolean {
    crate::api::private::helpers::find_buffer_by_handle(buf)
        .is_ok_and(|b| b.b_ml.ml_mfp.borrow().is_some())
}

/// Deletes a buffer and its metadata (like |:bwipeout|).
///
/// To get |:bdelete| behavior, reset 'buflisted' and pass `unload=true`:
/// ```lua
/// vim.bo.buflisted = false
/// vim.api.nvim_buf_delete(0, { unload = true })
/// ```
///
/// @param buf Buffer id, or 0 for current buffer
/// @param opts  Optional parameters. Keys:
///          - force:  Force deletion, ignore unsaved changes.
///          - unload: Unloaded only (|:bunload|), do not delete.
// DLLEXPORT void nvim_buf_delete(Buffer buf, Dict(buf_delete) *opts, Error *err)
//   FUNC_API_SINCE(7)
//   FUNC_API_TEXTLOCK;
pub fn nvim_buf_delete(buf: Buffer, opts: &mut KeyDictBufDelete) -> Result<(), Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;

    let force = opts.force;
    let unload = opts.unload;

    let result = do_buffer(
        if unload { DOBUF_UNLOAD } else { DOBUF_WIPE },
        DOBUF_FIRST,
        FORWARD,
        b.b_fnum.get(),
        i32::from(force),
    );

    if !result {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"Failed to unload buffer.",
        ));
    }
    Ok(())
}

/// Checks if a buffer is valid.
///
/// @note Even if a buffer is valid it may have been unloaded. See |api-buffer|
/// for more info about unloaded buffers.
///
/// @param buf Buffer id, or 0 for current buffer
/// @return true if the buffer is valid, false otherwise.
// DLLEXPORT Boolean nvim_buf_is_valid(Buffer buf)
//   FUNC_API_SINCE(1);
pub fn nvim_buf_is_valid(buf: Buffer) -> Boolean {
    find_buffer_by_handle(buf).is_ok()
}

/// Deletes a named mark in the buffer. See |mark-motions|.
///
/// @note only deletes marks set in the buffer, if the mark is not set
/// in the buffer it will return false.
/// @param buf     Buffer to set the mark on
/// @param name       Mark name
/// @return true if the mark was deleted, else false.
/// @see |nvim_buf_set_mark()|
/// @see |nvim_del_mark()|
// DLLEXPORT Boolean nvim_buf_del_mark(Buffer buf, String name, Error *err)
//   FUNC_API_SINCE(8);
pub fn nvim_buf_del_mark(buf: Buffer, name: NvimString) -> Result<Boolean, Error> {
    let mut res = false;
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;

    if name.size != 1 {
        return Err(api_err_invalid(
            c"mark name (must be a single char)",
            name.as_opt_cstr(),
            0,
            true,
        ));
    }

    let Some(fm) = mark_get(
        &b,
        &curwin(),
        None,
        K_MARK_ALL_NO_RESOLVE,
        i32::from(name.as_bytes()[0]),
    ) else {
        return Err(api_err_invalid(c"mark name", name.as_opt_cstr(), 0, true));
    };

    if fm.mark.lnum != 0 && fm.fnum == b.b_fnum.get() {
        res = set_mark(Some(&b), name, 0, 0)?;
    }

    Ok(res)
}

/// Sets a named mark in the given buffer, all marks are allowed
/// file/uppercase, visual, last change, etc. See |mark-motions|.
///
/// Marks are (1,0)-indexed. |api-indexing|
///
/// @note Passing 0 as line deletes the mark
///
/// @param buf     Buffer to set the mark on
/// @param name       Mark name
/// @param line       Line number
/// @param col        Column/row number
/// @param opts       Optional parameters. Reserved for future use.
/// @return true if the mark was set, else false.
/// @see |nvim_buf_del_mark()|
/// @see |nvim_buf_get_mark()|
// DLLEXPORT Boolean nvim_buf_set_mark(Buffer buf, String name, Integer line, Integer col,
//                                     Dict(empty) *opts, Error *err)
//   FUNC_API_SINCE(8);
pub fn nvim_buf_set_mark(
    buf: Buffer,
    name: NvimString,
    line: Integer,
    col: Integer,
    _opts: &mut KeyDictEmpty,
) -> Result<Boolean, Error> {
    let b = api_buf_ensure_loaded(buf)?;

    if name.size != 1 {
        return Err(api_err_invalid(
            c"mark name (must be a single char)",
            name.as_opt_cstr(),
            0,
            true,
        ));
    }

    set_mark(Some(&b), name, line, col)
}

/// Returns a `(row,col)` tuple representing the position of the named mark.
/// "End of line" column position is returned as |v:maxcol| (big number).
/// See |mark-motions|.
///
/// Marks are (1,0)-indexed. |api-indexing|
///
/// @param buf     Buffer id, or 0 for current buffer
/// @param name       Mark name
/// @param[out] err   Error details, if any
/// @return (row, col) tuple, (0, 0) if the mark is not set, or is an
/// uppercase/file mark set in another buffer.
/// @see |nvim_buf_set_mark()|
/// @see |nvim_buf_del_mark()|
// DLLEXPORT ArrayOf(Integer, 2) nvim_buf_get_mark(Buffer buf, String name, Arena *arena, Error *err)
//   FUNC_API_SINCE(1);
pub fn nvim_buf_get_mark(buf: Buffer, name: NvimString) -> Result<Array, Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;

    if name.size != 1 {
        return Err(api_err_invalid(
            c"mark name (must be a single char)",
            name.as_opt_cstr(),
            0,
            true,
        ));
    }

    let mark = i32::from(name.as_bytes()[0]);
    let Some(fm) = mark_get(&b, &curwin(), None, K_MARK_ALL_NO_RESOLVE, mark) else {
        return Err(api_err_invalid(c"mark name", name.as_opt_cstr(), 0, true));
    };

    let (lnum, col) = if fm.fnum != b.b_fnum.get() {
        (0, 0)
    } else {
        (fm.mark.lnum, fm.mark.col)
    };

    let mut rv = Array::with_capacity(2);
    add_c(&mut rv, integer_obj(i64::from(lnum)));
    add_c(&mut rv, integer_obj(i64::from(col)));
    Ok(rv)
}

/// Calls function `fn` in the context of buffer `buf` and returns its result (may be multiple
/// values).
///
/// This temporarily switches current buffer to `buf`.
/// If the current window already shows `buf`, the window is not switched.
/// If a window inside the current tabpage (including a float) already shows the
/// buffer, then one of those windows will be set as current window temporarily.
/// Otherwise a temporary scratch window (called the "autocmd window" for
/// historical reasons) will be used.
///
/// This is useful e.g. to call Vimscript functions that only work with the
/// current buffer/window currently, like `jobstart(…, {'term': v:true})`.
///
/// @param buf  Buffer id, or 0 for current buffer.
/// @param fn   Lua function to call inside the buffer.
/// @param err  Error details, if any.
/// @return     Value(s) returned by `fn()`.
// DLLEXPORT Object nvim_buf_call(Buffer buf, LuaRef fn, lua_State *lstate, Error *err)
//   FUNC_API_SINCE(7)
//   FUNC_API_LUA_ONLY;
pub fn nvim_buf_call(buf: Buffer, fn_ref: LuaRef) -> Result<Object, Error> {
    let b = find_buffer_by_handle(buf)?;

    try_wrap_err(|| {
        let mut cs: CtxSwitch = CtxSwitch::new();
        ctx_switch(&mut cs, None, None, Some(&b), 0);
        let args = Array::new();
        let res = nlua_call_ref(fn_ref, None, args, K_RET_MULTI_STACK);
        ctx_restore(&mut cs);
        res?;
        Ok(())
    })?;

    Ok(OBJECT_NIL)
}

/// @nodoc
// DLLEXPORT Dict nvim__buf_stats(Buffer buf, Arena *arena, Error *err);
pub fn nvim_buf_stats(buf: Buffer) -> Result<Dict, Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;

    let mut rv = Dict::with_capacity(8);
    put_c(
        &mut rv,
        c"flush_count",
        integer_obj(i64::from(b.flush_count.get())),
    );
    put_c(
        &mut rv,
        c"current_lnum",
        integer_obj(i64::from(b.b_ml.ml_line_lnum.get())),
    );
    put_c(
        &mut rv,
        c"line_dirty",
        boolean_obj((b.b_ml.ml_flags.get() & ML_LINE_DIRTY) != 0),
    );
    put_c(
        &mut rv,
        c"dirty_bytes",
        integer_obj(b.deleted_bytes.get() as Integer),
    );
    put_c(
        &mut rv,
        c"dirty_bytes2",
        integer_obj(b.deleted_bytes2.get() as Integer),
    );
    put_c(
        &mut rv,
        c"virt_blocks",
        integer_obj(b.marktree_meta_root(K_MTMETA_LINES) as Integer),
    );
    put_c(
        &mut rv,
        c"conceal_providers",
        integer_obj(i64::from(b.b_conceal_providers.get())),
    );

    let uhp = b.b_u_curhead.get().or(b.b_u_newhead.get());
    if let Some(uh) = uhp {
        put_c(
            &mut rv,
            c"uhp_extmark_size",
            integer_obj(with_uhp(&b, uh, |h| h.uh_extmark.len()) as Integer),
        );
    }

    Ok(rv)
}

/// A `nvim_buf_set_text()` change, resolved against the lines of the buffer.
struct TextChange {
    start_col: Colnr,
    end_col: Colnr,
    /// The bytes replaced, counting line breaks.
    old_byte: Bcount,
    /// The bytes inserted, counting line breaks.
    new_byte: Bcount,
    /// The length of the last replacement line, which ends the change.
    new_cols_at_end_row: Colnr,
    /// The lines that replace rows `start_row..=end_row`.
    lines: Vec<Vec<u8>>,
}

impl TextChange {
    /// Resolves the columns in rows `start_row` and `end_row` of `b`, and joins
    /// `replacement`, which holds at least one line, to the text around them.
    fn resolve(
        b: &FileBuf,
        start_row: Linenr,
        start_col: Integer,
        end_row: Linenr,
        end_col: Integer,
        replacement: &[Object],
    ) -> Result<Self, Error> {
        let start_line = ml_get_buf_shared(b, start_row);
        let start_line = start_line.to_bytes();
        let start_col =
            resolve_col(start_col, start_line.len()).ok_or_else(|| api_err_range(c"start_col"))?;
        let end_line = ml_get_buf_shared(b, end_row);
        let end_line = end_line.to_bytes();
        let end_col =
            resolve_col(end_col, end_line.len()).ok_or_else(|| api_err_range(c"end_col"))?;
        if start_row > end_row || (start_row == end_row && start_col > end_col) {
            return Err(api_error!(
                ErrorType::ErrorTypeValidation,
                c"%s",
                c"'start' is higher than 'end'",
            ));
        }

        let old_byte = if start_row == end_row {
            end_col - start_col
        } else {
            let middle: usize = (start_row + 1..end_row)
                .map(|lnum| ml_get_buf_len(b, lnum) as usize + 1)
                .sum();
            start_line.len() - start_col + middle + end_col + 1
        };

        let last = replacement.len() - 1;
        let before = &start_line[..start_col];
        let after = &end_line[end_col..];
        let mut new_byte = last;
        let mut lines = Vec::with_capacity(replacement.len());
        for (i, item) in replacement.iter().enumerate() {
            let head: &[u8] = if i == 0 { before } else { &[] };
            let tail: &[u8] = if i == last { after } else { &[] };
            let text = replacement_line(item);
            new_byte += text.len();
            let mut line = Vec::with_capacity(head.len() + text.len() + tail.len());
            line.extend_from_slice(head);
            // A NUL in a buffer line is stored as NL (|NL-used-for-Nul|).
            line.extend(text.iter().map(|&c| if c == 0 { b'\n' } else { c }));
            line.extend_from_slice(tail);
            lines.push(line);
        }

        Ok(Self {
            start_col: start_col as Colnr,
            end_col: end_col as Colnr,
            old_byte: old_byte as Bcount,
            new_byte: new_byte as Bcount,
            new_cols_at_end_row: replacement_line(&replacement[last]).len() as Colnr,
            lines,
        })
    }
}

/// Resolves `col` in a line of `len` bytes, where -1 is the end of the line.
fn resolve_col(col: Integer, len: usize) -> Option<usize> {
    let col = if col < 0 {
        len as Integer + col + 1
    } else {
        col
    };
    usize::try_from(col).ok().filter(|&col| col <= len)
}

/// The text of a replacement line from `api_object_to_lines()`.
fn replacement_line(item: &Object) -> &[u8] {
    item.as_string().expect("string Object").as_bytes()
}

fn fix_cursor(win: &WinInfoInfo, lo: Linenr, hi: Linenr, extra: Linenr) {
    if win.w_cursor.get().lnum >= lo {
        if win.w_cursor.get().lnum >= hi {
            win.w_cursor.add_lnum(extra);
        } else if extra < 0 {
            check_cursor_lnum(win);
        }
        check_cursor_col(win);
        changed_cline_bef_curs(win);
        win.w_valid.set(win.w_valid.get() & (!VALID_BOTLINE_AP));
        update_topline(win);
    } else {
        invalidate_botline_win(win);
    }
}

fn fix_pos_col(
    buf: &FileBuf,
    pos: &mut CursorPos,
    start_row: Linenr,
    start_col: Colnr,
    end_row: Linenr,
    end_col: Colnr,
    new_rows: Linenr,
    new_cols_at_end_row: Colnr,
    mode_col_adj: Colnr,
) {
    if pos.lnum < start_row {
        return;
    }

    let old_rows = end_row - start_row + 1;
    let lnum_shift = new_rows - old_rows;

    if pos.lnum > end_row {
        pos.lnum += lnum_shift;
        return;
    }

    let end_row_change_start = if new_rows == 1 { start_col } else { 0 };
    let end_row_change_end = end_row_change_start + new_cols_at_end_row;

    if pos.lnum == end_row && pos.col + mode_col_adj > end_col {
        pos.lnum += lnum_shift;
        pos.col += end_row_change_end - end_col;
        return;
    }

    let old_coladd = pos.coladd;
    pos.col += pos.coladd;
    pos.coladd = 0;

    let new_end_row = start_row + new_rows - 1;

    if pos.lnum > new_end_row {
        pos.lnum = new_end_row;
        let len = ml_get_buf_len(buf, new_end_row);
        if pos.col < len {
            pos.col = len;
        }
    }

    if pos.lnum == new_end_row && pos.col > end_row_change_end && old_coladd == 0 {
        pos.col = end_row_change_end;
        if pos.col - mode_col_adj >= end_row_change_start {
            pos.col -= mode_col_adj;
        }
    }
}

fn fix_cursor_cols(
    win: &WinInfoInfo,
    start_row: Linenr,
    start_col: Colnr,
    end_row: Linenr,
    end_col: Colnr,
    new_rows: Linenr,
    new_cols_at_end_row: Colnr,
) {
    let mode_col_adj = if win == curwin() && (edit_state().state_global.get() & MODE_INSERT) != 0 {
        0
    } else {
        1
    };
    win.w_cursor.update_mut(|c| {
        fix_pos_col(
            &win.buf(),
            c,
            start_row,
            start_col,
            end_row,
            end_col,
            new_rows,
            new_cols_at_end_row,
            mode_col_adj,
        );
    });

    check_cursor_col(win);
    changed_cline_bef_curs(win);
    invalidate_botline_win(win);
}

#[inline]
fn init_line_array(lstate: *mut lua_State, a: &mut Array, size: usize) {
    if !lstate.is_null() {
        crate::lua::converter::lua_createtable_safe(lstate, size as i32, 0);
    } else {
        *a = Array::with_push_capacity(size);
    }
}

fn push_lua_linestr(lstate: *mut lua_State, bytes: &[u8], idx: i32, replace_nl: bool) {
    if replace_nl && bytes.contains(&b'\n') {
        let mut binary = bytes.to_vec();
        for b in &mut binary {
            if *b == b'\n' {
                *b = 0;
            }
        }
        lua_push_bytes(lstate, &binary);
    } else {
        lua_push_bytes(lstate, bytes);
    }
    crate::lua::converter::lua_rawseti_safe(lstate, -2, idx + 1);
}

fn push_linestr(
    lstate: *mut lua_State,
    a: &mut Array,
    mut line: NvimString,
    idx: i32,
    replace_nl: bool,
) {
    if !lstate.is_null() {
        push_lua_linestr(lstate, line.as_bytes(), idx, replace_nl);
        return;
    }
    if line.as_bytes().is_empty() {
        line = NvimString::new();
    } else if replace_nl && line.as_bytes().contains(&b'\n') {
        for b in line.as_bytes_with_nul_mut() {
            if *b == b'\n' {
                *b = 0;
            }
        }
    }
    add_c(a, string_obj(line));
}

/// Collects `n` buffer lines into array `l` and/or lua_State `lstate`, optionally replacing
/// newlines with NUL.
///
/// @param buf Buffer to get lines from
/// @param n Number of lines to collect
/// @param replace_nl Replace newlines ("\n") with NUL
/// @param start Line number to start from
/// @param start_idx First index to push to (only used for Lua)
/// @param[out] l If not NULL, Lines are copied here
/// @param[out] lstate If not NULL, Lines are pushed into a table onto the stack
/// @param err[out] Error, if any
/// @return true unless `err` was set
// DLLEXPORT void buf_collect_lines(FileBuf *buf, size_t n, Linenr start, int start_idx,
//                                  bool replace_nl, Array *l, lua_State *lstate, Arena *arena);
pub fn buf_collect_lines(
    buf: &FileBuf,
    n: usize,
    start: Linenr,
    start_idx: i32,
    replace_nl: bool,
    l: &mut Array,
    lstate: *mut lua_State,
) {
    for i in 0..n {
        let lnum = start + (i as Linenr);
        let line = crate::memline::ml_get_buf_shared(buf, lnum);
        let idx = start_idx + i as i32;
        if lstate.is_null() {
            push_linestr(lstate, l, line.into(), idx, replace_nl);
        } else {
            // Lua owns its copy. Keep the shared line alive during allocation,
            // but don't copy a file-backed view into an intermediate API string.
            push_lua_linestr(lstate, line.to_bytes(), idx, replace_nl);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::private::validate::ObjectType;

    #[test]
    fn collected_rows_share_clean_text_and_preserve_binary_snapshots() {
        let _editor = crate::main_init::test_editor();
        let buf = curbuf();
        let clean = RcCStr::from_bytes(b"the retained line is longer than inline storage");
        assert!(crate::memline::ml_replace_buf_cstr(&buf, 1, clean.clone()));
        assert!(ml_append_buf(&buf, 1, b"x\ny", 0, false));
        let mut lines = Array::with_capacity(2);
        buf_collect_lines(&buf, 2, 1, 0, true, &mut lines, std::ptr::null_mut());
        let first = lines[0].as_string().unwrap().as_bytes();
        assert_eq!(first.as_ptr(), clean.to_bytes().as_ptr());
        assert!(crate::memline::ml_replace_buf_cstr(&buf, 1, RcCStr::EMPTY));
        assert_eq!(first, clean.to_bytes());
        assert_eq!(lines[1].as_string().unwrap().as_bytes(), b"x\0y");
        assert_eq!(
            crate::memline::ml_get_buf_shared(&buf, 2).to_bytes(),
            b"x\ny"
        );
    }

    #[test]
    fn internal_call_constants_and_boolean_obj() {
        assert_eq!(VIML_INTERNAL_CALL, 1u64 << 63);
        assert_eq!(LUA_INTERNAL_CALL, (1u64 << 63) + 1);
        let obj = boolean_obj(true);
        assert_eq!(obj.obj_type(), ObjectType::ObjectTypeBoolean);
        assert!(obj.as_boolean().expect("boolean Object"));
    }
}
