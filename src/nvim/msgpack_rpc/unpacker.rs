//! Msgpack-RPC and ShaDa deserializer (`src/nvim/msgpack_rpc/unpacker.c`).
#![forbid(unsafe_code)]

use crate::api::private::dispatch::{MsgpackRpcRequestHandler, msgpack_rpc_get_handler_for};
use crate::api::private::helpers::{api_error, nil_obj};
use crate::api::private::validate::{
    Array, Dict, Error, ErrorType, NvimString, Object, ObjectType,
};
use crate::lua::converter::{Boolean, FieldHashfn};
use crate::mpack::mpack_core::{
    MPACK_OK, MpackTokbuf, MpackToken, MpackTokenType, mpack_read, mpack_read_chunk, mpack_rtoken,
    mpack_tokbuf_init,
};
use crate::mpack::object::{
    MpackData, MpackParseHandler, MpackParser, mpack_parse, mpack_parser_init,
};
use crate::msgpack_rpc::packer::{EXT_OBJECT_TYPE_SHIFT, Integer};
use crate::ui_client::{
    UIClientHandler, handle_ui_client_redraw, ui_client_event_grid_line,
    ui_client_get_redraw_handler,
};

const MAX_EXT_LEN: usize = 9;
const EXT_OBJECT_TYPE_MAX: i32 = (ObjectType::ObjectTypeTabpage as i32) - EXT_OBJECT_TYPE_SHIFT;
const K_UNPACK_TYPE_STRING_ARRAY: i32 = -1;

/// Unrecognized ShaDa entry items, kept to write back unchanged. Holders box
/// it because most entries have none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AdditionalData {
    pub nitems: u32,
    pub bytes: Vec<u8>,
}

pub type AdditionalDataBuilder = Option<Box<AdditionalData>>;
pub type StringArray = Vec<NvimString>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageType {
    MessageTypeRequest = 0,
    MessageTypeResponse = 1,
    MessageTypeNotification = 2,
    MessageTypeRedrawEvent = 3,
}

impl MessageType {
    #[inline]
    pub const fn from_raw(v: i32) -> Option<Self> {
        match v {
            0 => Some(Self::MessageTypeRequest),
            1 => Some(Self::MessageTypeResponse),
            2 => Some(Self::MessageTypeNotification),
            3 => Some(Self::MessageTypeRedrawEvent),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct GridLineEvent {
    pub args: [i32; 3],
    pub icell: i32,
    pub ncells: i32,
    pub coloff: i32,
    pub cur_attr: i32,
    pub clear_width: i32,
    pub wrap: bool,
}

pub struct Unpacker {
    pub parser: MpackParser,
    pub reader: MpackTokbuf,
    pub ext_buf: [u8; MAX_EXT_LEN],
    pub state: i32,
    pub msg_type: MessageType,
    pub request_id: u32,
    pub method_name_len: usize,
    pub handler: MsgpackRpcRequestHandler,
    pub error: Object,
    pub result: Object,
    pub unpack_error: Error,
    pub nevents: i32,
    pub ncalls: i32,
    pub ui_handler: UIClientHandler,
    pub grid_line_event: GridLineEvent,
    pub has_grid_line_event: bool,
}

impl Default for Unpacker {
    fn default() -> Self {
        Self::new()
    }
}

use crate::eval::funcs::{MPACK_EOF, MPACK_ERROR, MPACK_NOMEM};
use crate::mpack::conv::{
    mpack_unpack_boolean, mpack_unpack_float_fast, mpack_unpack_sint, mpack_unpack_uint,
};

struct ApiParseCtx<'a> {
    result: &'a mut Object,
    ext_buf: &'a mut [u8; MAX_EXT_LEN],
}

impl MpackParseHandler for ApiParseCtx<'_> {
    #[inline]
    fn enter(&mut self, parser: &mut MpackParser, node_idx: usize) {
        let (node, parent) = parser.node_and_parent_mut(node_idx);
        if let Some(parent) = parent
            && !matches!(
                parent.tok.r#type,
                MpackTokenType::MpackTokenArray | MpackTokenType::MpackTokenMap
            )
        {
            // Strings and extensions contain only chunks, which bypass `enter`.
            std::process::abort();
        }

        match node.tok.r#type {
            MpackTokenType::MpackTokenNil => {
                node.data[0] = MpackData::Object(nil_obj());
            }
            MpackTokenType::MpackTokenBoolean => {
                node.data[0] = MpackData::Object(Object::Boolean(mpack_unpack_boolean(&node.tok)));
            }
            MpackTokenType::MpackTokenSint => {
                node.data[0] = MpackData::Object(Object::Integer(mpack_unpack_sint(&node.tok)));
            }
            MpackTokenType::MpackTokenUint => {
                node.data[0] =
                    MpackData::Object(Object::Integer(mpack_unpack_uint(&node.tok) as Integer));
            }
            MpackTokenType::MpackTokenFloat => {
                node.data[0] = MpackData::Object(Object::Float(mpack_unpack_float_fast(&node.tok)));
            }
            MpackTokenType::MpackTokenBin | MpackTokenType::MpackTokenStr => {
                let len = node.tok.length as usize;
                node.data[0] = if len <= NvimString::INLINE_CAP {
                    MpackData::Object(Object::String(NvimString::zeroed(len)))
                } else {
                    // Assemble longer strings without zero-filling them first.
                    MpackData::OwnedBytes(Vec::new())
                };
            }
            MpackTokenType::MpackTokenExt => {
                node.data[0] = MpackData::Object(nil_obj());
            }
            MpackTokenType::MpackTokenChunk => {
                unreachable!("chunks are passed to `chunk`")
            }
            MpackTokenType::MpackTokenArray => {
                let len = node.tok.length as usize;
                let mut arr = Array::with_capacity(len);
                arr.size = len;
                node.data[0] = MpackData::Object(Object::Array(arr));
            }
            MpackTokenType::MpackTokenMap => {
                let len = node.tok.length as usize;
                let mut dict = Dict::with_capacity(len);
                dict.size = len;
                node.data[0] = MpackData::Object(Object::Dict(dict));
            }
            MpackTokenType::MpackTokenNone => std::process::abort(),
        }
    }

