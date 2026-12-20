//! Events: messages and progress at the current node.

use crate::alloc::uncounted;
use crate::context::Shared;
use crate::sinks::Path;
use crate::site::lock;
use crate::thread::with_current;
use crate::{Level, Sink, Site};
use std::cell::RefCell;
use std::fmt::{self, Display, Formatter};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, Weak};

/// What an event carries. Its `Display` is the text of a message, and for
/// progress `done/total` (`done` alone where the total is not known) followed
/// by the text.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// A formatted message.
    Message(String),
    /// `done` of `total` units of work, with a text or an empty one.
    Progress {
        /// Units done.
        done: u64,
        /// Units in total; 0 where the total is not known.
        total: u64,
        /// What the work is at: a residual, a frequency.
        text: String,
    },
}

impl Display for Kind {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self {
            Kind::Message(t) => f.write_str(t),
            Kind::Progress { done, total, text } => {
                write!(f, "{done}")?;
                if *total > 0 {
                    write!(f, "/{total}")?;
                }
                if !text.is_empty() {
                    write!(f, " {text}")?;
                }
                Ok(())
            }
        }
    }
}

/// An event at a node of a context.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// Node id, as in [`Record::nodes`](crate::Record::nodes).
    pub node: u32,
    /// Level of the call site.
    pub level: Level,
    /// Module path of the call site.
    pub module: &'static str,
    /// File of the call site.
    pub file: &'static str,
    /// Line of the call site.
    pub line: u32,
    /// Time since the context was built, in ns of its clock.
    pub time: u64,
    /// Time of the clock of the context, in ns since its origin: for the
    /// default clock [`now`](crate::now), the time since the process first
    /// read it, the same for every context of the process.
    pub at: u64,
    /// The label of the context ([`Context::label`](crate::Context::label)).
    pub label: Option<Arc<str>>,
    /// Message or progress.
    pub kind: Kind,
}

#[derive(Default)]
pub(crate) struct Warnings {
    pub(crate) kept: Vec<(Event, u64)>,
    pub(crate) dropped: u64,
}

impl Warnings {
    fn count_and_suffix_for_sinks(&mut self, e: &Event) -> Option<String> {
        let same =
            |k: &Event| (k.file, k.line, k.module, &k.kind) == (e.file, e.line, e.module, &e.kind);
        let full = self.kept.len() >= crate::WARNINGS_KEPT;
        let (n, kept) = match self.kept.iter_mut().find(|k| same(&k.0)) {
            Some(k) => {
                k.1 += 1;
                (k.1, true)
            }
            None if full => {
                self.dropped += 1;
                (self.dropped, false)
            }
            None => {
                self.kept.push((e.clone(), 1));
                (1, true)
            }
        };
        (10u64.pow(n.ilog10()) == n).then(|| match (kept, n) {
            (true, 1) => String::new(),
            (true, _) => format!(" ({n} times)"),
            (false, _) => format!(" (not kept, {n} beyond {} distinct)", crate::WARNINGS_KEPT),
        })
    }
}

pub(crate) fn emit(
    (shared, node, thread): (Arc<Shared>, u32, u32),
    (level, module, file, line): (Level, &'static str, &'static str, u32),
    kind: impl FnOnce() -> Kind,
) {
    let shown = |s: &&(Level, Box<dyn Sink>)| level <= s.0;
    if level > Level::WARN && shared.stream.is_none() && !shared.cfg.sinks.iter().any(|s| shown(&s))
    {
        return;
    }
    uncounted(|| {
        struct DepthGuard(u64);
        impl Drop for DepthGuard {
            fn drop(&mut self) {
                with_current(|_, e| {
                    if e.id == self.0 && e.emitting_depth > 0 {
                        e.emitting_depth -= 1;
                    }
                });
            }
        }
        let outermost = with_current(|_, e| {
            if e.id == shared.id {
                let first = e.emitting_depth == 0;
                e.emitting_depth += 1;
                first
            } else {
                false
            }
        })
        .unwrap_or(false);
        let _depth = DepthGuard(shared.id);
        let clock = shared.cfg.clock;
        let begin = clock();
        let e = Event {
            node,
            level,
            module,
            file,
            line,
            time: begin.saturating_sub(shared.start),
            at: begin,
            label: lock(&shared.label).clone(),
            kind: kind(),
        };
        if let Some(s) = &shared.stream {
            lock(s).events.push((thread, e.clone()));
        }
        let suffix = match (level <= Level::WARN, &e.kind) {
            (true, Kind::Message(_)) => lock(&shared.warnings).count_and_suffix_for_sinks(&e),
            _ => Some(String::new()),
        };
        let counted = suffix.as_ref().filter(|r| !r.is_empty()).map(|r| Event {
            kind: Kind::Message(format!("{}{r}", e.kind)),
            ..e.clone()
        });
        let path = Path {
            shared: &shared,
            node,
        };
        for s in shared.cfg.sinks.iter().filter(shown) {
            if s.1.every() {
                s.1.event(&e, &path);
            } else if suffix.is_some() {
                s.1.event(counted.as_ref().unwrap_or(&e), &path);
            }
        }
        if outermost {
            let ns = clock().saturating_sub(begin);
            let same = with_current(|_, entry| {
                if entry.id == shared.id {
                    entry.emitting_ns = entry.emitting_ns.saturating_add(ns);
                    true
                } else {
                    false
                }
            })
            .unwrap_or(false);
            if same {
                crate::time!(ERROR, "emit", ns);
            }
        }
    })
}

