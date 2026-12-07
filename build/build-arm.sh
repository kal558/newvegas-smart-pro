#!/bin/bash
# Builds the Smart Pro program on Windows (Git Bash) with nothing but Rust and Zig on the PATH:
#   rustup target add aarch64-unknown-linux-gnu
#   bash build/build-arm.sh [nv|fo3]
# One engine serves both games, chosen at run time; the build differs only in the rules patch
# applied to NVForever (Fallout 3's level cap and skill rules, build/fallout3-rules.patch) for fo3.
# The patch is applied for the build and taken off again after it, so nvforever stays clean.
set -e
cd "$(dirname "$0")/.."
GAME="${1:-nv}"
case "$GAME" in
  nv)  PORT=newvegas ;;
  fo3) PORT=fallout3 ;;
  *) echo "usage: bash build/build-arm.sh [nv|fo3]" >&2; exit 2 ;;
esac
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target-arm}"
mkdir -p "$CARGO_TARGET_DIR"
# The generic radio fix (a station switched off broadcasts nothing) is in the engine
# (newvitas/src/gametapes.rs), so New Vegas needs no patch.
PATCHED=0
PATCH="$PWD/build/fallout3-rules.patch"
if [ "$GAME" = "fo3" ]; then
  # Fallout 3's rules (skills, levels) on top of NVForever
  if git -C nvforever apply --reverse --check "$PATCH" 2>/dev/null; then
    echo "fallout3-rules.patch is already applied: it is left on the submodule" >&2
  else
    git -C nvforever apply "$PATCH"
    PATCHED=1
  fi
fi
unpatch() {
  if [ "$PATCHED" = 1 ]; then git -C nvforever apply --reverse "$PATCH"; fi
}
trap unpatch EXIT
rustc -O build/armld.rs -o "$CARGO_TARGET_DIR/armld.exe"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER="$(cygpath -w "$CARGO_TARGET_DIR/armld.exe")"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_RUSTFLAGS="-C target-cpu=cortex-a53"
(cd newvitas && cargo build --release -p newvitas --target aarch64-unknown-linux-gnu)
mkdir -p "port/$PORT"
cp "$CARGO_TARGET_DIR/aarch64-unknown-linux-gnu/release/newvitas" "port/$PORT/$PORT"
# zig's linker has no Cortex-A53 erratum 843419 fix
python build/a53scan.py "port/$PORT/$PORT" --fix
