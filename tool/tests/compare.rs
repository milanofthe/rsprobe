//! compare on synthetic sets with a known shift and known noise: verdicts on
//! clear cases, and by simulation with fixed seeds the contract of the
//! interval, its rate of false alarms on sets from one distribution and its
//! power against a stated shift, with bounds from the theory of the
//! signed-rank interval.
//!
//! The simulated sets are n rounds of A and B as `ab` writes them: both runs
//! of round k share a factor of the round, a drift of 100 percent over the
//! rounds times a random walk of 5 percent per round, and each run has its
//! own noise. The noise of the false alarms is a skewed part (exponential,
//! 20 percent mean), an outlier (one run in ten 50 percent slower) and a
//! lognormal part of 5 percent.

mod common;

use common::constants::{
    SHIFT, SHIFT_NOISE, SHIFT_PAIRS, SHIFT_POWER, SIGNED_RANK, STANDARD_ERRORS,
};
use common::{Gauss, Hand};
use rsprobe_tool::compare::{compare, text, Comparison};
use rsprobe_tool::constants::{GATE, MIN_EFFECT, MIN_ROUNDS};
use rsprobe_tool::stats::signed_rank;
use rsprobe_tool::Run;

const ROUNDS: usize = 10;

fn records(shift: f64, noise: f64, seed: u64, iterations: u64, extra: bool) -> Vec<Run> {
    let mut g = Gauss::new(seed);
    let hand = Hand {
        noisy: vec!["wait"],
        ..Hand::default()
    };
    (0..ROUNDS)
        .map(|k| {
            let work = (9e5 * (1.0 + shift) * g.draw(1.0, noise)).round() as u64;
            let rest = (1e5 * g.draw(1.0, noise)).round() as u64;
            let w = [
                ("calls", 1),
                ("wall", work),
                ("iterations", iterations),
                ("wait", work / 10),
            ];
            let (root, r) = ([("wall", work + rest)], [("calls", 1), ("wall", rest)]);
            let mut tree: Vec<common::Entry> = vec![(&[], &root), (&["work"], &w), (&["rest"], &r)];
            if extra {
                tree.push((&["new"], &[("calls", 1), ("wall", 1)]));
            }
            hand.run(&format!("{k:02}.json"), &tree)
        })
        .collect()
}

fn set(shift: f64, noise: f64, seed: u64) -> Vec<Run> {
    records(shift, noise, seed, 10, false)
}

fn verdict(c: &Comparison, node: &str, x: &str) -> &'static str {
    let n = c
        .noisy
        .iter()
        .find(|n| n.measure == x && n.path.iter().map(|s| s.0).eq(node.split('/')));
    n.unwrap().verdict
}

fn gated(c: &Comparison) -> Vec<(String, &str)> {
    c.gate
        .iter()
        .map(|(p, x)| (rsprobe_tool::fmt::path(p), *x))
        .collect()
}

#[test]
fn ten_percent_at_one_percent_noise_is_flagged() {
    let c = compare(&set(0.0, 0.01, 1), &set(0.10, 0.01, 2), &GATE);
    assert_eq!(verdict(&c, "work", "wall"), "slower");
    assert!(gated(&c).contains(&("work".into(), "wall")));
    assert_eq!(verdict(&c, "rest", "wall"), "within noise");
    assert!(c.exact.is_empty());
}

#[test]
fn intervals_are_reproducible_and_hold_the_ratio_of_medians() {
    let (a, b) = (set(0.0, 0.05, 3), set(0.02, 0.05, 4));
    let (c, d) = (compare(&a, &b, &GATE), compare(&a, &b, &GATE));
    assert_eq!(text(&c), text(&d));
    for n in &c.noisy {
        let (r, lo, hi) = n.ratio.unwrap();
        assert!(lo <= r && r <= hi, "{lo} {r} {hi}");
        assert!(hi / lo < 1.2, "{lo} {hi}");
    }
}

#[test]
fn a_noisy_measure_of_the_program_is_compared_with_an_interval() {
    let c = compare(&set(0.0, 0.01, 1), &set(0.10, 0.01, 2), &GATE);
    assert!(
        c.nondeterministic.is_empty(),
        "a measure that differs from round to round gets a verdict, not an exact difference"
    );
    assert_eq!(verdict(&c, "work", "wait"), "slower");
    assert!(!gated(&c).contains(&("work".into(), "wait")));
    let c = compare(&set(0.0, 0.05, 3), &set(0.01, 0.05, 4), &GATE);
    assert_eq!(verdict(&c, "work", "wait"), "within noise");
}

