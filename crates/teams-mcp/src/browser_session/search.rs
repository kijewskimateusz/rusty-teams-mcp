use super::history::{CHANNEL, SEARCH, search, search_body};
use super::*;
use crate::requests::{Mode, Search};

fn hit(id: &str, message: &str) -> Value {
    json!({"ClientThreadId":id, "InternetMessageId":message, "Preview":"sample",
        "DateTimeSent":"2026-03-01T10:00:00Z"})
}

fn request(input: Value) -> Read {
    Read::Search(serde_json::from_value::<Search>(input).unwrap())
}

async fn allow_all(manager: &Manager) {
    manager
        .owner(
            OwnerCommand::Access {
                chats: Some(Access::All),
                channels: Some(Access::All),
                activity: None,
                saved: None,
            },
            CancellationToken::new(),
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn small_pages_advance_by_requested_size_even_when_every_hit_was_filtered() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    fake.answer(
        SEARCH,
        search_body(
            vec![hit(OTHER, "a"), hit("19:private@thread.tacv2", "b")],
            true,
        ),
    );
    let first = manager
        .read(request(
            json!({"query":"sample","limit":2,"include_diagnostics":true}),
        ))
        .await
        .unwrap();
    assert_eq!(first["hits"], json!([]));
    assert_eq!(first["partial"], true);
    assert_eq!(first["diagnostics"].as_object().unwrap().len(), 3);
    for field in ["query_ms", "channels_ms", "chats_ms"] {
        assert!(first["diagnostics"][field].is_u64());
    }
    assert!(
        fake.0
            .lock()
            .unwrap()
            .calls
            .iter()
            .all(|url| !url.contains("/conversations/") && !url.contains("/joinedTeams"))
    );
    fake.answer(SEARCH, search_body(vec![hit(CHAT, "c")], false));
    let second = manager
        .read(request(
            json!({"query":"sample","cursor":first["next_cursor"],"limit":1}),
        ))
        .await
        .unwrap();
    assert_eq!(second["hits"][0]["message_id"], "c");
    assert!(second["next_cursor"].is_null());
    assert!(second.get("diagnostics").is_none());
    let script = fake.0.lock().unwrap();
    assert_eq!(script.search_pages.len(), 2);
    assert_eq!(script.search_pages[0]["size"], 2);
    assert_eq!(script.search_pages[0]["topResultsCount"], 2);
    assert_eq!(script.search_pages[1]["from"], 2);
    assert_eq!(script.search_pages[1]["size"], 1);
    assert!(script.search_pages[1].get("topResultsCount").is_none());
}

#[tokio::test]
async fn a_mixed_page_checks_each_chat_and_team_once_and_preserves_service_order() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    allow_all(&manager).await;
    let channel_b = "19:hidden@thread.tacv2";
    fake.answer(
        SEARCH,
        search_body(
            vec![
                hit(CHANNEL, "post"),
                hit(OTHER, "a"),
                hit(CHAT, "b"),
                hit(channel_b, "post"),
                hit(CHAT, "b"),
                hit(CHAT, "c"),
                hit("48:notes", "note"),
            ],
            true,
        ),
    );
    fake.answer(
        "/conversations/19%3Aother",
        json!({"id":OTHER,"threadProperties":{"productThreadType":"Chat"}}),
    );
    let result = manager
        .read(request(
            json!({"query":"sample","mode":"hybrid","limit":50}),
        ))
        .await
        .unwrap();
    let ids: Vec<_> = result["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["message_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["post", "a", "b", "post", "c", "note"]);
    assert_eq!(result["hits"][3]["conversation_id"], channel_b);
    fake.done();
    {
        let script = fake.0.lock().unwrap();
        assert_eq!(script.search_pages[0]["size"], 25);
        assert_eq!(script.parallel_reads, [2, 2]);
        for path in [
            "/joinedTeams",
            "/teams/team/channels",
            "/teams/other/channels",
            "/conversations/19%3Aalpha",
            "/conversations/19%3Aother",
        ] {
            assert_eq!(
                script.calls.iter().filter(|url| url.contains(path)).count(),
                1,
                "{path}"
            );
        }
    }
    // A previous page never authorizes channels for a later one.
    fake.answer(SEARCH, search_body(vec![hit(CHANNEL, "another")], false));
    fake.answer("/joinedTeams", json!({"value":[]}));
    let next = request(json!({"query":"sample","mode":"hybrid","cursor":result["next_cursor"]}));
    assert_eq!(manager.read(next).await, Err(Failure::NotFound));
    fake.done();
}

