#!/bin/sh
# Prepares a minimal AlmaLinux 8 (glibc 2.28) container for building the
# releases: a compiler, Rust, and the tools that make .deb and .rpm files.
# A binary built against an old glibc runs on newer ones, not the other way.
set -eu

if command -v dnf >/dev/null 2>&1; then
    dnf install -y gcc binutils curl ca-certificates tar gzip findutils
fi

export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
if ! command -v rustup >/dev/null 2>&1; then
    curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable
fi
rustup toolchain install stable --profile minimal
cargo install --locked cargo-deb cargo-generate-rpm
