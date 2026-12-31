// made by CasualArclamp
//! The engine: one thread owns the receiver. It scans, follows the live band, and records.

use crate::map::{Band, Map, Tone};
use crate::reader::{Clock, Reader, Sync};
use crate::source::{Recording, Writer};
use crate::spectrum::{BINS, Rows, level};
use crate::{C32, FRAME, Kind, TONE, scan};
use decsig_radio::{Model, Options, Radio, Result};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Instant;

/// Rows of the waterfall each second.
pub const ROWS: f64 = 30.0;
/// Symbols of a constellation: 1 s.
pub const SYMBOLS: usize = 4000;
/// Seconds between two points of the level graph.
pub const EACH: f64 = 10.0;
/// Rows of the superframe picture.
pub const FRAMES: usize = 30;

#[derive(Clone, Debug)]
pub enum Source {
    /// The RTL-SDR.
    Radio,
    /// One file, or the steps of a scan as files.
    Files(Vec<PathBuf>),
    /// A generated line, at the speed of a real receiver or as fast as possible.
    Simulated { slow: bool },
}

#[derive(Clone, Debug)]
pub enum Command {
    Scan {
        fast: bool,
    },
    /// The centre of the live band, Hz.
    Tune(f64),
    /// The number of a gain step. The next scan selects its own gains.
    Gain(usize),
    Ppm(f64),
    Select(i64),
    /// The symbols of all tones with the modulation of the selected one.
    Together(bool),
    /// The file, and its largest size.
    Record(PathBuf, u64),
    StopRecord,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    /// Seconds since the start.
    pub seconds: f64,
    pub clock: String,
    pub from: i64,
    pub to: i64,
    pub count: usize,
    pub before: Kind,
    pub after: Kind,
}

impl Event {
    pub fn text(&self) -> String {
        let tones = if self.from == self.to { self.from.to_string() } else { format!("{}-{}", self.from, self.to) };
        format!("{tones}  {} -> {}", self.before.word(), self.after.word())
    }
}

/// A point of the level graph.
#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub seconds: f64,
    pub level: f32,
    pub snr: f32,
    /// The receiver moved before this point: no line from the last one.
    pub gap: bool,
}

/// The symbols of one tone.
#[derive(Clone, Debug, Default)]
pub struct Symbols {
    pub number: i64,
    pub kind: Kind,
    pub snr: Option<f32>,
    pub points: Vec<C32>,
}

#[derive(Clone, Debug, Default)]
pub struct View {
    pub name: String,
    pub error: Option<String>,
    pub ended: bool,
    /// (step, steps) of the scan.
    pub scan: Option<(usize, usize)>,
    /// Seconds of the last full scan.
    pub scan_time: Option<f64>,
    pub map: Map,
    /// Counts the changes of the map.
    pub version: u64,
    pub rate: f64,
    pub centre: f64,
    pub gains: Vec<f32>,
    pub gain: usize,
    /// The receiver has too much signal.
    pub overload: bool,
    pub live: bool,
    pub locked: bool,
    pub proved: bool,
    pub ppm: Option<f64>,
    pub clocks: Vec<Clock>,
    pub sync: Sync,
    /// Tones of the live band.
    pub numbers: Option<Band>,
    pub selected: Symbols,
    pub small: Vec<Symbols>,
    /// All symbols of one modulation, when it is on.
    pub together: Option<Vec<C32>>,
    /// The states of the selected tone, one superframe in each row. The number is 0 to 3.
    pub frames: Vec<[u8; FRAME]>,
    /// New rows for the waterfall. The window takes them.
    pub rows: Vec<Vec<f32>>,
    pub points: Vec<Point>,
    pub events: Vec<Event>,
    /// Bytes of the present recording.
    pub record: Option<(PathBuf, u64)>,
    pub note: Option<String>,
    pub lost: u64,
    pub seconds: f64,
    /// The part of one CPU core that the reader uses.
    pub load: f32,
}

