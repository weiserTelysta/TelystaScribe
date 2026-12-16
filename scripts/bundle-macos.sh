#!/bin/sh
set -eu

cd "$(dirname "$0")/.."
cargo_bin=$(command -v cargo || true)
if [ -z "$cargo_bin" ]; then
    cargo_bin="$HOME/.cargo/bin/cargo"
fi

"$cargo_bin" build --release --locked --features legacy-slint
if [ ! -f target/release/libpdfium.dylib ] || [ ! -f target/release/PDFium-LICENSE.txt ]; then
    python3 scripts/setup-pdfium.py target/release
fi

stage=$(mktemp -d target/TelystaScribe-bundle.XXXXXXXX)
trap 'rm -rf "$stage"' EXIT HUP INT TERM
app="$stage/TelystaScribe.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Frameworks" "$app/Contents/Resources"
cp target/release/telysta-scribe "$app/Contents/MacOS/TelystaScribe"
cp target/release/libpdfium.dylib "$app/Contents/Frameworks/"
cp target/release/PDFium-LICENSE.txt "$app/Contents/Resources/"
/usr/bin/strip -S "$app/Contents/MacOS/TelystaScribe"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "https://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>TelystaScribe</string>
  <key>CFBundleDisplayName</key><string>TelystaScribe</string>
  <key>CFBundleIdentifier</key><string>com.telysta.scribe</string>
  <key>CFBundleExecutable</key><string>TelystaScribe</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleVersion</key><string>2</string>
  <key>CFBundleShortVersionString</key><string>0.2.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
/usr/bin/codesign --force --sign - "$app/Contents/Frameworks/libpdfium.dylib"
/usr/bin/codesign --force --sign - "$app"
/usr/bin/codesign --verify --deep --strict "$app"
mkdir -p dist
if [ -e dist/TelystaScribe.app ]; then
    mv dist/TelystaScribe.app "$stage/previous.app"
fi
mv "$app" dist/TelystaScribe.app
printf '%s\n' "$PWD/dist/TelystaScribe.app"
