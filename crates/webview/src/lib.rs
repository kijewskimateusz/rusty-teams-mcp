#[cfg(any(windows, test))]
mod cdp_failure;
#[cfg(windows)]
mod fanout;
#[cfg(windows)]
mod host;
#[cfg(any(windows, test))]
mod park;
#[cfg(any(windows, test))]
mod sleep;
#[cfg(windows)]
mod transport;

#[cfg(windows)]
pub use host::{HostConfig, start, start_managed};
#[cfg(windows)]
pub use transport::{HostState, WebViewTransport};

#[cfg(windows)]
pub(crate) const FORWARDED_EVENTS: [&str; 2] = ["Runtime.bindingCalled", "Page.frameNavigated"];

#[cfg(windows)]
// A hidden window counts as occluded, so Chromium would otherwise throttle the Trouter keep-alive timers.
pub(crate) const BROWSER_ARGUMENTS: &str = concat!(
    "--disable-features=Translate,MediaRouter,OptimizationHints ",
    "--disable-background-networking --disable-component-update --disable-default-apps ",
    "--disable-breakpad --disable-client-side-phishing-detection --disable-gpu ",
    "--disable-background-timer-throttling --disable-renderer-backgrounding --disable-backgrounding-occluded-windows",
);
