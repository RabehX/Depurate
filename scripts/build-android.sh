#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Portable cross-compilation helper for Android API 31+ targets.
set -eu

SCRIPT_DIR="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
REPO_ROOT="$(CDPATH= cd -- "$SCRIPT_DIR/.." && pwd)"

PROFILE="release"
TARGETS="aarch64-linux-android armv7-linux-androideabi x86_64-linux-android"
EXTRA_CARGO_ARGS=""

usage() {
    cat <<'EOF'
Usage: scripts/build-android.sh [--debug] [--abi <arm64-v8a|armeabi-v7a|x86_64>] [--offline]

Auto-detects the Android NDK (via ANDROID_NDK_LATEST_HOME, ANDROID_NDK_HOME,
ANDROID_HOME/ndk, ANDROID_SDK_ROOT/ndk, or $HOME/Android/Sdk/ndk) and compiles
core/depurate-ctl for Android API 31+ targets.
EOF
}

SINGLE_ABI=""
while [ $# -gt 0 ]; do
    case "$1" in
        --debug)
            PROFILE="debug-device"
            shift
            ;;
        --abi)
            [ $# -ge 2 ] || { echo "Error: --abi requires a value" >&2; exit 1; }
            case "$2" in
                arm64-v8a) SINGLE_ABI="aarch64-linux-android" ;;
                armeabi-v7a) SINGLE_ABI="armv7-linux-androideabi" ;;
                x86_64) SINGLE_ABI="x86_64-linux-android" ;;
                *) echo "Error: unsupported ABI '$2'" >&2; exit 1 ;;
            esac
            shift 2
            ;;
        --offline)
            EXTRA_CARGO_ARGS="$EXTRA_CARGO_ARGS --offline"
            shift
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

[ -n "$SINGLE_ABI" ] && TARGETS="$SINGLE_ABI"

find_ndk() {
    for candidate in \
        "${ANDROID_NDK_LATEST_HOME:-}" \
        "${ANDROID_NDK_HOME:-}" \
        "${NDK_HOME:-}"
    do
        if [ -n "$candidate" ] && [ -d "$candidate/toolchains/llvm/prebuilt" ]; then
            printf '%s\n' "$candidate"
            return 0
        fi
    done

    for sdk_root in \
        "${ANDROID_HOME:-}" \
        "${ANDROID_SDK_ROOT:-}" \
        "$HOME/Android/Sdk" \
        "$HOME/Library/Android/sdk" \
        "/usr/local/lib/android/sdk"
    do
        if [ -n "$sdk_root" ] && [ -d "$sdk_root/ndk" ]; then
            latest="$(find "$sdk_root/ndk" -maxdepth 1 -mindepth 1 -type d | sort -V | tail -n 1)"
            if [ -n "$latest" ] && [ -d "$latest/toolchains/llvm/prebuilt" ]; then
                printf '%s\n' "$latest"
                return 0
            fi
        fi
    done

    return 1
}

NDK_ROOT="$(find_ndk || true)"
if [ -z "$NDK_ROOT" ]; then
    echo "Error: Android NDK not found. Set ANDROID_NDK_HOME to your NDK directory." >&2
    exit 1
fi

HOST_TAG=""
for tag in linux-x86_64 darwin-x86_64 darwin-arm64; do
    if [ -d "$NDK_ROOT/toolchains/llvm/prebuilt/$tag/bin" ]; then
        HOST_TAG="$tag"
        break
    fi
done
if [ -z "$HOST_TAG" ]; then
    echo "Error: unsupported NDK prebuilt host directory under $NDK_ROOT" >&2
    exit 1
fi

TOOLCHAIN="$NDK_ROOT/toolchains/llvm/prebuilt/$HOST_TAG/bin"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$TOOLCHAIN/aarch64-linux-android31-clang"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_AR="$TOOLCHAIN/llvm-ar"
export CC_aarch64_linux_android="$TOOLCHAIN/aarch64-linux-android31-clang"
export AR_aarch64_linux_android="$TOOLCHAIN/llvm-ar"

export CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_LINKER="$TOOLCHAIN/armv7a-linux-androideabi31-clang"
export CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_AR="$TOOLCHAIN/llvm-ar"
export CC_armv7_linux_androideabi="$TOOLCHAIN/armv7a-linux-androideabi31-clang"
export AR_armv7_linux_androideabi="$TOOLCHAIN/llvm-ar"

export CARGO_TARGET_X86_64_LINUX_ANDROID_LINKER="$TOOLCHAIN/x86_64-linux-android31-clang"
export CARGO_TARGET_X86_64_LINUX_ANDROID_AR="$TOOLCHAIN/llvm-ar"
export CC_x86_64_linux_android="$TOOLCHAIN/x86_64-linux-android31-clang"
export AR_x86_64_linux_android="$TOOLCHAIN/llvm-ar"

echo "Using Android NDK: $NDK_ROOT ($HOST_TAG)"
cd "$REPO_ROOT/core"

for target in $TARGETS; do
    echo "Building depurate-ctl ($PROFILE) for $target..."
    if [ "$PROFILE" = "release" ]; then
        # shellcheck disable=SC2086
        cargo build --release --target "$target" $EXTRA_CARGO_ARGS
    else
        # shellcheck disable=SC2086
        cargo build --profile "$PROFILE" --target "$target" $EXTRA_CARGO_ARGS
    fi
done
