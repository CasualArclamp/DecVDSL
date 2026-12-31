// made by CasualArclamp
//! The DecVDSL window.
//!
//! decvdsl-gui [FILE...] [--radio] [--simulate] [--about] [--tone N] [--together] [--size W,H]
//!   [--shot FILE.png --after S] [--parts] [--click X,Y]
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod look;
mod output;
mod plots;
mod settings;
mod views;

use decvdsl_core::live::Source;
use eframe::egui;

fn main() -> eframe::Result {
    let mut a: Vec<String> = std::env::args().skip(1).collect();
    let mut value = |f: &str| {
        let i = a.iter().position(|v| v == f)?;
        a.remove(i);
        (i < a.len()).then(|| a.remove(i))
    };
    let test = app::Test {
        shot: value("--shot").map(Into::into),
        after: value("--after").and_then(|v| v.parse().ok()).unwrap_or(20.0),
        tone: value("--tone").and_then(|v| v.parse().ok()),
        about: false,
        together: false,
        parts: false,
        clicks: std::iter::from_fn(|| value("--click"))
            .filter_map(|v| v.split_once(',').and_then(|(x, y)| Some(egui::pos2(x.parse().ok()?, y.parse().ok()?))))
            .collect(),
    };
    let size = value("--size").and_then(|v| {
        let (w, h) = v.split_once(',')?;
        Some([w.parse().ok()?, h.parse().ok()?])
    });
    let has = |f: &str| a.iter().any(|v| v == f);
    let test = app::Test { about: has("--about"), together: has("--together"), parts: has("--parts"), ..test };
    let files: Vec<_> = a.iter().filter(|v| !v.starts_with("--")).map(Into::into).collect();
    let source = match () {
        () if has("--radio") => Some(Source::Radio),
        () if has("--simulate") => Some(Source::Simulated { slow: true }),
        () if !files.is_empty() => Some(Source::Files(files)),
        () => None,
    };
    let view = egui::ViewportBuilder::default()
        .with_title("DecVDSL")
        .with_app_id("decvdsl")
        .with_inner_size(size.unwrap_or([1600.0, 900.0]))
        .with_min_inner_size([1200.0, 720.0]);
    let view = if size.is_none() { view.with_maximized(true) } else { view };
    let options = eframe::NativeOptions { viewport: view, ..Default::default() };
    eframe::run_native("DecVDSL", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, source, test)))))
}
