// made by CasualArclamp
//! Pictures and the CSV file of the level graph.

use decvdsl_core::live::Point;
use eframe::egui::{ColorImage, Rect};
use std::fs::File;
use std::io::BufWriter;
use std::path::Path;

pub fn png(path: &Path, image: &ColorImage) -> Result<(), String> {
    let text = |e: String| format!("{}: {e}", path.display());
    let file = File::create(path).map_err(|e| text(e.to_string()))?;
    let [w, h] = image.size;
    let mut e = png::Encoder::new(BufWriter::new(file), w as u32, h as u32);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    let mut e = e.write_header().map_err(|e| text(e.to_string()))?;
    let data: Vec<u8> = image.pixels.iter().flat_map(|p| [p.r(), p.g(), p.b()]).collect();
    e.write_image_data(&data).map_err(|e| text(e.to_string()))
}

/// A part of the picture of the window. `k`: pixels of a point.
pub fn part(image: &ColorImage, r: Rect, k: f32) -> ColorImage {
    let [w, h] = image.size;
    let (x0, y0) = (((r.left() * k) as usize).min(w), ((r.top() * k) as usize).min(h));
    let (x1, y1) = (((r.right() * k) as usize).clamp(x0, w), ((r.bottom() * k) as usize).clamp(y0, h));
    let pixels = (y0..y1).flat_map(|y| image.pixels[y * w + x0..y * w + x1].iter().copied()).collect();
    ColorImage::new([x1 - x0, y1 - y0], pixels)
}

pub fn levels(points: &[Point]) -> String {
    let mut s = String::from("seconds,level_dB,symbol_SNR_dB\n");
    for p in points {
        s += &format!("{:.0},{:.2},{:.2}\n", p.seconds, p.level, p.snr);
    }
    s
}
