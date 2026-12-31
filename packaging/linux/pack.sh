#!/bin/bash
# target/release/wing을 .deb와 .tar.gz로 묶는다.
set -e
cd "$(dirname "$0")/../.."
v=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
id=app.usewing.Wing
root=target/deb; rm -rf "$root"; mkdir -p out "$root"/{DEBIAN,usr/bin,usr/share/applications,usr/share/icons/hicolor/{256x256,512x512,scalable}/apps,usr/share/doc/wing}
install -m755 target/release/wing "$root/usr/bin/wing"
install -m644 packaging/linux/$id.desktop "$root/usr/share/applications/"
install -m644 assets/icon.png "$root/usr/share/icons/hicolor/256x256/apps/$id.png"
install -m644 assets/icon-512.png "$root/usr/share/icons/hicolor/512x512/apps/$id.png"
install -m644 assets/logo.svg "$root/usr/share/icons/hicolor/scalable/apps/$id.svg"
install -m644 LICENSE "$root/usr/share/doc/wing/copyright"
cat > "$root/DEBIAN/control" <<C
Package: wing
Version: $v
Architecture: amd64
Section: utils
Priority: optional
Installed-Size: $(du -sk "$root/usr" | cut -f1)
Maintainer: Wing <noreply@usewing.pages.dev>
Homepage: https://usewing.pages.dev
Depends: libc6, libasound2t64 | libasound2, libssl3t64 | libssl3, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxkbcommon-x11-0, libegl1, libgl1, xdg-utils
Recommends: at-spi2-core, speech-dispatcher, fonts-noto-cjk, zenity | kdialog
Description: AI that sees your screen and works your computer
 Say or type what you want. Wing looks at the screen and clicks and types for you,
 with the AI you already use. Needs an X11 session.
C
dpkg-deb --build --root-owner-group "$root" "out/Wing-linux-x64.deb"
t=target/tar/wing; rm -rf "$t"; mkdir -p "$t"
cp target/release/wing packaging/linux/$id.desktop packaging/linux/install.sh LICENSE "$t"; cp assets/icon-512.png "$t/$id.png"; chmod 755 "$t/wing" "$t/install.sh"
tar czf out/Wing-linux-x64.tar.gz --owner=0 --group=0 -C target/tar wing
