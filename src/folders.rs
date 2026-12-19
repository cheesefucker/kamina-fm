//! Chooses pictures for folders: by what they are called and by what is in them.
use crate::entry::{Category, category, mime_for};
use crate::symbols::SYMBOLS;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// How many names are looked at in a folder.
const SAMPLE: usize = 300;
const MAX_FOUND: usize = 20_000;

pub struct Glyph {
    pub name: &'static str,
    pub path: &'static str,
    brand: bool,
}

/// Pictures that are only used for folders.
static GLYPHS: LazyLock<Vec<Glyph>> = LazyLock::new(|| {
    include_str!("../assets/glyphs.txt")
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| {
            let mut parts = l.splitn(3, ' ');
            let (kind, name, path) = (parts.next()?, parts.next()?, parts.next()?);
            Some(Glyph { name, path, brand: kind == "brand" })
        })
        .collect()
});

pub fn outline(name: &str) -> Option<&'static str> {
    GLYPHS.binary_search_by(|g| g.name.cmp(name)).ok().map(|i| GLYPHS[i].path)
}

/// How much a word in a name says about the folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Weight {
    Weak,
    Usual,
    Brand,
}

#[derive(Default)]
struct Names {
    /// Pictures for whole names.
    whole: HashMap<&'static str, &'static str>,
    /// Pictures for words inside of names.
    words: HashMap<&'static str, (Weight, &'static str)>,
    /// What each picture is found by in the list.
    keys: HashMap<&'static str, String>,
}

static NAMES: LazyLock<Names> = LazyLock::new(|| {
    let mut names = Names::default();
    let mut weight = Weight::Usual;
    for line in include_str!("../assets/folders.txt").lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        match line {
            "[symbols]" => weight = Weight::Usual,
            "[brands]" => weight = Weight::Brand,
            "[weak]" => weight = Weight::Weak,
            _ => {
                let Some((glyph, list)) = line.split_once(':') else { continue };
                let keys = names.keys.entry(glyph).or_default();
                keys.push_str(&list.replace('=', ""));
                for word in list.split_whitespace() {
                    let whole = word.strip_prefix('=');
                    names.whole.entry(whole.unwrap_or(word)).or_insert(glyph);
                    if whole.is_none() {
                        names.words.entry(word).or_insert((weight, glyph));
                    }
                }
            }
        }
    }
    names
});

/// Parts of the system that mean something else than folders with the same name elsewhere.
const SYSTEM: &[(&str, &str)] = &[
    ("/", "drive"),
    ("/boot", "power_settings_new"),
    ("/dev", "usb"),
    ("/home", "group"),
    ("/media", "usb"),
    ("/mnt", "drive"),
    ("/proc", "memory"),
    ("/root", "admin_panel_settings"),
    ("/run", "bolt"),
    ("/sys", "memory"),
    ("/usr", "apps"),
    ("/usr/share", "folder_shared"),
    ("/usr/src", "code"),
    ("/var", "database"),
];

