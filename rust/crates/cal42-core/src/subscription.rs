//! Subscribed calendars (`webcal://` and `https://` feeds).
//!
//! The store builds a conditional request ([`FetchRequest`], with `If-None-Match`/`If-Modified-Since` from the last
//! response) and takes the response back ([`crate::CalendarStore::apply_subscription_response`]). With the `net`
//! feature, [`fetch`] performs the request with ureq (rustls); without it (browsers, or apps that prefer the
//! platform's HTTP stack) the caller fetches and hands over a [`FetchResponse`].

use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// A GET to perform.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct FetchRequest {
    pub url: String,
    /// Value for `If-None-Match` ("" = omit).
    pub if_none_match: String,
    /// Value for `If-Modified-Since` ("" = omit).
    pub if_modified_since: String,
}

/// What came back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct FetchResponse {
    /// HTTP status (200, 304, …).
    pub status: u32,
    /// Body decoded as UTF-8 (Latin-1 when it is not valid UTF-8).
    pub body: String,
    /// `ETag` header ("" when absent).
    pub etag: String,
    /// `Last-Modified` header ("" when absent).
    pub last_modified: String,
}

/// Trims the address and turns `webcal://`/`webcals://` into `https://`. Only http(s) addresses with a host are
/// accepted.
pub fn normalize_subscription_url(raw: &str) -> Result<String> {
    let t = raw.trim();
    let lower = t.to_ascii_lowercase();
    let url = if let Some(rest) = lower.strip_prefix("webcals://").map(|_| &t[10..]) {
        format!("https://{rest}")
    } else if let Some(rest) = lower.strip_prefix("webcal://").map(|_| &t[9..]) {
        format!("https://{rest}")
    } else if lower.starts_with("https://") || lower.starts_with("http://") {
        let i = t.find("://").unwrap_or(0);
        format!("{}{}", &lower[..i], &t[i..])
    } else {
        return Err(Error::Invalid(format!("not a calendar address: {t}")));
    };
    let host = url
        .split("://")
        .nth(1)
        .unwrap_or("")
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("");
    if host.is_empty() || url.contains(char::is_whitespace) {
        return Err(Error::Invalid(format!("not a calendar address: {t}")));
    }
    Ok(url)
}

/// Bytes → text: UTF-8 (BOM removed), else Latin-1.
pub fn decode_body(bytes: &[u8]) -> String {
    let b = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    match std::str::from_utf8(b) {
        Ok(s) => s.to_string(),
        Err(_) => b.iter().map(|&c| c as char).collect(),
    }
}

/// Largest feed accepted (bytes).
pub const MAX_FEED_BYTES: u64 = 32 * 1024 * 1024;

/// Performs the GET (30 s timeout, redirects followed). Any HTTP status is returned as a response; only transport
/// failures are errors.
#[cfg(feature = "net")]
pub fn fetch(req: &FetchRequest) -> Result<FetchResponse> {
    use std::time::Duration;
    // ring rather than aws-lc-rs (no C toolchain for cross builds); rustls marks it deprecated only for lacking
    // post-quantum key exchange.
    #[allow(deprecated)]
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .root_certs(ureq::tls::RootCerts::WebPki)
        .unversioned_rustls_crypto_provider(std::sync::Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(30)))
        .user_agent("OFF42-CAL42/1.0")
        .build()
        .into();
    let mut r = agent.get(&req.url).header("Accept", "text/calendar, */*");
    if !req.if_none_match.is_empty() {
        r = r.header("If-None-Match", &req.if_none_match);
    }
    if !req.if_modified_since.is_empty() {
        r = r.header("If-Modified-Since", &req.if_modified_since);
    }
    let mut resp = r.call().map_err(|e| Error::Network(e.to_string()))?;
    let status = u32::from(resp.status().as_u16());
    let header = |name: &str| {
        resp.headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_string()
    };
    let (etag, last_modified) = (header("etag"), header("last-modified"));
    let body = if status == 200 {
        let bytes = resp
            .body_mut()
            .with_config()
            .limit(MAX_FEED_BYTES)
            .read_to_vec()
            .map_err(|e| Error::Network(e.to_string()))?;
        decode_body(&bytes)
    } else {
        String::new()
    };
    Ok(FetchResponse {
        status,
        body,
        etag,
        last_modified,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls() {
        assert_eq!(
            normalize_subscription_url(" webcal://p01.example.com/cal.ics ").unwrap(),
            "https://p01.example.com/cal.ics"
        );
        assert_eq!(
            normalize_subscription_url("WEBCALS://x.org/a").unwrap(),
            "https://x.org/a"
        );
        assert_eq!(
            normalize_subscription_url("HTTP://x.org/A").unwrap(),
            "http://x.org/A"
        );
        assert!(normalize_subscription_url("ftp://x.org/a").is_err());
        assert!(normalize_subscription_url("https:///a").is_err());
        assert!(normalize_subscription_url("calendar").is_err());
    }

    #[test]
    fn bodies() {
        assert_eq!(decode_body(b"\xef\xbb\xbfBEGIN"), "BEGIN");
        assert_eq!(decode_body(b"caf\xe9"), "café");
    }
}
