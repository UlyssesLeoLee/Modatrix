use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use ff3d_domain::{AssetDocument, EditOperation};
use reqwest::{header::HeaderMap, Client, RequestBuilder};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    fs,
    path::PathBuf,
};
use uuid::Uuid;

#[derive(Parser)]
#[command(name = "modatrix-agent", about = "Pure-Rust review-to-edit workflow runner")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Fetch an asset, plan operations, validate and create a non-committing preview.
    Run(RunArgs),
    /// Record a separate reviewer approval for a pending preview.
    Approve(ApproveArgs),
    /// Commit a previously approved preview.
    Commit(CommitArgs),
}

#[derive(Args)]
struct CommonApiArgs {
    #[arg(long, env = "FF3D_API_URL", default_value = "http://127.0.0.1:8080")]
    api_url: String,
    #[arg(long, env = "FF3D_API_TOKEN")]
    api_token: String,
}

#[derive(Args)]
struct RunArgs {
    #[command(flatten)]
    api: CommonApiArgs,
    #[arg(long)]
    asset_id: Uuid,
    #[arg(long)]
    base_version: u64,
    #[arg(long)]
    feedback: String,
    #[arg(long)]
    operations_json: Option<PathBuf>,
    #[arg(long, env = "FF3D_LLM_BASE_URL")]
    llm_base_url: Option<String>,
    #[arg(long, env = "FF3D_LLM_MODEL")]
    llm_model: Option<String>,
    #[arg(long, default_value = "modatrix-agent")]
    requested_by: String,
    #[arg(long)]
    idempotency_key: Option<String>,
}

#[derive(Args)]
struct ApproveArgs {
    #[command(flatten)]
    api: CommonApiArgs,
    #[arg(long, env = "FF3D_REVIEWER_TOKEN")]
    reviewer_token: String,
    #[arg(long)]
    asset_id: Uuid,
    #[arg(long)]
    changeset_id: Uuid,
    #[arg(long)]
    approved_by: String,
    #[arg(long)]
    note: String,
}

#[derive(Args)]
struct CommitArgs {
    #[command(flatten)]
    api: CommonApiArgs,
    #[arg(long)]
    asset_id: Uuid,
    #[arg(long)]
    changeset_id: Uuid,
    #[arg(long)]
    approval_id: Uuid,
    #[arg(long)]
    approved_by: String,
    #[arg(long)]
    idempotency_key: String,
}

#[derive(Clone)]
struct ApiClient {
    base_url: String,
    token: String,
    client: Client,
}

impl ApiClient {
    fn new(base_url: String, token: String) -> Result<Self> {
        if token.len() < 32 {
            bail!("FF3D_API_TOKEN must contain at least 32 characters");
        }
        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            token,
            client: Client::builder().build()?,
        })
    }

    fn authenticated(&self, request: RequestBuilder) -> RequestBuilder {
        request.bearer_auth(&self.token)
    }

    async fn get_asset(&self, asset_id: Uuid) -> Result<AssetDocument> {
        let response = self.authenticated(
            self.client.get(format!("{}/api/v1/assets/{asset_id}", self.base_url))
        ).send().await?.error_for_status()?;
        Ok(response.json().await?)
    }

    async fn preview(&self, asset_id: Uuid, request: &PreviewRequest) -> Result<PreviewResponse> {
        let response = self.authenticated(
            self.client.post(format!("{}/api/v1/assets/{asset_id}/changesets/preview", self.base_url))
        ).json(request).send().await?.error_for_status()?;
        Ok(response.json().await?)
    }

    async fn approve(
        &self,
        asset_id: Uuid,
        changeset_id: Uuid,
        reviewer_token: &str,
        request: &ApprovalRequest,
    ) -> Result<ApprovalReceipt> {
        if reviewer_token.len() < 32 {
            bail!("FF3D_REVIEWER_TOKEN must contain at least 32 characters");
        }
        let mut headers = HeaderMap::new();
        headers.insert("x-reviewer-token", reviewer_token.parse()?);
        let response = self.authenticated(
            self.client.post(format!(
                "{}/api/v1/assets/{asset_id}/changesets/{changeset_id}/approve",
                self.base_url
            ))
        ).headers(headers).json(request).send().await?.error_for_status()?;
        Ok(response.json().await?)
    }

    async fn commit(
        &self,
        asset_id: Uuid,
        changeset_id: Uuid,
        request: &CommitRequest,
    ) -> Result<CommitReceipt> {
        let response = self.authenticated(
            self.client.post(format!(
                "{}/api/v1/assets/{asset_id}/changesets/{changeset_id}/commit",
                self.base_url
            ))
        ).json(request).send().await?.error_for_status()?;
        Ok(response.json().await?)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PlanResponse {
    operations: Vec<EditOperation>,
}

#[derive(Debug, Serialize)]
struct PreviewRequest {
    base_version: u64,
    requested_by: String,
    idempotency_key: String,
    operations: Vec<EditOperation>,
}

#[derive(Debug, Serialize, Deserialize)]
struct PreviewResponse {
    changeset_id: Uuid,
    asset_id: Uuid,
    base_version: u64,
    operation_count: usize,
    idempotency_key: String,
    candidate_sha256: String,
    candidate: AssetDocument,
    status: String,
}

#[derive(Debug, Serialize)]
struct ApprovalRequest {
    approved_by: String,
    note: String,
}

#[derive(Debug, Serialize, Deserialize)]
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

#[derive(Debug, Serialize)]
struct CommitRequest {
    approval_id: Uuid,
    approved_by: String,
    idempotency_key: String,
}

#[derive(Debug, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Stage {
    LoadAsset,
    Plan,
    Preview,
}

