//! F10's Controls page: larp-frontier's Bindings page (its `settings/menu.rs` Keyboard and mouse
//! sub-tab), fitted to this menu. The mouse's sensitivity, its sensitivity when aimed in and the
//! turn speed cap first (Left / Right step them at once, quicker the longer they are held; A types
//! a number), then every binding of `bindings.ini` (the controller rows and the game's actions by
//! name): A (Enter) on one, then the key or mouse button for it, written to `bindings.ini` at once
//! and taken at the next start (Esc or a pad's B cancels). The file and its reading are
//! `super::binds` (larp-frontier's).

use larp_gpu::overlay::{MenuRow, Tag, VISIBLE_ROWS};

use super::binds;
use super::menu::{BACK, CONFIRM, DOWN, LEFT, NEXT_PAGE, PREV_PAGE, RIGHT, UP};

/// The page's state between polls.
#[derive(Default)]
pub(super) struct Page {
    /// The bindings as read when the page was last opened or changed.
    binds: Vec<binds::Binding>,
    /// Whether [`Page::binds`] was read since the menu opened.
    read: bool,
    cursor: usize,
    top: usize,
    /// A key being waited for (the selected binding's).
    capture: Option<binds::Capture>,
    /// A number being typed (the selected number row's).
    typing: Option<binds::Typing>,
    /// Left or Right held on a number row: polls so far (the step grows).
    repeats: u32,
    /// The status line: what the last change did.
    note: Option<String>,
}

/// What the menu does after an action of this page.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum After {
    Stay,
    Close,
    /// To the next page (`true`) or the one before.
    Turn(bool),
}

/// The page as the overlay draws it.
pub(super) struct Shown {
    pub(super) title: String,
    pub(super) hint: String,
    pub(super) rows: Vec<MenuRow>,
    pub(super) selected: usize,
    pub(super) top: usize,
    pub(super) editing: bool,
    pub(super) about_title: String,
    pub(super) about: String,
    pub(super) status: String,
    pub(super) warn: bool,
}

/// Whether binding `b` is a number row (sensitivity, aimed sensitivity, turn cap), not keys.
fn is_number(b: &binds::Binding) -> bool {
    b.key == binds::SENSITIVITY || b.key == binds::AIMED || b.key == binds::TURN_CAP
}

impl Page {
    /// A key or a number is being waited for: the menu gives this page every poll ([`Page::capture`]).
    pub(super) fn listening(&self) -> bool {
        self.capture.is_some() || self.typing.is_some()
    }

    /// The menu closes: nothing is waited for, the file is read again at the next open.
    pub(super) fn cancel(&mut self) {
        self.capture = None;
        self.typing = None;
        self.read = false;
        self.repeats = 0;
        self.note = None;
    }

    fn refresh(&mut self) {
        if !self.read {
            self.binds = binds::load();
            self.read = true;
            self.cursor = self.cursor.min(self.binds.len().saturating_sub(1));
        }
    }

    /// A poll while listening: `pressed` the menu's actions new at this poll (a pad's B cancels).
    /// The keys and mouse buttons are read by `binds` itself. True when the page changed.
    pub(super) fn capture(&mut self, _held: u32, pressed: u32, _keys: &[u8]) -> bool {
        if let Some(t) = self.typing.as_mut() {
            return match t.poll() {
                binds::Typed::Editing => true,
                binds::Typed::Cancelled => {
                    self.typing = None;
                    self.note = Some("Not changed.".into());
                    true
                }
                binds::Typed::Done(v) => {
                    self.typing = None;
                    match v {
                        Some(v) => self.set_number(self.cursor, v),
                        None => self.note = Some("Not a number: not changed.".into()),
                    }
                    true
                }
            };
        }
        let Some(c) = self.capture.as_mut() else { return false };
        if pressed & BACK != 0 {
            self.capture = None;
            self.note = Some("Not changed.".into());
            return true;
        }
        match c.poll() {
            binds::Captured::Waiting => false,
            binds::Captured::Cancelled => {
                self.capture = None;
                self.note = Some("Not changed.".into());
                true
            }
            binds::Captured::Key(vk) => {
                self.capture = None;
                let Some(b) = self.binds.get(self.cursor).cloned() else { return true };
                let name = binds::key_name(vk);
                self.note = Some(match binds::rebind(&b, &name) {
                    Ok(value) => {
                        let note = format!("{} = {value}: taken at the next start.", b.label);
                        self.binds[self.cursor].value = value;
                        note
                    }
                    Err(why) => why,
                });
                true
            }
        }
    }

