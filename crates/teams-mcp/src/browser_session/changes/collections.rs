use super::*;
use crate::requests::{PinList, SavedList};

#[derive(Default)]
pub(super) struct Collections {
    saved: Vec<Value>,
    folder: Option<String>,
    chat_pin: bool,
    channel_pin: bool,
    wrong_group: bool,
    follow: u8,
    fail_annotation: bool,
}

impl Collections {
    pub(super) fn handle(
        &mut self,
        path: &str,
        req: &Value,
        sent: &mut Vec<Value>,
    ) -> Option<Value> {
        let method = req["method"].as_str().unwrap();
        if path.ends_with("48:saved/messages") {
            assert_eq!(method, "GET");
            return response(200, json!({"messages":self.saved}));
        }
        if path.ends_with("/getrcmetadata") {
            assert_eq!(method, "POST");
            let body: Value = serde_json::from_str(req["body"].as_str().unwrap()).unwrap();
            assert_eq!(body["rootMessageIds"], json!([10]));
            return response(
                207,
                json!({"conversationId":CHANNEL,"rcMetadataList":[
                    {"rootMessageId":"10","statusCode":200,"rcMetadata":{"f":self.follow}}
                ]}),
            );
        }
        if path.ends_with("/teams/users/me") {
            let group = if self.wrong_group { "other" } else { "team" };
            return response(
                200,
                json!({"teams":[{"id":"19:team@thread.tacv2",
                "teamSiteInformation":{"groupId":group},"channels":[{"id":CHANNEL}]}]}),
            );
        }
        if path.ends_with("/pinbar") && method == "GET" {
            let mut rows = vec![];
            if self.chat_pin {
                let item = json!({"type":"pinmsg","pinBarItemId":"m1","pinnedMessageProperties":{"pinnedDateTime":100}});
                rows.push(match &self.folder {
                    Some(folder) => {
                        json!({"type":"folder","pinBarItemId":folder,"children":[item]})
                    }
                    None => item,
                })
            }
            return response(200, json!({"children":rows}));
        }
        if path.ends_with("/pins") {
            assert!(path.contains("/teams/19:team@thread.tacv2/channels/"));
            assert_eq!(method, "GET");
            if req["headers"]["x-ms-continuation"] == "more" {
                let mut pins = vec![];
                if self.channel_pin {
                    pins.push(json!({"id":10}));
                }
                return response(200, json!({"messages":pins}));
            }
            return response(200, json!({"messages":[],"continuationToken":"more"}));
        }
        if path.ends_with(&format!("/{CHANNEL}/messages")) && method == "GET" {
            return response(200, json!({"value":[history::post("10","Channel post")]}));
        }
        if path.ends_with("/messages/10/replies") && method == "GET" {
            return response(200, json!({"value":[]}));
        }
        if method == "GET" {
            return None;
        }
        let body: Value = req["body"]
            .as_str()
            .and_then(|b| serde_json::from_str(b).ok())
            .unwrap_or_default();
        let status = if path.ends_with("/pinbar") {
            self.chat_pin = method == "POST";
            200
        } else if path.ends_with("/posts/10/pin") {
            self.channel_pin = method == "POST";
            200
        } else if path.contains("/rcmetadata/") {
            if let Some(code) = body["f"].as_u64() {
                self.follow = code as u8;
            }
            200
        } else if body["emotions"]["key"] == "follow" {
            if self.fail_annotation { 403 } else { 200 }
        } else {
            return None;
        };
        let mut mutation = req.clone();
        mutation["body"] = body;
        sent.push(mutation);
        response(status, json!({}))
    }
}

fn saved(id: &str, root: &str, msg: &str) -> Value {
    json!({"properties":{"activity":{"activityType":"savedMessage","activityTimestamp":"2026-03-01T10:00:00Z",
        "sourceThreadId":id,"sourceReplyChainId":root,"sourceMessageId":msg,"messagePreview":"stale secret"}}})
}

async fn saved_access(server: &Manager, enabled: bool) {
    server
        .owner(
            OwnerCommand::Access {
                chats: None,
                channels: None,
                activity: None,
                saved: Some(enabled),
            },
            CancellationToken::new(),
        )
        .await
        .unwrap();
}

fn target(key: &str, id: &str, msg: &str, root: Option<&str>) -> MessageAction {
    MessageAction {
        idempotency_key: key.into(),
        target: Target {
            conversation_id: id.into(),
            thread_root_id: root.map(str::to_owned),
            message_id: msg.into(),
        },
    }
}

