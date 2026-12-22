#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
set -eu

SCRIPT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
REPO_ROOT="$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)"
MODULE_DIR="$REPO_ROOT/module"

usage() {
    cat <<'EOF'
Usage: scripts/package.sh [--abi <arm64-v8a|armeabi-v7a|x86_64>]... [--all-abis] [--debug] [--compression <auto|xz|gzip|bz2|none>] [--output <path>]

Options:
  --abi <abi>          Package only the given Android ABI (repeatable; output: dist/depurate-<version>-release-<abi>.zip).
                       Without --abi, all ABIs (arm64-v8a, armeabi-v7a, x86_64) are packaged.
  --all-abis           Package all ABIs (the default; kept for compatibility).
  --debug              Package the debug version: a detailed log, and an Action button that saves a report.
  --compression <fmt>  Binary compression: auto (xz single-ABI, gzip for universal/x86_64/debug), xz, gzip, bz2, or none.
  --output <path>      Override output zip path (default: dist/depurate-<version>-release.zip, or -debug.zip).
  -h, --help           Show this help text.
EOF
}

ABIS=""
ALL_ABIS=0
DEBUG_MODE=0
COMP_MODE="auto"
OUT_ZIP=""

while [ $# -gt 0 ]; do
    case "$1" in
        --abi)
            [ $# -ge 2 ] || { echo "Error: --abi requires a value" >&2; exit 1; }
            case "$2" in
                arm64-v8a|armeabi-v7a|x86_64)
                    case " $ABIS " in
                        *" $2 "*) ;;
                        *) ABIS="${ABIS:+$ABIS }$2" ;;
                    esac
                    ;;
                *)
                    echo "Error: unsupported ABI '$2' (expected arm64-v8a, armeabi-v7a, or x86_64)" >&2
                    exit 1
                    ;;
            esac
            shift 2
            ;;
        --all-abis)
            ALL_ABIS=1
            shift
            ;;
        --debug)
            DEBUG_MODE=1
            shift
            ;;
        --compression)
            [ $# -ge 2 ] || { echo "Error: --compression requires a value" >&2; exit 1; }
            case "$2" in
                auto|xz|gzip|bz2|none) COMP_MODE="$2" ;;
                *) echo "Error: unsupported compression '$2' (expected auto, xz, gzip, bz2, or none)" >&2; exit 1 ;;
            esac
            shift 2
            ;;
        --output)
            [ $# -ge 2 ] || { echo "Error: --output requires a path" >&2; exit 1; }
            OUT_ZIP="$2"
            shift 2
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Error: unknown argument '$1'" >&2
            usage >&2
            exit 1
            ;;
    esac
done

# Universal by default: only an explicit --abi (without --all-abis) narrows the package.
if [ "$ALL_ABIS" -eq 1 ] || [ -z "$ABIS" ]; then
    ALL_ABIS=1
    ABIS="arm64-v8a armeabi-v7a x86_64"
fi

for _tool in zip unzip sh; do
    if ! command -v "$_tool" >/dev/null 2>&1; then
        echo "Error: required tool '$_tool' not found in PATH" >&2
        exit 1
    fi
done

if [ ! -f "$MODULE_DIR/module.prop" ]; then
    echo "Error: missing $MODULE_DIR/module.prop" >&2
    exit 1
fi

VERSION="$(sed -n 's/^version=//p' "$MODULE_DIR/module.prop" | head -n 1)"
MOD_ID="$(sed -n 's/^id=//p' "$MODULE_DIR/module.prop" | head -n 1)"
if [ -z "$VERSION" ] || [ -z "$MOD_ID" ]; then
    echo "Error: module.prop must define id and version" >&2
    exit 1
fi

if [ -z "$OUT_ZIP" ]; then
    _variant="release"
    [ "$DEBUG_MODE" -eq 1 ] && _variant="debug"
    if [ "$ALL_ABIS" -eq 1 ]; then
        OUT_ZIP="$REPO_ROOT/dist/${MOD_ID}-${VERSION}-${_variant}.zip"
    else
        OUT_ZIP="$REPO_ROOT/dist/${MOD_ID}-${VERSION}-${_variant}-$(echo "$ABIS" | tr ' ' '+').zip"
    fi
fi

case "$OUT_ZIP" in
    /*) OUT_ZIP_ABS="$OUT_ZIP" ;;
    *) OUT_ZIP_ABS="$(pwd)/$OUT_ZIP" ;;
esac

echo "Validating module shell scripts with sh -n..."
for _script in \
    "$MODULE_DIR/META-INF/com/google/android/update-binary" \
    "$MODULE_DIR/customize.sh" \
    "$MODULE_DIR/post-fs-data.sh" \
    "$MODULE_DIR/service.sh" \
    "$MODULE_DIR/emulated-soft-reboot.sh" \
    "$MODULE_DIR/action.sh" \
    "$MODULE_DIR/report.sh" \
    "$MODULE_DIR/uninstall.sh"
do
    if [ ! -f "$_script" ]; then
        echo "Error: missing module script $_script" >&2
        exit 1
    fi
    sh -n "$_script"
done

abi_to_triple() {
    case "$1" in
        arm64-v8a) printf '%s\n' "aarch64-linux-android" ;;
        armeabi-v7a) printf '%s\n' "armv7-linux-androideabi" ;;
        x86_64) printf '%s\n' "x86_64-linux-android" ;;
        *) return 1 ;;
    esac
}

PROFILE_DIR="release"
[ "$DEBUG_MODE" -eq 1 ] && PROFILE_DIR="debug-device"

for _abi in $ABIS; do
    _triple="$(abi_to_triple "$_abi")"
    _bin="$REPO_ROOT/core/target/$_triple/$PROFILE_DIR/depurate-ctl"
    if [ ! -f "$_bin" ] || [ ! -s "$_bin" ]; then
        echo "Error: missing compiled binary for $_abi at $_bin" >&2
        exit 1
    fi
done

WEBUI_DIST="$REPO_ROOT/webui/dist"
if [ ! -f "$WEBUI_DIST/index.html" ]; then
    echo "Error: missing built WebUI at $WEBUI_DIST/index.html" >&2
    exit 1
fi

LICENSE_PATH="$REPO_ROOT/LICENSE"
if [ ! -f "$LICENSE_PATH" ] || [ ! -s "$LICENSE_PATH" ]; then
    echo "Error: missing GPL-3.0 LICENSE file at $LICENSE_PATH" >&2
    exit 1
fi

STAGE="$(mktemp -d "${TMPDIR:-/tmp}/depurate-pkg.XXXXXX")"
cleanup() {
    rm -rf "$STAGE"
}
trap cleanup EXIT INT TERM

cp -R "$MODULE_DIR/." "$STAGE/"
chmod 0755 \
    "$STAGE/META-INF/com/google/android/update-binary" \
    "$STAGE/customize.sh" \
    "$STAGE/post-fs-data.sh" \
    "$STAGE/service.sh" \
    "$STAGE/emulated-soft-reboot.sh" \
    "$STAGE/action.sh" \
    "$STAGE/report.sh" \
    "$STAGE/uninstall.sh"

mkdir -p "$STAGE/bin"
abi_compression() {
    _abi="$1"
    if [ "$COMP_MODE" != "auto" ]; then
        printf '%s\n' "$COMP_MODE"
        return
    fi
    if [ "$ALL_ABIS" -eq 1 ] || [ "$DEBUG_MODE" -eq 1 ] || [ "$_abi" = "x86_64" ]; then
        if command -v gzip >/dev/null 2>&1; then
            printf '%s\n' "gzip"
            return
        fi
    fi
    if command -v xz >/dev/null 2>&1; then
        printf '%s\n' "xz"
    elif command -v gzip >/dev/null 2>&1; then
        printf '%s\n' "gzip"
    else
        printf '%s\n' "none"
    fi
}

for _abi in $ABIS; do
    _triple="$(abi_to_triple "$_abi")"
    _fmt="$(abi_compression "$_abi")"
    _src_bin="$REPO_ROOT/core/target/$_triple/$PROFILE_DIR/depurate-ctl"
    mkdir -p "$STAGE/bin/$_abi"
    case "$_fmt" in
        xz)
            case "$_abi" in
                arm64-v8a|armeabi-v7a)
                    xz --lzma2=preset=9e,lc=2,lp=2,pb=2 --check=crc32 -c "$_src_bin" > "$STAGE/bin/$_abi/depurate-ctl.xz"
                    ;;
                *)
                    xz -9e --check=crc32 -c "$_src_bin" > "$STAGE/bin/$_abi/depurate-ctl.xz"
                    ;;
            esac
            chmod 0644 "$STAGE/bin/$_abi/depurate-ctl.xz"
            ;;
        gzip)
            gzip -9 -n -c "$_src_bin" > "$STAGE/bin/$_abi/depurate-ctl.gz"
            chmod 0644 "$STAGE/bin/$_abi/depurate-ctl.gz"
            ;;
        bz2)
            bzip2 -9 -c "$_src_bin" > "$STAGE/bin/$_abi/depurate-ctl.bz2"
            chmod 0644 "$STAGE/bin/$_abi/depurate-ctl.bz2"
            ;;
        none)
            cp -f "$_src_bin" "$STAGE/bin/$_abi/depurate-ctl"
            chmod 0755 "$STAGE/bin/$_abi/depurate-ctl"
            ;;
    esac
done

if [ "$DEBUG_MODE" -eq 1 ]; then
    printf 'debug=1\nbuild_time=%s\n' "$(date -u '+%Y-%m-%dT%H:%M:%SZ')" > "$STAGE/.debug"
    chmod 0644 "$STAGE/.debug"
    sed -i \
        -e "s/^name=.*/name=Depurate (debug)/" \
        -e "s/^version=.*/version=${VERSION}-debug/" \
        -e "s|^description=.*|description=For reporting problems. Writes a detailed log on your phone, and the Action button saves a report to your Download folder.|" \
        "$STAGE/module.prop"
fi

mkdir -p "$STAGE/webroot"
cp -R "$WEBUI_DIST/." "$STAGE/webroot/"
find "$STAGE/webroot" -name '.DS_Store' -o -name '*.map' | while IFS= read -r _junk; do
    [ -n "$_junk" ] && rm -f "$_junk"
done
find "$STAGE/webroot" -type d -exec chmod 0755 {} +
find "$STAGE/webroot" -type f -exec chmod 0644 {} +

cp -f "$LICENSE_PATH" "$STAGE/LICENSE"
chmod 0644 "$STAGE/LICENSE"

HAS_FONT=0
if [ -n "$(find "$STAGE/webroot" -type f \( -name '*.woff2' -o -name '*.woff' -o -name '*.ttf' -o -name '*.otf' \) -print 2>/dev/null)" ]; then
    HAS_FONT=1
fi
if [ "$HAS_FONT" -eq 1 ] && [ -f "$REPO_ROOT/LICENSES/OFL-1.1.txt" ]; then
    mkdir -p "$STAGE/LICENSES"
    cp -f "$REPO_ROOT/LICENSES/OFL-1.1.txt" "$STAGE/LICENSES/OFL-1.1.txt"
    chmod 0644 "$STAGE/LICENSES/OFL-1.1.txt"
fi

# Never bundle runtime blocklist caches or editor junk in release archives.
find "$STAGE" \( -name '.DS_Store' -o -name '*.swp' -o -name '*.bak' -o -name '*.dex' -o -iname '*aislist*' -o -iname '*soundproof*' -o -name 'daily_usage.json' \) -delete 2>/dev/null || true

mkdir -p "$(dirname -- "$OUT_ZIP_ABS")"
rm -f "$OUT_ZIP_ABS"
(
    cd "$STAGE"
    zip -q -r -9 "$OUT_ZIP_ABS" . -x '*.xz' '*.gz' '*.bz2' '*.woff2'
    find . -type f \( -name '*.xz' -o -name '*.gz' -o -name '*.bz2' -o -name '*.woff2' \) | sed 's|^\./||' | zip -q -0 -@ "$OUT_ZIP_ABS"
)

echo "Verifying archive integrity and layout..."
unzip -t -q "$OUT_ZIP_ABS"

ZIP_LIST="$(unzip -Z1 "$OUT_ZIP_ABS")"

require_entry() {
    if ! printf '%s\n' "$ZIP_LIST" | grep -Fxq "$1"; then
        echo "Error: expected archive entry missing: $1" >&2
        exit 1
    fi
}

require_entry "module.prop"
require_entry "META-INF/com/google/android/update-binary"
require_entry "META-INF/com/google/android/updater-script"
require_entry "customize.sh"
require_entry "post-fs-data.sh"
require_entry "service.sh"
require_entry "emulated-soft-reboot.sh"
require_entry "action.sh"
require_entry "report.sh"
require_entry "uninstall.sh"
require_entry "webroot/index.html"
require_entry "LICENSE"

for _abi in $ABIS; do
    _fmt="$(abi_compression "$_abi")"
    case "$_fmt" in
        xz) require_entry "bin/$_abi/depurate-ctl.xz" ;;
        gzip) require_entry "bin/$_abi/depurate-ctl.gz" ;;
        bz2) require_entry "bin/$_abi/depurate-ctl.bz2" ;;
        none) require_entry "bin/$_abi/depurate-ctl" ;;
    esac
done

if printf '%s\n' "$ZIP_LIST" | grep -Eiq '(\.DS_Store$|\.swp$|\.dex$|aislist|soundproof|daily_usage\.json$)'; then
    echo "Error: disallowed file found in packaged archive" >&2
    exit 1
fi

SIZE_BYTES="$(wc -c < "$OUT_ZIP_ABS" | tr -dc '0-9')"
echo "Packaged: $OUT_ZIP_ABS ($SIZE_BYTES bytes, ABIs: $ABIS)"
if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$OUT_ZIP_ABS"
fi
