//! Explicit owner grants, independent of the client's read grants.
use chrono::{DateTime, Utc};
use mcp::Access;
use serde::{Deserialize, Serialize};

use crate::error::{Failure, Result};
use crate::profile::Settings;
use crate::requests::allowed;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, clap::ValueEnum)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    Send,
    /// Read private scheduled drafts in one conversation.
    ScheduledRead,
    /// Manage scheduled drafts, including reading them.
    Schedule,
    /// Change personal notification settings for one channel.
    ChannelNotifications,
    React,
    Edit,
    Delete,
    Restore,
    Forward,
    Upload,
    Download,
    Save,
    Pin,
    Follow,
    ReadState,
    Notification,
    People,
    CreateChat,
}

impl Permission {
    pub fn writes(self) -> bool {
        !matches!(self, Self::People | Self::Download | Self::ScheduledRead)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grant {
    pub permission: Permission,
    pub conversation_id: Option<String>,
    pub automatic: bool,
}

#[derive(Clone, Default, Serialize, Deserialize, clap::Args)]
#[serde(deny_unknown_fields)]
pub struct PolicyChange {
    /// Exact permitted chat or channel. Omit for people and create-chat.
    #[arg(long)]
    pub conversation: Option<String>,
    /// Enable these operations. By default every change needs terminal review.
    #[arg(long,value_delimiter=',',conflicts_with_all=["deny","deny_all"])]
    pub allow: Vec<Permission>,
    /// Revoke operations in this scope.
    #[arg(long, value_delimiter = ',', conflicts_with = "deny_all")]
    pub deny: Vec<Permission>,
    /// Revoke all operation grants, including people and downloads.
    #[arg(long, conflicts_with = "conversation")]
    pub deny_all: bool,
    /// Skip review for these operations. Requires --minutes or --permanent.
    #[arg(long, requires = "allow")]
    pub without_review: bool,
    /// Temporary exception for an existing grant in a running session (1-480).
    #[arg(long, requires = "without_review", conflicts_with = "permanent")]
    pub minutes: Option<u32>,
    /// Persist the review exception for the listed operations.
    #[arg(long, requires = "without_review")]
    pub permanent: bool,
}

pub struct Window {
    pub grants: Vec<Grant>,
    pub until: DateTime<Utc>,
}

impl Grant {
    pub fn applies(&self, settings: &Settings) -> bool {
        match (self.permission, self.conversation_id.as_deref()) {
            (Permission::People, None) => !self.automatic,
            (Permission::CreateChat, None) => true,
            (Permission::People | Permission::CreateChat, _) => false,
            (Permission::Notification, None) => {
                settings.activity == crate::profile::ActivityAccess::IncludingGeneral
            }
            (permission, Some(id)) => {
                allowed(settings, id)
                    && (permission.writes() || !self.automatic)
                    && (!matches!(permission, Permission::Schedule | Permission::ScheduledRead)
                        || id != teams_core::NOTES_CHAT_ID)
                    && (!matches!(
                        permission,
                        Permission::Follow | Permission::ChannelNotifications
                    ) || crate::profile::valid_channel(id))
                    && (permission != Permission::Notification || settings.permissions().2)
            }
            _ => false,
        }
    }
}

impl Settings {
    pub fn can_write(&self) -> bool {
        self.send_mode.enabled() || self.grants.iter().any(|g| g.permission.writes())
    }

    /// A read change must never silently expand the sending scope.
    pub fn restrict_sending(&mut self, previous: &Self) {
        if self.chats != previous.chats || self.channels != previous.channels {
            self.send_mode = crate::SendMode::Off;
        }
    }

    pub fn validate_grants(&self) -> Result<()> {
        if self.send_mode.enabled()
            && (self.identity.is_none()
                || self.mismatch
                || (self.chats == Access::None && self.channels == Access::None)
                || self.grants.iter().any(|g| g.permission == Permission::Send))
        {
            return Err(Failure::AccessDenied);
        }
        if self.grants.len() > 256 || self.grants.iter().any(|g| !g.applies(self)) {
            return Err(Failure::AccessDenied);
        }
        Ok(())
    }

    pub fn prune_grants(&mut self) {
        self.grants = std::mem::take(&mut self.grants)
            .into_iter()
            .filter(|g| g.applies(self))
            .collect();
    }

    pub fn grant(&self, permission: Permission, id: Option<&str>) -> Option<&Grant> {
        self.grants.iter().find(|g| {
            g.permission == permission && g.conversation_id.as_deref() == id && g.applies(self)
        })
    }

    pub fn policy(&mut self, change: PolicyChange) -> Result<Option<Window>> {
        let PolicyChange {
            conversation,
            allow,
            deny,
            deny_all,
            without_review,
            minutes,
            permanent,
        } = change;
        if [!allow.is_empty(), !deny.is_empty(), deny_all]
            .into_iter()
            .filter(|v| *v)
            .count()
            != 1
            || without_review != (minutes.is_some() || permanent)
            || (minutes.is_some() && permanent)
            || (without_review && allow.is_empty())
            || (deny_all && conversation.is_some())
        {
            return Err(Failure::InvalidRequest);
        }
        if deny_all {
            self.send_mode = crate::SendMode::Off;
            self.grants.clear();
            return Ok(None);
        }
        let additions: Vec<_> = allow
            .iter()
            .map(|permission| Grant {
                permission: *permission,
                conversation_id: conversation.clone(),
                automatic: without_review,
            })
            .collect();
        if additions.iter().any(|g| !g.applies(self)) {
            return Err(Failure::AccessDenied);
        }
        if let Some(duration) = minutes {
            if !(1..=480).contains(&duration) {
                return Err(Failure::InvalidRequest);
            }
            if conversation.is_none()
                || allow.iter().any(|p| {
                    self.grant(*p, conversation.as_deref())
                        .is_none_or(|g| g.automatic)
                })
            {
                return Err(Failure::AccessDenied);
            }
            return Ok(Some(Window {
                grants: additions,
                until: Utc::now() + chrono::Duration::minutes(duration.into()),
            }));
        }
        // An explicit CLI send rule switches back to exact conversation grants.
        if allow.contains(&Permission::Send) || deny.contains(&Permission::Send) {
            self.send_mode = crate::SendMode::Off;
        }
        self.grants.retain(|g| {
            g.conversation_id != conversation
                || !(allow.contains(&g.permission) || deny.contains(&g.permission))
        });
        for grant in additions {
            if !self.grants.contains(&grant) {
                self.grants.push(grant);
            }
        }
        self.validate_grants()?;
        Ok(None)
    }
}
