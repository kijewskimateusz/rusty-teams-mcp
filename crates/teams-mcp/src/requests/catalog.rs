use std::collections::{HashMap, HashSet};

use chatsvc::{ChatListing, ConversationState};
use graph::{Channel, Graph, Team};
use serde_json::{Value, json};
use teams_core::native::{aggregator_members, chat_type, graph_chat};

use super::{Conversation, List, Page, Reader, allowed, valid_channel, valid_chat};
use crate::error::{Failure, Result};

// One round of parallel GETs in the Teams tab. No background prefetch.
pub(super) const DIRECTORY_BATCH: usize = 6;

#[derive(Clone)]
pub struct Address {
    pub team: Team,
    pub channel: Channel,
}

impl Address {
    pub(super) fn direct_membership(&self) -> bool {
        matches!(
            self.channel.membership_type.as_deref(),
            Some("standard" | "private")
        )
    }

    fn view(&self) -> Value {
        json!({
            "id":self.channel.id, "team_id":self.team.id, "team":self.team.display_name,
            "title":self.channel.display_name, "kind":"channel", "membership_type":self.channel.membership_type,
            "operations":["read_messages","list_threads","get_thread","get_message","list_pins","get_channel_notifications"]
        })
    }
}

fn matches(input: &List, title: &str, kind: &str) -> bool {
    input
        .query
        .as_ref()
        .is_none_or(|q| title.to_lowercase().contains(&q.to_lowercase()))
        && input
            .kind
            .as_ref()
            .is_none_or(|k| k.eq_ignore_ascii_case(kind))
}

pub fn visible(state: &ConversationState) -> bool {
    state.hidden != Some(true)
        && [state.hidden_at_ms, state.history_cleared_ms]
            .into_iter()
            .flatten()
            .all(|ms| state.read.last_message_ms > ms)
}

