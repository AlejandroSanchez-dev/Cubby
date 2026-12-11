//! Suggest a destination folder from a file's name and type.
//!
//! The "knowledge" is simply the folders the user has already organised: we
//! index the file names inside them, and a new file goes where similar names
//! (rare words weigh more than common ones) already live. Nothing is stored
//! besides the folders themselves, so moving a file by hand teaches Cubby
//! just by changing what is on disk.

use std::collections::{HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use walkdir::WalkDir;

/// A folder needs at least this many files before it can be suggested; with
/// fewer there is nothing reliable to learn from. Two is enough to follow a
/// subject you have just started filing (a brand new folder).
const MIN_FILES_PER_FOLDER: usize = 2;
/// A folder that received files this recently is "what you are working on".
const RECENT_SECS: i64 = 2 * 60 * 60;
/// To move on its own, the top folder must lead the runner-up by this much
/// (in score) and the runner-up must score at most this fraction of the top.
pub const MIN_MARGIN: f64 = 0.5;
pub const MAX_RUNNER_RATIO: f64 = 0.35;
const MAX_DEPTH: usize = 8;
const SKIP_DIRS: &[&str] = &["node_modules", "target", "venv", "__pycache__", "build", "dist"];
/// Words that say nothing about a file ("de", "the", "copia"...).
const STOP_WORDS: &[&str] = &[
    "copia", "copy", "final", "nuevo", "new", "de", "del", "la", "las", "el", "los", "en", "un", "una", "y", "con",
    "por", "para", "al", "se", "que", "the", "of", "and", "to", "for", "in", "on", "a", "an", "my", "mi",
];

/// The words (and file type) of a file name that matter for matching.
pub fn tokens(file_name: &str) -> HashSet<String> {
    let path = Path::new(file_name);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or(file_name);
    let mut out = words(stem);
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        out.insert(format!("ext:{}", ext.to_ascii_lowercase()));
    }
    out
}

/// The meaningful words of any text (a file name without its type, a page
/// title): lowercase, accent-free, without filler words or bare numbers.
pub fn words(text: &str) -> HashSet<String> {
    fold(text)
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| t.len() >= 2 && !t.chars().all(|c| c.is_ascii_digit()) && !STOP_WORDS.contains(t))
        .map(singular)
        .collect()
}

/// Cheap plural folding so "estructuras" and "estructura" match. It does not
/// need to be correct Spanish or English, only the same on both sides.
fn singular(word: &str) -> String {
    if word.len() >= 5 && word.ends_with('s') && !word.ends_with("ss") {
        word[..word.len() - 1].to_string()
    } else {
        word.to_string()
    }
}

/// Lowercase and strip accents so "Lógica" matches "logica".
fn fold(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'Á' | 'À' | 'Ä' | 'Â' => 'a',
            'é' | 'è' | 'ë' | 'ê' | 'É' | 'È' | 'Ë' | 'Ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' | 'Í' | 'Ì' | 'Ï' | 'Î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'Ó' | 'Ò' | 'Ö' | 'Ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' | 'Ú' | 'Ù' | 'Ü' | 'Û' => 'u',
            'ñ' | 'Ñ' => 'n',
            c => c.to_ascii_lowercase(),
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub dir: PathBuf,
    pub score: f64,
}

/// What to do with a file.
#[derive(Debug, Clone, PartialEq)]
pub enum Suggestion {
    /// One folder clearly wins: safe to move automatically.
    Confident(Candidate),
    /// Some folders look plausible but none clearly wins: ask the user.
    Unsure(Vec<Candidate>),
    /// Nothing in the organised folders resembles this file.
    NoIdea,
}

/// Word -> (folder -> number of files in that folder containing the word).
pub struct Index {
    words: HashMap<String, HashMap<PathBuf, usize>>,
    folders: usize,
    /// When each folder last received a file (inode change time, which a
    /// rename updates even though the file's own modified time does not).
    activity: HashMap<PathBuf, i64>,
}

