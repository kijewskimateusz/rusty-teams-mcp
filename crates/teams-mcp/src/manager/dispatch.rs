use serde_json::Value;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::timeout;

use super::journal::{Proposal, Record, State};
use super::{Generation, Local, Manager, SessionLoss, Stage};
use crate::error::{CallError, CallReason, CallResult, Failure, Result};
use crate::operations::{Intent, Scope, hash};
use crate::policy::Permission;
use crate::profile::Settings;
use crate::requests::{Key, Read, Reader};

const READ_LIMIT: Duration = Duration::from_secs(100);

// Only the local submission check can say that this call created no proposal.
// In particular, a Teams 403 and a denied lookup may follow a real send.
fn submission_error(code: Failure, scope: &Scope, settings: &Settings) -> CallError {
    let mut error = CallError::from(code);
    if code == Failure::AccessDenied
        && scope.permission == Permission::Send
        && let Some(id) = scope.conversation_id.as_deref()
        && crate::requests::allowed(settings, id)
        && !settings.sends_to(id)
    {
        error.reason = Some(CallReason::SendingNotAllowed);
    }
    error
}

impl Local {
    fn check_scope(&self, scope: &Scope, settings: &Settings) -> Result<()> {
        self.authorize(&Read::Me)?;
        scope.authorize(settings)?;
        if let Some(source) = &scope.forward_source {
            for msg in &source.message_ids {
                let root = source
                    .thread_root_id
                    .as_ref()
                    .filter(|r| *r != msg)
                    .cloned();
                if Key(source.conversation_id.clone(), root, msg.clone())
                    .hidden(&self.cache.deleted)
                {
                    return Err(Failure::NotFound);
                }
            }
        }
        if let (Some(id), Some(msg)) = (&scope.conversation_id, &scope.message_id) {
            let key = Key(id.clone(), scope.root().map(str::to_owned), msg.clone());
            if key.hidden(&self.cache.deleted) && scope.permission != Permission::Restore {
                return Err(Failure::NotFound);
            }
        }
        Ok(())
    }

    fn invalidate_result(&mut self, record: &Record) {
        let scope = &record.scope;
        let target = scope
            .conversation_id
            .as_deref()
            .zip(scope.message_id.as_deref());
        let deleted = if scope.permission == Permission::Delete && record.state == State::Succeeded
        {
            target.map(|(id, msg)| (id, scope.root(), msg))
        } else {
            None
        };
        self.cache.invalidate_changes(deleted);
        if scope.permission == Permission::Restore
            && record.state == State::Succeeded
            && let Some((id, msg)) = target
        {
            self.cache
                .deleted
                .remove(&Key(id.into(), scope.root().map(str::to_owned), msg.into()));
        }
    }
}

impl Manager {
    pub fn settings(&self) -> Settings {
        self.local.lock().unwrap().settings.clone()
    }

    pub fn review(&self) -> Result<Option<Value>> {
        let mut local = self.local.lock().unwrap();
        local.verified_owner()?;
        local.queue.review()
    }

    pub fn review_queue(&self) -> Result<Vec<Value>> {
        let mut local = self.local.lock().unwrap();
        local.verified_owner()?;
        local.queue.summaries()
    }

    pub fn review_page(&self) -> Result<Value> {
        let mut local = self.local.lock().unwrap();
        local.verified_owner()?;
        let rows = local.queue.summaries()?;
        Ok(serde_json::json!({"rows":rows,"receipt":local.queue.latest_receipt()}))
    }

    pub fn acknowledge_feedback(&self, id: &str, code: &str) -> CallResult<Value> {
        let mut local = self.local.lock().unwrap();
        local.verified_owner()?;
        local.operation(&self.profile, id)?;
        Ok(local.queue.acknowledge_feedback(id, code)?)
    }

    pub fn preview(&self, id: &str) -> Result<Option<Value>> {
        let mut local = self.local.lock().unwrap();
        local.verified_owner()?;
        local.queue.preview(id)
    }