#[test]
fn ten_percent_faster_does_not_fail_the_gate() {
    let c = compare(&set(0.0, 0.01, 1), &set(-0.10, 0.01, 2), &GATE);
    assert_eq!(verdict(&c, "work", "wall"), "faster");
    assert!(c.gate.is_empty());
}

#[test]
fn one_percent_at_five_percent_noise_is_not() {
    let c = compare(&set(0.0, 0.05, 3), &set(0.01, 0.05, 4), &GATE);
    assert_eq!(verdict(&c, "work", "wall"), "within noise");
    assert!(c.gate.is_empty());
}

#[test]
fn exact_difference_is_always_reported() {
    let c = compare(&set(0.0, 0.05, 3), &records(0.0, 0.05, 4, 11, false), &GATE);
    let exact: Vec<_> = c
        .exact
        .iter()
        .map(|(p, m, a, b)| (rsprobe_tool::fmt::path(p), *m, *a, *b))
        .collect();
    assert_eq!(exact, [("work".to_string(), "iterations", 10.0, 11.0)]);
    assert!(text(&c).contains("iterations   10 -> 11"));
    let a = records(0.0, 0.05, 3, 4_000_000, false);
    let c = compare(&a, &records(0.0, 0.05, 4, 4_000_001, false), &GATE);
    assert!(
        text(&c).contains("iterations   4000000 -> 4000001"),
        "a difference that the rounding of a count would hide is written exactly"
    );
    let c = compare(&a, &records(0.0, 0.05, 4, 5_000_000, false), &GATE);
    assert!(text(&c).contains("iterations   4.00 M -> 5.00 M"));
}

#[test]
fn difference_within_a_set() {
    let mut a = set(0.0, 0.01, 1);
    let mut r = a[3].record.clone();
    let work = r
        .nodes
        .iter_mut()
        .find(|n| n.values.iter().any(|v| v.0 == "iterations"))
        .unwrap();
    work.values
        .iter_mut()
        .find(|v| v.0 == "iterations")
        .unwrap()
        .1 = 12;
    a[3] = Run::new("03.json", r);
    let c = compare(&a, &set(0.0, 0.01, 2), &GATE);
    let nd: Vec<_> = c
        .nondeterministic
        .iter()
        .map(|(p, m, s, v)| (rsprobe_tool::fmt::path(p), *m, *s, v.clone()))
        .collect();
    assert_eq!(
        nd,
        [("work".to_string(), "iterations", "A", vec![10.0, 12.0])]
    );
    assert!(c.exact.is_empty());
    assert!(text(&c).contains("differs within A: 10 12"));
}

#[test]
fn structure_change() {
    let c = compare(&set(0.0, 0.01, 1), &records(0.0, 0.01, 2, 10, true), &GATE);
    let s: Vec<_> = c
        .structure
        .iter()
        .map(|(p, s)| (rsprobe_tool::fmt::path(p), *s))
        .collect();
    assert_eq!(s, [("new".to_string(), "B")]);
}

#[test]
fn pool_alone_does_not_fail_the_default_gate() {
    let pool = |busy: f64, seed| {
        let mut g = Gauss::new(seed);
        let mut draw = |x: f64| (x * g.draw(1.0, 0.01)).round() as u64;
        (0..ROUNDS)
            .map(|k| {
                let p = [("calls", 1), ("wall", draw(1e6)), ("pool", draw(busy))];
                common::Hand::default().run(
                    &format!("{k:02}.json"),
                    &[(&[], &[("wall", draw(1e6))]), (&["pool"], &p)],
                )
            })
            .collect::<Vec<_>>()
    };
    let (a, b) = (pool(4e6, 1), pool(5.2e6, 2));
    let c = compare(&a, &b, &GATE);
    assert_eq!(verdict(&c, "pool", "pool"), "slower");
    assert!(c.gate.is_empty());
    assert!(text(&c)
        .contains("gate rule: fails where a node of at least 5% of the run is slower in wall;"));
    let c = compare(&a, &b, &["wall", "pool"]);
    assert_eq!(gated(&c), [("pool".to_string(), "pool")]);
}

#[test]
fn too_few_pairs() {
    let k = MIN_ROUNDS - 1;
    let c = compare(&set(0.0, 0.01, 1)[..k], &set(0.5, 0.01, 2)[..k], &GATE);
    assert_eq!(verdict(&c, "work", "wall"), "too few pairs");
    assert!(c.gate.is_empty());
    let from = format!("Wilcoxon signed-rank interval from {MIN_ROUNDS} pairs on");
    assert!(text(&c).contains(&from));
}