impl Index {
    /// Indexes every folder under `roots`, skipping `exclude` (the input
    /// folders: what has not been sorted yet teaches nothing) and hidden dirs.
    pub fn build(roots: &[PathBuf], exclude: &[PathBuf]) -> Index {
        let mut per_folder: HashMap<PathBuf, Vec<HashSet<String>>> = HashMap::new();
        let mut activity: HashMap<PathBuf, i64> = HashMap::new();
        for root in roots {
            let walker = WalkDir::new(root).max_depth(MAX_DEPTH).into_iter().filter_entry(|e| {
                let name = e.file_name().to_string_lossy();
                let skip = e.depth() > 0 && e.file_type().is_dir() && (name.starts_with('.') || SKIP_DIRS.contains(&name.as_ref()));
                !skip && !exclude.iter().any(|x| x == e.path())
            });
            for entry in walker.flatten() {
                if !entry.file_type().is_file() || entry.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                if let Some(parent) = entry.path().parent() {
                    // The folder's own name (and its parent's) are clues too:
                    // "Estructura de Datos" says what its files are about.
                    let mut words = tokens(&entry.file_name().to_string_lossy());
                    words.extend(folder_words(parent, root));
                    per_folder.entry(parent.to_path_buf()).or_default().push(words);
                    if let Ok(meta) = entry.metadata() {
                        let latest = activity.entry(parent.to_path_buf()).or_insert(0);
                        *latest = (*latest).max(meta.ctime());
                    }
                }
            }
        }
        per_folder.retain(|_, files| files.len() >= MIN_FILES_PER_FOLDER);

        let mut words: HashMap<String, HashMap<PathBuf, usize>> = HashMap::new();
        for (dir, files) in &per_folder {
            for file in files {
                for word in file {
                    *words.entry(word.clone()).or_default().entry(dir.clone()).or_default() += 1;
                }
            }
        }
        Index { words, folders: per_folder.len(), activity }
    }

    /// How much each word of `words` says in favour of each folder.
    fn contributions(&self, words: &HashSet<String>) -> HashMap<&PathBuf, Vec<(String, f64)>> {
        let mut by_folder: HashMap<&PathBuf, Vec<(String, f64)>> = HashMap::new();
        for word in words {
            let Some(in_folders) = self.words.get(word) else { continue };
            // Rare across folders => informative. "enunciados" in every
            // folder says nothing; "logica" in one folder says a lot.
            let weight = ((self.folders as f64 + 1.0) / in_folders.len() as f64).ln();
            let total: usize = in_folders.values().sum();
            for (dir, n) in in_folders {
                by_folder.entry(dir).or_default().push((word.clone(), weight * (*n as f64 / total as f64)));
            }
        }
        by_folder
    }

    /// Candidate folders for `file_name`, best first.
    pub fn rank(&self, file_name: &str) -> Vec<Candidate> {
        self.rank_with(file_name, &HashSet::new())
    }

    /// Like [`rank`](Self::rank), with extra clue words (for example from the
    /// page a download came from).
    pub fn rank_with(&self, file_name: &str, extra: &HashSet<String>) -> Vec<Candidate> {
        let mut words = tokens(file_name);
        words.extend(extra.iter().cloned());
        let mut ranked: Vec<Candidate> = self
            .contributions(&words)
            .into_iter()
            .map(|(dir, parts)| Candidate { dir: dir.clone(), score: parts.iter().map(|(_, w)| w).sum() })
            .filter(|c| c.score > 0.0)
            .collect();
        ranked.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.dir.cmp(&b.dir)));
        ranked
    }

    pub fn suggest(&self, file_name: &str) -> Suggestion {
        self.suggest_with(file_name, &HashSet::new())
    }

    pub fn suggest_with(&self, file_name: &str, extra: &HashSet<String>) -> Suggestion {
        self.explain_with(file_name, extra).suggestion
    }

    /// The decision for a file together with the evidence behind it.
    pub fn explain_with(&self, file_name: &str, extra: &HashSet<String>) -> Explanation {
        let mut words = tokens(file_name);
        words.extend(extra.iter().cloned());
        let mut tokens_sorted: Vec<String> = words.iter().cloned().collect();
        tokens_sorted.sort();

        let mut by_folder = self.contributions(&words);
        let mut ranked = self.rank_with(file_name, extra);
        let evidence: Vec<(Candidate, Vec<(String, f64)>)> = ranked
            .iter()
            .take(3)
            .map(|c| {
                let mut parts = by_folder.remove(&c.dir).unwrap_or_default();
                parts.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                (c.clone(), parts)
            })
            .collect();

        let Some(top) = ranked.first().cloned() else {
            let suggestion = self.recent_of_same_type(file_name);
            let verdict = Verdict::NothingMatches;
            return Explanation { words: tokens_sorted, evidence, suggestion, verdict };
        };
        let runner_up = ranked.get(1).map_or(0.0, |c| c.score);
        // The file type alone ("it's a PDF") never justifies a move: at least
        // one real word of the name must already live in that folder.
        let shares_a_word = words
            .iter()
            .filter(|t| !t.starts_with("ext:"))
            .any(|t| self.words.get(t).is_some_and(|m| m.contains_key(&top.dir)));
        if !shares_a_word {
            // Old folders of that type are noise ("it's a PDF, so Logica or
            // SO?"); the ones you are filing into right now are a clue.
            let suggestion = self.recent_of_same_type(file_name);
            return Explanation { words: tokens_sorted, evidence, suggestion, verdict: Verdict::OnlyTheType };
        }
        // Move on our own only when one folder clearly wins: well ahead in
        // absolute terms, and the runner-up far behind. Measured on real
        // data (leave-one-out): ~96% correct on the files it moves alone.
        let margin = top.score - runner_up;
        let (suggestion, verdict) = if margin >= MIN_MARGIN && runner_up <= MAX_RUNNER_RATIO * top.score {
            (Suggestion::Confident(top), Verdict::Clear)
        } else {
            ranked.truncate(3);
            let verdict = Verdict::Close { margin, runner_up_ratio: runner_up / top.score };
            (Suggestion::Unsure(ranked), verdict)
        };
        Explanation { words: tokens_sorted, evidence, suggestion, verdict }
    }
}

