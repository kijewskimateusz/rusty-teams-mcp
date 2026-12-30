use super::client::{answer, call, connect, http_clients, start_call};
use super::*;
use crate::PermissionChange;

#[tokio::test(start_paused = true)]
async fn stalled_verification_at_review_expiry_only_times_out_the_lookup() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let client = connect(&server).await;
    let pending = server.submit(write("unsent", "Review")).await.unwrap();
    let id = &pending["operation_id"];
    tokio::time::advance(Duration::from_secs(298)).await;
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    let start = tokio::time::Instant::now();
    let result = call(
        &client,
        "get_operation",
        json!({"operation_id":id,"wait_seconds":30}),
    )
    .await;
    assert_eq!(start.elapsed(), Duration::from_secs(2));
    assert_eq!(
        result,
        json!({"code":"request_timeout","reason":"wait_timeout","session_lost":false})
    );
    hold.notify_one();
    assert_eq!(
        call(&client, "get_operation", json!({"operation_id":id})).await["state"],
        "expired"
    );
    assert!(fake.sent().is_empty());
}

#[tokio::test(start_paused = true)]
async fn stalled_verification_of_unsent_reactions_ends_sixty_seconds_after_rejection_or_expiry() {
    for state in ["rejected", "expired"] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let server = fake.writable(&dir).await;
        grant(&server, Some(CHAT), &[React], false).await;
        let client = connect(&server).await;
        let pending = call(
            &client,
            "add_reaction",
            json!({
                "conversation_id": CHAT,"message_id":"m1","emoji":"👍","idempotency_key":"reaction"
            }),
        )
        .await;
        let id = &pending["operation_id"];
        assert!(id.is_string());
        if state == "rejected" {
            tokio::time::advance(Duration::from_secs(17)).await;
            let preview = server.review().unwrap().unwrap();
            decide(&server, &preview, false).await.unwrap();
            tokio::time::advance(Duration::from_secs(59)).await;
        } else {
            // The first lookup can be much later than the review deadline.
            tokio::time::advance(Duration::from_secs(359)).await;
        }
        let hold = Arc::new(Notify::new());
        fake.0.lock().unwrap().hold_identity = Some(hold.clone());
        let start = tokio::time::Instant::now();
        let wait = json!({"operation_id":id,"wait_seconds":2});
        let result = call(&client, "get_operation", wait.clone()).await;
        assert_eq!(
            result,
            json!({"code":"request_timeout","reason":"confirmation_timeout","session_lost":false}),
            "{state}"
        );
        assert_eq!(start.elapsed(), Duration::from_secs(1));
        hold.notify_one();
        assert_eq!(call(&client, "get_operation", wait).await, result);
        let receipt = call(&client, "get_operation", json!({"operation_id":id})).await;
        assert_eq!(receipt["state"], state);
        assert_eq!(receipt["operation_id"], *id);
        assert!(fake.sent().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn explicit_and_default_review_share_the_same_decision_and_start_deadlines() {
    for explicit in [false, true] {
        for delay in [1, 30] {
            check_review_deadline(explicit, delay).await;
        }
    }
}

async fn check_review_deadline(explicit: bool, delay: u64) {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Send], explicit).await;
    let client = connect(&server).await;
    let mut arguments =
        json!({"conversation_id":CHAT,"text":"Review","idempotency_key":"last-second"});
    if explicit {
        arguments["require_approval"] = json!(true);
    }
    let pending = call(&client, "write_message", arguments.clone()).await;
    assert_eq!(pending["state"], "pending_review");
    let preview = server.review().unwrap().unwrap();
    let mut unanswered = arguments.clone();
    unanswered["idempotency_key"] = json!("unanswered");
    let other = call(&client, "write_message", unanswered.clone()).await;
    assert_eq!(other["state"], "pending_review");
    tokio::time::advance(Duration::from_secs(299)).await;
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    let busy = tokio::spawn({
        let server = server.clone();
        async move { server.read(Read::Me).await }
    });
    fake.until(|script| script.hold_identity.is_none()).await;
    let decision = decide(&server, &preview, true);
    tokio::pin!(decision);
    assert!(futures_util::poll!(&mut decision).is_pending());
    if explicit {
        skip(&server, false);
        skip(&server, true);
    }
    // Keep individual browser requests below their own 30-second timeout.
    let freeze = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_freeze = Some(freeze.clone());
    tokio::time::advance(Duration::from_secs(delay / 2)).await;
    hold.notify_one();
    fake.until(|script| script.hold_freeze.is_none()).await;
    tokio::time::advance(Duration::from_secs(delay - delay / 2)).await;
    freeze.notify_one();
    busy.await.unwrap().unwrap();
    let result = decision.await;
    let approved = call(&client, "write_message", arguments).await;
    assert_eq!(approved["operation_id"], pending["operation_id"]);
    if delay == 1 {
        assert_eq!(result.unwrap()["state"], "succeeded");
        assert_eq!(approved["state"], "succeeded");
        assert_eq!(fake.sent().len(), 1);
    } else {
        assert_eq!(result, Err(Failure::ReviewExpired));
        assert_eq!(approved["error"], "dispatch_expired");
        assert!(fake.sent().is_empty());
    }
    let expired = call(&client, "write_message", unanswered).await;
    assert_eq!(expired["operation_id"], other["operation_id"]);
    assert_eq!(expired["state"], "expired");
    assert_eq!(expired["error"], "review_expired");
    assert!(server.review().unwrap().is_none());
}

