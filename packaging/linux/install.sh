#!/bin/sh
# 관리자 권한 없이 내 계정에만 설치한다. 지우려면: ./install.sh --remove
set -e
cd "$(dirname "$0")"
id=app.usewing.Wing; bin="$HOME/.local/bin"; share="${XDG_DATA_HOME:-$HOME/.local/share}"
if [ "$1" = --remove ]; then
  rm -f "$bin/wing" "$share/applications/$id.desktop" "$share/icons/hicolor/512x512/apps/$id.png"
  echo "지웠어요"; exit
fi
mkdir -p "$bin" "$share/applications" "$share/icons/hicolor/512x512/apps"
install -m755 wing "$bin/wing"
install -m644 "$id.png" "$share/icons/hicolor/512x512/apps/$id.png"
sed "s|^Exec=.*|Exec=\"$bin/wing\"|" "$id.desktop" > "$share/applications/$id.desktop"
echo "설치했어요. 앱 메뉴에서 Wing을 찾거나 $bin/wing 을 실행하세요."
