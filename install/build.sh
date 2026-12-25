#!/usr/bin/env bash
# Builds the program into dist/, ready to copy to a server.
# It builds inside Ubuntu 20.04, so the result also runs on older Linux versions (glibc 2.31
# and newer). Needs Docker and Rust. Your own Rust is used inside the container.
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p dist target/dist
cargo fetch --locked
docker build -q -t mainlib-build --network host --build-arg http_proxy --build-arg https_proxy - <<'EOF'
FROM ubuntu:20.04
RUN apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq gcc libc6-dev libpam0g-dev make >/dev/null
EOF
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/src:ro" -v "$PWD/target/dist:/out" \
  -v "${CARGO_HOME:-$HOME/.cargo}:/cargo" -v "${RUSTUP_HOME:-$HOME/.rustup}:/rustup:ro" \
  -e CARGO_HOME=/cargo -e RUSTUP_HOME=/rustup -e HOME=/tmp -w /src mainlib-build \
  /cargo/bin/cargo build --release --locked --offline --target-dir /out
cp target/dist/release/mainlib dist/
# Every plugin, in a folder of its own: plugin.yaml, web and the program
rm -rf dist/plugins
for from in plugins/*/; do
  [ -d "$from" ] || continue
  to="dist/$from"
  mkdir -p "$to"
  cp -r "$from/plugin.yaml" "$from/web" "$to"
  program="$(sed -n 's/^program: *//p' "$from/plugin.yaml")"
  [ -z "$program" ] || cp "target/dist/release/$program" "$to"
done
cp install/install.sh install/sandbox.sh install/*.example.yaml install/mainlib* dist/
echo "Built. Copy the dist folder to the server and run: sudo ./install.sh"
