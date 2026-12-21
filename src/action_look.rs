//! What an extension sets on its toolbar button: `action.setIcon`,
//! `setTitle`, `setBadgeText`, `setBadgeBackgroundColor`,
//! `setBadgeTextColor`, `enable` and `disable` (and the `browserAction`
//! names of a manifest of version 2). The engine keeps these values and
//! answers its own getters, but it draws no button: the shim of the
//! extension tells each change to Nea (`extension_shim`), and Nea draws its
//! own button from what is kept here.
//!
//! A value is for all tabs, or for one tab of the engine (`tabId`). The
//! value of the tab on screen wins, as in Chrome. All of it is in memory
//! only: Chrome also forgets it when the browser closes.

use std::{collections::HashMap, rc::Rc};

use serde_json::Value;

use crate::image::Pixels;

/// The longest side of an icon given as pixels. The shim sends 64 at most.
pub const MAX_ICON_SIDE: u32 = 128;
/// The tabs one extension keeps values for. Past it, the oldest go.
const MAX_TABS: usize = 400;
/// The badge shows four characters, as in Chrome; a longer text is cut.
pub const BADGE_CHARS: usize = 4;
const MAX_TITLE_CHARS: usize = 300;

/// The colours of a badge with no colour set.
const BADGE_GROUND: [u8; 4] = [0x5f, 0x63, 0x68, 0xff];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Icon {
    /// A file of the extension, as a path in its folder.
    File(String),
    /// Pixels ready to draw (`setIcon` with `imageData`).
    Pixels(Rc<Pixels>),
}

/// What is set, for all tabs or for one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Values {
    pub title: Option<String>,
    pub badge: Option<String>,
    pub badge_color: Option<[u8; 4]>,
    pub text_color: Option<[u8; 4]>,
    pub enabled: Option<bool>,
    pub icon: Option<Icon>,
}

impl Values {
    fn is_empty(&self) -> bool {
        *self == Values::default()
    }
}

/// One message of the shim. A field that is `None` did not change;
/// `Some(None)` is a value taken away.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    /// The tab loads another page: what was set for it is gone.
    pub reset: bool,
    pub title: Option<Option<String>>,
    pub badge: Option<Option<String>>,
    pub badge_color: Option<Option<[u8; 4]>>,
    pub text_color: Option<Option<[u8; 4]>>,
    pub enabled: Option<bool>,
    pub icon: Option<Icon>,
}

/// The button of one extension, as it is set now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    all: Values,
    tabs: HashMap<i64, Values>,
}

/// What Nea draws for the tab on screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown<'a> {
    pub title: Option<&'a str>,
    /// Empty: no badge.
    pub badge: &'a str,
    pub badge_color: [u8; 4],
    pub text_color: [u8; 4],
    pub enabled: bool,
    /// `None`: the icon of the manifest.
    pub icon: Option<&'a Icon>,
}

impl Look {
    /// Takes one change, for the engine tab `tab` or for all tabs.
    pub fn apply(&mut self, tab: Option<i64>, change: Change) {
        if let Some(tab) = tab
            && !self.tabs.contains_key(&tab)
            && self.tabs.len() >= MAX_TABS
            && let Some(oldest) = self.tabs.keys().min().copied()
        {
            // Tab ids of the engine only grow: the least is the oldest.
            self.tabs.remove(&oldest);
        }
        let values = match tab {
            Some(tab) => self.tabs.entry(tab).or_default(),
            None => &mut self.all,
        };
        if change.reset {
            *values = Values::default();
        }
        if let Some(title) = change.title {
            values.title = title;
        }
        if let Some(badge) = change.badge {
            values.badge = badge;
        }
        if let Some(color) = change.badge_color {
            values.badge_color = color;
        }
        if let Some(color) = change.text_color {
            values.text_color = color;
        }
        if let Some(enabled) = change.enabled {
            values.enabled = Some(enabled);
        }
        if let Some(icon) = change.icon {
            values.icon = Some(icon);
        }
        if let Some(tab) = tab
            && self.tabs.get(&tab).is_some_and(Values::is_empty)
        {
            self.tabs.remove(&tab);
        }
    }

    /// A tab closed: nothing is kept for it.
    pub fn forget_tab(&mut self, tab: i64) {
        self.tabs.remove(&tab);
    }

    /// What shows for the engine tab `tab` (`None`: Nea does not know which
    /// engine tab is on screen, so only the values for all tabs show).
    pub fn shown(&self, tab: Option<i64>) -> Shown<'_> {
        let own = tab.and_then(|tab| self.tabs.get(&tab));
        fn pick<'a, T: ?Sized>(
            own: Option<&'a Values>,
            all: &'a Values,
            of: impl Fn(&'a Values) -> Option<&'a T>,
        ) -> Option<&'a T> {
            own.and_then(&of).or_else(|| of(all))
        }
        let badge_color = pick(own, &self.all, |v| v.badge_color.as_ref()).copied().unwrap_or(BADGE_GROUND);
        Shown {
            title: pick(own, &self.all, |v| v.title.as_deref()),
            badge: pick(own, &self.all, |v| v.badge.as_deref()).unwrap_or(""),
            badge_color,
            text_color: pick(own, &self.all, |v| v.text_color.as_ref()).copied().unwrap_or_else(|| ink_on(badge_color)),
            enabled: pick(own, &self.all, |v| v.enabled.as_ref()).copied().unwrap_or(true),
            icon: pick(own, &self.all, |v| v.icon.as_ref()),
        }
    }

    /// Whether anything is set.
    pub fn is_empty(&self) -> bool {
        self.all.is_empty() && self.tabs.is_empty()
    }
}

