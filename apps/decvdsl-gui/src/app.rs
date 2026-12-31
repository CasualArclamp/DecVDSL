// made by CasualArclamp
//! The window. The tone map, the symbol SNR and the waterfall have one frequency axis.

use crate::look::{self, APP, AXIS, BAD, BAR, DIM, GOOD, HEAD, LINE, PANEL, TEXT, TRACE, WARN, WELL, font};
use crate::plots::{self, Axes, LEFT, TITLE, well};
use crate::settings::Settings;
use crate::views::{Dots, Picture, Waterfall, snap};
use crate::{output, plots::LEVEL};
use decvdsl_core::live::{Command, Engine, Source, Symbols, View};
use decvdsl_core::map::{self, Band, Map, Plan};
use decvdsl_core::{BAUD, C32, FRAME, Kind, TONE, bands, export};
use eframe::egui::{self, Align2, Color32, ColorImage, Key, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};
use std::path::{Path, PathBuf};

/// For pictures of the window without a user.
#[derive(Default)]
pub struct Test {
    pub shot: Option<PathBuf>,
    /// Seconds before the picture.
    pub after: f64,
    pub tone: Option<i64>,
    pub about: bool,
    pub together: bool,
    /// Make the pictures of the PNG button.
    pub parts: bool,
    /// Clicks, one each second from 12 s.
    pub clicks: Vec<egui::Pos2>,
}

/// A picture that waits for the screen.
enum Shot {
    Window(PathBuf),
    /// The window and its three main parts.
    Parts(PathBuf),
}

pub struct App {
    engine: Option<Engine>,
    source: Source,
    view: View,
    map: Map,
    bands: Vec<Band>,
    dips: Vec<map::Dip>,
    version: u64,
    plan: Option<Plan>,
    settings: Settings,
    /// The settings file belongs to the user: a test does not write it.
    save: bool,
    centre: String,
    number: String,
    together: bool,
    about: bool,
    note: Option<(String, bool)>,
    overview: Picture,
    drawn: (u64, [usize; 2]),
    waterfall: Waterfall,
    big: Picture,
    small: [Picture; 8],
    frames: Picture,
    areas: [Rect; 3],
    shot: Option<Shot>,
    test: Test,
    /// The state of the button in a test.
    down: bool,
}

fn now() -> String {
    chrono::Local::now().format("%H:%M:%S").to_string()
}

impl App {
    pub fn new(cc: &eframe::CreationContext, source: Option<Source>, test: Test) -> Self {
        look::apply(&cc.egui_ctx);
        let save = test.shot.is_none();
        let mut a = Self {
            engine: None,
            source: Source::Radio,
            view: View::default(),
            map: Map::default(),
            bands: vec![],
            dips: vec![],
            version: 0,
            plan: None,
            settings: if save { Settings::load() } else { Settings::default() },
            save,
            centre: String::new(),
            number: String::new(),
            together: test.together,
            about: test.about,
            note: None,
            overview: Picture::default(),
            drawn: (u64::MAX, [0, 0]),
            waterfall: Waterfall::new(),
            big: Picture::default(),
            small: Default::default(),
            frames: Picture::default(),
            areas: [Rect::NOTHING; 3],
            shot: None,
            test,
            down: false,
        };
        if let Some(s) = source {
            a.open(s);
        }
        a
    }

    fn open(&mut self, source: Source) {
        // The old engine must release the receiver first.
        self.engine = None;
        self.view = View::default();
        (self.map, self.version) = (Map::default(), 0);
        self.bands.clear();
        self.dips.clear();
        self.drawn.0 = u64::MAX;
        self.waterfall.clear();
        self.note = None;
        self.source = source.clone();
        let e = Engine::start(source, self.settings.ppm, now);
        e.send(Command::Together(self.together));
        if let Some(n) = self.test.tone {
            e.send(Command::Select(n));
        }
        self.engine = Some(e);
    }

    fn send(&self, c: Command) {
        if let Some(e) = &self.engine {
            e.send(c);
        }
    }

    /// Copy the new state of the engine.
    fn take(&mut self) -> Vec<Vec<f32>> {
        let Some(e) = &self.engine else { return vec![] };
        let mut v = e.view();
        let rows = std::mem::take(&mut v.rows);
        if v.version != self.version {
            self.version = v.version;
            self.map = v.map.clone();
            self.bands = self.map.bands();
            self.dips = self.bands.iter().flat_map(|b| self.map.dips(*b)).collect();
        }
        let moved = v.centre != self.view.centre;
        let map = std::mem::take(&mut v.map);
        self.view = v.clone();
        v.map = map;
        drop(v);
        if moved {
            self.centre = format!("{:.3}", self.view.centre / 1e6);
            self.waterfall.clear();
        }
        rows
    }

    fn plan(&self) -> Plan {
        self.plan.unwrap_or_else(|| self.map.plan())
    }

    /// The live band, or the strongest one.
    fn band(&self) -> Option<Band> {
        let mid = (self.view.centre / TONE) as i64;
        self.bands.iter().find(|b| self.view.live && (b.from..=b.to).contains(&mid)).copied().or_else(|| self.map.strongest())
    }

    fn select(&mut self, n: i64) {
        let n = n.clamp(1, map::TONES as i64 - 1);
        self.send(Command::Select(n));
        if self.view.numbers.is_some_and(|b| !(b.from..=b.to).contains(&n)) {
            self.send(Command::Tune(n as f64 * TONE));
        }
    }

    fn say(&mut self, r: Result<String, String>) {
        self.note = Some(match r {
            Ok(t) => (t, true),
            Err(t) => (t, false),
        });
    }

