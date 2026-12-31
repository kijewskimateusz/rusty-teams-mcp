use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;
use tokio::time::Instant;

use chatsvc::substrate_search::SearchSession;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use store::{MessageRecord, Store};
use uuid::Uuid;

use super::{Mode, Read, Settings};
use crate::error::{Failure, Result};
use crate::policy::PolicyView;

const MAX_PAGE: usize = 1024 * 1024;
// Reserve space for cursor, timestamps, warnings, field names and separators.
const METADATA_BUDGET: usize = 2048;
const CURSOR_TTL: Duration = Duration::from_secs(15 * 60);
const MAX_CURSORS: usize = 48;
const MAX_CURSOR_BYTES: usize = 16 * 1024 * 1024;
const MAX_INDEX_BYTES: usize = 24 * 1024 * 1024;
pub const MAX_ROWS: usize = 2048;

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Key(pub String, pub Option<String>, pub String);

impl Key {
    pub fn of(row: &MessageRecord) -> Self {
        Self(
            row.conversation_id.clone(),
            row.reply_to_id.clone(),
            row.message_id.clone(),
        )
    }
    pub fn hidden(&self, deleted: &HashSet<Key>) -> bool {
        deleted.contains(self)
            || self
                .1
                .as_ref()
                .is_some_and(|root| deleted.contains(&Self(self.0.clone(), None, root.clone())))
    }
}

/// All remote continuations and buffered tails stay inside this profile generation.
#[derive(Clone, Default)]
pub struct Progress {
    access: Option<Settings>,
    pub team_channels: HashMap<String, Vec<String>>,
    pub started: bool,
    pub next: Option<String>,
    pub pending: VecDeque<Value>,
    /// Filtered references only. Re-read the current source before exposing a preview.
    pub collection: VecDeque<(Key, Option<DateTime<Utc>>)>,
    pub seen: HashSet<[u8; 32]>,
    pub links: HashSet<[u8; 32]>,
    pub anchor_found: bool,
    pub before_time: Option<DateTime<Utc>>,
    pub search: Option<SearchSession>,
    pub horizons: Option<chatsvc::ActivityHorizons>,
    pub since: Option<DateTime<Utc>>,
    pub recent: VecDeque<String>,
    pub recent_channels: bool,
    pub catalog: Option<String>,
    pub recent_link: Option<String>,
    pub coverage: Vec<Value>,
    pub cache_as_of: Option<DateTime<Utc>>,
    pub as_of: Option<DateTime<Utc>>,
    pub warnings: Vec<&'static str>,
}

impl Progress {
    fn bytes(&self) -> usize {
        let metadata = serde_json::to_vec(&(&self.access, &self.team_channels))
            .map_or(MAX_CURSOR_BYTES, |v| v.len());
        metadata
            + self
                .pending
                .iter()
                .map(|v| v.to_string().len())
                .sum::<usize>()
            + self
                .collection
                .iter()
                .map(|(key, _)| {
                    key.0.len() + key.1.as_ref().map_or(0, String::len) + key.2.len() + 128
                })
                .sum::<usize>()
            + self.recent.iter().map(String::len).sum::<usize>()
            + (self.seen.len() + self.links.len()) * 64
            + self
                .coverage
                .iter()
                .map(|v| v.to_string().len())
                .sum::<usize>()
            + [&self.next, &self.catalog, &self.recent_link]
                .into_iter()
                .flatten()
                .map(String::len)
                .sum::<usize>()
    }
}

struct Cursor {
    token: String,
    issued: Instant,
    request: Read,
    progress: Progress,
    bytes: usize,
}

#[derive(Default)]
pub struct Cache {
    revision: u64,
    pub store: Option<Store>,
    pub(super) indexed_keys: HashSet<Key>,
    indexed: usize,
    bytes: usize,
    pub as_of: Option<DateTime<Utc>>,
    pub deleted: HashSet<Key>,
    pub unread: HashMap<String, i64>,
    cleared: HashMap<String, i64>,
    cursors: VecDeque<Cursor>,
}

pub struct Page {
    revision: u64,
    pub state: Progress,
    pub limit: usize,
    pub output: Value,
    pub rows: Vec<MessageRecord>,
    pub deleted: HashSet<Key>,
    pub local_hits: Vec<Value>,
    pub unread: HashMap<String, i64>,
    cleared: HashMap<String, i64>,
    hidden: HashSet<String>,
}

