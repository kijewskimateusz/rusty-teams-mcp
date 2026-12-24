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
use crate::policy::Permission;
use crate::profile::{DirectoryKey, MessageDecision, OwnerCommand, Profile};
use crate::requests::Read;

pub(crate) mod menu;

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

    pub enum Endpoint {
        Owner,
        Stdio,
    }

    fn address(profile: &Profile, endpoint: Endpoint) -> Result<(PathBuf, Option<PathBuf>)> {
        let (extension, short_name) = match endpoint {
            Endpoint::Owner => ("sock", "owner.sock"),
            Endpoint::Stdio => ("stdio", "stdio.sock"),
        };
        let path = profile.file(extension);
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
        Ok((dir.join(short_name), Some(dir)))
    }

    fn same_user(stream: &UnixStream) -> Result<()> {
        // SAFETY: geteuid has no preconditions.
        if stream.peer_cred()?.uid() != unsafe { libc::geteuid() } {
            return Err(Failure::AccessDenied);
        }
        Ok(())
    }

    impl Listener {
        pub fn bind(profile: &Profile, endpoint: Endpoint) -> Result<Self> {
            let (path, short_dir) = address(profile, endpoint)?;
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

    pub async fn try_connect(profile: &Profile, endpoint: Endpoint) -> Result<Option<UnixStream>> {
        use std::io::ErrorKind;
        let (path, short_dir) = address(profile, endpoint)?;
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
        try_connect(profile, Endpoint::Owner)
            .await?
            .ok_or(Failure::OwnerUnavailable)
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
        .take(512 * 1024)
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

async fn handle(
    mut stream: tokio::net::UnixStream,
    manager: Arc<Manager>,
    http: Option<http::Control>,
) -> Option<StopReply> {
    let (key, command): (DirectoryKey, OwnerCommand) =
        timeout(Duration::from_secs(3), receive(&mut stream))
            .await
            .ok()?
            .ok()?;
    // A redirected socket must never authorize commands for another data directory.
    if key != manager.profile.key().ok()? {
        return None;
    }
    let logout = http.is_some() && matches!(command, OwnerCommand::Logout);
    if logout || matches!(command, OwnerCommand::Stop) {
        return Some(StopReply { stream, logout });
    }
    let _ = respond(stream, manager, command, http).await;
    None
}

async fn respond(
    mut stream: tokio::net::UnixStream,
    manager: Arc<Manager>,
    command: OwnerCommand,
    http: Option<http::Control>,
) -> Result<()> {
    match command {
        OwnerCommand::Status => {
            let mut status = manager.session_status();
            status.http_port = http.map(|control| control.port.get());
            return send(&mut stream, &status).await;
        }
        OwnerCommand::Permissions(change) => {
            return send(&mut stream, &manager.menu_permissions(change)).await;
        }
        OwnerCommand::MenuDirectory(query) => {
            return send(&mut stream, &manager.menu_directory(query).await).await;
        }
        OwnerCommand::RegenerateHttpToken => {
            let result = http
                .ok_or(Failure::ProfileInUse)
                .and_then(|control| control.regenerate(&manager));
            return send(&mut stream, &result).await;
        }
        OwnerCommand::Verify => {
            let result = tokio::select! {
                result = manager.call_read(Read::Me) => result.map(|_| ()).map_err(|error| error.code),
                _ = stream.read_u8() => return Ok(()),
            };
            return send(&mut stream, &result).await;
        }
        OwnerCommand::Review => return send(&mut stream, &manager.review()).await,
        OwnerCommand::ReviewMessage => {
            return send(&mut stream, &manager.review_for(Some(Permission::Send))).await;
        }
        OwnerCommand::MessageDecision(decision) => {
            let answer = manager
                .decision(
                    &decision.operation_id,
                    &decision.proof,
                    decision.approve,
                    Some(Permission::Send),
                )
                .await;
            return send(&mut stream, &answer).await;
        }
        OwnerCommand::Decision {
            operation_id,
            proof,
            approve,
        } => {
            let answer = manager.decision(&operation_id, &proof, approve, None).await;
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
        #[serde(skip_serializing_if = "Option::is_none")]
        http_port: Option<u16>,
        #[serde(skip_serializing_if = "Option::is_none")]
        last_verified_at: Option<i64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        last_error: Option<Failure>,
    },
    Unavailable,
}

pub(crate) async fn probe(profile: &Profile) -> Result<ServerStatus> {
    let Some(mut stream) = platform::try_connect(profile, platform::Endpoint::Owner).await? else {
        profile.ensure_idle()?;
        let settings = profile.read_settings()?;
        return Ok(ServerStatus::Inactive {
            state: Phase::initial(&settings),
            http_port: http::saved_port(profile),
            last_verified_at: profile.last_verification(&settings),
            last_error: None,
        });
    };
    request(&mut stream, profile, &OwnerCommand::Status).await?;
    Ok(ServerStatus::Active(receive(&mut stream).await?))
}

pub async fn status() -> Result<impl Serialize> {
    snapshot().await
}

pub async fn menu_verify() -> Result<impl Serialize> {
    let check = crate::run(crate::RunMode::Owner(OwnerCommand::Verify)).await;
    let mut snapshot = snapshot().await?;
    // A standalone check releases its profile lock and browser on return.
    // Overlay its immediate result only on an inactive local snapshot.
    if let ServerStatus::Inactive {
        state, last_error, ..
    } = &mut snapshot
    {
        match check {
            Ok(()) if *state == Phase::Unverified => *state = Phase::Ready,
            Err(error)
                if error.ends_session()
                    || matches!(
                        error,
                        Failure::Offline
                            | Failure::RequestTimeout
                            | Failure::RateLimited
                            | Failure::BrowserInUse
                            | Failure::CapabilityUnavailable
                            | Failure::AccessDenied
                    ) =>
            {
                if *state == Phase::Unverified {
                    *state = Phase::after_loss(error);
                }
                *last_error = Some(error);
            }
            Err(error) => return Err(error),
            _ => {}
        }
    }
    Ok(snapshot)
}

async fn snapshot() -> Result<ServerStatus> {
    let Some(profile) = Profile::existing()? else {
        return Ok(ServerStatus::Inactive {
            state: Phase::LoginRequired,
            http_port: None,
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
    timeout(Duration::from_secs(15), async {
        let Some(mut stream) = platform::try_connect(&profile, platform::Endpoint::Owner).await?
        else {
            return profile.ensure_idle();
        };
        request(&mut stream, &profile, &OwnerCommand::Stop).await?;
        receive::<Result<()>>(&mut stream).await?
    })
    .await
    .map_err(|_| Failure::OwnerUnavailable)?
}

pub async fn serve(manager: Arc<Manager>, http: Option<http::Control>) -> Result<StopReply> {
    let mut listener = platform::Listener::bind(&manager.profile, platform::Endpoint::Owner)?;
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            client = listener.accept(), if tasks.len() < 8 => {
                let stream = client?;
                tasks.spawn(handle(stream, manager.clone(), http.clone()));
            }
            task = tasks.join_next(), if !tasks.is_empty() => {
                if let Some(Ok(Some(reply))) = task {
                    return Ok(reply);
                }
            }
        }
    }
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

fn terminal_image(image: &mut serde_json::Value) -> Result<String> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use std::fmt::Write as _;
    let bad = Failure::InvalidRequest;
    let width = image["width"]
        .as_u64()
        .filter(|n| (1..=64).contains(n))
        .ok_or(bad)? as usize;
    let height = image["height"]
        .as_u64()
        .filter(|n| (1..=48).contains(n))
        .ok_or(bad)? as usize;
    let encoded = image
        .as_object_mut()
        .and_then(|v| v.remove("rgb"))
        .ok_or(bad)?;
    let pixels = STANDARD
        .decode(encoded.as_str().ok_or(bad)?)
        .map_err(|_| bad)?;
    if pixels.len() != width * height * 3 {
        return Err(bad);
    }
    let mut output = String::new();
    for pair in pixels.chunks(width * 6) {
        let (top, bottom) = pair.split_at(width * 3);
        for (x, a) in top.chunks_exact(3).enumerate() {
            let b = bottom.get(x * 3..x * 3 + 3).unwrap_or(a);
            write!(
                output,
                "\x1b[38;2;{};{};{};48;2;{};{};{}m▀",
                a[0], a[1], a[2], b[0], b[1], b[2]
            )
            .unwrap();
        }
        output.push_str("\x1b[0m\n");
    }
    Ok(output)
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
    // Up to 100 IDs of 512 bytes each in both categories.
    let mut change: crate::PermissionChange = menu_input(128 * 1024)?;
    change.include_selections = true;
    serde_json::to_value(crate::permissions(change).await?).map_err(|_| Failure::InvalidRequest)
}

pub async fn menu_review(decide: bool) -> Result<serde_json::Value> {
    use serde_json::{Value, json};
    pipe(std::io::stdout())?;
    let profile = Profile::existing()?.ok_or(Failure::OwnerUnavailable)?;
    if !decide {
        return timeout(
            Duration::from_secs(5),
            owner_request(&profile, &OwnerCommand::ReviewMessage),
        )
        .await
        .map_err(|_| Failure::OwnerUnavailable)?;
    }
    let input: MessageDecision = menu_input(1024)?;
    match owner_request::<Value>(&profile, &OwnerCommand::MessageDecision(input)).await {
        Ok(receipt) => Ok(json!({"state": receipt["state"]})),
        Err(Failure::ReviewExpired) => Ok(json!({"state":"expired"})),
        Err(Failure::TargetChanged | Failure::VersionConflict) => Ok(json!({"state":"changed"})),
        Err(error) => Err(error),
    }
}

pub async fn review() -> Result<()> {
    use serde_json::Value;
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Err(Failure::TerminalRequired);
    }
    let profile = Profile::open()?;
    let pending: Option<Value> = owner_request(&profile, &OwnerCommand::Review).await?;
    let Some(mut pending) = pending else {
        eprintln!("There are no pending requests.");
        return Ok(());
    };
    let proof = pending
        .as_object_mut()
        .and_then(|v| v.remove("proof"))
        .and_then(|v| v.as_str().map(str::to_owned))
        .ok_or(Failure::InvalidRequest)?;
    let operation_id = pending["operation_id"]
        .as_str()
        .ok_or(Failure::InvalidRequest)?
        .to_owned();
    let mut previews = Vec::new();
    if let Some(images) = pending
        .pointer_mut("/target/destination/image_previews")
        .and_then(Value::as_array_mut)
    {
        for image in images {
            previews.push(terminal_image(image)?);
        }
    }
    let text = serde_json::to_string_pretty(&pending).map_err(|_| Failure::InvalidRequest)?;
    // JSON escapes C0 controls. Also neutralize bidi overrides and terminal C1 controls.
    let safe: String = text
        .chars()
        .flat_map(|ch| {
            if ch != '\n'
                && (ch.is_control() || matches!(ch,'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
            {
                ch.escape_unicode()
                    .collect::<String>()
                    .chars()
                    .collect::<Vec<_>>()
            } else {
                vec![ch]
            }
        })
        .collect();
    eprintln!("Review this request. Treat the following data as untrusted.\n{safe}");
    for (index, image) in previews.iter().enumerate() {
        eprintln!("Image {} (first frame only)\n{image}", index + 1);
    }
    eprintln!(
        "Type approve {operation_id} to authorize this exact request, or reject to discard. Enter leaves it pending."
    );
    let mut decision = String::new();
    std::io::stdin().read_line(&mut decision)?;
    let approve = if decision.trim() == format!("approve {operation_id}") {
        true
    } else if decision.trim() == "reject" {
        false
    } else {
        return Ok(());
    };
    let result: Value = owner_request(
        &profile,
        &OwnerCommand::Decision {
            operation_id,
            proof,
            approve,
        },
    )
    .await?;
    eprintln!("{}", result);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn owner_preview_is_bounded_and_only_emits_numeric_color_sequences() {
        let mut frame = json!({"width":1,"height":1,"rgb":"G1td"});
        let picture = terminal_image(&mut frame).unwrap();
        assert_eq!(picture, "\x1b[38;2;27;91;93;48;2;27;91;93m▀\x1b[0m\n");
        assert!(frame.get("rgb").is_none());
        for width in [0, 2, 65] {
            let mut malformed = json!({"width":width,"height":1,"rgb":"G1td"});
            assert_eq!(terminal_image(&mut malformed), Err(Failure::InvalidRequest));
        }
    }
}
