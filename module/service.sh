#!/system/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
umask 077

MODDIR="${0%/*}"
DATA_DIR="/data/adb/depurate"
CA_DIR="$DATA_DIR/ca"
CONFIG="$DATA_DIR/config.json"
BOOT_LOG="$DATA_DIR/boot.log"
DAEMON_LOG="$DATA_DIR/daemon.log"
SUP_PID_FILE="$DATA_DIR/supervisor.pid"
SUP_LOCK_FILE="$DATA_DIR/supervisor.lock"
CTL="$MODDIR/bin/depurate-ctl"
# How many boots in a row did not stay up after the engine started.
UNSTABLE_BOOTS="$DATA_DIR/unstable-boots"
# While this file exists, only the user can start the engine.
SAFE_MODE="$DATA_DIR/safe-mode"
MAX_RESTARTS=2

mkdir -p "$DATA_DIR"
chmod 0700 "$DATA_DIR"

rotate_log() {
    _file="$1"
    _max=524288
    [ -f "$MODDIR/.debug" ] && _max=4194304
    if [ -f "$_file" ]; then
        _size="$(wc -c < "$_file" 2>/dev/null | tr -dc '0-9')"
        if [ -n "$_size" ] && [ "$_size" -gt "$_max" ]; then
            mv -f "$_file" "${_file}.1" 2>/dev/null || : > "$_file"
            chmod 0600 "${_file}.1" 2>/dev/null || true
        fi
    fi
    : >> "$_file"
    chmod 0600 "$_file"
}

log_msg() {
    _ts="$(date '+%Y-%m-%d %H:%M:%S' 2>/dev/null || echo boot)"
    printf '%s [service] %s\n' "$_ts" "$1" >> "$BOOT_LOG"
}

module_inactive() {
    [ -f "$MODDIR/disable" ] || [ -f "$MODDIR/remove" ] || [ ! -x "$CTL" ]
}

is_daemon_running() {
    "$CTL" status --json 2>/dev/null | tr -d ' \t\r\n' | grep -Fq '"running":true'
}

supervisor_running() {
    [ -f "$SUP_PID_FILE" ] || return 1
    _spid="$(tr -dc '0-9' < "$SUP_PID_FILE" 2>/dev/null || true)"
    [ -n "$_spid" ] || return 1
    [ -r "/proc/$_spid/cmdline" ] || return 1
    _scmd="$(tr '\0' ' ' < "/proc/$_spid/cmdline" 2>/dev/null || true)"
    case "$_scmd" in
        *depurate*service.sh*--supervise*) return 0 ;;
    esac
    return 1
}

# Also ends watch_stability, which only runs while the boot is counted.
stop_engine() {
    rm -f "$UNSTABLE_BOOTS"
    supervisor_running || return 0
    kill "$(cat "$SUP_PID_FILE")" >/dev/null 2>&1 || true
    # The engine takes its redirects back before it exits.
    _tries=0
    while [ "$_tries" -lt 10 ] && is_daemon_running; do
        sleep 0.2
        _tries=$((_tries + 1))
    done
}

enter_safe_mode() {
    log_msg "safe mode: $1; the engine stays off until it is started with the Action button"
    : > "$SAFE_MODE"
    stop_engine
    sync
}

save_restart_log() {
    logcat -d -b system,crash,events -t 3000 2>/dev/null
}

# Android restarts system_server together with its network service, whichever of them crashed.
watch_stability() {
    _last="$1"
    _calm=0
    _gone=0
    _restarts=0
    while [ "$_calm" -lt 24 ]; do
        sleep 5
        # Without the engine, a restart says nothing about it.
        module_inactive && rm -f "$UNSTABLE_BOOTS"
        [ -f "$UNSTABLE_BOOTS" ] || return
        _now="$(pidof system_server)"
        if [ -n "$_now" ] && [ "$_now" = "$_last" ]; then
            _calm=$((_calm + 1))
            continue
        fi
        _calm=0
        if [ "$_now" != "$_last" ]; then
            _last="$_now"
            log_msg "Android restarted its services (system_server: ${_now:-gone})"
            # The first restart shows the cause.
            [ "$_restarts" -gt 0 ] || save_restart_log > "$DATA_DIR/restart.log"
            sync
        fi
        if [ -n "$_now" ]; then
            _gone=0
            _restarts=$((_restarts + 1))
            [ "$_restarts" -ge "$MAX_RESTARTS" ] || continue
            _reason="Android restarted its services $_restarts times"
        else
            # They return within seconds, unless something crashes again and again.
            _gone=$((_gone + 1))
            [ "$_gone" -ge 6 ] || continue
            _reason="Android's services did not come back"
        fi
        save_restart_log >> "$DATA_DIR/restart.log"
        enter_safe_mode "$_reason"
        return
    done
    rm -f "$UNSTABLE_BOOTS"
}

