//! Stateful synthetic Teams endpoints. The default read fixtures still reject
//! every unexpected write. Only these cases enable the mutable fake.
pub(super) mod client;
mod collections;
mod feedback;
mod journal;
mod operation_wait;
mod review;
mod scheduled;
mod sending;
mod session_loss;
mod transfers;

use super::history::CHANNEL;
use super::*;
use crate::operations::*;
use crate::policy::Permission;
use crate::policy::{Grant, Permission::*};
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Service {
    sent: Vec<Value>,
    collections: collections::Collections,
    scheduled: scheduled::Remote,
    transfers: transfers::Transfers,
    messages: BTreeMap<String, Value>,
    pub(super) uploads: usize,
    downloads: usize,
    delayed_edit: bool,
    extra_member: bool,
    changed_peer: bool,
    lose_reply: bool,
    hide_delivery: bool,
    channel_post_id: Option<&'static str>,
    reject_write: Option<u16>,
    reject_target: Option<u16>,
    existing_direct: bool,
    untitled_chat_type: Option<&'static str>,
    read_notice: bool,
}

fn raw(id: &str, text: &str) -> Value {
    json!({"id":id,"originalarrivaltime":"2026-03-01T10:00:00Z","messagetype":"RichText/Html",
        "from":"8:orgid:user-a","imdisplayname":"Sample User","content":text,"properties":{}})
}
fn response(status: u16, body: Value) -> Option<Value> {
    Some(json!({"results":[{"status":status,"body":body}]}))
}

impl Service {
    pub(super) fn handle(&mut self, req: &Value) -> Option<Value> {
        let url = req["url"].as_str().unwrap();
        let method = req["method"].as_str().unwrap();
        let path = percent_encoding::percent_decode_str(url.split('?').next().unwrap())
            .decode_utf8()
            .unwrap();
        if url.contains("/searchservice/api/v2/query") {
            return None;
        }
        if let Some(reply) = self.scheduled.handle(&path, req, &mut self.sent) {
            return Some(reply);
        }
        if let Some(reply) = self.transfers.handle(&path, req, &mut self.sent) {
            return Some(reply);
        }
        if let Some(reply) = self.collections.handle(&path, req, &mut self.sent) {
            return Some(reply);
        }
        if method != "GET" {
            let mut mutation = req.clone();
            let body: Value = req["body"]
                .as_str()
                .map(|s| serde_json::from_str(s).unwrap())
                .unwrap_or_default();
            mutation["body"] = body.clone();
            self.sent.push(mutation);
            if let Some(status) = self.reject_write {
                return response(status, json!({"error":"private delivery failure"}));
            }
            if path.ends_with("/threads") {
                return response(201, json!({"id":"19:created@thread.v2"}));
            }
            if method == "POST" {
                assert!(
                    path.ends_with("/messages") || path.ends_with("/replies"),
                    "{path}"
                );
                let id = format!("sent{}", self.sent.len());
                if url.contains("graph.microsoft.com") {
                    let mut post = history::post(self.channel_post_id.unwrap_or(&id), "posted");
                    post["from"]["user"]["id"] = json!("user-a");
                    return response(201, post);
                }
                let mut row = raw(&id, body["content"].as_str().unwrap());
                row["clientmessageid"] = body["clientmessageid"].clone();
                if body["properties"]["files"].is_string() {
                    row["properties"]["files"] = body["properties"]["files"].clone();
                }
                self.messages.insert(id.clone(), row);
                if self.lose_reply {
                    return response(503, json!({}));
                }
                return response(201, json!({"OriginalArrivalTime":id}));
            }
            if url.contains("name=isread") {
                self.read_notice = true;
                return response(200, json!({}));
            }
            if url.contains("name=consumption") {
                return response(200, json!({}));
            }
            let id = path
                .split("/messages/")
                .nth(1)
                .unwrap()
                .split('/')
                .next()
                .unwrap();
            let row = self.messages.get_mut(id).unwrap();
            if url.contains("name=emotions") {
                row["properties"]["emotions"] = if method == "PUT" {
                    json!([{"key":body["emotions"]["key"],"users":[{"mri":"8:orgid:user-a","time":100}]}])
                } else {
                    json!([])
                };
            } else if method == "PUT" {
                if self.delayed_edit {
                    return response(200, json!({}));
                }
                row["content"] = body["content"].clone();
                row["properties"] = body["properties"].clone();
            } else if url.contains("softDelete") {
                row["properties"]["deletetime"] = json!("1772361000000");
            } else if url.contains("name=deletetime") {
                row["properties"]["deletetime"] = Value::Null;
            } else {
                panic!("unexpected synthetic mutation {url}");
            }
            return response(200, json!({}));
        }
        if url == chatsvc::ams::full_size_url("fixture-png") {
            self.downloads += 1;
            return response(200, json!({"base64":png(),"contentType":"image/png"}));
        }
        if url.contains("/api/csa/") && path.ends_with(CHAT) {
            let peer = if self.changed_peer {
                "8:orgid:user-c"
            } else {
                "8:orgid:user-b"
            };
            let mut rows = vec![
                json!({"mri":"8:orgid:user-a","displayName":"Sample User"}),
                json!({"mri":peer,"displayName":"Alex"}),
            ];
            if self.extra_member {
                rows.push(json!({"mri":"8:orgid:user-c","displayName":"Alex"}));
            }
            return response(200, json!({"id":CHAT,"members":rows}));
        }
        if path.ends_with("/members") {
            if self.scheduled.solo {
                return response(
                    200,
                    json!({"value":[{"userId":"user-a","displayName":"Sample User"}]}),
                );
            }
            return response(
                200,
                json!({"value":[{"userId":"user-a","displayName":"Sample User"},{"userId":"user-b","displayName":"Alex"}]}),
            );
        }
        if path.ends_with("/v1.0/users") {
            return response(
                200,
                json!({"value":[{"id":"user-b","displayName":"Alex"},{"id":"user-c","displayName":"Alex"}]}),
            );
        }
        if url.contains("graph.microsoft.com/v1.0/users/user-") {
            return response(
                200,
                json!({"id":path.rsplit('/').next().unwrap(),"displayName":"Alex"}),
            );
        }
        if path.ends_with("@unq.gbl.spaces") {
            return if self.existing_direct {
                response(200, json!({"id":path.rsplit('/').next().unwrap()}))
            } else {
                response(404, json!({}))
            };
        }
        if path.ends_with("48:notifications") {
            return response(200, json!({"properties":{}}));
        }
        if path.contains("48:notifications/messages/") {
            let id = path.rsplit('/').next().unwrap();
            let (actor, preview) = if id == "second" {
                ("Ari", "Lunch?")
            } else {
                ("Sam", "Ready?")
            };
            return response(
                200,
                json!({"id":id,"version":"200","properties":{"isread":self.read_notice,"activity":{
                "sourceUserImDisplayName":actor,"messagePreview":preview,
                "activityType":"mentionInChat","sourceThreadId":CHAT,"sourceMessageId":"m1","activityTimestamp":"200"}}}),
            );
        }
        if path.contains("/messages/") {
            let msg = path.rsplit('/').next().unwrap();
            if path.contains("graph.microsoft.com") {
                if msg == "missing" {
                    return response(404, json!({}));
                }
                let mut post = history::post(msg, "Channel entry");
                if path.contains("/replies/") {
                    post["replyToId"] = json!(if msg == "11" { "10" } else { "post" });
                }
                if let Some(row) = self.messages.get(msg) {
                    post["from"]["user"]["id"] = json!("user-a");
                    post["body"] = json!({"contentType":"html","content":row["content"]});
                    post["subject"] = row["properties"]["subject"].clone();
                    if !row["properties"]["deletetime"].is_null() {
                        post["deletedDateTime"] = json!("2026-03-01T10:30:00Z");
                    }
                }
                if msg.starts_with("sent") {
                    post["from"]["user"]["id"] = json!("user-a");
                }
                return response(200, post);
            }
            if let Some(code) = self.reject_target {
                return response(code, json!({}));
            }
            if self.hide_delivery && msg.starts_with("sent") {
                return response(404, json!({}));
            }
            return match self.messages.get(msg) {
                Some(v) => response(200, v.clone()),
                None => response(404, json!({})),
            };
        }
        if path.ends_with("/messages") {
            let rows: Vec<_> = self
                .messages
                .values()
                .filter(|v| !self.hide_delivery || v.get("clientmessageid").is_none())
                .collect();
            return response(200, json!({"messages":rows}));
        }
        if path.ends_with(CHAT) {
            let thread = if let Some(kind) = self.untitled_chat_type {
                json!({"productThreadType":kind})
            } else {
                json!({"productThreadType":"Chat","topic":"Synthetic group"})
            };
            return response(
                200,
                json!({"id":CHAT,"threadProperties":thread,
                "lastMessage":{"id":"m1","originalarrivaltime":"2026-03-01T10:00:00Z"}}),
            );
        }
        None
    }
}

