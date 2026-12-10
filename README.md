# MODATRIX

**Pure-Rust visual feedback-to-geometry workbench**

MODATRIX compares 2D references with 3D GLB assets, generates reproducible visual evidence, connects to ChatGPT through MCP, stores structured feedback, and applies bounded geometry proposals as immutable candidates.

## Source package

The complete Rust source, IPA-style engineering documents, schemas, fixtures, tests and GitHub Actions workflow are packaged in [MODATRIX Rust V1.0](releases/MODATRIX_Rust_V1.0.tar.xz).

Extract and build:

```bash
tar -xJf releases/MODATRIX_Rust_V1.0.tar.xz
cd MODATRIX_Rust_V1.0
cargo test --all-targets
cargo run --release -- e2e --fixtures fixtures/e2e --out artifacts
```

## Current scope

This release targets a complete static visual-review and bounded geometry-delta workflow: camera pose refinement, silhouette comparison, depth-buffered CPU rendering, safe GLB POSITION edits, MCP image feedback and deterministic E2E tests.

It does not yet claim production skinning, morph animation, cloth, groom, physics, topology remeshing, semantic segmentation or automatic natural-language-to-vertex-delta synthesis. Those capabilities remain explicit follow-on engineering work.

**MODATRIX — Don't just review. Transform.**
