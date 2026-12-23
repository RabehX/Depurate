#!/system/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Saves a report for an issue on GitHub to the Download folder. "Report a problem" in the settings runs it, and
# so does the Action button of the debug version.
#
# Usage: report.sh [file]
#        report.sh --clean   Only cleans the text it is given.
umask 022

MODDIR="${0%/*}"
CTL="$MODDIR/bin/depurate-ctl"
DATA_DIR="${DEPURATE_DATA_DIR:-/data/adb/depurate}"
RELEVANT='depurate|[WEF][/ ]netd[ (:]|NetdUpdatable|service .netd.|certpath|trustmanager|sslhandshake|cr_x509|FATAL EXCEPTION|ANR in com\.google\.android\.(youtube|apps\.youtube\.music)|SIGSEGV|SIGABRT|panicked at'

# People post reports in public. This removes accounts, email addresses, network addresses, and the names of
# video servers, which tell where someone lives.
clean() {
    sed -E \
        -e 's/(cookie|authorization)([=:]).*/\1\2 <hidden>/I' \
        -e 's/(SAPISIDHASH|Bearer) +[^ ,;"]+/\1 <hidden>/Ig' \
        -e 's/[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}/<email>/g' \
        -e 's/[A-Za-z0-9-]+---[A-Za-z0-9-]+\.googlevideo\.com/<server>.googlevideo.com/g' \
        -e 's/(private_dns_specifier *: *)[^. ]+\./\1<hidden>./' \
        -e 's/([0-9]{1,3}\.[0-9]{1,3})\.[0-9]{1,3}\.[0-9]{1,3}/\1.x.x/g' \
        -e 's/[0-9A-Fa-f]{1,4}(:[0-9A-Fa-f]{0,4}){3,7}/<ipv6>/g'
}

section() {
    printf '\n=== %s ===\n' "$1"
}

# Prints a command's output, or "(none)" when there is none.
show() {
    _out="$("$@" 2>&1)"
    printf '%s\n' "${_out:-(none)}"
}

module_info() {
    section "Module"
    cat "$MODDIR/module.prop"
    ls -lh "$CTL"
}

device_info() {
    section "Phone"
    printf 'model    : %s %s (%s)\n' "$(getprop ro.product.manufacturer)" "$(getprop ro.product.model)" "$(getprop ro.product.device)"
    printf 'android  : %s (API %s, patch %s)\n' "$(getprop ro.build.version.release)" "$(getprop ro.build.version.sdk)" "$(getprop ro.build.version.security_patch)"
    printf 'build    : %s\n' "$(getprop ro.build.fingerprint)"
    printf 'skin     : miui=%s hyperos=%s oneui=%s oplus=%s\n' "$(getprop ro.miui.ui.version.name)" "$(getprop ro.mi.os.version.name)" "$(getprop ro.build.version.oneui)" "$(getprop ro.build.version.oplusrom)"
    printf 'abi      : %s\n' "$(getprop ro.product.cpu.abilist)"
    printf 'kernel   : %s\n' "$(uname -r)"
    printf 'selinux  : %s\n' "$(getenforce)"
    printf 'magisk   : %s\n' "$(magisk -v 2>/dev/null || echo no)"
    printf 'kernelsu : %s\n' "$(ksud -V 2>/dev/null || { [ -d /data/adb/ksu ] && echo yes || echo no; })"
    printf 'apatch   : %s\n' "$(apd -V 2>/dev/null || { [ -d /data/adb/ap ] && echo yes || echo no; })"
}

# Whether a process sees Depurate's certificate. Only the YouTube apps may.
sees_certificate() {
    _root="$1"
    for _store in apex/com.android.conscrypt/cacerts system/etc/security/cacerts; do
        [ -n "$CA_HASH" ] && [ -f "$_root/$_store/$CA_HASH.0" ] && printf '%s ' "$_store"
    done
}

