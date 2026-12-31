//! The tray menu, described once. Platform code only displays it.
use crate::config::{Action, Config, Place, CORNERS, OPACITIES, STATS};

#[derive(Debug)]
pub enum Entry {
    Button(&'static str, Action),
    Check(String, bool, Action),
    Sub(&'static str, Vec<Entry>),
    Separator,
}

pub fn build(cfg: &Config, autostart: bool) -> Vec<Entry> {
    use Entry::*;
    let corners = CORNERS.iter().enumerate();
    let stats = STATS.iter().enumerate();
    vec![
        Button(if cfg.locked { "Unlock to move" } else { "Lock (click-through)" }, Action::ToggleLock),
        Sub(
            "Corner",
            corners.map(|(i, c)| Check(c.1.into(), cfg.place == Place::Corner(i), Action::Corner(i))).collect(),
        ),
        Sub(
            "Background opacity",
            OPACITIES.iter().map(|&o| Check(format!("{o}%"), cfg.opacity == o, Action::Opacity(o))).collect(),
        ),
        Sub("Show", stats.map(|(i, s)| Check(s.1.into(), cfg.show[i], Action::ToggleStat(i))).collect()),
        Check("Start at login".into(), autostart, Action::ToggleAutostart),
        Separator,
        Button("Quit", Action::Quit),
    ]
}
