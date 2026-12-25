use std::collections::{BTreeSet, HashMap, HashSet};
use std::time::Instant;

use crate::Access;
use chatsvc::ChatListing;
use chatsvc::substrate_search::{
    MessageFilter, QueryRequest, QueryScope, SearchIdentity, SearchSession, SubstrateSearch,
};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use store::MessageRecord;

use super::catalog::DIRECTORY_BATCH;
use super::history::{channel_row, chat_row, cleared};
use super::paging::{Cache, Key, MAX_ROWS};
use super::{
    Filter, List, Mode, Page, Reader, Search, Settings, allowed, valid_channel, valid_chat,
    valid_id,
};
use crate::error::{Failure, Result};

fn matches_record(
    row: &MessageRecord,
    filter: &Filter,
    since: Option<DateTime<Utc>>,
    me: &str,
    horizon: Option<i64>,
) -> bool {
    !row.deleted
        && since.is_none_or(|t| row.created_at >= t)
        && filter
            .from_user_id
            .as_ref()
            .is_none_or(|user| row.sender_id.as_ref() == Some(user))
        && (filter.unread_only != Some(true)
            || (row.sender_id.as_deref() != Some(me)
                && horizon.is_some_and(|time| row.created_at.timestamp_millis() > time)))
        && (filter.mentions_me != Some(true)
            || teams_core::mentions(row)
                .iter()
                .any(|m| m.user_id.as_deref() == Some(me)))
        && (filter.has_attachments != Some(true)
            || !teams_core::attachments(row).is_empty()
            || !teams_core::images(row).is_empty())
}

impl Cache {
    pub fn local_hits(&self, input: &Search, settings: &Settings) -> Result<Vec<Value>> {
        let Some(store) = &self.store else {
            return Ok(vec![]);
        };
        let filter = &input.filter;
        let since = filter.since()?;
        let me = &settings
            .identity
            .as_ref()
            .ok_or(Failure::LoginRequired)?
            .user_id;
        let hits = store
            .search_messages(&input.query, filter.conversation_id.as_deref(), MAX_ROWS)
            .map_err(|_| Failure::CacheUnavailable)?;
        let mut output = Vec::new();
        for hit in hits {
            let id = &hit.conversation_id;
            if !allowed(settings, id) {
                continue;
            }
            let Some(row) = store
                .scoped_message(id, hit.thread_root_id.as_deref(), &hit.message_id)
                .map_err(|_| Failure::CacheUnavailable)?
            else {
                continue;
            };
            if !self.indexed_keys.contains(&Key::of(&row))
                || Key::of(&row).hidden(&self.deleted)
                || !matches_record(&row, filter, since, me, self.unread.get(id).copied())
            {
                continue;
            }
            let root =
                valid_channel(id).then_some(hit.thread_root_id.as_ref().unwrap_or(&hit.message_id));
            output.push(json!({
                "conversation_id":id, "message_id":hit.message_id, "thread_root_id":root,
                "time":hit.created_at, "sender":hit.sender_name,"sender_id":row.sender_id,
                "snippet":hit.snippet.replace([store::HIGHLIGHT_START,store::HIGHLIGHT_END],"").chars().take(1000).collect::<String>(),
                "source":"cache"
            }));
        }
        Ok(output)
    }
}

impl Page {
    pub fn local_search(&mut self) {
        self.warn("session_pages_only");
        if !self.state.started {
            self.start();
            self.state.as_of = self.state.cache_as_of;
            for hit in std::mem::take(&mut self.local_hits) {
                self.push(hit);
            }
        }
    }
}