impl Fake {
    fn service<T>(&self, change: impl FnOnce(&mut Service) -> T) -> T {
        let mut state = self.0.lock().unwrap();
        change(state.service.get_or_insert_with(Service::default))
    }
    pub(super) fn sent(&self) -> Vec<Value> {
        self.service(|s| s.sent.clone())
    }
    pub(super) async fn writable(&self, dir: &tempfile::TempDir) -> Arc<Manager> {
        self.service(|s| s.messages.insert("m1".into(), raw("m1", "Before")));
        self.signed_in(dir).await
    }
}

// Ordinary status must match the initial proposal apart from its one-time key.
fn ordinary_status(mut initial: Value) -> Value {
    assert!(
        initial
            .as_object_mut()
            .unwrap()
            .remove("feedback_key")
            .unwrap()
            .is_string()
    );
    initial
}

fn edit(manager: &Manager, mut change: crate::PermissionChange) {
    change.revision = Some(
        manager
            .menu_permissions(Default::default())
            .unwrap()
            .revision,
    );
    manager.menu_permissions(change).unwrap();
}

fn skip(manager: &Manager, enabled: bool) {
    edit(
        manager,
        crate::PermissionChange {
            review_exceptions: Some(crate::ReviewGroup::from_global(enabled)),
            ..Default::default()
        },
    );
}

pub(super) async fn grant(
    server: &Arc<Manager>,
    conversation: Option<&str>,
    permissions: &[Permission],
    auto: bool,
) {
    if server.menu_permissions(Default::default()).is_err() {
        server.read(Read::Me).await.unwrap();
    }
    for &p in permissions {
        let mut change = crate::PermissionChange::default();
        if p == Send {
            let id = conversation.unwrap();
            let settings = server.settings();
            let channel = crate::profile::valid_channel(id);
            let mut ids = match if channel {
                settings.send_channels
            } else {
                settings.send_chats
            } {
                Access::Selected(ids) => ids,
                Access::None => Default::default(),
                Access::All => continue,
            };
            ids.insert(id.into());
            if channel {
                change.send_channels = Some(Access::Selected(ids));
            } else {
                change.send_chats = Some(Access::Selected(ids));
            }
        } else {
            change.grant = Some(Grant {
                permission: p,
                conversation_id: conversation.map(str::to_owned),
            });
        }
        edit(server, change);
    }
    if permissions.iter().any(|p| p.writes()) {
        skip(server, auto);
    }
}
fn write(key: &str, text: &str) -> Intent {
    Intent::WriteMessage(
        serde_json::from_value(json!({"conversation_id":CHAT,"text":text,"idempotency_key":key}))
            .unwrap(),
    )
}
fn reply(key: &str, id: &str) -> Intent {
    Intent::ReplyToMessage(serde_json::from_value(json!({"target":{"conversation_id":CHAT,"message_id":id},"text":"replying","idempotency_key":key})).unwrap())
}
async fn decide(server: &Arc<Manager>, preview: &Value, approve: bool) -> Result<Value> {
    server
        .decision(
            preview["operation_id"].as_str().unwrap(),
            preview["proof"].as_str().unwrap(),
            approve,
            None,
        )
        .await
}
async fn message(server: &Arc<Manager>, id: &str) -> Value {
    server
        .read(Read::Message(
            serde_json::from_value(json!({"conversation_id":CHAT,"message_id":id})).unwrap(),
        ))
        .await
        .unwrap()
}

#[tokio::test]
async fn losing_the_last_destination_clears_only_the_groups_that_lose_access() {
    let dir = tempfile::tempdir().unwrap();
    let manager = Fake::default().writable(&dir).await;
    grant(
        &manager,
        Some(CHAT),
        &[Send, Forward, Upload, Schedule, React],
        false,
    )
    .await;
    grant(&manager, Some(CHANNEL), &[Send, React], false).await;
    edit(
        &manager,
        input(
            json!({"review_exceptions":["new_chat_message","reply","add_reaction","remove_reaction","forward","upload","schedule","delete"]}),
        ),
    );
    let snapshot = || json!(manager.menu_permissions(Default::default()).unwrap());
    let revoke = |id: &str| {
        edit(
            &manager,
            input(json!({"revoke":{"permission":"react","conversation_id":id}})),
        )
    };
    revoke(CHAT);
    edit(&manager, input(json!({"send_chats":"none"})));
    let menu = snapshot();
    assert_eq!(
        menu["review_exceptions"],
        json!([
            "reply",
            "add_reaction",
            "remove_reaction",
            "delete",
            "schedule"
        ])
    );
    assert_eq!(
        menu["active_review_groups"],
        json!([
            "new_channel_post",
            "reply",
            "add_reaction",
            "remove_reaction",
            "schedule"
        ])
    );
    revoke(CHANNEL);
    assert_eq!(
        snapshot()["review_exceptions"],
        json!(["reply", "delete", "schedule"])
    );
    edit(&manager, input(json!({"send_channels":"none"})));
    assert_eq!(
        snapshot()["review_exceptions"],
        json!(["delete", "schedule"])
    );
    edit(
        &manager,
        input(json!({"revoke":{"permission":"schedule","conversation_id":CHAT}})),
    );
    assert_eq!(snapshot()["review_exceptions"], json!([]));
}

#[tokio::test]
async fn review_is_exactly_once_and_never_stores_bodies_or_keys() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    let before = fake.calls();
    assert_eq!(
        manager.submit(write("k", "proposal")).await,
        Err(Failure::AccessDenied)
    );
    assert_eq!(before, fake.calls());
    grant(&manager, Some(CHAT), &[Send], false).await;
    let key = "private-retry-key";
    let action = || write(key, "unique-private-body");
    let (a, b) = tokio::join!(manager.submit(action()), manager.submit(action()));
    let (a, b) = (a.unwrap(), b.unwrap());
    let (fresh, retry) = if a.get("feedback_key").is_some() {
        (a, b)
    } else {
        (b, a)
    };
    let initial = ordinary_status(fresh);
    assert_eq!(initial, retry);
    assert_eq!(initial["state"], "pending_review");
    assert!(!initial.to_string().contains("unique-private-body"));
    let id = initial["operation_id"].as_str().unwrap();
    assert!(fake.sent().is_empty());
    assert_eq!(
        manager.submit(write(key, "new")).await,
        Err(Failure::IdempotencyConflict)
    );
    let preview = manager.review().unwrap().unwrap();
    assert_eq!(preview["request"]["text"], "unique-private-body");
    assert_eq!(
        manager.decision(id, "wrong", true, None).await,
        Err(Failure::ReviewExpired)
    );
    let (a, b) = tokio::join!(
        decide(&manager, &preview, true),
        decide(&manager, &preview, true)
    );
    let sent = a.unwrap();
    assert_eq!(b, Err(Failure::ReviewExpired));
    assert_eq!(sent["state"], "succeeded");
    assert_eq!(sent["message_id"], "sent1");
    assert!(sent["version"].is_string());
    assert_eq!(manager.operation(id).await.unwrap(), sent);
    assert_eq!(fake.sent().len(), 1);
    manager.shutdown().await.unwrap();
    let file = manager.profile.file("operations.sqlite3");
    drop(manager);
    let data = std::fs::read(file).unwrap();
    for secret in [key, "unique-private-body", "Sample User", "Synthetic group"] {
        assert!(!data.windows(secret.len()).any(|s| s == secret.as_bytes()));
    }
    let next = fake.manager(&dir);
    assert_eq!(next.submit(action()).await.unwrap(), sent);
    assert_eq!(fake.sent().len(), 1);
    let other = tempfile::tempdir().unwrap();
    let different = fake.writable(&other).await;
    grant(&different, Some(CHAT), &[Send], false).await;
    assert_eq!(
        different.operation(id).await,
        Err(Failure::OperationUnavailable)
    );
}

