use super::client::{answer, call, connect, http_clients, start_call};
use super::*;
use crate::PermissionChange;

#[tokio::test]
async fn a_read_uses_current_exceptions_and_requires_access_at_its_destination() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    edit(&server, input(json!({"chats":"all"})));
    grant(&server, Some(CHAT), &[Schedule], false).await;
    let (one, two, http) = http_clients(&server).await;
    let read = json!({"conversation_id":CHAT});
    let reaction =
        json!({"conversation_id":CHAT,"message_id":"m1","emoji":"👍","idempotency_key":"no-grant"});
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    let in_flight = start_call(&one, "get_conversation", read.clone()).await;
    fake.until(|script| script.hold_identity.is_none()).await;
    edit(
        &server,
        input(json!({"review_exceptions":["add_reaction","schedule"]})),
    );
    hold.notify_one();
    let result = answer(in_flight).await;
    let rules = &result["write_policies"];
    assert_eq!(rules["cancel_scheduled"], "direct");
    assert_eq!(rules["schedule_message"], "blocked");
    assert_eq!(rules["update_scheduled"], "blocked");
    assert_eq!(rules["add_reaction"], "blocked");
    assert_eq!(
        call(&two, "get_conversation", read.clone()).await["write_policies"],
        *rules
    );
    assert_eq!(
        call(&one, "add_reaction", reaction).await["code"],
        "access_denied"
    );
    edit(
        &server,
        input(json!({"grant":{"permission":"react","conversation_id":CHAT}})),
    );
    for client in [&one, &two] {
        assert_eq!(
            call(client, "get_conversation", read.clone()).await["write_policies"]["add_reaction"],
            "direct"
        );
        let notes = call(
            client,
            "get_conversation",
            json!({"conversation_id":"48:notes"}),
        )
        .await;
        assert_eq!(notes["write_policies"]["add_reaction"], "blocked");
        assert_eq!(notes["write_policies"]["cancel_scheduled"], "unsupported");
    }
    assert!(server.review().unwrap().is_none());
    assert!(fake.sent().is_empty());
    http.abort();
}

#[tokio::test]
async fn disabling_and_reenabling_replies_during_preparation_keeps_one_proposal() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    let both = || input(json!({"review_exceptions":["new_chat_message","reply"]}));
    edit(&server, both());
    let (one, two, http) = http_clients(&server).await;
    let args = json!({"conversation_id":CHAT,"reply_to_message_id":"m1","text":"Reply","idempotency_key":"held-reply"});
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    let in_flight = start_call(&one, "write_message", args.clone()).await;
    fake.until(|script| script.hold_identity.is_none()).await;
    edit(
        &server,
        input(json!({"review_exceptions":["new_chat_message"]})),
    );
    edit(&server, both());
    hold.notify_one();
    let pending = answer(in_flight).await;
    assert_eq!(pending["state"], "pending_review");
    assert_eq!(call(&two, "write_message", args.clone()).await, pending);
    assert!(fake.sent().is_empty());
    let preview = server.review().unwrap().unwrap();
    let accepted = decide(&server, &preview, true).await.unwrap();
    assert_eq!(accepted["state"], "succeeded");
    assert_eq!(accepted["operation_id"], pending["operation_id"]);
    edit(&server, input(json!({"review_exceptions":[]})));
    assert_eq!(call(&two, "write_message", args.clone()).await, accepted);
    http.abort();
    server.shutdown().await.unwrap();
    drop(server);
    let restored = fake.manager(&dir);
    let client = connect(&restored).await;
    let retry = call(&client, "write_message", args).await;
    assert_eq!(retry["operation_id"], pending["operation_id"]);
    assert_eq!(retry["state"], "succeeded");
    assert_eq!(fake.sent().len(), 1);
    let menu = json!(restored.menu_permissions(Default::default()).unwrap());
    assert_eq!(menu["review_exceptions"], json!([]));
}

