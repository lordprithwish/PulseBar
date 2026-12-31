#![windows_subsystem = "windows"]

mod config;
mod menu;
mod metrics;
mod render;
#[cfg(target_os = "linux")]
#[path = "platform/linux.rs"]
mod platform;
#[cfg(windows)]
#[path = "platform/windows.rs"]
mod platform;

use config::{Action, Config, CORNERS, STATS};

const HELP: &str = "Pulsebar: a tiny transparent system monitor bar

  pulsebar                    start (if already running: unlock / lock it)
  pulsebar --toggle-lock      unlock to drag it, or lock it
  pulsebar --corner NAME      top-left, top-right, bottom-left, bottom-right
  pulsebar --next-corner
  pulsebar --opacity 0-100    background opacity
  pulsebar --toggle STAT      cpu, ram, swap, disk, free
  pulsebar --toggle-autostart start at login, or stop doing so
  pulsebar --quit";

fn parse(args: &[&str]) -> Option<Action> {
    Some(match args {
        ["--toggle-lock"] => Action::ToggleLock,
        ["--next-corner"] => Action::NextCorner,
        ["--corner", c] => Action::Corner(CORNERS.iter().position(|x| x.0 == *c)?),
        ["--opacity", o] => Action::Opacity(o.parse().ok()?),
        ["--toggle", s] => Action::ToggleStat(STATS.iter().position(|x| x.0 == *s)?),
        ["--toggle-autostart"] => Action::ToggleAutostart,
        ["--quit"] => Action::Quit,
        _ => return None,
    })
}

fn main() {
    #[cfg(windows)]
    platform::attach_console();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let action = if args.is_empty() {
        if platform::run() {
            return;
        }
        Action::ToggleLock
    } else if let Some(a) = parse(&args) {
        a
    } else {
        println!("{HELP}");
        return;
    };
    match action {
        Action::Quit => platform::notify(true),
        Action::ToggleAutostart => platform::set_autostart(!platform::autostart()),
        a => {
            let mut cfg = Config::load();
            cfg.apply(a);
            if let Err(e) = cfg.save() {
                eprintln!("pulsebar: could not save settings: {e}");
            }
            platform::notify(false);
        }
    }
}
