#[cfg(test)]
mod browser_session;
mod control;
mod demo;
mod error;
mod manager;
mod operations;
mod policy;
mod profile;
mod requests;
mod tools;
mod web;

use std::sync::Arc;

use mcp::Access;

pub use control::{review, status, stop};
pub use error::Failure;
use manager::Manager;
pub use policy::{Permission, PolicyChange};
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

pub async fn run(name: String, command: Option<OwnerCommand>) -> error::Result<()> {
    let checking = matches!(command, Some(OwnerCommand::Verify));
    let profile = if checking {
        Profile::existing(Some(&name))?
            .pop()
            .ok_or(Failure::LoginRequired)?
    } else {
        Profile::open(name)?
    };
    let Some(lock) = profile.try_lock()? else {
        return match command {
            Some(command) => control::forward(&profile, command).await,
            None => Err(Failure::ProfileInUse),
        };
    };
    // Confirmed local logout must also work if the profile settings are damaged.
    if matches!(command, Some(OwnerCommand::Logout)) {
        profile.start_logout()?;
        return profile.finish_logout();
    }
    if checking && profile.logout_pending()? {
        return Err(Failure::LogoutPending);
    }
    let manager = Manager::new(profile, Arc::new(web::launch))?;
    let mut stop = None;
    let result = if let Some(command) = command {
        tokio::select! {
            result = manager.standalone(command) => result,
            _ = interrupted() => Err(Failure::LoginCancelled),
        }
    } else {
        let (input, output) = rmcp::transport::stdio();
        tokio::select! {
            biased;
            result = control::serve(manager.clone()) => result.map(|reply| stop = Some(reply)),
            result = tools::LiveTools::run(manager.clone(),input,output) => result.map_err(|_| Failure::ProtocolError),
            _ = interrupted() => Ok(()),
        }
    };
    let shutdown = manager.shutdown().await;
    drop(lock);
    if let Some(reply) = stop {
        reply.finish(shutdown).await;
    }
    shutdown?;
    result
}
