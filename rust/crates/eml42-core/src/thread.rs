//! Conversations: messages joined by `References` / `In-Reply-To`, with a subject fallback for replies whose
//! client dropped the headers.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::model::MessageSummary;

/// One conversation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    /// Stable id: the store id of the oldest message.
    pub id: String,
    /// Subject of the oldest message, reply prefixes removed.
    pub subject: String,
    /// Store ids, oldest first.
    pub message_ids: Vec<String>,
    /// Date of the newest message (unix seconds).
    pub last_date: i64,
    pub unread: u32,
    pub flagged: bool,
    pub has_attachments: bool,
    /// Sender display names, in order of first appearance.
    pub participants: Vec<String>,
}

/// Subject without `Re:`, `Fwd:`, `Fw:`, `AW:`, `SV:`, `Re[2]:` prefixes and `[list]` tags, lower-cased and
/// whitespace-collapsed (for grouping; not for display — see [`Thread::subject`]).
pub fn normalize_subject(s: &str) -> String {
    strip_prefixes(s).to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

fn strip_prefixes(s: &str) -> String {
    let mut t = s.trim().to_string();
    loop {
        let lower = t.to_lowercase();
        let mut cut = None;
        for p in ["re:", "fwd:", "fw:", "aw:", "sv:", "wg:", "tr:", "ответ:", "переслать:"] {
            if lower.starts_with(p) {
                cut = Some(t.char_indices().nth(p.chars().count()).map(|(i, _)| i).unwrap_or(t.len()));
                break;
            }
        }
        if cut.is_none() && lower.starts_with("re[") {
            if let Some(end) = lower.find("]:") {
                cut = Some(end + 2);
            }
        }
        if cut.is_none() && t.starts_with('[') {
            if let Some(end) = t.find(']') {
                if end < 40 {
                    cut = Some(end + 1);
                }
            }
        }
        match cut {
            Some(c) => t = t[c..].trim_start().to_string(),
            None => return t,
        }
    }
}

fn has_reply_prefix(s: &str) -> bool {
    strip_prefixes(s).len() != s.trim().len()
}

struct Dsu {
    parent: Vec<usize>,
}

impl Dsu {
    fn find(&mut self, x: usize) -> usize {
        let mut r = x;
        while self.parent[r] != r {
            r = self.parent[r];
        }
        let mut c = x;
        while self.parent[c] != r {
            let n = self.parent[c];
            self.parent[c] = r;
            c = n;
        }
        r
    }
    fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        if ra != rb {
            self.parent[ra.max(rb)] = ra.min(rb);
        }
    }
}