    fn record_decision(
        self: &Arc<Self>,
        id: &str,
        proof: &str,
        approve: bool,
        feedback: Option<&str>,
    ) -> Result<(Record, SessionLoss)> {
        let mut local = self.local.lock().unwrap();
        local.verified_owner()?;
        let record = local.queue.decide(id, proof, approve, feedback)?;
        if let Some(deadline) = local.queue.feedback_deadline(id) {
            let manager = Arc::downgrade(self);
            let id = id.to_owned();
            tokio::spawn(async move {
                tokio::time::sleep_until(deadline).await;
                if let Some(manager) = manager.upgrade() {
                    manager.local.lock().unwrap().queue.remove_feedback(&id);
                }
            });
        }
        Ok((record, local.loss.clone()))
    }

    /// Hand off a durably queued write before replying to the private helper.
    /// A disconnected helper cannot cancel the job or submit the same proof again.
    pub fn acknowledge(
        self: &Arc<Self>,
        decision: &crate::profile::WriteDecision,
    ) -> Result<Value> {
        let (record, loss) = self.record_decision(
            &decision.operation_id,
            &decision.proof,
            decision.approve,
            decision.feedback.as_deref(),
        )?;
        let acknowledgement =
            serde_json::json!({"state": record.state, "operation_id":record.operation_id});
        if record.state == State::Queued {
            let manager = self.clone();
            tokio::spawn(async move { manager.execute_job(record, loss).await });
        }
        Ok(acknowledgement)
    }

    pub async fn decision(
        self: &Arc<Self>,
        id: &str,
        proof: &str,
        approve: bool,
        feedback: Option<&str>,
    ) -> Result<Value> {
        let (record, loss) = self.record_decision(id, proof, approve, feedback)?;
        self.process(record, loss).await.map_err(|error| error.code)
    }

    pub async fn call_submit(self: &Arc<Self>, action: Intent) -> CallResult<Value> {
        let scope = action.scope();
        let (settings, generation, loss, access) = {
            let mut local = self.local.lock().unwrap();
            local.authorize(&Read::Me)?;
            scope
                .authorize(&local.settings)
                .map_err(|code| submission_error(code, &scope, &local.settings))?;
            action.validate()?;
            (
                local.settings.clone(),
                local.generation.clone(),
                local.loss.clone(),
                local.track(),
            )
        };
        let manager = self.clone();
        generation
            .run_client(move |generation| {
                manager.prepare_submission(action, scope, settings, generation, loss, access)
            })
            .await
    }

