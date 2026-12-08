#!/bin/sh
# Builds a release into dist/<tag>/. The hub and the agent are released apart, each with its
# own version: tags `hub-v0.2.0-beta.2` and `agent-v0.2.0-beta.2`.
#
#   scripts/build-release.sh hub v0.2.0-beta.2
#   scripts/build-release.sh agent v0.2.0-beta.2
#
# hub: the hub for every platform, as an archive that is ready to start:
#
#   maker-connect-hub[.exe]  the hub; printer profiles and PrusaSlicer's filaments are
#                              inside it
#   README.md, LICENSE
#
#   The archive holds no data: the database, its files and backups are made beside
#   the database when the hub starts, so unpacking a new release over an old one keeps them.
#
# agent: maker-connect-agent-<os>-<arch>[.exe] for every platform, and beside it
#   mc-silhouette-<os>-<arch>[.exe], the Silhouette cutter's own program (GPL-2.0-only, so a
#   program apart: docs/rules/drivers.md); the agent finds it beside itself (crates/agent/src/cutter.rs).
#   Likewise mc-oepl-<os>-<arch>[.exe], the OpenEPaperLink radio's program (CC BY-NC-SA 4.0).
#
# Both come with SHA256SUMS, signed with the release key (SHA256SUMS.sig, over the tag and
# the list; crates/update): the hub updates itself only to a signed release.
# The key: $MAKER_CONNECT_RELEASE_KEY, or ~/.config/maker-connect/release-key.pk8; never in
# the repository.
#
# Built on a Mac: macOS natively (Apple silicon and Intel),
# Windows and Linux with cargo-zigbuild. Only from a clean tree at
# the commit being tagged, so every build says the release it is.
#
# CI (.github/workflows/release.yml, #272) runs this per runner with MC_ONLY=<os> (only that
# os's targets; Windows built natively there) and MC_UNSIGNED=1 (no SHA256SUMS, no signature:
# the key never goes to GitHub). scripts/sign-release.sh then signs the draft on the Mac.
set -e
cd "$(dirname "$0")/.."
part="${1:?give hub or agent, then the version, such as v0.2.0-beta.1}"
version="${2:?give the version, such as v0.2.0-beta.1}"
case "$part" in
    hub) crate=maker-connect-hub ;;
    agent) crate=maker-connect-agent ;;
    *) echo "hub or agent, not $part" >&2; exit 1 ;;
esac
tag="$part-$version"
if [ -n "$(git status --porcelain --untracked-files=no)" ]; then
    echo "Commit first: a release is built from a clean tree." >&2
    exit 1
fi
only="${MC_ONLY:-}"
native_windows=""; case "$(uname -s)" in MINGW* | MSYS* | CYGWIN*) native_windows=1 ;; esac
key="${MAKER_CONNECT_RELEASE_KEY:-$HOME/.config/maker-connect/release-key.pk8}"
if [ -z "$MC_UNSIGNED" ]; then
    [ -f "$key" ] || { echo "The release key is needed: $key" >&2; exit 1; }
fi

out="dist/$tag"
rm -rf "$out"
mkdir -p "$out"

# The release each build says it is (`v0.2.0-beta.1`): the hub writes it into the databases
# it opens.
export MAKER_CONNECT_RELEASE="$version"

# The hub carries the network cameras (feature `cameras`). The laser design page (HS13, feature
# `laser-design`) is left out for now (owner, 2026-11-30: "de slicer en .../laser-design/ maar even
# uit de builds te laten"; the hub shows "Not in this hub's build."). To put it back: run
# scripts/laserfoundry-web.sh first and add `laser-design` to the features below.
features=""
# The hub's queries are checked against the `.sqlx/` cache, not a database (hub-core-v2.md §2.7).
export SQLX_OFFLINE=true

if [ "$part" = hub ]; then
    features="--features cameras"
fi

# os arch target(with a glibc for zig) how
targets="macos aarch64 aarch64-apple-darwin cargo
macos x86_64 x86_64-apple-darwin cargo
windows x86_64 x86_64-pc-windows-gnu zig
linux x86_64 x86_64-unknown-linux-gnu.2.31 zig
linux aarch64 aarch64-unknown-linux-gnu.2.31 zig
linux armv6 arm-unknown-linux-gnueabihf.2.28 zig"

echo "$targets" | while read -r os arch target how; do
    [ -n "$only" ] && [ "$os" != "$only" ] && continue
    # On a Windows runner: its own MSVC toolchain, as CI tests it.
    [ "$os" = windows ] && [ -n "$native_windows" ] && how=cargo && target=x86_64-pc-windows-msvc
    if [ "$how" = zig ]; then
        command -v cargo-zigbuild >/dev/null 2>&1 || { echo "cargo-zigbuild is needed" >&2; exit 1; }
    fi
    crates="-p $crate"; [ "$part" = agent ] && crates="$crates -p mc-silhouette -p mc-oepl"
    if [ "$how" = cargo ]; then
        cargo build --release --locked $crates $features --target "$target"
    else
        cargo zigbuild --release --locked $crates $features --target "$target"
    fi
    dir="target/${target%%.2.*}/release"
    exe=""; [ "$os" = windows ] && exe=".exe"
    if [ "$part" = agent ]; then
        cp "$dir/maker-connect-agent$exe" "$out/maker-connect-agent-$os-$arch$exe"
        cp "$dir/mc-silhouette$exe" "$out/mc-silhouette-$os-$arch$exe"
        cp "$dir/mc-oepl$exe" "$out/mc-oepl-$os-$arch$exe"
    else
        cp "$dir/maker-connect-hub$exe" "$out/maker-connect-hub-$os-$arch$exe.bin"
    fi
    echo "built $os-$arch"
done

if [ "$part" = agent ]; then
    [ -n "$MC_UNSIGNED" ] && { ls -la "$out"; exit 0; }
    (cd "$out" && shasum -a 256 maker-connect-* mc-silhouette-* mc-oepl-* > SHA256SUMS)
    cargo run -q -p maker-connect-update --example release-key -- sign "$key" "$tag" "$out/SHA256SUMS"
    ls -la "$out"
    exit 0
fi

# The hub's archives.
echo "$targets" | while read -r os arch target how; do
    [ -n "$only" ] && [ "$os" != "$only" ] && continue
    exe=""; [ "$os" = windows ] && exe=".exe"
    name="maker-connect-hub-$os-$arch"
    stage="$out/stage/$name"
    mkdir -p "$stage"
    cp "$out/$name$exe.bin" "$stage/maker-connect-hub$exe"
    cp README.md LICENSE "$stage/"
    if [ "$os" = windows ]; then
        if command -v zip >/dev/null 2>&1; then
            (cd "$out/stage" && zip -qr "../$name.zip" "$name")
        else
            (cd "$out/stage" && 7z a -tzip -bd "../$name.zip" "$name" >/dev/null)
        fi
    else
        tar -C "$out/stage" -czf "$out/$name.tar.gz" "$name"
    fi
    rm "$out/$name$exe.bin"
done
rm -rf "$out/stage"
[ -n "$MC_UNSIGNED" ] && { ls -la "$out"; exit 0; }
(cd "$out" && shasum -a 256 maker-connect-* > SHA256SUMS)
cargo run -q -p maker-connect-update --example release-key -- sign "$key" "$tag" "$out/SHA256SUMS"
ls -la "$out"