    /// Number row `i` set to `v`: the mouse sensitivity (0.10 to 10.00), the aimed sensitivity
    /// (0.10 to 2.00) or the turn cap (0, off, to 90 degrees a frame); at once and in the file.
    fn set_number(&mut self, i: usize, v: f32) {
        let Some(key) = self.binds.get(i).map(|b| b.key.clone()) else { return };
        let (done, said) = if key == binds::TURN_CAP {
            (binds::set_turn_cap(v.round().clamp(0.0, 90.0)), "Turn speed cap: at once, and kept in bindings.ini (0 for none).")
        } else if key == binds::AIMED {
            (binds::set_aimed(v.clamp(0.1, 2.0)), "Mouse sensitivity when aimed in (right mouse button held): at once, and kept in bindings.ini.")
        } else {
            (binds::set_sensitivity(v.clamp(0.1, 10.0)), "Mouse sensitivity: at once, and kept in bindings.ini.")
        };
        self.note = Some(match done {
            Ok(text) => {
                self.binds[i].value = text;
                said.into()
            }
            Err(why) => why,
        });
    }

    /// The menu's actions on this page (not while listening: [`Page::capture`]).
    pub(super) fn act(&mut self, act: u32) -> After {
        self.refresh();
        let rows = self.binds.len();
        let at = self.cursor.min(rows.saturating_sub(1));
        if act & (LEFT | RIGHT) == 0 {
            self.repeats = 0;
        }
        if act & (UP | DOWN | BACK) != 0 {
            self.note = None;
        }
        if act & PREV_PAGE != 0 {
            return After::Turn(false);
        } else if act & NEXT_PAGE != 0 {
            return After::Turn(true);
        } else if rows > 0 && act & UP != 0 {
            self.cursor = (at + rows - 1) % rows;
        } else if rows > 0 && act & DOWN != 0 {
            self.cursor = (at + 1) % rows;
        } else if rows > 0 && act & (LEFT | RIGHT) != 0 && is_number(&self.binds[at]) {
            // Left and right, quicker the longer they are held, at once.
            let turn = self.binds[at].key == binds::TURN_CAP;
            let step = match (turn, self.repeats) {
                (false, 0..=4) => 0.01,
                (false, 5..=12) => 0.05,
                (false, 13..=24) => 0.1,
                (false, _) => 0.25,
                (true, 0..=8) => 1.0,
                (true, _) => 5.0,
            };
            self.repeats += 1;
            let now = self.binds[at].value.parse::<f32>().unwrap_or(if turn { 0.0 } else { 1.0 });
            let next = ((now + if act & RIGHT != 0 { step } else { -step }) * 100.0).round() / 100.0;
            self.set_number(at, next);
        } else if rows > 0 && act & CONFIRM != 0 && is_number(&self.binds[at]) {
            self.typing = Some(binds::Typing::new());
        } else if rows > 0 && act & CONFIRM != 0 {
            self.capture = Some(binds::Capture::new());
        } else if act & BACK != 0 {
            return After::Close;
        }
        self.top = in_view(self.top, self.cursor);
        After::Stay
    }

