//! Exercise the client and owner contracts together against an isolated profile.
use super::client::{answer, call, connect, http_clients, start_call};
use super::*;
use crate::control::{forward, owner_request, probe};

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
    assert!(manager.settings().review_exceptions.is_empty());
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
        let owner = tokio::spawn(crate::control::serve(manager.clone()));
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
        assert!(manager.settings().review_exceptions.is_empty());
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
    let original = manager.settings();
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
    assert_eq!(
        manager.settings().review_exceptions,
        original.review_exceptions
    );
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
    assert!(manager.settings().review_exceptions.is_empty());
}

#[tokio::test]
async fn loss_stops_waits_expires_consent_and_cursors_and_keeps_receipts() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    fake.service(|s| s.messages.insert("m2".into(), raw("m2", "Second")));
    let owner = tokio::spawn(crate::control::serve(manager.clone()));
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
    assert!(!manager.settings().review_exceptions.is_empty());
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
        feedback: None,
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

#[tokio::test]
async fn menu_sees_a_client_rechecking_an_already_verified_session() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    let owner = tokio::spawn(crate::control::serve(manager.clone()));
    let client = connect(&manager).await;
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    fail(&fake, "/me?", 503);
    let read = start_call(&client, "get_me", json!({})).await;
    fake.until(|script| script.hold_identity.is_none()).await;
    let checking = json!(probe(&manager.profile).await.unwrap());
    assert_eq!(checking["verified"], true);
    assert_eq!(checking["resuming"], true);
    hold.notify_one();
    assert_eq!(answer(read).await["code"], "offline");
    let failed = json!(probe(&manager.profile).await.unwrap());
    assert_eq!(failed["last_error"], "offline");
    assert!(failed.get("resuming").is_none());
    owner.abort();
}

#[tokio::test]
async fn menu_does_not_repeat_a_clients_silent_resume() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = saved(&fake, &dir).await;
    let owner = tokio::spawn(crate::control::serve(manager.clone()));
    let client = connect(&manager).await;
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    let read = start_call(&client, "list_chats", json!({})).await;
    fake.until(|script| script.hold_identity.is_none()).await;
    let snapshot = json!(probe(&manager.profile).await.unwrap());
    assert_eq!(snapshot["resuming"], true);
    assert_eq!(
        call(&client, "session_status", json!({})).await["state"],
        "unverified"
    );
    // A stale menu snapshot must not turn a skipped retry into a reported
    // success or queue a second verification behind the client.
    let skipped = tokio::time::timeout(
        Duration::from_secs(2),
        forward(&manager.profile, OwnerCommand::Resume),
    )
    .await
    .unwrap();
    assert_eq!(skipped, Err(Failure::LoginInProgress));
    hold.notify_one();
    assert!(answer(read).await["chats"].is_array());
    let calls = fake.calls();
    forward(&manager.profile, OwnerCommand::Resume)
        .await
        .unwrap();
    assert_eq!(fake.calls(), calls);
    let ready = json!(probe(&manager.profile).await.unwrap());
    assert_eq!(ready["verified"], true);
    assert!(ready.get("resuming").is_none());
    owner.abort();
}

#[tokio::test]
async fn get_me_shares_the_menus_silent_resume() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = saved(&fake, &dir).await;
    let owner = tokio::spawn(crate::control::serve(manager.clone()));
    let client = connect(&manager).await;
    for disconnect in [false, true] {
        let hold = Arc::new(Notify::new());
        fake.0.lock().unwrap().hold_identity = Some(hold.clone());
        fail(&fake, "/me?", 503);
        let before = fake.calls();
        let client_call = async {
            fake.until(|script| script.hold_identity.is_none()).await;
            let read = start_call(&client, "get_me", json!({})).await;
            manager.wait_for_reads(2).await;
            if disconnect {
                manager.disconnect_clients();
            }
            hold.notify_one();
            answer(read).await
        };
        let (menu, response) =
            tokio::join!(forward(&manager.profile, OwnerCommand::Resume), client_call);
        assert_eq!(menu, Err(Failure::Offline));
        if disconnect {
            assert_eq!(response["code"], "access_denied");
        } else {
            assert_eq!(response, json!({"code":"offline","session_lost":true}));
        }
        assert_eq!(fake.calls(), before + 1);
    }
    owner.abort();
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
async fn disconnect_during_listener_verification_keeps_the_result_without_registering() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    let client = connect(&manager).await;
    let hold = Arc::new(Notify::new());
    {
        let mut script = fake.0.lock().unwrap();
        script.hold_identity = Some(hold.clone());
        script.changed_tenant = true;
    }
    let wait = start_call(&client, "wait_for_event", json!({"conversation_id":CHAT})).await;
    fake.until(|script| script.hold_identity.is_none()).await;
    manager.disconnect_clients();
    hold.notify_one();
    assert!(answer(wait).await.get("code").is_some());
    assert_eq!(
        call(&client, "session_status", json!({})).await["state"],
        "identity_mismatch"
    );
    assert!(manager.menu_permissions(Default::default()).is_err());
    assert_eq!(fake.0.lock().unwrap().starts, 0);
}

