// made by CasualArclamp
//! The pictures: waterfall and symbols. Each picture is drawn 1:1 on the physical pixels of the
//! screen. From DecSIG (same author).

use crate::look::WELL;
use eframe::egui::{Color32, ColorImage, Context, Pos2, Rect, TextureHandle, TextureOptions, Ui, pos2, vec2};
use std::collections::VecDeque;

/// A rectangle on whole physical pixels, and its size in pixels.
pub fn snap(ctx: &Context, r: Rect) -> (Rect, [usize; 2]) {
    let k = ctx.pixels_per_point();
    let a = pos2((r.min.x * k).ceil() / k, (r.min.y * k).ceil() / k);
    let w = ((r.max.x - a.x) * k).floor().max(1.0);
    let h = ((r.max.y - a.y) * k).floor().max(1.0);
    (Rect::from_min_size(a, vec2(w / k, h / k)), [w as usize, h as usize])
}

/// A texture that follows its size.
#[derive(Default)]
pub struct Picture(Option<TextureHandle>);

impl Picture {
    pub fn show(&mut self, ui: &Ui, rect: Rect, image: ColorImage) {
        self.set(ui, image);
        self.draw(ui, rect);
    }

    pub fn set(&mut self, ui: &Ui, image: ColorImage) {
        match &mut self.0 {
            Some(t) => t.set(image, TextureOptions::NEAREST),
            None => self.0 = Some(ui.ctx().load_texture("picture", image, TextureOptions::NEAREST)),
        }
    }

    pub fn draw(&self, ui: &Ui, rect: Rect) {
        let uv = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
        if let Some(t) = &self.0 {
            ui.painter().image(t.id(), rect, uv, Color32::WHITE);
        }
    }
}

/// The waterfall keeps the last rows at full resolution, and one ring texture.
pub struct Waterfall {
    rows: VecDeque<Vec<f32>>,
    texture: Option<TextureHandle>,
    size: [usize; 2],
    span: (f64, f64),
    /// The ring line of the newest row.
    head: usize,
    palette: Vec<Color32>,
    /// dB at the two ends of the colours.
    pub range: (f32, f32),
}

const KEEP: usize = 1400;

impl Waterfall {
    pub fn new() -> Self {
        Self {
            rows: VecDeque::new(),
            texture: None,
            size: [0, 0],
            span: (0.0, 1.0),
            head: 0,
            palette: crate::look::palette(),
            range: (-60.0, 0.0),
        }
    }

    pub fn clear(&mut self) {
        *self = Self::new();
    }

    /// The strongest bin under each pixel, or a mix of two bins when a bin is wider than a pixel.
    pub fn columns(row: &[f32], (a, b): (f64, f64), w: usize) -> Vec<f32> {
        let n = row.len() as f64;
        if row.len() < 2 {
            return vec![0.0; w];
        }
        let step = (b - a) * n / w as f64;
        (0..w)
            .map(|i| {
                let f = a * n + i as f64 * step;
                if step >= 1.0 {
                    let (s, e) = (f.max(0.0) as usize, ((f + step).ceil().max(0.0) as usize).min(row.len()));
                    row.get(s..e).map_or(0.0, |v| v.iter().copied().fold(0.0, f32::max))
                } else {
                    if f < 0.0 || f >= n {
                        return 0.0;
                    }
                    let c = (f + step / 2.0 - 0.5).clamp(0.0, n - 1.001);
                    let (k, u) = (c as usize, c.fract() as f32);
                    row[k] * (1.0 - u) + row[k + 1] * u
                }
            })
            .collect()
    }

    /// One line of pixels.
    fn line(&self, row: &[f32], w: usize) -> Vec<Color32> {
        let (lo, hi) = self.range;
        Self::columns(row, self.span, w)
            .into_iter()
            .map(|p| {
                let v = (10.0 * p.max(1e-20).log10() - lo) / (hi - lo).max(1.0);
                self.palette[(v.clamp(0.0, 1.0) * 255.0) as usize]
            })
            .collect()
    }

    fn level(&mut self, row: &[f32]) {
        // The colours follow the weak and the strong parts slowly. A station is one bin wide, thus
        // it does not make the band dark.
        let mut v = Self::columns(row, self.span, 400);
        v.sort_by(f32::total_cmp);
        let db = |q: f32| 10.0 * v[(399.0 * q) as usize].max(1e-12).log10();
        let (lo, hi) = (db(0.03) - 3.0, (db(0.97) + 2.0).max(db(0.03) + 12.0));
        let g = if self.rows.len() < 10 { 0.5 } else { 0.02 };
        self.range.0 += (lo - self.range.0) * g;
        self.range.1 += (hi - self.range.1) * g;
    }

