use std::collections::HashSet;

use chatsvc::{ChatListing, ConversationState, Messages, WindowDirection};
use graph::Message;
use serde_json::{Value, json};
use store::MessageRecord;

use super::catalog::Address;
use super::paging::Key;
use super::{History, Item, Page, Read, Reader, valid_channel, valid_id};
use crate::error::{Failure, Result};

const MAX_SCAN: usize = 5;

fn order(row: &MessageRecord) -> (chrono::DateTime<chrono::Utc>, &str) {
    (row.created_at, &row.message_id)
}

pub fn chat_row(id: &str, raw: &Value) -> Option<MessageRecord> {
    let message = teams_core::native::graph_message(id, raw)?;
    if !valid_id(&message.id) {
        return None;
    }
    let mut row = teams_core::message_record(id, &message)?;
    // Chat quotes are attachments, never the ID namespace of a channel post.
    row.reply_to_id = None;
    Some(row)
}

pub fn channel_row(id: &str, root: Option<&str>, item: &Message) -> Result<Option<MessageRecord>> {
    if !valid_id(&item.id)
        || item
            .reply_to_id
            .as_deref()
            .is_some_and(|scope| Some(scope) != root)
    {
        return Err(Failure::CapabilityUnavailable);
    }
    let mut row = teams_core::message_record(id, item);
    if item.is_deleted() && row.is_none() {
        row = Some(MessageRecord {
            conversation_id: id.into(),
            message_id: item.id.clone(),
            deleted: true,
            ..Default::default()
        });
    }
    if let Some(row) = &mut row {
        row.reply_to_id = root.map(str::to_owned);
    }
    Ok(row)
}

pub fn cleared(state: &ConversationState, row: &MessageRecord) -> bool {
    state
        .history_cleared_ms
        .is_some_and(|until| row.created_at.timestamp_millis() <= until)
}