#[tokio::test]
async fn rejection_and_revocation_never_send() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], false).await;
    manager.submit(write("a", "hello")).await.unwrap();
    let first = manager.review().unwrap().unwrap();
    assert_eq!(
        decide(&manager, &first, false).await.unwrap()["state"],
        "rejected"
    );
    manager.submit(write("d", "hello")).await.unwrap();
    let fourth = manager.review().unwrap().unwrap();
    edit(
        &manager,
        crate::PermissionChange {
            send_chats: Some(Access::None),
            ..Default::default()
        },
    );
    assert!(decide(&manager, &fourth, true).await.is_err());
    assert_eq!(
        manager
            .operation(fourth["operation_id"].as_str().unwrap())
            .await,
        Err(Failure::AccessDenied)
    );
    assert!(fake.sent().is_empty());
}

#[tokio::test(start_paused = true)]
async fn concurrent_auto_writes_and_lost_response_reconcile_only_by_client_id() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], true).await;
    fake.service(|s| {
        s.lose_reply = true;
        s.hide_delivery = true;
    });
    let action = || write("key", "Before");
    let (a, b) = tokio::join!(manager.submit(action()), manager.submit(action()));
    let initial = a.unwrap();
    assert_eq!(initial["operation_id"], b.unwrap()["operation_id"]);
    assert_eq!(initial["state"], "unknown");
    assert_eq!(fake.sent().len(), 1);
    skip(&manager, false);
    assert!(manager.review_queue().unwrap().is_empty());
    tokio::time::advance(Duration::from_secs(60)).await;
    let client = client::connect(&manager).await;
    let timed = client::call(
        &client,
        "get_operation",
        json!({"operation_id":initial["operation_id"],"wait_seconds":30}),
    )
    .await;
    assert_eq!(timed["reason"], "confirmation_timeout");
    assert_eq!(manager.submit(action()).await.unwrap()["state"], "unknown");
    drop(client);
    manager.shutdown().await.unwrap();
    drop(manager);
    let restarted = fake.manager(&dir);
    let id = initial["operation_id"].as_str().unwrap();
    assert_eq!(restarted.operation(id).await.unwrap()["state"], "unknown");
    fake.service(|s| s.hide_delivery = false);
    let confirmed = restarted.operation(id).await.unwrap();
    assert_eq!(confirmed["state"], "succeeded");
    assert_eq!(confirmed["message_id"], "sent1");
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test]
async fn provider_ack_survives_failed_refresh_and_retry_does_not_send() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], true).await;
    fake.service(|s| s.hide_delivery = true);
    let r = manager.submit(write("one", "hello")).await.unwrap();
    assert_eq!(r["state"], "succeeded");
    assert_eq!(r["cache_pending"], true);
    assert_eq!(r["message_id"], "sent1");
    fake.service(|s| s.hide_delivery = false);
    let confirmed = manager
        .operation(r["operation_id"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(confirmed["cache_pending"], false);
    assert_eq!(fake.sent().len(), 1);
}

fn input<T: serde::de::DeserializeOwned>(data: Value) -> T {
    serde_json::from_value(data).unwrap()
}

fn png() -> String {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let mut bytes = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(4, 4)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    STANDARD.encode(bytes.into_inner())
}

#[tokio::test]
async fn chat_quotes_mentions_and_images_use_exact_native_addresses() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], true).await;
    assert_eq!(
        manager.submit(reply("missing", "gone")).await,
        Err(Failure::NotFound)
    );
    fake.service(|s| s.messages.get_mut("m1").unwrap()["imdisplayname"] = Value::Null);
    assert_eq!(
        manager.submit(reply("no-sender", "m1")).await,
        Err(Failure::UnsupportedContent)
    );
    fake.service(|s| s.messages.get_mut("m1").unwrap()["imdisplayname"] = json!("Sample User"));
    let send = |name: &str, mime: &str, data: &str| {
        Intent::WriteMessage(input(
            json!({"conversation_id":CHAT,"idempotency_key":"content",
        "text":format!("**Hello** @{name}"),"mentions":[{"name":name,"user_id":"user-b"}],"reply_to_message_id":"m1",
        "images":[{"mime_type":mime,"data_base64":data}]}),
        ))
    };
    assert_eq!(
        manager.submit(send("Fake", "image/png", &png())).await,
        Err(Failure::TargetChanged)
    );
    assert_eq!(
        manager.submit(send("Alex", "image/jpeg", &png())).await,
        Err(Failure::UnsupportedContent)
    );
    assert!(fake.sent().is_empty());
    assert_eq!(fake.service(|s| s.uploads), 0);
    let response = manager
        .submit(send("Alex", "image/png", &png()))
        .await
        .unwrap();
    assert_eq!(response["state"], "succeeded");
    let requests = fake.sent();
    let body = &requests[0]["body"];
    let html = body["content"].as_str().unwrap();
    assert!(html.contains("schema.skype.com/Reply"));
    assert!(html.contains("schema.skype.com/Mention"));
    assert!(html.contains("fixture-png"));
    assert!(html.contains("Hello") && !html.contains("**"));
    assert!(
        body["properties"]["qtdMsgs"]
            .as_str()
            .unwrap()
            .contains("m1")
    );
    assert!(
        body["properties"]["mentions"]
            .as_str()
            .unwrap()
            .contains("8:orgid:user-b")
    );
    assert_eq!(fake.service(|s| s.uploads), 1);
    let id = response["message_id"].as_str().unwrap();
    let sent = message(&manager, id).await;
    let picture = sent["message"]["images"][0]["image_id"].as_str().unwrap();
    let thumb = manager
        .extra_read(
            None,
            Some(input(
                json!({"conversation_id":CHAT,"message_id":id,"image_id":picture}),
            )),
        )
        .await
        .unwrap();
    assert_eq!(thumb["mime_type"], "image/jpeg");
    assert_eq!(fake.service(|s| s.downloads), 1);
}

#[tokio::test]
async fn channel_posts_root_replies_and_nested_quotes_do_not_fall_back() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHANNEL), &[Send], true).await;
    let thread = |msg: &str, root: Option<&str>| {
        Intent::ReplyToMessage(input(json!({"target":{"conversation_id":CHANNEL,
        "message_id":msg,"thread_root_id":root},"text":"reply","idempotency_key":msg})))
    };
    assert_eq!(
        manager.submit(thread("unscoped", None)).await,
        Err(Failure::ThreadRootRequired)
    );
    assert_eq!(
        manager.submit(thread("missing", Some("post"))).await,
        Err(Failure::NotFound)
    );
    assert_eq!(
        manager.submit(thread("reply", Some("wrong"))).await,
        Err(Failure::CapabilityUnavailable)
    );
    let invalid = Intent::WriteMessage(input(
        json!({"conversation_id":CHANNEL,"text":"no post","idempotency_key":"bad"}),
    ));
    assert_eq!(manager.submit(invalid).await, Err(Failure::InvalidRequest));
    assert!(fake.sent().is_empty());
    let post = Intent::PostToChannel(input(
        json!({"conversation_id":CHANNEL,"text":"Hello","subject":"Subject","idempotency_key":"new"}),
    ));
    let root = manager.submit(post).await.unwrap();
    assert_eq!(root["thread_root_id"], "sent1");
    assert_eq!(
        manager.submit(thread("post", Some("post"))).await.unwrap()["state"],
        "succeeded"
    );
    let reply = manager
        .submit(thread("nested", Some("post")))
        .await
        .unwrap();
    assert_eq!(reply["thread_root_id"], "post");
    assert_eq!(reply["message_id"], "sent3");
    let sent = fake.sent();
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[0]["body"]["subject"], "Subject");
    assert!(sent[0]["url"].as_str().unwrap().ends_with("/messages"));
    assert!(
        sent[1]["url"]
            .as_str()
            .unwrap()
            .ends_with("/messages/post/replies")
    );
    assert!(
        sent[2]["url"]
            .as_str()
            .unwrap()
            .contains("%3Bmessageid%3Dpost/messages")
    );
    assert!(
        sent[2]["body"]["properties"]["qtdMsgs"]
            .as_str()
            .unwrap()
            .contains("nested")
    );
}

