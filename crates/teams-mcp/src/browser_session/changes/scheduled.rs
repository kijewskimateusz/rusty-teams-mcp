use super::*;
use crate::requests::{NotificationSettings, ScheduledList};
use chrono::{SecondsFormat, Utc};

#[derive(Default)]
pub(super) struct Remote {
    pub(super) solo: bool,
    rows: Vec<Value>,
    lost_ack: bool,
    hide: bool,
    property: Option<String>,
    nss: Option<Value>,
}

impl Remote {
    pub(super) fn handle(
        &mut self,
        path: &str,
        req: &Value,
        sent: &mut Vec<Value>,
    ) -> Option<Value> {
        let url = req["url"].as_str().unwrap();
        let method = req["method"].as_str().unwrap();
        let body: Value = req["body"]
            .as_str()
            .map(|s| serde_json::from_str(s).unwrap())
            .unwrap_or_default();
        if path.ends_with("/teams/users/me") && self.property.is_some() {
            return response(
                200,
                json!({"teams":[{"id":"19:team@thread.tacv2",
                "teamSiteInformation":{"groupId":"team"},"channels":[{"id":CHANNEL,"channelNotificationSettings":self.property}]}]}),
            );
        }
        if path.ends_with("/notificationSettings/channels/batch") {
            assert_eq!(method, "POST");
            assert_eq!(body["channelIds"], json!([CHANNEL]));
            let settings = self.nss.clone().unwrap_or(Value::Null);
            return response(
                200,
                json!({"results":[{"channelId":"other","settings":{"allNewPosts":"Off"}},
                {"channelId":CHANNEL,"settings":settings}]}),
            );
        }
        if url.ends_with("?name=channelNotificationSettings") {
            assert!(path.ends_with(&format!("/{CHANNEL}/properties")));
            assert_eq!(method, "PUT");
            self.property = Some(body["channelNotificationSettings"].as_str().unwrap().into());
        } else if let Some((_, suffix)) = path.split_once("/users/ME/drafts") {
            if method == "GET" {
                assert!(suffix.is_empty());
                assert!(url.contains("?view=msnp24Equivalent&pageSize=200&startTime="));
                return response(
                    200,
                    if self.hide {
                        json!({"drafts":[]})
                    } else {
                        json!({"drafts":self.rows})
                    },
                );
            }
            if method == "DELETE" {
                self.rows.retain(|d| d["id"] != &suffix[1..]);
            } else {
                let mut row = body["message"].clone();
                assert_eq!(body["draftType"], "ScheduledDraft");
                assert_eq!(row["imdisplayname"], "Sample User");
                assert_eq!(row["messagetype"], "RichText/Html");
                assert!(body["draftDetails"]["sendAt"].is_string());
                row["draftType"] = body["draftType"].clone();
                row["draftDetails"] = body["draftDetails"].clone();
                row["innerThreadId"] = body["innerThreadId"].clone();
                if method == "POST" {
                    assert!(suffix.is_empty() && row["id"].is_null());
                    row["id"] = json!(format!("d{}", sent.len() + 1));
                    self.rows.push(row);
                } else {
                    assert_eq!(method, "PUT");
                    assert_eq!(row["id"], &suffix[1..]);
                    let old = self.rows.iter_mut().find(|r| r["id"] == row["id"]).unwrap();
                    assert_eq!(old["clientmessageid"], row["clientmessageid"]);
                    assert_eq!(old["innerThreadId"], row["innerThreadId"]);
                    *old = row;
                }
            }
        } else {
            return None;
        }
        let mut mutation = req.clone();
        mutation["body"] = body;
        sent.push(mutation);
        response(if self.lost_ack { 503 } else { 200 }, json!({}))
    }
}

