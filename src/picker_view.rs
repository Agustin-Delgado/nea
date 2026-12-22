//! What the profile picker shows: where each piece goes, what a point or an
//! arrow key reaches, and how it is drawn. All of it is pure but the
//! drawing; the window is in `profile_picker`.
//!
//! Three pages in one window: the profiles to choose from, the form of one
//! profile (new or edited) and the question before a profile is deleted.

use crate::{
    design::{Palette, Rgb, group_tone, lift, size},
    gfx::{Align, Color, Font, Painter, RectF},
    tab_groups::GroupColor,
    tabbar,
    widgets::{self, ButtonKind, ButtonState},
};

// Measures before the DPI scale.
pub const WIDTH: f32 = 720.0;
const MIN_HEIGHT: f32 = 440.0;
/// The band at the top that moves the window, with the close button.
pub const CAPTION: f32 = 44.0;
const CLOSE_W: f32 = 28.0;
const CLOSE_INSET: f32 = 8.0;
/// What the foot of the first page takes: a note, the check box, the margin.
const FOOT: f32 = 78.0;
/// The least air above and under the block of a page.
const AIR: f32 = 16.0;
const TITLE_H: f32 = 26.0;
/// The title step of the type scale.
const TITLE_TEXT: f32 = 20.0;
const LINE_H: f32 = 20.0;
const GAP_LINE: f32 = 4.0;
const GAP_GRID: f32 = 28.0;

pub const COLUMNS: usize = 4;
const CARD_W: f32 = 144.0;
const CARD_H: f32 = 156.0;
const CARD_GAP: f32 = 16.0;
/// Rows that show whole; with more, a part of the next one says so.
const ROWS: usize = 2;
const PEEK: f32 = 60.0;
const CARD_DISC: f32 = 64.0;
const CARD_DISC_TOP: f32 = 24.0;
const NAME_TOP: f32 = 100.0;
const NAME_H: f32 = 18.0;
const NAME_PAD: f32 = 12.0;
const MORE: f32 = 24.0;
const MORE_INSET: f32 = 6.0;
const BADGE: f32 = 22.0;
/// Room for a card's ring and focus halo around the scrolled grid.
const HALO: f32 = 6.0;

const FORM_W: f32 = 280.0;
const FORM_DISC: f32 = 72.0;
const FIELD_H: f32 = 34.0;
const SWATCH: f32 = 24.0;
const CHECK_H: f32 = 20.0;
const CHECK_BOX: f32 = 16.0;
const CHECK_GAP: f32 = 8.0;
const BUTTON_H: f32 = 32.0;
const LINK_H: f32 = 24.0;
const NOTE_H: f32 = 18.0;
const GAP: f32 = 20.0;

pub const TITLE: &str = "Who’s using Nea?";
pub const SUBTITLE: &str = "Each profile has its own tabs, history and passwords.";
pub const STARTUP_LABEL: &str = "Show at startup";
pub const SHORTCUT_LABEL: &str = "Add a desktop shortcut";
pub const DELETE_LABEL: &str = "Delete profile…";
/// What a deletion takes, a line at a time.
pub const LOSS: [&str; 3] = [
    "This deletes its tabs, spaces, bookmarks, history, saved passwords,",
    "extensions, settings and site sign-ins from this computer.",
    "You cannot undo this.",
];

/// What answers the pointer or the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Item {
    /// The nth profile.
    Card(usize),
    /// The three dots of the nth profile: its form.
    More(usize),
    Add,
    Startup,
    Close,
    /// The name's field.
    Name,
    /// The nth colour.
    Swatch(usize),
    Shortcut,
    Cancel,
    Submit,
    Delete,
}

impl Item {
    /// As a script names it: "card:0", "add", "swatch:3".
    pub fn name(self) -> String {
        match self {
            Item::Card(n) => format!("card:{n}"),
            Item::More(n) => format!("more:{n}"),
            Item::Swatch(n) => format!("swatch:{n}"),
            Item::Add => "add".to_owned(),
            Item::Startup => "startup".to_owned(),
            Item::Close => "close".to_owned(),
            Item::Name => "name".to_owned(),
            Item::Shortcut => "shortcut".to_owned(),
            Item::Cancel => "cancel".to_owned(),
            Item::Submit => "submit".to_owned(),
            Item::Delete => "delete".to_owned(),
        }
    }
}

