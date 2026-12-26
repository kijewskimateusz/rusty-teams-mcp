//! Exercise the real private socket, local HTTP, SQLite and synthetic Teams Web.
use super::*;
use crate::PermissionChange;
use crate::control::{forward, owner_request};
use reqwest::{Client, StatusCode};
use rmcp::transport::{
    StreamableHttpClientTransport, streamable_http_client::StreamableHttpClientTransportConfig,
};
use rmcp::{
    ServiceExt,
    model::{CallToolRequestParams, ClientConfig},
};
use std::net::TcpListener;
use tokio::time::timeout;

const LIMIT: Duration = Duration::from_secs(10);

pub(super) async fn token(manager: &Manager, regenerate: bool) -> String {
    owner_request(&manager.profile, &OwnerCommand::HttpToken { regenerate })
        .await
        .unwrap()
}

pub(super) async fn launch(
    manager: &Arc<Manager>,
) -> (
    u16,
    tokio::task::JoinHandle<Result<crate::control::StopReply>>,
) {
    let owner = tokio::spawn(crate::control::serve(manager.clone()));
    tokio::task::yield_now().await;
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    forward(
        &manager.profile,
        OwnerCommand::Start {
            port: port.try_into().unwrap(),
        },
    )
    .await
    .unwrap();
    (port, owner)
}

fn client() -> Client {
    Client::builder()
        .no_proxy()
        .connect_timeout(LIMIT)
        .build()
        .unwrap()
}

#[tokio::test]
async fn pending_status_reports_the_current_transport_after_stop() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let manager = Fake::default().signed_in(&dir).await;
    let (port, owner) = launch(&manager).await;
    let profile = &manager.profile;
    let mut stream = tokio::net::UnixStream::connect(profile.file("sock"))
        .await
        .unwrap();
    let status = serde_json::to_vec(&(profile.key().unwrap(), OwnerCommand::Status)).unwrap();
    stream.write_all(&status).await.unwrap();
    // The owner accepts this connection before the complete Stop request.
    forward(profile, OwnerCommand::Stop).await.unwrap();
    stream.write_all(b"\n").await.unwrap();
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).await.unwrap();
    let status: Value = serde_json::from_slice(&reply).unwrap();
    assert_eq!(status["owner_only"], true);
    assert_eq!(status["http_port"], port);
    owner.abort();
}

#[tokio::test]
async fn pending_token_rotation_replaces_credentials_of_the_restarted_server() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let manager = Fake::default().signed_in(&dir).await;
    let (_, owner) = launch(&manager).await;
    let profile = &manager.profile;
    let previous = token(&manager, false).await;
    let mut stream = tokio::net::UnixStream::connect(profile.file("sock"))
        .await
        .unwrap();
    let rotate = OwnerCommand::HttpToken { regenerate: true };
    stream
        .write_all(&serde_json::to_vec(&(profile.key().unwrap(), rotate)).unwrap())
        .await
        .unwrap();
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    forward(profile, OwnerCommand::Stop).await.unwrap();
    forward(
        profile,
        OwnerCommand::Start {
            port: port.try_into().unwrap(),
        },
    )
    .await
    .unwrap();
    let old = connect(port, &previous).await;
    stream.write_all(b"\n").await.unwrap();
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).await.unwrap();
    let replacement = serde_json::from_slice::<Result<String>>(&reply)
        .unwrap()
        .unwrap();
    let response = client()
        .get(format!("http://127.0.0.1:{port}/mcp"))
        .bearer_auth(previous)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(timeout(LIMIT, old.list_all_tools()).await.unwrap().is_err());
    let mut next = connect(port, &replacement).await;
    next.close().await.unwrap();
    forward(profile, OwnerCommand::Stop).await.unwrap();
    assert_eq!(
        json!(crate::control::probe(profile).await.unwrap())["http_port"],
        port
    );
    owner.abort();
}

#[tokio::test]
async fn authenticate_every_method_and_invalidate_open_sessions_on_rotation() {
    let dir = tempfile::tempdir().unwrap();
    let manager = Fake::default().signed_in(&dir).await;
    let (port, owner) = launch(&manager).await;
    let url = format!("http://127.0.0.1:{port}/mcp");
    let http = client();
    let token = token(&manager, false).await;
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
    let oversized = initialize(&token)
        .body(vec![b' '; 24 * 1024 * 1024 + 1])
        .send()
        .await
        .unwrap();
    assert_eq!(oversized.status(), StatusCode::PAYLOAD_TOO_LARGE);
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
    // Dropping one SSE stream must leave the session open for resumption.
    let first = events(&token).send().await.unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    drop(first);
    let mut stream = events(&token).send().await.unwrap();
    assert_eq!(stream.status(), StatusCode::OK);
    let replacement = super::menu::token(&manager, true).await;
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

    owner.abort();
}

async fn change(manager: &Manager, mut change: PermissionChange) {
    let profile = &manager.profile;
    let snapshot: crate::PermissionSnapshot =
        owner_request(profile, &OwnerCommand::Permissions(Default::default()))
            .await
            .unwrap();
    change.revision = Some(snapshot.revision);
    let _: crate::PermissionSnapshot = owner_request(profile, &OwnerCommand::Permissions(change))
        .await
        .unwrap();
}

