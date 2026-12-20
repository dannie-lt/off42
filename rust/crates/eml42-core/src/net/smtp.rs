//! SMTP submission client (RFC 5321, 6409): implicit TLS (465) or STARTTLS (587), AUTH PLAIN / LOGIN / XOAUTH2.

use super::conn::{Conn, NetOptions};
use crate::encoding::{base64_decode, base64_encode};
use crate::model::{AuthKind, Credentials, Security};
use crate::{MailError, Result};

/// One SMTP reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmtpReply {
    pub code: u16,
    /// Text lines joined with `\n`, without the codes.
    pub text: String,
}

/// An SMTP session.
pub struct SmtpClient {
    conn: Conn,
    extensions: Vec<String>,
    host: String,
    ehlo_name: String,
}

/// Normalizes line ends to CRLF, dot-stuffs lines starting with `.` (RFC 5321 4.5.2) and appends the
/// `.` terminator.
pub fn dot_stuff(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() + 64);
    let mut lines: Vec<&[u8]> = raw.split(|&c| c == b'\n').collect();
    if lines.last().is_some_and(|l| l.is_empty()) {
        lines.pop();
    }
    for line in lines {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.starts_with(b".") {
            out.push(b'.');
        }
        out.extend_from_slice(line);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b".\r\n");
    out
}

/// Removes a header field (with its folded lines) from the header block of raw bytes (used to drop `Bcc`).
pub fn remove_header(raw: &[u8], name: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut in_head = true;
    let mut skipping = false;
    let prefix = format!("{}:", name.to_ascii_lowercase());
    let mut rest = raw;
    while !rest.is_empty() {
        let end = rest.iter().position(|&c| c == b'\n').map(|p| p + 1).unwrap_or(rest.len());
        let line = &rest[..end];
        rest = &rest[end..];
        if in_head {
            let content = line.strip_suffix(b"\n").unwrap_or(line);
            let content = content.strip_suffix(b"\r").unwrap_or(content);
            if content.is_empty() {
                in_head = false;
                skipping = false;
            } else if line[0] == b' ' || line[0] == b'\t' {
                if skipping {
                    continue;
                }
            } else {
                skipping =
                    content.len() >= prefix.len() && content[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes());
                if skipping {
                    continue;
                }
            }
        }
        out.extend_from_slice(line);
    }
    out
}

fn check_address(a: &str) -> Result<&str> {
    let a = a.trim();
    if a.is_empty() || a.contains(['\r', '\n', '<', '>', ' ']) {
        return Err(MailError::InvalidInput(format!("invalid address: {a:?}")));
    }
    Ok(a)
}

impl SmtpClient {
    /// Connects, reads the greeting, sends EHLO and, for STARTTLS, upgrades and repeats EHLO. Fails if
    /// `Security::StartTls` is requested and the server does not offer it.
    pub fn connect(host: &str, port: u16, security: Security, opts: &NetOptions) -> Result<SmtpClient> {
        let sec = security.resolve(port);
        let conn = Conn::connect(host, port, sec == Security::Tls, opts)?;
        let ehlo_name = match conn.local_ip() {
            Some(std::net::IpAddr::V4(ip)) => format!("[{ip}]"),
            Some(std::net::IpAddr::V6(ip)) => format!("[IPv6:{ip}]"),
            None => "[127.0.0.1]".to_string(),
        };
        let mut c = SmtpClient { conn, extensions: Vec::new(), host: host.to_string(), ehlo_name };
        let greet = c.read_reply()?;
        if greet.code != 220 {
            return Err(MailError::Protocol(format!("{host} refused the connection: {} {}", greet.code, greet.text)));
        }
        c.ehlo()?;
        if sec == Security::StartTls {
            if !c.has_extension("STARTTLS") {
                return Err(MailError::Unsupported(format!("{host} does not offer STARTTLS")));
            }
            c.expect("STARTTLS", &[220])?;
            c.conn.start_tls()?;
            c.ehlo()?;
        }
        Ok(c)
    }

    /// EHLO keywords in upper case (`AUTH PLAIN LOGIN`, `SIZE 35882577`, `STARTTLS`, …).
    pub fn extensions(&self) -> &[String] {
        &self.extensions
    }

