//! Layered window, tray icon and menu for Windows.
use crate::{
    config::{Action, Config, Place},
    menu::{self, Entry},
    metrics::{Sampler, Stats},
    render::Renderer,
};
use std::{cell::{Cell, RefCell}, ffi::c_void, mem::{size_of, zeroed}, ptr::{copy_nonoverlapping, null, null_mut}};
use windows_sys::Win32::{
    Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
    Graphics::Gdi::*,
    System::{Console::{AttachConsole, ATTACH_PARENT_PROCESS}, LibraryLoader::GetModuleHandleW, Registry::*, Threading::CreateMutexW},
    UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*},
};

const TRAY: u32 = WM_APP + 1;
const RELOAD: u32 = WM_APP + 2;
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

struct App {
    cfg: Config,
    stats: Stats,
    sampler: Sampler,
    renderer: Renderer,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    static MENU_OPEN: Cell<bool> = const { Cell::new(false) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn class() -> Vec<u16> {
    wide("PulsebarOverlay")
}

/// GUI programs start without a console; borrow the terminal's so --help can print.
pub fn attach_console() {
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

pub fn notify(quit: bool) {
    unsafe {
        let hwnd = FindWindowW(class().as_ptr(), null());
        if !hwnd.is_null() {
            PostMessageW(hwnd, if quit { WM_CLOSE } else { RELOAD }, 0, 0);
        }
    }
}

pub fn autostart() -> bool {
    unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER, wide(RUN_KEY).as_ptr(), wide("Pulsebar").as_ptr(),
            RRF_RT_REG_SZ, null_mut(), null_mut(), null_mut(),
        ) == 0
    }
}

pub fn set_autostart(on: bool) {
    let (key, name) = (wide(RUN_KEY), wide("Pulsebar"));
    unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else { return };
            let cmd = wide(&format!("\"{}\"", exe.display()));
            RegSetKeyValueW(
                HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ,
                cmd.as_ptr() as *const c_void, (cmd.len() * 2) as u32,
            );
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr());
        }
    }
}

/// Redraws the bar. It only moves when `place` is set, so a refresh cannot interrupt a drag.
unsafe fn paint(hwnd: HWND, place: bool) {
    let dpi = GetDpiForWindow(hwnd).max(96) as f32 / 96.0;
    let Some((frame, cfg)) = APP.with_borrow(|a| {
        a.as_ref().map(|a| (a.renderer.draw(&a.stats, &a.cfg, dpi * a.cfg.scale), a.cfg.clone()))
    }) else {
        return;
    };
    let (w, h) = (frame.w as i32, frame.h as i32);

    let mut info: BITMAPINFO = zeroed();
    info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = w;
    info.bmiHeader.biHeight = -h; // top-down
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    let mut bits: *mut c_void = null_mut();
    let dc = CreateCompatibleDC(null_mut());
    let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
    if !bmp.is_null() {
        copy_nonoverlapping(frame.bgra.as_ptr(), bits as *mut u8, frame.bgra.len());
        let old = SelectObject(dc, bmp);
        let pos = place.then(|| {
            let anchor = match cfg.place {
                Place::Custom(x, y) => POINT { x: x + w / 2, y: y + h / 2 },
                _ => POINT { x: 0, y: 0 },
            };
            let mut mi: MONITORINFO = zeroed();
            mi.cbSize = size_of::<MONITORINFO>() as u32;
            GetMonitorInfoW(MonitorFromPoint(anchor, MONITOR_DEFAULTTONEAREST), &mut mi);
            let RECT { left, top, right, bottom } = mi.rcWork;
            let (x, y) = cfg.position((left, top, right - left, bottom - top), w, h, (8.0 * dpi) as i32);
            POINT { x, y }
        });
        let size = SIZE { cx: w, cy: h };
        let src = POINT { x: 0, y: 0 };
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        UpdateLayeredWindow(
            hwnd, null_mut(), pos.as_ref().map_or(null(), |p| p), &size, dc, &src, 0, &blend, ULW_ALPHA,
        );
        SelectObject(dc, old);
        DeleteObject(bmp);
    }
    DeleteDC(dc);
}

unsafe fn apply_lock(hwnd: HWND) {
    let locked = APP.with_borrow(|a| a.as_ref().is_none_or(|a| a.cfg.locked));
    let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    let ex = if locked { ex | WS_EX_TRANSPARENT } else { ex & !WS_EX_TRANSPARENT };
    SetWindowLongPtrW(hwnd, GWL_EXSTYLE, ex as isize);
}

unsafe fn act(hwnd: HWND, action: Action) {
    match action {
        Action::Quit => {
            DestroyWindow(hwnd);
        }
        Action::ToggleAutostart => set_autostart(!autostart()),
        a => {
            APP.with_borrow_mut(|app| {
                if let Some(app) = app {
                    app.cfg.apply(a);
                    let _ = app.cfg.save();
                }
            });
            apply_lock(hwnd);
            paint(hwnd, true);
        }
    }
}

