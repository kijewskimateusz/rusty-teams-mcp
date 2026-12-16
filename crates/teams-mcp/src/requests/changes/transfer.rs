//! Bind both ends of a forward, or the storage and sharing destinations of
//! a file, to the proposal reviewed by the owner.
use std::collections::BTreeMap;

use chatsvc::{ConversationRef, Messages};
use graph::{MessageExtras, Recipient, UploadDestination, UploadedFile};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::send::still_allowed;
use super::{Address, Prepared, Reader, version};
use crate::error::{Failure, Result};
use crate::manager::journal::Record;
use crate::operations::{Forward, Upload, hash};
use crate::profile::valid_channel;
use crate::requests::{valid_id, verify};

pub(super) struct Forwarding {
    pub source: String,
    pub ids: Vec<String>,
}

impl Forwarding {
    /// The caller has already looked up the acknowledged ID in 48:notes
    /// and verified the author. A different thread requires evidence from
    /// the forwarded references or the known Teams notes stream alias.
    pub(super) fn notes_copy_matches(&self, thread: &str, copy: &store::MessageRecord) -> bool {
        let refs = teams_core::forwards(copy);
        if refs.is_empty() {
            return chatsvc::realtime::is_notes_stream(thread);
        }
        refs.len() == self.ids.len()
            && refs.iter().zip(&self.ids).all(|(item, id)| {
                item.message_id == *id
                    && match item.conversation_id.as_deref() {
                        Some(source) => {
                            source == self.source
                                || (self.source == "48:notes"
                                    && chatsvc::realtime::is_notes_stream(source))
                        }
                        None => chatsvc::realtime::is_notes_stream(thread),
                    }
            })
    }
}

pub(super) struct Attachment {
    destination: UploadDestination,
    name: String,
    bytes: Vec<u8>,
    recipients: Vec<Recipient>,
    channel: Option<Address>,
}

fn markdown(text: Option<&str>) -> Result<String> {
    let html = text
        .filter(|v| !v.is_empty())
        .map(teams_core::markdown_to_html)
        .unwrap_or_default();
    if html.len() > 100 * 1024 {
        return Err(Failure::UnsupportedContent);
    }
    Ok(html)
}

fn drive_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 512
        && id != "."
        && id != ".."
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.!+=".contains(&b))
}

pub(super) fn attachment_digest(id: &str, name: &str) -> String {
    hash(json!([id, name]).to_string())
}

