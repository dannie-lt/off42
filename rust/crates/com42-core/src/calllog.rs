//! Call events in any language. Calls leave system messages in a conversation ("Missed voice call", "Anna joined the
//! call", …) in the language of the app or relay that wrote them. These helpers recognise every spelling the Apple
//! apps ship plus the relay's own Russian texts, classify them for the calls history and show them in another language.

use std::collections::HashMap;

use crate::model::{CallLogEntry, CallLogKind, ChatMessage, Room};
use crate::system_texts::SYSTEM_TEXTS;

/// A recognised call event text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemTextMatch {
    pub kind: CallLogKind,
    /// The template key (`com_missed_voice`, `com_joined_call`, …; the iOS string keys).
    pub template: String,
    /// The name in the text, for templates that have one.
    pub person: Option<String>,
}

/// Recognises a call event text in any shipped language.
pub fn match_system_text(body: &str) -> Option<SystemTextMatch> {
    let text = body.trim();
    for (kind, key, _lang, t) in SYSTEM_TEXTS {
        if let Some((prefix, suffix)) = t.split_once("%@") {
            if text.len() > prefix.len() + suffix.len() && text.starts_with(prefix) && text.ends_with(suffix) {
                let arg = &text[prefix.len()..text.len() - suffix.len()];
                if !arg.is_empty() {
                    return Some(SystemTextMatch {
                        kind: *kind,
                        template: key.to_string(),
                        person: Some(arg.to_string()),
                    });
                }
            }
        } else if *t == text {
            return Some(SystemTextMatch { kind: *kind, template: key.to_string(), person: None });
        }
    }
    None
}

/// The template in `lang` (`en`, `ru`, `de`, …, `zh-Hans`; a region suffix such as `pt-BR` falls back to `pt`, an
/// unknown language to English). The first spelling of a template in a language is the app's own one.
pub fn system_text_template(template: &str, lang: &str) -> Option<&'static str> {
    let find = |l: &str| SYSTEM_TEXTS.iter().find(|(_, k, tl, _)| *k == template && *tl == l).map(|(_, _, _, t)| *t);
    find(lang).or_else(|| lang.split(['-', '_']).next().and_then(find)).or_else(|| find("en"))
}

/// Shows a stored call event text in `lang`; other texts come back unchanged.
pub fn display_system_text(body: &str, lang: &str) -> String {
    let Some(m) = match_system_text(body) else {
        return body.to_string();
    };
    let Some(t) = system_text_template(&m.template, lang) else {
        return body.to_string();
    };
    match &m.person {
        Some(p) => t.replacen("%@", p, 1),
        None => t.to_string(),
    }
}

/// The calls history: one entry per recognised call event in the conversations, newest first.
pub fn build_call_log(rooms: &[Room], messages: &[ChatMessage]) -> Vec<CallLogEntry> {
    let by_id: HashMap<&str, &Room> = rooms.iter().map(|r| (r.id.as_str(), r)).collect();
    let mut out: Vec<CallLogEntry> = messages
        .iter()
        .filter(|m| m.is_system)
        .filter_map(|m| {
            let room = by_id.get(m.room_id.as_str())?;
            let found = match_system_text(&m.body)?;
            Some(CallLogEntry {
                id: m.id.clone(),
                room_id: room.id.clone(),
                room_slug: room.slug.clone(),
                room_title: room.title.clone(),
                kind: found.kind,
                person: found.person,
                text: m.body.clone(),
                time: m.timestamp_iso.clone(),
            })
        })
        .collect();
    out.reverse();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_every_language_and_relay_texts() {
        assert_eq!(match_system_text("Missed voice call").unwrap().kind, CallLogKind::MissedVoice);
        assert_eq!(match_system_text("Пропущенный видеозвонок").unwrap().kind, CallLogKind::MissedVideo);
        let j = match_system_text("Anna joined the call").unwrap();
        assert_eq!((j.kind, j.person.as_deref()), (CallLogKind::Joined, Some("Anna")));
        let host = match_system_text("Иван вошёл как хозяин встречи").unwrap();
        assert_eq!((host.kind, host.person.as_deref()), (CallLogKind::Joined, Some("Иван")));
        assert_eq!(
            match_system_text("Конференция автоматически закрыта — все участники вышли.").unwrap().kind,
            CallLogKind::Ended
        );
        assert_eq!(match_system_text("Max завершил конференцию для всех.").unwrap().kind, CallLogKind::Ended);
        assert_eq!(match_system_text("Max вышел из звонка").unwrap().kind, CallLogKind::Left);
        assert_eq!(match_system_text("未接语音来电").unwrap().kind, CallLogKind::MissedVoice);
        assert!(match_system_text("hello").is_none());
        assert!(match_system_text(" joined the call").is_none(), "an empty name is not a match");
    }

    #[test]
    fn displays_in_another_language() {
        assert_eq!(display_system_text("Anna joined the call", "ru"), "Anna подключился к звонку");
        assert_eq!(display_system_text("Пропущенный голосовой звонок", "de-AT"), "Verpasster Sprachanruf");
        assert_eq!(display_system_text("Missed video call", "xx"), "Missed video call");
        assert_eq!(display_system_text("plain text", "ru"), "plain text");
    }
}
