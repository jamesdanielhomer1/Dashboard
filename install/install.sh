#!/usr/bin/env bash
# Installs, updates or removes the dashboard on this server. Run it with sudo.
#
#   sudo ./install.sh                         you may sign in; opens on this server only
#   sudo ./install.sh --user NAME             someone else may sign in instead
#   sudo ./install.sh --listen ADDRESS:PORT   also open it on this network or VPN address
#   sudo ./install.sh --remove                take it off, keeping settings and history
#   sudo ./install.sh --remove --purge        take off everything
#
# Running it again updates the program. Your settings and certificate are kept. If the new
# version does not answer within a minute, the previous one is put back.
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
PROGRAM=/usr/local/bin/mainlib
SETTINGS=/etc/mainlib
UNITS=/etc/systemd/system

say() { echo "  $*"; }
stop() { echo "Not installed: $*" >&2; exit 1; }

USER_NAME="${SUDO_USER:-}"
LISTEN=""
BINARY="$HERE/mainlib"
REMOVE=no
PURGE=no
while [ $# -gt 0 ]; do
  case "$1" in
    --user) USER_NAME="${2:?--user needs a name}"; shift ;;
    --listen) LISTEN="${2:?--listen needs an address and port}"; shift ;;
    --binary) BINARY="${2:?--binary needs a file}"; shift ;;
    --remove) REMOVE=yes ;;
    --purge) PURGE=yes ;;
    *) stop "unknown option $1" ;;
  esac
  shift
done

[ "$(id -u)" = 0 ] || stop "run it with sudo"