impl Page {
    // Read access is continuous, but the next send uses the current grants.
    // Refresh buffered rows before counting their bytes against the page limit.
    pub(crate) fn add_write_policies(&mut self, read: &Read, current: &Settings) {
        match read {
            Read::Chats(_) | Read::Channels(_) => {
                let view = if matches!(read, Read::Chats(_)) {
                    PolicyView::Chats
                } else {
                    PolicyView::Channels
                };
                for row in self.state.pending.iter_mut().take(self.limit) {
                    if let Some(id) = row["id"].as_str() {
                        row["write_policies"] = view.policies(current, Some(id));
                    }
                }
            }
            Read::Conversation(input) => {
                self.output["write_policies"] =
                    PolicyView::Conversation.policies(current, Some(&input.conversation_id));
            }
            _ => {}
        }
    }

    pub(crate) fn restrict(&mut self, read: &Read, settings: &Settings) -> Result<()> {
        read.authorize(settings)?;
        let allowed = |id: &str| super::allowed(settings, id);
        let alert = |row: &Value| match row["target"]["conversation_id"].as_str() {
            Some(id) => allowed(id),
            None => settings.activity == crate::profile::ActivityAccess::IncludingGeneral,
        };
        if matches!(read, Read::Notification(_))
            && self.output.get("notification").is_some()
            && !alert(&self.output["notification"])
        {
            return Err(Failure::AccessDenied);
        }
        let state = &mut self.state;
        state.pending.retain(|row| match read {
            Read::Notifications(_) => alert(row),
            Read::Chats(_) | Read::Channels(_) => row["id"].as_str().is_some_and(allowed),
            Read::Teams(_) => row["id"]
                .as_str()
                .and_then(|id| state.team_channels.get(id))
                .is_some_and(|ids| ids.iter().any(|id| allowed(id))),
            Read::Search(_) | Read::Recent(_) | Read::Saved(_) => {
                row["conversation_id"].as_str().is_some_and(allowed)
            }
            _ => true,
        });
        state.collection.retain(|(k, _)| allowed(&k.0));
        if state.recent.front().is_some_and(|id| !allowed(id)) {
            state.recent_link = None;
        }
        state.recent.retain(|id| allowed(id));
        state
            .coverage
            .retain(|row| row["conversation_id"].as_str().is_some_and(allowed));
        if matches!(read, Read::Recent(_)) {
            self.output["coverage"] = json!(state.coverage);
        }
        self.rows.retain(|row| allowed(&row.conversation_id));
        self.unread.retain(|id, _| allowed(id));
        state.access = Some(settings.clone());
        Ok(())
    }

    pub fn empty(limit: usize) -> Self {
        Self {
            revision: 0,
            state: Progress::default(),
            limit,
            output: json!({}),
            rows: vec![],
            deleted: HashSet::new(),
            local_hits: vec![],
            unread: HashMap::new(),
            cleared: HashMap::new(),
            hidden: HashSet::new(),
        }
    }

    pub fn warn(&mut self, warning: &'static str) {
        if !self.state.warnings.contains(&warning) {
            self.state.warnings.push(warning);
        }
    }

    pub fn more(&self) -> bool {
        !self.state.started || self.state.next.is_some()
    }

    pub fn start(&mut self) -> Option<String> {
        self.state.started = true;
        self.state.as_of = Some(Utc::now());
        self.state.next.take()
    }

    pub fn follow(&mut self, link: &str) -> bool {
        if link.len() > 16384
            || !self
                .state
                .links
                .insert(Sha256::digest(link.as_bytes()).into())
        {
            self.warn("continuation_unavailable");
            return false;
        }
        true
    }

    pub fn next(&mut self, next: Option<String>) {
        self.state.next = next.filter(|link| self.follow(link));
    }

    pub fn observe(&mut self, state: &chatsvc::ConversationState) {
        self.unread
            .insert(state.id.clone(), state.read.consumed_until_ms);
        if !super::catalog::visible(state) {
            self.hidden.insert(state.id.clone());
        }
        if let Some(until) = state.history_cleared_ms {
            self.cleared.insert(state.id.clone(), until);
        }
    }

    pub(super) fn enqueue_reference(&mut self, key: Key, stamp: Option<DateTime<Utc>>) {
        let digest = Sha256::digest(json!([key.0, key.1, key.2]).to_string().as_bytes());
        if !key.hidden(&self.deleted) && self.state.seen.insert(digest.into()) {
            self.state.collection.push_back((key, stamp));
        }
    }

    pub fn push(&mut self, value: Value) {
        let key = json!([
            value["conversation_id"],
            value["thread_root_id"],
            value["message_id"],
            value["id"],
            value["draft_id"],
            value["notification_id"]
        ]);
        if self
            .state
            .seen
            .insert(Sha256::digest(key.to_string().as_bytes()).into())
        {
            if value["truncated"] == true {
                self.warn("text_truncated");
            }
            self.state.pending.push_back(value);
        }
    }