/// The page on screen, as far as the layout cares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// This many profiles.
    Choose {
        profiles: usize,
    },
    /// A profile's form: a new one has the shortcut's box, one that can be
    /// deleted has the link.
    Form {
        new: bool,
        deletable: bool,
    },
    Confirm,
}

/// Where each piece goes, in client pixels.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub title: RectF,
    /// The lines under the title.
    pub lines: Vec<RectF>,
    /// The large disc of the form and of the question.
    pub disc: Option<RectF>,
    /// The part of the window the cards show in.
    pub grid: RectF,
    /// How far the cards can scroll, in pixels.
    pub scroll_max: f32,
    pub note: RectF,
    items: Vec<(Item, RectF)>,
}

impl Layout {
    pub fn rect(&self, item: Item) -> Option<RectF> {
        self.items.iter().find(|(i, _)| *i == item).map(|(_, r)| *r)
    }

    pub fn items(&self) -> &[(Item, RectF)] {
        &self.items
    }

    /// What is at (x, y). A card's dots lie on the card, and a card that
    /// scrolled out of the grid is not there.
    pub fn hit(&self, x: i32, y: i32) -> Option<Item> {
        let (x, y) = (x as f32, y as f32);
        let inside = |r: &RectF| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        self.items
            .iter()
            .rev()
            .find(|(item, r)| {
                let scrolled = matches!(item, Item::Card(_) | Item::More(_) | Item::Add);
                inside(r) && (!scrolled || inside(&self.grid))
            })
            .map(|(item, _)| *item)
    }

    /// The stops of the Tab key, in order. The colours are one stop (the
    /// chosen one), as a radio group is; the dots have F2 and the window's
    /// close button has Escape.
    pub fn stops(&self, chosen: usize) -> Vec<Item> {
        self.items
            .iter()
            .map(|(item, _)| *item)
            .filter(|item| match item {
                Item::More(_) | Item::Close => false,
                Item::Swatch(n) => *n == chosen,
                _ => true,
            })
            .collect()
    }
}

/// The window's size for `profiles`, before the DPI scale.
pub fn window_size(profiles: usize) -> (f32, f32) {
    let block = TITLE_H + GAP_LINE + LINE_H + GAP_GRID + grid_height(rows(profiles));
    (WIDTH, (CAPTION + AIR + block + AIR + FOOT).max(MIN_HEIGHT))
}

/// The rows of the profiles and the "Add" card.
fn rows(profiles: usize) -> usize {
    (profiles + 1).div_ceil(COLUMNS)
}

fn grid_height(rows: usize) -> f32 {
    let whole = rows.min(ROWS) as f32;
    let peek = if rows > ROWS { CARD_GAP + PEEK } else { 0.0 };
    whole * CARD_H + (whole - 1.0) * CARD_GAP + peek
}

/// The widths of the labels beside the check boxes, in pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Labels {
    pub startup: f32,
    pub shortcut: f32,
    pub delete: f32,
}

