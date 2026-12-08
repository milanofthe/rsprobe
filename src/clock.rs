//! The one clock of every crate that runs on rsprobe: nanoseconds since the
//! first read in the process, from `std::time::Instant` or, where a host set
//! one ([`set_clock`]), from the host's. A target without a clock and without
//! a host clock (wasm32) reads zero, so nothing that times traps there.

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

/// The time in ns of the host's clock where one is set, else of
/// `std::time::Instant` since the first read in the process; zero on wasm32
/// without a host clock.
pub fn now() -> u64 {
    if let Some(host) = HOST.get() {
        return host();
    }
    if cfg!(target_arch = "wasm32") {
        return 0;
    }
    static EPOCH: OnceLock<std::time::Instant> = OnceLock::new();
    let epoch = EPOCH.get_or_init(std::time::Instant::now);
    epoch.elapsed().as_nanos() as u64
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
