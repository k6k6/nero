//! Main-thread editor globals accessed directly by LuaJIT's `ffi.C`.
//!
//! These are canonical storage, not snapshots synchronized around Lua calls: a plugin may
//! read or write them and then reenter the editor before the outer Lua call returns.
//! Rust accesses use atomics so the exported storage has interior mutability without
//! `static mut` or aliased references. Direct FFI accesses, like all editor FFI, must run
//! on the owning editor thread. Atomics do not make plugin/editor state thread-safe.

use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

/// The operations needed by lexical state guards, for either local or FFI-backed cells.
pub trait CellAccess<T: Copy> {
    fn get(&self) -> T;
    fn set(&self, value: T);

    fn replace(&self, value: T) -> T {
        let previous = self.get();
        self.set(value);
        previous
    }
}

impl<T: Copy> CellAccess<T> for Cell<T> {
    #[inline]
    fn get(&self) -> T {
        self.get()
    }

    #[inline]
    fn set(&self, value: T) {
        self.set(value);
    }
}

pub trait FfiValue: Copy + 'static {
    type Atomic: Sync + 'static;
    fn load(storage: &Self::Atomic) -> Self;
    fn store(storage: &Self::Atomic, value: Self);
}

impl FfiValue for bool {
    type Atomic = AtomicBool;

    #[inline]
    fn load(storage: &AtomicBool) -> Self {
        storage.load(Ordering::Relaxed)
    }

    #[inline]
    fn store(storage: &AtomicBool, value: Self) {
        storage.store(value, Ordering::Relaxed);
    }
}

impl FfiValue for i32 {
    type Atomic = AtomicI32;

    #[inline]
    fn load(storage: &AtomicI32) -> Self {
        storage.load(Ordering::Relaxed)
    }

    #[inline]
    fn store(storage: &AtomicI32, value: Self) {
        storage.store(value, Ordering::Relaxed);
    }
}

/// A thread-local scalar that the executable can bind to exported C storage.
///
/// Ordinary state constructors and Rust test editors remain isolated per thread. Only
/// `nvim_main` binds its own state, once and before initializing the editor or Lua.
/// Binding retains no borrow guards and the cell itself is neither `Send` nor `Sync`.
pub struct FfiCell<T: FfiValue> {
    local: Cell<T>,
    storage: Cell<Option<&'static T::Atomic>>,
    _main_thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

impl<T: FfiValue> FfiCell<T> {
    pub const fn new(value: T) -> Self {
        Self {
            local: Cell::new(value),
            storage: Cell::new(None),
            _main_thread: std::marker::PhantomData,
        }
    }

    fn bind(&self, storage: &'static T::Atomic) {
        assert!(self.storage.get().is_none(), "FFI cell already bound");
        T::store(storage, self.local.get());
        self.storage.set(Some(storage));
    }

    #[inline]
    pub fn get(&self) -> T {
        match self.storage.get() {
            Some(storage) => T::load(storage),
            None => self.local.get(),
        }
    }

    #[inline]
    pub fn set(&self, value: T) {
        match self.storage.get() {
            Some(storage) => T::store(storage, value),
            None => self.local.set(value),
        }
    }
}

impl<T: FfiValue> CellAccess<T> for FfiCell<T> {
    #[inline]
    fn get(&self) -> T {
        self.get()
    }

