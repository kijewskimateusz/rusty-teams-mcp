mod follow_ups;
use super::client::{call, http_clients};
use super::*;
use crate::control::owner_request;

fn reply(key: &str) -> Value {
    json!({"target":{"conversation_id":CHAT,"message_id":"m1"},
        "text":"First. Second. Third.","idempotency_key":key})
}

async fn review(server: &Manager, write: &Value, approve: bool, feedback: &str) -> Result<Value> {
    let id = write["operation_id"].as_str().unwrap();
    let ticket: Value = owner_request(&server.profile, &OwnerCommand::Preview(id.into())).await?;
    let decision = input(json!({"operation_id":id, "proof":ticket["proof"],
        "approve":approve,"feedback":feedback}));
    owner_request(&server.profile, &OwnerCommand::RecordDecision(decision)).await
}

#[tokio::test]
async fn declined_reply_returns_feedback_only_to_the_requester() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let owner = tokio::spawn(crate::control::serve(server.clone()));
    let (requesting_client, other_client, http) = http_clients(&server).await;
    let pending = call(&requesting_client, "reply_to_message", reply("first")).await;
    let id = &pending["operation_id"];
    assert!(pending["feedback_key"].is_string(), "{pending}");
    let retry = call(&other_client, "reply_to_message", reply("first")).await;
    assert_eq!(retry["operation_id"], *id);
    assert!(retry.get("feedback_key").is_none());
    review(&server, &pending, false, "Shorten to two sentences")
        .await
        .unwrap();
    let plain = call(&other_client, "get_operation", json!({"operation_id":id})).await;
    assert_eq!(plain["review_decision"], "declined");
    assert_eq!(plain["state"], "rejected");
    assert!(plain.get("feedback").is_none());
    let keyed = json!({"operation_id":id,"feedback_key":pending["feedback_key"]});
    let result = call(&requesting_client, "get_operation", keyed).await;
    assert_eq!(result["feedback"], "Shorten to two sentences");
    assert_eq!(result["review_decision"], "declined");
    assert!(fake.sent().is_empty());
    owner.abort();
    http.abort();
}

fn lookup(write: &Value) -> Value {
    json!({"operation_id":write["operation_id"],"feedback_key":write["feedback_key"]})
}

async fn page(server: &Manager) -> Value {
    owner_request(&server.profile, &input(json!("review_page")))
        .await
        .unwrap()
}

