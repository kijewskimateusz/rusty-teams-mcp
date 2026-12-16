//! Point reads on freshly verified messages. No raw horizon, file URL or HTML
//! returned by a provider crosses the MCP boundary.
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chatsvc::{Receipts, TranslateRequest, TranslationStatus, TranslationTrigger, Translator};
use rmcp::schemars;
use serde::Deserialize;
use serde_json::json;
use store::MessageRecord;
use teams_core::{AttachmentInfo, ReceiptState};

use super::catalog::Address;
use super::history::cleared;
use super::view::version;
use super::{Key, Page, Reader, valid_channel, valid_chat, valid_id};
use crate::error::{Failure, Result};
use crate::operations::{MAX_FILE_BYTES, hash};

#[derive(Clone, PartialEq, Eq, Hash, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReceiptRequest {
    pub conversation_id: String,
    pub message_id: String,
}

#[derive(Clone, PartialEq, Eq, Hash, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Translate {
    pub conversation_id: String,
    pub message_id: String,
    /// Required for channels, equal to message_id for a root post.
    pub thread_root_id: Option<String>,
    /// Language or locale such as pl, en-GB or zh-TW.
    pub to_language: String,
}

#[derive(Clone, PartialEq, Eq, Hash, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Download {
    pub conversation_id: String,
    pub message_id: String,
    /// Required for channels, equal to message_id for a root post.
    pub thread_root_id: Option<String>,
    /// Copy the opaque file_id from the message's attachments.
    pub file_id: String,
}

fn validate_address(id: &str, msg: &str, root: Option<&str>) -> Result<()> {
    if !valid_id(msg) || root.is_some_and(|r| !valid_id(r)) || valid_chat(id) && root.is_some() {
        return Err(Failure::InvalidRequest);
    }
    if valid_channel(id) && root.is_none() {
        return Err(Failure::ThreadRootRequired);
    }
    Ok(())
}

impl Download {
    pub(super) fn validate(&self) -> Result<()> {
        if self.file_id.len() != 64 || !self.file_id.bytes().all(|c| c.is_ascii_hexdigit()) {
            return Err(Failure::InvalidRequest);
        }
        validate_address(
            &self.conversation_id,
            &self.message_id,
            self.thread_root_id.as_deref(),
        )
    }
}

impl Translate {
    pub(super) fn validate(&self) -> Result<()> {
        let mut parts = self.to_language.split(['-', '_']);
        let lang = parts.next().unwrap_or_default();
        if self.to_language.len() > 35
            || !(2..=3).contains(&lang.len())
            || !lang.bytes().all(|c| c.is_ascii_alphabetic())
            || parts.any(|part| {
                !(2..=8).contains(&part.len()) || !part.bytes().all(|c| c.is_ascii_alphanumeric())
            })
        {
            return Err(Failure::InvalidRequest);
        }
        validate_address(
            &self.conversation_id,
            &self.message_id,
            self.thread_root_id.as_deref(),
        )
    }
}

pub(super) fn file_id(
    row: &MessageRecord,
    revision: &str,
    index: usize,
    item: &AttachmentInfo,
) -> Option<String> {
    if !item.is_file() || item.name.as_deref()?.trim().is_empty() {
        return None;
    }
    let url = session::trusted_url::drive_file_url(item.url.as_deref()?)?;
    Some(hash(
        json!([
            row.conversation_id,
            row.reply_to_id,
            row.message_id,
            revision,
            index,
            item.id,
            url
        ])
        .to_string(),
    ))
}

