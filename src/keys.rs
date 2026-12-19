use crate::config::Config;
use iced::keyboard::{Key, Modifiers, key::Named, key::Physical};

macro_rules! actions {
    ($($variant:ident $id:literal $title:literal $group:literal [$($key:literal),*];)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Action { $($variant),* }

        pub const ACTIONS: &[(Action, &str, &str, &str, &[&str])] =
            &[$((Action::$variant, $id, $title, $group, &[$($key),*])),*];
    };
}

actions! {
    Open "open" "Open" "Files" ["enter", "ctrl+o", "alt+down"];
    OpenTab "open-in-tab" "Open in New Tab" "Files" ["ctrl+enter"];
    OpenWith "open-with" "Open With…" "Files" ["alt+o"];
    Copy "copy" "Copy" "Files" ["ctrl+c"];
    Cut "cut" "Cut" "Files" ["ctrl+x"];
    Paste "paste" "Paste" "Files" ["ctrl+v"];
    CopyPath "copy-path" "Copy Path" "Files" ["ctrl+shift+c"];
    Rename "rename" "Rename…" "Files" ["f2"];
    NewFolder "new-folder" "New Folder…" "Files" ["ctrl+shift+n"];
    NewFile "new-file" "New File…" "Files" ["ctrl+alt+n"];
    Trash "trash" "Move to Trash" "Files" ["delete"];
    Delete "delete" "Delete Permanently…" "Files" ["shift+delete"];
    EmptyTrash "empty-trash" "Empty Trash…" "Files" [];
    Undo "undo" "Undo" "Files" ["ctrl+z"];
    Redo "redo" "Redo" "Files" ["ctrl+shift+z", "ctrl+y"];
    Preview "preview" "Quick Look" "Files" ["space"];
    Duplicate "duplicate" "Duplicate" "Files" ["ctrl+shift+d"];
    Link "create-link" "Create Link" "Files" ["ctrl+m"];
    PasteLink "paste-link" "Paste as Link" "Files" ["ctrl+shift+v"];
    Extract "extract" "Extract Here" "Files" ["ctrl+shift+e"];
    ExtractTo "extract-to" "Extract To…" "Files" [];
    Compress "compress" "Compress…" "Files" ["ctrl+shift+a"];
    FolderIcon "folder-icon" "Folder Icon…" "Files" [];
    Properties "properties" "Properties" "Files" ["alt+enter", "ctrl+i"];
    SelectAll "select-all" "Select All" "Files" ["ctrl+a"];
    InvertSelection "invert-selection" "Invert Selection" "Files" ["ctrl+shift+i"];
    Back "back" "Back" "Navigation" ["alt+left", "backspace"];
    Forward "forward" "Forward" "Navigation" ["alt+right"];
    Up "up" "Parent Folder" "Navigation" ["alt+up"];
    Home "home" "Home Folder" "Navigation" ["alt+home"];
    Location "location" "Type a Path" "Navigation" ["ctrl+l", "f6"];
    Search "search" "Search" "Navigation" ["ctrl+f", "f3"];
    SearchContents "search-contents" "Search in File Contents" "Navigation" ["ctrl+shift+f"];
    Jump "jump" "Go to Frequent Folder" "Navigation" ["ctrl+j"];
    Recent "recent" "Recent Files" "Navigation" [];
    Usage "disk-usage" "Disk Usage" "Navigation" ["ctrl+u"];
    Clean "clean-up" "Clean Up…" "Navigation" [];
    Connect "connect" "Connect to Server…" "Navigation" [];
    Reload "reload" "Reload" "Navigation" ["f5", "ctrl+r"];
    Terminal "terminal" "Open Terminal Here" "Navigation" ["f4", "ctrl+."];
    Bookmark "bookmark" "Add or Remove Bookmark" "Navigation" ["ctrl+d"];
    CursorLeft "cursor-left" "Move Left" "Navigation" ["left"];
    CursorRight "cursor-right" "Move Right" "Navigation" ["right"];
    CursorUp "cursor-up" "Move Up" "Navigation" ["up"];
    CursorDown "cursor-down" "Move Down" "Navigation" ["down"];
    PageUp "page-up" "Page Up" "Navigation" ["pageup"];
    PageDown "page-down" "Page Down" "Navigation" ["pagedown"];
    GoTop "go-top" "First Item" "Navigation" ["home"];
    GoBottom "go-bottom" "Last Item" "Navigation" ["end"];
    ToggleSelect "toggle-select" "Select or Deselect" "Navigation" ["ctrl+space"];
    NewTab "new-tab" "New Tab" "Window" ["ctrl+t"];
    CloseTab "close-tab" "Close Tab" "Window" ["ctrl+w"];
    ReopenTab "reopen-tab" "Reopen Closed Tab" "Window" ["ctrl+shift+t"];
    NextTab "next-tab" "Next Tab" "Window" ["ctrl+tab", "ctrl+pagedown"];
    PrevTab "previous-tab" "Previous Tab" "Window" ["ctrl+shift+tab", "ctrl+pageup"];
    NewWindow "new-window" "New Window" "Window" ["ctrl+n"];
    Quit "quit" "Close Window" "Window" ["ctrl+q"];
    ViewGrid "view-grid" "Grid View" "View" ["ctrl+1"];
    ViewList "view-list" "List View" "View" ["ctrl+2"];
    ZoomIn "zoom-in" "Zoom In" "View" ["ctrl+=", "ctrl++"];
    ZoomOut "zoom-out" "Zoom Out" "View" ["ctrl+-"];
    ZoomReset "zoom-reset" "Reset Zoom" "View" ["ctrl+0"];
    ToggleHidden "toggle-hidden" "Show Hidden Files" "View" ["ctrl+h"];
    ToggleSidebar "toggle-sidebar" "Show Sidebar" "View" ["f9"];
    RememberView "remember-view" "Remember View of This Folder" "View" [];
    Git "git" "Git Repository" "View" ["ctrl+g"];
    Palette "palette" "All Commands" "Window" ["ctrl+shift+p"];
    Preferences "preferences" "Preferences" "Window" ["ctrl+,"];
    EditConfig "edit-config" "Edit Config File" "Window" [];
    Shortcuts "shortcuts" "Keyboard Shortcuts" "Window" ["f1", "ctrl+?"];
}

