//! Sums, medians, the interval of paired ratios, the scaling fit and the
//! serial fraction.

use crate::constants::{CONFIDENCE, LOG_POWERS};

/// A sum with Neumaier's compensation (exact for integers below 2^53).
pub fn sum(xs: impl IntoIterator<Item = f64>) -> f64 {
    let (mut s, mut c) = (0.0f64, 0.0f64);
    for x in xs {
        let t = s + x;
        c += if s.abs() >= x.abs() {
            (s - t) + x
        } else {
            (x - t) + s
        };
        s = t;
    }
    if c != 0.0 && c.is_finite() {
        s + c
    } else {
        s
    }
}

/// The median; the mean of the middle two for an even count.
pub fn median(xs: &[f64]) -> f64 {
    let mut s = xs.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let k = s.len() / 2;
    match s.len() % 2 {
        _ if s.is_empty() => f64::NAN,
        1 => s[k],
        _ => (s[k - 1] + s[k]) / 2.0,
    }
}

/// SplitMix64 (Steele, Lea and Flood, OOPSLA 2014): a small seeded
/// generator for the arm order of `ab`.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    /// The generator of a seed.
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }

    /// The next 64 random bits.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Uniform in 0..n (Lemire's multiply-shift, bias below 2^-32 for the
    /// sizes here).
    pub fn below(&mut self, n: usize) -> usize {
        ((self.next_u64() as u128 * n as u128) >> 64) as usize
    }

    /// Uniform in [0, 1).
    pub fn uniform(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Fisher-Yates shuffle.
    pub fn shuffle<T>(&mut self, xs: &mut [T]) {
        for i in (1..xs.len()).rev() {
            xs.swap(i, self.below(i + 1));
        }
    }
}

/// The rank C of the signed-rank interval of n pairs and its coverage: the
/// largest C whose interval covers at least CONFIDENCE, or C = 1, the widest
/// interval, where no C does (n = 5: 93.75 percent). The coverage is
/// 1 - 2 P(T+ <= C - 1) under the exact null distribution of the
/// signed-rank statistic T+, the number of the 2^n sign patterns with each
/// rank sum, built by adding the ranks one at a time.
pub fn signed_rank(n: usize) -> (usize, f64) {
    let m = n * (n + 1) / 2;
    let mut p = vec![0.0; m + 1];
    p[0] = 1.0;
    for rank in 1..=n {
        for s in (0..=m).rev() {
            p[s] = 0.5 * (p[s] + if s >= rank { p[s - rank] } else { 0.0 });
        }
    }
    let (mut c, mut below) = (1, p[0]);
    while c < m && 2.0 * (below + p[c]) <= 1.0 - CONFIDENCE {
        below += p[c];
        c += 1;
    }
    (c, 1.0 - 2.0 * below)
}

/// The ratio b_i / a_i of n paired values, as the Hodges-Lehmann estimate
/// and the distribution-free interval of the Wilcoxon signed-rank test, in
/// log space: of the n(n+1)/2 Walsh averages (d_i + d_j) / 2, i <= j, of
/// d_i = ln(b_i / a_i), the median, and the C-th smallest and C-th largest
/// with C and the coverage from [`signed_rank`] (Hodges and Lehmann, Ann.
/// Math. Statist. 34, 1963; Hollander, Wolfe and Chicken, Nonparametric
/// Statistical Methods, 3rd ed., 2014, sec. 3.2). Returns (estimate, lo, hi)
/// as ratios. The coverage is exact for independent pairs whose d_i are
/// symmetric about their center, whatever their shape: on A/A sets the two
/// runs of a pair are exchangeable, which makes d_i symmetric about 0, and
/// a factor common to both runs of a pair (drift across rounds) cancels in
/// d_i. In a simulation of 2000 set pairs per case against a sign-test
/// interval, a paired t interval, a paired percentile bootstrap and the
/// bootstrap of independent sets, it held its coverage at 5 to 20 pairs
/// under normal, skewed, outlying, bimodal and drifting noise. The paired
/// bootstrap covered 87 percent at 7 pairs, the paired t interval lost most
/// of its power where one run in ten is an outlier, and the sign-test
/// interval covers up to 99.2 percent at 6 to 8 pairs and has less power
/// there than at 5 (the numbers are in the pull request that introduced
/// this function).
pub fn paired_ratio(a: &[f64], b: &[f64]) -> (f64, f64, f64) {
    let d: Vec<f64> = a.iter().zip(b).map(|(x, y)| (y / x).ln()).collect();
    let mut walsh = Vec::with_capacity(d.len() * (d.len() + 1) / 2);
    for (i, x) in d.iter().enumerate() {
        walsh.extend(d[i..].iter().map(|y| 0.5 * (x + y)));
    }
    walsh.sort_by(|x, y| x.total_cmp(y));
    let c = signed_rank(d.len()).0;
    let m = walsh.len();
    (median(&walsh).exp(), walsh[c - 1].exp(), walsh[m - c].exp())
}

/// Least-squares a + b x through the points; (a, b, rms residual).
pub fn line(x: &[f64], y: &[f64]) -> (f64, f64, f64) {
    let k = x.len() as f64;
    let (mx, my) = (sum(x.iter().copied()) / k, sum(y.iter().copied()) / k);
    let sxx = sum(x.iter().map(|u| (u - mx) * (u - mx)));
    let b = sum(x.iter().zip(y).map(|(u, w)| (u - mx) * (w - my))) / sxx;
    let a = my - b * mx;
    let res = sum(x
        .iter()
        .zip(y)
        .map(|(u, w)| (w - a - b * u) * (w - a - b * u)))
        / k;
    (a, b, res.sqrt())
}

/// The model c n^p log^q(n) fitted to y > 0 by least squares in log space,
/// log y - q log log n = log c + p log n, for each q in LOG_POWERS (q > 0
/// only where every n > 1); the q with the smallest residual. Returns (c, p,
/// q, rms residual of log y).
pub fn power_fit(n: &[f64], y: &[f64]) -> (f64, f64, i32, f64) {
    let mut best: Option<(f64, f64, i32, f64)> = None;
    let small = n.iter().any(|&u| u <= 1.0);
    for q in LOG_POWERS.into_iter().filter(|&q| q == 0 || !small) {
        let ly: Vec<f64> = match q {
            0 => y.iter().map(|w| w.ln()).collect(),
            _ => n
                .iter()
                .zip(y)
                .map(|(u, w)| w.ln() - q as f64 * u.ln().ln())
                .collect(),
        };
        let (a, p, res) = line(&n.iter().map(|u| u.ln()).collect::<Vec<_>>(), &ly);
        if best.is_none_or(|b| res < b.3) {
            best = Some((a.exp(), p, q, res));
        }
    }
    best.unwrap_or((f64::NAN, f64::NAN, 0, f64::NAN))
}

/// d log y / d log n of c n^p log^q(n) at n.
pub fn local_exponent(p: f64, q: i32, n: f64) -> f64 {
    p + q as f64 / n.ln()
}

/// The serial fraction e = (1/S - 1/p) / (1 - 1/p) of a speedup S on p
/// times the base thread count (Karp and Flatt, CACM 1990).
pub fn karp_flatt(speedup: f64, p: f64) -> f64 {
    (1.0 / speedup - 1.0 / p) / (1.0 - 1.0 / p)
}
