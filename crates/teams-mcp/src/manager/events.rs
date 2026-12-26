//! A single observation period belongs to concurrent callers in one grant
//! generation. The final lease cancels it even when the MCP future is dropped.
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chatsvc::realtime::ChangeKind;
use chatsvc::{
    ACTIVITY_FEED_ID, MessageEvent, Realtime, RealtimeConfig, RealtimeEvent, StatusKind,
};
use chrono::{DateTime, Utc};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use super::{Generation, Manager, SessionLoss, Stage};
use crate::error::{CallError, CallResult, Failure, Result};
use crate::profile::{ActivityAccess, Settings, valid_channel};
use crate::requests::{Read, allowed, valid_id};

const CAPACITY: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    NewMessage,
    MessageUpdated,
    MessageDeleted,
    ReactionChanged,
    Activity,
}

#[derive(Clone, Default, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WaitForEvent {
    pub conversation_id: Option<String>,
    pub kinds: Option<Vec<Kind>>,
    /// Local cursor returned by a previous wait. Stale cursors report a gap.
    pub cursor: Option<String>,
    /// From 1 to 120 seconds. Default 30.
    pub timeout_seconds: Option<u64>,
}

impl WaitForEvent {
    fn validate(&self, settings: &Settings) -> Result<()> {
        let (chats, channels, activity) = settings.permissions();
        if !(1..=120).contains(&self.timeout_seconds.unwrap_or(30))
            || self
                .kinds
                .as_ref()
                .is_some_and(|k| k.is_empty() || k.len() > 5)
            || self
                .cursor
                .as_ref()
                .is_some_and(|v| v.is_empty() || v.len() > 128)
        {
            return Err(Failure::InvalidRequest);
        }
        if !(chats || channels || activity)
            || self
                .conversation_id
                .as_deref()
                .is_some_and(|id| !allowed(settings, id))
            || self.kinds.as_ref().is_some_and(|kinds| {
                kinds.iter().any(|kind| {
                    if *kind == Kind::Activity {
                        !activity
                    } else {
                        !(chats || channels)
                    }
                })
            })
        {
            return Err(Failure::AccessDenied);
        }
        Ok(())
    }

