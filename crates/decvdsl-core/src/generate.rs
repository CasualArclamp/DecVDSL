// made by CasualArclamp
//! A generated line for the tests: known tones, noise, dips and radio stations.

use crate::modulation::{Kind, points};
use crate::{BAUD, C32, FRAME, TONE, interp};
use decsig_dsp::{Rng, cis, spec};
use decsig_radio::{Control, Radio, Result};
use std::f64::consts::TAU;
use std::time::{Duration, Instant};

const N: usize = 512;
/// Samples of a symbol: 512 and a guard time of 40.
const SYMBOL: usize = 552;

/// A tone and its amplitude.
#[derive(Clone, Copy, Debug)]
pub struct Sent {
    pub number: i64,
    pub kind: Kind,
    pub level: f32,
}

#[derive(Clone, Debug, Default)]
pub struct Station {
    pub hz: f64,
    pub level: f32,
    /// A sound of this frequency on the carrier, Hz.
    pub sound: f64,
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub tones: Vec<Sent>,
    pub stations: Vec<Station>,
    /// The noise in the width of one tone.
    pub noise: f32,
    /// The clock of the line against the receiver.
    pub ppm: f64,
    /// A second line on the same tones: its level and its ppm.
    pub second: Option<(f32, f64)>,
}

impl Scene {
    /// A line as the one of 2026-12-31: a strong band with a dip, and a weak band. The symbol SNR
    /// is about `snr` dB at the top.
    pub fn example(snr: f32) -> Self {
        let db = |v: f32| 10f32.powf(v / 20.0);
        let mut tones = vec![];
        for number in 2119..=2773 {
            let x = (number - 2119) as f32 / 654.0;
            let dip = -11.0 * (-((number - 2433) as f32 / 40.0).powi(2)).exp();
            let kind = match number {
                2419..=2447 => continue,
                2204..=2262 | 2672..=2768 => Kind::Bpsk,
                _ => Kind::Qpsk,
            };
            let level = db(snr - 7.0 + 7.0 * x + dip - if kind == Kind::Bpsk { 3.0 } else { 0.0 });
            tones.push(Sent { number, kind, level });
        }
        tones.extend((1100..1200).map(|number| Sent { number, kind: Kind::Qpsk, level: db(-6.0) }));
        let stations = [(1.026e6, 34.0), (6.07e6, 25.0), (9.65e6, 18.0), (10e6, 20.0), (11.83e6, 22.0), (15.72e6, 30.0)];
        let stations = stations.iter().map(|(hz, l)| Station { hz: *hz, level: db(*l), sound: 400.0 }).collect();
        Self { tones, stations, noise: 1.0, ppm: -22.0, second: None }
    }
}

struct Out {
    bin: usize,
    kind: Kind,
    level: f32,
    turn: C32,
    sync: C32,
}

/// The symbols of one line, as samples of the receiver.
struct Line {
    tones: Vec<Out>,
    part: f64,
    grid: f64,
    zero: i64,
    /// Samples at the rate of the line, and the place of the next output sample.
    buf: Vec<C32>,
    at: f64,
    mixer: f64,
    symbol: usize,
}

impl Line {
    fn new(s: &Scene, rate: f64, centre: f64, level: f32, ppm: f64) -> Self {
        let part = 1.0 + ppm * 1e-6;
        let zero = (centre / (TONE * part)).round() as i64;
        let grid = zero as f64 * TONE * part - centre;
        let most = (0.47 * rate / TONE) as i64;
        let mut r = Rng::new(77);
        let tones = s
            .tones
            .iter()
            .filter(|t| (t.number - zero).abs() < most)
            .map(|t| Out {
                bin: (t.number - zero).rem_euclid(N as i64) as usize,
                kind: t.kind,
                level: t.level * level,
                // The channel turns each tone. The sync symbol has a fixed state.
                turn: cis(TAU * r.unit()),
                sync: points(Kind::Qpsk)[r.below(4)],
            })
            .collect();
        Self { tones, part, grid, zero, buf: vec![C32::ZERO; interp::SIDE], at: interp::SIDE as f64, mixer: 0.0, symbol: 0 }
    }

