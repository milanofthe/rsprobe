//! Sums, medians, the interval of paired ratios and the scaling fit.

use crate::constants::{CONFIDENCE, EXACT_PATTERNS, LOG_POWERS, PATTERN_DRAWS, SEED};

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
    s.sort_by(f64::total_cmp);
    sorted_median(&s)
}

fn sorted_median(s: &[f64]) -> f64 {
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

    /// Uniform in 0..n by Lemire's multiply-shift with rejection.
    pub fn below(&mut self, n: usize) -> usize {
        let n = n as u64;
        loop {
            let product = self.next_u64() as u128 * n as u128;
            let low = product as u64;
            if low >= n || low >= n.wrapping_neg() % n {
                return (product >> 64) as usize;
            }
        }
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

fn interval_rank(p: &[f64]) -> (usize, f64) {
    let (mut c, mut below) = (1, p[0]);
    while c + 1 < p.len() && 2.0 * (below + p[c]) <= 1.0 - CONFIDENCE {
        below += p[c];
        c += 1;
    }
    (c, 1.0 - 2.0 * below)
}

/// The rank C of the signed-rank interval of n pairs and its coverage: the
/// largest C whose interval covers at least CONFIDENCE, or C = 1, the
/// widest interval, where no C does (n = 5: 93.75 percent). The coverage is
/// 1 - 2 P(T+ <= C - 1) under the exact null distribution of the
/// signed-rank statistic T+, the number of the 2^n sign patterns with each
/// rank sum, built by adding the ranks one at a time.
pub fn signed_rank(n: usize) -> (usize, f64) {
    if n == 0 {
        return (1, 0.0);
    }
    let m = n * (n + 1) / 2;
    let mut p = vec![0.0; m + 1];
    p[0] = 1.0;
    for rank in 1..=n {
        for s in (0..=m).rev() {
            p[s] = 0.5 * (p[s] + if s >= rank { p[s - rank] } else { 0.0 });
        }
    }
    interval_rank(&p)
}

/// The rank C of the Mann-Whitney interval of a shift between groups of m
/// and k values and its coverage, chosen as in [`signed_rank`], from the
/// exact null distribution of U, the number of pairs in which the value of
/// the first group is larger: P_{m,k}(u) = m/(m+k) P_{m-1,k}(u-k) + k/(m+k)
/// P_{m,k-1}(u), by whether the largest value is in the first group, and
/// P_{0,k} = P_{m,0} puts all mass on U = 0.
pub fn mann_whitney(m: usize, k: usize) -> (usize, f64) {
    if m == 0 || k == 0 {
        return (1, 0.0);
    }
    let mut row: Vec<Vec<f64>> = (0..=k).map(|_| vec![1.0]).collect();
    for i in 1..=m {
        let mut next: Vec<Vec<f64>> = vec![vec![1.0]];
        for j in 1..=k {
            let w = (i as f64 / (i + j) as f64, j as f64 / (i + j) as f64);
            let mut p = vec![0.0; i * j + 1];
            for (u, x) in row[j].iter().enumerate() {
                p[u + j] += w.0 * x;
            }
            for (u, x) in next[j - 1].iter().enumerate() {
                p[u] += w.1 * x;
            }
            next.push(p);
        }
        row = next;
    }
    interval_rank(&row[k])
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
    let d = log_ratios(a, b);
    paired_interval(&d, signed_rank(d.len()).0)
}

fn paired_interval(d: &[f64], rank: usize) -> (f64, f64, f64) {
    let mut walsh = Vec::with_capacity(d.len() * (d.len() + 1) / 2);
    for (i, x) in d.iter().enumerate() {
        walsh.extend(d[i..].iter().map(|y| 0.5 * (x + y)));
    }
    ends(walsh, rank)
}

/// The ratio b_i / a_i of n rounds of a two-period crossover, where `ab[i]`
/// says that a ran first in round i: in log space, with c_i = ln(second /
/// first) the effect of b over a is tau + pi in a round AB and pi - tau in a
/// round BA, pi the effect of the second position, so that half the shift
/// of c between the groups is tau whatever pi is (Koch, Biometrics 28,
/// 1972). Returns half the Hodges-Lehmann estimate of the shift, the median
/// of (d_j + d_k) / 2 over j in AB and k in BA with d = ln(b / a), and half
/// the C-th smallest and C-th largest of those differences with C from
/// [`mann_whitney`], as ratios. The coverage is exact where the c of each
/// group are independent and of one shape.
pub fn crossover_ratio(a: &[f64], b: &[f64], ab: &[bool]) -> (f64, f64, f64) {
    let d = log_ratios(a, b);
    let m = ab.iter().take(d.len()).filter(|x| **x).count();
    crossover_interval(&d, ab, mann_whitney(m, d.len() - m).0)
}

fn crossover_interval(d: &[f64], ab: &[bool], rank: usize) -> (f64, f64, f64) {
    let group = |first: bool| (0..d.len()).filter(move |&i| ab[i] == first);
    let mut shifts = Vec::new();
    for j in group(true) {
        shifts.extend(group(false).map(|k| 0.5 * (d[j] + d[k])));
    }
    ends(shifts, rank)
}

pub(crate) fn log_ratios(a: &[f64], b: &[f64]) -> Vec<f64> {
    a.iter().zip(b).map(|(x, y)| (y / x).ln()).collect()
}

fn ends(mut xs: Vec<f64>, c: usize) -> (f64, f64, f64) {
    if xs.is_empty() {
        return (f64::NAN, f64::NAN, f64::NAN);
    }
    xs.sort_by(f64::total_cmp);
    let m = xs.len();
    let c = c.clamp(1, m);
    (sorted_median(&xs).exp(), xs[c - 1].exp(), xs[m - c].exp())
}

/// How a comparison analyses its pairs: as paired ratios, or as a
/// two-period crossover where the order of each round is known (`ab[i]`: a
/// ran first in round i) and the rounds of each order allow an interval of
/// CONFIDENCE ([`Design::of`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Design {
    #[default]
    Paired,
    Crossover(Vec<bool>),
}

impl Design {
    /// The crossover where the order of n pairs is known and the widest
    /// Mann-Whitney interval of its groups covers CONFIDENCE (4 rounds of
    /// each order: 97.1 percent; 3 and 4: 94.3), the paired design
    /// otherwise. The choice depends on the order alone, which `ab` draws
    /// before the rounds run, and not on the values.
    pub fn of(order: Option<Vec<bool>>, n: usize) -> Design {
        match order {
            Some(ab) if ab.len() == n => {
                let m = ab.iter().filter(|x| **x).count();
                match mann_whitney(m, n - m).1 >= CONFIDENCE {
                    true => Design::Crossover(ab),
                    false => Design::Paired,
                }
            }
            _ => Design::Paired,
        }
    }

    /// B/A over the pairs with its interval: [`paired_ratio`] or
    /// [`crossover_ratio`].
    pub fn ratio(&self, a: &[f64], b: &[f64]) -> (f64, f64, f64) {
        let d = log_ratios(a, b);
        self.interval_with_rank(&d, self.rank_and_coverage(d.len()).0)
    }

    pub(crate) fn rank_and_coverage(&self, n: usize) -> (usize, f64) {
        match self {
            Design::Paired => signed_rank(n),
            Design::Crossover(ab) => {
                let m = ab.iter().take(n).filter(|x| **x).count();
                mann_whitney(m, n - m)
            }
        }
    }

    pub(crate) fn interval_with_rank(&self, d: &[f64], rank: usize) -> (f64, f64, f64) {
        match self {
            Design::Paired => paired_interval(d, rank),
            Design::Crossover(ab) => crossover_interval(d, ab, rank),
        }
    }

    /// The coverage of the interval at n pairs.
    pub fn coverage(&self, n: usize) -> f64 {
        self.rank_and_coverage(n).1
    }

    /// The smallest p-value that [`Design::max_t`] can give at n pairs where
    /// it enumerates: one over the number of rearrangements, 2^-n paired and
    /// 1 / C(n, m) as a crossover with m rounds AB (1/32 at 5 pairs, 1/70 as
    /// a crossover of 4 and 4 rounds, 1/252 of 5 and 5).
    pub fn least_p(&self, n: usize) -> f64 {
        rearrangements(n, self.labels())
            .filter(|&c| c > 0)
            .map_or(0.0, |c| 1.0 / c as f64)
    }

    fn labels(&self) -> Option<usize> {
        match self {
            Design::Paired => None,
            Design::Crossover(ab) => Some(ab.iter().filter(|x| **x).count()),
        }
    }

    /// Adjusted p-values of H hypotheses on the same rounds, each that B/A
    /// of its series d_h = ln(b_h / a_h) is at most exp(margin), by max-T
    /// (Westfall and Young, Resampling-Based Multiple Testing, 1993, sec.
    /// 2.6) over the rearrangements of the rounds that leave the null at its
    /// boundary unchanged. Paired, these are the 2^n swaps of the two runs
    /// of a round, which flip the sign of e = d - margin in every hypothesis
    /// at once, and the statistic is the signed-rank sum of nonzero e.
    /// Both designs assign tied values their average rank. As a
    /// crossover they are the assignments of the rounds to the orders with
    /// the observed group sizes, and the statistic is the rank sum in the
    /// rounds AB of u, which is c - margin there and c + margin in the rounds
    /// BA with c = ln(second/first), that of Mann-Whitney. The maximum over the
    /// hypotheses keeps the dependence between them, which comes from the
    /// rounds they share. With one hypothesis the p-value is that of the
    /// exact test, so that p <= (1 - coverage) / 2 where the lower end of the
    /// interval of [`Design::ratio`] lies above exp(margin). The
    /// rearrangements are enumerated where there are at most EXACT_PATTERNS
    /// of them (all flips of 20 rounds, all assignments of 22 rounds to two
    /// orders of 11); otherwise PATTERN_DRAWS of them are drawn with a fixed
    /// seed and p = (1 + hits) / (1 + draws), which keeps the level (Phipson
    /// and Smyth, Stat. Appl. Genet. Mol. Biol. 9, 2010).
    pub fn max_t(&self, d: &[Vec<f64>], margin: f64) -> Vec<f64> {
        match self {
            Design::Paired => {
                let h = d
                    .iter()
                    .map(|d| ranked(d.iter().map(|x| x - margin).collect(), true));
                max_t(
                    &h.collect::<Vec<_>>(),
                    &vec![false; d.first().map_or(0, Vec::len)],
                    None,
                )
            }
            Design::Crossover(ab) => {
                let u = |d: &Vec<f64>| -> Vec<f64> {
                    d.iter()
                        .zip(ab)
                        .map(|(x, &first)| if first { x - margin } else { margin - x })
                        .collect()
                };
                let h: Vec<_> = d.iter().map(|d| ranked(u(d), false)).collect();
                max_t(&h, ab, self.labels())
            }
        }
    }
}

fn ranked(e: Vec<f64>, signed: bool) -> Vec<(f64, bool)> {
    let key = |i: usize| if signed { e[i].abs() } else { e[i] };
    let mut by: Vec<_> = (0..e.len()).filter(|&i| !signed || e[i] != 0.0).collect();
    by.sort_by(|&i, &j| key(i).total_cmp(&key(j)));
    let mut ranks = vec![(0.0, false); e.len()];
    let mut start = 1;
    for group in by.chunk_by(|&i, &j| key(i) == key(j)) {
        let rank = start as f64 + (group.len() - 1) as f64 / 2.0;
        for &i in group {
            ranks[i] = (rank, signed && e[i] > 0.0);
        }
        start += group.len();
    }
    ranks
}

fn rearrangements(n: usize, labels: Option<usize>) -> Option<u64> {
    match labels {
        None => (n < 64).then(|| 1u64 << n),
        Some(k) if k <= n => {
            let k = k.min(n - k);
            (0..k)
                .try_fold(1u128, |c, i| {
                    c.checked_mul((n - i) as u128).map(|c| c / (i + 1) as u128)
                })
                .and_then(|c| u64::try_from(c).ok())
        }
        Some(_) => Some(0),
    }
}

fn enumerated_rearrangements(n: usize, labels: Option<usize>) -> Option<u64> {
    rearrangements(n, labels).filter(|&c| n < 64 && c <= EXACT_PATTERNS)
}

fn max_t(h: &[Vec<(f64, bool)>], observed: &[bool], labels: Option<usize>) -> Vec<f64> {
    let n = observed.len();
    let t = |g: &[bool], h: &[(f64, bool)]| -> f64 {
        let mut s = 0.0;
        for (&(r, flag), &gi) in h.iter().zip(g) {
            if flag != gi {
                s += r;
            }
        }
        s
    };
    let at: Vec<f64> = h.iter().map(|h| t(observed, h)).collect();
    let mut hits = vec![0u64; h.len()];
    let mut tally = |g: &[bool]| {
        let top = h.iter().map(|h| t(g, h)).fold(f64::MIN, f64::max);
        for (k, o) in at.iter().enumerate() {
            hits[k] += (top >= *o) as u64;
        }
    };
    let mut g = vec![false; n];
    if let Some(count) = enumerated_rearrangements(n, labels) {
        let masks: Box<dyn Iterator<Item = u64>> = match labels {
            None => Box::new(0..1u64 << n),
            Some(k) => Box::new(
                std::iter::successors(Some((1u64 << k) - 1), |&x| next_with_as_many_bits(x))
                    .take_while(|&x| x < 1u64 << n),
            ),
        };
        for mask in masks {
            for (i, gi) in g.iter_mut().enumerate() {
                *gi = mask >> i & 1 == 1;
            }
            tally(&g);
        }
        hits.iter().map(|&k| k as f64 / count as f64).collect()
    } else {
        let mut rng = Rng::new(SEED);
        let mut order: Vec<usize> = (0..n).collect();
        for _ in 0..PATTERN_DRAWS {
            match labels {
                None => g.iter_mut().for_each(|x| *x = rng.next_u64() >> 63 == 1),
                Some(k) => {
                    rng.shuffle(&mut order);
                    g.fill(false);
                    order[..k].iter().for_each(|&i| g[i] = true);
                }
            }
            tally(&g);
        }
        let draws = (PATTERN_DRAWS + 1) as f64;
        hits.iter().map(|&k| (k + 1) as f64 / draws).collect()
    }
}

fn next_with_as_many_bits(x: u64) -> Option<u64> {
    let low = x.isolate_lowest_one();
    let r = x + low;
    (low > 0).then(|| (((r ^ x) >> 2) / low) | r)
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
    if q == 0 {
        p
    } else {
        p + q as f64 / n.ln()
    }
}