    fn accepts(&self, key: &Key) -> bool {
        self.conversation_id
            .as_ref()
            .is_none_or(|id| Some(id) == key.conversation_id.as_ref())
            && self
                .kinds
                .as_ref()
                .is_none_or(|kinds| kinds.contains(&key.kind))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Key {
    kind: Kind,
    conversation_id: Option<String>,
    thread_root_id: Option<String>,
    message_id: Option<String>,
    notification_id: Option<String>,
    version: String,
}

impl Key {
    fn decode(event: MessageEvent, settings: &Settings) -> Option<Self> {
        let meta = event.change?;
        let source = event.conversation_id?;
        let id = event.message_id.filter(|v| valid_id(v))?;
        if !valid_id(&meta.version) || meta.version.len() > 256 {
            return None;
        }
        let kind = match meta.kind {
            ChangeKind::NewMessage => Kind::NewMessage,
            ChangeKind::MessageUpdated => Kind::MessageUpdated,
            ChangeKind::ReactionChanged => Kind::ReactionChanged,
            ChangeKind::MessageDeleted => Kind::MessageDeleted,
            ChangeKind::Activity => Kind::Activity,
        };
        let (conversation_id, message_id, notification_id) = if kind == Kind::Activity {
            if source != ACTIVITY_FEED_ID || !settings.permissions().2 {
                return None;
            }
            if meta.source_id.is_none()
                && !(meta.general
                    && settings.activity == ActivityAccess::IncludingGeneral
                    && meta.source_message_id.is_none()
                    && meta.root_id.is_none())
            {
                return None;
            }
            (meta.source_id, meta.source_message_id, Some(id))
        } else {
            (Some(source), Some(id), None)
        };
        if conversation_id
            .as_deref()
            .is_some_and(|id| !allowed(settings, id))
            || message_id.as_deref().is_some_and(|id| !valid_id(id))
            || meta.root_id.as_deref().is_some_and(|id| !valid_id(id))
        {
            return None;
        }
        let thread_root_id = if conversation_id.as_deref().is_some_and(valid_channel) {
            meta.root_id.or_else(|| message_id.clone())
        } else {
            None
        };
        Some(Self {
            kind,
            conversation_id,
            thread_root_id,
            message_id,
            notification_id,
            version: meta.version,
        })
    }

    fn visible(&self, settings: &Settings) -> bool {
        (self.kind != Kind::Activity || settings.permissions().2)
            && self.conversation_id.as_deref().map_or(
                settings.activity == ActivityAccess::IncludingGeneral,
                |id| allowed(settings, id),
            )
    }

    fn view(&self, at: DateTime<Utc>) -> Value {
        let mut data = json!(self);
        data["received_at"] = json!(at);
        data["refresh"] = json!(if self.kind == Kind::Activity {
            "list_notifications"
        } else if self.thread_root_id.is_some() {
            "get_thread"
        } else if self.kind == Kind::MessageDeleted {
            "read_messages"
        } else {
            "get_message"
        });
        data
    }
}

struct Entry {
    revoked: bool,
    cursor: String,
    key: Key,
    at: DateTime<Utc>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Connection {
    Starting,
    Connected,
    Interrupted,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum GapReason {
    CursorUnavailable,
    Disconnected,
    ServiceLossBeforeReady,
    ServiceMessageLoss,
    ObserverOverflow,
    DecodeError,
    JournalOverflow,
}

struct Checkpoint {
    index: Option<usize>,
    epoch: u64,
    interrupted: bool,
}

struct Journal {
    start: String,
    entries: VecDeque<Entry>,
    epoch: u64,
    // Keep only the last occurrence of each fixed reason, even for long-lived
    // groups of overlapping waits. No service details or old cursors survive.
    last_gap: BTreeMap<GapReason, u64>,
    connection: Connection,
    failure: Option<Failure>,
    users: usize,
}

fn token() -> String {
    Uuid::new_v4().simple().to_string()
}

impl Journal {
    fn new() -> Self {
        Self {
            start: token(),
            entries: VecDeque::new(),
            epoch: 0,
            last_gap: BTreeMap::new(),
            connection: Connection::Starting,
            failure: None,
            users: 0,
        }
    }

    fn tail(&self) -> &str {
        self.entries
            .back()
            .map(|e| e.cursor.as_str())
            .unwrap_or(&self.start)
    }

    fn checkpoint(&self, cursor: Option<&str>) -> Checkpoint {
        let index = match cursor {
            None => Some(self.entries.len()),
            Some(value) if value == self.start => Some(0),
            Some(value) => self
                .entries
                .iter()
                .position(|e| e.cursor == value)
                .map(|p| p + 1),
        };
        Checkpoint {
            index,
            epoch: self.epoch,
            interrupted: self.connection == Connection::Interrupted,
        }
    }

    fn gap(&mut self, reason: GapReason) {
        self.epoch += 1;
        self.last_gap.insert(reason, self.epoch);
        self.start = token();
        self.entries.clear();
    }

    fn record(&mut self, key: Key, at: DateTime<Utc>) -> bool {
        if self
            .entries
            .iter()
            .any(|item| !item.revoked && item.key == key)
        {
            return false;
        }
        if self.entries.len() >= CAPACITY {
            self.gap(GapReason::JournalOverflow);
        }
        self.entries.push_back(Entry {
            revoked: false,
            cursor: token(),
            key,
            at,
        });
        true
    }

    fn answer(
        &self,
        input: &WaitForEvent,
        after: &Checkpoint,
        expired: bool,
        settings: &Settings,
    ) -> Result<Option<Value>> {
        if let Some(error) = self.failure {
            return Err(error);
        }
        if self.connection == Connection::Starting {
            return if expired {
                Err(Failure::CapabilityUnavailable)
            } else {
                Ok(None)
            };
        }
        let index = after
            .index
            .filter(|_| after.epoch == self.epoch)
            .unwrap_or_default();
        let event = self.entries.iter().skip(index).find(|e| {
            self.connection == Connection::Connected
                && input.accepts(&e.key)
                && e.key.visible(settings)
                && !e.revoked
        });
        if event.is_none() && !expired {
            return Ok(None);
        }
        let mut reasons: BTreeSet<_> = self
            .last_gap
            .iter()
            .filter_map(|(&reason, &epoch)| (epoch > after.epoch).then_some(reason))
            .collect();
        if after.index.is_none() {
            reasons.insert(GapReason::CursorUnavailable);
        }
        if after.interrupted || self.connection == Connection::Interrupted {
            reasons.insert(GapReason::Disconnected);
        }
        let gap = !reasons.is_empty();
        let cursor = event
            .map(|e| e.cursor.as_str())
            .unwrap_or_else(|| self.tail());
        let mut refresh = Vec::new();
        if gap {
            let (chats, channels, activity) = settings.permissions();
            if chats
                && input
                    .conversation_id
                    .as_deref()
                    .is_none_or(|id| !valid_channel(id))
            {
                refresh.extend(["list_chats", "read_messages"]);
            }
            if channels && input.conversation_id.as_deref().is_none_or(valid_channel) {
                refresh.extend(["list_channels", "list_threads", "get_thread"]);
            }
            if activity {
                refresh.push("list_notifications");
            }
        }
        Ok(Some(json!({
            "event":event.map(|e|e.key.view(e.at)), "timed_out":event.is_none(),
            "next_cursor":cursor,"resync_required":gap,"resync_reasons":reasons,"refresh":refresh,
            "warnings":if gap {vec!["resync_required"]} else {vec![]},
            "source":"realtime","as_of":Utc::now(),"partial":gap,
        })))
    }
}

pub(super) struct Window {
    journal: Mutex<Journal>,
    changes: watch::Sender<()>,
    pub(super) stop: CancellationToken,
    stopped: CancellationToken,
}

struct Lease(Arc<Window>);

impl Drop for Lease {
    fn drop(&mut self) {
        let mut journal = self.0.journal.lock().unwrap();
        journal.users -= 1;
        if journal.users == 0 {
            self.0.stop.cancel();
        }
    }
}

impl Window {
    fn new() -> Self {
        Self {
            journal: Mutex::new(Journal::new()),
            changes: watch::channel(()).0,
            stop: CancellationToken::new(),
            stopped: CancellationToken::new(),
        }
    }

    pub(super) fn restrict(&self, settings: &Settings) {
        self.update(|j| {
            for entry in &mut j.entries {
                entry.revoked |= !entry.key.visible(settings);
            }
        });
    }

    pub(super) fn fail(&self, error: Failure) {
        self.update(|j| j.failure = Some(error));
        self.stop.cancel();
    }

    fn update(&self, f: impl FnOnce(&mut Journal)) {
        f(&mut self.journal.lock().unwrap());
        self.changes.send_replace(());
    }

    async fn wait(
        &self,
        input: &WaitForEvent,
        after: &Checkpoint,
        access: &super::permissions::RequestAccess,
    ) -> Result<Value> {
        let mut changes = self.changes.subscribe();
        let deadline = tokio::time::sleep(Duration::from_secs(input.timeout_seconds.unwrap_or(30)));
        tokio::pin!(deadline);
        loop {
            let expired = deadline.is_elapsed();
            let settings = access.lock().unwrap().clone();
            input.validate(&settings)?;
            if let Some(answer) = self
                .journal
                .lock()
                .unwrap()
                .answer(input, after, expired, &settings)?
            {
                return Ok(answer);
            }
            tokio::select! {
                _ = &mut deadline => {},
                _ = changes.changed() => {},
            }
        }
    }
}

impl Manager {
    pub async fn call_wait(self: &Arc<Self>, input: WaitForEvent) -> CallResult<Value> {
        let (window, lease, access, generation, after, loss) = {
            let mut local = self.local.lock().unwrap();
            local.authorize(&Read::Me)?;
            input.validate(&local.settings)?;

            let generation = local.generation.clone();
            let (window, after) = loop {
                if let Some(window) = &local.window {
                    let mut journal = window.journal.lock().unwrap();
                    if !window.stop.is_cancelled() {
                        journal.users += 1;
                        break (window.clone(), journal.checkpoint(input.cursor.as_deref()));
                    }
                }
                let window = Arc::new(Window::new());
                local.window = Some(window.clone());
                tokio::spawn(
                    self.clone()
                        .observe(window, generation.clone(), local.loss.clone()),
                );
            };
            (
                window.clone(),
                Lease(window),
                local.track(),
                generation,
                after,
                local.loss.clone(),
            )
        };
        let result = tokio::select! {
            biased;
            _ = generation.request.cancelled() => Err(Failure::AccessDenied),
            result = window.wait(&input, &after, &access) => result,
        };
        drop(lease);
        if window.stop.is_cancelled() {
            window.stopped.cancelled().await;
        }
        if let Some(&error) = loss.get() {
            return Err(CallError::lost(error));
        }
        let answer = result?;
        // Never expose buffered identifiers across a switch of account or grant.
        tokio::select! {
            biased;
            _ = generation.request.cancelled() => return Err(Failure::AccessDenied.into()),
            result = self.call_read(Read::Me) => result?,
        };
        if let Some(&error) = loss.get() {
            return Err(CallError::lost(error));
        }
        if generation.request.is_cancelled() {
            return Err(Failure::AccessDenied.into());
        }
        let settings = access.lock().unwrap();
        input.validate(&settings)?;
        let event = &answer["event"];
        if event.is_object() {
            let visible = event["conversation_id"].as_str().map_or(
                settings.activity == ActivityAccess::IncludingGeneral,
                |id| allowed(&settings, id),
            );
            if !visible || (event["kind"] == "activity" && !settings.permissions().2) {
                return Err(Failure::AccessDenied.into());
            }
        }
        Ok(answer)
    }

    async fn observe(
        self: Arc<Self>,
        window: Arc<Window>,
        generation: Generation,
        loss: SessionLoss,
    ) {
        let _slot = self.listener.lock().await;
        let mut listener = None;
        let result = tokio::select! {
            biased;
            _ = generation.session.cancelled() => Ok(()),
            result = self.listen(&window, &generation, &mut listener) => result,
        };
        if let Err(error) = result {
            let mut active = self.active.lock().await;
            // Stop can cancel the wait after the listener reported a lost tab
            // but before we acquired it. Honor that loss only for its session.
            if !window.stop.is_cancelled() || (error.ends_session() && loss.get().is_none()) {
                let _ = self
                    .finish_request::<()>(&mut active, Stage::Feature, Err(error), &generation)
                    .await;
                window.fail(error);
            }
        }
        if let Some(realtime) = listener {
            realtime.stop().await;
        }
        {
            let mut active = self.active.lock().await;
            active.listening = false;
            // The listener has no caller left, but a closed browser while
            // freezing the retained tab still invalidates the owner's session.
            let _ = self
                .finish_request(&mut active, Stage::Feature, Ok(()), &generation)
                .await;
        }
        let mut local = self.local.lock().unwrap();
        if local
            .window
            .as_ref()
            .is_some_and(|w| Arc::ptr_eq(w, &window))
        {
            local.window = None;
        }
        window.stopped.cancel();
    }

    async fn listen(
        self: &Arc<Self>,
        window: &Window,
        generation: &Generation,
        listener: &mut Option<Realtime>,
    ) -> Result<()> {
        {
            let mut active = self.active.lock().await;
            if window.stop.is_cancelled() || generation.request.is_cancelled() {
                return Ok(());
            }
            let settings = self.settings();
            let mut stage = Stage::Verification;
            // Stop can cancel a fresh launch. On the retained tab let the
            // identity check finish, then skip registration if nobody waits.
            let launching = active.session.is_none();
            let check = tokio::time::timeout(
                Duration::from_secs(100),
                self.connect(&mut active, &settings, &mut stage, generation),
            );
            let result = tokio::select! {
                biased;
                _ = window.stop.cancelled(), if launching => return Ok(()),
                result = check => result.unwrap_or(Err(Failure::RequestTimeout)),
            };
            if let Err(error) = result {
                return self
                    .finish_request(&mut active, stage, Err(error), generation)
                    .await
                    .map_err(|error| error.code);
            }
            active.listening = true;
            let session = active.session.as_ref().ok_or(Failure::BrowserClosed)?;
            let config = RealtimeConfig {
                native: false,
                ringable: false,
                forward_callbacks: false,
                listen_only: true,
                ..Default::default()
            };
            *listener = tokio::select! {
                biased;
                _ = window.stop.cancelled() => return Ok(()),
                result = Realtime::start_with(session, config) => Some(result?),
            };
        }
        let realtime = listener.as_mut().unwrap();
        while let Some(event) = tokio::select! {
            biased;
            _ = window.stop.cancelled() => return Ok(()),
            event = realtime.recv_checked() => event?,
        } {
            if generation.request.is_cancelled() || window.stop.is_cancelled() {
                return Ok(());
            }
            match event {
                RealtimeEvent::Status(status) => match status.kind {
                    StatusKind::Connected => {
                        window.update(|j| j.connection = Connection::Connected)
                    }
                    StatusKind::MessageLoss | StatusKind::Disconnected => {
                        let mut local = self.local.lock().unwrap();
                        if generation.request.is_cancelled() {
                            return Ok(());
                        }
                        local.cache.invalidate_changes(None);
                        window.update(|j| {
                            let reason = match (status.kind, status.detail.as_str()) {
                                (StatusKind::Disconnected, _) => GapReason::Disconnected,
                                (_, "observer_overflow") => GapReason::ObserverOverflow,
                                (_, "decode_error") => GapReason::DecodeError,
                                (_, "service_loss_before_ready") => {
                                    GapReason::ServiceLossBeforeReady
                                }
                                _ => GapReason::ServiceMessageLoss,
                            };
                            j.gap(reason);
                            if status.kind == StatusKind::Disconnected
                                && j.connection == Connection::Connected
                            {
                                j.connection = Connection::Interrupted;
                            }
                        });
                    }
                    StatusKind::Error => {
                        let status = status
                            .detail
                            .strip_prefix("registrar_http_")
                            .and_then(|code| code.parse::<u16>().ok());
                        return Err(match status {
                            Some(401) => Failure::LoginRequired,
                            Some(403) => Failure::AccessDenied,
                            Some(408) => Failure::RequestTimeout,
                            Some(429) => Failure::RateLimited,
                            Some(500..=599) => Failure::Offline,
                            _ => Failure::CapabilityUnavailable,
                        });
                    }
                },
                RealtimeEvent::Message(event) => {
                    let at = event.received_at;
                    let mut local = self.local.lock().unwrap();
                    let Some(key) = Key::decode(event, &local.settings) else {
                        continue;
                    };
                    if generation.request.is_cancelled() {
                        return Ok(());
                    }
                    if !window.journal.lock().unwrap().record(key.clone(), at) {
                        continue;
                    }
                    if matches!(
                        key.kind,
                        Kind::MessageDeleted | Kind::MessageUpdated | Kind::ReactionChanged
                    ) {
                        let deleted = if key.kind == Kind::MessageDeleted {
                            key.conversation_id
                                .as_deref()
                                .zip(key.message_id.as_deref())
                                .map(|(id, msg)| {
                                    (
                                        id,
                                        key.thread_root_id.as_deref().filter(|root| *root != msg),
                                        msg,
                                    )
                                })
                        } else {
                            None
                        };
                        local.cache.invalidate_changes(deleted);
                    }
                    window.changes.send_replace(());
                }
                _ => {}
            }
        }
        Err(Failure::CapabilityUnavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_starts_a_new_period_and_reports_only_the_remaining_changes() {
        let settings = Settings {
            chats: crate::Access::All,
            ..Default::default()
        };
        let mut journal = Journal::new();
        journal.connection = Connection::Connected;
        let old = journal.checkpoint(None);
        let change = |i: usize| Key {
            kind: Kind::MessageUpdated,
            conversation_id: Some("48:notes".into()),
            thread_root_id: None,
            message_id: Some("m1".into()),
            notification_id: None,
            version: i.to_string(),
        };
        for i in 0..CAPACITY {
            journal.record(change(i), Utc::now());
        }
        let cursor = journal.tail().to_owned();
        let recent = journal.checkpoint(Some(&cursor));
        journal.record(change(0), Utc::now());
        assert_eq!(cursor, journal.tail());
        journal.record(change(CAPACITY), Utc::now());
        assert_eq!(journal.entries.len(), 1);
        for stale in [&old, &recent] {
            let input = WaitForEvent::default();
            let after = journal
                .answer(&input, stale, false, &settings)
                .unwrap()
                .unwrap();
            assert_eq!(after["resync_required"], true);
            assert_eq!(after["resync_reasons"], json!(["journal_overflow"]));
            assert_eq!(after["refresh"], json!(["list_chats", "read_messages"]));
            assert_eq!(after["event"]["version"], CAPACITY.to_string());
            let next = journal.checkpoint(after["next_cursor"].as_str());
            assert!(
                journal
                    .answer(&input, &next, false, &settings)
                    .unwrap()
                    .is_none()
            );
            let timeout = journal
                .answer(&input, &next, true, &settings)
                .unwrap()
                .unwrap();
            assert_eq!(timeout["resync_required"], false);
            assert_eq!(timeout["resync_reasons"], json!([]));
            assert_eq!(timeout["timed_out"], true);
        }
    }

    #[test]
    fn overlapping_waits_only_report_their_own_gaps() {
        let mut journal = Journal::new();
        journal.connection = Connection::Connected;
        let before = journal.checkpoint(Some("unknown"));
        journal.gap(GapReason::ServiceMessageLoss);
        journal.gap(GapReason::Disconnected);
        journal.connection = Connection::Interrupted;
        let during = journal.checkpoint(None);
        journal.connection = Connection::Connected;
        let after = journal.checkpoint(None);
        journal.gap(GapReason::ObserverOverflow);
        journal.gap(GapReason::ObserverOverflow);
        let reasons = |start: &Checkpoint| {
            let answer = journal
                .answer(&WaitForEvent::default(), start, true, &Settings::default())
                .unwrap()
                .unwrap();
            answer["resync_reasons"].clone()
        };
        assert_eq!(
            reasons(&before),
            json!([
                "cursor_unavailable",
                "disconnected",
                "service_message_loss",
                "observer_overflow"
            ])
        );
        assert_eq!(
            reasons(&during),
            json!(["disconnected", "observer_overflow"])
        );
        assert_eq!(reasons(&after), json!(["observer_overflow"]));
        assert_eq!(reasons(&journal.checkpoint(None)), json!([]));
    }
}
