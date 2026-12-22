#!/system/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Sourced by KernelSU, APatch, or Magisk; do not call exit.

if [ "${BOOTMODE:-false}" != "true" ]; then
    abort "! Recovery installation is not supported. Flash from KernelSU, APatch, or Magisk while Android is booted."
fi

API="${API:-$(getprop ro.build.version.sdk 2>/dev/null)}"
case "$API" in
    ''|*[!0-9]*)
        abort "! Unable to detect Android API level."
        ;;
esac

MIN_API=31
if [ "$API" -lt "$MIN_API" ]; then
    abort "! Android 12 (API 31) or higher is required (detected API $API)."
fi

ui_print "- Depurate $(sed -n 's/^version=//p' "$MODPATH/module.prop") (API $API)"

DEV_ABI="$(getprop ro.product.cpu.abi 2>/dev/null)"
TARGET_ABI=""
case "$DEV_ABI" in
    arm64-v8a) TARGET_ABI="arm64-v8a" ;;
    armeabi-v7a|armeabi) TARGET_ABI="armeabi-v7a" ;;
    x86_64) TARGET_ABI="x86_64" ;;
    *)
        case "${ARCH:-}" in
            arm64) TARGET_ABI="arm64-v8a" ;;
            arm) TARGET_ABI="armeabi-v7a" ;;
            x64) TARGET_ABI="x86_64" ;;
        esac
        ;;
esac

if [ -z "$TARGET_ABI" ]; then
    abort "! Unsupported ABI: ${DEV_ABI:-${ARCH:-unknown}} (supported: arm64-v8a, armeabi-v7a, x86_64)."
fi

_bin_src=""
for _cand in \
    "$MODPATH/bin/$TARGET_ABI/depurate-ctl" \
    "$MODPATH/bin/$TARGET_ABI/depurate-ctl.xz" \
    "$MODPATH/bin/$TARGET_ABI/depurate-ctl.gz" \
    "$MODPATH/bin/$TARGET_ABI/depurate-ctl.bz2"
do
    if [ -f "$_cand" ]; then
        _bin_src="$_cand"
        break
    fi
done

if [ -z "$_bin_src" ]; then
    AVAIL_ABIS=""
    for _abi in arm64-v8a armeabi-v7a x86_64; do
        if [ -f "$MODPATH/bin/$_abi/depurate-ctl" ] \
            || [ -f "$MODPATH/bin/$_abi/depurate-ctl.xz" ] \
            || [ -f "$MODPATH/bin/$_abi/depurate-ctl.gz" ] \
            || [ -f "$MODPATH/bin/$_abi/depurate-ctl.bz2" ]; then
            AVAIL_ABIS="${AVAIL_ABIS:+${AVAIL_ABIS}, }$_abi"
        fi
    done
    abort "! No depurate-ctl binary found for $TARGET_ABI (package contains: ${AVAIL_ABIS:-none})."
fi

_BB_PATHS="/data/adb/ksu/bin/busybox /data/adb/ap/bin/busybox /data/adb/magisk/busybox /system/xbin/busybox /system/bin/busybox"
case "$_bin_src" in
    *.xz)
        _dec_ok=0
        if command -v xz >/dev/null 2>&1 && xz -dc "$_bin_src" > "$MODPATH/bin/depurate-ctl" 2>/dev/null; then
            _dec_ok=1
        elif command -v unxz >/dev/null 2>&1 && unxz -c "$_bin_src" > "$MODPATH/bin/depurate-ctl" 2>/dev/null; then
            _dec_ok=1
        else
            for _bb in $_BB_PATHS; do
                if [ -x "$_bb" ] && "$_bb" xz -dc "$_bin_src" > "$MODPATH/bin/depurate-ctl" 2>/dev/null; then
                    _dec_ok=1
                    break
                fi
            done
        fi
        if [ "$_dec_ok" -ne 1 ] || [ ! -s "$MODPATH/bin/depurate-ctl" ]; then
            abort "! Failed to decompress depurate-ctl.xz (missing xz/busybox support; use the universal package on BusyBox-less systems)."
        fi
        ;;
    *.gz)
        _dec_ok=0
        if command -v gzip >/dev/null 2>&1 && gzip -dc "$_bin_src" > "$MODPATH/bin/depurate-ctl" 2>/dev/null; then
            _dec_ok=1
        elif command -v gunzip >/dev/null 2>&1 && gunzip -c "$_bin_src" > "$MODPATH/bin/depurate-ctl" 2>/dev/null; then
            _dec_ok=1
        elif command -v zcat >/dev/null 2>&1 && zcat "$_bin_src" > "$MODPATH/bin/depurate-ctl" 2>/dev/null; then
            _dec_ok=1
        else
            for _bb in $_BB_PATHS; do
                if [ -x "$_bb" ] && "$_bb" gzip -dc "$_bin_src" > "$MODPATH/bin/depurate-ctl" 2>/dev/null; then
                    _dec_ok=1
                    break
                fi
            done
        fi
        if [ "$_dec_ok" -ne 1 ] || [ ! -s "$MODPATH/bin/depurate-ctl" ]; then
            abort "! Failed to decompress depurate-ctl.gz."
        fi
        ;;
    *.bz2)
        _dec_ok=0
        if command -v bzip2 >/dev/null 2>&1 && bzip2 -dc "$_bin_src" > "$MODPATH/bin/depurate-ctl" 2>/dev/null; then
            _dec_ok=1
        elif command -v bunzip2 >/dev/null 2>&1 && bunzip2 -c "$_bin_src" > "$MODPATH/bin/depurate-ctl" 2>/dev/null; then
            _dec_ok=1
        elif command -v bzcat >/dev/null 2>&1 && bzcat "$_bin_src" > "$MODPATH/bin/depurate-ctl" 2>/dev/null; then
            _dec_ok=1
        else
            for _bb in $_BB_PATHS; do
                if [ -x "$_bb" ] && "$_bb" bzip2 -dc "$_bin_src" > "$MODPATH/bin/depurate-ctl" 2>/dev/null; then
                    _dec_ok=1
                    break
                fi
            done
        fi
        if [ "$_dec_ok" -ne 1 ] || [ ! -s "$MODPATH/bin/depurate-ctl" ]; then
            abort "! Failed to decompress depurate-ctl.bz2."
        fi
        ;;
    *)
        mv -f "$_bin_src" "$MODPATH/bin/depurate-ctl"
        ;;