#[tokio::test]
async fn session_reports_only_account_actions_and_separates_general_from_linked_alerts() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    edit(&server, input(json!({"activity":"including_general"})));
    grant(&server, Some(CHAT), &[Notification], false).await;
    grant(&server, None, &[CreateChat], false).await;
    edit(
        &server,
        input(json!({"review_exceptions":["notification","delete"]})),
    );
    let client = connect(&server).await;
    let status = call(&client, "session_status", json!({})).await;
    assert_eq!(
        status["write_policies"],
        json!({"create_chat":"approval_required","mark_notification_read":"blocked"})
    );
    assert!(status.get("skip_review").is_none() && status.get("review_exceptions").is_none());
    let chat = call(&client, "get_conversation", json!({"conversation_id":CHAT})).await;
    assert_eq!(chat["write_policies"]["mark_notification_read"], "direct");
    edit(
        &server,
        input(json!({"grant":{"permission":"notification"}})),
    );
    let status = call(&client, "session_status", json!({})).await;
    assert_eq!(status["write_policies"]["mark_notification_read"], "direct");
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn conversation_reports_effective_policy_for_each_action_without_a_proposal() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(
        &server,
        Some(CHAT),
        &[Send, React, ReadState, Delete],
        false,
    )
    .await;
    edit(
        &server,
        input(json!({"review_exceptions":["add_reaction","reply","read_state","edit"]})),
    );
    let client = connect(&server).await;
    let chat = call(&client, "get_conversation", json!({"conversation_id":CHAT})).await;
    assert_eq!(
        chat["write_policies"],
        json!({
            "new_chat_message":"approval_required","new_channel_post":"unsupported","reply":"direct",
            "add_reaction":"direct","remove_reaction":"approval_required","edit_message":"blocked",
            "delete_message":"approval_required","restore_message":"blocked","forward_messages":"blocked",
            "upload_file":"blocked","save_message":"blocked","unsave_message":"blocked",
            "pin_message":"blocked","unpin_message":"blocked","follow_thread":"unsupported",
            "unfollow_thread":"unsupported","mark_read":"direct","mark_unread":"direct",
            "mark_notification_read":"blocked","schedule_message":"blocked","update_scheduled":"blocked",
            "cancel_scheduled":"blocked","set_channel_notifications":"unsupported"
        })
    );
    assert!(chat.get("sending_policy").is_none());
    assert!(chat.get("review_exceptions").is_none());
    assert!(server.review().unwrap().is_none());
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn both_reply_tools_share_one_exception_but_cannot_share_a_retry_key() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    grant(&server, Some(CHANNEL), &[Send], false).await;
    edit(&server, input(json!({"review_exceptions":["reply"]})));
    let (one, two, http) = http_clients(&server).await;
    for (id, root, message) in [
        (CHAT, None, "m1"),
        (CHANNEL, Some("post"), "post"),
        (CHANNEL, Some("post"), "nested"),
    ] {
        let quoted = json!({"conversation_id":id,"thread_root_id":root,"reply_to_message_id":message,"text":"Hi","idempotency_key":message});
        let sent = call(&one, "write_message", quoted.clone()).await;
        assert_eq!(sent["state"], "succeeded", "{message}: {sent}");
        assert_eq!(
            call(&two, "write_message", quoted).await["operation_id"],
            sent["operation_id"]
        );
        let mut reply = json!({"target":{"conversation_id":id,"thread_root_id":root,"message_id":message},"text":"Hi","idempotency_key":message});
        assert_eq!(
            call(&two, "reply_to_message", reply.clone()).await["code"],
            "idempotency_conflict"
        );
        reply["idempotency_key"] = json!(format!("second-{message}"));
        assert_eq!(
            call(&two, "reply_to_message", reply).await["state"],
            "succeeded"
        );
    }
    let chat = json!({"conversation_id":CHAT,"text":"Hello","idempotency_key":"chat"});
    let post = json!({"conversation_id":CHANNEL,"text":"Hello","idempotency_key":"channel"});
    assert_eq!(
        call(&one, "write_message", chat).await["state"],
        "pending_review"
    );
    assert_eq!(
        call(&two, "post_to_channel", post).await["state"],
        "pending_review"
    );
    assert_eq!(fake.sent().len(), 6);
    for (group, chat_state, post_state) in [
        ("new_chat_message", "succeeded", "pending_review"),
        ("new_channel_post", "pending_review", "succeeded"),
    ] {
        edit(&server, input(json!({"review_exceptions":[group]})));
        let chat =
            json!({"conversation_id":CHAT,"text":"New","idempotency_key":format!("{group}-chat")});
        let post = json!({"conversation_id":CHANNEL,"text":"New","idempotency_key":format!("{group}-post")});
        assert_eq!(call(&one, "write_message", chat).await["state"], chat_state);
        assert_eq!(
            call(&two, "post_to_channel", post).await["state"],
            post_state
        );
    }
    assert_eq!(fake.sent().len(), 8);
    http.abort();
}

