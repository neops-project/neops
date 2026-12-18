#!/bin/sh
# Builds the release files into dist/: a tarball for any distribution, a .deb
# for Debian and Ubuntu, an .rpm for Fedora, RHEL and openSUSE, and the
# checksums. Run it where packaging/setup-builder.sh has been run; the CI does
# this on a tag such as v0.1.0.
set -eu
cd "$(dirname "$0")/.."
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"

version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -n 1)
if [ -n "${CI_COMMIT_TAG:-}" ] && [ "v$version" != "$CI_COMMIT_TAG" ]; then
    echo "The tag $CI_COMMIT_TAG does not match version $version in Cargo.toml." >&2
    exit 1
fi
arch=$(uname -m)
target=${CARGO_TARGET_DIR:-target}
name="neops-$version-$arch-linux"

rm -rf dist
mkdir -p dist "dist/$name"

cargo build --release --locked
strip "$target/release/neops"
cp "$target/release/neops" man/neops.1 LICENSE README.md "dist/$name/"
tar --owner=0 --group=0 --sort=name -czf "dist/$name.tar.gz" -C dist "$name"
rm -rf "dist/$name"

# The packages take the binary from the build above.
cargo deb --no-build --no-strip -o dist/
cargo generate-rpm -o dist/

(cd dist && sha256sum ./* | sed 's| \./| |' > SHA256SUMS)
# For the release job of the CI, which names the files by version.
echo "VERSION=$version" > build.env
ls -l dist
