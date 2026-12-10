use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Command, Stdio},
};
use uuid::Uuid;

fn temp_workspace() -> PathBuf {
    let path = std::env::temp_dir().join(format!("modatrix-mcp-stdio-e2e-{}", Uuid::new_v4()));
    fs::create_dir_all(&path).unwrap();
    path
}

fn read_response(reader: &mut BufReader<std::process::ChildStdout>, expected_id: u64) -> Value {
    loop {
        let mut line = String::new();
        assert!(reader.read_line(&mut line).unwrap() > 0, "MCP server closed stdout before response");
        let value: Value = serde_json::from_str(&line).unwrap();
        if value.get("id").and_then(Value::as_u64) == Some(expected_id) {
            return value;
        }
    }
}

#[test]
fn stdio_mcp_exposes_images_and_persists_chatgpt_feedback() {
    let workspace = temp_workspace();
    let manifest = json!({
        "bundle_id":"stdio-e2e-bundle",
        "reference_file":"latest_reference.png",
        "rendered_file":"latest_rendered.png",
        "overlay_file":"latest_overlay.png",
        "static_only":true
    });
    fs::write(workspace.join("latest.json"), serde_json::to_vec(&manifest).unwrap()).unwrap();
    fs::write(workspace.join("latest_reference.png"), b"reference-png").unwrap();
    fs::write(workspace.join("latest_rendered.png"), b"rendered-png").unwrap();
    fs::write(workspace.join("latest_overlay.png"), b"overlay-png").unwrap();

    let mut child = Command::new(std::env::var("CARGO_BIN_EXE_ff3d-mcp").unwrap())
        .arg("--workspace")
        .arg(&workspace)
        .arg("stdio")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());

    let initialize = json!({
        "jsonrpc":"2.0",
        "id":1,
        "method":"initialize",
        "params":{
            "protocolVersion":"2025-06-18",
            "capabilities":{},
            "clientInfo":{"name":"modatrix-e2e","version":"1.0"}
        }
    });
    writeln!(stdin, "{}", initialize).unwrap();
    stdin.flush().unwrap();
    let initialized = read_response(&mut stdout, 1);
    assert!(initialized["result"]["serverInfo"]["name"].as_str().unwrap_or_default().contains("modatrix")
        || initialized["result"]["serverInfo"]["name"].as_str().unwrap_or_default().contains("MODATRIX"));

    writeln!(stdin, "{}", json!({
        "jsonrpc":"2.0",
        "method":"notifications/initialized"
    })).unwrap();
    stdin.flush().unwrap();

    writeln!(stdin, "{}", json!({
        "jsonrpc":"2.0",
        "id":2,
        "method":"tools/call",
        "params":{"name":"get_latest_review_bundle","arguments":{}}
    })).unwrap();
    stdin.flush().unwrap();
    let bundle = read_response(&mut stdout, 2);
    let content = bundle["result"]["content"].as_array().unwrap();
    assert_eq!(content.len(), 4);
    assert_eq!(content[1]["type"], "image");
    assert_eq!(content[2]["type"], "image");
    assert_eq!(content[3]["type"], "image");

    writeln!(stdin, "{}", json!({
        "jsonrpc":"2.0",
        "id":3,
        "method":"tools/call",
        "params":{
            "name":"submit_feedback",
            "arguments":{
                "project_id":"mcp-e2e",
                "bundle_id":"stdio-e2e-bundle",
                "region":"face.left_eye",
                "severity":"high",
                "comment":"The eyelid contour needs refinement."
            }
        }
    })).unwrap();
    stdin.flush().unwrap();
    let feedback = read_response(&mut stdout, 3);
    assert!(feedback["result"]["content"][0]["text"].as_str().unwrap().contains("face.left_eye"));

    drop(stdin);
    let status = child.wait().unwrap();
    assert!(status.success());
    let feedback_dir = workspace.join("feedback");
    assert_eq!(fs::read_dir(&feedback_dir).unwrap().count(), 1);
    fs::remove_dir_all(workspace).unwrap();
}
