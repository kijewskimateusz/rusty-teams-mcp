use std::process::Stdio;
use std::time::Duration;

use rmcp::model::{CallToolRequestParams, CallToolResult, ClientConfig, ErrorCode};
use rmcp::service::{RunningService, ServiceError};
use rmcp::{RoleClient, ServiceExt};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::time::timeout;

type Client = RunningService<RoleClient, ClientConfig>;
const TIMEOUT: Duration = Duration::from_secs(10);
const CHAT: &str = "19:alpha@thread.v2";
const DIRECT: &str = "19:direct@thread.v2";
const CHANNEL: &str = "19:channel@thread.tacv2";

fn server() -> Child {
    Command::new(env!("CARGO_BIN_EXE_teams-mcp"))
        .args(["stdio", "--demo"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap()
}

async fn call(client: &Client, tool: &'static str, args: Value) -> CallToolResult {
    let request =
        CallToolRequestParams::new(tool).with_arguments(args.as_object().unwrap().clone());
    client.call_tool(request).await.unwrap()
}

async fn read(client: &Client, tool: &'static str, args: Value) -> Value {
    let result = call(client, tool, args).await;
    assert_ne!(result.is_error, Some(true), "{result:?}");
    let text = &result.content[0].as_text().unwrap().text;
    let data = result.structured_content.unwrap();
    assert_eq!(serde_json::from_str::<Value>(text).unwrap(), data);
    data
}

fn ids<'a>(rows: &'a Value, key: &str) -> Vec<&'a str> {
    rows.as_array()
        .unwrap()
        .iter()
        .map(|row| row[key].as_str().unwrap())
        .collect()
}

#[tokio::test]
async fn client_can_read_scoped_demo_data_but_cannot_dispatch_writes() {
    timeout(TIMEOUT, async {
        let mut child = server();
        let transport = (child.stdout.take().unwrap(), child.stdin.take().unwrap());
        let mut client = ClientConfig::default().serve(transport).await.unwrap();
        check_tools(&client).await;
        check_conversations(&client).await;
        check_scoped_reads(&client).await;
        check_image_and_write_rejection(&client).await;
        client.close().await.unwrap();
        let output = child.wait_with_output().await.unwrap();
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
    })
    .await
    .expect("MCP session timed out");
}

async fn check_tools(client: &Client) {
    let info = client.peer_info().unwrap();
    assert_eq!(info.server_info.as_ref().unwrap().name, "teams-mcp");
    let tools = client.list_all_tools().await.unwrap();
    let mut names: Vec<_> = tools.iter().map(|tool| tool.name.as_ref()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "get_image",
            "list_channels",
            "list_chats",
            "read_messages",
            "recent_messages",
            "search_messages"
        ]
    );
    for tool in tools {
        assert_eq!(
            tool.annotations.unwrap().read_only_hint,
            Some(true),
            "{}",
            tool.name
        );
    }
}

async fn check_conversations(client: &Client) {
    let chats = read(client, "list_chats", json!({})).await;
    assert_eq!(ids(&chats["chats"], "id"), [DIRECT, CHAT]);
    assert_eq!(chats["chats"][0]["kind"], "oneOnOne");
    let channels = read(client, "list_channels", json!({})).await;
    assert_eq!(ids(&channels["channels"], "id"), [CHANNEL]);
    let thread = read(
        client,
        "read_messages",
        json!({"conversation_id": CHANNEL, "thread_root_id": "t1"}),
    )
    .await;
    assert_eq!(ids(&thread["messages"], "message_id"), ["t1", "t2"]);
    assert_eq!(thread["messages"][1]["thread_root_id"], "t1");
    let direct = read(client, "read_messages", json!({"conversation_id": DIRECT})).await;
    assert_eq!(ids(&direct["messages"], "message_id"), ["d1"]);
    let recent = read(client, "recent_messages", json!({"limit": 2})).await;
    assert_eq!(ids(&recent["messages"], "message_id"), ["t2", "d1"]);
    let older = read(
        client,
        "recent_messages",
        json!({"cursor": recent["next_cursor"]}),
    )
    .await;
    assert_eq!(
        ids(&older["messages"], "message_id"),
        ["m5", "t1", "m4", "m2", "m1"]
    );
    let found = read(client, "search_messages", json!({"query": "budget"})).await;
    assert_eq!(ids(&found["hits"], "message_id"), ["m4", "m1"]);
    for id in ["19:beta@thread.v2", "missing"] {
        let denied = call(client, "read_messages", json!({"conversation_id": id})).await;
        assert_eq!(denied.is_error, Some(true));
        assert_eq!(
            denied.content[0].as_text().unwrap().text,
            "conversation not found or not allowed"
        );
    }
}

async fn check_scoped_reads(client: &Client) {
    let page = read(
        client,
        "read_messages",
        json!({"conversation_id":CHAT, "before_message_id":"m5", "limit":1}),
    )
    .await;
    assert_eq!(ids(&page["messages"], "message_id"), ["m2"]);
    let unread = read(client, "recent_messages", json!({"unread_only":true})).await;
    assert_eq!(
        ids(&unread["messages"], "message_id"),
        ["t2", "d1", "t1", "m4"]
    );
    let long = "x".repeat(2001);
    for (name, args) in [
        (
            "read_messages",
            json!({"conversation_id":CHAT,"before_message_id":"d1"}),
        ),
        (
            "read_messages",
            json!({"conversation_id":CHAT,"thread_root_id":"t1"}),
        ),
        ("read_messages", json!({"conversation_id":long})),
        ("recent_messages", json!({"cursor":"broken"})),
        ("search_messages", json!({"query":long})),
        (
            "get_image",
            json!({"conversation_id":CHAT,"message_id":"m5","image_id":long}),
        ),
    ] {
        assert_eq!(
            call(client, name, args).await.is_error,
            Some(true),
            "{name}"
        );
    }
}

