use super::*;
use crate::control::{forward, owner_request};
use rmcp::model::{CallToolRequestParams, ClientConfig};
use rmcp::{Peer, RoleClient, ServiceExt};

async fn with_server<T>(
    manager: Arc<Manager>,
    test: impl AsyncFnOnce(&Peer<RoleClient>, &Profile) -> T,
) -> T {
    let listener = tokio::spawn(crate::control::serve(manager.clone(), None));
    let (client, server) = tokio::io::duplex(128 * 1024);
    let (input, output) = tokio::io::split(server);
    let task = tokio::spawn(crate::tools::LiveTools::run(manager.clone(), input, output));
    let mut client = ClientConfig::default().serve(client).await.unwrap();
    let result = test(&client, &manager.profile).await;
    client.close().await.unwrap();
    task.await.unwrap().unwrap();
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
    OwnerCommand::Decision {
        operation_id: ticket["operation_id"].as_str().unwrap().into(),
        proof: ticket["proof"].as_str().unwrap().into(),
        approve: true,
    }
}

async fn revoke_during_storage_fault(profile: &Profile) -> rusqlite::Connection {
    let db = rusqlite::Connection::open(profile.file("operations.sqlite3")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER stop_expiry BEFORE UPDATE ON operations
         WHEN json_extract(NEW.record,'$.state') = 'expired'
         BEGIN SELECT RAISE(ABORT,'synthetic disk error'); END;",
    )
    .unwrap();
    forward(
        profile,
        OwnerCommand::Access {
            chats: None,
            channels: None,
            activity: None,
            saved: Some(true),
        },
    )
    .await
    .unwrap();
    db
}

#[tokio::test]
async fn failed_revocation_recovers_by_id_or_key_without_recreating_the_proposal() {
    for retry_first in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let manager = fake.writable(&dir).await;
        grant(&manager, Some(CHAT), &[Send], false).await;
        grant(&manager, Some(CHANNEL), &[Send], false).await;
        let (requests, expired) = with_server(manager, async |client, profile| {
            forward(
                profile,
                OwnerCommand::Policy(PolicyChange {
                    conversation: Some(CHANNEL.into()),
                    allow: vec![Send],
                    without_review: true,
                    minutes: Some(2),
                    ..Default::default()
                }),
            )
            .await
            .unwrap();
            let session = request("session_status", json!({}));
            assert!(call(client, &session).await["automatic_until"].is_string());
            let retry = send("original", "proposal");
            let proposal = call(client, &retry).await;
            assert_eq!(proposal["state"], "pending_review");
            let status = status(&proposal);
            let ticket = review(profile, OwnerCommand::ReviewMessage).await.unwrap();
            assert_eq!(ticket["operation_id"], proposal["operation_id"]);

            let db = revoke_during_storage_fault(profile).await;
            assert!(call(client, &session).await["automatic_until"].is_null());
            for command in [OwnerCommand::ReviewMessage, OwnerCommand::Review] {
                assert!(review(profile, command).await.is_none());
            }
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
            for req in [first, second, &send("fresh", "blocked")] {
                assert_eq!(
                    call(client, req).await,
                    json!({"code":"journal_unavailable","session_lost":false})
                );
            }

            db.execute_batch("DROP TRIGGER stop_expiry").unwrap();
            let expired = call(client, first).await;
            assert_eq!(expired["state"], "expired");
            assert_eq!(expired["operation_id"], proposal["operation_id"]);
            assert_eq!(
                expired["deduplicated_until"],
                proposal["deduplicated_until"]
            );
            assert_eq!(call(client, second).await, expired);
            assert_eq!(
                call(client, &send("original", "changed")).await["code"],
                "idempotency_conflict"
            );
            assert!(review(profile, OwnerCommand::Review).await.is_none());
            (requests, expired)
        })
        .await;

        with_server(fake.manager(&dir), async |client, profile| {
            for req in &requests {
                assert_eq!(call(client, req).await, expired);
            }
            forward(
                profile,
                OwnerCommand::Access {
                    chats: Some(Access::None),
                    channels: None,
                    activity: None,
                    saved: None,
                },
            )
            .await
            .unwrap();
            for req in &requests {
                assert_eq!(
                    call(client, req).await,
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

async fn revoke_with_live_send(fail_receipt: bool) {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], false).await;
    with_server(manager, async |client, profile| {
        let first = send("first", "submitted");
        let second = send("second", "queued");
        let submitted = call(client, &first).await;
        let queued = call(client, &second).await;
        let approve = async |proposal: &Value| {
            let ticket = review(profile, OwnerCommand::Review).await.unwrap();
            assert_eq!(ticket["operation_id"], proposal["operation_id"]);
            let profile = profile.clone();
            tokio::spawn(async move { owner_request::<Value>(&profile, &approval(&ticket)).await })
        };

        // Hold the first acknowledgement while the second approved send waits for the tab.
        let hold = Arc::new(Notify::new());
        fake.0.lock().unwrap().hold_send = Some(hold.clone());
        let in_flight = approve(&submitted).await;
        let waiting = tokio::time::timeout(Duration::from_secs(5), async {
            while fake.sent().is_empty() {
                tokio::task::yield_now().await;
            }
            let waiting = approve(&queued).await;
            while review(profile, OwnerCommand::Review).await.is_some() {
                tokio::task::yield_now().await;
            }
            waiting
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
        // The permission change invalidates the original caller's access to the result.
        let error = if fail_receipt {
            Failure::JournalUnavailable
        } else {
            Failure::AccessDenied
        };
        assert_eq!(in_flight.await.unwrap(), Err(error));
        assert_eq!(waiting.await.unwrap(), Err(Failure::ReviewExpired));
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
            assert_eq!(outcome["cache_pending"], true);
        }
        let expired = call(client, &second).await;
        assert_eq!(expired["operation_id"], queued["operation_id"]);
        assert_eq!(expired["state"], "expired");
        let refreshed = call(client, &status(&submitted)).await;
        assert_eq!(refreshed["state"], "succeeded");
        assert_eq!(refreshed["message_id"], "sent1");
        assert_eq!(refreshed["cache_pending"], false);
        assert_eq!(call(client, &first).await, refreshed);
        assert_eq!(fake.sent().len(), 1);
    })
    .await;
}