#[tokio::test]
async fn disconnect_during_operation_lookup_parks_the_tab_without_replaying_work() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    let item = pending(&manager).await;
    let client = connect(&manager).await;
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    let args = json!({"operation_id":item["operation_id"]});
    let read = start_call(&client, "get_operation", args.clone()).await;
    fake.until(|script| script.hold_identity.is_none()).await;
    manager.disconnect_clients();
    assert_eq!(answer(read).await["code"], "access_denied");
    hold.notify_one();
    fake.until(|script| script.idle.last() == Some(&true)).await;
    assert_eq!(
        call(&client, "get_operation", args).await["state"],
        "expired"
    );
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn disconnect_cancels_the_optional_delivery_lookup_before_parking() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], true).await;
    fake.service(|s| {
        s.lose_reply = true;
        s.hide_delivery = true;
    });
    let client = connect(&manager).await;
    let args = json!({"conversation_id":CHAT,"text":"send once","idempotency_key":"once"});
    let item = call(&client, "write_message", args.clone()).await;
    assert_eq!(item["state"], "unknown");
    fake.service(|s| s.hide_delivery = false);
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_message = Some(hold.clone());
    let lookup = json!({"operation_id":item["operation_id"]});
    let read = start_call(&client, "get_operation", lookup.clone()).await;
    fake.until(|script| script.hold_message.is_none()).await;
    manager.disconnect_clients();
    assert_eq!(answer(read).await["code"], "access_denied");
    fake.until(|script| script.idle.last() == Some(&true)).await;
    hold.notify_one();
    assert_eq!(
        call(&client, "write_message", args).await["state"],
        "unknown"
    );
    assert_eq!(
        call(&client, "get_operation", lookup).await["state"],
        "succeeded"
    );
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test]
async fn stop_with_the_delivery_response_does_not_start_another_identity_check() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], true).await;
    fake.service(|s| {
        s.lose_reply = true;
        s.hide_delivery = true;
    });
    let client = connect(&manager).await;
    let args = json!({"conversation_id":CHAT,"text":"send once","idempotency_key":"race"});
    let item = call(&client, "write_message", args).await;
    assert_eq!(item["state"], "unknown");
    let checks = || {
        fake.0
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|url| url.contains("/me?"))
            .count()
    };
    let before = checks();
    // Both the response and Stop are ready when the reader wakes up.
    let owner = manager.clone();
    fake.0.lock().unwrap().after_message = Some(Box::new(move || owner.disconnect_clients()));
    let lookup = json!({"operation_id":item["operation_id"]});
    assert_eq!(
        call(&client, "get_operation", lookup).await["code"],
        "access_denied"
    );
    fake.until(|script| script.idle.last() == Some(&true)).await;
    assert_eq!(checks(), before + 1);
    assert_eq!(fake.sent().len(), 1);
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
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = saved(&fake, &dir).await;
    let (one, two, task) = http_clients(&manager).await;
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

#[tokio::test(start_paused = true)]
async fn disconnect_preserves_a_sign_in_challenge_during_the_final_check_after_resume() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = saved(&fake, &dir).await;
    let client = connect(&manager).await;
    let messages = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_message = Some(messages.clone());
    let read = start_call(&client, "read_messages", json!({"conversation_id":CHAT})).await;
    fake.until(|script| script.hold_message.is_none()).await;
    let check = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(check.clone());
    for _ in 0..2 {
        fail(&fake, "/me?", 401);
    }
    messages.notify_one();
    fake.until(|script| script.hold_identity.is_none()).await;
    manager.disconnect_clients();
    assert_eq!(answer(read).await["code"], "access_denied");
    check.notify_one();
    // Allow the session's bounded refresh after the first 401 on the test clock.
    tokio::time::timeout(Duration::from_secs(15), async {
        while call(&client, "session_status", json!({})).await["state"] == "ready" {
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        call(&client, "session_status", json!({})).await["state"],
        "login_required"
    );
    assert!(manager.menu_permissions(Default::default()).is_err());
}

#[tokio::test]
async fn last_cancelled_read_parks_the_tab_without_fetching_the_page() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    let client = connect(&manager).await;
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    let read = start_call(&client, "read_messages", json!({"conversation_id":CHAT})).await;
    fake.until(|script| script.hold_identity.is_none()).await;
    manager.disconnect_clients();
    assert_eq!(answer(read).await["code"], "access_denied");
    hold.notify_one();
    fake.until(|script| script.idle.last() == Some(&true)).await;
    assert_eq!(
        call(&client, "session_status", json!({})).await["state"],
        "ready"
    );
    let script = fake.0.lock().unwrap();
    assert_eq!(script.idle, [true, false, true]);
    assert_eq!(script.pages(), 0);
}