async fn check_image_and_write_rejection(client: &Client) {
    let chat = read(client, "read_messages", json!({"conversation_id": CHAT})).await;
    let rich = &chat["messages"][2];
    assert_eq!(rich["quote"]["message_id"], "m1");
    assert_eq!(rich["reactions"][0]["count"], 2);
    let image = call(
        client,
        "get_image",
        json!({
            "conversation_id": CHAT, "message_id": rich["message_id"],
            "image_id": rich["images"][0]["image_id"]
        }),
    )
    .await;
    let block = image.content[0].as_image().unwrap();
    assert_eq!(block.mime_type, "image/png");
    assert!(block.data.starts_with("iVBOR"));
    let metadata: Value = serde_json::from_str(&image.content[1].as_text().unwrap().text).unwrap();
    assert_eq!(metadata["alt"], "Sample pixel");
    assert_eq!(image.structured_content, Some(metadata));
    for (conversation, message, image_id) in [
        (DIRECT, "m5", "0-1a2b3c4d"),
        ("19:beta@thread.v2", "m5", "0-1a2b3c4d"),
        (CHAT, "m1", "0-1a2b3c4d"),
        (CHAT, "m5", "unknown"),
    ] {
        let denied = call(
            client,
            "get_image",
            json!({
                "conversation_id": conversation, "message_id": message, "image_id": image_id
            }),
        )
        .await;
        assert_eq!(denied.is_error, Some(true));
        assert!(
            denied
                .content
                .iter()
                .all(|block| block.as_image().is_none())
        );
    }

    for name in [
        "write_message",
        "add_reaction",
        "create_meeting",
        "list_meetings",
        "find_availability",
        "get_transcript",
        "schedule_wakeup",
    ] {
        let failure = client
            .call_tool(CallToolRequestParams::new(name))
            .await
            .unwrap_err();
        assert!(
            matches!(failure, ServiceError::McpError(ref error)
                if error.code == ErrorCode::INVALID_PARAMS && error.message.contains("tool not found")),
            "{failure}"
        );
    }
    assert_eq!(
        read(client, "read_messages", json!({"conversation_id": CHAT})).await,
        chat
    );
}

#[tokio::test]
async fn stdout_only_contains_protocol_messages_and_eof_stops_the_process() {
    timeout(TIMEOUT, raw_session())
        .await
        .expect("server did not stop on EOF");
}

async fn raw_session() {
    let mut child = server();
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let initialize = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}
    }});
    stdin
        .write_all(format!("{initialize}\n").as_bytes())
        .await
        .unwrap();
    let init: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    assert_eq!(init["id"], 1);
    assert_eq!(init["result"]["protocolVersion"], "2025-11-25");
    let messages = [
        json!({"jsonrpc":"2.0", "method":"notifications/initialized"}),
        json!({"jsonrpc":"2.0", "id":2, "method":"tools/list"}),
        json!({"jsonrpc":"2.0", "method":"notifications/cancelled", "params":{"requestId":2}}),
        json!({"jsonrpc":"2.0", "id":3, "method":"ping"}),
    ];
    for message in messages {
        stdin
            .write_all(format!("{message}\n").as_bytes())
            .await
            .unwrap();
    }
    // The list may have completed before cancellation. The session must still answer ping.
    let mut input = Some(stdin);
    let mut listed = false;
    while let Some(line) = lines.next_line().await.unwrap() {
        let response: Value = serde_json::from_str(&line).unwrap();
        assert_eq!(response["jsonrpc"], "2.0");
        match response["id"].as_u64() {
            Some(2) if !listed => listed = true,
            Some(3) if input.is_some() => {
                assert_eq!(response["result"], json!({}));
                drop(input.take());
            }
            _ => panic!("unexpected stdout: {response}"),
        }
    }
    assert!(input.is_none(), "EOF before ping response");
    let output = child.wait_with_output().await.unwrap();
    assert!(output.status.success());
    assert!(output.stderr.is_empty());
}

#[tokio::test]
async fn empty_input_is_a_clean_shutdown_and_demo_is_explicit() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("data");
    for demo in [true, false] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_teams-mcp"));
        command.arg("stdio").env("TEAMS_MCP_HOME", &root);
        if demo {
            command.arg("--demo");
        }
        let output = timeout(TIMEOUT, command.output()).await.unwrap().unwrap();
        assert!(output.status.success());
        assert!(output.stdout.is_empty() && output.stderr.is_empty());
        assert_eq!(root.exists(), !demo);
    }
}

#[tokio::test]
async fn invalid_input_is_rejected_without_echoing_its_contents() {
    // Keep stdin open. An oversized line must be rejected before the next newline or EOF.
    for input in [
        b"private test content\n".to_vec(),
        vec![b' '; 24 * 1024 * 1024 + 1],
    ] {
        timeout(TIMEOUT, async {
            let mut child = server();
            let mut stdin = child.stdin.take().unwrap();
            stdin.write_all(&input).await.unwrap();
            let output = child.wait_with_output().await.unwrap();
            assert!(!output.status.success());
            assert!(output.stdout.is_empty());
            assert_eq!(
                String::from_utf8(output.stderr).unwrap().trim(),
                "teams-mcp: invalid or oversized MCP input"
            );
        })
        .await
        .expect("server did not stop on invalid input");
    }
}