    fn add(&mut self, out: &mut [C32], rate: f64, r: &mut Rng) {
        let step = N as f64 * TONE * self.part / rate;
        let need = (self.at + out.len() as f64 * step) as usize + interp::SIDE + 2;
        while self.buf.len() < need {
            let mut s = vec![C32::ZERO; N];
            // The phase of each tone starts again with each symbol.
            let start = cis(-TAU * (self.zero as f64 * SYMBOL as f64 / N as f64 * self.symbol as f64).fract());
            for t in &self.tones {
                let of = points(t.kind);
                let v = if self.symbol % FRAME == 100 { t.sync } else { of[r.below(of.len())] };
                s[t.bin] = v * t.turn * start * t.level;
            }
            spec::ifft_raw(&mut s);
            self.buf.extend_from_slice(&s[2 * N - SYMBOL..]);
            self.buf.extend_from_slice(&s);
            self.symbol += 1;
        }
        for o in out {
            *o += interp::at(&self.buf, self.at) * cis(TAU * self.mixer);
            self.at += step;
            self.mixer = (self.mixer + self.grid / rate).fract();
        }
        let cut = self.at as usize - interp::SIDE;
        self.buf.drain(..cut);
        self.at -= cut as f64;
    }
}

/// A receiver that gives a generated scene.
pub struct Simulated {
    scene: Scene,
    rate: f64,
    centre: f64,
    lines: Vec<Line>,
    r: Rng,
    n: f64,
    /// Wait as a real receiver does.
    slow: Option<(Instant, f64)>,
    scale: f32,
}

impl Simulated {
    pub fn new(scene: Scene, rate: f64, centre: f64, slow: bool) -> Self {
        let mut s =
            Self { scene, rate, centre, lines: vec![], r: Rng::new(3), n: 0.0, slow: slow.then(|| (Instant::now(), 0.0)), scale: 0.002 };
        s.start();
        s
    }

    fn start(&mut self) {
        self.lines = vec![Line::new(&self.scene, self.rate, self.centre, 1.0, self.scene.ppm)];
        if let Some((level, ppm)) = self.scene.second {
            self.lines.push(Line::new(&self.scene, self.rate, self.centre, level, ppm));
        }
    }

    pub fn samples(&mut self, count: usize) -> Vec<C32> {
        let noise = self.scene.noise * (self.rate / TONE).sqrt() as f32;
        let mut x: Vec<C32> = (0..count).map(|_| self.r.gauss() * noise).collect();
        for l in &mut self.lines {
            l.add(&mut x, self.rate, &mut self.r);
        }
        for s in self.scene.stations.iter().filter(|s| (s.hz - self.centre).abs() < 0.49 * self.rate) {
            let hz = s.hz - self.centre;
            for (i, v) in x.iter_mut().enumerate() {
                let t = (self.n + i as f64) / self.rate;
                let sound = 1.0 + 0.5 * (TAU * (s.sound * t).fract()).sin() as f32;
                *v += cis(TAU * (hz * t).fract()) * s.level * sound;
            }
        }
        self.n += count as f64;
        x.iter_mut().for_each(|v| *v *= self.scale);
        x
    }
}

impl Radio for Simulated {
    fn name(&self) -> String {
        "Simulated line".into()
    }
    fn rate(&self) -> f64 {
        self.rate
    }
    fn range(&self) -> (f64, f64) {
        (1e3, 30e6)
    }
    fn centre(&self) -> f64 {
        self.centre
    }
    fn tune(&mut self, hz: f64) -> Result<()> {
        self.centre = hz.round();
        self.start();
        Ok(())
    }
    fn read(&mut self, out: &mut Vec<C32>) -> Result<()> {
        let count = 32768;
        out.extend(self.samples(count));
        if let Some((start, done)) = &mut self.slow {
            *done += count as f64 / self.rate;
            let wait = *done - start.elapsed().as_secs_f64();
            if wait > 0.0 {
                std::thread::sleep(Duration::from_secs_f64(wait));
            } else {
                (*start, *done) = (Instant::now(), 0.0);
            }
        }
        Ok(())
    }
    fn controls(&self) -> Vec<Control> {
        vec![]
    }
    fn set(&mut self, _: &str, _: f64) -> Result<()> {
        Ok(())
    }
}

