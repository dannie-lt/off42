//! Local fake IMAP and SMTP servers for the network tests (plain TCP, STARTTLS and implicit TLS with a CA made
//! in the test by rcgen). They implement just what the client sends, in the style of the iOS EmlTests servers.
#![allow(dead_code, clippy::enum_variant_names)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use base64::Engine;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};

pub struct TestCa {
    pub ca_der: Vec<u8>,
    pub server: Arc<ServerConfig>,
}

/// A CA and a `localhost` server certificate signed by it.
pub fn test_ca() -> TestCa {
    let mut ca_params = rcgen::CertificateParams::new(Vec::<String>::new()).unwrap();
    ca_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
    ca_params.distinguished_name.push(rcgen::DnType::CommonName, "EML42 Test CA");
    let ca_key = rcgen::KeyPair::generate().unwrap();
    let ca = ca_params.self_signed(&ca_key).unwrap();
    let leaf_params = rcgen::CertificateParams::new(vec!["localhost".to_string()]).unwrap();
    let leaf_key = rcgen::KeyPair::generate().unwrap();
    let leaf = leaf_params.signed_by(&leaf_key, &ca, &ca_key).unwrap();
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![leaf.der().clone(), ca.der().clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der())),
        )
        .unwrap();
    TestCa { ca_der: ca.der().to_vec(), server: Arc::new(cfg) }
}

pub fn ca_cert(ca: &TestCa) -> CertificateDer<'static> {
    CertificateDer::from(ca.ca_der.clone())
}

/// How a fake server secures connections.
#[derive(Clone)]
pub enum Tls {
    None,
    StartTls(Arc<ServerConfig>),
    Implicit(Arc<ServerConfig>),
}

enum S {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ServerConnection, TcpStream>>),
    Gone,
}

pub struct ServerConn {
    s: S,
    buf: Vec<u8>,
}

impl ServerConn {
    fn new(tcp: TcpStream, tls: &Tls) -> ServerConn {
        tcp.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mut c = ServerConn { s: S::Plain(tcp), buf: Vec::new() };
        if let Tls::Implicit(cfg) = tls {
            c.upgrade(cfg.clone());
        }
        c
    }

    fn upgrade(&mut self, cfg: Arc<ServerConfig>) {
        if let S::Plain(t) = std::mem::replace(&mut self.s, S::Gone) {
            let conn = ServerConnection::new(cfg).unwrap();
            self.s = S::Tls(Box::new(StreamOwned::new(conn, t)));
        }
    }

    fn fill(&mut self) -> bool {
        let mut tmp = [0u8; 8192];
        let n = match &mut self.s {
            S::Plain(t) => t.read(&mut tmp),
            S::Tls(t) => t.read(&mut tmp),
            S::Gone => return false,
        };
        match n {
            Ok(0) | Err(_) => false,
            Ok(n) => {
                self.buf.extend_from_slice(&tmp[..n]);
                true
            }
        }
    }

    pub fn line(&mut self) -> Option<String> {
        loop {
            if let Some(p) = self.buf.iter().position(|&c| c == b'\n') {
                let l: Vec<u8> = self.buf.drain(..=p).collect();
                return Some(String::from_utf8_lossy(&l).trim_end_matches(['\r', '\n']).to_string());
            }
            if !self.fill() {
                return None;
            }
        }
    }

    pub fn bytes(&mut self, n: usize) -> Option<Vec<u8>> {
        while self.buf.len() < n {
            if !self.fill() {
                return None;
            }
        }
        Some(self.buf.drain(..n).collect())
    }

    pub fn send(&mut self, data: &[u8]) {
        let _ = match &mut self.s {
            S::Plain(t) => t.write_all(data).and_then(|_| t.flush()),
            S::Tls(t) => t.write_all(data).and_then(|_| t.flush()),
            S::Gone => Ok(()),
        };
    }

    pub fn say(&mut self, line: &str) {
        self.send(format!("{line}\r\n").as_bytes());
    }

    pub fn is_tls(&self) -> bool {
        matches!(self.s, S::Tls(_))
    }
}

