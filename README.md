# rsprobe

Logging and profiling for numerical solvers: one small library that every layer of a solver stack instruments itself with, and one record per run that says where the time, the iterations and the memory went.

A solve is instrumented once, in the libraries it runs through. Everything it records hangs on one tree of scopes:

- a **scope** names a phase; the scopes entered inside it are its children;
- a **measure** is an additive quantity at the current scope: wall time, worker time, bytes allocated, and whatever the solver adds (iterations, factorizations, nonzeros);
- an **event** is a message at the current scope.

In this trace of the [workload example](examples/workload.rs) with 2,000 inputs and four threads, each call to `task` computes 500 x 2,000 differences. The record sums the caller's time under `wall` and the three workers' times under `busy` at `pairs/task`. At `pairs`, `pool` includes the full duration of the workers' handle guards.

![The four overlapping task calls contribute 356.9 us of wall time, 1083.4 us of worker time and 4,000,000 differences to one node.](figures/scopes.svg)

Every call site carries a level and the context a threshold, the same one for messages and scopes: compiled out when the feature is absent, one atomic load when a site is below the threshold, and finer scopes together with more messages as the threshold rises.

What it holds to:

- No required dependency. It builds for wasm32 without an import; the host supplies the clock (`rsprobe::set_clock`).
- One clock for every crate on it: `rsprobe::now` and `rsprobe::Instant`.
- No allocation on the measured path and no background thread.
- The cost of a scope is calibrated per run and stored with it, so reported times have it subtracted and its share is known.
- A context per problem instead of process globals. A thread pool hands the current scope to its tasks, so work on a worker is reported under the scope that started it, with the time on the calling thread and the time on workers apart.
- Logging through the same context: filters per module, sinks for a terminal, a Python caller and a wasm host, collected warnings, progress.
- One structured record per run, and a tool that reads it: a report with the ratios a solver is tuned by (time per nonzero, per op, per iteration), a comparison of two sets of runs (exact counts first, then timings paired by round with a distribution-free confidence interval), and a scaling analysis that fits a model per scope over problem size or thread count and names the scope that departs.

## Use

Libraries depend on `rsprobe` without features; the binary, test harness or binding that wants a record turns on the feature `on`. Without it every macro expands to nothing.

```rust
let ctx = rsprobe::Context::new();
ctx.param("n", n);
let _on = ctx.enter();
{
    let _s = rsprobe::scope!("factor");
    rsprobe::add!("nnz", nnz);          // an exact measure: a count
    rsprobe::time!(DEBUG, "wait", ns);  // a noisy one: a time measured by the caller
    rsprobe::max!("slots", slots);      // a level: the node keeps the largest value
    let _d = rsprobe::scope!(DEBUG, "pivot");
}
println!("{}", ctx.record()); // one JSON document
```

Measures of `add!` and `time!` are summed over calls, threads and records; those of `max!` are merged by maximum, so a level (slots, code size, a peak) does not add up over nested or repeated scopes. The record tags each measure `exact`, `noisy` or `max`.

With the feature `alloc` the binary installs the counting allocator, which adds `bytes`, `allocs` and `freed` to every scope, and `peak`: per thread, the largest live bytes (allocated minus freed) after an allocation inside the scope, minus the live bytes at its entry, so a scope's peak includes those of the scopes inside it; a node keeps the maximum over calls and threads. Without the feature it only forwards:

```rust
#[global_allocator]
static A: rsprobe::Alloc = rsprobe::Alloc::new();
```

For measurements across threads, a binary can install `rsprobe::Heap::track(std::alloc::System)`
as its global allocator. Its `live()` and `peak()` count requested bytes across all threads,
including allocations outside scopes. Call `reset_peak()` between phases when the workers are idle.
This adds shared atomic operations even without the `alloc` feature. The ordinary `Alloc`
keeps the existing thread-local counters.

A thread pool takes the current node where a section starts and enters it in each task, so the task's scopes hang under that node:

```rust
let h = rsprobe::current();
pool.run(|| {
    let _g = h.enter();
    let _s = rsprobe::scope!("task");
});
```

The built-in measures of a node, by the kind of thread they were taken on:

- `calls`: its scope instances on any thread;
- `wall`: the time of its instances on threads entered through `Context::enter`, and at the root the spans of the context's guards;
- `busy`: the time of its instances on threads entered through a handle (the workers);
- `worker_calls`: the part of `calls` on workers;
- `pool`: the spans of the handle guards entered at the node, the time workers spent in tasks under it, in a context at INFO or finer;
- `tasks`: the number of those spans.

`wall + busy` is the thread time inside the node's own scope instances, without double counting over kinds of thread, and `(wall + busy) / calls` its time per call; at a section's node `pool` is what its workers spent and `pool / wall` the mean number of workers in its tasks. A handle entered where its context is current already (the thread that issued the work runs a task itself) moves the node only: no span, no task. The timing of a task has the level INFO: in a context at WARN or ERROR the handle guard on a worker still makes the node current, so the task's scopes, measures and events record under it, but it reads no clock and adds no `pool`, no `tasks` and no span. The record (schema 3) writes `worker_calls`, `pool` and `tasks` at a node only where they are not zero.

`ctx.record()` merges the threads; `ctx.record_threads()` adds `per_thread`, per thread its index, whether it entered through the context or a handle, and its values by node: the allocations of the calling thread in a scope apart from those of the pool, the busy and pool time of each worker.

A worker keeps the context it entered through a handle until it enters another one or ends, so the next task of the same context writes nothing shared with other threads; a dropped context's tree is freed when the last worker holding it moves on. `rsprobe::active!(DEBUG)` says whether a site at that level would record on this thread, so a caller reads a clock for a `time!` value only then.

Messages are events at the current node, at the level of their macro; the text is formatted only when the site is active and a sink, the stream or the record takes the event. A context is built with a threshold, filters per module and its sinks; scopes and messages of a module switch together. Events at WARN and above go into the record once per site and text, with a count.

```rust
let ctx = rsprobe::Context::builder()
    .threshold(rsprobe::Level::INFO)
    .filter("mylib::numeric", rsprobe::Level::DEBUG)
    .sink(rsprobe::Stderr::default())
    .build();
let _on = ctx.enter();
rsprobe::debug!("pivot growth {:.2e}", g);
rsprobe::progress!(step, steps);
```

Progress events of a call site pass at most once a second (`Builder::progress_interval`), counted from the first event of a run, and the closing one (`done == total`) where the run reported before: a loop calls `progress!` every pass, and a run shorter than the interval reports nothing, however often it repeats. A text follows a semicolon and is formatted only when the event passes; a total of 0 stands for one that is not known: `progress!(k, 0; "residual {:.1e}", r)`.

`Stderr` writes one line per event: the time of the clock, level, the label of the context where it has one, path of the node and, after two spaces, the text. On a terminal a line is set in the style of its level (ERROR red, WARN yellow, DEBUG and TRACE dim; not with `NO_COLOR` set) and progress is one line rewritten in place.

```
  36.0 us  info  transient  4 steps, 2,000 unknowns
  51.0 us  debug transient/step/newton/iteration  residual 1.0e-4
   131 us  warn  transient/step/newton/factor  small pivot 3.2e-14 in column 417
   140 us  info  transient/step  3/4
   1:00.3  info  transient  done
```

`rsprobe::units` writes numbers for a reader, the same in these lines, in the tool's tables and in a caller's own messages (`info!("{} unknowns", units::count(n as f64))`): `time` from ns in `ns`, `us`, `ms`, `s` and from a minute `m:ss.s` (from an hour `h:mm:ss`), `count` exact with a comma between groups of three digits below one million and in `M`, `G` above, `bytes` in `B`, `kB`, `MB`, `GB`, `share` as `23.2 %`, below 1 percent with two significant digits (`0.03 %`). A number has three digits: three significant ones from 1 up and two decimals below 1, in the largest unit in which it is at least 1 (999.5 us is `1.00 ms`). Only what is shown is rounded: the record, the trace and the sinks' events keep integers in ns and raw counts.

A level says how often a site writes, so that a user reads a short log by default and each level adds one step of detail:

| Level | What it holds | Bound |
|---|---|---|
| ERROR, WARN | a failure, or a result that may be wrong | repeats at 1, 10, 100, ... |
| INFO, the default | what a user follows: the size of the problem, one line per result, the progress and the end of a long run | a few lines per solve, whatever the size of the problem |
| DEBUG | one summary per phase of a solve | a few lines per phase, whatever the size of the problem |
| TRACE | everything per call: inner solves, blocks, iterations | none |

A scope follows the rule of a message: one entered once per phase is at DEBUG, one entered per block or per iteration at TRACE. The sink `Tally` counts the events of a run per level and call site, so that a package states its bounds in a test on a reference problem and a line at the wrong level fails that test:

```rust
let tally = rsprobe::Tally::default();
let ctx = rsprobe::Context::builder().threshold(rsprobe::Level::DEBUG).sink(tally.clone()).build();
// ... one solve ...
assert!(tally.at(rsprobe::Level::INFO) <= 5, "{:?}", tally.sites(rsprobe::Level::INFO));
```

A line carries the time of the clock, the same for every context of a process, and the label of its context where it has one (`ctx.label("30 GHz")`), so that the lines of solves that run side by side read in order.

The threshold says what is recorded, a sink's level what it is shown: `.sink_at(Level::WARN, Stderr::default())` under a threshold of INFO keeps the scopes, so a warning is shown with its path, without the INFO messages.

Formatting and the sinks run on the emitting thread. Their time is the noisy measure `emit` of the event's node and is taken out of `wall`, `busy` and `pool` of the spans open on that thread, so a profile does not change with the amount of output; the trace keeps the spans as the clock gave them. Of the events at WARN and above with the same site and text, a sink that writes for a reader (`Stderr`, the `log` bridge, the default of the `Sink` trait) gets the first, the tenth, the hundredth and so on, with the count appended (`small pivot (10 times)`); a `Buffer` gets every event, and the record has every count.

A host that must not be called from worker threads (a Python interpreter, a wasm host) attaches a `Buffer` and drains it on its own thread:

```rust
let buffer = rsprobe::Buffer::default();
let ctx = rsprobe::Context::builder().sink(buffer.clone()).build();
// ... the solve, on any threads ...
buffer.drain(|event, path| host_log(&event.line(&path).to_string())); // the line of `Stderr`
```

A Python binding passes each drained event to `logging.getLogger(event.logger(package, path))`, the package and the scope names joined by dots (`rapid.solve.factor`), at `event.level.python()`: 40, 30, 20, 10 and 5 from ERROR to TRACE. The time, the label and the call site go along as fields of the log record, and the threshold of the context follows the effective level of the package's logger, so that Python's own configuration of `logging` sets what the solver records and shows.

A context built with `.stream()` also keeps every scope instance, event and `add!` value with its time; `ctx.trace()` writes them as Chrome trace event JSON, which Perfetto, speedscope and the Firefox Profiler open; each span carries its node and the node's parent:

```rust
let ctx = rsprobe::Context::builder().stream().build();
// ... the solve ...
std::fs::write("solve.trace.json", ctx.trace())?;
```

## Tool

`tool/` reads records and traces: the crate `rsprobe-tool`, without dependencies besides `rsprobe`. Run it as `cargo run -p rsprobe-tool -- <command>`, or install the binary `rsprobe` with `cargo install --path tool`. A set of records is a record file or a directory of them.

The commands are library functions on `rsprobe::Record`, so a program or a test reads its own record in process, without a file:

```rust
let runs = [rsprobe_tool::Run::new("solve", ctx.record())];
println!("{}", rsprobe_tool::report::text(&runs, &[], false));
let before = rsprobe_tool::load_set(&["before/"])?;
let c = rsprobe_tool::compare::compare(&before, &runs, None);
```

`report RECORD...`: the tree with `wall`, `busy` and `pool` (a column where any node has a value) with the scope cost subtracted, self time and the share of the run, each time in its unit and an empty cell for zero; `!` after the name of a node whose estimated scope cost is above 10 percent of its time; and per node its measures: `N workers` for `pool/wall`, `COUNT NAME, TIME each` for an exact measure with its time per unit at scopes without tasks, `NAME TIME (SHARE)` for a noisy one (`time!`) with its share of the node's time, `NAME max VALUE` for a `max!` one, a size for the allocator's `bytes`, `freed` and `peak`. The accounting, with `inner` and `full = inner + outer` from the record's calibration:

- a node's time is `wall + busy`; self time is that minus `wall` of its children and, at a node without tasks, minus `busy` of its children; its share is its time over the run's thread time, the root's `wall` plus `pool` of all nodes; a record without tasks (a context at WARN or ERROR) takes the `busy` of the outermost scopes in the tasks instead of `pool`, which leaves out the time of a task outside them, and the report says `thread time at least`;
- `wall' = wall - (calls - worker_calls) inner - C full`, with C the instances of its descendants on threads entered through the context: on such a thread every instance below a node lies inside one of its instances;
- `busy' = busy - worker_calls inner - W full` and `pool' = pool - W full`, with W the worker instances of its descendants not separated from it by a node with tasks; W goes to `pool'` at a node with tasks (they ran under its handle guards) and to `busy'` elsewhere. A node with tasks and worker instances of its own is marked `?`: the worker instances below it are taken as run in its tasks;
- a recorded zero stays zero, and the handle guards' own cost is not calibrated.

Over several records each noisy value is their median with the range `[min..max]`, an exact one is shown once where the records agree and as its range where not, a `max!` one is the largest; `--sum` shows the sums instead. `--ratio A/B` adds measure A over measure B per node (`width/sections`, a predicted time over `wall`); repeatable. The warnings the records collected follow the tree, with their count and node. Sibling scopes are matched by module and name. `--folded` writes folded stacks for a flame graph, weighted by self time. `--threads [NODE]` lists, for records taken with `record_threads()`, each thread's values at a node (`pairs`) or at every node, with its worker time (`busy + pool`) over the mean of the threads at that node:

```
1.json: 4 threads, recorded values (scope cost not subtracted)
node    thread via        calls      wall      busy      pool      load  measures
  pairs      0 context        1   1.11 ms                                chunk max 500, join 81.0 us
             1 handle                                  888 us     1.000
             2 handle                                  886 us     0.998
             3 handle                                  890 us     1.002
```

```
run: wall 1.18 ms, thread time 3.85 ms, scope cost 0.026 %
node             calls      wall      busy      pool      self   share   measures
(run)                    1.18 ms                       2.67 us  30.8 %
  assemble           1   11.8 us                       11.8 us  0.31 %   2,000 nonzeros, 5.92 ns each
  sort               1   50.2 us                       50.2 us   1.3 %
  solve              1   9.63 us                        525 ns  0.25 %
    iteration        5   9.10 us                       9.10 us  0.24 %   5 iterations, 1.82 us each
  pairs              1   1.11 ms             2.66 ms    226 us  28.8 %   2.40 workers, chunk max 500, join 81.0 us (7.3 %)
    task             4    885 us   2.66 ms             3.54 ms  92.1 %   4.00 M differences, 0.89 ns each
```

`compare A B`: exact measures first, every difference between the sets and within a set; then per node and noisy measure (`wall`, `busy`, `pool` and those added with `time!`) the medians of A and B and the ratio B/A with its interval. Record i of A is paired with record i of B in name order. `ab` writes round k of both arms under the same name, so a pair is a round, and what the round shares (a drift, the state of the machine) cancels in its ratio; the first line says whether the pairs are rounds. Sets from elsewhere are paired the same way, which keeps the coverage where the records of each set are exchangeable, but drift between the sets then stays in the interval. The ratio is the Hodges-Lehmann estimate with the interval of the Wilcoxon signed-rank test, whose coverage holds for any noise that both runs of a pair share in distribution, skewed or with outliers. Where the sets record which run of each round came first, as `ab` does, and the widest Mann-Whitney interval for the two order counts covers at least 95 percent, the rounds are analysed as a two-period crossover (Koch, Biometrics 28, 1972): the ratio is half the Hodges-Lehmann shift of ln(second/first) between the rounds AB and BA, with the exact Mann-Whitney interval, and an effect of the position within a round cancels exactly where the paired interval counts it as noise. The design follows from the order and the round count, which `ab` fixes before the rounds run, and not from the values. The coverage is the smallest one of at least 95 percent, or that of the widest interval where none reaches 95 (93.75 percent at 5 pairs); the output names it. A measure is slower where the interval lies above 1.01 and faster where it lies below 1/1.01. Fewer than 5 pairs give no verdict. Each verdict tests its node by itself: it is a diagnosis, and over many nodes one of them is slower by chance more often than the level of one interval says.

