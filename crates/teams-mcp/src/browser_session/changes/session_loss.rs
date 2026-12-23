//! Exercise the client and owner contracts together against an isolated profile.
use super::*;
use crate::control::{forward, owner_request, probe};
use rmcp::{
    RoleClient, ServiceExt,
    model::{CallToolRequestParams, ClientConfig},
    service::{Peer, RunningService},
};

type Client = RunningService<RoleClient, ClientConfig>;

async fn connect(manager: &Arc<Manager>) -> Client {
    let (client, server) = tokio::io::duplex(128 * 1024);
    let (input, output) = tokio::io::split(server);
    tokio::spawn(crate::tools::LiveTools::run(manager.clone(), input, output));
    ClientConfig::default().serve(client).await.unwrap()
}

async fn call(client: &Peer<RoleClient>, name: &'static str, args: Value) -> Value {
    let request =
        CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone());
    let reply = client.call_tool(request).await.unwrap();
    let data = reply.structured_content.unwrap();
    if reply.is_error == Some(true) {
        assert!(data["session_lost"].is_boolean(), "{name}: {data}");
        assert!(!data.to_string().contains("private"));
    }
    data
}

fn fail(fake: &Fake, path: &str, status: u16) {
    fake.0.lock().unwrap().answers.push_back((
        path.into(),
        status,
        json!({"error":"private body"}),
    ));
}

async fn pending(manager: &Arc<Manager>) -> Value {
    grant(manager, None, &[People], false).await;
    grant(manager, Some(CHAT), &[Send, React], false).await;
    let pending = manager.submit(write("pending", "Review")).await.unwrap();
    assert_eq!(pending["state"], "pending_review");
    assert_eq!(manager.status()["skip_review"], false);
    pending
}

#[tokio::test]
async fn verification_outage_has_the_same_effect_for_every_entry_point() {
    for name in [
        "get_me",
        "get_image",
        "search_people",
        "get_operation",
        "write_message",
        "read_messages",
        "wait_for_event",
        "verify",
    ] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let manager = fake.writable(&dir).await;
        let item = pending(&manager).await;
        let owner = tokio::spawn(crate::control::serve(manager.clone(), None));
        let client = connect(&manager).await;
        let before = fake.calls();
        fail(&fake, "/me?", 503);
        if name == "verify" {
            assert_eq!(
                forward(&manager.profile, OwnerCommand::Verify).await,
                Err(Failure::Offline)
            );
        } else {
            let args = match name {
                "get_image" => json!({"conversation_id":CHAT,"message_id":"m1","image_id":"image"}),
                "get_operation" => json!({"operation_id":item["operation_id"]}),
                "search_people" => json!({"query":"Alex"}),
                "read_messages" => json!({"conversation_id":CHAT}),
                "write_message" => {
                    json!({"conversation_id":CHAT,"idempotency_key":"other","text":"Never sent"})
                }
                _ => json!({}),
            };
            let error = call(&client, name, args).await;
            assert_eq!(
                error,
                json!({"code":"offline","session_lost":true}),
                "{name}"
            );
        }
        let status = call(&client, "session_status", json!({})).await;
        let snapshot = json!(probe(&manager.profile).await.unwrap());
        assert_eq!(snapshot["state"], "offline", "{name}");
        assert_eq!(snapshot["last_error"], "offline");
        assert_eq!(status["state"], snapshot["state"]);
        assert_eq!(status["last_error"], snapshot["last_error"]);
        assert!(snapshot.get("pending_messages").is_none());
        assert_eq!(status["skip_review"], false);
        assert!(snapshot.get("verified").is_none());
        assert!(manager.menu_permissions(Default::default()).is_err());
        assert_eq!(status["chat_access"], "selected");
        assert_eq!(fake.0.lock().unwrap().stopped, 1);
        assert!(fake.sent().is_empty());
        assert_eq!(fake.calls(), before + 1);
        let receipt = call(
            &client,
            "get_operation",
            json!({"operation_id":item["operation_id"]}),
        )
        .await;
        assert_eq!(receipt["state"], "expired");
        assert_eq!(fake.0.lock().unwrap().launches, [true, false]);
        owner.abort();
        manager.shutdown().await.unwrap();
    }
}