if [ "$REMOVE" = yes ]; then
  # Plugins first, while the program that knows them is still here
  for plugin in /usr/local/lib/mainlib/plugins/*/; do
    [ -d "$plugin" ] || continue
    "$PROGRAM" plugin remove "$(basename "$plugin")" >/dev/null || true
  done
  systemctl stop 'mainlib-plugin-*' 2>/dev/null || true
  rm -rf /usr/local/lib/mainlib "$UNITS"/mainlib-plugin-* "$UNITS"/*.target.wants/mainlib-plugin-*
  systemctl disable --now mainlib.service mainlib-helper.socket mainlib-watch.socket 2>/dev/null || true
  systemctl stop 'mainlib-session@*' 'mainlib-act@*' 'mainlib-watch@*' 2>/dev/null || true
  rm -f "$UNITS/mainlib-session@.socket" "$UNITS/mainlib-session@.service"
  rm -f "$UNITS/mainlib-act@.socket" "$UNITS/mainlib-act@.service"
  rm -f "$UNITS/mainlib.service" "$UNITS/mainlib-helper.socket" "$UNITS/mainlib-helper@.service"
  rm -f "$UNITS/mainlib-watch.socket" "$UNITS/mainlib-watch@.service"
  rm -f "$PROGRAM" "$PROGRAM.previous" /etc/pam.d/mainlib /run/mainlib-helper.sock /run/mainlib-watch.sock
  systemctl daemon-reload
  if [ "$PURGE" = yes ]; then
    rm -rf "$SETTINGS" /var/lib/mainlib /var/lib/mainlib-helper
    userdel mainlib 2>/dev/null || true
    echo "The dashboard, its settings and its history are gone."
    echo "People's own dashboards, and what they made with plugins, stay in their home folders"
    echo "and in /var/lib/dashboard-plugins."
  else
    echo "The dashboard is off this server. Settings stay in $SETTINGS, history in /var/lib/mainlib."
    echo "Plugins were removed too. What people made with them stays in their home folders"
    echo "and in /var/lib/dashboard-plugins."
  fi
  exit 0
fi

# What this server must have
[ -d /run/systemd/system ] || stop "this server does not run systemd"
[ -f "$BINARY" ] || stop "the program is missing: $BINARY"
"$BINARY" version >/dev/null 2>&1 || stop "the program does not run here. It needs glibc 2.31 or newer, PAM, and the right processor type ($(uname -m))"
if [ -e /etc/pam.d/common-auth ]; then
  AUTH=common-auth ACCOUNT=common-account          # Debian, Ubuntu, openSUSE
elif [ -e /etc/pam.d/system-auth ]; then
  AUTH=system-auth ACCOUNT=system-auth             # Fedora, Red Hat, Arch
else
  stop "no known login rules in /etc/pam.d"
fi
if [ ! -e "$SETTINGS/config.yaml" ]; then
  [ -n "$USER_NAME" ] || stop "say who may sign in: --user NAME"
  id "$USER_NAME" >/dev/null 2>&1 || stop "there is no Linux user called $USER_NAME"
fi

# Settings are checked by the new program before anything on this server changes
NEW_SETTINGS=""
if [ ! -e "$SETTINGS/config.yaml" ]; then
  NEW_SETTINGS="$(mktemp)"
  trap 'rm -f "$NEW_SETTINGS"' EXIT
  # An address that means "every address" takes the place of 127.0.0.1 on the same port
  awk -v user="$USER_NAME" -v listen="$LISTEN" '
    $0 == "  - alex" { print "  - " user; next }
    $0 == "  - 127.0.0.1:8443" && listen != "" {
      if (listen != "0.0.0.0:8443" && listen != "[::]:8443" && listen != $2) print
      print "  - '\''" listen "'\''"; next
    }
    { print }' "$HERE/config.example.yaml" >"$NEW_SETTINGS"
fi
"$BINARY" check-config --config "${NEW_SETTINGS:-$SETTINGS/config.yaml}" >/dev/null || stop "$(
  if [ -n "$NEW_SETTINGS" ]; then echo "check the name and address you gave"; else echo "fix $SETTINGS/config.yaml, then run this again"; fi)"

echo "Installing the dashboard"
id mainlib >/dev/null 2>&1 || useradd --system --user-group --no-create-home --home-dir /nonexistent --shell "$(command -v nologin || echo /bin/false)" mainlib
UPDATE=no
if [ -e "$PROGRAM" ]; then
  UPDATE=yes
  cp -p "$PROGRAM" "$PROGRAM.previous"
fi
install -m 0755 "$BINARY" "$PROGRAM.new"
mv "$PROGRAM.new" "$PROGRAM"
command -v restorecon >/dev/null && restorecon "$PROGRAM" || true

umask 022
install -d -m 0755 "$SETTINGS"
install -d -m 0750 -g mainlib "$SETTINGS/tls"
if [ -n "$NEW_SETTINGS" ]; then
  install -m 0640 -g mainlib "$NEW_SETTINGS" "$SETTINGS/config.yaml"
  say "settings: $SETTINGS/config.yaml ($USER_NAME may sign in)"
elif [ -n "$LISTEN" ]; then
  say "kept your settings; add $LISTEN under listen in $SETTINGS/config.yaml yourself"
fi

# The list of services is there to fill in; an update leaves it alone
[ -e "$SETTINGS/services.yaml" ] || install -m 0644 "$HERE/services.example.yaml" "$SETTINGS/services.yaml"

if [ ! -e "$SETTINGS/tls/cert.pem" ]; then
  NAME="$(uname -n)"
  ADDRESS="${LISTEN%:*}"
  ADDRESS="${ADDRESS#[}"
  # shellcheck disable=SC2086
  "$PROGRAM" make-cert "$NAME" "$NAME.local" localhost 127.0.0.1 ::1 ${ADDRESS%]}
  chgrp mainlib "$SETTINGS/tls/key.pem"
  chmod 0640 "$SETTINGS/tls/key.pem"
  chmod 0644 "$SETTINGS/tls/cert.pem"
  say "made an HTTPS certificate"
fi

cat >/etc/pam.d/mainlib <<EOF
# Password check for the dashboard. It follows this server's own login rules.
auth     required  pam_nologin.so
auth     include   $AUTH
account  required  pam_nologin.so
account  include   $ACCOUNT
EOF

for unit in mainlib.service mainlib-helper.socket mainlib-helper@.service mainlib-watch.socket mainlib-watch@.service mainlib-session@.socket mainlib-session@.service mainlib-act@.socket mainlib-act@.service; do
  install -m 0644 "$HERE/$unit" "$UNITS/$unit"
done
systemctl daemon-reload
systemctl reset-failed mainlib.service 2>/dev/null || true
systemctl enable --quiet mainlib-helper.socket mainlib-watch.socket mainlib.service
systemctl restart mainlib-helper.socket mainlib-watch.socket mainlib.service

# The first address in the settings, as the program reads it
answers() {
  local at host
  read -r at <<<"$("$PROGRAM" addresses)"
  host="${at%:*}"
  host="${host#[}"
  systemctl is-active --quiet mainlib.service && (exec 3<>"/dev/tcp/${host%]}/${at##*:}") 2>/dev/null
}
for _ in $(seq 60); do
  if answers; then
    echo "Ready"
    for at in $("$PROGRAM" addresses); do
      # An address for "every address" is not one you can open; this server's name is
      case "$at" in 0.0.0.0:* | "[::]":*) at="$(uname -n):${at##*:}" ;; esac
      say "https://$at"
    done
    say "The first time, your browser warns about the certificate. Compare its SHA-256 fingerprint:"
    say "$("$PROGRAM" fingerprint)"
    if [ -z "$LISTEN" ] && [ "$UPDATE" = no ]; then
      say "It is open on this server only. From another computer, first run:"
      say "ssh -L 8443:127.0.0.1:8443 $USER_NAME@$(uname -n)   and open https://localhost:8443"
    fi
    exit 0
  fi
  # systemd gives up after five tries, and then there is nothing left to wait for
  if systemctl is-failed --quiet mainlib.service; then break; fi
  sleep 1
done

journalctl -u mainlib.service -n 15 --no-pager >&2 || true
if [ "$UPDATE" = yes ]; then
  mv "$PROGRAM.previous" "$PROGRAM"
  systemctl reset-failed mainlib.service 2>/dev/null || true
  systemctl restart mainlib-helper.socket mainlib-watch.socket mainlib.service
  stop "the new version did not answer, so the previous one is back"
fi
stop "it did not answer; the reason should be in the lines above"
