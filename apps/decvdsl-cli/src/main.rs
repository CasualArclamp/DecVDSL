// made by CasualArclamp
//! DecVDSL on the command line: scan with the receiver, or read recordings.

use decsig_radio::{Model, Options, Radio};
use decvdsl_core::map::mhz;
use decvdsl_core::source::{Recording, Writer};
use decvdsl_core::{Kind, export, scan};
use std::path::{Path, PathBuf};
use std::time::Instant;

const HELP: &str = "decvdsl scan [--fast] [--ppm P] [--csv FILE] [--html FILE]
    Scan 0.5 to 17.7 MHz with the RTL-SDR and show the VDSL2 bands.
decvdsl read FILE... [--csv FILE] [--html FILE]
    Read recordings (.u8 or I/Q WAV). The name of each file gives its centre, for example 11.3MHz.u8.
decvdsl record MHZ SECONDS FILE [--ppm P]
    Record the band round MHZ.
decvdsl --version";

fn main() {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    let mut value = |f: &str| {
        let i = a.iter().position(|v| v == f)?;
        a.remove(i);
        (i < a.len()).then(|| a.remove(i))
    };
    let (csv, html, ppm) = (value("--csv"), value("--html"), value("--ppm").and_then(|v| v.parse().ok()).unwrap_or(0.0));
    let fast = a.iter().position(|v| v == "--fast").map(|i| a.remove(i)).is_some();
    let r = match a.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--version"] => {
            println!("decvdsl {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        ["scan"] => with_radio(fast, ppm).and_then(|j| show(j, "RTL-SDR", csv, html)),
        ["read", ref files @ ..] if !files.is_empty() => {
            read(&files.iter().map(PathBuf::from).collect::<Vec<_>>()).and_then(|j| show(j, "recordings", csv, html))
        }
        ["record", hz, seconds, file] => match (hz.parse::<f64>(), seconds.parse::<f64>()) {
            (Ok(hz), Ok(s)) => record(hz * 1e6, s, Path::new(file), ppm),
            _ => Err(HELP.into()),
        },
        _ => Err(HELP.into()),
    };
    if let Err(e) = r {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn open(hz: f64, ppm: f64) -> Result<Box<dyn Radio>, String> {
    let mut r = decsig_radio::open(&Options { model: Model::RtlSdr, hz, rate: 2.048e6, ..Default::default() })?;
    r.set("ppm", ppm)?;
    Ok(r)
}

fn first(r: &dyn Radio) -> usize {
    scan::gains(r).iter().position(|g| *g >= 29.7).unwrap_or(0)
}

fn with_radio(fast: bool, ppm: f64) -> Result<scan::Join, String> {
    let mut r = open(1.4e6, ppm)?;
    eprintln!("{}", r.name());
    let rate = r.rate();
    let mut jobs = vec![];
    let start = Instant::now();
    for hz in scan::steps(rate) {
        r.tune(hz)?;
        let i = first(&*r);
        scan::set_gain(&mut *r, i)?;
        scan::read(&mut *r, 0.05)?;
        let lost = r.lost();
        let x = scan::read(&mut *r, if fast { 1.0 } else { 3.0 })?;
        let (centre, gain) = (r.centre(), scan::gain(&*r).1);
        let note = if r.lost() > lost { ", samples lost" } else { "" };
        eprintln!("{:.3} MHz, gain {gain} dB{note}", centre / 1e6);
        jobs.push(std::thread::spawn(move || scan::analyse(&x, rate, centre, gain)));
    }
    let mut j = scan::Join::default();
    for s in jobs {
        j.add(s.join().map_err(|_| "the analysis stopped")?);
    }
    eprintln!("scan: {:.0} s", start.elapsed().as_secs_f64());
    Ok(j)
}

fn read(files: &[PathBuf]) -> Result<scan::Join, String> {
    let mut j = scan::Join::default();
    let mut all = vec![];
    for f in files {
        let mut r = Recording::open(f, None, false)?;
        all.push((r.centre(), r.rate(), r.all(5.0)?));
    }
    // Some at a time: each one needs memory for its spectra.
    for part in all.chunks(4) {
        let v: Vec<scan::Step> = std::thread::scope(|s| {
            let v: Vec<_> = part.iter().map(|(c, r, x)| s.spawn(move || scan::analyse(x, *r, *c, 0.0))).collect();
            v.into_iter().filter_map(|t| t.join().ok()).collect()
        });
        v.into_iter().for_each(|s| j.add(s));
    }
    Ok(j)
}

fn show(j: scan::Join, name: &str, csv: Option<String>, html: Option<String>) -> Result<(), String> {
    let m = &j.map;
    println!("Frequency plan: {}", m.plan().name());
    let weak: Vec<String> = m.guard.iter().filter(|g| g.1 > decvdsl_core::map::LINE).map(|g| format!("{:.2} ({:.0})", g.0, g.1)).collect();
    println!("Guard time found at, MHz (times over the noise): {}", if weak.is_empty() { "none".into() } else { weak.join(", ") });
    for b in m.bands() {
        println!("Band {:.3} to {:.3} MHz, tones {} to {}", mhz(b.from), mhz(b.to), b.from, b.to);
        let n: Vec<String> = Kind::ALL.iter().map(|k| format!("{} {}", m.count(b, *k), k.word())).collect();
        println!("  {}", n.join(", "));
        println!("  {:.2} Mbit/s gross, before error correction, this band only", m.gross(b));
        println!("  {} disturbed tones", m.within(b).filter(|t| t.disturbed).count());
        for d in m.dips(b) {
            println!("  dip at {:.2} MHz, {:.1} dB deep, {:.2} MHz wide", d.mhz, d.depth, d.width);
        }
    }
    let write = |p: String, s: String| std::fs::write(&p, s).map_err(|e| format!("{p}: {e}"));
    if let Some(p) = csv {
        write(p, m.csv())?;
    }
    if let Some(p) = html {
        let r = export::Report {
            map: m,
            plan: m.plan(),
            when: "Command line",
            receiver: name,
            ppm: None,
            vectoring: false,
            events: &[],
            levels: &[],
        };
        write(p, export::html(&r))?;
    }
    Ok(())
}

fn record(hz: f64, seconds: f64, file: &Path, ppm: f64) -> Result<(), String> {
    let mut r = open(hz, ppm)?;
    let i = first(&*r);
    scan::set_gain(&mut *r, i)?;
    let text = |e: std::io::Error| format!("{}: {e}", file.display());
    let mut w = Writer::new(file, r.rate(), u64::MAX).map_err(text)?;
    let (mut n, mut x) = (0.0, vec![]);
    while n < seconds {
        x.clear();
        r.read(&mut x)?;
        n += x.len() as f64 / r.rate();
        if !w.write(&x).map_err(text)? {
            break;
        }
    }
    println!("{:.3} MHz, {n:.1} s, {} bytes, {} lost blocks", r.centre() / 1e6, w.bytes, r.lost());
    w.finish().map_err(text)
}
