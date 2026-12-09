//! The inverse discrete wavelet transforms of JPEG 2000 (ITU-T T.800
//! Annex F): the reversible 5/3 in integers and the irreversible 9/7 by
//! lifting in fixed point, the samples in Q16 and the constants in Q20
//! (docs/adr/0071).

/// The fraction bits of the samples of the irreversible path.
pub(super) const SAMPLE_BITS: u32 = 16;

/// The fraction bits of the lifting constants.
const CONST_BITS: u32 = 20;

/// The lifting constants of T.800 Table F.4 in Q20.
const ALPHA: i64 = -1_663_182;
const BETA: i64 = -55_554;
const GAMMA: i64 = 925_799;
const DELTA: i64 = 465_051;
/// `K` and `1 / K`, the scaling of the low and the high samples (T.800
/// F.3.8.2, steps 1 and 2).
const K: i64 = 1_289_931;
const INV_K: i64 = 852_380;

/// Every value is held within ±2^40, so that a constant times the sum of
/// two values stays within i64.
const BOUND: i64 = 1 << 40;

fn clamp(v: i64) -> i64 {
    v.clamp(-BOUND, BOUND)
}

/// `c × v` for a Q20 constant, rounded half up.
fn mul(c: i64, v: i64) -> i64 {
    (c * v + (1 << (CONST_BITS - 1))) >> CONST_BITS
}

/// The index of the periodic symmetric extension of a signal of `n ≥ 2`
/// samples (T.800 F.3.7).
fn reflect(i: i64, n: i64) -> usize {
    let period = 2 * (n - 1);
    let m = i.rem_euclid(period);
    (if m >= n { period - m } else { m }) as usize
}

/// The 1D inverse transform of `x`, interleaved, whose first sample has
/// the absolute coordinate of parity `odd` (1D_SR, T.800 F.3.6).
pub(super) fn one_d(x: &mut [i64], odd: bool, reversible: bool, buf: &mut Vec<i64>) {
    let n = x.len();
    if n == 0 {
        return;
    }
    if n == 1 {
        if odd {
            x[0] >>= 1;
        }
        return;
    }
    let ext = if reversible { 2 } else { 4 };
    buf.clear();
    buf.extend((0..n + 2 * ext).map(|k| x[reflect(k as i64 - ext as i64, n as i64)]));
    let len = buf.len();
    // The parity of the absolute coordinate of buf[k]: even samples are
    // low, odd ones high.
    let high = (1 + ext + usize::from(odd)) % 2;
    let low = 1 - high;
    let step = |buf: &mut [i64], start: usize, f: &dyn Fn(i64, i64, i64) -> i64| {
        let mut k = if start == 0 { 2 } else { 1 };
        while k + 1 < len {
            buf[k] = clamp(f(buf[k], buf[k - 1], buf[k + 1]));
            k += 2;
        }
    };
    if reversible {
        step(buf, low, &|v, a, b| v - ((a + b + 2) >> 2));
        step(buf, high, &|v, a, b| v + ((a + b) >> 1));
    } else {
        let (mut k, mut j) = (low, high);
        while k < len {
            buf[k] = clamp(mul(K, buf[k]));
            k += 2;
        }
        while j < len {
            buf[j] = clamp(mul(INV_K, buf[j]));
            j += 2;
        }
        step(buf, low, &|v, a, b| v - mul(DELTA, a + b));
        step(buf, high, &|v, a, b| v - mul(GAMMA, a + b));
        step(buf, low, &|v, a, b| v - mul(BETA, a + b));
        step(buf, high, &|v, a, b| v - mul(ALPHA, a + b));
    }
    x.copy_from_slice(&buf[ext..ext + n]);
}

/// A rectangle of a tile-component at one resolution: `[x0, x1) × [y0,
/// y1)` in its own coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Rect {
    pub x0: u64,
    pub y0: u64,
    pub x1: u64,
    pub y1: u64,
}

impl Rect {
    pub fn width(&self) -> usize {
        (self.x1 - self.x0) as usize
    }

