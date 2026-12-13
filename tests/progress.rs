//! Progress events of a site pass at most once an interval, under a clock
//! the test sets: a binary of its own, since the clock is a process global.
#![cfg(feature = "on")]

use rsprobe::{progress, Buffer, Context};
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};

static TIME: AtomicU64 = AtomicU64::new(0);

fn step(ms: u64, done: u64) {
    TIME.store(ms * 1_000_000, SeqCst);
    progress!(done, 10);
}

#[test]
fn a_site_reports_once_an_interval_and_the_end_of_a_run_it_reported() {
    let buffer = Buffer::default();
    let ctx = Context::builder()
        .clock(|| TIME.load(SeqCst))
        .sink(buffer.clone())
        .build();
    let _on = ctx.enter();
    step(200, 1);
    step(1000, 2);
    step(1500, 3);
    step(2100, 4);
    step(2600, 5);
    step(2700, 10);
    step(2800, 5);
    step(2900, 10);
    step(9000, 1);
    step(9050, 10);
    let mut seen = Vec::new();
    buffer.drain(|e, _| seen.push((e.time / 1_000_000, e.kind.to_string())));
    let expected = [(1500, "3/10"), (2600, "5/10"), (2700, "10/10")];
    assert_eq!(
        seen,
        expected.map(|(t, s)| (t, s.to_string())),
        "a long run passes once a second after its first second and at its end, short runs never"
    );
    let formatted = AtomicU64::new(0);
    let residual = |k: u64, ms: u64| {
        TIME.store(ms * 1_000_000, SeqCst);
        progress!(k, 0; "residual {}", {
            formatted.fetch_add(1, SeqCst);
            1.0 / k as f64
        });
    };
    residual(1, 10000);
    residual(2, 10100);
    residual(4, 11000);
    residual(1, 13000);
    residual(2, 13900);
    residual(3, 14000);
    let mut seen = Vec::new();
    buffer.drain(|e, _| seen.push(e.kind.to_string()));
    assert_eq!(seen, ["4 residual 0.25", "3 residual 0.3333333333333333"]);
    assert_eq!(
        formatted.load(SeqCst),
        2,
        "the text is formatted only for an event that passes"
    );
}

#[test]
fn loops_without_a_total_on_two_threads_are_two_runs() {
    use rsprobe::current;
    static CLOCK: AtomicU64 = AtomicU64::new(0);
    let buffer = Buffer::default();
    let ctx = Context::builder()
        .clock(|| CLOCK.load(SeqCst))
        .sink(buffer.clone())
        .build();
    let _on = ctx.enter();
    let h = current();
    let count = |k: u64| progress!(k, 0; "iteration");
    let worker = |k: u64| {
        std::thread::spawn(move || {
            let _g = h.enter();
            count(k)
        })
        .join()
        .unwrap()
    };
    count(50);
    CLOCK.store(900_000_000, SeqCst);
    worker(1);
    CLOCK.store(1_500_000_000, SeqCst);
    count(60);
    let mut seen = Vec::new();
    buffer.drain(|e, _| seen.push(e.kind.to_string()));
    assert_eq!(
        seen,
        ["60 iteration"],
        "the worker's lower count does not restart the run of this thread"
    );
}

#[test]
fn threads_of_one_run_read_the_clock_in_the_order_they_pace() {
    use rsprobe::current;
    use std::cell::Cell;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};
    static CLOCK: AtomicU64 = AtomicU64::new(0);
    static READ: AtomicBool = AtomicBool::new(false);
    static OTHER_DONE: AtomicBool = AtomicBool::new(false);
    thread_local!(static HOLD: Cell<bool> = const { Cell::new(false) });
    fn held_clock() -> u64 {
        let t = CLOCK.load(SeqCst);
        if HOLD.with(|h| h.replace(false)) {
            READ.store(true, SeqCst);
            let end = Instant::now() + Duration::from_millis(200);
            while !OTHER_DONE.load(SeqCst) && Instant::now() < end {
                std::thread::yield_now();
            }
        }
        t
    }
    fn report_from_one_site(done: u64) {
        progress!(done, 10);
    }
    let buffer = Buffer::default();
    let ctx = Context::builder()
        .clock(held_clock)
        .progress_interval(0)
        .sink(buffer.clone())
        .build();
    let _on = ctx.enter();
    let h = current();
    let other = std::thread::spawn(move || {
        let _g = h.enter();
        while !READ.load(SeqCst) {
            std::thread::yield_now();
        }
        CLOCK.store(2_000_000, SeqCst);
        report_from_one_site(2);
        OTHER_DONE.store(true, SeqCst);
    });
    CLOCK.store(1_000_000, SeqCst);
    HOLD.with(|h| h.set(true));
    report_from_one_site(1);
    other.join().unwrap();
    let mut seen = Vec::new();
    buffer.drain(|e, _| seen.push(e.kind.to_string()));
    seen.sort();
    assert_eq!(seen, ["1/10", "2/10"]);
}

