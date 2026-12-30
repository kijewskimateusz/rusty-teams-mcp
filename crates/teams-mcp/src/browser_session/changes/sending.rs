use super::client::{answer, call, connect, http_clients, start_call};
use super::*;
use crate::PermissionChange;

#[tokio::test]
async fn message_tools_explain_submission_and_follow_up_in_the_mcp_contract() {
    let dir = tempfile::tempdir().unwrap();
    let server = Fake::default().signed_in(&dir).await;
    grant(&server, Some(CHAT), &[Send], false).await;
    grant(&server, Some(CHANNEL), &[Send], false).await;
    let client = connect(&server).await;
    let info = client.peer_info().unwrap();
    let instructions = info.instructions.as_deref().unwrap();
    for guidance in [
        "Never promise individual review based on sending_policy alone",
        "require_approval=true to guarantee that the message cannot be sent without owner approval",
        "Report that review is pending only after receiving pending_review",
        "explicitly requests review",
        "Never infer",
        "Never switch tools",
        "fresh key",
        "Never resend automatically",
    ] {
        assert!(
            instructions.contains(guidance),
            "missing {guidance}: {instructions}"
        );
    }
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
            let input = &tool.input_schema;
            let review = &input["properties"]["require_approval"];
            assert_eq!(review["type"], "boolean", "{name}: {review}");
            assert!(review["description"].as_str().unwrap().contains("owner"));
            assert!(
                !input["required"]
                    .as_array()
                    .unwrap()
                    .contains(&json!("require_approval"))
            );
            assert!(
                description.contains("require_approval=true"),
                "{name}: {description}"
            );
            assert!(description.contains("approval_required"));
            assert!(description.contains("get_operation"));
        }
    }
}

#[tokio::test]
async fn channel_post_requires_review_even_if_the_policy_changes_before_submission() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHANNEL), &[Send], false).await;
    let client = connect(&server).await;
    let list = call(&client, "list_channels", json!({})).await;
    assert_eq!(list["channels"][0]["sending_policy"], "approval_required");
    skip(&server, true);

    let arguments = json!({"conversation_id":CHANNEL, "subject":"Planning", "text":"Update",
        "idempotency_key":"review-post", "require_approval":true});
    let pending = ordinary_status(call(&client, "post_to_channel", arguments.clone()).await);
    assert_eq!(pending["state"], "pending_review", "{pending}");
    assert!(fake.sent().is_empty());
    let ticket = server.review().unwrap().unwrap();
    assert_eq!(ticket["request"]["subject"], "Planning");
    assert_eq!(ticket["operation_id"], pending["operation_id"]);
    skip(&server, false);
    skip(&server, true);
    assert_eq!(
        call(&client, "post_to_channel", arguments.clone()).await,
        pending
    );
    decide(&server, &ticket, true).await.unwrap();
    let result = call(&client, "post_to_channel", arguments).await;
    assert_eq!(result["thread_root_id"], "sent1");
    assert_eq!(result["operation_id"], pending["operation_id"]);
    assert_eq!(fake.sent().len(), 1);
    assert_eq!(fake.sent()[0]["body"]["subject"], "Planning");
}

