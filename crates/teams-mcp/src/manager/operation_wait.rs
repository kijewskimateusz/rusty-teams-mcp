//! A waiter owns its timer. Only the final verified lookup can share a browser read.
use super::journal::State;
use super::{Lookup, Manager};
use crate::error::{CallError, CallReason, CallResult, Failure};
use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::{Instant, sleep_until, timeout_at};

fn timed_out(reason: CallReason) -> CallError {
    CallError {
        code: Failure::RequestTimeout,
        session_lost: false,
        reason: Some(reason),
    }
}

impl Manager {
    pub(super) async fn wait_for_operation(
        self: &Arc<Self>,
        id: &str,
        wait: Duration,
    ) -> CallResult<Value> {
        let call_end = Instant::now() + wait;
        let (initial, now, mut changes, generation, loss, access) = {
            let mut local = self.local.lock().unwrap();
            let item = local.operation(&self.profile, id)?;
            (
                item,
                local.queue.now(),
                local.queue.changes.subscribe(),
                local.generation.clone(),
                local.loss.clone(),
                local.track(),
            )
        };
        let reviewing = matches!(initial.state, State::PendingReview | State::Queued);
        let phase_end = initial
            .confirmation_deadline
            .or_else(|| reviewing.then_some(initial.deadline))
            .map(|deadline| Instant::now() + (deadline - now).to_std().unwrap_or_default());
        let end = phase_end.map_or(call_end, |deadline| deadline.min(call_end));
        let timeout_reason = |latest: &super::journal::Record| {
            // Dispatch can start while verification is waiting for the tab.
            if phase_end == Some(end)
                && latest.confirmation_deadline == initial.confirmation_deadline
            {
                CallReason::ConfirmationTimeout
            } else {
                CallReason::WaitTimeout
            }
        };
        let current = || {
            let mut local = self.local.lock().unwrap();
            if let Some(&error) = loss.get() {
                return Err(CallError::lost(error));
            }
            local.check(&generation)?;
            if reviewing && local.queue.now() >= initial.deadline {
                local.queue.open(&self.profile)?;
            }
            Ok(local.queue.get(&access.lock().unwrap(), id)?)
        };
        let waiting = reviewing || initial.state == State::Executing;
        // Leave part of the call for online verification even on an unchanged queue.
        let verify_at =
            end - (end.saturating_duration_since(Instant::now()) / 4).min(Duration::from_secs(2));
        let mut verified = false;
        loop {
            let item = current()?;
            if waiting && item.state == initial.state {
                let wake = if verified { end } else { verify_at };
                if Instant::now() < wake {
                    tokio::select! {
                        change = changes.changed() => change.map_err(|_| Failure::JournalUnavailable)?,
                        _ = sleep_until(wake) => {},
                    }
                    continue;
                }
                if verified && phase_end != Some(end) {
                    return Ok(item.view());
                }
            }
            if verified && matches!(item.state, State::Expired | State::Rejected) {
                return Ok(item.view());
            }
            // timeout_at polls its future once even if the deadline has passed.
            // A late waiter must not start a fresh browser verification.
            if Instant::now() >= end {
                return Err(timed_out(timeout_reason(&item)));
            }
            let lookup = self.lookup(Lookup::Operation(id.to_owned()));
            let result = timeout_at(end, lookup).await;
            let latest = current()?;
            result.map_err(|_| timed_out(timeout_reason(&latest)))??;
            if !waiting || latest.state != initial.state {
                return Ok(latest.view());
            }
            verified = true;
        }
    }
}
