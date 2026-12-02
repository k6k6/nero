//! MessagePack object tree parser and unparser (`src/mpack/object.c`).
#![forbid(unsafe_code)]

use crate::mpack::mpack_core::{
    MPACK_EOF, MPACK_ERROR, MPACK_OK, MpackSintmax, MpackTokbuf, MpackToken, MpackTokenChunk,
    MpackTokenMap, MpackUint32, mpack_read, mpack_read_chunk, mpack_tokbuf_init, mpack_write,
};

pub const MPACK_MAX_OBJECT_DEPTH: usize = 32;
pub const MPACK_EXCEPTION: i32 = -1;
pub const MPACK_NOMEM: i32 = MPACK_ERROR + 1;

#[derive(Clone, Default)]
pub enum MpackData {
    #[default]
    Null,
    Int(MpackSintmax),
    RootTypval,
    ListItem(crate::eval::typval::ListitemId),
    MapSlot(usize, usize),
    List(crate::eval::typval::ListId),
    MapPairs(Vec<[crate::eval::typval::TypVal; 2]>),
    OwnedBytes(Vec<u8>),
    Object(crate::api::private::validate::Object),
}

impl MpackData {
    pub const fn new() -> Self {
        Self::Null
    }

    #[inline]
    pub const fn i(&self) -> MpackSintmax {
        match *self {
            Self::Int(i) => i,
            _ => 0,
        }
    }

    #[inline]
    pub fn list(&self) -> &crate::eval::typval::TvList {
        match self {
            Self::List(p) => p,
            _ => unreachable!(),
        }
    }

    #[inline]
    pub fn map_pairs_mut(&mut self) -> &mut [[crate::eval::typval::TypVal; 2]] {
        match self {
            Self::MapPairs(v) => v.as_mut_slice(),
            _ => &mut [],
        }
    }

    #[inline]
    pub fn take_map_pairs(&mut self) -> Vec<[crate::eval::typval::TypVal; 2]> {
        match std::mem::take(self) {
            Self::MapPairs(v) => v,
            _ => Vec::new(),
        }
    }

    #[inline]
    pub fn owned_bytes_mut(&mut self) -> &mut Vec<u8> {
        match self {
            Self::OwnedBytes(v) => v,
            _ => unreachable!("node does not own bytes"),
        }
    }

    #[inline]
    pub fn take_owned_bytes(&mut self) -> Vec<u8> {
        match std::mem::take(self) {
            Self::OwnedBytes(v) => v,
            _ => Vec::new(),
        }
    }

    #[inline]
    pub fn object_mut(&mut self) -> &mut crate::api::private::validate::Object {
        match self {
            Self::Object(obj) => obj,
            _ => unreachable!(),
        }
    }

    #[inline]
    pub fn take_object(&mut self) -> crate::api::private::validate::Object {
        match std::mem::take(self) {
            Self::Object(obj) => obj,
            _ => crate::api::private::validate::Object::new(),
        }
    }
}

#[repr(C)]
#[derive(Clone)]
pub struct MpackNode {
    pub tok: MpackToken,
    pub pos: usize,
    pub key_visited: i32,
    pub data: [MpackData; 2],
}

impl MpackNode {
    pub const fn new() -> Self {
        Self {
            tok: MpackToken::new(),
            pos: 0,
            key_visited: 0,
            data: [MpackData::new(), MpackData::new()],
        }
    }
}

impl Default for MpackNode {
    fn default() -> Self {
        Self::new()
    }
}

#[repr(C)]
#[derive(Clone)]
pub struct MpackParser {
    pub data: MpackData,
    pub size: MpackUint32,
    pub capacity: MpackUint32,
    pub status: i32,
    pub exiting: i32,
    pub tokbuf: MpackTokbuf,
    pub items: Vec<MpackNode>,
}

impl MpackParser {
    pub const fn new(capacity: MpackUint32) -> Self {
        Self {
            data: MpackData::new(),
            size: 0,
            capacity: if capacity != 0 {
                capacity
            } else {
                MPACK_MAX_OBJECT_DEPTH as MpackUint32
            },
            status: 0,
            exiting: 0,
            tokbuf: MpackTokbuf::new(),
            items: Vec::new(),
        }
    }

