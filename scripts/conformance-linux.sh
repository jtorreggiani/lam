#!/bin/sh
# Run the declared Linux x86-64 target without changing the host source tree.
# Docker Desktop on arm64 uses emulation; these are correctness, not speed tests.
set -eu
cd "$(dirname "$0")/.."
repo_dir=$(pwd)
mkdir -p target/conformance-linux
# Pin the official Rust image used for this validation environment.
image_ref=rust:1.93.1-bookworm@sha256:7c4ae649a84014c467d79319bbf17ce2632ae8b8be123ac2fb2ea5be46823f31
docker run --rm --platform linux/amd64 \
  --mount "type=bind,source=$repo_dir,target=/src,readonly" \
  --mount "type=bind,source=$repo_dir/target/conformance-linux,target=/evidence" \
  --workdir /src \
  --env CARGO_TARGET_DIR=/tmp/lam-target \
  --env CARGO_BUILD_JOBS=4 \
  --env LAM_FUZZ_SEED=20261206 --env LAM_FUZZ_CASES=10000 \
  --env LAM_STREAM_CASES=64 --env LAM_TERM_CASES=512 \
  "$image_ref" sh -ec '
    git config --global --add safe.directory /src
    uname -a > /evidence/container.txt
    rustc -Vv >> /evidence/container.txt
    python3 -m unittest discover -s scripts -p "test_*.py" -q
    # Warm builds before the per-test evidence collector applies its timeouts.
    cargo test --locked --no-run
    cargo test --locked --release --no-run
    python3 scripts/conformance.py --run --require-local-tests --output /evidence
  '
