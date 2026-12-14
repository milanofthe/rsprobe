//! The tolerances of the library, each with the measurement or the
//! derivation of its value.

/// The relative error of the rate of the processor's counter against the
/// system clock that the calibration of [`now`](crate::now) reaches: a duration is right
/// to 1 ppm of itself, 3.6 ms in an hour. The calibration takes the counter
/// once its interval from the first calibration point is the sum of the
/// errors of two points divided by this value: after 74 ms on a Ryzen 9 9900X
/// under Windows and 132 ms on a Threadripper 9980X under Linux (the clock
/// test of src/clock.rs). Over an hour the counter and the system clock
/// differed by 0.03 to 0.07 ppm on both.
pub(crate) const CLOCK_ERROR: f64 = 1e-6;

/// Paired reads of the counter and the system clock per calibration point,
/// of which the narrowest counts, so that a preemption within one read does
/// not lengthen the calibration.
pub(crate) const PAIRED_READS: usize = 4;
