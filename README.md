# PulseBar


A tiny transparent, click-through bar showing CPU, RAM, swap / page file, disk speed and free space.

| System | File | Install |
|---|---|---|
| Windows 10/11 | `pulsebar.exe` | Portable: put it anywhere and run it |
| Debian, Ubuntu, Mint | `pulsebar_*.deb` | `sudo apt install ./pulsebar_*.deb` |
| Fedora | `pulsebar-*.rpm` | `sudo dnf install ./pulsebar-*.rpm` |

64-bit Intel/AMD only. Bars turn amber at 70% and red at 90%. The DISK bar shows how busy the disk is.

## Controls

- **Tray icon:** unlock to drag, corner, background opacity, show/hide stats, start at login, quit.
- **No tray (stock GNOME on Fedora):** right-click Pulsebar in the app grid, or open it again to unlock/lock.
  While unlocked on Linux: drag to move, right-click for the next corner, scroll for opacity.
- **Command line:** `pulsebar --help`

Settings live in `%APPDATA%\pulsebar.conf` or `~/.config/pulsebar.conf`. `scale=1.5` there makes the bar bigger.

## Build

Every push builds and tests all three files on GitHub (Actions tab). To publish a release, push a tag such as `v0.1.0`.

## Code layout

- `config.rs`, `menu.rs`, `render.rs`: settings, menu and look, shared by every system.
- `platform/` and `metrics/`: one window file and one counter file per system. No design, menu or settings decisions here.

The built-in font is JetBrains Mono (SIL Open Font License).
