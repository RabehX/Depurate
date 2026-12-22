#!/system/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
umask 077

MODDIR="${0%/*}"
DATA_DIR="/data/adb/depurate"
CA_DIR="$DATA_DIR/ca"
LOG="$DATA_DIR/boot.log"
CTL="$MODDIR/bin/depurate-ctl"

mkdir -p "$DATA_DIR"
chmod 0700 "$DATA_DIR"
# Keep what earlier boots wrote: after a restart loop it shows the cause. service.sh limits the size.
: >> "$LOG"
chmod 0600 "$LOG"

log_msg() {
    _ts="$(date '+%Y-%m-%d %H:%M:%S' 2>/dev/null || echo boot)"
    printf '%s [post-fs-data] %s\n' "$_ts" "$1" >> "$LOG"
}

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

if ! has_ca_cert && [ -x "$CTL" ]; then
    log_msg "CA missing; running depurate-ctl init-ca"
    "$CTL" init-ca >> "$LOG" 2>&1 || true
fi

[ -d "$CA_DIR" ] && chmod 0700 "$CA_DIR"
[ -f "$CA_DIR/ca.key" ] && chmod 0600 "$CA_DIR/ca.key"
[ -f "$CA_DIR/leaf.key" ] && chmod 0600 "$CA_DIR/leaf.key"

log_msg "ready (per-app namespace CA isolation; global cert stores untouched)"
chmod 0600 "$LOG"
exit 0
