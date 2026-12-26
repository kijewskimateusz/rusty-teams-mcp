//! The browser is only given operations whose scope was checked locally.
mod activity;
mod catalog;
pub(crate) mod changes;
mod collections;
mod content;
mod history;
mod paging;
mod scheduled;
mod search;
mod view;

use crate::Access;
use chrono::{DateTime, Utc};
use rmcp::schemars;
use serde::Deserialize;
use serde_json::json;
use session::Session;

use crate::error::{Failure, Result};
use crate::profile::{Identity, Settings, valid_channel, valid_chat};

pub use activity::{Notification, Notifications};
pub use collections::{PinList, SavedList};
pub use content::{Download, ReceiptRequest, Translate};
pub use paging::Page;
pub use paging::{Cache, Key};
pub use scheduled::{NotificationSettings, ScheduledList};

#[derive(Clone, Default, PartialEq, Eq, Hash, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct List {
    pub query: Option<String>,
    /// Chat type or channel membership type.
    pub kind: Option<String>,
    pub unread_only: Option<bool>,
    pub team_id: Option<String>,
    pub limit: Option<usize>,
    /// Repeat the original filters with the returned cursor.
    pub cursor: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Hash, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Conversation {
    pub conversation_id: String,
    /// Optional team hint, checked against the signed-in directory.
    pub team_id: Option<String>,
    pub include_members: Option<bool>,
    /// Channel only. Check sole membership without returning a roster or reading conversation state.
    #[serde(default)]
    pub check_self_only: bool,
}

#[derive(Clone, Default, PartialEq, Eq, Hash, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct History {
    pub conversation_id: String,
    pub team_id: Option<String>,
    /// Required for get_thread. Omit for a channel's top-level posts.
    pub thread_root_id: Option<String>,
    /// Fetch your follow preference for channel roots on this page.
    #[serde(default)]
    pub include_follow_state: bool,
    /// Optional exclusive anchor. Use next_cursor for subsequent pages.
    pub before_message_id: Option<String>,
    /// Page size, 1 to 50.
    pub limit: Option<usize>,
    pub cursor: Option<String>,
}

#[derive(Clone, Default, PartialEq, Eq, Hash, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub conversation_id: String,
    pub team_id: Option<String>,
    /// Supply the parent post ID to address a channel reply.
    pub thread_root_id: Option<String>,
    pub message_id: String,
    /// Up to 20 preceding messages.
    pub context_before: Option<usize>,
    /// Up to 20 following messages.
    pub context_after: Option<usize>,
    /// Unicode character offset returned for a long message.
    pub text_offset: Option<usize>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Server,
    Cache,
    Hybrid,
}

#[derive(Clone, Default, PartialEq, Eq, Hash, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Filter {
    pub conversation_id: Option<String>,
    /// Inclusive RFC 3339 time.
    pub since: Option<String>,
    pub from_user_id: Option<String>,
    pub unread_only: Option<bool>,
    pub mentions_me: Option<bool>,
    pub has_attachments: Option<bool>,
    pub limit: Option<usize>,
    pub cursor: Option<String>,
}

#[derive(Clone, Default, PartialEq, Eq, Hash, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Search {
    pub query: String,
    /// Defaults to server. Cache only covers pages read in this session.
    #[serde(default)]
    pub mode: Mode,
    /// Include query and verification times in milliseconds on remote pages.
    #[serde(default)]
    pub include_diagnostics: bool,
    #[serde(flatten)]
    pub filter: Filter,
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Read {
    Me,
    Image(crate::operations::Image),
    People(String),
    Notifications(Notifications),
    Notification(Notification),
    Receipts(ReceiptRequest),
    Translate(Translate),
    Download(Download),
    Scheduled(ScheduledList),
    ChannelNotifications(NotificationSettings),
    Saved(SavedList),
    Pins(PinList),
    Chats(List),
    Teams(List),
    Channels(List),
    Conversation(Conversation),
    Messages(History),
    Threads(History),
    Thread(History),
    Message(Item),
    Link(Item),
    Recent(Filter),
    Search(Search),
}