#[tokio::test]
async fn many_hits_use_bounded_batches_and_stop_after_the_last_needed_team() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    allow_all(&manager).await;
    let chat = |n| format!("19:group{n}@thread.v2");
    let channel = |n| format!("19:channel{n}@thread.tacv2");
    let hits = (0..8)
        .flat_map(|n| [hit(&chat(n), "message"), hit(&channel(n), "post")])
        .collect();
    fake.answer(SEARCH, search_body(hits, false));
    let teams: Vec<_> = (0..13)
        .map(|n| json!({"id":format!("team{n:02}"), "displayName":"Team"}))
        .collect();
    fake.answer("/joinedTeams", json!({"value":teams}));
    for n in 0..12 {
        fake.answer(
            &format!("/teams/team{n:02}/channels"),
            json!({
                "value":[{"id":channel(n),"displayName":"General"}]
            }),
        );
    }
    for n in 0..8 {
        fake.answer(
            &format!("/conversations/19%3Agroup{n}"),
            json!({
                "id":chat(n),"threadProperties":{"productThreadType":"Chat"}
            }),
        );
    }
    let result = manager.read(search(Mode::Server, "sample")).await.unwrap();
    assert_eq!(result["hits"].as_array().unwrap().len(), 16);
    fake.done();
    let script = fake.0.lock().unwrap();
    assert_eq!(script.parallel_reads, [6, 6, 6, 2]);
    assert!(
        !script
            .calls
            .iter()
            .any(|url| url.contains("/teams/team12/channels"))
    );
}

#[tokio::test]
async fn batched_checks_reject_mismatched_ids_and_enforce_history_clears() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.signed_in(&dir).await;
    allow_all(&manager).await;
    let hits = vec![hit(OTHER, "cleared"), hit(CHAT, "ok")];
    fake.answer(SEARCH, search_body(hits.clone(), false));
    fake.answer(
        "/conversations/19%3Aother",
        json!({
            "id":OTHER,"threadProperties":{"productThreadType":"Chat"},
            "lastMessage":{"originalarrivaltime":"2026-05-01T00:00:00Z"},
            "properties":{"clearHistoryTime":1775001600000_i64}
        }),
    );
    let result = manager.read(search(Mode::Server, "sample")).await.unwrap();
    assert_eq!(result["hits"].as_array().unwrap().len(), 1);
    assert_eq!(result["hits"][0]["message_id"], "ok");
    fake.answer(SEARCH, search_body(hits, false));
    fake.answer(
        "/conversations/19%3Aother",
        json!({"id":CHAT,"threadProperties":{"productThreadType":"Chat"}}),
    );
    assert_eq!(
        manager.read(search(Mode::Server, "sample")).await,
        Err(Failure::AccessDenied)
    );
    fake.done();
}

#[tokio::test(start_paused = true)]
async fn a_failed_batch_never_releases_other_hits_or_falls_back_to_cache() {
    for (status, error) in [
        (401, Failure::LoginRequired),
        (403, Failure::AccessDenied),
        (429, Failure::RateLimited),
        (503, Failure::Offline),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let manager = fake.signed_in(&dir).await;
        allow_all(&manager).await;
        manager.read(page()).await.unwrap();
        fake.answer(
            SEARCH,
            search_body(vec![hit(CHAT, "ok"), hit(OTHER, "denied")], false),
        );
        let attempts = if matches!(status, 401 | 429) { 2 } else { 1 };
        for _ in 0..attempts {
            fake.0.lock().unwrap().answers.push_back((
                "/conversations/19%3Aother".into(),
                status,
                json!({"error":"private response"}),
            ));
        }
        assert_eq!(
            manager.read(search(Mode::Hybrid, "First")).await,
            Err(error)
        );
        fake.done();
        assert!(!manager.status().to_string().contains("private"));
        let script = fake.0.lock().unwrap();
        assert_eq!(
            script
                .calls
                .iter()
                .filter(|url| url.contains("/conversations/19%3Aother"))
                .count(),
            attempts
        );
        assert_eq!(script.parallel_reads, [2]);
    }
}
