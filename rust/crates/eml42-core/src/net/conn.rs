//! TCP connections with implicit TLS or a later STARTTLS upgrade (rustls, ring provider).

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use serde::{Deserialize, Serialize};

use crate::{MailError, Result};

/// Connection options shared by IMAP and SMTP.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NetOptions {
    /// Connect, read and write timeout in seconds.
    pub timeout_secs: u64,
    /// Additional trusted root certificates (DER), e.g. a company CA. Certificates are always verified.
    pub extra_roots_der: Vec<Vec<u8>>,
    /// Also trust the operating system's root store (in addition to the bundled Mozilla roots).
    pub use_native_roots: bool,
}

impl Default for NetOptions {
    fn default() -> Self {
        NetOptions { timeout_secs: 30, extra_roots_der: Vec::new(), use_native_roots: true }
    }
}

enum Stream {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
    Closed,
}

/// A buffered line-oriented connection.
pub(crate) struct Conn {
    stream: Stream,
    buf: Vec<u8>,
    host: String,
    opts: NetOptions,
}

fn native_roots() -> &'static [CertificateDer<'static>] {
    static ROOTS: OnceLock<Vec<CertificateDer<'static>>> = OnceLock::new();
    ROOTS.get_or_init(|| rustls_native_certs::load_native_certs().certs)
}

fn tls_config(opts: &NetOptions) -> Result<Arc<ClientConfig>> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if opts.use_native_roots {
        for c in native_roots() {
            let _ = roots.add(c.clone());
        }
    }
    for der in &opts.extra_roots_der {
        roots
            .add(CertificateDer::from(der.clone()))
            .map_err(|e| MailError::Tls(format!("bad extra root certificate: {e}")))?;
    }
    // The ring provider is required (no aws-lc / C++ toolchain on Android and Windows GNU builds); rustls marks
    // it deprecated only because it lacks post-quantum key exchange.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| MailError::Tls(e.to_string()))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(Arc::new(cfg))
}

/// io::Error → MailError, telling TLS failures and timeouts apart.
pub(crate) fn net_err(e: std::io::Error, what: &str) -> MailError {
    if let Some(inner) = e.get_ref() {
        if let Some(tls) = inner.downcast_ref::<rustls::Error>() {
            return MailError::Tls(format!("{what}: {tls}"));
        }
    }
    match e.kind() {
        std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => {
            MailError::Timeout(format!("{what}: the server did not answer in time"))
        }
        _ => MailError::Network(format!("{what}: {e}")),
    }
}

impl Conn {
    /// Connects; `tls` wraps the socket in TLS right away (implicit TLS).
    pub fn connect(host: &str, port: u16, tls: bool, opts: &NetOptions) -> Result<Conn> {
        let timeout = Duration::from_secs(opts.timeout_secs.max(1));
        let addrs: Vec<_> = (host, port)
            .to_socket_addrs()
            .map_err(|e| MailError::Network(format!("cannot resolve {host}: {e}")))?
            .collect();
        let mut last = MailError::Network(format!("cannot resolve {host}"));
        let mut tcp = None;
        for a in addrs {
            match TcpStream::connect_timeout(&a, timeout) {
                Ok(s) => {
                    tcp = Some(s);
                    break;
                }
                Err(e) => last = net_err(e, &format!("cannot connect to {host}:{port}")),
            }
        }
        let tcp = tcp.ok_or(last)?;
        tcp.set_read_timeout(Some(timeout)).map_err(|e| net_err(e, "socket"))?;
        tcp.set_write_timeout(Some(timeout)).map_err(|e| net_err(e, "socket"))?;
        let _ = tcp.set_nodelay(true);
        let mut c = Conn { stream: Stream::Plain(tcp), buf: Vec::new(), host: host.to_string(), opts: opts.clone() };
        if tls {
            c.start_tls()?;
        }
        Ok(c)
    }