#[derive(Default)]
struct Run {
    running: bool,
    since_ns: u64,
    any_passed: bool,
    last_done: u64,
}

impl Run {
    fn pass(&mut self, now_ns: u64, done: u64, total: u64, interval_ns: u64) -> bool {
        let count_went_down = total == 0 && done < self.last_done;
        if !self.running || count_went_down {
            (self.running, self.since_ns, self.any_passed) = (true, now_ns, false);
        }
        let closing = total > 0 && done >= total;
        let pass =
            now_ns.saturating_sub(self.since_ns) >= interval_ns || (closing && self.any_passed);
        if pass {
            (self.since_ns, self.any_passed) = (now_ns, true);
        }
        (self.last_done, self.running) = (done, !closing);
        pass
    }

    fn not_closing_passes_from_ns(&self, interval_ns: u64) -> u64 {
        match self.running {
            true => self.since_ns.saturating_add(interval_ns),
            false => 0,
        }
    }
}

pub(crate) struct RunOfAllThreads {
    site: u32,
    not_closing_passes_from_ns: AtomicU64,
    run: Mutex<Run>,
}

impl RunOfAllThreads {
    fn pass(&self, shared: &Shared, done: u64, total: u64) -> bool {
        let clock = shared.cfg.clock;
        let not_closing = done < total;
        let from_ns = self.not_closing_passes_from_ns.load(Relaxed);
        if not_closing && from_ns > 0 && clock().saturating_sub(shared.start) < from_ns {
            return false;
        }
        let mut run = lock(&self.run);
        let now_ns_under_the_lock = clock().saturating_sub(shared.start);
        let pass = run.pass(now_ns_under_the_lock, done, total, shared.cfg.progress);
        let from_ns = run.not_closing_passes_from_ns(shared.cfg.progress);
        self.not_closing_passes_from_ns.store(from_ns, Relaxed);
        pass
    }
}

struct PacingOnThisThread {
    context: Weak<Shared>,
    site: u32,
    run_without_a_total: Run,
    run_with_a_total: Arc<RunOfAllThreads>,
}

thread_local! {
    static PACING: RefCell<Vec<PacingOnThisThread>> = const { RefCell::new(Vec::new()) };
}

fn due(shared: &Arc<Shared>, site: u32, done: u64, total: u64) -> bool {
    PACING.with(|p| {
        let p = &mut *p.borrow_mut();
        let this = |q: &PacingOnThisThread| {
            q.site == site && Weak::as_ptr(&q.context) == Arc::as_ptr(shared)
        };
        let i = match p.iter().position(this) {
            Some(i) => i,
            None => uncounted(|| first_on_this_thread(p, shared, site)),
        };
        let q = &mut p[i];
        match total {
            0 => {
                let now_ns = (shared.cfg.clock)().saturating_sub(shared.start);
                let interval_ns = shared.cfg.progress;
                q.run_without_a_total.pass(now_ns, done, total, interval_ns)
            }
            _ => q.run_with_a_total.pass(shared, done, total),
        }
    })
}

#[cold]
#[inline(never)]
fn first_on_this_thread(p: &mut Vec<PacingOnThisThread>, shared: &Arc<Shared>, site: u32) -> usize {
    p.retain(|q| q.context.strong_count() > 0);
    let mut runs = lock(&shared.progress);
    let run_with_a_total = match runs.iter().find(|r| r.site == site) {
        Some(r) => r.clone(),
        None => {
            let r = Arc::new(RunOfAllThreads {
                site,
                not_closing_passes_from_ns: AtomicU64::new(0),
                run: Mutex::default(),
            });
            runs.push(r.clone());
            r
        }
    };
    p.push(PacingOnThisThread {
        context: Arc::downgrade(shared),
        site,
        run_without_a_total: Run::default(),
        run_with_a_total,
    });
    p.len() - 1
}

impl Site {
    /// Emits the event `kind()` at the current node if this site is active;
    /// what [`error!`](crate::error) expands to.
    #[inline]
    pub fn event(&'static self, kind: impl FnOnce() -> Kind) {
        let here = self
            .active(|cur, e, _| {
                (self.level <= Level::WARN || e.stream || self.level <= e.max_sink_level)
                    .then(|| (e.shared().clone(), cur.node, e.thread))
            })
            .flatten();
        if let Some(here) = here {
            emit(here, (self.level, self.module, self.file, self.line), kind)
        }
    }

    /// Emits a progress event of `units()` (done, total) at the current node
    /// if this site is active and the event is due; `text` is called only
    /// then. What [`progress!`](crate::progress) expands to.
    #[inline]
    pub fn progress(
        &'static self,
        units: impl FnOnce() -> (u64, u64),
        text: impl FnOnce() -> String,
    ) {
        if !self.is_active() {
            return;
        }
        let (done, total) = units();
        let here = self.active(|cur, e, id| {
            let shared = e.shared();
            due(shared, id, done, total).then(|| (shared.clone(), cur.node, e.thread))
        });
        if let Some(here) = here.flatten() {
            let site = (self.level, self.module, self.file, self.line);
            emit(here, site, || Kind::Progress {
                done,
                total,
                text: text(),
            })
        }
    }
}
