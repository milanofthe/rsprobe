//! Sinks: where the events of a context go.

use crate::context::Shared;
use crate::site::lock;
use crate::units::time;
use crate::{Event, Kind, Level};
use std::collections::BTreeMap;
use std::fmt::{self, Display, Formatter};
use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// Receives the events of a context, on the thread that emits them.
pub trait Sink: Send + Sync {
    /// Takes one event; `path` renders the path of its node.
    fn event(&self, event: &Event, path: &Path);

    /// Whether the sink takes every event. `false`, the default, is for a
    /// sink that writes for a reader: of the events at WARN and above with
    /// the same site and text it gets the first, the tenth, the hundredth
    /// and so on, the count appended to the text (`small pivot (10 times)`).
    fn every(&self) -> bool {
        false
    }
}

/// A shared sink: a host keeps one handle and gives the context another.
impl<S: Sink + ?Sized> Sink for Arc<S> {
    fn event(&self, event: &Event, path: &Path) {
        (**self).event(event, path)
    }

    fn every(&self) -> bool {
        (**self).every()
    }
}

/// The path of a node: `Display` writes the scope names from the root to the
/// node, joined by `/`, and nothing for the root. Writing it locks the
/// context's tree.
pub struct Path<'a> {
    pub(crate) shared: &'a Shared,
    pub(crate) node: u32,
}

impl Display for Path<'_> {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        self.shared.path(self.node, f)
    }
}

pub(crate) struct Line<'a, P>(pub(crate) &'a Event, pub(crate) &'a P);

impl<P: Display> Display for Line<'_, P> {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        match self.0.node {
            0 => write!(f, "{}", self.0.kind),
            _ => write!(f, "{}  {}", self.1, self.0.kind),
        }
    }
}

const TIME_WIDTH: usize = "999:59:59".len();

struct Stamped<'a, P>(&'a Event, &'a P);

impl<P: Display> Display for Stamped<'_, P> {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        let (t, level) = (time(self.0.at as f64), self.0.level.name());
        write!(f, "{t:>TIME_WIDTH$}  {level:<5} ")?;
        if let Some(label) = &self.0.label {
            write!(f, "{label}  ")?;
        }
        write!(f, "{}", Line(self.0, self.1))
    }
}

impl Event {
    /// The event at `path` without time and level, for a host that shows
    /// those itself: `a/b  text`, the text alone at the root.
    pub fn text<'a, P: Display>(&'a self, path: &'a P) -> impl Display + 'a {
        Line(self, path)
    }

    /// The line [`Stderr`] writes for the event at `path`, for a host that
    /// drains a [`Buffer`]: `  13.9 us  warn  30 GHz  a/b  text`, the time
    /// of the clock ([`at`](Event::at)) and the label of the context where
    /// it has one.
    pub fn line<'a, P: Display>(&'a self, path: &'a P) -> impl Display + 'a {
        Stamped(self, path)
    }

    /// The name of the Python logger a binding passes the event at `path` to:
    /// `package` and the scope names of the path, joined by dots
    /// (`rapid.solve.factor`), `package` alone at the root.
    pub fn logger(&self, package: &str, path: &str) -> String {
        match path.is_empty() {
            true => package.to_string(),
            false => format!("{package}.{}", path.replace('/', ".")),
        }
    }
}

/// Writes each event to stderr as its [`line`](Event::line). When stderr is a terminal, progress is one line
/// rewritten in place until the next message, and a line is set in the style
/// of its level unless `NO_COLOR` is set.
#[derive(Default)]
pub struct Stderr {
    progress_line_open: AtomicBool,
}

fn style(level: Level) -> &'static str {
    match level {
        Level::ERROR => "\x1b[31m",
        Level::WARN => "\x1b[33m",
        Level::INFO => "",
        _ => "\x1b[2m",
    }
}

impl Sink for Stderr {
    fn event(&self, e: &Event, path: &Path) {
        use std::fmt::Write as _;
        let mut w = std::io::stderr().lock();
        let terminal = w.is_terminal();
        let clear = match self.progress_line_open.swap(false, Relaxed) {
            true => "\r\x1b[2K",
            false => "",
        };
        let on = match terminal && std::env::var_os("NO_COLOR").is_none() {
            true => style(e.level),
            false => "",
        };
        let off = if on.is_empty() { "" } else { "\x1b[0m" };
        let progress_line_open = terminal && matches!(e.kind, Kind::Progress { .. });
        self.progress_line_open.store(progress_line_open, Relaxed);
        let end = if progress_line_open { "" } else { "\n" };
        let mut buf = String::new();
        let _ = write!(buf, "{clear}{on}{}{off}{end}", e.line(path));
        let _ = w.write_all(buf.as_bytes());
    }
}

impl Drop for Stderr {
    fn drop(&mut self) {
        if *self.progress_line_open.get_mut() {
            let mut w = std::io::stderr().lock();
            let _ = w.write_all(b"\n");
        }
    }
}

/// Counts the events of a context per level and call site, every repeat of a
/// warning included: a test holds a package to the bounds of the levels
/// ([`Level`]) with it, and a failing bound names the sites that wrote most.
#[derive(Clone, Default)]
pub struct Tally(Arc<Mutex<Counts>>);

type Counts = BTreeMap<(Level, &'static str, u32), u64>;

impl Tally {
    /// The events at `level`.
    pub fn at(&self, level: Level) -> u64 {
        let counts = lock(&self.0);
        counts
            .iter()
            .filter(|(k, _)| k.0 == level)
            .map(|(_, n)| n)
            .sum()
    }

    /// The call sites at `level`, file and line, with their events, most
    /// first.
    pub fn sites(&self, level: Level) -> Vec<(&'static str, u32, u64)> {
        let counts = lock(&self.0);
        let mut sites: Vec<_> = (counts.iter().filter(|(k, _)| k.0 == level))
            .map(|(k, &n)| (k.1, k.2, n))
            .collect();
        sites.sort_by_key(|site| std::cmp::Reverse(site.2));
        sites
    }
}

impl Sink for Tally {
    fn event(&self, e: &Event, _: &Path) {
        *lock(&self.0).entry((e.level, e.file, e.line)).or_default() += 1;
    }

    fn every(&self) -> bool {
        true
    }
}

/// Keeps events with their rendered path until [`drain`](Buffer::drain).
/// Clones share one buffer: a host that must not be called from worker
/// threads (a Python interpreter, a wasm host) attaches a clone to the
/// context and drains the buffer on its own thread. A buffer takes every
/// event, each repeat of a warning included, because what a host does with a
/// repeated one is its own rule.
#[derive(Clone, Default)]
pub struct Buffer(Arc<Mutex<Vec<(Event, String)>>>);

impl Buffer {
    /// Removes the events kept so far and passes each with its path to `f`,
    /// in the order they were kept.
    pub fn drain(&self, mut f: impl FnMut(&Event, &str)) {
        let events = std::mem::take(&mut *lock(&self.0));
        for (e, path) in &events {
            f(e, path);
        }
    }
}

impl Sink for Buffer {
    fn event(&self, e: &Event, path: &Path) {
        let path = path.to_string();
        lock(&self.0).push((e.clone(), path));
    }

    fn every(&self) -> bool {
        true
    }
}
