pub(crate) mod directory;
mod dispatch;
mod events;
pub(crate) mod journal;
mod operation_wait;
pub(crate) mod permissions;
pub(crate) use events::GapReason;
pub use events::WaitForEvent;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use crate::Access;
use chrono::{DateTime, Utc};
use futures_util::FutureExt;
use futures_util::future::{BoxFuture, WeakShared};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;
use tokio::sync::watch;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use crate::error::{CallError, CallResult, Failure, Result};
use crate::profile::{ActivityAccess, BrowserChoice, OwnerCommand, Profile, Settings};
use crate::requests::{self, Account, Cache, Read, Reader};
use crate::web::{self, Host, Launch};

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Phase {
    Unverified,
    LoginRequired,
    Authenticating,
    Ready,
    Degraded,
    Offline,
    IdentityMismatch,
    IdentityUnverified,
}

impl Phase {
    pub(crate) fn after_loss(error: Failure) -> Self {
        match error {
            Failure::IdentityMismatch => Self::IdentityMismatch,
            Failure::IdentityUnverified => Self::IdentityUnverified,
            Failure::LoginRequired | Failure::LoginCancelled | Failure::LoginTimeout => {
                Self::LoginRequired
            }
            _ => Self::Offline,
        }
    }

    pub(crate) fn initial(settings: &Settings) -> Self {
        if settings.mismatch {
            Self::IdentityMismatch
        } else if settings.identity.is_some() {
            Self::Unverified
        } else {
            Self::LoginRequired
        }
    }
}

/// Ordinary status carries only a count. Fetch a preview separately on owner request.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SessionStatus {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub http_port: Option<u16>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub start_on_launch: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub http_settings_invalid: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_messages: Option<std::num::NonZeroUsize>,
    pub state: Phase,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub owner_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub verified: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resuming: bool,
    pub last_verified_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_error: Option<Failure>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
enum Lookup {
    Page(Read),
    Operation(String),
}

type Pending = WeakShared<BoxFuture<'static, CallResult<Value>>>;

/// A session loss stops writes and event waits. Reads that retain access
/// across permission edits may resume when they get the tab.
type SessionLoss = Arc<OnceLock<Failure>>;

/// Only a full invalidation cancels the owner's session. A client disconnect
/// cancels its requests while their last identity check may still finish.
#[derive(Clone, Default)]
struct Generation {
    session: CancellationToken,
    request: CancellationToken,
}

impl Generation {
    // When the reply and Stop arrive together, discard the reply before
    // the caller starts another lookup or identity check.
    async fn client_data<T>(&self, fetch: impl Future<Output = T>) -> Option<T> {
        tokio::select! {
            biased;
            _ = self.request.cancelled() => None,
            result = fetch => Some(result),
        }
    }

    // Dropping the last client waiter cancels data access. The task still
    // owns the tab until it finishes any identity check and parks the tab.
    // Replacing the Teams session cancels the entire task.
    async fn run_client<F>(mut self, work: impl FnOnce(Self) -> F) -> CallResult<Value>
    where
        F: Future<Output = CallResult<Value>> + Send + 'static,
    {
        self.request = self.request.child_token();
        let _cancel = self.request.clone().drop_guard();
        let session = self.session.clone();
        let work = work(self);
        tokio::spawn(async move {
            tokio::select! {
                biased;
                _ = session.cancelled() => Err(Failure::AccessDenied.into()),
                result = work => result,
            }
        })
        .await
        .map_err(|_| Failure::RequestCancelled)?
    }

    fn for_owner(&self) -> Self {
        Self {
            session: self.session.clone(),
            request: self.session.clone(),
        }
    }
}

