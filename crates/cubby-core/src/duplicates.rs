//! Copy detection for incoming files: same size first (cheap), then SHA-256
//! (only when sizes match), so most files are never read at all.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// SHA-256 of a file's contents, as lowercase hex.
pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

/// Looks in `dir` (not recursively) for a file with identical contents to
/// `file`. Returns the oldest identical file, which is the one to keep.
pub fn find_identical(file: &Path, dir: &Path) -> io::Result<Option<PathBuf>> {
    let size = fs::metadata(file)?.len();
    let mut candidates = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path == file || !path.is_file() {
            continue;
        }
        if let Ok(meta) = fs::metadata(&path) {
            if meta.len() == size {
                candidates.push((meta.modified().ok(), path));
            }
        }
    }
    if candidates.is_empty() {
        return Ok(None);
    }
    candidates.sort(); // oldest first
    let wanted = sha256_file(file)?;
    for (_, candidate) in candidates {
        if sha256_file(&candidate).is_ok_and(|h| h == wanted) {
            return Ok(Some(candidate));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_value() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("a");
        fs::write(&f, b"abc").unwrap();
        assert_eq!(
            sha256_file(&f).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn finds_identical_but_not_different_same_size() {
        let dir = tempfile::tempdir().unwrap();
        let p = |n: &str| dir.path().join(n);
        fs::write(p("tema3.pdf"), b"hello").unwrap();
        fs::write(p("tema3(1).pdf"), b"hello").unwrap();
        fs::write(p("index.html"), b"aaaaa").unwrap();
        fs::write(p("index(1).html"), b"bbbbb").unwrap(); // same size, different content

        assert_eq!(find_identical(&p("tema3(1).pdf"), dir.path()).unwrap(), Some(p("tema3.pdf")));
        assert_eq!(find_identical(&p("index(1).html"), dir.path()).unwrap(), None);
    }
}
