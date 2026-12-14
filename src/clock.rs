//! The one clock of every crate that runs on rsprobe: nanoseconds since the
//! first read in the process. Where a host set one ([`set_clock`]) it is the
//! host's. Otherwise it is the processor's counter where the conditions of a
//! clock hold for it ([`counter::usable`], tested once per process), else
//! `std::time::Instant`. A target without a clock and without a host clock
//! (wasm32) reads zero, so nothing that times traps there.
//!
//! The counter is calibrated against `Instant` without a wait. Reads return
//! `Instant` until the counter has advanced so far since a first paired read
//! of both clocks that the uncertainty of that pair and of a second one is
//! [`CLOCK_ERROR`](crate::CLOCK_ERROR) of the interval between them. From the
//! second pair on, reads return the counter scaled by the rate between the
//! pairs, continuing from the time of the second pair.

use std::sync::OnceLock;
use std::time::Duration;

/// A clock: nanoseconds since an arbitrary fixed origin, non-decreasing.
pub type Clock = fn() -> u64;

static HOST: OnceLock<Clock> = OnceLock::new();

/// Sets the clock [`now`] reads for the rest of the process, for a host whose
/// target has none of its own (a browser). Returns `false` when one was set
/// already, which then stays.
pub fn set_clock(clock: Clock) -> bool {
    HOST.set(clock).is_ok()
}

/// The time in ns of the host's clock where one is set, else of the
/// processor's counter or of `std::time::Instant` since the first read in the
/// process; zero on wasm32 without a host clock.
pub fn now() -> u64 {
    if let Some(host) = HOST.get() {
        return host();
    }
    if cfg!(target_arch = "wasm32") {
        return 0;
    }
    match SCALED.get() {
        Some(counter) => counter.now(),
        None => calibrating(),
    }
}

const SHIFT: u32 = 32;

/// The counter as a clock: `ns` at `ticks`, `ns_per_tick` in units of
/// 2^-[`SHIFT`] ns.
struct Scaled {
    ticks: u64,
    ns: u64,
    ns_per_tick: u64,
}

impl Scaled {
    fn now(&self) -> u64 {
        let ticks = counter::read().saturating_sub(self.ticks) as u128;
        self.ns + ((ticks * self.ns_per_tick as u128) >> SHIFT) as u64
    }
}

/// A time of a clock and the reading of a reference clock at that time,
/// within `error` of the reference.
#[derive(Clone, Copy)]
struct Pair {
    reference: u64,
    ns: u64,
    error: u64,
}

/// The time at which `clock` changes to a new value, `ns`, against
/// `reference`: the change lies between the reads of `reference` before the
/// last read of the old value and after the first read of the new one, which
/// holds whatever the resolution of `clock` (100 ns for the system clock of
/// Windows). `reference` is the middle of the two and `error` half of their
/// distance, rounded up.
fn change(reference: impl Fn() -> u64, clock: impl Fn() -> u64) -> Pair {
    let (mut before, mut old) = (reference(), clock());
    loop {
        let (middle, ns) = (reference(), clock());
        if ns != old {
            let width = reference().saturating_sub(before);
            let (reference, error) = (before + width / 2, width - width / 2);
            return Pair {
                reference,
                ns,
                error,
            };
        }
        (before, old) = (middle, ns);
    }
}

/// The narrowest of [`PAIRED_READS`](crate::PAIRED_READS) changes of the
/// system clock against the counter.
fn pair() -> Pair {
    let pairs = (0..crate::PAIRED_READS).map(|_| change(counter::read, system));
    pairs
        .min_by_key(|p| p.error)
        .expect("one paired read at least")
}

static EPOCH: OnceLock<std::time::Instant> = OnceLock::new();
static START: OnceLock<Option<Pair>> = OnceLock::new();
static SCALED: OnceLock<Scaled> = OnceLock::new();

fn system() -> u64 {
    let epoch = EPOCH.get_or_init(std::time::Instant::now);
    epoch.elapsed().as_nanos() as u64
}

/// [`now`] before the counter is calibrated, and always where it is not a
/// clock: the system clock, and the counter from the read at which the
/// calibration is exact enough.
fn calibrating() -> u64 {
    let Some(start) = *START.get_or_init(|| counter::usable().then(pair)) else {
        return system();
    };
    let exact = |ticks: u64, error: u64| ticks as f64 * crate::CLOCK_ERROR >= error as f64;
    if !exact(
        counter::read().saturating_sub(start.reference),
        2 * start.error,
    ) {
        return system();
    }
    let end = pair();
    let ticks = end.reference.saturating_sub(start.reference);
    if !exact(ticks, start.error + end.error) {
        return end.ns;
    }
    let ns = u128::from(end.ns - start.ns) << SHIFT;
    let scaled = SCALED.get_or_init(|| Scaled {
        ticks: end.reference,
        ns: end.ns,
        ns_per_tick: (ns / ticks as u128) as u64,
    });
    scaled.now()
}