The gate tests per case the wall time of the run and of every node whose median share of the run in A is at least 25 percent, each against a slowdown of more than 1 percent. One max-T (Westfall and Young, Resampling-Based Multiple Testing, 1993) over all cases and all these hypotheses adjusts the p-values over the rearrangements of the rounds that leave the null unchanged, the swaps of the two runs of a round or the assignments of the rounds to the two orders, with the signed-rank or the Mann-Whitney statistic of the design. The exit code is 1 where an adjusted p-value is at most 1 percent, so that the chance of a false gate over all cases and hypotheses stays at 1 percent, and the dependence of the hypotheses through their shared rounds counts in their favour. Ties receive their average rank. The signed-rank test omits zero differences from the margin. The rearrangements are enumerated up to 2^20 and drawn with a fixed seed beyond. Where the rounds cannot give a p-value of 1 percent (5 pairs, or 4 rounds of each order), the gate gives no verdict. Below a failing node its children are tested in turn, by max-T over the larger set, until nothing new fails (Meinshausen 2008, Goeman and Solari 2010), and the gate names the nodes it found. A slower node below 25 percent fails the gate only through its ancestors, and its own verdict stays in the table. The footer states the rule.

```
A 10 records, B 10 records, 10 pairs by round (the same record names).
exact measures, A -> B:
  pairs                            tasks        3 -> 1
  pairs/task                       calls        4 -> 2
  pairs/task                       worker_calls 3 -> 1
noisy measures, median over records; B/A as a two-period crossover of 5 rounds AB and 5 BA, half the Hodges-Lehmann shift of ln(second/first) between them with its 96.83% Mann-Whitney interval, which the position within a round does not move; slower or faster where the interval lies beyond 1%; each verdict by itself, a diagnosis not adjusted for the number of nodes:
  node                                                A          B     B/A          interval   share  verdict
  (run)                            wall          778 us     979 us   1.399    [1.174, 1.692] 100.0 %  slower
  sort                             wall         31.7 us    31.8 us   1.011    [0.694, 1.027]   5.3 %  within noise
  pairs                            wall          717 us     935 us   1.441    [1.181, 1.765]  92.8 %  slower
  pairs                            pool         1.39 ms     854 us   0.659    [0.556, 0.763]  65.0 %  faster
  pairs/task                       wall          428 us     844 us   1.979    [1.587, 2.219]  67.1 %  slower
gate: fails (p 0.003968) at (run), pairs, pairs/task
gate rule: fails where the wall time of the run or of a node of at least 25% of the run in A is slower by more than 1%, at p <= 0.01 by max-T over the 3 hypotheses with the Mann-Whitney statistic over the assignments of the rounds to the orders; below a failing node its children are tested in turn and named
```

`ab --rounds N -- CMD_A :: CMD_B` runs each command once per round and compares the records by round. Each command writes its record to the path in `RSPROBE_RECORD`, as in `examples/workload.rs`. With `--out DIR`, each arm directory must be new. With `--case NAME=ARGS` for each configuration, the tool appends ARGS to both commands, stores the records under NAME and prints one table with the run's wall time, verdict, exact differences and gate over the cases.

Each run uses a fresh random seed to shuffle the orders AB and BA across all N rounds. The counts are equal for even N. For odd N, either order has an equal chance of the extra round. The tool prints the order per round and saves the positions in each arm's `position` file for `compare`.

The first 10 rounds form a screen. If the order counts allow a crossover test at the 1 percent gate level and the smallest max-T p-value at zero margin exceeds 0.2, the gate passes early. If either order occurs too few times or the p-value is at most 0.2, the run continues to N rounds. Only the test on all N rounds can fail the gate.

```
round 10/10 order a b
round 10/10 a  2.12 ms
round 10/10 b  2.61 ms
records in /tmp/rsprobe-ab-x1y2
```

