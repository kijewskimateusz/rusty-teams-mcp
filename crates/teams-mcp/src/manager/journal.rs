//! The SQLite ledger retains operation states, manual review decisions, hashes,
//! addresses, timestamps and delivery receipts across restarts. Proposed content,
//! feedback, feedback keys and acknowledgement codes stay in memory.
mod feedback;
mod review;

use chrono::{DateTime, Duration, Utc};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::Arc;
use uuid::Uuid;

use crate::error::{Failure, Result};
use crate::operations::{Intent, Scope, hash};
use crate::profile::{Profile, Settings};

const MAX_PENDING: usize = 16;
// Bound the five-minute inbox without evicting an earlier owner's comment.
const MAX_COMMENTS: usize = 1024;
const MAX_PENDING_BYTES: usize = 48 * 1024 * 1024;
const RETENTION_DAYS: i64 = 7;
const REVIEW: Duration = Duration::minutes(5);
const DISPATCH: Duration = Duration::seconds(30);
const CONFIRMATION: Duration = Duration::seconds(60);
const EXPIRE_UNSENT: &str = "UPDATE operations SET record=json_set(record,
    '$.state','expired','$.confirmation_deadline',?1)
    WHERE json_extract(record,'$.state') IN ('pending_review','queued')";

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    PendingReview,
    Queued,
    Executing,
    Succeeded,
    Rejected,
    Expired,
    Failed,
    Unknown,
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Receipt {
    pub message_id: Option<String>,
    pub conversation_id: Option<String>,
    pub version: Option<String>,
    pub cache_pending: bool,
    pub unchanged: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_edit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_attachment: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reaction_hashes: Vec<String>,
}

