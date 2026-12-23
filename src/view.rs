use crate::app::{
    self, App, BANNER, DIALOG_INPUT, Dialog, Drag, FILES, Field, FilterPart, GAP, GitPart, Item, Menu, MenuItem,
    Message, PATH_INPUT, SEARCH_INPUT, Spot, Toast,
};
use crate::archive::Format;
use crate::config::{AutoBool, Mode, Sort};
use crate::entry::{self, Entry, Filter, Location, human_size, human_time};
use crate::folders;
use crate::frame::{fillet, frame};
use crate::geometry::{Geometry, PAD};
use crate::git::{self, Doing, Status};
use crate::hit::{Pointer, hit, hit_button};
use crate::i18n::{Noun, count, tr};
use crate::icons::{Icon, symbol};
use crate::keys::{ACTIONS, Action, Target};
use crate::motion::{Motion, motion};
use crate::ops::Answer;
use crate::places::{self, Drive, Kind, Refused, Space};
use crate::preview::{Content, Token};
use crate::rename::{Pattern, Problem};
use crate::t;
use crate::theme::{Palette, alpha, mix};
use crate::usage::{self, Folder, Junk, Why};
use iced::advanced::graphics::text::Paragraph;
use iced::advanced::text::{self as core_text, Paragraph as _};
use iced::widget::{
    button, center, checkbox, column, container, image, opaque, pin, progress_bar, row, scrollable, slider, space,
    stack, svg, text, text_input, toggler,
};
use iced::{Alignment, Background, Border, Color, Element, Length, Padding, Point, Shadow, Size, Vector, border, mouse};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

type El<'a> = Element<'a, Message>;

/// Corner radii, from the scale of Material 3.
const TINY: f32 = 4.0;
const SMALL: f32 = 8.0;
const MEDIUM: f32 = 12.0;
const LARGE: f32 = 16.0;
const HUGE: f32 = 28.0;
/// Round ends at any height.
const FULL: f32 = 1000.0;

/// Height of the buttons and fields in the header.
fn bar_height(app: &App) -> f32 {
    app.fit(38.0, 50.0)
}

/// Space around the label of a button, which is never too low for a finger.
fn roomy(app: &App, vertical: u16, horizontal: u16) -> Padding {
    let least = ((48.0 - app.line()) / 2.0).max(0.0);
    let vertical = f32::from(vertical);
    Padding::from([app.fit(vertical, vertical.max(least)), f32::from(horizontal)])
}

thread_local! {
    static WIDTHS: RefCell<HashMap<(char, u32), f32>> = RefCell::default();
}

fn char_width(c: char, size: f32) -> f32 {
    WIDTHS.with_borrow_mut(|cache| {
        *cache.entry((c, size.to_bits())).or_insert_with(|| {
            let mut buffer = [0; 4];
            Paragraph::with_text(core_text::Text {
                content: c.encode_utf8(&mut buffer),
                bounds: Size::INFINITE,
                size: size.into(),
                line_height: Default::default(),
                font: crate::font(),
                align_x: core_text::Alignment::Default,
                align_y: iced::alignment::Vertical::Top,
                shaping: core_text::Shaping::Advanced,
                wrapping: core_text::Wrapping::None,
            })
            .min_width()
            .max(if c == ' ' { size * 0.25 } else { 0.0 })
        })
    })
}

fn text_width(s: &str, size: f32) -> f32 {
    s.chars().map(|c| char_width(c, size)).sum()
}

fn printable(name: &str) -> String {
    name.chars().map(|c| if c.is_control() { '\u{fffd}' } else { c }).collect()
}

/// Shortens in the middle, so the extension stays readable.
fn shorten(name: &str, width: f32, size: f32) -> String {
    let name = printable(name);
    if text_width(&name, size) <= width {
        return name;
    }
    let chars: Vec<char> = name.chars().collect();
    let room = width - char_width('…', size);
    let mut tail = chars.len();
    let mut used = 0.0;
    while tail > 0 && used + char_width(chars[tail - 1], size) <= room * 0.36 {
        tail -= 1;
        used += char_width(chars[tail], size);
    }
    let mut head = 0;
    while head < tail && used + char_width(chars[head], size) <= room {
        used += char_width(chars[head], size);
        head += 1;
    }
    let mut out: String = chars[..head].iter().collect();
    out.truncate(out.trim_end().len());
    out.push('…');
    out.extend(&chars[tail..]);
    out
}

fn two_lines(name: &str, width: f32, size: f32) -> String {
    let name = printable(name);
    if text_width(&name, size) <= width {
        return name;
    }
    let mut used = 0.0;
    let mut end = 0;
    let mut soft = None;
    for (at, c) in name.char_indices() {
        used += char_width(c, size);
        if used > width {
            break;
        }
        end = at + c.len_utf8();
        if matches!(c, ' ' | '-' | '_' | '.' | ',' | ')') && at > 0 {
            soft = Some((end, used));
        }
    }
    let cut = match soft {
        Some((at, w)) if w > width * 0.4 => at,
        _ => end,
    };
    let (first, rest) = name.split_at(cut);
    format!("{}\n{}", first.trim_end(), shorten(rest, width, size))
}

fn bold() -> iced::Font {
    use iced::font::{Family, Weight};
    static BOLD: std::sync::OnceLock<iced::Font> = std::sync::OnceLock::new();
    *BOLD.get_or_init(|| {
        let base = crate::font();
        let Family::Name(family) = base.family else { return base };
        let weights = match base.weight {
            Weight::Normal => &[Weight::Semibold, Weight::Bold, Weight::Medium][..],
            _ => &[Weight::Bold][..],
        };
        crate::face(family, weights)
            .or_else(|| crate::face("Inter", weights).filter(|_| family == "Adwaita Sans"))
            .unwrap_or(base)
    })
}

/// How much wider the font runs than a typical interface font at 14 px.
fn stretch(size: f32) -> f32 {
    (text_width("nnnnnnnnnn", size) / 80.0).clamp(1.0, 2.0)
}

pub fn label_width(size: f32) -> f32 {
    text_width("nnnnnnnnnnn", size) + 26.0
}

fn sym<'a>(name: &'static str, size: f32, color: Color) -> El<'a> {
    shape(name, size, color, false)
}

fn shape<'a>(name: &'static str, size: f32, color: Color, filled: bool) -> El<'a> {
    svg(symbol(name, filled)).width(size).height(size).style(move |_, _| svg::Style { color: Some(color) }).into()
}

/// A small round button with a symbol.
fn tool<'a>(app: &App, name: &'static str, size: f32, message: Message) -> El<'a> {
    let p = &app.palette;
    let room = app.fit(size, size.max(44.0));
    button(center(sym(name, (size * app.fit(0.62, 0.75)).round(), p.muted)))
        .width(room)
        .height(room)
        .padding(0)
        .style(flat(p, false, FULL))
        .on_press(message)
        .into()
}

fn flat(p: &Palette, on: bool, radius: f32) -> impl Fn(&iced::Theme, button::Status) -> button::Style + use<> {
    let (idle, hover, pressed, fg, muted) =
        (if on { p.selection() } else { Color::TRANSPARENT }, p.hover(), p.pressed(), if on { p.on_selection() } else { p.text }, p.muted);
    let (radius, line) = (p.round(radius), if p.lines { p.border() } else { Color::TRANSPARENT });
    move |_, status| button::Style {
        background: Some(Background::Color(match status {
            button::Status::Hovered if !on => hover,
            button::Status::Pressed => pressed,
            _ => idle,
        })),
        text_color: if status == button::Status::Disabled { alpha(muted, 0.5) } else { fg },
        border: match status {
            button::Status::Hovered | button::Status::Pressed if !on => edge(line, radius),
            _ => border::rounded(radius),
        },
        ..Default::default()
    }
}

/// A thin line around something, if it has a color.
fn edge<R: Into<border::Radius>>(color: Color, radius: R) -> Border {
    Border { color, width: if color.a > 0.0 { 1.0 } else { 0.0 }, radius: radius.into() }
}

/// A button that stands out less than a filled one.
fn soft(p: &Palette) -> impl Fn(&iced::Theme, button::Status) -> button::Style + use<> {
    let fg = p.text;
    let (idle, hover, pressed) = if p.lines {
        (Color::TRANSPARENT, p.hover(), p.pressed())
    } else {
        (alpha(fg, 0.09), alpha(fg, 0.15), alpha(fg, 0.2))
    };
    let (radius, line, lit) =
        (p.round(FULL), if p.lines { p.border() } else { Color::TRANSPARENT }, if p.lines { fg } else { Color::TRANSPARENT });
    move |_, status| button::Style {
        background: Some(Background::Color(match status {
            button::Status::Hovered => hover,
            button::Status::Pressed => pressed,
            _ => idle,
        })),
        text_color: fg,
        border: edge(if status == button::Status::Active { line } else { lit }, radius),
        ..Default::default()
    }
}

fn filled(p: &Palette, color: Color, fg: Color) -> impl Fn(&iced::Theme, button::Status) -> button::Style + use<> {
    let radius = p.round(FULL);
    move |_, status| button::Style {
        background: Some(Background::Color(match status {
            button::Status::Hovered => mix(color, fg, 0.08),
            button::Status::Pressed => mix(color, fg, 0.16),
            button::Status::Disabled => alpha(color, 0.4),
            button::Status::Active => color,
        })),
        text_color: fg,
        border: border::rounded(radius),
        ..Default::default()
    }
}

/// The colors of what is on or comes first. With lines it shines like the letters.
fn lit(p: &Palette) -> (Color, Color) {
    if p.lines { (p.text, p.background) } else { (p.accent, p.on_accent) }
}

fn primary(p: &Palette) -> impl Fn(&iced::Theme, button::Status) -> button::Style + use<> {
    let (color, fg) = lit(p);
    filled(p, color, fg)
}

fn card(p: &Palette, radius: f32) -> impl Fn(&iced::Theme) -> container::Style + use<> {
    let (bg, fg) = (if p.lines { p.background } else { p.surface }, p.text);
    let border = edge(if p.lines { p.border() } else { Color::TRANSPARENT }, p.corner(radius));
    move |_| container::Style {
        background: Some(bg.into()),
        text_color: Some(fg),
        border,
        shadow: Shadow { color: alpha(Color::BLACK, 0.3), offset: Vector::new(0.0, 3.0), blur_radius: 14.0 },
        ..Default::default()
    }
}

fn tinted<R: Into<border::Radius>>(color: Color, radius: R) -> impl Fn(&iced::Theme) -> container::Style + use<R> {
    let radius = radius.into();
    move |_| container::Style {
        background: Some(color.into()),
        border: border::rounded(radius),
        ..Default::default()
    }
}

/// A field or a group of rows: a shade, or a line around it.
fn plate<R: Into<border::Radius>>(p: &Palette, radius: R) -> impl Fn(&iced::Theme) -> container::Style + use<R> {
    let r = radius.into();
    let radius = border::Radius {
        top_left: p.round(r.top_left),
        top_right: p.round(r.top_right),
        bottom_right: p.round(r.bottom_right),
        bottom_left: p.round(r.bottom_left),
    };
    let (bg, line) = if p.lines { (Color::TRANSPARENT, p.border()) } else { (p.hover(), Color::TRANSPARENT) };
    move |_| container::Style { background: Some(bg.into()), border: edge(line, radius), ..Default::default() }
}

fn input(p: &Palette, boxed: bool) -> impl Fn(&iced::Theme, text_input::Status) -> text_input::Style + use<> {
    let (bg, fg, muted, accent, selection) =
        (if p.lines { Color::TRANSPARENT } else { p.hover() }, p.text, p.muted, p.accent, alpha(p.accent, 0.4));
    let (idle, width, radius) =
        if p.lines { (edge(p.border(), 0.0), 1.0, p.round(FULL)) } else { (Border::default(), 2.0, FULL) };
    move |_, status| {
        let focused = matches!(status, text_input::Status::Focused { .. });
        text_input::Style {
            background: if boxed { bg.into() } else { Color::TRANSPARENT.into() },
            border: Border {
                color: if focused { accent } else { idle.color },
                width: if focused { width } else { idle.width },
                radius: (if boxed { radius } else { 0.0 }).into(),
            },
            icon: muted,
            placeholder: muted,
            value: fg,
            selection,
        }
    }
}

fn scroll_style(p: &Palette) -> impl Fn(&iced::Theme, scrollable::Status) -> scrollable::Style + use<> {
    let (idle, active) = (alpha(p.text, 0.22), alpha(p.text, 0.45));
    let surface = p.surface;
    move |theme, status| {
        let mut style = scrollable::default(theme, status);
        let hot = !matches!(status, scrollable::Status::Active { .. })
            && matches!(
                status,
                scrollable::Status::Hovered { is_vertical_scrollbar_hovered: true, .. }
                    | scrollable::Status::Dragged { .. }
            );
        for rail in [&mut style.vertical_rail, &mut style.horizontal_rail] {
            rail.background = None;
            rail.scroller.background = if hot { active.into() } else { idle.into() };
            rail.scroller.border = border::rounded(4);
        }
        style.container = container::Style::default();
        style.auto_scroll.background = surface.into();
        style
    }
}

/// A thin scrollbar, or one that a pen can catch.
fn thin(app: &App) -> scrollable::Direction {
    let width = app.fit(6.0, 9.0);
    scrollable::Direction::Vertical(scrollable::Scrollbar::new().width(width).scroller_width(width).margin(3))
}

fn header_button<'a>(app: &App, name: &'static str, on: bool, message: Option<Message>) -> El<'a> {
    let p = &app.palette;
    let height = bar_height(app);
    let color = if message.is_none() {
        alpha(p.muted, 0.45)
    } else if on {
        p.on_selection()
    } else {
        p.text
    };
    button(center(shape(name, app.fit(22.0, 26.0), color, on)))
        .width(height)
        .height(height)
        .padding(0)
        .style(flat(p, on, FULL))
        .on_press_maybe(message)
        .into()
}

pub fn view(app: &App) -> El<'_> {
    let p = &app.palette;
    let mut main = column![header(app)];
    if app.tabs.len() > 1 {
        main = main.push(tabs(app));
    }
    if app.tab().location == Location::Trash {
        main = main.push(banner(app));
    }
    if matches!(app.tab().location, Location::Usage(_)) {
        main = main.push(usage_bar(app));
    }
    if app.tab().search.is_some() {
        main = main.push(filters(app));
    }
    if app.tab().mode == Mode::List {
        main = main.push(list_head(app));
    }
    main = main.push(stack![swipe_hint(app), pane(app), drop_frame(app), status(app)].width(Length::Fill).height(Length::Fill));
    if app.chooser.is_some() {
        main = main.push(chooser(app));
    } else if app.deeds() {
        main = main.push(deeds(app));
    } else if let Some(repo) = &app.repo {
        main = main.push(git_line(app, repo));
    }
    let content = container(main).width(Length::Fill).height(Length::Fill).padding(Padding {
        top: 0.0,
        right: GAP,
        bottom: GAP,
        left: GAP,
    });
    let top = app.header() + if app.tabs.len() > 1 { app.tabs_height() } else { 0.0 };
    let mut frame = frame(
        Padding { top, right: GAP, bottom: GAP + app.foot(), left: app.sidebar_width() + GAP },
        p.corner(LARGE),
        alpha(p.background, app.config.window.opacity),
        alpha(p.sidebar, app.config.window.sidebar_opacity),
    )
    .line(if p.lines { p.border() } else { Color::TRANSPARENT });
    if p.grain {
        frame = frame.grain(p.surface, p.text, app.config.window.opacity);
    }
    let side: El<'_> = if app.sidebar_width() > 0.0 { sidebar(app) } else { space().into() };
    let base = stack![frame, row![side, content]];

    let none = || -> El<'_> { space().into() };
    let layers = stack![
        base,
        drawer(app).unwrap_or_else(none),
        ghost(app).unwrap_or_else(none),
        suggestions(app).unwrap_or_else(none),
        popup(&app.toast, app.old_toast.get()).map_or_else(none, |(t, leaving)| toast(app, t, leaving)),
        popup(&app.menu, app.old_menu.get()).map_or_else(none, |(m, leaving)| menu(app, m, leaving)),
        popup(&app.dialog, app.old_dialog.get()).map_or_else(none, |(d, leaving)| dialog(app, d, leaving)),
    ];
    crate::touch::touch(layers, &app.inputs, &app.source)
}

