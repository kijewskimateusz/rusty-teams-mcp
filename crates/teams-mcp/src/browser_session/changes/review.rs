use super::client::{answer, call, connect, start_call};
use super::*;
use crate::control::owner_request;
use crate::profile::WriteDecision;

async fn queue(server: &Manager) -> Vec<Value> {
    owner_request(&server.profile, &OwnerCommand::ReviewQueue)
        .await
        .unwrap()
}

async fn preview(server: &Manager, id: &str) -> Option<Value> {
    owner_request(&server.profile, &OwnerCommand::Preview(id.into()))
        .await
        .unwrap()
}

fn decision(ticket: &Value, approve: bool) -> OwnerCommand {
    OwnerCommand::RecordDecision(WriteDecision {
        feedback: None,
        operation_id: ticket["operation_id"].as_str().unwrap().into(),
        proof: ticket["proof"].as_str().unwrap().into(),
        approve,
    })
}

#[tokio::test]
async fn explicit_review_holds_one_chat_message_until_the_owner_approves() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Send], true).await;
    let (port, owner) = menu::launch(&server).await;
    let client = menu::connect(port, &menu::token(&server, false).await).await;
    let pending = call(
        &client,
        "write_message",
        json!({
            "conversation_id": CHAT, "idempotency_key": "review-chat", "require_approval": true,
            "text": "Hi @Alex", "mentions": [{"name": "Alex", "user_id": "user-b"}],
            "images": [{"mime_type": "image/png", "data_base64": png()}]
        }),
    )
    .await;
    assert_eq!(pending["state"], "pending_review", "{pending}");
    let pending = ordinary_status(pending);
    let operation_id = pending["operation_id"].as_str().unwrap();
    let rows = queue(&server).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["operation_id"], operation_id);
    let ticket = preview(&server, operation_id).await.unwrap();
    assert_eq!(ticket["request"]["text"], "Hi @Alex");
    assert_eq!(ticket["request"]["conversation_id"], CHAT);
    assert_eq!(ticket["request"]["mentions"][0]["user_id"], "user-b");
    assert!(
        !pending
            .to_string()
            .contains(ticket["proof"].as_str().unwrap())
    );
    let status = json!({"operation_id":operation_id});
    assert_eq!(call(&client, "get_operation", status).await, pending);
    assert_eq!(queue(&server).await, rows);
    // The menu renders every request field in Details.
    assert!(ticket["request"].get("require_approval").is_none());
    assert!(ticket["target"]["destination"]["image_previews"][0]["rgb"].is_string());
    assert!(fake.sent().is_empty());
    assert_eq!(fake.service(|service| service.uploads), 0);

    let approve = decision(&ticket, true);
    let acknowledgement: Value = owner_request(&server.profile, &approve).await.unwrap();
    assert_eq!(acknowledgement["state"], "queued");
    assert_eq!(
        owner_request::<Value>(&server.profile, &approve).await,
        Err(Failure::ReviewExpired)
    );
    let sent = call(
        &client,
        "get_operation",
        json!({"operation_id":operation_id,"wait_seconds":2}),
    )
    .await;
    assert_eq!(sent["state"], "succeeded", "{sent}");
    assert_eq!(fake.service(|service| service.uploads), 1);
    let writes = fake.sent();
    assert_eq!(writes.len(), 1);
    assert!(writes[0]["url"].as_str().unwrap().contains("alpha"));
    assert!(writes[0]["body"].get("require_approval").is_none());
    assert!(
        writes[0]["body"]["content"]
            .as_str()
            .unwrap()
            .contains("Alex")
    );
    owner.abort();
}

