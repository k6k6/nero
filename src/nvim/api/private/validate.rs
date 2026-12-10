#![forbid(unsafe_code)]

//! API argument validation helpers (`src/nvim/api/private/validate.c`).

use std::rc::Rc;

#[derive(Clone, Debug)]
pub struct CloneCell<T>(std::cell::RefCell<T>);

impl<T> CloneCell<T> {
    #[inline]
    pub const fn new(val: T) -> Self {
        Self(std::cell::RefCell::new(val))
    }

    #[inline]
    pub fn set(&self, val: T) {
        drop(self.0.replace(val));
    }

    #[inline]
    pub fn replace(&self, val: T) -> T {
        self.0.replace(val)
    }

    #[inline]
    pub fn swap(&self, other: &Self) {
        self.0.swap(&other.0);
    }

    #[inline]
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        f(&*self.0.borrow())
    }
}

impl<T: Default> Default for CloneCell<T> {
    #[inline]
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T: PartialEq> PartialEq for CloneCell<T> {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        *self.0.borrow() == *other.0.borrow()
    }
}

impl<T: Eq> Eq for CloneCell<T> {}

impl<T: Clone> CloneCell<T> {
    #[inline]
    pub fn get(&self) -> T {
        self.0.borrow().clone()
    }
}

impl<T: Default> CloneCell<T> {
    #[inline]
    pub fn take(&self) -> T {
        self.0.take()
    }
}

const NVIM_STRING_INLINE_CAP: usize = 22;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum NvimStringData {
    #[default]
    Null,
    Static(&'static [u8]),
    Inline([u8; NVIM_STRING_INLINE_CAP + 1]),
    SharedCStr(std::sync::Arc<std::ffi::CStr>),
    Packed(crate::option_vars::PackedText),
    Owned(Rc<Vec<u8>>),
}

impl NvimStringData {
    #[inline]
    pub const fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }
}

#[derive(Clone, Debug, Default)]
pub struct NvimString {
    pub data: NvimStringData,
    pub size: usize,
}

impl From<crate::option_vars::RcCStr> for NvimString {
    fn from(s: crate::option_vars::RcCStr) -> Self {
        use crate::option_vars::RcCStr;
        match s {
            RcCStr::Packed(line, 0) => Self {
                size: line.bytes_with_nul().len() - 1,
                data: NvimStringData::Packed(line),
            },
            RcCStr::Shared(rc, 0) if !rc.is_empty() => Self {
                size: rc.to_bytes().len(),
                data: NvimStringData::SharedCStr(rc),
            },
            other => Self::from_cstr(other.as_cstr()),
        }
    }
}

impl NvimString {
    #[inline]
    pub const fn new() -> Self {
        Self {
            data: NvimStringData::Null,
            size: 0,
        }
    }

    #[inline]
    pub const fn empty_cstr() -> Self {
        Self {
            data: NvimStringData::Static(b"\0"),
            size: 0,
        }
    }

    #[inline]
    pub const fn from_static_cstr(s: &'static std::ffi::CStr) -> Self {
        Self {
            data: NvimStringData::Static(s.to_bytes_with_nul()),
            size: s.to_bytes().len(),
        }
    }

    #[inline]
    pub const fn from_static_bytes_len(bytes: &'static [u8], size: usize) -> Self {
        Self {
            data: NvimStringData::Static(if bytes.is_empty() { b"\0" } else { bytes }),
            size,
        }
    }

    #[inline]
    pub fn from_cstr(s: &std::ffi::CStr) -> Self {
        let bytes = s.to_bytes();
        let size = bytes.len();
        if size == 0 {
            Self::empty_cstr()
        } else if size <= NVIM_STRING_INLINE_CAP {
            let mut buf = [0u8; NVIM_STRING_INLINE_CAP + 1];
            buf[..size].copy_from_slice(bytes);
            Self {
                data: NvimStringData::Inline(buf),
                size,
            }
        } else {
            Self {
                data: NvimStringData::SharedCStr(std::sync::Arc::from(s)),
                size,
            }
        }
    }

    #[inline]
    pub fn from_bytes_with_nul(bytes_with_nul: &[u8]) -> Self {
        let size = bytes_with_nul.len().saturating_sub(1);
        if size == 0 {
            return Self::empty_cstr();
        }
        if size <= NVIM_STRING_INLINE_CAP {
            let mut buf = [0u8; NVIM_STRING_INLINE_CAP + 1];
            buf[..size].copy_from_slice(&bytes_with_nul[..size]);
            return Self {
                data: NvimStringData::Inline(buf),
                size,
            };
        }
        if let Ok(cstr) = std::ffi::CStr::from_bytes_with_nul(&bytes_with_nul[..=size]) {
            Self {
                data: NvimStringData::SharedCStr(std::sync::Arc::from(cstr)),
                size,
            }
        } else {
            Self::from_bytes_len(&bytes_with_nul[..size], size)
        }
    }

    #[inline]
    pub fn from_opt_cstr(s: Option<&std::ffi::CStr>) -> Self {
        match s {
            Some(s) => Self::from_cstr(s),
            None => Self::new(),
        }
    }

