//! The gate and the designs of compare on synthetic sets with known
//! answers: the crossover removes a position effect exactly, max-T agrees
//! with an enumeration by hand and with the exact signed-rank tail (26
//! rounds are above the enumerated patterns and test the drawn ones), over
//! several cases and hypotheses at the boundary of the null the gate fails
//! at most at its level, a slower node of the family fails the gate and is
//! named, a slower node below the share does not fail it and keeps its
//! verdict in the table, and `ab` stops after the screen or decides on all
//! rounds. The sets are rounds as `ab` writes them, with equal counts of AB and BA:
//! per round a factor that both runs share, the run in the second position
//! slower, lognormal noise per node and run. The run is `big` (40 percent,
//! of it `big/leaf` 30 and `big/other` 10), `small` (10) and `rest` (50),
//! so that the family of the gate is the run, `big`, `big/leaf` and `rest`.

mod common;

use common::constants::{MANN_WHITNEY, ROUND_OFF, STANDARD_ERRORS};
use common::{close, Gauss, Hand};
use rsprobe_tool::ab::{staged, Cases};
use rsprobe_tool::compare::{compare, gate, text, Comparison, Gate, Verdict};
use rsprobe_tool::constants::{
    GATE_LEVEL, GATE_SHARE, MIN_EFFECT, PATTERN_DRAWS, SCREEN_LEVEL, SCREEN_ROUNDS,
};
use rsprobe_tool::fmt::path;
use rsprobe_tool::stats::{crossover_ratio, mann_whitney, paired_ratio, Design};
use rsprobe_tool::Run;

fn orders(n: usize) -> Vec<bool> {
    (0..n).map(|k| (k / 2 + k) % 2 == 0).collect()
}

const LEAF_SHARES: [(&str, f64); 4] = [
    ("big/leaf", 0.3),
    ("big/other", 0.1),
    ("small", 0.1),
    ("rest", 0.5),
];

fn rounds(
    n: usize,
    slower: &[(&str, f64)],
    second: f64,
    noise: f64,
    g: &mut Gauss,
) -> [Vec<Run>; 2] {
    let ab = orders(n);
    let mut sets = [Vec::new(), Vec::new()];
    for (k, &a_first) in ab.iter().enumerate() {
        let round = g.draw(0.0, 0.05).exp();
        for (arm, set) in sets.iter_mut().enumerate() {
            let is_second = (arm == 1) == a_first;
            let v: Vec<u64> = LEAF_SHARES
                .iter()
                .map(|(name, share)| {
                    let shift = slower.iter().find(|s| s.0 == *name).map_or(0.0, |s| s.1);
                    let f = (1.0 + if arm == 1 { shift } else { 0.0 })
                        * (1.0 + if is_second { second } else { 0.0 });
                    (share * 1e6 * round * f * g.draw(0.0, noise).exp()).round() as u64
                })
                .collect();
            let node = |w: u64| [("calls", 1), ("wall", w)];
            let (leaf, other, small, rest) = (node(v[0]), node(v[1]), node(v[2]), node(v[3]));
            set.push(Hand::default().run(
                &format!("{k:04}.json"),
                &[
                    (&[], &[("wall", v.iter().sum())]),
                    (&["big"], &node(v[0] + v[1])),
                    (&["big", "leaf"], &leaf),
                    (&["big", "other"], &other),
                    (&["small"], &small),
                    (&["rest"], &rest),
                ],
            ));
        }
    }
    sets
}

fn verdict(c: &Comparison) -> Verdict {
    gate(&[c]).unwrap()[0].clone().unwrap()
}

