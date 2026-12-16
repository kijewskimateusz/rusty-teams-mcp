mod common;

use std::fs;
use std::time::Duration;

use common::{Server, cli};
use serde_json::json;
use tokio::time::timeout;

async fn status(root: &std::path::Path) -> serde_json::Value {
    let output = cli(root).arg("status").output().await.unwrap();
    assert!(output.status.success() && output.stderr.is_empty());
    serde_json::from_slice(&output.stdout).unwrap()
}

#[tokio::test]
async fn menu_status_tracks_stdio_without_opening_a_browser_or_creating_profiles() {
    for folder in ["profiles", &"long-folder".repeat(12)] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join(folder);
        assert_eq!(status(&root).await, json!([]));
        let verify = || {
            let mut command = cli(&root);
            command.args(["verify", "--profile", "work"]);
            command
        };
        assert!(!verify().output().await.unwrap().status.success());
        assert!(!root.exists());

        let server = Server::start(&root).await;
        fs::write(root.join("p-INVALID.lock"), "").unwrap();
        fs::write(root.join("p-other.lock"), "").unwrap();
        fs::write(root.join("p-other.json"), r#"{"browser":"chrome","identity":{"user_id":"private","tenant_id":"private"},"chats":"none","mismatch":false}"#).unwrap();
        let active = status(&root).await;
        assert_eq!(
            active,
            json!([
                {"profile":"other","server":"inactive","state":"unverified"},
                {"profile":"work","server":"active","state":"login_required","last_verified_at":null}
            ])
        );
        let checked = verify().output().await.unwrap();
        assert!(!checked.status.success() && checked.stdout.is_empty());
        assert!(String::from_utf8_lossy(&checked.stderr).contains("login_required"));
        assert!(!root.join("p-work.browser").exists());
        assert_eq!(
            server.call("session_status", json!({}), false).await["state"],
            "login_required"
        );
        server.close().await;
        assert_eq!(
            status(&root).await[1],
            json!({"profile":"work","server":"inactive","state":"login_required"})
        );
    }
}

