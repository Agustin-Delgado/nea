//! The keyboard shortcuts of extensions: the `commands` key of a manifest.
//!
//! Each command has a name, a description and, maybe, a suggested key. The
//! person can change or clear the key in Settings (`settings.extension_shortcuts`,
//! one entry for each command: "<extension id>:<command name>" -> a chord,
//! or "" for none). With no entry, the suggested key is the one in force.
//!
//! One chord runs one thing. A chord that a command of Nea uses is never
//! given to a command of an extension, and of two extension commands that
//! want the same chord one loses it: the one that the person set wins over
//! one that a manifest suggests, then the extension that was installed first.
//! In Chrome the one that clashes is left with no key too.
//!
//! This file is pure: the app (`app/extensions_ui.rs`) gives it the list and
//! puts the result in `shortcuts::Shortcuts`.

use std::{collections::HashMap, fs, path::Path};

use serde_json::json;

use crate::shortcuts::{self, Chord};

/// The commands that do what a click on the button of the extension does.
pub const ACTION_COMMANDS: [&str; 3] = ["_execute_action", "_execute_browser_action", "_execute_page_action"];

/// What the shim reads for `commands.getAll()` (`extension_shim.js`), in the
/// folder of a store extension.
pub const FILE: &str = "nea-commands.json";

pub fn is_action(name: &str) -> bool {
    ACTION_COMMANDS.contains(&name)
}

/// One command of one extension, as its manifest says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Declared {
    /// The id that the engine gave the extension.
    pub extension: String,
    pub extension_name: String,
    pub name: String,
    pub description: String,
    /// The chord that the manifest suggests, as Nea writes it.
    pub suggested: Option<String>,
}

impl Declared {
    /// The key of this command in `settings.extension_shortcuts`.
    pub fn key(&self) -> String {
        override_key(&self.extension, &self.name)
    }

    /// What Settings calls it: "Dark Reader: Toggle the extension".
    pub fn label(&self) -> String {
        let what = if !self.description.is_empty() {
            self.description.clone()
        } else if is_action(&self.name) {
            "Activate the extension".to_string()
        } else {
            self.name.clone()
        };
        format!("{}: {what}", self.extension_name)
    }
}

pub fn override_key(extension: &str, name: &str) -> String {
    format!("{extension}:{name}")
}

/// What holds a chord that a command wanted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Holder {
    /// A command of Nea, by its name on the screen.
    Nea(String),
    /// Another command of an extension, by its label.
    Extension(String),
}

impl Holder {
    pub fn describe(&self) -> String {
        match self {
            Holder::Nea(label) => format!("{label} in Nea"),
            Holder::Extension(label) => label.clone(),
        }
    }
}

/// What came of one command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InForce {
    /// The chord that runs it; none when it has none, or lost it.
    pub chord: Option<Chord>,
    /// The chord that it wanted and did not get, and who holds it.
    pub lost: Option<(Chord, Holder)>,
}

/// The chord that the person or the manifest wants for a command, and
/// whether the person chose it. An empty entry is a choice: no key.
fn wanted(declared: &Declared, overrides: &HashMap<String, String>) -> Option<(Chord, bool)> {
    match overrides.get(&declared.key()) {
        Some(text) => shortcuts::parse_chords(text).and_then(|chords| chords.first().copied()).map(|c| (c, true)),
        None => declared.suggested.as_deref().and_then(shortcuts::parse_suggested).map(|c| (c, false)),
    }
}

/// The chord in force for each command of `declared` (the same order).
/// `extension_overrides` is `settings.extension_shortcuts`; `nea_overrides`
/// is `settings.shortcuts`, which decides what chords Nea uses.
pub fn resolve(
    declared: &[Declared],
    extension_overrides: &HashMap<String, String>,
    nea_overrides: &HashMap<String, String>,
) -> Vec<InForce> {
    let nea = shortcuts::table(nea_overrides);
    let mut result: Vec<InForce> = declared.iter().map(|_| InForce { chord: None, lost: None }).collect();
    let wants: Vec<Option<(Chord, bool)>> = declared.iter().map(|d| wanted(d, extension_overrides)).collect();
    let mut held: HashMap<Chord, usize> = HashMap::new();
    // The person's choices first, then what the manifests suggest.
    for chosen in [true, false] {
        for (i, want) in wants.iter().enumerate() {
            let Some((chord, by_person)) = *want else { continue };
            if by_person != chosen {
                continue;
            }
            if let Some((_, command)) = nea.iter().find(|(c, _)| *c == chord) {
                result[i].lost = Some((chord, Holder::Nea(command.label())));
            } else if let Some(&other) = held.get(&chord) {
                result[i].lost = Some((chord, Holder::Extension(declared[other].label())));
            } else {
                held.insert(chord, i);
                result[i].chord = Some(chord);
            }
        }
    }
    result
}

/// The chord as Chrome writes it in `commands.getAll()`: "Ctrl+Alt+Shift+Comma"
/// (the modifiers in that order, and the names of the keys it uses).
pub fn chrome_chord(chord: Chord) -> String {
    let text = shortcuts::format_chord(Chord { ctrl: false, shift: false, alt: false, ..chord });
    let key = match text.as_str() {
        "," => "Comma",
        "." => "Period",
        "PgUp" => "PageUp",
        "PgDn" => "PageDown",
        "Del" => "Delete",
        other => other,
    };
    let mut out = String::new();
    for (on, name) in [(chord.ctrl, "Ctrl+"), (chord.alt, "Alt+"), (chord.shift, "Shift+")] {
        if on {
            out.push_str(name);
        }
    }
    out.push_str(key);
    out
}

/// The text of `nea-commands.json` for the commands of one extension: what
/// `commands.getAll()` answers, with the chords in force.
pub fn file_text(declared: &[&Declared], in_force: &[&InForce]) -> String {
    let list: Vec<_> = declared
        .iter()
        .zip(in_force)
        .map(|(d, f)| {
            let description = if d.description.is_empty() && is_action(&d.name) {
                "Activate the extension"
            } else {
                d.description.as_str()
            };
            json!({ "name": d.name, "description": description, "shortcut": f.chord.map(chrome_chord).unwrap_or_default() })
        })
        .collect();
    serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_string())
}

/// Writes `nea-commands.json` into the folder of a store extension, or
/// deletes it when there is no command. Does nothing when the file already
/// says it. The engine reads a file only when the shim asks for it, so the
/// extension needs no reload.
pub fn write_file(folder: &Path, text: Option<&str>) {
    let path = folder.join(FILE);
    match text {
        Some(text) => {
            if fs::read_to_string(&path).ok().as_deref() != Some(text) {
                let _ = fs::write(&path, text);
            }
        }
        None => {
            if path.exists() {
                let _ = fs::remove_file(&path);
            }
        }
    }
}

#[cfg(all(test, nea_tests))]
#[path = "../tests/unit/extension_commands.rs"]
#[rustfmt::skip]
mod tests;