#[tokio::test]
async fn two_clients_share_one_explicit_review_for_each_reply_target() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Send], true).await;
    grant(&server, Some(CHANNEL), &[Send], true).await;
    let (first_client, second_client, http_server) = http_clients(&server).await;
    for (index, target) in [
        json!({"conversation_id":CHAT,"message_id":"m1"}),
        json!({"conversation_id":CHANNEL,"message_id":"post","thread_root_id":"post"}),
        json!({"conversation_id":CHANNEL,"message_id":"nested","thread_root_id":"post"}),
    ]
    .into_iter()
    .enumerate()
    {
        let arguments = json!({"target":target, "text":"I agree", "require_approval":true,
            "idempotency_key":format!("review-reply-{index}")});
        let (pending, duplicate) = tokio::join!(
            call(&first_client, "reply_to_message", arguments.clone()),
            call(&second_client, "reply_to_message", arguments.clone())
        );
        assert_eq!(pending["state"], "pending_review", "{pending}");
        let (original, retry) = if pending.get("feedback_key").is_some() {
            (pending, duplicate)
        } else {
            (duplicate, pending)
        };
        let pending = ordinary_status(original);
        assert_eq!(pending, retry);
        assert_eq!(pending["review_location"], "Teams MCP → Write Approvals");
        assert_eq!(pending["next_action"], "wait_for_owner_approval");
        assert_eq!(pending["target_message_id"], target["message_id"]);
        let status = json!({"operation_id":pending["operation_id"]});
        assert_eq!(
            call(&second_client, "get_operation", status.clone()).await,
            pending
        );
        let ticket = server.review().unwrap().unwrap();
        assert_eq!(ticket["expires"], pending["review_before"]);
        assert_eq!(
            ticket["request"]["target"]["message_id"],
            target["message_id"]
        );
        assert_eq!(fake.sent().len(), index);
        decide(&server, &ticket, true).await.unwrap();
        let result = call(&first_client, "get_operation", status).await;
        assert_eq!(result["state"], "succeeded", "{result}");
        assert!(result.get("review_location").is_none());
        assert_eq!(
            call(&second_client, "reply_to_message", arguments).await,
            result
        );
        assert_eq!(fake.sent().len(), index + 1);
    }
    let writes = fake.sent();
    assert!(
        writes[0]["body"]["properties"]["qtdMsgs"]
            .as_str()
            .unwrap()
            .contains("m1")
    );
    assert!(
        writes[1]["url"]
            .as_str()
            .unwrap()
            .ends_with("/messages/post/replies")
    );
    assert!(
        writes[2]["body"]["properties"]["qtdMsgs"]
            .as_str()
            .unwrap()
            .contains("nested")
    );
    http_server.abort();
}

fn message_requests() -> [(&'static str, Value); 3] {
    [
        ("write_message", json!({"conversation_id":CHAT})),
        ("post_to_channel", json!({"conversation_id":CHANNEL})),
        (
            "reply_to_message",
            json!({"target":{"conversation_id":CHAT,"message_id":"m1"}}),
        ),
    ]
    .map(|(name, mut arguments)| {
        arguments["text"] = json!("Review");
        arguments["idempotency_key"] = json!(name);
        (name, arguments)
    })
}

#[tokio::test]
async fn only_boolean_review_requests_are_valid_and_false_keeps_the_owner_policy() {
    use rmcp::model::CallToolRequestParams;

    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Send], true).await;
    grant(&server, Some(CHANNEL), &[Send], true).await;
    let client = connect(&server).await;
    for (name, mut arguments) in message_requests() {
        skip(&server, true);
        let before = fake.sent().len();
        for invalid in [Value::Null, json!("false"), json!(0), json!([]), json!({})] {
            arguments["require_approval"] = invalid;
            let request = CallToolRequestParams::new(name)
                .with_arguments(arguments.as_object().unwrap().clone());
            let result = client.call_tool(request).await.unwrap();
            assert_eq!(result.is_error, Some(true), "{name}: {arguments}");
        }
        assert!(server.review().unwrap().is_none());
        assert_eq!(fake.sent().len(), before);

        skip(&server, false);
        arguments["require_approval"] = json!(false);
        let pending = ordinary_status(call(&client, name, arguments.clone()).await);
        assert_eq!(pending["state"], "pending_review", "{name}: {pending}");
        arguments
            .as_object_mut()
            .unwrap()
            .remove("require_approval");
        assert_eq!(call(&client, name, arguments.clone()).await, pending);
        arguments["require_approval"] = json!(true);
        assert_eq!(
            call(&client, name, arguments.clone()).await["code"],
            "idempotency_conflict"
        );
        let ticket = server.review().unwrap().unwrap();
        decide(&server, &ticket, false).await.unwrap();

        arguments["idempotency_key"] = json!(format!("{name}-explicit"));
        assert_eq!(
            call(&client, name, arguments.clone()).await["state"],
            "pending_review"
        );
        let ticket = server.review().unwrap().unwrap();
        decide(&server, &ticket, false).await.unwrap();
        assert_eq!(fake.sent().len(), before);

        skip(&server, true);
        arguments["idempotency_key"] = json!(format!("{name}-ordinary"));
        arguments["require_approval"] = json!(false);
        let sent = call(&client, name, arguments.clone()).await;
        assert_eq!(sent["state"], "succeeded", "{sent}");
        arguments
            .as_object_mut()
            .unwrap()
            .remove("require_approval");
        assert_eq!(call(&client, name, arguments).await, sent);
        assert_eq!(fake.sent().len(), before + 1);
    }
}

