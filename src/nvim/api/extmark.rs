//! Extmark and namespace API functions (`src/nvim/api/extmark.c`).
#![forbid(unsafe_code)]

use crate::api::private::helpers::{
    MAXLNUM, api_error, api_typename, array_obj, boolean_obj, cstr_as_string, dict_obj,
    find_window_by_handle, has_key, integer_obj, object_to_hl_id, string_obj, string_to_cstr,
};
use crate::api::private::validate::{
    Array, Dict, Error, ErrorType, KeyValuePair, NvimString, Object, ObjectType, api_err_exp,
    api_err_invalid, api_err_range,
};
use crate::api::tabpage::{Buffer, Window};
use crate::buffer::FileBuf;
use crate::charset::transstr;
use crate::decoration::{
    DECOR_ID_INVALID, DECOR_SIGN_HIGHLIGHT_INIT, DecorInline, DecorPriority, DecorVirtText,
    DecorVirtTextData, HLGroupID, K_HL_MODE_UNKNOWN, K_SHCONCEAL, K_SHCONCEAL_CONT,
    K_SHCONCEAL_LINES, K_SHCONCEAL_OFF, K_SHHL_EOL, K_SHIS_SIGN, K_SHSPELL_OFF, K_SHSPELL_ON,
    K_SHUIWATCHED, K_SHUIWATCHED_OVERLAY, K_VLLEFTCOL, K_VLOVERFLOW_AUTO, K_VLOVERFLOW_SCROLL,
    K_VLOVERFLOW_TRUNC, K_VLOVERFLOW_WRAP, K_VPOS_END_OF_LINE, K_VPOS_END_OF_LINE_RIGHT_ALIGN,
    K_VPOS_INLINE, K_VPOS_OVERLAY, K_VPOS_RIGHT_ALIGN, K_VPOS_WIN_COL, K_VTHIDE, K_VTIS_LINES,
    K_VTLINES_ABOVE, K_VTREPEAT_LINEBREAK, NS, VirtLine, VirtText, VirtTextChunk, decor_free,
    decor_put_sh, decor_put_vt, decor_range_add_sh, decor_range_add_virt, decor_sh_from_inline,
    decor_to_dict_legacy, hl_group_name,
};
use crate::decoration_provider::{
    K_DECOR_PROVIDER_ACTIVE, decor_provider_clear, with_decor_provider_mut,
};
use crate::drawline::K_HL_MODE_BLEND;
use crate::drawline::K_HL_MODE_COMBINE;
use crate::drawline::K_HL_MODE_REPLACE;
use crate::drawscreen::{UPD_NOT_VALID, redraw_all_later};
use crate::eval::vars::MAXCOL;
use crate::extmark::{
    K_EXTMARK_HIGHLIGHT, K_EXTMARK_NONE, K_EXTMARK_SIGN, K_EXTMARK_VIRT_LINES, K_EXTMARK_VIRT_TEXT,
    extmark_clear, extmark_del_id, extmark_from_id, extmark_get, extmark_set,
};
use crate::globals::*;
use crate::grid::{schar_from_cluster, schar_high};
use crate::highlight::OptionalKeys;
use crate::lua::converter::{Boolean, LUA_NOREF, LuaRef};
use crate::marktree::{
    DECOR_HIGHLIGHT_INLINE_INIT, DECOR_PRIORITY_BASE, DecorExt, DecorInlineData,
    MT_FLAG_DECOR_CONCEAL, MT_FLAG_DECOR_CONCEAL_LINES, MT_FLAG_DECOR_HL, MT_FLAG_DECOR_SIGNHL,
    MT_FLAG_DECOR_SIGNTEXT, MT_FLAG_DECOR_VIRT_LINES, MT_FLAG_DECOR_VIRT_TEXT_INLINE, MTPair,
    mt_decor, mt_inspect, mt_invalid, mt_invalidate, mt_no_undo, mt_paired, mt_right,
};
use crate::mbyte::{mb_string2cells, utf_cluster_info, utf_slice2_str_char_info};
use crate::memline::ml_get_buf_len;
use crate::r#move::changed_window_setting;
use crate::msgpack_rpc::packer::Integer;
use crate::sign::init_sign_text;
use crate::window::WinInfoInfo;

use crate::cursor::{Colnr, CursorPos, Linenr};

const KEYSET_OPTIDX_GET_EXTMARK_HL_NAME: u64 = 2;
const KEYSET_OPTIDX_GET_EXTMARKS_TYPE: u64 = 1;
const KEYSET_OPTIDX_GET_EXTMARKS_LIMIT: u64 = 2;
const KEYSET_OPTIDX_GET_EXTMARKS_HL_NAME: u64 = 4;

const KEYSET_OPTIDX_SET_EXTMARK_ID: u64 = 1;
const KEYSET_OPTIDX_SET_EXTMARK_URL: u64 = 2;
const KEYSET_OPTIDX_SET_EXTMARK_SPELL: u64 = 3;
const KEYSET_OPTIDX_SET_EXTMARK_STRICT: u64 = 6;
const KEYSET_OPTIDX_SET_EXTMARK_END_COL: u64 = 7;
const KEYSET_OPTIDX_SET_EXTMARK_CONCEAL: u64 = 8;
const KEYSET_OPTIDX_SET_EXTMARK_HL_MODE: u64 = 9;
const KEYSET_OPTIDX_SET_EXTMARK_END_ROW: u64 = 10;
const KEYSET_OPTIDX_SET_EXTMARK_END_LINE: u64 = 11;
const KEYSET_OPTIDX_SET_EXTMARK_HL_GROUP: u64 = 12;
const KEYSET_OPTIDX_SET_EXTMARK_PRIORITY: u64 = 13;
const KEYSET_OPTIDX_SET_EXTMARK_SIGN_TEXT: u64 = 15;
const KEYSET_OPTIDX_SET_EXTMARK_VIRT_TEXT: u64 = 16;
const KEYSET_OPTIDX_SET_EXTMARK_VIRT_LINES: u64 = 19;
const KEYSET_OPTIDX_SET_EXTMARK_SUBPRIORITY: u64 = 20;
const KEYSET_OPTIDX_SET_EXTMARK_UNDO_RESTORE: u64 = 21;
const KEYSET_OPTIDX_SET_EXTMARK_CONCEAL_LINES: u64 = 22;
const KEYSET_OPTIDX_SET_EXTMARK_RIGHT_GRAVITY: u64 = 24;
const KEYSET_OPTIDX_SET_EXTMARK_VIRT_TEXT_POS: u64 = 26;
const KEYSET_OPTIDX_SET_EXTMARK_END_RIGHT_GRAVITY: u64 = 30;
const KEYSET_OPTIDX_SET_EXTMARK_VIRT_TEXT_WIN_COL: u64 = 31;
const KEYSET_OPTIDX_SET_EXTMARK_VIRT_LINES_OVERFLOW: u64 = 34;

const KEYSET_OPTIDX_NS_OPTS_WINS: u64 = 1;

#[derive(Default)]
pub struct KeyDictGetExtmark {
    pub is_set_get_extmark: OptionalKeys,
    pub details: Boolean,
    pub hl_name: Boolean,
}

#[derive(Default)]
pub struct KeyDictGetExtmarks {
    pub is_set_get_extmarks: OptionalKeys,
    pub limit: Integer,
    pub details: Boolean,
    pub hl_name: Boolean,
    pub overlap: Boolean,
    pub type_: NvimString,
}

#[derive(Default)]
pub struct KeyDictSetExtmark {
    pub is_set_set_extmark: OptionalKeys,
    pub id: Integer,
    pub end_line: Integer,
    pub end_row: Integer,
    pub end_col: Integer,
    pub hl_group: Object,
    pub virt_text: Array,
    pub virt_text_pos: NvimString,
    pub virt_text_win_col: Integer,
    pub virt_text_hide: Boolean,
    pub virt_text_repeat_linebreak: Boolean,
    pub hl_eol: Boolean,
    pub hl_mode: NvimString,
    pub invalidate: Boolean,
    pub ephemeral: Boolean,
    pub priority: Integer,
    pub right_gravity: Boolean,
    pub end_right_gravity: Boolean,
    pub virt_lines: Array,
    pub virt_lines_above: Boolean,
    pub virt_lines_leftcol: Boolean,
    pub virt_lines_overflow: NvimString,
    pub strict: Boolean,
    pub sign_text: NvimString,
    pub sign_hl_group: HLGroupID,
    pub number_hl_group: HLGroupID,
    pub line_hl_group: HLGroupID,
    pub cursorline_hl_group: HLGroupID,
    pub conceal: Object,
    pub conceal_lines: NvimString,
    pub spell: Boolean,
    pub ui_watched: Boolean,
    pub undo_restore: Boolean,
    pub url: NvimString,
    pub scoped: Boolean,
    pub _conceal_continuation: Boolean,
    pub _subpriority: Integer,
}

