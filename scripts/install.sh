#!/usr/bin/env bash
# Install the Rust A.E.G.I.S. brain into ~/.aegis and, on macOS, build the menu-bar app.
# Review this script before you run it. It does not send telemetry.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
home_dir="${AEGIS_HOME:-$HOME/.aegis}"

if ! command -v cargo >/dev/null 2>&1; then
  echo "Rust is required. Install it from https://rustup.rs and run this script again." >&2
  exit 1
fi

echo "Building the release brain (thin LTO, one codegen unit)."
cargo build --release --manifest-path "$root/Cargo.toml" -p aegis

mkdir -p "$home_dir/bin"
chmod 700 "$home_dir"
install -m 755 "$root/target/release/aegis" "$home_dir/bin/aegis"
if [ ! -f "$home_dir/config.toml" ]; then
  cp "$root/config/default.toml" "$home_dir/config.toml"
  chmod 600 "$home_dir/config.toml"
fi

bin="$home_dir/bin/aegis"
printf '{\n  "bin": "%s",\n  "root": "%s"\n}\n' "$bin" "$root" > "$home_dir/install.json"
chmod 600 "$home_dir/install.json"

AEGIS_HOME="$home_dir" "$bin" doctor >/dev/null || true

if [ "$(uname -s)" = "Darwin" ] && command -v swift >/dev/null 2>&1; then
  bash "$root/scripts/build-macos.sh" || echo "The menu-bar app did not build. The brain still runs with: aegis serve"
fi
panel=""
if [ -x "$root/target/release/aegis-panel" ]; then
  install -m 755 "$root/target/release/aegis-panel" "$home_dir/bin/aegis-panel"
  panel="$home_dir/bin/aegis-panel"
fi

echo
echo "A.E.G.I.S. is installed."
echo "  brain     $bin"
if [ -n "$panel" ]; then
  echo "  panel     $panel"
fi
echo "  config    $home_dir/config.toml"
echo "Next:"
echo "  printf '%s' \"\$KEY\" | $bin keys set XAI_API_KEY"
echo "  $bin serve"
echo "  $bin token          # pairing token for the iPhone"
echo "  open $root/dist/Aegis.app"
echo "The default mode is dry-run. Grant Accessibility and Screen Recording before Drive mode."
