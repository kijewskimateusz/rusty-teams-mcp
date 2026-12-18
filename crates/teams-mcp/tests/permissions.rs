//! Exercise the menu's private helper with synthetic accounts, idle and live.
mod common;

use std::fs;
use std::path::Path;
use std::process::Output;

use common::{Server, cli};
use serde_json::{Value, json};

async fn request(root: &Path, args: &[&str]) -> Output {
    cli(root)
        .arg("permissions")
        .args(args)
        .output()
        .await
        .unwrap()
}

async fn permissions(root: &Path, args: &[&str]) -> Value {
    let output = request(root, args).await;
    assert!(
        output.status.success() && output.stderr.is_empty(),
        "{output:?}"
    );
    let result: Value = serde_json::from_slice(&output.stdout).unwrap();
    let text = result.to_string();
    for secret in [
        "user-example",
        "tenant-example",
        "@thread",
        "48:notes",
        "conversation_id",
    ] {
        assert!(!text.contains(secret));
    }
    result
}

async fn fixture(root: &Path) {
    // Let the binary create the private data directory and lock.
    Server::start(root).await.close().await;
    let settings = json!({
        "identity":{"user_id":"user-example","tenant_id":"tenant-example"},
        "browser":"chrome","chats":"none","mismatch":false
    });
    fs::write(root.join("p-work.json"), settings.to_string()).unwrap();
}

fn revision(snapshot: &Value) -> &str {
    snapshot["revision"].as_str().unwrap()
}

#[tokio::test]
async fn menu_permissions_are_local_persistent_and_reject_stale_or_invalid_edits() {
    let dir = tempfile::tempdir().unwrap();
    let root = &dir.path().join("data");
    assert!(!request(root, &[]).await.status.success());
    assert!(!root.exists());
    fixture(root).await;
    let path = root.join("p-work.json");
    let pristine = fs::read(&path).unwrap();
    let initial = permissions(root, &[]).await;
    assert_eq!(initial["chats"], "none");
    assert_eq!(initial["channels"], "none");
    assert_eq!(initial["activity"], "none");
    assert_eq!(initial["saved"], false);
    assert_eq!(initial["send"], "off");
    assert!(!request(root, &["--chats", "true"]).await.status.success());
    assert!(
        !request(root, &["--send", "true", "--revision", revision(&initial)])
            .await
            .status
            .success()
    );
    assert_eq!(fs::read(&path).unwrap(), pristine);

    let updated = permissions(
        root,
        &[
            "--revision",
            revision(&initial),
            "--chats",
            "true",
            "--activity",
            "true",
            "--saved",
            "true",
            "--send",
            "true",
        ],
    )
    .await;
    assert_eq!(updated["send"], "direct");
    assert_eq!(updated["activity"], "scoped");
    assert_eq!(updated["saved"], true);
    assert_eq!(updated["chats"], "all");
    assert_eq!(permissions(root, &[]).await, updated);
    let stale = request(
        root,
        &["--revision", revision(&initial), "--channels", "true"],
    )
    .await;
    assert!(!stale.status.success());
    assert_eq!(stale.stderr, b"teams-mcp: version_conflict\n");
    assert_eq!(permissions(root, &[]).await, updated);
    // Expanding reads alone cannot extend automatic sends.
    let expanded = permissions(
        root,
        &["--revision", revision(&updated), "--channels", "true"],
    )
    .await;
    assert_eq!(expanded["send"], "off");
    let mut switched: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    switched["identity"]["tenant_id"] = json!("different-org");
    fs::write(&path, switched.to_string()).unwrap();
    assert!(
        !request(root, &["--revision", revision(&expanded), "--send", "true"])
            .await
            .status
            .success()
    );
    switched["mismatch"] = json!(true);
    fs::write(&path, switched.to_string()).unwrap();
    assert!(!request(root, &[]).await.status.success());
    assert!(!root.join("p-work.browser").exists());
}

