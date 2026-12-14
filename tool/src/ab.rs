//! `ab`: two commands run alternately, each writing one record per round.

use crate::compare::{compare, gate, screen, Comparison, Gate};
use crate::constants::{SCREEN_LEVEL, SCREEN_ROUNDS, SEED};
use crate::fmt::g;
use crate::stats::Rng;
use crate::{load_set, Result};
use rsprobe::units::time;
use std::path::PathBuf;
use std::process::Command;
use std::time::Instant;

/// `NAME=ARGS` as (NAME, ARGS split as a POSIX shell does).
pub fn case(text: &str) -> Result<(String, Vec<String>)> {
    match text.split_once('=') {
        Some((name, args)) if !name.is_empty() => Ok((name.into(), split(args)?)),
        _ => Err(format!("expected --case NAME=ARGS, got '{text}'")),
    }
}

/// Words as a POSIX shell splits them: blanks separate, single quotes keep
/// everything, double quotes keep all but `\"` and `\\`, a backslash
/// outside quotes keeps the next character.
pub fn split(text: &str) -> Result<Vec<String>> {
    let (mut out, mut word, mut open) = (Vec::new(), None::<String>, None::<char>);
    let mut cs = text.chars();
    while let Some(c) = cs.next() {
        match (open, c) {
            (None, c) if c.is_whitespace() => out.extend(word.take()),
            (None, '\'' | '"') => {
                open = Some(c);
                word.get_or_insert_with(String::new);
            }
            (Some(q), c) if c == q => open = None,
            (None, '\\') | (Some('"'), '\\') => {
                let w = word.get_or_insert_with(String::new);
                match cs.next() {
                    Some(n) if open.is_none() || n == '"' || n == '\\' => w.push(n),
                    Some(n) => w.extend(['\\', n]),
                    None => return Err("no escaped character".into()),
                }
            }
            (_, c) => word.get_or_insert_with(String::new).push(c),
        }
    }
    if open.is_some() {
        return Err("no closing quotation".into());
    }
    out.extend(word);
    Ok(out)
}

/// The order of the arms in each round: rotations of arms, in blocks of
/// len(arms) rounds that hold each rotation once, in an order drawn per
/// block with the seed. Over a whole block each arm runs once in each
/// position.
pub fn schedule<T: Clone>(rounds: usize, arms: &[T], seed: u64) -> Vec<Vec<T>> {
    let mut rng = Rng::new(seed);
    let mut out = Vec::new();
    while out.len() < rounds && !arms.is_empty() {
        let mut shifts: Vec<usize> = (0..arms.len()).collect();
        rng.shuffle(&mut shifts);
        out.extend(
            shifts
                .into_iter()
                .map(|k| [&arms[k..], &arms[..k]].concat()),
        );
    }
    out.truncate(rounds);
    out
}

/// The file in a set's directory that holds, per record in name order, the
/// position of its run in the round: 1 or 2.
pub const POSITION: &str = "position";

