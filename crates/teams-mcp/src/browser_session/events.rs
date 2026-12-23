use super::activity::grant;
use super::history::CHANNEL;
use super::*;
use crate::manager::WaitForEvent;
use crate::profile::ActivityAccess;

fn wait(input: Value) -> WaitForEvent {
    serde_json::from_value(input).unwrap()
}
fn status(kind: &str) -> Value {
    json!({"channel":"status","kind":kind})
}
fn change(kind: &str, id: &str, message: &str, version: &str) -> Value {
    json!({"channel":"event","resourceType":"MessageUpdate","eventKind":"message_update",
        "conversationId":id,"messageId":message,"receivedAt":1700000000000_i64,
        "change":{"kind":kind,"rootId":"post","version":version,"general":false}})
}
fn activity(id: &str) -> Value {
    let mut event = change("activity", "48:notifications", "notice", "14");
    event["change"]["sourceId"] = json!(id);
    event["change"]["sourceMessageId"] = json!("reply");
    event
}
impl Fake {
    fn push(&self, batch: Value) {
        self.0.lock().unwrap().batches.push_back(batch);
    }
    pub(super) async fn until(&self, ready: impl Fn(&Script) -> bool) {
        tokio::time::timeout(Duration::from_secs(3), async {
            while !ready(&self.0.lock().unwrap()) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
    }
}

fn spawn(server: &Arc<Manager>, input: Value) -> tokio::task::JoinHandle<Result<Value>> {
    let server = server.clone();
    tokio::spawn(async move { server.wait(wait(input)).await })
}

#[tokio::test]
async fn concurrent_waits_share_one_connection_keep_reads_available_and_stop_after_last_cancel() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    fake.push(json!([status("connected")]));
    let keep = spawn(&manager, json!({"conversation_id":CHANNEL}));
    fake.until(|s| s.takes >= 2).await;
    let chat = spawn(&manager, json!({"conversation_id":CHAT}));
    tokio::task::yield_now().await;
    assert_eq!(manager.status()["listening"], true);
    let history = manager.read(page()).await.unwrap();
    assert_eq!(history["messages"].as_array().unwrap().len(), 2);
    assert!(!chat.is_finished());
    assert_eq!(fake.0.lock().unwrap().idle.last(), Some(&false));
    fake.push(json!([
        change("new_message", OTHER, "forbidden", "1"),
        change("new_message", CHAT, "m", "2")
    ]));
    let event = chat.await.unwrap().unwrap();
    assert_eq!(event["event"]["message_id"], "m");
    assert_eq!(event["event"]["refresh"], "get_message");
    assert_eq!(event["resync_required"], false);
    assert_eq!(event["resync_reasons"], json!([]));
    assert!(!event.to_string().contains("forbidden"));
    assert!(!keep.is_finished());
    assert_eq!(fake.0.lock().unwrap().stops, 0);
    keep.abort();
    assert!(keep.await.unwrap_err().is_cancelled());
    fake.until(|s| s.stops == 1 && s.idle.last() == Some(&true))
        .await;
    let script = fake.0.lock().unwrap();
    assert_eq!(script.starts, 1);
    assert_eq!(script.stops, 1);
    assert_eq!(manager.status()["listening"], false);
}

#[tokio::test]
async fn shared_cursor_replays_distinct_changes_and_recovers_from_loss() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    grant(&manager, ActivityAccess::Scoped).await;
    let first = change("new_message", CHANNEL, "reply", "1");
    fake.push(json!([status("connected")]));
    let keep = spawn(&manager, json!({"conversation_id":CHAT}));
    fake.until(|s| s.takes >= 2).await;
    let waiter = spawn(&manager, json!({"conversation_id":CHANNEL}));
    tokio::task::yield_now().await;
    fake.push(json!([
        first.clone(),
        first,
        change("message_updated", CHANNEL, "reply", "2"),
        change("reaction_changed", CHANNEL, "reply", "3"),
        change("message_deleted", CHANNEL, "reply", "4"),
        activity(OTHER),
        activity(CHANNEL)
    ]));
    let mut result = waiter.await.unwrap().unwrap();
    assert_eq!(result["event"]["kind"], "new_message");
    for kind in [
        "message_updated",
        "reaction_changed",
        "message_deleted",
        "activity",
    ] {
        result = manager
            .wait(wait(
                json!({"conversation_id":CHANNEL,"cursor":result["next_cursor"]}),
            ))
            .await
            .unwrap();
        assert_eq!(result["event"]["kind"], kind);
        assert_eq!(result["event"]["thread_root_id"], "post");
        assert_eq!(result["event"]["message_id"], "reply");
        assert_eq!(result["resync_required"], false);
    }
    assert_eq!(result["event"]["notification_id"], "notice");
    let last = spawn(
        &manager,
        json!({"conversation_id":CHANNEL,"cursor":result["next_cursor"]}),
    );
    let before = fake.0.lock().unwrap().takes;
    fake.push(json!([status("message_loss")]));
    fake.until(|s| s.takes > before + 1).await;
    assert!(!last.is_finished());
    fake.push(json!([change("new_message", CHANNEL, "later", "5")]));
    let resumed = last.await.unwrap().unwrap();
    assert_eq!(resumed["resync_required"], true);
    assert_eq!(resumed["resync_reasons"], json!(["service_message_loss"]));
    assert_eq!(resumed["event"]["message_id"], "later");
    assert!(
        resumed["refresh"]
            .as_array()
            .unwrap()
            .contains(&json!("get_thread"))
    );
    keep.abort();
    let _ = keep.await;
    fake.until(|s| s.stops == 1).await;
}

