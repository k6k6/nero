//! Tree-sitter's unsized allocation ABI uses native allocator bookkeeping.

use super::ffi::{ts_native_calloc, ts_native_free, ts_native_malloc, ts_native_realloc};
use std::ffi::c_void;
use std::ptr::NonNull;

#[inline]
fn retry_allocation(
    mut allocate: impl FnMut() -> Option<NonNull<c_void>>,
    reclaim: impl FnOnce(),
) -> Option<NonNull<c_void>> {
    allocate().or_else(|| {
        reclaim();
        allocate()
    })
}

#[inline]
fn required_allocation(allocate: impl FnMut() -> Option<NonNull<c_void>>) -> NonNull<c_void> {
    retry_allocation(allocate, crate::memory::try_to_free_memory)
        .unwrap_or_else(|| crate::memory::out_of_memory_exit())
}

pub(super) unsafe extern "C" fn malloc(size: usize) -> *mut c_void {
    required_allocation(|| NonNull::new(unsafe { ts_native_malloc(size.max(1)) })).as_ptr()
}

pub(super) unsafe extern "C" fn calloc(count: usize, size: usize) -> *mut c_void {
    let (count, size) = if count != 0 && size != 0 {
        (count, size)
    } else {
        (1, 1)
    };
    required_allocation(|| {
        count.checked_mul(size)?;
        NonNull::new(unsafe { ts_native_calloc(count, size) })
    })
    .as_ptr()
}

pub(super) unsafe extern "C" fn realloc(ptr: *mut c_void, size: usize) -> *mut c_void {
    required_allocation(|| NonNull::new(unsafe { ts_native_realloc(ptr, size.max(1)) })).as_ptr()
}

pub(super) unsafe extern "C" fn free(ptr: *mut c_void) {
    unsafe { ts_native_free(ptr) };
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Allocation(*mut c_void);

    impl Drop for Allocation {
        fn drop(&mut self) {
            unsafe { free(self.0) };
        }
    }

    #[test]
    fn treesitter_allocations_keep_native_ownership() {
        let before = crate::alloc_count::allocations();
        unsafe {
            let one = Allocation(malloc(0));
            assert!(!one.0.is_null());
            one.0.cast::<u8>().write(0x5a);

            let mut data = Allocation(calloc(3, 21));
            assert!(!data.0.is_null());
            assert_eq!(data.0 as usize % align_of::<u64>(), 0);
            assert!(
                std::slice::from_raw_parts(data.0.cast::<u8>(), 63)
                    .iter()
                    .all(|byte| *byte == 0)
            );
            data.0.cast::<u8>().write_bytes(0xa5, 63);
            data.0 = realloc(data.0, 129);
            assert!(
                std::slice::from_raw_parts(data.0.cast::<u8>(), 63)
                    .iter()
                    .all(|byte| *byte == 0xa5)
            );
            data.0.cast::<u8>().add(63).write_bytes(0x7e, 66);
            data.0 = realloc(data.0, 17);
            assert!(
                std::slice::from_raw_parts(data.0.cast::<u8>(), 17)
                    .iter()
                    .all(|byte| *byte == 0xa5)
            );

            let empty = Allocation(calloc(0, usize::MAX));
            assert!(!empty.0.is_null());
            assert_eq!(empty.0.cast::<u8>().read(), 0);
            let resized_null = Allocation(realloc(std::ptr::null_mut(), 0));
            assert!(!resized_null.0.is_null());
            free(std::ptr::null_mut());
        }
        assert_eq!(
            crate::alloc_count::allocations() - before,
            0,
            "foreign buffers must not allocate Rust layout bookkeeping"
        );
    }

    #[test]
    fn treesitter_allocation_retry_is_bounded() {
        let data = Allocation(unsafe { malloc(1) });
        unsafe { data.0.cast::<u8>().write(0xa5) };
        for failures in 0..=2 {
            let attempts = std::cell::Cell::new(0);
            let reclaims = std::cell::Cell::new(0);
            let result = retry_allocation(
                || {
                    attempts.set(attempts.get() + 1);
                    (attempts.get() > failures).then(|| NonNull::new(data.0).unwrap())
                },
                || {
                    assert_eq!(attempts.get(), 1);
                    assert_eq!(unsafe { data.0.cast::<u8>().read() }, 0xa5);
                    reclaims.set(reclaims.get() + 1);
                },
            );
            assert_eq!(result.is_some(), failures < 2);
            assert_eq!(attempts.get(), (failures + 1).min(2));
            assert_eq!(reclaims.get(), usize::from(failures > 0));
            assert_eq!(unsafe { data.0.cast::<u8>().read() }, 0xa5);
        }
    }
}
