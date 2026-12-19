//! The languages of the interface. English texts are the keys of the other languages.
use std::collections::HashMap;
use std::fmt::Display;
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    Ru,
    Es,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Noun {
    Item,
    File,
    Folder,
    Archive,
    Error,
}

type Table = HashMap<&'static str, &'static str>;

static RU: LazyLock<Table> = LazyLock::new(|| read(include_str!("../assets/lang/ru.txt")));
static ES: LazyLock<Table> = LazyLock::new(|| read(include_str!("../assets/lang/es.txt")));

#[cfg(not(test))]
static CURRENT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

// Tests run side by side, so each one has a language of its own.
#[cfg(test)]
thread_local!(static CURRENT: std::cell::Cell<Lang> = const { std::cell::Cell::new(Lang::En) });

/// Lines of "English = translation"; a line break inside a text is written as \n.
fn read(text: &'static str) -> Table {
    text.lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once(" = "))
        .map(|(from, to)| {
            if from.contains("\\n") || to.contains("\\n") {
                let line = |s: &str| -> &'static str { Box::leak(s.replace("\\n", "\n").into_boxed_str()) };
                (line(from), line(to))
            } else {
                (from, to)
            }
        })
        .collect()
}

#[cfg(not(test))]
pub fn current() -> Lang {
    match CURRENT.load(std::sync::atomic::Ordering::Relaxed) {
        1 => Lang::Ru,
        2 => Lang::Es,
        _ => Lang::En,
    }
}

#[cfg(test)]
pub fn current() -> Lang {
    CURRENT.get()
}

/// Switches to "en", "ru", "es", or with "auto" to the language of the system.
pub fn choose(setting: &str) {
    let name = if setting == "auto" { system() } else { setting.to_string() };
    let lang = match name.get(..2) {
        Some("ru") => Lang::Ru,
        Some("es") => Lang::Es,
        _ => Lang::En,
    };
    #[cfg(not(test))]
    CURRENT.store(lang as u8, std::sync::atomic::Ordering::Relaxed);
    #[cfg(test)]
    CURRENT.set(lang);
}

fn system() -> String {
    if cfg!(test) {
        return "en".into();
    }
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|v| !v.is_empty())
        .unwrap_or_default()
}

pub fn tr<'a>(text: &'a str) -> &'a str {
    let table = match current() {
        Lang::En => return text,
        Lang::Ru => &RU,
        Lang::Es => &ES,
    };
    table.get(text).copied().unwrap_or(text)
}

/// Puts the values into the braces of a text, in order.
pub fn fill(template: &str, values: &[&dyn Display]) -> String {
    let mut out = String::new();
    let mut values = values.iter();
    let mut parts = template.split("{}");
    out.push_str(parts.next().unwrap_or_default());
    for part in parts {
        if let Some(value) = values.next() {
            out.push_str(&value.to_string());
        }
        out.push_str(part);
    }
    out
}

/// A text in the language of the interface, with values for its braces.
#[macro_export]
macro_rules! t {
    ($text:literal) => { $crate::i18n::tr($text) };
    ($text:literal, $($value:expr),+ $(,)?) => {
        $crate::i18n::fill($crate::i18n::tr($text), &[$(&$value as &dyn std::fmt::Display),+])
    };
}

/// "1 file", "5 files", with the word forms of the language.
pub fn count(number: usize, noun: Noun) -> String {
    let forms: [&str; 3] = match (current(), noun) {
        (Lang::En, Noun::Item) => ["item", "items", "items"],
        (Lang::En, Noun::File) => ["file", "files", "files"],
        (Lang::En, Noun::Folder) => ["folder", "folders", "folders"],
        (Lang::En, Noun::Archive) => ["archive", "archives", "archives"],
        (Lang::En, Noun::Error) => ["error", "errors", "errors"],
        (Lang::Ru, Noun::Item) => ["объект", "объекта", "объектов"],
        (Lang::Ru, Noun::File) => ["файл", "файла", "файлов"],
        (Lang::Ru, Noun::Folder) => ["папка", "папки", "папок"],
        (Lang::Ru, Noun::Archive) => ["архив", "архива", "архивов"],
        (Lang::Ru, Noun::Error) => ["ошибка", "ошибки", "ошибок"],
        (Lang::Es, Noun::Item) => ["elemento", "elementos", "elementos"],
        (Lang::Es, Noun::File) => ["archivo", "archivos", "archivos"],
        (Lang::Es, Noun::Folder) => ["carpeta", "carpetas", "carpetas"],
        (Lang::Es, Noun::Archive) => ["archivo comprimido", "archivos comprimidos", "archivos comprimidos"],
        (Lang::Es, Noun::Error) => ["error", "errores", "errores"],
    };
    let form = match current() {
        Lang::Ru => match (number % 10, number % 100) {
            (1, n) if n != 11 => 0,
            (2..=4, n) if !(12..=14).contains(&n) => 1,
            _ => 2,
        },
        _ => usize::from(number != 1),
    };
    format!("{number} {}", forms[form])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// Every text given to `t!` in the sources.
    fn texts() -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut dirs = vec![std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/src"))];
        while let Some(dir) = dirs.pop() {
            for item in std::fs::read_dir(dir).unwrap().flatten() {
                let path = item.path();
                if path.is_dir() {
                    dirs.push(path);
                    continue;
                }
                if path.ends_with("i18n.rs") {
                    continue;
                }
                let source = std::fs::read_to_string(path).unwrap();
                for (at, _) in source.match_indices("t!(") {
                    if source[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let Some(rest) = source[at + 3..].trim_start().strip_prefix('"') else { continue };
                    let mut text = String::new();
                    let mut chars = rest.chars();
                    while let Some(c) = chars.next() {
                        match c {
                            '"' => break,
                            '\\' => match chars.next() {
                                Some('n') => text.push('\n'),
                                Some(c) => text.push(c),
                                None => {}
                            },
                            c => text.push(c),
                        }
                    }
                    found.insert(text);
                }
            }
        }
        for (_, _, title, group, _) in crate::keys::ACTIONS {
            found.insert(title.to_string());
            found.insert(group.to_string());
        }
        found
    }

    #[test]
    fn everything_is_translated() {
        let texts = texts();
        assert!(texts.len() > 150, "{}", texts.len());
        let mut problems = Vec::new();
        for (name, table) in [("ru", &*RU), ("es", &*ES)] {
            for text in &texts {
                match table.get(text.as_str()) {
                    None => problems.push(format!("{name}: {text:?} is missing")),
                    Some(to) if to.matches("{}").count() != text.matches("{}").count() => {
                        problems.push(format!("{name}: {text:?} has other values"));
                    }
                    _ => {}
                }
            }
            for text in table.keys().filter(|t| !texts.contains(**t)) {
                problems.push(format!("{name}: {text:?} is not used"));
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn counts_and_values() {
        assert_eq!(count(1, Noun::Item), "1 item");
        assert_eq!(fill("{} of {}", &[&1, &"{}"]), "1 of {}");
        choose("ru_RU.UTF-8");
        let words: Vec<_> = [1, 3, 5, 11, 21, 112].iter().map(|n| count(*n, Noun::File)).collect();
        assert_eq!(words, ["1 файл", "3 файла", "5 файлов", "11 файлов", "21 файл", "112 файлов"]);
        choose("auto");
        assert_eq!(count(2, Noun::File), "2 files");
    }
}