pub fn allowed(settings: &Settings, id: &str) -> bool {
    valid_chat(id) && settings.chats.allows(id) || valid_channel(id) && settings.channels.allows(id)
}

pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 512
        && id != "."
        && id != ".."
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_:+=.@".contains(&c))
}

pub(crate) fn numeric_id(id: &str) -> bool {
    id.parse::<u64>()
        .is_ok_and(|n| n > 0 && n.to_string() == id)
}

fn check_id(id: Option<&str>) -> Result<()> {
    if id.is_some_and(|id| !valid_id(id)) {
        Err(Failure::InvalidRequest)
    } else {
        Ok(())
    }
}

impl Filter {
    fn since(&self) -> Result<Option<DateTime<Utc>>> {
        self.since
            .as_ref()
            .map(|text| text.parse().map_err(|_| Failure::InvalidRequest))
            .transpose()
    }
}

impl Read {
    pub fn cache_only(&self) -> bool {
        matches!(
            self,
            Self::Search(Search {
                mode: Mode::Cache,
                ..
            })
        )
    }

    fn pagination(&self) -> (usize, Option<&str>) {
        match self {
            Self::Scheduled(a) => (a.limit.unwrap_or(10), a.cursor.as_deref()),
            Self::Saved(a) => (a.limit.unwrap_or(10), a.cursor.as_deref()),
            Self::Pins(a) => (a.limit.unwrap_or(10), a.cursor.as_deref()),
            Self::Notifications(a) => (a.limit.unwrap_or(25), a.cursor.as_deref()),
            Self::Chats(a) | Self::Channels(a) | Self::Teams(a) => {
                (a.limit.unwrap_or(50), a.cursor.as_deref())
            }
            Self::Messages(a) | Self::Thread(a) | Self::Threads(a) => {
                (a.limit.unwrap_or(30), a.cursor.as_deref())
            }
            Self::Recent(a) | Self::Search(Search { filter: a, .. }) => {
                (a.limit.unwrap_or(25), a.cursor.as_deref())
            }
            _ => (1, None),
        }
    }

    fn signature(&self) -> Self {
        let mut read = self.clone();
        if let Self::Search(input) = &mut read {
            input.include_diagnostics = false;
        }
        match &mut read {
            Self::Scheduled(a) => {
                a.cursor = None;
                a.limit = None;
            }
            Self::Saved(a) => {
                a.cursor = None;
                a.limit = None;
            }
            Self::Pins(a) => {
                a.cursor = None;
                a.limit = None;
            }
            Self::Notifications(a) => {
                a.cursor = None;
                a.limit = None;
            }
            Self::Chats(a) | Self::Channels(a) | Self::Teams(a) => {
                a.cursor = None;
                a.limit = None;
            }
            Self::Messages(a) | Self::Thread(a) | Self::Threads(a) => {
                a.cursor = None;
                a.limit = None;
            }
            Self::Recent(a) | Self::Search(Search { filter: a, .. }) => {
                a.cursor = None;
                a.limit = None;
            }
            _ => {}
        }
        read
    }

