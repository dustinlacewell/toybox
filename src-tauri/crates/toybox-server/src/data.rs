//! The data directory: everything the server keeps, in one folder you can back
//! up by copying.
//!
//! ```text
//! <data>/
//!   server.json      name and tokens (hashes only)
//!   library/         the library's asset files
//!   library-config/  the library's metadata: database, migration journal,
//!                    snapshots, backups (see `toybox_core::infra::layout`)
//!   cache/           catalog cache and shared thumbnails (rebuildable)
//!   uploads/         staging area for imports in progress (temporary)
//! ```
//!
//! The metadata is kept apart from the asset files so the two can live on
//! different storage (say, metadata on a fast, backed-up drive and the files on
//! a big one): mount `library/` from anywhere. `--library-config` moves the
//! metadata folder itself. A data folder from before this layout, with the
//! metadata inside the library (`library/_library_config`), is moved over the
//! first time the server opens it; see [`DataDir::prepare_library`].

use std::path::{Path, PathBuf};

use toybox_core::infra::layout;
use toybox_core::infra::registry::{LibraryHandle, LibraryKind};

use crate::config::{ConfigError, Role, ServerConfig, TokenRecord};

/// Written into the metadata folder when it is moved out of the library, so an
/// interrupted move is recognised and finished instead of being refused.
const MOVED_MARKER: &str = "moved-from-library.txt";

#[derive(Debug, Clone)]
pub struct DataDir {
    pub root: PathBuf,
    library_config: Option<PathBuf>,
}

impl DataDir {
    pub fn new(root: impl Into<PathBuf>) -> DataDir {
        DataDir { root: root.into(), library_config: None }
    }
    /// Keep the library's metadata in `dir` instead of `<data>/library-config`.
    pub fn with_library_config(mut self, dir: Option<PathBuf>) -> DataDir {
        self.library_config = dir;
        self
    }
    /// The folder holding the library's metadata.
    pub fn library_config(&self) -> PathBuf {
        self.library_config.clone().unwrap_or_else(|| self.root.join("library-config"))
    }
    /// Where the metadata sat before this layout: inside the library.
    fn in_library_config(&self) -> PathBuf {
        self.library().join(layout::IN_LIBRARY_DIR)
    }
    pub fn server_json(&self) -> PathBuf {
        self.root.join("server.json")
    }
    pub fn library(&self) -> PathBuf {
        self.root.join("library")
    }
    pub fn cache(&self) -> PathBuf {
        self.root.join("cache")
    }
    pub fn uploads(&self) -> PathBuf {
        self.root.join("uploads")
    }
    pub fn is_initialised(&self) -> bool {
        self.server_json().is_file()
    }

    /// Whether the metadata still sits inside the library and has not been moved
    /// out yet (a data folder from before this layout that has not been opened
    /// by [`DataDir::prepare_library`]). Such a library is used as it is.
    pub fn metadata_in_library(&self) -> bool {
        has_entries(&self.in_library_config()) && !has_entries(&self.library_config())
    }

    /// Tell the core library code where the metadata is. Called by [`DataDir::handle`].
    fn register(&self) {
        if self.metadata_in_library() {
            return;
        }
        let library = self.library();
        let _ = std::fs::create_dir_all(&library);
        layout::use_external_config(&library, &self.library_config());
    }

    /// Get the library ready to open: move metadata found inside the library to
    /// the metadata folder (once; returns a line saying so), then register the
    /// layout. Refuses when both places hold metadata, rather than guess which
    /// one is current. Call before opening the library for real.
    pub fn prepare_library(&self) -> Result<Option<String>, String> {
        let old = self.in_library_config();
        let new = self.library_config();
        let mut moved = None;
        if has_entries(&old) {
            if has_entries(&new) && !new.join(MOVED_MARKER).is_file() {
                return Err(format!(
                    "The library's metadata is in two places: {} and {}. Keep the one that is current \
                     (normally {}), move the other one away, and start again.",
                    old.display(),
                    new.display(),
                    new.display()
                ));
            }
            if !has_entries(&new) {
                move_metadata(&old, &new)?;
            }
            // Keep the old copy until a person deletes it; never in the way again.
            let aside = old.with_file_name(format!("{}.moved-{}", layout::IN_LIBRARY_DIR, unix_seconds()));
            std::fs::rename(&old, &aside).map_err(|e| format!("Moved the library metadata to {}, but could not rename {}: {e}", new.display(), old.display()))?;
            moved = Some(format!(
                "Moved the library metadata from {} to {}. The old copy is kept as {}; delete it once the server works.",
                old.display(),
                new.display(),
                aside.display()
            ));
        }
        self.register();
        Ok(moved)
    }

    /// The core handle for the served library: the library folder, a catalog
    /// cache and a thumbnail folder under `cache/`.
    pub fn handle(&self) -> LibraryHandle {
        self.register();
        let cache = self.cache();
        LibraryHandle {
            id: "server".to_string(),
            kind: LibraryKind::Local,
            root: self.library(),
            cache_path: cache.join("catalog.json"),
            thumbs_dir: cache.join("thumbs"),
            remote: None,
        }
    }
}

