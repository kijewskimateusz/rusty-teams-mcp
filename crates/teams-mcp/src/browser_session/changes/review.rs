use super::client::{call, connect};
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
        operation_id: ticket["operation_id"].as_str().unwrap().into(),
        proof: ticket["proof"].as_str().unwrap().into(),
        approve,
    })
}

#[tokio::test]
async fn owner_can_choose_a_later_request_while_teams_is_busy() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let listener = tokio::spawn(crate::control::serve(server.clone(), None));
    let first = connect(&server).await;
    let second = connect(&server).await;
    let mut ids = Vec::new();
    for (client, key) in [(&first, "a"), (&second, "b"), (&first, "c")] {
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
            .map(|r| r["operation_id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ids
    );
    assert_eq!(rows[1]["context"], "Similar text");
    assert_eq!(rows[1]["title"], "Synthetic group");
    for secret in ["proof", "private tail", "recipients", "account"] {
        assert!(!json!(rows).to_string().contains(secret));
    }
    let b = preview(&server, &ids[1]).await.unwrap();
    assert_eq!(b["operation_id"], ids[1]);
    let gate = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_send = Some(gate.clone());
    let approve = decision(&b, true);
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
    let c = preview(&server, &ids[2]).await.unwrap();
    let rejected: Value = owner_request(&server.profile, &decision(&c, false))
        .await
        .unwrap();
    assert_eq!(rejected["state"], "rejected");
    assert_eq!(queue(&server).await, vec![rows[0].clone()]);
    gate.notify_one();
    let sent = call(
        &second,
        "get_operation",
        json!({"operation_id":ids[1],"wait_seconds":2}),
    )
    .await;
    assert_eq!(sent["state"], "succeeded");
    assert_eq!(fake.sent().len(), 1);
    listener.abort();
}

#[tokio::test]
async fn send_to_a_group_after_a_membership_change_but_keep_explicit_mentions_valid() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], false).await;
    manager.submit(write("b", "hello")).await.unwrap();
    let ticket = manager.review().unwrap().unwrap();
    fake.service(|s| s.extra_member = true);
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
    fake.service(|s| s.extra_member = false);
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
    fake.service(|s| s.messages.get_mut("m1").unwrap()["content"] = json!("Friday"));
    assert_eq!(
        decide(&manager, &ticket, true).await.unwrap()["state"],
        "succeeded"
    );
    let requests = fake.sent();
    let html = requests[0]["body"]["content"].as_str().unwrap();
    assert!(html.contains("Friday") && html.contains("replying") && html.contains("itemid=\"m1\""));
    fake.service(|s| s.messages.get_mut("m1").unwrap()["content"] = json!("Monday"));
    manager
        .operation(ticket["operation_id"].as_str().unwrap())
        .await
        .unwrap();
    manager.submit(reply("missing", "m1")).await.unwrap();
    let another = manager.review().unwrap().unwrap();
    fake.service(|s| {
        s.messages.remove("m1");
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
    let third = manager
        .submit(write("third", "Same message"))
        .await
        .unwrap();
    let selected = first["operation_id"].as_str().unwrap();
    let stale = manager.preview(selected).unwrap().unwrap();
    let rows = manager.review_queue().unwrap();
    assert_eq!(first["created_at"], third["created_at"]);
    assert_eq!(rows[0]["operation_id"], first["operation_id"]);
    assert_eq!(rows[1]["operation_id"], reaction["operation_id"]);
    assert_eq!(rows[2]["operation_id"], third["operation_id"]);
    assert_eq!(rows[1]["title"], "Synthetic group");
    assert_eq!(rows[1]["kind"], "group");
    assert_eq!(rows[1]["tool"], "add_reaction");
    assert!(rows[1]["context"].as_str().unwrap().contains("👍"));
    tokio::time::advance(Duration::from_secs(301)).await;
    assert!(manager.preview(selected).unwrap().is_none());
    let OwnerCommand::RecordDecision(input) = decision(&stale, true) else {
        unreachable!()
    };
    assert_eq!(manager.acknowledge(&input), Err(Failure::ReviewExpired));
    assert_eq!(manager.review_queue().unwrap(), vec![rows[1].clone()]);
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
    fake.service(|s| s.scheduled.solo = true);
    let response = decide(&manager, &ticket, true).await.unwrap();
    assert_eq!(response["state"], "succeeded");
    assert_eq!(response["conversation_id"], CHANNEL);
    let sent = fake.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["body"]["subject"], "Tests");
}
