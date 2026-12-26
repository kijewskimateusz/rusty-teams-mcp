//! A single child process and a private DevTools pipe. No listening socket,
//! reconnection to other browsers, cookie changes or background watchdog.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::Path;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use session::{App, BoxFuture, Diagnosis, Error, OpenedTab, Result, TabChannel, Transport};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::process::{Child, Command};
use tokio::sync::Mutex;
use tokio::time::timeout;

const MAX_REPLY: u64 = 32 * 1024 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(35);
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(300);

fn closed() -> Error {
    Error::NoBrowser {
        endpoint: "managed browser".into(),
        reason: "closed".into(),
    }
}

fn protocol() -> Error {
    Error::Cdp("browser operation unavailable".into())
}

struct Connection {
    stream: BufReader<UnixStream>,
    next_id: u64,
    timeout: Duration,
}

impl Connection {
    async fn exchange(
        &mut self,
        method: &str,
        params: Value,
        session: Option<&str>,
    ) -> Result<Value> {
        self.next_id += 1;
        let mut call = json!({"method": method, "params": params, "id": self.next_id});
        if let Some(session) = session {
            call["sessionId"] = json!(session);
        }
        let mut bytes = serde_json::to_vec(&call).map_err(|_| protocol())?;
        bytes.push(0);
        self.stream
            .get_mut()
            .write_all(&bytes)
            .await
            .map_err(|_| closed())?;
        loop {
            bytes.clear();
            (&mut self.stream)
                .take(MAX_REPLY)
                .read_until(0, &mut bytes)
                .await
                .map_err(|_| closed())?;
            if bytes.pop() != Some(0) {
                return Err(closed());
            }
            let mut answer: Value = serde_json::from_slice(&bytes).map_err(|_| protocol())?;
            if answer["id"].as_u64() == Some(self.next_id) {
                return Ok(answer["result"].take());
            }
        }
    }
}

#[derive(Clone)]
struct Pipe(Arc<Mutex<Option<Connection>>>);

impl Pipe {
    fn new(stream: UnixStream, visible: bool) -> Self {
        // A system authentication dialog can block the browser's reply.
        // Do not discard a partially read frame during interactive sign-in.
        Self(Arc::new(Mutex::new(Some(Connection {
            stream: BufReader::new(stream),
            next_id: 0,
            timeout: if visible {
                SIGN_IN_TIMEOUT
            } else {
                REQUEST_TIMEOUT
            },
        }))))
    }

    async fn signed_in(&self) -> Result<()> {
        let mut slot = self.0.lock().await;
        slot.as_mut().ok_or_else(closed)?.timeout = REQUEST_TIMEOUT;
        Ok(())
    }

    async fn call(
        &self,
        method: &'static str,
        params: Value,
        session: Option<&str>,
    ) -> Result<Value> {
        // Waiting callers can be cancelled. Once admitted, finish this frame
        // before letting the next user of the retained tab touch the pipe.
        let mut slot = self.0.clone().lock_owned().await;
        let mut connection = slot.take().ok_or_else(closed)?;
        let session = session.map(str::to_owned);
        tokio::spawn(async move {
            let answer = timeout(
                connection.timeout,
                connection.exchange(method, params, session.as_deref()),
            )
            .await
            .map_err(|_| closed())??;
            *slot = Some(connection);
            if answer.is_null() {
                Err(protocol())
            } else {
                Ok(answer)
            }
        })
        .await
        .map_err(|_| closed())?
    }
}

struct Attachment {
    target: String,
    session: String,
    proxied: bool,
}

pub struct IsolatedChromium {
    child: Mutex<Child>,
    pipe: Pipe,
    attached: Mutex<Option<Attachment>>,
}

fn browser_command(program: &Path, directory: &Path, visible: bool, start: &str) -> Command {
    let mut command = Command::new(program);
    let mut profile = std::ffi::OsString::from("--user-data-dir=");
    profile.push(directory);
    command.arg(profile).args([
        "--remote-debugging-pipe",
        "--no-first-run",
        "--no-default-browser-check",
    ]);
    if cfg!(target_os = "macos")
        && program.ends_with("Google Chrome.app/Contents/MacOS/Google Chrome")
    {
        // Chrome's optional update clone hard-links its executable. macOS
        // attributes that App Management request to the launching app.
        command.arg("--disable-features=MacAppCodeSignClone");
    }
    if !visible {
        command.arg("--headless=new");
    }
    command.arg(start);
    command
}

