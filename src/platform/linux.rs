//! X11 overlay (also through XWayland) and StatusNotifier tray for Linux.
use crate::{
    config::{Action, Config, Place},
    menu::{self, Entry},
    metrics::{Sampler, Stats},
    render::{Frame, Renderer},
};
use ksni::{blocking::{Handle, TrayMethods}, menu::{CheckmarkItem, StandardItem, SubMenu}, MenuItem};
use std::{
    error::Error,
    fs,
    io::{Read, Write},
    os::{
        fd::AsRawFd,
        linux::net::SocketAddrExt,
        unix::net::{SocketAddr, UnixListener, UnixStream},
    },
    path::PathBuf,
    sync::mpsc::{channel, Sender},
    time::{Duration, Instant},
};
use x11rb::{
    connection::Connection,
    protocol::{
        randr::{self, ConnectionExt as _},
        shape::{self, ConnectionExt as _},
        xproto::{ConnectionExt as _, *},
        Event,
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

type Res<T> = Result<T, Box<dyn Error>>;

/// Abstract socket: names the running copy and disappears with it.
fn address() -> std::io::Result<SocketAddr> {
    SocketAddr::from_abstract_name(format!("pulsebar-{}", unsafe { libc::getuid() }))
}

pub fn notify(quit: bool) {
    if let Ok(mut s) = address().and_then(|a| UnixStream::connect_addr(&a)) {
        let _ = s.write_all(if quit { b"q" } else { b"r" });
    }
}

fn autostart_file() -> PathBuf {
    Config::path().with_file_name("autostart").join("pulsebar.desktop")
}

pub fn autostart() -> bool {
    autostart_file().exists()
}

pub fn set_autostart(on: bool) {
    let file = autostart_file();
    let result = if on {
        let exe = std::env::current_exe().unwrap_or_else(|_| "pulsebar".into());
        let text = format!("[Desktop Entry]\nType=Application\nName=Pulsebar\nExec=\"{}\"\n", exe.display());
        file.parent().map_or(Ok(()), fs::create_dir_all).and_then(|_| fs::write(&file, text))
    } else {
        fs::remove_file(&file)
    };
    if let Err(e) = result {
        eprintln!("pulsebar: could not change start at login: {e}");
    }
}

struct Tray {
    cfg: Config,
    send: Sender<Action>,
    wake: UnixStream,
}

impl Tray {
    fn emit(&mut self, a: Action) {
        let _ = self.send.send(a);
        let _ = self.wake.write_all(b"t");
    }
}

/// Turns a shared menu entry into a tray one.
fn native(e: Entry) -> MenuItem<Tray> {
    match e {
        Entry::Button(label, a) => StandardItem {
            label: label.into(),
            activate: Box::new(move |t: &mut Tray| t.emit(a)),
            ..Default::default()
        }
        .into(),
        Entry::Check(label, checked, a) => CheckmarkItem {
            label,
            checked,
            activate: Box::new(move |t: &mut Tray| t.emit(a)),
            ..Default::default()
        }
        .into(),
        Entry::Sub(label, items) => SubMenu {
            label: label.into(),
            submenu: items.into_iter().map(native).collect(),
            ..Default::default()
        }
        .into(),
        Entry::Separator => MenuItem::Separator,
    }
}

impl ksni::Tray for Tray {
    const MENU_ON_ACTIVATE: bool = true;
    fn id(&self) -> String {
        "pulsebar".into()
    }
    fn title(&self) -> String {
        "Pulsebar".into()
    }
    fn icon_name(&self) -> String {
        "pulsebar".into()
    }
    fn menu(&self) -> Vec<MenuItem<Self>> {
        menu::build(&self.cfg, autostart()).into_iter().map(native).collect()
    }
}

struct Bar {
    x: RustConnection,
    root: Window,
    win: Window,
    gc: Gcontext,
    dpi: f32,
    cfg: Config,
    stats: Stats,
    renderer: Renderer,
    frame: Frame,
    pos: (i32, i32),
}

impl Bar {
    fn open(cfg: Config, stats: Stats) -> Res<Self> {
        let (x, n) = x11rb::connect(None)?;
        let screen = x.setup().roots[n].clone();
        let visual = screen
            .allowed_depths
            .iter()
            .filter(|d| d.depth == 32)
            .flat_map(|d| &d.visuals)
            .find(|v| v.class == VisualClass::TRUE_COLOR)
            .ok_or("this display does not support transparent windows")?
            .visual_id;
        let (win, gc, cmap) = (x.generate_id()?, x.generate_id()?, x.generate_id()?);
        x.create_colormap(ColormapAlloc::NONE, cmap, screen.root, visual)?;
        // Override-redirect: the window manager neither decorates nor stacks nor focuses the bar.
        let aux = CreateWindowAux::new()
            .colormap(cmap)
            .border_pixel(0)
            .background_pixel(0)
            .override_redirect(1)
            .event_mask(
                EventMask::EXPOSURE | EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::BUTTON1_MOTION,
            );
        x.create_window(32, win, screen.root, 0, 0, 1, 1, 0, WindowClass::INPUT_OUTPUT, visual, &aux)?.check()?;
        x.create_gc(gc, win, &CreateGCAux::new())?;
        x.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, b"Pulsebar")?;
        x.change_property8(PropMode::REPLACE, win, AtomEnum::WM_CLASS, AtomEnum::STRING, b"pulsebar\0Pulsebar\0")?;
        let _ = x.randr_select_input(screen.root, randr::NotifyMask::SCREEN_CHANGE)?.check();
        let dpi = x11rb::resource_manager::new_from_default(&x)
            .ok()
            .and_then(|db| db.get_value::<f32>("Xft.dpi", "").ok().flatten())
            .map_or(1.0, |d| (d / 96.0).clamp(1.0, 4.0));
        let renderer = Renderer::new();
        let frame = renderer.draw(&stats, &cfg, dpi * cfg.scale);
        let mut bar = Bar { x, root: screen.root, win, gc, dpi, cfg, stats, renderer, frame, pos: (0, 0) };
        bar.redraw(true)?;
        bar.x.map_window(win)?;
        bar.x.flush()?;
        Ok(bar)
    }

    /// The primary monitor without panels, or the whole desktop for a dragged bar.
    fn area(&self) -> Res<(i32, i32, i32, i32)> {
        let g = self.x.get_geometry(self.root)?.reply()?;
        let all = (0, 0, g.width as i32, g.height as i32);
        if matches!(self.cfg.place, Place::Custom(..)) {
            return Ok(all);
        }
        let monitors = self.x.randr_get_monitors(self.root, true)?.reply().map(|r| r.monitors).unwrap_or_default();
        let (x, y, w, h) = monitors
            .iter()
            .find(|m| m.primary)
            .or(monitors.first())
            .map_or(all, |m| (m.x as i32, m.y as i32, m.width as i32, m.height as i32));
        let atom = self.x.intern_atom(false, b"_NET_WORKAREA")?.reply()?.atom;
        let prop = self.x.get_property(false, self.root, atom, AtomEnum::CARDINAL, 0, 4)?.reply()?;
        let work: Vec<i32> = prop.value32().map(|v| v.map(|n| n as i32).collect()).unwrap_or_default();
        if let [wx, wy, ww, wh] = work[..] {
            let (l, t) = (x.max(wx), y.max(wy));
            let (r, b) = ((x + w).min(wx + ww), (y + h).min(wy + wh));
            if r > l && b > t {
                return Ok((l, t, r - l, b - t));
            }
        }
        Ok((x, y, w, h))
    }

    fn put(&self) -> Res<()> {
        let f = &self.frame;
        self.x.put_image(
            ImageFormat::Z_PIXMAP, self.win, self.gc, f.w as u16, f.h as u16, 0, 0, 0, 32, &f.bgra,
        )?;
        Ok(())
    }

    fn redraw(&mut self, place: bool) -> Res<()> {
        self.frame = self.renderer.draw(&self.stats, &self.cfg, self.dpi * self.cfg.scale);
        let (w, h) = (self.frame.w, self.frame.h);
        let mut aux = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
        if place {
            let margin = (8.0 * self.dpi) as i32;
            self.pos = self.cfg.position(self.area()?, w as i32, h as i32, margin);
            aux = aux.x(self.pos.0).y(self.pos.1).width(w).height(h);
            // An empty input shape lets every click fall through to what is below.
            let full = [Rectangle { x: 0, y: 0, width: w as u16, height: h as u16 }];
            let rects = if self.cfg.locked { &full[..0] } else { &full[..] };
            self.x.shape_rectangles(
                shape::SO::SET, shape::SK::INPUT, ClipOrdering::UNSORTED, self.win, 0, 0, rects,
            )?;
        }
        self.x.configure_window(self.win, &aux)?;
        self.put()?;
        self.x.flush()?;
        Ok(())
    }
}

/// Returns false when the bar is already running.
pub fn run() -> bool {
    let listener = match address().and_then(|a| UnixListener::bind_addr(&a)) {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => return false,
        Err(e) => {
            eprintln!("pulsebar: {e}");
            std::process::exit(1);
        }
    };
    if let Err(e) = main_loop(listener) {
        eprintln!("pulsebar: {e}");
        std::process::exit(1);
    }
    true
}

fn main_loop(listener: UnixListener) -> Res<()> {
    listener.set_nonblocking(true)?;
    let mut sampler = Sampler::new();
    let mut bar = Bar::open(Config::load(), sampler.sample())?;
    let (send, recv) = channel();
    let (wake_tx, mut wake_rx) = UnixStream::pair()?;
    wake_rx.set_nonblocking(true)?;
    let mut tray: Option<Handle<Tray>> = None;
    let mut ticks = 0u32;
    let mut grab: Option<(i32, i32)> = None;
    let mut next = Instant::now();

    loop {
        let now = Instant::now();
        if now >= next {
            // At login the panel may start after us, so keep trying for the first minute.
            if tray.is_none() && ticks < 60 && ticks % 10 == 0 {
                let t = Tray { cfg: bar.cfg.clone(), send: send.clone(), wake: wake_tx.try_clone()? };
                tray = t.spawn().ok();
            }
            ticks = ticks.saturating_add(1);
            bar.stats = sampler.sample();
            bar.redraw(false)?;
            next = now + Duration::from_secs(1);
        }

        let mut actions: Vec<Action> = Vec::new();
        let mut reload = false;
        while let Some(event) = bar.x.poll_for_event()? {
            match event {
                Event::Expose(_) => bar.put()?,
                Event::RandrScreenChangeNotify(_) => bar.redraw(true)?,
                Event::ButtonPress(e) => match e.detail {
                    1 => grab = Some((e.root_x as i32 - bar.pos.0, e.root_y as i32 - bar.pos.1)),
                    3 => actions.push(Action::NextCorner),
                    4 => actions.push(Action::Opacity(bar.cfg.opacity.saturating_add(5))),
                    5 => actions.push(Action::Opacity(bar.cfg.opacity.saturating_sub(5))),
                    _ => {}
                },
                Event::MotionNotify(e) => {
                    if let Some((gx, gy)) = grab {
                        bar.pos = (e.root_x as i32 - gx, e.root_y as i32 - gy);
                        let aux = ConfigureWindowAux::new().x(bar.pos.0).y(bar.pos.1);
                        bar.x.configure_window(bar.win, &aux)?;
                        bar.cfg.place = Place::Custom(bar.pos.0, bar.pos.1);
                    }
                }
                Event::ButtonRelease(e) if e.detail == 1 && grab.take().is_some() => {
                    bar.redraw(true)?;
                    let _ = bar.cfg.save();
                    if let Some(t) = &tray {
                        let c = bar.cfg.clone();
                        t.update(move |t| t.cfg = c);
                    }
                }
                _ => {}
            }
        }
        while let Ok((mut s, _)) = listener.accept() {
            let _ = s.set_read_timeout(Some(Duration::from_millis(100)));
            let mut b = [0];
            if s.read_exact(&mut b).is_ok() {
                match b[0] {
                    b'q' => return Ok(()),
                    _ => reload = true,
                }
            }
        }
        let mut sink = [0; 64];
        while matches!(wake_rx.read(&mut sink), Ok(n) if n > 0) {}
        actions.extend(recv.try_iter());

        if reload || !actions.is_empty() {
            if reload {
                bar.cfg = Config::load();
            }
            for a in actions {
                match a {
                    Action::Quit => return Ok(()),
                    Action::ToggleAutostart => set_autostart(!autostart()),
                    a => bar.cfg.apply(a),
                }
            }
            if !reload {
                let _ = bar.cfg.save();
            }
            bar.redraw(true)?;
            if let Some(t) = &tray {
                let c = bar.cfg.clone();
                t.update(move |t| t.cfg = c);
            }
        }
        bar.x.flush()?;

        let fd = |fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let mut fds =
            [fd(bar.x.stream().as_raw_fd()), fd(listener.as_raw_fd()), fd(wake_rx.as_raw_fd())];
        let wait = next.saturating_duration_since(Instant::now()).as_millis() as i32 + 1;
        unsafe { libc::poll(fds.as_mut_ptr(), 3, wait) };
    }
}
