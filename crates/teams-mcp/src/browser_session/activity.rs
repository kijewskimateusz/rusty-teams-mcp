use super::history::{CHANNEL, post};
use super::*;
use crate::profile::ActivityAccess;
use crate::requests::{Item, Notification};

const FEED: &str = "/conversations/48%3Anotifications";

pub(super) async fn grant(manager: &Manager, access: ActivityAccess) {
    manager
        .owner(
            OwnerCommand::Access {
                activity: Some(access),
                saved: None,
                chats: None,
                channels: None,
            },
            CancellationToken::new(),
        )
        .await
        .unwrap();
}

fn entry(id: &str, kind: &str, thread: &str, time: i64) -> Value {
    json!({"id":id,"version":time.to_string(),"properties":{"isread":"false","activity":{
        "activityId":"other-identifier","activityType":kind,"activityTimestamp":time.to_string(),
        "sourceThreadId":thread,"sourceMessageId":"reply","sourceReplyChainId":"post",
        "messagePreview":format!("preview {id}"),"customTapAction":"private"
    }}})
}

fn link(n: usize) -> String {
    format!(
        "{}api/chatsvc/emea/v1/users/ME{FEED}/messages?syncState={n}",
        App::Teams.start_url(false)
    )
}

fn list(value: Value) -> Read {
    Read::Notifications(serde_json::from_value(value).unwrap())
}
fn one(id: &str) -> Read {
    Read::Notification(Notification {
        notification_id: id.into(),
    })
}

fn horizons(fake: &Fake) {
    fake.answer(FEED,json!({"properties":{"consumptionhorizon":"2000;10;0","consumptionHorizonBookmark":"0;1000;0"}}));
}

#[tokio::test]
async fn mention_opens_its_exact_reply_without_listener_or_acknowledgement() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.signed_in(&dir).await;
    let calls = fake.calls();
    assert_eq!(
        server.read(list(json!({}))).await,
        Err(Failure::AccessDenied)
    );
    assert_eq!(server.read(one("notice")).await, Err(Failure::AccessDenied));
    assert_eq!(calls, fake.calls());
    grant(&server, ActivityAccess::Scoped).await;
    let mention = entry("notice", "mention", CHANNEL, 3100);
    horizons(&fake);
    fake.answer(
        "/messages?",
        json!({"messages":[
            entry("hidden","mention",OTHER,4200),entry("unlinked","thirdParty","",4100),
            mention.clone(),entry("another","reactionInChat",CHAT,3000)
        ]}),
    );
    let feed = server
        .read(list(
            json!({"kinds":["mention"],"unread_only":true,"since":"1970-01-01T00:00:03Z"}),
        ))
        .await
        .unwrap();
    assert_eq!(feed["items"].as_array().unwrap().len(), 1);
    let view = &feed["items"][0];
    assert_eq!(view["notification_id"], "notice");
    assert_eq!(
        view["target"],
        json!({"conversation_id":CHANNEL,"message_id":"reply","thread_root_id":"post"})
    );
    assert_eq!(feed["bell_count"], 1);
    for marker in ["hidden", "unlinked", "other-identifier", "private"] {
        assert!(!feed.to_string().contains(marker));
    }
    horizons(&fake);
    fake.answer("/messages/notice?", mention);
    let single = server.read(one("notice")).await.unwrap();
    assert_eq!(&single["notification"], view);
    let message: Item = serde_json::from_value(view["target"].clone()).unwrap();
    fake.answer(
        "/messages/post/replies/reply",
        post("reply", "the right reply"),
    );
    let data = server.read(Read::Message(message)).await.unwrap();
    assert_eq!(data["message"]["text"], "the right reply");
    fake.done();
    assert_eq!(fake.0.lock().unwrap().starts, 0);
}

