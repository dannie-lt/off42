//! Two-way sync planning between the notes folder and another Markdown folder (the Mac's `NotFolderSyncPlan`).
//! The store carries the plan out in [`crate::NotesStore::sync_with_folder`].

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// What to do with one file name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncActionKind {
    /// Copy the notes folder's version to the other folder.
    ToRemote,
    /// Copy the other folder's version into the notes folder.
    ToLocal,
    /// Deleted in the other folder and unchanged here: move the local file to the trash.
    TrashLocal,
    /// Deleted here and unchanged there: move the other folder's file to its trash.
    TrashRemote,
    /// Changed on both sides: keep both (the other version as a "(conflict …)" copy).
    Conflict,
    /// Identical.
    Same,
}

/// One planned action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncAction {
    pub kind: SyncActionKind,
    pub name: String,
}

/// Digests (file name → content digest) of the last completed sync; the caller keeps it between runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SyncState {
    pub base: BTreeMap<String, String>,
}

/// Counts of a sync run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SyncReport {
    pub actions: Vec<SyncAction>,
    /// Files copied or trashed.
    pub changed: i64,
    pub conflicts: i64,
    /// Attachments copied (missing files only; existing ones are never replaced).
    pub attachments_copied: i64,
}

/// Plans a sync from content digests: the side that changed since `base` wins; a file deleted on one side is
/// trashed on the other only when it was unchanged there; both changed is a conflict.
pub fn plan(
    local: &BTreeMap<String, String>,
    remote: &BTreeMap<String, String>,
    base: &BTreeMap<String, String>,
) -> Vec<SyncAction> {
    let names: BTreeSet<&String> = local.keys().chain(remote.keys()).collect();
    let mut out = Vec::new();
    for name in names {
        let (l, r, b) = (local.get(name), remote.get(name), base.get(name));
        let kind = match (l, r) {
            (Some(l), Some(r)) => {
                if l == r {
                    SyncActionKind::Same
                } else if Some(l) == b {
                    SyncActionKind::ToLocal
                } else if Some(r) == b {
                    SyncActionKind::ToRemote
                } else {
                    SyncActionKind::Conflict
                }
            }
            (Some(l), None) => {
                if b == Some(l) {
                    SyncActionKind::TrashLocal
                } else {
                    SyncActionKind::ToRemote
                }
            }
            (None, Some(r)) => {
                if b == Some(r) {
                    SyncActionKind::TrashRemote
                } else {
                    SyncActionKind::ToLocal
                }
            }
            (None, None) => continue,
        };
        out.push(SyncAction { kind, name: name.clone() });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect()
    }

    #[test]
    fn plan_matches_the_mac_selftest() {
        let p = plan(
            &m(&[("a.md", "1"), ("b.md", "2"), ("c.md", "3"), ("d.md", "4"), ("f.md", "6")]),
            &m(&[("a.md", "1"), ("b.md", "9"), ("c.md", "3x"), ("e.md", "5"), ("f.md", "7")]),
            &m(&[("a.md", "1"), ("b.md", "2"), ("c.md", "3"), ("d.md", "4"), ("e.md", "0"), ("f.md", "0")]),
        );
        use SyncActionKind::*;
        let kinds: Vec<(SyncActionKind, &str)> = p.iter().map(|a| (a.kind, a.name.as_str())).collect();
        assert_eq!(kinds, vec![(Same, "a.md"), (ToLocal, "b.md"), (ToLocal, "c.md"), (TrashLocal, "d.md"), (ToLocal, "e.md"), (Conflict, "f.md")]);
    }
}