/// Outlines the files while a drop would add to this folder.
fn drop_frame(app: &App) -> El<'_> {
    let accent = if app.drop_here() { app.palette.accent } else { Color::TRANSPARENT };
    let radius = app.palette.corner(LARGE);
    let frame = container(space()).width(Length::Fill).height(Length::Fill).style(move |_| container::Style {
        background: Some(alpha(accent, accent.a * 0.06).into()),
        border: Border { color: accent, width: 2.0, radius: radius.into() },
        ..Default::default()
    });
    frame.into()
}

/// What to show of a popup, and whether it is on its way out.
fn popup<'a, T>(open: &'a Option<T>, old: Option<&'a T>) -> Option<(&'a T, bool)> {
    open.as_ref().map(|p| (p, false)).or(old.map(|p| (p, true)))
}

fn appear<'a>(app: &App, content: impl Into<El<'a>>, key: u64, x: f32, y: f32) -> Motion<'a, Message> {
    motion(content, app.config.animations, key, Vector::new(x, y))
}

/// The arrow that shows up beside the files while two fingers pull them aside.
fn swipe_hint(app: &App) -> El<'_> {
    const SIZE: f32 = 40.0;
    let p = &app.palette;
    let (shift, ready) = app.swipe_shift();
    let mut layer = container(space()).width(Length::Fill).height(Length::Fill);
    if shift.abs() > 40.0 {
        let (bg, fg) = if ready { (p.accent, p.on_accent) } else { (p.pressed(), p.text) };
        let arrow = sym(if shift > 0.0 { "back" } else { "forward" }, 20.0, fg);
        let inset = ((shift.abs() - SIZE) / 2.0).min(28.0);
        layer = container(container(arrow).center(SIZE).style(tinted(bg, SIZE / 2.0)))
            .width(Length::Fill)
            .height(Length::Fill)
            .padding([0.0, inset])
            .align_x(if shift > 0.0 { Alignment::Start } else { Alignment::End })
            .align_y(Alignment::Center);
    }
    layer.into()
}

fn header(app: &App) -> El<'_> {
    let p = &app.palette;
    let tab = app.tab();
    let mut bar = row![].spacing(4).align_y(Alignment::Center);
    if app.narrow() {
        bar = bar.push(header_button(app, "panel", app.drawer, Some(Message::Act(Action::ToggleSidebar))));
    }
    bar = bar.push(header_button(app, "back", false, (!tab.back.is_empty()).then_some(Message::Act(Action::Back))));
    // Fingers need the room of a narrow window for the path. Both are also in the menu or a swipe away.
    let all = !(app.narrow() && app.large());
    if all {
        bar = bar.push(header_button(app, "forward", false, (!tab.forward.is_empty()).then_some(Message::Act(Action::Forward))));
    }
    bar = bar
        .push(space().width(4))
        .push(if tab.search.is_some() { search_bar(app) } else { path_bar(app) })
        .push(space().width(4));
    if all {
        bar = bar.push(header_button(app, "terminal", false, tab.location.path().map(|_| Message::Act(Action::Terminal))));
    }
    if !app.sidebar_visible() {
        bar = bar.push(header_button(app, "search", tab.search.is_some(), Some(search_message(app))));
    }
    let (icon, other) = match tab.mode {
        Mode::Grid => ("list", Action::ViewList),
        Mode::List => ("grid", Action::ViewGrid),
    };
    let toggle = row![
        header_button(app, icon, false, Some(Message::Act(other))),
        button(center(sym("down", 18.0, p.muted))).width(app.fit(24.0, 36.0)).height(bar_height(app)).padding(0).style(flat(p, false, FULL)).on_press(Message::ViewMenu),
    ];
    bar = bar.push(toggle);
    if !app.sidebar_visible() {
        bar = bar.push(header_button(app, "menu", false, Some(Message::MainMenu)));
    }
    container(bar).height(app.header()).align_y(Alignment::Center).into()
}

fn search_message(app: &App) -> Message {
    if app.tab().search.is_some() {
        Message::Go(app.tab().location.clone())
    } else {
        Message::Act(Action::Search)
    }
}

fn bar_box<'a>(app: &App, content: impl Into<El<'a>>) -> El<'a> {
    let p = &app.palette;
    container(content).width(Length::Fill).height(bar_height(app)).align_y(Alignment::Center).style(plate(p, FULL)).into()
}

fn search_bar(app: &App) -> El<'_> {
    let p = &app.palette;
    let title = app.tab().location.title();
    let placeholder = if app.tab().filter.contents { t!("Search inside the files of {}", title) } else { t!("Search in {}", title) };
    bar_box(
        app,
        row![
            space().width(12),
            sym("search", 20.0, p.muted),
            text_input(&placeholder, app.tab().search.as_deref().unwrap_or_default())
                .id(SEARCH_INPUT)
                .on_input(Message::SearchEdit)
                .on_submit(Message::Act(Action::Open))
                .size(app.config.font.size)
                .padding([6, 8])
                .style(|t, s| {
                    let mut style = input(p, false)(t, s);
                    style.border = Border::default();
                    style
                }),
            tool(app, "close", 30.0, Message::Go(app.tab().location.clone())),
            space().width(4),
        ]
        .align_y(Alignment::Center),
    )
}

fn path_bar(app: &App) -> El<'_> {
    let p = &app.palette;
    let size = app.config.font.size;
    if let Some(edit) = &app.path_edit {
        return text_input(t!("Type a path"), &edit.text)
            .id(PATH_INPUT)
            .on_input(Message::PathEdit)
            .on_submit(Message::PathSubmit)
            .size(size)
            .line_height(text::LineHeight::Absolute((bar_height(app) - 12.0).max(size * 1.3).into()))
            .padding([6, 16])
            .width(Length::Fill)
            .style(input(p, true))
            .into();
    }
    let edit = Message::Act(Action::Location);
    let location = &app.tab().location;
    let Some(path) = location.folder() else {
        let icon = if app.tab().location == Location::Trash { "trash" } else { "history" };
        let content = row![shape(icon, 20.0, p.text, true), text(app.tab().location.title()).size(size).font(bold())]
            .spacing(8)
            .align_y(Alignment::Center);
        return bar_box(app, container(content).padding([0, 14]));
    };
    let home = places::home();
    let mut crumbs = Vec::new();
    let mut at = Some(path);
    while let Some(current) = at {
        crumbs.push((places::display_name(current), current.to_path_buf()));
        if current == home && location.path().is_some() {
            break;
        }
        at = current.parent();
    }
    let buttons = match (app.sidebar_visible(), app.large(), app.narrow()) {
        (true, false, _) => 280.0,
        (true, true, _) => 340.0,
        (false, false, narrow) => if narrow { 412.0 } else { 370.0 },
        (false, true, narrow) => if narrow { 370.0 } else { 460.0 },
    };
    let mut room = app.size.width - app.sidebar_width() - buttons;
    let mut shown = Vec::new();
    for (index, (name, path)) in crumbs.into_iter().enumerate() {
        let name = shorten(&name, if index == 0 { 280.0 } else { 160.0 }, size);
        let width = text_width(&name, size) + 38.0;
        if index > 0 && width > room {
            shown.push(("…".to_string(), path));
            break;
        }
        room -= width;
        shown.push((name, path));
    }
    let count = shown.len();
    let mut bar = row![].align_y(Alignment::Center);
    for (index, (name, path)) in shown.into_iter().rev().enumerate() {
        let last = index + 1 == count;
        if index > 0 {
            bar = bar.push(text("/").size(size).color(alpha(p.muted, 0.6)));
        }
        let color = if last { p.text } else { p.muted };
        let mut label = row![].spacing(6).height(Length::Fill).align_y(Alignment::Center);
        if path == home {
            label = label.push(shape("home", 18.0, color, true));
        } else if path.parent().is_none() {
            label = label.push(shape("drive", 18.0, color, true));
        }
        label = label.push(
            text(name).size(size).color(color).font(if last { bold() } else { crate::font() }).wrapping(text::Wrapping::None),
        );
        let spot = Spot::Dir(path.clone());
        let target = app.over.as_ref() == Some(&spot);
        let crumb = button(label)
            .padding([0, 11])
            .height(bar_height(app) - 6.0)
            .style(flat(p, target, FULL))
            .on_press(if last { edit.clone() } else { Message::Go(location.beside(path)) });
        bar = bar.push(drop_spot(app, crumb.into(), spot));
    }
    let rest = hit(space().width(Length::Fill).height(Length::Fill), move |pointer| {
        matches!(pointer, Pointer::Press { button: mouse::Button::Left, .. }).then(|| edit.clone())
    });
    bar_box(app, row![space().width(3), bar, rest].align_y(Alignment::Center))
}

/// Makes a widget outside the file view accept dragged files.
fn drop_spot<'a>(app: &App, content: El<'a>, spot: Spot) -> El<'a> {
    let dragging = matches!(app.drag, Drag::Items { .. });
    let current = app.over.as_ref() == Some(&spot);
    hit(content, move |pointer| match pointer {
        Pointer::Move(_) if dragging && !current => Some(Message::Over(Some(spot.clone()))),
        Pointer::Leave if dragging && current => Some(Message::Over(None)),
        _ => None,
    })
}

fn tabs(app: &App) -> El<'_> {
    let p = &app.palette;
    let size = app.config.font.size;
    let width = (app.size.width - app.sidebar_width() - 2.0 * GAP) / app.tabs.len() as f32 - 4.0;
    let bar = row(app.tabs.iter().enumerate().map(|(index, tab)| {
        let active = index == app.active;
        let color = if active { p.on_selection() } else { p.muted };
        let close = tool(app, "close", 24.0, Message::CloseTab(index));
        let label = text(shorten(&tab.location.title(), (width - app.fit(64.0, 100.0)).max(10.0), size)).size(size).color(color);
        let content = row![space().width(app.fit(28.0, 48.0)), center(label), close, space().width(4)].align_y(Alignment::Center);
        let body = container(content).width(Length::Fill).height(app.tabs_height() - 8.0);
        let body = if active { body.style(tinted(p.selection(), p.round(FULL))) } else { body.style(plate(p, FULL)) };
        hit(body, move |pointer| match pointer {
            Pointer::Press { button: mouse::Button::Left, .. } if !active => Some(Message::Tab(index)),
            Pointer::Press { button: mouse::Button::Middle, .. } => Some(Message::CloseTab(index)),
            _ => None,
        })
    }))
    .spacing(4);
    container(bar).height(app.tabs_height()).padding(Padding { bottom: 8.0, ..Padding::ZERO }).into()
}

fn banner(app: &App) -> El<'_> {
    let p = &app.palette;
    let size = app.config.font.size;
    let restore = (!app.tab().selected.is_empty()).then_some(Message::Restore);
    let empty = (!app.tab().entries.is_empty()).then_some(Message::Act(Action::EmptyTrash));
    let content = row![
        text(t!("Items in the trash can be restored")).size(size).color(p.muted).width(Length::Fill).wrapping(text::Wrapping::None),
        button(text(t!("Restore")).size(size)).padding([8, 18]).style(flat(p, restore.is_some(), FULL)).on_press_maybe(restore),
        button(text(t!("Empty Trash…")).size(size)).padding([8, 18]).style(filled(p, p.danger, p.background)).on_press_maybe(empty),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    container(content)
        .height(BANNER)
        .padding(Padding { top: 0.0, right: 10.0, bottom: 0.0, left: 20.0 })
        .align_y(Alignment::Center)
        .into()
}

/// The color of a kind of files. Neighbours in the bar stay apart for color blind people too.
fn kind_color(p: &Palette, kind: usize) -> Color {
    const DARK: [u32; 7] = [0x338ced, 0xe76624, 0x00a888, 0xd28e05, 0xe24d8b, 0x0aac23, 0x9887ef];
    const LIGHT: [u32; 7] = [0x257de0, 0xf47230, 0x00b894, 0xf2a600, 0xee7fac, 0x008a17, 0x6a4ce2];
    let colors = if p.is_dark() { DARK } else { LIGHT };
    colors.get(kind).map_or(alpha(p.muted, 0.6), |c| Color::from_rgb8((c >> 16) as u8, (c >> 8) as u8, *c as u8))
}

/// How much is in the folder and of what kinds it is.
fn usage_bar(app: &App) -> El<'_> {
    let p = &app.palette;
    let size = app.config.font.size;
    let folder = app.usage_here();
    let room = app.pane_size().width - 30.0;
    let mut about = String::new();
    if let Some(folder) = folder {
        about = t!("{} in {}", human_size(folder.size), count(folder.files as usize, Noun::File));
        if folder.closed > 0 {
            about = format!("{about} · {}", t!("without access: {}", count(folder.closed as usize, Noun::Folder)));
        }
        if let Some(space) = app.usage.as_ref().and_then(|u| u.space) {
            let free = t!("{} of {}", human_size(space.free), human_size(space.total));
            about = format!("{about} · {}: {free}", t!("Free space"));
        }
    }
    let clean = button(text(t!("Clean Up…")).size(size).wrapping(text::Wrapping::None))
        .padding([8, 18])
        .style(primary(p))
        .on_press_maybe(folder.map(|_| Message::Act(Action::Clean)));
    let files = button(text(t!("Show Files")).size(size).wrapping(text::Wrapping::None))
        .padding([8, 18])
        .style(soft(p))
        .on_press(Message::Act(Action::Usage));
    let buttons = text_width(t!("Clean Up…"), size) + text_width(t!("Show Files"), size) + 96.0;
    let about = text(shorten(&about, (room - buttons).max(40.0), size)).size(size).color(p.muted);
    let top = row![about.width(Length::Fill).wrapping(text::Wrapping::None), files, clean]
        .spacing(8)
        .align_y(Alignment::Center);
    let mut bar = row![].spacing(2);
    let mut names = Vec::new();
    let kinds = folder.map_or([0; usage::KINDS], |f| f.kinds);
    let total = kinds.iter().sum::<u64>().max(1);
    for (kind, sum) in kinds.into_iter().enumerate().filter(|(_, sum)| *sum > 0) {
        let color = kind_color(p, kind);
        let portion = (sum as f64 / total as f64 * 1000.0) as u16;
        if portion > 2 {
            bar = bar.push(container(space()).width(Length::FillPortion(portion)).height(10).style(tinted(color, TINY)));
        }
        let name = text(usage::kind_title(kind)).size(size - 1.0).wrapping(text::Wrapping::None);
        let label = text(human_size(sum)).size(size - 1.0).color(p.muted).wrapping(text::Wrapping::None);
        let dot = container(space()).width(10).height(10).style(tinted(color, FULL));
        names.push((sum, row![dot, name, label].spacing(6).align_y(Alignment::Center).into()));
    }
    // What does not fit into a narrow window is the least of it.
    names.sort_by_key(|(sum, _)| std::cmp::Reverse(*sum));
    let legend = row(names.into_iter().map(|(_, name)| name)).spacing(16).align_y(Alignment::Center);
    let bar: El<'_> = if folder.is_some_and(|f| f.size > 0) {
        bar.into()
    } else {
        container(space()).width(Length::Fill).height(10).style(tinted(p.hover(), TINY)).into()
    };
    let legend = scrollable(legend).direction(scrollable::Direction::Horizontal(
        scrollable::Scrollbar::new().width(0).scroller_width(0),
    ));
    let rows = column![container(top).height(BANNER - 6.0).align_y(Alignment::Center), bar, legend].spacing(8);
    container(rows).height(app.usage_height()).padding([0, 15]).into()
}