#[tokio::test]
async fn menu_stop_releases_only_the_selected_profile_and_keeps_sign_in_and_grants() {
    use std::os::unix::fs::DirBuilderExt;
    timeout(Duration::from_secs(20), async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("profiles");
        let stop = || {
            let mut command = cli(&root);
            command.args(["stop", "--profile", "work"]);
            command
        };
        assert!(stop().output().await.unwrap().status.success());
        assert!(!root.exists());
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let settings = json!({
            "identity":{"user_id":"private", "tenant_id":"private"},
            "browser":"chrome","chats":{"selected":["48:notes"]},"mismatch":false
        })
        .to_string();
        fs::write(root.join("p-work.json"), &settings).unwrap();
        fs::create_dir(root.join("p-work.browser")).unwrap();
        let mut work = Server::start(&root).await;
        let other = Server::start_profile(&root, "other").await;
        let output = stop().output().await.unwrap();
        assert!(output.status.success() && output.stdout.is_empty() && output.stderr.is_empty());
        assert_eq!(
            status(&root).await[1],
            json!({"profile":"work","server":"inactive","state":"unverified"})
        );
        let restarted = Server::start(&root).await;
        assert!(work.child.wait().await.unwrap().success());
        assert_eq!(
            restarted.call("session_status", json!({}), false).await["chat_access"],
            "selected"
        );
        assert_eq!(
            fs::read_to_string(root.join("p-work.json")).unwrap(),
            settings
        );
        assert!(root.join("p-work.browser").is_dir());
        assert_eq!(
            other.call("session_status", json!({}), false).await["profile"],
            "other"
        );
        restarted.close().await;
        other.close().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn menu_commands_never_follow_a_redirected_socket_or_report_a_locked_profile_idle() {
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let root = temp.path().join("profiles");
    let other = Server::start_profile(&root, "other").await;
    let other_socket = root.join("p-other.sock");
    let work_socket = root.join("p-work.sock");
    fs::write(root.join("p-work.lock"), "").unwrap();
    std::os::unix::fs::symlink(&other_socket, &work_socket).unwrap();
    for redirected in [false, true] {
        if redirected {
            fs::remove_file(&work_socket).unwrap();
            fs::rename(&other_socket, &work_socket).unwrap();
        }
        let report = status(&root).await;
        assert_eq!(report[1]["server"], "unavailable");
        if redirected {
            assert_eq!(report[0]["server"], "unavailable");
            let missing = cli(&root)
                .args(["stop", "--profile", "other"])
                .output()
                .await
                .unwrap();
            assert!(!missing.status.success());
        }
        let stop = cli(&root)
            .args(["stop", "--profile", "work"])
            .output()
            .await
            .unwrap();
        assert!(!stop.status.success());
        assert_eq!(
            other.call("session_status", json!({}), false).await["profile"],
            "other"
        );
    }
    fs::rename(work_socket, other_socket).unwrap();
    other.close().await;
}

#[tokio::test]
async fn menu_and_server_agree_when_an_alias_crosses_the_unix_socket_path_limit() {
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let padding = 100 - temp.path().join("x/p-work.sock").as_os_str().len();
    let root = temp.path().join("x".repeat(padding + 1));
    let mut server = Server::start(&root).await;
    let resolved = root.canonicalize().unwrap();
    assert!(root.join("p-work.sock").as_os_str().len() <= 103);
    assert!(resolved.join("p-work.sock").as_os_str().len() > 103);
    assert_eq!(status(&resolved).await[0]["server"], "active");
    let stop = cli(&resolved)
        .args(["stop", "--profile", "work"])
        .output()
        .await
        .unwrap();
    assert!(stop.status.success());
    assert!(
        timeout(Duration::from_secs(5), server.child.wait())
            .await
            .unwrap()
            .unwrap()
            .success()
    );
}

#[tokio::test]
async fn menu_probe_rejects_an_unsafe_root_and_never_completes_pending_logout() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("profiles");
    let mut server = Server::start(&root).await;
    server.child.kill().await.unwrap();
    assert_eq!(status(&root).await[0]["server"], "inactive");
    fs::write(root.join("p-work.logout"), "").unwrap();
    fs::create_dir(root.join("p-work.browser")).unwrap();
    assert_eq!(status(&root).await[0]["server"], "unavailable");
    let verify = cli(&root)
        .args(["verify", "--profile", "work"])
        .output()
        .await
        .unwrap();
    assert!(
        !verify.status.success()
            && String::from_utf8_lossy(&verify.stderr).contains("logout_pending")
    );
    assert!(root.join("p-work.logout").exists() && root.join("p-work.browser").exists());
    fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
    let rejected = cli(&root).arg("status").output().await.unwrap();
    assert!(!rejected.status.success() && rejected.stdout.is_empty());
}

#[tokio::test]
async fn only_the_owner_can_remove_a_single_profile_and_reuse_it_after_eof() {
    timeout(Duration::from_secs(25), async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("profiles");
        let server = Server::start(&root).await;
        let busy = cli(&root)
            .args(["stdio", "--profile", "work"])
            .output()
            .await
            .unwrap();
        assert!(!busy.status.success());
        assert!(String::from_utf8_lossy(&busy.stderr).contains("profile_in_use"));
        let selected = root.join("p-work.browser");
        let sibling = root.join("p-other.browser");
        fs::create_dir(&selected).unwrap();
        fs::create_dir(&sibling).unwrap();
        let denied = cli(&root)
            .args(["logout", "--profile", "work"])
            .output()
            .await
            .unwrap();
        assert!(!denied.status.success());
        assert!(selected.exists());
        let logout = cli(&root)
            .args(["logout", "--profile", "work", "--confirm"])
            .output()
            .await
            .unwrap();
        assert!(logout.status.success(), "{logout:?}");
        assert!(!selected.exists() && sibling.exists());
        assert_eq!(
            server.call("session_status", json!({}), false).await["state"],
            "login_required"
        );
        server.close().await;
        assert!(!root.join("p-work.sock").exists());
        Server::start(&root).await.close().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn crash_releases_the_lock_and_recovers_only_a_pending_logout() {
    timeout(Duration::from_secs(20), async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("profiles");
        let mut server = Server::start(&root).await;
        server.child.kill().await.unwrap();
        drop(server);
        let selected = root.join("p-work.browser");
        let sibling = root.join("p-other.browser");
        fs::create_dir(&selected).unwrap();
        fs::create_dir(&sibling).unwrap();
        fs::write(root.join("p-work.logout"), "").unwrap();
        fs::write(root.join("p-work.json"), "partial").unwrap();
        let restarted = Server::start(&root).await;
        assert!(!selected.exists() && sibling.exists());
        assert!(!root.join("p-work.logout").exists());
        assert!(!root.join("p-work.json").exists());
        restarted.close().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn invalid_profiles_and_conflicting_modes_do_not_create_browser_data() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("profiles");
    for args in [
        vec!["status", "--profile", "../work"],
        vec!["verify", "--profile", "../work"],
        vec!["stop", "--profile", "../work"],
        vec!["stop"],
        vec!["login", "--profile", "work", "--browser", "webview2"],
        vec!["stdio", "--profile", "../work"],
        vec!["stdio", "--profile", "Work"],
        vec!["stdio", "--profile", "work", "--demo"],
        vec![
            "login",
            "--profile",
            "work",
            "--allow-chat",
            "48:notifications",
        ],
        vec![
            "login",
            "--profile",
            "work",
            "--allow-all-chats",
            "--deny-chats",
        ],
    ] {
        let output = cli(&root).args(args).output().await.unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
    }
    assert!(!root.exists());
}

#[tokio::test]
async fn long_data_directory_still_supports_owner_commands() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("profiles".repeat(15));
    let server = Server::start(&root).await;
    let logout = cli(&root)
        .args(["logout", "--profile", "work", "--confirm"])
        .output()
        .await
        .unwrap();
    assert!(logout.status.success());
    server.close().await;
}

#[tokio::test]
async fn shutdown_signal_works_while_stdin_is_still_open() {
    timeout(Duration::from_secs(15), async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("profiles");
        let mut server = Server::start(&root).await;
        let pid = server.child.id().unwrap() as libc::pid_t;
        // SAFETY: this test owns the live child whose ID was just obtained.
        assert_eq!(unsafe { libc::kill(pid, libc::SIGTERM) }, 0);
        assert!(server.child.wait().await.unwrap().success());
        assert!(!root.join("p-work.sock").exists());
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn a_logout_marker_cannot_redirect_cleanup_to_another_file() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("profiles");
    Server::start(&root).await.close().await;
    let unrelated = root.join("p-other.json");
    fs::write(&unrelated, "untouched").unwrap();
    std::os::unix::fs::symlink(&unrelated, root.join("p-work.logout")).unwrap();
    let directory = root.join("p-work.browser");
    fs::create_dir(&directory).unwrap();
    for args in [
        &["logout", "--profile", "work", "--confirm"][..],
        &["stdio", "--profile", "work"],
    ] {
        let output = cli(&root).args(args).output().await.unwrap();
        assert!(!output.status.success());
        assert!(directory.exists());
        assert_eq!(fs::read_to_string(&unrelated).unwrap(), "untouched");
    }
}

#[tokio::test]
async fn logout_refuses_an_unknown_browser_owner_or_a_shared_directory() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("profiles");
    Server::start(&root).await.close().await;
    let directory = root.join("p-work.browser");
    fs::create_dir(&directory).unwrap();
    let lock = directory.join("SingletonLock");
    symlink("unknown-host-40000", &lock).unwrap();
    let logout = cli(&root)
        .args(["logout", "--profile", "work", "--confirm"])
        .output()
        .await
        .unwrap();
    assert!(!logout.status.success());
    assert!(root.join("p-work.logout").exists() && directory.exists());
    fs::remove_file(lock).unwrap();
    let retry = cli(&root)
        .args(["logout", "--profile", "work", "--confirm"])
        .output()
        .await
        .unwrap();
    assert!(retry.status.success() && !directory.exists());
    fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
    let refused = cli(&root)
        .args(["stdio", "--profile", "work"])
        .output()
        .await
        .unwrap();
    assert!(!refused.status.success());
}
