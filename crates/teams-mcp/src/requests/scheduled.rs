//! The draft feed is account-wide. Only exact, verified conversation addresses
//! ever enter a page, cursor or review. Drafts never enter the message index.
use chatsvc::drafts::DraftEntry;
use chatsvc::{
    ChannelNotificationLevel as Level, ChannelNotifications, ChannelSettings, ScheduledDrafts,
};
use chrono::Utc;
use rmcp::schemars;
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Page, Reader, catalog::Address, numeric_id, valid_id};
use crate::error::{Failure, Result};
use crate::operations::{NotificationLevel, hash};
use crate::profile::valid_channel;

#[derive(Clone, PartialEq, Eq, Hash, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScheduledList {
    pub conversation_id: String,
    /// Optional channel root. Omit for all scheduled messages in this conversation.
    pub thread_root_id: Option<String>,
    pub limit: Option<usize>,
    pub cursor: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Hash, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct NotificationSettings {
    pub conversation_id: String,
}

pub(super) fn status(entry: &DraftEntry, now: chrono::DateTime<Utc>) -> &'static str {
    let d = &entry.draft;
    match d
        .delivery_state
        .as_deref()
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("failed") => "failed",
        None | Some("" | "pending" | "scheduled") if d.send_at > now => "scheduled",
        _ => "unknown",
    }
}

pub(super) struct Preferences {
    pub value: ChannelNotifications,
    source: &'static str,
}

impl From<NotificationLevel> for Level {
    fn from(value: NotificationLevel) -> Self {
        match value {
            NotificationLevel::BannerAndFeed => Level::BannerAndFeed,
            NotificationLevel::Feed => Level::Feed,
            NotificationLevel::Off => Level::Off,
        }
    }
}

impl Preferences {
    pub fn view(&self, id: &str) -> Value {
        let level = match self.value.level {
            Level::BannerAndFeed => NotificationLevel::BannerAndFeed,
            Level::Feed => NotificationLevel::Feed,
            Level::Off => NotificationLevel::Off,
        };
        let version = hash(json!([id, self.source, level, self.value.include_replies]).to_string());
        json!({"conversation_id":id,"level":level,"include_replies":self.value.include_replies,
            "settings_source":self.source,"version":version})
    }
}

impl Reader<'_> {
    pub(super) async fn scheduled(&self, input: &ScheduledList, page: &mut Page) -> Result<()> {
        let id = input.conversation_id.as_str();
        let channel = valid_channel(id);
        if channel {
            self.resolve(id, None).await?;
        } else {
            self.chat_state(id).await?;
        }
        if !page.more() {
            return Ok(());
        }
        page.start();
        let mut window = ScheduledDrafts::new(self.session)
            .page_at(Utc::now())
            .await?;
        if window.partial {
            page.warn("draft_window_incomplete");
        }
        window.entries.sort_by_key(|e| e.draft.send_at);
        for entry in window.entries {
            let d = &entry.draft;
            let root = match d.inner_thread_id.split_once(";messageid=") {
                None if d.inner_thread_id == id => None,
                Some((channel_id, root)) if channel && channel_id == id && numeric_id(root) => {
                    Some(root)
                }
                _ => continue,
            };
            if input.thread_root_id.is_some() && input.thread_root_id.as_deref() != root {
                continue;
            }
            if !valid_id(&d.id) || !valid_id(&d.client_message_id) {
                page.warn("unusable_draft");
                continue;
            }
            let state = status(&entry, Utc::now());
            let text = store::plain_text(&d.html);
            let truncated = text.chars().nth(28000).is_some();
            page.push(json!({"conversation_id":id, "thread_root_id":root, "draft_id":d.id,
                "send_at":d.send_at,"version":entry.revision,"state":state,
                "editable":entry.text_only && state=="scheduled","text":text.chars().take(28000).collect::<String>(),
                "truncated":truncated}));
        }
        Ok(())
    }

    /// Same precedence as core::folders::resolve_notifications.
    pub(super) async fn notification_settings(&self, addr: &Address) -> Result<Preferences> {
        let id = &addr.channel.id;
        let team = self.team_layout(addr).await?;
        let mut channels = team.channels.iter().filter(|c| c.channel_id == *id);
        let channel = channels.next().ok_or(Failure::NotFound)?;
        if channels.next().is_some() {
            return Err(Failure::TargetChanged);
        }
        let (mut value, source) = if let Some(value) = channel.notifications {
            (value, "channel")
        } else if let Some(value) = ChannelSettings::new(self.session)
            .fetch(std::slice::from_ref(id))
            .await?
            .remove(id)
        {
            (value, "notification_service")
        } else {
            (
                ChannelNotifications::from_followed(channel.followed),
                "follow_default",
            )
        };
        if value.level == Level::Off {
            value.include_replies = false;
        }
        Ok(Preferences { value, source })
    }
}
