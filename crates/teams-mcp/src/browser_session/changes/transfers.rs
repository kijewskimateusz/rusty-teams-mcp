use super::*;
use crate::requests::{Download as DownloadRequest, ReceiptRequest, Translate};

// Synthetic signed endpoints never leave the browser boundary.
#[cfg(test)]
const DRIVE: &str = "https://fixture.sharepoint.com/sites/General";
const PAYLOAD: &str = "aGVsbG8=";

#[derive(Default)]
pub(super) struct Transfers {
    no_receipts: bool,
    wrong_translation: bool,
    wrong_destination: bool,
    missing_ack: bool,
    wrong_host: bool,
    wrong_parent: bool,
    size: Option<u64>,
    deny_share: bool,
    name_taken: bool,
    truncated: bool,
    interrupted: bool,
}

impl Transfers {
    pub(super) fn handle(
        &mut self,
        path: &str,
        req: &Value,
        sent: &mut Vec<Value>,
    ) -> Option<Value> {
        let method = req["method"].as_str().unwrap();
        let body: Value = req["body"]
            .as_str()
            .and_then(|b| serde_json::from_str(b).ok())
            .unwrap_or_default();
        if path.ends_with("/consumptionhorizons") {
            assert_eq!(method, "GET");
            return if self.no_receipts {
                response(403, json!({}))
            } else {
                response(
                    200,
                    json!({"consumptionhorizons":[
                        {"id":"8:orgid:user-a","consumptionhorizon":"1800000000000;1800000000000;100"},
                        {"id":"8:orgid:user-b","consumptionhorizon":"1800000000000;1800000001000;100"}
                    ]}),
                )
            };
        }
        if path.contains("/messages/languages/") {
            assert_eq!(method, "POST");
            assert_eq!(req["headers"]["x-ms-on-demand-translation"], "true");
            let id = if self.wrong_translation {
                json!("other")
            } else {
                body[0]["id"].clone()
            };
            return response(
                200,
                json!([{"id":id,"resultCode":"Success","translatedContent":"<p>Przykład</p>"}]),
            );
        }
        if path.ends_with("/messages/forward") {
            assert_eq!(method, "POST");
            let mut mutation = req.clone();
            mutation["body"] = body.clone();
            sent.push(mutation);
            if self.missing_ack {
                return response(503, Value::Null);
            }
            if body["targetThreadIds"][0] == "48:notes" {
                return response(
                    207,
                    json!([{"statusCode":201,
                    "threadId":"19:teamsstream_notes_fixture@thread.v2","messageId":"copy"}]),
                );
            }
            let thread = if self.wrong_destination {
                json!(OTHER)
            } else {
                body["targetThreadIds"][0].clone()
            };
            return response(
                207,
                json!([{"statusCode":201,"threadId":thread,"messageId":"m1"}]),
            );
        }
        if path.ends_with("/filesFolder") {
            return response(
                200,
                json!({"id":"folder","name":"General","parentReference":{"driveId":"b!drive"}}),
            );
        }
        if method == "GET"
            && (path.contains("/drive/root:/Microsoft Teams Chat Files/")
                || path.contains("/items/folder:/"))
        {
            return response(
                if self.name_taken && path.ends_with("/test.txt") {
                    200
                } else {
                    404
                },
                json!({}),
            );
        }
        if path.contains("/shares/") && path.ends_with("/driveItem") {
            assert_eq!(method, "GET");
            let url = if self.wrong_host {
                "https://example.org/file".into()
            } else {
                format!("{DRIVE}/download?sig=private")
            };
            return response(
                200,
                json!({"name":"test.txt","size":self.size.unwrap_or(5),"@microsoft.graph.downloadUrl":url}),
            );
        }
        if path.ends_with("/download") {
            assert_eq!(req["anonymous"], true);
            assert_eq!(req["binary"], true);
            assert_eq!(req["transferLimit"], MAX_FILE_BYTES);
            let data = if self.truncated { "YQ==" } else { PAYLOAD };
            return response(200, json!({"base64":data,"contentType":"text/plain"}));
        }
        if path.ends_with(":/createUploadSession")
            || path.starts_with(DRIVE)
            || path.contains("/items/item")
        {
            let mut mutation = req.clone();
            mutation["body"] = body.clone();
            sent.push(mutation);
            if path.ends_with(":/createUploadSession") {
                assert_eq!(method, "POST");
                assert_eq!(body["item"]["@microsoft.graph.conflictBehavior"], "fail");
                let upload = if self.wrong_host {
                    "https://example.org/upload".into()
                } else {
                    format!("{DRIVE}/upload?sig=private")
                };
                return response(200, json!({"uploadUrl":upload}));
            }
            if path.ends_with("/upload") {
                assert_eq!(req["anonymous"], true);
                assert!(req["transferLimit"].as_u64().is_some());
                if method == "DELETE" {
                    return response(204, Value::Null);
                }
                assert_eq!(method, "PUT");
                assert_eq!(req["headers"]["Content-Range"], "bytes 0-4/5");
                assert_eq!(req["bodyBase64"], PAYLOAD);
                if self.interrupted {
                    return response(503, Value::Null);
                }
                return response(
                    201,
                    json!({"id":"item","name":"test.txt","size":5,"parentReference":{"driveId":"b!drive",
                    "id":if self.wrong_parent {"other"} else {"folder"}},
                    "eTag":"{guid},1","webUrl":format!("{DRIVE}/test.txt")}),
                );
            }
            if path.ends_with("/invite") {
                assert_eq!(method, "POST");
                assert_eq!(body["roles"], json!(["read"]));
                assert_eq!(body["recipients"], json!([{"objectId":"user-b"}]));
                assert_eq!(body["sendInvitation"], false);
                assert_eq!(body["requireSignIn"], true);
                return response(if self.deny_share { 207 } else { 200 }, json!({}));
            }
            assert_eq!(method, "DELETE");
            assert_eq!(req["headers"]["If-Match"], "{guid},1");
            return response(204, Value::Null);
        }
        None
    }
}

