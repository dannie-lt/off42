//! RFC 5322 address lists: display names (quoted, encoded), angle addresses, comments and groups.

use serde::{Deserialize, Serialize};

use crate::encoding::{decode_rfc2047, encode_rfc2047_words, is_plain_header_text};

/// One mailbox: an optional display name and the address (`local@domain`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Address {
    /// Display name, decoded (may be empty).
    pub name: String,
    /// The address itself, `local@domain`, without angle brackets.
    pub email: String,
}

impl Address {
    pub fn new(name: impl Into<String>, email: impl Into<String>) -> Self {
        Address { name: name.into(), email: email.into() }
    }

    /// Parses one address (the first of a list); `None` when there is none.
    pub fn parse(s: &str) -> Option<Address> {
        parse_address_list(s).into_iter().next()
    }

    /// The name, or the address when there is no name.
    pub fn display_name(&self) -> &str {
        if self.name.trim().is_empty() {
            &self.email
        } else {
            &self.name
        }
    }

    /// The domain part of the address (lower-case), empty when there is none.
    pub fn domain(&self) -> String {
        self.email.rsplit_once('@').map(|(_, d)| d.to_ascii_lowercase()).unwrap_or_default()
    }

    /// Case-insensitive address comparison.
    pub fn same_email(&self, other: &str) -> bool {
        self.email.trim().eq_ignore_ascii_case(other.trim())
    }

    /// Header form: `"Name, Jr." <a@b>` or `=?UTF-8?B?…?= <a@b>`; just `a@b` without a name.
    pub fn to_header(&self) -> String {
        let name = self.name.trim();
        if name.is_empty() {
            return self.email.clone();
        }
        let phrase = if !is_plain_header_text(name) {
            encode_rfc2047_words(name).join(" ")
        } else if name.chars().any(|c| "()<>[]:;@\\,.\"".contains(c)) {
            format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
        } else {
            name.to_string()
        };
        format!("{phrase} <{}>", self.email)
    }
}

impl std::fmt::Display for Address {
    /// Human form: `Name <a@b>` or `a@b`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.name.trim().is_empty() {
            write!(f, "{}", self.email)
        } else {
            write!(f, "{} <{}>", self.name.trim(), self.email)
        }
    }
}

/// Human form of a list, `Name <a@b>, c@d`.
pub fn format_address_list(list: &[Address]) -> String {
    list.iter().map(|a| a.to_string()).collect::<Vec<_>>().join(", ")
}

/// Header form of a list (see [`Address::to_header`]), joined by `", "`.
pub fn header_address_list(list: &[Address]) -> String {
    list.iter().map(|a| a.to_header()).collect::<Vec<_>>().join(", ")
}