#[tokio::test]
async fn message_tools_explain_submission_and_follow_up_in_the_mcp_contract() {
    let dir = tempfile::tempdir().unwrap();
    let server = Fake::default().signed_in(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    grant(&server, Some(CHANNEL), &[Send], false).await;
    let client = connect(&server).await;
    let tools = client.list_all_tools().await.unwrap();
    for name in [
        "write_message",
        "post_to_channel",
        "reply_to_message",
        "get_operation",
    ] {
        let tool = tools.iter().find(|t| t.name == name).unwrap();
        let schema = json!(tool.output_schema);
        assert_eq!(
            schema["properties"]["next_action"]["const"],
            "wait_for_owner_approval"
        );
        assert_eq!(
            schema["properties"]["review_location"]["const"],
            "Teams MCP → Write Approvals"
        );
        let description = tool.description.as_deref().unwrap();
        if name == "get_operation" {
            let input = &tool.input_schema["properties"]["wait_seconds"];
            assert_eq!(input["minimum"], 1);
            assert_eq!(input["maximum"], 30);
            assert!(description.contains("confirmation_timeout"));
        } else {
            assert!(description.contains("approval_required"));
            assert!(description.contains("get_operation"));
        }
    }
}

#[tokio::test]
async fn only_a_local_block_on_a_readable_target_explains_the_missing_proposal() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    edit(
        &server,
        PermissionChange {
            chats: Some(Access::All),
            ..Default::default()
        },
    );
    grant(&server, Some(CHAT), &[Send], true).await;
    let client = connect(&server).await;
    let args = json!({"conversation_id":CHAT,"text":"private body","idempotency_key":"blocked"});
    let chat = call(&client, "get_conversation", json!({"conversation_id":CHAT})).await;
    assert_eq!(chat["write_policies"]["new_chat_message"], "direct");
    edit(
        &server,
        PermissionChange {
            send_chats: Some(Access::Selected([OTHER.into()].into())),
            ..Default::default()
        },
    );
    let before = fake.calls();
    let denied = call(&client, "write_message", args.clone()).await;
    assert_eq!(
        denied,
        json!({"code":"access_denied","session_lost":false,"reason":"sending_not_allowed",
        "operation_created":false,"next_action":"check_send_permissions"})
    );
    assert_eq!(fake.calls(), before);
    assert!(server.review().unwrap().is_none());
    assert!(fake.sent().is_empty());
    edit(
        &server,
        PermissionChange {
            chats: Some(Access::Selected([OTHER.into()].into())),
            ..Default::default()
        },
    );
    assert_eq!(
        call(&client, "write_message", args.clone()).await,
        json!({"code":"access_denied","session_lost":false})
    );
    edit(
        &server,
        PermissionChange {
            chats: Some(Access::All),
            ..Default::default()
        },
    );
    grant(&server, Some(CHAT), &[Send], true).await;
    fake.service(|s| s.reject_write = Some(403));
    let failed = call(&client, "write_message", args).await;
    assert_eq!(failed["state"], "failed");
    assert_eq!(failed["error"], "access_denied");
    assert!(failed.get("reason").is_none());
    assert!(failed["operation_id"].is_string());
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test]
async fn submission_denial_depends_on_continuous_access_during_verification() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    let client = connect(&server).await;
    for lose_read in [true, false] {
        grant(&server, Some(CHAT), &[Send], false).await;
        let hold = Arc::new(Notify::new());
        fake.0.lock().unwrap().hold_identity = Some(hold.clone());
        let pending = start_call(
            &client,
            "write_message",
            json!({"conversation_id":CHAT,"text":"Review","idempotency_key":"interrupted"}),
        )
        .await;
        fake.until(|script| script.hold_identity.is_none()).await;
        for scope in [Access::None, Access::Selected([CHAT.into()].into())] {
            let mut change = PermissionChange::default();
            if lose_read {
                change.chats = Some(scope);
            } else {
                change.send_chats = Some(scope);
            }
            edit(&server, change);
        }
        hold.notify_one();
        let expected = if lose_read {
            json!({"code":"access_denied","session_lost":false})
        } else {
            json!({"code":"access_denied","session_lost":false,"reason":"sending_not_allowed",
                "operation_created":false,"next_action":"check_send_permissions"})
        };
        assert_eq!(answer(pending).await, expected);
        assert!(server.review().unwrap().is_none());
        assert!(fake.sent().is_empty());
    }
}