    #[inline]
    fn chunk(&mut self, parser: &mut MpackParser, node_idx: usize, chunk: &[u8]) {
        let (_, parent) = parser.node_and_parent_mut(node_idx);
        let parent = parent.expect("chunks belong to a payload");
        let pos = parent.pos;
        let total = parent.tok.length as usize;
        match &mut parent.data[0] {
            MpackData::OwnedBytes(bytes) => {
                debug_assert_eq!(bytes.len(), pos);
                // Reserve the terminator `exit` adds.
                bytes.reserve_exact(total + 1 - bytes.len());
                bytes.extend_from_slice(chunk);
            }
            MpackData::Object(Object::String(string)) => {
                string.as_bytes_with_nul_mut()[pos..pos + chunk.len()].copy_from_slice(chunk);
            }
            MpackData::Object(res) => {
                debug_assert_eq!(parent.tok.r#type, MpackTokenType::MpackTokenExt);
                let endlen = pos + chunk.len();
                if endlen > MAX_EXT_LEN {
                    *res = nil_obj();
                    return;
                }
                self.ext_buf[pos..endlen].copy_from_slice(chunk);
                if endlen < total {
                    return;
                }
                let mut buf = &self.ext_buf[..total];
                let mut ext_tok = MpackToken::new();
                let status = mpack_rtoken(&mut buf, &mut ext_tok);
                if status != 0 || ext_tok.r#type != MpackTokenType::MpackTokenUint {
                    *res = nil_obj();
                    return;
                }
                let ext_type = parent.tok.data.ext_type();
                if (0..=EXT_OBJECT_TYPE_MAX).contains(&ext_type)
                    && let Some(obj_type) = ObjectType::from_raw(ext_type + EXT_OBJECT_TYPE_SHIFT)
                {
                    let handle = mpack_unpack_uint(&ext_tok) as i64;
                    *res = match obj_type {
                        ObjectType::ObjectTypeBuffer => Object::Buffer(handle),
                        ObjectType::ObjectTypeWindow => Object::Window(handle),
                        ObjectType::ObjectTypeTabpage => Object::Tabpage(handle),
                        _ => unreachable!("validated handle extension type"),
                    };
                } else {
                    *res = nil_obj();
                }
            }
            _ => unreachable!("chunks belong to a string or extension"),
        }
    }

