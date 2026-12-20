//! Mail (EML42 on the web) over eml42-core without sockets: parsing and composing messages, replies and forwards,
//! threads, search, .eml/.mbox and provider settings. The browser cannot open IMAP/SMTP connections; it keeps
//! raw messages itself (IndexedDB) and calls these pure functions. JSON uses eml42-core's camelCase models
//! (`Message`, `MessageSummary`, `Draft`, `Thread`, `ProviderSettings`, `Address`).
//!
//! wasm has no clock: `mail_build` takes the time from JavaScript (`BuildOptions.nowUnix`).

use std::collections::HashMap;

use eml42_core::{
    build_message, build_threads, detect_provider, format_address_list, forward_subject, generate_message_id,
    html_to_text, join_mbox, make_reply, message_to_eml, parse_address_list, reply_subject, split_mbox, Address,
    BuildOptions, Draft, MboxEntry, Message, MessageSummary, ReplyContext, ReplyKind, SearchQuery,
};
use serde_json::Value;

use crate::comm::{arg, out, unb64};
use crate::Result;

fn mail_err(e: eml42_core::MailError) -> String {
    e.message().to_string()
}

/// The message as JSON for the reader: `Message` with attachment bytes left out (fetch them with
/// `mail_attachment`), plus `displayText` (the text body, or the HTML body as text) and `snippet`.
pub fn mail_parse(raw: &[u8]) -> Result<String> {
    let mut m = Message::parse(raw);
    let display = m.display_text();
    let snippet = m.snippet();
    for a in &mut m.attachments {
        a.data.clear();
    }
    let mut v = serde_json::to_value(&m).map_err(|e| e.to_string())?;
    v["displayText"] = Value::String(display);
    v["snippet"] = Value::String(snippet);
    out(&v)
}

/// The list entry (`MessageSummary`, without bodies) of a raw message. `id` is empty: the host assigns one.
pub fn mail_summary(raw: &[u8]) -> Result<String> {
    out(&Message::parse(raw).summary())
}

/// The bytes of attachment `index` (in `mail_parse`'s `attachments` order).
pub fn mail_attachment(raw: &[u8], index: u32) -> Result<Vec<u8>> {
    let m = Message::parse(raw);
    m.attachments
        .into_iter()
        .nth(index as usize)
        .map(|a| a.data)
        .ok_or_else(|| format!("No attachment {index} (the message has fewer)"))
}

/// A `Draft` from JSON. Attachments may carry their bytes as `dataBase64` (a string) instead of `data` (an array);
/// `size`, `contentId`, `inline` and `mimeType` may be left out.
fn draft_arg(json: &str) -> Result<Draft> {
    serde_json::from_value(attachments_from_base64(arg(json, "draft")?)).map_err(|e| format!("Invalid draft JSON: {e}"))
}

/// RFC 5322 bytes of a draft. `options` is `BuildOptions` JSON (`{nowUnix, tzOffsetMinutes, messageId?,
/// keepBccHeader}`); pass the time from JavaScript and, to know the Message-ID, one from `mail_generate_message_id`.
pub fn mail_build(draft: &str, options: &str) -> Result<Vec<u8>> {
    let d = draft_arg(draft)?;
    let opts: BuildOptions = arg(options, "build options")?;
    build_message(&d, &opts).map(|b| b.raw).map_err(mail_err)
}

/// SMTP envelope recipients of a draft (to, cc, bcc; de-duplicated), JSON array of strings.
pub fn mail_recipients(draft: &str) -> Result<String> {
    out(&draft_arg(draft)?.recipients())
}

/// A random Message-ID (`<…@domain>`).
pub fn mail_generate_message_id(domain: &str) -> String {
    generate_message_id(domain)
}

fn reply_kind(kind: &str) -> Result<ReplyKind> {
    match kind {
        "reply" => Ok(ReplyKind::Reply),
        "replyAll" | "reply-all" => Ok(ReplyKind::ReplyAll),
        "forward" => Ok(ReplyKind::Forward),
        other => Err(format!("Unknown reply kind: {other} (reply, replyAll, forward)")),
    }
}

