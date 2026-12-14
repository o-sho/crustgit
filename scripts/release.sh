#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")/.."

usage() {
    echo "Usage: $0 <tag> [--no-push]"
    echo "  <tag>      Release tag in vX.X.X format (e.g. v0.1.0)"
    echo "  --no-push  Create commit and tag locally without pushing to origin"
    exit 1
}

if [[ $# -lt 1 || $# -gt 2 ]]; then
    usage
fi

TAG="$1"
NO_PUSH=false

if [[ $# -eq 2 ]]; then
    if [[ "$2" == "--no-push" ]]; then
        NO_PUSH=true
    else
        usage
    fi
fi

# 1. Validate tag format (vX.X.X)
if [[ ! "$TAG" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
    echo "Error: Tag must match format 'vX.X.X' (got: '$TAG')" >&2
    exit 1
fi

VERSION="${TAG#v}"

# 2. Ensure tag does not already exist
if git rev-parse "$TAG" >/dev/null 2>&1; then
    echo "Error: Tag '$TAG' already exists." >&2
    exit 1
fi

# 3. Ensure working tree is clean
if [[ -n "$(git status --porcelain)" ]]; then
    echo "Error: Working tree is not clean. Commit or stash your changes first." >&2
    git status --short
    exit 1
fi

# 4. Update workspace version in root Cargo.toml
echo "Updating workspace version to ${VERSION} in Cargo.toml..."
sed -i -E "s/^version = \"[^\"]+\"/version = \"${VERSION}\"/" Cargo.toml

if ! grep -q "^version = \"${VERSION}\"$" Cargo.toml; then
    echo "Error: Failed to update version in Cargo.toml" >&2
    exit 1
fi

# 5. Sync Cargo.lock and verify workspace compiles
echo "Running 'cargo check --workspace' to sync Cargo.lock..."
cargo check --workspace

# 6. Commit and create annotated tag
echo "Creating commit and tag ${TAG}..."
git add Cargo.toml Cargo.lock
git commit -m "chore: release ${TAG}"
git tag -a "${TAG}" -m "Release ${TAG}"

# 7. Push to origin
if [[ "$NO_PUSH" == true ]]; then
    echo "Done (local only). To push manually, run:"
    echo "  git push origin HEAD && git push origin ${TAG}"
else
    echo "Pushing commit and tag ${TAG} to origin..."
    git push origin HEAD
    git push origin "${TAG}"
    echo "Successfully released ${TAG}."
fi
