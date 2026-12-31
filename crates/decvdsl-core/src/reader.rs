// made by CasualArclamp
//! The reader of the live band. It follows the symbol clock and gives the symbols of all tones.
//!
//! 1. Each symbol repeats its end in a guard time. The product of the signal and its copy one
//!    tone period later thus has a line at the symbol rate. The line gives the symbol clock.
//! 2. The two carriers of the receiver and of the line come from one clock each. All tones thus
//!    move by the same part, and this part comes from the symbol rate.
//! 3. An FFT of 512 values, one tone period long, gives all tones of a symbol. The values come
//!    from an interpolator, because a tone period is not a full number of samples.
//! 4. The mean fourth power of each tone removes its slow turn.
//! 5. The sync symbol proves the signal: it is equal, or opposite, in each superframe.

use crate::modulation::{self, Kind};
use crate::{BAUD, FRAME, TONE, interp};
use decsig_dsp::{C32, cis, median, spec};
use std::collections::VecDeque;
use std::f64::consts::TAU;

/// The FFT of one symbol.
const N: usize = 512;
/// Symbols that the reader keeps for each tone.
pub const KEEP: usize = 8192;
/// Symbols of one phase estimate, each side.
const SIDE: usize = 40;
/// Raw symbols for the phase estimate.
const RAW: usize = 256;
/// One value of the guard-time line: 40 symbols, thus 10 ms.
const STEP: f64 = 0.01;
/// The line of the last 8 s.
const LINE: usize = 800;
/// The guard-time line must be this many times over the noise.
const LEAST: f32 = 9.0;
/// Symbols for one modulation decision.
const DECIDE: usize = 1500;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clock {
    /// Symbols each second. The error of the receiver is included.
    pub baud: f64,
    /// Times over the noise.
    pub strength: f32,
}

/// One sample for each 10 ms.
#[derive(Clone, Copy)]
struct Guard {
    /// The sample number at the middle.
    at: f64,
    /// The first and the second line.
    one: C32,
    two: C32,
}

struct Tracker {
    raw: Vec<C32>,
    four: C32,
    last: f32,
    power: f32,
    out: Vec<C32>,
    kind: Kind,
    snr: Option<f32>,
    turn: C32,
}

/// What the reader knows about the sync symbol.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sync {
    /// The place in the superframe: symbol number modulo 257.
    pub place: usize,
    /// Standard deviations over the other places.
    pub sigma: f32,
    pub locked: bool,
    /// How often the pattern of the flag tones changed. The modem does this when the line gets
    /// new settings (clause 10.5.3).
    pub changes: u32,
    /// The probe tones have a pilot sequence, thus the line uses vectoring (ITU-T G.993.5).
    pub vectoring: bool,
}

/// The clock of the symbols, once it is found.
struct Lock {
    /// The start of the next FFT window: the middle of the guard time. Samples in `buf`.
    t: f64,
    /// Samples of a symbol.
    period: f64,
    /// The tone grid: the place of the tone `first` in the band, Hz.
    grid: f64,
    /// The number of this tone.
    zero: i64,
    /// Turns of the middle tone at `t`. The modem starts the phase of each tone again with each
    /// symbol, thus the receiver frequency makes this turn.
    mixer: f64,
    /// Turns of one tone distance, from the corrections of the window place.
    slip: f64,
}

pub struct Reader {
    pub rate: f64,
    pub centre: f64,
    buf: Vec<C32>,
    /// The sample number of `buf[0]`.
    origin: f64,
    /// The next sample for the guard-time product.
    next: usize,
    part: (usize, C32, C32),
    osc: C32,
    line: VecDeque<Guard>,
    since: usize,
    lock: Option<Lock>,
    /// Tones on each side of the middle one.
    pub half: usize,
    tones: Vec<Tracker>,
    /// Symbols since the lock.
    raw: usize,
    /// Symbols after the phase tracker.
    pub count: usize,
    same: Vec<(f32, f32)>,
    pub sync: Sync,
    pub clocks: Vec<Clock>,
    decide: usize,
    /// The next tone for a modulation decision.
    turn: usize,
    weak: u32,
    /// All samples are here: one clock for all of them.
    block: bool,
}