async fn check_immediate_scopes(manager: &Manager, clients: &[&rmcp::Peer<rmcp::RoleClient>]) {
    change(
        manager,
        PermissionChange {
            chats: Some(Access::All),
            ..Default::default()
        },
    )
    .await;
    change(
        manager,
        PermissionChange {
            send_chats: Some(Access::All),
            ..Default::default()
        },
    )
    .await;
    for (selected, expected) in [
        (Access::All, "all"),
        (Access::Selected([CHAT.into()].into()), "selected"),
        (Access::None, "none"),
    ] {
        change(
            manager,
            PermissionChange {
                chats: Some(selected),
                ..Default::default()
            },
        )
        .await;
        for client in clients {
            let status = client
                .call_tool(CallToolRequestParams::new("session_status"))
                .await
                .unwrap()
                .structured_content
                .unwrap();
            assert_eq!(status["chat_access"], expected);
            assert_eq!(status["send_chats"], expected);
            assert_eq!(status["channel_access"], "selected");
            let tools = client.list_all_tools().await.unwrap();
            assert_eq!(
                tools.iter().any(|t| t.name == "write_message"),
                expected != "none"
            );
            assert!(tools.iter().any(|t| t.name == "list_channels"));
            if expected != "all" {
                let args = json!({"conversation_id":OTHER,"text":"fixture","idempotency_key":"blocked-scope"});
                let denied = client
                    .call_tool(
                        CallToolRequestParams::new("write_message")
                            .with_arguments(args.as_object().unwrap().clone()),
                    )
                    .await
                    .unwrap();
                assert_eq!(denied.structured_content.unwrap()["code"], "access_denied");
            }
        }
    }
}

fn transport(port: u16, secret: &str) -> StreamableHttpClientTransport<Client> {
    StreamableHttpClientTransport::with_client(
        client(),
        StreamableHttpClientTransportConfig::with_uri(format!("http://127.0.0.1:{port}/mcp"))
            .auth_header(secret.to_owned()),
    )
}

pub(super) async fn connect(
    port: u16,
    secret: &str,
) -> rmcp::service::RunningService<rmcp::RoleClient, ClientConfig> {
    let mut config =
        StreamableHttpClientTransportConfig::with_uri(format!("http://127.0.0.1:{port}/mcp"))
            .auth_header(secret.to_owned());
    // Observe the server closing an outstanding request without the client's reconnect loop.
    config.retry_config = Arc::new(rmcp::transport::common::client_side_sse::NeverRetry::default());
    ClientConfig::default()
        .serve(StreamableHttpClientTransport::with_client(client(), config))
        .await
        .unwrap()
}

async fn stop_during_tenant_change(
    fake: &Fake,
    manager: &Manager,
    port: u16,
    request: CallToolRequestParams,
) -> Arc<Notify> {
    let client = connect(port, &token(manager, false).await).await;
    let hold = Arc::new(Notify::new());
    {
        let mut script = fake.0.lock().unwrap();
        script.hold_identity = Some(hold.clone());
        script.changed_tenant = true;
    }
    let stop = async {
        fake.until(|script| script.hold_identity.is_none()).await;
        forward(&manager.profile, OwnerCommand::Stop).await.unwrap();
    };
    let (response, ()) = timeout(LIMIT, async {
        tokio::join!(client.call_tool(request), stop)
    })
    .await
    .unwrap();
    assert!(response.is_err());
    hold
}

#[tokio::test]
async fn stop_during_a_client_identity_check_locks_the_retained_session_on_mismatch() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    let (port, owner) = launch(&manager).await;
    let request = CallToolRequestParams::new("read_messages")
        .with_arguments(json!({"conversation_id":CHAT}).as_object().unwrap().clone());
    let hold = stop_during_tenant_change(&fake, &manager, port, request).await;
    let profile = &manager.profile;
    // Neither restarting HTTP nor rotating its token replaces the Teams session.
    forward(
        profile,
        OwnerCommand::Start {
            port: port.try_into().unwrap(),
        },
    )
    .await
    .unwrap();
    token(&manager, true).await;
    hold.notify_one();
    fake.until(|script| script.stopped == 1).await;
    let snapshot = json!(crate::control::probe(profile).await.unwrap());
    assert_eq!(snapshot["http_port"], port);
    assert_eq!(snapshot["state"], "identity_mismatch");
    assert!(
        owner_request::<crate::PermissionSnapshot>(
            profile,
            &OwnerCommand::Permissions(Default::default())
        )
        .await
        .is_err()
    );
    assert_eq!(fake.0.lock().unwrap().pages(), 0);
    owner.abort();
}

#[tokio::test]
async fn stop_during_write_preparation_checks_identity_without_creating_a_proposal() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    changes::grant(&manager, Some(CHAT), &[crate::Permission::Send], false).await;
    let (port, owner) = launch(&manager).await;
    let args = json!({"conversation_id":CHAT,"text":"fixture","idempotency_key":"prepare"});
    let request = CallToolRequestParams::new("write_message")
        .with_arguments(args.as_object().unwrap().clone());
    let hold = stop_during_tenant_change(&fake, &manager, port, request).await;
    hold.notify_one();
    fake.until(|script| script.stopped == 1).await;
    let snapshot = json!(crate::control::probe(&manager.profile).await.unwrap());
    assert_eq!(snapshot["state"], "identity_mismatch");
    assert!(snapshot.get("pending_messages").is_none());
    assert!(fake.sent().is_empty());
    owner.abort();
}

#[tokio::test]
async fn replacing_the_session_disregards_an_old_identity_check() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    let (port, owner) = launch(&manager).await;
    let client = connect(port, &token(&manager, false).await).await;
    let hold = Arc::new(Notify::new());
    {
        let mut script = fake.0.lock().unwrap();
        script.changed_user = true;
        script.hold_identity = Some(hold.clone());
    }
    let read = client.call_tool(CallToolRequestParams::new("get_me"));
    let profile = &manager.profile;
    let replace = async {
        fake.until(|script| script.hold_identity.is_none()).await;
        forward(profile, OwnerCommand::Stop).await.unwrap();
        fake.0.lock().unwrap().changed_user = false;
        forward(profile, login()).await.unwrap();
    };
    let (response, ()) = timeout(LIMIT, async { tokio::join!(read, replace) })
        .await
        .unwrap();
    assert!(response.is_err());
    hold.notify_one();
    forward(profile, OwnerCommand::Verify).await.unwrap();
    let status = json!(crate::control::probe(profile).await.unwrap());
    assert_eq!(status["verified"], true);
    owner.abort();
}