esac
rm -rf "$MODPATH/bin/arm64-v8a" "$MODPATH/bin/armeabi-v7a" "$MODPATH/bin/x86_64"

chmod 0755 "$MODPATH/bin/depurate-ctl"
for _script in post-fs-data.sh service.sh emulated-soft-reboot.sh action.sh report.sh uninstall.sh; do
    [ -f "$MODPATH/$_script" ] && chmod 0755 "$MODPATH/$_script"
done

if [ -d "$MODPATH/webroot" ]; then
    if command -v set_perm_recursive >/dev/null 2>&1; then
        set_perm_recursive "$MODPATH/webroot" 0 0 0755 0644
    else
        find "$MODPATH/webroot" -type d -exec chmod 0755 {} + 2>/dev/null || true
        find "$MODPATH/webroot" -type f -exec chmod 0644 {} + 2>/dev/null || true
    fi
fi

NET_BACKEND="none"
if "$MODPATH/bin/depurate-ctl" ebpf-check 2>/dev/null | tr -d ' \t\r\n' | grep -Fq '"supported":true'; then
    NET_BACKEND="ebpf (cgroup/sock_addr)"
elif command -v iptables >/dev/null 2>&1 || [ -x /system/bin/iptables ]; then
    NET_BACKEND="iptables (fallback)"
elif command -v nft >/dev/null 2>&1 || [ -x /system/bin/nft ]; then
    NET_BACKEND="nft (fallback)"
else
    ui_print "! Warning: Neither eBPF cgroup/sock_addr nor iptables/nft is available. Transparent routing requires kernel support."
fi

# Preserve the installer umask while creating private runtime directories.
OLD_UMASK="$(umask)"
umask 077

mkdir -p /data/adb/depurate
chmod 0700 /data/adb/depurate

if ! "$MODPATH/bin/depurate-ctl" init-ca >/data/adb/depurate/install-ca.log 2>&1; then
    umask "$OLD_UMASK"
    ui_print "! depurate-ctl init-ca failed:"
    while IFS= read -r _line; do
        ui_print "  $_line"
    done < /data/adb/depurate/install-ca.log
    rm -f /data/adb/depurate/install-ca.log
    abort "! Failed to initialize private CA."
fi
rm -f /data/adb/depurate/install-ca.log

# Downloaded rules may be older than the ones in this version. The daemon downloads them again.
rm -f /data/adb/depurate/rules.json
# What stopped the last version may be fixed in this one.
rm -f /data/adb/depurate/safe-mode /data/adb/depurate/unstable-boots

[ -d /data/adb/depurate/ca ] && chmod 0700 /data/adb/depurate/ca
[ -f /data/adb/depurate/ca/ca.key ] && chmod 0600 /data/adb/depurate/ca/ca.key
[ -f /data/adb/depurate/ca/leaf.key ] && chmod 0600 /data/adb/depurate/ca/leaf.key

CA_CERT=""
if [ -f /data/adb/depurate/ca/ca.hash ]; then
    _hash="$(tr -dc '0-9a-fA-F' < /data/adb/depurate/ca/ca.hash 2>/dev/null || true)"
    [ -n "$_hash" ] && [ -f "/data/adb/depurate/ca/${_hash}.0" ] && CA_CERT="/data/adb/depurate/ca/${_hash}.0"
fi
if [ -z "$CA_CERT" ]; then
    for _cert in /data/adb/depurate/ca/*.0; do
        if [ -f "$_cert" ]; then
            CA_CERT="$_cert"
            break
        fi
    done
fi

umask "$OLD_UMASK"

if [ -z "$CA_CERT" ]; then
    abort "! Private CA PEM (<hash>.0) was not generated under /data/adb/depurate/ca."
fi
CA_BASENAME="${CA_CERT##*/}"

ui_print "- ABI:     $TARGET_ABI"
ui_print "- Routing: $NET_BACKEND"
ui_print "- CA cert: $CA_BASENAME"
ui_print "- CA mode: per-app mount namespace (zero global mount)"
if [ -f "$MODPATH/.debug" ]; then
    ui_print "- Debug version: the Action button saves a report to your Download folder."
fi
if [ "${KSU_LATE_LOAD:-}" = "1" ]; then
    ui_print "- Use Soft restart in your root manager to activate Depurate."
    ui_print "- Your root is temporary: after a full reboot, Depurate starts once you root again."
else
    ui_print "- Reboot to activate Depurate."
fi
