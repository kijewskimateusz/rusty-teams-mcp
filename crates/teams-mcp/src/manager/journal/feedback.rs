//! Feedback stays out of the serialized journal and shared operation lookups.
use super::{Failure, Queue, Result, Scope, Settings, Uuid, Value, json};
use chrono::{DateTime, Utc};
use subtle::ConstantTimeEq;
use tokio::time::Instant;

const LIFETIME: std::time::Duration = std::time::Duration::from_secs(300);

pub(super) struct Comment {
    scope: Scope,
    key: String,
    text: String,
    code: String,
    received: bool,
    deadline: Instant,
    expires: DateTime<Utc>,
}

impl Comment {
    fn is_live(&self, now: DateTime<Utc>) -> bool {
        Instant::now() < self.deadline && now < self.expires
    }
}

impl Queue {
    pub(super) fn record_feedback(&mut self, id: &str, key: String, text: &str, scope: &Scope) {
        self.feedback.insert(
            id.to_owned(),
            Comment {
                scope: scope.clone(),
                key,
                text: text.to_owned(),
                code: Uuid::new_v4().simple().to_string(),
                received: false,
                deadline: Instant::now() + LIFETIME,
                expires: self.now() + LIFETIME,
            },
        );
        self.latest_comment = Some(id.to_owned());
    }

    pub(super) fn restrict_feedback(&mut self, settings: &Settings) {
        self.feedback
            .retain(|_, item| item.scope.authorize(settings).is_ok());
        if self
            .latest_comment
            .as_ref()
            .is_some_and(|id| !self.feedback.contains_key(id))
        {
            self.latest_comment = None;
        }
    }

    pub(in crate::manager) fn feedback_deadline(&self, id: &str) -> Option<Instant> {
        self.feedback.get(id).map(|item| item.deadline)
    }

    pub(in crate::manager) fn remove_feedback(&mut self, id: &str) {
        self.feedback.remove(id);
        if self.latest_comment.as_deref() == Some(id) {
            self.latest_comment = None;
        }
    }

    fn live_comment(&self, id: &str) -> Option<&Comment> {
        self.feedback
            .get(id)
            .filter(|item| item.is_live(self.now()))
    }

    pub(in crate::manager) fn attach_feedback(&self, id: &str, key: &str, result: &mut Value) {
        if let Some(item) = self.live_comment(id)
            && bool::from(item.key.as_bytes().ct_eq(key.as_bytes()))
        {
            result["feedback"] = json!(item.text);
            result["receipt_code"] = json!(item.code);
        }
    }

    pub(in crate::manager) fn acknowledge_feedback(
        &mut self,
        id: &str,
        code: &str,
    ) -> Result<Value> {
        let now = self.now();
        let item = self
            .feedback
            .get_mut(id)
            .filter(|item| item.is_live(now))
            .filter(|item| bool::from(item.code.as_bytes().ct_eq(code.as_bytes())))
            .ok_or(Failure::OperationUnavailable)?;
        item.received = true;
        Ok(json!({"acknowledged":true}))
    }

    pub(in crate::manager) fn latest_receipt(&self) -> Option<Value> {
        let id = self.latest_comment.as_ref()?;
        let item = self.live_comment(id)?;
        Some(json!({"operation_id":id,"received":item.received,"expires":item.expires}))
    }
}