#[tokio::test]
async fn stop_preserves_in_flight_owner_identity_checks() {
    use crate::manager::directory::{Directory, DirectoryRequest};

    for mismatch in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let manager = fake.signed_in(&dir).await;
        let (_, owner) = launch(&manager).await;
        let profile = &manager.profile;
        let panel: crate::PermissionSnapshot =
            owner_request(profile, &OwnerCommand::Permissions(Default::default()))
                .await
                .unwrap();
        let query = OwnerCommand::MenuDirectory(DirectoryRequest {
            revision: panel.revision,
            directory: Directory::Chats,
            cursor: None,
        });
        let hold = Arc::new(Notify::new());
        {
            let mut script = fake.0.lock().unwrap();
            script.hold_identity = Some(hold.clone());
            script.changed_tenant = mismatch;
        }
        let stop = async {
            fake.until(|script| script.hold_identity.is_none()).await;
            forward(profile, OwnerCommand::Stop).await.unwrap();
            hold.notify_one();
        };
        let (result, ()) = tokio::join!(owner_request::<Value>(profile, &query), stop);
        if mismatch {
            assert_eq!(result, Err(Failure::IdentityMismatch));
            assert_eq!(manager.status()["state"], "identity_mismatch");
            assert_eq!(manager.status()["chat_access"], "none");
            assert!(profile.load().unwrap().mismatch);
        } else {
            assert!(result.unwrap()["items"].is_array());
            assert_eq!(manager.status()["state"], "ready");
        }
        owner.abort();
    }
}

#[tokio::test]
async fn stop_disconnects_http_clients_and_expires_work_but_keeps_teams_verified() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    changes::grant(&manager, Some(CHAT), &[crate::Permission::Send], false).await;
    let (port, owner) = launch(&manager).await;
    let secret = token(&manager, false).await;
    let one = connect(port, &secret).await;
    let two = connect(port, &secret).await;
    let args = json!({"conversation_id":CHAT,"text":"fixture","idempotency_key":"stop"});
    let pending = one
        .call_tool(
            CallToolRequestParams::new("write_message")
                .with_arguments(args.as_object().unwrap().clone()),
        )
        .await
        .unwrap()
        .structured_content
        .unwrap();
    assert_eq!(pending["state"], "pending_review");
    let profile = &manager.profile;
    fake.0
        .lock()
        .unwrap()
        .batches
        .push_back(json!([{"channel":"status","kind":"connected"}]));
    let wait = two.call_tool(CallToolRequestParams::new("wait_for_event"));
    let stop = async {
        fake.until(|script| script.takes > 0).await;
        let calls = fake.calls();
        forward(profile, OwnerCommand::Stop).await.unwrap();
        assert_eq!(fake.calls(), calls);
    };
    let (result, ()) = timeout(LIMIT, async { tokio::join!(wait, stop) })
        .await
        .unwrap();
    assert!(result.is_err());
    assert_eq!(manager.status()["listening"], false);
    let snapshot = json!(crate::control::probe(profile).await.unwrap());
    assert_eq!(snapshot["owner_only"], true);
    assert_eq!(snapshot["verified"], true);
    assert!(snapshot.get("pending_messages").is_none());
    assert_eq!(snapshot["http_port"], port);
    assert_eq!(fake.0.lock().unwrap().stopped, 0);
    assert_eq!(token(&manager, false).await, secret);
    assert!(
        tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_err()
    );
    for peer in [&one, &two] {
        assert!(
            timeout(LIMIT, peer.list_all_tools())
                .await
                .unwrap()
                .is_err()
        );
    }
    forward(
        profile,
        OwnerCommand::Start {
            port: port.try_into().unwrap(),
        },
    )
    .await
    .unwrap();
    let mut next = connect(port, &secret).await;
    let check = json!({"operation_id":pending["operation_id"]});
    let result = next
        .call_tool(
            CallToolRequestParams::new("get_operation")
                .with_arguments(check.as_object().unwrap().clone()),
        )
        .await
        .unwrap()
        .structured_content
        .unwrap();
    assert_eq!(result["state"], "expired");
    assert!(fake.sent().is_empty());
    next.close().await.unwrap();
    owner.abort();
}