fn thread(key: &str) -> ThreadAction {
    ThreadAction {
        idempotency_key: key.into(),
        conversation_id: CHANNEL.into(),
        thread_root_id: "10".into(),
    }
}

#[tokio::test]
async fn saved_scope_precedes_source_reads_and_cursors_do_not_cross_filters_or_revocation() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    fake.service(|s| {
        s.collections.saved = vec![
            saved(OTHER, "secret", "secret"),
            saved("48:notifications", "x", "x"),
            saved(CHAT, "m1", "m1"),
            saved(CHAT, "m1", "m1"),
            saved(CHAT, "gone", "gone"),
            saved(CHANNEL, "10", "11"),
        ]
    });
    let read = |id: Option<&str>, cursor: Option<String>| {
        Read::Saved(SavedList {
            limit: Some(1),
            cursor,
            conversation_id: id.map(str::to_owned),
        })
    };
    let count = fake.calls();
    assert_eq!(
        manager.read(read(None, None)).await,
        Err(Failure::AccessDenied)
    );
    saved_access(&manager, true).await;
    assert_eq!(
        manager.read(read(Some(OTHER), None)).await,
        Err(Failure::AccessDenied)
    );
    assert_eq!(count, fake.calls());
    let first = manager.read(read(None, None)).await.unwrap();
    assert_eq!(first["items"][0]["preview"], "Before");
    assert!(!first.to_string().contains("secret"));
    let token = first["next_cursor"].as_str().unwrap().to_string();
    assert_eq!(
        manager.read(read(Some(CHAT), Some(token.clone()))).await,
        Err(Failure::CursorExpired)
    );
    let gap = manager.read(read(None, Some(token))).await.unwrap();
    assert_eq!(gap["items"], json!([]));
    assert_eq!(gap["warnings"], json!(["source_unavailable"]));
    let last = manager
        .read(read(
            None,
            Some(gap["next_cursor"].as_str().unwrap().into()),
        ))
        .await
        .unwrap();
    assert_eq!(last["items"][0]["thread_root_id"], "10");
    assert_eq!(last["items"][0]["message_id"], "11");
    assert_eq!(last["items"][0]["preview"], "Channel entry");
    assert_eq!(last["warnings"], json!(["source_unavailable"]));
    assert_eq!(last["next_cursor"], Value::Null);
    assert!(
        !fake
            .0
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|url| url.contains("secret") || url.contains("other%40"))
    );
    let next = manager.read(read(None, None)).await.unwrap()["next_cursor"]
        .as_str()
        .unwrap()
        .to_owned();
    saved_access(&manager, false).await;
    assert_eq!(
        manager.read(read(None, Some(next.clone()))).await,
        Err(Failure::AccessDenied)
    );
    saved_access(&manager, true).await;
    assert_eq!(
        manager.read(read(None, Some(next))).await,
        Err(Failure::CursorExpired)
    );
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn scoped_saves_target_the_exact_reply_without_reading_the_personal_list() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    let save = || Intent::SaveMessage(target("save", CHANNEL, "11", Some("10")));
    assert_eq!(manager.submit(save()).await, Err(Failure::AccessDenied));
    grant(&manager, Some(CHANNEL), &[Save], true).await;
    assert_eq!(manager.submit(save()).await.unwrap()["state"], "succeeded");
    assert_eq!(manager.submit(save()).await.unwrap()["state"], "succeeded");
    assert_eq!(
        manager
            .submit(Intent::UnsaveMessage(target(
                "unsave",
                CHANNEL,
                "11",
                Some("10")
            )))
            .await
            .unwrap()["state"],
        "succeeded"
    );
    let sent = fake.sent();
    assert_eq!(sent.len(), 2);
    for (req, state) in sent.iter().zip([1, 0]) {
        assert_eq!(req["method"], "PUT");
        assert!(req["url"].as_str().unwrap().ends_with("/rcmetadata/10"));
        assert_eq!(req["body"], json!({"mid":11,"s":state}));
    }
    assert!(
        !fake
            .0
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|url| url.contains("48%3Asaved"))
    );
}

