//! The error of the mail, calendar, notes, contacts and calls engines (src/mail.rs, calendar.rs, notes.rs,
//! contacts.rs, calls.rs): one exception type (Kotlin `CommException`, Swift `CommError`) with a variant per kind of
//! failure the apps handle differently. `reason` is the core's English text; apps show a localized message by variant
//! and may append it.

/// A failure of a communication-app engine.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Error)]
pub enum CommError {
    /// Reading or writing the app's data folder failed.
    Io { reason: String },
    /// A file or a server answer could not be read (damaged JSON, a broken vCard, zip or ENEX, bad stored data).
    Format { reason: String },
    /// No such account, mailbox, message, calendar, event, note, wall, group, contact or room.
    NotFound { reason: String },
    /// An argument was rejected (empty name, bad address or URL, unknown time zone, end before start, ...).
    InvalidInput { reason: String },
    /// Connecting failed, the connection dropped, DNS or TLS failed (mail: see `Tls`).
    Network { reason: String },
    /// The server or the browser sign-in did not answer in time.
    Timeout { reason: String },
    /// Mail: the TLS handshake or the certificate check failed.
    Tls { reason: String },
    /// The server rejected the user name, password or token, or login.dannie.cc refused the sign-in.
    Auth { reason: String },
    /// The server answered with an error or something this client does not understand (IMAP/SMTP, relay).
    Protocol { reason: String },
    /// The server lacks something required (mail: STARTTLS, an auth mechanism).
    Unsupported { reason: String },
    /// HTTP error status from the relay or login.dannie.cc.
    Http { status: i64, reason: String },
    /// The item cannot be changed (an event of a subscribed calendar).
    ReadOnly { reason: String },
    /// The phone's address book (`SystemAddressBook`) refused or failed, or system sync is off.
    System { reason: String },
    /// Calls: the operation needs a Dannie ID sign-in.
    NotSignedIn,
    /// Calls: the browser came back with another sign-in's `state`; the sign-in was stopped.
    StateMismatch,
    /// Calls: `cancel_sign_in` stopped the wait for the browser.
    Cancelled,
    /// Calls: the relay keeps files up to `limit` bytes.
    FileTooLarge { size: i64, limit: i64 },
    /// The operation is not available in this build (network calls in the iOS store engine).
    Unavailable { reason: String },
}

impl std::fmt::Display for CommError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io { reason }
            | Self::Format { reason }
            | Self::NotFound { reason }
            | Self::InvalidInput { reason }
            | Self::Network { reason }
            | Self::Timeout { reason }
            | Self::Tls { reason }
            | Self::Auth { reason }
            | Self::Protocol { reason }
            | Self::Unsupported { reason }
            | Self::ReadOnly { reason }
            | Self::System { reason }
            | Self::Unavailable { reason } => f.write_str(reason),
            Self::Http { status, reason } => write!(f, "server error {status}: {reason}"),
            Self::NotSignedIn => f.write_str("Sign in with Dannie ID first"),
            Self::StateMismatch => f.write_str("The sign-in answer belongs to another sign-in"),
            Self::Cancelled => f.write_str("Sign-in cancelled"),
            Self::FileTooLarge { size, limit } => write!(f, "The file is {size} bytes; the relay keeps up to {limit}"),
        }
    }
}

impl std::error::Error for CommError {}

/// Callback interfaces (`SystemAddressBook`) that throw something other than `CommError`.
impl From<uniffi::UnexpectedUniFFICallbackError> for CommError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::System { reason: e.reason }
    }
}

pub type CommResult<T> = std::result::Result<T, CommError>;

pub(crate) fn invalid(reason: impl Into<String>) -> CommError {
    CommError::InvalidInput { reason: reason.into() }
}

pub(crate) fn not_found(reason: impl Into<String>) -> CommError {
    CommError::NotFound { reason: reason.into() }
}

/// Locks an engine's state, recovering it after a panic in another call (UniFFI turns panics into exceptions).
pub(crate) fn lock<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl From<eml42_core::MailError> for CommError {
    fn from(e: eml42_core::MailError) -> Self {
        use eml42_core::MailError as E;
        match e {
            E::Io(reason) => Self::Io { reason },
            E::Parse(reason) => Self::Format { reason },
            E::NotFound(reason) => Self::NotFound { reason },
            E::InvalidInput(reason) => Self::InvalidInput { reason },
            E::Network(reason) => Self::Network { reason },
            E::Timeout(reason) => Self::Timeout { reason },
            E::Tls(reason) => Self::Tls { reason },
            E::Auth(reason) => Self::Auth { reason },
            E::Protocol(reason) => Self::Protocol { reason },
            E::Unsupported(reason) => Self::Unsupported { reason },
        }
    }
}

impl From<cal42_core::Error> for CommError {
    fn from(e: cal42_core::Error) -> Self {
        use cal42_core::Error as E;
        match e {
            E::Io(reason) => Self::Io { reason },
            E::Json(reason) => Self::Format { reason },
            E::NotFound(reason) => Self::NotFound { reason },
            E::Invalid(reason) => Self::InvalidInput { reason },
            E::Network(reason) => Self::Network { reason },
            E::ReadOnly(reason) => Self::ReadOnly { reason },
        }
    }
}

impl From<not42_core::NotError> for CommError {
    fn from(e: not42_core::NotError) -> Self {
        use not42_core::NotError as E;
        match e {
            E::Io(reason) => Self::Io { reason },
            E::NotFound(reason) => Self::NotFound { reason },
            E::Invalid(reason) => Self::InvalidInput { reason },
            E::Format(reason) => Self::Format { reason },
        }
    }
}

impl From<contacts42_core::ContactsError> for CommError {
    fn from(e: contacts42_core::ContactsError) -> Self {
        use contacts42_core::ContactsError as E;
        match e {
            E::Io(reason) => Self::Io { reason },
            E::Format(reason) => Self::Format { reason },
            E::System(reason) => Self::System { reason },
        }
    }
}

impl From<com42_core::ComError> for CommError {
    fn from(e: com42_core::ComError) -> Self {
        use com42_core::ComError as E;
        match e {
            E::Io(reason) => Self::Io { reason },
            E::Json(reason) => Self::Format { reason },
            E::Http { status, message } => Self::Http { status, reason: message },
            E::Relay(reason) => Self::Protocol { reason },
            E::Network(reason) => Self::Network { reason },
            E::Timeout => Self::Timeout { reason: "The request or the sign-in took too long".into() },
            E::Auth(reason) => Self::Auth { reason },
            E::StateMismatch => Self::StateMismatch,
            E::Cancelled => Self::Cancelled,
            E::NotSignedIn => Self::NotSignedIn,
            E::FileTooLarge { size, limit } => Self::FileTooLarge { size, limit },
            E::NotFound(reason) => Self::NotFound { reason },
            E::InvalidInput(reason) => Self::InvalidInput { reason },
        }
    }
}
