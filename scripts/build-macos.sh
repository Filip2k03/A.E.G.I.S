#!/usr/bin/env bash
# Build dist/Aegis.app with the icon, the bundled brain, and an ad-hoc signature.
# Set AEGIS_CODESIGN_IDENTITY to a Developer ID to keep Accessibility and
# Screen Recording grants across rebuilds. Ad-hoc signing changes the cdhash,
# so macOS asks for those two permissions again.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"

if python3 -c "import PIL" >/dev/null 2>&1; then
  python3 "$root/scripts/render_branding.py"
elif [ ! -f "$root/apps/macos/Resources/AppIcon.icns" ]; then
  echo "Install Pillow (python3 -m pip install pillow) or commit the icon set before building." >&2
  exit 1
fi

cd "$root/apps/macos"
swift build -c release
bin_dir="$(swift build -c release --show-bin-path)"

cargo build --release --manifest-path "$root/Cargo.toml" -p aegis -p aegis-panel

app="$root/dist/Aegis.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$app/Contents/Helpers"
cp "$bin_dir/AegisMenuBar" "$app/Contents/MacOS/Aegis"
chmod 755 "$app/Contents/MacOS/Aegis"
cp "$root/apps/macos/Info.plist" "$app/Contents/Info.plist"
cp "$root/apps/macos/Resources/AppIcon.icns" "$app/Contents/Resources/AppIcon.icns"
cp "$root/apps/macos/Resources/AppIcon-1024.png" \
   "$root/apps/macos/Resources/MenuBarIcon.png" \
   "$root/apps/macos/Resources/Wordmark.png" \
   "$root/apps/macos/Resources/WordmarkLight.png" \
   "$root/apps/macos/Resources/Logo.png" \
   "$app/Contents/Resources/"
install -m 755 "$root/target/release/aegis" "$app/Contents/Helpers/aegis"
install -m 755 "$root/target/release/aegis-panel" "$app/Contents/Helpers/aegis-panel"

identity="${AEGIS_CODESIGN_IDENTITY:-}"
if [ -z "$identity" ]; then
  identity="$(security find-identity -v -p codesigning | sed -n 's/.*"\(Apple Development:[^"]*\)".*/\1/p' | head -1)"
fi
if [ -z "$identity" ]; then
  identity="-"
fi
codesign --force --sign "$identity" "$app/Contents/Helpers/aegis"
codesign --force --sign "$identity" "$app/Contents/Helpers/aegis-panel"
if [ "$identity" = "-" ]; then
  codesign --force --sign - "$app"
elif [[ "$identity" == Developer\ ID* ]]; then
  codesign --force --sign "$identity" --options runtime --timestamp \
    --entitlements "$root/apps/macos/Aegis.entitlements" "$app"
else
  # Apple Development keeps one team requirement, so later rebuilds keep the
  # same Accessibility and Screen Recording grant. Skip hardened runtime here:
  # these entitlements need a provisioning profile.
  codesign --force --sign "$identity" "$app"
fi
codesign --verify --strict --verbose=2 "$app"
plutil -lint "$app/Contents/Info.plist" >/dev/null
echo "Built $app"
