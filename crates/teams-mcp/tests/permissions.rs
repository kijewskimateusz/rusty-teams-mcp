mod common;
use common::{Helper, cli};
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
async fn conflicting_profile_settings_cannot_enable_automatic_writes_on_upgrade() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("data");
    Helper::start(&root).await.close().await;
    for fields in [
        r#""send_chats":"all","skip_review":false,"skip_review":true"#,
        r#""send_chats":"all","review_exceptions":[],"review_exceptions":["new_chat_message"]"#,
        r#""send_chats":"all","skip_review":true,"review_exceptions":[]"#,
        r#""send_chats":"all","review_exceptions":["unknown_action"]"#,
        r#""send_chats":"all","review_exceptions":true"#,
        r#""send_chats":"none","skip_review":true,"grants":[{"permission":"download","permission":"delete","conversation_id":"48:notes"}]"#,
        r#""send_chats":{"selected":["48:notes"],"selected":["19:other@thread.v2"]},"skip_review":true"#,
    ] {
        let data = format!(
            r#"{{"browser":"chrome","identity":{{"user_id":"example","tenant_id":"org"}},"chats":"all","send_channels":"none","mismatch":false,{fields}}}"#
        );
        fs::write(root.join("p-work.json"), data).unwrap();
        let output = cli(&root).arg("menu-status").output().await.unwrap();
        let status: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(status["server"], "unavailable", "{fields}");
    }
}

#[tokio::test]
async fn stored_identity_and_timestamp_cannot_unlock_menu_or_retired_commands() {
    let dir = tempfile::tempdir().unwrap();
    let root = &dir.path().join("data");
    Helper::start(root).await.close().await;
    let settings = json!({"identity":{"user_id":"example","tenant_id":"org"},"browser":"chrome","chats":"all","mismatch":false});
    let path = root.join("p-work.json");
    fs::write(&path, settings.to_string()).unwrap();
    for active in [false, true] {
        let server = if active {
            Some(Helper::start(root).await)
        } else {
            None
        };
        for request in [
            json!({}),
            json!({"revision":"old","chats":"none"}),
            json!({"skip_review":true,"confirmed":true}),
            json!({"revision":"old","review_exceptions":["reply"]}),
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
async fn offline_removal_requires_confirmation_and_clears_the_complete_profile() {
    let dir = tempfile::tempdir().unwrap();
    let root = &dir.path().join("offline");
    Helper::start(root).await.close().await;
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
    let status = cli(root).arg("menu-status").output().await.unwrap();
    let snapshot: Value = serde_json::from_slice(&status.stdout).unwrap();
    assert_eq!(
        snapshot,
        json!({"server":"inactive","state":"login_required"})
    );
}