    /// The page as it stands, for the overlay.
    pub(super) fn shown(&self) -> Shown {
        // Read for the look when no action has read them yet (the page just turned to).
        let loaded;
        let list: &[binds::Binding] = if self.read {
            &self.binds
        } else {
            loaded = binds::load();
            &loaded
        };
        let at = self.cursor.min(list.len().saturating_sub(1));
        let rows = list
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let value = if i == at && self.capture.is_some() {
                    "press a key or mouse button".to_owned()
                } else if i == at && let Some(t) = &self.typing {
                    format!("{}_", t.text())
                } else {
                    binds::shown(&b.key, &b.value)
                };
                MenuRow {
                    label: b.label.clone(),
                    tags: if is_number(b) { Vec::new() } else { vec![Tag::Restart] },
                    value,
                    arrows: is_number(b),
                    idle: None,
                }
            })
            .collect();
        let (about_title, about) = if !binds::available() {
            (
                "Mouse and keyboard is off".to_owned(),
                "Turn Mouse and keyboard on in the launcher (Controls) to bind keys here: the keys are in bindings.ini.".to_owned(),
            )
        } else {
            match list.get(at) {
                Some(b) if is_number(b) => (
                    b.label.clone(),
                    "Left / Right change it at once (hold for bigger steps); A (Enter) types a number. Kept in bindings.ini.".to_owned(),
                ),
                Some(b) => (
                    b.label.clone(),
                    format!(
                        "{} = {}. A (Enter), then the key or mouse button for it: written to bindings.ini at once, taken at the next start. Esc cancels.",
                        b.key,
                        binds::shown(&b.key, &b.value)
                    ),
                ),
                None => ("Controls".to_owned(), "bindings.ini has no bindings.".to_owned()),
            }
        };
        let counter = if list.is_empty() { String::new() } else { format!("{}/{}", at + 1, list.len()) };
        Shown {
            title: "Controls: keyboard and mouse".to_owned(),
            hint: format!("A: rebind \u{b7} Left/Right: numbers \u{b7} {counter}"),
            rows,
            selected: at,
            top: self.top.min(at),
            editing: self.listening(),
            about_title,
            about,
            status: self.note.clone().unwrap_or_else(|| binds::NOTE.to_owned()),
            warn: false,
        }
    }
}

/// The first row shown so that row `at` is in view, from `top`.
fn in_view(top: usize, at: usize) -> usize {
    if at < top {
        at
    } else if at >= top + VISIBLE_ROWS {
        at + 1 - VISIBLE_ROWS
    } else {
        top
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(key: &str, value: &str) -> binds::Binding {
        binds::Binding::for_test(key, value)
    }

    #[test]
    fn the_number_rows_are_the_mouse_settings() {
        assert!(is_number(&row(binds::SENSITIVITY, "1.00")));
        assert!(is_number(&row(binds::AIMED, "1.00")));
        assert!(is_number(&row(binds::TURN_CAP, "6")));
        assert!(!is_number(&row("A", "Space, Enter")));
        assert!(!is_number(&row("INPUT_RELOAD", "R")));
    }

    #[test]
    fn the_view_keeps_the_cursor_in_view() {
        assert_eq!(in_view(0, 0), 0);
        assert_eq!(in_view(5, 2), 2);
        assert_eq!(in_view(0, VISIBLE_ROWS), 1);
        assert_eq!(in_view(3, 4), 3);
    }

    #[test]
    fn up_and_down_go_round_and_back_closes() {
        let mut p = Page { read: true, binds: vec![row("A", "Space"), row("B", "Ctrl"), row("X", "F")], ..Default::default() };
        assert_eq!(p.act(UP), After::Stay);
        assert_eq!(p.cursor, 2);
        p.act(DOWN);
        assert_eq!(p.cursor, 0);
        assert_eq!(p.act(NEXT_PAGE), After::Turn(true));
        assert_eq!(p.act(BACK), After::Close);
        // A on a key row waits for a key; the menu's B cancels.
        p.act(CONFIRM);
        assert!(p.listening());
        assert!(p.capture(0, BACK, &[]));
        assert!(!p.listening());
    }
}