    pub fn index(&mut self, row: MessageRecord) {
        if row.deleted {
            self.deleted.insert(Key::of(&row));
        }
        self.rows.push(row);
    }
}

impl Cache {
    pub(crate) fn restrict(&mut self, next: &Settings) {
        self.indexed_keys.retain(|key| super::allowed(next, &key.0));
        self.unread.retain(|id, _| super::allowed(next, id));
        self.cursors.retain_mut(|cursor| {
            let Some(access) = cursor.progress.access.as_mut() else {
                return false;
            };
            access.restrict_to(next);
            cursor.request.authorize(access).is_ok()
        });
    }

    pub(crate) fn limit_to_cursor(&self, read: &Read, settings: &mut Settings) -> Result<()> {
        if let (_, Some(token)) = read.pagination()
            && let Some(cursor) = self.cursors.iter().find(|c| c.token == token)
            && let Some(access) = &cursor.progress.access
        {
            settings.restrict_to(access);
            read.authorize(settings)?;
        }
        Ok(())
    }

    pub fn prepare(&self, read: &Read, settings: &Settings) -> Result<Page> {
        let (limit, token) = read.pagination();
        let state = match token {
            None => Progress::default(),
            Some(token) => {
                let cursor = self
                    .cursors
                    .iter()
                    .find(|c| c.token == token)
                    .ok_or(Failure::CursorExpired)?;
                if cursor.issued.elapsed() >= CURSOR_TTL || cursor.request != read.signature() {
                    return Err(Failure::CursorExpired);
                }
                cursor.progress.clone()
            }
        };
        if let Read::Image(input) = read
            && Key(
                input.conversation_id.clone(),
                input.root().map(str::to_owned),
                input.message_id.clone(),
            )
            .hidden(&self.deleted)
        {
            return Err(Failure::NotFound);
        }
        if let Read::Message(item) | Read::Link(item) = read
            && item.thread_root_id.is_none()
            && crate::profile::valid_channel(&item.conversation_id)
            && let Some(store) = &self.store
        {
            if store
                .message_scopes(&item.conversation_id, &item.message_id)
                .map_err(|_| Failure::CacheUnavailable)?
                .iter()
                .any(Option::is_some)
            {
                return Err(Failure::ThreadRootRequired);
            }
        }
        let mut page = Page {
            revision: self.revision,
            state,
            deleted: self.deleted.clone(),
            ..Page::empty(limit)
        };
        if let Read::Search(input) = read
            && input.mode != Mode::Server
            && !page.state.started
        {
            page.state.cache_as_of = self.as_of;
            page.local_hits = self.local_hits(input, settings)?;
        }
        page.restrict(read, settings)?;
        Ok(page)
    }

    pub(crate) fn observe_visibility(&mut self, page: &Page, allowed: impl Fn(&str) -> bool) {
        // A newly observed history clear invalidates even search snapshots
        // made before the clear. Never return their buffered snippets.
        if page
            .hidden
            .iter()
            .any(|id| allowed(id) && self.unread.contains_key(id))
            || page.cleared.iter().any(|(id, until)| {
                allowed(id) && self.cleared.get(id).is_none_or(|old| old < until)
            })
        {
            self.reset_index();
            self.cursors.clear();
            if self.cleared.len() + page.cleared.len() > MAX_ROWS {
                self.cleared.clear();
            }
            self.cleared.extend(
                page.cleared
                    .iter()
                    .filter(|(id, _)| allowed(id))
                    .map(|(id, until)| (id.clone(), *until)),
            );
        }
    }

