// made by CasualArclamp
//! Values between the samples: a windowed sinc in 512 phases.

use decsig_dsp::C32;
use std::sync::LazyLock;

/// Samples on each side.
pub const SIDE: usize = 16;
const TAPS: usize = 2 * SIDE;
const PHASES: usize = 512;

static TABLE: LazyLock<Vec<[f32; TAPS]>> = LazyLock::new(|| {
    let bessel = |x: f64| (1..30).fold((1.0, 1.0), |(s, t), k| (s + t * (x / 2.0 / k as f64).powi(2), t * (x / 2.0 / k as f64).powi(2))).0;
    (0..=PHASES)
        .map(|p| {
            let d = p as f64 / PHASES as f64;
            let mut w = [0f32; TAPS];
            for (i, w) in w.iter_mut().enumerate() {
                let x = i as f64 - (SIDE - 1) as f64 - d;
                let r = (x / SIDE as f64).clamp(-1.0, 1.0);
                let sinc = if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) };
                // Kaiser window, beta 6.
                *w = (sinc * bessel(6.0 * (1.0 - r * r).sqrt()) / bessel(6.0)) as f32;
            }
            w
        })
        .collect()
});

/// The value of `x` at the time `t`, in samples. `t` must be `SIDE` samples from the two ends.
#[inline]
pub fn at(x: &[C32], t: f64) -> C32 {
    let i = t as usize;
    let w = &TABLE[((t - i as f64) * PHASES as f64 + 0.5) as usize];
    let (mut re, mut im) = (0f32, 0f32);
    for (v, w) in x[i + 1 - SIDE..i + 1 + SIDE].iter().zip(w) {
        re += v.re * w;
        im += v.im * w;
    }
    C32::new(re, im)
}

#[cfg(test)]
mod tests {
    use super::*;
    use decsig_dsp::cis;
    use std::f64::consts::TAU;

    #[test]
    fn a_tone_keeps_its_value_between_the_samples() {
        for f in [-0.42, -0.1, 0.0, 0.3, 0.42] {
            let x: Vec<C32> = (0..200).map(|n| cis(TAU * f * f64::from(n))).collect();
            for t in [40.0, 77.33, 101.71, 150.999] {
                let e = (at(&x, t) - cis(TAU * f * t)).norm();
                assert!(e < 0.02, "{f} {t}: {e}");
            }
        }
    }
}
