//! Directory pages for the local owner only. No MCP tool invokes this path.
use std::time::Duration;

use mcp::Access;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::{Manager, permissions::PermissionSnapshot};
use crate::error::{Failure, Result};
use crate::requests::{List, Read};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Directory {
    Chats,
    Channels,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DirectoryRequest {
    pub revision: String,
    pub directory: Directory,
    pub cursor: Option<String>,
}

impl Manager {
    pub(crate) async fn menu_directory(&self, query: DirectoryRequest) -> Result<Value> {
        let mut active = self.active.lock().await;
        let (settings, generation, read, mut page) = {
            let local = self.local.lock().unwrap();
            local.authorize(&Read::Me)?;
            if PermissionSnapshot::read(&local.settings, false)?.revision != query.revision {
                return Err(Failure::VersionConflict);
            }
            // Only this directory reader sees the full catalog. Never change live
            // grants, share a pending client read or index these rows for clients.
            let mut settings = local.settings.clone();
            let input = List {
                cursor: query.cursor,
                ..Default::default()
            };
            let read = match query.directory {
                Directory::Chats => {
                    settings.chats = Access::All;
                    Read::Chats(input)
                }
                Directory::Channels => {
                    settings.channels = Access::All;
                    Read::Channels(input)
                }
            };
            let page = local.picker.prepare(&read, &settings)?;
            (settings, local.generation.clone(), read, page)
        };
        let result = tokio::time::timeout(
            Duration::from_secs(100),
            self.fetch(&mut active, &settings, &read, &mut page),
        )
        .await
        .unwrap_or(Err(Failure::RequestTimeout));
        if let Err(failure) = result
            && failure.ends_session()
            && !generation.is_cancelled()
        {
            self.discard_session(&mut active, failure).await?;
            return Err(failure);
        }
        let _ = active.idle(true).await;
        let mut local = self.local.lock().unwrap();
        if generation.is_cancelled() {
            return Err(Failure::VersionConflict);
        }
        local.authorize(&Read::Me)?;
        result?;
        local.verified();
        let data = local.picker.finish(&read, page)?;
        let key = match query.directory {
            Directory::Chats => "chats",
            Directory::Channels => "channels",
        };
        let items: Vec<_> = data[key]
            .as_array()
            .ok_or(Failure::InvalidRequest)?
            .iter()
            .map(|row| {
                json!({
                    "id":row["id"], "title":row["title"], "team":row["team"], "kind":row["kind"]
                })
            })
            .collect();
        let response =
            json!({"items":items, "cursor":data["next_cursor"], "partial":data["partial"]});
        if response.to_string().len() > 500 * 1024 {
            return Err(Failure::ResponseTooLarge);
        }
        Ok(response)
    }
}
