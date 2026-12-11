//! Desktop notifications (freedesktop spec: works with swaync, mako, dunst,
//! GNOME, KDE...). The "moved" notification carries an Undo button.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use cubby_core::store::{MoveRecord, Store};
use cubby_core::suggest::Candidate;
use notify_rust::Notification;

static ENABLED: AtomicBool = AtomicBool::new(true);

/// Turns every notification on or off (the `notifications` setting).
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// "Moved X to Y" with an Undo button.
pub fn moved(record: &MoveRecord, reason: &str) {
    if !enabled() {
        return;
    }
    let summary = format!("Moved {}", file_name(&record.to));
    let body = record
        .to
        .parent()
        .map(|p| format!("to {} ({reason})", p.display()))
        .unwrap_or_default();
    with_undo(record.id, summary, body, Some(record.to.clone()));
}

/// "X was already there": the new copy went to the trash.
pub fn duplicate_trashed(record: &MoveRecord, kept: &Path) {
    if !enabled() {
        return;
    }
    let summary = format!("Duplicate removed: {}", file_name(&record.from));
    let body = match kept.parent() {
        Some(dir) => format!("Identical file already in {}. Sent to trash.", dir.display()),
        None => "Identical file already exists. Sent to trash.".to_string(),
    };
    // The file that matters now is the one already there.
    with_undo(record.id, summary, body, Some(kept.to_path_buf()));
}

/// Shows a notification with Undo and (when there is a file to show) Open
/// folder buttons. Runs on its own thread because waiting for the click
/// blocks until the notification is closed.
fn with_undo(id: i64, summary: String, body: String, reveal_file: Option<PathBuf>) {
    std::thread::spawn(move || {
        let mut n = Notification::new();
        n.appname("Cubby").summary(&summary).body(&body).action("undo", "Undo");
        if reveal_file.is_some() {
            n.action("open", "Open folder");
        }
        let Ok(handle) = n.show() else { return };
        handle.wait_for_action(|action| {
            if action == "open" {
                if let Some(file) = &reveal_file {
                    reveal(file);
                }
                return;
            }
            if action != "undo" {
                return;
            }
            let result = Store::open(&Store::default_path())
                .and_then(|store| cubby_core::sorter::undo_move(&store, id));
            let (summary, body) = match result {
                Ok(r) => ("Restored".to_string(), file_name(&r.from)),
                Err(e) => ("Could not undo".to_string(), e.to_string()),
            };
            let _ = Notification::new().appname("Cubby").summary(&summary).body(&body).show();
        });
    });
}

/// "X needs sorting". With candidates, the notification gets one button per
/// likely folder ("Move to ..."); picking one moves the file there.
pub fn to_sort(path: &Path, candidates: &[Candidate], inputs: &[PathBuf]) {
    if !enabled() {
        return;
    }
    let top: Vec<&Candidate> = candidates.iter().take(2).collect();
    let body = if top.is_empty() {
        "No similar files found. Move it with: cubby move".to_string()
    } else {
        "Where does it go?".to_string()
    };
    let summary = format!("{} needs sorting", file_name(path));
    let file = path.to_path_buf();
    let inputs = inputs.to_vec();
    let dests: Vec<PathBuf> = top.iter().map(|c| c.dir.clone()).collect();
    let labels: Vec<String> = dests.iter().map(|d| short_label(d)).collect();

    std::thread::spawn(move || {
        let mut n = Notification::new();
        n.appname("Cubby").summary(&summary).body(&body);
        for (i, label) in labels.iter().enumerate() {
            n.action(&format!("move{i}"), &format!("Move to {label}"));
        }
        let Ok(handle) = n.show() else { return };
        if dests.is_empty() {
            return;
        }
        handle.wait_for_action(|action| {
            let Some(i) = action.strip_prefix("move").and_then(|n| n.parse::<usize>().ok()) else { return };
            let Some(dest) = dests.get(i) else { return };
            let result = Store::open(&Store::default_path())
                .and_then(|store| cubby_core::sorter::move_and_learn(&store, &file, dest, &inputs));
            match result {
                Ok((record, _)) => moved(&record, "you chose it"),
                Err(e) => {
                    let _ = Notification::new()
                        .appname("Cubby")
                        .summary("Could not move")
                        .body(&e.to_string())
                        .show();
                }
            }
        });
    });
}

/// "Estructura de Datos/Tema4": the last two folder names, enough to tell
/// apart folders that share a leaf name.
fn short_label(dir: &Path) -> String {
    let parts: Vec<String> = dir
        .components()
        .rev()
        .take(2)
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.into_iter().rev().collect::<Vec<_>>().join("/")
}

/// Opens the file manager with `file` selected when the desktop supports it
/// (the FileManager1 D-Bus interface: Nautilus, Dolphin, Thunar, Nemo...),
/// and otherwise just opens the folder.
fn reveal(file: &Path) {
    let uri = format!("file://{}", percent_encode(&file.to_string_lossy()));
    let selected = Command::new("dbus-send")
        .args([
            "--session",
            "--print-reply",
            "--reply-timeout=2000",
            "--dest=org.freedesktop.FileManager1",
            "--type=method_call",
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1.ShowItems",
        ])
        .arg(format!("array:string:{uri}"))
        .arg("string:")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if !selected {
        if let Some(dir) = file.parent() {
            let _ = Command::new("xdg-open").arg(dir).spawn();
        }
    }
}

/// Escapes everything but unreserved characters and `/` for a file:// URI.
fn percent_encode(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for b in path.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// "X is a copy of Y".
pub fn duplicate(path: &Path, original: &Path) {
    if !enabled() {
        return;
    }
    let _ = Notification::new()
        .appname("Cubby")
        .summary(&format!("{} is a copy", file_name(path)))
        .body(&format!("Identical to {}", file_name(original)))
        .show();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_become_valid_file_uris() {
        assert_eq!(percent_encode("/home/u/Estructura de Datos/ñ(1).pdf"), "/home/u/Estructura%20de%20Datos/%C3%B1%281%29.pdf");
    }
}
