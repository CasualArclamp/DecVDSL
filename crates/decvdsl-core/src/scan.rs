// made by CasualArclamp
//! The scan: the receiver sees 2 MHz, thus some steps make the full map.

use crate::map::{Map, Tone};
use crate::reader::Reader;
use crate::spectrum::{Rows, guard, level};
use crate::{C32, Kind, TONE};
use decsig_dsp::median;
use decsig_radio::{Kind as Control, Radio, Result};

pub const LOW: f64 = 0.5e6;
pub const HIGH: f64 = 17.7e6;

/// The centre frequencies of the steps, Hz. The steps overlap.
pub fn steps(rate: f64) -> Vec<f64> {
    let use_ = 0.86 * rate;
    let n = ((HIGH - LOW) / (use_ - 0.06e6)).ceil();
    let (a, b) = (LOW + use_ / 2.0, HIGH - use_ / 2.0);
    (0..n as usize).map(|i| (a + (b - a) * i as f64 / (n - 1.0)).round()).collect()
}

/// The result of one step.
pub struct Step {
    pub centre: f64,
    pub tones: Vec<Tone>,
    pub guard: Vec<(f64, f32)>,
    /// The part of the samples at the end of the scale.
    pub clipped: f32,
}

pub fn clipped(x: &[C32]) -> f32 {
    x.iter().filter(|v| v.re.abs().max(v.im.abs()) > 0.985).count() as f32 / x.len().max(1) as f32
}

/// `gain`: the gain of the receiver, dB.
pub fn analyse(x: &[C32], rate: f64, centre: f64, gain: f32) -> Step {
    let mut rows = vec![];
    let mut r = Rows::new(rate, 1.0);
    r.push(x, &mut rows);
    let n = rows.len().max(1) as f32;
    let mut mean = vec![0f32; crate::spectrum::BINS];
    rows.iter().for_each(|r| mean.iter_mut().zip(r).for_each(|(m, v)| *m += v / n));
    let reader = Reader::block(rate, centre, x);
    // Without the sync symbol, a name can come from a radio signal.
    let proved = reader.proved();
    let half = (0.45 * rate / TONE) as i64;
    let zero = (centre / TONE).round() as i64;
    let tones = (zero - half..=zero + half)
        .filter(|n| *n > 0)
        .filter_map(|number| {
            let (kind, snr) = reader.tone(number).filter(|_| proved).unwrap_or((Kind::Off, None));
            Some(Tone { number, level: level(&mean, rate, centre, number)? - gain, kind, snr, disturbed: false })
        })
        .collect();
    let guard = guard(x, rate, centre).into_iter().map(|(hz, v)| (hz / 1e6, v)).collect();
    Step { centre, tones, guard, clipped: clipped(x) }
}

/// Joins the steps. The common tones of two steps correct the level.
#[derive(Default)]
pub struct Join {
    pub map: Map,
    /// The centre of the step that gave each tone, Hz.
    from: Vec<f64>,
}

impl Join {
    pub fn add(&mut self, s: Step) {
        self.from.resize(crate::map::TONES, f64::NAN);
        let mut d: Vec<f32> = s.tones.iter().filter_map(|t| self.map.get(t.number).map(|o| o.level - t.level)).collect();
        // A large difference is not from the receiver, but from a station that comes and goes.
        let d = if d.len() < 8 { 0.0 } else { median(&mut d).clamp(-6.0, 6.0) };
        for t in &s.tones {
            let far = |c: f64| (t.number as f64 * TONE - c).abs();
            if let Some(old) = self.map.get(t.number) {
                let before = self.from[t.number as usize];
                let better = far(s.centre) < far(before);
                if old.kind.named() && !t.kind.named() || (!better && (old.kind.named() || !t.kind.named())) {
                    continue;
                }
            }
            if let Some(v) = self.from.get_mut(t.number as usize) {
                *v = s.centre;
                self.map.set(Tone { level: t.level + d, ..*t });
            }
        }
        for g in s.guard {
            match self.map.guard.iter_mut().find(|o| (o.0 - g.0).abs() < 0.08) {
                Some(o) => o.1 = o.1.max(g.1),
                None => self.map.guard.push(g),
            }
        }
        self.map.guard.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.map.mark();
    }
}