#[test]
fn pairs_are_rounds_where_the_record_names_agree() {
    let (a, b) = (set(0.0, 0.01, 1), set(0.10, 0.01, 2));
    let c = compare(&a, &b, &GATE);
    assert!(c.by_round && c.pairs == ROUNDS);
    assert!(text(&c).contains("A 10 records, B 10 records, 10 pairs by round"));
    let renamed: Vec<Run> = b
        .iter()
        .map(|r| Run::new(format!("b{}", r.file), r.record.clone()))
        .collect();
    let c = compare(&a, &renamed[..8], &GATE);
    assert!(!c.by_round && c.pairs == 8);
    assert!(text(&c).contains("A 10 records, B 8 records, 8 pairs in name order"));
    assert_eq!(verdict(&c, "work", "wall"), "slower");
}

#[test]
fn coverage_named_is_that_of_the_signed_rank_interval() {
    for (n, c, coverage) in SIGNED_RANK {
        assert_eq!(signed_rank(n), (c, coverage));
    }
    let c = compare(&set(0.0, 0.01, 1), &set(0.0, 0.01, 2), &GATE);
    assert!(text(&c).contains("95.12% Wilcoxon signed-rank interval"));
}

fn skewed_with_outliers(g: &mut Gauss) -> f64 {
    let skew = 1.0 + 0.2 * -(1.0 - g.0.uniform()).ln();
    let outlier = if g.0.uniform() < 0.1 { 1.5 } else { 1.0 };
    skew * outlier * g.draw(0.0, 0.05).exp()
}

fn rounds(n: usize, shift: f64, noise: &dyn Fn(&mut Gauss) -> f64, g: &mut Gauss) -> [Vec<Run>; 2] {
    let mut walk = 0.0;
    let mut sets = [Vec::new(), Vec::new()];
    for k in 0..n {
        walk += g.draw(0.0, 0.05);
        let round = (1.0 + k as f64 / n as f64) * f64::exp(walk);
        for (arm, set) in sets.iter_mut().enumerate() {
            let f = if arm == 1 { 1.0 + shift } else { 1.0 };
            let t = (1e6 * round * f * noise(g)).round() as u64;
            let w = [("calls", 1), ("wall", t)];
            set.push(Hand::default().run(
                &format!("{k:04}.json"),
                &[(&[], &[("wall", t)]), (&["work"], &w)],
            ));
        }
    }
    sets
}

fn margin(p: f64, trials: usize) -> f64 {
    STANDARD_ERRORS * (p * (1.0 - p) / trials as f64).sqrt()
}

#[test]
fn false_alarms_on_one_distribution_stay_within_the_coverage() {
    const COMPARISONS: usize = 2000;
    for (n, _, coverage) in SIGNED_RANK {
        let mut g = Gauss::new(n as u64);
        let mut alarms = 0;
        for _ in 0..COMPARISONS {
            let [a, b] = rounds(n, 0.0, &skewed_with_outliers, &mut g);
            let v = verdict(&compare(&a, &b, &GATE), "work", "wall");
            alarms += (v == "slower" || v == "faster") as usize;
        }
        let (rate, nominal) = (alarms as f64 / COMPARISONS as f64, 1.0 - coverage);
        let bound = nominal + margin(nominal, COMPARISONS);
        assert!(rate <= bound, "{n} pairs: {rate} above {bound}");
    }
}

#[test]
fn a_five_percent_slowdown_is_found_at_ten_pairs() {
    const COMPARISONS: usize = 1000;
    assert_eq!(
        MIN_EFFECT, 0.01,
        "SHIFT_POWER is derived for this threshold"
    );
    let mut g = Gauss::new(1);
    let lognormal = |g: &mut Gauss| g.draw(0.0, SHIFT_NOISE).exp();
    let mut found = 0;
    for _ in 0..COMPARISONS {
        let [a, b] = rounds(SHIFT_PAIRS, SHIFT, &lognormal, &mut g);
        found += (verdict(&compare(&a, &b, &GATE), "work", "wall") == "slower") as usize;
    }
    let rate = found as f64 / COMPARISONS as f64;
    let bound = SHIFT_POWER - margin(SHIFT_POWER, COMPARISONS);
    assert!(rate >= bound, "{rate} below {bound}");
}
