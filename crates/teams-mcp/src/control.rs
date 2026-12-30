//! Private owner commands. Only an explicit review requests a proposal.
//! Browser credentials never cross this channel.
use std::sync::Arc;
use std::time::Duration;

use serde::{Serialize, de::DeserializeOwned};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::task::JoinSet;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use crate::error::{Failure, Result};
use crate::http;
use crate::manager::{Manager, Phase, SessionStatus};
use crate::profile::{DirectoryKey, OwnerCommand, Profile, WriteDecision};
use crate::requests::Read;

mod platform {
    use super::*;
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    use std::path::PathBuf;
    use tokio::net::{UnixListener, UnixStream};

    pub struct Listener {
        socket: UnixListener,
        path: PathBuf,
        short_dir: Option<PathBuf>,
    }

    fn address(profile: &Profile) -> Result<(PathBuf, Option<PathBuf>)> {
        let path = profile.file("sock");
        // sockaddr_un has room for only 103 path bytes plus a NUL on macOS.
        if path.as_os_str().len() <= 103 {
            return Ok((path, None));
        }
        // The lock file is stable across logouts and only one process owns it.
        // A short private directory lets both processes find the same socket
        // even when their TMPDIR settings differ.
        let lock = profile.file("lock").symlink_metadata()?;
        if !lock.is_file() {
            return Err(Failure::ProfileUnavailable);
        }
        let dir = PathBuf::from(format!(
            "/tmp/teams-mcp-{:x}-{:x}-{:x}",
            lock.uid(),
            lock.dev(),
            lock.ino()
        ));
        Ok((dir.join("owner.sock"), Some(dir)))
    }

    fn same_user(stream: &UnixStream) -> Result<()> {
        // SAFETY: geteuid has no preconditions.
        if stream.peer_cred()?.uid() != unsafe { libc::geteuid() } {
            return Err(Failure::AccessDenied);
        }
        Ok(())
    }

    impl Listener {
        pub fn bind(profile: &Profile) -> Result<Self> {
            let (path, short_dir) = address(profile)?;
            if let Some(dir) = &short_dir {
                crate::profile::private_dir(dir)?;
            }
            if let Ok(meta) = path.symlink_metadata() {
                if !meta.file_type().is_socket() {
                    return Err(Failure::ProfileUnavailable);
                }
                std::fs::remove_file(&path)?;
            }
            Ok(Self {
                socket: UnixListener::bind(&path)?,
                path,
                short_dir,
            })
        }

        pub async fn accept(&mut self) -> Result<UnixStream> {
            loop {
                let (stream, _) = self.socket.accept().await?;
                if same_user(&stream).is_ok() {
                    return Ok(stream);
                }
            }
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.path);
            if let Some(dir) = &self.short_dir {
                let _ = std::fs::remove_dir(dir);
            }
        }
    }

    pub async fn try_connect(profile: &Profile) -> Result<Option<UnixStream>> {
        use std::io::ErrorKind;
        let (path, short_dir) = address(profile)?;
        if let Some(dir) = short_dir
            && !crate::profile::existing_private_dir(&dir)?
        {
            return Ok(None);
        }
        match path.symlink_metadata() {
            Ok(meta) if meta.file_type().is_socket() && meta.nlink() == 1 => {}
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            _ => return Err(Failure::ProfileUnavailable),
        }
        let stream = match UnixStream::connect(path).await {
            Ok(stream) => stream,
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::NotFound | ErrorKind::ConnectionRefused
                ) =>
            {
                return Ok(None);
            }
            Err(_) => return Err(Failure::OwnerUnavailable),
        };
        same_user(&stream)?;
        Ok(Some(stream))
    }

    pub async fn connect(profile: &Profile) -> Result<UnixStream> {
        try_connect(profile).await?.ok_or(Failure::OwnerUnavailable)
    }
}

async fn send(stream: &mut (impl AsyncWrite + Unpin), message: &impl Serialize) -> Result<()> {
    let mut bytes = serde_json::to_vec(message).map_err(|_| Failure::InvalidRequest)?;
    bytes.push(b'\n');
    stream
        .write_all(&bytes)
        .await
        .map_err(|_| Failure::OwnerUnavailable)
}

