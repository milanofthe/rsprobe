//! `compare`: two sets of records, node by node and measure by measure.

use crate::constants::{GATE_LEVEL, GATE_SHARE, MIN_EFFECT, MIN_ROUNDS};
use crate::fmt::{apart, g, interval, path, ratio};
use crate::overhead::{corrected, share, Corrected};
use crate::records::{preorder, union, Nodes, Path, Run};
use crate::stats::{log_ratios, median, Design};
use crate::Result;
use rsprobe::measure::{BUSY, POOL, WALL};
use rsprobe::units::{self, count, time};

/// A noisy measure at a node: medians in A and B, B/A per pair with its
/// interval and ln(B/A) per pair (none with too few pairs or a pair
/// without a positive value), the verdict and the node's median share of
/// the run in A.
#[derive(Clone, Debug)]
pub struct Noisy {
    pub path: Path,
    pub measure: &'static str,
    pub a: f64,
    pub b: f64,
    pub ratio: Option<(f64, f64, f64)>,
    pub d: Vec<f64>,
    pub verdict: &'static str,
    pub share: f64,
}

/// The comparison of two sets: exact measures that differ between the sets
/// (node, measure, A, B) and within a set (node, measure, set, values),
/// nodes in one set only, the noisy measures, the records per set, the
/// pairs, the design of the analysis, the coverage of its interval at that
/// number of pairs and whether the pairs are rounds (the records have the
/// same file names in both sets, as `ab` writes them).
#[derive(Clone, Debug, Default)]
pub struct Comparison {
    pub exact: Vec<(Path, &'static str, f64, f64)>,
    pub nondeterministic: Vec<(Path, &'static str, &'static str, Vec<f64>)>,
    pub structure: Vec<(Path, &'static str)>,
    pub noisy: Vec<Noisy>,
    pub rounds: (usize, usize),
    pub pairs: usize,
    pub design: Design,
    pub coverage: f64,
    pub by_round: bool,
}

fn series(set: &[Corrected], p: &Path, x: &str) -> Vec<f64> {
    set.iter()
        .map(|n| n.0.get(p).map_or(0.0, |v| v.get(x)))
        .collect()
}

fn file_name(r: &Run) -> Option<&std::ffi::OsStr> {
    std::path::Path::new(&r.file).file_name()
}

/// The comparison of record sets a and b. Record i of A is paired with
/// record i of B in name order, the first min(|A|, |B|) of each: `ab` writes
/// round k of both arms under the same name, so that a pair is a round and
/// what the round shares (drift, the state of the machine) cancels in the
/// ratio. Sets from elsewhere are paired the same way; for records that are
/// exchangeable within each set, any pairing gives the same coverage, and
/// drift between the sets stays in the interval. `order` says per pair
/// whether A ran first, as `ab` records it ([`crate::ab::order`]); it
/// selects the design ([`Design::of`]). A crossover removes the position
/// effect when the order counts allow the target coverage. Other sets
/// use the paired design. Each noisy measure gets B/A
/// with the interval of the design ([`Design::ratio`]) and the verdict
/// slower or faster where the interval lies beyond MIN_EFFECT, each by
/// itself: a diagnosis, which over many nodes falls somewhere by chance,
/// and not the gate ([`gate`]). Noisy measures added by the program (`time!`)
/// are compared as wall, busy and pool are. The share of a node is its
/// `wall` over the run's wall time, any other measure over the run's thread
/// time.
pub fn compare(a: &[Run], b: &[Run], order: Option<Vec<bool>>) -> Comparison {
    let (ca, cb): (Vec<_>, Vec<_>) = (
        a.iter().map(corrected).collect(),
        b.iter().map(corrected).collect(),
    );
    let pairs = a.len().min(b.len());
    let exact = union(a.iter().chain(b), |r| r.kind("exact"));
    let mut noisy = union(a.iter().chain(b), |r| r.kind("noisy"));
    let timed = [WALL, BUSY, POOL];
    noisy.retain(|m| !timed.contains(m));
    let all: Vec<&Corrected> = ca.iter().chain(&cb).collect();
    let design = Design::of(order, pairs);
    let (rank, coverage) = design.rank_and_coverage(pairs);
    let mut out = Comparison {
        rounds: (a.len(), b.len()),
        pairs,
        coverage,
        design,
        by_round: a.len() == b.len() && a.iter().zip(b).all(|(x, y)| file_name(x) == file_name(y)),
        ..Comparison::default()
    };
    for p in preorder(all.iter().flat_map(|n| &n.0.keys)) {
        let (in_a, in_b) = (
            ca.iter().any(|n| n.0.get(&p).is_some()),
            cb.iter().any(|n| n.0.get(&p).is_some()),
        );
        if in_a != in_b {
            out.structure.push((p, if in_a { "A" } else { "B" }));
            continue;
        }
        let mut here: Vec<&'static str> = all
            .iter()
            .filter_map(|n| n.0.get(&p))
            .flat_map(|v| v.0.iter().map(|m| m.0))
            .collect();
        here.sort();
        here.dedup();
        for &m in here.iter().filter(|m| exact.contains(*m)) {
            let (va, vb) = (series(&ca, &p, m), series(&cb, &p, m));
            for (side, vs) in [("A", &va), ("B", &vb)] {
                let mut d = vs.clone();
                d.sort_by(|x, y| x.total_cmp(y));
                d.dedup();
                if d.len() > 1 {
                    out.nondeterministic.push((p.clone(), m, side, d));
                }
            }
            let one = |v: &[f64]| v.iter().all(|x| *x == v[0]);
            if one(&va) && one(&vb) && va[0] != vb[0] {
                out.exact.push((p.clone(), m, va[0], vb[0]));
            }
        }
        let xs = timed
            .into_iter()
            .chain(here.iter().copied().filter(|m| noisy.contains(m)));
        for x in xs {
            let (va, vb) = (series(&ca, &p, x), series(&cb, &p, x));
            let (ma, mb) = (median(&va), median(&vb));
            if !(ma > 0.0 && mb > 0.0) {
                continue;
            }
            let at = |n: &Nodes| n.get(&p).cloned().unwrap_or_default();
            let share = median(
                &ca.iter()
                    .map(|(n, run)| share(&at(n), run, x))
                    .collect::<Vec<_>>(),
            );
            let (path, measure, ratio, verdict) = (p.clone(), x, None, "too few pairs");
            let mut row = Noisy {
                path,
                measure,
                a: ma,
                b: mb,
                ratio,
                d: Vec::new(),
                verdict,
                share,
            };
            let (va, vb) = (&va[..pairs], &vb[..pairs]);
            if pairs >= MIN_ROUNDS && va.iter().chain(vb).any(|v| *v <= 0.0) {
                row.verdict = "zero in a pair";
            } else if pairs >= MIN_ROUNDS {
                row.d = log_ratios(va, vb);
                let (r, lo, hi) = out.design.interval_with_rank(&row.d, rank);
                row.verdict = match () {
                    _ if lo > 1.0 + MIN_EFFECT => "slower",
                    _ if hi < 1.0 / (1.0 + MIN_EFFECT) => "faster",
                    _ => "within noise",
                };
                row.ratio = Some((r, lo, hi));
            }
            out.noisy.push(row);
        }
    }
    out
}

type Hypothesis = (usize, usize);

/// The verdict of the gate on a case: the smallest adjusted p-value of
/// its hypotheses, whether it is at most GATE_LEVEL, and the nodes named
/// by testing down the tree ([`gate`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Verdict {
    pub p: f64,
    pub fails: bool,
    pub named: Vec<Path>,
}

/// The gate over the cases: passed at the screen of `ab` with the smallest
/// p-value of the screen ([`crate::ab::staged`]), or per case the verdict
/// of the test on all rounds, none for a case without hypotheses or where
/// the rounds cannot reach GATE_LEVEL.
#[derive(Clone, Debug, PartialEq)]
pub enum Gate {
    Screen(f64),
    Test(Vec<Option<Verdict>>),
}

impl Gate {
    /// Whether a case fails.
    pub fn fails(&self) -> bool {
        matches!(self, Gate::Test(v) if v.iter().flatten().any(|v| v.fails))
    }
}

fn hypotheses(cases: &[&Comparison], keep: impl Fn(usize, &Noisy) -> bool) -> Vec<Hypothesis> {
    let mut out = Vec::new();
    for (c, x) in cases.iter().enumerate() {
        for (i, n) in x.noisy.iter().enumerate() {
            if n.measure == WALL && !n.d.is_empty() && keep(c, n) {
                out.push((c, i));
            }
        }
    }
    out
}

fn family(cases: &[&Comparison]) -> Vec<Hypothesis> {
    hypotheses(cases, |_, n| n.path.is_empty() || n.share >= GATE_SHARE)
}

fn adjusted(cases: &[&Comparison], h: &[Hypothesis], margin: f64) -> Result<Vec<f64>> {
    let Some(&(first, _)) = h.first() else {
        return Ok(Vec::new());
    };
    let c = cases[first];
    if h.iter()
        .any(|&(k, _)| cases[k].pairs != c.pairs || cases[k].design != c.design)
    {
        return Err("the cases of a gate need the same rounds".into());
    }
    let d: Vec<Vec<f64>> = h
        .iter()
        .map(|&(k, i)| cases[k].noisy[i].d.clone())
        .collect();
    Ok(c.design.max_t(&d, margin))
}

/// The p-value of the screen of `ab`: the smallest p-value of the family
/// by max-T at margin 0; none without hypotheses.
pub fn screen(cases: &[&Comparison]) -> Result<Option<f64>> {
    let p = adjusted(cases, &family(cases), 0.0)?;
    Ok(p.into_iter().reduce(f64::min))
}

/// The gate over the cases of one `ab` run, which share their rounds and
/// their design. One max-T ([`Design::max_t`]) over the family of all
/// cases tests per hypothesis that B/A of the wall time is at most 1 +
/// MIN_EFFECT, and a case fails where one of its adjusted p-values is at
/// most GATE_LEVEL, so that the chance of a false gate over all cases and
/// hypotheses stays at GATE_LEVEL. The nodes are named by testing down the
/// tree (Meinshausen, Biometrika 95, 2008; Goeman and Solari, Ann. Statist.
/// 38, 2010): the children of every rejected node join the hypotheses, and
/// max-T over the larger set runs again until it rejects nothing new.
/// Nothing below the family is rejected before something in it, so the
/// descent leaves the verdict of the first test and only adds names, with
/// the chance of naming a node that is not slower held at GATE_LEVEL.
pub fn gate(cases: &[&Comparison]) -> Result<Vec<Option<Verdict>>> {
    let margin = (1.0 + MIN_EFFECT).ln();
    let start = family(cases);
    let first = adjusted(cases, &start, margin)?;
    let reachable = start.first().is_some_and(|&(c, _)| {
        let c = cases[c];
        c.design.least_p(c.pairs) <= GATE_LEVEL
    });
    if !reachable {
        return Ok(vec![None; cases.len()]);
    }
    let (mut active, mut p, mut named) = (start.clone(), first.clone(), Vec::new());
    loop {
        let new: Vec<Hypothesis> = active
            .iter()
            .zip(&p)
            .filter(|(h, p)| **p <= GATE_LEVEL && !named.contains(*h))
            .map(|(h, _)| *h)
            .collect();
        if new.is_empty() {
            break;
        }
        let up = |c: usize, n: &Noisy| {
            new.iter().any(|&(k, i)| {
                let parent = &cases[k].noisy[i].path;
                k == c && n.path.len() == parent.len() + 1 && n.path.starts_with(parent)
            })
        };
        let below: Vec<Hypothesis> = hypotheses(cases, up)
            .into_iter()
            .filter(|h| !active.contains(h))
            .collect();
        active.extend(below);
        named.extend(new);
        p = adjusted(cases, &active, margin)?;
    }
    let verdict = |c: usize| {
        let at = start.iter().zip(&first).filter(|(h, _)| h.0 == c);
        let p = at.map(|(_, p)| *p).reduce(f64::min)?;
        let named = named.iter().filter(|h| h.0 == c);
        Some(Verdict {
            p,
            fails: p <= GATE_LEVEL,
            named: named
                .map(|&(c, i)| cases[c].noisy[i].path.clone())
                .collect(),
        })
    };
    Ok((0..cases.len()).map(verdict).collect())
}

fn gate_text(gate: &Gate, case: usize) -> String {
    let v = match gate {
        Gate::Screen(p) => return format!("passes at the screen (p {} at 0%)", g(*p, 4)),
        Gate::Test(v) => &v[case],
    };
    let Some(v) = v else {
        return "no verdict".into();
    };
    let at: Vec<String> = v.named.iter().map(path).collect();
    format!(
        "{} (p {}){}{}",
        if v.fails { "fails" } else { "passes" },
        g(v.p, 4),
        if at.is_empty() { "" } else { " at " },
        at.join(", ")
    )
}

/// The comparison as text, with the gate.
pub fn text(c: &Comparison, gate: &Gate) -> String {
    let mut out = vec![
        format!(
            "A {} records, B {} records, {} pairs {}.",
            c.rounds.0,
            c.rounds.1,
            c.pairs,
            match c.by_round {
                true => "by round (the same record names)",
                false => "in name order (the record names differ, so a pair is not a round)",
            }
        ),
        "exact measures, A -> B:".into(),
    ];
    for (p, m, x, y) in &c.exact {
        let xy = apart(&[*x, *y], |v| count(v).to_string());
        out.push(format!("  {:<32} {m:<12} {} -> {}", path(p), xy[0], xy[1]));
    }
    if c.exact.is_empty() {
        out.push("  no difference".into());
    }
    for (p, m, side, vs) in &c.nondeterministic {
        let vs = apart(vs, |v| count(v).to_string());
        out.push(format!(
            "  {:<32} {m:<12} differs within {side}: {}",
            path(p),
            vs.join(" ")
        ));
    }
    if !c.structure.is_empty() {
        out.push("structure:".into());
        out.extend(
            c.structure
                .iter()
                .map(|(p, s)| format!("  {:<32} only in {s}", path(p))),
        );
    }
    out.push(format!(
        "noisy measures, median over records; {}; each verdict by itself, a diagnosis not adjusted for the number of nodes:",
        method(c)
    ));
    out.push(format!(
        "  {:<32} {:<9} {:>10} {:>10} {:>7} {:>17} {:>7}  verdict",
        "node", "", "A", "B", "B/A", "interval", "share"
    ));
    for n in &c.noisy {
        out.push(format!(
            "  {:<32} {:<9} {:>10} {:>10} {:>7} {:>17} {:>7}  {}",
            path(&n.path),
            n.measure,
            time(n.a),
            time(n.b),
            ratio(n.ratio.map(|r| r.0)),
            interval(n.ratio.map(|r| (r.1, r.2))),
            units::share(n.share),
            n.verdict
        ));
    }
    out.push(format!("gate: {}", gate_text(gate, 0)));
    out.push(rule(&[c]));
    out.join("\n")
}

fn method(c: &Comparison) -> String {
    let coverage = g(100.0 * c.coverage, 4);
    let interval = match &c.design {
        _ if c.pairs < MIN_ROUNDS => {
            format!("B/A per pair with an interval from {MIN_ROUNDS} pairs on")
        }
        Design::Paired => format!(
            "B/A per pair, Hodges-Lehmann estimate with its {coverage}% Wilcoxon signed-rank interval"
        ),
        Design::Crossover(ab) => {
            let first = ab.iter().filter(|x| **x).count();
            format!(
                "B/A as a two-period crossover of {first} rounds AB and {} BA, half the Hodges-Lehmann shift of ln(second/first) between them with its {coverage}% Mann-Whitney interval, which the position within a round does not move",
                c.pairs - first
            )
        }
    };
    format!(
        "{interval}; slower or faster where the interval lies beyond {}%",
        g(100.0 * MIN_EFFECT, 6)
    )
}

fn rule(cases: &[&Comparison]) -> String {
    let Some(c) = cases.first() else {
        return String::new();
    };
    let (test, patterns) = match &c.design {
        Design::Paired => (
            "signed-rank",
            format!("2^{} swaps within the rounds", c.pairs),
        ),
        Design::Crossover(_) => (
            "Mann-Whitney",
            "assignments of the rounds to the orders".into(),
        ),
    };
    let over = match cases.len() {
        1 => String::new(),
        k => format!(" of the {k} cases"),
    };
    let least = c.design.least_p(c.pairs);
    let none = match least > GATE_LEVEL {
        true => format!(
            "; {} pairs give p-values of {} at the least, so the gate gives no verdict",
            c.pairs,
            g(least, 4)
        ),
        false => String::new(),
    };
    format!(
        "gate rule: fails where the wall time of the run or of a node of at least {}% of the run in A is slower by more than {}%, at p <= {} by max-T over the {} hypotheses{over} with the {test} statistic over the {patterns}; below a failing node its children are tested in turn and named{none}",
        g(100.0 * GATE_SHARE, 6),
        g(100.0 * MIN_EFFECT, 6),
        g(GATE_LEVEL, 4),
        family(cases).len(),
    )
}

/// One line per (name, comparison): the run's wall time (the root's) with
/// its verdict, the number of exact differences and the gate over the
/// cases.
pub fn table(cases: &[(String, Comparison)], gate: &Gate) -> String {
    let mut out = vec![
        format!(
            "run wall time, median over records; {}:",
            cases.first().map_or(String::new(), |c| method(&c.1))
        ),
        format!(
            "{:<16} {:>10} {:>10} {:>7} {:>17} {:<13} {:>5}  gate",
            "case", "A", "B", "B/A", "interval", "verdict", "exact"
        ),
    ];
    for (k, (n, c)) in cases.iter().enumerate() {
        let run = c
            .noisy
            .iter()
            .find(|r| r.path.is_empty() && r.measure == WALL);
        let (a, b, r, verdict) = run.map_or((0.0, 0.0, None, "no run time"), |r| {
            (r.a, r.b, r.ratio, r.verdict)
        });
        out.push(format!(
            "{n:<16} {:>10} {:>10} {:>7} {:>17} {verdict:<13} {:>5}  {}",
            time(a),
            time(b),
            ratio(r.map(|r| r.0)),
            interval(r.map(|r| (r.1, r.2))),
            c.exact.len() + c.structure.len(),
            gate_text(gate, k)
        ));
    }
    out.push(rule(&cases.iter().map(|c| &c.1).collect::<Vec<_>>()));
    out.join("\n")
}
