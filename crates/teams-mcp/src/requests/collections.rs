//! Personal saved messages, shared pins and the owner's follow preferences.
//! Treat the list services as indexes. Only the current source can supply content.
use std::collections::{HashMap, HashSet};

use chatsvc::{Messages, PinnedMessage, Pins, PostFollowState};
use rmcp::schemars;
use serde::Deserialize;
use serde_json::json;

use super::catalog::Address;
use super::history::cleared;
use super::view::version;
use super::{History, Key, Page, Reader, allowed, numeric_id, valid_channel, valid_id};
use crate::error::{Failure, Result};

#[derive(Clone, Default, PartialEq, Eq, Hash, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SavedList {
    /// Optionally restrict the private list to a single permitted conversation.
    pub conversation_id: Option<String>,
    /// Maximum results, 1 to 50. At most ten references are checked per request.
    pub limit: Option<usize>,
    pub cursor: Option<String>,
}

#[derive(Clone, Default, PartialEq, Eq, Hash, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PinList {
    pub conversation_id: String,
    /// Maximum results, 1 to 50. At most ten references are checked per request.
    pub limit: Option<usize>,
    pub cursor: Option<String>,
}

fn follow_label(state: Option<&PostFollowState>) -> &'static str {
    match state {
        Some(PostFollowState::ExplicitFollow) => "explicit_follow",
        Some(PostFollowState::ImplicitFollow) => "implicit_follow",
        Some(PostFollowState::ExplicitUnfollow) => "explicit_unfollow",
        None => "unset",
    }
}