#[tokio::test(start_paused = true)]
async fn final_verification_rate_limit_and_ambiguous_identity_withhold_data() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    let client = connect(&manager).await;
    let read = || call(&client, "read_messages", json!({"conversation_id":CHAT}));
    fake.answer(
        "/users/tenants",
        json!([{"tenantId":"tenant-a","tenantName":"Sample","userType":"member"}]),
    );
    for _ in 0..2 {
        fail(&fake, "/users/tenants", 429);
    }
    let start = tokio::time::Instant::now();
    assert_eq!(
        read().await,
        json!({"code":"rate_limited","session_lost":true})
    );
    assert!(start.elapsed() >= Duration::from_secs(1));
    assert_eq!(fake.0.lock().unwrap().pages(), 1);
    assert_eq!(manager.status()["state"], "offline");
    for answer in [
        json!([]),
        json!({"malformed":true}),
        json!([
        {"tenantId":"tenant-a","tenantName":"One","userType":"member"},
        {"tenantId":"tenant-b","tenantName":"Two","userType":"member"}]),
    ] {
        fake.answer("/users/tenants", answer);
        assert_eq!(
            read().await,
            json!({"code":"identity_unverified","session_lost":true})
        );
        assert_eq!(manager.status()["state"], "identity_unverified");
        assert_eq!(manager.status()["chat_access"], "selected");
    }
    assert_eq!(fake.0.lock().unwrap().stopped, 4);
    assert_eq!(read().await["messages"][0]["text"], "Before");
    assert_eq!(manager.status()["state"], "ready");
    for _ in 0..2 {
        fail(&fake, "/conversations?", 429);
    }
    assert_eq!(
        call(&client, "list_chats", json!({})).await,
        json!({"code":"rate_limited","session_lost":false})
    );
    assert_eq!(manager.status()["state"], "ready");
    assert_eq!(fake.0.lock().unwrap().stopped, 4);
    fake.done();
}

#[tokio::test]
async fn feature_failure_preserves_work_and_only_verified_success_restores_the_cache() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    fake.service(|s| s.messages.insert("m2".into(), raw("m2", "Second")));
    let item = pending(&manager).await;
    skip(&manager, true);
    let original = manager.status();
    let client = connect(&manager).await;
    let cache = || {
        call(
            &client,
            "search_messages",
            json!({"mode":"cache","query":"Before"}),
        )
    };
    let missing = || {
        call(
            &client,
            "get_message",
            json!({"conversation_id":CHAT,"message_id":"missing"}),
        )
    };
    let page = call(
        &client,
        "read_messages",
        json!({"conversation_id":CHAT,"limit":1}),
    )
    .await;
    assert!(page["next_cursor"].is_string());
    assert_eq!(cache().await["hits"][0]["message_id"], "m1");
    fail(&fake, "/conversations?", 503);
    assert_eq!(
        call(&client, "list_chats", json!({})).await,
        json!({"code":"offline","session_lost":false})
    );
    assert_eq!(manager.status()["state"], "degraded");
    assert_eq!(manager.status()["skip_review"], original["skip_review"]);
    assert_eq!(
        manager.review().unwrap().unwrap()["expires"],
        item["review_before"]
    );
    assert_eq!(cache().await["code"], "cache_unavailable");
    assert_eq!(
        missing().await,
        json!({"code":"not_found","session_lost":false})
    );
    assert_eq!(manager.status()["state"], "degraded");
    assert_eq!(fake.0.lock().unwrap().stopped, 0);
    assert!(call(&client, "search_people", json!({"query":"Alex"})).await["items"].is_array());
    assert_eq!(cache().await["hits"][0]["message_id"], "m1");
    let next = call(
        &client,
        "read_messages",
        json!({"conversation_id":CHAT,"cursor":page["next_cursor"],"limit":1}),
    )
    .await;
    assert_eq!(next["messages"].as_array().unwrap().len(), 1);
    fake.answer("/me?", json!({"id":"user-a"}));
    let error = call(
        &client,
        "write_message",
        json!({"conversation_id":CHAT,"text":"blocked","idempotency_key":"missing-name"}),
    )
    .await;
    assert_eq!(
        error,
        json!({"code":"sender_name_unavailable","session_lost":false})
    );
    assert_eq!(manager.status()["state"], "ready");
    assert_eq!(
        manager.review().unwrap().unwrap()["operation_id"],
        item["operation_id"]
    );
    assert!(fake.sent().is_empty());
    fail(&fake, "/me?", 503);
    assert_eq!(missing().await["session_lost"], true);
    assert_eq!(
        missing().await,
        json!({"code":"not_found","session_lost":false})
    );
    assert_eq!(manager.status()["state"], "ready");
}

