#!/bin/bash
# 러스트 엔진을 앱에 넣을 .so로 만든다: bash android/engine.sh [arm64-v8a] [x86_64]
set -e
cd "$(dirname "$0")/.."
for a in "${@:-arm64-v8a}"; do
  CARGO_TARGET_DIR=target/phone cargo ndk -t "$a" -P 30 rustc --release --lib --crate-type cdylib
  case $a in arm64-v8a) t=aarch64;; x86_64) t=x86_64;; esac
  mkdir -p "android/app/src/main/jniLibs/$a"
  cp "target/phone/$t-linux-android/release/libwing.so" "android/app/src/main/jniLibs/$a/"
done
