//! The file system a store works on: [`DiskFs`] (a real folder; feature `fs`, not on wasm32) or [`MemFs`]
//! (in memory, for the browser and tests). Paths are relative, '/'-separated; "" is the root.

use crate::error::{NotError, NotResult};
use std::collections::BTreeMap;

/// A directory entry or file status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsEntry {
    pub name: String,
    pub is_dir: bool,
    /// Modification time, ms since 1970 UTC.
    pub modified_ms: i64,
    pub size: u64,
}

/// The operations a store needs.
pub trait NoteFs: Send {
    /// Entries of a directory (not recursive). A missing directory is an empty list.
    fn list(&self, dir: &str) -> NotResult<Vec<FsEntry>>;
    /// Status of a file or directory.
    fn stat(&self, path: &str) -> Option<FsEntry>;
    fn read(&self, path: &str) -> NotResult<Vec<u8>>;
    /// Writes a file atomically (a temporary file renamed over the target); parent folders are created.
    /// `now_ms` is the modification time for file systems without a clock.
    fn write_atomic(&mut self, path: &str, data: &[u8], now_ms: i64) -> NotResult<()>;
    fn remove_file(&mut self, path: &str) -> NotResult<()>;
    /// Renames a file; the target's parent folder is created. Fails when the target exists.
    fn rename(&mut self, from: &str, to: &str) -> NotResult<()>;
    fn create_dir_all(&mut self, path: &str) -> NotResult<()>;
    fn set_modified(&mut self, path: &str, ms: i64) -> NotResult<()>;
    /// The absolute OS path of a relative path (`None` in memory).
    fn absolute(&self, path: &str) -> Option<String>;

    fn exists(&self, path: &str) -> bool {
        self.stat(path).is_some()
    }

    /// Every file under a directory, recursively, as paths relative to the store root.
    fn walk(&self, dir: &str) -> NotResult<Vec<String>> {
        let mut out = Vec::new();
        let mut todo = vec![dir.to_string()];
        while let Some(d) = todo.pop() {
            for e in self.list(&d)? {
                let p = crate::util::join(&d, &e.name);
                if e.is_dir {
                    todo.push(p);
                } else {
                    out.push(p);
                }
            }
        }
        out.sort();
        Ok(out)
    }
}

/// Files in memory: path → (bytes, modification time). Directories exist implicitly.
#[derive(Debug, Clone, Default)]
pub struct MemFs {
    files: BTreeMap<String, (Vec<u8>, i64)>,
}

impl MemFs {
    pub fn new() -> Self {
        MemFs::default()
    }

    /// Adds or replaces a file with an explicit modification time (tests and the browser's file picker).
    pub fn insert(&mut self, path: &str, data: Vec<u8>, modified_ms: i64) {
        self.files.insert(path.trim_matches('/').to_string(), (data, modified_ms));
    }

    /// Every file path.
    pub fn paths(&self) -> Vec<String> {
        self.files.keys().cloned().collect()
    }
}

impl NoteFs for MemFs {
    fn list(&self, dir: &str) -> NotResult<Vec<FsEntry>> {
        let prefix = if dir.is_empty() { String::new() } else { format!("{}/", dir.trim_matches('/')) };
        let mut out: BTreeMap<String, FsEntry> = BTreeMap::new();
        for (p, (d, m)) in self.files.range(prefix.clone()..) {
            let Some(rest) = p.strip_prefix(&prefix) else { break };
            match rest.split_once('/') {
                Some((sub, _)) => {
                    let e = out.entry(sub.to_string()).or_insert(FsEntry {
                        name: sub.to_string(),
                        is_dir: true,
                        modified_ms: *m,
                        size: 0,
                    });
                    e.modified_ms = e.modified_ms.max(*m);
                }
                None => {
                    out.insert(
                        rest.to_string(),
                        FsEntry { name: rest.to_string(), is_dir: false, modified_ms: *m, size: d.len() as u64 },
                    );
                }
            }
        }
        Ok(out.into_values().collect())
    }

