//! Where did a downloaded file come from?
//!
//! Chromium-based browsers store the download URL in the extended attribute
//! `user.xdg.origin.url` (and the page it was linked from in
//! `user.xdg.referrer.url`). We read those; no AI involved.

use std::path::Path;

const ORIGIN_ATTR: &str = "user.xdg.origin.url";
const REFERRER_ATTR: &str = "user.xdg.referrer.url";

/// Where a file was downloaded from, as recorded by the browser.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Origin {
    pub url: Option<String>,
    pub referrer: Option<String>,
}

impl Origin {
    pub fn is_known(&self) -> bool {
        self.url.is_some() || self.referrer.is_some()
    }

    /// The host part of the URL (e.g. `campus.uni.es`), preferring the
    /// referrer, which is usually the page the user was on.
    pub fn host(&self) -> Option<String> {
        self.referrer
            .as_deref()
            .or(self.url.as_deref())
            .and_then(host_of)
    }
}

fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?;
    let host = host.split(':').next()?;
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

fn read_attr(path: &Path, name: &str) -> Option<String> {
    let bytes = xattr::get(path, name).ok()??;
    String::from_utf8(bytes).ok().filter(|s| !s.is_empty())
}

/// Reads the origin of `path`. Returns an empty `Origin` when the browser
/// stored nothing (or the filesystem has no extended attributes).
pub fn read_origin(path: &Path) -> Origin {
    Origin {
        url: read_attr(path, ORIGIN_ATTR),
        referrer: read_attr(path, REFERRER_ATTR),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_is_extracted() {
        assert_eq!(host_of("https://Campus.Uni.es/curso/logica?id=3").as_deref(), Some("campus.uni.es"));
        assert_eq!(host_of("http://user@host.com:8080/x").as_deref(), Some("host.com"));
        assert_eq!(host_of("not a url"), None);
    }

    #[test]
    fn origin_roundtrip() {
        let dir = tempfile::tempdir_in(".").unwrap();
        let file = dir.path().join("a.pdf");
        std::fs::write(&file, b"x").unwrap();
        // Skip on filesystems without user xattrs.
        if xattr::set(&file, ORIGIN_ATTR, b"https://campus.uni.es/a.pdf").is_err() {
            return;
        }
        let origin = read_origin(&file);
        assert_eq!(origin.host().as_deref(), Some("campus.uni.es"));
        assert!(read_origin(&dir.path().join("none")).url.is_none());
    }
}