impl IsolatedChromium {
    pub fn launch(program: &Path, directory: &Path, visible: bool) -> io::Result<Self> {
        Self::spawn(program, directory, visible, App::Teams.start_url(false))
    }

    fn spawn(program: &Path, directory: &Path, visible: bool, start: &str) -> io::Result<Self> {
        if !program.is_absolute() || !directory.is_absolute() || !directory.is_dir() {
            return Err(io::Error::from(io::ErrorKind::InvalidInput));
        }
        let (parent, child) = UnixStream::pair()?;
        // Chromium reads its end synchronously. Tokio creates both ends nonblocking.
        let child = child.into_std()?;
        child.set_nonblocking(false)?;
        // Reserve a source above Chromium's input/output fds, including when
        // the parent happens to have 3 or 4 free.
        // SAFETY: child is live and fcntl returns a new descriptor on success.
        let descriptor = unsafe { libc::fcntl(child.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 5) };
        if descriptor < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the duplicated descriptor belongs exclusively to this command.
        let socket = unsafe { OwnedFd::from_raw_fd(descriptor) };
        let mut command = browser_command(program, directory, visible, start);
        command
            .kill_on_drop(true)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // SAFETY: after fork only dup2 and errno access are used. The original
        // descriptor is close-on-exec. Neither fd is shared with the MCP client.
        unsafe {
            command.pre_exec(move || {
                if libc::dup2(socket.as_raw_fd(), 3) < 0 || libc::dup2(socket.as_raw_fd(), 4) < 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let child = command.spawn()?;
        Ok(Self {
            child: Mutex::new(child),
            pipe: Pipe::new(parent, visible),
            attached: Mutex::new(None),
        })
    }

    async fn pages(&self) -> Result<Vec<Value>> {
        let reply = self.pipe.call("Target.getTargets", json!({}), None).await?;
        Ok(reply["targetInfos"]
            .as_array()
            .ok_or_else(protocol)?
            .iter()
            .filter(|target| target["type"] == "page")
            .cloned()
            .collect())
    }

    async fn attach(&self) -> Result<Option<String>> {
        let pages = self.pages().await?;
        let mut teams = pages.iter().filter(|target| {
            target["url"]
                .as_str()
                .is_some_and(|url| App::Teams.is_app_url(url))
        });
        let Some(page) = teams.next() else {
            return Ok(None);
        };
        if teams.next().is_some() {
            return Err(protocol());
        }
        let target = page["targetId"].as_str().ok_or_else(protocol)?;
        let mut slot = self.attached.lock().await;
        if let Some(tab) = slot.as_ref().filter(|tab| tab.target == target) {
            return Ok(Some(tab.session.clone()));
        }
        let answer = self
            .pipe
            .call(
                "Target.attachToTarget",
                json!({"targetId":target,"flatten":true}),
                None,
            )
            .await?;
        let session = answer["sessionId"]
            .as_str()
            .ok_or_else(protocol)?
            .to_owned();
        *slot = Some(Attachment {
            target: target.to_owned(),
            session: session.clone(),
            proxied: session::is_mcas_url(page["url"].as_str().unwrap_or_default()),
        });
        Ok(Some(session))
    }

    /// Keep a session-only login alive in this same process.
    pub async fn minimize(&self) -> Result<()> {
        self.pipe.signed_in().await?;
        let guard = self.attached.lock().await;
        let tab = guard.as_ref().ok_or(Error::NoAppTab)?;
        let window = self
            .pipe
            .call(
                "Browser.getWindowForTarget",
                json!({"targetId":tab.target}),
                None,
            )
            .await?;
        let id = window["windowId"].as_i64().ok_or_else(protocol)?;
        self.pipe
            .call(
                "Browser.setWindowBounds",
                json!({"windowId":id,"bounds":{"windowState":"minimized"}}),
                None,
            )
            .await?;
        Ok(())
    }

    pub async fn set_idle(&self, idle: bool) -> Result<()> {
        let guard = self.attached.lock().await;
        if let Some(tab) = guard.as_ref().filter(|tab| !tab.proxied) {
            let state = if idle { "frozen" } else { "active" };
            self.pipe
                .call(
                    "Page.setWebLifecycleState",
                    json!({"state":state}),
                    Some(&tab.session),
                )
                .await?;
        }
        Ok(())
    }

    pub async fn stop(&self) -> io::Result<()> {
        let mut child = self.child.lock().await;
        if child.try_wait()?.is_some() {
            return Ok(());
        }
        let _ = timeout(
            Duration::from_secs(2),
            self.pipe.call("Browser.close", json!({}), None),
        )
        .await;
        match timeout(Duration::from_secs(5), child.wait()).await {
            Ok(result) => result.map(drop),
            Err(_) => child.kill().await,
        }
    }
}

impl Transport for IsolatedChromium {
    fn check(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move { self.pages().await.map(drop) })
    }

    fn diagnose(&self) -> BoxFuture<'_, Result<Diagnosis>> {
        Box::pin(async move {
            let pages = self.pages().await?;
            let urls = || pages.iter().filter_map(|p| p["url"].as_str());
            Ok(Diagnosis {
                login_pending: urls().any(session::is_login_url),
                app_tab_open: urls().any(|url| App::Teams.is_app_url(url)),
            })
        })
    }

    fn open(&self, app: App, with_events: bool) -> BoxFuture<'_, Result<Option<OpenedTab>>> {
        Box::pin(async move {
            if app != App::Teams || with_events {
                return Ok(None);
            }
            let Some(id) = self.attach().await? else {
                return Ok(None);
            };
            let mut channel = TabChannel::new(false);
            let pipe = self.pipe.clone();
            tokio::spawn(async move {
                while let Some(command) = channel.commands.recv().await {
                    if command.method != "Runtime.evaluate" {
                        command.respond(Err(protocol()));
                        continue;
                    }
                    // Navigation can race the earlier target check. Do not run
                    // even the readiness probe on a login page or other origin.
                    let mut params = command.params.clone();
                    let expression = params["expression"].as_str().unwrap_or("null");
                    params["expression"] = json!(App::Teams.guarded_expression(expression));
                    command.respond(pipe.call("Runtime.evaluate", params, Some(&id)).await);
                }
            });
            Ok(Some((channel.control, None)))
        })
    }