/// A reply, reply-all or forward draft (`Draft` JSON; a forward carries the attachments with their bytes) of a raw
/// message. `context` is `ReplyContext` JSON (`{from, selfAddresses, attribution, forwardHeader, dateText}`, all
/// optional; localized templates replace the English defaults).
pub fn mail_reply(raw: &[u8], kind: &str, context: &str) -> Result<String> {
    let ctx: ReplyContext = if context.trim().is_empty() { ReplyContext::default() } else { arg(context, "reply context")? };
    out(&make_reply(&Message::parse(raw), reply_kind(kind)?, &ctx))
}

/// A stored message as an editable draft (continue a saved draft).
pub fn mail_draft_from_message(raw: &[u8]) -> Result<String> {
    out(&Draft::from_message(&Message::parse(raw)))
}

/// `.eml` bytes of a `Message` JSON (as `mail_parse` returns it, attachments with `data`/`dataBase64`).
pub fn mail_message_to_eml(message: &str) -> Result<Vec<u8>> {
    let m: Message = serde_json::from_value(attachments_from_base64(arg(message, "message")?))
        .map_err(|e| format!("Invalid message JSON: {e}"))?;
    message_to_eml(&m).map_err(mail_err)
}

fn attachments_from_base64(mut v: Value) -> Value {
    if let Some(list) = v.get_mut("attachments").and_then(Value::as_array_mut) {
        for a in list {
            let Some(o) = a.as_object_mut() else { continue };
            if let Some(text) = o.remove("dataBase64").and_then(|t| t.as_str().map(str::to_string)) {
                o.insert("data".into(), Value::Array(unb64(&text).into_iter().map(Value::from).collect()));
            }
            let len = o.get("data").and_then(Value::as_array).map_or(0, Vec::len);
            o.entry("size").or_insert(Value::from(len));
            o.entry("contentId").or_insert(Value::from(""));
            o.entry("inline").or_insert(Value::from(false));
            o.entry("mimeType").or_insert(Value::from("application/octet-stream"));
            o.entry("filename").or_insert(Value::from("attachment"));
        }
    }
    v
}

/// Number of messages in an mbox file.
pub fn mail_mbox_count(data: &[u8]) -> u32 {
    split_mbox(data).len() as u32
}

/// Raw bytes of message `index` of an mbox file.
pub fn mail_mbox_message(data: &[u8], index: u32) -> Result<Vec<u8>> {
    split_mbox(data).into_iter().nth(index as usize).ok_or_else(|| format!("No message {index} in this mbox"))
}

/// Summaries of every message of an mbox file (JSON array, in file order; ids empty).
pub fn mail_mbox_summaries(data: &[u8]) -> Result<String> {
    out(&split_mbox(data).iter().map(|raw| Message::parse(raw).summary()).collect::<Vec<_>>())
}

/// An mbox (mboxrd) of raw messages given back to back in `data` with their byte `lengths`.
pub fn mail_mbox_join(data: &[u8], lengths: &[u32]) -> Result<Vec<u8>> {
    let total: u64 = lengths.iter().map(|&l| l as u64).sum();
    if total != data.len() as u64 {
        return Err(format!("The lengths add up to {total} bytes, the data has {}", data.len()));
    }
    let mut at = 0usize;
    let entries: Vec<MboxEntry> = lengths
        .iter()
        .map(|&l| {
            let raw = data[at..at + l as usize].to_vec();
            at += l as usize;
            MboxEntry::from_raw(raw)
        })
        .collect();
    Ok(join_mbox(&entries))
}

/// Ids of the summaries (`MessageSummary[]` JSON) matching a search (`from:`, `is:unread`, `has:attachment`, …).
/// `bodies` is `{id: text}` JSON (or empty) for `body:` and free words to match message text too.
pub fn mail_search(query: &str, summaries: &str, bodies: &str) -> Result<String> {
    let q = SearchQuery::parse(query);
    let list: Vec<MessageSummary> = arg(summaries, "summaries")?;
    let bodies: HashMap<String, String> = if bodies.trim().is_empty() { HashMap::new() } else { arg(bodies, "bodies")? };
    let ids: Vec<&str> = list
        .iter()
        .filter(|m| q.matches_summary(m, bodies.get(&m.id).map(String::as_str)))
        .map(|m| m.id.as_str())
        .collect();
    out(&ids)
}

