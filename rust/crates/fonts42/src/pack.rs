//! The desktop font pack: `manifest.json`, `pack/*.ttf` and `licences/*` in the user's data folder
//! (`<off42 data>/fonts`, see `suite42_app::storage::local_data`; the macOS apps use the same folder, or the App
//! Group container in the App Store edition). The pack is optional: apps work with system fonts without it, and with
//! it they register its faces at start (Core Text, GDI, egui) so documents using Calibri, Arial or Times New Roman
//! keep their line breaks on every computer.
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::Style;

/// Where the web site publishes the library (the same files the browser loads), for [`download`].
pub const DEFAULT_URL: &str = "https://off42.cc/app/fonts/suite/";
/// Largest file the pack accepts (the biggest unmodified face is about 1 MB).
const MAX_FILE: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub version: u32,
    pub fonts: Vec<ManifestFont>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestFont {
    pub id: String,
    pub name: String,
    pub category: String,
    pub licence_file: String,
    pub faces: BTreeMap<String, ManifestFace>,
    #[serde(default)]
    pub unmodified: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestFace {
    pub weight: u16,
    pub italic: bool,
    /// The family name inside the font file (what Core Text, GDI and fontconfig register it as).
    pub family: String,
    pub pack: FileEntry,
    #[serde(default)]
    pub web: Vec<serde_json::Value>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct FileEntry {
    pub file: String,
    pub bytes: u64,
    pub sha256: String,
}

/// One face of the installed pack.
#[derive(Clone, Debug, PartialEq)]
pub struct InstalledFace {
    pub id: String,
    pub family: String,
    pub style: Style,
    pub path: PathBuf,
}

impl Manifest {
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        let m: Manifest = serde_json::from_slice(data).map_err(|e| format!("The font manifest is not valid: {e}"))?;
        if m.version != 1 {
            return Err(format!("Font manifest version {} is not supported.", m.version));
        }
        for f in &m.fonts {
            for file in std::iter::once(f.licence_file.as_str()).chain(f.faces.values().map(|x| x.pack.file.as_str())) {
                if !safe_relative(file) {
                    return Err(format!("The font manifest names an unsafe path: {file}"));
                }
            }
        }
        Ok(m)
    }

    /// Every file the desktop pack consists of (fonts and licences), without the manifest itself.
    fn pack_files(&self) -> Vec<(String, Option<&FileEntry>)> {
        let mut out = Vec::new();
        for f in &self.fonts {
            out.push((f.licence_file.clone(), None));
            for face in f.faces.values() {
                out.push((face.pack.file.clone(), Some(&face.pack)));
            }
        }
        out
    }
}

/// Paths in the manifest stay inside the pack folder: `dir/name` with plain names only.
fn safe_relative(path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    parts.len() == 2
        && parts.iter().all(|p| {
            !p.is_empty() && *p != "." && *p != ".." && p.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
        })
}

fn hex(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn read_limited(path: &Path) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut data = Vec::new();
    file.take(MAX_FILE + 1).read_to_end(&mut data).map_err(|e| format!("{}: {e}", path.display()))?;
    if data.len() as u64 > MAX_FILE {
        return Err(format!("{} is too large for a font.", path.display()));
    }
    Ok(data)
}

/// The faces of the pack installed in `dir`; empty when there is no pack. A face whose file is missing or has the
/// wrong size is left out (a full check of the SHA-256 happens when the pack is installed).
pub fn installed(dir: &Path) -> Vec<InstalledFace> {
    let Ok(data) = std::fs::read(dir.join("manifest.json")) else { return vec![] };
    let Ok(manifest) = Manifest::parse(&data) else { return vec![] };
    let mut out = Vec::new();
    for f in &manifest.fonts {
        for (key, face) in &f.faces {
            let (Some(style), path) = (Style::from_key(key), dir.join(&face.pack.file)) else { continue };
            if std::fs::metadata(&path).is_ok_and(|m| m.len() == face.pack.bytes) {
                out.push(InstalledFace { id: f.id.clone(), family: face.family.clone(), style, path });
            }
        }
    }
    out
}

/// Installs the pack from a folder laid out like `fonts42/dist` (or the web site's `fonts/suite`), checking each
/// file's size and SHA-256 first. The new pack replaces the old one only when every file checked out.
pub fn install_from_dir(source: &Path, dir: &Path) -> Result<usize, String> {
    install(dir, |name| read_limited(&source.join(name)))
}

fn sibling_dir(dir: &Path, suffix: &str) -> PathBuf {
    let mut name = dir
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| std::ffi::OsString::from("fonts"));
    name.push(suffix);
    dir.with_file_name(name)
}