#[tokio::test(start_paused = true)]
async fn fresh_wait_reports_loss_on_timeout_and_alongside_a_permitted_event() {
    const NOTES: &str = "48:notes";
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.manager(&dir);
    manager
        .owner(login(), CancellationToken::new())
        .await
        .unwrap();
    menu::edit(
        &manager,
        crate::PermissionChange {
            chats: Some(Access::Selected([NOTES.to_owned()].into())),
            ..Default::default()
        },
    );
    menu::edit(
        &manager,
        crate::PermissionChange {
            channels: Some(Access::None),
            ..Default::default()
        },
    );
    menu::edit(
        &manager,
        crate::PermissionChange {
            activity: Some(ActivityAccess::Scoped),
            ..Default::default()
        },
    );
    let request = || wait(json!({"conversation_id":NOTES,"timeout_seconds":1}));

    fake.push(json!([
        {"channel":"status","kind":"message_loss","detail":"service_loss_before_ready"},
        status("connected"),
        change("new_message", OTHER, "forbidden", "1")
    ]));
    let timeout = manager.wait(request()).await.unwrap();
    assert_eq!(timeout["timed_out"], true);
    assert_eq!(
        timeout["resync_reasons"],
        json!(["service_loss_before_ready"])
    );
    assert!(timeout["event"].is_null());
    assert_eq!(manager.status()["listening"], false);

    fake.push(json!([
        status("connected"),
        {"channel":"status","kind":"message_loss","detail":"private service tag"},
        change("new_message", NOTES, "note", "2")
    ]));
    let delivered = manager.wait(request()).await.unwrap();
    assert_eq!(delivered["timed_out"], false);
    assert_eq!(delivered["resync_reasons"], json!(["service_message_loss"]));
    assert!(!delivered.to_string().contains("private"));
    assert_eq!(delivered["event"]["message_id"], "note");
    assert_eq!(delivered["event"]["refresh"], "get_message");
    assert_eq!(fake.0.lock().unwrap().stops, 2);

    for result in [timeout, delivered] {
        assert_eq!(result["resync_required"], true);
        assert_eq!(result["partial"], true);
        assert_eq!(
            result["refresh"],
            json!(["list_chats", "read_messages", "list_notifications"])
        );
    }
}

#[tokio::test(start_paused = true)]
async fn timeout_ends_observation_and_a_prior_cursor_warns_without_ending_the_new_wait() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    fake.push(json!([
        status("connected"),
        activity(CHAT),
        change("new_message", OTHER, "private", "2")
    ]));
    let first = manager
        .wait(wait(json!({"timeout_seconds":1})))
        .await
        .unwrap();
    assert_eq!(first["timed_out"], true);
    assert_eq!(first["resync_required"], false);
    assert_eq!(fake.0.lock().unwrap().stops, 1);
    let now = tokio::time::Instant::now();
    fake.push(json!([status("connected")]));
    let second = manager
        .wait(wait(
            json!({"cursor":first["next_cursor"],"timeout_seconds":1}),
        ))
        .await
        .unwrap();
    assert!(now.elapsed() >= Duration::from_secs(1));
    assert_ne!(first["next_cursor"], second["next_cursor"]);
    assert_eq!(second["warnings"], json!(["resync_required"]));
    assert_eq!(second["resync_reasons"], json!(["cursor_unavailable"]));
    assert!(second["event"].is_null());
    assert_eq!(fake.0.lock().unwrap().stops, 2);
}

