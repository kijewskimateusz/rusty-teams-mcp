use std::collections::HashMap;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use session::{
    App, BoxFuture, Diagnosis, Error, OpenedTab, Result, TabChannel, TabCommand, TabEvent,
    Transport, is_login_url,
};
use tokio::sync::{mpsc::UnboundedSender, watch};

const ENDPOINT_NAME: &str = "WebView2";
const READY_WAIT: Duration = Duration::from_secs(30);

pub(crate) enum UiRequest {
    Call {
        app: App,
        command: TabCommand,
    },
    Subscribe {
        app: App,
        sink: UnboundedSender<TabEvent>,
    },
    Wake {
        app: App,
    },
    Hold {
        app: App,
        held: bool,
    },
    Retry,
    Hide(tokio::sync::oneshot::Sender<()>),
    Shutdown,
}

#[derive(Debug, Clone, Default)]
pub struct HostState {
    pub ready: bool,
    pub failure: Option<String>,
    pub urls: HashMap<App, String>,
}

pub struct WebViewTransport {
    requests: mpsc::Sender<UiRequest>,
    waker: Arc<dyn Fn() + Send + Sync>,
    state: watch::Receiver<HostState>,
    ready_wait: Duration,
    runtime: Option<tokio::runtime::Handle>,
}

impl WebViewTransport {
    pub(crate) fn new(
        requests: mpsc::Sender<UiRequest>,
        waker: Arc<dyn Fn() + Send + Sync>,
        state: watch::Receiver<HostState>,
    ) -> Self {
        WebViewTransport {
            requests,
            waker,
            state,
            ready_wait: READY_WAIT,
            runtime: None,
        }
    }

    pub(crate) fn managed(mut self, runtime: tokio::runtime::Handle) -> Self {
        self.runtime = Some(runtime);
        self
    }

    pub async fn hide(&self) -> Result<()> {
        let (sender, received) = tokio::sync::oneshot::channel();
        self.send(UiRequest::Hide(sender))?;
        received
            .await
            .map_err(|_| no_browser("window closed".into()))
    }

    pub async fn shutdown(&self) -> Result<()> {
        let mut state = self.state.clone();
        if state.has_changed().is_err() {
            return Ok(());
        }
        self.send(UiRequest::Shutdown)?;
        tokio::time::timeout(Duration::from_secs(8), async {
            while state.changed().await.is_ok() {}
        })
        .await
        .map_err(|_| no_browser("WebView2 did not stop".into()))
    }

    fn send(&self, request: UiRequest) -> Result<()> {
        self.requests
            .send(request)
            .map_err(|_| no_browser("the webview thread stopped".into()))?;
        (self.waker)();
        Ok(())
    }
}

fn no_browser(reason: String) -> Error {
    Error::NoBrowser {
        endpoint: ENDPOINT_NAME.into(),
        reason,
    }
}