    async fn prepare_submission(
        self: Arc<Self>,
        action: Intent,
        scope: Scope,
        settings: Settings,
        generation: Generation,
        loss: SessionLoss,
        access: super::permissions::RequestAccess,
    ) -> CallResult<Value> {
        let action = Arc::new(action);
        let serialized =
            serde_json::to_vec(action.as_ref()).map_err(|_| Failure::InvalidRequest)?;
        let bytes = serialized.len();
        let digest = hash(serialized);
        let mut active = generation
            .request
            .run_until_cancelled(self.active.lock())
            .await
            .ok_or(Failure::AccessDenied)?;
        if loss.get().is_some() {
            return Err(CallError::lost(Failure::WriteNotStarted));
        }
        self.local.lock().unwrap().check(&generation)?;
        let automatic = {
            let settings = access.lock().unwrap();
            scope
                .authorize(&settings)
                .map_err(|code| submission_error(code, &scope, &settings))?;
            action.can_skip_review(&settings)
        };
        let mut stage = Stage::Verification;
        let mut reason = None;
        let mut check_submission = |local: &Local| {
            let continuous = access.lock().unwrap();
            local.check_scope(&scope, &continuous).inspect_err(|&code| {
                reason = submission_error(code, &scope, &continuous).reason;
            })
        };
        let reserve = async {
            let account = self
                .connect(&mut active, &settings, &mut stage, &generation)
                .await?;
            {
                let mut local = self.local.lock().unwrap();
                local.check(&generation)?;
                local.queue.open(&self.profile)?;
                if let Some(old) =
                    local
                        .queue
                        .previous(&access.lock().unwrap(), action.key(), &digest)?
                {
                    return Ok((old, None, None));
                }
                check_submission(&local)?;
            }
            let session = active.session.as_ref().ok_or(Failure::BrowserClosed)?;
            let reader = Reader::new(session, &account, &settings);
            let prepared = generation
                .client_data(reader.inspect(&action))
                .await
                .ok_or(Failure::RequestCancelled)??;
            let review_names = if automatic {
                Default::default()
            } else {
                generation
                    .client_data(reader.review_names(&prepared.snapshot))
                    .await
                    .ok_or(Failure::RequestCancelled)??
            };
            let account = stage.verify(&settings, session).await?;
            account.check_sender(&action, &scope)?;
            let draft = prepared.draft_proof();
            let proposal = Proposal {
                target: prepared.proposal(&account),
                review_names,
                activity: prepared.activity,
            };
            let size = serde_json::to_vec(&proposal)
                .map_err(|_| Failure::InvalidRequest)?
                .len();
            if size + action.preview().to_string().len() > 480 * 1024 {
                return Err(Failure::ResponseTooLarge);
            }
            let mut local = self.local.lock().unwrap();
            local.check(&generation)?;
            check_submission(&local)?;
            let item = local.queue.reserve(
                &access.lock().unwrap(),
                action,
                proposal,
                digest,
                bytes + size,
                draft,
            )?;
            let pending = &local.queue.pending[&item.operation_id];
            Ok((
                item,
                pending.feedback_key.clone(),
                pending.automatic.clone(),
            ))
        };
        let result = timeout(READ_LIMIT, reserve)
            .await
            .unwrap_or(Err(Failure::RequestTimeout));
        // Hand off a new job before yielding the tab or awaiting another RPC.
        // A retry can observe a queued job but can never start a second worker.
        let result = result.map(|(item, key, automatic)| {
            if key.is_some() {
                self.expire_later(item.clone());
            }
            let queued = automatic.map(|automatic| {
                let manager = self.clone();
                let job = item.clone();
                let task = tokio::spawn(async move { manager.execute_job(job, loss).await });
                (automatic, task)
            });
            (item, key, queued)
        });
        let result = self
            .finish_request(&mut active, stage, result, &generation)
            .await
            .map_err(|mut error| {
                if !error.session_lost && error.code == Failure::AccessDenied {
                    error.reason = reason;
                }
                error
            })?;
        let (item, feedback_key, queued) = result;
        if let Some((automatic, task)) = queued {
            drop(active);
            // The owner can decide before the automatic worker resumes. Follow the
            // recorded operation as soon as review begins, independently of delivery.
            tokio::select! {
                biased;
                _ = automatic.cancelled() => {}
                result = task => if !automatic.is_cancelled() {
                    return result.map_err(|_| Failure::OperationUnavailable)?;
                }
            }
        } else {
            let mut local = self.local.lock().unwrap();
            local.check(&generation)?;
            scope.authorize(&access.lock().unwrap())?;
            local.verified();
        }
        let Some(key) = feedback_key else {
            return Ok(item.view());
        };
        // A decision may also race an initially manual submission while the tab parks.
        let local = self.local.lock().unwrap();
        local.check(&generation)?;
        let current = local
            .queue
            .get(&access.lock().unwrap(), &item.operation_id)?;
        let mut view = current.view();
        if current.entered_review() {
            view["feedback_key"] = Value::String(key);
        }
        Ok(view)
    }

    fn expire_later(self: &Arc<Self>, item: Record) {
        // Expire the body even if the owner never opens review.
        let manager = Arc::downgrade(self);
        let wait = (item.deadline - self.local.lock().unwrap().queue.now())
            .to_std()
            .unwrap_or_default();
        let deadline = tokio::time::Instant::now() + wait;
        tokio::spawn(async move {
            tokio::time::sleep_until(deadline).await;
            if let Some(manager) = manager.upgrade() {
                let mut local = manager.local.lock().unwrap();
                if local.queue.pending.contains_key(&item.operation_id) {
                    let _ = local
                        .queue
                        .finish_pending(&item.operation_id, State::Expired, None);
                }
            }
        });
    }

    /// The active-tab mutex is the FIFO executor. Only bounded, durably queued
    /// jobs reach it. Once submitted a dropped MCP reply cannot re-send a job.
    async fn process(self: &Arc<Self>, item: Record, loss: SessionLoss) -> CallResult<Value> {
        if item.state != State::Queued {
            return Ok(item.view());
        }
        let manager = self.clone();
        tokio::spawn(async move { manager.execute_job(item, loss).await })
            .await
            .map_err(|_| Failure::OperationUnavailable)?
    }