#[tokio::test(start_paused = true)]
async fn last_second_approval_has_thirty_seconds_to_start_behind_another_write() {
    for delay in [4, 30] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let server = fake.writable(&dir).await;
        grant(&server, Some(CHAT), &[Send], false).await;
        server.submit(write("first", "Busy")).await.unwrap();
        let pending = server.submit(write("last-second", "Review")).await.unwrap();
        let first = server.review().unwrap().unwrap();
        let id = pending["operation_id"].as_str().unwrap();
        let second = server.preview(id).unwrap().unwrap();
        tokio::time::advance(Duration::from_secs(299)).await;
        let hold = Arc::new(Notify::new());
        fake.0.lock().unwrap().hold_send = Some(hold.clone());
        let busy = tokio::spawn({
            let server = server.clone();
            async move { decide(&server, &first, true).await }
        });
        fake.until(|script| script.hold_send.is_none()).await;
        let decision = decide(&server, &second, true);
        tokio::pin!(decision);
        assert!(futures_util::poll!(&mut decision).is_pending());
        tokio::time::advance(Duration::from_secs(delay)).await;
        hold.notify_one();
        assert_eq!(busy.await.unwrap().unwrap()["state"], "succeeded");
        let result = decision.await;
        let retry = server.submit(write("last-second", "Review")).await.unwrap();
        assert_eq!(retry["operation_id"], id);
        if delay == 4 {
            assert_eq!(result.unwrap()["state"], "succeeded");
            assert_eq!(retry["state"], "succeeded");
            assert_eq!(fake.sent().len(), 2);
        } else {
            assert_eq!(result, Err(Failure::ReviewExpired));
            assert_eq!(retry["state"], "expired");
            assert_eq!(retry["error"], "dispatch_expired");
            assert_eq!(fake.sent().len(), 1);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_late_client_gets_no_new_wait_after_a_reaction_started_sixty_seconds_ago() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[React], false).await;
    let first = connect(&server).await;
    let pending = call(
        &first,
        "add_reaction",
        json!({
            "conversation_id":CHAT,"message_id":"m1","emoji":"👍","idempotency_key":"early"
        }),
    )
    .await;
    let preview = server.review().unwrap().unwrap();
    tokio::time::advance(Duration::from_secs(10)).await;
    decide(&server, &preview, true).await.unwrap();
    tokio::time::advance(Duration::from_secs(60)).await;
    let client = connect(&server).await;
    let id = &pending["operation_id"];
    let before = fake.calls();
    let result = call(
        &client,
        "get_operation",
        json!({"operation_id":id,"wait_seconds":30}),
    )
    .await;
    assert_eq!(
        result,
        json!({"code":"request_timeout","reason":"confirmation_timeout","session_lost":false})
    );
    assert_eq!(fake.calls(), before);
    assert_eq!(
        call(&client, "get_operation", json!({"operation_id":id})).await["state"],
        "succeeded"
    );
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test]
async fn cancelling_one_http_wait_does_not_cancel_the_proposal_or_the_other_client() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let (one, two, task) = http_clients(&server).await;
    let args = json!({"conversation_id":CHAT, "text":"Review", "idempotency_key":"two-clients"});
    let pending = call(&one, "write_message", args).await;
    let wait = json!({"operation_id":pending["operation_id"],"wait_seconds":30});
    let cancelled = start_call(&one, "get_operation", wait.clone()).await;
    let other = start_call(&two, "get_operation", wait).await;
    let result = answer(other);
    tokio::pin!(result);
    assert!(
        tokio::time::timeout(Duration::from_millis(100), &mut result)
            .await
            .is_err()
    );
    cancelled.cancel(None).await.unwrap();
    let preview = server.review().unwrap().unwrap();
    assert_eq!(preview["operation_id"], pending["operation_id"]);
    assert!(fake.sent().is_empty());
    decide(&server, &preview, false).await.unwrap();
    let rejected = tokio::time::timeout(Duration::from_secs(3), result)
        .await
        .unwrap();
    assert_eq!(rejected["state"], "rejected");
    assert_eq!(rejected["operation_id"], pending["operation_id"]);
    assert!(fake.sent().is_empty());
    task.abort();
    server.shutdown().await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn timed_lookup_honors_revocation_and_session_loss() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let client = connect(&server).await;
    for lose_session in [false, true] {
        let key = if lose_session { "lost" } else { "revoked" };
        let pending = server.submit(write(key, "Review")).await.unwrap();
        let args = json!({"operation_id":pending["operation_id"], "wait_seconds":30});
        let wait = call(&client, "get_operation", args);
        tokio::pin!(wait);
        assert!(
            tokio::time::timeout(Duration::from_secs(1), &mut wait)
                .await
                .is_err()
        );
        if lose_session {
            fake.0.lock().unwrap().changed_user = true;
            assert_eq!(server.read(Read::Me).await, Err(Failure::IdentityMismatch));
            assert_eq!(
                wait.await,
                json!({"code":"identity_mismatch","session_lost":true})
            );
        } else {
            edit(
                &server,
                PermissionChange {
                    send_chats: Some(Access::None),
                    ..Default::default()
                },
            );
            grant(&server, Some(CHAT), &[Send], false).await;
            assert_eq!(
                wait.await,
                json!({"code":"access_denied","session_lost":false})
            );
        }
    }
    assert!(fake.sent().is_empty());
}