    #[inline]
    fn exit(&mut self, parser: &mut MpackParser, node_idx: usize) {
        let (node, parent) = parser.node_and_parent_mut(node_idx);
        if node.tok.r#type == MpackTokenType::MpackTokenChunk {
            return;
        }
        let obj = match std::mem::take(&mut node.data[0]) {
            MpackData::OwnedBytes(mut bytes) => {
                bytes.push(0);
                Object::String(NvimString::from_vec_with_nul(bytes))
            }
            mut data => data.take_object(),
        };
        if let Some(parent) = parent {
            match parent.tok.r#type {
                MpackTokenType::MpackTokenArray => {
                    let Object::Array(array) = parent.data[0].object_mut() else {
                        unreachable!("array items require an array parent");
                    };
                    array[parent.pos - 1] = obj;
                }
                MpackTokenType::MpackTokenMap => {
                    let Object::Dict(dict) = parent.data[0].object_mut() else {
                        unreachable!("map items require a dictionary parent");
                    };
                    if parent.key_visited != 0 {
                        let kv = &mut dict[parent.pos];
                        match obj {
                            Object::String(key) => kv.key = key,
                            value => {
                                kv.key = NvimString::new();
                                kv.value = value;
                            }
                        }
                    } else {
                        dict[parent.pos - 1].value = obj;
                    }
                }
                _ => std::process::abort(),
            }
        } else {
            *self.result = obj;
        }
    }
}

/// Parses a value without building it.
struct SkipValue;

impl MpackParseHandler for SkipValue {
    fn enter(&mut self, _parser: &mut MpackParser, _node_idx: usize) {}
    fn chunk(&mut self, _parser: &mut MpackParser, _node_idx: usize, _chunk: &[u8]) {}
    fn exit(&mut self, _parser: &mut MpackParser, _node_idx: usize) {}
}

/// Unpack a single MessagePack value into an `Object` (`unpack`).
pub fn unpack(mut bytes: &[u8]) -> Result<Object, Error> {
    let mut unpacker = Unpacker::new();
    mpack_parser_init(&mut unpacker.parser, 0);

    let result = {
        let mut ctx = ApiParseCtx {
            result: &mut unpacker.result,
            ext_buf: &mut unpacker.ext_buf,
        };
        mpack_parse(&mut unpacker.parser, &mut ctx, &mut bytes)
    };

    if result == MPACK_NOMEM {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"object was too deep to unpack",
        ));
    } else if result == MPACK_EOF {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"incomplete msgpack string",
        ));
    } else if result == MPACK_ERROR {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"invalid msgpack string",
        ));
    } else if result == MPACK_OK && !bytes.is_empty() {
        return Err(api_error!(
            ErrorType::ErrorTypeException,
            c"trailing data in msgpack string",
        ));
    }

    Ok(std::mem::take(&mut unpacker.result))
}

/// Initialize an `Unpacker` (`unpacker_init`).
impl Unpacker {
    pub const fn new() -> Self {
        Self {
            parser: MpackParser::new(0),
            reader: MpackTokbuf::new(),
            ext_buf: [0; MAX_EXT_LEN],
            state: 0,
            msg_type: MessageType::MessageTypeRequest,
            request_id: 0,
            method_name_len: 0,
            handler: MsgpackRpcRequestHandler {
                name: c"",
                r#fn: None,
                fast: false,
                ret_alloc: false,
            },
            error: nil_obj(),
            result: nil_obj(),
            unpack_error: Error::new(),
            nevents: 0,
            ncalls: 0,
            ui_handler: UIClientHandler {
                name: c"",
                r#fn: None,
            },
            grid_line_event: GridLineEvent {
                args: [0; 3],
                icell: 0,
                ncells: 0,
                coloff: 0,
                cur_attr: 0,
                clear_width: 0,
                wrap: false,
            },
            has_grid_line_event: false,
        }
    }
}