/// Only the address, instant and a digest of the proposed draft survive restart.
#[derive(Clone, Serialize, Deserialize)]
pub struct DraftProof {
    pub draft_id: Option<String>,
    pub send_at: DateTime<Utc>,
    pub fingerprint: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ReviewDecision {
    Approved,
    Declined,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Record {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    review_decision: Option<ReviewDecision>,
    pub operation_id: String,
    pub scope: Scope,
    pub state: State,
    pub created_at: DateTime<Utc>,
    pub deadline: DateTime<Utc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    confirmation_deadline: Option<DateTime<Utc>>,
    expires: DateTime<Utc>,
    pub client_id: String,
    pub error: Option<Failure>,
    pub receipt: Receipt,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<DraftProof>,
    digest: String,
    account: String,
}

impl Record {
    pub(super) fn automatic_wait_deadline(&self) -> DateTime<Utc> {
        // Older records may only carry the last deadline before execution.
        let latest = self.deadline + CONFIRMATION;
        // Recovery can discover an already overdue proposal.
        self.confirmation_deadline
            .map_or(latest, |end| end.min(latest))
    }

    pub(super) fn entered_review(&self) -> bool {
        self.state == State::PendingReview || self.review_decision.is_some()
    }

    pub fn view(&self) -> Value {
        let c = &self.receipt;
        let mut data = json!({
            "operation_id":self.operation_id,"state":self.state,"tool":self.scope.tool,
            "created_at":self.created_at,"deduplicated_until":self.expires,
            "conversation_id":c.conversation_id.as_ref().or(self.scope.conversation_id.as_ref()),
            "thread_root_id":self.scope.thread_root_id,"message_id":c.message_id.as_ref().or(self.scope.message_id.as_ref()),
            "notification_id":self.scope.notification_id,"version":c.version,"cache_pending":c.cache_pending,
            "unchanged":c.unchanged,"error":self.error,
        });
        if matches!(
            self.scope.permission,
            crate::policy::Permission::Send
                | crate::policy::Permission::Forward
                | crate::policy::Permission::Upload
        ) {
            data["message_id"] = json!(c.message_id);
            data["target_message_id"] = json!(self.scope.message_id);
        }
        if self.scope.tool == "post_to_channel"
            || (matches!(
                self.scope.permission,
                crate::policy::Permission::Forward | crate::policy::Permission::Upload
            ) && self.scope.thread_root_id.is_none()
                && self
                    .scope
                    .conversation_id
                    .as_deref()
                    .is_some_and(crate::profile::valid_channel))
        {
            data["thread_root_id"] = json!(c.message_id);
        }
        if let Some(decision) = &self.review_decision {
            data["review_decision"] = json!(decision);
        }
        if let Some(draft) = &self.draft {
            data["message_id"] = Value::Null;
            data["draft_id"] = json!(draft.draft_id);
            data["send_at"] = json!(draft.send_at);
            if self.state == State::Succeeded {
                data["schedule_state"] = json!(if self.scope.tool == "cancel_scheduled" {
                    "cancelled"
                } else {
                    "scheduled"
                });
            }
        }
        if self.state == State::PendingReview {
            data["review_before"] = json!(self.deadline);
            data["review_location"] = json!("Teams MCP → Write Approvals");
            data["next_action"] = json!("wait_for_owner_approval");
        }
        if self.state == State::Unknown {
            data["warning"] = json!("delivery_unknown_do_not_resend");
            if self.scope.permission == crate::policy::Permission::Upload {
                data["file_may_remain"] = json!(true);
            }
        }
        data
    }
}

fn account(settings: &Settings) -> Result<String> {
    Ok(hash(
        serde_json::to_vec(settings.identity.as_ref().ok_or(Failure::LoginRequired)?)
            .map_err(|_| Failure::JournalUnavailable)?,
    ))
}

/// Only the target participates in dispatch checks. The extra display
/// context stays in memory and never enters a record or MCP response.
#[derive(Default, Serialize)]
pub struct Proposal {
    pub target: Value,
    pub review_names: crate::requests::changes::ReviewNames,
    pub activity: Value,
}

#[derive(Clone, Copy)]
pub(super) enum Deadline {
    Pending(DateTime<Utc>),
    Confirmation(DateTime<Utc>),
}

impl Deadline {
    pub(super) fn confirmation_limit(self) -> DateTime<Utc> {
        match self {
            Self::Pending(end) => end + CONFIRMATION,
            Self::Confirmation(end) => end,
        }
    }
}

pub struct Pending {
    schedule_cutoff: Option<DateTime<Utc>>,
    pub(super) timer: tokio::sync::watch::Sender<Deadline>,
    arrival: u64,
    pub action: Arc<Intent>,
    pub record: Record,
    pub proposal: Proposal,
    proof: String,
    pub(super) feedback_key: Option<String>,
    // Only an automatic job can switch to review while its caller waits.
    pub(super) automatic: Option<tokio_util::sync::CancellationToken>,
    bytes: usize,
}

impl Pending {
    fn missed_deadline(&self, now: DateTime<Utc>) -> Option<Failure> {
        if now < self.record.deadline {
            None
        } else if self.schedule_cutoff == Some(self.record.deadline) {
            Some(Failure::ScheduleExpired)
        } else if self.record.state == State::Queued {
            Some(Failure::DispatchExpired)
        } else {
            Some(Failure::ReviewExpired)
        }
    }

    pub(super) fn queued_for(&self, automatic: bool) -> bool {
        self.record.state == State::Queued && self.automatic.is_some() == automatic
    }
}

#[derive(Default)]
pub struct Queue {
    arrivals: u64,
    feedback: BTreeMap<String, feedback::Comment>,
    latest_comment: Option<String>,
    db: Option<Connection>,
    needs_recovery: bool,
    pub(super) changes: tokio::sync::watch::Sender<()>,
    #[cfg(test)]
    clock: std::sync::OnceLock<(DateTime<Utc>, tokio::time::Instant)>,
    pub pending: BTreeMap<String, Pending>,
    retry_changes: BTreeMap<String, Record>,
}

impl From<rusqlite::Error> for Failure {
    fn from(_: rusqlite::Error) -> Self {
        Self::JournalUnavailable
    }
}

impl Queue {
    #[cfg(not(test))]
    pub(super) fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }

    // Let paused Tokio tests advance journal time and the timers together.
    #[cfg(test)]
    pub(super) fn now(&self) -> DateTime<Utc> {
        let (utc, start) = self
            .clock
            .get_or_init(|| (Utc::now(), tokio::time::Instant::now()));
        *utc + start.elapsed()
    }

    pub fn open(&mut self, profile: &Profile) -> Result<()> {
        if self.db.is_some() && !self.needs_recovery {
            self.flush_changes()?;
            return self.expire();
        }
        let path = profile.file("operations.sqlite3");
        if let Ok(meta) = path.symlink_metadata()
            && !meta.is_file()
        {
            return Err(Failure::JournalUnavailable);
        }
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).create(true).truncate(false);
        opts.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        opts.open(&path).map_err(|_| Failure::JournalUnavailable)?;
        let db = Connection::open(path)?;
        db.execute_batch(
            "PRAGMA synchronous=FULL;
            CREATE TABLE IF NOT EXISTS operations (
                account TEXT NOT NULL, key_hash TEXT NOT NULL, id TEXT UNIQUE NOT NULL,
                expires INTEGER NOT NULL, record TEXT NOT NULL, PRIMARY KEY(account,key_hash));
            CREATE INDEX IF NOT EXISTS expiry ON operations(expires);",
        )?;
        // Never reconstruct a job. A crash may have happened after the remote commit.
        db.execute_batch(
            "UPDATE operations SET record=json_set(record,'$.state','unknown')
             WHERE json_extract(record,'$.state')='executing'",
        )?;
        // Restore known expiries before assigning a recovery time to orphaned rows.
        for item in self.retry_changes.values() {
            Self::update(&db, item)?;
        }
        self.retry_changes.clear();
        db.execute(EXPIRE_UNSENT, [(self.now() + CONFIRMATION).to_rfc3339()])?;
        self.db = Some(db);
        self.needs_recovery = false;
        self.expire()
    }