#[tokio::test]
async fn another_client_recovers_the_same_proposal_after_a_lost_submission_response() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Send], true).await;
    let (port, owner) = menu::launch(&server).await;
    let token = menu::token(&server, false).await;
    let mut first = menu::connect(port, &token).await;
    let second = menu::connect(port, &token).await;
    let arguments = json!({"target":{"conversation_id":CHAT,"message_id":"m1"},
        "text":"I agree", "require_approval":true, "idempotency_key":"lost-response"});

    // Parking the tab holds the response after registration, before the client can read it.
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_freeze = Some(hold.clone());
    let submission = start_call(&first, "reply_to_message", arguments.clone()).await;
    fake.until(|script| script.hold_freeze.is_none()).await;
    let original = queue(&server).await;
    assert_eq!(original.len(), 1);
    tokio::time::timeout(Duration::from_secs(10), async {
        first.close().await.unwrap();
        assert!(submission.await_response().await.is_err());
    })
    .await
    .expect("closing the first client must end the unanswered call");
    hold.notify_one();

    let pending = call(&second, "reply_to_message", arguments).await;
    assert_eq!(pending["state"], "pending_review", "{pending}");
    assert_eq!(pending["operation_id"], original[0]["operation_id"]);
    assert_eq!(pending["review_before"], original[0]["expires"]);
    assert_eq!(queue(&server).await, original);
    assert!(fake.sent().is_empty());

    let operation_id = pending["operation_id"].as_str().unwrap();
    let ticket = preview(&server, operation_id).await.unwrap();
    let acknowledgement: Value = owner_request(&server.profile, &decision(&ticket, true))
        .await
        .unwrap();
    assert_eq!(acknowledgement["state"], "queued");
    let sent = call(
        &second,
        "get_operation",
        json!({"operation_id":operation_id,"wait_seconds":2}),
    )
    .await;
    assert_eq!(sent["state"], "succeeded", "{sent}");
    assert_eq!(fake.sent().len(), 1);
    assert!(queue(&server).await.is_empty());
    owner.abort();
}

#[tokio::test]
async fn one_approval_survives_policy_changes_before_dispatch() {
    for reenable_skip_review in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let server = fake.writable(&directory).await;
        grant(&server, Some(CHAT), &[Send], true).await;
        let (port, owner) = menu::launch(&server).await;
        let client = menu::connect(port, &menu::token(&server, false).await).await;
        let pending = call(
            &client,
            "write_message",
            json!({
                "conversation_id":CHAT, "text":"Review", "require_approval":true,
                "idempotency_key":"approved-while-busy"
            }),
        )
        .await;
        assert_eq!(pending["state"], "pending_review");
        let operation_id = pending["operation_id"].as_str().unwrap();
        let ticket = preview(&server, operation_id).await.unwrap();

        // Keep the tab busy so the owner can change the policy before dispatch starts.
        let hold = Arc::new(Notify::new());
        fake.0.lock().unwrap().hold_identity = Some(hold.clone());
        let busy = start_call(&client, "get_me", json!({})).await;
        fake.until(|script| script.hold_identity.is_none()).await;
        let acknowledgement: Value = owner_request(&server.profile, &decision(&ticket, true))
            .await
            .unwrap();
        assert_eq!(acknowledgement["state"], "queued");
        skip(&server, false);
        assert!(queue(&server).await.is_empty());
        if reenable_skip_review {
            skip(&server, true);
            assert!(queue(&server).await.is_empty());
        }
        assert!(fake.sent().is_empty());
        hold.notify_one();
        answer(busy).await;

        let sent = call(
            &client,
            "get_operation",
            json!({"operation_id":operation_id,"wait_seconds":2}),
        )
        .await;
        assert_eq!(sent["state"], "succeeded", "{sent}");
        assert_eq!(fake.sent().len(), 1);
        assert!(queue(&server).await.is_empty());
        owner.abort();
    }
}

