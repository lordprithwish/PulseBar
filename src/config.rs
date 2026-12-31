//! Settings, stored as `key=value` lines, and the actions that change them.
use std::{fs, io, path::PathBuf};

pub const STATS: [(&str, &str); 5] = [
    ("cpu", "CPU"),
    ("ram", "RAM"),
    ("swap", "Swap / page file"),
    ("disk", "Disk read + write"),
    ("free", "Free space"),
];
pub const CORNERS: [(&str, &str); 4] = [
    ("top-left", "Top left"),
    ("top-right", "Top right"),
    ("bottom-right", "Bottom right"),
    ("bottom-left", "Bottom left"),
];
pub const OPACITIES: [u8; 5] = [0, 25, 50, 70, 90];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Corner(usize),
    Custom(i32, i32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub place: Place,
    /// Background opacity in percent; text and bars always stay solid.
    pub opacity: u8,
    pub locked: bool,
    pub show: [bool; 5],
    pub scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    ToggleLock,
    Corner(usize),
    NextCorner,
    Opacity(u8),
    ToggleStat(usize),
    ToggleAutostart,
    Quit,
}

impl Default for Config {
    fn default() -> Self {
        Config { place: Place::Corner(1), opacity: 70, locked: true, show: [true; 5], scale: 1.0 }
    }
}

impl Config {
    pub fn path() -> PathBuf {
        let var = |k| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
        let dir = if cfg!(windows) {
            var("APPDATA")
        } else {
            var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|h| h.join(".config")))
        };
        dir.unwrap_or_default().join("pulsebar.conf")
    }

    pub fn load() -> Self {
        fs::read_to_string(Self::path()).map(|s| Self::parse(&s)).unwrap_or_default()
    }

    pub fn save(&self) -> io::Result<()> {
        let path = Self::path();
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::write(path, self.to_text())
    }

    /// Unknown keys and bad values fall back to the defaults.
    pub fn parse(text: &str) -> Self {
        let mut c = Config::default();
        for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
            let (k, v) = (k.trim(), v.trim());
            match k {
                "place" => {
                    if let Some(i) = CORNERS.iter().position(|x| x.0 == v) {
                        c.place = Place::Corner(i);
                    } else if let Some((x, y)) = v.split_once(',') {
                        if let (Ok(x), Ok(y)) = (x.trim().parse(), y.trim().parse()) {
                            c.place = Place::Custom(x, y);
                        }
                    }
                }
                "opacity" => c.opacity = v.parse().map_or(c.opacity, |o: u8| o.min(100)),
                "locked" => c.locked = v != "false",
                "scale" => {
                    if let Some(s) = v.parse::<f32>().ok().filter(|s| s.is_finite()) {
                        c.scale = s.clamp(0.5, 4.0);
                    }
                }
                _ => {
                    if let Some(i) = STATS.iter().position(|s| s.0 == k) {
                        c.show[i] = v != "false";
                    }
                }
            }
        }
        if !c.show.contains(&true) {
            c.show = [true; 5];
        }
        c
    }

    pub fn to_text(&self) -> String {
        let place = match self.place {
            Place::Corner(i) => CORNERS[i].0.to_string(),
            Place::Custom(x, y) => format!("{x},{y}"),
        };
        let mut s = format!(
            "place={place}\nopacity={}\nlocked={}\nscale={}\n",
            self.opacity, self.locked, self.scale
        );
        for (stat, on) in STATS.iter().zip(self.show) {
            s += &format!("{}={on}\n", stat.0);
        }
        s
    }

    /// Applies a settings change. Autostart and Quit belong to the platform code.
    pub fn apply(&mut self, a: Action) {
        match a {
            Action::ToggleLock => self.locked = !self.locked,
            Action::Corner(i) => self.place = Place::Corner(i % 4),
            Action::NextCorner => {
                self.place = Place::Corner(match self.place {
                    Place::Corner(i) => (i + 1) % 4,
                    Place::Custom(..) => 1,
                })
            }
            Action::Opacity(o) => self.opacity = o.min(100),
            Action::ToggleStat(i) => {
                self.show[i] = !self.show[i];
                // An empty bar could not be seen or found again.
                if !self.show.contains(&true) {
                    self.show[i] = true;
                }
            }
            Action::ToggleAutostart | Action::Quit => {}
        }
    }

    /// Top-left position of a `w` x `h` bar inside `area` (x, y, width, height).
    pub fn position(&self, area: (i32, i32, i32, i32), w: i32, h: i32, margin: i32) -> (i32, i32) {
        let (ax, ay, aw, ah) = area;
        let (x, y) = match self.place {
            Place::Corner(i) => (
                if i == 0 || i == 3 { ax + margin } else { ax + aw - w - margin },
                if i < 2 { ay + margin } else { ay + ah - h - margin },
            ),
            Place::Custom(x, y) => (x, y),
        };
        (x.min(ax + aw - w).max(ax), y.min(ay + ah - h).max(ay))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let c = Config {
            place: Place::Custom(-300, 42),
            opacity: 25,
            locked: false,
            show: [true, false, true, false, true],
            scale: 1.5,
        };
        assert_eq!(Config::parse(&c.to_text()), c);
        assert_eq!(Config::parse(&Config::default().to_text()), Config::default());
    }

    #[test]
    fn bad_values_fall_back() {
        assert_eq!(Config::parse("place=moon\nopacity=x\nscale=NaN\njunk\n=\n"), Config::default());
    }

    #[test]
    fn last_stat_cannot_be_hidden() {
        let mut c = Config { show: [true, false, false, false, false], ..Config::default() };
        c.apply(Action::ToggleStat(0));
        assert!(c.show[0]);
        assert_eq!(Config::parse("cpu=false\nram=false\nswap=false\ndisk=false\nfree=false").show, [true; 5]);
    }

    #[test]
    fn positions() {
        let area = (0, 0, 1000, 500);
        let mut c = Config::default();
        assert_eq!(c.position(area, 100, 20, 8), (892, 8));
        c.apply(Action::NextCorner);
        assert_eq!(c.position(area, 100, 20, 8), (892, 472));
        c.apply(Action::NextCorner);
        assert_eq!(c.position(area, 100, 20, 8), (8, 472));
        // Dropped on a monitor that has since been unplugged.
        c.place = Place::Custom(5000, -90);
        assert_eq!(c.position(area, 100, 20, 8), (900, 0));
    }
}
