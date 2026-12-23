#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

readonly tag_key=036F7D224297D873A4FCE9DA299E9A450132A28C
readonly forge=https://git.opengrind.org/open-grind/open-grind
readonly api=https://git.opengrind.org/api/v1/repos/open-grind/open-grind
readonly mirror=open-grind/open-grind

export OPEN_GRIND_MINISIGN_KEY="${OPEN_GRIND_MINISIGN_KEY:-$HOME/.config/open-grind/RWReleaseOpenGrindurRQcmR+NovOaU5IEU3LM5l6TcXJvOGYw2m4O+/minisign.key}"
export OPEN_GRIND_KEYSTORE_PROPERTIES="${OPEN_GRIND_KEYSTORE_PROPERTIES:-$HOME/.config/open-grind/keystore.properties}"

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)

fail() {
	echo "$1" >&2
	exit 1
}

usage() {
	cat >&2 <<EOF
usage: ci/sign-release.sh <tag> <open-grind-unsigned.zip> [macos.zip] [ios.ipa] [-o outdir] [-p]

  The macOS zip and the IPA default to src-tauri/target/release/artifacts,
  outdir to open-grind-<tag> next to the unsigned zip.
  -p lets minisign ask for the passphrase for every file instead of once.

  OPEN_GRIND_MINISIGN_KEY        $OPEN_GRIND_MINISIGN_KEY
  OPEN_GRIND_KEYSTORE_PROPERTIES $OPEN_GRIND_KEYSTORE_PROPERTIES
EOF
	exit 2
}

arguments=("$0" "$@")
files=()
out=""
prompt_each=0
while [ $# -gt 0 ]; do
	case "$1" in
	-o)
		[ $# -gt 1 ] || usage
		out=$2
		shift
		;;
	-p) prompt_each=1 ;;
	-*) usage ;;
	*) files+=("$1") ;;
	esac
	shift
done
[ "${#files[@]}" -ge 2 ] && [ "${#files[@]}" -le 4 ] || usage

tag=${files[0]}
bundle=${files[1]}
macos=${files[2]:-$root/src-tauri/target/release/artifacts/open-grind-$tag-macos.zip}
ipa=${files[3]:-$root/src-tauri/target/release/artifacts/open-grind-$tag-ios.ipa}
for file in "$bundle" "$macos" "$ipa" "$OPEN_GRIND_MINISIGN_KEY" "$OPEN_GRIND_KEYSTORE_PROPERTIES"; do
	[ -f "$file" ] || fail "$file is missing"
done
[ "${macos##*/}" = "open-grind-$tag-macos.zip" ] || fail "$macos is not open-grind-$tag-macos.zip"
[ "${ipa##*/}" = "open-grind-$tag-ios.ipa" ] || fail "$ipa is not open-grind-$tag-ios.ipa"
[ -n "$out" ] || out=$(cd "$(dirname "$bundle")" && pwd)/open-grind-$tag
[ ! -e "$out" ] || fail "$out already exists"
[ -d "$(dirname "$out")" ] || fail "$(dirname "$out") is missing"
ad_hoc=$root/src-tauri/target/release/ad-hoc/open-grind-$tag-macos.zip
[ ! "$macos" -ef "$ad_hoc" ] || fail "checking $macos would overwrite it, move it to another folder"

for tool in apksigcopier apksigner minisign; do
	command -v "$tool" >/dev/null && continue
	[ -z "${OPEN_GRIND_SIGN_REEXEC:-}" ] || fail "nix develop .#android has no $tool"
	OPEN_GRIND_SIGN_REEXEC=1 exec nix develop "$root#android" --command bash "${arguments[@]}"
done

release_key=$(grep -m 1 -E '^RW.{54}$' "$root/KEYS.md") || fail "KEYS.md publishes no minisign key"
certificate=$(grep -A 3 "Android JKS SHA-256 fingerprint" "$root/KEYS.md" | grep -E '^[0-9a-f]{64}$') || fail "KEYS.md publishes no JKS fingerprint"

signature=$(git -C "$root" verify-tag --raw "refs/tags/$tag" 2>&1) || true
for status in "GOODSIG [0-9A-F]*${tag_key: -16}" "VALIDSIG $tag_key"; do
	grep -q "^\[GNUPG:\] $status " <<<"$signature" || fail "$tag is not signed with $tag_key"
done
[ "$(git -C "$root" for-each-ref --format='%(tag)' "refs/tags/$tag")" = "$tag" ] || fail "the signed tag behind $tag has another name"
commit=$(git -C "$root" rev-parse "refs/tags/$tag^{commit}")
version=$(git -C "$root" show "$commit:src-tauri/tauri.conf.json" | jq -r .version)
[ "v$version" = "$tag" ] || fail "tauri.conf.json is at $version, not $tag"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/builds" "$work/release"
unzip -q "$bundle" -d "$work/builds"
[ -f "$work/builds/open-grind-$tag-linux-x86_64.deb" ] || fail "$bundle is not a bundle of $tag"