    /// Shares the text of `s` without copying it when `s` is a whole shared
    /// string, as buffer lines are.
    #[inline]
    pub fn from_rc_cstr(s: &crate::option_vars::RcCStr) -> Self {
        s.clone().into()
    }

    /// Longest string stored inline rather than in an owned allocation.
    pub const INLINE_CAP: usize = NVIM_STRING_INLINE_CAP;

    #[inline]
    pub fn zeroed(size: usize) -> Self {
        if size <= NVIM_STRING_INLINE_CAP {
            Self {
                data: NvimStringData::Inline([0u8; NVIM_STRING_INLINE_CAP + 1]),
                size,
            }
        } else {
            Self {
                data: NvimStringData::Owned(Rc::new(vec![0u8; size + 1])),
                size,
            }
        }
    }

    #[inline]
    pub fn from_bytes_len(bytes: &[u8], size: usize) -> Self {
        if size == 0 {
            return Self::empty_cstr();
        }
        let copy_len = size.min(bytes.len());
        if size <= NVIM_STRING_INLINE_CAP {
            let mut buf = [0u8; NVIM_STRING_INLINE_CAP + 1];
            buf[..copy_len].copy_from_slice(&bytes[..copy_len]);
            Self {
                data: NvimStringData::Inline(buf),
                size,
            }
        } else if copy_len == size && !bytes[..size].contains(&0) {
            Self {
                data: NvimStringData::SharedCStr(crate::option_vars::rc_cstr_from_clean_bytes(
                    &bytes[..size],
                )),
                size,
            }
        } else {
            let mut v = vec![0u8; size + 1];
            v[..copy_len].copy_from_slice(&bytes[..copy_len]);
            Self {
                data: NvimStringData::Owned(Rc::new(v)),
                size,
            }
        }
    }

    #[inline]
    pub fn from_vec_with_nul(mut v: Vec<u8>) -> Self {
        let size = v.len().saturating_sub(1);
        if size == 0 {
            return Self::empty_cstr();
        }
        if v.last() != Some(&0) {
            v.push(0);
        }
        Self {
            data: NvimStringData::Owned(Rc::new(v)),
            size,
        }
    }

    #[inline]
    pub fn is_nul_terminated(&self) -> bool {
        match &self.data {
            NvimStringData::Packed(line) => line.bytes_with_nul().len() - 1 == self.size,
            NvimStringData::Null => false,
            NvimStringData::Static(s) => s.get(self.size) == Some(&0),
            NvimStringData::Inline(b) => b.get(self.size) == Some(&0),
            NvimStringData::SharedCStr(c) => c.to_bytes().len() == self.size,
            NvimStringData::Owned(v) => v.get(self.size) == Some(&0),
        }
    }