#[tokio::test]
async fn missing_sender_at_the_last_dispatch_check_blocks_only_that_send() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    let item = pending(&manager).await;
    let other = manager.submit(write("other", "Other")).await.unwrap();
    let preview = manager.review().unwrap().unwrap();
    assert_eq!(preview["operation_id"], item["operation_id"]);
    fake.answer("/me?", json!({"id":"user-a","displayName":"Sample User"}));
    fake.answer("/me?", json!({"id":"user-a","displayName":"  "}));
    assert_eq!(
        decide(&manager, &preview, true).await,
        Err(Failure::SenderNameUnavailable)
    );
    assert!(fake.sent().is_empty());
    assert_eq!(manager.status()["state"], "ready");
    assert_eq!(
        manager.review().unwrap().unwrap()["operation_id"],
        other["operation_id"]
    );
    assert_eq!(manager.status()["skip_review"], false);
}

#[tokio::test]
async fn loss_stops_waits_expires_consent_and_cursors_and_keeps_receipts() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    fake.service(|s| s.messages.insert("m2".into(), raw("m2", "Second")));
    let owner = tokio::spawn(crate::control::serve(manager.clone(), None));
    let client = connect(&manager).await;
    grant(&manager, Some(CHAT), &[Send], true).await;
    let receipt = manager.submit(write("original", "First")).await.unwrap();
    let item = pending(&manager).await;
    skip(&manager, true);
    let preview = owner_request::<Option<Value>>(&manager.profile, &OwnerCommand::Review)
        .await
        .unwrap()
        .unwrap();
    let page = call(
        &client,
        "read_messages",
        json!({"conversation_id":CHAT,"limit":1}),
    )
    .await;
    assert!(page["next_cursor"].is_string());
    fake.0
        .lock()
        .unwrap()
        .batches
        .push_back(json!([{"channel":"status","kind":"connected"}]));
    let wait = call(&client, "wait_for_event", json!({}));
    let interrupt = async {
        fake.until(|script| script.takes > 0).await;
        fail(&fake, "/me?", 503);
        call(&client, "get_me", json!({})).await
    };
    let (wait, failed) = tokio::join!(wait, interrupt);
    assert_eq!(failed, json!({"code":"offline","session_lost":true}));
    assert_eq!(wait, failed);
    assert_eq!(manager.status()["listening"], false);
    assert_eq!(manager.status()["skip_review"], true);
    assert!(manager.review().is_err());
    assert_eq!(fake.0.lock().unwrap().stopped, 1);
    let before = fake.calls();
    client.list_all_tools().await.unwrap();
    assert_eq!(
        call(&client, "session_status", json!({})).await["state"],
        "offline"
    );
    let cache = || {
        call(
            &client,
            "search_messages",
            json!({"mode":"cache","query":"Before"}),
        )
    };
    assert_eq!(cache().await["code"], "cache_unavailable");
    assert_eq!(
        call(&client, "read_messages", json!({"conversation_id":OTHER})).await["code"],
        "access_denied"
    );
    assert_eq!(fake.calls(), before);
    assert_eq!(fake.0.lock().unwrap().launches, [true]);
    forward(&manager.profile, OwnerCommand::Verify)
        .await
        .unwrap();
    assert_eq!(manager.status()["state"], "ready");
    let decision = OwnerCommand::Decision(crate::profile::WriteDecision {
        operation_id: item["operation_id"].as_str().unwrap().into(),
        proof: preview["proof"].as_str().unwrap().into(),
        approve: true,
    });
    assert_eq!(
        owner_request::<Value>(&manager.profile, &decision).await,
        Err(Failure::ReviewExpired)
    );
    assert_eq!(
        call(
            &client,
            "read_messages",
            json!({"conversation_id":CHAT,"cursor":page["next_cursor"],"limit":1})
        )
        .await["code"],
        "cursor_expired"
    );
    assert_eq!(cache().await["hits"], json!([]));
    assert_eq!(
        manager
            .operation(receipt["operation_id"].as_str().unwrap())
            .await
            .unwrap(),
        receipt
    );
    assert_eq!(fake.sent().len(), 1);
    owner.abort();
}

