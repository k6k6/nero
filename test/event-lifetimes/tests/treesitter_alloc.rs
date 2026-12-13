//! Exercise the production Tree-sitter adapter with a controlled allocation family.

#[path = "../../../src/nvim/alloc_count.rs"]
#[allow(
    dead_code,
    reason = "The standalone driver only needs the total allocation counter."
)]
mod alloc_count;
#[path = "../../../src/nvim/lua/treesitter_alloc.rs"]
mod treesitter_alloc;

mod memory {
    use std::cell::RefCell;

    thread_local! {
        static RECLAIM: RefCell<Option<Box<dyn FnOnce()>>> = const { RefCell::new(None) };
    }

    pub(super) fn on_reclaim(callback: impl FnOnce() + 'static) {
        RECLAIM.with_borrow_mut(|reclaim| assert!(reclaim.replace(Box::new(callback)).is_none()));
    }

    pub(crate) fn try_to_free_memory() {
        let reclaim = RECLAIM
            .with_borrow_mut(Option::take)
            .expect("unexpected native allocation failure");
        reclaim();
    }

    pub(crate) fn out_of_memory_exit() -> ! {
        panic!("unexpected fatal allocation failure");
    }
}

mod ffi {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::{Cell, RefCell};
    use std::ffi::c_void;

    #[derive(Clone, Copy)]
    struct Allocation {
        ptr: *mut u8,
        layout: Layout,
    }

    thread_local! {
        static LIVE: RefCell<[Option<Allocation>; 16]> = const { RefCell::new([None; 16]) };
        static FAIL_NEXT_REALLOCATION: Cell<bool> = const { Cell::new(false) };
    }

    fn allocate(size: usize, zeroed: bool) -> *mut c_void {
        assert!(size > 0, "the adapter must normalize empty requests");
        let Ok(layout) = Layout::from_size_align(size, 16) else {
            return std::ptr::null_mut();
        };
        let ptr = unsafe {
            if zeroed {
                System.alloc_zeroed(layout)
            } else {
                System.alloc(layout)
            }
        };
        if !ptr.is_null() {
            LIVE.with_borrow_mut(|live| {
                let slot = live.iter_mut().find(|slot| slot.is_none()).unwrap();
                *slot = Some(Allocation { ptr, layout });
            });
        }
        ptr.cast()
    }

    pub(super) unsafe fn ts_native_malloc(size: usize) -> *mut c_void {
        allocate(size, false)
    }

    pub(super) unsafe fn ts_native_calloc(count: usize, size: usize) -> *mut c_void {
        assert!(count > 0 && size > 0);
        count
            .checked_mul(size)
            .map_or(std::ptr::null_mut(), |bytes| allocate(bytes, true))
    }

    pub(super) unsafe fn ts_native_realloc(ptr: *mut c_void, size: usize) -> *mut c_void {
        assert!(size > 0);
        if ptr.is_null() {
            return allocate(size, false);
        }
        LIVE.with_borrow_mut(|live| {
            let allocation = live
                .iter_mut()
                .flatten()
                .find(|allocation| allocation.ptr == ptr.cast())
                .expect("reallocation must retain its native allocation identity");
            if FAIL_NEXT_REALLOCATION.replace(false) {
                return std::ptr::null_mut();
            }
            let Ok(layout) = Layout::from_size_align(size, allocation.layout.align()) else {
                return std::ptr::null_mut();
            };
            let resized = unsafe { System.realloc(allocation.ptr, allocation.layout, size) };
            if !resized.is_null() {
                *allocation = Allocation {
                    ptr: resized,
                    layout,
                };
            }
            resized.cast()
        })
    }

    pub(super) unsafe fn ts_native_free(ptr: *mut c_void) {
        if ptr.is_null() {
            return;
        }
        let allocation = LIVE.with_borrow_mut(|live| {
            live.iter_mut()
                .find(|slot| slot.is_some_and(|allocation| allocation.ptr == ptr.cast()))
                .expect("native allocation must be freed exactly once")
                .take()
                .unwrap()
        });
        unsafe { System.dealloc(allocation.ptr, allocation.layout) };
    }

    #[test]
    fn treesitter_allocations_release_native_storage() {
        unsafe {
            let ptr = super::treesitter_alloc::malloc(31);
            let ptr = super::treesitter_alloc::realloc(ptr, 127);
            super::treesitter_alloc::free(ptr);
        }
        LIVE.with_borrow(|live| assert!(live.iter().all(Option::is_none)));
    }

    #[test]
    fn treesitter_reallocation_failure_preserves_storage_during_reclaim() {
        let reclaimed = std::rc::Rc::new(Cell::new(false));
        let observed = reclaimed.clone();
        unsafe {
            let ptr = super::treesitter_alloc::malloc(31);
            ptr.cast::<u8>().write_bytes(0x5a, 31);
            FAIL_NEXT_REALLOCATION.set(true);
            super::memory::on_reclaim(move || {
                assert!(
                    std::slice::from_raw_parts(ptr.cast::<u8>(), 31)
                        .iter()
                        .all(|byte| *byte == 0x5a)
                );
                let transient = super::treesitter_alloc::calloc(2, 17);
                super::treesitter_alloc::free(transient);
                observed.set(true);
            });
            let resized = super::treesitter_alloc::realloc(ptr, 127);
            assert!(reclaimed.get());
            assert!(!FAIL_NEXT_REALLOCATION.get());
            assert!(
                std::slice::from_raw_parts(resized.cast::<u8>(), 31)
                    .iter()
                    .all(|byte| *byte == 0x5a)
            );
            super::treesitter_alloc::free(resized);
        }
        LIVE.with_borrow(|live| assert!(live.iter().all(Option::is_none)));
    }
}