pub struct InitOutcome {
    pub record: TokenRecord,
    pub secret: String,
    pub library_was_empty: bool,
}

/// Set up a data directory: scaffold (or adopt) the library, create the
/// folders, write `server.json` with one admin token. Refuses to run twice.
pub fn init(data: &DataDir, name: &str) -> Result<InitOutcome, String> {
    if data.is_initialised() {
        return Err(format!(
            "{} is already set up. Use 'toybox-server token add' to create more tokens.",
            data.root.display()
        ));
    }
    std::fs::create_dir_all(&data.root).map_err(|e| format!("Could not create {}: {e}", data.root.display()))?;
    for dir in [data.cache(), data.uploads(), data.library()] {
        std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    }
    data.prepare_library()?;
    let library = data.library();
    let had_library = toybox_core::infra::library::validate(&library).is_ok();
    toybox_core::infra::library::ensure_library_folder(&library).map_err(|e| e.to_string())?;
    let mut config = ServerConfig::new(name);
    let (record, secret) = config.add_token("admin", Role::Admin).map_err(|e: ConfigError| e.to_string())?;
    // Index the library now so the first start is quick and a broken library is reported here.
    let handle = data.handle();
    let catalog = toybox_core::ops::scan::scan_library_catalog(&handle).map_err(|e| e.to_string())?;
    config.save(&data.server_json()).map_err(|e| e.to_string())?;
    Ok(InitOutcome { record, secret, library_was_empty: !had_library || catalog.assets.is_empty() })
}

fn has_entries(dir: &Path) -> bool {
    std::fs::read_dir(dir).map(|mut entries| entries.next().is_some()).unwrap_or(false)
}

fn unix_seconds() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Copy the metadata folder `from` to `to` (which may be on another drive),
/// check every file arrived intact, then put it in place in one rename. An
/// interruption leaves `from` untouched and at most a `.moving` folder beside
/// `to`, which the next attempt starts over. The storage lock stays behind: it
/// belongs to the library folder in the new layout.
fn move_metadata(from: &Path, to: &Path) -> Result<(), String> {
    let name = to.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "library-config".into());
    let staging = to.with_file_name(format!("{name}.moving"));
    if staging.exists() {
        std::fs::remove_dir_all(&staging).map_err(|e| format!("Could not clear the unfinished move in {}: {e}", staging.display()))?;
    }
    copy_tree(from, &staging, true)?;
    verify_tree(from, &staging)?;
    std::fs::write(staging.join(MOVED_MARKER), format!("Moved here from {}\n", from.display()))
        .map_err(|e| format!("Could not write {}: {e}", staging.join(MOVED_MARKER).display()))?;
    if to.exists() {
        // Only an empty folder gets here (has_entries was false): make way.
        std::fs::remove_dir(to).map_err(|e| format!("Could not replace the empty folder {}: {e}", to.display()))?;
    }
    std::fs::rename(&staging, to).map_err(|e| format!("Could not put the library metadata in place at {}: {e}", to.display()))
}

fn copy_tree(from: &Path, to: &Path, top: bool) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("Could not create {}: {e}", to.display()))?;
    let entries = std::fs::read_dir(from).map_err(|e| format!("Could not read {}: {e}", from.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Could not read {}: {e}", from.display()))?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if top && entry.file_name() == "storage.lock" {
            continue;
        }
        let kind = entry.file_type().map_err(|e| format!("Could not read {}: {e}", source.display()))?;
        if kind.is_dir() {
            copy_tree(&source, &target, false)?;
        } else if kind.is_file() {
            std::fs::copy(&source, &target).map_err(|e| format!("Could not copy {} to {}: {e}", source.display(), target.display()))?;
            std::fs::OpenOptions::new().write(true).open(&target).and_then(|f| f.sync_all()).map_err(|e| format!("Could not save {}: {e}", target.display()))?;
        }
    }
    Ok(())
}

/// Every file under `from` (but the storage lock) has a byte-identical twin under `to`.
fn verify_tree(from: &Path, to: &Path) -> Result<(), String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                walk(base, &entry.path(), out)?;
            } else if kind.is_file() {
                out.push(entry.path().strip_prefix(base).unwrap_or(&entry.path()).to_path_buf());
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(from, from, &mut files).map_err(|e| format!("Could not read {}: {e}", from.display()))?;
    for rel in files.iter().filter(|rel| rel.as_os_str() != "storage.lock") {
        let (a, b) = (from.join(rel), to.join(rel));
        let same = match (std::fs::read(&a), std::fs::read(&b)) {
            (Ok(x), Ok(y)) => x == y,
            _ => false,
        };
        if !same {
            return Err(format!("The copy of {} in {} does not match; nothing was moved.", a.display(), to.display()));
        }
    }
    Ok(())
}

pub fn display_path(path: &Path) -> String {
    path.display().to_string()
}