/// Files that tell what kind of project a folder is, the most telling first.
/// A name that starts with `*` is an ending.
const MARKERS: &[(&str, &str)] = &[
    ("ProjectSettings", "unity"),
    ("package.json.meta", "unity"),
    ("*.asmdef", "unity"),
    ("*.uproject", "unrealengine"),
    ("project.godot", "godotengine"),
    ("*.gmx", "gamemaker"),
    ("*.yyp", "gamemaker"),
    ("*.kicad_pro", "kicad"),
    ("platformio.ini", "platformio"),
    ("*.ino", "arduino"),
    ("PKGBUILD", "archlinux"),
    ("flake.nix", "nixos"),
    ("pubspec.yaml", "flutter"),
    ("tauri.conf.json", "tauri"),
    ("src-tauri", "tauri"),
    ("Cargo.toml", "rust"),
    ("go.mod", "go"),
    ("*.xcodeproj", "xcode"),
    ("*.xcworkspace", "xcode"),
    ("Package.swift", "swift"),
    ("AndroidManifest.xml", "android"),
    ("*.sln", "dotnet"),
    ("*.slnx", "dotnet"),
    ("*.csproj", "dotnet"),
    ("*.fsproj", "dotnet"),
    ("build.zig", "zig"),
    ("mix.exs", "elixir"),
    ("stack.yaml", "haskell"),
    ("*.cabal", "haskell"),
    ("build.sbt", "scala"),
    ("dune-project", "ocaml"),
    ("Project.toml", "julia"),
    ("*.nimble", "nim"),
    ("*.rockspec", "lua"),
    ("project.clj", "clojure"),
    ("Gemfile", "ruby"),
    ("artisan", "laravel"),
    ("wp-config.php", "wordpress"),
    ("wp-content", "wordpress"),
    ("composer.json", "php"),
    ("manage.py", "django"),
    ("next.config.*", "nextdotjs"),
    ("nuxt.config.*", "nuxt"),
    ("svelte.config.*", "svelte"),
    ("astro.config.*", "astro"),
    ("angular.json", "angular"),
    ("foundry.toml", "solidity"),
    ("deno.json", "deno"),
    ("bun.lock", "bun"),
    ("bun.lockb", "bun"),
    ("pyproject.toml", "python"),
    ("requirements.txt", "python"),
    ("setup.py", "python"),
    ("pyvenv.cfg", "python"),
    ("Pipfile", "python"),
    ("tsconfig.json", "typescript"),
    ("package.json", "nodedotjs"),
    ("pom.xml", "apachemaven"),
    ("settings.gradle", "gradle"),
    ("settings.gradle.kts", "gradle"),
    ("build.gradle", "gradle"),
    ("build.gradle.kts", "gradle"),
    ("CMakeLists.txt", "cmake"),
    ("meson.build", "cplusplus"),
    ("Chart.yaml", "helm"),
    ("*.tf", "terraform"),
    ("ansible.cfg", "ansible"),
    ("docker-compose.yml", "docker"),
    ("docker-compose.yaml", "docker"),
    ("compose.yml", "docker"),
    ("compose.yaml", "docker"),
    ("Dockerfile", "docker"),
    ("Vagrantfile", "vagrant"),
    (".obsidian", "obsidian"),
    ("drive_c", "wine"),
    ("steamapps", "steam"),
    ("Makefile", "construction"),
    ("index.html", "html5"),
    ("DCIM", "photo_camera"),
    (".git", "git"),
];

