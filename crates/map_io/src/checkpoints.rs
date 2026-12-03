//! Persistent project versions. Metadata and the native document share one
//! atomic file so a partially committed record never appears in the list.
//!
//! A project's history lives beside it in `<file>.atlas.history/`; an
//! unsaved draft's under the recovery folder (`draft-history/<key>/`),
//! copied into the project's history on its first save. Each version is one file:
//!
//! ```text
//! "ATLSHST1" | header length (u32 LE) | header (JSON Entry) | project bytes (.atlas)
//! ```
//!
//! Ids are a time stamp, the process id and a counter (digits and dashes),
//! so they sort by time. Automatic versions are trimmed to the newest
//! `keep`; named (manual) ones stay until deleted. A lock file serialises
//! writers sharing a history.
use crate::{project, recovery};
use map_core::Document;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// The first bytes of a version file.
const MAGIC: &[u8; 8] = b"ATLSHST1";
/// The extension of version files.
const EXT: &str = "atlaspoint";
/// The largest header read (a damaged length cannot ask for more).
const MAX_HEADER: usize = 128 << 10;
/// Counter that keeps ids made in the same nanosecond apart.
static NEXT: AtomicU64 = AtomicU64::new(0);

/// A version named by the user, or one saved automatically (trimmed).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    Manual,
    Automatic,
}

/// A version's header: id, title, when (seconds since 1970), kind, and the
/// name of the board it was taken from.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub title: String,
    pub saved_at: u64,
    pub kind: Kind,
    pub board: String,
}

/// A history folder, and the draft's key when it belongs to an unsaved draft.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Store {
    root: PathBuf,
    draft: Option<String>,
}

/// Seconds now, and a new id: nanoseconds, process id and counter, zero
/// padded so ids sort by time.
fn stamp() -> (u64, String) {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let nonce = NEXT.fetch_add(1, Ordering::Relaxed);
    (
        elapsed.as_secs(),
        format!(
            "{:024}-{:010}-{:016}",
            elapsed.as_nanos(),
            std::process::id(),
            nonce
        ),
    )
}

/// An id or draft key: 1 to 76 digits and dashes (it becomes a file name).
fn valid_key(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 76
        && id
            .as_bytes()
            .iter()
            .all(|c| c.is_ascii_digit() || *c == b'-')
}

impl Store {
    /// A new draft history in the default recovery folder.
    pub fn draft() -> Self {
        Self::from_draft(&stamp().1).expect("generated draft key")
    }

    /// A new draft history in `recovery_directory`.
    pub fn draft_in(recovery_directory: &Path) -> Self {
        Self::from_draft_in(recovery_directory, &stamp().1).expect("generated draft key")
    }

    /// The draft history with this key in the default recovery folder.
    pub fn from_draft(key: &str) -> Option<Self> {
        Self::from_draft_in(&recovery::default_dir(), key)
    }

    /// The draft history with this key (none for an invalid key).
    pub fn from_draft_in(recovery_directory: &Path, key: &str) -> Option<Self> {
        valid_key(key).then(|| Self {
            root: recovery_directory.join("draft-history").join(key),
            draft: Some(key.to_owned()),
        })
    }

    /// The history of the project saved at `path`.
    pub fn for_project(path: &Path) -> Self {
        // Canonicalize aliases so the same saved project shares one history.
        let path = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
        let mut sidecar = path.as_os_str().to_os_string();
        sidecar.push(".history");
        Self {
            root: PathBuf::from(sidecar),
            draft: None,
        }
    }

    /// The history folder.
    pub fn directory(&self) -> &Path {
        &self.root
    }

    /// The draft's key, for a draft's history.
    pub fn draft_key(&self) -> Option<&str> {
        self.draft.as_deref()
    }

    /// The file of a version (refused for an invalid id).
    fn path(&self, id: &str) -> Result<PathBuf, String> {
        if !valid_key(id) {
            return Err("保存点标识无效".into());
        }
        Ok(self.root.join(format!("{id}.{EXT}")))
    }

