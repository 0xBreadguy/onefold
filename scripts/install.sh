#!/bin/sh
# Install a prebuilt onefold binary from GitHub Releases with SHA-256 verification.
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/0xBreadguy/onefold/v0.2.2/scripts/install.sh | sh
#
# Optional environment overrides:
#   ONEFOLD_VERSION=v0.2.2            Release tag to install (default: v0.2.2)
#   ONEFOLD_INSTALL_DIR=~/.local/bin  Destination directory (default: $HOME/.local/bin)

set -eu

REPO="0xBreadguy/onefold"
DEFAULT_VERSION="v0.2.2"
VERSION="${ONEFOLD_VERSION:-$DEFAULT_VERSION}"
INSTALL_DIR="${ONEFOLD_INSTALL_DIR:-$HOME/.local/bin}"

fail() {
    printf 'onefold install error: %s\n' "$1" >&2
    exit 1
}

need_cmd() {
    command -v "$1" >/dev/null 2>&1 || fail "required command not found: $1"
}

detect_target() {
    os="$(uname -s)"
    arch="$(uname -m)"

    case "$os" in
        Linux)  os_part="unknown-linux-gnu" ;;
        Darwin) os_part="apple-darwin" ;;
        *)      fail "unsupported OS: $os (use scripts/install.ps1 on Windows)" ;;
    esac

    case "$arch" in
        x86_64|amd64)   arch_part="x86_64" ;;
        arm64|aarch64)  arch_part="aarch64" ;;
        *)              fail "unsupported CPU architecture: $arch" ;;
    esac

    printf '%s-%s' "$arch_part" "$os_part"
}

sha256_file() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{print $1}'
    else
        fail "neither sha256sum nor shasum is installed; cannot verify download checksum"
    fi
}

need_cmd curl
need_cmd tar

TARGET="$(detect_target)"
ARCHIVE="onefold-${VERSION}-${TARGET}.tar.gz"
BASE_URL="https://github.com/${REPO}/releases/download/${VERSION}"

TMP_DIR="$(mktemp -d)"
cleanup() {
    rm -rf "$TMP_DIR"
}
trap cleanup EXIT INT TERM

printf 'Downloading %s...\n' "$ARCHIVE"
curl -fsSL "${BASE_URL}/${ARCHIVE}" -o "${TMP_DIR}/${ARCHIVE}" \
    || fail "failed to download ${BASE_URL}/${ARCHIVE}"
curl -fsSL "${BASE_URL}/SHA256SUMS.txt" -o "${TMP_DIR}/SHA256SUMS.txt" \
    || fail "failed to download ${BASE_URL}/SHA256SUMS.txt"

EXPECTED="$(awk -v f="$ARCHIVE" '$2 == f || $2 == ("*" f) { print $1; exit }' "${TMP_DIR}/SHA256SUMS.txt")"
[ -n "$EXPECTED" ] || fail "checksum entry for ${ARCHIVE} not found in SHA256SUMS.txt"

ACTUAL="$(sha256_file "${TMP_DIR}/${ARCHIVE}")"
if [ "$ACTUAL" != "$EXPECTED" ]; then
    fail "SHA-256 mismatch for ${ARCHIVE} (expected ${EXPECTED}, got ${ACTUAL})"
fi
printf 'Verified SHA-256: %s\n' "$ACTUAL"

tar -xzf "${TMP_DIR}/${ARCHIVE}" -C "$TMP_DIR"
SRC_BIN="${TMP_DIR}/onefold-${VERSION}-${TARGET}/onefold"
[ -f "$SRC_BIN" ] || fail "archive did not contain expected binary ${SRC_BIN}"

mkdir -p "$INSTALL_DIR"
DEST_BIN="${INSTALL_DIR}/onefold"
TMP_DEST="${INSTALL_DIR}/.onefold.tmp.$$"
cp "$SRC_BIN" "$TMP_DEST"
chmod 755 "$TMP_DEST"
mv -f "$TMP_DEST" "$DEST_BIN"

printf 'Installed %s\n' "$("$DEST_BIN" --version)"
printf 'Location:  %s\n' "$DEST_BIN"

case ":${PATH:-}:" in
    *":${INSTALL_DIR}:"*) ;;
    *)
        printf '\nAdd %s to your PATH, for example:\n' "$INSTALL_DIR"
        printf '  export PATH="%s:$PATH"\n' "$INSTALL_DIR"
        ;;
esac