#[derive(Default)]
pub struct KeyDictSetDecorationProvider {
    pub is_set_set_decoration_provider: OptionalKeys,
    pub on_start: LuaRef,
    pub on_buf: LuaRef,
    pub on_win: LuaRef,
    pub on_line: LuaRef,
    pub on_range: LuaRef,
    pub on_end: LuaRef,
    pub _on_hl_def: LuaRef,
    pub _on_spell_nav: LuaRef,
    pub _on_conceal_line: LuaRef,
    pub _on_conceal: LuaRef,
}

#[derive(Clone, Default)]
pub struct KeyDictNsOpts {
    pub is_set_ns_opts: OptionalKeys,
    pub wins: Array,
}

struct ExtmarkNamespaceState {
    namespace_ids: std::cell::RefCell<Vec<(std::ffi::CString, i32)>>,
    namespace_localscope: std::cell::RefCell<crate::memory::FxHashSet<u32>>,
    next_namespace_id: std::cell::Cell<crate::msgpack_rpc::packer::ObjHandle>,
}

impl ExtmarkNamespaceState {
    fn new() -> Self {
        Self {
            namespace_ids: std::cell::RefCell::new(Vec::new()),
            namespace_localscope: std::cell::RefCell::new(crate::memory::fx_hashset()),
            next_namespace_id: std::cell::Cell::new(1),
        }
    }
}

std::thread_local! {
    static NS_STATE: ExtmarkNamespaceState = ExtmarkNamespaceState::new();
}

#[inline]
pub(crate) fn find_namespace_id_by_name(name: &std::ffi::CStr) -> Option<i32> {
    NS_STATE.with(|s| {
        s.namespace_ids
            .borrow()
            .iter()
            .find_map(|(k, v)| (k.as_c_str() == name).then_some(*v))
    })
}

#[inline]
pub fn ns_in_win(ns_id: u32, wp: &WinInfoInfo) -> bool {
    let is_local = NS_STATE.with(|s| {
        let localscope = s.namespace_localscope.borrow();
        !localscope.is_empty() && localscope.contains(&ns_id)
    });
    if !is_local {
        return true;
    }
    wp.ns_set_contains(ns_id)
}

// DLLEXPORT void api_extmark_free_all_mem(void);
pub fn api_extmark_free_all_mem() {
    NS_STATE.with(|s| {
        *s.namespace_ids.borrow_mut() = Vec::new();
        *s.namespace_localscope.borrow_mut() = crate::memory::fx_hashset();
    });
}

/// Creates a new namespace or gets an existing one. [namespace]()
///
/// Namespaces are used for buffer highlights and virtual text, see
/// |nvim_buf_set_extmark()|.
///
/// Namespaces can be named or anonymous. If `name` matches an existing
/// namespace, the associated id is returned. If `name` is an empty string
/// a new, anonymous namespace is created.
///
/// @param name Namespace name or empty string
/// @return Namespace id
// DLLEXPORT Integer nvim_create_namespace(String name)
//   FUNC_API_SINCE(5);
pub fn nvim_create_namespace(name: NvimString) -> Integer {
    let name_bytes = name.as_bytes();
    NS_STATE.with(|s| {
        if !name_bytes.is_empty()
            && let Some((_, id)) = s
                .namespace_ids
                .borrow()
                .iter()
                .find(|(k, _)| k.as_bytes() == name_bytes)
        {
            return i64::from(*id);
        }
        let id = s.next_namespace_id.get();
        s.next_namespace_id.set(id + 1);
        if !name_bytes.is_empty() {
            s.namespace_ids.borrow_mut().push((
                std::ffi::CString::new(name_bytes.to_vec()).unwrap_or_default(),
                id,
            ));
        }
        i64::from(id)
    })
}

/// Gets existing, non-anonymous |namespace|s.
///
/// @return dict that maps from names to namespace ids.
// DLLEXPORT DictOf(Integer) nvim_get_namespaces(Arena *arena)
//   FUNC_API_SINCE(5);
pub fn nvim_get_namespaces() -> Dict {
    NS_STATE.with(|s| {
        let ids = s.namespace_ids.borrow();
        let mut retval = Dict::with_capacity(ids.len());
        for (name, id) in &*ids {
            *retval.next_slot_mut() = KeyValuePair {
                key: cstr_as_string(Some(name)),
                value: integer_obj(i64::from(*id)),
            };
            retval.size += 1;
        }
        retval
    })
}

// DLLEXPORT const char *describe_ns(NS ns_id, const char *unknown);
pub fn describe_ns<'a>(
    ns_id: NS,
    unknown: &'a std::ffi::CStr,
) -> std::borrow::Cow<'a, std::ffi::CStr> {
    NS_STATE.with(|s| {
        for (name, id) in &*s.namespace_ids.borrow() {
            if *id == ns_id && !name.as_bytes().is_empty() {
                return std::borrow::Cow::Owned(name.clone());
            }
        }
        std::borrow::Cow::Borrowed(unknown)
    })
}

// DLLEXPORT bool ns_initialized(uint32_t ns);
pub fn ns_initialized(ns: u32) -> bool {
    if ns < 1 {
        return false;
    }
    ns < NS_STATE.with(|s| s.next_namespace_id.get() as u32)
}

// DLLEXPORT Array virt_text_to_array(VirtText vt, bool hl_name, Arena *arena);
pub fn virt_text_to_array(vt: &[VirtTextChunk], hl_name: bool) -> Array {
    if vt.is_empty() {
        return Array::new();
    }
    let groups = vt.iter().filter(|chunk| chunk.text.is_some()).count();
    Array::build(groups, |items| {
        for group in vt.split_inclusive(|chunk| chunk.text.is_some()) {
            let (chunk, preceding) = group.split_last().unwrap();
            let text = chunk
                .text
                .as_ref()
                .expect("virtual text highlight stack must end with text");
            let stacked = preceding.iter().filter(|chunk| chunk.hl_id >= 0).count();
            let highlight_count = stacked + usize::from(chunk.hl_id >= 0);
            items.push(array_obj(Array::build(
                1 + usize::from(highlight_count > 0),
                |chunk_items| {
                    chunk_items.push(string_obj(NvimString::from(text.clone())));
                    if stacked > 0 {
                        chunk_items.push(array_obj(Array::build(highlight_count, |highlights| {
                            highlights.extend(
                                group
                                    .iter()
                                    .filter(|chunk| chunk.hl_id >= 0)
                                    .map(|chunk| hl_group_name(chunk.hl_id, hl_name)),
                            );
                        })));
                    } else if chunk.hl_id >= 0 {
                        chunk_items.push(hl_group_name(chunk.hl_id, hl_name));
                    }
                },
            )));
        }
    })
}

fn extmark_to_array(extmark: MTPair, id: bool, add_dict: bool, hl_name: bool) -> Array {
    let start = extmark.start;
    Array::build(2 + usize::from(id) + usize::from(add_dict), |items| {
        if id {
            items.push(integer_obj(i64::from(start.id)));
        }
        items.push(integer_obj(i64::from(start.pos.row)));
        items.push(integer_obj(i64::from(start.pos.col)));
        if add_dict {
            items.push(dict_obj(Dict::build(8, |dict| {
                dict.push_static(c"ns_id", integer_obj(i64::from(start.ns)));
                dict.push_static(c"right_gravity", boolean_obj(mt_right(start)));

                if mt_paired(start) {
                    dict.push_static(c"end_row", integer_obj(i64::from(extmark.end_pos.row)));
                    dict.push_static(c"end_col", integer_obj(i64::from(extmark.end_pos.col)));
                    dict.push_static(c"end_right_gravity", boolean_obj(extmark.end_right_gravity));
                }
                if mt_no_undo(start) {
                    dict.push_static(c"undo_restore", boolean_obj(false));
                }
                if mt_invalidate(start) {
                    dict.push_static(c"invalidate", boolean_obj(true));
                }
                if mt_invalid(start) {
                    dict.push_static(c"invalid", boolean_obj(true));
                }
                decor_to_dict_legacy(dict, mt_decor(start), hl_name);
            })));
        }
    })
}