const THREADS: usize = 8;
const CALLS_PER_THREAD_AND_STEP: u64 = 100;
const INTERVAL_NS: u64 = 1_000;
const INTERVALS: u64 = 5;

fn half_interval_steps_on_threads(
    clock: &AtomicU64,
    from_ns: u64,
    steps: u64,
    report: impl Fn(u64) + Sync,
) {
    let h = rsprobe::current();
    let step = std::sync::Barrier::new(THREADS + 1);
    std::thread::scope(|s| {
        for _ in 0..THREADS {
            s.spawn(|| {
                let _g = h.enter();
                let mut done = 0;
                for _ in 0..steps {
                    step.wait();
                    for _ in 0..CALLS_PER_THREAD_AND_STEP {
                        done += 1;
                        report(done);
                    }
                    step.wait();
                }
            });
        }
        for k in 0..steps {
            clock.store(from_ns + k * INTERVAL_NS / 2, SeqCst);
            step.wait();
            step.wait();
        }
    });
}

fn times_and_texts(buffer: &Buffer) -> Vec<(u64, String)> {
    let mut seen = Vec::new();
    buffer.drain(|e, _| seen.push((e.time, e.kind.to_string())));
    seen
}

#[test]
fn threads_calling_a_site_with_a_total_share_a_run_that_passes_once_an_interval() {
    static CLOCK: AtomicU64 = AtomicU64::new(0);
    let buffer = Buffer::default();
    let ctx = Context::builder()
        .clock(|| CLOCK.load(SeqCst))
        .progress_interval(INTERVAL_NS)
        .sink(buffer.clone())
        .build();
    let _on = ctx.enter();
    let total = CALLS_PER_THREAD_AND_STEP * (2 * INTERVALS + 1) + 1;
    let report = |done: u64| progress!(done, total);
    half_interval_steps_on_threads(&CLOCK, 0, 2 * INTERVALS + 1, report);
    report(total);
    let end = INTERVALS * INTERVAL_NS;
    half_interval_steps_on_threads(&CLOCK, end + INTERVAL_NS / 2, 1, report);
    report(total);
    let seen = times_and_texts(&buffer);
    let times: Vec<u64> = seen.iter().map(|e| e.0).collect();
    let mut expected: Vec<u64> = (1..=INTERVALS).map(|k| k * INTERVAL_NS).collect();
    expected.push(end);
    assert_eq!(
        times, expected,
        "one event an interval over all threads and the end of the run; a second run shorter than the interval reports nothing"
    );
    assert_eq!(seen.last().unwrap().1, format!("{total}/{total}"));
}

#[test]
fn threads_calling_a_site_without_a_total_pass_once_an_interval_each() {
    static CLOCK: AtomicU64 = AtomicU64::new(0);
    let buffer = Buffer::default();
    let ctx = Context::builder()
        .clock(|| CLOCK.load(SeqCst))
        .progress_interval(INTERVAL_NS)
        .sink(buffer.clone())
        .build();
    let _on = ctx.enter();
    half_interval_steps_on_threads(&CLOCK, 0, 2 * INTERVALS + 1, |done| progress!(done, 0));
    let mut times: Vec<u64> = times_and_texts(&buffer).iter().map(|e| e.0).collect();
    times.sort();
    let each_thread = (1..=INTERVALS).map(|k| k * INTERVAL_NS);
    let expected: Vec<u64> = each_thread
        .flat_map(|t| std::iter::repeat_n(t, THREADS))
        .collect();
    assert_eq!(times, expected, "each thread has a run of its own");
}

#[test]
fn progress_stays_usable_after_the_clock_panicked_under_the_site_lock() {
    thread_local!(static PANICS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    fn clock_that_panics_when_told() -> u64 {
        assert!(!PANICS.get(), "the clock was told to panic");
        0
    }
    let buffer = Buffer::default();
    let ctx = Context::builder()
        .clock(clock_that_panics_when_told)
        .progress_interval(0)
        .sink(buffer.clone())
        .build();
    let _on = ctx.enter();
    PANICS.set(true);
    let panicked = std::panic::catch_unwind(|| progress!(1, 2)).is_err();
    PANICS.set(false);
    assert!(panicked);
    progress!(2, 2);
    let mut seen = Vec::new();
    buffer.drain(|e, _| seen.push(e.kind.to_string()));
    assert_eq!(seen, ["2/2"]);
}

#[test]
fn the_units_of_progress_may_come_from_code_that_records() {
    let buffer = Buffer::default();
    let ctx = Context::builder()
        .progress_interval(0)
        .sink(buffer.clone())
        .build();
    let _on = ctx.enter();
    let counted = || {
        rsprobe::add!("counted", 1);
        1
    };
    progress!(counted(), 1);
    let mut seen = Vec::new();
    buffer.drain(|e, _| seen.push(e.kind.to_string()));
    assert_eq!(seen, ["1/1"]);
}
