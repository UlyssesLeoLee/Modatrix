use axum::{
    extract::{Path, Request, State},
    http::{header::AUTHORIZATION, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use ff3d_domain::{AssetDocument, EditOperation};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    env,
    fs::{self, OpenOptions},
    io::Write,
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, RwLock},
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;
use sha2::{Digest, Sha256};

#[derive(Clone)]
struct AppState {
    store: Arc<RwLock<Store>>,
    store_path: Arc<PathBuf>,
    api_token: Arc<String>,
    reviewer_token: Arc<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Store {
    assets: HashMap<Uuid, AssetDocument>,
    history: HashMap<Uuid, Vec<AssetDocument>>,
    pending: HashMap<Uuid, PendingChangeSet>,
    approvals: HashMap<Uuid, ApprovalReceipt>,
    commits: HashMap<String, CommitReceipt>,
    reviews: HashMap<Uuid, Vec<ReviewFrame>>,
}

#[derive(Clone, Serialize, Deserialize)]
struct PendingChangeSet {
    asset_id: Uuid,
    base_version: u64,
    candidate: AssetDocument,
    idempotency_key: String,
    candidate_sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ReviewFrame {
    id: Uuid,
    asset_id: Uuid,
    asset_version: u64,
    created_at_unix_ms: u128,
    camera_position: [f32; 3],
    camera_target: [f32; 3],
    selected_anchor: Option<String>,
    motion_time_ms: Option<u64>,
    comment: String,
}

#[derive(Debug, Deserialize)]
struct NewReviewFrame {
    asset_version: u64,
    camera_position: [f32; 3],
    camera_target: [f32; 3],
    selected_anchor: Option<String>,
    motion_time_ms: Option<u64>,
    comment: String,
}

#[derive(Debug, Deserialize)]
struct PreviewRequest {
    base_version: u64,
    requested_by: String,
    idempotency_key: String,
    operations: Vec<EditOperation>,
}

#[derive(Debug, Serialize)]
struct PreviewResponse {
    changeset_id: Uuid,
    asset_id: Uuid,
    base_version: u64,
    operation_count: usize,
    idempotency_key: String,
    candidate_sha256: String,
    candidate: AssetDocument,
    status: &'static str,
}

#[derive(Debug, Deserialize)]
struct ApprovalRequest {
    approved_by: String,
    note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ApprovalReceipt {
    approval_id: Uuid,
    changeset_id: Uuid,
    asset_id: Uuid,
    base_version: u64,
    candidate_sha256: String,
    approved_by: String,
    note: String,
    status: String,
}

#[derive(Debug, Deserialize)]
struct CommitRequest {
    approval_id: Uuid,
    approved_by: String,
    idempotency_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CommitReceipt {
    commit_id: Uuid,
    asset_id: Uuid,
    previous_version: u64,
    new_version: u64,
    approved_by: String,
    idempotency_key: String,
    approval_id: Uuid,
    status: String,
}

#[derive(Debug, Serialize)]
struct ErrorBody {
    code: &'static str,
    message: String,
}

#[derive(Debug)]
struct ApiError(StatusCode, &'static str, String);

impl ApiError {
    fn bad_request(message: impl Into<String>) -> Self {
        Self(StatusCode::BAD_REQUEST, "bad_request", message.into())
    }
    fn not_found(message: impl Into<String>) -> Self {
        Self(StatusCode::NOT_FOUND, "not_found", message.into())
    }
    fn conflict(message: impl Into<String>) -> Self {
        Self(StatusCode::CONFLICT, "conflict", message.into())
    }
    fn internal(message: impl Into<String>) -> Self {
        Self(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", message.into())
    }
}

fn load_store(path: &std::path::Path) -> Result<Store, ApiError> {
    if !path.exists() {
        return Ok(Store::default());
    }
    let bytes = fs::read(path).map_err(|error| ApiError::internal(format!("read store: {error}")))?;
    let store: Store = serde_json::from_slice(&bytes)
        .map_err(|error| ApiError::internal(format!("parse store: {error}")))?;
    for (asset_id, asset) in &store.assets {
        if *asset_id != asset.id {
            return Err(ApiError::internal("persisted asset map key does not match asset id"));
        }
        asset.validate().map_err(|error| ApiError::internal(format!("invalid persisted asset: {error}")))?;
        let latest_history = store.history.get(asset_id).and_then(|history| history.last())
            .ok_or_else(|| ApiError::internal("persisted asset has no version history"))?;
        if latest_history != asset {
            return Err(ApiError::internal("persisted current asset differs from latest history entry"));
        }
    }
    for pending in store.pending.values() {
        pending.candidate.validate()
            .map_err(|error| ApiError::internal(format!("invalid persisted candidate: {error}")))?;
        if asset_hash(&pending.candidate)? != pending.candidate_sha256 {
            return Err(ApiError::internal("persisted candidate SHA-256 mismatch"));
        }
    }
    Ok(store)
}

fn persist_store(path: &std::path::Path, store: &Store) -> Result<(), ApiError> {
    if let Some(parent) = path.parent().filter(|parent| !parent.as_os_str().is_empty()) {
        fs::create_dir_all(parent).map_err(|error| ApiError::internal(format!("create store directory: {error}")))?;
    }
    let bytes = serde_json::to_vec_pretty(store)
        .map_err(|error| ApiError::internal(format!("serialize store: {error}")))?;
    let temporary = path.with_extension(format!("tmp-{}", Uuid::new_v4()));
    let write_result = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&temporary)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(error) = write_result {
        let _ = fs::remove_file(&temporary);
        return Err(ApiError::internal(format!("write store snapshot: {error}")));
    }
    #[cfg(windows)]
    if path.exists() {
        fs::remove_file(path).map_err(|error| ApiError::internal(format!("replace old store snapshot: {error}")))?;
    }
    if let Err(error) = fs::rename(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(ApiError::internal(format!("publish store snapshot: {error}")));
    }
    Ok(())
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(ErrorBody { code: self.1, message: self.2 })).into_response()
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.is_empty() || b.is_empty() || a.len() != b.len() { return false; }
    a.iter().zip(b.iter()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn asset_hash(asset: &AssetDocument) -> Result<String, ApiError> {
    let bytes = serde_json::to_vec(asset).map_err(|error| ApiError::internal(error.to_string()))?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

fn validate_approval_binding(
    pending: &PendingChangeSet,
    approval: &ApprovalReceipt,
    asset_id: Uuid,
    changeset_id: Uuid,
    approved_by: &str,
) -> Result<(), ApiError> {
    if approval.asset_id != asset_id
        || approval.changeset_id != changeset_id
        || approval.base_version != pending.base_version
        || approval.candidate_sha256 != pending.candidate_sha256
        || approval.approved_by != approved_by
        || asset_hash(&pending.candidate)? != approval.candidate_sha256
    {
        return Err(ApiError::conflict(
            "approval does not match this exact candidate, asset, version and reviewer",
        ));
    }
    Ok(())
}

async fn auth_middleware(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response, StatusCode> {
    let actual = request.headers()
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or_default();
    if constant_time_eq(actual.as_bytes(), state.api_token.as_bytes()) {
        Ok(next.run(request).await)
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "service": "frameforge3d-rust-api",
        "status": "ok",
        "implementation": "mvp"
    }))
}

async fn create_asset(
    State(state): State<AppState>,
    Json(mut asset): Json<AssetDocument>,
) -> Result<(StatusCode, Json<AssetDocument>), ApiError> {
    asset.version = 1;
    asset.validate().map_err(|error| ApiError::bad_request(error.to_string()))?;
    let mut store_guard = state.store.write().map_err(|_| ApiError::internal("store lock poisoned"))?;
    let mut candidate_store = store_guard.clone();
    if candidate_store.assets.contains_key(&asset.id) {
        return Err(ApiError::conflict("asset id already exists"));
    }
    candidate_store.history.insert(asset.id, vec![asset.clone()]);
    candidate_store.assets.insert(asset.id, asset.clone());
    persist_store(&state.store_path, &candidate_store)?;
    *store_guard = candidate_store;
    Ok((StatusCode::CREATED, Json(asset)))
}

async fn get_asset(
    State(state): State<AppState>,
    Path(asset_id): Path<Uuid>,
) -> Result<Json<AssetDocument>, ApiError> {
    let store = state.store.read().map_err(|_| ApiError::internal("store lock poisoned"))?;
    let asset = store.assets.get(&asset_id).cloned()
        .ok_or_else(|| ApiError::not_found(format!("asset {asset_id}")))?;
    Ok(Json(asset))
}

async fn get_history(
    State(state): State<AppState>,
    Path(asset_id): Path<Uuid>,
) -> Result<Json<Vec<AssetDocument>>, ApiError> {
    let store = state.store.read().map_err(|_| ApiError::internal("store lock poisoned"))?;
    let history = store.history.get(&asset_id).cloned()
        .ok_or_else(|| ApiError::not_found(format!("asset {asset_id}")))?;
    Ok(Json(history))
}

async fn add_review(
    State(state): State<AppState>,
    Path(asset_id): Path<Uuid>,
    Json(request): Json<NewReviewFrame>,
) -> Result<(StatusCode, Json<ReviewFrame>), ApiError> {
    if request.comment.trim().is_empty() {
        return Err(ApiError::bad_request("review comment is empty"));
    }
    if !request.camera_position.iter().all(|value| value.is_finite())
        || !request.camera_target.iter().all(|value| value.is_finite())
    {
        return Err(ApiError::bad_request("camera values must be finite"));
    }
    let mut store_guard = state.store.write().map_err(|_| ApiError::internal("store lock poisoned"))?;
    let mut candidate_store = store_guard.clone();
    let asset = candidate_store.assets.get(&asset_id)
        .ok_or_else(|| ApiError::not_found(format!("asset {asset_id}")))?;
    if asset.version != request.asset_version {
        return Err(ApiError::conflict("review references a stale asset version"));
    }
    let now = SystemTime::now().duration_since(UNIX_EPOCH)
        .map_err(|_| ApiError::internal("system clock is before UNIX epoch"))?
        .as_millis();
    let review = ReviewFrame {
        id: Uuid::new_v4(),
        asset_id,
        asset_version: request.asset_version,
        created_at_unix_ms: now,
        camera_position: request.camera_position,
        camera_target: request.camera_target,
        selected_anchor: request.selected_anchor,
        motion_time_ms: request.motion_time_ms,
        comment: request.comment,
    };
    candidate_store.reviews.entry(asset_id).or_default().push(review.clone());
    persist_store(&state.store_path, &candidate_store)?;
    *store_guard = candidate_store;
    Ok((StatusCode::CREATED, Json(review)))
}

async fn preview_changeset(
    State(state): State<AppState>,
    Path(asset_id): Path<Uuid>,
    Json(request): Json<PreviewRequest>,
) -> Result<(StatusCode, Json<PreviewResponse>), ApiError> {
    if request.operations.is_empty() {
        return Err(ApiError::bad_request("changeset must contain at least one operation"));
    }
    if request.requested_by.trim().is_empty() || request.idempotency_key.trim().is_empty() {
        return Err(ApiError::bad_request("requested_by and idempotency_key are required"));
    }
    let mut store_guard = state.store.write().map_err(|_| ApiError::internal("store lock poisoned"))?;
    let mut candidate_store = store_guard.clone();
    let current = candidate_store.assets.get(&asset_id).cloned()
        .ok_or_else(|| ApiError::not_found(format!("asset {asset_id}")))?;
    if current.version != request.base_version {
        return Err(ApiError::conflict(format!(
            "stale base version: requested {}, current {}",
            request.base_version, current.version
        )));
    }
    let candidate = current.apply_operations(&request.operations)
        .map_err(|error| ApiError::bad_request(error.to_string()))?;
    let changeset_id = Uuid::new_v4();
    let candidate_sha256 = asset_hash(&candidate)?;
    candidate_store.pending.insert(changeset_id, PendingChangeSet {
        asset_id,
        base_version: request.base_version,
        candidate: candidate.clone(),
        idempotency_key: request.idempotency_key.clone(),
        candidate_sha256: candidate_sha256.clone(),
    });
    let response = (StatusCode::CREATED, Json(PreviewResponse {
        changeset_id,
        asset_id,
        base_version: request.base_version,
        operation_count: request.operations.len(),
        idempotency_key: request.idempotency_key,
        candidate_sha256,
        candidate,
        status: "preview_ready",
    }));
    persist_store(&state.store_path, &candidate_store)?;
    *store_guard = candidate_store;
    Ok(response)
}

async fn approve_changeset(
    State(state): State<AppState>,
    Path((asset_id, changeset_id)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
    Json(request): Json<ApprovalRequest>,
) -> Result<(StatusCode, Json<ApprovalReceipt>), ApiError> {
    if request.approved_by.trim().is_empty() || request.note.trim().is_empty() {
        return Err(ApiError::bad_request("approved_by and a non-empty approval note are required"));
    }
    if request.approved_by.len() > 128 || request.note.len() > 2_000 {
        return Err(ApiError::bad_request("approval fields exceed their size limits"));
    }
    let supplied = headers.get("x-reviewer-token")
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    if !constant_time_eq(supplied.as_bytes(), state.reviewer_token.as_bytes()) {
        return Err(ApiError(StatusCode::UNAUTHORIZED, "reviewer_unauthorized", "reviewer approval credential is invalid".into()));
    }

    let mut store_guard = state.store.write().map_err(|_| ApiError::internal("store lock poisoned"))?;
    let mut candidate_store = store_guard.clone();
    let pending = candidate_store.pending.get(&changeset_id).cloned()
        .ok_or_else(|| ApiError::not_found(format!("changeset {changeset_id}")))?;
    if pending.asset_id != asset_id {
        return Err(ApiError::bad_request("changeset does not belong to this asset"));
    }
    let current = candidate_store.assets.get(&asset_id)
        .ok_or_else(|| ApiError::not_found(format!("asset {asset_id}")))?;
    if current.version != pending.base_version {
        return Err(ApiError::conflict("asset changed after preview; create a new preview"));
    }
    if asset_hash(&pending.candidate)? != pending.candidate_sha256 {
        return Err(ApiError::conflict("candidate hash changed after preview"));
    }

    let approval = ApprovalReceipt {
        approval_id: Uuid::new_v4(),
        changeset_id,
        asset_id,
        base_version: pending.base_version,
        candidate_sha256: pending.candidate_sha256,
        approved_by: request.approved_by,
        note: request.note,
        status: "approved".into(),
    };
    candidate_store.approvals.insert(approval.approval_id, approval.clone());
    persist_store(&state.store_path, &candidate_store)?;
    *store_guard = candidate_store;
    Ok((StatusCode::CREATED, Json(approval)))
}

async fn commit_changeset(
    State(state): State<AppState>,
    Path((asset_id, changeset_id)): Path<(Uuid, Uuid)>,
    Json(request): Json<CommitRequest>,
) -> Result<Json<CommitReceipt>, ApiError> {
    if request.approved_by.trim().is_empty() || request.idempotency_key.trim().is_empty() {
        return Err(ApiError::bad_request("approved_by and idempotency_key are required"));
    }
    let mut store_guard = state.store.write().map_err(|_| ApiError::internal("store lock poisoned"))?;
    let mut candidate_store = store_guard.clone();
    if let Some(receipt) = candidate_store.commits.get(&request.idempotency_key) {
        if receipt.asset_id == asset_id && receipt.approval_id == request.approval_id {
            return Ok(Json(receipt.clone()));
        }
        return Err(ApiError::conflict("idempotency key was already used for another asset or approval"));
    }
    let pending = candidate_store.pending.get(&changeset_id).cloned()
        .ok_or_else(|| ApiError::not_found(format!("changeset {changeset_id}")))?;
    if pending.asset_id != asset_id {
        return Err(ApiError::bad_request("changeset does not belong to this asset"));
    }
    if pending.idempotency_key != request.idempotency_key {
        return Err(ApiError::conflict("idempotency key does not match preview"));
    }
    let approval = candidate_store.approvals.get(&request.approval_id).cloned()
        .ok_or_else(|| ApiError::conflict("a separately authenticated reviewer approval is required"))?;
    validate_approval_binding(
        &pending,
        &approval,
        asset_id,
        changeset_id,
        &request.approved_by,
    )?;
    let current = candidate_store.assets.get(&asset_id).cloned()
        .ok_or_else(|| ApiError::not_found(format!("asset {asset_id}")))?;
    if current.version != pending.base_version {
        return Err(ApiError::conflict("asset changed after preview; create a new preview"));
    }

    let previous_version = current.version;
    let mut committed = pending.candidate;
    committed.version = previous_version.checked_add(1)
        .ok_or_else(|| ApiError::conflict("asset version counter exhausted"))?;
    committed.validate().map_err(|error| ApiError::bad_request(error.to_string()))?;
    let new_version = committed.version;
    candidate_store.assets.insert(asset_id, committed.clone());
    candidate_store.history.entry(asset_id).or_default().push(committed);
    let receipt = CommitReceipt {
        commit_id: Uuid::new_v4(),
        asset_id,
        previous_version,
        new_version,
        approved_by: request.approved_by,
        idempotency_key: request.idempotency_key.clone(),
        approval_id: request.approval_id,
        status: "committed".into(),
    };
    candidate_store.commits.insert(request.idempotency_key, receipt.clone());
    candidate_store.pending.remove(&changeset_id);
    persist_store(&state.store_path, &candidate_store)?;
    *store_guard = candidate_store;
    Ok(Json(receipt))
}

fn build_router(state: AppState) -> Router {
    Router::new()
        .route("/api/v1/health", get(health))
        .route("/api/v1/assets", post(create_asset))
        .route("/api/v1/assets/{asset_id}", get(get_asset))
        .route("/api/v1/assets/{asset_id}/history", get(get_history))
        .route("/api/v1/assets/{asset_id}/reviews", post(add_review))
        .route("/api/v1/assets/{asset_id}/changesets/preview", post(preview_changeset))
        .route(
            "/api/v1/assets/{asset_id}/changesets/{changeset_id}/approve",
            post(approve_changeset),
        )
        .route(
            "/api/v1/assets/{asset_id}/changesets/{changeset_id}/commit",
            post(commit_changeset),
        )
        .layer(middleware::from_fn_with_state(state.clone(), auth_middleware))
        .with_state(state)
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(env::var("RUST_LOG").unwrap_or_else(|_| "info".into()))
        .init();

    let host = env::var("FF3D_API_HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let port = env::var("FF3D_API_PORT").ok().and_then(|value| value.parse().ok()).unwrap_or(8080);
    let token = env::var("FF3D_API_TOKEN").expect("FF3D_API_TOKEN must be configured; no insecure default is allowed");
    let reviewer_token = env::var("FF3D_REVIEWER_TOKEN").expect("FF3D_REVIEWER_TOKEN must be configured");
    assert!(token.len() >= 32, "FF3D_API_TOKEN must contain at least 32 characters");
    assert!(reviewer_token.len() >= 32, "FF3D_REVIEWER_TOKEN must contain at least 32 characters");
    assert_ne!(token, reviewer_token, "API and reviewer credentials must be distinct");
    let store_path = PathBuf::from(
        env::var("FF3D_STORE_PATH").unwrap_or_else(|_| "data/modatrix-store.json".into()),
    );
    let initial_store = load_store(&store_path).expect("load persisted MODATRIX store");
    let state = AppState {
        store: Arc::new(RwLock::new(initial_store)),
        store_path: Arc::new(store_path),
        api_token: Arc::new(token),
        reviewer_token: Arc::new(reviewer_token),
    };
    let app = build_router(state);
    let address: SocketAddr = format!("{host}:{port}").parse().expect("valid bind address");
    let listener = tokio::net::TcpListener::bind(address).await.expect("bind API listener");
    tracing::info!(%address, "FrameForge 3D Rust API listening");
    axum::serve(listener, app).await.expect("serve API");
}


#[cfg(test)]
mod auth_tests {
    use super::constant_time_eq;

    #[test]
    fn api_tokens_require_exact_nonempty_match() {
        let token = b"0123456789abcdef0123456789abcdef";
        assert!(constant_time_eq(token, token));
        assert!(!constant_time_eq(token, b"0123456789abcdef0123456789abcdeg"));
        assert!(!constant_time_eq(token, b""));
        assert!(!constant_time_eq(b"", b""));
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn pending_and_approval() -> (PendingChangeSet, ApprovalReceipt) {
        let asset: AssetDocument = serde_json::from_str(include_str!("../../../examples/demo_asset.json")).unwrap();
        let asset_id = asset.id;
        let changeset_id = Uuid::from_u128(99);
        let hash = asset_hash(&asset).unwrap();
        let pending = PendingChangeSet {
            asset_id,
            base_version: asset.version,
            candidate: asset,
            idempotency_key: "test-idempotency".into(),
            candidate_sha256: hash.clone(),
        };
        let approval = ApprovalReceipt {
            approval_id: Uuid::from_u128(100),
            changeset_id,
            asset_id,
            base_version: pending.base_version,
            candidate_sha256: hash,
            approved_by: "human-reviewer".into(),
            note: "reviewed".into(),
            status: "approved".into(),
        };
        (pending, approval)
    }

    #[test]
    fn approval_is_bound_to_exact_candidate_and_reviewer() {
        let (pending, approval) = pending_and_approval();
        assert!(validate_approval_binding(
            &pending,
            &approval,
            approval.asset_id,
            approval.changeset_id,
            "human-reviewer",
        ).is_ok());
        assert!(validate_approval_binding(
            &pending,
            &approval,
            approval.asset_id,
            approval.changeset_id,
            "different-reviewer",
        ).is_err());
        assert!(validate_approval_binding(
            &pending,
            &approval,
            Uuid::from_u128(101),
            approval.changeset_id,
            "human-reviewer",
        ).is_err());
    }

    #[test]
    fn approval_rejects_modified_candidate_hash() {
        let (pending, mut approval) = pending_and_approval();
        approval.candidate_sha256 = "0".repeat(64);
        assert!(validate_approval_binding(
            &pending,
            &approval,
            approval.asset_id,
            approval.changeset_id,
            "human-reviewer",
        ).is_err());
    }

    #[test]
    fn bearer_auth_fails_closed_for_empty_values() {
        assert!(!constant_time_eq(b"", b""));
        assert!(!constant_time_eq(b"nonempty-token", b""));
    }
}


#[cfg(test)]
mod persistence_tests {
    use super::*;

    #[test]
    fn asset_preview_approval_and_commit_records_survive_restart() {
        let root = env::temp_dir().join(format!("modatrix-store-test-{}", Uuid::new_v4()));
        let path = root.join("state.json");
        let asset: AssetDocument =
            serde_json::from_str(include_str!("../../../examples/demo_asset.json")).unwrap();
        let asset_id = asset.id;
        let changeset_id = Uuid::new_v4();
        let approval_id = Uuid::new_v4();
        let commit_id = Uuid::new_v4();
        let candidate_hash = asset_hash(&asset).unwrap();

        let mut store = Store::default();
        store.history.insert(asset_id, vec![asset.clone()]);
        store.assets.insert(asset_id, asset.clone());
        store.pending.insert(changeset_id, PendingChangeSet {
            asset_id,
            base_version: asset.version,
            candidate: asset.clone(),
            idempotency_key: "persisted-preview-key".into(),
            candidate_sha256: candidate_hash.clone(),
        });
        store.approvals.insert(approval_id, ApprovalReceipt {
            approval_id,
            changeset_id,
            asset_id,
            base_version: asset.version,
            candidate_sha256: candidate_hash.clone(),
            approved_by: "reviewer".into(),
            note: "persisted approval".into(),
            status: "approved".into(),
        });
        store.commits.insert("persisted-commit-key".into(), CommitReceipt {
            commit_id,
            asset_id,
            previous_version: asset.version,
            new_version: asset.version + 1,
            approved_by: "reviewer".into(),
            idempotency_key: "persisted-commit-key".into(),
            approval_id,
            status: "committed".into(),
        });

        persist_store(&path, &store).unwrap();
        let restored = load_store(&path).unwrap();
        assert_eq!(restored.assets.get(&asset_id), Some(&asset));
        assert_eq!(restored.pending.get(&changeset_id).unwrap().candidate_sha256, candidate_hash);
        assert_eq!(restored.approvals.get(&approval_id).unwrap().approved_by, "reviewer");
        assert_eq!(restored.commits.get("persisted-commit-key").unwrap().commit_id, commit_id);

        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn corrupted_persisted_store_is_rejected() {
        let root = env::temp_dir().join(format!("modatrix-corrupt-store-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("state.json");
        fs::write(&path, b"{ this is not json").unwrap();
        assert!(load_store(&path).is_err());
        fs::remove_dir_all(root).unwrap();
    }
}