    fn name(&self, end: &str) -> String {
        format!("decvdsl_{:.3}MHz_{}.{end}", self.view.centre / 1e6, chrono::Local::now().format("%Y-%m-%d_%H-%M-%S"))
    }

    fn ask(&self, kind: &str, end: &str) -> Option<PathBuf> {
        rfd::FileDialog::new().set_file_name(self.name(end)).add_filter(kind, &[end]).save_file()
    }

    fn write(&mut self, path: &Path, text: &str) {
        let r = std::fs::write(path, text).map(|()| format!("Saved: {}", path.display())).map_err(|e| format!("{}: {e}", path.display()));
        self.say(r);
    }

    fn report(&self) -> String {
        export::html(&export::Report {
            map: &self.map,
            plan: self.plan(),
            when: &chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
            receiver: &self.view.name,
            ppm: self.view.ppm,
            vectoring: self.view.sync.vectoring,
            events: &self.view.events,
            levels: &self.view.points,
        })
    }

    fn header(&mut self, ui: &mut Ui) {
        let on = self.engine.is_some() && !self.view.ended;
        let radio = matches!(self.source, Source::Radio);
        let live = on && self.view.live;
        ui.horizontal(|ui| {
            ui.label(RichText::new("DecVDSL").color(APP).size(16.0).strong());
            ui.label(RichText::new(env!("CARGO_PKG_VERSION")).color(DIM));
            ui.add_space(4.0);
            if on {
                if ui.button(RichText::new("Stop").color(BAD)).on_hover_text("Stop, and release the receiver").clicked() {
                    self.engine = None;
                    (self.view.ended, self.view.live, self.view.scan) = (true, false, None);
                    self.view.locked = false;
                }
            } else if ui.button(RichText::new("Start").color(GOOD)).on_hover_text("Scan with the RTL-SDR").clicked() {
                self.open(Source::Radio);
            }
            let free = live && self.view.record.is_none();
            if ui.add_enabled(free, egui::Button::new("Scan 0.5-17.7 MHz")).on_hover_text("3 s for each step").clicked() {
                self.send(Command::Scan { fast: false });
            }
            if ui.add_enabled(free, egui::Button::new("Fast scan")).on_hover_text("1 s for each step").clicked() {
                self.send(Command::Scan { fast: true });
            }
            ui.add_enabled_ui(free && radio, |ui| {
                ui.label(RichText::new("Centre MHz").color(DIM));
                let r = ui.add(egui::TextEdit::singleline(&mut self.centre).desired_width(54.0));
                if r.lost_focus()
                    && ui.input(|i| i.key_pressed(Key::Enter))
                    && let Ok(v) = self.centre.trim().parse::<f64>()
                {
                    self.send(Command::Tune(v.clamp(1.1, 17.7) * 1e6));
                }
            });
            ui.add_enabled_ui(live && !self.view.gains.is_empty(), |ui| {
                ui.label(RichText::new("Gain").color(DIM));
                let text = |g: Option<&f32>| g.map_or("-".into(), |g| format!("{g:.1} dB"));
                egui::ComboBox::from_id_salt("gain").width(74.0).selected_text(text(self.view.gains.get(self.view.gain))).show_ui(
                    ui,
                    |ui| {
                        for i in 0..self.view.gains.len() {
                            if ui.selectable_label(i == self.view.gain, text(self.view.gains.get(i))).clicked() {
                                self.send(Command::Gain(i));
                            }
                        }
                    },
                );
            });
            ui.label(RichText::new("ppm").color(DIM));
            let r = ui.add(egui::DragValue::new(&mut self.settings.ppm).speed(0.1).range(-200.0..=200.0).max_decimals(1));
            let r = r.on_hover_text("The clock error of your receiver. Recordings do not use it.");
            if r.drag_stopped() || r.lost_focus() || r.changed() && !r.dragged() && !r.has_focus() {
                self.send(Command::Ppm(self.settings.ppm));
                self.keep();
            }
            self.recording(ui, live);
            if ui.button("Open").on_hover_text("One recording, or all steps of a scan").clicked()
                && let Some(f) = rfd::FileDialog::new().add_filter("I/Q recordings", &["u8", "wav"]).pick_files()
            {
                self.open(Source::Files(f));
            }
            let data = !self.map.is_empty();
            if ui
                .add_enabled(data, egui::Button::new("PNG"))
                .on_hover_text("The window, the map, the constellation and the superframes")
                .clicked()
                && let Some(p) = self.ask("PNG", "png")
            {
                self.shot = Some(Shot::Parts(p));
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
            }
            if ui.add_enabled(data, egui::Button::new("CSV")).on_hover_text("The tone table").clicked()
                && let Some(p) = self.ask("CSV", "csv")
            {
                self.write(&p, &self.map.csv());
            }
            if ui.add_enabled(data, egui::Button::new("Report")).on_hover_text("One HTML page").clicked()
                && let Some(p) = self.ask("HTML", "html")
            {
                self.write(&p, &self.report());
            }
            if ui.button("About").clicked() {
                self.about = !self.about;
            }
            self.lamp(ui);
        });
    }

    fn keep(&self) {
        if self.save {
            self.settings.save();
        }
    }

