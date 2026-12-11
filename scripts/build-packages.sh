#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SUPPORTED_DISTROS=(arch)

OUTPUT_DIR="$ROOT_DIR/dist"
SKIP_CHECKS=0
REQUESTED_DISTROS=()

usage() {
    cat <<EOF
Usage: $(basename "$0") [OPTIONS]

Build Linux distribution packages for ArmaMouse.

Options:
  -d, --distro <name>      Distro target to build (repeatable or comma-separated).
                           Supported: ${SUPPORTED_DISTROS[*]}
  -a, --all                Build all supported distro packages (default).
  -l, --list               List supported distro targets and exit.
  -o, --output-dir <dir>   Directory for built artifacts (default: ./dist).
      --skip-checks        Skip running tests inside package build (makepkg --nocheck).
  -h, --help               Show this help message and exit.
EOF
}

is_supported() {
    local candidate="$1"
    for item in "${SUPPORTED_DISTROS[@]}"; do
        if [[ "$item" == "$candidate" ]]; then
            return 0
        fi
    done
    return 1
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        -d|--distro)
            [[ $# -ge 2 ]] || { echo "Error: --distro requires an argument." >&2; exit 1; }
            IFS=',' read -ra parts <<< "$2"
            for part in "${parts[@]}"; do
                [[ -n "$part" ]] && REQUESTED_DISTROS+=("$part")
            done
            shift 2
            ;;
        -a|--all)
            REQUESTED_DISTROS=("${SUPPORTED_DISTROS[@]}")
            shift
            ;;
        -l|--list)
            printf '%s\n' "${SUPPORTED_DISTROS[@]}"
            exit 0
            ;;
        -o|--output-dir)
            [[ $# -ge 2 ]] || { echo "Error: --output-dir requires an argument." >&2; exit 1; }
            OUTPUT_DIR="$2"
            shift 2
            ;;
        --skip-checks)
            SKIP_CHECKS=1
            shift
            ;;
        -h|--help)
            usage
            exit 0
            ;;
        *)
            echo "Error: Unknown option '$1'. Run with --help for usage." >&2
            exit 1
            ;;
    esac
done

if [[ ${#REQUESTED_DISTROS[@]} -eq 0 ]]; then
    REQUESTED_DISTROS=("${SUPPORTED_DISTROS[@]}")
fi

for distro in "${REQUESTED_DISTROS[@]}"; do
    if ! is_supported "$distro"; then
        echo "Error: Unsupported distro '$distro'. Currently supported: ${SUPPORTED_DISTROS[*]}" >&2
        exit 1
    fi
done

cargo_meta() {
    local key="$1"
    awk -v k="$key" '
        /^\[package\]/ { in_pkg=1; next }
        /^\[/ { in_pkg=0 }
        in_pkg && $0 ~ "^" k "[[:space:]]*=" {
            sub(/^[^=]*=[[:space:]]*"/, "")
            sub(/".*$/, "")
            print
            exit
        }
    ' "$ROOT_DIR/Cargo.toml"
}

PKG_NAME="$(cargo_meta name)"
PKG_VER="$(cargo_meta version)"

if [[ -z "$PKG_NAME" || -z "$PKG_VER" ]]; then
    echo "Error: Failed to read package name or version from Cargo.toml." >&2
    exit 1
fi

mkdir -p "$OUTPUT_DIR"
OUTPUT_DIR="$(cd "$OUTPUT_DIR" && pwd)"

TARBALL="$OUTPUT_DIR/${PKG_NAME}-${PKG_VER}.tar.gz"
STAGE_SRC="$OUTPUT_DIR/.src-stage"
rm -rf "$STAGE_SRC"
mkdir -p "$STAGE_SRC/${PKG_NAME}-${PKG_VER}"

cp -a \
    "$ROOT_DIR/Cargo.toml" \
    "$ROOT_DIR/Cargo.lock" \
    "$ROOT_DIR/README.md" \
    "$ROOT_DIR/src" \
    "$ROOT_DIR/tests" \
    "$ROOT_DIR/udev" \
    "$ROOT_DIR/packaging" \
    "$ROOT_DIR/examples" \
    "$STAGE_SRC/${PKG_NAME}-${PKG_VER}/"

tar -C "$STAGE_SRC" -czf "$TARBALL" "${PKG_NAME}-${PKG_VER}"
rm -rf "$STAGE_SRC"

TARBALL_SHA256="$(sha256sum "$TARBALL" | awk '{print $1}')"
echo "==> Staged source tarball: $TARBALL (sha256: $TARBALL_SHA256)"

build_arch() {
    command -v makepkg >/dev/null 2>&1 || {
        echo "Error: 'makepkg' is required to build Arch Linux packages." >&2
        exit 1
    }

    local arch_dir="$OUTPUT_DIR/arch"
    local build_dir="$arch_dir/build"
    rm -rf "$build_dir"
    mkdir -p "$arch_dir" "$build_dir"

    cp "$ROOT_DIR/packaging/arch/PKGBUILD" "$build_dir/PKGBUILD"
    cp "$ROOT_DIR/packaging/arch/armamouse.install" "$build_dir/armamouse.install"
    cp "$TARBALL" "$build_dir/${PKG_NAME}-${PKG_VER}.tar.gz"

    sed -i \
        -e "s/^pkgver=.*/pkgver=$PKG_VER/" \
        -e "s/^sha256sums=.*/sha256sums=('$TARBALL_SHA256')/" \
        "$build_dir/PKGBUILD"

    local makepkg_args=(--force --clean --cleanbuild --noconfirm)
    if [[ "$SKIP_CHECKS" -eq 1 ]]; then
        makepkg_args+=(--nocheck)
    fi

    echo "==> Building Arch Linux package..."
    (
        cd "$build_dir"
        PKGDEST="$arch_dir" makepkg "${makepkg_args[@]}"
    )
    rm -rf "$build_dir"

    echo "==> Arch Linux packages written to $arch_dir:"
    ls -lh "$arch_dir"/*.pkg.tar.*
}

for distro in "${REQUESTED_DISTROS[@]}"; do
    case "$distro" in
        arch) build_arch ;;
    esac
done