#[tokio::test]
async fn only_acknowledging_the_latest_comment_marks_it_received() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let owner = tokio::spawn(crate::control::serve(server.clone()));
    let (first_client, second_client, http) = http_clients(&server).await;
    let first = call(&first_client, "reply_to_message", reply("first")).await;
    let second = call(&second_client, "reply_to_message", reply("second")).await;
    review(&server, &second, false, "Too formal").await.unwrap();
    review(&server, &first, false, "Too long").await.unwrap();
    let first_feedback = call(&first_client, "get_operation", lookup(&first)).await;
    let second_feedback = call(&second_client, "get_operation", lookup(&second)).await;
    assert!(first_feedback["receipt_code"].is_string());
    assert_ne!(first_feedback["receipt_code"], first["feedback_key"]);
    assert_eq!(first_feedback["feedback"], "Too long");
    assert_eq!(second_feedback["feedback"], "Too formal");
    for (operation, other) in [(&first, &second), (&second, &first)] {
        let arguments = json!({"operation_id":operation["operation_id"],
            "feedback_key":other["feedback_key"]});
        let request = rmcp::model::CallToolRequestParams::new("get_operation")
            .with_arguments(arguments.as_object().unwrap().clone());
        let reply = first_client.call_tool(request).await.unwrap();
        let ordinary = call(
            &first_client,
            "get_operation",
            json!({"operation_id":operation["operation_id"]}),
        )
        .await;
        assert_eq!(ordinary["state"], "rejected");
        assert_eq!(reply.structured_content.as_ref().unwrap(), &ordinary);
        let text = &reply.content[0].as_text().unwrap().text;
        assert_eq!(serde_json::from_str::<Value>(text).unwrap(), ordinary);
        for private in ["feedback", "feedback_key", "receipt_code"] {
            assert!(ordinary.get(private).is_none());
        }
    }
    let ack = |write: &Value, answer: &Value| json!({"operation_id":write["operation_id"],"receipt_code":answer["receipt_code"]});
    let wrong = call(
        &first_client,
        "acknowledge_feedback",
        ack(&first, &second_feedback),
    )
    .await;
    assert_eq!(wrong["code"], "operation_unavailable");
    assert_eq!(
        call(
            &second_client,
            "acknowledge_feedback",
            ack(&second, &second_feedback)
        )
        .await,
        json!({"acknowledged":true})
    );
    let before = page(&server).await;
    assert_eq!(before["rows"], json!([]));
    assert_eq!(before["receipt"]["received"], false);
    assert_eq!(before["receipt"]["operation_id"], first["operation_id"]);
    assert!(!before.to_string().contains("Too"));
    for _ in 0..2 {
        assert_eq!(
            call(
                &first_client,
                "acknowledge_feedback",
                ack(&first, &first_feedback)
            )
            .await,
            json!({"acknowledged":true})
        );
        assert_eq!(page(&server).await["receipt"]["received"], true);
        assert_eq!(
            call(&first_client, "get_operation", lookup(&first)).await,
            first_feedback
        );
    }
    assert!(fake.sent().is_empty());
    owner.abort();
    http.abort();
}

#[tokio::test(start_paused = true)]
async fn feedback_expires_five_minutes_after_decision_even_after_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let client = client::connect(&server).await;
    let first = call(&client, "reply_to_message", reply("first")).await;
    let second = call(&client, "reply_to_message", reply("second")).await;
    tokio::time::advance(Duration::from_secs(60)).await;
    let comments = [(&first, "Too formal"), (&second, "Too long")];
    // Both decisions share the same instant. Only decision order selects the receipt.
    for (write, comment) in comments {
        let ticket = server
            .preview(write["operation_id"].as_str().unwrap())
            .unwrap()
            .unwrap();
        server
            .acknowledge(&input(json!({"operation_id":write["operation_id"],
            "proof":ticket["proof"],"approve":false,"feedback":comment})))
            .unwrap();
    }
    let mut receipts = Vec::new();
    tokio::time::advance(Duration::from_secs(299)).await;
    for (write, comment) in comments {
        let read = call(&client, "get_operation", lookup(write)).await;
        assert_eq!(read["feedback"], comment);
        let ack = json!({"operation_id":write["operation_id"],"receipt_code":read["receipt_code"]});
        assert_eq!(
            call(&client, "acknowledge_feedback", ack.clone()).await["acknowledged"],
            true
        );
        let latest = &server.review_page().unwrap()["receipt"];
        assert_eq!(latest["operation_id"], second["operation_id"]);
        assert_eq!(
            latest["received"],
            write["operation_id"] == second["operation_id"]
        );
        receipts.push((write, ack));
    }
    tokio::time::advance(Duration::from_secs(1)).await;
    assert!(server.review_page().unwrap()["receipt"].is_null());
    for (write, ack) in receipts {
        let after = call(&client, "get_operation", lookup(write)).await;
        assert_eq!(after["review_decision"], "declined");
        assert!(after.get("feedback").is_none() && after.get("receipt_code").is_none());
        assert_eq!(
            call(&client, "acknowledge_feedback", ack).await["code"],
            "operation_unavailable"
        );
    }
}

