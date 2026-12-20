//! scale on synthetic series with known exponents, idle time and inflation.

mod common;

use common::constants::{NOISY_FIT, ROUND_OFF, WHOLE_NS};
use common::{close, Gauss, Hand};
use rsprobe::Param;
use rsprobe_tool::fmt::path;
use rsprobe_tool::scale::{by_measure, fits, text, text_measure, threads};
use rsprobe_tool::stats::{local_exponent, Rng};
use rsprobe_tool::Run;

const SIZES: [u64; 5] = [1000, 2000, 4000, 8000, 16000];

fn series(noise: f64, sizes: &[u64]) -> Vec<Run> {
    let mut g = Gauss::new(3);
    sizes
        .iter()
        .map(|&n| {
            let x = n as f64;
            let t = [100.0 * x, 10.0 * x * x.ln(), x * x / 10.0]
                .map(|v| (v * g.draw(1.0, noise)).round() as u64);
            let hand = Hand {
                params: vec![("n", Param::Num(x))],
                ..Hand::default()
            };
            let (root, lin) = (
                [("wall", t.iter().sum())],
                [("calls", 1), ("wall", t[0]), ("nonzeros", n)],
            );
            let (nlogn, quad) = (
                [("calls", 1), ("wall", t[1])],
                [("calls", 1), ("wall", t[2])],
            );
            hand.run(
                &format!("{n}.json"),
                &[
                    (&[], &root),
                    (&["lin"], &lin),
                    (&["nlogn"], &nlogn),
                    (&["quad"], &quad),
                ],
            )
        })
        .collect()
}

fn fit(runs: &[Run], node: &str, m: &str) -> (f64, f64, i32, f64) {
    let f = fits(runs, "n").unwrap();
    let r = f
        .rows
        .into_iter()
        .find(|r| path(&r.0) == node && r.1 == m)
        .unwrap();
    (r.2, r.3, r.4, r.5)
}

#[test]
fn known_exponents() {
    let runs = series(0.0, &SIZES);
    for (node, c, e, q) in [
        ("lin", 100.0, 1.0, 0),
        ("nlogn", 10.0, 1.0, 1),
        ("quad", 0.1, 2.0, 0),
    ] {
        let got = fit(&runs, node, "time");
        assert_eq!(got.2, q, "{node}");
        assert!(
            close(got.1, e, WHOLE_NS) && close(got.0 / c, 1.0, WHOLE_NS) && got.3 < WHOLE_NS,
            "{node} {got:?}"
        );
    }
    assert!(close(fit(&runs, "lin", "nonzeros").1, 1.0, ROUND_OFF));
    assert!(close(fit(&runs, "lin", "calls").1, 0.0, ROUND_OFF));
}

#[test]
fn noisy_exponents() {
    let (_, e, q, res) = fit(&series(0.02, &SIZES), "quad", "time");
    assert!(close(local_exponent(e, q, SIZES[4] as f64), 2.0, NOISY_FIT));
    assert!(res > 0.0);
}

#[test]
fn departing_nodes_named() {
    let runs = series(0.0, &SIZES);
    let f = fits(&runs, "n").unwrap();
    assert_eq!(
        f.dominant.as_ref().map(path),
        Some("quad".into()),
        "quad has the largest self time at the largest n, and the root is not a scope"
    );
    assert!(close(f.run.unwrap(), 2.0, ROUND_OFF));
    assert_eq!(
        f.departs.iter().map(|d| path(&d.0)).collect::<Vec<_>>(),
        ["lin", "nlogn"]
    );
    assert!(text(&runs, "n")
        .unwrap()
        .contains("departing by more than 0.1: lin (1.00), nlogn (1.10)"));
}

#[test]
fn fewer_than_three_points_refused() {
    assert!(fits(&series(0.0, &SIZES[..2]), "n").is_err());
}

#[test]
fn missing_parameter() {
    assert!(fits(&series(0.0, &SIZES), "threads").is_err());
}

#[test]
fn known_idle_and_inflation() {
    let (t1, f, i) = (1e9, 0.05, 0.02);
    let (work, idle) = (
        |t: f64| t1 * (1.0 + f * (t - 1.0)),
        |t: f64| i * (t - 1.0) * t1,
    );
    let wall = |t: f64| (work(t) + idle(t)) / t;
    let runs: Vec<Run> = [1.0, 2.0, 4.0, 8.0]
        .iter()
        .map(|&t| {
            let w = wall(t).round() as u64;
            let p = (work(t) - wall(t)).round() as u64;
            let hand = Hand {
                params: vec![("threads", Param::Num(t))],
                ..Hand::default()
            };
            hand.run(
                &format!("{t}.json"),
                &[
                    (&[], &[("wall", w + 1000)]),
                    (&["par"], &[("calls", 1), ("wall", w), ("pool", p / 4)]),
                    (
                        &["par", "inner"],
                        &[("calls", 1), ("wall", w / 2), ("pool", p - p / 4)],
                    ),
                    (&["serial"], &[("calls", 1), ("wall", 1000)]),
                ],
            )
        })
        .collect();
    let rows = threads(&runs, "threads").unwrap().rows;
    let at = |n: &str| rows.iter().filter(|r| path(&r.0) == n).collect::<Vec<_>>();
    let par = at("par");
    assert_eq!(par.iter().map(|r| r.1).collect::<Vec<_>>(), [2.0, 4.0, 8.0]);
    for (_, t, _, s, e, split) in par {
        let (idle_share, inflation) = split.unwrap();
        let held = t * wall(*t);
        assert!(close(*s, t1 / wall(*t), ROUND_OFF));
        assert!(close(*e, s / t, ROUND_OFF));
        assert!(close(idle_share, idle(*t) / held, ROUND_OFF));
        assert!(close(inflation, (work(*t) - t1) / held, ROUND_OFF));
        assert!(close(idle_share + inflation, 1.0 - e, ROUND_OFF));
    }
    assert!(at("serial").iter().all(|r| r.5.is_none()));
}

