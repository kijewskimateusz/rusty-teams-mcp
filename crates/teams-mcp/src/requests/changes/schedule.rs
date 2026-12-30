use chatsvc::{ScheduledDraft, ScheduledDrafts};
use chrono::{DateTime, Duration, Utc};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::{Prepared, send::still_allowed};
use crate::error::{Failure, Result};
use crate::manager::journal::{DraftProof, Receipt, Record, State};
use crate::operations::{Intent, Scope, hash, schedule_time};
use crate::profile::valid_channel;
use crate::requests::{Reader, scheduled::status, valid_id};

fn thread(scope: &Scope) -> Result<String> {
    let id = scope.id()?;
    teams_core::scheduled_thread_id(id, valid_channel(id), scope.thread_root_id.as_deref())
        .map_err(|_| Failure::InvalidRequest)
}

fn check_time(at: DateTime<Utc>, now: DateTime<Utc>) -> Result<()> {
    if at <= now || at > now + Duration::days(7) {
        return Err(Failure::InvalidRequest);
    }
    Ok(())
}

fn fingerprint(d: &ScheduledDraft, existing: bool) -> String {
    hash(
        json!([
            d.inner_thread_id,
            d.send_at,
            d.html,
            existing.then_some(&d.client_message_id)
        ])
        .to_string(),
    )
}

impl Prepared {
    pub fn draft_proof(&self) -> Option<DraftProof> {
        let d = self.draft.as_ref()?;
        let existing = !d.id.is_empty();
        Some(DraftProof {
            draft_id: existing.then(|| d.id.clone()),
            send_at: d.send_at,
            fingerprint: fingerprint(d, existing),
        })
    }
}

impl Reader<'_> {
    /// Called once for the proposal and again before committing to the mutation.
    pub(super) async fn prepare_schedule(
        &self,
        action: &Intent,
        scope: &Scope,
        p: &mut Prepared,
        requested_at: DateTime<Utc>,
    ) -> Result<()> {
        let inner_thread_id = thread(scope)?;
        let d = if let Intent::ScheduleMessage(input) = action {
            ScheduledDraft {
                id: String::new(),
                client_message_id: String::new(),
                inner_thread_id,
                send_at: schedule_time(&input.send_at)?,
                html: std::mem::take(&mut p.html),
                delivery_state: None,
            }
        } else {
            let (id, expected) = match action {
                Intent::UpdateScheduled(a) => (&a.draft_id, &a.expected_version),
                Intent::CancelScheduled(a) => (&a.draft_id, &a.expected_version),
                _ => return Err(Failure::InvalidRequest),
            };
            let window = ScheduledDrafts::new(self.session)
                .page_at(Utc::now())
                .await?;
            let mut candidates = window.entries.into_iter().filter(|e| e.draft.id == *id);
            let entry = candidates.next().ok_or(Failure::NotFound)?;
            if entry.draft.inner_thread_id != inner_thread_id {
                return Err(Failure::NotFound);
            }
            if candidates.next().is_some() || !valid_id(&entry.draft.client_message_id) {
                return Err(Failure::TargetChanged);
            }
            if entry.revision != *expected || status(&entry, requested_at) != "scheduled" {
                return Err(Failure::VersionConflict);
            }
            let mut d = entry.draft;
            p.snapshot["current_send_at"] = json!(d.send_at);
            p.snapshot["current_text"] = json!(store::plain_text(&d.html));
            p.snapshot["draft_version"] = json!(expected);
            if let Intent::UpdateScheduled(input) = action {
                if !entry.text_only {
                    return Err(Failure::UnsupportedContent);
                }
                if let Some(raw) = &input.send_at {
                    d.send_at = schedule_time(raw)?;
                }
                if input.text.is_some() {
                    d.html = std::mem::take(&mut p.html);
                }
            }
            d
        };
        // A valid request can become overdue while the server inspects its target.
        // The journal records that expiry and retains the idempotency key.
        check_time(d.send_at, requested_at)?;
        if !matches!(action, Intent::CancelScheduled(_)) && d.html.trim().is_empty() {
            return Err(Failure::UnsupportedContent);
        }
        p.snapshot["send_at"] = json!(d.send_at);
        p.snapshot["scheduled_by"] = json!("teams");
        p.draft = Some(d);
        Ok(())
    }

    pub(super) async fn dispatch_schedule(
        &self,
        action: &Intent,
        p: &Prepared,
        record: &mut Record,
        generation: &CancellationToken,
    ) -> Result<Receipt> {
        let mut d = p.draft.clone().ok_or(Failure::InvalidRequest)?;
        let service = ScheduledDrafts::new(self.session);
        still_allowed(record, generation)?;
        let now = Utc::now();
        if d.send_at <= now
            || p.snapshot["current_send_at"]
                .as_str()
                .is_some_and(|original| {
                    !schedule_time(original).is_ok_and(|delivery| delivery > now)
                })
        {
            return Err(Failure::ScheduleExpired);
        }
        check_time(d.send_at, now)?;
        if matches!(action, Intent::CancelScheduled(_)) {
            service.cancel(&d.id).await?;
            return Ok(Receipt::default());
        }
        let name = self.account.sender_name()?;
        if matches!(action, Intent::ScheduleMessage(_)) {
            d.client_message_id.clone_from(&record.client_id);
        }
        service.save_once(&d, name).await?;
        // Never repeat a mutation. A missing echo can be reconciled later via get_operation.
        // The draft stream can lag behind a successful write. Only poll the read side.
        for delay in [0, 400, 1200] {
            if delay > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
            }
            if generation.is_cancelled() {
                return Err(Failure::DeliveryUnknown);
            }
            match self.confirm_schedule(record).await {
                Ok(()) => return Ok(record.receipt.clone()),
                Err(Failure::DeliveryUnknown) => continue,
                Err(_) => break,
            }
        }
        Err(Failure::DeliveryUnknown)
    }

    /// The stored proof excludes message content. Absence, including a 404 or a
    /// tombstone, cannot tell a cancelled draft from one already delivered.
    pub(super) async fn confirm_schedule(&self, record: &mut Record) -> Result<()> {
        if record.scope.tool == "cancel_scheduled" {
            return Err(Failure::DeliveryUnknown);
        }
        let target = thread(&record.scope)?;
        let proof = record.draft.as_mut().ok_or(Failure::DeliveryUnknown)?;
        let window = ScheduledDrafts::new(self.session)
            .page_at(Utc::now())
            .await?;
        let mut candidates = window
            .entries
            .into_iter()
            .filter(|e| match &proof.draft_id {
                Some(id) => e.draft.id == *id,
                None => e.draft.client_message_id == record.client_id,
            });
        let entry = candidates.next().ok_or(Failure::DeliveryUnknown)?;
        let d = &entry.draft;
        if candidates.next().is_some()
            || !valid_id(&d.id)
            || d.inner_thread_id != target
            || d.send_at != proof.send_at
            || fingerprint(d, proof.draft_id.is_some()) != proof.fingerprint
            || status(&entry, Utc::now()) != "scheduled"
        {
            return Err(Failure::DeliveryUnknown);
        }
        record.receipt.version = Some(entry.revision);
        proof.draft_id = Some(d.id.clone());
        record.state = State::Succeeded;
        record.error = None;
        Ok(())
    }
}
