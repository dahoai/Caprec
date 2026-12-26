#!/bin/bash
# Try Live control's hands on a real GNOME Shell without a screen: its own session, home folder and
# settings, so nothing of yours is touched. Needs GNOME 45+, its desktop portal, ptyxis and Python's GTK 4.
set -eu
cd "$(dirname "$0")/../.."
program=$(cargo test --locked --no-run 2>&1 | sed -n 's/^ *Executable .*(\(.*\))$/\1/p' | tail -1)
[ -n "$program" ] || { echo "the tests did not build" >&2; exit 1; }
program=$(realpath "$program")
home=$(mktemp -d "${XDG_CACHE_HOME:-$HOME/.cache}/caprec-gnome.XXXXXX")
extension=$home/.local/share/gnome-shell/extensions/caprec@daho.ai
mkdir -p "$home/run" "$extension"; chmod 700 "$home/run"
cp linux/gnome-extension/* "$extension/"
perl -pi -e "s#/usr/bin/caprec#$program#" "$extension/metadata.json"
export HOME=$home PROGRAM=$program WRITTEN=$home/written GSETTINGS_BACKEND=keyfile
export XDG_RUNTIME_DIR=$home/run XDG_CONFIG_HOME=$home/.config XDG_DATA_HOME=$home/.local/share XDG_CACHE_HOME=$home/.cache
export XDG_CURRENT_DESKTOP=GNOME XDG_SESSION_TYPE=wayland
unset DISPLAY WAYLAND_DISPLAY GNOME_SETUP_DISPLAY XAUTHORITY DBUS_SESSION_BUS_ADDRESS XDG_SESSION_ID

# In a session of its own, so everything it starts can be ended after it.
setsid timeout 80 dbus-run-session -- bash -c '
  gsettings set org.gnome.shell welcome-dialog-last-shown-version 99
  gsettings set org.gnome.desktop.interface enable-hot-corners false
  gnome-shell --headless --no-x11 --virtual-monitor 1920x1080 --wayland-display caprec-test > "$HOME/shell.log" 2>&1 &
  export WAYLAND_DISPLAY=caprec-test
  dbus-update-activation-environment --all
  shell() { gdbus call --session -d org.gnome.Shell -o /org/gnome/Shell -m "$@"; }
  for _ in $(seq 60); do shell org.freedesktop.DBus.Properties.Get org.gnome.Shell ShellVersion && break; sleep .3; done
  for _ in $(seq 20); do shell org.gnome.Shell.Extensions.EnableExtension caprec@daho.ai | grep -q true && break; sleep .4; done
  shell org.freedesktop.DBus.Properties.Set org.gnome.Shell OverviewActive "<false>"
  sleep 1
  python3 tests/gnome/window.py "$WRITTEN" & sleep 2
  python3 tests/gnome/person.py &
  "$PROGRAM" --ignored live_gnome --nocapture > "$HOME/result.log" 2>&1
' > "$home/session.log" 2>&1 < /dev/null &
session=$!
wait $session || true
pkill -s $session || true; sleep .5; pkill -9 -s $session || true
grep -A3 -E 'panicked|^error|test result' "$home/result.log" || tail -20 "$home/session.log"
if grep -A4 'JS ERROR' "$home/shell.log" | grep -B4 caprec; then exit 1; fi
grep -q 'test result: ok. 1 passed' "$home/result.log" || { echo "logs: $home" >&2; exit 1; }
rm -rf "$home"
