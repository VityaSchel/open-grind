#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

readonly tag_key=036F7D224297D873A4FCE9DA299E9A450132A28C
readonly forge=https://git.opengrind.org/open-grind/open-grind
readonly api=https://git.opengrind.org/api/v1/repos/open-grind/open-grind
readonly mirror=https://github.com/open-grind/open-grind

export OPEN_GRIND_MINISIGN_KEY="${OPEN_GRIND_MINISIGN_KEY:-$HOME/.config/open-grind/RWReleaseOpenGrindurRQcmR+NovOaU5IEU3LM5l6TcXJvOGYw2m4O+/minisign.key}"
export OPEN_GRIND_KEYSTORE_PROPERTIES="${OPEN_GRIND_KEYSTORE_PROPERTIES:-$HOME/.config/open-grind/keystore.properties}"

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)

fail() {
	echo "$1" >&2
	exit 1
}

usage() {
	cat >&2 <<EOF
usage: ci/sign-release.sh <tag> [-o outdir] [-p]

  Run ci/build-apple.sh <tag> first.
  outdir defaults to src-tauri/target/release/open-grind-<tag>.
  -p lets minisign ask for the passphrase for every file instead of once.

  OPEN_GRIND_MINISIGN_KEY        $OPEN_GRIND_MINISIGN_KEY
  OPEN_GRIND_KEYSTORE_PROPERTIES $OPEN_GRIND_KEYSTORE_PROPERTIES
EOF
	exit 2
}

arguments=("$0" "$@")
tag=""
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
	*)
		[ -z "$tag" ] || usage
		tag=$1
		;;
	esac
	shift
done
[ -n "$tag" ] || usage

macos=$root/src-tauri/target/release/apple-$tag/open-grind-$tag-macos.zip
ipa=$root/src-tauri/target/release/apple-$tag/open-grind-$tag-ios.ipa
for file in "$macos" "$ipa" "$OPEN_GRIND_MINISIGN_KEY" "$OPEN_GRIND_KEYSTORE_PROPERTIES"; do
	[ -f "$file" ] || fail "$file is missing"
done
[ -n "$out" ] || out=$root/src-tauri/target/release/open-grind-$tag
[ ! -e "$out" ] || fail "$out already exists"
[ -d "$(dirname "$out")" ] || fail "$(dirname "$out") is missing"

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
[ "$(git ls-remote "$forge.git" "refs/tags/$tag" | cut -f 1)" = "$(git -C "$root" rev-parse "refs/tags/$tag")" ] || fail "the forge has no $tag or another one, push it first"
commit=$(git -C "$root" rev-parse "refs/tags/$tag^{commit}")
version=$(git -C "$root" show "$commit:src-tauri/tauri.conf.json" | jq -r .version)
[ "v$version" = "$tag" ] || fail "tauri.conf.json is at $version, not $tag"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/builds" "$work/release"
run=$(curl -fsS "$api/actions/runs?workflow_id=build.yml&status=success&head_sha=$commit" |
	jq -c '[.workflow_runs[] | select(.event_payload | fromjson.inputs | .artifacts == "all" and .x86_64_providers == "all" and .arm64_providers == "all")][0] // empty')
[ -n "$run" ] || fail "build.yml has no finished run of $commit with every artifact and provider"
forge_run=$(jq -r .html_url <<<"$run")
run_id=$(jq -r .id <<<"$run")
bundle=$(curl -fsS "$api/actions/runs/$run_id/artifacts" | jq -r '.[] | select(.name == "open-grind-unsigned") | .archive_download_url')
[ -n "$bundle" ] || fail "$forge_run offers no open-grind-unsigned"
echo "── downloading the builds: $forge_run"
curl -fsSL -o "$work/bundle.zip" "$bundle"
unzip -q "$work/bundle.zip" -d "$work/builds"
diff <(cd "$work/builds" && printf '%s\n' * | sort) <(printf "open-grind-$tag-%s\n" \
	android-unsigned.apk android-{arm64-v8a,armeabi-v7a,x86,x86_64}-unsigned.apk \
	linux-{arm64,x86_64}.{AppImage,deb} windows-{arm64,x86_64}.exe | sort) || fail "$forge_run built other files than a release has"

(cd "$work/builds" && sha256sum -- * | sort) >"$work/bundle"
jobs=$(curl -fsS "$api/actions/runs/$run_id/jobs?limit=50")
logged_checksums() {
	local name job
	for name in "$@"; do
		job=$(jq -r --arg name "$name" 'map(select(.name == $name and .status == "success")) | if length == 1 then .[0].id else empty end' <<<"$jobs")
		[ -n "$job" ] || fail "$forge_run has no finished $name"
		curl -fsS "$api/actions/jobs/$job/logs" | sed -nE "s/^[^ ]+ ([0-9a-f]{64}  open-grind-$tag-[^ ]+)$/\1/p" || fail "the log of $name can't be read"
	done | sort
}
for provider in cherry vultr hetzner scaleway gcore; do
	case "$provider" in
	scaleway | gcore)
		names=("build-linux-arm64 ($provider)")
		built=$(grep -e -linux-arm64. "$work/bundle")
		;;
	*)
		names=("build-"{android,linux,windows-x64,windows-arm64}" ($provider)")
		built=$(grep -v -e -linux-arm64. "$work/bundle")
		;;
	esac
	logged=$(logged_checksums "${names[@]}")
	diff <(echo "$logged") <(echo "$built") || fail "$provider built other files"
	echo "── $provider built the same files"
done

echo "── checking the notarization of ${macos##*/}"
cp "$macos" "$work/"
nixpkgs=github:NixOS/nixpkgs/$(jq -r .nodes.nixpkgs.locked.rev "$root/flake.lock")
epoch=$(git -C "$root" log -1 --no-show-signature --format=%ct "$commit")
nix shell --option substituters https://cache.nixos.org/ "$nixpkgs"#{bun,rcodesign,zip,cctools} --command \
	env TZ=UTC LANG=C SOURCE_DATE_EPOCH="$epoch" bun "$root/scripts/package-macos.ts" --resign-ad-hoc "$work/${macos##*/}" ||
	fail "$macos is not a notarized release build"
mv "$work/${macos##*/}" "$work/builds/"

cp "$ipa" "$work/builds/"
built=$(TZ=UTC zipinfo -T "$work/builds/${ipa##*/}" | awk '$7 ~ /^[0-9]+[.][0-9]+$/ { print $7 }' | sort -u) || true
[ "$built" = "$(jq -nr "$epoch + $epoch % 2 | strftime(\"%Y%m%d.%H%M%S\")")" ] || fail "$ipa is not built from $tag"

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

> Builds were independently [reproduced]($forge/src/branch/main/REPRODUCIBILITY.md) by: [Cherry Servers, Vultr, Hetzner, Scaleway and Gcore]($forge_run) (Android, Linux and Windows). [GitHub Actions]($mirror/actions/workflows/reproduce.yml?query=branch%3A$tag) rebuilds every platform on its own and [attests]($mirror/attestations) the files if they match.
NOTES

mv "$release" "$out"
echo
echo "Attach every file in $out except notes.md, and end the release notes with notes.md."