#[tokio::test]
async fn revoked_permissions_and_shutdown_both_release_the_listener() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    fake.push(json!([status("connected")]));
    let old = spawn(&manager, json!({"conversation_id":CHAT}));
    fake.until(|s| s.takes >= 2).await;
    grant(&manager, ActivityAccess::Scoped).await;
    assert!(!old.is_finished());
    manager
        .menu_permissions(crate::PermissionChange {
            revision: Some(
                manager
                    .menu_permissions(Default::default())
                    .unwrap()
                    .revision,
            ),
            chats: Some(Access::None),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(old.await.unwrap(), Err(Failure::AccessDenied));
    fake.until(|s| s.stops == 1).await;
    fake.push(json!([status("connected")]));
    let next = spawn(&manager, json!({}));
    fake.until(|s| s.starts == 2).await;
    manager.shutdown().await.unwrap();
    assert_eq!(next.await.unwrap(), Err(Failure::AccessDenied));
    let script = fake.0.lock().unwrap();
    assert_eq!((script.stops, script.stopped), (2, 1));
}

#[tokio::test]
async fn denied_realtime_never_disables_on_demand_reads() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    let calls = fake.calls();
    assert_eq!(
        manager.wait(wait(json!({"conversation_id":OTHER}))).await,
        Err(Failure::AccessDenied)
    );
    assert_eq!(fake.calls(), calls);
    fake.push(
        json!([{"channel":"status","kind":"error","detail":"synthetic private service error"}]),
    );
    assert_eq!(
        manager.wait(wait(json!({}))).await,
        Err(Failure::CapabilityUnavailable)
    );
    let result = manager.read(page()).await.unwrap();
    assert_eq!(result["messages"].as_array().unwrap().len(), 2);
    assert_eq!(fake.0.lock().unwrap().stops, 1);
}

#[tokio::test]
async fn identity_switch_while_listening_withholds_the_entire_event() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    fake.push(json!([status("connected")]));
    let request = spawn(&manager, json!({}));
    fake.until(|s| s.takes >= 2).await;
    fake.0.lock().unwrap().changed_user = true;
    fake.push(json!([change("new_message", CHAT, "secret", "1")]));
    assert_eq!(request.await.unwrap(), Err(Failure::IdentityMismatch));
    assert_eq!(manager.permissions(), (false, false, false));
}

#[tokio::test]
async fn account_change_during_an_unrelated_read_cancels_the_listener() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    fake.push(json!([status("connected")]));
    let request = spawn(&manager, json!({}));
    fake.until(|s| s.takes >= 2).await;
    fake.0.lock().unwrap().changed_tenant = true;
    assert_eq!(manager.read(page()).await, Err(Failure::IdentityMismatch));
    assert_eq!(request.await.unwrap(), Err(Failure::IdentityMismatch));
    assert_eq!(manager.status()["listening"], false);
    assert_eq!(fake.0.lock().unwrap().stops, 1);
}

#[tokio::test]
async fn protocol_cancellation_and_eof_close_the_final_listener() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

    async fn send(stream: &mut BufReader<DuplexStream>, body: Value) {
        stream
            .get_mut()
            .write_all(format!("{body}\n").as_bytes())
            .await
            .unwrap();
    }

    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    let (client, server) = tokio::io::duplex(128 * 1024);
    let mut pipe = BufReader::new(client);
    let (input, output) = tokio::io::split(server);
    let owner = manager.clone();
    let task = tokio::spawn(async move {
        crate::tools::LiveTools::run(owner.clone(), input, output)
            .await
            .unwrap();
        owner.shutdown().await.unwrap();
    });
    send(&mut pipe,json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"synthetic","version":"1"}}})).await;
    let mut reply = String::new();
    tokio::time::timeout(Duration::from_secs(3), pipe.read_line(&mut reply))
        .await
        .unwrap()
        .unwrap();
    assert!(
        serde_json::from_str::<Value>(&reply).unwrap()["result"]["capabilities"]["tools"]
            .is_object()
    );
    send(
        &mut pipe,
        json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
    )
    .await;
    let call = |id: u64| {
        json!({"jsonrpc":"2.0","id":id,"method":"tools/call",
        "params":{"name":"wait_for_event","arguments":{"timeout_seconds":120}}})
    };
    fake.push(json!([status("connected")]));
    send(&mut pipe, call(2)).await;
    fake.until(|s| s.takes >= 2).await;
    send(
        &mut pipe,
        json!({"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":2}}),
    )
    .await;
    fake.until(|s| s.stops == 1).await;
    fake.push(json!([status("connected")]));
    send(&mut pipe, call(3)).await;
    fake.until(|s| s.starts == 2).await;
    drop(pipe);
    tokio::time::timeout(Duration::from_secs(3), task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(fake.0.lock().unwrap().stops, 2);
    assert_eq!(manager.status()["listening"], false);
}

