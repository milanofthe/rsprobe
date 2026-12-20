//! Numbers for a reader: durations, counts, bytes and shares, as the lines of
//! [`Stderr`](crate::Stderr) and the tool's tables write them. Each function
//! returns a value whose `Display` writes into the formatter without
//! allocating and honours width and alignment (`{:>9}`), so a caller formats
//! the numbers inside its own messages the same way:
//! `info!("{} unknowns", units::count(n as f64))`.
//!
//! The rounding rule: a number is written with three digits, rounded to
//! three significant digits from 1 up (`971`, `4.19`, `12.3`) and to two
//! decimals below 1 (`0.80`), in the largest unit in which the rounded
//! number is at least 1, so that a scaled number stays below 1000 (999.5 us
//! is `1.00 ms`). Rounding is to the nearest, of the value as stored.
//!
//! - [`time`], from ns: `ns`, `us`, `ms`, `s`; from 60 s after rounding,
//!   rounded to tenths of a second, `m:ss.s` (59.95 s is `1:00.0`), and from
//!   one hour, rounded to seconds, `h:mm:ss`.
//! - [`count`]: below one million after rounding to an integer, an integral
//!   count exactly, with a comma between groups of three digits (`230,604`),
//!   another with three digits (`3.49`, `1,235`); from one million in `M`,
//!   `G`, `T`, `P`, `E` (`1.00 M`, `217 M`).
//! - [`bytes`]: below 1000 after rounding as a count with ` B`, from 1000 in
//!   `kB`, `MB`, `GB`, `TB`, `PB`, `EB` (powers of 1000).
//! - [`share`]: a fraction as a percentage, with one decimal from 1 percent
//!   up (`23.2 %`, `1.0 %`) and two significant digits below, trailing zeros
//!   dropped (`0.71 %`, `0.03 %`); `0 %` only for an exact zero.
//!
//! A zero is `0` in the smallest unit (`0 ns`, `0 B`), a negative value its
//! magnitude with a `-`; only ASCII is written (`us`, not the micro sign).

use std::fmt::{self, Display, Formatter, Write};

/// A duration, written by [`time`].
#[derive(Clone, Copy, Debug)]
pub struct Time(f64);

/// A count, written by [`count`].
#[derive(Clone, Copy, Debug)]
pub struct Count(f64);

/// A size in bytes, written by [`bytes`].
#[derive(Clone, Copy, Debug)]
pub struct Bytes(f64);

/// A share, written by [`share`].
#[derive(Clone, Copy, Debug)]
pub struct Share(f64);

/// A duration of `ns` nanoseconds: `971 us`, `4.19 ms`, `1:00.3`.
pub fn time(ns: f64) -> Time {
    Time(ns)
}

/// A count of `n`: `230,604`, `217 M`.
pub fn count(n: f64) -> Count {
    Count(n)
}

/// A size of `n` bytes: `512 B`, `4.10 MB`.
pub fn bytes(n: f64) -> Bytes {
    Bytes(n)
}

/// A fraction `x` as a percentage: 0.232 is `23.2 %`.
pub fn share(x: f64) -> Share {
    Share(x)
}

const TIME_UNITS_NS: [(f64, &str); 4] = [(1.0, "ns"), (1e3, "us"), (1e6, "ms"), (1e9, "s")];
const COUNT_UNITS_FROM_MILLION: [&str; 5] = ["M", "G", "T", "P", "E"];
const BYTE_UNITS_FROM_THOUSAND: [&str; 6] = ["kB", "MB", "GB", "TB", "PB", "EB"];
const NEXT_UNIT_AT: f64 = 1000.0;
const MINUTE_S: f64 = 60.0;
const HOUR_S: u64 = 3600;
const UNGROUPED_FROM: f64 = 1e21;

struct StackText {
    b: [u8; 48],
    n: usize,
}

impl StackText {
    fn new() -> StackText {
        StackText { b: [0; 48], n: 0 }
    }

    fn as_str(&self) -> Result<&str, fmt::Error> {
        std::str::from_utf8(&self.b[..self.n]).map_err(|_| fmt::Error)
    }
}

impl Write for StackText {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let end = self.n + s.len();
        let to = self.b.get_mut(self.n..end).ok_or(fmt::Error)?;
        to.copy_from_slice(s.as_bytes());
        self.n = end;
        Ok(())
    }
}

fn padded(f: &mut Formatter, write: impl Fn(&mut dyn Write) -> fmt::Result) -> fmt::Result {
    let mut b = StackText::new();
    match write(&mut b) {
        Ok(()) => f.pad(b.as_str()?),
        Err(_) => write(f),
    }
}

fn round_3_significant(x: f64) -> f64 {
    round_significant(x, 3)
}

fn round_significant(x: f64, digits: usize) -> f64 {
    let mut b = StackText::new();
    match write!(b, "{x:.*e}", digits - 1) {
        Ok(()) => b.as_str().ok().and_then(|s| s.parse().ok()).unwrap_or(x),
        Err(_) => x,
    }
}

