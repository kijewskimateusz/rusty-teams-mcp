use super::*;
use crate::requests::{Filter, Item, Mode, Search};

pub(super) const CHANNEL: &str = "19:channel@thread.tacv2";
const MESSAGES: &str =
    "https://graph.microsoft.com/v1.0/teams/team/channels/19%3Achannel%40thread.tacv2/messages";
fn catalog() -> String {
    format!(
        "{}api/chatsvc/emea/v1/users/ME/conversations",
        App::Teams.start_url(false)
    )
}
pub(super) const SEARCH: &str = "/searchservice/api/v2/query";

impl Fake {
    pub(super) fn answer(&self, path: &str, body: Value) {
        self.0
            .lock()
            .unwrap()
            .answers
            .push_back((path.into(), 200, body));
    }
    pub(super) fn calls(&self) -> usize {
        self.0.lock().unwrap().calls.len()
    }
    pub(super) fn done(&self) {
        assert!(self.0.lock().unwrap().answers.is_empty());
    }
    pub(super) async fn signed_in(&self, dir: &tempfile::TempDir) -> Arc<Manager> {
        let server = self.manager(dir);
        server
            .owner(
                OwnerCommand::Login {
                    browser: None,
                    chats: Some(Access::Selected([CHAT.to_owned()].into())),
                    channels: Some(Access::Selected([CHANNEL.to_owned()].into())),
                    activity: None,
                    saved: None,
                },
                CancellationToken::new(),
            )
            .await
            .unwrap();
        server
    }
}

pub(super) fn post(id: &str, text: &str) -> Value {
    json!({"id":id,"createdDateTime":"2026-03-01T10:00:00Z",
        "from":{"user":{"id":"a","displayName":"Example"}},"body":{"contentType":"text","content":text}})
}

fn chat_message(id: &str, text: &str) -> Value {
    json!({"id":id,"messagetype":"Text","content":text,"originalarrivaltime":"2026-03-01T10:00:00Z"})
}

fn history(root: Option<&str>) -> History {
    History {
        conversation_id: CHANNEL.into(),
        thread_root_id: root.map(str::to_owned),
        limit: Some(50),
        ..Default::default()
    }
}

pub(super) fn search(mode: Mode, query: &str) -> Read {
    Read::Search(Search {
        query: query.into(),
        mode,
        ..Default::default()
    })
}

pub(super) fn search_body(items: Vec<Value>, more: bool) -> Value {
    let rows: Vec<_> = items
        .into_iter()
        .map(|source| json!({"Source":source}))
        .collect();
    json!({"EntitySets":[{"EntityType":"Message","ResultSets":[{"Total":90210,
          "MoreResultsAvailable":more,"Results":rows}]}]})
}

#[tokio::test]
async fn filtered_directory_finds_chat_201_without_fetching_any_history() {
    let temp = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&temp).await;
    for n in 0..4 {
        let entries: Vec<_> = (0..50)
            .map(|i| {
                json!({"id":format!("19:denied{n}-{i}@thread.v2"),
            "threadProperties":{"productThreadType":"Chat"}})
            })
            .collect();
        fake.answer("/conversations?",json!({"conversations":entries,"_metadata":{"backwardLink":format!("{}?token={n}",catalog())}}));
    }
    fake.answer("token=3",json!({"conversations":[
        {"id":CHAT,"threadProperties":{"productThreadType":"Chat","topic":"Allowed"},"properties":{"alerts":"false"}}
    ]}));
    let list = manager.read(Read::Chats(List::default())).await.unwrap();
    assert_eq!(list["chats"][0]["id"], CHAT);
    assert_eq!(list["chats"][0]["muted"], true);
    assert_eq!(list["partial"], false);
    assert_eq!(fake.0.lock().unwrap().pages(), 0);
    fake.done();
    let teams = manager.read(Read::Teams(List::default())).await.unwrap();
    assert_eq!(teams["items"], json!([{"id":"team","name":"Platform"}]));
    let channels = manager.read(Read::Channels(List::default())).await.unwrap();
    assert_eq!(channels["channels"].as_array().unwrap().len(), 1);
    assert_eq!(channels["channels"][0]["team_id"], "team");
    assert!(!channels.to_string().contains("Denied"));
}

