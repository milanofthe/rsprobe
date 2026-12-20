//! The scope cost subtracted from recorded times, and the shares of the run.

use crate::records::{children, Nodes, Path, Run, Values};
use crate::stats::sum;
use rsprobe::measure::{BUSY, CALLS, POOL, TASKS, WALL, WORKER_CALLS};

/// A record's corrected nodes and its run totals, see [`corrected`].
pub type Corrected = (Nodes, Values);

/// Whether the worker instances below a node may lie in its own worker
/// instances or in its tasks: it has both. [`corrected`] takes them as run
/// in its tasks.
pub fn mixed(v: &Values) -> bool {
    v.get(WORKER_CALLS) > 0.0 && v.get(TASKS) > 0.0
}

/// Per node whether tasks were entered at it: it has tasks, or, in a record
/// without any (a context at WARN or ERROR, whose handle guards record no
/// task), it has no worker instances of its own and a child has some.
pub fn entered(nodes: &Nodes, kids: &[Vec<usize>]) -> Vec<bool> {
    let v = |i: usize, m: &str| nodes.vals[i].get(m);
    let timed = nodes.vals.iter().any(|x| x.get(TASKS) > 0.0);
    let issued =
        |i: usize| v(i, WORKER_CALLS) == 0.0 && kids[i].iter().any(|&k| v(k, WORKER_CALLS) > 0.0);
    let at = |i: usize| match timed {
        true => v(i, TASKS) > 0.0,
        false => issued(i),
    };
    (0..nodes.vals.len()).map(at).collect()
}

/// One record's nodes with the scope cost subtracted, and its run totals.
///
/// With `inner` and `full = inner + outer` the record's calibration
/// constants, c(n) = calls - worker_calls the instances of n on threads
/// entered through the context and w(n) = worker_calls those on threads
/// entered through a handle:
///
/// ```text
/// wall'(n) = wall(n) - c(n) inner - C(n) full
/// busy'(n) = busy(n) - w(n) inner - [tasks(n) = 0] W(n) full
/// pool'(n) = pool(n)              - [tasks(n) > 0] W(n) full
/// ```
///
/// where C(n) sums c over the descendants of n (on a context thread every
/// instance below n lies inside one of n), and W(n) sums w over the
/// descendants reached without passing a node with tasks: a worker instance
/// below a node with tasks ran under one of its handle guards, whose spans
/// are that node's pool. A node with tasks and worker instances of its own
/// ([`mixed`]) has the worker instances below it taken as run in its tasks.
/// A recorded zero stays zero (no interval to correct). In a record without
/// tasks the nodes of [`entered`] take their place.
///
/// `time` = wall' + busy', the thread time in the node's own instances;
/// `self` = time minus wall' of the children where the node has wall time
/// and minus busy' of the children where it has busy time and no tasks;
/// `cost` = wall + busy - time.
///
/// Returns the nodes with these values and the run's totals: `wall`, the
/// root's wall' (summed over the top-level scopes when the record was taken
/// with the root still open), `pool`, pool' summed over the nodes,
/// `untimed`, in a record without tasks the busy' of the children with
/// worker instances of the nodes of [`entered`] (the outermost scopes of the
/// tasks, which leave out the time of a task outside them), `thread`, the sum
/// of the three, `raw`, the recorded thread time, and `cost`, calls times
/// `full` summed over all nodes. All of it is additive over records.
pub fn corrected(run: &Run) -> Corrected {
    let nodes = &run.nodes;
    let (inner, outer) = run.calibration();
    let full = inner + outer;
    let kids = children(nodes);
    let v = |i: usize, m: &str| nodes.vals[i].get(m);
    let ctx = |i: usize| v(i, CALLS) - v(i, WORKER_CALLS);
    let entered = entered(nodes, &kids);
    let tasks = |i: usize| entered[i];
    let n = nodes.vals.len();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(nodes.keys[i].len()));
    let mut desc_ctx = vec![0.0; n];
    let mut desc_worker = vec![0.0; n];
    for &i in &order {
        desc_ctx[i] = sum(kids[i].iter().map(|&k| ctx(k) + desc_ctx[k]));
        desc_worker[i] = sum(kids[i]
            .iter()
            .map(|&k| v(k, WORKER_CALLS) + if tasks(k) { 0.0 } else { desc_worker[k] }));
    }
    let fix = |x: f64, d: f64| if x == 0.0 { 0.0 } else { x - d };
    let mut out = nodes.clone();
    for (i, o) in out.vals.iter_mut().enumerate() {
        let c = desc_ctx[i];
        let w = desc_worker[i];
        let (bw, bp) = if tasks(i) { (0.0, w) } else { (w, 0.0) };
        let wall = fix(v(i, WALL), ctx(i) * inner + c * full);
        let busy = fix(v(i, BUSY), v(i, WORKER_CALLS) * inner + bw * full);
        o.set(WALL, wall);
        o.set(BUSY, busy);
        o.set(POOL, fix(v(i, POOL), bp * full));
        o.set("time", wall + busy);
        o.set("cost", v(i, WALL) + v(i, BUSY) - wall - busy);
    }
    let self_time: Vec<f64> = (0..out.vals.len())
        .map(|i| {
            let o = |x: &str, inside: bool| match v(i, x) == 0.0 || !inside {
                true => out.vals[i].get(x),
                false => out.vals[i].get(x) - sum(kids[i].iter().map(|&k| out.vals[k].get(x))),
            };
            o(WALL, true) + o(BUSY, !tasks(i))
        })
        .collect();
    for (o, own) in out.vals.iter_mut().zip(self_time) {
        o.set("self", own);
    }
    let untimed_tasks: Vec<usize> = (0..nodes.vals.len())
        .filter(|&i| tasks(i) && v(i, TASKS) == 0.0)
        .flat_map(|i| kids[i].iter().copied())
        .filter(|&k| v(k, WORKER_CALLS) > 0.0)
        .collect();
    let totals = |t: &Nodes| {
        let top = t.iter().filter(|(p, _)| p.len() == 1);
        let wall = match nodes.get(&Path::new()).map_or(0.0, |v| v.get(WALL)) {
            0.0 => sum(top.map(|(_, v)| v.get(WALL))),
            _ => t.get(&Path::new()).map_or(0.0, |v| v.get(WALL)),
        };
        let pool = sum(t.vals.iter().map(|v| v.get(POOL)));
        (
            wall,
            pool,
            sum(untimed_tasks.iter().map(|&k| t.vals[k].get(BUSY))),
        )
    };
    let (wall, pool, untimed) = totals(&out);
    let (rw, rp, ru) = totals(nodes);
    let cost = sum(nodes.vals.iter().map(|v| v.get(CALLS))) * full;
    let run = Values(vec![
        (WALL, wall),
        (POOL, pool),
        ("untimed", untimed),
        ("thread", wall + pool + untimed),
        ("raw", rw + rp + ru),
        ("cost", cost),
    ]);
    (out, run)
}

/// A node's measure x as a share of the run: `wall` of the run's wall time,
/// any other time (`time`, `busy`, `pool`, a `time!` measure) of the run's
/// thread time.
pub fn share(v: &Values, run: &Values, x: &str) -> f64 {
    let t = run.get(if x == WALL { WALL } else { "thread" });
    match t {
        0.0 => 0.0,
        t => v.get(x) / t,
    }
}

/// The estimated scope cost as a share of a node's recorded wall + busy.
pub fn cost_share(v: &Values) -> f64 {
    let raw = v.get("time") + v.get("cost");
    match raw {
        0.0 => 0.0,
        _ => v.get("cost") / raw,
    }
}