#[tokio::test]
async fn a_full_queue_blocks_direct_sends_and_revocation_expires_the_remaining_proposals() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Send], true).await;
    let (port, owner) = menu::launch(&server).await;
    let token = menu::token(&server, false).await;
    let client = menu::connect(port, &token).await;
    let other_client = menu::connect(port, &token).await;
    let arguments = |index| {
        json!({"conversation_id":CHAT,"text":"Review","idempotency_key":format!("fill-{index}"),
        "require_approval":true})
    };
    for index in 0..16 {
        let pending = call(&client, "write_message", arguments(index)).await;
        assert_eq!(pending["state"], "pending_review");
    }
    let first = call(&client, "write_message", arguments(0)).await;
    assert_eq!(first["state"], "pending_review");
    assert_eq!(
        call(&client, "write_message", arguments(16)).await["code"],
        "queue_full"
    );
    let ordinary = json!({"conversation_id":CHAT,"text":"Routine","idempotency_key":"routine"});
    assert_eq!(
        call(&other_client, "write_message", ordinary.clone()).await["code"],
        "queue_full"
    );
    assert!(fake.sent().is_empty());
    let rows = queue(&server).await;
    assert_eq!(rows.len(), 16);
    assert_eq!(rows[0]["operation_id"], first["operation_id"]);
    let ticket = preview(&server, rows[1]["operation_id"].as_str().unwrap())
        .await
        .unwrap();
    let declined: Value = owner_request(&server.profile, &decision(&ticket, false))
        .await
        .unwrap();
    assert_eq!(declined["state"], "rejected");
    assert_eq!(
        call(&other_client, "write_message", ordinary).await["state"],
        "succeeded"
    );
    assert_eq!(queue(&server).await.len(), 15);
    assert_eq!(fake.sent().len(), 1);
    assert_eq!(fake.sent()[0]["body"]["content"], "Routine");

    edit(
        &server,
        crate::PermissionChange {
            chats: Some(Access::None),
            ..Default::default()
        },
    );
    edit(
        &server,
        crate::PermissionChange {
            chats: Some(Access::Selected([CHAT.into()].into())),
            ..Default::default()
        },
    );
    grant(&server, Some(CHAT), &[Send], true).await;
    let expired = call(&client, "write_message", arguments(0)).await;
    assert_eq!(expired["operation_id"], first["operation_id"]);
    assert_eq!(expired["state"], "expired");
    assert!(queue(&server).await.is_empty());
    assert_eq!(fake.sent().len(), 1);
    owner.abort();
}

#[tokio::test]
async fn automatic_reactions_and_read_state_leave_messages_and_deletions_for_review() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(
        &manager,
        Some(CHAT),
        &[Send, React, ReadState, Delete],
        false,
    )
    .await;
    edit(
        &manager,
        input(json!({"review_exceptions":["add_reaction","read_state"]})),
    );
    let reaction = |key: &str| {
        input(json!({"conversation_id":CHAT,"message_id":"m1","emoji":"👍","idempotency_key":key}))
    };
    let read = Intent::MarkRead(input(
        json!({"conversation_id":CHAT,"idempotency_key":"read"}),
    ));
    for action in [Intent::AddReaction(reaction("add")), read] {
        assert_eq!(manager.submit(action).await.unwrap()["state"], "succeeded");
    }
    assert_eq!(fake.sent().len(), 2);
    let version = message(&manager, "m1").await["message"]["version"].clone();
    let delete = Intent::DeleteMessage(input(
        json!({"target":{"conversation_id":CHAT,"message_id":"m1"},
        "expected_version":version,"idempotency_key":"delete"}),
    ));
    for action in [
        write("new", "Hello"),
        delete,
        reply("reply", "m1"),
        Intent::RemoveReaction(reaction("remove")),
    ] {
        assert_eq!(
            manager.submit(action).await.unwrap()["state"],
            "pending_review"
        );
    }
    assert_eq!(fake.sent().len(), 2);
    let send = manager.review().unwrap().unwrap();
    assert_eq!(
        decide(&manager, &send, true).await.unwrap()["state"],
        "succeeded"
    );
    let deletion = manager.review().unwrap().unwrap();
    assert_eq!(
        decide(&manager, &deletion, false).await.unwrap()["state"],
        "rejected"
    );
    assert_eq!(manager.review_queue().unwrap().len(), 2);
    assert_eq!(fake.sent().len(), 3);
}

#[tokio::test]
async fn owner_can_choose_a_later_request_while_teams_is_busy() {
    decide_middle_request(true).await;
}

#[tokio::test]
async fn declining_the_middle_request_leaves_both_neighbors_pending_and_sends_nothing() {
    decide_middle_request(false).await;
}