/// Files that say more than their category.
const ENDINGS: &[(&str, &str)] = &[
    ("rs", "rust"),
    ("py", "python"),
    ("ipynb", "jupyter"),
    ("js", "javascript"),
    ("mjs", "javascript"),
    ("ts", "typescript"),
    ("jsx", "react"),
    ("tsx", "react"),
    ("vue", "vuedotjs"),
    ("svelte", "svelte"),
    ("css", "css"),
    ("scss", "sass"),
    ("html", "html5"),
    ("go", "go"),
    ("java", "openjdk"),
    ("class", "openjdk"),
    ("jar", "openjdk"),
    ("kt", "kotlin"),
    ("cs", "dotnet"),
    ("dll", "dotnet"),
    ("cpp", "cplusplus"),
    ("cc", "cplusplus"),
    ("hpp", "cplusplus"),
    ("c", "c"),
    ("h", "c"),
    ("php", "php"),
    ("rb", "ruby"),
    ("swift", "swift"),
    ("dart", "dart"),
    ("lua", "lua"),
    ("zig", "zig"),
    ("hs", "haskell"),
    ("ex", "elixir"),
    ("exs", "elixir"),
    ("jl", "julia"),
    ("r", "r"),
    ("pl", "perl"),
    ("sh", "terminal"),
    ("bash", "gnubash"),
    ("zsh", "zsh"),
    ("fish", "fishshell"),
    ("el", "gnuemacs"),
    ("vim", "vim"),
    ("nix", "nixos"),
    ("qml", "qt"),
    ("sol", "solidity"),
    ("tf", "terraform"),
    ("gd", "godotengine"),
    ("tscn", "godotengine"),
    ("unity", "unity"),
    ("prefab", "unity"),
    ("asset", "unity"),
    ("unitypackage", "unity"),
    ("uasset", "unrealengine"),
    ("umap", "unrealengine"),
    ("blend", "blender"),
    ("blend1", "blender"),
    ("fbx", "view_in_ar"),
    ("obj", "view_in_ar"),
    ("glb", "view_in_ar"),
    ("gltf", "view_in_ar"),
    ("stl", "deployed_code"),
    ("3mf", "deployed_code"),
    ("gcode", "deployed_code"),
    ("step", "architecture"),
    ("dwg", "architecture"),
    ("dxf", "architecture"),
    ("fcstd", "freecad"),
    ("kra", "krita"),
    ("xcf", "gimp"),
    ("kdenlive", "kdenlive"),
    ("psd", "brush"),
    ("fig", "figma"),
    ("shader", "gradient"),
    ("glsl", "gradient"),
    ("hlsl", "gradient"),
    ("svg", "category"),
    ("ico", "category"),
    ("pdf", "picture_as_pdf"),
    ("epub", "auto_stories"),
    ("fb2", "auto_stories"),
    ("mobi", "auto_stories"),
    ("djvu", "auto_stories"),
    ("cbz", "import_contacts"),
    ("cbr", "import_contacts"),
    ("xlsx", "table_chart"),
    ("xls", "table_chart"),
    ("ods", "table_chart"),
    ("csv", "table_chart"),
    ("pptx", "slideshow"),
    ("ppt", "slideshow"),
    ("odp", "slideshow"),
    ("tex", "latex"),
    ("md", "edit_note"),
    ("srt", "subtitles"),
    ("ass", "subtitles"),
    ("m3u", "queue_music"),
    ("m3u8", "queue_music"),
    ("mid", "piano"),
    ("sf2", "piano"),
    ("torrent", "download"),
    ("iso", "save_as"),
    ("img", "save_as"),
    ("qcow2", "computer"),
    ("vdi", "computer"),
    ("vmdk", "computer"),
    ("apk", "android"),
    ("deb", "package_2"),
    ("rpm", "package_2"),
    ("appimage", "appimage"),
    ("flatpakref", "flatpak"),
    ("desktop", "apps"),
    ("gguf", "neurology"),
    ("safetensors", "neurology"),
    ("ckpt", "neurology"),
    ("onnx", "neurology"),
    ("pt", "neurology"),
    ("db", "database"),
    ("sqlite", "database"),
    ("sqlite3", "database"),
    ("sql", "database"),
    ("json", "data_object"),
    ("xml", "data_object"),
    ("yaml", "settings"),
    ("yml", "settings"),
    ("toml", "settings"),
    ("ini", "settings"),
    ("conf", "settings"),
    ("cfg", "settings"),
    ("service", "settings"),
    ("log", "table_rows"),
    ("gpx", "map"),
    ("kml", "map"),
    ("ics", "calendar"),
    ("vcf", "contact_page"),
    ("eml", "mail"),
    ("pem", "key"),
    ("crt", "key"),
    ("key", "key"),
    ("pub", "key"),
    ("gpg", "gnuprivacyguard"),
    ("kdbx", "keepassxc"),
    ("ovpn", "openvpn"),
    ("exe", "window"),
    ("msi", "window"),
    ("nes", "sports_esports"),
    ("gba", "sports_esports"),
    ("nds", "sports_esports"),
    ("sfc", "sports_esports"),
    ("cr2", "photo_camera"),
    ("nef", "photo_camera"),
    ("arw", "photo_camera"),
    ("dng", "photo_camera"),
];

/// Splits "myPhotos_2024" into "my", "photos" and "2024".
fn words(name: &str) -> Vec<String> {
    let mut list = vec![String::new()];
    let mut before = ' ';
    let mut chars = name.chars().peekable();
    while let Some(c) = chars.next() {
        let hump = c.is_uppercase()
            && (before.is_lowercase() || (before.is_uppercase() && chars.peek().is_some_and(|n| n.is_lowercase())));
        if (!c.is_alphanumeric() && c != '+') || hump {
            list.push(String::new());
        }
        if c.is_alphanumeric() || c == '+' {
            list.last_mut().unwrap().extend(c.to_lowercase());
        }
        before = c;
    }
    list.retain(|w| !w.is_empty());
    list
}

fn number(word: &str) -> Option<u32> {
    word.parse().ok()
}

/// "2024", "2024-05" and "31.12.2024".
fn is_date(words: &[String]) -> bool {
    let year = |w: &String| w.len() == 4 && number(w).is_some_and(|n| (1900..2100).contains(&n));
    let small = |w: &String| w.len() <= 2 && number(w).is_some_and(|n| (1..=31).contains(&n));
    match words {
        [one] if one.len() == 8 => {
            let part = |at: std::ops::Range<usize>| one.get(at).and_then(number).unwrap_or(0);
            (1900..2100).contains(&part(0..4)) && (1..=12).contains(&part(4..6)) && (1..=31).contains(&part(6..8))
        }
        [first, rest @ ..] if year(first) => rest.len() <= 2 && rest.iter().all(small),
        [rest @ .., last] if year(last) => rest.len() <= 2 && rest.iter().all(small),
        _ => false,
    }
}