pub fn unpacker_init(p: &mut Unpacker) {
    mpack_parser_init(&mut p.parser, 0);
    mpack_tokbuf_init(&mut p.reader);
    p.unpack_error = Error::new();
    p.has_grid_line_event = false;
}

/// Parse the header of a msgpack-rpc message (`unpacker_parse_header`).
pub fn unpacker_parse_header(p: &mut Unpacker, read_buf: &mut &[u8]) -> bool {
    let mut tok = MpackToken::new();
    let mut buf: &[u8] = read_buf;

    assert_eq!(p.unpack_error.err_type, ErrorType::ErrorTypeNone);

    let mut result = mpack_read(&mut p.reader, &mut buf, &mut tok);
    if result == 0
        && (tok.r#type != MpackTokenType::MpackTokenArray || tok.length < 3 || tok.length > 4)
    {
        result = MPACK_ERROR;
    }
    if result == 0 {
        let array_length = tok.length as usize;
        result = mpack_read(&mut p.reader, &mut buf, &mut tok);
        if result == 0 && tok.r#type != MpackTokenType::MpackTokenUint {
            result = MPACK_ERROR;
        }
        if result == 0 {
            let msg_type = mpack_unpack_uint(&tok) as u32;
            let bad_type = if array_length == 3 {
                msg_type != 2
            } else {
                msg_type >= 2
            };
            let Some(mt) = (if bad_type {
                None
            } else {
                MessageType::from_raw(msg_type as i32)
            }) else {
                p.unpack_error =
                    api_error!(ErrorType::ErrorTypeValidation, c"failed to decode msgpack",);
                p.state = -1;
                return false;
            };
            p.msg_type = mt;
            p.request_id = 0;

            if p.msg_type != MessageType::MessageTypeNotification {
                result = mpack_read(&mut p.reader, &mut buf, &mut tok);
                if result == 0 && tok.r#type != MpackTokenType::MpackTokenUint {
                    result = MPACK_ERROR;
                }
                if result == 0 {
                    p.request_id = mpack_unpack_uint(&tok) as u32;
                }
            }

            if result == 0 && p.msg_type != MessageType::MessageTypeResponse {
                result = mpack_read(&mut p.reader, &mut buf, &mut tok);
                if result == 0
                    && ((tok.r#type != MpackTokenType::MpackTokenStr
                        && tok.r#type != MpackTokenType::MpackTokenBin)
                        || tok.length > 100)
                {
                    result = MPACK_ERROR;
                }
                if result == 0 {
                    p.method_name_len = tok.length as usize;
                    let name_bytes: Option<&[u8]> = if p.method_name_len > 0 {
                        // A partial name waits for the rest of the header.
                        mpack_read_chunk(&mut p.reader, &mut buf)
                            .filter(|name| name.len() == p.method_name_len)
                    } else {
                        Some(&[])
                    };
                    if let Some(name_bytes) = name_bytes {
                        match msgpack_rpc_get_handler_for(name_bytes) {
                            Ok(h) => p.handler = h,
                            Err(e) => {
                                p.unpack_error = e;
                                p.handler = MsgpackRpcRequestHandler {
                                    name: c"",
                                    r#fn: None,
                                    fast: false,
                                    ret_alloc: false,
                                };
                            }
                        }
                    } else {
                        result = MPACK_EOF;
                    }
                }
            }

            if result == 0 {
                *read_buf = buf;
                return true;
            }
        }
    }

    if result == MPACK_EOF {
        mpack_tokbuf_init(&mut p.reader);
    } else {
        p.unpack_error = api_error!(ErrorType::ErrorTypeValidation, c"failed to decode msgpack",);
        p.state = -1;
    }
    false
}