fn forward(key: &str, src: &str, dest: &str, ids: &[&str], root: Option<&str>) -> Intent {
    Intent::ForwardMessages(crate::operations::Forward {
        idempotency_key: key.into(),
        source_conversation_id: src.into(),
        conversation_id: dest.into(),
        message_ids: ids.iter().map(|s| s.to_string()).collect(),
        source_thread_root_id: root.map(str::to_owned),
        comment: Some("**For review**".into()),
    })
}

fn upload(key: &str, id: &str) -> Intent {
    Intent::UploadFile(crate::operations::Upload {
        idempotency_key: key.into(),
        conversation_id: id.into(),
        thread_root_id: None,
        name: "test.txt".into(),
        data_base64: PAYLOAD.into(),
        text: Some("File".into()),
    })
}

fn download(id: &str, key: &str) -> Read {
    Read::Download(DownloadRequest {
        conversation_id: CHAT.into(),
        message_id: id.into(),
        thread_root_id: None,
        file_id: key.into(),
    })
}

#[tokio::test]
async fn receipts_only_query_horizons_for_own_chat_messages_and_preserve_unknown() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    let read = || {
        Read::Receipts(ReceiptRequest {
            conversation_id: CHAT.into(),
            message_id: "m1".into(),
        })
    };
    fake.service(|s| s.messages.get_mut("m1").unwrap()["from"] = json!("8:orgid:user-b"));
    assert_eq!(manager.read(read()).await.unwrap()["state"], "unknown");
    assert!(
        !fake
            .0
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|url| url.ends_with("/consumptionhorizons"))
    );
    fake.service(|s| {
        s.messages.insert("m1".into(), raw("m1", "Body"));
    });
    let result = manager.read(read()).await.unwrap();
    assert_eq!(result["state"], "read");
    assert_eq!(result["total_others"], 1);
    assert_eq!(result["readers"][0]["name"], "Alex");
    assert!(!result.to_string().contains("horizon"));
    fake.service(|s| s.transfers.no_receipts = true);
    assert_eq!(manager.read(read()).await.unwrap()["state"], "unknown");
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn translation_uses_the_exact_channel_reply_and_on_demand_mode() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    let read = |id: &str, root: Option<&str>| {
        Read::Translate(Translate {
            conversation_id: id.into(),
            message_id: if id == CHAT { "m1".into() } else { "11".into() },
            thread_root_id: root.map(str::to_owned),
            to_language: "pl-PL".into(),
        })
    };
    let count = fake.calls();
    assert_eq!(
        manager.read(read(CHANNEL, None)).await,
        Err(Failure::ThreadRootRequired)
    );
    assert_eq!(
        manager.read(read(OTHER, None)).await,
        Err(Failure::AccessDenied)
    );
    assert_eq!(fake.calls(), count);
    let response = manager.read(read(CHANNEL, Some("10"))).await.unwrap();
    assert_eq!(response["text"], "Przykład");
    assert_eq!(response["to_language"], "pl");
    assert!(
        fake.0
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|url| url.ends_with("/10/messages/languages/pl"))
    );
    assert_eq!(
        manager.read(read(CHAT, None)).await.unwrap()["status"],
        "translated"
    );
    fake.service(|s| s.transfers.wrong_translation = true);
    assert_eq!(
        manager.read(read(CHAT, None)).await,
        Err(Failure::TargetChanged)
    );
    assert!(fake.sent().is_empty());
}

