//! Bounded stdio transport and the read-only, synthetic demo.

mod policy;
mod source;
mod stdio;
mod tools;

pub use policy::Access;
pub use source::{
    EncodedImage, FileInfo, ForwardedInfo, ImageInfo, ImageKind, LinkInfo, MentionInfo,
    MessageExtras, QuoteInfo, ReactionInfo, SourceError, SourceFuture, TeamsSource,
};
pub use stdio::{StdioError, serve_io_handler, serve_stdio};

pub const MAX_BODY_BYTES: usize = 24 * 1024 * 1024;
