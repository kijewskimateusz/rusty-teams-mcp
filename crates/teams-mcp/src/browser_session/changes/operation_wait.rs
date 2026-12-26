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
async fn unverified_rejection_cannot_extend_automatic_waiting_past_ten_minutes() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let client = connect(&server).await;
    let pending = server.submit(write("rejected", "Review")).await.unwrap();
    let id = &pending["operation_id"];
    let preview = server.review().unwrap().unwrap();
    decide(&server, &preview, false).await.unwrap();
    tokio::time::advance(Duration::from_secs(599)).await;
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    let start = tokio::time::Instant::now();
    let wait = json!({"operation_id":id,"wait_seconds":2});
    let result = call(&client, "get_operation", wait.clone()).await;
    assert_eq!(
        result,
        json!({"code":"request_timeout","reason":"confirmation_timeout","session_lost":false})
    );
    assert_eq!(start.elapsed(), Duration::from_secs(1));
    hold.notify_one();
    assert_eq!(call(&client, "get_operation", wait).await, result);
    assert_eq!(
        call(&client, "get_operation", json!({"operation_id":id})).await["state"],
        "rejected"
    );
    assert!(fake.sent().is_empty());
}

#[tokio::test(start_paused = true)]
async fn approval_in_the_last_second_cannot_extend_a_queued_send() {
    check_review_deadline(false).await;
    check_review_deadline(true).await;
}

async fn check_review_deadline(explicit: bool) {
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
    tokio::time::advance(Duration::from_secs(1)).await;
    hold.notify_one();
    busy.await.unwrap().unwrap();
    assert_eq!(decision.await, Err(Failure::ReviewExpired));
    for (request, original) in [(arguments, pending), (unanswered, other)] {
        let expired = call(&client, "write_message", request).await;
        assert_eq!(expired["operation_id"], original["operation_id"]);
        assert_eq!(expired["state"], "expired");
    }
    assert!(server.review().unwrap().is_none());
    assert!(fake.sent().is_empty());
}

#[tokio::test(start_paused = true)]
async fn early_dispatch_shortens_the_total_wait_for_every_client() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let pending = server.submit(write("early", "Review")).await.unwrap();
    let preview = server.review().unwrap().unwrap();
    tokio::time::advance(Duration::from_secs(10)).await;
    decide(&server, &preview, true).await.unwrap();
    tokio::time::advance(Duration::from_secs(300)).await;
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
    tokio::time::advance(Duration::from_secs(292)).await;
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
    assert!((Duration::from_secs(299)..=Duration::from_secs(300)).contains(&started.elapsed()));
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
