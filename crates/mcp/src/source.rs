use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde::Serialize;
use store::{MessageRecord, Store};

pub type SourceFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T, SourceError>> + Send + 'a>>;

#[derive(Debug, thiserror::Error)]
pub enum SourceError {
    #[error("{0}")]
    Failed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ImageKind {
    Inline,
    Gif,
    Sticker,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ImageInfo {
    pub image_id: String,
    pub kind: ImageKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alt: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReactionInfo {
    pub emoji: String,
    pub count: usize,
    pub mine: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MentionInfo {
    pub name: String,
    pub user_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FileInfo {
    pub name: String,
    pub size: Option<u64>,
    #[serde(rename = "type")]
    pub file_type: Option<String>,
    pub link: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QuoteInfo {
    pub message_id: String,
    pub sender: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ForwardedInfo {
    pub message_id: String,
    pub conversation_id: Option<String>,
    pub sender: Option<String>,
    pub sender_id: Option<String>,
    pub time: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkInfo {
    pub url: String,
    pub title: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessageExtras {
    pub text: String,
    pub images: Vec<ImageInfo>,
    pub reactions: Vec<ReactionInfo>,
    pub mentions: Vec<MentionInfo>,
    pub files: Vec<FileInfo>,
    pub quote: Option<QuoteInfo>,
    pub forwarded: Vec<ForwardedInfo>,
    pub cards: Vec<String>,
    pub links: Vec<LinkInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedImage {
    pub bytes: Vec<u8>,
    pub mime_type: String,
    pub kind: ImageKind,
    pub alt: Option<String>,
    pub width: u32,
    pub height: u32,
}

pub trait TeamsSource: Send + Sync + 'static {
    fn store(&self) -> Result<Arc<Store>, SourceError>;

    fn me_id(&self) -> Option<String>;

    fn message_extras(&self, message: &MessageRecord, my_user_id: Option<&str>) -> MessageExtras;

    fn image<'a>(
        &'a self,
        message: &'a MessageRecord,
        image_id: &'a str,
        max_edge: u32,
    ) -> SourceFuture<'a, EncodedImage>;
}
