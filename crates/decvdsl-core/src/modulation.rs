// made by CasualArclamp
//! Which modulation a tone has.
//!
//! Each candidate gives the mean square distance `s` to its nearest point. With `m` points, the
//! probability of the symbols is about (1 / (m s)) to the power of the count. The candidate with
//! the smallest `m s` thus wins. Noise with no points has the value 1: a tone without a clear
//! winner below 1 has no name.

use decsig_dsp::{C32, cis};
use std::sync::LazyLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash)]
pub enum Kind {
    /// No signal, only noise.
    Off,
    Bpsk,
    Qpsk,
    /// Eight points, 3 bits.
    Eight,
    Qam16,
    /// More states, too weak, or disturbed.
    #[default]
    Unclear,
}

impl Kind {
    pub const ALL: [Self; 6] = [Self::Off, Self::Bpsk, Self::Qpsk, Self::Eight, Self::Qam16, Self::Unclear];

    pub fn word(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Bpsk => "BPSK",
            Self::Qpsk => "QPSK",
            Self::Eight => "8-QAM",
            Self::Qam16 => "16-QAM",
            Self::Unclear => "unclear",
        }
    }
    pub fn bits(self) -> u32 {
        match self {
            Self::Bpsk => 1,
            Self::Qpsk => 2,
            Self::Eight => 3,
            Self::Qam16 => 4,
            _ => 0,
        }
    }
    /// The reader sees the points of this modulation.
    pub fn named(self) -> bool {
        self.bits() > 0
    }
}

/// The points of a modulation with mean power 1 (clause 10.3.3.2).
pub fn points(k: Kind) -> &'static [C32] {
    static ALL: LazyLock<[Vec<C32>; 4]> = LazyLock::new(|| {
        let unit = |v: Vec<(i32, i32)>| {
            let p = v.iter().map(|(a, b)| a * a + b * b).sum::<i32>() as f32 / v.len() as f32;
            v.iter().map(|(a, b)| C32::new(*a as f32, *b as f32) / p.sqrt()).collect::<Vec<_>>()
        };
        let grid = [-3, -1, 1, 3];
        [
            unit(vec![(1, 1), (-1, -1)]),
            unit(vec![(1, 1), (1, -1), (-1, 1), (-1, -1)]),
            unit(vec![(1, 1), (1, -1), (-1, 1), (-1, -1), (-3, 1), (1, 3), (-1, -3), (3, -1)]),
            unit(grid.iter().flat_map(|a| grid.map(|b| (*a, b))).collect()),
        ]
    });
    match k {
        Kind::Bpsk => &ALL[0],
        Kind::Qpsk => &ALL[1],
        Kind::Eight => &ALL[2],
        Kind::Qam16 => &ALL[3],
        _ => &[],
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Match {
    pub kind: Kind,
    /// Symbol SNR, dB. Only for a named modulation.
    pub snr: Option<f32>,
    /// The turn from the phase tracker to the points.
    pub turn: C32,
}

/// `m s` for a set of points, and `s`.
fn distance(z: &[C32], of: &[C32], turn: C32) -> (f32, f32) {
    let mut s = 0.1f32;
    for _ in 0..3 {
        // The points have the power of the signal without the noise.
        let g = (1.0 - s).max(0.05).sqrt();
        s = z
            .iter()
            .map(|v| {
                let v = *v * turn;
                of.iter().map(|p| (v - *p * g).norm_sqr()).fold(f32::MAX, f32::min)
            })
            .sum::<f32>()
            / z.len() as f32;
    }
    (s * of.len() as f32, s)
}

/// `z`: symbols from the phase tracker, which puts the mean fourth power at 180 degrees.
pub fn find(z: &[C32]) -> Match {
    let none = |kind| Match { kind, snr: None, turn: C32::new(1.0, 0.0) };
    if z.len() < 200 {
        return none(Kind::Unclear);
    }
    let p = z.iter().map(|v| v.norm_sqr()).sum::<f32>() / z.len() as f32;
    if p < 1e-20 {
        return none(Kind::Off);
    }
    let z: Vec<C32> = z.iter().map(|v| *v / p.sqrt()).collect();
    let mut all: Vec<(f32, f32, Kind, C32)> = vec![];
    for k in [Kind::Bpsk, Kind::Qpsk, Kind::Eight, Kind::Qam16] {
        let of = points(k);
        // The tracker can hold BPSK on one of two diagonals. The mean fourth power of eight
        // points is not at 180 degrees.
        let base = {
            let m: C32 = of.iter().map(|v| (*v / v.norm()).powu(4)).sum();
            f64::from(m.arg()) / 4.0 - std::f64::consts::FRAC_PI_4
        };
        let turns = if k == Kind::Bpsk { 2 } else { 1 };
        for i in 0..turns {
            let turn = cis(base + f64::from(i) * std::f64::consts::FRAC_PI_2);
            let (v, s) = distance(&z, of, turn);
            all.push((v, s, k, turn));
        }
    }
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (best, s, kind, turn) = all[0];
    let second = all.iter().find(|v| v.2 != kind).map_or(9.0, |v| v.0);
    if best < 0.92 && best < 0.85 * second {
        return Match { kind, snr: Some(10.0 * ((1.0 - s).max(1e-3) / s.max(1e-6)).log10()), turn };
    }
    // The fourth moment of noise is 2. A carrier has a smaller one, pulses have a larger one.
    let four = z.iter().map(|v| v.norm_sqr().powi(2)).sum::<f32>() / z.len() as f32;
    none(if (four - 2.0).abs() < 0.3 { Kind::Off } else { Kind::Unclear })
}

#[cfg(test)]
mod tests {
    use super::*;
    use decsig_dsp::Rng;

    /// As from the tracker: the mean fourth power is at 180 degrees.
    fn tracked(k: Kind, snr: f32, r: &mut Rng) -> Vec<C32> {
        let of = points(k);
        let s = 10f32.powf(-snr / 20.0);
        let z: Vec<C32> = (0..2000).map(|_| of[r.below(of.len())] + r.gauss() * s).collect();
        let m: C32 = z.iter().map(|v| (*v / v.norm()).powu(4)).sum();
        let t = cis(f64::from(std::f32::consts::PI - m.arg()) / 4.0);
        z.iter().map(|v| *v * t).collect()
    }

    #[test]
    fn each_modulation_has_its_name_and_its_snr() {
        let mut r = Rng::new(1);
        for (k, snr) in
            [(Kind::Bpsk, 5.0), (Kind::Bpsk, 14.0), (Kind::Qpsk, 8.0), (Kind::Qpsk, 14.0), (Kind::Eight, 13.0), (Kind::Qam16, 17.0)]
        {
            for _ in 0..20 {
                let m = find(&tracked(k, snr, &mut r));
                assert_eq!(m.kind, k, "{snr} dB");
                assert!((m.snr.unwrap() - snr).abs() < 1.2, "{k:?} {snr} dB: {:?}", m.snr);
            }
        }
    }

    #[test]
    fn noise_and_weak_tones_get_no_modulation() {
        let mut r = Rng::new(2);
        for _ in 0..50 {
            let z: Vec<C32> = (0..2000).map(|_| r.gauss()).collect();
            assert_eq!(find(&z).kind, Kind::Off);
            assert!(!matches!(find(&tracked(Kind::Qam16, 9.0, &mut r)).kind, Kind::Eight | Kind::Qam16));
        }
    }
}
