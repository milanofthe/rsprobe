//! Thresholds and sizes of the tool, each with the reason for its value.

/// Two-sided coverage the interval of compare reaches where the pairs allow
/// it. The signed-rank interval takes discrete coverages; it takes the
/// smallest at least this one (95.1 percent at 10 pairs, 95.2 at 20), and
/// at 5 pairs, where none reaches it, the widest, of 93.75 percent.
pub const CONFIDENCE: f64 = 0.95;

/// The threshold of the verdict: a measure is slower where its interval
/// lies above 1 + MIN_EFFECT, faster where it lies below 1 / (1 +
/// MIN_EFFECT). The default noise threshold of criterion; below it,
/// rebuilding the same code moves timings by as much through code layout
/// (Mytkowicz et al., ASPLOS 2009), which a rerun of the same binary does
/// not show.
pub const MIN_EFFECT: f64 = 0.01;

/// Fewest pairs of records for a verdict on a noisy measure. The widest
/// signed-rank interval of n pairs, from the smallest to the largest ratio,
/// covers 1 - 2^(1-n): 75 percent at 3 pairs, 87.5 at 4 and 93.75 at 5, so
/// that on A/A sets a verdict falls at most 6.25 percent of the time. Five
/// is also the least number of repetitions that Kalibera and Jones
/// (Rigorous benchmarking in reasonable time, ISMM 2013) recommend.
pub const MIN_ROUNDS: usize = 5;

/// A node is marked when the estimated scope cost exceeds this share of its
/// recorded time: beyond it the corrected time is set mostly by the
/// calibration constants, not by the measurement.
pub const OVERHEAD_MARK: f64 = 0.10;

/// Fewest distinct parameter values for a fit of c n^p log^q(n): two points
/// fit any two-parameter model exactly and leave no residual.
pub const MIN_FIT_POINTS: usize = 3;

/// Powers of log(n) tried in the fit.
pub const LOG_POWERS: [i32; 2] = [0, 1];

/// A node's exponent departs from the run's when the local exponents at the
/// largest n differ by more than this. Three points over a factor of 10 at
/// 5 percent timing noise give a slope error of 0.03; 0.1 is three of them.
pub const DEPARTURE: f64 = 0.1;

/// Seed of the tool's random draws, the arm order of ab and the patterns of
/// the gate above EXACT_PATTERNS, so that the same rounds run in the
/// same order and the same records give the same verdict.
pub const SEED: u64 = 1;

/// Most patterns of rounds that the gate enumerates: 2^20 are all sign
/// flips of 20 rounds, and all assignments of 22 rounds to two orders of 11
/// are 705,432. The 2^20 flips take 64 to 67 ms per hypothesis on one core
/// of a Threadripper 9980X (1, 4 and 10 hypotheses), which keeps compare
/// interactive at the round counts of ab in use (5 to 20).
pub const EXACT_PATTERNS: u64 = 1 << 20;

/// Patterns drawn above EXACT_PATTERNS. The p-value (1 + hits) / (1 +
/// draws) keeps the level for any number of draws; at 2^16 draws its
/// standard error at a p-value of 2.5 percent is 0.06 percentage points.
pub const PATTERN_DRAWS: u64 = 1 << 16;

/// Depth of critical: the phase's chain and the chain inside each of its
/// elements, a pool's tasks and the scopes inside a task.
pub const CRITICAL_DEPTH: usize = 2;

/// Residual (rms of ln y) above which scale --by-measure flags a node's time
/// as not following the measure. Timing noise of 10 percent per run gives
/// an rms of about 0.1; 0.25 is two and a half times that, a factor of 1.28.
pub const FOLLOWS: f64 = 0.25;

/// Versions of the record's JSON layout this tool reads, the current last: 2
/// adds the measure kind `max`, 3 splits the time and the calls of a node by
/// kind of thread.
pub const SCHEMAS: [u64; 2] = [2, 3];
