# MODATRIX
Rust-first visual feedback bridge for 3D assets.

## Implemented baseline
- GLB 2.0 container validation and SHA-256 provenance.
- ASCII PGM binary-mask ingestion and IoU/difference metrics.
- MCP stdio JSON-RPC baseline.
- GitHub Actions: fmt, clippy, tests, release build.

## Build
```sh
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo build --release
```

## Honest scope boundary
This baseline is not a complete 3D editor. Calibrated camera solving, real GLB rendering, safe accessor/mesh editing, rig/skin/morph/animation modification, image transport to a hosted ChatGPT App and remote MCP deployment remain unimplemented. See docs/STATUS.md.