    /// `span` = the part of the spectrum on show, 0 to 1.
    pub fn show(&mut self, ui: &Ui, rect: Rect, span: (f64, f64), new: Vec<Vec<f32>>) {
        let (rect, size) = snap(ui.ctx(), rect);
        let [w, h] = size;
        let again = self.size != size || self.span != span || self.texture.is_none();
        (self.size, self.span) = (size, span);
        for row in new {
            self.level(&row);
            if !again {
                self.head = (self.head + h - 1) % h;
                let img = ColorImage::new([w, 1], self.line(&row, w));
                self.texture.as_mut().unwrap().set_partial([0, self.head], img, TextureOptions::NEAREST);
            }
            self.rows.push_front(row);
            self.rows.truncate(KEEP.max(h));
        }
        if again {
            let mut px = Vec::with_capacity(w * h);
            for y in 0..h {
                match self.rows.get(y) {
                    Some(r) => px.extend(self.line(r, w)),
                    None => px.extend(std::iter::repeat_n(self.palette[0], w)),
                }
            }
            self.head = 0;
            let img = ColorImage::new([w, h], px);
            match &mut self.texture {
                Some(t) => t.set(img, TextureOptions::NEAREST),
                None => self.texture = Some(ui.ctx().load_texture("waterfall", img, TextureOptions::NEAREST)),
            }
        }
        // Two parts of the ring: the newest line is at the top.
        let id = self.texture.as_ref().unwrap().id();
        let u = self.head as f32 / h as f32;
        let mid = rect.top() + rect.height() * (1.0 - u);
        let p = ui.painter_at(rect);
        p.image(
            id,
            Rect::from_min_max(rect.min, pos2(rect.right(), mid)),
            Rect::from_min_max(pos2(0.0, u), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        if self.head > 0 {
            p.image(
                id,
                Rect::from_min_max(pos2(rect.left(), mid), rect.max),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, u)),
                Color32::WHITE,
            );
        }
    }
}

/// Dots of about 1.2 pixels: a full pixel and a weak edge.
pub struct Dots {
    pub image: ColorImage,
    w: usize,
    h: usize,
    sum: Vec<f32>,
}

impl Dots {
    pub fn new([w, h]: [usize; 2]) -> Self {
        Self { image: ColorImage::filled([w, h], WELL), w, h, sum: vec![0.0; w * h] }
    }
    pub fn dot(&mut self, x: f32, y: f32) {
        self.add(x, y, 1.2);
    }
    fn add(&mut self, x: f32, y: f32, level: f32) {
        let (x0, y0) = ((x - 0.5).floor(), (y - 0.5).floor());
        let (u, v) = (x - 0.5 - x0, y - 0.5 - y0);
        for (dx, dy, a) in [(0, 0, (1.0 - u) * (1.0 - v)), (1, 0, u * (1.0 - v)), (0, 1, (1.0 - u) * v), (1, 1, u * v)] {
            let (px, py) = (x0 as i64 + dx, y0 as i64 + dy);
            if (0..self.w as i64).contains(&px) && (0..self.h as i64).contains(&py) {
                self.sum[py as usize * self.w + px as usize] += a * level;
            }
        }
    }
    pub fn finish(mut self, c: Color32) -> ColorImage {
        let mix = |a: u8, b: u8, t: f32| (f32::from(a) + (f32::from(b) - f32::from(a)) * t) as u8;
        for (p, s) in self.image.pixels.iter_mut().zip(&self.sum) {
            if *s > 0.0 {
                let t = s.min(1.0);
                *p = Color32::from_rgb(mix(p.r(), c.r(), t), mix(p.g(), c.g(), t), mix(p.b(), c.b(), t));
            }
        }
        self.image
    }
    pub fn vline(&mut self, x: usize, c: Color32) {
        (0..self.h).for_each(|y| self.image.pixels[y * self.w + x.min(self.w - 1)] = c);
    }
    pub fn hline(&mut self, y: usize, c: Color32) {
        (0..self.w).for_each(|x| self.image.pixels[y.min(self.h - 1) * self.w + x] = c);
    }
}
