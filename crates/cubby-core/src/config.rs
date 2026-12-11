//! User settings: `~/.config/cubby/config.toml`.
//!
//! Every key is optional; a missing file means "all defaults".

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Move files on its own when sure. `false` = only suggest, never move.
    pub auto_move: bool,
    /// Desktop notifications.
    pub notifications: bool,
    /// Use the browser's download history to understand where a file came
    /// from (read-only, local, never stored). Off by default.
    pub browser_history: bool,
    /// Folders to watch. Empty = Downloads and Desktop.
    pub watch: Vec<PathBuf>,
    /// Folders that hold your organised files. Empty = Documents, Pictures,
    /// Videos and Music.
    pub roots: Vec<PathBuf>,
    /// File names to leave alone, with `*` as a wildcard (e.g. `*.iso`).
    pub ignore: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            auto_move: true,
            notifications: true,
            browser_history: false,
            watch: Vec::new(),
            roots: Vec::new(),
            ignore: Vec::new(),
        }
    }
}

/// The commented file written by `cubby config init`.
pub const TEMPLATE: &str = r#"# Cubby settings. Every line is optional; these are the defaults.

# Move files on your own when Cubby is sure. false = only suggest, never move.
auto_move = true

# Desktop notifications (with Undo / Open folder / Move to buttons).
notifications = true

# Use the browser's download history to learn where a file came from.
# Read-only and local: Cubby looks at the page a download came from and
# never stores or sends it. Chrome, Chromium, Brave, Vivaldi and Firefox.
browser_history = false

# Folders to watch. Empty = Downloads and Desktop.
# watch = ["~/Downloads", "~/Desktop"]

# Folders that hold your organised files (where Cubby learns from).
# Empty = Documents, Pictures, Videos and Music.
# roots = ["~/Documents", "~/Pictures"]

# File names to leave alone. `*` matches anything.
# ignore = ["*.iso", "keep-*"]
"#;

impl Config {
    /// `~/.config/cubby/config.toml`.
    pub fn path() -> PathBuf {
        dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("cubby").join("config.toml")
    }

    /// Loads the default location; a missing file gives the defaults.
    pub fn load() -> Result<Config> {
        Self::load_from(&Self::path())
    }

    pub fn load_from(path: &Path) -> Result<Config> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text).map_err(|e| Error::Config(format!("{}: {e}", path.display()))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn parse(text: &str) -> std::result::Result<Config, toml::de::Error> {
        toml::from_str(text)
    }

    /// Folders to watch (only those that exist).
    pub fn input_dirs(&self) -> Vec<PathBuf> {
        if self.watch.is_empty() {
            return crate::default_input_dirs();
        }
        self.watch.iter().map(|p| expand(p)).filter(|p| p.is_dir()).collect()
    }

    /// Folders Cubby learns from (only those that exist).
    pub fn roots(&self) -> Vec<PathBuf> {
        if self.roots.is_empty() {
            return crate::suggest::default_roots();
        }
        self.roots.iter().map(|p| expand(p)).filter(|p| p.is_dir()).collect()
    }

    /// True when `file_name` matches one of the `ignore` patterns.
    pub fn is_ignored(&self, file_name: &str) -> bool {
        self.ignore.iter().any(|pattern| glob(pattern, file_name))
    }
}

/// `~/x` -> `/home/user/x`.
fn expand(path: &Path) -> PathBuf {
    match path.strip_prefix("~") {
        Ok(rest) => dirs::home_dir().map_or_else(|| path.to_path_buf(), |h| h.join(rest)),
        Err(_) => path.to_path_buf(),
    }
}

/// Case-insensitive match where `*` stands for any run of characters.
fn glob(pattern: &str, text: &str) -> bool {
    fn go(p: &[char], t: &[char]) -> bool {
        match p.split_first() {
            None => t.is_empty(),
            Some(('*', rest)) => (0..=t.len()).any(|i| go(rest, &t[i..])),
            Some((c, rest)) => t.split_first().is_some_and(|(tc, trest)| tc == c && go(rest, trest)),
        }
    }
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    go(&p, &t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_file_is_all_defaults() {
        assert_eq!(Config::parse("").unwrap(), Config::default());
    }

    #[test]
    fn the_template_is_valid_and_equals_the_defaults() {
        assert_eq!(Config::parse(TEMPLATE).unwrap(), Config::default());
    }

    #[test]
    fn values_are_read_and_typos_are_errors() {
        let c = Config::parse("auto_move = false\nignore = [\"*.iso\"]").unwrap();
        assert!(!c.auto_move && c.notifications);
        assert!(Config::parse("auto_mvoe = false").is_err());
    }

    #[test]
    fn ignore_patterns_use_wildcards() {
        let c = Config { ignore: vec!["*.ISO".into(), "keep-*".into()], ..Config::default() };
        assert!(c.is_ignored("ubuntu.iso") && c.is_ignored("Keep-this.pdf"));
        assert!(!c.is_ignored("notes.pdf") && !c.is_ignored("my-keep-it.pdf"));
    }

    #[test]
    fn tilde_expands_to_home() {
        let home = dirs::home_dir().unwrap();
        assert_eq!(expand(Path::new("~/Docs")), home.join("Docs"));
        assert_eq!(expand(Path::new("/abs")), PathBuf::from("/abs"));
    }

    #[test]
    fn a_missing_file_gives_the_defaults() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(Config::load_from(&tmp.path().join("nope.toml")).unwrap(), Config::default());
    }
}