fn future(minutes: i64) -> String {
    (Utc::now() + chrono::Duration::minutes(minutes)).to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn create(key: &str, id: &str, root: Option<&str>, when: &str, solo: bool) -> Intent {
    Intent::ScheduleMessage(serde_json::from_value(json!({"conversation_id":id,"thread_root_id":root,
        "send_at":when,"text":"synthetic private draft","idempotency_key":key,"require_self_only":solo})).unwrap())
}
fn listing(id: &str, root: Option<&str>, cursor: Option<&str>) -> Read {
    Read::Scheduled(ScheduledList {
        conversation_id: id.into(),
        thread_root_id: root.map(str::to_owned),
        limit: Some(1),
        cursor: cursor.map(str::to_owned),
    })
}
fn update(key: &str, target: &Value, at: Option<&str>, text: Option<&str>) -> Intent {
    Intent::UpdateScheduled(
        serde_json::from_value(json!({"conversation_id":target["conversation_id"],
        "thread_root_id":target["thread_root_id"],"draft_id":target["draft_id"],
        "expected_version":target["version"],"send_at":at,"text":text,"idempotency_key":key}))
        .unwrap(),
    )
}
fn cancel(key: &str, target: &Value) -> Intent {
    Intent::CancelScheduled(
        serde_json::from_value(json!({"conversation_id":target["conversation_id"],
        "thread_root_id":target["thread_root_id"],"draft_id":target["draft_id"],
        "expected_version":target["version"],"idempotency_key":key}))
        .unwrap(),
    )
}

#[tokio::test]
async fn draft_lifecycle_keeps_the_address_version_and_identity_across_restart() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(
        &manager,
        Some(CHANNEL),
        &[Send, Permission::Schedule],
        false,
    )
    .await;
    let at = future(30);
    let send = || create("one", CHANNEL, Some("10"), &at, false);
    let pending = manager.submit(send()).await.unwrap();
    assert_eq!(pending["state"], "pending_review");
    assert!(fake.sent().is_empty());
    let preview = manager.review().unwrap().unwrap();
    assert!(preview.to_string().contains("synthetic private draft"));
    let first = decide(&manager, &preview, true).await.unwrap();
    assert_eq!(first["state"], "succeeded");
    assert_eq!(first["schedule_state"], "scheduled");
    assert_eq!(first["draft_id"], "d1");
    assert_eq!(first["thread_root_id"], "10");
    assert!(first["message_id"].is_null());
    assert_eq!(
        fake.sent()[0]["body"]["innerThreadId"],
        format!("{CHANNEL};messageid=10")
    );
    let file = manager.profile.file("operations.sqlite3");
    manager.shutdown().await.unwrap();
    drop(manager);
    let stored = std::fs::read(file).unwrap();
    assert!(
        !stored
            .windows(b"synthetic private draft".len())
            .any(|s| s == b"synthetic private draft")
    );
    let manager = fake.manager(&dir);
    assert_eq!(manager.submit(send()).await.unwrap(), first);
    grant(&manager, Some(CHANNEL), &[Send, Permission::Schedule], true).await;
    let listed = manager
        .read(listing(CHANNEL, Some("10"), None))
        .await
        .unwrap();
    let item = &listed["items"][0];
    assert_eq!(item["version"], first["version"]);
    assert_eq!(item["text"], "synthetic private draft");
    let later = future(45);
    let moved = manager
        .submit(update("move", item, Some(&later), None))
        .await
        .unwrap();
    assert_eq!(moved["state"], "succeeded");
    assert_ne!(moved["version"], item["version"]);
    assert_eq!(
        fake.sent()[0]["body"]["message"]["content"],
        fake.sent()[1]["body"]["message"]["content"]
    );
    let changed = manager
        .submit(update("edit", &moved, None, Some("new text")))
        .await
        .unwrap();
    assert_eq!(changed["send_at"], moved["send_at"]);
    assert_eq!(
        manager.submit(cancel("stale", item)).await,
        Err(Failure::VersionConflict)
    );
    let mut wrong = changed.clone();
    wrong["thread_root_id"] = json!("11");
    assert_eq!(
        manager.submit(cancel("wrong", &wrong)).await,
        Err(Failure::NotFound)
    );
    let removed = manager.submit(cancel("cancel", &changed)).await.unwrap();
    assert_eq!(removed["schedule_state"], "cancelled");
    assert_eq!(
        manager.read(listing(CHANNEL, None, None)).await.unwrap()["items"],
        json!([])
    );
    let sent = fake.sent();
    assert_eq!(
        sent.iter()
            .map(|v| v["method"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["POST", "PUT", "PUT", "DELETE"]
    );
    assert!(
        sent.iter()
            .all(|v| v["url"].as_str().unwrap().contains("/drafts"))
    );
}

#[tokio::test]
async fn grant_and_exact_feed_filter_precede_disclosure() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], true).await;
    let before = fake.calls();
    assert_eq!(
        manager.read(listing(CHAT, None, None)).await,
        Err(Failure::AccessDenied)
    );
    assert_eq!(
        manager
            .submit(create("blocked", CHAT, None, &future(10), false))
            .await,
        Err(Failure::AccessDenied)
    );
    assert_eq!(before, fake.calls());
    grant(&manager, Some(CHANNEL), &[ScheduledRead], false).await;
    let row = |id: &str, inner: &str, mins: i64| {
        json!({"id":id,"clientmessageid":id,"content":format!("draft-{id}"),
        "draftType":"ScheduledDraft","innerThreadId":inner,"draftDetails":{"sendAt":(Utc::now()+chrono::Duration::minutes(mins)).timestamp_millis()}})
    };
    fake.service(|s| {
        s.scheduled.rows = vec![
            row("secret", CHAT, 3),
            row("bad", &format!("{CHANNEL};messageid=10;messageid=5"), 2),
            row("second", CHANNEL, 6),
            row("first", CHANNEL, 4),
            row("reply", &format!("{CHANNEL};messageid=10"), 8),
        ]
    });
    let first = manager.read(listing(CHANNEL, None, None)).await.unwrap();
    assert_eq!(first["items"][0]["draft_id"], "first");
    assert!(!first.to_string().contains("secret"));
    let cursor = first["next_cursor"].as_str().unwrap();
    assert_eq!(
        manager
            .read(listing(CHANNEL, Some("10"), Some(cursor)))
            .await,
        Err(Failure::CursorExpired)
    );
    assert_eq!(
        manager
            .read(listing(CHANNEL, None, Some(cursor)))
            .await
            .unwrap()["items"][0]["draft_id"],
        "second"
    );
    assert_eq!(
        manager
            .read(listing(CHANNEL, Some("10"), None))
            .await
            .unwrap()["items"][0]["draft_id"],
        "reply"
    );
    assert_eq!(
        manager.submit(cancel("no-write", &first["items"][0])).await,
        Err(Failure::AccessDenied)
    );
    grant(&manager, Some(CHANNEL), &[Send, Permission::Schedule], true).await;
    let mut wrong = first["items"][0].clone();
    wrong["draft_id"] = json!("secret");
    assert_eq!(
        manager.submit(cancel("cross", &wrong)).await,
        Err(Failure::NotFound)
    );
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn lost_response_requires_a_unique_matching_echo_never_a_retry() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send, Permission::Schedule], true).await;
    fake.service(|s| {
        s.scheduled.lost_ack = true;
        s.scheduled.hide = true;
    });
    let when = future(25);
    let action = || create("uncertain", CHAT, None, &when, false);
    let uncertain = manager.submit(action()).await.unwrap();
    assert_eq!(uncertain["state"], "unknown");
    let id = uncertain["operation_id"].as_str().unwrap();
    manager.shutdown().await.unwrap();
    drop(manager);
    let manager = fake.manager(&dir);
    fake.service(|s| {
        s.scheduled.hide = false;
        s.scheduled.rows[0]["innerThreadId"] = json!(CHANNEL);
    });
    assert_eq!(manager.operation(id).await.unwrap()["state"], "unknown");
    fake.service(|s| {
        s.scheduled.rows[0]["innerThreadId"] = json!(CHAT);
        let other = s.scheduled.rows[0].clone();
        s.scheduled.rows.push(other);
    });
    assert_eq!(manager.operation(id).await.unwrap()["state"], "unknown");
    fake.service(|s| {
        s.scheduled.rows.pop();
    });
    let reconciled = manager.operation(id).await.unwrap();
    assert_eq!(reconciled["schedule_state"], "scheduled");
    assert_eq!(manager.submit(action()).await.unwrap(), reconciled);
    assert_eq!(fake.sent().len(), 1);
    let lost = manager.submit(cancel("lost", &reconciled)).await.unwrap();
    assert_eq!(lost["state"], "unknown");
    assert_eq!(
        manager
            .operation(lost["operation_id"].as_str().unwrap())
            .await
            .unwrap()["state"],
        "unknown"
    );
    assert_eq!(fake.sent().len(), 2);
}

