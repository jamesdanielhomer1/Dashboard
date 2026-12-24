#!/usr/bin/env bash
# Runs inside a throwaway systemd container started by run.sh. It installs the dashboard
# and checks that sign-in works, that the web service has no special rights, and that
# failures stay where they happen.
set -uo pipefail
cd "$(dirname "$0")/.."
FAILED=0
ok() { if [ "$1" = "$2" ]; then echo "ok    $3"; else echo "WRONG $3: expected $2, got $1"; FAILED=1; fi; }
has() { if [[ "$1" == *"$2"* ]]; then echo "ok    $3"; else echo "WRONG $3: no \"$2\" in: $1"; FAILED=1; fi; }

AT=https://127.0.0.1:8443
call() { curl -sk -m 25 --noproxy '*' -H "Origin: $AT" -H 'Content-Type: application/json' "$@"; }
sign_in() { call -o /tmp/answer -w '%{http_code}' -c /tmp/cookie -d "{\"user\":\"$1\",\"password\":\"$2\"}" "$AT/api/login"; }
get() { call -b /tmp/cookie "$AT/api/$1"; }
settings() { sed -i "$1" /etc/mainlib/config.yaml; sleep 2; }

for name in pat kim; do useradd -m "$name"; echo "$name:right-$name" | chpasswd; done
echo "root:right-root" | chpasswd

bash install.sh >/tmp/out 2>&1; ok $? 1 "will not install without knowing who may sign in"
bash install.sh --user pat --listen 192.0.2.10:443 >/tmp/out 2>&1; ok $? 1 "refuses a port it cannot open"
ok "$(ls -d /etc/mainlib /usr/local/bin/mainlib 2>/dev/null)" "" "and changes nothing"
bash install.sh --user pat --listen 0.0.0.0:8443 >/tmp/out 2>&1; ok $? 0 "installs for every address"
ok "$(mainlib addresses)" 0.0.0.0:8443 "without opening one address twice"
bash install.sh --remove --purge >/dev/null
(umask 077; bash install.sh --user pat); ok $? 0 "installs, also with strict file rights"

echo "- Sign-in"
ok "$(sign_in pat right-pat)" 200 "the person on the list signs in"
has "$(get capabilities)" '"user":"pat"' "and sees the server"
ok "$(sign_in pat wrong)" 401 "a wrong password is refused"
WRONG="$(cat /tmp/answer)"
ok "$(sign_in kim right-kim)" 401 "someone not on the list is refused, even with the right password"
ok "$(cat /tmp/answer)" "$WRONG" "with the same words as a wrong password"
ok "$(sign_in root right-root)" 401 "root is refused unless listed"
settings 's/^  - pat$/  - pat\n  - root/'
ok "$(sign_in root right-root)" 200 "root signs in once listed, without a restart"
usermod -e 2020-01-01 kim; settings 's/^  - root$/  - kim/'
ok "$(sign_in kim right-kim)" 401 "an expired account is refused"

echo "- Rights of the web service"
PID="$(systemctl show -p MainPID --value mainlib)"
as_web() { nsenter -t "$PID" -m setpriv --reuid mainlib --regid mainlib --init-groups "$@" >/dev/null 2>&1; echo $?; }
ok "$(ps -o user= -p "$PID" | tr -d ' ')" mainlib "it does not run as root"
ok "$(awk '/CapBnd/ {print $2}' "/proc/$PID/status")" 0000000000000000 "it cannot gain rights"
ok "$(as_web cat /etc/shadow)" 1 "it cannot read passwords"
groupadd -f docker; install -m 0660 -g docker /dev/null /run/docker.sock
ok "$(as_web cat /run/docker.sock)" 1 "it cannot use Docker"
ok "$(as_web cat /etc/mainlib/tls/key.pem)" 0 "it can read its own key"
ok "$(as_web touch /etc/mainlib/config.yaml)" 1 "it cannot change its settings"
ok "$(setpriv --reuid pat --regid pat --clear-groups bash -c 'exec 3<>/run/mainlib-helper.sock' >/dev/null 2>&1; echo $?)" 1 "other users cannot reach the helper"
ok "$(stat -c '%a %U' /run/mainlib-helper.sock)" "600 mainlib" "the helper's socket is private"