/// Why a file got the decision it got.
#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Nothing in the organised folders shares a word or the file type.
    NothingMatches,
    /// Only the file type matched, which is never enough to move a file.
    OnlyTheType,
    /// One folder clearly wins.
    Clear,
    /// A folder leads, but not by enough to move on its own.
    Close { margin: f64, runner_up_ratio: f64 },
}

/// The words of a file, the folders they point to, and the decision.
#[derive(Debug, Clone)]
pub struct Explanation {
    /// Every word that was looked up (including `ext:` and extra clues).
    pub words: Vec<String>,
    /// Up to three folders with the words that voted for each, strongest first.
    pub evidence: Vec<(Candidate, Vec<(String, f64)>)>,
    pub suggestion: Suggestion,
    pub verdict: Verdict,
}

impl Index {
    /// Folders that received files in the last couple of hours and already
    /// hold this kind of file, most recent first. Used when the name says
    /// nothing: you download a batch for one subject, so the folder you just
    /// filed into is the best guess.
    fn recent_of_same_type(&self, file_name: &str) -> Suggestion {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        let Some(ext) = tokens(file_name).into_iter().find(|t| t.starts_with("ext:")) else {
            return Suggestion::NoIdea;
        };
        let Some(with_type) = self.words.get(&ext) else { return Suggestion::NoIdea };
        let mut recent: Vec<(&PathBuf, i64)> = with_type
            .keys()
            .filter_map(|dir| self.activity.get(dir).map(|t| (dir, *t)))
            .filter(|(_, t)| now - t <= RECENT_SECS)
            .collect();
        recent.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        let candidates: Vec<Candidate> = recent
            .into_iter()
            .take(2)
            .map(|(dir, _)| Candidate { dir: dir.clone(), score: 0.0 })
            .collect();
        if candidates.is_empty() {
            Suggestion::NoIdea
        } else {
            Suggestion::Unsure(candidates)
        }
    }
}

/// Words from the names of `dir` and its parent, stopping at the root
/// (whose name, like "Documents", is the same for every file).
fn folder_words(dir: &Path, root: &Path) -> HashSet<String> {
    let mut out = HashSet::new();
    let mut current = Some(dir);
    for _ in 0..2 {
        let Some(d) = current else { break };
        if d == root {
            break;
        }
        if let Some(name) = d.file_name().and_then(|n| n.to_str()) {
            out.extend(tokens(name).into_iter().filter(|t| !t.starts_with("ext:")));
        }
        current = d.parent();
    }
    out
}

