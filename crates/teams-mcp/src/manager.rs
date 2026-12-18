pub(crate) mod directory;
mod dispatch;
mod events;
pub(crate) mod journal;
pub(crate) mod permissions;
pub(crate) use events::GapReason;
pub use events::WaitForEvent;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use futures_util::FutureExt;
use futures_util::future::{BoxFuture, WeakShared};
use mcp::Access;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;
use tokio::sync::watch;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use crate::error::{Failure, Result};
use crate::profile::{
    ActivityAccess, BrowserChoice, OwnerCommand, Profile, Settings, validate_access,
};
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
}

impl Phase {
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_messages: Option<std::num::NonZeroUsize>,
    pub state: Phase,
    pub last_verified_at: Option<i64>,
}

type Pending = WeakShared<BoxFuture<'static, Result<Value>>>;

struct Local {
    settings: Settings,
    phase: Phase,
    last_verified: Option<DateTime<Utc>>,
    failure: Option<Failure>,
    generation: CancellationToken,
    reads: HashMap<Read, Pending>,
    cache: Cache,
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
            reads: HashMap::new(),
            cache: Cache::default(),
            picker: Cache::default(),
            window: None,
            queue: journal::Queue::default(),
        }
    }

    fn invalidate(&mut self) {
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

    fn verified(&mut self) {
        self.phase = Phase::Ready;
        self.last_verified = Some(Utc::now());
        self.failure = None;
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
        if read.cache_only() && self.phase != Phase::Ready {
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
}

impl Active {
    async fn stop(&mut self) -> Result<()> {
        self.session = None;
        self.idle = false;
        if let Some(host) = &self.host {
            host.stop().await?;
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
        if !(idle && self.listening)
            && self.idle != idle
            && let Some(host) = &self.host
        {
            host.idle(idle).await?;
            self.idle = idle;
        }
        Ok(())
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
    tool_changes: watch::Sender<(bool, bool, bool)>,
}

impl Manager {
    pub fn new(profile: Profile, launch: Arc<Launch>) -> Result<Arc<Self>> {
        let local = Local::new(profile.load()?);
        let tool_changes = watch::channel(local.settings.permissions()).0;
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

    pub fn session_status(&self) -> SessionStatus {
        let local = self.local.lock().unwrap();
        SessionStatus {
            http_port: None,
            pending_messages: std::num::NonZeroUsize::new(local.queue.pending_messages()),
            state: if local.settings.identity.is_none() && local.phase != Phase::Authenticating {
                Phase::LoginRequired
            } else {
                local.phase
            },
            last_verified_at: match local.phase {
                Phase::Unverified => self.profile.last_verification(&local.settings),
                Phase::Ready => local.last_verified.map(|date| date.timestamp()),
                _ => None,
            },
        }
    }

    pub fn status(&self) -> Value {
        let local = self.local.lock().unwrap();
        let automatic = local.queue.window.as_ref().filter(|w| w.until > Utc::now());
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
            "direct_send":local.settings.send_mode == crate::SendMode::Direct,
            "send_mode":local.settings.send_scope(),
            "grants":local.settings.grants,
            "automatic_until":automatic.map(|w|w.until),
            "automatic_grants":automatic.map(|w|&w.grants),
            "listening":local.window.as_ref().is_some_and(|w|!w.stop.is_cancelled()),
            "last_error": local.failure,
            "login_command": "teams-mcp login",
        })
    }

    #[cfg(test)]
    pub fn permissions(&self) -> (bool, bool, bool) {
        self.local.lock().unwrap().settings.permissions()
    }

    pub fn tool_changes(&self) -> watch::Receiver<(bool, bool, bool)> {
        self.tool_changes.subscribe()
    }

    fn announce(&self, settings: &Settings) {
        self.tool_changes.send_replace(settings.permissions());
    }

    pub async fn read(self: &Arc<Self>, read: Read) -> Result<Value> {
        let (pending, generation) = {
            let mut local = self.local.lock().unwrap();
            local.authorize(&read)?;
            let generation = local.generation.clone();
            local.reads.retain(|_, entry| entry.upgrade().is_some());
            let pending = if let Some(previous) = local.reads.get(&read).and_then(Pending::upgrade)
            {
                previous
            } else {
                let manager = self.clone();
                let request = read.clone();
                let expected = generation.clone();
                let pending = async move { manager.execute(request, expected).await }
                    .boxed()
                    .shared();
                local.reads.insert(read, pending.downgrade().unwrap());
                pending
            };
            (pending, generation)
        };
        tokio::select! {
            biased;
            _ = generation.cancelled() => Err(Failure::AccessDenied),
            result = pending => result,
        }
    }

    async fn execute(&self, read: Read, generation: CancellationToken) -> Result<Value> {
        let mut active = self.active.lock().await;
        let (settings, mut page) = {
            let mut local = self.local.lock().unwrap();
            if generation.is_cancelled() {
                return Err(Failure::AccessDenied);
            }
            local.authorize(&read)?;
            let mut page = local.cache.prepare(&read, &local.settings)?;
            if read.cache_only() {
                page.local_search();
                return local.cache.finish(&read, page);
            }
            (local.settings.clone(), page)
        };
        self.fetch_checked(&mut active, &settings, &read, &mut page, &generation)
            .await?;
        let mut local = self.local.lock().unwrap();
        // Revocation and publishing a verified page must be atomic, even
        // if the owner immediately restores the same permissions.
        if generation.is_cancelled() {
            return Err(Failure::AccessDenied);
        }
        local.verified();
        local.cache.finish(&read, page)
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
    ) -> Result<()> {
        let result = timeout(
            Duration::from_secs(100),
            self.fetch(active, settings, read, page),
        )
        .await
        .unwrap_or(Err(Failure::RequestTimeout));
        if let Err(error) = result
            && !generation.is_cancelled()
        {
            if matches!(
                error,
                Failure::AccessDenied
                    | Failure::RateLimited
                    | Failure::CapabilityUnavailable
                    | Failure::NotFound
                    | Failure::ThreadRootRequired
                    | Failure::CursorExpired
                    | Failure::InvalidRequest
            ) {
                if matches!(read, Read::Me) {
                    self.profile.forget_verification();
                }
                self.record_failure(error, false)?;
            } else {
                self.discard_session(active, error).await?;
                return Err(error);
            }
        }
        // Freezing an unsupported or proxied tab is optional.
        let _ = active.idle(true).await;
        result
    }

    async fn fetch(
        &self,
        active: &mut Active,
        settings: &Settings,
        read: &Read,
        page: &mut requests::Page,
    ) -> Result<()> {
        let account = self.connect(active, settings).await?;
        let session = active.session.as_ref().ok_or(Failure::BrowserClosed)?;
        Reader::new(session, &account, settings)
            .fetch(read, page)
            .await?;
        if !matches!(read, Read::Me) {
            Self::check_identity(settings, &requests::verify(session).await?)?;
        }
        Ok(())
    }

    async fn connect(&self, active: &mut Active, settings: &Settings) -> Result<Account> {
        if active.session.is_none() {
            active.stop().await?;
            let host =
                active.launch(self, settings.browser.ok_or(Failure::LoginRequired)?, false)?;
            active.session = Some(web::connect(host, false).await?);
        }
        active.idle(false).await?;
        let session = active.session.as_ref().ok_or(Failure::BrowserClosed)?;
        let account = requests::verify(session).await?;
        Self::check_identity(settings, &account)?;
        Ok(account)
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
        let recorded = self.record_failure(error, true);
        let _ = active.stop().await;
        recorded
    }

    fn record_failure(&self, error: Failure, session_lost: bool) -> Result<()> {
        let mut local = self.local.lock().unwrap();
        local.failure = Some(error);
        if session_lost {
            self.profile.forget_verification();
            // End temporary grants and pending reviews, preserving completed receipts.
            local.queue.revoke();
            if let Some(window) = local.window.take() {
                window.fail(error);
            }
        }
        // Keep no readable page after a lost session or a remote denial.
        if !matches!(
            error,
            Failure::RateLimited
                | Failure::InvalidRequest
                | Failure::CursorExpired
                | Failure::ThreadRootRequired
        ) {
            local.cache.invalidate_changes(None);
            local.picker = Cache::default();
        }
        local.phase = match error {
            Failure::IdentityMismatch => Phase::IdentityMismatch,
            Failure::LoginRequired | Failure::LoginCancelled | Failure::LoginTimeout => {
                Phase::LoginRequired
            }
            Failure::Offline | Failure::RequestTimeout => Phase::Offline,
            _ => Phase::Degraded,
        };
        if error == Failure::IdentityMismatch {
            local.cache = Cache::default();
            local.settings.chats = Access::None;
            local.settings.channels = Access::None;
            local.settings.grants.clear();
            local.settings.send_mode = crate::SendMode::Off;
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
            return self.read(Read::Me).await.map(|_| ());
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
            let mut local = self.local.lock().unwrap();
            if local.settings.mismatch {
                return Err(Failure::IdentityMismatch);
            }
            if local.failure == Some(Failure::LogoutPending) {
                return Err(Failure::LogoutPending);
            }
            let mut settings = local.settings.clone();
            if let OwnerCommand::Policy(change) = command {
                if settings.identity.is_none() {
                    return Err(Failure::LoginRequired);
                }
                let window = settings.policy(change)?;
                if window.is_some() && !keep_open {
                    return Err(Failure::OwnerUnavailable);
                }
                if window.is_none() {
                    self.profile.save(&settings)?;
                }
                local.invalidate();
                local.queue.window = window;
                local.settings = settings;
                self.announce(&local.settings);
                return Ok(());
            }
            if let OwnerCommand::Access {
                chats,
                channels,
                activity,
                saved,
            } = command
            {
                if chats.is_none() && channels.is_none() && activity.is_none() && saved.is_none() {
                    return Err(Failure::InvalidRequest);
                }
                if settings.identity.is_none() {
                    return Err(Failure::LoginRequired);
                }
                if let Some(chats) = chats {
                    settings.chats = chats;
                }
                if let Some(channels) = channels {
                    settings.channels = channels;
                }
                if let Some(saved) = saved {
                    settings.saved = saved;
                }
                if let Some(activity) = activity {
                    settings.activity = activity;
                }
                settings.restrict_sending(&local.settings);
                validate_access(&settings.chats, &settings.channels)?;
                settings.prune_grants();
                self.profile.save(&settings)?;
                local.invalidate();
                local.settings = settings;
                self.announce(&local.settings);
                return Ok(());
            }
            settings
        };
        match command {
            OwnerCommand::Login {
                browser,
                chats,
                channels,
                activity,
                saved,
            } => {
                validate_access(
                    chats.as_ref().unwrap_or(&settings.chats),
                    channels.as_ref().unwrap_or(&settings.channels),
                )?;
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
                        self.profile.save(&settings)?;
                        self.local.lock().unwrap().settings = settings.clone();
                        active.session = Some(web::connect(host.clone(), true).await?);
                        let session = active.session.as_ref().ok_or(Failure::BrowserClosed)?;
                        let account = requests::verify(session).await?;
                        Self::check_identity(&settings, &account)?;
                        if keep_open { host.hide().await?; }
                        settings.identity = Some(account.identity);
                        if let Some(access) = chats { settings.chats = access; }
                        if let Some(access) = channels { settings.channels = access; }
                        if let Some(saved) = saved { settings.saved = saved; }
                        if let Some(access) = activity { settings.activity = access; }
                        settings.restrict_sending(&self.local.lock().unwrap().settings);
                        settings.prune_grants();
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
            | OwnerCommand::Stop
            | OwnerCommand::Permissions(_)
            | OwnerCommand::MenuDirectory(_)
            | OwnerCommand::RegenerateHttpToken
            | OwnerCommand::Review
            | OwnerCommand::ReviewMessage
            | OwnerCommand::MessageDecision(_)
            | OwnerCommand::Decision { .. } => Err(Failure::OwnerUnavailable),
            OwnerCommand::Logout | OwnerCommand::Policy(_) | OwnerCommand::Access { .. } => {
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

    /// Drop temporary approvals, proposals, listeners and reads on HTTP token rotation.
    pub fn disconnect_clients(&self) {
        self.local.lock().unwrap().invalidate();
    }

    pub async fn shutdown(&self) -> Result<()> {
        {
            let mut local = self.local.lock().unwrap();
            local.invalidate();
            // While running, the owner socket supplies the current verification.
            // Save it once, under the profile lock, for a later local snapshot.
            if local.phase == Phase::Ready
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