/// Gets the position (0-indexed) of an |extmark|.
///
/// @param buf  Buffer id, or 0 for current buffer
/// @param ns_id  |namespace| id
/// @param id  Extmark id
/// @param opts  Optional parameters. Keys:
///          - details: Whether to include the details dict
///          - hl_name: Whether to include highlight group name instead of id, true if omitted
/// @param[out] err   Error details, if any
/// @return 0-indexed (row, col, details?) tuple or empty list () if extmark id was absent.  The
/// optional `details` dictionary contains the same keys as `opts` in |nvim_buf_set_extmark()|,
/// except for `id`, `conceal_lines` and `ephemeral`. It also contains the following keys:
///
/// - ns_id: |namespace| id
/// - invalid: boolean that indicates whether the mark is hidden because the entirety of
/// text span range is deleted. See also the key `invalidate` in |nvim_buf_set_extmark()|.
// DLLEXPORT Tuple(Integer, Integer, *DictAs(extmark_details))
// nvim_buf_get_extmark_by_id(Buffer buf, Integer ns_id, Integer id, Dict(get_extmark) *opts,
//                            Arena *arena, Error *err)
//   FUNC_API_SINCE(7);
pub fn nvim_buf_get_extmark_by_id(
    buf: Buffer,
    ns_id: Integer,
    id: Integer,
    opts: &mut KeyDictGetExtmark,
) -> Result<Array, Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;

    if !ns_initialized(ns_id as u32) {
        return Err(api_err_invalid(c"ns_id", None, ns_id, false));
    }

    let details = opts.details;
    let hl_name = if has_key(opts.is_set_get_extmark, KEYSET_OPTIDX_GET_EXTMARK_HL_NAME) {
        opts.hl_name
    } else {
        true
    };

    let extmark = extmark_from_id(&b, ns_id as u32, id as u32);
    if extmark.start.pos.row < 0 {
        return Ok(Array::new());
    }
    Ok(extmark_to_array(extmark, false, details, hl_name))
}

/// Gets |extmarks| in "traversal order" from a |charwise| region defined by buffer positions
/// (inclusive, 0-indexed |api-indexing|).
///
/// Region can be given as (row,col) tuples, or valid extmark ids (whose
/// positions define the bounds). 0 and -1 are understood as (0,0) and (-1,-1)
/// respectively, thus the following are equivalent:
///
/// ```lua
/// vim.api.nvim_buf_get_extmarks(0, my_ns, 0, -1)
/// vim.api.nvim_buf_get_extmarks(0, my_ns, {0,0}, {-1,-1})
/// ```
///
/// If `end` is less than `start`, marks are returned in reverse order.
/// (Useful with `limit`, to get the first marks prior to a given position.)
///
/// Note:
/// - For a reverse range, `limit` does not actually affect the traversed range, just how many marks
///   are returned
/// - When using extmark ranges (marks with a end_row/end_col position) the `overlap` option might
///   be useful. Otherwise only the start position of an extmark will be considered.
/// - The |:marks| command can list extmarks.
/// - Legacy signs placed through the |:sign| commands are implemented as extmarks. Their details
///   array will contain a `sign_name` field.
///
/// Example:
///
/// ```lua
/// local api = vim.api
/// local pos = api.nvim_win_get_cursor(0)
/// local ns  = api.nvim_create_namespace('my-plugin')
/// -- Create new extmark at line 1, column 1.
/// local m1  = api.nvim_buf_set_extmark(0, ns, 0, 0)
/// -- Create new extmark at line 3, column 1.
/// local m2  = api.nvim_buf_set_extmark(0, ns, 2, 0)
/// -- Get extmarks only from line 3.
/// local ms  = api.nvim_buf_get_extmarks(0, ns, {2,0}, {2,0})
/// -- Get all marks in this buffer + namespace.
/// local all = api.nvim_buf_get_extmarks(0, ns, 0, -1)
/// vim.print(ms)
/// ```
///
/// @param buf  Buffer id, or 0 for current buffer
/// @param ns_id  |namespace| id, or -1 for all namespaces
/// @param start  Start of range: a 0-indexed (row, col) or valid extmark id
/// (whose position defines the bound). |api-indexing|
/// @param end  End of range (inclusive): a 0-indexed (row, col) or valid
/// extmark id (whose position defines the bound). |api-indexing|
/// @param opts  Optional parameters. Keys:
///          - details: Whether to include the details dict
///          - hl_name: Whether to include highlight group name instead of id, true if omitted
///          - limit:  Maximum number of marks to return
///          - overlap: Also include marks which overlap the range, even if
///                     their start position is less than `start`
///          - type: Filter marks by type: "highlight", "sign", "virt_text" and "virt_lines"
/// @param[out] err   Error details, if any
/// @return List of `[extmark_id, row, col, details?]` tuples in "traversal order". For the
/// `details` dictionary, see |nvim_buf_get_extmark_by_id()|.
// DLLEXPORT ArrayOf(DictAs(get_extmark_item)) nvim_buf_get_extmarks(Buffer buf, Integer ns_id,
//                                                                   Object start, Object end,
//                                                                   Dict(get_extmarks) *opts,
//                                                                   Arena *arena, Error *err)
//   FUNC_API_SINCE(7);
pub fn nvim_buf_get_extmarks(
    buf: Buffer,
    ns_id: Integer,
    start: Object,
    end: Object,
    opts: &mut KeyDictGetExtmarks,
) -> Result<Array, Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;

    if ns_id != -1 && !ns_initialized(ns_id as u32) {
        return Err(api_err_invalid(c"ns_id", None, ns_id, false));
    }

    let mask = opts.is_set_get_extmarks;
    let details = opts.details;
    let hl_name = if has_key(mask, KEYSET_OPTIDX_GET_EXTMARKS_HL_NAME) {
        opts.hl_name
    } else {
        true
    };

    let mut type_filter = K_EXTMARK_NONE;
    if has_key(mask, KEYSET_OPTIDX_GET_EXTMARKS_TYPE) {
        match opts.type_.cstr_bytes() {
            b"sign" => type_filter = K_EXTMARK_SIGN,
            b"virt_text" => type_filter = K_EXTMARK_VIRT_TEXT,
            b"virt_lines" => type_filter = K_EXTMARK_VIRT_LINES,
            b"highlight" => type_filter = K_EXTMARK_HIGHLIGHT,
            _ => {
                return Err(api_err_exp(
                    c"type",
                    c"sign, virt_text, virt_lines or highlight",
                    opts.type_.as_opt_cstr(),
                ));
            }
        }
    }

    let mut limit = if has_key(mask, KEYSET_OPTIDX_GET_EXTMARKS_LIMIT) {
        opts.limit
    } else {
        -1
    };

    if limit == 0 {
        return Ok(Array::new());
    } else if limit < 0 {
        limit = i64::MAX;
    }

    let l_pos = extmark_get_index_from_obj(&b, ns_id as u32, start, false)?;
    let mut l_row: i32 = l_pos.lnum;
    let mut l_col: Colnr = l_pos.col;

    let u_pos = extmark_get_index_from_obj(&b, ns_id as u32, end, true)?;
    let mut u_row: i32 = u_pos.lnum;
    let mut u_col: Colnr = u_pos.col;

    let rv_limit = limit as usize;
    let reverse = l_row > u_row || (l_row == u_row && l_col > u_col);
    if reverse {
        limit = i64::MAX;
        std::mem::swap(&mut l_row, &mut u_row);
        std::mem::swap(&mut l_col, &mut u_col);
    }

    let marks = extmark_get(
        &b,
        ns_id as u32,
        l_row,
        l_col,
        u_row,
        u_col,
        limit,
        type_filter,
        opts.overlap,
    );

    if reverse {
        Ok(marks
            .iter()
            .rev()
            .take(rv_limit)
            .map(|&mark| array_obj(extmark_to_array(mark, true, details, hl_name)))
            .collect())
    } else {
        Ok(marks
            .iter()
            .map(|&mark| array_obj(extmark_to_array(mark, true, details, hl_name)))
            .collect())
    }
}