#[tokio::test]
async fn misplaced_review_options_never_fall_back_to_automatic_writes() {
    use rmcp::model::CallToolRequestParams;

    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(
        &server,
        Some(CHAT),
        &[Send, Permission::Upload, Permission::Schedule],
        true,
    )
    .await;
    grant(&server, Some(CHANNEL), &[Send, Permission::Forward], true).await;
    let client = connect(&server).await;
    let send_at = (chrono::Utc::now() + chrono::Duration::minutes(30))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let before = fake.calls();
    for (name, arguments) in [
        (
            "write_message",
            json!({"conversation_id":CHAT, "text":"Review",
            "idempotency_key":"camel", "requireApproval":true}),
        ),
        (
            "write_message",
            json!({"conversation_id":CHAT, "text":"Review",
            "idempotency_key":"typo", "require_aproval":true}),
        ),
        (
            "reply_to_message",
            json!({"text":"Review", "idempotency_key":"nested",
            "target":{"conversation_id":CHAT, "message_id":"m1", "require_approval":true}}),
        ),
        (
            "forward_messages",
            json!({"conversation_id":CHANNEL, "source_conversation_id":CHAT,
            "message_ids":["m1"], "idempotency_key":"forward", "require_approval":true}),
        ),
        (
            "upload_file",
            json!({"conversation_id":CHAT, "name":"test.txt",
            "data_base64":"aGVsbG8=", "idempotency_key":"upload", "require_approval":true}),
        ),
        (
            "schedule_message",
            json!({"conversation_id":CHAT, "text":"Review",
            "send_at":send_at, "idempotency_key":"schedule", "require_approval":true}),
        ),
    ] {
        let request =
            CallToolRequestParams::new(name).with_arguments(arguments.as_object().unwrap().clone());
        let result = client.call_tool(request).await.unwrap();
        assert_eq!(result.is_error, Some(true), "{name}: {arguments}");
    }
    assert_eq!(fake.calls(), before);
    assert!(server.review_queue().unwrap().is_empty());
    assert!(fake.sent().is_empty());
    assert_eq!(fake.service(|service| service.uploads), 0);
}

#[tokio::test]
async fn explicit_review_survives_policy_changes_without_affecting_other_sends() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Send], true).await;
    let (first_client, second_client, http_server) = http_clients(&server).await;
    let mut arguments = json!({"conversation_id":CHAT,"text":"Review","idempotency_key":"first",
        "require_approval":true});
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    let first = start_call(&first_client, "write_message", arguments.clone()).await;
    fake.until(|script| script.hold_identity.is_none()).await;
    skip(&server, false);
    skip(&server, true);
    hold.notify_one();
    let pending = ordinary_status(answer(first).await);
    assert_eq!(pending["state"], "pending_review", "{pending}");

    let mut ordinary = arguments.clone();
    ordinary.as_object_mut().unwrap().remove("require_approval");
    assert_eq!(
        call(&second_client, "write_message", ordinary.clone()).await["code"],
        "idempotency_conflict"
    );
    ordinary["require_approval"] = json!(false);
    assert_eq!(
        call(&second_client, "write_message", ordinary.clone()).await["code"],
        "idempotency_conflict"
    );
    ordinary["idempotency_key"] = json!("other");
    ordinary["text"] = json!("Routine");
    assert_eq!(
        call(&second_client, "write_message", ordinary).await["state"],
        "succeeded"
    );
    assert_eq!(
        call(&second_client, "write_message", arguments.clone()).await,
        pending
    );
    let ticket = server.review().unwrap().unwrap();
    decide(&server, &ticket, false).await.unwrap();
    assert_eq!(
        call(&first_client, "write_message", arguments.clone()).await["state"],
        "rejected"
    );
    arguments["idempotency_key"] = json!("try-again");
    let again = call(&first_client, "write_message", arguments).await;
    assert_eq!(again["state"], "pending_review");
    assert_ne!(again["operation_id"], pending["operation_id"]);
    assert_eq!(fake.sent().len(), 1);
    assert_eq!(fake.sent()[0]["body"]["content"], "Routine");
    http_server.abort();
}

