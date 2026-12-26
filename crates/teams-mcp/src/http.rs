//! Loopback-only Streamable HTTP. A token rotation replaces the entire MCP
//! service, including its session table, while retaining the listening socket.
mod settings;

use std::convert::Infallible;
use std::net::Ipv4Addr;
use std::num::NonZeroU16;
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Full, combinators::BoxBody};
use hyper::body::{Bytes, Incoming};
use hyper::{
    Method, Request, Response, StatusCode, header, server::conn::http1, service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use subtle::ConstantTimeEq;
use tokio::{net::TcpListener, sync::watch, task::JoinSet};
use tokio_util::sync::CancellationToken;

use crate::error::{Failure, Result};
use crate::{Manager, Profile, tools::LiveTools};
use settings::Settings;
pub(crate) use settings::{Snapshot, disable_startup, http_token, reset, snapshot};

const MAX_BODY_BYTES: usize = 24 * 1024 * 1024;

#[derive(Clone)]
pub(crate) struct Control {
    pub port: NonZeroU16,
    secret: watch::Sender<(String, CancellationToken)>,
}

impl Control {
    pub fn token(&self, profile: &Profile, regenerate: bool) -> Result<String> {
        let mut settings = Settings::load(profile)?.ok_or(Failure::ProfileUnavailable)?;
        if settings.port != self.port || settings.token != self.secret.borrow().0 {
            return Err(Failure::ProfileUnavailable);
        }
        if !regenerate {
            return Ok(settings.token);
        }
        settings.token = Settings::generate(self.port)?.token;
        settings.save(profile)?;
        let token = settings.token;
        let (_, previous) = self
            .secret
            .send_replace((token.clone(), CancellationToken::new()));
        previous.cancel();
        Ok(token)
    }
}

pub(crate) struct Server {
    pub control: Control,
    listener: TcpListener,
}

impl Server {
    pub fn bind(profile: &Profile, port: NonZeroU16) -> Result<Self> {
        let saved = Settings::load(profile)?;
        let old_port = saved.as_ref().map(|s| s.port);
        let listener =
            std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port.get())).map_err(|error| {
                match error.kind() {
                    std::io::ErrorKind::AddrInUse => Failure::HttpPortInUse,
                    _ => Failure::HttpUnavailable,
                }
            })?;
        listener.set_nonblocking(true)?;
        let listener = TcpListener::from_std(listener)?;
        let mut settings = match saved {
            Some(settings) => Settings { port, ..settings },
            None => Settings::generate(port)?,
        };
        if old_port != Some(port) || !settings.start_on_launch {
            settings.start_on_launch = true;
            settings.save(profile)?;
        }
        let control = Control {
            port,
            secret: watch::Sender::new((settings.token, CancellationToken::new())),
        };
        Ok(Self { listener, control })
    }

    pub async fn serve(self, manager: Arc<Manager>) -> Result<()> {
        let mut secret = self.control.secret.subscribe();
        loop {
            let (token, cancel) = secret.borrow_and_update().clone();
            tokio::select! {
                biased;
                _ = secret.changed() => continue,
                result = self.serve_clients(manager.clone(), token, cancel) => return result,
            }
        }
    }

    async fn serve_clients(
        &self,
        manager: Arc<Manager>,
        token: String,
        cancel: CancellationToken,
    ) -> Result<()> {
        let port = self.control.port;
        let mut hosts = vec![format!("127.0.0.1:{port}"), format!("localhost:{port}")];
        if port.get() == 80 {
            hosts.extend(["127.0.0.1".to_owned(), "localhost".to_owned()]);
        }
        let origins: Vec<_> = hosts.iter().map(|h| format!("http://{h}")).collect();
        let _disconnect = cancel.clone().drop_guard();
        let config = StreamableHttpServerConfig::default()
            .with_allowed_hosts(hosts.clone())
            .with_allowed_origins(origins.clone())
            .with_max_request_body_bytes(MAX_BODY_BYTES)
            .with_cancellation_token(cancel.clone());
        let sessions = Arc::new(LocalSessionManager::default());
        let service = Arc::new(Endpoint {
            sessions: sessions.clone(),
            closed: watch::Sender::new(()),
            token,
            cancel: cancel.clone(),
            hosts,
            origins,
            mcp: StreamableHttpService::new(
                move || Ok(LiveTools::new(manager.clone(), cancel.child_token())),
                sessions,
                config,
            ),
        });
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                client = self.listener.accept(), if connections.len() < 64 => {
                    let (stream, _) = client?;
                    let endpoint = service.clone();
                    connections.spawn(async move {
                        let handler = service_fn(move |request| {
                            let endpoint = endpoint.clone();
                            async move { Ok::<_, Infallible>(endpoint.handle(request).await) }
                        });
                        let _ = http1::Builder::new()
                            .timer(TokioTimer::new())
                            .header_read_timeout(Duration::from_secs(10))
                            .serve_connection(TokioIo::new(stream), handler).await;
                    });
                }
                _ = connections.join_next(), if !connections.is_empty() => {}
            }
        }
    }
}