    pub fn authorize(&self, settings: &Settings) -> Result<()> {
        if !(1..=50).contains(&self.pagination().0) {
            return Err(Failure::InvalidRequest);
        }
        let chats = settings.chats != Access::None;
        let channels = settings.channels != Access::None;
        let permit = match self {
            Self::Me => true,
            Self::People(query) => {
                if settings
                    .grant(crate::policy::Permission::People, None)
                    .is_none()
                {
                    return Err(Failure::AccessDenied);
                }
                if query.trim().is_empty()
                    || query.len() > 256
                    || query.chars().any(char::is_control)
                {
                    return Err(Failure::InvalidRequest);
                }
                true
            }
            Self::Image(input) => {
                if !allowed(settings, &input.conversation_id) {
                    return Err(Failure::AccessDenied);
                }
                input.validate()?;
                true
            }
            Self::Receipts(a) => {
                check_id(Some(&a.message_id))?;
                valid_chat(&a.conversation_id) && allowed(settings, &a.conversation_id)
            }
            Self::Translate(a) => {
                a.validate()?;
                allowed(settings, &a.conversation_id)
            }
            Self::Download(a) => {
                a.validate()?;
                settings
                    .grant(
                        crate::policy::Permission::Download,
                        Some(&a.conversation_id),
                    )
                    .is_some()
            }
            Self::Saved(a) => {
                settings.saved
                    && a.conversation_id
                        .as_deref()
                        .map_or(chats || channels, |id| allowed(settings, id))
            }
            Self::Scheduled(a) => {
                let id = a.conversation_id.as_str();
                if a.thread_root_id
                    .as_deref()
                    .is_some_and(|root| !valid_channel(id) || !numeric_id(root))
                {
                    return Err(Failure::InvalidRequest);
                }
                use crate::policy::Permission;
                [Permission::ScheduledRead, Permission::Schedule]
                    .into_iter()
                    .any(|p| settings.grant(p, Some(id)).is_some())
            }
            Self::ChannelNotifications(a) => {
                valid_channel(&a.conversation_id) && allowed(settings, &a.conversation_id)
            }
            Self::Pins(a) => allowed(settings, &a.conversation_id),
            Self::Notification(a) => {
                check_id(Some(&a.notification_id))?;
                settings.permissions().2
            }
            Self::Notifications(a) => {
                a.since()?;
                if a.kinds
                    .as_ref()
                    .is_some_and(|k| k.is_empty() || k.len() > 9)
                {
                    return Err(Failure::InvalidRequest);
                }
                settings.permissions().2
                    && a.conversation_id
                        .as_deref()
                        .is_none_or(|id| allowed(settings, id))
            }
            Self::Chats(a) | Self::Teams(a) | Self::Channels(a) => {
                check_id(a.team_id.as_deref())?;
                if a.query.as_ref().is_some_and(|q| q.len() > 512)
                    || a.kind.as_ref().is_some_and(|q| q.len() > 64)
                    || matches!(self, Self::Chats(_)) && a.team_id.is_some()
                {
                    return Err(Failure::InvalidRequest);
                }
                if matches!(self, Self::Chats(_)) {
                    chats
                } else {
                    channels
                }
            }
            Self::Conversation(a) => {
                check_id(a.team_id.as_deref())?;
                if a.check_self_only
                    && (!valid_channel(&a.conversation_id) || a.include_members == Some(true))
                {
                    return Err(Failure::InvalidRequest);
                }
                allowed(settings, &a.conversation_id)
                    && (a.team_id.is_none() || valid_channel(&a.conversation_id))
            }
            Self::Messages(a) | Self::Threads(a) | Self::Thread(a) => {
                check_id(a.team_id.as_deref())?;
                check_id(a.thread_root_id.as_deref())?;
                check_id(a.before_message_id.as_deref())?;
                if a.include_follow_state
                    && (!valid_channel(&a.conversation_id)
                        || a.thread_root_id
                            .as_deref()
                            .is_some_and(|id| !numeric_id(id)))
                    || matches!(self, Self::Thread(_)) && a.thread_root_id.is_none()
                    || matches!(self, Self::Threads(_)) && a.thread_root_id.is_some()
                {
                    return Err(Failure::InvalidRequest);
                }
                allowed(settings, &a.conversation_id)
                    && (valid_channel(&a.conversation_id)
                        || matches!(self, Self::Messages(_))
                            && a.thread_root_id.is_none()
                            && a.team_id.is_none())
            }
            Self::Message(a) | Self::Link(a) => {
                check_id(Some(&a.message_id))?;
                check_id(a.thread_root_id.as_deref())?;
                check_id(a.team_id.as_deref())?;
                if a.context_after.unwrap_or(0) > 20 || a.context_before.unwrap_or(0) > 20 {
                    return Err(Failure::InvalidRequest);
                }
                allowed(settings, &a.conversation_id)
                    && (valid_channel(&a.conversation_id)
                        || a.thread_root_id.is_none() && a.team_id.is_none())
            }
            Self::Search(Search { filter: a, .. }) | Self::Recent(a) => {
                if let Self::Search(input) = self
                    && (input.query.len() > 512 || !input.query.chars().any(char::is_alphanumeric))
                {
                    return Err(Failure::InvalidRequest);
                }
                check_id(a.from_user_id.as_deref())?;
                a.since()?;
                a.conversation_id
                    .as_ref()
                    .map_or(chats || channels, |id| allowed(settings, id))
            }
        };
        if permit {
            Ok(())
        } else {
            Err(Failure::AccessDenied)
        }
    }
}