#[tokio::test]
async fn unseen_post_after_restart_pages_through_207_replies_without_expansion() {
    let temp = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let initial = fake.signed_in(&temp).await;
    initial.shutdown().await.unwrap();
    drop(initial);
    let server = fake.manager(&temp);
    let mut args = history(Some("post"));
    let mut ids = std::collections::BTreeSet::new();
    for offset in (0..207).step_by(50) {
        fake.answer("/messages/post", post("post", "Opening"));
        let replies: Vec<_> = (offset..(offset + 50).min(207))
            .map(|n| post(&format!("r{n:03}"), "Reply"))
            .collect();
        let mut body = json!({"value":replies});
        if offset < 200 {
            body["@odata.nextLink"] =
                json!(format!("{MESSAGES}/post/replies?opaque={}", offset + 50));
        }
        fake.answer("/messages/post/replies?", body);
        let data = server.read(Read::Thread(args.clone())).await.unwrap();
        assert_eq!(data["root"]["text"], "Opening");
        assert!(!data.to_string().contains("opaque="));
        assert_eq!(data["replies_loaded"], offset == 200);
        assert_eq!(data["partial"], offset != 200);
        for reply in data["replies"].as_array().unwrap() {
            assert_eq!(reply["thread_root_id"], "post");
            assert!(ids.insert(reply["message_id"].as_str().unwrap().to_owned()));
        }
        args.cursor = data["next_cursor"].as_str().map(str::to_owned);
        assert_eq!(args.cursor.is_none(), offset == 200);
    }
    fake.done();
    assert_eq!(ids.len(), 207);
    assert_eq!(fake.0.lock().unwrap().launches, [true, false]);
    assert!(
        fake.0
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|url| url.ends_with("?opaque=200"))
    );
}