async fn receive<T: DeserializeOwned>(stream: &mut (impl AsyncRead + Unpin)) -> Result<T> {
    let mut bytes = Vec::new();
    BufReader::new(stream)
        .take(4 * 1024 * 1024)
        .read_until(b'\n', &mut bytes)
        .await
        .map_err(|_| Failure::OwnerUnavailable)?;
    if bytes.pop() != Some(b'\n') {
        return Err(Failure::OwnerUnavailable);
    }
    serde_json::from_slice(&bytes).map_err(|_| Failure::InvalidRequest)
}

pub struct StopReply {
    stream: tokio::net::UnixStream,
    pub logout: bool,
}

impl StopReply {
    /// Acknowledge only after the managed browser and the profile lock have been released.
    pub async fn finish(mut self, result: Result<()>) {
        let _ = send(&mut self.stream, &result).await;
    }
}

async fn request(
    stream: &mut tokio::net::UnixStream,
    profile: &Profile,
    command: &OwnerCommand,
) -> Result<()> {
    send(stream, &(profile.key()?, command)).await
}

enum Event {
    Quit(StopReply),
    Status(tokio::net::UnixStream),
    Start(tokio::net::UnixStream, std::num::NonZeroU16),
    Disable(tokio::net::UnixStream),
    Reset(tokio::net::UnixStream),
    Token(tokio::net::UnixStream, bool),
}

async fn handle(mut stream: tokio::net::UnixStream, manager: Arc<Manager>) -> Option<Event> {
    let (key, command): (DirectoryKey, OwnerCommand) =
        timeout(Duration::from_secs(3), receive(&mut stream))
            .await
            .ok()?
            .ok()?;
    // A redirected socket must never authorize commands for another data directory.
    if key != manager.profile.key().ok()? {
        return None;
    }
    match command {
        OwnerCommand::Start { port } => Some(Event::Start(stream, port)),
        OwnerCommand::Status => Some(Event::Status(stream)),
        OwnerCommand::Quit | OwnerCommand::Logout => Some(Event::Quit(StopReply {
            stream,
            logout: matches!(command, OwnerCommand::Logout),
        })),
        OwnerCommand::Stop => Some(Event::Disable(stream)),
        OwnerCommand::ResetHttp => Some(Event::Reset(stream)),
        OwnerCommand::HttpToken { regenerate } => Some(Event::Token(stream, regenerate)),
        command => {
            let _ = respond(stream, manager, command).await;
            None
        }
    }
}

async fn respond(
    mut stream: tokio::net::UnixStream,
    manager: Arc<Manager>,
    command: OwnerCommand,
) -> Result<()> {
    match command {
        OwnerCommand::Permissions(change) => {
            return send(&mut stream, &manager.menu_permissions(change)).await;
        }
        OwnerCommand::MenuDirectory(query) => {
            return send(&mut stream, &manager.menu_directory(query).await).await;
        }
        OwnerCommand::Verify | OwnerCommand::Resume => {
            let verify = async {
                if matches!(command, OwnerCommand::Resume) {
                    manager.resume_if_needed().await
                } else {
                    manager
                        .call_read(Read::Me)
                        .await
                        .map(|_| ())
                        .map_err(|error| error.code)
                }
            };
            let result = tokio::select! {
                result = verify => result,
                _ = stream.read_u8() => return Ok(()),
            };
            return send(&mut stream, &result).await;
        }
        OwnerCommand::ReviewPage => return send(&mut stream, &manager.review_page()).await,
        OwnerCommand::ReviewQueue => return send(&mut stream, &manager.review_queue()).await,
        OwnerCommand::Preview(id) => return send(&mut stream, &manager.preview(&id)).await,
        OwnerCommand::RecordDecision(decision) => {
            return send(&mut stream, &manager.acknowledge(&decision)).await;
        }
        OwnerCommand::Review => return send(&mut stream, &manager.review()).await,
        OwnerCommand::Decision(decision) => {
            let answer = manager
                .decision(
                    &decision.operation_id,
                    &decision.proof,
                    decision.approve,
                    decision.feedback.as_deref(),
                )
                .await;
            return send(&mut stream, &answer).await;
        }
        _ => {}
    }
    let cancelled = CancellationToken::new();
    let operation = manager.owner(command, cancelled.clone());
    tokio::pin!(operation);
    tokio::select! {
        result = &mut operation => send(&mut stream, &result).await,
        _ = stream.read_u8() => {
            cancelled.cancel();
            operation.await
        }
    }
}

