use super::*;
use crate::control::owner_request;
use rmcp::model::CallToolRequestParams;
use rmcp::{Peer, RoleClient};

async fn with_server<T>(
    manager: Arc<Manager>,
    test: impl AsyncFnOnce(&Peer<RoleClient>, &Profile) -> T,
) -> T {
    let (port, listener) = menu::launch(&manager).await;
    let mut client = menu::connect(port, &menu::token(&manager, false).await).await;
    let result = test(&client, &manager.profile).await;
    client.close().await.unwrap();
    listener.abort();
    let _ = listener.await;
    manager.shutdown().await.unwrap();
    result
}

fn request(name: &'static str, args: Value) -> CallToolRequestParams {
    CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
}

fn send(key: &str, text: &str) -> CallToolRequestParams {
    request(
        "write_message",
        json!({"conversation_id":CHAT,"idempotency_key":key,"text":text}),
    )
}

fn status(proposal: &Value) -> CallToolRequestParams {
    request(
        "get_operation",
        json!({"operation_id":proposal["operation_id"]}),
    )
}

async fn call(client: &Peer<RoleClient>, request: &CallToolRequestParams) -> Value {
    let result = client.call_tool(request.clone()).await.unwrap();
    let data = result.structured_content.unwrap();
    assert_eq!(result.is_error, Some(data.get("code").is_some()), "{data}");
    data
}

async fn review(profile: &Profile, command: OwnerCommand) -> Option<Value> {
    owner_request(profile, &command).await.unwrap()
}

fn approval(ticket: &Value) -> OwnerCommand {
    OwnerCommand::Decision(crate::profile::WriteDecision {
        feedback: None,
        operation_id: ticket["operation_id"].as_str().unwrap().into(),
        proof: ticket["proof"].as_str().unwrap().into(),
        approve: true,
    })
}

fn block_expiry(profile: &Profile) -> rusqlite::Connection {
    let db = rusqlite::Connection::open(profile.file("operations.sqlite3")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER stop_expiry BEFORE UPDATE ON operations
         WHEN json_extract(NEW.record,'$.state') = 'expired'
         BEGIN SELECT RAISE(ABORT,'synthetic disk error'); END;",
    )
    .unwrap();
    db
}

#[tokio::test(start_paused = true)]
async fn failed_expiry_still_bounds_confirmation_for_an_automatic_write() {
    use super::client::{answer, connect, start_call};

    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[React], true).await;
    let client = connect(&server).await;
    let arguments = json!({"conversation_id":CHAT,"message_id":"m1","emoji":"👍",
        "idempotency_key":"slow-recheck"});
    let freeze = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_freeze = Some(freeze.clone());
    let start = tokio::time::Instant::now();
    let request = start_call(&client, "add_reaction", arguments.clone()).await;
    fake.until(|script| script.hold_freeze.is_none()).await;
    let database = block_expiry(&server.profile);

    // Keep each browser request under 30 seconds, but delay the final
    // identity check beyond the dispatch and confirmation windows.
    tokio::time::advance(Duration::from_secs(20)).await;
    let identity = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(identity.clone());
    freeze.notify_one();
    fake.until(|script| script.hold_identity.is_none()).await;
    tokio::time::advance(Duration::from_secs(24)).await;
    let target = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_target = Some(target.clone());
    identity.notify_one();
    fake.until(|script| script.hold_target.is_none()).await;
    tokio::time::advance(Duration::from_secs(24)).await;
    fake.0.lock().unwrap().hold_identity = Some(identity.clone());
    target.notify_one();
    fake.until(|script| script.hold_identity.is_none()).await;

    let result = tokio::time::timeout(Duration::from_secs(23), answer(request))
        .await
        .expect("the original call must stop 60 seconds after expiry");
    assert_eq!(start.elapsed(), Duration::from_secs(90));
    assert_eq!(result["code"], "request_timeout");
    assert_eq!(result["reason"], "confirmation_timeout");
    assert!(result.get("state").is_none());
    assert!(result["operation_id"].is_string());
    database.execute_batch("DROP TRIGGER stop_expiry").unwrap();
    identity.notify_one();
    let retry = super::client::call(&client, "add_reaction", arguments).await;
    assert_eq!(retry["operation_id"], result["operation_id"]);
    assert_eq!(retry["error"], "dispatch_expired");
    assert!(fake.sent().is_empty());
}

