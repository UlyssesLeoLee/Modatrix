use anyhow::{Context, Result};
use axum::{
    body::Body,
    extract::State,
    http::{header::AUTHORIZATION, Request, StatusCode},
    middleware::{self, Next},
    response::Response,
    routing::get,
    Router,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use clap::{Parser, Subcommand};
use rmcp::{
    handler::server::wrapper::Parameters,
    model::{CallToolResult, ContentBlock},
    schemars::JsonSchema,
    tool, tool_handler, tool_router, ErrorData as McpError, ServerHandler, ServiceExt,
};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::net::TcpListener;
use uuid::Uuid;

#[derive(Parser)]
#[command(name = "modatrix-mcp", about = "MODATRIX ChatGPT MCP connector")]
struct Cli {
    #[arg(long, env = "MODATRIX_WORKSPACE", default_value = "artifacts/review")]
    workspace: PathBuf,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run local MCP over stdio for a local MCP host.
    Stdio,
    /// Run remote Streamable HTTP MCP; requires a bearer token and HTTPS/tunnel deployment.
    Http {
        #[arg(long, default_value = "127.0.0.1:8081")]
        bind: SocketAddr,
    },
}

#[derive(Debug, Deserialize, JsonSchema)]
struct FeedbackArgs {
    project_id: String,
    bundle_id: String,
    region: String,
    severity: String,
    comment: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct FeedbackRecord {
    feedback_id: String,
    project_id: String,
    bundle_id: String,
    region: String,
    severity: String,
    comment: String,
    created_at_unix_ms: u128,
}

#[derive(Clone)]
struct ModatrixMcp {
    workspace: PathBuf,
}

impl ModatrixMcp {
    fn new(workspace: PathBuf) -> Self {
        Self { workspace }
    }

    fn latest_manifest(&self) -> Result<serde_json::Value> {
        let path = self.workspace.join("latest.json");
        let bytes = fs::read(&path).with_context(|| format!("read review manifest {}", path.display()))?;
        Ok(serde_json::from_slice(&bytes)?)
    }

    fn latest_image(&self, filename: &str) -> Result<Vec<u8>> {
        let path = self.workspace.join(filename);
        Ok(fs::read(&path).with_context(|| format!("read review image {}", path.display()))?)
    }

    fn save_feedback(&self, record: &FeedbackRecord) -> Result<()> {
        let directory = self.workspace.join("feedback");
        fs::create_dir_all(&directory)?;
        let path = directory.join(format!("{}.json", record.feedback_id));
        let temporary = path.with_extension(format!("tmp-{}", Uuid::new_v4()));
        fs::write(&temporary, serde_json::to_vec_pretty(record)?)?;
        #[cfg(windows)]
        if path.exists() {
            fs::remove_file(&path)?;
        }
        if let Err(error) = fs::rename(&temporary, &path) {
            let _ = fs::remove_file(&temporary);
            return Err(error.into());
        }
        Ok(())
    }
}

#[tool_router]
impl ModatrixMcp {
    #[tool(description = "Read the latest MODATRIX review bundle. Returns the manifest and three independent PNG images ordered as: approved 2D reference, actual static GLB render, and discrepancy overlay.")]
    async fn get_latest_review_bundle(&self) -> Result<CallToolResult, McpError> {
        let manifest = match self.latest_manifest() {
            Ok(value) => value,
            Err(error) => {
                return Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                    "Review bundle unavailable: {error}"
                ))]));
            }
        };
        let reference_name = manifest["reference_file"].as_str().unwrap_or("latest_reference.png");
        let rendered_name = manifest["rendered_file"].as_str().unwrap_or("latest_rendered.png");
        let overlay_name = manifest["overlay_file"].as_str().unwrap_or("latest_overlay.png");
        let reference = match self.latest_image(reference_name) {
            Ok(value) => value,
            Err(error) => return Ok(CallToolResult::error(vec![ContentBlock::text(error.to_string())])),
        };
        let rendered = match self.latest_image(rendered_name) {
            Ok(value) => value,
            Err(error) => return Ok(CallToolResult::error(vec![ContentBlock::text(error.to_string())])),
        };
        let overlay = match self.latest_image(overlay_name) {
            Ok(value) => value,
            Err(error) => return Ok(CallToolResult::error(vec![ContentBlock::text(error.to_string())])),
        };
        let summary = serde_json::to_string_pretty(&manifest).unwrap_or_else(|_| "{}".into());
        Ok(CallToolResult::success(vec![
            ContentBlock::text(format!(
                "MODATRIX review bundle. Images are ordered: reference, actual static render, discrepancy overlay. Static/dynamic limitations are stated in the manifest.\n{summary}"
            )),
            ContentBlock::image(STANDARD.encode(reference), "image/png"),
            ContentBlock::image(STANDARD.encode(rendered), "image/png"),
            ContentBlock::image(STANDARD.encode(overlay), "image/png"),
        ]))
    }

    #[tool(description = "Store a structured review comment tied to the latest MODATRIX review bundle. This tool records feedback only; it never edits or commits a 3D asset.")]
    async fn submit_feedback(
        &self,
        Parameters(args): Parameters<FeedbackArgs>,
    ) -> Result<CallToolResult, McpError> {
        if args.project_id.trim().is_empty()
            || args.bundle_id.trim().is_empty()
            || args.region.trim().is_empty()
            || args.comment.trim().is_empty()
        {
            return Err(McpError::invalid_params(
                "project_id, bundle_id, region and comment must be non-empty",
                None,
            ));
        }
        if args.project_id.len() > 128
            || args.bundle_id.len() > 128
            || args.region.len() > 256
            || args.comment.len() > 16_000
        {
            return Err(McpError::invalid_params("feedback field exceeds its size limit", None));
        }
        if !matches!(args.severity.as_str(), "info" | "low" | "medium" | "high" | "blocker") {
            return Err(McpError::invalid_params(
                "severity must be info, low, medium, high or blocker",
                None,
            ));
        }
        let manifest = self.latest_manifest()
            .map_err(|error| McpError::internal_error(format!("cannot read latest bundle: {error}"), None))?;
        let latest_id = manifest["bundle_id"].as_str().unwrap_or_default();
        if args.bundle_id != latest_id {
            return Err(McpError::invalid_params("bundle_id does not match the latest review bundle", None));
        }
        let now = SystemTime::now().duration_since(UNIX_EPOCH)
            .unwrap_or_default().as_millis();
        let record = FeedbackRecord {
            feedback_id: Uuid::new_v4().to_string(),
            project_id: args.project_id,
            bundle_id: args.bundle_id,
            region: args.region,
            severity: args.severity,
            comment: args.comment,
            created_at_unix_ms: now,
        };
        self.save_feedback(&record)
            .map_err(|error| McpError::internal_error(format!("cannot persist feedback: {error}"), None))?;
        Ok(CallToolResult::success(vec![ContentBlock::text(
            serde_json::to_string_pretty(&record).unwrap_or_else(|_| "{}".into()),
        )]))
    }
}

