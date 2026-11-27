#!/usr/bin/env bash
# Runs the Linux rows on a Landlock-enabled host with nix and docker: landlock
# natively, then the bwrap fallback and neither in a container that denies the
# landlock syscalls. The container runs the host-built binary and bwrap from a
# read-only /nix/store mount.
set -euo pipefail
nix() { command nix --extra-experimental-features 'nix-command flakes' "$@"; }

spike=$(cd "$(dirname "$0")/.." && pwd)
image=debian:bookworm-slim
export CARGO_HOME=$spike/cargo-home CARGO_TARGET_DIR=$spike/target-host
bin=$CARGO_TARGET_DIR/debug/preload-sandbox-spike

nix shell nixpkgs#cargo nixpkgs#rustc nixpkgs#gcc -c env RUSTFLAGS='-D warnings' cargo build --manifest-path "$spike/Cargo.toml"
bwrap_dir=$(nix build --no-link --print-out-paths nixpkgs#bubblewrap)/bin

status=0
echo "== landlock: bwrap installed, native"
PATH=$bwrap_dir:$PATH "$bin" landlock || status=1

row() {
  local expect=$1 path=$2
  echo "== $expect: PATH=$path, docker run --security-opt seccomp=linux/no-landlock.json"
  docker run --rm --security-opt seccomp="$spike/linux/no-landlock.json" \
    -v /nix/store:/nix/store:ro -v "$spike:$spike:ro" -e PATH="$path" "$image" \
    setpriv --reuid=1000 --regid=1000 --clear-groups "$bin" "$expect"
}

base=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin
row bwrap "$bwrap_dir:$base" || status=1
row none "$base" || status=1
exit $status