#[tokio::test]
async fn menu_status_counts_reviews_across_clients_until_approval_or_session_loss() {
    use crate::Permission::{React, Send};
    let profile_directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&profile_directory).await;
    changes::grant(&manager, Some(CHAT), &[Send, React], false).await;
    let (port, owner) = launch(&manager).await;
    let secret = token(&manager, false).await;
    let mut message_client = connect(port, &secret).await;
    let mut reaction_client = connect(port, &secret).await;
    for (peer, tool, arguments) in [
        (
            &message_client,
            "write_message",
            json!({"conversation_id":CHAT,"text":"fixture","idempotency_key":"message"}),
        ),
        (
            &reaction_client,
            "add_reaction",
            json!({"conversation_id":CHAT,"message_id":"m1","emoji":"👍","idempotency_key":"reaction"}),
        ),
    ] {
        let reply = peer
            .call_tool(
                CallToolRequestParams::new(tool)
                    .with_arguments(arguments.as_object().unwrap().clone()),
            )
            .await
            .unwrap();
        assert_eq!(reply.structured_content.unwrap()["state"], "pending_review");
    }

    let profile = &manager.profile;
    let status = || async {
        let before = fake.calls();
        let snapshot = serde_json::to_value(crate::control::probe(profile).await.unwrap()).unwrap();
        assert_eq!(fake.calls(), before);
        snapshot
    };
    let review = || owner_request::<Option<Value>>(profile, &OwnerCommand::Review);
    let ready = status().await;
    assert_eq!(ready["verified"], true);
    assert_eq!(ready["pending_messages"], 2);
    let approval = |preview: &Value| {
        OwnerCommand::Decision(crate::profile::WriteDecision {
            feedback: None,
            operation_id: preview["operation_id"].as_str().unwrap().into(),
            proof: preview["proof"].as_str().unwrap().into(),
            approve: true,
        })
    };
    fake.0
        .lock()
        .unwrap()
        .answers
        .push_back(("/conversations?".into(), 503, json!({})));
    let failed = message_client
        .call_tool(CallToolRequestParams::new("list_chats"))
        .await
        .unwrap();
    assert_eq!(failed.structured_content.unwrap()["code"], "offline");
    let limited = status().await;
    assert_eq!(limited["state"], "degraded");
    assert_eq!(limited["verified"], true);
    assert_eq!(limited["pending_messages"], 2);
    let message = review().await.unwrap().unwrap();
    assert_eq!(message["request"]["tool"], "write_message");
    let approve = approval(&message);

    // Only the reaction still needs approval while delivery is in flight.
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_send = Some(hold.clone());
    let check = async {
        while fake.0.lock().unwrap().hold_send.is_some() {
            tokio::task::yield_now().await;
        }
        assert_eq!(status().await["pending_messages"], 1);
        hold.notify_one();
    };
    let (receipt, ()) = timeout(LIMIT, async {
        tokio::join!(owner_request::<Value>(profile, &approve), check)
    })
    .await
    .unwrap();
    assert_eq!(receipt.unwrap()["state"], "succeeded");
    let reaction = review().await.unwrap().unwrap();
    assert_eq!(reaction["request"]["tool"], "add_reaction");
    let selected = OwnerCommand::Preview(reaction["operation_id"].as_str().unwrap().into());
    let latest = owner_request::<Vec<Value>>(profile, &OwnerCommand::ReviewQueue)
        .await
        .unwrap();
    assert_eq!(latest.len(), 1);
    assert_eq!(
        owner_request::<Value>(profile, &selected).await.unwrap(),
        reaction
    );
    // Losing the session revokes the outstanding reaction, even after recovery.
    fake.0
        .lock()
        .unwrap()
        .answers
        .push_back(("/v1.0/me?".into(), 403, json!({})));
    assert!(forward(profile, OwnerCommand::Verify).await.is_err());
    let locked = status().await;
    assert!(locked.get("verified").is_none());
    assert!(locked.get("pending_messages").is_none());
    assert!(review().await.is_err());
    for command in [
        OwnerCommand::ReviewQueue,
        selected,
        OwnerCommand::RecordDecision(crate::profile::WriteDecision {
            feedback: None,
            operation_id: reaction["operation_id"].as_str().unwrap().into(),
            proof: reaction["proof"].as_str().unwrap().into(),
            approve: true,
        }),
    ] {
        assert!(owner_request::<Value>(profile, &command).await.is_err());
    }
    assert!(
        owner_request::<Value>(profile, &approval(&reaction))
            .await
            .is_err()
    );
    forward(profile, OwnerCommand::Verify).await.unwrap();
    let restored = status().await;
    assert_eq!(restored["verified"], true);
    assert!(restored.get("pending_messages").is_none());
    assert!(review().await.unwrap().is_none());
    // An interactive challenge keeps this same HTTP client connected.
    for _ in 0..2 {
        fake.0
            .lock()
            .unwrap()
            .answers
            .push_back(("/v1.0/me?".into(), 401, json!({})));
    }
    let me = || message_client.call_tool(CallToolRequestParams::new("get_me"));
    assert_eq!(
        me().await.unwrap().structured_content.unwrap()["code"],
        "login_required"
    );
    let challenge = status().await;
    assert_eq!(challenge["state"], "login_required");
    assert_eq!(challenge["http_port"], port);
    fake.0.lock().unwrap().closed = true;
    assert_eq!(forward(profile, login()).await, Err(Failure::BrowserClosed));
    fake.0.lock().unwrap().closed = false;
    let interrupted = status().await;
    assert_eq!(interrupted["last_error"], "browser_closed");
    assert_eq!(interrupted["state"], "login_required");
    assert_eq!(
        forward(profile, OwnerCommand::Resume).await,
        Err(Failure::LoginRequired)
    );
    let calls = fake.calls();
    assert_eq!(
        me().await.unwrap().structured_content.unwrap()["code"],
        "login_required"
    );
    assert_eq!(fake.calls(), calls);
    forward(profile, login()).await.unwrap();
    assert_eq!(
        me().await.unwrap().structured_content.unwrap()["user_id"],
        "user-a"
    );
    assert!(review().await.unwrap().is_none());
    message_client.close().await.unwrap();
    reaction_client.close().await.unwrap();
    owner.abort();
}

#[tokio::test]
async fn two_clients_share_verified_edits_and_only_effective_publishing_tools() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    let (port, owner) = launch(&manager).await;
    let secret = token(&manager, false).await;
    let mut one = connect(port, &secret).await;
    let mut two = connect(port, &secret).await;
    let mut changes = manager.tool_changes();
    change(
        &manager,
        PermissionChange {
            chats: Some(Access::All),
            ..Default::default()
        },
    )
    .await;
    change(
        &manager,
        PermissionChange {
            grant: Some(crate::policy::Grant {
                permission: crate::Permission::Upload,
                conversation_id: Some(CHAT.into()),
            }),
            ..Default::default()
        },
    )
    .await;
    change(
        &manager,
        PermissionChange {
            send_chats: Some(Access::Selected([OTHER.into()].into())),
            ..Default::default()
        },
    )
    .await;
    changes.borrow_and_update();
    for peer in [&one, &two] {
        assert!(
            !peer
                .list_all_tools()
                .await
                .unwrap()
                .iter()
                .any(|t| t.name == "upload_file")
        );
        let args = json!({"name":"file","data_base64":"YQ==","conversation_id":CHAT,"idempotency_key":"blocked"});
        let reply = peer
            .call_tool(
                CallToolRequestParams::new("upload_file")
                    .with_arguments(args.as_object().unwrap().clone()),
            )
            .await
            .unwrap();
        assert_eq!(reply.structured_content.unwrap()["code"], "access_denied");
    }
    change(
        &manager,
        PermissionChange {
            send_chats: Some(Access::All),
            ..Default::default()
        },
    )
    .await;
    assert!(changes.has_changed().unwrap());
    changes.borrow_and_update();
    change(
        &manager,
        PermissionChange {
            review_exceptions: Some([crate::ReviewGroup::NewChatMessage].into()),
            ..Default::default()
        },
    )
    .await;
    change(
        &manager,
        PermissionChange {
            send_chats: Some(Access::All),
            ..Default::default()
        },
    )
    .await;
    assert!(!changes.has_changed().unwrap());
    for peer in [&one, &two] {
        assert!(
            peer.list_all_tools()
                .await
                .unwrap()
                .iter()
                .any(|t| t.name == "upload_file")
        );
        let status = peer
            .call_tool(CallToolRequestParams::new("session_status"))
            .await
            .unwrap()
            .structured_content
            .unwrap();
        assert_eq!(status["send_chats"], "all");
        assert!(status.get("skip_review").is_none());
        assert_eq!(status["write_policies"]["create_chat"], "blocked");
        assert!(!status.to_string().contains(&secret));
    }
    check_immediate_scopes(&manager, &[&one, &two]).await;
    one.close().await.unwrap();
    two.close().await.unwrap();
    owner.abort();
}