async fn saved(fake: &Fake, dir: &tempfile::TempDir) -> Arc<Manager> {
    let manager = fake.writable(dir).await;
    grant(&manager, Some(CHAT), &[Send], true).await;
    manager.shutdown().await.unwrap();
    drop(manager);
    fake.manager(dir)
}

async fn start_call(
    client: &Peer<RoleClient>,
    name: &'static str,
    args: Value,
) -> rmcp::service::RequestHandle<RoleClient> {
    use rmcp::model::{ClientRequest, Request};
    let params = CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone());
    client
        .send_cancellable_request(
            ClientRequest::CallToolRequest(Request::new(params)),
            Default::default(),
        )
        .await
        .unwrap()
}

async fn answer(handle: rmcp::service::RequestHandle<RoleClient>) -> Value {
    let rmcp::model::ServerResult::CallToolResult(result) = handle.await_response().await.unwrap()
    else {
        panic!("expected tool response")
    };
    result.structured_content.unwrap()
}

#[tokio::test]
async fn identical_image_directory_and_receipt_reads_share_verification() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    let item = pending(&manager).await;
    let client = connect(&manager).await;
    for (name, args) in [
        (
            "get_image",
            json!({"conversation_id":CHAT,"message_id":"m1","image_id":"image"}),
        ),
        ("search_people", json!({"query":"Alex"})),
        (
            "get_operation",
            json!({"operation_id":item["operation_id"]}),
        ),
    ] {
        let before = fake.calls();
        let hold = Arc::new(Notify::new());
        fake.0.lock().unwrap().hold_identity = Some(hold.clone());
        fail(&fake, "/me?", 503);
        let first = start_call(&client, name, args.clone()).await;
        fake.until(|script| script.hold_identity.is_none()).await;
        let second = start_call(&client, name, args).await;
        manager.wait_for_reads(2).await;
        hold.notify_one();
        for response in [first, second] {
            assert_eq!(
                answer(response).await,
                json!({"code":"offline","session_lost":true}),
                "{name}"
            );
        }
        assert_eq!(fake.calls(), before + 1);
    }
    assert_eq!(fake.0.lock().unwrap().launches, [true, false, false]);
    assert_eq!(fake.0.lock().unwrap().stopped, 3);
}

#[tokio::test]
async fn shared_operation_lookup_cannot_regain_access_during_verification() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    let item = pending(&manager).await;
    let args = json!({"operation_id":item["operation_id"]});
    let client = connect(&manager).await;
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    let first = start_call(&client, "get_operation", args.clone()).await;
    fake.until(|script| script.hold_identity.is_none()).await;
    let second = start_call(&client, "get_operation", args.clone()).await;
    manager.wait_for_reads(2).await;
    edit(
        &manager,
        crate::PermissionChange {
            send_chats: Some(Access::None),
            ..Default::default()
        },
    );
    grant(&manager, Some(CHAT), &[Send], false).await;
    hold.notify_one();
    for response in [first, second] {
        assert_eq!(
            answer(response).await,
            json!({"code":"access_denied","session_lost":false})
        );
    }
    assert_eq!(
        call(&client, "get_operation", args).await["state"],
        "expired"
    );
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn one_client_can_cancel_one_or_all_waiters_during_silent_resume() {
    for cancel_all in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let manager = saved(&fake, &dir).await;
        let client = connect(&manager).await;
        let before = fake.calls();
        client.list_all_tools().await.unwrap();
        let original = call(&client, "session_status", json!({})).await;
        assert_eq!(original["state"], "unverified");
        assert_eq!(fake.calls(), before);
        let hold = Arc::new(Notify::new());
        fake.0.lock().unwrap().hold_identity = Some(hold.clone());
        let first = start_call(&client, "get_me", json!({})).await;
        fake.until(|script| script.hold_identity.is_none()).await;
        let second = start_call(&client, "get_me", json!({})).await;
        manager.wait_for_reads(2).await;
        assert_eq!(call(&client, "session_status", json!({})).await, original);
        first.cancel(None).await.unwrap();
        assert_eq!(call(&client, "session_status", json!({})).await, original);
        assert_eq!(fake.0.lock().unwrap().stopped, 1);
        if cancel_all {
            second.cancel(None).await.unwrap();
            fake.until(|script| script.stopped == 2).await;
            hold.notify_one();
            assert_eq!(call(&client, "session_status", json!({})).await, original);
            assert_eq!(fake.calls(), before + 1);
        } else {
            hold.notify_one();
            assert_eq!(answer(second).await["user_id"], "user-a");
            assert_eq!(fake.calls(), before + 2);
        }
        assert_eq!(fake.0.lock().unwrap().launches, [true, false]);
        manager.shutdown().await.unwrap();
        assert_eq!(fake.0.lock().unwrap().stopped, 2);
    }
}