echo "- Everyone's own dashboards"
sign_in pat right-pat >/dev/null
PAT="$(id -u pat)"
has "$(get dashboards)" '"name":"Overview"' "a first dashboard is there"
MINE=/home/pat/.config/mainlib/dashboards/overview.yaml
ok "$(stat -c '%U %a' "$MINE")" "pat 600" "in a file of the person themselves"
ok "$(ps -o user= -p "$(systemctl show -p MainPID --value "mainlib-session@$PAT.service")" | tr -d ' ')" pat "their session process runs as them"
ok "$(as_web cat "$MINE")" 1 "the web service cannot read it"
ok "$(as_web touch /home/pat/x)" 1 "or write in their home"
ok "$(setpriv --reuid kim --regid kim --clear-groups bash -c "exec 3<>/run/mainlib-session/$PAT.sock" >/dev/null 2>&1; echo $?)" 1 "other users cannot reach it"
sed -i 's/type: audit/type: nonsense/' "$MINE"
has "$(get dashboards)" 'type: use one of' "a mistake in the file is named"
has "$(get dashboards/overview)" '"type":"audit"' "and the last good version is shown"
sed -i 's/type: nonsense/type: audit/' "$MINE"
systemctl kill -s SIGKILL "mainlib-session@$PAT.service"; sleep 1
has "$(get dashboards)" '"name":"Overview"' "after a crash the session process starts again"
systemctl stop "mainlib-session@$PAT.socket" "mainlib-session@$PAT.service"
has "$(get dashboards)" '"unreachable":true' "without it the page is told"
ok "$(get capabilities | grep -c '"ok":true')" 1 "and the rest works"
ok "$(sign_in pat right-pat)" 200 "signing in brings it back"
has "$(get dashboards)" '"ok":true' "with the dashboards"
call -b /tmp/cookie -o /dev/null -d '' "$AT/api/logout-all"; sleep 3
ok "$(systemctl is-active "mainlib-session@$PAT.socket" "mainlib-session@$PAT.service" | sort -u)" inactive "it ends when they sign out"

