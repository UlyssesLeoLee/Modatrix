# MODATRIX

**Pure-Rust 3D review, edit planning and approval workbench**

MODATRIX is designed around a verifiable loop:

**Review → Understand → Plan → Preview → Approve → Commit → Verify**

## Workspace

| Crate | Responsibility | Current implementation |
|---|---|---|
| `ff3d-domain` | Mesh, skeleton, skin weights, animation clips and edit operations | Typed domain model, validation, transactional candidate edits |
| `ff3d-api` | Asset API, review frames, preview and commit | Rust/Axum API with version checks, candidate hashes and separate reviewer approval |
| `ff3d-agent` | AI planner and workflow orchestration | Rust-native DAG CLI; OpenAI-compatible planner; preview, approve and commit commands |
| `ff3d-vision` | 2D/3D visual calibration | GLB static-scene import, camera extrinsics refinement, CPU depth-buffer rendering, silhouette metrics and PNG evidence bundle |
| `ff3d-mcp` | ChatGPT connector | MCP stdio/Streamable HTTP; returns reference/render/overlay images and stores structured feedback |
| `desktop-shell` | 3D desktop workspace | Bevy shell prototype; production GLB viewer integration remains in progress |

The runtime is Rust-only. The Python LangGraph service has been removed. The Agent crate implements the required graph workflow directly in Rust; no Python, Node or external LangGraph runtime is required.

## Build and test

```bash
rustup update stable
cargo fmt --all
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test --workspace --all-features --all-targets
cargo build --workspace --all-features --all-targets
```

## Run the API

Configure two distinct high-entropy credentials (at least 32 characters):

```bash
export FF3D_API_TOKEN="replace-with-a-random-api-token-of-at-least-32-chars"
export FF3D_REVIEWER_TOKEN="replace-with-a-different-reviewer-token-of-at-least-32-chars"
cargo run -p ff3d-api
```

The API refuses to start when either credential is missing, too short, or identical. The reviewer credential is not given to the AI planner. The default JSON snapshot store is `data/modatrix-store.json`; set `FF3D_STORE_PATH` to move it outside the repository. The default JSON snapshot store is `data/modatrix-store.json`; set `FF3D_STORE_PATH` to move it outside the repository.

## Run the Rust Agent

With a local OpenAI-compatible endpoint:

```bash
export FF3D_API_TOKEN="..."
export FF3D_LLM_BASE_URL="http://127.0.0.1:1234/v1"
export FF3D_LLM_MODEL="your-local-model"

cargo run -p ff3d-agent -- run \
  --asset-id "<asset-uuid>" \
  --base-version 1 \
  --feedback "Reduce the wrist twist while preserving palm contact."
```

Or supply a reviewed operation plan:

```bash
cargo run -p ff3d-agent -- run \
  --asset-id "<asset-uuid>" \
  --base-version 1 \
  --feedback "Apply the reviewed edit." \
  --operations-json examples/approved_operations.json
```

The Agent fetches the authoritative asset, plans or reads operations, validates them against the domain model, and creates a preview. It never commits automatically. Run `bash scripts/e2e-api-agent-approval.sh` to exercise API creation, preview, approval, commit and process-restart recovery.

Approval is a separate operation, using a distinct reviewer credential:

```bash
export FF3D_REVIEWER_TOKEN="..."
cargo run -p ff3d-agent -- approve \
  --asset-id "<asset-uuid>" \
  --changeset-id "<changeset-uuid>" \
  --approved-by "reviewer-id" \
  --note "Reviewed candidate and accepted the proposed changes."
```

Then commit the exact approved candidate:

```bash
cargo run -p ff3d-agent -- commit \
  --asset-id "<asset-uuid>" \
  --changeset-id "<changeset-uuid>" \
  --approval-id "<approval-uuid>" \
  --approved-by "reviewer-id" \
  --idempotency-key "<same-key-used-for-preview>"
```

## Security invariants

- API authentication fails closed; no development token is silently supplied.
- Reviewer approval uses a separate credential and a server-side approval record.
- Approval binds the exact asset, changeset, base version, candidate SHA-256 and reviewer identity.
- A stale preview or modified candidate cannot be committed.
- Commit is idempotent and increments the asset version with checked arithmetic.
- Skeleton parent cycles are rejected.
- Skin-weight normalization uses f64 accumulation to avoid f32 overflow.
- The Agent cannot approve its own proposal unless it has the separate reviewer credential.

## Generate a visual review bundle

The Rust Vision crate imports a GLB scene, refines camera extrinsics from visible 3D-to-2D correspondences, renders static geometry, compares silhouettes and writes a review bundle:

```bash
cargo run -p ff3d-vision -- review \
  --model path/to/character.glb \
  --reference path/to/reference.png \
  --calibration examples/camera_calibration.json \
  --out artifacts/review
```

The output contains `latest.json`, `latest_reference.png`, `latest_rendered.png` and `latest_overlay.png`.

## Connect ChatGPT through MCP

Local stdio connection:

```bash
MODATRIX_WORKSPACE=artifacts/review cargo run -p ff3d-mcp -- stdio
```

Remote Streamable HTTP connection:

```bash
export MODATRIX_MCP_TOKEN="$(openssl rand -hex 32)"
MODATRIX_WORKSPACE=artifacts/review cargo run -p ff3d-mcp -- http --bind 127.0.0.1:8081
```

The remote endpoint is `/mcp`. Expose it to a remote ChatGPT client only through HTTPS/TLS and an authenticated tunnel or reverse proxy. The connector returns three independent PNG image blocks (reference, actual static render, discrepancy overlay). Its feedback tool stores a comment tied to the exact bundle ID; it cannot edit or commit a model.

## Current limitations

This branch now has the Rust domain/API/Agent foundation, JSON snapshot persistence, a static GLB review pipeline, an MCP image-feedback connector and a Bevy shell. It is not yet a complete production DCC application. The next engineering stages are lossless GLB import/export and round-trip validation, multi-view 2D/3D calibration, dynamic skin/morph/animation evaluation, persistent evidence indexing, ChatGPT account-level connection validation, and a real Bevy asset-review UI. Those stages must be backed by executable tests; no mock or static fixture is treated as production evidence.

**MODATRIX — Don't just review. Transform.**