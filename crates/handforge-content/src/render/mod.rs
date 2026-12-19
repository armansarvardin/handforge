//! Document renderers (design D7): terminal (ANSI), self-contained HTML, and Typst for PDF.
//!
//! All three take the shared [`Document`] model from [`crate::markdown`].

pub mod html;
pub mod terminal;
pub mod typst;

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

use syntect::highlighting::Theme;
use syntect::parsing::{SyntaxReference, SyntaxSet};
use two_face::theme::{EmbeddedLazyThemeSet, EmbeddedThemeName};

use crate::markdown::Document;

/// One document to render into an HTML page or a Typst file.
#[derive(Debug, Clone, Copy)]
pub struct Source<'a> {
    /// A short id such as `brief` or `guide`. It prefixes anchors when several documents share
    /// one output, and `<name>.md#<slug>` links between them are resolved inside the output.
    pub name: &'a str,
    /// The display name used in running headers, such as `Brief`.
    pub title: &'a str,
    pub document: &'a Document,
    /// The directory the Markdown file lives in. Image paths such as `diagrams/x.svg` are
    /// resolved against it.
    pub base_dir: &'a Path,
}

// ---------------------------------------------------------------------------------------------
// Syntax highlighting assets (bundled, loaded lazily, no network).

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(two_face::syntax::extra_newlines);
static THEMES: LazyLock<EmbeddedLazyThemeSet> = LazyLock::new(two_face::theme::extra);

pub(crate) fn syntax_set() -> &'static SyntaxSet {
    &SYNTAXES
}

pub(crate) fn theme(name: EmbeddedThemeName) -> &'static Theme {
    THEMES.get(name)
}

/// Languages that are shown verbatim, without highlighting.
const PLAIN_LANGS: &[&str] = &["text", "txt", "plain", "pseudo", "resp", "ascii"];

/// The syntax for a fenced code block language, if it is highlighted.
pub(crate) fn find_syntax(lang: Option<&str>) -> Option<&'static SyntaxReference> {
    let lang = lang?;
    if PLAIN_LANGS.contains(&lang) {
        return None;
    }
    let token = match lang {
        "shell" | "console" | "sh" | "zsh" => "bash",
        "ts" => "typescript",
        "js" => "javascript",
        "yml" => "yaml",
        "rs" => "rust",
        other => other,
    };
    let set = syntax_set();
    set.find_syntax_by_token(token)
        .or_else(|| set.find_syntax_by_extension(lang))
}

// ---------------------------------------------------------------------------------------------
// Paths and links.

/// Is this a URL with a scheme (or protocol-relative), as opposed to a local path?
pub(crate) fn is_remote(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("//")
        || lower.starts_with("ftp://")
}

pub(crate) fn has_scheme(url: &str) -> bool {
    match url.find(':') {
        Some(i) => {
            let scheme = &url[..i];
            !scheme.is_empty()
                && scheme
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
                && !url[i..].starts_with(":\\")
        }
        None => url.starts_with("//"),
    }
}

/// Makes `path` absolute (against the current directory) and removes `.` and `..` components
/// lexically, without touching the file system.
pub fn absolute_path(path: &Path) -> PathBuf {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    normalize(&abs)
}

pub(crate) fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Resolves an image `src` (relative to the document) to an absolute path.
pub(crate) fn resolve_local(base_dir: &Path, src: &str) -> PathBuf {
    let src = src.split(['?', '#']).next().unwrap_or(src);
    let decoded = percent_decode(src);
    absolute_path(&base_dir.join(decoded))
}