    fn db(&self) -> Result<&Connection> {
        if self.needs_recovery || !self.retry_changes.is_empty() {
            return Err(Failure::JournalUnavailable);
        }
        self.db.as_ref().ok_or(Failure::JournalUnavailable)
    }

    pub(super) fn expire(&mut self) -> Result<()> {
        let now = self.now();
        let stale: Vec<_> = self
            .pending
            .iter()
            .filter(|(_, job)| job.record.deadline <= now)
            .map(|(id, _)| id.clone())
            .collect();
        for id in stale {
            self.finish_pending(&id, State::Expired, None)?;
        }
        self.db()?.execute(
            "DELETE FROM operations WHERE expires<=?1",
            [now.timestamp_millis()],
        )?;
        Ok(())
    }

    fn flush_changes(&mut self) -> Result<()> {
        while let Some((id, item)) = self.retry_changes.first_key_value() {
            self.persist(item)?;
            self.retry_changes.remove(&id.clone());
        }
        Ok(())
    }

    pub fn revoke(&mut self) {
        self.feedback.clear();
        self.latest_comment = None;
        self.restrict_pending(None);
    }

    pub fn restrict(&mut self, settings: &Settings) {
        self.restrict_feedback(settings);
        self.restrict_pending(Some(settings));
    }

    // A session ending revokes every pending write. A permissions change
    // leaves unrelated proposals and their deadlines alone.
    fn restrict_pending(&mut self, settings: Option<&Settings>) {
        self.changes.send_replace(());
        let now = self.now();
        let mut changes = Vec::new();
        self.pending.retain(|_, job| {
            let missed = job.missed_deadline(now);
            let exception = settings.and_then(|current| job.record.scope.authorize(current).ok());
            if missed.is_some() || exception.is_none() {
                job.record.state = State::Expired;
                job.record.error = missed;
                let end = now.min(job.record.deadline) + CONFIRMATION;
                job.record.confirmation_deadline = Some(end);
                job.timer.send_replace(Deadline::Confirmation(end));
                changes.push(job.record.clone());
                return false;
            }
            if exception == Some(false)
                && let Some(automatic) = job.automatic.take()
            {
                automatic.cancel();
                job.record.state = State::PendingReview;
                let review = job.record.created_at + REVIEW;
                job.record.deadline = job.schedule_cutoff.map_or(review, |at| at.min(review));
                job.timer
                    .send_replace(Deadline::Pending(job.record.deadline));
                changes.push(job.record.clone());
            }
            true
        });
        if settings.is_none() {
            // Keep the original confirmation deadline of any earlier revocation
            // that failed to persist. New expirations replace pending edits.
            for item in changes {
                self.retry_changes.insert(item.operation_id.clone(), item);
            }
            let _ = self.flush_changes();
            return;
        }
        for item in changes {
            if self.persist(&item).is_err() {
                self.retry_changes.insert(item.operation_id.clone(), item);
            } else {
                self.retry_changes.remove(&item.operation_id);
            }
        }
    }

