#!/usr/bin/env bash
# Build dist/AEGIS.dmg: the app, an Applications alias, and a first-run note.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
bash "$root/scripts/build-macos.sh"

volume="A.E.G.I.S"
stage="$(mktemp -d)"
rw="$root/dist/aegis-rw.dmg"
dmg="$root/dist/AEGIS.dmg"
cleanup() {
  if [ -d "/Volumes/$volume" ]; then
    hdiutil detach "/Volumes/$volume" >/dev/null 2>&1 || true
  fi
  rm -rf "$stage" "$rw"
}
trap cleanup EXIT

mkdir -p "$stage/.background" "$root/dist"
cp -R "$root/dist/Aegis.app" "$stage/Aegis.app"
ln -s /Applications "$stage/Applications"
cp "$root/packaging/Read Me.txt" "$stage/Read Me.txt"
cp "$root/apps/macos/Resources/DMGBackground.png" "$stage/.background/background.png"

hdiutil create -volname "$volume" -srcfolder "$stage" -ov -format UDRW "$rw" >/dev/null
hdiutil attach -readwrite -noverify -noautoopen "$rw" >/dev/null
chflags hidden "/Volumes/$volume/.background" || true

osascript <<APPLESCRIPT || echo "Finder layout was skipped. The disk image still contains the app, Applications, and Read Me." >&2
tell application "Finder"
  tell disk "$volume"
    open
    delay 1
    set current view of container window to icon view
    set toolbar visible of container window to false
    set statusbar visible of container window to false
    set the bounds of container window to {120, 80, 840, 520}
    set theViewOptions to the icon view options of container window
    set arrangement of theViewOptions to not arranged
    set icon size of theViewOptions to 96
    set background picture of theViewOptions to file ".background:background.png"
    set position of item "Aegis.app" of container window to {180, 190}
    set position of item "Applications" of container window to {520, 190}
    set position of item "Read Me.txt" of container window to {350, 340}
    update without registering applications
    delay 2
    close
  end tell
end tell
APPLESCRIPT

sync
hdiutil detach "/Volumes/$volume" >/dev/null
rm -f "$dmg"
hdiutil convert "$rw" -format UDZO -imagekey zlib-level=9 -o "$dmg" >/dev/null
rm -f "$rw"
trap - EXIT
rm -rf "$stage"
echo "Built $dmg"