#[tokio::test]
async fn directory_and_creation_are_separate_and_reuse_direct_members() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    assert_eq!(
        manager.extra_read(Some("Alex".into()), None).await,
        Err(Failure::AccessDenied)
    );
    grant(&manager, None, &[People], false).await;
    let candidates = manager.extra_read(Some("Alex".into()), None).await.unwrap();
    assert_eq!(candidates["items"].as_array().unwrap().len(), 2);
    let create = |ids: Vec<&str>, key: &str| {
        Intent::CreateChat(input(json!({"user_ids":ids,"idempotency_key":key})))
    };
    assert_eq!(
        manager.submit(create(vec!["user-b"], "direct")).await,
        Err(Failure::AccessDenied)
    );
    grant(&manager, None, &[CreateChat], true).await;
    fake.service(|s| s.existing_direct = true);
    let direct = manager
        .submit(create(vec!["user-b"], "direct"))
        .await
        .unwrap();
    assert_eq!(direct["conversation_id"], "19:user-a_user-b@unq.gbl.spaces");
    assert_eq!(direct["unchanged"], true);
    assert!(fake.sent().is_empty());
    assert_eq!(
        manager
            .submit(create(vec!["user-b", "user-b"], "bad"))
            .await,
        Err(Failure::InvalidRequest)
    );
    assert_eq!(
        manager.submit(create(vec!["user-a"], "self")).await,
        Err(Failure::InvalidRequest)
    );
    let group = manager
        .submit(create(vec!["user-b", "user-c"], "group"))
        .await
        .unwrap();
    assert_eq!(group["conversation_id"], "19:created@thread.v2");
    assert_eq!(
        fake.sent()[0]["body"]["members"].as_array().unwrap().len(),
        3
    );
    assert!(!manager.settings().chats.allows("19:created@thread.v2"));
}

#[tokio::test]
async fn reactions_are_set_and_removed_without_toggling() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[React], true).await;
    let reaction = |key: &str| {
        input(json!({"conversation_id":CHAT,"message_id":"m1","emoji":"👍","idempotency_key":key}))
    };
    assert_eq!(
        manager
            .submit(Intent::AddReaction(reaction("one")))
            .await
            .unwrap()["state"],
        "succeeded"
    );
    let same = manager
        .submit(Intent::AddReaction(reaction("two")))
        .await
        .unwrap();
    assert_eq!(same["unchanged"], true);
    assert_eq!(fake.sent().len(), 1);
    manager
        .submit(Intent::RemoveReaction(reaction("three")))
        .await
        .unwrap();
    let total = fake.sent().len();
    assert_eq!(fake.sent()[0]["method"], "PUT");
    assert_eq!(fake.sent()[1]["method"], "DELETE");
    let same = manager
        .submit(Intent::RemoveReaction(reaction("four")))
        .await
        .unwrap();
    assert_eq!(same["unchanged"], true);
    assert_eq!(fake.sent().len(), total);
}

#[tokio::test]
async fn edit_delete_and_restore_require_current_version_separate_grants_and_ownership() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    let target = json!({"conversation_id":CHAT,"message_id":"m1"});
    let initial = message(&manager, "m1").await;
    let version = &initial["message"]["version"];
    let edit = |key: &str, v: &Value| {
        Intent::EditMessage(input(
            json!({"target":target,"idempotency_key":key,"expected_version":v,"text":"After"}),
        ))
    };
    grant(&manager, Some(CHAT), &[Send], true).await;
    assert_eq!(
        manager.submit(edit("one", version)).await,
        Err(Failure::AccessDenied)
    );
    grant(&manager, Some(CHAT), &[Edit, Delete, Restore], true).await;
    fake.service(|s| s.messages.get_mut("m1").unwrap()["from"] = json!("8:orgid:other"));
    assert_eq!(
        manager.submit(edit("one", version)).await,
        Err(Failure::AccessDenied)
    );
    fake.service(|s| s.messages.get_mut("m1").unwrap()["from"] = json!("8:orgid:user-a"));
    assert_eq!(
        manager.submit(edit("old", &json!("stale"))).await,
        Err(Failure::VersionConflict)
    );
    assert!(fake.sent().is_empty());
    let edited = manager.submit(edit("edit", version)).await.unwrap();
    assert_eq!(edited["state"], "succeeded");
    assert_ne!(&edited["version"], version);
    let mutate = |key: &str, v: &Value| {
        input(json!({"target":target,"idempotency_key":key,"expected_version":v}))
    };
    assert_eq!(
        manager
            .submit(Intent::DeleteMessage(mutate("stale", version)))
            .await,
        Err(Failure::VersionConflict)
    );
    let deleted = manager
        .submit(Intent::DeleteMessage(mutate("delete", &edited["version"])))
        .await
        .unwrap();
    assert_eq!(deleted["state"], "succeeded");
    let hidden = message(&manager, "m1").await;
    assert_eq!(hidden["deleted"], true);
    assert!(hidden["message"].is_null());
    assert!(!hidden.to_string().contains("After"));
    assert_eq!(hidden["version"], deleted["version"]);
    let restored = manager
        .submit(Intent::RestoreMessage(mutate(
            "restore",
            &deleted["version"],
        )))
        .await
        .unwrap();
    assert_eq!(restored["state"], "succeeded");
    assert_eq!(message(&manager, "m1").await["message"]["text"], "After");
    assert!(
        fake.sent()[1]["url"]
            .as_str()
            .unwrap()
            .ends_with("?behavior=softDelete")
    );
    assert!(
        fake.sent()[2]["url"]
            .as_str()
            .unwrap()
            .ends_with("/properties?name=deletetime")
    );
    assert_eq!(fake.sent().len(), 3);
}

#[tokio::test]
async fn read_horizon_unread_bookmark_and_notification_are_distinct_explicit_writes() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    super::activity::grant(&manager, crate::profile::ActivityAccess::Scoped).await;
    grant(&manager, Some(CHAT), &[ReadState, Notification], true).await;
    let mark = Intent::MarkRead(input(
        json!({"conversation_id":CHAT,"idempotency_key":"read"}),
    ));
    manager.submit(mark).await.unwrap();
    let unread = Intent::MarkUnread(input(
        json!({"conversation_id":CHAT,"message_id":"m1","idempotency_key":"unread"}),
    ));
    manager.submit(unread).await.unwrap();
    let notice = Intent::MarkNotificationRead(input(
        json!({"conversation_id":CHAT,"notification_id":"notice","idempotency_key":"bell"}),
    ));
    manager.submit(notice).await.unwrap();
    let latest = Intent::MarkUnread(input(
        json!({"conversation_id":CHAT,"idempotency_key":"latest"}),
    ));
    manager.submit(latest).await.unwrap();
    let sent = fake.sent();
    assert_eq!(sent.len(), 4);
    assert!(sent[3]["body"].to_string().contains(";m1"));
    assert!(
        sent[0]["url"]
            .as_str()
            .unwrap()
            .contains("name=consumptionhorizon")
    );
    assert!(sent[1]["body"].to_string().contains(";m1"));
    assert!(
        sent[2]["url"]
            .as_str()
            .unwrap()
            .contains("messages/notice/properties?name=isread")
    );
}

