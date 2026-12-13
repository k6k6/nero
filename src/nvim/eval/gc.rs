#![deny(unsafe_code)]

//! Garbage collection registries for dicts and lists (`src/nvim/eval/gc.c`).

use crate::eval::typval::{DictId, ListId, TvDict, TvList};

const FIRST_PAGE_LEN: usize = 64;

// Growth keeps early live entries in place; shrinking releases trailing pages
// without allocating replacement storage beside a large discarded value.
struct GcRegistry<T> {
    pages: [Vec<T>; usize::BITS as usize],
    len: usize,
}

impl<T> GcRegistry<T> {
    const fn new() -> Self {
        Self {
            pages: [const { Vec::new() }; usize::BITS as usize],
            len: 0,
        }
    }

    fn position(index: usize) -> (usize, usize) {
        let shifted = index
            .checked_add(FIRST_PAGE_LEN)
            .expect("GC registry is too large");
        let bit = shifted.ilog2();
        (
            (bit - FIRST_PAGE_LEN.ilog2()) as usize,
            shifted - (1 << bit),
        )
    }

    fn len(&self) -> usize {
        self.len
    }

    fn get(&self, index: usize) -> Option<&T> {
        if index >= self.len {
            return None;
        }
        let (page, offset) = Self::position(index);
        Some(&self.pages[page][offset])
    }

    fn last(&self) -> Option<&T> {
        self.len.checked_sub(1).and_then(|index| self.get(index))
    }

    fn push(&mut self, value: T) {
        let (page, offset) = Self::position(self.len);
        if offset == 0 {
            self.pages[page] = Vec::with_capacity(FIRST_PAGE_LEN << page);
        }
        self.pages[page].push(value);
        self.len += 1;
    }

    fn swap_remove(&mut self, index: usize) -> T {
        assert!(index < self.len);
        self.len -= 1;
        let (last_page, _) = Self::position(self.len);
        let last = self.pages[last_page].pop().unwrap();
        if self.pages[last_page].is_empty() {
            self.pages[last_page] = Vec::new();
        }
        if index == self.len {
            return last;
        }
        let (page, offset) = Self::position(index);
        std::mem::replace(&mut self.pages[page][offset], last)
    }
}

impl<T> std::ops::Index<usize> for GcRegistry<T> {
    type Output = T;

    fn index(&self, index: usize) -> &Self::Output {
        self.get(index).expect("GC index out of bounds")
    }
}

struct GcModuleState {
    gc_dicts: std::cell::RefCell<GcRegistry<DictId>>,
    gc_lists: std::cell::RefCell<GcRegistry<ListId>>,
}

impl GcModuleState {
    const fn new() -> Self {
        Self {
            gc_dicts: std::cell::RefCell::new(GcRegistry::new()),
            gc_lists: std::cell::RefCell::new(GcRegistry::new()),
        }
    }
}

std::thread_local! {
    static GC_STATE: GcModuleState = const { GcModuleState::new() };
}

#[inline]
pub fn gc_register_dict(d: &TvDict) {
    GC_STATE.with(|st| {
        let mut dicts = st.gc_dicts.borrow_mut();
        let idx = dicts.len();
        dicts.push(DictId::from(d));
        d.dv_gc_idx.set(Some(idx));
    });
}

#[inline]
pub fn gc_unregister_dict(idx: usize) {
    let Ok(moved_opt) = GC_STATE.try_with(|st| {
        let mut dicts = st.gc_dicts.borrow_mut();
        dicts.swap_remove(idx);
        dicts.get(idx).cloned()
    }) else {
        return;
    };
    if let Some(moved) = moved_opt {
        moved.dv_gc_idx.set(Some(idx));
    }
}

#[allow(unsafe_code)]
#[unsafe(no_mangle)]
#[allow(non_upper_case_globals)]
pub static gc_first_list: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

#[inline]
pub fn gc_register_list(l: &TvList) {
    GC_STATE.with(|st| {
        let mut lists = st.gc_lists.borrow_mut();
        let idx = lists.len();
        lists.push(ListId::from(l));
        l.lv_gc_idx.set(Some(idx));
    });
    gc_first_list.store(
        std::ptr::from_ref(l) as usize,
        std::sync::atomic::Ordering::Relaxed,
    );
}

#[inline]
pub fn gc_unregister_list(idx: usize) {
    let Ok((moved_opt, last_opt)) = GC_STATE.try_with(|st| {
        let mut lists = st.gc_lists.borrow_mut();
        lists.swap_remove(idx);
        (lists.get(idx).cloned(), lists.last().cloned())
    }) else {
        return;
    };
    if let Some(moved) = moved_opt {
        moved.lv_gc_idx.set(Some(idx));
    }

    gc_first_list.store(
        last_opt.map_or(0, |id| id.as_ptr() as usize),
        std::sync::atomic::Ordering::Relaxed,
    );
}

#[inline]
pub fn gc_dicts_len() -> usize {
    GC_STATE.with(|st| st.gc_dicts.borrow().len())
}

#[inline]
pub fn gc_dict_at(idx: usize) -> DictId {
    GC_STATE.with(|st| st.gc_dicts.borrow()[idx].clone())
}

#[inline]
pub fn gc_free_dict_at(idx: usize) {
    let id = GC_STATE.with(|st| st.gc_dicts.borrow()[idx].clone());
    crate::eval::typval::tv_dict_free_slot(&id);
}

#[inline]
pub fn gc_lists_len() -> usize {
    GC_STATE.with(|st| st.gc_lists.borrow().len())
}

#[inline]
pub fn gc_list_at(idx: usize) -> ListId {
    GC_STATE.with(|st| st.gc_lists.borrow()[idx].clone())
}

#[inline]
pub fn gc_free_list_at(idx: usize) {
    let id = GC_STATE.with(|st| st.gc_lists.borrow()[idx].clone());
    crate::eval::typval::tv_list_free_slot(&id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_page_boundaries_preserve_swap_removal_indices() {
        let mut registry = GcRegistry::new();
        let mut expected = Vec::new();
        for value in 0..1000 {
            registry.push(value);
            expected.push(value);
        }
        for index in [0, 63, 64, 191, 192, 447, 448, 991] {
            assert_eq!(registry.swap_remove(index), expected.swap_remove(index));
            assert_eq!(registry.len(), expected.len());
            assert_eq!(registry.last(), expected.last());
            for (index, value) in expected.iter().enumerate() {
                assert_eq!(registry.get(index), Some(value));
            }
        }
        while let Some(value) = expected.pop() {
            assert_eq!(registry.swap_remove(registry.len() - 1), value);
        }
        assert_eq!(registry.get(0), None);
        assert_eq!(registry.last(), None);
        registry.push(42);
        assert_eq!(registry[0], 42);
    }

    #[test]
    fn registry_growth_keeps_early_pages_and_releases_empty_pages() {
        let mut registry = GcRegistry::new();
        registry.push(0);
        let first = registry.pages[0].as_ptr();
        for value in 1..10000 {
            registry.push(value);
        }
        assert_eq!(registry.pages[0].as_ptr(), first);
        let allocations = crate::alloc_count::allocations();
        while registry.len() > 32 {
            registry.swap_remove(registry.len() - 1);
        }
        assert_eq!(crate::alloc_count::allocations(), allocations);
        assert_eq!(registry.pages[0].as_ptr(), first);
        assert!(registry.pages[1..].iter().all(|page| page.capacity() == 0));
        assert!((0..32).all(|index| registry[index] == index));
    }
}