pub(super) fn edit(manager: &Manager, mut change: PermissionChange) {
    change.revision = Some(
        manager
            .menu_permissions(Default::default())
            .unwrap()
            .revision,
    );
    manager.menu_permissions(change).unwrap();
}

pub(super) fn narrow_restore_expand(manager: &Manager) {
    for channels in [Access::None, Access::All] {
        edit(
            manager,
            PermissionChange {
                channels: Some(channels),
                ..Default::default()
            },
        );
    }
    edit(
        manager,
        PermissionChange {
            chats: Some(Access::All),
            ..Default::default()
        },
    );
}

#[tokio::test]
async fn upgrade_preserves_the_global_choice_only_for_the_original_groups() {
    for enabled in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let original = fake.signed_in(&dir).await;
        let path = original.profile.file("json");
        let mut profile = json!(original.settings());
        original.shutdown().await.unwrap();
        drop(original);
        profile.as_object_mut().unwrap().remove("review_exceptions");
        profile["skip_review"] = json!(enabled);
        std::fs::write(path, profile.to_string()).unwrap();

        let manager = fake.manager(&dir);
        manager.read(Read::Me).await.unwrap();
        let menu = json!(manager.menu_permissions(Default::default()).unwrap());
        let expected = if enabled {
            json!([
                "new_chat_message",
                "new_channel_post",
                "reply",
                "add_reaction",
                "remove_reaction",
                "edit",
                "delete",
                "restore",
                "forward",
                "upload",
                "save",
                "pin",
                "follow",
                "read_state",
                "notification",
                "schedule",
                "channel_notifications",
                "create_chat"
            ])
        } else {
            json!([])
        };
        assert_eq!(menu["review_exceptions"], expected);
        assert!(menu.get("skip_review").is_none());
        assert_eq!(manager.status()["write"], false);
    }
}

#[tokio::test]
async fn migration_preserves_large_mixed_rules_and_narrowing_is_irreversible() {
    use super::history::CHANNEL;
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let original = fake.signed_in(&dir).await;
    let path = original.profile.file("json");
    let mut profile = serde_json::to_value(original.settings()).unwrap();
    original.shutdown().await.unwrap();
    drop(original);
    for field in ["send_chats", "send_channels", "review_exceptions"] {
        profile.as_object_mut().unwrap().remove(field);
    }
    profile["chats"] = json!("all");
    let mut grants:Vec<_>=(0..140).map(|i|json!({"permission":"send","conversation_id":format!("19:{i}@thread.v2"),"automatic":i%2==0})).collect();
    grants.push(json!({"permission":"send","conversation_id":CHANNEL,"automatic":true}));
    grants.push(json!({"permission":"upload","conversation_id":OTHER,"automatic":true}));
    profile["grants"] = json!(grants);
    fs::write(&path, profile.to_string()).unwrap();
    let manager = fake.manager(&dir);
    assert!(manager.menu_permissions(Default::default()).is_err());
    manager.read(Read::Me).await.unwrap();
    let mut ids: std::collections::BTreeSet<_> =
        (0..140).map(|i| format!("19:{i}@thread.v2")).collect();
    let settings = manager.settings();
    assert_eq!(settings.send_chats, Access::Selected(ids.clone()));
    assert!(settings.sends_to(CHANNEL));
    assert!(settings.review_exceptions.is_empty() && !settings.sends_to(OTHER));
    ids.pop_first();
    edit(
        &manager,
        PermissionChange {
            send_chats: Some(Access::Selected(ids.clone())),
            ..Default::default()
        },
    );
    assert_eq!(
        manager.profile.load().unwrap().send_chats,
        Access::Selected(ids)
    );
    edit(
        &manager,
        PermissionChange {
            send_chats: Some(Access::All),
            ..Default::default()
        },
    );
    assert!(manager.settings().sends_to("19:future@thread.v2"));
    for ids in [vec![CHAT], vec![CHAT, OTHER]] {
        edit(
            &manager,
            PermissionChange {
                chats: Some(Access::Selected(
                    ids.into_iter().map(str::to_owned).collect(),
                )),
                ..Default::default()
            },
        );
    }
    let settings = manager.profile.load().unwrap();
    assert!(settings.sends_to(CHAT) && settings.sends_to(CHANNEL));
    assert!(!settings.sends_to(OTHER));
    assert!(settings.grants.is_empty());
    assert!(
        manager
            .menu_permissions(PermissionChange {
                revision: Some(
                    manager
                        .menu_permissions(Default::default())
                        .unwrap()
                        .revision
                ),
                send_chats: Some(Access::All),
                ..Default::default()
            })
            .is_err()
    );
}

