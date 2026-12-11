//! Cubby core: watches input folders and reports files that arrive.

pub mod config;
pub mod duplicates;
pub mod error;
#[cfg(feature = "browser-history")]
pub mod history;
pub mod origin;
pub mod sorter;
pub mod suggest;
pub mod store;

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};

use notify::event::{CreateKind, ModifyKind, RenameMode};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

/// A file that has just arrived in a watched folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrival {
    pub path: PathBuf,
}

/// Partial-download extensions used by browsers. These files are renamed to
/// their final name when the download finishes, so we ignore them.
const TEMP_EXTENSIONS: &[&str] = &["crdownload", "part", "tmp", "download"];

pub fn is_temporary(path: &Path) -> bool {
    let hidden = path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with('.'));
    let temp_ext = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| TEMP_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()));
    hidden || temp_ext
}

/// Turns a raw filesystem event into the arrivals it represents.
///
/// A file "arrives" when it is created, or when something is renamed *to* its
/// name (how browsers finish a download: `a.pdf.crdownload` -> `a.pdf`).
pub fn arrivals(event: &Event) -> Vec<Arrival> {
    let relevant = matches!(
        event.kind,
        EventKind::Create(CreateKind::File | CreateKind::Any)
            | EventKind::Modify(ModifyKind::Name(RenameMode::To | RenameMode::Any))
    );
    if !relevant {
        return Vec::new();
    }
    event
        .paths
        .iter()
        .filter(|p| p.is_file() && !is_temporary(p))
        .map(|p| Arrival { path: p.clone() })
        .collect()
}

/// Starts watching `dir`. Keep the returned watcher alive: dropping it stops
/// the watching. Raw events (or errors) arrive on the receiver.
pub fn watch(dir: &Path) -> notify::Result<(RecommendedWatcher, Receiver<notify::Result<Event>>)> {
    let (tx, rx) = mpsc::channel();
    let mut watcher = notify::recommended_watcher(tx)?;
    watcher.watch(dir, RecursiveMode::NonRecursive)?;
    Ok((watcher, rx))
}

/// The folders Cubby watches by default.
pub fn default_input_dirs() -> Vec<PathBuf> {
    [dirs::download_dir(), dirs::desktop_dir()]
        .into_iter()
        .flatten()
        .filter(|p| p.is_dir())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temporary_files_are_detected() {
        assert!(is_temporary(Path::new("/d/a.pdf.crdownload")));
        assert!(is_temporary(Path::new("/d/a.PART")));
        assert!(is_temporary(Path::new("/d/.hidden")));
        assert!(!is_temporary(Path::new("/d/a.pdf")));
    }
}