async fn revoke_during_storage_fault(profile: &Profile) -> rusqlite::Connection {
    let db = block_expiry(profile);
    for scope in [Access::None, Access::Selected([CHAT.into()].into())] {
        let before: crate::PermissionSnapshot =
            owner_request(profile, &OwnerCommand::Permissions(Default::default()))
                .await
                .unwrap();
        let _: crate::PermissionSnapshot = owner_request(
            profile,
            &OwnerCommand::Permissions(crate::PermissionChange {
                revision: Some(before.revision),
                send_chats: Some(scope),
                ..Default::default()
            }),
        )
        .await
        .unwrap();
    }
    db
}

#[tokio::test]
async fn retries_after_upgrade_reuse_ordinary_sends_from_before_explicit_review() {
    // Parameter digests from successful synthetic sends on 46dda1aa.
    for (name, mut arguments, digest) in [
        (
            "write_message",
            json!({"conversation_id":CHAT,"idempotency_key":"upgrade-chat",
            "text":"Hi @Alex","mentions":[{"user_id":"user-b","name":"Alex"}]}),
            "0a15b910b46964197ddce95b5f1581caacec6bed54cc5d1b04e82a0cb10b0552",
        ),
        (
            "post_to_channel",
            json!({"conversation_id":CHANNEL,"idempotency_key":"upgrade-post",
            "text":"hi","subject":"Plan"}),
            "54644e006978229afd3cf1003cb3784f08749ecf58cf1ea064a0de9141c3988f",
        ),
        (
            "reply_to_message",
            json!({"target":{"conversation_id":CHAT,"message_id":"m1"},
            "idempotency_key":"upgrade-reply","text":"hi"}),
            "9c8bb44bc33431a57b782ae96918d5d7fb9970812ef23bfa790f7ee7caa6f70d",
        ),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let manager = fake.writable(&directory).await;
        grant(&manager, Some(CHAT), &[Send], true).await;
        grant(&manager, Some(CHANNEL), &[Send], true).await;
        let database = manager.profile.file("operations.sqlite3");
        let original = request(name, arguments.clone());
        let receipt = with_server(manager, async |client, _| call(client, &original).await).await;
        assert_eq!(receipt["state"], "succeeded", "{name}: {receipt}");

        // Keep fresh IDs and retention dates, but seed the journal with the old digest.
        let operation_id = receipt["operation_id"].as_str().unwrap();
        let updated = rusqlite::Connection::open(database)
            .unwrap()
            .execute(
                "UPDATE operations SET record=json_set(record,'$.digest',?1) WHERE id=?2",
                [digest, operation_id],
            )
            .unwrap();
        assert_eq!(updated, 1);

        let restored = fake.manager(&directory);
        restored.call_read(Read::Me).await.unwrap();
        with_server(restored, async |client, profile| {
            assert_eq!(call(client, &original).await, receipt, "{name}");
            arguments["require_approval"] = json!(false);
            assert_eq!(
                call(client, &request(name, arguments.clone())).await,
                receipt,
                "{name}"
            );
            arguments["require_approval"] = json!(true);
            assert_eq!(
                call(client, &request(name, arguments)).await["code"],
                "idempotency_conflict"
            );
            assert!(review(profile, OwnerCommand::Review).await.is_none());
            assert_eq!(fake.sent().len(), 1);
        })
        .await;
    }
}