/// Lays `page` out in a `width` × `height` client area. `scroll` is how far
/// the cards have scrolled, in pixels.
pub fn layout(page: Page, width: i32, height: i32, scale: f32, scroll: f32, labels: Labels) -> Layout {
    let px = |v: f32| (v * scale).round();
    let (w, h) = (width.max(0) as f32, height.max(0) as f32);
    let cx = (w / 2.0).round();
    let centred = |wide: f32, y: f32, high: f32| {
        let left = cx - (wide / 2.0).round();
        RectF::new(left, y, left + wide, y + high)
    };
    let text_w = (w - 2.0 * px(24.0)).max(0.0);
    let check = |label: f32, y: f32| centred(px(CHECK_BOX) + px(CHECK_GAP) + label.ceil(), y, px(CHECK_H));
    // The block of a page stands in the middle of what is left.
    let start = |block: f32, foot: f32| {
        let room = h - px(CAPTION) - foot;
        px(CAPTION) + ((room - block) / 2.0).max(0.0).round()
    };
    let mut out = Layout::default();
    let close_top = px(CLOSE_INSET);
    let close_right = w - px(CLOSE_INSET);
    let close = RectF::new(close_right - px(CLOSE_W), close_top, close_right, close_top + px(CLOSE_W));
    match page {
        Page::Choose { profiles } => {
            let rows = rows(profiles);
            let head = px(TITLE_H) + px(GAP_LINE) + px(LINE_H) + px(GAP_GRID);
            // A screen too low for the rows shows fewer of them.
            let room = h - px(CAPTION) - px(FOOT) - head;
            let grid_h = px(grid_height(rows)).min(room.max(px(CARD_H)));
            let block = head + grid_h;
            let mut y = start(block, px(FOOT));
            out.title = centred(text_w, y, px(TITLE_H));
            y += px(TITLE_H) + px(GAP_LINE);
            out.lines.push(centred(text_w, y, px(LINE_H)));
            y += px(LINE_H) + px(GAP_GRID);
            let columns = (profiles + 1).min(COLUMNS) as f32;
            let grid_w = columns * px(CARD_W) + (columns - 1.0) * px(CARD_GAP);
            let area = centred(grid_w, y, grid_h);
            out.grid = area.inset(-px(HALO), -px(HALO));
            let all = rows as f32 * px(CARD_H) + (rows as f32 - 1.0) * px(CARD_GAP);
            out.scroll_max = (all - grid_h).max(0.0);
            let scroll = scroll.clamp(0.0, out.scroll_max).round();
            for n in 0..=profiles {
                let (column, row) = ((n % COLUMNS) as f32, (n / COLUMNS) as f32);
                let left = area.left + column * (px(CARD_W) + px(CARD_GAP));
                let top = area.top + row * (px(CARD_H) + px(CARD_GAP)) - scroll;
                let card = RectF::new(left, top, left + px(CARD_W), top + px(CARD_H));
                if n == profiles {
                    out.items.push((Item::Add, card));
                    break;
                }
                out.items.push((Item::Card(n), card));
                let right = card.right - px(MORE_INSET);
                let dots = card.top + px(MORE_INSET);
                out.items.push((Item::More(n), RectF::new(right - px(MORE), dots, right, dots + px(MORE))));
            }
            let foot = h - px(FOOT);
            out.note = centred(text_w, foot, px(NOTE_H));
            // With one profile nothing is asked at startup.
            if profiles >= 2 {
                out.items.push((Item::Startup, check(labels.startup, foot + px(NOTE_H) + px(12.0))));
            }
        }
        Page::Form { new, deletable } => {
            let gap = px(GAP);
            let check_h = if new { px(CHECK_H) + gap } else { 0.0 };
            let block = px(TITLE_H)
                + gap
                + px(FORM_DISC)
                + gap
                + px(FIELD_H)
                + gap
                + px(SWATCH)
                + gap
                + check_h
                + px(BUTTON_H)
                + px(8.0)
                + px(LINK_H);
            let mut y = start(block, px(AIR));
            out.title = centred(text_w, y, px(TITLE_H));
            y += px(TITLE_H) + gap;
            out.disc = Some(centred(px(FORM_DISC), y, px(FORM_DISC)));
            y += px(FORM_DISC) + gap;
            let form = centred(px(FORM_W), y, px(FIELD_H));
            out.items.push((Item::Name, form));
            y += px(FIELD_H) + gap;
            let count = GroupColor::ALL.len();
            let step = (form.width() - px(SWATCH)) / (count as f32 - 1.0);
            for n in 0..count {
                let left = (form.left + step * n as f32).round();
                out.items.push((Item::Swatch(n), RectF::new(left, y, left + px(SWATCH), y + px(SWATCH))));
            }
            y += px(SWATCH) + gap;
            if new {
                out.items.push((Item::Shortcut, check(labels.shortcut, y)));
                y += px(CHECK_H) + gap;
            }
            buttons(&mut out, form, y, px(BUTTON_H), px(CHECK_GAP));
            y += px(BUTTON_H) + px(8.0);
            if deletable {
                out.items.push((Item::Delete, centred(labels.delete.ceil() + 2.0 * px(8.0), y, px(LINK_H))));
                y += px(LINK_H);
            }
            out.note = centred(text_w, y, px(LINK_H));
        }
        Page::Confirm => {
            let gap = px(GAP);
            let lines = px(LINE_H) * LOSS.len() as f32;
            let block = px(FORM_DISC)
                + gap
                + px(TITLE_H)
                + px(8.0)
                + lines
                + px(GAP_LINE)
                + px(GAP_GRID)
                + px(BUTTON_H)
                + px(8.0)
                + px(LINK_H);
            let mut y = start(block, px(AIR));
            out.disc = Some(centred(px(FORM_DISC), y, px(FORM_DISC)));
            y += px(FORM_DISC) + gap;
            out.title = centred(text_w, y, px(TITLE_H));
            y += px(TITLE_H) + px(8.0);
            for n in 0..LOSS.len() {
                // The last line stands a little apart: it is the warning.
                if n + 1 == LOSS.len() {
                    y += px(GAP_LINE);
                }
                out.lines.push(centred(text_w, y, px(LINE_H)));
                y += px(LINE_H);
            }
            y += px(GAP_GRID);
            buttons(&mut out, centred(px(FORM_W), y, px(BUTTON_H)), y, px(BUTTON_H), px(CHECK_GAP));
            y += px(BUTTON_H) + px(8.0);
            out.note = centred(text_w, y, px(LINK_H));
        }
    }
    out.items.push((Item::Close, close));
    out
}

