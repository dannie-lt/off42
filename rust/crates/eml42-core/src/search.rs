//! The search query language. Words match the sender, recipients, subject, body and attachment names
//! (case-insensitive substring; all words must match). Operators:
//!
//! | operator | matches |
//! |---|---|
//! | `from:x` | sender name or address |
//! | `to:x` | To, Cc or Bcc |
//! | `cc:x` | Cc |
//! | `subject:x` | subject |
//! | `body:x` | body text |
//! | `filename:x` | attachment names |
//! | `has:attachment` | messages with attachments |
//! | `is:unread` / `is:read` | `\Seen` |
//! | `is:flagged` / `is:starred` / `is:important` | `\Flagged` |
//! | `is:answered`, `is:draft` | `\Answered`, `\Draft` |
//! | `in:x` | mailbox path or name contains x |
//! | `-term` | negation of any of the above |
//! | `"two words"` | a phrase |
//!
//! The Mac and iOS apps filter by free text only; the operators are a superset.

use serde::{Deserialize, Serialize};

use crate::address::Address;
use crate::model::{Message, MessageSummary};

/// One condition of a query.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "field", content = "value")]
pub enum SearchTerm {
    Text(String),
    From(String),
    To(String),
    Cc(String),
    Subject(String),
    Body(String),
    Filename(String),
    Mailbox(String),
    HasAttachment,
    Unread,
    Read,
    Flagged,
    Answered,
    Draft,
}

/// A parsed query: all terms must hold (`negated` ones must not).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchQuery {
    /// (term, negated)
    pub terms: Vec<(SearchTerm, bool)>,
}