/// Creates or updates an |extmark|.
///
/// By default a new extmark is created when no id is passed in, but it is also
/// possible to create a new mark by passing in a previously unused id or move
/// an existing mark by passing in its id. The caller must then keep track of
/// existing and unused ids itself. (Useful over RPC, to avoid waiting for the
/// return value.)
///
/// Using the optional arguments, it is possible to use this to highlight
/// a range of text, and also to associate virtual text to the mark.
///
/// If present, the position defined by `end_col` and `end_row` should be after
/// the start position in order for the extmark to cover a range.
/// An earlier end position is not an error, but then it behaves like an empty
/// range (no highlighting).
///
/// @param buf  Buffer id, or 0 for current buffer
/// @param ns_id  |namespace| id
/// @param line  Line where to place the mark, 0-based. |api-indexing|
/// @param col  Column where to place the mark, 0-based. |api-indexing|
/// @param opts  Optional parameters:
///               - conceal: (boolean|string) Conceals the range ("extmark-conceal") like
///                 |:syn-conceal|: a single char behaves like |:syn-cchar| (highlighted with
///                 "hl_group", default |hl-Conceal|); empty string or `true` conceals without
///                 cchar; `false` reveals text that lower-priority conceal hides. Lines 'wrap' at
///                 their (non-ephemeral) concealed width (takes precedence over legacy
///                 |:syn-conceal|, |matchadd()|).
///               - conceal_lines: (string) Line-level conceal. When set to an empty string (other
///                 values reserved for future use), the lines in the extmark range are not drawn;
///                 the next non-concealed line is drawn in their place. Requires 'conceallevel' >=
///                 2; subject to 'concealcursor' on the cursor line.
///               - cursorline_hl_group: Highlight group used for the 'signcolumn' text when the
///                 cursor is on the same line as the mark and 'cursorline' is enabled.
///               - end_col: End-column of the mark, 0-based exclusive, or -1 to extend the range to
///                 end of line (if strict=false).
///               - end_right_gravity: (boolean, default: false) Indicates which direction the extmark
///                 end-position (if any) will be shifted when new text is inserted (true=right, false=left).
///               - end_row: End-line of the mark, 0-based inclusive.
///               - ephemeral: For use with |nvim_set_decoration_provider()| callbacks. The mark
///                 will only be used for the current redraw cycle, and not stored in the buffer.
///               - hl_eol: When true, for a multiline highlight covering the EOL of a line,
///                 continue the highlight for the rest of the screen line (just like for diff and
///                 cursorline highlight).
///               - hl_group: Highlight group for the text range. This and below highlight groups
///                 can be given as a string or as an integer (|nvim_get_hl_id_by_name()|). Multiple
///                 highlight groups can be stacked by passing an array (highest-priority last).
///               - hl_mode: Controls how highlights are combined with the highlights of the text.
///                 Only affects virt_text highlights, but might affect `hl_group` in the future.
///                 - "replace": Only show the virt_text color. This is the default.
///                 - "combine": Combine with background text color.
///                 - "blend": Blend with background text color. Not supported for "inline" virt_text.
///               - id: Update this extmark instead of creating a new one.
///               - invalidate: (boolean) Indicates whether to hide the extmark if the entirety of
///                 its range is deleted. For hidden marks, an "invalid" key is added to the
///                 "details" array of |nvim_buf_get_extmarks()| and family. If "undo_restore" is
///                 false, the extmark is deleted instead.
///               - line_hl_group: Highlight group used for the whole line.
///               - number_hl_group: Highlight group used for the number column.
///               - priority: Priority of the highlight group, sign attribute or virtual text. For
///                 virtual text, the highest-priority item is drawn last. For example treesitter
///                 highlighting uses a value of 100.
///               - right_gravity: (boolean, default: true) Indicates which direction the extmark
///                 will be shifted when new text is inserted (true=right, false=left).
///               - sign_hl_group: Highlight group for `sign_text`.
///               - sign_text: (string, length 1-2) Displayed in 'signcolumn'.
///               - spell: (boolean) Indicates that spell checking should be performed within this
///                 extmark.
///               - strict: (boolean, default: true) Indicates extmark should not be placed if the
///                 line or column value is past end-of-buffer or end-of-line respectively.
///               - ui_watched: (boolean) Indicates the mark should be drawn by a UI; activates
///                 `win_extmark` [ui-multigrid] events. Note: the mark is positioned by virt_text
///                 attributes. Can be used with virt_text.
///               - undo_restore: (default: true) Restore the exact position of the mark if text
///                 around the mark was deleted and then restored by undo.
///               - url: URL stored on this extmark. In the TUI, the OSC 8 control
///                   sequence is used to generate a clickable hyperlink to this URL.
///               - virt_lines: List of virtual lines to place next to the mark, where each line is
///                 a list of `[text_chunk, hl]` tuples. Buffer and window options do not affect the
///                 display of the text, except 'tabstop' is used for hard tabs. The 'wrap' and
///                 'linebreak' options do not take effect, so the number of extra screen lines will
///                 match the list-size (but see `virt_lines_overflow`). By default lines are placed
///                 below the marked line. Special case: If the last `text_chunk` is empty,
///                 the corresponding `hl` will extend to the end of the line.
///               - virt_lines_above: Place virtual lines above instead.
///               - virt_lines_leftcol: Place virtual lines in the leftmost column of the window,
///                 bypassing sign and number columns.
///               - virt_lines_overflow: Controls display of virtual lines exceeding the viewport:
///                 - "auto": Decided by the 'wrap' option.
///                 - "scroll": Scroll horizontally with 'nowrap', otherwise the same as "trunc".
///                 - "trunc": Truncate on the right (default).
///                 - "wrap": Always wrap (regardless of the 'wrap' option).
///               - virt_text: [](virtual-text) stored and displayed by this mark. List of `[text, hl]`
///                 tuples, each representing a text chunk with a highlight `hl` which may be
///                 a single highlight group or a list of stacked highlight groups (highest-priority
///                 last).
///               - virt_text_hide: Hide the virtual text when the background text is selected or
///                 hidden because of scrolling with 'nowrap' or 'smoothscroll'. Currently only
///                 affects "overlay" virt_text.
///               - virt_text_pos: Position of virtual text:
///                 - "eol": One cell after the line text or its displayed 'listchars' EOL character
///                   (default).
///                 - "eol_right_align": Display right-aligned in the window unless the virtual text
///                   is longer than the space available. If the virtual text is too long, it is
///                   truncated to fit in the window after the EOL character. If the line is
///                   wrapped, the virtual text is shown after the end of the line rather than the
///                   previous screen line.
///                 - "overlay": Display over the specified column, without shifting the underlying text.
///                 - "right_align": Display right-aligned in the window.
///                 - "inline": Display at the specified column, and right-shift the buffer text as needed.
///               - virt_text_repeat_linebreak: Repeat the virtual text on wrapped lines.
///               - virt_text_win_col: Position the virtual text at a fixed window column (starting
///                 from the first text column of the screen line) instead of "virt_text_pos".
///
/// @param[out]  err   Error details, if any
/// @return Id of the created/updated extmark
// DLLEXPORT Integer nvim_buf_set_extmark(Buffer buf, Integer ns_id, Integer line, Integer col,
//                                        Dict(set_extmark) *opts, Error *err)
//   FUNC_API_SINCE(7);
pub fn nvim_buf_set_extmark(
    buf: Buffer,
    ns_id: Integer,
    mut line: Integer,
    mut col: Integer,
    opts: &mut KeyDictSetExtmark,
) -> Result<Integer, Error> {
    let mut hl = DECOR_HIGHLIGHT_INLINE_INIT;
    let mut sign = DECOR_SIGN_HIGHLIGHT_INIT;
    let mut virt_text = DecorVirtText {
        flags: 0,
        hl_mode: K_HL_MODE_UNKNOWN,
        priority: DECOR_PRIORITY_BASE,
        width: 0,
        col: 0,
        pos: K_VPOS_END_OF_LINE,
        data: DecorVirtTextData::empty(),
        next: crate::decoration::DecorVirtId::NULL,
    };
    let mut virt_lines = DecorVirtText {
        flags: K_VTIS_LINES,
        hl_mode: K_HL_MODE_UNKNOWN,
        priority: DECOR_PRIORITY_BASE,
        width: 0,
        col: 0,
        pos: K_VPOS_END_OF_LINE,
        data: DecorVirtTextData::empty_lines(),
        next: crate::decoration::DecorVirtId::NULL,
    };
    let mut url: Option<std::ffi::CString> = None;
    let mut has_hl = false;
    let mut has_hl_multiple = false;

    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;

    if !ns_initialized(ns_id as u32) {
        return Err(api_err_invalid(c"ns_id", None, ns_id, false));
    }

    let mask = opts.is_set_set_extmark;
    let mut id: u32 = 0;
    if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_ID) {
        if opts.id <= 0 {
            return Err(api_err_exp(c"id", c"positive Integer", None));
        }
        id = opts.id as u32;
    }

    let mut line2: i32 = -1;
    let mut did_end_line = false;

    if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_END_LINE) {
        if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_END_ROW) {
            return Err(api_error!(
                ErrorType::ErrorTypeValidation,
                c"%s",
                c"cannot use both 'end_row' and 'end_line'",
            ));
        }
        opts.end_row = opts.end_line;
        did_end_line = true;
    }

    let strict = if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_STRICT) {
        opts.strict
    } else {
        true
    };

    if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_END_ROW) || did_end_line {
        let val = opts.end_row;
        if val < 0 || (val > i64::from(b.b_ml.ml_line_count.get()) && strict) {
            return Err(api_err_range(c"end_row"));
        }
        line2 = val as i32;
    }

    let mut col2: Colnr = -1;
    if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_END_COL) {
        let mut val = opts.end_col;
        if !(-1..=MAXCOL).contains(&val) {
            return Err(api_err_range(c"end_col"));
        }
        if val == -1 {
            val = MAXCOL;
        }
        col2 = val as Colnr;
    }

    if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_HL_GROUP) {
        if let Object::Array(arr) = &opts.hl_group {
            if arr.size >= 1 {
                hl.hl_id = object_to_hl_id(arr[0].clone(), c"hl_group item")?;
            }
            for i in 1..arr.size {
                let hl_id = object_to_hl_id(arr[i].clone(), c"hl_group item")?;
                if hl_id != 0 {
                    has_hl_multiple = true;
                }
            }
        } else {
            hl.hl_id = object_to_hl_id(opts.hl_group.clone(), c"hl_group")?;
        }
        has_hl = hl.hl_id > 0;
    }

    sign.hl_id = opts.sign_hl_group as i32;
    sign.cursorline_hl_id = opts.cursorline_hl_group as i32;
    sign.number_hl_id = opts.number_hl_group as i32;
    sign.line_hl_id = opts.line_hl_group as i32;

    if sign.hl_id != 0
        || sign.cursorline_hl_id != 0
        || sign.number_hl_id != 0
        || sign.line_hl_id != 0
    {
        sign.flags |= K_SHIS_SIGN;
    }

    if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_CONCEAL) {
        match &opts.conceal {
            Object::Boolean(conceal) => {
                has_hl = true;
                hl.flags |= if *conceal {
                    K_SHCONCEAL
                } else {
                    K_SHCONCEAL_OFF
                };
            }
            Object::String(conceal_str) => {
                has_hl = true;
                hl.flags |= K_SHCONCEAL;
                if conceal_str.size > 0 {
                    let ci = utf_slice2_str_char_info(conceal_str.as_bytes());
                    let cli = utf_cluster_info(ci);
                    if ci.chr.value < 0x20 || cli.cells > 2 {
                        return Err(api_error!(
                            ErrorType::ErrorTypeValidation,
                            c"%s",
                            c"conceal char must be printable",
                        ));
                    }
                    hl.conceal_char = schar_from_cluster(ci, cli);
                }
            }
            _ => {
                return Err(api_err_exp(
                    c"conceal",
                    c"String or Boolean",
                    Some(api_typename(opts.conceal.obj_type())),
                ));
            }
        }
    }

    if opts._conceal_continuation {
        if (hl.flags & K_SHCONCEAL) == 0 {
            return Err(api_error!(
                ErrorType::ErrorTypeValidation,
                c"%s",
                c"_conceal_continuation requires conceal",
            ));
        }
        hl.flags |= K_SHCONCEAL_CONT;
    }

    if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_CONCEAL_LINES) {
        hl.flags |= K_SHCONCEAL_LINES;
        has_hl = true;
        if !opts.conceal_lines.cstr_bytes().is_empty() {
            return Err(api_error!(
                ErrorType::ErrorTypeValidation,
                c"%s",
                c"conceal_lines has to be an empty string",
            ));
        }
    }

    if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_VIRT_TEXT) {
        virt_text.data = DecorVirtTextData::VirtText(parse_virt_text(
            opts.virt_text.clone(),
            Some(&mut virt_text.width),
            false,
        )?);
    }

    if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_VIRT_TEXT_POS) {
        let str_val = &opts.virt_text_pos;
        match str_val.cstr_bytes() {
            b"eol" => virt_text.pos = K_VPOS_END_OF_LINE,
            b"overlay" => virt_text.pos = K_VPOS_OVERLAY,
            b"right_align" => virt_text.pos = K_VPOS_RIGHT_ALIGN,
            b"eol_right_align" => virt_text.pos = K_VPOS_END_OF_LINE_RIGHT_ALIGN,
            b"inline" => virt_text.pos = K_VPOS_INLINE,
            _ => {
                return Err(api_err_invalid(
                    c"virt_text_pos",
                    str_val.as_opt_cstr(),
                    0,
                    true,
                ));
            }
        }
    }

    if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_VIRT_TEXT_WIN_COL) {
        virt_text.col = opts.virt_text_win_col as i32;
        virt_text.pos = K_VPOS_WIN_COL;
    }

    hl.flags |= if opts.hl_eol { K_SHHL_EOL } else { 0 };
    virt_text.flags |= (if opts.virt_text_hide { K_VTHIDE } else { 0 })
        | (if opts.virt_text_repeat_linebreak {
            K_VTREPEAT_LINEBREAK
        } else {
            0
        });

    if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_HL_MODE) {
        let str_val = &opts.hl_mode;
        match str_val.cstr_bytes() {
            b"replace" => virt_text.hl_mode = K_HL_MODE_REPLACE,
            b"combine" => virt_text.hl_mode = K_HL_MODE_COMBINE,
            b"blend" => {
                if virt_text.pos == K_VPOS_INLINE {
                    return Err(api_error!(
                        ErrorType::ErrorTypeValidation,
                        c"%s",
                        c"cannot use 'blend' hl_mode with inline virtual text",
                    ));
                }
                virt_text.hl_mode = K_HL_MODE_BLEND;
            }
            _ => {
                return Err(api_err_invalid(c"hl_mode", str_val.as_opt_cstr(), 0, true));
            }
        }
    }

    let virt_lines_flags = if opts.virt_lines_leftcol {
        K_VLLEFTCOL
    } else {
        0
    };
    let mut virt_lines_overflow = K_VLOVERFLOW_TRUNC;
    if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_VIRT_LINES_OVERFLOW) {
        let str_val = &opts.virt_lines_overflow;
        match str_val.cstr_bytes() {
            b"scroll" => virt_lines_overflow = K_VLOVERFLOW_SCROLL,
            b"wrap" => virt_lines_overflow = K_VLOVERFLOW_WRAP,
            b"auto" => virt_lines_overflow = K_VLOVERFLOW_AUTO,
            b"trunc" => {}
            _ => {
                return Err(api_err_invalid(
                    c"virt_lines_overflow",
                    str_val.as_opt_cstr(),
                    0,
                    true,
                ));
            }
        }
    }

    if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_VIRT_LINES) {
        let a = &opts.virt_lines;
        for item in a.as_slice() {
            let Object::Array(chunks) = item else {
                return Err(api_err_exp(
                    c"virt_text_line",
                    api_typename(ObjectType::ObjectTypeArray),
                    Some(api_typename(item.obj_type())),
                ));
            };
            let mut dummig: i32 = 0;
            let jtem = parse_virt_text(chunks.clone(), Some(&mut dummig), false)?;
            virt_lines.data.virt_lines_mut().push(VirtLine {
                line: std::rc::Rc::new(jtem),
                flags: virt_lines_flags,
                overflow: virt_lines_overflow,
            });
        }
    }

    virt_lines.flags |= if opts.virt_lines_above {
        K_VTLINES_ABOVE
    } else {
        0
    };

    if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_PRIORITY) {
        if !((0..=i64::from(u16::MAX)).contains(&opts.priority)) {
            return Err(api_err_range(c"priority"));
        }
        let prio = opts.priority as DecorPriority;
        hl.priority = prio;
        sign.priority = prio;
        virt_text.priority = prio;
        virt_lines.priority = prio;
    }

    if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_SIGN_TEXT) {
        sign.text[0] = 0;
        if !init_sign_text(None, &mut sign.text, opts.sign_text.as_bytes()) {
            return Err(api_err_invalid(c"sign_text", Some(c""), 0, true));
        }
        sign.flags |= K_SHIS_SIGN;
    }

    let right_gravity = if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_RIGHT_GRAVITY) {
        opts.right_gravity
    } else {
        true
    };

    if line2 == -1 && col2 == -1 && has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_END_RIGHT_GRAVITY) {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"%s",
            c"cannot set end_right_gravity without end_row or end_col",
        ));
    }

    let mut len: Colnr = 0;

    if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_SPELL) {
        hl.flags |= if opts.spell {
            K_SHSPELL_ON
        } else {
            K_SHSPELL_OFF
        };
        has_hl = true;
    }

    if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_URL) {
        url = Some(string_to_cstr(opts.url.clone()));
        has_hl = true;
    }

    if opts.ui_watched {
        hl.flags |= K_SHUIWATCHED;
        if virt_text.pos == K_VPOS_OVERLAY {
            hl.flags |= K_SHUIWATCHED_OVERLAY;
        }
        has_hl = true;
    }

    if line < 0 {
        return Err(api_err_range(c"line"));
    }

    if line > i64::from(b.b_ml.ml_line_count.get()) {
        if strict {
            return Err(api_err_range(c"line"));
        }
        line = i64::from(b.b_ml.ml_line_count.get());
    } else if line < i64::from(b.b_ml.ml_line_count.get()) {
        len = if opts.ephemeral {
            MAXCOL as Colnr
        } else {
            ml_get_buf_len(&b, (line as Linenr) + 1)
        };
    }

    if col == -1 {
        col = i64::from(len);
    } else if col > i64::from(len) {
        if strict {
            return Err(api_err_range(c"col"));
        }
        col = i64::from(len);
    } else if col < -1 {
        return Err(api_err_range(c"col"));
    }

    if col2 >= 0 {
        if line2 >= 0 && line2 < b.b_ml.ml_line_count.get() {
            len = if opts.ephemeral {
                MAXCOL as Colnr
            } else {
                ml_get_buf_len(&b, line2 + 1)
            };
        } else if line2 == b.b_ml.ml_line_count.get() {
            len = 0;
        } else {
            line2 = line as i32;
        }
        if col2 > len {
            if strict {
                return Err(api_err_range(c"end_col"));
            }
            col2 = len;
        }
    } else if line2 >= 0 {
        col2 = 0;
    }

    if opts.ephemeral
        && screen_state().with_decor_state(|ds| !ds.win.is_null() && ds.win.w_buffer.get() == b)
    {
        let r = line as i32;
        let c = col as i32;
        if line2 == -1 {
            line2 = r;
            col2 = c;
        }

        let mut subpriority: DecorPriority = 0;
        if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_SUBPRIORITY) {
            if !((0..=i64::from(u16::MAX)).contains(&opts._subpriority)) {
                return Err(api_err_range(c"_subpriority"));
            }
            subpriority = opts._subpriority as DecorPriority;
        }

        if !virt_text.data.virt_text().is_empty() {
            let vt_id = decor_put_vt(virt_text, crate::decoration::DecorVirtId::NULL);
            screen_state().with_decor_state_mut(|ds| {
                decor_range_add_virt(ds, r, c, line2, col2, vt_id, true);
            });
        }
        if !virt_lines.data.virt_lines().is_empty() {
            let vt_id = decor_put_vt(virt_lines, crate::decoration::DecorVirtId::NULL);
            screen_state().with_decor_state_mut(|ds| {
                decor_range_add_virt(ds, r, c, line2, col2, vt_id, true);
            });
        }
        if has_hl {
            let mut sh = decor_sh_from_inline(hl);
            sh.url = url.take();
            screen_state().with_decor_state_mut(|ds| {
                decor_range_add_sh(
                    ds,
                    r,
                    c,
                    line2,
                    col2,
                    &sh,
                    true,
                    ns_id as u32,
                    id,
                    subpriority,
                );
            });
        }
    } else {
        if opts.ephemeral {
            return Err(api_error!(
                ErrorType::ErrorTypeException,
                c"cannot set emphemeral mark outside of a decoration provider",
            ));
        }

        let mut decor_flags: u32 = 0;
        let mut decor_alloc = crate::decoration::DecorVirtId::NULL;
        if !virt_text.data.virt_text().is_empty() {
            if virt_text.pos == K_VPOS_INLINE {
                decor_flags |= MT_FLAG_DECOR_VIRT_TEXT_INLINE;
            }
            decor_alloc = decor_put_vt(virt_text, decor_alloc);
        }
        if !virt_lines.data.virt_lines().is_empty() {
            decor_alloc = decor_put_vt(virt_lines, decor_alloc);
            decor_flags |= MT_FLAG_DECOR_VIRT_LINES;
        }

        let mut decor_indexed: u32 = DECOR_ID_INVALID;

        if (sign.flags & K_SHIS_SIGN) != 0 {
            if sign.text[0] != 0 {
                decor_flags |= MT_FLAG_DECOR_SIGNTEXT;
            }
            if sign.number_hl_id != 0 || sign.line_hl_id != 0 || sign.cursorline_hl_id != 0 {
                decor_flags |= MT_FLAG_DECOR_SIGNHL;
            }
            sign.next = decor_indexed;
            decor_indexed = decor_put_sh(sign);
        }

        if has_hl_multiple {
            let arr = opts
                .hl_group
                .as_array()
                .expect("validated highlight group array");
            let mut i = arr.size - 1;
            while i > 0 {
                let hl_id = match object_to_hl_id(arr[i].clone(), c"hl_group item") {
                    Ok(id) => id,
                    Err(e) => {
                        decor_free(DecorInline {
                            data: DecorInlineData::Ext(DecorExt {
                                sh_idx: decor_indexed,
                                vt: decor_alloc,
                            }),
                        });
                        return Err(e);
                    }
                };
                if hl_id > 0 {
                    let mut sh = DECOR_SIGN_HIGHLIGHT_INIT;
                    sh.hl_id = hl_id;
                    sh.flags = if opts.hl_eol { K_SHHL_EOL } else { 0 };
                    sh.next = decor_indexed;
                    decor_indexed = decor_put_sh(sh);
                    decor_flags |= MT_FLAG_DECOR_HL;
                }
                i -= 1;
            }
        }

        if (hl.flags & K_SHCONCEAL) != 0 {
            decor_flags |= MT_FLAG_DECOR_CONCEAL;
        }
        if (hl.flags & K_SHCONCEAL_LINES) != 0 {
            decor_flags |= MT_FLAG_DECOR_CONCEAL_LINES;
        }

        let mut decor = DecorInline {
            data: DecorInlineData::Hl(DECOR_HIGHLIGHT_INLINE_INIT),
        };
        if !decor_alloc.is_null()
            || decor_indexed != DECOR_ID_INVALID
            || url.is_some()
            || schar_high(hl.conceal_char)
        {
            if has_hl {
                let mut sh = decor_sh_from_inline(hl);
                sh.url = url.take();
                sh.next = decor_indexed;
                decor_indexed = decor_put_sh(sh);
            }
            decor.data = DecorInlineData::Ext(DecorExt {
                sh_idx: decor_indexed,
                vt: decor_alloc,
            });
        } else {
            decor.data = DecorInlineData::Hl(hl);
        }

        if has_hl {
            decor_flags |= MT_FLAG_DECOR_HL;
        }

        let undo_restore = if has_key(mask, KEYSET_OPTIDX_SET_EXTMARK_UNDO_RESTORE) {
            opts.undo_restore
        } else {
            true
        };

        extmark_set(
            &b,
            ns_id as u32,
            Some(&mut id),
            line as i32,
            col as Colnr,
            line2,
            col2,
            decor,
            decor_flags,
            right_gravity,
            opts.end_right_gravity,
            !undo_restore,
            opts.invalidate,
        );
    }

    Ok(i64::from(id))
}

