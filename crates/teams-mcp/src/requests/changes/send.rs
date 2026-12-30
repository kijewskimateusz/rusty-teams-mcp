use chatsvc::{
    ActivityFeed, ChatListing, Conversations, Messages, Pins, ThreadMembers, read_horizon,
};
use chrono::Utc;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::{Prepared, conversation, version};
use crate::error::{Failure, Result};
use crate::manager::journal::{Receipt, Record, State};
use crate::operations::{Intent, Scope, hash};
use crate::policy::Permission;
use crate::profile::{valid_channel, valid_chat};
use crate::requests::{Reader, valid_id};

fn edited_content(html: &str, subject: Option<&str>) -> String {
    let plain = store::plain_text(html);
    hash(
        json!([
            plain.split_whitespace().collect::<Vec<_>>(),
            subject.unwrap_or_default()
        ])
        .to_string(),
    )
}

fn current_reaction(row: &store::MessageRecord, me: &str, emoji: &str) -> bool {
    let keys = chatsvc::reaction_keys(emoji);
    teams_core::reactions(row).iter().any(|r| {
        r.user_id.as_deref() == Some(me)
            && (r.reaction_type == emoji
                || keys.contains(&r.reaction_type)
                || chatsvc::reaction_key(&r.reaction_type).is_some_and(|k| keys.contains(&k)))
    })
}

pub(super) fn still_allowed(record: &Record, generation: &CancellationToken) -> Result<()> {
    // The start deadline was enforced when execution began. Recheck access at every step.
    if record.state != State::Executing || generation.is_cancelled() {
        return Err(Failure::RequestCancelled);
    }
    Ok(())
}

