#!/system/bin/sh
MODDIR=${0%/*}
cd /
[ -x "$MODDIR/bin/taskrust" ] || chmod 755 "$MODDIR/bin/taskrust" || exit 1
exec "$MODDIR/bin/taskrust" >/dev/null 2>&1
