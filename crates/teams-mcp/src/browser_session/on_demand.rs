//! Tool discovery and validation use a private loopback listener with a
//! synthetic profile. Any attempt to launch Teams fails the test.
use super::*;
use rmcp::model::{CallToolRequestParams, ClientConfig};
use std::fs;
use tokio::time::timeout;

struct Server {
    client: rmcp::service::RunningService<rmcp::RoleClient, ClientConfig>,
    task: tokio::task::JoinHandle<Result<()>>,
}

impl Server {
    async fn start(root: &std::path::Path) -> Self {
        let profile = Profile::at(root.to_owned()).unwrap();
        let manager = Manager::new(
            profile,
            Arc::new(|_, _, _| panic!("unexpected browser launch")),
        )
        .unwrap();
        let (port, secret, task) = changes::client::http_server(&manager);
        let client = menu::connect(port, &secret).await;
        Self { client, task }
    }

    pub async fn call(&self, name: &'static str, args: Value, error: bool) -> Value {
        let request =
            CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone());
        let result = self.client.call_tool(request).await.unwrap();
        assert_eq!(result.is_error, Some(error), "{result:?}");
        result.structured_content.unwrap()
    }

    async fn close(mut self) {
        self.client.close().await.unwrap();
        self.task.abort();
        let _ = self.task.await;
    }
}

async fn with_settings(root: &std::path::Path, settings: &serde_json::Value) -> Server {
    std::fs::write(root.join("p-work.json"), settings.to_string()).unwrap();
    Server::start(root).await
}

async fn tools(server: &Server) -> Vec<String> {
    let tools = server.client.list_all_tools().await.unwrap();
    let mut names = Vec::new();
    for tool in tools {
        assert_eq!(tool.annotations.unwrap().read_only_hint, Some(true));
        names.push(tool.name.to_string());
    }
    names.sort();
    names
}

