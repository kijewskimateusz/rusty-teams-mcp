//! Private, revision-bound edits from the menu. Never read or edit the profile
//! outside the live, verified owner session.
use super::{Local, Manager, Phase};
use crate::Access;
use crate::error::{Failure, Result};
use crate::policy::{Grant, ReviewGroup};
use crate::profile::{ActivityAccess, OwnerCommand, Profile, Settings, validate_access};
use crate::requests::Read;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, Weak};
use tokio_util::sync::CancellationToken;

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PermissionChange {
    pub revision: Option<String>,
    pub chats: Option<Access>,
    pub channels: Option<Access>,
    pub send_chats: Option<Access>,
    pub send_channels: Option<Access>,
    pub activity: Option<ActivityAccess>,
    pub saved: Option<bool>,
    pub grant: Option<Grant>,
    pub revoke: Option<Grant>,
    pub review_exceptions: Option<BTreeSet<ReviewGroup>>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PermissionSnapshot {
    pub revision: String,
    chats: Access,
    channels: Access,
    send_chats: Access,
    send_channels: Access,
    activity: ActivityAccess,
    saved: bool,
    grants: Vec<Grant>,
    review_exceptions: BTreeSet<ReviewGroup>,
    active_review_groups: BTreeSet<ReviewGroup>,
}

pub(super) type RequestAccess = Arc<Mutex<Settings>>;

pub(super) struct Request {
    access: Weak<Mutex<Settings>>,
    read: Option<(Read, CancellationToken)>,
}
pub(super) type Requests = Vec<Request>;

impl Local {
    pub(super) fn track(&mut self) -> RequestAccess {
        self.register(None)
    }

    pub(super) fn track_read(&mut self, read: &Read) -> (RequestAccess, CancellationToken) {
        let revoked = CancellationToken::new();
        (
            self.register(Some((read.clone(), revoked.clone()))),
            revoked,
        )
    }

    fn register(&mut self, read: Option<(Read, CancellationToken)>) -> RequestAccess {
        self.requests.retain(|r| r.access.strong_count() != 0);
        let access = Arc::new(Mutex::new(self.settings.clone()));
        self.requests.push(Request {
            access: Arc::downgrade(&access),
            read,
        });
        access
    }

    pub(super) fn verified_owner(&self) -> Result<()> {
        self.authorize(&crate::requests::Read::Me)?;
        if !matches!(self.phase, Phase::Ready | Phase::Degraded) || self.last_verified.is_none() {
            return Err(Failure::LoginRequired);
        }
        Ok(())
    }

    pub(super) fn revision(&self) -> String {
        crate::operations::hash(
            serde_json::to_vec(&(&self.settings, self.edit_id.as_bytes())).unwrap(),
        )
    }

    fn snapshot(&self) -> PermissionSnapshot {
        let s = &self.settings;
        PermissionSnapshot {
            revision: self.revision(),
            chats: s.chats.clone(),
            channels: s.channels.clone(),
            send_chats: s.send_chats.clone(),
            send_channels: s.send_channels.clone(),
            activity: s.activity,
            saved: s.saved,
            grants: s.grants.clone(),
            review_exceptions: s.review_exceptions.clone(),
            active_review_groups: s.active_review_groups(),
        }
    }

    pub(super) fn apply_settings(&mut self, next: Settings, profile: &Profile) -> Result<()> {
        validate_access(&next.chats, &next.channels)?;
        next.validate_grants()?;
        if self.settings == next {
            return Ok(());
        }
        profile.save(&next)?;
        self.edit_id = uuid::Uuid::new_v4();
        self.requests.retain(|request| {
            let Some(access) = request.access.upgrade() else {
                return false;
            };
            let mut scope = access.lock().unwrap();
            scope.restrict_to(&next);
            if let Some((read, revoked)) = &request.read
                && read.authorize(&scope).is_err()
            {
                revoked.cancel();
                return false;
            }
            true
        });
        // A later caller may have a broader scope than an identical pending read.
        self.reads.clear();
        self.cache.restrict(&next);
        self.queue.restrict(&next);
        if let Some((scope, token)) = &self.dispatch
            && scope.authorize(&next).is_err()
        {
            token.cancel();
        }
        if let Some(window) = &self.window {
            window.restrict(&next);
        }
        self.settings = next;
        Ok(())
    }
}

impl Manager {
    pub(crate) fn menu_permissions(&self, change: PermissionChange) -> Result<PermissionSnapshot> {
        let _owner = self
            .owner
            .try_lock()
            .map_err(|_| Failure::LoginInProgress)?;
        let mut local = self.local.lock().unwrap();
        local.verified_owner()?;
        let fields = [
            change.chats.is_some(),
            change.channels.is_some(),
            change.send_chats.is_some(),
            change.send_channels.is_some(),
            change.activity.is_some(),
            change.saved.is_some(),
            change.grant.is_some(),
            change.revoke.is_some(),
            change.review_exceptions.is_some(),
        ];
        let count = fields.into_iter().filter(|v| *v).count();
        if count == 0 {
            return Ok(local.snapshot());
        }
        if count != 1 {
            return Err(Failure::InvalidRequest);
        }
        if change.revision.as_deref() != Some(&local.revision()) {
            return Err(Failure::VersionConflict);
        }
        let mut next = local.settings.clone();
        if let Some(scope) = change.chats {
            next.chats = scope;
        }
        if let Some(scope) = change.channels {
            next.channels = scope;
        }
        next.restrict_sending();
        if let Some(scope) = change.send_chats {
            next.send_chats = scope;
        }
        if let Some(scope) = change.send_channels {
            next.send_channels = scope;
        }
        if let Some(activity) = change.activity {
            next.activity = activity;
        }
        if let Some(saved) = change.saved {
            next.saved = saved;
        }
        next.prune_grants();
        if let Some(grant) = change.grant
            && !next.grants.contains(&grant)
        {
            next.grants.push(grant);
        }
        if let Some(grant) = change.revoke {
            next.grants.retain(|g| g != &grant);
        }
        if let Some(groups) = change.review_exceptions {
            next.review_exceptions = groups;
        }
        next.reset_revoked_exceptions(&local.settings);
        local.apply_settings(next, &self.profile)?;
        self.announce(&local.settings);
        Ok(local.snapshot())
    }
}

pub async fn permissions(change: PermissionChange) -> Result<PermissionSnapshot> {
    let profile = Profile::existing()?.ok_or(Failure::LoginRequired)?;
    crate::control::owner_request(&profile, &OwnerCommand::Permissions(change)).await
}
