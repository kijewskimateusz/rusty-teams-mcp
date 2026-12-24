mod common;
use common::{Server, cli};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;
use std::process::Output;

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
async fn stored_identity_and_timestamp_cannot_unlock_menu_or_retired_commands() {
    let dir = tempfile::tempdir().unwrap();
    let root = &dir.path().join("data");
    Server::start(root).await.close().await;
    let settings = json!({"identity":{"user_id":"example","tenant_id":"org"},"browser":"chrome","chats":"all","mismatch":false});
    let path = root.join("p-work.json");
    fs::write(&path, settings.to_string()).unwrap();
    for active in [false, true] {
        let server = if active {
            Some(Server::start(root).await)
        } else {
            None
        };
        for request in [
            json!({}),
            json!({"revision":"old","chats":"none"}),
            json!({"skip_review":true,"confirmed":true}),
            json!({"minutes":1}),
        ] {
            let denied = picker(root, request).await;
            assert!(!denied.status.success() && denied.stdout.is_empty());
        }
        for args in [
            vec!["login"],
            vec!["logout", "--confirm"],
            vec!["access", "--deny-chats"],
            vec!["permissions"],
            vec![
                "policy",
                "--allow",
                "send",
                "--without-review",
                "--minutes",
                "15",
            ],
            vec!["review"],
            vec!["verify"],
            vec!["http-token"],
            vec!["http"],
            vec!["menu-token"],
            vec!["menu-http", "--port", "40615"],
        ] {
            let result = cli(root).args(&args).output().await.unwrap();
            assert!(
                !result.status.success() && result.stdout.is_empty(),
                "{args:?}"
            );
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), settings.to_string());
        assert!(!root.join("p-work.browser").exists());
        assert!(!root.join("p-work.http.json").exists());
        if let Some(server) = server {
            server.close().await;
        }
    }
}

#[tokio::test]
async fn migration_preserves_scopes_but_discards_automatic_consent() {
    let dir = tempfile::tempdir().unwrap();
    let root = &dir.path().join("data");
    Server::start(root).await.close().await;
    for (field, mode) in [
        ("send_mode", json!("review")),
        ("send_mode", json!("direct")),
        ("direct_send", json!(true)),
        ("send_mode", json!("off")),
    ] {
        let profile = json!({"identity":{"user_id":"example","tenant_id":"org"},"browser":"chrome","chats":{"selected":["48:notes"]},"channels":"all","mismatch":false, field:mode,
          "grants":[{"permission":"upload","conversation_id":"48:notes","automatic":true}]});
        fs::write(root.join("p-work.json"), profile.to_string()).unwrap();
        let server = Server::start(root).await;
        let status = server.call("session_status", json!({}), false).await;
        assert_eq!(status["skip_review"], false);
        assert_eq!(
            status["send_chats"],
            if mode == "off" { "none" } else { "selected" }
        );
        assert_eq!(
            status["send_channels"],
            if mode == "off" { "none" } else { "all" }
        );
        assert_eq!(status["grants"][0]["permission"], "upload");
        assert!(status["grants"][0].get("automatic").is_none());
        let tools = server.client.list_all_tools().await.unwrap();
        assert_eq!(tools.iter().any(|t| t.name == "upload_file"), mode != "off");
        server.close().await;
    }
}

#[tokio::test]
async fn offline_removal_requires_confirmation_and_clears_the_complete_profile() {
    let dir = tempfile::tempdir().unwrap();
    let root = &dir.path().join("offline");
    Server::start(root).await.close().await;
    let profile = json!({"identity":{"user_id":"example","tenant_id":"org"},"browser":"chrome","chats":"all","channels":"none","send_chats":"all","send_channels":"none","skip_review":true,"mismatch":false});
    let browser = root.join("p-work.browser");
    fs::create_dir(&browser).unwrap();
    fs::write(browser.join("fixture"), "synthetic").unwrap();
    fs::write(root.join("p-work.json"), profile.to_string()).unwrap();
    let db = rusqlite::Connection::open(root.join("p-work.operations.sqlite3")).unwrap();
    db.execute_batch("CREATE TABLE fixture(id INTEGER);")
        .unwrap();
    drop(db);
    for extension in ["verified", "http.json"] {
        fs::write(root.join(format!("p-work.{extension}")), "synthetic").unwrap();
    }
    assert!(
        !cli(root)
            .arg("menu-remove")
            .output()
            .await
            .unwrap()
            .status
            .success()
    );
    assert!(browser.exists() && root.join("p-work.json").exists());
    assert!(
        cli(root)
            .args(["menu-remove", "--confirm"])
            .output()
            .await
            .unwrap()
            .status
            .success()
    );
    assert!(
        fs::read_dir(root)
            .unwrap()
            .all(|file| file.unwrap().file_name() == "p-work.lock")
    );
    let server = Server::start(root).await;
    let status = server.call("session_status", json!({}), false).await;
    assert_eq!(status["state"], "login_required");
    assert_eq!(status["skip_review"], false);
    assert_eq!(status["chat_access"], "none");
    server.close().await;
}