#[tokio::test]
async fn keyset_and_opaque_history_cursor_survive_ties_but_not_an_access_change() {
    let temp = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.signed_in(&temp).await;
    fake.answer("/messages?",json!({"messages":[chat_message("a","A"),chat_message("b","B")],
        "_metadata":{"backwardLink":format!("{}/19%3Aalpha%40thread.v2/messages?syncState=internal",catalog())}}));
    let mut args = History {
        conversation_id: CHAT.into(),
        limit: Some(1),
        ..Default::default()
    };
    let first = server.read(Read::Messages(args.clone())).await.unwrap();
    assert_eq!(first["messages"][0]["message_id"], "b");
    assert!(!first.to_string().contains("syncState"));
    args.cursor = Some(first["next_cursor"].as_str().unwrap().into());
    let mut different = args.clone();
    different.before_message_id = Some("abc".into());
    let calls = fake.calls();
    assert_eq!(
        server.read(Read::Messages(different)).await,
        Err(Failure::CursorExpired)
    );
    assert_eq!(fake.calls(), calls);
    let next = server.read(Read::Messages(args.clone())).await.unwrap();
    assert_eq!(next["messages"][0]["message_id"], "a");
    args.cursor = Some(next["next_cursor"].as_str().unwrap().into());
    fake.answer(
        "syncState=internal",
        json!({"messages":[chat_message("a","duplicate"),chat_message("0","older")],
        "_metadata":{"backwardLink":"https://unrelated.example/not-a-conversation"}}),
    );
    let last = server.read(Read::Messages(args.clone())).await.unwrap();
    assert_eq!(last["messages"][0]["message_id"], "0");
    assert_eq!(last["partial"], true);
    assert_eq!(last["warnings"][0], "continuation_unavailable");
    assert!(last["next_cursor"].is_null());
    fake.done();
    server
        .owner(
            OwnerCommand::Access {
                chats: Some(Access::All),
                channels: None,
                activity: None,
                saved: None,
            },
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let calls = fake.calls();
    assert_eq!(
        server.read(Read::Messages(args)).await,
        Err(Failure::CursorExpired)
    );
    assert_eq!(fake.calls(), calls);
}

#[tokio::test]
async fn scoped_reply_ids_are_searchable_independently_and_delete_hides_only_its_post() {
    let temp = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.signed_in(&temp).await;
    for root in ["one", "two"] {
        fake.answer(&format!("/messages/{root}"), post(root, "Root"));
        fake.answer(
            &format!("/messages/{root}/replies?"),
            json!({"value":[post("same","shared content")]}),
        );
        server
            .read(Read::Thread(history(Some(root))))
            .await
            .unwrap();
    }
    let item = Item {
        conversation_id: CHANNEL.into(),
        message_id: "same".into(),
        ..Default::default()
    };
    let calls = fake.calls();
    let hits = server.read(search(Mode::Cache, "shared")).await.unwrap();
    assert_eq!(hits["hits"].as_array().unwrap().len(), 2);
    assert_eq!(hits["partial"], true);
    assert_eq!(
        server.read(Read::Message(item.clone())).await,
        Err(Failure::ThreadRootRequired)
    );
    assert_eq!(calls, fake.calls());
    fake.answer("/messages/two/replies/same", post("same", "shared content"));
    let link = server
        .read(Read::Link(Item {
            thread_root_id: Some("two".into()),
            ..item
        }))
        .await
        .unwrap();
    assert!(
        link["link"]
            .as_str()
            .unwrap()
            .contains("parentMessageId=two")
    );
    fake.answer("/messages/one",json!({"id":"one","isDeleted":true,"body":{"contentType":"text","content":"must not leak"}}));
    let deleted = server
        .read(Read::Thread(history(Some("one"))))
        .await
        .unwrap();
    assert_eq!(deleted["warnings"][0], "root_deleted");
    assert!(!deleted.to_string().contains("must not leak"));
    let current = server.read(search(Mode::Cache, "shared")).await.unwrap();
    assert_eq!(current["hits"].as_array().unwrap().len(), 1);
    assert_eq!(current["hits"][0]["thread_root_id"], "two");
    let results = ["one", "two"]
        .into_iter()
        .map(|root| {
            json!({"ClientThreadId":CHANNEL,
        "ParentMessageId":root,"InternetMessageId":"same","Preview":"shared remote"})
        })
        .collect();
    fake.answer(SEARCH, search_body(results, false));
    let hybrid = server.read(search(Mode::Hybrid, "shared")).await.unwrap();
    assert_eq!(hybrid["hits"].as_array().unwrap().len(), 1);
    assert_eq!(hybrid["hits"][0]["source"], "server");
    assert_eq!(hybrid["hits"][0]["thread_root_id"], "two");
    fake.done();
}

#[tokio::test]
async fn chat_context_and_before_use_anchored_windows_without_opening_recent_history() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.signed_in(&dir).await;
    let data = json!({"messages":[chat_message("c","after"),chat_message("b","anchor"),chat_message("a","before")]});
    fake.answer("/messages/b?", chat_message("b", "anchor"));
    fake.answer("/messages/epochTimeStamp/b?", data.clone());
    let item = Item {
        conversation_id: CHAT.into(),
        message_id: "b".into(),
        context_before: Some(1),
        context_after: Some(1),
        ..Default::default()
    };
    let result = server.read(Read::Message(item)).await.unwrap();
    assert_eq!(result["before"][0]["text"], "before");
    assert_eq!(result["after"][0]["text"], "after");
    assert_eq!(result["message"]["text"], "anchor");
    fake.answer("/messages/epochTimeStamp/b?", data);
    let list = server
        .read(Read::Messages(History {
            conversation_id: CHAT.into(),
            before_message_id: Some("b".into()),
            ..Default::default()
        }))
        .await
        .unwrap();
    assert_eq!(list["messages"].as_array().unwrap().len(), 1);
    assert_eq!(list["messages"][0]["message_id"], "a");
    assert_eq!(fake.0.lock().unwrap().pages(), 0);
    fake.done();
}