/// Narrows a search down by place, type, size and date.
fn filters(app: &App) -> El<'_> {
    let p = &app.palette;
    let size = app.config.font.size - 1.0;
    let filter = &app.tab().filter;
    let chip = |label: &str, on: bool, menu: bool| {
        let color = if on { p.on_selection() } else { p.text };
        let mut content = row![text(label.to_string()).size(size).color(color).wrapping(text::Wrapping::None)]
            .spacing(3)
            .align_y(Alignment::Center);
        if menu {
            content = content.push(sym("down", 16.0, color));
        }
        button(content).padding(roomy(app, 6, 13)).style(move |theme, status| flat(p, on, FULL)(theme, status))
    };
    let switch = |label: &str, on: bool, next: Filter| -> El<'_> {
        chip(label, on, false).on_press(Message::Filter(next)).into()
    };
    let drop = app.fit(34.0, 52.0);
    let choice = |label: &str, on: bool, part: FilterPart| -> El<'_> {
        let chip = chip(label, on, true).on_press(Message::Nothing);
        hit_button(chip, move |pointer| match pointer {
            Pointer::Press { button: mouse::Button::Left, window, at, .. } => {
                Some(Message::FilterMenu(part, Point::new(window.x - at.x, window.y - at.y + drop)))
            }
            _ => None,
        })
    };
    let kind = filter.kind.map_or(t!("Any type"), |k| k.title());
    let sizes = app::sizes();
    let bytes = filter.size.and_then(|s| sizes.iter().find(|o| o.1 == s)).map_or(t!("Any size"), |o| o.0);
    let periods = app::periods();
    let days = filter.days.and_then(|d| periods.iter().find(|o| o.1 == d)).map_or(t!("Any time"), |o| o.0);
    let mut bar = row![].spacing(6).align_y(Alignment::Center);
    if app.tab().location.path().is_some() {
        bar = bar
            .push(switch(t!("Names"), !filter.contents, Filter { contents: false, ..filter.clone() }))
            .push(switch(t!("Contents"), filter.contents, Filter { contents: true, ..filter.clone() }))
            .push(container(space()).width(1).height(20).style(tinted(p.border(), 0.0)))
            .push(switch(t!("Subfolders"), filter.deep, Filter { deep: !filter.deep, ..filter.clone() }));
    }
    bar = bar
        .push(choice(kind, filter.kind.is_some(), FilterPart::Kind))
        .push(choice(bytes, filter.size.is_some(), FilterPart::Size))
        .push(choice(days, filter.days.is_some(), FilterPart::Date));
    let bar = scrollable(bar).direction(scrollable::Direction::Horizontal(
        scrollable::Scrollbar::new().width(0).scroller_width(0),
    ));
    container(bar).height(app.filters_height()).padding([0, PAD as u16]).align_y(Alignment::Center).into()
}

/// Below the files while they are chosen for another program.
fn chooser(app: &App) -> El<'_> {
    let Some(chooser) = &app.chooser else { return space().into() };
    let p = &app.palette;
    let size = app.config.font.size;
    let mut bar = row![].spacing(8).align_y(Alignment::Center);
    if chooser.request.save {
        bar = bar.push(
            text_input(t!("Name"), &chooser.name)
                .id(app::NAME_INPUT)
                .on_input(Message::ChooserName)
                .on_submit(Message::Chosen)
                .size(size)
                .padding(roomy(app, 8, 16))
                .width(Length::Fill)
                .style(input(p, true)),
        );
    } else {
        bar = bar.push(space().width(Length::Fill));
    }
    if let Some((label, _)) = chooser.request.filters.get(chooser.filter) {
        let content = row![text(shorten(label, 170.0, size)).size(size), sym("down", 18.0, p.text)].spacing(4);
        let filter = button(content.align_y(Alignment::Center)).padding(roomy(app, 9, 16)).style(soft(p)).on_press(Message::Nothing);
        let rows = chooser.request.filters.len() as f32;
        let height = rows * app.menu_row() + 20.0;
        bar = bar.push(hit_button(filter, move |pointer| match pointer {
            Pointer::Press { button: mouse::Button::Left, window, at, .. } => {
                Some(Message::ChooserFilters(Point::new(window.x - at.x, window.y - at.y - height)))
            }
            _ => None,
        }));
    }
    let ready = !chooser.request.save || !chooser.name.trim().is_empty();
    bar = bar
        .push(button(text(t!("Cancel")).size(size)).padding(roomy(app, 9, 20)).style(soft(p)).on_press(Message::Act(Action::Quit)))
        .push(
            button(text(chooser.accept()).size(size).font(bold()))
                .padding(roomy(app, 9, 22))
                .style(primary(p))
                .on_press_maybe(ready.then_some(Message::Chosen)),
        );
    container(bar).height(app.foot()).padding(Padding { top: GAP, ..Padding::ZERO }).align_y(Alignment::Center).into()
}

struct Columns {
    size: f32,
    kind: f32,
    modified: f32,
}

fn columns(app: &App) -> Columns {
    let width = app.pane_size().width;
    let size = app.config.font.size - 1.0;
    let fit = |sample: &str| text_width(sample, size) + 28.0;
    if matches!(app.tab().location, Location::Usage(_)) {
        return Columns {
            size: fit("999.9 bytes").max(fit(t!("Size"))),
            kind: if width > 560.0 { (width * 0.28).min(320.0) } else { 0.0 },
            modified: 0.0,
        };
    }
    Columns {
        size: if width > 420.0 { fit("999.9 bytes").max(fit(t!("Size"))) } else { 0.0 },
        kind: if width > 720.0 { [t!("Document"), t!("Image"), t!("Archive"), t!("Program")].map(fit).into_iter().fold(0.0, f32::max) } else { 0.0 },
        modified: if width > 560.0 { fit(&t!("Yesterday {}", "00:00")).max(fit(&t!("Today {}", "00:00"))).max(fit(t!("Modified"))) } else { 0.0 },
    }
}

fn list_head(app: &App) -> El<'_> {
    let p = &app.palette;
    let tab = app.tab();
    let widths = columns(app);
    let head = |label: &'static str, sort: Sort, width: Length| {
        let mut content = row![text(label).size(app.config.font.size - 1.0).color(p.muted).font(bold())]
            .spacing(4)
            .align_y(Alignment::Center);
        if tab.sort == sort {
            content = content.push(sym(if tab.descending { "down" } else { "up" }, 16.0, p.muted));
        }
        button(content).padding([app.fit(6.0, 13.0), 10.0]).width(width).style(flat(p, false, FULL)).on_press(Message::SortBy(sort))
    };
    let mut bar = row![head(t!("Name"), Sort::Name, Length::Fill)];
    if matches!(app.tab().location, Location::Usage(_)) {
        bar = bar.push(head(t!("Size"), Sort::Size, Length::Fixed(widths.size + widths.kind)));
        return container(bar).height(app.list_head()).padding([0, PAD as u16]).align_y(Alignment::Center).into();
    }
    for (label, sort, width) in [
        (t!("Size"), Sort::Size, widths.size),
        (t!("Type"), Sort::Type, widths.kind),
        (t!("Modified"), Sort::Modified, widths.modified),
    ] {
        if width > 0.0 {
            bar = bar.push(head(label, sort, Length::Fixed(width)));
        }
    }
    container(bar).height(app.list_head()).padding([0, PAD as u16]).align_y(Alignment::Center).into()
}

fn pane(app: &App) -> El<'_> {
    let tab = app.tab();
    let geo = app.geometry();
    let content: El<'_> = if let Some(error) = &tab.error {
        empty(app, if error == t!("You do not have permission to open this folder") { "lock" } else { "warning" }, error)
    } else if let Some((files, bytes)) = app.counting().filter(|_| matches!(tab.location, Location::Usage(_))) {
        empty(app, "drive", t!("Counting… {} in {}", human_size(bytes), count(files as usize, Noun::File)))
    } else if tab.shown.is_empty() {
        let (icon, label) = if tab.searching {
            ("search", t!("Searching…"))
        } else if tab.search.is_some() {
            ("search", t!("Nothing found"))
        } else if tab.loading {
            ("folder", t!("Loading…"))
        } else if tab.location == Location::Trash {
            ("trash", t!("Trash is empty"))
        } else if tab.location == Location::Recent {
            ("history", t!("Files you open will appear here"))
        } else {
            ("folder", t!("Folder is empty"))
        };
        empty(app, icon, label)
    } else {
        files(app, geo)
    };
    let (scroll, hovered, ctrl) = (tab.scroll, app.hovered, app.mods.control());
    let active = !matches!(app.drag, Drag::None);
    let blocked = app.over.is_some() && active;
    let (scene, side) = app.scene;
    let content = appear(app, content, scene, side * 36.0, if side == 0.0 { 8.0 } else { 0.0 })
        .shift(app.swipe_shift().0)
        .clip();
    hit(content, move |pointer| match pointer {
        Pointer::Move(_) if active => Some(Message::Pane(pointer)),
        Pointer::Move(at) => {
            let under = geo.at(Point::new(at.x, at.y + scroll));
            (under != hovered).then_some(Message::Hover(under))
        }
        Pointer::Leave if hovered.is_none() && !blocked => None,
        Pointer::Wheel { .. } if !ctrl => None,
        _ => Some(Message::Pane(pointer)),
    })
}

fn empty<'a>(app: &App, icon: &'static str, label: impl text::IntoFragment<'a>) -> El<'a> {
    let p = &app.palette;
    let faint = alpha(p.muted, 0.7);
    center(
        column![shape(icon, 96.0, alpha(p.muted, 0.5), true), text(label).size(app.config.font.size + 5.0).font(bold()).color(faint)]
            .spacing(14)
            .align_x(Alignment::Center),
    )
    .into()
}

fn files(app: &App, geo: Geometry) -> El<'_> {
    let tab = app.tab();
    let rows = geo.visible_rows(tab.scroll);
    let mut body = column![space().height(geo.row_top(rows.start))];
    for at in rows.clone() {
        if geo.list {
            body = body.push(list_row(app, geo, at));
            continue;
        }
        let range = at * geo.cols..((at + 1) * geo.cols).min(geo.count);
        body = body.push(row(range.map(|index| cell(app, geo, index))).height(geo.cell.height));
    }
    let below = geo.height() - geo.row_top(rows.end);
    body = body.push(space().height(below.max(0.0)));
    let body = container(body).padding([0, PAD as u16]).width(Length::Fill);
    let layer: El<'_> = match &app.drag {
        Drag::Band { from, to, .. } if from.distance(*to) > 3.0 => {
            let area = app::band(*from, *to);
            let accent = app.palette.accent;
            let x = area.x.max(0.0);
            let y = area.y.max(0.0);
            let width = (area.x + area.width).min(geo.view.width) - x;
            let height = (area.y + area.height).min(geo.height()) - y;
            let frame = container(space()).width(width.max(0.0)).height(height.max(0.0)).style(move |_| container::Style {
                background: Some(alpha(accent, 0.16).into()),
                border: Border { color: alpha(accent, 0.7), width: 1.0, radius: SMALL.into() },
                ..Default::default()
            });
            pin(frame).x(x).y(y).into()
        }
        _ => space().into(),
    };
    scrollable(stack![body, layer])
        .id(FILES)
        .direction(thin(app))
        .width(Length::Fill)
        .height(Length::Fill)
        .on_scroll(|view| Message::Scrolled(view.absolute_offset().y))
        .style(scroll_style(&app.palette))
        .into()
}

fn picture<'a>(app: &App, entry: &Entry, size: f32) -> El<'a> {
    let big = size >= 40.0;
    let thumb = if big || app.tab().mode == Mode::List {
        app.thumbs.get(&(entry.path.clone(), entry.mtime)).cloned().flatten()
    } else {
        None
    };
    let hidden = entry.hidden() || app.clip.as_ref().is_some_and(|c| c.cut && c.paths.contains(&entry.path));
    let opacity: f32 = if hidden { 0.5 } else { 1.0 };
    let art: El<'a> = match (thumb, app.icon(entry)) {
        (Some(handle), _) => image(handle)
            .width(Length::Shrink)
            .height(Length::Shrink)
            .content_fit(iced::ContentFit::ScaleDown)
            .border_radius(if big { SMALL } else { TINY })
            .opacity(opacity)
            .into(),
        (None, Icon::Svg(handle)) => svg(handle).width(size).height(size).opacity(opacity).into(),
        (None, Icon::Image(handle)) => image(handle).width(size).height(size).opacity(opacity).into(),
    };
    let framed = center(art).width(size).height(size).padding(0);
    let mut layers = stack![framed];
    // The icons of a list are too small to carry badges, so its rows show them beside the name.
    let badge_size = (size * 0.4).clamp(20.0, 34.0);
    let p = &app.palette;
    if let Some(status) = app.marks.get(&entry.path).filter(|_| big) {
        let (icon, _, color) = mark(p, *status);
        let badge = badge(p, icon, badge_size, color);
        layers = layers.push(container(badge).width(size).height(size).align_x(Alignment::End));
    }
    if entry.link && big {
        let badge = badge(p, "link", badge_size, p.text);
        layers = layers
            .push(container(badge).width(size).height(size).align_x(Alignment::End).align_y(Alignment::End));
    }
    layers.into()
}

/// A filled circle with an icon, set off from what is below it.
fn badge<'a>(p: &Palette, icon: &'static str, size: f32, color: Color) -> El<'a> {
    let ring = Color { a: 1.0, ..p.background };
    let disc = container(shape(icon, (size * 0.72).round(), ring, true)).center(size - 4.0).style(tinted(color, FULL));
    container(disc).center(size).style(tinted(ring, FULL)).into()
}

/// The icon, the name and the color of a file that Git sees as changed.
fn mark(p: &Palette, status: Status) -> (&'static str, &'static str, Color) {
    let back = p.background;
    let dark = 0.299 * back.r + 0.587 * back.g + 0.114 * back.b < 0.5;
    let pick = |on_dark: u32, on_light: u32| {
        let hex = if dark { on_dark } else { on_light };
        Color::from_rgb8((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
    };
    match status {
        Status::New => ("plus", t!("New"), pick(0x7ee08a, 0x1a7f37)),
        Status::Staged => ("check", t!("Staged"), pick(0x7cc4ff, 0x0969da)),
        Status::Modified => ("edit", t!("Changed"), pick(0xffc857, 0x9a6700)),
        Status::Deleted => ("minus", t!("Deleted"), p.danger),
        Status::Conflict => ("alert", t!("Conflict"), p.danger),
    }
}

/// The name of a changed file has the color of its mark.
fn name_color(app: &App, entry: &Entry) -> Color {
    match app.marks.get(&entry.path) {
        Some(status) => mark(&app.palette, *status).2,
        None if entry.hidden() => app.palette.muted,
        None => app.palette.text,
    }
}

fn doing(doing: Doing) -> &'static str {
    match doing {
        Doing::Merge => t!("Merge in progress"),
        Doing::Rebase => t!("Rebase in progress"),
        Doing::CherryPick => t!("Cherry-pick in progress"),
        Doing::Revert => t!("Revert in progress"),
        Doing::Bisect => t!("Bisect in progress"),
    }
}

const MARKS: [Status; 5] = [Status::Conflict, Status::Modified, Status::Deleted, Status::Staged, Status::New];

/// The branch, what changed and the last commit, below the files of a repository.
fn git_line<'a>(app: &'a App, repo: &'a git::Repo) -> El<'a> {
    let p = &app.palette;
    let size = app.config.font.size;
    let width = app.pane_size().width - 36.0;
    let branch = shorten(repo.head(), (width * 0.35).max(90.0), size);
    let mut used = text_width(&branch, size) * 1.08 + 40.0;
    let mut bar = row![
        sym(if repo.branch.is_some() { "branch" } else { "commit" }, 20.0, p.accent),
        text(branch).size(size).font(bold()).wrapping(text::Wrapping::None)
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    for (icon, number) in [("up", repo.ahead), ("down", repo.behind)] {
        if number > 0 {
            let label = number.to_string();
            used += text_width(&label, size) + 28.0;
            bar = bar.push(row![sym(icon, 18.0, p.muted), text(label).size(size).color(p.muted)].align_y(Alignment::Center));
        }
    }
    if let Some(state) = repo.doing {
        used += text_width(doing(state), size - 1.0) + 32.0;
        bar = bar.push(pill(p, doing(state), size - 1.0, p.danger));
    }
    for status in MARKS {
        let number = repo.count(status);
        if number > 0 {
            let (icon, _, color) = mark(p, status);
            let label = number.to_string();
            used += text_width(&label, size) + 36.0;
            let part = row![sym(icon, 18.0, color), text(label).size(size).color(color)].spacing(3);
            bar = bar.push(part.align_y(Alignment::Center));
        }
    }
    if repo.changes.is_empty() {
        used += text_width(t!("No changes"), size) + 10.0;
        bar = bar.push(text(t!("No changes")).size(size).color(p.muted).wrapping(text::Wrapping::None));
    }
    bar = bar.push(space().width(Length::Fill));
    if let Some(last) = &repo.last {
        let time = human_time(last.time);
        let room = width - used - text_width(&time, size) - 50.0;
        if room > 70.0 {
            let label = format!("{} · {time}", shorten(&last.subject, room, size));
            bar = bar.push(sym("commit", 18.0, p.muted));
            bar = bar.push(text(label).size(size).color(p.muted).wrapping(text::Wrapping::None));
        }
    }
    let line = button(bar.height(Length::Fill))
        .width(Length::Fill)
        .height(app.git_height() - GAP)
        .padding([0, 14])
        .style(flat(p, false, FULL))
        .on_press(Message::Act(Action::Git));
    container(line).height(app.git_height()).padding(Padding { top: GAP, ..Padding::ZERO }).clip(true).into()
}

/// A word on a light shade of its color.
fn pill<'a>(p: &Palette, label: &'a str, size: f32, color: Color) -> El<'a> {
    container(text(label).size(size).color(color).wrapping(text::Wrapping::None))
        .padding([3, 10])
        .style(tinted(alpha(color, 0.16), p.round(FULL)))
        .into()
}