    fn stat(&self, path: &str) -> Option<FsEntry> {
        let path = path.trim_matches('/');
        if let Some((d, m)) = self.files.get(path) {
            return Some(FsEntry {
                name: crate::util::file_name(path).to_string(),
                is_dir: false,
                modified_ms: *m,
                size: d.len() as u64,
            });
        }
        let prefix = format!("{path}/");
        self.files.keys().any(|k| k.starts_with(&prefix)).then(|| FsEntry {
            name: crate::util::file_name(path).to_string(),
            is_dir: true,
            modified_ms: 0,
            size: 0,
        })
    }

    fn read(&self, path: &str) -> NotResult<Vec<u8>> {
        self.files
            .get(path.trim_matches('/'))
            .map(|(d, _)| d.clone())
            .ok_or_else(|| NotError::NotFound(path.to_string()))
    }

    fn write_atomic(&mut self, path: &str, data: &[u8], now_ms: i64) -> NotResult<()> {
        self.files.insert(path.trim_matches('/').to_string(), (data.to_vec(), now_ms));
        Ok(())
    }

    fn remove_file(&mut self, path: &str) -> NotResult<()> {
        self.files.remove(path.trim_matches('/')).map(|_| ()).ok_or_else(|| NotError::NotFound(path.to_string()))
    }

    fn rename(&mut self, from: &str, to: &str) -> NotResult<()> {
        if self.files.contains_key(to.trim_matches('/')) {
            return Err(NotError::Invalid(format!("{to} exists")));
        }
        let v = self.files.remove(from.trim_matches('/')).ok_or_else(|| NotError::NotFound(from.to_string()))?;
        self.files.insert(to.trim_matches('/').to_string(), v);
        Ok(())
    }

    fn create_dir_all(&mut self, _path: &str) -> NotResult<()> {
        Ok(())
    }

    fn set_modified(&mut self, path: &str, ms: i64) -> NotResult<()> {
        let e = self.files.get_mut(path.trim_matches('/')).ok_or_else(|| NotError::NotFound(path.to_string()))?;
        e.1 = ms;
        Ok(())
    }

    fn absolute(&self, _path: &str) -> Option<String> {
        None
    }
}

#[cfg(all(feature = "fs", not(target_arch = "wasm32")))]
pub use disk::DiskFs;

#[cfg(all(feature = "fs", not(target_arch = "wasm32")))]
mod disk {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

    /// A real folder. Relative paths are under `root`; absolute paths (as the Mac stores for file cards) are used
    /// as they are.
    #[derive(Debug, Clone)]
    pub struct DiskFs {
        root: PathBuf,
    }

    fn ms(t: SystemTime) -> i64 {
        match t.duration_since(UNIX_EPOCH) {
            Ok(d) => d.as_millis() as i64,
            Err(e) => -(e.duration().as_millis() as i64),
        }
    }

    impl DiskFs {
        pub fn new(root: impl Into<PathBuf>) -> Self {
            DiskFs { root: root.into() }
        }

        pub fn root(&self) -> &Path {
            &self.root
        }

        fn path(&self, rel: &str) -> PathBuf {
            let p = Path::new(rel);
            if p.is_absolute() || rel.starts_with('/') {
                return p.to_path_buf();
            }
            let mut out = self.root.clone();
            for part in rel.split('/').filter(|s| !s.is_empty()) {
                out.push(part);
            }
            out
        }

        fn entry(name: String, md: &std::fs::Metadata) -> FsEntry {
            FsEntry {
                name,
                is_dir: md.is_dir(),
                modified_ms: md.modified().map(ms).unwrap_or(0),
                size: if md.is_dir() { 0 } else { md.len() },
            }
        }
    }

    impl NoteFs for DiskFs {
        fn list(&self, dir: &str) -> NotResult<Vec<FsEntry>> {
            let rd = match std::fs::read_dir(self.path(dir)) {
                Ok(rd) => rd,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
                Err(e) => return Err(e.into()),
            };
            let mut out = Vec::new();
            for e in rd {
                let e = e?;
                let Ok(name) = e.file_name().into_string() else { continue };
                // Follows symbolic links (a linked attachments folder works).
                let Ok(md) = std::fs::metadata(e.path()) else { continue };
                out.push(Self::entry(name, &md));
            }
            out.sort_by(|a, b| a.name.cmp(&b.name));
            Ok(out)
        }