#[tokio::test]
async fn revocation_permanently_removes_only_the_affected_feedback() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    grant(&server, Some(CHANNEL), &[Send], false).await;
    let owner = tokio::spawn(crate::control::serve(server.clone()));
    let (channel_client, chat_client, http) = http_clients(&server).await;
    let post = call(
        &channel_client,
        "post_to_channel",
        json!({"conversation_id":CHANNEL,"text":"News","idempotency_key":"post"}),
    )
    .await;
    let chat_reply = call(&chat_client, "reply_to_message", reply("second")).await;
    review(&server, &post, false, "Keep this").await.unwrap();
    review(&server, &chat_reply, false, "Remove this")
        .await
        .unwrap();
    let seen = call(&chat_client, "get_operation", lookup(&chat_reply)).await;
    assert_eq!(seen["feedback"], "Remove this");
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_freeze = Some(hold.clone());
    let mut wait = lookup(&chat_reply);
    wait["wait_seconds"] = json!(30);
    let waiting = client::start_call(&chat_client, "get_operation", wait).await;
    fake.until(|script| script.hold_freeze.is_none()).await;
    edit(
        &server,
        crate::PermissionChange {
            send_chats: Some(Access::None),
            ..Default::default()
        },
    );
    grant(&server, Some(CHAT), &[Send], false).await;
    hold.notify_one();
    let rmcp::model::ServerResult::CallToolResult(denied) = waiting.await_response().await.unwrap()
    else {
        panic!("expected tool response")
    };
    let expected = json!({"code":"access_denied","session_lost":false});
    assert_eq!(denied.structured_content.as_ref().unwrap(), &expected);
    assert_eq!(
        serde_json::from_str::<Value>(&denied.content[0].as_text().unwrap().text).unwrap(),
        expected
    );
    assert!(page(&server).await["receipt"].is_null());
    let restored = call(&chat_client, "get_operation", lookup(&chat_reply)).await;
    assert_eq!(restored["review_decision"], "declined");
    assert!(restored.get("feedback").is_none());
    let ack =
        json!({"operation_id":chat_reply["operation_id"],"receipt_code":seen["receipt_code"]});
    assert_eq!(
        call(&chat_client, "acknowledge_feedback", ack).await["code"],
        "operation_unavailable"
    );
    assert_eq!(
        call(&channel_client, "get_operation", lookup(&post)).await["feedback"],
        "Keep this"
    );
    server.disconnect_clients();
    assert!(
        call(&channel_client, "get_operation", lookup(&post))
            .await
            .get("feedback")
            .is_none()
    );
    owner.abort();
    http.abort();
}

#[tokio::test]
async fn private_decision_validates_before_consuming_proof_and_ignores_blank_feedback() {
    let dir = tempfile::tempdir().unwrap();
    let server = Fake::default().writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let owner = tokio::spawn(crate::control::serve(server.clone()));
    let client = client::connect(&server).await;
    let first = call(&client, "reply_to_message", reply("first")).await;
    let limit = "🦀".repeat(500);
    for approve in [false, true] {
        assert_eq!(
            review(&server, &first, approve, &format!("{limit}x")).await,
            Err(Failure::InvalidRequest)
        );
    }
    review(&server, &first, false, &limit).await.unwrap();
    let message = call(&client, "get_operation", lookup(&first)).await;
    assert_eq!(message["feedback"], limit);
    let status = page(&server).await;
    let other = call(&client, "reply_to_message", reply("other")).await;
    review(&server, &other, false, " \t\n ").await.unwrap();
    let empty = call(&client, "get_operation", lookup(&other)).await;
    assert_eq!(empty["review_decision"], "declined");
    assert!(empty.get("feedback").is_none() && empty.get("receipt_code").is_none());
    assert_eq!(page(&server).await, status);
    owner.abort();
}