/// Advance the unpacker state machine (`unpacker_advance`).
pub fn unpacker_advance(p: &mut Unpacker, read_buf: &mut &[u8]) -> bool {
    assert!(p.state >= 0);
    p.has_grid_line_event = false;
    if p.state == 0 {
        if !unpacker_parse_header(p, read_buf) {
            return false;
        }
        if p.msg_type == MessageType::MessageTypeNotification
            && p.handler.r#fn.is_some_and(|f| {
                std::ptr::fn_addr_eq(
                    f,
                    handle_ui_client_redraw as fn(u64, Array) -> Result<Object, Error>,
                )
            })
        {
            p.msg_type = MessageType::MessageTypeRedrawEvent;
            p.state = 10;
        } else {
            p.state = if p.msg_type == MessageType::MessageTypeResponse {
                1
            } else {
                2
            };
        }
    }

    let mut need_parse = true;
    if p.state >= 10 && p.state != 13 {
        if !unpacker_parse_redraw(p, read_buf) {
            if p.state < 0 {
                p.unpack_error = api_error!(
                    ErrorType::ErrorTypeValidation,
                    c"failed to parse redraw event",
                );
            }
            return false;
        }

        if p.state == 16 {
            p.has_grid_line_event = true;
            need_parse = false;
        } else {
            assert_eq!(p.state, 12);
            p.state = 13;
        }
    }

    loop {
        if need_parse {
            let result = {
                let mut ctx = ApiParseCtx {
                    result: &mut p.result,
                    ext_buf: &mut p.ext_buf,
                };
                mpack_parse(&mut p.parser, &mut ctx, read_buf)
            };
            if result == MPACK_EOF {
                return false;
            } else if result != MPACK_OK {
                p.unpack_error =
                    api_error!(ErrorType::ErrorTypeValidation, c"failed to parse msgpack",);
                p.state = -1;
                return false;
            }
        }

        match p.state {
            1 => {
                p.error = std::mem::take(&mut p.result);
                p.state = 2;
                need_parse = true;
            }
            2 => {
                p.state = 0;
                return true;
            }
            13 | 16 => {
                p.ncalls -= 1;
                if p.ncalls > 0 {
                    p.state = if p.state == 16 { 14 } else { 12 };
                } else if p.nevents > 0 {
                    p.state = 11;
                } else {
                    p.state = 0;
                }
                return true;
            }
            _ => std::process::abort(),
        }
    }
}