#[tokio::test]
async fn forward_with_an_empty_comment_shows_the_source_excerpt_in_the_queue() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHANNEL), &[Send, Permission::Forward], false).await;
    let Intent::ForwardMessages(mut request) = forward("blank", CHAT, CHANNEL, &["m1"], None)
    else {
        unreachable!()
    };
    request.comment = Some(String::new());
    manager
        .submit(Intent::ForwardMessages(request))
        .await
        .unwrap();
    assert_eq!(manager.review_queue().unwrap()[0]["context"], "Before");
}

#[tokio::test]
async fn forward_needs_both_scopes_and_binds_message_versions_and_recipients() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHANNEL), &[Send, Permission::Forward], false).await;
    let request = |key| forward(key, CHAT, CHANNEL, &["m1", "earlier"], None);
    let count = fake.calls();
    for (input, failure) in [
        (
            forward("denied", OTHER, CHANNEL, &["m1"], None),
            Failure::AccessDenied,
        ),
        (
            forward("target", CHANNEL, CHAT, &["10"], None),
            Failure::AccessDenied,
        ),
        (
            forward("empty", CHAT, CHANNEL, &[], None),
            Failure::InvalidRequest,
        ),
        (
            forward("duplicate", CHAT, CHANNEL, &["m1", "m1"], None),
            Failure::InvalidRequest,
        ),
        (
            forward("many", CHAT, CHANNEL, &["1", "2", "3", "4", "5", "6"], None),
            Failure::InvalidRequest,
        ),
    ] {
        assert_eq!(manager.submit(input).await, Err(failure));
    }
    assert_eq!(count, fake.calls());
    fake.service(|s| {
        let mut earlier = raw("earlier", "Older");
        earlier["originalarrivaltime"] = json!("2026-01-01T10:00:00Z");
        s.messages.insert("earlier".into(), earlier);
    });
    manager.submit(request("review")).await.unwrap();
    let review = manager.review().unwrap().unwrap();
    assert_eq!(
        review["target"]["destination"]["source"]["messages"][0]["message_id"],
        "earlier"
    );
    fake.service(|s| s.messages.get_mut("m1").unwrap()["content"] = json!("changed"));
    assert_eq!(
        decide(&manager, &review, true).await,
        Err(Failure::TargetChanged)
    );
    assert!(fake.sent().is_empty());
    manager.submit(request("fresh")).await.unwrap();
    let review = manager.review().unwrap().unwrap();
    let result = decide(&manager, &review, true).await.unwrap();
    assert_eq!(result["state"], "succeeded");
    assert_eq!(result["thread_root_id"], "m1");
    assert_eq!(
        fake.sent()[0]["body"]["messageIds"],
        json!(["earlier", "m1"])
    );
    assert_eq!(fake.sent()[0]["body"]["targetThreadIds"], json!([CHANNEL]));
    assert_eq!(
        manager.submit(request("fresh")).await.unwrap()["operation_id"],
        result["operation_id"]
    );
    assert_eq!(fake.sent().len(), 1);
    menu::edit(
        &manager,
        crate::PermissionChange {
            chats: Some(Access::None),
            ..Default::default()
        },
    );
    assert_eq!(
        manager
            .operation(result["operation_id"].as_str().unwrap())
            .await,
        Err(Failure::AccessDenied)
    );
}