/// Whether a raw message matches a search query (uses its bodies).
pub fn mail_matches(query: &str, raw: &[u8]) -> bool {
    SearchQuery::parse(query).matches(&Message::parse(raw))
}

/// Conversations (`Thread[]` JSON, newest first as eml42-core orders them) of `MessageSummary[]` JSON.
pub fn mail_threads(summaries: &str) -> Result<String> {
    let list: Vec<MessageSummary> = arg(summaries, "summaries")?;
    out(&build_threads(&list))
}

/// Server settings of a provider (`ProviderSettings` JSON) for an address.
pub fn mail_detect_provider(email: &str) -> Result<String> {
    out(&detect_provider(email))
}

/// `Address[]` JSON of an address list header value.
pub fn mail_parse_addresses(text: &str) -> Result<String> {
    out(&parse_address_list(text))
}

/// A header value for `Address[]` JSON.
pub fn mail_format_addresses(addresses: &str) -> Result<String> {
    let list: Vec<Address> = arg(addresses, "addresses")?;
    Ok(format_address_list(&list))
}

/// `Re: subject` (kept when it already is a reply).
pub fn mail_reply_subject(subject: &str) -> String {
    reply_subject(subject)
}

/// `Fwd: subject`.
pub fn mail_forward_subject(subject: &str) -> String {
    forward_subject(subject)
}

/// HTML as plain text.
pub fn mail_html_to_text(html: &str) -> String {
    html_to_text(html)
}

#[cfg(target_arch = "wasm32")]
mod js {
    use wasm_bindgen::prelude::*;

    type JsResult<T> = std::result::Result<T, JsError>;

    fn js<T>(r: crate::Result<T>) -> JsResult<T> {
        r.map_err(|e| JsError::new(&e))
    }