#[tokio::test]
async fn live_menu_preserves_cli_selections_and_updates_tools_without_reconnecting() {
    let dir = tempfile::tempdir().unwrap();
    let root = &dir.path().join("data");
    fixture(root).await;
    let server = Server::start(root).await;
    let channel = "19:private@thread.tacv2";
    let access = cli(root)
        .args([
            "access",
            "--allow-chat",
            "48:notes",
            "--allow-channel",
            channel,
            "--allow-general-activity",
        ])
        .output()
        .await
        .unwrap();
    assert!(access.status.success());
    assert!(
        cli(root)
            .args([
                "policy",
                "--conversation",
                "48:notes",
                "--allow",
                "send,react"
            ])
            .output()
            .await
            .unwrap()
            .status
            .success()
    );
    let initial = permissions(root, &[]).await;
    assert_eq!(initial["send"], "custom");
    assert_eq!(initial["chats"], "selected");
    assert_eq!(initial["channels"], "selected");
    let saved = permissions(root, &["--revision", revision(&initial), "--saved", "true"]).await;
    assert_eq!(saved["send"], "custom");
    assert_eq!(saved["activity"], "including_general");
    let settings: Value =
        serde_json::from_slice(&fs::read(root.join("p-work.json")).unwrap()).unwrap();
    assert_eq!(settings["channels"]["selected"], json!([channel]));
    assert_eq!(settings["chats"]["selected"], json!(["48:notes"]));
    assert_eq!(settings["grants"].as_array().unwrap().len(), 2);
    let direct = permissions(root, &["--revision", revision(&saved), "--send", "true"]).await;
    assert_eq!(direct["send"], "direct");
    assert_eq!(
        server.call("session_status", json!({}), false).await["direct_send"],
        true
    );
    let names = || async {
        server
            .client
            .list_all_tools()
            .await
            .unwrap()
            .into_iter()
            .map(|t| t.name.to_string())
            .collect::<Vec<_>>()
    };
    let tools = names().await;
    for name in [
        "post_to_channel",
        "list_saved",
        "add_reaction",
        "write_message",
    ] {
        assert!(tools.iter().any(|t| t == name));
    }
    assert!(
        !tools
            .iter()
            .any(|t| t == "permissions" || t == "delete_message")
    );
    let denied = server.call("write_message",json!({"conversation_id":"19:other@thread.v2","text":"blocked","idempotency_key":"outside"}),true).await;
    assert_eq!(denied["code"], "access_denied");
    let off = permissions(
        root,
        &[
            "--revision",
            revision(&direct),
            "--channels",
            "false",
            "--send",
            "false",
        ],
    )
    .await;
    let tools = names().await;
    assert!(tools.iter().any(|t| t == "add_reaction"));
    assert!(
        !tools
            .iter()
            .any(|t| t == "list_channels" || t == "write_message")
    );
    assert_eq!(off["send"], "off");
    let denied = server
        .call(
            "write_message",
            json!({"conversation_id":"48:notes","text":"blocked","idempotency_key":"blocked"}),
            true,
        )
        .await;
    assert_eq!(denied["code"], "access_denied");
    let direct = permissions(root, &["--revision", revision(&off), "--send", "true"]).await;
    assert!(!names().await.iter().any(|t| t == "post_to_channel"));
    assert!(
        cli(root)
            .args(["policy", "--deny-all"])
            .output()
            .await
            .unwrap()
            .status
            .success()
    );
    assert!(
        !request(root, &["--revision", revision(&direct), "--send", "true"])
            .await
            .status
            .success()
    );
    let status = server.call("session_status", json!({}), false).await;
    assert_eq!(status["direct_send"], false);
    assert_eq!(status["write"], false);
    assert!(!root.join("p-work.browser").exists());
    server.close().await;
}