#[tokio::test]
async fn forward_never_retargets_or_retries_an_uncertain_reply() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send, Permission::Forward], true).await;
    fake.service(|s| s.transfers.wrong_destination = true);
    for _ in 0..2 {
        let v = manager
            .submit(forward("once", CHANNEL, CHAT, &["11"], Some("10")))
            .await
            .unwrap();
        assert_eq!(v["state"], "unknown");
        assert!(!v.to_string().contains(OTHER));
    }
    let sent = fake.sent();
    assert_eq!(sent.len(), 1);
    assert!(
        sent[0]["url"]
            .as_str()
            .unwrap()
            .ends_with("%3Bmessageid%3D10/messages/forward")
    );
}

#[tokio::test]
async fn notes_alias_needs_the_new_copy_in_the_granted_stream_and_the_right_source() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    let notes = "48:notes";
    menu::edit(
        &manager,
        crate::PermissionChange {
            chats: Some(Access::Selected([notes.to_owned()].into())),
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
    grant(&manager, Some(notes), &[Send, Permission::Forward], true).await;
    let req = |key| forward(key, notes, notes, &["m1"], None);
    let missing = manager.submit(req("missing")).await.unwrap();
    assert_eq!(missing["state"], "unknown");
    let mut copy = raw(
        "copy",
        r#"<blockquote itemtype="http://schema.skype.com/Forward"><p>Body</p></blockquote>"#,
    );
    copy["properties"]["originalMessageContext"] =
        json!({"messageId":"other","originalThreadId":notes});
    fake.service(|s| s.messages.insert("copy".into(), copy.clone()));
    assert_eq!(
        manager.submit(req("wrong")).await.unwrap()["state"],
        "unknown"
    );
    copy["properties"]["originalMessageContext"]["messageId"] = json!("m1");
    fake.service(|s| s.messages.insert("copy".into(), copy));
    let result = manager.submit(req("valid")).await.unwrap();
    assert_eq!(result["state"], "succeeded");
    assert_eq!(result["conversation_id"], notes);
    assert_eq!(result["message_id"], "copy");
    assert_eq!(result["cache_pending"], false);
    assert!(
        !fake
            .0
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|url| url.contains("teamsstream_notes"))
    );
}

#[tokio::test]
async fn a_lost_forward_response_can_be_reconciled_by_client_id_without_a_second_post() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send, Permission::Forward], true).await;
    fake.service(|s| s.transfers.missing_ack = true);
    let action = || forward("lost", CHANNEL, CHAT, &["10"], None);
    let first = manager.submit(action()).await.unwrap();
    assert_eq!(first["state"], "unknown");
    let client = fake.sent()[0]["body"]["additionalMessage"]["clientmessageid"].clone();
    assert!(client.is_string());
    let mut row = raw("delivered", "Forwarded");
    row["clientmessageid"] = client;
    fake.service(|s| s.messages.insert("delivered".into(), row));
    let result = manager
        .operation(first["operation_id"].as_str().unwrap())
        .await
        .unwrap();
    assert_eq!(result["state"], "succeeded");
    assert_eq!(result["message_id"], "delivered");
    assert_eq!(
        manager.submit(action()).await.unwrap()["state"],
        "succeeded"
    );
    assert_eq!(fake.sent().len(), 1);
}

async fn allow_forwards(manager: &Arc<Manager>) {
    grant(manager, Some(CHAT), &[Send, Permission::Forward], true).await;
}

