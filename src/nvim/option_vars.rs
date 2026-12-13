//! Global variables for settable options (`src/nvim/option_vars.h`).
#![forbid(unsafe_code)]

use crate::eval::typval::Callback;
use crate::option::OptInt;
use crate::optionstr::{OptIndex, OptSchemaItem, OptSchemaKind};
use crate::regexp::Regprog;
use crate::syntax::{IdlCache, Keyentry, SynCluster, SynTime, Synpat, Synstate};
use crate::window::K_WIN_OPT_COUNT;

#[inline]
pub(crate) fn rc_cstr_from_clean_bytes<T>(clean: &[u8]) -> T
where
    T: for<'a> From<&'a std::ffi::CStr> + From<std::ffi::CString>,
{
    if clean.len() < 128 {
        let mut stack = [0u8; 128];
        stack[..clean.len()].copy_from_slice(clean);
        let cstr = std::ffi::CStr::from_bytes_with_nul(&stack[..=clean.len()])
            .expect("stack buffer is NUL-terminated without interior NULs");
        T::from(cstr)
    } else if clean.len() < 512 {
        let mut stack = [0u8; 512];
        stack[..clean.len()].copy_from_slice(clean);
        let cstr = std::ffi::CStr::from_bytes_with_nul(&stack[..=clean.len()])
            .expect("stack buffer is NUL-terminated without interior NULs");
        T::from(cstr)
    } else {
        T::from(crate::memory::bytes_to_cstring(clean))
    }
}

/// A NUL-terminated line in an immutable snapshot of a packed text page.
#[derive(Clone)]
pub struct PackedText {
    page: std::sync::Arc<[u8]>,
    start: u32,
    end: u32,
}

impl PackedText {
    #[inline]
    pub(crate) fn new(page: std::sync::Arc<[u8]>, start: u32, end: u32) -> Self {
        Self { page, start, end }
    }

    #[inline(always)]
    pub(crate) fn bytes_with_nul(&self) -> &[u8] {
        &self.page[self.start as usize..self.end as usize]
    }

    // The accessors below stay out of line: `RcCStr` and `RcSlice` inline
    // every arm of their accessors at each of thousands of call sites.

    /// The text from byte `offset`, without its NUL.
    #[inline(never)]
    fn text_from(&self, offset: usize) -> &[u8] {
        let b = self.bytes_with_nul();
        &b[offset.min(b.len() - 1)..b.len() - 1]
    }

    /// The text from byte `offset`, with its NUL.
    #[inline(never)]
    fn text_with_nul_from(&self, offset: usize) -> &[u8] {
        let b = self.bytes_with_nul();
        &b[offset.min(b.len() - 1)..]
    }

    #[inline(never)]
    fn cstr_from(&self, offset: usize) -> &std::ffi::CStr {
        std::ffi::CStr::from_bytes_with_nul(self.text_with_nul_from(offset))
            .expect("packed line is NUL terminated")
    }

    #[inline(never)]
    fn slice_from(&self, start: u32, offset: usize) -> RcCStr {
        let start = start
            .saturating_add(u32::try_from(offset).unwrap_or(u32::MAX))
            .min(self.end - self.start - 1);
        RcCStr::Packed(self.clone(), start)
    }

    fn same_line(&self, other: &Self) -> bool {
        self.start == other.start
            && self.end == other.end
            && std::sync::Arc::ptr_eq(&self.page, &other.page)
    }
}

impl PartialEq for PackedText {
    fn eq(&self, other: &Self) -> bool {
        self.same_line(other) || self.bytes_with_nul() == other.bytes_with_nul()
    }
}
impl Eq for PackedText {}

impl std::fmt::Debug for PackedText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.bytes_with_nul().fmt(f)
    }
}

#[derive(Clone)]
pub enum RcCStr {
    Static(&'static std::ffi::CStr),
    Shared(std::sync::Arc<std::ffi::CStr>, usize),
    SharedBuf(std::sync::Arc<[u8]>, u32, u32),
    Packed(PackedText, u32),
}

impl RcCStr {
    pub const EMPTY: Self = Self::Static(c"");

    #[inline(always)]
    pub const fn from_static(s: &'static std::ffi::CStr) -> Self {
        Self::Static(s)
    }

    #[inline(always)]
    pub fn from_cstr(s: &std::ffi::CStr) -> Self {
        if s.is_empty() {
            Self::EMPTY
        } else {
            Self::Shared(std::sync::Arc::from(s), 0)
        }
    }

    #[inline(always)]
    pub fn from_bytes(bytes: &[u8]) -> Self {
        let clean = crate::memory::bytes_until_nul(bytes);
        if clean.is_empty() {
            return Self::EMPTY;
        }
        Self::Shared(rc_cstr_from_clean_bytes(clean), 0)
    }

    #[inline(always)]
    pub fn from_cstring(s: std::ffi::CString) -> Self {
        if s.is_empty() {
            Self::EMPTY
        } else {
            Self::Shared(std::sync::Arc::from(s), 0)
        }
    }

    pub(crate) fn from_shared_buf(buf: std::sync::Arc<[u8]>, start: usize, len: usize) -> Self {
        if len == 0 {
            return Self::EMPTY;
        }
        debug_assert!(start + len < buf.len());
        debug_assert_eq!(buf[start + len], 0);
        debug_assert!(!buf[start..start + len].contains(&0));
        Self::SharedBuf(
            buf,
            u32::try_from(start).expect("shared line offset fits the read buffer limit"),
            u32::try_from(len).expect("shared line length fits MAXCOL"),
        )
    }

    /// The page handle of a packed line, to reuse for another line of the page.
    #[inline]
    pub(crate) fn into_page(self) -> Option<std::sync::Arc<[u8]>> {
        match self {
            Self::Packed(line, _) => Some(line.page),
            _ => None,
        }
    }

    #[inline(always)]
    pub fn slice(&self, offset: usize) -> Self {
        match self {
            Self::Packed(line, start) => line.slice_from(*start, offset),
            Self::Static(s) => {
                let len = s.to_bytes().len();
                Self::Static(&s[offset.min(len)..])
            }
            Self::Shared(rc, start) => {
                let len = rc.to_bytes().len();
                Self::Shared(rc.clone(), start.saturating_add(offset).min(len))
            }
            Self::SharedBuf(buf, start, len) => {
                let offset = offset.min(*len as usize) as u32;
                Self::SharedBuf(buf.clone(), *start + offset, *len - offset)
            }
        }
    }

    #[inline(always)]
    pub fn as_cstr(&self) -> &std::ffi::CStr {
        match self {
            Self::Packed(line, start) => line.cstr_from(*start as usize),
            Self::Static(s) => s,
            Self::Shared(s, 0) => s,
            Self::Shared(s, start) => {
                let len = s.to_bytes().len();
                &s[(*start).min(len)..]
            }
            Self::SharedBuf(buf, start, len) => {
                let start = *start as usize;
                let len = *len as usize;
                std::ffi::CStr::from_bytes_with_nul(&buf[start..start + len + 1])
                    .expect("shared line buffer contains a NUL-terminated line")
            }
        }
    }

    #[inline(always)]
    pub fn to_bytes(&self) -> &[u8] {
        match self {
            Self::Packed(line, start) => line.text_from(*start as usize),
            Self::Static(s) => s.to_bytes(),
            Self::Shared(s, 0) => s.to_bytes(),
            Self::Shared(s, start) => {
                let b = s.to_bytes();
                &b[(*start).min(b.len())..]
            }
            Self::SharedBuf(buf, start, len) => {
                let start = *start as usize;
                &buf[start..start + *len as usize]
            }
        }
    }

    #[inline(always)]
    pub fn to_bytes_with_nul(&self) -> &[u8] {
        match self {
            Self::Packed(line, start) => line.text_with_nul_from(*start as usize),
            Self::Static(s) => s.to_bytes_with_nul(),
            Self::Shared(s, 0) => s.to_bytes_with_nul(),
            Self::Shared(s, start) => {
                let b = s.to_bytes_with_nul();
                &b[(*start).min(b.len().saturating_sub(1))..]
            }
            Self::SharedBuf(buf, start, len) => {
                let start = *start as usize;
                &buf[start..=start + *len as usize]
            }
        }
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.to_bytes().is_empty()
    }

    #[inline(always)]
    pub fn to_bytes_slice(&self) -> RcSlice {
        match self {
            Self::Packed(line, start) => RcSlice {
                buf: RcSliceBuf::Packed(line.clone()),
                start: *start as usize,
                with_nul: false,
            },
            Self::Static(s) => RcSlice {
                buf: RcSliceBuf::Static(s),
                start: 0,
                with_nul: false,
            },
            Self::Shared(rc, start) => RcSlice {
                buf: RcSliceBuf::SharedCStr(rc.clone()),
                start: *start,
                with_nul: false,
            },
            Self::SharedBuf(buf, start, len) => RcSlice {
                buf: RcSliceBuf::SharedBuf(buf.clone(), *start + *len),
                start: *start as usize,
                with_nul: false,
            },
        }
    }

    #[inline(always)]
    pub fn into_bytes_slice(self) -> RcSlice {
        match self {
            Self::Packed(line, start) => RcSlice {
                buf: RcSliceBuf::Packed(line),
                start: start as usize,
                with_nul: false,
            },
            Self::Static(s) => RcSlice {
                buf: RcSliceBuf::Static(s),
                start: 0,
                with_nul: false,
            },
            Self::Shared(rc, start) => RcSlice {
                buf: RcSliceBuf::SharedCStr(rc),
                start,
                with_nul: false,
            },
            Self::SharedBuf(buf, start, len) => RcSlice {
                buf: RcSliceBuf::SharedBuf(buf, start + len),
                start: start as usize,
                with_nul: false,
            },
        }
    }

    #[inline(always)]
    pub fn to_bytes_with_nul_slice(&self) -> RcSlice {
        match self {
            Self::Packed(line, start) => RcSlice {
                buf: RcSliceBuf::Packed(line.clone()),
                start: *start as usize,
                with_nul: true,
            },
            Self::Static(s) => RcSlice {
                buf: RcSliceBuf::Static(s),
                start: 0,
                with_nul: true,
            },
            Self::Shared(rc, start) => RcSlice {
                buf: RcSliceBuf::SharedCStr(rc.clone()),
                start: *start,
                with_nul: true,
            },
            Self::SharedBuf(buf, start, len) => RcSlice {
                buf: RcSliceBuf::SharedBuf(buf.clone(), *start + *len),
                start: *start as usize,
                with_nul: true,
            },
        }
    }

    #[inline(always)]
    pub fn into_bytes_with_nul_slice(self) -> RcSlice {
        match self {
            Self::Packed(line, start) => RcSlice {
                buf: RcSliceBuf::Packed(line),
                start: start as usize,
                with_nul: true,
            },
            Self::Static(s) => RcSlice {
                buf: RcSliceBuf::Static(s),
                start: 0,
                with_nul: true,
            },
            Self::Shared(rc, start) => RcSlice {
                buf: RcSliceBuf::SharedCStr(rc),
                start,
                with_nul: true,
            },
            Self::SharedBuf(buf, start, len) => RcSlice {
                buf: RcSliceBuf::SharedBuf(buf, start + len),
                start: start as usize,
                with_nul: true,
            },
        }
    }
}

impl Default for RcCStr {
    #[inline(always)]
    fn default() -> Self {
        Self::EMPTY
    }
}

impl std::ops::Deref for RcCStr {
    type Target = std::ffi::CStr;

    #[inline(always)]
    fn deref(&self) -> &Self::Target {
        self.as_cstr()
    }
}

impl AsRef<std::ffi::CStr> for RcCStr {
    #[inline(always)]
    fn as_ref(&self) -> &std::ffi::CStr {
        self.as_cstr()
    }
}

impl std::borrow::Borrow<std::ffi::CStr> for RcCStr {
    #[inline(always)]
    fn borrow(&self) -> &std::ffi::CStr {
        self.as_cstr()
    }
}

impl PartialEq for RcCStr {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.as_cstr() == other.as_cstr()
    }
}

impl Eq for RcCStr {}

impl PartialEq<std::ffi::CStr> for RcCStr {
    #[inline(always)]
    fn eq(&self, other: &std::ffi::CStr) -> bool {
        self.as_cstr() == other
    }
}

impl PartialEq<&std::ffi::CStr> for RcCStr {
    #[inline(always)]
    fn eq(&self, other: &&std::ffi::CStr) -> bool {
        self.as_cstr() == *other
    }
}

