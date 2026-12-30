//! Typed requests shared by validation, owner review and dispatch.
use rmcp::schemars;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::error::{Failure, Result};
use crate::policy::Permission;
use crate::profile::{Settings, valid_channel, valid_chat};
use crate::requests::valid_id;

pub fn hash(bytes: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

macro_rules! input {
    ($(#[$attr:meta])* $name:ident { $($(#[$field:meta])* $key:ident:$ty:ty),* $(,)? }) => {
        $(#[$attr])*
        #[derive(Clone,Serialize,Deserialize,schemars::JsonSchema)]
        #[serde(deny_unknown_fields)]
        pub struct $name { $($(#[$field])* pub $key:$ty,)* }
    };
}

input!(Target {
    conversation_id:String,
    /// Required for channels, including a root post (same as message_id).
    thread_root_id:Option<String>,
    message_id:String,
});
input!(Mention {
    user_id: String,
    name: String
});
input!(Picture {
    mime_type: String,
    data_base64: String
});
input!(WindowRequest {
    minutes: u32,
    reason: String
});
// Omit the default on all three sends to preserve pre-upgrade idempotency digests.
input!(Write {
    idempotency_key:String,conversation_id:String,text:String,
    reply_to_message_id:Option<String>,thread_root_id:Option<String>,subject:Option<String>,
    mentions:Option<Vec<Mention>>,images:Option<Vec<Picture>>,
    agent:Option<String>,session_id:Option<String>,ask_free_writing:Option<WindowRequest>,
    /// Set true for explicit owner review or a requested revision after decline. False or omitted follows the owner's policy.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    require_approval: bool,
});
input!(Post {
    idempotency_key:String,conversation_id:String,text:String,subject:Option<String>,
    mentions:Option<Vec<Mention>>,images:Option<Vec<Picture>>,
    /// Set true for explicit owner review or a requested revision after decline. False or omitted follows the owner's policy.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    require_approval: bool,
});
input!(Reply {
    idempotency_key:String,target:Target,text:String,mentions:Option<Vec<Mention>>,images:Option<Vec<Picture>>,
    /// Set true for explicit owner review or a requested revision after decline. False or omitted follows the owner's policy.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    require_approval: bool,
});
input!(React {
    idempotency_key:String,conversation_id:String,thread_root_id:Option<String>,message_id:String,emoji:String,
    agent:Option<String>,session_id:Option<String>,
});
input!(Create {
    idempotency_key:String,
    /// Directory user IDs excluding yourself. One for a direct chat, two or more for a group.
    user_ids:Vec<String>,topic:Option<String>,
});
input!(Edit {
    idempotency_key:String,target:Target,expected_version:String,text:String,
    /// Only for a channel root. Omit to keep the current subject.
    subject:Option<String>,
    /// Omit to keep existing user mentions. Pass an explicit list (or []) to replace them.
    mentions:Option<Vec<Mention>>,
});
input!(Mutation {
    idempotency_key: String,
    target: Target,
    expected_version: String
});
input!(MessageAction {
    idempotency_key: String,
    target: Target
});
input!(ThreadAction {
    idempotency_key: String,
    conversation_id: String,
    /// ID of a channel's root post.
    thread_root_id: String
});
input!(Forward {
    idempotency_key: String,
    /// Destination chat or channel for the forward.
    conversation_id: String,
    source_conversation_id: String,
    /// Set for replies from one channel thread. Omit for chats or root posts.
    source_thread_root_id: Option<String>,
    /// One to five distinct messages, sent oldest first.
    message_ids: Vec<String>,
    comment: Option<String>,
});
input!(Upload {
    idempotency_key: String,
    conversation_id: String,
    /// Optional channel root for posting the file as a reply.
    thread_root_id: Option<String>,
    /// A single file name without a path.
    name: String,
    /// Standard base64 for 1 to 524288 bytes.
    data_base64: String,
    /// Optional Markdown for the accompanying message.
    text: Option<String>,
});
input!(Schedule {
    idempotency_key: String,
    conversation_id: String,
    /// Only for a reply to this channel root.
    thread_root_id: Option<String>,
    /// Require the signed-in user to be the only member, including at dispatch.
    #[serde(default)]
    require_self_only: bool,
    text: String,
    /// Future RFC 3339 instant with offset, up to seven days ahead.
    send_at: String,
});
input!(Reschedule {
    idempotency_key: String,
    conversation_id: String,
    thread_root_id: Option<String>,
    draft_id: String,
    expected_version: String,
    /// Require the signed-in user to be the only member, including at dispatch.
    #[serde(default)]
    require_self_only: bool,
    /// Omit to keep the current content.
    text: Option<String>,
    /// Omit to keep the current instant.
    send_at: Option<String>,
});
input!(CancelScheduled {
    idempotency_key: String,
    conversation_id: String,
    thread_root_id: Option<String>,
    draft_id: String,
    expected_version: String,
});
#[derive(Clone, Copy, Serialize, Deserialize, schemars::JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NotificationLevel {
    BannerAndFeed,
    Feed,
    Off,
}
input!(ChannelSettings {
    idempotency_key: String,
    conversation_id: String,
    expected_version: String,
    level: NotificationLevel,
    include_replies: bool,
});
input!(Mark {
    idempotency_key: String,
    conversation_id: String
});
input!(Unread {idempotency_key:String,conversation_id:String,message_id:Option<String>});
input!(Notice {idempotency_key:String,conversation_id:Option<String>,notification_id:String});
input!(AcknowledgeFeedback {
    operation_id: String,
    receipt_code: String
});
input!(Operation {
    /// Private key returned once with the proposal. Omit for ordinary status.
    feedback_key: Option<String>,
    operation_id: String,
    /// Wait locally for a change for up to 1–30 seconds. Omit for an immediate lookup.
    #[schemars(range(min = 1, max = 30))]
    wait_seconds: Option<u64>
});
input!(People { query: String });
input!(#[derive(PartialEq, Eq, Hash)] Image {conversation_id:String,thread_root_id:Option<String>,message_id:String,image_id:String});

#[derive(Serialize)]
#[serde(tag = "tool", rename_all = "snake_case")]
pub enum Intent {
    ScheduleMessage(Schedule),
    UpdateScheduled(Reschedule),
    CancelScheduled(CancelScheduled),
    SetChannelNotifications(ChannelSettings),
    WriteMessage(Write),
    PostToChannel(Post),
    ReplyToMessage(Reply),
    AddReaction(React),
    RemoveReaction(React),
    CreateChat(Create),
    EditMessage(Edit),
    DeleteMessage(Mutation),
    RestoreMessage(Mutation),
    ForwardMessages(Forward),
    UploadFile(Upload),
    SaveMessage(MessageAction),
    UnsaveMessage(MessageAction),
    PinMessage(MessageAction),
    UnpinMessage(MessageAction),
    FollowThread(ThreadAction),
    UnfollowThread(ThreadAction),
    MarkRead(Mark),
    MarkUnread(Unread),
    MarkNotificationRead(Notice),
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Scope {
    pub tool: String,
    pub permission: Permission,
    pub conversation_id: Option<String>,
    pub thread_root_id: Option<String>,
    pub message_id: Option<String>,
    pub notification_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forward_source: Option<ForwardSource>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct ForwardSource {
    pub conversation_id: String,
    pub thread_root_id: Option<String>,
    pub message_ids: Vec<String>,
}

pub const MAX_FILE_BYTES: usize = 512 * 1024;

impl Upload {
    pub fn bytes(&self) -> Result<Vec<u8>> {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        if self.name.is_empty()
            || self.name.len() > 240
            || self.name.trim() != self.name
            || self.name.ends_with('.')
            || self
                .name
                .chars()
                .any(|c| c.is_control() || r#"/\:*?"<>|"#.contains(c))
            || self.data_base64.is_empty()
        {
            return Err(Failure::InvalidRequest);
        }
        if self.data_base64.len() > MAX_FILE_BYTES.div_ceil(3) * 4 {
            return Err(Failure::ResponseTooLarge);
        }
        let bytes = STANDARD
            .decode(&self.data_base64)
            .map_err(|_| Failure::InvalidRequest)?;
        if bytes.len() > MAX_FILE_BYTES {
            return Err(Failure::ResponseTooLarge);
        }
        Ok(bytes)
    }
}

impl Image {
    pub fn root(&self) -> Option<&str> {
        self.thread_root_id
            .as_deref()
            .filter(|id| *id != self.message_id)
    }

    pub fn validate(&self) -> Result<()> {
        if !valid_id(&self.image_id) {
            return Err(Failure::NotFound);
        }
        if !valid_id(&self.message_id)
            || self
                .thread_root_id
                .as_deref()
                .is_some_and(|id| !valid_id(id))
        {
            return Err(Failure::InvalidRequest);
        }
        if valid_channel(&self.conversation_id) && self.thread_root_id.is_none() {
            return Err(Failure::ThreadRootRequired);
        }
        if valid_chat(&self.conversation_id) && self.thread_root_id.is_some() {
            return Err(Failure::InvalidRequest);
        }
        Ok(())
    }
}

impl Scope {
    pub fn authorize(&self, settings: &Settings) -> Result<()> {
        if let Some(source) = &self.forward_source
            && !crate::requests::allowed(settings, &source.conversation_id)
        {
            return Err(Failure::AccessDenied);
        }
        let publishing = matches!(
            self.permission,
            Permission::Send | Permission::Forward | Permission::Upload
        ) || (self.permission == Permission::Schedule
            && self.tool != "cancel_scheduled");
        if publishing && !settings.sends_to(self.id()?) {
            return Err(Failure::AccessDenied);
        }
        if self.permission != Permission::Send
            && settings
                .grant(self.permission, self.conversation_id.as_deref())
                .is_none()
        {
            return Err(Failure::AccessDenied);
        }
        Ok(())
    }
    pub fn id(&self) -> Result<&str> {
        self.conversation_id
            .as_deref()
            .ok_or(Failure::InvalidRequest)
    }
    pub fn root(&self) -> Option<&str> {
        self.thread_root_id
            .as_deref()
            .filter(|v| Some(*v) != self.message_id.as_deref())
    }
    pub fn validate(&self) -> Result<()> {
        for id in [
            &self.conversation_id,
            &self.thread_root_id,
            &self.message_id,
            &self.notification_id,
        ]
        .into_iter()
        .flatten()
        {
            if !valid_id(id) {
                return Err(Failure::InvalidRequest);
            }
        }
        let Some(id) = self.conversation_id.as_deref() else {
            return if matches!(
                self.permission,
                Permission::CreateChat | Permission::Notification
            ) {
                Ok(())
            } else {
                Err(Failure::InvalidRequest)
            };
        };
        if !valid_channel(id) && !valid_chat(id) {
            return Err(Failure::AccessDenied);
        }
        if valid_channel(id) && self.message_id.is_some() && self.thread_root_id.is_none() {
            return Err(Failure::ThreadRootRequired);
        }
        if self.thread_root_id.is_some() && (!valid_channel(id) || self.message_id.is_none()) {
            return Err(Failure::InvalidRequest);
        }
        Ok(())
    }
}

/// The draft service stores milliseconds. Reject silently rounded instants.
pub fn schedule_time(raw: &str) -> Result<chrono::DateTime<chrono::Utc>> {
    let at = chrono::DateTime::parse_from_rfc3339(raw)
        .map_err(|_| Failure::InvalidRequest)?
        .to_utc();
    if chrono::DateTime::from_timestamp_millis(at.timestamp_millis()) != Some(at) {
        return Err(Failure::InvalidRequest);
    }
    Ok(at)
}

impl Target {
    pub fn address(&self, tool: &str, permission: Permission) -> Scope {
        Scope {
            tool: tool.into(),
            permission,
            conversation_id: Some(self.conversation_id.clone()),
            thread_root_id: self.thread_root_id.clone(),
            message_id: Some(self.message_id.clone()),
            notification_id: None,
            forward_source: None,
        }
    }
}

impl Intent {
    pub fn can_skip_review(&self, settings: &Settings) -> bool {
        let required = match self {
            Self::WriteMessage(message) => message.require_approval,
            Self::PostToChannel(post) => post.require_approval,
            Self::ReplyToMessage(reply) => reply.require_approval,
            _ => false,
        };
        settings.skip_review && !required
    }

    pub fn scope(&self) -> Scope {
        use Intent::*;
        use Permission::{Delete, Notification, ReadState, Restore, Send};
        let make = |tool: &str,
                    permission,
                    id: Option<&String>,
                    root: Option<&String>,
                    msg: Option<&String>,
                    notice: Option<&String>| Scope {
            tool: tool.into(),
            permission,
            conversation_id: id.cloned(),
            thread_root_id: root.cloned(),
            message_id: msg.cloned(),
            notification_id: notice.cloned(),
            forward_source: None,
        };
        match self {
            ScheduleMessage(a) => make(
                "schedule_message",
                Permission::Schedule,
                Some(&a.conversation_id),
                a.thread_root_id.as_ref(),
                a.thread_root_id.as_ref(),
                None,
            ),
            UpdateScheduled(a) => make(
                "update_scheduled",
                Permission::Schedule,
                Some(&a.conversation_id),
                a.thread_root_id.as_ref(),
                a.thread_root_id.as_ref(),
                None,
            ),
            CancelScheduled(a) => make(
                "cancel_scheduled",
                Permission::Schedule,
                Some(&a.conversation_id),
                a.thread_root_id.as_ref(),
                a.thread_root_id.as_ref(),
                None,
            ),
            SetChannelNotifications(a) => make(
                "set_channel_notifications",
                Permission::ChannelNotifications,
                Some(&a.conversation_id),
                None,
                None,
                None,
            ),
            WriteMessage(a) => make(
                "write_message",
                Send,
                Some(&a.conversation_id),
                a.thread_root_id.as_ref(),
                a.reply_to_message_id.as_ref(),
                None,
            ),
            PostToChannel(a) => make(
                "post_to_channel",
                Send,
                Some(&a.conversation_id),
                None,
                None,
                None,
            ),
            ReplyToMessage(a) => a.target.address("reply_to_message", Send),
            AddReaction(a) | RemoveReaction(a) => make(
                if matches!(self, AddReaction(_)) {
                    "add_reaction"
                } else {
                    "remove_reaction"
                },
                Permission::React,
                Some(&a.conversation_id),
                a.thread_root_id.as_ref(),
                Some(&a.message_id),
                None,
            ),
            Intent::CreateChat(_) => make(
                "create_chat",
                Permission::CreateChat,
                None,
                None,
                None,
                None,
            ),
            EditMessage(a) => a.target.address("edit_message", Permission::Edit),
            DeleteMessage(a) => a.target.address("delete_message", Delete),
            RestoreMessage(a) => a.target.address("restore_message", Restore),
            ForwardMessages(a) => Scope {
                forward_source: Some(ForwardSource {
                    conversation_id: a.source_conversation_id.clone(),
                    thread_root_id: a.source_thread_root_id.clone(),
                    message_ids: a.message_ids.clone(),
                }),
                ..make(
                    "forward_messages",
                    Permission::Forward,
                    Some(&a.conversation_id),
                    None,
                    None,
                    None,
                )
            },
            UploadFile(a) => make(
                "upload_file",
                Permission::Upload,
                Some(&a.conversation_id),
                a.thread_root_id.as_ref(),
                a.thread_root_id.as_ref(),
                None,
            ),
            SaveMessage(a) => a.target.address("save_message", Permission::Save),
            UnsaveMessage(a) => a.target.address("unsave_message", Permission::Save),
            PinMessage(a) => a.target.address("pin_message", Permission::Pin),
            UnpinMessage(a) => a.target.address("unpin_message", Permission::Pin),
            FollowThread(a) | UnfollowThread(a) => make(
                if matches!(self, FollowThread(_)) {
                    "follow_thread"
                } else {
                    "unfollow_thread"
                },
                Permission::Follow,
                Some(&a.conversation_id),
                Some(&a.thread_root_id),
                Some(&a.thread_root_id),
                None,
            ),
            MarkRead(a) => make(
                "mark_read",
                ReadState,
                Some(&a.conversation_id),
                None,
                None,
                None,
            ),
            MarkUnread(a) => make(
                "mark_unread",
                ReadState,
                Some(&a.conversation_id),
                None,
                a.message_id.as_ref(),
                None,
            ),
            MarkNotificationRead(a) => make(
                "mark_notification_read",
                Notification,
                a.conversation_id.as_ref(),
                None,
                None,
                Some(&a.notification_id),
            ),
        }
    }

    pub fn key(&self) -> &str {
        use Intent::*;
        match self {
            ScheduleMessage(a) => &a.idempotency_key,
            UpdateScheduled(a) => &a.idempotency_key,
            CancelScheduled(a) => &a.idempotency_key,
            SetChannelNotifications(a) => &a.idempotency_key,
            ForwardMessages(a) => &a.idempotency_key,
            UploadFile(a) => &a.idempotency_key,
            WriteMessage(a) => &a.idempotency_key,
            PostToChannel(a) => &a.idempotency_key,
            ReplyToMessage(a) => &a.idempotency_key,
            AddReaction(a) | RemoveReaction(a) => &a.idempotency_key,
            CreateChat(a) => &a.idempotency_key,
            EditMessage(a) => &a.idempotency_key,
            DeleteMessage(a) | RestoreMessage(a) => &a.idempotency_key,
            SaveMessage(a) | UnsaveMessage(a) | PinMessage(a) | UnpinMessage(a) => {
                &a.idempotency_key
            }
            FollowThread(a) | UnfollowThread(a) => &a.idempotency_key,
            MarkRead(a) => &a.idempotency_key,
            MarkUnread(a) => &a.idempotency_key,
            MarkNotificationRead(a) => &a.idempotency_key,
        }
    }

    pub fn content(&self) -> Option<(&str, &[Mention], &[Picture], Option<&str>)> {
        use Intent::*;
        match self {
            ScheduleMessage(a) => Some((&a.text, &[], &[], None)),
            UpdateScheduled(a) => a.text.as_deref().map(|t| (t, &[][..], &[][..], None)),
            WriteMessage(a) => Some((
                &a.text,
                a.mentions.as_deref().unwrap_or_default(),
                a.images.as_deref().unwrap_or_default(),
                a.subject.as_deref(),
            )),
            ReplyToMessage(a) => Some((
                &a.text,
                a.mentions.as_deref().unwrap_or_default(),
                a.images.as_deref().unwrap_or_default(),
                None,
            )),
            PostToChannel(a) => Some((
                &a.text,
                a.mentions.as_deref().unwrap_or_default(),
                a.images.as_deref().unwrap_or_default(),
                a.subject.as_deref(),
            )),
            EditMessage(a) => Some((
                &a.text,
                a.mentions.as_deref().unwrap_or_default(),
                &[],
                a.subject.as_deref(),
            )),
            _ => None,
        }
    }

    pub fn validate(&self) -> Result<()> {
        let scope = self.scope();
        scope.validate()?;
        if !valid_id(self.key()) || self.key().len() > 128 {
            return Err(Failure::InvalidRequest);
        }
        let id = scope.conversation_id.as_deref().unwrap_or_default();
        if scope.permission == Permission::Schedule
            && (id == teams_core::NOTES_CHAT_ID
                || scope
                    .thread_root_id
                    .as_deref()
                    .is_some_and(|root| !crate::requests::numeric_id(root)))
        {
            return Err(Failure::InvalidRequest);
        }
        let invalid = match self {
            Self::ScheduleMessage(a) => schedule_time(&a.send_at).is_err(),
            Self::UpdateScheduled(a) => {
                !valid_id(&a.draft_id)
                    || !valid_id(&a.expected_version)
                    || (a.text.is_none() && a.send_at.is_none())
                    || a.send_at
                        .as_deref()
                        .is_some_and(|s| schedule_time(s).is_err())
            }
            Self::CancelScheduled(a) => !valid_id(&a.draft_id) || !valid_id(&a.expected_version),
            Self::SetChannelNotifications(a) => {
                !valid_channel(id)
                    || !valid_id(&a.expected_version)
                    || (a.include_replies && a.level == NotificationLevel::Off)
            }
            Self::WriteMessage(a) => {
                (valid_channel(id) && a.reply_to_message_id.is_none())
                    || a.subject.is_some()
                    || a.ask_free_writing.as_ref().is_some_and(|ask| {
                        !(5..=480).contains(&ask.minutes) || ask.reason.len() > 500
                    })
            }
            Self::ForwardMessages(a) => {
                !(1..=chatsvc::MAX_FORWARD_MESSAGES).contains(&a.message_ids.len())
                    || a.message_ids.iter().any(|id| !valid_id(id))
                    || a.message_ids
                        .iter()
                        .collect::<std::collections::BTreeSet<_>>()
                        .len()
                        != a.message_ids.len()
                    || a.source_thread_root_id.as_ref().is_some_and(|root| {
                        !valid_channel(&a.source_conversation_id)
                            || !valid_id(root)
                            || (a.message_ids.contains(root) && a.message_ids.len() > 1)
                    })
                    || a.comment.as_ref().is_some_and(|text| text.len() > 28000)
            }
            Self::UploadFile(a) => {
                a.bytes()?;
                a.text.as_ref().is_some_and(|text| text.len() > 28000)
            }
            Self::PostToChannel(_) => !valid_channel(id),
            Self::CreateChat(a) => {
                !(1..=49).contains(&a.user_ids.len())
                    || a.user_ids.iter().any(|id| !valid_id(id) || id.len() > 128)
                    || a.user_ids
                        .iter()
                        .map(|id| id.to_ascii_lowercase())
                        .collect::<std::collections::BTreeSet<_>>()
                        .len()
                        != a.user_ids.len()
                    || a.topic.as_ref().is_some_and(|s| {
                        a.user_ids.len() == 1
                            || s.trim().is_empty()
                            || s.len() > 250
                            || s.chars().any(char::is_control)
                            || chatsvc::topic_problem(s).is_some()
                    })
            }
            Self::AddReaction(a) | Self::RemoveReaction(a) => {
                a.emoji.len() > 64 || chatsvc::reaction_key(&a.emoji).is_none()
            }
            Self::EditMessage(a) => {
                !valid_id(&a.expected_version)
                    || (a.subject.is_some() && (!valid_channel(id) || scope.root().is_some()))
            }
            Self::DeleteMessage(a) | Self::RestoreMessage(a) => !valid_id(&a.expected_version),
            Self::SaveMessage(_)
            | Self::UnsaveMessage(_)
            | Self::FollowThread(_)
            | Self::UnfollowThread(_) => [&scope.message_id, &scope.thread_root_id]
                .into_iter()
                .flatten()
                .any(|id| !crate::requests::numeric_id(id)),
            Self::PinMessage(_) | Self::UnpinMessage(_) => scope.root().is_some(),
            Self::MarkUnread(_) => !valid_chat(id),
            _ => false,
        };
        if invalid {
            return Err(Failure::InvalidRequest);
        }
        if let Some((text, mentions, images, subject)) = self.content() {
            if (text.trim().is_empty() && images.is_empty())
                || text.len() > 28000
                || images.len() > 4
                || mentions.len() > 20
                || mentions.iter().any(|m| {
                    !valid_id(&m.user_id)
                        || m.name.trim().is_empty()
                        || m.name.len() > 256
                        || m.name.chars().any(char::is_control)
                })
                || subject.is_some_and(|s| s.len() > 250 || s.chars().any(char::is_control))
            {
                return Err(Failure::InvalidRequest);
            }
            if !images.is_empty() && scope.root().is_some() {
                return Err(Failure::UnsupportedContent);
            }
        }
        Ok(())
    }

    /// The destination snapshot carries thumbnails and hashes of the verified bytes.
    pub fn preview(&self) -> Value {
        let mut data = json!(self);
        data.as_object_mut().unwrap().remove("idempotency_key");
        data.as_object_mut().unwrap().remove("require_approval");
        data.as_object_mut().unwrap().remove("data_base64");
        if let Some(images) = data["images"].as_array_mut() {
            for picture in images {
                picture.as_object_mut().unwrap().remove("data_base64");
            }
        }
        data
    }
}