#[tokio::test]
async fn stale_or_failed_edits_keep_saved_settings_and_live_access_in_sync() {
    use std::fs;
    let dir = tempfile::tempdir().unwrap();
    let manager = Fake::default().signed_in(&dir).await;
    let snapshot = || {
        manager
            .menu_permissions(Default::default())
            .unwrap()
            .revision
    };
    let old = snapshot();
    edit(
        &manager,
        PermissionChange {
            saved: Some(true),
            ..Default::default()
        },
    );
    let revision = snapshot();
    for (rev, saved) in [(old, None), (revision.clone(), Some(false))] {
        assert!(
            manager
                .menu_permissions(PermissionChange {
                    revision: Some(rev),
                    review_exceptions: Some([crate::ReviewGroup::NewChatMessage].into()),
                    saved,
                    ..Default::default()
                })
                .is_err()
        );
    }
    let path = manager.profile.file("json");
    let backup = path.with_extension("backup");
    fs::rename(&path, &backup).unwrap();
    fs::create_dir(&path).unwrap();
    let changes = manager.tool_changes();
    assert!(
        manager
            .menu_permissions(PermissionChange {
                revision: Some(revision.clone()),
                chats: Some(Access::None),
                ..Default::default()
            })
            .is_err()
    );
    fs::remove_dir(&path).unwrap();
    fs::rename(backup, &path).unwrap();
    assert_eq!(snapshot(), revision);
    assert!(!changes.has_changed().unwrap());
    assert!(manager.settings() == manager.profile.load().unwrap());
    assert!(manager.settings().review_exceptions.is_empty());
}

struct Observer(tokio::sync::mpsc::UnboundedSender<()>);
impl rmcp::ClientHandler for Observer {
    async fn on_tool_list_changed(&self, _: rmcp::service::NotificationContext<rmcp::RoleClient>) {
        let _ = self.0.send(());
    }
}

#[tokio::test]
async fn verify_while_stopped_then_connect_over_http_and_receive_one_list_change() {
    let dir = tempfile::tempdir_in("/tmp").unwrap();
    let fake = Fake::default();
    let original = fake.signed_in(&dir).await;
    original.shutdown().await.unwrap();
    drop(original);
    let manager = fake.manager(&dir);
    let owner = tokio::spawn(crate::control::serve(manager.clone()));
    tokio::task::yield_now().await;
    let profile = &manager.profile;
    assert!(
        forward(
            profile,
            OwnerCommand::Start {
                port: 40615.try_into().unwrap()
            }
        )
        .await
        .is_err()
    );
    assert!(
        owner_request::<String>(profile, &OwnerCommand::HttpToken { regenerate: true })
            .await
            .is_err()
    );
    assert!(!profile.file("http.json").exists());
    forward(profile, OwnerCommand::Resume).await.unwrap();
    let secret = token(&manager, false).await;
    let bound = TcpListener::bind("127.0.0.1:0").unwrap();
    assert!(
        forward(
            profile,
            OwnerCommand::Start {
                port: bound.local_addr().unwrap().port().try_into().unwrap()
            }
        )
        .await
        .is_err()
    );
    assert!(secret == token(&manager, false).await);
    let port = bound.local_addr().unwrap().port();
    drop(bound);
    forward(
        profile,
        OwnerCommand::Start {
            port: port.try_into().unwrap(),
        },
    )
    .await
    .unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let (other_tx, mut other_rx) = tokio::sync::mpsc::unbounded_channel();
    let mut peer = Observer(tx).serve(transport(port, &secret)).await.unwrap();
    let mut other = Observer(other_tx)
        .serve(transport(port, &secret))
        .await
        .unwrap();
    let chats = Access::Selected([CHAT.to_owned()].into());
    change(
        &manager,
        PermissionChange {
            send_chats: Some(chats.clone()),
            ..Default::default()
        },
    )
    .await;
    timeout(LIMIT, rx.recv()).await.unwrap().unwrap();
    timeout(LIMIT, other_rx.recv()).await.unwrap().unwrap();
    change(
        &manager,
        PermissionChange {
            send_chats: Some(chats),
            ..Default::default()
        },
    )
    .await;
    change(
        &manager,
        PermissionChange {
            review_exceptions: Some([crate::ReviewGroup::NewChatMessage].into()),
            ..Default::default()
        },
    )
    .await;
    let tools = peer.list_all_tools().await.unwrap();
    assert!(tools.iter().any(|t| t.name == "write_message"));
    for name in ["menu_permissions", "approve", "review", "policy"] {
        assert!(!tools.iter().any(|t| t.name == name));
        assert!(
            peer.call_tool(CallToolRequestParams::new(name))
                .await
                .is_err()
        );
    }
    assert!(
        timeout(Duration::from_millis(100), rx.recv())
            .await
            .is_err()
    );
    assert!(other_rx.try_recv().is_err());
    check_immediate_scopes(&manager, &[&peer, &other]).await;
    let panel: crate::PermissionSnapshot =
        owner_request(profile, &OwnerCommand::Permissions(Default::default()))
            .await
            .unwrap();
    other.close().await.unwrap();
    peer.close().await.unwrap();
    assert!(!owner.is_finished());
    // Disconnecting the last HTTP client preserves the listener and owner edits.
    let mut next = connect(port, &secret).await;
    next.close().await.unwrap();
    let edit = OwnerCommand::Permissions(PermissionChange {
        revision: Some(panel.revision),
        saved: Some(true),
        ..Default::default()
    });
    owner_request::<crate::PermissionSnapshot>(profile, &edit)
        .await
        .unwrap();
    assert!(profile.load().unwrap().saved);
    owner.abort();
    let saved = profile.load().unwrap();
    assert!(saved.review_exceptions.is_empty() && saved.identity.is_some());
}

