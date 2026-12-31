#!/bin/bash
# Starts the installed bar on a virtual screen, checks it draws, then quits it.
set -euo pipefail
export DISPLAY=:9 HOME=/tmp/home
mkdir -p "$HOME"
Xvfb :9 -screen 0 1280x720x24 >/dev/null 2>&1 &
sleep 2
pulsebar & pid=$!
sleep 10
kill -0 $pid
import -window root "$1"
colors=$(identify -format %k "$1")
echo "colours on screen: $colors"
[ "$colors" -gt 20 ]
grep VmRSS /proc/$pid/status
ps -o cputime=,etime= -p $pid
pulsebar --corner bottom-left
grep -q '^place=bottom-left' "$HOME/.config/pulsebar.conf"
pulsebar --quit
for _ in $(seq 20); do kill -0 $pid 2>/dev/null || { echo "quit cleanly"; exit 0; }; sleep 0.2; done
echo "--quit did not stop pulsebar"; exit 1