impl Action {
    pub fn title(self) -> &'static str {
        ACTIONS.iter().find(|a| a.0 == self).map_or("", |a| crate::i18n::tr(a.2))
    }

    pub fn is_cursor(self) -> bool {
        use Action::*;
        matches!(
            self,
            CursorLeft | CursorRight | CursorUp | CursorDown | PageUp | PageDown | GoTop | GoBottom
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    Action(Action),
    Command(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Combo {
    mods: Modifiers,
    key: String,
}

#[derive(Debug, Clone)]
pub struct Binding {
    pub combos: Vec<Combo>,
    pub target: Target,
}

fn parse_combo(text: &str) -> Option<Combo> {
    let mut mods = Modifiers::empty();
    let mut rest = text;
    loop {
        let Some((head, tail)) = rest.split_once('+') else { break };
        if head.is_empty() || tail.is_empty() {
            break;
        }
        mods |= match head.to_lowercase().as_str() {
            "ctrl" | "control" => Modifiers::CTRL,
            "shift" => Modifiers::SHIFT,
            "alt" => Modifiers::ALT,
            "super" | "logo" | "meta" => Modifiers::LOGO,
            _ => return None,
        };
        rest = tail;
    }
    let mut chars = rest.chars();
    let first = chars.next()?;
    let single = chars.next().is_none();
    let lower = rest.to_lowercase();
    let key = match lower.as_str() {
        "return" => "enter".to_string(),
        "esc" => "escape".to_string(),
        "del" => "delete".to_string(),
        "page_up" => "pageup".to_string(),
        "page_down" => "pagedown".to_string(),
        "period" => ".".to_string(),
        "comma" => ",".to_string(),
        "plus" => "+".to_string(),
        "minus" => "-".to_string(),
        _ => lower.clone(),
    };
    if single && first.is_uppercase() {
        mods |= Modifiers::SHIFT;
    }
    let known = single || named_list().any(|n| n == key) || key.chars().count() == 1;
    known.then_some(Combo { mods, key })
}

pub fn parse(text: &str) -> Option<Vec<Combo>> {
    let combos: Option<Vec<_>> = text.split_whitespace().map(parse_combo).collect();
    combos.filter(|c| !c.is_empty())
}

const NAMED: &[(Named, &str)] = &[
    (Named::Enter, "enter"),
    (Named::Escape, "escape"),
    (Named::Tab, "tab"),
    (Named::Space, "space"),
    (Named::Backspace, "backspace"),
    (Named::Delete, "delete"),
    (Named::Insert, "insert"),
    (Named::ArrowLeft, "left"),
    (Named::ArrowRight, "right"),
    (Named::ArrowUp, "up"),
    (Named::ArrowDown, "down"),
    (Named::Home, "home"),
    (Named::End, "end"),
    (Named::PageUp, "pageup"),
    (Named::PageDown, "pagedown"),
    (Named::ContextMenu, "menu"),
    (Named::F1, "f1"),
    (Named::F2, "f2"),
    (Named::F3, "f3"),
    (Named::F4, "f4"),
    (Named::F5, "f5"),
    (Named::F6, "f6"),
    (Named::F7, "f7"),
    (Named::F8, "f8"),
    (Named::F9, "f9"),
    (Named::F10, "f10"),
    (Named::F11, "f11"),
    (Named::F12, "f12"),
];

fn named_list() -> impl Iterator<Item = &'static str> {
    NAMED.iter().map(|(_, n)| *n)
}

/// All readings of a key press: by key with Shift, and by the typed symbol without it.
/// Letters are mapped through the physical key, so shortcuts work in any layout.
pub fn combos(key: &Key, modified: &Key, physical: Physical, mods: Modifiers) -> Vec<Combo> {
    let mods = mods & (Modifiers::CTRL | Modifiers::SHIFT | Modifiers::ALT | Modifiers::LOGO);
    let mut out = Vec::new();
    match key {
        Key::Named(named) => {
            if let Some((_, name)) = NAMED.iter().find(|(n, _)| n == named) {
                out.push(Combo { mods, key: name.to_string() });
            }
        }
        Key::Character(text) => {
            let latin = key.to_latin(physical).map(String::from).unwrap_or(text.to_string());
            let latin = if latin == " " { "space".into() } else { latin.to_lowercase() };
            out.push(Combo { mods, key: latin });
            if let Key::Character(typed) = modified
                && !typed.chars().all(char::is_alphanumeric)
            {
                let combo = Combo { mods: mods - Modifiers::SHIFT, key: typed.to_string() };
                if !out.contains(&combo) {
                    out.push(combo);
                }
            }
        }
        Key::Unidentified => {}
    }
    out
}

pub enum Lookup {
    Hit(Target),
    Prefix,
    Miss,
}

#[derive(Debug, Clone, Default)]
pub struct Keymap {
    pub bindings: Vec<Binding>,
}

impl Keymap {
    pub fn new(config: &Config) -> (Self, Vec<String>) {
        let mut errors = Vec::new();
        let mut user = Vec::new();
        let mut defaults = Vec::new();
        for name in config.keys.keys() {
            if !ACTIONS.iter().any(|a| a.1 == name) {
                errors.push(crate::t!("[keys]: unknown action '{}'", name));
            }
        }
        let mut add = |list: &mut Vec<Binding>, text: &str, target: Target| {
            if text.trim().is_empty() {
                return;
            }
            match parse(text) {
                Some(combos) => list.push(Binding { combos, target }),
                None => errors.push(crate::t!("[keys]: cannot read shortcut '{}'", text)),
            }
        };
        for (index, command) in config.commands.iter().enumerate() {
            for text in command.key.iter().flat_map(|k| k.list()) {
                add(&mut user, &text, Target::Command(index));
            }
        }
        for (action, id, _, _, keys) in ACTIONS {
            match config.keys.get(*id) {
                Some(own) => {
                    for text in own.list() {
                        add(&mut user, &text, Target::Action(*action));
                    }
                }
                None => {
                    for text in *keys {
                        add(&mut defaults, text, Target::Action(*action));
                    }
                }
            }
        }
        defaults.retain(|d| !user.iter().any(|u| u.combos == d.combos));
        user.extend(defaults);
        (Self { bindings: user }, errors)
    }

    pub fn find(&self, pressed: &[Vec<Combo>]) -> Lookup {
        let matches = |b: &Binding| {
            b.combos.len() >= pressed.len()
                && pressed.iter().zip(&b.combos).all(|(any, want)| any.contains(want))
        };
        let mut prefix = false;
        for binding in self.bindings.iter().filter(|b| matches(b)) {
            if binding.combos.len() == pressed.len() {
                return Lookup::Hit(binding.target);
            }
            prefix = true;
        }
        if prefix { Lookup::Prefix } else { Lookup::Miss }
    }

    pub fn label(&self, target: Target) -> Option<String> {
        self.labels(target).into_iter().next()
    }

    pub fn labels(&self, target: Target) -> Vec<String> {
        self.bindings
            .iter()
            .filter(|b| b.target == target)
            .map(|b| b.combos.iter().map(show).collect::<Vec<_>>().join(" "))
            .collect()
    }
}

fn show(combo: &Combo) -> String {
    let mut out = String::new();
    for (flag, name) in [
        (Modifiers::CTRL, "Ctrl+"),
        (Modifiers::ALT, "Alt+"),
        (Modifiers::SHIFT, "Shift+"),
        (Modifiers::LOGO, "Super+"),
    ] {
        if combo.mods.contains(flag) {
            out.push_str(name);
        }
    }
    let name = match combo.key.as_str() {
        "pageup" => "Page Up",
        "pagedown" => "Page Down",
        other => other,
    };
    let mut chars = name.chars();
    if let Some(first) = chars.next() {
        out.extend(first.to_uppercase());
        out.push_str(chars.as_str());
    }
    out
}

pub fn without_shift(combos: &[Combo]) -> Vec<Combo> {
    combos
        .iter()
        .map(|c| Combo { mods: c.mods - Modifiers::SHIFT, key: c.key.clone() })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::keyboard::key::Code;

    fn press(text: &str, modified: &str, code: Code, mods: Modifiers) -> Vec<Combo> {
        combos(
            &Key::Character(text.into()),
            &Key::Character(modified.into()),
            Physical::Code(code),
            mods,
        )
    }

    #[test]
    fn cyrillic_layout_triggers_latin_shortcuts() {
        let (map, errors) = Keymap::new(&Config::default());
        assert!(errors.is_empty(), "{errors:?}");
        let keys = press("с", "с", Code::KeyC, Modifiers::CTRL);
        assert!(matches!(map.find(&[keys]), Lookup::Hit(Target::Action(Action::Copy))));
        let keys = press("д", "д", Code::KeyL, Modifiers::CTRL);
        assert!(matches!(map.find(&[keys]), Lookup::Hit(Target::Action(Action::Location))));
    }

    #[test]
    fn symbols_sequences_and_overrides() {
        let config = Config::parse(
            "[keys]\ngo-top = \"g g\"\ntrash = \"\"\ngo-bottom=\"G\"\nsearch=\"ctrl+c\"\nnope=\"a\"\nhome=\"hyper+x\"",
        )
        .unwrap();
        let (map, errors) = Keymap::new(&config);
        assert_eq!(errors.len(), 2, "{errors:?}");
        let g = press("g", "g", Code::KeyG, Modifiers::empty());
        assert!(matches!(map.find(std::slice::from_ref(&g)), Lookup::Prefix));
        assert!(matches!(map.find(&[g.clone(), g]), Lookup::Hit(Target::Action(Action::GoTop))));
        let big = press("g", "G", Code::KeyG, Modifiers::SHIFT);
        assert!(matches!(map.find(&[big]), Lookup::Hit(Target::Action(Action::GoBottom))));
        let help = press("/", "?", Code::Slash, Modifiers::CTRL | Modifiers::SHIFT);
        assert!(matches!(map.find(&[help]), Lookup::Hit(Target::Action(Action::Shortcuts))));
        let copy = press("c", "c", Code::KeyC, Modifiers::CTRL);
        assert!(matches!(map.find(&[copy]), Lookup::Hit(Target::Action(Action::Search))));
        assert!(map.label(Target::Action(Action::Trash)).is_none());
    }

    #[test]
    fn default_shortcuts_do_not_collide() {
        let (map, _) = Keymap::new(&Config::default());
        for (i, a) in map.bindings.iter().enumerate() {
            for b in &map.bindings[i + 1..] {
                assert_ne!(a.combos, b.combos, "{:?} / {:?}", a.target, b.target);
            }
        }
    }
}