/// The time-stamp counter of x86-64 under Linux and Windows.
#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "linux", target_os = "windows"),
    not(miri)
))]
mod counter {
    use std::arch::x86_64::{__cpuid, _mm_lfence, _rdtsc};

    /// Whether the counter is a clock: it is invariant, so that it runs at a
    /// constant rate in every P-, C- and T-state (CPUID 8000_0007h, EDX bit
    /// 8; a hypervisor clears the bit where a live migration could change
    /// the rate), and the operating system keeps its own clock on it, which
    /// it does only after it found the counters of all processors
    /// synchronized.
    pub(super) fn usable() -> bool {
        let invariant =
            __cpuid(0x8000_0000).eax >= 0x8000_0007 && __cpuid(0x8000_0007).edx >> 8 & 1 == 1;
        invariant && system_clock_reads_it()
    }

    /// Linux selects the clocksource `tsc` only while its check of the
    /// counters at the start of each processor and its watchdog find them
    /// synchronized and stable.
    #[cfg(target_os = "linux")]
    fn system_clock_reads_it() -> bool {
        const SOURCE: &str = "/sys/devices/system/clocksource/clocksource0/current_clocksource";
        std::fs::read_to_string(SOURCE).is_ok_and(|s| s.trim() == "tsc")
    }

    /// Windows reads the counter in user mode for `QueryPerformanceCounter`
    /// (bit 0 of `QpcBypassEnabled` in `KUSER_SHARED_DATA`, ntddk.h) only
    /// where it found it suitable; elsewhere it reads a platform timer
    /// through a system call.
    #[cfg(target_os = "windows")]
    fn system_clock_reads_it() -> bool {
        const KUSER_SHARED_DATA: usize = 0x7FFE_0000;
        const QPC_BYPASS_ENABLED: usize = 0x3C6;
        let flags = (KUSER_SHARED_DATA + QPC_BYPASS_ENABLED) as *const u8;
        // SAFETY: Windows maps KUSER_SHARED_DATA read-only at 0x7FFE0000 in
        // every user-mode process; the byte at 0x3C6 is `QpcBypassEnabled`,
        // which the kernel sets before any process starts.
        unsafe { flags.read_volatile() & 1 == 1 }
    }

    /// The counter, read after every earlier instruction has completed, as
    /// the Linux vDSO reads it.
    #[inline]
    pub(super) fn read() -> u64 {
        // SAFETY: `lfence` (SSE2) and `rdtsc` are in every x86-64 processor,
        // and both only read state.
        unsafe {
            _mm_lfence();
            _rdtsc()
        }
    }
}

/// No counter: [`now`] reads the system clock.
#[cfg(not(all(
    target_arch = "x86_64",
    any(target_os = "linux", target_os = "windows"),
    not(miri)
)))]
mod counter {
    pub(super) fn usable() -> bool {
        false
    }

    pub(super) fn read() -> u64 {
        unreachable!("the counter is read only where it is usable")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant as System;

    #[test]
    fn durations_of_now_are_those_of_the_system_clock() {
        let origin = System::now();
        let system = || origin.elapsed().as_nanos() as u64;
        let calibrated = || SCALED.get().is_some();
        while !calibrated() && origin.elapsed() < Duration::from_secs(1) {
            now();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(calibrated(), counter::usable(), "the counter where usable");
        println!("counter {}, after {:?}", calibrated(), origin.elapsed());
        for interval in [0, 1, 100, 2000].map(Duration::from_millis) {
            let start = change(now, system);
            std::thread::sleep(interval);
            let end = change(now, system);
            let (ns, system_ns) = (end.reference - start.reference, end.ns - start.ns);
            let reads = start.error + end.error;
            let bound = system_ns as f64 * crate::CLOCK_ERROR + reads as f64;
            let error = ns.abs_diff(system_ns) as f64;
            let at = format!("{interval:?}: {ns} ns against {system_ns} ns");
            println!("{at}, bound {bound} ns");
            assert!(error <= bound, "{at}, bound {bound} ns");
        }
    }
}

/// An instant of [`now`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Instant(u64);

impl Instant {
    /// The current instant.
    pub fn now() -> Instant {
        Instant(now())
    }

    /// The time since this instant.
    pub fn elapsed(&self) -> Duration {
        Instant::now().duration_since(*self)
    }

    /// The time from `earlier` to this instant, zero if `earlier` is later.
    pub fn duration_since(&self, earlier: Instant) -> Duration {
        Duration::from_nanos(self.0.saturating_sub(earlier.0))
    }

    /// The instant in ns of [`now`].
    pub fn as_nanos(&self) -> u64 {
        self.0
    }
}