    #[inline]
    fn set(&self, value: T) {
        self.set(value);
    }
}

/// Upstream `SearchState` layout, independently of the safe Rust domain state.
#[repr(C)]
pub struct SearchStateFfi {
    hl_match: AtomicBool,
    match_lines: AtomicI32,
    match_endcol: AtomicI32,
    first_line: AtomicI32,
    last_line: AtomicI32,
    no_smartcase: AtomicBool,
    cmdlen: AtomicI32,
    no_hlsearch: AtomicBool,
}

#[unsafe(export_name = "Search")]
pub static SEARCH: SearchStateFfi = SearchStateFfi {
    hl_match: AtomicBool::new(false),
    match_lines: AtomicI32::new(0),
    match_endcol: AtomicI32::new(0),
    first_line: AtomicI32::new(0),
    last_line: AtomicI32::new(crate::buffer::MAXLNUM),
    no_smartcase: AtomicBool::new(false),
    cmdlen: AtomicI32::new(0),
    no_hlsearch: AtomicBool::new(false),
};

#[unsafe(export_name = "no_mapping")]
pub static NO_MAPPING: AtomicI32 = AtomicI32::new(0);
#[unsafe(export_name = "textlock")]
pub static TEXTLOCK: AtomicI32 = AtomicI32::new(0);
#[unsafe(export_name = "cmdpreview")]
pub static CMDPREVIEW: AtomicBool = AtomicBool::new(false);

pub(crate) fn bind_editor_globals() {
    static OWNER: OnceLock<std::thread::ThreadId> = OnceLock::new();
    let current = std::thread::current().id();
    assert_eq!(*OWNER.get_or_init(|| current), current);

    let search = &crate::search::search_state().search_global;
    search.hl_match.bind(&SEARCH.hl_match);
    search.match_lines.bind(&SEARCH.match_lines);
    search.match_endcol.bind(&SEARCH.match_endcol);
    search.first_line.bind(&SEARCH.first_line);
    search.last_line.bind(&SEARCH.last_line);
    search.no_smartcase.bind(&SEARCH.no_smartcase);
    search.cmdlen.bind(&SEARCH.cmdlen);
    search.no_hlsearch.bind(&SEARCH.no_hlsearch);
    let input = crate::input::input_state();
    input.no_mapping.bind(&NO_MAPPING);
    input.textlock.bind(&TEXTLOCK);
    crate::ex_getln::cmdline_state()
        .cmdpreview
        .bind(&CMDPREVIEW);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::globals::{ScopedCellDeltaGuard, ScopedCellValueGuard};

    #[test]
    fn search_layout_matches_luajit_cdef() {
        use std::mem::{align_of, offset_of, size_of};
        assert_eq!(size_of::<SearchStateFfi>(), 32);
        assert_eq!(align_of::<SearchStateFfi>(), 4);
        assert_eq!(offset_of!(SearchStateFfi, hl_match), 0);
        assert_eq!(offset_of!(SearchStateFfi, match_lines), 4);
        assert_eq!(offset_of!(SearchStateFfi, match_endcol), 8);
        assert_eq!(offset_of!(SearchStateFfi, first_line), 12);
        assert_eq!(offset_of!(SearchStateFfi, last_line), 16);
        assert_eq!(offset_of!(SearchStateFfi, no_smartcase), 20);
        assert_eq!(offset_of!(SearchStateFfi, cmdlen), 24);
        assert_eq!(offset_of!(SearchStateFfi, no_hlsearch), 28);
        assert_eq!(size_of::<AtomicBool>(), size_of::<bool>());
        assert_eq!(size_of::<AtomicI32>(), size_of::<i32>());
    }

    #[test]
    fn bound_cells_and_nested_guards_share_storage() {
        static COUNTER: AtomicI32 = AtomicI32::new(0);
        static FLAG: AtomicBool = AtomicBool::new(false);
        let counter = Box::leak(Box::new(FfiCell::new(7)));
        counter.bind(&COUNTER);
        assert_eq!(COUNTER.load(Ordering::Relaxed), 7);
        {
            let _outer = ScopedCellDeltaGuard::new(counter, 1);
            assert_eq!(COUNTER.load(Ordering::Relaxed), 8);
            {
                let _inner = ScopedCellValueGuard::new(counter, 0);
                assert_eq!(COUNTER.load(Ordering::Relaxed), 0);
                // A reentrant FFI write is visible immediately, without a sync hook.
                COUNTER.store(3, Ordering::Relaxed);
                assert_eq!(counter.get(), 3);
            }
            assert_eq!(counter.get(), 8);
        }
        assert_eq!(COUNTER.load(Ordering::Relaxed), 7);
        let flag = FfiCell::new(true);
        flag.bind(&FLAG);
        assert!(FLAG.load(Ordering::Relaxed));
        FLAG.store(false, Ordering::Relaxed);
        assert!(!flag.replace(true));
        assert!(FLAG.load(Ordering::Relaxed));
    }

    #[test]
    fn unbound_editor_state_is_thread_local() {
        let input = crate::input::InputGlobalState::new();
        input.textlock.set(42);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let other = crate::input::InputGlobalState::new();
                assert_eq!(other.textlock.get(), 0);
                other.textlock.set(19);
                assert_eq!(other.textlock.get(), 19);
            });
        });
        assert_eq!(input.textlock.get(), 42);
    }
}