forge_run=$(curl -fsS "$api/actions/runs?workflow_id=build.yml&status=success&head_sha=$commit" |
	jq -r '[.workflow_runs[] | select(.event_payload | fromjson.inputs | .artifacts == "all" and .x86_64_providers == "all" and .arm64_providers == "all") | .html_url][0] // empty')
[ -n "$forge_run" ] || fail "build.yml has no finished run of $commit with every artifact and provider"

github_id=$(gh run list --repo "$mirror" --workflow reproduce.yml --branch "$tag" --commit "$commit" --json databaseId,conclusion --jq '[.[] | select(.conclusion != "cancelled")][0].databaseId // empty')
[ -n "$github_id" ] || fail "GitHub hasn't built $tag"
github_run=https://github.com/$mirror/actions/runs/$github_id
gh run download "$github_id" --repo "$mirror" --name SHA256SUMS --dir "$work/github" || fail "$github_run offers no SHA256SUMS yet"

echo "── checking the notarization of ${macos##*/}"
cp "$macos" "$work/"
nixpkgs=github:NixOS/nixpkgs/$(jq -r .nodes.nixpkgs.locked.rev "$root/flake.lock")
epoch=$(git -C "$root" log -1 --no-show-signature --format=%ct "$commit")
nix shell --option substituters https://cache.nixos.org/ "$nixpkgs"#{bun,rcodesign,zip,cctools} --command \
	env TZ=UTC LANG=C SOURCE_DATE_EPOCH="$epoch" bun "$root/scripts/package-macos.ts" --resign-ad-hoc "$work/${macos##*/}" ||
	fail "$macos is not a notarized release build"
cp "$ad_hoc" "$ipa" "$work/builds/"

(cd "$work/builds" && sha256sum -- *) >"$work/sums"
diff "$work/sums" "$work/github/SHA256SUMS" || fail "GitHub built other files from $tag: $github_run"
echo "GitHub built the same $(wc -l <"$work/sums" | tr -d ' ') files"
mv "$work/${macos##*/}" "$work/builds/"

with_passphrase() {
	if [ "$prompt_each" -eq 1 ]; then
		"$@"
	else
		printf '%s\n' "$passphrase" | "$@"
	fi
}

check_signature() {
	local comment
	comment=$(minisign -Vm "$1" -P "$release_key" -Q) || fail "$1 is not signed with the key in KEYS.md"
	[[ $comment == *$'\t'"file:${1##*/}"$'\t'* ]] || fail "the signature of $1 names another file: $comment"
}

if [ "$prompt_each" -eq 0 ]; then
	printf 'minisign passphrase for %s: ' "$OPEN_GRIND_MINISIGN_KEY" >&2
	read -rs passphrase
	printf '\n' >&2
	echo probe >"$work/probe"
	with_passphrase minisign -S -s "$OPEN_GRIND_MINISIGN_KEY" -m "$work/probe" >/dev/null 2>&1 || fail "that passphrase does not open $OPEN_GRIND_MINISIGN_KEY"
fi

release=$work/release
for build in "$work"/builds/*; do
	name=${build##*/}
	file=$release/${name/-unsigned./.}
	echo "── ${file##*/}"
	case "$name" in
	*.apk)
		with_passphrase bun "$root/ci/sign.ts" "$build" "$file"
		rm -f "$file.idsig"
		signers=$(apksigner verify --print-certs "$file" | sed -n 's/.*SHA-256 digest: //p' | sort -u)
		[ "$signers" = "$certificate" ] || fail "${file##*/} is signed with $signers, not the JKS in KEYS.md"
		apksigcopier copy "$file" "$build" "$work/copied.apk"
		cmp "$work/copied.apk" "$file" || fail "signing changed more than the signature of ${file##*/}"
		;;
	*)
		cp "$build" "$file"
		with_passphrase bun "$root/ci/sign.ts" "$file"
		;;
	esac
	check_signature "$file"
done

{
	(cd "$release" && sha256sum -- *.{apk,deb,AppImage,exe,zip,ipa} | sort -k 2)
	echo "built $commit"
} >"$release/SHA256SUMS"
with_passphrase minisign -S -s "$OPEN_GRIND_MINISIGN_KEY" -m "$release/SHA256SUMS"
check_signature "$release/SHA256SUMS"

cat >"$release/notes.md" <<NOTES
---

<details>
<summary>Minisign signature</summary>

Signed with [the Open Grind release key]($forge/src/branch/main/KEYS.md#release-signing)

\`\`\`
$(cat "$release/SHA256SUMS")
\`\`\`

Download SHA256SUMS and SHA256SUMS.minisig next to the file you want to check:

\`\`\`bash
minisign -Vm SHA256SUMS -P $release_key &&
  sha256sum --ignore-missing -c SHA256SUMS
\`\`\`

</details>

> Builds were independently [reproduced]($forge/src/branch/main/REPRODUCIBILITY.md) by: [Cherry Servers, Vultr, Hetzner, Scaleway and Gcore]($forge_run) (Android, Linux and Windows), [GitHub Actions]($github_run) (all platforms, [provenance attestation](https://github.com/$mirror/attestations)).
NOTES

mv "$release" "$out"
echo
echo "Attach every file in $out except notes.md, and end the release notes with notes.md."