impl Reader {
    pub fn new(rate: f64, centre: f64) -> Self {
        Self {
            rate,
            centre,
            buf: vec![],
            origin: 0.0,
            next: 0,
            part: (0, C32::ZERO, C32::ZERO),
            osc: C32::new(1.0, 0.0),
            line: VecDeque::new(),
            since: 0,
            lock: None,
            half: ((0.43 * rate / TONE) as usize).min(N / 2 - 2),
            tones: vec![],
            raw: 0,
            count: 0,
            same: vec![(0.0, 0.0); FRAME],
            sync: Sync::default(),
            clocks: vec![],
            decide: 0,
            turn: 0,
            weak: 0,
            block: false,
        }
    }

    /// Read a short recording at one time. The clock comes from all of it, thus 1 s is sufficient.
    pub fn block(rate: f64, centre: f64, x: &[C32]) -> Self {
        let mut r = Self::new(rate, centre);
        r.block = true;
        r.buf = x.to_vec();
        r.guard();
        r.follow();
        if let Some(l) = &mut r.lock {
            // Go back to the first symbol.
            let back = ((l.t - interp::SIDE as f64) / l.period).floor();
            l.t -= back * l.period;
            r.demodulate();
            r.decide();
            for m in r.count.saturating_sub(KEEP)..r.count {
                r.sync(m);
            }
        }
        r.buf = vec![];
        r
    }

    pub fn locked(&self) -> bool {
        self.lock.is_some()
    }

    /// The symbols are a VDSL2 signal: the sync symbol is there.
    pub fn proved(&self) -> bool {
        self.locked() && self.sync.locked
    }

    /// Parts in a million between the received symbol rate and 4000 Bd.
    pub fn ppm(&self) -> Option<f64> {
        self.lock.as_ref().map(|l| (self.rate / l.period / BAUD - 1.0) * 1e6)
    }

    /// The place of the tone grid, Hz.
    pub fn grid(&self) -> Option<f64> {
        self.lock.as_ref().map(|l| l.grid)
    }

    /// The numbers of the tones, the lowest one first.
    pub fn numbers(&self) -> std::ops::RangeInclusive<i64> {
        let zero = self.lock.as_ref().map_or((self.centre / TONE).round() as i64, |l| l.zero);
        zero - self.half as i64..=zero + self.half as i64
    }

    /// The modulation and the symbol SNR of a tone.
    pub fn tone(&self, number: i64) -> Option<(Kind, Option<f32>)> {
        let i = usize::try_from(number - *self.numbers().start()).ok()?;
        self.tones.get(i).map(|t| (t.kind, t.snr))
    }

    /// The last `n` symbols of a tone, the oldest one first, with the points at their right place.
    pub fn symbols(&self, number: i64, n: usize) -> Vec<C32> {
        let Some(t) = usize::try_from(number - *self.numbers().start()).ok().and_then(|i| self.tones.get(i)) else { return vec![] };
        let n = n.min(self.count).min(KEEP);
        (self.count - n..self.count).map(|m| t.out[m % KEEP] * t.turn).collect()
    }

    /// All decisions have data of at least one modulation window.
    pub fn settled(&self) -> bool {
        self.count >= DECIDE + self.tones.len()
    }

    fn lose(&mut self) {
        self.lock = None;
        self.tones.clear();
        (self.raw, self.count, self.weak) = (0, 0, 0);
        self.same = vec![(0.0, 0.0); FRAME];
        self.sync = Sync::default();
        self.decide = 0;
    }

    pub fn push(&mut self, x: &[C32]) {
        self.buf.extend_from_slice(x);
        self.guard();
        if self.lock.is_some() {
            self.demodulate();
            self.decide();
        }
        // Keep what the interpolator and the next product need.
        let need = self.lock.as_ref().map_or(self.next, |l| self.next.min(l.t as usize));
        let cut = need.saturating_sub(4 * interp::SIDE + (self.rate / BAUD) as usize);
        if cut > 1 << 16 {
            self.buf.drain(..cut);
            self.origin += cut as f64;
            self.next -= cut;
            if let Some(l) = &mut self.lock {
                l.t -= cut as f64;
            }
        }
    }