/// "Cancel" and the page's own action, side by side across `form`.
fn buttons(out: &mut Layout, form: RectF, y: f32, high: f32, gap: f32) {
    let half = ((form.width() - gap) / 2.0).floor();
    out.items.push((Item::Cancel, RectF::new(form.left, y, form.left + half, y + high)));
    out.items.push((Item::Submit, RectF::new(form.right - half, y, form.right, y + high)));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arrow {
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
}

/// The card an arrow goes to from card `from`, of `count` in rows of
/// `COLUMNS`. Down from above a shorter last row goes to its last card.
pub fn step(from: usize, count: usize, arrow: Arrow) -> usize {
    let last = count.saturating_sub(1);
    let from = from.min(last);
    match arrow {
        Arrow::Left => from.saturating_sub(1),
        Arrow::Right => (from + 1).min(last),
        Arrow::Up => from.checked_sub(COLUMNS).unwrap_or(from),
        Arrow::Down if from / COLUMNS < last / COLUMNS => (from + COLUMNS).min(last),
        Arrow::Down => from,
        Arrow::Home => 0,
        Arrow::End => last,
    }
}

/// The stop after (or before) `from`, going round. From nowhere: the first
/// (or the last).
pub fn next_stop(stops: &[Item], from: Option<Item>, back: bool) -> Option<Item> {
    let count = stops.len();
    if count == 0 {
        return None;
    }
    let at = from.and_then(|item| stops.iter().position(|s| *s == item));
    let next = match (at, back) {
        (Some(at), false) => (at + 1) % count,
        (Some(at), true) => (at + count - 1) % count,
        (None, false) => 0,
        (None, true) => count - 1,
    };
    Some(stops[next])
}

/// The scroll that brings `card` whole into `grid`, from `scroll`.
pub fn scroll_to(card: RectF, grid: RectF, halo: f32, scroll: f32) -> f32 {
    let (top, bottom) = (grid.top + halo, grid.bottom - halo);
    if card.top < top {
        scroll - (top - card.top)
    } else if card.bottom > bottom {
        scroll + (card.bottom - bottom)
    } else {
        scroll
    }
}

pub fn halo(scale: f32) -> f32 {
    (HALO * scale).round()
}

/// A wheel notch: one row of cards.
pub fn row_step(scale: f32) -> f32 {
    ((CARD_H + CARD_GAP) * scale).round()
}

/// A name in one line, or in two when it does not fit: cut at the last
/// space that leaves the first line within `max`, or anywhere in a word
/// longer than the line. The second line keeps the rest (the drawing cuts
/// it with an ellipsis).
pub fn name_lines(name: &str, max: f32, width: impl Fn(&str) -> f32) -> (String, Option<String>) {
    if width(name) <= max {
        return (name.to_owned(), None);
    }
    let fits = |end: &usize| width(name[..*end].trim_end()) <= max;
    let space = name.match_indices(' ').map(|(i, _)| i).filter(|i| *i > 0).rfind(fits);
    let cut = space.or_else(|| name.char_indices().map(|(i, _)| i).filter(|i| *i > 0).rfind(fits));
    match cut {
        Some(cut) => (name[..cut].trim_end().to_owned(), Some(name[cut..].trim_start().to_owned())),
        None => (name.to_owned(), None),
    }
}

// ---------- the drawing ----------

pub fn label_font(scale: f32) -> Font {
    Font::new(size::TEXT * scale, size::REGULAR, Align::Leading)
}

pub fn link_font(scale: f32) -> Font {
    Font::new(size::TEXT_SMALL * scale, size::REGULAR, Align::Center)
}

/// A profile's card.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub name: String,
    pub initial: char,
    pub color: GroupColor,
    /// The profile asks for Windows Hello.
    pub locked: bool,
}

