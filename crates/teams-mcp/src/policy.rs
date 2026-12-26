//! Explicit owner grants, independent of the client's read grants.
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use crate::error::{Failure, Result};
use crate::profile::Settings;
use crate::requests::allowed;

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    #[default]
    None,
    Selected(BTreeSet<String>),
    All,
}

impl Access {
    pub fn allows(&self, conversation_id: &str) -> bool {
        match self {
            Access::None => false,
            Access::Selected(ids) => ids.contains(conversation_id),
            Access::All => true,
        }
    }
}

#[derive(Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SendingPolicy {
    Blocked,
    ApprovalRequired,
    Direct,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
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
}

pub fn intersect(left: &Access, right: &Access) -> Access {
    match (left, right) {
        (Access::None, _) | (_, Access::None) => Access::None,
        (Access::All, other) | (other, Access::All) => other.clone(),
        (Access::Selected(a), Access::Selected(b)) => {
            selection(a.intersection(b).cloned().collect())
        }
    }
}

pub fn selection(ids: std::collections::BTreeSet<String>) -> Access {
    if ids.is_empty() {
        Access::None
    } else {
        Access::Selected(ids)
    }
}

impl Grant {
    pub fn applies(&self, settings: &Settings) -> bool {
        match (self.permission, self.conversation_id.as_deref()) {
            (Permission::People, None) => true,
            (Permission::CreateChat, None) => true,
            (Permission::People | Permission::CreateChat, _) => false,
            (Permission::Notification, None) => {
                settings.activity == crate::profile::ActivityAccess::IncludingGeneral
            }
            (permission, Some(id)) => {
                allowed(settings, id)
                    && permission != Permission::Send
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
    pub(crate) fn sending_policy(&self, id: &str) -> SendingPolicy {
        if !self.sends_to(id) {
            SendingPolicy::Blocked
        } else if self.skip_review {
            SendingPolicy::Direct
        } else {
            SendingPolicy::ApprovalRequired
        }
    }

    pub fn sends_to(&self, id: &str) -> bool {
        allowed(self, id)
            && if crate::profile::valid_channel(id) {
                self.send_channels.allows(id)
            } else {
                self.send_chats.allows(id)
            }
    }

    pub fn can_write(&self) -> bool {
        self.send_chats != Access::None
            || self.send_channels != Access::None
            || self.grants.iter().any(|g| {
                g.permission.writes()
                    && !matches!(g.permission, Permission::Upload | Permission::Forward)
                    && g.applies(self)
            })
    }

    // Work in progress can only lose access, even if a grant is later restored.
    pub fn restrict_to(&mut self, current: &Self) {
        self.chats = intersect(&self.chats, &current.chats);
        self.channels = intersect(&self.channels, &current.channels);
        self.send_chats = intersect(&self.send_chats, &current.send_chats);
        self.send_channels = intersect(&self.send_channels, &current.send_channels);
        self.saved &= current.saved;
        self.skip_review &= current.skip_review;
        self.activity = self.activity.min(current.activity);
        self.grants.retain(|grant| current.grants.contains(grant));
    }

    pub fn restrict_sending(&mut self) {
        self.send_chats = intersect(&self.send_chats, &self.chats);
        self.send_channels = intersect(&self.send_channels, &self.channels);
    }

    pub fn validate_grants(&self) -> Result<()> {
        crate::profile::validate_access(&self.send_chats, &self.send_channels)?;
        if intersect(&self.send_chats, &self.chats) != self.send_chats
            || intersect(&self.send_channels, &self.channels) != self.send_channels
            || (self.identity.is_none() || self.mismatch) && (self.can_write() || self.skip_review)
            || self.grants.len() > 256
            || self.grants.iter().any(|g| !g.applies(self))
        {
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
}