/// "S01" and "Season 1" are handled by the names, this is for the short form.
fn is_season(word: &str) -> bool {
    word.strip_prefix('s').is_some_and(|n| (1..=2).contains(&n.len()) && number(n).is_some())
}

/// What a name tells, and whether the whole name is known.
fn by_name(name: &str) -> Option<(&'static str, bool)> {
    let parts = words(name);
    let joined = parts.concat();
    if let Some(glyph) = NAMES.whole.get(joined.as_str()) {
        return Some((glyph, true));
    }
    if is_date(&parts) {
        return Some(("calendar", true));
    }
    if let [one] = parts.as_slice()
        && is_season(one)
    {
        return Some(("live_tv", true));
    }
    // "python3.12" and "Blender 4.2"
    let bare = joined.trim_end_matches(|c: char| c.is_ascii_digit());
    if let Some(glyph) = NAMES.whole.get(bare).filter(|_| bare.chars().count() > 1) {
        return Some((glyph, true));
    }
    let mut best: Option<(Weight, usize, &'static str)> = None;
    for from in 0..parts.len() {
        for to in (from + 1..=parts.len().min(from + 3)).rev() {
            let part = parts[from..to].concat();
            let found = NAMES.words.get(part.as_str()).or_else(|| {
                let bare = part.trim_end_matches(|c: char| c.is_ascii_digit());
                NAMES.words.get(bare).filter(|_| bare.chars().count() > 1)
            });
            let Some((weight, glyph)) = found else { continue };
            // The last word names the thing in English, "photos backup", and the first one in Russian and Spanish.
            let later = best.is_none_or(|b| (*weight, to - from) > (b.0, b.1) || (*weight == b.0 && name.is_ascii()));
            if later {
                best = Some((*weight, to - from, *glyph));
            }
            break;
        }
    }
    best.map(|(_, _, glyph)| (glyph, false))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Content {
    /// A file that only one kind of project has.
    Project(&'static str),
    /// What most of the files are.
    Most(&'static str),
}

fn marks(pattern: &str, name: &str) -> bool {
    match (pattern.strip_prefix('*'), pattern.strip_suffix('*')) {
        (Some(end), _) => name.len() > end.len() && name.ends_with(end),
        (_, Some(start)) => name.starts_with(start),
        _ => name == pattern,
    }
}

fn file_glyph(name: &str) -> Option<&'static str> {
    let ending = name.rsplit_once('.').map(|(_, e)| e.to_lowercase());
    if let Some(found) = ending.and_then(|e| ENDINGS.iter().find(|x| x.0 == e)) {
        return Some(found.1);
    }
    Some(match category(mime_for(name, false)) {
        Category::Image => "pictures",
        Category::Video => "videos",
        Category::Audio => "music",
        Category::Archive => "archive",
        Category::Document => "documents",
        Category::Code => "code",
        Category::Font => "font",
        Category::Program => "apps",
        Category::Text => "text",
        Category::Other => return None,
    })
}

/// The picture that more than half of the votes are for.
fn most(votes: &[Option<&'static str>]) -> Option<&'static str> {
    let mut counts: HashMap<&'static str, usize> = HashMap::new();
    for glyph in votes.iter().flatten() {
        *counts.entry(glyph).or_default() += 1;
    }
    counts.into_iter().find(|(_, n)| n * 2 > votes.len()).map(|(glyph, _)| glyph)
}

/// Network drives answer slowly, and some folders start something when they are read.
fn is_slow(path: &Path) -> bool {
    const SLOW: [u32; 7] = [0x6969, 0x517B, 0xFF53_4D42, 0xFE53_4D42, 0x6573_5546, 0x0187, 0x00C3_6400];
    if ["/proc", "/sys", "/dev"].iter().any(|p| path.starts_with(p)) {
        return true;
    }
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return true };
    let mut info: libc::statfs = unsafe { std::mem::zeroed() };
    let read = unsafe { libc::statfs(path.as_ptr(), &mut info) } == 0;
    !read || SLOW.contains(&(info.f_type as u32))
}

/// Looks at the names inside of a folder, without opening any file.
pub fn look_into(path: &Path) -> Option<Content> {
    // Asks the parent first, because a folder may itself be where a slow drive is mounted.
    if path.parent().is_some_and(is_slow) || is_slow(path) {
        return None;
    }
    let (mut files, mut dirs) = (Vec::new(), Vec::new());
    for item in std::fs::read_dir(path).ok()?.flatten().take(SAMPLE) {
        let name = item.file_name().to_string_lossy().to_string();
        let dir = item.file_type().is_ok_and(|t| t.is_dir());
        if dir { dirs.push(name) } else { files.push(name) }
    }
    let all: Vec<&String> = files.iter().chain(&dirs).collect();
    if let Some((_, glyph)) = MARKERS.iter().find(|(pattern, _)| all.iter().any(|name| marks(pattern, name))) {
        return Some(Content::Project(glyph));
    }
    files.retain(|n| !n.starts_with('.'));
    dirs.retain(|n| !n.starts_with('.'));
    if files.is_empty() {
        let votes: Vec<_> = dirs.iter().map(|n| by_name(n).map(|f| f.0)).collect();
        return most(&votes).filter(|_| votes.len() > 1).map(Content::Most);
    }
    let votes: Vec<_> = files.iter().map(|n| file_glyph(n)).collect();
    most(&votes).map(Content::Most)
}

/// What is known about the folders that were shown.
#[derive(Default)]
pub struct Folders {
    names: RefCell<HashMap<String, Option<(&'static str, bool)>>>,
    found: HashMap<PathBuf, (i64, Option<Content>)>,
    busy: HashSet<PathBuf>,
}

impl Folders {
    fn named(&self, name: &str) -> Option<(&'static str, bool)> {
        if let Some(known) = self.names.borrow().get(name) {
            return *known;
        }
        let found = by_name(name);
        let mut names = self.names.borrow_mut();
        if names.len() > MAX_FOUND {
            names.clear();
        }
        names.insert(name.to_string(), found);
        found
    }

    pub fn guess(&self, path: &Path, name: &str) -> Option<&'static str> {
        if let Some((_, glyph)) = SYSTEM.iter().find(|s| Path::new(s.0) == path) {
            return Some(glyph);
        }
        let named = self.named(name);
        let content = self.found.get(path).and_then(|f| f.1);
        match (named, content) {
            (Some((glyph, true)), _) => Some(glyph),
            (_, Some(Content::Project(glyph))) => Some(glyph),
            (Some((glyph, false)), _) => Some(glyph),
            (None, Some(Content::Most(glyph))) => Some(glyph),
            (None, None) => None,
        }
    }

    /// Whether the name is not enough, and nobody has looked into the folder since it changed.
    pub fn wants(&self, path: &Path, name: &str, mtime: i64) -> bool {
        !self.busy.contains(path)
            && self.found.get(path).is_none_or(|f| f.0 != mtime)
            && !self.named(name).is_some_and(|n| n.1)
            && !SYSTEM.iter().any(|s| Path::new(s.0) == path)
    }

    pub fn start(&mut self, list: &[(PathBuf, i64)]) {
        self.busy.extend(list.iter().map(|l| l.0.clone()));
    }

    pub fn learn(&mut self, list: Vec<(PathBuf, i64, Option<Content>)>) {
        if self.found.len() > MAX_FOUND {
            self.found.clear();
        }
        for (path, mtime, content) in list {
            self.busy.remove(&path);
            self.found.insert(path, (mtime, content));
        }
    }
}

/// The picture with this name, if there still is one.
pub fn known(name: &str) -> Option<&'static str> {
    let own = SYMBOLS.iter().find(|s| s.0 == name).map(|s| s.0);
    own.or_else(|| GLYPHS.binary_search_by(|g| g.name.cmp(name)).ok().map(|i| GLYPHS[i].name))
}

/// Pictures to choose from, the ones for everyday folders first.
pub fn matching(filter: &str) -> Vec<&'static str> {
    static ALL: LazyLock<Vec<(&'static str, String)>> = LazyLock::new(|| {
        let mut seen = HashSet::new();
        let listed = include_str!("../assets/folders.txt").lines().filter(|l| !l.starts_with(['#', '[']));
        let listed = listed.filter_map(|l| l.split_once(':')).map(|l| l.0);
        let symbols = GLYPHS.iter().filter(|g| !g.brand).chain(GLYPHS.iter().filter(|g| g.brand)).map(|g| g.name);
        let all = listed.chain(symbols).filter(|name| seen.insert(*name));
        let key = |name: &str| format!("{name} {}", NAMES.keys.get(name).map_or("", String::as_str));
        all.filter_map(known).map(|name| (name, key(name))).collect()
    });
    let filter = filter.to_lowercase();
    let words: Vec<_> = filter.split_whitespace().collect();
    let starts = |key: &str| words.first().is_none_or(|w| key.split([' ', '_']).any(|k| k.starts_with(w)));
    let mut found: Vec<_> = ALL.iter().filter(|(_, key)| words.iter().all(|w| key.contains(w))).collect();
    found.sort_by_key(|(_, key)| !starts(key));
    found.into_iter().map(|f| f.0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name(text: &str) -> &'static str {
        by_name(text).map_or("", |f| f.0)
    }

    #[test]
    fn the_lists_fit_together() {
        assert!(GLYPHS.is_sorted_by(|a, b| a.name < b.name));
        let glyphs = NAMES.whole.values().copied().chain(NAMES.words.values().map(|w| w.1));
        let content = MARKERS.iter().chain(SYSTEM).chain(ENDINGS).map(|m| m.1);
        for glyph in glyphs.chain(content) {
            assert!(known(glyph).is_some(), "there is no picture {glyph}");
        }
        for word in NAMES.whole.keys() {
            assert_eq!(words(word).concat(), *word, "this name is never found");
        }
        assert!(NAMES.whole.len() > 3000, "{}", NAMES.whole.len());
    }

    #[test]
    fn names_tell_what_is_inside() {
        for (text, glyph) in [
            ("Photos", "photo_library"),
            ("Фотографии", "photo_library"),
            ("node_modules", "package_2"),
            (".git", "git"),
            (".config", "settings"),
            ("UnityProjects", "unity"),
            ("My Photos 2024", "photo_library"),
            ("photos backup", "backup_table"),
            ("фото с телефона", "photo_library"),
            ("job-search", "work"),
            ("python3.12", "python"),
            ("Blender 4.2", "blender"),
            ("com.valvesoftware.Steam", "steam"),
            ("org.mozilla.firefox", "firefoxbrowser"),
            ("2024", "calendar"),
            ("2024-05-12", "calendar"),
            ("31.12.2024", "calendar"),
            ("20240512", "calendar"),
            ("S01", "live_tv"),
            ("Сезон 2", "live_tv"),
            ("C++", "cplusplus"),
            ("HTMLFiles", "globe"),
            ("qwerty", ""),
            ("12", ""),
            ("99999999", ""),
        ] {
            assert_eq!(name(text), glyph, "{text}");
        }
    }

    #[test]
    fn content_tells_the_rest() {
        let temp = tempfile::tempdir().unwrap();
        let make = |dir: &str, files: &[&str]| {
            let path = temp.path().join(dir);
            for file in files {
                let file = path.join(file);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, "").unwrap();
            }
            look_into(&path)
        };
        assert_eq!(make("a", &["Cargo.toml", ".git/HEAD", "README.md"]), Some(Content::Project("rust")));
        assert_eq!(make("b", &["Game.sln", "ProjectSettings/x"]), Some(Content::Project("unity")));
        assert_eq!(make("c", &["next.config.mjs", "package.json"]), Some(Content::Project("nextdotjs")));
        assert_eq!(make("d", &["1.jpg", "2.png", "notes.txt"]), Some(Content::Most("pictures")));
        assert_eq!(make("e", &["1.jpg", "2.mp3"]), None);
        assert_eq!(make("f", &["Season 1/a", "Season 2/a"]), Some(Content::Most("live_tv")));
        std::fs::create_dir(temp.path().join("g")).unwrap();
        assert_eq!(look_into(&temp.path().join("g")), None);
    }

    #[test]
    fn the_list_is_searched_in_any_language() {
        assert!(matching("").len() > 500);
        assert_eq!(matching("rust")[0], "rust");
        assert!(matching("рецепты").contains(&"restaurant"));
        assert!(matching("no such picture").is_empty());
    }
}
