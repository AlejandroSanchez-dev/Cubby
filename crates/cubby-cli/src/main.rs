mod notifier;
mod ui;

use std::path::{Path, PathBuf};
use std::sync::mpsc::RecvTimeoutError;
use std::time::Duration;

use clap::{Parser, Subcommand};
use cubby_core::config::Config;
use cubby_core::sorter::{Decision, Plan, Why};
use cubby_core::store::Store;
use cubby_core::suggest::{Candidate, Index, Suggestion, Verdict};
use ui::{err, out};

#[derive(Parser)]
#[command(name = "cubby", version, about = "The file manager that sorts itself: move something once and it learns.")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Watch Downloads and Desktop and sort what arrives (default)
    Watch,
    /// Move a file to a folder, and learn where files from its origin go
    Move { file: PathBuf, dest: PathBuf },
    /// Sort what is already in Downloads and Desktop, once
    Sort {
        /// Only show what would happen; move nothing
        #[arg(long)]
        dry_run: bool,
    },
    /// Show where Cubby would put a file, without moving it
    Suggest { file: PathBuf },
    /// Undo the last move
    Undo,
    /// List learned rules
    Rules,
    /// Forget the rule for an origin host
    Forget { host: String },
    /// Show what Cubby did recently (and what was undone)
    History {
        /// How many entries to show
        #[arg(short = 'n', long, default_value_t = 15)]
        count: usize,
    },
    /// Explain why Cubby would put a file where it would
    Explain { file: PathBuf },
    /// Show or create the settings file
    Config {
        #[command(subcommand)]
        action: Option<ConfigAction>,
    },
}

#[derive(Subcommand)]
enum ConfigAction {
    /// Show the settings in effect (default)
    Show,
    /// Print the path of the settings file
    Path,
    /// Create a commented settings file with the defaults
    Init,
}

/// Everything a command needs: the history, the settings, and the folders
/// those settings resolve to.
struct App {
    store: Store,
    config: Config,
    inputs: Vec<PathBuf>,
    roots: Vec<PathBuf>,
}

fn main() {
    let cli = Cli::parse();
    if let Err(e) = run(cli.command.unwrap_or(Command::Watch)) {
        err!("{} {e}", ui::paint(ui::style(anstyle::AnsiColor::Red), "error:"));
        std::process::exit(1);
    }
}

