//! New names for many files at once.
use crate::entry::Entry;
use crate::ops::stem_len;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq)]
pub struct Pattern {
    /// Text with {name}, {n}, {date} and {ext}; more letters n give the number leading zeros.
    pub template: String,
    pub find: String,
    pub replace: String,
    pub start: String,
}

impl Default for Pattern {
    fn default() -> Self {
        Self { template: "{name}".into(), find: String::new(), replace: String::new(), start: "1".into() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    Name,
    Taken,
}

impl Pattern {
    pub fn apply(&self, entry: &Entry, index: usize) -> String {
        let split = if entry.dir { entry.name.len() } else { stem_len(&entry.name) };
        let (stem, ext) = entry.name.split_at(split);
        let stem = if self.find.is_empty() { stem.to_string() } else { stem.replace(&self.find, &self.replace) };
        let number = self.start.trim().parse::<usize>().unwrap_or(1) + index;
        let mut out = String::new();
        let mut rest = self.template.as_str();
        let mut own_ext = false;
        while let Some(at) = rest.find('{') {
            out.push_str(&rest[..at]);
            rest = &rest[at..];
            let Some(end) = rest.find('}') else { break };
            match &rest[1..end] {
                "name" => out.push_str(&stem),
                "ext" => {
                    out.push_str(ext.trim_start_matches('.'));
                    own_ext = true;
                }
                "date" => out.push_str(&date(entry.mtime)),
                n if !n.is_empty() && n.chars().all(|c| c == 'n') => {
                    out.push_str(&format!("{number:0width$}", width = n.len()));
                }
                _ => {
                    out.push('{');
                    rest = &rest[1..];
                    continue;
                }
            }
            rest = &rest[end + 1..];
        }
        out.push_str(rest);
        if !own_ext {
            out.push_str(ext);
        }
        out
    }

    /// The new path of every file, and what is wrong with it.
    pub fn plan(&self, entries: &[Arc<Entry>]) -> Vec<(PathBuf, PathBuf, Option<Problem>)> {
        let sources: HashSet<_> = entries.iter().map(|e| &e.path).collect();
        let names: Vec<_> = entries.iter().enumerate().map(|(i, e)| self.apply(e, i)).collect();
        let targets: Vec<_> = entries.iter().zip(&names).map(|(e, n)| e.path.with_file_name(n)).collect();
        let mut seen = HashSet::new();
        let twice: HashSet<_> = targets.iter().filter(|t| !seen.insert(*t)).collect();
        entries
            .iter()
            .zip(&names)
            .zip(&targets)
            .map(|((entry, name), target)| {
                let bad = name.trim().is_empty() || name.contains('/') || name == "." || name == ".." || name.len() > 255;
                let problem = if bad {
                    Some(Problem::Name)
                } else if twice.contains(target)
                    || (!sources.contains(target) && std::fs::symlink_metadata(target).is_ok())
                {
                    Some(Problem::Taken)
                } else {
                    None
                };
                let target = if bad { entry.path.clone() } else { target.clone() };
                (entry.path.clone(), target, problem)
            })
            .collect()
    }
}

fn date(seconds: i64) -> String {
    use chrono::{Local, TimeZone};
    Local.timestamp_opt(seconds, 0).single().map(|t| t.format("%Y-%m-%d").to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns() {
        let dir = tempfile::tempdir().unwrap();
        let make = |name: &str| {
            std::fs::write(dir.path().join(name), "").unwrap();
            Arc::new(Entry::read(dir.path().join(name)).unwrap())
        };
        let files = [make("IMG 1.jpg"), make("IMG 2.tar.gz"), make("b")];
        let names = |p: &Pattern| files.iter().enumerate().map(|(i, f)| p.apply(f, i)).collect::<Vec<_>>();
        let mut pattern = Pattern { find: "IMG".into(), replace: "Sea".into(), ..Default::default() };
        assert_eq!(names(&pattern), ["Sea 1.jpg", "Sea 2.tar.gz", "b"]);
        pattern.template = "{nnn} {name} {x}{n".into();
        pattern.start = "9".into();
        assert_eq!(names(&pattern), ["009 Sea 1 {x}{n.jpg", "010 Sea 2 {x}{n.tar.gz", "011 b {x}{n"]);
        pattern.template = "{n}.{ext}".into();
        assert_eq!(names(&pattern)[0], "9.jpg");

        make("taken");
        let problems = |template: &str| {
            let pattern = Pattern { template: template.into(), ..Default::default() };
            pattern.plan(&files).into_iter().map(|p| p.2).collect::<Vec<_>>()
        };
        assert_eq!(problems("{name}"), [None; 3]);
        assert_eq!(problems("a/{n}"), [Some(Problem::Name); 3]);
        assert_eq!(problems("taken"), [None, None, Some(Problem::Taken)]);
        let same = [files[2].clone(), files[2].clone()];
        assert!(Pattern::default().plan(&same).iter().all(|p| p.2 == Some(Problem::Taken)));
    }
}
