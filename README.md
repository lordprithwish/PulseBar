# PulseBar


A tiny transparent, click-through bar showing CPU, RAM, swap / page file, disk speed and free space.

| System | File | Install |
|---|---|---|
| Windows 10/11 | `pulsebar.exe` | Portable: put it anywhere and run it |
| Debian, Ubuntu, Mint | `pulsebar_*.deb` | `sudo apt install ./pulsebar_*.deb` |
| Fedora | `pulsebar-*.rpm` | `sudo dnf install ./pulsebar-*.rpm` |

64-bit Intel/AMD only. Bars turn amber at 70% and red at 90%. The DISK bar shows how busy the disk is.

## Controls

- **Drag the Z logo** to move the bar. It snaps into place near a corner.
- **Click the Z logo** (or the tray icon) for the menu: corner, background opacity, which stats to show, start at login, quit.
- **Everything else ignores the mouse,** so clicks go to the window below. Hide every stat and only the logo stays.
- **Command line:** `pulsebar --help`

LIMIT is how much more memory programs can be given before the system runs out.

Settings live in `%APPDATA%\pulsebar.conf` or `~/.config/pulsebar.conf`. `scale=1.5` there makes the bar bigger.

## Build

Every push builds and tests all three files on GitHub (Actions tab). To publish a release, push a tag such as `v0.1.0`.

`site/` is the download page. `.github/workflows/pages.yml` publishes it to GitHub Pages when it changes on `main`.
This needs **Settings > Pages > Source: GitHub Actions** turned on once.

## Code layout

- `config.rs`, `menu.rs`, `render.rs`: settings, menu and look, shared by every system.
- `platform/` and `metrics/`: one window file and one counter file per system. No design, menu or settings decisions here.

The built-in font is JetBrains Mono (SIL Open Font License).

Licensed under the [MIT License](LICENSE).