#[tokio::test(start_paused = true)]
async fn waiting_cannot_renew_the_review_or_the_confirmation_period() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let client = connect(&server).await;
    let first = server.submit(write("first", "Expire")).await.unwrap();
    let expired = server.review().unwrap().unwrap();
    tokio::time::advance(Duration::from_secs(298)).await;
    let before = tokio::time::Instant::now();
    let wait = |item: &Value| {
        call(
            &client,
            "get_operation",
            json!({"operation_id":item["operation_id"],"wait_seconds":30}),
        )
    };
    assert_eq!(wait(&first).await["state"], "expired");
    assert_eq!(before.elapsed(), Duration::from_secs(2));
    assert_eq!(
        decide(&server, &expired, true).await,
        Err(Failure::ReviewExpired)
    );
    assert!(fake.sent().is_empty());

    let second = server.submit(write("second", "Send once")).await.unwrap();
    let preview = server.review().unwrap().unwrap();
    tokio::time::advance(Duration::from_secs(298)).await;
    let gate = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_send = Some(gate.clone());
    let decision = decide(&server, &preview, true);
    tokio::pin!(decision);
    assert!(futures_util::poll!(&mut decision).is_pending());
    fake.until(|script| script.hold_send.is_none()).await;
    let started = tokio::time::Instant::now();
    let short = json!({"operation_id":second["operation_id"],"wait_seconds":6});
    assert_eq!(
        call(&client, "get_operation", short).await,
        json!({"code":"request_timeout","session_lost":false,"reason":"wait_timeout"})
    );
    assert_eq!(started.elapsed(), Duration::from_secs(6));
    gate.notify_one();
    assert_eq!(decision.await.unwrap()["state"], "succeeded");
    // The send has completed, but the client still needs a verified receipt.
    tokio::time::advance(Duration::from_secs(52)).await;
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    let busy = tokio::spawn({
        let server = server.clone();
        async move { server.read(Read::Me).await }
    });
    fake.until(|script| script.hold_identity.is_none()).await;
    assert_eq!(
        wait(&second).await,
        json!({"code":"request_timeout","session_lost":false,"reason":"confirmation_timeout"})
    );
    assert!((Duration::from_secs(59)..=Duration::from_secs(60)).contains(&started.elapsed()));
    hold.notify_one();
    busy.await.unwrap().unwrap();
    assert_eq!(
        server
            .operation(second["operation_id"].as_str().unwrap())
            .await
            .unwrap()["state"],
        "succeeded"
    );
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn timed_lookup_waits_for_a_change_without_blocking_approval_or_plain_lookups() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let client = connect(&server).await;
    let info = client.peer_info().unwrap();
    let guidance = info.instructions.as_deref().unwrap();
    assert!(guidance.contains("tell the user once"));
    assert!(guidance.contains("Continue dependent work only after succeeded"));
    let pending = call(
        &client,
        "write_message",
        json!({"conversation_id":CHAT,"text":"Review","idempotency_key":"timed"}),
    )
    .await;
    let pending = ordinary_status(pending);
    assert_eq!(pending["next_action"], "wait_for_owner_approval");
    assert!(pending["message_id"].is_null());
    let id = &pending["operation_id"];
    let status = |seconds: u64| {
        call(
            &client,
            "get_operation",
            json!({"operation_id":id, "wait_seconds":seconds}),
        )
    };
    for seconds in [0, 31] {
        assert_eq!(status(seconds).await["code"], "invalid_request");
    }
    let start = tokio::time::Instant::now();
    assert_eq!(status(1).await, pending);
    assert_eq!(start.elapsed(), Duration::from_secs(1));
    let wait = status(30);
    tokio::pin!(wait);
    assert!(
        tokio::time::timeout(Duration::from_secs(2), &mut wait)
            .await
            .is_err()
    );
    assert_eq!(
        call(&client, "get_operation", json!({"operation_id":id})).await,
        pending
    );
    assert!(fake.sent().is_empty());
    let preview = server.review().unwrap().unwrap();
    let (result, decision) = tokio::join!(&mut wait, decide(&server, &preview, true));
    assert_eq!(decision.unwrap()["state"], "succeeded");
    assert!(
        matches!(
            result["state"].as_str(),
            Some("queued" | "executing" | "succeeded")
        ),
        "{result}"
    );
    let confirmed = status(30).await;
    assert_eq!(confirmed["state"], "succeeded");
    assert_eq!(confirmed["operation_id"], *id);
    assert!(start.elapsed() < Duration::from_secs(5));
    let message = call(
        &client,
        "get_message",
        json!({"conversation_id":CHAT,"message_id":confirmed["message_id"]}),
    )
    .await;
    assert_eq!(message["message"]["text"], "Review");
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn automatic_dispatch_expires_while_rechecking_the_account() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], true).await;
    let client = connect(&server).await;
    let args = json!({"conversation_id":CHAT,"text":"Automatic","idempotency_key":"slow"});
    let freeze = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_freeze = Some(freeze.clone());
    let request = start_call(&client, "write_message", args.clone()).await;
    fake.until(|script| script.hold_freeze.is_none()).await;
    tokio::time::advance(Duration::from_secs(29)).await;
    let check = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(check.clone());
    freeze.notify_one();
    fake.until(|script| script.hold_identity.is_none()).await;
    tokio::time::advance(Duration::from_secs(1)).await;
    check.notify_one();
    let expired = answer(request).await;
    assert_eq!(expired["state"], "expired", "{expired}");
    assert_eq!(expired["error"], "dispatch_expired");
    assert_eq!(call(&client, "write_message", args).await, expired);
    assert!(fake.sent().is_empty());
}

