//! Data-parallel scans over borrowed, editor-independent data.
//!
//! Editor state lives in thread-locals, which hold their defaults on any
//! other thread. Work run here therefore receives everything it needs
//! (option values, character tables, compiled patterns) captured on the
//! editor thread and must not call into editor subsystems. Debug builds
//! enforce this through [`debug_assert_editor_thread`]. The exception is
//! 'arabicshape', which decides where every text function ends a
//! character: workers inherit the editor thread's setting.
#![forbid(unsafe_code)]

use std::cell::Cell;
use std::ops::Range;
use std::thread;

const MAX_WORKERS: usize = 8;
const FALLBACK_WORKERS: usize = 4;

thread_local! {
    static IS_WORKER: Cell<bool> = const { Cell::new(false) };
}

/// Asserts, in debug builds, that the caller is not a worker thread.
///
/// Editor state accessors call this so that a worker reading editor
/// state fails loudly instead of silently seeing default values.
#[inline]
#[track_caller]
pub(crate) fn debug_assert_editor_thread() {
    debug_assert!(
        !IS_WORKER.get(),
        "editor state accessed from a parallel worker"
    );
}

/// Length of each contiguous group when splitting `len` items across
/// the available workers.
fn group_len(len: usize) -> usize {
    let workers = thread::available_parallelism()
        .map_or(FALLBACK_WORKERS, |n| n.get().min(MAX_WORKERS))
        .min(len)
        .max(1);
    len.div_ceil(workers).max(1)
}

fn run<G: Send, R: Send>(
    groups: impl ExactSizeIterator<Item = G>,
    f: impl Fn(G) -> R + Sync,
) -> Vec<R> {
    if groups.len() <= 1 {
        return groups.map(f).collect();
    }
    let f = &f;
    let arshape = crate::arabic::arshape_enabled();
    thread::scope(|s| {
        let handles: Vec<_> = groups
            .map(|group| {
                s.spawn(move || {
                    IS_WORKER.set(true);
                    crate::arabic::set_worker_arshape(arshape);
                    f(group)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().unwrap_or_else(|p| std::panic::resume_unwind(p)))
            .collect()
    })
}

/// Splits `0..len` into at most one contiguous range per worker and
/// applies `f` to each range on its own thread.
///
/// Results are returned in range order. A panic in `f` resumes on the
/// calling thread after every worker has finished.
pub(crate) fn map_ranges<R: Send>(len: usize, f: impl Fn(Range<usize>) -> R + Sync) -> Vec<R> {
    let group = group_len(len);
    run(
        (0..len)
            .step_by(group)
            .map(|start| start..(start + group).min(len)),
        f,
    )
}

/// Like [`map_ranges`], over contiguous groups of `items`.
pub(crate) fn map_chunks<'a, T: Sync, R: Send>(
    items: &'a [T],
    f: impl Fn(&'a [T]) -> R + Sync,
) -> Vec<R> {
    let f = &f;
    map_ranges(items.len(), move |range| f(&items[range]))
}

/// Like [`map_chunks`], with exclusive access to each group.
pub(crate) fn map_chunks_mut<T: Send, R: Send>(
    items: &mut [T],
    f: impl Fn(&mut [T]) -> R + Sync,
) -> Vec<R> {
    let group = group_len(items.len());
    run(items.chunks_mut(group), f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_cover_input_in_order() {
        for len in [0, 1, 7, 8, 9, 100, 1001] {
            let ranges = map_ranges(len, |r| r);
            assert_eq!(ranges.iter().map(|r| r.start).min().unwrap_or(0), 0);
            assert!(ranges.windows(2).all(|w| w[0].end == w[1].start));
            assert_eq!(ranges.last().map_or(0, |r| r.end), len);
            assert!(ranges.iter().all(|r| !r.is_empty()));
        }
    }

    #[test]
    fn mut_groups_are_disjoint_and_ordered() {
        let mut items: Vec<usize> = (0..1000).collect();
        let sums = map_chunks_mut(&mut items, |group| {
            for v in group.iter_mut() {
                *v *= 2;
            }
            group.iter().sum::<usize>()
        });
        assert_eq!(sums.iter().sum::<usize>(), 999 * 1000);
        assert_eq!(items, (0..1000).map(|v| v * 2).collect::<Vec<_>>());
    }

    #[test]
    fn workers_are_marked_and_editor_thread_is_not() {
        debug_assert_editor_thread();
        let items: Vec<u8> = vec![0; 64];
        let marks = map_chunks(&items, |_| IS_WORKER.get());
        if marks.len() > 1 {
            assert!(marks.iter().all(|&m| m));
        }
        assert!(!IS_WORKER.get());
    }

    #[test]
    fn workers_combine_arabic_as_the_editor_thread_does() {
        use crate::option_vars::opt_vars;
        // U+0644 ARABIC LETTER LAM, U+0627 ARABIC LETTER ALEF
        let lam_alef = "\u{644}\u{627}".as_bytes();
        let items: Vec<u8> = vec![0; 64];
        for (arshape, tbidi, chars) in [(true, false, 1), (false, false, 2), (true, true, 2)] {
            opt_vars().p_arshape.set(arshape);
            opt_vars().p_tbidi.set(tbidi);
            assert_eq!(crate::mbyte::cluster_indices(lam_alef).count(), chars);
            let counts = map_chunks(&items, |_| crate::mbyte::cluster_indices(lam_alef).count());
            assert!(counts.iter().all(|&n| n == chars));
        }
    }

    #[test]
    fn worker_panic_resumes_on_caller() {
        let items: Vec<usize> = (0..64).collect();
        let res = std::panic::catch_unwind(|| {
            map_chunks(&items, |group| {
                assert!(!group.contains(&63), "worker failed");
                group.len()
            })
        });
        let payload = res.unwrap_err();
        assert_eq!(payload.downcast_ref::<&str>(), Some(&"worker failed"));
    }
}
