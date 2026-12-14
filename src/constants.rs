//! The tolerances of the library, each with the measurement or the
//! derivation of its value.

/// The relative error of the rate of the processor's counter against the
/// unslewed system clock that the calibration of [`now`](crate::now)
/// reaches: a duration is right to 1 ppm of itself, 3.6 ms in an hour. The
/// counter is taken once its interval from the first calibration point is
/// the sum of the errors of two points divided by this value, which was
/// after 62 to 132 ms on a Threadripper 9980X under Linux and 72 to 92 ms on
/// a Ryzen 9 9900X under Windows (the clock test in src/clock.rs). Over an
/// hour the counter and the unslewed clock differed by 0.012 ppm on the
/// first and 0.031 ppm on the second.
pub(crate) const CLOCK_ERROR: f64 = 1e-6;

/// Paired reads of the counter and the system clock per calibration point,
/// of which the narrowest counts, so that a preemption within one read does
/// not lengthen the calibration.
pub(crate) const PAIRED_READS: usize = 4;