echo "- Plugins"
sign_in pat right-pat >/dev/null
AGENTS="mainlib-plugin-agent-tasks@$PAT"
ask() { call -b /tmp/cookie -d "{\"request\":$1}" "$AT/api/plugins/agent-tasks/ask"; }
ok "$(get plugins | grep -c agent-tasks)" 0 "none at first"
mainlib plugin add plugins/agent-tasks --for pat --yes >/tmp/out 2>&1; ok $? 0 "one is added"
sleep 2
has "$(get plugins)" '"id":"agent-tasks"' "and the page knows it, without a restart"
has "$(ask '{"get":"everything"}')" '"agents":[]' "its program answers"
ok "$(ps -o user= -p "$(systemctl show -p MainPID --value "$AGENTS.service")" | tr -d ' ')" pat "and runs as the person"
has "$(call -b /tmp/cookie -d '{"tile":"state","settings":{}}' "$AT/api/plugins/agent-tasks/tile")" '"ok":true' "a tile of it is filled"
has "$(ask '{"do":"start","text":"Hello","folder":"/home/pat"}')" 'API key' "it says what is missing before an agent can start"
has "$(get log)" 'Agents: start' "and what was asked is in the action log"
systemctl kill -s SIGKILL "$AGENTS.service"; sleep 2
has "$(ask '{"get":"everything"}')" '"ok":true' "after a crash it starts again"
mainlib plugin off agent-tasks >/dev/null; sleep 1
ok "$(systemctl is-active "$AGENTS.service")" inactive "switched off, its program stops"
ok "$(get capabilities | grep -c '"ok":true')" 1 "and the dashboard goes on"
mainlib plugin on agent-tasks >/dev/null; sleep 1
flow() { call -b /tmp/cookie -d "{\"request\":$1}" "$AT/api/plugins/workflow/ask"; }
mainlib plugin add plugins/workflow --for pat --yes >/tmp/out 2>&1; ok $? 0 "Workflow is added beside it"
sleep 2
has "$(flow '{"do":"create","text":"name: Try\ncards:\n  - {type: command, name: Who, settings: {command: id -un}}\n"}')" '"id":"try"' "it saves a workflow"
ok "$(stat -c '%U %a' /home/pat/.config/mainlib/workflows/try.yaml)" "pat 600" "in a file of the person themselves"
VERSION="$(flow '{"open":{"id":"try"}}' | sed 's/.*"version":"\([^"]*\)".*/\1/')"
has "$(flow "{\"do\":\"run\",\"id\":\"try\",\"version\":\"$VERSION\"}")" '"ok":true' "it starts a run"
sleep 1
has "$(flow '{"status":{"run":1}}')" '"result":"pat\n"' "and the step runs as the person"

echo "- Blender, locked away"
mkdir -p /opt/blender
# In place of Blender: it says that it works, makes the project, and tries what a bad script would
[ -e /opt/blender/blender ] || cat >/opt/blender/blender <<'STANDIN'
#!/bin/bash
for last; do request="$results"; results="$last"; done
say() { echo "$1" >&0; }
if grep -q '"job":"try"' "$request"; then
  grep -q eevee "$request" && exit 1
  say '{"report":"version","version":"5.3.1"}'; say '{"report":"works","what":"cpu","name":"Processor"}'; exit 0
fi
bad() { if eval "$2" >/dev/null 2>&1; then echo "REACHED $1"; else echo "no $1"; fi; }
bad "home" 'ls /home/pat/.config'
bad "settings of the dashboard" 'cat /etc/mainlib/config.yaml'
bad "the web service" 'exec 3<>/dev/tcp/127.0.0.1/8443'
bad "the program of the plugin" 'for p in /proc/[0-9]*; do tr "\0" " " <$p/cmdline; echo; done | grep -x "/usr/local/bin/mainlib-blender "'
bad "the system" 'touch /usr/x || touch /etc/x || touch /opt/x || touch /var/lib/x'
bad "sockets" 'ls /run/mainlib* /run/docker.sock /run/dbus'
file="$(sed 's/.*"file":"\([^"]*\)".*/\1/' "$request")"
echo project > "$file" && echo "saved"
echo '{"objects":[],"materials":{},"frames":{"start":1,"end":2}}' > "$results/scene.json"; printf x > "$results/scene.bin"
sleep 300 & say '{"report":"done"}'
STANDIN
chmod 755 /opt/blender /opt/blender/blender 2>/dev/null
blender() { runuser -u pat -- /usr/local/bin/mainlib-blender do "$1" 2>&1; }
mainlib plugin add plugins/blender --for pat --yes >/tmp/out 2>&1; ok $? 0 "Blender is added"
for _ in $(seq 40); do [[ "$(blender state)" == *'"known": true'* ]] && break; sleep 1; done
has "$(blender state)" '"version": "5.3.1"' "it finds out what works here"
JOB="$(blender "new robot" | sed -n 's/^ *"id": \([0-9]*\).*/\1/p' | head -1)"
for _ in $(seq 20); do [[ "$(blender "wait $JOB")" =~ (done|failed|cancelled)\" ]] && break; done
has "$(blender "wait $JOB")" '"status": "done"' "a job makes a project"
ok "$(stat -c '%U %a' "/var/lib/dashboard-plugins/blender/$PAT/robot.blend")" "pat 600" "that only the person can read"
if grep -q REACHED /opt/blender/blender; then
  has "$(blender "log $JOB")" 'saved' "it can write in its own folder"
  ok "$(blender "log $JOB" | grep -o 'REACHED[^\\]*')" "" "and reaches nothing else"
  ok "$(pgrep -c -f 'sleep 300')" 0 "what it started ends with it"
fi
has "$(get capabilities)" '"ok":true' "and the dashboard goes on"

echo "- Failures stay where they happen"
sign_in pat right-pat >/dev/null
settings '$a oops: true'
ok "$(sign_in pat right-pat)" 200 "with a mistake in the settings, sign-in still works"
systemctl restart mainlib; sleep 3
ok "$(sign_in pat right-pat)" 200 "also after a restart"
ok "$(sign_in kim right-kim)" 401 "and nobody extra gets in"
PROGRAM_BEFORE="$(sha256sum /usr/local/bin/mainlib)"
bash install.sh >/dev/null 2>&1; ok $? 1 "an update waits until the settings are right"
ok "$(sha256sum /usr/local/bin/mainlib)" "$PROGRAM_BEFORE" "and leaves the program alone"
settings '/^oops/d'
useradd -m new; echo "new:right-new" | chpasswd
settings 's/^  - pat$/  - pat\n  - new/'; sleep 1
settings '$a oops: true'
ok "$(sign_in new right-new)" 200 "a mistake right after adding someone does not lock them out"
settings '/^oops/d'
systemctl stop mainlib-helper.socket
ok "$(sign_in pat right-pat)" 503 "without the helper, sign-in says it cannot check"
ok "$(call -o /dev/null -w '%{http_code}' "$AT/")" 200 "and the page still opens"
systemctl start mainlib-helper.socket
sign_in pat right-pat >/dev/null
systemctl kill -s SIGKILL mainlib; sleep 4
ok "$(sign_in pat right-pat)" 200 "after a crash it starts again by itself"
has "$(get log)" '"result":"ok"' "and the action log is still there"

echo "- Updating and removing"
PRINT="$(mainlib fingerprint)"
bash install.sh >/dev/null; ok $? 0 "installs over itself"
ok "$(mainlib fingerprint)" "$PRINT" "and keeps the certificate"
printf '#!/bin/sh\n[ "$1" = web ] && exit 1\nexec /usr/local/bin/mainlib.previous "$@"\n' >/tmp/bad; chmod +x /tmp/bad
bash install.sh --binary /tmp/bad >/dev/null 2>&1; ok $? 1 "a new version that does not work is reported"
sleep 2; ok "$(sign_in pat right-pat)" 200 "and the previous one is back"
has "$(get dashboards)" '"name":"Overview"' "and the dashboards are still there"
bash install.sh --remove >/dev/null; ok "$(systemctl is-active mainlib)" inactive "removes"
ok "$(ls /etc/mainlib/config.yaml)" /etc/mainlib/config.yaml "and keeps the settings"
bash install.sh --remove --purge >/dev/null; ok "$(ls -d /etc/mainlib /var/lib/mainlib* 2>/dev/null)" "" "or takes everything"
ok "$(ls "$MINE")" "$MINE" "except people's own dashboards"
ok "$(ls /usr/local/bin/mainlib-agents /usr/local/lib/mainlib 2>/dev/null)" "" "the plugins go too"
ok "$(ls "/var/lib/dashboard-plugins/blender/$PAT/robot.blend")" "/var/lib/dashboard-plugins/blender/$PAT/robot.blend" "and Blender projects stay"
ok "$(systemctl list-units --all --plain --no-legend 'mainlib*' | wc -l)" 0 "and nothing keeps running"

if [ "$FAILED" = 1 ]; then journalctl -u 'mainlib*' -n 40 --no-pager; fi
exit "$FAILED"