fn named(v: &Verdict) -> Vec<String> {
    v.named.iter().map(path).collect()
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
fn a_slower_node_of_the_family_fails_the_gate_and_the_descent_names_it() {
    let mut g = Gauss::new(1);
    let in_family = ("big/leaf", 0.10, ["(run)", "big", "big/leaf"]);
    let below_big = ("big/other", 0.30, ["(run)", "big", "big/other"]);
    for (node, shift, path) in [in_family, below_big] {
        let [a, b] = rounds(12, &[(node, shift)], 0.0, 0.005, &mut g);
        for order in [None, Some(orders(12))] {
            let c = compare(&a, &b, order.clone());
            assert_eq!(
                c.design == Design::Paired,
                order.is_none(),
                "sets without positions are paired"
            );
            let v = verdict(&c);
            assert!(v.fails && v.p <= GATE_LEVEL, "{v:?}");
            assert_eq!(named(&v), path, "{:?}", c.design);
        }
    }
}

#[test]
fn a_slower_node_below_the_share_does_not_fail_the_gate_but_is_shown() {
    let mut g = Gauss::new(2);
    let [a, b] = rounds(12, &[("small", 0.08)], 0.0, 0.005, &mut g);
    let c = compare(&a, &b, Some(orders(12)));
    let v = verdict(&c);
    assert!(!v.fails && v.named.is_empty(), "{v:?}");
    let shown = text(&c, &Gate::Test(vec![Some(v)]));
    let row = shown.lines().find(|l| l.trim_start().starts_with("small "));
    assert!(row.is_some_and(|r| r.contains(" wall ") && r.ends_with("slower")));
    assert!(shown.contains("gate: passes"));
}

#[test]
fn a_repeated_case_costs_nothing() {
    let mut g = Gauss::new(3);
    for order in [None, Some(orders(10))] {
        let [a, b] = rounds(10, &[("rest", 0.04)], 0.03, 0.01, &mut g);
        let c = compare(&a, &b, order);
        let one = verdict(&c);
        assert_eq!(gate(&[&c, &c]).unwrap(), [Some(one.clone()), Some(one)]);
    }
}

fn by_hand(d: &[Vec<f64>], design: &Design) -> Vec<f64> {
    let n = d[0].len();
    let rank = |x: &[f64]| -> Vec<f64> {
        (0..n)
            .map(|i| 1.0 + x.iter().filter(|y| **y < x[i]).count() as f64)
            .collect()
    };
    let m = (1.0 + MIN_EFFECT).ln();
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
    let mut g = Gauss::new(4);
    for design in [Design::Paired, Design::Crossover(orders(8))] {
        for _ in 0..20 {
            let d: Vec<Vec<f64>> = (0..3)
                .map(|_| (0..8).map(|_| g.draw(0.02, 0.03)).collect())
                .collect();
            let p = design.max_t(&d, (1.0 + MIN_EFFECT).ln());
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
    let mut g = Gauss::new(5);
    let m = (1.0 + MIN_EFFECT).ln();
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
fn over_cases_and_hypotheses_at_the_boundary_the_gate_fails_at_most_at_its_level() {
    const SETS: usize = 1000;
    const CASES: usize = 4;
    let boundary: Vec<(&str, f64)> = LEAF_SHARES.iter().map(|l| (l.0, MIN_EFFECT)).collect();
    let mut g = Gauss::new(6);
    for order in [false, true] {
        let mut alarms = 0;
        for _ in 0..SETS {
            let cs: Vec<Comparison> = (0..CASES)
                .map(|_| {
                    let [a, b] = rounds(SCREEN_ROUNDS, &boundary, 0.03, 0.03, &mut g);
                    compare(&a, &b, order.then(|| orders(SCREEN_ROUNDS)))
                })
                .collect();
            let gs = gate(&cs.iter().collect::<Vec<_>>()).unwrap();
            assert!(
                gs.iter()
                    .all(|v| v.as_ref().is_some_and(|v| v.p.is_finite())),
                "every case has a verdict"
            );
            alarms += gs.iter().flatten().any(|v| v.fails) as usize;
        }
        let rate = alarms as f64 / SETS as f64;
        let bound =
            GATE_LEVEL + STANDARD_ERRORS * (GATE_LEVEL * (1.0 - GATE_LEVEL) / SETS as f64).sqrt();
        assert!(rate <= bound, "crossover {order}: {rate} above {bound}");
    }
}

fn hypotheses(c: &Comparison) -> usize {
    let run = c
        .noisy
        .iter()
        .filter(|n| n.measure == "wall" && !n.d.is_empty());
    run.filter(|n| n.path.is_empty() || n.share >= GATE_SHARE)
        .count()
}

fn staged_on(rounds: usize, a: &[Run], b: &[Run]) -> (Vec<(usize, Option<f64>)>, Cases, Gate) {
    let mut asked = Vec::new();
    let (cs, gate) = staged(rounds, |n, screen| {
        asked.push((n, screen));
        Ok(vec![(
            String::new(),
            compare(&a[..n], &b[..n], Some(orders(n))),
        )])
    })
    .unwrap();
    (asked, cs, gate)
}

#[test]
fn ab_passes_after_the_screen_or_decides_on_all_rounds() {
    const ROUNDS: usize = 32;
    let mut g = Gauss::new(7);
    let faster = rounds(ROUNDS, &[("rest", -0.05)], 0.03, 0.01, &mut g);
    let (asked, cs, gate) = staged_on(ROUNDS, &faster[0], &faster[1]);
    assert_eq!(
        asked,
        [(SCREEN_ROUNDS, None)],
        "a faster B ends at the screen"
    );
    assert_eq!(cs[0].1.pairs, SCREEN_ROUNDS);
    assert!(matches!(gate, Gate::Screen(p) if p > SCREEN_LEVEL) && !gate.fails());

    let slower = rounds(ROUNDS, &[("big/leaf", 0.05)], 0.03, 0.01, &mut g);
    let (asked, cs, gate) = staged_on(ROUNDS, &slower[0], &slower[1]);
    assert_eq!(asked.len(), 2, "a slower B runs on");
    assert!(asked[1].0 == ROUNDS && asked[1].1.is_some_and(|p| p <= SCREEN_LEVEL));
    assert_eq!(cs[0].1.pairs, ROUNDS);
    assert_eq!(hypotheses(&cs[0].1), 4, "the run, big, big/leaf and rest");
    assert!(gate.fails());

    let within = rounds(ROUNDS, &[("rest", MIN_EFFECT / 2.0)], 0.03, 0.002, &mut g);
    let (asked, cs, gate) = staged_on(ROUNDS, &within[0], &within[1]);
    assert_eq!(asked.len(), 2, "slower than A, so the screen does not pass");
    assert_eq!(cs[0].1.pairs, ROUNDS);
    assert!(
        matches!(&gate, Gate::Test(v) if v[0].as_ref().is_some_and(|v| !v.fails)),
        "within the margin on all rounds: {gate:?}"
    );

    let (asked, cs, gate) = staged_on(SCREEN_ROUNDS, &slower[0], &slower[1]);
    assert_eq!(
        asked,
        [(SCREEN_ROUNDS, None)],
        "no rounds beyond the screen"
    );
    assert_eq!(cs[0].1.pairs, SCREEN_ROUNDS);
    assert!(matches!(gate, Gate::Test(_)));
}

#[test]
fn the_gate_excludes_the_margin_in_both_designs() {
    let set = |wall| {
        (0..10)
            .map(|i| Hand::default().run(&i.to_string(), &[(&[], &[("wall", wall)])]))
            .collect::<Vec<_>>()
    };
    for order in [None, Some(orders(10))] {
        let c = compare(&set(10000), &set(10100), order.clone());
        assert_eq!(verdict(&c).p, 1.0);
        let c = compare(&set(10000), &set(10101), order);
        let patterns = if c.design == Design::Paired {
            1024.0
        } else {
            252.0
        };
        assert_eq!(verdict(&c).p, 1.0 / patterns);
        assert!(verdict(&c).fails);
    }
}

#[test]
fn tied_ranks_are_independent_of_round_order() {
    for d in [vec![1.0, -1.0, 0.0], vec![-1.0, 1.0, -0.0]] {
        assert_eq!(Design::Paired.max_t(&[d], 0.0), [3.0 / 4.0]);
    }
    for first in [true, false] {
        let design = Design::Crossover(vec![first, first, !first, !first]);
        assert_eq!(design.max_t(&[vec![-0.0, -0.0, 0.0, 0.0]], 0.0), [1.0]);
    }
}

#[test]
fn a_screen_with_insufficient_order_counts_runs_to_completion() {
    let [a, b] = rounds(20, &[("rest", -0.5)], 0.0, 0.0, &mut Gauss::new(7));
    for first in [10, 8, 2, 0] {
        let mut asked = Vec::new();
        let order: Vec<_> = (0..20).map(|i| i < first || i >= 10 + first).collect();
        staged(20, |n, _| {
            asked.push(n);
            Ok(vec![(
                String::new(),
                compare(&a[..n], &b[..n], Some(order[..n].to_vec())),
            )])
        })
        .unwrap();
        assert_eq!(asked, [SCREEN_ROUNDS, 20]);
    }
}