/// What changes with the page.
pub enum Content<'a> {
    Choose { cards: &'a [Card], startup: bool },
    Form { new: bool, initial: char, color: GroupColor, chosen: usize, shortcut: bool, ready: bool },
    Confirm { card: &'a Card },
}

pub struct Paint<'a> {
    pub palette: &'a Palette,
    pub scale: f32,
    pub width: i32,
    pub height: i32,
    pub layout: &'a Layout,
    pub content: Content<'a>,
    /// The focus shows only after a key.
    pub focus: Option<Item>,
    pub note: Option<&'a str>,
    /// A Windows Hello prompt is up: the actions wait.
    pub waiting: bool,
    /// The hover and the press of each item, 0 to 1.
    pub level: &'a dyn Fn(Item) -> (f32, f32),
}

/// The ink that reads on a profile's disc: the dark palette's tones are
/// light (as the strip's profile button).
fn on_disc(pal: &Palette) -> Rgb {
    if pal.dark { Rgb::grey(0x17) } else { Rgb::grey(0xFF) }
}

pub fn paint(g: &Painter, p: &Paint) {
    let pal = p.palette;
    let s = p.scale;
    g.fill(RectF::new(0.0, 0.0, p.width as f32, p.height as f32), pal.chrome);
    let title_font = Font::new(TITLE_TEXT * s, size::MEDIUM, Align::Center);
    let line_font = Font::new(size::TEXT * s, size::REGULAR, Align::Center);
    match &p.content {
        Content::Choose { cards, startup } => {
            g.text(TITLE, p.layout.title, title_font, pal.ink);
            if let Some(line) = p.layout.lines.first() {
                g.text(SUBTITLE, *line, line_font, pal.ink_muted);
            }
            g.clip(p.layout.grid, |g| {
                for (n, card) in cards.iter().enumerate() {
                    draw_card(g, p, n, card);
                }
                draw_add(g, p);
            });
            draw_scrollbar(g, p);
            draw_check(g, p, Item::Startup, STARTUP_LABEL, *startup);
        }
        Content::Form { new, initial, color, chosen, shortcut, ready } => {
            g.text(if *new { "New profile" } else { "Edit profile" }, p.layout.title, title_font, pal.ink);
            if let Some(disc) = p.layout.disc {
                draw_disc(g, disc, *initial, *color, pal, 28.0 * s);
            }
            if let Some(field) = p.layout.rect(Item::Name) {
                widgets::draw_well(g, field, pal, s);
                if p.focus == Some(Item::Name) {
                    focus_ring(g, field, size::RADIUS_FIELD * s, pal, s);
                }
            }
            for (n, color) in GroupColor::ALL.into_iter().enumerate() {
                draw_swatch(g, p, n, color, n == *chosen);
            }
            draw_check(g, p, Item::Shortcut, SHORTCUT_LABEL, *shortcut);
            draw_action(g, p, Item::Cancel, "Cancel", ButtonKind::Secondary, false);
            draw_action(g, p, Item::Submit, if *new { "Add" } else { "Save" }, ButtonKind::Primary, !*ready);
            draw_delete_link(g, p);
        }
        Content::Confirm { card } => {
            if let Some(disc) = p.layout.disc {
                draw_disc(g, disc, card.initial, card.color, pal, 28.0 * s);
            }
            g.text(&format!("Delete “{}”?", card.name), p.layout.title, title_font, pal.ink);
            for (n, (text, line)) in LOSS.into_iter().zip(&p.layout.lines).enumerate() {
                g.text(text, *line, line_font, if n + 1 == LOSS.len() { pal.ink } else { pal.ink_muted });
            }
            draw_action(g, p, Item::Cancel, "Cancel", ButtonKind::Secondary, false);
            draw_danger(g, p, "Delete profile");
        }
    }
    if let Some(note) = p.note {
        g.text(note, p.layout.note, link_font(s), pal.ink_quiet);
    }
    draw_close(g, p);
}

