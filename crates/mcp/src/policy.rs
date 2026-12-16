use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Access {
    #[default]
    None,
    Selected(BTreeSet<String>),
    All,
}

impl Access {
    pub fn allows(&self, conversation_id: &str) -> bool {
        match self {
            Access::None => false,
            Access::Selected(ids) => ids.contains(conversation_id),
            Access::All => true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationKind {
    Chat,
    Meeting,
    Channel,
}

#[derive(Clone)]
pub(crate) struct DemoPolicy {
    pub chats: Access,
    pub channels: Access,
}

impl DemoPolicy {
    pub fn can_read(&self, kind: ConversationKind, id: &str) -> bool {
        match kind {
            ConversationKind::Chat | ConversationKind::Meeting => self.chats.allows(id),
            ConversationKind::Channel => self.channels.allows(id),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_and_channel_permissions_are_independent() {
        let policy = DemoPolicy {
            chats: Access::Selected(["one".into()].into()),
            channels: Access::default(),
        };
        assert!(policy.can_read(ConversationKind::Chat, "one"));
        assert!(policy.can_read(ConversationKind::Meeting, "one"));
        assert!(!policy.can_read(ConversationKind::Chat, "two"));
        assert!(!policy.can_read(ConversationKind::Channel, "one"));
        assert!(Access::All.allows("two"));
    }
}