    #[inline]
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self::from_bytes_len(bytes, bytes.len())
    }

    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        match &self.data {
            NvimStringData::Packed(line) => {
                let b = line.bytes_with_nul();
                &b[..self.size.min(b.len() - 1)]
            }
            NvimStringData::Null => b"",
            NvimStringData::Static(s) => &s[..self.size.min(s.len())],
            NvimStringData::Inline(b) => &b[..self.size.min(b.len())],
            NvimStringData::SharedCStr(c) => {
                let b = c.to_bytes();
                &b[..self.size.min(b.len())]
            }
            NvimStringData::Owned(v) => &v[..self.size.min(v.len())],
        }
    }

    #[inline(always)]
    pub fn to_rc_cstr_if_clean(&self) -> Option<crate::option_vars::RcCStr> {
        match &self.data {
            NvimStringData::Packed(line) if line.bytes_with_nul().len() - 1 == self.size => {
                Some(crate::option_vars::RcCStr::Packed(line.clone(), 0))
            }
            NvimStringData::Static(s) if self.size == 0 && *s == b"\0" => {
                Some(crate::option_vars::RcCStr::EMPTY)
            }
            NvimStringData::SharedCStr(rc) if rc.to_bytes().len() == self.size => {
                Some(crate::option_vars::RcCStr::Shared(rc.clone(), 0))
            }
            _ => None,
        }
    }

    #[inline]
    pub fn slice(&self, len: usize) -> &[u8] {
        let b = self.as_bytes();
        &b[..len.min(b.len())]
    }

    #[inline]
    pub fn as_bytes_with_nul_mut(&mut self) -> &mut [u8] {
        if matches!(self.data, NvimStringData::Null) {
            return &mut [];
        }
        if let NvimStringData::Static(s) = self.data {
            if self.size <= NVIM_STRING_INLINE_CAP && s.len() <= NVIM_STRING_INLINE_CAP + 1 {
                let mut buf = [0u8; NVIM_STRING_INLINE_CAP + 1];
                buf[..s.len()].copy_from_slice(s);
                self.data = NvimStringData::Inline(buf);
            } else {
                let mut v = vec![0u8; (self.size + 1).max(s.len())];
                v[..s.len()].copy_from_slice(s);
                self.data = NvimStringData::Owned(Rc::new(v));
            }
        }
        let shared = match &self.data {
            NvimStringData::SharedCStr(c) => Some(c.to_bytes_with_nul()),
            NvimStringData::Packed(line) => Some(line.bytes_with_nul()),
            _ => None,
        };
        if let Some(s) = shared {
            let mut v = vec![0u8; (self.size + 1).max(s.len())];
            v[..s.len()].copy_from_slice(s);
            self.data = NvimStringData::Owned(Rc::new(v));
        }
        if let NvimStringData::Inline(b) = &self.data
            && self.size > NVIM_STRING_INLINE_CAP
        {
            let mut v = vec![0u8; self.size + 1];
            v[..b.len()].copy_from_slice(b);
            self.data = NvimStringData::Owned(Rc::new(v));
        }
        match &mut self.data {
            NvimStringData::Inline(b) => &mut b[..self.size + 1],
            NvimStringData::Owned(rc) => {
                let v = Rc::make_mut(rc);
                if v.len() < self.size + 1 {
                    v.resize(self.size + 1, 0);
                }
                &mut v[..self.size + 1]
            }
            _ => unreachable!(),
        }
    }

    #[inline]
    pub fn cstr_bytes(&self) -> &[u8] {
        if self.data.is_null() {
            b""
        } else if self.size == 0 {
            self.as_cstr().to_bytes()
        } else {
            crate::memory::bytes_until_nul(self.as_bytes())
        }
    }

    #[inline]
    pub fn opt_bytes(&self) -> Option<&[u8]> {
        if self.data.is_null() {
            None
        } else {
            Some(self.cstr_bytes())
        }
    }

    #[inline]
    pub fn first_byte(&self) -> u8 {
        self.cstr_bytes().first().copied().unwrap_or(0)
    }

    #[inline]
    pub fn as_cstr(&self) -> &std::ffi::CStr {
        self.as_opt_cstr().unwrap_or(c"")
    }

    #[inline]
    pub fn as_opt_cstr(&self) -> Option<&std::ffi::CStr> {
        let raw: &[u8] = match &self.data {
            NvimStringData::Packed(line) => {
                let b = line.bytes_with_nul();
                &b[..(self.size + 1).min(b.len())]
            }
            NvimStringData::Null => return None,
            NvimStringData::Static(s) => s,
            NvimStringData::Inline(b) => &b[..(self.size + 1).min(b.len())],
            NvimStringData::SharedCStr(c) => {
                if c.to_bytes().len() == self.size {
                    return Some(c);
                }
                let s = c.to_bytes_with_nul();
                &s[..(self.size + 1).min(s.len())]
            }
            NvimStringData::Owned(v) => &v[..(self.size + 1).min(v.len())],
        };
        Some(crate::memory::bytes_as_cstr(raw))
    }

    #[inline]
    pub fn to_cstring(&self) -> std::ffi::CString {
        self.as_cstr().to_owned()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorType {
    ErrorTypeNone = -1,
    ErrorTypeException = 0,
    ErrorTypeValidation = 1,
}

impl ErrorType {
    #[inline]
    pub const fn from_raw(v: i32) -> Option<Self> {
        match v {
            -1 => Some(Self::ErrorTypeNone),
            0 => Some(Self::ErrorTypeException),
            1 => Some(Self::ErrorTypeValidation),
            _ => None,
        }
    }
}

#[derive(Debug)]
pub struct Error {
    pub err_type: ErrorType,
    pub msg: Option<std::ffi::CString>,
}

impl Error {
    #[inline]
    pub const fn new() -> Self {
        Self {
            err_type: ErrorType::ErrorTypeNone,
            msg: None,
        }
    }

    #[inline]
    pub fn clear(&mut self) {
        *self = Self::new();
    }

    #[inline]
    pub fn msg_cstr(&self) -> Option<&std::ffi::CStr> {
        self.msg.as_deref()
    }
}

impl Default for Error {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObjectType {
    ObjectTypeNil = 0,
    ObjectTypeBoolean = 1,
    ObjectTypeInteger = 2,
    ObjectTypeFloat = 3,
    ObjectTypeString = 4,
    ObjectTypeArray = 5,
    ObjectTypeDict = 6,
    ObjectTypeLuaRef = 7,
    ObjectTypeUnset = 8,
    ObjectTypeBuffer = 9,
    ObjectTypeWindow = 10,
    ObjectTypeTabpage = 11,
}

impl ObjectType {
    #[inline]
    pub const fn from_raw(v: i32) -> Option<Self> {
        match v {
            0 => Some(Self::ObjectTypeNil),
            1 => Some(Self::ObjectTypeBoolean),
            2 => Some(Self::ObjectTypeInteger),
            3 => Some(Self::ObjectTypeFloat),
            4 => Some(Self::ObjectTypeString),
            5 => Some(Self::ObjectTypeArray),
            6 => Some(Self::ObjectTypeDict),
            7 => Some(Self::ObjectTypeLuaRef),
            8 => Some(Self::ObjectTypeUnset),
            9 => Some(Self::ObjectTypeBuffer),
            10 => Some(Self::ObjectTypeWindow),
            11 => Some(Self::ObjectTypeTabpage),
            _ => None,
        }
    }
}

const ARRAY_VEC_POOL_CAP: usize = 1024;
const DICT_VEC_POOL_CAP: usize = 1024;

thread_local! {
    static ARRAY_VEC_POOL: std::cell::RefCell<Vec<Rc<Vec<Object>>>> = const {
        std::cell::RefCell::new(Vec::new())
    };
    static DICT_VEC_POOL: std::cell::RefCell<Vec<Rc<Vec<KeyValuePair>>>> = const {
        std::cell::RefCell::new(Vec::new())
    };
}

#[derive(Clone, Debug, Default)]
pub struct Array {
    pub size: usize,
    pub capacity: usize,
    pub items: Option<Rc<Vec<Object>>>,
}

impl Drop for Array {
    #[inline]
    fn drop(&mut self) {
        if let Some(mut rc) = self.items.take()
            && let Some(v) = Rc::get_mut(&mut rc)
            && v.capacity() <= 256
        {
            v.clear();
            let _ = ARRAY_VEC_POOL.try_with(|pool| {
                if let Ok(mut p) = pool.try_borrow_mut()
                    && p.len() < ARRAY_VEC_POOL_CAP
                {
                    p.push(rc);
                }
            });
        }
    }
}

impl Array {
    #[inline(always)]
    pub const fn new() -> Self {
        Self {
            size: 0,
            capacity: 0,
            items: None,
        }
    }

    #[inline(always)]
    pub fn with_capacity(max_size: usize) -> Self {
        let items = if max_size == 0 {
            None
        } else if max_size <= 256
            && let Some(mut rc) = ARRAY_VEC_POOL
                .try_with(|pool| pool.borrow_mut().pop())
                .ok()
                .flatten()
            && let Some(v) = Rc::get_mut(&mut rc)
        {
            v.resize(max_size, Object::new());
            Some(rc)
        } else {
            Some(Rc::new(vec![Object::new(); max_size]))
        };
        Self {
            size: 0,
            capacity: max_size,
            items,
        }
    }

    #[inline(always)]
    pub fn from_slice(slice: &mut [Object]) -> Self {
        let len = slice.len();
        Self {
            size: len,
            capacity: len,
            items: if len == 0 {
                None
            } else {
                Some(Rc::new(slice.iter_mut().map(std::mem::take).collect()))
            },
        }
    }

    /// Reserve storage for append-only construction without filling a large
    /// result with placeholder objects. Small arrays still use the pool.
    pub fn with_push_capacity(capacity: usize) -> Self {
        if capacity <= 256 {
            return Self::with_capacity(capacity);
        }
        Self {
            size: 0,
            capacity,
            items: Some(Rc::new(Vec::with_capacity(capacity))),
        }
    }

    #[inline(always)]
    pub fn from_buf(buf: &mut [Object]) -> Self {
        Self::with_capacity(buf.len())
    }

    #[inline(always)]
    pub fn as_slice(&self) -> &[Object] {
        match &self.items {
            Some(rc) => &rc[..self.size.min(rc.len())],
            None => &[],
        }
    }

    #[inline(always)]
    pub fn as_mut_slice(&mut self) -> &mut [Object] {
        if self.size == 0 {
            return &mut [];
        }
        let rc = self
            .items
            .get_or_insert_with(|| Rc::new(vec![Object::new(); self.size]));
        let v = Rc::make_mut(rc);
        if v.len() < self.size {
            v.resize(self.size, Object::new());
        }
        &mut v[..self.size]
    }

    #[inline(always)]
    pub fn next_slot_mut(&mut self) -> &mut Object {
        let idx = self.size;
        &mut self[idx]
    }

    #[inline]
    pub fn push(&mut self, value: Object) {
        let idx = self.size;
        self.size += 1;
        if self.capacity < self.size {
            self.capacity = self.size.next_power_of_two().max(8);
        }
        let rc = self
            .items
            .get_or_insert_with(|| Rc::new(Vec::with_capacity(self.capacity)));
        let v = Rc::make_mut(rc);
        if idx < v.len() {
            v[idx] = value;
        } else {
            if v.len() < idx {
                v.resize(idx, Object::new());
            }
            v.push(value);
        }
    }
}

impl std::ops::Index<usize> for Array {
    type Output = Object;

    #[inline(always)]
    fn index(&self, index: usize) -> &Self::Output {
        &self.items.as_ref().unwrap()[index]
    }
}

impl std::ops::IndexMut<usize> for Array {
    #[inline(always)]
    fn index_mut(&mut self, index: usize) -> &mut Self::Output {
        let need_len = (index + 1).max(self.capacity).max(self.size);
        let rc = self
            .items
            .get_or_insert_with(|| Rc::new(vec![Object::new(); need_len]));
        let v = Rc::make_mut(rc);
        if v.len() <= index {
            v.resize(index + 1, Object::new());
        }
        &mut v[index]
    }
}

#[derive(Clone, Debug, Default)]
pub struct Dict {
    pub size: usize,
    pub capacity: usize,
    pub items: Option<Rc<Vec<KeyValuePair>>>,
}

impl Drop for Dict {
    #[inline]
    fn drop(&mut self) {
        if let Some(mut rc) = self.items.take()
            && let Some(v) = Rc::get_mut(&mut rc)
            && v.capacity() <= 64
        {
            v.clear();
            let _ = DICT_VEC_POOL.try_with(|pool| {
                if let Ok(mut p) = pool.try_borrow_mut()
                    && p.len() < DICT_VEC_POOL_CAP
                {
                    p.push(rc);
                }
            });
        }
    }
}

impl Dict {
    #[inline(always)]
    pub const fn new() -> Self {
        Self {
            size: 0,
            capacity: 0,
            items: None,
        }
    }

    #[inline(always)]
    pub fn with_capacity(max_size: usize) -> Self {
        let items = if max_size == 0 {
            None
        } else if max_size <= 64
            && let Some(mut rc) = DICT_VEC_POOL
                .try_with(|pool| pool.borrow_mut().pop())
                .ok()
                .flatten()
            && let Some(v) = Rc::get_mut(&mut rc)
        {
            v.resize(max_size, KeyValuePair::new());
            Some(rc)
        } else {
            Some(Rc::new(vec![KeyValuePair::new(); max_size]))
        };
        Self {
            size: 0,
            capacity: max_size,
            items,
        }
    }

    #[inline(always)]
    pub fn from_slice(slice: &mut [KeyValuePair]) -> Self {
        let len = slice.len();
        Self {
            size: len,
            capacity: len,
            items: if len == 0 {
                None
            } else {
                Some(Rc::new(slice.iter_mut().map(std::mem::take).collect()))
            },
        }
    }

    #[inline(always)]
    pub fn from_buf(buf: &mut [KeyValuePair]) -> Self {
        Self::with_capacity(buf.len())
    }

    #[inline(always)]
    pub fn as_slice(&self) -> &[KeyValuePair] {
        match &self.items {
            Some(rc) => &rc[..self.size.min(rc.len())],
            None => &[],
        }
    }

    #[inline(always)]
    pub fn as_mut_slice(&mut self) -> &mut [KeyValuePair] {
        if self.size == 0 {
            return &mut [];
        }
        let rc = self
            .items
            .get_or_insert_with(|| Rc::new(vec![KeyValuePair::new(); self.size]));
        let v = Rc::make_mut(rc);
        if v.len() < self.size {
            v.resize(self.size, KeyValuePair::new());
        }
        &mut v[..self.size]
    }

    #[inline(always)]
    pub fn next_slot_mut(&mut self) -> &mut KeyValuePair {
        let idx = self.size;
        &mut self[idx]
    }

    #[inline]
    pub fn push(&mut self, value: KeyValuePair) {
        let idx = self.size;
        self.size += 1;
        if self.capacity < self.size {
            self.capacity = self.size.next_power_of_two().max(8);
        }
        let rc = self
            .items
            .get_or_insert_with(|| Rc::new(Vec::with_capacity(self.capacity)));
        let v = Rc::make_mut(rc);
        if idx < v.len() {
            v[idx] = value;
        } else {
            if v.len() < idx {
                v.resize(idx, KeyValuePair::new());
            }
            v.push(value);
        }
    }
}

impl std::ops::Index<usize> for Dict {
    type Output = KeyValuePair;

    #[inline(always)]
    fn index(&self, index: usize) -> &Self::Output {
        &self.items.as_ref().unwrap()[index]
    }
}

impl std::ops::IndexMut<usize> for Dict {
    #[inline(always)]
    fn index_mut(&mut self, index: usize) -> &mut Self::Output {
        let need_len = (index + 1).max(self.capacity).max(self.size);
        let rc = self
            .items
            .get_or_insert_with(|| Rc::new(vec![KeyValuePair::new(); need_len]));
        let v = Rc::make_mut(rc);
        if v.len() <= index {
            v.resize(index + 1, KeyValuePair::new());
        }
        &mut v[index]
    }
}

/// `Clone` does not duplicate Lua registry ownership; use `copy_object` for that.
#[derive(Clone, Debug, Default)]
pub enum Object {
    #[default]
    Nil,
    Boolean(bool),
    Integer(i64),
    Float(f64),
    String(NvimString),
    Array(Array),
    Dict(Dict),
    LuaRef(i32),
    Unset,
    Buffer(i64),
    Window(i64),
    Tabpage(i64),
}

impl Object {
    #[inline]
    pub const fn new() -> Self {
        Self::Nil
    }

    #[inline]
    pub const fn obj_type(&self) -> ObjectType {
        match self {
            Self::Nil => ObjectType::ObjectTypeNil,
            Self::Boolean(_) => ObjectType::ObjectTypeBoolean,
            Self::Integer(_) => ObjectType::ObjectTypeInteger,
            Self::Float(_) => ObjectType::ObjectTypeFloat,
            Self::String(_) => ObjectType::ObjectTypeString,
            Self::Array(_) => ObjectType::ObjectTypeArray,
            Self::Dict(_) => ObjectType::ObjectTypeDict,
            Self::LuaRef(_) => ObjectType::ObjectTypeLuaRef,
            Self::Unset => ObjectType::ObjectTypeUnset,
            Self::Buffer(_) => ObjectType::ObjectTypeBuffer,
            Self::Window(_) => ObjectType::ObjectTypeWindow,
            Self::Tabpage(_) => ObjectType::ObjectTypeTabpage,
        }
    }

    #[inline]
    pub const fn as_boolean(&self) -> Option<bool> {
        match self {
            Self::Boolean(value) => Some(*value),
            _ => None,
        }
    }

    #[inline]
    pub const fn as_integer(&self) -> Option<i64> {
        match self {
            Self::Integer(value) => Some(*value),
            _ => None,
        }
    }

    #[inline]
    pub fn as_string(&self) -> Option<&NvimString> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    #[inline]
    pub fn as_array(&self) -> Option<&Array> {
        match self {
            Self::Array(value) => Some(value),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct KeyValuePair {
    pub key: NvimString,
    pub value: Object,
}

impl KeyValuePair {
    #[inline]
    pub const fn new() -> Self {
        Self {
            key: NvimString::new(),
            value: Object::new(),
        }
    }
}

pub trait KeyDict: 'static {
    fn is_set_mask(&self) -> u64;
    fn mark_set_bit(&mut self, bit: u32);
}

pub enum KeyField<T: 'static> {
    None,
    Object(fn(&T) -> &Object, fn(&mut T) -> &mut Object),
    Integer(fn(&T) -> &i64, fn(&mut T) -> &mut i64),
    Float(fn(&T) -> &f64, fn(&mut T) -> &mut f64),
    Boolean(fn(&T) -> &bool, fn(&mut T) -> &mut bool),
    String(fn(&T) -> &NvimString, fn(&mut T) -> &mut NvimString),
    Array(fn(&T) -> &Array, fn(&mut T) -> &mut Array),
    Dict(fn(&T) -> &Dict, fn(&mut T) -> &mut Dict),
    I32(fn(&T) -> &i32, fn(&mut T) -> &mut i32),
    StringArray(
        fn(&T) -> &Vec<NvimString>,
        fn(&mut T) -> &mut Vec<NvimString>,
    ),
}

impl<T: 'static> Clone for KeyField<T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for KeyField<T> {}

pub trait KeyFieldType<T: 'static>: Clone {
    fn get_ref<'a>(field: &KeyField<T>, target: &'a T) -> &'a Self;
    fn get_mut<'a>(field: &KeyField<T>, target: &'a mut T) -> &'a mut Self;
}

