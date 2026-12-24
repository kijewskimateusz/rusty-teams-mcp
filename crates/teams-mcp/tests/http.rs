//! Exercise the real transport in an empty, isolated profile. No Teams login.
#[allow(dead_code)]
mod common;

use std::net::TcpListener;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use common::cli;
use reqwest::{Client, StatusCode};
use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, ClientConfig};
use rmcp::transport::StreamableHttpClientTransport;
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;
use tokio::process::Child;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(10);

fn client() -> Client {
    Client::builder()
        .no_proxy()
        .connect_timeout(LIMIT)
        .build()
        .unwrap()
}

async fn owner(root: &Path, args: &[&str]) -> String {
    let output = timeout(LIMIT, cli(root).args(args).output())
        .await
        .unwrap()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty() || output.stderr == b"Local session removed.\n");
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

async fn start(root: &Path, port: Option<u16>) -> Child {
    let mut command = cli(root);
    command.args(["http", "--menu"]);
    if let Some(port) = port {
        command.arg("--port").arg(port.to_string());
    }
    let mut server = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut ready = [0; 6];
    timeout(
        LIMIT,
        server.stderr.as_mut().unwrap().read_exact(&mut ready),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(&ready, b"ready\n");
    server
}

async fn stopped(server: Child) {
    let output = timeout(LIMIT, server.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty() && output.stdout.is_empty());
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

#[tokio::test]
async fn authenticated_client_uses_the_same_tools_and_grants() {
    let home = tempfile::tempdir().unwrap();
    let root = &home.path().join("profile");
    let port = free_port();
    let server = start(root, Some(port)).await;
    let token = owner(root, &["http-token"]).await;
    let status: Value = serde_json::from_str(&owner(root, &["status"]).await).unwrap();
    assert_eq!(
        status,
        json!({"server":"active","http_port":port,"state":"login_required","last_verified_at":null})
    );
    let url = format!("http://127.0.0.1:{port}/mcp");
    let transport = StreamableHttpClientTransport::with_client(
        client(),
        StreamableHttpClientTransportConfig::with_uri(url).auth_header(token.clone()),
    );
    let mut mcp = timeout(LIMIT, ClientConfig::default().serve(transport))
        .await
        .unwrap()
        .unwrap();
    let tools = timeout(LIMIT, mcp.list_all_tools()).await.unwrap().unwrap();
    assert!(tools.iter().any(|tool| tool.name == "session_status"));
    assert!(!tools.iter().any(|tool| matches!(
        tool.name.as_ref(),
        "send_message" | "http_token" | "login" | "review"
    )));
    let reply = timeout(
        LIMIT,
        mcp.call_tool(CallToolRequestParams::new("session_status")),
    )
    .await
    .unwrap()
    .unwrap();
    let data = reply.structured_content.unwrap();
    assert_eq!(data["state"], "login_required");
    assert_eq!(data["chat_access"], "none");
    assert_eq!(data["write"], false);
    assert!(!data.to_string().contains(&token));
    mcp.close().await.unwrap();
    let conflict = cli(root).arg("stdio").output().await.unwrap();
    assert!(!conflict.status.success() && conflict.stdout.is_empty());
    owner(root, &["stop"]).await;
    stopped(server).await;
    assert!(root.join("p-work.http.json").exists());
    let server = start(root, None).await;
    assert!(owner(root, &["http-token"]).await == token);
    assert!(
        owner(root, &["status"])
            .await
            .contains(&format!("\"http_port\":{port}"))
    );
    owner(root, &["logout", "--confirm"]).await;
    stopped(server).await;
    assert!(!root.join("p-work.http.json").exists());
    assert!(owner(root, &["http-token"]).await != token);
}

#[tokio::test]
async fn authenticate_every_method_and_invalidate_open_sessions_on_rotation() {
    let home = tempfile::tempdir().unwrap();
    let root = &home.path().join("profile");
    let port = free_port();
    let server = start(root, Some(port)).await;
    let url = format!("http://127.0.0.1:{port}/mcp");
    let http = client();
    let token = owner(root, &["http-token"]).await;
    for req in [
        http.get(&url),
        http.post(&url),
        http.delete(&url),
        http.post(&url).bearer_auth("wrong"),
        http.get(&url).bearer_auth(&token).bearer_auth(&token),
    ] {
        let response = req.send().await.unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(response.headers()["www-authenticate"], "Bearer");
    }
    for req in [
        http.post(&url).header("host", "evil.example"),
        http.post(&url).header("origin", "null"),
        http.post(&url).header("origin", "http://localhost:1"),
        http.post(&url)
            .header("origin", format!("http://localhost:{port}"))
            .header("origin", "http://evil.example"),
    ] {
        assert_eq!(
            req.bearer_auth(&token).send().await.unwrap().status(),
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(
        http.get(format!("{url}?token=wrong"))
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        http.get(format!("http://127.0.0.1:{port}/healthz"))
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap(),
        "ok"
    );
    let initialize = |secret: &str| {
        http.post(&url)
        .header("origin", format!("http://127.0.0.1:{port}"))
        .header("content-type","application/json")
        .header("accept","application/json, text/event-stream")
        .bearer_auth(secret)
        .body(json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}
        }}).to_string())
    };
    let init = initialize(&token).send().await.unwrap();
    assert_eq!(init.status(), StatusCode::OK);
    let id = init.headers()["mcp-session-id"].clone();
    assert!(init.text().await.unwrap().contains("serverInfo"));
    let events = |secret: &str| {
        http.get(&url)
            .header("accept", "text/event-stream")
            .header("mcp-session-id", id.clone())
            .bearer_auth(secret)
    };
    let mut stream = events(&token).send().await.unwrap();
    assert_eq!(stream.status(), StatusCode::OK);
    let replacement = owner(root, &["http-token", "--regenerate"]).await;
    assert!(token != replacement && replacement.len() == 64);
    timeout(LIMIT, async {
        while let Ok(Some(_)) = stream.chunk().await {}
    })
    .await
    .unwrap();
    assert_eq!(
        initialize(&token).send().await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        events(&replacement).send().await.unwrap().status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        initialize(&replacement).send().await.unwrap().status(),
        StatusCode::OK
    );
    stopped(server).await; // Closing the menu pipe releases the port.
    assert!(owner(root, &["http-token"]).await == replacement);
}

