#!/bin/sh
# Kept.app from a release build, ad-hoc signed (Kept has no Apple Developer ID yet, so macOS asks
# people to confirm the first open in System Settings › Privacy & Security).
#
#   .github/macos/bundle.sh <kept binary> <version> <out dir>
#
# Run from the repository root on a Mac (it uses sips, iconutil and codesign).
set -eu
bin=$1
version=$2
out=$3

app="$out/Kept.app"
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin" "$app/Contents/MacOS/kept"
chmod 755 "$app/Contents/MacOS/kept"

# The icon, every size macOS asks for, from the 1024 px master.
work=$(mktemp -d)
iconset="$work/Kept.iconset"
mkdir -p "$iconset"
for s in 16 32 128 256 512; do
  sips -z "$s" "$s" assets/kept-macos.png --out "$iconset/icon_${s}x${s}.png" >/dev/null
  d=$((s * 2))
  sips -z "$d" "$d" assets/kept-macos.png --out "$iconset/icon_${s}x${s}@2x.png" >/dev/null
done
iconutil -c icns "$iconset" -o "$app/Contents/Resources/Kept.icns"
rm -rf "$work"
cp README.md LICENSE "$app/Contents/Resources/"
# The built-in plugins (each has a macOS version run with osascript).
cp -R plugins "$app/Contents/Resources/plugins"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>Kept</string>
  <key>CFBundleDisplayName</key><string>Kept</string>
  <key>CFBundleIdentifier</key><string>io.github.nkcbuilds.kept</string>
  <key>CFBundleExecutable</key><string>kept</string>
  <key>CFBundleIconFile</key><string>Kept</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.graphics-design</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key><true/>
  <key>NSHumanReadableCopyright</key><string>MIT licensed. github.com/nkcbuilds/kept</string>
</dict>
</plist>
PLIST

codesign --force --sign - --timestamp=none "$app"
codesign --verify --strict "$app"
echo "$app"