#[tokio::test]
async fn recent_messages_report_coverage_and_time_bounds_without_reading_other_chats() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.signed_in(&dir).await;
    let filter = Filter {
        conversation_id: Some(CHAT.into()),
        since: Some("2026-01-02T00:00:00Z".into()),
        ..Default::default()
    };
    let data = server.read(Read::Recent(filter)).await.unwrap();
    assert_eq!(data["messages"].as_array().unwrap().len(), 1);
    assert_eq!(data["messages"][0]["message_id"], "m2");
    assert_eq!(data["coverage"][0]["conversation_id"], CHAT);
    assert_eq!(fake.0.lock().unwrap().pages(), 1);
    assert!(
        fake.0
            .lock()
            .unwrap()
            .calls
            .iter()
            .all(|url| !url.contains("/joinedTeams") && !url.contains("/conversations?"))
    );
}

#[tokio::test]
async fn server_search_filters_before_paging_and_distinguishes_failure_from_zero_hits() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.signed_in(&dir).await;
    let hidden = json!({"ClientThreadId":OTHER,"InternetMessageId":"secret","Preview":"forbidden"});
    let allowed = json!({"ClientThreadId":CHAT,"InternetMessageId":"ok","Preview":"hello"});
    fake.answer(SEARCH, search_body(vec![hidden, allowed], true));
    let input: Search = serde_json::from_value(json!({"query":"hello","limit":1})).unwrap();
    let results = server.read(Read::Search(input.clone())).await.unwrap();
    assert!(!results.to_string().contains("forbidden") && !results.to_string().contains("90210"));
    assert_eq!(results["hits"][0]["snippet"], "hello");
    let mut next = input;
    next.filter.cursor = Some(results["next_cursor"].as_str().unwrap().to_owned());
    fake.answer(SEARCH, search_body(vec![], false));
    let last = server.read(Read::Search(next)).await.unwrap();
    assert_eq!(last["hits"], json!([]));
    assert_eq!(last["partial"], false);
    fake.answer(SEARCH, json!({"error":"not a search response"}));
    assert_eq!(
        server.read(search(Mode::Server, "hello")).await,
        Err(Failure::CapabilityUnavailable)
    );
    fake.done();
}

#[tokio::test]
async fn a_denial_blocks_previously_cached_data_and_access_changes_erase_it() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.signed_in(&dir).await;
    server.read(page()).await.unwrap();
    let cached = server.read(search(Mode::Cache, "First")).await.unwrap();
    assert_eq!(cached["hits"][0]["message_id"], "m1");
    fake.0.lock().unwrap().status = Some(403);
    assert_eq!(server.read(page()).await, Err(Failure::AccessDenied));
    let calls = fake.calls();
    assert_eq!(
        server.read(search(Mode::Cache, "First")).await,
        Err(Failure::CacheUnavailable)
    );
    assert_eq!(fake.calls(), calls);
    fake.0.lock().unwrap().status = None;
    server.read(Read::Me).await.unwrap();
    assert_eq!(
        server.read(search(Mode::Cache, "First")).await.unwrap()["hits"],
        json!([])
    );
    server.read(page()).await.unwrap();
    server
        .owner(
            OwnerCommand::Access {
                chats: Some(Access::None),
                channels: None,
                activity: None,
                saved: None,
            },
            CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        server.read(search(Mode::Cache, "First")).await.unwrap()["hits"],
        json!([])
    );
}

#[tokio::test]
async fn thread_activity_and_cross_thread_links_are_checked() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.signed_in(&dir).await;
    let mut active = post("a", "Older post");
    active["replies"] = json!([{"id":"r","createdDateTime":"2026-03-10T00:00:00Z"}]);
    fake.answer(
        "/messages?",
        json!({"value":[post("b","Newer post"),active]}),
    );
    let threads = server.read(Read::Threads(history(None))).await.unwrap();
    assert_eq!(threads["items"][0]["message_id"], "a");
    fake.answer("/messages/root", post("root", "root"));
    fake.answer("/replies?",json!({"value":[post("1","reply")],"@odata.nextLink":format!("{MESSAGES}/other/replies?wrong=1")}));
    let mut args = history(Some("root"));
    let first = server.read(Read::Thread(args.clone())).await.unwrap();
    args.cursor = Some(first["next_cursor"].as_str().unwrap().into());
    fake.answer("/messages/root", post("root", "root"));
    assert_eq!(
        server.read(Read::Thread(args)).await,
        Err(Failure::CursorExpired)
    );
    assert!(
        fake.0
            .lock()
            .unwrap()
            .calls
            .iter()
            .all(|url| !url.contains("wrong=1"))
    );
    fake.done();
}