impl Reader<'_> {
    async fn check_search_chats(
        &self,
        ids: BTreeSet<&str>,
        page: &mut Page,
    ) -> Result<HashMap<String, Option<i64>>> {
        let mut checked = HashMap::new();
        let listing = ChatListing::new(self.session);
        let ids: Vec<_> = ids.into_iter().collect();
        for batch in ids.chunks(DIRECTORY_BATCH) {
            let rows = listing.conversations(batch).await?;
            for (id, raw) in batch.iter().zip(rows) {
                let state = Self::checked_state(id, &raw)?;
                page.observe(&state);
                checked.insert(state.id, state.history_cleared_ms);
            }
        }
        Ok(checked)
    }

    pub async fn search(&self, input: &Search, page: &mut Page) -> Result<()> {
        if !page.state.pending.is_empty() {
            return Ok(());
        }
        let first = !page.state.started;
        let offset = page.start().and_then(|v| v.parse().ok()).unwrap_or(0);
        let filter = &input.filter;
        let since = filter.since()?;
        let mut query = QueryRequest::new(input.query.trim(), QueryScope::Messages).page(offset);
        query.size = query.size.min(page.limit);
        if let Some(id) = filter.conversation_id.as_ref().filter(|s| valid_chat(s)) {
            query.filters.push(MessageFilter::InChat {
                thread_id: id.clone(),
            });
        }
        if filter.mentions_me == Some(true) {
            query.filters.push(MessageFilter::MentionsMe);
        }
        if filter.has_attachments == Some(true) {
            query.filters.push(MessageFilter::HasAttachment);
        }
        if let Some(user) = &filter.from_user_id {
            query.filters.push(MessageFilter::FromSender {
                mri: format!("8:orgid:{user}"),
            });
        }
        let identity = &self.account.identity;
        let client = SubstrateSearch::new(
            self.session,
            SearchIdentity {
                user_id: identity.user_id.clone(),
                tenant_id: identity.tenant_id.clone(),
            },
        );
        let session = page.state.search.get_or_insert_with(SearchSession::new);
        let started = Instant::now();
        let results = client.query(session, &query).await?.messages;
        let query_ms = started.elapsed().as_millis();
        let mut candidates = Vec::new();
        let mut chats = BTreeSet::new();
        let mut channels = HashSet::new();
        for hit in &results.items {
            let id = &hit.conversation_id;
            if !allowed(self.settings, id)
                || !valid_id(&hit.message_id)
                || filter
                    .conversation_id
                    .as_ref()
                    .is_some_and(|wanted| wanted != id)
                || filter.unread_only == Some(true) && hit.is_read != Some(false)
                || filter.mentions_me == Some(true) && !hit.is_mentioned
                || filter.has_attachments == Some(true) && !hit.has_attachments
                || since.is_some_and(|s| hit.sent_at.is_none_or(|at| at < s))
            {
                continue;
            }
            let sender = hit
                .sender_mri
                .as_deref()
                .map(|mri| mri.strip_prefix("8:orgid:").unwrap_or(mri));
            if filter
                .from_user_id
                .as_deref()
                .is_some_and(|user| Some(user) != sender)
            {
                continue;
            }
            let channel = valid_channel(id);
            if !channel && matches!(hit.thread_type.as_deref(), Some("topic" | "space")) {
                continue;
            }
            let parent = hit
                .root_message_id
                .as_ref()
                .filter(|root| channel && *root != &hit.message_id);
            if parent.is_some_and(|root| !valid_id(root))
                || Key(id.clone(), parent.cloned(), hit.message_id.clone()).hidden(&page.deleted)
            {
                continue;
            }
            let root = if channel {
                channels.insert(id.as_str());
                Some(parent.unwrap_or(&hit.message_id))
            } else {
                if id != "48:notes" {
                    chats.insert(id.as_str());
                }
                None
            };
            candidates.push((hit, root, sender));
        }
        let started = Instant::now();
        let expected = channels.len();
        if self.channel_addresses(channels).await?.len() != expected {
            return Err(Failure::NotFound);
        }
        let channels_ms = started.elapsed().as_millis();
        let started = Instant::now();
        let checked = self.check_search_chats(chats, page).await?;
        if input.include_diagnostics {
            page.output["diagnostics"] = json!({
                "query_ms": query_ms,
                "channels_ms": channels_ms,
                "chats_ms": started.elapsed().as_millis()
            });
        }
        for (hit, root, sender) in candidates {
            let id = &hit.conversation_id;
            if let Some(Some(until)) = checked.get(id)
                && hit.sent_at.is_none_or(|t| t.timestamp_millis() <= *until)
            {
                continue;
            }
            page.push(json!({
                "conversation_id":id,"message_id":hit.message_id,"thread_root_id":root,
                "time":hit.sent_at,"sender":hit.sender_name,"sender_id":sender,
                "snippet":hit.preview.chars().take(1000).collect::<String>(),"source":"server"
            }));
        }
        if results.more_available {
            page.next(Some((offset + query.size).to_string()));
        }
        if input.mode == Mode::Hybrid && first {
            for hit in std::mem::take(&mut page.local_hits) {
                if let Some(id) = hit["conversation_id"].as_str()
                    && let Some(Some(until)) = checked.get(id)
                    && hit["time"]
                        .as_str()
                        .and_then(|v| v.parse::<DateTime<Utc>>().ok())
                        .is_none_or(|time| time.timestamp_millis() <= *until)
                {
                    continue;
                }
                page.push(hit);
            }
        }
        Ok(())
    }

    /// Discover a bounded slice of the directory, keeping the rest for the next call.
    async fn recent_targets(&self, filter: &Filter, page: &mut Page) -> Result<()> {
        if let Some(id) = &filter.conversation_id {
            page.state.recent.push_back(id.clone());
            page.state.recent_channels = true;
            return Ok(());
        }
        if !page.state.recent_channels {
            match &self.settings.chats {
                Access::None => {}
                Access::Selected(ids) => page.state.recent.extend(ids.iter().cloned()),
                Access::All => {
                    let listing = ChatListing::new(self.session);
                    let url = page
                        .state
                        .catalog
                        .take()
                        .unwrap_or_else(|| listing.first_page_url(50));
                    let list = listing.catalog_page(&url).await?;
                    for raw in list.conversations {
                        if let Some(state) = chatsvc::ConversationState::from_conversation(&raw)
                            && valid_chat(&state.id)
                            && super::catalog::visible(&state)
                            && (state.id == "48:notes"
                                || teams_core::native::chat_type(&raw).is_some())
                        {
                            page.state.recent.push_back(state.id);
                        }
                    }
                    if let Some(next) = list.next_url {
                        page.state.catalog = listing
                            .catalog_continuation(&next)
                            .filter(|link| link != &url && page.follow(link));
                        if page.state.catalog.is_none() {
                            page.warn("continuation_unavailable");
                        }
                    }
                }
            }
            if page.state.catalog.is_some() {
                return Ok(());
            }
            page.state.recent_channels = true;
        }
        match &self.settings.channels {
            Access::None => {}
            Access::Selected(ids) => page.state.recent.extend(ids.iter().cloned()),
            Access::All => {
                let mut directory = Page::empty(50);
                directory.state.next = page.state.catalog.take();
                self.directory(&List::default(), false, &mut directory)
                    .await?;
                for row in directory.state.pending {
                    if let Some(id) = row["id"].as_str() {
                        page.state.recent.push_back(id.to_owned());
                    }
                }
                page.state.catalog = directory.state.next;
            }
        }
        Ok(())
    }

    pub async fn recent(&self, filter: &Filter, page: &mut Page) -> Result<()> {
        let since = *page.state.since.get_or_insert(
            filter
                .since()?
                .unwrap_or_else(|| Utc::now() - chrono::Duration::hours(24)),
        );
        page.output["since"] = json!(since);
        page.output["coverage"] = json!(page.state.coverage);
        if !page.state.pending.is_empty() {
            return Ok(());
        }
        page.start();
        if page.state.recent.is_empty() {
            self.recent_targets(filter, page).await?;
        }
        let mut checked = Vec::new();
        let mut values = Vec::new();
        for _ in 0..6 {
            let Some(id) = page.state.recent.pop_front() else {
                break;
            };
            let mut rows = Vec::new();
            let mut address = None;
            let mut horizon = None;
            let next = page.state.recent_link.take();
            let older = if valid_chat(&id) {
                let state = self.chat_state(&id).await?;
                page.observe(&state);
                horizon = Some(state.read.consumed_until_ms);
                let listing = ChatListing::new(self.session);
                let data = if let Some(link) = &next {
                    listing.messages_at(&id, link).await?
                } else {
                    listing.messages(&id, 50).await?
                };
                if data.older_unfollowed {
                    page.warn("continuation_unavailable");
                }
                for raw in &data.messages {
                    match chat_row(&id, raw) {
                        Some(row) if !cleared(&state, &row) => rows.push(row),
                        None => page.warn("unmapped_messages"),
                        _ => {}
                    }
                }
                data.older_link.filter(|_| {
                    data.covered_from_ms
                        .is_none_or(|ms| ms >= since.timestamp_millis())
                })
            } else {
                let addr = self.resolve(&id, None).await?;
                if filter.unread_only == Some(true) {
                    horizon = Some(self.state(&id).await?.1.read.consumed_until_ms);
                }
                let data = self
                    .graph()
                    .channel_page(&addr.team.id, &id, None, 20, next.as_deref())
                    .await?;
                address = Some(addr);
                for post in data.items {
                    if let Some(row) = channel_row(&id, None, &post)? {
                        rows.push(row);
                    } else {
                        page.warn("unmapped_messages");
                    }
                    if post.replies.len() >= 200 {
                        page.warn("expand_thread_for_more_replies");
                    }
                    for reply in post.replies {
                        if let Some(row) = channel_row(&id, Some(&post.id), &reply)? {
                            rows.push(row);
                        } else {
                            page.warn("unmapped_messages");
                        }
                    }
                }
                data.next_link
            };
            if let Some(ms) = horizon {
                page.unread.insert(id.clone(), ms);
            }
            let oldest = rows.iter().map(|r| r.created_at).min();
            checked.push(json!({"conversation_id":id,"oldest_seen":oldest,"more":older.is_some()}));
            for row in rows {
                if matches_record(
                    &row,
                    filter,
                    Some(since),
                    &self.account.identity.user_id,
                    horizon,
                ) && !Key::of(&row).hidden(&page.deleted)
                {
                    values.push((
                        row.created_at,
                        row.message_id.clone(),
                        row.conversation_id.clone(),
                        row.reply_to_id.clone(),
                        self.view(&row, address.as_ref(), 0)?,
                    ));
                }
                page.index(row);
            }
            if let Some(older) = older {
                if Some(&older) == next.as_ref() || !page.follow(&older) {
                    page.warn("continuation_unavailable");
                } else {
                    page.state.recent.push_front(id);
                    page.state.recent_link = Some(older);
                    break;
                }
            }
            if values.len() >= page.limit {
                break;
            }
        }
        values.sort_by(|a, b| (&b.0, &b.1, &b.2, &b.3).cmp(&(&a.0, &a.1, &a.2, &a.3)));
        for (_, _, _, _, value) in values {
            page.push(value);
        }
        page.output["coverage"] = json!(checked);
        page.state.coverage = checked;
        if page.state.catalog.is_some() || !page.state.recent.is_empty() {
            page.state.next = Some("batch".into());
        }
        Ok(())
    }
}