#[tokio::test]
async fn restart_expires_explicit_review_and_only_a_new_approval_can_send() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&directory).await;
    grant(&manager, Some(CHAT), &[Send], true).await;
    let proposal = |key: &str| {
        request(
            "write_message",
            json!({
                "conversation_id": CHAT, "text": "Review", "idempotency_key": key, "require_approval": true
            }),
        )
    };
    let first = proposal("first");
    let pending = with_server(manager, async |client, _| call(client, &first).await).await;
    assert_eq!(pending["state"], "pending_review");

    let restored = fake.manager(&directory);
    restored.call_read(Read::Me).await.unwrap();
    with_server(restored, async |client, profile| {
        let expired = call(client, &first).await;
        assert_eq!(expired["operation_id"], pending["operation_id"]);
        assert_eq!(expired["state"], "expired");
        assert_eq!(call(client, &status(&pending)).await, expired);
        assert!(review(profile, OwnerCommand::Review).await.is_none());

        let again = proposal("again");
        let next = call(client, &again).await;
        assert_eq!(next["state"], "pending_review");
        assert_ne!(next["operation_id"], pending["operation_id"]);
        let ticket = review(profile, OwnerCommand::Review).await.unwrap();
        assert_eq!(ticket["operation_id"], next["operation_id"]);
        assert!(fake.sent().is_empty());
        fake.service(|service| {
            service.lose_reply = true;
            service.hide_delivery = true;
        });
        let interrupted = review(profile, approval(&ticket)).await.unwrap();
        assert_eq!(interrupted["state"], "unknown");
        assert_eq!(call(client, &status(&next)).await["state"], "unknown");
        assert_eq!(call(client, &again).await["state"], "unknown");
        fake.service(|service| service.hide_delivery = false);
        assert_eq!(call(client, &status(&next)).await["state"], "succeeded");
        assert_eq!(fake.sent().len(), 1);
    })
    .await;
}

#[tokio::test]
async fn failed_revocation_recovers_by_id_or_key_without_recreating_the_proposal() {
    for (retry_first, explicit) in [(false, false), (true, false), (true, true)] {
        let directory = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let manager = fake.writable(&directory).await;
        grant(&manager, Some(CHAT), &[Send], explicit).await;
        grant(&manager, Some(CHANNEL), &[Send], explicit).await;
        let (requests, expired) = with_server(manager, async |client, profile| {
            let message = |key: &str, text: &str| {
                let mut request = send(key, text);
                if explicit {
                    request
                        .arguments
                        .as_mut()
                        .unwrap()
                        .insert("require_approval".into(), json!(true));
                }
                request
            };
            let retry = message("original", "proposal");
            let proposal = call(client, &retry).await;
            assert_eq!(proposal["state"], "pending_review");
            let status = status(&proposal);
            let ticket = review(profile, OwnerCommand::Review).await.unwrap();
            assert_eq!(ticket["operation_id"], proposal["operation_id"]);

            let database = revoke_during_storage_fault(profile).await;

            assert!(review(profile, OwnerCommand::Review).await.is_none());
            assert_eq!(
                owner_request::<Value>(profile, &approval(&ticket)).await,
                Err(Failure::ReviewExpired)
            );
            let requests = if retry_first {
                [retry, status]
            } else {
                [status, retry]
            };
            let [first, second] = &requests;
            for request in [first, second, &message("fresh", "blocked")] {
                assert_eq!(
                    call(client, request).await,
                    json!({"code":"journal_unavailable","session_lost":false})
                );
            }

            database.execute_batch("DROP TRIGGER stop_expiry").unwrap();
            let expired = call(client, first).await;
            assert_eq!(expired["state"], "expired");
            assert_eq!(expired["operation_id"], proposal["operation_id"]);
            assert_eq!(
                expired["deduplicated_until"],
                proposal["deduplicated_until"]
            );
            assert_eq!(call(client, second).await, expired);
            assert_eq!(
                call(client, &message("original", "changed")).await["code"],
                "idempotency_conflict"
            );
            assert!(review(profile, OwnerCommand::Review).await.is_none());
            (requests, expired)
        })
        .await;

        let restored = fake.manager(&directory);
        restored.call_read(Read::Me).await.unwrap();
        with_server(restored, async |client, profile| {
            for request in &requests {
                assert_eq!(call(client, request).await, expired);
            }
            let before: crate::PermissionSnapshot =
                owner_request(profile, &OwnerCommand::Permissions(Default::default()))
                    .await
                    .unwrap();
            let _: crate::PermissionSnapshot = owner_request(
                profile,
                &OwnerCommand::Permissions(crate::PermissionChange {
                    revision: Some(before.revision),
                    chats: Some(Access::None),
                    ..Default::default()
                }),
            )
            .await
            .unwrap();
            for request in &requests {
                assert_eq!(
                    call(client, request).await,
                    json!({"code":"access_denied","session_lost":false})
                );
            }
        })
        .await;
        assert!(fake.sent().is_empty());
    }
}