#[tokio::test]
async fn schedule_checks_clock_self_only_and_protects_complex_properties() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHANNEL), &[Send, Permission::Schedule], true).await;
    grant(&manager, Some(CHAT), &[Send, Permission::Schedule], true).await;
    for when in [
        future(-1),
        future(7 * 24 * 60 + 1),
        "2026-01-01T10:00:00".into(),
        "garbage".into(),
    ] {
        assert_eq!(
            manager
                .submit(create("bad", CHAT, None, &when, false))
                .await,
            Err(Failure::InvalidRequest)
        );
    }
    assert_eq!(
        manager
            .submit(create("bad", CHAT, Some("1"), &future(10), false))
            .await,
        Err(Failure::InvalidRequest)
    );
    assert_eq!(
        manager
            .submit(create("safe", CHANNEL, None, &future(10), true))
            .await,
        Err(Failure::TargetChanged)
    );
    assert!(fake.sent().is_empty());
    fake.service(|s| s.scheduled.solo = true);
    let created = manager
        .submit(create("solo", CHANNEL, None, &future(10), true))
        .await
        .unwrap();
    assert_eq!(created["state"], "succeeded");
    assert_eq!(fake.sent()[0]["body"]["innerThreadId"], CHANNEL);
    fake.service(|s| s.scheduled.rows[0]["properties"]["files"] = json!("[{}]"));
    let listing = manager.read(listing(CHANNEL, None, None)).await.unwrap();
    let row = &listing["items"][0];
    assert_eq!(row["editable"], false);
    assert_eq!(
        manager.submit(update("no", row, None, Some("no"))).await,
        Err(Failure::UnsupportedContent)
    );
    assert_eq!(fake.sent().len(), 1);
}