#[tokio::test]
async fn large_unicode_body_has_a_resumable_offset() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.signed_in(&dir).await;
    let body = "ż".repeat(9000);
    let mut item = Item {
        conversation_id: CHAT.into(),
        message_id: "msg".into(),
        ..Default::default()
    };
    fake.answer("/messages/msg?", chat_message("msg", &body));
    let first = server.read(Read::Message(item.clone())).await.unwrap();
    assert_eq!(first["partial"], true);
    item.text_offset = Some(first["message"]["next_text_offset"].as_u64().unwrap() as usize);
    fake.answer("/messages/msg?", chat_message("msg", &body));
    let rest = server.read(Read::Message(item)).await.unwrap();
    assert_eq!(rest["partial"], false);
    let text = first["message"]["text"].as_str().unwrap().to_string()
        + rest["message"]["text"].as_str().unwrap();
    assert_eq!(text, body);
}

#[tokio::test]
async fn reply_before_anchor_is_exclusive_across_out_of_order_pages() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.signed_in(&dir).await;
    let mut args = history(Some("post"));
    args.before_message_id = Some("c".into());
    fake.answer("/messages/post", post("post", "Opening"));
    fake.answer("/post/replies/c", post("c", "Anchor"));
    fake.answer(
        "/post/replies?",
        json!({"value":[post("d","After"),post("c","Anchor"),post("b","Before")],
        "@odata.nextLink":format!("{MESSAGES}/post/replies?opaque=1")}),
    );
    let first = server.read(Read::Thread(args.clone())).await.unwrap();
    assert_eq!(first["replies"].as_array().unwrap().len(), 1);
    assert_eq!(first["replies"][0]["message_id"], "b");
    args.cursor = Some(first["next_cursor"].as_str().unwrap().into());
    fake.answer("/messages/post", post("post", "Opening"));
    fake.answer(
        "opaque=1",
        json!({"value":[post("a","Before"),post("b","Overlap"),post("z","Later")]}),
    );
    let last = server.read(Read::Thread(args)).await.unwrap();
    assert_eq!(last["replies"].as_array().unwrap().len(), 1);
    assert_eq!(last["replies"][0]["message_id"], "a");
    assert_eq!(last["replies_loaded"], true);
    fake.done();
}

#[tokio::test]
async fn point_deletion_invalidates_cursors_and_suppresses_stale_search_hits() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.signed_in(&dir).await;
    let mut h = History {
        conversation_id: CHAT.into(),
        limit: Some(1),
        ..Default::default()
    };
    let data = server.read(Read::Messages(h.clone())).await.unwrap();
    h.cursor = Some(data["next_cursor"].as_str().unwrap().into());
    let mut removed = chat_message("m1", "must be hidden");
    removed["properties"] = json!({"deletetime":"1780012345000"});
    fake.answer("/messages/m1?", removed);
    let args = Item {
        conversation_id: CHAT.into(),
        message_id: "m1".into(),
        ..Default::default()
    };
    let result = server.read(Read::Message(args)).await.unwrap();
    assert!(result["message"].is_null());
    assert_eq!(result["warnings"][0], "message_deleted");
    assert!(!result.to_string().contains("must be hidden"));
    assert_eq!(
        server.read(Read::Messages(h)).await,
        Err(Failure::CursorExpired)
    );
    fake.answer(
        SEARCH,
        search_body(
            vec![json!({"ClientThreadId":CHAT,"InternetMessageId":"m1","Preview":"First"})],
            false,
        ),
    );
    assert_eq!(
        server.read(search(Mode::Hybrid, "First")).await.unwrap()["hits"],
        json!([])
    );
    fake.done();
}

#[tokio::test]
async fn empty_chat_pages_can_continue_but_cycles_are_partial() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.signed_in(&dir).await;
    for n in [1, 2, 1] {
        fake.answer("/conversations?",json!({"conversations":[],"_metadata":{"backwardLink":format!("{}?token={n}",catalog())}}));
    }
    let data = server.read(Read::Chats(List::default())).await.unwrap();
    assert_eq!(data["chats"], json!([]));
    assert_eq!(data["partial"], true);
    assert!(data["next_cursor"].is_null());
    assert_eq!(data["warnings"][0], "continuation_unavailable");
    fake.done();
}