#[tokio::test]
async fn failed_revocation_expires_the_queued_send_but_keeps_the_live_receipt() {
    revoke_with_live_send(false).await;
}

#[tokio::test]
async fn live_send_stays_unknown_until_verified_if_the_receipt_also_fails() {
    revoke_with_live_send(true).await;
}

async fn start_approval(
    profile: &Profile,
    proposal: &Value,
) -> tokio::task::JoinHandle<Result<Value>> {
    let ticket = review(profile, OwnerCommand::Review).await.unwrap();
    assert_eq!(ticket["operation_id"], proposal["operation_id"]);
    let profile = profile.clone();
    tokio::spawn(async move { owner_request(&profile, &approval(&ticket)).await })
}

async fn revoke_with_live_send(fail_receipt: bool) {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], false).await;
    let recovery = super::client::connect(&manager).await;
    with_server(manager, async |client, profile| {
        let first = send("first", "submitted");
        let second = send("second", "queued");
        let submitted = call(client, &first).await;
        let queued = call(client, &second).await;

        // Hold the first acknowledgement while the second approved send waits for the tab.
        let hold = Arc::new(Notify::new());
        fake.0.lock().unwrap().hold_send = Some(hold.clone());
        let (in_flight, waiting) = tokio::time::timeout(Duration::from_secs(5), async {
            let in_flight = start_approval(profile, &submitted).await;
            while fake.sent().is_empty() {
                tokio::task::yield_now().await;
            }
            let waiting = start_approval(profile, &queued).await;
            while review(profile, OwnerCommand::Review).await.is_some() {
                tokio::task::yield_now().await;
            }
            (in_flight, waiting)
        })
        .await
        .unwrap();

        let db = revoke_during_storage_fault(profile).await;
        if fail_receipt {
            db.execute_batch(
                "CREATE TRIGGER stop_receipt BEFORE UPDATE ON operations
                 WHEN json_extract(NEW.record,'$.state') = 'succeeded'
                 BEGIN SELECT RAISE(ABORT,'synthetic disk error'); END;",
            )
            .unwrap();
        }
        hold.notify_one();
        let delivery = in_flight.await.unwrap();
        if fail_receipt {
            assert_eq!(delivery, Err(Failure::JournalUnavailable));
        } else {
            assert_eq!(delivery.unwrap()["state"], "succeeded");
        }
        assert_eq!(waiting.await.unwrap(), Err(Failure::ReviewExpired));
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(20)).await;
        tokio::time::resume();
        // Keep the synthetic jumps independent of the HTTP keepalive timer.
        let client = &recovery;
        assert_eq!(call(client, &second).await["code"], "journal_unavailable");
        db.execute_batch("DROP TRIGGER stop_expiry; DROP TRIGGER IF EXISTS stop_receipt")
            .unwrap();

        // Retry before get_operation so read-only reconciliation cannot mask a lost receipt.
        let outcome = call(client, &first).await;
        assert_eq!(outcome["operation_id"], submitted["operation_id"]);
        if fail_receipt {
            assert_eq!(outcome["state"], "unknown");
            assert!(outcome["message_id"].is_null());
        } else {
            assert_eq!(outcome["state"], "succeeded");
            assert_eq!(outcome["message_id"], "sent1");
            assert_eq!(outcome["cache_pending"], false);
        }
        let expired = call(client, &second).await;
        assert_eq!(expired["operation_id"], queued["operation_id"]);
        assert_eq!(expired["state"], "expired");
        // Confirmation starts at revocation, including time spent waiting for storage.
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(41)).await;
        tokio::time::resume();
        let timed = request(
            "get_operation",
            json!({
                "operation_id": queued["operation_id"], "wait_seconds":30
            }),
        );
        assert_eq!(call(client, &timed).await["reason"], "confirmation_timeout");
        let refreshed = call(client, &status(&submitted)).await;
        assert_eq!(refreshed["state"], "succeeded");
        assert_eq!(refreshed["message_id"], "sent1");
        assert_eq!(refreshed["cache_pending"], false);
        assert_eq!(call(client, &first).await, refreshed);
        assert_eq!(fake.sent().len(), 1);
    })
    .await;
}