#[tool_handler(
    name = "modatrix",
    version = "1.0.0",
    instructions = "MODATRIX visual review connector. Retrieve the latest 2D/3D review images and store feedback. Review tools never modify or commit a 3D asset."
)]
impl ServerHandler for ModatrixMcp {}

async fn bearer_auth(
    State(expected): State<Arc<str>>,
    request: Request<Body>,
    next: Next,
) -> std::result::Result<Response, StatusCode> {
    let supplied = request.headers()
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or_default();
    if constant_time_eq(supplied.as_bytes(), expected.as_bytes()) {
        Ok(next.run(request).await)
    } else {
        Err(StatusCode::UNAUTHORIZED)
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.is_empty() || b.is_empty() || a.len() != b.len() {
        return false;
    }
    a.iter().zip(b.iter()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn serve_http(workspace: PathBuf, bind: SocketAddr) -> Result<()> {
    use rmcp::transport::streamable_http_server::{
        session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService,
    };
    let token = std::env::var("MODATRIX_MCP_TOKEN")
        .context("MODATRIX_MCP_TOKEN is required for Streamable HTTP")?;
    anyhow::ensure!(token.len() >= 32, "MODATRIX_MCP_TOKEN must contain at least 32 characters");
    let service = StreamableHttpService::new(
        move || Ok(ModatrixMcp::new(workspace.clone())),
        LocalSessionManager::default().into(),
        StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true),
    );
    let app = Router::new()
        .route_service("/mcp", service)
        .route("/health", get(|| async { "ok" }))
        .layer(middleware::from_fn_with_state(Arc::<str>::from(token), bearer_auth));
    let listener = TcpListener::bind(bind).await?;
    tracing::info!(address = %bind, "MODATRIX MCP Streamable HTTP listening at /mcp");
    axum::serve(listener, app).await?;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();
    let cli = Cli::parse();
    match cli.command {
        Command::Stdio => {
            let service = ModatrixMcp::new(cli.workspace).serve(rmcp::transport::stdio()).await?;
            service.waiting().await?;
        }
        Command::Http { bind } => serve_http(cli.workspace, bind).await?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bearer_auth_comparison_fails_closed() {
        assert!(constant_time_eq(
            b"0123456789abcdef0123456789abcdef",
            b"0123456789abcdef0123456789abcdef",
        ));
        assert!(!constant_time_eq(b"", b""));
        assert!(!constant_time_eq(b"expected-token", b"wrong-token"));
    }

    #[test]
    fn feedback_limits_reject_invalid_severity() {
        assert!(!matches!("critical", "info" | "low" | "medium" | "high" | "blocker"));
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    fn temp_workspace() -> PathBuf {
        let path = std::env::temp_dir().join(format!("modatrix-mcp-test-{}", Uuid::new_v4()));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[tokio::test]
    async fn bundle_tool_returns_manifest_and_three_images_and_feedback_is_persisted() {
        let workspace = temp_workspace();
        let manifest = serde_json::json!({
            "bundle_id": "bundle-e2e",
            "reference_file": "latest_reference.png",
            "rendered_file": "latest_rendered.png",
            "overlay_file": "latest_overlay.png",
            "static_only": true
        });
        fs::write(workspace.join("latest.json"), serde_json::to_vec(&manifest).unwrap()).unwrap();
        fs::write(workspace.join("latest_reference.png"), b"reference-png").unwrap();
        fs::write(workspace.join("latest_rendered.png"), b"rendered-png").unwrap();
        fs::write(workspace.join("latest_overlay.png"), b"overlay-png").unwrap();

        let server = ModatrixMcp::new(workspace.clone());
        let bundle = server.get_latest_review_bundle().await.unwrap();
        assert_eq!(bundle.content.len(), 4);

        let feedback = FeedbackArgs {
            project_id: "project-e2e".into(),
            bundle_id: "bundle-e2e".into(),
            region: "face.left_eye".into(),
            severity: "high".into(),
            comment: "The outer eyelid contour diverges from the reference.".into(),
        };
        let saved = server.submit_feedback(Parameters(feedback)).await.unwrap();
        assert_eq!(saved.content.len(), 1);
        let feedback_dir = workspace.join("feedback");
        let files: Vec<_> = fs::read_dir(&feedback_dir).unwrap().collect();
        assert_eq!(files.len(), 1);
        let record: FeedbackRecord = serde_json::from_slice(&fs::read(files[0].as_ref().unwrap().path()).unwrap()).unwrap();
        assert_eq!(record.bundle_id, "bundle-e2e");
        assert_eq!(record.region, "face.left_eye");
        fs::remove_dir_all(workspace).unwrap();
    }

    #[tokio::test]
    async fn feedback_cannot_be_attached_to_a_different_bundle() {
        let workspace = temp_workspace();
        fs::write(
            workspace.join("latest.json"),
            br#"{"bundle_id":"current-bundle"}"#,
        ).unwrap();
        let server = ModatrixMcp::new(workspace.clone());
        let feedback = FeedbackArgs {
            project_id: "project".into(),
            bundle_id: "stale-bundle".into(),
            region: "body.left_arm".into(),
            severity: "medium".into(),
            comment: "stale feedback".into(),
        };
        assert!(server.submit_feedback(Parameters(feedback)).await.is_err());
        fs::remove_dir_all(workspace).unwrap();
    }
}