macro_rules! impl_key_field_type {
    ($ty:ty, $variant:ident) => {
        impl<T: 'static> KeyFieldType<T> for $ty {
            #[inline]
            fn get_ref<'a>(field: &KeyField<T>, target: &'a T) -> &'a Self {
                match *field {
                    KeyField::$variant(get, _) => get(target),
                    _ => unreachable!(),
                }
            }

            #[inline]
            fn get_mut<'a>(field: &KeyField<T>, target: &'a mut T) -> &'a mut Self {
                match *field {
                    KeyField::$variant(_, get_mut) => get_mut(target),
                    _ => unreachable!(),
                }
            }
        }
    };
}

impl_key_field_type!(Object, Object);
impl_key_field_type!(i64, Integer);
impl_key_field_type!(f64, Float);
impl_key_field_type!(bool, Boolean);
impl_key_field_type!(NvimString, String);
impl_key_field_type!(Array, Array);
impl_key_field_type!(Dict, Dict);
impl_key_field_type!(i32, I32);
impl_key_field_type!(Vec<NvimString>, StringArray);

pub struct KeySetLink<T: 'static> {
    pub str: Option<&'static std::ffi::CStr>,
    pub field: KeyField<T>,
    pub key_type: i32,
    pub opt_index: i32,
    pub is_hlgroup: bool,
}

