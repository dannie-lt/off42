//! `eml42-core` — the portable mail engine of EML42 (OFF42 mail) for Windows, Linux, Android and the web.
//!
//! It matches the Mac (`Sources/EML42`) and iOS (`ios/OFF42/Views/Suite/Eml*.swift`) apps: the same mailbox
//! kinds, provider table, reply/forward subjects and mbox (mboxrd) exchange format.
//!
//! * [`mime`] — RFC 5322/MIME parser into the plain-data [`Message`].
//! * [`builder`] — composing ([`Draft`] → RFC 5322 bytes), Reply / Reply All / Forward.
//! * [`thread`], [`search`] — conversations and the search query language.
//! * [`interchange`] — `.eml` and `.mbox` import/export.
//! * [`store`] — [`MailStore`], the on-disk store (accounts, mailboxes, messages, flags, drafts, outbox).
//! * [`providers`] — server settings of well-known providers.
//! * `net` (feature `net`, default) — IMAP4rev1 and SMTP clients over rustls and the store sync.
//!
//! Every call is synchronous and blocking; hosts run network calls on worker threads. All public model types are
//! plain data (`String`, `Vec`, integers, `bool`) and implement serde `Serialize`/`Deserialize`.

pub mod address;
pub mod builder;
pub mod date;
pub mod encoding;
mod error;
pub mod html;
pub mod interchange;
pub mod mime;
pub mod model;
pub mod providers;
pub mod search;
pub mod store;
pub mod thread;

#[cfg(feature = "net")]
pub mod net;

pub use address::{format_address_list, parse_address_list, Address};
pub use builder::{
    build_message, forward_subject, generate_message_id, make_reply, reply_subject, BuildOptions, BuiltMessage, Draft,
    ReplyContext, ReplyKind, DEFAULT_ATTRIBUTION, DEFAULT_FORWARD_HEADER,
};
pub use date::{format_rfc5322_date, parse_rfc5322_date};
pub use error::MailError;
pub use html::html_to_text;
pub use interchange::{join_mbox, message_to_eml, split_mbox, MboxEntry};
pub use mime::{parse_mime, MimePart};
pub use model::{
    Account, Attachment, AuthKind, Credentials, Flags, Header, Mailbox, MailboxRole, Message, MessageSummary, Security,
};
pub use providers::{detect_provider, ProviderSettings};
pub use search::SearchQuery;
pub use store::{FileSecretStore, MailStore, MemorySecretStore, PendingOp, SecretStore};
pub use thread::{build_threads, normalize_subject, Thread};

/// Result type of this crate.
pub type Result<T> = std::result::Result<T, MailError>;

/// The current time in unix seconds. On `wasm32-unknown-unknown` there is no system clock in `std`; the host
/// passes time explicitly there (see [`BuildOptions::at`]) and this returns 0.
pub fn now_unix() -> i64 {
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        0
    }
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
    }
}

/// `n` random bytes from the operating system (Web Crypto in browsers).
pub fn random_bytes(n: usize) -> Vec<u8> {
    let mut buf = vec![0u8; n];
    if getrandom::fill(&mut buf).is_err() {
        // No entropy source: fall back to a time/counter mix so ids stay unique within the process.
        use std::sync::atomic::{AtomicU64, Ordering};
        static COUNTER: AtomicU64 = AtomicU64::new(0x9e37_79b9_7f4a_7c15);
        let mut x = COUNTER.fetch_add(0x9e37_79b9_7f4a_7c15, Ordering::Relaxed) ^ (now_unix() as u64);
        for b in buf.iter_mut() {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *b = x as u8;
        }
    }
    buf
}

/// Lower-case hex of `bytes`.
pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 64-bit FNV-1a, for stable file-name-safe keys.
pub(crate) fn fnv64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod send_check {
    fn is_send<T: Send>() {}
    fn is_sync<T: Sync>() {}

    #[test]
    fn public_types_are_send() {
        is_send::<crate::MailStore>();
        is_sync::<crate::MailStore>();
        is_send::<crate::Message>();
        is_send::<crate::Draft>();
        #[cfg(feature = "net")]
        {
            is_send::<crate::net::ImapClient>();
            is_send::<crate::net::SmtpClient>();
        }
    }
}