/// Removes an |extmark|.
///
/// @param buf Buffer id, or 0 for current buffer
/// @param ns_id |namespace| id
/// @param id Extmark id
/// @param[out] err   Error details, if any
/// @return true if the extmark was found, else false
// DLLEXPORT Boolean nvim_buf_del_extmark(Buffer buf, Integer ns_id, Integer id, Error *err)
//   FUNC_API_SINCE(7);
pub fn nvim_buf_del_extmark(buf: Buffer, ns_id: Integer, id: Integer) -> Result<Boolean, Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;
    if !ns_initialized(ns_id as u32) {
        return Err(api_err_invalid(c"ns_id", None, ns_id, false));
    }
    Ok(extmark_del_id(&b, ns_id as u32, id as u32))
}

/// Clears |namespace|d objects (highlights, |extmarks|, virtual text) from
/// a region.
///
/// Lines are 0-indexed. |api-indexing|  To clear the namespace in the entire
/// buffer, specify line_start=0 and line_end=-1.
///
/// @param buf     Buffer id, or 0 for current buffer
/// @param ns_id      Namespace to clear, or -1 to clear all namespaces.
/// @param line_start Start of range of lines to clear
/// @param line_end   End of range of lines to clear (exclusive) or -1 to clear
///                   to end of buffer.
/// @param[out] err   Error details, if any
// DLLEXPORT void nvim_buf_clear_namespace(Buffer buf, Integer ns_id, Integer line_start,
//                                         Integer line_end, Error *err)
//   FUNC_API_SINCE(5);
pub fn nvim_buf_clear_namespace(
    buf: Buffer,
    ns_id: Integer,
    line_start: Integer,
    mut line_end: Integer,
) -> Result<(), Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;

    if !(0..MAXLNUM).contains(&line_start) {
        return Err(api_err_range(c"line number"));
    }

    if !(0..=MAXLNUM).contains(&line_end) {
        line_end = MAXLNUM;
    }
    extmark_clear(
        &b,
        if ns_id < 0 { 0 } else { ns_id as u32 },
        line_start as i32,
        0,
        (line_end as i32) - 1,
        MAXCOL as Colnr,
    );
    Ok(())
}

