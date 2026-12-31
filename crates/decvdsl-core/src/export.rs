// made by CasualArclamp
//! The fault report: one HTML page with the map, the numbers and the events. It has no text from
//! the traffic and no position.

use crate::live::{Event, Point};
use crate::map::{Map, Plan, mhz};
use crate::{Kind, bands};
use std::fmt::Write;

/// What the report shows.
pub struct Report<'a> {
    pub map: &'a Map,
    pub plan: Plan,
    /// The date and the time of the report.
    pub when: &'a str,
    pub receiver: &'a str,
    pub ppm: Option<f64>,
    pub vectoring: bool,
    pub events: &'a [Event],
    pub levels: &'a [Point],
}

pub fn colour(k: Kind) -> &'static str {
    match k {
        Kind::Off => "#8a8a8a",
        Kind::Bpsk => "#c47a00",
        Kind::Qpsk => "#1f6fc4",
        Kind::Eight => "#1f9a4a",
        Kind::Qam16 => "#8a3fc4",
        Kind::Unclear => "#c43f3f",
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// A graph of dots: (x, y, colour).
fn graph(title: &str, dots: &[(f64, f64, &str)], x: (f64, f64), unit: &str) -> String {
    let (w, h, left, foot) = (1000.0, 220.0, 45.0, 25.0);
    let mut y: Vec<f64> = dots.iter().map(|d| d.1).collect();
    if y.is_empty() {
        return String::new();
    }
    y.sort_by(f64::total_cmp);
    let (lo, hi) = ((y[y.len() / 200] / 5.0).floor() * 5.0, (y[y.len() - 1 - y.len() / 1000] / 5.0).ceil() * 5.0);
    let hi = hi.max(lo + 5.0);
    let px = |v: f64| left + (v - x.0) / (x.1 - x.0) * (w - left - 5.0);
    let py = |v: f64| (hi - v.clamp(lo, hi)) / (hi - lo) * (h - foot - 5.0) + 5.0;
    let mut s = format!("<h2>{title}</h2><svg viewBox=\"0 0 {w} {h}\">");
    let step = if hi - lo > 30.0 { 10.0 } else { 5.0 };
    let mut v = lo;
    while v <= hi {
        let _ = write!(
            s,
            "<path d=\"M{left} {0:.1}H{w}\"/><text x=\"{1}\" y=\"{2:.1}\" text-anchor=\"end\">{v}</text>",
            py(v),
            left - 5.0,
            py(v) + 4.0
        );
        v += step;
    }
    for i in 0..=8 {
        let v = x.0 + (x.1 - x.0) * f64::from(i) / 8.0;
        let _ = write!(s, "<text x=\"{:.1}\" y=\"{}\" text-anchor=\"middle\">{v:.2}</text>", px(v).clamp(left, w - 25.0), h - 8.0);
    }
    for (a, b, c) in dots {
        let _ = write!(s, "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"1.6\" height=\"2.4\" fill=\"{c}\"/>", px(*a), py(*b));
    }
    let _ = write!(s, "</svg><p class=\"d\">{unit}</p>");
    s
}

pub fn html(r: &Report) -> String {
    let mut s = String::from(
        "<!DOCTYPE html><html lang=\"en\"><meta charset=\"utf-8\"><title>VDSL2 leakage report</title><style>\
         body{font:14px sans-serif;max-width:1000px;margin:20px auto;color:#222}h1{font-size:22px}h2{font-size:15px;margin:18px 0 4px}\
         svg{width:100%;border:1px solid #ccc}svg text{font-size:11px;fill:#555}svg path{stroke:#ddd}td{padding:2px 14px 2px 0}\
         .d{color:#666;margin:2px 0}@media print{body{margin:0}}</style>",
    );
    let _ = write!(
        s,
        "<h1>VDSL2 leakage report</h1><p>{}. Receiver: {}. The levels are relative, with no calibration.</p>",
        escape(r.when),
        escape(r.receiver)
    );
    let bands = r.map.bands();
    if bands.is_empty() {
        s += "<p>No VDSL2 signal with readable tones was found.</p>";
    }
    for b in &bands {
        let plan = r.plan.at(mhz((b.from + b.to) / 2)).map_or("", |p| p.0);
        let direction = r
            .plan
            .at(mhz((b.from + b.to) / 2))
            .map_or("", |p| if p.1 { "upstream, from the modem of the customer" } else { "downstream, to the customer" });
        let snr: Vec<f32> = r.map.within(*b).filter_map(|t| t.snr).collect();
        let mean = snr.iter().sum::<f32>() / snr.len().max(1) as f32;
        let _ = write!(s, "<h2>Band {plan}: {:.3} to {:.3} MHz</h2><table>", mhz(b.from), mhz(b.to));
        let mut row = |a: &str, v: String| {
            let _ = write!(s, "<tr><td>{a}<td>{v}");
        };
        row("Direction", format!("{direction} (frequency plan {})", r.plan.name()));
        row("Tones", format!("{} to {}, each 4312.5 Hz", b.from, b.to));
        for k in Kind::ALL {
            let n = r.map.count(*b, k);
            if n > 0 {
                row(k.word(), n.to_string());
            }
        }
        row("Mean symbol SNR", format!("{mean:.1} dB"));
        row("Gross rate", format!("{:.2} Mbit/s, before error correction, this band only", r.map.gross(*b)));
        for d in r.map.dips(*b) {
            row("Dip", format!("{:.2} MHz, {:.0} dB deep, {:.2} MHz wide", d.mhz, d.depth, d.width));
        }
        s += "</table>";
    }
    if let Some(p) = r.ppm {
        let _ = write!(
            s,
            "<p>Symbol clock: {:.2} Bd ({p:+.0} ppm, the error of the receiver included).{}</p>",
            4000.0 * (1.0 + p * 1e-6),
            if r.vectoring { " The line uses vectoring (ITU-T G.993.5)." } else { "" }
        );
    }
    let grey = |m: f64| if r.map.signal(&bands, m) { "#c47a00" } else { "#6f8fb0" };
    let all: Vec<_> = r.map.iter().map(|t| (t.mhz(), f64::from(t.level), grey(t.mhz()))).collect();
    if let (Some(a), Some(b)) = (all.first(), all.last()) {
        s += &graph("All bands, level", &all, (a.0, b.0), "Relative dB against MHz. Orange: VDSL2 guard time found.");
    }
    for b in &bands {
        let dots: Vec<_> = r.map.within(*b).map(|t| (t.mhz(), f64::from(t.level), colour(t.kind))).collect();
        let key: Vec<String> = Kind::ALL.iter().map(|k| format!("<span style=\"color:{}\">{}</span>", colour(*k), k.word())).collect();
        s += &graph("Tone map, level", &dots, (mhz(b.from), mhz(b.to)), &format!("Relative dB against MHz. {}", key.join(", ")));
        let dots: Vec<_> = r.map.within(*b).filter_map(|t| Some((t.mhz(), f64::from(t.snr?), "#1f9a4a"))).collect();
        s += &graph("Symbol SNR", &dots, (mhz(b.from), mhz(b.to)), "dB against MHz");
    }
    let hit: Vec<_> = r.map.iter().filter(|t| t.disturbed && bands.iter().any(|b| (b.from..=b.to).contains(&t.number))).collect();
    if !hit.is_empty() {
        let list: Vec<String> = hit
            .iter()
            .map(|t| {
                let band = bands::at(t.mhz() * 1000.0).map(|b| format!(" ({})", b.names()[0])).unwrap_or_default();
                format!("{:.3}{band}", t.mhz())
            })
            .collect();
        let _ = write!(s, "<h2>Disturbed tones, MHz</h2><p>{}</p>", list.join(", "));
    }
    if r.levels.len() > 1 {
        let end = r.levels.last().unwrap().seconds;
        let of = |f: fn(&Point) -> f32, c| r.levels.iter().map(move |p| ((p.seconds - end) / 60.0, f64::from(f(p)), c));
        let dots: Vec<_> = of(|p| p.level, "#1f6fc4").chain(of(|p| p.snr, "#1f9a4a")).collect();
        s += &graph("Level and symbol SNR", &dots, (dots[0].0, 0.0), "dB against minutes. Blue: level. Green: symbol SNR.");
    }
    if !r.events.is_empty() {
        s += "<h2>Modulation changes</h2><table>";
        for e in r.events {
            let _ = write!(s, "<tr><td>{}<td>{}", e.clock, escape(&e.text()));
        }
        s += "</table>";
    }
    s + "<p class=\"d\">Made with DecVDSL. It measures the line and does not decode traffic. A measurement of the radiation does not prove its cause.</p></html>\n"
}