#[tokio::test]
async fn saving_notes_uses_the_message_as_its_root_and_cannot_modify_another_chat() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    manager
        .owner(
            OwnerCommand::Access {
                chats: Some(Access::Selected(
                    [CHAT.to_owned(), "48:notes".to_owned()].into(),
                )),
                channels: None,
                activity: None,
                saved: Some(true),
            },
            CancellationToken::new(),
        )
        .await
        .unwrap();
    grant(&manager, Some("48:notes"), &[Save], true).await;
    fake.service(|s| {
        s.messages
            .insert("100".into(), raw("100", "Synthetic note"));
        s.collections.saved = vec![saved(CHAT, "100", "100"), saved("48:notes", "100", "100")];
    });
    let count = fake.calls();
    assert_eq!(
        manager
            .submit(Intent::SaveMessage(target("other", CHAT, "100", None)))
            .await,
        Err(Failure::AccessDenied)
    );
    assert_eq!(fake.calls(), count);
    let note = |key| target(key, "48:notes", "100", None);
    assert_eq!(
        manager
            .submit(Intent::SaveMessage(note("save")))
            .await
            .unwrap()["state"],
        "succeeded"
    );
    let list = manager
        .read(Read::Saved(SavedList {
            conversation_id: Some("48:notes".into()),
            ..Default::default()
        }))
        .await
        .unwrap();
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    assert_eq!(list["items"][0]["conversation_id"], "48:notes");
    assert!(list["items"][0]["thread_root_id"].is_null());
    assert_eq!(
        manager
            .submit(Intent::UnsaveMessage(note("remove")))
            .await
            .unwrap()["state"],
        "succeeded"
    );
    let sent = fake.sent();
    assert_eq!(sent.len(), 2);
    for (req, state) in sent.iter().zip([1, 0]) {
        assert!(
            req["url"]
                .as_str()
                .unwrap()
                .ends_with("/48%3Anotes/rcmetadata/100")
        );
        assert_eq!(req["body"], json!({"mid":100,"s":state}));
    }
}

#[tokio::test]
async fn saved_sources_share_the_directory_and_keep_distinct_channel_addresses() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    let other = "19:hidden@thread.tacv2";
    manager
        .owner(
            OwnerCommand::Access {
                chats: None,
                channels: Some(Access::Selected(
                    [CHANNEL.to_owned(), other.to_owned()].into(),
                )),
                activity: None,
                saved: Some(true),
            },
            CancellationToken::new(),
        )
        .await
        .unwrap();
    fake.service(|s| {
        s.collections.saved = vec![
            saved(CHANNEL, "10", "10"),
            saved(other, "10", "10"),
            saved(CHANNEL, "10", "10"),
        ]
    });
    let list = manager
        .read(Read::Saved(SavedList::default()))
        .await
        .unwrap();
    assert_eq!(list["items"].as_array().unwrap().len(), 2);
    assert_ne!(
        list["items"][0]["conversation_id"],
        list["items"][1]["conversation_id"]
    );
    assert_eq!(
        fake.0
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|url| url.contains("joinedTeams?"))
            .count(),
        1
    );
}

#[tokio::test]
async fn pins_require_shared_review_and_the_reviewed_folder() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Pin], false).await;
    fake.service(|s| {
        s.collections.chat_pin = true;
        s.collections.folder = Some("folder-a".into());
    });
    let pins = manager
        .read(Read::Pins(PinList {
            conversation_id: CHAT.into(),
            ..Default::default()
        }))
        .await
        .unwrap();
    assert_eq!(pins["items"][0]["preview"], "Before");
    let unpin = |key| Intent::UnpinMessage(target(key, CHAT, "m1", None));
    manager.submit(unpin("first")).await.unwrap();
    let first = manager.review().unwrap().unwrap();
    assert_eq!(first["target"]["destination"]["visibility"], "shared");
    fake.service(|s| s.collections.folder = Some("folder-b".into()));
    assert_eq!(
        decide(&manager, &first, true).await,
        Err(Failure::TargetChanged)
    );
    assert!(fake.sent().is_empty());
    manager.submit(unpin("fresh")).await.unwrap();
    let fresh = manager.review().unwrap().unwrap();
    assert_eq!(
        decide(&manager, &fresh, true).await.unwrap()["state"],
        "succeeded"
    );
    assert_eq!(fake.sent()[0]["body"]["pinbarParentItemId"], "folder-b");
    grant(&manager, Some(CHAT), &[Pin], true).await;
    assert_eq!(
        manager.submit(unpin("again")).await.unwrap()["unchanged"],
        true
    );
    let pin = Intent::PinMessage(target("pin", CHAT, "m1", None));
    assert_eq!(manager.submit(pin).await.unwrap()["cache_pending"], false);
    assert_eq!(fake.sent().len(), 2);
}