impl Reader<'_> {
    async fn source(
        &self,
        id: &str,
        msg: &str,
        root: Option<&str>,
        page: &Page,
    ) -> Result<(MessageRecord, Option<Address>)> {
        let parent = root.filter(|r| *r != msg);
        if Key(id.into(), parent.map(str::to_owned), msg.into()).hidden(&page.deleted) {
            return Err(Failure::NotFound);
        }
        let addr = if valid_channel(id) {
            Some(self.resolve(id, None).await?)
        } else {
            None
        };
        let row = self.exact(id, parent, msg, addr.as_ref()).await?;
        if row.deleted {
            return Err(Failure::NotFound);
        }
        Ok((row, addr))
    }

    pub(super) async fn receipts(&self, input: &ReceiptRequest, page: &mut Page) -> Result<()> {
        let id = &input.conversation_id;
        let msg = &input.message_id;
        let me = &self.account.identity.user_id;
        let mut state = ReceiptState::Unknown;
        if id != "48:notes" && !Key(id.clone(), None, msg.clone()).hidden(&page.deleted) {
            let (raw, chat) = self.state(id).await?;
            page.observe(&chat);
            let row = self.chat_item(id, msg).await?;
            if cleared(&chat, &row) {
                return Err(Failure::NotFound);
            }
            if !row.deleted
                && row
                    .sender_id
                    .as_ref()
                    .is_some_and(|s| s.eq_ignore_ascii_case(me))
                && row.sender_application_id.is_none()
            {
                let meeting = teams_core::native::chat_type(&raw) == Some("meeting");
                let horizons = Receipts::new(self.session).consumption_horizons(id).await?;
                let mut members = Vec::new();
                if !horizons.is_empty() {
                    let info = chatsvc::aggregator_chat(self.session, id).await?;
                    if info["id"] != *id {
                        return Err(Failure::TargetChanged);
                    }
                    members = teams_core::native::aggregator_members(&info)
                        .into_iter()
                        .map(|m| store::MemberRecord {
                            user_id: Some(m.user_id),
                            display_name: m.name.unwrap_or_default(),
                        })
                        .collect();
                }
                state = teams_core::message_receipts(me, &row, horizons, &members, meeting);
            }
        }
        let (status, readers, total) = match state {
            ReceiptState::Read {
                readers,
                total_others,
            } => ("read", readers, Some(total_others)),
            ReceiptState::Sent => ("sent", Vec::new(), None),
            ReceiptState::Unknown => ("unknown", Vec::new(), None),
        };
        let readers: Vec<_> = readers
            .into_iter()
            .map(|r| json!({"name":r.name,"at":r.at}))
            .collect();
        page.output = json!({"conversation_id":id,"message_id":msg,"state":status,"readers":readers,"total_others":total});
        Ok(())
    }

    pub(super) async fn translate(&self, input: &Translate, page: &mut Page) -> Result<()> {
        let id = &input.conversation_id;
        let msg = &input.message_id;
        let root = input.thread_root_id.as_deref();
        let (row, addr) = self.source(id, msg, root, page).await?;
        if row.call_event_json.is_some() {
            return Err(Failure::UnsupportedContent);
        }
        let translator = Translator::new(self.session);
        let lang = match input.to_language.to_ascii_lowercase().as_str() {
            "zh-cht" | "zh-chs" => input.to_language.to_ascii_lowercase(),
            _ => chatsvc::language_code(&input.to_language),
        };
        let requests = [TranslateRequest::new(msg)];
        let trigger = TranslationTrigger::OnDemand;
        let result = if let Some(addr) = &addr {
            translator
                .translate_channel(
                    &addr.team.id,
                    id,
                    root.unwrap_or(msg),
                    &lang,
                    &requests,
                    &trigger,
                )
                .await?
        } else {
            translator
                .translate_chat(id, &lang, &requests, &trigger)
                .await?
        };
        let [answer] = result.as_slice() else {
            return Err(Failure::CapabilityUnavailable);
        };
        if answer.message_id != *msg {
            return Err(Failure::TargetChanged);
        }
        let (status, text, subject) = match answer.status {
            TranslationStatus::Done => (
                "translated",
                answer.content_html.as_deref().unwrap_or_default(),
                answer.subject.as_deref(),
            ),
            TranslationStatus::NotNeeded => {
                ("not_needed", row.body_html.as_str(), row.subject.as_deref())
            }
            TranslationStatus::MessageNotFound => return Err(Failure::NotFound),
            TranslationStatus::VersionNotFound => return Err(Failure::VersionConflict),
            TranslationStatus::LanguageDetectionFailed => return Err(Failure::UnsupportedContent),
            TranslationStatus::Failed => return Err(Failure::CapabilityUnavailable),
        };
        let current = self
            .exact(id, root.filter(|r| *r != msg), msg, addr.as_ref())
            .await?;
        if current.deleted || version(&current) != version(&row) {
            return Err(Failure::VersionConflict);
        }
        page.output = json!({"conversation_id":id,"thread_root_id":root,"message_id":msg,
            "to_language":lang,"status":status,"text":store::plain_text(text),
            "subject":subject.map(store::plain_text),"title":answer.title.as_deref().map(store::plain_text),"version":version(&row)});
        Ok(())
    }

    pub(super) async fn download(&self, input: &Download, page: &mut Page) -> Result<()> {
        let id = &input.conversation_id;
        let msg = &input.message_id;
        let root = input.thread_root_id.as_deref();
        let (row, addr) = self.source(id, msg, root, page).await?;
        let revision = version(&row);
        let file = teams_core::attachments(&row)
            .into_iter()
            .enumerate()
            .find(|(i, a)| file_id(&row, &revision, *i, a).as_ref() == Some(&input.file_id))
            .map(|(_, a)| a)
            .ok_or(Failure::NotFound)?;
        let url = file
            .url
            .as_deref()
            .and_then(session::trusted_url::drive_file_url)
            .ok_or(Failure::NotFound)?;
        let graph = self.graph();
        let item = graph.resolve_share(&url).await?;
        if item.size > MAX_FILE_BYTES as u64 {
            return Err(Failure::ResponseTooLarge);
        }
        if file.size.is_some_and(|n| n != item.size) || file.name.as_deref() != Some(&item.name) {
            return Err(Failure::TargetChanged);
        }
        let bytes = graph.download_small_file(&item, MAX_FILE_BYTES).await?;
        let current = self
            .exact(id, root.filter(|r| *r != msg), msg, addr.as_ref())
            .await?;
        if current.deleted || version(&current) != revision {
            return Err(Failure::TargetChanged);
        }
        page.output = json!({"conversation_id":id,"thread_root_id":root,"message_id":msg,
            "file_id":input.file_id,"name":item.name,"size":item.size,"sha256":hash(&bytes),
            "data_base64":STANDARD.encode(bytes)});
        Ok(())
    }
}
