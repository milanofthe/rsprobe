use rsprobe::Heap;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::Barrier;

#[test]
fn the_peak_counts_simultaneous_allocations_on_different_threads() {
    let heap = Heap::track(System);
    let both = Barrier::new(2);
    std::thread::scope(|scope| {
        for size in [48, 96] {
            let (heap, both) = (&heap, &both);
            scope.spawn(move || {
                let layout = Layout::array::<u8>(size).unwrap();
                // SAFETY: Each worker frees its own allocation with the same layout.
                unsafe {
                    let p = heap.alloc_zeroed(layout);
                    assert!(!p.is_null());
                    both.wait();
                    heap.dealloc(p, layout);
                }
            });
        }
    });
    assert_eq!(heap.live(), 0);
    assert_eq!(heap.reset_peak(), 48 + 96);
    assert_eq!(heap.peak(), 0);
}

#[test]
fn resizing_counts_the_change_and_reset_keeps_live_allocations() {
    let heap = Heap::track(System);
    let layout = |n| Layout::array::<u8>(n).unwrap();
    // SAFETY: Only successful allocations are resized and the alignment stays the same.
    unsafe {
        let p = heap.alloc(layout(16));
        assert!(!p.is_null());
        let p = heap.realloc(p, layout(16), 64);
        assert!(!p.is_null());
        let p = heap.realloc(p, layout(64), 8);
        assert!(!p.is_null());
        assert_eq!(heap.reset_peak(), 64);
        assert_eq!(heap.peak(), 8);
        heap.dealloc(p, layout(8));
    }
    assert_eq!(heap.live(), 0);
    assert_eq!(heap.peak(), 8);
}