#[inline]
fn next_type(
    p: &mut Unpacker,
    buf: &mut &[u8],
    tok: &mut MpackToken,
    expected: MpackTokenType,
) -> bool {
    let result = mpack_rtoken(buf, tok);
    if result == MPACK_EOF {
        return false;
    }
    let valid_type = tok.r#type == expected
        || (expected == MpackTokenType::MpackTokenStr
            && tok.r#type == MpackTokenType::MpackTokenBin)
        || (expected == MpackTokenType::MpackTokenSint
            && tok.r#type == MpackTokenType::MpackTokenUint);
    if result != 0 || tok.length > i32::MAX as u32 || !valid_type {
        p.state = -1;
        return false;
    }
    true
}

/// Specialized redraw/grid_line parser (`unpacker_parse_redraw`).
pub fn unpacker_parse_redraw(p: &mut Unpacker, read_buf: &mut &[u8]) -> bool {
    let mut tok = MpackToken::new();
    let mut buf: &[u8] = read_buf;

    if p.state == 10 || p.state == 11 {
        if p.state == 10 {
            if !next_type(p, &mut buf, &mut tok, MpackTokenType::MpackTokenArray) {
                return false;
            }
            p.nevents = tok.length as i32;
        }
        if !next_type(p, &mut buf, &mut tok, MpackTokenType::MpackTokenArray) {
            return false;
        }
        p.ncalls = tok.length as i32;
        let prev_ncalls = p.ncalls;
        p.ncalls -= 1;
        if prev_ncalls == 0 {
            p.state = -1;
            return false;
        }

        if !next_type(p, &mut buf, &mut tok, MpackTokenType::MpackTokenStr) {
            return false;
        }
        let str_len = tok.length as usize;
        if str_len > 100 {
            p.state = -1;
            return false;
        } else if str_len > buf.len() {
            return false;
        }

        p.ui_handler = ui_client_get_redraw_handler(&buf[..str_len]);
        buf = &buf[str_len..];

        p.nevents -= 1;
        *read_buf = buf;
        if p.ui_handler
            .r#fn
            .is_none_or(|f| !std::ptr::fn_addr_eq(f, ui_client_event_grid_line as fn(Array)))
        {
            p.state = 12;
            return true;
        } else {
            p.state = 14;
        }
    }

    if p.state == 14 {
        if !next_type(p, &mut buf, &mut tok, MpackTokenType::MpackTokenArray) {
            return false;
        }
        let eventarrsize = tok.length as i32;
        if eventarrsize != 5 {
            p.state = -1;
            return false;
        }

        for i in 0..3 {
            if !next_type(p, &mut buf, &mut tok, MpackTokenType::MpackTokenUint) {
                return false;
            }
            p.grid_line_event.args[i] = tok.data.value().lo as i32;
        }

        if !next_type(p, &mut buf, &mut tok, MpackTokenType::MpackTokenArray) {
            return false;
        }
        p.grid_line_event.ncells = tok.length as i32;
        p.grid_line_event.icell = 0;
        p.grid_line_event.coloff = 0;
        p.grid_line_event.cur_attr = -1;

        *read_buf = buf;
        p.state = 15;
    }

    if p.state == 15 {
        while p.grid_line_event.icell != p.grid_line_event.ncells {
            assert!(p.grid_line_event.icell < p.grid_line_event.ncells);

            if !next_type(p, &mut buf, &mut tok, MpackTokenType::MpackTokenArray) {
                return false;
            }
            let cellarrsize = tok.length as i32;
            if !(1..=3).contains(&cellarrsize) {
                p.state = -1;
                return false;
            }

            if !next_type(p, &mut buf, &mut tok, MpackTokenType::MpackTokenStr) {
                return false;
            }
            let cellsize = tok.length as usize;
            if cellsize >= crate::api::ui::MAX_SCHAR_SIZE {
                p.state = -1;
                return false;
            } else if cellsize > buf.len() {
                return false;
            }

            let cell_bytes = &buf[..cellsize];
            if cell_bytes.first() == Some(&0xff) || cell_bytes.contains(&0) {
                p.state = -1;
                return false;
            }
            buf = &buf[cellsize..];

            if cellarrsize >= 2 {
                if !next_type(p, &mut buf, &mut tok, MpackTokenType::MpackTokenSint) {
                    return false;
                }
                p.grid_line_event.cur_attr = tok.data.value().lo as i32;
            }

            let mut repeat = 1_i32;
            if cellarrsize >= 3 {
                if !next_type(p, &mut buf, &mut tok, MpackTokenType::MpackTokenUint) {
                    return false;
                }
                repeat = tok.data.value().lo as i32;
            }

            p.grid_line_event.clear_width = 0;
            if p.grid_line_event.icell == p.grid_line_event.ncells - 1
                && cell_bytes == b" "
                && repeat > 1
            {
                p.grid_line_event.clear_width = repeat;
            } else {
                let sc = crate::grid::schar_from_bytes(cell_bytes);
                for _ in 0..repeat {
                    if p.grid_line_event.coloff
                        >= (crate::ui_client::ui_client_grid_line_len() as i32)
                    {
                        p.state = -1;
                        return false;
                    }
                    let off = p.grid_line_event.coloff as usize;
                    crate::ui_client::ui_client_set_grid_line_cell(
                        off,
                        sc,
                        p.grid_line_event.cur_attr,
                    );
                    p.grid_line_event.coloff += 1;
                }
            }

            *read_buf = buf;
            p.grid_line_event.icell += 1;
        }
        p.state = 16;
    }

    if p.state == 16 {
        if !next_type(p, &mut buf, &mut tok, MpackTokenType::MpackTokenBoolean) {
            return false;
        }
        p.grid_line_event.wrap = mpack_unpack_boolean(tok);
        *read_buf = buf;
        return true;
    }

    if p.state == 12 {
        return true;
    }

    std::process::abort()
}

/// Unpack a complete msgpack string/bin token (`unpack_string`).
pub fn unpack_string(buf: &mut &[u8]) -> NvimString {
    let mut slice = *buf;
    let mut tok = MpackToken::new();

    let result = mpack_rtoken(&mut slice, &mut tok);
    if result != 0
        || (tok.r#type != MpackTokenType::MpackTokenStr
            && tok.r#type != MpackTokenType::MpackTokenBin)
    {
        return NvimString::new();
    }
    let len = tok.length as usize;
    if slice.len() < len {
        return NvimString::new();
    }
    let str_bytes = &slice[..len];
    *buf = &slice[len..];
    NvimString::from_bytes(str_bytes)
}

/// Unpack a msgpack array header (`unpack_array`).
pub fn unpack_array(buf: &mut &[u8]) -> isize {
    let mut tok = MpackToken::new();
    let result = mpack_rtoken(buf, &mut tok);
    if result != 0 || tok.r#type != MpackTokenType::MpackTokenArray {
        return -1;
    }
    tok.length as isize
}

/// Unpack a msgpack integer (`unpack_integer`).
pub fn unpack_integer(buf: &mut &[u8]) -> Option<Integer> {
    let mut tok = MpackToken::new();
    if mpack_rtoken(buf, &mut tok) != 0 {
        return None;
    }
    unpack_uint_or_sint(tok)
}

/// Unpack a uint or sint token into `Integer` (`unpack_uint_or_sint`).
pub fn unpack_uint_or_sint(tok: MpackToken) -> Option<Integer> {
    if tok.r#type == MpackTokenType::MpackTokenUint {
        Some(mpack_unpack_uint(&tok) as Integer)
    } else if tok.r#type == MpackTokenType::MpackTokenSint {
        Some(mpack_unpack_sint(&tok) as Integer)
    } else {
        None
    }
}

