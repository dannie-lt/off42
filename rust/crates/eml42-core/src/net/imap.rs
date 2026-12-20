//! IMAP4rev1 client (RFC 3501) with the extensions mail clients rely on: STARTTLS, SASL-IR, UIDPLUS, MOVE,
//! SPECIAL-USE, IDLE.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use super::conn::{Conn, NetOptions};
use crate::address::Address;
use crate::encoding::{base64_encode, decode_rfc2047, decode_utf8_or_latin, utf7_imap_decode, utf7_imap_encode};
use crate::model::{AuthKind, Credentials, Mailbox, MailboxRole, Security};
use crate::{MailError, Result};

/// A mailbox as listed by the server.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImapFolder {
    /// Decoded name (UTF-8).
    pub name: String,
    /// Name as sent on the wire (modified UTF-7).
    pub raw_name: String,
    pub delimiter: String,
    pub attributes: Vec<String>,
    pub role: MailboxRole,
    pub selectable: bool,
}

impl ImapFolder {
    /// The store mailbox for this folder.
    pub fn to_mailbox(&self) -> Mailbox {
        let name = if self.delimiter.is_empty() {
            self.name.clone()
        } else {
            self.name.rsplit(self.delimiter.as_str()).next().unwrap_or(&self.name).to_string()
        };
        Mailbox {
            path: self.name.clone(),
            name,
            delimiter: self.delimiter.clone(),
            role: self.role,
            attributes: self.attributes.clone(),
            selectable: self.selectable,
            local_only: false,
            ..Default::default()
        }
    }
}

/// State reported by SELECT / EXAMINE.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectInfo {
    pub exists: u32,
    pub uid_validity: u32,
    pub uid_next: u32,
    pub read_only: bool,
    pub flags: Vec<String>,
}

/// ENVELOPE of a message (RFC 3501 7.4.2), decoded.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Envelope {
    pub date: String,
    pub subject: String,
    pub from: Vec<Address>,
    pub sender: Vec<Address>,
    pub reply_to: Vec<Address>,
    pub to: Vec<Address>,
    pub cc: Vec<Address>,
    pub bcc: Vec<Address>,
    pub in_reply_to: String,
    pub message_id: String,
}

/// One FETCH response.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchedMessage {
    pub seq: u32,
    pub uid: u32,
    pub flags: Vec<String>,
    pub size: u64,
    pub internal_date: String,
    pub envelope: Option<Envelope>,
    /// `BODY[]` / `BODY.PEEK[]` / `RFC822` bytes.
    pub body: Option<Vec<u8>>,
}

/// How [`ImapClient::uid_store`] changes flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StoreMode {
    Add,
    Remove,
    Replace,
}

/// A parsed IMAP value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum V {
    Atom(String),
    Str(Vec<u8>),
    Nil,
    List(Vec<V>),
}

impl V {
    fn text(&self) -> String {
        match self {
            V::Atom(s) => s.clone(),
            V::Str(b) => decode_utf8_or_latin(b),
            V::Nil => String::new(),
            V::List(_) => String::new(),
        }
    }
    fn num(&self) -> u64 {
        self.text().parse().unwrap_or(0)
    }
    fn list(&self) -> &[V] {
        match self {
            V::List(l) => l,
            _ => &[],
        }
    }
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Parser<'a> {
    fn skip_sp(&mut self) {
        while self.i < self.b.len() && self.b[self.i] == b' ' {
            self.i += 1;
        }
    }

    fn values(&mut self, in_list: bool) -> Vec<V> {
        let mut out = Vec::new();
        loop {
            self.skip_sp();
            if self.i >= self.b.len() {
                return out;
            }
            match self.b[self.i] {
                b')' => {
                    self.i += 1;
                    if in_list {
                        return out;
                    }
                }
                b'(' => {
                    self.i += 1;
                    out.push(V::List(self.values(true)));
                }
                b'"' => out.push(self.quoted()),
                b'{' => match self.literal() {
                    Some(v) => out.push(v),
                    None => out.push(self.atom()),
                },
                b'\r' | b'\n' => self.i += 1,
                _ => out.push(self.atom()),
            }
        }
    }