impl Reader<'_> {
    pub fn graph(&self) -> Graph {
        Graph::new(self.session.clone())
    }

    pub async fn state(&self, id: &str) -> Result<(Value, ConversationState)> {
        let raw = ChatListing::new(self.session).conversation(id).await?;
        let state = Self::checked_state(id, &raw)?;
        Ok((raw, state))
    }

    pub(super) fn checked_state(id: &str, raw: &Value) -> Result<ConversationState> {
        let state =
            ConversationState::from_conversation(raw).ok_or(Failure::CapabilityUnavailable)?;
        if state.id != id
            || !visible(&state)
            || (valid_chat(id) && id != "48:notes" && chat_type(raw).is_none())
        {
            return Err(Failure::AccessDenied);
        }
        Ok(state)
    }

    pub async fn chat_state(&self, id: &str) -> Result<ConversationState> {
        // Notes are a personal stream and need no catalog entry.
        if id == "48:notes" {
            return Ok(ConversationState {
                id: id.to_owned(),
                ..Default::default()
            });
        }
        Ok(self.state(id).await?.1)
    }

    fn chat_view(&self, raw: &Value, state: &ConversationState) -> Option<Value> {
        if !valid_chat(&state.id) || !allowed(self.settings, &state.id) || !visible(state) {
            return None;
        }
        let me = &self.account.identity.user_id;
        let (kind, title) = if state.id == "48:notes" {
            ("notes".to_owned(), Some("Notes".to_owned()))
        } else {
            let chat = graph_chat(raw, Vec::new())?;
            let row = teams_core::chat_record(&chat, me);
            let name = chat.topic.or_else(|| {
                if row.kind == "oneOnOne" && row.last_message_sender_id.as_ref() != Some(me) {
                    row.last_message_sender_name
                } else {
                    None
                }
            });
            (row.kind, name)
        };
        Some(json!({
            "id":state.id, "kind":kind, "title":title,
            "last_message_at":state.read.last_message_at(), "unread":state.read.is_unread(me),
            "muted":state.muted, "operations":["read_messages","get_message","list_pins"]
        }))
    }

    pub async fn chats(&self, input: &List, page: &mut Page) -> Result<()> {
        let listing = ChatListing::new(self.session);
        // Keep sparse grants usable beyond the desktop sidebar's first 200.
        for _ in 0..5 {
            if !page.state.pending.is_empty() || !page.more() {
                break;
            }
            let url = page.start().unwrap_or_else(|| listing.first_page_url(50));
            let result = listing.catalog_page(&url).await?;
            for raw in result.conversations {
                let Some(state) = ConversationState::from_conversation(&raw) else {
                    continue;
                };
                if allowed(self.settings, &state.id) {
                    page.observe(&state);
                }
                let Some(item) = self.chat_view(&raw, &state) else {
                    continue;
                };
                if input.unread_only == Some(true) && item["unread"] != true {
                    continue;
                }
                if matches(
                    input,
                    item["title"].as_str().unwrap_or_default(),
                    item["kind"].as_str().unwrap_or_default(),
                ) {
                    page.push(item);
                }
            }
            if let Some(link) = result.next_url {
                let next = listing.catalog_continuation(&link);
                if next.is_none() || next.as_ref() == Some(&url) {
                    page.warn("continuation_unavailable");
                    break;
                }
                page.next(next);
            }
        }
        Ok(())
    }

    pub async fn teams(&self, hint: Option<&str>) -> Result<Vec<Team>> {
        let mut teams = self.graph().joined_teams().await?;
        teams.retain(|t| hint.is_none_or(|h| h == t.id));
        teams.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(teams)
    }

    /// Only keep directory results for this page. Re-check membership on continuation.
    pub(super) async fn channel_addresses(
        &self,
        mut wanted: HashSet<&str>,
    ) -> Result<HashMap<String, Address>> {
        let mut found = HashMap::new();
        if wanted.is_empty() {
            return Ok(found);
        }
        if wanted
            .iter()
            .any(|id| !valid_channel(id) || !self.settings.channels.allows(id))
        {
            return Err(Failure::AccessDenied);
        }
        let graph = self.graph();
        let mut teams = self.teams(None).await?;
        teams.dedup_by(|a, b| a.id == b.id);
        for batch in teams.chunks(DIRECTORY_BATCH) {
            let ids: Vec<_> = batch.iter().map(|t| t.id.clone()).collect();
            let listings = graph.channels_for_teams(&ids).await?;
            for (team, listing) in batch.iter().zip(listings) {
                for channel in listing? {
                    if wanted.remove(channel.id.as_str()) {
                        found.insert(
                            channel.id.clone(),
                            Address {
                                team: team.clone(),
                                channel,
                            },
                        );
                    }
                }
                if wanted.is_empty() {
                    return Ok(found);
                }
            }
        }
        Ok(found)
    }

    pub async fn resolve(&self, id: &str, hint: Option<&str>) -> Result<Address> {
        if !valid_channel(id) || !self.settings.channels.allows(id) {
            return Err(Failure::AccessDenied);
        }
        let graph = self.graph();
        for team in self.teams(hint).await? {
            if let Some(channel) = graph
                .channels(&team.id)
                .await?
                .into_iter()
                .find(|c| c.id == id)
            {
                return Ok(Address { team, channel });
            }
        }
        Err(Failure::NotFound)
    }

    pub async fn directory(&self, input: &List, teams_only: bool, page: &mut Page) -> Result<()> {
        if !page.state.pending.is_empty() {
            return Ok(());
        }
        let teams = self.teams(input.team_id.as_deref()).await?;
        let after = page.start();
        let mut iter = teams
            .into_iter()
            .filter(|t| after.as_ref().is_none_or(|a| t.id > *a))
            .peekable();
        let graph = self.graph();
        for _ in 0..8 {
            let Some(team) = iter.next() else {
                break;
            };
            let mut found = false;
            for channel in graph.channels(&team.id).await? {
                if !valid_channel(&channel.id) || !self.settings.channels.allows(&channel.id) {
                    continue;
                }
                if !matches(
                    input,
                    if teams_only {
                        &team.display_name
                    } else {
                        &channel.display_name
                    },
                    channel.membership_type.as_deref().unwrap_or_default(),
                ) {
                    continue;
                }
                let addr = Address {
                    team: team.clone(),
                    channel,
                };
                let mut value = addr.view();
                if input.unread_only == Some(true) {
                    let state = self.state(&addr.channel.id).await?.1;
                    if !state.read.is_unread(&self.account.identity.user_id) {
                        continue;
                    }
                    value["unread"] = json!(true);
                    value["last_message_at"] = json!(state.read.last_message_at());
                }
                found = true;
                if teams_only {
                    page.state
                        .team_channels
                        .entry(team.id.clone())
                        .or_default()
                        .push(addr.channel.id);
                    continue;
                }
                page.push(value);
            }
            if teams_only && found {
                page.push(json!({"id":team.id,"name":team.display_name}));
            }
            page.state.next = iter.peek().map(|_| team.id);
            if page.state.pending.len() >= page.limit {
                break;
            }
        }
        Ok(())
    }

    pub async fn conversation(&self, input: &Conversation, page: &mut Page) -> Result<()> {
        let id = &input.conversation_id;
        let members = input.include_members == Some(true);
        if valid_channel(id) {
            let addr = self.resolve(id, input.team_id.as_deref()).await?;
            if input.check_self_only {
                // Shared channels can include indirect members. Never infer sole
                // membership from their direct roster.
                let self_only = if addr.direct_membership() {
                    let rows = self.graph().channel_member_list(&addr.team.id, id).await?;
                    rows.len() == 1
                        && rows[0].user_id.as_ref() == Some(&self.account.identity.user_id)
                } else {
                    false
                };
                page.output = json!({"id":id,"kind":"channel","team_id":addr.team.id,
                    "membership_type":addr.channel.membership_type,"self_only":self_only});
                return Ok(());
            }
            page.output = addr.view();
            let state = self.state(id).await?.1;
            page.output["unread"] = json!(state.read.is_unread(&self.account.identity.user_id));
            page.output["last_message_at"] = json!(state.read.last_message_at());
            page.output["muted"] = json!(state.muted);
            if members {
                let rows = self.graph().channel_member_list(&addr.team.id, id).await?;
                if rows.len() > 200 {
                    page.warn("member_limit");
                }
                page.output["members"] = Value::Array(
                    rows.into_iter()
                        .take(200)
                        .map(|m| {
                            json!({
                                "user_id":m.user_id,"display_name":m.display_name,"roles":m.roles
                            })
                        })
                        .collect(),
                );
            }
        } else {
            let (raw, state) = if id == "48:notes" {
                (Value::Null, self.chat_state(id).await?)
            } else {
                self.state(id).await?
            };
            page.observe(&state);
            page.output = self.chat_view(&raw, &state).ok_or(Failure::AccessDenied)?;
            if members {
                if id == "48:notes" {
                    page.output["members"] = json!([{"user_id":self.account.identity.user_id}]);
                } else {
                    let chat = chatsvc::aggregator_chat(self.session, id).await?;
                    let rows = aggregator_members(&chat);
                    if rows.len() > 200 {
                        page.warn("member_limit");
                    }
                    page.output["members"] = Value::Array(
                        rows.into_iter()
                            .take(200)
                            .map(|m| {
                                json!({
                                    "user_id":m.user_id,"display_name":m.name,"owner":m.owner
                                })
                            })
                            .collect(),
                    );
                }
            }
        }
        Ok(())
    }
}