    pub fn height(&self) -> usize {
        (self.y1 - self.y0) as usize
    }
}

/// One level of the 2D inverse transform (2D_SR, T.800 F.3.2): the
/// samples of the resolution `rect` from its low resolution `ll` and the
/// bands `hl`, `lh` and `hh`, interleaved, then transformed by rows and
/// then by columns.
pub(super) fn two_d(
    rect: Rect,
    ll: &[i64],
    hl: &[i64],
    lh: &[i64],
    hh: &[i64],
    reversible: bool,
) -> Vec<i64> {
    let (w, h) = (rect.width(), rect.height());
    let lw = (rect.x1.div_ceil(2) - rect.x0.div_ceil(2)) as usize;
    let hw = (rect.x1 / 2 - rect.x0 / 2) as usize;
    let mut out = vec![0i64; w * h];
    (0..h).for_each(|j| {
        let v = rect.y0 + j as u64;
        let (rows_low, jj) = if v.is_multiple_of(2) {
            (true, (v / 2 - rect.y0.div_ceil(2)) as usize)
        } else {
            (false, (v / 2 - rect.y0 / 2) as usize)
        };
        let row = &mut out[j * w..(j + 1) * w];
        row.iter_mut().enumerate().for_each(|(i, o)| {
            let u = rect.x0 + i as u64;
            *o = match (rows_low, u.is_multiple_of(2)) {
                (true, true) => ll[jj * lw + (u / 2 - rect.x0.div_ceil(2)) as usize],
                (true, false) => hl[jj * hw + (u / 2 - rect.x0 / 2) as usize],
                (false, true) => lh[jj * lw + (u / 2 - rect.x0.div_ceil(2)) as usize],
                (false, false) => hh[jj * hw + (u / 2 - rect.x0 / 2) as usize],
            };
        });
    });
    let mut buf = Vec::new();
    let odd_x = rect.x0 % 2 == 1;
    out.chunks_exact_mut(w.max(1))
        .for_each(|row| one_d(row, odd_x, reversible, &mut buf));
    let odd_y = rect.y0 % 2 == 1;
    let mut column = vec![0i64; h];
    (0..w).for_each(|i| {
        column
            .iter_mut()
            .enumerate()
            .for_each(|(j, c)| *c = out[j * w + i]);
        one_d(&mut column, odd_y, reversible, &mut buf);
        column
            .iter()
            .enumerate()
            .for_each(|(j, &c)| out[j * w + i] = c);
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The forward 5/3 of T.800 F.4.8.1, to check the inverse against.
    fn forward_53(x: &[i64], odd: bool) -> Vec<i64> {
        let n = x.len();
        if n == 1 {
            return vec![if odd { 2 * x[0] } else { x[0] }];
        }
        let ext = 2;
        let mut b: Vec<i64> = (0..n + 2 * ext)
            .map(|k| x[reflect(k as i64 - ext as i64, n as i64)])
            .collect();
        let len = b.len();
        let parity = |k: usize| (k + usize::from(odd) + ext) % 2;
        (1..len - 1)
            .filter(|&k| parity(k) == 1)
            .for_each(|k| b[k] -= (b[k - 1] + b[k + 1]) >> 1);
        let c = b.clone();
        (1..len - 1)
            .filter(|&k| parity(k) == 0)
            .for_each(|k| b[k] = c[k] + ((c[k - 1] + c[k + 1] + 2) >> 2));
        b[ext..ext + n].to_vec()
    }

    #[test]
    fn the_53_inverse_undoes_the_forward() {
        let signal: Vec<i64> = (0..17).map(|i| (i * 37 % 23) - 11).collect();
        (1..signal.len()).for_each(|n| {
            [false, true].into_iter().for_each(|odd| {
                let mut y = forward_53(&signal[..n], odd);
                let mut buf = Vec::new();
                one_d(&mut y, odd, true, &mut buf);
                assert_eq!(y, signal[..n], "n {n} odd {odd}");
            });
        });
    }
}