fn tokenize(q: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    for ch in q.chars() {
        match ch {
            '"' => in_q = !in_q,
            c if c.is_whitespace() && !in_q => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

impl SearchQuery {
    /// Parses a query string. Unknown operators (`foo:bar`) are searched as text.
    pub fn parse(q: &str) -> SearchQuery {
        let mut terms = Vec::new();
        for tok in tokenize(q) {
            let (neg, tok) = match tok.strip_prefix('-') {
                Some(rest) if !rest.is_empty() => (true, rest.to_string()),
                _ => (false, tok),
            };
            let lower = tok.to_lowercase();
            let term = if let Some((op, val)) = lower.split_once(':') {
                let v = val.to_string();
                match (op, val) {
                    ("from", _) if !v.is_empty() => SearchTerm::From(v),
                    ("to", _) if !v.is_empty() => SearchTerm::To(v),
                    ("cc", _) if !v.is_empty() => SearchTerm::Cc(v),
                    ("subject", _) if !v.is_empty() => SearchTerm::Subject(v),
                    ("body", _) if !v.is_empty() => SearchTerm::Body(v),
                    ("filename", _) if !v.is_empty() => SearchTerm::Filename(v),
                    ("in", _) if !v.is_empty() => SearchTerm::Mailbox(v),
                    ("has", "attachment" | "attachments") => SearchTerm::HasAttachment,
                    ("is", "unread") => SearchTerm::Unread,
                    ("is", "read") => SearchTerm::Read,
                    ("is", "flagged" | "starred" | "important") => SearchTerm::Flagged,
                    ("is", "answered" | "replied") => SearchTerm::Answered,
                    ("is", "draft") => SearchTerm::Draft,
                    _ => SearchTerm::Text(lower),
                }
            } else {
                SearchTerm::Text(lower)
            };
            terms.push((term, neg));
        }
        SearchQuery { terms }
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    /// True when some term needs the body text (free text or `body:`), so a summary alone cannot decide.
    pub fn needs_body(&self) -> bool {
        self.terms.iter().any(|(t, _)| matches!(t, SearchTerm::Text(_) | SearchTerm::Body(_)))
    }

    /// Matches a summary; `body` is the message text, loaded by the caller only when [`Self::needs_body`]
    /// (without it, body terms match the snippet).
    pub fn matches_summary(&self, m: &MessageSummary, body: Option<&str>) -> bool {
        let body_lower = body.unwrap_or(&m.snippet).to_lowercase();
        self.terms.iter().all(|(t, neg)| term_matches(t, m, &body_lower) != *neg)
    }

    /// Matches a full message.
    pub fn matches(&self, m: &Message) -> bool {
        let mut s = m.summary();
        s.attachment_names = m.attachments.iter().map(|a| a.filename.clone()).collect();
        self.matches_summary(&s, Some(&m.display_text()))
    }
}

fn addr_has(list: &[Address], needle: &str) -> bool {
    list.iter().any(|a| a.name.to_lowercase().contains(needle) || a.email.to_lowercase().contains(needle))
}

fn term_matches(t: &SearchTerm, m: &MessageSummary, body: &str) -> bool {
    match t {
        SearchTerm::Text(x) => {
            addr_has(&m.from, x)
                || addr_has(&m.to, x)
                || addr_has(&m.cc, x)
                || addr_has(&m.bcc, x)
                || m.subject.to_lowercase().contains(x.as_str())
                || body.contains(x.as_str())
                || m.attachment_names.iter().any(|n| n.to_lowercase().contains(x.as_str()))
        }
        SearchTerm::From(x) => addr_has(&m.from, x),
        SearchTerm::To(x) => addr_has(&m.to, x) || addr_has(&m.cc, x) || addr_has(&m.bcc, x),
        SearchTerm::Cc(x) => addr_has(&m.cc, x),
        SearchTerm::Subject(x) => m.subject.to_lowercase().contains(x.as_str()),
        SearchTerm::Body(x) => body.contains(x.as_str()),
        SearchTerm::Filename(x) => m.attachment_names.iter().any(|n| n.to_lowercase().contains(x.as_str())),
        SearchTerm::Mailbox(x) => m.mailbox.to_lowercase().contains(x.as_str()),
        SearchTerm::HasAttachment => m.has_attachments(),
        SearchTerm::Unread => !m.flags.seen,
        SearchTerm::Read => m.flags.seen,
        SearchTerm::Flagged => m.flags.flagged,
        SearchTerm::Answered => m.flags.answered,
        SearchTerm::Draft => m.flags.draft,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mime::parse_message;

    fn m() -> Message {
        let mut m = parse_message(
            "From: Ирина <irina@example.com>\r\nTo: Max <max@example.org>\r\nCc: bob@example.net\r\nSubject: Квартальный отчёт\r\n\
Content-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nСм. таблицу во вложении, deadline Friday\r\n\
--b\r\nContent-Type: application/vnd.ms-excel\r\nContent-Disposition: attachment; filename=Q3-budget.xls\r\n\r\nxx\r\n--b--\r\n"
                .as_bytes(),
        );
        m.mailbox = "INBOX".into();
        m
    }

    #[test]
    fn free_text_and_operators() {
        let msg = m();
        let yes = [
            "отчёт",
            "ОТЧЁТ",
            "irina",
            "from:ирина",
            "to:bob",
            "cc:bob@example.net",
            "subject:квартал",
            "body:deadline",
            "deadline friday",
            "\"deadline friday\"",
            "filename:budget",
            "budget.xls",
            "has:attachment",
            "is:unread",
            "in:inbox",
            "-is:flagged",
            "-from:max",
            "",
        ];
        for q in yes {
            assert!(SearchQuery::parse(q).matches(&msg), "{q} should match");
        }
        let no = [
            "from:max",
            "is:read",
            "is:flagged",
            "-has:attachment",
            "nothing",
            "\"friday deadline\"",
            "subject:deadline",
            "in:sent",
        ];
        for q in no {
            assert!(!SearchQuery::parse(q).matches(&msg), "{q} should not match");
        }
        assert!(SearchQuery::parse("foo:bar").terms[0].0 == SearchTerm::Text("foo:bar".into()));
        assert!(!SearchQuery::parse("is:unread from:x").needs_body());
        assert!(SearchQuery::parse("x").needs_body());
    }
}