/// Per pair whether A ran first, from the POSITION files of the sets a and
/// b; none where either is not a directory or has none.
pub fn order(a: &std::path::Path, b: &std::path::Path) -> Result<Option<Vec<bool>>> {
    if !(a.is_dir() && b.is_dir()) {
        return Ok(None);
    }
    let read = |d: &std::path::Path| match std::fs::read_to_string(d.join(POSITION)) {
        Ok(t) => Ok(Some(t.lines().map(|l| l.trim() == "1").collect::<Vec<_>>())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", d.join(POSITION).display())),
    };
    match (read(a)?, read(b)?) {
        (Some(x), Some(y)) if x.len() == y.len() && x.iter().zip(&y).all(|(x, y)| x != y) => {
            Ok(Some(x))
        }
        (Some(_), Some(_)) => Err(format!(
            "the {POSITION} files of {} and {} do not put one run first in each round",
            a.display(),
            b.display()
        )),
        _ => Ok(None),
    }
}

/// The comparisons of the cases, by name.
pub type Cases = Vec<(String, Comparison)>;

/// The two stages of `ab` over the given rounds. `to(n, screen)` runs the
/// rounds up to n and compares the cases over all n, first with n =
/// SCREEN_ROUNDS, and again with n = rounds and the p-value of the screen
/// where that is at most SCREEN_LEVEL. The gate passes at the screen where
/// its p-value ([`screen`]) lies above SCREEN_LEVEL; otherwise [`gate`]
/// decides on all rounds, also with rounds = SCREEN_ROUNDS, and on the
/// SCREEN_ROUNDS rounds where the screen has no hypothesis. The gate fails
/// only where the test on all rounds rejects, so that its rate of false
/// gates stays at GATE_LEVEL whatever the screen does. Returns the
/// comparisons of the last stage and the gate.
pub fn staged(
    rounds: usize,
    mut to: impl FnMut(usize, Option<f64>) -> Result<Cases>,
) -> Result<(Cases, Gate)> {
    let mut cs = to(SCREEN_ROUNDS.min(rounds), None)?;
    let p = screen(&all(&cs))?;
    match p {
        Some(p) if p > SCREEN_LEVEL => return Ok((cs, Gate::Screen(p))),
        Some(p) if rounds > SCREEN_ROUNDS => cs = to(rounds, Some(p))?,
        _ => {}
    }
    let gate = gate(&all(&cs))?;
    Ok((cs, Gate::Test(gate)))
}

/// The comparisons of the cases without their names.
pub fn all(cases: &Cases) -> Vec<&Comparison> {
    cases.iter().map(|c| &c.1).collect()
}

/// Runs `CMD_A :: CMD_B` (argv split at `::`) alternately for the given
/// rounds, at least SCREEN_ROUNDS, in the two stages of [`staged`], A and B
/// in the order of [`schedule`] printed per round, each with RSPROBE_RECORD
/// set to its record's path under out (a new temporary directory by
/// default), and prints a line per finished run and the result of the
/// screen. Each set's directory gets the POSITION of its runs. With cases,
/// (NAME, ARGS) pairs, a round runs each case in turn, its ARGS appended to
/// both commands and its records under out/NAME. Returns per case its name
/// ("" without cases) and the comparison of its sets, and the gate.
pub fn run(
    rounds: usize,
    argv: &[String],
    out: Option<&str>,
    cases: &[(String, Vec<String>)],
) -> Result<(Cases, Gate)> {
    let usage = || "expected CMD_A :: CMD_B".to_string();
    let i = argv.iter().position(|a| a == "::").ok_or_else(usage)?;
    let arms = [("a", &argv[..i]), ("b", &argv[i + 1..])];
    if arms.iter().any(|a| a.1.is_empty()) {
        return Err(usage());
    }
    if rounds < SCREEN_ROUNDS {
        return Err(format!(
            "--rounds {rounds}: ab runs a screen of {SCREEN_ROUNDS} rounds first"
        ));
    }
    let one = [(String::new(), Vec::new())];
    let cases = if cases.is_empty() { &one[..] } else { cases };
    if (1..cases.len()).any(|k| cases[..k].iter().any(|c| c.0 == cases[k].0)) {
        return Err("case names repeat".into());
    }
    let out = match out {
        Some(o) => PathBuf::from(o),
        None => {
            let t = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            std::env::temp_dir().join(format!(
                "rsprobe-ab-{}-{}",
                std::process::id(),
                t.as_nanos()
            ))
        }
    };
    let dir = |c: &str, arm: &str| out.join(c).join(arm);
    for (c, _) in cases {
        for (arm, _) in &arms {
            std::fs::create_dir_all(dir(c, arm))
                .map_err(|e| format!("{}: {e}", dir(c, arm).display()))?;
        }
    }
    let schedule = schedule(rounds, &arms, SEED);
    let mut done = 0;
    let stage = |to: usize, screen: Option<f64>| -> Result<Cases> {
        if let Some(p) = screen {
            println!(
                "screen of {done} rounds: p {} at 0%, at most {SCREEN_LEVEL}, so ab runs on to {to} rounds",
                g(p, 4)
            );
        }
        for (k, order) in schedule.iter().enumerate().take(to).skip(done) {
            let names: Vec<&str> = order.iter().map(|a| a.0).collect();
            println!("round {}/{rounds} order {}", k + 1, names.join(" "));
            for (c, args) in cases {
                for (arm, cmd) in order {
                    let path = dir(c, arm).join(format!("{k:04}.json"));
                    let all: Vec<&String> = cmd.iter().chain(args).collect();
                    let line = all.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(" ");
                    let t = Instant::now();
                    let status = Command::new(all[0])
                        .args(&all[1..])
                        .env(rsprobe::RECORD_ENV, &path)
                        .status();
                    match status {
                        Ok(s) if s.success() => {}
                        Ok(s) => return Err(format!("{line}: {s}")),
                        Err(e) => return Err(format!("{line}: {e}")),
                    }
                    if !path.exists() {
                        return Err(format!("{line} wrote no record to {}", rsprobe::RECORD_ENV));
                    }
                    let case = if c.is_empty() {
                        String::new()
                    } else {
                        format!("{c} ")
                    };
                    let ns = t.elapsed().as_nanos() as f64;
                    println!("round {}/{rounds} {case}{arm:<2} {}", k + 1, time(ns));
                }
            }
        }
        done = to;
        let mut out = Vec::new();
        for (c, _) in cases {
            let (a, b) = (dir(c, "a"), dir(c, "b"));
            for (arm, _) in &arms {
                let at = |o: &Vec<(&str, &[String])>| {
                    o.iter().position(|x| x.0 == *arm).unwrap_or(0) + 1
                };
                let text: String = schedule[..to]
                    .iter()
                    .map(|o| format!("{}\n", at(o)))
                    .collect();
                let path = dir(c, arm).join(POSITION);
                std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
            }
            let ab = order(&a, &b)?;
            out.push((c.clone(), compare(&load_set(&[&a])?, &load_set(&[&b])?, ab)));
        }
        Ok(out)
    };
    let result = staged(rounds, stage)?;
    println!("records in {}", out.display());
    Ok(result)
}
