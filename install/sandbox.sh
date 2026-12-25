#!/usr/bin/env bash
# Tries the dashboard in a container, without installing it on this server. It needs only Docker,
# so it also works where install.sh does not, such as Unraid. Run it inside dist.
#
#   bash sandbox.sh                      start it; only this server itself can open it
#   ADDRESS=192.0.2.10 bash sandbox.sh   also let others on that network address open it
#   bash sandbox.sh remove               take away the container and its image
#
# Starting it again begins afresh. PORT=9000 in front uses another port than 18443.
set -euo pipefail
cd "$(dirname "$0")"
NAME=dashboard-sandbox
ADDRESS="${ADDRESS:-127.0.0.1}"
PORT="${PORT:-18443}"

stop() { echo "$*" >&2; exit 1; }
inside() { docker exec "$NAME" "$@"; }

docker info >/dev/null 2>&1 || stop "Docker does not answer. Is it running, and may you use it?"
case "${1:-start}" in
  start) ;;
  remove)
    docker rm -f "$NAME" >/dev/null 2>&1 || true
    docker image rm "$NAME" >/dev/null 2>&1 || true
    echo "The sandbox is gone."
    exit 0
    ;;
  *) stop "Use: bash sandbox.sh [remove]" ;;
esac
[ -f mainlib ] || stop "The program is not here. Build it with install/build.sh, then run this inside dist."
[ "$(uname -m)" = x86_64 ] || [ "$(uname -m)" = aarch64 ] || stop "There is no sandbox for this processor type."

# Kept as an image, so that only the first time downloads anything
if ! docker image inspect "$NAME" >/dev/null 2>&1; then
  echo "Preparing a small Ubuntu. This happens once."
  docker rm -f "$NAME-setup" >/dev/null 2>&1 || true
  docker run --name "$NAME-setup" ubuntu:24.04 sh -c 'apt-get update -qq &&
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq systemd systemd-sysv curl procps sudo nano &&
    apt-get clean' >/dev/null 2>&1 ||
    { docker logs --tail 5 "$NAME-setup" >&2; docker rm "$NAME-setup" >/dev/null; stop "Ubuntu could not be prepared."; }
  docker commit "$NAME-setup" "$NAME" >/dev/null
  docker rm "$NAME-setup" >/dev/null
fi

docker rm -f "$NAME" >/dev/null 2>&1 || true
# Not --privileged, which would hand over the drives of this server. systemd needs SYS_ADMIN and
# mounts, though, so this keeps mistakes in, but not someone who gets in and means harm.
docker run -d --name "$NAME" --hostname sandbox --cgroupns=private \
  --cap-add SYS_ADMIN --security-opt seccomp=unconfined --security-opt apparmor=unconfined \
  --security-opt systempaths=unconfined --memory 2g --pids-limit 1000 \
  -e container=docker --tmpfs /run --tmpfs /tmp:exec -p "$ADDRESS:$PORT:8443" "$NAME" \
  sh -c 'if [ -e /sys/fs/cgroup/cgroup.controllers ]; then mount -o remount,rw /sys/fs/cgroup
    else umount -R /sys/fs/cgroup; mount -t cgroup2 none /sys/fs/cgroup; fi; exec /sbin/init' >/dev/null
for _ in $(seq 30); do
  inside systemctl is-system-running 2>/dev/null | grep -qE 'running|degraded' && break
  sleep 1
done

PASSWORD="$(od -An -N8 -tx1 /dev/urandom | tr -d ' \n')"
inside useradd -m -s /bin/bash -G sudo,systemd-journal tester
echo "tester:$PASSWORD" | docker exec -i "$NAME" chpasswd
docker cp . "$NAME:/opt/dashboard" >/dev/null 2>&1
# Files from a Windows share may have lost the right to run
inside sh -c 'chmod +x /opt/dashboard/mainlib /opt/dashboard/plugins/*/mainlib-*'
inside bash /opt/dashboard/install.sh --user tester --listen 0.0.0.0:8443 >/dev/null ||
  stop "It did not start. The reason should be in the lines above."
docker exec -i "$NAME" sh -c 'umask 022; cat >/etc/systemd/system/practice.service' <<'UNIT'
[Unit]
Description=For practice, safe to stop and restart
[Service]
ExecStart=/bin/sh -c 'while true; do echo "Still here"; sleep 10; done'
UNIT
inside sh -c 'systemctl daemon-reload; systemctl start practice'

echo "Ready"
if [ "$ADDRESS" = 127.0.0.1 ]; then
  echo "  1. On your own computer, run this and leave it open, with your name and this server's address:"
  echo "     ssh -L $PORT:127.0.0.1:$PORT NAME@SERVER"
  echo "  2. Open https://localhost:$PORT"
else
  echo "  1. Everyone on your network can reach it now, and needs the password below to get in"
  echo "  2. Open https://$ADDRESS:$PORT"
fi
echo "  3. Sign in as tester with the password $PASSWORD"
echo "The browser warns about the certificate. Its SHA-256 fingerprint should be:"
echo "  $(inside mainlib fingerprint)"
echo "When you are done: bash sandbox.sh remove"
