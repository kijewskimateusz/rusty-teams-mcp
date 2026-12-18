//! Owner-only menu settings. Only the private picker helper requests selected IDs.
use std::collections::BTreeSet;
use std::time::Duration;

use mcp::Access;
use serde::{Deserialize, Serialize};

use super::Manager;
use crate::error::{Failure, Result};
use crate::policy::Permission;
use crate::profile::{ActivityAccess, OwnerCommand, Profile, SendMode, Settings, validate_access};

#[derive(Default, Deserialize, Serialize, clap::Args)]
#[serde(deny_unknown_fields)]
pub struct PermissionChange {
    /// Revision from the last permissions snapshot. Required for edits.
    #[arg(long)]
    pub revision: Option<String>,
    /// Read all chats, including meeting chats, or none.
    #[arg(long)]
    pub chats: Option<bool>,
    /// Read all channels or none.
    #[arg(long)]
    pub channels: Option<bool>,
    /// Read Activity for permitted conversations.
    #[arg(long)]
    pub activity: Option<bool>,
    /// Read saved messages in permitted conversations.
    #[arg(long)]
    pub saved: Option<bool>,
    /// Replace send rules. Allow messages, posts and replies in readable conversations.
    #[arg(long)]
    pub send: Option<SendMode>,
    #[arg(skip)]
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) include_selections: bool,
    #[arg(skip)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) selected_chats: Option<BTreeSet<String>>,
    #[arg(skip)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) selected_channels: Option<BTreeSet<String>>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ReadScope {
    None,
    Selected,
    All,
}

impl From<&Access> for ReadScope {
    fn from(access: &Access) -> Self {
        match access {
            Access::None => Self::None,
            Access::Selected(_) => Self::Selected,
            Access::All => Self::All,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SendScope {
    Custom,
    #[serde(untagged)]
    Mode(SendMode),
}

impl Settings {
    pub(super) fn send_scope(&self) -> SendScope {
        if self.grants.iter().any(|g| g.permission == Permission::Send) {
            SendScope::Custom
        } else {
            SendScope::Mode(self.send_mode)
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PermissionSnapshot {
    pub revision: String,
    chats: ReadScope,
    channels: ReadScope,
    activity: ActivityAccess,
    saved: bool,
    send: SendScope,
    #[serde(skip_serializing_if = "Option::is_none")]
    selected_chats: Option<BTreeSet<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    selected_channels: Option<BTreeSet<String>>,
}

impl PermissionSnapshot {
    pub(super) fn read(settings: &Settings, include_selections: bool) -> Result<Self> {
        if settings.mismatch {
            return Err(Failure::IdentityMismatch);
        }
        if settings.identity.is_none() {
            return Err(Failure::LoginRequired);
        }
        // Include the account binding and all CLI selections in the concurrency check.
        let bytes = serde_json::to_vec(settings).map_err(|_| Failure::ProfileUnavailable)?;
        let selected = |access: &Access| match access {
            Access::Selected(ids) if include_selections => Some(ids.clone()),
            _ => None,
        };
        Ok(Self {
            revision: crate::operations::hash(bytes),
            chats: (&settings.chats).into(),
            channels: (&settings.channels).into(),
            activity: settings.activity,
            saved: settings.saved,
            send: settings.send_scope(),
            selected_chats: selected(&settings.chats),
            selected_channels: selected(&settings.channels),
        })
    }
}

impl PermissionChange {
    /// Apply only changed fields. A failed save must leave the running policy untouched.
    fn apply(
        self,
        profile: &Profile,
        settings: &mut Settings,
    ) -> Result<(PermissionSnapshot, bool)> {
        let before = PermissionSnapshot::read(settings, self.include_selections)?;
        if self.send.is_none()
            && self.selected_chats.is_none()
            && self.selected_channels.is_none()
            && [self.chats, self.channels, self.activity, self.saved]
                .iter()
                .all(Option::is_none)
        {
            return Ok((before, false));
        }
        if self.revision.ok_or(Failure::InvalidRequest)? != before.revision {
            return Err(Failure::VersionConflict);
        }
        let mut next = settings.clone();
        fn update(
            scope: &mut Access,
            all: Option<bool>,
            ids: Option<BTreeSet<String>>,
        ) -> Result<()> {
            *scope = match (all, ids) {
                (Some(_), Some(_)) => return Err(Failure::InvalidRequest),
                (Some(true), None) => Access::All,
                (Some(false), None) => Access::None,
                (None, Some(ids)) => Access::Selected(ids),
                (None, None) => return Ok(()),
            };
            Ok(())
        }
        update(&mut next.chats, self.chats, self.selected_chats)?;
        update(&mut next.channels, self.channels, self.selected_channels)?;
        if let Some(activity) = self.activity {
            next.activity = if activity {
                ActivityAccess::Scoped
            } else {
                ActivityAccess::None
            };
        }
        if let Some(saved) = self.saved {
            next.saved = saved;
        }
        next.restrict_sending(settings);
        if let Some(send) = self.send {
            if send.enabled() && next.chats == Access::None && next.channels == Access::None {
                return Err(Failure::InvalidRequest);
            }
            next.grants.retain(|g| g.permission != Permission::Send);
            next.send_mode = send;
        }
        validate_access(&next.chats, &next.channels)?;
        next.prune_grants();
        next.validate_grants()?;
        let after = PermissionSnapshot::read(&next, self.include_selections)?;
        let changed = before.revision != after.revision;
        if changed {
            profile.save(&next)?;
            *settings = next;
        }
        Ok((after, changed))
    }
}

impl Manager {
    pub(crate) fn menu_permissions(&self, change: PermissionChange) -> Result<PermissionSnapshot> {
        let _owner = self
            .owner
            .try_lock()
            .map_err(|_| Failure::LoginInProgress)?;
        let mut local = self.local.lock().unwrap();
        if local.failure == Some(Failure::LogoutPending) {
            return Err(Failure::LogoutPending);
        }
        let (snapshot, changed) = change.apply(&self.profile, &mut local.settings)?;
        if changed {
            local.invalidate();
            self.announce(&local.settings);
        }
        Ok(snapshot)
    }
}

pub async fn permissions(change: PermissionChange) -> Result<PermissionSnapshot> {
    let profile = Profile::existing()?.ok_or(Failure::LoginRequired)?;
    if let Some(_lock) = profile.try_lock()? {
        let mut settings = profile.read_settings()?;
        return change
            .apply(&profile, &mut settings)
            .map(|(snapshot, _)| snapshot);
    }
    tokio::time::timeout(
        Duration::from_secs(5),
        crate::control::owner_request(&profile, &OwnerCommand::Permissions(change)),
    )
    .await
    .map_err(|_| Failure::OwnerUnavailable)?
}
