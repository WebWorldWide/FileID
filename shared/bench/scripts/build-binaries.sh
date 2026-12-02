#!/bin/sh
# Builds the engine, CLI and TUI release binaries of two trees and prints stripped sizes and build times.
# usage: build-binaries.sh <label> <tree> <scratch> <libFileIDAppleKit dir>
set -u
label="$1"; tree="$2"; scratch="$3"; kit="$4"
export PATH="$HOME/.rustup/toolchains/1.100-aarch64-apple-darwin/bin:$PATH" CARGO_HOME="$HOME/.cargo" RUSTUP_HOME="$HOME/.rustup"
export LIBRARY_PATH="$kit" CARGO_NET_OFFLINE=true CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=6
build() {
  name="$1"; dir="$2"; binary="$3"; shift 3
  export CARGO_TARGET_DIR="$scratch/target-$label-$name"
  rm -rf "$CARGO_TARGET_DIR"
  load_before=$(sysctl -n vm.loadavg | awk '{print $2}')
  start=$(date +%s)
  (cd "$tree/$dir" && cargo build --release --locked "$@") > "$scratch/build-$label-$name.log" 2>&1
  status=$?
  end=$(date +%s)
  load_after=$(sysctl -n vm.loadavg | awk '{print $2}')
  echo "$label $name status=$status seconds=$((end - start)) load_before=$load_before load_after=$load_after"
  if [ "$status" = 0 ]; then
    mkdir -p "$scratch/bins"
    cp "$CARGO_TARGET_DIR/release/$binary" "$scratch/bins/$label-$name"
    cp "$scratch/bins/$label-$name" "$scratch/bins/$label-$name.stripped"
    strip -x "$scratch/bins/$label-$name.stripped"
    echo "$label $name built_bytes=$(stat -f %z "$scratch/bins/$label-$name") stripped_bytes=$(stat -f %z "$scratch/bins/$label-$name.stripped")"
    rm -rf "$CARGO_TARGET_DIR"
  fi
}
build engine platforms/windows/src/engine FileIDEngine --features apple-adapters
build cli platforms/cli fileid
build tui platforms/tui fileid-tui
