#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

usage() {
    echo "Usage: $0 [N] [--no-push]"
    echo "  N          Optional RC number (1..65535). Auto-increments if omitted."
    echo "  --no-push  Create commit and tag locally without pushing to origin"
    exit 1
}

RC_NUM=""
NO_PUSH=false

for arg in "$@"; do
    case "$arg" in
        --no-push)
            NO_PUSH=true
            ;;
        -h|--help)
            usage
            ;;
        *)
            if [[ -z "$RC_NUM" && "$arg" =~ ^[0-9]+$ ]]; then
                RC_NUM="$arg"
            else
                usage
            fi
            ;;
    esac
done

# 1. Prevent running on main or master branch
BRANCH="$(git rev-parse --abbrev-ref HEAD)"
if [[ "$BRANCH" == "main" || "$BRANCH" == "master" ]]; then
    echo "Error: Do not run rc-release.sh on '${BRANCH}' branch. Switch to a development branch (e.g. develop)." >&2
    exit 1
fi

# 2. Ensure working tree is clean
if [[ -n "$(git status --porcelain)" ]]; then
    echo "Error: Working tree is not clean. Commit or stash your changes first." >&2
    git status --short
    exit 1
fi

# 3. Read current workspace version from [workspace.package]
CURRENT_VERSION="$(sed -n '/^\[workspace\.package\]/,/^\[/p' Cargo.toml | sed -nE 's/^version = "([^"]+)"$/\1/p' | head -n 1)"

if [[ "$CURRENT_VERSION" =~ ^([0-9]+\.[0-9]+\.[0-9]+)-dev$ ]]; then
    BASE_VERSION="${BASH_REMATCH[1]}"
    AUTO_RC=1
elif [[ "$CURRENT_VERSION" =~ ^([0-9]+\.[0-9]+\.[0-9]+)-rc\.([0-9]+)$ ]]; then
    BASE_VERSION="${BASH_REMATCH[1]}"
    AUTO_RC=$(( 10#${BASH_REMATCH[2]} + 1 ))
else
    echo "Error: Current Cargo.toml version '${CURRENT_VERSION}' is not in 'X.Y.Z-dev' or 'X.Y.Z-rc.M' format." >&2
    echo "Run './scripts/bump-version.sh <X.Y.Z-dev>' first to start a development cycle." >&2
    exit 1
fi

if [[ -z "$RC_NUM" ]]; then
    RC_NUM="$AUTO_RC"
fi

# 4. Validate RC number is 1..65535 (Windows FILEVERSION 16-bit limit)
if [[ ! "$RC_NUM" =~ ^[1-9][0-9]*$ ]] || (( RC_NUM < 1 || RC_NUM > 65535 )); then
    echo "Error: RC number must be an integer between 1 and 65535 (got: '$RC_NUM')." >&2
    exit 1
fi

NEW_VERSION="${BASE_VERSION}-rc.${RC_NUM}"
TAG="v${NEW_VERSION}"

# 5. Ensure target tag does not already exist
if git rev-parse "$TAG" >/dev/null 2>&1; then
    echo "Error: Tag '$TAG' already exists." >&2
    exit 1
fi

# 6. Update workspace version and file_version_build in root Cargo.toml
echo "Updating workspace version to ${NEW_VERSION} and file_version_build to ${RC_NUM} in Cargo.toml..."
sed -i -E '/^\[workspace\.package\]/,/^\[/{s/^version = "[^"]+"/version = "'"${NEW_VERSION}"'"/}' Cargo.toml
sed -i -E '/^\[workspace\.metadata\.crustgit\]/,/^\[/{s/^file_version_build = [0-9]+/file_version_build = '"${RC_NUM}"'/}' Cargo.toml

if ! sed -n '/^\[workspace\.package\]/,/^\[/p' Cargo.toml | grep -q "^version = \"${NEW_VERSION}\"$"; then
    echo "Error: Failed to update version in [workspace.package] of Cargo.toml" >&2
    exit 1
fi

if ! sed -n '/^\[workspace\.metadata\.crustgit\]/,/^\[/p' Cargo.toml | grep -q "^file_version_build = ${RC_NUM}$"; then
    echo "Error: Failed to update file_version_build in [workspace.metadata.crustgit] of Cargo.toml" >&2
    exit 1
fi

# 7. Sync Cargo.lock and verify workspace compiles
echo "Running 'cargo check --workspace' to sync Cargo.lock..."
cargo check --workspace

# 8. Commit and create annotated tag
echo "Creating commit and tag ${TAG}..."
git add Cargo.toml Cargo.lock
git commit -m "chore: release ${TAG}"
git tag -a "${TAG}" -m "Release ${TAG}"

# 9. Push to origin
if [[ "$NO_PUSH" == true ]]; then
    echo "Done (local only). To push manually, run:"
    echo "  git push origin HEAD && git push origin ${TAG}"
else
    echo "Pushing commit and tag ${TAG} to origin..."
    git push origin HEAD
    git push origin "${TAG}"
    echo "Successfully released ${TAG}."
fi