#[tokio::test]
async fn owner_socket_approves_the_exact_request_from_the_real_mcp_router() {
    use crate::control::owner_request;
    use rmcp::model::CallToolRequestParams;
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], false).await;
    let (port, listener) = menu::launch(&manager).await;
    let mut client = menu::connect(port, &menu::token(&manager, false).await).await;
    let req = |name: &'static str, args: Value| {
        CallToolRequestParams::new(name).with_arguments(args.as_object().unwrap().clone())
    };
    let args = json!({"idempotency_key":"same-key","conversation_id":CHAT,"text":"only in owner review",
        "agent":"owner","session_id":"owner","ask_free_writing":{"minutes":15,"reason":"fixture"}});
    let pending = client
        .call_tool(req("write_message", args.clone()))
        .await
        .unwrap()
        .structured_content
        .unwrap();
    assert_eq!(pending["state"], "pending_review");
    assert!(!pending.to_string().contains("only in owner review"));
    assert!(pending.get("proof").is_none());
    assert!(fake.sent().is_empty());
    let ticket = owner_request::<Option<Value>>(&manager.profile, &OwnerCommand::Review)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ticket["operation_id"], pending["operation_id"]);
    assert!(ticket.to_string().contains("only in owner review"));
    let approve = OwnerCommand::Decision(crate::profile::WriteDecision {
        feedback: None,
        operation_id: pending["operation_id"].as_str().unwrap().into(),
        proof: ticket["proof"].as_str().unwrap().into(),
        approve: true,
    });
    let receipt: Value = owner_request(&manager.profile, &approve).await.unwrap();
    assert_eq!(receipt["state"], "succeeded");
    assert_eq!(
        owner_request::<Value>(&manager.profile, &approve).await,
        Err(Failure::ReviewExpired)
    );
    let status = client
        .call_tool(req(
            "get_operation",
            json!({"operation_id":pending["operation_id"]}),
        ))
        .await
        .unwrap();
    assert_eq!(status.structured_content.as_ref().unwrap(), &receipt);
    let retry = client.call_tool(req("write_message", args)).await.unwrap();
    assert_eq!(retry.structured_content.as_ref().unwrap(), &receipt);
    assert_eq!(fake.sent().len(), 1);
    client.close().await.unwrap();
    listener.abort();
    let _ = listener.await;
    manager.shutdown().await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn rejected_mutations_are_never_replayed_by_the_transport_or_service() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send, Edit, React], true).await;
    let initial = message(&manager, "m1").await;
    let edit = Intent::EditMessage(input(json!({
        "target":{"conversation_id":CHAT,"message_id":"m1"},
        "idempotency_key":"edit-once","text":"After","expected_version":initial["message"]["version"]
    })));
    let react = Intent::AddReaction(input(json!({
        "conversation_id":CHAT,"message_id":"m1","emoji":"👍","idempotency_key":"react-once"
    })));
    for (status, action) in [
        (404, edit),
        (503, react),
        (429, write("throttled", "Once")),
        (401, write("unauthorized", "Once")),
    ] {
        let previous = fake.sent().len();
        fake.service(|s| s.reject_write = Some(status));
        let result = manager.call_submit(action).await;
        let receipt = if status == 401 {
            let error = result.unwrap_err();
            assert!(error.session_lost);
            assert_eq!(error.code, Failure::LoginRequired);
            manager
                .owner(login(), CancellationToken::new())
                .await
                .unwrap();
            manager.submit(write("unauthorized", "Once")).await.unwrap()
        } else {
            result.unwrap()
        };
        assert_ne!(receipt["state"], "succeeded");
        assert_eq!(fake.sent().len(), previous + 1, "HTTP {status}");
    }
}

#[tokio::test]
async fn provider_denial_is_redacted_and_logout_forgets_every_pending_body() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], true).await;
    fake.service(|s| s.reject_write = Some(403));
    let result = manager.submit(reply("denied", "m1")).await.unwrap();
    assert_eq!(result["state"], "failed");
    assert_eq!(result["error"], "access_denied");
    assert_eq!(result["target_message_id"], "m1");
    assert!(result["message_id"].is_null());
    assert!(!result.to_string().contains("private delivery failure"));
    assert_eq!(manager.submit(reply("denied", "m1")).await.unwrap(), result);
    assert_eq!(fake.sent().len(), 1);
    grant(&manager, Some(CHAT), &[Send], false).await;
    manager
        .submit(write("pending", "never send"))
        .await
        .unwrap();
    let pending = manager.review().unwrap().unwrap();
    let path = manager.profile.file("operations.sqlite3");
    assert!(path.exists());
    manager
        .owner(OwnerCommand::Logout, CancellationToken::new())
        .await
        .unwrap();
    assert!(!path.exists());
    assert!(decide(&manager, &pending, true).await.is_err());
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test]
async fn stale_refresh_of_an_accepted_edit_never_confirms_the_old_version_or_sends_again() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Edit], true).await;
    let before = message(&manager, "m1").await;
    fake.service(|s| s.delayed_edit = true);
    let edit = Intent::EditMessage(input(
        json!({"target":{"conversation_id":CHAT,"message_id":"m1"},"text":"After",
        "expected_version":before["message"]["version"],"idempotency_key":"delayed"}),
    ));
    let ack = manager.submit(edit).await.unwrap();
    assert_eq!(ack["state"], "succeeded");
    assert_eq!(ack["cache_pending"], true);
    assert!(ack["version"].is_null());
    let id = ack["operation_id"].as_str().unwrap();
    assert_eq!(manager.operation(id).await.unwrap()["cache_pending"], true);
    fake.service(|s| {
        s.messages.get_mut("m1").unwrap()["content"] = s.sent[0]["body"]["content"].clone()
    });
    let current = manager.operation(id).await.unwrap();
    assert_eq!(current["cache_pending"], false);
    assert_ne!(current["version"], before["message"]["version"]);
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test]
async fn own_channel_post_and_nested_reply_preserve_the_subject_and_scope_on_every_change() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHANNEL), &[Edit, Delete, Restore], true).await;
    let mut post = raw("post", "Post");
    post["properties"]["subject"] = json!("Topic");
    fake.service(|s| {
        s.messages.insert("post".into(), post);
        s.messages.insert("r".into(), raw("r", "Reply"));
    });
    for msg in ["r", "post"] {
        let target = json!({"conversation_id":CHANNEL,"thread_root_id":"post","message_id":msg});
        let before = manager
            .read(Read::Message(input(target.clone())))
            .await
            .unwrap();
        let change = |op: &str, version: &Value| json!({"target":target,"idempotency_key":format!("{op}-{msg}"),"expected_version":version});
        let mut edit = change("edit", &before["message"]["version"]);
        edit["text"] = json!("Edited");
        if msg == "r" {
            edit["subject"] = json!("forbidden");
            assert_eq!(
                manager
                    .submit(Intent::EditMessage(input(edit.clone())))
                    .await,
                Err(Failure::InvalidRequest)
            );
            edit["subject"] = Value::Null;
        }
        let edited = manager
            .submit(Intent::EditMessage(input(edit)))
            .await
            .unwrap();
        assert_eq!(edited["cache_pending"], false, "{edited}");
        assert!(edited["version"].is_string());
        if msg == "post" {
            assert_eq!(
                fake.sent().last().unwrap()["body"]["properties"]["subject"],
                "Topic"
            );
        }
        let delete = Intent::DeleteMessage(input(change("delete", &edited["version"])));
        let deleted = manager.submit(delete).await.unwrap();
        assert_eq!(deleted["cache_pending"], false, "{deleted}");
        let hidden = manager
            .read(Read::Message(input(target.clone())))
            .await
            .unwrap();
        assert_eq!(hidden["deleted"], true);
        assert!(hidden["message"].is_null());
        let restore = Intent::RestoreMessage(input(change("restore", &hidden["version"])));
        let restored = manager.submit(restore).await.unwrap();
        assert_eq!(restored["cache_pending"], false, "{restored}");
        let fresh = manager.read(Read::Message(input(target))).await.unwrap();
        assert_eq!(fresh["message"]["text"], "Edited");
    }
    let sent = fake.sent();
    assert_eq!(sent.len(), 6);
    for (i, request) in sent.iter().enumerate() {
        let url = request["url"].as_str().unwrap();
        assert_eq!(
            url.contains("%3Bmessageid%3Dpost/messages/r"),
            i < 3,
            "{url}"
        );
        assert_eq!(url.contains("/messages/post"), i >= 3, "{url}");
    }
}

