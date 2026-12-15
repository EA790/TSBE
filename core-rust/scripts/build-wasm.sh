#!/bin/sh
# Builds the core to wasm and generates the JS glue under pkg/.
#
# Output (gitignored, rebuilt on demand):
#   core-rust/pkg/tsbe_core.js       ESM glue; call init() before other exports
#   core-rust/pkg/tsbe_core_bg.wasm  the module
set -eu

ROOT="$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)"
WB_BIN="$(sh "$ROOT/scripts/bootstrap.sh" | tail -n 1)"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"

cd "$ROOT"
cargo build --release --target wasm32-unknown-unknown -p tsbe-wasm

# Cargo's target tree lives outside the project (see .cargo/config.toml), so ask
# cargo where it put the module rather than assuming a path.
WASM_FROM="$(cargo metadata --format-version 1 --no-deps | sed -n 's/.*"target_directory":"\([^"]*\)".*/\1/p')/wasm32-unknown-unknown/release/tsbe_wasm.wasm"

"$WB_BIN" \
  --target web \
  --out-dir "$ROOT/pkg" \
  --out-name tsbe_core \
  "$WASM_FROM"

# Publish into the React shell so Vite can bundle the module as an asset.
SHELL="$ROOT/../../../engine-shell/wasm"
mkdir -p "$SHELL"
cp "$ROOT/pkg/tsbe_core.js" "$ROOT/pkg/tsbe_core.d.ts" "$ROOT/pkg/tsbe_core_bg.wasm" "$SHELL/"
echo "copied wasm into engine-shell/wasm"

ls -l "$ROOT/pkg"
