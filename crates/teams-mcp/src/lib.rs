#[cfg(test)]
mod browser_session;
mod control;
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
use tokio::io::AsyncReadExt;
use tokio::signal::unix::{SignalKind, signal};

pub use control::{MenuReview, menu_permissions, menu_review, menu_token, quit, status, stop};
pub use error::Failure;

use manager::Manager;
pub use manager::permissions::{PermissionChange, PermissionSnapshot, permissions};
pub use policy::{Access, Permission, ReviewGroup};
use profile::Profile;
pub use profile::{ActivityAccess, BrowserChoice, OwnerCommand, validate_access};

pub async fn owner_command(command: OwnerCommand) -> error::Result<()> {
    let profile = match command {
        OwnerCommand::Logout => Profile::open()?,
        _ => Profile::existing()?.ok_or(Failure::LoginRequired)?,
    };
    let Some(_lock) = profile.try_lock()? else {
        return control::forward(&profile, command).await;
    };
    // Only confirmed removal can proceed without the menu's verified session.
    if matches!(command, OwnerCommand::Logout) {
        profile.start_logout()?;
        return profile.finish_logout();
    }
    if profile.logout_pending()? {
        return Err(Failure::LogoutPending);
    }
    Err(Failure::OwnerUnavailable)
}

pub async fn run_menu() -> error::Result<()> {
    let profile = Profile::open()?;
    let lock = profile.try_lock()?.ok_or(Failure::ProfileInUse)?;
    let manager = Manager::new(profile, Arc::new(web::launch))?;
    // The first poll of control::serve can already announce readiness.
    let mut terminate = signal(SignalKind::terminate()).map_err(|_| Failure::OwnerUnavailable)?;
    let mut interrupt = signal(SignalKind::interrupt()).map_err(|_| Failure::OwnerUnavailable)?;
    let mut stop = None;
    let mut parent = tokio::io::stdin();
    let result = tokio::select! {
        result = control::serve(manager.clone()) => result.map(|reply| stop = Some(reply)),
        _ = parent.read_u8() => Ok(()),
        _ = terminate.recv() => Ok(()),
        _ = interrupt.recv() => Ok(()),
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