impl<T: 'static> Clone for KeySetLink<T> {
    #[inline]
    fn clone(&self) -> Self {
        *self
    }
}

impl<T: 'static> Copy for KeySetLink<T> {}

impl<T: KeyDict> KeySetLink<T> {
    #[inline]
    pub fn mark_set(&self, retval: &mut T) {
        if self.opt_index >= 0 {
            retval.mark_set_bit(self.opt_index as u32);
        }
    }

    #[inline]
    pub fn is_field_set(&self, value: &T) -> bool {
        if self.opt_index >= 0 {
            (value.is_set_mask() & (1u64 << (self.opt_index as u32))) != 0
        } else {
            true
        }
    }

    #[inline]
    pub fn field_mut<'a, F: KeyFieldType<T>>(&self, retval: &'a mut T) -> &'a mut F {
        F::get_mut(&self.field, retval)
    }

    #[inline]
    pub fn field_ref<'a, F: KeyFieldType<T>>(&self, value: &'a T) -> &'a F {
        F::get_ref(&self.field, value)
    }

    #[inline]
    pub fn field_copy<F: KeyFieldType<T>>(&self, value: &T) -> F {
        F::get_ref(&self.field, value).clone()
    }
}

pub const fn object_typename(t: ObjectType) -> &'static str {
    match t {
        ObjectType::ObjectTypeUnset => "unset",
        ObjectType::ObjectTypeNil => "nil",
        ObjectType::ObjectTypeBoolean => "Boolean",
        ObjectType::ObjectTypeInteger => "Integer",
        ObjectType::ObjectTypeFloat => "Float",
        ObjectType::ObjectTypeString => "String",
        ObjectType::ObjectTypeArray => "Array",
        ObjectType::ObjectTypeDict => "Dict",
        ObjectType::ObjectTypeLuaRef => "Function",
        ObjectType::ObjectTypeBuffer => "Buffer",
        ObjectType::ObjectTypeWindow => "Window",
        ObjectType::ObjectTypeTabpage => "Tabpage",
    }
}

