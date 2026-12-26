//! Resolve every destination through the same Teams Web adapters as history.
//! A proposal is inspected again immediately before dispatch.
mod media;
mod schedule;
mod send;
mod transfer;

use chatsvc::{ChatListing, ConversationRef, ConversationState, ReadHorizon};
use graph::{MessageExtras, OutgoingMention};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use store::MessageRecord;

use super::catalog::Address;
use super::history::cleared;
use super::view::version;
use crate::error::{Failure, Result};
use crate::operations::{Create, Intent, Scope};
use crate::profile::valid_channel;
use crate::requests::{Notification, Page, Reader, valid_id};

#[derive(Default, serde::Serialize)]
pub struct ReviewNames {
    pub members: Vec<String>,
    pub peer_id: Option<String>,
}

#[derive(Default)]
pub struct Prepared {
    pub snapshot: Value,
    pub activity: Value,
    row: Option<MessageRecord>,
    draft: Option<chatsvc::ScheduledDraft>,
    html: String,
    mentions: Vec<OutgoingMention>,
    extras: MessageExtras,
    read: Option<ReadHorizon>,
    forward: Option<transfer::Forwarding>,
    upload: Option<transfer::Attachment>,
}

fn set_chat_labels(destination: &mut Value, chat: &Value) {
    destination["topic"] = chat["threadProperties"]["topic"].clone();
    destination["chat_type"] = json!(teams_core::native::chat_type(chat));
}

impl Prepared {
    /// The queued intent holds the immutable authored content. For ordinary sends
    /// only, separate live Teams context from the reviewed address (ADR 0081).
    pub fn matches_proposal(
        &self,
        account: &super::Account,
        scope: &Scope,
        mut reviewed: Value,
    ) -> bool {
        let mut current = self.proposal(account);
        for proposal in [&mut reviewed, &mut current] {
            let Some(destination) = proposal["destination"].as_object_mut() else {
                return false;
            };
            if scope.permission == crate::policy::Permission::Send {
                // inspect() still resolves the destination and checks each explicit mention.
                if scope.conversation_id.as_deref().is_some_and(valid_channel)
                    || matches!(
                        destination.get("chat_type").and_then(Value::as_str),
                        Some("group" | "meeting")
                    )
                {
                    destination.remove("recipients");
                }
                if scope.message_id.is_some() {
                    for field in ["version", "subject", "excerpt"] {
                        destination.remove(field);
                    }
                }
            } else {
                // Message actions and read horizons gained chat labels for display only.
                // Other actions such as file sharing already bind the reviewed chat topic.
                destination.remove("chat_type");
                if scope.message_id.is_some()
                    || scope.permission == crate::policy::Permission::ReadState
                {
                    destination.remove("topic");
                }
            }
        }
        reviewed == current
    }

    pub fn proposal(&self, account: &super::Account) -> Value {
        json!({
            "account":account.identity,
            "organization":account.organization,
            "destination":self.snapshot,
        })
    }
}

impl super::Account {
    fn sender_name(&self) -> Result<&str> {
        self.name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .ok_or(Failure::SenderNameUnavailable)
    }

    pub(crate) fn check_sender(&self, action: &Intent, scope: &Scope) -> Result<()> {
        use Intent::*;
        let needs_name = match action {
            ScheduleMessage(_) | UpdateScheduled(_) => true,
            UploadFile(_) => !valid_channel(scope.id()?),
            WriteMessage(_) | ReplyToMessage(_) | PostToChannel(_) => {
                !valid_channel(scope.id()?) || scope.root().is_some()
            }
            _ => false,
        };
        if needs_name {
            self.sender_name()?;
        }
        Ok(())
    }
}