fn run(command: Command) -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::load()?;
    notifier::set_enabled(config.notifications);
    let app = App { store: Store::open(&Store::default_path())?, inputs: config.input_dirs(), roots: config.roots(), config };
    let (store, inputs) = (&app.store, &app.inputs);

    match command {
        Command::Watch => watch(&app),
        Command::Move { file, dest } => {
            let file = file.canonicalize()?;
            let dest = dest.canonicalize()?;
            let (record, host) = cubby_core::sorter::move_and_learn(store, &file, &dest, inputs)?;
            out!("{} moved {} {} {}", ui::ok("✓"), ui::strong(ui::file_name(&record.to)), ui::faint("→"), ui::label(&dest));
            match host {
                Some(h) => out!("  {} files from {} will go to {}", ui::info("learned:"), ui::strong(h), ui::label(&dest)),
                None => out!("  {}", ui::faint("nothing learned: the browser left no origin (similar names still work)")),
            }
            Ok(())
        }
        Command::Sort { dry_run } => sort_existing(&app, dry_run),
        Command::Suggest { file } => {
            let name = file.file_name().ok_or("not a file")?.to_string_lossy().into_owned();
            let index = Index::build(&app.roots, inputs);
            let ranked = index.rank(&name);
            out!("{}", ui::strong(&name));
            out!("");
            if ranked.is_empty() {
                out!("  {}", ui::faint("nothing in your organised folders looks like this file"));
            }
            let top = ranked.first().map_or(0.0, |c| c.score);
            for c in ranked.iter().take(3) {
                out!("  {} {:5.2}  {}", ui::info(ui::bar(c.score, top, 12)), c.score, ui::label(&c.dir));
            }
            out!("");
            match index.suggest(&name) {
                Suggestion::Confident(c) => out!("{} would move it to {}", ui::ok("→"), ui::strong(ui::label(&c.dir))),
                Suggestion::Unsure(_) => out!("{} not sure enough: it would wait and offer these folders", ui::warn("?")),
                Suggestion::NoIdea => out!("{} it would wait", ui::warn("?")),
            }
            Ok(())
        }
        Command::Explain { file } => explain(&app, &file),
        Command::History { count } => history(store, count),
        Command::Config { action } => config_command(&app, action.unwrap_or(ConfigAction::Show)),
        Command::Undo => {
            let record = cubby_core::sorter::undo_last(store)?;
            out!("{} restored {} {} {}", ui::ok("✓"), ui::strong(ui::file_name(&record.from)), ui::faint("→"), ui::tilde(record.from.parent().unwrap_or(&record.from)));
            Ok(())
        }
        Command::Rules => {
            let rules = store.rules()?;
            if rules.is_empty() {
                out!("{}", ui::faint("no origin rules yet. (Folders you organised teach Cubby by themselves.)"));
            }
            let width = rules.iter().map(|r| r.host.len()).max().unwrap_or(0);
            for r in rules {
                out!("{:width$}  {}  {}", ui::strong(&r.host), ui::faint("→"), ui::tilde(&r.dest_dir));
            }
            Ok(())
        }
        Command::Forget { host } => {
            if store.forget_rule(&host)? {
                out!("{} forgot the rule for {}", ui::ok("✓"), ui::strong(host));
            } else {
                out!("{}", ui::faint(format!("no rule for {host}")));
            }
            Ok(())
        }
    }
}

fn watch(app: &App) -> Result<(), Box<dyn std::error::Error>> {
    let inputs = &app.inputs;
    if inputs.is_empty() {
        return Err("no input folders found (Downloads/Desktop)".into());
    }

    // One watcher per folder; they must stay alive while we listen.
    let mut watchers = Vec::new();
    let (tx, rx) = std::sync::mpsc::channel();
    let mut started = false;
    for dir in inputs {
        match cubby_core::watch(dir) {
            Ok((watcher, events)) => {
                if !started {
                    out!("{} {}", ui::ok("●"), ui::strong("Cubby is watching"));
                    started = true;
                }
                out!("  {}", ui::tilde(dir));
                watchers.push(watcher);
                let tx = tx.clone();
                std::thread::spawn(move || {
                    for event in events {
                        if tx.send(event).is_err() {
                            break;
                        }
                    }
                });
            }
            Err(e) => err!("{} cannot watch {}: {e}", ui::warn("!"), ui::tilde(dir)),
        }
    }
    drop(tx);
    out!("");

    // One download often raises several events (create + rename); handle
    // each file once, or the same notification would pop up twice.
    let mut seen: std::collections::HashMap<PathBuf, std::time::Instant> = std::collections::HashMap::new();
    loop {
        match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(Ok(event)) => {
                for arrival in cubby_core::arrivals(&event) {
                    let now = std::time::Instant::now();
                    seen.retain(|_, at| now.duration_since(*at) < Duration::from_secs(5));
                    if seen.insert(arrival.path.clone(), now).is_some() {
                        continue;
                    }
                    handle(app, &arrival.path);
                }
            }
            Ok(Err(e)) => err!("{} watch error: {e}", ui::warn("!")),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        }
    }
}