/// Black or white, the one that reads on `ground` (Chrome picks the badge
/// text this way when the extension sets no text colour).
pub fn ink_on(ground: [u8; 4]) -> [u8; 4] {
    let [r, g, b, _] = ground.map(f32::from);
    if 0.299 * r + 0.587 * g + 0.114 * b > 150.0 { [0, 0, 0, 0xff] } else { [0xff, 0xff, 0xff, 0xff] }
}

fn cut(text: &str, chars: usize) -> String {
    text.chars().filter(|c| !c.is_control()).take(chars).collect()
}

fn color(value: &Value) -> Option<[u8; 4]> {
    let list = value.as_array().filter(|list| list.len() == 4)?;
    let mut out = [0u8; 4];
    for (slot, part) in out.iter_mut().zip(list) {
        *slot = part.as_f64().filter(|n| (0.0..=255.0).contains(n))? as u8;
    }
    Some(out)
}

/// A value that the shim sends as itself, or as `null` when it is taken
/// away. Absent: not in this change. Not readable: not in this change.
fn field<T>(look: &Value, name: &str, read: impl Fn(&Value) -> Option<T>) -> Option<Option<T>> {
    match look.get(name)? {
        Value::Null => Some(None),
        value => read(value).map(Some),
    }
}

/// The `look` part of a message of the shim. The shim is trusted no more
/// than the extension it runs in: every text is cut and every size is
/// checked.
pub fn parse(look: &Value) -> Option<Change> {
    look.as_object()?;
    let icon = look.get("icon").and_then(|icon| {
        if let Some(path) = icon.get("path").and_then(Value::as_str) {
            return crate::extension_shim::inside_path(path).map(Icon::File);
        }
        let width = u32::try_from(icon.get("w")?.as_u64()?).ok().filter(|w| (1..=MAX_ICON_SIDE).contains(w))?;
        let height = u32::try_from(icon.get("h")?.as_u64()?).ok().filter(|h| (1..=MAX_ICON_SIDE).contains(h))?;
        let rgba = from_base64(icon.get("rgba")?.as_str()?)?;
        (rgba.len() == (width * height * 4) as usize)
            .then(|| Icon::Pixels(Rc::new(Pixels { width, height, data: premultiplied_bgra(&rgba) })))
    });
    Some(Change {
        reset: look.get("reset").and_then(Value::as_bool).unwrap_or(false),
        title: field(look, "title", |v| v.as_str().map(|t| cut(t, MAX_TITLE_CHARS))),
        badge: field(look, "badge", |v| v.as_str().map(|t| cut(t, BADGE_CHARS))),
        badge_color: field(look, "badgeColor", color),
        text_color: field(look, "textColor", color),
        enabled: look.get("enabled").and_then(Value::as_bool),
        icon,
    })
}

/// Standard base64 (with or without padding); `None` for any other text.
pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    let text = text.trim_end_matches('=');
    if text.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let (mut bits, mut have) = (0u32, 0u32);
    for byte in text.bytes() {
        let six = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(six);
        have += 6;
        if have >= 8 {
            have -= 8;
            out.push((bits >> have) as u8);
        }
    }
    Some(out)
}

/// RGBA pixels as Direct2D takes them: BGRA with the colour multiplied by
/// the alpha.
pub fn premultiplied_bgra(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for pixel in rgba.chunks_exact(4) {
        let alpha = u32::from(pixel[3]);
        let part = |c: u8| ((u32::from(c) * alpha + 127) / 255) as u8;
        out.extend_from_slice(&[part(pixel[2]), part(pixel[1]), part(pixel[0]), pixel[3]]);
    }
    out
}

/// The icon file that a manifest gives its button, as a path in the
/// folder: `default_icon` of `action` (or `browser_action`, `page_action`),
/// else `icons`. Of many sizes, the smallest of 32 pixels or more, else
/// the largest: Nea draws it at 16 to 32 pixels.
pub fn manifest_icon(manifest: &Value) -> Option<String> {
    let of_button =
        ["action", "browser_action", "page_action"].iter().find_map(|key| manifest.get(key)?.get("default_icon"));
    [of_button, manifest.get("icons")].into_iter().flatten().find_map(|icon| match icon {
        Value::String(path) => crate::extension_shim::inside_path(path),
        Value::Object(sizes) => {
            let mut sized: Vec<(u32, &str)> =
                sizes.iter().filter_map(|(size, path)| Some((size.parse().ok()?, path.as_str()?))).collect();
            sized.sort_by_key(|(size, _)| *size);
            let best = sized.iter().find(|(size, _)| *size >= 32).or(sized.last())?;
            crate::extension_shim::inside_path(best.1)
        }
        _ => None,
    })
}

/// The title that a manifest gives its button (`default_title`).
pub fn manifest_title(manifest: &Value) -> Option<String> {
    ["action", "browser_action", "page_action"]
        .iter()
        .find_map(|key| manifest.get(key)?.get("default_title")?.as_str())
        .filter(|title| !title.trim().is_empty())
        .map(str::to_string)
}

#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/action_look.rs"]
#[rustfmt::skip]
mod tests;