impl Reader<'_> {
    pub async fn people(&self, query: &str) -> Result<Value> {
        let users = self.graph().search_people(query).await?;
        let items: Vec<_> = users
            .into_iter()
            .filter(|u| valid_id(&u.id))
            .take(10)
            .map(|u| {
                json!({
                    "user_id":u.id,"display_name":u.display_name,
                    "address":u.mail.or(u.user_principal_name),
                    "department":u.department,"job_title":u.job_title,
                })
            })
            .collect();
        Ok(json!({"items":items,"next_cursor":null}))
    }

    async fn create_target(&self, input: &Create) -> Result<Prepared> {
        let me = &self.account.identity.user_id;
        let mut users = Vec::new();
        for id in &input.user_ids {
            if id.eq_ignore_ascii_case(me)
                || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            {
                return Err(Failure::InvalidRequest);
            }
            let user = self.graph().directory_user(id).await?;
            if user.id != *id {
                return Err(Failure::TargetChanged);
            }
            users.push(json!({"user_id":id,"name":user.display_name,"address":user.mail.or(user.user_principal_name)}));
        }
        let mut existing = None;
        if input.user_ids.len() == 1 {
            let other = &input.user_ids[0];
            let mut ids = [me, other];
            ids.sort();
            let listing = ChatListing::new(self.session);
            for (a, b) in [(ids[0], ids[1]), (ids[1], ids[0])] {
                let id = format!("19:{a}_{b}@unq.gbl.spaces");
                match listing.conversation(&id).await {
                    Ok(raw) if raw["id"] == id => {
                        existing = Some(id);
                        break;
                    }
                    Ok(_) => return Err(Failure::TargetChanged),
                    Err(chatsvc::Error::Session(session::Error::Api { status: 404, .. })) => {}
                    Err(err) => return Err(err.into()),
                }
            }
        }
        Ok(Prepared {
            snapshot: json!({"recipients":users,"existing_chat":existing}),
            ..Default::default()
        })
    }

    pub(super) async fn exact(
        &self,
        id: &str,
        root: Option<&str>,
        msg: &str,
        addr: Option<&Address>,
    ) -> Result<MessageRecord> {
        if let Some(addr) = addr {
            let item = self.channel_item(addr, root, msg).await?;
            if let Some(root) = root {
                let parent = self.channel_item(addr, None, root).await?;
                if parent.deleted {
                    return Err(Failure::NotFound);
                }
            }
            Ok(item)
        } else {
            let state = self.chat_state(id).await?;
            self.visible_chat_item(&state, msg).await
        }
    }

    async fn visible_chat_item(
        &self,
        state: &ConversationState,
        msg: &str,
    ) -> Result<MessageRecord> {
        let row = self.chat_item(&state.id, msg).await?;
        if cleared(state, &row) {
            return Err(Failure::NotFound);
        }
        Ok(row)
    }

    async fn recipients(
        &self,
        id: &str,
        addr: Option<&Address>,
    ) -> Result<BTreeMap<String, Option<String>>> {
        let mut members = BTreeMap::new();
        if id == "48:notes" {
            members.insert(
                self.account.identity.user_id.clone(),
                self.account.name.clone(),
            );
        } else if let Some(addr) = addr {
            for member in self.graph().channel_member_list(&addr.team.id, id).await? {
                let uid = member.user_id.ok_or(Failure::TargetChanged)?;
                members.insert(uid, member.display_name);
            }
        } else {
            let raw = chatsvc::aggregator_chat(self.session, id).await?;
            if raw["id"].as_str().is_some_and(|got| got != id) {
                return Err(Failure::TargetChanged);
            }
            let rows = teams_core::native::aggregator_members(&raw);
            if raw["members"].as_array().map(Vec::len) != Some(rows.len()) {
                return Err(Failure::TargetChanged);
            }
            for member in rows {
                members.insert(member.user_id, member.name);
            }
        }
        if members.is_empty() || members.keys().any(|id| !valid_id(id)) {
            return Err(Failure::TargetChanged);
        }
        Ok(members)
    }

    /// Personal actions have no audience to recheck. Look up display names
    /// only when preparing the owner's preview, before the final account check.
    pub async fn review_names(&self, destination: &Value) -> Result<ReviewNames> {
        let direct = destination["chat_type"] == "oneOnOne";
        let untitled_group = matches!(destination["chat_type"].as_str(), Some("group" | "meeting"))
            && destination["topic"]
                .as_str()
                .is_none_or(|s| s.trim().is_empty());
        if !(direct || untitled_group) || !destination["recipients"].is_null() {
            return Ok(ReviewNames::default());
        }
        let id = destination["conversation_id"]
            .as_str()
            .ok_or(Failure::InvalidRequest)?;
        let mut members = match self.recipients(id, None).await {
            Ok(members) => members,
            Err(error) if error.ends_session() => return Err(error),
            Err(_) => return Ok(ReviewNames::default()),
        };
        members.remove(&self.account.identity.user_id);
        if direct && members.len() != 1 {
            return Ok(ReviewNames::default());
        }
        let peer_id = if direct {
            members.keys().next().cloned()
        } else {
            None
        };
        let members = members
            .into_values()
            .flatten()
            .filter(|name| !name.trim().is_empty())
            .map(|name| name.trim().chars().take(120).collect())
            .collect();
        Ok(ReviewNames { members, peer_id })
    }

    async fn horizon(
        &self,
        id: &str,
        destination: &mut Value,
    ) -> Result<(ReadHorizon, Option<String>)> {
        if id != "48:notes" {
            let (raw, state) = self.state(id).await?;
            set_chat_labels(destination, &raw);
            let latest = chatsvc::id_text(&raw["lastMessage"]["id"]).filter(|id| valid_id(id));
            return Ok((state.read, latest));
        }
        let page = ChatListing::new(self.session).messages(id, 20).await?;
        let last = page
            .messages
            .iter()
            .filter_map(|m| super::history::chat_row(id, m))
            .filter(|m| !m.deleted)
            .max_by_key(|m| m.created_at)
            .ok_or(Failure::NotFound)?;
        Ok((
            ReadHorizon {
                last_message_ms: last.created_at.timestamp_millis(),
                bookmark_message_set: true,
                ..Default::default()
            },
            Some(last.message_id),
        ))
    }

    pub async fn inspect(
        &self,
        action: &Intent,
        requested_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<Prepared> {
        use Intent::*;
        let scope = action.scope();
        scope.authorize(self.settings)?;
        self.account.check_sender(action, &scope)?;
        if let CreateChat(input) = action {
            return self.create_target(input).await;
        }
        if let MarkNotificationRead(input) = action {
            let mut page = Page::empty(1);
            self.notification(
                &Notification {
                    notification_id: input.notification_id.clone(),
                },
                &mut page,
            )
            .await?;
            let item = &page.output["notification"];
            if item["target"]["conversation_id"].as_str() != input.conversation_id.as_deref() {
                return Err(Failure::AccessDenied);
            }
            let actor = [&item["actor"], &item["app"]]
                .into_iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .find(|s| !s.is_empty())
                .map(|s| s.chars().take(120).collect::<String>());
            return Ok(Prepared {
                snapshot: json!({"notification_id":input.notification_id,"target":item["target"],"kind":item["kind"],"version":item["version"],"read":item["read"]}),
                activity: json!({"actor":actor,"time":item["time"],"excerpt":item["preview"]}),
                ..Default::default()
            });
        }
        let id = scope.id()?;
        let addr = if valid_channel(id) {
            Some(self.resolve(id, None).await?)
        } else {
            None
        };
        let mut p = Prepared {
            snapshot: json!({"conversation_id":id,"thread_root_id":scope.thread_root_id,"message_id":scope.message_id}),
            ..Default::default()
        };
        let mut chat = None;
        if let Some(addr) = &addr {
            p.snapshot["team_id"] = json!(addr.team.id);
            p.snapshot["team"] = json!(addr.team.display_name);
            p.snapshot["channel"] = json!(addr.channel.display_name);
        } else if id != "48:notes" && !matches!(action, MarkRead(_) | MarkUnread(_)) {
            let (raw, state) = self.state(id).await?;
            set_chat_labels(&mut p.snapshot, &raw);
            chat = Some(state);
        }
        if let SetChannelNotifications(input) = action {
            let prefs = self
                .notification_settings(addr.as_ref().ok_or(Failure::AccessDenied)?)
                .await?;
            let current = prefs.view(id);
            if current["version"] != input.expected_version {
                return Err(Failure::VersionConflict);
            }
            p.snapshot["visibility"] = json!("personal");
            p.snapshot["current"] = current;
            return Ok(p);
        }
        if let Some(msg) = scope.message_id.as_deref() {
            // Reuse the same checked conversation for the reply and its recipient label.
            let row = match chat {
                Some(state) => self.visible_chat_item(&state, msg).await?,
                None => self.exact(id, scope.root(), msg, addr.as_ref()).await?,
            };
            let ver = version(&row);
            if row.deleted != matches!(action, RestoreMessage(_)) {
                return Err(Failure::VersionConflict);
            }
            let expected = match action {
                EditMessage(a) => Some(&a.expected_version),
                DeleteMessage(a) | RestoreMessage(a) => Some(&a.expected_version),
                _ => None,
            };
            if let Some(expected) = expected {
                let me = &self.account.identity.user_id;
                let own = match action {
                    EditMessage(_) => teams_core::can_edit(&row, me),
                    DeleteMessage(_) => teams_core::can_delete(&row, me),
                    RestoreMessage(_) => row.sender_id.as_ref() == Some(me),
                    _ => false,
                };
                if !own || row.sender_application_id.is_some() {
                    return Err(Failure::AccessDenied);
                }
                if *expected != ver {
                    return Err(Failure::VersionConflict);
                }
            }
            if row.call_event_json.is_some() {
                return Err(Failure::UnsupportedContent);
            }
            p.snapshot["version"] = json!(ver);
            p.snapshot["sender_id"] = json!(row.sender_id);
            p.snapshot["sender"] = json!(row.sender_name);
            p.snapshot["created_at"] = json!(row.created_at);
            p.snapshot["subject"] = json!(row.subject);
            p.snapshot["excerpt"] = json!(
                store::plain_text(&row.body_html)
                    .chars()
                    .take(500)
                    .collect::<String>()
            );
            p.row = Some(row);
            match action {
                SaveMessage(_) | UnsaveMessage(_) => {
                    // A scoped save grant alone must never trigger a read of the private feed.
                    p.snapshot["visibility"] = json!("personal");
                    return Ok(p);
                }
                FollowThread(_) | UnfollowThread(_) => {
                    p.snapshot["visibility"] = json!("personal");
                    p.snapshot["follow_state"] = json!(self.follow_state(id, msg).await?);
                    return Ok(p);
                }
                PinMessage(_) | UnpinMessage(_) => {
                    let team = match &addr {
                        Some(addr) => Some(self.pin_team(addr).await?),
                        None => None,
                    };
                    let pin = self.find_pin(id, team.as_deref(), msg).await?;
                    p.snapshot["visibility"] = json!("shared");
                    p.snapshot["team_thread_id"] = json!(team);
                    p.snapshot["pinned"] = json!(pin.is_some());
                    p.snapshot["folder_id"] = json!(pin.and_then(|pin| pin.parent_id));
                    // Continue through recipient review for this shared change.
                }
                _ => {}
            }
        }
        if matches!(action, MarkRead(_) | MarkUnread(_)) {
            let (read, latest) = self.horizon(id, &mut p.snapshot).await?;
            if read.last_message_at().is_none() && p.row.is_none() {
                return Err(Failure::NotFound);
            }
            if matches!(action, MarkUnread(_)) && p.row.is_none() {
                let latest = latest.as_deref().ok_or(Failure::NotFound)?;
                let row = self.exact(id, None, latest, None).await?;
                if row.deleted || row.created_at.timestamp_millis() != read.last_message_ms {
                    return Err(Failure::TargetChanged);
                }
                p.snapshot["message_id"] = json!(row.message_id);
                p.snapshot["version"] = json!(version(&row));
                p.row = Some(row);
            }
            p.snapshot["last_message_id"] = json!(latest);
            p.snapshot["last_message_at"] = json!(read.last_message_at());
            p.snapshot["bookmark"] = json!(read.bookmark_ms);
            p.snapshot["consumed_until"] = json!(read.consumed_until_ms);
            p.read = Some(read);
            return Ok(p);
        }
        let members = self.recipients(id, addr.as_ref()).await?;
        match action {
            ForwardMessages(input) => self.prepare_forward(input, &mut p).await?,
            UploadFile(input) => {
                self.prepare_file(input, &mut p, addr.as_ref(), &members)
                    .await?
            }
            _ => {}
        }
        if let Some((text, mentions, images, _)) = action.content() {
            let mut retained = Vec::new();
            if let EditMessage(edit) = action {
                let row = p.row.as_ref().ok_or(Failure::NotFound)?;
                // PUT replaces properties. Decline any edit we cannot round-trip.
                if !teams_core::attachments(row).is_empty()
                    || !teams_core::images(row).is_empty()
                    || !teams_core::quotes(row).is_empty()
                    || row.body_html.to_ascii_lowercase().contains("<attachment")
                    || row.body_html.to_ascii_lowercase().contains("<blockquote")
                    || !matches!(row.links_json.as_str(), "" | "[]" | "null")
                    || row.importance != store::MessageImportance::Normal
                {
                    return Err(Failure::UnsupportedContent);
                }
                let original = teams_core::mentions(row);
                let users = teams_core::user_mention_inputs(row);
                if original.len() != users.len() {
                    return Err(Failure::UnsupportedContent);
                }
                if edit.mentions.is_none() {
                    for mention in users {
                        let teams_core::MentionTarget::User { user_id } = mention.target else {
                            return Err(Failure::UnsupportedContent);
                        };
                        retained.push(crate::operations::Mention {
                            user_id,
                            name: mention.text,
                        });
                    }
                }
            }
            let mut inputs = Vec::new();
            for entry in mentions.iter().chain(&retained) {
                let Some(name) = members.get(&entry.user_id) else {
                    return Err(Failure::AccessDenied);
                };
                if name.as_deref().is_some_and(|known| known != entry.name) {
                    return Err(Failure::TargetChanged);
                }
                inputs.push(teams_core::MentionInput::user(&entry.user_id, &entry.name));
            }
            if !retained.is_empty() {
                p.snapshot["preserved_mentions"] = json!(retained);
            }
            (p.html, p.mentions) =
                teams_core::apply_mentions(&teams_core::markdown_to_html(text), &inputs);
            if p.mentions.len() != inputs.len() || p.html.len() > 100 * 1024 {
                return Err(Failure::UnsupportedContent);
            }
            if !images.is_empty() {
                let pictures = images.to_vec();
                let (files, previews) =
                    tokio::task::spawn_blocking(move || media::outgoing(&pictures))
                        .await
                        .map_err(|_| Failure::UnsupportedContent)??;
                p.extras.images = files;
                p.snapshot["image_previews"] = json!(previews);
            }
            if scope.tool != "edit_message"
                && let Some(row) = &p.row
                && (!valid_channel(id) || scope.root().is_some())
                && teams_core::teams_quote(row).is_none()
            {
                return Err(Failure::UnsupportedContent);
            }
        }
        if scope.permission == crate::policy::Permission::Schedule {
            let solo = match action {
                ScheduleMessage(a) => a.require_self_only,
                UpdateScheduled(a) => a.require_self_only,
                _ => false,
            };
            if solo
                && (members.len() != 1
                    || !members.contains_key(&self.account.identity.user_id)
                    || addr.as_ref().is_some_and(|a| !a.direct_membership()))
            {
                return Err(Failure::TargetChanged);
            }
            self.prepare_schedule(action, &scope, &mut p, requested_at)
                .await?;
        }
        p.snapshot["recipients"] = json!(members);
        Ok(p)
    }
}

fn conversation(scope: &Scope) -> Result<ConversationRef> {
    let id = scope.id()?;
    Ok(if !valid_channel(id) {
        ConversationRef::chat(id)
    } else if let Some(root) = scope.root() {
        ConversationRef::channel_reply(id, root)
    } else {
        ConversationRef::channel_root(id)
    })
}
