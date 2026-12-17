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
use tokio::{io::AsyncReadExt, net::TcpListener, sync::watch, task::JoinSet};
use tokio_util::sync::CancellationToken;

use crate::error::{Failure, Result};
use crate::{Manager, Profile, tools::LiveTools};
pub use settings::http_token;
pub(crate) use settings::saved_port;
use settings::{DEFAULT_PORT, Settings};

#[derive(Clone)]
pub(crate) struct Control {
    pub port: NonZeroU16,
    secret: watch::Sender<(String, CancellationToken)>,
}

impl Control {
    pub fn regenerate(&self, manager: &Manager) -> Result<()> {
        let settings = Settings::generate(self.port)?;
        settings.save(&manager.profile)?;
        let (_, previous) = self
            .secret
            .send_replace((settings.token, CancellationToken::new()));
        // Invalidate pending work before acknowledging the change to the owner.
        previous.cancel();
        manager.disconnect_clients();
        Ok(())
    }
}

pub(crate) struct Server {
    pub control: Control,
    listener: TcpListener,
}

impl Server {
    pub async fn bind(profile: &Profile, port: Option<NonZeroU16>) -> Result<Self> {
        let saved = Settings::load(profile)?;
        let old_port = saved.as_ref().map(|s| s.port);
        let port = port.or(old_port).unwrap_or(DEFAULT_PORT);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port.get()))
            .await
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::AddrInUse => Failure::HttpPortInUse,
                _ => Failure::HttpUnavailable,
            })?;
        let settings = match saved {
            Some(settings) => Settings { port, ..settings },
            None => Settings::generate(port)?,
        };
        if old_port != Some(port) {
            settings.save(profile)?;
        }
        let control = Control {
            port,
            secret: watch::Sender::new((settings.token, CancellationToken::new())),
        };
        Ok(Self { listener, control })
    }

    pub async fn serve(self, manager: Arc<Manager>, menu: bool) -> Result<()> {
        let mut secret = self.control.secret.subscribe();
        let mut parent = tokio::io::stdin();
        if menu {
            eprintln!("ready");
        } else {
            eprintln!(
                "Teams MCP listening at http://127.0.0.1:{}/mcp",
                self.control.port
            );
        }
        loop {
            let (token, cancel) = secret.borrow_and_update().clone();
            tokio::select! {
                biased;
                _ = secret.changed() => continue,
                _ = parent.read_u8(), if menu => return Ok(()),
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
            .with_max_request_body_bytes(mcp::MAX_BODY_BYTES)
            .with_cancellation_token(cancel.clone());
        let service = Arc::new(Endpoint {
            token,
            cancel: cancel.clone(),
            hosts,
            origins,
            mcp: StreamableHttpService::new(
                move || Ok(LiveTools::new(manager.clone(), cancel.child_token())),
                Default::default(),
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

struct Endpoint {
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
        let mut response = self.mcp.handle(request).await;
        response.headers_mut().insert(
            header::CACHE_CONTROL,
            header::HeaderValue::from_static("no-store"),
        );
        response
    }
}
