#!/bin/sh
# Build the ADR-0051 shell's WASM core (the platform-neutral lib compiled for
# the browser) into web/mentaculus_core.wasm. Release profile: the debug
# image is ~34 MB of mostly dead weight.
set -e
cargo build --release --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/mentaculus_slop.wasm web/mentaculus_core.wasm
ls -la web/mentaculus_core.wasm
