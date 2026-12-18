//! Portable Markdown notes & knowledge-base core for NOT42 (OFF42 suite).
//! Extracts `#tags`, `[[wiki-links]]`, checklists, backlinks, and full-text search
//! directly over plain local `.md` files (zero vendor lock-in).

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoteMeta {
    pub id: String,
    pub title: String,
    pub tags: Vec<String>,
    pub links: Vec<String>,
    pub open_tasks: usize,
    pub done_tasks: usize,
}

pub fn analyze_markdown(id: &str, markdown: &str) -> NoteMeta {
    let mut title = id.to_string();
    let mut tags = BTreeSet::new();
    let mut links = BTreeSet::new();
    let mut open_tasks = 0usize;
    let mut done_tasks = 0usize;

    for line in markdown.lines() {
        let trimmed = line.trim();
        if title == id {
            if let Some(h) = trimmed.strip_prefix("# ") {
                let t = h.trim();
                if !t.is_empty() {
                    title = t.to_string();
                }
            }
        }
        if trimmed.starts_with("- [ ] ") || trimmed.starts_with("* [ ] ") {
            open_tasks += 1;
        } else if trimmed.starts_with("- [x] ")
            || trimmed.starts_with("- [X] ")
            || trimmed.starts_with("* [x] ")
        {
            done_tasks += 1;
        }
        // Extract #tags
        for word in trimmed.split_whitespace() {
            if let Some(rest) = word.strip_prefix('#') {
                let tag: String = rest
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
                    .collect();
                if !tag.is_empty() && !rest.starts_with('#') {
                    tags.insert(tag.to_lowercase());
                }
            }
        }
        // Extract [[wiki-links]]
        let mut s = trimmed;
        while let Some(start) = s.find("[[") {
            let after = &s[start + 2..];
            if let Some(end) = after.find("]]") {
                let target = after[..end].trim();
                if !target.is_empty() {
                    links.insert(target.to_string());
                }
                s = &after[end + 2..];
            } else {
                break;
            }
        }
    }

    NoteMeta {
        id: id.to_string(),
        title,
        tags: tags.into_iter().collect(),
        links: links.into_iter().collect(),
        open_tasks,
        done_tasks,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_title_tags_wikilinks_and_tasks() {
        let md = "# План недели\n\nСм. [[Релиз OFF42]] и #работа #mac\n- [x] Собрать IMG42\n- [ ] Проверить COM42\n";
        let meta = analyze_markdown("plan", md);
        assert_eq!(meta.title, "План недели");
        assert_eq!(meta.tags, vec!["mac", "работа"]);
        assert_eq!(meta.links, vec!["Релиз OFF42"]);
        assert_eq!(meta.done_tasks, 1);
        assert_eq!(meta.open_tasks, 1);
    }
}