    #[inline]
    pub fn node_and_parent_mut(
        &mut self,
        node_idx: usize,
    ) -> (&mut MpackNode, Option<&mut MpackNode>) {
        let (before, after) = self.items.split_at_mut(node_idx);
        let node = &mut after[0];
        let parent = before.last_mut().filter(|p| p.pos != usize::MAX);
        (node, parent)
    }
}

/// Builds a value from the nodes `mpack_parse` visits.
///
/// `mpack_parse` calls these methods for every node. Implementations mark
/// them `#[inline]` so they are compiled with the walker and can be inlined
/// into its loop.
pub trait MpackParseHandler {
    /// Visits a node that is not a chunk once its token is read.
    fn enter(&mut self, parser: &mut MpackParser, node_idx: usize);
    /// Receives a chunk node's payload bytes, borrowed from the parser's input.
    fn chunk(&mut self, parser: &mut MpackParser, node_idx: usize, chunk: &[u8]);
    /// Visits a node once it and its children are complete.
    fn exit(&mut self, parser: &mut MpackParser, node_idx: usize);
}

/// Supplies the tokens `mpack_unparse` writes.
///
/// Implementations mark their methods `#[inline]`, as for
/// [`MpackParseHandler`].
pub trait MpackUnparseHandler {
    /// Sets the token of a node before it is written.
    fn enter(&mut self, parser: &mut MpackParser, node_idx: usize);
    /// Visits a node once it and its children are written.
    fn exit(&mut self, parser: &mut MpackParser, node_idx: usize);
}

pub fn mpack_parser_init(parser: &mut MpackParser, capacity: MpackUint32) {
    mpack_tokbuf_init(&mut parser.tokbuf);
    parser.data = MpackData::Null;
    parser.capacity = if capacity != 0 {
        capacity
    } else {
        MPACK_MAX_OBJECT_DEPTH as MpackUint32
    };
    parser.size = 0;
    parser.exiting = 0;
    parser.items.clear();
    parser
        .items
        .resize((parser.capacity as usize) + 1, MpackNode::new());
    parser.items[0].pos = usize::MAX;
    parser.status = 0;
}

pub fn mpack_parser_grow(p: &mut MpackParser) {
    let new_capacity = p.capacity * 2;
    p.items
        .resize((new_capacity as usize) + 1, MpackNode::new());
    p.capacity = new_capacity;
}

/// Enters `tok`, or exits finished nodes if the previous call entered one.
///
/// `chunk` holds the payload when `tok` is a chunk read from the input; it
/// goes to `handler.chunk` instead of `handler.enter`.
#[inline]
pub fn mpack_parse_tok<H: MpackParseHandler + ?Sized>(
    parser: &mut MpackParser,
    handler: &mut H,
    tok: MpackToken,
    chunk: Option<&[u8]>,
) -> i32 {
    if parser.status == MPACK_EXCEPTION {
        return MPACK_EXCEPTION;
    }

    if parser.exiting == 0 {
        if mpack_parser_full(parser) {
            return MPACK_NOMEM;
        }
        let n_idx = mpack_parser_push(parser);
        parser.items[n_idx].tok = tok;
        match chunk {
            Some(bytes) => handler.chunk(parser, n_idx, bytes),
            None => handler.enter(parser, n_idx),
        }
        if parser.status == MPACK_EXCEPTION {
            return MPACK_EXCEPTION;
        }
        parser.exiting = 1;
        return MPACK_EOF;
    }

    parser.exiting = 0;
    while let Some(n_idx) = mpack_parser_pop(parser) {
        handler.exit(parser, n_idx);
        if parser.status == MPACK_EXCEPTION {
            return MPACK_EXCEPTION;
        }
        if parser.size == 0 {
            return MPACK_OK;
        }
    }

    MPACK_EOF
}

#[inline]
pub fn mpack_unparse_tok<H: MpackUnparseHandler + ?Sized>(
    parser: &mut MpackParser,
    handler: &mut H,
    tok: &mut MpackToken,
) -> i32 {
    if parser.status == MPACK_EXCEPTION {
        return MPACK_EXCEPTION;
    }

    if parser.exiting == 0 {
        if mpack_parser_full(parser) {
            return MPACK_NOMEM;
        }
        let n_idx = mpack_parser_push(parser);
        handler.enter(parser, n_idx);
        *tok = parser.items[n_idx].tok.clone();
        if parser.status == MPACK_EXCEPTION {
            return MPACK_EXCEPTION;
        }
        parser.exiting = 1;
        return MPACK_EOF;
    }

    parser.exiting = 0;
    while let Some(n_idx) = mpack_parser_pop(parser) {
        handler.exit(parser, n_idx);
        if parser.status == MPACK_EXCEPTION {
            return MPACK_EXCEPTION;
        }
        if parser.size == 0 {
            return MPACK_OK;
        }
    }

    MPACK_EOF
}