/// Set or change decoration provider for a |namespace|
///
/// This is a very general purpose interface for having Lua callbacks
/// being triggered during the redraw code.
///
/// The expected usage is to set |extmarks| for the currently
/// redrawn buffer. |nvim_buf_set_extmark()| can be called to add marks
/// on a per-window or per-lines basis. Use the `ephemeral` key to only
/// use the mark for the current screen redraw (the callback will be called
/// again for the next redraw).
///
/// Note: this function should not be called often. Rather, the callbacks
/// themselves can be used to throttle unneeded callbacks. the `on_start`
/// callback can return `false` to disable the provider until the next redraw.
/// Similarly, return `false` in `on_win` will skip the `on_line` and `on_range` calls
/// for that window (but any extmarks set in `on_win` will still be used).
/// A plugin managing multiple sources of decoration should ideally only set
/// one provider, and merge the sources internally. You can use multiple `ns_id`
/// for the extmarks set/modified inside the callback anyway.
///
/// Note: doing anything other than setting extmarks is considered experimental.
/// Doing things like changing options are not explicitly forbidden, but is
/// likely to have unexpected consequences (such as 100% CPU consumption).
/// Doing `vim.rpcnotify` should be OK, but `vim.rpcrequest` is quite dubious
/// for the moment.
///
/// Note: It is not allowed to remove or update extmarks in `on_line` or `on_range` callbacks.
///
/// Note: Callbacks will not run for |window-hidden|, as they are not redrawn.
///
/// @param ns_id  |namespace| id
/// @param opts  Table of callbacks:
///             - on_buf: called for each buffer being redrawn (once per edit,
///               before window callbacks)
///               ```
///                 ["buf", bufnr, tick]
///               ```
///             - on_end: called at the end of a redraw cycle
///               ```
///                 ["end", tick]
///               ```
///             - on_line: (deprecated, use on_range instead)
///               ```
///                 ["line", winid, bufnr, row]
///               ```
///             - on_range: called for each buffer range being redrawn.
///               Range is end-exclusive and may span multiple lines. Range
///               bounds point to the first byte of a character. An end position
///               of the form (lnum, 0), including (number of lines, 0), is valid
///               and indicates that EOL of the preceding line is included.
///               ```
///                 ["range", winid, bufnr, begin_row, begin_col, end_row, end_col]
///               ```
///
///               In addition to returning a boolean, it is also allowed to
///               return a `skip_row, skip_col` pair of integers. This implies
///               that this function does not need to be called until a range
///               which continues beyond the skipped position. A single integer
///               return value `skip_row` is short for `skip_row, 0`
///
///             - on_start: called first on each screen redraw
///               ```
///                 ["start", tick]
///               ```
///             - on_win: called when starting to redraw a specific window.
///               ```
///                 ["win", winid, bufnr, toprow, botrow]
///               ```
// DLLEXPORT void nvim_set_decoration_provider(Integer ns_id, Dict(set_decoration_provider) *opts,
//                                             Error *err)
//   FUNC_API_SINCE(7) FUNC_API_LUA_ONLY;
pub fn nvim_set_decoration_provider(
    ns_id: Integer,
    opts: &mut KeyDictSetDecorationProvider,
) -> Result<(), Error> {
    with_decor_provider_mut(ns_id as NS, true, |p| {
        decor_provider_clear(Some(&mut *p));

        let pairs: [(&mut LuaRef, &mut LuaRef); 10] = [
            (&mut opts.on_start, &mut p.redraw_start),
            (&mut opts.on_buf, &mut p.redraw_buf),
            (&mut opts.on_win, &mut p.redraw_win),
            (&mut opts.on_line, &mut p.redraw_line),
            (&mut opts.on_range, &mut p.redraw_range),
            (&mut opts.on_end, &mut p.redraw_end),
            (&mut opts._on_hl_def, &mut p.hl_def),
            (&mut opts._on_spell_nav, &mut p.spell_nav),
            (&mut opts._on_conceal_line, &mut p.conceal_line),
            (&mut opts._on_conceal, &mut p.conceal),
        ];

        for (src, dst) in pairs {
            if *src > 0 {
                *dst = *src;
                *src = LUA_NOREF;
            }
        }

        p.state = K_DECOR_PROVIDER_ACTIVE;
        p.hl_valid += 1;
        p.hl_cached = false;
    });
    redraw_all_later(UPD_NOT_VALID);
    Ok(())
}