/// The gain steps of a receiver, dB.
pub fn gains(r: &dyn Radio) -> Vec<f32> {
    let c = r.controls().into_iter().find(|c| c.key == "gain");
    match c.map(|c| c.kind) {
        Some(Control::Choice(v)) => v.iter().filter_map(|t| t.trim_end_matches(" dB").parse().ok()).collect(),
        _ => vec![],
    }
}

/// The present gain: its number in [`gains`], and dB.
pub fn gain(r: &dyn Radio) -> (usize, f32) {
    let i = r.controls().iter().find(|c| c.key == "gain").map_or(0, |c| c.value as usize);
    (i, gains(r).get(i).copied().unwrap_or(0.0))
}

pub fn read(r: &mut dyn Radio, seconds: f64) -> Result<Vec<C32>> {
    let n = (seconds * r.rate()) as usize;
    let mut x = Vec::with_capacity(n + 40_000);
    while x.len() < n {
        r.read(&mut x)?;
    }
    Ok(x)
}

/// Select a fixed gain for this frequency: high, but with no overload.
pub fn set_gain(r: &mut dyn Radio, first: usize) -> Result<()> {
    let count = gains(r).len();
    if count == 0 {
        return Ok(());
    }
    let mut i = first.min(count - 1);
    r.set("gain", i as f64)?;
    let mut fell = false;
    for _ in 0..12 {
        // The first part has the old gain.
        read(r, 0.05)?;
        let x = read(r, 0.05)?;
        let rms = decsig_dsp::power(&x).sqrt();
        let next = if clipped(&x) > 1e-5 || rms > 0.25 {
            fell = true;
            i.saturating_sub(2)
        } else if rms < 0.06 && !fell {
            (i + 2).min(count - 1)
        } else {
            i
        };
        if next == i {
            break;
        }
        i = next;
        r.set("gain", i as f64)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::generate::{Scene, Simulated};
    use crate::map::Plan;

    #[test]
    fn the_steps_overlap_and_have_the_full_range() {
        let s = steps(2.048e6);
        assert_eq!(s.len(), 11);
        assert!(s.windows(2).all(|w| w[1] - w[0] < 0.86 * 2.048e6 - 40_000.0), "{s:?}");
        assert!(s[0] - 0.43 * 2.048e6 <= LOW + 1.0 && s[10] + 0.43 * 2.048e6 >= HIGH - 1.0);
    }

    #[test]
    fn a_scan_finds_the_bands_the_dip_and_the_stations() {
        let scene = Scene::example(18.0);
        let sent = scene.tones.clone();
        // Each step has its own thread, as in the program.
        let all: Vec<_> = steps(2.048e6)
            .into_iter()
            .map(|c| {
                let scene = scene.clone();
                std::thread::spawn(move || {
                    let x = Simulated::new(scene, 2.048e6, c, false).samples(2 * 2_048_000);
                    analyse(&x, 2.048e6, c, 0.0)
                })
            })
            .collect();
        let mut j = Join::default();
        all.into_iter().for_each(|s| j.add(s.join().unwrap()));
        let b = j.map.strongest().unwrap();
        assert!((b.from - 2119).abs() <= 1 && (b.to - 2773).abs() <= 1, "{b:?}");
        let (mut good, mut wrong) = (0, 0);
        for t in sent.iter().filter(|t| t.number > 2000) {
            let k = j.map.get(t.number).unwrap().kind;
            good += usize::from(k == t.kind);
            wrong += usize::from(k != t.kind && k.named());
        }
        assert!(good >= 600 && wrong <= 2, "{good} correct, {wrong} wrong");
        let d = j.map.dips(b);
        assert!(d.len() == 1 && (d[0].mhz - 10.49).abs() < 0.04, "{d:?}");
        let station = (9.65e6 / TONE).round() as i64;
        assert!((station - 1..=station + 1).any(|n| j.map.get(n).unwrap().disturbed));
        assert_eq!(j.map.plan(), Plan::P998);
        // The weak band has no names, but its guard time is visible.
        assert!(j.map.signal(&[], 4.95), "{:?}", j.map.guard);
        let false_ = j.map.guard.iter().filter(|g| g.1 > 6.0 && !(4.6..5.35).contains(&g.0) && !(9.0..12.1).contains(&g.0)).count();
        assert_eq!(false_, 0, "{:?}", j.map.guard);
    }
}