#[tokio::test]
async fn limited_features_allow_edits_but_failed_verification_invalidates_an_open_panel() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    fake.0.lock().unwrap().status = Some(503);
    assert_eq!(manager.read(page()).await, Err(Failure::Offline));
    assert_eq!(manager.status()["state"], "degraded");
    edit(
        &manager,
        PermissionChange {
            saved: Some(true),
            ..Default::default()
        },
    );
    let revision = manager
        .menu_permissions(Default::default())
        .unwrap()
        .revision;
    fake.0
        .lock()
        .unwrap()
        .answers
        .push_back(("/v1.0/me?".into(), 403, json!({})));
    assert!(manager.read(Read::Me).await.is_err());
    assert!(!manager.session_status().verified);
    assert!(manager.menu_permissions(Default::default()).is_err());
    manager.read(Read::Me).await.unwrap();
    assert!(matches!(
        manager.menu_permissions(PermissionChange {
            revision: Some(revision),
            saved: Some(false),
            ..Default::default()
        }),
        Err(Failure::VersionConflict)
    ));
    assert!(manager.settings().saved);
}

#[tokio::test]
async fn failed_http_start_keeps_the_installations_default_port_and_token() {
    let dir = tempfile::tempdir().unwrap();
    let manager = Fake::default().signed_in(&dir).await;
    let owner = tokio::spawn(crate::control::serve(manager.clone()));
    tokio::task::yield_now().await;
    let original = token(&manager, false).await;
    assert!(original.len() == 64 && original.bytes().all(|b| b.is_ascii_hexdigit()));
    let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = occupied.local_addr().unwrap().port().try_into().unwrap();
    assert_eq!(
        forward(&manager.profile, OwnerCommand::Start { port }).await,
        Err(Failure::HttpPortInUse)
    );
    let default_port = if cfg!(feature = "nightly") {
        40616
    } else {
        40615
    };
    assert_eq!(
        crate::http::snapshot(&manager.profile).http_port,
        Some(default_port)
    );
    assert!(token(&manager, false).await == original);
    assert!(token(&manager, true).await != original);
    owner.abort();
}

#[tokio::test]
async fn credentials_reject_links_and_insecure_files_even_for_a_verified_owner() {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let manager = Fake::default().signed_in(&dir).await;
    let owner = tokio::spawn(crate::control::serve(manager.clone()));
    tokio::task::yield_now().await;
    let _ = token(&manager, false).await;
    let path = manager.profile.file("http.json");
    let original = fs::read(&path).unwrap();
    let other = dir.path().join("other");
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o077, 0);
    for condition in ["public", "hardlink", "symlink"] {
        match condition {
            "public" => fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap(),
            "hardlink" => {
                fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
                fs::hard_link(&path, &other).unwrap();
            }
            _ => {
                fs::remove_file(&path).unwrap();
                symlink(&other, &path).unwrap();
            }
        }
        for regenerate in [false, true] {
            assert!(
                owner_request::<String>(&manager.profile, &OwnerCommand::HttpToken { regenerate })
                    .await
                    .is_err()
            );
        }
        if condition != "public" {
            assert!(
                forward(&manager.profile, OwnerCommand::ResetHttp)
                    .await
                    .is_err()
            );
        }
        assert!(fs::read(&path).unwrap() == original);
    }
    owner.abort();
}