    fn recording(&mut self, ui: &mut Ui, live: bool) {
        if let Some((_, bytes)) = &self.view.record {
            let text = format!("Stop recording  {:.0} MB", *bytes as f64 / 1e6);
            if ui.button(RichText::new(text).color(BAD)).clicked() {
                self.send(Command::StopRecord);
            }
            return;
        }
        ui.add_enabled_ui(live && matches!(self.source, Source::Radio), |ui| {
            ui.menu_button("Record", |ui| {
                let old = self.settings;
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.settings.wav, false, ".u8, 8 bit");
                    ui.selectable_value(&mut self.settings.wav, true, "WAV, 16 bit");
                });
                ui.horizontal(|ui| {
                    ui.label("Largest size");
                    ui.add(egui::DragValue::new(&mut self.settings.limit).range(10..=4000).suffix(" MB"));
                });
                let each = self.view.rate * if self.settings.wav { 4.0 } else { 2.0 } / 1e6;
                let minutes = f64::from(self.settings.limit) / each / 60.0;
                ui.label(RichText::new(format!("{:.0} MB each minute, {minutes:.1} minutes", each * 60.0)).color(DIM));
                if self.settings != old {
                    self.keep();
                }
                if ui.button("Select the file and start").clicked() {
                    ui.close();
                    let end = if self.settings.wav { "wav" } else { "u8" };
                    if let Some(p) = self.ask("I/Q recording", end) {
                        self.send(Command::Record(p, u64::from(self.settings.limit) * 1_000_000));
                    }
                }
            });
        });
    }

    /// The state at the right end of the top line.
    fn lamp(&self, ui: &mut Ui) {
        let v = &self.view;
        let (text, c) = match () {
            () if v.error.is_some() => ("ERROR".into(), BAD),
            () if self.engine.is_none() || v.ended => ("STOPPED".into(), DIM),
            () if v.scan.is_some() => (format!("SCAN {} / {}", v.scan.unwrap().0, v.scan.unwrap().1), WARN),
            () if v.overload => ("OVERLOAD".into(), BAD),
            () if v.proved => ("VDSL2 LOCK".into(), GOOD),
            () if v.locked => ("CLOCK ONLY".into(), WARN),
            () => ("NO VDSL2".into(), DIM),
        };
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(132.0, 22.0), Sense::hover());
            let p = ui.painter();
            p.rect(r, 1.0, c.gamma_multiply(0.18), Stroke::new(1.0, c), egui::StrokeKind::Inside);
            p.text(r.center(), Align2::CENTER_CENTER, text, font(13.0), c);
            let note =
                v.error.as_ref().map(|e| (e.clone(), false)).or_else(|| self.note.clone()).or_else(|| v.note.clone().map(|n| (n, true)));
            let (text, c) = match note {
                Some((t, good)) => (t, if good { TEXT } else { BAD }),
                None => (v.name.clone(), DIM),
            };
            ui.add(egui::Label::new(RichText::new(text).color(c)).truncate());
        });
    }

    /// A click in a plot with a frequency axis.
    fn pick(&mut self, ui: &Ui, id: &str, a: &Axes) {
        let r = ui.interact(a.area, ui.id().with(id), Sense::click());
        let Some(at) = r.hover_pos() else { return };
        let n = (a.value(at.x) * 1e6 / TONE).round() as i64;
        if r.clicked() {
            self.select(n);
        }
        if let Some(t) = self.map.get(n) {
            let mut s = format!("tone {n}   {:.2} kHz\n{}   {:.1} dB", t.mhz() * 1e3, t.kind.word(), t.level);
            if let Some(v) = t.snr {
                s += &format!("   SNR {v:.1} dB");
            }
            if let Some(b) = bands::at(t.mhz() * 1e3) {
                s += &format!("\n{}", b.names()[0]);
            }
            if t.disturbed {
                s += "\ndisturbed";
            }
            r.on_hover_text(s);
        }
    }

    fn overview(&mut self, ui: &mut Ui, r: Rect) {
        let scan = self.view.scan_time.map(|s| format!("scan {s:.0} s   ")).unwrap_or_default();
        let w = well(ui.painter(), r, "ALL BANDS  0.5 to 17.7 MHz", &format!("{scan}level, dB"), DIM);
        // The plan is a small list in the title line.
        let at = Rect::from_min_size(pos2(r.left() + 230.0, r.top() - 3.0), vec2(190.0, TITLE + 2.0));
        let auto = self.map.plan();
        ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
            ui.spacing_mut().interact_size.y = 16.0;
            let text = self.plan.map_or(format!("plan {} (automatic)", auto.name()), |p| format!("plan {}", p.name()));
            egui::ComboBox::from_id_salt("plan").width(170.0).selected_text(RichText::new(text).size(11.0)).show_ui(ui, |ui| {
                ui.selectable_value(&mut self.plan, None, "automatic");
                ui.selectable_value(&mut self.plan, Some(Plan::P998), "998");
                ui.selectable_value(&mut self.plan, Some(Plan::P997), "997");
            });
        });
        let (low, high) = range(self.map.iter().map(|t| t.level), 0.002, 0.9995);
        let a = Axes::new(w, true, (0.5, 17.7), (low, high));
        a.grid(ui.painter(), 1.0, 20.0, |v| format!("{v:.0}"));
        let p = ui.painter_at(w);
        for (name, from, to, up) in self.plan().bands() {
            let b = Rect::from_min_max(pos2(a.px(from.max(0.5)) + 1.0, a.area.top()), pos2(a.px(to) - 1.0, a.area.top() + 13.0));
            p.rect_filled(b, 0.0, if up { Color32::from_rgb(58, 44, 20) } else { Color32::from_rgb(28, 40, 58) });
            let long = format!("{name} {}", if up { "upstream" } else { "downstream" });
            p.text(b.center(), Align2::CENTER_CENTER, if b.width() > 100.0 { &long } else { name }, font(10.0), TEXT);
        }
        // One column of pixels: from the lowest to the highest tone in it.
        let (area, size) = snap(ui.ctx(), Rect::from_min_max(a.area.min + vec2(0.0, 14.0), a.area.max));
        if self.drawn != (self.version, size) {
            self.drawn = (self.version, size);
            let [w, h] = size;
            let mut image = ColorImage::filled(size, Color32::TRANSPARENT);
            let mut columns: Vec<Option<(f32, f32, bool)>> = vec![None; w];
            for t in self.map.iter() {
                let x = (t.mhz() - 0.5) / 17.2 * w as f64;
                if (0.0..w as f64).contains(&x) {
                    let c = columns[x as usize].get_or_insert((t.level, t.level, self.map.signal(&self.bands, t.mhz())));
                    (c.0, c.1) = (c.0.min(t.level), c.1.max(t.level));
                }
            }
            let y = |v: f32| ((1.0 - ((v - low) / (high - low)).clamp(0.0, 1.0)) * (h - 1) as f32) as usize;
            let mut last: Option<(usize, usize)> = None;
            for (x, c) in columns.iter().enumerate() {
                let Some((lo, hi, vdsl)) = *c else { continue };
                let (mut top, mut end) = (y(hi), y(lo));
                // Join the columns, so that a steep edge has no holes.
                if let Some((t, e)) = last {
                    top = top.min(e);
                    end = end.max(t);
                }
                last = Some((y(hi), y(lo)));
                for v in top..=end {
                    image.pixels[v * w + x] = if vdsl { HEAD } else { TRACE };
                }
            }
            self.overview.set(ui, image);
        }
        self.overview.draw(ui, area);
        if let Some(b) = self.view.numbers.filter(|_| self.view.live) {
            let b = Rect::from_min_max(pos2(a.px(map::mhz(b.from)), a.area.top() + 14.0), pos2(a.px(map::mhz(b.to)), a.area.bottom()));
            p.rect_stroke(b, 0.0, Stroke::new(1.0, GOOD), egui::StrokeKind::Inside);
            p.text(b.right_top() + vec2(4.0, 1.0), Align2::LEFT_TOP, "live", font(10.0), GOOD);
        }
        let hit = ui.interact(a.area, ui.id().with("overview"), Sense::click());
        if let Some(at) = hit.hover_pos() {
            let v = a.value(at.x);
            if hit.clicked() && self.view.live && self.view.record.is_none() {
                self.send(Command::Tune(v.clamp(1.4, 16.8) * 1e6));
            }
            hit.on_hover_text(format!("{v:.2} MHz\nClick to move the live band"));
        }
    }

    /// The frequencies of the three plots.
    fn span(&self) -> (f64, f64) {
        match self.view.numbers {
            Some(b) => (map::mhz(b.from - 1), map::mhz(b.to + 1)),
            None => (10.0, 11.8),
        }
    }

    fn tones(&mut self, ui: &mut Ui, r: Rect) {
        let p = ui.painter().clone();
        let w = well(&p, r, "TONE MAP  level, dB", "", DIM);
        self.areas[0] = r;
        // The numbers of all tones of the band, not only of the live part.
        let mut x = r.right();
        if let Some(b) = self.band() {
            for k in Kind::ALL {
                let n = self.map.count(b, k);
                if n > 0 || matches!(k, Kind::Bpsk | Kind::Qpsk | Kind::Qam16) {
                    let g = p.text(pos2(x, r.top()), Align2::RIGHT_TOP, format!("{} {n}", k.word()), font(11.0), look::kind(k));
                    x = g.left() - 14.0;
                }
            }
        }
        let span = self.span();
        let part = Band { from: (span.0 * 1e6 / TONE) as i64, to: (span.1 * 1e6 / TONE) as i64 };
        let (low, high) = range(self.map.within(part).map(|t| t.level), 0.0, 1.0);
        let a = Axes::new(w, true, span, (low, high + 4.0));
        a.grid(&p, 0.25, if high - low > 35.0 { 10.0 } else { 5.0 }, |v| format!("{v:.2}"));
        let p = ui.painter_at(w);
        for b in bands::BANDS.iter().filter(|b| b.to / 1e3 > span.0 && b.from / 1e3 < span.1) {
            let b_ = Rect::from_x_y_ranges(
                a.px((b.from / 1e3).max(span.0))..=a.px((b.to / 1e3).min(span.1)),
                a.area.top()..=a.area.top() + 12.0,
            );
            p.rect_filled(b_, 0.0, Color32::from_rgb(44, 34, 50));
            // The longest name that has room.
            let name = b.names().into_iter().find(|n| n.len() as f32 * 6.1 < b_.width()).unwrap_or_default();
            p.text(b_.center(), Align2::CENTER_CENTER, name, font(10.0), Color32::from_rgb(200, 170, 220));
        }
        let size = (a.area.width() / 420.0).clamp(1.5, 3.0);
        for t in self.map.within(part) {
            let at = pos2(a.px(t.mhz()), a.py(t.level));
            // Out of a VDSL2 band, "unclear" is only the edge of the noise.
            let inside = self.bands.iter().any(|b| (b.from..=b.to).contains(&t.number));
            let c = look::kind(if inside { t.kind } else { Kind::Off });
            p.rect_filled(Rect::from_center_size(at, vec2(size, size)), 0.0, c);
            if t.disturbed && inside {
                let y = at.y - 6.0;
                p.add(egui::Shape::convex_polygon(
                    vec![pos2(at.x - 4.0, y - 6.0), pos2(at.x + 4.0, y - 6.0), pos2(at.x, y)],
                    BAD,
                    Stroke::NONE,
                ));
            }
        }
        for d in &self.dips {
            if (span.0..span.1).contains(&d.mhz) {
                let near = self.map.iter().filter(|t| (t.mhz() - d.mhz).abs() < d.width / 2.0).map(|t| t.level).fold(f32::MAX, f32::min);
                let text = format!("dip {:.2} MHz\n-{:.0} dB, {:.2} MHz wide", d.mhz, d.depth, d.width);
                let g = p.layout(text, font(11.0), WARN, 300.0);
                let x = (a.px(d.mhz) - g.size().x / 2.0).clamp(a.area.left() + 2.0, a.area.right() - g.size().x - 2.0);
                // The space above a dip is free.
                let y = (a.py(near) - g.size().y - 26.0).max(a.area.top() + 28.0);
                p.rect_filled(Rect::from_min_size(pos2(x, y), g.size()).expand(2.0), 0.0, WELL);
                p.galley(pos2(x, y), g, WARN);
            }
        }
        let f = self.view.selected.number as f64 * TONE / 1e6;
        if self.view.live {
            a.cursor(&p, f);
            p.text(pos2(a.px(f) + 4.0, a.area.top() + 14.0), Align2::LEFT_TOP, self.view.selected.number.to_string(), font(11.0), GOOD);
        }
        self.pick(ui, "tones", &a);
    }

    fn snr(&mut self, ui: &mut Ui, r: Rect) {
        let w = well(ui.painter(), r, "SYMBOL SNR, dB", "", DIM);
        let span = self.span();
        let part = Band { from: (span.0 * 1e6 / TONE) as i64, to: (span.1 * 1e6 / TONE) as i64 };
        let top = self.map.within(part).filter_map(|t| t.snr).fold(18.0, f32::max);
        let a = Axes::new(w, true, span, (0.0, top + 2.0));
        a.grid(ui.painter(), 0.25, if top > 30.0 { 10.0 } else { 5.0 }, |v| format!("{v:.2}"));
        let p = ui.painter_at(w);
        for t in self.map.within(part) {
            if let Some(v) = t.snr {
                p.rect_filled(Rect::from_center_size(pos2(a.px(t.mhz()), a.py(v)), vec2(2.0, 2.0)), 0.0, GOOD);
            }
        }
        if self.view.live {
            a.cursor(&p, self.view.selected.number as f64 * TONE / 1e6);
        }
        self.pick(ui, "snr", &a);
    }

    fn falls(&mut self, ui: &mut Ui, r: Rect, rows: Vec<Vec<f32>>) {
        let w = well(ui.painter(), r, "WATERFALL  live band", "", DIM);
        let span = self.span();
        // The same axis as the two plots above.
        let area = Rect::from_min_max(w.min + vec2(LEFT, 1.0), w.max - vec2(5.0, 1.0));
        let a = Axes { area, x: span, y: (0.0, 1.0) };
        if self.view.rate > 0.0 {
            let part = |mhz: f64| (mhz * 1e6 - self.view.centre) / self.view.rate + 0.5;
            self.waterfall.show(ui, area, (part(span.0), part(span.1)), rows);
        }
        self.pick(ui, "falls", &a);
    }

    fn levels(&mut self, ui: &mut Ui, r: Rect) {
        let w = well(ui.painter(), r, "LEVEL AND SNR  one point each 10 s", "", DIM);
        let at = Rect::from_min_max(pos2(r.right() - 70.0, r.top() - 3.0), pos2(r.right(), r.top() + TITLE - 2.0));
        let points = std::mem::take(&mut self.view.points);
        ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
            ui.spacing_mut().interact_size.y = 15.0;
            ui.spacing_mut().button_padding.y = 0.0;
            if ui.add_enabled(!points.is_empty(), egui::Button::new(RichText::new("Save CSV").size(11.0))).clicked()
                && let Some(p) = self.ask("CSV", "csv")
            {
                self.write(&p, &output::levels(&points));
            }
        });
        let span = points.first().map_or(600.0, |p| self.view.seconds - p.seconds).max(600.0) / 60.0;
        let (low, high) = range(points.iter().map(|p| p.level), 0.0, 1.0);
        // The right side has the scale of the SNR.
        let inner = Rect::from_min_max(w.min, w.max - vec2(24.0, 0.0));
        let a = Axes::new(inner, true, (-span, 0.0), (low, high));
        a.grid(ui.painter(), plots::step(span, 5.0), 10.0, |v| format!("{:.0} min", v + 0.0));
        let s = Axes { y: (0.0, 30.0), ..a };
        let p = ui.painter_at(w);
        for v in [0.0, 10.0, 20.0] {
            p.text(pos2(a.area.right() + 4.0, s.py(v)), Align2::LEFT_CENTER, format!("{v:.0}"), font(10.0), GOOD);
        }
        let x = |t: f64| a.px((t - self.view.seconds) / 60.0);
        plots::trace(&p, points.iter().map(|v| (pos2(x(v.seconds), a.py(v.level)), v.gap)), LEVEL);
        plots::trace(&p, points.iter().map(|v| (pos2(x(v.seconds), s.py(v.snr)), v.gap)), GOOD);
        if let Some(v) = points.last() {
            p.text(a.area.left_top() + vec2(4.0, 1.0), Align2::LEFT_TOP, format!("level {:.1} dB", v.level), font(10.0), LEVEL);
            p.text(a.area.left_top() + vec2(100.0, 1.0), Align2::LEFT_TOP, format!("SNR {:.1} dB", v.snr), font(10.0), GOOD);
        }
        self.view.points = points;
    }

    fn line(&mut self, ui: &mut Ui, r: Rect) {
        let v = &self.view;
        let w = well(ui.painter(), r, "LINE", "gross: before error correction, this band only", DIM);
        let dash = || "-".to_string();
        let on = |b: bool| if b { TEXT } else { DIM };
        let baud = v.clocks.first().map(|c| c.baud);
        let ppm = v.ppm.map(|p| format!("{p:+.1} ppm (incl. SDR)"));
        let band = self.band();
        let clocks: Vec<String> = v.clocks.iter().map(|c| format!("{:.2}", c.baud)).collect();
        let several = v.clocks.len() > 1;
        let sync = match () {
            () if v.proved => (format!("each {FRAME}, {:.0} sigma", v.sync.sigma), GOOD),
            () if v.locked => ("not found".into(), WARN),
            () => (dash(), DIM),
        };
        let items = [
            ("Symbol rate", baud.map_or(dash(), |b| format!("{b:.2} Bd")), on(baud.is_some())),
            ("Clock", ppm.unwrap_or(dash()), on(v.ppm.is_some())),
            ("Guard time", if v.locked { format!("{:.1} us", (1.0 / BAUD - 1.0 / TONE) * 1e6) } else { dash() }, on(v.locked)),
            ("Band", band.map_or(dash(), |b| format!("{:.3}-{:.3} MHz", map::mhz(b.from), map::mhz(b.to))), on(band.is_some())),
            ("Tones", band.map_or(dash(), |b| format!("{}-{}", b.from, b.to)), on(band.is_some())),
            ("Gross rate", band.map_or(dash(), |b| format!("{:.2} Mbit/s", self.map.gross(b))), TRACE),
            ("Sync symbol", sync.0, sync.1),
            (
                "Flag tones",
                if v.proved { format!("{} changes", v.sync.changes) } else { dash() },
                if v.sync.changes > 0 { WARN } else { on(v.proved) },
            ),
            ("Vectoring", if v.proved { if v.sync.vectoring { "yes, G.993.5" } else { "not seen" }.into() } else { dash() }, on(v.proved)),
            (
                "Lines",
                if several { format!("{}: {} Bd", clocks.len(), clocks.join(", ")) } else { clocks.len().to_string() },
                if several { WARN } else { on(!clocks.is_empty()) },
            ),
        ];
        plots::list(ui, w, &items, 2);
    }

    fn events(&self, ui: &mut Ui, r: Rect) {
        let w = well(ui.painter(), r, "EVENTS  modulation changes", "", DIM);
        let p = ui.painter_at(w);
        let rows = ((w.height() - 8.0) / 17.0) as usize;
        if self.view.events.is_empty() {
            p.text(w.min + vec2(8.0, 6.0), Align2::LEFT_TOP, "no change", font(12.0), DIM);
        }
        for (i, e) in self.view.events.iter().rev().take(rows).enumerate() {
            let y = w.top() + 6.0 + i as f32 * 17.0;
            p.text(pos2(w.left() + 8.0, y), Align2::LEFT_TOP, &e.clock, font(12.0), DIM);
            p.text(pos2(w.left() + 76.0, y), Align2::LEFT_TOP, e.text(), font(12.0), look::kind(e.after));
        }
    }

    fn constellation(&mut self, ui: &mut Ui, r: Rect) {
        let v = &self.view.selected;
        let (kind, snr, number) = (v.kind, v.snr, v.number);
        let right = format!("{}{}", kind.word(), snr.map(|s| format!("  {s:.1} dB")).unwrap_or_default());
        let w = well(ui.painter(), r, "TONE", if self.view.live { &right } else { "" }, look::kind(kind));
        self.areas[1] = r;
        let at = Rect::from_min_size(r.min + vec2(36.0, -4.0), vec2(200.0, TITLE + 3.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().interact_size.y = 16.0;
                let edit = ui.add(egui::TextEdit::singleline(&mut self.number).desired_width(40.0).margin(vec2(3.0, 1.0)));
                if edit.lost_focus()
                    && ui.input(|i| i.key_pressed(Key::Enter))
                    && let Ok(n) = self.number.trim().parse()
                {
                    self.select(n);
                } else if !edit.has_focus() {
                    self.number = if self.view.live { number.to_string() } else { String::new() };
                }
                edit.on_hover_text("Type a number, or use the left and right arrow keys");
                if self.view.live {
                    ui.label(RichText::new(format!("{:.2} kHz", number as f64 * TONE / 1e3)).color(HEAD));
                }
            });
        });
        let points = self.view.together.as_deref().unwrap_or(&self.view.selected.points);
        draw(ui, w, points, look::kind(kind), &mut self.big);
        let at = Rect::from_min_size(pos2(w.left() + 6.0, w.bottom() - 28.0), vec2(260.0, 24.0));
        let old = self.together;
        ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.together, false, "One tone");
                ui.selectable_value(&mut self.together, true, format!("All {}", if kind.named() { kind.word() } else { "tones" }));
            });
        });
        if self.together != old {
            self.send(Command::Together(self.together));
        }
    }

    fn eight(&mut self, ui: &mut Ui, r: Rect, side: f32, gap: f32) {
        let small = std::mem::take(&mut self.view.small);
        let empty = Symbols::default();
        for i in 0..8 {
            let s = small.get(i).unwrap_or(&empty);
            let at = r.min + vec2((i % 4) as f32 * (side + gap), (i / 4) as f32 * (side + gap + 13.0));
            let b = Rect::from_min_size(at + vec2(0.0, 13.0), vec2(side, side));
            let chosen = s.number == self.view.selected.number && s.number > 0;
            if s.number > 0 {
                ui.painter().text(at, Align2::LEFT_TOP, s.number.to_string(), font(10.0), if chosen { GOOD } else { DIM });
                let snr = s.snr.map(|v| format!("{v:.1}")).unwrap_or_default();
                ui.painter().text(at + vec2(side, 0.0), Align2::RIGHT_TOP, snr, font(10.0), DIM);
            }
            ui.painter().rect_filled(b, 0.0, WELL);
            draw(ui, b, &s.points, look::kind(s.kind), &mut self.small[i]);
            ui.painter().rect_stroke(b, 0.0, Stroke::new(1.0, if chosen { GOOD } else { LINE }), egui::StrokeKind::Inside);
            if ui.interact(b, ui.id().with(("small", i)), Sense::click()).clicked() && s.number > 0 {
                self.select(s.number);
            }
        }
        self.view.small = small;
    }

    fn superframe(&mut self, ui: &mut Ui, r: Rect) {
        let (lock, c) = if self.view.proved { (format!("sync symbol {}  LOCK", self.view.sync.place), GOOD) } else { (String::new(), DIM) };
        let title = if self.view.live { format!("SUPERFRAME  tone {}", self.view.selected.number) } else { "SUPERFRAME".into() };
        let w = well(ui.painter(), r, &title, &lock, c);
        self.areas[2] = r;
        if self.view.frames.is_empty() {
            return;
        }
        let (area, [pw, ph]) = snap(ui.ctx(), w.shrink(1.0));
        const STATES: [Color32; 4] = [
            Color32::from_rgb(40, 70, 120),
            Color32::from_rgb(111, 182, 255),
            Color32::from_rgb(150, 60, 40),
            Color32::from_rgb(255, 176, 40),
        ];
        // Each symbol has the same number of full pixels.
        let across = (pw / FRAME).max(1);
        let down = (ph / decvdsl_core::live::FRAMES).max(2);
        let left = pw.saturating_sub(across * FRAME) / 2;
        let show = (ph / down).min(self.view.frames.len());
        let first = self.view.frames.len() - show;
        let mut image = ColorImage::filled([pw, ph], WELL);
        for y in 0..show * down {
            let row = &self.view.frames[first + y / down];
            for x in 0..(across * FRAME).min(pw) {
                image.pixels[y * pw + left + x] = STATES[row[x / across] as usize];
            }
        }
        self.frames.show(ui, area, image);
        if self.view.proved {
            let k = ui.ctx().pixels_per_point();
            let x = area.left() + (left + self.view.sync.place * across) as f32 / k;
            let p = ui.painter_at(w);
            for x in [x - 1.0, x + across as f32 / k + 1.0] {
                p.line_segment([pos2(x, area.top()), pos2(x, area.top() + (show * down) as f32 / k)], Stroke::new(1.0, GOOD));
            }
        }
    }

    fn body(&mut self, ui: &mut Ui, rows: Vec<Vec<f32>>) {
        let full = ui.max_rect().shrink(8.0);
        let gap = 8.0;
        // The right column: a square constellation, two rows of small ones, the superframes.
        let (w, h) = (full.width(), full.height());
        let mut side = (w * 0.276).min(620.0);
        let small = |side: f32| (side - 3.0 * gap) / 4.0;
        let need = |side: f32| TITLE + side + gap + 2.0 * (small(side) + 13.0) + 2.0 * gap + TITLE + 110.0;
        while need(side) > h && side > 200.0 {
            side -= 4.0;
        }
        let x = full.right() - side;
        self.constellation(ui, Rect::from_min_size(pos2(x, full.top()), vec2(side, side + TITLE)));
        let y = full.top() + TITLE + side + gap;
        let s = small(side);
        self.eight(ui, Rect::from_min_size(pos2(x, y), vec2(side, 0.0)), s, gap);
        let y = y + 2.0 * (s + 13.0 + gap);
        self.superframe(ui, Rect::from_min_max(pos2(x, y), full.max));

        let right = x - gap;
        let row = |y: &mut f32, high: f32| {
            let r = Rect::from_min_max(pos2(full.left(), *y), pos2(right, *y + high));
            *y += high + gap;
            r
        };
        let mut y = full.top();
        let free = h - 4.0 * gap;
        let r = row(&mut y, free * 0.14);
        self.overview(ui, r);
        let r = row(&mut y, free * 0.30);
        self.tones(ui, r);
        let r = row(&mut y, free * 0.14);
        self.snr(ui, r);
        let r = row(&mut y, free * 0.24);
        self.falls(ui, r, rows);
        let r = Rect::from_min_max(pos2(full.left(), y), pos2(right, full.bottom()));
        let wide = r.width() - 2.0 * gap;
        let cut = [0.0, wide * 0.34, wide * 0.34 + gap + (wide * 0.40).max(430.0)];
        let part = |i: usize| {
            let from = r.left() + cut[i] + if i > 0 { gap } else { 0.0 };
            Rect::from_min_max(pos2(from, r.top()), pos2(cut.get(i + 1).map_or(r.right(), |c| r.left() + c), r.bottom()))
        };
        self.levels(ui, part(0));
        self.line(ui, part(1));
        self.events(ui, part(2));
    }

    fn about_window(&mut self, ctx: &egui::Context) {
        let frame = egui::Frame::new().fill(PANEL).stroke(Stroke::new(1.0, LINE)).inner_margin(12.0);
        egui::Window::new("About DecVDSL")
            .open(&mut self.about)
            .frame(frame)
            .resizable(false)
            .collapsible(false)
            .default_pos([420.0, 160.0])
            .show(ctx, |ui| {
                ui.set_width(440.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("DecVDSL").color(APP).size(18.0).strong());
                    ui.label(RichText::new(env!("CARGO_PKG_VERSION")).color(DIM));
                });
                ui.label("Measures the VDSL2 signal that leaks from a telephone line. It does not decode traffic.");
                ui.label(RichText::new("Made by CasualArclamp. Licence: GPL-3.0-or-later.").color(DIM));
                for (head, text, link) in [
                    ("GITHUB", "github.com/CasualArclamp", "https://github.com/CasualArclamp"),
                    ("DONATE", "paypal.me/Arclamp", "https://www.paypal.me/Arclamp"),
                ] {
                    ui.add_space(8.0);
                    ui.label(RichText::new(head).color(HEAD).strong());
                    ui.hyperlink_to(text, link).on_hover_text(link);
                }
            });
    }

    fn keys(&mut self, ctx: &egui::Context) {
        if !self.view.live || ctx.egui_wants_keyboard_input() {
            return;
        }
        let d = ctx.input(|i| {
            let n = |k| i.num_presses(k) as i64;
            (n(Key::ArrowRight) - n(Key::ArrowLeft)) * if i.modifiers.shift { 10 } else { 1 }
        });
        if let Some(b) = self.view.numbers.filter(|_| d != 0) {
            let n = (self.view.selected.number + d).clamp(b.from, b.to);
            self.view.selected.number = n;
            self.send(Command::Select(n));
        }
    }

    fn pictures(&mut self, ctx: &egui::Context) {
        if self.shot.is_none() && self.test.shot.is_some() && ctx.input(|i| i.time) > self.test.after {
            self.shot = self.test.shot.take().map(if self.test.parts { Shot::Parts } else { Shot::Window });
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        let image = ctx.input(|i| {
            i.events.iter().find_map(|e| if let egui::Event::Screenshot { image, .. } = e { Some(image.clone()) } else { None })
        });
        let Some(image) = image else { return };
        match self.shot.take() {
            Some(Shot::Window(p)) => {
                let _ = output::png(&p, &image);
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Some(Shot::Parts(p)) => {
                let k = ctx.pixels_per_point();
                let named = |s: &str| p.with_file_name(format!("{}_{s}.png", p.file_stem().unwrap_or_default().to_string_lossy()));
                let r = output::png(&p, &image)
                    .and_then(|()| output::png(&named("map"), &output::part(&image, self.areas[0], k)))
                    .and_then(|()| output::png(&named("constellation"), &output::part(&image, self.areas[1], k)))
                    .and_then(|()| output::png(&named("superframe"), &output::part(&image, self.areas[2], k)));
                self.say(r.map(|()| format!("Saved: {} and three parts", p.display())));
            }
            None => {}
        }
    }
}

/// Limits for a plot: full steps of 5 dB.
fn range(v: impl Iterator<Item = f32>, low: f32, high: f32) -> (f32, f32) {
    let mut v: Vec<f32> = v.filter(|v| v.is_finite()).collect();
    if v.is_empty() {
        return (-60.0, -20.0);
    }
    v.sort_by(f32::total_cmp);
    let at = |q: f32| v[((v.len() - 1) as f32 * q) as usize];
    let (a, b) = ((at(low) / 5.0).floor() * 5.0, (at(high) / 5.0).ceil() * 5.0);
    if b - a < 20.0 { ((a + b) / 2.0 - 10.0, (a + b) / 2.0 + 10.0) } else { (a, b) }
}

/// The symbols, drawn 1:1 on the pixels of the screen.
fn draw(ui: &Ui, r: Rect, points: &[C32], c: Color32, picture: &mut Picture) {
    let (area, size) = snap(ui.ctx(), r.shrink(1.0));
    let mut d = Dots::new(size);
    d.vline(size[0] / 2, AXIS);
    d.hline(size[1] / 2, AXIS);
    let k = size[0].min(size[1]) as f32 / 2.0 / 1.9;
    for v in points {
        d.dot(size[0] as f32 / 2.0 + v.re * k, size[1] as f32 / 2.0 - v.im * k);
    }
    picture.show(ui, area, d.finish(c));
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _: &egui::Context, raw: &mut egui::RawInput) {
        // The pointer goes to the place, then the button goes down and up.
        let t = (raw.time.unwrap_or(0.0) - 12.0) * 4.0;
        let Some(&pos) = self.test.clicks.get((t / 4.0).max(0.0) as usize).filter(|_| t >= 0.0) else { return };
        raw.events.push(egui::Event::PointerMoved(pos));
        let down = (1.0..2.0).contains(&(t % 4.0));
        if down != self.down {
            self.down = down;
            let button = egui::PointerButton::Primary;
            raw.events.push(egui::Event::PointerButton { pos, button, pressed: down, modifiers: egui::Modifiers::NONE });
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // 60 pictures a second. egui takes one frame (16.7 ms) off this time, and the rest ends a
        // little before the next refresh. With no signal, some pictures a second are sufficient.
        let still = !self.view.live && self.test.shot.is_none();
        ctx.request_repaint_after(std::time::Duration::from_micros(if still { 100_000 } else { 31_100 }));
        let rows = self.take();
        self.keys(&ctx);
        if self.about {
            self.about_window(&ctx);
        }
        egui::Panel::top("head")
            .frame(egui::Frame::new().fill(BAR).inner_margin(egui::Margin::symmetric(8, 6)))
            .show(ui, |ui| self.header(ui));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(PANEL)).show(ui, |ui| self.body(ui, rows));
        self.pictures(&ctx);
    }
}