pub async fn forward(profile: &Profile, command: OwnerCommand) -> Result<()> {
    let mut stream = platform::connect(profile).await?;
    request(&mut stream, profile, &command).await?;
    timeout(Duration::from_secs(380), receive::<Result<()>>(&mut stream))
        .await
        .map_err(|_| Failure::OwnerUnavailable)??
}

#[derive(Serialize)]
#[serde(tag = "server", rename_all = "snake_case")]
pub(crate) enum ServerStatus {
    Active(SessionStatus),
    Inactive {
        state: Phase,
        #[serde(flatten)]
        http: http::Snapshot,
        #[serde(skip_serializing_if = "Option::is_none")]
        last_verified_at: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        last_error: Option<Failure>,
    },
    Unavailable,
}

pub(crate) async fn probe(profile: &Profile) -> Result<ServerStatus> {
    let Some(mut stream) = platform::try_connect(profile).await? else {
        profile.ensure_idle()?;
        let settings = profile.read_settings()?;
        return Ok(ServerStatus::Inactive {
            state: Phase::initial(&settings),
            http: http::snapshot(profile),
            last_verified_at: profile.last_verification(&settings),
            last_error: None,
        });
    };
    request(&mut stream, profile, &OwnerCommand::Status).await?;
    Ok(ServerStatus::Active(receive(&mut stream).await?))
}

pub async fn status() -> Result<impl Serialize> {
    let Some(profile) = Profile::existing()? else {
        return Ok(ServerStatus::Inactive {
            state: Phase::LoginRequired,
            http: http::Snapshot::default(),
            last_verified_at: None,
            last_error: None,
        });
    };
    Ok(
        match timeout(Duration::from_secs(2), probe(&profile)).await {
            Ok(Ok(status)) => status,
            _ => ServerStatus::Unavailable,
        },
    )
}

pub async fn stop() -> Result<()> {
    let Some(profile) = Profile::existing()? else {
        return Ok(());
    };
    // Cancel a pending start even when no helper is running after an exit.
    if let Some(_lock) = profile.try_lock()? {
        if profile.logout_pending()? {
            return Err(Failure::LogoutPending);
        }
        return http::disable_startup(&profile);
    }
    forward(&profile, OwnerCommand::Stop).await
}

pub async fn quit() -> Result<()> {
    let Some(profile) = Profile::existing()? else {
        return Ok(());
    };
    timeout(Duration::from_secs(15), async {
        let Some(mut stream) = platform::try_connect(&profile).await? else {
            return profile.ensure_idle();
        };
        request(&mut stream, &profile, &OwnerCommand::Quit).await?;
        receive::<Result<()>>(&mut stream).await?
    })
    .await
    .map_err(|_| Failure::OwnerUnavailable)?
}

enum Transport {
    Stopped,
    Running {
        control: http::Control,
        server: futures_util::future::BoxFuture<'static, Result<()>>,
    },
}

impl Transport {
    fn control(&self) -> Option<&http::Control> {
        match self {
            Self::Stopped => None,
            Self::Running { control, .. } => Some(control),
        }
    }

    fn status(&self, manager: &Manager) -> SessionStatus {
        let mut status = manager.session_status();
        let saved = http::snapshot(&manager.profile);
        status.owner_only = self.control().is_none();
        status.http_port = self
            .control()
            .map(|http| http.port.get())
            .or(saved.http_port);
        status.start_on_launch = saved.start_on_launch;
        status.http_settings_invalid = saved.http_settings_invalid;
        status
    }

    fn start(&mut self, manager: &Arc<Manager>, port: std::num::NonZeroU16) -> Result<()> {
        manager.with_verified_owner(|| {
            if self.control().is_some() {
                return Err(Failure::ProfileInUse);
            }
            let server = http::Server::bind(&manager.profile, port)?;
            *self = Self::Running {
                control: server.control.clone(),
                server: Box::pin(server.serve(manager.clone())),
            };
            Ok(())
        })
    }

    fn disconnect(&mut self, manager: &Manager) {
        if self.control().is_some() {
            *self = Self::Stopped;
            manager.disconnect_clients();
        }
    }

    async fn finished(&mut self) -> Result<()> {
        match self {
            Self::Running { server, .. } => server.await,
            Self::Stopped => std::future::pending().await,
        }
    }
}

