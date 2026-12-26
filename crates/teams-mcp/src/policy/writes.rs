//! One action catalog for authorization, review choices and MCP policy reads.
use super::{Access, Permission, Settings};
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewGroup {
    NewChatMessage,
    NewChannelPost,
    Reply,
    AddReaction,
    RemoveReaction,
    Edit,
    Delete,
    Restore,
    Forward,
    Upload,
    Save,
    Pin,
    Follow,
    ReadState,
    Notification,
    Schedule,
    ChannelNotifications,
    CreateChat,
}

impl ReviewGroup {
    // Frozen at the last global-switch release, including when upgrading across versions.
    pub(crate) fn from_global(enabled: bool) -> BTreeSet<Self> {
        use ReviewGroup::*;
        if !enabled {
            return BTreeSet::new();
        }
        [
            NewChatMessage,
            NewChannelPost,
            Reply,
            AddReaction,
            RemoveReaction,
            Edit,
            Delete,
            Restore,
            Forward,
            Upload,
            Save,
            Pin,
            Follow,
            ReadState,
            Notification,
            Schedule,
            ChannelNotifications,
            CreateChat,
        ]
        .into()
    }
}

#[derive(Clone, Copy, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum WritePolicy {
    Unsupported,
    Blocked,
    ApprovalRequired,
    Direct,
}

#[derive(Clone, Copy)]
pub(crate) struct Action(pub &'static str, pub ReviewGroup);

use ReviewGroup::*;

const ACTIONS: &[Action] = &[
    Action("new_chat_message", NewChatMessage),
    Action("new_channel_post", NewChannelPost),
    Action("reply", Reply),
    Action("add_reaction", AddReaction),
    Action("remove_reaction", RemoveReaction),
    Action("edit_message", Edit),
    Action("delete_message", Delete),
    Action("restore_message", Restore),
    Action("forward_messages", Forward),
    Action("upload_file", Upload),
    Action("save_message", Save),
    Action("unsave_message", Save),
    Action("pin_message", Pin),
    Action("unpin_message", Pin),
    Action("follow_thread", Follow),
    Action("unfollow_thread", Follow),
    Action("mark_read", ReadState),
    Action("mark_unread", ReadState),
    Action("mark_notification_read", Notification),
    Action("schedule_message", Schedule),
    Action("update_scheduled", Schedule),
    Action("cancel_scheduled", Schedule),
    Action("set_channel_notifications", ChannelNotifications),
    Action("create_chat", CreateChat),
];

impl Action {
    pub(crate) fn from_tool(tool: &str, has_target: bool) -> Option<Self> {
        let key = match tool {
            "write_message" if has_target => "reply",
            "write_message" => "new_chat_message",
            "reply_to_message" => "reply",
            "post_to_channel" => "new_channel_post",
            other => other,
        };
        ACTIONS.iter().copied().find(|action| action.0 == key)
    }

    pub(crate) fn permission(self) -> Permission {
        match self.1 {
            NewChatMessage | NewChannelPost | Reply => Permission::Send,
            AddReaction | RemoveReaction => Permission::React,
            Edit => Permission::Edit,
            Delete => Permission::Delete,
            Restore => Permission::Restore,
            Forward => Permission::Forward,
            Upload => Permission::Upload,
            Save => Permission::Save,
            Pin => Permission::Pin,
            Follow => Permission::Follow,
            ReadState => Permission::ReadState,
            Notification => Permission::Notification,
            Schedule => Permission::Schedule,
            ChannelNotifications => Permission::ChannelNotifications,
            CreateChat => Permission::CreateChat,
        }
    }

    fn supports(self, id: Option<&str>) -> bool {
        let Some(id) = id else {
            return matches!(self.1, CreateChat | Notification);
        };
        match self.1 {
            CreateChat => false,
            NewChannelPost | Follow | ChannelNotifications => crate::profile::valid_channel(id),
            NewChatMessage => crate::profile::valid_chat(id),
            ReadState if self.0 == "mark_unread" => crate::profile::valid_chat(id),
            Schedule => id != teams_core::NOTES_CHAT_ID,
            _ => true,
        }
    }

    fn requires_send(self) -> bool {
        matches!(
            self.1,
            NewChatMessage | NewChannelPost | Reply | Forward | Upload
        ) || (self.1 == Schedule && self.0 != "cancel_scheduled")
    }

    // Submission checks access before validating the request shape. A policy
    // read can distinguish unsupported actions on an already readable target.
    pub(crate) fn authorize(
        self,
        settings: &Settings,
        id: Option<&str>,
    ) -> crate::error::Result<bool> {
        let permission = self.permission();
        if (self.requires_send() && !id.is_some_and(|id| settings.sends_to(id)))
            || (permission != Permission::Send && settings.grant(permission, id).is_none())
        {
            return Err(crate::error::Failure::AccessDenied);
        }
        Ok(settings.review_exceptions.contains(&self.1))
    }

    fn policy(self, settings: &Settings, id: Option<&str>) -> WritePolicy {
        if !self.supports(id) {
            return WritePolicy::Unsupported;
        }
        match self.authorize(settings, id) {
            Ok(true) => WritePolicy::Direct,
            Ok(false) => WritePolicy::ApprovalRequired,
            Err(_) => WritePolicy::Blocked,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum PolicyView {
    Chats,
    Channels,
    Conversation,
    Session,
}

impl PolicyView {
    pub(crate) fn actions(self) -> impl Iterator<Item = Action> {
        ACTIONS.iter().copied().filter(move |action| match self {
            Self::Chats => matches!(action.1, NewChatMessage | Reply),
            Self::Channels => matches!(action.1, NewChannelPost | Reply),
            Self::Conversation => action.1 != CreateChat,
            Self::Session => action.supports(None),
        })
    }

    pub(crate) fn policies(self, settings: &Settings, id: Option<&str>) -> serde_json::Value {
        self.actions()
            .map(|action| {
                (
                    action.0.to_owned(),
                    serde_json::json!(action.policy(settings, id)),
                )
            })
            .collect()
    }
}

impl Settings {
    pub(crate) fn active_review_groups(&self) -> BTreeSet<ReviewGroup> {
        let mut groups = BTreeSet::new();
        if self.send_chats != Access::None {
            groups.extend([NewChatMessage, Reply]);
        }
        if self.send_channels != Access::None {
            groups.extend([NewChannelPost, Reply]);
        }
        for grant in &self.grants {
            if !grant.applies(self) {
                continue;
            }
            let id = grant.conversation_id.as_deref();
            for action in ACTIONS {
                if action.permission() == grant.permission
                    && action.supports(id)
                    && (!action.requires_send() || id.is_some_and(|id| self.sends_to(id)))
                {
                    groups.insert(action.1);
                }
            }
        }
        groups
    }

    pub(crate) fn reset_revoked_exceptions(&mut self, previous: &Self) {
        let before = previous.active_review_groups();
        let after = self.active_review_groups();
        if !before.is_empty() && after.is_empty() {
            self.review_exceptions.clear();
        } else {
            self.review_exceptions
                .retain(|group| !before.contains(group) || after.contains(group));
        }
    }
}