#[tokio::test]
async fn review_mode_survives_restart_and_supersedes_legacy_direct_sending() {
    let dir = tempfile::tempdir().unwrap();
    let root = &dir.path().join("data");
    fixture(root).await;
    let file = root.join("p-work.json");
    let mut legacy: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    legacy["chats"] = json!("all");
    legacy["direct_send"] = json!(true);
    fs::write(&file, legacy.to_string()).unwrap();
    let initial = permissions(root, &[]).await;
    assert_eq!(initial["send"], "direct");
    let reviewed = permissions(
        root,
        &["--revision", revision(&initial), "--send", "review"],
    )
    .await;
    assert_eq!(reviewed["send"], "review");
    let server = Server::start(root).await;
    assert_eq!(permissions(root, &[]).await, reviewed);
    let status = server.call("session_status", json!({}), false).await;
    assert_eq!(status["send_mode"], "review");
    assert_eq!(status["direct_send"], false);
    assert_eq!(status["write"], true);
    let tools = server.client.list_all_tools().await.unwrap();
    assert!(tools.iter().any(|t| t.name == "write_message"));
    assert!(tools.iter().any(|t| t.name == "reply_to_message"));
    assert!(tools.iter().any(|t| t.name == "get_operation"));
    assert!(!tools.iter().any(|t| t.name.contains("review")
        || t.name.contains("decision")
        || t.name == "post_to_channel"));
    let preview = cli(root).arg("menu-review").output().await.unwrap();
    assert!(preview.status.success());
    assert_eq!(preview.stdout, b"null\n");
    let off = permissions(
        root,
        &["--revision", revision(&reviewed), "--channels", "true"],
    )
    .await;
    assert_eq!(off["send"], "off");
    let direct = permissions(root, &["--revision", revision(&off), "--send", "direct"]).await;
    assert_eq!(direct["send"], "direct");
    let disabled = permissions(root, &["--revision", revision(&direct), "--send", "off"]).await;
    assert_eq!(disabled["send"], "off");
    server.close().await;
    assert_eq!(permissions(root, &[]).await, disabled);
}

async fn picker(root: &Path, edits: Value) -> Output {
    use std::process::Stdio;
    use tokio::io::AsyncWriteExt;
    let mut child = cli(root)
        .arg("menu-permissions")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(edits.to_string().as_bytes())
        .await
        .unwrap();
    child.wait_with_output().await.unwrap()
}

#[tokio::test]
async fn picker_edits_are_atomic_revision_bound_and_private() {
    let dir = tempfile::tempdir().unwrap();
    let root = &dir.path().join("data");
    fixture(root).await;
    let initial = permissions(root, &[]).await;
    let first = picker(
        root,
        json!({
            "revision":revision(&initial), "selected_chats":["48:notes"],
            "selected_channels":["19:private@thread.tacv2"], "send":"direct"
        }),
    )
    .await;
    assert!(first.status.success());
    let saved: Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(saved["selected_chats"], json!(["48:notes"]));
    assert_eq!(
        saved["selected_channels"],
        json!(["19:private@thread.tacv2"])
    );
    assert_eq!(saved["send"], "direct");
    let server = Server::start(root).await;
    let too_many: Vec<_> = (0..101).map(|i| format!("19:{i}@thread.v2")).collect();
    for invalid in [
        json!({"revision":revision(&initial),"chats":true}),
        json!({"selected_chats":["48:notes"]}),
        json!({"revision":revision(&saved),"selected_chats":[]}),
        json!({"revision":revision(&saved),"selected_channels":["48:notes"]}),
        json!({"revision":revision(&saved),"selected_chats":["19:test@thread.tacv2"]}),
        json!({"revision":revision(&saved),"selected_chats":too_many}),
        json!({"revision":revision(&saved),"selected_chats":["48:notes"],"chats":true}),
    ] {
        let result = picker(root, invalid).await;
        assert!(!result.status.success() && result.stdout.is_empty());
        assert_eq!(permissions(root, &[]).await["revision"], saved["revision"]);
    }
    let next = picker(
        root,
        json!({
            "revision":revision(&saved),"selected_chats":["19:new@thread.v2"]
        }),
    )
    .await;
    let next: Value = serde_json::from_slice(&next.stdout).unwrap();
    assert_eq!(next["selected_chats"], json!(["19:new@thread.v2"]));
    assert_eq!(next["selected_channels"], saved["selected_channels"]);
    assert_eq!(next["send"], "off");
    assert_eq!(permissions(root, &[]).await["revision"], next["revision"]);
    server.close().await;
    assert!(!root.join("p-work.browser").exists());
}
