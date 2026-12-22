#!/system/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
umask 077

MODDIR="${0%/*}"
CTL="$MODDIR/bin/depurate-ctl"

if [ ! -x "$CTL" ]; then
    echo "Depurate error: $CTL not found."
    exit 1
fi

STATUS_JSON="$("$CTL" status --json 2>/dev/null | tr -d ' \t\r\n')"

# In the debug version, the button saves a report. It still starts the engine when that is off.
if [ -f "$MODDIR/.debug" ]; then
    sh "$MODDIR/report.sh"
    case "$STATUS_JSON" in
        *'"running":true'*) exit 0 ;;
    esac
    echo ""
fi

case "$STATUS_JSON" in
    *'"state":"active"'* | *'"state":"unrouted"'*)
        "$CTL" pause >/dev/null 2>&1 || true
        echo "Depurate: paused"
        ;;
    *'"state":"paused"'*)
        "$CTL" resume >/dev/null 2>&1 || true
        echo "Depurate: resumed"
        ;;
    *)
        echo "Depurate daemon offline; starting..."
        if [ -f "$MODDIR/service.sh" ]; then
            sh "$MODDIR/service.sh" --no-boot-wait >/dev/null 2>&1 || true
        else
            DATA_DIR="/data/adb/depurate"
            mkdir -p "$DATA_DIR"
            chmod 0700 "$DATA_DIR"
            if command -v nohup >/dev/null 2>&1; then
                nohup "$CTL" daemon </dev/null >> "$DATA_DIR/daemon.log" 2>&1 &
            else
                ("$CTL" daemon </dev/null >> "$DATA_DIR/daemon.log" 2>&1 &)
            fi
            chmod 0600 "$DATA_DIR/daemon.log" 2>/dev/null || true
            sleep 1
        fi
        ;;
esac

echo ""
"$CTL" status 2>/dev/null || true
exit 0
