//! Where a library keeps its metadata.
//!
//! A library is its asset files plus metadata: the library database, the
//! migration journal, snapshots, backups and in-progress journals. By default
//! the metadata sits inside the library, in `<root>/_library_config`, so a
//! library folder is self-contained (the desktop app relies on that: a library
//! can be moved or copied as one folder).
//!
//! A host can keep the metadata somewhere else instead (the server does by
//! default, so metadata can live on fast, backed-up storage while the asset
//! files live on a big disk): call [`use_external_config`] for the library root
//! before using it. Everything that reads or writes metadata asks this module
//! for the path; nothing else spells `_library_config`.
//!
//! With external metadata, two things stay with the asset files because they
//! are about the files, not the metadata:
//! - the storage lock (`<root>/.toybox-storage.lock`), so two processes using
//!   the same library folder always see each other;
//! - asset files a storage migration sets aside, archived under
//!   `<root>/_library_archive/` (moving them is a rename on the same disk).

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::RwLock,
};

/// The metadata folder inside a library that keeps its metadata in place.
pub const IN_LIBRARY_DIR: &str = "_library_config";
/// Where a library with external metadata archives set-aside asset files.
pub const ARCHIVE_DIR: &str = "_library_archive";

static EXTERNAL: RwLock<Option<HashMap<PathBuf, PathBuf>>> = RwLock::new(None);

/// The spellings of `root` a caller may use: as given (made absolute, `.`
/// dropped) and fully resolved (some code works on the canonical root).
fn keys(root: &Path) -> Vec<PathBuf> {
    let lexical: PathBuf = std::path::absolute(root)
        .unwrap_or_else(|_| root.to_path_buf())
        .components()
        .filter(|part| !matches!(part, std::path::Component::CurDir))
        .collect();
    let mut keys = vec![lexical];
    if let Ok(canonical) = root.canonicalize() {
        if !keys.contains(&canonical) {
            keys.push(canonical);
        }
    }
    keys
}

/// Keep the metadata of the library at `root` in `dir` instead of inside it,
/// for the rest of this process. Register after `root` exists, so every
/// spelling of it is known.
pub fn use_external_config(root: &Path, dir: &Path) {
    let mut map = EXTERNAL.write().unwrap_or_else(|poisoned| poisoned.into_inner());
    let map = map.get_or_insert_with(HashMap::new);
    for key in keys(root) {
        map.insert(key, dir.to_path_buf());
    }
}

/// The external metadata folder registered for `root`, if any.
pub fn external_config(root: impl AsRef<Path>) -> Option<PathBuf> {
    let map = EXTERNAL.read().unwrap_or_else(|poisoned| poisoned.into_inner());
    let map = map.as_ref().filter(|map| !map.is_empty())?;
    keys(root.as_ref()).into_iter().find_map(|key| map.get(&key).cloned())
}

/// The folder holding the library's metadata.
pub fn config_dir(root: impl AsRef<Path>) -> PathBuf {
    let root = root.as_ref();
    external_config(root).unwrap_or_else(|| root.join(IN_LIBRARY_DIR))
}

/// A file or folder in the metadata folder, by its path relative to it
/// (`"migrations.json"`, `"migration-backups"`, ...).
pub fn config_path(root: impl AsRef<Path>, rel: &str) -> PathBuf {
    let mut path = config_dir(root);
    for part in rel.split('/').filter(|part| !part.is_empty()) {
        path.push(part);
    }
    path
}

/// The library database.
pub fn library_db(root: impl AsRef<Path>) -> PathBuf {
    config_path(root, "library.db")
}

/// The manifest of a library not yet migrated to the database.
pub fn seed(root: impl AsRef<Path>) -> PathBuf {
    config_path(root, "catalog.json")
}

/// The schema migration journal.
pub fn migrations_journal(root: impl AsRef<Path>) -> PathBuf {
    config_path(root, "migrations.json")
}

/// Backups taken by migrations.
pub fn migration_backups(root: impl AsRef<Path>) -> PathBuf {
    config_path(root, "migration-backups")
}

/// The lock that keeps two processes from changing the library's storage at once.
pub fn storage_lock(root: impl AsRef<Path>) -> PathBuf {
    let root = root.as_ref();
    if external_config(root).is_some() {
        root.join(".toybox-storage.lock")
    } else {
        config_path(root, "storage.lock")
    }
}