#[tokio::test]
async fn interrupted_browser_resume_locks_edits_but_preserves_owner_consent() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    allow_forwards(&manager).await;
    manager.shutdown().await.unwrap();
    let manager = fake.manager(&dir);
    fake.0.lock().unwrap().closed = true;
    assert_eq!(manager.read(Read::Me).await, Err(Failure::BrowserClosed));
    assert!(
        manager
            .settings()
            .review_exceptions
            .contains(&crate::ReviewGroup::Forward)
    );

    fake.0.lock().unwrap().closed = false;
    let request = forward("after-resume", CHANNEL, CHAT, &["10"], None);
    assert_eq!(manager.submit(request).await.unwrap()["state"], "succeeded");
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_offline_read_discards_pending_writes_before_resume() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Permission::Send], false).await;
    let proposal = manager.submit(write("pending", "Review")).await.unwrap();
    assert_eq!(proposal["state"], "pending_review");
    let ticket = manager.review().unwrap().unwrap();
    allow_forwards(&manager).await;
    fake.0
        .lock()
        .unwrap()
        .answers
        .push_back(("/v1.0/me?".into(), 503, Value::Null));
    assert_eq!(manager.read(Read::Me).await, Err(Failure::Offline));
    assert!(
        manager
            .settings()
            .review_exceptions
            .contains(&crate::ReviewGroup::Forward)
    );
    manager.read(Read::Me).await.unwrap();
    assert_eq!(
        decide(&manager, &ticket, true).await,
        Err(Failure::ReviewExpired)
    );
    let request = forward("after-offline", CHANNEL, CHAT, &["10"], None);
    assert_eq!(manager.submit(request).await.unwrap()["state"], "succeeded");
    assert_eq!(fake.sent().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn expired_login_after_a_forward_preserves_consent_and_receipt() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    allow_forwards(&manager).await;
    let action = |key| forward(key, CHANNEL, CHAT, &["10"], None);
    let receipt = manager.submit(action("once")).await.unwrap();
    assert_eq!(receipt["state"], "succeeded");
    assert!(
        manager
            .settings()
            .review_exceptions
            .contains(&crate::ReviewGroup::Forward)
    );

    // Both the first identity check and the ordinary session retry require sign-in.
    for _ in 0..2 {
        fake.0
            .lock()
            .unwrap()
            .answers
            .push_back(("/v1.0/me?".into(), 401, Value::Null));
    }
    let read = Read::Message(input(json!({
        "conversation_id":CHAT,"message_id":receipt["message_id"]
    })));
    assert_eq!(manager.read(read).await, Err(Failure::LoginRequired));
    assert_eq!(manager.status()["state"], "login_required");
    assert!(
        manager
            .settings()
            .review_exceptions
            .contains(&crate::ReviewGroup::Forward)
    );
    assert_eq!(
        manager.submit(action("once")).await,
        Err(Failure::LoginRequired)
    );

    manager
        .owner(login(), CancellationToken::new())
        .await
        .unwrap();
    let op_id = receipt["operation_id"].as_str().unwrap();
    assert_eq!(manager.operation(op_id).await.unwrap(), receipt);
    assert_eq!(manager.submit(action("once")).await.unwrap(), receipt);
    assert_eq!(
        manager.submit(action("new")).await.unwrap()["state"],
        "succeeded"
    );
    assert_eq!(fake.sent().len(), 2);
}

#[test]
fn upload_requires_a_plain_name_and_bounded_base64() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let Intent::UploadFile(mut file) = upload("validate", CHAT) else {
        unreachable!()
    };
    for name in [
        "",
        ".",
        "..",
        "/tmp/file",
        "file/child",
        "C:\\file",
        "a\nb",
        "trailing ",
        "a?b",
    ] {
        file.name = name.into();
        assert_eq!(file.bytes(), Err(Failure::InvalidRequest));
    }
    file.name = "report.txt".into();
    for data in ["", "AA!", "data:text/plain;base64,aGVsbG8="] {
        file.data_base64 = data.into();
        assert_eq!(file.bytes(), Err(Failure::InvalidRequest));
    }
    file.data_base64 = STANDARD.encode(vec![0; MAX_FILE_BYTES]);
    assert_eq!(file.bytes().unwrap().len(), MAX_FILE_BYTES);
    file.data_base64 = STANDARD.encode(vec![0; MAX_FILE_BYTES + 1]);
    assert_eq!(file.bytes(), Err(Failure::ResponseTooLarge));
}