    /// Upgrades the plain connection to TLS (after STARTTLS, or right away for implicit TLS).
    pub fn start_tls(&mut self) -> Result<()> {
        if !self.buf.is_empty() {
            // Data sent before the handshake could be injected by an attacker (STARTTLS command injection).
            return Err(MailError::Protocol("unexpected data before the TLS handshake".into()));
        }
        let tcp = match std::mem::replace(&mut self.stream, Stream::Closed) {
            Stream::Plain(t) => t,
            other => {
                self.stream = other;
                return Err(MailError::Protocol("connection is already encrypted".into()));
            }
        };
        let name =
            ServerName::try_from(self.host.clone()).map_err(|e| MailError::Tls(format!("bad host name: {e}")))?;
        let conn = ClientConnection::new(tls_config(&self.opts)?, name).map_err(|e| MailError::Tls(e.to_string()))?;
        let mut s = StreamOwned::new(conn, tcp);
        while s.conn.is_handshaking() {
            s.conn.complete_io(&mut s.sock).map_err(|e| net_err(e, &format!("TLS handshake with {}", self.host)))?;
        }
        self.stream = Stream::Tls(Box::new(s));
        Ok(())
    }

    pub fn is_tls(&self) -> bool {
        matches!(self.stream, Stream::Tls(_))
    }

    /// The local IP address (for the SMTP EHLO address literal).
    pub fn local_ip(&self) -> Option<std::net::IpAddr> {
        match &self.stream {
            Stream::Plain(t) => t.local_addr().ok().map(|a| a.ip()),
            Stream::Tls(s) => s.sock.local_addr().ok().map(|a| a.ip()),
            Stream::Closed => None,
        }
    }

    pub fn set_read_timeout(&self, d: Duration) {
        let _ = match &self.stream {
            Stream::Plain(t) => t.set_read_timeout(Some(d)),
            Stream::Tls(s) => s.sock.set_read_timeout(Some(d)),
            Stream::Closed => Ok(()),
        };
    }

    pub fn default_timeout(&self) -> Duration {
        Duration::from_secs(self.opts.timeout_secs.max(1))
    }

    fn fill(&mut self) -> Result<()> {
        let mut tmp = [0u8; 16 * 1024];
        let n = match &mut self.stream {
            Stream::Plain(t) => t.read(&mut tmp),
            Stream::Tls(s) => s.read(&mut tmp),
            Stream::Closed => return Err(MailError::Network("connection closed".into())),
        }
        .map_err(|e| net_err(e, &self.host))?;
        if n == 0 {
            return Err(MailError::Network(format!("{} closed the connection", self.host)));
        }
        self.buf.extend_from_slice(&tmp[..n]);
        Ok(())
    }

    /// The next line without CRLF.
    pub fn read_line(&mut self) -> Result<Vec<u8>> {
        loop {
            if let Some(p) = self.buf.iter().position(|&c| c == b'\n') {
                let mut line: Vec<u8> = self.buf.drain(..=p).collect();
                line.pop();
                if line.last() == Some(&b'\r') {
                    line.pop();
                }
                return Ok(line);
            }
            if self.buf.len() > 64 * 1024 * 1024 {
                return Err(MailError::Protocol("line too long".into()));
            }
            self.fill()?;
        }
    }

    /// Exactly `n` bytes.
    pub fn read_exact(&mut self, n: usize) -> Result<Vec<u8>> {
        while self.buf.len() < n {
            self.fill()?;
        }
        Ok(self.buf.drain(..n).collect())
    }

    pub fn write_all(&mut self, data: &[u8]) -> Result<()> {
        let host = self.host.clone();
        let r = match &mut self.stream {
            Stream::Plain(t) => t.write_all(data).and_then(|_| t.flush()),
            Stream::Tls(s) => s.write_all(data).and_then(|_| s.flush()),
            Stream::Closed => return Err(MailError::Network("connection closed".into())),
        };
        r.map_err(|e| net_err(e, &host))
    }

    pub fn close(&mut self) {
        if let Stream::Tls(s) = &mut self.stream {
            s.conn.send_close_notify();
            let _ = s.conn.complete_io(&mut s.sock);
        }
        self.stream = Stream::Closed;
    }
}