/// Skip one msgpack value (`unpack_skip`).
pub fn unpack_skip(buf: &mut &[u8]) -> i32 {
    let mut parser = MpackParser::new(0);
    mpack_parser_init(&mut parser, 0);
    mpack_parse(&mut parser, &mut SkipValue, buf)
}

/// Append raw msgpack key-value bytes to `AdditionalDataBuilder` (`push_additional_data`).
pub fn push_additional_data(ad: &mut AdditionalDataBuilder, bytes: &[u8]) {
    let entry = ad.get_or_insert_with(Box::default);
    entry.nitems += 1;
    entry.bytes.extend_from_slice(bytes);
}

#[inline]
pub fn additional_data_take(ad: &mut AdditionalDataBuilder) -> Option<Box<AdditionalData>> {
    ad.take()
}

/// Unpack a msgpack map into a `KeySet` struct (`unpack_keydict`).
pub fn unpack_keydict<T: crate::api::private::validate::KeyDict>(
    retval: &mut T,
    hashy: FieldHashfn<T>,
    ad: &mut AdditionalDataBuilder,
    buf: &mut &[u8],
    error: &mut Option<std::ffi::CString>,
) -> bool {
    let mut tok = MpackToken::new();

    let result = mpack_rtoken(buf, &mut tok);
    if result != 0 || tok.r#type != MpackTokenType::MpackTokenMap {
        *error = Some(c"is not a dict".to_owned());
        return false;
    }

    let map_size = tok.length as usize;
    let hashy_fn = hashy.unwrap();

    let alloc_key_error = |key: NvimString, suffix: &[u8]| -> Option<std::ffi::CString> {
        let key_bytes = key.as_bytes();
        let mut out = Vec::with_capacity(4 + key.size + suffix.len());
        out.extend_from_slice(b"has ");
        out.extend_from_slice(key_bytes);
        out.extend_from_slice(suffix);
        Some(std::ffi::CString::new(out).unwrap_or_default())
    };

    for _ in 0..map_size {
        let item_start = *buf;
        let key = unpack_string(buf);
        if key.data.is_null() {
            *error = Some(c"has key value which is not a string".to_owned());
            return false;
        } else if key.size == 0 {
            *error = Some(c"has empty key".to_owned());
            return false;
        }
        let key_bytes = key.as_bytes();
        let field_opt = hashy_fn(key_bytes);

        let Some(field) = field_opt else {
            let status = unpack_skip(buf);
            if status != 0 {
                return false;
            }
            let skipped_len = item_start.len() - buf.len();
            push_additional_data(ad, &item_start[..skipped_len]);
            continue;
        };

        assert!(field.opt_index >= 0);
        if field.is_field_set(retval) {
            *error = Some(c"duplicate key".to_owned());
            return false;
        }

        field.mark_set(retval);

        if field.key_type == (ObjectType::ObjectTypeBoolean as i32) {
            let cur_byte = buf.first().copied().unwrap_or(0);
            if buf.is_empty() || (cur_byte & 0xfe) != 0xc2 {
                *error = alloc_key_error(key, b" key value which is not a boolean");
                return false;
            }

            *field.field_mut::<Boolean>(retval) = (cur_byte & 0x01) != 0;

            *buf = &buf[1..];
        } else if field.key_type == (ObjectType::ObjectTypeInteger as i32) {
            let Some(int_val) = unpack_integer(buf) else {
                *error = alloc_key_error(key, b" key value which is not an integer");
                return false;
            };
            *field.field_mut::<Integer>(retval) = int_val;
        } else if field.key_type == (ObjectType::ObjectTypeString as i32) {
            let val = unpack_string(buf);
            if val.data.is_null() {
                *error = alloc_key_error(key, b" key value which is not a binary");
                return false;
            }

            *field.field_mut::<NvimString>(retval) = val;
        } else if field.key_type == K_UNPACK_TYPE_STRING_ARRAY {
            let len = unpack_array(buf);
            if len < 0 {
                *error = alloc_key_error(key, b" key with non-array value");
                return false;
            }
            let a = field.field_mut::<StringArray>(retval);
            a.reserve(len as usize);
            for _ in 0..(len as usize) {
                let item = unpack_string(buf);
                if item.data.is_null() {
                    *error = alloc_key_error(key, b" array with non-binary value");
                    return false;
                }
                a.push(item);
            }
        } else {
            std::process::abort();
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn push_additional_data_populates_header_and_payload() {
        let mut ad = AdditionalDataBuilder::default();
        push_additional_data(&mut ad, b"abc");
        push_additional_data(&mut ad, b"de");
        let hdr = ad.as_ref().unwrap();
        assert_eq!(hdr.nitems, 2);
        assert_eq!(hdr.bytes.len(), 5);
    }

    #[test]
    fn unpacker_handles_paused_and_empty_grid_line() {
        let payload1: &[u8] = b"\x93\x02\xa6\x72\x65\x64\x72\x61\x77\x91\x92\xa9\x67\x72\x69\x64\x5f\x6c\x69\x6e\x65\x95\x02\x00\x00\x91\x93\xa1\x20\x00\x4d\xc2";
        let mut unpacker = Unpacker::new();
        unpacker_init(&mut unpacker);
        let mut read_buf = &payload1[..payload1.len() - 1];
        assert!(!unpacker_advance(&mut unpacker, &mut read_buf));
        let consumed = (payload1.len() - 1) - read_buf.len();
        read_buf = &payload1[consumed..];
        assert!(unpacker_advance(&mut unpacker, &mut read_buf));

        let payload2: &[u8] = b"\x93\x02\xa6\x72\x65\x64\x72\x61\x77\x91\x92\xa9\x67\x72\x69\x64\x5f\x6c\x69\x6e\x65\x95\x02\x00\x00\x90\xc2";
        unpacker = Unpacker::new();
        unpacker_init(&mut unpacker);
        let mut read_buf2 = payload2;
        assert!(unpacker_advance(&mut unpacker, &mut read_buf2));
    }

    #[test]
    fn unpacker_waits_for_a_split_method_name() {
        let payload: &[u8] = b"\x94\x00\x07\xa9nvim_eval\x91\xa11";
        for split in 1..payload.len() {
            let mut unpacker = Unpacker::new();
            unpacker_init(&mut unpacker);
            let mut read_buf = &payload[..split];
            assert!(!unpacker_advance(&mut unpacker, &mut read_buf));
            let consumed = split - read_buf.len();
            let mut read_buf = &payload[consumed..];
            assert!(
                unpacker_advance(&mut unpacker, &mut read_buf),
                "split {split}"
            );
            assert!(read_buf.is_empty());
            assert_eq!(unpacker.request_id, 7);
            assert_eq!(unpacker.handler.name, c"nvim_eval");
            let Object::Array(args) = &unpacker.result else {
                panic!("split {split}: arguments are not an array");
            };
            assert!(matches!(&args[0], Object::String(s) if s.as_bytes() == b"1"));
        }
    }
}
