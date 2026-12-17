use chrono::Utc;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use super::journal::{Record, State};
use super::{Active, Local, Manager};
use crate::error::{Failure, Result};
use crate::operations::{Image, Intent, Scope, hash};
use crate::policy::Permission;
use crate::profile::Settings;
use crate::requests::{self, Key, Read, Reader, allowed};

const READ_LIMIT: Duration = Duration::from_secs(100);

impl Local {
    fn check(&self, generation: &CancellationToken) -> Result<()> {
        if generation.is_cancelled() {
            return Err(Failure::AccessDenied);
        }
        self.authorize(&Read::Me)
    }

    fn check_scope(&self, scope: &Scope) -> Result<()> {
        self.authorize(&Read::Me)?;
        scope.authorize(&self.settings)?;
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
        self.review_for(None)
    }

    pub fn review_for(&self, only: Option<Permission>) -> Result<Option<Value>> {
        let mut local = self.local.lock().unwrap();
        local.authorize(&Read::Me)?;
        local.queue.review(only)
    }

    pub async fn decision(
        self: &Arc<Self>,
        id: &str,
        proof: &str,
        approve: bool,
        only: Option<Permission>,
    ) -> Result<Value> {
        let record = {
            let mut local = self.local.lock().unwrap();
            local.authorize(&Read::Me)?;
            local.queue.decide(id, proof, approve, only)?
        };
        self.process(record).await
    }

    async fn finish_request(
        &self,
        active: &mut Active,
        result: Result<Value>,
        generation: &CancellationToken,
    ) -> Result<Value> {
        if let Err(failure) = result
            && failure.ends_session()
            && !generation.is_cancelled()
        {
            self.discard_session(active, failure).await?;
            return Err(failure);
        }
        let _ = active.idle(true).await;
        let mut local = self.local.lock().unwrap();
        local.check(generation)?;
        if result.is_ok() {
            local.verified();
        }
        result
    }

    pub async fn extra_read(&self, query: Option<String>, image: Option<Image>) -> Result<Value> {
        let (settings, generation, revision) = {
            let local = self.local.lock().unwrap();
            local.authorize(&Read::Me)?;
            if let Some(q) = &query {
                if local.settings.grant(Permission::People, None).is_none() {
                    return Err(Failure::AccessDenied);
                }
                if q.trim().is_empty() || q.len() > 256 || q.chars().any(char::is_control) {
                    return Err(Failure::InvalidRequest);
                }
            } else if let Some(input) = &image {
                if !allowed(&local.settings, &input.conversation_id) {
                    return Err(Failure::AccessDenied);
                }
                input.validate()?;
                let root = input.root().map(str::to_owned);
                if Key(
                    input.conversation_id.clone(),
                    root,
                    input.message_id.clone(),
                )
                .hidden(&local.cache.deleted)
                {
                    return Err(Failure::NotFound);
                }
            } else {
                return Err(Failure::InvalidRequest);
            }
            (
                local.settings.clone(),
                local.generation.clone(),
                local.cache.revision(),
            )
        };
        let mut active = self.active.lock().await;
        {
            let local = self.local.lock().unwrap();
            local.check(&generation)?;
            if image.is_some() && local.cache.revision() != revision {
                return Err(Failure::ResyncRequired);
            }
        }
        let result = timeout(READ_LIMIT, async {
            let account = self.connect(&mut active, &settings).await?;
            let session = active.session.as_ref().ok_or(Failure::BrowserClosed)?;
            let reader = Reader::new(session, &account, &settings);
            let mut value = match (&query, &image) {
                (Some(q), None) => reader.people(q).await?,
                (None, Some(input)) => reader.image(input).await?,
                _ => return Err(Failure::InvalidRequest),
            };
            Self::check_identity(&settings, &requests::verify(session).await?)?;
            if image.is_some() {
                value["source"] = json!("server");
                value["partial"] = json!(false);
                value["as_of"] = json!(Utc::now());
                value["warnings"] = json!([]);
            }
            Ok(value)
        })
        .await
        .unwrap_or(Err(Failure::RequestTimeout));
        let value = self
            .finish_request(&mut active, result, &generation)
            .await?;
        if image.is_some() && self.local.lock().unwrap().cache.revision() != revision {
            return Err(Failure::ResyncRequired);
        }
        Ok(value)
    }