        fn stat(&self, path: &str) -> Option<FsEntry> {
            let p = self.path(path);
            let md = std::fs::metadata(&p).ok()?;
            Some(Self::entry(crate::util::file_name(path).to_string(), &md))
        }

        fn read(&self, path: &str) -> NotResult<Vec<u8>> {
            Ok(std::fs::read(self.path(path))?)
        }

        fn write_atomic(&mut self, path: &str, data: &[u8], _now_ms: i64) -> NotResult<()> {
            use std::io::Write;
            let target = self.path(path);
            let dir = target.parent().map(Path::to_path_buf).unwrap_or_else(|| self.root.clone());
            std::fs::create_dir_all(&dir)?;
            let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
            let tmp = dir.join(format!(".not42-tmp-{}-{}", std::process::id(), n));
            let result = (|| -> std::io::Result<()> {
                let mut f = std::fs::File::create(&tmp)?;
                f.write_all(data)?;
                f.sync_all()?;
                drop(f);
                std::fs::rename(&tmp, &target)
            })();
            if result.is_err() {
                let _ = std::fs::remove_file(&tmp);
            }
            Ok(result?)
        }

        fn remove_file(&mut self, path: &str) -> NotResult<()> {
            Ok(std::fs::remove_file(self.path(path))?)
        }

        fn rename(&mut self, from: &str, to: &str) -> NotResult<()> {
            let t = self.path(to);
            if t.exists() {
                return Err(NotError::Invalid(format!("{to} exists")));
            }
            if let Some(p) = t.parent() {
                std::fs::create_dir_all(p)?;
            }
            Ok(std::fs::rename(self.path(from), t)?)
        }

        fn create_dir_all(&mut self, path: &str) -> NotResult<()> {
            Ok(std::fs::create_dir_all(self.path(path))?)
        }

        fn set_modified(&mut self, path: &str, ms: i64) -> NotResult<()> {
            let t = if ms >= 0 {
                UNIX_EPOCH + Duration::from_millis(ms as u64)
            } else {
                UNIX_EPOCH - Duration::from_millis(ms.unsigned_abs())
            };
            let f = std::fs::OpenOptions::new().write(true).open(self.path(path))?;
            f.set_modified(t)?;
            Ok(())
        }

        fn absolute(&self, path: &str) -> Option<String> {
            Some(self.path(path).to_string_lossy().into_owned())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memfs_lists_dirs_and_files() {
        let mut fs = MemFs::new();
        fs.insert("Notes/a.md", b"a".to_vec(), 1);
        fs.insert("Notes/sub/b.md", b"bb".to_vec(), 5);
        fs.insert("Notesx.md", b"x".to_vec(), 1);
        let l = fs.list("Notes").unwrap();
        assert_eq!(l.len(), 2);
        assert!(l.iter().any(|e| e.is_dir && e.name == "sub"));
        assert_eq!(fs.walk("Notes").unwrap(), vec!["Notes/a.md", "Notes/sub/b.md"]);
        assert!(fs.stat("Notes/sub").unwrap().is_dir);
        fs.rename("Notes/a.md", "Notes/c.md").unwrap();
        assert!(fs.rename("Notes/c.md", "Notes/sub/b.md").is_err());
        assert_eq!(fs.read("Notes/c.md").unwrap(), b"a");
    }

    #[cfg(all(feature = "fs", not(target_arch = "wasm32")))]
    #[test]
    fn diskfs_atomic_write_and_mtime() {
        let dir = tempfile::tempdir().unwrap();
        let mut fs = DiskFs::new(dir.path());
        fs.write_atomic("a/b.md", b"hello", 0).unwrap();
        fs.write_atomic("a/b.md", b"hello2", 0).unwrap();
        assert_eq!(fs.read("a/b.md").unwrap(), b"hello2");
        fs.set_modified("a/b.md", 1_700_000_000_000).unwrap();
        assert_eq!(fs.stat("a/b.md").unwrap().modified_ms, 1_700_000_000_000);
        let names: Vec<String> = fs.list("a").unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["b.md"], "no temporary files left behind");
        assert!(fs.list("missing").unwrap().is_empty());
    }
}
