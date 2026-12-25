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

pub use control::{MenuReview, menu_permissions, menu_review, menu_token, status, stop};
pub use error::Failure;

use manager::Manager;
pub use manager::permissions::{PermissionChange, PermissionSnapshot, permissions};
pub use policy::Permission;
use profile::Profile;
pub use profile::{ActivityAccess, BrowserChoice, OwnerCommand, validate_access};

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
    Owner(OwnerCommand),
}

pub async fn run(mode: RunMode) -> error::Result<()> {
    let profile = match mode {
        RunMode::Menu | RunMode::Stdio | RunMode::Owner(OwnerCommand::Logout) => Profile::open()?,
        RunMode::Owner(_) => Profile::existing()?.ok_or(Failure::LoginRequired)?,
    };
    let Some(lock) = profile.try_lock()? else {
        return match mode {
            RunMode::Owner(command) => control::forward(&profile, command).await,
            RunMode::Menu => Err(Failure::ProfileInUse),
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
    // Edits, verification and login always go to the running menu or MCP owner.
    // A standalone helper must not unlock settings from the saved identity.
    if matches!(mode, RunMode::Owner(_)) {
        if profile.logout_pending()? {
            return Err(Failure::LogoutPending);
        }
        return Err(Failure::OwnerUnavailable);
    }
    let manager = Manager::new(profile, Arc::new(web::launch))?;
    let mut stop = None;
    let result = if matches!(mode, RunMode::Menu) {
        use tokio::io::AsyncReadExt;
        let mut parent = tokio::io::stdin();
        tokio::select! {
            result = control::serve_inner(manager.clone(), None, true) => result.map(|reply| stop = reply),
            _ = parent.read_u8() => Ok(()),
            _ = interrupted() => Ok(()),
        }
    } else {
        let client = async {
            let (input, output) = rmcp::transport::stdio();
            tools::LiveTools::run(manager.clone(), input, output)
                .await
                .map_err(|_| Failure::ProtocolError)
        };
        // Bind the owner socket before announcing readiness to the menu.
        tokio::select! {
            biased;
            result = control::serve(manager.clone(), None) => result.map(|reply| stop = Some(reply)),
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