    pub async fn submit(self: &Arc<Self>, action: Intent) -> Result<Value> {
        let scope = action.scope();
        let (settings, generation) = {
            let local = self.local.lock().unwrap();
            local.authorize(&Read::Me)?;
            scope.authorize(&local.settings)?;
            action.validate()?;
            (local.settings.clone(), local.generation.clone())
        };
        let action = Arc::new(action);
        let serialized =
            serde_json::to_vec(action.as_ref()).map_err(|_| Failure::InvalidRequest)?;
        let bytes = serialized.len();
        let digest = hash(serialized);
        let mut active = self.active.lock().await;
        self.local.lock().unwrap().check(&generation)?;
        let reserve = async {
            let account = self.connect(&mut active, &settings).await?;
            {
                let mut local = self.local.lock().unwrap();
                local.check(&generation)?;
                local.queue.open(&self.profile)?;
                if let Some(old) = local.queue.previous(&settings, action.key(), &digest)? {
                    return Ok((old, false));
                }
                local.check_scope(&scope)?;
            }
            let session = active.session.as_ref().ok_or(Failure::BrowserClosed)?;
            let reader = Reader::new(session, &account, &settings);
            let prepared = reader.inspect(&action).await?;
            Self::check_identity(&settings, &requests::verify(session).await?)?;
            let snapshot = prepared.proposal(&account);
            let size = snapshot.to_string().len();
            if size + action.preview().to_string().len() > 480 * 1024 {
                return Err(Failure::ResponseTooLarge);
            }
            let mut local = self.local.lock().unwrap();
            local.check(&generation)?;
            local.check_scope(&scope)?;
            let item = local.queue.reserve(
                &settings,
                action,
                snapshot,
                digest,
                bytes + size,
                prepared.draft_proof(),
            )?;
            Ok((item, true))
        };
        let result = timeout(READ_LIMIT, reserve)
            .await
            .unwrap_or(Err(Failure::RequestTimeout));
        // Hand off a new job before yielding the tab or awaiting another RPC.
        // A retry can observe a queued job but can never start a second worker.
        let mut queued = None;
        let result = result.map(|(item, fresh)| {
            let view = item.view();
            if fresh {
                if item.state == State::Queued {
                    let manager = self.clone();
                    queued = Some(tokio::spawn(async move { manager.execute_job(item).await }));
                } else {
                    self.expire_later(item);
                }
            }
            view
        });
        let result = self
            .finish_request(&mut active, result, &generation)
            .await?;
        drop(active);
        match queued {
            Some(task) => task.await.map_err(|_| Failure::OperationUnavailable)?,
            None => Ok(result),
        }
    }

