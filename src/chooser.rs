//! Choosing files for other programs.
use crate::entry::Entry;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Holds the request when the app is started with --choose.
pub const REQUEST: &str = "KAMINA_REQUEST";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Request {
    pub title: String,
    pub accept: Option<String>,
    pub save: bool,
    pub multiple: bool,
    pub directory: bool,
    pub folder: Option<PathBuf>,
    pub name: Option<String>,
    /// Names of files that will all be saved into one folder.
    pub files: Vec<String>,
    /// A label with glob patterns (0) and media types (1).
    pub filters: Vec<(String, Vec<(u32, String)>)>,
    pub filter: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    pub paths: Vec<PathBuf>,
    pub filter: usize,
}

pub struct Chooser {
    pub request: Request,
    pub filter: usize,
    pub name: String,
    pub reply: Option<Reply>,
}

impl Chooser {
    pub fn new(request: Request) -> Self {
        Self { filter: request.filter, name: request.name.clone().unwrap_or_default(), reply: None, request }
    }

    /// Whether the answer is a folder and not files.
    pub fn folders(&self) -> bool {
        self.request.directory || !self.request.files.is_empty()
    }

    pub fn shows(&self, entry: &Entry) -> bool {
        if entry.dir {
            return true;
        }
        if self.folders() {
            return false;
        }
        self.request.filters.get(self.filter).is_none_or(|(_, rules)| {
            rules.iter().any(|(kind, rule)| match kind {
                0 => glob(&rule.to_lowercase(), &entry.key),
                _ => match rule.strip_suffix("/*") {
                    Some(top) => entry.mime.split('/').next() == Some(top),
                    None => entry.mime == rule,
                },
            })
        })
    }

    pub fn accept(&self) -> String {
        let label = self.request.accept.as_deref().unwrap_or_default().replace('_', "");
        if !label.is_empty() {
            label
        } else if self.request.save || !self.request.files.is_empty() {
            crate::t!("Save").into()
        } else if self.request.directory {
            crate::t!("Select").into()
        } else {
            crate::t!("Open").into()
        }
    }
}

/// Matches `*`, `?` and sets like `[a-z]`.
pub fn glob(pattern: &str, text: &str) -> bool {
    fn set(pattern: &[char], c: char) -> Option<(bool, usize)> {
        let end = pattern.iter().skip(2).position(|p| *p == ']')? + 2;
        let body = &pattern[1..end];
        let (body, wanted) = match body {
            ['!' | '^', rest @ ..] => (rest, false),
            _ => (body, true),
        };
        let mut found = false;
        let mut at = 0;
        while at < body.len() {
            if at + 2 < body.len() && body[at + 1] == '-' {
                found |= (body[at]..=body[at + 2]).contains(&c);
                at += 3;
            } else {
                found |= body[at] == c;
                at += 1;
            }
        }
        Some((found == wanted, end + 1))
    }
    let (pattern, text): (Vec<char>, Vec<char>) = (pattern.chars().collect(), text.chars().collect());
    let (mut p, mut t) = (0, 0);
    let mut star = None;
    while t < text.len() {
        let step = match pattern.get(p) {
            Some('*') => {
                star = Some((p, t));
                p += 1;
                continue;
            }
            Some('?') => Some(1),
            Some('[') => match set(&pattern[p..], text[t]) {
                Some((fits, length)) => fits.then_some(length),
                None => (text[t] == '[').then_some(1),
            },
            Some(c) => (*c == text[t]).then_some(1),
            None => None,
        };
        match (step, star) {
            (Some(length), _) => {
                p += length;
                t += 1;
            }
            (None, Some((at, from))) => {
                star = Some((at, from + 1));
                p = at + 1;
                t = from + 1;
            }
            (None, None) => return false,
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn globs() {
        for (pattern, text, fits) in [
            ("*.png", "a.png", true),
            ("*.png", "a.png.txt", false),
            ("*", "", true),
            ("a*b*c", "a--b--b-c", true),
            ("*.[pq][a-n]g", "x.png", true),
            ("*.[!p]ng", "x.png", false),
            ("[x", "[x", true),
            ("?.c", "é.c", true),
            ("", "a", false),
        ] {
            assert_eq!(glob(pattern, text), fits, "{pattern} {text}");
        }
    }
}