#[tokio::test]
async fn recent_pages_keep_coverage_and_a_hidden_chat_loses_its_cached_snippets() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.signed_in(&dir).await;
    let mut filter = Filter {
        conversation_id: Some(CHAT.into()),
        since: Some("2025-01-01T00:00:00Z".into()),
        limit: Some(1),
        ..Default::default()
    };
    let first = server.read(Read::Recent(filter.clone())).await.unwrap();
    filter.cursor = Some(first["next_cursor"].as_str().unwrap().into());
    let next = server.read(Read::Recent(filter)).await.unwrap();
    assert_eq!(first["coverage"], next["coverage"]);
    assert_eq!(next["messages"][0]["message_id"], "m1");
    assert_eq!(fake.0.lock().unwrap().pages(), 1);
    fake.answer("/conversations?",json!({"conversations":[{"id":CHAT,"threadProperties":{"productThreadType":"Chat"},"properties":{"clearHistoryTime":"1780012345000"}}]}));
    let chats = server.read(Read::Chats(List::default())).await.unwrap();
    assert_eq!(chats["chats"], json!([]));
    assert_eq!(
        server.read(search(Mode::Cache, "First")).await.unwrap()["hits"],
        json!([])
    );
    fake.done();
}

#[tokio::test]
async fn channel_details_and_members_are_fetched_only_on_request() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.signed_in(&dir).await;
    let mut input = crate::requests::Conversation {
        conversation_id: CHANNEL.into(),
        team_id: Some("team".into()),
        include_members: None,
        check_self_only: false,
    };
    let state = json!({"id":CHANNEL,"properties":{"alerts":"false"}});
    fake.answer("/conversations/19%3Achannel", state.clone());
    let channel = server
        .read(Read::Conversation(input.clone()))
        .await
        .unwrap();
    assert_eq!(channel["muted"], true);
    assert_eq!(channel["team_id"], "team");
    assert!(channel.get("members").is_none());
    assert!(
        fake.0
            .lock()
            .unwrap()
            .calls
            .iter()
            .all(|url| !url.contains("/members"))
    );
    input.include_members = Some(true);
    fake.answer("/conversations/19%3Achannel", state);
    fake.answer(
        "/members?",
        json!({"value":[{"userId":"member","displayName":"Example","roles":["owner"]}]}),
    );
    let channel = server.read(Read::Conversation(input)).await.unwrap();
    assert_eq!(channel["members"][0]["user_id"], "member");
    assert!(
        fake.0
            .lock()
            .unwrap()
            .calls
            .iter()
            .all(|url| !url.contains("/messages"))
    );
    fake.done();
}

