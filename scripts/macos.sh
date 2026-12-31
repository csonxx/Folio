#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release --locked
app=dist/Folio.app
icons=target/Folio.iconset
mkdir -p "$icons" "$app/Contents/MacOS" "$app/Contents/Resources"
for n in 16 32 128 256 512; do
  sips -z "$n" "$n" assets/Folio.png --out "$icons/icon_${n}x${n}.png" >/dev/null
  sips -z "$((n*2))" "$((n*2))" assets/Folio.png --out "$icons/icon_${n}x${n}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/Folio.icns"
cp target/release/folio "$app/Contents/MacOS/Folio"
xcrun strip -x "$app/Contents/MacOS/Folio"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.csonxx.Folio</string>
<key>CFBundleName</key><string>Folio</string>
<key>CFBundleExecutable</key><string>Folio</string>
<key>CFBundleIconFile</key><string>Folio.icns</string>
<key>CFBundleShortVersionString</key><string>0.1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleDevelopmentRegion</key><string>en</string>
<key>CFBundleLocalizations</key><array><string>en</string><string>zh-Hans</string><string>zh-Hant</string><string>th</string><string>ru</string><string>es</string><string>fr</string><string>de</string></array>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign -f -s - "$app"
codesign --verify --strict "$app"
ditto -c -k --keepParent "$app" "dist/Folio-macos-$(uname -m).zip"
