use std::future::ready;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use futures_util::StreamExt;
use rmcp::ServiceExt;
use rmcp::service::{QuitReason, ServerInitializeError};
use rmcp::transport::async_rw::JsonRpcMessageCodec;
use tokio_util::codec::{FramedRead, FramedWrite};
use tokio_util::sync::CancellationToken;

use crate::policy::DemoPolicy;
use crate::tools::TeamsTools;
use crate::{Access, MAX_BODY_BYTES, TeamsSource};

#[derive(Debug, thiserror::Error)]
pub enum StdioError {
    #[error("MCP initialization failed")]
    Initialize(#[source] Box<ServerInitializeError>),
    #[error("invalid or oversized MCP input")]
    Input,
    #[error("MCP service stopped unexpectedly")]
    Task(#[from] tokio::task::JoinError),
}

/// Serve a single read-only demo session until the client closes stdin.
pub async fn serve_stdio(
    source: Arc<dyn TeamsSource>,
    chats: Access,
    channels: Access,
) -> Result<(), StdioError> {
    let policy = DemoPolicy { chats, channels };
    let (stdin, stdout) = rmcp::transport::stdio();
    serve_io_handler(
        TeamsTools::demo(policy, source),
        stdin,
        stdout,
        CancellationToken::new(),
    )
    .await
}

/// Run a single MCP handler over bounded, newline-delimited stdin and stdout.
pub async fn serve_io_handler(
    tools: impl rmcp::ServerHandler + 'static,
    stdin: impl tokio::io::AsyncRead + Send + Unpin + 'static,
    stdout: impl tokio::io::AsyncWrite + Send + Unpin + 'static,
    eof: CancellationToken,
) -> Result<(), StdioError> {
    // The default AsyncRead transport buffers an entire line without a size limit.
    // rmcp's stream adapter treats a terminated stream as EOF. Keep framing
    // errors distinct without including the original request in diagnostics.
    let invalid_input = Arc::new(AtomicBool::new(false));
    let input = FramedRead::new(
        stdin,
        JsonRpcMessageCodec::new_with_max_length(MAX_BODY_BYTES),
    )
    .scan(invalid_input.clone(), |invalid, frame| {
        if frame.is_err() {
            invalid.store(true, Ordering::Relaxed);
        }
        ready(frame.ok())
    })
    // rmcp drains outstanding requests on EOF. Release long waits before
    // that drain, while allowing completed replies to reach stdout.
    .chain(futures_util::stream::poll_fn(move |_| {
        eof.cancel();
        std::task::Poll::Ready(None)
    }));
    let output = FramedWrite::new(stdout, JsonRpcMessageCodec::new());
    match tools.serve((output, input)).await {
        Ok(service) => {
            if let QuitReason::JoinError(error) = service.waiting().await? {
                return Err(error.into());
            }
        }
        Err(ServerInitializeError::ConnectionClosed(_)) => {}
        Err(error) => return Err(StdioError::Initialize(Box::new(error))),
    }
    if invalid_input.load(Ordering::Relaxed) {
        return Err(StdioError::Input);
    }
    Ok(())
}