#[tokio::test]
async fn initialize_discovery_and_status_do_not_open_a_browser() {
    timeout(Duration::from_secs(20), async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("data");
        let server = Server::start(&root).await;
        assert_eq!(tools(&server).await, ["get_me", "session_status"]);
        let status = server.call("session_status", json!({}), false).await;
        assert_eq!(status["state"], "login_required");
        assert!(status["last_verified_at"].is_null());
        let peer = server.client.peer_info().unwrap();
        let info = peer.server_info.as_ref().unwrap();
        assert_eq!(info.name, "teams-mcp");
        assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
        let tools = server.client.list_all_tools().await.unwrap();
        let tool = tools.iter().find(|t| t.name == "session_status").unwrap();
        let schema = tool.output_schema.as_ref().unwrap();
        assert!(schema["properties"].get("profile").is_none());
        for key in schema["required"].as_array().unwrap() {
            assert!(status.get(key.as_str().unwrap()).is_some(), "{key}");
        }
        let error = server.call("get_me", json!({}), true).await;
        assert_eq!(error["sign_in"], "Teams MCP menu");
        for name in ["login", "logout", "access", "policy", "review", "approve"] {
            assert!(
                server
                    .client
                    .call_tool(CallToolRequestParams::new(name))
                    .await
                    .is_err()
            );
        }
        assert!(!root.join("p-work.browser").exists());
        assert!(!root.join("p-work.json").exists());
        server.close().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn stored_read_permissions_are_local_and_filter_discovery() {
    timeout(Duration::from_secs(25), async {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("data");
        Server::start(&root).await.close().await;
        let settings = json!({"identity":{"user_id":"example-a","tenant_id":"org-a"},
            "browser":"chrome","chats":"none","mismatch":false});
        std::fs::write(root.join("p-work.json"), settings.to_string()).unwrap();
        let server = Server::start(&root).await;
        assert_eq!(
            server.call("session_status", json!({}), false).await["state"],
            "unverified"
        );
        server.close().await;
        let mut settings = settings;
        settings["chats"] = json!({"selected":["48:notes"]});
        let server = with_settings(&root, &settings).await;
        assert_eq!(
            tools(&server).await,
            [
                "get_conversation",
                "get_image",
                "get_me",
                "get_message",
                "get_message_link",
                "get_read_receipts",
                "list_chats",
                "list_pins",
                "read_messages",
                "recent_messages",
                "search_messages",
                "session_status",
                "translate_message",
                "wait_for_event"
            ]
        );
        let blocked = server
            .call(
                "read_messages",
                json!({"conversation_id":"19:beta@thread.v2"}),
                true,
            )
            .await;
        assert_eq!(blocked["code"], "access_denied");
        let invalid = server
            .call(
                "read_messages",
                json!({"conversation_id":"48:notes","limit":51}),
                true,
            )
            .await;
        assert_eq!(invalid["code"], "invalid_request");
        server.close().await;
        settings["chats"] = json!("none");
        let server = with_settings(&root, &settings).await;
        assert_eq!(tools(&server).await, ["get_me", "session_status"]);
        let denied = server
            .call("read_messages", json!({"conversation_id":"48:notes"}), true)
            .await;
        assert_eq!(denied["code"], "access_denied");
        assert!(!root.join("p-work.browser").exists());
        server.close().await;
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn channel_grants_discovery_and_invalid_requests_are_entirely_local() {
    timeout(Duration::from_secs(25), check_channel_grants())
        .await
        .unwrap();
}

async fn check_channel_grants() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("data");
    Server::start(&root).await.close().await;
    // An existing profile from before the channel grant must stay closed.
    let settings = json!({"identity":{"user_id":"example-a","tenant_id":"org-a"},
            "browser":"chrome","chats":"none","mismatch":false});
    std::fs::write(root.join("p-work.json"), settings.to_string()).unwrap();
    let server = Server::start(&root).await;
    assert_eq!(tools(&server).await, ["get_me", "session_status"]);
    let channel = "19:example@thread.tacv2";
    server.close().await;
    let mut settings = settings;
    settings["channels"] = json!({"selected":[channel]});
    settings["chats"] = json!({"selected":["48:notes"]});
    let server = with_settings(&root, &settings).await;
    assert_eq!(tools(&server).await.len(), 19);
    assert_eq!(
        server.call("session_status", json!({}), false).await["saved_access"],
        false
    );
    assert_eq!(
        server.call("list_saved", json!({}), true).await["code"],
        "access_denied"
    );
    assert_eq!(
        server
            .call(
                "list_pins",
                json!({"conversation_id":"19:denied@thread.v2"}),
                true
            )
            .await["code"],
        "access_denied"
    );
    server.close().await;
    settings["saved"] = json!(true);
    let server = with_settings(&root, &settings).await;
    assert!(tools(&server).await.iter().any(|name| name == "list_saved"));
    assert_eq!(
        server
            .call(
                "list_saved",
                json!({"conversation_id":"19:denied@thread.v2"}),
                true
            )
            .await["code"],
        "access_denied"
    );
    assert_eq!(
        server.call("list_saved", json!({"limit":51}), true).await["code"],
        "invalid_request"
    );
    assert_eq!(
        server
            .call("list_saved", json!({"cursor":"foreign"}), true)
            .await["code"],
        "cursor_expired"
    );
    assert_eq!(
        server
            .call(
                "read_messages",
                json!({"conversation_id":"48:notes","include_follow_state":true}),
                true
            )
            .await["code"],
        "invalid_request"
    );
    assert_eq!(
        server.call("session_status", json!({}), false).await["activity_access"],
        "none"
    );
    assert_eq!(
        server.call("list_notifications", json!({}), true).await["code"],
        "access_denied"
    );
    assert_eq!(
        server
            .call("wait_for_event", json!({"kinds":["activity"]}), true)
            .await["code"],
        "access_denied"
    );
    server.close().await;
    settings["activity"] = json!("scoped");
    let server = with_settings(&root, &settings).await;
    assert_eq!(tools(&server).await.len(), 22);
    assert_eq!(
        server
            .call(
                "list_notifications",
                json!({"conversation_id":"19:denied@thread.v2"}),
                true
            )
            .await["code"],
        "access_denied"
    );
    assert_eq!(
        server
            .call(
                "get_notification",
                json!({"notification_id":"../invalid"}),
                true
            )
            .await["code"],
        "invalid_request"
    );
    assert_eq!(
        server
            .call("wait_for_event", json!({"timeout_seconds":121}), true)
            .await["code"],
        "invalid_request"
    );
    assert_eq!(
        server
            .call(
                "wait_for_event",
                json!({"conversation_id":"48:notifications"}),
                true
            )
            .await["code"],
        "access_denied"
    );
    let all = server.client.list_all_tools().await.unwrap();
    assert!(all.iter().all(|tool| tool.output_schema.is_some()));
    let schema = |name: &str| {
        all.iter()
            .find(|t| t.name == name)
            .unwrap()
            .output_schema
            .as_ref()
            .unwrap()
    };
    let notification = &schema("get_notification")["properties"]["notification"];
    assert_eq!(
        &schema("list_notifications")["properties"]["items"]["items"],
        notification
    );
    assert_eq!(
        notification["properties"]["target"]["properties"]["thread_root_id"]["type"],
        "string"
    );
    assert_eq!(
        schema("wait_for_event")["properties"]["event"]["properties"]["received_at"]["format"],
        "date-time"
    );
    let gaps = &schema("wait_for_event")["properties"]["resync_reasons"];
    assert_eq!(gaps["type"], "array");
    assert_eq!(gaps["uniqueItems"], true);
    assert!(
        gaps["items"]["enum"]
            .as_array()
            .unwrap()
            .contains(&json!("service_loss_before_ready"))
    );
    let search = all.iter().find(|t| t.name == "search_messages").unwrap();
    assert_eq!(
        search.input_schema["properties"]["include_diagnostics"]["type"],
        "boolean"
    );
    assert_eq!(
        schema("search_messages")["properties"]["diagnostics"]["properties"]["query_ms"]["type"],
        "integer"
    );
    let thread = all.iter().find(|t| t.name == "get_thread").unwrap();
    assert_eq!(
        thread.input_schema["required"],
        json!(["conversation_id", "thread_root_id"])
    );
    assert_eq!(
        thread.output_schema.as_ref().unwrap()["properties"]["replies"]["type"],
        "array"
    );
    let filtered =
        json!({"conversation_id":channel,"query":"demo","mode":"cache","unread_only":true});
    assert_eq!(
        server.call("search_messages", filtered, true).await["code"],
        "cache_unavailable"
    );
    let forged = json!({"conversation_id":channel,"thread_root_id":"post","cursor":"https://example.invalid/next"});
    assert_eq!(
        server.call("get_thread", forged, true).await["code"],
        "cursor_expired"
    );
    assert_eq!(
        server
            .call("get_thread", json!({"conversation_id":channel}), true)
            .await["code"],
        "invalid_request"
    );
    let unknown = CallToolRequestParams::new("search_messages").with_arguments(
        json!({"query":"demo","mode":"cache","raw_url":"https://example.invalid"})
            .as_object()
            .unwrap()
            .clone(),
    );
    if let Ok(rejected) = server.client.call_tool(unknown).await {
        assert_eq!(rejected.is_error, Some(true));
        assert_ne!(
            rejected
                .structured_content
                .as_ref()
                .map(|value| &value["code"]),
            Some(&json!("cache_unavailable")),
            "{rejected:?}"
        );
    }
    server.close().await;
    settings["chats"] = json!("none");
    let server = with_settings(&root, &settings).await;
    let remaining = tools(&server).await;
    assert!(remaining.iter().any(|n| n == "list_channels"));
    assert!(!remaining.iter().any(|n| n == "list_chats"));
    assert_eq!(
        server
            .call(
                "get_message",
                json!({"conversation_id":"48:notes","message_id":"x"}),
                true
            )
            .await["code"],
        "access_denied"
    );
    server.close().await;
    settings["channels"] = json!("none");
    let server = with_settings(&root, &settings).await;
    assert_eq!(tools(&server).await, ["get_me", "session_status"]);
    server.close().await;
    settings["activity"] = json!("including_general");
    let server = with_settings(&root, &settings).await;
    assert_eq!(
        tools(&server).await,
        [
            "get_me",
            "get_notification",
            "list_notifications",
            "session_status",
            "wait_for_event"
        ]
    );
    server.close().await;
    settings["activity"] = json!("none");
    let server = with_settings(&root, &settings).await;
    assert_eq!(tools(&server).await, ["get_me", "session_status"]);
    assert!(!root.join("p-work.browser").exists());
    server.close().await;
}

#[tokio::test]
async fn write_grants_are_local_scoped_and_hidden_from_the_mcp_owner_interface() {
    timeout(Duration::from_secs(30),async {
        let temp=tempfile::tempdir().unwrap();
        let root=temp.path().join("data");
        Server::start(&root).await.close().await;
        // A pre-write profile must never grant writes implicitly.
        let settings=json!({"identity":{"user_id":"example-a","tenant_id":"org-a"},
            "browser":"chrome","chats":{"selected":["48:notes"]},"channels":"all","activity":"scoped","mismatch":false});
        std::fs::write(root.join("p-work.json"),settings.to_string()).unwrap();
        let server=Server::start(&root).await;
        assert_eq!(tools(&server).await.len(),21);
        let write=|id:&str|json!({"conversation_id":id,"text":"fixture","idempotency_key":"test-only"});
        assert_eq!(server.call("write_message",write("48:notes"),true).await["code"],"access_denied");
        let mut settings=settings;
        let mut grants=Vec::new();
        macro_rules! profile {
            ($server:ident, $target:expr, $($action:literal),*) => {
                $server.close().await;
                $(grants.push(json!({"permission":$action,"conversation_id":$target,"automatic":false}));)*
                settings["grants"]=json!(grants);
                let $server=with_settings(&root,&settings).await;
            }
        }
        settings["saved"]=json!(true);
        assert_eq!(server.call("download_file",json!({"conversation_id":"48:notes","message_id":"1","file_id":"a".repeat(64)}),true).await["code"],"access_denied");
        profile!(server,"48:notes","download");
        assert_eq!(server.call("session_status",json!({}),false).await["write"],false);
        assert!(tools(&server).await.iter().any(|name|name=="download_file"));
        assert!(!tools(&server).await.iter().any(|name|name=="get_operation"));
        assert_eq!(server.call("download_file",json!({"conversation_id":"48:notes","message_id":"1","file_id":"https://example.org"}),true).await["code"],"invalid_request");
        assert_eq!(server.call("translate_message",json!({"conversation_id":"48:notes","message_id":"1","to_language":"../invalid"}),true).await["code"],"invalid_request");
        profile!(server,"48:notes","send","react","edit","delete","restore","read_state","notification","save","pin","forward","upload");
        let channel = "19:example@thread.tacv2";
        assert_eq!(server.call("list_scheduled",json!({"conversation_id":channel}),true).await["code"],"access_denied");
        assert_eq!(server.call("get_channel_notifications",json!({"conversation_id":"48:notes"}),true).await["code"],"access_denied");
        profile!(server,channel,"scheduled_read");
        let with_read = server.client.list_all_tools().await.unwrap();
        assert!(with_read.iter().any(|tool|tool.name=="list_scheduled" && tool.annotations.as_ref().unwrap().read_only_hint == Some(true)));
        assert!(!with_read.iter().any(|tool|tool.name=="schedule_message"));
        profile!(server,channel,"send","follow","schedule","channel_notifications");
        profile!(server,serde_json::Value::Null,"people","create_chat");
        let tools_list=server.client.list_all_tools().await.unwrap();
        let mut names=std::collections::BTreeSet::new();
        for tool in &tools_list {
            assert!(names.insert(tool.name.as_ref()));
            assert!(!matches!(tool.name.as_ref(),"policy"|"review"|"approve"|"decision"));
            let hints=tool.annotations.as_ref().unwrap();
            if matches!(tool.name.as_ref(),"delete_message"|"edit_message") {
                assert_eq!(hints.destructive_hint,Some(true));
                assert_eq!(hints.read_only_hint,Some(false));
            }
        }
        assert!(names.contains("acknowledge_feedback"));
        assert_eq!(names.len(),51,"{names:?}");
        for name in ["schedule_message","list_scheduled","update_scheduled","cancel_scheduled","get_channel_notifications","set_channel_notifications","translate_message","get_read_receipts","forward_messages","download_file","upload_file","list_pins","list_saved","save_message","unsave_message","pin_message","unpin_message","follow_thread","unfollow_thread"] {
            assert!(names.contains(name));
        }
        assert_eq!(server.call("forward_messages",json!({"idempotency_key":"outside","source_conversation_id":"19:outside@thread.v2","conversation_id":"48:notes","message_ids":["1"]}),true).await["code"],"access_denied");
        assert_eq!(server.call("upload_file",json!({"idempotency_key":"bad-file","conversation_id":"48:notes","name":"../file","data_base64":"YQ=="}),true).await["code"],"invalid_request");
        settings["saved"]=json!(false);
        profile!(server,"",);
        assert!(!server.client.list_all_tools().await.unwrap().iter().any(|tool|tool.name=="list_saved"));
        assert_eq!(server.call("save_message",json!({"idempotency_key":"invalid","target":{"conversation_id":"48:notes","message_id":"001"}}),true).await["code"],"invalid_request");
        assert_eq!(server.call("pin_message",json!({"idempotency_key":"denied","target":{"conversation_id":"19:example@thread.tacv2","message_id":"1","thread_root_id":"1"}}),true).await["code"],"access_denied");
        assert_eq!(server.call("write_message",write("19:outside@thread.v2"),true).await["code"],"access_denied");
        let status=server.call("session_status",json!({}),false).await;
        assert!(status.get("automatic_until").is_none());
        assert_eq!(status["write_policies"]["create_chat"],"approval_required");
        server.close().await;
        settings["grants"]=json!([]);
        let server=with_settings(&root,&settings).await;
        assert_eq!(server.call("session_status",json!({}),false).await["write"],false);
        assert!(tools(&server).await.iter().all(|name|name!="get_operation" && name!="acknowledge_feedback"));
        assert!(!root.join("p-work.browser").exists());
        assert!(!root.join("p-work.operations.sqlite3").exists());
        server.close().await;
    }).await.unwrap();
}

#[tokio::test]
async fn migration_preserves_scopes_but_discards_automatic_consent() {
    let dir = tempfile::tempdir().unwrap();
    let root = &dir.path().join("data");
    Server::start(root).await.close().await;
    for (field, mode) in [
        ("send_mode", json!("review")),
        ("send_mode", json!("direct")),
        ("direct_send", json!(true)),
        ("send_mode", json!("off")),
    ] {
        let profile = json!({"identity":{"user_id":"example","tenant_id":"org"},"browser":"chrome","chats":{"selected":["48:notes"]},"channels":"all","mismatch":false, field:mode,
          "grants":[{"permission":"upload","conversation_id":"48:notes","automatic":true},
                    {"permission":"create_chat","automatic":true}]});
        fs::write(root.join("p-work.json"), profile.to_string()).unwrap();
        let server = Server::start(root).await;
        let status = server.call("session_status", json!({}), false).await;
        assert_eq!(status["write_policies"]["create_chat"], "approval_required");
        assert_eq!(
            status["send_chats"],
            if mode == "off" { "none" } else { "selected" }
        );
        assert_eq!(
            status["send_channels"],
            if mode == "off" { "none" } else { "all" }
        );
        assert_eq!(status["grants"][0]["permission"], "upload");
        assert!(status["grants"][0].get("automatic").is_none());
        let tools = server.client.list_all_tools().await.unwrap();
        assert_eq!(tools.iter().any(|t| t.name == "upload_file"), mode != "off");
        server.close().await;
    }
}
