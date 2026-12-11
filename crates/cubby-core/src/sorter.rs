//! Moving files out of input folders, with a record so every move can be undone.
//!
//! Safety rule (see docs/VISION.md): we only move files that sit directly in
//! one of the input folders. Anything already inside the user's own folders
//! is never touched.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::origin::read_origin;
use crate::duplicates::find_identical;
use crate::store::{MoveKind, MoveRecord, Store};
use crate::suggest::{Candidate, Index, Suggestion};

/// After an Undo, leave the file alone for this long.
const UNDO_GRACE_SECS: i64 = 60;

/// Moves `file` into `dest_dir` and records the move. If a file with the same
/// name is already there, picks `name (1).ext`, `name (2).ext`... instead of
/// overwriting.
pub fn move_file(store: &Store, file: &Path, dest_dir: &Path, input_dirs: &[PathBuf]) -> Result<MoveRecord> {
    let parent = file.parent().unwrap_or(Path::new(""));
    if !input_dirs.iter().any(|d| d == parent) {
        return Err(Error::NotInInputFolder(file.to_path_buf()));
    }
    if !dest_dir.is_dir() {
        return Err(Error::DestNotADir(dest_dir.to_path_buf()));
    }
    let target = free_name(dest_dir, file);
    move_path(file, &target)?;
    let id = store.record_move(file, &target)?;
    Ok(MoveRecord { id, kind: MoveKind::Moved, from: file.to_path_buf(), to: target })
}

/// Moves `file` and learns the rule "this origin goes to this folder".
/// Returns the move and the host the rule was learned for (None if the
/// browser left no origin, in which case nothing can be learned).
pub fn move_and_learn(
    store: &Store,
    file: &Path,
    dest_dir: &Path,
    input_dirs: &[PathBuf],
) -> Result<(MoveRecord, Option<String>)> {
    let host = read_origin(file).host(); // read before the move
    let record = move_file(store, file, dest_dir, input_dirs)?;
    if let Some(h) = &host {
        store.learn_rule(h, dest_dir)?;
    }
    Ok((record, host))
}

/// If a rule matches this file's origin, moves it there. Returns `None` when
/// the file should wait in "To sort" (unknown origin, no rule, or the rule's
/// folder no longer exists).
pub fn apply_rules(store: &Store, file: &Path, input_dirs: &[PathBuf]) -> Result<Option<MoveRecord>> {
    if store.recently_undone(file, UNDO_GRACE_SECS)? {
        return Ok(None);
    }
    let Some(host) = read_origin(file).host() else { return Ok(None) };
    let Some(rule) = store.rule_for(&host)? else { return Ok(None) };
    if !rule.dest_dir.is_dir() {
        return Ok(None);
    }
    move_file(store, file, &rule.dest_dir, input_dirs).map(Some)
}