/// Decides what to do with a file that just arrived.
fn handle(app: &App, path: &Path) {
    let (store, inputs) = (&app.store, &app.inputs);
    if app.config.is_ignored(&ui::file_name(path)) {
        return;
    }
    out!("{} {}", ui::info("↓"), ui::strong(ui::file_name(path)));

    if let Some(dir) = path.parent() {
        if let Ok(Some(original)) = cubby_core::duplicates::find_identical(path, dir) {
            out!("  {} {}", ui::warn("⎘ copy of"), ui::file_name(&original));
            notifier::duplicate(path, &original);
        }
    }

    // Rebuilt on every arrival so what you organised a minute ago counts.
    let index = Index::build(&app.roots, inputs);
    let decision = cubby_core::sorter::plan_with(store, &index, path, &clues(&app.config, path))
        .map(|plan| if app.config.auto_move { plan } else { cubby_core::sorter::hold_for_confirmation(plan) })
        .and_then(|plan| cubby_core::sorter::execute(store, plan, path, inputs));
    match decision {
        Ok(Decision::Moved { record, why }) => {
            let reason = reason_text(&why);
            let dest = record.to.parent().unwrap_or(&record.to);
            out!("  {} moved {} {}  {}", ui::ok("✓"), ui::faint("→"), ui::strong(ui::label(dest)), ui::faint(format!("({reason})")));
            out!("    {}", ui::faint(format!("undo: `cubby undo` or the notification button · {}", ui::tilde(&record.to))));
            notifier::moved(&record, &reason);
        }
        Ok(Decision::Duplicate { record, kept }) => {
            let dir = kept.parent().unwrap_or(&kept);
            out!("  {} identical to {}/{} {} trash", ui::warn("⎘"), ui::label(dir), ui::file_name(&kept), ui::faint("→"));
            out!("    {}", ui::faint("undo: `cubby undo` or the notification button"));
            notifier::duplicate_trashed(&record, &kept);
        }
        Ok(Decision::NeedsSorting { candidates }) => {
            print_waiting(&candidates);
            notifier::to_sort(path, &candidates, inputs);
        }
        Ok(Decision::Left) => out!("  {}", ui::faint("left alone (you just undid it)")),
        Err(e) => err!("  {} could not sort: {e}", ui::paint(ui::style(anstyle::AnsiColor::Red), "✗")),
    }
    out!("");
}

fn reason_text(why: &Why) -> String {
    match why {
        Why::Origin(host) => format!("it came from {host}"),
        Why::SimilarNames => "similar names live there".to_string(),
        Why::DownloadPage => "the page it came from fits".to_string(),
    }
}

/// Extra clue words about a download (only when the user opted in).
#[cfg(feature = "browser-history")]
fn clues(config: &Config, file: &Path) -> std::collections::HashSet<String> {
    if config.browser_history {
        cubby_core::history::page_clues(file)
    } else {
        Default::default()
    }
}

#[cfg(not(feature = "browser-history"))]
fn clues(_config: &Config, _file: &Path) -> std::collections::HashSet<String> {
    Default::default()
}

fn print_waiting(candidates: &[Candidate]) {
    if candidates.is_empty() {
        out!("  {} needs sorting  {}", ui::warn("?"), ui::faint("(nothing similar found)"));
    } else {
        let names: Vec<String> = candidates.iter().take(2).map(|c| ui::label(&c.dir)).collect();
        out!("  {} needs sorting  {}", ui::warn("?"), ui::faint(format!("maybe {}", names.join(" or "))));
    }
}

