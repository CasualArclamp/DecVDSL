// made by CasualArclamp
//! Recordings: `.u8` (8 bit I/Q, as from rtl_sdr) and I/Q WAV with 8 or 16 bits.

use crate::C32;
use decsig_radio::{Control, Radio, Result};
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The rate of a file that does not give one.
const RATE: f64 = 2.048e6;

/// The centre frequency from the file name, Hz: "11.3.u8" or "decvdsl_11.300MHz_....u8".
pub fn centre(path: &Path) -> Option<f64> {
    let name = path.file_stem()?.to_str()?;
    let low = name.to_ascii_lowercase();
    let number = |s: &str| {
        let i = s.rfind(|c: char| !c.is_ascii_digit() && c != '.').map_or(0, |i| i + 1);
        s[i..].parse::<f64>().ok()
    };
    for (unit, k) in [("mhz", 1e6), ("khz", 1e3), ("hz", 1.0)] {
        if let Some(v) = low.find(unit).and_then(|i| number(low[..i].trim_end())) {
            return Some(v * k);
        }
    }
    name.parse::<f64>().ok().map(|v| if v < 100.0 { v * 1e6 } else { v * 1e3 })
}

/// A recording, played at its real speed or as fast as possible.
pub struct Recording {
    path: PathBuf,
    file: BufReader<File>,
    start: u64,
    len: u64,
    at: u64,
    bits: u16,
    rate: f64,
    centre: f64,
    clock: Option<(Instant, f64)>,
    /// How often the file started again. The symbol clock jumps there.
    again: u64,
}

impl Recording {
    /// `centre` is used when the name of the file does not give it.
    pub fn open(path: &Path, given: Option<f64>, slow: bool) -> Result<Self> {
        let text = |e: std::io::Error| format!("{}: {e}", path.display());
        let mut file = BufReader::with_capacity(1 << 18, File::open(path).map_err(text)?);
        let size = file.get_ref().metadata().map_err(text)?.len();
        let (mut start, mut len, mut bits, mut rate) = (0, size, 8, RATE);
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav")) {
            (start, len, bits, rate) = header(&mut file).ok_or("this WAV file is not I/Q with 8 or 16 bits")?;
            len = len.min(size - start);
        }
        file.seek(SeekFrom::Start(start)).map_err(text)?;
        let centre = given.or_else(|| centre(path)).ok_or("the file name does not give the centre frequency, for example \"11.3MHz\"")?;
        if !(1.0e6..=3.2e6).contains(&rate) {
            return Err(format!("the sample rate is {rate} Hz. DecVDSL reads 1 to 3.2 MS/s"));
        }
        let clock = slow.then(|| (Instant::now(), 0.0));
        Ok(Self { path: path.into(), file, start, len, at: 0, bits, rate, centre, clock, again: 0 })
    }

    pub fn seconds(&self) -> f64 {
        self.len as f64 / f64::from(self.bits / 4) / self.rate
    }

    /// All samples, `most` seconds or less.
    pub fn all(&mut self, most: f64) -> Result<Vec<C32>> {
        let n = (self.seconds().min(most) * self.rate) as usize;
        let mut x = vec![];
        while x.len() < n && self.again == 0 {
            self.read(&mut x)?;
        }
        x.truncate(n);
        Ok(x)
    }
}

/// The data of an I/Q WAV file: start, bytes, bits and rate.
fn header(f: &mut BufReader<File>) -> Option<(u64, u64, u16, f64)> {
    let mut h = [0u8; 12];
    f.read_exact(&mut h).ok()?;
    if &h[..4] != b"RIFF" && &h[..4] != b"RF64" || &h[8..] != b"WAVE" {
        return None;
    }
    let (mut at, mut form) = (12u64, None);
    loop {
        let mut c = [0u8; 8];
        f.read_exact(&mut c).ok()?;
        let n = u64::from(u32::from_le_bytes(c[4..].try_into().ok()?));
        at += 8;
        if &c[..4] == b"data" {
            let (bits, rate) = form?;
            // A program that stopped early leaves a zero or a full size.
            return Some((at, if n == 0 { u64::MAX } else { n }, bits, rate));
        }
        if &c[..4] == b"fmt " {
            let mut b = vec![0u8; n as usize];
            f.read_exact(&mut b).ok()?;
            let v = |i: usize| u16::from_le_bytes([b[i], b[i + 1]]);
            if b.len() < 16 || v(2) != 2 || !matches!(v(14), 8 | 16) || v(0) == 3 {
                return None;
            }
            form = Some((v(14), f64::from(u32::from_le_bytes([b[4], b[5], b[6], b[7]]))));
        } else {
            f.seek(SeekFrom::Start(at + n)).ok()?;
        }
        at += n + n % 2;
        f.seek(SeekFrom::Start(at)).ok()?;
    }
}