    fn lookup(&self, settings: &Settings, by_id: bool, value: &str) -> Result<Option<Record>> {
        let sql = if by_id {
            "SELECT record FROM operations WHERE account=?1 AND id=?2"
        } else {
            "SELECT record FROM operations WHERE account=?1 AND key_hash=?2"
        };
        let row: Option<String> = self
            .db()?
            .query_row(sql, params![account(settings)?, value], |r| r.get(0))
            .optional()?;
        row.map(|json| {
            let item: Record =
                serde_json::from_str(&json).map_err(|_| Failure::JournalUnavailable)?;
            item.scope.authorize(settings)?;
            Ok(item)
        })
        .transpose()
    }

    pub fn get(&self, settings: &Settings, id: &str) -> Result<Record> {
        self.lookup(settings, true, id)?
            .ok_or(Failure::OperationUnavailable)
    }

    pub fn previous(&self, settings: &Settings, key: &str, digest: &str) -> Result<Option<Record>> {
        let item = self.lookup(settings, false, &hash(key))?;
        if item.as_ref().is_some_and(|item| item.digest != digest) {
            return Err(Failure::IdempotencyConflict);
        }
        Ok(item)
    }

    pub fn reserve(
        &mut self,
        settings: &Settings,
        action: Arc<Intent>,
        proposal: Proposal,
        digest: String,
        bytes: usize,
        draft: Option<DraftProof>,
    ) -> Result<Record> {
        let scope = action.scope();
        let automatic = action.can_skip_review(scope.authorize(settings)?);
        let now = self.now();
        let mut schedule_cutoff = None;
        if let Some(proof) = &draft {
            let mut cutoff = proof.send_at;
            // Moving a draft later still has to beat the original delivery time.
            if let Some(current) = proposal.target["destination"]["current_send_at"].as_str() {
                cutoff = cutoff.min(current.parse().map_err(|_| Failure::InvalidRequest)?);
            }
            schedule_cutoff = Some(cutoff);
        }
        let deadline = now + if automatic { DISPATCH } else { REVIEW };
        let deadline = schedule_cutoff.map_or(deadline, |at| at.min(deadline));
        let state = if deadline <= now {
            State::Expired
        } else if automatic {
            State::Queued
        } else {
            State::PendingReview
        };
        if state != State::Expired
            && (self.pending.len() >= MAX_PENDING
                || self.pending.values().map(|job| job.bytes).sum::<usize>() + bytes
                    > MAX_PENDING_BYTES)
        {
            return Err(Failure::QueueFull);
        }
        let item = Record {
            review_decision: None,
            operation_id: Uuid::new_v4().simple().to_string(),
            scope,
            state,
            created_at: now,
            deadline,
            confirmation_deadline: (state == State::Expired).then_some(deadline + CONFIRMATION),
            expires: now + Duration::days(RETENTION_DAYS),
            client_id: chatsvc::new_client_message_id(),
            error: (state == State::Expired).then_some(Failure::ScheduleExpired),
            receipt: Receipt::default(),
            draft,
            digest,
            account: account(settings)?,
        };
        self.db()?.execute(
            "INSERT INTO operations (account,key_hash,id,expires,record) VALUES (?1,?2,?3,?4,?5)",
            params![
                item.account,
                hash(action.key()),
                item.operation_id,
                item.expires.timestamp_millis(),
                encode(&item)?
            ],
        )?;
        if state == State::Expired {
            return Ok(item);
        }
        self.arrivals += 1;
        self.pending.insert(
            item.operation_id.clone(),
            Pending {
                schedule_cutoff,
                timer: tokio::sync::watch::Sender::new(Deadline::Pending(deadline)),
                arrival: self.arrivals,
                action,
                proposal,
                automatic: automatic.then(tokio_util::sync::CancellationToken::new),
                feedback_key: Some(Uuid::new_v4().simple().to_string()),
                proof: Uuid::new_v4().simple().to_string(),
                record: item.clone(),
                bytes,
            },
        );
        Ok(item)
    }