    async fn execute_job(&self, mut item: Record, loss: SessionLoss) -> CallResult<Value> {
        let mut active = self.active.lock().await;
        if loss.get().is_some() {
            return Err(CallError::lost(Failure::ReviewExpired));
        }
        let (settings, generation, action, snapshot) = {
            let mut local = self.local.lock().unwrap();
            let Some(job) = local.queue.pending.get(&item.operation_id) else {
                return Err(Failure::ReviewExpired.into());
            };
            if job.record.state != State::Queued {
                return Ok(job.record.view());
            }
            if let Err(err) = local.check_scope(&item.scope, &local.settings) {
                local
                    .queue
                    .finish_pending(&item.operation_id, State::Expired, Some(err))?;
                return Err(err.into());
            }
            (
                local.settings.clone(),
                local.generation.clone(),
                job.action.clone(),
                job.proposal.target.clone(),
            )
        };
        let mut stage = Stage::Verification;
        let recheck = async {
            let account = self
                .connect(&mut active, &settings, &mut stage, &generation)
                .await?;
            let session = active.session.as_ref().ok_or(Failure::BrowserClosed)?;
            let reader = Reader::new(session, &account, &settings);
            // Stop expires this queued approval. Keep the identity check that
            // was already in flight, then skip any further inspection.
            let prepared = generation
                .client_data(reader.inspect(&action))
                .await
                .ok_or(Failure::ReviewExpired)??;
            let account = stage.verify(&settings, session).await?;
            account.check_sender(&action, &item.scope)?;
            if !prepared.matches_proposal(&account, &item.scope, snapshot) {
                return Err(Failure::TargetChanged);
            }
            let mut local = self.local.lock().unwrap();
            local.check(&generation)?;
            local.check_scope(&item.scope, &local.settings)?;
            if !local
                .queue
                .pending
                .get(&item.operation_id)
                .is_some_and(|job| job.record.state == State::Queued)
            {
                return Err(Failure::ReviewExpired);
            }
            item = local
                .queue
                .finish_pending(&item.operation_id, State::Executing, None)?;
            let dispatch = generation.request.child_token();
            local.dispatch = Some((item.scope.clone(), dispatch.clone()));
            Ok((account, prepared, dispatch))
        };
        let result = timeout(READ_LIMIT, recheck)
            .await
            .unwrap_or(Err(Failure::RequestTimeout));
        let (account, prepared, dispatch) = match result {
            Ok(data) => data,
            Err(error) => {
                if !stage.loses_session(error) {
                    let mut local = self.local.lock().unwrap();
                    if let Some(job) = local.queue.pending.get(&item.operation_id) {
                        if job.record.state == State::PendingReview {
                            return Ok(job.record.view());
                        }
                        let state = if matches!(
                            error,
                            Failure::ReviewExpired
                                | Failure::TargetChanged
                                | Failure::VersionConflict
                                | Failure::AccessDenied
                        ) {
                            State::Expired
                        } else {
                            State::Failed
                        };
                        local
                            .queue
                            .finish_pending(&item.operation_id, state, Some(error))?;
                    }
                }
                return self
                    .finish_request(&mut active, stage, Err(error), &generation)
                    .await;
            }
        };
        let session = active.session.as_ref().ok_or(Failure::BrowserClosed)?;
        let reader = Reader::new(session, &account, &settings);
        let delivery = timeout(
            Duration::from_secs(150),
            reader.dispatch(&action, &prepared, &mut item, &dispatch, &mut stage),
        )
        .await
        .unwrap_or(Err(Failure::RequestTimeout));
        let delivery_error = delivery.as_ref().err().copied();
        match delivery {
            Ok(receipt) => {
                item.state = State::Succeeded;
                item.receipt = receipt;
            }
            Err(error) => {
                item.state = match error {
                    // File uploads can require another account check after the upload.
                    _ if stage == Stage::Verification => State::Unknown,
                    Failure::ReviewExpired => State::Expired,
                    Failure::AccessDenied
                    | Failure::InvalidRequest
                    | Failure::RateLimited
                    | Failure::NotFound
                    | Failure::UnsupportedContent
                    | Failure::LoginRequired => State::Failed,
                    _ => State::Unknown,
                };
                item.error = Some(if item.state == State::Unknown {
                    Failure::DeliveryUnknown
                } else {
                    error
                });
            }
        }
        // Persist the provider's acknowledgement before any optional re-read.
        {
            let mut local = self.local.lock().unwrap();
            local.dispatch = None;
            // The remote change still happened if recording its receipt fails.
            local.invalidate_result(&item);
            local.queue.save(&item)?;
        }
        if let Some(code) = delivery_error
            && stage.loses_session(code)
        {
            return self
                .finish_request(&mut active, stage, Err(code), &generation)
                .await;
        }
        let mut outage = delivery_error;
        let result = self
            .checked_result(&reader, &generation, item, &mut stage, &mut outage)
            .await;
        self.finish_write_readback(&mut active, result, stage, &generation, outage)
            .await
    }