    /// The product of the signal and its copy one tone period later, and its two lines at the
    /// symbol rate.
    fn guard(&mut self) {
        let late = self.rate / TONE;
        let (l, f) = (late as usize, late.fract() as f32);
        let size = (STEP * self.rate).round() as usize;
        let step = cis(-TAU * BAUD / self.rate);
        while self.next + l + 1 < self.buf.len() {
            let end = (self.next + size - self.part.0).min(self.buf.len() - l - 1);
            for n in self.next..end {
                let w = (self.buf[n + l] * (1.0 - f) + self.buf[n + l + 1] * f) * self.buf[n].conj();
                let a = w * self.osc;
                self.part.1 += a;
                self.part.2 += a * self.osc;
                self.osc *= step;
            }
            self.part.0 += end - self.next;
            self.next = end;
            // The oscillator starts again from the exact time, thus its errors do not add.
            self.osc = cis(-TAU * ((self.origin + self.next as f64) * BAUD / self.rate).fract());
            if self.part.0 == size {
                let at = self.origin + self.next as f64 - size as f64 / 2.0;
                self.line.push_back(Guard { at, one: self.part.1, two: self.part.2 });
                if self.line.len() > LINE {
                    self.line.pop_front();
                }
                self.part = (0, C32::ZERO, C32::ZERO);
                self.since += 1;
                if !self.block && self.since >= 25 && self.line.len() >= 60 {
                    self.since = 0;
                    self.follow();
                }
            }
        }
    }

    /// The lines at the symbol rate, the strongest one first: distance from 4000 Bd and strength.
    fn peaks(&self) -> Vec<(f64, f32)> {
        let len = 4096;
        let n = self.line.len();
        let mut s: Vec<C32> =
            self.line.iter().enumerate().map(|(i, g)| g.one * (0.54 - 0.46 * (TAU * (i as f64 + 0.5) / n as f64).cos()) as f32).collect();
        s.resize(len, C32::ZERO);
        spec::fft(&mut s);
        let bin = 1.0 / STEP / len as f64;
        let at = |k: i64| s[k.rem_euclid(len as i64) as usize].norm();
        let mut noise: Vec<f32> =
            (0..len as i64 / 2).filter(|k| (4.0..45.0).contains(&(*k as f64 * bin))).flat_map(|k| [at(k), at(-k)]).collect();
        let noise = median(&mut noise).max(1e-20);
        let most = (0.8 / bin) as i64;
        let mut v: Vec<(f64, f32)> = (-most..=most)
            .filter(|k| at(*k) >= at(k - 1) && at(*k) > at(k + 1))
            .map(|k| {
                let (a, b, c) = (at(k - 1), at(k), at(k + 1));
                let d = f64::from((c - a) / (2.0 * b - a - c).max(1e-20) / 2.0).clamp(-0.5, 0.5);
                ((k as f64 + d) * bin, b / noise)
            })
            .collect();
        v.sort_by(|a, b| b.1.total_cmp(&a.1));
        v
    }