/// `cubby sort`: one pass over the files already sitting in the input folders.
fn sort_existing(app: &App, dry_run: bool) -> Result<(), Box<dyn std::error::Error>> {
    use anstyle::AnsiColor;
    let (store, inputs) = (&app.store, &app.inputs);
    let index = Index::build(&app.roots, inputs);
    let (mut moved, mut trashed, mut waiting) = (0, 0, 0);

    if dry_run {
        out!("{}", ui::faint("preview only: nothing will be moved"));
        out!("");
    }

    for dir in inputs {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && !cubby_core::is_temporary(p) && !app.config.is_ignored(&ui::file_name(p)))
            .collect();
        files.sort();
        for file in files {
            let name = ui::file_name(&file);
            let plan = match cubby_core::sorter::plan_with(store, &index, &file, &clues(&app.config, &file)) {
                Ok(p) if app.config.auto_move => p,
                Ok(p) => cubby_core::sorter::hold_for_confirmation(p),
                Err(e) => {
                    err!("{name}: could not decide: {e}");
                    continue;
                }
            };
            match &plan {
                Plan::Move { dest, why } => {
                    moved += 1;
                    out!("{}  {}", ui::paint(ui::style(AnsiColor::Green), "move "), ui::strong(&name));
                    out!("       {} {}  {}", ui::faint("→"), ui::label(dest), ui::faint(format!("({})", reason_text(why))));
                }
                Plan::TrashDuplicate { kept } => {
                    trashed += 1;
                    let dir = kept.parent().unwrap_or(kept);
                    out!("{}  {}", ui::paint(ui::style(AnsiColor::Yellow), "trash"), ui::strong(&name));
                    out!("       {} identical to {}/{}", ui::faint("⎘"), ui::label(dir), ui::file_name(kept));
                }
                Plan::Wait { candidates } => {
                    waiting += 1;
                    let maybe: Vec<String> = candidates.iter().take(2).map(|c| ui::label(&c.dir)).collect();
                    let hint = if maybe.is_empty() { "nothing similar found".to_string() } else { format!("maybe {}", maybe.join(" or ")) };
                    out!("{}  {}  {}", ui::paint(ui::style(AnsiColor::Cyan), "wait "), ui::strong(&name), ui::faint(format!("({hint})")));
                }
                Plan::Leave => {}
            }
            if !dry_run {
                if let Err(e) = cubby_core::sorter::execute(store, plan, &file, inputs) {
                    err!("       {} failed: {e}", ui::paint(ui::style(AnsiColor::Red), "✗"));
                }
            }
        }
    }

    out!("");
    let (m, t, w) = (ui::strong(moved), ui::strong(trashed), ui::strong(waiting));
    if dry_run {
        out!("{m} to move · {t} duplicates to trash · {w} waiting");
        if moved + trashed > 0 {
            out!("{}", ui::faint("run `cubby sort` to do it"));
        }
    } else {
        out!("{} {m} moved · {t} duplicates sent to trash · {w} waiting", ui::ok("✓"));
        out!("{}", ui::faint("`cubby undo` reverts them, one at a time, newest first"));
    }
    Ok(())
}

/// `cubby explain`: the words, the folders they point to, and why that
/// ended in a move, a question or nothing.
fn explain(app: &App, file: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let name = file.file_name().ok_or("not a file")?.to_string_lossy().into_owned();
    let page = clues(&app.config, &file.canonicalize().unwrap_or_else(|_| file.to_path_buf()));
    let index = Index::build(&app.roots, &app.inputs);
    let e = index.explain_with(&name, &page);

    out!("{}", ui::strong(&name));
    out!("");
    out!("{} {}", ui::faint("words:"), e.words.join(" "));
    if !page.is_empty() {
        let mut p: Vec<&String> = page.iter().collect();
        p.sort();
        out!("{} {}", ui::faint("from its download page:"), p.into_iter().cloned().collect::<Vec<_>>().join(" "));
    }
    out!("");
    if e.evidence.is_empty() {
        out!("  {}", ui::faint("none of those words appear in your organised folders"));
    }
    let top = e.evidence.first().map_or(0.0, |(c, _)| c.score);
    for (c, parts) in &e.evidence {
        out!("  {} {:5.2}  {}", ui::info(ui::bar(c.score, top, 12)), c.score, ui::strong(ui::label(&c.dir)));
        let votes: Vec<String> = parts.iter().take(5).map(|(w, v)| format!("{w} {v:.2}")).collect();
        out!("                    {}", ui::faint(votes.join(" · ")));
    }
    out!("");
    match (&e.verdict, &e.suggestion) {
        (Verdict::Clear, Suggestion::Confident(c)) => {
            out!("{} would move it to {}", ui::ok("→"), ui::strong(ui::label(&c.dir)));
            out!("  {}", ui::faint("one folder leads clearly and the name shares a real word with it"));
        }
        (Verdict::Close { margin, runner_up_ratio }, _) => {
            out!("{} would ask you", ui::warn("?"));
            out!(
                "  {}",
                ui::faint(format!(
                    "lead {margin:.2} (needs {:.2}); runner-up at {:.0}% of the top (needs at most {:.0}%)",
                    cubby_core::suggest::MIN_MARGIN,
                    runner_up_ratio * 100.0,
                    cubby_core::suggest::MAX_RUNNER_RATIO * 100.0
                ))
            );
        }
        (Verdict::OnlyTheType, s) => {
            out!("{} would {}", ui::warn("?"), if matches!(s, Suggestion::Unsure(_)) { "ask you" } else { "wait" });
            out!("  {}", ui::faint("only the file type matches, and the type alone never moves a file"));
            if let Suggestion::Unsure(c) = s {
                let names: Vec<String> = c.iter().map(|c| ui::label(&c.dir)).collect();
                out!("  {}", ui::faint(format!("offering the folders you filed into lately: {}", names.join(", "))));
            }
        }
        _ => {
            out!("{} would wait", ui::warn("?"));
            out!("  {}", ui::faint("nothing in your organised folders looks like this file"));
        }
    }
    if !app.config.auto_move {
        out!("  {}", ui::faint("(auto_move is off: it would only suggest)"));
    }
    Ok(())
}

