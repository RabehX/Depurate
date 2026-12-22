#!/system/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
umask 077

MODDIR="${0%/*}"
DATA_DIR="/data/adb/depurate"
CTL="$MODDIR/bin/depurate-ctl"

cmdline_matches_supervisor() {
    _pid="$1"
    case "$_pid" in
        ''|*[!0-9]*) return 1 ;;
    esac
    [ "$_pid" = "$$" ] && return 1
    [ "$_pid" = "${PPID:-}" ] && return 1
    [ -r "/proc/$_pid/cmdline" ] || return 1
    _a0=""; _a1=""; _a2=""
    { IFS= read -r _a0; IFS= read -r _a1; IFS= read -r _a2; } <<EOF
$(tr '\0' '\n' < "/proc/$_pid/cmdline" 2>/dev/null || true)
EOF
    case "$_a0" in
        */sh|sh)
            case "$_a1" in
                */depurate/service.sh) [ "$_a2" = "--supervise" ] && return 0 ;;
            esac
            ;;
        */depurate/service.sh)
            [ "$_a1" = "--supervise" ] && return 0
            ;;
    esac
    return 1
}

cmdline_matches_daemon() {
    _pid="$1"
    case "$_pid" in
        ''|*[!0-9]*) return 1 ;;
    esac
    [ "$_pid" = "$$" ] && return 1
    [ "$_pid" = "${PPID:-}" ] && return 1
    [ -r "/proc/$_pid/cmdline" ] || return 1
    _a0=""; _a1=""
    { IFS= read -r _a0; IFS= read -r _a1; } <<EOF
$(tr '\0' '\n' < "/proc/$_pid/cmdline" 2>/dev/null || true)
EOF
    case "$_a0" in
        */depurate-ctl|depurate-ctl)
            [ "$_a1" = "daemon" ] && return 0
            ;;
    esac
    return 1
}

stop_supervisor() {
    _sig="$1"
    if [ -f "$DATA_DIR/supervisor.pid" ]; then
        _pid="$(tr -dc '0-9' < "$DATA_DIR/supervisor.pid" 2>/dev/null || true)"
        if cmdline_matches_supervisor "$_pid"; then
            kill "-$_sig" "$_pid" >/dev/null 2>&1 || true
        fi
    fi

    for _p in /proc/[0-9]*; do
        _pid="${_p#/proc/}"
        if cmdline_matches_supervisor "$_pid"; then
            kill "-$_sig" "$_pid" >/dev/null 2>&1 || true
        fi
    done
}

# Stop supervisor first so it cannot respawn depurate-ctl daemon during teardown.
stop_supervisor TERM

if [ -x "$CTL" ]; then
    "$CTL" pause >/dev/null 2>&1 || true
    "$CTL" theme clear >/dev/null 2>&1 || true
fi

stop_daemon() {
    _sig="$1"
    if [ -f "$DATA_DIR/daemon.pid" ]; then
        _pid="$(tr -dc '0-9' < "$DATA_DIR/daemon.pid" 2>/dev/null || true)"
        if cmdline_matches_daemon "$_pid"; then
            kill "-$_sig" "$_pid" >/dev/null 2>&1 || true
        fi
    fi

    for _p in /proc/[0-9]*; do
        _pid="${_p#/proc/}"
        if cmdline_matches_daemon "$_pid"; then
            kill "-$_sig" "$_pid" >/dev/null 2>&1 || true
        fi
    done
}

stop_daemon TERM
sleep 1
# Re-verify /proc/$PID/cmdline before SIGKILL to prevent PID reuse races.
stop_supervisor KILL
stop_daemon KILL

cleanup_iptables() {
    _ipt="$1"
    command -v "$_ipt" >/dev/null 2>&1 || return 0

    _wflag=""
    if "$_ipt" -w 2 -t filter -S OUTPUT >/dev/null 2>&1; then
        _wflag="-w 2"
    fi

    for _tbl in nat filter mangle; do
        # shellcheck disable=SC2086
        _chains="$("$_ipt" $_wflag -t "$_tbl" -S 2>/dev/null | sed -n 's/^-N \(DEPURATE[^ ]*\)$/\1/p')"
        [ -n "$_chains" ] || continue

        for _ch in $_chains; do
            # shellcheck disable=SC2086
            "$_ipt" $_wflag -t "$_tbl" -S 2>/dev/null | while IFS= read -r _line; do
                case "$_line" in
                    "-A "*" -j $_ch"|"-A "*" -j $_ch "*)
                        _rule="${_line#-A }"
                        set -f
                        # shellcheck disable=SC2086
                        "$_ipt" $_wflag -t "$_tbl" -D $_rule >/dev/null 2>&1 || true
                        set +f
                        ;;
                esac
            done
            # shellcheck disable=SC2086
            "$_ipt" $_wflag -t "$_tbl" -F "$_ch" >/dev/null 2>&1 || true
            # shellcheck disable=SC2086
            "$_ipt" $_wflag -t "$_tbl" -X "$_ch" >/dev/null 2>&1 || true
        done
    done
}

cleanup_iptables iptables
cleanup_iptables ip6tables

if command -v nft >/dev/null 2>&1; then
    nft list tables 2>/dev/null | while IFS= read -r _line; do
        case "$_line" in
            "table "*depurate*|"table "*DEPURATE*)
                _rest="${_line#table }"
                _fam="${_rest%% *}"
                _name="${_rest#* }"
                [ -n "$_fam" ] && [ -n "$_name" ] && nft delete table "$_fam" "$_name" >/dev/null 2>&1 || true
                ;;
        esac
    done
fi

if command -v cmd >/dev/null 2>&1; then
    _overlays="$(cmd overlay list 2>/dev/null | sed -n 's/.*\(com\.android\.shell:depurate_[^[:space:]]*\).*/\1/p' | sort -u)"
    for _ovl in $_overlays; do
        cmd overlay disable "$_ovl" >/dev/null 2>&1 || true
        for _udir in /data/user/[0-9]*; do
            [ -d "$_udir" ] || continue
            _uid="${_udir##*/}"
            cmd overlay disable --user "$_uid" "$_ovl" >/dev/null 2>&1 || true
        done
    done
fi

# Remove disabled Depurate fabricated RRO cache files (.frro and @idmap) so zero disk bloat remains.
if [ -d /data/resource-cache ]; then
    for _frro in /data/resource-cache/*com.android.shell-depurate_*; do
        [ -e "$_frro" ] && rm -f "$_frro" 2>/dev/null || true
    done
fi

rm -rf "$DATA_DIR"
exit 0
