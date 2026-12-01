#!/usr/bin/env bash
#
# Install the `loc` and `lcfg` binaries from a local clone of this repository.
#
#   ./install.sh              install into ~/.local/bin (recommended)
#   ./install.sh --cargo      install into ~/.cargo/bin (cargo's default)
#   ./install.sh --prefix DIR install into DIR/bin
#   ./install.sh --uninstall  remove what this script installed
#
# The script is deliberately boring: it checks for Rust, builds in release mode
# with `--locked`, verifies the binaries run, and tells you if the target
# directory is not on your PATH.

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PREFIX=""
USE_CARGO_BIN=0
UNINSTALL=0

while [ $# -gt 0 ]; do
    case "$1" in
        --cargo) USE_CARGO_BIN=1 ;;
        --prefix) shift; PREFIX="${1:?--prefix needs a directory}" ;;
        --uninstall) UNINSTALL=1 ;;
        -h|--help)
            sed -n '2,12p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
            exit 0
            ;;
        *) echo "unknown option: $1" >&2; exit 2 ;;
    esac
    shift
done

# Pick the destination directory.
if [ -n "$PREFIX" ]; then
    BIN_DIR="$PREFIX/bin"
elif [ "$USE_CARGO_BIN" -eq 1 ]; then
    BIN_DIR="${CARGO_HOME:-$HOME/.cargo}/bin"
else
    BIN_DIR="$HOME/.local/bin"
fi

if [ "$UNINSTALL" -eq 1 ]; then
    for tool in loc lcfg; do
        if [ -f "$BIN_DIR/$tool" ]; then
            rm -f "$BIN_DIR/$tool"
            echo "removed $BIN_DIR/$tool"
        fi
    done
    exit 0
fi

# --- Toolchain check -------------------------------------------------------
if ! command -v cargo >/dev/null 2>&1; then
    cat >&2 <<'EOF'
error: `cargo` not found.

Install Rust first (this also installs cargo):

    curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
    source "$HOME/.cargo/env"

Windows users: download the installer from https://rustup.rs/
EOF
    exit 1
fi

echo "cargo: $(cargo --version)"

MIN_VERSION="1.75"
RUST_VERSION="$(rustc --version | awk '{print $2}')"

# Portable version comparison: `sort -V` is GNU-only and missing on macOS, so
# split on dots and compare numerically instead.
version_ge() {
    local have="$1" want="$2"
    local i=0
    while [ $i -lt 3 ]; do
        local h w
        h="$(echo "$have" | cut -d. -f$((i + 1)))"
        w="$(echo "$want" | cut -d. -f$((i + 1)))"
        h="${h:-0}"; w="${w:-0}"
        # Strip pre-release suffixes such as `1.75.0-nightly`.
        h="${h%%[!0-9]*}"; w="${w%%[!0-9]*}"
        h="${h:-0}"; w="${w:-0}"
        if [ "$h" -gt "$w" ]; then return 0; fi
        if [ "$h" -lt "$w" ]; then return 1; fi
        i=$((i + 1))
    done
    return 0
}

if ! version_ge "$RUST_VERSION" "$MIN_VERSION"; then
    echo "error: Rust $RUST_VERSION is too old; $MIN_VERSION or newer is required." >&2
    echo "       run: rustup update stable" >&2
    exit 1
fi
echo "rustc: $RUST_VERSION"

# --- Build and install -----------------------------------------------------
mkdir -p "$BIN_DIR"

for pkg in loc-cli layered-config-cli; do
    echo
    echo "==> installing $pkg"
    cargo install --path "$REPO_ROOT/crates/$pkg" --root "$(dirname "$BIN_DIR")" --locked --force
done

# --- Verify ----------------------------------------------------------------
echo
for tool in loc lcfg; do
    if "$BIN_DIR/$tool" --version >/dev/null 2>&1; then
        echo "ok: $BIN_DIR/$tool ($("$BIN_DIR/$tool" --version))"
    else
        echo "error: $BIN_DIR/$tool failed to run" >&2
        exit 1
    fi
done

# --- PATH hint -------------------------------------------------------------
case ":$PATH:" in
    *":$BIN_DIR:"*)
        echo
        echo "Ready. Try: loc --help"
        ;;
    *)
        echo
        echo "warning: $BIN_DIR is not on your PATH."
        echo "Add it by appending this line to your shell profile:"
        echo
        echo "    export PATH=\"$BIN_DIR:\$PATH\""
        echo
        echo "Files: ~/.bashrc (bash) or ~/.zshrc (zsh), then open a new terminal."
        ;;
esac