`scale RECORD... --by PARAM`: records over a numeric run parameter, rounds of one value reduced to their median. Per node a least-squares fit of `c n^p log^q(n)` (q in 0, 1) in log space to the time (`wall + busy`), the calls and each exact measure, with the residual; the scopes whose local exponent at the largest n departs by more than 0.1 from that of the node with the largest self time are named. Fewer than three values are refused. With `--threads` the parameter is a thread count that includes the calling thread: speedup and efficiency of `wall` per node, and where tasks ran in the node's subtree the split of the lost time after Acar, Chargueraud and Rainey (arXiv:1709.03767). The work of a node is its `wall` plus the `pool` of its subtree, and with t threads `t wall` is the work at the base count plus the idle time, in which no thread ran work of the node, plus the inflation, by which its work grew over the base. Both are printed as shares of `t wall`, and at a base of one thread they add up to one minus the efficiency. Idle time calls for more parallelism or a smaller grain, and inflation calls for locality or less memory traffic. A task that waits inside itself, on a join or on another task, counts the wait as work, so that the wait appears as inflation.

`scale RECORD... --by-measure NAME`: for runs that differ in kind (other circuits, other matrices), per node the same fit of its time and its other measures against its own measure NAME (ops, nonzeros), one point per record that has NAME at the node; nodes without it or with fewer than three values are listed as skipped. A node whose time has a residual above 0.25 is named: there NAME is not the unit of its work.

```
10 records, per node against its own differences: c x^p log^q(x) by least squares in log space over the records that have it, residual the rms of ln y.
  node                             measure      points          c model             residual
  pairs/task                       time             10      0.136 x^0.94 log x         0.001
  pairs/task                       calls            10          4 x^0.00               0.000
skipped: without differences (run), assemble, sort, solve, solve/iteration, pairs; fewer than 3 values none
time not following differences, residual above 0.25: none
```

`critical TRACE [--node PATH] [--depth N]`: the chain of spans that bounds a scope instance's elapsed time, from a trace (`ctx.trace()` of a context built with `.stream()`), for a phase whose children run on a pool. For the longest instance of PATH (default: of each top-level scope), from its end back: the span of a child scope inside it, on any thread, that ends last at or before the current time joins the chain, and the walk continues from its start; time between chain elements is a gap (waiting or unrecorded). Each element with spans inside it is followed the same way, to depth N (default 2). Per element its start, duration, thread and share of the enclosing element's time, then per node the time on the chain, a gap counted to the element it lies in. Child spans are matched to the instance by node and time.

```
pairs: the instance on thread 0 at 147 us, elapsed 4.03 ms; its chain to depth 2, share of the enclosing element's time:
  element                                  start      time   share thread
  (gap)                                     0 ns    192 us   4.8 %
  task                                    192 us   3.81 ms  94.6 %      3
  (gap)                                  4.00 ms   27.5 us  0.68 %
  per node over the chain (a gap counts to the element it lies in):
  pairs/task                                       3.81 ms  94.6 %
  pairs                                             219 us   5.4 %
```

```
15 records over n = 1000 2000 4000 8000 16000: 5 points per fit, c n^p log^q(n) by least squares in log space, residual the rms of ln y.
  node                             measure               c model             residual
  sort                             time               6.65 n^0.90 log n         0.071
  solve/iteration                  time               5.08 n^0.99               0.005
  pairs/task                       time              0.267 n^1.89 log n         0.002
  pairs/task                       differences           1 n^2.00               0.000
dominant: pairs/task, local exponent 1.99 at n = 16000 (largest self time); departing by more than 0.1: assemble (0.97), sort (1.01), solve (0.95), solve/iteration (0.99), pairs (1.81)

12 records over threads, base 1; wall time corrected, median over records.
  node                             threads       wall  speedup efficiency    idle inflation
  pairs                                  2    7.28 ms     1.96     97.8 %   1.0 %     1.2 %
  pairs                                  4    3.78 ms     3.76     94.0 %   4.3 %     1.7 %
  pairs                                  8    2.18 ms     6.53     81.7 %  15.8 %     2.5 %
threads counts the calling thread. At a node with tasks in its subtree, the work is wall plus the pool of the subtree, and threads x wall is the work at 1 plus idle plus inflation. Idle is the share of threads x wall in which no thread ran work of the node, and inflation is the share by which the work grew over that at 1. A task that waits inside itself counts the wait as work.
```

## License

MIT