#[tokio::test]
async fn pending_writes_explain_where_and_when_to_review_once_submitted() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send, React], false).await;
    grant(&server, Some(CHANNEL), &[Send], false).await;
    let client = connect(&server).await;
    for (name, args) in [
        (
            "write_message",
            json!({"conversation_id":CHAT,"text":"private body"}),
        ),
        (
            "post_to_channel",
            json!({"conversation_id":CHANNEL,"text":"private body"}),
        ),
        (
            "reply_to_message",
            json!({"target":{"conversation_id":CHAT,"message_id":"m1"},"text":"private body"}),
        ),
        (
            "add_reaction",
            json!({"conversation_id":CHAT,"message_id":"m1","emoji":"👍"}),
        ),
    ] {
        let mut args = args;
        args["idempotency_key"] = json!(name);
        let pending = call(&client, name, args.clone()).await;
        let message = name != "add_reaction";
        assert_eq!(pending["state"], "pending_review", "{pending}");
        let time = |key: &str| {
            pending[key]
                .as_str()
                .unwrap()
                .parse::<chrono::DateTime<chrono::Utc>>()
                .unwrap()
        };
        assert_eq!(
            time("review_before") - time("created_at"),
            chrono::Duration::minutes(if message { 5 } else { 10 })
        );
        let preview = server.review().unwrap().unwrap();
        assert_eq!(preview["expires"], pending["review_before"]);
        assert_eq!(pending["next_action"], "wait_for_owner_approval");
        assert_eq!(pending["review_location"], "Teams MCP → Write Approvals");
        assert!(!pending.to_string().contains("private body"));
        assert!(pending.get("proof").is_none());
        assert_eq!(call(&client, name, args).await, pending);
        let lookup = json!({"operation_id":pending["operation_id"]});
        assert_eq!(
            call(&client, "get_operation", lookup.clone()).await,
            pending
        );
        decide(&server, &preview, false).await.unwrap();
        let rejected = call(&client, "get_operation", lookup).await;
        assert_eq!(rejected["state"], "rejected");
        for field in ["review_before", "review_location", "next_action"] {
            assert!(rejected.get(field).is_none());
        }
    }
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn lists_distinguish_new_messages_and_replies_in_each_destination() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    edit(
        &server,
        PermissionChange {
            chats: Some(Access::Selected([CHAT.into(), OTHER.into()].into())),
            ..Default::default()
        },
    );
    grant(&server, Some(CHAT), &[Send], false).await;
    edit(&server, input(json!({"review_exceptions":["reply"]})));
    let list = server.read(Read::Chats(List::default())).await.unwrap();
    assert_eq!(
        list["chats"][0]["write_policies"],
        json!({"new_chat_message":"approval_required","reply":"direct"})
    );
    assert_eq!(
        list["chats"][1]["write_policies"],
        json!({"new_chat_message":"blocked","reply":"blocked"})
    );
    assert!(list["chats"][0].get("sending_policy").is_none());
    let exact = |id: &str, check_self_only: bool| {
        Read::Conversation(
            serde_json::from_value(
                json!({"conversation_id":id, "check_self_only":check_self_only}),
            )
            .unwrap(),
        )
    };
    assert_eq!(
        server.read(exact(CHAT, false)).await.unwrap()["write_policies"]["new_chat_message"],
        "approval_required"
    );
    let channels = server.read(Read::Channels(List::default())).await.unwrap();
    assert_eq!(
        channels["channels"][0]["write_policies"],
        json!({"new_channel_post":"blocked","reply":"blocked"})
    );
    grant(&server, Some(CHANNEL), &[Send], true).await;
    edit(
        &server,
        input(json!({"review_exceptions":["reply","read_state"]})),
    );
    let channels = server.read(Read::Channels(List::default())).await.unwrap();
    assert_eq!(
        channels["channels"][0]["write_policies"],
        json!({"new_channel_post":"approval_required","reply":"direct"})
    );
    fake.answer(
        "/conversations/19%3Achannel",
        json!({"id":CHANNEL,"properties":{}}),
    );
    for read in [
        exact(CHANNEL, true),
        exact(CHANNEL, false),
        exact(CHAT, false),
    ] {
        let details = server.read(read).await.unwrap();
        assert_eq!(details["write_policies"]["reply"], "direct");
        let unread = if details["id"] == CHANNEL {
            "unsupported"
        } else {
            "blocked"
        };
        assert_eq!(details["write_policies"]["mark_unread"], unread);
    }
    assert!(server.review().unwrap().is_none());
    assert!(fake.sent().is_empty());
    fake.done();
}

