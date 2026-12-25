//! Pre-verification checks at the helper boundary. Verified HTTP and token
//! rotation use the synthetic browser in browser_session::menu.
mod common;

use common::{Helper, cli};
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
    Helper::start(&root).await.close().await;
    let path = root.join("p-work.http.json");
    let stored = seed_credentials(&root, 40615);
    let server = Helper::start(&root).await;
    for args in [
        vec!["menu-token"],
        vec!["menu-token", "--regenerate"],
        vec!["menu-http", "--port", "41234"],
        vec!["menu-http", "--port", "0"],
        vec!["menu-reset-http", "--confirm"],
        vec!["menu-reset-http"],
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
    let mut server = Helper::start(&other).await;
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
    assert!(server.child.try_wait().unwrap().is_none());
    server.close().await;
}

#[tokio::test]
async fn cancel_start_persists_without_sign_in_or_a_running_helper() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("profile");
    Helper::start(&root).await.close().await;
    let path = root.join("p-work.http.json");
    for running in [false, true] {
        let legacy = seed_credentials(&root, 41236);
        let status = cli(&root).arg("menu-status").output().await.unwrap();
        let snapshot: Value = serde_json::from_slice(&status.stdout).unwrap();
        assert_ne!(snapshot["start_on_launch"], true);
        assert_eq!(fs::read_to_string(&path).unwrap(), legacy);
        let mut saved: Value = serde_json::from_str(&legacy).unwrap();
        saved["start_on_launch"] = json!(true);
        fs::write(&path, saved.to_string()).unwrap();
        let helper = if running {
            Some(Helper::start(&root).await)
        } else {
            None
        };
        let result = cli(&root).arg("menu-stop").output().await.unwrap();
        assert!(result.status.success());
        if let Some(helper) = helper {
            helper.close().await;
        }
        saved["start_on_launch"] = json!(false);
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap(),
            saved
        );
        assert!(!root.join("p-work.browser").exists());
    }
}
