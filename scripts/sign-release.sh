#!/bin/sh
# Signs a draft release that CI built (.github/workflows/release.yml, #272) and publishes it:
#
#   scripts/sign-release.sh agent-v0.5.0-beta.1
#
# Downloads the draft, recomputes every sum and compares it with the draft's SHA256SUMS, signs
# that list with the release key (over "<tag>\n<SHA256SUMS>", crates/update), uploads
# SHA256SUMS.sig and publishes. The key stays on this Mac.
set -e
cd "$(dirname "$0")/.."
tag="${1:?give the tag, such as agent-v0.5.0-beta.1}"
key="${MAKER_CONNECT_RELEASE_KEY:-$HOME/.config/maker-connect/release-key.pk8}"
[ -f "$key" ] || { echo "The release key is needed: $key" >&2; exit 1; }
out="dist/$tag"
rm -rf "$out"
mkdir -p "$out"
gh release download "$tag" --dir "$out"
[ ! -e "$out/SHA256SUMS.sig" ] || { echo "$tag is signed already" >&2; exit 1; }
(cd "$out" && shasum -a 256 -c SHA256SUMS)
listed=$(awk '{print $2}' "$out/SHA256SUMS" | sort)
present=$(cd "$out" && ls | grep -v '^SHA256SUMS' | sort)
[ "$listed" = "$present" ] || { echo "SHA256SUMS does not list exactly the draft's files" >&2; exit 1; }
cargo run -q -p maker-connect-update --example release-key -- sign "$key" "$tag" "$out/SHA256SUMS"
gh release upload "$tag" "$out/SHA256SUMS.sig"
gh release edit "$tag" --draft=false
gh release view "$tag" --json url -q .url
