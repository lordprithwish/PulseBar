//! X11 overlay (also through XWayland) and StatusNotifier tray for Linux.
use crate::{
    config::{Action, Config, Drag, Place},
    menu::{self, Entry, Row},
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

/// Anyone on this computer can connect to an abstract socket, so check who did.
fn same_user(s: &UnixStream) -> bool {
    unsafe {
        let mut who: libc::ucred = std::mem::zeroed();
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let out = &mut who as *mut libc::ucred as *mut libc::c_void;
        libc::getsockopt(s.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, out, &mut len) == 0
            && who.uid == libc::getuid()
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

/// The logo's own menu. The tray one is drawn by the desktop, when it has a tray.
struct Popup {
    win: Window,
    rows: Vec<Row>,
    frame: Frame,
    hover: Option<usize>,
    /// When the mouse left. Wayland hides clicks on other windows, so staying away closes the menu too.
    left: Option<Instant>,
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
    visual: Visualid,
    colormap: Colormap,
    popup: Option<Popup>,
    /// Widest the bar may be on its screen.
    max_w: i32,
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
            )
            .cursor(hand(&x)?);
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
        let frame = renderer.draw(&stats, &cfg, dpi * cfg.scale, 0);
        let mut bar = Bar {
            x,
            root: screen.root,
            win,
            gc,
            dpi,
            cfg,
            stats,
            renderer,
            frame,
            pos: (0, 0),
            visual,
            colormap: cmap,
            popup: None,
            max_w: 0,
        };
        bar.redraw(true)?;
        bar.x.map_window(win)?;
        bar.x.flush()?;
        Ok(bar)
    }

    fn desktop(&self) -> Res<(i32, i32, i32, i32)> {
        let g = self.x.get_geometry(self.root)?.reply()?;
        Ok((0, 0, g.width as i32, g.height as i32))
    }

    /// The monitor under a point, or else the main one, without panels.
    fn work_area(&self, near: Option<(i32, i32)>) -> Res<(i32, i32, i32, i32)> {
        let all = self.desktop()?;
        let monitors = self.x.randr_get_monitors(self.root, true)?.reply().map(|r| r.monitors).unwrap_or_default();
        let mut areas: Vec<_> =
            monitors.iter().map(|m| (m.x as i32, m.y as i32, m.width as i32, m.height as i32)).collect();
        // Main one first.
        if let Some(i) = monitors.iter().position(|m| m.primary) {
            areas.swap(0, i);
        }
        let under = near.and_then(|(px, py)| {
            areas.iter().find(|(x, y, w, h)| (*x..x + w).contains(&px) && (*y..y + h).contains(&py))
        });
        let (x, y, w, h) = *under.or(areas.first()).unwrap_or(&all);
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
        let windows = [Some((self.win, &self.frame)), self.popup.as_ref().map(|p| (p.win, &p.frame))];
        for (win, f) in windows.into_iter().flatten() {
            self.x.put_image(
                ImageFormat::Z_PIXMAP, win, self.gc, f.w as u16, f.h as u16, 0, 0, 0, 32, &f.bgra,
            )?;
        }
        Ok(())
    }

    fn scale(&self) -> f32 {
        self.dpi * self.cfg.scale
    }

    /// Opens the menu next to the logo, on whichever side has room.
    fn open_popup(&mut self) -> Res<()> {
        let rows = menu::rows(menu::build(&self.cfg, autostart()));
        let frame = self.renderer.draw_menu(&rows, None, self.scale());
        let (w, h) = (frame.w as i32, frame.h as i32);
        let (_, _, dw, dh) = self.desktop()?;
        let x = (self.pos.0 + self.frame.logo.0 as i32).min(dw - w).max(0);
        let below = self.pos.1 + self.frame.h as i32 + 4;
        let y = if below + h <= dh { below } else { (self.pos.1 - h - 4).max(0) };
        let win = self.x.generate_id()?;
        let mask = EventMask::BUTTON_PRESS | EventMask::POINTER_MOTION | EventMask::ENTER_WINDOW | EventMask::LEAVE_WINDOW;
        let aux = CreateWindowAux::new()
            .colormap(self.colormap)
            .border_pixel(0)
            .background_pixel(0)
            .override_redirect(1)
            .event_mask(EventMask::EXPOSURE | mask);
        self.x.create_window(
            32, win, self.root, x as i16, y as i16, w as u16, h as u16, 0, WindowClass::INPUT_OUTPUT, self.visual, &aux,
        )?;
        self.x.map_window(win)?;
        self.popup = Some(Popup { win, rows, frame, hover: None, left: None });
        // Sends every click here while the menu is open, so one outside can close it.
        self.x
            .grab_pointer(
                false, win, mask, GrabMode::ASYNC, GrabMode::ASYNC, x11rb::NONE, x11rb::NONE, x11rb::CURRENT_TIME,
            )?
            .reply()?;
        self.put()
    }

    fn close_popup(&mut self) -> Res<()> {
        if let Some(p) = self.popup.take() {
            self.x.ungrab_pointer(x11rb::CURRENT_TIME)?;
            self.x.destroy_window(p.win)?;
        }
        Ok(())
    }

    /// The menu row under a point of the menu window.
    fn row_at(&self, x: i16, y: i16) -> Option<usize> {
        let p = self.popup.as_ref()?;
        let inside = x >= 0 && y >= 0 && (x as u32) < p.frame.w && (y as u32) < p.frame.h;
        if inside { Renderer::menu_row(&p.rows, y as i32, self.scale()) } else { None }
    }

    fn hover(&mut self, row: Option<usize>) -> Res<()> {
        let scale = self.scale();
        if let Some(p) = self.popup.as_mut().filter(|p| p.hover != row) {
            p.hover = row;
            p.frame = self.renderer.draw_menu(&p.rows, row, scale);
            self.put()?;
        }
        Ok(())
    }

    fn redraw(&mut self, place: bool) -> Res<()> {
        let margin = (8.0 * self.dpi) as i32;
        let mut area = None;
        if place {
            let near = match self.cfg.place {
                Place::Custom(x, y) => Some((x, y)),
                Place::Corner(_) => None,
            };
            let a = self.work_area(near)?;
            self.max_w = a.2 - 2 * margin;
            area = Some(a);
        }
        self.frame = self.renderer.draw(&self.stats, &self.cfg, self.scale(), self.max_w);
        let (w, h) = (self.frame.w, self.frame.h);
        let mut aux = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
        if let Some(area) = area {
            self.pos = self.cfg.position(area, w as i32, h as i32, margin);
            aux = aux.x(self.pos.0).y(self.pos.1).width(w).height(h);
            // Only the logo takes the mouse; clicks anywhere else go to what is below.
            let (lx, lw) = self.frame.logo;
            let rects = &[Rectangle { x: lx as i16, y: 0, width: lw as u16, height: h as u16 }];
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

/// The hand cursor every X server has.
fn hand(x: &RustConnection) -> Res<Cursor> {
    const HAND2: u16 = 60;
    let (font, cursor) = (x.generate_id()?, x.generate_id()?);
    x.open_font(font, b"cursor")?;
    x.create_glyph_cursor(cursor, font, font, HAND2, HAND2 + 1, 0, 0, 0, u16::MAX, u16::MAX, u16::MAX)?;
    x.close_font(font)?;
    Ok(cursor)
}

/// Does nothing when the bar is already running.
pub fn run() {
    let listener = match address().and_then(|a| UnixListener::bind_addr(&a)) {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => return,
        Err(e) => {
            eprintln!("pulsebar: {e}");
            std::process::exit(1);
        }
    };
    if let Err(e) = main_loop(listener) {
        eprintln!("pulsebar: {e}");
        std::process::exit(1);
    }
}

/// The tray draws its menu from its own copy of the settings.
fn sync_tray(tray: &Option<Handle<Tray>>, cfg: &Config) {
    if let Some(t) = tray {
        let c = cfg.clone();
        t.update(move |t| t.cfg = c);
    }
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
    let mut drag: Option<Drag> = None;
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
            if bar.popup.as_ref().and_then(|p| p.left).is_some_and(|t| t.elapsed().as_millis() > 1500) {
                bar.close_popup()?;
            }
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
                Event::ButtonPress(e) if bar.popup.is_some() => {
                    // Wheel events are buttons 4 and up.
                    if e.detail <= 3 {
                        let row = bar.row_at(e.event_x, e.event_y);
                        let picked = bar.popup.as_ref().zip(row).map(|(p, i)| p.rows[i].action);
                        // A heading keeps the menu open; anything else closes it.
                        if picked != Some(None) {
                            bar.close_popup()?;
                            actions.extend(picked.flatten());
                        }
                    }
                }
                Event::ButtonPress(e) if e.detail == 1 => {
                    drag = Some(Drag::new((e.root_x as i32, e.root_y as i32), bar.pos));
                }
                Event::ButtonPress(e) if e.detail == 3 => bar.open_popup()?,
                Event::MotionNotify(e) if bar.popup.is_some() => {
                    let row = bar.row_at(e.event_x, e.event_y);
                    bar.hover(row)?;
                }
                Event::MotionNotify(e) => {
                    if let Some(to) = drag.as_mut().and_then(|d| d.to((e.root_x as i32, e.root_y as i32))) {
                        bar.pos = to;
                        let aux = ConfigureWindowAux::new().x(to.0).y(to.1);
                        bar.x.configure_window(bar.win, &aux)?;
                    }
                }
                Event::EnterNotify(_) | Event::LeaveNotify(_) => {
                    if let Some(p) = &mut bar.popup {
                        p.left = matches!(event, Event::LeaveNotify(_)).then(Instant::now);
                    }
                }
                Event::ButtonRelease(e) if e.detail == 1 => match drag.take() {
                    Some(d) if d.moved => {
                        let (w, h) = (bar.frame.w as i32, bar.frame.h as i32);
                        let area = bar.work_area(Some((bar.pos.0 + w / 2, bar.pos.1 + h / 2)))?;
                        let main = area == bar.work_area(None)?;
                        bar.cfg.drop_at(bar.pos, area, main, w, h, (8.0 * bar.dpi) as i32);
                        bar.redraw(true)?;
                        let _ = bar.cfg.save();
                        sync_tray(&tray, &bar.cfg);
                    }
                    Some(_) => bar.open_popup()?,
                    None => {}
                },
                _ => {}
            }
        }
        while let Ok((mut s, _)) = listener.accept() {
            if !same_user(&s) {
                continue;
            }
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
            sync_tray(&tray, &bar.cfg);
        }
        bar.x.flush()?;

        let fd = |fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
        let mut fds =
            [fd(bar.x.stream().as_raw_fd()), fd(listener.as_raw_fd()), fd(wake_rx.as_raw_fd())];
        let wait = next.saturating_duration_since(Instant::now()).as_millis() as i32 + 1;
        unsafe { libc::poll(fds.as_mut_ptr(), 3, wait) };
    }
}