fn git_dialog<'a>(app: &'a App, part: GitPart, details: Option<&'a git::Details>) -> El<'a> {
    let p = &app.palette;
    let size = app.config.font.size;
    let Some(repo) = &app.repo else { return space().into() };
    let room = (660.0 * stretch(size)).min(app.size.width - 24.0) - 48.0;
    let fact = |icon: &'static str, label: &'a str, value: String| {
        row![
            sym(icon, 20.0, p.muted),
            text(label).size(size).color(p.muted).width(130.0 * stretch(size)),
            text(shorten(&value, room - 130.0 * stretch(size) - 44.0, size)).size(size).wrapping(text::Wrapping::None)
        ]
        .spacing(10)
        .align_y(Alignment::Center)
    };
    let mut name = row![
        sym("branch", 26.0, p.accent),
        text(shorten(repo.head(), room * 0.6, size + 6.0)).size(size + 6.0).font(bold()).wrapping(text::Wrapping::None)
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if repo.branch.is_none() {
        name = name.push(pill(p, t!("no branch"), size - 1.0, p.muted));
    }
    if let Some(state) = repo.doing {
        name = name.push(pill(p, doing(state), size - 1.0, p.danger));
    }
    let tracking = match &repo.upstream {
        None => t!("not set").to_string(),
        Some(name) => {
            let state = match (repo.ahead, repo.behind) {
                (0, 0) => t!("up to date").to_string(),
                (ahead, 0) => t!("{} to push", ahead),
                (0, behind) => t!("{} to pull", behind),
                (ahead, behind) => format!("{}, {}", t!("{} to push", ahead), t!("{} to pull", behind)),
            };
            format!("{name} · {state}")
        }
    };
    let mut facts = column![
        fact("folder", t!("Folder"), places::pretty(&repo.root)),
        fact("cloud", t!("Upstream"), tracking),
    ]
    .spacing(8);
    if let Some(details) = details {
        if let Some(remote) = &details.remote {
            facts = facts.push(fact("globe", t!("Address"), remote.clone()));
        }
        if let Some(tag) = &details.tag {
            facts = facts.push(fact("tag", t!("Latest tag"), tag.clone()));
        }
    }
    if repo.stashes > 0 {
        facts = facts.push(fact("archive", t!("Stashed"), repo.stashes.to_string()));
    }
    let chip = |label: String, to: GitPart| {
        let chip = button(text(label).size(size)).padding(roomy(app, 8, 16)).on_press(Message::GitPart(to));
        if part == to { chip.style(primary(p)) } else { chip.style(soft(p)) }
    };
    let commits = details.map_or(String::new(), |d| format!(" {}", d.commits));
    let branches = details.map_or(String::new(), |d| format!(" {}", d.branches.len()));
    let mut parts = row![
        chip(format!("{} {}", t!("Changes"), repo.changes.len()), GitPart::Changes),
        chip(format!("{}{commits}", t!("Commits")), GitPart::Commits),
        chip(format!("{}{branches}", t!("Branches")), GitPart::Branches),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let (added, removed) = details.map_or((0, 0), |d| d.lines.values().fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1)));
    let (green, red) = (mark(p, Status::New).2, p.danger);
    let lines = |added: u64, removed: u64| {
        row![text(format!("+{added}")).size(size - 1.0).color(green), text(format!("−{removed}")).size(size - 1.0).color(red)]
            .spacing(6)
    };
    if added + removed > 0 {
        parts = parts.push(space().width(Length::Fill)).push(lines(added, removed));
    }
    let empty = |label: &'a str| center(text(label).size(size).color(p.muted)).height(120);
    let inner = room - 44.0;
    let mut list = column![].spacing(2).padding(Padding { right: 12.0, ..Padding::ZERO });
    match (part, details) {
        (GitPart::Changes, _) if repo.changes.is_empty() => list = list.push(empty(t!("No changes"))),
        (GitPart::Changes, _) => {
            let mut changes: Vec<_> = repo.changes.iter().collect();
            changes.sort_by_key(|c| MARKS.iter().position(|s| *s == c.status));
            for change in changes.iter().take(300) {
                let (icon, label, color) = mark(p, change.status);
                let path = change.path.strip_prefix(&repo.root).unwrap_or(&change.path).to_string_lossy();
                let mut line = row![
                    badge(p, icon, 24.0, color),
                    text(shorten(&path, inner - text_width(label, size) - 150.0, size))
                        .size(size)
                        .width(Length::Fill)
                        .wrapping(text::Wrapping::None),
                ]
                .spacing(10)
                .align_y(Alignment::Center);
                if let Some((added, removed)) = details.and_then(|d| d.lines.get(&change.path)) {
                    line = line.push(lines(*added, *removed));
                }
                let line = line.push(pill(p, label, size - 2.0, color));
                let show = Message::GitShow(change.path.clone());
                list = list.push(button(line).width(Length::Fill).padding([5, 8]).style(flat(p, false, MEDIUM)).on_press(show));
            }
            if changes.len() > 300 {
                let more = t!("more than {}", count(300, Noun::File));
                list = list.push(container(text(more).size(size).color(p.muted)).padding([6, 8]));
            }
        }
        (_, None) => list = list.push(empty(t!("Loading…"))),
        (GitPart::Commits, Some(details)) if details.log.is_empty() => list = list.push(empty(t!("No commits yet"))),
        (GitPart::Commits, Some(details)) => {
            for commit in &details.log {
                let refs = shorten(&commit.refs, inner * 0.35, size - 2.0);
                let free = inner - if refs.is_empty() { 60.0 } else { text_width(&refs, size - 2.0) + 90.0 };
                let mut top = row![text(shorten(&commit.subject, free, size)).size(size).wrapping(text::Wrapping::None)]
                    .spacing(8)
                    .align_y(Alignment::Center);
                if !refs.is_empty() {
                    let label = text(refs).size(size - 2.0).color(p.accent).wrapping(text::Wrapping::None);
                    top = top.push(container(label).padding([2, 8]).style(tinted(alpha(p.accent, 0.16), p.round(FULL))));
                }
                let about = format!("{} · {} · {}", commit.id, commit.author, human_time(commit.time));
                let about = text(shorten(&about, inner - 60.0, size - 1.0)).size(size - 1.0).color(p.muted);
                let line = row![sym("commit", 22.0, p.muted), column![top, about].spacing(2)].spacing(10);
                list = list.push(container(line.align_y(Alignment::Center)).padding([5, 8]));
            }
        }
        (GitPart::Branches, Some(details)) => {
            for branch in &details.branches {
                let color = if branch.current { p.accent } else { p.muted };
                let name = text(shorten(&branch.name, inner * 0.6, size)).size(size).wrapping(text::Wrapping::None);
                let name = if branch.current { name.font(bold()).color(p.accent) } else { name };
                let about = format!("{} · {}", human_time(branch.time), branch.subject);
                let about = text(shorten(&about, inner - 60.0, size - 1.0)).size(size - 1.0).color(p.muted);
                let icon = sym(if branch.current { "check" } else { "branch" }, 22.0, color);
                let line = row![icon, column![name, about].spacing(2)].spacing(10).align_y(Alignment::Center);
                list = list.push(container(line).padding([5, 8]));
            }
        }
    }
    let height = (app.size.height - 400.0).clamp(140.0, 340.0);
    let list = scrollable(list).height(height).width(Length::Fill).direction(thin(app)).style(scroll_style(p));
    let close = button(text(t!("Close")).size(size).align_x(Alignment::Center).width(Length::Fill))
        .width(Length::Fill)
        .padding([10, 16])
        .style(soft(p))
        .on_press(Message::CloseDialog);
    column![name, facts, parts, container(list).padding([10, 10]).style(plate(p, LARGE)), close].spacing(14).into()
}

fn item_style(app: &App, index: usize) -> impl Fn(&iced::Theme) -> container::Style + use<> {
    let p = &app.palette;
    let tab = app.tab();
    let selected = tab.selected.contains(&tab.shown[index].path);
    let hovered = app.hovered == Some(index) && matches!(app.drag, Drag::None | Drag::Pressed { .. });
    let target = matches!(&app.drag, Drag::Items { target: Some(at), .. } if *at == index);
    let cursor = tab.cursor == Some(index) && !selected && !tab.selected.is_empty();
    let background = if target {
        alpha(p.accent, 0.5)
    } else if selected {
        p.selection()
    } else if hovered {
        p.hover()
    } else {
        Color::TRANSPARENT
    };
    let line = if target || cursor {
        p.accent
    } else if hovered && p.lines && !selected {
        p.border()
    } else {
        Color::TRANSPARENT
    };
    let width = if p.lines { 1.0 } else { 1.5 };
    let radius = p.round(if tab.mode == Mode::Grid { LARGE } else { MEDIUM });
    move |_| container::Style {
        background: Some(background.into()),
        border: Border { color: line, width: if line.a > 0.0 { width } else { 0.0 }, radius: radius.into() },
        ..Default::default()
    }
}

fn cell(app: &App, geo: Geometry, index: usize) -> El<'_> {
    let entry = &app.tab().shown[index];
    let size = app.config.font.size;
    let label = two_lines(&entry.name, geo.cell.width - 22.0, size);
    let color = name_color(app, entry);
    let content = column![
        picture(app, entry, app.zoom),
        text(label)
            .size(size)
            .line_height(text::LineHeight::Absolute(app.line().into()))
            .color(color)
            .align_x(Alignment::Center)
            .wrapping(text::Wrapping::None),
    ]
    .spacing(6)
    .width(Length::Fill)
    .align_x(Alignment::Center);
    let body = container(content).width(Length::Fill).height(Length::Fill).padding([8, 6]).clip(true).style(item_style(app, index));
    container(body).width(geo.cell.width).height(geo.cell.height).padding(3).into()
}

fn list_row(app: &App, geo: Geometry, index: usize) -> El<'_> {
    let p = &app.palette;
    let entry = &app.tab().shown[index];
    let size = app.config.font.size;
    let widths = columns(app);
    let chosen = p.lines && app.tab().selected.contains(&entry.path);
    let quiet = if chosen { p.on_selection() } else { p.muted };
    let icon = app.fit((app.line() * 1.3).round(), (app.line() * 1.8).round());
    let room = geo.cell.width - widths.size - widths.kind - widths.modified - icon - 38.0;
    let color = name_color(app, entry);
    let mut badges = row![].spacing(6).align_y(Alignment::Center);
    let mut taken = 0.0;
    if entry.link {
        badges = badges.push(badge(p, "link", icon.min(26.0), p.text));
        taken += icon.min(26.0) + 10.0;
    }
    if let Some(status) = app.marks.get(&entry.path) {
        let (icon_name, label, color) = mark(p, *status);
        let wide = text_width(label, size - 2.0) + 30.0;
        if room > 260.0 {
            badges = badges.push(pill(p, label, size - 2.0, color));
            taken += wide;
        } else {
            badges = badges.push(badge(p, icon_name, icon.min(26.0), color));
            taken += icon.min(26.0) + 10.0;
        }
    }
    let room = room - taken;
    let mut content = row![
        space().width(10),
        picture(app, entry, icon),
        space().width(12),
        text(shorten(&entry.name, room, size)).size(size).color(color).width(Length::Fill).wrapping(text::Wrapping::None),
        badges,
        space().width(if taken > 0.0 { 12.0 } else { 0.0 }),
    ]
    .align_y(Alignment::Center);
    if let Some(folder) = app.usage_here() {
        content = content.push(share(app, folder, entry.size, &widths));
        return container(content).width(Length::Fill).height(geo.cell.height).align_y(Alignment::Center).style(item_style(app, index)).into();
    }
    let size_text = if entry.dir { "—".into() } else { human_size(entry.size) };
    for (value, width) in [
        (size_text, widths.size),
        (entry.kind(), widths.kind),
        (human_time(entry.mtime), widths.modified),
    ] {
        if width > 0.0 {
            content = content.push(
                container(text(shorten(&value, width - 16.0, size - 1.0)).size(size - 1.0).color(quiet).wrapping(text::Wrapping::None))
                    .width(width)
                    .padding([0, 10]),
            );
        }
    }
    container(content).width(Length::Fill).height(geo.cell.height).align_y(Alignment::Center).style(item_style(app, index)).into()
}

/// The size of a file, and which part of its folder that is.
fn share<'a>(app: &App, folder: &Folder, bytes: u64, widths: &Columns) -> El<'a> {
    let p = &app.palette;
    let size = app.config.font.size - 1.0;
    let part = (bytes as f64 / folder.size.max(1) as f64).min(1.0) as f32;
    let label = |value: String| text(value).size(size).color(p.muted).wrapping(text::Wrapping::None);
    let mut content = row![container(label(human_size(bytes))).width(widths.size).padding([0, 10])].align_y(Alignment::Center);
    if widths.kind > 0.0 {
        let (rail, full) = (p.pressed(), p.accent);
        let bar = progress_bar(0.0..=1.0, part).girth(6).style(move |_| progress_bar::Style {
            background: rail.into(),
            bar: full.into(),
            border: border::rounded(FULL),
        });
        let percent = if part > 0.0 && part < 0.01 { "<1%".into() } else { format!("{:.0}%", part * 100.0) };
        let percent = container(label(percent)).width(text_width("100%", size) + 20.0).padding([0, 8]);
        content = content.push(row![bar, percent].width(widths.kind).align_y(Alignment::Center));
    }
    content.into()
}

fn place<'a>(
    app: &App,
    icon: &'static str,
    name: &str,
    location: Location,
    drive: Option<&Drive>,
    space: Option<Space>,
) -> El<'a> {
    let p = &app.palette;
    let size = app.config.font.size;
    let unmounted = drive.is_some_and(|d| d.mount.is_none());
    let active = app.tab().location == location && !unmounted;
    let spot = match &location {
        Location::Dir(path) => Some(Spot::Dir(path.clone())),
        Location::Trash => Some(Spot::Trash),
        Location::Recent | Location::Usage(_) => None,
    };
    let target = spot.is_some() && app.over == spot && matches!(app.drag, Drag::Items { .. });
    let color = if unmounted {
        p.muted
    } else if active {
        p.on_selection()
    } else {
        p.text
    };
    let room = app.config.sidebar.width - if drive.is_some() { app.fit(112.0, 130.0) } else { 84.0 };
    let mut label = column![text(shorten(name, room, size)).size(size).color(color).wrapping(text::Wrapping::None)]
        .spacing(4)
        .width(Length::Fill);
    if let Some(space) = space {
        let used = space.used();
        let full = if used > 0.92 { p.danger } else if active { p.on_selection() } else { p.accent };
        let rail = if active { alpha(p.on_selection(), 0.25) } else { p.pressed() };
        let bar = progress_bar(0.0..=1.0, used).girth(4).style(move |_| progress_bar::Style {
            background: rail.into(),
            bar: full.into(),
            border: border::rounded(FULL),
        });
        let right = if drive.is_some() { 0.0 } else { 10.0 };
        label = label.push(container(bar).padding(Padding { right, ..Padding::ZERO }));
    }
    let mut content = row![shape(icon, app.fit(21.0, 24.0), color, active), label]
    .spacing(12)
    .height(Length::Fill)
    .align_y(Alignment::Center);
    if let Some(drive) = drive.filter(|d| d.mount.is_some()) {
        content = content.push(tool(app, "eject", 28.0, Message::Unmount(drive.device.clone(), true)));
    }
    let body = button(content)
        .padding(Padding { top: 0.0, right: 8.0, bottom: 0.0, left: 16.0 })
        .height(app.fit((app.line() * 2.2).round(), (app.line() * 2.8).round().max(52.0)))
        .width(Length::Fill)
        .style(if target { flat_target(p) } else { Box::new(flat(p, active, FULL)) });
    let dragging = matches!(app.drag, Drag::Items { .. });
    let over = app.over.is_some() && app.over == spot;
    let device = drive.map(|d| d.device.clone());
    hit(body, move |pointer| match pointer {
        Pointer::Press { .. } => {
            Some(Message::Place { location: location.clone(), device: device.clone(), pointer })
        }
        Pointer::Move(_) if dragging && !over && !unmounted && spot.is_some() => Some(Message::Over(spot.clone())),
        Pointer::Leave if dragging && over => Some(Message::Over(None)),
        _ => None,
    })
}