#[tokio::test]
async fn revision_requires_fresh_approval_even_after_enabling_direct_sends() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let owner = tokio::spawn(crate::control::serve(server.clone()));
    let (requesting_client, _other_client, http) = http_clients(&server).await;
    let first = call(&requesting_client, "reply_to_message", reply("first")).await;
    review(&server, &first, false, "Shorten to two sentences and send")
        .await
        .unwrap();
    let outcome = call(&requesting_client, "get_operation", lookup(&first)).await;
    assert_eq!(outcome["review_decision"], "declined");
    let ack = json!({"operation_id":first["operation_id"],"receipt_code":outcome["receipt_code"]});
    assert_eq!(
        call(&requesting_client, "acknowledge_feedback", ack).await["acknowledged"],
        true
    );
    skip(&server, true);
    let mut revision = reply("revision");
    revision["text"] = json!("First. Second.");
    revision["require_approval"] = json!(true);
    let second = call(&requesting_client, "reply_to_message", revision.clone()).await;
    assert_ne!(first["operation_id"], second["operation_id"]);
    assert_eq!(second["state"], "pending_review");
    assert_eq!(
        call(&requesting_client, "get_operation", lookup(&first)).await,
        outcome
    );
    assert_eq!(
        call(&requesting_client, "reply_to_message", revision).await["operation_id"],
        second["operation_id"]
    );
    assert_eq!(page(&server).await["rows"].as_array().unwrap().len(), 1);
    assert!(fake.sent().is_empty());
    review(&server, &second, true, "").await.unwrap();
    let result = call(&requesting_client, "get_operation", lookup(&second)).await;
    assert_eq!(result["review_decision"], "approved");
    assert_eq!(result["state"], "succeeded");
    assert_eq!(fake.sent().len(), 1);
    assert!(
        fake.sent()[0]["body"]["content"]
            .as_str()
            .unwrap()
            .contains("First. Second.")
    );
    assert!(!json!(fake.sent()).to_string().contains("Shorten"));
    owner.abort();
    http.abort();
}

#[tokio::test]
async fn discovery_explains_private_feedback_and_separate_follow_ups() {
    let dir = tempfile::tempdir().unwrap();
    let server = Fake::default().writable(&dir).await;
    grant(&server, Some(CHAT), &[Send, React], false).await;
    let client = client::connect(&server).await;
    let tools = client.list_all_tools().await.unwrap();
    let tool = |name: &str| tools.iter().find(|t| t.name == name).unwrap();
    for name in ["write_message", "add_reaction", "get_operation"] {
        let properties = &json!(tool(name).output_schema)["properties"];
        assert_eq!(
            properties["review_decision"]["enum"],
            json!(["approved", "declined"])
        );
        assert_eq!(
            properties.get("feedback_key").is_some(),
            name != "get_operation"
        );
        assert_eq!(
            properties.get("feedback").is_some(),
            name == "get_operation"
        );
        assert_eq!(
            properties.get("receipt_code").is_some(),
            name == "get_operation"
        );
    }
    let info = client.peer_info().unwrap();
    let instructions = info.instructions.as_deref().unwrap();
    for word in [
        "feedback_key",
        "acknowledge_feedback",
        "receipt_code",
        "require_approval",
        "pin_message",
        "succeeded",
        "On rejected, explain that the original change did not run",
        "even if the first response is final",
        "in the private assistant conversation outside Teams",
        "Do not edit or ask about editing unless explicitly requested",
    ] {
        assert!(instructions.contains(word), "{word}");
    }
}

