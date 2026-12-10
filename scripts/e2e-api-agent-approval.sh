#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

API_PORT="${FF3D_E2E_PORT:-18080}"
API_TOKEN="$(openssl rand -hex 32)"
REVIEWER_TOKEN="$(openssl rand -hex 32)"
WORK_DIR="$(mktemp -d)"
API_PID=""

cleanup() {
  if [[ -n "$API_PID" ]]; then kill "$API_PID" 2>/dev/null || true; fi
  rm -rf "$WORK_DIR"
}
trap cleanup EXIT

export FF3D_API_HOST="127.0.0.1"
export FF3D_API_PORT="$API_PORT"
export FF3D_API_TOKEN="$API_TOKEN"
export FF3D_REVIEWER_TOKEN="$REVIEWER_TOKEN"
export FF3D_API_URL="http://127.0.0.1:$API_PORT"
export FF3D_STORE_PATH="$WORK_DIR/modatrix-store.json"

start_api() {
  ./target/debug/ff3d-api >>"$WORK_DIR/api.log" 2>&1 &
  API_PID=$!
  local ready=0
  for _ in $(seq 1 50); do
    if curl --silent --fail -H "Authorization: Bearer $API_TOKEN" "$FF3D_API_URL/api/v1/health" >/dev/null; then
      ready=1
      break
    fi
    sleep 0.2
  done
  if [[ "$ready" != "1" ]]; then
    cat "$WORK_DIR/api.log"
    echo "API did not become ready" >&2
    exit 1
  fi
}

start_api

curl --silent --show-error --fail \
  -H "Authorization: Bearer $API_TOKEN" \
  -H "Content-Type: application/json" \
  --data-binary @examples/demo_asset.json \
  "$FF3D_API_URL/api/v1/assets" >"$WORK_DIR/created.json"

./target/debug/ff3d-agent run \
  --asset-id "11111111-1111-4111-8111-111111111111" \
  --base-version 1 \
  --feedback "Change the demo arm skin weights using the reviewed proposal." \
  --operations-json examples/approved_operations.json >"$WORK_DIR/preview.json"

CHANGESET_ID="$(jq -er '.changeset_id' "$WORK_DIR/preview.json")"
IDEMPOTENCY_KEY="$(jq -er '.idempotency_key' "$WORK_DIR/preview.json")"
CANDIDATE_HASH="$(jq -er '.candidate_sha256' "$WORK_DIR/preview.json")"

# A commit without a separately authenticated reviewer approval must fail.
if ./target/debug/ff3d-agent commit \
  --asset-id "11111111-1111-4111-8111-111111111111" \
  --changeset-id "$CHANGESET_ID" \
  --approval-id "00000000-0000-4000-8000-000000000001" \
  --approved-by "e2e-reviewer" \
  --idempotency-key "$IDEMPOTENCY_KEY" >"$WORK_DIR/unauthorized-commit.json" 2>&1; then
  echo "Commit unexpectedly succeeded without reviewer approval" >&2
  exit 1
fi

./target/debug/ff3d-agent approve \
  --asset-id "11111111-1111-4111-8111-111111111111" \
  --changeset-id "$CHANGESET_ID" \
  --approved-by "e2e-reviewer" \
  --note "E2E reviewer explicitly approved the candidate." >"$WORK_DIR/approval.json"

APPROVAL_ID="$(jq -er '.approval_id' "$WORK_DIR/approval.json")"
[[ "$(jq -er '.candidate_sha256' "$WORK_DIR/approval.json")" == "$CANDIDATE_HASH" ]]

./target/debug/ff3d-agent commit \
  --asset-id "11111111-1111-4111-8111-111111111111" \
  --changeset-id "$CHANGESET_ID" \
  --approval-id "$APPROVAL_ID" \
  --approved-by "e2e-reviewer" \
  --idempotency-key "$IDEMPOTENCY_KEY" >"$WORK_DIR/commit.json"

curl --silent --show-error --fail \
  -H "Authorization: Bearer $API_TOKEN" \
  "$FF3D_API_URL/api/v1/assets/11111111-1111-4111-8111-111111111111" >"$WORK_DIR/final-asset.json"

[[ "$(jq -er '.version' "$WORK_DIR/final-asset.json")" == "2" ]]
[[ "$(jq -er '.meshes[0].vertices[1].weights[0]' "$WORK_DIR/final-asset.json")" == "0.25" ]]
[[ "$(jq -er '.meshes[0].vertices[1].weights[1]' "$WORK_DIR/final-asset.json")" == "0.75" ]]

# Prove that committed assets, version history and approval records survive process restart.
kill "$API_PID"
wait "$API_PID" 2>/dev/null || true
API_PID=""
start_api
curl --silent --show-error --fail \
  -H "Authorization: Bearer $API_TOKEN" \
  "$FF3D_API_URL/api/v1/assets/11111111-1111-4111-8111-111111111111/history" >"$WORK_DIR/history.json"
[[ "$(jq -er 'length' "$WORK_DIR/history.json")" == "2" ]]
curl --silent --show-error --fail \
  -H "Authorization: Bearer $API_TOKEN" \
  "$FF3D_API_URL/api/v1/assets/11111111-1111-4111-8111-111111111111" >"$WORK_DIR/recovered-asset.json"
[[ "$(jq -er '.version' "$WORK_DIR/recovered-asset.json")" == "2" ]]

echo "MODATRIX API-Agent approval + persistence E2E: PASS"
echo "changeset=$CHANGESET_ID"
echo "approval=$APPROVAL_ID"
echo "candidate_sha256=$CANDIDATE_HASH"
