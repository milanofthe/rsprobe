//! The gate and the designs of compare on synthetic sets with known
//! answers: the crossover removes a position effect exactly, the gate of one
//! case is the verdict of the run, max-T agrees with an enumeration by hand
//! and with the exact signed-rank tail (26 rounds are above the enumerated
//! patterns and test the drawn ones), and over several cases at the
//! boundary of the null the gate fails at most at its level. The sets are
//! rounds as `ab` writes them, in blocks of AB and BA: per round a factor
//! that both runs share, the run in the second position slower, B slower
//! than A by a shift, lognormal noise per run; the run is `work` (90
//! percent) and `rest`.

mod common;

use common::constants::{MANN_WHITNEY, ROUND_OFF, STANDARD_ERRORS};
use common::{close, Gauss, Hand};
use rsprobe_tool::compare::{compare, gate, Comparison};
use rsprobe_tool::constants::{MIN_EFFECT, PATTERN_DRAWS};
use rsprobe_tool::stats::{crossover_ratio, mann_whitney, paired_ratio, Design};
use rsprobe_tool::Run;

fn orders(n: usize) -> Vec<bool> {
    (0..n).map(|k| (k / 2 + k) % 2 == 0).collect()
}

fn rounds(n: usize, shift: f64, second: f64, noise: f64, g: &mut Gauss) -> [Vec<Run>; 2] {
    let ab = orders(n);
    let mut sets = [Vec::new(), Vec::new()];
    for (k, &a_first) in ab.iter().enumerate() {
        let round = g.draw(0.0, 0.05).exp();
        for (arm, set) in sets.iter_mut().enumerate() {
            let is_second = (arm == 1) == a_first;
            let f = (1.0 + if arm == 1 { shift } else { 0.0 })
                * (1.0 + if is_second { second } else { 0.0 });
            let mut t =
                |share: f64| (share * 1e6 * round * f * g.draw(0.0, noise).exp()).round() as u64;
            let (work, rest) = (t(0.9), t(0.1));
            set.push(Hand::default().run(
                &format!("{k:04}.json"),
                &[
                    (&[], &[("wall", work + rest)]),
                    (&["work"], &[("calls", 1), ("wall", work)]),
                    (&["rest"], &[("calls", 1), ("wall", rest)]),
                ],
            ));
        }
    }
    sets
}

fn run_verdict(c: &Comparison) -> &'static str {
    let run = c
        .noisy
        .iter()
        .find(|r| r.path.is_empty() && r.measure == "wall");
    run.unwrap().verdict
}

#[test]
fn the_crossover_removes_a_position_effect_exactly() {
    let ab = orders(8);
    let second = |yes: bool| if yes { 1.2 } else { 1.0 };
    let a: Vec<f64> = ab.iter().map(|&f| 1e6 * second(!f)).collect();
    let b: Vec<f64> = ab.iter().map(|&f| 1.1e6 * second(f)).collect();
    let (r, lo, hi) = crossover_ratio(&a, &b, &ab);
    for x in [r, lo, hi] {
        assert!((x / 1.1 - 1.0).abs() < ROUND_OFF, "{x}");
    }
    let (_, lo, hi) = paired_ratio(&a, &b);
    assert!(
        lo < 1.0 && hi > 1.2,
        "the paired interval spans the position effect: [{lo}, {hi}]"
    );
}

#[test]
fn the_design_follows_the_order_and_the_round_count() {
    for (m, k, c, coverage) in MANN_WHITNEY {
        let (rank, cover) = mann_whitney(m, k);
        assert!(rank == c && close(cover, coverage, ROUND_OFF), "{m} {k}");
    }
    assert_eq!(Design::of(None, 8), Design::Paired);
    assert_eq!(Design::of(Some(orders(8)), 8), Design::Crossover(orders(8)));
    assert_eq!(
        Design::of(Some(orders(7)), 7),
        Design::Paired,
        "4 and 3 rounds give no interval of 95 percent"
    );
    assert_eq!(Design::of(Some(orders(8)), 7), Design::Paired);
}

#[test]
fn the_gate_of_one_case_is_the_verdict_of_the_run() {
    let mut g = Gauss::new(1);
    let (mut fails, mut seen) = (0, 0);
    for k in 0..300 {
        let shift = [0.0, 0.02, 0.05][k % 3];
        let n = [5, 8, 10][k / 3 % 3];
        let [a, b] = rounds(n, shift, 0.03, 0.03, &mut g);
        for order in [None, Some(orders(n))] {
            let c = compare(&a, &b, order);
            let (_, fail) = gate(&[&c]).unwrap()[0].unwrap();
            assert_eq!(fail, run_verdict(&c) == "slower", "{k} {:?}", c.design);
            fails += fail as usize;
            seen += 1;
        }
    }
    assert!(0 < fails && fails < seen, "both verdicts occur");
}

#[test]
fn a_repeated_case_costs_nothing() {
    let mut g = Gauss::new(2);
    for order in [None, Some(orders(10))] {
        let [a, b] = rounds(10, 0.04, 0.03, 0.03, &mut g);
        let c = compare(&a, &b, order);
        let one = gate(&[&c]).unwrap()[0];
        assert_eq!(gate(&[&c, &c]).unwrap(), [one, one]);
    }
}