#[tokio::test]
async fn file_review_binds_name_and_digest_then_shares_only_with_actual_chat_members() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send, Permission::Upload], false).await;
    manager.submit(upload("file", CHAT)).await.unwrap();
    let preview = manager.review().unwrap().unwrap();
    assert!(!preview.to_string().contains(PAYLOAD));
    assert_eq!(
        preview["target"]["destination"]["file"]["sha256"],
        hash("hello")
    );
    assert!(fake.sent().is_empty());
    fake.service(|s| s.transfers.name_taken = true);
    assert_eq!(
        decide(&manager, &preview, true).await,
        Err(Failure::TargetChanged)
    );
    assert!(fake.sent().is_empty());
    manager.submit(upload("renamed", CHAT)).await.unwrap();
    let renamed = manager.review().unwrap().unwrap();
    assert_eq!(
        renamed["target"]["destination"]["file"]["name"],
        "test 1.txt"
    );
    assert_eq!(manager.review_queue().unwrap()[0]["context"], "test 1.txt");
    assert_eq!(
        decide(&manager, &renamed, false).await.unwrap()["state"],
        "rejected"
    );
    fake.service(|s| s.transfers.name_taken = false);
    manager.submit(upload("roster", CHAT)).await.unwrap();
    let ticket = manager.review().unwrap().unwrap();
    fake.service(|s| s.extra_member = true);
    assert_eq!(
        decide(&manager, &ticket, true).await,
        Err(Failure::TargetChanged)
    );
    assert!(fake.sent().is_empty());
    fake.service(|s| s.extra_member = false);
    manager.submit(upload("fresh", CHAT)).await.unwrap();
    let ticket = manager.review().unwrap().unwrap();
    let result = decide(&manager, &ticket, true).await.unwrap();
    assert_eq!(result["state"], "succeeded");
    assert_eq!(result["cache_pending"], false);
    let sent = fake.sent();
    assert_eq!(sent.len(), 4);
    let files: Value =
        serde_json::from_str(sent[3]["body"]["properties"]["files"].as_str().unwrap()).unwrap();
    assert_eq!(files[0]["fileName"], "test.txt");
    let msg = result["message_id"].as_str().unwrap();
    let view = message(&manager, msg).await;
    let key = view["message"]["attachments"][0]["file_id"]
        .as_str()
        .unwrap();
    assert!(!view.to_string().contains("sharepoint.com"));
    assert_eq!(
        manager.read(download(msg, key)).await,
        Err(Failure::AccessDenied)
    );
    grant(&manager, Some(CHAT), &[Permission::Download], false).await;
    assert_eq!(
        manager.read(download("m1", key)).await,
        Err(Failure::NotFound)
    );
    let bytes = manager.read(download(msg, key)).await.unwrap();
    assert_eq!(bytes["data_base64"], PAYLOAD);
    assert_eq!(bytes["sha256"], hash("hello"));
    assert!(!bytes.to_string().contains("sig="));
    fake.service(|s| s.transfers.truncated = true);
    assert_eq!(
        manager.read(download(msg, key)).await,
        Err(Failure::CapabilityUnavailable)
    );
    fake.service(|s| s.transfers.size = Some(MAX_FILE_BYTES as u64 + 1));
    assert_eq!(
        manager.read(download(msg, key)).await,
        Err(Failure::ResponseTooLarge)
    );
    fake.service(|s| {
        s.transfers.size = None;
        s.transfers.wrong_host = true;
    });
    assert_eq!(
        manager.read(download(msg, key)).await,
        Err(Failure::CapabilityUnavailable)
    );
    fake.service(|s| s.messages.get_mut(msg).unwrap()["content"] = json!("Edited"));
    assert_eq!(
        manager.read(download(msg, key)).await,
        Err(Failure::NotFound)
    );
}

#[tokio::test]
async fn rejected_share_rolls_back_only_the_created_revision_and_lost_commit_never_retries() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send, Permission::Upload], true).await;
    fake.service(|s| s.transfers.deny_share = true);
    let failed = manager.submit(upload("deny", CHAT)).await.unwrap();
    assert_eq!(failed["state"], "failed");
    assert_eq!(fake.sent().len(), 4);
    assert_eq!(fake.sent()[3]["method"], "DELETE");
    fake.service(|s| {
        s.transfers.interrupted = true;
        s.transfers.deny_share = false;
    });
    for _ in 0..2 {
        let result = manager.submit(upload("lost", CHAT)).await.unwrap();
        assert_eq!(result["state"], "unknown");
        assert_eq!(result["file_may_remain"], true);
    }
    assert_eq!(
        fake.sent().iter().filter(|v| v["method"] == "PUT").count(),
        2
    );
    assert!(
        !fake
            .sent()
            .iter()
            .any(|v| v["url"].as_str().unwrap().ends_with("/messages"))
    );
}