pub struct Reader<'a> {
    pub(crate) session: &'a Session,
    account: &'a Account,
    pub(crate) settings: &'a Settings,
}

impl<'a> Reader<'a> {
    pub fn new(session: &'a Session, account: &'a Account, settings: &'a Settings) -> Self {
        Self {
            session,
            account,
            settings,
        }
    }

    pub async fn fetch(&self, read: &Read, page: &mut Page) -> Result<()> {
        match read {
            Read::Me => {
                page.output = json!({
                    "user_id": self.account.identity.user_id, "display_name": self.account.name,
                    "tenant_id": self.account.identity.tenant_id, "organization": self.account.organization,
                })
            }
            Read::Image(input) => page.output = self.image(input).await?,
            Read::People(query) => {
                page.output = self.people(query).await?;
                page.warn("directory_candidates_only");
            }
            Read::Notifications(a) => self.notifications(a, page).await?,
            Read::Notification(a) => self.notification(a, page).await?,
            Read::Receipts(a) => self.receipts(a, page).await?,
            Read::Translate(a) => self.translate(a, page).await?,
            Read::Download(a) => self.download(a, page).await?,
            Read::Scheduled(a) => self.scheduled(a, page).await?,
            Read::ChannelNotifications(a) => {
                let addr = self.resolve(&a.conversation_id, None).await?;
                page.output = self
                    .notification_settings(&addr)
                    .await?
                    .view(&a.conversation_id);
            }
            Read::Saved(a) => self.saved(a, page).await?,
            Read::Pins(a) => self.pins(a, page).await?,
            Read::Chats(a) => self.chats(a, page).await?,
            Read::Channels(a) | Read::Teams(a) => {
                self.directory(a, matches!(read, Read::Teams(_)), page)
                    .await?
            }
            Read::Conversation(a) => self.conversation(a, page).await?,
            Read::Messages(a) if valid_chat(&a.conversation_id) => {
                self.chat_history(a, page).await?
            }
            Read::Messages(a) | Read::Thread(a) | Read::Threads(a) => {
                self.posts(a, read, page).await?;
                if a.include_follow_state {
                    self.follow_states(a, page).await?;
                }
            }
            Read::Message(a) | Read::Link(a) => {
                self.message(a, matches!(read, Read::Link(_)), page).await?
            }
            Read::Recent(filter) => self.recent(filter, page).await?,
            Read::Search(input) => self.search(input, page).await?,
        }
        Ok(())
    }
}
pub struct Account {
    pub identity: Identity,
    pub name: Option<String>,
    pub organization: String,
}

pub async fn verify(session: &Session) -> Result<Account> {
    let user = graph::Graph::new(session.clone())
        .me()
        .await
        .map_err(|error| match error {
            graph::Error::Parse(_) => Failure::IdentityUnverified,
            other => other.into(),
        })?;
    let user_id = user.id.to_ascii_lowercase();
    let mut homes = chatsvc::list_tenants(session)
        .await
        .map_err(|error| match error {
            chatsvc::Error::UnexpectedAnswer(_) => Failure::IdentityUnverified,
            other => other.into(),
        })?
        .into_iter()
        .filter(|t| !t.guest);
    let home = homes.next().ok_or(Failure::IdentityUnverified)?;
    if homes.next().is_some()
        || user_id.trim().is_empty()
        || home.id.trim().is_empty()
        || home.user_id.as_ref().is_some_and(|id| id != &user_id)
    {
        return Err(Failure::IdentityUnverified);
    }
    Ok(Account {
        identity: Identity {
            user_id,
            tenant_id: home.id,
        },
        name: user.display_name,
        organization: home.name,
    })
}
