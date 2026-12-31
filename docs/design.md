# Pulsebar design

**Why:** see the PC's load at a glance while playing or working, without Task Manager.

**What:** a translucent, click-through, always-on-top strip in a screen corner (top-right by default):
CPU, RAM, swap / page file, memory left before the limit, disk read+write (bar = disk busy time), free space. Refreshes once a second.
Bars are cyan, then amber from 70%, red from 90%.

**Controls:** the Z logo is the only part that takes the mouse: drag to move (snaps to corners), click for the menu.
It sits at the end facing the middle of the screen and stays when every stat is hidden. The tray icon opens the same menu.

**Approaches:** Electron/Tauri (easy, but 100 MB+ of webview), egui (GPU context for a strip of text),
native windows + software drawing (chosen: lightest, at the cost of one small backend per OS).

**Not included:** GPU, temperatures, network, exclusive-fullscreen games, code signing.