type ButtonStyle = Box<dyn Fn(&iced::Theme, button::Status) -> button::Style>;

fn flat_target(p: &Palette) -> ButtonStyle {
    let (bg, fg, radius) = (alpha(p.accent, 0.5), p.text, p.round(FULL));
    Box::new(move |_, _| button::Style {
        background: Some(bg.into()),
        text_color: fg,
        border: border::rounded(radius),
        ..Default::default()
    })
}

/// The sidebar at the side of the files, sliding in and out.
fn sidebar(app: &App) -> El<'_> {
    container(pin(places_list(app)).x(app.sidebar_width() - app.config.sidebar.width))
        .width(app.sidebar_width())
        .height(Length::Fill)
        .clip(true)
        .into()
}

/// The noise of the frame, for what looks like a part of it. It takes no more room than is there.
fn noise<'a>(app: &App) -> El<'a> {
    let p = &app.palette;
    if !p.grain {
        return space().into();
    }
    crate::frame::noise(p.sidebar, app.config.window.opacity).into()
}

/// The sidebar over the files, in a window that is too narrow for both.
fn drawer(app: &App) -> Option<El<'_>> {
    if !app.drawer || !app.narrow() {
        return None;
    }
    let p = &app.palette;
    let color = Color { a: 1.0, ..p.sidebar };
    let border = edge(if p.lines { p.border() } else { Color::TRANSPARENT }, border::right(p.corner(LARGE)));
    let body = container(stack![places_list(app)].push_under(noise(app))).height(Length::Fill).style(move |_| container::Style {
        background: Some(color.into()),
        border,
        shadow: Shadow { color: alpha(Color::BLACK, 0.4), offset: Vector::ZERO, blur_radius: 24.0 },
        ..Default::default()
    });
    let shade = hit(
        container(space()).width(Length::Fill).height(Length::Fill).style(tinted(alpha(Color::BLACK, 0.35), 0.0)),
        |pointer| matches!(pointer, Pointer::Press { .. }).then_some(Message::Act(Action::ToggleSidebar)),
    );
    let shade = appear(app, opaque(shade), 0, 0.0, 0.0);
    Some(stack![shade, appear(app, opaque(body), 0, -40.0, 0.0)].into())
}

/// What can be done with the selected files, or that the copied ones can be put here.
fn deeds(app: &App) -> El<'_> {
    let p = &app.palette;
    let size = app.config.font.size;
    let in_trash = app.tab().location == Location::Trash;
    let folder = app.tab().location.path().is_some();
    let deed = |icon: &'static str, label: &'static str, message: Message, color: Color| {
        (text_width(label, size - 2.0) + 20.0, icon, label, message, color)
    };
    let (close, about, list) = if app.selecting {
        let mut list = Vec::new();
        if in_trash {
            list.push(deed("restore", t!("Restore"), Message::Restore, p.text));
            list.push(deed("trash", t!("Delete"), Message::Act(Action::Delete), p.danger));
        } else {
            list.push(deed("copy", t!("Copy"), Message::Act(Action::Copy), p.text));
            if folder {
                list.push(deed("cut", t!("Cut"), Message::Act(Action::Cut), p.text));
                list.push(deed("edit", t!("Rename"), Message::Act(Action::Rename), p.text));
            }
            list.push(deed("trash", t!("Trash"), Message::Act(Action::Trash), p.danger));
        }
        list.push(deed("select", t!("Select All"), Message::Act(Action::SelectAll), p.text));
        list.push(deed("menu", t!("More"), Message::More, p.text));
        (Message::Deselect, app.tab().selected.len().to_string(), list)
    } else {
        let count = app.clip.as_ref().map_or(0, |clip| clip.paths.len());
        let paste = deed("paste", t!("Paste"), Message::Act(Action::Paste), p.accent);
        let new = deed("folder_new", t!("New Folder"), Message::Act(Action::NewFolder), p.text);
        (Message::NoPaste, count_items(count), vec![new, paste])
    };
    let height = app::DEEDS - 2.0 * GAP;
    let room = app.size.width - app.sidebar_width() - 2.0 * GAP - 60.0;
    let wanted: f32 = list.iter().map(|d| d.0.max(64.0) + 4.0).sum();
    // Without room for the words the symbols have to do.
    let words = wanted + text_width(&about, size) * 1.1 + 24.0 <= room;
    let least = ((room - 24.0) / list.len() as f32 - 4.0).clamp(40.0, 56.0);
    let mut bar = row![
        header_button(app, "close", false, Some(close)),
        text(about).size(size).font(bold()).width(Length::Fill).wrapping(text::Wrapping::None),
    ]
    .spacing(4)
    .align_y(Alignment::Center);
    for (width, icon, label, message, color) in list {
        let mut content = column![sym(icon, 26.0, color)].spacing(3).align_x(Alignment::Center);
        if words {
            content = content.push(text(label).size(size - 2.0).color(color).wrapping(text::Wrapping::None));
        }
        let width = if words { width.max(64.0) } else { least };
        bar = bar.push(button(center(content)).width(width).height(height).padding(0).style(flat(p, false, LARGE)).on_press(message));
    }
    let bar = container(bar.height(Length::Fill)).padding([0, 6]).height(height + GAP).style(plate(p, LARGE));
    container(bar).height(app::DEEDS).padding(Padding { top: GAP, ..Padding::ZERO }).into()
}

fn count_items(number: usize) -> String {
    count(number, Noun::Item)
}

fn places_list(app: &App) -> El<'_> {
    let p = &app.palette;
    let dir = |path: &std::path::Path| Location::Dir(path.to_path_buf());
    let head = row![
        header_button(app, "search", app.tab().search.is_some(), Some(search_message(app))),
        center(text(t!("Files")).size(app.config.font.size + 2.0).font(bold()).color(p.text)),
        header_button(app, "menu", false, Some(Message::MainMenu)),
    ]
    .align_y(Alignment::Center);
    let mut list = column![
        place(app, "home", t!("Home"), dir(&places::home()), None, None),
        place(app, "history", t!("Recent"), Location::Recent, None, None),
    ]
    .spacing(2);
    for item in &app.user_dirs {
        if app.bookmarks.iter().any(|b| b.path == item.path) {
            continue;
        }
        list = list.push(place(app, item.icon, &places::display_name(&item.path), dir(&item.path), None, None));
    }
    list = list.push(place(app, "trash", t!("Trash"), Location::Trash, None, None));
    let line = || container(space()).width(Length::Fill).height(1).style(tinted(p.border(), 0.0));
    if !app.bookmarks.is_empty() {
        list = list.push(container(line()).padding([6, 16]));
        for item in &app.bookmarks {
            let name = item.path.file_name().unwrap_or_default().to_string_lossy();
            let icon = app.folder_glyph(&item.path, &name).0.unwrap_or("folder");
            list = list.push(place(app, icon, &item.name, dir(&item.path), None, None));
        }
    }
    list = list.push(container(line()).padding([6, 16]));
    list = list.push(place(app, "drive", t!("Filesystem"), dir(std::path::Path::new("/")), None, app.root_space));
    for drive in &app.drives {
        let path = drive.mount.clone().unwrap_or_default();
        let icon = match drive.kind {
            Kind::Disk => "drive",
            Kind::Locked => "lock",
            Kind::Network => "server",
        };
        list = list.push(place(app, icon, &drive.name, Location::Dir(path), Some(drive), drive.space));
    }
    let body = scrollable(container(list).padding(Padding { top: 0.0, right: 4.0, bottom: 10.0, left: 12.0 }))
        .direction(thin(app))
        .height(Length::Fill)
        .style(scroll_style(p));
    let head = container(head)
        .height(app.header())
        .padding(Padding { right: 4.0, left: 12.0, ..Padding::ZERO })
        .align_y(Alignment::Center);
    container(column![head, body]).width(app.config.sidebar.width).height(Length::Fill).into()
}

fn status(app: &App) -> El<'_> {
    let p = &app.palette;
    let size = app.config.font.size - 1.0;
    let mut cards = column![].spacing(8).align_x(Alignment::End);
    for op in app.operations.iter().filter(|o| o.visible) {
        let mut info = column![
            text(shorten(&format!("{} {}", op.label, op.name), 290.0, size)).size(size),
            progress_bar(0.0..=1.0, op.progress).girth(5).style(|_| progress_bar::Style {
                background: p.selection().into(),
                bar: if op.paused { p.muted.into() } else { p.accent.into() },
                border: border::rounded(FULL),
            }),
        ]
        .spacing(8)
        .width(300);
        if let Some(detail) = op.detail() {
            info = info.push(text(shorten(&detail, 296.0, size - 1.0)).size(size - 1.0).color(p.muted));
        }
        let mut content = row![info].spacing(10).align_y(Alignment::Center);
        if op.pausable {
            content = content.push(tool(app, if op.paused { "play" } else { "pause" }, 30.0, Message::Pause(op.id)));
        }
        let content = content.push(tool(app, "close", 30.0, Message::Cancel(op.id)));
        cards = cards.push(appear(app, container(content).padding([12, 16]).style(card(p, LARGE)), op.id, 0.0, 10.0));
    }
    let mut corner = column![container(cards).padding(12)].align_x(Alignment::End);
    if let Some(label) = summary(app).filter(|_| !app.deeds()) {
        // Grows out of the frame, so it has the color of the frame and rounded inner corners.
        let color = alpha(p.sidebar, app.config.window.sidebar_opacity);
        let large = p.corner(LARGE);
        let radius = border::Radius { top_left: large, bottom_right: large, ..Default::default() };
        let body = container(stack![container(text(label).size(size)).padding([8, 16])].push_under(noise(app)));
        let notch: El<'_> = if p.lines {
            let border = edge(p.border(), radius);
            let style = move |_: &iced::Theme| container::Style { background: Some(color.into()), border, ..Default::default() };
            body.style(style).into()
        } else {
            let body = body.style(tinted(color, radius));
            column![fillet(large, color), row![fillet(large, color), body].align_y(Alignment::End)].align_x(Alignment::End).into()
        };
        corner = corner.push(appear(app, notch, 0, 0.0, GAP));
    }
    container(corner)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_x(Alignment::End)
        .align_y(Alignment::End)
        .into()
}

fn summary(app: &App) -> Option<String> {
    let entries = app.selection();
    let size: u64 = entries.iter().map(|e| e.size).sum();
    let only_dirs = entries.iter().all(|e| e.dir);
    let searching = app.tab().searching;
    match entries.as_slice() {
        [] if searching && !app.tab().shown.is_empty() => Some(t!("Searching…").into()),
        [] => None,
        [one] if one.dir => Some(t!("\"{}\" selected", shorten(&one.name, 320.0, app.config.font.size))),
        [one] => Some(t!(
            "\"{}\" selected ({})",
            shorten(&one.name, 320.0, app.config.font.size),
            human_size(one.size)
        )),
        many if only_dirs => Some(t!("{} selected", count(many.len(), Noun::Folder))),
        many => Some(t!("{} selected ({})", count(many.len(), Noun::Item), human_size(size))),
    }
}

fn ghost(app: &App) -> Option<El<'_>> {
    let Drag::Items { paths, at, .. } = &app.drag else { return None };
    if app.incoming.is_some() {
        return None;
    }
    let p = &app.palette;
    let label = match paths.as_slice() {
        [one] => shorten(&one.file_name().unwrap_or_default().to_string_lossy(), 200.0, app.config.font.size),
        many => count(many.len(), Noun::Item),
    };
    let origin = app.pane_origin();
    let pill = container(text(label).size(app.config.font.size).color(p.on_accent))
        .padding([7, 16])
        .style(tinted(p.accent, p.round(FULL)));
    Some(pin(pill).x((origin.x + at.x + 14.0).max(0.0)).y((origin.y + at.y + 10.0).max(0.0)).into())
}

fn suggestions(app: &App) -> Option<El<'_>> {
    let edit = app.path_edit.as_ref().filter(|e| !e.suggestions.is_empty())?;
    let p = &app.palette;
    let size = app.config.font.size;
    let height = app.fit((app.line() * 1.9).round(), 50.0);
    let first = edit.selected.map_or(0, |i| i.saturating_sub(7));
    let mut list = column![];
    for (index, item) in edit.suggestions.iter().enumerate().skip(first).take(8) {
        let name = item.trim_end_matches('/').rsplit('/').next().unwrap_or(item);
        let folder = item.ends_with('/');
        let icon = sym(if folder { "folder" } else { "documents" }, 19.0, p.muted);
        let label = text(shorten(name, 400.0, size)).size(size).wrapping(text::Wrapping::None);
        list = list.push(
            button(row![icon, label].spacing(10).height(Length::Fill).align_y(Alignment::Center))
                .width(Length::Fill)
                .height(height)
                .padding([0, 12])
                .style(flat(p, edit.selected == Some(index), MEDIUM))
                .on_press(Message::PathPick(index)),
        );
    }
    let x = if app.narrow() { 12.0 } else { app.sidebar_width() + 100.0 };
    let width = (app.size.width - x - if app.narrow() { 12.0 } else { 110.0 }).clamp(160.0, 520.0);
    let body = container(list).padding(4).width(width).style(card(p, LARGE));
    Some(appear(app, pin(opaque(body)).x(x).y(app.header() - 4.0), 0, 0.0, -8.0).into())
}

fn toast<'a>(app: &'a App, toast: &'a Toast, leaving: bool) -> El<'a> {
    let p = &app.palette;
    let size = app.config.font.size;
    let mut content = row![].spacing(12).align_y(Alignment::Center);
    if toast.error {
        content = content.push(shape("warning", 21.0, p.danger, true));
    }
    content = content.push(container(text(&toast.text).size(size)).max_width(460));
    if toast.undo {
        content = content.push(
            button(text(t!("Undo")).size(size).font(bold())).padding(roomy(app, 6, 14)).style(flat(p, true, FULL)).on_press(Message::UndoLast),
        );
    }
    content = content.push(
        tool(app, "close", 30.0, Message::CloseToast),
    );
    let body = container(content).padding(Padding { top: 9.0, right: 10.0, bottom: 9.0, left: 20.0 }).style(card(p, HUGE));
    let layer = container(opaque(body))
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(Padding { bottom: 22.0 + app.foot(), left: app.sidebar_width(), ..Padding::ZERO })
        .align_x(Alignment::Center)
        .align_y(Alignment::End);
    appear(app, layer, toast.id, 0.0, 18.0).leaving(leaving).into()
}