#[tokio::test]
async fn approved_post_allows_one_separate_pin_on_the_confirmed_root() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHANNEL), &[Send, Pin], false).await;
    // Use the numeric root exposed by the synthetic channel pin list.
    fake.service(|s| s.channel_post_id = Some("10"));
    let owner = tokio::spawn(crate::control::serve(server.clone()));
    let (requesting_client, other_client, http) = http_clients(&server).await;
    let post = call(
        &requesting_client,
        "post_to_channel",
        json!({"conversation_id":CHANNEL,"text":"News","idempotency_key":"post"}),
    )
    .await;
    let mut wait = lookup(&post);
    wait["wait_seconds"] = json!(30);
    let primary = client::start_call(&requesting_client, "get_operation", wait.clone()).await;
    wait["feedback_key"] = json!("wrong");
    let other = client::start_call(&other_client, "get_operation", wait).await;
    let comment = "Once this is posted, propose pinning it.";
    let decision = review(&server, &post, true, comment).await.unwrap();
    assert_eq!(decision["state"], "queued");
    let (seen, ordinary) = tokio::join!(client::answer(primary), client::answer(other));
    assert_eq!(seen["review_decision"], "approved");
    assert_eq!(seen["feedback"], comment);
    assert_eq!(ordinary["review_decision"], "approved");
    assert!(ordinary.get("feedback").is_none() && ordinary.get("receipt_code").is_none());
    let ack = json!({"operation_id":post["operation_id"],"receipt_code":seen["receipt_code"]});
    assert_eq!(
        call(&requesting_client, "acknowledge_feedback", ack).await["acknowledged"],
        true
    );
    let result = call(&requesting_client, "get_operation", lookup(&post)).await;
    assert_eq!(result["state"], "succeeded");
    assert_eq!(result["message_id"], result["thread_root_id"]);
    assert_eq!(result["receipt_code"], seen["receipt_code"]);
    assert_eq!(fake.sent().len(), 1);
    assert!(fake.sent()[0]["body"].to_string().contains("News"));
    assert!(!json!(fake.sent()).to_string().contains(comment));
    let args = json!({"idempotency_key":"pin-after-post","target":{"conversation_id":result["conversation_id"],
        "message_id":result["message_id"],"thread_root_id":result["thread_root_id"]}});
    let pin = call(&requesting_client, "pin_message", args.clone()).await;
    assert_eq!(pin["state"], "pending_review", "{pin}");
    assert_ne!(pin["operation_id"], post["operation_id"]);
    assert_eq!(
        call(&requesting_client, "pin_message", args).await["operation_id"],
        pin["operation_id"]
    );
    review(&server, &pin, true, "").await.unwrap();
    assert_eq!(
        call(&requesting_client, "get_operation", lookup(&pin)).await["state"],
        "succeeded"
    );
    assert_eq!(fake.sent().len(), 2);
    assert!(
        fake.sent()[1]["url"]
            .as_str()
            .unwrap()
            .ends_with("/posts/10/pin")
    );
    owner.abort();
    http.abort();
}

#[tokio::test]
async fn approval_survives_failed_or_uncertain_delivery_but_feedback_does_not_survive_restart() {
    for expected in ["failed", "unknown"] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let server = fake.writable(&dir).await;
        grant(&server, Some(CHAT), &[Send], false).await;
        fake.service(|s| {
            if expected == "failed" {
                s.reject_write = Some(403)
            } else {
                s.lose_reply = true;
                s.hide_delivery = true
            }
        });
        let client = client::connect(&server).await;
        let item = call(&client, "reply_to_message", reply("post")).await;
        let preview = server.review().unwrap().unwrap();
        server
            .acknowledge(&input(json!({"operation_id":item["operation_id"],
            "proof":preview["proof"],"approve":true,"feedback":"Edit it once sent"})))
            .unwrap();
        let result = call(&client, "get_operation", lookup(&item)).await;
        assert_eq!(result["state"], expected);
        assert_eq!(result["review_decision"], "approved");
        assert_eq!(result["feedback"], "Edit it once sent");
        let ack =
            json!({"operation_id":item["operation_id"],"receipt_code":result["receipt_code"]});
        assert_eq!(
            call(&client, "acknowledge_feedback", ack).await["acknowledged"],
            true
        );
        drop(client);
        server.shutdown().await.unwrap();
        drop(server);
        let restarted = fake.manager(&dir);
        let client = client::connect(&restarted).await;
        let status = call(&client, "get_operation", lookup(&item)).await;
        assert_eq!(status["state"], expected);
        assert_eq!(status["review_decision"], "approved");
        assert!(status.get("feedback").is_none() && status.get("receipt_code").is_none());
        assert_eq!(fake.sent().len(), 1);
    }
}

