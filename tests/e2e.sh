#!/usr/bin/env sh
set -eu
cargo run --quiet -- compare-masks fixtures/reference.pgm fixtures/candidate.pgm | grep -q '"iou"'
cargo test --all-targets
