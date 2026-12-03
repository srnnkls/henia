#!/usr/bin/env bash
# Runs the spike in Linux containers: landlock, bwrap fallback, and neither.
set -euo pipefail

spike=$(cd "$(dirname "$0")/.." && pwd)
image=rust:latest
deb=bubblewrap_0.12.0-1~deb13u1_arm64.deb
out=$spike/target-linux
mkdir -p "$out"

# Containers here cannot reach the Debian mirror; fetch on the host and fetch crates into the host registry.
[[ -f $out/$deb ]] || curl -fsSL -o "$out/$deb" "http://deb.debian.org/debian/pool/main/b/bubblewrap/$deb"
(cd "$spike" && cargo fetch --target aarch64-unknown-linux-gnu)

mounts=(-v "$spike:/spike" -v "$HOME/.cargo/registry:/usr/local/cargo/registry:ro" -e CARGO_TARGET_DIR=/spike/target-linux -w /spike)
docker run --rm "${mounts[@]}" "$image" \
  env RUSTFLAGS='-D warnings' cargo build --offline

row() {
  local expect=$1 install=$2
  shift 2
  echo "== $expect: bwrap $install, docker run $*"
  docker run --rm "${mounts[@]}" "$@" "$image" sh -c "
    [ $install = installed ] && dpkg -i /spike/target-linux/$deb >/dev/null
    exec setpriv --reuid=1000 --regid=1000 --clear-groups /spike/target-linux/debug/preload-sandbox-spike $expect"
}

status=0
row landlock installed || status=1
row bwrap installed --security-opt seccomp="$spike/linux/no-landlock.json" || status=1
row none absent --security-opt seccomp="$spike/linux/no-landlock.json" || status=1
exit $status
