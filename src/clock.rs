//! The one clock of every crate that runs on rsprobe: nanoseconds since the
//! first read in the process. Where a host set one ([`set_clock`]) it is the
//! host's. Otherwise it is the processor's counter where the conditions of a
//! clock hold for it (`counter::usable`, tested once per process), else
//! `std::time::Instant`. A target without a clock and without a host clock
//! (wasm32) reads zero, so nothing that times traps there.
//!
//! The counter is calibrated without a wait against a system clock that NTP
//! does not slew: `CLOCK_MONOTONIC_RAW` under Linux, where `Instant` reads
//! `CLOCK_MONOTONIC`, whose rate NTP adjusts by up to 500 ppm (adjtimex(2)),
//! and `Instant` under Windows, which reads `QueryPerformanceCounter`. A
//! calibration point is the time at which that clock changes to a new value,
//! located between two reads of the counter, which holds whatever its
//! resolution (100 ns under Windows); of `PAIRED_READS` such points the
//! narrowest counts, and half its width is its error. Reads return `Instant`
//! until the counter has advanced so far since the first point that the
//! errors of that point and of a second one are `CLOCK_ERROR` of the interval
//! between them. From then on, reads return the counter scaled by the rate
//! between the points (in units of 2^-`SHIFT` ns per tick), continuing from
//! the time of `Instant` at the switch.
//!
//! The counter is the time-stamp counter of x86-64 under Linux and Windows,
//! read after every earlier instruction has completed (`lfence; rdtsc`, as
//! the Linux vDSO reads it). It is a clock where two conditions hold:
//!
//! - It is invariant, which means that it runs at a constant rate in every
//!   P-, C- and T-state: CPUID 8000_0007h EDX bit 8 (`TscInvariant` in the
//!   AMD64 Architecture Programmer's Manual vol. 3,
//!   <https://www.amd.com/content/dam/amd/en/documents/processor-tech-docs/programmer-references/24594.pdf>;
//!   Intel SDM vol. 3B 18.17.1). A hypervisor is expected to clear the bit
//!   where a live migration could change the rate
//!   (<https://learn.microsoft.com/en-us/windows/win32/sysinfo/acquiring-high-resolution-time-stamps>).
//! - The operating system keeps its own clock on it, which it does only where
//!   it found the counters of all processors synchronized. Linux selects the
//!   clocksource `tsc` only while its check of the counters at the start of
//!   each processor and its watchdog find them synchronized and stable
//!   (<https://github.com/torvalds/linux/blob/master/arch/x86/kernel/tsc_sync.c>).
//!   Windows reads the counter in user mode for `QueryPerformanceCounter`
//!   (`QpcBypassEnabled` of `KUSER_SHARED_DATA`,
//!   <https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddk/ns-ntddk-kuser_shared_data>)
//!   only where it found it suitable, and reads a platform timer through a
//!   system call elsewhere.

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
    match SOURCE.get() {
        Some(source) => source.now(),
        None => calibrating(),
    }
}

enum Source {
    System(std::time::Instant),
    Counter(Scaled),
}

impl Source {
    fn now(&self) -> u64 {
        match self {
            Source::System(epoch) => epoch.elapsed().as_nanos() as u64,
            Source::Counter(counter) => counter.now(),
        }
    }
}

const SHIFT: u32 = 32;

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

#[derive(Clone, Copy)]
struct Pair {
    reference: u64,
    ns: u64,
    error: u64,
}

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

fn pair() -> Pair {
    let pairs =
        (0..crate::constants::PAIRED_READS).map(|_| change(counter::read, counter::unslewed));
    pairs
        .min_by_key(|p| p.error)
        .expect("one paired read at least")
}

static EPOCH: OnceLock<std::time::Instant> = OnceLock::new();
static START: OnceLock<Option<Pair>> = OnceLock::new();
static SOURCE: OnceLock<Source> = OnceLock::new();

fn epoch() -> std::time::Instant {
    *EPOCH.get_or_init(std::time::Instant::now)
}

