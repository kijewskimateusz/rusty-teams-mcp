use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use store::MessageRecord;

use super::Reader;
use super::catalog::Address;
use crate::error::{Failure, Result};

pub const TEXT_CHARS: usize = 8192;

impl Reader<'_> {
    pub fn link(&self, row: &MessageRecord, addr: Option<&Address>) -> String {
        match addr {
            None => teams_core::chat_message_link(
                &row.conversation_id,
                &row.message_id,
                (row.conversation_id == "48:notes")
                    .then_some(self.account.identity.user_id.as_str()),
            ),
            Some(addr) => teams_core::channel_message_link(&teams_core::ChannelLinkInput {
                tenant_id: self.account.identity.tenant_id.clone(),
                group_id: addr.team.id.clone(),
                team_name: addr.team.display_name.clone(),
                channel_name: addr.channel.display_name.clone(),
                channel_id: addr.channel.id.clone(),
                root_id: row
                    .reply_to_id
                    .clone()
                    .unwrap_or_else(|| row.message_id.clone()),
                message_id: row.message_id.clone(),
                created_ms: row.created_at.timestamp_millis(),
            }),
        }
    }

    pub fn view(
        &self,
        row: &MessageRecord,
        addr: Option<&Address>,
        offset: usize,
    ) -> Result<Value> {
        if row.deleted {
            return Err(Failure::NotFound);
        }
        let body = store::plain_text(&row.body_html);
        let mut chars = body.chars();
        if offset > 0 && chars.nth(offset - 1).is_none() {
            return Err(Failure::InvalidRequest);
        }
        let text: String = chars.by_ref().take(TEXT_CHARS).collect();
        let next = chars.next().map(|_| offset + TEXT_CHARS);
        let revision = version(row);
        let attachments: Vec<_> = teams_core::attachments(row)
            .into_iter()
            .enumerate()
            .map(|(i, a)| {
                let mut item =
                    json!({"id":a.id,"name":a.name,"content_type":a.content_type,"size":a.size});
                if let Some(key) = super::content::file_id(row, &revision, i, &a) {
                    item["file_id"] = json!(key);
                }
                item
            })
            .collect();
        let root = addr.map(|_| row.reply_to_id.as_ref().unwrap_or(&row.message_id));
        Ok(json!({
            "conversation_id":row.conversation_id, "message_id":row.message_id, "thread_root_id":root,
            "reply_to":row.reply_to_id,"team_id":addr.map(|a| &a.team.id),
            "sender":row.sender_name,"sender_id":row.sender_id,"time":row.created_at,
            "edited_at":row.edited_at,"subject":row.subject,"version":revision,
            "text":text,"text_offset":offset,"next_text_offset":next,"truncated":next.is_some(),
            "quotes":teams_core::quotes(row),"attachments":attachments,
            "images":teams_core::images(row).into_iter().map(|img|json!({"image_id":img.id,"width":img.width,"height":img.height})).collect::<Vec<_>>(),
            "mentions":teams_core::mentions(row),"reactions":teams_core::reactions(row),
            "link":self.link(row,addr),
        }))
    }
}

pub(super) fn version(row: &MessageRecord) -> String {
    let mut digest = Sha256::new();
    for field in [
        row.message_id.as_str(),
        row.sender_id.as_deref().unwrap_or_default(),
        &row.created_at.to_rfc3339(),
        &row.edited_at
            .map(|time| time.to_rfc3339())
            .unwrap_or_default(),
        row.body_html.as_str(),
        row.subject.as_deref().unwrap_or_default(),
        &row.attachments_json,
        &row.mentions_json,
        &row.reactions_json,
    ] {
        digest.update((field.len() as u64).to_le_bytes());
        digest.update(field.as_bytes());
    }
    if row.deleted {
        digest.update(b"deleted");
        digest.update(row.message_id.as_bytes());
    }
    format!("{:x}", digest.finalize())
}