#[tokio::test(start_paused = true)]
async fn timeout_while_reconnecting_reports_a_gap() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    fake.push(json!([status("connected"), status("disconnected")]));
    let data = manager
        .wait(wait(json!({"timeout_seconds": 1})))
        .await
        .unwrap();
    assert_eq!(data["timed_out"], true);
    assert_eq!(data["resync_required"], true);
    assert_eq!(data["resync_reasons"], json!(["disconnected"]));
    assert!(data["event"].is_null());
    assert_eq!(fake.0.lock().unwrap().stops, 1);
}

#[tokio::test(start_paused = true)]
async fn invalid_payload_and_browser_overflow_only_return_fixed_reasons() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    fake.push(json!([
        status("connected"),
        {"channel":"status","kind":"message_loss","detail":"observer_overflow"},
        {"channel":"private","data":"never cross the boundary"},
        change("new_message", CHAT, "later", "3")
    ]));
    let result = manager
        .wait(wait(json!({"timeout_seconds":1})))
        .await
        .unwrap();
    assert_eq!(
        result["resync_reasons"],
        json!(["observer_overflow", "decode_error"])
    );
    assert_eq!(result["event"]["message_id"], "later");
    assert!(!result.to_string().contains("private"));
    assert!(!result.to_string().contains("never cross"));
}

#[tokio::test]
async fn deletion_suppresses_cached_and_lagging_message_bodies() {
    use crate::requests::Mode;
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    manager.read(page()).await.unwrap();
    let cached = super::history::search(Mode::Cache, "First");
    let hits = manager.read(cached.clone()).await.unwrap();
    assert_eq!(hits["hits"][0]["message_id"], "m1");
    fake.push(json!([
        status("connected"),
        change("message_deleted", CHAT, "m1", "12")
    ]));
    let data = manager
        .wait(wait(
            json!({"conversation_id":CHAT,"kinds":["message_deleted"]}),
        ))
        .await
        .unwrap();
    assert_eq!(data["event"]["message_id"], "m1");
    let hits = manager.read(cached).await.unwrap();
    assert_eq!(hits["hits"], json!([]));
    let lagging = manager.read(page()).await.unwrap();
    assert_eq!(lagging["messages"].as_array().unwrap().len(), 1);
    assert_eq!(lagging["messages"][0]["message_id"], "m2");
    assert!(!lagging.to_string().contains("First"));
}

#[tokio::test]
async fn observer_outage_keeps_the_browser_but_loss_of_the_tab_ends_the_session() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    for (status, code) in [(503, Failure::Offline), (429, Failure::RateLimited)] {
        fake.push(json!([{"channel":"status","kind":"error","detail":format!("registrar_http_{status}")}]));
        let error = manager.call_wait(wait(json!({}))).await.unwrap_err();
        assert_eq!(error.code, code);
        assert!(!error.session_lost);
        assert_eq!(manager.status()["state"], "degraded");
        assert_eq!(fake.0.lock().unwrap().stopped, 0);
    }
    fake.push(Value::Null);
    let error = manager.call_wait(wait(json!({}))).await.unwrap_err();
    assert_eq!(error.code, Failure::BrowserTabUnavailable);
    assert!(error.session_lost);
    assert_eq!(manager.status()["state"], "offline");
    assert_eq!(fake.0.lock().unwrap().stopped, 1);
}

#[tokio::test]
async fn broad_wait_never_gains_new_or_restored_destinations() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    fake.push(json!([status("connected")]));
    let original = spawn(&manager, json!({}));
    fake.until(|s| s.takes >= 2).await;
    super::menu::narrow_restore_expand(&manager);
    let fresh = spawn(&manager, json!({"conversation_id":OTHER}));
    tokio::task::yield_now().await;
    fake.push(json!([
        change("new_message", CHANNEL, "revoked", "1"),
        change("new_message", OTHER, "new", "2"),
        change("new_message", CHAT, "ok", "3")
    ]));
    let event = original.await.unwrap().unwrap();
    assert_eq!(event["event"]["message_id"], "ok");
    assert!(!event.to_string().contains(CHANNEL));
    assert!(!event.to_string().contains(OTHER));
    assert_eq!(fresh.await.unwrap().unwrap()["event"]["message_id"], "new");
}
