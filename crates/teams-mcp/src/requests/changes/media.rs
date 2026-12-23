use base64::{Engine as _, engine::general_purpose::STANDARD};
use graph::HostedImage;
use image::{ImageFormat, ImageReader};
use serde_json::{Value, json};
use std::io::Cursor;
use std::sync::Arc;
use teams_core::Remote;

use crate::error::{Failure, Result};
use crate::operations::{Image, Picture};
use crate::requests::{Reader, allowed, valid_channel};

const LIMIT: usize = 4 * 1024 * 1024;

fn decode(bytes: &[u8]) -> Result<(image::DynamicImage, ImageFormat)> {
    let bad = Failure::UnsupportedContent;
    let format = image::guess_format(bytes).map_err(|_| bad)?;
    if !matches!(
        format,
        ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::Gif | ImageFormat::WebP
    ) {
        return Err(bad);
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_height = Some(8192);
    limits.max_image_width = Some(8192);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().map_err(|_| bad)?;
    if u64::from(img.width()) * u64::from(img.height()) > 16_000_000 {
        return Err(bad);
    }
    Ok((img, format))
}

// Retain a small, uncompressed first frame for the owner. The terminal never
// interprets image files, metadata or escape sequences supplied by the caller.
pub fn outgoing(images: &[Picture]) -> Result<(Vec<HostedImage>, Vec<Value>)> {
    let mut previews = Vec::new();
    let files = images
        .iter()
        .map(|pic| {
            if pic.data_base64.len() > LIMIT.div_ceil(3) * 4 {
                return Err(Failure::ResponseTooLarge);
            }
            let bytes = STANDARD
                .decode(&pic.data_base64)
                .map_err(|_| Failure::InvalidRequest)?;
            if bytes.len() > LIMIT {
                return Err(Failure::ResponseTooLarge);
            }
            let (decoded, format) = decode(&bytes)?;
            if format.to_mime_type() != pic.mime_type {
                return Err(Failure::UnsupportedContent);
            }
            let pixels = decoded.thumbnail(64, 48).to_rgb8();
            previews.push(json!({"width":pixels.width(),"height":pixels.height(),
                "rgb":STANDARD.encode(pixels.as_raw()),"sha256":crate::operations::hash(&bytes)}));
            Ok(HostedImage {
                content_type: pic.mime_type.clone(),
                bytes: Arc::new(bytes),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((files, previews))
}

fn is_image_view(url: &str) -> bool {
    chatsvc::is_ams_object_url(url)
        && url
            .split_once("/v1/objects/")
            .and_then(|(_, rest)| rest.split_once("/views/"))
            .is_some_and(|(id, view)| {
                super::valid_id(id) && view.starts_with("img") && super::valid_id(view)
            })
}

impl Reader<'_> {
    pub async fn image(&self, input: &Image) -> Result<Value> {
        let id = &input.conversation_id;
        if !allowed(self.settings, id) {
            return Err(Failure::AccessDenied);
        }
        input.validate()?;
        let addr = if valid_channel(id) {
            Some(self.resolve(id, None).await?)
        } else {
            None
        };
        let row = self
            .exact(id, input.root(), &input.message_id, addr.as_ref())
            .await?;
        if row.deleted {
            return Err(Failure::NotFound);
        }
        let image = teams_core::images(&row)
            .into_iter()
            .find(|img| img.id == input.image_id)
            .ok_or(Failure::NotFound)?;
        let url = &image.url;
        // Never follow arbitrary links supplied in message HTML or by the tool caller.
        if !is_image_view(url) {
            if let Some(inner) = chatsvc::hosted_content_image_url(url)
                && !is_image_view(&inner)
            {
                return Err(Failure::AccessDenied);
            }
            let msg = &input.message_id;
            let path = input
                .root()
                .map(|root| format!("{root}/replies/{msg}"))
                .unwrap_or_else(|| msg.clone());
            let expected = if let Some(addr) = &addr {
                let team = &addr.team.id;
                format!(
                    "https://graph.microsoft.com/v1.0/teams/{team}/channels/{id}/messages/{path}/hostedContents/"
                )
            } else {
                format!(
                    "https://graph.microsoft.com/v1.0/chats/{id}/messages/{path}/hostedContents/"
                )
            };
            let decoded = percent_encoding::percent_decode_str(url)
                .decode_utf8()
                .map_err(|_| Failure::AccessDenied)?;
            if !decoded
                .strip_prefix(&expected)
                .and_then(|suffix| suffix.strip_suffix("/$value"))
                .is_some_and(|key| {
                    !key.is_empty()
                        && key != "."
                        && key != ".."
                        && !key.contains(['/', '\\', '?', '#', '%'])
                })
            {
                return Err(Failure::AccessDenied);
            }
        }
        let photo = self
            .graph()
            .hosted_content(url)
            .await
            .map_err(|error| match error {
                teams_core::Error::Graph(inner) => Failure::from(inner),
                _ => Failure::CapabilityUnavailable,
            })?;
        if photo.bytes.len() > 16 * 1024 * 1024 {
            return Err(Failure::ResponseTooLarge);
        }
        tokio::task::spawn_blocking(move || {
            let (decoded, _) = decode(&photo.bytes)?;
            let thumbnail = decoded.thumbnail(1024, 1024).to_rgb8();
            let mut out = Cursor::new(Vec::new());
            thumbnail
                .write_to(&mut out, ImageFormat::Jpeg)
                .map_err(|_| Failure::UnsupportedContent)?;
            if out.get_ref().len() > 700 * 1024 {
                return Err(Failure::ResponseTooLarge);
            }
            Ok(json!({
                "mime_type":"image/jpeg",
                "data_base64":STANDARD.encode(out.into_inner()),
                "width":thumbnail.width(),
                "height":thumbnail.height(),
            }))
        })
        .await
        .map_err(|_| Failure::UnsupportedContent)?
    }
}
