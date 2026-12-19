#!/usr/bin/env sh
# The version lives in src-tauri/Cargo.toml (tauri.conf.json takes it from there); ui/package.json
# repeats it. A release tag must name it.
# Usage: sh scripts/check-version.sh v0.1.0
set -eu

tag="${1:?usage: check-version.sh vX.Y.Z}"
root=$(dirname "$0")/..
cargo=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/src-tauri/Cargo.toml" | head -n 1)
npm=$(sed -n 's/^  "version": "\(.*\)",$/\1/p' "$root/ui/package.json" | head -n 1)

if [ "$tag" != "v$cargo" ]; then
    echo "The tag $tag does not name the version in src-tauri/Cargo.toml ($cargo): set it there, or tag v$cargo." >&2
    exit 1
fi
if [ "$npm" != "$cargo" ]; then
    echo "ui/package.json says $npm and src-tauri/Cargo.toml says $cargo: set both to the same version." >&2
    exit 1
fi
echo "Releasing pard $cargo."