    fn quoted(&mut self) -> V {
        self.i += 1;
        let mut s = Vec::new();
        while self.i < self.b.len() {
            let c = self.b[self.i];
            self.i += 1;
            match c {
                b'\\' if self.i < self.b.len() => {
                    s.push(self.b[self.i]);
                    self.i += 1;
                }
                b'"' => break,
                _ => s.push(c),
            }
        }
        V::Str(s)
    }

    fn literal(&mut self) -> Option<V> {
        let start = self.i;
        let close = self.b[start..].iter().position(|&c| c == b'}')? + start;
        let n: usize = std::str::from_utf8(&self.b[start + 1..close]).ok()?.trim_end_matches('+').parse().ok()?;
        let mut p = close + 1;
        if self.b.get(p) == Some(&b'\r') {
            p += 1;
        }
        if self.b.get(p) == Some(&b'\n') {
            p += 1;
        }
        let end = (p + n).min(self.b.len());
        self.i = end;
        Some(V::Str(self.b[p..end].to_vec()))
    }

    fn atom(&mut self) -> V {
        let start = self.i;
        let mut depth = 0;
        while self.i < self.b.len() {
            let c = self.b[self.i];
            if depth > 0 {
                if c == b']' {
                    depth -= 1;
                }
                self.i += 1;
                continue;
            }
            match c {
                b'[' => depth += 1,
                b' ' | b'(' | b')' | b'\r' | b'\n' => break,
                _ => {}
            }
            self.i += 1;
        }
        if self.i == start {
            self.i += 1;
        }
        let s = String::from_utf8_lossy(&self.b[start..self.i]).into_owned();
        if s.eq_ignore_ascii_case("NIL") {
            V::Nil
        } else {
            V::Atom(s)
        }
    }
}

pub(crate) fn parse_values(b: &[u8]) -> Vec<V> {
    Parser { b, i: 0 }.values(false)
}

/// `{n}` or `{n+}` at the end of a line.
fn literal_len(line: &[u8]) -> Option<usize> {
    if !line.ends_with(b"}") {
        return None;
    }
    let open = line.iter().rposition(|&c| c == b'{')?;
    std::str::from_utf8(&line[open + 1..line.len() - 1]).ok()?.trim_end_matches('+').parse().ok()
}

/// IMAP astring: quoted when possible, literal for CR/LF or 8-bit data.
enum Arg {
    Text(String),
    Literal(Vec<u8>),
}