#[tokio::test]
async fn channel_upload_uses_the_verified_folder_without_inviting_users() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHANNEL), &[Send, Permission::Upload], true).await;
    let result = manager.submit(upload("post", CHANNEL)).await.unwrap();
    assert_eq!(result["state"], "succeeded");
    let sent = fake.sent();
    assert_eq!(sent.len(), 3);
    assert!(
        sent[0]["url"]
            .as_str()
            .unwrap()
            .contains("/items/folder:/test.txt:/createUploadSession")
    );
    assert_eq!(sent[2]["body"]["attachments"][0]["name"], "test.txt");
    // The test service acknowledges the post but has no matching attachment
    // on the next read. An acknowledgement alone cannot refresh the cache.
    assert_eq!(result["cache_pending"], true);
    let Intent::UploadFile(mut reply) = upload("reply", CHANNEL) else {
        unreachable!()
    };
    reply.thread_root_id = Some("10".into());
    let result = manager.submit(Intent::UploadFile(reply)).await.unwrap();
    assert_eq!(result["state"], "succeeded");
    assert_eq!(result["thread_root_id"], "10");
    assert!(
        fake.sent()[5]["url"]
            .as_str()
            .unwrap()
            .ends_with("/messages/10/replies")
    );
    fake.service(|s| s.transfers.wrong_parent = true);
    let result = manager.submit(upload("moved", CHANNEL)).await.unwrap();
    assert_eq!(result["state"], "unknown");
    assert_eq!(result["file_may_remain"], true);
    assert_eq!(fake.sent().len(), 8);
    fake.service(|s| s.transfers.wrong_host = true);
    let result = manager.submit(upload("unsafe", CHANNEL)).await.unwrap();
    assert_ne!(result["state"], "succeeded");
    assert!(
        !fake
            .0
            .lock()
            .unwrap()
            .calls
            .iter()
            .any(|url| url.contains("example.org"))
    );
}

#[tokio::test]
async fn disjoint_send_and_upload_grants_never_create_a_file() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHAT), &[Send], true).await;
    grant(&manager, Some(CHANNEL), &[Permission::Upload], true).await;
    assert_eq!(
        manager.submit(upload("blocked", CHANNEL)).await,
        Err(Failure::AccessDenied)
    );
    assert!(fake.sent().is_empty());
    assert_eq!(fake.service(|s| s.uploads), 0);
    edit(
        &manager,
        crate::PermissionChange {
            send_chats: Some(Access::None),
            ..Default::default()
        },
    );
    assert!(manager.settings().review_exceptions.is_empty());
    assert!(
        manager
            .settings()
            .grant(Permission::Upload, Some(CHANNEL))
            .is_some()
    );
    grant(&manager, Some(CHANNEL), &[Send], true).await;
    assert_eq!(
        manager.submit(upload("fresh", CHANNEL)).await.unwrap()["state"],
        "succeeded"
    );
    assert_eq!(fake.sent().len(), 3);
}

#[tokio::test]
async fn revoking_send_during_upload_setup_prevents_the_first_byte_even_after_regrant() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let manager = fake.writable(&dir).await;
    grant(&manager, Some(CHANNEL), &[Send, Permission::Upload], true).await;
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_upload = Some(hold.clone());
    let in_flight = tokio::spawn({
        let manager = manager.clone();
        async move { manager.submit(upload("paused", CHANNEL)).await }
    });
    fake.until(|s| s.hold_upload.is_none()).await;
    for scope in [Access::None, Access::Selected([CHANNEL.into()].into())] {
        edit(
            &manager,
            crate::PermissionChange {
                send_channels: Some(scope),
                ..Default::default()
            },
        );
    }
    hold.notify_one();
    let outcome = in_flight.await.unwrap().unwrap();
    assert_eq!(outcome["state"], "expired");
    assert_eq!(outcome["error"], "access_denied");
    let id = outcome["operation_id"].as_str().unwrap();
    assert_eq!(manager.operation(id).await.unwrap(), outcome);
    assert_eq!(
        manager.submit(upload("paused", CHANNEL)).await.unwrap(),
        outcome
    );
    // Dropping Graph's pending upload asynchronously deletes the empty session.
    fake.until(|s| s.service.as_ref().unwrap().sent.len() >= 2)
        .await;
    let sent = fake.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1]["method"], "DELETE");
    assert!(
        sent.iter()
            .all(|request| request["bodyBase64"].as_str().is_none_or(str::is_empty))
    );
    assert!(
        sent[0]["url"]
            .as_str()
            .unwrap()
            .ends_with(":/createUploadSession")
    );
}