/// Groups messages into conversations, newest conversation first. Messages are joined when one names the other
/// (or a common ancestor, even a missing one) in `References`/`In-Reply-To`. A message without those headers
/// whose subject has a reply prefix joins the conversation of the same normalized subject.
pub fn build_threads(messages: &[MessageSummary]) -> Vec<Thread> {
    let n = messages.len();
    let mut keys: HashMap<String, usize> = HashMap::new();
    let mut dsu = Dsu { parent: (0..n).collect() };
    let node = |key: &str, dsu: &mut Dsu, keys: &mut HashMap<String, usize>| -> usize {
        if let Some(&k) = keys.get(key) {
            return k;
        }
        let id = dsu.parent.len();
        dsu.parent.push(id);
        keys.insert(key.to_string(), id);
        id
    };
    for (i, m) in messages.iter().enumerate() {
        if !m.message_id.is_empty() {
            let k = node(&m.message_id.to_ascii_lowercase(), &mut dsu, &mut keys);
            dsu.union(i, k);
        }
        for r in m.references.iter().chain(m.in_reply_to.iter()) {
            let k = node(&r.to_ascii_lowercase(), &mut dsu, &mut keys);
            dsu.union(i, k);
        }
    }
    // Subject fallback.
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by_key(|&i| messages[i].date);
    let mut by_subject: HashMap<String, usize> = HashMap::new();
    for &i in &order {
        let m = &messages[i];
        let norm = normalize_subject(&m.subject);
        if norm.is_empty() {
            continue;
        }
        let headerless = m.references.is_empty() && m.in_reply_to.is_none();
        match by_subject.get(&norm) {
            Some(&first) if headerless && has_reply_prefix(&m.subject) => dsu.union(i, first),
            Some(_) => {}
            None => {
                by_subject.insert(norm, i);
            }
        }
    }
    let mut groups: HashMap<usize, Vec<usize>> = HashMap::new();
    for &i in &order {
        let r = dsu.find(i);
        groups.entry(r).or_default().push(i);
    }
    let mut threads: Vec<Thread> = groups
        .into_values()
        .map(|idx| {
            let first = &messages[idx[0]];
            let mut participants: Vec<String> = Vec::new();
            for &i in &idx {
                if let Some(f) = messages[i].from.first() {
                    let name = f.display_name().to_string();
                    if !participants.contains(&name) {
                        participants.push(name);
                    }
                }
            }
            Thread {
                id: first.id.clone(),
                subject: strip_prefixes(&first.subject),
                message_ids: idx.iter().map(|&i| messages[i].id.clone()).collect(),
                last_date: idx.iter().map(|&i| messages[i].date).max().unwrap_or(0),
                unread: idx.iter().filter(|&&i| !messages[i].flags.seen).count() as u32,
                flagged: idx.iter().any(|&i| messages[i].flags.flagged),
                has_attachments: idx.iter().any(|&i| messages[i].has_attachments()),
                participants,
            }
        })
        .collect();
    threads.sort_by(|a, b| b.last_date.cmp(&a.last_date).then_with(|| a.id.cmp(&b.id)));
    threads
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::address::Address;

    fn msg(id: &str, mid: &str, refs: &[&str], subject: &str, date: i64) -> MessageSummary {
        MessageSummary {
            id: id.into(),
            message_id: mid.into(),
            references: refs.iter().map(|s| s.to_string()).collect(),
            subject: subject.into(),
            date,
            from: vec![Address::new(id.to_uppercase(), format!("{id}@x"))],
            ..Default::default()
        }
    }

    #[test]
    fn groups_by_references_and_subject() {
        let mut list = vec![
            msg("a", "<1@x>", &[], "Plan", 10),
            msg("b", "<2@x>", &["<1@x>"], "Re: Plan", 20),
            msg("c", "<3@x>", &["<missing@x>"], "Other", 30),
            msg("d", "<4@x>", &["<missing@x>"], "Re: Other", 40),
            msg("e", "<5@x>", &[], "RE: [list] Plan", 50),
            msg("f", "<6@x>", &[], "Plan", 60),
            msg("g", "", &[], "Unrelated", 1),
        ];
        list[1].in_reply_to = Some("<1@x>".into());
        list[4].flags.seen = true;
        let t = build_threads(&list);
        // A new message with the same subject but no reply prefix starts its own conversation.
        assert_eq!(t.len(), 4);
        assert_eq!(t[0].message_ids, vec!["f"]);
        // The Plan conversation took the headerless "RE: [list] Plan" by subject.
        assert_eq!(t[1].message_ids, vec!["a", "b", "e"]);
        assert_eq!(t[1].subject, "Plan");
        assert_eq!(t[1].last_date, 50);
        assert_eq!(t[1].unread, 2);
        assert_eq!(t[2].message_ids, vec!["c", "d"]);
        assert_eq!(t[2].participants, vec!["C", "D"]);
        assert_eq!(t[3].message_ids, vec!["g"]);
    }

    #[test]
    fn normalizes_subjects() {
        assert_eq!(normalize_subject("Re: Fwd: RE[3]: [team]  Weekly   Report"), "weekly report");
        assert_eq!(normalize_subject("Ответ: Привет"), "привет");
        assert_eq!(normalize_subject(""), "");
    }
}