run_supervisor() {
    DAEMON_PID=""
    SLEEP_PID=""

    on_stop() {
        if [ -n "$SLEEP_PID" ]; then
            kill "$SLEEP_PID" >/dev/null 2>&1 || true
        fi
        if [ -n "$DAEMON_PID" ] && [ -r "/proc/$DAEMON_PID/cmdline" ]; then
            _dcmd="$(tr '\0' ' ' < "/proc/$DAEMON_PID/cmdline" 2>/dev/null || true)"
            case "$_dcmd" in
                *depurate-ctl*daemon*)
                    kill "$DAEMON_PID" >/dev/null 2>&1 || true
                    ;;
            esac
        fi
        rm -f "$SUP_PID_FILE"
        exit 0
    }
    trap on_stop TERM INT HUP

    printf '%s\n' "$$" > "$SUP_PID_FILE"
    chmod 0600 "$SUP_PID_FILE"

    BACKOFF=2
    while true; do
        if module_inactive; then
            log_msg "module disabled or removed; stopping supervisor"
            rm -f "$SUP_PID_FILE"
            exit 0
        fi

        if is_daemon_running; then
            sleep 5 9>&- &
            SLEEP_PID="$!"
            wait "$SLEEP_PID" 2>/dev/null || true
            SLEEP_PID=""
            continue
        fi

        rotate_log "$BOOT_LOG"
        rotate_log "$DAEMON_LOG"

        START_TS="$(date +%s 2>/dev/null || echo 0)"
        if [ -f "$MODDIR/.debug" ]; then
            log_msg "launching depurate-ctl daemon in DEBUG mode (supervisor pid=$$, DEPURATE_DEBUG=1, RUST_BACKTRACE=full)"
            DEPURATE_DEBUG=1 RUST_BACKTRACE=full "$CTL" daemon </dev/null >> "$DAEMON_LOG" 2>&1 9>&- &
        else
            log_msg "launching depurate-ctl daemon (supervisor pid=$$)"
            "$CTL" daemon </dev/null >> "$DAEMON_LOG" 2>&1 9>&- &
        fi
        DAEMON_PID="$!"
        chmod 0600 "$DAEMON_LOG" 2>/dev/null || true

        RC=0
        wait "$DAEMON_PID" || RC="$?"
        DAEMON_PID=""
        # A daemon that was killed could not take its redirects back, and without them the apps are online.
        [ "$RC" -eq 0 ] || "$CTL" net-cleanup >> "$BOOT_LOG" 2>&1 || true

        if module_inactive; then
            log_msg "daemon stopped (rc=$RC) and module inactive; exiting supervisor"
            rm -f "$SUP_PID_FILE"
            exit 0
        fi

        NOW_TS="$(date +%s 2>/dev/null || echo 0)"
        UPTIME=0
        case "$START_TS:$NOW_TS" in
            [0-9]*:[0-9]*)
                if [ "$NOW_TS" -ge "$START_TS" ]; then
                    UPTIME=$((NOW_TS - START_TS))
                fi
                ;;
        esac

        if [ "$UPTIME" -ge 60 ]; then
            BACKOFF=2
        fi

        log_msg "daemon exited (rc=$RC, uptime=${UPTIME}s); restarting in ${BACKOFF}s"
        sleep "$BACKOFF" 9>&- &
        SLEEP_PID="$!"
        wait "$SLEEP_PID" 2>/dev/null || true
        SLEEP_PID=""

        BACKOFF=$((BACKOFF * 2))
        [ "$BACKOFF" -gt 30 ] && BACKOFF=30
    done
}

if [ "${1:-}" = "--supervise" ]; then
    if command -v flock >/dev/null 2>&1; then
        # Keep FD 9 scoped to the compound block (mksh marks `exec 9>` as O_CLOEXEC).
        {
            flock -x -n 9 || exit 0
            chmod 0600 "$SUP_LOCK_FILE" 2>/dev/null || true
            run_supervisor
        } 9>>"$SUP_LOCK_FILE"
    else
        run_supervisor
    fi
    exit 0
fi

if [ "${1:-}" = "--stop" ]; then
    log_msg "stopping the engine for a soft reboot"
    stop_engine
    exit 0
fi

BOOTING=1
[ "${1:-}" = "--no-boot-wait" ] && BOOTING=0