    /// Find or correct the symbol clock.
    fn follow(&mut self) {
        let peaks = self.peaks();
        let Some(&(off, strength)) = peaks.first().filter(|_| self.line.len() >= 60) else { return };
        // A second line needs the full 8 s, and it must be clear of the side lobes of the first.
        let full = self.line.len() == LINE;
        self.clocks = peaks
            .iter()
            .enumerate()
            .filter(|(i, p)| p.1 > LEAST && (*i == 0 || full && p.1 > strength * 0.05 && (p.0 - off).abs() > 0.3))
            .map(|(_, p)| Clock { baud: BAUD + p.0, strength: p.1 })
            .take(3)
            .collect();
        if strength < LEAST {
            self.weak += 1;
            // The line must be away for 3 s.
            if self.weak > 12 && self.lock.is_some() {
                self.lose();
            }
            return;
        }
        self.weak = 0;
        let baud = BAUD + off;
        // The two lines of the last second, at the exact symbol rate.
        let last: Vec<Guard> = self.line.iter().rev().take(if self.block { LINE } else { 100 }).copied().collect();
        let at = last[0].at;
        let turn = |g: &Guard| cis(-TAU * off * (g.at - at) / self.rate);
        let one: C32 = last.iter().map(|g| g.one * turn(g)).sum();
        let two: C32 = last.iter().map(|g| g.two * turn(g) * turn(g)).sum();
        let period = self.rate / baud;
        let part = baud / BAUD;
        // The middle of a guard time: `u` symbols after the zero of the oscillator, at `at`.
        let start = |u: f64| at + (u - (at * BAUD / self.rate).fract()).rem_euclid(1.0) * period - self.origin;
        match &mut self.lock {
            None => {
                // The two lines have the same start angle, which gives the place of the grid. The
                // difference is the time only.
                let u = -f64::from((two * one.conj()).arg()) / TAU;
                let angle = f64::from((one * cis(TAU * u)).arg()) / TAU;
                let zero = (self.centre / (TONE * part)).round();
                let expect = zero * TONE * part - self.centre;
                let grid = angle * TONE;
                let grid = grid + ((expect - grid) / TONE).round() * TONE;
                self.lock = Some(Lock { t: start(u), period, grid, zero: zero as i64, mixer: 0.0, slip: 0.0 });
                let new = || Tracker {
                    raw: vec![C32::ZERO; RAW],
                    four: C32::ZERO,
                    last: 0.0,
                    power: 0.0,
                    out: vec![C32::ZERO; KEEP],
                    kind: Kind::Unclear,
                    snr: None,
                    turn: C32::new(1.0, 0.0),
                };
                self.tones = (0..2 * self.half + 1).map(|_| new()).collect();
            }
            Some(l) => {
                let u = -(f64::from(one.arg()) / TAU - l.grid / TONE);
                let d = start(u) - l.t;
                let d = d - (d / period).round() * period;
                // A small step stays in the guard time. The mixer and the tones follow the time.
                let d = d * 0.2;
                l.t += d;
                l.mixer += l.grid * d / self.rate;
                l.slip += TONE * part * d / self.rate;
                l.period += (period - l.period) * 0.3;
            }
        }
    }

    fn demodulate(&mut self) {
        let half = self.half as i64;
        let mut fft = vec![C32::ZERO; N];
        // The turn of the fourth powers over one symbol and over eight.
        let (mut near, mut turn) = (C32::ZERO, C32::ZERO);
        while let Some(l) = &mut self.lock {
            let tone = TONE * (self.rate / l.period / BAUD);
            let step = self.rate / tone / N as f64;
            if l.t < interp::SIDE as f64 {
                l.t += l.period;
                l.mixer = (l.mixer + l.grid * l.period / self.rate - l.zero as f64 * TONE / BAUD).fract();
                continue;
            }
            if l.t + step * N as f64 + (interp::SIDE + 2) as f64 >= self.buf.len() as f64 {
                break;
            }
            let mut o = cis(-TAU * l.mixer.fract());
            let spin = cis(-TAU * l.grid * step / self.rate);
            for (i, v) in fft.iter_mut().enumerate() {
                *v = interp::at(&self.buf, l.t + i as f64 * step) * o;
                o *= spin;
            }
            spec::fft(&mut fft);
            let m = self.raw;
            // The delayed place: the phase estimate has symbols on its two sides.
            let ready = m >= SIDE;
            let spin = cis(-TAU * l.slip);
            let mut o = cis(TAU * l.slip * half as f64);
            for (t, k) in self.tones.iter_mut().zip(-half..) {
                let v = fft[k.rem_euclid(N as i64) as usize] * o;
                o *= spin;
                t.raw[m % RAW] = v;
                let p = v.norm_sqr();
                t.power += (p - t.power) * (1.0 / (m + 1) as f32).max(1.0 / 2000.0);
                let four = |v: C32| (v / v.norm().max(1e-20)).powu(4);
                let new = four(v);
                t.four += new;
                if m > 2 * SIDE {
                    t.four -= four(t.raw[(m - 2 * SIDE - 1) % RAW]);
                }
                if m >= 8 {
                    near += new * four(t.raw[(m - 1) % RAW]).conj();
                    turn += new * four(t.raw[(m - 8) % RAW]).conj();
                }
                if ready {
                    let d = (t.four * cis(-f64::from(t.last))).arg();
                    t.last = (t.last + d) % (8.0 * std::f32::consts::PI);
                    let r = cis(f64::from(std::f32::consts::PI - t.last) / 4.0) / t.power.sqrt().max(1e-20);
                    t.out[(m - SIDE) % KEEP] = t.raw[(m - SIDE) % RAW] * r;
                }
            }
            l.t += l.period;
            l.mixer = (l.mixer + l.grid * l.period / self.rate - l.zero as f64 * TONE / BAUD).fract();
            self.raw += 1;
            if ready {
                self.count += 1;
                if !self.block {
                    self.sync(self.count - 1);
                }
            }
            if self.raw.is_multiple_of(64) {
                // All tones turn at the same speed when the grid is wrong.
                let l = self.lock.as_mut().unwrap();
                // Eight symbols give an exact value that repeats each 125 Hz. One symbol shows which
                // of them is right.
                let hz = |v: C32, symbols: f64| f64::from(v.arg()) / TAU / 4.0 / symbols * self.rate / l.period;
                let (rough, fine) = (hz(near, 1.0), hz(turn, 8.0));
                let hz = fine + ((rough - fine) / 125.0).round() * 125.0;
                l.grid += hz * if self.raw < 1000 { 0.5 } else { 0.1 };
                (near, turn) = (C32::ZERO, C32::ZERO);
            }
        }
    }

