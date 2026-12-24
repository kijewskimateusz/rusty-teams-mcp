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
async fn menu_status_is_one_local_snapshot_without_creating_browser_data() {
    for folder in ["data", &"long-folder".repeat(12)] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join(folder);
        let fresh = json!({"server":"inactive","state":"login_required"});
        assert_eq!(status(&root).await, fresh);
        assert!(
            !cli(&root)
                .arg("verify")
                .output()
                .await
                .unwrap()
                .status
                .success()
        );
        assert!(!root.exists());

        let server = Server::start(&root).await;
        assert_eq!(
            status(&root).await,
            json!({"server":"active","state":"login_required","last_verified_at":null})
        );
        let checked = cli(&root).arg("verify").output().await.unwrap();
        assert!(!checked.status.success() && checked.stdout.is_empty());
        assert!(String::from_utf8_lossy(&checked.stderr).contains("login_required"));
        assert!(!root.join("p-work.browser").exists());
        let local = server.call("session_status", json!({}), false).await;
        assert_eq!(local["state"], "login_required");
        assert_eq!(local["login_command"], "teams-mcp login");
        assert!(local.get("profile").is_none());
        server.close().await;
        assert_eq!(status(&root).await, fresh);
    }
}

#[tokio::test]
async fn previous_default_retains_its_sign_in_grants_and_journal_after_stop() {
    use std::os::unix::fs::DirBuilderExt;
    timeout(Duration::from_secs(20), async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("data");
        assert!(
            cli(&root)
                .arg("stop")
                .output()
                .await
                .unwrap()
                .status
                .success()
        );
        assert!(!root.exists());
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let settings = json!({
            "identity":{"user_id":"private", "tenant_id":"private"},
            "browser":"chrome","chats":{"selected":["48:notes"]},"mismatch":false
        })
        .to_string();
        fs::write(root.join("p-work.json"), &settings).unwrap();
        fs::write(root.join("p-work.operations.sqlite3"), "untouched").unwrap();
        fs::create_dir(root.join("p-work.browser")).unwrap();
        let mut server = Server::start(&root).await;
        let output = cli(&root).arg("stop").output().await.unwrap();
        assert!(output.status.success() && output.stdout.is_empty() && output.stderr.is_empty());
        assert_eq!(
            status(&root).await,
            json!({"server":"inactive","state":"unverified"})
        );
        let restarted = Server::start(&root).await;
        assert!(server.child.wait().await.unwrap().success());
        assert_eq!(
            restarted.call("session_status", json!({}), false).await["chat_access"],
            "selected"
        );
        assert_eq!(
            fs::read_to_string(root.join("p-work.json")).unwrap(),
            settings
        );
        assert_eq!(
            fs::read_to_string(root.join("p-work.operations.sqlite3")).unwrap(),
            "untouched"
        );
        assert!(root.join("p-work.browser").is_dir());
        restarted.close().await;
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn legacy_named_data_is_never_discovered_adopted_or_cleared() {
    use std::os::unix::fs::DirBuilderExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("data");
    fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
    let legacy = json!({
        "identity":{"user_id":"other","tenant_id":"other"},
        "browser":"chrome","chats":"all","mismatch":false
    })
    .to_string();
    fs::write(root.join("p-other.lock"), "").unwrap();
    fs::write(root.join("p-other.json"), &legacy).unwrap();
    fs::create_dir(root.join("p-other.browser")).unwrap();
    assert_eq!(
        status(&root).await,
        json!({"server":"inactive","state":"login_required"})
    );
    assert!(!root.join("p-work.lock").exists());
    let server = Server::start(&root).await;
    let session = server.call("session_status", json!({}), false).await;
    assert_eq!(session["state"], "login_required");
    assert_eq!(session["chat_access"], "none");
    assert!(
        cli(&root)
            .args(["logout", "--confirm"])
            .output()
            .await
            .unwrap()
            .status
            .success()
    );
    server.close().await;
    assert_eq!(
        fs::read_to_string(root.join("p-other.json")).unwrap(),
        legacy
    );
    assert!(root.join("p-other.browser").is_dir());
}

#[tokio::test]
async fn legacy_owner_cannot_redirect_a_named_command_to_the_single_session() {
    use std::os::unix::fs::MetadataExt;
    use tokio::io::AsyncWriteExt;

    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let root = temp.path().join("data");
    let server = Server::start(&root).await;
    let meta = root.metadata().unwrap();
    for name in ["work", "other"] {
        let key = json!({"device":meta.dev(), "directory":meta.ino(), "name":name});
        let mut stream = tokio::net::UnixStream::connect(root.join("p-work.sock"))
            .await
            .unwrap();
        let request = format!("{}\n", json!([key, "stop"]));
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut byte = [0];
        let count = timeout(
            Duration::from_secs(5),
            tokio::io::AsyncReadExt::read(&mut stream, &mut byte),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(count, 0);
        assert_eq!(status(&root).await["server"], "active");
    }
    server.close().await;
}

#[tokio::test]
async fn menu_commands_never_follow_a_redirected_socket_or_report_a_locked_installation_idle() {
    use std::os::unix::fs::DirBuilderExt;
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let root = temp.path().join("data");
    let other_root = temp.path().join("unrelated");
    let other = Server::start(&other_root).await;
    let other_socket = other_root.join("p-work.sock");
    let local_socket = root.join("p-work.sock");
    fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
    fs::write(root.join("p-work.lock"), "").unwrap();
    std::os::unix::fs::symlink(&other_socket, &local_socket).unwrap();
    for redirected in [false, true] {
        if redirected {
            fs::remove_file(&local_socket).unwrap();
            fs::rename(&other_socket, &local_socket).unwrap();
            assert_eq!(status(&other_root).await["server"], "unavailable");
            let missing = cli(&other_root).arg("stop").output().await.unwrap();
            assert!(!missing.status.success());
        }
        assert_eq!(status(&root).await["server"], "unavailable");
        let stop = cli(&root).arg("stop").output().await.unwrap();
        assert!(!stop.status.success());
        assert_eq!(
            other.call("session_status", json!({}), false).await["state"],
            "login_required"
        );
    }
    fs::rename(local_socket, other_socket).unwrap();
    other.close().await;
}

#[tokio::test]
async fn menu_and_server_agree_when_an_alias_crosses_the_unix_socket_path_limit() {
    let temp = tempfile::tempdir_in("/tmp").unwrap();
    let parent = temp.path().join("x".repeat(104));
    fs::create_dir(&parent).unwrap();
    let alias = temp.path().join("short");
    std::os::unix::fs::symlink(&parent, &alias).unwrap();
    let root = alias.join("data");
    let mut server = Server::start(&root).await;
    let resolved = root.canonicalize().unwrap();
    assert!(root.join("p-work.sock").as_os_str().len() <= 103);
    assert!(resolved.join("p-work.sock").as_os_str().len() > 103);
    assert_eq!(status(&resolved).await["server"], "active");
    let stop = cli(&resolved).arg("stop").output().await.unwrap();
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
    let root = temp.path().join("data");
    let mut server = Server::start(&root).await;
    server.child.kill().await.unwrap();
    assert_eq!(status(&root).await["server"], "inactive");
    fs::write(root.join("p-work.logout"), "").unwrap();
    fs::create_dir(root.join("p-work.browser")).unwrap();
    assert_eq!(status(&root).await["server"], "unavailable");
    let verify = cli(&root).arg("verify").output().await.unwrap();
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
async fn one_server_owns_the_session_until_eof_and_logout_requires_confirmation() {
    timeout(Duration::from_secs(25), async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("data");
        let server = Server::start(&root).await;
        let busy = cli(&root).arg("stdio").output().await.unwrap();
        assert!(!busy.status.success());
        assert!(String::from_utf8_lossy(&busy.stderr).contains("profile_in_use"));
        let selected = root.join("p-work.browser");
        let sibling = root.join("p-other.browser");
        fs::create_dir(&selected).unwrap();
        fs::create_dir(&sibling).unwrap();
        let denied = cli(&root).arg("logout").output().await.unwrap();
        assert!(!denied.status.success());
        assert!(selected.exists());
        let logout = cli(&root)
            .args(["logout", "--confirm"])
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
        let root = temp.path().join("data");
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
async fn invalid_permissions_and_unsupported_browsers_do_not_create_browser_data() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("data");
    for args in [
        vec!["login", "--browser", "webview2"],
        vec!["login", "--allow-chat", "48:notifications"],
        vec!["login", "--allow-all-chats", "--deny-chats"],
    ] {
        let output = cli(&root).args(args).output().await.unwrap();
        assert!(!output.status.success());
        assert!(output.stdout.is_empty());
    }
    assert!(!root.exists());
}

#[tokio::test]
async fn all_commands_reject_legacy_profile_selection_before_touching_local_data() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("data");
    for action in [
        "stdio",
        "menu-server",
        "status",
        "verify",
        "login",
        "access",
        "policy",
        "review",
        "stop",
        "logout",
    ] {
        let help = cli(&root).args([action, "--help"]).output().await.unwrap();
        assert!(help.status.success());
        assert!(!String::from_utf8_lossy(&help.stdout).contains("--profile"));
        for name in ["work", "other"] {
            let output = cli(&root)
                .args([action, "--profile", name])
                .output()
                .await
                .unwrap();
            assert_eq!(output.status.code(), Some(2), "{action}");
            assert!(output.stdout.is_empty());
            assert!(String::from_utf8_lossy(&output.stderr).contains("--profile"));
        }
    }
    assert!(!root.exists());
}

#[tokio::test]
async fn long_data_directory_still_supports_owner_commands() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("data-directory".repeat(10));
    let server = Server::start(&root).await;
    let logout = cli(&root)
        .args(["logout", "--confirm"])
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
        let root = temp.path().join("data");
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
    let root = temp.path().join("data");
    Server::start(&root).await.close().await;
    let unrelated = root.join("p-other.json");
    fs::write(&unrelated, "untouched").unwrap();
    std::os::unix::fs::symlink(&unrelated, root.join("p-work.logout")).unwrap();
    let directory = root.join("p-work.browser");
    fs::create_dir(&directory).unwrap();
    for args in [&["logout", "--confirm"][..], &["stdio"]] {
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
    let root = temp.path().join("data");
    Server::start(&root).await.close().await;
    let directory = root.join("p-work.browser");
    fs::create_dir(&directory).unwrap();
    let lock = directory.join("SingletonLock");
    symlink("unknown-host-40000", &lock).unwrap();
    let logout = cli(&root)
        .args(["logout", "--confirm"])
        .output()
        .await
        .unwrap();
    assert!(!logout.status.success());
    assert!(root.join("p-work.logout").exists() && directory.exists());
    fs::remove_file(lock).unwrap();
    let retry = cli(&root)
        .args(["logout", "--confirm"])
        .output()
        .await
        .unwrap();
    assert!(retry.status.success() && !directory.exists());
    fs::set_permissions(&root, fs::Permissions::from_mode(0o755)).unwrap();
    let refused = cli(&root).arg("stdio").output().await.unwrap();
    assert!(!refused.status.success());
}

async fn start_menu(root: &std::path::Path) -> tokio::process::Child {
    use std::process::Stdio;
    use tokio::io::{AsyncBufReadExt, BufReader};
    let mut child = cli(root)
        .arg("menu-server")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut ready = String::new();
    BufReader::new(child.stderr.as_mut().unwrap())
        .read_line(&mut ready)
        .await
        .unwrap();
    assert_eq!(ready, "ready\n");
    assert_eq!(status(root).await["server"], "active");
    child
}

#[tokio::test]
async fn menu_start_serves_one_real_stdio_client_and_stops_on_eof() {
    timeout(Duration::from_secs(20), async {
        for folder in ["data", &"long-folder".repeat(12)] {
            let temp = tempfile::tempdir_in("/tmp").unwrap();
            let root = temp.path().join(folder);
            let menu = start_menu(&root).await;
            let duplicate = cli(&root).arg("menu-server").output().await.unwrap();
            assert!(!duplicate.status.success());
            let server = Server::start(&root).await;
            assert_eq!(
                server.call("session_status", json!({}), false).await["state"],
                "login_required"
            );
            let busy = cli(&root).arg("stdio").output().await.unwrap();
            assert!(!busy.status.success());
            assert!(String::from_utf8_lossy(&busy.stderr).contains("profile_in_use"));
            assert!(busy.stdout.is_empty());
            assert_eq!(status(&root).await["server"], "active");
            server.close().await;
            let output = menu.wait_with_output().await.unwrap();
            assert!(
                output.status.success() && output.stdout.is_empty() && output.stderr.is_empty()
            );
            assert_eq!(status(&root).await["server"], "inactive");
            assert!(!root.join("p-work.browser").exists());
            Server::start(&root).await.close().await;
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn menu_wait_ends_on_parent_exit_and_stop_disconnects_an_attached_client() {
    timeout(Duration::from_secs(15), async {
        let temp = tempfile::tempdir_in("/tmp").unwrap();
        let root = temp.path().join("data");
        let mut menu = start_menu(&root).await;
        drop(menu.stdin.take());
        assert!(menu.wait().await.unwrap().success());
        assert_eq!(status(&root).await["server"], "inactive");
        for connected in [false, true] {
            let mut menu = start_menu(&root).await;
            let client = if connected {
                Some(Server::start(&root).await)
            } else {
                None
            };
            let stop = cli(&root).arg("stop").output().await.unwrap();
            assert!(stop.status.success());
            assert_eq!(status(&root).await["server"], "inactive");
            if let Some(mut client) = client {
                assert!(client.child.wait().await.unwrap().success());
            }
            assert!(menu.wait().await.unwrap().success());
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn a_redirected_stdio_socket_cannot_attach_to_another_installation() {
    timeout(Duration::from_secs(10), async {
        let temp = tempfile::tempdir_in("/tmp").unwrap();
        let root = temp.path().join("first");
        let other = temp.path().join("second");
        let server = Server::start(&root).await;
        let mut menu = start_menu(&other).await;
        let socket = other.join("p-work.stdio");
        let redirected = root.join("p-work.stdio");
        fs::rename(&socket, &redirected).unwrap();
        let refused = cli(&root).arg("stdio").output().await.unwrap();
        assert!(!refused.status.success() && refused.stdout.is_empty());
        fs::rename(&redirected, &socket).unwrap();
        Server::start(&other).await.close().await;
        assert!(menu.wait().await.unwrap().success());
        server.close().await;
    })
    .await
    .unwrap()
}