apps_info() {
    section "Apps"
    CA_HASH="$(tr -dc '0-9a-fA-F' < "$DATA_DIR/ca/ca.hash" 2>/dev/null)"
    _stores="$(sees_certificate /proc/1/root)"
    printf 'certificate : %s\n' "${CA_HASH:-missing}"
    printf 'seen by the system in : %s\n' "${_stores:-nowhere, as it should be}"
    printf 'certificate logs : %s\n' "$(ls /data/misc/keychain/ct 2>/dev/null | tr '\n' ' ')"
    for _pkg in com.google.android.youtube com.google.android.apps.youtube.music; do
        printf '\n%s\n' "$_pkg"
        show sh -c "dumpsys package $_pkg | grep -E 'versionName=|versionCode=|appId=|userId=|installerPackageName=' | head -n 6"
        for _pid in $(pidof "$_pkg"); do
            _stores="$(sees_certificate "/proc/$_pid/root")"
            printf '  process %s sees the certificate in : %s\n' "$_pid" "${_stores:-nowhere}"
            printf '  process %s sees certificate logs : %s\n' "$_pid" "$(ls "/proc/$_pid/root/data/misc/keychain/ct" 2>/dev/null | tr '\n' ' ')"
        done
    done
}

engine_info() {
    section "Status and settings"
    "$CTL" report 2>&1
    for _probe in ebpf-check dns-check media-probe "stealth verify"; do
        section "$_probe"
        # shellcheck disable=SC2086
        "$CTL" $_probe 2>&1
    done
    section "Processes"
    show sh -c "ps -A -o PID,PPID,USER,RSS,STAT,ARGS | grep -E 'depurate-ctl|depurate/service' | grep -v grep"
    ls -la "$DATA_DIR" "$DATA_DIR/ca"
}

network_info() {
    section "Network"
    printf 'private_dns_mode : %s\n' "$(settings get global private_dns_mode)"
    printf 'private_dns_specifier : %s\n' "$(settings get global private_dns_specifier)"
    printf '\nport 8443:\n'
    show sh -c "{ ss -tln || netstat -tln; } 2>/dev/null | grep ':8443'"
    printf '\nfirewall rules (none is normal with eBPF):\n'
    show sh -c "{ iptables-save; ip6tables-save; nft list tables; } 2>/dev/null | grep -iE 'depurate|8443'"
    printf '\nroutes:\n'
    show sh -c "ip route show | head -n 12"
    section "App colors"
    show sh -c "cmd overlay list | grep depurate_"
}

# The last lines of a log file, if it exists.
log_file() {
    [ -f "$DATA_DIR/$1" ] || return 0
    section "$1"
    tail -n "$2" "$DATA_DIR/$1"
}

logs() {
    log_file boot.log 300
    log_file daemon.log.1 200
    log_file daemon.log 1500
    if [ -f "$DATA_DIR/restart.log" ]; then
        section "restart.log, only lines that may matter"
        grep -iE "$RELEVANT" "$DATA_DIR/restart.log" | tail -n 400
    fi
    section "System log, only lines that may matter"
    logcat -d -v time | grep -iE "$RELEVANT" | tail -n 400
}

if [ "${1:-}" = "--clean" ]; then
    clean
    exit
fi

OUT="${1:-}"
if [ -z "$OUT" ]; then
    for _dir in /sdcard/Download /storage/emulated/0/Download "$DATA_DIR"; do
        [ -w "$_dir" ] && break
    done
    OUT="$_dir/depurate-report-$(date '+%Y%m%d-%H%M%S').txt"
fi

echo "Collecting a report. This takes a few seconds."
{
    printf 'Depurate report, %s\n' "$(date '+%Y-%m-%d %H:%M %z')"
    module_info
    device_info
    apps_info
    engine_info
    network_info
    logs
} 2>&1 | clean > "$OUT"

if [ ! -s "$OUT" ]; then
    echo "The report could not be saved to $OUT."
    exit 1
fi
echo "Saved: $OUT"
echo "Attach it to your issue on GitHub. Have a look at it first: it is a text file, and issues are public."
