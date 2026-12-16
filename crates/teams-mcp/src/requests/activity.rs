use chatsvc::{ActivityFeed, ActivityItem, ActivitySnapshot};
use chrono::{DateTime, Utc};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::paging::Key;
use super::{Page, Reader, allowed, valid_channel, valid_id};
use crate::error::{Failure, Result};
use crate::profile::{ActivityAccess, Settings};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Mention,
    Reply,
    Reaction,
    Follow,
    MissedCall,
    Call,
    Team,
    App,
    Other,
}

#[derive(Clone, Default, PartialEq, Eq, Hash, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Notifications {
    pub conversation_id: Option<String>,
    pub unread_only: Option<bool>,
    pub kinds: Option<Vec<Kind>>,
    /// Inclusive RFC 3339 timestamp.
    pub since: Option<String>,
    pub limit: Option<usize>,
    pub cursor: Option<String>,
}

impl Notifications {
    pub fn since(&self) -> Result<Option<DateTime<Utc>>> {
        self.since
            .as_ref()
            .map(|s| s.parse().map_err(|_| Failure::InvalidRequest))
            .transpose()
    }
}

#[derive(Clone, PartialEq, Eq, Hash, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Notification {
    /// ID of the Activity entry, distinct from the original message ID.
    pub notification_id: String,
}

// Same categories as the desktop Activity feed, without localized UI labels.
fn kind(item: &ActivityItem) -> Kind {
    match item.activity_type.as_str() {
        "mention"
        | "mentionInChat"
        | "mentionInCommunity"
        | "mentionInSubCommunity"
        | "communityMention" => Kind::Mention,
        "reply" | "replyToReply" | "replyInChat" | "communityReply" | "communityReplyToReply" => {
            Kind::Reply
        }
        "reaction"
        | "reactionInChat"
        | "like"
        | "likeInChat"
        | "reactionInCommunity"
        | "reactionInSubCommunity" => Kind::Reaction,
        "call" if item.activity_subtype == "missedCall" => Kind::MissedCall,
        "call" | "voicemail" | "callOrMeetup" => Kind::Call,
        "follow" => Kind::Follow,
        "teamMembershipChange" => Kind::Team,
        "msGraph" | "thirdParty" => Kind::App,
        _ => Kind::Other,
    }
}

fn view(
    item: &ActivityItem,
    snapshot: &ActivitySnapshot,
    settings: &Settings,
    filter: &Notifications,
    since: Option<DateTime<Utc>>,
    page: &Page,
) -> Option<Value> {
    let kind = kind(item);
    let time = DateTime::<Utc>::from_timestamp_millis(item.timestamp_ms)?;
    let read = snapshot.is_read(item);
    let id = if item.source_thread_id.is_empty() {
        item.meeting_thread_id.as_deref()
    } else {
        Some(item.source_thread_id.as_str())
    };
    if !valid_id(&item.message_id)
        || filter
            .conversation_id
            .as_deref()
            .is_some_and(|wanted| Some(wanted) != id)
        || filter.unread_only == Some(true) && read
        || filter
            .kinds
            .as_ref()
            .is_some_and(|kinds| !kinds.contains(&kind))
        || since.is_some_and(|since| time < since)
    {
        return None;
    }
    let mut target = Value::Null;
    if let Some(id) = id {
        if !allowed(settings, id)
            || matches!(item.thread_type.as_deref(), Some("topic" | "space")) && !valid_channel(id)
            || item.thread_type.as_deref() == Some("chat") && valid_channel(id)
        {
            return None;
        }
        target = json!({"conversation_id":id});
        if !matches!(kind, Kind::Call | Kind::MissedCall | Kind::Team | Kind::App) {
            let channel = valid_channel(id);
            let root = item
                .source_reply_chain_id
                .as_deref()
                .filter(|s| channel && !s.is_empty());
            let message = item
                .source_message_id
                .as_deref()
                .filter(|s| !s.is_empty())
                .or(root);
            if let Some(message) = message {
                if !valid_id(message) || root.is_some_and(|r| !valid_id(r)) {
                    return None;
                }
                let scope = root.filter(|r| *r != message).map(str::to_owned);
                if Key(id.into(), scope, message.into()).hidden(&page.deleted) {
                    return None;
                }
                target["message_id"] = json!(message);
                if channel {
                    target["thread_root_id"] = json!(root.unwrap_or(message));
                }
            }
        }
    } else if settings.activity != ActivityAccess::IncludingGeneral
        || !matches!(kind, Kind::Call | Kind::MissedCall | Kind::Team | Kind::App)
        || [
            item.source_message_id.as_deref(),
            item.source_reply_chain_id.as_deref(),
            item.thread_type.as_deref(),
        ]
        .into_iter()
        .flatten()
        .any(|id| !id.is_empty())
    {
        // An unidentifiable message cannot become an unrestricted application alert.
        return None;
    }
    let preview = if item.preview_template == "deleted" {
        String::new()
    } else {
        store::plain_text(&item.preview)
            .chars()
            .take(1000)
            .collect()
    };
    Some(json!({
        "notification_id":item.message_id,"kind":kind,"time":time,"version":item.version_ms.to_string(),
        "read":read,"counts_for_bell":snapshot.counts_for_bell(item),
        "target":target,"actor":item.source_user_name,"app":item.source_app_name,
        "preview":preview,"count":item.count
    }))
}

impl Reader<'_> {
    pub async fn notifications(&self, input: &Notifications, page: &mut Page) -> Result<()> {
        if !page.state.pending.is_empty() {
            return Ok(());
        }
        let feed = ActivityFeed::new(self.session);
        let since = input.since()?;
        let horizons = match page.state.horizons {
            Some(horizons) => horizons,
            None => feed.horizons().await?,
        };
        page.state.horizons = Some(horizons);
        let snapshot = ActivitySnapshot {
            horizons,
            ..Default::default()
        };
        // Bound scans for sparse scopes. An empty filtered page can have a continuation.
        for _ in 0..3 {
            if !page.more() {
                break;
            }
            let link = page.start();
            let result = feed.page(link.as_deref()).await?;
            if result.incomplete {
                page.warn("continuation_unavailable");
            }
            page.next(result.next);
            for item in result.items {
                if let Some(entry) = view(&item, &snapshot, self.settings, input, since, page) {
                    page.push(entry);
                }
            }
            if page.state.pending.len() >= page.limit {
                break;
            }
        }
        Ok(())
    }

    pub async fn notification(&self, input: &Notification, page: &mut Page) -> Result<()> {
        let feed = ActivityFeed::new(self.session);
        let snapshot = ActivitySnapshot {
            horizons: feed.horizons().await?,
            ..Default::default()
        };
        let item = match feed.notification(&input.notification_id).await {
            Ok(Some(item)) => item,
            Ok(None)
            | Err(chatsvc::Error::Session(session::Error::Api {
                status: 404 | 410, ..
            })) => return Err(Failure::AccessDenied),
            Err(error) => return Err(error.into()),
        };
        page.output["notification"] = view(
            &item,
            &snapshot,
            self.settings,
            &Notifications::default(),
            None,
            page,
        )
        .ok_or(Failure::AccessDenied)?;
        Ok(())
    }
}
