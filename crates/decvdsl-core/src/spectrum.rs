// made by CasualArclamp
//! Spectra: rows for the waterfall, and the level of each tone place.

use crate::{C32, TONE};
use decsig_dsp::spec;
use std::f64::consts::TAU;

/// Bins of a row: 500 Hz at 2.048 MS/s.
pub const BINS: usize = 4096;

/// Makes one power row from a number of windows. Bin 0 is the low end of the band.
pub struct Rows {
    window: Vec<f32>,
    rest: Vec<C32>,
    sum: Vec<f32>,
    count: usize,
    of: usize,
}

impl Rows {
    /// `rows`: rows each second.
    pub fn new(rate: f64, rows: f64) -> Self {
        let window: Vec<f32> = (0..BINS).map(|i| (0.5 - 0.5 * (TAU * i as f64 / BINS as f64).cos()) as f32).collect();
        Self { window, rest: vec![], sum: vec![0.0; BINS], count: 0, of: (rate / BINS as f64 / rows).round().max(1.0) as usize }
    }

    pub fn push(&mut self, x: &[C32], out: &mut Vec<Vec<f32>>) {
        self.rest.extend_from_slice(x);
        let whole = self.rest.len() / BINS * BINS;
        // The power of the window, and of the FFT. The sum of the bins is the power of the signal.
        let g = 1.0 / (0.375 * (BINS as f32).powi(2));
        for part in self.rest[..whole].chunks_exact(BINS) {
            let mut s: Vec<C32> = part.iter().zip(&self.window).map(|(v, w)| *v * *w).collect();
            spec::fft(&mut s);
            for (i, v) in s.iter().enumerate() {
                self.sum[(i + BINS / 2) % BINS] += v.norm_sqr() * g;
            }
            self.count += 1;
            if self.count == self.of {
                let k = 1.0 / self.of as f32;
                out.push(self.sum.iter().map(|v| v * k).collect());
                self.sum.fill(0.0);
                self.count = 0;
            }
        }
        self.rest.drain(..whole);
    }
}

/// The level of the tone `number` in a power row, dB over full scale.
pub fn level(row: &[f32], rate: f64, centre: f64, number: i64) -> Option<f32> {
    let bin = rate / row.len() as f64;
    let at = |hz: f64| (hz - centre) / bin + row.len() as f64 / 2.0;
    let (a, b) = (at((number as f64 - 0.5) * TONE) + 0.5, at((number as f64 + 0.5) * TONE) + 0.5);
    if a < 0.0 || b > row.len() as f64 {
        return None;
    }
    // A bin at the edge counts with its part: a tone place is not a full number of bins.
    let (i, j) = (a as usize, (b as usize).min(row.len() - 1));
    let sum = row[i..=j].iter().sum::<f32>() - row[i] * a.fract() as f32 - row[j] * (1.0 - b.fract()) as f32;
    Some(10.0 * sum.max(1e-20).log10())
}

/// The strength of the guard-time line in parts of the band: (centre Hz, times over the noise).
/// Each part has 40 tones. A part finds a signal that is too weak for the names of its tones.
pub fn guard(x: &[C32], rate: f64, centre: f64) -> Vec<(f64, f32)> {
    let len = spec::fast_len(x.len());
    let mut s = x.to_vec();
    s.resize(len, C32::ZERO);
    spec::fft(&mut s);
    let bin = rate / len as f64;
    let width = 40.0 * TONE;
    let n = (0.88 * rate / width) as i64;
    (0..n)
        .map(|i| {
            let mid = (i as f64 - (n - 1) as f64 / 2.0) * width;
            let size = spec::fast_len((width * 1.15 / bin) as usize);
            let low = (mid / bin).round() as i64 - size as i64 / 2;
            // The part, moved to 0 Hz: two short edges prevent ringing.
            let edge = size / 16;
            let mut y: Vec<C32> = (0..size)
                .map(|k| {
                    let e = (k.min(size - 1 - k) as f32 / edge as f32).min(1.0);
                    s[(low + k as i64).rem_euclid(len as i64) as usize] * e
                })
                .collect();
            y.rotate_left(size / 2);
            spec::ifft_raw(&mut y);
            let r = size as f64 * bin;
            let late = r / TONE;
            let (l, f) = (late as usize, late.fract() as f32);
            // Equal weight for all times: a pulse cannot make the line.
            let mut w: Vec<C32> = (0..size - l - 1)
                .map(|n| {
                    let v = (y[n + l] * (1.0 - f) + y[n + l + 1] * f) * y[n].conj();
                    v / v.norm().max(1e-20).sqrt()
                })
                .collect();
            w.resize(spec::fast_len(2 * w.len()), C32::ZERO);
            let b = r / w.len() as f64;
            spec::fft(&mut w);
            let at = |hz: f64| (hz / b) as usize;
            // The guard time is short, thus its second line is almost as strong as the first. A
            // sound of 4000 Hz on a radio station has no second line.
            let line = |hz: f64| {
                let v = |a: f64, b: f64| w[at(hz + a)..=at(hz + b)].iter().map(|v| v.norm());
                let mut noise: Vec<f32> = v(-400.0, -10.0).chain(v(10.0, 400.0)).collect();
                v(-0.8 * hz / 4000.0, 0.8 * hz / 4000.0).fold(0.0, f32::max) / decsig_dsp::median(&mut noise).max(1e-20)
            };
            (centre + mid, line(4000.0).min(1.2 * line(8000.0)))
        })
        .collect()
}