    fn expire_later(self: &Arc<Self>, item: Record) {
        // Expire the body even if the owner never opens review.
        let manager = Arc::downgrade(self);
        let wait = (item.deadline - Utc::now()).to_std().unwrap_or_default();
        tokio::spawn(async move {
            tokio::time::sleep(wait + Duration::from_millis(10)).await;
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
    async fn process(self: &Arc<Self>, item: Record) -> Result<Value> {
        if item.state != State::Queued {
            return Ok(item.view());
        }
        let manager = self.clone();
        tokio::spawn(async move { manager.execute_job(item).await })
            .await
            .map_err(|_| Failure::OperationUnavailable)?
    }

    async fn execute_job(&self, mut item: Record) -> Result<Value> {
        let mut active = self.active.lock().await;
        let (settings, generation, action, snapshot) = {
            let mut local = self.local.lock().unwrap();
            let Some(job) = local.queue.pending.get(&item.operation_id) else {
                return Err(Failure::ReviewExpired);
            };
            if job.record.state != State::Queued {
                return Err(Failure::ReviewExpired);
            }
            if let Err(err) = local.check_scope(&item.scope) {
                local
                    .queue
                    .finish_pending(&item.operation_id, State::Expired, Some(err))?;
                return Err(err);
            }
            (
                local.settings.clone(),
                local.generation.clone(),
                job.action.clone(),
                job.snapshot.clone(),
            )
        };
        let recheck = async {
            let account = self.connect(&mut active, &settings).await?;
            let session = active.session.as_ref().ok_or(Failure::BrowserClosed)?;
            let reader = Reader::new(session, &account, &settings);
            let prepared = reader.inspect(&action).await?;
            if snapshot != prepared.proposal(&account) {
                return Err(Failure::TargetChanged);
            }
            Self::check_identity(&settings, &requests::verify(session).await?)?;
            let mut local = self.local.lock().unwrap();
            local.check(&generation)?;
            local.check_scope(&item.scope)?;
            if item.deadline <= Utc::now() {
                return Err(Failure::ReviewExpired);
            }
            local
                .queue
                .finish_pending(&item.operation_id, State::Executing, None)?;
            Ok((account, prepared))
        };
        let result = timeout(READ_LIMIT, recheck)
            .await
            .unwrap_or(Err(Failure::RequestTimeout));
        let (account, prepared) = match result {
            Ok(data) => data,
            Err(error) => {
                {
                    let mut local = self.local.lock().unwrap();
                    if local.queue.pending.contains_key(&item.operation_id) {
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
                    .finish_request(&mut active, Err(error), &generation)
                    .await;
            }
        };
        let session = active.session.as_ref().ok_or(Failure::BrowserClosed)?;
        let reader = Reader::new(session, &account, &settings);
        let delivery = timeout(
            Duration::from_secs(150),
            reader.dispatch(&action, &prepared, &mut item, &generation),
        )
        .await
        .unwrap_or(Err(Failure::DeliveryUnknown));
        match delivery {
            Ok(receipt) => {
                item.state = State::Succeeded;
                item.receipt = receipt;
            }
            Err(error) => {
                item.state = match error {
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
            // The remote change still happened if recording its receipt fails.
            local.invalidate_result(&item);
            local.queue.save(&item)?;
        }
        let result = self
            .checked_result(&reader, session, &settings, &generation, item)
            .await;
        self.finish_request(&mut active, result, &generation).await
    }

    async fn checked_result(
        &self,
        reader: &Reader<'_>,
        session: &session::Session,
        settings: &Settings,
        generation: &CancellationToken,
        mut item: Record,
    ) -> Result<Value> {
        self.local.lock().unwrap().check(generation)?;
        let reconcile = item.state == State::Unknown || item.receipt.cache_pending;
        if reconcile {
            let _ = timeout(Duration::from_secs(12), reader.confirm(&mut item)).await;
        }
        let account = timeout(READ_LIMIT, requests::verify(session))
            .await
            .map_err(|_| Failure::RequestTimeout)??;
        Self::check_identity(settings, &account)?;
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

    pub async fn operation(&self, id: &str) -> Result<Value> {
        if uuid::Uuid::parse_str(id).is_err() {
            return Err(Failure::InvalidRequest);
        }
        let (generation, settings) = {
            let mut local = self.local.lock().unwrap();
            local.authorize(&Read::Me)?;
            if !local.settings.can_write() {
                return Err(Failure::AccessDenied);
            }
            local.queue.open(&self.profile)?;
            local.queue.get(&local.settings, id)?;
            (local.generation.clone(), local.settings.clone())
        };
        let mut active = self.active.lock().await;
        self.local.lock().unwrap().check(&generation)?;
        let result = async {
            let account = timeout(READ_LIMIT, self.connect(&mut active, &settings))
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
            self.checked_result(&reader, session, &settings, &generation, item)
                .await
        }
        .await;
        self.finish_request(&mut active, result, &generation).await
    }
}