/// Parses tokens from `buf`, passing each node to `handler`.
///
/// Inlined so each caller's codegen unit compiles the walker together with
/// the handler's methods.
#[inline]
pub fn mpack_parse<H: MpackParseHandler + ?Sized>(
    parser: &mut MpackParser,
    handler: &mut H,
    buf: &mut &[u8],
) -> i32 {
    let mut status = MPACK_EOF;
    if parser.status == MPACK_EXCEPTION {
        return MPACK_EXCEPTION;
    }

    while !buf.is_empty() && status != 0 {
        let mut tok = MpackToken::new();
        let buf_save = *buf;
        let tokbuf_save = mpack_parser_full(parser).then(|| parser.tokbuf.clone());

        let mut chunk = mpack_read_chunk(&mut parser.tokbuf, buf);
        if let Some(bytes) = chunk {
            tok.r#type = MpackTokenChunk;
            tok.length = bytes.len() as MpackUint32;
        } else {
            status = mpack_read(&mut parser.tokbuf, buf, &mut tok);
            if status == MPACK_EOF {
                continue;
            } else if status == MPACK_ERROR {
                *buf = buf_save;
                break;
            }
        }

        loop {
            status = mpack_parse_tok(parser, handler, std::mem::take(&mut tok), chunk.take());
            if parser.status == MPACK_EXCEPTION {
                return MPACK_EXCEPTION;
            }
            if parser.exiting == 0 {
                break;
            }
        }

        if status == MPACK_NOMEM {
            *buf = buf_save;
            if let Some(tokbuf) = tokbuf_save {
                parser.tokbuf = tokbuf;
            }
            break;
        }
    }

    status
}

/// Writes tokens to `buf` from the nodes `handler` supplies.
///
/// Inlined for the same reason as `mpack_parse`.
#[inline]
pub fn mpack_unparse<H: MpackUnparseHandler + ?Sized>(
    parser: &mut MpackParser,
    handler: &mut H,
    buf: &mut &mut [u8],
) -> i32 {
    let mut status = MPACK_EOF;
    if parser.status == MPACK_EXCEPTION {
        return MPACK_EXCEPTION;
    }

    while !buf.is_empty() && status != 0 {
        let mut tok = MpackToken::new();

        if parser.tokbuf.plen == 0 {
            parser.status = mpack_unparse_tok(parser, handler, &mut tok);
        }

        if parser.status == MPACK_EXCEPTION {
            return MPACK_EXCEPTION;
        }

        status = parser.status;
        if status == MPACK_NOMEM {
            break;
        }

        if parser.exiting != 0 {
            let write_status = mpack_write(&mut parser.tokbuf, buf, tok);
            if write_status != 0 {
                status = write_status;
            }
        }
    }

    status
}

#[inline]
const fn mpack_parser_full(parser: &MpackParser) -> bool {
    parser.size == parser.capacity
}

#[inline]
fn mpack_parser_push(parser: &mut MpackParser) -> usize {
    debug_assert!(parser.size < parser.capacity);
    let top_idx = (parser.size as usize) + 1;
    let top = &mut parser.items[top_idx];
    top.data[0] = MpackData::Null;
    top.data[1] = MpackData::Null;
    top.pos = 0;
    top.key_visited = 0;
    parser.size += 1;
    top_idx
}

#[inline]
fn mpack_parser_pop(parser: &mut MpackParser) -> Option<usize> {
    debug_assert!(parser.size != 0);
    let top_idx = parser.size as usize;
    let (top, parent) = parser.node_and_parent_mut(top_idx);

    if top.tok.r#type > MpackTokenChunk && top.pos < (top.tok.length as usize) {
        return None;
    }

    if let Some(parent) = parent {
        if top.tok.r#type == MpackTokenChunk {
            parent.pos += top.tok.length as usize;
        } else if parent.tok.r#type == MpackTokenMap {
            if parent.key_visited != 0 {
                parent.pos += 1;
            }
            parent.key_visited = i32::from(parent.key_visited == 0);
        } else {
            parent.pos += 1;
        }
    }

    parser.size -= 1;
    Some(top_idx)
}