    pub fn save(&mut self, item: &Record) -> Result<()> {
        self.after_save(item, self.persist(item))
    }

    fn after_save(&mut self, item: &Record, saved: Result<()>) -> Result<()> {
        self.changes.send_replace(());
        self.retry_changes.remove(&item.operation_id);
        if saved.is_err() {
            // Block reads and reservations until crash recovery. Keep the
            // connection for expiry repairs if shutdown precedes the next lookup.
            self.needs_recovery = true;
            if item.state == State::Expired {
                self.pending.remove(&item.operation_id);
                self.retry_changes
                    .insert(item.operation_id.clone(), item.clone());
            }
            // Earlier durable decisions retain their own private feedback.
            self.restrict_pending(None);
        }
        saved
    }

    fn persist(&self, item: &Record) -> Result<()> {
        let db = self.db.as_ref().ok_or(Failure::JournalUnavailable)?;
        Self::update(db, item)
    }

    fn update(db: &Connection, item: &Record) -> Result<()> {
        if db.execute(
            "UPDATE operations SET record=?1 WHERE id=?2 AND account=?3",
            params![encode(item)?, item.operation_id, item.account],
        )? != 1
        {
            return Err(Failure::JournalUnavailable);
        }
        Ok(())
    }

    pub fn pending_messages(&self) -> usize {
        let now = self.now();
        self.pending
            .values()
            .filter(|p| p.record.state == State::PendingReview && p.record.deadline > now)
            .count()
    }

    pub fn decide(
        &mut self,
        id: &str,
        proof: &str,
        approve: bool,
        feedback: Option<&str>,
    ) -> Result<Record> {
        if feedback.is_some_and(|text| text.chars().count() > 500) {
            return Err(Failure::InvalidRequest);
        }
        let feedback = feedback.filter(|text| !text.trim().is_empty());
        if feedback.is_some() && self.feedback.len() >= MAX_COMMENTS {
            return Err(Failure::QueueFull);
        }
        // A live panel may still have the preview from an earlier process.
        if self.pending.is_empty() {
            return Err(Failure::ReviewExpired);
        }
        self.expire()?;
        let key = self
            .pending
            .get(id)
            .filter(|p| p.record.state == State::PendingReview && p.proof == proof)
            .ok_or(Failure::ReviewExpired)?
            .feedback_key
            .clone();
        let item = self.finish_pending(
            id,
            if approve {
                State::Queued
            } else {
                State::Rejected
            },
            None,
        )?;
        if let (Some(key), Some(text)) = (key, feedback) {
            self.record_feedback(id, key, text, &item.scope);
        }
        Ok(item)
    }

    pub fn finish_pending(
        &mut self,
        id: &str,
        state: State,
        error: Option<Failure>,
    ) -> Result<Record> {
        let job = self.pending.get(id).ok_or(Failure::ReviewExpired)?;
        // Acquire the commit lock before sampling time. Even a reader can
        // otherwise delay the transition past the deadline.
        // A separate revocation repair blocks lookups and reservations, but
        // this authorized job still owns its row, just like a live receipt.
        let db = self.db.as_ref().ok_or(Failure::JournalUnavailable)?;
        let transaction = Transaction::new_unchecked(db, TransactionBehavior::Exclusive)?;
        let now = self.now();
        let mut item = job.record.clone();
        let missed = job.missed_deadline(now);
        if missed.is_some() {
            // A recheck can finish before the timer runs at the same deadline.
            item.error = missed;
            item.state = State::Expired;
        } else {
            item.state = state;
            item.error = error;
            match state {
                State::Queued => item.review_decision = Some(ReviewDecision::Approved),
                State::Rejected => item.review_decision = Some(ReviewDecision::Declined),
                _ => {}
            }
        }
        let deadline = if item.state == State::Queued {
            let dispatch = now + DISPATCH;
            item.deadline = job.schedule_cutoff.map_or(dispatch, |at| at.min(dispatch));
            Deadline::Pending(item.deadline)
        } else {
            let confirm_by = now.min(item.deadline) + CONFIRMATION;
            item.confirmation_deadline = Some(confirm_by);
            Deadline::Confirmation(confirm_by)
        };
        let saved = Self::update(&transaction, &item).and_then(|_| Ok(transaction.commit()?));
        self.after_save(&item, saved)?;
        let job = self.pending.get_mut(id).unwrap();
        job.timer.send_replace(deadline);
        if item.state == State::Queued {
            job.feedback_key = None;
            job.record = item.clone();
        } else {
            self.pending.remove(id);
        }
        if missed.is_some() && matches!(state, State::Queued | State::Rejected | State::Executing) {
            return Err(Failure::ReviewExpired);
        }
        Ok(item)
    }
}

