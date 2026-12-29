#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
sdk="${TASKRUST_ANDROID_BUILD:-/home/klirick/Public/Rust/WaveletRust/.build}"
export JAVA_HOME="$sdk/jdk-21.0.13.1+2"
export PATH="$JAVA_HOME/bin:$PATH"
android="$sdk/sdk/android-33-ext5/android.jar"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/classes" "$tmp/dex" "$root/assets"
javac -source 8 -target 8 -bootclasspath "$android" -d "$tmp/classes" "$root/java/AppLabels.java" "$root/java/RemoteCache.java"
"$sdk/sdk/android-15/d8" --lib "$android" --min-api 33 --output "$tmp/dex" "$tmp/classes/AppLabels.class" "$tmp/classes/RemoteCache.class"
(cd "$tmp/dex" && zip -q "$tmp/labels.jar" classes.dex)
install -m 644 "$tmp/labels.jar" "$root/assets/app-labels.jar"
install -m 644 "$tmp/labels.jar" "$root/assets/remote-cache.jar"