#[tokio::test(start_paused = true)]
async fn revoking_send_after_the_start_deadline_still_prevents_file_publication() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Send, Permission::Upload], true).await;
    let setup = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_upload = Some(setup.clone());
    let request = server.submit(upload("interrupted", CHAT));
    tokio::pin!(request);
    assert!(futures_util::poll!(&mut request).is_pending());
    fake.until(|script| script.hold_upload.is_none()).await;
    tokio::time::advance(Duration::from_secs(22)).await;

    let identity = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_identity = Some(identity.clone());
    setup.notify_one();
    fake.until(|script| script.hold_identity.is_none()).await;
    tokio::time::advance(Duration::from_secs(13)).await;
    for scope in [Access::None, Access::Selected([CHAT.into()].into())] {
        edit(
            &server,
            crate::PermissionChange {
                send_chats: Some(scope),
                ..Default::default()
            },
        );
    }
    identity.notify_one();
    let result = request.await.unwrap();
    assert_eq!(result["state"], "unknown");
    assert_eq!(result["error"], "delivery_unknown");
    assert_eq!(result["file_may_remain"], true);
    assert_eq!(
        server.submit(upload("interrupted", CHAT)).await.unwrap(),
        result
    );
    let writes = fake.sent();
    assert_eq!(writes.len(), 2);
    assert_eq!(writes[0]["method"], "POST");
    assert_eq!(writes[1]["method"], "PUT");
}

#[tokio::test]
async fn stopping_during_upload_setup_preserves_cancellation_on_retry() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Send, Permission::Upload], true).await;
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_upload = Some(hold.clone());
    let (_, owner) = menu::launch(&server).await;
    let request = server.submit(upload("stop", CHAT));
    tokio::pin!(request);
    assert!(futures_util::poll!(&mut request).is_pending());
    fake.until(|script| script.hold_upload.is_none()).await;
    crate::control::owner_request::<()>(&server.profile, &OwnerCommand::Stop)
        .await
        .unwrap();
    owner.abort();
    hold.notify_one();
    assert_eq!(request.await, Err(Failure::AccessDenied));
    let recovered = server.submit(upload("stop", CHAT)).await.unwrap();
    assert_eq!(recovered["state"], "expired");
    assert_eq!(recovered["error"], "request_cancelled");
    assert!(fake.sent().iter().all(|request| request["method"] != "PUT"));
}

#[tokio::test]
async fn revocation_after_an_inline_image_upload_preserves_a_partial_outcome() {
    let directory = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.writable(&directory).await;
    grant(&server, Some(CHAT), &[Send], true).await;
    let client = super::client::connect(&server).await;
    let arguments = json!({"conversation_id":CHAT,"text":"Pictures","idempotency_key":"images",
        "images":[{"mime_type":"image/png","data_base64":png()},
                  {"mime_type":"image/png","data_base64":png()}]});
    let hold = Arc::new(Notify::new());
    fake.0.lock().unwrap().hold_upload = Some(hold.clone());
    let request = super::client::start_call(&client, "write_message", arguments.clone()).await;
    fake.until(|script| script.hold_upload.is_none()).await;
    edit(
        &server,
        crate::PermissionChange {
            send_chats: Some(Access::None),
            ..Default::default()
        },
    );
    grant(&server, Some(CHAT), &[Send], true).await;
    hold.notify_one();
    let result = super::client::answer(request).await;
    assert_eq!(result["state"], "unknown", "{result}");
    assert_eq!(result["error"], "delivery_unknown");
    assert_eq!(
        super::client::call(&client, "write_message", arguments).await,
        result
    );
    assert_eq!(fake.service(|service| service.uploads), 1);
    assert!(fake.sent().is_empty());
}