fn encode(item: &Record) -> Result<String> {
    serde_json::to_string(item).map_err(|_| Failure::JournalUnavailable)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::profile::Identity;

    fn fixture() -> (tempfile::TempDir, Profile, Settings, Queue) {
        let temp = tempfile::tempdir().unwrap();
        let profile = Profile::at(temp.path().join("data")).unwrap();
        let settings = Settings {
            identity: Some(Identity {
                user_id: "user".into(),
                tenant_id: "tenant".into(),
            }),
            chats: crate::Access::All,
            send_chats: crate::Access::Selected(["48:notes".into()].into()),
            ..Default::default()
        };
        let mut queue = Queue::default();
        queue.open(&profile).unwrap();
        (temp, profile, settings, queue)
    }

    fn reserve(queue: &mut Queue, settings: &Settings, key: &str) -> Record {
        reserve_message(queue, settings, key, None)
    }

    fn reserve_message(
        queue: &mut Queue,
        settings: &Settings,
        key: &str,
        reply_to: Option<&str>,
    ) -> Record {
        let args = json!({"conversation_id":"48:notes","text":"synthetic","idempotency_key":key,
            "reply_to_message_id":reply_to});
        let action = Arc::new(Intent::WriteMessage(
            serde_json::from_value(args.clone()).unwrap(),
        ));
        queue
            .reserve(
                settings,
                action,
                Proposal::default(),
                hash(args.to_string()),
                128,
                None,
            )
            .unwrap()
    }

    #[test]
    fn changing_review_only_requeues_automatic_jobs_and_never_renews_a_deadline() {
        use crate::ReviewGroup::{NewChatMessage, Reply};

        let (_temp, profile, mut settings, mut queue) = fixture();
        let pending = reserve(&mut queue, &settings, "waiting");
        let manual = reserve(&mut queue, &settings, "approved");
        let proof = queue.pending[&manual.operation_id].proof.clone();
        let manual = queue
            .decide(&manual.operation_id, &proof, true, None)
            .unwrap();
        settings.review_exceptions.extend([NewChatMessage, Reply]);
        queue.restrict(&settings);
        let auto = reserve(&mut queue, &settings, "automatic");
        let reply = reserve_message(&mut queue, &settings, "reply", Some("m1"));
        assert_eq!(auto.state, State::Queued);
        assert_eq!(reply.state, State::Queued);
        for enabled in [false, true] {
            if enabled {
                settings.review_exceptions.insert(NewChatMessage);
            } else {
                settings.review_exceptions.remove(&NewChatMessage);
            }
            queue.restrict(&settings);
            for (record, state) in [
                (&manual, State::Queued),
                (&pending, State::PendingReview),
                (&auto, State::PendingReview),
                (&reply, State::Queued),
            ] {
                let item = queue.get(&settings, &record.operation_id).unwrap();
                assert_eq!(item.state, state);
                let expected = if record.operation_id == auto.operation_id {
                    record.created_at + Duration::minutes(5)
                } else {
                    record.deadline
                };
                assert_eq!(item.deadline, expected);
            }
        }
        assert!(
            queue
                .decide(&manual.operation_id, &proof, true, None)
                .is_err()
        );
        let mut revoked = settings.clone();
        revoked.send_chats = crate::Access::None;
        queue.restrict(&revoked);
        queue.restrict(&settings);
        queue.open(&profile).unwrap();
        for record in [manual, pending, auto, reply] {
            assert_eq!(
                queue.get(&settings, &record.operation_id).unwrap().state,
                State::Expired
            );
        }
    }

    #[test]
    fn crash_expires_approvals_and_keeps_delivery_uncertain_across_restarts() {
        let (_temp, profile, mut settings, mut queue) = fixture();
        let in_flight = reserve(&mut queue, &settings, "started");
        queue
            .finish_pending(&in_flight.operation_id, State::Executing, None)
            .unwrap();
        let queued = reserve(&mut queue, &settings, "queued");
        let proof = queue.pending[&queued.operation_id].proof.clone();
        queue
            .decide(&queued.operation_id, &proof, true, None)
            .unwrap();
        let waiting = reserve(&mut queue, &settings, "waiting");
        drop(queue);
        let mut recovered = Queue::default();
        recovered.open(&profile).unwrap();
        assert!(recovered.review().unwrap().is_none());
        assert!(recovered.pending.is_empty());
        for item in [waiting, queued] {
            assert_eq!(
                recovered.get(&settings, &item.operation_id).unwrap().state,
                State::Expired
            );
        }
        let prior = recovered
            .previous(&settings, "started", &in_flight.digest)
            .unwrap()
            .unwrap();
        assert_eq!(prior.state, State::Unknown);
        assert_eq!(prior.client_id, in_flight.client_id);
        assert_eq!(prior.operation_id, in_flight.operation_id);
        settings.identity.as_mut().unwrap().tenant_id = "other".into();
        assert!(matches!(
            recovered.get(&settings, &prior.operation_id),
            Err(Failure::OperationUnavailable)
        ));
        assert!(
            recovered
                .previous(&settings, "started", &in_flight.digest)
                .unwrap()
                .is_none()
        );
        let next = reserve(&mut recovered, &settings, "started");
        assert_ne!(next.operation_id, prior.operation_id);
    }

    #[test]
    fn deadline_is_checked_on_use_for_automatic_and_manual_writes() {
        let (_temp, _profile, mut settings, mut queue) = fixture();
        settings
            .review_exceptions
            .insert(crate::policy::ReviewGroup::NewChatMessage);
        let automatic = reserve(&mut queue, &settings, "auto");
        assert_eq!(automatic.state, State::Queued);
        assert_eq!(
            automatic.deadline,
            automatic.created_at + Duration::seconds(30)
        );
        let past = Utc::now() - Duration::seconds(1);
        settings.review_exceptions.clear();
        queue
            .pending
            .get_mut(&automatic.operation_id)
            .unwrap()
            .record
            .deadline = past;
        let pending = reserve(&mut queue, &settings, "manual");
        assert_eq!(pending.state, State::PendingReview);
        let proof = queue.pending[&pending.operation_id].proof.clone();
        queue
            .pending
            .get_mut(&pending.operation_id)
            .unwrap()
            .record
            .deadline = past;
        assert_eq!(queue.pending_messages(), 0);
        assert!(matches!(
            queue.decide(&pending.operation_id, &proof, true, None),
            Err(Failure::ReviewExpired)
        ));
        assert!(queue.pending.is_empty());
        for item in [automatic, pending] {
            assert_eq!(
                queue.get(&settings, &item.operation_id).unwrap().state,
                State::Expired
            );
        }
    }

    #[test]
    fn bounded_queue_honours_retention_and_keeps_installations_isolated() {
        let (temp, _profile, settings, mut queue) = fixture();
        let other_install = Profile::at(temp.path().join("other-install")).unwrap();
        let mut other = Queue::default();
        other.open(&other_install).unwrap();
        let item = reserve(&mut queue, &settings, "first");
        assert!(matches!(
            other.get(&settings, &item.operation_id),
            Err(Failure::OperationUnavailable)
        ));
        for i in 1..MAX_PENDING {
            reserve(&mut queue, &settings, &i.to_string());
        }
        let action = queue.pending[&item.operation_id].action.clone();
        assert!(matches!(
            queue.reserve(
                &settings,
                action,
                Proposal::default(),
                item.digest.clone(),
                1,
                None
            ),
            Err(Failure::QueueFull)
        ));
        queue.revoke();
        queue
            .db()
            .unwrap()
            .execute("UPDATE operations SET expires=0", [])
            .unwrap();
        queue.expire().unwrap();
        assert!(
            queue
                .previous(&settings, "first", &item.digest)
                .unwrap()
                .is_none()
        );
    }
}