struct Local {
    settings: Settings,
    phase: Phase,
    last_verified: Option<DateTime<Utc>>,
    failure: Option<Failure>,
    generation: Generation,
    loss: SessionLoss,
    reads: HashMap<Lookup, Pending>,
    requests: permissions::Requests,
    // The active tab executes one job. Revoke its remaining steps separately
    // from the session so an acknowledgement already in flight is still saved.
    dispatch: Option<(crate::operations::Scope, CancellationToken)>,
    edit_id: uuid::Uuid,
    cache: Cache,
    cache_denied: bool,
    // Picker continuations must never be accepted by an MCP request.
    picker: Cache,
    window: Option<Arc<events::Window>>,
    queue: journal::Queue,
}

impl Local {
    fn new(settings: Settings) -> Self {
        Self {
            phase: Phase::initial(&settings),
            settings,
            last_verified: None,
            failure: None,
            generation: Generation::default(),
            loss: SessionLoss::default(),
            reads: HashMap::new(),
            requests: vec![],
            dispatch: None,
            edit_id: uuid::Uuid::new_v4(),
            cache: Cache::default(),
            cache_denied: false,
            picker: Cache::default(),
            window: None,
            queue: journal::Queue::default(),
        }
    }

    fn invalidate(&mut self) {
        self.generation.session.cancel();
        self.generation.session = CancellationToken::new();
        self.edit_id = uuid::Uuid::new_v4();
        self.picker = Cache::default();
        self.disconnect_clients();
    }

    fn disconnect_clients(&mut self) {
        self.queue.revoke();
        self.generation.request.cancel();
        if let Some(window) = self.window.take() {
            window.stop.cancel();
        }
        self.generation.request = CancellationToken::new();
        self.reads.clear();
        // Keep only deletion markers across access changes within this account.
        self.cache.invalidate_changes(None);
    }

    fn degrade(&mut self, code: Failure) {
        self.failure = Some(code);
        self.phase = Phase::Degraded;
    }

    fn verified(&mut self) {
        self.phase = Phase::Ready;
        self.cache_denied = false;
        self.last_verified = Some(Utc::now());
        self.failure = None;
    }

    fn check(&self, generation: &Generation) -> Result<()> {
        if generation.request.is_cancelled() {
            return Err(Failure::AccessDenied);
        }
        self.authorize(&Read::Me)
    }

    fn operation(&mut self, profile: &Profile, id: &str) -> Result<journal::Record> {
        self.authorize(&Read::Me)?;
        if !self.settings.can_write() {
            return Err(Failure::AccessDenied);
        }
        self.queue.open(profile)?;
        self.queue.get(&self.settings, id)
    }

    fn authorize(&self, read: &Read) -> Result<()> {
        if self.failure == Some(Failure::LogoutPending) {
            return Err(Failure::LogoutPending);
        }
        match self.phase {
            Phase::Authenticating => return Err(Failure::LoginInProgress),
            Phase::IdentityMismatch => return Err(Failure::IdentityMismatch),
            Phase::LoginRequired => return Err(Failure::LoginRequired),
            _ => {}
        }
        if self.settings.identity.is_none() {
            return Err(Failure::LoginRequired);
        }
        read.authorize(&self.settings)?;
        if read.cache_only() && (self.phase != Phase::Ready || self.cache_denied) {
            return Err(Failure::CacheUnavailable);
        }
        Ok(())
    }
}

#[derive(Default)]
struct Active {
    host: Option<Arc<dyn Host>>,
    session: Option<session::Session>,
    idle: bool,
    listening: bool,
    stopping: Option<tokio::task::JoinHandle<Result<()>>>,
}

impl Active {
    fn begin_stop(&mut self) {
        self.session = None;
        self.idle = false;
        if self.stopping.is_none()
            && let Some(host) = self.host.clone()
        {
            self.stopping = Some(tokio::spawn(async move { host.stop().await }));
        }
    }

    async fn stop(&mut self) -> Result<()> {
        self.begin_stop();
        if let Some(stopping) = &mut self.stopping {
            let result = stopping.await;
            self.stopping = None;
            result.map_err(|_| Failure::BrowserInUse)??;
        }
        self.host = None;
        Ok(())
    }