#[tokio::test(start_paused = true)]
async fn restoring_review_keeps_the_original_five_minutes_only_for_unsent_automatic_work() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], true).await;
    let freeze = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_freeze = Some(freeze.clone());
    let client = connect(&server).await;
    let args = json!({"conversation_id":CHAT,"text":"Automatic","idempotency_key":"restore"});
    let request = start_call(&client, "write_message", args.clone()).await;
    fake.until(|script| script.hold_freeze.is_none()).await;
    tokio::time::advance(Duration::from_secs(20)).await;
    skip(&server, false);
    let preview = server.review().unwrap().unwrap();
    skip(&server, true);
    tokio::time::advance(Duration::from_secs(40)).await;
    freeze.notify_one();
    let pending = answer(request).await;
    assert_eq!(pending["state"], "pending_review", "{pending}");
    assert_eq!(pending["review_before"], preview["expires"]);
    let time = |key: &str| {
        pending[key]
            .as_str()
            .unwrap()
            .parse::<chrono::DateTime<chrono::Utc>>()
            .unwrap()
    };
    assert_eq!(
        time("review_before") - time("created_at"),
        chrono::Duration::minutes(5)
    );
    assert!(fake.sent().is_empty());

    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_send = Some(hold.clone());
    let decision = decide(&server, &preview, true);
    tokio::pin!(decision);
    assert!(futures_util::poll!(&mut decision).is_pending());
    fake.until(|script| script.hold_send.is_none()).await;
    skip(&server, false);
    assert!(server.review_queue().unwrap().is_empty());
    hold.notify_one();
    assert_eq!(decision.await.unwrap()["state"], "succeeded");
    assert_eq!(
        call(&client, "write_message", args).await["state"],
        "succeeded"
    );
    assert!(server.review_queue().unwrap().is_empty());
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn automatic_upload_returns_its_id_after_sixty_seconds_and_finishes_once() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send, Permission::Upload], true).await;
    let first = connect(&server).await;
    let args = json!({"conversation_id":CHAT,"name":"test.txt","data_base64":"aGVsbG8=",
                      "text":"File","idempotency_key":"slow-upload"});
    let freeze = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_freeze = Some(freeze.clone());
    let request = start_call(&first, "upload_file", args.clone()).await;
    fake.until(|script| script.hold_freeze.is_none()).await;
    tokio::time::advance(Duration::from_secs(10)).await;
    let upload = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_upload = Some(upload.clone());
    let start = tokio::time::Instant::now();
    freeze.notify_one();
    fake.until(|script| script.hold_upload.is_none()).await;
    skip(&server, false);
    assert!(server.review_queue().unwrap().is_empty());
    tokio::time::advance(Duration::from_secs(22)).await;
    let check = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(check.clone());
    upload.notify_one();
    fake.until(|script| script.hold_identity.is_none()).await;
    tokio::time::advance(Duration::from_secs(22)).await;
    let send = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_send = Some(send.clone());
    check.notify_one();
    fake.until(|script| script.hold_send.is_none()).await;
    let other = connect(&server).await;
    let retry = start_call(&other, "upload_file", args.clone()).await;
    let result = tokio::time::timeout(Duration::from_secs(17), answer(request))
        .await
        .expect("the client must stop waiting while the upload continues");
    assert_eq!(start.elapsed(), Duration::from_secs(60));
    let id = result["operation_id"].as_str().unwrap();
    assert_eq!(
        result,
        json!({"operation_id":id,"code":"request_timeout",
                             "reason":"confirmation_timeout","session_lost":false})
    );
    tokio::time::resume();
    let (one, two, listener) = http_clients(&server).await;
    for client in [&one, &two] {
        assert_eq!(
            call(
                client,
                "get_operation",
                json!({"operation_id":id,"wait_seconds":30})
            )
            .await,
            json!({"code":"request_timeout","reason":"confirmation_timeout","session_lost":false})
        );
    }
    send.notify_one();
    let receipt = call(&two, "get_operation", json!({"operation_id":id})).await;
    assert_eq!(receipt["state"], "succeeded", "{receipt}");
    assert_eq!(answer(retry).await, receipt);
    skip(&server, true);
    skip(&server, false);
    assert!(server.review_queue().unwrap().is_empty());
    assert_eq!(call(&one, "upload_file", args).await, receipt);
    listener.abort();
    let writes = fake.sent();
    let methods: Vec<_> = writes
        .iter()
        .map(|request| request["method"].as_str().unwrap())
        .collect();
    assert_eq!(methods, ["POST", "PUT", "POST", "POST"]);
}