pub fn error_str(err_type: ErrorType, msg: &str) -> Error {
    error_bytes(err_type, msg.as_bytes())
}

/// Create an error whose message is `msg` up to its first NUL, limited to
/// 1 MB like upstream `api_set_error`.
pub fn error_bytes(err_type: ErrorType, msg: &[u8]) -> Error {
    let len = msg.len().min((1024 * 1024) - 1);
    Error {
        err_type,
        msg: Some(crate::memory::bytes_to_cstring(&msg[..len])),
    }
}

#[inline]
/// Create `"Invalid …"` validation message (`api_err_invalid`).
pub fn api_err_invalid(
    name: &std::ffi::CStr,
    val_s: Option<&std::ffi::CStr>,
    val_n: i64,
    quote_val: bool,
) -> Error {
    let name_str = name.to_string_lossy();
    let has_space = name_str.as_bytes().contains(&b' ');

    let msg = match val_s {
        Some(vs) if vs.to_bytes().is_empty() => {
            if has_space {
                format!("Invalid {name_str}")
            } else {
                format!("Invalid '{name_str}'")
            }
        }
        None => {
            if has_space {
                format!("Invalid {name_str}: {val_n}")
            } else {
                format!("Invalid '{name_str}': {val_n}")
            }
        }
        Some(vs) => {
            let val_str = vs.to_string_lossy();
            match (has_space, quote_val) {
                (true, true) => format!("Invalid {name_str}: '{val_str}'"),
                (true, false) => format!("Invalid {name_str}: {val_str}"),
                (false, true) => format!("Invalid '{name_str}': '{val_str}'"),
                (false, false) => format!("Invalid '{name_str}': {val_str}"),
            }
        }
    };

    error_str(ErrorType::ErrorTypeValidation, &msg)
}