async fn decide_middle_request(approve: bool) {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let listener = tokio::spawn(crate::control::serve(server.clone()));
    let first_client = connect(&server).await;
    let second_client = connect(&server).await;
    let mut ids = Vec::new();
    for (client, key) in [
        (&first_client, "a"),
        (&second_client, "b"),
        (&first_client, "c"),
    ] {
        let pending = call(
            client,
            "write_message",
            json!({
                "conversation_id":CHAT,"text":"Similar text\nprivate tail","idempotency_key":key
            }),
        )
        .await;
        ids.push(pending["operation_id"].as_str().unwrap().to_owned());
    }
    let rows = queue(&server).await;
    assert_eq!(
        rows.iter()
            .map(|row| row["operation_id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ids
    );
    assert_eq!(rows[1]["context"], "Similar text");
    assert_eq!(rows[1]["title"], "Synthetic group");
    for secret in ["proof", "private tail", "recipients", "account"] {
        assert!(!json!(rows).to_string().contains(secret));
    }
    let middle_preview = preview(&server, &ids[1]).await.unwrap();
    assert_eq!(middle_preview["operation_id"], ids[1]);
    if !approve {
        let response: Value = owner_request(&server.profile, &decision(&middle_preview, false))
            .await
            .unwrap();
        assert_eq!(response["operation_id"], ids[1]);
        assert_eq!(response["state"], "rejected");
        assert_eq!(queue(&server).await, vec![rows[0].clone(), rows[2].clone()]);
        assert!(preview(&server, &ids[1]).await.is_none());
        assert!(fake.sent().is_empty());
        listener.abort();
        return;
    }
    let gate = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_send = Some(gate.clone());
    let approve = decision(&middle_preview, true);
    let response: Value = owner_request(&server.profile, &approve).await.unwrap();
    assert_eq!(response["operation_id"], ids[1]);
    assert_eq!(response["state"], "queued");
    fake.until(|script| script.hold_send.is_none()).await;
    assert!(preview(&server, &ids[1]).await.is_none());
    assert_eq!(
        owner_request::<Value>(&server.profile, &approve).await,
        Err(Failure::ReviewExpired)
    );
    let remaining = queue(&server).await;
    assert_eq!(remaining, vec![rows[0].clone(), rows[2].clone()]);
    let last_preview = preview(&server, &ids[2]).await.unwrap();
    let rejected: Value = owner_request(&server.profile, &decision(&last_preview, false))
        .await
        .unwrap();
    assert_eq!(rejected["state"], "rejected");
    assert_eq!(queue(&server).await, vec![rows[0].clone()]);
    gate.notify_one();
    let sent = call(
        &second_client,
        "get_operation",
        json!({"operation_id":ids[1],"wait_seconds":2}),
    )
    .await;
    assert_eq!(sent["state"], "succeeded");
    assert_eq!(fake.sent().len(), 1);
    listener.abort();
}

#[tokio::test]
async fn renaming_a_chat_does_not_invalidate_a_reaction_to_the_same_message() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[React], false).await;
    manager
        .submit(Intent::AddReaction(input(json!({
            "conversation_id":CHAT, "message_id":"m1", "emoji":"👍", "idempotency_key":"reaction"
        }))))
        .await
        .unwrap();
    let preview = manager.review().unwrap().unwrap();
    assert_eq!(preview["recipient"]["name"], "Synthetic group");
    fake.service(|service| service.untitled_chat_type = Some("Chat"));
    let result = decide(&manager, &preview, true).await.unwrap();
    assert_eq!(result["state"], "succeeded");
    assert_eq!(result["message_id"], "m1");
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test]
async fn renaming_a_chat_keeps_the_reviewed_read_horizon() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[ReadState], false).await;
    manager
        .submit(Intent::MarkRead(input(json!({
            "conversation_id":CHAT, "idempotency_key":"read"
        }))))
        .await
        .unwrap();
    let preview = manager.review().unwrap().unwrap();
    assert_eq!(preview["recipient"]["name"], "Synthetic group");
    fake.service(|service| service.untitled_chat_type = Some("Chat"));
    let result = decide(&manager, &preview, true).await.unwrap();
    assert_eq!(result["state"], "succeeded");
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test]
async fn review_lists_the_time_of_the_latest_message_for_read_and_unread() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[ReadState], false).await;
    manager
        .submit(Intent::MarkRead(input(json!({
            "conversation_id":CHAT, "idempotency_key":"read"
        }))))
        .await
        .unwrap();
    manager
        .submit(Intent::MarkUnread(input(json!({
            "conversation_id":CHAT, "idempotency_key":"unread"
        }))))
        .await
        .unwrap();
    let rows = manager.review_queue().unwrap();
    assert_eq!(rows.len(), 2);
    for row in rows {
        assert_eq!(row["last_message_at"], "2026-03-01T10:00:00Z");
    }
}

