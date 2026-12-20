//! Tree structure, threads and handles, the threshold and the record.
#![cfg(feature = "on")]

use rsprobe::{add, current, scope, time, warn, Buffer, Context, Level, Param, Record};

fn leaf() {
    let _s = scope!("leaf");
    add!("items", 2);
}

#[test]
fn nested_and_repeated_scopes() {
    let ctx = Context::new();
    {
        let _on = ctx.enter();
        for _ in 0..3 {
            let _a = scope!("a");
            leaf();
            leaf();
        }
        let _b = scope!("b");
        leaf();
        add!("nested", {
            leaf();
            1
        });
    }
    let r = ctx.record();
    let calls = |p: &[&str]| r.nodes[r.find(p).unwrap() as usize].get("calls");
    assert_eq!(r.nodes.len(), 5);
    assert_eq!(calls(&["a"]), 3);
    assert_eq!(calls(&["a", "leaf"]), 6);
    assert_eq!(calls(&["b"]), 1);
    assert_eq!(calls(&["b", "leaf"]), 2);
    assert_eq!(r.nodes[r.find(&["b"]).unwrap() as usize].get("nested"), 1);
    assert_eq!(
        r.nodes[r.find(&["a", "leaf"]).unwrap() as usize].get("items"),
        12
    );
    assert_eq!(r.nodes[0].get("calls"), 0);
    assert_eq!(r.threads, 1);
}

#[test]
fn threads_and_handles_sum_under_their_node() {
    let ctx = Context::new();
    {
        let _on = ctx.enter();
        let _p = scope!("par");
        let h = current();
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(move || {
                    let _g = h.enter();
                    for _ in 0..10 {
                        leaf();
                    }
                });
            }
        });
        let _inline_task = h.enter();
        leaf();
    }
    let r = ctx.record();
    let leaf = &r.nodes[r.find(&["par", "leaf"]).unwrap() as usize];
    assert_eq!(leaf.get("calls"), 41);
    assert_eq!(leaf.get("items"), 82);
    assert_eq!(r.nodes.len(), 3);
    assert_eq!(r.threads, 5);
}

#[test]
fn a_time_is_a_noisy_measure_summed_as_a_count() {
    let ctx = Context::new();
    {
        let _on = ctx.enter();
        let _s = scope!("a");
        for ns in [100, 250] {
            time!("wait", ns);
        }
        time!(DEBUG, "fine", 1);
        add!("items", 2);
    }
    let r = ctx.record();
    assert_eq!(r.nodes[r.find(&["a"]).unwrap() as usize].get("wait"), 350);
    let kind = |m: &str| r.measures.iter().find(|x| x.0 == m).map(|x| x.1);
    assert_eq!(
        (kind("wait"), kind("items"), kind("fine")),
        (Some(false), Some(true), None)
    );
    let v: serde_json::Value = serde_json::from_str(&r.to_string()).unwrap();
    assert_eq!(v["measures"]["wait"], "noisy");
}

#[test]
fn below_threshold_records_nothing() {
    let ctx = Context::new();
    {
        let _on = ctx.enter();
        let _s = scope!(DEBUG, "fine");
        add!(TRACE, "steps", 1);
    }
    let r = ctx.record();
    assert_eq!(r.nodes.len(), 1);
    assert_eq!(r.measures.len(), 3);
}

#[test]
fn no_context_records_nothing() {
    let _s = scope!("orphan");
    add!("orphan", 1);
    let _g = current().enter();
    let _t = scope!("orphan");
}

#[test]
fn record_parses_and_round_trips() {
    let ctx = Context::new();
    ctx.param("n", 1000);
    let tol = 1e-9;
    ctx.param("tol", tol);
    ctx.param("case", "a \"quoted\"\nname");
    {
        let _on = ctx.enter();
        let _a = scope!("a");
        add!("big", u64::MAX / 3);
        leaf();
    }
    let r = ctx.record();
    let v: serde_json::Value = serde_json::from_str(&r.to_string()).unwrap();
    assert_eq!(v["schema"], 3);
    assert_eq!(v["params"]["n"].as_f64(), Some(1000.0));
    assert_eq!(v["params"]["tol"].as_f64(), Some(tol));
    assert_eq!(v["params"]["case"], "a \"quoted\"\nname");
    assert_eq!(
        v["calibration"]["inner_ns"].as_f64(),
        Some(r.calibration.inner_ns)
    );
    assert_eq!(
        v["calibration"]["outer_ns"].as_f64(),
        Some(r.calibration.outer_ns)
    );
    assert_eq!(v["threads"], 1);
    assert_eq!(v["measures"]["calls"], "exact");
    assert_eq!(v["measures"]["wall"], "noisy");
    assert_eq!(v["measures"]["items"], "exact");
    let nodes = v["nodes"].as_array().unwrap();
    assert_eq!(nodes.len(), r.nodes.len());
    for (i, n) in r.nodes.iter().enumerate() {
        assert_eq!(nodes[i]["parent"].as_u64(), n.parent.map(u64::from));
        assert_eq!(nodes[i]["site"].as_u64(), n.site.map(u64::from));
        for (m, x) in &n.values {
            assert_eq!(nodes[i]["values"][m].as_u64(), Some(*x));
        }
    }
    let sites = v["sites"].as_array().unwrap();
    assert_eq!(sites.len(), 2);
    assert!(sites
        .iter()
        .any(|s| s["name"] == "leaf" && s["level"] == "info"));
    assert_eq!(r.params[2].1, Param::Str("a \"quoted\"\nname".into()));
}