// Only this loop changes the listener and credentials. A slow verification
// runs in a separate task, so the owner can still cancel a pending start.
pub(crate) async fn serve(manager: Arc<Manager>) -> Result<StopReply> {
    let mut listener = platform::Listener::bind(&manager.profile)?;
    let mut tasks = JoinSet::new();
    let mut transport = Transport::Stopped;
    eprintln!("ready");
    loop {
        tokio::select! {
            _ = transport.finished() => transport.disconnect(&manager),
            client = listener.accept(), if tasks.len() < 8 => {
                tasks.spawn(handle(client?, manager.clone()));
            }
            task = tasks.join_next(), if !tasks.is_empty() => {
                let Some(Ok(Some(event))) = task else { continue };
                match event {
                    Event::Quit(reply) => return Ok(reply),
                    Event::Status(mut stream) => {
                        let _ = send(&mut stream, &transport.status(&manager)).await;
                    }
                    Event::Token(mut stream, regenerate) => {
                        let result = manager.owner_token(transport.control(), regenerate);
                        let _ = send(&mut stream, &result).await;
                    }
                    Event::Reset(mut stream) => {
                        let result = manager.with_verified_owner(|| {
                            if transport.control().is_some() { return Err(Failure::ProfileInUse); }
                            http::reset(&manager.profile)
                        });
                        let _ = send(&mut stream, &result).await;
                    }
                    Event::Disable(mut stream) => {
                        transport.disconnect(&manager);
                        let result = http::disable_startup(&manager.profile);
                        let _ = send(&mut stream, &result).await;
                    }
                    Event::Start(mut stream, port) => {
                        let result = transport.start(&manager, port);
                        let _ = send(&mut stream, &result).await;
                    }
                }
            }
        }
    }
}

pub async fn menu_token(regenerate: bool) -> Result<String> {
    pipe(std::io::stdout())?;
    let profile = Profile::existing()?.ok_or(Failure::LoginRequired)?;
    owner_request(&profile, &OwnerCommand::HttpToken { regenerate }).await
}

pub(crate) async fn owner_request<T: DeserializeOwned>(
    profile: &Profile,
    command: &OwnerCommand,
) -> Result<T> {
    let mut stream = platform::connect(profile).await?;
    request(&mut stream, profile, command).await?;
    timeout(Duration::from_secs(380), receive::<Result<T>>(&mut stream))
        .await
        .map_err(|_| Failure::OwnerUnavailable)??
}

/// Keep private menu data out of process arguments, terminals and files.
fn pipe(stream: impl std::os::fd::AsFd) -> Result<()> {
    use std::os::unix::fs::FileTypeExt;
    let file = std::fs::File::from(stream.as_fd().try_clone_to_owned()?);
    if !file.metadata()?.file_type().is_fifo() {
        return Err(Failure::InvalidRequest);
    }
    Ok(())
}

fn menu_input<T: DeserializeOwned>(limit: u64) -> Result<T> {
    use std::io::{Read as _, stdin};
    pipe(stdin())?;
    let mut bytes = Vec::new();
    stdin().take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(Failure::InvalidRequest);
    }
    serde_json::from_slice(&bytes).map_err(|_| Failure::InvalidRequest)
}

pub async fn menu_permissions(directory: bool) -> Result<serde_json::Value> {
    pipe(std::io::stdout())?;
    if directory {
        let query = menu_input(1024)?;
        let profile = Profile::existing()?.ok_or(Failure::LoginRequired)?;
        return owner_request(&profile, &OwnerCommand::MenuDirectory(query)).await;
    }
    let change: crate::PermissionChange = menu_input(1024 * 1024)?;
    serde_json::to_value(crate::permissions(change).await?).map_err(|_| Failure::InvalidRequest)
}

pub async fn menu_review(command: MenuReview) -> Result<serde_json::Value> {
    pipe(std::io::stdout())?;
    let profile = Profile::existing()?.ok_or(Failure::OwnerUnavailable)?;
    let request = match command {
        MenuReview::List => OwnerCommand::ReviewPage,
        MenuReview::Preview => OwnerCommand::Preview(menu_input(1024)?),
        MenuReview::Decision => {
            OwnerCommand::RecordDecision(menu_input::<WriteDecision>(8 * 1024)?)
        }
    };
    match timeout(Duration::from_secs(5), owner_request(&profile, &request))
        .await
        .map_err(|_| Failure::OwnerUnavailable)?
    {
        Err(Failure::ReviewExpired) => Ok(serde_json::json!({"state":"expired"})),
        result => result,
    }
}

pub enum MenuReview {
    List,
    Preview,
    Decision,
}