unsafe fn tray(hwnd: HWND, msg: u32) {
    let mut n: NOTIFYICONDATAW = zeroed();
    n.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    n.hWnd = hwnd;
    n.uID = 1;
    n.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    n.uCallbackMessage = TRAY;
    // winresource embeds the icon as resource 1.
    n.hIcon = LoadIconW(GetModuleHandleW(null()), 1 as *const u16);
    for (d, s) in n.szTip.iter_mut().zip(wide("Pulsebar")) {
        *d = s;
    }
    Shell_NotifyIconW(msg, &n);
}

/// Turns the shared menu into a native one. An item's id is its place in `actions`, from 1.
unsafe fn popup(entries: &[Entry], actions: &mut Vec<Action>) -> HMENU {
    let m = CreatePopupMenu();
    for e in entries {
        let (flags, id, text) = match e {
            Entry::Button(text, a) => {
                actions.push(*a);
                (MF_STRING, actions.len(), *text)
            }
            Entry::Check(text, on, a) => {
                actions.push(*a);
                (if *on { MF_CHECKED } else { MF_STRING }, actions.len(), text.as_str())
            }
            Entry::Sub(text, items) => (MF_POPUP, popup(items, actions) as usize, *text),
            Entry::Separator => (MF_SEPARATOR, 0, ""),
        };
        AppendMenuW(m, flags, id, wide(text).as_ptr());
    }
    m
}

unsafe fn show_menu(hwnd: HWND) {
    let Some(cfg) = APP.with_borrow(|a| a.as_ref().map(|a| a.cfg.clone())) else { return };
    if MENU_OPEN.replace(true) {
        return;
    }
    let mut actions = Vec::new();
    let root = popup(&menu::build(&cfg, autostart()), &mut actions);

    let mut p = POINT { x: 0, y: 0 };
    GetCursorPos(&mut p);
    // Without this the menu would stay open when the user clicks elsewhere.
    SetForegroundWindow(hwnd);
    let id = TrackPopupMenu(root, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, p.x, p.y, 0, hwnd, null());
    DestroyMenu(root);
    MENU_OPEN.set(false);
    if let Some(a) = (id as usize).checked_sub(1).and_then(|i| actions.get(i)) {
        act(hwnd, *a);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            APP.with_borrow_mut(|a| {
                if let Some(a) = a {
                    a.stats = a.sampler.sample();
                }
            });
            paint(hwnd, false);
            if !MENU_OPEN.get() {
                // Other topmost windows may have covered the bar.
                SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
        TRAY if matches!(lp as u32, WM_RBUTTONUP | WM_LBUTTONUP) => show_menu(hwnd),
        RELOAD => {
            APP.with_borrow_mut(|a| {
                if let Some(a) = a {
                    a.cfg = Config::load();
                }
            });
            apply_lock(hwnd);
            paint(hwnd, true);
        }
        // Only reached while unlocked: the whole bar acts as a title bar.
        WM_NCHITTEST => return HTCAPTION as LRESULT,
        WM_NCLBUTTONDBLCLK => {}
        WM_NCRBUTTONUP => show_menu(hwnd),
        WM_EXITSIZEMOVE => {
            let mut r: RECT = zeroed();
            GetWindowRect(hwnd, &mut r);
            APP.with_borrow_mut(|a| {
                if let Some(a) = a {
                    a.cfg.place = Place::Custom(r.left, r.top);
                    let _ = a.cfg.save();
                }
            });
            paint(hwnd, true);
        }
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE => paint(hwnd, true),
        WM_DPICHANGED => paint(hwnd, false),
        WM_DESTROY => {
            tray(hwnd, NIM_DELETE);
            PostQuitMessage(0);
        }
        m if m != 0 && m == TASKBAR_CREATED.get() => tray(hwnd, NIM_ADD),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    0
}

/// Returns false when the bar is already running.
pub fn run() -> bool {
    unsafe {
        CreateMutexW(null(), 0, wide("Local\\Pulsebar").as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return false;
        }
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        TASKBAR_CREATED.set(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()));
        let class = class();
        let mut wc: WNDCLASSW = zeroed();
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = GetModuleHandleW(null());
        wc.hCursor = LoadCursorW(null_mut(), IDC_SIZEALL);
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(), wide("Pulsebar").as_ptr(), WS_POPUP,
            0, 0, 1, 1, null_mut(), null_mut(), wc.hInstance, null(),
        );
        if hwnd.is_null() {
            return true;
        }
        let mut sampler = Sampler::new();
        let stats = sampler.sample();
        APP.set(Some(App { cfg: Config::load(), stats, sampler, renderer: Renderer::new() }));
        apply_lock(hwnd);
        paint(hwnd, true);
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        tray(hwnd, NIM_ADD);
        SetTimer(hwnd, 1, 1000, None);
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&msg);
        }
    }
    true
}
