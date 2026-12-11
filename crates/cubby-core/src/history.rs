//! Optional: understand where a download came from using the browser's own
//! download history (Chrome, Chromium, Brave, Vivaldi).
//!
//! Strictly read-only and local. The history file is copied to a temporary
//! file (browsers lock it while running), one row is read, the copy is
//! deleted. Nothing from the history is stored or sent anywhere. All that
//! comes out are the *words of the title of the page* the file was downloaded
//! from ("Software Engineering I - Campus Virtual"), used as extra clues.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension};

use crate::suggest::words;

/// Config folders of Chromium-based browsers, relative to `~/.config`.
const BROWSERS: &[&str] = &[
    "google-chrome",
    "google-chrome-beta",
    "chromium",
    "BraveSoftware/Brave-Browser",
    "vivaldi",
    "microsoft-edge",
];

/// Every `History` database of every installed browser profile.
pub fn history_files() -> Vec<PathBuf> {
    let Some(config) = dirs::config_dir() else { return Vec::new() };
    let mut found = Vec::new();
    for browser in BROWSERS {
        let Ok(entries) = std::fs::read_dir(config.join(browser)) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let history = entry.path().join("History");
            if (name == "Default" || name.starts_with("Profile ")) && history.is_file() {
                found.push(history);
            }
        }
    }
    found
}

/// Words from the title of the page `file` was downloaded from, if any
/// installed browser remembers that download. Empty when unknown.
///
/// The browser writes a download to its history a moment after it starts, so
/// this retries briefly before giving up.
pub fn page_clues(file: &Path) -> HashSet<String> {
    let files = history_files();
    for attempt in 0..3 {
        let titles: Vec<String> = files.iter().filter_map(|db| titles_in(db, file)).flatten().collect();
        if !titles.is_empty() {
            return titles.iter().flat_map(|t| words(t)).collect();
        }
        if attempt < 2 {
            std::thread::sleep(std::time::Duration::from_millis(800));
        }
    }
    HashSet::new()
}

/// Titles of the pages (the tab it was clicked in, and its referrer) behind
/// the latest download saved at `file`, according to one history database.
pub fn titles_in(history: &Path, file: &Path) -> Option<Vec<String>> {
    let copy = copy_to_temp(history)?;
    let result = read_titles(&copy, file);
    let _ = std::fs::remove_file(&copy);
    result
}

fn copy_to_temp(history: &Path) -> Option<PathBuf> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.subsec_nanos();
    let copy = std::env::temp_dir().join(format!("cubby-history-{}-{nanos}.db", std::process::id()));
    std::fs::copy(history, &copy).ok()?;
    Some(copy)
}

fn read_titles(db: &Path, file: &Path) -> Option<Vec<String>> {
    let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    let (tab_url, referrer): (String, String) = conn
        .query_row(
            "SELECT tab_url, referrer FROM downloads WHERE target_path = ?1 ORDER BY start_time DESC LIMIT 1",
            [file.to_string_lossy()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()??;
    let mut titles = Vec::new();
    for url in [tab_url, referrer] {
        if url.is_empty() {
            continue;
        }
        let title: Option<String> = conn
            .query_row("SELECT title FROM urls WHERE url = ?1 ORDER BY last_visit_time DESC LIMIT 1", [&url], |r| r.get(0))
            .optional()
            .ok()?;
        titles.extend(title.filter(|t| !t.is_empty()));
    }
    Some(titles)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_history(dir: &Path) -> PathBuf {
        let db = dir.join("History");
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE downloads (target_path TEXT, tab_url TEXT, referrer TEXT, start_time INTEGER);
             CREATE TABLE urls (url TEXT, title TEXT, last_visit_time INTEGER);
             INSERT INTO downloads VALUES ('/home/u/Downloads/guia.pdf', 'https://campus/course/1', '', 10);
             INSERT INTO urls VALUES ('https://campus/course/1', 'Software Engineering I - Campus', 5);",
        )
        .unwrap();
        db
    }

    #[test]
    fn finds_the_title_of_the_page_a_file_came_from() {
        let tmp = tempfile::tempdir().unwrap();
        let db = fake_history(tmp.path());
        let titles = titles_in(&db, Path::new("/home/u/Downloads/guia.pdf")).unwrap();
        assert_eq!(titles, vec!["Software Engineering I - Campus".to_string()]);
        let clues: HashSet<String> = titles.iter().flat_map(|t| words(t)).collect();
        assert!(clues.contains("software") && clues.contains("engineering"));
    }

    #[test]
    fn unknown_files_give_nothing_and_the_copy_is_cleaned_up() {
        let tmp = tempfile::tempdir().unwrap();
        let db = fake_history(tmp.path());
        assert_eq!(titles_in(&db, Path::new("/home/u/Downloads/other.pdf")), None);
        assert_eq!(titles_in(Path::new("/does/not/exist"), Path::new("/x")), None);
    }
}