fn settings() -> Read {
    Read::ChannelNotifications(NotificationSettings {
        conversation_id: CHANNEL.into(),
    })
}
fn set(key: &str, current: &Value, level: &str, replies: bool) -> Intent {
    Intent::SetChannelNotifications(serde_json::from_value(json!({"conversation_id":CHANNEL,
        "idempotency_key":key,"expected_version":current["version"],"level":level,"include_replies":replies})).unwrap())
}

#[tokio::test]
async fn personal_notifications_use_layout_then_nss_then_follow_defaults_and_check_versions() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    let initial = manager.read(settings()).await.unwrap();
    assert_eq!(initial["settings_source"], "follow_default");
    assert_eq!(initial["level"], "feed");
    assert_eq!(
        manager.submit(set("blocked", &initial, "off", false)).await,
        Err(Failure::AccessDenied)
    );
    grant(&manager, Some(CHANNEL), &[ChannelNotifications], false).await;
    manager
        .submit(set("old", &initial, "off", false))
        .await
        .unwrap();
    let preview = manager.review().unwrap().unwrap();
    fake.service(|s| {
        s.scheduled.nss = Some(json!({"allNewPosts":"BannerAndFeed","includeReplies":true}))
    });
    assert_eq!(
        decide(&manager, &preview, true).await,
        Err(Failure::VersionConflict)
    );
    let current = manager.read(settings()).await.unwrap();
    assert_eq!(current["level"], "banner_and_feed");
    assert_eq!(current["include_replies"], true);
    grant(&manager, Some(CHANNEL), &[ChannelNotifications], true).await;
    assert_eq!(
        manager
            .submit(set("noop", &current, "banner_and_feed", true))
            .await
            .unwrap()["unchanged"],
        true
    );
    assert_eq!(
        manager.submit(set("invalid", &current, "off", true)).await,
        Err(Failure::InvalidRequest)
    );
    assert!(fake.sent().is_empty());
    assert_eq!(
        manager
            .submit(set("off", &current, "off", false))
            .await
            .unwrap()["state"],
        "succeeded"
    );
    let off = manager.read(settings()).await.unwrap();
    assert_eq!(off["level"], "off");
    assert_eq!(off["settings_source"], "channel");
    assert_eq!(
        manager.submit(set("stale", &current, "feed", false)).await,
        Err(Failure::VersionConflict)
    );
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test]
async fn scheduling_requires_send_but_cancellation_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    fake.service(|s| s.scheduled.solo = true);
    grant(
        &manager,
        Some(CHANNEL),
        &[Send, Permission::Schedule],
        false,
    )
    .await;
    let scheduled = manager
        .submit(create("later", CHANNEL, None, &future(20), true))
        .await
        .unwrap();
    assert_eq!(scheduled["state"], "pending_review");
    assert!(fake.sent().is_empty());
    let preview = manager.review().unwrap().unwrap();
    fake.service(|s| s.scheduled.solo = false);
    assert_eq!(
        decide(&manager, &preview, true).await,
        Err(Failure::TargetChanged)
    );
    assert!(fake.sent().is_empty());
    fake.service(|s| s.scheduled.solo = true);
    skip(&manager, true);
    let allowed = manager
        .submit(create("soon", CHANNEL, None, &future(3), true))
        .await
        .unwrap();
    assert_eq!(allowed["schedule_state"], "scheduled");
    edit(
        &manager,
        crate::PermissionChange {
            send_channels: Some(Access::None),
            ..Default::default()
        },
    );
    assert!(
        manager
            .settings()
            .review_exceptions
            .contains(&crate::ReviewGroup::Schedule)
    );
    assert_eq!(
        manager
            .submit(update("outside", &allowed, Some(&future(30)), None))
            .await,
        Err(Failure::AccessDenied)
    );
    assert_eq!(fake.sent().len(), 1);
    assert_eq!(
        manager.read(listing(CHANNEL, None, None)).await.unwrap()["items"][0]["draft_id"],
        allowed["draft_id"]
    );
    grant(&manager, Some(CHANNEL), &[Send], true).await;
    let updated = manager
        .submit(update("restored", &allowed, Some(&future(30)), None))
        .await
        .unwrap();
    assert_eq!(updated["state"], "succeeded");
    edit(
        &manager,
        crate::PermissionChange {
            send_channels: Some(Access::None),
            ..Default::default()
        },
    );
    assert_eq!(
        manager.submit(cancel("cancel", &updated)).await.unwrap()["state"],
        "succeeded"
    );
    assert_eq!(fake.sent().len(), 3);
}