#[tokio::test]
async fn waiting_write_cannot_cross_loss_even_after_another_read_recovers() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = saved(&fake, &dir).await;
    let client = connect(&manager).await;
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    fail(&fake, "/me?", 503);
    let initial = start_call(&client, "get_me", json!({})).await;
    fake.until(|script| script.hold_identity.is_none()).await;
    let read = start_call(&client, "list_chats", json!({})).await;
    let write = start_call(
        &client,
        "write_message",
        json!({"conversation_id":CHAT,"text":"blocked","idempotency_key":"waiting"}),
    )
    .await;
    assert_eq!(
        call(&client, "session_status", json!({})).await["state"],
        "unverified"
    );
    hold.notify_one();
    assert!(answer(read).await["chats"].is_array());
    assert_eq!(manager.status()["state"], "ready");
    assert_eq!(
        answer(initial).await,
        json!({"code":"offline","session_lost":true})
    );
    assert_eq!(
        answer(write).await,
        json!({"code":"write_not_started","session_lost":true})
    );
    assert!(!manager.profile.file("operations.sqlite3").exists());
    assert!(fake.sent().is_empty());
    assert_eq!(fake.0.lock().unwrap().launches, [true, false, false]);
}

#[tokio::test]
async fn http_clients_share_one_resume_and_keep_their_own_errors() {
    use rmcp::transport::{
        StreamableHttpClientTransport, streamable_http_client::StreamableHttpClientTransportConfig,
    };
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = saved(&fake, &dir).await;
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let server =
        crate::http::Server::bind(&manager.profile, std::num::NonZeroU16::new(port)).unwrap();
    let saved: Value =
        serde_json::from_slice(&std::fs::read(manager.profile.file("http.json")).unwrap()).unwrap();
    let task = tokio::spawn(server.serve(manager.clone()));
    let client = || async {
        let transport = StreamableHttpClientTransport::with_client(
            reqwest::Client::builder().no_proxy().build().unwrap(),
            StreamableHttpClientTransportConfig::with_uri(format!("http://127.0.0.1:{port}/mcp"))
                .auth_header(saved["token"].as_str().unwrap().to_owned()),
        );
        ClientConfig::default().serve(transport).await.unwrap()
    };
    let (one, two) = tokio::join!(client(), client());
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    fail(&fake, "/me?", 503);
    let first = start_call(&one, "get_me", json!({})).await;
    fake.until(|script| script.hold_identity.is_none()).await;
    let next = start_call(&two, "list_chats", json!({})).await;
    manager.wait_for_reads(2).await;
    assert_eq!(fake.0.lock().unwrap().launches, [true, false]);
    hold.notify_one();
    assert!(answer(next).await["chats"].is_array());
    assert_eq!(
        call(&two, "session_status", json!({})).await["state"],
        "ready"
    );
    assert_eq!(
        answer(first).await,
        json!({"code":"offline","session_lost":true})
    );
    assert_eq!(fake.0.lock().unwrap().launches, [true, false, false]);
    assert_eq!(fake.0.lock().unwrap().stopped, 2);
    task.abort();
    manager.shutdown().await.unwrap();
}