impl Reader<'_> {
    pub(super) async fn chat_item(&self, id: &str, message_id: &str) -> Result<MessageRecord> {
        let raw = ChatListing::new(self.session)
            .message(id, message_id)
            .await?;
        chat_row(id, &raw)
            .filter(|r| r.message_id == message_id)
            .ok_or(Failure::NotFound)
    }

    pub(super) async fn channel_item(
        &self,
        addr: &Address,
        root: Option<&str>,
        id: &str,
    ) -> Result<MessageRecord> {
        let graph = self.graph();
        let team = &addr.team.id;
        let channel = &addr.channel.id;
        let target = graph::MessageTarget::channel(team, channel, id, root);
        let item = graph.channel_item(&target).await?;
        if item.id != id {
            return Err(Failure::CapabilityUnavailable);
        }
        channel_row(channel, root, &item)?.ok_or(Failure::NotFound)
    }

    async fn window(
        &self,
        id: &str,
        anchor: &str,
        direction: WindowDirection,
        limit: usize,
        page: &mut Page,
    ) -> Result<(Vec<MessageRecord>, Option<String>)> {
        let body = Messages::new(self.session)
            .window_body(id, anchor, direction, limit)
            .await?;
        let parsed = chatsvc::window::parse_message_window(&body)?;
        let mut rows = Vec::new();
        // Some window responses have only IDs. Hydrate only the requested window.
        for raw in body["messages"]
            .as_array()
            .into_iter()
            .flatten()
            .take(limit + 1)
        {
            let Some(message_id) = chatsvc::id_text(&raw["id"]).filter(|id| valid_id(id)) else {
                continue;
            };
            if !parsed.message_ids.contains(&message_id) {
                continue;
            }
            if let Some(row) = chat_row(id, raw) {
                rows.push(row);
            } else {
                match self.chat_item(id, &message_id).await {
                    Ok(row) => rows.push(row),
                    Err(Failure::NotFound) => page.warn("context_gap"),
                    Err(error) => return Err(error),
                }
            }
        }
        if body
            .pointer("/_metadata/backwardLink")
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())
            && parsed.older_cursor.is_none()
        {
            page.warn("continuation_unavailable");
        }
        Ok((rows, parsed.older_cursor))
    }

    pub async fn chat_history(&self, input: &History, page: &mut Page) -> Result<()> {
        let id = &input.conversation_id;
        let state = self.chat_state(id).await?;
        page.observe(&state);
        if let Some(until) = state.history_cleared_ms {
            page.state.pending.retain(|row| {
                row["time"]
                    .as_str()
                    .and_then(|v| v.parse::<chrono::DateTime<chrono::Utc>>().ok())
                    .is_some_and(|time| time.timestamp_millis() > until)
            });
        }
        page.output = json!({"conversation_id":id});
        let listing = ChatListing::new(self.session);
        if !page.state.pending.is_empty() {
            return Ok(());
        }
        for _ in 0..MAX_SCAN {
            if !page.more() {
                break;
            }
            let next = page.start();
            let mut rows = if let Some(anchor) = input.before_message_id.as_deref() {
                let position = next.as_deref().unwrap_or(anchor);
                let (mut rows, older) = self
                    .window(
                        id,
                        position,
                        WindowDirection::Backward,
                        (page.limit + 1).min(50),
                        page,
                    )
                    .await?;
                if !page.state.anchor_found {
                    let bound = match rows.iter().find(|r| r.message_id == anchor) {
                        Some(row) => row.clone(),
                        None => self.chat_item(id, anchor).await?,
                    };
                    if cleared(&state, &bound) || bound.deleted {
                        return Err(Failure::NotFound);
                    }
                    page.state.before_time = Some(bound.created_at);
                    page.state.anchor_found = true;
                }
                if let Some(time) = page.state.before_time {
                    rows.retain(|row| order(row) < (time, anchor));
                }
                page.next(older);
                rows
            } else {
                let result = match next {
                    Some(link) => listing.messages_at(id, &link).await?,
                    None => listing.messages(id, page.limit).await?,
                };
                if result.older_unfollowed {
                    page.warn("continuation_unavailable");
                }
                page.next(result.older_link);
                let rows: Vec<_> = result
                    .messages
                    .iter()
                    .filter_map(|raw| chat_row(id, raw))
                    .collect();
                if rows.len() != result.messages.len() {
                    page.warn("unmapped_messages");
                }
                rows
            };
            rows.sort_by(|a, b| order(b).cmp(&order(a)));
            for row in rows {
                if cleared(&state, &row) {
                    continue;
                }
                if !row.deleted && !Key::of(&row).hidden(&page.deleted) {
                    page.push(self.view(&row, None, 0)?);
                }
                page.index(row);
            }
            if !page.state.pending.is_empty() {
                break;
            }
        }
        Ok(())
    }

    pub async fn posts(&self, input: &History, read: &Read, page: &mut Page) -> Result<()> {
        let id = &input.conversation_id;
        let addr = self.resolve(id, input.team_id.as_deref()).await?;
        let graph = self.graph();
        let root = input.thread_root_id.as_deref();
        page.output = json!({"conversation_id":id,"team_id":addr.team.id,"thread_root_id":root});
        if let Some(root) = root {
            let row = self.channel_item(&addr, None, root).await?;
            if row.deleted || Key::of(&row).hidden(&page.deleted) {
                page.output["root"] = Value::Null;
                page.warn("root_deleted");
                page.index(row);
                page.state.pending.clear();
                page.state.next = None;
                return Ok(());
            }
            let view = self.view(&row, Some(&addr), 0)?;
            if matches!(read, Read::Thread(_)) {
                if view["truncated"] == true {
                    page.warn("text_truncated");
                }
                page.output["root"] = view;
            } else if !page.state.started && input.before_message_id.is_none() {
                page.push(view);
            }
            page.index(row);
            // Reply ordering can differ between service pages. Resolve the
            // exclusive bound once and apply the same (time, ID) on every page.
            if let Some(before) = input.before_message_id.as_deref()
                && page.state.before_time.is_none()
            {
                if before == root {
                    return Ok(());
                }
                let bound = self.channel_item(&addr, Some(root), before).await?;
                if bound.deleted || Key::of(&bound).hidden(&page.deleted) {
                    return Err(Failure::NotFound);
                }
                page.state.before_time = Some(bound.created_at);
                page.state.anchor_found = true;
            }
        }
        if page.state.started && !page.state.pending.is_empty() {
            return Ok(());
        }
        for _ in 0..MAX_SCAN {
            if !page.more() {
                break;
            }
            let next = page.start();
            let result = graph
                .channel_page(&addr.team.id, id, root, page.limit, next.as_deref())
                .await?;
            page.next(result.next_link);
            let mut values = Vec::new();
            for entry in result.items {
                let Some(row) = channel_row(id, root, &entry)? else {
                    page.warn("unmapped_messages");
                    continue;
                };
                if row.deleted || Key::of(&row).hidden(&page.deleted) {
                    page.index(row);
                    continue;
                }
                let mut value = self.view(&row, Some(&addr), 0)?;
                let mut activity = row.created_at;
                if root.is_none() {
                    activity = entry
                        .replies
                        .iter()
                        .chain(std::iter::once(&entry))
                        .flat_map(|m| [m.last_modified_date_time, m.created_date_time])
                        .flatten()
                        .max()
                        .unwrap_or(activity);
                    value["last_activity_at"] = json!(activity);
                    value["preview_reply_count"] = json!(entry.replies.len());
                    value["replies_loaded"] = json!(false);
                }
                values.push((activity, row.message_id.clone(), value));
                page.index(row);
            }
            // Graph orders posts by thread activity, which can be newer than the post.
            values.sort_by(|a, b| {
                let order = (a.0, &a.1).cmp(&(b.0, &b.1));
                if root.is_none() {
                    order.reverse()
                } else {
                    order
                }
            });
            for (time, id, value) in values {
                if let Some(anchor) = &input.before_message_id {
                    if let Some(bound) = page.state.before_time {
                        if (time, &id) >= (bound, anchor) {
                            continue;
                        }
                    } else if !page.state.anchor_found {
                        page.state.anchor_found = *anchor == id;
                        continue;
                    }
                }
                page.push(value);
            }
            if !page.state.pending.is_empty() {
                break;
            }
        }
        if input.before_message_id.is_some() && !page.state.anchor_found && !page.more() {
            return Err(Failure::NotFound);
        }
        Ok(())
    }

    async fn channel_context(
        &self,
        addr: &Address,
        anchor: &MessageRecord,
        page: &mut Page,
    ) -> Result<Vec<MessageRecord>> {
        let graph = self.graph();
        let mut next = None;
        let mut visited = HashSet::new();
        let mut rows = Vec::new();
        for _ in 0..MAX_SCAN {
            let result = graph
                .channel_page(
                    &addr.team.id,
                    &addr.channel.id,
                    anchor.reply_to_id.as_deref(),
                    50,
                    next.as_deref(),
                )
                .await?;
            for item in result.items {
                if let Some(row) =
                    channel_row(&addr.channel.id, anchor.reply_to_id.as_deref(), &item)?
                {
                    rows.push(row);
                }
            }
            next = result.next_link;
            if next.is_none() {
                return Ok(rows);
            }
            if !visited.insert(next.clone()) {
                break;
            }
        }
        page.warn("context_gap");
        Ok(rows)
    }

    pub async fn message(&self, input: &Item, link_only: bool, page: &mut Page) -> Result<()> {
        let id = &input.conversation_id;
        let msg = &input.message_id;
        let root = input.thread_root_id.as_deref().filter(|root| *root != msg);
        let mut addr = None;
        let mut chat = None;
        let anchor = if valid_channel(id) {
            let channel = self.resolve(id, input.team_id.as_deref()).await?;
            let result = self.channel_item(&channel, root, msg).await;
            addr = Some(channel);
            match result {
                Err(Failure::NotFound) if input.thread_root_id.is_none() => {
                    return Err(Failure::ThreadRootRequired);
                }
                other => other?,
            }
        } else {
            let state = self.chat_state(id).await?;
            page.observe(&state);
            let row = self.chat_item(id, msg).await?;
            if cleared(&state, &row) {
                return Err(Failure::NotFound);
            }
            chat = Some(state);
            row
        };
        if anchor.deleted || Key::of(&anchor).hidden(&page.deleted) {
            page.warn("message_deleted");
            page.output = if link_only {
                json!({"link":null,"deleted":true})
            } else {
                json!({"message":null,"deleted":true,"version":super::view::version(&anchor),"before":[],"after":[]})
            };
            page.index(anchor);
            return Ok(());
        }
        if link_only {
            page.output = json!({"conversation_id":id,"message_id":msg,"thread_root_id":input.thread_root_id,
                "link":self.link(&anchor,addr.as_ref())});
        } else {
            let item = self.view(&anchor, addr.as_ref(), input.text_offset.unwrap_or(0))?;
            if item["truncated"] == true {
                page.warn("text_truncated");
            }
            let before = input.context_before.unwrap_or(0);
            let after = input.context_after.unwrap_or(0);
            let mut previous = Vec::new();
            let mut following = Vec::new();
            if before + after > 0 {
                let mut context = match &addr {
                    Some(addr) => self.channel_context(addr, &anchor, page).await?,
                    None => {
                        self.window(
                            id,
                            msg,
                            WindowDirection::Bidirectional,
                            2 * before.max(after) + 1,
                            page,
                        )
                        .await?
                        .0
                    }
                };
                context.sort_by(|a, b| order(a).cmp(&order(b)));
                context.dedup_by(|a, b| a.message_id == b.message_id);
                if !context.iter().any(|r| r.message_id == *msg) {
                    page.warn("context_gap");
                }
                for row in context {
                    if row.message_id == *msg || chat.as_ref().is_some_and(|s| cleared(s, &row)) {
                        continue;
                    }
                    if !row.deleted && !Key::of(&row).hidden(&page.deleted) {
                        let value = self.view(&row, addr.as_ref(), 0)?;
                        if order(&row) < order(&anchor) {
                            previous.push(value);
                        } else {
                            following.push(value);
                        }
                    }
                    page.index(row);
                }
                previous.drain(..previous.len().saturating_sub(before));
                following.truncate(after);
            }
            page.output = json!({"message":item,"before":previous,"after":following});
        }
        page.index(anchor);
        Ok(())
    }
}
