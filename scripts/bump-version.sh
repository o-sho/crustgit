#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

usage() {
    echo "Usage: $0 <X.Y.Z-dev>"
    echo "  <X.Y.Z-dev>  Development version (e.g. 1.4.3-dev, 1.5.0-dev)"
    exit 1
}

if [[ $# -ne 1 ]]; then
    usage
fi

VERSION="$1"

# 1. Validate version format (X.Y.Z-dev)
if [[ ! "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+-dev$ ]]; then
    echo "Error: Version must match format 'X.Y.Z-dev' (got: '$VERSION')" >&2
    exit 1
fi

# 2. Prevent running on main or master branch
BRANCH="$(git rev-parse --abbrev-ref HEAD)"
if [[ "$BRANCH" == "main" || "$BRANCH" == "master" ]]; then
    echo "Error: Do not run bump-version.sh on '${BRANCH}' branch. Switch to a development branch (e.g. develop)." >&2
    exit 1
fi

# 3. Ensure working tree is clean
if [[ -n "$(git status --porcelain)" ]]; then
    echo "Error: Working tree is not clean. Commit or stash your changes first." >&2
    git status --short
    exit 1
fi

# 4. Update workspace version and reset file_version_build to 0 in root Cargo.toml
echo "Updating workspace version to ${VERSION} and resetting file_version_build to 0 in Cargo.toml..."
sed -i -E '/^\[workspace\.package\]/,/^\[/{s/^version = "[^"]+"/version = "'"${VERSION}"'"/}' Cargo.toml
sed -i -E '/^\[workspace\.metadata\.crustgit\]/,/^\[/{s/^file_version_build = [0-9]+/file_version_build = 0/}' Cargo.toml

if ! sed -n '/^\[workspace\.package\]/,/^\[/p' Cargo.toml | grep -q "^version = \"${VERSION}\"$"; then
    echo "Error: Failed to update version in [workspace.package] of Cargo.toml" >&2
    exit 1
fi

if ! sed -n '/^\[workspace\.metadata\.crustgit\]/,/^\[/p' Cargo.toml | grep -q "^file_version_build = 0$"; then
    echo "Error: Failed to reset file_version_build in [workspace.metadata.crustgit] of Cargo.toml" >&2
    exit 1
fi

# 5. Sync Cargo.lock and verify workspace compiles
echo "Running 'cargo check --workspace' to sync Cargo.lock..."
cargo check --workspace

# 6. Commit changes (no tag, no push)
echo "Committing version bump to ${VERSION}..."
git add Cargo.toml Cargo.lock
git commit -m "chore: bump version to ${VERSION}"
echo "Done. Version bumped to ${VERSION} (file_version_build = 0)."