/// Where a storage migration stamped `stamp` archives asset files it sets
/// aside, relative to the library root (it is recorded in the journal that way).
pub fn storage_archive_rel(root: impl AsRef<Path>, stamp: &str) -> String {
    if external_config(root.as_ref()).is_some() {
        format!("{ARCHIVE_DIR}/storage-{stamp}/unindexed")
    } else {
        format!("{IN_LIBRARY_DIR}/migration-backups/storage-{stamp}/unindexed")
    }
}

/// Whether `rel` (relative to the library root) is a place a storage migration
/// may archive into: an `unindexed` folder of one storage migration, in either layout.
pub fn is_storage_archive_rel(rel: &str) -> bool {
    let Some(rest) = rel
        .strip_prefix(&format!("{IN_LIBRARY_DIR}/migration-backups/storage-"))
        .or_else(|| rel.strip_prefix(&format!("{ARCHIVE_DIR}/storage-")))
    else {
        return false;
    };
    matches!(rest.split_once('/'), Some((stamp, "unindexed")) if !stamp.is_empty() && !stamp.contains(".."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_library_by_default() {
        let root = std::env::temp_dir().join("toybox-layout-default");
        assert_eq!(config_dir(&root), root.join("_library_config"));
        assert_eq!(library_db(&root), root.join("_library_config").join("library.db"));
        assert_eq!(storage_lock(&root), root.join("_library_config").join("storage.lock"));
        assert_eq!(storage_archive_rel(&root, "1"), "_library_config/migration-backups/storage-1/unindexed");
    }

    #[test]
    fn external_when_registered() {
        let base = std::env::temp_dir().join("toybox-layout-external");
        let root = base.join("library");
        std::fs::create_dir_all(&root).unwrap();
        let config = base.join("config");
        use_external_config(&root, &config);
        assert_eq!(config_dir(&root), config);
        assert_eq!(library_db(root.join(".")), config.join("library.db"), "the same folder spelled differently");
        assert_eq!(storage_lock(&root), root.join(".toybox-storage.lock"));
        assert_eq!(storage_archive_rel(&root, "7"), "_library_archive/storage-7/unindexed");
        std::fs::remove_dir_all(&base).ok();
    }

    /// Every metadata path goes through this module, so an external metadata
    /// folder is honoured everywhere. Fails on code (not comments or tests) in
    /// the crates that spells the in-library folder or its old constants.
    #[test]
    fn nothing_else_spells_the_metadata_folder() {
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let mut offenders = Vec::new();
        let mut stack: Vec<PathBuf> = ["toybox-core", "toybox-server", "toybox-cli", "toybox-host", "toybox-remote", "toybox-script"]
            .iter()
            .map(|name| crates.join(name).join("src"))
            .collect();
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().into_owned();
                if path.is_dir() {
                    stack.push(path);
                    continue;
                }
                if !name.ends_with(".rs") || name.ends_with("tests.rs") || name == "layout.rs" || name == "config.rs" {
                    continue;
                }
                let text = std::fs::read_to_string(&path).unwrap();
                // Code ends where an inline test module starts.
                let lines: Vec<&str> = text.lines().collect();
                let end = (0..lines.len())
                    .find(|&i| lines[i].trim() == "#[cfg(test)]" && lines.get(i + 1).is_some_and(|next| next.trim_start().starts_with("mod ") && next.trim_end().ends_with('{')))
                    .unwrap_or(lines.len());
                let code = lines[..end].join("
");
                for (number, line) in code.lines().enumerate() {
                    let trimmed = line.trim();
                    if trimmed.starts_with("//") || trimmed.starts_with("const PENDING") {
                        continue;
                    }
                    if ["\"_library_config", "LIBRARY_DB_REL", "SEED_REL"].iter().any(|needle| line.contains(needle)) {
                        offenders.push(format!("{}:{}: {trimmed}", path.display(), number + 1));
                    }
                }
            }
        }
        assert!(offenders.is_empty(), "use infra::layout for metadata paths:
{}", offenders.join("
"));
    }

    #[test]
    fn archive_paths() {
        assert!(is_storage_archive_rel("_library_config/migration-backups/storage-1/unindexed"));
        assert!(is_storage_archive_rel("_library_archive/storage-1/unindexed"));
        for bad in ["_library_archive/storage-/unindexed", "_library_archive/storage-1/other", "library/x", "_library_archive/storage-../unindexed", "_library_archive/storage-1/unindexed/x"] {
            assert!(!is_storage_archive_rel(bad), "{bad}");
        }
    }
}