#[tokio::test]
async fn failed_decision_never_replaces_already_recorded_feedback() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let owner = tokio::spawn(crate::control::serve(server.clone()));
    let (first_client, second_client, http) = http_clients(&server).await;
    let first = call(&first_client, "reply_to_message", reply("first")).await;
    let second = call(&second_client, "reply_to_message", reply("second")).await;
    review(&server, &first, false, "Too long").await.unwrap();
    let previous = page(&server).await["receipt"].clone();
    // Inject only a storage fault. Observe the result through the owner and MCP.
    let db = rusqlite::Connection::open(server.profile.file("operations.sqlite3")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER reject_update BEFORE UPDATE ON operations
        BEGIN SELECT RAISE(ABORT,'synthetic disk error'); END;",
    )
    .unwrap();
    assert_eq!(
        review(&server, &second, true, "Never release").await,
        Err(Failure::JournalUnavailable)
    );
    db.execute_batch("DROP TRIGGER reject_update;").unwrap();
    let lost = call(&second_client, "get_operation", lookup(&second)).await;
    assert_eq!(lost["state"], "expired");
    assert!(lost.get("feedback").is_none() && lost.get("review_decision").is_none());
    assert_eq!(page(&server).await["receipt"], previous);
    assert_eq!(
        call(&first_client, "get_operation", lookup(&first)).await["feedback"],
        "Too long"
    );
    assert!(fake.sent().is_empty());
    owner.abort();
    http.abort();
}

#[tokio::test]
async fn reconnect_and_stateless_http_require_the_key_until_token_rotation() {
    let dir = tempfile::tempdir().unwrap();
    let server = Fake::default().writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let (port, owner) = menu::launch(&server).await;
    let token = menu::token(&server, false).await;
    let mut first = menu::connect(port, &token).await;
    let pending = call(&first, "reply_to_message", reply("first")).await;
    first.close().await.unwrap();
    let note = "Keep this private";
    review(&server, &pending, false, note).await.unwrap();
    let client = menu::connect(port, &token).await;
    let seen = call(&client, "get_operation", lookup(&pending)).await;
    assert_eq!(seen["feedback"], note);
    let code = seen["receipt_code"].as_str().unwrap();
    let http = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    for keyed in [false, true] {
        let args = if keyed {
            lookup(&pending)
        } else {
            json!({"operation_id":pending["operation_id"]})
        };
        let response=http.post(format!("http://127.0.0.1:{port}/mcp"))
            .bearer_auth(&token)
            .header("mcp-protocol-version","2026-07-28")
            .header("mcp-method","tools/call")
            .header("mcp-name","get_operation")
            .header("accept","application/json, text/event-stream")
            .header("content-type","application/json")
            .body(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"get_operation","arguments":args,
                "_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientCapabilities":{}}}}).to_string())
            .send().await.unwrap();
        assert!(response.headers().get("mcp-session-id").is_none());
        let body = response.text().await.unwrap();
        assert!(body.contains("declined"), "{body}");
        // The MCP result contains both a text representation and structuredContent.
        assert_eq!(body.matches(note).count(), if keyed { 2 } else { 0 });
        assert_eq!(body.matches(code).count(), if keyed { 2 } else { 0 });
        assert!(!body.contains(pending["feedback_key"].as_str().unwrap()));
    }
    let replacement = menu::token(&server, true).await;
    let next = menu::connect(port, &replacement).await;
    let status = call(&next, "get_operation", lookup(&pending)).await;
    assert_eq!(status["review_decision"], "declined");
    assert!(status.get("feedback").is_none());
    assert!(page(&server).await["receipt"].is_null());
    owner.abort();
}