#[tokio::test(start_paused = true)]
async fn losing_access_starts_the_confirmation_clock_for_unsent_writes() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let pending = server.submit(write("revoked", "Review")).await.unwrap();
    let id = &pending["operation_id"];
    tokio::time::advance(Duration::from_secs(10)).await;
    edit(
        &server,
        PermissionChange {
            send_chats: Some(Access::None),
            ..Default::default()
        },
    );
    tokio::time::advance(Duration::from_secs(60)).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let client = connect(&server).await;
    assert_eq!(
        call(
            &client,
            "get_operation",
            json!({"operation_id":id,"wait_seconds":30})
        )
        .await["reason"],
        "confirmation_timeout"
    );
    assert_eq!(
        call(&client, "get_operation", json!({"operation_id":id})).await["state"],
        "expired"
    );
    assert!(fake.sent().is_empty());
}

#[tokio::test(start_paused = true)]
async fn recovering_an_unsent_proposal_gives_one_minute_to_confirm_expiry() {
    for clean in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let server = fake.writable(&dir).await;
        grant(&server, Some(CHAT), &[Send], false).await;
        let pending = server.submit(write("restart", "Review")).await.unwrap();
        let id = &pending["operation_id"];
        if clean {
            server.shutdown().await.unwrap();
        }
        drop(server);
        let server = fake.manager(&dir);
        let recovered = server.submit(write("restart", "Review")).await.unwrap();
        assert_eq!(recovered["operation_id"], *id);
        assert_eq!(recovered["state"], "expired");
        tokio::time::advance(Duration::from_secs(61)).await;
        let client = connect(&server).await;
        let timed = call(
            &client,
            "get_operation",
            json!({"operation_id":id,"wait_seconds":30}),
        )
        .await;
        assert_eq!(
            timed["reason"], "confirmation_timeout",
            "clean shutdown = {clean}: {timed}"
        );
        assert_eq!(
            call(&client, "get_operation", json!({"operation_id":id})).await,
            recovered
        );
        assert!(fake.sent().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn fresh_approval_owns_dispatch_even_when_the_automatic_check_is_still_running() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], true).await;
    let freeze = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_freeze = Some(freeze.clone());
    let client = connect(&server).await;
    let args = json!({"conversation_id":CHAT,"text":"Automatic","idempotency_key":"handoff"});
    let request = start_call(&client, "write_message", args.clone()).await;
    fake.until(|script| script.hold_freeze.is_none()).await;
    tokio::time::advance(Duration::from_secs(20)).await;
    let check = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(check.clone());
    freeze.notify_one();
    fake.until(|script| script.hold_identity.is_none()).await;
    skip(&server, false);
    let preview = server.review().unwrap().unwrap();
    let decision = decide(&server, &preview, true);
    tokio::pin!(decision);
    assert!(futures_util::poll!(&mut decision).is_pending());
    tokio::time::advance(Duration::from_secs(11)).await;
    check.notify_one();
    let queued = answer(request).await;
    assert_eq!(queued["operation_id"], preview["operation_id"]);
    assert_eq!(queued["state"], "queued");
    let completed = decision.await.unwrap();
    assert_eq!(completed["state"], "succeeded");
    assert_eq!(call(&client, "write_message", args).await, completed);
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_late_target_check_preserves_access_errors_and_the_recorded_expiry() {
    for (code, timer_first) in [
        (Some(503), false),
        (Some(408), false),
        (Some(404), true),
        (Some(403), true),
        (Some(503), true),
        (Some(429), true),
        (None, true),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let server = fake.writable(&dir).await;
        grant(&server, Some(CHAT), &[React], true).await;
        let client = connect(&server).await;
        let args = json!({"conversation_id":CHAT,"message_id":"m1","emoji":"👍","idempotency_key":"slow-target"});
        let freeze = Arc::new(Notify::new());
        fake.0.lock().unwrap().hold_freeze = Some(freeze.clone());
        let request = start_call(&client, "add_reaction", args.clone()).await;
        fake.until(|script| script.hold_freeze.is_none()).await;
        tokio::time::advance(Duration::from_secs(20)).await;
        fake.service(|service| service.reject_target = code);
        let target = Arc::new(Notify::new());
        fake.0.lock().unwrap().hold_target = Some(target.clone());
        freeze.notify_one();
        fake.until(|script| script.hold_target.is_none()).await;
        if !timer_first {
            // Make the failed check runnable before waking the deadline timer.
            target.notify_one();
        }
        if code.is_none() {
            // Hold the GET until the browser's own evaluation timeout fires.
            let parks = fake.0.lock().unwrap().idle.len();
            tokio::time::advance(Duration::from_secs(31)).await;
            fake.until(|script| script.idle.len() > parks).await;
        } else {
            tokio::time::advance(Duration::from_secs(11)).await;
        }
        if timer_first {
            target.notify_one();
        }
        let response = answer(request).await;
        let expired = call(&client, "add_reaction", args).await;
        assert_eq!(expired["state"], "expired", "{expired}");
        assert_eq!(expired["error"], "dispatch_expired");
        if code == Some(403) {
            assert_eq!(
                response,
                json!({"code":"access_denied","session_lost":false})
            );
        } else {
            assert_eq!(response, expired);
        }
        assert!(fake.sent().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn target_verification_must_finish_within_thirty_seconds_of_approval() {
    for delay in [4, 30] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let server = fake.writable(&dir).await;
        grant(&server, Some(CHAT), &[React], false).await;
        let client = connect(&server).await;
        let args = json!({"conversation_id":CHAT,"message_id":"m1","emoji":"👍","idempotency_key":"approved"});
        let pending = call(&client, "add_reaction", args).await;
        let preview = server.review().unwrap().unwrap();
        tokio::time::advance(Duration::from_secs(299)).await;
        let identity = Arc::new(Notify::new());
        let target = Arc::new(Notify::new());
        fake.0.lock().unwrap().hold_identity = Some(identity.clone());
        fake.0.lock().unwrap().hold_target = Some(target.clone());
        let decision = decide(&server, &preview, true);
        tokio::pin!(decision);
        assert!(futures_util::poll!(&mut decision).is_pending());
        fake.until(|script| script.hold_identity.is_none()).await;
        tokio::time::advance(Duration::from_secs(delay / 2)).await;
        identity.notify_one();
        fake.until(|script| script.hold_target.is_none()).await;
        tokio::time::advance(Duration::from_secs(delay / 2)).await;
        target.notify_one();
        let result = decision.await;
        let status = call(
            &client,
            "get_operation",
            json!({"operation_id":pending["operation_id"]}),
        )
        .await;
        if delay == 4 {
            assert_eq!(result.unwrap()["state"], "succeeded");
            assert_eq!(status["state"], "succeeded");
            assert_eq!(fake.sent().len(), 1);
        } else {
            assert_eq!(result, Err(Failure::ReviewExpired));
            assert_eq!(status["state"], "expired");
            assert_eq!(status["error"], "dispatch_expired");
            assert!(fake.sent().is_empty());
        }
    }
}

#[tokio::test(start_paused = true)]
async fn confirmation_timeout_keeps_the_operation_id_after_a_delete_hides_its_target() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Delete], true).await;
    let before = message(&server, "m1").await;
    let client = connect(&server).await;
    let arguments = json!({"target":{"conversation_id":CHAT,"message_id":"m1"},
        "expected_version":before["message"]["version"],"idempotency_key":"slow-delete"});
    let delete = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_send = Some(delete.clone());
    let request = start_call(&client, "delete_message", arguments.clone()).await;
    fake.until(|script| script.hold_send.is_none()).await;
    tokio::time::advance(Duration::from_secs(25)).await;

    let readback = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_target = Some(readback.clone());
    delete.notify_one();
    fake.until(|script| script.hold_target.is_none()).await;
    tokio::time::advance(Duration::from_secs(10)).await;
    let identity = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(identity.clone());
    readback.notify_one();
    fake.until(|script| script.hold_identity.is_none()).await;
    let timeout = answer(request).await;
    assert_eq!(timeout["reason"], "confirmation_timeout", "{timeout}");
    assert!(timeout["operation_id"].is_string());
    identity.notify_one();

    let other = connect(&server).await;
    let result = call(
        &other,
        "get_operation",
        json!({"operation_id":timeout["operation_id"]}),
    )
    .await;
    assert_eq!(result["state"], "succeeded");
    assert_eq!(result["operation_id"], timeout["operation_id"]);
    assert_eq!(call(&other, "delete_message", arguments).await, result);
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn revocation_at_the_review_deadline_preserves_the_missed_decision() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let pending = server.submit(write("at-cutoff", "Review")).await.unwrap();
    tokio::time::advance(Duration::from_secs(300)).await;
    edit(
        &server,
        PermissionChange {
            send_chats: Some(Access::None),
            ..Default::default()
        },
    );
    grant(&server, Some(CHAT), &[Send], false).await;
    let expired = server.submit(write("at-cutoff", "Review")).await.unwrap();
    assert_eq!(expired["operation_id"], pending["operation_id"]);
    assert_eq!(expired["state"], "expired");
    assert_eq!(expired["error"], "review_expired");
    assert!(fake.sent().is_empty());
}

#[tokio::test(start_paused = true)]
async fn stopping_at_the_review_deadline_preserves_the_missed_decision_after_restart() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let pending = server.submit(write("at-stop", "Review")).await.unwrap();
    tokio::time::advance(Duration::from_secs(300)).await;
    server.shutdown().await.unwrap();
    drop(server);
    let restored = fake.manager(&directory);
    let expired = restored.submit(write("at-stop", "Review")).await.unwrap();
    assert_eq!(expired["operation_id"], pending["operation_id"]);
    assert_eq!(expired["state"], "expired");
    assert_eq!(expired["error"], "review_expired");
    assert!(fake.sent().is_empty());
}