fn by_hand(d: &[Vec<f64>], design: &Design) -> Vec<f64> {
    let n = d[0].len();
    let rank = |x: &[f64]| -> Vec<f64> {
        (0..n)
            .map(|i| 1.0 + x.iter().filter(|y| **y < x[i]).count() as f64)
            .collect()
    };
    let m = MIN_EFFECT.ln_1p();
    let stat = |h: &[f64], mask: u32| -> f64 {
        match design {
            Design::Paired => {
                let e: Vec<f64> = h.iter().map(|x| x - m).collect();
                let r = rank(&e.iter().map(|x| x.abs()).collect::<Vec<_>>());
                (0..n)
                    .filter(|&i| (e[i] > 0.0) != (mask >> i & 1 == 1))
                    .map(|i| r[i])
                    .sum()
            }
            Design::Crossover(ab) => {
                let u: Vec<f64> = (0..n)
                    .map(|i| if ab[i] { h[i] - m } else { -h[i] + m })
                    .collect();
                let r = rank(&u);
                (0..n).filter(|&i| mask >> i & 1 == 1).map(|i| r[i]).sum()
            }
        }
    };
    let (patterns, observed): (Vec<u32>, u32) = match design {
        Design::Paired => ((0..1 << n).collect(), 0),
        Design::Crossover(ab) => {
            let k = ab.iter().filter(|x| **x).count() as u32;
            let mask = (0..n).filter(|&i| ab[i]).map(|i| 1 << i).sum();
            (
                (0..1u32 << n).filter(|p| p.count_ones() == k).collect(),
                mask,
            )
        }
    };
    let top: Vec<f64> = patterns
        .iter()
        .map(|&p| d.iter().map(|h| stat(h, p)).fold(f64::MIN, f64::max))
        .collect();
    d.iter()
        .map(|h| {
            let o = stat(h, observed);
            top.iter().filter(|t| **t >= o).count() as f64 / patterns.len() as f64
        })
        .collect()
}

#[test]
fn max_t_agrees_with_an_enumeration_by_hand() {
    let mut g = Gauss::new(3);
    for design in [Design::Paired, Design::Crossover(orders(8))] {
        for _ in 0..20 {
            let d: Vec<Vec<f64>> = (0..3)
                .map(|_| (0..8).map(|_| g.draw(0.02, 0.03)).collect())
                .collect();
            let p = design.max_t(&d, MIN_EFFECT.ln_1p());
            assert_eq!(p, by_hand(&d, &design), "{design:?}");
        }
    }
}

fn signed_rank_tail(n: usize, w: f64) -> f64 {
    let m = n * (n + 1) / 2;
    let mut p = vec![0.0; m + 1];
    p[0] = 1.0;
    for r in 1..=n {
        for s in (r..=m).rev() {
            p[s] = 0.5 * (p[s] + p[s - r]);
        }
        for x in &mut p[..r] {
            *x *= 0.5;
        }
    }
    p[w as usize..].iter().sum()
}

#[test]
fn max_t_of_one_hypothesis_is_the_exact_tail() {
    let mut g = Gauss::new(4);
    let m = MIN_EFFECT.ln_1p();
    for n in [10, 26] {
        let d: Vec<f64> = (0..n).map(|_| g.draw(0.015, 0.01)).collect();
        let e: Vec<f64> = d.iter().map(|x| x - m).collect();
        let w: f64 = (0..n)
            .filter(|&i| e[i] > 0.0)
            .map(|i| 1.0 + e.iter().filter(|y| y.abs() < e[i].abs()).count() as f64)
            .sum();
        let (p, exact) = (Design::Paired.max_t(&[d], m)[0], signed_rank_tail(n, w));
        let draws = PATTERN_DRAWS as f64;
        let bound = match n {
            10 => ROUND_OFF,
            _ => STANDARD_ERRORS * (exact * (1.0 - exact) / draws).sqrt() + 1.0 / draws,
        };
        assert!((p - exact).abs() <= bound, "{n}: {p} {exact}");
    }
}

#[test]
fn over_cases_at_the_boundary_the_gate_fails_at_most_at_its_level() {
    const SETS: usize = 1000;
    const CASES: usize = 4;
    let mut g = Gauss::new(5);
    for (order, n) in [(false, 10), (true, 10)] {
        let mut alarms = 0;
        let mut level = 0.0;
        for _ in 0..SETS {
            let cs: Vec<Comparison> = (0..CASES)
                .map(|_| {
                    let [a, b] = rounds(n, MIN_EFFECT, 0.03, 0.03, &mut g);
                    compare(&a, &b, order.then(|| orders(n)))
                })
                .collect();
            level = cs[0].design.level(n);
            let gs = gate(&cs.iter().collect::<Vec<_>>()).unwrap();
            alarms += gs.iter().any(|x| x.unwrap().1) as usize;
        }
        let rate = alarms as f64 / SETS as f64;
        let bound = level + STANDARD_ERRORS * (level * (1.0 - level) / SETS as f64).sqrt();
        assert!(rate <= bound, "crossover {order}: {rate} above {bound}");
    }
}