#[tokio::test]
async fn shutdown_recovers_a_failed_revocation_without_renewing_confirmation() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let original = with_server(server, async |client, profile| {
        let pending = call(client, &send("recovery", "Review")).await;
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(10)).await;
        tokio::time::resume();
        let database = revoke_during_storage_fault(profile).await;
        database.execute_batch("DROP TRIGGER stop_expiry").unwrap();
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(40)).await;
        tokio::time::resume();
        pending
    })
    .await;
    let restored = fake.manager(&directory);
    let expired = restored.submit(write("recovery", "Review")).await.unwrap();
    assert_eq!(expired["operation_id"], original["operation_id"]);
    assert_eq!(expired["state"], "expired");
    // The restarted synthetic clock starts near creation. The first
    // revocation gave us until +70, even though shutdown happened at +50.
    let client = super::client::connect(&restored).await;
    tokio::time::pause();
    let lookup = json!({"operation_id":original["operation_id"],"wait_seconds":30});
    tokio::time::advance(Duration::from_secs(65)).await;
    assert_eq!(
        super::client::call(&client, "get_operation", lookup.clone()).await,
        expired
    );
    tokio::time::advance(Duration::from_secs(6)).await;
    let timed = super::client::call(&client, "get_operation", lookup).await;
    assert_eq!(timed["reason"], "confirmation_timeout", "{timed}");
    assert!(fake.sent().is_empty());
}

#[tokio::test(start_paused = true)]
async fn failed_expiry_retains_the_original_reason_after_journal_recovery() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let pending = server.submit(write("recovery", "Review")).await.unwrap();
    let id = pending["operation_id"].as_str().unwrap();
    let database = block_expiry(&server.profile);
    tokio::time::advance(Duration::from_secs(300)).await;
    assert_eq!(server.operation(id).await, Err(Failure::JournalUnavailable));
    database.execute_batch("DROP TRIGGER stop_expiry").unwrap();
    let recovered = server.submit(write("recovery", "Review")).await.unwrap();
    assert_eq!(recovered["operation_id"], id);
    assert_eq!(recovered["state"], "expired");
    assert_eq!(recovered["error"], "review_expired");
    assert!(server.review_queue().unwrap().is_empty());
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn an_unrelated_revocation_repair_cannot_strand_an_approved_reaction() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Send, React], false).await;
    with_server(server, async |client, profile| {
        let reaction = call(client, &request("add_reaction", json!({
            "conversation_id":CHAT,"message_id":"m1","emoji":"👍","idempotency_key":"reaction"
        }))).await;
        let message = call(client, &send("send", "Review")).await;
        let hold = Arc::new(Notify::new());
        fake.0.lock().unwrap().hold_target = Some(hold.clone());
        let approved = start_approval(profile, &reaction).await;
        fake.until(|script| script.hold_target.is_none()).await;
        let database = revoke_during_storage_fault(profile).await;
        database.execute_batch("DROP TRIGGER stop_expiry").unwrap();
        hold.notify_one();
        assert_eq!(approved.await.unwrap().unwrap()["state"], "succeeded");
        assert_eq!(call(client, &status(&reaction)).await["state"], "succeeded");
        assert_eq!(call(client, &status(&message)).await["state"], "expired");
        assert_eq!(fake.sent().len(), 1);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn shutdown_repairs_all_tied_expiries_before_the_next_lookup() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let first = server.submit(write("first", "Review")).await.unwrap();
    let second = server.submit(write("second", "Review")).await.unwrap();
    assert_eq!(first["review_before"], second["review_before"]);
    let database = block_expiry(&server.profile);
    tokio::time::advance(Duration::from_secs(300)).await;
    assert_eq!(
        server
            .operation(first["operation_id"].as_str().unwrap())
            .await,
        Err(Failure::JournalUnavailable)
    );
    database.execute_batch("DROP TRIGGER stop_expiry").unwrap();
    drop(database);
    server.shutdown().await.unwrap();
    drop(server);
    let restored = fake.manager(&directory);
    for (key, pending) in [("first", first), ("second", second)] {
        let expired = restored.submit(write(key, "Review")).await.unwrap();
        assert_eq!(expired["operation_id"], pending["operation_id"]);
        assert_eq!(expired["state"], "expired");
        assert_eq!(expired["error"], "review_expired");
    }
    assert!(fake.sent().is_empty());
}
