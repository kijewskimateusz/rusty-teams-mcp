//! Owner-only review. List rows are bounded and carry no approval proof.
use super::{Pending, Queue, Result, State, Value, json};
use crate::operations::Intent;

impl Queue {
    fn waiting(&mut self) -> Result<Vec<&Pending>> {
        if self.pending.is_empty() {
            return Ok(Vec::new());
        }
        self.expire()?;
        let mut items: Vec<_> = self
            .pending
            .values()
            .filter(|item| item.record.state == State::PendingReview)
            .collect();
        // UUIDs and wall-clock timestamps cannot break arrival ties.
        items.sort_unstable_by_key(|item| item.arrival);
        Ok(items)
    }

    pub fn summaries(&mut self) -> Result<Vec<Value>> {
        Ok(self.waiting()?.into_iter().map(Pending::summary).collect())
    }

    pub fn preview(&mut self, id: &str) -> Result<Option<Value>> {
        Ok(self
            .waiting()?
            .into_iter()
            .find(|item| item.record.operation_id == id)
            .map(Pending::preview))
    }

    pub fn review(&mut self) -> Result<Option<Value>> {
        Ok(self.waiting()?.into_iter().next().map(Pending::preview))
    }
}

fn line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|value| !value.is_empty())
        .unwrap_or_default()
        .chars()
        .take(120)
        .collect()
}

impl Pending {
    fn preview(&self) -> Value {
        let (kind, name) = self.title(&self.proposal.target["destination"]);
        json!({
            "operation_id":self.record.operation_id, "proof":self.proof,
            "expires":self.record.deadline, "target":self.proposal.target,
            "recipient":{"kind":kind,"name":name}, "activity":self.proposal.activity,
            "request":self.action.preview(),
        })
    }

    fn summary(&self) -> Value {
        let destination = &self.proposal.target["destination"];
        let scope = &self.record.scope;
        let (kind, title) = self.title(destination);
        let context = self.context(destination);
        let mut summary = json!({
            "operation_id":self.record.operation_id, "expires":self.record.deadline,
            "tool":scope.tool, "kind":kind, "title":line(&title), "context":line(&context),
            "reply":scope.permission == crate::policy::Permission::Send && scope.message_id.is_some(),
        });
        if scope.permission == crate::policy::Permission::ReadState && scope.message_id.is_none() {
            summary["last_message_at"] = destination["last_message_at"].clone();
        }
        summary
    }

    // Never serialize attachment bytes or a full message just to render a row.
    fn context(&self, destination: &Value) -> String {
        if let Some((text, _, images, subject)) = self.action.content() {
            if let Some(label) = subject
                .into_iter()
                .chain([text])
                .find(|value| !value.trim().is_empty())
            {
                return line(label);
            }
            if !images.is_empty() {
                return format!(
                    "{} image{}",
                    images.len(),
                    if images.len() == 1 { "" } else { "s" }
                );
            }
        }
        let excerpt = destination["excerpt"].as_str().unwrap_or_default();
        match self.action.as_ref() {
            Intent::AddReaction(reaction) | Intent::RemoveReaction(reaction) => {
                format!("{} {}", reaction.emoji, excerpt)
            }
            Intent::CreateChat(chat) => chat.topic.clone().unwrap_or_default(),
            Intent::UploadFile(file) => destination["file"]["name"]
                .as_str()
                .unwrap_or(&file.name)
                .into(),
            Intent::ForwardMessages(forward) => line(
                forward
                    .comment
                    .as_deref()
                    .filter(|comment| !comment.trim().is_empty())
                    .or_else(|| destination["source"]["messages"][0]["excerpt"].as_str())
                    .unwrap_or_default(),
            ),
            Intent::MarkNotificationRead(_) => self.proposal.activity["excerpt"]
                .as_str()
                .filter(|value| !value.trim().is_empty())
                .or_else(|| destination["kind"].as_str())
                .unwrap_or_default()
                .into(),
            Intent::UpdateScheduled(_) | Intent::CancelScheduled(_) => {
                line(destination["current_text"].as_str().unwrap_or_default())
            }
            Intent::SetChannelNotifications(settings) => match settings.level {
                crate::operations::NotificationLevel::BannerAndFeed => "Banner and feed",
                crate::operations::NotificationLevel::Feed => "Activity feed",
                crate::operations::NotificationLevel::Off => "Off",
            }
            .into(),
            _ => line(excerpt),
        }
    }

    fn title(&self, destination: &Value) -> (&'static str, String) {
        let id = destination["conversation_id"].as_str().unwrap_or_default();
        if matches!(self.action.as_ref(), Intent::MarkNotificationRead(_)) {
            return (
                "person",
                self.proposal.activity["actor"]
                    .as_str()
                    .unwrap_or("Activity")
                    .into(),
            );
        }
        if id == "48:notes" {
            return ("person", "Notes to self".into());
        }
        if let Some(channel) = destination["channel"].as_str() {
            let team = destination["team"].as_str().unwrap_or_default();
            let name = if channel.is_empty() { id } else { channel };
            return (
                "channel",
                if team.is_empty() {
                    name.into()
                } else {
                    format!("{team} › {name}")
                },
            );
        }
        let me = self.proposal.target["account"]["user_id"].as_str();
        let topic = destination["topic"]
            .as_str()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        if destination["chat_type"] == "oneOnOne" {
            let other = destination["recipients"]
                .as_object()
                .and_then(|users| users.iter().find(|(id, _)| Some(id.as_str()) != me));
            let sender = destination["sender"].as_str().filter(|_| {
                destination["sender_id"]
                    .as_str()
                    .is_some_and(|id| Some(id) != me)
            });
            let names = &self.proposal.review_names;
            let peer = names.members.first().map(String::as_str);
            let other_name = other.and_then(|(_, name)| name.as_str());
            let other_id = other
                .map(|(user_id, _)| user_id.as_str())
                .or(names.peer_id.as_deref());
            let name = [peer, other_name, topic, sender, other_id]
                .into_iter()
                .flatten()
                .map(str::trim)
                .find(|value| !value.is_empty())
                .unwrap_or(id);
            return ("person", name.into());
        }
        if let Some(topic) = topic {
            return ("group", topic.into());
        }
        let names: Vec<_> = match &destination["recipients"] {
            Value::Object(users) => users
                .iter()
                .filter(|(id, _)| Some(id.as_str()) != me)
                .map(|(id, name)| {
                    name.as_str()
                        .filter(|value| !value.is_empty())
                        .unwrap_or(id)
                })
                .collect(),
            Value::Array(users) => users
                .iter()
                .filter_map(|user| {
                    user["name"]
                        .as_str()
                        .or_else(|| user["address"].as_str())
                        .or_else(|| user["user_id"].as_str())
                })
                .collect(),
            _ => self
                .proposal
                .review_names
                .members
                .iter()
                .map(String::as_str)
                .collect(),
        };
        match names.as_slice() {
            [] if id.is_empty() => ("person", "Teams account".into()),
            [] if destination["chat_type"] == "meeting" => {
                ("group", format!("Meeting chat · {id}"))
            }
            [] => ("group", format!("Group chat · {id}")),
            [one] if destination["chat_type"].is_null() => ("person", one.to_string()),
            [first, second, third, others @ ..]
                if !others.is_empty() && !destination["recipients"].is_array() =>
            {
                (
                    "group",
                    format!("{first}, {second}, {third} +{}", others.len()),
                )
            }
            _ => ("group", names.join(", ")),
        }
    }
}
