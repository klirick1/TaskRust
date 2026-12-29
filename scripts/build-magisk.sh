#!/usr/bin/env bash
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
export RUSTUP_HOME="${RUSTUP_HOME:-/home/klirick/Public/Rust/toolchains/rustup}"
export CARGO_HOME="${CARGO_HOME:-/home/klirick/Public/Rust/toolchains/cargo}"
ndk="${ANDROID_NDK_HOME:-/home/klirick/Public/Rust/toolchains/ndk/android-ndk-r26d}"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$ndk/toolchains/llvm/prebuilt/linux-x86_64/bin/aarch64-linux-android33-clang"
cargo="${CARGO:-$CARGO_HOME/bin/cargo}"
cd "$root"
npm run css:build
"$cargo" test --locked
"$cargo" build --locked --release --target aarch64-linux-android
version="$(sed -n 's/^version=//p' magisk/module.prop)"
mkdir -p releases
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/bin" "$stage/META-INF/com/google/android"
install -m 755 "${CARGO_TARGET_DIR:-$root/target}/aarch64-linux-android/release/taskrust" "$stage/bin/taskrust"
install -m 755 vendor/adb/adb "$stage/bin/adb"
install -m 644 vendor/adb/LICENSE vendor/adb/NOTICE "$stage/bin/"
install -m 644 assets/app-labels.jar "$stage/bin/app-labels.jar"
install -m 644 assets/remote-cache.jar "$stage/bin/remote-cache.jar"
install -m 644 magisk/module.prop "$stage/module.prop"
install -m 755 magisk/service.sh magisk/customize.sh magisk/apply-live.sh magisk/web-update.sh "$stage/"
install -m 755 magisk/update-binary "$stage/META-INF/com/google/android/update-binary"
printf '#MAGISK\n' > "$stage/META-INF/com/google/android/updater-script"
touch "$stage/skip_mount"
archive="$root/releases/TaskRust-magisk-$version.zip"
test ! -e "$archive" || { echo "Archive already exists: $archive" >&2; exit 1; }
(cd "$stage" && zip -q -r -9 "$archive" .)
unzip -tq "$archive"
(cd "$root/releases" && sha256sum "TaskRust-magisk-$version.zip" > "TaskRust-magisk-$version.zip.sha256")
echo "$archive"
