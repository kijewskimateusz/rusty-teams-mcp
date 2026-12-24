//! Pre-verification checks at the helper boundary. Verified HTTP and token
//! rotation use the synthetic browser in browser_session::menu.
#[allow(dead_code)]
mod common;

use common::{Server, cli};
use serde_json::{Value, json};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

fn seed_credentials(root: &Path, port: u16) -> String {
    let path = root.join("p-work.http.json");
    let stored = json!({"port":port,"token":"a".repeat(64)}).to_string();
    fs::write(&path, &stored).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    stored
}

#[tokio::test]
async fn unverified_profiles_cannot_reveal_or_change_the_http_configuration() {
    let home = tempfile::tempdir().unwrap();
    let root = home.path().join("profile");
    Server::start(&root).await.close().await;
    let path = root.join("p-work.http.json");
    let stored = seed_credentials(&root, 40615);
    let server = Server::start(&root).await;
    for args in [
        vec!["menu-token"],
        vec!["menu-token", "--regenerate"],
        vec!["menu-http", "--port", "41234"],
        vec!["menu-http", "--port", "0"],
        vec!["menu-server"],
    ] {
        let result = cli(&root).args(args).output().await.unwrap();
        assert!(!result.status.success() && result.stdout.is_empty());
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), stored);
    server.close().await;
    assert!(
        !cli(&root)
            .arg("menu-remove")
            .output()
            .await
            .unwrap()
            .status
            .success()
    );
    assert!(path.exists());
    assert!(
        cli(&root)
            .args(["menu-remove", "--confirm"])
            .output()
            .await
            .unwrap()
            .status
            .success()
    );
    assert!(!path.exists());
}

#[tokio::test]
async fn default_installation_never_uses_the_other_channels_profile_or_server() {
    let home = tempfile::tempdir().unwrap();
    let data = home.path().join("Library/Application Support");
    std::fs::create_dir_all(&data).unwrap();
    let (own, other) = if cfg!(feature = "nightly") {
        ("RustyTeamsMcpNightly", "RustyTeamsMcp")
    } else {
        ("RustyTeamsMcp", "RustyTeamsMcpNightly")
    };
    let own = data.join(own);
    let other = data.join(other);
    let server = Server::start(&other).await;
    let original = seed_credentials(&other, 41234);
    let installed = |args: &[&str]| {
        let mut command = cli(home.path());
        command
            .env_remove("TEAMS_MCP_HOME")
            .env("HOME", home.path())
            .env("XDG_DATA_HOME", &data)
            .args(args);
        command
    };
    let fresh = installed(&["menu-status"]).output().await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&fresh.stdout).unwrap(),
        json!({"state": "login_required", "server":"inactive"})
    );
    let created = installed(&["menu-setup"]).output().await.unwrap();
    assert!(created.status.success());
    assert!(own.join("p-work.lock").is_file());
    assert!(!own.join("p-work.http.json").exists());
    seed_credentials(&own, 41235);
    let status = installed(&["menu-status"]).output().await.unwrap();
    assert_eq!(
        serde_json::from_slice::<Value>(&status.stdout).unwrap()["http_port"],
        41235
    );
    let denied = installed(&["menu-token", "--regenerate"])
        .output()
        .await
        .unwrap();
    assert!(!denied.status.success() && denied.stdout.is_empty());
    for args in [&["menu-stop"][..], &["menu-remove", "--confirm"]] {
        assert!(installed(args).output().await.unwrap().status.success());
    }
    assert!(!own.join("p-work.http.json").exists());
    assert_eq!(
        fs::read_to_string(other.join("p-work.http.json")).unwrap(),
        original
    );
    assert_eq!(
        server.call("session_status", json!({}), false).await["state"],
        "login_required"
    );
    server.close().await;
}
