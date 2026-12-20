//! The counting allocator and this thread's counters.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

/// A global allocator that adds to this thread's counters and forwards:
/// `bytes` and `allocs` on an allocation, `freed` on a free. A reallocation
/// counts as an allocation of the new size and a free of the old one; a failed
/// call counts nothing. The counters are const-initialised thread-local cells
/// without a destructor, so the wrapper neither allocates nor locks and counts
/// during thread start and teardown too. Without the feature `alloc` it only
/// forwards.
///
/// `peak` of a scope: the largest value of this thread's live bytes (`bytes`
/// minus `freed`) after an allocation inside the scope, minus their value at
/// entry; zero where nothing allocated beyond the entry level. A scope's peak
/// includes those of the scopes inside it, which are relative to their own
/// entry. A node keeps the maximum over its calls and threads: the peaks of
/// threads running at once are not added. Memory freed on another thread
/// lowers the live bytes of that one. The wrapper keeps the high-water mark
/// with a compare and a conditional store per allocation.
///
/// Installed by the final binary:
///
/// ```
/// #[global_allocator]
/// static A: rsprobe::Alloc = rsprobe::Alloc::new();
/// ```
pub struct Alloc<A = System, const TRACK: bool = false> {
    inner: A,
    live: AtomicUsize,
    peak: AtomicUsize,
}

/// An allocator that also tracks outstanding requested bytes across threads.
/// It counts independently of the `alloc` feature, including allocations made
/// outside scopes. It adds shared atomic operations, so use it for measurements.
/// A scope's thread-local peak retains its usual meaning.
///
/// ```
/// #[global_allocator]
/// static A: rsprobe::Heap = rsprobe::Heap::track(std::alloc::System);
/// ```
pub type Heap<A = System> = Alloc<A, true>;

impl<A> Heap<A> {
    /// Track all allocations through `inner`.
    pub const fn track(inner: A) -> Self {
        Self::from_inner(inner)
    }

    /// Bytes still allocated through this instance.
    pub fn live(&self) -> usize {
        self.live.load(Relaxed)
    }

    /// Largest live byte count since the last reset.
    pub fn peak(&self) -> usize {
        self.peak.load(Relaxed)
    }

    /// Restart at the live byte count and return the previous peak.
    /// Call between phases with workers idle for an exact boundary.
    pub fn reset_peak(&self) -> usize {
        self.peak.swap(self.live(), Relaxed)
    }
}

impl Alloc {
    /// Counts and forwards to [`System`].
    pub const fn new() -> Alloc {
        Self::wrap(System)
    }
}

impl Default for Alloc {
    fn default() -> Alloc {
        Alloc::new()
    }
}

impl<A> Alloc<A> {
    /// Counts and forwards to `inner`.
    pub const fn wrap(inner: A) -> Alloc<A> {
        Self::from_inner(inner)
    }
}

pub(crate) const COUNTERS: usize = if cfg!(feature = "alloc") { 4 } else { 0 };

thread_local! {
    static COUNTS: [Cell<u64>; COUNTERS] = const { [const { Cell::new(0) }; COUNTERS] };
}

#[inline]
fn count(add: [u64; 3]) {
    if cfg!(feature = "alloc") {
        let _ = COUNTS.try_with(|c| {
            for (c, v) in c.iter().zip(add) {
                c.set(c.get().wrapping_add(v));
            }
            if let ([b, _, f, high], true) = (c.as_slice(), add[0] > 0) {
                let live = b.get().wrapping_sub(f.get());
                if live as i64 > high.get() as i64 {
                    high.set(live);
                }
            }
        });
    }
}

#[inline]
fn on_counts(f: impl FnOnce(&[Cell<u64>; COUNTERS]) -> [u64; COUNTERS]) -> [u64; COUNTERS] {
    match cfg!(feature = "alloc") {
        true => COUNTS.try_with(f).unwrap_or([0; COUNTERS]),
        false => [0; COUNTERS],
    }
}

#[inline]
pub(crate) fn counts() -> [u64; COUNTERS] {
    on_counts(|c| c.each_ref().map(Cell::get))
}

#[inline]
pub(crate) fn open() -> [u64; COUNTERS] {
    on_counts(|c| {
        let at = c.each_ref().map(Cell::get);
        if let [b, _, f, high] = c.as_slice() {
            high.set(b.get().wrapping_sub(f.get()));
        }
        at
    })
}

#[inline]
pub(crate) fn close(at: &[u64; COUNTERS]) -> [u64; COUNTERS] {
    on_counts(|c| {
        let mut d = c.each_ref().map(Cell::get);
        if let ([b, a, f, high], [b0, a0, f0, high0], [.., mark]) =
            (&mut d[..], &at[..], c.as_slice())
        {
            let peak_live = *high as i64;
            let start_live = b0.wrapping_sub(*f0) as i64;
            mark.set(peak_live.max(*high0 as i64) as u64);
            *high = peak_live.saturating_sub(start_live).max(0) as u64;
            *b = b.wrapping_sub(*b0);
            *a = a.wrapping_sub(*a0);
            *f = f.wrapping_sub(*f0);
        }
        d
    })
}

pub(crate) fn uncounted<T>(f: impl FnOnce() -> T) -> T {
    struct Restore([u64; COUNTERS]);
    impl Drop for Restore {
        fn drop(&mut self) {
            if cfg!(feature = "alloc") {
                let _ = COUNTS.try_with(|c| c.iter().zip(self.0).for_each(|(c, v)| c.set(v)));
            }
        }
    }
    let _restore = Restore(counts());
    f()
}

impl<A, const TRACK: bool> Alloc<A, TRACK> {
    const fn from_inner(inner: A) -> Self {
        Self {
            inner,
            live: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
        }
    }

    #[inline]
    fn change(&self, added: usize, freed: usize) {
        count([added as u64, u64::from(added != 0), freed as u64]);
        if TRACK {
            if added > freed {
                let delta = added - freed;
                let live = self.live.fetch_add(delta, Relaxed).wrapping_add(delta);
                if live > self.peak.load(Relaxed) {
                    self.peak.fetch_max(live, Relaxed);
                }
            } else if freed > added {
                self.live.fetch_sub(freed - added, Relaxed);
            }
        }
    }
}

unsafe impl<A: GlobalAlloc, const TRACK: bool> GlobalAlloc for Alloc<A, TRACK> {
    #[inline]
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = self.inner.alloc(l);
        if !p.is_null() {
            self.change(l.size(), 0);
        }
        p
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        let p = self.inner.alloc_zeroed(l);
        if !p.is_null() {
            self.change(l.size(), 0);
        }
        p
    }

    #[inline]
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        self.inner.dealloc(p, l);
        self.change(0, l.size());
    }

    #[inline]
    unsafe fn realloc(&self, p: *mut u8, l: Layout, size: usize) -> *mut u8 {
        let q = self.inner.realloc(p, l, size);
        if !q.is_null() {
            self.change(size, l.size());
        }
        q
    }
}