#[tokio::test]
async fn disconnect_during_freeze_wakes_the_retained_tab_on_the_next_read() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    fake.0.lock().unwrap().hold_freeze = Some(Arc::new(Notify::new()));
    let disconnect = async {
        fake.until(|script| script.hold_freeze.is_none()).await;
        manager.disconnect_clients();
    };
    let (result, ()) = tokio::join!(manager.read(Read::Me), disconnect);
    assert_eq!(result, Err(Failure::AccessDenied));
    tokio::time::timeout(Duration::from_secs(2), manager.read(Read::Me))
        .await
        .expect("an interrupted freeze must release the tab")
        .unwrap();
    let script = fake.0.lock().unwrap();
    assert_eq!(script.idle, [true, false, true, false, true]);
    assert_eq!(script.launches, [true]);
}

#[tokio::test]
async fn disconnect_during_operation_freeze_releases_the_tab_for_the_next_client() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    let item = pending(&manager).await;
    let client = connect(&manager).await;
    fake.0.lock().unwrap().hold_freeze = Some(Arc::new(Notify::new()));
    let args = json!({"operation_id":item["operation_id"]});
    let read = start_call(&client, "get_operation", args).await;
    fake.until(|script| script.hold_freeze.is_none()).await;
    manager.disconnect_clients();
    assert_eq!(answer(read).await["code"], "access_denied");
    let next = connect(&manager).await;
    let me = tokio::time::timeout(Duration::from_secs(2), call(&next, "get_me", json!({})))
        .await
        .expect("an interrupted freeze must release the tab");
    assert_eq!(me["user_id"], "user-a");
    assert_eq!(fake.0.lock().unwrap().launches, [true]);
}

#[tokio::test]
async fn stop_after_approval_finishes_only_the_in_flight_identity_check() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    pending(&manager).await;
    let preview = manager.review().unwrap().unwrap();
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    let stop = async {
        fake.until(|script| script.hold_identity.is_none()).await;
        manager.disconnect_clients();
        let before = fake.0.lock().unwrap().calls.len();
        hold.notify_one();
        before
    };
    let (result, before) = tokio::join!(decide(&manager, &preview, true), stop);
    assert!(result.is_err());
    assert!(fake.sent().is_empty());
    assert!(manager.menu_permissions(Default::default()).is_ok());
    let script = fake.0.lock().unwrap();
    // The pending /me still needs its organization check. No inspection or
    // second verification should run for an expired proposal.
    let remaining = &script.calls[before..];
    assert_eq!(remaining.len(), 1, "{remaining:?}");
    assert!(remaining[0].ends_with("/users/tenants"));
    assert_eq!(script.idle.last(), Some(&true));
}

#[tokio::test]
async fn disconnect_during_write_recheck_cannot_hide_verification_failure() {
    for failure in [
        Failure::IdentityMismatch,
        Failure::AccessDenied,
        Failure::Offline,
        Failure::BrowserClosed,
    ] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let manager = fake.writable(&dir).await;
        pending(&manager).await;
        let preview = manager.review().unwrap().unwrap();
        let hold = Arc::new(Notify::new());
        if failure == Failure::BrowserClosed {
            fake.0.lock().unwrap().hold_freeze = Some(hold.clone());
        } else {
            fake.0.lock().unwrap().hold_identity = Some(hold.clone());
            if failure == Failure::IdentityMismatch {
                fake.0.lock().unwrap().changed_tenant = true;
            } else if failure == Failure::AccessDenied {
                fail(&fake, "/me?", 403);
            } else {
                fail(&fake, "/me?", 503);
            }
        }
        let disconnect = async {
            fake.until(|script| script.hold_identity.is_none() && script.hold_freeze.is_none())
                .await;
            fake.0.lock().unwrap().closed = failure == Failure::BrowserClosed;
            manager.disconnect_clients();
            hold.notify_one();
        };
        let (result, ()) = tokio::join!(decide(&manager, &preview, true), disconnect);
        assert_eq!(result, Err(failure));
        assert!(manager.menu_permissions(Default::default()).is_err());
        if failure == Failure::IdentityMismatch {
            assert_eq!(manager.status()["state"], "identity_mismatch");
            assert!(manager.profile.load().unwrap().mismatch);
        } else {
            assert_eq!(manager.status()["state"], "offline");
        }
        assert_eq!(
            fake.sent().len(),
            usize::from(failure == Failure::BrowserClosed)
        );
    }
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
