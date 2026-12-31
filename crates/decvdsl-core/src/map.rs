// made by CasualArclamp
//! The tone map: what the scan and the live band know about each tone.

use crate::{BAUD, Kind, TONE, bands};
use decsig_dsp::median;

/// The guard time of a part is a VDSL2 signal when it is this many times over the noise. Parts
/// without a signal stay below 4.
pub const LINE: f32 = 6.0;

/// The tones up to 17.7 MHz.
pub const TONES: usize = 4105;

#[derive(Clone, Copy, Debug)]
pub struct Tone {
    pub number: i64,
    /// Relative dB. The gain of the receiver is removed.
    pub level: f32,
    pub kind: Kind,
    /// Symbol SNR, dB.
    pub snr: Option<f32>,
    /// A radio station or other noise is on this tone.
    pub disturbed: bool,
}

impl Tone {
    pub fn mhz(&self) -> f64 {
        mhz(self.number)
    }
}

pub fn mhz(number: i64) -> f64 {
    number as f64 * TONE / 1e6
}

/// A part of the spectrum with VDSL2 tones: the first and the last tone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub from: i64,
    pub to: i64,
}

/// A place where the level is low.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dip {
    pub mhz: f64,
    pub depth: f32,
    /// Between the places with half of the depth, MHz.
    pub width: f64,
}

/// The frequency plan (G.993.2 annexes A and B).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Plan {
    #[default]
    P998,
    P997,
}

