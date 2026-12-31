//! The tray menu, described once. Platform code only displays it.
use crate::config::{Action, Config, Place, CORNERS, OPACITIES, STATS};

#[derive(Debug)]
pub enum Entry {
    /// Text and what it does.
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

/// One line of a menu that shows everything at once, without submenus.
#[cfg_attr(windows, allow(dead_code))]
pub struct Row {
    pub text: String,
    pub checked: bool,
    /// None for headings.
    pub action: Option<Action>,
}

#[cfg_attr(windows, allow(dead_code))]
pub fn rows(entries: Vec<Entry>) -> Vec<Row> {
    let mut out = Vec::new();
    for e in entries {
        match e {
            Entry::Button(text, a) => out.push(Row { text: text.into(), checked: false, action: Some(a) }),
            Entry::Check(text, checked, a) => out.push(Row { text, checked, action: Some(a) }),
            Entry::Sub(text, items) => {
                out.push(Row { text: text.into(), checked: false, action: None });
                out.extend(rows(items));
            }
            Entry::Separator => {}
        }
    }
    out
}