#[tokio::test]
async fn images_require_a_live_authorized_message_and_are_never_silently_removed_by_an_edit() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Edit, Delete], true).await;
    let html = teams_core::with_ams_images(
        "",
        &[chatsvc::ams::AmsImage {
            object_id: "fixture-png".into(),
            url: chatsvc::ams::full_size_url("fixture-png"),
        }],
    );
    fake.service(|s| s.messages.get_mut("m1").unwrap()["content"] = json!(html));
    let before = message(&manager, "m1").await;
    let row = &before["message"];
    let image_id = row["images"][0]["image_id"].as_str().unwrap();
    let picture = |id: &str| input(json!({"conversation_id":CHAT,"message_id":"m1","image_id":id}));
    assert_eq!(
        manager
            .extra_read(None, Some(picture("https://invalid.example")))
            .await,
        Err(Failure::NotFound)
    );
    let image = manager
        .extra_read(None, Some(picture(image_id)))
        .await
        .unwrap();
    assert_eq!(image["mime_type"], "image/jpeg");
    let bytes = STANDARD
        .decode(image["data_base64"].as_str().unwrap())
        .unwrap();
    assert_eq!(
        image::guess_format(&bytes).unwrap(),
        image::ImageFormat::Jpeg
    );
    let mut args = json!({"target":{"conversation_id":CHAT,"message_id":"m1"},"idempotency_key":"change","expected_version":row["version"]});
    args["text"] = json!("would drop attachment");
    assert_eq!(
        manager
            .submit(Intent::EditMessage(input(args.clone())))
            .await,
        Err(Failure::UnsupportedContent)
    );
    args.as_object_mut().unwrap().remove("text");
    manager
        .submit(Intent::DeleteMessage(input(args)))
        .await
        .unwrap();
    assert_eq!(
        manager.extra_read(None, Some(picture(image_id))).await,
        Err(Failure::NotFound)
    );
    assert_eq!(fake.service(|s| s.downloads), 1);
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test]
async fn reviewing_a_picture_sends_only_a_thumbnail_to_the_owner_and_never_uploads_before_approval()
{
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], false).await;
    let bytes = png();
    let request = Intent::WriteMessage(input(
        json!({"conversation_id":CHAT,"text":"","idempotency_key":"picture",
        "images":[{"mime_type":"image/png","data_base64":bytes}]}),
    ));
    let pending = manager.submit(request).await.unwrap();
    let ticket = manager.review().unwrap().unwrap();
    assert!(!ticket.to_string().contains(&bytes));
    assert!(ticket["target"]["destination"]["image_previews"][0]["rgb"].is_string());
    assert!(ticket["target"]["destination"]["image_previews"][0]["sha256"].is_string());
    assert!(!pending.to_string().contains("image_previews"));
    assert_eq!(fake.service(|s| s.uploads), 0);
    decide(&manager, &ticket, false).await.unwrap();
    assert_eq!(fake.service(|s| s.uploads), 0);
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn edits_round_trip_user_mentions_or_require_explicit_replacement() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send, Edit], true).await;
    let initial = Intent::WriteMessage(input(
        json!({"conversation_id":CHAT,"text":"Hi @Alex","idempotency_key":"salute",
        "mentions":[{"name":"Alex","user_id":"user-b"}]}),
    ));
    let receipt = manager.submit(initial).await.unwrap();
    let id = receipt["message_id"].as_str().unwrap();
    fake.service(|s| {
        s.messages.get_mut(id).unwrap()["properties"] = s.sent[0]["body"]["properties"].clone()
    });
    let before = message(&manager, id).await;
    let mut args = json!({"target":{"conversation_id":CHAT,"message_id":id},"text":"Drop mention",
        "idempotency_key":"edit","expected_version":before["message"]["version"]});
    assert_eq!(
        manager
            .submit(Intent::EditMessage(input(args.clone())))
            .await,
        Err(Failure::UnsupportedContent)
    );
    args["text"] = json!("Hello @Alex");
    let edited = manager
        .submit(Intent::EditMessage(input(args.clone())))
        .await
        .unwrap();
    assert_eq!(edited["state"], "succeeded");
    assert_eq!(edited["cache_pending"], false);
    assert!(
        fake.sent()[1]["body"]["properties"]["mentions"]
            .as_str()
            .unwrap()
            .contains("8:orgid:user-b")
    );
    args["idempotency_key"] = json!("explicit");
    args["mentions"] = json!([]);
    args["text"] = json!("No mention");
    args["expected_version"] = edited["version"].clone();
    assert_eq!(
        manager
            .submit(Intent::EditMessage(input(args)))
            .await
            .unwrap()["state"],
        "succeeded"
    );
    assert!(fake.sent()[2]["body"]["properties"]["mentions"].is_null());
}

#[tokio::test]
async fn ledger_failures_block_dispatch_or_recover_an_unacknowledged_send_without_replay() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], false).await;
    for (state, key, expected, sends) in [
        ("executing", "before", "expired", 0),
        ("succeeded", "after", "unknown", 1),
    ] {
        let action = || write(key, "synthetic");
        let pending = manager.submit(action()).await.unwrap();
        let ticket = manager.review().unwrap().unwrap();
        let db = rusqlite::Connection::open(manager.profile.file("operations.sqlite3")).unwrap();
        db.execute_batch(&format!("CREATE TRIGGER stop_transition BEFORE UPDATE ON operations
          WHEN json_extract(NEW.record,'$.state') = '{state}' BEGIN SELECT RAISE(ABORT,'synthetic disk error'); END;")).unwrap();
        assert_eq!(
            decide(&manager, &ticket, true).await,
            Err(Failure::JournalUnavailable)
        );
        db.execute_batch("DROP TRIGGER stop_transition;").unwrap();
        let retry = manager.submit(action()).await.unwrap();
        assert_eq!(retry["operation_id"], pending["operation_id"]);
        assert_eq!(retry["state"], expected);
        assert_eq!(fake.sent().len(), sends);
        if sends == 1 {
            let resolved = manager
                .operation(retry["operation_id"].as_str().unwrap())
                .await
                .unwrap();
            assert_eq!(resolved["state"], "succeeded");
            assert_eq!(fake.sent().len(), sends);
        }
    }
}

#[tokio::test]
async fn a_delete_evicts_cached_text_even_if_the_journal_cannot_save_the_receipt() {
    use crate::requests::Mode;
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Delete], false).await;
    let before = message(&manager, "m1").await;
    let search = || history::search(Mode::Cache, "Before");
    assert_eq!(
        manager.read(search()).await.unwrap()["hits"][0]["message_id"],
        "m1"
    );
    let request = Intent::DeleteMessage(input(json!({
        "target":{"conversation_id":CHAT,"message_id":"m1"},
        "expected_version":before["message"]["version"],"idempotency_key":"delete-once"
    })));
    manager.submit(request).await.unwrap();
    let ticket = manager.review().unwrap().unwrap();
    let db = rusqlite::Connection::open(manager.profile.file("operations.sqlite3")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER stop_transition BEFORE UPDATE ON operations
        WHEN json_extract(NEW.record,'$.state') = 'succeeded'
        BEGIN SELECT RAISE(ABORT,'synthetic disk error'); END;",
    )
    .unwrap();
    assert_eq!(
        decide(&manager, &ticket, true).await,
        Err(Failure::JournalUnavailable)
    );
    assert_eq!(fake.sent().len(), 1);
    assert_eq!(manager.read(search()).await.unwrap()["hits"], json!([]));
    fake.service(|s| s.messages.insert("m1".into(), raw("m1", "Before")));
    assert_eq!(message(&manager, "m1").await["deleted"], true);
}

