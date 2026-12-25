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

struct Local {
    settings: Settings,
    phase: Phase,
    last_verified: Option<DateTime<Utc>>,
    failure: Option<Failure>,
    generation: CancellationToken,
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
            generation: CancellationToken::new(),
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
        self.edit_id = uuid::Uuid::new_v4();
        self.queue.revoke();
        self.generation.cancel();
        if let Some(window) = self.window.take() {
            window.stop.cancel();
        }
        self.generation = CancellationToken::new();
        self.reads.clear();
        self.picker = Cache::default();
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

    fn check(&self, generation: &CancellationToken) -> Result<()> {
        if generation.is_cancelled() {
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
        self == Self::Verification || code.ends_session()
    }
}

/// Status and authorization never wait for the browser. The tab itself serves
/// one operation at a time. Identical concurrent reads share the same future.
pub struct Manager {
    pub profile: Profile,
    launch: Arc<Launch>,
    local: Mutex<Local>,
    active: AsyncMutex<Active>,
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
            active: AsyncMutex::default(),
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
            "skip_review":local.settings.skip_review,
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

    pub async fn call_operation(
        self: &Arc<Self>,
        id: &str,
        wait_seconds: Option<u64>,
    ) -> CallResult<Value> {
        if uuid::Uuid::parse_str(id).is_err() {
            return Err(Failure::InvalidRequest.into());
        }
        match wait_seconds {
            None => self.lookup(Lookup::Operation(id.into())).await,
            Some(seconds @ 1..=30) => {
                self.wait_for_operation(id, Duration::from_secs(seconds))
                    .await
            }
            Some(_) => Err(Failure::InvalidRequest.into()),
        }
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
                let pending = match read.clone() {
                    Lookup::Page(page) => {
                        let (access, revoked) = local.track_read(&page);
                        async move {
                            tokio::select! {
                                biased;
                                _ = revoked.cancelled() => Err(Failure::AccessDenied.into()),
                                result = manager.execute(page, expected, access) => result
                            }
                        }
                        .boxed()
                    }
                    Lookup::Operation(id) => {
                        let access = local.track();
                        async move { manager.execute_operation(&id, expected, access).await }
                            .boxed()
                    }
                }
                .shared();
                local.reads.insert(read, pending.downgrade().unwrap());
                pending
            };
            (pending, generation)
        };
        tokio::select! {
            biased;
            _ = generation.cancelled() => Err(Failure::AccessDenied.into()),
            result = pending => result,
        }
    }

    async fn execute(
        &self,
        read: Read,
        generation: CancellationToken,
        access: permissions::RequestAccess,
    ) -> CallResult<Value> {
        let mut active = self.active.lock().await;
        let (settings, mut page) = {
            let local = self.local.lock().unwrap();
            if generation.is_cancelled() {
                return Err(Failure::AccessDenied.into());
            }
            local.authorize(&read)?;
            let mut settings = access.lock().unwrap().clone();
            read.authorize(&settings)?;
            local.cache.limit_to_cursor(&read, &mut settings)?;
            let page = local.cache.prepare(&read, &settings)?;
            (settings, page)
        };
        self.fetch_checked(&mut active, &settings, &read, &mut page, &generation)
            .await?;
        let mut local = self.local.lock().unwrap();
        // Revocation and publishing a verified page must be atomic, even
        // if the owner immediately restores the same permissions.
        if generation.is_cancelled() {
            return Err(Failure::AccessDenied.into());
        }
        let mut continuous = settings;
        continuous.restrict_to(&access.lock().unwrap());
        page.restrict(&read, &continuous)?;
        page.add_sending_policy(&read, &local.settings);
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
        generation: &CancellationToken,
    ) -> CallResult<()> {
        let mut stage = Stage::Verification;
        let result = timeout(Duration::from_secs(100), async {
            let account = self
                .connect(active, settings, &mut stage, generation)
                .await?;
            let session = active.session.as_ref().ok_or(Failure::BrowserClosed)?;
            Reader::new(session, &account, settings)
                .fetch(read, page)
                .await?;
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
        generation: &CancellationToken,
    ) -> Result<Account> {
        if active.session.is_none() {
            active.stop().await?;
            self.local.lock().unwrap().check(generation)?;
            let host =
                active.launch(self, settings.browser.ok_or(Failure::LoginRequired)?, false)?;
            let resume = Resume(active);
            let session = web::connect(host, false).await?;
            let account = stage.verify(settings, &session).await?;
            let mut local = self.local.lock().unwrap();
            local.check(generation)?;
            resume.0.session = Some(session);
            // A successful resume counts even when the subsequent lookup fails.
            local.verified();
            return Ok(account);
        }
        active.idle(false).await?;
        let session = active.session.as_ref().ok_or(Failure::BrowserClosed)?;
        stage.verify(settings, session).await
    }

    async fn finish_request<T>(
        &self,
        active: &mut Active,
        stage: Stage,
        result: Result<T>,
        generation: &CancellationToken,
    ) -> CallResult<T> {
        if let Err(&code) = result.as_ref() {
            if !generation.is_cancelled() && stage.loses_session(code) {
                let error = self
                    .discard_session(active, code)
                    .await
                    .err()
                    .unwrap_or(code);
                return Err(CallError::lost(error));
            }
            let mut local = self.local.lock().unwrap();
            if !generation.is_cancelled() {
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
        // Freezing is optional, but a closed browser invalidates the session.
        if let Err(code) = active.idle(true).await
            && code.ends_session()
            && !generation.is_cancelled()
        {
            let error = self
                .discard_session(active, code)
                .await
                .err()
                .unwrap_or(code);
            return Err(CallError::lost(error));
        }
        if generation.is_cancelled() {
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
        local.phase = if local.settings.identity.is_none() {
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
            local.settings.skip_review = false;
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
            | OwnerCommand::Quit
            | OwnerCommand::Stop
            | OwnerCommand::Permissions(_)
            | OwnerCommand::MenuDirectory(_)
            | OwnerCommand::HttpToken { .. }
            | OwnerCommand::Start { .. }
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
                local.invalidate();
            }
            return Ok(token);
        }
        crate::http::http_token(&self.profile, regenerate)
    }

    pub(crate) fn disconnect_clients(&self) {
        self.local.lock().unwrap().invalidate();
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