#[tokio::test]
async fn private_settings_validate_ports_and_preserve_the_last_working_configuration() {
    let home = tempfile::tempdir().unwrap();
    let root = &home.path().join("profile");
    let path = root.join("p-work.http.json");
    owner(root, &["status"]).await;
    for invalid in ["0", "65536", "-1", "localhost"] {
        assert!(
            !cli(root)
                .args(["http", "--port", invalid])
                .output()
                .await
                .unwrap()
                .status
                .success()
        );
    }
    assert!(!path.exists());
    let token = owner(root, &["http-token"]).await;
    assert!(token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = occupied.local_addr().unwrap().port().to_string();
    let failure = cli(root)
        .args(["http", "--port", &port])
        .output()
        .await
        .unwrap();
    assert!(!failure.status.success() && failure.stdout.is_empty());
    assert_eq!(failure.stderr, b"teams-mcp: http_port_in_use\n");
    let status: Value = serde_json::from_str(&owner(root, &["status"]).await).unwrap();
    assert_eq!(
        status["http_port"],
        if cfg!(feature = "nightly") {
            40616
        } else {
            40615
        }
    );
    assert!(owner(root, &["http-token"]).await == token);
    assert!(owner(root, &["http-token", "--regenerate"]).await != token);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(
        !cli(root)
            .arg("http-token")
            .output()
            .await
            .unwrap()
            .status
            .success()
    );
    std::fs::write(&path, b"{}").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert!(
        !cli(root)
            .arg("http-token")
            .output()
            .await
            .unwrap()
            .status
            .success()
    );
    std::fs::remove_file(&path).unwrap();
    symlink(root.join("p-work.lock"), &path).unwrap();
    assert!(
        !cli(root)
            .arg("http-token")
            .output()
            .await
            .unwrap()
            .status
            .success()
    );
    assert!(owner(root, &["status"]).await.contains("inactive"));
}

#[tokio::test]
async fn default_installation_never_uses_the_other_channels_profile_or_server() {
    let home = tempfile::tempdir().unwrap();
    let data = home.path().join("Library/Application Support");
    std::fs::create_dir_all(&data).unwrap();
    let (own, other, port) = if cfg!(feature = "nightly") {
        ("RustyTeamsMcpNightly", "RustyTeamsMcp", 40616)
    } else {
        ("RustyTeamsMcp", "RustyTeamsMcpNightly", 40615)
    };
    let other = data.join(other);
    let original = owner(&other, &["http-token"]).await;
    let server = common::Server::start(&other).await;
    let installed = |args: &[&str]| {
        let mut command = cli(home.path());
        command
            .env_remove("TEAMS_MCP_HOME")
            .env("HOME", home.path())
            .env("XDG_DATA_HOME", &data)
            .args(args);
        command
    };
    let fresh = installed(&["status"]).output().await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&fresh.stdout).unwrap(),
        json!({"state": "login_required", "server":"inactive"})
    );
    let created = installed(&["http-token"]).output().await.unwrap();
    assert!(created.status.success());
    assert!(String::from_utf8(created.stdout).unwrap().trim() != original);
    let status: Value = serde_json::from_str(&owner(&data.join(own), &["status"]).await).unwrap();
    assert_eq!(status["http_port"], port);
    for args in [&["http-token", "--regenerate"], &["logout", "--confirm"]] {
        assert!(installed(args).output().await.unwrap().status.success());
    }
    assert!(owner(&other, &["http-token"]).await == original);
    assert_eq!(
        server.call("session_status", json!({}), false).await["state"],
        "login_required"
    );
    server.close().await;
}