fn three_digits(w: &mut dyn Write, x: f64) -> fmt::Result {
    let r = round_3_significant(x);
    if r < 1.0 {
        write!(w, "{x:.2}")
    } else if r < 10.0 {
        write!(w, "{r:.2}")
    } else if r < 100.0 {
        write!(w, "{r:.1}")
    } else {
        grouped(w, x.round())
    }
}

fn grouped(w: &mut dyn Write, x: f64) -> fmt::Result {
    if x >= UNGROUPED_FROM {
        return write!(w, "{x:.0}");
    }
    let n = x as u128;
    let mut top = 1u128;
    while top * 1000 <= n {
        top *= 1000;
    }
    write!(w, "{}", n / top)?;
    while top > 1 {
        top /= 1000;
        write!(w, ",{:03}", n / top % 1000)?;
    }
    Ok(())
}

fn scaled(
    w: &mut dyn Write,
    x: f64,
    first_unit_at: f64,
    units: &[&str],
    plain_suffix: &str,
) -> fmt::Result {
    if x.round() < first_unit_at {
        match x.fract() == 0.0 {
            true => grouped(w, x)?,
            false => three_digits(w, x)?,
        }
        return w.write_str(plain_suffix);
    }
    let (mut v, mut k) = (x / first_unit_at, 0);
    while round_3_significant(v) >= NEXT_UNIT_AT && k + 1 < units.len() {
        (v, k) = (v / NEXT_UNIT_AT, k + 1);
    }
    three_digits(w, v)?;
    write!(w, " {}", units[k])
}

fn signed(
    f: &mut Formatter,
    x: f64,
    body: impl Fn(&mut dyn Write, f64) -> fmt::Result,
) -> fmt::Result {
    padded(f, |w| {
        if !x.is_finite() {
            return write!(w, "{x}");
        }
        if x < 0.0 {
            w.write_str("-")?;
        }
        body(w, x.abs())
    })
}

impl Display for Time {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        signed(f, self.0, |w, ns| {
            if ns == 0.0 {
                return w.write_str("0 ns");
            }
            let mut k = 0;
            while k + 1 < TIME_UNITS_NS.len()
                && round_3_significant(ns / TIME_UNITS_NS[k].0) >= NEXT_UNIT_AT
            {
                k += 1;
            }
            let s = ns / TIME_UNITS_NS[k].0;
            if k + 1 < TIME_UNITS_NS.len() || round_3_significant(s) < MINUTE_S {
                three_digits(w, s)?;
                return write!(w, " {}", TIME_UNITS_NS[k].1);
            }
            let tenths = (s * 10.0).round() as u64;
            if tenths < 10 * HOUR_S {
                let (m, t) = (tenths / 600, tenths % 600);
                return write!(w, "{m}:{:02}.{}", t / 10, t % 10);
            }
            let s = s.round() as u64;
            write!(w, "{}:{:02}:{:02}", s / HOUR_S, s % HOUR_S / 60, s % 60)
        })
    }
}

impl Display for Count {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        signed(f, self.0, |w, n| {
            scaled(w, n, 1e6, &COUNT_UNITS_FROM_MILLION, "")
        })
    }
}

impl Display for Bytes {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        signed(f, self.0, |w, n| {
            scaled(w, n, NEXT_UNIT_AT, &BYTE_UNITS_FROM_THOUSAND, " B")
        })
    }
}

impl Display for Share {
    fn fmt(&self, f: &mut Formatter) -> fmt::Result {
        signed(f, self.0, |w, x| {
            let p = 100.0 * x;
            if p == 0.0 {
                return w.write_str("0 %");
            }
            let r = round_significant(p, 2);
            if r >= 1.0 {
                return write!(w, "{p:.1} %");
            }
            let decimals_of_two_significant = (1 - r.log10().floor() as i32).max(1) as usize;
            if decimals_of_two_significant <= 44 {
                let mut b = StackText::new();
                write!(b, "{r:.decimals_of_two_significant$}")?;
                return write!(w, "{} %", b.as_str()?.trim_end_matches('0'));
            }
            let mut b = StackText::new();
            write!(b, "{r:.1e}")?;
            let (mant, exp) = b.as_str()?.split_once('e').ok_or(fmt::Error)?;
            let zeros = (-exp.parse::<i32>().map_err(|_| fmt::Error)? - 1).max(0) as usize;
            let bytes = mant.as_bytes();
            let d1 = *bytes.first().ok_or(fmt::Error)? as char;
            let d2 = bytes.get(2).copied().unwrap_or(b'0') as char;
            w.write_str("0.")?;
            for _ in 0..zeros {
                w.write_char('0')?;
            }
            w.write_char(d1)?;
            if d2 != '0' {
                w.write_char(d2)?;
            }
            w.write_str(" %")
        })
    }
}
