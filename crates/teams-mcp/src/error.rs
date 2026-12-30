use std::fmt;

use serde::{Deserialize, Serialize};

pub type Result<T> = std::result::Result<T, Failure>;

/// The only errors allowed across the owner socket, MCP and stderr. Service
/// errors can contain response bodies, account identifiers and request URLs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Failure {
    ProfileInUse,
    HttpPortInUse,
    HttpUnavailable,
    ProfileUnavailable,
    OwnerUnavailable,
    InvalidRequest,
    IdempotencyConflict,
    VersionConflict,
    TargetChanged,
    ReviewExpired,
    DispatchExpired,
    ScheduleExpired,
    OperationUnavailable,
    QueueFull,
    UnsupportedContent,
    DeliveryUnknown,
    WriteNotStarted,
    SenderNameUnavailable,
    JournalUnavailable,
    TerminalRequired,
    CursorExpired,
    ResyncRequired,
    ThreadRootRequired,
    NotFound,
    CacheUnavailable,
    ResponseTooLarge,
    LoginRequired,
    LoginInProgress,
    LoginCancelled,
    LoginTimeout,
    BrowserUnavailable,
    BrowserClosed,
    BrowserTabUnavailable,
    BrowserUnsupported,
    BrowserInUse,
    IdentityMismatch,
    IdentityUnverified,
    AccessDenied,
    CapabilityUnavailable,
    RateLimited,
    Offline,
    RequestTimeout,
    RequestCancelled,
    LogoutPending,
    ProtocolError,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CallReason {
    SendingNotAllowed,
    WaitTimeout,
    ConfirmationTimeout,
}

/// Captured while the request still owns the tab. Current status can already
/// describe a different session when the client receives the response.
#[derive(Clone, Debug)]
pub(crate) struct CallError {
    pub code: Failure,
    pub session_lost: bool,
    pub reason: Option<CallReason>,
    pub operation_id: Option<String>,
}

pub(crate) type CallResult<T> = std::result::Result<T, CallError>;

impl From<Failure> for CallError {
    fn from(code: Failure) -> Self {
        Self {
            code,
            session_lost: false,
            reason: None,
            operation_id: None,
        }
    }
}

impl CallError {
    pub fn lost(code: Failure) -> Self {
        Self {
            code,
            session_lost: true,
            reason: None,
            operation_id: None,
        }
    }
}

impl Failure {
    pub(crate) fn ends_session(self) -> bool {
        matches!(
            self,
            Self::LoginRequired
                | Self::IdentityMismatch
                | Self::IdentityUnverified
                | Self::BrowserClosed
                | Self::BrowserTabUnavailable
                | Self::BrowserUnavailable
        )
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = serde_json::to_value(self).map_err(|_| fmt::Error)?;
        f.write_str(name.as_str().ok_or(fmt::Error)?)
    }
}

impl std::error::Error for Failure {}

impl From<std::io::Error> for Failure {
    fn from(_: std::io::Error) -> Self {
        Self::ProfileUnavailable
    }
}

impl From<session::Error> for Failure {
    fn from(error: session::Error) -> Self {
        use session::Error::*;
        match error {
            LoginRequired(ref reason) if reason.contains("not granted") => {
                Self::CapabilityUnavailable
            }
            LoginRequired(_) | Api { status: 401, .. } => Self::LoginRequired,
            NoFreshToken { .. } if error.refresh_refused() => Self::LoginRequired,
            Api {
                status: 404 | 410, ..
            } => Self::NotFound,
            Api { status: 403, .. } => Self::AccessDenied,
            Api { status: 429, .. } => Self::RateLimited,
            Api {
                status: 0 | 500..=599,
                ..
            } => Self::Offline,
            EvaluationTimeout | Api { status: 408, .. } => Self::RequestTimeout,
            NoBrowser { .. } => Self::BrowserClosed,
            NoAppTab => Self::BrowserTabUnavailable,
            _ => Self::CapabilityUnavailable,
        }
    }
}

impl From<graph::Error> for Failure {
    fn from(error: graph::Error) -> Self {
        match error {
            graph::Error::Session(inner) => inner.into(),
            graph::Error::ForeignNextLink => Self::CursorExpired,
            graph::Error::NotAMember => Self::AccessDenied,
            _ => Self::CapabilityUnavailable,
        }
    }
}

impl From<chatsvc::Error> for Failure {
    fn from(error: chatsvc::Error) -> Self {
        match error {
            chatsvc::Error::Session(inner) => inner.into(),
            chatsvc::Error::StaleLink(_) => Self::CursorExpired,
            chatsvc::Error::AccessDenied => Self::AccessDenied,
            _ => Self::CapabilityUnavailable,
        }
    }
}
