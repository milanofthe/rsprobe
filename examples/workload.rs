//! A small nested workload over a problem size and a thread count. It writes
//! its record to the file named by `RSPROBE_RECORD`, else to stdout, and with
//! `RSPROBE_TRACE` set its stream as a trace to that file; the tool's
//! round-trip tests read both, the record with each thread's values.
//! THREADS counts the calling thread, which runs the first chunk of `pairs`
//! itself while THREADS - 1 spawned threads run the others.
//!
//!     cargo run --example workload --features on -- N THREADS

use rsprobe::{add, current, max, now, scope, time, Context};
use std::hint::black_box;

const DEFAULT_N: usize = 2000;
const DEFAULT_THREADS: usize = 2;
const ITERATIONS: usize = 5;

fn assemble(n: usize) -> Vec<f64> {
    let _s = scope!("assemble");
    add!("nonzeros", n);
    (0..n).map(|i| ((i * 7919) % n) as f64).collect()
}

fn sort(v: &mut [f64]) {
    let _s = scope!("sort");
    v.sort_by(f64::total_cmp);
}

fn solve(v: &[f64]) -> f64 {
    let _s = scope!("solve");
    let mut x = 0.0;
    for _ in 0..ITERATIONS {
        let _i = scope!("iteration");
        add!("iterations", 1);
        x += v.iter().sum::<f64>();
    }
    x
}

fn pairs(v: &[f64], threads: usize) -> f64 {
    let _s = scope!("pairs");
    let h = current();
    let chunk = v.len().div_ceil(threads);
    max!("chunk", chunk);
    let task = move |c: &[f64]| {
        let _g = h.enter();
        let _t = scope!("task");
        add!("differences", c.len() * v.len());
        c.iter()
            .map(|a| v.iter().map(|b| (a - b).abs()).sum::<f64>())
            .sum::<f64>()
    };
    let mut chunks = v.chunks(chunk);
    let own = chunks.next().unwrap_or_default();
    std::thread::scope(|s| {
        let spawned: Vec<_> = chunks.map(|c| s.spawn(move || task(c))).collect();
        let sum = task(own);
        let t = now();
        let sum = sum + spawned.into_iter().map(|t| t.join().unwrap()).sum::<f64>();
        time!("join", now() - t);
        sum
    })
}

fn main() {
    let mut args = std::env::args()
        .skip(1)
        .map(|a| a.parse::<usize>().expect("arguments: N THREADS"));
    let n = args.next().unwrap_or(DEFAULT_N);
    let threads = args.next().unwrap_or(DEFAULT_THREADS);
    let trace = std::env::var_os("RSPROBE_TRACE");
    let ctx = match trace {
        Some(_) => Context::builder().stream().build(),
        None => Context::new(),
    };
    ctx.param("n", n);
    ctx.param("threads", threads);
    {
        let _on = ctx.enter();
        let mut v = assemble(n);
        sort(&mut v);
        black_box(solve(&v));
        black_box(pairs(&v, threads));
    }
    if let Some(path) = trace {
        std::fs::write(path, ctx.trace()).expect("writing the trace");
    }
    let record = ctx.record_threads();
    if !record.save().expect("writing the record") {
        println!("{record}");
    }
}
