//! A menu launch waits for one stdio client. Keep MCP bytes separate from
//! owner commands, even after the client disconnects.
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt, copy};
use tokio::net::UnixStream;
use tokio::time::timeout;

use super::platform::{self, Endpoint, Listener};
use crate::error::{Failure, Result};
use crate::manager::Manager;
use crate::profile::{DirectoryKey, Profile};
use crate::tools::LiveTools;

const HANDSHAKE: Duration = Duration::from_secs(3);

async fn accept(profile: &Profile) -> Result<UnixStream> {
    let mut listener = Listener::bind(profile, Endpoint::Stdio)?;
    let expected = profile.key()?;
    // The menu keeps stdin open and waits for this signal on its private stderr pipe.
    eprintln!("ready");
    loop {
        let mut stream = listener.accept().await?;
        if let Ok(Ok(key)) = timeout(HANDSHAKE, super::receive::<DirectoryKey>(&mut stream)).await
            && key == expected
            && stream.write_u8(1).await.is_ok()
        {
            return Ok(stream);
        }
    }
}

pub(crate) async fn serve(manager: Arc<Manager>) -> Result<()> {
    let mut parent = tokio::io::stdin();
    let stream = tokio::select! {
        stream = accept(&manager.profile) => stream?,
        _ = parent.read_u8() => return Ok(()),
    };
    // The listener has been dropped. The client now owns the session lifetime.
    let (input, output) = stream.into_split();
    LiveTools::run(manager, input, output)
        .await
        .map_err(|_| Failure::ProtocolError)
}

async fn connect(profile: &Profile) -> Result<UnixStream> {
    let mut stream = platform::try_connect(profile, Endpoint::Stdio)
        .await?
        .ok_or(Failure::ProfileInUse)?;
    super::send(&mut stream, &profile.key()?).await?;
    if stream.read_u8().await? != 1 {
        return Err(Failure::ProfileInUse);
    }
    Ok(stream)
}

pub(crate) async fn attach(profile: &Profile) -> Result<()> {
    let Ok(Ok(stream)) = timeout(HANDSHAKE, connect(profile)).await else {
        return Err(Failure::ProfileInUse);
    };
    let (mut input, mut output) = rmcp::transport::stdio();
    let (mut reader, mut writer) = stream.into_split();
    let requests = async {
        copy(&mut input, &mut writer).await?;
        writer.shutdown().await
    };
    let replies = copy(&mut reader, &mut output);
    tokio::pin!(replies);
    tokio::select! {
        // Drain the final replies after stdin closes. An owner stop must also
        // close stdout immediately when the client still holds stdin open.
        result = requests => {
            result?;
            replies.await?;
        }
        result = &mut replies => { result?; }
    }
    Ok(())
}