/// Downloads the pack from `base_url` (ending in `/`, https only) with the system's `curl`, then installs it as
/// [`install_from_dir`] does.
#[cfg(not(target_arch = "wasm32"))]
pub fn download(base_url: &str, dir: &Path) -> Result<usize, String> {
    if !base_url.starts_with("https://") || !base_url.ends_with('/') {
        return Err("The font pack address must be an https:// folder.".into());
    }
    let staging = sibling_dir(dir, ".download");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let fetch = |name: &str| -> Result<Vec<u8>, String> {
        let target = staging.join(name.replace('/', "_"));
        let status = std::process::Command::new("curl")
            .args(["-fsSL", "--proto", "=https", "--max-filesize", &MAX_FILE.to_string(), "-o"])
            .arg(&target)
            .arg(format!("{base_url}{name}"))
            .status()
            .map_err(|e| format!("curl could not be started: {e}"))?;
        if !status.success() {
            return Err(format!("Downloading {name} failed ({status})."));
        }
        read_limited(&target)
    };
    let result = install(dir, fetch);
    let _ = std::fs::remove_dir_all(&staging);
    result
}

fn install(dir: &Path, read: impl Fn(&str) -> Result<Vec<u8>, String>) -> Result<usize, String> {
    let manifest_data = read("manifest.json")?;
    let manifest = Manifest::parse(&manifest_data)?;
    let parent = dir.parent().ok_or("The font folder has no parent folder.")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let staging = sibling_dir(dir, ".new");
    let _ = std::fs::remove_dir_all(&staging);
    let mut faces = 0;
    let write = |name: &str, data: &[u8]| -> Result<(), String> {
        let path = staging.join(name);
        std::fs::create_dir_all(path.parent().expect("pack path has a folder")).map_err(|e| e.to_string())?;
        std::fs::write(&path, data).map_err(|e| format!("{}: {e}", path.display()))
    };
    let staged = (|| {
        for (name, entry) in manifest.pack_files() {
            let data = read(&name)?;
            if let Some(entry) = entry {
                if data.len() as u64 != entry.bytes || hex(&Sha256::digest(&data)) != entry.sha256 {
                    return Err(format!("{name} does not match the font manifest."));
                }
                faces += 1;
            }
            write(&name, &data)?;
        }
        write("manifest.json", &manifest_data)
    })();
    if let Err(e) = staged {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(e);
    }
    let old = sibling_dir(dir, ".old");
    let _ = std::fs::remove_dir_all(&old);
    let had_old = dir.exists();
    if had_old {
        std::fs::rename(dir, &old).map_err(|e| {
            let _ = std::fs::remove_dir_all(&staging);
            e.to_string()
        })?;
    }
    if let Err(e) = std::fs::rename(&staging, dir) {
        if had_old {
            let _ = std::fs::rename(&old, dir);
        }
        let _ = std::fs::remove_dir_all(&staging);
        return Err(e.to_string());
    }
    let _ = std::fs::remove_dir_all(&old);
    Ok(faces)
}

