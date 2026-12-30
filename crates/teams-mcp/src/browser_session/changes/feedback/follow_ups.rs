//! Script the assistant's side of #39. Only the client interprets a private comment.
use super::*;
use rmcp::RoleClient;
use rmcp::service::Peer;

const PIN: &str = "Once this is posted, propose pinning it.";

#[derive(Default)]
struct Assistant {
    attempts: Vec<&'static str>,
}

impl Assistant {
    async fn observe(&mut self, client: &Peer<RoleClient>, result: &Value) -> Option<Value> {
        let comment = result["feedback"].as_str()?;
        let acknowledgement = json!({"operation_id":result["operation_id"],
            "receipt_code":result["receipt_code"]});
        assert_eq!(
            call(client, "acknowledge_feedback", acknowledgement).await["acknowledged"],
            true
        );
        if result["state"] != "succeeded" || !self.attempts.is_empty() {
            return None;
        }
        let target = json!({"conversation_id":result["conversation_id"],
            "message_id":result["message_id"],"thread_root_id":result["thread_root_id"]});
        let (tool, arguments) = match comment {
            PIN => (
                "pin_message",
                json!({"target":target, "idempotency_key":"follow-up"}),
            ),
            "Edit it once sent" => {
                let current = call(client, "get_message", target.clone()).await;
                let version = current["message"]["version"].as_str().unwrap();
                (
                    "edit_message",
                    json!({"target":target, "expected_version":version,
                    "text":"First. Second.", "idempotency_key":"follow-up"}),
                )
            }
            _ => return None,
        };
        self.attempts.push(tool);
        Some(call(client, tool, arguments).await)
    }
}

async fn propose_post(client: &Peer<RoleClient>) -> Value {
    let post = call(
        client,
        "post_to_channel",
        json!({
            "conversation_id":CHANNEL, "text":"News", "idempotency_key":"publish"
        }),
    )
    .await;
    assert_eq!(post["state"], "pending_review");
    post
}

fn approve(server: &Arc<Manager>, write: &Value, comment: &str) {
    let ticket = server
        .preview(write["operation_id"].as_str().unwrap())
        .unwrap()
        .unwrap();
    let receipt = server
        .acknowledge(&input(json!({
            "operation_id":write["operation_id"], "proof":ticket["proof"],
            "approve":true, "feedback":comment
        })))
        .unwrap();
    assert_eq!(receipt["state"], "queued");
}

#[tokio::test(start_paused = true)]
async fn delayed_post_waits_through_timeout_before_one_pin() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHANNEL), &[Send, Pin], false).await;
    fake.service(|service| service.channel_post_id = Some("10"));
    let client = client::connect(&server).await;
    let mut assistant = Assistant::default();
    let post = propose_post(&client).await;
    let gate = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_send = Some(gate.clone());
    approve(&server, &post, PIN);
    fake.until(|script| script.hold_send.is_none()).await;
    let mut wait = lookup(&post);
    wait["wait_seconds"] = json!(2);
    let timeout = call(&client, "get_operation", wait).await;
    assert_eq!(
        timeout,
        json!({"code":"request_timeout","session_lost":false,"reason":"wait_timeout"})
    );
    assert!(assistant.observe(&client, &timeout).await.is_none());
    assert!(assistant.attempts.is_empty() && server.review_queue().unwrap().is_empty());
    assert_eq!(fake.sent().len(), 1);
    gate.notify_one();
    let published = call(&client, "get_operation", lookup(&post)).await;
    assert_eq!(published["state"], "succeeded");
    assert_eq!(published["feedback"], PIN);
    let pin = assistant.observe(&client, &published).await.unwrap();
    let repeated = call(&client, "get_operation", lookup(&post)).await;
    assert!(assistant.observe(&client, &repeated).await.is_none());
    assert_eq!(assistant.attempts, ["pin_message"]);
    assert_eq!(pin["state"], "pending_review");
    assert_ne!(post["operation_id"], pin["operation_id"]);
    assert_eq!(pin["conversation_id"], CHANNEL);
    assert_eq!(pin["message_id"], "10");
    assert_eq!(pin["thread_root_id"], "10");
    assert_eq!(server.review_queue().unwrap().len(), 1);
    assert_eq!(fake.sent().len(), 1);
    approve(&server, &pin, "");
    assert_eq!(
        call(&client, "get_operation", lookup(&pin)).await["state"],
        "succeeded"
    );
    assert_eq!(fake.sent().len(), 2);
    assert!(
        fake.sent()[1]["url"]
            .as_str()
            .unwrap()
            .ends_with("/posts/10/pin")
    );
}