if [ "$BOOTING" -eq 1 ]; then
    while [ "$(getprop sys.boot_completed)" != "1" ]; do
        sleep 1
    done
    sleep 2
fi

rotate_log "$BOOT_LOG"
rotate_log "$DAEMON_LOG"

if module_inactive; then
    log_msg "module inactive or depurate-ctl missing; skipping launch"
    exit 0
fi

# Temporary root runs this script again each time it is started. That is not a boot, so don't count it.
if supervisor_running; then
    log_msg "supervisor already running"
    exit 0
fi

if [ "$BOOTING" -eq 0 ]; then
    rm -f "$SAFE_MODE" "$UNSTABLE_BOOTS"
elif [ -f "$SAFE_MODE" ]; then
    log_msg "safe mode is on; not starting"
    exit 0
else
    _failed=""
    [ -f "$UNSTABLE_BOOTS" ] && _failed="$(tr -dc '0-9' < "$UNSTABLE_BOOTS")"
    if [ "${_failed:-0}" -ge "$MAX_RESTARTS" ]; then
        enter_safe_mode "the phone restarted $_failed times shortly after the engine started"
        exit 0
    fi
    # Counted before the start, because a crash leaves no time for it. Removed once the phone stays up.
    printf '%s\n' "$((${_failed:-0} + 1))" > "$UNSTABLE_BOOTS"
    sync
fi
SERVER_PID="$(pidof system_server)"

has_ca_cert() {
    if [ -f "$CA_DIR/ca.hash" ]; then
        _hash="$(tr -dc '0-9a-fA-F' < "$CA_DIR/ca.hash" 2>/dev/null || true)"
        [ -n "$_hash" ] && [ -f "$CA_DIR/${_hash}.0" ] && return 0
    fi
    for _c in "$CA_DIR"/*.0; do
        [ -f "$_c" ] && return 0
    done
    return 1
}

if ! has_ca_cert; then
    log_msg "CA directory missing cert; running init-ca"
    "$CTL" init-ca >> "$BOOT_LOG" 2>&1 || true
fi

log_msg "starting depurate supervisor"
if command -v setsid >/dev/null 2>&1; then
    setsid /system/bin/sh "$MODDIR/service.sh" --supervise </dev/null >/dev/null 2>&1 &
elif command -v nohup >/dev/null 2>&1; then
    nohup /system/bin/sh "$MODDIR/service.sh" --supervise </dev/null >/dev/null 2>&1 &
else
    (/system/bin/sh "$MODDIR/service.sh" --supervise </dev/null >/dev/null 2>&1 &)
fi

_waited=0
while [ "$_waited" -lt 5 ]; do
    if is_daemon_running; then
        break
    fi
    sleep 1
    _waited=$((_waited + 1))
done

if is_daemon_running; then
    log_msg "depurate-ctl daemon active"
    if [ -f "$MODDIR/.debug" ]; then
        log_msg "debug env: model=$(getprop ro.product.manufacturer)/$(getprop ro.product.model) sdk=$(getprop ro.build.version.sdk) abi=$(getprop ro.product.cpu.abi) kernel=$(uname -r 2>/dev/null || echo ?) selinux=$(getenforce 2>/dev/null || echo ?)"
        "$CTL" ebpf-check >> "$BOOT_LOG" 2>&1 || true
        "$CTL" dns-check >> "$BOOT_LOG" 2>&1 || true
        "$CTL" media-probe >> "$BOOT_LOG" 2>&1 || true
    fi
else
    log_msg "warning: depurate-ctl daemon did not report ready within 5s"
fi

if [ -f "$CONFIG" ]; then
    _cfg_compact="$(tr -d ' \t\r\n' < "$CONFIG" 2>/dev/null || true)"
    _apply_rro=0
    case "$_cfg_compact" in
        *'"mode":"amoled"'*|*'"mode":"material_you"'*|*'"mode":"custom"'*)
            _apply_rro=1
            ;;
    esac
    case "$_cfg_compact" in
        *'"seekbar_color":"#'*|*'"seekbar_color":"0x'*|*'"seekbar_color":"0X'*)
            _apply_rro=1
            ;;
    esac
    case "$_cfg_compact" in
        *'"hide_player_button_bg":true'*)
            _apply_rro=1
            ;;
    esac
    if [ "$_apply_rro" -eq 1 ]; then
        log_msg "applying saved RRO theme"
        "$CTL" theme apply >> "$BOOT_LOG" 2>&1 || true
    fi
fi

chmod 0600 "$BOOT_LOG" "$DAEMON_LOG" 2>/dev/null || true
[ "$BOOTING" -eq 1 ] && watch_stability "$SERVER_PID"
exit 0