fn system() -> u64 {
    epoch().elapsed().as_nanos() as u64
}

fn calibrating() -> u64 {
    let Some(start) = *START.get_or_init(|| counter::usable().then(pair)) else {
        return SOURCE.get_or_init(|| Source::System(epoch())).now();
    };
    let exact =
        |ticks: u64, error: u64| ticks as f64 * crate::constants::CLOCK_ERROR >= error as f64;
    if !exact(
        counter::read().saturating_sub(start.reference),
        2 * start.error,
    ) {
        return system();
    }
    let end = pair();
    let ticks = end.reference.saturating_sub(start.reference);
    if !exact(ticks, start.error + end.error) {
        return system();
    }
    let ns = u128::from(end.ns - start.ns) << SHIFT;
    let scaled = SOURCE.get_or_init(|| {
        Source::Counter(Scaled {
            ticks: counter::read(),
            ns: system(),
            ns_per_tick: (ns / ticks as u128) as u64,
        })
    });
    scaled.now()
}

#[cfg(all(
    target_arch = "x86_64",
    any(target_os = "linux", target_os = "windows"),
    not(miri)
))]
mod counter {
    use std::arch::x86_64::{__cpuid, _mm_lfence, _rdtsc};

    pub(super) fn usable() -> bool {
        let invariant =
            __cpuid(0x8000_0000).eax >= 0x8000_0007 && __cpuid(0x8000_0007).edx >> 8 & 1 == 1;
        invariant && system_clock_reads_it()
    }

    #[cfg(target_os = "linux")]
    fn system_clock_reads_it() -> bool {
        const SOURCE: &str = "/sys/devices/system/clocksource/clocksource0/current_clocksource";
        std::fs::read_to_string(SOURCE).is_ok_and(|s| s.trim() == "tsc")
    }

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

    #[cfg(target_os = "linux")]
    pub(super) fn unslewed() -> u64 {
        #[repr(C)]
        struct Timespec {
            seconds: i64,
            nanoseconds: i64,
        }
        extern "C" {
            fn clock_gettime(clock: i32, time: *mut Timespec) -> i32;
        }
        const CLOCK_MONOTONIC_RAW: i32 = 4;
        let mut time = Timespec {
            seconds: 0,
            nanoseconds: 0,
        };
        // SAFETY: `clock_gettime` of the C library writes a `struct
        // timespec`, two 64-bit integers on x86-64, to a valid pointer.
        let failed = unsafe { clock_gettime(CLOCK_MONOTONIC_RAW, &mut time) } != 0;
        assert!(
            !failed,
            "CLOCK_MONOTONIC_RAW is in every Linux that std supports"
        );
        let duration = std::time::Duration::new(time.seconds as u64, time.nanoseconds as u32);
        duration.as_nanos() as u64
    }

    #[cfg(target_os = "windows")]
    pub(super) fn unslewed() -> u64 {
        super::system()
    }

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

    pub(super) fn unslewed() -> u64 {
        unreachable!("the counter is calibrated only where it is usable")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant as System;

    #[test]
    fn durations_of_now_are_those_of_the_system_clock() {
        let origin = System::now();
        let calibrated = || matches!(SOURCE.get(), Some(Source::Counter(_)));
        while !calibrated() && origin.elapsed() < Duration::from_secs(1) {
            now();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(calibrated(), counter::usable(), "the counter where usable");
        println!("counter {}, after {:?}", calibrated(), origin.elapsed());
        let reference = match calibrated() {
            true => counter::unslewed,
            false => system,
        };
        for interval in [0, 1, 100, 2000].map(Duration::from_millis) {
            let start = change(now, reference);
            std::thread::sleep(interval);
            let end = change(now, reference);
            let (ns, system_ns) = (end.reference - start.reference, end.ns - start.ns);
            let reads = start.error + end.error;
            let bound = system_ns as f64 * crate::constants::CLOCK_ERROR + reads as f64;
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