#[tokio::test]
async fn automatic_read_horizon_skips_the_member_lookup_for_review() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    fake.service(|service| service.untitled_chat_type = Some("Chat"));
    grant(&manager, Some(CHAT), &[ReadState], true).await;
    let result = manager
        .submit(Intent::MarkRead(input(json!({
            "conversation_id":CHAT, "idempotency_key":"automatic"
        }))))
        .await
        .unwrap();
    assert_eq!(result["state"], "succeeded");
    assert_eq!(fake.sent().len(), 1);
    assert!(
        !fake
            .0
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|url| url.contains("/api/csa/"))
    );
}

#[tokio::test]
async fn turning_review_back_on_during_submission_identifies_the_untitled_chat() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    fake.service(|service| service.untitled_chat_type = Some("Chat"));
    grant(&manager, Some(CHAT), &[ReadState], true).await;
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    let submitter = manager.clone();
    let pending = tokio::spawn(async move {
        submitter
            .submit(Intent::MarkRead(input(json!({
                "conversation_id":CHAT, "idempotency_key":"interrupted"
            }))))
            .await
    });
    fake.until(|script| script.hold_identity.is_none()).await;
    skip(&manager, false);
    hold.notify_one();
    assert_eq!(pending.await.unwrap().unwrap()["state"], "pending_review");
    let row = manager.review_queue().unwrap().pop().unwrap();
    assert!(row["title"].as_str().unwrap().contains(CHAT));
    let preview = manager.review().unwrap().unwrap();
    assert_eq!(preview["recipient"]["name"], row["title"]);
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn personal_actions_name_untitled_chats_without_binding_their_roster() {
    check_personal_review("OneToOneChat", "person").await;
    check_personal_review("Chat", "group").await;
}

async fn check_personal_review(thread: &'static str, kind: &str) {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    fake.service(|service| {
        service.untitled_chat_type = Some(thread);
        service.messages.insert("100".into(), raw("100", "Saved"));
    });
    grant(&manager, Some(CHAT), &[Save, ReadState], false).await;
    manager
        .submit(Intent::MarkRead(input(json!({
            "conversation_id":CHAT, "idempotency_key":"read"
        }))))
        .await
        .unwrap();
    manager
        .submit(Intent::SaveMessage(input(json!({
            "target":{"conversation_id":CHAT, "message_id":"100"}, "idempotency_key":"save"
        }))))
        .await
        .unwrap();
    let rows = manager.review_queue().unwrap();
    assert_eq!(rows.len(), 2);
    for row in rows {
        let item = manager
            .preview(row["operation_id"].as_str().unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(row["kind"], kind);
        assert_eq!(row["title"], "Alex");
        assert_eq!(item["recipient"], json!({"kind":kind,"name":"Alex"}));
        assert!(item["target"]["destination"].get("recipients").is_none());
    }
    let read = manager.review().unwrap().unwrap();
    fake.service(|service| service.extra_member = true);
    assert_eq!(
        decide(&manager, &read, true).await.unwrap()["state"],
        "succeeded"
    );
}

#[tokio::test]
async fn activity_review_distinguishes_mentions_without_exposing_them_in_operation_status() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    super::super::activity::grant(&manager, crate::profile::ActivityAccess::Scoped).await;
    grant(&manager, Some(CHAT), &[Notification], false).await;
    for (id, actor, excerpt) in [("notice", "Sam", "Ready?"), ("second", "Ari", "Lunch?")] {
        let operation = manager
            .submit(Intent::MarkNotificationRead(input(json!({
                "conversation_id":CHAT, "notification_id":id, "idempotency_key":id
            }))))
            .await
            .unwrap();
        let row = manager.review_queue().unwrap().pop().unwrap();
        assert_eq!(row["title"], actor);
        assert_eq!(row["context"], excerpt);
        let id = operation["operation_id"].as_str().unwrap();
        let item = manager.preview(id).unwrap().unwrap();
        assert_eq!(item["recipient"]["name"], actor);
        assert_eq!(item["activity"]["excerpt"], excerpt);
        assert!(item["activity"]["time"].is_string());
        let status = manager.operation(id).await.unwrap().to_string();
        assert!(!status.contains(actor) && !status.contains(excerpt));
    }
}

