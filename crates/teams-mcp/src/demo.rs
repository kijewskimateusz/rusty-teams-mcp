//! Synthetic conversations for the read-only stdio contract. Relative times
//! keep the sample inside the default recent_messages window on every launch.

use std::sync::Arc;

use chrono::{Duration, Utc};
use mcp::{
    EncodedImage, ImageInfo, ImageKind, MessageExtras, QuoteInfo, ReactionInfo, SourceError,
    SourceFuture, TeamsSource,
};
use store::{ChannelRecord, ChatRecord, MessageRecord, Store, TeamRecord};

pub const CHAT: &str = "19:alpha@thread.v2";
pub const DIRECT: &str = "19:direct@thread.v2";
pub const CHANNEL: &str = "19:channel@thread.tacv2";
const HIDDEN: &str = "19:beta@thread.v2";
const IMAGE_ID: &str = "0-1a2b3c4d";
const IMAGE_ALT: &str = "Sample pixel";
const PIXEL_PNG: &[u8] =
    b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\
    \0\0\0\rIDAT\x78\xda\x63\xfc\xcf\xc0\x50\x0f\0\x04\x85\x01\x80\x84\xa9\x8c\x21\
    \0\0\0\0IEND\xae\x42\x60\x82";

pub struct DemoSource {
    store: Arc<Store>,
}

impl DemoSource {
    pub fn new() -> store::Result<Self> {
        let store = Store::open_in_memory()?;
        let now = Utc::now();
        let ago = |minutes| now - Duration::minutes(minutes);
        let chat = |id: &str, kind: &str, title: &str, minutes| ChatRecord {
            id: id.into(),
            kind: kind.into(),
            title: title.into(),
            last_message_at: Some(ago(minutes)),
            ..ChatRecord::default()
        };
        store.upsert_chats(&[
            chat(CHAT, "group", "Planning", 3),
            ChatRecord {
                unread: true,
                last_read_at: Some(ago(10)),
                ..chat(DIRECT, "oneOnOne", "Ada Example", 2)
            },
            chat(HIDDEN, "group", "Secrets", 7),
        ])?;
        store.upsert_teams(&[TeamRecord {
            id: "team-1".into(),
            name: "Platform".into(),
        }])?;
        store.upsert_channels(&[ChannelRecord {
            id: CHANNEL.into(),
            team_id: "team-1".into(),
            name: "General".into(),
            membership_type: None,
            last_message_at: Some(ago(1)),
            unread: true,
        }])?;
        let message = |conversation: &str, id: &str, minutes, body: &str| MessageRecord {
            conversation_id: conversation.into(),
            message_id: id.into(),
            sender_id: Some("user-ada".into()),
            sender_name: Some("Ada Example".into()),
            created_at: ago(minutes),
            body_html: body.into(),
            attachments_json: "[]".into(),
            reactions_json: "[]".into(),
            mentions_json: "[]".into(),
            links_json: "[]".into(),
            ..MessageRecord::default()
        };
        store.upsert_messages(&[
            message(CHAT, "m1", 9, "<p>Budget <b>plan</b></p>"),
            message(CHAT, "m2", 8, "<p>Lunch at noon?</p>"),
            message(HIDDEN, "m3", 7, "<p>Budget secrets</p>"),
            message(CHANNEL, "m4", 6, "<p>Budget review on Thursday</p>"),
            MessageRecord {
                subject: Some("Release planning".into()),
                ..message(CHANNEL, "t1", 5, "<p>When can we ship?</p>")
            },
            message(CHAT, "m5", 3, "<p>Here is the sample image.</p>"),
            message(DIRECT, "d1", 2, "<p>Can you review the draft today?</p>"),
            MessageRecord {
                reply_to_id: Some("t1".into()),
                sender_id: Some("user-bob".into()),
                sender_name: Some("Bob Sample".into()),
                ..message(CHANNEL, "t2", 1, "<p>Friday works for me.</p>")
            },
        ])?;
        Ok(Self {
            store: Arc::new(store),
        })
    }
}

impl TeamsSource for DemoSource {
    fn store(&self) -> Result<Arc<Store>, SourceError> {
        Ok(self.store.clone())
    }

    fn me_id(&self) -> Option<String> {
        Some("user-me".into())
    }

    fn message_extras(&self, message: &MessageRecord, _: Option<&str>) -> MessageExtras {
        let mut extras = MessageExtras {
            text: store::plain_text(&message.body_html),
            ..MessageExtras::default()
        };
        if message.conversation_id == CHAT && message.message_id == "m5" {
            extras.images.push(ImageInfo {
                image_id: IMAGE_ID.into(),
                kind: ImageKind::Inline,
                alt: Some(IMAGE_ALT.into()),
            });
            extras.reactions.push(ReactionInfo {
                emoji: "👍".into(),
                count: 2,
                mine: true,
            });
            extras.quote = Some(QuoteInfo {
                message_id: "m1".into(),
                sender: Some("Ada Example".into()),
                text: "Budget plan".into(),
            });
        }
        extras
    }

    fn image<'a>(
        &'a self,
        message: &'a MessageRecord,
        image_id: &'a str,
        _: u32,
    ) -> SourceFuture<'a, EncodedImage> {
        Box::pin(async move {
            if message.conversation_id != CHAT || message.message_id != "m5" || image_id != IMAGE_ID
            {
                return Err(SourceError::Failed("unknown demo image".into()));
            }
            Ok(EncodedImage {
                bytes: PIXEL_PNG.to_vec(),
                mime_type: "image/png".into(),
                kind: ImageKind::Inline,
                alt: Some(IMAGE_ALT.into()),
                width: 1,
                height: 1,
            })
        })
    }
}
