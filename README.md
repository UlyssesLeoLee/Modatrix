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

## Current limitations

This branch now has the Rust domain/API/Agent foundation and a Bevy shell. It is not yet a complete production DCC application. The next engineering stages are persistent storage, real GLB import/export and round-trip validation, multi-view 2D/3D calibration, OpenCV-equivalent Rust vision, MCP image transport to ChatGPT, and a real Bevy asset-review UI. Those stages must be backed by executable tests; no mock or static fixture is treated as production evidence.

**MODATRIX — Don't just review. Transform.**