impl PartialEq<RcCStr> for &std::ffi::CStr {
    #[inline(always)]
    fn eq(&self, other: &RcCStr) -> bool {
        *self == other.as_cstr()
    }
}

impl PartialOrd for RcCStr {
    #[inline(always)]
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for RcCStr {
    #[inline(always)]
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.as_cstr().cmp(other.as_cstr())
    }
}

impl std::hash::Hash for RcCStr {
    #[inline(always)]
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_cstr().hash(state);
    }
}

impl std::fmt::Debug for RcCStr {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self.as_cstr(), f)
    }
}

#[derive(Clone)]
enum RcSliceBuf {
    Null,
    Static(&'static std::ffi::CStr),
    /// Text shared with an `RcCStr`, which other threads may read.
    SharedCStr(std::sync::Arc<std::ffi::CStr>),
    SharedBuf(std::sync::Arc<[u8]>, u32),
    /// Text this thread created for itself, with a non-atomic count.
    LocalCStr(std::rc::Rc<std::ffi::CStr>),
    Packed(PackedText),
    SharedBytes(std::rc::Rc<[u8]>),
}

#[derive(Clone)]
pub struct RcSlice {
    buf: RcSliceBuf,
    start: usize,
    with_nul: bool,
}

impl Default for RcSlice {
    #[inline(always)]
    fn default() -> Self {
        Self {
            buf: RcSliceBuf::Static(c""),
            start: 0,
            with_nul: false,
        }
    }
}

impl RcSlice {
    pub const NULL: Self = Self {
        buf: RcSliceBuf::Null,
        start: 0,
        with_nul: false,
    };

    #[inline]
    pub fn from_cstr(s: &std::ffi::CStr) -> Self {
        if s.is_empty() {
            Self::default()
        } else {
            Self {
                buf: RcSliceBuf::LocalCStr(std::rc::Rc::from(s)),
                start: 0,
                with_nul: false,
            }
        }
    }

    #[inline]
    pub fn from_opt_cstr(s: Option<&std::ffi::CStr>) -> Self {
        match s {
            Some(s) => Self::from_cstr(s),
            None => Self::NULL,
        }
    }

    #[inline]
    pub fn from_bytes(b: &[u8]) -> Self {
        let clean = crate::memory::bytes_until_nul(b);
        if clean.is_empty() {
            Self::default()
        } else {
            Self {
                buf: RcSliceBuf::LocalCStr(rc_cstr_from_clean_bytes(clean)),
                start: 0,
                with_nul: false,
            }
        }
    }

    #[inline]
    pub fn from_opt_bytes(s: Option<&[u8]>) -> Self {
        match s {
            Some(s) => Self::from_bytes(s),
            None => Self::NULL,
        }
    }

    #[inline(always)]
    pub const fn is_null(&self) -> bool {
        matches!(self.buf, RcSliceBuf::Null)
    }

    #[inline(always)]
    pub const fn offset(&self) -> usize {
        self.start
    }

    #[inline(always)]
    pub fn shares_buf(&self, other: &Self) -> bool {
        match (&self.buf, &other.buf) {
            (RcSliceBuf::Packed(a), RcSliceBuf::Packed(b)) => a.same_line(b),
            (RcSliceBuf::Static(a), RcSliceBuf::Static(b)) => {
                std::ptr::eq(a.as_ptr(), b.as_ptr())
                    && a.to_bytes_with_nul().len() == b.to_bytes_with_nul().len()
            }
            (RcSliceBuf::SharedCStr(a), RcSliceBuf::SharedCStr(b)) => std::sync::Arc::ptr_eq(a, b),
            (RcSliceBuf::SharedBuf(a, end_a), RcSliceBuf::SharedBuf(b, end_b)) => {
                end_a == end_b && std::sync::Arc::ptr_eq(a, b)
            }
            (RcSliceBuf::LocalCStr(a), RcSliceBuf::LocalCStr(b)) => std::rc::Rc::ptr_eq(a, b),
            (RcSliceBuf::SharedBytes(a), RcSliceBuf::SharedBytes(b)) => std::rc::Rc::ptr_eq(a, b),
            _ => false,
        }
    }

    #[inline(always)]
    pub fn same_pos(&self, other: &Self) -> bool {
        match (&self.buf, &other.buf) {
            (RcSliceBuf::Null, RcSliceBuf::Null) => true,
            _ => self.shares_buf(other) && self.start == other.start,
        }
    }

    #[inline(always)]
    fn raw_buf(&self) -> &[u8] {
        match self.buf {
            RcSliceBuf::Packed(ref s) => s.bytes_with_nul(),
            RcSliceBuf::Null => &[],
            RcSliceBuf::Static(s) => s.to_bytes_with_nul(),
            RcSliceBuf::SharedCStr(ref s) => s.to_bytes_with_nul(),
            RcSliceBuf::SharedBuf(ref s, _) => s,
            RcSliceBuf::LocalCStr(ref s) => s.to_bytes_with_nul(),
            RcSliceBuf::SharedBytes(ref s) => s,
        }
    }

    #[inline(always)]
    fn view_end(&self) -> usize {
        match &self.buf {
            RcSliceBuf::SharedBuf(_, end) => *end as usize + 1,
            _ => self.raw_buf().len(),
        }
    }

    #[inline(always)]
    pub fn cstr_buf(&self) -> &[u8] {
        let b = self.raw_buf();
        let end = self.view_end().min(b.len());
        &b[self.start.min(end)..end]
    }

    #[inline(always)]
    pub fn as_bytes(&self) -> &[u8] {
        match self.buf {
            RcSliceBuf::Packed(ref s) => s.text_from(self.start),
            RcSliceBuf::Null => &[],
            RcSliceBuf::Static(s) => {
                let b = s.to_bytes();
                &b[self.start.min(b.len())..]
            }
            RcSliceBuf::SharedCStr(ref s) => {
                let b = s.to_bytes();
                &b[self.start.min(b.len())..]
            }
            RcSliceBuf::SharedBuf(ref b, end) => {
                crate::memory::bytes_until_nul(&b[self.start.min(end as usize)..=end as usize])
            }
            RcSliceBuf::LocalCStr(ref s) => {
                let b = s.to_bytes();
                &b[self.start.min(b.len())..]
            }
            RcSliceBuf::SharedBytes(ref b) => {
                crate::memory::bytes_until_nul(&b[self.start.min(b.len())..])
            }
        }
    }

    #[inline(always)]
    pub fn as_opt_bytes(&self) -> Option<&[u8]> {
        if self.is_null() {
            None
        } else {
            Some(self.as_bytes())
        }
    }

    #[inline(always)]
    pub fn as_cstr(&self) -> &std::ffi::CStr {
        match self.buf {
            RcSliceBuf::Packed(ref s) => s.cstr_from(self.start),
            RcSliceBuf::Null => c"",
            RcSliceBuf::Static(s) => {
                let len = s.to_bytes().len();
                &s[self.start.min(len)..]
            }
            RcSliceBuf::SharedCStr(ref s) => {
                if self.start == 0 {
                    s
                } else {
                    let len = s.to_bytes().len();
                    &s[self.start.min(len)..]
                }
            }
            RcSliceBuf::SharedBuf(ref b, end) => std::ffi::CStr::from_bytes_until_nul(
                &b[self.start.min(end as usize)..=end as usize],
            )
            .unwrap_or(c""),
            RcSliceBuf::LocalCStr(ref s) => {
                if self.start == 0 {
                    s
                } else {
                    let len = s.to_bytes().len();
                    &s[self.start.min(len)..]
                }
            }
            RcSliceBuf::SharedBytes(ref b) => {
                std::ffi::CStr::from_bytes_until_nul(&b[self.start.min(b.len())..]).unwrap_or(c"")
            }
        }
    }

    #[inline(always)]
    pub fn as_opt_cstr(&self) -> Option<&std::ffi::CStr> {
        if self.is_null() {
            None
        } else {
            Some(self.as_cstr())
        }
    }

    #[inline(always)]
    pub fn as_slice(&self) -> &[u8] {
        if self.with_nul {
            self.cstr_buf()
        } else {
            self.as_bytes()
        }
    }

    #[inline]
    pub fn cstr_buf_mut(&mut self) -> &mut [u8] {
        match self.buf {
            RcSliceBuf::Packed(ref s) => {
                self.buf = RcSliceBuf::SharedBytes(std::rc::Rc::from(s.bytes_with_nul()))
            }
            RcSliceBuf::Null => return &mut [],
            RcSliceBuf::Static(s) => {
                self.buf = RcSliceBuf::SharedBytes(std::rc::Rc::from(s.to_bytes_with_nul()));
            }
            RcSliceBuf::SharedBuf(_, _) => {
                self.buf = RcSliceBuf::SharedBytes(std::rc::Rc::from(self.cstr_buf()));
                self.start = 0;
            }
            RcSliceBuf::SharedCStr(ref s) => {
                self.buf = RcSliceBuf::SharedBytes(std::rc::Rc::from(s.to_bytes_with_nul()));
            }
            RcSliceBuf::LocalCStr(ref s) => {
                self.buf = RcSliceBuf::SharedBytes(std::rc::Rc::from(s.to_bytes_with_nul()));
            }
            RcSliceBuf::SharedBytes(ref mut rc) => {
                if std::rc::Rc::get_mut(rc).is_none() {
                    *rc = std::rc::Rc::from(&**rc);
                }
            }
        }
        let RcSliceBuf::SharedBytes(ref mut rc) = self.buf else {
            unreachable!()
        };
        let buf_mut = std::rc::Rc::get_mut(rc).expect("Rc<[u8]> is uniquely owned");
        let start = self.start.min(buf_mut.len());
        &mut buf_mut[start..]
    }

    pub fn mutate_in_place<R>(
        &mut self,
        siblings: &mut [&mut Self],
        mut_bytes_only: bool,
        f: impl FnOnce(&mut [u8]) -> R,
    ) -> R {
        if matches!(self.buf, RcSliceBuf::Null) {
            return f(&mut []);
        }
        let shared_buf_end = match &self.buf {
            RcSliceBuf::SharedBuf(_, end) => Some(*end as usize),
            _ => None,
        };
        let mut shared_mask = 0u64;
        for (i, sib) in siblings.iter_mut().enumerate() {
            if i < 64 && self.shares_buf(sib) {
                shared_mask |= 1u64 << i;
                sib.buf = RcSliceBuf::Null;
            }
        }
        match self.buf {
            RcSliceBuf::Null => unreachable!(),
            RcSliceBuf::Packed(ref s) => {
                self.buf = RcSliceBuf::SharedBytes(std::rc::Rc::from(s.bytes_with_nul()))
            }
            RcSliceBuf::Static(s) => {
                self.buf = RcSliceBuf::SharedBytes(std::rc::Rc::from(s.to_bytes_with_nul()));
            }
            RcSliceBuf::SharedBuf(ref b, end) => {
                self.buf = RcSliceBuf::SharedBytes(std::rc::Rc::from(&b[..=end as usize]));
            }
            RcSliceBuf::SharedCStr(ref s) => {
                self.buf = RcSliceBuf::SharedBytes(std::rc::Rc::from(s.to_bytes_with_nul()));
            }
            RcSliceBuf::LocalCStr(ref s) => {
                self.buf = RcSliceBuf::SharedBytes(std::rc::Rc::from(s.to_bytes_with_nul()));
            }
            RcSliceBuf::SharedBytes(ref mut rc) => {
                if std::rc::Rc::get_mut(rc).is_none() {
                    *rc = std::rc::Rc::from(&**rc);
                }
            }
        }
        let RcSliceBuf::SharedBytes(ref mut rc) = self.buf else {
            unreachable!()
        };
        let buf_mut = std::rc::Rc::get_mut(rc).expect("Rc<[u8]> is uniquely owned");
        let tail_end = shared_buf_end
            .map(|end| end + 1)
            .unwrap_or(buf_mut.len())
            .min(buf_mut.len());
        let start = self.start.min(tail_end);
        let tail = &mut buf_mut[start..tail_end];
        let res = if mut_bytes_only {
            let len = crate::memory::bytes_until_nul(tail).len();
            f(&mut tail[..len])
        } else {
            f(tail)
        };
        let new_rc = rc.clone();
        for (i, sib) in siblings.iter_mut().enumerate() {
            if i < 64 && (shared_mask & (1u64 << i)) != 0 {
                sib.buf = RcSliceBuf::SharedBytes(new_rc.clone());
            }
        }
        res
    }