    fn remember(&mut self, page: &Page) -> Result<()> {
        self.observe_visibility(page, |_| true);
        if page.rows.is_empty() {
            return Ok(());
        }
        if page.deleted != self.deleted {
            // Buffered results can still contain the old body or a stale search hit.
            self.cursors.clear();
            if page.deleted.len() > MAX_ROWS {
                self.reset_index();
                self.deleted = page
                    .rows
                    .iter()
                    .filter(|row| row.deleted)
                    .map(Key::of)
                    .take(MAX_ROWS)
                    .collect();
            } else {
                self.deleted.clone_from(&page.deleted);
            }
        }
        let bytes: usize = page
            .rows
            .iter()
            .map(|r| {
                r.body_html.len()
                    + r.attachments_json.len()
                    + r.mentions_json.len()
                    + r.reactions_json.len()
                    + r.links_json.len()
                    + r.subject.as_ref().map_or(0, String::len)
                    + r.sender_name.as_ref().map_or(0, String::len)
                    + 1024
            })
            .sum();
        if self.indexed + page.rows.len() > MAX_ROWS || self.bytes + bytes > MAX_INDEX_BYTES {
            self.reset_index();
        }
        if bytes > MAX_INDEX_BYTES || page.rows.len() > MAX_ROWS {
            return Ok(());
        }
        for row in &page.rows {
            if let Some(ms) = page.unread.get(&row.conversation_id) {
                self.unread.insert(row.conversation_id.clone(), *ms);
            }
        }
        if self.store.is_none() {
            self.store = Some(Store::open_in_memory().map_err(|_| Failure::CacheUnavailable)?);
        }
        self.store
            .as_ref()
            .unwrap()
            .upsert_older_messages(&page.rows)
            .map_err(|_| Failure::CacheUnavailable)?;
        self.indexed_keys.extend(page.rows.iter().map(Key::of));
        self.indexed += page.rows.len();
        self.bytes += bytes;
        self.as_of = Some(Utc::now());
        Ok(())
    }

    /// Pushes are invalidations, not message bodies. Drop stale pages and
    /// retain known deletions even if the Microsoft search index lags behind.
    pub fn invalidate_changes(&mut self, deleted: Option<(&str, Option<&str>, &str)>) {
        self.revision = self.revision.wrapping_add(1);
        self.reset_index();
        self.cursors.clear();
        if let Some((id, root, message)) = deleted {
            if self.deleted.len() >= MAX_ROWS {
                self.deleted.clear();
            }
            self.deleted
                .insert(Key(id.into(), root.map(str::to_owned), message.into()));
        }
    }

    fn reset_index(&mut self) {
        self.store = None;
        self.indexed_keys.clear();
        self.unread.clear();
        self.bytes = 0;
        self.indexed = 0;
        self.as_of = None;
    }

