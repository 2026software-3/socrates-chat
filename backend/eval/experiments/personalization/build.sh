#!/usr/bin/env bash
# Run from repository root. Only the temporary build gets access to the experiment hooks.
set -euo pipefail
d=backend/eval/experiments/personalization
mkdir -p tmp/personalization
lab=$(mktemp -d "$PWD/tmp/personalization/build-XXXXXXXX")
cp -r backend/{src,Cargo.lock,Cargo.toml,rust-toolchain.toml} "$lab/"
ln -s "$PWD"/backend/{eval,migrations} "$lab/"
cp "$d/runner.rs" "$lab/src/bin/personalization.rs"
r="$lab/src/books/recommendations"
cat "$d/pilot.rs" >> "$r.rs"
cp "$d/focus.txt" "$r/"
python3 "$d/stage.py" "$r"
export CARGO_TARGET_DIR="$PWD/backend/target" CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=3
cd "$lab"
cargo build --locked --bin personalization