fn serve<F>(tls: Tls, handler: F) -> u16
where
    F: Fn(ServerConn, &Tls) + Send + Sync + 'static,
{
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handler = Arc::new(handler);
    thread::spawn(move || {
        for s in listener.incoming() {
            let Ok(s) = s else { continue };
            let h = handler.clone();
            let tls = tls.clone();
            thread::spawn(move || h(ServerConn::new(s, &tls), &tls));
        }
    });
    port
}

// MARK: IMAP

#[derive(Clone, Debug)]
pub struct FakeMsg {
    pub uid: u32,
    pub raw: Vec<u8>,
    pub flags: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct FakeBox {
    pub name: String,
    pub attrs: Vec<String>,
    pub uid_validity: u32,
    pub uid_next: u32,
    pub msgs: Vec<FakeMsg>,
}

impl FakeBox {
    pub fn new(name: &str, attrs: &[&str]) -> FakeBox {
        FakeBox {
            name: name.into(),
            attrs: attrs.iter().map(|s| s.to_string()).collect(),
            uid_validity: 7,
            uid_next: 1,
            msgs: Vec::new(),
        }
    }

    pub fn add(&mut self, raw: &[u8], flags: &[&str]) -> u32 {
        let uid = self.uid_next;
        self.uid_next += 1;
        self.msgs.push(FakeMsg { uid, raw: raw.to_vec(), flags: flags.iter().map(|s| s.to_string()).collect() });
        uid
    }
}

pub struct ImapState {
    pub boxes: Vec<FakeBox>,
    pub user: String,
    pub pass: String,
    pub token: String,
    pub has_move: bool,
    pub has_idle: bool,
    /// Commands received (tags stripped; credentials replaced).
    pub log: Vec<String>,
    /// Sends `* n EXISTS` shortly after IDLE starts.
    pub idle_push: bool,
}

impl Default for ImapState {
    fn default() -> Self {
        ImapState {
            boxes: vec![FakeBox::new("INBOX", &["\\HasNoChildren"])],
            user: "me@example.com".into(),
            pass: "pässword \"q\"".into(),
            token: "ya29.token".into(),
            has_move: true,
            has_idle: true,
            log: Vec::new(),
            idle_push: false,
        }
    }
}

impl ImapState {
    pub fn mailbox(&mut self, name: &str) -> &mut FakeBox {
        self.boxes.iter_mut().find(|b| b.name == name).unwrap()
    }
}

/// Splits a command into tokens: atoms, quoted strings, (lists as raw text), literals already inlined.
fn tokens(line: &[u8]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < line.len() {
        match line[i] {
            b' ' => i += 1,
            b'"' => {
                i += 1;
                let mut t = Vec::new();
                while i < line.len() && line[i] != b'"' {
                    if line[i] == b'\\' {
                        i += 1;
                    }
                    t.push(line[i]);
                    i += 1;
                }
                i += 1;
                out.push(t);
            }
            b'(' => {
                let mut depth = 0;
                let s = i;
                while i < line.len() {
                    if line[i] == b'(' {
                        depth += 1;
                    }
                    if line[i] == b')' {
                        depth -= 1;
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    i += 1;
                }
                out.push(line[s..i].to_vec());
            }
            0 => {
                // Inlined literal: 0, 4-byte length, data.
                let n = u32::from_be_bytes([line[i + 1], line[i + 2], line[i + 3], line[i + 4]]) as usize;
                out.push(line[i + 5..i + 5 + n].to_vec());
                i += 5 + n;
            }
            _ => {
                let s = i;
                while i < line.len() && line[i] != b' ' {
                    i += 1;
                }
                out.push(line[s..i].to_vec());
            }
        }
    }
    out
}

fn read_command(c: &mut ServerConn) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    loop {
        let l = c.line()?;
        if l.ends_with('}') {
            if let Some(open) = l.rfind('{') {
                let n: usize = l[open + 1..l.len() - 1].trim_end_matches('+').parse().ok()?;
                out.extend_from_slice(&l.as_bytes()[..open]);
                c.say("+ go ahead");
                let data = c.bytes(n)?;
                out.push(0);
                out.extend_from_slice(&(n as u32).to_be_bytes());
                out.extend_from_slice(&data);
                continue;
            }
        }
        out.extend_from_slice(l.as_bytes());
        return Some(out);
    }
}

fn parse_set(set: &str, all: &[u32]) -> Vec<u32> {
    let max = all.iter().copied().max().unwrap_or(0);
    let mut out = Vec::new();
    for part in set.split(',') {
        let (a, b) = part.split_once(':').unwrap_or((part, part));
        let p = |s: &str| if s == "*" { max } else { s.parse().unwrap_or(0) };
        let (lo, hi) = (p(a).min(p(b)), p(a).max(p(b)));
        out.extend(all.iter().copied().filter(|u| *u >= lo && *u <= hi));
    }
    out.sort_unstable();
    out.dedup();
    out
}

fn flag_list(raw: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(raw).trim_matches(['(', ')']).split_whitespace().map(str::to_string).collect()
}

pub fn start_imap(state: Arc<Mutex<ImapState>>, tls: Tls) -> u16 {
    serve(tls, move |mut c, tls| imap_session(&mut c, tls, &state))
}

fn imap_session(c: &mut ServerConn, tls: &Tls, state: &Arc<Mutex<ImapState>>) {
    let caps = |c: &ServerConn, st: &ImapState| {
        let mut v = vec!["IMAP4rev1", "UIDPLUS", "AUTH=PLAIN", "AUTH=XOAUTH2", "SPECIAL-USE", "LIST-EXTENDED"];
        if st.has_move {
            v.push("MOVE");
        }
        if st.has_idle {
            v.push("IDLE");
        }
        if !c.is_tls() && matches!(tls, Tls::StartTls(_)) {
            v.push("STARTTLS");
        }
        v.join(" ")
    };
    c.say("* OK fake IMAP ready");
    let mut selected: Option<String> = None;
    let mut authed = false;
    while let Some(cmd) = read_command(c) {
        let t = tokens(&cmd);
        if t.len() < 2 {
            continue;
        }
        let tag = String::from_utf8_lossy(&t[0]).to_string();
        let mut verb = String::from_utf8_lossy(&t[1]).to_ascii_uppercase();
        let mut args: Vec<Vec<u8>> = t[2..].to_vec();
        if verb == "UID" && !args.is_empty() {
            verb = format!("UID {}", String::from_utf8_lossy(&args[0]).to_ascii_uppercase());
            args.remove(0);
        }
        let arg = |i: usize| args.get(i).map(|a| String::from_utf8_lossy(a).to_string()).unwrap_or_default();
        let mut st = state.lock().unwrap();
        st.log.push(if verb == "LOGIN" { "LOGIN".into() } else { format!("{verb} {}", arg(0)).trim().to_string() });
        match verb.as_str() {
            "CAPABILITY" => {
                let cap = caps(c, &st);
                c.say(&format!("* CAPABILITY {cap}"));
                c.say(&format!("{tag} OK done"));
            }
            "STARTTLS" => {
                c.say(&format!("{tag} OK begin TLS"));
                if let Tls::StartTls(cfg) = tls {
                    c.upgrade(cfg.clone());
                }
            }
            "LOGIN" => {
                if !c.is_tls() && !matches!(tls, Tls::None) {
                    c.say(&format!("{tag} NO TLS required"));
                } else if arg(0) == st.user && arg(1) == st.pass {
                    authed = true;
                    c.say(&format!("{tag} OK logged in"));
                } else {
                    c.say(&format!("{tag} NO [AUTHENTICATIONFAILED] Invalid credentials"));
                }
            }
            "AUTHENTICATE" => {
                let mech = arg(0).to_ascii_uppercase();
                drop(st);
                c.say("+ ");
                let resp = c.line().unwrap_or_default();
                let st = state.lock().unwrap();
                let decoded = base64::engine::general_purpose::STANDARD.decode(resp.trim()).unwrap_or_default();
                let ok = match mech.as_str() {
                    "PLAIN" => decoded == [b"\0".as_ref(), st.user.as_bytes(), b"\0", st.pass.as_bytes()].concat(),
                    "XOAUTH2" => {
                        decoded == format!("user={}\x01auth=Bearer {}\x01\x01", st.user, st.token).into_bytes()
                    }
                    _ => false,
                };
                if ok {
                    authed = true;
                    c.say(&format!(
                        "{tag} OK [CAPABILITY IMAP4rev1 UIDPLUS IDLE{}] authenticated",
                        if st.has_move { " MOVE" } else { "" }
                    ));
                } else if mech == "XOAUTH2" {
                    drop(st);
                    c.say("+ eyJzdGF0dXMiOiI0MDAifQ==");
                    let _ = c.line();
                    c.say(&format!("{tag} NO [AUTHENTICATIONFAILED] invalid token"));
                } else {
                    c.say(&format!("{tag} NO [AUTHENTICATIONFAILED] bad"));
                }
            }
            _ if !authed && verb != "LOGOUT" && verb != "NOOP" => c.say(&format!("{tag} NO not authenticated")),
            "LIST" => {
                for b in &st.boxes {
                    c.say(&format!("* LIST ({}) \"/\" \"{}\"", b.attrs.join(" "), b.name));
                }
                c.say(&format!("{tag} OK LIST done"));
            }
            "SELECT" | "EXAMINE" => {
                let name = arg(0);
                match st.boxes.iter().find(|b| b.name == name) {
                    Some(b) => {
                        c.say(&format!("* {} EXISTS", b.msgs.len()));
                        c.say("* FLAGS (\\Seen \\Flagged \\Answered \\Deleted \\Draft)");
                        c.say(&format!("* OK [UIDVALIDITY {}] ok", b.uid_validity));
                        c.say(&format!("* OK [UIDNEXT {}] ok", b.uid_next));
                        let mode = if verb == "EXAMINE" { "READ-ONLY" } else { "READ-WRITE" };
                        c.say(&format!("{tag} OK [{mode}] selected"));
                        selected = Some(name);
                    }
                    None => c.say(&format!("{tag} NO no such mailbox")),
                }
            }
            "UID SEARCH" => {
                let b = st.mailbox(selected.as_deref().unwrap_or("INBOX"));
                let uids: Vec<String> = b.msgs.iter().map(|m| m.uid.to_string()).collect();
                c.say(format!("* SEARCH {}", uids.join(" ")).trim());
                c.say(&format!("{tag} OK search done"));
            }
            "UID FETCH" => {
                let items = arg(1).to_ascii_uppercase();
                let b = st.mailbox(selected.as_deref().unwrap_or("INBOX")).clone();
                let all: Vec<u32> = b.msgs.iter().map(|m| m.uid).collect();
                for uid in parse_set(&arg(0), &all) {
                    let (seq, m) = b.msgs.iter().enumerate().find(|(_, m)| m.uid == uid).unwrap();
                    let mut head = format!("* {} FETCH (UID {} FLAGS ({})", seq + 1, uid, m.flags.join(" "));
                    if items.contains("RFC822.SIZE") {
                        head.push_str(&format!(" RFC822.SIZE {}", m.raw.len()));
                    }
                    if items.contains("BODY.PEEK[]") {
                        head.push_str(&format!(" BODY[] {{{}}}\r\n", m.raw.len()));
                        let mut out = head.into_bytes();
                        out.extend_from_slice(&m.raw);
                        out.extend_from_slice(b")\r\n");
                        c.send(&out);
                    } else {
                        c.say(&format!("{head})"));
                    }
                }
                c.say(&format!("{tag} OK fetch done"));
            }
            "UID STORE" => {
                let mode = arg(1).to_ascii_uppercase();
                let flags = flag_list(&args[2]);
                let name = selected.clone().unwrap_or_default();
                let b = st.mailbox(&name);
                let all: Vec<u32> = b.msgs.iter().map(|m| m.uid).collect();
                for uid in parse_set(&arg(0), &all) {
                    let m = b.msgs.iter_mut().find(|m| m.uid == uid).unwrap();
                    if mode.starts_with('+') {
                        for f in &flags {
                            if !m.flags.contains(f) {
                                m.flags.push(f.clone());
                            }
                        }
                    } else if mode.starts_with('-') {
                        m.flags.retain(|f| !flags.contains(f));
                    } else {
                        m.flags = flags.clone();
                    }
                }
                c.say(&format!("{tag} OK store done"));
            }
            "UID MOVE" | "UID COPY" => {
                let name = selected.clone().unwrap_or_default();
                let dest = arg(1);
                if !st.boxes.iter().any(|b| b.name == dest) || (verb == "UID MOVE" && !st.has_move) {
                    c.say(&format!("{tag} NO [TRYCREATE] no such mailbox"));
                    continue;
                }
                let all: Vec<u32> = st.mailbox(&name).msgs.iter().map(|m| m.uid).collect();
                let set = parse_set(&arg(0), &all);
                let moved: Vec<FakeMsg> =
                    st.mailbox(&name).msgs.iter().filter(|m| set.contains(&m.uid)).cloned().collect();
                if verb == "UID MOVE" {
                    st.mailbox(&name).msgs.retain(|m| !set.contains(&m.uid));
                }
                for m in moved {
                    let flags: Vec<&str> = m.flags.iter().map(|s| s.as_str()).filter(|f| *f != "\\Deleted").collect();
                    st.mailbox(&dest).add(&m.raw, &flags);
                }
                c.say(&format!("{tag} OK done"));
            }
            "UID EXPUNGE" | "EXPUNGE" => {
                let name = selected.clone().unwrap_or_default();
                let b = st.mailbox(&name);
                let all: Vec<u32> = b.msgs.iter().map(|m| m.uid).collect();
                let set = if verb == "EXPUNGE" { all.clone() } else { parse_set(&arg(0), &all) };
                b.msgs.retain(|m| !(set.contains(&m.uid) && m.flags.iter().any(|f| f == "\\Deleted")));
                c.say(&format!("{tag} OK expunged"));
            }
            "APPEND" => {
                let name = arg(0);
                let (flags, raw) = if args.len() >= 3 {
                    (flag_list(&args[1]), args[2].clone())
                } else {
                    (Vec::new(), args[1].clone())
                };
                let Some(b) = st.boxes.iter_mut().find(|b| b.name == name) else {
                    c.say(&format!("{tag} NO [TRYCREATE] no mailbox"));
                    continue;
                };
                let flags: Vec<&str> = flags.iter().map(|s| s.as_str()).collect();
                let uid = b.add(&raw, &flags);
                c.say(&format!("{tag} OK [APPENDUID {} {}] append done", b.uid_validity, uid));
            }
            "IDLE" => {
                let push = st.idle_push;
                let n = st.boxes[0].msgs.len() + 1;
                drop(st);
                c.say("+ idling");
                if push {
                    thread::sleep(Duration::from_millis(100));
                    c.say(&format!("* {n} EXISTS"));
                }
                let done = c.line().unwrap_or_default();
                if done.eq_ignore_ascii_case("DONE") {
                    c.say(&format!("{tag} OK IDLE terminated"));
                }
            }
            "NOOP" => c.say(&format!("{tag} OK noop")),
            "LOGOUT" => {
                c.say("* BYE bye");
                c.say(&format!("{tag} OK logout"));
                return;
            }
            _ => c.say(&format!("{tag} BAD unknown command {verb}")),
        }
    }
}

// MARK: SMTP

#[derive(Clone, Debug, Default)]
pub struct Delivered {
    pub from: String,
    pub rcpts: Vec<String>,
    pub data: Vec<u8>,
    pub tls: bool,
}

pub struct SmtpState {
    pub user: String,
    pub pass: String,
    /// Mechanisms advertised.
    pub mechs: String,
    pub delivered: Vec<Delivered>,
    pub log: Vec<String>,
}

impl Default for SmtpState {
    fn default() -> Self {
        SmtpState {
            user: "me@example.com".into(),
            pass: "pässword \"q\"".into(),
            mechs: "PLAIN LOGIN".into(),
            delivered: Vec::new(),
            log: Vec::new(),
        }
    }
}

pub fn start_smtp(state: Arc<Mutex<SmtpState>>, tls: Tls) -> u16 {
    serve(tls, move |mut c, tls| smtp_session(&mut c, tls, &state))
}

fn smtp_session(c: &mut ServerConn, tls: &Tls, state: &Arc<Mutex<SmtpState>>) {
    let b64 = |s: &str| base64::engine::general_purpose::STANDARD.decode(s.trim()).unwrap_or_default();
    c.say("220 fake.smtp ESMTP ready");
    let mut cur = Delivered::default();
    let mut authed = false;
    while let Some(line) = c.line() {
        let upper = line.to_ascii_uppercase();
        state.lock().unwrap().log.push(if upper.starts_with("AUTH") { "AUTH".into() } else { line.clone() });
        if upper.starts_with("EHLO") {
            let mechs = state.lock().unwrap().mechs.clone();
            c.say("250-fake.smtp greets you");
            if !c.is_tls() && matches!(tls, Tls::StartTls(_)) {
                c.say("250-STARTTLS");
            }
            c.say("250-SIZE 10000000");
            c.say("250-8BITMIME");
            c.say(&format!("250 AUTH {mechs}"));
        } else if upper == "STARTTLS" {
            c.say("220 go ahead");
            if let Tls::StartTls(cfg) = tls {
                c.upgrade(cfg.clone());
            }
        } else if upper.starts_with("AUTH PLAIN ") {
            let st = state.lock().unwrap();
            let ok = b64(&line[11..]) == [b"\0".as_ref(), st.user.as_bytes(), b"\0", st.pass.as_bytes()].concat();
            drop(st);
            authed = ok;
            c.say(if ok { "235 2.7.0 accepted" } else { "535 5.7.8 Authentication credentials invalid" });
        } else if upper == "AUTH LOGIN" {
            c.say("334 VXNlcm5hbWU6");
            let u = b64(&c.line().unwrap_or_default());
            c.say("334 UGFzc3dvcmQ6");
            let p = b64(&c.line().unwrap_or_default());
            let st = state.lock().unwrap();
            let ok = u == st.user.as_bytes() && p == st.pass.as_bytes();
            drop(st);
            authed = ok;
            c.say(if ok { "235 2.7.0 accepted" } else { "535 5.7.8 bad" });
        } else if upper.starts_with("MAIL FROM:") {
            if !authed {
                c.say("530 5.7.0 Authentication required");
                continue;
            }
            cur = Delivered {
                from: line[10..].split('>').next().unwrap_or("").trim_start_matches('<').to_string(),
                tls: c.is_tls(),
                ..Default::default()
            };
            c.say("250 2.1.0 ok");
        } else if upper.starts_with("RCPT TO:") {
            let addr = line[8..].trim_matches(['<', '>']).to_string();
            if addr.starts_with("reject") {
                c.say("550 5.1.1 no such user");
            } else {
                cur.rcpts.push(addr);
                c.say("250 2.1.5 ok");
            }
        } else if upper == "DATA" {
            c.say("354 end with .");
            let mut data = Vec::new();
            while let Some(l) = c.line() {
                if l == "." {
                    break;
                }
                let l = l.strip_prefix('.').map(|s| s.to_string()).unwrap_or(l);
                data.extend_from_slice(l.as_bytes());
                data.extend_from_slice(b"\r\n");
            }
            cur.data = data;
            state.lock().unwrap().delivered.push(std::mem::take(&mut cur));
            c.say("250 2.0.0 queued");
        } else if upper == "RSET" {
            cur = Delivered::default();
            c.say("250 ok");
        } else if upper == "QUIT" {
            c.say("221 bye");
            return;
        } else {
            c.say("502 unknown");
        }
    }
}