/// Removes the installed pack.
pub fn remove(dir: &Path) -> Result<(), String> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(root: &Path, tamper: bool) {
        let font = b"pretend font data".to_vec();
        std::fs::create_dir_all(root.join("pack")).unwrap();
        std::fs::create_dir_all(root.join("licences")).unwrap();
        std::fs::write(root.join("pack/demo-regular.ttf"), if tamper { b"other data" } else { &font[..] }).unwrap();
        std::fs::write(root.join("licences/demo-LICENSE.txt"), "OFL").unwrap();
        let manifest = serde_json::json!({"version": 1, "fonts": [{"id": "demo", "name": "Demo", "category": "sans",
            "licenceFile": "licences/demo-LICENSE.txt", "faces": {"regular": {"weight": 400, "italic": false,
            "family": "Demo", "pack": {"file": "pack/demo-regular.ttf", "bytes": font.len(),
            "sha256": hex(&Sha256::digest(&font))}}}}]});
        std::fs::write(root.join("manifest.json"), manifest.to_string()).unwrap();
    }

    #[test]
    fn installs_checked_files_and_lists_faces() {
        let tmp = tempfile::tempdir().unwrap();
        let (source, dir) = (tmp.path().join("dist"), tmp.path().join("data/fonts"));
        fixture(&source, false);
        assert!(installed(&dir).is_empty());
        assert_eq!(install_from_dir(&source, &dir), Ok(1));
        let faces = installed(&dir);
        assert_eq!(faces.len(), 1);
        assert_eq!((faces[0].family.as_str(), faces[0].style), ("Demo", Style::Regular));
        assert!(dir.join("licences/demo-LICENSE.txt").exists(), "licences travel with the fonts");
        remove(&dir).unwrap();
        assert!(installed(&dir).is_empty());
    }

    #[test]
    fn a_tampered_file_installs_nothing_and_keeps_the_old_pack() {
        let tmp = tempfile::tempdir().unwrap();
        let (good, bad, dir) = (tmp.path().join("good"), tmp.path().join("bad"), tmp.path().join("fonts"));
        fixture(&good, false);
        fixture(&bad, true);
        install_from_dir(&good, &dir).unwrap();
        let err = install_from_dir(&bad, &dir).unwrap_err();
        assert!(err.contains("does not match"), "{err}");
        assert_eq!(installed(&dir).len(), 1, "the previous pack stays");
        assert!(!dir.with_extension("new").exists());
    }

    #[test]
    fn manifest_paths_stay_inside_the_pack() {
        assert!(safe_relative("pack/carlito-regular.ttf"));
        for bad in ["../x.ttf", "pack/../../x", "/etc/passwd", "pack/a/b.ttf", "x.ttf", "pack/"] {
            assert!(!safe_relative(bad), "{bad}");
        }
        let m = br#"{"version":1,"fonts":[{"id":"a","name":"A","category":"sans","licenceFile":"../LICENSE","faces":{}}]}"#;
        assert!(Manifest::parse(m).is_err());
    }

    /// The pack built by scripts/build-fonts.py (skipped with a note when dist/ was not built).
    #[test]
    fn built_pack_matches_the_catalogue() {
        let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("dist");
        let Ok(data) = std::fs::read(dist.join("manifest.json")) else {
            eprintln!("fonts42/dist not built: run scripts/build-fonts.py to check the pack");
            return;
        };
        let manifest = Manifest::parse(&data).unwrap();
        assert_eq!(manifest.fonts.len(), crate::catalogue().len());
        for f in crate::catalogue() {
            let m = manifest.fonts.iter().find(|m| m.id == f.id).unwrap_or_else(|| panic!("{} built", f.id));
            assert_eq!(m.faces.keys().collect::<Vec<_>>(), f.faces.keys().collect::<Vec<_>>(), "{}", f.id);
            for face in m.faces.values() {
                let bytes = std::fs::read(dist.join(&face.pack.file)).unwrap();
                assert_eq!(hex(&Sha256::digest(&bytes)), face.pack.sha256, "{}", face.pack.file);
                assert!(!face.web.is_empty(), "{} has browser files", face.pack.file);
            }
        }
    }
}