    /// Compare the symbol `m` with the one a superframe before.
    fn sync(&mut self, m: usize) {
        if m < FRAME || m + KEEP < self.count + FRAME {
            return;
        }
        let state = |v: C32| C32::new(v.re.signum(), v.im.signum());
        let (mut sum, mut n) = (C32::ZERO, 0);
        // With vectoring, the tones 10 n + 1 and 10 n + 7 are flag tones, and the others are probe
        // tones with a pilot sequence (G.993.5). A real line of 2026-12-31 agrees with this.
        let (mut flag, mut flags) = (0.0, 0);
        let first = *self.numbers().start();
        for (t, number) in self.tones.iter().zip(first..).filter(|(t, _)| matches!(t.kind, Kind::Bpsk | Kind::Qpsk)) {
            let v = state(t.out[m % KEEP]) * state(t.out[(m - FRAME) % KEEP]).conj() / 2.0;
            sum += v;
            n += 1;
            if matches!(number.rem_euclid(10), 1 | 7) {
                flag += v.re;
                flags += 1;
            }
        }
        if n < 6 {
            return;
        }
        let v = sum / n as f32;
        let place = m % FRAME;
        let s = &mut self.same[place];
        s.1 += 1.0;
        s.0 += (v.norm() - s.0) * (1.0 / s.1).max(0.125);
        if place == self.sync.place && self.sync.locked && flags >= 6 {
            let flag = flag / flags as f32;
            let probe = (sum.re - flag * flags as f32) / (n - flags).max(1) as f32;
            self.sync.vectoring |= flag > 0.5 && probe < -0.5;
            self.sync.changes += u32::from(flag < -0.5);
        }
        if place == FRAME - 1 && self.same[place].1 >= 2.0 {
            let top = (0..FRAME).max_by(|a, b| self.same[*a].0.total_cmp(&self.same[*b].0)).unwrap();
            let rest = (FRAME - 1) as f32;
            let others = || self.same.iter().enumerate().filter(|(i, _)| *i != top).map(|(_, s)| s.0);
            let mean = others().sum::<f32>() / rest;
            let spread = (others().map(|v| (v - mean).powi(2)).sum::<f32>() / rest).sqrt().max(1e-6);
            self.sync.sigma = (self.same[top].0 - mean) / spread;
            // 256 random values stay below 5 in almost all cases.
            self.sync.locked = self.sync.sigma > 7.0;
            if self.sync.place != top {
                (self.sync.place, self.sync.changes, self.sync.vectoring) = (top, 0, false);
            }
        }
    }

    /// The modulation of some tones, thus all of them have a new decision each half second.
    fn decide(&mut self) {
        if self.count < DECIDE || self.tones.is_empty() {
            return;
        }
        let first = self.decide == 0;
        let n = if first { self.tones.len() } else { ((self.count - self.decide) * self.tones.len()).div_ceil(2000).min(self.tones.len()) };
        self.decide = self.count;
        for _ in 0..n {
            let t = &mut self.tones[self.turn];
            let z: Vec<C32> = (self.count - DECIDE..self.count).map(|m| t.out[m % KEEP]).collect();
            let m = modulation::find(&z);
            (t.kind, t.turn) = (m.kind, m.turn);
            t.snr = match (m.snr, t.snr) {
                (Some(a), Some(b)) => Some(b + (a - b) * 0.3),
                (a, _) => a,
            };
            self.turn = (self.turn + 1) % self.tones.len();
        }
    }
}