/// @nodoc
/// Enables (or disables) the `_on_conceal` decoration providers for `buf`: measuring a row runs
/// them first, so rows not yet drawn are measured concealed. Each enable needs one disable.
// DLLEXPORT void nvim__buf_set_conceal_provider(Buffer buf, Boolean enabled, Error *err)
//   FUNC_API_LUA_ONLY;
pub fn nvim_buf_set_conceal_provider(buf: Buffer, enabled: Boolean) -> Result<(), Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;
    let count = b.b_conceal_providers.get() + if enabled { 1 } else { -1 };
    if count < 0 {
        return Err(api_error!(
            ErrorType::ErrorTypeValidation,
            c"%s",
            c"Conceal provider is not enabled",
        ));
    }
    b.b_conceal_providers.set(count);
    if count != if enabled { 1 } else { 0 } {
        return Ok(());
    }
    let b_ptr = b;
    for tp in for_all_tabpages_ptr() {
        for wp in win_iter_ptr(if workspace_state().curtab.get() == tp {
            workspace_state().firstwin.get()
        } else {
            tp.tp_firstwin.get()
        }) {
            if wp.w_buffer.get() == b_ptr {
                changed_window_setting(&wp);
            }
        }
    }
    Ok(())
}

fn extmark_get_index_from_obj(
    b: &FileBuf,
    ns_id: u32,
    obj: Object,
    _end: bool,
) -> Result<CursorPos, Error> {
    if let Object::Integer(id) = obj {
        if id == 0 {
            return Ok(CursorPos {
                lnum: 0,
                col: 0,
                coladd: 0,
            });
        } else if id == -1 {
            return Ok(CursorPos {
                lnum: MAXLNUM as i32,
                col: MAXCOL as Colnr,
                coladd: 0,
            });
        } else if id < 0 {
            return Err(api_err_invalid(c"mark id", None, id, false));
        }

        let extmark = extmark_from_id(b, ns_id, id as u32);
        if extmark.start.pos.row < 0 {
            return Err(api_err_invalid(c"mark id (not found)", None, id, false));
        }
        Ok(CursorPos {
            lnum: extmark.start.pos.row,
            col: extmark.start.pos.col,
            coladd: 0,
        })
    } else if let Object::Array(pos) = obj {
        let [Object::Integer(pos_row), Object::Integer(pos_col)] = pos.as_slice() else {
            return Err(api_err_exp(c"mark position", c"2 Integer items", None));
        };
        let (pos_row, pos_col) = (*pos_row, *pos_col);
        Ok(CursorPos {
            lnum: (if pos_row >= 0 { pos_row } else { MAXLNUM }) as i32,
            col: (if pos_col >= 0 { pos_col } else { MAXCOL }) as Colnr,
            coladd: 0,
        })
    } else {
        Err(api_err_exp(
            c"mark position",
            c"mark id Integer or 2-item Array",
            None,
        ))
    }
}

