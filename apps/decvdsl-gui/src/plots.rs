// made by CasualArclamp
//! The parts of the window: a frame with a title, an axis, and the plots.

use crate::look::{AXIS, DIM, GOOD, HEAD, LINE, TRACE, WELL, font};
use eframe::egui::{Align2, Color32, Painter, Pos2, Rect, Stroke, Ui, pos2, vec2};

pub const TITLE: f32 = 17.0;
/// The width of the numbers at the left of a plot.
pub const LEFT: f32 = 36.0;
pub const FOOT: f32 = 15.0;

/// A title above a dark area. Gives the area.
pub fn well(p: &Painter, r: Rect, title: &str, right: &str, colour: Color32) -> Rect {
    p.text(r.left_top(), Align2::LEFT_TOP, title, font(12.0), HEAD);
    p.text(r.right_top(), Align2::RIGHT_TOP, right, font(11.0), colour);
    let r = Rect::from_min_max(pos2(r.left(), r.top() + TITLE), r.max);
    p.rect_filled(r, 0.0, WELL);
    p.rect_stroke(r, 0.0, Stroke::new(1.0, LINE), eframe::egui::StrokeKind::Inside);
    r
}

/// A plot with straight scales.
#[derive(Clone, Copy)]
pub struct Axes {
    pub area: Rect,
    pub x: (f64, f64),
    pub y: (f32, f32),
}

impl Axes {
    /// `foot`: room for the numbers of the x axis.
    pub fn new(r: Rect, foot: bool, x: (f64, f64), y: (f32, f32)) -> Self {
        let area = Rect::from_min_max(r.min + vec2(LEFT, 5.0), r.max - vec2(5.0, if foot { FOOT } else { 4.0 }));
        Self { area, x, y }
    }
    pub fn px(&self, v: f64) -> f32 {
        self.area.left() + ((v - self.x.0) / (self.x.1 - self.x.0)) as f32 * self.area.width()
    }
    pub fn py(&self, v: f32) -> f32 {
        let (a, b) = self.y;
        self.area.bottom() - (v.clamp(a, b) - a) / (b - a) * self.area.height()
    }
    pub fn value(&self, x: f32) -> f64 {
        self.x.0 + f64::from((x - self.area.left()) / self.area.width()) * (self.x.1 - self.x.0)
    }
    /// Lines and numbers at each step.
    pub fn grid(&self, p: &Painter, xs: f64, ys: f32, text: impl Fn(f64) -> String) {
        let k = p.ctx().pixels_per_point();
        let line = |a: Pos2, b: Pos2| p.line_segment([a, b], Stroke::new(1.0 / k, AXIS));
        let snap = |v: f32| ((v * k).floor() + 0.5) / k;
        let mut v = (self.y.0 / ys).ceil() * ys;
        while v <= self.y.1 {
            let y = snap(self.py(v));
            line(pos2(self.area.left(), y), pos2(self.area.right(), y));
            p.text(pos2(self.area.left() - 4.0, y), Align2::RIGHT_CENTER, format!("{v:.0}"), font(10.0), DIM);
            v += ys;
        }
        let mut n = (self.x.0 / xs).ceil();
        while n * xs <= self.x.1 + xs * 1e-6 {
            let x = snap(self.px(n * xs));
            line(pos2(x, self.area.top()), pos2(x, self.area.bottom()));
            let al = if x > self.area.right() - 18.0 { Align2::RIGHT_TOP } else { Align2::CENTER_TOP };
            p.text(pos2(x, self.area.bottom() + 2.0), al, text(n * xs), font(10.0), DIM);
            n += 1.0;
        }
    }
    /// The selected tone.
    pub fn cursor(&self, p: &Painter, mhz: f64) {
        if (self.x.0..self.x.1).contains(&mhz) {
            let x = self.px(mhz);
            p.line_segment([pos2(x, self.area.top()), pos2(x, self.area.bottom())], Stroke::new(1.5, GOOD));
        }
    }
}

/// A step for about `n` lines.
pub fn step(span: f64, n: f64) -> f64 {
    let raw = span / n;
    let p = 10f64.powf(raw.log10().floor());
    [1.0, 2.0, 2.5, 5.0, 10.0].into_iter().map(|k| k * p).find(|s| *s >= raw * 0.999).unwrap_or(10.0 * p)
}

/// Names and values in columns.
pub fn list(ui: &Ui, r: Rect, items: &[(&str, String, Color32)], columns: usize) {
    let p = ui.painter_at(r);
    let rows = items.len().div_ceil(columns);
    let wide = r.width() / columns as f32;
    let high = ((r.height() - 8.0) / rows as f32).min(19.0);
    for (i, (name, value, c)) in items.iter().enumerate() {
        let at = r.min + vec2(8.0 + (i / rows) as f32 * wide, 5.0 + (i % rows) as f32 * high);
        p.text(at, Align2::LEFT_TOP, name, font(12.0), DIM);
        p.text(at + vec2(96.0, 0.0), Align2::LEFT_TOP, value, font(12.0), *c);
    }
}

/// A line through points, with breaks.
pub fn trace(p: &Painter, points: impl Iterator<Item = (Pos2, bool)>, c: Color32) {
    let mut part: Vec<Pos2> = vec![];
    let done = |part: &mut Vec<Pos2>| {
        match part.len() {
            0 => {}
            1 => {
                p.rect_filled(Rect::from_center_size(part[0], vec2(2.0, 2.0)), 0.0, c);
            }
            _ => {
                p.line(std::mem::take(part), Stroke::new(1.0, c));
            }
        }
        part.clear();
    };
    for (at, gap) in points {
        if gap {
            done(&mut part);
        }
        part.push(at);
    }
    done(&mut part);
}

pub const LEVEL: Color32 = TRACE;
