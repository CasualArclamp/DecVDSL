// made by CasualArclamp
//! The settings: a small text file in the folder of the user.

use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Settings {
    pub ppm: f64,
    /// The largest size of a recording, MB.
    pub limit: u32,
    pub wav: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self { ppm: 0.0, limit: 1000, wav: false }
    }
}

fn file() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("DecVDSL").join("settings.txt"))
}

impl Settings {
    pub fn load() -> Self {
        file().and_then(|f| std::fs::read_to_string(f).ok()).map(|t| Self::parse(&t)).unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(f) = file() else { return };
        let _ = f.parent().map(std::fs::create_dir_all);
        let _ = std::fs::write(f, self.text());
    }

    fn parse(t: &str) -> Self {
        let mut s = Self::default();
        for (k, v) in t.lines().filter_map(|l| l.split_once('=')) {
            match k {
                "ppm" => s.ppm = v.parse().ok().filter(|v: &f64| v.abs() <= 200.0).unwrap_or(s.ppm),
                "limit" => s.limit = v.parse().unwrap_or(s.limit),
                "wav" => s.wav = v == "true",
                _ => {}
            }
        }
        s
    }

    fn text(&self) -> String {
        format!("ppm={}\nlimit={}\nwav={}\n", self.ppm, self.limit, self.wav)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_settings_come_back() {
        let s = Settings { ppm: -21.5, limit: 250, wav: true };
        assert_eq!(Settings::parse(&s.text()), s);
        assert_eq!(Settings::parse("ppm=x\nother=1"), Settings::default());
    }
}