#[derive(Debug)]
struct WorkflowGraph {
    nodes: Vec<Stage>,
    edges: Vec<(Stage, Stage)>,
}

impl WorkflowGraph {
    fn review_to_preview() -> Self {
        Self {
            nodes: vec![Stage::LoadAsset, Stage::Plan, Stage::Preview],
            edges: vec![
                (Stage::LoadAsset, Stage::Plan),
                (Stage::Plan, Stage::Preview),
            ],
        }
    }

    fn topological_order(&self) -> Result<Vec<Stage>> {
        let mut indegree: HashMap<Stage, usize> =
            self.nodes.iter().copied().map(|node| (node, 0)).collect();
        for (from, to) in &self.edges {
            if !indegree.contains_key(from) || !indegree.contains_key(to) {
                bail!("workflow edge references an unknown node");
            }
            *indegree.get_mut(to).expect("validated node") += 1;
        }
        let mut ready: VecDeque<Stage> = self.nodes.iter().copied()
            .filter(|node| indegree[node] == 0).collect();
        let mut order = Vec::with_capacity(self.nodes.len());
        while let Some(node) = ready.pop_front() {
            order.push(node);
            for (from, to) in &self.edges {
                if *from == node {
                    let degree = indegree.get_mut(to).expect("validated node");
                    *degree -= 1;
                    if *degree == 0 { ready.push_back(*to); }
                }
            }
        }
        if order.len() != self.nodes.len() {
            bail!("workflow graph contains a cycle");
        }
        Ok(order)
    }
}

async fn plan_with_model(
    client: &Client,
    base_url: &str,
    model: &str,
    asset: &AssetDocument,
    feedback: &str,
) -> Result<Vec<EditOperation>> {
    let system = "You are a constrained 3D editing planner. Return JSON only in the form {\"operations\":[...]}. Use only the exact mesh, vertex, joint, clip and animation identifiers in the supplied asset. Never invent identifiers. Allowed operation kinds are set_vertex_position, set_skin_weights, upsert_keyframe and shift_keyframes. If the feedback cannot be grounded in the asset data, return an empty operations array.";
    let user = format!(
        "ASSET JSON:\n{}\n\nUSER FEEDBACK:\n{}",
        serde_json::to_string(asset)?,
        feedback
    );
    let response = client.post(format!("{}/chat/completions", base_url.trim_end_matches('/')))
        .json(&serde_json::json!({
            "model": model,
            "temperature": 0,
            "response_format": {"type":"json_object"},
            "messages": [
                {"role":"system","content":system},
                {"role":"user","content":user}
            ]
        }))
        .send().await?.error_for_status()?;
    let body: serde_json::Value = response.json().await?;
    let content = body["choices"][0]["message"]["content"]
        .as_str().context("LLM response has no message content")?;
    let plan: PlanResponse = serde_json::from_str(content)
        .context("LLM response is not a valid PlanResponse")?;
    Ok(plan.operations)
}