impl Plan {
    pub fn name(self) -> &'static str {
        match self {
            Self::P998 => "998",
            Self::P997 => "997",
        }
    }
    /// Name, first and last frequency (MHz), and "the modem of the user sends here".
    pub fn bands(self) -> [(&'static str, f64, f64, bool); 5] {
        match self {
            Self::P998 => [
                ("D1", 0.138, 3.75, false),
                ("U1", 3.75, 5.2, true),
                ("D2", 5.2, 8.5, false),
                ("U2", 8.5, 12.0, true),
                ("D3", 12.0, 17.664, false),
            ],
            Self::P997 => [
                ("D1", 0.138, 3.0, false),
                ("U1", 3.0, 5.1, true),
                ("D2", 5.1, 7.05, false),
                ("U2", 7.05, 12.0, true),
                ("D3", 12.0, 17.664, false),
            ],
        }
    }
    pub fn at(self, mhz: f64) -> Option<(&'static str, bool)> {
        self.bands().iter().find(|b| (b.1..b.2).contains(&mhz)).map(|b| (b.0, b.3))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Map {
    tones: Vec<Option<Tone>>,
    /// The strength of the guard time in parts of 172.5 kHz: (MHz, times over the noise).
    pub guard: Vec<(f64, f32)>,
}

impl Map {
    pub fn get(&self, number: i64) -> Option<&Tone> {
        self.tones.get(usize::try_from(number).ok()?)?.as_ref()
    }

    pub fn set(&mut self, t: Tone) {
        let Ok(i) = usize::try_from(t.number) else { return };
        if i < TONES {
            self.tones.resize(TONES, None);
            self.tones[i] = Some(t);
        }
    }

    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &Tone> {
        self.tones.iter().flatten()
    }

    pub fn is_empty(&self) -> bool {
        self.iter().next().is_none()
    }

    /// The parts with named tones. A gap of 150 tones (0.65 MHz) or less stays in the band: a dip
    /// can switch many tones off.
    pub fn bands(&self) -> Vec<Band> {
        let mut v: Vec<(Band, usize)> = vec![];
        for t in self.iter().filter(|t| t.kind.named()) {
            match v.last_mut() {
                Some((b, n)) if t.number - b.to <= 150 => (b.to, *n) = (t.number, *n + 1),
                _ => v.push((Band { from: t.number, to: t.number }, 1)),
            }
        }
        // Some single tones can get a name by chance. At the ends of a band, half of the next 20
        // tones must have a name.
        let full = |a: i64| self.within(Band { from: a, to: a + 19 }).filter(|t| t.kind.named()).count() >= 10;
        for (b, _) in &mut v {
            let named: Vec<i64> = self.within(*b).filter(|t| t.kind.named()).map(|t| t.number).collect();
            b.from = named.iter().copied().find(|n| full(*n)).unwrap_or(b.from);
            b.to = named.iter().rev().copied().find(|n| full(*n - 19)).unwrap_or(b.to);
        }
        v.into_iter().filter(|(b, n)| *n >= 20 && *n as i64 * 4 >= b.to - b.from).map(|v| v.0).collect()
    }

    /// The band with the largest number of named tones.
    pub fn strongest(&self) -> Option<Band> {
        self.bands().into_iter().max_by_key(|b| self.within(*b).filter(|t| t.kind.named()).count())
    }

    pub fn within(&self, b: Band) -> impl Iterator<Item = &Tone> {
        self.iter().filter(move |t| (b.from..=b.to).contains(&t.number))
    }

    /// The scan found a VDSL2 signal here.
    pub fn signal(&self, bands: &[Band], mhz: f64) -> bool {
        let n = (mhz * 1e6 / TONE).round() as i64;
        bands.iter().any(|b| (b.from..=b.to).contains(&n)) || self.guard.iter().any(|g| (g.0 - mhz).abs() < 0.087 && g.1 > LINE)
    }

    /// The centre frequency that gives the most named tones in a width of `mhz`, in MHz.
    pub fn best(&self, width: f64) -> Option<f64> {
        let b = self.strongest()?;
        let half = (width * 0.5e6 / TONE) as i64;
        let centre = (b.from..=b.to)
            .step_by(8)
            .max_by_key(|c| {
                let n = self.within(Band { from: c - half, to: c + half }).filter(|t| t.kind.named()).count();
                // The middle of equal places.
                (n, -(c - (b.from + b.to) / 2).abs())
            })
            .unwrap_or(b.from);
        Some(mhz(centre))
    }

    /// Tones with a level or an SNR that does not agree with their neighbours.
    pub fn mark(&mut self) {
        let all: Vec<Tone> = self.iter().copied().collect();
        for (i, t) in all.iter().enumerate() {
            let near = &all[i.saturating_sub(10)..(i + 11).min(all.len())];
            let mut l: Vec<f32> = near.iter().map(|t| t.level).collect();
            let mut s: Vec<f32> = near.iter().filter_map(|t| t.snr).collect();
            let strong = t.level > median(&mut l) + 3.5;
            let weak = s.len() >= 8 && t.snr.is_some_and(|v| v < median(&mut s) - 4.0);
            // An unclear tone between clear tones.
            let lost = t.kind == Kind::Unclear && near.iter().filter(|t| t.kind.named()).count() >= 14;
            if let Some(Some(v)) = self.tones.get_mut(t.number as usize) {
                v.disturbed = strong || weak || lost;
            }
        }
    }

    pub fn count(&self, b: Band, kind: Kind) -> usize {
        self.within(b).filter(|t| t.kind == kind).count()
    }

    /// Bits of a symbol times 4000, before the error correction of the line, Mbit/s.
    pub fn gross(&self, b: Band) -> f64 {
        self.within(b).map(|t| f64::from(t.kind.bits())).sum::<f64>() * BAUD / 1e6
    }

    /// The dips of a band that are 4 dB deep or more.
    pub fn dips(&self, b: Band) -> Vec<Dip> {
        let raw: Vec<(i64, f32)> = self.within(b).map(|t| (t.number, t.level)).collect();
        if raw.len() < 40 {
            return vec![];
        }
        // The median removes single stations.
        let l: Vec<f32> = (0..raw.len())
            .map(|i| median(&mut raw[i.saturating_sub(7)..(i + 8).min(raw.len())].iter().map(|v| v.1).collect::<Vec<_>>()))
            .collect();
        let mut found = vec![];
        let mut i = 0;
        while i < l.len() {
            // The lowest place before the level goes 4 dB up again.
            let mut low = i;
            let mut j = i;
            while j < l.len() && l[j] < l[low] + 4.0 {
                if l[j] < l[low] {
                    low = j;
                }
                j += 1;
            }
            if j == l.len() {
                break;
            }
            // The highest place before it, from the end of the last dip.
            let left = l[i..=low].iter().copied().fold(f32::MIN, f32::max);
            // The highest place after it, before the next fall of 4 dB.
            let (mut right, mut k) = (l[j], j);
            while k < l.len() && l[k] > right - 4.0 {
                right = right.max(l[k]);
                k += 1;
            }
            let depth = left.min(right) - l[low];
            if depth >= 4.0 {
                let half = l[low] + depth / 2.0;
                let a = (0..low).rev().find(|n| l[*n] > half).unwrap_or(0);
                let z = (low..l.len()).find(|n| l[*n] > half).unwrap_or(l.len() - 1);
                // The middle of the flat part, not a random lowest value.
                let flat: Vec<i64> = (a..=z).filter(|n| l[*n] < l[low] + 1.0).map(|n| raw[n].0).collect();
                let at = flat.iter().sum::<i64>() as f64 / flat.len() as f64 * TONE / 1e6;
                found.push(Dip { mhz: at, depth, width: mhz(raw[z].0 - raw[a].0) });
            }
            i = j;
        }
        found
    }

    /// 997 has an upstream band from 7.05 MHz. If there is no signal that shows the plan, the more
    /// common 998 is the answer.
    pub fn plan(&self) -> Plan {
        let bands = self.bands();
        // The edge at 8.5 MHz: a band that goes over it is not from the plan 998.
        let over = |f: f64| {
            let n = (f * 1e6 / TONE) as i64;
            bands.iter().any(|b| b.from < n - 40 && b.to > n + 40)
        };
        if over(8.5) || over(3.75) && !over(3.0) { Plan::P997 } else { Plan::P998 }
    }

    pub fn csv(&self) -> String {
        let mut s = String::from("tone,kHz,modulation,bits,level_dB,symbol_SNR_dB,disturbed,radio_band\n");
        for t in self.iter() {
            let khz = t.mhz() * 1000.0;
            let snr = t.snr.map(|v| format!("{v:.1}")).unwrap_or_default();
            let band = bands::at(khz).map(|b| b.names()[0].clone()).unwrap_or_default();
            s += &format!(
                "{},{khz:.2},{},{},{:.1},{snr},{},{band}\n",
                t.number,
                t.kind.word(),
                t.kind.bits(),
                t.level,
                if t.disturbed { "yes" } else { "" }
            );
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(level: impl Fn(i64) -> f32) -> Map {
        let mut m = Map::default();
        for number in 2000..2900 {
            let on = (2119..=2773).contains(&number) && !(2419..=2447).contains(&number);
            m.set(Tone {
                number,
                level: if on || (2119..=2773).contains(&number) { level(number) } else { -20.0 },
                kind: if on { Kind::Qpsk } else { Kind::Off },
                snr: on.then_some(14.0),
                disturbed: false,
            });
        }
        m
    }

    #[test]
    fn a_dip_and_a_station_have_marks() {
        let mut m = map(|n| -9.0 * (-((n - 2433) as f32 / 40.0).powi(2)).exp() + if n == 2600 { 9.0 } else { 0.0 });
        let b = m.strongest().unwrap();
        assert_eq!(b, Band { from: 2119, to: 2773 });
        let d = m.dips(b);
        assert_eq!(d.len(), 1, "{d:?}");
        assert!((d[0].mhz - mhz(2433)).abs() < 0.03 && (d[0].depth - 9.0).abs() < 0.8 && (d[0].width - 0.287).abs() < 0.06, "{d:?}");
        m.mark();
        assert_eq!(m.within(b).filter(|t| t.disturbed).map(|t| t.number).collect::<Vec<_>>(), [2600]);
        assert_eq!(m.plan(), Plan::P998);
        assert!((m.gross(b) - 626.0 * 2.0 * 0.004).abs() < 1e-9);
        assert!((m.best(1.76).unwrap() - mhz(2570)).abs() < 1.0);
    }

    #[test]
    fn a_flat_band_and_a_slope_have_no_dips() {
        assert_eq!(map(|_| 0.0).dips(Band { from: 2119, to: 2773 }), []);
        assert_eq!(map(|n| (n - 2119) as f32 / 50.0).dips(Band { from: 2119, to: 2773 }), []);
    }
}