pub struct Engine {
    view: Arc<Mutex<View>>,
    tx: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    /// `clock` gives the time of day for the events, as text.
    pub fn start(source: Source, ppm: f64, clock: fn() -> String) -> Self {
        let view = Arc::new(Mutex::new(View::default()));
        let (tx, rx) = channel();
        let v = view.clone();
        let thread = std::thread::spawn(move || {
            let r = Worker::open(&source, v.clone(), rx, clock).and_then(|mut w| {
                w.ppm(ppm)?;
                w.run()
            });
            let mut v = v.lock().unwrap();
            (v.ended, v.live, v.scan) = (true, false, None);
            v.error = r.err();
        });
        Self { view, tx, thread: Some(thread) }
    }

    pub fn view(&self) -> MutexGuard<'_, View> {
        self.view.lock().unwrap()
    }

    pub fn send(&self, c: Command) {
        let _ = self.tx.send(c);
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        // The worker stops when the channel closes.
        self.tx = channel().0;
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// A modulation that stays for some time.
#[derive(Clone, Copy, Default)]
struct Stable {
    kind: Option<Kind>,
    next: Option<Kind>,
    count: u32,
}

/// Seconds that a new modulation must stay before it is an event.
const STAY: u32 = 4;

#[derive(Default)]
pub struct Changes(std::collections::HashMap<i64, Stable>);

impl Changes {
    /// Call this each second. Gives ranges of tones: from, to, count, before, after.
    pub fn look(&mut self, now: impl Iterator<Item = (i64, Kind)>) -> Vec<(i64, i64, usize, Kind, Kind)> {
        let mut v: Vec<(i64, i64, usize, Kind, Kind)> = vec![];
        for (n, k) in now {
            let s = self.0.entry(n).or_default();
            // "Unclear" is a state of the reception, not of the line.
            if k == Kind::Unclear || s.kind == Some(k) {
                (s.next, s.count) = (None, 0);
                continue;
            }
            s.count = if s.next == Some(k) { s.count + 1 } else { 1 };
            s.next = Some(k);
            if s.count < STAY {
                continue;
            }
            let before = s.kind.replace(k);
            (s.next, s.count) = (None, 0);
            let Some(before) = before else { continue };
            match v.iter_mut().rev().find(|e| (e.3, e.4) == (before, k)) {
                Some(e) if n - e.1 <= 12 => (e.1, e.2) = (n, e.2 + 1),
                _ => v.push((n, n, 1, before, k)),
            }
        }
        v
    }
}

struct Worker {
    radio: Box<dyn Radio>,
    /// More files: the steps of a scan.
    files: Vec<PathBuf>,
    view: Arc<Mutex<View>>,
    rx: Receiver<Command>,
    clock: fn() -> String,
    start: Instant,
    selected: i64,
    together: bool,
    writer: Option<Writer>,
    changes: Changes,
    /// Commands that came during a scan.
    later: VecDeque<Command>,
}

/// Why the live band ends.
enum Next {
    Scan(bool),
    Tune(f64),
    End,
}

/// The level and the correction between the live band and the map.
struct Levels {
    sum: Vec<f32>,
    count: usize,
    offset: Option<f32>,
}

impl Worker {
    fn open(source: &Source, view: Arc<Mutex<View>>, rx: Receiver<Command>, clock: fn() -> String) -> Result<Self> {
        let mut files = vec![];
        let radio: Box<dyn Radio> = match source {
            Source::Radio => decsig_radio::open(&Options { model: Model::RtlSdr, hz: 11.0e6, rate: 2.048e6, ..Default::default() })?,
            Source::Simulated { slow } => {
                Box::new(crate::generate::Simulated::new(crate::generate::Scene::example(18.0), 2.048e6, 11.0e6, *slow))
            }
            Source::Files(f) => {
                files.clone_from(f);
                Box::new(Recording::open(f.first().ok_or("no file")?, None, true)?)
            }
        };
        {
            let mut v = view.lock().unwrap();
            (v.name, v.rate, v.centre, v.gains) = (radio.name(), radio.rate(), radio.centre(), scan::gains(&*radio));
        }
        Ok(Self {
            radio,
            files,
            view,
            rx,
            clock,
            start: Instant::now(),
            selected: 0,
            together: false,
            writer: None,
            changes: Changes::default(),
            later: VecDeque::new(),
        })
    }

    fn ppm(&mut self, ppm: f64) -> Result<()> {
        self.radio.set("ppm", ppm)
    }

    fn run(&mut self) -> Result<()> {
        let mut next = self.scan(false)?;
        loop {
            next = match next {
                Next::End => return Ok(()),
                Next::Scan(fast) => self.scan(fast)?,
                Next::Tune(hz) => self.live(hz)?,
            };
        }
    }

    /// The window closed.
    fn closed(&mut self) -> bool {
        loop {
            match self.rx.try_recv() {
                Ok(c) => self.later.push_back(c),
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => return true,
            }
        }
    }

    fn scan(&mut self, fast: bool) -> Result<Next> {
        let begin = Instant::now();
        let seconds = if fast { 1.0 } else { 3.0 };
        let rate = self.radio.rate();
        let file = !self.files.is_empty();
        let steps = if file { vec![0.0; self.files.len()] } else { scan::steps(rate) };
        let mut join = scan::Join::default();
        let mut jobs: VecDeque<JoinHandle<scan::Step>> = VecDeque::new();
        let mut overload = false;
        {
            let mut v = self.view.lock().unwrap();
            (v.live, v.locked, v.proved, v.overload, v.error, v.note) = (false, false, false, false, None, None);
        }
        self.later.retain(|c| !matches!(c, Command::Scan { .. } | Command::Tune(_)));
        for (i, hz) in steps.iter().enumerate() {
            self.view.lock().unwrap().scan = Some((i + 1, steps.len()));
            let (x, rate, centre, gain) = if file {
                let mut r = Recording::open(&self.files[i], None, false)?;
                (r.all(if fast { 1.0 } else { 5.0 })?, r.rate(), r.centre(), 0.0)
            } else {
                self.radio.tune(*hz)?;
                let first = scan::gains(&*self.radio).iter().position(|g| *g >= 29.7).unwrap_or(0);
                scan::set_gain(&mut *self.radio, first)?;
                // The first samples have the old gain.
                scan::read(&mut *self.radio, 0.05)?;
                let mut x = vec![];
                while (x.len() as f64) < seconds * rate {
                    self.radio.read(&mut x)?;
                    if self.closed() {
                        return Ok(Next::End);
                    }
                }
                (x, rate, self.radio.centre(), scan::gain(&*self.radio).1)
            };
            jobs.push_back(std::thread::spawn(move || scan::analyse(&x, rate, centre, gain)));
            while jobs.len() > 3 || jobs.front().is_some_and(|j| j.is_finished()) {
                self.join(&mut join, &mut jobs, &mut overload);
            }
        }
        while !jobs.is_empty() {
            self.join(&mut join, &mut jobs, &mut overload);
        }
        let mut v = self.view.lock().unwrap();
        (v.scan, v.scan_time, v.overload) = (None, Some(begin.elapsed().as_secs_f64()), overload);
        let best = v.map.best(0.86 * rate / 1e6);
        if best.is_none() {
            v.note = Some("The scan found no VDSL2 signal with readable tones.".into());
        }
        // With no signal, the receiver stays where the upstream band usually is.
        Ok(Next::Tune(best.unwrap_or(11.0) * 1e6))
    }

    fn join(&self, join: &mut scan::Join, jobs: &mut VecDeque<JoinHandle<scan::Step>>, overload: &mut bool) {
        if let Some(Ok(s)) = jobs.pop_front().map(JoinHandle::join) {
            *overload |= s.clipped > 1e-3;
            join.add(s);
            let mut v = self.view.lock().unwrap();
            v.map = join.map.clone();
            v.version += 1;
        }
    }

    fn live(&mut self, hz: f64) -> Result<Next> {
        // Of some files, the one with the wanted frequency.
        if !self.files.is_empty() {
            let of = |p: &PathBuf| crate::source::centre(p).map_or(f64::MAX, |c| (c - hz).abs());
            let p = self.files.iter().min_by(|a, b| of(a).total_cmp(&of(b))).cloned().unwrap();
            self.radio = Box::new(Recording::open(&p, None, true)?);
        } else {
            let (a, b) = self.radio.range();
            self.radio.tune(hz.clamp(a.max(1.1e6), b))?;
            let first = scan::gains(&*self.radio).iter().position(|g| *g >= 29.7).unwrap_or(0);
            scan::set_gain(&mut *self.radio, first)?;
        }
        let (rate, centre) = (self.radio.rate(), self.radio.centre());
        let mut reader = Reader::new(rate, centre);
        let mut rows = Rows::new(rate, ROWS);
        let mut lost = self.radio.lost();
        let mut levels = Levels { sum: vec![0.0; BINS], count: 0, offset: None };
        let numbers = reader.numbers();
        let mut small = self.pick(&numbers);
        if !numbers.contains(&self.selected) {
            self.selected = small.get(4).or(small.first()).copied().unwrap_or((centre / TONE).round() as i64);
        }
        {
            let mut v = self.view.lock().unwrap();
            (v.live, v.centre, v.rate, v.name) = (true, centre, rate, self.radio.name());
            v.gain = scan::gain(&*self.radio).0;
            v.numbers = Some(Band { from: *numbers.start(), to: *numbers.end() });
            (v.rows, v.locked, v.proved, v.frames, v.together) = (vec![], false, false, vec![], None);
        }
        let (mut second, mut ten) = (0.0, (0.0, 0usize, 0f32, 0f32));
        let (mut gap, mut busy, mut clip) = (true, 0.0, 0f32);
        // Seconds without a new picture, after a recording started again.
        let mut hold = 0f64;
        let mut x = vec![];
        loop {
            x.clear();
            self.radio.read(&mut x)?;
            let dt = x.len() as f64 / rate;
            let work = Instant::now();
            if self.radio.lost() != lost {
                // The symbol clock jumps.
                lost = self.radio.lost();
                reader = Reader::new(rate, centre);
                if self.files.is_empty() {
                    gap = true;
                } else {
                    hold = 2.5;
                }
            }
            if let Some(w) = &mut self.writer {
                let go = w.write(&x).map_err(|e| format!("recording: {e}"))?;
                self.view.lock().unwrap().record = Some((w.path.clone(), w.bytes));
                if !go {
                    self.finish("The recording has its largest size.")?;
                }
            }
            clip = clip.max(scan::clipped(&x));
            reader.push(&x);
            let mut new = vec![];
            rows.push(&x, &mut new);
            for r in &new {
                levels.sum.iter_mut().zip(r).for_each(|(a, b)| *a += b);
                levels.count += 1;
            }
            second += dt;
            if second >= 1.0 {
                if let Some((level, snr)) = self.second(&reader, &mut levels, centre, rate) {
                    ten = (ten.0, ten.1 + 1, ten.2 + level, ten.3 + snr);
                }
                if small.is_empty() {
                    small = self.pick(&numbers);
                }
                ten.0 += second;
                let mut v = self.view.lock().unwrap();
                if ten.0 >= EACH - 0.5 {
                    if ten.1 > 0 {
                        let n = ten.1 as f32;
                        let seconds = self.start.elapsed().as_secs_f64();
                        v.points.push(Point { seconds, level: ten.2 / n, snr: ten.3 / n, gap });
                        gap = false;
                    } else {
                        // No signal in this time.
                        gap = true;
                    }
                    ten = (0.0, 0, 0.0, 0.0);
                }
                v.overload = clip > 1e-3;
                v.load = (busy / second) as f32;
                (second, busy, clip) = (0.0, 0.0, 0.0);
            }
            hold -= dt;
            if hold <= 0.0 || reader.proved() && reader.settled() {
                hold = 0.0;
                self.show(&reader, &small, new);
            } else {
                self.view.lock().unwrap().rows.extend(new);
            }
            busy += work.elapsed().as_secs_f64();
            if let Some(n) = self.commands()? {
                return Ok(n);
            }
        }
    }

    /// Eight named tones over the live band.
    fn pick(&self, numbers: &std::ops::RangeInclusive<i64>) -> Vec<i64> {
        let v = self.view.lock().unwrap();
        let all: Vec<i64> = v
            .map
            .within(Band { from: *numbers.start(), to: *numbers.end() })
            .filter(|t| t.kind.named() && !t.disturbed)
            .map(|t| t.number)
            .collect();
        if all.len() < 8 { vec![] } else { (0..8).map(|i| all[(2 * i + 1) * all.len() / 16]).collect() }
    }

    /// The commands of the window. `Some`: the live band ends.
    fn commands(&mut self) -> Result<Option<Next>> {
        if self.closed() {
            if self.writer.is_some() {
                self.finish("")?;
            }
            return Ok(Some(Next::End));
        }
        while let Some(c) = self.later.pop_front() {
            match c {
                Command::Scan { .. } | Command::Tune(_) if self.writer.is_some() => {
                    self.view.lock().unwrap().note = Some("Stop the recording first.".into());
                }
                Command::Scan { fast } => return Ok(Some(Next::Scan(fast))),
                Command::Tune(hz) => return Ok(Some(Next::Tune(hz))),
                Command::Gain(i) => {
                    self.radio.set("gain", i as f64)?;
                    self.view.lock().unwrap().gain = scan::gain(&*self.radio).0;
                }
                Command::Ppm(v) => self.ppm(v)?,
                Command::Select(n) => self.selected = n,
                Command::Together(on) => self.together = on,
                Command::Record(path, limit) => match Writer::new(&path, self.radio.rate(), limit) {
                    Ok(w) => self.writer = Some(w),
                    Err(e) => self.view.lock().unwrap().note = Some(format!("{}: {e}", path.display())),
                },
                Command::StopRecord => self.finish("")?,
            }
        }
        Ok(None)
    }

    fn finish(&mut self, note: &str) -> Result<()> {
        if let Some(w) = self.writer.take() {
            let path = w.path.clone();
            w.finish().map_err(|e| format!("recording: {e}"))?;
            let mut v = self.view.lock().unwrap();
            v.record = None;
            v.note = Some(format!("{note} Saved: {}", path.display()).trim().into());
        }
        Ok(())
    }

    /// Each second: the levels and names go into the map. Gives the mean level and SNR.
    fn second(&mut self, reader: &Reader, levels: &mut Levels, centre: f64, rate: f64) -> Option<(f32, f32)> {
        let n = std::mem::take(&mut levels.count).max(1) as f32;
        let row: Vec<f32> = levels.sum.iter().map(|v| v / n).collect();
        levels.sum.fill(0.0);
        let gain = scan::gain(&*self.radio).1;
        let mut v = self.view.lock().unwrap();
        let now: Vec<(i64, f32)> = reader.numbers().filter_map(|n| Some((n, level(&row, rate, centre, n)? - gain))).collect();
        let offset = *levels.offset.get_or_insert_with(|| {
            let mut d: Vec<f32> = now.iter().filter_map(|(n, l)| v.map.get(*n).map(|t| t.level - l)).collect();
            if d.len() < 8 { 0.0 } else { decsig_dsp::median(&mut d) }
        });
        let proved = reader.proved() && reader.settled();
        for (number, l) in now {
            let old = v.map.get(number).copied();
            let mut t = old.unwrap_or(Tone { number, level: l + offset, kind: Kind::Off, snr: None, disturbed: false });
            t.level += (l + offset - t.level) * 0.5;
            if proved && let Some((kind, snr)) = reader.tone(number) {
                (t.kind, t.snr) = (kind, snr);
            }
            v.map.set(t);
        }
        v.map.mark();
        v.version += 1;
        if !proved {
            return None;
        }
        let kinds: Vec<(i64, Kind)> = reader.numbers().filter_map(|n| Some((n, reader.tone(n)?.0))).collect();
        let seconds = self.start.elapsed().as_secs_f64();
        for (from, to, count, before, after) in self.changes.look(kinds.into_iter()) {
            v.events.push(Event { seconds, clock: (self.clock)(), from, to, count, before, after });
        }
        let live = Band { from: *reader.numbers().start(), to: *reader.numbers().end() };
        let good: Vec<(f32, f32)> =
            v.map.within(live).filter(|t| t.kind.named() && !t.disturbed).filter_map(|t| Some((t.level, t.snr?))).collect();
        let n = good.len().max(1) as f32;
        (good.len() >= 10).then(|| (good.iter().map(|g| g.0).sum::<f32>() / n, good.iter().map(|g| g.1).sum::<f32>() / n))
    }

    fn show(&self, reader: &Reader, small: &[i64], rows: Vec<Vec<f32>>) {
        let symbols = |number: i64| {
            let (kind, snr) = reader.tone(number).unwrap_or_default();
            Symbols { number, kind, snr, points: reader.symbols(number, SYMBOLS) }
        };
        let selected = symbols(self.selected);
        let small = small.iter().map(|n| symbols(*n)).collect();
        let together = self.together.then(|| {
            let same: Vec<i64> = reader.numbers().filter(|n| reader.tone(*n).is_some_and(|t| t.0 == selected.kind)).collect();
            let each = (4 * SYMBOLS / same.len().max(1)).clamp(16, SYMBOLS);
            if selected.kind.named() { same.iter().flat_map(|n| reader.symbols(*n, each)).collect() } else { vec![] }
        });
        // Full superframes only. Each one starts at a multiple of 257.
        let whole = reader.count / FRAME * FRAME;
        let z = reader.symbols(self.selected, (FRAMES * FRAME + reader.count - whole).min(reader.count));
        let z = &z[..z.len().saturating_sub(reader.count - whole)];
        let state = |v: &C32| u8::from(v.re > 0.0) * 2 + u8::from(v.im > 0.0);
        let frames = z.chunks_exact(FRAME).map(|c| std::array::from_fn(|i| state(&c[i]))).collect();
        let mut v = self.view.lock().unwrap();
        (v.selected, v.small, v.together, v.frames) = (selected, small, together, frames);
        (v.locked, v.proved, v.ppm, v.sync) = (reader.locked(), reader.proved(), reader.ppm(), reader.sync);
        v.clocks.clone_from(&reader.clocks);
        v.lost = self.radio.lost();
        v.seconds = self.start.elapsed().as_secs_f64();
        v.rows.extend(rows);
        // A window that is not visible does not take them.
        let extra = v.rows.len().saturating_sub(300);
        v.rows.drain(..extra);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_that_stays_is_one_event_for_the_range() {
        let mut c = Changes::default();
        let at = |k: Kind| (100..160).map(move |n| (n, if n < 130 { k } else { Kind::Qpsk }));
        for _ in 0..6 {
            assert_eq!(c.look(at(Kind::Bpsk)), []);
        }
        // Two seconds are too short, and "unclear" is no change.
        assert!((0..2).all(|_| c.look(at(Kind::Qpsk)).is_empty()));
        assert!((0..9).all(|_| c.look(at(Kind::Unclear)).is_empty()));
        let all: Vec<_> = (0..9).flat_map(|_| c.look(at(Kind::Qpsk))).collect();
        assert_eq!(all, [(100, 129, 30, Kind::Bpsk, Kind::Qpsk)]);
    }

    #[test]
    fn the_engine_scans_and_follows_a_generated_line() {
        let e = Engine::start(Source::Simulated { slow: false }, 0.0, || "12:00:00".into());
        let start = Instant::now();
        while start.elapsed().as_secs() < 100 {
            std::thread::sleep(std::time::Duration::from_millis(200));
            let v = e.view();
            assert!(v.error.is_none(), "{:?}", v.error);
            if v.live && v.proved && !v.points.is_empty() && v.selected.points.len() == SYMBOLS {
                assert_eq!(v.small.len(), 8);
                assert_eq!(v.frames.len(), FRAMES);
                assert_eq!(v.events, []);
                assert!(v.points[0].snr > 10.0);
                return;
            }
        }
        let v = e.view();
        panic!("scan {:?} live {} proved {} points {}", v.scan, v.live, v.proved, v.points.len());
    }
}