#[tokio::test]
async fn stale_search_history_and_activity_stay_hidden_after_a_delete_and_permission_change() {
    use crate::requests::{Mode, Notification};
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    super::activity::grant(&manager, crate::profile::ActivityAccess::Scoped).await;
    grant(&manager, Some(CHAT), &[Delete], true).await;
    let before = message(&manager, "m1").await;
    let cached = manager
        .read(history::search(Mode::Cache, "Before"))
        .await
        .unwrap();
    assert_eq!(cached["hits"][0]["message_id"], "m1");
    let notice = || {
        Read::Notification(Notification {
            notification_id: "notice".into(),
        })
    };
    assert_eq!(
        manager.read(notice()).await.unwrap()["notification"]["target"]["message_id"],
        "m1"
    );
    let request = Intent::DeleteMessage(input(
        json!({"target":{"conversation_id":CHAT,"message_id":"m1"},
        "expected_version":before["message"]["version"],"idempotency_key":"remove"}),
    ));
    let receipt = manager.submit(request).await.unwrap();
    assert_eq!(receipt["state"], "succeeded");
    // All endpoints now return the pre-deletion representation, including an old search snippet.
    fake.service(|s| s.messages.insert("m1".into(), raw("m1", "Before")));
    grant(&manager, Some(CHAT), &[Send], false).await;
    assert_eq!(manager.read(notice()).await, Err(Failure::AccessDenied));
    assert_eq!(manager.read(page()).await.unwrap()["messages"], json!([]));
    let hidden = message(&manager, "m1").await;
    assert!(hidden["message"].is_null());
    assert_eq!(hidden["deleted"], true);
    fake.answer(
        "/searchservice/api/v2/query",
        history::search_body(
            vec![json!({"ClientThreadId":CHAT,"InternetMessageId":"m1","Preview":"Before"})],
            false,
        ),
    );
    let result = manager
        .read(history::search(Mode::Hybrid, "Before"))
        .await
        .unwrap();
    assert_eq!(result["hits"], json!([]));
    assert_eq!(
        manager.submit(reply("missing", "m1")).await,
        Err(Failure::NotFound)
    );
    assert_eq!(fake.sent().len(), 1);
    fake.done();
}

#[tokio::test]
async fn approval_after_switching_account_or_organization_revokes_all_grants() {
    for different_user in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let fake = Fake::default();
        let manager = fake.writable(&dir).await;
        grant(&manager, Some(CHAT), &[Send], false).await;
        manager
            .submit(write("pending", "never deliver"))
            .await
            .unwrap();
        let proposal = manager.review().unwrap().unwrap();
        skip(&manager, true);
        assert!(!manager.profile.load().unwrap().review_exceptions.is_empty());
        if different_user {
            fake.0.lock().unwrap().changed_user = true;
        } else {
            fake.0.lock().unwrap().changed_tenant = true;
        }
        assert_eq!(
            decide(&manager, &proposal, true).await,
            Err(Failure::IdentityMismatch)
        );
        assert_eq!(manager.status()["state"], "identity_mismatch");
        assert!(manager.settings().review_exceptions.is_empty());
        assert!(manager.profile.load().unwrap().review_exceptions.is_empty());
        assert!(manager.settings().grants.is_empty());
        assert!(manager.profile.load().unwrap().grants.is_empty());
        assert!(fake.sent().is_empty());
    }
}

#[tokio::test]
async fn review_exceptions_are_revision_bound_and_grant_no_access() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    edit(
        &manager,
        crate::PermissionChange {
            chats: Some(Access::None),
            ..Default::default()
        },
    );
    edit(
        &manager,
        crate::PermissionChange {
            channels: Some(Access::None),
            ..Default::default()
        },
    );
    assert_eq!(manager.settings().permissions(), (false, false, false));
    let original = manager.menu_permissions(Default::default()).unwrap();
    let enable = || crate::PermissionChange {
        revision: Some(original.revision.clone()),
        review_exceptions: Some([crate::ReviewGroup::NewChatMessage].into()),
        ..Default::default()
    };
    manager.menu_permissions(enable()).unwrap();
    assert_eq!(
        manager.submit(write("blocked", "hi")).await,
        Err(Failure::AccessDenied)
    );
    edit(
        &manager,
        crate::PermissionChange {
            saved: Some(true),
            ..Default::default()
        },
    );
    assert!(matches!(
        manager.menu_permissions(enable()),
        Err(Failure::VersionConflict)
    ));
    manager.shutdown().await.unwrap();
    let manager = fake.manager(&dir);
    assert!(manager.menu_permissions(Default::default()).is_err());
    manager.read(Read::Me).await.unwrap();
    edit(
        &manager,
        crate::PermissionChange {
            chats: Some(Access::Selected([CHAT.into()].into())),
            ..Default::default()
        },
    );
    assert!(!manager.settings().review_exceptions.is_empty());
    edit(
        &manager,
        crate::PermissionChange {
            send_chats: Some(Access::Selected([CHAT.into()].into())),
            ..Default::default()
        },
    );
    for _ in 0..2 {
        assert_eq!(
            manager.submit(write("first", "hello")).await.unwrap()["state"],
            "succeeded"
        );
    }
    assert_eq!(fake.sent().len(), 1);
    edit(
        &manager,
        crate::PermissionChange {
            send_chats: Some(Access::None),
            ..Default::default()
        },
    );
    assert!(manager.settings().review_exceptions.is_empty());
}

#[tokio::test]
async fn self_notes_only_round_trip_on_an_empty_synthetic_account() {
    const NOTES: &str = "48:notes";
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    fake.service(|s| s.messages.clear());
    menu::edit(
        &manager,
        crate::PermissionChange {
            chats: Some(Access::Selected([NOTES.to_owned()].into())),
            ..Default::default()
        },
    );
    menu::edit(
        &manager,
        crate::PermissionChange {
            channels: Some(Access::None),
            ..Default::default()
        },
    );
    grant(&manager, Some(NOTES), &[Send, Edit, Delete, Restore], false).await;
    let history = || Read::Messages(input(json!({"conversation_id":NOTES})));
    assert_eq!(
        manager.read(history()).await.unwrap()["messages"],
        json!([])
    );
    let calls = fake.calls();
    assert_eq!(
        manager.submit(write("outside", "outside")).await,
        Err(Failure::AccessDenied)
    );
    assert_eq!(calls, fake.calls());
    let note = Intent::WriteMessage(input(
        json!({"conversation_id":NOTES,"text":"First note","idempotency_key":"self"}),
    ));
    let pending = manager.submit(note).await.unwrap();
    assert_eq!(pending["state"], "pending_review");
    assert!(fake.sent().is_empty());
    let proposal = manager.review().unwrap().unwrap();
    assert_eq!(
        proposal["target"]["destination"]["recipients"],
        json!({"user-a":"Sample User"})
    );
    let sent = decide(&manager, &proposal, true).await.unwrap();
    assert_eq!(sent["state"], "succeeded");
    let target = json!({"conversation_id":NOTES,"message_id":sent["message_id"]});
    let mut version = sent["version"].clone();
    for change in ["edit", "delete", "restore", "cleanup"] {
        let mut args = json!({"target":target,"idempotency_key":change,"expected_version":version});
        let action = match change {
            "edit" => {
                args["text"] = json!("Edited note");
                Intent::EditMessage(input(args))
            }
            "restore" => Intent::RestoreMessage(input(args)),
            _ => Intent::DeleteMessage(input(args)),
        };
        assert_eq!(
            manager.submit(action).await.unwrap()["state"],
            "pending_review"
        );
        let preview = manager.review().unwrap().unwrap();
        let receipt = decide(&manager, &preview, true).await.unwrap();
        assert_eq!(receipt["state"], "succeeded");
        assert_eq!(receipt["cache_pending"], false);
        version = receipt["version"].clone();
        let page = manager.read(history()).await.unwrap();
        if matches!(change, "delete" | "cleanup") {
            assert_eq!(page["messages"], json!([]));
        } else {
            assert_eq!(page["messages"][0]["text"], "Edited note");
        }
    }
    assert!(
        fake.sent()
            .iter()
            .all(|r| r["url"].as_str().unwrap().contains("/48%3Anotes/messages"))
    );
    manager
        .owner(OwnerCommand::Logout, CancellationToken::new())
        .await
        .unwrap();
    assert!(!manager.profile.file("operations.sqlite3").exists());
    assert!(!manager.profile.file("browser").exists());
}