/// Parses an address-list header value (raw, before RFC 2047 decoding). Group syntax
/// (`Team: a@x, b@y;`, `undisclosed-recipients:;`) is flattened into its members. Old-style
/// `a@b (Name)` takes the comment as the name. Entries without `@` are skipped.
pub fn parse_address_list(value: &str) -> Vec<Address> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quote = false;
    let mut esc = false;
    let mut comment_depth = 0;
    let mut in_angle = false;
    for ch in value.chars() {
        if esc {
            cur.push(ch);
            esc = false;
            continue;
        }
        if in_quote {
            if ch == '\\' {
                esc = true;
            } else if ch == '"' {
                in_quote = false;
            }
            cur.push(ch);
            continue;
        }
        if comment_depth > 0 {
            if ch == '\\' {
                esc = true;
            } else if ch == '(' {
                comment_depth += 1;
            } else if ch == ')' {
                comment_depth -= 1;
            }
            cur.push(ch);
            continue;
        }
        match ch {
            '"' => {
                in_quote = true;
                cur.push(ch);
            }
            '(' => {
                comment_depth = 1;
                cur.push(ch);
            }
            '<' => {
                in_angle = true;
                cur.push(ch);
            }
            '>' => {
                in_angle = false;
                cur.push(ch);
            }
            ':' if !in_angle => cur.clear(), // group name
            ',' | ';' if !in_angle => {
                if let Some(a) = parse_mailbox(&cur) {
                    out.push(a);
                }
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    if let Some(a) = parse_mailbox(&cur) {
        out.push(a);
    }
    out
}

/// Splits text and comments: (text without comments, comment contents).
fn strip_comments(s: &str) -> (String, String) {
    let mut text = String::new();
    let mut comments = String::new();
    let mut depth = 0;
    let mut in_quote = false;
    let mut esc = false;
    for ch in s.chars() {
        if esc {
            if depth > 0 {
                comments.push(ch);
            } else {
                text.push(ch);
            }
            esc = false;
            continue;
        }
        if ch == '\\' {
            esc = true;
            if depth == 0 {
                text.push(ch);
            }
            continue;
        }
        if depth == 0 && ch == '"' {
            in_quote = !in_quote;
            text.push(ch);
            continue;
        }
        if !in_quote && ch == '(' {
            depth += 1;
            if depth > 1 {
                comments.push(ch);
            }
            continue;
        }
        if !in_quote && depth > 0 && ch == ')' {
            depth -= 1;
            if depth > 0 {
                comments.push(ch);
            } else {
                comments.push(' ');
            }
            continue;
        }
        if depth > 0 {
            comments.push(ch);
        } else {
            text.push(ch);
        }
    }
    (text, comments.trim().to_string())
}

fn decode_phrase(raw: &str) -> String {
    // Quoted parts are unquoted; encoded words are decoded (also inside quotes, which many mailers produce).
    let mut out = String::new();
    let mut in_quote = false;
    let mut esc = false;
    for ch in raw.trim().chars() {
        if esc {
            out.push(ch);
            esc = false;
        } else if ch == '\\' && in_quote {
            esc = true;
        } else if ch == '"' {
            in_quote = !in_quote;
        } else {
            out.push(ch);
        }
    }
    let decoded = decode_rfc2047(out.trim());
    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn parse_mailbox(raw: &str) -> Option<Address> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if let (Some(lt), Some(gt)) = (raw.rfind('<'), raw.rfind('>')) {
        if lt < gt {
            let email = raw[lt + 1..gt].trim();
            // Source routes (<@a,@b:user@host>) keep the final address.
            let email = email.rsplit(':').next().unwrap_or(email).trim().to_string();
            let (phrase, comments) = strip_comments(&raw[..lt]);
            let mut name = decode_phrase(&phrase);
            if name.is_empty() && !comments.is_empty() {
                name = decode_rfc2047(&comments);
            }
            if email.is_empty() {
                return None;
            }
            return Some(Address { name, email });
        }
    }
    let (text, comments) = strip_comments(raw);
    let email: String = text.split_whitespace().collect::<Vec<_>>().join("");
    let email = email.trim_matches('"').to_string();
    if !email.contains('@') {
        return None;
    }
    Some(Address { name: decode_rfc2047(&comments), email })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_names_and_quotes() {
        let l = parse_address_list(
            r#""Doe, John" <john@example.com>, Jane <jane@example.org>, plain@example.net, "Esc \"Q\"" <q@x.y>"#,
        );
        assert_eq!(l.len(), 4);
        assert_eq!(l[0], Address::new("Doe, John", "john@example.com"));
        assert_eq!(l[1], Address::new("Jane", "jane@example.org"));
        assert_eq!(l[2], Address::new("", "plain@example.net"));
        assert_eq!(l[3].name, "Esc \"Q\"");
    }

    #[test]
    fn encoded_names_groups_comments() {
        let l = parse_address_list("=?UTF-8?B?0JjRgNC40L3QsA==?= <irina@example.com>");
        assert_eq!(l, vec![Address::new("Ирина", "irina@example.com")]);
        let l = parse_address_list("Team: a@x.org, B <b@x.org>;, c@y.org");
        assert_eq!(l.iter().map(|a| a.email.as_str()).collect::<Vec<_>>(), ["a@x.org", "b@x.org", "c@y.org"]);
        assert!(parse_address_list("undisclosed-recipients:;").is_empty());
        let l = parse_address_list("max@example.com (Max Mustermann)");
        assert_eq!(l, vec![Address::new("Max Mustermann", "max@example.com")]);
        let l = parse_address_list("\"=?utf-8?Q?J=C3=B6rg?=\" <j@example.de>");
        assert_eq!(l[0].name, "Jörg");
        assert!(parse_address_list("").is_empty());
        assert!(parse_address_list("not an address").is_empty());
    }

    #[test]
    fn header_form_roundtrip() {
        for a in [
            Address::new("Doe, John", "john@example.com"),
            Address::new("Ирина Петрова", "irina@example.com"),
            Address::new("", "x@y.z"),
            Address::new("Plain Name", "p@n.org"),
        ] {
            let h = a.to_header();
            assert!(h.is_ascii());
            assert_eq!(Address::parse(&h), Some(a));
        }
        assert_eq!(Address::new("A", "a@Example.COM").domain(), "example.com");
    }
}