    #[inline]
    pub fn advance_to_cstr(&self, sub: &std::ffi::CStr) -> Self {
        let b = self.raw_buf();
        if b.is_empty() {
            return Self::from_cstr(sub);
        }
        let buf_ptr = b.as_ptr() as usize;
        let view_end = self.view_end().min(b.len());
        let sub_ptr = sub.as_ptr() as usize;
        if sub_ptr >= buf_ptr && sub_ptr < buf_ptr + view_end {
            let off = (sub_ptr - buf_ptr).min(view_end.saturating_sub(1));
            let mut res = self.clone();
            res.start = off;
            res
        } else {
            Self::from_cstr(sub)
        }
    }

    #[inline]
    pub fn advance_to_slice(&self, sub: &[u8]) -> Self {
        let b = self.raw_buf();
        if b.is_empty() {
            return Self::from_bytes(sub);
        }
        let buf_ptr = b.as_ptr() as usize;
        let view_end = self.view_end().min(b.len());
        let sub_ptr = sub.as_ptr() as usize;
        if sub_ptr >= buf_ptr && sub_ptr <= buf_ptr + view_end {
            let off = (sub_ptr - buf_ptr).min(view_end.saturating_sub(1));
            let mut res = self.clone();
            res.start = off;
            res
        } else {
            Self::from_bytes(sub)
        }
    }

    #[inline]
    pub fn advance_to_opt_cstr(&self, sub: Option<&std::ffi::CStr>) -> Self {
        match sub {
            Some(s) => self.advance_to_cstr(s),
            None => Self::NULL,
        }
    }

    #[inline]
    pub fn advance_to_opt_slice(&self, sub: Option<&[u8]>) -> Self {
        match sub {
            Some(s) => self.advance_to_slice(s),
            None => Self::NULL,
        }
    }

    #[inline]
    pub fn to_cstring(&self) -> std::ffi::CString {
        self.as_cstr().to_owned()
    }

    #[inline(always)]
    pub fn first_byte(&self) -> u8 {
        self.cstr_buf().first().copied().unwrap_or(0)
    }

    #[inline(always)]
    pub fn byte_at(&self, idx: usize) -> u8 {
        self.as_bytes().get(idx).copied().unwrap_or(0)
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.as_slice().is_empty()
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        self.as_slice().len()
    }

    #[inline(always)]
    pub fn slice(&self, len: usize) -> &[u8] {
        let b = self.as_slice();
        &b[..len.min(b.len())]
    }

    #[inline(always)]
    pub fn wrapping_add(&self, n: usize) -> Self {
        if self.is_null() {
            return Self::NULL;
        }
        let max_step = self.view_end().saturating_sub(1 + self.start);
        let step = n.min(max_step);
        let mut res = self.clone();
        res.start += step;
        res
    }

    #[inline(always)]
    pub fn skipwhite(&self) -> Self {
        self.wrapping_add(crate::charset::skipwhite_len(self.as_bytes()))
    }

    #[inline(always)]
    pub fn skiptowhite(&self) -> Self {
        self.wrapping_add(crate::charset::skiptowhite_len(self.as_bytes()))
    }

    #[inline(always)]
    pub fn offset_from(&self, base: &Self) -> usize {
        debug_assert!(
            self.is_null() || base.is_null() || self.shares_buf(base),
            "RcSlice::offset_from called on slices from different buffers"
        );
        self.start.saturating_sub(base.start)
    }

    #[inline(always)]
    pub fn offset_in(&self, base: &Self, d: isize) -> Self {
        if d >= 0 {
            self.wrapping_add(d as usize)
        } else {
            let off = self.offset_from(base).saturating_sub((-d) as usize);
            base.wrapping_add(off)
        }
    }

    #[inline(always)]
    pub fn slice_from(&self, subslice: &[u8]) -> Self {
        let base = self.as_slice();
        let off = if subslice.is_empty() {
            base.len()
        } else {
            (subslice.as_ptr() as usize)
                .saturating_sub(base.as_ptr() as usize)
                .min(base.len())
        };
        self.wrapping_add(off)
    }
}

impl std::ops::Deref for RcSlice {
    type Target = [u8];

    #[inline(always)]
    fn deref(&self) -> &Self::Target {
        self.as_slice()
    }
}

impl AsRef<[u8]> for RcSlice {
    #[inline(always)]
    fn as_ref(&self) -> &[u8] {
        self.as_slice()
    }
}

impl std::borrow::Borrow<[u8]> for RcSlice {
    #[inline(always)]
    fn borrow(&self) -> &[u8] {
        self.as_slice()
    }
}

impl PartialEq for RcSlice {
    #[inline(always)]
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl Eq for RcSlice {}

impl PartialEq<[u8]> for RcSlice {
    #[inline(always)]
    fn eq(&self, other: &[u8]) -> bool {
        self.as_slice() == other
    }
}

impl PartialEq<&[u8]> for RcSlice {
    #[inline(always)]
    fn eq(&self, other: &&[u8]) -> bool {
        self.as_slice() == *other
    }
}

impl PartialEq<RcSlice> for &[u8] {
    #[inline(always)]
    fn eq(&self, other: &RcSlice) -> bool {
        *self == other.as_slice()
    }
}

impl<const N: usize> PartialEq<[u8; N]> for RcSlice {
    #[inline(always)]
    fn eq(&self, other: &[u8; N]) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl<const N: usize> PartialEq<&[u8; N]> for RcSlice {
    #[inline(always)]
    fn eq(&self, other: &&[u8; N]) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl<const N: usize> PartialEq<RcSlice> for &[u8; N] {
    #[inline(always)]
    fn eq(&self, other: &RcSlice) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl<const N: usize> PartialEq<RcSlice> for [u8; N] {
    #[inline(always)]
    fn eq(&self, other: &RcSlice) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl std::fmt::Debug for RcSlice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(self.as_slice(), f)
    }
}

impl<'a> IntoIterator for &'a RcSlice {
    type Item = &'a u8;
    type IntoIter = std::slice::Iter<'a, u8>;

    #[inline(always)]
    fn into_iter(self) -> Self::IntoIter {
        self.as_slice().iter()
    }
}

#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct OptString(crate::globals::CloneCell<Option<RcCStr>>);

impl OptString {
    pub const fn new() -> Self {
        Self(crate::globals::CloneCell::new(None))
    }

    #[inline(always)]
    pub fn from_cstr(s: &std::ffi::CStr) -> Self {
        Self(crate::globals::CloneCell::new(Some(RcCStr::from_cstr(s))))
    }

    #[inline(always)]
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self(crate::globals::CloneCell::new(Some(RcCStr::from_bytes(
            bytes,
        ))))
    }

    #[inline(always)]
    pub fn set(&self, other: Self) {
        self.0.set(other.0.get());
    }

    #[inline(always)]
    pub fn replace(&self, other: Self) -> Self {
        Self(crate::globals::CloneCell::new(
            self.0.replace(other.0.get()),
        ))
    }

    #[inline(always)]
    pub fn take(&self) -> Self {
        self.replace(Self::new())
    }

    #[inline(always)]
    pub fn set_option_cstr(&self, s: &std::ffi::CStr) {
        if self.0.with(|cur| cur.as_deref() == Some(s)) {
            return;
        }
        self.0.set(Some(RcCStr::from_cstr(s)));
    }

    #[inline(always)]
    pub fn set_option_bytes(&self, bytes: &[u8]) {
        let bytes = crate::memory::bytes_until_nul(bytes);
        if self
            .0
            .with(|cur| cur.as_deref().map(std::ffi::CStr::to_bytes) == Some(bytes))
        {
            return;
        }
        self.0.set(Some(RcCStr::from_bytes(bytes)));
    }

    #[inline(always)]
    pub fn clear_option_str(&self) {
        self.0.set(None);
    }

    #[inline(always)]
    pub const fn check_option_str(&self) {}

    #[inline(always)]
    pub fn as_cstr(&self) -> RcCStr {
        self.0.get().unwrap_or(RcCStr::EMPTY)
    }

    #[inline(always)]
    pub fn as_bytes(&self) -> RcSlice {
        self.as_cstr().to_bytes_slice()
    }

    #[inline(always)]
    pub fn to_bytes(&self) -> RcSlice {
        self.as_bytes()
    }

    #[inline(always)]
    pub fn to_bytes_with_nul(&self) -> RcSlice {
        self.as_cstr().to_bytes_with_nul_slice()
    }

    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.0.with(|opt| opt.as_ref().is_none_or(|s| s.is_empty()))
    }

    #[inline(always)]
    pub fn is_null(&self) -> bool {
        self.0.with(Option::is_none)
    }

    #[inline(always)]
    pub fn first_byte(&self) -> u8 {
        self.0.with(|opt| {
            opt.as_ref()
                .and_then(|s| s.to_bytes().first().copied())
                .unwrap_or(0)
        })
    }

    #[inline(always)]
    pub fn byte_at(&self, idx: usize) -> u8 {
        self.0.with(|opt| {
            opt.as_ref()
                .and_then(|s| s.to_bytes().get(idx).copied())
                .unwrap_or(0)
        })
    }

    #[inline(always)]
    pub fn with_bytes<R>(&self, f: impl FnOnce(&[u8]) -> R) -> R {
        self.0
            .with(|opt| f(opt.as_ref().map_or(&b""[..], |s| s.to_bytes())))
    }

    #[inline(always)]
    pub fn as_ptr(&self) -> *const std::ffi::c_char {
        self.0.with(|opt| opt.as_deref().unwrap_or(c"").as_ptr())
    }

    #[inline(always)]
    pub fn to_owned(&self) -> std::ffi::CString {
        self.0.with(|opt| opt.as_deref().unwrap_or(c"").to_owned())
    }
}

#[derive(Default)]
pub struct KeywHasher(u64);

impl std::hash::Hasher for KeywHasher {
    #[inline(always)]
    fn finish(&self) -> u64 {
        self.0
    }