fn astring(s: &str) -> Arg {
    if s.bytes().any(|b| b == b'\r' || b == b'\n' || b >= 0x80 || b == 0) {
        Arg::Literal(s.as_bytes().to_vec())
    } else {
        Arg::Text(format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")))
    }
}

fn mailbox_arg(name: &str) -> Arg {
    astring(&utf7_imap_encode(name))
}

fn check_set(set: &str) -> Result<()> {
    if set.is_empty() || !set.bytes().all(|b| b.is_ascii_digit() || b == b':' || b == b',' || b == b'*') {
        return Err(MailError::InvalidInput(format!("bad UID set {set:?}")));
    }
    Ok(())
}

/// Response of one command.
pub(crate) struct Response {
    /// Untagged lines without the leading `* `, literals inline.
    pub untagged: Vec<Vec<u8>>,
    /// Text after `TAG OK`.
    pub text: String,
}

fn response_code(text: &str, code: &str) -> Option<String> {
    let start = text.find(&format!("[{code}"))?;
    let end = text[start..].find(']')? + start;
    Some(text[start + 1 + code.len()..end].trim().to_string())
}

/// An IMAP connection. Commands are synchronous; one command at a time.
pub struct ImapClient {
    conn: Conn,
    tag: u32,
    caps: Vec<String>,
    host: String,
}

fn parse_addresses(v: &V) -> Vec<Address> {
    let mut out = Vec::new();
    for a in v.list() {
        let f = a.list();
        if f.len() < 4 {
            continue;
        }
        let (mailbox, host) = (f[2].text(), f[3].text());
        if matches!(f[3], V::Nil) || mailbox.is_empty() {
            continue; // group start / end
        }
        out.push(Address { name: decode_rfc2047(&f[0].text()), email: format!("{mailbox}@{host}") });
    }
    out
}

fn parse_envelope(v: &V) -> Envelope {
    let f = v.list();
    let g = |i: usize| f.get(i).cloned().unwrap_or(V::Nil);
    Envelope {
        date: g(0).text(),
        subject: decode_rfc2047(&g(1).text()),
        from: parse_addresses(&g(2)),
        sender: parse_addresses(&g(3)),
        reply_to: parse_addresses(&g(4)),
        to: parse_addresses(&g(5)),
        cc: parse_addresses(&g(6)),
        bcc: parse_addresses(&g(7)),
        in_reply_to: g(8).text(),
        message_id: g(9).text(),
    }
}

/// Parses `<seq> FETCH (…)` (without the leading `* `).
pub(crate) fn parse_fetch(line: &[u8]) -> Option<FetchedMessage> {
    let vals = parse_values(line);
    if vals.len() < 3 || !vals[1].text().eq_ignore_ascii_case("FETCH") {
        return None;
    }
    let mut m = FetchedMessage { seq: vals[0].num() as u32, ..Default::default() };
    let items = vals[2].list();
    let mut i = 0;
    while i + 1 < items.len() {
        let key = items[i].text().to_ascii_uppercase();
        let val = &items[i + 1];
        match key.as_str() {
            "UID" => m.uid = val.num() as u32,
            "FLAGS" => m.flags = val.list().iter().map(V::text).collect(),
            "RFC822.SIZE" => m.size = val.num(),
            "INTERNALDATE" => m.internal_date = val.text(),
            "ENVELOPE" => m.envelope = Some(parse_envelope(val)),
            k if k == "RFC822" || (k.starts_with("BODY[") && k.ends_with(']')) || k.starts_with("BODY[]<") => {
                if let V::Str(b) = val {
                    m.body = Some(b.clone());
                } else {
                    m.body = Some(Vec::new());
                }
            }
            _ => {}
        }
        i += 2;
    }
    Some(m)
}

/// Compact UID set: `1:3,7,9:12`.
pub fn uid_set(uids: &[u32]) -> String {
    let mut v = uids.to_vec();
    v.sort_unstable();
    v.dedup();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i < v.len() {
        let start = v[i];
        let mut end = start;
        while i + 1 < v.len() && v[i + 1] == end + 1 {
            i += 1;
            end = v[i];
        }
        out.push(if start == end { start.to_string() } else { format!("{start}:{end}") });
        i += 1;
    }
    out.join(",")
}

impl ImapClient {
    /// Connects and reads the greeting. `Security::StartTls` upgrades before returning and fails if the server
    /// does not offer STARTTLS (there is no silent fallback to plain text).
    pub fn connect(host: &str, port: u16, security: Security, opts: &NetOptions) -> Result<ImapClient> {
        let sec = security.resolve(port);
        let conn = Conn::connect(host, port, sec == Security::Tls, opts)?;
        let mut c = ImapClient { conn, tag: 0, caps: Vec::new(), host: host.to_string() };
        let greeting = String::from_utf8_lossy(&c.conn.read_line()?).into_owned();
        if greeting.starts_with("* BYE") {
            return Err(MailError::Network(format!("{host} refused the connection: {greeting}")));
        }
        if !greeting.starts_with("* OK") && !greeting.starts_with("* PREAUTH") {
            return Err(MailError::Protocol(format!("{host} is not an IMAP server: {greeting}")));
        }
        match response_code(&greeting, "CAPABILITY") {
            Some(caps) => c.caps = caps.split_whitespace().map(|s| s.to_ascii_uppercase()).collect(),
            None => {
                c.refresh_capabilities()?;
            }
        }
        if sec == Security::StartTls {
            if !c.has_capability("STARTTLS") {
                return Err(MailError::Unsupported(format!("{host} does not offer STARTTLS")));
            }
            c.run(&[Arg::Text("STARTTLS".into())], "STARTTLS")?;
            c.conn.start_tls()?;
            c.refresh_capabilities()?;
        }
        Ok(c)
    }

    /// Capabilities in upper case (`IMAP4REV1`, `IDLE`, `AUTH=PLAIN`, …).
    pub fn capabilities(&self) -> &[String] {
        &self.caps
    }

    pub fn has_capability(&self, cap: &str) -> bool {
        self.caps.iter().any(|c| c.eq_ignore_ascii_case(cap))
    }

    /// True when the connection is encrypted.
    pub fn is_tls(&self) -> bool {
        self.conn.is_tls()
    }

    /// CAPABILITY.
    pub fn refresh_capabilities(&mut self) -> Result<Vec<String>> {
        let r = self.run(&[Arg::Text("CAPABILITY".into())], "CAPABILITY")?;
        let mut caps = Vec::new();
        for l in &r.untagged {
            let s = String::from_utf8_lossy(l);
            if let Some(rest) = s.strip_prefix("CAPABILITY ") {
                caps.extend(rest.split_whitespace().map(|c| c.to_ascii_uppercase()));
            }
        }
        self.caps = caps.clone();
        Ok(caps)
    }

    fn next_tag(&mut self) -> String {
        self.tag += 1;
        format!("E{:04}", self.tag)
    }

    /// Sends a command (literals wait for the `+` continuation) and reads up to its tagged status.
    fn run(&mut self, args: &[Arg], what: &str) -> Result<Response> {
        let tag = self.next_tag();
        let mut untagged = Vec::new();
        let mut line = tag.clone().into_bytes();
        for a in args {
            line.push(b' ');
            match a {
                Arg::Text(t) => line.extend_from_slice(t.as_bytes()),
                Arg::Literal(data) => {
                    line.extend_from_slice(format!("{{{}}}\r\n", data.len()).as_bytes());
                    self.conn.write_all(&line)?;
                    line.clear();
                    self.wait_continuation(&tag, &mut untagged, what)?;
                    line.extend_from_slice(data);
                }
            }
        }
        line.extend_from_slice(b"\r\n");
        self.conn.write_all(&line)?;
        self.read_tagged(&tag, untagged, what)
    }

    fn read_logical(&mut self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        loop {
            let line = self.conn.read_line()?;
            let lit = literal_len(&line);
            out.extend_from_slice(&line);
            match lit {
                Some(n) => {
                    out.extend_from_slice(b"\r\n");
                    out.extend(self.conn.read_exact(n)?);
                }
                None => return Ok(out),
            }
        }
    }

    fn wait_continuation(&mut self, tag: &str, untagged: &mut Vec<Vec<u8>>, what: &str) -> Result<()> {
        loop {
            let l = self.read_logical()?;
            if l.starts_with(b"+") {
                return Ok(());
            }
            if let Some(rest) = l.strip_prefix(b"* ") {
                untagged.push(rest.to_vec());
                continue;
            }
            if l.starts_with(tag.as_bytes()) {
                let text = String::from_utf8_lossy(&l[tag.len()..]).trim().to_string();
                return Err(MailError::Protocol(format!("{what}: {text}")));
            }
        }
    }

    fn read_tagged(&mut self, tag: &str, mut untagged: Vec<Vec<u8>>, what: &str) -> Result<Response> {
        loop {
            let l = self.read_logical()?;
            if let Some(rest) = l.strip_prefix(b"* ") {
                if rest.starts_with(b"BYE") && what != "LOGOUT" {
                    return Err(MailError::Network(format!(
                        "{} closed the session: {}",
                        self.host,
                        String::from_utf8_lossy(rest)
                    )));
                }
                untagged.push(rest.to_vec());
                continue;
            }
            if l.len() > tag.len() && l.starts_with(tag.as_bytes()) && l[tag.len()] == b' ' {
                let rest = String::from_utf8_lossy(&l[tag.len() + 1..]).into_owned();
                let (status, text) = rest.split_once(' ').unwrap_or((rest.as_str(), ""));
                if let Some(caps) = response_code(text, "CAPABILITY") {
                    self.caps = caps.split_whitespace().map(|s| s.to_ascii_uppercase()).collect();
                }
                return match status.to_ascii_uppercase().as_str() {
                    "OK" => Ok(Response { untagged, text: text.to_string() }),
                    _ => Err(MailError::Protocol(format!("{what}: {}", text.trim()))),
                };
            }
            // Continuation requests and garbage are ignored.
        }
    }

    fn auth_error(e: MailError) -> MailError {
        match e {
            MailError::Protocol(m) => MailError::Auth(m),
            other => other,
        }
    }

    /// LOGIN (falls back to AUTHENTICATE PLAIN when the server has LOGINDISABLED).
    pub fn login(&mut self, username: &str, password: &str) -> Result<()> {
        if self.has_capability("LOGINDISABLED") {
            return self.authenticate_plain(username, password);
        }
        self.run(&[Arg::Text("LOGIN".into()), astring(username), astring(password)], "LOGIN")
            .map_err(Self::auth_error)?;
        // Servers may announce more capabilities once signed in.
        let _ = self.refresh_capabilities();
        Ok(())
    }

    fn authenticate_sasl(&mut self, mech: &str, initial: &[u8]) -> Result<()> {
        let tag = self.next_tag();
        let b64 = base64_encode(initial);
        if self.has_capability("SASL-IR") {
            self.conn.write_all(format!("{tag} AUTHENTICATE {mech} {b64}\r\n").as_bytes())?;
        } else {
            self.conn.write_all(format!("{tag} AUTHENTICATE {mech}\r\n").as_bytes())?;
            let mut u = Vec::new();
            self.wait_continuation(&tag, &mut u, "AUTHENTICATE").map_err(Self::auth_error)?;
            self.conn.write_all(format!("{b64}\r\n").as_bytes())?;
        }
        loop {
            let l = self.read_logical()?;
            if l.starts_with(b"+") {
                // An error challenge (XOAUTH2 sends JSON details): answer empty to get the tagged NO.
                self.conn.write_all(b"\r\n")?;
                continue;
            }
            if l.starts_with(b"* ") {
                continue;
            }
            if l.starts_with(tag.as_bytes()) {
                let rest = String::from_utf8_lossy(&l[tag.len()..]).trim().to_string();
                if rest.to_ascii_uppercase().starts_with("OK") {
                    if let Some(caps) = response_code(&rest, "CAPABILITY") {
                        self.caps = caps.split_whitespace().map(|s| s.to_ascii_uppercase()).collect();
                    } else {
                        let _ = self.refresh_capabilities();
                    }
                    return Ok(());
                }
                return Err(MailError::Auth(format!("AUTHENTICATE {mech}: {rest}")));
            }
        }
    }

    /// AUTHENTICATE PLAIN (RFC 4616).
    pub fn authenticate_plain(&mut self, username: &str, password: &str) -> Result<()> {
        let mut msg = vec![0u8];
        msg.extend_from_slice(username.as_bytes());
        msg.push(0);
        msg.extend_from_slice(password.as_bytes());
        self.authenticate_sasl("PLAIN", &msg)
    }

    /// AUTHENTICATE XOAUTH2 with an access token obtained by the host (Gmail, Outlook).
    pub fn authenticate_xoauth2(&mut self, username: &str, access_token: &str) -> Result<()> {
        let msg = format!("user={username}\x01auth=Bearer {access_token}\x01\x01");
        self.authenticate_sasl("XOAUTH2", msg.as_bytes())
    }

    /// Signs in with `creds`: OAuth2 → XOAUTH2; password → LOGIN (or PLAIN when LOGIN is disabled).
    pub fn authenticate(&mut self, creds: &Credentials) -> Result<()> {
        match creds.kind {
            AuthKind::OAuth2 => self.authenticate_xoauth2(&creds.username, &creds.secret),
            AuthKind::Password => self.login(&creds.username, &creds.secret),
        }
    }

    /// All mailboxes (`LIST "" "*"`, with `RETURN (SPECIAL-USE)` when supported). Roles come from special-use
    /// attributes, then from well-known names.
    pub fn list(&mut self) -> Result<Vec<ImapFolder>> {
        let mut args = vec![Arg::Text("LIST".into()), Arg::Text("\"\"".into()), Arg::Text("\"*\"".into())];
        if self.has_capability("SPECIAL-USE") && self.has_capability("LIST-EXTENDED") {
            args.push(Arg::Text("RETURN (SPECIAL-USE)".into()));
        }
        let r = self.run(&args, "LIST")?;
        let mut out = Vec::new();
        for l in &r.untagged {
            let v = parse_values(l);
            if v.len() < 4 || !v[0].text().eq_ignore_ascii_case("LIST") {
                continue;
            }
            let attributes: Vec<String> = v[1].list().iter().map(V::text).collect();
            let delimiter = v[2].text();
            let raw_name = v[3].text();
            let name = utf7_imap_decode(&raw_name);
            let selectable = !attributes
                .iter()
                .any(|a| a.eq_ignore_ascii_case("\\Noselect") || a.eq_ignore_ascii_case("\\NonExistent"));
            let role = Mailbox::role_for(&name, &attributes);
            out.push(ImapFolder { name, raw_name, delimiter, attributes, role, selectable });
        }
        Ok(out)
    }

    fn select_cmd(&mut self, cmd: &str, mailbox: &str) -> Result<SelectInfo> {
        let r = self.run(&[Arg::Text(cmd.into()), mailbox_arg(mailbox)], cmd)?;
        let mut info =
            SelectInfo { read_only: r.text.to_ascii_uppercase().contains("[READ-ONLY]"), ..Default::default() };
        for l in &r.untagged {
            let s = String::from_utf8_lossy(l);
            let mut words = s.split_whitespace();
            let first = words.next().unwrap_or("");
            let second = words.next().unwrap_or("");
            if second.eq_ignore_ascii_case("EXISTS") {
                info.exists = first.parse().unwrap_or(0);
            }
            if let Some(v) = response_code(&s, "UIDVALIDITY") {
                info.uid_validity = v.parse().unwrap_or(0);
            }
            if let Some(v) = response_code(&s, "UIDNEXT") {
                info.uid_next = v.parse().unwrap_or(0);
            }
            if first.eq_ignore_ascii_case("FLAGS") {
                let vals = parse_values(l);
                if let Some(f) = vals.get(1) {
                    info.flags = f.list().iter().map(V::text).collect();
                }
            }
        }
        Ok(info)
    }

    /// SELECT (read-write).
    pub fn select(&mut self, mailbox: &str) -> Result<SelectInfo> {
        self.select_cmd("SELECT", mailbox)
    }

    /// EXAMINE (read-only; does not clear `\Recent`).
    pub fn examine(&mut self, mailbox: &str) -> Result<SelectInfo> {
        self.select_cmd("EXAMINE", mailbox)
    }

    /// UID SEARCH with raw criteria (`ALL`, `UNSEEN`, `UID 100:*`, `SINCE 1-Jan-2026`).
    pub fn uid_search(&mut self, criteria: &str) -> Result<Vec<u32>> {
        if criteria.contains(['\r', '\n']) {
            return Err(MailError::InvalidInput("bad search criteria".into()));
        }
        let r = self.run(&[Arg::Text(format!("UID SEARCH {criteria}"))], "SEARCH")?;
        let mut uids = Vec::new();
        for l in &r.untagged {
            let s = String::from_utf8_lossy(l);
            if let Some(rest) = s.strip_prefix("SEARCH") {
                uids.extend(rest.split_whitespace().filter_map(|t| t.parse::<u32>().ok()));
            }
        }
        uids.sort_unstable();
        Ok(uids)
    }

    /// UID FETCH `set` with raw item list (`(UID FLAGS RFC822.SIZE ENVELOPE BODY.PEEK[])`).
    pub fn uid_fetch(&mut self, set: &str, items: &str) -> Result<Vec<FetchedMessage>> {
        if set.is_empty() {
            return Ok(Vec::new());
        }
        check_set(set)?;
        if items.contains(['\r', '\n']) {
            return Err(MailError::InvalidInput("bad FETCH items".into()));
        }
        let r = self.run(&[Arg::Text(format!("UID FETCH {set} {items}"))], "FETCH")?;
        Ok(r.untagged.iter().filter_map(|l| parse_fetch(l)).filter(|m| m.uid != 0).collect())
    }

    /// UID STORE `set` ±FLAGS.SILENT.
    pub fn uid_store(&mut self, set: &str, mode: StoreMode, flags: &[String]) -> Result<()> {
        check_set(set)?;
        let op = match mode {
            StoreMode::Add => "+FLAGS.SILENT",
            StoreMode::Remove => "-FLAGS.SILENT",
            StoreMode::Replace => "FLAGS.SILENT",
        };
        let list: Vec<&str> =
            flags.iter().map(|f| f.as_str()).filter(|f| !f.contains(['(', ')', '\r', '\n', ' '])).collect();
        self.run(&[Arg::Text(format!("UID STORE {set} {op} ({})", list.join(" ")))], "STORE")?;
        Ok(())
    }

    /// UID COPY to `dest`.
    pub fn uid_copy(&mut self, set: &str, dest: &str) -> Result<()> {
        check_set(set)?;
        self.run(&[Arg::Text(format!("UID COPY {set}")), mailbox_arg(dest)], "COPY")?;
        Ok(())
    }

    /// UID MOVE to `dest`; without the MOVE extension: COPY, `\Deleted`, then UID EXPUNGE (UIDPLUS) or EXPUNGE.
    pub fn uid_move(&mut self, set: &str, dest: &str) -> Result<()> {
        check_set(set)?;
        if self.has_capability("MOVE") {
            self.run(&[Arg::Text(format!("UID MOVE {set}")), mailbox_arg(dest)], "MOVE")?;
            return Ok(());
        }
        self.uid_copy(set, dest)?;
        self.uid_store(set, StoreMode::Add, &["\\Deleted".to_string()])?;
        if self.has_capability("UIDPLUS") {
            self.uid_expunge(set)
        } else {
            self.expunge()
        }
    }

    /// APPEND a message with flags; returns its UID when the server reports APPENDUID (UIDPLUS).
    pub fn append(&mut self, mailbox: &str, flags: &[String], raw: &[u8]) -> Result<Option<u32>> {
        let mut args = vec![Arg::Text("APPEND".into()), mailbox_arg(mailbox)];
        let flags: Vec<&String> = flags.iter().filter(|f| !f.contains(['(', ')', '\r', '\n', ' '])).collect();
        if !flags.is_empty() {
            args.push(Arg::Text(format!("({})", flags.iter().map(|f| f.as_str()).collect::<Vec<_>>().join(" "))));
        }
        args.push(Arg::Literal(raw.to_vec()));
        let r = self.run(&args, "APPEND")?;
        Ok(response_code(&r.text, "APPENDUID").and_then(|v| v.split_whitespace().nth(1).and_then(|u| u.parse().ok())))
    }

    /// EXPUNGE all `\Deleted` messages of the selected mailbox.
    pub fn expunge(&mut self) -> Result<()> {
        self.run(&[Arg::Text("EXPUNGE".into())], "EXPUNGE")?;
        Ok(())
    }

    /// UID EXPUNGE (UIDPLUS): only the given `\Deleted` messages.
    pub fn uid_expunge(&mut self, set: &str) -> Result<()> {
        check_set(set)?;
        self.run(&[Arg::Text(format!("UID EXPUNGE {set}"))], "EXPUNGE")?;
        Ok(())
    }

    /// NOOP (keeps the session alive, collects updates).
    pub fn noop(&mut self) -> Result<()> {
        self.run(&[Arg::Text("NOOP".into())], "NOOP")?;
        Ok(())
    }

    /// IDLE (RFC 2177) on the selected mailbox for at most `timeout` (capped at 29 minutes). Returns true when
    /// the server reported a change (new, expunged or re-flagged messages), false on timeout.
    pub fn idle(&mut self, timeout: Duration) -> Result<bool> {
        if !self.has_capability("IDLE") {
            return Err(MailError::Unsupported(format!("{} does not support IDLE", self.host)));
        }
        let tag = self.next_tag();
        self.conn.write_all(format!("{tag} IDLE\r\n").as_bytes())?;
        let mut pre = Vec::new();
        self.wait_continuation(&tag, &mut pre, "IDLE")?;
        let is_change = |l: &[u8]| {
            let s = String::from_utf8_lossy(l).to_ascii_uppercase();
            s.contains(" EXISTS") || s.contains(" EXPUNGE") || s.contains(" FETCH") || s.contains(" RECENT")
        };
        let mut changed = pre.iter().any(|l| is_change(l));
        if !changed {
            self.conn.set_read_timeout(timeout.min(Duration::from_secs(29 * 60)).max(Duration::from_millis(10)));
            let r = self.conn.read_line();
            self.conn.set_read_timeout(self.conn.default_timeout());
            match r {
                Ok(l) => changed = l.starts_with(b"* ") && is_change(&l[2..]),
                Err(MailError::Timeout(_)) => {}
                Err(e) => return Err(e),
            }
        }
        self.conn.write_all(b"DONE\r\n")?;
        self.read_tagged(&tag, Vec::new(), "IDLE")?;
        Ok(changed)
    }

    /// LOGOUT and close.
    pub fn logout(mut self) -> Result<()> {
        let r = self.run(&[Arg::Text("LOGOUT".into())], "LOGOUT");
        self.conn.close();
        r.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_fetch_with_envelope_and_literal() {
        let line = b"12 FETCH (UID 345 FLAGS (\\Seen \\Flagged) RFC822.SIZE 44 INTERNALDATE \"01-Jul-2003 10:52:37 +0200\" \
ENVELOPE (\"Tue, 1 Jul 2003 10:52:37 +0200\" \"=?UTF-8?B?0J/RgNC40LLQtdGC?=\" ((\"Irina\" NIL \"irina\" \"example.com\")) NIL NIL \
((NIL NIL \"team\" NIL)(NIL NIL \"a\" \"x.org\")(NIL NIL NIL NIL)) NIL NIL \"<p@x>\" \"<m@x>\") BODY[] {11}\r\nHello\r\n(x)\n)";
        let m = parse_fetch(line).unwrap();
        assert_eq!((m.seq, m.uid, m.size), (12, 345, 44));
        assert_eq!(m.flags, vec!["\\Seen", "\\Flagged"]);
        assert_eq!(m.body.as_deref(), Some(&b"Hello\r\n(x)\n"[..]));
        let e = m.envelope.unwrap();
        assert_eq!(e.subject, "Привет");
        assert_eq!(e.from, vec![Address::new("Irina", "irina@example.com")]);
        assert_eq!(e.to, vec![Address::new("", "a@x.org")]);
        assert_eq!(e.message_id, "<m@x>");
        assert_eq!(e.in_reply_to, "<p@x>");
    }

    #[test]
    fn parses_list_lines_and_sets() {
        let v = parse_values(b"LIST (\\HasNoChildren \\Sent) \"/\" \"&BB4EQgQ,BEAEMAQyBDsENQQ9BD0ESwQ1-\"");
        assert_eq!(v[0].text(), "LIST");
        assert_eq!(v[1].list().len(), 2);
        assert_eq!(utf7_imap_decode(&v[3].text()), "Отправленные");
        let v = parse_values(b"LIST () NIL INBOX");
        assert_eq!(v[2], V::Nil);
        assert_eq!(uid_set(&[5, 1, 2, 3, 9, 10, 7]), "1:3,5,7,9:10");
        assert_eq!(uid_set(&[]), "");
        assert_eq!(literal_len(b"* 1 FETCH (BODY[] {123}"), Some(123));
        assert_eq!(literal_len(b"a {5+}"), Some(5));
        assert_eq!(literal_len(b"no literal}"), None);
        assert_eq!(response_code("OK [APPENDUID 38505 3955] done", "APPENDUID").as_deref(), Some("38505 3955"));
        let v = parse_values(b"1 FETCH (BODY[HEADER.FIELDS (FROM TO)] \"x\")");
        assert_eq!(v[2].list()[0].text(), "BODY[HEADER.FIELDS (FROM TO)]");
    }
}