/// Create `"Invalid …: expected …"` validation message (`api_err_exp`).
pub fn api_err_exp(
    name: &std::ffi::CStr,
    expected: &std::ffi::CStr,
    actual: Option<&std::ffi::CStr>,
) -> Error {
    let name_str = name.to_string_lossy();
    let exp_str = expected.to_string_lossy();
    let has_space = name_str.as_bytes().contains(&b' ');

    let msg = match actual {
        None => {
            if has_space {
                format!("Invalid {name_str}: expected {exp_str}")
            } else {
                format!("Invalid '{name_str}': expected {exp_str}")
            }
        }
        Some(actual) => {
            let act_str = actual.to_string_lossy();
            if has_space {
                format!("Invalid {name_str}: expected {exp_str}, got {act_str}")
            } else {
                format!("Invalid '{name_str}': expected {exp_str}, got {act_str}")
            }
        }
    };

    error_str(ErrorType::ErrorTypeValidation, &msg)
}

/// Create `"Required: …"` validation message (`api_err_required`).
pub fn api_err_required(name: &std::ffi::CStr) -> Error {
    let name_str = name.to_string_lossy();
    let has_space = name_str.as_bytes().contains(&b' ');
    let msg = if has_space {
        format!("Required: {name_str}")
    } else {
        format!("Required: '{name_str}'")
    };
    error_str(ErrorType::ErrorTypeValidation, &msg)
}

/// Create `"Conflict: … not allowed with …"` validation message (`api_err_conflict`).
pub fn api_err_conflict(name: &std::ffi::CStr, name2: &std::ffi::CStr) -> Error {
    let name_str = name.to_string_lossy();
    let name2_str = name2.to_string_lossy();
    let has_space2 = name2_str.as_bytes().contains(&b' ');
    let msg = if has_space2 {
        format!("Conflict: '{name_str}' not allowed with {name2_str}")
    } else {
        format!("Conflict: '{name_str}' not allowed with '{name2_str}'")
    };
    error_str(ErrorType::ErrorTypeValidation, &msg)
}

