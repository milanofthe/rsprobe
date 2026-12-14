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

/// The measurement behind the four constants of the gate below: 920 A/A
/// rounds of ab with byte copies of one binary as the two arms (rsprobe#50,
/// package 4.2b), 460 on gauss (Threadripper 9980X, 12 of 128 CPUs, the
/// rest used by others), 320 on runge and 140 on kutta (12-CPU EPYC-Milan
/// VMs, reserved whole), with B scaled at one node or at the run. The
/// workloads are rslab `phases laplace3d 30` at 1 and 12 threads as one
/// gate over two cases, the same at trace level with 89 nodes, and rsdag
/// `scale --gates 2400`, which makes nine pools of workload and machine.
/// Rates are shares of 2000 resampled A/A sets and of 400 sets per
/// slowdown. The sample separates a false-gate rate of 1 percent from 3
/// percent at 10 rounds only (276 disjoint sets); at 32 rounds the bound
/// rests on the exact level of the test. On kutta and on the rsdag
/// workload no rule with a bounded rate found a run that is 3 percent
/// slower in 0.90 of the sets within 32 rounds.
///
/// GATE_LEVEL: the chance that the gate fails where no hypothesis of its
/// family is slower by more than MIN_EFFECT, over all cases and
/// hypotheses. It is the callers' requirement of at most 1 to 2 percent
/// of false gates (rslab#373, rsdag#287 through rsprobe#50), at its lower
/// end; it is fixed and not tied to the coverage of the printed interval.
/// At 1 percent the two stages of ab gave false gates in at most 0.2
/// percent of the resampled sets of any pool and in none of 84 disjoint
/// sets of 32 rounds; at 2 percent they found a run 3 percent slower in
/// 0.01 to 0.13 more of the sets.
pub const GATE_LEVEL: f64 = 0.01;

/// Median share of the run's wall time in A from which the wall time of
/// a node enters the gate as a hypothesis next to the run's. With this
/// share, max-T over 32 rounds found a node of 25 percent or more that is 5
/// percent slower in 0.92 to 1.00 of the sets (rslab, both workloads, all
/// three machines), where the run alone found it in 0.02 to 0.93, and a
/// run 3 percent slower in 0.38 to 0.99, where every node of 5 percent or
/// more found it in 0.30 to 0.99 and the depth-1 nodes of 5 percent or
/// more found a node of 25 percent in 0.51 to 1.00. A slower node below
/// the share moves the gate only through its ancestors.
pub const GATE_SHARE: f64 = 0.25;

/// Rounds of the first stage of ab, the screen. With SCREEN_LEVEL, ab
/// stopped after the screen in enough of the A/A sets to run 12.1 to 15.5
/// rounds per arm on average instead of 32, and the two stages found the
/// node of 25 percent in 0.86 to 1.00 and the run 3 percent slower in 0.36
/// to 0.99 of the sets, against 0.92 to 1.00 and 0.38 to 0.99 for 32
/// rounds in one stage. 10 rounds hold 5 of each order, the fewest at
/// which the crossover tests at GATE_LEVEL (1 of 252 assignments).
pub const SCREEN_ROUNDS: usize = 10;

/// The screen passes the gate where the max-T p-value of the family at
/// margin 0 on the SCREEN_ROUNDS rounds lies above this level, and ab runs
/// on to all rounds otherwise. The rate of false gates stays at most
/// GATE_LEVEL for any screen, because the gate fails only where the test
/// on all rounds rejects; the screen level sets the cost and the power,
/// with the numbers at SCREEN_ROUNDS.
pub const SCREEN_LEVEL: f64 = 0.2;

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
/// interactive where the gate tests down the tree with a few such steps.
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