    /// True when an EHLO keyword (first word) matches.
    pub fn has_extension(&self, name: &str) -> bool {
        self.extensions.iter().any(|e| e.split_whitespace().next().is_some_and(|k| k.eq_ignore_ascii_case(name)))
    }

    /// SASL mechanisms from `AUTH …`.
    pub fn auth_mechanisms(&self) -> Vec<String> {
        self.extensions
            .iter()
            .filter_map(|e| e.strip_prefix("AUTH ").or_else(|| e.strip_prefix("AUTH=")))
            .flat_map(|m| m.split_whitespace().map(str::to_string))
            .collect()
    }

    pub fn is_tls(&self) -> bool {
        self.conn.is_tls()
    }

    fn ehlo(&mut self) -> Result<()> {
        self.conn.write_all(format!("EHLO {}\r\n", self.ehlo_name).as_bytes())?;
        let r = self.read_reply()?;
        if r.code != 250 {
            // Very old servers: HELO without extensions.
            let r = self.command(&format!("HELO {}", self.ehlo_name))?;
            if r.code != 250 {
                return Err(MailError::Protocol(format!("HELO: {} {}", r.code, r.text)));
            }
            self.extensions.clear();
            return Ok(());
        }
        self.extensions = r.text.lines().skip(1).map(|l| l.trim().to_ascii_uppercase()).collect();
        Ok(())
    }

    fn read_reply(&mut self) -> Result<SmtpReply> {
        let mut text = Vec::new();
        loop {
            let line = String::from_utf8_lossy(&self.conn.read_line()?).into_owned();
            if line.len() < 3 {
                return Err(MailError::Protocol(format!("bad SMTP reply: {line:?}")));
            }
            let code: u16 = line[..3].parse().map_err(|_| MailError::Protocol(format!("bad SMTP reply: {line:?}")))?;
            text.push(line.get(4..).unwrap_or("").to_string());
            if line.as_bytes().get(3) != Some(&b'-') {
                return Ok(SmtpReply { code, text: text.join("\n") });
            }
        }
    }

    /// Sends one command line and reads the reply.
    pub fn command(&mut self, line: &str) -> Result<SmtpReply> {
        if line.contains(['\r', '\n']) {
            return Err(MailError::InvalidInput("line break in SMTP command".into()));
        }
        self.conn.write_all(format!("{line}\r\n").as_bytes())?;
        self.read_reply()
    }

    fn expect(&mut self, line: &str, codes: &[u16]) -> Result<SmtpReply> {
        let r = self.command(line)?;
        if codes.contains(&r.code) {
            Ok(r)
        } else {
            let verb = line.split_whitespace().next().unwrap_or(line);
            Err(MailError::Protocol(format!("{verb}: {} {}", r.code, r.text)))
        }
    }

    fn auth_result(&self, r: SmtpReply, mech: &str) -> Result<()> {
        match r.code {
            235 => Ok(()),
            _ => Err(MailError::Auth(format!("AUTH {mech}: {} {}", r.code, r.text))),
        }
    }

    /// AUTH PLAIN.
    pub fn auth_plain(&mut self, username: &str, password: &str) -> Result<()> {
        let mut msg = vec![0u8];
        msg.extend_from_slice(username.as_bytes());
        msg.push(0);
        msg.extend_from_slice(password.as_bytes());
        let r = self.command(&format!("AUTH PLAIN {}", base64_encode(&msg)))?;
        self.auth_result(r, "PLAIN")
    }

    /// AUTH LOGIN.
    pub fn auth_login(&mut self, username: &str, password: &str) -> Result<()> {
        let r = self.command("AUTH LOGIN")?;
        if r.code != 334 {
            return self.auth_result(r, "LOGIN");
        }
        let r = self.command(&base64_encode(username.as_bytes()))?;
        if r.code != 334 {
            return self.auth_result(r, "LOGIN");
        }
        let r = self.command(&base64_encode(password.as_bytes()))?;
        self.auth_result(r, "LOGIN")
    }

