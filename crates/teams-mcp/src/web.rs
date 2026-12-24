use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use browser::WorkSignIn;
use session::{App, BoxFuture, Session, SessionConfig, Transport};
use tokio::time::{Instant, sleep, timeout};

use crate::error::{Failure, Result};
use crate::profile::BrowserChoice;

pub trait Host: Transport {
    fn hide(&self) -> BoxFuture<'_, Result<()>>;
    fn idle(&self, _idle: bool) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { Ok(()) })
    }
    fn stop(&self) -> BoxFuture<'_, Result<()>>;
}

pub type Launch = dyn Fn(BrowserChoice, &Path, bool) -> Result<Arc<dyn Host>> + Send + Sync;

pub fn launch(choice: BrowserChoice, directory: &Path, visible: bool) -> Result<Arc<dyn Host>> {
    use browser::ChromiumBrowser;
    let program = match choice {
        BrowserChoice::Chrome => ChromiumBrowser::Chrome,
        BrowserChoice::Chromium => ChromiumBrowser::Chromium,
        BrowserChoice::Edge => ChromiumBrowser::Edge,
        BrowserChoice::Brave => ChromiumBrowser::Brave,
    }
    .program()
    .ok_or(Failure::BrowserUnavailable)?;
    if crate::profile::browser_busy(directory) {
        return Err(Failure::BrowserInUse);
    }
    let browser = browser::IsolatedChromium::launch(&program, directory, visible)
        .map_err(|_| Failure::BrowserUnavailable)?;
    Ok(Arc::new(browser))
}

impl Host for browser::IsolatedChromium {
    fn hide(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async {
            self.minimize()
                .await
                .map_err(|_| Failure::BrowserUnsupported)
        })
    }

    fn idle(&self, idle: bool) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move { self.set_idle(idle).await.map_err(Into::into) })
    }

    fn stop(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { self.stop().await.map_err(|_| Failure::BrowserInUse) })
    }
}

pub async fn connect(host: Arc<dyn Host>, visible: bool) -> Result<Session> {
    let budget = if visible {
        Duration::from_secs(300)
    } else {
        Duration::from_secs(45)
    };
    let ready = timeout(budget, wait_for_teams(host.as_ref(), visible)).await;
    match ready {
        Ok(result) => result?,
        Err(_) if visible => return Err(Failure::LoginTimeout),
        Err(_) => return Err(Failure::RequestTimeout),
    }
    let config = SessionConfig {
        native_http: false,
        apps: &[App::Teams],
        max_throttle_retries: 1,
        max_retry_wait: Duration::from_secs(3),
        token_wait: Duration::from_secs(15),
        evaluate_timeout: Duration::from_secs(30),
        ..Default::default()
    };
    Session::with_transport(host, config)
        .await
        .map_err(Into::into)
}

async fn wait_for_teams(host: &dyn Host, visible: bool) -> Result<()> {
    host.check().await?;
    let mut sign_in = WorkSignIn::default();
    let mut login_page = None;
    loop {
        let current = match host.open(App::Teams, false).await {
            Err(session::Error::NoAppTab) if visible && host.diagnose().await?.login_pending => {
                None
            }
            other => other?,
        };
        if let Some((tab, _)) = current {
            login_page = None;
            let ready = match sign_in.ready(&tab).await {
                Err(error @ (session::Error::NoBrowser { .. } | session::Error::NoAppTab)) => {
                    return Err(error.into());
                }
                result => result.unwrap_or(false),
            };
            if !visible && sign_in.requires_login() {
                return Err(Failure::LoginRequired);
            }
            if ready {
                return Ok(());
            }
        } else if !visible {
            if host.diagnose().await?.login_pending {
                // A silent SSO redirect can briefly visit the sign-in page.
                if login_page.get_or_insert_with(Instant::now).elapsed() > Duration::from_secs(8) {
                    return Err(Failure::LoginRequired);
                }
            } else {
                login_page = None;
            }
        }
        sleep(Duration::from_millis(500)).await;
    }
}
