//! Work split between threads: what saving and loading a big game does.

/// How many threads to split `n` pieces of work between; `size` is what they
/// amount to as a number of buildings.
#[cfg(not(target_arch = "wasm32"))]
fn threads_for(n: usize, size: usize) -> usize {
    /// Starting a thread costs about what this many buildings do.
    const PER_THREAD: usize = 4096;
    std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(8)
        .min(size / PER_THREAD)
        .min(n)
}

/// `f(0..n)` in order, on several threads where there are any and the work
/// (`size`, a number of buildings or the like) is worth starting them for.
pub(crate) fn in_parallel<T: Send>(n: usize, size: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let threads = threads_for(n, size);
        if threads > 1 {
            let next = AtomicUsize::new(0);
            let work = || {
                let mut done = Vec::new();
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= n {
                        return done;
                    }
                    done.push((i, f(i)));
                }
            };
            let mut all: Vec<(usize, T)> = std::thread::scope(|scope| {
                let others: Vec<_> = (1..threads).map(|_| scope.spawn(work)).collect();
                let mut all = work();
                for other in others {
                    all.extend(other.join().expect("a helper thread panicked"));
                }
                all
            });
            all.sort_unstable_by_key(|(i, _)| *i);
            return all.into_iter().map(|(_, t)| t).collect();
        }
    }
    let _ = size;
    (0..n).map(f).collect()
}

/// `f` on each of `items` with its place, split between threads as
/// [`in_parallel`] is. The items stay where they are, which matters for big
/// ones.
pub(crate) fn each_in_parallel<T: Send>(
    items: &mut [T],
    size: usize,
    f: impl Fn(usize, &mut T) + Sync,
) {
    #[cfg(not(target_arch = "wasm32"))]
    {
        let threads = threads_for(items.len(), size);
        if threads > 1 {
            // Several parts a thread, since some items take longer.
            let part = items.len().div_ceil(threads * 8);
            let parts = std::sync::Mutex::new(items.chunks_mut(part).enumerate());
            let work = || {
                loop {
                    let next = parts.lock().unwrap_or_else(|e| e.into_inner()).next();
                    let Some((n, part_items)) = next else { return };
                    for (i, item) in part_items.iter_mut().enumerate() {
                        f(n * part + i, item);
                    }
                }
            };
            std::thread::scope(|scope| {
                for _ in 1..threads {
                    scope.spawn(work);
                }
                work();
            });
            return;
        }
    }
    let _ = size;
    for (i, item) in items.iter_mut().enumerate() {
        f(i, item);
    }
}
