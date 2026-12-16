//! Private owner commands. Only an explicit terminal review requests a proposal.
//! Browser credentials never cross this channel.
use std::sync::Arc;
use std::time::Duration;

use serde::{Serialize, de::DeserializeOwned};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::task::JoinSet;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

use crate::error::{Failure, Result};
use crate::manager::{Manager, Phase, SessionStatus};
use crate::profile::{OwnerCommand, Profile, ProfileKey};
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
        .take(512 * 1024)
        .read_until(b'\n', &mut bytes)
        .await
        .map_err(|_| Failure::OwnerUnavailable)?;
    if bytes.pop() != Some(b'\n') {
        return Err(Failure::OwnerUnavailable);
    }
    serde_json::from_slice(&bytes).map_err(|_| Failure::InvalidRequest)
}

pub struct StopReply(tokio::net::UnixStream);

impl StopReply {
    /// Acknowledge only after the managed browser and the profile lock have been released.
    pub async fn finish(mut self, result: Result<()>) {
        let _ = send(&mut self.0, &result).await;
    }
}

async fn request(
    stream: &mut tokio::net::UnixStream,
    profile: &Profile,
    command: &OwnerCommand,
) -> Result<()> {
    send(stream, &(profile.key()?, command)).await
}

async fn handle(mut stream: tokio::net::UnixStream, manager: Arc<Manager>) -> Option<StopReply> {
    let (key, command): (ProfileKey, OwnerCommand) =
        timeout(Duration::from_secs(3), receive(&mut stream))
            .await
            .ok()?
            .ok()?;
    // A socket renamed onto another profile must never authorize its commands.
    if key != manager.profile.key().ok()? {
        return None;
    }
    if matches!(command, OwnerCommand::Stop) {
        return Some(StopReply(stream));
    }
    let _ = respond(stream, manager, command).await;
    None
}

async fn respond(
    mut stream: tokio::net::UnixStream,
    manager: Arc<Manager>,
    command: OwnerCommand,
) -> Result<()> {
    match command {
        OwnerCommand::Status => return send(&mut stream, &manager.session_status()).await,
        OwnerCommand::Verify => {
            let result = manager.read(Read::Me).await.map(|_| ());
            return send(&mut stream, &result).await;
        }
        OwnerCommand::Review => return send(&mut stream, &manager.review()).await,
        OwnerCommand::Decision {
            operation_id,
            proof,
            approve,
        } => {
            let answer = manager.decision(&operation_id, &proof, approve).await;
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
    Inactive { state: Phase },
    Unavailable,
}

#[derive(Serialize)]
pub struct ProfileStatus {
    profile: String,
    #[serde(flatten)]
    server: ServerStatus,
}

pub(crate) async fn probe(profile: &Profile) -> Result<ServerStatus> {
    let Some(mut stream) = platform::try_connect(profile).await? else {
        profile.ensure_idle()?;
        return Ok(ServerStatus::Inactive {
            state: Phase::initial(&profile.read_settings()?),
        });
    };
    request(&mut stream, profile, &OwnerCommand::Status).await?;
    Ok(ServerStatus::Active(receive(&mut stream).await?))
}

pub async fn status(name: Option<&str>) -> Result<Vec<ProfileStatus>> {
    use futures_util::{StreamExt, stream};

    let profiles = Profile::existing(name)?;
    let mut results = stream::iter(profiles)
        .map(|profile| async move {
            let server = timeout(Duration::from_secs(2), probe(&profile))
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or(ServerStatus::Unavailable);
            ProfileStatus {
                profile: profile.name,
                server,
            }
        })
        .buffered(8);
    let mut statuses = Vec::new();
    while let Some(status) = results.next().await {
        statuses.push(status);
    }
    Ok(statuses)
}

pub async fn stop(name: &str) -> Result<()> {
    let Some(profile) = Profile::existing(Some(name))?.pop() else {
        return Ok(());
    };
    timeout(Duration::from_secs(15), async {
        let Some(mut stream) = platform::try_connect(&profile).await? else {
            return profile.ensure_idle();
        };
        request(&mut stream, &profile, &OwnerCommand::Stop).await?;
        receive::<Result<()>>(&mut stream).await?
    })
    .await
    .map_err(|_| Failure::OwnerUnavailable)?
}

pub async fn serve(manager: Arc<Manager>) -> Result<StopReply> {
    let mut listener = platform::Listener::bind(&manager.profile)?;
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            client = listener.accept(), if tasks.len() < 8 => {
                let stream = client?;
                tasks.spawn(handle(stream, manager.clone()));
            }
            task = tasks.join_next(), if !tasks.is_empty() => {
                if let Some(Ok(Some(reply))) = task {
                    return Ok(reply);
                }
            }
        }
    }
}

pub(crate) async fn proposal_request<T: DeserializeOwned>(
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

pub async fn review(name: String) -> Result<()> {
    use serde_json::Value;
    use std::io::IsTerminal;
    if !std::io::stdin().is_terminal() || !std::io::stderr().is_terminal() {
        return Err(Failure::TerminalRequired);
    }
    let profile = Profile::open(name)?;
    let pending: Option<Value> = proposal_request(&profile, &OwnerCommand::Review).await?;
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
    eprintln!(
        "Review for profile {}. Treat the following data as untrusted.\n{safe}",
        profile.name
    );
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
    let result: Value = proposal_request(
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