/// The disc of a profile with its initial, `text` pixels high.
fn draw_disc(g: &Painter, disc: RectF, initial: char, color: GroupColor, pal: &Palette, text: f32) {
    g.round(disc, disc.width() / 2.0, group_tone(color, pal.dark).fill);
    let mut buffer = [0u8; 4];
    let letter: &str = initial.encode_utf8(&mut buffer);
    g.text(letter, disc, Font::new(text, size::MEDIUM, Align::Center), on_disc(pal));
}

fn draw_card(g: &Painter, p: &Paint, n: usize, card: &Card) {
    let (pal, s) = (p.palette, p.scale);
    let px = |v: f32| (v * s).round();
    let item = Item::Card(n);
    let Some(rect) = p.layout.rect(item).filter(|r| g.visible(r.inset(-px(HALO), -px(HALO)))) else { return };
    let (over, pressed) = (p.level)(item);
    let (dots_over, dots_pressed) = (p.level)(Item::More(n));
    // The dots are part of the card: the card stays lit under them.
    let lit = over.max(dots_over);
    let ground = pal.field.mix(pal.row_hover, lit).mix(pal.pin_live, pressed);
    let radius = size::RADIUS_PANEL * s;
    g.ring_card(rect, radius, ground, pal.dark, 1.0, s);
    let focused = p.focus == Some(item);
    if focused {
        focus_ring(g, rect, radius, pal, s);
    }
    let disc = disc_in(rect, px(CARD_DISC_TOP), px(CARD_DISC));
    draw_disc(g, disc, card.initial, card.color, pal, 24.0 * s);
    if card.locked {
        draw_lock(g, disc, ground, pal, s);
    }
    let font = Font::new(size::TEXT * s, size::MEDIUM, Align::Center);
    let max = rect.width() - 2.0 * px(NAME_PAD);
    let (first, second) = name_lines(&card.name, max, |text| g.measure(text, font));
    let line = |n: f32| {
        let top = rect.top + px(NAME_TOP) + n * px(NAME_H);
        RectF::new(rect.left + px(NAME_PAD), top, rect.right - px(NAME_PAD), top + px(NAME_H))
    };
    g.text(&first, line(0.0), font, pal.ink);
    if let Some(second) = second {
        g.text(&second, line(1.0), font, pal.ink);
    }
    // The dots come with the pointer or the focus: at rest a card is only
    // the person it stands for.
    let shown = if focused { 1.0 } else { lit };
    if let Some(dots) = p.layout.rect(Item::More(n)).filter(|_| shown > 0.0) {
        tabbar::ghost_ground(g, dots, size::RADIUS_CONTROL * s, dots_over, dots_pressed, pal);
        let (cx, cy) = dots.center();
        let r = 1.25 * s;
        let ink = Color::from(pal.ink_muted.mix(pal.ink, dots_over)).with_alpha(shown);
        for step in [-1.0, 0.0, 1.0] {
            let x = cx + step * 4.5 * s;
            g.round(RectF::new(x - r, cy - r, x + r, cy + r), r, ink);
        }
    }
}

fn disc_in(card: RectF, top: f32, d: f32) -> RectF {
    let left = (card.left + (card.width() - d) / 2.0).round();
    RectF::new(left, card.top + top, left + d, card.top + top + d)
}

/// The padlock at the foot of a disc, cut out of it by a ring of the card.
fn draw_lock(g: &Painter, disc: RectF, ground: Rgb, pal: &Palette, s: f32) {
    let d = BADGE * s;
    let (right, bottom) = (disc.right + 4.0 * s, disc.bottom + 4.0 * s);
    let badge = RectF::new(right - d, bottom - d, right, bottom);
    g.round(badge, d / 2.0, ground);
    let inner = badge.inset(2.0 * s, 2.0 * s);
    g.round(inner, inner.width() / 2.0, pal.ink_quiet);
    let (cx, cy) = inner.center();
    let ink = pal.field;
    let body = RectF::new(cx - 3.75 * s, cy - 0.75 * s, cx + 3.75 * s, cy + 4.25 * s);
    let w = 1.25 * s;
    let half = std::f32::consts::PI;
    let (r, foot) = (2.25 * s, cy - 2.0 * s);
    g.arc(cx, foot, r, -half / 2.0, half, w, ink);
    g.line((cx - r, foot), (cx - r, body.top), w, ink);
    g.line((cx + r, foot), (cx + r, body.top), w, ink);
    g.round(body, 1.25 * s, ink);
}

