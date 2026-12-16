mod common;

use std::fs;
use std::time::Duration;

use common::{Server, cli};
use serde_json::json;
use tokio::time::timeout;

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
        assert!(!root.join("p-work.sock").exists() && !root.join("p-work.pipe").exists());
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

#[cfg(unix)]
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

#[cfg(unix)]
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

#[cfg(unix)]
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

#[cfg(unix)]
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