#[test]
fn time_against_the_nodes_own_measure() {
    let mut g = Gauss::new(5);
    let mut rng = Rng::new(6);
    let runs: Vec<Run> = (0..12)
        .map(|k| {
            let mut draw = |lo: u64, hi: u64| lo + rng.below((hi - lo) as usize) as u64;
            let (nnz, ops, n) = (
                draw(10_000, 1_000_000),
                draw(10_000, 1_000_000),
                draw(0, 100),
            );
            let o = draw(100_000, 10_000_000);
            let f = (3.0 * nnz as f64 * g.draw(1.0, 0.02)).round() as u64;
            let hand = Hand {
                params: vec![("n", Param::Num(n as f64))],
                ..Hand::default()
            };
            let (factor, other) = (
                [("calls", 1), ("wall", f), ("nonzeros", nnz)],
                [("calls", 1), ("wall", o), ("nonzeros", ops)],
            );
            let tree: common::Tree = &[
                (&[], &[("wall", f + o + 1000)]),
                (&["factor"], &factor),
                (&["other"], &other),
                (&["rest"], &[("calls", 1), ("wall", 1000)]),
            ];
            hand.run(&format!("{k:02}.json"), tree)
        })
        .collect();
    let r = by_measure(&runs, "nonzeros");
    let (_, _, k, _, e, q, res) = r
        .rows
        .iter()
        .find(|r| path(&r.0) == "factor" && r.1 == "time")
        .unwrap();
    assert_eq!(*k, 12);
    assert!(close(e + *q as f64 / 1e5f64.ln(), 1.0, NOISY_FIT));
    assert!(*res < NOISY_FIT);
    assert_eq!(
        r.poor.iter().map(|p| path(&p.0)).collect::<Vec<_>>(),
        ["other"]
    );
    let skipped: Vec<_> = r
        .skipped
        .iter()
        .map(|s| (path(&s.0), s.1.as_str()))
        .collect();
    assert_eq!(
        skipped,
        [
            ("(run)".to_string(), "absent"),
            ("rest".to_string(), "absent")
        ]
    );
    assert!(text_measure(&runs, "nonzeros")
        .contains("time not following nonzeros, residual above 0.25: other"));
}

#[test]
fn fewer_than_three_values_are_skipped() {
    let runs: Vec<Run> = (0..2)
        .map(|k| {
            common::run(&[
                (&[], &[("wall", 10)]),
                (&["a"], &[("calls", 1), ("wall", 10), ("ops", k + 1)]),
            ])
        })
        .collect();
    let r = by_measure(&runs, "ops");
    assert!(r.rows.is_empty());
    assert!(r
        .skipped
        .iter()
        .any(|s| path(&s.0) == "a" && s.1 == "2 values"));
}

#[test]
fn edge_cases_in_stats_json_and_records() {
    use rsprobe_tool::json::Json;
    use rsprobe_tool::records::read;
    use rsprobe_tool::stats::{crossover_ratio, local_exponent, paired_ratio, signed_rank, Design};

    assert_eq!(local_exponent(2.0, 0, 1.0), 2.0);
    assert_eq!(signed_rank(0).1, 0.0);
    assert!(paired_ratio(&[], &[]).0.is_nan());
    assert!(crossover_ratio(&[1.0], &[1.0], &[true]).0.is_nan());

    let mut ab = vec![false; 64];
    ab[0] = true;
    let design = Design::Crossover(ab);
    assert_eq!(design.least_p(64), 1.0 / 64.0);

    assert!(Json::parse("\"\\uD800\\u0041\"").is_err());
    assert!(Json::parse("\"\x01\"").is_err());
    let cyclic = r#"{"schema":3,"params":{},"calibration":{"inner_ns":0,"outer_ns":0},"threads":1,"measures":{"calls":"exact","wall":"noisy"},"sites":[{"id":0,"name":"a","module":"m","file":"f","line":1,"level":"info"}],"nodes":[{"id":0,"parent":null,"site":null,"values":{"calls":0,"wall":0}},{"id":1,"parent":2,"site":0,"values":{"calls":1,"wall":1}},{"id":2,"parent":1,"site":0,"values":{"calls":1,"wall":1}}],"warnings":[],"warnings_dropped":0}"#;
    assert!(read("cyclic.json", cyclic).is_err());
}