fn percent_decode(s: &str) -> String {
    if !s.contains('%') {
        return s.to_string();
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// A lexical relative path from directory `from` to `to` (both absolute), with `/` separators.
pub(crate) fn relative_path(from: &Path, to: &Path) -> String {
    let from: Vec<_> = from.components().collect();
    let to: Vec<_> = to.components().collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> = Vec::new();
    for _ in common..from.len() {
        parts.push("..".into());
    }
    for c in &to[common..] {
        parts.push(c.as_os_str().to_string_lossy().into_owned());
    }
    if parts.is_empty() {
        ".".into()
    } else {
        parts.join("/")
    }
}

/// A file-safe id fragment: lower-case ASCII letters, digits and `-`.
pub(crate) fn id_fragment(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    let trimmed = out.trim_matches('-');
    if trimmed.is_empty() {
        "doc".into()
    } else {
        trimmed.to_string()
    }
}

/// Where a link inside a multi-document output points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LinkTarget {
    /// A heading (or the top of a document) inside this output: the full target id.
    Internal(String),
    /// Anything else, left as written.
    External,
    /// An anchor that does not exist in the output.
    Dangling,
}

/// Resolves `#slug` and `<doc>.md#slug` links between the documents of one output.
pub(crate) struct Anchors {
    /// Prefix ids with the document name (several documents share the output).
    prefixed: bool,
    docs: HashMap<String, HashSet<String>>,
}

impl Anchors {
    pub(crate) fn new(sources: &[Source<'_>], prefixed: bool) -> Self {
        let docs = sources
            .iter()
            .map(|s| {
                let anchors = s
                    .document
                    .anchors()
                    .into_iter()
                    .map(str::to_string)
                    .collect();
                (s.name.to_string(), anchors)
            })
            .collect();
        Self { prefixed, docs }
    }

    /// The id of the element for the top of a document.
    pub(crate) fn doc_id(&self, doc: &str) -> String {
        format!("doc-{}", id_fragment(doc))
    }

    /// The output id of heading `slug` in document `doc`.
    pub(crate) fn heading_id(&self, doc: &str, slug: &str) -> String {
        if self.prefixed {
            format!("{}-{}", id_fragment(doc), slug)
        } else {
            slug.to_string()
        }
    }

    pub(crate) fn resolve(&self, current: &str, dest: &str) -> LinkTarget {
        if let Some(slug) = dest.strip_prefix('#') {
            let slug = percent_decode(slug);
            return match self.docs.get(current) {
                Some(anchors) if anchors.contains(&slug) => {
                    LinkTarget::Internal(self.heading_id(current, &slug))
                }
                _ => LinkTarget::Dangling,
            };
        }
        if has_scheme(dest) {
            return LinkTarget::External;
        }
        let (path, fragment) = match dest.split_once('#') {
            Some((p, f)) => (p, Some(f)),
            None => (dest, None),
        };
        let path = path.strip_prefix("./").unwrap_or(path);
        let Some(name) = path.strip_suffix(".md") else {
            return LinkTarget::External;
        };
        let Some(anchors) = self.docs.get(name) else {
            return LinkTarget::External;
        };
        match fragment {
            None | Some("") => LinkTarget::Internal(self.doc_id(name)),
            Some(slug) => {
                let slug = percent_decode(slug);
                if anchors.contains(&slug) {
                    LinkTarget::Internal(self.heading_id(name, &slug))
                } else {
                    LinkTarget::Dangling
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths() {
        assert_eq!(
            relative_path(Path::new("/a/b"), Path::new("/a/b/diagrams/x.svg")),
            "diagrams/x.svg"
        );
        assert_eq!(
            relative_path(Path::new("/a/b"), Path::new("/a/c/x.svg")),
            "../c/x.svg"
        );
        assert_eq!(relative_path(Path::new("/a"), Path::new("/a")), ".");
    }

    #[test]
    fn local_paths_resolve_lexically() {
        assert_eq!(
            resolve_local(
                Path::new("/c/docs"),
                "./diagrams/../diagrams/ring%20one.svg"
            ),
            PathBuf::from("/c/docs/diagrams/ring one.svg")
        );
    }

    #[test]
    fn remote_and_scheme_detection() {
        assert!(is_remote("https://example.com/x.svg"));
        assert!(is_remote("//cdn.example.com/x.js"));
        assert!(!is_remote("diagrams/x.svg"));
        assert!(has_scheme("mailto:someone@example.com"));
        assert!(!has_scheme("guide.md#x"));
    }

    #[test]
    fn languages_map_to_bundled_syntaxes() {
        for lang in [
            "rust",
            "rs",
            "ts",
            "typescript",
            "toml",
            "json",
            "sh",
            "console",
        ] {
            assert!(find_syntax(Some(lang)).is_some(), "{lang}");
        }
        assert!(find_syntax(Some("text")).is_none());
        assert!(find_syntax(None).is_none());
    }

    #[test]
    fn ids_are_safe() {
        assert_eq!(id_fragment("Hints/M1 1"), "hints-m1-1");
        assert_eq!(id_fragment("***"), "doc");
    }
}
