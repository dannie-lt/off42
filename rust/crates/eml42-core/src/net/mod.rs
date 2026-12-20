//! Network (feature `net`): IMAP4rev1 and SMTP over TCP with rustls (ring provider; Mozilla roots from
//! `webpki-roots` plus the OS root store), and the store sync built on them. Everything blocks; run it on a
//! worker thread. Timeouts come from [`NetOptions::timeout_secs`].

mod conn;
pub mod imap;
pub mod smtp;
pub mod sync;

pub use conn::NetOptions;
pub use imap::{uid_set, Envelope, FetchedMessage, ImapClient, ImapFolder, SelectInfo, StoreMode};
pub use smtp::{dot_stuff, remove_header, SmtpClient, SmtpReply};
pub use sync::{
    connect_imap, connect_smtp, send_draft, send_outbox, sync_account, test_account, OutboxReport, SendFailure,
    SyncOptions, SyncReport,
};