#[tokio::test]
async fn queued_approval_expires_before_dispatch() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    let item = pending(&manager).await;
    let preview = manager.review().unwrap().unwrap();
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    fail(&fake, "/me?", 503);
    let read = tokio::spawn({
        let manager = manager.clone();
        async move { manager.read(Read::Me).await }
    });
    fake.until(|script| script.hold_identity.is_none()).await;
    let decision = decide(&manager, &preview, true);
    tokio::pin!(decision);
    assert!(futures_util::poll!(&mut decision).is_pending());
    let db = rusqlite::Connection::open(manager.profile.file("operations.sqlite3")).unwrap();
    let state = || {
        db.query_row(
            "SELECT json_extract(record,'$.state') FROM operations",
            [],
            |row| row.get::<_, String>(0),
        )
        .unwrap()
    };
    assert_eq!(state(), "queued");
    hold.notify_one();
    assert_eq!(read.await.unwrap(), Err(Failure::Offline));
    assert_eq!(decision.await, Err(Failure::ReviewExpired));
    assert_eq!(state(), "expired");
    assert_eq!(
        manager
            .operation(item["operation_id"].as_str().unwrap())
            .await
            .unwrap()["state"],
        "expired"
    );
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn post_dispatch_loss_preserves_acknowledgements_and_uncertainty() {
    for lost_reply in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let manager = fake.writable(&dir).await;
        grant(&manager, Some(CHAT), &[Send], true).await;
        fake.service(|s| {
            s.lose_reply = lost_reply;
            s.hide_delivery = true;
        });
        let client = connect(&manager).await;
        let hold = Arc::new(Notify::new());
        fake.0.lock().unwrap().hold_send = Some(hold.clone());
        let args = json!({"conversation_id":CHAT,"text":"send once","idempotency_key":"once"});
        let send = start_call(&client, "write_message", args.clone()).await;
        fake.until(|script| script.hold_send.is_none()).await;
        assert_eq!(fake.sent().len(), 1);
        fail(&fake, "/me?", 503);
        hold.notify_one();
        assert_eq!(
            answer(send).await,
            json!({"code":"offline","session_lost":true})
        );
        let prior = call(&client, "write_message", args).await;
        if lost_reply {
            assert_eq!(prior["state"], "unknown");
        } else {
            assert_eq!(prior["state"], "succeeded");
            assert_eq!(prior["cache_pending"], true);
        }
        fake.service(|s| s.hide_delivery = false);
        let checked = call(
            &client,
            "get_operation",
            json!({"operation_id":prior["operation_id"]}),
        )
        .await;
        assert_eq!(checked["state"], "succeeded");
        assert_eq!(checked["cache_pending"], false);
        assert_eq!(fake.sent().len(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn timeouts_depend_on_the_step_and_do_not_require_interactive_sign_in() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = saved(&fake, &dir).await;
    let client = connect(&manager).await;
    let read = || call(&client, "read_messages", json!({"conversation_id":CHAT}));
    fake.0.lock().unwrap().loading = true;
    assert_eq!(
        read().await,
        json!({"code":"request_timeout","session_lost":true})
    );
    assert_eq!(manager.status()["state"], "offline");
    assert_eq!(fake.0.lock().unwrap().stopped, 2);
    fake.0.lock().unwrap().loading = false;
    assert!(read().await["messages"].is_array());
    fake.0.lock().unwrap().hold_message = Some(Arc::new(Notify::new()));
    assert_eq!(
        read().await,
        json!({"code":"request_timeout","session_lost":false})
    );
    assert_eq!(manager.status()["state"], "degraded");
    assert_eq!(fake.0.lock().unwrap().stopped, 2);
    fake.0.lock().unwrap().hold_identity = Some(Arc::new(Notify::new()));
    assert_eq!(
        read().await,
        json!({"code":"request_timeout","session_lost":true})
    );
    assert_eq!(manager.status()["state"], "offline");
    assert_eq!(fake.0.lock().unwrap().stopped, 3);
    assert_eq!(fake.0.lock().unwrap().pages(), 2);
}

#[tokio::test]
async fn tab_and_browser_loss_are_recoverable_but_mismatch_blocks_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = saved(&fake, &dir).await;
    let client = connect(&manager).await;
    fake.0.lock().unwrap().closed = true;
    let read = || call(&client, "get_me", json!({}));
    assert_eq!(
        read().await,
        json!({"code":"browser_closed","session_lost":true})
    );
    assert_eq!(manager.status()["state"], "offline");
    fake.0.lock().unwrap().closed = false;
    fake.0.lock().unwrap().redirect = true;
    assert_eq!(
        read().await,
        json!({"code":"browser_tab_unavailable","session_lost":true})
    );
    assert_eq!(manager.status()["state"], "offline");
    fake.0.lock().unwrap().redirect = false;
    fake.0.lock().unwrap().changed_tenant = true;
    assert_eq!(
        read().await,
        json!({"code":"identity_mismatch","session_lost":true})
    );
    assert_eq!(manager.status()["state"], "identity_mismatch");
    manager.shutdown().await.unwrap();
    let restarted = fake.manager(&dir);
    assert_eq!(restarted.status()["state"], "identity_mismatch");
    assert_eq!(restarted.status()["grants"], json!([]));
    let before = fake.calls();
    assert_eq!(
        restarted.standalone(OwnerCommand::Verify).await,
        Err(Failure::IdentityMismatch)
    );
    assert_eq!(
        restarted.standalone(login()).await,
        Err(Failure::IdentityMismatch)
    );
    assert_eq!(fake.calls(), before);
    restarted.standalone(OwnerCommand::Logout).await.unwrap();
    assert_eq!(restarted.status()["state"], "login_required");
    restarted.standalone(login()).await.unwrap();
    assert_eq!(restarted.status()["state"], "ready");
    assert_eq!(restarted.status()["grants"], json!([]));
}

#[tokio::test]
async fn revoked_waiting_reader_never_launches_another_browser() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    let client = connect(&manager).await;
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    let first = start_call(&client, "get_me", json!({})).await;
    fake.until(|script| script.hold_identity.is_none()).await;
    let second = start_call(&client, "read_messages", json!({"conversation_id":CHAT})).await;
    manager.wait_for_reads(2).await;
    // Edits require a verified owner. Revoking history leaves the unrelated
    // account check running, even if access is restored before it completes.
    edit(
        &manager,
        crate::PermissionChange {
            chats: Some(Access::None),
            ..Default::default()
        },
    );
    allow_chat(&manager);
    assert_eq!(
        answer(second).await,
        json!({"code":"access_denied","session_lost":false})
    );
    hold.notify_one();
    assert_eq!(answer(first).await["user_id"], "user-a");
    assert_eq!(fake.0.lock().unwrap().launches, [true]);
    assert_eq!(fake.0.lock().unwrap().pages(), 0);
    assert_eq!(manager.status()["state"], "ready");
}