#[tokio::test]
async fn review_options_never_grant_send_or_disclose_an_unreadable_target() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    edit(
        &server,
        PermissionChange {
            chats: Some(Access::All),
            ..Default::default()
        },
    );
    edit(
        &server,
        PermissionChange {
            channels: Some(Access::All),
            ..Default::default()
        },
    );
    grant(&server, Some(OTHER), &[Send], true).await;
    let other_channel = "19:other@thread.tacv2";
    grant(&server, Some(other_channel), &[Send], true).await;
    let client = connect(&server).await;
    for readable in [true, false] {
        if !readable {
            edit(
                &server,
                PermissionChange {
                    chats: Some(Access::Selected([OTHER.into()].into())),
                    ..Default::default()
                },
            );
            edit(
                &server,
                PermissionChange {
                    channels: Some(Access::Selected([other_channel.into()].into())),
                    ..Default::default()
                },
            );
        }
        let expected = if readable {
            json!({"code":"access_denied","session_lost":false,"reason":"sending_not_allowed",
                "operation_created":false,"next_action":"check_send_permissions"})
        } else {
            json!({"code":"access_denied","session_lost":false})
        };
        let before = fake.calls();
        for (name, mut arguments) in message_requests() {
            assert_eq!(
                call(&client, name, arguments.clone()).await,
                expected,
                "{name}: omitted"
            );
            for required in [false, true] {
                arguments["require_approval"] = json!(required);
                assert_eq!(
                    call(&client, name, arguments.clone()).await,
                    expected,
                    "{name}: require_approval={required}"
                );
            }
        }
        assert_eq!(fake.calls(), before);
        assert!(server.review().unwrap().is_none());
    }
    assert!(fake.sent().is_empty());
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
    assert_eq!(chat["sending_policy"], "direct");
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
            chrono::Duration::minutes(5)
        );
        let preview = server.review().unwrap().unwrap();
        assert_eq!(preview["expires"], pending["review_before"]);
        assert_eq!(pending["next_action"], "wait_for_owner_approval");
        assert_eq!(pending["review_location"], "Teams MCP → Write Approvals");
        assert!(!pending.to_string().contains("private body"));
        assert!(pending.get("proof").is_none());
        let pending = ordinary_status(pending);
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
async fn sending_policy_tracks_the_destination_and_current_review_rule() {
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
    let list = server.read(Read::Chats(List::default())).await.unwrap();
    assert_eq!(list["chats"][0]["sending_policy"], "approval_required");
    assert_eq!(list["chats"][1]["sending_policy"], "blocked");
    let exact = |id: &str, check_self_only: bool| {
        Read::Conversation(
            serde_json::from_value(
                json!({"conversation_id":id, "check_self_only":check_self_only}),
            )
            .unwrap(),
        )
    };
    assert_eq!(
        server.read(exact(CHAT, false)).await.unwrap()["sending_policy"],
        "approval_required"
    );
    let channels = server.read(Read::Channels(List::default())).await.unwrap();
    assert_eq!(channels["channels"][0]["sending_policy"], "blocked");
    grant(&server, Some(CHANNEL), &[Send], true).await;
    fake.answer(
        "/conversations/19%3Achannel",
        json!({"id":CHANNEL,"properties":{}}),
    );
    for read in [
        exact(CHANNEL, true),
        exact(CHANNEL, false),
        exact(CHAT, false),
    ] {
        assert_eq!(server.read(read).await.unwrap()["sending_policy"], "direct");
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
    assert_eq!(first["chats"][0]["sending_policy"], "blocked");
    let next = Read::Chats(List {
        limit: Some(1),
        cursor: Some(first["next_cursor"].as_str().unwrap().into()),
        ..Default::default()
    });
    grant(&server, Some(OTHER), &[Send], true).await;
    let page = server.read(next.clone()).await.unwrap();
    assert_eq!(page["chats"][0]["id"], OTHER);
    assert_eq!(page["chats"][0]["sending_policy"], "direct");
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
async fn read_tools_describe_sending_even_without_any_send_grants() {
    let dir = tempfile::tempdir().unwrap();
    let server = Fake::default().signed_in(&dir).await;
    let client = connect(&server).await;
    let tools = client.list_all_tools().await.unwrap();
    assert!(!tools.iter().any(|tool| tool.name == "write_message"));
    for (name, field) in [
        ("list_chats", "chats"),
        ("list_channels", "channels"),
        ("get_conversation", ""),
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
                .contains(&json!("sending_policy"))
        );
        assert_eq!(
            item["properties"]["sending_policy"]["enum"],
            json!(["blocked", "approval_required", "direct"])
        );
        assert!(
            tool.description
                .as_deref()
                .unwrap()
                .contains("sending_policy")
        );
    }
    let chat = call(&client, "get_conversation", json!({"conversation_id":CHAT})).await;
    assert_eq!(chat["sending_policy"], "blocked");
}

#[tokio::test]
async fn both_transports_explain_the_shared_confirmation_window_for_all_writes() {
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
        let lookup = description("get_operation");
        assert!(
            lookup.contains("may wait for the Teams session"),
            "{lookup}"
        );
        for guidance in [instructions, lookup] {
            assert!(guidance.contains("60 seconds"), "{guidance}");
            assert!(guidance.contains("wait_timeout"));
            assert!(guidance.contains("retry the same ID for any write"));
            assert!(guidance.contains("confirmation_timeout"));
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
async fn both_http_clients_and_the_owner_see_the_same_review_deadlines() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&dir).await;
    grant(&server, Some(CHAT), &[Send, React], false).await;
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
    let text = json!({"conversation_id":CHAT,"text":"Review","idempotency_key":"http-message"});
    let (pending, message) = tokio::join!(
        call(&first_client, "add_reaction", args.clone()),
        call(&second_client, "write_message", text.clone())
    );
    let pending = ordinary_status(pending);
    let message = ordinary_status(message);
    let rows = server.review_queue().unwrap();
    assert_eq!(rows.len(), 2);
    for (name, args, item) in [
        ("add_reaction", args, &pending),
        ("write_message", text, &message),
    ] {
        let id = item["operation_id"].as_str().unwrap();
        let row = rows.iter().find(|row| row["operation_id"] == id).unwrap();
        let preview = server.preview(id).unwrap().unwrap();
        assert_eq!(item["review_location"], "Teams MCP → Write Approvals");
        assert_eq!(item["next_action"], "wait_for_owner_approval");
        assert_eq!(row["expires"], item["review_before"]);
        assert_eq!(preview["expires"], item["review_before"]);
        assert_eq!(call(&first_client, name, args).await, *item);
        assert_eq!(
            call(&second_client, "get_operation", json!({"operation_id":id})).await,
            *item
        );
        decide(&server, &preview, false).await.unwrap();
    }
    let status = json!({"operation_id":pending["operation_id"]});
    let rejected = call(&first_client, "get_operation", status).await;
    assert_eq!(rejected["state"], "rejected");
    assert!(rejected.get("review_location").is_none());
    assert!(fake.sent().is_empty());
    http.abort();
}