/// "Add": the place of a disc with a plus in it, and no card under it.
fn draw_add(g: &Painter, p: &Paint) {
    let (pal, s) = (p.palette, p.scale);
    let px = |v: f32| (v * s).round();
    let Some(rect) = p.layout.rect(Item::Add) else { return };
    let (over, pressed) = (p.level)(Item::Add);
    let radius = size::RADIUS_PANEL * s;
    tabbar::ghost_ground(g, rect, radius, over, pressed, pal);
    if p.focus == Some(Item::Add) {
        focus_ring(g, rect, radius, pal, s);
    }
    let disc = disc_in(rect, px(CARD_DISC_TOP), px(CARD_DISC));
    let ink = pal.ink_muted.mix(pal.ink, over);
    g.outline(disc, disc.width() / 2.0, s.max(1.0), pal.line_strong);
    let (cx, cy) = disc.center();
    let arm = 8.0 * s;
    g.line((cx - arm, cy), (cx + arm, cy), 1.5 * s, ink);
    g.line((cx, cy - arm), (cx, cy + arm), 1.5 * s, ink);
    let name = RectF::new(rect.left, rect.top + px(NAME_TOP), rect.right, rect.top + px(NAME_TOP) + px(NAME_H));
    g.text("Add", name, Font::new(size::TEXT * s, size::REGULAR, Align::Center), ink);
}

/// A thin thumb beside the cards, when there are more rows than fit.
fn draw_scrollbar(g: &Painter, p: &Paint) {
    let (layout, s) = (p.layout, p.scale);
    let Some(first) = layout.rect(Item::Card(0)).filter(|_| layout.scroll_max > 0.0) else { return };
    let track = layout.grid.inset(0.0, halo(s));
    let scrolled = track.top - first.top;
    let all = track.height() + layout.scroll_max;
    let high = (track.height() * track.height() / all).max(24.0 * s);
    let top = track.top + (track.height() - high) * (scrolled / layout.scroll_max).clamp(0.0, 1.0);
    let left = track.right + 10.0 * s;
    let w = 4.0 * s;
    g.round(RectF::new(left, top, left + w, top + high), w / 2.0, p.palette.line_strong);
}

fn draw_swatch(g: &Painter, p: &Paint, n: usize, color: GroupColor, chosen: bool) {
    let (pal, s) = (p.palette, p.scale);
    let item = Item::Swatch(n);
    let Some(rect) = p.layout.rect(item) else { return };
    let (over, _) = (p.level)(item);
    let fill = group_tone(color, pal.dark).fill;
    // At rest a dot; the chosen one stands in a ring of its own colour.
    let grown = if chosen { 1.0 } else { over };
    let dot = rect.inset((3.0 - grown * 0.5) * s, (3.0 - grown * 0.5) * s);
    g.round(dot, dot.width() / 2.0, fill);
    if chosen {
        let ring = rect.inset(-1.5 * s, -1.5 * s);
        g.outline(ring, ring.width() / 2.0, 1.5 * s, fill);
    }
    if p.focus == Some(item) {
        let around = rect.inset(-2.0 * s, -2.0 * s);
        focus_ring(g, around, around.width() / 2.0, pal, s);
    }
}