#[tokio::test]
async fn closing_one_http_session_keeps_the_review_and_other_reader_alive() {
    use changes::client::{call, start_call};
    let dir = tempfile::tempdir().unwrap();
    let manager = Fake::default().writable(&dir).await;
    changes::grant(&manager, Some(CHAT), &[crate::Permission::Send], false).await;
    let (port, owner) = launch(&manager).await;
    let secret = token(&manager, false).await;
    let mut one = connect(port, &secret).await;
    let mut two = connect(port, &secret).await;
    let proposal = call(
        &one,
        "write_message",
        json!({
            "conversation_id":CHAT, "text":"Review this", "idempotency_key":"close-one"
        }),
    )
    .await;
    assert_eq!(proposal["state"], "pending_review");
    let read = || call(&two, "read_messages", json!({"conversation_id":CHAT}));
    // Keep the entire overlap and disconnect inside the 30-second operation wait.
    timeout(LIMIT, async {
        assert_eq!(manager.active_operation_waits(), 0);
        let wait = start_call(
            &one,
            "get_operation",
            json!({"operation_id":proposal["operation_id"], "wait_seconds":30}),
        )
        .await;
        // A request handle only confirms that the client queued the request.
        while manager.active_operation_waits() == 0 {
            tokio::task::yield_now().await;
        }
        assert_eq!(read().await["messages"][0]["text"], "Before");
        assert_eq!(manager.active_operation_waits(), 1);
        one.close().await.unwrap();
        assert!(wait.await_response().await.is_err());
        while manager.active_operation_waits() != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("client B must read during A's wait and closing A must end that wait");
    assert_eq!(read().await["messages"][0]["text"], "Before");
    let preview = owner_request::<Option<Value>>(&manager.profile, &OwnerCommand::Review)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(preview["operation_id"], proposal["operation_id"]);
    assert_eq!(preview["expires"], proposal["review_before"]);
    two.close().await.unwrap();
    let mut reopened = connect(port, &secret).await;
    let receipt = call(
        &reopened,
        "get_operation",
        json!({"operation_id":proposal["operation_id"]}),
    )
    .await;
    assert_eq!(receipt["state"], "pending_review");
    assert_eq!(receipt["review_before"], proposal["review_before"]);
    let approval = OwnerCommand::Decision(crate::profile::WriteDecision {
        feedback: None,
        operation_id: preview["operation_id"].as_str().unwrap().into(),
        proof: preview["proof"].as_str().unwrap().into(),
        approve: true,
    });
    let sent = owner_request::<Value>(&manager.profile, &approval)
        .await
        .unwrap();
    assert_eq!(sent["state"], "succeeded");
    assert!(
        owner_request::<Value>(&manager.profile, &approval)
            .await
            .is_err()
    );
    reopened.close().await.unwrap();
    let status =
        serde_json::to_value(crate::control::probe(&manager.profile).await.unwrap()).unwrap();
    assert_eq!(status["server"], "active");
    assert_eq!(status["start_on_launch"], true);
    owner.abort();
}

#[tokio::test]
async fn server_choice_survives_quit_and_explicit_stop_keeps_teams_verified() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    let profile = &manager.profile;
    let lock = profile.try_lock().unwrap().unwrap();
    let snapshot =
        || async { serde_json::to_value(crate::control::probe(profile).await.unwrap()).unwrap() };
    let (port, owner) = launch(&manager).await;
    let secret = token(&manager, true).await;
    assert_eq!(snapshot().await["start_on_launch"], true);
    let finish = async {
        let reply = owner.await.unwrap().unwrap();
        assert!(!reply.logout);
        let result = manager.shutdown().await;
        drop(lock);
        reply.finish(result).await;
    };
    let (result, ()) = tokio::join!(forward(profile, OwnerCommand::Quit), finish);
    result.unwrap();
    assert_eq!(snapshot().await["start_on_launch"], true);
    let manager = fake.manager(&dir);
    let helper = tokio::spawn(crate::control::serve(manager.clone()));
    tokio::task::yield_now().await;
    forward(profile, OwnerCommand::Verify).await.unwrap();
    let occupied = TcpListener::bind(("127.0.0.1", port)).unwrap();
    let start = || {
        forward(
            profile,
            OwnerCommand::Start {
                port: port.try_into().unwrap(),
            },
        )
    };
    assert_eq!(start().await, Err(Failure::HttpPortInUse));
    assert_eq!(snapshot().await["start_on_launch"], true);
    assert_eq!(snapshot().await["http_port"], port);
    assert!(token(&manager, false).await == secret);
    drop(occupied);
    start().await.unwrap();
    let mut client = connect(port, &secret).await;
    timeout(LIMIT, forward(profile, OwnerCommand::Stop))
        .await
        .unwrap()
        .unwrap();
    let status = snapshot().await;
    assert_eq!(status["owner_only"], true);
    assert_ne!(status["start_on_launch"], true);
    assert_eq!(status["verified"], true);
    assert_eq!(status["http_port"], port);
    assert!(token(&manager, false).await == secret);
    assert!(client.list_all_tools().await.is_err());
    let _ = client.close().await;
    helper.abort();
    let _ = helper.await;
    assert_ne!(snapshot().await["start_on_launch"], true);
}

#[tokio::test]
async fn only_verified_reset_recovers_bad_http_settings_without_removing_grants() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let original = fake.signed_in(&dir).await;
    let profile = &original.profile;
    let owner = tokio::spawn(crate::control::serve(original.clone()));
    tokio::task::yield_now().await;
    let old = token(&original, false).await;
    let path = profile.file("http.json");
    std::fs::write(&path, "broken").unwrap();
    let account = std::fs::read(profile.file("json")).unwrap();
    owner.abort();
    let _ = owner.await;
    original.shutdown().await.unwrap();
    let manager = fake.manager(&dir);
    let helper = tokio::spawn(crate::control::serve(manager.clone()));
    tokio::task::yield_now().await;
    let status = serde_json::to_value(crate::control::probe(profile).await.unwrap()).unwrap();
    assert_eq!(status["http_settings_invalid"], true);
    assert!(forward(profile, OwnerCommand::ResetHttp).await.is_err());
    forward(profile, OwnerCommand::Verify).await.unwrap();
    assert!(
        forward(
            profile,
            OwnerCommand::Start {
                port: 40615.try_into().unwrap()
            }
        )
        .await
        .is_err()
    );
    assert_eq!(std::fs::read(&path).unwrap(), b"broken");
    forward(profile, OwnerCommand::ResetHttp).await.unwrap();
    let status = serde_json::to_value(crate::control::probe(profile).await.unwrap()).unwrap();
    assert_ne!(status["http_settings_invalid"], true);
    assert_ne!(status["start_on_launch"], true);
    assert_eq!(status["owner_only"], true);
    assert_eq!(
        status["http_port"],
        if cfg!(feature = "nightly") {
            40616
        } else {
            40615
        }
    );
    assert!(token(&manager, false).await != old);
    assert_eq!(std::fs::read(profile.file("json")).unwrap(), account);
    helper.abort();
}

#[tokio::test]
async fn running_server_never_mints_a_second_token_when_its_settings_disappear() {
    let dir = tempfile::tempdir().unwrap();
    let manager = Fake::default().signed_in(&dir).await;
    let (_, owner) = launch(&manager).await;
    let path = manager.profile.file("http.json");
    std::fs::remove_file(&path).unwrap();
    for regenerate in [false, true] {
        let command = OwnerCommand::HttpToken { regenerate };
        assert!(
            owner_request::<String>(&manager.profile, &command)
                .await
                .is_err()
        );
    }
    assert!(!path.exists());
    owner.abort();
}

#[tokio::test]
async fn rotation_and_stop_expire_pending_writes_even_when_the_owner_stays_verified() {
    use changes::client::call;
    let dir = tempfile::tempdir().unwrap();
    let manager = Fake::default().writable(&dir).await;
    changes::grant(&manager, Some(CHAT), &[crate::Permission::Send], false).await;
    let (port, owner) = launch(&manager).await;
    for key in ["rotate", "stop"] {
        let secret = token(&manager, false).await;
        let mut client = connect(port, &secret).await;
        let proposal = call(
            &client,
            "write_message",
            json!({
                "conversation_id":CHAT, "text":"Review", "idempotency_key":key
            }),
        )
        .await;
        assert_eq!(proposal["state"], "pending_review");
        if key == "rotate" {
            assert!(token(&manager, true).await != secret);
        } else {
            forward(&manager.profile, OwnerCommand::Stop).await.unwrap();
        }
        let _ = client.close().await;
        assert!(manager.session_status().verified);
        assert!(manager.review().unwrap().is_none());
        let operation_id = proposal["operation_id"].as_str().unwrap();
        assert_eq!(
            manager.operation(operation_id).await.unwrap()["state"],
            "expired"
        );
    }
    owner.abort();
}