    /// AUTH XOAUTH2 with a host-obtained access token.
    pub fn auth_xoauth2(&mut self, username: &str, access_token: &str) -> Result<()> {
        let msg = format!("user={username}\x01auth=Bearer {access_token}\x01\x01");
        let r = self.command(&format!("AUTH XOAUTH2 {}", base64_encode(msg.as_bytes())))?;
        if r.code == 334 {
            // Error details (base64 JSON); an empty line ends the exchange with the final error.
            let details = String::from_utf8_lossy(&base64_decode(r.text.as_bytes())).into_owned();
            let fin = self.command("")?;
            return Err(MailError::Auth(format!("AUTH XOAUTH2: {} {} {details}", fin.code, fin.text)));
        }
        self.auth_result(r, "XOAUTH2")
    }

    /// Signs in with `creds`: OAuth2 → XOAUTH2; password → PLAIN when offered (or no list is given), else LOGIN.
    pub fn authenticate(&mut self, creds: &Credentials) -> Result<()> {
        match creds.kind {
            AuthKind::OAuth2 => self.auth_xoauth2(&creds.username, &creds.secret),
            AuthKind::Password => {
                let mechs = self.auth_mechanisms();
                if mechs.iter().any(|m| m == "PLAIN") || mechs.is_empty() {
                    self.auth_plain(&creds.username, &creds.secret)
                } else if mechs.iter().any(|m| m == "LOGIN") {
                    self.auth_login(&creds.username, &creds.secret)
                } else {
                    Err(MailError::Unsupported(format!(
                        "{} offers no password sign-in ({})",
                        self.host,
                        mechs.join(" ")
                    )))
                }
            }
        }
    }

    /// MAIL FROM, RCPT TO for every recipient, DATA with dot-stuffing. A rejected recipient aborts the
    /// transaction (RSET) and names the address. The raw message should not contain a Bcc header.
    pub fn send(&mut self, from: &str, recipients: &[String], raw: &[u8]) -> Result<()> {
        if recipients.is_empty() {
            return Err(MailError::InvalidInput("the message has no recipients".into()));
        }
        let from = check_address(from)?;
        let mut mail = format!("MAIL FROM:<{from}>");
        if self.has_extension("SIZE") {
            mail.push_str(&format!(" SIZE={}", raw.len()));
        }
        if self.has_extension("8BITMIME") && raw.iter().any(|b| *b >= 0x80) {
            mail.push_str(" BODY=8BITMIME");
        }
        if self.has_extension("SMTPUTF8") && (!from.is_ascii() || recipients.iter().any(|r| !r.is_ascii())) {
            mail.push_str(" SMTPUTF8");
        }
        if let Err(e) = self.expect(&mail, &[250]) {
            let _ = self.command("RSET");
            return Err(e);
        }
        for r in recipients {
            let r = check_address(r)?;
            let rep = self.command(&format!("RCPT TO:<{r}>"))?;
            if rep.code != 250 && rep.code != 251 {
                let _ = self.command("RSET");
                return Err(MailError::Protocol(format!("recipient {r} rejected: {} {}", rep.code, rep.text)));
            }
        }
        if let Err(e) = self.expect("DATA", &[354]) {
            let _ = self.command("RSET");
            return Err(e);
        }
        self.conn.write_all(&dot_stuff(raw))?;
        let done = self.read_reply()?;
        if done.code != 250 {
            return Err(MailError::Protocol(format!("message rejected: {} {}", done.code, done.text)));
        }
        Ok(())
    }

    /// QUIT and close.
    pub fn quit(mut self) -> Result<()> {
        let r = self.command("QUIT");
        self.conn.close();
        r.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dot_stuffing_and_crlf() {
        assert_eq!(dot_stuff(b".start\nmid\r\n..two\n"), b"..start\r\nmid\r\n...two\r\n.\r\n");
        assert_eq!(dot_stuff(b"x"), b"x\r\n.\r\n");
    }

    #[test]
    fn removes_bcc_only_from_header() {
        let raw = b"From: a@b\r\nBcc: x@y,\r\n z@w\r\nSubject: s\r\n\r\nBcc: body stays\r\n";
        assert_eq!(remove_header(raw, "Bcc"), b"From: a@b\r\nSubject: s\r\n\r\nBcc: body stays\r\n");
        assert_eq!(remove_header(b"BCC: q@r\nX: 1\n\nb", "bcc"), b"X: 1\n\nb");
    }
}
