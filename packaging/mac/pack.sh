#!/bin/bash
# 두 종류의 맥에서 모두 도는 Wing.app을 만들어 .dmg로 묶는다.
set -e
cd "$(dirname "$0")/../.."
v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
app=target/dmg/Wing.app; rm -rf target/dmg; mkdir -p out "$app/Contents/"{MacOS,Resources}
lipo -create -output "$app/Contents/MacOS/Wing" target/{aarch64,x86_64}-apple-darwin/release/wing
cp assets/icon.icns "$app/Contents/Resources/"
sed "s/VERSION/$v/" packaging/mac/Info.plist > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
# 애플 인증서가 없어서 자기 서명만 한다. 그래도 있어야 애플 칩에서 켜진다
codesign --force --sign - --identifier app.usewing.Wing "$app"
codesign --verify --strict "$app"
ln -s /Applications target/dmg/Applications
# 크기를 맡기면 가끔 모자라게 잡아 실패한다
hdiutil create -volname Wing -size "$(($(du -sm target/dmg | cut -f1) + 60))m" -srcfolder target/dmg -format UDZO -ov out/Wing-mac.dmg
