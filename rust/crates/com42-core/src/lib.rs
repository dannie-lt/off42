//! com42-core: the portable COM42 client (calls and chats) for Windows, Linux, Android and the web, matching the Mac
//! (`Sources/COM42`) and iOS (`ios/OFF42/Views/Suite/Com*.swift`) apps.
//!
//! * [`model`]: rooms, messages, presence, call events, calls history (plain serde records).
//! * [`store`]: [`ComStore`], `comstore.json` + `Files/` in a folder, atomic writes, relay merge.
//! * [`links`]: room slugs, invite/deep links and their parsing, the call page URL.
//! * [`relay`]: the com.off42.cc relay protocol ([`relay::api`], pure) and, with `net`, [`relay::RelayClient`].
//! * [`account`]: Dannie ID sign-in (OIDC + PKCE, loopback redirect), profile and token storage.
//! * [`interchange`]: chat export (text, HTML, JSON), JSON import, call invitations (.ics).
//! * [`calllog`]: call event texts in every language and the calls history.
//! * [`moderation`]: blocking people on this device and reporting them by email (store rules).
//! * [`terms`]: the terms of use and their acceptance (`terms.json`).
//!
//! See README.md for the full API list, stored files, privacy notes and limits.

pub mod account;
pub mod calllog;
pub mod interchange;
pub mod links;
pub mod model;
pub mod moderation;
pub mod relay;
pub mod store;
mod system_texts;
pub mod terms;
mod util;

pub use model::*;
pub use store::{ComStore, MergeResult, MessageDraft};
pub use util::{build_query, html_escape, now_ms, parse_query, percent_decode, percent_encode, utc_hhmm};

/// Errors of every com42-core operation. Plain data so bindings can map it to an exception type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComError {
    /// A file system failure (the message names the path).
    Io(String),
    /// Unreadable JSON (a damaged file or an unexpected server answer).
    Json(String),
    /// The server answered with an HTTP error status; `message` is its `error` text when it gave one.
    Http {
        status: i64,
        message: String,
    },
    /// The relay refused the operation (`{ok:false, error}` answers, files already purged, …).
    Relay(String),
    /// No connection, DNS or TLS failure.
    Network(String),
    /// The request or the browser sign-in took too long.
    Timeout,
    /// Sign-in failed or was refused by login.dannie.cc (the text is its `error_description`).
    Auth(String),
    /// The browser came back with another sign-in's `state` (possible CSRF); the sign-in was stopped.
    StateMismatch,
    /// The host cancelled the sign-in wait.
    Cancelled,
    /// The operation needs a Dannie ID.
    NotSignedIn,
    /// The relay keeps files up to `limit` bytes.
    FileTooLarge {
        size: i64,
        limit: i64,
    },
    /// No room or message with this id.
    NotFound(String),
    InvalidInput(String),
}

impl ComError {
    pub(crate) fn io(path: &std::path::Path, e: std::io::Error) -> ComError {
        ComError::Io(format!("{}: {e}", path.display()))
    }
}

impl std::fmt::Display for ComError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ComError::Io(m) => write!(f, "file error: {m}"),
            ComError::Json(m) => write!(f, "unreadable data: {m}"),
            ComError::Http { status, message } => write!(f, "server error {status}: {message}"),
            ComError::Relay(m) => write!(f, "relay: {m}"),
            ComError::Network(m) => write!(f, "network error: {m}"),
            ComError::Timeout => write!(f, "timed out"),
            ComError::Auth(m) => write!(f, "sign-in failed: {m}"),
            ComError::StateMismatch => write!(f, "sign-in was canceled or the state didn't match"),
            ComError::Cancelled => write!(f, "cancelled"),
            ComError::NotSignedIn => write!(f, "sign in with Dannie ID first"),
            ComError::FileTooLarge { size, limit } => {
                write!(f, "file is {size} bytes; the relay takes up to {limit}")
            }
            ComError::NotFound(id) => write!(f, "not found: {id}"),
            ComError::InvalidInput(m) => write!(f, "invalid input: {m}"),
        }
    }
}

impl std::error::Error for ComError {}