impl Reader<'_> {
    /// Only entered after committing the executing state. No speculative retry.
    pub async fn dispatch(
        &self,
        action: &Intent,
        p: &Prepared,
        record: &mut Record,
        generation: &CancellationToken,
        stage: &mut crate::manager::Stage,
    ) -> Result<Receipt> {
        use Intent::*;
        let me = &self.account.identity.user_id;
        let scope = &record.scope;
        still_allowed(record, generation)?;
        let mut receipt = Receipt::default();
        if let CreateChat(input) = action {
            let mut ids = vec![me.to_string()];
            ids.extend(input.user_ids.iter().cloned());
            let threads = ThreadMembers::new(self.session);
            let id = if let Some(id) = p.snapshot["existing_chat"].as_str() {
                receipt.unchanged = true;
                id.to_owned()
            } else if ids.len() == 2 {
                threads.create_one_to_one(&ids).await?
            } else {
                threads.create_group(&ids, input.topic.as_deref()).await?
            };
            if !valid_chat(&id) || id == "48:notes" {
                return Err(Failure::DeliveryUnknown);
            }
            receipt.conversation_id = Some(id);
            return Ok(receipt);
        }
        if let MarkNotificationRead(input) = action {
            if p.snapshot["read"] == true {
                receipt.unchanged = true;
            } else {
                ActivityFeed::new(self.session)
                    .mark_read(&input.notification_id)
                    .await?;
            }
            return Ok(receipt);
        }
        let id = scope.id()?;
        let msg = scope.message_id.as_deref().unwrap_or_default();
        let target = conversation(scope)?;
        let service = Messages::new(self.session).without_write_retries();
        let conversations = Conversations::new(self.session);
        match action {
            ScheduleMessage(_) | UpdateScheduled(_) | CancelScheduled(_) => {
                return self.dispatch_schedule(action, p, record, generation).await;
            }
            SetChannelNotifications(input) => {
                let current = &p.snapshot["current"];
                if current["level"] == json!(input.level)
                    && current["include_replies"] == input.include_replies
                {
                    receipt.unchanged = true;
                } else {
                    conversations
                        .set_channel_notifications(
                            id,
                            chatsvc::ChannelNotifications {
                                level: input.level.into(),
                                include_replies: input.include_replies,
                            },
                        )
                        .await?;
                }
                return Ok(receipt);
            }
            WriteMessage(_) | ReplyToMessage(_) | PostToChannel(_) => {
                let sent = self.send_content(action, p, record, generation).await?;
                if !valid_id(&sent) {
                    return Err(Failure::DeliveryUnknown);
                }
                receipt.message_id = Some(sent);
            }
            ForwardMessages(_) => {
                let forward = p.forward.as_ref().ok_or(Failure::InvalidRequest)?;
                let result = service
                    .forward_messages_with_id(
                        &forward.source,
                        id,
                        &forward.ids,
                        &p.html,
                        &record.client_id,
                    )
                    .await?;
                if !valid_id(&result.message_id)
                    || (forward.source == id && forward.ids.contains(&result.message_id))
                {
                    return Err(Failure::DeliveryUnknown);
                }
                if result.thread_id != id {
                    // Private notes also have a service-specific stream ID. Never
                    // use that untrusted return value to select a conversation.
                    if id != "48:notes" {
                        return Err(Failure::DeliveryUnknown);
                    }
                    let copy = self
                        .chat_item(id, &result.message_id)
                        .await
                        .map_err(|_| Failure::DeliveryUnknown)?;
                    if copy.deleted
                        || copy.sender_id.as_ref() != Some(me)
                        || copy.sender_application_id.is_some()
                        || !forward.notes_copy_matches(&result.thread_id, &copy)
                    {
                        return Err(Failure::DeliveryUnknown);
                    }
                    receipt.message_id = Some(copy.message_id.clone());
                    receipt.version = Some(version(&copy));
                    return Ok(receipt);
                }
                receipt.message_id = Some(result.message_id);
            }
            UploadFile(_) => {
                let (sent, attachment) = self.send_file(p, record, generation, stage).await?;
                receipt.expected_attachment = Some(attachment);
                if !valid_id(&sent) {
                    return Err(Failure::DeliveryUnknown);
                }
                receipt.message_id = Some(sent);
            }
            AddReaction(input) | RemoveReaction(input) => {
                let adding = matches!(action, AddReaction(_));
                receipt.reaction_hashes = chatsvc::reaction_keys(&input.emoji)
                    .into_iter()
                    .chain(std::iter::once(input.emoji.clone()))
                    .map(hash)
                    .collect();
                let row = p.row.as_ref().ok_or(Failure::NotFound)?;
                if current_reaction(row, me, &input.emoji) == adding {
                    receipt.unchanged = true;
                } else if adding {
                    let key = chatsvc::reaction_key(&input.emoji).ok_or(Failure::InvalidRequest)?;
                    service.set_emotion(&target, msg, &key).await?;
                } else {
                    let keys = chatsvc::reaction_keys(&input.emoji);
                    let keys: Vec<_> = keys.iter().map(String::as_str).collect();
                    service.unset_emotions(&target, msg, &keys).await?;
                }
            }
            EditMessage(input) => {
                let row = p.row.as_ref().ok_or(Failure::NotFound)?;
                let subject = input.subject.as_deref().or(row.subject.as_deref());
                let content = teams_core::chatsvc_mention_html(&p.html, &p.mentions);
                let mentions =
                    teams_core::mention_entries(&p.mentions).ok_or(Failure::UnsupportedContent)?;
                receipt.expected_edit = Some(edited_content(&content, subject));
                let encoded = (!mentions.is_empty()).then(|| Value::Array(mentions).to_string());
                service
                    .edit_message_with_mentions(&target, msg, &content, encoded.as_deref(), subject)
                    .await?;
            }
            DeleteMessage(_) => service.soft_delete_message(&target, msg).await?,
            RestoreMessage(_) => service.undelete_message(&target, msg).await?,
            SaveMessage(_) | UnsaveMessage(_) => {
                let root = scope.thread_root_id.as_deref().unwrap_or(msg);
                service
                    .set_saved(id, root, msg, matches!(action, SaveMessage(_)))
                    .await?;
                // This PUT is authoritative. There is no local saved list to refresh.
                return Ok(receipt);
            }
            PinMessage(_) | UnpinMessage(_) => {
                let pinned = matches!(action, PinMessage(_));
                if p.snapshot["pinned"] == pinned {
                    receipt.unchanged = true;
                } else if valid_channel(id) {
                    let team = p.snapshot["team_thread_id"]
                        .as_str()
                        .ok_or(Failure::TargetChanged)?;
                    Pins::with_skype_token(self.session)
                        .set_post_pinned(team, id, msg, pinned)
                        .await?;
                } else if pinned {
                    Pins::new(self.session).pin_message(id, msg).await?;
                } else {
                    Pins::new(self.session)
                        .unpin_message(id, msg, p.snapshot["folder_id"].as_str())
                        .await?;
                }
            }
            FollowThread(_) | UnfollowThread(_) => {
                let follow = matches!(action, FollowThread(_));
                let requested = if follow {
                    "explicit_follow"
                } else {
                    "explicit_unfollow"
                };
                if p.snapshot["follow_state"] == requested {
                    receipt.unchanged = true;
                } else {
                    service
                        .set_post_follow_metadata(me, id, msg, follow)
                        .await?;
                    still_allowed(record, generation).map_err(|_| Failure::DeliveryUnknown)?;
                    service
                        .set_post_follow_annotation(id, msg, follow)
                        .await
                        .map_err(|_| Failure::DeliveryUnknown)?;
                }
            }
            MarkRead(_) => {
                let read = p.read.as_ref().ok_or(Failure::NotFound)?;
                let now = Utc::now();
                let last = read.last_message_at().ok_or(Failure::NotFound)?;
                conversations
                    .set_read_horizon(id, &read_horizon::read_up_to(last, now))
                    .await?;
                if valid_chat(id) && (id == "48:notes" || read.bookmark_message_set) {
                    still_allowed(record, generation).map_err(|_| Failure::DeliveryUnknown)?;
                    conversations
                        .set_read_bookmark(id, &read_horizon::cleared_bookmark(now))
                        .await
                        .map_err(|_| Failure::DeliveryUnknown)?;
                }
                return Ok(receipt);
            }
            MarkUnread(_) => {
                let row = p.row.as_ref().ok_or(Failure::NotFound)?;
                let bookmark =
                    read_horizon::bookmark_at(row.created_at, &row.message_id, Utc::now());
                conversations.set_read_bookmark(id, &bookmark).await?;
                return Ok(receipt);
            }
            MarkNotificationRead(_) | CreateChat(_) => unreachable!(),
        }
        receipt.cache_pending = true;
        Ok(receipt)
    }

    async fn send_content(
        &self,
        action: &Intent,
        p: &Prepared,
        record: &Record,
        generation: &CancellationToken,
    ) -> Result<String> {
        let scope = &record.scope;
        let id = scope.id()?;
        if valid_channel(id) && scope.root().is_none() {
            let team = p.snapshot["team_id"]
                .as_str()
                .ok_or(Failure::TargetChanged)?;
            let graph = self.graph();
            let sent = if let Some(root) = &scope.message_id {
                graph
                    .reply_to_channel_message(team, id, root, &p.html, &p.mentions, &p.extras)
                    .await?
            } else if let Intent::PostToChannel(post) = action {
                graph
                    .send_channel_message(
                        team,
                        id,
                        &p.html,
                        post.subject.as_deref(),
                        &p.mentions,
                        &p.extras,
                    )
                    .await?
            } else {
                return Err(Failure::InvalidRequest);
            };
            if sent
                .reply_to_id
                .as_ref()
                .is_some_and(|r| Some(r) != scope.message_id.as_ref())
            {
                return Err(Failure::DeliveryUnknown);
            }
            return Ok(sent.id);
        }
        let target = conversation(scope)?;
        let name = self.account.sender_name()?;
        let quote = p
            .row
            .as_ref()
            .map(|row| teams_core::teams_quote(row).ok_or(Failure::UnsupportedContent))
            .transpose()?;
        let properties =
            teams_core::message_properties(quote.as_ref(), &p.mentions, None, &json!([]))
                .ok_or(Failure::UnsupportedContent)?;
        // A stored inline image can outlive a cancelled message.
        let check_access = |uploaded: bool| {
            still_allowed(record, generation).map_err(|error| {
                if uploaded {
                    Failure::DeliveryUnknown
                } else {
                    error
                }
            })
        };
        let mut uploads = Vec::new();
        for img in &p.extras.images {
            check_access(!uploads.is_empty())?;
            let file = teams_core::image_file_name(img);
            uploads.push(
                chatsvc::ams::Ams::new(self.session)
                    .upload_image(&target.conversation_id(), &img.bytes, &file)
                    .await?,
            );
        }
        let body = teams_core::with_ams_images(&p.html, &uploads);
        let html = format!(
            "{}{}",
            quote.map(|q| q.html).unwrap_or_default(),
            teams_core::chatsvc_mention_html(&body, &p.mentions)
        );
        check_access(!uploads.is_empty())?;
        Ok(Messages::new(self.session)
            .post_message_with_id(&target, &html, name, &properties, &record.client_id)
            .await?)
    }

    /// The client-generated ID provides evidence for a lost Chat Service response.
    /// A matching timestamp, body or author alone can never confirm delivery.
    pub async fn confirm(&self, record: &mut Record) -> Result<()> {
        let scope = &record.scope;
        let id = scope.id()?;
        if record.state == State::Unknown {
            if scope.permission == Permission::Schedule {
                return self.confirm_schedule(record).await;
            }
            if !matches!(scope.permission, Permission::Send | Permission::Forward)
                || (valid_channel(id) && scope.root().is_none())
            {
                return Ok(());
            }
            let page = ChatListing::new(self.session)
                .messages(&conversation(scope)?.conversation_id(), 50)
                .await?;
            let mut found = page
                .messages
                .iter()
                .filter(|m| {
                    chatsvc::id_text(&m["clientmessageid"]).as_deref() == Some(&record.client_id)
                })
                .filter_map(|m| super::super::history::chat_row(id, m))
                .filter(|m| {
                    !m.deleted
                        && m.sender_application_id.is_none()
                        && m.sender_id.as_ref() == Some(&self.account.identity.user_id)
                });
            let Some(row) = found.next() else {
                return Ok(());
            };
            if found.next().is_some() {
                return Ok(());
            }
            record.state = State::Succeeded;
            record.error = None;
            record.receipt.message_id = Some(row.message_id.clone());
            record.receipt.version = Some(version(&row));
            record.receipt.cache_pending = false;
            return Ok(());
        }
        if !record.receipt.cache_pending {
            return Ok(());
        }
        let mut target: Scope = scope.clone();
        if let Some(sent) = &record.receipt.message_id {
            target.message_id = Some(sent.clone());
            if valid_channel(id) && target.thread_root_id.is_none() {
                target.thread_root_id = Some(sent.clone());
            }
        }
        let addr = if valid_channel(id) {
            Some(self.resolve(id, None).await?)
        } else {
            None
        };
        let msg = target
            .message_id
            .as_deref()
            .ok_or(Failure::InvalidRequest)?;
        let row = self.exact(id, target.root(), msg, addr.as_ref()).await?;
        if row.deleted != (scope.permission == Permission::Delete) {
            return Err(Failure::TargetChanged);
        }
        if matches!(
            scope.permission,
            Permission::Send
                | Permission::Forward
                | Permission::Upload
                | Permission::Edit
                | Permission::Restore
        ) && row.sender_id.as_ref() != Some(&self.account.identity.user_id)
        {
            return Err(Failure::TargetChanged);
        }
        if let Some(expected) = &record.receipt.expected_attachment
            && !teams_core::attachments(&row).iter().any(|a| {
                a.is_file()
                    && a.id
                        .as_deref()
                        .zip(a.name.as_deref())
                        .is_some_and(|(id, name)| {
                            super::transfer::attachment_digest(id, name) == *expected
                        })
            })
        {
            return Err(Failure::TargetChanged);
        }
        if let Some(expected) = &record.receipt.expected_edit
            && edited_content(&row.body_html, row.subject.as_deref()) != *expected
        {
            return Err(Failure::TargetChanged);
        }
        if scope.permission == Permission::Pin {
            let team = match &addr {
                Some(addr) => Some(self.pin_team(addr).await?),
                None => None,
            };
            let pinned = self.find_pin(id, team.as_deref(), msg).await?.is_some();
            if pinned != (scope.tool == "pin_message") {
                return Err(Failure::TargetChanged);
            }
        }
        if scope.permission == Permission::Follow {
            let requested = if scope.tool == "follow_thread" {
                "explicit_follow"
            } else {
                "explicit_unfollow"
            };
            if self.follow_state(id, msg).await? != requested {
                return Err(Failure::TargetChanged);
            }
        }
        if scope.permission == Permission::React {
            let mine = teams_core::reactions(&row).iter().any(|r| {
                r.user_id.as_ref() == Some(&self.account.identity.user_id)
                    && [
                        Some(r.reaction_type.clone()),
                        chatsvc::reaction_key(&r.reaction_type),
                    ]
                    .into_iter()
                    .flatten()
                    .any(|key| record.receipt.reaction_hashes.contains(&hash(key)))
            });
            if mine != (scope.tool == "add_reaction") {
                return Err(Failure::TargetChanged);
            }
        }
        record.receipt.version = Some(version(&row));
        record.receipt.cache_pending = false;
        Ok(())
    }
}
