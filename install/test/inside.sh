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
sed -i 's/type: system/type: nonsense/' "$MINE"
has "$(get dashboards)" 'type: use one of' "a mistake in the file is named"
has "$(get dashboards/overview)" '"type":"system"' "and the last good version is shown"
sed -i 's/type: nonsense/type: system/' "$MINE"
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

echo "- What runs on this server"
# Waits until the page is told this, for at most 15 seconds
told() { for _ in $(seq 15); do SEEN="$(get capabilities)"; [[ "$SEEN" == *"$1"* ]] && break; sleep 1; done; has "${SEEN:0:100000}" "$1" "$2" | cut -c1-300; [[ "$SEEN" == *"$1"* ]] || FAILED=1; }
# The first seconds of a log, as the page gets it
log_of() { timeout 4 curl -skN --http1.1 --noproxy '*' -b /tmp/cookie -H "Origin: $AT" -H 'Connection: Upgrade' -H 'Upgrade: websocket' -H 'Sec-WebSocket-Version: 13' -H 'Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==' "$AT/api/logs?of=$1" | tr -d '\0'; }
sign_in pat right-pat >/dev/null
ok "$(stat -c '%a %U' /run/mainlib-watch.sock)" "600 mainlib" "the watcher's socket is private"
ok "$(setpriv --reuid pat --regid pat --clear-groups bash -c 'exec 3<>/run/mainlib-watch.sock' >/dev/null 2>&1; echo $?)" 1 "other users cannot reach the watcher"
printf '[Unit]\nDescription=Fails on purpose\n[Service]\nExecStart=/bin/sh -c "echo a secret line; exit 7"\n' >/etc/systemd/system/broken.service
systemctl daemon-reload; systemctl start broken; sleep 1
told '"about":"Fails on purpose","boot":"static","memory":null,"name":"broken","pid":null,"restarts":0' "services are listed"
told '"state":"failed","why":"it ended with error 7"' "with why one failed"
told '"containers":{"details":null,"error":"Docker does not answer' "Docker that does not answer is an error of its own"
has "$(log_of service:broken)" "systemd-journal" "someone without the right to it does not see the log"
usermod -aG systemd-journal pat; call -b /tmp/cookie -o /dev/null -d '' "$AT/api/logout-all"; sleep 1; sign_in pat right-pat >/dev/null
has "$(log_of service:broken)" "a secret line" "and someone with the right does"
sleep 1; ok "$(pgrep -c journalctl)" 0 "nothing stays behind when the page closes"
printf 'version: 1\nservices:\n  - {name: Itself, web: "https://127.0.0.1:8443"}\n' >/etc/mainlib/services.yaml
told '"name":"Itself","of":null,"pages":[{"host":"127.0.0.1","local":false,"ms":' "a service in the file is found with its page"
echo 'oops: 1' >>/etc/mainlib/services.yaml
told '"problem":"' "a mistake in that file is told"
has "$(get capabilities)" '"name":"Itself"' "and the last good list stays"
systemctl stop mainlib-watch.socket 'mainlib-watch@*'
told '"containers":{"details":null,"error":"the watcher did not answer' "without the watcher, only what needs it is missing"
has "$(get capabilities)" '"name":"broken"' "and services are still there"
systemctl start mainlib-watch.socket
rm /run/docker.sock
told '"containers":{"details":null,"metrics":[],"state":"absent"}' "it comes back, and says when there is no Docker"

echo "- Doing things"
settings 's/^  - pat$/  - pat\n  - root/'
printf '[Service]\nExecStartPre=/bin/sh -c "sleep 1; echo x >>/run/starts"\nExecStart=/bin/sleep 9999\n' >/etc/systemd/system/demo.service
systemctl daemon-reload; systemctl start demo
starts() { wc -l </run/starts | tr -d ' '; }
act() { call -b /tmp/cookie -d "{\"id\":\"$1\",\"op\":\"service.restart\",\"target\":\"demo\",\"confirm\":true${2:+,\"password\":\"$2\"}}" "$AT/api/actions"; }
sign_in pat right-pat >/dev/null; told '"name":"demo"' "a new service shows"
if command -v sudo >/dev/null; then
  # sudo tells who may use it only after the right password.
  has "$(act by-hand-1)" '"needs":"password"' "someone without rights is asked for a password"
  has "$(act by-hand-1 right-pat)" 'not in the sudoers file' "and then refused by sudo, with the reason"
else
  has "$(get 'actions?of=service:demo')" '"ready":"no"' "someone without rights gets no button"
  has "$(act by-hand-1)" 'sudo is not on this server' "and is refused by the server, with the reason"
fi
ok "$(starts)" 1 "and nothing happened"
ok "$(ps -o user= -p "$(systemctl show -p MainPID --value "mainlib-act@$PAT.service")" | tr -d ' ')" pat "their actions run as them"
ok "$(setpriv --reuid kim --regid kim --clear-groups bash -c "exec 3<>/run/mainlib-session/$PAT-act.sock" >/dev/null 2>&1; echo $?)" 1 "other users cannot reach that process"
sign_in root right-root >/dev/null
act first-click >/tmp/one & act second-click >/tmp/two; wait $!
ok "$(starts)" 2 "two clicks run one restart"
has "$(cat /tmp/one /tmp/two)" 'demo is running.' "and it says how the service is now"
has "$(cat /tmp/one /tmp/two)" 'just being restarted' "and that the other click was one too many"
AGENT="$(mainlib agent add scout --user root | grep -o 'mainlib_[0-9a-f]*')"
says() { MAINLIB_KEY="$AGENT" setpriv --reuid kim --regid kim --clear-groups mainlib run "$@" 2>&1; }
has "$(says list services)" '"demo"' "an agent looks with its key"
has "$(says 'do' service.restart demo 'why=a test')" '"state": "waiting"' "and asks before it does something"
sleep 1; ok "$(starts)" 2 "which does nothing"
REQUEST="$(says requests | grep -o '"r[0-9]*"' | tr -d '"')"
has "$(call -b /tmp/cookie -d '{"allow":true}' "$AT/api/requests/$REQUEST")" 'demo is running.' "until a person allows it"
ok "$(starts)" 3 "and then once"
has "$(get log)" 'agent scout, allowed' "the action log names the agent"
ok "$(as_web ls /etc/mainlib/agent-keys)" 2 "the web service cannot read the keys"
mainlib agent remove scout >/dev/null
ok "$(ls /etc/mainlib/agent-keys)" "" "removing an agent removes its key"
shell_of() { timeout 3 curl -skN --http1.1 --noproxy '*' -b /tmp/cookie -H "Origin: $AT" -H 'Connection: Upgrade' -H 'Upgrade: websocket' -H 'Sec-WebSocket-Version: 13' -H 'Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==' "$AT/api/terminal?columns=80&rows=24" | tr -d '\0'; }
sign_in pat right-pat >/dev/null
SHELL_SAYS="$(shell_of)"
has "$SHELL_SAYS" '$' "a terminal opens and shows the prompt"
sleep 1; ok "$(ps -u pat -o tty= | grep -c pts)" 0 "its shell ends when the page closes"
settings 's/^terminal: true/terminal: false/'
has "$(shell_of)" 'switched off' "and it can be switched off"
settings 's/^terminal: false/terminal: true/; /^  - root$/d'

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