#[tokio::test(start_paused = true)]
async fn degraded_time_counts_towards_cursor_expiry_and_local_errors_leave_state_unchanged() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    fake.service(|s| s.messages.insert("m2".into(), raw("m2", "Second")));
    let client = connect(&manager).await;
    let page = call(
        &client,
        "read_messages",
        json!({"conversation_id":CHAT,"limit":1}),
    )
    .await;
    assert!(page["next_cursor"].is_string());
    tokio::time::advance(Duration::from_secs(14 * 60)).await;
    fail(&fake, "/conversations?", 503);
    assert_eq!(
        call(&client, "list_chats", json!({})).await["session_lost"],
        false
    );
    assert_eq!(manager.status()["state"], "degraded");
    let before = fake.calls();
    tokio::time::advance(Duration::from_secs(61)).await;
    let expired = call(
        &client,
        "read_messages",
        json!({"conversation_id":CHAT,"cursor":page["next_cursor"],"limit":1}),
    )
    .await;
    assert_eq!(expired["code"], "cursor_expired");
    assert_eq!(expired["session_lost"], false);
    let invalid = call(
        &client,
        "read_messages",
        json!({"conversation_id":CHAT,"limit":0}),
    )
    .await;
    assert_eq!(
        invalid,
        json!({"code":"invalid_request","session_lost":false})
    );
    assert_eq!(fake.calls(), before);
    assert_eq!(manager.status()["state"], "degraded");
    fail(&fake, "/conversations?", 403);
    assert_eq!(
        call(&client, "list_chats", json!({})).await,
        json!({"code":"access_denied","session_lost":false})
    );
    assert_eq!(manager.status()["state"], "degraded");
    assert_eq!(fake.0.lock().unwrap().stopped, 0);
}