#[tokio::test]
async fn identical_messages_to_unnamed_direct_chats_show_distinct_peers() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    edit(
        &manager,
        crate::PermissionChange {
            chats: Some(Access::Selected([CHAT.into(), OTHER.into()].into())),
            ..Default::default()
        },
    );
    for (chat, peer) in [(CHAT, "user-b"), (OTHER, "user-c")] {
        grant(&manager, Some(chat), &[Send], false).await;
        fake.answer(
            "/conversations/",
            json!({
                "id":chat, "threadProperties":{"productThreadType":"OneToOneChat"}
            }),
        );
        fake.answer(
            "/api/csa/",
            json!({"id":chat,"members":[
                {"mri":"8:orgid:user-a","displayName":"Sample User"},
                {"mri":format!("8:orgid:{peer}"),"displayName":null}
            ]}),
        );
        manager
            .submit(Intent::WriteMessage(input(json!({
                "conversation_id":chat,"text":"Same message","idempotency_key":peer
            }))))
            .await
            .unwrap();
    }
    fake.done();
    let rows = manager.review_queue().unwrap();
    assert_eq!(rows.len(), 2);
    for (row, peer) in rows.iter().zip(["user-b", "user-c"]) {
        assert_eq!(row["title"], peer);
        let preview = manager
            .preview(row["operation_id"].as_str().unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(preview["recipient"], json!({"kind":"person","name":peer}));
    }
}

#[tokio::test]
async fn personal_review_uses_the_unnamed_peer_without_binding_the_roster() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    grant(&manager, Some(CHAT), &[ReadState], false).await;
    fake.answer(
        "/conversations/",
        json!({
            "id":CHAT, "threadProperties":{"productThreadType":"OneToOneChat"},
            "lastMessage":{"id":"m1","originalarrivaltime":"2026-03-01T10:00:00Z"}
        }),
    );
    fake.answer(
        "/api/csa/",
        json!({"id":CHAT,"members":[
            {"mri":"8:orgid:user-a","displayName":"Sample User"},
            {"mri":"8:orgid:user-b","displayName":null}
        ]}),
    );
    manager
        .submit(Intent::MarkRead(input(json!({
            "conversation_id":CHAT, "idempotency_key":"read"
        }))))
        .await
        .unwrap();
    fake.done();
    let row = manager.review_queue().unwrap().pop().unwrap();
    assert_eq!(row["title"], "user-b");
    let preview = manager.review().unwrap().unwrap();
    assert_eq!(preview["recipient"]["name"], "user-b");
    assert!(preview["target"]["destination"].get("recipients").is_none());
}

