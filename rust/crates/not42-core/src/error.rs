//! The crate's one error type (plain data, so bindings can map it to an exception with a message).

use std::fmt;

/// Every fallible operation returns this.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotError {
    /// A file system call failed (message from the OS).
    Io(String),
    /// No note, wall, group or file of that name.
    NotFound(String),
    /// An argument that cannot be used (empty title, a name with a path in it, …).
    Invalid(String),
    /// A file that is not in the expected format (bad zip, unreadable ENEX, …).
    Format(String),
}

impl fmt::Display for NotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            NotError::Io(m) => write!(f, "I/O error: {m}"),
            NotError::NotFound(m) => write!(f, "not found: {m}"),
            NotError::Invalid(m) => write!(f, "invalid: {m}"),
            NotError::Format(m) => write!(f, "format error: {m}"),
        }
    }
}

impl std::error::Error for NotError {}

impl From<std::io::Error> for NotError {
    fn from(e: std::io::Error) -> Self {
        if e.kind() == std::io::ErrorKind::NotFound {
            NotError::NotFound(e.to_string())
        } else {
            NotError::Io(e.to_string())
        }
    }
}

impl From<zip::result::ZipError> for NotError {
    fn from(e: zip::result::ZipError) -> Self {
        NotError::Format(e.to_string())
    }
}

/// Result alias of the crate.
pub type NotResult<T> = Result<T, NotError>;