    fn launch(
        &mut self,
        manager: &Manager,
        browser: BrowserChoice,
        visible: bool,
    ) -> Result<Arc<dyn Host>> {
        let directory = manager.profile.browser_dir()?;
        let host = (manager.launch)(browser, &directory, visible)?;
        self.host = Some(host.clone());
        Ok(host)
    }

    async fn idle(&mut self, idle: bool) -> Result<()> {
        if self.session.is_some()
            && !(idle && self.listening)
            && self.idle != idle
            && let Some(host) = &self.host
        {
            // A cancelled freeze can still reach the browser. Always thaw it
            // on the next read unless the previous thaw was acknowledged.
            self.idle = true;
            host.idle(idle).await?;
            self.idle = idle;
        }
        Ok(())
    }
}

// The shared future owns this guard until verification succeeds. Dropping
// its final waiter starts cleanup even if no subsequent request ever arrives.
// Active::stop joins that cleanup before a new launch or profile unlock.
struct Resume<'a>(&'a mut Active);

impl Drop for Resume<'_> {
    fn drop(&mut self) {
        if self.0.session.is_none() {
            self.0.begin_stop();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stage {
    Verification,
    Feature,
}

impl Stage {
    pub(crate) async fn verify(
        &mut self,
        settings: &Settings,
        session: &session::Session,
    ) -> Result<Account> {
        *self = Self::Verification;
        let account = requests::verify(session).await?;
        Manager::check_identity(settings, &account)?;
        *self = Self::Feature;
        Ok(account)
    }

    pub(crate) fn loses_session(self, code: Failure) -> bool {
        (self == Self::Verification && code != Failure::RequestCancelled) || code.ends_session()
    }
}

/// Status and authorization never wait for the browser. The tab itself serves
/// one operation at a time. Identical concurrent reads share the same future.
pub struct Manager {
    pub profile: Profile,
    launch: Arc<Launch>,
    local: Mutex<Local>,
    active: Arc<AsyncMutex<Active>>,
    listener: AsyncMutex<()>,
    owner: AsyncMutex<()>,
    login_cancel: Mutex<Option<CancellationToken>>,
    tool_changes: watch::Sender<Vec<String>>,
}

impl Manager {
    pub fn new(profile: Profile, launch: Arc<Launch>) -> Result<Arc<Self>> {
        let mut local = Local::new(profile.load()?);
        if local.phase == Phase::Unverified {
            local.last_verified = profile
                .last_verification(&local.settings)
                .and_then(|seconds| DateTime::from_timestamp(seconds, 0));
        }
        let tool_changes = watch::channel(crate::tools::advertised(&local.settings)).0;
        Ok(Arc::new(Self {
            profile,
            launch,
            local: Mutex::new(local),
            active: Arc::default(),
            listener: AsyncMutex::new(()),
            owner: AsyncMutex::new(()),
            login_cancel: Mutex::new(None),
            tool_changes,
        }))
    }

    pub(crate) fn with_verified_owner<T>(&self, action: impl FnOnce() -> Result<T>) -> Result<T> {
        let _owner = self
            .owner
            .try_lock()
            .map_err(|_| Failure::LoginInProgress)?;
        let local = self.local.lock().unwrap();
        local.verified_owner()?;
        action()
    }

    pub fn session_status(&self) -> SessionStatus {
        let local = self.local.lock().unwrap();
        SessionStatus {
            http_port: None,
            start_on_launch: false,
            http_settings_invalid: false,
            owner_only: false,
            verified: local.verified_owner().is_ok(),
            // A client can be rechecking a previously verified account when
            // the network returns. The menu must wait for that result too.
            resuming: matches!(
                local.phase,
                Phase::Unverified
                    | Phase::Offline
                    | Phase::IdentityUnverified
                    | Phase::Ready
                    | Phase::Degraded
            ) && self.active.try_lock().is_err(),
            pending_messages: std::num::NonZeroUsize::new(local.queue.pending_messages()),
            state: local.phase,
            last_verified_at: local.last_verified.map(|date| date.timestamp()),
            last_error: local.failure,
        }
    }

    pub fn status(&self) -> Value {
        let local = self.local.lock().unwrap();

        let label = |access: &Access| match access {
            Access::None => "none",
            Access::Selected(_) => "selected",
            Access::All => "all",
        };
        json!({
            "state": local.phase,
            "last_verified_at": local.last_verified,
            "browser": local.settings.browser,
            "chat_access": label(&local.settings.chats),
            "channel_access": label(&local.settings.channels),
            "activity_access": local.settings.activity,
            "saved_access": local.settings.saved,
            "write": local.settings.can_write(),
            "send_chats":label(&local.settings.send_chats),
            "send_channels":label(&local.settings.send_channels),
            "write_policies":crate::policy::PolicyView::Session.policies(&local.settings,None),
            "grants":local.settings.grants,
            "listening":local.window.as_ref().is_some_and(|w|!w.stop.is_cancelled()),
            "last_error": local.failure,
            "sign_in": "Teams MCP menu",
        })
    }

    #[cfg(test)]
    pub(crate) async fn wait_for_reads(&self, count: usize) {
        timeout(Duration::from_secs(3), async {
            while self
                .local
                .lock()
                .unwrap()
                .reads
                .values()
                .filter_map(Pending::upgrade)
                // Exclude the temporary reference from upgrade().
                .filter_map(|read| read.strong_count().map(|n| n - 1))
                .sum::<usize>()
                < count
            {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }

    #[cfg(test)]
    pub fn permissions(&self) -> (bool, bool, bool) {
        self.local.lock().unwrap().settings.permissions()
    }

    pub fn tool_changes(&self) -> watch::Receiver<Vec<String>> {
        self.tool_changes.subscribe()
    }

    fn announce(&self, settings: &Settings) {
        self.tool_changes.send_if_modified(|names| {
            let next = crate::tools::advertised(settings);
            if *names == next {
                false
            } else {
                *names = next;
                true
            }
        });
    }

    pub async fn call_read(self: &Arc<Self>, read: Read) -> CallResult<Value> {
        self.lookup(Lookup::Page(read)).await
    }

    pub(crate) async fn resume_if_needed(self: &Arc<Self>) -> Result<()> {
        // The menu snapshot can be stale. Never queue another attempt behind
        // a client that is already using the tab to recover the session.
        let Ok(mut active) = self.active.clone().try_lock_owned() else {
            return Err(Failure::LoginInProgress);
        };
        let pending = {
            let mut local = self.local.lock().unwrap();
            local.authorize(&Read::Me)?;
            let key = Lookup::Page(Read::Me);
            if local.verified_owner().is_ok() {
                return Ok(());
            }
            if local.reads.get(&key).and_then(Pending::upgrade).is_some() {
                return Err(Failure::LoginInProgress);
            }
            // A concurrent get_me joins this attempt. Only the menu can keep
            // it alive after the transport and its waiters have gone away.
            let generation = local.generation.for_owner();
            let access = local.track();
            let manager = self.clone();
            let pending = async move {
                manager
                    .execute(&mut active, Read::Me, generation, access)
                    .await
            }
            .boxed()
            .shared();
            local.reads.insert(key, pending.downgrade().unwrap());
            pending
        };
        pending.await.map(|_| ()).map_err(|error| error.code)
    }

    pub async fn call_operation(
        self: &Arc<Self>,
        id: &str,
        wait_seconds: Option<u64>,
        feedback_key: Option<&str>,
    ) -> CallResult<Value> {
        if uuid::Uuid::parse_str(id).is_err() {
            return Err(Failure::InvalidRequest.into());
        }
        let mut result = match wait_seconds {
            None => self.lookup(Lookup::Operation(id.into())).await,
            Some(seconds @ 1..=30) => {
                self.wait_for_operation(id, Duration::from_secs(seconds))
                    .await
            }
            Some(_) => Err(Failure::InvalidRequest.into()),
        }?;
        // Never put caller-specific data in a shared lookup or journal view.
        // The owner can decide while the verified pending view is in flight.
        // Return that snapshot intact. A subsequent check gets the decision and comment together.
        if let Some(key) = feedback_key
            && result.get("review_decision").is_some()
        {
            let local = self.local.lock().unwrap();
            local.verified_owner()?;
            local.queue.attach_feedback(id, key, &mut result);
        }
        Ok(result)
    }

    async fn lookup(self: &Arc<Self>, read: Lookup) -> CallResult<Value> {
        let (pending, generation) = {
            let mut local = self.local.lock().unwrap();
            match &read {
                Lookup::Page(read) => {
                    local.authorize(read)?;
                    if read.cache_only() {
                        let mut settings = local.settings.clone();
                        local.cache.limit_to_cursor(read, &mut settings)?;
                        let mut page = local.cache.prepare(read, &settings)?;
                        page.local_search();
                        page.restrict(read, &settings)?;
                        return Ok(local.cache.finish(read, page)?);
                    }
                }
                Lookup::Operation(id) => {
                    local.operation(&self.profile, id)?;
                }
            }
            let generation = local.generation.clone();
            local.reads.retain(|_, entry| entry.upgrade().is_some());
            let pending = if let Some(previous) = local.reads.get(&read).and_then(Pending::upgrade)
            {
                previous
            } else {
                let manager = self.clone();
                let expected = generation.clone();
                let pending = match &read {
                    Lookup::Page(page) => {
                        let (access, revoked) = local.track_read(page);
                        let request = manager.client_read(read.clone(), expected, access);
                        async move {
                            tokio::select! {
                                biased;
                                _ = revoked.cancelled() => Err(Failure::AccessDenied.into()),
                                result = request => result
                            }
                        }
                        .boxed()
                    }
                    Lookup::Operation(_) => manager
                        .client_read(read.clone(), expected, local.track())
                        .boxed(),
                }
                .shared();
                local.reads.insert(read, pending.downgrade().unwrap());
                pending
            };
            (pending, generation)
        };
        tokio::select! {
            biased;
            _ = generation.request.cancelled() => Err(Failure::AccessDenied.into()),
            result = pending => result,
        }
    }

    async fn client_read(
        self: Arc<Self>,
        read: Lookup,
        generation: Generation,
        access: permissions::RequestAccess,
    ) -> CallResult<Value> {
        let mut active = self.active.clone().lock_owned().await;
        generation
            .run_client(move |generation| async move {
                match read {
                    Lookup::Page(page) => self.execute(&mut active, page, generation, access).await,
                    Lookup::Operation(id) => {
                        self.execute_operation(&mut active, &id, generation, access)
                            .await
                    }
                }
            })
            .await
    }

    async fn execute(
        &self,
        active: &mut Active,
        read: Read,
        generation: Generation,
        access: permissions::RequestAccess,
    ) -> CallResult<Value> {
        let (settings, mut page) = {
            let local = self.local.lock().unwrap();
            if generation.request.is_cancelled() {
                return Err(Failure::AccessDenied.into());
            }
            local.authorize(&read)?;
            let mut settings = access.lock().unwrap().clone();
            read.authorize(&settings)?;
            local.cache.limit_to_cursor(&read, &mut settings)?;
            let page = local.cache.prepare(&read, &settings)?;
            (settings, page)
        };
        self.fetch_checked(active, &settings, &read, &mut page, &generation)
            .await?;
        let mut local = self.local.lock().unwrap();
        // Revocation and publishing a verified page must be atomic, even
        // if the owner immediately restores the same permissions.
        if generation.request.is_cancelled() {
            return Err(Failure::AccessDenied.into());
        }
        let mut continuous = settings;
        continuous.restrict_to(&access.lock().unwrap());
        page.restrict(&read, &continuous)?;
        page.add_write_policies(&read, &local.settings);
        let data = local.cache.finish(&read, page)?;
        local.verified();
        Ok(data)
    }

    // Owner and client directory reads must invalidate the same stale session
    // and message cache on remote denial, even though paging is isolated.
    async fn fetch_checked(
        &self,
        active: &mut Active,
        settings: &Settings,
        read: &Read,
        page: &mut requests::Page,
        generation: &Generation,
    ) -> CallResult<()> {
        let mut stage = Stage::Verification;
        let result = timeout(Duration::from_secs(100), async {
            let account = self
                .connect(active, settings, &mut stage, generation)
                .await?;
            let session = active.session.as_ref().ok_or(Failure::BrowserClosed)?;
            let reader = Reader::new(session, &account, settings);
            generation
                .client_data(reader.fetch(read, page))
                .await
                .ok_or(Failure::RequestCancelled)??;
            if !matches!(read, Read::Me) {
                stage.verify(settings, session).await?;
            }
            Ok(())
        })
        .await
        .unwrap_or(Err(Failure::RequestTimeout));
        self.finish_request(active, stage, result, generation).await
    }

    async fn connect(
        &self,
        active: &mut Active,
        settings: &Settings,
        stage: &mut Stage,
        generation: &Generation,
    ) -> Result<Account> {
        if active.session.is_none() {
            active.stop().await?;
            {
                let local = self.local.lock().unwrap();
                // Distinguish cancellation before launch from a provider's
                // AccessDenied response during the actual identity check.
                if generation.request.is_cancelled() {
                    return Err(Failure::RequestCancelled);
                }
                local.authorize(&Read::Me)?;
            }
            let host =
                active.launch(self, settings.browser.ok_or(Failure::LoginRequired)?, false)?;
            let resume = Resume(active);
            // Until the first verification succeeds there is no session to
            // retain. The last waiter still owns cancellation of this launch.
            let (session, account) = generation
                .request
                .run_until_cancelled(async {
                    let session = web::connect(host, false).await?;
                    let account = stage.verify(settings, &session).await?;
                    Ok::<_, Failure>((session, account))
                })
                .await
                .ok_or(Failure::RequestCancelled)??;
            let mut local = self.local.lock().unwrap();
            local.check(generation)?;
            resume.0.session = Some(session);
            // A successful resume counts even when the subsequent lookup fails.
            local.verified();
            return Ok(account);
        }
        active.idle(false).await?;
        if generation.request.is_cancelled() {
            return Err(Failure::RequestCancelled);
        }
        let session = active.session.as_ref().ok_or(Failure::BrowserClosed)?;
        stage.verify(settings, session).await
    }

    async fn finish_request<T>(
        &self,
        active: &mut Active,
        stage: Stage,
        result: Result<T>,
        generation: &Generation,
    ) -> CallResult<T> {
        if let Err(&code) = result.as_ref() {
            // A detached write may confirm session loss after its client left.
            if !generation.session.is_cancelled() && stage.loses_session(code) {
                let error = self
                    .discard_session(active, code)
                    .await
                    .err()
                    .unwrap_or(code);
                return Err(CallError::lost(error));
            }
            let mut local = self.local.lock().unwrap();
            if !generation.request.is_cancelled() {
                match code {
                    Failure::Offline | Failure::RequestTimeout => {
                        local.degrade(code);
                    }
                    Failure::AccessDenied => {
                        local.cache_denied = true;
                        local.cache.invalidate_changes(None);
                        local.picker = Cache::default();
                    }
                    _ => {}
                }
            }
        }
        // A cancelled request still needs to park its tab. If Stop arrives
        // during a freeze, the next request can thaw the tab immediately.
        let parked = tokio::select! {
            biased;
            result = active.idle(true) => result,
            _ = generation.request.cancelled(), if !generation.request.is_cancelled() => {
                return Err(Failure::AccessDenied.into());
            }
        };
        // Freezing is optional, but a closed browser invalidates the session.
        if let Err(code) = parked
            && code.ends_session()
            && !generation.session.is_cancelled()
        {
            let error = self
                .discard_session(active, code)
                .await
                .err()
                .unwrap_or(code);
            return Err(CallError::lost(error));
        }
        if generation.request.is_cancelled() {
            return Err(Failure::AccessDenied.into());
        }
        Ok(result?)
    }

    fn check_identity(settings: &Settings, account: &Account) -> Result<()> {
        if settings
            .identity
            .as_ref()
            .is_some_and(|id| id != &account.identity)
        {
            return Err(Failure::IdentityMismatch);
        }
        Ok(())
    }

    async fn discard_session(&self, active: &mut Active, error: Failure) -> Result<()> {
        // Revoke approvals and persist any mismatch before cancellation can interrupt shutdown.
        let recorded = self.record_loss(error);
        let _ = active.stop().await;
        recorded
    }

    fn record_loss(&self, error: Failure) -> Result<()> {
        let mut local = self.local.lock().unwrap();
        local.failure = Some(error);
        local.edit_id = uuid::Uuid::new_v4();
        self.profile.forget_verification();
        let _ = std::mem::take(&mut local.loss).set(error);
        local.queue.revoke();
        if let Some(window) = local.window.take() {
            window.fail(error);
        }
        local.cache.invalidate_changes(None);
        local.picker = Cache::default();
        local.phase = if local.settings.identity.is_none()
            || (local.phase == Phase::Authenticating && error == Failure::BrowserClosed)
        {
            Phase::LoginRequired
        } else {
            Phase::after_loss(error)
        };
        if error == Failure::IdentityMismatch {
            local.cache = Cache::default();
            local.settings.chats = Access::None;
            local.settings.channels = Access::None;
            local.settings.grants.clear();
            local.settings.send_chats = Access::None;
            local.settings.send_channels = Access::None;
            local.settings.review_exceptions.clear();
            local.settings.activity = ActivityAccess::None;
            local.settings.saved = false;
            local.settings.mismatch = true;
            local.last_verified = None;
            self.announce(&local.settings);
            self.profile.save(&local.settings)?;
        }
        Ok(())
    }

    pub async fn owner(&self, command: OwnerCommand, cancelled: CancellationToken) -> Result<()> {
        self.owner_command(command, cancelled, true).await
    }

    pub async fn standalone(self: &Arc<Self>, command: OwnerCommand) -> Result<()> {
        if matches!(command, OwnerCommand::Verify) {
            return self
                .call_read(Read::Me)
                .await
                .map(|_| ())
                .map_err(|error| error.code);
        }
        self.owner_command(command, CancellationToken::new(), false)
            .await
    }

    async fn owner_command(
        &self,
        command: OwnerCommand,
        cancelled: CancellationToken,
        keep_open: bool,
    ) -> Result<()> {
        if let OwnerCommand::Logout = command {
            if let Some(login) = self.login_cancel.lock().unwrap().as_ref() {
                login.cancel();
            }
            let _owner = self.owner.lock().await;
            return self.logout().await;
        }
        let _owner = self
            .owner
            .try_lock()
            .map_err(|_| Failure::LoginInProgress)?;
        let mut settings = {
            let local = self.local.lock().unwrap();
            if local.settings.mismatch {
                return Err(Failure::IdentityMismatch);
            }
            if local.failure == Some(Failure::LogoutPending) {
                return Err(Failure::LogoutPending);
            }
            local.settings.clone()
        };
        match command {
            OwnerCommand::Login { browser } => {
                if let (Some(a), Some(b)) = (settings.browser, browser)
                    && a != b
                {
                    return Err(Failure::BrowserUnsupported);
                }
                let choice = browser.or(settings.browser).unwrap_or_default();
                {
                    let mut local = self.local.lock().unwrap();
                    local.invalidate();
                    self.profile.forget_verification();
                    local.phase = Phase::Authenticating;
                    local.last_verified = None;
                    local.failure = None;
                }
                *self.login_cancel.lock().unwrap() = Some(cancelled.clone());
                let _listener = self.listener.lock().await;
                let mut active = self.active.lock().await;
                let result = tokio::select! {
                    _ = cancelled.cancelled() => Err(Failure::LoginCancelled),
                    result = timeout(Duration::from_secs(365), async {
                        active.stop().await?;
                        let host = active.launch(self, choice, true)?;
                        settings.browser = Some(choice);

                        active.session = Some(web::connect(host.clone(), true).await?);
                        let session = active.session.as_ref().ok_or(Failure::BrowserClosed)?;
                        let account = requests::verify(session).await?;
                        Self::check_identity(&settings, &account)?;
                        if keep_open { host.hide().await?; }
                        settings.identity = Some(account.identity);
                        self.profile.save(&settings)?;
                        Ok(())
                    }) => result.unwrap_or(Err(Failure::LoginTimeout)),
                };
                self.login_cancel.lock().unwrap().take();
                if let Err(error) = result {
                    self.discard_session(&mut active, error).await?;
                    return Err(error);
                }
                {
                    let mut local = self.local.lock().unwrap();
                    local.settings = settings;
                    local.verified();
                    self.announce(&local.settings);
                }
                if keep_open {
                    let _ = active.idle(true).await;
                }
                Ok(())
            }
            OwnerCommand::Status
            | OwnerCommand::Verify
            | OwnerCommand::ResetHttp
            | OwnerCommand::Resume
            | OwnerCommand::Stop
            | OwnerCommand::Quit
            | OwnerCommand::Permissions(_)
            | OwnerCommand::MenuDirectory(_)
            | OwnerCommand::HttpToken { .. }
            | OwnerCommand::Start { .. }
            | OwnerCommand::ReviewPage
            | OwnerCommand::ReviewQueue
            | OwnerCommand::Preview(_)
            | OwnerCommand::RecordDecision(_)
            | OwnerCommand::Review
            | OwnerCommand::Decision(_) => Err(Failure::OwnerUnavailable),
            OwnerCommand::Logout => {
                unreachable!()
            }
        }
    }

    async fn logout(&self) -> Result<()> {
        self.profile.start_logout()?;
        {
            let mut local = self.local.lock().unwrap();
            local.invalidate();
            *local = Local::new(Settings::default());
            local.failure = Some(Failure::LogoutPending);
            self.announce(&local.settings);
        }
        let _listener = self.listener.lock().await;
        self.active
            .lock()
            .await
            .stop()
            .await
            .map_err(|_| Failure::LogoutPending)?;
        self.profile.finish_logout()?;
        self.local.lock().unwrap().failure = None;
        Ok(())
    }

    pub(crate) fn owner_token(
        &self,
        http: Option<&crate::http::Control>,
        regenerate: bool,
    ) -> Result<String> {
        let _owner = self
            .owner
            .try_lock()
            .map_err(|_| Failure::LoginInProgress)?;
        let mut local = self.local.lock().unwrap();
        local.verified_owner()?;
        if let Some(control) = http {
            // Only return a credential that matches the running listener.
            let token = control.token(&self.profile, regenerate)?;
            if regenerate {
                local.disconnect_clients();
            }
            return Ok(token);
        }
        crate::http::http_token(&self.profile, regenerate)
    }

    pub(crate) fn disconnect_clients(&self) {
        self.local.lock().unwrap().disconnect_clients();
    }

    pub async fn shutdown(&self) -> Result<()> {
        {
            let mut local = self.local.lock().unwrap();
            local.invalidate();
            // While running, the owner socket supplies the current verification.
            // Save it once, under the profile lock, for a later local snapshot.
            if matches!(local.phase, Phase::Ready | Phase::Degraded)
                && let Some(date) = local.last_verified
            {
                let _ = self
                    .profile
                    .remember_verification(&local.settings, date.timestamp());
            }
        }
        let _listener = self.listener.lock().await;
        self.active.lock().await.stop().await
    }
}
