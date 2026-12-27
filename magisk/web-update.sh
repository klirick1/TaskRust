#!/system/bin/sh
set -eu
DATA=/data/adb/taskrust
mkdir -p "$DATA"
chmod 700 "$DATA"
mkdir "$DATA/download.lock" 2>/dev/null || exit 1
trap 'rm -f "$DATA/update.zip" "$DATA/update.sha256"; rmdir "$DATA/download.lock" 2>/dev/null || true' EXIT
status() { echo "$1" > "$DATA/update-status"; }
fail() { status "Update failed: $1"; exit 1; }
version=$1
case "$version" in v0.1.[0-9]*) ;; *) fail "Invalid version" ;; esac
echo "$version" | grep -Eq '^v[0-9]+\.[0-9]+\.[0-9]+$' || fail "Invalid version"
base="https://github.com/klirick1/TaskRust/releases/download/$version"
name="TaskRust-magisk-$version.zip"
status "Downloading update"
curl --fail --location --silent --show-error --proto '=https' --proto-redir '=https' --max-time 120 "$base/$name" -o "$DATA/update.zip" || fail "ZIP download"
curl --fail --location --silent --show-error --proto '=https' --proto-redir '=https' --max-time 60 "$base/$name.sha256" -o "$DATA/update.sha256" || fail "Checksum download"
expected=$(head -n 1 "$DATA/update.sha256" | cut -d ' ' -f 1)
echo "$expected" | grep -Eq '^[a-fA-F0-9]{64}$' || fail "Invalid checksum"
actual=$(sha256sum "$DATA/update.zip" | cut -d ' ' -f 1)
[ "$actual" = "$expected" ] || fail "Checksum mismatch"
prop=$(/data/adb/magisk/busybox unzip -p "$DATA/update.zip" module.prop) || fail "Invalid archive"
echo "$prop" | grep -qx 'id=taskrust' || fail "Wrong module"
echo "$prop" | grep -qx "version=$version" || fail "Wrong version"
status "Installing update"
magisk --install-module "$DATA/update.zip" >/dev/null 2>&1 || fail "Magisk installation"
status "Installed; activating"