#[tokio::test]
async fn buffered_chats_use_current_send_access_and_continuous_read_access() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    edit(
        &server,
        PermissionChange {
            chats: Some(Access::All),
            ..Default::default()
        },
    );
    let first = server
        .read(Read::Chats(List {
            limit: Some(1),
            ..Default::default()
        }))
        .await
        .unwrap();
    assert_eq!(
        first["chats"][0]["write_policies"]["new_chat_message"],
        "blocked"
    );
    let next = Read::Chats(List {
        limit: Some(1),
        cursor: Some(first["next_cursor"].as_str().unwrap().into()),
        ..Default::default()
    });
    grant(&server, Some(OTHER), &[Send], true).await;
    let page = server.read(next.clone()).await.unwrap();
    assert_eq!(page["chats"][0]["id"], OTHER);
    assert_eq!(
        page["chats"][0]["write_policies"]["new_chat_message"],
        "direct"
    );
    edit(
        &server,
        PermissionChange {
            chats: Some(Access::Selected([CHAT.into()].into())),
            ..Default::default()
        },
    );
    edit(
        &server,
        PermissionChange {
            chats: Some(Access::All),
            ..Default::default()
        },
    );
    assert_eq!(server.read(next).await.unwrap()["chats"], json!([]));
}

#[tokio::test]
async fn read_schemas_require_effective_policies_even_without_grants() {
    let dir = tempfile::tempdir().unwrap();
    let server = Fake::default().signed_in(&dir).await;
    let client = connect(&server).await;
    let tools = client.list_all_tools().await.unwrap();
    assert!(!tools.iter().any(|tool| tool.name == "write_message"));
    for (name, field) in [
        ("list_chats", "chats"),
        ("list_channels", "channels"),
        ("get_conversation", ""),
        ("session_status", ""),
    ] {
        let tool = tools.iter().find(|t| t.name == name).unwrap();
        let schema = json!(tool.output_schema);
        let item = if field.is_empty() {
            &schema
        } else {
            &schema["properties"][field]["items"]
        };
        assert!(
            item["required"]
                .as_array()
                .unwrap()
                .contains(&json!("write_policies"))
        );
        let object = &item["properties"]["write_policies"];
        let required = object["required"].as_array().unwrap();
        assert_eq!(
            required.len(),
            if name == "get_conversation" { 23 } else { 2 }
        );
        for key in required {
            assert_eq!(
                object["properties"][key.as_str().unwrap()]["enum"],
                json!(["unsupported", "blocked", "approval_required", "direct"])
            );
        }
        assert!(item["properties"].get("skip_review").is_none());
        assert!(item["properties"].get("sending_policy").is_none());
        assert!(
            tool.description
                .as_deref()
                .unwrap()
                .contains("write_policies")
        );
    }
    let chat = call(&client, "get_conversation", json!({"conversation_id":CHAT})).await;
    assert_eq!(chat["write_policies"]["new_chat_message"], "blocked");
}