async fn run_workflow(args: RunArgs) -> Result<()> {
    let api = ApiClient::new(args.api.api_url, args.api.api_token)?;
    let llm_client = Client::builder().build()?;
    let mut asset: Option<AssetDocument> = None;
    let mut operations: Option<Vec<EditOperation>> = None;
    let mut preview: Option<PreviewResponse> = None;
    let graph = WorkflowGraph::review_to_preview();

    for stage in graph.topological_order()? {
        match stage {
            Stage::LoadAsset => {
                let loaded = api.get_asset(args.asset_id).await?;
                if loaded.version != args.base_version {
                    bail!(
                        "stale base version: requested {}, API reports {}",
                        args.base_version,
                        loaded.version
                    );
                }
                asset = Some(loaded);
            }
            Stage::Plan => {
                let source = asset.as_ref().context("asset load stage did not produce an asset")?;
                let planned = if let Some(path) = args.operations_json.as_ref() {
                    let raw = fs::read(path).with_context(|| format!("read operations file {}", path.display()))?;
                    let plan: PlanResponse = serde_json::from_slice(&raw)?;
                    plan.operations
                } else {
                    let base_url = args.llm_base_url.as_deref().context(
                        "set --operations-json or FF3D_LLM_BASE_URL to enable the planner"
                    )?;
                    let model = args.llm_model.as_deref().context(
                        "FF3D_LLM_MODEL is required when using an LLM planner"
                    )?;
                    plan_with_model(&llm_client, base_url, model, source, &args.feedback).await?
                };
                if planned.is_empty() {
                    bail!("planner returned no operations; no preview was created");
                }
                // Validate the complete proposal before sending it to the authoritative API.
                source.apply_operations(&planned).context("proposal failed domain validation")?;
                operations = Some(planned);
            }
            Stage::Preview => {
                let request = PreviewRequest {
                    base_version: args.base_version,
                    requested_by: args.requested_by.clone(),
                    idempotency_key: args.idempotency_key.clone().unwrap_or_else(|| Uuid::new_v4().to_string()),
                    operations: operations.take().context("planner did not produce operations")?,
                };
                preview = Some(api.preview(args.asset_id, &request).await?);
                println!("{}", serde_json::to_string_pretty(preview.as_ref().unwrap())?);
                println!("Approval is a separate human action. No asset was committed.");
            }
        }
    }
    Ok(())
}

async fn approve(args: ApproveArgs) -> Result<()> {
    let api = ApiClient::new(args.api.api_url, args.api.api_token)?;
    let receipt = api.approve(
        args.asset_id,
        args.changeset_id,
        &args.reviewer_token,
        &ApprovalRequest { approved_by: args.approved_by, note: args.note },
    ).await?;
    println!("{}", serde_json::to_string_pretty(&receipt)?);
    Ok(())
}

async fn commit(args: CommitArgs) -> Result<()> {
    let api = ApiClient::new(args.api.api_url, args.api.api_token)?;
    let receipt = api.commit(
        args.asset_id,
        args.changeset_id,
        &CommitRequest {
            approval_id: args.approval_id,
            approved_by: args.approved_by,
            idempotency_key: args.idempotency_key,
        },
    ).await?;
    println!("{}", serde_json::to_string_pretty(&receipt)?);
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Run(args) => run_workflow(args).await,
        Command::Approve(args) => approve(args).await,
        Command::Commit(args) => commit(args).await,
    }
}

#[cfg(test)]
mod tests {
    use super::{Stage, WorkflowGraph};

    #[test]
    fn workflow_is_topologically_ordered() {
        assert_eq!(
            WorkflowGraph::review_to_preview().topological_order().unwrap(),
            vec![Stage::LoadAsset, Stage::Plan, Stage::Preview]
        );
    }

    #[test]
    fn workflow_cycles_are_rejected() {
        let graph = WorkflowGraph {
            nodes: vec![Stage::LoadAsset, Stage::Plan],
            edges: vec![(Stage::LoadAsset, Stage::Plan), (Stage::Plan, Stage::LoadAsset)],
        };
        assert!(graph.topological_order().is_err());
    }
}
