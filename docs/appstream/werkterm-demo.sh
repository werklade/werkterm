#!/usr/bin/env bash
# werkterm-demo.sh - start Werkterm with a separate demo profile for AppStream screenshots.
#
# Target: Linux desktop, e.g. Linux Mint 22 (Cinnamon, X11) or Ubuntu 24.04 (GNOME, Wayland);
#         Bash >= 5, git, python3. Optional: xdotool (sets the window to 1600x900). Under Wayland
#         Werkterm is then started through XWayland so xdotool can resize the window.
# Missing packages on Mint/Ubuntu: sudo apt install git xdotool
#
# The demo profile lives in /tmp/werkterm-demo/home and contains only neutral data: a small
# demo project, saved sessions with example.com hosts, English UI, design "Werklade Dunkel".
# The real Werkterm profile, sessions and keyring entries are not read or changed.
#
# Usage:
#   bash werkterm-demo.sh [--app <path to werkterm or AppImage>]   prepare and start
#   bash werkterm-demo.sh --clean                                  remove the demo profile
#
# Exit codes: 0 ok, 1 error, 2 usage.

set -euo pipefail

ROOT=/tmp/werkterm-demo
DEMO_HOME=$ROOT/home
APP=""

usage() { sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; exit 2; }
die() { printf 'werkterm-demo: %s\n' "$1" >&2; exit 1; }

while (($#)); do
  case $1 in
    --app) [[ $# -ge 2 ]] || usage; APP=$2; shift 2 ;;
    --clean)
      [[ -d $ROOT ]] && rm -rf -- "$ROOT"
      echo "Demo-Profil entfernt: $ROOT"
      exit 0 ;;
    -h | --help) usage ;;
    *) usage ;;
  esac
done

if [[ -z $APP ]]; then
  APP=$(command -v werkterm || true)
  [[ -n $APP ]] || die "werkterm nicht gefunden; Pfad mit --app angeben (z. B. die AppImage-Datei)"
fi
[[ -x $APP ]] || die "nicht ausführbar: $APP"
command -v git >/dev/null || die "git fehlt (sudo apt install git)"
command -v python3 >/dev/null || die "python3 fehlt"

if pgrep -u "$(id -u)" -x werkterm >/dev/null; then
  die "Werkterm läuft bereits; zuerst beenden, damit sich die Instanzen nicht in die Quere kommen"
fi

# --- demo profile -----------------------------------------------------------------------------
rm -rf -- "$ROOT"
mkdir -p -- "$DEMO_HOME/demo-projekt/assets" "$DEMO_HOME/demo-projekt/config"
chmod 700 -- "$ROOT"

cat >"$DEMO_HOME/.bashrc" <<'EOF'
export PS1='\[\e[1;32m\]demo@werkterm\[\e[0m\]:\[\e[1;34m\]\w\[\e[0m\]\$ '
alias ls='ls --color=auto'
cd ~/demo-projekt 2>/dev/null || true
EOF
cp -- "$DEMO_HOME/.bashrc" "$DEMO_HOME/.bash_profile"
# Ubuntu's /etc/bash.bashrc prints a sudo hint until this file exists.
: >"$DEMO_HOME/.sudo_as_admin_successful"

cd -- "$DEMO_HOME/demo-projekt"
cat >index.html <<'EOF'
<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <title>Demo project</title>
  <link rel="stylesheet" href="style.css">
</head>
<body>
  <header class="site-header">Demo project</header>
  <main><p>Hello from the demo server.</p></main>
</body>
</html>
EOF
cat >style.css <<'EOF'
:root {
  --accent: #f08a24;
  --accent-dark: #d9731a;
  --slate: #1f2933;
  --panel: #26313d;
  --text: #e4e7eb;
  --muted: #7b8794;
}

body {
  margin: 0;
  background: #141b22;
  color: var(--text);
  font-family: system-ui, sans-serif;
}

.site-header {
  padding: 16px 24px;
  background: rgb(31, 41, 51);
  border-bottom: 3px solid #f08a24;
}

.button-primary {
  background: #f08a24;
  color: #1f2933;
}