#[tokio::test]
async fn changing_drafts_during_review_expire_and_cursors_do_not_survive_revocation() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send, Permission::Schedule], true).await;
    let first = manager
        .submit(create("first", CHAT, None, &future(12), false))
        .await
        .unwrap();
    manager
        .submit(create("second", CHAT, None, &future(20), false))
        .await
        .unwrap();
    grant(&manager, Some(CHAT), &[Send, Permission::Schedule], false).await;
    manager.submit(cancel("stale", &first)).await.unwrap();
    let preview = manager.review().unwrap().unwrap();
    fake.service(|s| s.scheduled.rows[0]["content"] = json!("changed elsewhere"));
    assert_eq!(
        decide(&manager, &preview, true).await,
        Err(Failure::VersionConflict)
    );
    let page = manager.read(listing(CHAT, None, None)).await.unwrap();
    let cursor = page["next_cursor"].as_str().unwrap();
    edit(
        &manager,
        crate::PermissionChange {
            revoke: Some(Grant {
                permission: Permission::Schedule,
                conversation_id: Some(CHAT.into()),
            }),
            ..Default::default()
        },
    );
    let before = fake.calls();
    assert_eq!(
        manager.read(listing(CHAT, None, Some(cursor))).await,
        Err(Failure::AccessDenied)
    );
    assert_eq!(fake.calls(), before);
    grant(&manager, Some(CHAT), &[ScheduledRead], false).await;
    assert_eq!(
        manager.read(listing(CHAT, None, Some(cursor))).await,
        Err(Failure::CursorExpired)
    );
    assert_eq!(fake.sent().len(), 2);
}

#[tokio::test]
async fn restart_after_the_service_publishes_never_enqueues_a_second_send() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send, Permission::Schedule], true).await;
    let at = future(30);
    let intent = || create("one", CHAT, None, &at, false);
    let original = manager.submit(intent()).await.unwrap();
    let edit = || update("change", &original, None, Some("final body"));
    let changed = manager.submit(edit()).await.unwrap();
    assert_eq!(changed["schedule_state"], "scheduled");
    manager.shutdown().await.unwrap();
    drop(manager);

    // Advance the independent fake service while no manager or browser exists.
    fake.service(|s| {
        let d = s.scheduled.rows.pop().unwrap();
        assert_eq!(d["innerThreadId"], CHAT);
        let millis = d["draftDetails"]["sendAt"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let mut published = raw("sent1", d["content"].as_str().unwrap());
        published["originalarrivaltime"] =
            json!(chrono::DateTime::from_timestamp_millis(millis).unwrap());
        published["clientmessageid"] = d["clientmessageid"].clone();
        s.messages.insert("sent1".into(), published);
    });

    let resumed = fake.manager(&dir);
    assert_eq!(
        resumed.read(listing(CHAT, None, None)).await.unwrap()["items"],
        json!([])
    );
    let delivered = message(&resumed, "sent1").await;
    assert_eq!(delivered["message"]["text"], "final body");
    assert_eq!(delivered["message"]["time"], changed["send_at"]);
    assert_eq!(resumed.submit(intent()).await.unwrap(), original);
    assert_eq!(resumed.submit(edit()).await.unwrap(), changed);
    assert_eq!(fake.sent().len(), 2);
}