    fn wake(&self, app: App) -> BoxFuture<'_, Result<()>> {
        Box::pin(async move {
            if app == App::Teams
                && let Some(id) = self.attach().await?
            {
                self.pipe.call("Page.reload", json!({}), Some(&id)).await?;
            }
            Ok(())
        })
    }

    fn supports_cookie_storage(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "macos")]
    fn only_managed_chrome_skips_the_app_clone_in_both_launch_modes() {
        for name in [
            "Google Chrome",
            "Chromium",
            "Microsoft Edge",
            "Brave Browser",
        ] {
            let program =
                Path::new("/Applications").join(format!("{name}.app/Contents/MacOS/{name}"));
            for visible in [true, false] {
                let command = browser_command(
                    &program,
                    Path::new("/tmp/test profile"),
                    visible,
                    "about:blank",
                );
                let args: Vec<_> = command
                    .as_std()
                    .get_args()
                    .map(|arg| arg.to_str().unwrap())
                    .collect();
                assert_eq!(
                    args.contains(&"--disable-features=MacAppCodeSignClone"),
                    name == "Google Chrome"
                );
                assert_eq!(args.contains(&"--headless=new"), !visible);
                assert!(args.contains(&"--user-data-dir=/tmp/test profile"));
                assert!(args.contains(&"--remote-debugging-pipe"));
                assert!(
                    !args
                        .iter()
                        .any(|arg| arg.starts_with("--remote-debugging-port"))
                );
                assert_eq!(args.last(), Some(&"about:blank"));
            }
        }
    }

    #[tokio::test]
    async fn cancelling_a_caller_does_not_interrupt_the_next_browser_frame() {
        let (parent, child) = UnixStream::pair().unwrap();
        let pipe = Pipe::new(parent, false);
        let mut browser = BufReader::new(child);
        let first = tokio::spawn({
            let pipe = pipe.clone();
            async move {
                pipe.call(
                    "Page.setWebLifecycleState",
                    json!({"state":"frozen"}),
                    Some("tab"),
                )
                .await
            }
        });
        let mut bytes = Vec::new();
        browser.read_until(0, &mut bytes).await.unwrap();
        first.abort();
        assert!(first.await.unwrap_err().is_cancelled());
        browser
            .get_mut()
            .write_all(b"{\"id\":1,\"result\":{}}\0")
            .await
            .unwrap();
        let respond = async {
            bytes.clear();
            browser.read_until(0, &mut bytes).await.unwrap();
            assert_eq!(
                serde_json::from_slice::<Value>(&bytes[..bytes.len() - 1]).unwrap()["id"],
                2
            );
            browser
                .get_mut()
                .write_all(b"{\"id\":2,\"result\":{\"ok\":true}}\0")
                .await
                .unwrap();
        };
        let (answer, ()) = tokio::join!(pipe.call("Target.getTargets", json!({}), None), respond);
        assert_eq!(answer.unwrap(), json!({"ok":true}));
    }

    #[tokio::test]
    async fn interactive_prompt_can_outlast_a_normal_request_then_restores_the_deadline() {
        let (parent, child) = UnixStream::pair().unwrap();
        let pipe = Pipe::new(parent, true);
        let mut browser = BufReader::new(child);
        let first = tokio::spawn({
            let pipe = pipe.clone();
            async move { pipe.call("Target.getTargets", json!({}), None).await }
        });
        let mut bytes = Vec::new();
        browser.read_until(0, &mut bytes).await.unwrap();
        // Let real socket I/O run with the clock moving. Otherwise Tokio
        // can jump to the next deadline before the OS delivers the frame.
        tokio::time::pause();
        tokio::time::advance(REQUEST_TIMEOUT + Duration::from_secs(1)).await;
        tokio::time::resume();
        assert!(!first.is_finished());
        browser
            .get_mut()
            .write_all(b"{\"id\":1,\"result\":{}}\0")
            .await
            .unwrap();
        assert_eq!(first.await.unwrap().unwrap(), json!({}));
        pipe.signed_in().await.unwrap();
        tokio::time::pause();
        let start = tokio::time::Instant::now();
        assert!(
            pipe.call("Target.getTargets", json!({}), None)
                .await
                .is_err()
        );
        assert!(start.elapsed() < SIGN_IN_TIMEOUT);
    }

    #[tokio::test]
    #[ignore = "requires an installed Chromium browser"]
    async fn private_pipe_only_controls_its_own_blank_browser() {
        use crate::ChromiumBrowser::{Brave, Chrome, Chromium, Edge};
        let program = [Chrome, Chromium, Edge, Brave]
            .into_iter()
            .find_map(crate::ChromiumBrowser::program)
            .expect("an installed Chromium browser");
        let data = tempfile::tempdir().unwrap();
        let browser = IsolatedChromium::spawn(&program, data.path(), false, "about:blank").unwrap();
        browser.check().await.unwrap();
        assert!(!browser.supports_cookie_storage());
        assert!(browser.open(App::Teams, false).await.unwrap().is_none());
        assert!(!data.path().join("DevToolsActivePort").exists());
        let target = timeout(Duration::from_secs(8), async {
            loop {
                if let Some(tab) = browser
                    .pages()
                    .await
                    .unwrap()
                    .into_iter()
                    .find(|tab| tab["url"] == "about:blank")
                {
                    break tab["targetId"].as_str().unwrap().to_owned();
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
        .await
        .unwrap();
        let attached = browser
            .pipe
            .call(
                "Target.attachToTarget",
                json!({"targetId":target,"flatten":true}),
                None,
            )
            .await
            .unwrap();
        let id = attached["sessionId"].as_str().unwrap().to_owned();
        *browser.attached.lock().await = Some(Attachment {
            target,
            session: id.clone(),
            proxied: false,
        });
        let guarded = App::Teams.guarded_expression("42");
        let result = browser
            .pipe
            .call(
                "Runtime.evaluate",
                json!({"expression":guarded,"returnByValue":true}),
                Some(&id),
            )
            .await
            .unwrap();
        assert_eq!(result["result"]["subtype"], "null");
        browser.minimize().await.unwrap();
        browser.set_idle(true).await.unwrap();
        browser.set_idle(false).await.unwrap();
        let result = browser
            .pipe
            .call(
                "Runtime.evaluate",
                json!({"expression":"21 * 2"}),
                Some(&id),
            )
            .await
            .unwrap();
        assert_eq!(result["result"]["value"], 42);
        browser.stop().await.unwrap();
        assert!(browser.child.lock().await.try_wait().unwrap().is_some());
    }
}
