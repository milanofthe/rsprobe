//! `ab` over several configurations, with this test's binary as the command:
//! `ab fake FACTOR N` writes a record with a root of N us times FACTOR and an
//! exact measure `n` = N to RSPROBE_RECORD.

mod common;

use rsprobe_tool::ab::{case, order as order_of, schedule, POSITION};
use rsprobe_tool::constants::SCREEN_ROUNDS;
use std::process::Command;

fn fake(args: &[String]) {
    let (f, n): (f64, u64) = (args[0].parse().unwrap(), args[1].parse().unwrap());
    let r = common::Hand::default().record(&[
        (&[], &[("wall", (1000.0 * n as f64 * f).round() as u64)]),
        (&["w"], &[("calls", 1), ("n", n)]),
    ]);
    std::fs::write(std::env::var("RSPROBE_RECORD").unwrap(), r.to_string()).unwrap();
}

fn one_table_across_cases() {
    let out = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("ab-cases");
    _ = std::fs::remove_dir_all(&out);
    let me = std::env::current_exe().unwrap();
    let me = me.to_str().unwrap();
    let run = Command::new(env!("CARGO_BIN_EXE_rsprobe"))
        .args([
            "ab",
            "--rounds",
            "12",
            "--out",
            out.to_str().unwrap(),
            "--case",
            "small=10",
            "--case",
            "large=100",
        ])
        .args(["--", me, "fake", "1", "::", me, "fake", "2"])
        .output()
        .unwrap();
    let text = String::from_utf8(run.stdout).unwrap();
    assert_eq!(run.status.code(), Some(1), "{text}");
    assert!(text.contains("round 12/12 large b"));
    assert!(
        text.contains("so ab runs on to 12 rounds"),
        "B is slower in every round of the screen"
    );
    let lines: Vec<&str> = text.lines().collect();
    let at = lines.iter().position(|l| l.starts_with("case")).unwrap();
    let rows: Vec<Vec<&str>> = lines[at + 1..lines.len() - 1]
        .iter()
        .map(|l| l.split_whitespace().collect())
        .collect();
    let b_takes_twice_a = "B takes twice the time of A at every size";
    assert_eq!(
        rows[0][..6],
        ["small", "10.0", "us", "20.0", "us", "2.000"],
        "{b_takes_twice_a}"
    );
    assert_eq!(
        rows[1][..6],
        ["large", "100", "us", "200", "us", "2.000"],
        "{b_takes_twice_a}"
    );
    for r in &rows {
        assert_eq!(
            r[8..],
            ["slower", "0", "fails", "(p", "0.001082)", "at", "(run)"],
            "both cases are slower in every round, the smallest p-value of 6 and 6 rounds"
        );
    }
    let positions = |arm: &str| std::fs::read_to_string(out.join("large").join(arm).join(POSITION));
    let (a, b) = (positions("a").unwrap(), positions("b").unwrap());
    let first: Vec<bool> = a.lines().map(|l| l == "1").collect();
    let order = text.lines().filter(|l| l.contains(" order "));
    assert_eq!(
        first,
        order.map(|l| l.ends_with("order a b")).collect::<Vec<_>>(),
        "the positions are those printed per round"
    );
    assert!(a.lines().zip(b.lines()).all(|(x, y)| x != y));
    assert_eq!(
        order_of(&out.join("large/a"), &out.join("large/b")).unwrap(),
        Some(first)
    );
    let records = |d: &str| std::fs::read_dir(out.join(d)).unwrap().count();
    assert_eq!(
        records("large/b"),
        12 + 1,
        "twelve records and the positions"
    );
    std::fs::remove_dir_all(&out).unwrap();
}

fn too_few_rounds() {
    let me = std::env::current_exe().unwrap();
    let me = me.to_str().unwrap();
    let rounds = (SCREEN_ROUNDS - 1).to_string();
    let run = Command::new(env!("CARGO_BIN_EXE_rsprobe"))
        .args(["ab", "--rounds", &rounds, "--", me, "fake", "1", "1"])
        .args(["::", me, "fake", "2", "1"])
        .output()
        .unwrap();
    assert_eq!(run.status.code(), Some(2));
    assert!(run.stdout.is_empty(), "no round runs");
}

fn order_rotates() {
    let arms = ["a", "b", "c"];
    let s = schedule(12, &arms, 1);
    assert_eq!(s, schedule(12, &arms, 1));
    for order in &s {
        let mut o = order.clone();
        o.sort();
        assert_eq!(o, ["a", "b", "c"]);
    }
    for block in s.chunks(3) {
        for i in 0..3 {
            let mut at: Vec<&str> = block.iter().map(|o| o[i]).collect();
            at.sort();
            assert_eq!(
                at,
                ["a", "b", "c"],
                "each block of three rounds puts every arm once in every position"
            );
        }
    }
    assert!(s.iter().any(|o| *o != s[0]));
    assert_ne!(s, schedule(12, &arms, 2));
}

fn case_syntax() {
    assert_eq!(
        case("n=1000 --threads 4").unwrap(),
        (
            "n".into(),
            vec!["1000".into(), "--threads".into(), "4".into()]
        )
    );
    assert_eq!(
        case(r#"x=a 'b c' "d \"e\"" f\ g"#).unwrap().1,
        ["a", "b c", "d \"e\"", "f g"]
    );
    assert!(case("no-equals").is_err());
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("fake") {
        return fake(&args[1..]);
    }
    for (name, test) in [
        ("one_table_across_cases", one_table_across_cases as fn()),
        ("too_few_rounds", too_few_rounds),
        ("order_rotates", order_rotates),
        ("case_syntax", case_syntax),
    ] {
        test();
        println!("test {name} ... ok");
    }
}