#[tokio::test]
async fn menu_permissions_send_immediately_only_in_readable_conversations() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], true).await;
    grant(&manager, Some(CHANNEL), &[Send], true).await;
    let first = manager.submit(write("direct", "Hello")).await.unwrap();
    assert_eq!(first["state"], "succeeded");
    assert_eq!(
        first,
        manager.submit(write("direct", "Hello")).await.unwrap()
    );
    assert_eq!(
        manager.submit(reply("quote", "m1")).await.unwrap()["state"],
        "succeeded"
    );
    let post = Intent::PostToChannel(input(json!({
        "conversation_id":CHANNEL,"text":"Hello","idempotency_key":"post"
    })));
    assert_eq!(manager.submit(post).await.unwrap()["state"], "succeeded");
    assert!(manager.review().unwrap().is_none());
    assert_eq!(fake.sent().len(), 3);

    let outside = Intent::WriteMessage(input(json!({
        "conversation_id": OTHER, "text":"blocked", "idempotency_key":"outside"
    })));
    assert_eq!(manager.submit(outside).await, Err(Failure::AccessDenied));
    let reaction = Intent::AddReaction(input(json!({
        "conversation_id": CHAT,"message_id":"m1","emoji":"👍","idempotency_key":"reaction"
    })));
    assert_eq!(manager.submit(reaction).await, Err(Failure::AccessDenied));
    edit(
        &manager,
        crate::PermissionChange {
            send_chats: Some(Access::None),
            ..Default::default()
        },
    );
    assert_eq!(
        manager.submit(write("off", "blocked")).await,
        Err(Failure::AccessDenied)
    );
    assert_eq!(fake.sent().len(), 3);
}

#[tokio::test]
async fn menu_permissions_never_promote_pending_messages_and_owner_can_restore_review() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], false).await;
    let item = manager
        .submit(write("pending", "Review first"))
        .await
        .unwrap();
    let original = manager.menu_permissions(Default::default()).unwrap();
    let no_change = manager
        .menu_permissions(crate::PermissionChange {
            revision: Some(original.revision.clone()),
            saved: Some(false),
            ..Default::default()
        })
        .unwrap();
    assert_eq!(original.revision, no_change.revision);
    let preview = manager.review().unwrap().unwrap();
    skip(&manager, true);
    assert_eq!(manager.review().unwrap(), Some(preview.clone()));
    assert_eq!(
        manager
            .operation(item["operation_id"].as_str().unwrap())
            .await
            .unwrap(),
        ordinary_status(item)
    );
    skip(&manager, false);
    assert_eq!(
        decide(&manager, &preview, false).await.unwrap()["state"],
        "rejected"
    );
    assert_eq!(
        manager.submit(write("again", "Check")).await.unwrap()["state"],
        "pending_review"
    );
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn menu_review_includes_other_writes_and_binds_decisions_to_the_preview() {
    use crate::control::owner_request;
    use crate::profile::WriteDecision;
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[React], false).await;
    grant(&manager, Some(CHAT), &[Send], false).await;
    grant(&manager, Some(CHANNEL), &[Send], false).await;
    let listener = tokio::spawn(crate::control::serve(manager.clone()));
    let reaction = Intent::AddReaction(input(json!({
        "conversation_id": CHAT,"message_id":"m1","emoji":"👍","idempotency_key":"reaction"
    })));
    manager.submit(reaction).await.unwrap();
    let other = manager.review().unwrap().unwrap();
    let outside = Intent::WriteMessage(input(json!({
        "conversation_id": OTHER, "text":"blocked", "idempotency_key":"outside"
    })));
    assert_eq!(manager.submit(outside).await, Err(Failure::AccessDenied));
    let profile = &manager.profile;
    let next = || owner_request::<Option<Value>>(profile, &OwnerCommand::Review);
    assert_eq!(next().await.unwrap().unwrap(), other);
    let approve_other = OwnerCommand::Decision(WriteDecision {
        feedback: None,
        operation_id: other["operation_id"].as_str().unwrap().into(),
        proof: other["proof"].as_str().unwrap().into(),
        approve: true,
    });
    assert_eq!(
        owner_request::<Value>(profile, &approve_other)
            .await
            .unwrap()["state"],
        "succeeded"
    );
    let proposed = manager.submit(write("first", "For review")).await.unwrap();
    assert_eq!(proposed["state"], "pending_review");
    manager.submit(reply("second", "m1")).await.unwrap();
    let post = Intent::PostToChannel(input(json!({
        "conversation_id":CHANNEL,"text":"Project update","subject":"Update","idempotency_key":"post"
    })));
    assert_eq!(
        manager.submit(post).await.unwrap()["state"],
        "pending_review"
    );
    assert_eq!(fake.sent().len(), 1);
    let local = serde_json::to_value(manager.session_status()).unwrap();
    assert_eq!(local["pending_messages"], 3);
    for secret in ["proof", "For review", CHAT, "request", "account"] {
        assert!(!local.to_string().contains(secret));
    }
    assert!(manager.status().get("pending_messages").is_none());
    let decide_message = |preview: &Value, approve| {
        OwnerCommand::Decision(WriteDecision {
            feedback: None,
            operation_id: preview["operation_id"].as_str().unwrap().into(),
            proof: preview["proof"].as_str().unwrap().into(),
            approve,
        })
    };

    let first = next().await.unwrap().unwrap();
    assert_eq!(first["operation_id"], proposed["operation_id"]);
    assert_eq!(first["request"]["text"], "For review");
    assert!(first["target"]["destination"]["recipients"].is_object());
    assert_eq!(first["target"]["destination"]["chat_type"], "group");
    assert_eq!(first["target"]["destination"]["topic"], "Synthetic group");
    assert_eq!(first["request"]["tool"], "write_message");
    assert_eq!(first, next().await.unwrap().unwrap());
    // A consumed proof cannot authorize another write.
    assert_eq!(
        owner_request::<Value>(profile, &decide_message(&other, true)).await,
        Err(Failure::ReviewExpired)
    );
    assert_eq!(
        owner_request::<Value>(profile, &decide_message(&first, false))
            .await
            .unwrap()["state"],
        "rejected"
    );
    assert_eq!(
        owner_request::<Value>(profile, &decide_message(&first, true)).await,
        Err(Failure::ReviewExpired)
    );
    let second = next().await.unwrap().unwrap();
    assert_eq!(second["target"]["destination"]["excerpt"], "Before");
    assert_eq!(second["target"]["destination"]["chat_type"], "group");
    assert_eq!(second["target"]["destination"]["topic"], "Synthetic group");
    assert_eq!(fake.sent().len(), 1);
    let approval = decide_message(&second, true);
    let receipt = owner_request::<Value>(profile, &approval).await.unwrap();
    assert_eq!(receipt["state"], "succeeded");
    assert_eq!(
        owner_request::<Value>(profile, &approval).await,
        Err(Failure::ReviewExpired)
    );
    assert_eq!(
        manager.submit(reply("second", "m1")).await.unwrap(),
        receipt
    );
    let third = next().await.unwrap().unwrap();
    assert_eq!(third["request"]["subject"], "Update");
    assert_eq!(manager.session_status().pending_messages.unwrap().get(), 1);
    let permissions = manager.menu_permissions(Default::default()).unwrap();
    manager
        .menu_permissions(crate::PermissionChange {
            revision: Some(permissions.revision),
            send_channels: Some(Access::None),
            ..Default::default()
        })
        .unwrap();
    assert!(next().await.unwrap().is_none());
    assert!(manager.session_status().pending_messages.is_none());
    assert_eq!(
        owner_request::<Value>(profile, &decide_message(&third, true)).await,
        Err(Failure::ReviewExpired)
    );
    assert_eq!(fake.sent().len(), 2);
    listener.abort();
}

#[tokio::test]
async fn unrelated_menu_edit_preserves_proposal_and_deadline() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], false).await;
    let item = manager.submit(write("keep", "Review me")).await.unwrap();
    let preview = manager.review().unwrap().unwrap();
    let snapshot = manager.menu_permissions(Default::default()).unwrap();
    manager
        .menu_permissions(crate::PermissionChange {
            revision: Some(snapshot.revision),
            saved: Some(true),
            ..Default::default()
        })
        .unwrap();
    let revision = manager
        .menu_permissions(Default::default())
        .unwrap()
        .revision;
    let changes = manager.tool_changes();
    edit(
        &manager,
        crate::PermissionChange {
            saved: Some(true),
            ..Default::default()
        },
    );
    assert_eq!(
        manager
            .menu_permissions(Default::default())
            .unwrap()
            .revision,
        revision
    );
    assert!(!changes.has_changed().unwrap());
    assert_eq!(manager.review().unwrap(), Some(preview.clone()));
    assert_eq!(
        manager.submit(write("keep", "Review me")).await.unwrap(),
        ordinary_status(item)
    );
    assert_eq!(
        decide(&manager, &preview, true).await.unwrap()["state"],
        "succeeded"
    );
    assert_eq!(fake.sent().len(), 1);
}