impl Reader<'_> {
    pub(super) async fn prepare_forward(&self, input: &Forward, p: &mut Prepared) -> Result<()> {
        let source = &input.source_conversation_id;
        let addr = if valid_channel(source) {
            Some(self.resolve(source, None).await?)
        } else {
            None
        };
        let root = input
            .source_thread_root_id
            .as_deref()
            .filter(|r| !input.message_ids.iter().any(|id| id == r));
        let mut rows = Vec::new();
        for msg in &input.message_ids {
            let row = self.exact(source, root, msg, addr.as_ref()).await?;
            if row.deleted {
                return Err(Failure::NotFound);
            }
            if row.call_event_json.is_some() {
                return Err(Failure::UnsupportedContent);
            }
            rows.push(row);
        }
        rows.sort_by_key(|r| r.created_at);
        let preview: Vec<_> = rows
            .iter()
            .map(|row| {
                let files: Vec<_> = teams_core::files(row).into_iter().map(|f| f.name).collect();
                json!({"message_id":row.message_id,"thread_root_id":row.reply_to_id,
                "sender_id":row.sender_id,"sender":row.sender_name,"created_at":row.created_at,
                "version":version(row),"subject":row.subject,"files":files,
                "excerpt":teams_core::copy_text(row).chars().take(1000).collect::<String>()})
            })
            .collect();
        p.snapshot["source"] = json!({"conversation_id":source,
            "team_id":addr.as_ref().map(|a|&a.team.id),"messages":preview});
        p.html = markdown(input.comment.as_deref())?;
        p.forward = Some(Forwarding {
            source: root.map_or_else(
                || source.clone(),
                |root| ConversationRef::channel_reply(source, root).conversation_id(),
            ),
            ids: rows.into_iter().map(|r| r.message_id).collect(),
        });
        Ok(())
    }

    pub(super) async fn prepare_file(
        &self,
        input: &Upload,
        p: &mut Prepared,
        addr: Option<&Address>,
        members: &BTreeMap<String, Option<String>>,
    ) -> Result<()> {
        let bytes = input.bytes()?;
        let graph = self.graph();
        let mut recipients = Vec::new();
        let destination = if let Some(addr) = addr {
            let folder = graph
                .channel_files_folder(&addr.team.id, &addr.channel.id)
                .await?;
            if !drive_id(&folder.drive_id) || !drive_id(&folder.item_id) {
                return Err(Failure::TargetChanged);
            }
            p.snapshot["storage"] = json!({"kind":"channel_folder","drive_id":folder.drive_id,"folder_id":folder.item_id});
            UploadDestination::Folder(folder)
        } else {
            if self
                .account
                .name
                .as_deref()
                .is_none_or(|name| name.trim().is_empty())
            {
                return Err(Failure::IdentityUnverified);
            }
            for id in members
                .keys()
                .filter(|id| !id.eq_ignore_ascii_case(&self.account.identity.user_id))
            {
                if !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
                    return Err(Failure::UnsupportedContent);
                }
                recipients.push(Recipient::ObjectId(id.clone()));
            }
            if input.conversation_id != "48:notes" && recipients.is_empty() {
                return Err(Failure::TargetChanged);
            }
            p.snapshot["storage"] = json!({"kind":"onedrive_chat_files","other_members":"read"});
            UploadDestination::ChatFiles
        };
        let name = graph.available_file_name(&destination, &input.name).await?;
        p.snapshot["file"] = json!({"name":name,"size":bytes.len(),"sha256":hash(&bytes)});
        p.html = markdown(input.text.as_deref())?;
        p.upload = Some(Attachment {
            destination,
            name,
            bytes,
            recipients,
            channel: addr.cloned(),
        });
        Ok(())
    }

    async fn check_file_destination(
        &self,
        p: &Prepared,
        file: &Attachment,
        record: &Record,
        generation: &CancellationToken,
    ) -> Result<()> {
        still_allowed(record, generation)?;
        let id = record.scope.id()?;
        let members = self.recipients(id, file.channel.as_ref()).await?;
        if json!(members) != p.snapshot["recipients"] {
            return Err(Failure::TargetChanged);
        }
        if let Some(addr) = &file.channel {
            let current = self.resolve(id, Some(&addr.team.id)).await?;
            let folder = self
                .graph()
                .channel_files_folder(&current.team.id, id)
                .await?;
            if UploadDestination::Folder(folder) != file.destination {
                return Err(Failure::TargetChanged);
            }
            if let Some(root) = record.scope.thread_root_id.as_deref() {
                let post = self.channel_item(&current, None, root).await?;
                if post.deleted || p.snapshot["version"] != version(&post) {
                    return Err(Failure::TargetChanged);
                }
            }
        } else {
            self.chat_state(id).await?;
        }
        if verify(self.session).await?.identity != self.account.identity {
            return Err(Failure::IdentityMismatch);
        }
        still_allowed(record, generation)
    }

    async fn post_file(
        &self,
        p: &Prepared,
        file: &Attachment,
        uploaded: &UploadedFile,
        record: &Record,
        generation: &CancellationToken,
    ) -> Result<String> {
        let graph = self.graph();
        let id = record.scope.id()?;
        let mut reference = uploaded.reference().ok_or(Failure::UnsupportedContent)?;
        if !valid_id(&reference.attachment_id) {
            return Err(Failure::UnsupportedContent);
        }
        reference.content_url = session::trusted_url::drive_file_url(&reference.content_url)
            .ok_or(Failure::UnsupportedContent)?;
        self.check_file_destination(p, file, record, generation)
            .await?;
        if let Some(addr) = &file.channel {
            let extras = MessageExtras {
                files: vec![reference],
                ..Default::default()
            };
            let sent = match record.scope.thread_root_id.as_deref() {
                Some(root) => {
                    graph
                        .reply_to_channel_message(&addr.team.id, id, root, &p.html, &[], &extras)
                        .await?
                }
                None => {
                    graph
                        .send_channel_message(&addr.team.id, id, &p.html, None, &[], &extras)
                        .await?
                }
            };
            if sent
                .reply_to_id
                .as_ref()
                .is_some_and(|r| Some(r) != record.scope.thread_root_id.as_ref())
            {
                return Err(Failure::DeliveryUnknown);
            }
            return Ok(sent.id);
        }
        if !file.recipients.is_empty() {
            if let Some(link) = graph
                .share_item(uploaded, &file.recipients)
                .await
                .map_err(|_| Failure::AccessDenied)?
            {
                reference.content_url = session::trusted_url::drive_file_url(&link)
                    .ok_or(Failure::UnsupportedContent)?;
            }
            self.check_file_destination(p, file, record, generation)
                .await?;
        }
        let properties = teams_core::message_properties(
            None,
            &[],
            None,
            &teams_core::files_property(&[reference]),
        )
        .ok_or(Failure::UnsupportedContent)?;
        let name = self
            .account
            .name
            .as_deref()
            .ok_or(Failure::IdentityUnverified)?;
        still_allowed(record, generation)?;
        Ok(Messages::new(self.session)
            .post_message_with_id(
                &ConversationRef::chat(id),
                &p.html,
                name,
                &properties,
                &record.client_id,
            )
            .await?)
    }

    pub(super) async fn send_file(
        &self,
        p: &Prepared,
        record: &Record,
        generation: &CancellationToken,
    ) -> Result<(String, String)> {
        let file = p.upload.as_ref().ok_or(Failure::InvalidRequest)?;
        let graph = self.graph();
        let pending = graph
            .begin_small_upload(&file.destination, &file.name)
            .await?;
        still_allowed(record, generation)?;
        let uploaded = pending
            .finish(&file.bytes)
            .await
            .map_err(|_| Failure::DeliveryUnknown)?;
        if uploaded.name != file.name
            || !drive_id(&uploaded.item_id)
            || !drive_id(&uploaded.drive_id)
            || uploaded.etag.is_empty()
            || uploaded.etag.chars().any(char::is_control)
        {
            return Err(Failure::DeliveryUnknown);
        }
        let result = self.post_file(p, file, &uploaded, record, generation).await;
        // A message might exist after a network failure. Never break its link.
        // On a definite rejection only remove our own unchanged revision.
        if let Err(failure) = result {
            if !matches!(
                failure,
                Failure::AccessDenied
                    | Failure::InvalidRequest
                    | Failure::NotFound
                    | Failure::TargetChanged
                    | Failure::UnsupportedContent
                    | Failure::RateLimited
            ) || still_allowed(record, generation).is_err()
                || !verify(self.session)
                    .await
                    .is_ok_and(|account| account.identity == self.account.identity)
                || still_allowed(record, generation).is_err()
                || graph.discard_unchanged_upload(&uploaded).await.is_err()
            {
                return Err(Failure::DeliveryUnknown);
            }
            return Err(failure);
        }
        let reference = uploaded.reference().ok_or(Failure::DeliveryUnknown)?;
        Ok((
            result?,
            attachment_digest(&reference.attachment_id, &file.name),
        ))
    }
}