#[tokio::test(start_paused = true)]
async fn unsuccessful_post_stops_the_pin_even_with_approved_feedback() {
    for (status, expected) in [
        (Some(403), "failed"),
        (Some(503), "unknown"),
        (None, "expired"),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let server = fake.writable(&directory).await;
        grant(&server, Some(CHANNEL), &[Send, Pin], false).await;
        let client = client::connect(&server).await;
        let post = propose_post(&client).await;
        if let Some(status) = status {
            fake.service(|service| service.reject_write = Some(status));
            approve(&server, &post, PIN);
        } else {
            // Keep the tab occupied until the approved post expires in the queue.
            tokio::time::advance(Duration::from_secs(299)).await;
            let hold = Arc::new(Notify::new());
            fake.0.lock().unwrap().hold_identity = Some(hold.clone());
            let busy = client::start_call(&client, "get_me", json!({})).await;
            fake.until(|script| script.hold_identity.is_none()).await;
            approve(&server, &post, PIN);
            // The late approval has its own 30 seconds to start. Split the
            // wait so the identity check stays within its service timeout.
            tokio::time::advance(Duration::from_secs(15)).await;
            let freeze = Arc::new(Notify::new());
            fake.0.lock().unwrap().hold_freeze = Some(freeze.clone());
            hold.notify_one();
            fake.until(|script| script.hold_freeze.is_none()).await;
            tokio::time::advance(Duration::from_secs(15)).await;
            freeze.notify_one();
            client::answer(busy).await;
        }
        let mut assistant = Assistant::default();
        for _ in 0..2 {
            let result = call(&client, "get_operation", lookup(&post)).await;
            assert_eq!(result["state"], expected, "{result}");
            if expected == "expired" {
                assert_eq!(result["error"], "dispatch_expired");
            }
            assert_eq!(result["review_decision"], "approved");
            assert_eq!(result["feedback"], PIN);
            assert!(assistant.observe(&client, &result).await.is_none());
        }
        assert!(assistant.attempts.is_empty());
        assert_eq!(server.review_page().unwrap()["receipt"]["received"], true);
        assert!(server.review_queue().unwrap().is_empty());
        assert_eq!(fake.sent().len(), usize::from(status.is_some()));
    }
}

#[tokio::test(start_paused = true)]
async fn unconfirmed_publication_at_the_confirmation_deadline_stops_the_pin() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHANNEL), &[Send, Pin], false).await;
    let client = client::connect(&server).await;
    let post = propose_post(&client).await;
    // The publication completes, but the client cannot verify it before the deadline.
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_freeze = Some(hold.clone());
    approve(&server, &post, PIN);
    fake.until(|script| script.hold_freeze.is_none()).await;
    tokio::time::advance(Duration::from_secs(58)).await;
    let mut wait = lookup(&post);
    wait["wait_seconds"] = json!(30);
    let result = call(&client, "get_operation", wait).await;
    assert_eq!(
        result,
        json!({"code":"request_timeout","session_lost":false,"reason":"confirmation_timeout"})
    );
    let mut assistant = Assistant::default();
    assert!(assistant.observe(&client, &result).await.is_none());
    hold.notify_one();
    assert!(assistant.attempts.is_empty() && server.review_queue().unwrap().is_empty());
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test]
async fn approved_message_changes_only_on_explicit_edit_after_success() {
    for comment in ["Shorten it", "Edit it once sent"] {
        let directory = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let server = fake.writable(&directory).await;
        grant(&server, Some(CHAT), &[Send, Edit], false).await;
        let client = client::connect(&server).await;
        let mut assistant = Assistant::default();
        let original = call(
            &client,
            "write_message",
            json!({
                "conversation_id":CHAT,"text":"First. Second. Third.","idempotency_key":"send"
            }),
        )
        .await;
        approve(&server, &original, comment);
        let sent = call(&client, "get_operation", lookup(&original)).await;
        assert_eq!(sent["state"], "succeeded");
        assert_eq!(sent["feedback"], comment);
        let next = assistant.observe(&client, &sent).await;
        assert_eq!(server.review_page().unwrap()["receipt"]["received"], true);
        assert_eq!(fake.sent().len(), 1);
        assert_eq!(fake.sent()[0]["body"]["content"], "First. Second. Third.");
        if comment == "Shorten it" {
            assert!(next.is_none() && assistant.attempts.is_empty());
            assert!(server.review_queue().unwrap().is_empty());
            continue;
        }
        let edit = next.expect("the assistant must propose a separate edit");
        assert_eq!(assistant.attempts, ["edit_message"]);
        assert_eq!(edit["state"], "pending_review");
        assert_ne!(edit["operation_id"], sent["operation_id"]);
        assert_eq!(edit["message_id"], sent["message_id"]);
        assert_eq!(edit["conversation_id"], CHAT);
        approve(&server, &edit, "");
        let edited = call(&client, "get_operation", lookup(&edit)).await;
        assert_eq!(edited["state"], "succeeded");
        assert_eq!(fake.sent().len(), 2);
        assert_eq!(fake.sent()[1]["method"], "PUT");
        assert_eq!(fake.sent()[1]["body"]["content"], "First. Second.");
    }
}