impl Radio for Recording {
    fn name(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }
    fn rate(&self) -> f64 {
        self.rate
    }
    fn range(&self) -> (f64, f64) {
        (self.centre, self.centre)
    }
    fn centre(&self) -> f64 {
        self.centre
    }
    fn tune(&mut self, _: f64) -> Result<()> {
        Ok(())
    }
    fn read(&mut self, out: &mut Vec<C32>) -> Result<()> {
        let sample = u64::from(self.bits / 4);
        let n = (self.len.saturating_sub(self.at)).min(32768 * sample) / sample * sample;
        if n == 0 {
            if self.at == 0 {
                return Err("the recording is empty".into());
            }
            self.file.seek(SeekFrom::Start(self.start)).map_err(|e| e.to_string())?;
            (self.at, self.again) = (0, self.again + 1);
            return Ok(());
        }
        let mut b = vec![0u8; n as usize];
        self.file.read_exact(&mut b).map_err(|e| e.to_string())?;
        self.at += n;
        if self.bits == 8 {
            out.extend(b.chunks_exact(2).map(|p| C32::new(f32::from(p[0]) - 127.5, f32::from(p[1]) - 127.5) / 128.0));
        } else {
            let v = |a: u8, b: u8| f32::from(i16::from_le_bytes([a, b])) / 32768.0;
            out.extend(b.chunks_exact(4).map(|p| C32::new(v(p[0], p[1]), v(p[2], p[3]))));
        }
        if let Some((start, done)) = &mut self.clock {
            *done += (n / sample) as f64 / self.rate;
            let wait = *done - start.elapsed().as_secs_f64();
            if wait > 0.0 {
                std::thread::sleep(Duration::from_secs_f64(wait));
            } else if wait < -0.5 {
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
    fn lost(&self) -> u64 {
        self.again
    }
}

/// Writes a recording. The type comes from the end of the name: `.wav` has 16 bits, all others
/// have 8 bits.
pub struct Writer {
    file: BufWriter<File>,
    wav: bool,
    pub bytes: u64,
    pub path: PathBuf,
    /// The recording stops at this size.
    limit: u64,
}

impl Writer {
    pub fn new(path: &Path, rate: f64, limit: u64) -> std::io::Result<Self> {
        let wav = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("wav"));
        let mut file = BufWriter::with_capacity(1 << 18, File::create(path)?);
        if wav {
            let rate = rate as u32;
            file.write_all(b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0")?;
            file.write_all(&rate.to_le_bytes())?;
            file.write_all(&(rate * 4).to_le_bytes())?;
            file.write_all(b"\x04\0\x10\0data\0\0\0\0")?;
        }
        // A WAV file holds 4 GB or less.
        Ok(Self { file, wav, bytes: 0, path: path.into(), limit: limit.min(4_000_000_000) })
    }

    /// False: the recording has its largest size.
    pub fn write(&mut self, x: &[C32]) -> std::io::Result<bool> {
        let b: Vec<u8> = if self.wav {
            x.iter().flat_map(|v| [v.re, v.im]).flat_map(|v| ((v * 32768.0).clamp(-32768.0, 32767.0) as i16).to_le_bytes()).collect()
        } else {
            x.iter().flat_map(|v| [v.re, v.im]).map(|v| (v * 128.0 + 127.5).round().clamp(0.0, 255.0) as u8).collect()
        };
        self.file.write_all(&b)?;
        self.bytes += b.len() as u64;
        Ok(self.bytes < self.limit)
    }

    pub fn finish(mut self) -> std::io::Result<()> {
        if self.wav {
            let n = self.bytes as u32;
            self.file.seek(SeekFrom::Start(4))?;
            self.file.write_all(&(n + 36).to_le_bytes())?;
            self.file.seek(SeekFrom::Start(40))?;
            self.file.write_all(&n.to_le_bytes())?;
        }
        self.file.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_name_gives_the_frequency() {
        let c = |s: &str| centre(Path::new(s));
        assert_eq!(c("a/11.3.u8"), Some(11.3e6));
        assert_eq!(c("decvdsl_11.300MHz_2026-12-31_18-00-00.wav"), Some(11.3e6));
        assert_eq!(c("SDR_9600kHz_IQ.wav"), Some(9.6e6));
        assert_eq!(c("line.u8"), None);
    }

    #[test]
    fn a_recording_comes_back() {
        let x: Vec<C32> = (0..70_000).map(|i| C32::new(((i % 255) as f32 - 127.0) / 128.0 + 0.5 / 128.0, 0.25 + 0.5 / 128.0)).collect();
        for end in ["u8", "wav"] {
            let p = std::env::temp_dir().join(format!("decvdsl_test_{}_5.5MHz.{end}", std::process::id()));
            let mut w = Writer::new(&p, 2.048e6, 1 << 30).unwrap();
            assert!(w.write(&x).unwrap());
            w.finish().unwrap();
            let mut r = Recording::open(&p, None, false).unwrap();
            assert_eq!((r.centre(), r.rate()), (5.5e6, 2.048e6));
            let y = r.all(10.0).unwrap();
            assert_eq!(y.len(), x.len());
            assert!(x.iter().zip(&y).all(|(a, b)| (a - b).norm() < 1e-3), "{end}");
            drop(r);
            std::fs::remove_file(&p).unwrap();
        }
    }
}
