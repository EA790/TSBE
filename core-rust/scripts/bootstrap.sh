#!/bin/sh
# Installs the pinned Rust toolchain and wasm target if they are missing.
#
# Tools live outside the project (~/.cache/freecode-deps) so the workspace stays
# small; this script is the only thing that fetches them. Safe to re-run.
set -eu

TOOLCHAIN="${RUST_TOOLCHAIN:-1.83.0}"
WASM_BINDGEN_VERSION="${WASM_BINDGEN_VERSION:-0.2.130}"
CACHE="${FREECODE_DEPS:-$HOME/.cache/freecode-deps}"
CARGO_BIN="${CARGO_HOME:-$HOME/.cargo}/bin"

if [ ! -x "$CARGO_BIN/cargo" ]; then
  echo "installing rust $TOOLCHAIN via rustup"
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
    | sh -s -- -y --no-modify-path --profile minimal --default-toolchain "$TOOLCHAIN"
fi

PATH="$CARGO_BIN:$PATH"
export PATH

if ! rustup target list --installed | grep -qx wasm32-unknown-unknown; then
  echo "adding wasm32-unknown-unknown"
  rustup target add wasm32-unknown-unknown
fi

# wasm-bindgen's CLI must match the crate version exactly. Use the published
# prebuilt binary rather than `cargo install`, which takes minutes.
WB_DIR="$CACHE/wasm-bindgen/$WASM_BINDGEN_VERSION"
WB_BIN="$WB_DIR/wasm-bindgen"
if [ ! -x "$WB_BIN" ]; then
  echo "fetching wasm-bindgen-cli $WASM_BINDGEN_VERSION"
  mkdir -p "$WB_DIR"
  archive="$WB_DIR/wasm-bindgen.tar.gz"
  url="https://github.com/rustwasm/wasm-bindgen/releases/download/$WASM_BINDGEN_VERSION/wasm-bindgen-$WASM_BINDGEN_VERSION-x86_64-unknown-linux-musl.tar.gz"
  curl -fsSL -o "$archive" "$url"
  tar -xzf "$archive" -C "$WB_DIR" --strip-components=1
  rm -f "$archive"
fi

printf '%s\n' "$WB_BIN"
