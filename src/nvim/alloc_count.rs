//! Counts each thread's heap allocations in unit tests, so that a test can
//! check that an operation does not allocate per item.
#![allow(unsafe_code)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
    static BALANCE: Cell<isize> = const { Cell::new(0) };
}

/// The system allocator, counting allocations and reallocations.
struct CountingAllocator;

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn count() {
    // A const-initialized `Cell` has no destructor, so updating it neither
    // allocates nor fails while the thread exits.
    let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
}

/// Returns the number of allocations and reallocations the current thread
/// has made.
pub(crate) fn allocations() -> usize {
    ALLOCATIONS.with(Cell::get)
}

/// Successful allocations minus deallocations on this thread. Compare changes
/// only for storage allocated and freed by the same thread.
pub(crate) fn allocation_balance() -> isize {
    BALANCE.with(Cell::get)
}

fn adjust_balance(delta: isize) {
    let _ = BALANCE.try_with(|n| n.set(n.get() + delta));
}

// SAFETY: Every method passes its arguments unchanged to `System`, which
// meets the `GlobalAlloc` contract.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: The caller meets `alloc`'s requirements.
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            adjust_balance(1);
        }
        pointer
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count();
        // SAFETY: The caller meets `alloc_zeroed`'s requirements.
        let pointer = unsafe { System.alloc_zeroed(layout) };
        if !pointer.is_null() {
            adjust_balance(1);
        }
        pointer
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        count();
        // SAFETY: `System` allocated `ptr` with `layout`, and the caller
        // meets `realloc`'s other requirements.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `System` allocated `ptr` with `layout`.
        unsafe { System.dealloc(ptr, layout) }
        adjust_balance(-1);
    }
}
