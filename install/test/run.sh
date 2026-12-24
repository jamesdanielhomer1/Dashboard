#!/usr/bin/env bash
# Tries the installer in a container of another Linux version.
# Usage: bash install/test/run.sh IMAGE PROGRAM
# The folder "plugins" beside PROGRAM is tried too, as install/build.sh leaves it.
# IMAGE must start systemd and have curl; Dockerfile here makes one from Debian or Ubuntu.
set -euo pipefail
IMAGE="${1:?say which image}"
PROGRAM="$(realpath "${2:?say which program file}")"
cd "$(dirname "$0")/.."
ID="$(docker run -d --rm --privileged --cgroupns=private --network none \
  -e container=docker --tmpfs /run --tmpfs /tmp:exec -v "$PWD:/dashboard:ro" "$IMAGE" \
  sh -c 'if [ ! -e /sys/fs/cgroup/cgroup.controllers ]; then
    umount -R /sys/fs/cgroup; mount -t cgroup2 none /sys/fs/cgroup; fi; exec /sbin/init')"
# New systemd versions need the newer kind of cgroups, which not every computer offers by default.
trap 'docker kill "$ID" >/dev/null' EXIT
for _ in $(seq 30); do
  docker exec "$ID" systemctl is-system-running 2>/dev/null | grep -qE 'running|degraded' && break
  sleep 1
done
# The install folder with the program in it, the way it is unpacked on a server
docker exec "$ID" sh -c 'cp -r /dashboard /opt/dashboard'
docker cp -q "$PROGRAM" "$ID:/opt/dashboard/mainlib"
docker cp -q "$(dirname "$PROGRAM")/plugins" "$ID:/opt/dashboard/plugins"
docker exec "$ID" bash /opt/dashboard/test/inside.sh