/// A check box with its label at the right, in the look of
/// `widgets::draw_check`, which only draws native controls.
fn draw_check(g: &Painter, p: &Paint, item: Item, label: &str, on: bool) {
    let (pal, s) = (p.palette, p.scale);
    let px = |v: f32| (v * s).round();
    let Some(rect) = p.layout.rect(item) else { return };
    let (over, pressed) = (p.level)(item);
    let side = px(CHECK_BOX);
    let top = (rect.top + (rect.height() - side) / 2.0).round();
    let mark = RectF::new(rect.left, top, rect.left + side, top + side);
    let radius = size::RADIUS_CHIP * s;
    let surface = if on { pal.accent } else { pal.field.mix(pal.tab_hover, pressed) };
    let edge = if on { pal.accent } else { pal.line_strong.mix(pal.accent, 0.4 * over) };
    g.round(mark, radius, surface);
    g.outline(mark, radius, 1.0, edge);
    if on {
        let at = |x: f32, y: f32| (mark.left + x * side / 16.0, mark.top + y * side / 16.0);
        g.polyline(&[at(4.0, 8.3), at(6.8, 11.0), at(12.0, 5.2)], 1.6 * s, pal.on_accent);
    }
    if p.focus == Some(item) {
        focus_ring(g, mark, radius, pal, s);
    }
    let text = RectF::new(mark.right + px(CHECK_GAP), rect.top, rect.right + s, rect.bottom);
    g.text(label, text, label_font(s), pal.ink_muted.mix(pal.ink, over));
}

fn state_of(p: &Paint, item: Item, disabled: bool) -> ButtonState {
    let (hot, pressed) = (p.level)(item);
    ButtonState { hot, pressed, focused: p.focus == Some(item), disabled: disabled || p.waiting }
}

fn draw_action(g: &Painter, p: &Paint, item: Item, text: &str, kind: ButtonKind, disabled: bool) {
    let Some(rect) = p.layout.rect(item) else { return };
    widgets::draw_button(g, rect, text, kind, state_of(p, item, disabled), p.palette, p.scale);
}

/// The button that destroys: the palette's red, only on the question.
fn draw_danger(g: &Painter, p: &Paint, text: &str) {
    let (pal, s) = (p.palette, p.scale);
    let Some(rect) = p.layout.rect(Item::Submit) else { return };
    let state = state_of(p, Item::Submit, false);
    let alpha = if state.disabled { 0.45 } else { 1.0 };
    let radius = size::RADIUS_FIELD * s;
    let red = group_tone(GroupColor::Red, pal.dark);
    let fill = red.fill.mix(red.ink, state.hot.max(state.pressed) * 0.6);
    g.round(rect, radius, Color::from(fill).with_alpha(alpha));
    if state.focused {
        focus_ring(g, rect, radius, pal, s);
    }
    let font = Font::new(size::TEXT_SMALL * s, size::MEDIUM, Align::Center);
    g.text(text, rect, font, Color::from(on_disc(pal)).with_alpha(alpha));
}

/// "Delete profile…" under the form: quiet, red under the pointer.
fn draw_delete_link(g: &Painter, p: &Paint) {
    let (pal, s) = (p.palette, p.scale);
    let Some(rect) = p.layout.rect(Item::Delete) else { return };
    let (over, _) = (p.level)(Item::Delete);
    let red = group_tone(GroupColor::Red, pal.dark).fill;
    if p.focus == Some(Item::Delete) {
        focus_ring(g, rect, size::RADIUS_CONTROL * s, pal, s);
    }
    g.text(DELETE_LABEL, rect, link_font(s), pal.ink_muted.mix(red, over));
}

fn draw_close(g: &Painter, p: &Paint) {
    let (pal, s) = (p.palette, p.scale);
    let Some(rect) = p.layout.rect(Item::Close) else { return };
    let (over, pressed) = (p.level)(Item::Close);
    tabbar::ghost_ground(g, rect, size::RADIUS_CONTROL * s, over, pressed, pal);
    let (cx, cy) = rect.center();
    let arm = 4.0 * s;
    let ink = pal.ink_muted.mix(pal.ink, over);
    g.line((cx - arm, cy - arm), (cx + arm, cy + arm), 1.1 * s, ink);
    g.line((cx + arm, cy - arm), (cx - arm, cy + arm), 1.1 * s, ink);
}

/// The focus of the design system: 1 px of the accent and its soft halo.
fn focus_ring(g: &Painter, rect: RectF, radius: f32, pal: &Palette, s: f32) {
    let halo = Color::from(pal.accent).with_alpha(lift::FOCUS_HALO);
    g.outline(rect.inset(-2.0 * s, -2.0 * s), radius + 2.0 * s, 3.0 * s, halo);
    g.outline(rect, radius, s.max(1.0), pal.accent);
}

#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/picker_view.rs"]
#[rustfmt::skip]
mod tests;
