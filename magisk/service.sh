#!/system/bin/sh
MODDIR=${0%/*}
cd /
exec "$MODDIR/bin/taskrust" >/dev/null 2>&1