#[tokio::test]
async fn each_message_tool_can_require_review_without_changing_the_direct_policy() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], true).await;
    grant(&server, Some(CHANNEL), &[Send], true).await;
    let client = client::connect(&server).await;
    let tools = client.list_all_tools().await.unwrap();
    for (name, mut args) in [
        (
            "write_message",
            json!({"conversation_id":CHAT,"text":"Changed"}),
        ),
        (
            "post_to_channel",
            json!({"conversation_id":CHANNEL,"text":"Changed"}),
        ),
        ("reply_to_message", reply("changed")),
    ] {
        args["idempotency_key"] = json!(name);
        args["require_approval"] = json!(true);
        let revised = call(&client, name, args.clone()).await;
        assert_eq!(revised["state"], "pending_review");
        assert!(revised["feedback_key"].is_string());
        assert!(
            server.review().unwrap().unwrap()["request"]
                .get("require_approval")
                .is_none()
        );
        args["require_approval"] = json!(false);
        assert_eq!(
            call(&client, name, args).await["code"],
            "idempotency_conflict"
        );
    }
    assert!(fake.sent().is_empty());
    let direct = call(&client, "reply_to_message", reply("ordinary")).await;
    assert_eq!(direct["state"], "succeeded");
    assert!(direct.get("feedback_key").is_none() && direct.get("review_decision").is_none());
    for name in ["write_message", "post_to_channel", "reply_to_message"] {
        let tool = tools.iter().find(|t| t.name == name).unwrap();
        assert!(
            tool.description
                .as_deref()
                .unwrap()
                .contains("require_approval")
        );
    }
}

#[tokio::test]
async fn decision_during_lookup_never_pairs_a_comment_with_an_earlier_pending_state() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let owner = tokio::spawn(crate::control::serve(server.clone()));
    let client = client::connect(&server).await;
    let item = call(&client, "reply_to_message", reply("racing")).await;
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_freeze = Some(hold.clone());
    let read = client::start_call(&client, "get_operation", lookup(&item)).await;
    fake.until(|script| script.hold_freeze.is_none()).await;
    review(&server, &item, false, "Too long").await.unwrap();
    hold.notify_one();
    let response = client::answer(read).await;
    let seen = if response["state"] == "pending_review" {
        assert!(response.get("feedback").is_none() && response.get("receipt_code").is_none());
        call(&client, "get_operation", lookup(&item)).await
    } else {
        response
    };
    assert_eq!(seen["review_decision"], "declined");
    assert_eq!(seen["feedback"], "Too long");
    owner.abort();
}

#[tokio::test]
async fn decision_during_submission_keeps_the_key_on_the_first_response_only() {
    for (automatic, approve) in [(true, false), (true, true), (false, false), (false, true)] {
        let directory = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let server = fake.writable(&directory).await;
        grant(&server, Some(CHAT), &[Send], automatic).await;
        let owner = tokio::spawn(crate::control::serve(server.clone()));
        let (requesting_client, other_client, http) = http_clients(&server).await;
        let hold = Arc::new(Notify::new());
        fake.0.lock().unwrap().hold_freeze = Some(hold.clone());
        let write =
            client::start_call(&requesting_client, "reply_to_message", reply("fallback")).await;
        fake.until(|script| script.hold_freeze.is_none()).await;
        if automatic {
            skip(&server, false);
        }
        let proposal = &page(&server).await["rows"][0];
        let delivery = Arc::new(Notify::new());
        fake.0.lock().unwrap().hold_send = Some(delivery.clone());
        review(&server, proposal, approve, "Private correction")
            .await
            .unwrap();
        hold.notify_one();

        let original = tokio::time::timeout(Duration::from_secs(2), client::answer(write))
            .await
            .expect("review must not wait for Teams delivery");
        delivery.notify_one();
        assert_eq!(
            original["operation_id"], proposal["operation_id"],
            "{original}"
        );
        assert_eq!(
            original["review_decision"],
            if approve { "approved" } else { "declined" }
        );
        if !approve {
            assert_eq!(original["state"], "rejected");
        }
        assert!(original["feedback_key"].is_string());
        assert!(original.get("feedback").is_none());
        let retry = call(&other_client, "reply_to_message", reply("fallback")).await;
        assert_eq!(retry["operation_id"], proposal["operation_id"]);
        assert!(retry.get("feedback_key").is_none());
        let outcome = call(&requesting_client, "get_operation", lookup(&original)).await;
        assert_eq!(outcome["feedback"], "Private correction");
        assert_eq!(
            outcome["state"],
            if approve { "succeeded" } else { "rejected" }
        );
        assert_eq!(fake.sent().len(), usize::from(approve));
        owner.abort();
        http.abort();
    }
}