#[tokio::test]
async fn changed_one_to_one_recipient_never_sends_even_with_the_same_name() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    fake.service(|service| service.untitled_chat_type = Some("OneToOneChat"));
    grant(&manager, Some(CHAT), &[Send], false).await;
    manager.submit(write("direct", "Private")).await.unwrap();
    let preview = manager.review().unwrap().unwrap();
    assert_eq!(preview["recipient"], json!({"kind":"person","name":"Alex"}));
    fake.service(|service| service.changed_peer = true);
    assert_eq!(
        decide(&manager, &preview, true).await,
        Err(Failure::TargetChanged)
    );
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn send_to_a_group_after_a_membership_change_but_keep_explicit_mentions_valid() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], false).await;
    manager.submit(write("b", "hello")).await.unwrap();
    let ticket = manager.review().unwrap().unwrap();
    fake.service(|service| service.extra_member = true);
    assert_eq!(
        decide(&manager, &ticket, true).await.unwrap()["state"],
        "succeeded"
    );
    manager
        .submit(Intent::WriteMessage(input(json!({
            "conversation_id":CHAT,"idempotency_key":"personal","text":"Hello @Alex",
            "mentions":[{"name":"Alex","user_id":"user-c"}]
        }))))
        .await
        .unwrap();
    let mentioned = manager.review().unwrap().unwrap();
    fake.service(|service| service.extra_member = false);
    assert_eq!(
        decide(&manager, &mentioned, true).await,
        Err(Failure::AccessDenied)
    );
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test]
async fn reply_quotes_current_original_and_requires_the_same_message() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], false).await;
    manager.submit(reply("c", "m1")).await.unwrap();
    let ticket = manager.review().unwrap().unwrap();
    fake.service(|service| service.messages.get_mut("m1").unwrap()["content"] = json!("Friday"));
    assert_eq!(
        decide(&manager, &ticket, true).await.unwrap()["state"],
        "succeeded"
    );
    let requests = fake.sent();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["method"], "POST");
    let url = requests[0]["url"].as_str().unwrap();
    assert!(
        percent_encoding::percent_decode_str(url)
            .decode_utf8()
            .unwrap()
            .ends_with(&format!("/conversations/{CHAT}/messages"))
    );
    let html = requests[0]["body"]["content"].as_str().unwrap();
    let (quote, reply_text) = html.split_once("</blockquote>").unwrap();
    assert!(quote.starts_with("<blockquote ") && quote.contains("itemid=\"m1\""));
    assert!(quote.contains("<p itemprop=\"preview\">Friday</p>"));
    assert_eq!(reply_text, "replying");
    fake.service(|service| service.messages.get_mut("m1").unwrap()["content"] = json!("Monday"));
    manager
        .operation(ticket["operation_id"].as_str().unwrap())
        .await
        .unwrap();
    manager.submit(reply("missing", "m1")).await.unwrap();
    let another = manager.review().unwrap().unwrap();
    fake.service(|service| {
        service.messages.remove("m1");
    });
    assert_eq!(
        decide(&manager, &another, true).await,
        Err(Failure::NotFound)
    );
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn tied_arrivals_stay_in_order_and_expiry_never_redirects_a_selection() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send, React], false).await;
    let first = manager
        .submit(write("first", "Same message"))
        .await
        .unwrap();
    let reaction = manager
        .submit(Intent::AddReaction(input(json!({
            "conversation_id":CHAT, "message_id":"m1", "emoji":"👍", "idempotency_key":"second"
        }))))
        .await
        .unwrap();
    tokio::time::advance(Duration::from_secs(1)).await;
    let third = manager
        .submit(write("third", "Same message"))
        .await
        .unwrap();
    let selected = first["operation_id"].as_str().unwrap();
    let stale = manager.preview(selected).unwrap().unwrap();
    let rows = manager.review_queue().unwrap();
    assert_eq!(first["created_at"], reaction["created_at"]);
    for (row, item) in rows.iter().zip([&first, &reaction]) {
        assert_eq!(row["expires"], first["review_before"]);
        assert_eq!(item["review_before"], row["expires"]);
        let id = item["operation_id"].as_str().unwrap();
        assert_eq!(
            manager.preview(id).unwrap().unwrap()["expires"],
            row["expires"]
        );
    }
    assert_eq!(rows[0]["operation_id"], first["operation_id"]);
    assert_eq!(rows[1]["operation_id"], reaction["operation_id"]);
    assert_eq!(rows[2]["operation_id"], third["operation_id"]);
    assert_eq!(rows[1]["title"], "Synthetic group");
    assert_eq!(rows[1]["kind"], "group");
    assert_eq!(rows[1]["tool"], "add_reaction");
    assert!(rows[1]["context"].as_str().unwrap().contains("👍"));
    tokio::time::advance(Duration::from_secs(299)).await;
    assert!(manager.preview(selected).unwrap().is_none());
    let OwnerCommand::RecordDecision(input) = decision(&stale, true) else {
        unreachable!()
    };
    assert_eq!(manager.acknowledge(&input), Err(Failure::ReviewExpired));
    assert_eq!(manager.review_queue().unwrap(), vec![rows[2].clone()]);
    for item in [first, reaction] {
        let expired = manager
            .operation(item["operation_id"].as_str().unwrap())
            .await
            .unwrap();
        assert_eq!(expired["state"], "expired");
        assert_eq!(expired["error"], "review_expired");
    }
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn channel_post_keeps_its_address_when_membership_changes() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHANNEL), &[Send], false).await;
    manager.submit(Intent::PostToChannel(input(json!({
        "conversation_id":CHANNEL, "subject":"Tests", "text":"Ready", "idempotency_key":"channel"
    })))).await.unwrap();
    let ticket = manager.review().unwrap().unwrap();
    let rows = manager.review_queue().unwrap();
    assert_eq!(rows[0]["kind"], "channel");
    assert_eq!(rows[0]["context"], "Tests");
    fake.service(|service| service.scheduled.solo = true);
    let response = decide(&manager, &ticket, true).await.unwrap();
    assert_eq!(response["state"], "succeeded");
    assert_eq!(response["conversation_id"], CHANNEL);
    let sent = fake.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["body"]["subject"], "Tests");
}