#[tokio::test]
async fn read_bookmark_bell_and_grants_are_independent() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.signed_in(&dir).await;
    grant(&server, ActivityAccess::Scoped).await;
    let mut flagged = entry("flagged", "replyInChat", CHAT, 3200);
    flagged["properties"]["isread"] = json!("true");
    horizons(&fake);
    fake.answer(
        "/messages?",
        json!({"messages":[
            entry("bookmarked","likeInChat",CHAT,900),
            entry("seen","replyToReply",CHAT,1900),
            entry("fresh","follow",CHANNEL,3000), flagged
        ]}),
    );
    let data = server.read(list(json!({}))).await.unwrap();
    let rows = &data["items"];
    assert_eq!(data["bell_count"], 1);
    assert_eq!(rows[0]["read"], true);
    assert_eq!(rows[1]["kind"], "follow");
    assert_eq!(rows[2]["read"], false);
    assert_eq!(rows[2]["counts_for_bell"], false);
    assert_eq!(
        rows[2]["target"],
        json!({"conversation_id":CHAT,"message_id":"reply"})
    );
    assert_eq!(rows[3]["read"], true);
    assert_eq!(rows[3]["kind"], "reaction");
    grant(&server, ActivityAccess::IncludingGeneral).await;
    horizons(&fake);
    let mut app = entry("app", "msGraph", "", 3900);
    app["properties"]["activity"]
        .as_object_mut()
        .unwrap()
        .remove("sourceMessageId");
    app["properties"]["activity"]
        .as_object_mut()
        .unwrap()
        .remove("sourceReplyChainId");
    fake.answer("/messages?",json!({"messages":[app,entry("unresolved","thirdParty","",3100),entry("unknown","mention","",3000),entry("hidden","msGraph",OTHER,4100)]}));
    let data = server.read(list(json!({}))).await.unwrap();
    assert_eq!(data["items"].as_array().unwrap().len(), 1);
    assert_eq!(data["items"][0]["kind"], "app");
    assert!(data["items"][0]["target"].is_null());
    horizons(&fake);
    fake.answer("/messages/denied?", entry("denied", "mention", OTHER, 5000));
    assert_eq!(server.read(one("denied")).await, Err(Failure::AccessDenied));
    fake.done();
}

#[tokio::test]
async fn filtered_feed_resumes_beyond_three_pages_and_rejects_foreign_continuations() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.signed_in(&dir).await;
    grant(&server, ActivityAccess::Scoped).await;
    horizons(&fake);
    for i in 1..=3 {
        fake.answer("/messages?",json!({"messages":[entry("hidden","mention",OTHER,8800)],"_metadata":{"backwardLink":link(i)}}));
    }
    let first = server
        .read(list(json!({"conversation_id":CHAT})))
        .await
        .unwrap();
    assert_eq!(first["partial"], true);
    assert_eq!(first["items"], json!([]));
    assert_eq!(first["bell_count"], 0);
    assert!(!first.to_string().contains("syncState"));
    let cursor = &first["next_cursor"];
    let calls = fake.calls();
    assert_eq!(
        server
            .read(list(json!({"conversation_id":CHANNEL,"cursor":cursor})))
            .await,
        Err(Failure::CursorExpired)
    );
    assert_eq!(fake.calls(), calls);
    fake.answer("syncState=3",json!({"messages":[entry("first","mentionInChat",CHAT,2800),entry("second","reply",CHAT,2600)],
        "_metadata":{"backwardLink":link(4).replace("48%3Anotifications","48%3Anotes")}}));
    let more = server
        .read(list(
            json!({"conversation_id":CHAT,"limit":1,"cursor":cursor}),
        ))
        .await
        .unwrap();
    assert_eq!(more["items"][0]["notification_id"], "first");
    let last = server
        .read(list(
            json!({"conversation_id":CHAT,"cursor":more["next_cursor"]}),
        ))
        .await
        .unwrap();
    assert_eq!(last["items"][0]["notification_id"], "second");
    assert_eq!(last["warnings"], json!(["continuation_unavailable"]));
    assert!(last["next_cursor"].is_null());
    fake.done();
    assert!(
        fake.0
            .lock()
            .unwrap()
            .calls
            .iter()
            .all(|url| !url.contains("syncState=4"))
    );
}

#[tokio::test]
async fn a_broken_feed_returns_an_error_without_replaying_cached_entries() {
    let dir = tempfile::tempdir().unwrap();
    let fake = Fake::default();
    let server = fake.signed_in(&dir).await;
    grant(&server, ActivityAccess::Scoped).await;
    horizons(&fake);
    fake.answer("/messages?", json!({"missing":"messages"}));
    assert_eq!(
        server.read(list(json!({}))).await,
        Err(Failure::CapabilityUnavailable)
    );
    let data = server.read(page()).await.unwrap();
    assert_eq!(data["messages"].as_array().unwrap().len(), 2);
    fake.done();
}
