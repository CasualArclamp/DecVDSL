// made by CasualArclamp
//! Colours, as in DecSAT. From DecSIG (same author).

use decvdsl_core::Kind;
use eframe::egui::{self, Color32, FontFamily, FontId, TextStyle};

pub const PANEL: Color32 = Color32::from_gray(27);
pub const BAR: Color32 = Color32::from_gray(42);
pub const LINE: Color32 = Color32::from_gray(58);
pub const WELL: Color32 = Color32::from_rgb(16, 20, 24);
pub const AXIS: Color32 = Color32::from_rgb(44, 52, 60);
pub const TEXT: Color32 = Color32::from_gray(214);
pub const DIM: Color32 = Color32::from_gray(154);
pub const GOOD: Color32 = Color32::from_rgb(110, 220, 110);
pub const WARN: Color32 = Color32::from_rgb(240, 200, 80);
pub const BAD: Color32 = Color32::from_rgb(230, 110, 110);
pub const HEAD: Color32 = Color32::from_rgb(255, 176, 40);
pub const APP: Color32 = Color32::from_rgb(255, 138, 128);
pub const TRACE: Color32 = Color32::from_rgb(111, 182, 255);
pub const SELECT: Color32 = Color32::from_rgb(59, 95, 138);

/// The colour of a modulation.
pub fn kind(k: Kind) -> Color32 {
    match k {
        Kind::Off => Color32::from_gray(110),
        Kind::Bpsk => HEAD,
        Kind::Qpsk => TRACE,
        Kind::Eight => Color32::from_rgb(90, 220, 200),
        Kind::Qam16 => Color32::from_rgb(200, 120, 255),
        Kind::Unclear => BAD,
    }
}

pub fn font(size: f32) -> FontId {
    FontId::monospace(size)
}

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.global_style_mut(|s| {
        for (t, size) in [
            (TextStyle::Body, 12.0),
            (TextStyle::Button, 12.0),
            (TextStyle::Small, 10.0),
            (TextStyle::Monospace, 12.0),
            (TextStyle::Heading, 16.0),
        ] {
            s.text_styles.insert(t, FontId::new(size, FontFamily::Monospace));
        }
        let v = &mut s.visuals;
        v.panel_fill = PANEL;
        v.window_fill = PANEL;
        v.extreme_bg_color = WELL;
        v.override_text_color = Some(TEXT);
        v.selection.bg_fill = SELECT;
        for w in
            [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open, &mut v.widgets.noninteractive]
        {
            w.corner_radius = 2.into();
            w.bg_stroke = egui::Stroke::new(1.0, LINE);
        }
        v.window_corner_radius = 2.into();
        s.spacing.item_spacing = egui::vec2(6.0, 3.0);
    });
}

/// The waterfall colours of DecSAT.
pub fn palette() -> Vec<Color32> {
    const STOPS: [(f32, [u8; 3]); 6] =
        [(0.0, [0, 0, 4]), (0.2, [40, 11, 84]), (0.4, [101, 21, 110]), (0.6, [159, 42, 99]), (0.8, [237, 105, 37]), (1.0, [252, 255, 164])];
    (0..256)
        .map(|i| {
            let t = i as f32 / 255.0;
            let k = STOPS.windows(2).position(|w| t <= w[1].0).unwrap_or(STOPS.len() - 2);
            let ((t0, c0), (t1, c1)) = (STOPS[k], STOPS[k + 1]);
            let f = (t - t0) / (t1 - t0);
            let mix = |a: u8, b: u8| (f32::from(a) + f * (f32::from(b) - f32::from(a))).round() as u8;
            Color32::from_rgb(mix(c0[0], c1[0]), mix(c0[1], c1[1]), mix(c0[2], c1[2]))
        })
        .collect()
}