impl Reader<'_> {
    pub(super) async fn saved(&self, input: &SavedList, page: &mut Page) -> Result<()> {
        let messages = Messages::new(self.session);
        for _ in 0..3 {
            if !page.more() || !page.state.collection.is_empty() {
                break;
            }
            let saved = messages.saved_page(page.start().as_deref()).await?;
            for item in saved.items {
                let id = item.conversation_id;
                if !allowed(self.settings, &id)
                    || input
                        .conversation_id
                        .as_ref()
                        .is_some_and(|filter| filter != &id)
                {
                    continue;
                }
                let root = (item.root_id != item.message_id).then_some(item.root_id);
                if !valid_id(&item.message_id)
                    || root
                        .as_deref()
                        .is_some_and(|r| !valid_channel(&id) || !valid_id(r))
                {
                    page.warn("source_unavailable");
                    continue;
                }
                page.enqueue_reference(Key(id, root, item.message_id), Some(item.saved_at));
            }
            if saved.incomplete {
                page.warn("continuation_unavailable");
            }
            page.next(saved.next);
        }
        let wanted = page
            .state
            .collection
            .iter()
            .take(page.limit.min(10))
            .map(|(key, _)| key.0.as_str())
            .filter(|id| valid_channel(id))
            .collect();
        let channels = self.channel_addresses(wanted).await?;
        self.previews(page, "saved_at", channels, HashMap::new())
            .await
    }

    /// The CSA URL takes a Teams thread ID, while the directory uses the Graph group ID.
    pub(super) async fn pin_team(&self, addr: &Address) -> Result<String> {
        Ok(self.team_layout(addr).await?.team_id)
    }

    pub(super) async fn team_layout(&self, addr: &Address) -> Result<chatsvc::TeamLayout> {
        let layout = Pins::new(self.session).team_layout().await?;
        let mut teams = layout.into_iter().filter(|team| {
            team.channels
                .iter()
                .any(|c| c.channel_id == addr.channel.id)
        });
        let team = teams.next().ok_or(Failure::NotFound)?;
        if teams.next().is_some()
            || !valid_channel(&team.team_id)
            || team
                .group_id
                .as_ref()
                .is_some_and(|id| !id.eq_ignore_ascii_case(&addr.team.id))
        {
            return Err(Failure::TargetChanged);
        }
        Ok(team)
    }

    async fn pin_page(
        &self,
        id: &str,
        team: Option<&str>,
        token: Option<&str>,
    ) -> Result<(Vec<PinnedMessage>, Option<String>)> {
        if let Some(team) = team {
            let result = Pins::with_skype_token(self.session)
                .channel_pinned_page(team, id, token)
                .await?;
            Ok((result.pins, result.continuation_token))
        } else {
            Ok((Pins::new(self.session).chat_pins(id).await?, None))
        }
    }

    pub(super) async fn pins(&self, input: &PinList, page: &mut Page) -> Result<()> {
        let id = &input.conversation_id;
        let mut chats = HashMap::new();
        let mut channels = HashMap::new();
        if valid_channel(id) {
            channels.insert(id.clone(), self.resolve(id, None).await?);
        } else {
            let state = self.chat_state(id).await?;
            page.observe(&state);
            chats.insert(id.clone(), state);
        }
        if page.state.collection.is_empty() && page.more() {
            let team = match channels.get(id) {
                Some(addr) => Some(self.pin_team(addr).await?),
                None => None,
            };
            let (pins, next) = self
                .pin_page(id, team.as_deref(), page.start().as_deref())
                .await?;
            for item in pins {
                if !valid_id(&item.message_id) {
                    page.warn("source_unavailable");
                    continue;
                }
                page.enqueue_reference(Key(id.clone(), None, item.message_id), item.pinned_at);
            }
            page.next(next);
        }
        self.previews(page, "pinned_at", channels, chats).await
    }

    /// Refuse to infer "unpinned" from an incomplete scan. A chat pin can be in a folder.
    pub(super) async fn find_pin(
        &self,
        id: &str,
        team: Option<&str>,
        msg: &str,
    ) -> Result<Option<PinnedMessage>> {
        let mut token = None;
        let mut seen = HashSet::new();
        for _ in 0..10 {
            let (pins, next) = self.pin_page(id, team, token.as_deref()).await?;
            let mut matching = pins.into_iter().filter(|pin| pin.message_id == msg);
            if let Some(pin) = matching.next() {
                if matching.next().is_some()
                    || pin.parent_id.as_deref().is_some_and(|p| !valid_id(p))
                {
                    return Err(Failure::TargetChanged);
                }
                return Ok(Some(pin));
            }
            let Some(next) = next else { return Ok(None) };
            if !seen.insert(next.clone()) {
                break;
            }
            token = Some(next);
        }
        Err(Failure::CapabilityUnavailable)
    }

    async fn previews(
        &self,
        page: &mut Page,
        time: &str,
        channels: HashMap<String, Address>,
        mut chats: HashMap<String, chatsvc::ConversationState>,
    ) -> Result<()> {
        for _ in 0..page.limit.min(10) {
            let Some((key, stamp)) = page.state.collection.pop_front() else {
                break;
            };
            if key.hidden(&page.deleted) {
                continue;
            }
            let Key(id, root, msg) = key;
            let source = async {
                if valid_channel(&id) {
                    let addr = channels.get(&id).ok_or(Failure::NotFound)?;
                    self.exact(&id, root.as_deref(), &msg, Some(addr)).await
                } else {
                    if !chats.contains_key(&id) {
                        let state = self.chat_state(&id).await?;
                        page.observe(&state);
                        chats.insert(id.clone(), state);
                    }
                    let row = self.chat_item(&id, &msg).await?;
                    if cleared(&chats[&id], &row) {
                        return Err(Failure::NotFound);
                    }
                    Ok(row)
                }
            }
            .await;
            let row = match source {
                Ok(row) if !row.deleted => row,
                Ok(deleted) => {
                    page.index(deleted);
                    page.warn("source_unavailable");
                    continue;
                }
                Err(Failure::NotFound | Failure::AccessDenied) => {
                    page.warn("source_unavailable");
                    continue;
                }
                Err(error) => return Err(error),
            };
            let addr = channels.get(&id);
            page.state.pending.push_back(json!({
                "conversation_id": id, "thread_root_id":addr.map(|_| root.as_ref().unwrap_or(&msg)),
                "message_id":msg,"team_id":addr.map(|a| &a.team.id),
                (time):stamp, "sender":row.sender_name, "time":row.created_at,
                "preview":store::plain_text(&row.body_html).chars().take(500).collect::<String>(),
                "version":version(&row), "link":self.link(&row,addr),
            }));
        }
        Ok(())
    }

    pub(super) async fn follow_state(&self, id: &str, root: &str) -> Result<&'static str> {
        let states = Messages::new(self.session)
            .post_follow_states(id, &[root.into()])
            .await?;
        Ok(follow_label(states.get(root)))
    }

    pub(super) async fn follow_states(&self, input: &History, page: &mut Page) -> Result<()> {
        let mut roots: Vec<_> = page
            .state
            .pending
            .iter_mut()
            .take(page.limit)
            .filter(|item| item["thread_root_id"] == item["message_id"])
            .collect();
        if page.output["root"].is_object() {
            roots.push(&mut page.output["root"]);
        }
        if roots.is_empty() {
            return Ok(());
        }
        let ids: Vec<_> = roots
            .iter()
            .map(|item| {
                item["message_id"]
                    .as_str()
                    .filter(|id| numeric_id(id))
                    .map(str::to_owned)
                    .ok_or(Failure::CapabilityUnavailable)
            })
            .collect::<Result<_>>()?;
        let states = Messages::new(self.session)
            .post_follow_states(&input.conversation_id, &ids)
            .await?;
        for (root, id) in roots.into_iter().zip(ids) {
            root["follow_state"] = json!(follow_label(states.get(&id)));
        }
        Ok(())
    }
}
