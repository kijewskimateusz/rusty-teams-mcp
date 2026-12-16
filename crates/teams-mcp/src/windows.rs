use std::path::Path;
use std::sync::Arc;

use session::BoxFuture;
use webview::WebViewTransport;

use crate::error::{Failure, Result};
use crate::profile::BrowserChoice;
use crate::web::Host;

pub fn launch(choice: BrowserChoice, directory: &Path, visible: bool) -> Result<Arc<dyn Host>> {
    if choice != BrowserChoice::Webview2 {
        return Err(Failure::BrowserUnsupported);
    }
    let config = webview::HostConfig {
        user_data_folder: directory.to_owned(),
        os_sso: true,
        window_title: "Teams MCP – Microsoft sign-in".to_owned(),
        log: |_| {},
        apps: &session::App::ALL,
    };
    Ok(webview::start_managed(
        config,
        tokio::runtime::Handle::current(),
        visible,
    ))
}

impl Host for WebViewTransport {
    fn hide(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { self.hide().await.map_err(Into::into) })
    }

    fn stop(&self) -> BoxFuture<'_, Result<()>> {
        Box::pin(async { self.shutdown().await.map_err(|_| Failure::BrowserInUse) })
    }
}

pub mod control {
    use std::fs;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::PathBuf;
    use std::ptr::null_mut;

    use tokio::net::windows::named_pipe::{
        ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
    };
    use uuid::Uuid;
    use windows_sys::Win32::Foundation::HANDLE;
    use windows_sys::Win32::Security::{
        EqualSid, GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser,
    };
    use windows_sys::Win32::System::Pipes::{
        GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    use crate::error::{Failure, Result};
    use crate::profile::Profile;

    fn pipe_name(id: Uuid) -> String {
        format!(r"\\.\pipe\teams-mcp-{id}")
    }

    pub struct Listener {
        next: NamedPipeServer,
        name: String,
        file: PathBuf,
    }

    impl Listener {
        pub fn bind(profile: &Profile) -> Result<Self> {
            let id = Uuid::new_v4();
            let name = pipe_name(id);
            let next = ServerOptions::new()
                .first_pipe_instance(true)
                .reject_remote_clients(true)
                .create(&name)?;
            let file = profile.file("pipe");
            fs::write(&file, id.to_string())?;
            Ok(Self { next, name, file })
        }

        pub async fn accept(&mut self) -> Result<NamedPipeServer> {
            loop {
                self.next.connect().await?;
                let next = ServerOptions::new()
                    .reject_remote_clients(true)
                    .create(&self.name)?;
                let stream = std::mem::replace(&mut self.next, next);
                if same_user(stream.as_raw_handle(), true).is_ok() {
                    return Ok(stream);
                }
            }
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            let _ = fs::remove_file(&self.file);
        }
    }

    pub async fn connect(profile: &Profile) -> Result<NamedPipeClient> {
        let id = fs::read_to_string(profile.file("pipe")).map_err(|_| Failure::OwnerUnavailable)?;
        let name = pipe_name(Uuid::parse_str(&id).map_err(|_| Failure::OwnerUnavailable)?);
        let stream = ClientOptions::new()
            .open(name)
            .map_err(|_| Failure::OwnerUnavailable)?;
        same_user(stream.as_raw_handle(), false)?;
        Ok(stream)
    }

    fn user(process: HANDLE) -> Result<Vec<usize>> {
        let mut handle = null_mut();
        // SAFETY: the process handle lives through OpenProcessToken. The owned
        // token is released after reading its variable-sized, aligned SID data.
        unsafe {
            if OpenProcessToken(process, TOKEN_QUERY, &mut handle) == 0 {
                return Err(Failure::AccessDenied);
            }
            let token = OwnedHandle::from_raw_handle(handle);
            let mut size = 0;
            GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut size);
            if size < size_of::<TOKEN_USER>() as u32 {
                return Err(Failure::AccessDenied);
            }
            let mut data = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
            if GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                data.as_mut_ptr().cast(),
                size,
                &mut size,
            ) == 0
            {
                return Err(Failure::AccessDenied);
            }
            Ok(data)
        }
    }

    fn same_user(pipe: HANDLE, server: bool) -> Result<()> {
        // SAFETY: the caller holds the connected pipe. Both TOKEN_USER buffers
        // and their embedded SID storage remain alive until EqualSid returns.
        unsafe {
            let mut pid = 0;
            let ok = if server {
                GetNamedPipeClientProcessId(pipe, &mut pid)
            } else {
                GetNamedPipeServerProcessId(pipe, &mut pid)
            };
            if ok == 0 {
                return Err(Failure::AccessDenied);
            }
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return Err(Failure::AccessDenied);
            }
            let process = OwnedHandle::from_raw_handle(handle);
            let own = user(GetCurrentProcess())?;
            let other = user(process.as_raw_handle())?;
            if EqualSid(
                (*own.as_ptr().cast::<TOKEN_USER>()).User.Sid,
                (*other.as_ptr().cast::<TOKEN_USER>()).User.Sid,
            ) == 0
            {
                return Err(Failure::AccessDenied);
            }
        }
        Ok(())
    }
}
