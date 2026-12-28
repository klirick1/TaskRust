#!/system/bin/sh
ui_print "- TaskRust local dashboard"
ui_print "- Open http://127.0.0.1:8767 on the device"
set_perm "$MODPATH/bin/taskrust" 0 0 0755
set_perm "$MODPATH/bin/adb" 0 0 0755
set_perm "$MODPATH/service.sh" 0 0 0755
set_perm "$MODPATH/apply-live.sh" 0 0 0755
set_perm "$MODPATH/web-update.sh" 0 0 0755
# A first installation starts at boot. An existing running module can be
# promoted after Magisk finishes staging the update.
if [ -f /data/adb/modules/taskrust/bin/taskrust ] && [ -x /data/adb/modules/taskrust/bin/taskrust ]; then
    mkdir -p /data/adb/taskrust
    chmod 700 /data/adb/taskrust
    cp "$MODPATH/apply-live.sh" /data/adb/taskrust/apply-live.sh
    chmod 700 /data/adb/taskrust/apply-live.sh
    (cd /; nohup sh /data/adb/taskrust/apply-live.sh >/dev/null 2>&1 </dev/null &)
fi
