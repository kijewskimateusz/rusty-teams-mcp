#[cfg(test)]
mod browser_session;
mod control;
mod demo;
mod error;
mod http;
mod manager;
mod operations;
mod policy;
mod profile;
mod requests;
mod tools;
mod web;

use std::sync::Arc;

use mcp::Access;

pub use control::{menu_permissions, menu_review, menu_verify, review, status, stop};
pub use error::Failure;
pub use http::http_token;
use manager::Manager;
pub use manager::permissions::{PermissionChange, PermissionSnapshot, permissions};
pub use policy::{Permission, PolicyChange};
use profile::Profile;
pub use profile::{ActivityAccess, BrowserChoice, OwnerCommand, SendMode, validate_access};

/// Run a fresh, isolated MCP session without opening an account or a browser.
pub async fn serve_demo() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let source = Arc::new(demo::DemoSource::new()?);
    let chats = Access::Selected([demo::CHAT, demo::DIRECT].map(str::to_owned).into());
    let channels = Access::Selected([demo::CHANNEL.to_owned()].into());
    mcp::serve_stdio(source, chats, channels).await?;
    Ok(())
}

async fn interrupted() {
    if let Ok(mut term) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        tokio::select! {
            _ = term.recv() => {}
            _ = tokio::signal::ctrl_c() => {}
        }
        return;
    }
    let _ = tokio::signal::ctrl_c().await;
}

pub enum RunMode {
    Stdio,
    Menu,
    Http {
        port: Option<std::num::NonZeroU16>,
        menu: bool,
    },
    Owner(OwnerCommand),
}

pub async fn run(mode: RunMode) -> error::Result<()> {
    let checking = matches!(mode, RunMode::Owner(OwnerCommand::Verify));
    let profile = if checking {
        Profile::existing()?.ok_or(Failure::LoginRequired)?
    } else {
        Profile::open()?
    };
    let Some(lock) = profile.try_lock()? else {
        return match mode {
            RunMode::Owner(command) => control::forward(&profile, command).await,
            RunMode::Menu | RunMode::Http { .. } => Err(Failure::ProfileInUse),
            RunMode::Stdio => tokio::select! {
                result = control::menu::attach(&profile) => result,
                _ = interrupted() => Ok(()),
            },
        };
    };
    // Confirmed local logout must also work if the profile settings are damaged.
    if matches!(mode, RunMode::Owner(OwnerCommand::Logout)) {
        profile.start_logout()?;
        return profile.finish_logout();
    }
    if checking && profile.logout_pending()? {
        return Err(Failure::LogoutPending);
    }
    let manager = Manager::new(profile, Arc::new(web::launch))?;
    let mut stop = None;
    let result = if let RunMode::Owner(command) = mode {
        tokio::select! {
            result = manager.standalone(command) => result,
            _ = interrupted() => Err(Failure::LoginCancelled),
        }
    } else {
        let http = match mode {
            RunMode::Http { port, menu } => {
                Some((http::Server::bind(&manager.profile, port).await?, menu))
            }
            _ => None,
        };
        let control = http.as_ref().map(|(server, _)| server.control.clone());
        let client = async {
            if let Some((server, menu)) = http {
                return server.serve(manager.clone(), menu).await;
            }
            if matches!(mode, RunMode::Menu) {
                return control::menu::serve(manager.clone()).await;
            }
            let (input, output) = rmcp::transport::stdio();
            tools::LiveTools::run(manager.clone(), input, output)
                .await
                .map_err(|_| Failure::ProtocolError)
        };
        // Bind the owner socket before announcing readiness to the menu.
        tokio::select! {
            biased;
            result = control::serve(manager.clone(), control) => result.map(|reply| stop = Some(reply)),
            result = client => result,
            _ = interrupted() => Ok(()),
        }
    };
    // Stop accepting HTTP requests before clearing the account and its token.
    let logout = if stop.as_ref().is_some_and(|reply| reply.logout) {
        manager.standalone(OwnerCommand::Logout).await
    } else {
        Ok(())
    };
    let shutdown = logout.and(manager.shutdown().await);
    drop(lock);
    if let Some(reply) = stop {
        reply.finish(shutdown).await;
    }
    shutdown?;
    result
}
