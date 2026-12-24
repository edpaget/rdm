#!/bin/sh
# Install rdm by downloading a prebuilt binary.
#
# Usage:
#   curl -fsSL https://github.com/edpaget/rdm/releases/latest/download/install.sh | sh
#   curl -fsSL https://github.com/edpaget/rdm/releases/latest/download/install.sh | sh -s -- --version v0.6.2
#   curl -fsSL https://github.com/edpaget/rdm/releases/latest/download/install.sh | sh -s -- --dir ~/.local/bin
#
# Options:
#   --version <tag>  Install a specific release (default: latest).
#   --dir <path>     Put the rdm binary directly in <path>, creating it if
#                    needed, instead of in $CARGO_HOME/bin or ~/.cargo/bin.
#                    Shell profiles are left alone, so add <path> to PATH
#                    yourself, and no install receipt is written.
#   --help           Print this help and exit.
#
# This is a thin wrapper around the cargo-dist shell installer published with
# each release. OS/arch detection and sha256 verification of the binary tarball
# are handled by that installer. Provenance of *this* script relies on GitHub
# Releases' HTTPS certificate chain — pin to a tagged release URL for
# reproducibility.

set -eu

REPO="edpaget/rdm"
VERSION=""
DIR=""

usage() {
    sed -n '2,21p' "$0" | sed 's/^# \{0,1\}//'
}

while [ $# -gt 0 ]; do
    case "$1" in
        --version)
            [ $# -ge 2 ] || {
                echo "error: --version requires a tag" >&2
                exit 2
            }
            VERSION="$2"
            shift 2
            ;;
        --dir)
            [ $# -ge 2 ] || {
                echo "error: --dir requires a path" >&2
                exit 2
            }
            DIR="$2"
            shift 2
            ;;
        --help | -h)
            usage
            exit 0
            ;;
        *)
            echo "error: unknown argument: $1" >&2
            usage >&2
            exit 2
            ;;
    esac
done

if ! command -v curl >/dev/null 2>&1; then
    echo "error: curl is required but not found on PATH" >&2
    exit 1
fi

if [ -n "$VERSION" ]; then
    URL="https://github.com/${REPO}/releases/download/${VERSION}/rdm-cli-installer.sh"
else
    URL="https://github.com/${REPO}/releases/latest/download/rdm-cli-installer.sh"
fi

echo "Downloading rdm installer from ${URL}"

if [ -n "$DIR" ]; then
    # Fetched first, not piped: a pipeline would hide a failed download.
    INSTALLER=$(curl --proto '=https' --tlsv1.2 -fsSL "$URL")
    # Either of these, when exported, would win over the unmanaged directory.
    unset RDM_CLI_INSTALL_DIR CARGO_DIST_FORCE_INSTALL_DIR
    # When the directory is CARGO_HOME the installer would use its bin/ instead;
    # CARGO_HOME has no other effect on an unmanaged install.
    printf '%s\n' "$INSTALLER" |
        CARGO_HOME="$DIR/not-cargo-home" RDM_CLI_UNMANAGED_INSTALL="$DIR" sh
else
    curl --proto '=https' --tlsv1.2 -fsSL "$URL" | sh
fi