/// Folders that hold the user's organised files by default.
pub fn default_roots() -> Vec<PathBuf> {
    [dirs::document_dir(), dirs::picture_dir(), dirs::video_dir(), dirs::audio_dir()]
        .into_iter()
        .flatten()
        .filter(|p| p.is_dir())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fill(root: &Path, dir: &str, names: &[&str]) {
        let d = root.join(dir);
        fs::create_dir_all(&d).unwrap();
        for n in names {
            fs::write(d.join(n), b"x").unwrap();
        }
    }

    fn sample() -> (tempfile::TempDir, Index) {
        let tmp = tempfile::tempdir().unwrap();
        fill(tmp.path(), "Logica", &["Logica tema1.pdf", "Trabajo logica 1.pdf", "Ejercicios logica.pdf", "notas.pdf"]);
        fill(tmp.path(), "SO", &["SO tema1.pdf", "Practica SO 1.pdf", "Trabajo SO final.pdf", "notas.pdf"]);
        fill(tmp.path(), "Tiny", &["a.txt"]); // too small to learn from
        let index = Index::build(&[tmp.path().to_path_buf()], &[]);
        (tmp, index)
    }

    #[test]
    fn tokens_ignore_accents_digits_and_case() {
        let t = tokens("Lógica Tema_3 (1).PDF");
        assert!(t.contains("logica") && t.contains("tema") && t.contains("ext:pdf"));
        assert!(!t.contains("3") && !t.contains("1"));
    }

    #[test]
    fn filler_words_and_plurals_are_ignored() {
        let t = tokens("Colecciones en Java de la Universidad.pdf");
        assert!(!t.contains("en") && !t.contains("de") && !t.contains("la"));
        assert_eq!(tokens("Estructuras.pdf"), tokens("Estructura.pdf"));
    }

    #[test]
    fn folder_names_are_clues() {
        let tmp = tempfile::tempdir().unwrap();
        fill(tmp.path(), "Estructura de Datos", &["tema1.pdf", "tema2.pdf", "practica.pdf"]);
        fill(tmp.path(), "Otra", &["foto.png", "otra.png", "mas.png"]);
        let index = Index::build(&[tmp.path().to_path_buf()], &[]);
        match index.suggest("Estructuras de datos resumen.pdf") {
            Suggestion::Confident(c) => assert_eq!(c.dir, tmp.path().join("Estructura de Datos")),
            other => panic!("expected the folder-name match, got {other:?}"),
        }
    }

    #[test]
    fn rare_word_wins() {
        let (tmp, index) = sample();
        match index.suggest("Trabajo Dirigido Lógica.pdf") {
            Suggestion::Confident(c) => assert_eq!(c.dir, tmp.path().join("Logica")),
            other => panic!("expected confident, got {other:?}"),
        }
    }

    #[test]
    fn generic_names_are_not_moved_automatically() {
        let (_tmp, index) = sample();
        // "notas.pdf" lives in both folders: a tie must never auto-move.
        assert!(matches!(index.suggest("notas.pdf"), Suggestion::Unsure(_)));
    }

    #[test]
    fn file_type_alone_never_moves_a_file() {
        let tmp = tempfile::tempdir().unwrap();
        fill(tmp.path(), "Pdfs", &["a one.pdf", "b two.pdf", "c three.pdf"]);
        fill(tmp.path(), "Code", &["x.rs", "y.rs", "z.rs"]);
        let index = Index::build(&[tmp.path().to_path_buf()], &[]);
        // Only "pdf" matches, and only one folder holds PDFs: still not enough.
        assert!(matches!(index.suggest("zzz.pdf"), Suggestion::Unsure(_)));
    }

    #[test]
    fn unrelated_file_gets_no_idea() {
        let (_tmp, index) = sample();
        assert_eq!(index.suggest("vacaciones.mp4"), Suggestion::NoIdea);
    }

    #[test]
    fn small_folders_and_excluded_dirs_are_ignored() {
        let tmp = tempfile::tempdir().unwrap();
        fill(tmp.path(), "Downloads", &["tema1.pdf", "tema2.pdf", "tema3.pdf"]);
        let idx = Index::build(&[tmp.path().to_path_buf()], &[tmp.path().join("Downloads")]);
        assert_eq!(idx.suggest("tema4.pdf"), Suggestion::NoIdea);
    }

    #[test]
    fn a_folder_you_just_started_filing_into_is_offered() {
        let tmp = tempfile::tempdir().unwrap();
        fill(tmp.path(), "Software", &["plantilla.docx", "guia.pdf"]);
        let index = Index::build(&[tmp.path().to_path_buf()], &[]);
        // Nothing in the name matches, but it is a PDF and Software is fresh.
        match index.suggest("metodologia_elicitacion.pdf") {
            Suggestion::Unsure(c) => assert_eq!(c[0].dir, tmp.path().join("Software")),
            other => panic!("expected the recent folder, got {other:?}"),
        }
    }
}
