//! The tolerances of the library, each with the measurement or the
//! derivation of its value.

/// The relative error of the rate of the processor's counter against the
/// system clock that the calibration of [`now`](crate::now) reaches: a duration is right
/// to 1 ppm of itself, 3.6 ms in an hour. With paired reads 30 to 140 ticks
/// wide (a Ryzen 9 9900X under Windows, a Ryzen 9 5950X and a Threadripper
/// 9980X under Linux) the counter takes over after 15 to 70 ms.
pub(crate) const CLOCK_ERROR: f64 = 1e-6;

/// Paired reads of the counter and the system clock per calibration point,
/// of which the narrowest counts, so that a preemption within one read does
/// not lengthen the calibration.
pub(crate) const PAIRED_READS: usize = 4;