#[tokio::test]
async fn channel_pins_resolve_team_thread_page_and_reject_replies() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHANNEL), &[Pin], true).await;
    let count = fake.calls();
    assert_eq!(
        manager
            .submit(Intent::PinMessage(target(
                "reply",
                CHANNEL,
                "11",
                Some("10")
            )))
            .await,
        Err(Failure::InvalidRequest)
    );
    assert_eq!(count, fake.calls());
    let pin = |key| Intent::PinMessage(target(key, CHANNEL, "10", Some("10")));
    fake.service(|s| s.collections.wrong_group = true);
    assert_eq!(
        manager.submit(pin("bad")).await,
        Err(Failure::TargetChanged)
    );
    fake.service(|s| s.collections.wrong_group = false);
    let result = manager.submit(pin("pin")).await.unwrap();
    assert_eq!(result["state"], "succeeded");
    assert_eq!(result["cache_pending"], false);
    let pins = |cursor| {
        Read::Pins(PinList {
            conversation_id: CHANNEL.into(),
            cursor,
            limit: None,
        })
    };
    let first = manager.read(pins(None)).await.unwrap();
    assert!(first["items"].as_array().unwrap().is_empty());
    let last = manager
        .read(pins(Some(first["next_cursor"].as_str().unwrap().into())))
        .await
        .unwrap();
    assert_eq!(last["items"][0]["thread_root_id"], "10");
    assert_eq!(last["items"][0]["message_id"], "10");
    assert_eq!(
        manager
            .submit(Intent::UnpinMessage(target(
                "unpin",
                CHANNEL,
                "10",
                Some("10")
            )))
            .await
            .unwrap()["cache_pending"],
        false
    );
    assert_eq!(fake.sent()[0]["method"], "POST");
    assert_eq!(fake.sent()[1]["method"], "DELETE");
}

#[tokio::test]
async fn following_is_opt_in_and_an_annotation_failure_is_never_replayed() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    fake.service(|s| s.collections.follow = 2);
    let mut list = History {
        conversation_id: CHANNEL.into(),
        ..Default::default()
    };
    let initial = manager.read(Read::Threads(list.clone())).await.unwrap();
    assert!(initial["items"][0].get("follow_state").is_none());
    assert!(
        !fake
            .0
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|url| url.contains("getrcmetadata"))
    );
    list.include_follow_state = true;
    let read = manager.read(Read::Threads(list.clone())).await.unwrap();
    assert_eq!(read["items"][0]["follow_state"], "implicit_follow");
    grant(&manager, Some(CHANNEL), &[Follow], true).await;
    let result = manager
        .submit(Intent::FollowThread(thread("follow")))
        .await
        .unwrap();
    assert_eq!(result["state"], "succeeded");
    assert_eq!(result["cache_pending"], false);
    assert_eq!(fake.sent()[0]["body"], json!({"f":1}));
    assert_eq!(
        fake.sent()[1]["body"],
        json!({"emotions":{"key":"follow","value":1}})
    );
    list.thread_root_id = Some("10".into());
    let read = manager.read(Read::Thread(list)).await.unwrap();
    assert_eq!(read["root"]["follow_state"], "explicit_follow");
    assert_eq!(
        manager
            .submit(Intent::FollowThread(thread("repeat")))
            .await
            .unwrap()["unchanged"],
        true
    );
    fake.service(|s| s.collections.fail_annotation = true);
    for _ in 0..2 {
        let result = manager
            .submit(Intent::UnfollowThread(thread("stop")))
            .await
            .unwrap();
        assert_eq!(result["state"], "unknown");
        assert_eq!(result["error"], "delivery_unknown");
    }
    assert_eq!(fake.sent().len(), 4);
    assert_eq!(fake.sent()[2]["body"], json!({"f":3}));
    assert_eq!(
        fake.sent()[3]["body"],
        json!({"emotions":{"key":"follow","value":0}})
    );
}

#[tokio::test]
async fn follow_review_binds_the_original_preference_and_unfollow_is_confirmed() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHANNEL), &[Follow], false).await;
    manager
        .submit(Intent::FollowThread(thread("follow")))
        .await
        .unwrap();
    let review = manager.review().unwrap().unwrap();
    assert_eq!(review["target"]["destination"]["follow_state"], "unset");
    fake.service(|s| s.collections.follow = 2);
    assert_eq!(
        decide(&manager, &review, true).await,
        Err(Failure::TargetChanged)
    );
    assert!(fake.sent().is_empty());
    manager
        .submit(Intent::UnfollowThread(thread("stop")))
        .await
        .unwrap();
    let review = manager.review().unwrap().unwrap();
    let receipt = decide(&manager, &review, true).await.unwrap();
    assert_eq!(receipt["state"], "succeeded");
    assert_eq!(receipt["cache_pending"], false);
    assert_eq!(fake.sent().len(), 2);
}