#[test]
fn calibration_is_timed() {
    let c = Context::new().record().calibration;
    assert!(c.inner_ns + c.outer_ns > 0.0, "{c:?}");
}

#[test]
fn a_scope_outliving_its_context_records_nothing() {
    let a = Context::new();
    let on = a.enter();
    let stale = scope!("stale");
    drop(on);
    drop(a);
    let b = Context::new();
    let _on = b.enter();
    drop(stale);
    let r = b.record();
    assert_eq!(r.nodes.len(), 1);
    assert_eq!(r.nodes[0].get("calls"), 0);
}

#[test]
fn guards_dropped_out_of_order_leave_no_context_current() {
    let ctx = Context::new();
    let on = ctx.enter();
    let g = current().enter();
    drop(on);
    drop(g);
    let s = scope!("after");
    add!("after", 1);
    rsprobe::info!("after");
    let _h = current().enter();
    drop(s);
    let r = ctx.record();
    assert_eq!(r.nodes.len(), 1);
    assert!(r.find(&["after"]).is_none());
}

#[test]
fn a_handle_entered_where_its_context_is_current_only_moves_the_node() {
    let ctx = Context::new();
    let on = ctx.enter();
    {
        let _a = scope!("a");
        let h = current();
        let _b = scope!("b");
        let _issued_task = h.enter();
        let _t = scope!("task");
    }
    drop(on);
    let r = ctx.record();
    let (a, t) = (r.find(&["a"]).unwrap(), r.find(&["a", "task"]).unwrap());
    assert!(r.find(&["a", "b", "task"]).is_none());
    assert_eq!(r.nodes[a as usize].get("calls"), 1);
    assert_eq!(r.nodes[t as usize].get("calls"), 1);
    assert_eq!(r.nodes[a as usize].get("busy"), 0);
    assert_eq!(r.nodes[t as usize].get("busy"), 0);
    assert_eq!(r.nodes[a as usize].get("tasks"), 0);
    assert_eq!(r.nodes[a as usize].get("pool"), 0);
}

fn a_task_on_a_worker(threshold: Level) -> (Record, Vec<String>) {
    let buffer = Buffer::default();
    let ctx = Context::builder()
        .threshold(threshold)
        .sink(buffer.clone())
        .build();
    {
        let _on = ctx.enter();
        let _s = scope!(WARN, "section");
        let h = current();
        std::thread::spawn(move || {
            let _task = h.enter();
            let _w = scope!(WARN, "work");
            add!(WARN, "items", 3);
            warn!("small pivot");
        })
        .join()
        .unwrap();
    }
    let mut paths = Vec::new();
    buffer.drain(|_, path| paths.push(path.to_string()));
    (ctx.record(), paths)
}

#[test]
fn a_task_in_a_context_at_warn_records_its_scopes_and_not_its_timing() {
    let (info, info_paths) = a_task_on_a_worker(Level::INFO);
    let (warn, warn_paths) = a_task_on_a_worker(Level::WARN);
    for r in [&info, &warn] {
        let at = |p: &[&str], m: &str| r.nodes[r.find(p).unwrap() as usize].get(m);
        assert_eq!(r.nodes.len(), 3);
        assert_eq!(at(&["section"], "calls"), 1);
        assert_eq!(at(&["section", "work"], "calls"), 1);
        assert_eq!(at(&["section", "work"], "worker_calls"), 1);
        assert_eq!(at(&["section", "work"], "items"), 3);
        assert_eq!(r.warnings.len(), 1);
    }
    assert_eq!(warn_paths, ["section/work"]);
    assert_eq!(warn_paths, info_paths);
    let section = info.find(&["section"]).unwrap() as usize;
    assert_eq!(info.nodes[section].get("tasks"), 1);
    let json = warn.to_string();
    for m in ["pool", "tasks"] {
        assert!(!json.contains(&format!("\"{m}\"")), "{m} in {json}");
    }
}

#[test]
fn add_dropping_guard_and_context_in_value_is_safe() {
    let ctx = Context::new();
    let on = ctx.enter();
    let mut cell = Some((on, ctx));
    add!("x", {
        drop(cell.take());
        1u64
    });
}

#[test]
fn out_of_order_scope_drops_do_not_strand_current_node() {
    let ctx = Context::new();
    {
        let _on = ctx.enter();
        let a = scope!("a");
        let b = scope!("b");
        drop(a);
        drop(b);
        let _c = scope!("c");
    }
    let r = ctx.record();
    assert!(r.find(&["c"]).is_some(), "c must sit under root");
    assert!(r.find(&["a", "c"]).is_none());
}

#[test]
fn panicking_clock_leaves_context_state_clean() {
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    static FAIL: AtomicBool = AtomicBool::new(false);
    fn flaky_clock() -> u64 {
        if FAIL.load(Relaxed) {
            panic!("clock failure");
        }
        100
    }
    let ctx = Context::builder().clock(flaky_clock).build();
    let _on = ctx.enter();
    FAIL.store(true, Relaxed);
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let _s = scope!("failing");
    }));
    FAIL.store(false, Relaxed);
    let _ok = scope!("after");
    drop(_ok);
    drop(_on);
    let r = ctx.record();
    assert!(r.find(&["after"]).is_some());
    assert!(r.find(&["failing", "after"]).is_none());
}