#[tokio::test]
async fn both_transports_limit_automatic_wait_retries_to_message_sends() {
    let dir = tempfile::tempdir().unwrap();
    let server = Fake::default().writable(&dir).await;
    grant(&server, Some(CHAT), &[Send, React], false).await;
    let stdio = connect(&server).await;
    let (http, _other, listener) = http_clients(&server).await;
    for client in [&stdio, &http] {
        let info = client.peer_info().unwrap();
        let instructions = info.instructions.as_deref().unwrap();
        let tools = client.list_all_tools().await.unwrap();
        let description = |name: &str| {
            tools
                .iter()
                .find(|tool| tool.name == name)
                .unwrap()
                .description
                .as_deref()
                .unwrap()
        };
        for guidance in [instructions, description("get_operation")] {
            for send in ["write_message", "post_to_channel", "reply_to_message"] {
                assert!(guidance.contains(send), "{guidance}");
            }
            assert!(guidance.contains("wait_timeout"));
            assert!(guidance.contains("For other writes, stop"));
            assert!(guidance.contains("unconfirmed"));
            assert!(guidance.contains("without wait_seconds"));
            assert!(guidance.contains("Never resend automatically"));
        }
        for name in ["write_message", "add_reaction"] {
            assert_eq!(description(name).matches("pending_review").count(), 1);
            assert!(description(name).contains("get_operation"));
        }
        assert!(!description("get_conversation").contains("pending_review"));
    }
    listener.abort();
}

#[tokio::test]
async fn both_clients_can_add_a_reaction_but_removal_waits_for_the_owner() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[React], false).await;
    edit(
        &server,
        input(json!({"review_exceptions":["add_reaction"]})),
    );
    let (one, two, http) = http_clients(&server).await;
    let reaction = |key: &str| json!({"conversation_id":CHAT,"message_id":"m1","emoji":"👍","idempotency_key":key});
    let added = call(&one, "add_reaction", reaction("add")).await;
    assert_eq!(added["state"], "succeeded");
    assert_eq!(
        call(&two, "add_reaction", reaction("add")).await["operation_id"],
        added["operation_id"]
    );
    let pending = call(&two, "remove_reaction", reaction("remove")).await;
    assert_eq!(pending["state"], "pending_review");
    edit(
        &server,
        input(json!({"review_exceptions":["remove_reaction"]})),
    );
    assert_eq!(
        call(&one, "remove_reaction", reaction("remove")).await,
        pending
    );
    assert_eq!(fake.sent().len(), 1);
    let preview = server.review().unwrap().unwrap();
    decide(&server, &preview, true).await.unwrap();
    // Teams has two keys for 👍 ("like" and "yes"). Removal clears both.
    let methods: Vec<_> = fake
        .sent()
        .into_iter()
        .map(|request| request["method"].clone())
        .collect();
    assert_eq!(json!(methods), json!(["PUT", "DELETE", "DELETE"]));
    http.abort();
}

#[tokio::test]
async fn http_pending_reaction_guides_both_clients_until_a_decision() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[React], false).await;
    let (first_client, second_client, http) = http_clients(&server).await;
    let tools = first_client.list_all_tools().await.unwrap();
    let tool = tools
        .iter()
        .find(|tool| tool.name == "add_reaction")
        .unwrap();
    assert_eq!(
        json!(tool.output_schema)["properties"]["next_action"]["const"],
        "wait_for_owner_approval"
    );
    let args = json!({"conversation_id":CHAT,"message_id":"m1","emoji":"👍","idempotency_key":"http-review"});
    let pending = call(&first_client, "add_reaction", args.clone()).await;
    assert_eq!(pending["review_location"], "Teams MCP → Write Approvals");
    assert_eq!(pending["next_action"], "wait_for_owner_approval");
    assert_eq!(call(&first_client, "add_reaction", args).await, pending);
    let status = json!({"operation_id":pending["operation_id"]});
    assert_eq!(
        call(&second_client, "get_operation", status.clone()).await,
        pending
    );
    let preview = server.review().unwrap().unwrap();
    decide(&server, &preview, false).await.unwrap();
    let rejected = call(&first_client, "get_operation", status).await;
    assert_eq!(rejected["state"], "rejected");
    assert!(rejected.get("review_location").is_none());
    assert!(fake.sent().is_empty());
    http.abort();
}
