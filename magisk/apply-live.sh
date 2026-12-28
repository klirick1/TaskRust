#!/system/bin/sh
set -eu
SRC=/data/adb/modules_update/taskrust
LIVE=/data/adb/modules/taskrust
DATA=/data/adb/taskrust
NEW=/data/adb/taskrust-new
OLD=/data/adb/taskrust-backup
mkdir -p "$DATA"
mkdir "$DATA/promote.lock" 2>/dev/null || exit 1
trap 'rmdir "$DATA/promote.lock" 2>/dev/null || true' EXIT
status() { echo "$1" > "$DATA/update-status"; }
for n in $(seq 1 30); do
    if [ -f "$SRC/module.prop" ] && [ -e "$LIVE/update" ] &&
       cmp -s "$SRC/module.prop" "$LIVE/module.prop" && [ ! -e "$SRC/customize.sh" ]; then
        break
    fi
    sleep 1
done
[ -e "$LIVE/update" ] && [ ! -e "$LIVE/disable" ] && [ ! -e "$LIVE/remove" ] || { status "Reboot required: staging incomplete"; exit 1; }
cmp -s "$SRC/module.prop" "$LIVE/module.prop" || { status "Reboot required: staging incomplete"; exit 1; }
[ ! -e "$SRC/customize.sh" ] && [ ! -e "$NEW" ] && [ ! -e "$OLD" ] || { status "Staging needs inspection"; exit 1; }
for f in module.prop service.sh bin/taskrust apply-live.sh; do
    [ -s "$SRC/$f" ] || { status "Incomplete update"; exit 1; }
done
grep -qx 'id=taskrust' "$SRC/module.prop" || exit 1
mkdir "$NEW"
cp -a "$SRC/." "$NEW/"
rm -f "$NEW/update" "$NEW/customize.sh"
chmod 755 "$NEW/service.sh" "$NEW/bin/taskrust" "$NEW/apply-live.sh"
[ ! -f "$NEW/bin/adb" ] || chmod 755 "$NEW/bin/adb"
for f in module.prop service.sh bin/taskrust apply-live.sh; do
    cmp -s "$SRC/$f" "$NEW/$f" || { rm -rf "$NEW"; status "Copy failed"; exit 1; }
done
stop_daemon() {
    for pid in $(pidof taskrust 2>/dev/null || true); do
        case "$(readlink "/proc/$pid/exe" || true)" in
            */taskrust/bin/taskrust|*/taskrust/bin/taskrust\ \(deleted\)) kill "$pid" 2>/dev/null || true ;;
        esac
    done
    for n in $(seq 1 10); do
        [ -z "$(pidof taskrust 2>/dev/null || true)" ] && return 0
        sleep 1
    done
    return 1
}
start_daemon() {
    (cd /; exec nohup "$LIVE/bin/taskrust" </dev/null >/dev/null 2>&1) &
    pid=$!
    sleep 2
    kill -0 "$pid" 2>/dev/null && cmp -s "/proc/$pid/exe" "$LIVE/bin/taskrust"
}
status "Activating update"
if ! stop_daemon; then rm -rf "$NEW"; status "Daemon did not stop"; exit 1; fi
if ! mv "$LIVE" "$OLD"; then rm -rf "$NEW"; start_daemon || true; exit 1; fi
if ! mv "$NEW" "$LIVE"; then mv "$OLD" "$LIVE"; start_daemon || true; exit 1; fi
if ! start_daemon; then
    stop_daemon || { status "Manual recovery required"; exit 1; }
    mv "$LIVE" "$NEW"
    mv "$OLD" "$LIVE"
    start_daemon || true
    rm -rf "$NEW"
    status "Activation failed; previous version restored"
    exit 1
fi
rm -rf "$SRC" "$OLD"
status "Update activated"