fn menu<'a>(app: &'a App, menu: &'a Menu, leaving: bool) -> El<'a> {
    let p = &app.palette;
    let size = app.config.font.size;
    let row_height = app.menu_row();
    let widest = menu.items.iter().fold(0.0_f32, |width, item| match item {
        MenuItem::Entry { label, hint, .. } => {
            let hint = hint.as_ref().map_or(0.0, |h| text_width(h, size - 2.0) + 22.0);
            width.max(text_width(label, size) + hint)
        }
        MenuItem::Separator => width,
    });
    let menu_width = (widest + 68.0).clamp(200.0, (app.size.width - 12.0).max(200.0));
    let mut height = 8.0;
    let mut list = column![];
    let last = menu.items.len().saturating_sub(1);
    for (index, item) in menu.items.iter().enumerate() {
        match item {
            MenuItem::Separator => {
                height += 9.0;
                let line = container(space()).width(Length::Fill).height(1).style(tinted(p.border(), 0.0));
                list = list.push(container(line).height(9).padding([4, 12]));
            }
            MenuItem::Entry { label, hint, message, danger, checked } => {
                height += row_height;
                let color = if *danger { p.danger } else { p.text };
                let on = *checked == Some(true);
                let mark: El<'_> = match if on { Some("check") } else { menu_symbol(message, *checked) } {
                    Some(name) => {
                        let tint = if *danger { p.danger } else if on { p.on_selection() } else { p.muted };
                        sym(name, 20.0, tint)
                    }
                    None => space().width(20).into(),
                };
                let mut content = row![mark].spacing(12).height(Length::Fill).align_y(Alignment::Center);
                let (top, bottom) =
                    (if index == 0 { MEDIUM } else { TINY }, if index == last { MEDIUM } else { TINY });
                let radius = if on || p.lines { p.round(MEDIUM).into() } else { border::top(top).bottom(bottom) };
                let style = flat(p, on, TINY);
                content = content.push(
                    text(label).size(size).color(color).width(Length::Fill).wrapping(text::Wrapping::None),
                );
                if let Some(hint) = hint {
                    content = content.push(text(hint).size(size - 2.0).color(p.muted));
                }
                list = list.push(
                    button(content)
                        .width(Length::Fill)
                        .height(row_height)
                        .padding([0, 12])
                        .style(move |theme, status| button::Style {
                            border: border::rounded(radius),
                            ..style(theme, status)
                        })
                        .on_press(message.clone()),
                );
            }
        }
    }
    let x = menu.at.x.min(app.size.width - menu_width - 6.0).max(4.0);
    let max = app.size.height - 12.0;
    let y = if menu.at.y + height > app.size.height - 6.0 { app.size.height - height - 6.0 } else { menu.at.y };
    let list = container(list).padding(Padding { right: if height > max { app.fit(0.0, 14.0) } else { 0.0 }, ..Padding::ZERO });
    let body: El<'_> =
        if height > max { scrollable(list).direction(thin(app)).style(scroll_style(p)).into() } else { list.into() };
    let body = container(body).padding(4).width(menu_width).max_height(max).style(card(p, LARGE));
    let backdrop = hit(space().width(Length::Fill).height(Length::Fill), |pointer| {
        matches!(pointer, Pointer::Press { .. }).then_some(Message::CloseMenu)
    });
    let body = appear(app, pin(opaque(body)).x(x).y(y.max(4.0)), 0, 0.0, -8.0).leaving(leaving);
    stack![appear(app, opaque(backdrop), 0, 0.0, 0.0).leaving(leaving), body].into()
}

fn menu_symbol(message: &Message, checked: Option<bool>) -> Option<&'static str> {
    use Action::*;
    if checked.is_some() {
        return None;
    }
    let action = match message {
        Message::Restore => return Some("restore"),
        Message::Run(_) => return Some("play"),
        Message::Go(entry::Location::Usage(_)) => return Some("drive"),
        Message::Go(_) | Message::GitShow(_) => return Some("folder"),
        Message::Act(action) => action,
        _ => return None,
    };
    Some(match action {
        Open => "folder_open",
        OpenTab | NewTab => "tab",
        OpenWith => "apps",
        Copy => "copy",
        Cut => "cut",
        Paste => "paste",
        CopyPath => "path",
        Rename | EditConfig => "edit",
        NewFolder => "folder_new",
        NewFile => "file_new",
        Trash | Delete | EmptyTrash => "trash",
        Undo => "undo",
        Redo => "redo",
        Preview => "eye",
        Duplicate => "copy",
        Link | PasteLink => "link",
        Palette => "commands",
        Git => "branch",
        Connect => "server",
        Usage => "drive",
        Clean => "trash",
        Jump => "jump",
        Recent => "history",
        ReopenTab => "reopen",
        Search | SearchContents => "search",
        Home => "home",
        Back => "back",
        Forward => "forward",
        Up => "up",
        ViewGrid => "grid",
        ViewList => "list",
        CloseTab | Quit => "close",
        RememberView => "star",
        Reload => "restore",
        Location => "path",
        InvertSelection => "select",
        Extract | ExtractTo => "extract",
        Compress => "archive",
        FolderIcon => "folder",
        Properties => "info",
        SelectAll => "select",
        Terminal => "terminal",
        Bookmark => "bookmark",
        NewWindow => "window",
        Preferences => "settings",
        Shortcuts => "keyboard",
        ZoomIn => "zoom_in",
        ZoomOut => "zoom_out",
        ZoomReset => "zoom_reset",
        _ => return None,
    })
}

fn dialog<'a>(app: &'a App, dialog: &'a Dialog, leaving: bool) -> El<'a> {
    let p = &app.palette;
    let size = app.config.font.size;
    let title = |label: String| text(label).size(size + 6.0).font(bold());
    let quiet = |label: &'a str| text(label).size(size).color(p.muted);
    let plain = |label: &'a str, message: Message| {
        button(text(label).size(size).align_x(Alignment::Center).width(Length::Fill))
            .width(Length::Fill)
            .padding(roomy(app, 10, 16))
            .style(soft(p))
            .on_press(message)
    };
    let strong = |label: &'a str, color: Color, fg: Color, message: Option<Message>| {
        button(text(label).size(size).font(bold()).align_x(Alignment::Center).width(Length::Fill))
            .width(Length::Fill)
            .padding(roomy(app, 10, 16))
            .style(filled(p, color, fg))
            .on_press_maybe(message)
    };
    let field = |placeholder: &'a str, value: &str| {
        text_input(placeholder, value)
            .id(DIALOG_INPUT)
            .on_input(Message::DialogText)
            .on_submit(Message::DialogSubmit)
            .size(size)
            .padding(roomy(app, 10, 16))
            .style(input(p, true))
    };
    let naming = |heading: &'a str, value: &'a str, confirm: &'a str| {
        // A name that was just used is taken, which is no news in a dialog that fades out.
        let problem = if leaving { None } else { app.name_problem(value) };
        let mut formats = row![].spacing(6);
        if let Dialog::Compress { format, .. } = dialog {
            for each in Format::ALL {
                let on = each == *format;
                let chip = button(text(each.ext()).size(size - 1.0)).padding([7, 13]).on_press(Message::Format(each));
                formats = formats.push(if on {
                    chip.style(primary(p))
                } else {
                    chip.style(soft(p))
                });
            }
        }
        let mut body = column![title(heading.into()), field(t!("Name"), value)];
        if matches!(dialog, Dialog::Compress { .. }) {
            body = body.push(formats);
        }
        body.push(text(problem.unwrap_or(" ")).size(size - 1.0).color(p.danger))
        .push(
            row![
                plain(t!("Cancel"), Message::CloseDialog),
                strong(confirm, lit(p).0, lit(p).1, problem.is_none().then_some(Message::DialogSubmit))
            ]
            .spacing(10),
        )
        .spacing(12)
        .align_x(Alignment::Center)
    };
    let (width, body): (f32, El<'_>) = match dialog {
        Dialog::Rename { text, .. } => (400.0, naming(t!("Rename"), text, t!("Rename")).into()),
        Dialog::Create { folder, text } => {
            (400.0, naming(if *folder { t!("New Folder") } else { t!("New File") }, text, t!("Create")).into())
        }
        Dialog::Compress { text, .. } => (430.0, naming(t!("Compress"), text, t!("Compress")).into()),
        Dialog::ExtractTo { text: value, .. } => {
            let buttons = row![
                plain(t!("Cancel"), Message::CloseDialog),
                strong(t!("Extract"), lit(p).0, lit(p).1, Some(Message::DialogSubmit))
            ];
            let body = column![
                title(t!("Extract To").into()),
                field(t!("Folder"), value),
                quiet(t!("A folder that does not exist is created.")),
                buttons.spacing(10)
            ];
            (430.0, body.spacing(12).align_x(Alignment::Center).into())
        }
        Dialog::Password { name, wrong, text: value, .. } => {
            let note = if *wrong { t!("Wrong password, try again") } else { t!("This archive is protected") };
            let ready = (!value.is_empty()).then_some(Message::DialogSubmit);
            let buttons = row![
                plain(t!("Cancel"), Message::CloseDialog),
                strong(t!("Extract"), lit(p).0, lit(p).1, ready)
            ];
            let body = column![
                title(t!("Password Required").into()),
                text(shorten(name, 360.0, size)).size(size),
                field(t!("Password"), value).secure(true),
                text(note).size(size - 1.0).color(if *wrong { p.danger } else { p.muted }),
                buttons.spacing(10)
            ];
            (410.0, body.spacing(12).align_x(Alignment::Center).into())
        }
        Dialog::Delete(entries) => {
            let heading = match entries.as_slice() {
                [one] => t!("Delete \"{}\"?", shorten(&one.name, 260.0, size + 4.0)),
                many => t!("Delete {}?", count(many.len(), Noun::Item)),
            };
            (410.0, confirm(title(heading), quiet(t!("They will be gone permanently. This cannot be undone.")), plain(t!("Cancel"), Message::CloseDialog), strong(t!("Delete"), p.danger, p.background, Some(Message::DialogSubmit))))
        }
        Dialog::EmptyTrash => (
            410.0,
            confirm(
                title(t!("Empty the trash?").into()),
                quiet(t!("Everything in it will be gone permanently.")),
                plain(t!("Cancel"), Message::CloseDialog),
                strong(t!("Empty Trash"), p.danger, p.background, Some(Message::DialogSubmit)),
            ),
        ),
        Dialog::Conflict { name, dir, more, all, .. } => {
            let (heading, note, action) = if *dir {
                (t!("This folder already exists"), t!("Merging replaces files with the same name."), t!("Merge"))
            } else {
                (t!("This file already exists"), t!("Replacing overwrites its contents."), t!("Replace"))
            };
            let mut body = column![
                title(heading.into()),
                text(shorten(name, 380.0, size)).size(size),
                quiet(note),
            ]
            .spacing(10)
            .align_x(Alignment::Center);
            if *more {
                body = body.push(checkbox(*all).label(t!("Do this for all conflicts")).text_size(size).on_toggle(Message::AnswerAll));
            }
            body = body.push(space().height(4)).push(
                row![
                    plain(t!("Cancel"), Message::Answer(Answer::Cancel)),
                    plain(t!("Skip"), Message::Answer(Answer::Skip)),
                    plain(t!("Keep Both"), Message::Answer(Answer::KeepBoth)),
                    strong(action, p.danger, p.background, Some(Message::Answer(Answer::Replace))),
                ]
                .spacing(8),
            );
            (500.0, body.into())
        }
        Dialog::Properties { entries, size: total, space, commit } => {
            (450.0, properties(app, entries, *total, *space, commit.as_ref()))
        }
        Dialog::Git { part, details } => (660.0, git_dialog(app, *part, details.as_deref())),
        Dialog::Preview { entry, content, page } => (app.size.width, preview(app, entry, content.as_deref(), *page)),
        Dialog::Renames { pattern, plan, .. } => (620.0, renames(app, pattern, plan)),
        Dialog::Palette { items, filter, selected, jump } => {
            let placeholder = if *jump { t!("Go to a folder") } else { t!("Search commands") };
            (540.0, column![field(placeholder, filter), palette(app, items, filter, *selected)].spacing(10).into())
        }
        Dialog::Connect { address, user, password, refused, busy } => {
            let entry = |placeholder: &'a str, value: &str, kind: Field| {
                text_input(placeholder, value)
                    .on_input(move |text| Message::Field(kind, text))
                    .on_submit(Message::DialogSubmit)
                    .size(size)
                    .padding(roomy(app, 10, 16))
                    .style(input(p, true))
            };
            let ready = (!busy && places::server_address(address).is_some()).then_some(Message::DialogSubmit);
            let unknown = matches!(refused, Some(Refused::Unknown(_)));
            let note: El<'_> = match refused {
                _ if *busy => quiet(t!("Connecting…")).into(),
                None => quiet(t!("For example sftp://me@example.org/srv or smb://nas/films")).into(),
                Some(Refused::Login) => text(t!("The server wants another name or password")).size(size).color(p.danger).into(),
                Some(Refused::Failed(why)) => text(why).size(size).color(p.danger).into(),
                Some(Refused::Unknown(text_)) => column![
                    text(t!("This server is not known yet. Connect only if you trust it.")).size(size).color(p.danger),
                    text(text_).size(size - 1.0).color(p.muted),
                ]
                .spacing(6)
                .into(),
            };
            let mut body = column![title(t!("Connect to Server").into()), entry(t!("Address"), address, Field::Address).id(DIALOG_INPUT)];
            if !app.state.servers.is_empty() {
                let known = app.state.servers.iter().take(4).map(|server| {
                    button(text(shorten(server, 180.0, size - 1.0)).size(size - 1.0))
                        .padding([7, 13])
                        .style(soft(p))
                        .on_press(Message::Server(server.clone()))
                        .into()
                });
                body = body.push(row(known).spacing(6).wrap().vertical_spacing(6));
            }
            let body = body
                .push(
                    row![entry(t!("User"), user, Field::User), entry(t!("Password"), password, Field::Password).secure(true)]
                        .spacing(8),
                )
                .push(note)
                .push(
                    row![
                        plain(t!("Cancel"), Message::CloseDialog),
                        strong(if unknown { t!("Connect Anyway") } else { t!("Connect") }, lit(p).0, lit(p).1, ready)
                    ]
                    .spacing(10),
                );
            (480.0, body.spacing(12).align_x(Alignment::Center).into())
        }
        Dialog::Unlock { drive, text: value, error, busy } => {
            let note = match error {
                _ if *busy => t!("Unlocking…"),
                Some(error) => error,
                None => t!("This drive is encrypted"),
            };
            let ready = (!value.is_empty() && !busy).then_some(Message::DialogSubmit);
            let failed = error.is_some() && !busy;
            let body = column![
                title(t!("Password Required").into()),
                text(shorten(&drive.name, 360.0, size)).size(size),
                field(t!("Password"), value).secure(true),
                text(note).size(size - 1.0).color(if failed { p.danger } else { p.muted }),
                row![
                    plain(t!("Cancel"), Message::CloseDialog),
                    strong(t!("Unlock"), lit(p).0, lit(p).1, ready)
                ]
                .spacing(10)
            ];
            (410.0, body.spacing(12).align_x(Alignment::Center).into())
        }
        Dialog::Overwrite(path) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let heading = t!("Replace \"{}\"?", shorten(&name, 260.0, size + 4.0));
            let replace = strong(t!("Replace"), p.danger, p.background, Some(Message::DialogSubmit));
            let note = quiet(t!("This file already exists"));
            (410.0, confirm(title(heading), note, plain(t!("Cancel"), Message::CloseDialog), replace))
        }
        Dialog::Clean { found, chosen, sure } => (if *sure { 430.0 } else { 620.0 }, cleaning(app, found.as_ref().map(|f| f.as_slice()), chosen, *sure)),
        Dialog::OpenWith { files, apps, filter } => {
            let mut list = column![].spacing(2);
            for item in apps.iter().filter(|a| app::matches_filter(&a.name, filter)).take(60) {
                let mark: El<'_> =
                    if item.suggested { shape("star", 18.0, p.accent, true) } else { space().width(18).into() };
                list = list.push(
                    button(row![mark, text(&item.name).size(size)].spacing(10).align_y(Alignment::Center))
                        .width(Length::Fill)
                        .padding([9, 12])
                        .style(flat(p, false, MEDIUM))
                        .on_press(Message::Launch(item.clone(), files.clone())),
                );
            }
            let body = column![
                title(t!("Open With").into()),
                field(t!("Search applications"), filter),
                scrollable(list).height(320).direction(thin(app)).style(scroll_style(p)),
            ]
            .spacing(12)
            .align_x(Alignment::Center);
            (410.0, body.into())
        }
        Dialog::FolderIcon { paths, filter } => {
            let now = match paths.as_slice() {
                [one] => app.folder_glyph(one, &one.file_name().unwrap_or_default().to_string_lossy()).0,
                _ => None,
            };
            let found = folders::matching(filter);
            let nothing = found.is_empty();
            let icons = found.into_iter().map(|glyph| {
                let art: El<'_> = match app.icons.folder(Some(glyph), true) {
                    Icon::Svg(handle) => svg(handle).width(48).height(48).into(),
                    Icon::Image(handle) => image(handle).width(48).height(48).into(),
                };
                button(art)
                    .padding(8)
                    .style(flat(p, now == Some(glyph), MEDIUM))
                    .on_press(Message::SetFolderIcon(Some(glyph)))
                    .into()
            });
            let list: El<'_> = if nothing {
                center(quiet(t!("Nothing found"))).into()
            } else {
                scrollable(row(icons).spacing(4).wrap().vertical_spacing(4))
                    .width(Length::Fill)
                    .direction(thin(app))
                    .style(scroll_style(p))
                    .into()
            };
            let body = column![
                title(t!("Folder Icon").into()),
                field(t!("Search icons"), filter),
                container(list).height(360),
                row![
                    plain(t!("Cancel"), Message::CloseDialog),
                    plain(t!("Plain Folder"), Message::SetFolderIcon(Some(""))),
                    plain(t!("Automatic"), Message::SetFolderIcon(None)),
                ]
                .spacing(8),
            ]
            .spacing(12)
            .align_x(Alignment::Center);
            (600.0, body.into())
        }
        Dialog::Preferences => (620.0, preferences(app)),
        Dialog::Shortcuts => (560.0, shortcuts(app)),
    };
    let width = (width * stretch(size)).min(app.size.width - 24.0);
    let inset = if matches!(dialog, Dialog::Preview { .. } | Dialog::Palette { .. }) { 14 } else { 24 };
    let body = container(body).width(width).max_height(app.size.height - 24.0).padding(inset).style(card(p, HUGE));
    let backdrop = hit(
        container(space()).width(Length::Fill).height(Length::Fill).style(tinted(alpha(Color::BLACK, 0.35), 0.0)),
        |pointer| matches!(pointer, Pointer::Press { .. }).then_some(Message::CloseDialog),
    );
    let backdrop =
        if matches!(dialog, Dialog::Conflict { .. }) { hit(backdrop, |_| None) } else { backdrop };
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    std::mem::discriminant(dialog).hash(&mut hasher);
    let body = appear(app, center(opaque(body)), hasher.finish(), 0.0, 16.0).leaving(leaving);
    stack![appear(app, opaque(backdrop), 0, 0.0, 0.0).leaving(leaving), body].into()
}