#[tokio::test]
async fn checking_sole_membership_does_not_read_state_or_disclose_the_roster() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    let check = |id: &str, members: bool| {
        Read::Conversation(crate::requests::Conversation {
            conversation_id: id.into(),
            team_id: None,
            check_self_only: true,
            include_members: Some(members),
        })
    };
    let calls = fake.calls();
    assert_eq!(
        manager.read(check(CHAT, false)).await,
        Err(Failure::InvalidRequest)
    );
    assert_eq!(
        manager.read(check(CHANNEL, true)).await,
        Err(Failure::InvalidRequest)
    );
    assert_eq!(fake.calls(), calls);
    for solo in [false, true] {
        fake.service(|s| s.scheduled.solo = solo);
        let r = manager.read(check(CHANNEL, false)).await.unwrap();
        assert_eq!(r["self_only"], solo);
        assert!(r.get("members").is_none() && r.get("unread").is_none());
        assert!(!r.to_string().contains("user-a"));
    }
    assert!(
        fake.0
            .lock()
            .unwrap()
            .calls
            .iter()
            .all(|url| !url.contains("/conversations/"))
    );
}

#[tokio::test]
async fn moving_a_schedule_later_preserves_the_original_review_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send, Permission::Schedule], true).await;
    let original = manager
        .submit(create("original", CHAT, None, &future(3), false))
        .await
        .unwrap();
    skip(&manager, false);
    let proposed = manager
        .submit(update("later", &original, Some(&future(30)), None))
        .await
        .unwrap();
    assert_eq!(proposed["review_before"], original["send_at"]);
    skip(&manager, true);
    assert_eq!(
        manager.review().unwrap().unwrap()["expires"],
        original["send_at"]
    );
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn approval_cannot_extend_the_earliest_draft_cutoff_while_queued() {
    for change in ["create", "earlier", "later", "cancel"] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let manager = fake.writable(&dir).await;
        grant(&manager, Some(CHAT), &[Send, Permission::Schedule], true).await;
        let soon = future(1);
        let later = future(30);
        let original = manager
            .submit(create(
                "original",
                CHAT,
                None,
                if change == "earlier" { &later } else { &soon },
                false,
            ))
            .await
            .unwrap();
        skip(&manager, false);
        let action = match change {
            "create" => create("new", CHAT, None, &soon, false),
            "earlier" => update("earlier", &original, Some(&soon), None),
            "later" => update("later", &original, Some(&later), None),
            _ => cancel("cancel", &original),
        };
        let pending = manager.submit(action).await.unwrap();
        assert_eq!(pending["review_before"], soon);
        let preview = manager.review().unwrap().unwrap();
        tokio::time::advance(Duration::from_secs(55)).await;
        let gate = Arc::new(Notify::new());
        fake.0.lock().unwrap().hold_identity = Some(gate.clone());
        let decision = decide(&manager, &preview, true);
        tokio::pin!(decision);
        assert!(futures_util::poll!(&mut decision).is_pending());
        fake.until(|script| script.hold_identity.is_none()).await;
        tokio::time::advance(Duration::from_secs(6)).await;
        gate.notify_one();
        assert_eq!(decision.await, Err(Failure::ReviewExpired), "{change}");
        let expired = manager
            .operation(pending["operation_id"].as_str().unwrap())
            .await
            .unwrap();
        assert_eq!(expired["state"], "expired");
        assert_eq!(expired["error"], "schedule_expired");
        assert_eq!(fake.sent().len(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn draft_due_during_preparation_expires_with_a_reusable_id_and_no_prompt() {
    for auto in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let manager = fake.writable(&dir).await;
        grant(&manager, Some(CHAT), &[Send, Permission::Schedule], true).await;
        let original = manager
            .submit(create("first", CHAT, None, &future(1), false))
            .await
            .unwrap();
        skip(&manager, auto);
        let later = future(30);
        let change = || update("move", &original, Some(&later), None);
        tokio::time::advance(Duration::from_secs(55)).await;
        let hold = Arc::new(Notify::new());
        fake.0.lock().unwrap().hold_identity = Some(hold.clone());
        let request = manager.submit(change());
        tokio::pin!(request);
        assert!(futures_util::poll!(&mut request).is_pending());
        fake.until(|script| script.hold_identity.is_none()).await;
        tokio::time::advance(Duration::from_secs(6)).await;
        hold.notify_one();
        let expired = request.await.unwrap();
        assert_eq!(expired["state"], "expired");
        assert_eq!(expired["error"], "schedule_expired");
        assert!(expired["operation_id"].is_string());
        assert!(expired.get("review_before").is_none());
        assert!(expired.get("next_action").is_none());
        assert!(manager.review_queue().unwrap().is_empty());
        assert_eq!(manager.submit(change()).await.unwrap(), expired);
        assert_eq!(fake.sent().len(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn scheduled_time_must_be_valid_at_submission_even_if_preparation_runs_late() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send, Permission::Schedule], false).await;
    let at =
        (Utc::now() + chrono::Duration::seconds(15)).to_rfc3339_opts(SecondsFormat::Millis, true);
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    let request = manager.submit(create("valid", CHAT, None, &at, false));
    tokio::pin!(request);
    assert!(futures_util::poll!(&mut request).is_pending());
    fake.until(|script| script.hold_identity.is_none()).await;
    tokio::time::advance(Duration::from_secs(16)).await;
    hold.notify_one();
    let expired = request.await.unwrap();
    assert_eq!(expired["state"], "expired");
    assert_eq!(expired["error"], "schedule_expired");
    assert_eq!(
        manager
            .submit(create("valid", CHAT, None, &at, false))
            .await
            .unwrap(),
        expired
    );
    assert_eq!(
        manager.submit(create("late", CHAT, None, &at, false)).await,
        Err(Failure::InvalidRequest)
    );
    assert!(manager.review_queue().unwrap().is_empty());
    assert!(fake.sent().is_empty());
}

#[tokio::test(start_paused = true)]
async fn approval_prompts_reflect_draft_expiry_while_parking_the_tab() {
    use super::client::{answer, call, connect, start_call};

    for source in ["submission", "retry", "lookup"] {
        let directory = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let server = fake.writable(&directory).await;
        grant(&server, Some(CHAT), &[Send, Permission::Schedule], false).await;
        let client = connect(&server).await;
        let arguments = json!({"conversation_id":CHAT,"text":"Later","send_at":future(1),
            "idempotency_key":"parked-draft"});
        if source != "submission" {
            let pending = call(&client, "schedule_message", arguments.clone()).await;
            assert_eq!(pending["state"], "pending_review");
        }
        let freeze = Arc::new(Notify::new());
        fake.0.lock().unwrap().hold_freeze = Some(freeze.clone());
        let request = if source == "lookup" {
            let id = server.review_queue().unwrap()[0]["operation_id"].clone();
            start_call(&client, "get_operation", json!({"operation_id":id})).await
        } else {
            start_call(&client, "schedule_message", arguments.clone()).await
        };
        fake.until(|script| script.hold_freeze.is_none()).await;
        let id = server.review_queue().unwrap()[0]["operation_id"].clone();
        tokio::time::advance(Duration::from_secs(61)).await;
        freeze.notify_one();
        let result = answer(request).await;
        assert_eq!(result["state"], "expired", "{source}: {result}");
        assert_eq!(result["error"], "schedule_expired");
        assert_eq!(result["operation_id"], id);
        for field in ["review_before", "review_location", "next_action"] {
            assert!(result.get(field).is_none());
        }
        assert!(server.review_queue().unwrap().is_empty());
        assert_eq!(call(&client, "schedule_message", arguments).await, result);
        assert!(fake.sent().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn a_full_queue_still_records_an_overdue_draft_and_its_key() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Send, Permission::Schedule], false).await;
    for index in 0..16 {
        server
            .submit(write(&format!("queued-{index}"), "Review"))
            .await
            .unwrap();
    }
    let queue = server.review_queue().unwrap();
    assert_eq!(queue.len(), 16);
    let at =
        (Utc::now() + chrono::Duration::seconds(15)).to_rfc3339_opts(SecondsFormat::Millis, true);
    let draft = || create("due", CHAT, None, &at, false);
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(hold.clone());
    let request = server.submit(draft());
    tokio::pin!(request);
    assert!(futures_util::poll!(&mut request).is_pending());
    fake.until(|script| script.hold_identity.is_none()).await;
    tokio::time::advance(Duration::from_secs(16)).await;
    hold.notify_one();

    let expired = request.await.unwrap();
    assert_eq!(expired["state"], "expired");
    assert_eq!(expired["error"], "schedule_expired");
    assert!(expired["operation_id"].is_string());
    assert_eq!(server.submit(draft()).await.unwrap(), expired);
    assert_eq!(
        server
            .submit(create("later", CHAT, None, &future(2), false))
            .await,
        Err(Failure::QueueFull)
    );
    assert_eq!(server.review_queue().unwrap(), queue);
    assert!(fake.sent().is_empty());
}

#[tokio::test(start_paused = true)]
async fn crossing_delivery_cannot_establish_the_original_draft_version_or_address() {
    for missing in [false, true] {
        for cancel_draft in [false, true] {
            let directory = tempfile::tempdir().unwrap();
            let fake = Fake::default();
            let server = fake.writable(&directory).await;
            grant(&server, Some(CHAT), &[Send, Permission::Schedule], true).await;
            let original = server
                .submit(create("first", CHAT, None, &future(1), false))
                .await
                .unwrap();
            skip(&server, false);
            let change = if cancel_draft {
                cancel("cancel", &original)
            } else {
                update("move", &original, Some(&future(30)), None)
            };
            tokio::time::advance(Duration::from_secs(55)).await;
            let hold = Arc::new(Notify::new());
            fake.0.lock().unwrap().hold_identity = Some(hold.clone());
            let request = server.submit(change);
            tokio::pin!(request);
            assert!(futures_util::poll!(&mut request).is_pending());
            fake.until(|script| script.hold_identity.is_none()).await;
            tokio::time::advance(Duration::from_secs(6)).await;
            fake.service(|service| {
                if missing {
                    service.scheduled.rows.clear();
                } else {
                    service.scheduled.rows[0]["properties"]["deliveryState"] = json!("sent");
                }
            });
            hold.notify_one();
            let expected = if missing {
                Failure::NotFound
            } else {
                Failure::VersionConflict
            };
            assert_eq!(request.await, Err(expected));
            assert!(server.review_queue().unwrap().is_empty());
            assert_eq!(fake.sent().len(), 1);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn returning_an_automatic_draft_to_review_cannot_prompt_after_delivery() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Send, Permission::Schedule], true).await;
    let draft = server
        .submit(create("original", CHAT, None, &future(1), false))
        .await
        .unwrap();
    tokio::time::advance(Duration::from_secs(55)).await;
    let freeze = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_freeze = Some(freeze.clone());
    let request = server.submit(cancel("handoff", &draft));
    tokio::pin!(request);
    assert!(futures_util::poll!(&mut request).is_pending());
    fake.until(|script| script.hold_freeze.is_none()).await;
    let target = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_target = Some(target.clone());
    fake.service(|service| service.scheduled.hide = true);
    freeze.notify_one();
    fake.until(|script| script.hold_target.is_none()).await;
    skip(&server, false);
    let ticket = server.review().unwrap().unwrap();
    // Review wakes the original caller immediately. Reach delivery before
    // yielding to that caller or to the expiry timer.
    tokio::time::advance(Duration::from_secs(6)).await;
    let result = request.await.unwrap();
    target.notify_one();
    assert_eq!(result["operation_id"], ticket["operation_id"]);
    assert_eq!(result["state"], "expired");
    assert_eq!(result["error"], "schedule_expired");
    assert!(result.get("next_action").is_none());
    assert!(result.get("feedback_key").is_none());
    assert!(result.get("review_decision").is_none());
    assert_eq!(
        server
            .operation(ticket["operation_id"].as_str().unwrap())
            .await
            .unwrap(),
        result
    );
    assert!(server.review_queue().unwrap().is_empty());
    assert_eq!(fake.sent().len(), 1);
}