    /// Take the history's lock (made with the folder), held while the file lives.
    fn lock(&self) -> io::Result<File> {
        fs::create_dir_all(&self.root)?;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.root.join(".history.lock"))?;
        lock.lock()?;
        Ok(lock)
    }

    /// Read a version file's header, leaving the file at its project bytes.
    fn read_header(file: &mut File) -> Result<Entry, String> {
        let mut prefix = [0u8; 12];
        file.read_exact(&mut prefix).map_err(|e| e.to_string())?;
        if &prefix[..8] != MAGIC {
            return Err("文件不是 Atlas Forge 保存点".into());
        }
        let size = u32::from_le_bytes(prefix[8..].try_into().unwrap()) as usize;
        if size > MAX_HEADER {
            return Err("保存点元数据长度无效".into());
        }
        let mut buf = vec![0; size];
        file.read_exact(&mut buf).map_err(|e| e.to_string())?;
        serde_json::from_slice(&buf).map_err(|e| e.to_string())
    }

    /// Every version whose header reads, newest first (files whose name and
    /// header disagree are left out; the content is read only when opened).
    pub fn list(&self) -> Result<Vec<Entry>, String> {
        let listing = match fs::read_dir(&self.root) {
            Ok(listing) => listing,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.to_string()),
        };
        let mut entries = Vec::new();
        for item in listing {
            let file = item.map_err(|e| e.to_string())?.path();
            if file.extension().and_then(|s| s.to_str()) != Some(EXT) {
                continue;
            }
            let entry = File::open(&file)
                .ok()
                .and_then(|mut f| Self::read_header(&mut f).ok());
            if let Some(entry) = entry.filter(|entry| {
                file.file_stem().and_then(|s| s.to_str()) == Some(&entry.id) && valid_key(&entry.id)
            }) {
                entries.push(entry);
            }
        }
        entries.sort_by(|a, b| b.id.cmp(&a.id));
        Ok(entries)
    }

    /// Save `doc` as a new version; after an automatic one, automatic ones
    /// beyond `keep` are trimmed.
    pub fn capture(
        &self,
        doc: &Document,
        kind: Kind,
        title: &str,
        keep: usize,
    ) -> Result<Entry, String> {
        let (saved_at, id) = stamp();
        let entry = Entry {
            id,
            title: title.trim().to_owned(),
            saved_at,
            kind,
            board: doc.meta.name.clone(),
        };
        let payload = project::to_bytes(doc)?;
        self.put(&entry, &payload, keep)?;
        Ok(entry)
    }

    /// Save already encoded project bytes as a new automatic version.
    pub fn capture_encoded(&self, board: &str, payload: &[u8], keep: usize) -> Result<(), String> {
        let (saved_at, id) = stamp();
        self.put(
            &Entry {
                id,
                title: "自动保存".into(),
                saved_at,
                kind: Kind::Automatic,
                board: board.into(),
            },
            payload,
            keep,
        )
    }

    /// Write a version file atomically under the lock; after an automatic
    /// one, trim the automatic ones.
    fn put(&self, entry: &Entry, payload: &[u8], keep: usize) -> Result<(), String> {
        let header = serde_json::to_vec(entry).map_err(|e| e.to_string())?;
        if header.len() > MAX_HEADER {
            return Err("保存点名称过长".into());
        }
        let _lock = self.lock().map_err(|e| e.to_string())?;
        recovery::write_atomic_with(&self.path(&entry.id)?, |file| {
            file.write_all(MAGIC)?;
            file.write_all(&(header.len() as u32).to_le_bytes())?;
            file.write_all(&header)?;
            file.write_all(payload)
        }).map_err(|e| e.to_string())?;
        if entry.kind == Kind::Automatic {
            self.trim_locked(keep)?;
        }
        Ok(())
    }

    /// Delete automatic versions beyond the newest `keep` (the lock held).
    fn trim_locked(&self, keep: usize) -> Result<(), String> {
        for item in self
            .list()?
            .into_iter()
            .filter(|entry| entry.kind == Kind::Automatic)
            .skip(keep)
        {
            fs::remove_file(self.path(&item.id)?).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Delete automatic versions beyond the newest `keep`.
    pub fn trim(&self, keep: usize) -> Result<(), String> {
        if !self.root.exists() {
            return Ok(());
        }
        let _lock = self.lock().map_err(|e| e.to_string())?;
        self.trim_locked(keep)
    }

    /// Open a version as a document.
    pub fn load(&self, id: &str) -> Result<Document, String> {
        let path = self.path(id)?;
        let mut file = File::open(&path).map_err(|e| e.to_string())?;
        let entry = Self::read_header(&mut file)?;
        if entry.id != id {
            return Err("保存点标识与文件不一致".into());
        }
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        project::from_owned_bytes(bytes)
    }

    /// Delete a version.
    pub fn delete(&self, id: &str) -> Result<(), String> {
        let path = self.path(id)?;
        let _lock = self.lock().map_err(|e| e.to_string())?;
        fs::remove_file(path).map_err(|e| e.to_string())
    }

    /// Attach all draft versions to the first saved file. Move no records
    /// until the destination is complete so a failure is recoverable.
    pub fn copy_draft_to(&self, destination: &Self, keep: usize) -> Result<(), String> {
        if self.draft.is_none() || self.root == destination.root {
            return Ok(());
        }
        let entries = self.list()?;
        if entries.is_empty() {
            return Ok(());
        }
        let _lock = destination.lock().map_err(|e| e.to_string())?;
        for entry in entries {
            let out = destination.path(&entry.id)?;
            if out.exists() {
                continue;
            }
            let mut source = File::open(self.path(&entry.id)?).map_err(|e| e.to_string())?;
            recovery::write_atomic_with(&out, |file| io::copy(&mut source, file).map(|_| ()))
                .map_err(|e| e.to_string())?;
        }
        destination.trim_locked(keep)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limits_and_migration_preserve_named_versions_and_order() {
        let root = std::env::temp_dir().join(format!("atlas-version-test-{}", stamp().1));
        let draft = Store {
            root: root.join("draft"),
            draft: Some("1-2".into()),
        };
        let saved = Store::for_project(&root.join("世界.atlas"));
        let mut doc = Document::new("起稿", 9650.0);
        let manual = draft.capture(&doc, Kind::Manual, "第一条海岸", 2).unwrap();
        for i in 1..=4 {
            doc.meta.name = format!("修订 {i}");
            draft.capture(&doc, Kind::Automatic, "自动保存", 2).unwrap();
        }
        assert_eq!(
            draft
                .list()
                .unwrap()
                .iter()
                .map(|r| r.board.as_str())
                .collect::<Vec<_>>(),
            ["修订 4", "修订 3", "起稿"]
        );
        draft.copy_draft_to(&saved, 2).unwrap();
        let reopened = Store::for_project(&root.join("世界.atlas"));
        assert_eq!(reopened.load(&manual.id).unwrap().meta.name, "起稿");
        assert_eq!(reopened.list().unwrap().len(), 3);
        reopened.trim(1).unwrap();
        assert_eq!(reopened.list().unwrap().len(), 2);
        assert!(reopened.load("../x").is_err());
        reopened.delete(&manual.id).unwrap();
        assert!(reopened.load(&manual.id).is_err());
        let _ = fs::remove_dir_all(root);
    }
}
