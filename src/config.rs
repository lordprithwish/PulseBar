//! Settings, stored as `key=value` lines, and the actions that change them.
use std::{fs, io, path::PathBuf};

pub const STATS: [(&str, &str); 6] = [
    ("cpu", "CPU"),
    ("ram", "RAM"),
    ("swap", "Swap / page file"),
    ("limit", "Memory left before the limit"),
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
    /// Which end of the bar the logo is on. Corners keep it towards the middle of the screen.
    pub logo_left: bool,
    pub show: [bool; 6],
    pub scale: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Corner(usize),
    NextCorner,
    Opacity(u8),
    ToggleStat(usize),
    ToggleAutostart,
    Quit,
}

impl Default for Config {
    fn default() -> Self {
        Config { place: Place::Corner(1), opacity: 70, logo_left: true, show: [true; 6], scale: 1.0 }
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
                "logo" => c.logo_left = v != "right",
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
        c
    }

    pub fn to_text(&self) -> String {
        let place = match self.place {
            Place::Corner(i) => CORNERS[i].0.to_string(),
            Place::Custom(x, y) => format!("{x},{y}"),
        };
        let mut s = format!(
            "place={place}\nopacity={}\nlogo={}\nscale={}\n",
            self.opacity,
            if self.logo_left { "left" } else { "right" },
            self.scale
        );
        for (stat, on) in STATS.iter().zip(self.show) {
            s += &format!("{}={on}\n", stat.0);
        }
        s
    }

    /// Applies a settings change. Autostart and Quit belong to the platform code.
    pub fn apply(&mut self, a: Action) {
        match a {
            Action::Corner(i) => {
                self.place = Place::Corner(i % 4);
                self.logo_left = matches!(i % 4, 1 | 2);
            }
            Action::NextCorner => self.apply(Action::Corner(match self.place {
                Place::Corner(i) => i + 1,
                Place::Custom(..) => 1,
            })),
            Action::Opacity(o) => self.opacity = o.min(100),
            // Hiding every stat is fine: the logo always stays.
            Action::ToggleStat(i) => self.show[i] = !self.show[i],
            Action::ToggleAutostart | Action::Quit => {}
        }
    }

    /// Places the bar where it was dropped, snapping to a corner that is close enough.
    /// `area` is the screen it was dropped on, and `main` says whether that is the main one.
    pub fn drop_at(&mut self, at: (i32, i32), area: (i32, i32, i32, i32), main: bool, w: i32, h: i32, margin: i32) {
        self.place = Place::Custom(at.0, at.1);
        for i in 0..4 {
            let corner = Config { place: Place::Corner(i), ..self.clone() };
            let (x, y) = corner.position(area, w, h, margin);
            if (x - at.0).abs() <= margin * 4 && (y - at.1).abs() <= margin * 4 {
                self.apply(Action::Corner(i));
                break;
            }
        }
        // Named corners mean the main screen, so elsewhere keep the exact spot.
        if !main || matches!(self.place, Place::Custom(..)) {
            let (x, y) = self.position(area, w, h, margin);
            self.place = Place::Custom(x, y);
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

/// A press on the logo, which becomes a drag once the mouse really moves.
#[derive(Clone, Copy, Debug)]
pub struct Drag {
    mouse: (i32, i32),
    bar: (i32, i32),
    pub moved: bool,
}

impl Drag {
    pub fn new(mouse: (i32, i32), bar: (i32, i32)) -> Self {
        Drag { mouse, bar, moved: false }
    }

    /// Where the bar belongs now, or None while this still counts as a click.
    pub fn to(&mut self, mouse: (i32, i32)) -> Option<(i32, i32)> {
        let (dx, dy) = (mouse.0 - self.mouse.0, mouse.1 - self.mouse.1);
        self.moved |= dx.abs().max(dy.abs()) > 4;
        self.moved.then_some((self.bar.0 + dx, self.bar.1 + dy))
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
            logo_left: false,
            show: [true, false, true, false, true, false],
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
    fn dropping_snaps_to_near_corners() {
        let area = (0, 0, 1000, 500);
        let mut c = Config::default();
        c.drop_at((30, 25), area, true, 100, 20, 8);
        assert_eq!((c.place, c.logo_left), (Place::Corner(0), false));
        c.drop_at((880, 470), area, true, 100, 20, 8);
        assert_eq!((c.place, c.logo_left), (Place::Corner(2), true));
        c.drop_at((400, 200), area, true, 100, 20, 8);
        assert_eq!((c.place, c.logo_left), (Place::Custom(400, 200), true));
    }

    #[test]
    fn dropping_on_another_screen_stays_there() {
        let second = (1000, 0, 1000, 500);
        let mut c = Config::default();
        c.drop_at((1020, 20), second, false, 100, 20, 8);
        assert_eq!((c.place, c.logo_left), (Place::Custom(1008, 8), false));
        // Dropped half outside: saved where it is shown, so a restart finds the same screen.
        c.drop_at((960, 200), second, false, 100, 20, 8);
        assert_eq!(c.place, Place::Custom(1000, 200));
    }

    #[test]
    fn small_movements_are_clicks() {
        let mut d = Drag::new((10, 10), (100, 100));
        assert_eq!(d.to((13, 8)), None);
        assert_eq!(d.to((30, 5)), Some((120, 95)));
        // Coming back does not turn a drag into a click again.
        assert_eq!(d.to((10, 10)), Some((100, 100)));
        assert!(d.moved);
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