/// Validate that `arr` contains only `String` items (and optionally no embedded newlines)
/// (`check_string_array`).
pub fn check_string_array(
    arr: impl std::borrow::Borrow<Array>,
    name: &std::ffi::CStr,
    disallow_nl: bool,
) -> Result<(), Error> {
    let arr = arr.borrow().as_slice();
    for item in arr {
        let Object::String(value) = item else {
            let name_str = name.to_string_lossy();
            let msg = format!(
                "Invalid '{name_str}' item: expected String, got {}",
                object_typename(item.obj_type())
            );
            return Err(error_str(ErrorType::ErrorTypeValidation, &msg));
        };
        if disallow_nl && value.as_bytes().contains(&b'\n') {
            let name_str = name.to_string_lossy();
            let msg = format!("'{name_str}' item contains newlines");
            return Err(error_str(ErrorType::ErrorTypeValidation, &msg));
        }
    }
    Ok(())
}

#[inline]
pub fn api_err_range(name: &std::ffi::CStr) -> Error {
    api_err_invalid(name, Some(c"out of range"), 0, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_validation_error_messages() {
        let err = api_err_invalid(c"col", None, -1, false);
        assert_eq!(err.err_type, ErrorType::ErrorTypeValidation);
        assert_eq!(
            err.msg.as_ref().unwrap().to_str().unwrap(),
            "Invalid 'col': -1"
        );

        let err = api_err_exp(c"buffer id", c"Integer", Some(c"String"));
        assert_eq!(
            err.msg.as_ref().unwrap().to_str().unwrap(),
            "Invalid buffer id: expected Integer, got String"
        );

        let err = api_err_required(c"width");
        assert_eq!(
            err.msg.as_ref().unwrap().to_str().unwrap(),
            "Required: 'width'"
        );

        let err = api_err_conflict(c"row", c"win");
        assert_eq!(
            err.msg.as_ref().unwrap().to_str().unwrap(),
            "Conflict: 'row' not allowed with 'win'"
        );
    }

    #[test]
    fn nvim_string_from_rc_cstr_shares_whole_lines() {
        let line = crate::option_vars::RcCStr::from_bytes(b"short");
        let s = NvimString::from_rc_cstr(&line);
        let (crate::option_vars::RcCStr::Shared(line_rc, 0), NvimStringData::SharedCStr(rc)) =
            (&line, &s.data)
        else {
            panic!("a whole shared line must be shared");
        };
        assert!(std::sync::Arc::ptr_eq(line_rc, rc));
        assert_eq!(s.as_bytes(), b"short");
        let Some(crate::option_vars::RcCStr::Shared(back_rc, 0)) = s.to_rc_cstr_if_clean() else {
            panic!("shared text must convert back without a copy");
        };
        assert!(std::sync::Arc::ptr_eq(line_rc, &back_rc));

        let tail = NvimString::from_rc_cstr(&line.slice(2));
        assert_eq!(tail.as_bytes(), b"ort");

        let empty = NvimString::from_rc_cstr(&crate::option_vars::RcCStr::EMPTY);
        assert_eq!(empty.as_bytes(), b"");
        assert!(empty.is_nul_terminated());
    }

    #[test]
    fn nvim_string_inline_and_heap_boundaries() {
        let s22 = NvimString::from_bytes(b"1234567890123456789012");
        assert!(matches!(s22.data, NvimStringData::Inline(_)));
        assert_eq!(s22.as_bytes(), b"1234567890123456789012");
        assert_eq!(s22.as_cstr().to_bytes(), b"1234567890123456789012");

        let s23 = NvimString::from_bytes(b"12345678901234567890123");
        assert!(matches!(s23.data, NvimStringData::SharedCStr(_)));
        assert_eq!(s23.as_bytes(), b"12345678901234567890123");
        assert_eq!(
            s23.to_rc_cstr_if_clean().unwrap().to_bytes(),
            b"12345678901234567890123"
        );

        let s_with_interior_nul = NvimString::from_bytes_with_nul(b"1234567890\x001234567890123\0");
        assert!(matches!(s_with_interior_nul.data, NvimStringData::Owned(_)));
        assert!(s_with_interior_nul.to_rc_cstr_if_clean().is_none());
        assert_eq!(
            s_with_interior_nul.as_bytes(),
            b"1234567890\x001234567890123"
        );
        assert_eq!(s_with_interior_nul.cstr_bytes(), b"1234567890");

        let mut s_mut = NvimString::from_bytes_with_nul(b"12345678901234567890123\0");
        assert!(s_mut.to_rc_cstr_if_clean().is_some());
        s_mut.as_bytes_with_nul_mut()[5] = 0;
        assert!(s_mut.to_rc_cstr_if_clean().is_none());
        assert_eq!(s_mut.as_bytes(), b"12345\x0078901234567890123");

        let mut z = NvimString::zeroed(5);
        assert!(matches!(z.data, NvimStringData::Inline(_)));
        z.as_bytes_with_nul_mut()[..5].copy_from_slice(b"ab\0cd");
        assert_eq!(z.as_bytes(), b"ab\0cd");
        assert_eq!(z.cstr_bytes(), b"ab");
    }
}