// An rmcp handler can outlive the session while it waits for Teams. Signal
// successful DELETEs and consult rmcp's own table, including for a DELETE
// racing with initialization. Dropping an individual SSE stream is resumable.
#[derive(Clone)]
struct SessionClosures {
    sessions: std::sync::Weak<LocalSessionManager>,
    changes: watch::Receiver<()>,
}

pub(crate) async fn session_closed(context: &rmcp::service::NotificationContext<rmcp::RoleServer>) {
    let parts = context.extensions.get::<hyper::http::request::Parts>();
    let Some((session_id, mut closures)) = parts.and_then(|parts| {
        let session_id = parts.headers.get("mcp-session-id")?.to_str().ok()?;
        Some((
            session_id,
            parts.extensions.get::<SessionClosures>()?.clone(),
        ))
    }) else {
        return std::future::pending().await;
    };
    loop {
        let Some(sessions) = closures.sessions.upgrade() else {
            return;
        };
        if !sessions.sessions.read().await.contains_key(session_id) {
            return;
        }
        drop(sessions);
        if closures.changes.changed().await.is_err() {
            return;
        }
    }
}

struct Endpoint {
    sessions: Arc<LocalSessionManager>,
    closed: watch::Sender<()>,
    token: String,
    cancel: CancellationToken,
    hosts: Vec<String>,
    origins: Vec<String>,
    mcp: StreamableHttpService<LiveTools, LocalSessionManager>,
}

type Reply = Response<BoxBody<Bytes, Infallible>>;

fn reply(status: StatusCode, body: &'static str) -> Reply {
    let mut response = Response::new(Full::new(Bytes::from_static(body.as_bytes())).boxed());
    *response.status_mut() = status;
    response
}

impl Endpoint {
    async fn handle(&self, mut request: Request<Incoming>) -> Reply {
        let headers = request.headers();
        let mut hosts = headers.get_all(header::HOST).iter();
        let mut origins = headers.get_all(header::ORIGIN).iter();
        if !hosts
            .next()
            .is_some_and(|v| self.hosts.iter().any(|h| v == h.as_str()))
            || hosts.next().is_some()
            || origins
                .next()
                .is_some_and(|v| !self.origins.iter().any(|o| v == o.as_str()))
            || origins.next().is_some()
        {
            return reply(StatusCode::FORBIDDEN, "");
        }
        match request.uri().path_and_query().map(|v| v.as_str()) {
            Some("/healthz") if request.method() == Method::GET => {
                return reply(StatusCode::OK, "ok");
            }
            Some("/mcp") => {}
            _ => return reply(StatusCode::NOT_FOUND, ""),
        }
        let mut auth = headers.get_all(header::AUTHORIZATION).iter();
        let valid = auth
            .next()
            .and_then(|v| v.as_bytes().strip_prefix(b"Bearer "))
            .is_some_and(|v| bool::from(v.ct_eq(self.token.as_bytes())));
        if !valid || auth.next().is_some() || self.cancel.is_cancelled() {
            let mut denied = reply(StatusCode::UNAUTHORIZED, "");
            denied.headers_mut().insert(
                header::WWW_AUTHENTICATE,
                header::HeaderValue::from_static("Bearer"),
            );
            return denied;
        }
        // rmcp makes HTTP request parts available to tool handlers.
        request.headers_mut().remove(header::AUTHORIZATION);
        let deleting = request.method() == Method::DELETE;
        request.extensions_mut().insert(SessionClosures {
            sessions: Arc::downgrade(&self.sessions),
            changes: self.closed.subscribe(),
        });
        let mut response = self.mcp.handle(request).await;
        if deleting && response.status().is_success() {
            self.closed.send_replace(());
        }
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("no-store"),
        );
        response
    }
}