/// `cubby history`.
fn history(store: &Store, count: usize) -> Result<(), Box<dyn std::error::Error>> {
    use cubby_core::store::MoveKind;
    let entries = store.recent(count)?;
    if entries.is_empty() {
        out!("{}", ui::faint("nothing yet: Cubby has not moved anything"));
        return Ok(());
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    for e in entries {
        let when = ui::faint(format!("{:>10}", ui::ago(now - e.at_secs)));
        let name = ui::strong(ui::file_name(&e.from));
        let what = match e.kind {
            MoveKind::Moved => format!("{} {} {}", ui::ok("✓"), ui::faint("→"), ui::label(e.to.parent().unwrap_or(&e.to))),
            MoveKind::Trashed => format!("{} {}", ui::warn("⎘"), ui::faint("duplicate → trash")),
        };
        let undone = if e.undone { ui::faint("  (undone)") } else { String::new() };
        out!("{when}  {name}  {what}{undone}");
    }
    Ok(())
}

/// `cubby config`.
fn config_command(app: &App, action: ConfigAction) -> Result<(), Box<dyn std::error::Error>> {
    let path = Config::path();
    match action {
        ConfigAction::Path => out!("{}", path.display()),
        ConfigAction::Init => {
            if path.exists() {
                return Err(format!("{} already exists; edit it instead", path.display()).into());
            }
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(&path, cubby_core::config::TEMPLATE)?;
            out!("{} created {}", ui::ok("✓"), ui::tilde(&path));
            out!("  {}", ui::faint("restart the service to apply changes: systemctl --user restart cubby"));
        }
        ConfigAction::Show => {
            let c = &app.config;
            let source = if path.exists() { ui::tilde(&path) } else { format!("{} (not created: defaults; `cubby config init`)", ui::tilde(&path)) };
            out!("{} {}", ui::faint("file:"), source);
            out!("");
            let on = |b: bool| if b { ui::ok("on") } else { ui::faint("off") };
            out!("{:<17} {}  {}", "auto_move", on(c.auto_move), ui::faint("moves files on its own when sure"));
            out!("{:<17} {}", "notifications", on(c.notifications));
            let note = if cfg!(feature = "browser-history") { "reads the page a download came from" } else { "not available: built without it" };
            out!("{:<17} {}  {}", "browser_history", on(c.browser_history), ui::faint(note));
            out!("");
            out!("{}", ui::faint("watching:"));
            for d in &app.inputs {
                out!("  {}", ui::tilde(d));
            }
            out!("{}", ui::faint("learning from:"));
            for d in &app.roots {
                out!("  {}", ui::tilde(d));
            }
            if !c.ignore.is_empty() {
                out!("{} {}", ui::faint("ignoring:"), c.ignore.join(" "));
            }
        }
    }
    Ok(())
}