#[tokio::test]
async fn picker_directory_is_private_even_with_chat_access_off() {
    use crate::manager::directory::{Directory, DirectoryRequest};
    let temp = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&temp).await;
    let first = manager.menu_permissions(Default::default()).unwrap();
    let snapshot = manager
        .menu_permissions(crate::PermissionChange {
            revision: Some(first.revision),
            chats: Some(false),
            ..Default::default()
        })
        .unwrap();
    let query = |directory| DirectoryRequest {
        revision: snapshot.revision.clone(),
        directory,
        cursor: None,
    };
    let listener = tokio::spawn(crate::control::serve(manager.clone(), None));
    tokio::task::yield_now().await;
    let chats: Value = crate::control::owner_request(
        &manager.profile,
        &OwnerCommand::MenuDirectory(query(Directory::Chats)),
    )
    .await
    .unwrap();
    let rows = chats["items"].as_array().unwrap();
    assert!(
        rows.iter()
            .any(|r| r["id"] == OTHER && r["title"] == "Forbidden")
    );
    assert!(rows.iter().any(|r| r["id"] == "48:notes"));
    assert!(
        rows.iter()
            .all(|r| r.as_object().unwrap().len() == 4 && r["id"] != "48:notifications")
    );
    assert_eq!(
        manager.read(Read::Chats(List::default())).await,
        Err(Failure::AccessDenied)
    );
    let channels = manager
        .menu_directory(query(Directory::Channels))
        .await
        .unwrap();
    assert!(
        channels["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["team"] == "Platform" && r["title"] == "General")
    );
    assert!(channels.to_string().contains("Denied channel"));
    let client = manager.read(Read::Channels(List::default())).await.unwrap();
    assert!(!client.to_string().contains("Denied channel"));
    assert_eq!(fake.0.lock().unwrap().pages(), 0);
    assert_eq!(
        manager
            .menu_permissions(Default::default())
            .unwrap()
            .revision,
        snapshot.revision
    );

    manager
        .menu_permissions(crate::PermissionChange {
            revision: Some(snapshot.revision.clone()),
            channels: Some(false),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(
        manager.menu_directory(query(Directory::Chats)).await,
        Err(Failure::VersionConflict)
    );
    listener.abort();
}

#[tokio::test]
async fn picker_cursors_are_isolated_and_identity_changes_fail_closed() {
    use crate::manager::directory::{Directory, DirectoryRequest};
    let temp = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&temp).await;
    let revision = manager
        .menu_permissions(Default::default())
        .unwrap()
        .revision;
    let query = |cursor| DirectoryRequest {
        revision: revision.clone(),
        directory: Directory::Chats,
        cursor,
    };
    fake.answer(
        "/conversations?",
        json!({"conversations":[
        {"id":CHAT, "threadProperties":{"productThreadType":"Chat","topic":"First"}}
    ],"_metadata":{"backwardLink":format!("{}?token=picker", catalog())}}),
    );
    let first = manager.menu_directory(query(None)).await.unwrap();
    let cursor = first["cursor"].as_str().unwrap().to_owned();
    assert_eq!(
        manager
            .read(Read::Chats(List {
                cursor: Some(cursor.clone()),
                ..Default::default()
            }))
            .await,
        Err(Failure::CursorExpired)
    );
    fake.answer(
        "token=picker",
        json!({"conversations":[
            {"id":OTHER, "threadProperties":{"productThreadType":"Chat","topic":"Second"}}
        ]}),
    );
    let second = manager.menu_directory(query(Some(cursor))).await.unwrap();
    assert_eq!(second["items"][0]["id"], OTHER);
    assert!(second["cursor"].is_null());
    fake.done();
    fake.0.lock().unwrap().changed_tenant = true;
    assert_eq!(
        manager.menu_directory(query(None)).await,
        Err(Failure::IdentityMismatch)
    );
    assert_eq!(manager.status()["state"], "identity_mismatch");
    assert_eq!(manager.status()["chat_access"], "none");
}

#[tokio::test]
async fn picker_invalidates_client_snippets_after_a_clear_or_remote_denial() {
    use crate::manager::directory::{Directory, DirectoryRequest};
    let temp = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&temp).await;
    let query = || DirectoryRequest {
        revision: manager
            .menu_permissions(Default::default())
            .unwrap()
            .revision,
        directory: Directory::Chats,
        cursor: None,
    };
    let cached = || manager.read(search(Mode::Cache, "First"));
    manager.read(page()).await.unwrap();
    assert_eq!(cached().await.unwrap()["hits"][0]["message_id"], "m1");
    fake.answer(
        "/conversations?",
        json!({"conversations":[
            {"id":CHAT, "threadProperties":{"productThreadType":"Chat"},
             "properties":{"clearHistoryTime":"1780012345000"}}
        ]}),
    );
    manager.menu_directory(query()).await.unwrap();
    assert_eq!(cached().await.unwrap()["hits"], json!([]));
    manager.read(page()).await.unwrap();
    assert_eq!(cached().await.unwrap()["hits"][0]["message_id"], "m1");
    fake.0
        .lock()
        .unwrap()
        .answers
        .push_back(("/conversations?".into(), 403, json!({})));
    assert_eq!(
        manager.menu_directory(query()).await,
        Err(Failure::AccessDenied)
    );
    assert_eq!(cached().await, Err(Failure::CacheUnavailable));
    manager.read(Read::Me).await.unwrap();
    assert_eq!(cached().await.unwrap()["hits"], json!([]));
    fake.done();
}