    pub fn finish(&mut self, read: &Read, mut page: Page) -> Result<Value> {
        if self.revision != page.revision && !matches!(read, Read::Me) {
            return Err(Failure::ResyncRequired);
        }
        self.remember(&page)?;
        let (field, reverse) = match read {
            Read::Chats(_) => ("chats", false),
            Read::Channels(_) => ("channels", false),
            Read::Teams(_)
            | Read::Threads(_)
            | Read::Notifications(_)
            | Read::Scheduled(_)
            | Read::Saved(_)
            | Read::Pins(_) => ("items", false),
            Read::Thread(_) => ("replies", false),
            Read::Messages(a) => (
                "messages",
                a.thread_root_id.is_none() && crate::profile::valid_chat(&a.conversation_id),
            ),
            Read::Recent(_) => ("messages", false),
            Read::Search(_) => ("hits", false),
            _ => ("", false),
        };
        let mut bytes = page.output.to_string().len() + METADATA_BUDGET;
        if bytes > MAX_PAGE {
            return Err(Failure::ResponseTooLarge);
        }
        if !field.is_empty() {
            let mut rows = Vec::new();
            while rows.len() < page.limit {
                let Some(row) = page.state.pending.front() else {
                    break;
                };
                let size = row.to_string().len() + 1;
                if bytes + size > MAX_PAGE {
                    if rows.is_empty() {
                        return Err(Failure::ResponseTooLarge);
                    }
                    page.warn("page_byte_limit");
                    break;
                }
                bytes += size;
                rows.push(page.state.pending.pop_front().unwrap());
            }
            if reverse {
                rows.reverse();
            }
            page.output[field] = Value::Array(rows);
        }
        if matches!(read, Read::Notifications(_)) {
            page.output["bell_count"] = json!(
                page.output["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|v| v["counts_for_bell"] == true)
                    .count()
            );
        }
        let more = !page.state.pending.is_empty()
            || !page.state.collection.is_empty()
            || page.state.next.is_some();
        if matches!(read, Read::Thread(_)) {
            page.output["replies_loaded"] = json!(
                !more
                    && page
                        .state
                        .warnings
                        .iter()
                        .all(|w| matches!(*w, "text_truncated" | "page_byte_limit"))
            );
        }
        page.output["partial"] = json!(more || !page.state.warnings.is_empty());
        page.output["warnings"] = json!(page.state.warnings);
        page.output["as_of"] = json!(page.state.as_of.unwrap_or_else(Utc::now));
        if matches!(read, Read::Search(s) if s.mode != Mode::Server) {
            page.output["cache_as_of"] = json!(page.state.cache_as_of);
        }
        let token = if more {
            let bytes = page.state.bytes();
            if bytes > MAX_CURSOR_BYTES {
                return Err(Failure::ResponseTooLarge);
            }
            self.cursors
                .retain(|cursor| cursor.issued.elapsed() < CURSOR_TTL);
            while self.cursors.len() >= MAX_CURSORS
                || self.cursors.iter().map(|c| c.bytes).sum::<usize>() + bytes > MAX_CURSOR_BYTES
            {
                self.cursors.pop_front();
            }
            let token = Uuid::new_v4().simple().to_string();
            self.cursors.push_back(Cursor {
                token: token.clone(),
                issued: Instant::now(),
                request: read.signature(),
                progress: page.state,
                bytes,
            });
            Some(token)
        } else {
            None
        };
        if !field.is_empty() {
            page.output["next_cursor"] = json!(token);
        }
        page.output["source"] = json!(match read {
            Read::Search(input) if input.mode == Mode::Cache => "cache",
            Read::Search(input) if input.mode == Mode::Hybrid => "hybrid",
            _ => "server",
        });
        Ok(page.output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::requests::List;

    fn chats(cursor: Option<String>) -> Read {
        Read::Chats(List {
            cursor,
            ..Default::default()
        })
    }

    fn two_rows(cache: &mut Cache, size: usize) -> Value {
        let mut page = Page::empty(2);
        page.start();
        for n in 0..2 {
            page.push(json!({"id":format!("19:{n}@thread.v2"),"title":"a".repeat(size)}));
        }
        cache.finish(&chats(None), page).unwrap()
    }

    #[test]
    fn buffered_pages_keep_continuous_scope_after_restoring_a_grant() {
        use crate::Access;
        let mut cache = Cache::default();
        let a = "19:a@thread.v2";
        let b = "19:b@thread.v2";
        let original = Settings {
            chats: Access::Selected([a.into(), b.into()].into()),
            ..Default::default()
        };
        let mut page = cache.prepare(&chats(None), &original).unwrap();
        page.start();
        page.limit = 1;
        for id in [a, b] {
            page.push(json!({"id":id,"title":id}));
        }
        let first = cache.finish(&chats(None), page).unwrap();
        let next = chats(Some(first["next_cursor"].as_str().unwrap().into()));
        let mut current = original.clone();
        current.chats = Access::Selected([a.into()].into());
        cache.restrict(&current);
        current.chats = Access::All;
        cache.restrict(&current);
        cache.limit_to_cursor(&next, &mut current).unwrap();
        assert_eq!(current.chats, Access::Selected([a.into()].into()));
        let page = cache.prepare(&next, &current).unwrap();
        let result = cache.finish(&next, page).unwrap();
        assert_eq!(result["chats"], json!([]));
        assert!(result["next_cursor"].is_null());
        assert!(!result.to_string().contains(b));
    }

    #[test]
    fn large_pages_resume_inside_the_byte_limit() {
        let mut cache = Cache::default();
        let data = two_rows(&mut cache, MAX_PAGE / 2);
        assert!(data.to_string().len() <= MAX_PAGE);
        assert_eq!(data["chats"].as_array().unwrap().len(), 1);
        assert_eq!(data["warnings"][0], "page_byte_limit");
        let read = chats(Some(data["next_cursor"].as_str().unwrap().into()));
        let page = cache
            .prepare(
                &read,
                &Settings {
                    chats: crate::Access::All,
                    ..Default::default()
                },
            )
            .unwrap();
        let next = cache.finish(&read, page).unwrap();
        assert_eq!(next["chats"][0]["id"], "19:1@thread.v2");
        assert!(next["next_cursor"].is_null());
    }

    #[test]
    fn cursor_cannot_cross_a_restart_expiry_or_eviction() {
        let mut cache = Cache::default();
        let first = two_rows(&mut cache, MAX_PAGE / 2);
        let read = chats(Some(first["next_cursor"].as_str().unwrap().into()));
        let expired = |c: &Cache| {
            matches!(
                c.prepare(&read, &Settings::default()),
                Err(Failure::CursorExpired)
            )
        };
        assert!(expired(&Cache::default()));
        assert!(!expired(&cache));
        let issued = cache.cursors[0].issued;
        cache.cursors[0].issued -= CURSOR_TTL;
        assert!(expired(&cache));
        cache.cursors[0].issued = issued;
        for _ in 0..MAX_CURSORS {
            let mut page = Page::empty(1);
            page.next(Some("private".into()));
            let output = cache.finish(&chats(None), page).unwrap();
            assert!(!output.to_string().contains("private"));
        }
        assert_eq!(cache.cursors.len(), MAX_CURSORS);
        assert!(expired(&cache));
    }
}