#[tokio::test]
async fn owner_decisions_blocked_by_a_journal_writer_must_still_beat_delivery() {
    for approve in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let server = fake.writable(&directory).await;
        grant(&server, Some(CHAT), &[Send, Permission::Schedule], false).await;
        let (_, owner) = menu::launch(&server).await;
        let client = connect(&server).await;
        let delivery = (chrono::Utc::now() + chrono::Duration::minutes(1))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let arguments = json!({"conversation_id":CHAT,"text":"Review","send_at":delivery,
            "idempotency_key":"decision"});
        let pending = call(&client, "schedule_message", arguments.clone()).await;
        assert_eq!(pending["state"], "pending_review", "{pending}");
        let id = pending["operation_id"].as_str().unwrap();
        let ticket = preview(&server, id).await.unwrap();
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(59)).await;
        let writer = rusqlite::Connection::open(server.profile.file("operations.sqlite3")).unwrap();
        writer.execute_batch("BEGIN IMMEDIATE").unwrap();
        // SQLite blocks the runtime thread. Let the clock run during the last
        // second and release the isolated writer from another thread.
        tokio::time::resume();
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1200));
            writer.execute_batch("ROLLBACK").unwrap();
        });
        let OwnerCommand::RecordDecision(mut input) = decision(&ticket, approve) else {
            unreachable!()
        };
        input.feedback = Some("Late comment".into());
        let result =
            owner_request::<Value>(&server.profile, &OwnerCommand::RecordDecision(input)).await;
        release.join().unwrap();
        assert_eq!(result, Err(Failure::ReviewExpired));
        let expired = call(
            &client,
            "get_operation",
            json!({"operation_id":id,
            "feedback_key":pending["feedback_key"]}),
        )
        .await;
        assert_eq!(expired["state"], "expired");
        assert_eq!(expired["error"], "schedule_expired");
        assert!(expired.get("review_decision").is_none());
        assert!(expired.get("feedback").is_none());
        assert!(expired.get("receipt_code").is_none());
        assert_eq!(call(&client, "schedule_message", arguments).await, expired);
        assert!(queue(&server).await.is_empty());
        assert!(fake.sent().is_empty());
        owner.abort();
    }
}

#[tokio::test]
async fn a_reader_blocking_journal_commit_cannot_delay_dispatch_past_the_deadline() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[React], false).await;
    let (_, owner) = menu::launch(&server).await;
    let client = connect(&server).await;
    let pending = call(
        &client,
        "add_reaction",
        json!({
            "conversation_id":CHAT,"message_id":"m1","emoji":"👍","idempotency_key":"reader"
        }),
    )
    .await;
    let id = pending["operation_id"].as_str().unwrap();
    let ticket = preview(&server, id).await.unwrap();
    let target = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_target = Some(target.clone());
    let approved: Value = owner_request(&server.profile, &decision(&ticket, true))
        .await
        .unwrap();
    assert_eq!(approved["state"], "queued");
    fake.until(|script| script.hold_target.is_none()).await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(29)).await;
    let reader = rusqlite::Connection::open(server.profile.file("operations.sqlite3")).unwrap();
    reader.execute_batch("BEGIN").unwrap();
    // Reading the schema holds a shared lock without inspecting any operation.
    reader
        .query_row("SELECT count(*) FROM sqlite_schema", [], |_| Ok(()))
        .unwrap();
    tokio::time::resume();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(1200));
        reader.execute_batch("ROLLBACK").unwrap();
    });
    let parks = fake.0.lock().unwrap().idle.len();
    target.notify_one();
    fake.until(|script| script.idle.len() > parks).await;
    release.join().unwrap();
    let outcome = call(&client, "get_operation", json!({"operation_id":id})).await;
    assert_eq!(outcome["state"], "expired", "{outcome}");
    assert_eq!(outcome["error"], "dispatch_expired");
    assert_eq!(outcome["review_decision"], "approved");
    assert!(fake.sent().is_empty());
    owner.abort();
}
