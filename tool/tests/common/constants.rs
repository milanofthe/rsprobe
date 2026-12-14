/// Relative error of a value that the tool computes from inputs which f64
/// represents exactly (integer counts and times, exact powers of n), by sums,
/// ratios, logarithms and a least-squares fit over a few points. Each f64
/// operation adds at most half an ulp (1.1e-16), so 1e-12 bounds chains of
/// several hundred operations at a condition of ten.
pub const ROUND_OFF: f64 = 1e-12;

/// Relative error of a fit to synthetic times rounded to whole ns. The
/// rounding moves a time by at most 0.5 ns, which is 7.2e-6 of the smallest
/// such time in the tests (10 n ln n at n = 1000). A fit over ln n propagates
/// this to the exponent and the residual with a factor below 1 and to the
/// constant with a factor of at most ln n = 9.7, which stays below 1e-4.
pub const WHOLE_NS: f64 = 1e-4;

/// Tolerance of exponents and residuals fitted to synthetic times with 2
/// percent normal noise. The standard error of a slope in the tests is at
/// most 0.02 / sqrt(4.8) = 0.009, for five points spaced by a factor of 2,
/// and the rms residual is 0.02. The bound 0.05 is more than five standard
/// errors of the slope and 2.5 times the noise.
pub const NOISY_FIT: f64 = 0.05;

/// The signed-rank interval at the smallest numbers of pairs as (n, C,
/// coverage), from the counts of the 2^n sign patterns by rank sum: at 5
/// pairs C = 1, the widest interval, which misses where all 5 signs agree,
/// 2 of 32 patterns; at 7 pairs C = 3, which misses on the 3 of 128 patterns
/// with a rank sum of at most 2 on either side; at 10 pairs C = 9, which
/// misses on the 25 of 1024 with a rank sum of at most 8 on either side. On
/// sets from one distribution a verdict falls at most at the rate 1 -
/// coverage, and the threshold MIN_EFFECT only lowers it.
pub const SIGNED_RANK: [(usize, usize, f64); 3] = [
    (5, 1, 1.0 - 2.0 / 32.0),
    (7, 3, 1.0 - 6.0 / 128.0),
    (10, 9, 1.0 - 50.0 / 1024.0),
];

/// The slowdown of B in the power test.
pub const SHIFT: f64 = 0.05;

/// The lognormal noise of a run in the power test.
pub const SHIFT_NOISE: f64 = 0.01;

/// The pairs of the power test.
pub const SHIFT_PAIRS: usize = 10;

/// Power of the verdict slower against SHIFT at SHIFT_PAIRS pairs under
/// SHIFT_NOISE and a drift common to both runs of a round. The drift
/// cancels in the ratio of a pair, so d_i = ln 1.05 + 0.01 (z_b - z_a) with
/// z standard normal. Where every d_i lies above ln(1 + MIN_EFFECT), every
/// Walsh average does and so does the interval, which happens with
/// probability Phi((ln 1.05 - ln 1.01) / (0.01 sqrt 2))^10 = Phi(2.746)^10
/// = 0.99698^10 = 0.970.
pub const SHIFT_POWER: f64 = 0.970;

/// Standard errors by which a rate estimated by simulation may pass its
/// bound: with three, a correct method fails a bound for 0.13 percent of
/// the seeds.
pub const STANDARD_ERRORS: f64 = 3.0;

/// The Mann-Whitney interval of the crossover as (m, k, C, coverage), from
/// the counts of U over the C(m + k, m) assignments: at 4 and 4 rounds U = 0
/// in 1 of 70, so C = 1 covers 1 - 2/70, and U <= 1 in 2 of 70 is already
/// above 2.5 percent; at 5 and 5, U <= 2 in 4 of 252 (U = 0, 1, 2 in 1, 1
/// and 2) and U <= 3 in 7, so C = 3 covers 1 - 8/252; at 3 and 4, U = 0 in
/// 1 of 35, so the widest interval covers 1 - 2/35, below 95 percent.
pub const MANN_WHITNEY: [(usize, usize, usize, f64); 3] = [
    (4, 4, 1, 1.0 - 2.0 / 70.0),
    (5, 5, 3, 1.0 - 8.0 / 252.0),
    (3, 4, 1, 1.0 - 2.0 / 35.0),
];