    #[wasm_bindgen(js_name = mailParse)]
    pub fn mail_parse(raw: &[u8]) -> JsResult<String> {
        js(super::mail_parse(raw))
    }
    #[wasm_bindgen(js_name = mailSummary)]
    pub fn mail_summary(raw: &[u8]) -> JsResult<String> {
        js(super::mail_summary(raw))
    }
    #[wasm_bindgen(js_name = mailAttachment)]
    pub fn mail_attachment(raw: &[u8], index: u32) -> JsResult<Vec<u8>> {
        js(super::mail_attachment(raw, index))
    }
    #[wasm_bindgen(js_name = mailBuild)]
    pub fn mail_build(draft: &str, options: &str) -> JsResult<Vec<u8>> {
        js(super::mail_build(draft, options))
    }
    #[wasm_bindgen(js_name = mailRecipients)]
    pub fn mail_recipients(draft: &str) -> JsResult<String> {
        js(super::mail_recipients(draft))
    }
    #[wasm_bindgen(js_name = mailGenerateMessageId)]
    pub fn mail_generate_message_id(domain: &str) -> String {
        super::mail_generate_message_id(domain)
    }
    #[wasm_bindgen(js_name = mailReply)]
    pub fn mail_reply(raw: &[u8], kind: &str, context: &str) -> JsResult<String> {
        js(super::mail_reply(raw, kind, context))
    }
    #[wasm_bindgen(js_name = mailDraftFromMessage)]
    pub fn mail_draft_from_message(raw: &[u8]) -> JsResult<String> {
        js(super::mail_draft_from_message(raw))
    }
    #[wasm_bindgen(js_name = mailMessageToEml)]
    pub fn mail_message_to_eml(message: &str) -> JsResult<Vec<u8>> {
        js(super::mail_message_to_eml(message))
    }
    #[wasm_bindgen(js_name = mailMboxCount)]
    pub fn mail_mbox_count(data: &[u8]) -> u32 {
        super::mail_mbox_count(data)
    }
    #[wasm_bindgen(js_name = mailMboxMessage)]
    pub fn mail_mbox_message(data: &[u8], index: u32) -> JsResult<Vec<u8>> {
        js(super::mail_mbox_message(data, index))
    }
    #[wasm_bindgen(js_name = mailMboxSummaries)]
    pub fn mail_mbox_summaries(data: &[u8]) -> JsResult<String> {
        js(super::mail_mbox_summaries(data))
    }
    #[wasm_bindgen(js_name = mailMboxJoin)]
    pub fn mail_mbox_join(data: &[u8], lengths: &[u32]) -> JsResult<Vec<u8>> {
        js(super::mail_mbox_join(data, lengths))
    }
    #[wasm_bindgen(js_name = mailSearch)]
    pub fn mail_search(query: &str, summaries: &str, bodies: &str) -> JsResult<String> {
        js(super::mail_search(query, summaries, bodies))
    }
    #[wasm_bindgen(js_name = mailMatches)]
    pub fn mail_matches(query: &str, raw: &[u8]) -> bool {
        super::mail_matches(query, raw)
    }
    #[wasm_bindgen(js_name = mailThreads)]
    pub fn mail_threads(summaries: &str) -> JsResult<String> {
        js(super::mail_threads(summaries))
    }
    #[wasm_bindgen(js_name = mailDetectProvider)]
    pub fn mail_detect_provider(email: &str) -> JsResult<String> {
        js(super::mail_detect_provider(email))
    }
    #[wasm_bindgen(js_name = mailParseAddresses)]
    pub fn mail_parse_addresses(text: &str) -> JsResult<String> {
        js(super::mail_parse_addresses(text))
    }
    #[wasm_bindgen(js_name = mailFormatAddresses)]
    pub fn mail_format_addresses(addresses: &str) -> JsResult<String> {
        js(super::mail_format_addresses(addresses))
    }
    #[wasm_bindgen(js_name = mailReplySubject)]
    pub fn mail_reply_subject(subject: &str) -> String {
        super::mail_reply_subject(subject)
    }
    #[wasm_bindgen(js_name = mailForwardSubject)]
    pub fn mail_forward_subject(subject: &str) -> String {
        super::mail_forward_subject(subject)
    }
    #[wasm_bindgen(js_name = mailHtmlToText)]
    pub fn mail_html_to_text(html: &str) -> String {
        super::mail_html_to_text(html)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn draft() -> String {
        json!({
            "from": {"name": "Ann", "email": "ann@example.com"},
            "to": [{"name": "Bob", "email": "bob@example.org"}],
            "bcc": [{"name": "", "email": "carl@example.net"}],
            "subject": "Plan für Montag",
            "textBody": "Hello Bob,\nsee the file.",
            "attachments": [{"filename": "a.txt", "mimeType": "text/plain", "dataBase64": "aGVsbG8="}]
        })
        .to_string()
    }

    fn built() -> Vec<u8> {
        mail_build(&draft(), r#"{"nowUnix":1700000000,"tzOffsetMinutes":120,"messageId":"<x1@example.com>"}"#).unwrap()
    }

    #[test]
    fn builds_parses_and_reads_attachments() {
        let raw = built();
        let text = String::from_utf8_lossy(&raw);
        assert!(text.contains("Message-ID: <x1@example.com>"), "{text}");
        assert!(!text.contains("carl@"), "Bcc must not be in the headers");
        let m: Value = serde_json::from_str(&mail_parse(&raw).unwrap()).unwrap();
        assert_eq!(m["subject"], "Plan für Montag");
        assert_eq!(m["from"][0]["email"], "ann@example.com");
        assert_eq!(m["date"], 1700000000);
        assert_eq!(m["attachments"][0]["filename"], "a.txt");
        assert_eq!(m["attachments"][0]["data"], json!([]));
        assert!(m["displayText"].as_str().unwrap().contains("see the file"));
        assert_eq!(mail_attachment(&raw, 0).unwrap(), b"hello");
        assert!(mail_attachment(&raw, 1).is_err());
        let s: Value = serde_json::from_str(&mail_summary(&raw).unwrap()).unwrap();
        assert_eq!(s["attachmentNames"], json!(["a.txt"]));
        let r: Vec<String> = serde_json::from_str(&mail_recipients(&draft()).unwrap()).unwrap();
        assert_eq!(r, ["bob@example.org", "carl@example.net"]);
        assert!(mail_generate_message_id("example.com").ends_with("@example.com>"));
        assert!(mail_build("{", "{}").is_err());
    }

    #[test]
    fn replies_forwards_drafts_and_eml() {
        let raw = built();
        let ctx = json!({"from": {"name": "Bob", "email": "bob@example.org"}, "selfAddresses": ["bob@example.org"]});
        let reply: Value = serde_json::from_str(&mail_reply(&raw, "replyAll", &ctx.to_string()).unwrap()).unwrap();
        assert_eq!(reply["subject"], "Re: Plan für Montag");
        assert_eq!(reply["to"][0]["email"], "ann@example.com");
        assert_eq!(reply["inReplyTo"], "<x1@example.com>");
        let fwd: Value = serde_json::from_str(&mail_reply(&raw, "forward", "").unwrap()).unwrap();
        assert!(fwd["subject"].as_str().unwrap().starts_with("Fwd:"));
        assert_eq!(fwd["attachments"].as_array().unwrap().len(), 1);
        assert!(mail_reply(&raw, "nope", "").is_err());
        let d: Value = serde_json::from_str(&mail_draft_from_message(&raw).unwrap()).unwrap();
        assert_eq!(d["subject"], "Plan für Montag");
        let mut m: Value = serde_json::from_str(&mail_parse(&raw).unwrap()).unwrap();
        m["attachments"][0]["dataBase64"] = json!("aGVsbG8=");
        let eml = mail_message_to_eml(&m.to_string()).unwrap();
        assert_eq!(Message::parse(&eml).subject, "Plan für Montag");
        assert_eq!(mail_reply_subject("Re: x"), "Re: x");
        assert!(mail_forward_subject("x").starts_with("Fwd"));
    }

    #[test]
    fn mbox_threads_search_and_helpers() {
        let a = built();
        let b = mail_build(
            &json!({"from": {"name":"Bob","email":"bob@example.org"}, "to":[{"name":"","email":"ann@example.com"}],
                "subject":"Re: Plan für Montag","textBody":"ok","inReplyTo":"<x1@example.com>",
                "references":["<x1@example.com>"]})
            .to_string(),
            r#"{"nowUnix":1700000100,"messageId":"<x2@example.org>"}"#,
        )
        .unwrap();
        let mut data = a.clone();
        data.extend_from_slice(&b);
        let mbox = mail_mbox_join(&data, &[a.len() as u32, b.len() as u32]).unwrap();
        assert!(mail_mbox_join(&data, &[1]).is_err());
        assert_eq!(mail_mbox_count(&mbox), 2);
        assert_eq!(Message::parse(&mail_mbox_message(&mbox, 1).unwrap()).message_id, "<x2@example.org>");
        assert!(mail_mbox_message(&mbox, 2).is_err());
        let mut summaries: Vec<Value> = serde_json::from_str(&mail_mbox_summaries(&mbox).unwrap()).unwrap();
        summaries[0]["id"] = json!("m1");
        summaries[1]["id"] = json!("m2");
        let list = Value::Array(summaries).to_string();
        let threads: Vec<Value> = serde_json::from_str(&mail_threads(&list).unwrap()).unwrap();
        assert_eq!(threads.len(), 1);
        assert_eq!(threads[0]["messageIds"], json!(["m1", "m2"]));
        let found: Vec<String> = serde_json::from_str(&mail_search("from:bob", &list, "").unwrap()).unwrap();
        assert_eq!(found, ["m2"]);
        let found: Vec<String> =
            serde_json::from_str(&mail_search("body:secret", &list, r#"{"m1":"the secret"}"#).unwrap()).unwrap();
        assert_eq!(found, ["m1"]);
        assert!(mail_matches("has:attachment", &a));
        assert!(!mail_matches("has:attachment", &b));
        let p: Value = serde_json::from_str(&mail_detect_provider("me@gmail.com").unwrap()).unwrap();
        assert_eq!(p["imapHost"], "imap.gmail.com");
        let addrs = mail_parse_addresses("Ann <ann@example.com>, bob@example.org").unwrap();
        assert!(mail_format_addresses(&addrs).unwrap().contains("bob@example.org"));
        assert_eq!(mail_html_to_text("<p>Hi</p>").trim(), "Hi");
    }
}
