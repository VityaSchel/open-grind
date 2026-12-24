#!/usr/bin/env bash
set -euo pipefail

readonly forge=https://git.opengrind.org/open-grind/open-grind
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)

fail() {
	echo "$1" >&2
	exit 1
}

tag=${1:?usage: ci/build-apple.sh <tag>}
: "${MACOS_SIGN_IDENTITY:?is not set}" "${MACOS_NOTARY_KEY_ID:?is not set}" "${MACOS_NOTARY_ISSUER:?is not set}"
out=$root/src-tauri/target/release/apple-$tag
[ ! -e "$out" ] || fail "$out already exists"

work=$(cd "$(mktemp -d)" && pwd -P)
trap 'rm -rf "$work"' EXIT
mkdir "$work/cargo"
git -c advice.detachedHead=false clone --quiet --depth 1 --branch "$tag" --recurse-submodules "$forge.git" "$work/source"
[ "$(git -C "$work/source" rev-parse "refs/tags/$tag")" = "$(git -C "$root" rev-parse "refs/tags/$tag")" ] || fail "the forge has another $tag than this checkout"

build() {
	env -i HOME="$HOME" USER="$(id -un)" TERM="${TERM:-dumb}" CARGO_HOME="$work/cargo" BUN_INSTALL_CACHE_DIR="$work/bun" \
		PATH="$(dirname "$(command -v nix)"):/usr/bin:/bin:/usr/sbin:/sbin" "$@"
}
cd "$work/source"
build MACOS_SIGN_IDENTITY="$MACOS_SIGN_IDENTITY" MACOS_NOTARY_KEY_ID="$MACOS_NOTARY_KEY_ID" MACOS_NOTARY_ISSUER="$MACOS_NOTARY_ISSUER" \
	nix run .#build-macos
build nix run .#build-ios

mkdir -p "$out"
cp "src-tauri/target/release/artifacts/open-grind-$tag-"{macos.zip,ios.ipa} "$out/"
echo "Built $out"
