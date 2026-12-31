#!/bin/bash
# Starts the installed bar on a virtual screen, uses its logo with a real mouse pointer, then quits it.
# Writes NAME.png and NAME-menu.png.
set -euo pipefail
export DISPLAY=:9 HOME=/tmp/home
conf=$HOME/.config/pulsebar.conf
mkdir -p "$HOME"
Xvfb :9 -screen 0 1920x1080x24 >/dev/null 2>&1 &
sleep 2
pulsebar & pid=$!
sleep 5
shot() { import -window root -crop "$2" +repage "$1.png"; }
place() { grep '^place=' "$conf"; }
fail() { echo "FAILED: $*"; exit 1; }

kill -0 $pid
shot "$1" 1920x60+0+0
colors=$(identify -format %k "$1.png")
echo "colours on screen: $colors"
[ "$colors" -gt 20 ] || fail "the bar did not draw"
grep VmRSS /proc/$pid/status

eval "$(xdotool search --onlyvisible --class pulsebar getwindowgeometry --shell | head -5)"
logo_x=$((X + 18)) logo_y=$((Y + 15))

# Clicking the logo opens the menu; clicking away closes it.
xdotool mousemove $logo_x $logo_y click 1; sleep 1
[ "$(xwininfo -root -children | grep -cE '[0-9]+x[0-9]{3}\+')" -ge 1 ] || fail "no menu after a click"
xdotool mousemove $((logo_x + 40)) $((logo_y + 100)); sleep 0.5
shot "$1-menu" 1920x640+0+0
xdotool mousemove 5 1000 click 1; sleep 1
[ "$(xwininfo -root -children | grep -cE '[0-9]+x[0-9]{3}\+')" -eq 0 ] || fail "the menu stayed open"

# Dragging the stats must do nothing: they ignore the mouse.
xdotool mousemove $((X + 200)) $logo_y mousedown 1 mousemove 400 500 mouseup 1; sleep 1
[ ! -e "$conf" ] || fail "the stats took a drag: $(place)"
# Dragging the logo moves the bar, and near a corner it snaps.
xdotool mousemove $logo_x $logo_y mousedown 1 mousemove $((logo_x - 200)) 500 mousemove $((logo_x - 200)) 501 mouseup 1; sleep 1
place | grep -qE '=[0-9]+,[0-9]+$' || fail "the logo did not drag: $(place)"
echo "dragged: $(place)"

pulsebar --corner bottom-left; sleep 1
place | grep -q bottom-left || fail "--corner"
pulsebar --quit
for _ in $(seq 20); do kill -0 $pid 2>/dev/null || { echo "quit cleanly"; exit 0; }; sleep 0.2; done
fail "--quit did not stop pulsebar"