    #[inline(always)]
    fn write(&mut self, bytes: &[u8]) {
        let mut h = self.0;
        for &b in bytes {
            h = (h ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
        self.0 = h;
    }

    #[inline(always)]
    fn write_usize(&mut self, i: usize) {
        self.0 = (self.0 ^ (i as u64)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

pub type KeywTabMap =
    std::collections::HashMap<Vec<u8>, Vec<Keyentry>, std::hash::BuildHasherDefault<KeywHasher>>;

pub struct Synblock {
    pub b_keywtab: std::cell::RefCell<KeywTabMap>,
    pub b_keywtab_ic: std::cell::RefCell<KeywTabMap>,
    pub b_syn_error: std::cell::Cell<bool>,
    pub b_syn_slow: std::cell::Cell<bool>,
    pub b_syn_ic: std::cell::Cell<bool>,
    pub b_syn_foldlevel: std::cell::Cell<i32>,
    pub b_syn_spell: std::cell::Cell<i32>,
    /// The syntax patterns in the order they were defined, stored by value: finding a match reads
    /// each of them in turn.
    pub b_syn_patterns: std::cell::RefCell<Vec<Synpat>>,
    pub b_syn_clusters: std::cell::RefCell<Vec<std::rc::Rc<SynCluster>>>,
    pub b_spell_cluster_id: std::cell::Cell<i32>,
    pub b_nospell_cluster_id: std::cell::Cell<i32>,
    pub b_syn_containedin: std::cell::Cell<i32>,
    pub b_syn_sync_flags: std::cell::Cell<i32>,
    pub b_syn_sync_id: std::cell::Cell<i16>,
    pub b_syn_sync_minlines: std::cell::Cell<i32>,
    pub b_syn_sync_maxlines: std::cell::Cell<i32>,
    pub b_syn_sync_linebreaks: std::cell::Cell<i32>,
    pub b_syn_linecont_pat: crate::globals::CloneCell<Option<std::ffi::CString>>,
    pub b_syn_linecont_prog: std::cell::RefCell<Option<Box<Regprog>>>,
    pub b_syn_linecont_time: std::cell::Cell<SynTime>,
    pub b_syn_linecont_ic: std::cell::Cell<bool>,
    pub b_syn_topgrp: std::cell::Cell<i32>,
    pub b_syn_conceal: std::cell::Cell<i32>,
    pub b_syn_folditems: std::cell::Cell<i32>,
    pub b_sst_array: std::cell::RefCell<Vec<Synstate>>,
    pub b_sst_max: std::cell::Cell<i32>,
    pub b_sst_search: std::cell::Cell<usize>,
    pub b_sst_check_lnum: std::cell::Cell<i32>,
    pub b_sst_lasttick: std::cell::Cell<u64>,
    pub b_idlist_cache: std::cell::RefCell<Option<Box<IdlCache>>>,
    pub b_langp: std::cell::RefCell<Vec<crate::spellsuggest::Langp>>,
    pub b_spell_ismw: [std::cell::Cell<bool>; 256],
    pub b_spell_ismw_mb: crate::globals::CloneCell<Option<std::ffi::CString>>,
    pub b_p_spc: OptString,
    pub b_cap_prog: std::cell::RefCell<Option<Box<Regprog>>>,
    pub b_p_spf: OptString,
    pub b_p_spl: OptString,
    pub b_p_spo: OptString,
    pub b_p_spo_flags: std::cell::Cell<u32>,
    pub b_cjk: std::cell::Cell<i32>,
    pub b_syn_chartab: std::cell::Cell<[u64; 4]>,
    pub b_syn_isk: crate::globals::CloneCell<Option<std::ffi::CString>>,
}

impl Synblock {
    pub const fn new() -> Self {
        Self {
            b_keywtab: std::cell::RefCell::new(std::collections::HashMap::with_hasher(
                std::hash::BuildHasherDefault::new(),
            )),
            b_keywtab_ic: std::cell::RefCell::new(std::collections::HashMap::with_hasher(
                std::hash::BuildHasherDefault::new(),
            )),
            b_syn_error: std::cell::Cell::new(false),
            b_syn_slow: std::cell::Cell::new(false),
            b_syn_ic: std::cell::Cell::new(false),
            b_syn_foldlevel: std::cell::Cell::new(0),
            b_syn_spell: std::cell::Cell::new(0),
            b_syn_patterns: std::cell::RefCell::new(Vec::new()),
            b_syn_clusters: std::cell::RefCell::new(Vec::new()),
            b_spell_cluster_id: std::cell::Cell::new(0),
            b_nospell_cluster_id: std::cell::Cell::new(0),
            b_syn_containedin: std::cell::Cell::new(0),
            b_syn_sync_flags: std::cell::Cell::new(0),
            b_syn_sync_id: std::cell::Cell::new(0),
            b_syn_sync_minlines: std::cell::Cell::new(0),
            b_syn_sync_maxlines: std::cell::Cell::new(0),
            b_syn_sync_linebreaks: std::cell::Cell::new(0),
            b_syn_linecont_pat: crate::globals::CloneCell::new(None),
            b_syn_linecont_prog: std::cell::RefCell::new(None),
            b_syn_linecont_time: std::cell::Cell::new(SynTime {
                total: 0,
                slowest: 0,
                count: 0,
                match_: 0,
            }),
            b_syn_linecont_ic: std::cell::Cell::new(false),
            b_syn_topgrp: std::cell::Cell::new(0),
            b_syn_conceal: std::cell::Cell::new(0),
            b_syn_folditems: std::cell::Cell::new(0),
            b_sst_array: std::cell::RefCell::new(Vec::new()),
            b_sst_max: std::cell::Cell::new(0),
            b_sst_search: std::cell::Cell::new(0),
            b_sst_check_lnum: std::cell::Cell::new(0),
            b_sst_lasttick: std::cell::Cell::new(0),
            b_idlist_cache: std::cell::RefCell::new(None),
            b_langp: std::cell::RefCell::new(Vec::new()),
            b_spell_ismw: [const { std::cell::Cell::new(false) }; 256],
            b_spell_ismw_mb: crate::globals::CloneCell::new(None),
            b_p_spc: OptString::new(),
            b_cap_prog: std::cell::RefCell::new(None),
            b_p_spf: OptString::new(),
            b_p_spl: OptString::new(),
            b_p_spo: OptString::new(),
            b_p_spo_flags: std::cell::Cell::new(0),
            b_cjk: std::cell::Cell::new(0),
            b_syn_chartab: std::cell::Cell::new([0; 4]),
            b_syn_isk: crate::globals::CloneCell::new(None),
        }
    }
}

pub struct Winopt {
    pub wo_arab: std::cell::Cell<bool>,
    pub wo_bri: std::cell::Cell<bool>,
    pub wo_briopt: OptString,
    pub wo_diff: std::cell::Cell<bool>,
    pub wo_fdc: OptString,
    pub wo_eiw: OptString,
    pub wo_fdc_save: OptString,
    pub wo_fen: std::cell::Cell<bool>,
    pub wo_fen_save: std::cell::Cell<bool>,
    pub wo_fdi: OptString,
    pub wo_fdl: std::cell::Cell<i64>,
    pub wo_fdl_save: std::cell::Cell<i64>,
    pub wo_fdm: OptString,
    pub wo_fdm_save: OptString,
    pub wo_fml: std::cell::Cell<i64>,
    pub wo_fdn: std::cell::Cell<i64>,
    pub wo_fde: crate::eval::typval::Callback,
    pub wo_fdt: crate::eval::typval::Callback,
    pub wo_fmr: OptString,
    pub wo_lbr: std::cell::Cell<bool>,
    pub wo_list: std::cell::Cell<bool>,
    pub wo_nu: std::cell::Cell<bool>,
    pub wo_rnu: std::cell::Cell<bool>,
    pub wo_ve: OptString,
    pub wo_ve_flags: std::cell::Cell<u32>,
    pub wo_nuw: std::cell::Cell<i64>,
    pub wo_wfb: std::cell::Cell<bool>,
    pub wo_wfh: std::cell::Cell<bool>,
    pub wo_wfw: std::cell::Cell<bool>,
    pub wo_wp: std::cell::Cell<bool>,
    pub wo_pvw: std::cell::Cell<bool>,
    pub wo_lhi: std::cell::Cell<i64>,
    pub wo_rl: std::cell::Cell<bool>,
    pub wo_rlc: OptString,
    pub wo_scr: std::cell::Cell<i64>,
    pub wo_sms: std::cell::Cell<bool>,
    pub wo_spell: std::cell::Cell<bool>,
    pub wo_cuc: std::cell::Cell<bool>,
    pub wo_cul: std::cell::Cell<bool>,
    pub wo_culopt: OptString,
    pub wo_cc: OptString,
    pub wo_sbr: OptString,
    pub wo_stc: OptString,
    pub wo_stl: OptString,
    pub wo_wbr: OptString,
    pub wo_scb: std::cell::Cell<bool>,
    pub wo_diff_saved: std::cell::Cell<bool>,
    pub wo_scb_save: std::cell::Cell<bool>,
    pub wo_wrap: std::cell::Cell<bool>,
    pub wo_wrap_save: std::cell::Cell<bool>,
    pub wo_cocu: OptString,
    pub wo_cole: std::cell::Cell<i64>,
    pub wo_crb: std::cell::Cell<bool>,
    pub wo_crb_save: std::cell::Cell<bool>,
    pub wo_scl: OptString,
    pub wo_siso: std::cell::Cell<i64>,
    pub wo_so: std::cell::Cell<i64>,
    pub wo_sop: std::cell::Cell<i64>,
    pub wo_winhl: OptString,
    pub wo_lcs: OptString,
    pub wo_fcs: OptString,
    pub wo_winbl: std::cell::Cell<i64>,
    pub wo_wrap_flags: std::cell::Cell<u32>,
    pub wo_stl_flags: std::cell::Cell<u32>,
    pub wo_wbr_flags: std::cell::Cell<u32>,
    pub wo_fde_flags: std::cell::Cell<u32>,
    pub wo_fdt_flags: std::cell::Cell<u32>,
    pub wo_script_ctx: [std::cell::Cell<crate::runtime::Sctx>; K_WIN_OPT_COUNT],
}

impl Winopt {
    #[allow(clippy::declare_interior_mutable_const)]
    pub const ZERO: Self = Self {
        wo_arab: std::cell::Cell::new(false),
        wo_bri: std::cell::Cell::new(false),
        wo_briopt: OptString::new(),
        wo_diff: std::cell::Cell::new(false),
        wo_fdc: OptString::new(),
        wo_eiw: OptString::new(),
        wo_fdc_save: OptString::new(),
        wo_fen: std::cell::Cell::new(false),
        wo_fen_save: std::cell::Cell::new(false),
        wo_fdi: OptString::new(),
        wo_fdl: std::cell::Cell::new(0),
        wo_fdl_save: std::cell::Cell::new(0),
        wo_fdm: OptString::new(),
        wo_fdm_save: OptString::new(),
        wo_fml: std::cell::Cell::new(0),
        wo_fdn: std::cell::Cell::new(0),
        wo_fde: crate::eval::typval::Callback::NONE,
        wo_fdt: crate::eval::typval::Callback::NONE,
        wo_fmr: OptString::new(),
        wo_lbr: std::cell::Cell::new(false),
        wo_list: std::cell::Cell::new(false),
        wo_nu: std::cell::Cell::new(false),
        wo_rnu: std::cell::Cell::new(false),
        wo_ve: OptString::new(),
        wo_ve_flags: std::cell::Cell::new(0),
        wo_nuw: std::cell::Cell::new(0),
        wo_wfb: std::cell::Cell::new(false),
        wo_wfh: std::cell::Cell::new(false),
        wo_wfw: std::cell::Cell::new(false),
        wo_wp: std::cell::Cell::new(false),
        wo_pvw: std::cell::Cell::new(false),
        wo_lhi: std::cell::Cell::new(0),
        wo_rl: std::cell::Cell::new(false),
        wo_rlc: OptString::new(),
        wo_scr: std::cell::Cell::new(0),
        wo_sms: std::cell::Cell::new(false),
        wo_spell: std::cell::Cell::new(false),
        wo_cuc: std::cell::Cell::new(false),
        wo_cul: std::cell::Cell::new(false),
        wo_culopt: OptString::new(),
        wo_cc: OptString::new(),
        wo_sbr: OptString::new(),
        wo_stc: OptString::new(),
        wo_stl: OptString::new(),
        wo_wbr: OptString::new(),
        wo_scb: std::cell::Cell::new(false),
        wo_diff_saved: std::cell::Cell::new(false),
        wo_scb_save: std::cell::Cell::new(false),
        wo_wrap: std::cell::Cell::new(false),
        wo_wrap_save: std::cell::Cell::new(false),
        wo_cocu: OptString::new(),
        wo_cole: std::cell::Cell::new(0),
        wo_crb: std::cell::Cell::new(false),
        wo_crb_save: std::cell::Cell::new(false),
        wo_scl: OptString::new(),
        wo_siso: std::cell::Cell::new(0),
        wo_so: std::cell::Cell::new(0),
        wo_sop: std::cell::Cell::new(0),
        wo_winhl: OptString::new(),
        wo_lcs: OptString::new(),
        wo_fcs: OptString::new(),
        wo_winbl: std::cell::Cell::new(0),
        wo_wrap_flags: std::cell::Cell::new(0),
        wo_stl_flags: std::cell::Cell::new(0),
        wo_wbr_flags: std::cell::Cell::new(0),
        wo_fde_flags: std::cell::Cell::new(0),
        wo_fdt_flags: std::cell::Cell::new(0),
        wo_script_ctx: [const {
            std::cell::Cell::new(crate::runtime::Sctx {
                sc_sid: 0,
                sc_seq: 0,
                sc_lnum: 0,
                sc_chan: 0,
            })
        }; K_WIN_OPT_COUNT],
    };
}

impl Drop for Winopt {
    fn drop(&mut self) {
        crate::option::clear_winopt(self);
    }
}

pub struct OptionVars {
    pub p_ambw: OptString,
    pub p_acd: std::cell::Cell<bool>,
    pub p_ai: std::cell::Cell<bool>,
    pub p_bin: std::cell::Cell<bool>,
    pub p_bomb: std::cell::Cell<bool>,
    pub p_bl: std::cell::Cell<bool>,
    pub p_cin: std::cell::Cell<bool>,
    pub p_channel: std::cell::Cell<OptInt>,
    pub p_cink: OptString,
    pub p_cinsd: OptString,
    pub p_cinw: OptString,
    pub p_cfu: Callback,
    pub p_ofu: Callback,
    pub p_tsrfu: Callback,
    pub p_ci: std::cell::Cell<bool>,
    pub p_ar: std::cell::Cell<bool>,
    pub p_aw: std::cell::Cell<bool>,
    pub p_awa: std::cell::Cell<bool>,
    pub p_bs: OptString,
    pub p_bg: OptString,
    pub p_bk: std::cell::Cell<bool>,
    pub p_bkc: OptString,
    pub bkc_flags: std::cell::Cell<u32>,
    pub p_bdir: OptString,
    pub p_bex: OptString,
    pub p_bo: OptString,
    pub breakat_flags: [std::cell::Cell<bool>; 256],
    pub bo_flags: std::cell::Cell<u32>,
    pub p_bsk: OptString,
    pub p_breakat: OptString,
    pub p_bh: OptString,
    pub p_bt: OptString,
    pub p_busy: std::cell::Cell<OptInt>,
    pub p_cmp: OptString,
    pub cmp_flags: std::cell::Cell<u32>,
    pub p_enc: OptString,
    pub p_deco: std::cell::Cell<bool>,
    pub p_ccv: Callback,
    pub p_cino: OptString,
    pub p_cedit: OptString,
    pub p_cb: OptString,
    pub cb_flags: std::cell::Cell<u32>,
    pub p_cwh: std::cell::Cell<OptInt>,
    pub p_ch: std::cell::Cell<OptInt>,
    pub p_cms: OptString,
    pub p_cpt: OptString,
    pub p_cto: std::cell::Cell<OptInt>,
    pub p_columns: std::cell::Cell<OptInt>,
    pub p_confirm: std::cell::Cell<bool>,
    pub p_cia: OptString,
    pub cia_flags: std::cell::Cell<u32>,
    pub p_cot: OptString,
    pub cot_flags: std::cell::Cell<u32>,
    pub p_ac: std::cell::Cell<bool>,
    pub p_act: std::cell::Cell<OptInt>,
    pub p_acl: std::cell::Cell<OptInt>,
    #[cfg(windows)]
    pub p_csl: OptString,
    pub p_pumborder: OptString,
    pub p_pb: std::cell::Cell<OptInt>,
    pub p_ph: std::cell::Cell<OptInt>,
    pub p_pw: std::cell::Cell<OptInt>,
    pub p_pmw: std::cell::Cell<OptInt>,
    pub p_com: OptString,
    pub p_cpo: OptString,
    pub p_debug: OptString,
    pub p_def: OptString,
    pub p_inc: OptString,
    pub p_dia: OptString,
    pub p_dip: OptString,
    pub p_dex: Callback,
    pub p_dict: OptString,
    pub p_dg: std::cell::Cell<bool>,
    pub p_dir: OptString,
    pub p_dy: OptString,
    pub dy_flags: std::cell::Cell<u32>,
    pub dy_escape_width: std::cell::Cell<i32>,
    pub p_ead: OptString,
    pub p_emoji: std::cell::Cell<bool>,
    pub p_ea: std::cell::Cell<bool>,
    pub p_ep: OptString,
    pub p_eb: std::cell::Cell<bool>,
    pub p_ef: OptString,
    pub p_efm: OptString,
    pub p_gefm: OptString,
    pub p_gp: OptString,
    pub p_eof: std::cell::Cell<bool>,
    pub p_eol: std::cell::Cell<bool>,
    pub p_ei: OptString,
    pub p_et: std::cell::Cell<bool>,
    pub p_exrc: std::cell::Cell<bool>,
    pub p_fenc: OptString,
    pub p_fencs: OptString,
    pub p_ff: OptString,
    pub p_ffs: OptString,
    pub p_fic: std::cell::Cell<bool>,
    pub p_ft: OptString,
    pub p_fcs: OptString,
    pub p_ffu: Callback,
    pub p_fixeol: std::cell::Cell<bool>,
    pub p_fcl: OptString,
    pub p_fdls: std::cell::Cell<OptInt>,
    pub p_fdo: OptString,
    pub fdo_flags: std::cell::Cell<u32>,
    pub p_follow: std::cell::Cell<bool>,
    pub p_fex: Callback,
    pub p_flp: OptString,
    pub p_fo: OptString,
    pub p_fp: OptString,
    pub p_fs: std::cell::Cell<bool>,
    pub p_gd: std::cell::Cell<bool>,
    pub p_guicursor: OptString,
    pub p_guifont: OptString,
    pub p_guifontwide: OptString,
    pub p_hf: OptString,
    pub p_hh: std::cell::Cell<OptInt>,
    pub p_hlg: OptString,
    pub p_hid: std::cell::Cell<bool>,
    pub p_hl: OptString,
    pub p_hls: std::cell::Cell<bool>,
    pub p_hi: std::cell::Cell<OptInt>,
    pub p_arshape: std::cell::Cell<bool>,
    pub p_icon: std::cell::Cell<bool>,
    pub p_iconstring: OptString,
    pub p_ic: std::cell::Cell<bool>,
    pub p_iminsert: std::cell::Cell<OptInt>,
    pub p_imsearch: std::cell::Cell<OptInt>,
    pub p_inf: std::cell::Cell<bool>,
    pub p_inex: Callback,
    pub p_is: std::cell::Cell<bool>,
    pub p_inde: Callback,
    pub p_indk: OptString,
    pub p_icm: OptString,
    pub p_isf: OptString,
    pub p_isi: OptString,
    pub p_isk: OptString,
    pub p_js: std::cell::Cell<bool>,
    pub p_jop: OptString,
    pub jop_flags: std::cell::Cell<u32>,
    pub p_keymap: OptString,
    pub p_kp: OptString,
    pub p_km: OptString,
    pub p_langmap: OptString,
    pub p_lnr: std::cell::Cell<bool>,
    pub p_lrm: std::cell::Cell<bool>,
    pub p_lm: OptString,
    pub p_lines: std::cell::Cell<OptInt>,
    pub p_linespace: std::cell::Cell<OptInt>,
    pub p_lisp: std::cell::Cell<bool>,
    pub p_lop: OptString,
    pub p_lispwords: OptString,
    pub p_ls: std::cell::Cell<OptInt>,
    pub p_stal: std::cell::Cell<OptInt>,
    pub p_lcs: OptString,
    pub p_lz: std::cell::Cell<bool>,
    pub p_lpl: std::cell::Cell<bool>,
    pub p_magic: std::cell::Cell<bool>,
    pub p_menc: OptString,
    pub p_mef: OptString,
    pub p_mp: OptString,
    pub p_mps: OptString,
    pub p_mat: std::cell::Cell<OptInt>,
    pub p_mco: std::cell::Cell<OptInt>,
    pub p_mfd: std::cell::Cell<OptInt>,
    pub p_mmd: std::cell::Cell<OptInt>,
    pub p_mmp: std::cell::Cell<OptInt>,
    pub p_mis: std::cell::Cell<OptInt>,
    pub p_mopt: OptString,
    pub p_msc: std::cell::Cell<OptInt>,
    pub p_msm: OptString,
    pub p_ml: std::cell::Cell<bool>,
    pub p_mle: std::cell::Cell<bool>,
    pub p_mls: std::cell::Cell<OptInt>,
    pub p_ma: std::cell::Cell<bool>,
    pub p_mod: std::cell::Cell<bool>,
    pub p_mouse: OptString,
    pub p_mousem: OptString,
    pub p_mousemev: std::cell::Cell<bool>,
    pub p_mousef: std::cell::Cell<bool>,
    pub p_mh: std::cell::Cell<bool>,
    pub p_mousescroll: OptString,
    pub p_mousescroll_vert: std::cell::Cell<OptInt>,
    pub p_mousescroll_hor: std::cell::Cell<OptInt>,
    pub p_mouset: std::cell::Cell<OptInt>,
    pub p_more: std::cell::Cell<bool>,
    pub p_nf: OptString,
    pub p_opfunc: Callback,
    pub p_para: OptString,
    pub p_paste: std::cell::Cell<bool>,
    pub p_pex: Callback,
    pub p_pm: OptString,
    pub p_path: OptString,
    pub p_cdpath: OptString,
    pub p_pi: std::cell::Cell<bool>,
    pub p_pyx: std::cell::Cell<OptInt>,
    pub p_qe: OptString,
    pub p_ro: std::cell::Cell<bool>,
    pub p_rdb: OptString,
    pub rdb_flags: std::cell::Cell<u32>,
    pub p_rdt: std::cell::Cell<OptInt>,
    pub p_re: std::cell::Cell<OptInt>,
    pub p_report: std::cell::Cell<OptInt>,
    pub p_pvp: OptString,
    pub p_pvh: std::cell::Cell<OptInt>,
    pub p_chi: std::cell::Cell<OptInt>,
    pub p_ari: std::cell::Cell<bool>,
    pub p_ri: std::cell::Cell<bool>,
    pub p_ru: std::cell::Cell<bool>,
    pub p_ruf: OptString,
    pub p_plf: OptString,
    pub p_pp: OptString,
    pub p_qftf: Callback,
    pub p_rtp: OptString,
    pub p_scbk: std::cell::Cell<OptInt>,
    pub p_sj: std::cell::Cell<OptInt>,
    pub p_so: std::cell::Cell<OptInt>,
    pub p_sop: std::cell::Cell<OptInt>,
    pub p_sbo: OptString,
    pub p_sections: OptString,
    pub p_secure: std::cell::Cell<bool>,
    pub p_sel: OptString,
    pub p_slm: OptString,
    pub p_ssop: OptString,
    pub ssop_flags: std::cell::Cell<u32>,
    pub p_sh: OptString,
    pub p_shcf: OptString,
    pub p_sp: OptString,
    pub p_shq: OptString,
    pub p_sxq: OptString,
    pub p_sxe: OptString,
    pub p_srr: OptString,
    pub p_stmp: std::cell::Cell<bool>,
    #[cfg(windows)]
    pub p_ssl: std::cell::Cell<bool>,
    pub p_stl: OptString,
    pub p_wbr: OptString,
    pub p_sr: std::cell::Cell<bool>,
    pub p_sw: std::cell::Cell<OptInt>,
    pub p_shm: OptString,
    pub p_sbr: OptString,
    pub p_sc: std::cell::Cell<bool>,
    pub p_sloc: OptString,
    pub p_sft: std::cell::Cell<bool>,
    pub p_sm: std::cell::Cell<bool>,
    pub p_smd: std::cell::Cell<bool>,
    pub p_ss: std::cell::Cell<OptInt>,
    pub p_siso: std::cell::Cell<OptInt>,
    pub p_scs: std::cell::Cell<bool>,
    pub p_si: std::cell::Cell<bool>,
    pub p_sta: std::cell::Cell<bool>,
    pub p_sts: std::cell::Cell<OptInt>,
    pub p_sb: std::cell::Cell<bool>,
    pub p_sua: OptString,
    pub p_swf: std::cell::Cell<bool>,
    pub p_smc: std::cell::Cell<OptInt>,
    pub p_tpm: std::cell::Cell<OptInt>,
    pub p_tal: OptString,
    pub p_tpf: OptString,
    pub tpf_flags: std::cell::Cell<u32>,
    pub p_tfu: Callback,
    pub p_spc: OptString,
    pub p_spf: OptString,
    pub p_spl: OptString,
    pub p_spo: OptString,
    pub spo_flags: std::cell::Cell<u32>,
    pub p_sps: OptString,
    pub p_spr: std::cell::Cell<bool>,
    pub p_sol: std::cell::Cell<bool>,
    pub p_su: OptString,
    pub p_swb: OptString,
    pub swb_flags: std::cell::Cell<u32>,
    pub p_spk: OptString,
    pub p_syn: OptString,
    pub p_tcl: OptString,
    pub tcl_flags: std::cell::Cell<u32>,
    pub p_ts: std::cell::Cell<OptInt>,
    pub p_tbs: std::cell::Cell<bool>,
    pub p_tc: OptString,
    pub tc_flags: std::cell::Cell<u32>,
    pub p_tl: std::cell::Cell<OptInt>,
    pub p_tr: std::cell::Cell<bool>,
    pub p_tags: OptString,
    pub p_tgst: std::cell::Cell<bool>,
    pub p_tbidi: std::cell::Cell<bool>,
    pub p_tw: std::cell::Cell<OptInt>,
    pub p_to: std::cell::Cell<bool>,
    pub p_timeout: std::cell::Cell<bool>,
    pub p_tm: std::cell::Cell<OptInt>,
    pub p_title: std::cell::Cell<bool>,
    pub p_titlelen: std::cell::Cell<OptInt>,
    pub p_titleold: OptString,
    pub p_titlestring: OptString,
    pub p_tsr: OptString,
    pub p_tgc: std::cell::Cell<bool>,
    pub p_ttimeout: std::cell::Cell<bool>,
    pub p_ttm: std::cell::Cell<OptInt>,
    pub p_tf: std::cell::Cell<bool>,
    pub p_udir: OptString,
    pub p_udf: std::cell::Cell<bool>,
    pub p_ul: std::cell::Cell<OptInt>,
    pub p_ur: std::cell::Cell<OptInt>,
    pub p_uc: std::cell::Cell<OptInt>,
    pub p_ut: std::cell::Cell<OptInt>,
    pub p_shada: OptString,
    pub p_shadafile: OptString,
    pub p_termsync: std::cell::Cell<bool>,
    pub p_vsts: OptString,
    pub p_vts: OptString,
    pub p_vdir: OptString,
    pub p_vop: OptString,
    pub vop_flags: std::cell::Cell<u32>,
    pub p_vb: std::cell::Cell<bool>,
    pub p_ve: OptString,
    pub ve_flags: std::cell::Cell<u32>,
    pub p_verbose: std::cell::Cell<OptInt>,
    pub p_vfile: OptString,
    pub p_warn: std::cell::Cell<bool>,
    pub p_wop: OptString,
    pub wop_flags: std::cell::Cell<u32>,
    pub p_window: std::cell::Cell<OptInt>,
    pub p_wak: OptString,
    pub p_wig: OptString,
    pub p_ww: OptString,
    pub p_wc: std::cell::Cell<OptInt>,
    pub p_wcm: std::cell::Cell<OptInt>,
    pub p_wic: std::cell::Cell<bool>,
    pub p_wim: OptString,
    pub p_wmnu: std::cell::Cell<bool>,
    pub p_winborder: OptString,
    pub p_wh: std::cell::Cell<OptInt>,
    pub p_wmh: std::cell::Cell<OptInt>,
    pub p_wmw: std::cell::Cell<OptInt>,
    pub p_wiw: std::cell::Cell<OptInt>,
    pub p_wm: std::cell::Cell<OptInt>,
    pub p_ws: std::cell::Cell<bool>,
    pub p_write: std::cell::Cell<bool>,
    pub p_wa: std::cell::Cell<bool>,
    pub p_wb: std::cell::Cell<bool>,
    pub p_wd: std::cell::Cell<OptInt>,
    pub p_cdh: std::cell::Cell<bool>,
}

impl OptionVars {
    pub const fn new() -> Self {
        Self {
            p_ambw: OptString::new(),
            p_acd: std::cell::Cell::new(false),
            p_ai: std::cell::Cell::new(false),
            p_bin: std::cell::Cell::new(false),
            p_bomb: std::cell::Cell::new(false),
            p_bl: std::cell::Cell::new(false),
            p_cin: std::cell::Cell::new(false),
            p_channel: std::cell::Cell::new(0),
            p_cink: OptString::new(),
            p_cinsd: OptString::new(),
            p_cinw: OptString::new(),
            p_cfu: Callback::NONE,
            p_ofu: Callback::NONE,
            p_tsrfu: Callback::NONE,
            p_ci: std::cell::Cell::new(false),
            p_ar: std::cell::Cell::new(false),
            p_aw: std::cell::Cell::new(false),
            p_awa: std::cell::Cell::new(false),
            p_bs: OptString::new(),
            p_bg: OptString::new(),
            p_bk: std::cell::Cell::new(false),
            p_bkc: OptString::new(),
            bkc_flags: std::cell::Cell::new(0),
            p_bdir: OptString::new(),
            p_bex: OptString::new(),
            p_bo: OptString::new(),
            breakat_flags: [const { std::cell::Cell::new(false) }; 256],
            bo_flags: std::cell::Cell::new(0),
            p_bsk: OptString::new(),
            p_breakat: OptString::new(),
            p_bh: OptString::new(),
            p_bt: OptString::new(),
            p_busy: std::cell::Cell::new(0),
            p_cmp: OptString::new(),
            cmp_flags: std::cell::Cell::new(0),
            p_enc: OptString::new(),
            p_deco: std::cell::Cell::new(false),
            p_ccv: Callback::NONE,
            p_cino: OptString::new(),
            p_cedit: OptString::new(),
            p_cb: OptString::new(),
            cb_flags: std::cell::Cell::new(0),
            p_cwh: std::cell::Cell::new(0),
            p_ch: std::cell::Cell::new(0),
            p_cms: OptString::new(),
            p_cpt: OptString::new(),
            p_cto: std::cell::Cell::new(0),
            p_columns: std::cell::Cell::new(0),
            p_confirm: std::cell::Cell::new(false),
            p_cia: OptString::new(),
            cia_flags: std::cell::Cell::new(0),
            p_cot: OptString::new(),
            cot_flags: std::cell::Cell::new(0),
            p_ac: std::cell::Cell::new(false),
            p_act: std::cell::Cell::new(0),
            p_acl: std::cell::Cell::new(0),
            #[cfg(windows)]
            p_csl: OptString::new(),
            p_pumborder: OptString::new(),
            p_pb: std::cell::Cell::new(0),
            p_ph: std::cell::Cell::new(0),
            p_pw: std::cell::Cell::new(0),
            p_pmw: std::cell::Cell::new(0),
            p_com: OptString::new(),
            p_cpo: OptString::new(),
            p_debug: OptString::new(),
            p_def: OptString::new(),
            p_inc: OptString::new(),
            p_dia: OptString::new(),
            p_dip: OptString::new(),
            p_dex: Callback::NONE,
            p_dict: OptString::new(),
            p_dg: std::cell::Cell::new(false),
            p_dir: OptString::new(),
            p_dy: OptString::new(),
            dy_flags: std::cell::Cell::new(0),
            dy_escape_width: std::cell::Cell::new(2),
            p_ead: OptString::new(),
            p_emoji: std::cell::Cell::new(false),
            p_ea: std::cell::Cell::new(false),
            p_ep: OptString::new(),
            p_eb: std::cell::Cell::new(false),
            p_ef: OptString::new(),
            p_efm: OptString::new(),
            p_gefm: OptString::new(),
            p_gp: OptString::new(),
            p_eof: std::cell::Cell::new(false),
            p_eol: std::cell::Cell::new(false),
            p_ei: OptString::new(),
            p_et: std::cell::Cell::new(false),
            p_exrc: std::cell::Cell::new(false),
            p_fenc: OptString::new(),
            p_fencs: OptString::new(),
            p_ff: OptString::new(),
            p_ffs: OptString::new(),
            p_fic: std::cell::Cell::new(false),
            p_ft: OptString::new(),
            p_fcs: OptString::new(),
            p_ffu: Callback::NONE,
            p_fixeol: std::cell::Cell::new(false),
            p_fcl: OptString::new(),
            p_fdls: std::cell::Cell::new(0),
            p_fdo: OptString::new(),
            fdo_flags: std::cell::Cell::new(0),
            p_follow: std::cell::Cell::new(false),
            p_fex: Callback::NONE,
            p_flp: OptString::new(),
            p_fo: OptString::new(),
            p_fp: OptString::new(),
            p_fs: std::cell::Cell::new(false),
            p_gd: std::cell::Cell::new(false),
            p_guicursor: OptString::new(),
            p_guifont: OptString::new(),
            p_guifontwide: OptString::new(),
            p_hf: OptString::new(),
            p_hh: std::cell::Cell::new(0),
            p_hlg: OptString::new(),
            p_hid: std::cell::Cell::new(false),
            p_hl: OptString::new(),
            p_hls: std::cell::Cell::new(false),
            p_hi: std::cell::Cell::new(0),
            p_arshape: std::cell::Cell::new(false),
            p_icon: std::cell::Cell::new(false),
            p_iconstring: OptString::new(),
            p_ic: std::cell::Cell::new(false),
            p_iminsert: std::cell::Cell::new(0),
            p_imsearch: std::cell::Cell::new(0),
            p_inf: std::cell::Cell::new(false),
            p_inex: Callback::NONE,
            p_is: std::cell::Cell::new(false),
            p_inde: Callback::NONE,
            p_indk: OptString::new(),
            p_icm: OptString::new(),
            p_isf: OptString::new(),
            p_isi: OptString::new(),
            p_isk: OptString::new(),
            p_js: std::cell::Cell::new(false),
            p_jop: OptString::new(),
            jop_flags: std::cell::Cell::new(0),
            p_keymap: OptString::new(),
            p_kp: OptString::new(),
            p_km: OptString::new(),
            p_langmap: OptString::new(),
            p_lnr: std::cell::Cell::new(false),
            p_lrm: std::cell::Cell::new(false),
            p_lm: OptString::new(),
            p_lines: std::cell::Cell::new(0),
            p_linespace: std::cell::Cell::new(0),
            p_lisp: std::cell::Cell::new(false),
            p_lop: OptString::new(),
            p_lispwords: OptString::new(),
            p_ls: std::cell::Cell::new(0),
            p_stal: std::cell::Cell::new(0),
            p_lcs: OptString::new(),
            p_lz: std::cell::Cell::new(false),
            p_lpl: std::cell::Cell::new(false),
            p_magic: std::cell::Cell::new(false),
            p_menc: OptString::new(),
            p_mef: OptString::new(),
            p_mp: OptString::new(),
            p_mps: OptString::new(),
            p_mat: std::cell::Cell::new(0),
            p_mco: std::cell::Cell::new(0),
            p_mfd: std::cell::Cell::new(0),
            p_mmd: std::cell::Cell::new(0),
            p_mmp: std::cell::Cell::new(0),
            p_mis: std::cell::Cell::new(0),
            p_mopt: OptString::new(),
            p_msc: std::cell::Cell::new(0),
            p_msm: OptString::new(),
            p_ml: std::cell::Cell::new(false),
            p_mle: std::cell::Cell::new(false),
            p_mls: std::cell::Cell::new(0),
            p_ma: std::cell::Cell::new(false),
            p_mod: std::cell::Cell::new(false),
            p_mouse: OptString::new(),
            p_mousem: OptString::new(),
            p_mousemev: std::cell::Cell::new(false),
            p_mousef: std::cell::Cell::new(false),
            p_mh: std::cell::Cell::new(false),
            p_mousescroll: OptString::new(),
            p_mousescroll_vert: std::cell::Cell::new(3),
            p_mousescroll_hor: std::cell::Cell::new(6),
            p_mouset: std::cell::Cell::new(0),
            p_more: std::cell::Cell::new(false),
            p_nf: OptString::new(),
            p_opfunc: Callback::NONE,
            p_para: OptString::new(),
            p_paste: std::cell::Cell::new(false),
            p_pex: Callback::NONE,
            p_pm: OptString::new(),
            p_path: OptString::new(),
            p_cdpath: OptString::new(),
            p_pi: std::cell::Cell::new(false),
            p_pyx: std::cell::Cell::new(0),
            p_qe: OptString::new(),
            p_ro: std::cell::Cell::new(false),
            p_rdb: OptString::new(),
            rdb_flags: std::cell::Cell::new(0),
            p_rdt: std::cell::Cell::new(0),
            p_re: std::cell::Cell::new(0),
            p_report: std::cell::Cell::new(0),
            p_pvp: OptString::new(),
            p_pvh: std::cell::Cell::new(0),
            p_chi: std::cell::Cell::new(0),
            p_ari: std::cell::Cell::new(false),
            p_ri: std::cell::Cell::new(false),
            p_ru: std::cell::Cell::new(false),
            p_ruf: OptString::new(),
            p_plf: OptString::new(),
            p_pp: OptString::new(),
            p_qftf: Callback::NONE,
            p_rtp: OptString::new(),
            p_scbk: std::cell::Cell::new(0),
            p_sj: std::cell::Cell::new(0),
            p_so: std::cell::Cell::new(0),
            p_sop: std::cell::Cell::new(0),
            p_sbo: OptString::new(),
            p_sections: OptString::new(),
            p_secure: std::cell::Cell::new(false),
            p_sel: OptString::new(),
            p_slm: OptString::new(),
            p_ssop: OptString::new(),
            ssop_flags: std::cell::Cell::new(0),
            p_sh: OptString::new(),
            p_shcf: OptString::new(),
            p_sp: OptString::new(),
            p_shq: OptString::new(),
            p_sxq: OptString::new(),
            p_sxe: OptString::new(),
            p_srr: OptString::new(),
            p_stmp: std::cell::Cell::new(false),
            #[cfg(windows)]
            p_ssl: std::cell::Cell::new(false),
            p_stl: OptString::new(),
            p_wbr: OptString::new(),
            p_sr: std::cell::Cell::new(false),
            p_sw: std::cell::Cell::new(0),
            p_shm: OptString::new(),
            p_sbr: OptString::new(),
            p_sc: std::cell::Cell::new(false),
            p_sloc: OptString::new(),
            p_sft: std::cell::Cell::new(false),
            p_sm: std::cell::Cell::new(false),
            p_smd: std::cell::Cell::new(false),
            p_ss: std::cell::Cell::new(0),
            p_siso: std::cell::Cell::new(0),
            p_scs: std::cell::Cell::new(false),
            p_si: std::cell::Cell::new(false),
            p_sta: std::cell::Cell::new(false),
            p_sts: std::cell::Cell::new(0),
            p_sb: std::cell::Cell::new(false),
            p_sua: OptString::new(),
            p_swf: std::cell::Cell::new(false),
            p_smc: std::cell::Cell::new(0),
            p_tpm: std::cell::Cell::new(0),
            p_tal: OptString::new(),
            p_tpf: OptString::new(),
            tpf_flags: std::cell::Cell::new(0),
            p_tfu: Callback::NONE,
            p_spc: OptString::new(),
            p_spf: OptString::new(),
            p_spl: OptString::new(),
            p_spo: OptString::new(),
            spo_flags: std::cell::Cell::new(0),
            p_sps: OptString::new(),
            p_spr: std::cell::Cell::new(false),
            p_sol: std::cell::Cell::new(false),
            p_su: OptString::new(),
            p_swb: OptString::new(),
            swb_flags: std::cell::Cell::new(0),
            p_spk: OptString::new(),
            p_syn: OptString::new(),
            p_tcl: OptString::new(),
            tcl_flags: std::cell::Cell::new(0),
            p_ts: std::cell::Cell::new(0),
            p_tbs: std::cell::Cell::new(false),
            p_tc: OptString::new(),
            tc_flags: std::cell::Cell::new(0),
            p_tl: std::cell::Cell::new(0),
            p_tr: std::cell::Cell::new(false),
            p_tags: OptString::new(),
            p_tgst: std::cell::Cell::new(false),
            p_tbidi: std::cell::Cell::new(false),
            p_tw: std::cell::Cell::new(0),
            p_to: std::cell::Cell::new(false),
            p_timeout: std::cell::Cell::new(false),
            p_tm: std::cell::Cell::new(0),
            p_title: std::cell::Cell::new(false),
            p_titlelen: std::cell::Cell::new(0),
            p_titleold: OptString::new(),
            p_titlestring: OptString::new(),
            p_tsr: OptString::new(),
            p_tgc: std::cell::Cell::new(false),
            p_ttimeout: std::cell::Cell::new(false),
            p_ttm: std::cell::Cell::new(0),
            p_tf: std::cell::Cell::new(false),
            p_udir: OptString::new(),
            p_udf: std::cell::Cell::new(false),
            p_ul: std::cell::Cell::new(0),
            p_ur: std::cell::Cell::new(0),
            p_uc: std::cell::Cell::new(0),
            p_ut: std::cell::Cell::new(0),
            p_shada: OptString::new(),
            p_shadafile: OptString::new(),
            p_termsync: std::cell::Cell::new(false),
            p_vsts: OptString::new(),
            p_vts: OptString::new(),
            p_vdir: OptString::new(),
            p_vop: OptString::new(),
            vop_flags: std::cell::Cell::new(0),
            p_vb: std::cell::Cell::new(false),
            p_ve: OptString::new(),
            ve_flags: std::cell::Cell::new(0),
            p_verbose: std::cell::Cell::new(0),
            p_vfile: OptString::new(),
            p_warn: std::cell::Cell::new(false),
            p_wop: OptString::new(),
            wop_flags: std::cell::Cell::new(0),
            p_window: std::cell::Cell::new(0),
            p_wak: OptString::new(),
            p_wig: OptString::new(),
            p_ww: OptString::new(),
            p_wc: std::cell::Cell::new(0),
            p_wcm: std::cell::Cell::new(0),
            p_wic: std::cell::Cell::new(false),
            p_wim: OptString::new(),
            p_wmnu: std::cell::Cell::new(false),
            p_winborder: OptString::new(),
            p_wh: std::cell::Cell::new(0),
            p_wmh: std::cell::Cell::new(0),
            p_wmw: std::cell::Cell::new(0),
            p_wiw: std::cell::Cell::new(0),
            p_wm: std::cell::Cell::new(0),
            p_ws: std::cell::Cell::new(false),
            p_write: std::cell::Cell::new(false),
            p_wa: std::cell::Cell::new(false),
            p_wb: std::cell::Cell::new(false),
            p_wd: std::cell::Cell::new(0),
            p_cdh: std::cell::Cell::new(false),
        }
    }
}

thread_local! {
    static OPT_VARS: &'static OptionVars = {
        crate::parallel::debug_assert_editor_thread();
        Box::leak(Box::new(OptionVars::new()))
    };
}

#[inline(always)]
pub fn opt_vars() -> &'static OptionVars {
    OPT_VARS.with(|v| *v)
}

pub static BUF_OPT_IDX: [OptIndex; 93] = [
    6, 9, 10, 16, 21, 22, 27, 28, 29, 30, 35, 38, 39, 40, 41, 42, 48, 49, 51, 52, 54, 55, 60, 67,
    69, 71, 81, 82, 84, 87, 90, 92, 94, 97, 99, 100, 114, 115, 116, 117, 118, 119, 121, 122, 143,
    144, 146, 147, 149, 150, 151, 155, 159, 161, 172, 173, 174, 180, 181, 182, 192, 195, 196, 206,
    209, 219, 220, 232, 233, 247, 270, 283, 286, 288, 289, 290, 291, 300, 301, 303, 304, 308, 310,
    311, 314, 322, 323, 324, 336, 337, 341, 342, 373,
];
pub static OPT_AMBW_VALUES: [&std::ffi::CStr; 2] = [c"single", c"double"];
pub static OPT_BG_VALUES: [&std::ffi::CStr; 2] = [c"light", c"dark"];
pub static OPT_BS_VALUES: [&std::ffi::CStr; 4] = [c"indent", c"eol", c"start", c"nostop"];
pub static OPT_BKC_VALUES: [&std::ffi::CStr; 5] =
    [c"yes", c"auto", c"no", c"breaksymlink", c"breakhardlink"];
pub static OPT_BO_VALUES: [&std::ffi::CStr; 20] = [
    c"all",
    c"backspace",
    c"cursor",
    c"complete",
    c"copy",
    c"ctrlg",
    c"error",
    c"esc",
    c"ex",
    c"hangul",
    c"insertmode",
    c"lang",
    c"mess",
    c"showmatch",
    c"operator",
    c"register",
    c"shell",
    c"spell",
    c"term",
    c"wildmode",
];
pub static OPT_BRIOPT_VALUES: [&std::ffi::CStr; 5] =
    [c"shift:", c"min:", c"sbr", c"list:", c"column:"];
pub static OPT_BRIOPT_SCHEMA: [OptSchemaItem; 5] = [
    OptSchemaItem {
        name: c"shift",
        kind: OptSchemaKind::OptSchemaSNum,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"min",
        kind: OptSchemaKind::OptSchemaNum,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"sbr",
        kind: OptSchemaKind::OptSchemaFlag,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"list",
        kind: OptSchemaKind::OptSchemaSNum,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"column",
        kind: OptSchemaKind::OptSchemaSNum,
        enum_values: &[],
    },
];
pub static OPT_BH_VALUES: [&std::ffi::CStr; 5] = [c"", c"hide", c"unload", c"delete", c"wipe"];
pub static OPT_BT_VALUES: [&std::ffi::CStr; 8] = [
    c"",
    c"acwrite",
    c"help",
    c"nofile",
    c"nowrite",
    c"quickfix",
    c"terminal",
    c"prompt",
];
pub static OPT_CMP_VALUES: [&std::ffi::CStr; 2] = [c"internal", c"keepascii"];
pub static OPT_CB_VALUES: [&std::ffi::CStr; 2] = [c"unnamed", c"unnamedplus"];
pub static OPT_CPT_VALUES: [&std::ffi::CStr; 15] = [
    c".", c"w", c"b", c"u", c"k", c"kspell", c"s", c"i", c"d", c"]", c"t", c"U", c"f", c"F", c"o",
];
pub static OPT_COT_VALUES: [&std::ffi::CStr; 13] = [
    c"fuzzy",
    c"longest",
    c"menu",
    c"menuone",
    c"nearest",
    c"noinsert",
    c"noselect",
    c"nosort",
    c"pathopt",
    c"popup",
    c"preinsert",
    c"preselect",
    c"preview",
];
pub static OPT_CSL_VALUES: [&std::ffi::CStr; 3] = [c"", c"slash", c"backslash"];
pub static OPT_CULOPT_VALUES: [&std::ffi::CStr; 4] = [c"line", c"screenline", c"number", c"both"];
pub static OPT_DEBUG_VALUES: [&std::ffi::CStr; 3] = [c"msg", c"throw", c"beep"];
pub static OPT_DIP_VALUES: [&std::ffi::CStr; 19] = [
    c"filler",
    c"anchor",
    c"context:",
    c"iblank",
    c"icase",
    c"iwhite",
    c"iwhiteall",
    c"iwhiteeol",
    c"horizontal",
    c"vertical",
    c"closeoff",
    c"hiddenoff",
    c"foldcolumn:",
    c"followwrap",
    c"internal",
    c"indent-heuristic",
    c"algorithm:",
    c"inline:",
    c"linematch:",
];
pub static OPT_DIP_ALGORITHM_VALUES: [&std::ffi::CStr; 4] =
    [c"myers", c"minimal", c"patience", c"histogram"];
pub static OPT_DIP_INLINE_VALUES: [&std::ffi::CStr; 4] = [c"none", c"simple", c"char", c"word"];
pub static OPT_DIP_SCHEMA: [OptSchemaItem; 19] = [
    OptSchemaItem {
        name: c"filler",
        kind: OptSchemaKind::OptSchemaFlag,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"anchor",
        kind: OptSchemaKind::OptSchemaFlag,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"context",
        kind: OptSchemaKind::OptSchemaNum,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"iblank",
        kind: OptSchemaKind::OptSchemaFlag,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"icase",
        kind: OptSchemaKind::OptSchemaFlag,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"iwhite",
        kind: OptSchemaKind::OptSchemaFlag,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"iwhiteall",
        kind: OptSchemaKind::OptSchemaFlag,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"iwhiteeol",
        kind: OptSchemaKind::OptSchemaFlag,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"horizontal",
        kind: OptSchemaKind::OptSchemaFlag,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"vertical",
        kind: OptSchemaKind::OptSchemaFlag,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"closeoff",
        kind: OptSchemaKind::OptSchemaFlag,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"hiddenoff",
        kind: OptSchemaKind::OptSchemaFlag,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"foldcolumn",
        kind: OptSchemaKind::OptSchemaNum,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"followwrap",
        kind: OptSchemaKind::OptSchemaFlag,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"internal",
        kind: OptSchemaKind::OptSchemaFlag,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"indent-heuristic",
        kind: OptSchemaKind::OptSchemaFlag,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"algorithm",
        kind: OptSchemaKind::OptSchemaEnum,
        enum_values: &OPT_DIP_ALGORITHM_VALUES,
    },
    OptSchemaItem {
        name: c"inline",
        kind: OptSchemaKind::OptSchemaEnum,
        enum_values: &OPT_DIP_INLINE_VALUES,
    },
    OptSchemaItem {
        name: c"linematch",
        kind: OptSchemaKind::OptSchemaNum,
        enum_values: &[],
    },
];
pub static OPT_DY_VALUES: [&std::ffi::CStr; 4] = [c"lastline", c"truncate", c"uhex", c"msgsep"];
pub static OPT_EAD_VALUES: [&std::ffi::CStr; 3] = [c"both", c"ver", c"hor"];
pub static OPT_FF_VALUES: [&std::ffi::CStr; 3] = [c"unix", c"dos", c"mac"];
pub static OPT_FCL_VALUES: [&std::ffi::CStr; 1] = [c"all"];
pub static OPT_FDC_VALUES: [&std::ffi::CStr; 20] = [
    c"auto", c"auto:1", c"auto:2", c"auto:3", c"auto:4", c"auto:5", c"auto:6", c"auto:7",
    c"auto:8", c"auto:9", c"0", c"1", c"2", c"3", c"4", c"5", c"6", c"7", c"8", c"9",
];
pub static OPT_FDM_VALUES: [&std::ffi::CStr; 6] =
    [c"manual", c"expr", c"marker", c"indent", c"syntax", c"diff"];
pub static OPT_FDO_VALUES: [&std::ffi::CStr; 11] = [
    c"all",
    c"block",
    c"hor",
    c"mark",
    c"percent",
    c"quickfix",
    c"search",
    c"tag",
    c"insert",
    c"undo",
    c"jump",
];
pub static OPT_ICM_VALUES: [&std::ffi::CStr; 3] = [c"nosplit", c"split", c""];
pub static OPT_JOP_VALUES: [&std::ffi::CStr; 3] = [c"stack", c"view", c"clean"];
pub static OPT_KM_VALUES: [&std::ffi::CStr; 2] = [c"startsel", c"stopsel"];
pub static OPT_LOP_VALUES: [&std::ffi::CStr; 2] = [c"expr:0", c"expr:1"];
pub static OPT_MOPT_VALUES: [&std::ffi::CStr; 7] = [
    c"hit-enter",
    c"history:",
    c"maxheight:",
    c"pager:",
    c"progress:",
    c"timeout:",
    c"wait:",
];
pub static OPT_MOPT_PROGRESS_VALUES: [&std::ffi::CStr; 2] = [c"", c"c"];
pub static OPT_MOPT_SCHEMA: [OptSchemaItem; 7] = [
    OptSchemaItem {
        name: c"hit-enter",
        kind: OptSchemaKind::OptSchemaFlag,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"history",
        kind: OptSchemaKind::OptSchemaNum,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"maxheight",
        kind: OptSchemaKind::OptSchemaNum,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"pager",
        kind: OptSchemaKind::OptSchemaStr,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"progress",
        kind: OptSchemaKind::OptSchemaEnum,
        enum_values: &OPT_MOPT_PROGRESS_VALUES,
    },
    OptSchemaItem {
        name: c"timeout",
        kind: OptSchemaKind::OptSchemaNum,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"wait",
        kind: OptSchemaKind::OptSchemaNum,
        enum_values: &[],
    },
];
pub static OPT_MOUSEM_VALUES: [&std::ffi::CStr; 3] = [c"extend", c"popup", c"popup_setpos"];
pub static OPT_MOUSESCROLL_VALUES: [&std::ffi::CStr; 2] = [c"hor:", c"ver:"];
pub static OPT_MOUSESCROLL_SCHEMA: [OptSchemaItem; 2] = [
    OptSchemaItem {
        name: c"hor",
        kind: OptSchemaKind::OptSchemaNum,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"ver",
        kind: OptSchemaKind::OptSchemaNum,
        enum_values: &[],
    },
];
pub static OPT_NF_VALUES: [&std::ffi::CStr; 6] =
    [c"bin", c"octal", c"hex", c"alpha", c"unsigned", c"blank"];
pub static OPT_PVP_VALUES: [&std::ffi::CStr; 3] = [c"height:", c"width:", c"border:"];
pub static OPT_PVP_BORDER_VALUES: [&std::ffi::CStr; 7] = [
    c"double", c"single", c"shadow", c"rounded", c"solid", c"bold", c"none",
];
pub static OPT_PVP_SCHEMA: [OptSchemaItem; 3] = [
    OptSchemaItem {
        name: c"height",
        kind: OptSchemaKind::OptSchemaNum,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"width",
        kind: OptSchemaKind::OptSchemaNum,
        enum_values: &[],
    },
    OptSchemaItem {
        name: c"border",
        kind: OptSchemaKind::OptSchemaEnum,
        enum_values: &OPT_PVP_BORDER_VALUES,
    },
];
pub static OPT_PUMBORDER_VALUES: [&std::ffi::CStr; 8] = [
    c"", c"double", c"single", c"shadow", c"rounded", c"solid", c"bold", c"none",
];
pub static OPT_RDB_VALUES: [&std::ffi::CStr; 6] = [
    c"compositor",
    c"nothrottle",
    c"invalid",
    c"nodelta",
    c"line",
    c"flush",
];
pub static OPT_RLC_VALUES: [&std::ffi::CStr; 1] = [c"search"];
pub static OPT_SBO_VALUES: [&std::ffi::CStr; 3] = [c"ver", c"hor", c"jump"];
pub static OPT_SEL_VALUES: [&std::ffi::CStr; 3] = [c"inclusive", c"exclusive", c"old"];
pub static OPT_SLM_VALUES: [&std::ffi::CStr; 3] = [c"mouse", c"key", c"cmd"];
pub static OPT_SSOP_VALUES: [&std::ffi::CStr; 18] = [
    c"buffers",
    c"winpos",
    c"resize",
    c"winsize",
    c"localoptions",
    c"options",
    c"help",
    c"blank",
    c"globals",
    c"slash",
    c"unix",
    c"sesdir",
    c"curdir",
    c"folds",
    c"cursor",
    c"tabpages",
    c"terminal",
    c"skiprtp",
];
pub static OPT_SLOC_VALUES: [&std::ffi::CStr; 3] = [c"last", c"statusline", c"tabline"];
pub static OPT_SCL_VALUES: [&std::ffi::CStr; 22] = [
    c"yes", c"no", c"auto", c"auto:1", c"auto:2", c"auto:3", c"auto:4", c"auto:5", c"auto:6",
    c"auto:7", c"auto:8", c"auto:9", c"yes:1", c"yes:2", c"yes:3", c"yes:4", c"yes:5", c"yes:6",
    c"yes:7", c"yes:8", c"yes:9", c"number",
];
pub static OPT_SPO_VALUES: [&std::ffi::CStr; 2] = [c"camel", c"noplainbuffer"];
pub static OPT_SPS_VALUES: [&std::ffi::CStr; 6] =
    [c"best", c"fast", c"double", c"expr:", c"file:", c"timeout:"];
pub static OPT_SPK_VALUES: [&std::ffi::CStr; 3] = [c"cursor", c"screen", c"topline"];
pub static OPT_SWB_VALUES: [&std::ffi::CStr; 6] = [
    c"useopen", c"usetab", c"split", c"newtab", c"vsplit", c"uselast",
];
pub static OPT_TCL_VALUES: [&std::ffi::CStr; 2] = [c"left", c"uselast"];
pub static OPT_TC_VALUES: [&std::ffi::CStr; 5] =
    [c"followic", c"ignore", c"match", c"followscs", c"smart"];
pub static OPT_TPF_VALUES: [&std::ffi::CStr; 7] =
    [c"BS", c"HT", c"FF", c"ESC", c"DEL", c"C0", c"C1"];
pub static OPT_VE_VALUES: [&std::ffi::CStr; 6] =
    [c"block", c"insert", c"all", c"onemore", c"none", c"NONE"];
pub static OPT_WIM_VALUES: [&std::ffi::CStr; 6] = [
    c"full",
    c"longest",
    c"list",
    c"lastused",
    c"noselect",
    c"noinsert",
];
pub static OPT_WOP_VALUES: [&std::ffi::CStr; 4] = [c"fuzzy", c"tagfile", c"pum", c"exacttext"];
pub static OPT_WAK_VALUES: [&std::ffi::CStr; 3] = [c"yes", c"menu", c"no"];
pub static OPT_WINBORDER_VALUES: [&std::ffi::CStr; 8] = [
    c"", c"double", c"single", c"shadow", c"rounded", c"solid", c"bold", c"none",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn option_vars_defaults_match_c_initializers() {
        let _guard = crate::globals::TEST_GLOBAL_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        assert_eq!(opt_vars().dy_escape_width.get(), 2);
        assert_eq!(opt_vars().p_mousescroll_vert.get(), 3);
        assert_eq!(opt_vars().p_mousescroll_hor.get(), 6);
        assert!(opt_vars().p_vfile.is_empty());

        let rc = RcCStr::from_bytes(b"hello\0world");
        assert_eq!(rc.as_cstr(), c"hello");
        assert_eq!(rc.slice(2).as_cstr(), c"llo");
        assert!(RcCStr::from_bytes(b"").is_empty());
        assert!(RcCStr::from_bytes(b"\0abc").is_empty());
    }

    #[test]
    fn local_text_and_shared_file_views_keep_independent_copy_on_write() {
        let backing = std::sync::Arc::<[u8]>::from(&b"first\0second\0"[..]);
        let first = RcCStr::from_shared_buf(backing.clone(), 0, 5);
        let second = RcCStr::from_shared_buf(backing, 6, 6);
        for local in [
            RcSlice::from_bytes(b"first\0ignored"),
            RcSlice::from_cstr(c"first"),
        ] {
            assert!(matches!(local.buf, RcSliceBuf::LocalCStr(_)));
            assert_eq!(local.wrapping_add(2).cstr_buf(), b"rst\0");
            let mut suffix = local.clone().wrapping_add(2);
            let mut alias = local.clone();
            let mut file_view = first.to_bytes_slice();
            assert!(suffix.shares_buf(&alias));
            assert!(!alias.shares_buf(&file_view));
            suffix.mutate_in_place(&mut [&mut alias, &mut file_view], false, |bytes| {
                bytes[0] = b'R'
            });
            assert_eq!(suffix.as_bytes(), b"Rst");
            assert_eq!(alias.as_bytes(), b"fiRst");
            assert_eq!(local.as_cstr(), c"first");
            assert_eq!(file_view.as_cstr(), c"first");
            assert_eq!(second.as_cstr(), c"second");
            assert!(suffix.shares_buf(&alias));
            assert!(!alias.shares_buf(&file_view));
        }
    }

    #[test]
    fn shared_line_views_preserve_rcslice_bounds_and_copy_on_write() {
        let backing = std::sync::Arc::<[u8]>::from(&b"first\0second\0"[..]);
        let first = RcCStr::from_shared_buf(backing.clone(), 0, 5);
        let second = RcCStr::from_shared_buf(backing.clone(), 6, 6);

        assert_eq!(first.to_bytes(), b"first");
        assert_eq!(first.to_bytes_with_nul(), b"first\0");
        assert_eq!(first.slice(2).to_bytes(), b"rst");
        assert_eq!(second.as_cstr(), c"second");
        assert_eq!(first.to_bytes_slice().as_bytes(), b"first");
        assert_eq!(first.to_bytes_with_nul_slice().as_slice(), b"first\0");

        let first_slice = first.to_bytes_slice();
        let mut mutable = first_slice.clone();
        let second_slice = second.to_bytes_slice();
        assert!(first_slice.shares_buf(&mutable));
        assert!(!first_slice.shares_buf(&second_slice));

        mutable.cstr_buf_mut()[0] = b'F';
        assert_eq!(mutable.as_bytes(), b"First");
        assert_eq!(first.as_cstr(), c"first");
        assert_eq!(second.as_cstr(), c"second");

        let mut first_line = first.to_bytes_slice();
        let mut first_alias = first.to_bytes_slice().wrapping_add(1);
        let mut second_line = second.to_bytes_slice();
        first_line.mutate_in_place(&mut [&mut first_alias, &mut second_line], false, |bytes| {
            bytes[0] = b'F'
        });
        assert_eq!(first_line.as_bytes(), b"First");
        assert_eq!(first_alias.as_bytes(), b"irst");
        assert_eq!(second_line.as_bytes(), b"second");
        assert!(first_line.shares_buf(&first_alias));
        assert!(!first_line.shares_buf(&second_line));

        let mut second_line = second.to_bytes_slice();
        let mut second_alias = second.to_bytes_slice().wrapping_add(1);
        second_line.mutate_in_place(&mut [&mut second_alias], false, |bytes| bytes[0] = b'S');
        assert_eq!(second_line.as_bytes(), b"Second");
        assert_eq!(second_alias.as_bytes(), b"econd");
        assert_eq!(first.as_cstr(), c"first");

        let mut first_base = first.to_bytes_slice();
        let mut first_suffix = first.slice(2).to_bytes_slice();
        first_suffix.mutate_in_place(&mut [&mut first_base], false, |bytes| bytes[0] = b'X');
        assert_eq!(first_suffix.as_bytes(), b"Xst");
        assert_eq!(first_base.as_bytes(), b"fiXst");
        assert!(first_suffix.shares_buf(&first_base));
    }
}