/// The ideal time of a symbol, for the tests.
pub const SECONDS: f64 = 1.0 / BAUD;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::Reader;

    fn scene(tones: impl Iterator<Item = (i64, Kind)>, snr: f32) -> Scene {
        let level = 10f32.powf(snr / 20.0);
        Scene { tones: tones.map(|(number, kind)| Sent { number, kind, level }).collect(), noise: 1.0, ppm: -22.0, ..Default::default() }
    }

    fn check(r: &Reader, s: &Scene) -> (usize, usize) {
        let (mut good, mut wrong) = (0, 0);
        for n in r.numbers() {
            let sent = s.tones.iter().find(|t| t.number == n).map_or(Kind::Off, |t| t.kind);
            let (kind, _) = r.tone(n).unwrap();
            if kind == sent {
                good += 1;
            } else if kind.named() {
                wrong += 1;
            }
        }
        (good, wrong)
    }

    #[test]
    fn the_reader_finds_all_tones_live_and_as_a_block() {
        let kind = |n: i64| match n % 100 {
            0..=9 => Kind::Bpsk,
            20..=24 => continue_off(),
            _ => Kind::Qpsk,
        };
        fn continue_off() -> Kind {
            Kind::Off
        }
        let s = scene((2400..2830).map(|n| (n, kind(n))).filter(|t| t.1 != Kind::Off), 14.0);
        let mut g = Simulated::new(s.clone(), 2.048e6, 11.3e6, false);
        let mut r = Reader::new(2.048e6, 11.3e6);
        for _ in 0..200 {
            r.push(&g.samples(32768));
        }
        assert!(r.locked() && r.sync.locked, "{:?}", r.sync);
        let (good, wrong) = check(&r, &s);
        assert!(good >= 405 && wrong == 0, "{good} correct, {wrong} wrong of {}", r.numbers().count());
        assert!((r.ppm().unwrap() + 22.0).abs() < 1.5, "{:?}", r.ppm());
        let snr = r.tone(2550).unwrap().1.unwrap();
        assert!((snr - 14.0).abs() < 1.5, "{snr} dB");
        assert_eq!((r.clocks.len(), r.sync.changes), (1, 0));

        let x = Simulated::new(s.clone(), 2.048e6, 11.3e6, false).samples(2_048_000);
        let r = Reader::block(2.048e6, 11.3e6, &x);
        assert!(r.sync.locked, "{:?}", r.sync);
        let (good, wrong) = check(&r, &s);
        assert!(good >= 405 && wrong == 0, "block: {good} correct, {wrong} wrong");
    }

    #[test]
    fn eight_and_sixteen_points() {
        let s = scene((2400..2830).map(|n| (n, if n < 2600 { Kind::Eight } else { Kind::Qam16 })).filter(|t| t.0 % 3 > 0), 20.0);
        let mut s = s;
        s.tones.extend((2400..2830).filter(|n| n % 3 == 0).map(|number| Sent { number, kind: Kind::Qpsk, level: 10.0 }));
        let x = Simulated::new(s.clone(), 2.048e6, 11.3e6, false).samples(4_096_000);
        let r = Reader::block(2.048e6, 11.3e6, &x);
        let (good, wrong) = check(&r, &s);
        assert!(good >= 400 && wrong == 0, "{good} correct, {wrong} wrong");
    }

    #[test]
    fn noise_and_stations_are_not_a_line() {
        let mut s = Scene::example(14.0);
        s.tones.clear();
        for centre in [1.35e6, 6.0e6, 9.9e6, 11.3e6] {
            let mut g = Simulated::new(s.clone(), 2.048e6, centre, false);
            let mut r = Reader::new(2.048e6, centre);
            for _ in 0..200 {
                r.push(&g.samples(32768));
            }
            assert!(!r.locked(), "{centre}: {:?}", r.clocks);
        }
    }

    #[test]
    fn a_second_line_gives_a_second_clock() {
        let mut s = scene((2400..2830).map(|n| (n, Kind::Qpsk)), 14.0);
        s.second = Some((0.6, 150.0));
        let mut g = Simulated::new(s, 2.048e6, 11.3e6, false);
        let mut r = Reader::new(2.048e6, 11.3e6);
        for _ in 0..560 {
            r.push(&g.samples(32768));
        }
        assert_eq!(r.clocks.len(), 2, "{:?}", r.clocks);
    }
}