#[tokio::test]
async fn feedback_stays_out_of_profile_files_and_local_status() {
    fn check_files(path: &std::path::Path, private: &[&str]) {
        for entry in std::fs::read_dir(path).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                check_files(&entry.path(), private);
            } else if kind.is_file() {
                let bytes = std::fs::read(entry.path()).unwrap();
                for value in private {
                    assert!(
                        !bytes
                            .windows(value.len())
                            .any(|part| part == value.as_bytes()),
                        "private feedback in {:?}",
                        entry.file_name()
                    );
                }
            }
        }
    }

    let directory = tempfile::tempdir().unwrap();
    let server = Fake::default().writable(&directory).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let owner = tokio::spawn(crate::control::serve(server.clone()));
    let client = client::connect(&server).await;
    let write = call(&client, "reply_to_message", reply("private")).await;
    let note = "Synthetic-confidential-feedback";
    review(&server, &write, false, note).await.unwrap();
    let read = call(&client, "get_operation", lookup(&write)).await;
    assert_eq!(read["feedback"], note);
    let private = [
        note,
        write["feedback_key"].as_str().unwrap(),
        read["receipt_code"].as_str().unwrap(),
    ];
    let other = call(&client, "reply_to_message", reply("still-waiting")).await;
    let status = call(&client, "session_status", json!({})).await;
    let background = json!(crate::control::probe(&server.profile).await.unwrap());
    let queue: Value = owner_request(&server.profile, &OwnerCommand::ReviewQueue)
        .await
        .unwrap();
    assert_eq!(queue[0]["operation_id"], other["operation_id"]);
    assert_eq!(background["pending_messages"], 1);
    assert_eq!(status["write"], true);
    for output in [status, background, queue, page(&server).await] {
        for value in private {
            assert!(!output.to_string().contains(value));
        }
    }
    assert!(server.profile.file("operations.sqlite3").is_file());
    check_files(directory.path(), &private);
    owner.abort();
    server.shutdown().await.unwrap();
    drop(server);
    check_files(directory.path(), &private);
}

#[tokio::test]
async fn verification_loss_discards_live_feedback_even_after_recovery() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let owner = tokio::spawn(crate::control::serve(server.clone()));
    let client = client::connect(&server).await;
    let pending = call(&client, "reply_to_message", reply("verification")).await;
    review(&server, &pending, false, "Too formal")
        .await
        .unwrap();
    let first = call(&client, "get_operation", lookup(&pending)).await;
    assert_eq!(first["feedback"], "Too formal");
    let ack = json!({"operation_id":pending["operation_id"],"receipt_code":first["receipt_code"]});
    fake.0
        .lock()
        .unwrap()
        .answers
        .push_back(("/me?".into(), 503, json!({})));
    let lost = call(&client, "get_operation", lookup(&pending)).await;
    assert_eq!(lost, json!({"code":"offline","session_lost":true}));
    let restored = call(&client, "get_operation", lookup(&pending)).await;
    assert_eq!(restored["review_decision"], "declined");
    assert!(restored.get("feedback").is_none() && restored.get("receipt_code").is_none());
    assert_eq!(
        call(&client, "acknowledge_feedback", ack).await["code"],
        "operation_unavailable"
    );
    assert!(page(&server).await["receipt"].is_null());
    owner.abort();
}