    async fn checked_result(
        &self,
        reader: &Reader<'_>,
        generation: &Generation,
        mut item: Record,
        stage: &mut Stage,
        outage: &mut Option<Failure>,
    ) -> Result<Value> {
        let settings = reader.settings;
        self.local.lock().unwrap().check(generation)?;
        let reconcile = item.state == State::Unknown || item.receipt.cache_pending;
        if reconcile {
            // The delivery receipt is already recorded. Its optional lookup
            // belongs to the client, unlike an identity check already in flight.
            if let Err(code) = generation
                .client_data(timeout(Duration::from_secs(12), reader.confirm(&mut item)))
                .await
                .ok_or(Failure::RequestCancelled)?
                .unwrap_or(Err(Failure::RequestTimeout))
            {
                if code.ends_session() {
                    return Err(code);
                }
                if matches!(code, Failure::Offline | Failure::RequestTimeout) {
                    *outage = Some(code);
                } else if code == Failure::RateLimited {
                    outage.get_or_insert(code);
                }
            }
        }
        timeout(READ_LIMIT, stage.verify(settings, reader.session))
            .await
            .map_err(|_| Failure::RequestTimeout)??;
        let mut local = self.local.lock().unwrap();
        local.check(generation)?;
        item.scope.authorize(&local.settings)?;
        if reconcile {
            local.queue.save(&item)?;
            Ok(item.view())
        } else {
            Ok(local.queue.get(settings, &item.operation_id)?.view())
        }
    }

    // A provider outcome can be known even when its optional refresh fails.
    async fn finish_write_readback(
        &self,
        active: &mut super::Active,
        result: Result<Value>,
        stage: Stage,
        generation: &Generation,
        outage: Option<Failure>,
    ) -> CallResult<Value> {
        let value = self
            .finish_request(active, stage, result, generation)
            .await?;
        let mut local = self.local.lock().unwrap();
        local.check(generation)?;
        match outage {
            Some(code @ (Failure::Offline | Failure::RequestTimeout)) => local.degrade(code),
            None => local.verified(),
            _ => {}
        }
        Ok(value)
    }

    pub(super) async fn execute_operation(
        &self,
        active: &mut super::Active,
        id: &str,
        generation: Generation,
        access: super::permissions::RequestAccess,
    ) -> CallResult<Value> {
        let (settings, scope) = {
            let local = self.local.lock().unwrap();
            local.check(&generation)?;
            let settings = access.lock().unwrap().clone();
            let scope = local.queue.get(&settings, id)?.scope;
            (settings, scope)
        };
        let mut stage = Stage::Verification;
        let mut outage = None;
        let result = async {
            let account = timeout(
                READ_LIMIT,
                self.connect(active, &settings, &mut stage, &generation),
            )
            .await
            .map_err(|_| Failure::RequestTimeout)??;
            let item = {
                let mut local = self.local.lock().unwrap();
                local.check(&generation)?;
                local.queue.open(&self.profile)?;
                local.queue.get(&settings, id)?
            };
            let session = active.session.as_ref().ok_or(Failure::BrowserClosed)?;
            let reader = Reader::new(session, &account, &settings);
            self.checked_result(&reader, &generation, item, &mut stage, &mut outage)
                .await
        }
        .await;
        let value = self
            .finish_write_readback(active, result, stage, &generation, outage)
            .await?;
        scope.authorize(&access.lock().unwrap())?;
        Ok(value)
    }
}