/// What Cubby decided to do with a file that arrived.
#[derive(Debug)]
pub enum Decision {
    /// Moved on its own (a learned origin rule, or a clear name match).
    Moved { record: MoveRecord, why: Why },
    /// An identical file already lives in the destination, so the new one
    /// went to the trash instead of making a duplicate.
    Duplicate { record: MoveRecord, kept: PathBuf },
    /// Not sure: the file waits, with the most likely folders.
    NeedsSorting { candidates: Vec<Candidate> },
    /// Left alone on purpose (just undone by the user).
    Left,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Why {
    /// A rule learned from where the download came from.
    Origin(String),
    /// Similar file names already live in the destination.
    SimilarNames,
    /// The name alone was not enough, but the page the file was downloaded
    /// from points to the destination (browser history, opt-in).
    DownloadPage,
}

/// What Cubby would do with a file, decided without touching anything.
#[derive(Debug, Clone, PartialEq)]
pub enum Plan {
    Move { dest: PathBuf, why: Why },
    /// An identical file already lives in the destination.
    TrashDuplicate { kept: PathBuf },
    Wait { candidates: Vec<Candidate> },
    /// Just undone by the user: leave it alone.
    Leave,
}

/// Decides what to do with `file`: origin rule first, then a confident name
/// match. Does not move anything (this is what `cubby sort --dry-run` shows).
pub fn plan(store: &Store, index: &Index, file: &Path) -> Result<Plan> {
    plan_with(store, index, file, &HashSet::new())
}

/// Like [`plan`], with extra clue words about where the file came from.
pub fn plan_with(store: &Store, index: &Index, file: &Path, extra: &HashSet<String>) -> Result<Plan> {
    if store.recently_undone(file, UNDO_GRACE_SECS)? {
        return Ok(Plan::Leave);
    }
    if let Some(host) = read_origin(file).host() {
        if let Some(rule) = store.rule_for(&host)? {
            if rule.dest_dir.is_dir() {
                return with_duplicate_check(file, rule.dest_dir, Why::Origin(host));
            }
        }
    }
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    match index.suggest_with(&name, extra) {
        Suggestion::Confident(c) => {
            let by_name = matches!(index.suggest(&name), Suggestion::Confident(_));
            let why = if by_name { Why::SimilarNames } else { Why::DownloadPage };
            with_duplicate_check(file, c.dir, why)
        }
        Suggestion::Unsure(candidates) => Ok(Plan::Wait { candidates }),
        Suggestion::NoIdea => Ok(Plan::Wait { candidates: Vec::new() }),
    }
}

/// An identical file already in `dest` means the new one is a duplicate:
/// it goes to the trash instead of becoming `name (1).ext`.
fn with_duplicate_check(file: &Path, dest: PathBuf, why: Why) -> Result<Plan> {
    Ok(match find_identical(file, &dest)? {
        Some(kept) => Plan::TrashDuplicate { kept },
        None => Plan::Move { dest, why },
    })
}

/// Carries out a plan.
pub fn execute(store: &Store, plan: Plan, file: &Path, input_dirs: &[PathBuf]) -> Result<Decision> {
    match plan {
        Plan::Leave => Ok(Decision::Left),
        Plan::Wait { candidates } => Ok(Decision::NeedsSorting { candidates }),
        Plan::Move { dest, why } => {
            let record = move_file(store, file, &dest, input_dirs)?;
            Ok(Decision::Moved { record, why })
        }
        Plan::TrashDuplicate { kept } => {
            let parent = file.parent().unwrap_or(Path::new(""));
            if !input_dirs.iter().any(|d| d == parent) {
                return Err(Error::NotInInputFolder(file.to_path_buf()));
            }
            trash::delete(file)?;
            let id = store.record_trashed(file, &kept)?;
            let record = MoveRecord { id, kind: MoveKind::Trashed, from: file.to_path_buf(), to: kept.clone() };
            Ok(Decision::Duplicate { record, kept })
        }
    }
}

/// For people who turned `auto_move` off: nothing moves by itself, what
/// Cubby would have done becomes a suggestion instead.
pub fn hold_for_confirmation(plan: Plan) -> Plan {
    match plan {
        Plan::Move { dest, .. } => Plan::Wait { candidates: vec![Candidate { dir: dest, score: 0.0 }] },
        Plan::TrashDuplicate { .. } => Plan::Wait { candidates: Vec::new() },
        other => other,
    }
}

/// Decides and acts on a file that just arrived.
pub fn sort_arrival(store: &Store, index: &Index, file: &Path, input_dirs: &[PathBuf]) -> Result<Decision> {
    let p = plan(store, index, file)?;
    execute(store, p, file, input_dirs)
}

/// Puts the most recent move back where it came from.
pub fn undo_last(store: &Store) -> Result<MoveRecord> {
    let record = store.last_undoable()?.ok_or(Error::NothingToUndo)?;
    undo_record(store, record)
}

/// Undoes one specific move (used by the notification's Undo button).
pub fn undo_move(store: &Store, id: i64) -> Result<MoveRecord> {
    let record = store.undoable(id)?.ok_or(Error::NothingToUndo)?;
    undo_record(store, record)
}

fn undo_record(store: &Store, record: MoveRecord) -> Result<MoveRecord> {
    if record.kind == MoveKind::Trashed {
        return undo_trash(store, record);
    }
    if !record.to.exists() {
        return Err(Error::UndoSourceMissing(record.to));
    }
    if record.from.exists() {
        return Err(Error::UndoTargetTaken(record.from));
    }
    move_path(&record.to, &record.from)?;
    store.mark_undone(record.id)?;
    Ok(record)
}

/// Renames `from` to `to`. Across filesystems `rename` is not possible, so we
/// copy, check the size, and only then remove the original: a failure in the
/// middle never loses the file.
fn move_path(from: &Path, to: &Path) -> Result<()> {
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::CrossesDevices => {
            let expected = fs::metadata(from)?.len();
            let copied = fs::copy(from, to)?;
            if copied != expected {
                let _ = fs::remove_file(to);
                return Err(std::io::Error::other("copy was incomplete").into());
            }
            copy_user_xattrs(from, to);
            fs::remove_file(from)?;
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

/// `fs::copy` drops extended attributes, and the origin URL lives in one.
/// Best effort: a failure here must not block the move.
fn copy_user_xattrs(from: &Path, to: &Path) {
    let Ok(names) = xattr::list(from) else { return };
    for name in names {
        if !name.to_string_lossy().starts_with("user.") {
            continue;
        }
        if let Ok(Some(value)) = xattr::get(from, &name) {
            let _ = xattr::set(to, &name, &value);
        }
    }
}

/// Takes a file back out of the trash.
fn undo_trash(store: &Store, record: MoveRecord) -> Result<MoveRecord> {
    if record.from.exists() {
        return Err(Error::UndoTargetTaken(record.from));
    }
    let item = trash::os_limited::list()?
        .into_iter()
        .filter(|i| i.original_path() == record.from)
        .max_by_key(|i| i.time_deleted)
        .ok_or_else(|| Error::NotInTrash(record.from.clone()))?;
    trash::os_limited::restore_all([item])?;
    store.mark_undone(record.id)?;
    Ok(record)
}

fn free_name(dir: &Path, file: &Path) -> PathBuf {
    let name = file.file_name().unwrap_or_default();
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = file.extension().and_then(|e| e.to_str());
    (1..)
        .map(|n| match ext {
            Some(e) => dir.join(format!("{stem} ({n}).{e}")),
            None => dir.join(format!("{stem} ({n})")),
        })
        .find(|p| !p.exists())
        .expect("infinite iterator")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Env {
        _tmp: tempfile::TempDir,
        downloads: PathBuf,
        logic: PathBuf,
        store: Store,
    }

    fn env() -> Env {
        let tmp = tempfile::tempdir().unwrap();
        let downloads = tmp.path().join("Downloads");
        let logic = tmp.path().join("Docs/Logic");
        fs::create_dir_all(&downloads).unwrap();
        fs::create_dir_all(&logic).unwrap();
        Env { _tmp: tmp, downloads, logic, store: Store::open_in_memory().unwrap() }
    }

    #[test]
    fn move_then_undo() {
        let e = env();
        let f = e.downloads.join("a.pdf");
        fs::write(&f, b"x").unwrap();
        let inputs = [e.downloads.clone()];

        let rec = move_file(&e.store, &f, &e.logic, &inputs).unwrap();
        assert!(!f.exists() && rec.to.exists());

        undo_last(&e.store).unwrap();
        assert!(e.store.recently_undone(&f, 60).unwrap());
        assert!(f.exists() && !rec.to.exists());
        assert!(matches!(undo_last(&e.store), Err(Error::NothingToUndo)));
    }

    #[test]
    fn undo_a_specific_move_not_just_the_last() {
        let e = env();
        let inputs = [e.downloads.clone()];
        let (a, b) = (e.downloads.join("a.pdf"), e.downloads.join("b.pdf"));
        fs::write(&a, b"a").unwrap();
        fs::write(&b, b"b").unwrap();
        let first = move_file(&e.store, &a, &e.logic, &inputs).unwrap();
        let second = move_file(&e.store, &b, &e.logic, &inputs).unwrap();

        undo_move(&e.store, first.id).unwrap();
        assert!(a.exists() && second.to.exists());
        assert!(matches!(undo_move(&e.store, first.id), Err(Error::NothingToUndo)));
    }

    #[test]
    fn similar_names_move_a_file_and_generic_ones_wait() {
        let e = env();
        let inputs = [e.downloads.clone()];
        for n in ["logica tema1.pdf", "logica tema2.pdf", "ejercicios logica.pdf"] {
            fs::write(e.logic.join(n), n.as_bytes()).unwrap();
        }
        let other = e._tmp.path().join("Docs/SO");
        fs::create_dir_all(&other).unwrap();
        for n in ["so tema1.pdf", "so practica.pdf", "so examen.pdf"] {
            fs::write(other.join(n), n.as_bytes()).unwrap();
        }
        let index = Index::build(&[e._tmp.path().join("Docs")], &inputs);

        let f = e.downloads.join("Trabajo Logica.pdf");
        fs::write(&f, b"new content").unwrap();
        match sort_arrival(&e.store, &index, &f, &inputs).unwrap() {
            Decision::Moved { record, why } => {
                assert_eq!(why, Why::SimilarNames);
                assert_eq!(record.to, e.logic.join("Trabajo Logica.pdf"));
            }
            other => panic!("expected a move, got {other:?}"),
        }

        let g = e.downloads.join("cosa.pdf");
        fs::write(&g, b"x").unwrap();
        assert!(matches!(sort_arrival(&e.store, &index, &g, &inputs).unwrap(), Decision::NeedsSorting { .. }));
        assert!(g.exists());
    }

    #[test]
    fn identical_file_in_destination_is_not_duplicated() {
        let e = env();
        let inputs = [e.downloads.clone()];
        for n in ["logica tema1.pdf", "logica tema2.pdf", "ejercicios logica.pdf"] {
            fs::write(e.logic.join(n), n.as_bytes()).unwrap();
        }
        let index = Index::build(&[e._tmp.path().join("Docs")], &inputs);

        // Same name and same content as a file already in Logica.
        let copy = e.downloads.join("logica tema1 (1).pdf");
        fs::write(&copy, b"logica tema1.pdf").unwrap();
        match sort_arrival(&e.store, &index, &copy, &inputs).unwrap() {
            Decision::Duplicate { record, kept } => {
                assert_eq!(kept, e.logic.join("logica tema1.pdf"));
                assert_eq!(record.kind, MoveKind::Trashed);
            }
            other => panic!("expected a duplicate, got {other:?}"),
        }
        assert!(!copy.exists(), "the copy should have left Downloads");
        assert!(!e.logic.join("logica tema1 (1).pdf").exists(), "no duplicate in the destination");
        assert_eq!(fs::read_dir(&e.logic).unwrap().count(), 3);
    }

    #[test]
    fn never_moves_files_outside_input_folders() {
        let e = env();
        let inside = e.logic.join("keep.pdf");
        fs::write(&inside, b"x").unwrap();
        let err = move_file(&e.store, &inside, &e.downloads, std::slice::from_ref(&e.downloads)).unwrap_err();
        assert!(matches!(err, Error::NotInInputFolder(_)));
        assert!(inside.exists());
    }

    #[test]
    fn never_overwrites() {
        let e = env();
        fs::write(e.logic.join("a.pdf"), b"old").unwrap();
        let f = e.downloads.join("a.pdf");
        fs::write(&f, b"new").unwrap();
        let rec = move_file(&e.store, &f, &e.logic, std::slice::from_ref(&e.downloads)).unwrap();
        assert_eq!(rec.to, e.logic.join("a (1).pdf"));
        assert_eq!(fs::read(e.logic.join("a.pdf")).unwrap(), b"old");
    }

    #[test]
    fn learns_from_a_move_and_applies_next_time() {
        let e = env();
        let inputs = [e.downloads.clone()];
        let first = e.downloads.join("t1.pdf");
        fs::write(&first, b"1").unwrap();
        // Skip where the filesystem has no user xattrs.
        if xattr::set(&first, "user.xdg.referrer.url", b"https://campus.uni.es/logica").is_err() {
            return;
        }
        let (_, host) = move_and_learn(&e.store, &first, &e.logic, &inputs).unwrap();
        assert_eq!(host.as_deref(), Some("campus.uni.es"));

        let second = e.downloads.join("t2.pdf");
        fs::write(&second, b"2").unwrap();
        xattr::set(&second, "user.xdg.referrer.url", b"https://campus.uni.es/otra").unwrap();
        let moved = apply_rules(&e.store, &second, &inputs).unwrap().unwrap();
        assert_eq!(moved.to, e.logic.join("t2.pdf"));

        let unknown = e.downloads.join("t3.pdf");
        fs::write(&unknown, b"3").unwrap();
        assert!(apply_rules(&e.store, &unknown, &inputs).unwrap().is_none());
    }
}