.notice-success { background: #2f9e44; color: #ffffff; }
.notice-warning { background: rgba(250, 176, 5, 0.85); }
.notice-error   { background: #c9374a; color: #fff; }
.link           { color: #1769ff; }
.card           { background: #eef3fb; color: #1f2933; }
EOF
cat >config/app.yml <<'EOF'
server:
  host: 0.0.0.0
  port: 8080
  workers: 4
logging:
  level: info
  file: /var/log/demo/app.log
cache:
  enabled: true
  ttl: 300
features:
  search: true
  export: false
EOF
cat >config/app.old.yml <<'EOF'
server:
  host: 127.0.0.1
  port: 8080
  workers: 2
logging:
  level: debug
  file: /var/log/demo/app.log
cache:
  enabled: false
features:
  search: true
EOF
printf '# Demo project\n\nSmall static site used to show Werkterm.\n' >README.md
printf 'node_modules/\n*.log\n' >.gitignore
printf '<svg xmlns="http://www.w3.org/2000/svg"/>\n' >assets/logo.svg
git init -q -b main
git -c user.name=demo -c user.email=demo@example.com add .
git -c user.name=demo -c user.email=demo@example.com commit -qm "Initial demo project"
printf '\n.footer { color: #7b8794; }\n' >>style.css   # one uncommitted change for "git status"

# Data folder pointer and saved sessions (formats as in src-tauri/src/data_dir.rs and sessions/mod.rs).
CONFIG=$DEMO_HOME/.config/de.werklade.werkterm
mkdir -p -- "$CONFIG"
printf '{"version":1,"dataDir":"%s"}\n' "$CONFIG" >"$CONFIG/data-location.json"
# The monitoring bar shows the real host name, user and drives: off in the demo profile.
printf '{\n  "monitoring": false\n}\n' >"$CONFIG/settings.json"
python3 - "$CONFIG/sessions.json" <<'EOF'
import json, sys
def s(i, name, folder, host, user):
    return {"kind": "ssh", "id": f"demo-{i}", "name": name, "folder": folder, "host": host,
            "port": 22, "user": user, "auth": {"type": "default"}, "source": None}
sessions = [s(1, "Web server", "Production", "web.example.com", "deploy"),
            s(2, "Database", "Production", "db.example.com", "admin"),
            s(3, "Mail relay", "Production", "mail.example.com", "admin"),
            s(4, "Staging", "Testing", "staging.example.com", "deploy"),
            s(5, "Build agent", "Testing", "build.example.com", "ci"),
            s(6, "Router", "Network", "192.0.2.1", "admin"),
            s(7, "NAS", "Network", "nas.example.com", "backup")]
with open(sys.argv[1], "w") as f:
    json.dump({"version": 1, "sessions": sessions}, f, indent=2)
EOF

# Wayland (Ubuntu default): run through XWayland when xdotool can then set the window size.
BACKEND=""
if command -v xdotool >/dev/null && [[ -n ${WAYLAND_DISPLAY:-} && -n ${DISPLAY:-} ]]; then
  BACKEND=x11
fi

# --- start ------------------------------------------------------------------------------------
# A clean environment: only what the desktop session needs, nothing from the real profile.
env -i \
  HOME="$DEMO_HOME" USER=demo LOGNAME=demo SHELL=/bin/bash PATH=/usr/local/bin:/usr/bin:/bin \
  LANG=en_US.UTF-8 LANGUAGE=en \
  XDG_CONFIG_HOME="$DEMO_HOME/.config" XDG_DATA_HOME="$DEMO_HOME/.local/share" \
  XDG_CACHE_HOME="$DEMO_HOME/.cache" XDG_RUNTIME_DIR="${XDG_RUNTIME_DIR:-}" \
  DISPLAY="${DISPLAY:-}" WAYLAND_DISPLAY="${WAYLAND_DISPLAY:-}" XAUTHORITY="${XAUTHORITY:-}" \
  DBUS_SESSION_BUS_ADDRESS="${DBUS_SESSION_BUS_ADDRESS:-}" ${BACKEND:+"GDK_BACKEND=$BACKEND"} \
  "$APP" >"$ROOT/app.log" 2>&1 </dev/null &
disown

if command -v xdotool >/dev/null && [[ -n ${DISPLAY:-} ]]; then
  if win=$(timeout 20 xdotool search --sync --name '^Werkterm v' | head -1) && [[ -n $win ]]; then
    sleep 2
    xdotool windowsize "$win" 1600 900
    echo "Fenster auf 1600 x 900 gesetzt."
  else
    echo "Fenster nicht gefunden: von Hand auf 1600 x 900 ziehen."
  fi
else
  echo "xdotool fehlt (sudo apt install xdotool) oder kein X11: Fenster von Hand auf 1600 x 900 ziehen."
fi
echo "Werkterm läuft mit dem Demo-Profil $DEMO_HOME (Protokoll: $ROOT/app.log)."
echo "Danach aufräumen: bash $0 --clean"