impl Transport for WebViewTransport {
    fn check(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            let mut state = self.state.clone();
            let settled = state.wait_for(|state| state.ready || state.failure.is_some());
            let state = tokio::time::timeout(self.ready_wait, settled)
                .await
                .map_err(|_| no_browser("WebView2 did not start in time".into()))?
                .map_err(|_| no_browser("the webview thread stopped".into()))?;
            match &state.failure {
                Some(reason) if !state.ready => {
                    let error = no_browser(reason.clone());
                    if self.runtime.is_none() {
                        let _ = self.send(UiRequest::Retry);
                    }
                    Err(error)
                }
                _ => Ok(()),
            }
        })
    }

    fn open(&self, app: App, with_events: bool) -> BoxFuture<'_, Result<Option<OpenedTab>>> {
        Box::pin(async move {
            if self.runtime.is_some() {
                if self.state.has_changed().is_err() || self.state.borrow().failure.is_some() {
                    return Err(no_browser("window closed".into()));
                }
                if !self
                    .state
                    .borrow()
                    .urls
                    .get(&app)
                    .is_some_and(|url| app.is_app_url(url))
                {
                    return Ok(None);
                }
            }
            if !self.state.borrow().ready {
                return Ok(None);
            }
            let channel = TabChannel::new(with_events);
            if let Some(sink) = channel.event_sink {
                self.send(UiRequest::Subscribe { app, sink })?;
            }
            let requests = self.requests.clone();
            let waker = self.waker.clone();
            let mut commands = channel.commands;
            let runtime = self
                .runtime
                .clone()
                .or_else(|| tokio::runtime::Handle::try_current().ok())
                .ok_or_else(|| no_browser("missing Tokio runtime".into()))?;
            runtime.spawn(async move {
                while let Some(command) = commands.recv().await {
                    if requests.send(UiRequest::Call { app, command }).is_err() {
                        break;
                    }
                    waker();
                }
            });
            Ok(Some((channel.control, channel.events)))
        })
    }

    fn wake(&self, app: App) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move { self.send(UiRequest::Wake { app }) })
    }

    fn hold(&self, app: App, held: bool) {
        let _ = self.send(UiRequest::Hold { app, held });
    }

    fn supports_cookie_storage(&self) -> bool {
        self.runtime.is_none()
    }

    fn diagnose(&self) -> BoxFuture<'_, Result<Diagnosis>> {
        Box::pin(async move {
            let state = self.state.borrow();
            Ok(Diagnosis {
                login_pending: state.urls.values().any(|url| is_login_url(url)),
                app_tab_open: state.ready,
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    struct FakeUi {
        transport: WebViewTransport,
        state: watch::Sender<HostState>,
        requests: mpsc::Receiver<UiRequest>,
    }

    fn fake_ui() -> FakeUi {
        let (sender, requests) = mpsc::channel();
        let (state, receiver) = watch::channel(HostState::default());
        FakeUi {
            transport: WebViewTransport::new(sender, Arc::new(|| {}), receiver),
            state,
            requests,
        }
    }

    fn ready(urls: &[(App, &str)]) -> HostState {
        HostState {
            ready: true,
            failure: None,
            urls: urls
                .iter()
                .map(|&(app, url)| (app, url.to_owned()))
                .collect(),
        }
    }

    #[tokio::test]
    async fn check_waits_for_the_webviews() {
        let ui = fake_ui();
        let state = ui.state.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            state.send_replace(ready(&[]));
        });
        ui.transport.check().await.unwrap();
    }

    #[tokio::test]
    async fn check_reports_a_start_failure_as_no_browser() {
        let ui = fake_ui();
        ui.state.send_replace(HostState {
            failure: Some("WebView2 runtime missing".into()),
            ..HostState::default()
        });
        let error = ui.transport.check().await.unwrap_err();
        assert!(matches!(error, Error::NoBrowser { .. }), "{error}");
        assert!(matches!(ui.requests.try_recv(), Ok(UiRequest::Retry)));
    }

    #[tokio::test]
    async fn managed_transport_uses_only_the_app_origin_and_leaves_retries_to_the_owner() {
        let mut ui = fake_ui();
        ui.transport = ui.transport.managed(tokio::runtime::Handle::current());
        assert!(!ui.transport.supports_cookie_storage());
        ui.state
            .send_replace(ready(&[(App::Teams, "https://login.microsoftonline.com/")]));
        assert!(
            ui.transport
                .open(App::Teams, false)
                .await
                .unwrap()
                .is_none()
        );
        ui.state
            .send_replace(ready(&[(App::Teams, App::Teams.start_url(false))]));
        assert!(
            ui.transport
                .open(App::Teams, false)
                .await
                .unwrap()
                .is_some()
        );
        ui.state.send_replace(HostState {
            failure: Some("window closed".into()),
            ..HostState::default()
        });
        assert!(ui.transport.check().await.is_err());
        assert!(ui.requests.try_recv().is_err());
    }

    #[tokio::test]
    async fn open_before_ready_has_no_tab() {
        let ui = fake_ui();
        assert!(
            ui.transport
                .open(App::Teams, false)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn calls_reach_the_ui_thread_and_answers_come_back() {
        let ui = fake_ui();
        ui.state.send_replace(ready(&[]));
        let (control, events) = ui.transport.open(App::Teams, false).await.unwrap().unwrap();
        assert!(events.is_none());
        let requests = ui.requests;
        let answer = tokio::task::spawn_blocking(move || match requests.recv().unwrap() {
            UiRequest::Call { app, command } => {
                assert_eq!(app, App::Teams);
                assert_eq!(command.method, "Page.reload");
                command.respond(Ok(json!({"done": true})));
            }
            _ => panic!("expected a call"),
        });
        let result: Value = control.call("Page.reload", json!({})).await.unwrap();
        answer.await.unwrap();
        assert_eq!(result, json!({"done": true}));
    }

    #[tokio::test]
    async fn open_with_events_subscribes_first() {
        let ui = fake_ui();
        ui.state.send_replace(ready(&[]));
        let (_control, events) = ui.transport.open(App::Teams, true).await.unwrap().unwrap();
        let mut events = events.unwrap();
        let UiRequest::Subscribe { app, sink } = ui.requests.recv().unwrap() else {
            panic!("expected a subscription");
        };
        assert_eq!(app, App::Teams);
        let event = TabEvent {
            method: "Runtime.bindingCalled".into(),
            params: json!({"name": "sink", "payload": "{}"}),
        };
        sink.send(event.clone()).unwrap();
        assert_eq!(events.recv().await, Some(event));
    }

    #[tokio::test]
    async fn diagnose_sees_a_login_page() {
        let ui = fake_ui();
        ui.state.send_replace(ready(&[(
            App::Teams,
            "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
        )]));
        let diagnosis = ui.transport.diagnose().await.unwrap();
        assert!(diagnosis.login_pending);
        assert!(diagnosis.app_tab_open);
    }
}