// DLLEXPORT VirtText parse_virt_text(Array chunks, Error *err, int *width, bool untab);
pub fn parse_virt_text(
    chunks: Array,
    width: Option<&mut i32>,
    untab: bool,
) -> Result<VirtText, Error> {
    let mut virt_text = VirtText::new();
    let mut w: i32 = 0;

    for item in chunks.as_slice() {
        let Object::Array(chunk) = item else {
            return Err(api_err_exp(
                c"chunk",
                api_typename(ObjectType::ObjectTypeArray),
                Some(api_typename(item.obj_type())),
            ));
        };
        let str_val = match chunk.as_slice() {
            [Object::String(value), ..] if chunk.size <= 2 => value,
            _ => {
                return Err(api_error!(
                    ErrorType::ErrorTypeValidation,
                    c"%s",
                    c"Invalid chunk: expected Array with 1 or 2 Strings",
                ));
            }
        };
        let mut hl_id: i32 = -1;
        if chunk.size == 2 {
            let hl = &chunk[1];
            if let Object::Array(arr) = hl {
                for j in 0..arr.size {
                    hl_id = object_to_hl_id(arr[j].clone(), c"virt_text highlight")?;
                    if j < arr.size - 1 {
                        virt_text.push(VirtTextChunk { text: None, hl_id });
                    }
                }
            } else {
                hl_id = object_to_hl_id(hl.clone(), c"virt_text highlight")?;
            }
        }

        let text_cstr = transstr(
            if str_val.size > 0 {
                str_val.cstr_bytes()
            } else {
                b""
            },
            untab,
        );
        w += mb_string2cells(text_cstr.as_bytes());

        virt_text.push(VirtTextChunk {
            text: Some(text_cstr.into()),
            hl_id,
        });
    }

    if let Some(width) = width {
        *width = w;
    }
    Ok(virt_text)
}

/// @nodoc
// DLLEXPORT String nvim__buf_debug_extmarks(Buffer buf, Boolean keys, Boolean dot, Error *err)
//   FUNC_API_SINCE(7) FUNC_API_RET_ALLOC;
pub fn nvim_buf_debug_extmarks(
    buf: Buffer,
    keys: Boolean,
    dot: Boolean,
) -> Result<NvimString, Error> {
    let b = crate::api::private::helpers::find_buffer_by_handle(buf)?;
    Ok(b.with_marktree(|mt| mt_inspect(mt, keys, dot)))
}

/// Set some properties for namespace
///
/// @param ns_id Namespace
/// @param opts Optional parameters to set:
///           - wins: a list of windows to be scoped in
///
// DLLEXPORT void nvim__ns_set(Integer ns_id, Dict(ns_opts) *opts, Error *err);
pub fn nvim_ns_set(ns_id: Integer, opts: &mut KeyDictNsOpts) -> Result<(), Error> {
    if !ns_initialized(ns_id as u32) {
        return Err(api_err_invalid(c"ns_id", None, ns_id, false));
    }

    let mut set_scoped = true;

    if has_key(opts.is_set_ns_opts, KEYSET_OPTIDX_NS_OPTS_WINS) {
        if opts.wins.size == 0 {
            set_scoped = false;
        }

        let mut windows: std::collections::HashSet<*mut WinInfoInfo> =
            std::collections::HashSet::new();
        for i in 0..opts.wins.size {
            // Preserve the window-list boundary's existing scalar coercions.
            let win = match &opts.wins[i] {
                Object::Integer(value)
                | Object::Buffer(value)
                | Object::Window(value)
                | Object::Tabpage(value) => *value,
                Object::Boolean(value) => i64::from(*value),
                Object::LuaRef(value) => i64::from(*value),
                _ => 0,
            };
            let wp = find_window_by_handle(win as Window)?;
            windows.insert(wp.as_ptr());
        }

        for tp in for_all_tabpages_ptr() {
            for wp in for_all_windows_in_tab_ptr(&tp) {
                if windows.contains(&wp.as_ptr())
                    && wp.ns_set_insert(ns_id as u32)
                    && (*wp).buf().extmark_ns_contains(ns_id as u32)
                {
                    changed_window_setting(&wp);
                }

                if !windows.contains(&wp.as_ptr())
                    && wp.ns_set_remove(ns_id as u32)
                    && (*wp).buf().extmark_ns_contains(ns_id as u32)
                {
                    changed_window_setting(&wp);
                }
            }
        }
    }

    let scope_changed = NS_STATE.with(|s| {
        if set_scoped {
            s.namespace_localscope.borrow_mut().insert(ns_id as u32)
        } else {
            s.namespace_localscope.borrow_mut().remove(&(ns_id as u32))
        }
    });
    if scope_changed {
        for tp in for_all_tabpages_ptr() {
            for wp in for_all_windows_in_tab_ptr(&tp) {
                if wp.buf().extmark_ns_contains(ns_id as u32) {
                    changed_window_setting(&wp);
                }
            }
        }
    }
    Ok(())
}

/// Get the properties for namespace
///
/// @param ns_id Namespace
/// @return  Map defining the namespace properties, see |nvim__ns_set()|
// DLLEXPORT Dict(ns_opts) nvim__ns_get(Integer ns_id, Arena *arena, Error *err);
pub fn nvim_ns_get(ns_id: Integer) -> Result<KeyDictNsOpts, Error> {
    let mut opts = KeyDictNsOpts {
        is_set_ns_opts: 1u64 << KEYSET_OPTIDX_NS_OPTS_WINS,
        wins: Array::new(),
    };

    if !ns_initialized(ns_id as u32) {
        return Err(api_err_invalid(c"ns_id", None, ns_id, false));
    }

    if !NS_STATE.with(|s| s.namespace_localscope.borrow().contains(&(ns_id as u32))) {
        return Ok(opts);
    }

    let mut count = 0usize;
    for tp in for_all_tabpages_ptr() {
        for wp in for_all_windows_in_tab_ptr(&tp) {
            if wp.ns_set_contains(ns_id as u32) {
                count += 1;
            }
        }
    }

    let mut windows = Array::with_capacity(count);

    for tp in for_all_tabpages_ptr() {
        for wp in for_all_windows_in_tab_ptr(&tp) {
            if wp.ns_set_contains(ns_id as u32) {
                windows.push(integer_obj(i64::from(wp.handle)));
            }
        }
    }

    opts.wins = windows;
    Ok(opts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marktree::{
        MT_FLAG_INVALIDATE, MT_FLAG_PAIRED, MT_FLAG_RIGHT_GRAVITY, MTKey, MTPos,
    };

    #[test]
    fn virtual_text_snapshots_share_storage_through_replacement() {
        let text: std::rc::Rc<std::ffi::CStr> =
            std::rc::Rc::from(c"Unused declaration: check the result and its callers");
        let owner = std::rc::Rc::downgrade(&text);
        let bytes = text.as_ptr().cast::<u8>();
        let mut chunks = [VirtTextChunk {
            text: Some(text),
            hl_id: -1,
        }];
        let snapshot = virt_text_to_array(&chunks, false);
        chunks[0].text = Some(std::rc::Rc::from(c"replacement"));
        drop(chunks);

        let Object::Array(chunk) = &snapshot[0] else {
            panic!("expected a virtual-text chunk");
        };
        let Object::String(text) = &chunk[0] else {
            panic!("expected virtual text");
        };
        assert_eq!(
            text.as_bytes(),
            b"Unused declaration: check the result and its callers"
        );
        assert_eq!(text.as_bytes().as_ptr(), bytes);
        drop(snapshot);
        assert!(owner.upgrade().is_none());
    }

    #[test]
    fn mt_key_flag_predicates() {
        let key = MTKey {
            pos: MTPos { row: 1, col: 2 },
            ns: 3,
            id: 4,
            flags: MT_FLAG_RIGHT_GRAVITY | MT_FLAG_PAIRED | MT_FLAG_INVALIDATE,
            decor_data: DecorInlineData::Hl(DECOR_HIGHLIGHT_INLINE_INIT),
        };
        assert!(mt_right(key));
        assert!(mt_paired(key));
        assert!(mt_invalidate(key));
        assert!(!mt_no_undo(key));
        assert!(!mt_invalid(key));
    }
}