/// What can be deleted to free space, in groups with what it means to lose it.
fn cleaning<'a>(app: &App, found: Option<&'a [Junk]>, chosen: &std::collections::HashSet<usize>, sure: bool) -> El<'a> {
    let p = &app.palette;
    let size = app.config.font.size;
    let quiet = |label: &'a str| text(label).size(size).color(p.muted);
    let wide = |label: String| text(label).size(size).align_x(Alignment::Center).width(Length::Fill);
    let cancel = button(wide(t!("Cancel").into())).width(Length::Fill).padding(roomy(app, 10, 16)).style(soft(p)).on_press(Message::CloseDialog);
    let sum: u64 = chosen.iter().filter_map(|i| found?.get(*i)).map(|j| j.size).sum();
    let act = |label: String| {
        button(wide(label).font(bold()))
            .width(Length::Fill)
            .padding(roomy(app, 10, 16))
            .style(filled(p, p.danger, p.background))
            .on_press_maybe((!chosen.is_empty()).then_some(Message::DialogSubmit))
    };
    if sure {
        let heading = t!("Delete {} ({})?", count(chosen.len(), Noun::Item), human_size(sum));
        let note = quiet(t!("They will be gone permanently. This cannot be undone."));
        return confirm(text(heading).size(size + 6.0).font(bold()), note, cancel, act(t!("Delete").into()));
    }
    let width = (620.0 * stretch(size)).min(app.size.width - 24.0) - 48.0;
    let check = move |on: bool| {
        let mark: El<'_> = if on { sym("check", 16.0, p.on_accent) } else { space().into() };
        let (fill, line) = if on { (p.accent, p.accent) } else { (Color::TRANSPARENT, p.muted) };
        container(mark).center(20).style(move |_: &iced::Theme| container::Style {
            background: Some(fill.into()),
            border: Border { color: line, width: 1.5, radius: 6.0.into() },
            ..Default::default()
        })
    };
    let mut list = column![].spacing(2).padding(Padding { right: 12.0, ..Padding::ZERO });
    for why in Why::ALL {
        let group = || found.unwrap_or_default().iter().enumerate().filter(move |(_, j)| j.why == why);
        if group().next().is_none() {
            continue;
        }
        let all = group().all(|(i, _)| chosen.contains(&i));
        let bytes = human_size(group().map(|(_, j)| j.size).sum());
        let head = row![
            check(all),
            column![text(why.title()).size(size).font(bold()), text(why.note()).size(size - 1.0).color(p.muted)].width(Length::Fill),
            text(bytes).size(size).font(bold())
        ];
        list = list.push(
            button(head.spacing(12).align_y(Alignment::Center))
                .width(Length::Fill)
                .padding([8, 10])
                .style(flat(p, false, MEDIUM))
                .on_press(Message::ChooseAllJunk(why)),
        );
        // The trash is one thing, which its heading already stands for.
        for (index, junk) in group().filter(|_| why != Why::Trash) {
            let path = shorten(&places::pretty(&junk.path), width - 190.0 * stretch(size), size);
            let line = row![
                check(chosen.contains(&index)),
                text(path).size(size).width(Length::Fill).wrapping(text::Wrapping::None),
                text(human_size(junk.size)).size(size - 1.0).color(p.muted)
            ];
            list = list.push(
                button(line.spacing(12).align_y(Alignment::Center))
                    .width(Length::Fill)
                    .padding(Padding { top: 6.0, right: 10.0, bottom: 6.0, left: 30.0 })
                    .style(flat(p, false, MEDIUM))
                    .on_press(Message::ChooseJunk(index)),
            );
        }
    }
    let height = (app.size.height - 260.0).clamp(140.0, 460.0);
    let body: El<'a> = match found {
        None => center(quiet(t!("Searching…"))).height(140).into(),
        Some([]) => center(quiet(t!("There is nothing to clean here"))).height(140).into(),
        Some(_) => container(scrollable(list).width(Length::Fill).direction(thin(app)).style(scroll_style(p))).max_height(height).into(),
    };
    let label = if chosen.is_empty() { t!("Choose what to delete").into() } else { t!("Delete {}", human_size(sum)) };
    column![text(t!("Clean Up")).size(size + 6.0).font(bold()), body, row![cancel, act(label)].spacing(10)]
        .spacing(14)
        .align_x(Alignment::Center)
        .into()
}

fn confirm<'a>(
    title: impl Into<El<'a>>,
    note: impl Into<El<'a>>,
    cancel: impl Into<El<'a>>,
    act: impl Into<El<'a>>,
) -> El<'a> {
    column![title.into(), note.into(), space().height(4), row![cancel.into(), act.into()].spacing(10)]
        .spacing(10)
        .align_x(Alignment::Center)
        .into()
}

fn properties<'a>(
    app: &'a App,
    entries: &'a [Arc<Entry>],
    total: Option<(u64, u64)>,
    space: Option<Space>,
    commit: Option<&git::Commit>,
) -> El<'a> {
    use std::os::unix::fs::PermissionsExt;
    let p = &app.palette;
    let size = app.config.font.size;
    let line = |label: &'a str, value: String| {
        row![
            text(label).size(size).color(p.muted).width(100.0 * stretch(size)),
            text(value).size(size).width(Length::Fill).wrapping(text::Wrapping::WordOrGlyph)
        ]
        .spacing(10)
    };
    let bytes = match total {
        Some((bytes, 1)) => human_size(bytes),
        Some((bytes, files)) => t!("{} in {}", human_size(bytes), count(files as usize, Noun::File)),
        None => t!("Calculating…").into(),
    };
    let mut body = column![].spacing(10).align_x(Alignment::Center);
    if let [one] = entries {
        body = body
            .push(picture(app, one, 72.0))
            .push(text(shorten(&one.name, 370.0, size + 3.0)).size(size + 3.0).font(bold()))
            .push(iced::widget::space().height(4))
            .push(line(t!("Type"), if one.dir { t!("Folder").into() } else { one.mime.into() }))
            .push(line(t!("Size"), bytes));
        let parent = match &one.trash {
            Some(item) => t!("{} (before deletion)", places::pretty(&item.original_parent)),
            None => one.path.parent().map(places::pretty).unwrap_or_default(),
        };
        body = body.push(line(t!("Location"), parent));
        if one.link
            && let Ok(target) = std::fs::read_link(&one.path)
        {
            body = body.push(line(t!("Link to"), target.display().to_string()));
        }
        body = body.push(line(if one.trash.is_some() { t!("Deleted") } else { t!("Modified") }, human_time(one.mtime)));
        if let Some(status) = app.marks.get(&one.path) {
            body = body.push(line("Git", mark(p, *status).1.into()));
        }
        if let Some(commit) = commit {
            let about = format!("{}\n{} · {} · {}", commit.subject, commit.id, commit.author, human_time(commit.time));
            body = body.push(line(t!("Last commit"), about));
        }
        if let Ok(meta) = std::fs::metadata(&one.path) {
            let mode = meta.permissions().mode();
            body = body.push(line(t!("Permissions"), mode_string(mode)));
            if one.trash.is_none() && owned(&meta) {
                body = body.push(rights(app, &one.path, mode & 0o7777, one.dir));
            }
        }
    } else {
        body = body
            .push(text(count(entries.len(), Noun::Item)).size(size + 4.0).font(bold()))
            .push(line(t!("Size"), bytes));
    }
    if let Some(space) = space {
        body = body.push(line(t!("Free space"), t!("{} of {}", human_size(space.free), human_size(space.total))));
    }
    body.push(iced::widget::space().height(4))
        .push(
            button(text(t!("Close")).size(size).align_x(Alignment::Center).width(Length::Fill))
                .width(Length::Fill)
                .padding(roomy(app, 10, 16))
                .style(soft(p))
                .on_press(Message::CloseDialog),
        )
        .into()
}

fn owned(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    let me = unsafe { libc::geteuid() };
    me == 0 || me == meta.uid()
}

/// Switches for reading, writing and running, for the owner, the group and everyone else.
fn rights<'a>(app: &App, path: &std::path::Path, mode: u32, dir: bool) -> El<'a> {
    let p = &app.palette;
    let size = app.config.font.size;
    let last = if dir { t!("Enter") } else { t!("Run") };
    let mut lines = column![].spacing(6);
    for (who, shift) in [(t!("Owner"), 6), (t!("Group"), 3), (t!("Others"), 0)] {
        let mut line = row![text(who).size(size).color(p.muted).width(100.0 * stretch(size))]
            .spacing(6)
            .align_y(Alignment::Center);
        for (label, bit) in [(t!("Read"), 4), (t!("Write"), 2), (last, 1)] {
            let bit = bit << shift;
            let chip = button(text(label).size(size - 1.0).width(Length::Fill).align_x(Alignment::Center))
                .width(Length::Fill)
                .padding([6, 8])
                .on_press(Message::SetMode(path.to_path_buf(), mode ^ bit));
            line = line.push(if mode & bit != 0 { chip.style(primary(p)) } else { chip.style(soft(p)) });
        }
        lines = lines.push(line);
    }
    lines.into()
}

/// The quick look: the file as large as the window allows, with its name above.
fn preview<'a>(app: &'a App, entry: &'a Entry, content: Option<&'a Content>, page: usize) -> El<'a> {
    let p = &app.palette;
    let size = app.config.font.size;
    let height = (app.size.height - 24.0 - 28.0 - 50.0).max(60.0);
    let width = app.size.width - 24.0 - 28.0;
    let mut facts = Vec::new();
    let body: El<'_> = match content {
        None => center(text(t!("Loading…")).size(size).color(p.muted)).into(),
        Some(Content::Picture { handle, size: (w, h), pages }) => {
            if *pages > 1 {
                facts.push(t!("Page {} of {}", page + 1, pages));
            } else if entry.mime.starts_with("image/") && entry.mime != "image/svg+xml" {
                facts.push(format!("{w} × {h}"));
            }
            center(image(handle.clone()).content_fit(iced::ContentFit::ScaleDown).border_radius(SMALL)).into()
        }
        Some(Content::Text { parts, cut }) => {
            if *cut {
                facts.push(t!("only the beginning").into());
            }
            let color = |token: Token| match token {
                Token::Plain => p.text,
                Token::Comment => p.muted,
                Token::Text => p.folder,
                Token::Number => p.danger,
                Token::Keyword => p.accent,
            };
            let spans: Vec<text::Span<'_, (), iced::Font>> =
                parts.iter().map(|(token, part)| iced::widget::span(part.as_str()).color(color(*token))).collect();
            let font = if entry.mime == "text/plain" { crate::font() } else { iced::Font::MONOSPACE };
            let text = iced::widget::rich_text(spans).size(size).font(font).width(Length::Fill);
            scrollable(container(text).padding(Padding { top: 12.0, right: 18.0, bottom: 12.0, left: 16.0 }))
                .width(Length::Fill)
                .height(Length::Fill)
                .direction(thin(app))
                .style(scroll_style(p))
                .into()
        }
        Some(Content::Names { list, more }) => {
            facts.push(if *more { t!("more than {}", count(list.len(), Noun::File)) } else { count(list.len(), Noun::File) });
            let lines = list.iter().map(|(name, bytes)| {
                let dir = name.ends_with('/');
                let mut line = row![
                    sym(if dir { "folder" } else { "documents" }, 18.0, p.muted),
                    text(shorten(name, width - 190.0, size)).size(size).width(Length::Fill).wrapping(text::Wrapping::None),
                ]
                .spacing(10)
                .align_y(Alignment::Center);
                if *bytes > 0 {
                    line = line.push(text(human_size(*bytes)).size(size - 1.0).color(p.muted));
                }
                line.into()
            });
            scrollable(column(lines).spacing(7).padding(Padding { top: 12.0, right: 18.0, bottom: 12.0, left: 16.0 }))
                .width(Length::Fill)
                .height(Length::Fill)
                .direction(thin(app))
                .style(scroll_style(p))
                .into()
        }
        Some(Content::Folder { items }) => {
            facts.push(count(*items, Noun::Item));
            center(picture(app, entry, 160.0_f32.min(height))).into()
        }
        Some(Content::Nothing(why)) => {
            let note = if why.is_empty() { t!("There is no preview for this file") } else { why };
            let note = text(note).size(size).color(p.muted);
            center(column![picture(app, entry, 128.0_f32.min(height / 2.0)), note].spacing(18).align_x(Alignment::Center)).into()
        }
    };
    if !entry.dir {
        facts.push(human_size(entry.size));
    }
    let facts = facts.join(" · ");
    let room = (width - text_width(&facts, size) - 190.0).max(40.0);
    let mut head = row![
        space().width(6),
        text(shorten(&entry.name, room, size + 1.0)).size(size + 1.0).font(bold()).wrapping(text::Wrapping::None),
        text(facts).size(size).color(p.muted).width(Length::Fill).wrapping(text::Wrapping::None),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    if let Some(Content::Picture { pages: 2.., .. }) = content {
        head = head
            .push(tool(app, "up", 32.0, Message::PreviewPage(page.saturating_sub(1))))
            .push(tool(app, "down", 32.0, Message::PreviewPage(page + 1)));
    }
    if entry.trash.is_none() {
        head = head.push(button(text(t!("Open")).size(size)).padding([7, 16]).style(soft(p)).on_press(Message::DialogSubmit));
    }
    head = head.push(tool(app, "close", 32.0, Message::CloseDialog));
    let body = container(body).width(Length::Fill).height(height).clip(true).style(tinted(p.background, p.corner(LARGE)));
    column![head.height(40), body].spacing(10).into()
}

