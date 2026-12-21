#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

OUT_DIR="${1:-$ROOT_DIR/dist}"
TARGET="x86_64-pc-windows-msvc"

# 1. Read workspace version from root Cargo.toml
VERSION="$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -n 1)"
if [[ -z "$VERSION" ]]; then
    echo "Error: Could not determine workspace version from Cargo.toml" >&2
    exit 1
fi

echo "Building CrustGit v${VERSION} for ${TARGET}..."

# 2. Build release binaries for Windows
if command -v cargo-xwin >/dev/null 2>&1; then
    cargo xwin build --release --workspace --target "$TARGET"
elif [[ "$(uname -s)" == MINGW* || "$(uname -s)" == MSYS* || "$(uname -s)" == CYGWIN* ]]; then
    cargo build --release --workspace --target "$TARGET"
else
    echo "Error: 'cargo-xwin' is required for cross-compiling to ${TARGET} on this host." >&2
    exit 1
fi

RELEASE_DIR="$ROOT_DIR/target/${TARGET}/release"
EXE_PATH="$RELEASE_DIR/crustgit.exe"
DLL_PATH="$RELEASE_DIR/crustgit_shell.dll"
REGISTER_BAT="$ROOT_DIR/scripts/register.bat"
UNREGISTER_BAT="$ROOT_DIR/scripts/unregister.bat"
RESTART_EXPLORER_BAT="$ROOT_DIR/scripts/restart_explorer.bat"

for f in "$EXE_PATH" "$DLL_PATH" "$REGISTER_BAT" "$UNREGISTER_BAT" "$RESTART_EXPLORER_BAT"; do
    if [[ ! -f "$f" ]]; then
        echo "Error: Required file not found: $f" >&2
        exit 1
    fi
done

# 3. Stage files in CrustGit/ directory
STAGE_DIR="$(mktemp -d)"
trap 'rm -rf "$STAGE_DIR"' EXIT

PKG_DIR="$STAGE_DIR/CrustGit"
LICENSE_DIR="$PKG_DIR/LICENSE"
mkdir -p "$PKG_DIR" "$LICENSE_DIR"
cp "$EXE_PATH" "$PKG_DIR/"
cp "$DLL_PATH" "$PKG_DIR/"
cp "$REGISTER_BAT" "$PKG_DIR/"
cp "$UNREGISTER_BAT" "$PKG_DIR/"
cp "$RESTART_EXPLORER_BAT" "$PKG_DIR/"

# Copy licenses
cp "$ROOT_DIR/LICENSE-MIT" "$LICENSE_DIR/"
cp "$ROOT_DIR/LICENSE-APACHE" "$LICENSE_DIR/"
cp "$ROOT_DIR/crates/common/assets/LICENSE-codicon" "$LICENSE_DIR/"

# 4. Pack into zip
mkdir -p "$OUT_DIR"
OUT_DIR="$(cd "$OUT_DIR" && pwd)"
ZIP_NAME="CrustGit-v${VERSION}-win-x64.zip"
ZIP_PATH="${OUT_DIR}/${ZIP_NAME}"

rm -f "$ZIP_PATH"
(cd "$STAGE_DIR" && zip -r "$ZIP_PATH" CrustGit)

echo ""
echo "Package created: $ZIP_PATH"
unzip -l "$ZIP_PATH"
