use std::fmt;

/// Errors of the mail engine. Every variant carries a human-readable English message (hosts localize by variant).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", content = "message", rename_all = "camelCase")]
pub enum MailError {
    /// Reading or writing the local store failed.
    Io(String),
    /// Input could not be understood (a broken file, a bad address).
    Parse(String),
    /// No such account, mailbox or message.
    NotFound(String),
    /// The caller passed something invalid (an empty recipient list, a duplicate account id).
    InvalidInput(String),
    /// Connecting failed or the connection dropped.
    Network(String),
    /// The server did not answer in time.
    Timeout(String),
    /// The TLS handshake or certificate check failed.
    Tls(String),
    /// The server rejected the user name, password or token.
    Auth(String),
    /// The server answered with an error or something this client does not understand.
    Protocol(String),
    /// The server lacks a required capability (for example STARTTLS).
    Unsupported(String),
}

impl MailError {
    /// The message without the variant.
    pub fn message(&self) -> &str {
        match self {
            MailError::Io(m)
            | MailError::Parse(m)
            | MailError::NotFound(m)
            | MailError::InvalidInput(m)
            | MailError::Network(m)
            | MailError::Timeout(m)
            | MailError::Tls(m)
            | MailError::Auth(m)
            | MailError::Protocol(m)
            | MailError::Unsupported(m) => m,
        }
    }
}

impl fmt::Display for MailError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self {
            MailError::Io(_) => "storage error",
            MailError::Parse(_) => "parse error",
            MailError::NotFound(_) => "not found",
            MailError::InvalidInput(_) => "invalid input",
            MailError::Network(_) => "network error",
            MailError::Timeout(_) => "timeout",
            MailError::Tls(_) => "TLS error",
            MailError::Auth(_) => "authentication failed",
            MailError::Protocol(_) => "server error",
            MailError::Unsupported(_) => "not supported",
        };
        write!(f, "{kind}: {}", self.message())
    }
}

impl std::error::Error for MailError {}

impl From<std::io::Error> for MailError {
    fn from(e: std::io::Error) -> Self {
        match e.kind() {
            std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => MailError::Timeout(e.to_string()),
            _ => MailError::Io(e.to_string()),
        }
    }
}

impl From<serde_json::Error> for MailError {
    fn from(e: serde_json::Error) -> Self {
        MailError::Parse(e.to_string())
    }
}