/// New names for many files, with what each of them becomes.
fn renames<'a>(app: &'a App, pattern: &'a Pattern, plan: &'a app::Plan) -> El<'a> {
    let p = &app.palette;
    let size = app.config.font.size;
    let field = |placeholder: &'a str, value: &'a str, kind: Field| {
        text_input(placeholder, value)
            .on_input(move |text| Message::Field(kind, text))
            .on_submit(Message::DialogSubmit)
            .size(size)
            .padding(roomy(app, 10, 16))
            .style(input(p, true))
    };
    let label = |label: &'a str| text(label).size(size).color(p.muted).width(90.0 * stretch(size));
    let insert = |label: &'static str, part: &'static str| {
        button(text(label).size(size - 1.0))
            .padding([6, 12])
            .style(soft(p))
            .on_press(Message::Field(Field::Template, format!("{}{part}", pattern.template)))
    };
    let half = (620.0 * stretch(size)).min(app.size.width - 24.0) / 2.0 - 82.0;
    let mut list = column![].spacing(7).padding(Padding { right: 14.0, ..Padding::ZERO });
    // Problems come first, so none of them is hidden below the limit.
    let (bad, good): (Vec<_>, Vec<_>) = plan.iter().partition(|l| l.2.is_some());
    for (from, to, problem) in bad.iter().chain(&good).take(100) {
        let name = |path: &std::path::Path| shorten(&path.file_name().unwrap_or_default().to_string_lossy(), half, size);
        let (new, color) = match problem {
            Some(Problem::Name) => (t!("The name does not work").to_string(), p.danger),
            Some(Problem::Taken) => (shorten(&t!("{} is taken", name(to)), half, size), p.danger),
            None if from == to => (name(to), p.muted),
            None => (name(to), p.text),
        };
        list = list.push(
            row![
                text(name(from)).size(size).color(p.muted).width(Length::Fill).wrapping(text::Wrapping::None),
                sym("forward", 16.0, p.muted),
                text(new).size(size).color(color).width(Length::Fill).wrapping(text::Wrapping::None),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        );
    }
    let changed = plan.iter().filter(|l| l.0 != l.1).count();
    let ready = bad.is_empty() && changed > 0;
    let act = if changed > 0 { t!("Rename {}", count(changed, Noun::Item)) } else { t!("Rename").into() };
    let buttons = row![
        button(text(t!("Cancel")).size(size).align_x(Alignment::Center).width(Length::Fill))
            .width(Length::Fill)
            .padding(roomy(app, 10, 16))
            .style(soft(p))
            .on_press(Message::CloseDialog),
        button(text(act).size(size).font(bold()).align_x(Alignment::Center).width(Length::Fill))
            .width(Length::Fill)
            .padding(roomy(app, 10, 16))
            .style(primary(p))
            .on_press_maybe(ready.then_some(Message::DialogSubmit)),
    ]
    .spacing(10);
    column![
        text(t!("Rename {}", count(plan.len(), Noun::Item))).size(size + 6.0).font(bold()),
        row![label(t!("New name")), field(t!("Name"), &pattern.template, Field::Template).id(DIALOG_INPUT)]
            .align_y(Alignment::Center),
        row![
            label(""),
            insert(t!("Old name"), "{name}"),
            insert(t!("Number"), "{n}"),
            insert("001", "{nnn}"),
            insert(t!("Date"), "{date}"),
            space().width(Length::Fill),
            text(t!("Start at")).size(size).color(p.muted),
            field("1", &pattern.start, Field::Start).width(80),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
        row![
            label(t!("Replace")),
            field(t!("Find in the old name"), &pattern.find, Field::Find),
            space().width(8),
            field(t!("Replace with"), &pattern.replace, Field::Replace)
        ]
        .align_y(Alignment::Center),
        container(scrollable(list).height(220).width(Length::Fill).direction(thin(app)).style(scroll_style(p)))
            .padding([12, 16])
            .style(plate(p, LARGE)),
        buttons,
    ]
    .spacing(12)
    .align_x(Alignment::Center)
    .into()
}

/// The lines of the command list or the list of folders, scrolled to the selected one.
fn palette<'a>(app: &'a App, items: &'a [Item], filter: &str, selected: usize) -> El<'a> {
    const ROWS: usize = 10;
    let p = &app.palette;
    let size = app.config.font.size;
    let height = (app.line() * 2.0).round();
    let found = Item::matching(items, filter);
    let rows = ROWS.min(((app.size.height - 140.0) / height).max(1.0) as usize);
    let first = (selected + 1).saturating_sub(rows);
    let mut list = column![].width(Length::Fill);
    for (index, item) in found.iter().enumerate().skip(first).take(rows) {
        let on = index == selected;
        let color = if on { p.on_selection() } else { p.text };
        let mark: El<'_> = match menu_symbol(&item.message, None) {
            Some(name) => sym(name, 20.0, if on { color } else { p.muted }),
            None => space().width(20).into(),
        };
        let hint = item.hint.as_deref().unwrap_or_default();
        let room = 440.0 * stretch(size) - text_width(hint, size - 2.0);
        let content = row![
            mark,
            text(shorten(&item.label, room, size)).size(size).color(color).width(Length::Fill).wrapping(text::Wrapping::None),
            text(hint).size(size - 2.0).color(if on { color } else { p.muted }),
        ]
        .spacing(12)
        .height(Length::Fill)
        .align_y(Alignment::Center);
        list = list.push(
            button(content).width(Length::Fill).height(height).padding([0, 12]).style(flat(p, on, MEDIUM)).on_press(Message::Pick(index)),
        );
    }
    if found.is_empty() {
        list = list.push(container(text(t!("Nothing found")).size(size).color(p.muted)).height(height).padding([0, 12]).align_y(Alignment::Center));
    }
    container(list).height(rows as f32 * height).into()
}

fn mode_string(mode: u32) -> String {
    let mut out = String::new();
    for shift in [6, 3, 0] {
        for (bit, c) in [(4, 'r'), (2, 'w'), (1, 'x')] {
            out.push(if mode >> shift & bit != 0 { c } else { '-' });
        }
    }
    format!("{out} ({:o})", mode & 0o7777)
}

fn preferences(app: &App) -> El<'_> {
    let p = &app.palette;
    let size = app.config.font.size;
    let heading = |label: &'static str| text(label).size(size).font(bold()).color(p.accent).width(Length::Fill);
    let chip = |label: String, on: bool, message: Message| -> El<'_> {
        let content = text(label).size(size);
        let chip = button(content).padding(roomy(app, 8, 16)).on_press(message);
        if on { chip.style(primary(p)).into() } else { chip.style(soft(p)).into() }
    };
    let per_row = if app.size.width > 620.0 { 4 } else { 2 };
    let mut themes = column![].spacing(8);
    for chunk in app.themes.chunks(per_row) {
        let mut line = row![].spacing(8);
        for theme in chunk {
            line = line.push(swatch(app, theme));
        }
        for _ in chunk.len()..per_row {
            line = line.push(space().width(Length::Fill));
        }
        themes = themes.push(line);
    }
    let opacity = |label: &'static str, now: f32, change: fn(f32) -> Message| {
        let (accent, rail) = (p.accent, p.selection());
        row![
            text(label).size(size).width(150.0 * stretch(size)),
            slider(0.0..=1.0, now, change).height(32).step(0.01_f32).on_release(Message::SaveOpacity).style(move |_, _| slider::Style {
                rail: slider::Rail {
                    backgrounds: (accent.into(), rail.into()),
                    width: 14.0,
                    border: border::rounded(7),
                },
                handle: slider::Handle {
                    shape: slider::HandleShape::Rectangle { width: 4, border_radius: 2.0.into() },
                    background: accent.into(),
                    border_width: 0.0,
                    border_color: Color::TRANSPARENT,
                },
            }),
            text(format!("{:.0}%", now * 100.0)).size(size).color(p.muted).width(46).align_x(Alignment::End),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
    };
    let mut icons = vec![chip("Kamina".into(), app.config.icon_theme == "kamina", Message::SetIcons("kamina".into()))];
    icons.extend(app.icon_themes.iter().map(|name| chip(name.clone(), app.config.icon_theme == *name, Message::SetIcons(name.clone()))));
    let toggle_in = |section: &'static str, label: &'static str, on: bool, key: &'static str| -> El<'_> {
        let (bg, knob, line) = if on {
            (lit(p).0, lit(p).1, lit(p).0)
        } else if p.lines {
            (Color::TRANSPARENT, p.muted, p.border())
        } else {
            (p.pressed(), p.muted, alpha(p.muted, 0.6))
        };
        let rim = if p.lines { 1.0 } else { 2.0 };
        let switch = toggler(on).size(26).on_toggle(move |v| Message::Set(section, key, v.into())).style(move |_, _| {
            toggler::Style {
                background: bg.into(),
                background_border_width: if on { 0.0 } else { rim },
                background_border_color: line,
                foreground: knob.into(),
                foreground_border_width: 0.0,
                foreground_border_color: Color::TRANSPARENT,
                text_color: None,
                border_radius: None,
                padding_ratio: if on { 0.14 } else { 0.24 },
            }
        });
        row![text(label).size(size).width(Length::Fill), switch].align_y(Alignment::Center).into()
    };
    let toggle = |label: &'static str, on: bool, key: &'static str| toggle_in("view", label, on, key);
    let languages = [(t!("System"), "auto"), ("English", "en"), ("Русский", "ru"), ("Español", "es")]
        .map(|(label, id)| chip(label.into(), app.config.language == id, Message::Set("", "language", id.into())));
    let mode = app.config.view.mode;
    let view = row![
        text(t!("Open folders as")).size(size).width(Length::Fill),
        chip(t!("Grid").into(), mode == Mode::Grid, Message::Set("view", "mode", "grid".into())),
        chip(t!("List").into(), mode == Mode::List, Message::Set("view", "mode", "list".into())),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let large = match app.config.window.touch {
        AutoBool::Auto(_) => None,
        AutoBool::Set(on) => Some(on),
    };
    let fingers = row![
        text(t!("Large controls for fingers")).size(size).width(Length::Fill),
        chip(t!("Automatic").into(), large.is_none(), Message::Set("window", "touch", "auto".into())),
        chip(t!("On").into(), large == Some(true), Message::Set("window", "touch", true.into())),
        chip(t!("Off").into(), large == Some(false), Message::Set("window", "touch", false.into())),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    let content = column![
        heading(t!("Opacity")),
        group(app, vec![
            opacity(t!("Files"), app.config.window.opacity, Message::SetOpacity).into(),
            opacity(t!("Frame"), app.config.window.sidebar_opacity, Message::SetSidebarOpacity).into(),
        ]),
        space().height(4),
        heading(t!("Theme")),
        themes,
        space().height(4),
        heading(t!("Icons")),
        row(icons).spacing(8).wrap().vertical_spacing(8),
        space().height(4),
        heading(t!("Files")),
        group(app, vec![
            view.into(),
            toggle(t!("Show hidden files"), app.config.view.show_hidden, "show_hidden"),
            toggle(t!("Folders first"), app.config.view.folders_first, "folders_first"),
            toggle(t!("Thumbnails"), app.config.view.thumbnails, "thumbnails"),
            toggle(t!("Choose icons for folders automatically"), app.config.view.folder_icons, "folder_icons"),
            toggle(t!("Open with a single click"), app.config.view.single_click, "single_click"),
            toggle(t!("Search in the folders below"), app.config.view.recursive_search, "recursive_search"),
            toggle(t!("Mark changes in Git repositories"), app.config.view.git, "git"),
            fingers.into(),
            toggle_in("window", t!("Open the last tabs at start"), app.config.window.restore_tabs, "restore_tabs"),
        ]),
        space().height(4),
        heading(t!("Language")),
        row(languages).spacing(8).wrap().vertical_spacing(8),
    ]
    .spacing(11)
    .padding(Padding { right: 14.0, ..Padding::ZERO });
    let foot = row![
        text(places::pretty(&app.config_dir.join("config.toml"))).size(size - 1.0).color(p.muted).width(Length::Fill),
        chip(t!("Edit File").into(), false, Message::Act(Action::EditConfig)),
        chip(t!("Done").into(), true, Message::CloseDialog),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    column![
        text(t!("Preferences")).size(size + 6.0).font(bold()),
        scrollable(content).height(Length::Fill).direction(thin(app)).style(scroll_style(p)),
        foot
    ]
    .spacing(14)
    .align_x(Alignment::Center)
    .into()
}

/// Rows that touch, with large corners only at the ends of the group.
fn group<'a>(app: &App, rows: Vec<El<'a>>) -> El<'a> {
    let last = rows.len().saturating_sub(1);
    let height = app.fit(app.line() * 1.6 + 20.0, 64.0);
    let p = &app.palette;
    column(rows.into_iter().enumerate().map(|(index, content)| {
        let top = if index == 0 { LARGE } else { TINY };
        let bottom = if index == last { LARGE } else { TINY };
        container(content)
            .width(Length::Fill)
            .height(height)
            .padding([0, 16])
            .align_y(Alignment::Center)
            .style(plate(p, border::top(top).bottom(bottom)))
            .into()
    }))
    .spacing(3)
    .into()
}

fn swatch<'a>(app: &App, theme: &'a Palette) -> El<'a> {
    let p = &app.palette;
    let on = p.id == theme.id;
    let size = app.config.font.size;
    let dot = |color: Color| container(space()).width(12).height(12).style(tinted(color, 6.0));
    let name = text(shorten(&theme.name, 108.0 * stretch(size), 12.0)).size(12).color(theme.text).wrapping(text::Wrapping::None);
    let content =
        column![name, row![dot(theme.accent), dot(theme.folder), dot(theme.danger), dot(theme.muted)].spacing(5)].spacing(8);
    let (bg, line) = (theme.background, if on { p.accent } else { p.border() });
    button(content)
        .width(Length::Fill)
        .padding([12, 14])
        .style(move |_, status| button::Style {
            background: Some(bg.into()),
            border: Border {
                color: if !on && status == button::Status::Hovered { alpha(line, 0.4) } else { line },
                width: if on { 2.5 } else { 1.0 },
                radius: LARGE.into(),
            },
            ..Default::default()
        })
        .on_press(Message::SetTheme(theme.id.clone()))
        .into()
}

fn shortcuts(app: &App) -> El<'_> {
    let p = &app.palette;
    let size = app.config.font.size;
    let line = |label: &str, keys: Vec<String>| {
        let mut content = row![text(label.trim_end_matches('…').to_string()).size(size).width(Length::Fill)]
            .spacing(6)
            .align_y(Alignment::Center);
        for key in keys {
            content = content.push(container(text(key).size(size - 1.5)).padding([4, 10]).style(plate(p, SMALL)));
        }
        content
    };
    let mut list = column![].spacing(7).padding(Padding { right: 14.0, ..Padding::ZERO });
    let mut group = "";
    let order = ["Navigation", "Files", "View", "Window"];
    let mut actions: Vec<_> = ACTIONS.iter().filter(|a| a.0 != Action::EmptyTrash).collect();
    actions.sort_by_key(|a| order.iter().position(|g| *g == a.3));
    for (action, _, label, section, _) in actions {
        if group != *section {
            group = section;
            list = list.push(space().height(4)).push(text(tr(section)).size(size).font(bold()).color(p.accent));
        }
        list = list.push(line(tr(label), app.keymap.labels(Target::Action(*action))));
    }
    if !app.config.commands.is_empty() {
        list = list.push(space().height(4)).push(text(t!("Commands")).size(size).font(bold()).color(p.accent));
        for (index, command) in app.config.commands.iter().enumerate() {
            list = list.push(line(&command.name, app.keymap.labels(Target::Command(index))));
        }
    }
    column![
        text(t!("Keyboard Shortcuts")).size(size + 6.0).font(bold()),
        scrollable(list).height(Length::Fill).direction(thin(app)).style(scroll_style(p)),
    ]
    .spacing(12)
    .align_x(Alignment::Center)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::stem_len;

    #[test]
    fn names_fit() {
        let name = "a-very-long-file-name-that-goes-on-and-on-forever.tar.gz";
        let short = shorten(name, 120.0, 14.0);
        assert!(text_width(&short, 14.0) <= 120.0 && short.ends_with(".gz"), "{short}");
        let label = two_lines(name, 100.0, 14.0);
        assert_eq!(label.lines().count(), 2);
        assert!(label.lines().all(|l| text_width(l, 14.0) <= 100.5), "{label}");
        assert_eq!(two_lines("short", 100.0, 14.0), "short");
        assert_eq!(stem_len(name), name.len() - 7);
        assert_eq!(mode_string(0o755), "rwxr-xr-x (755)");
    }
}
