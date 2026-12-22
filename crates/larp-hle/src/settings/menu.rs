//! The settings menu over the game: toggled with F10, driven by a pad's
//! d-pad or left stick, A, B, Y and the shoulders, or by the keyboard's
//! arrows, Enter, Escape, Delete, Tab and the page keys
//! (`crate::modules::gameinput` gives the buttons held at each of its
//! polls). While it is open, and after it closes while one of its own actions is still held
//! (at most a second, [`super::handback`]), the title is given no pad or keyboard input. Drawn by
//! `larp_gpu::overlay` (its `menu`): pages by topic in a rail, the page's
//! rows, the selected row's description and the pad's prompts.
//!
//! Up and down move between rows; left and right (or A) start choosing the
//! row's value and step it, A sets it, B cancels; Y sets the default; the
//! shoulders change the page; B closes. Each settings page ends with Reset
//! this page and Reset all pages, which take a second A within 3 seconds.

use std::time::{Duration, Instant};

use larp_game::settings::{Page, TOPICS, Target, When, World};
use larp_gpu::overlay::{self, Menu as View, MenuRow, Pad, Tag, VISIBLE_ROWS};

use super::{Pick, QUEUED, State, file, save, state};

/// The menu's actions, as bits of what is held.
pub const UP: u32 = 1;
pub const DOWN: u32 = 2;
pub const LEFT: u32 = 4;
pub const RIGHT: u32 = 8;
pub const CONFIRM: u32 = 0x10;
pub const BACK: u32 = 0x20;
pub const PREV_PAGE: u32 = 0x40;
pub const NEXT_PAGE: u32 = 0x80;
pub const TOGGLE: u32 = 0x100;
/// Not the menu's: F7 (`LARP_FIRST_PERSON_KEY`) switches the `first_person` option, menu open or not.
pub const FIRST_PERSON: u32 = 0x200;
/// The selected option back to its default (Y, Delete, Backspace).
pub const DEFAULT: u32 = 0x400;

const DIRECTIONS: u32 = UP | DOWN | LEFT | RIGHT;
/// A direction held repeats after this, then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(350);
const REPEAT_EVERY: Duration = Duration::from_millis(90);
/// A reset row's second press counts within this of its first (issue #330's request).
const CONFIRM_WITHIN: Duration = Duration::from_secs(3);

/// The pages: one for each topic, then Controls, then About.
const PAGES: usize = TOPICS.len() + 2;
/// The Controls page (`super::controls`): bindings.ini's mouse settings and keys (larp-frontier's Bindings page).
const CONTROLS: usize = TOPICS.len();

#[derive(Default)]
pub(super) struct Menu {
    open: bool,
    page: usize,
    /// Per page: the row the cursor is on and the first one shown.
    cursor: [usize; PAGES],
    top: [usize; PAGES],
    /// While a value is being chosen: its index in the option's picks
    /// (0 the default).
    edit: Option<usize>,
    /// What was held at the last poll.
    held: u32,
    /// The direction repeating and when it repeats next.
    repeat: Option<(u32, Instant)>,
    /// Closed, and the title gets nothing while one of the menu's actions is still held
    /// ([`super::handback`]).
    hand_back: super::handback::HandBack,
    /// A line for the next panel (a refused change, the log folder opened), and whether it warns.
    note: Option<(String, bool)>,
    /// The prompts' pad, found as the menu opens.
    playstation: bool,
    /// The Controls page's own state.
    controls: super::controls::Page,
    /// While the value being chosen waits for a second A after its warning ([`warning`]): its index.
    asking: Option<usize>,
    /// The marks (`Mark::short`) of the values applied after a warning this session, by option: a
    /// setting is asked about once, again only for another known issue.
    warned: Vec<(usize, &'static str)>,
    /// A reset row pressed once, and when: a second press of it within [`CONFIRM_WITHIN`] resets.
    confirm: Option<(Item, Instant)>,
}

/// A row of a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Item {
    /// The Ray tracing page's preset row ([`RT_PRESETS`]): the five settings the launcher's Ray tracing row sets, at once.
    RtPreset,
    /// An option, by index into the state's.
    Opt(usize),
    OpenLog,
    /// The add-ons the game asked about and those granted (read only; the
    /// launcher's Owned add-ons row or settings.ini's `owned_addons` sets them).
    OwnedAddons,
    Version,
    /// The World page's Clear weather (Skodar's): the weather back to the game's own cycle now.
    ClearWeather,
    /// The Controls page, whose rows are its own (`super::controls`: bindings.ini).
    Controls,
    /// Every option shown on this page back to default ([`reset`]).
    ResetPage,
    /// Every option of every page back to default ([`reset`]).
    ResetAll,
}

/// The host card's features, for the mark beside a value the card cannot run ([`NOT_ON_CARD`]).
fn card() -> super::coherent::Card {
    super::coherent::Card {
        nvidia: larp_gpu::vendor::nvidia_features(),
        dlss: larp_gpu::vendor::dlss_card(),
        dlss_fg: larp_gpu::vendor::dlss_fg_card(),
        skodar: larp_gpu::vendor::skodar_card(),
        rtx_40: larp_gpu::vendor::rtx_40_card(),
    }
}

/// The mark beside a value the card cannot run (`super::coherent::offered`: DLSS off an RTX card,
/// Reflex off an NVIDIA card). A label only: the value can be chosen and is written; what runs in
/// its place is the layer's fallback, said in the log and the row's status.
const NOT_ON_CARD: &str = "not on this card";

/// The rows of page `page` as F10 shows them: [`every_item`], every row in every run (no row is
/// hidden: the rework, owner 12-15, "remove all settings blockers"; before it a player's run hid the
/// rows of one choice, those a variable fixes and the experimental ones); a settings page ends with
/// its two reset rows.
fn items(s: &State, page: usize) -> Vec<Item> {
    let mut list = every_item(s, page);
    if list.iter().any(|i| matches!(i, Item::Opt(_))) {
        list.extend([Item::ResetPage, Item::ResetAll]);
    }
    list
}

/// The pages F10 offers, in order: those with a row to show (every one).
fn pages(s: &State) -> Vec<usize> {
    (0..PAGES).filter(|&p| !items(s, p).is_empty()).collect()
}

/// The page offered after `page` (before it, not `forward`), round the end.
fn turn(s: &State, page: usize, forward: bool) -> usize {
    let offered = pages(s);
    (1..=PAGES)
        .map(|k| if forward { (page + k) % PAGES } else { (page + PAGES - k % PAGES) % PAGES })
        .find(|p| offered.contains(p))
        .unwrap_or(PAGES - 1)
}

/// The menu off a page with nothing to show, to the next one offered.
fn settle(s: &mut State) {
    if items(s, s.menu.page).is_empty() {
        s.menu.page = turn(s, s.menu.page, true);
    }
}

/// Every row of page `page`: a topic's options (not one given at the launch
/// alone), in the table's order; About's three.
fn every_item(s: &State, page: usize) -> Vec<Item> {
    match TOPICS.get(page) {
        Some(&topic) => {
            let mut list: Vec<Item> =
                (0..s.opts.len()).filter(|&i| s.opts[i].def.topic() == topic && !s.opts[i].def.at_launch()).map(Item::Opt).collect();
            // The preset row first on the Ray tracing page.
            if topic == larp_game::settings::Topic::RayTracing {
                list.insert(0, Item::RtPreset);
            }
            // Clear weather under Weather lasts.
            if let Some(at) = list.iter().position(|&i| matches!(i, Item::Opt(o) if s.opts[o].def.target == Target::World(World::WeatherHold))) {
                list.insert(at + 1, Item::ClearWeather);
            }
            list
        }
        None if page == CONTROLS => vec![Item::Controls],
        None => vec![Item::OpenLog, Item::OwnedAddons, Item::Version],
    }
}

fn page_name(page: usize) -> &'static str {
    TOPICS.get(page).map_or(if page == CONTROLS { "Controls" } else { "About" }, |t| t.name())
}

/// The Owned add-ons row's text: each add-on the game asked about, granted
/// or not, and where the owned ones are set.
fn owned_addons_about(asked: &[(String, bool)]) -> String {
    let each: Vec<String> = asked.iter().map(|(id, owned)| format!("{id} {}", if *owned { "granted" } else { "not owned" })).collect();
    format!(
        "{} Add-ons you own on your Xbox account go in the launcher's Owned add-ons row (store ids, commas between; settings.ini's owned_addons), taken at the next start.",
        if each.is_empty() { "The game has asked about no add-on yet.".to_owned() } else { format!("Asked: {}.", each.join(", ")) }
    )
}

/// dilih-stable's version: the release's label built into a packaged larp.exe
/// ([`PACKAGE_LABEL`]: "1.5 RC2"), else as the launcher gives it (`LARP_VERSION`), else this
/// build's own (the workspace's crate version, a developer's build started without the launcher).
fn version() -> String {
    version_of(PACKAGE_LABEL, dilih_core::env::var("LARP_VERSION").ok())
}

/// The release's label, built in at package time: `scripts\package-testers.ps1` sets
/// `STABLE_PACKAGE_VERSION` from the launcher's `AssemblyInformationalVersion` while it builds
/// larp.exe. `None` in a build that was not packaged.
const PACKAGE_LABEL: Option<&str> = option_env!("STABLE_PACKAGE_VERSION");

/// [`version`] from its parts: the packaged label, the launcher's `LARP_VERSION`.
fn version_of(packaged: Option<&str>, launcher: Option<String>) -> String {
    packaged
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
        .or_else(|| launcher.filter(|v| !v.trim().is_empty()))
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned())
}

/// The header's version: [`version`], and in a developer's run (`LARP_DEV=1`: the test switches
/// known to break the game take effect) that it is one. The settings are the same in either run.
fn header_version(version: &str, dev: bool) -> String {
    if dev { format!("{version} (dev mode: test switches on)") } else { version.to_owned() }
}

/// Where the open-the-log-folder row points: the launcher's log folder
/// (`LARP_LOG_DIR`), else the settings file's.
fn log_folder(s: &State) -> std::path::PathBuf {
    dilih_core::env::var_os("LARP_LOG_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| s.path.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_default()
}

/// Where `pick` stands in an option's picks: the default first.
/// The settings the Ray tracing preset row sets (#404, fever308), as the launcher's Ray tracing row does
/// (`launcher/Launcher.cs`, the `raytracing` row's `Inis`).
const RT_MEMBERS: [&str; 5] = ["rt_directional_shadows", "rt_local_shadows", "bvh_quality", "rt_dynamic_shadows", "rt_lod_light_shadows"];

/// The launcher's Ray tracing presets, its values for [`RT_MEMBERS`] (`default`: the game's own for the
/// console chosen). Sun and lamp shadows stay Low in every one; a test holds this table to the launcher's.
const RT_PRESETS: [(&str, [&str; 5]); 5] = [
    ("Auto", ["default", "default", "default", "default", "default"]),
    ("Ultra", ["low", "low", "ultra", "on", "on"]),
    ("High", ["low", "low", "high", "on", "on"]),
    ("Medium", ["low", "low", "medium", "default", "default"]),
    ("Low", ["low", "low", "low", "default", "off"]),
];

/// The preset the five settings are at now (`None`: a mix of the player's, Custom).
fn rt_preset_now(s: &State) -> Option<usize> {
    let now: Vec<&str> = RT_MEMBERS
        .iter()
        .map(|k| s.opts.iter().find(|o| o.def.key == *k).map_or("?", |o| o.wanted.map_or("default", |i| o.def.choices[i].text)))
        .collect();
    RT_PRESETS.iter().position(|(_, values)| values.iter().zip(&now).all(|(v, n)| v == n))
}

/// Preset `p`'s change of each of the five: `(option, pick)`, or why it cannot be applied (a setting
/// missing, or fixed by a variable of the environment). All or none.
fn rt_preset_changes(s: &State, p: usize) -> Result<Vec<(usize, Pick)>, String> {
    RT_MEMBERS
        .iter()
        .zip(RT_PRESETS[p].1)
        .map(|(key, value)| {
            let o = s.opts.iter().position(|o| o.def.key == *key).ok_or_else(|| format!("{key} is not a setting of this build."))?;
            let opt = &s.opts[o];
            if opt.env.is_some() {
                return Err(format!(
                    "{} is fixed by {} in the environment: the preset is not applied.",
                    opt.def.label,
                    opt.def.env.unwrap_or("a variable")
                ));
            }
            let to = if value == "default" { None } else { Some(opt.def.choices.iter().position(|c| c.text == value).ok_or_else(|| format!("{key} has no value {value}."))?) };
            Ok((o, to))
        })
        .collect()
}

/// The preset row's description of preset `p`: its five values.
fn rt_preset_about(p: usize) -> String {
    let [sun, lamps, structures, moving, distant] = RT_PRESETS[p].1;
    format!(
        "The launcher's Ray tracing presets, here. {}: sun shadows {sun}, lamp shadows {lamps}, structures {structures}, moving-object shadows {moving}, distant-light shadows {distant}. Global illumination, reflections and soft shadows are left as they are.",
        RT_PRESETS[p].0
    )
}

/// A press on the preset row. Left and Right look through the presets (nothing changes yet), A applies the one
/// shown (all five at once, the file written once; a value no console runs asks first, as a row does), B or Y's
/// Default (Auto) as a row's.
fn rt_preset(s: &mut State, act: u32, asked: Option<usize>) {
    let n = RT_PRESETS.len();
    let Some(e) = s.menu.edit else {
        let now = rt_preset_now(s).unwrap_or(0);
        s.menu.edit = Some(if act & DEFAULT != 0 {
            0
        } else if act & LEFT != 0 {
            (now + n - 1) % n
        } else if act & RIGHT != 0 {
            (now + 1) % n
        } else {
            now
        });
        return;
    };
    if act & BACK != 0 {
        s.menu.edit = None;
        return;
    }
    if act & (LEFT | RIGHT | DEFAULT) != 0 {
        s.menu.edit = Some(if act & DEFAULT != 0 { 0 } else if act & LEFT != 0 { (e + n - 1) % n } else { (e + 1) % n });
        return;
    }
    let changes = match rt_preset_changes(s, e) {
        Ok(changes) => changes,
        Err(why) => {
            s.menu.note = Some((why, true));
            return;
        }
    };
    if asked != Some(e)
        && let Some(text) = changes.iter().find_map(|&(o, to)| warning(s, o, to))
    {
        s.menu.asking = Some(e);
        s.menu.note = Some((format!("{} preset: {text}", RT_PRESETS[e].0), true));
        return;
    }
    for &(o, to) in &changes {
        if let Some(m) = s.opts[o].mark(to) {
            s.menu.warned.push((o, m.short()));
        }
        change_as(s, o, to, Saved::Preset);
    }
    let saved = match save(&s.path, &s.file.text()) {
        Ok(()) => format!("written to {}", s.path.display()),
        Err(e) => format!("not written to {} ({e})", s.path.display()),
    };
    println!("settings       menu: ray tracing preset {}; {saved}", RT_PRESETS[e].0.to_ascii_lowercase());
    s.menu.edit = None;
    s.menu.note = Some((format!("Ray tracing preset {} applied.", RT_PRESETS[e].0), false));
}

fn index(pick: Pick) -> usize {
    pick.map_or(0, |i| i + 1)
}

fn pick(index: usize) -> Pick {
    index.checked_sub(1)
}

/// Whether the prompts are PlayStation's: the `button_prompts` option (or
/// `LARP_PROMPTS`) as the run took it, else (auto) the pad used last's, before any a PlayStation
/// pad connected now.
fn playstation(s: &State) -> bool {
    let chosen = s.opts.iter().find(|o| o.def.target == Target::Pad(larp_game::settings::PadPart::Prompts)).and_then(|o| {
        o.env.as_ref().map(|e| e.0.to_ascii_lowercase()).or_else(|| o.running.map(|i| o.def.choices[i].text.to_owned()))
    });
    match chosen.as_deref() {
        Some("playstation" | "ps" | "dualsense") => true,
        Some("xbox" | "keys" | "keycaps" | "keyboard" | "kb") => false,
        _ => larp_core::pad::pad_last_playstation().unwrap_or_else(crate::modules::gameinput::playstation_pad_present),
    }
}

/// The menu's share of a poll of the input: `held`, the actions held now, and the keyboard's
/// keys down (the Controls page's key capture). True if the title is to get no input from this
/// poll. (`_anything`, whether anything at all is pressed, no longer holds the title's input
/// after the menu closes: only the menu's own actions do, [`super::handback`].)
pub fn input(held: u32, _anything: bool, keys: &[u8]) -> bool {
    let mut guard = state();
    let Some(s) = guard.as_mut() else {
        return false;
    };
    let pressed = held & !s.menu.held;
    s.menu.held = held;
    // The Controls page listening for a key has every key (F10 and Esc cancel it).
    if s.menu.open && s.menu.controls.listening() {
        if s.menu.controls.capture(held, pressed, keys) {
            show(s);
        }
        return true;
    }
    if pressed & FIRST_PERSON != 0
        && let Some(o) = s.opts.iter().position(|o| o.def.target == Target::FirstPerson)
    {
        // Its choices are off, on.
        change(s, o, Some(usize::from(!crate::firstperson::on())), true);
        if s.menu.open {
            show(s);
        }
    }
    // LARP_OVERLAY=0: no menu is drawn, so none opens (an unseen one would take the input).
    if pressed & TOGGLE != 0 && overlay::enabled() {
        if s.menu.open {
            close(s);
        } else {
            s.menu.open = true;
            s.menu.hand_back.cancel();
            settle(s);
            s.menu.playstation = playstation(s);
            show(s);
        }
        return true;
    }
    if !s.menu.open {
        return closed_poll(s, held, Instant::now());
    }
    let now = Instant::now();
    let mut act = pressed;
    match s.menu.repeat {
        _ if pressed & DIRECTIONS != 0 => {
            let d = pressed & DIRECTIONS;
            s.menu.repeat = Some((d & d.wrapping_neg(), now + REPEAT_AFTER));
        }
        Some((d, _)) if held & d == 0 => s.menu.repeat = None,
        Some((d, at)) if now >= at => {
            act |= d;
            s.menu.repeat = Some((d, now + REPEAT_EVERY));
        }
        _ => {}
    }
    if act != 0 {
        act_on(s, act);
        if s.menu.open {
            show(s);
        }
    }
    true
}

/// A poll with the menu closed: true while the title is still to get nothing after the menu
/// closed, as long as one of the menu's own actions (`held`, F7's first person not one of them)
/// is held, at most [`super::handback::LONGEST`]. A key Windows reports held for good or a
/// stick resting off its centre no longer keeps the pad, keys and mouse look from the game.
fn closed_poll(s: &mut State, held: u32, now: Instant) -> bool {
    match s.menu.hand_back.poll(held & !FIRST_PERSON != 0, now) {
        Ok(swallow) => swallow,
        Err((why, after)) => {
            tracing::info!(?why, after_ms = after.as_millis() as u64, held = format_args!("{held:#x}"), "F10 menu: the input handed back to the game");
            false
        }
    }
}

fn close(s: &mut State) {
    s.menu.controls.cancel();
    s.menu.open = false;
    s.menu.edit = None;
    s.menu.repeat = None;
    s.menu.note = None;
    s.menu.hand_back.start(Instant::now());
    overlay::hide();
}

/// The number option `key` asks for as it stands: the environment's, else the file's, else the
/// title's own as the layer lets it run (`super::floor`; `None`: the default where the title's is
/// not known), for [`super::coherent::idle`].
fn asked(s: &State, key: &str) -> Option<f64> {
    let o = s.opts.iter().find(|o| o.def.key == key)?;
    if let Some((_, v)) = &o.env {
        return Some(*v);
    }
    let wanted = o.wanted.map(|i| o.def.choices[i].value);
    match o.title {
        Some(title) => super::floor(key, wanted, title).or(wanted).or(Some(title)),
        None => wanted,
    }
}

/// Why option `o` can do nothing as the other options stand ([`super::coherent::idle`]): its row is
/// dimmed and says why. A label only: the row's value can still be chosen, and is kept for when it
/// applies.
fn idle(s: &State, o: usize) -> Option<super::coherent::Idle> {
    if s.opts[o].refused {
        return Some(super::coherent::Idle {
            short: "not in this build",
            why: "The game holds a value here that is not one of this row's: left unchanged for this run. The value chosen is kept.",
        });
    }
    super::coherent::idle(s.opts[o].def.key, &|k| asked(s, k), s.hdr)
}

/// Whether option `o` is fixed by the environment (then not changed here).
fn fixed(s: &State, o: usize) -> Option<&'static str> {
    s.opts[o].def.env.filter(|_| s.opts[o].env.is_some())
}

fn act_on(s: &mut State, act: u32) {
    settle(s);
    let page = s.menu.page;
    if page == CONTROLS {
        s.menu.note = None;
        match s.menu.controls.act(act) {
            super::controls::After::Stay => {}
            super::controls::After::Close => close(s),
            super::controls::After::Turn(forward) => s.menu.page = turn(s, page, forward),
        }
        return;
    }
    let list = items(s, page);
    let at = s.menu.cursor[page].min(list.len().saturating_sub(1));
    let Some(&item) = list.get(at) else { return };
    s.menu.note = None;
    // A warning waits for this press: A applies, anything else lets it go; so does a reset's question.
    let asked = s.menu.asking.take();
    let confirm = s.menu.confirm.take();
    if item == Item::RtPreset {
        if act & (LEFT | RIGHT | CONFIRM | DEFAULT) != 0 || (s.menu.edit.is_some() && act & BACK != 0) {
            rt_preset(s, act, asked);
            return;
        }
        // Anything else lets the preview go and does what it does.
        s.menu.edit = None;
    }
    if let (Some(e), Item::Opt(o)) = (s.menu.edit, item) {
        let n = s.opts[o].def.choices.len() + 1;
        if act & LEFT != 0 {
            s.menu.edit = Some(step(s, o, e, n - 1));
            return;
        } else if act & RIGHT != 0 {
            s.menu.edit = Some(step(s, o, e, 1));
            return;
        } else if act & CONFIRM != 0 {
            // A value no console runs by default asks first (owner, 1.3): A again applies, B keeps the old one.
            let to = pick(e);
            if asked != Some(e)
                && let Some(text) = warning(s, o, to)
            {
                s.menu.asking = Some(e);
                s.menu.note = Some((text, true));
                return;
            }
            if let Some(m) = s.opts[o].mark(to) {
                s.menu.warned.push((o, m.short()));
            }
            s.menu.edit = None;
            change(s, o, to, true);
            return;
        } else if act & BACK != 0 {
            s.menu.edit = None;
            return;
        }
        // Anything else lets the choice go and does what it does.
        s.menu.edit = None;
    }
    if act & UP != 0 {
        s.menu.cursor[page] = (at + list.len() - 1) % list.len();
    } else if act & DOWN != 0 {
        s.menu.cursor[page] = (at + 1) % list.len();
    } else if act & PREV_PAGE != 0 {
        s.menu.page = turn(s, page, false);
    } else if act & NEXT_PAGE != 0 {
        s.menu.page = turn(s, page, true);
    } else if act & (LEFT | RIGHT | CONFIRM | DEFAULT) != 0 {
        match item {
            Item::Opt(o) => match fixed(s, o) {
                // Not in this build (the HDR tone mapper without its files, `coherent::TONE_MAPPER_LATER`):
                // nothing is chosen or written; the file's choice is kept for the version that has it.
                _ if s.opts[o].def.key == "hdr_tonemap" && !s.hdr.tone_mapper_available => {
                    s.menu.note = Some((larp_gpu::tonemap::NOT_AVAILABLE.to_owned(), false));
                }
                Some(var) => s.menu.note = Some((format!("Fixed by {var} in the environment: not changed here."), true)),
                None if act & DEFAULT != 0 => change(s, o, None, true),
                None => {
                    let n = s.opts[o].def.choices.len() + 1;
                    let e = index(s.opts[o].wanted);
                    s.menu.edit = Some(match act {
                        a if a & LEFT != 0 => step(s, o, e, n - 1),
                        a if a & RIGHT != 0 => step(s, o, e, 1),
                        _ => e,
                    });
                }
            },
            Item::OpenLog if act & CONFIRM != 0 => {
                let dir = log_folder(s);
                s.menu.note = Some(match std::process::Command::new("explorer.exe").arg(&dir).spawn() {
                    Ok(_) => (format!("Opened {} in Explorer.", dir.display()), false),
                    Err(e) => (format!("{} could not be opened ({e}).", dir.display()), true),
                });
            }
            Item::ClearWeather if act & CONFIRM != 0 => clear_weather(s),
            Item::ResetPage | Item::ResetAll if act & CONFIRM != 0 => reset(s, item, page, confirm, Instant::now()),
            Item::RtPreset | Item::OpenLog | Item::OwnedAddons | Item::Version | Item::ClearWeather | Item::Controls | Item::ResetPage | Item::ResetAll => {}
        }
    } else if act & BACK != 0 {
        close(s);
        return;
    }
    // The cursor's row stays in view, and on the last row the footnote too.
    let page = s.menu.page;
    let at = s.menu.cursor[page];
    s.menu.top[page] = in_view(s.menu.top[page], at);
}

/// The next place from `e` by `by` (1 right, the list's length less one left) in option `o`'s list
/// (0: default): every value of the list, in every run and on every card (one the card cannot run
/// has its mark, [`NOT_ON_CARD`]).
fn step(s: &State, o: usize, e: usize, by: usize) -> usize {
    (e + by) % (s.opts[o].def.choices.len() + 1)
}

/// Clear weather: Weather back to the game's (written to the file) unless the environment fixes
/// it; either way the weather held now goes back to the game's own cycle.
fn clear_weather(s: &mut State) {
    let fixed = match s.opts.iter().position(|o| o.def.target == Target::World(World::Weather)) {
        Some(w) if s.opts[w].env.is_none() => {
            change(s, w, None, true);
            None
        }
        Some(w) => s.opts[w].def.env,
        None => None,
    };
    crate::world::release();
    println!("settings       menu: clear_weather: the weather back to the game's own cycle");
    s.menu.note = Some((
        match fixed {
            None => "Weather given back to the game's own cycle.".to_owned(),
            Some(var) => format!("Weather given back to the game's own cycle ({var} sets it again at the next start)."),
        },
        false,
    ));
}

/// The options reset row `item` of page `page` puts back to default: those shown on the page, or
/// every option but the launch-only ones; never one a variable of the environment fixes. Only
/// those not at default already.
fn reset_targets(s: &State, item: Item, page: usize) -> Vec<usize> {
    let all: Vec<usize> = match item {
        Item::ResetPage => items(s, page).into_iter().filter_map(|i| if let Item::Opt(o) = i { Some(o) } else { None }).collect(),
        _ => (0..s.opts.len()).filter(|&o| !s.opts[o].def.at_launch()).collect(),
    };
    all.into_iter().filter(|&o| s.opts[o].env.is_none() && s.opts[o].wanted.is_some()).collect()
}

/// What reset row `item` of page `page` resets, in words.
fn reset_what(item: Item, page: usize) -> String {
    match item {
        Item::ResetPage => format!("the {} page", page_name(page)),
        _ => "every page".to_owned(),
    }
}

/// Reset this page or Reset all pages (`item`) pressed at `now`, `confirm` the reset row pressed
/// before: the first press asks, a second of the same row within [`CONFIRM_WITHIN`] puts the
/// options back to default ([`reset_targets`]), each taking effect as a change to default does,
/// and writes the file once.
fn reset(s: &mut State, item: Item, page: usize, confirm: Option<(Item, Instant)>, now: Instant) {
    let targets = reset_targets(s, item, page);
    let what = reset_what(item, page);
    if targets.is_empty() {
        s.menu.note = Some((format!("Every setting of {what} is at its default already."), false));
        return;
    }
    if !confirm.is_some_and(|(i, at)| i == item && now.saturating_duration_since(at) <= CONFIRM_WITHIN) {
        s.menu.confirm = Some((item, now));
        let a = if s.menu.playstation { "\u{2715}" } else { "A" };
        s.menu.note = Some((
            format!("Press {a} again within 3 seconds to put {} setting(s) of {what} back to default.", targets.len()),
            true,
        ));
        return;
    }
    let keys: Vec<&str> = targets.iter().map(|&o| s.opts[o].def.key).collect();
    let keys = keys.join(", ");
    for &o in &targets {
        change_as(s, o, None, Saved::Later);
    }
    let saved = match save(&s.path, &s.file.text()) {
        Ok(()) => format!("written to {}", s.path.display()),
        Err(e) => format!("not written to {} ({e})", s.path.display()),
    };
    println!("settings       menu: reset {what}: {} back to default ({keys}); {saved}", targets.len());
    s.menu.note = Some((format!("{} setting(s) of {what} back to default.", targets.len()), false));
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

/// The file's value of option `o` becomes `to`: written to the file at
/// once (unless not `write`, the settings script's), and given to the title at once or at the next start.
pub(super) fn change(s: &mut State, o: usize, to: Pick, write: bool) {
    change_as(s, o, to, if write { Saved::Now } else { Saved::Script });
}

/// When a change is written to the file.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Saved {
    /// At once.
    Now,
    /// Never (the settings script's).
    Script,
    /// Once, after a reset's last change ([`reset`]).
    Later,
    /// Once, after the ray tracing preset's last change ([`rt_preset`]).
    Preset,
}

/// [`change`], written to the file as `saved` says.
fn change_as(s: &mut State, o: usize, to: Pick, saved: Saved) {
    let opt = &mut s.opts[o];
    if opt.wanted == to {
        return;
    }
    let (was, def) = (opt.text(opt.wanted), opt.def);
    opt.wanted = to;
    let text = to.map_or("default", |i| def.choices[i].text);
    s.file.set(def.key, text, def.page);
    let saved = match saved {
        Saved::Script => "not written (LARP_SETTINGS_SCRIPT)".to_owned(),
        Saved::Later => "written with the reset".to_owned(),
        Saved::Preset => "written with the preset".to_owned(),
        Saved::Now => match save(&s.path, &s.file.text()) {
            Ok(()) => format!("written to {}", s.path.display()),
            Err(e) => format!("not written to {} ({e})", s.path.display()),
        },
    };
    let opt = &mut s.opts[o];
    let when = match opt.when(s.live, s.hdr) {
        w @ (When::Now | When::Reset) if !def.target.in_block() => {
            opt.running = to;
            super::ours(def.target, to.map(|i| def.choices[i].value));
            if w == When::Now { "at once, by the layer" } else { "at the title's frame reset, which the layer asks for" }
                .to_owned()
        }
        w @ (When::Now | When::Reset) => {
            opt.queued = Some(to);
            QUEUED.store(true, std::sync::atomic::Ordering::Release);
            if w == When::Now { "at once" } else { "at once, by the title's frame reset" }.to_owned()
        }
        When::Start(why) | When::Restart(why) => format!("at the next start ({why})"),
    };
    println!("settings       menu: {} {} -> {}, {when}; {saved}", def.key, was, opt.text(to));
    if !super::needs_renderer_restart(def.key, larp_core::NATIVE_OUTPUT.get().copied(), dilih_core::switch::on_once("LARP_RC8_STABILITY"))
        && matches!(def.target, Target::Upscaler | Target::UpscalerScale | Target::FrameGeneration | Target::FrameGenerator)
    {
        super::cohere(&mut s.opts, true);
    }
    super::fingerprint(&s.opts);
}

/// The question before value `to` of option `o` is applied from F10, if it asks one: for a value no
/// console runs by default (`Opt::mark`), once a setting a session, and again for another known issue
/// (Medium, High, Ultra of lamp shadows ask once; GI High, then Ultra's PR #248, twice). settings.ini
/// and the settings script never ask (the session's line names their values).
fn warning(s: &State, o: usize, to: Pick) -> Option<String> {
    let opt = &s.opts[o];
    // The value it has already: nothing changes, nothing to ask.
    let m = opt.mark(to).filter(|_| opt.env.is_none() && opt.wanted != to)?;
    let seen: Vec<&str> = s.menu.warned.iter().filter(|(w, _)| *w == o).map(|(_, short)| *short).collect();
    let again = seen.is_empty() || (matches!(m, larp_game::settings::Mark::Known(_)) && !seen.contains(&m.short()));
    again.then(|| m.warning(opt.def.label, &opt.text(to)))
}

/// The description's sentence for value `shown` of `opt` where no console runs it by default: the
/// value and its mark in words (a known issue by its number).
fn marked_about(opt: &super::Opt, shown: Pick) -> Option<String> {
    let m = opt.mark(shown).filter(|_| opt.env.is_none())?;
    Some(format!("{}: {}.", opt.text(shown), m.long()))
}

/// The menu as it stands, shown from the next present.
fn show(s: &State) {
    let page = s.menu.page;
    let ps = s.menu.playstation;
    if page == CONTROLS {
        let c = s.menu.controls.shown();
        let offered = pages(s);
        overlay::show_menu(View {
            version: header_version(&version(), larp_core::sense::dev()),
            pages: offered.iter().map(|&p| page_name(p).to_owned()).collect(),
            page: offered.iter().position(|&p| p == page).unwrap_or(0),
            title: c.title,
            hint: c.hint,
            rows: c.rows,
            footnote: String::new(),
            selected: c.selected,
            top: c.top,
            editing: c.editing,
            about_title: c.about_title,
            about: c.about,
            status: c.status,
            warn: c.warn,
            pad: if ps { Pad::PlayStation } else { Pad::Xbox },
        });
        return;
    }
    let list = items(s, page);
    let at = s.menu.cursor[page].min(list.len().saturating_sub(1));
    let rows = list
        .iter()
        .enumerate()
        .map(|(i, &item)| match item {
            Item::RtPreset => MenuRow {
                label: "Ray tracing preset".into(),
                tags: Vec::new(),
                value: s.menu.edit.filter(|_| i == at).or_else(|| rt_preset_now(s)).map_or("Custom", |p| RT_PRESETS[p].0).into(),
                arrows: true,
                idle: None,
            },
            Item::Opt(o) => {
                let opt = &s.opts[o];
                let mut tags = Vec::new();
                if matches!(opt.when(s.live, s.hdr), When::Start(_) | When::Restart(_)) {
                    tags.push(Tag::Restart);
                }
                if opt.def.page == Page::Untested {
                    tags.push(Tag::Untested);
                }
                if opt.env.is_some() {
                    tags.push(Tag::Env);
                }
                // A value no console runs by default has its mark beside it (`Opt::shown`).
                let shown = s.menu.edit.filter(|_| i == at).map_or(opt.wanted, pick);
                let value = match &opt.env {
                    Some((text, _)) => text.clone(),
                    // A value the card cannot run says so beside it; it is chosen and written all the same.
                    None if shown.is_some_and(|c| !super::coherent::offered(opt.def.key, opt.def.choices[c].value, card())) => {
                        format!("{} ({NOT_ON_CARD})", opt.shown(shown))
                    }
                    None => opt.shown(shown),
                };
                let idle = idle(s, o).map(|i| i.short.to_owned());
                MenuRow { label: opt.def.label.to_owned(), tags, arrows: opt.env.is_none(), value, idle }
            }
            Item::OpenLog => MenuRow {
                label: "Open the log folder".into(),
                tags: Vec::new(),
                value: if ps { "press \u{2715}" } else { "press A" }.into(),
                arrows: false,
                idle: None,
            },
            Item::OwnedAddons => {
                let asked = crate::modules::xstore::asked();
                let granted = asked.iter().filter(|(_, owned)| *owned).count();
                MenuRow { label: "Owned add-ons".into(), tags: Vec::new(), value: format!("{granted} of {} asked", asked.len()), arrows: false, idle: None }
            }
            Item::Version => MenuRow { label: "Version".into(), tags: Vec::new(), value: version(), arrows: false, idle: None },
            Item::ClearWeather => MenuRow {
                label: "Clear weather".into(),
                tags: Vec::new(),
                value: if ps { "press \u{2715}" } else { "press A" }.into(),
                arrows: false,
                idle: None,
            },
            Item::Controls => MenuRow { label: "Controls".into(), tags: Vec::new(), value: String::new(), arrows: false, idle: None },
            Item::ResetPage | Item::ResetAll => MenuRow {
                label: if item == Item::ResetPage { "Reset this page" } else { "Reset all pages" }.into(),
                tags: Vec::new(),
                value: match (ps, s.menu.confirm.is_some_and(|(i, _)| i == item)) {
                    (true, false) => "press \u{2715}",
                    (false, false) => "press A",
                    (true, true) => "press \u{2715} again",
                    (false, true) => "press A again",
                }
                .into(),
                arrows: false,
                idle: None,
            },
        })
        .collect();
    let (about_title, about, mut status, mut warn) = match list.get(at) {
        Some(Item::RtPreset) => (
            "Ray tracing preset".to_owned(),
            match s.menu.edit.or_else(|| rt_preset_now(s)) {
                Some(p) => rt_preset_about(p),
                None => "The launcher's Ray tracing presets, here. Custom: the five settings are a mix of your own; Left or Right shows a preset's.".to_owned(),
            },
            if s.menu.edit.is_some() { "A applies the five at once; B keeps them as they are." } else { "Sun and lamp shadows stay Low in every preset." }.to_owned(),
            false,
        ),
        Some(&Item::Opt(o)) => {
            let opt = &s.opts[o];
            let (status, warn) = match (&opt.env, opt.def.env) {
                _ if let Some(i) = idle(s, o) => (i.why.to_owned(), false),
                (Some((text, _)), Some(var)) => (format!("Fixed by {var}={text} in the environment; the file's value is not used."), false),
                _ if s.manager.is_none() && opt.def.target.in_block() => {
                    ("No hooks for this build: the title's settings are not changed.".to_owned(), true)
                }
                _ => {
                    let when = opt.when(s.live, s.hdr);
                    let running = if opt.wanted != opt.running && !matches!(when, When::Now | When::Reset) {
                        format!("This run: {}.", opt.text(opt.running))
                    } else {
                        super::ours_status(opt.def.target)
                    };
                    (format!("{} {running}", file::when(when)).trim_end().to_owned(), false)
                }
            };
            let about = match s.menu.edit {
                Some(_) => format!("{} Now: {}.", opt.def.about, opt.text(opt.wanted)),
                None => opt.def.about.to_owned(),
            };
            // The value shown, if no console runs it by default: its mark in words.
            let about = match marked_about(opt, s.menu.edit.map_or(opt.wanted, pick)) {
                Some(mark) => format!("{about} {mark}"),
                None => about,
            };
            (opt.def.label.to_owned(), about, status, warn)
        }
        Some(Item::OpenLog) => (
            "Open the log folder".to_owned(),
            format!("Opens {} in Explorer: one log a run, for bug reports.", log_folder(s).display()),
            String::new(),
            false,
        ),
        Some(Item::OwnedAddons) => (
            "Owned add-ons".to_owned(),
            owned_addons_about(&crate::modules::xstore::asked()),
            String::new(),
            false,
        ),
        Some(Item::Version) => (
            "Version".to_owned(),
            "larp-dilih: CNF's larp, DropItLikeItsHot's work and the community's fixes. GPL-3.0-or-later.".to_owned(),
            String::new(),
            false,
        ),
        Some(Item::Controls) => (String::new(), String::new(), String::new(), false),
        Some(&item @ (Item::ResetPage | Item::ResetAll)) => (
            if item == Item::ResetPage { "Reset this page" } else { "Reset all pages" }.to_owned(),
            format!(
                "Puts {} back to default: larp's own defaults, the console's where larp has none. A second press within 3 \
                 seconds does it; settings fixed by a LARP_ variable are left alone{}.",
                if item == Item::ResetPage { "every setting of this page" } else { "every setting of every page" },
                if item == Item::ResetPage { "" } else { ", and so are the Controls page's keys" }
            ),
            {
                let n = reset_targets(s, item, page).len();
                if n == 0 { format!("Every setting of {} is at its default already.", reset_what(item, page)) } else { format!("{n} setting(s) not at default.") }
            },
            false,
        ),
        Some(Item::ClearWeather) => (
            "Clear weather".to_owned(),
            "The weather goes back to the game's own cycle now, and Weather to the game's.".to_owned(),
            crate::world::status(crate::world::Line::Weather),
            false,
        ),
        None => (String::new(), String::new(), String::new(), false),
    };
    if let Some((note, w)) = &s.menu.note {
        (status, warn) = (note.clone(), *w);
    }
    let topic = TOPICS.get(page).copied();
    let offered = pages(s);
    overlay::show_menu(View {
        version: header_version(&version(), larp_core::sense::dev()),
        pages: offered.iter().map(|&p| page_name(p).to_owned()).collect(),
        page: offered.iter().position(|&p| p == page).unwrap_or(0),
        title: page_name(page).to_owned(),
        hint: match topic {
            None => format!("dilih-stable {}", version()),
            Some(t) => t.hint().to_owned(),
        },
        rows,
        footnote: String::new(),
        selected: at,
        top: s.menu.top[page].min(at),
        editing: s.menu.edit.is_some(),
        about_title,
        about,
        status,
        warn,
        pad: if ps { Pad::PlayStation } else { Pad::Xbox },
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// After F10 closes the menu, a key Windows reports held for good and a drifting stick (not
    /// the menu's actions) do not keep the title's input; the B that closed it does, until let
    /// go or for at most a second (nerr-kodachrome 6823f10).
    #[test]
    fn the_input_goes_back_once_the_menus_own_actions_are_let_go() {
        let mut s = state_with(&[]);
        s.menu.open = true;
        close(&mut s);
        let t = Instant::now();
        // A stuck key and a stick off its rest give no menu action: the next poll is the game's.
        assert!(!closed_poll(&mut s, 0, t), "a stuck key or a drifting stick holds nothing");
        assert!(!s.menu.hand_back.active());
        assert!(!closed_poll(&mut s, 0, t + Duration::from_millis(16)));

        // Closed with B, still held: held back until let go.
        s.menu.open = true;
        close(&mut s);
        let t = Instant::now();
        assert!(closed_poll(&mut s, BACK, t + Duration::from_millis(10)));
        assert!(closed_poll(&mut s, BACK | TOGGLE, t + Duration::from_millis(500)));
        assert!(!closed_poll(&mut s, 0, t + Duration::from_millis(520)));

        // Held for good: handed back after a second anyway.
        s.menu.open = true;
        close(&mut s);
        let t = Instant::now();
        assert!(closed_poll(&mut s, BACK, t + Duration::from_millis(900)));
        assert!(!closed_poll(&mut s, BACK, t + Duration::from_secs(2)));
        assert!(!closed_poll(&mut s, BACK, t + Duration::from_secs(3)), "once handed back it stays the game's");

        // F7's first person is not the menu's: it holds nothing.
        s.menu.open = true;
        close(&mut s);
        assert!(!closed_poll(&mut s, FIRST_PERSON, Instant::now()));
    }

    #[test]
    fn the_cursor_stays_in_view() {
        assert_eq!(in_view(0, 0), 0);
        assert_eq!(in_view(0, VISIBLE_ROWS - 1), 0);
        assert_eq!(in_view(0, VISIBLE_ROWS), 1);
        assert_eq!(in_view(5, 2), 2);
        assert_eq!(in_view(3, 20), 21 - VISIBLE_ROWS);
    }

    #[test]
    fn every_option_of_the_file_is_on_exactly_one_page() {
        use larp_game::settings::SETTINGS;
        let menu: Vec<&str> = SETTINGS.iter().filter(|s| !s.at_launch()).map(|s| s.key).collect();
        let mut on_pages = Vec::new();
        for t in TOPICS {
            on_pages.extend(SETTINGS.iter().filter(|s| !s.at_launch() && s.topic() == t).map(|s| s.key));
        }
        on_pages.sort_unstable();
        let mut want = menu.clone();
        want.sort_unstable();
        assert_eq!(on_pages, want);
        assert_eq!(PAGES, 11);
        assert_eq!(page_name(CONTROLS), "Controls");
        assert_eq!(page_name(PAGES - 1), "About");
    }

    /// The menu's state over the table's options (as `load` makes them), at their defaults but for `wanted`.
    #[test]
    fn a_refused_field_shows_why_and_keeps_its_value() {
        let mut s = state_with(&[("ambient_lighting_quality", "high")]);
        let o = s.opts.iter().position(|o| o.def.key == "ambient_lighting_quality").unwrap();
        assert!(idle(&s, o).is_none());
        assert!(!s.opts[o].accepts(9.0));
        let why = idle(&s, o).expect("a reason beside the row");
        assert_eq!(why.short, "not in this build");
        assert_eq!(s.opts[o].wanted, Some(2), "the chosen value stays in the file");
    }

    /// F10's presets are the launcher's Ray tracing row's, value for value.
    #[test]
    fn the_rt_presets_are_the_launchers() {
        let cs = include_str!("../../../../launcher/Launcher.cs");
        let row = &cs[cs.find("\"raytracing\", \"Ray tracing\"").expect("the launcher's Ray tracing row")..];
        let quoted = |text: &str| text.split('"').skip(1).step_by(2).map(str::to_owned).collect::<Vec<_>>();
        let inis = &row[row.find("Inis = new string[] {").unwrap()..];
        assert_eq!(quoted(&inis[..inis.find('}').unwrap()]), RT_MEMBERS);
        let presets = &row[row.find("Presets = new string[][] {").unwrap()..];
        let presets = &presets[..presets.find("null }").unwrap()];
        let launcher: Vec<Vec<String>> = presets
            .split("new string[] {")
            .skip(1)
            .map(|p| quoted(&p[..p.find('}').unwrap()]))
            .collect();
        assert_eq!(launcher, RT_PRESETS.iter().map(|(_, v)| v.to_vec()).collect::<Vec<_>>());
        let names = &row[row.find("new string[] { \"Auto\"").unwrap()..];
        assert_eq!(&quoted(&names[..names.find('}').unwrap()])[..5], RT_PRESETS.map(|(n, _)| n));
    }

    #[test]
    fn the_rt_preset_shows_auto_or_custom() {
        let s = state_with(&[]);
        assert_eq!(rt_preset_now(&s), Some(0));
        let s = state_with(&[("rt_directional_shadows", "low"), ("rt_local_shadows", "low"), ("bvh_quality", "high"), ("rt_dynamic_shadows", "on"), ("rt_lod_light_shadows", "on")]);
        assert_eq!(rt_preset_now(&s), Some(2));
        let s = state_with(&[("bvh_quality", "high")]);
        assert_eq!(rt_preset_now(&s), None, "a mix: Custom");
        let page = TOPICS.iter().position(|&t| t == larp_game::settings::Topic::RayTracing).unwrap();
        assert_eq!(items(&s, page)[0], Item::RtPreset);
        assert!(!items(&s, TOPICS.iter().position(|&t| t == larp_game::settings::Topic::Detail).unwrap()).contains(&Item::RtPreset));
    }

    #[test]
    fn the_rt_preset_previews_then_applies_its_five_settings_alone() {
        larp_core::sense::dev_for_this_thread(Some(false));
        let mut s = state_writing(&[("global_illumination_quality", "high"), ("shadow_soft_shadows", "medium")], "rt-preset");
        let page = TOPICS.iter().position(|&t| t == larp_game::settings::Topic::RayTracing).unwrap();
        s.menu.page = page;
        s.menu.cursor[page] = 0;
        // Right twice: Ultra, then High, shown only.
        act_on(&mut s, RIGHT);
        act_on(&mut s, RIGHT);
        assert_eq!(s.menu.edit, Some(2));
        assert!(s.opts.iter().all(|o| o.queued.is_none()));
        // B lets it go; nothing changed or written.
        act_on(&mut s, BACK);
        assert_eq!(s.menu.edit, None);
        assert!(!s.path.exists());
        assert_eq!(rt_preset_now(&s), Some(0));
        // High: structures High is Series X's own, distant lights On is not a console's: asks first.
        act_on(&mut s, RIGHT);
        act_on(&mut s, RIGHT);
        act_on(&mut s, CONFIRM);
        assert_eq!(s.menu.asking, Some(2));
        assert!(!s.path.exists());
        act_on(&mut s, CONFIRM);
        assert_eq!(rt_preset_now(&s), Some(2));
        let text = gone(&s);
        for line in ["bvh_quality = high", "rt_directional_shadows = low", "rt_local_shadows = low", "rt_dynamic_shadows = on", "rt_lod_light_shadows = on"] {
            assert!(text.contains(line), "{line} in {text}");
        }
        assert_eq!(asked(&s, "global_illumination_quality"), Some(2.0), "GI left as it was");
        assert_eq!(asked(&s, "shadow_soft_shadows"), Some(1.0), "soft shadows left as they were");
        // Back to Auto with Y (Default) then A: every one default again.
        act_on(&mut s, DEFAULT);
        act_on(&mut s, CONFIRM);
        assert_eq!(rt_preset_now(&s), Some(0));
        let _ = gone(&s);
        larp_core::sense::dev_for_this_thread(None);
    }

    #[test]
    fn a_member_fixed_by_the_environment_stops_the_whole_preset() {
        let mut s = state_with(&[]);
        let bvh = s.opts.iter().position(|o| o.def.key == "bvh_quality").unwrap();
        s.opts[bvh].env = Some(("high".into(), 2.0));
        assert!(rt_preset_changes(&s, 1).is_err());
        let page = TOPICS.iter().position(|&t| t == larp_game::settings::Topic::RayTracing).unwrap();
        s.menu.page = page;
        s.menu.cursor[page] = 0;
        act_on(&mut s, RIGHT);
        act_on(&mut s, CONFIRM);
        assert!(s.menu.note.as_ref().is_some_and(|(n, warn)| *warn && n.contains("fixed by")));
        assert!(s.opts.iter().all(|o| o.wanted.is_none() && o.queued.is_none()));
    }

    fn state_with(wanted: &[(&str, &str)]) -> State {
        state_of(wanted, |def| def)
    }

    /// The number of the next [`state_of`]'s file.
    static NEXT_FILE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

    /// [`state_with`] over the table's options as `of` makes them.
    fn state_of(wanted: &[(&str, &str)], of: impl Fn(&'static larp_game::settings::Setting) -> &'static larp_game::settings::Setting) -> State {
        let opts = larp_game::settings::SETTINGS
            .iter()
            .map(of)
            .map(|def| {
                let pick = wanted.iter().find(|(k, _)| *k == def.key).map(|(_, text)| def.choices.iter().position(|c| c.text == *text).unwrap());
                super::super::Opt { def, wanted: pick, running: pick, queued: None, title: None, env: None, refused: false }
            })
            .collect();
        State {
            // One file a state, this process's own: the reset tests write theirs, and a file left by an
            // earlier run (or another test) made "the file was not written" fail.
            path: std::env::temp_dir().join(format!(
                "larp-f10-rows-test-never-written-{}-{}.ini",
                std::process::id(),
                NEXT_FILE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            )),
            file: file::File::parse(""),
            opts,
            menu: Menu::default(),
            manager: None,
            live: true,
            applied: true,
            hdr: super::super::coherent::Hdr { on: true, tone_mapping: true, tone_mapper_available: true },
        }
    }

    /// The cursor on option `key`'s row of its page.
    fn on_row(s: &mut State, key: &str) -> usize {
        let o = s.opts.iter().position(|o| o.def.key == key).unwrap();
        let page = TOPICS.iter().position(|&t| t == s.opts[o].def.topic()).unwrap();
        s.menu.page = page;
        s.menu.cursor[page] = items(s, page).iter().position(|&i| i == Item::Opt(o)).unwrap();
        o
    }

    #[test]
    fn a_dimmed_row_can_still_be_chosen_and_its_value_is_written() {
        // Motion blur limit with motion blur off does nothing now: the row says so, and takes a value all
        // the same (before the rework it took none).
        let mut s = state_writing(&[("motion_blur", "off"), ("motion_blur_limit", "8")], "idle-row");
        let limit = on_row(&mut s, "motion_blur_limit");
        assert_eq!(idle(&s, limit).map(|i| i.short), Some("needs motion blur"));
        let twelve = s.opts[limit].def.choices.iter().position(|c| c.text == "12");
        act_on(&mut s, RIGHT);
        assert_eq!(s.menu.edit, twelve.map(|i| i + 1), "a value is being chosen");
        act_on(&mut s, CONFIRM);
        assert_eq!((s.menu.edit, s.opts[limit].wanted, s.opts[limit].queued), (None, twelve, Some(twelve)));
        assert_eq!(idle(&s, limit).map(|i| i.short), Some("needs motion blur"), "still said");
        // Y puts it back to default; left from default is the last value.
        act_on(&mut s, DEFAULT);
        assert_eq!(s.opts[limit].wanted, None);
        act_on(&mut s, LEFT);
        act_on(&mut s, CONFIRM);
        assert_eq!(s.opts[limit].text(s.opts[limit].wanted), "32");
        assert!(gone(&s).contains("motion_blur_limit = 32"), "written");
    }

    #[test]
    fn the_rows_a_rule_greys_out_follow_the_file() {
        let s = state_with(&[("hdr_tonemap", "renodrt"), ("frame_generation", "2x"), ("weather", "sunny")]);
        let row = |key: &str| idle(&s, s.opts.iter().position(|o| o.def.key == key).unwrap()).map(|i| i.short);
        assert_eq!(row("upscaler_mode"), None, "the default upscaler is DLSS or FSR");
        assert_eq!(row("scaling_mode"), Some("only with upscaler off"));
        assert_eq!(row("frame_generator"), None);
        assert_eq!(row("hdr_peak_nits"), None);
        assert_eq!(row("season"), None);
        assert_eq!(row("first_person_fov"), Some("needs first person"));
        let s = state_with(&[]);
        let row = |key: &str| idle(&s, s.opts.iter().position(|o| o.def.key == key).unwrap()).map(|i| i.short);
        assert_eq!(row("frame_generator"), Some("needs frame generation"));
        assert_eq!(row("hdr_vignette"), Some("needs a tone mapper"));
        assert_eq!(row("weather_hold"), Some("needs a weather"));
        assert_eq!(row("upscaler"), None);
        // The frame-rate cap: only with frame_pacing = cap (off, the default, and smooth have none).
        assert_eq!(row("frame_rate"), Some("only with pacing = cap"));
        let s = state_with(&[("frame_pacing", "cap"), ("frame_rate", "30")]);
        assert_eq!(row_idle(&s, "frame_rate"), None);
        let s = state_with(&[("frame_pacing", "smooth"), ("frame_rate", "30")]);
        assert_eq!(row_idle(&s, "frame_rate"), Some("only with pacing = cap"));
        let s = state_with(&[("frame_pacing", "off"), ("frame_rate", "30")]);
        assert_eq!(row_idle(&s, "frame_rate"), Some("only with pacing = cap"));
    }

    /// The short idle label of option `key`'s row.
    fn row_idle(s: &State, key: &str) -> Option<&'static str> {
        idle(s, s.opts.iter().position(|o| o.def.key == key).unwrap()).map(|i| i.short)
    }

    #[test]
    fn rc8_gi_menu_writes_the_choice_and_only_queues_a_live_reset_without_protection() {
        let key = "global_illumination_quality";
        let mut s = state_writing(&[(key, "medium")], "gi-restart");
        s.live = true;
        let row = on_row(&mut s, key);
        let before = s.opts[row].running;
        let ultra = s.opts[row].def.choices.iter().position(|c| c.text == "ultra");
        change_as(&mut s, row, ultra, Saved::Now);
        assert!(gone(&s).contains("global_illumination_quality = ultra"));
        assert_eq!(s.opts[row].running, before);
        let restarting = dilih_core::switch::on_once("LARP_RC8_STABILITY");
        assert_eq!(s.opts[row].queued, (!restarting).then_some(ultra));
    }

    #[test]
    fn a_tone_mapper_turned_on_in_a_run_without_its_shaders_waits_for_the_next_start() {
        use super::super::coherent::Hdr;
        let mut s = state_writing(&[("hdr_tonemap", "off"), ("hdr_contrast", "1.1")], "tonemap-restart");
        s.hdr = Hdr { on: true, tone_mapping: false, tone_mapper_available: true };
        let t = on_row(&mut s, "hdr_tonemap");
        assert_eq!(s.opts[t].when(s.live, s.hdr), When::Restart("its shaders are read once, at start"));
        assert_eq!(row_idle(&s, "hdr_tonemap"), None, "it can be chosen");
        assert_eq!(row_idle(&s, "hdr_contrast"), Some("needs a tone mapper"));
        // Off -> RenoDRT: written for the next start; this run keeps off, nothing given to the layer.
        let renodrt = s.opts[t].def.choices.iter().position(|c| c.text == "renodrt");
        change(&mut s, t, renodrt, true);
        assert_eq!((s.opts[t].wanted, s.opts[t].running, s.opts[t].queued), (renodrt, Some(0), None));
        assert!(gone(&s).contains("hdr_tonemap = renodrt"), "the next start reads it");
        // Its rows say so instead of looking as if they worked.
        for key in ["hdr_peak_nits", "hdr_contrast", "hdr_vignette"] {
            assert_eq!(row_idle(&s, key), Some("restart to apply"), "{key}");
        }
        // A row that waits can be set for then.
        let c = on_row(&mut s, "hdr_contrast");
        act_on(&mut s, RIGHT);
        assert!(s.menu.edit.is_some(), "a value can be chosen on a row that waits");
        act_on(&mut s, BACK);
        assert_eq!(s.opts[c].text(s.opts[c].wanted), "1.1", "cancelled: kept");
        // Back to off: a tone mapper first again.
        change(&mut s, t, Some(0), false);
        assert_eq!(row_idle(&s, "hdr_contrast"), Some("needs a tone mapper"));
    }

    /// A build without the tone mapping's files (a package): the tone mapper's row and its rows say it
    /// comes back in a later version, with HDR on or off, and no value is chosen or written.
    #[test]
    fn without_its_files_the_tone_mapper_is_not_available() {
        use super::super::coherent::Hdr;
        for on in [true, false] {
            let mut s = state_writing(&[("hdr_tonemap", "aces"), ("hdr_contrast", "1.1")], &format!("tonemap-later-{on}"));
            s.hdr = Hdr { on, tone_mapping: false, tone_mapper_available: false };
            for key in ["hdr_tonemap", "hdr_peak_nits", "hdr_contrast", "hdr_vignette"] {
                assert_eq!(row_idle(&s, key), Some("coming back in a later version"), "{key} {on}");
            }
            let t = on_row(&mut s, "hdr_tonemap");
            let was = s.opts[t].wanted;
            act_on(&mut s, RIGHT);
            assert_eq!(s.menu.edit, None, "no value is chosen: {on}");
            let note = &s.menu.note.as_ref().expect("says why").0;
            assert!(note.starts_with("Not available in this version") && note.contains("later version"), "{note}");
            assert_eq!(s.opts[t].wanted, was, "the file's choice is kept for the version that has it");
            assert!(!gone(&s).contains("hdr_tonemap"), "nothing written");
        }
    }

    #[test]
    fn with_the_tone_mappings_shaders_read_a_tone_mapper_changes_at_once() {
        use super::super::coherent::Hdr;
        let mut s = state_with(&[("hdr_tonemap", "renodrt")]);
        s.hdr = Hdr { on: true, tone_mapping: true, tone_mapper_available: true };
        let t = on_row(&mut s, "hdr_tonemap");
        assert_eq!(s.opts[t].when(s.live, s.hdr), When::Now);
        assert_eq!(row_idle(&s, "hdr_saturation"), None);
        // RenoDRT -> ACES -> off -> the game's curve, each given to the layer at once (no restart).
        for (text, rows) in [("aces", None), ("off", Some("needs a tone mapper")), ("game", None)] {
            let to = s.opts[t].def.choices.iter().position(|c| c.text == text);
            change(&mut s, t, to, false);
            assert_eq!((s.opts[t].wanted, s.opts[t].running), (to, to), "{text}");
            assert_eq!(row_idle(&s, "hdr_saturation"), rows, "{text}");
        }
    }

    #[test]
    fn with_hdr_off_the_tone_mapper_is_chosen_for_a_start_with_hdr_and_its_rows_need_hdr_on() {
        use super::super::coherent::Hdr;
        for (from, to) in [("off", "aces"), ("aces", "renodrt")] {
            let mut s = state_writing(&[("hdr_tonemap", from)], &format!("tonemap-hdr-off-{from}"));
            s.hdr = Hdr { on: false, tone_mapping: false, tone_mapper_available: true };
            for key in ["hdr_peak_nits", "hdr_black_floor", "hdr_vignette"] {
                assert_eq!(row_idle(&s, key), Some("needs HDR on"), "{key} {from}");
            }
            // The tone mapper itself stays editable (owner, 1.3): marked RESTART, its choice written.
            assert_eq!(row_idle(&s, "hdr_tonemap"), None, "{from}");
            let t = on_row(&mut s, "hdr_tonemap");
            assert_eq!(s.opts[t].when(s.live, s.hdr), When::Restart("it needs HDR on, and its shaders are read once, at start"));
            let was = s.opts[t].wanted;
            act_on(&mut s, RIGHT);
            assert!(s.menu.edit.is_some(), "a value can be chosen: {from}");
            let to = s.opts[t].def.choices.iter().position(|c| c.text == to);
            change(&mut s, t, to, true);
            assert_eq!((s.opts[t].wanted, s.opts[t].running, s.opts[t].queued), (to, was, None), "{from}");
            let text = gone(&s);
            assert!(text.contains(&format!("hdr_tonemap = {}", s.opts[t].text(to))), "{text}");
            // Its rows still wait for HDR.
            assert_eq!(row_idle(&s, "hdr_contrast"), Some("needs HDR on"));
        }
    }

    /// What RIGHT steps through on option `key`'s row from `from`, in a developer's run (`dev`) or not,
    /// each value as F10 shows it (with its mark).
    fn steps(dev: bool, key: &str, from: &str) -> Vec<String> {
        larp_core::sense::dev_for_this_thread(Some(dev));
        let mut s = state_with(&[(key, from)]);
        let o = on_row(&mut s, key);
        let n = s.opts[o].def.choices.len() + 1;
        let stepped = (0..n)
            .map(|_| {
                act_on(&mut s, RIGHT);
                s.opts[o].shown(s.menu.edit.and_then(pick))
            })
            .collect();
        larp_core::sense::dev_for_this_thread(None);
        stepped
    }

    #[test]
    fn f10_offers_every_value_with_the_non_console_ones_marked() {
        for dev in [false, true] {
            assert_eq!(steps(dev, "shadow_soft_shadows", "high"), ["ultra (non-console)", "title", "low", "medium (non-console)", "high"]);
            assert_eq!(
                steps(dev, "global_illumination_quality", "medium"),
                ["high (non-console)", "ultra (known issue)", "title", "low (non-console)", "medium"]
            );
            assert_eq!(steps(dev, "rt_dynamic_shadows", "on"), ["title", "off (non-console)", "on"]);
            assert_eq!(steps(dev, "rt_lod_light_shadows", "off"), ["on (non-console)", "title", "off"]);
            // The structures (a player's whole list since 1.4): Series S's Low and Series X's High tagged by
            // console (their defaults differ).
            assert_eq!(
                steps(dev, "bvh_quality", "low"),
                ["medium (non-console)", "high (Series X)", "ultra (non-console)", "ultra+ (non-console)", "title", "low (Series S)"]
            );
            // Sun and lamp shadows: every level in every run (Low alone in a player's from 1.3.1 until the rework).
            assert_eq!(steps(dev, "rt_local_shadows", "low"), ["medium (known issue)", "high (known issue)", "ultra (known issue)", "title", "low"]);
            assert_eq!(steps(dev, "rt_directional_shadows", "low"), ["medium (known issue)", "high (known issue)", "ultra (known issue)", "title", "low"]);
        }
    }

    #[test]
    fn f10_steps_through_every_value_of_every_row_and_sets_it() {
        // Every row of every settings page, each of its values: stepped to, set (a marked one after its
        // question), written to the file, and read back as that value. Nothing is skipped or snapped back.
        for dev in [false, true] {
            larp_core::sense::dev_for_this_thread(Some(dev));
            let mut s = state_writing(&[], &format!("every-value-{dev}"));
            let keys: Vec<&str> = s.opts.iter().filter(|o| !o.def.at_launch()).map(|o| o.def.key).collect();
            assert_eq!(shown_keys(&s).len(), keys.len(), "every row is shown");
            for key in keys {
                let o = on_row(&mut s, key);
                let def = s.opts[o].def;
                // RIGHT from default goes through the whole list in order, then default again; LEFT the other way.
                let n = def.choices.len() + 1;
                let right: Vec<usize> = (0..n).scan(0, |at, _| { *at = step(&s, o, *at, 1); Some(*at) }).collect();
                assert_eq!(right, (1..n).chain([0]).collect::<Vec<_>>(), "{key}");
                let left: Vec<usize> = (0..n).scan(0, |at, _| { *at = step(&s, o, *at, n - 1); Some(*at) }).collect();
                assert_eq!(left, (0..n).rev().collect::<Vec<_>>(), "{key}");
                // A field of the title's is set through the menu itself (the change waits for the title's
                // update; one of the layer's own would reach the layer's state, which other tests share).
                if !def.target.in_block() {
                    continue;
                }
                for (i, c) in def.choices.iter().enumerate() {
                    act_on(&mut s, RIGHT);
                    assert_eq!(s.menu.edit, Some(i + 1), "{key}: {} is next", c.text);
                    act_on(&mut s, CONFIRM);
                    if s.menu.asking.is_some() {
                        act_on(&mut s, CONFIRM);
                    }
                    assert_eq!((s.menu.edit, s.opts[o].wanted), (None, Some(i)), "{key} = {}", c.text);
                    let text = s.file.text();
                    let again = file::File::parse(&text);
                    let read = again.entries().filter(|e| e.key == key).last().map(|e| e.value.to_owned());
                    assert_eq!(read.as_deref(), Some(c.text), "{key}");
                    assert_eq!(super::super::parse(def, c.text), Some(Some(i)), "{key} = {}", c.text);
                }
            }
            let _ = gone(&s);
            larp_core::sense::dev_for_this_thread(None);
        }
    }

    #[test]
    fn a_value_the_card_cannot_run_is_still_offered() {
        // Whatever the card: DLSS, Ray Reconstruction, the DLSS generators, Reflex and the RTX 40 row are
        // stepped through like any value (`super::super::coherent::offered` only marks them).
        let s = state_with(&[]);
        for (key, texts) in [
            ("upscaler", &["off", "dlss", "fsr", "dlss-rr", "dittosr"][..]),
            ("frame_generator", &["dlss", "fsr", "mvfg", "ditto", "skodar"][..]),
            ("reflex", &["off", "on", "boost"][..]),
            ("dlss_mfg_unlock", &["off", "on"][..]),
        ] {
            let o = s.opts.iter().position(|o| o.def.key == key).unwrap();
            let n = texts.len() + 1;
            let mut at = 0;
            let mut seen = Vec::new();
            for _ in 0..texts.len() {
                at = step(&s, o, at, 1);
                seen.push(s.opts[o].def.choices[at - 1].text);
            }
            assert_eq!(seen, texts, "{key}");
            assert_eq!(step(&s, o, at, 1), 0, "{key}: then default");
            assert_eq!(step(&s, o, 0, n - 1), texts.len(), "{key}: left from default is the last");
        }
    }

    /// [`state_with`] writing its file to a path of its own (`name`), removed by [`gone`].
    fn state_writing(wanted: &[(&str, &str)], name: &str) -> State {
        let mut s = state_with(wanted);
        s.path = std::env::temp_dir().join(format!("larp-console-mark-{name}-{}.ini", std::process::id()));
        s
    }

    /// The file `s` wrote, removed.
    fn gone(s: &State) -> String {
        let text = std::fs::read_to_string(&s.path).unwrap_or_default();
        let _ = std::fs::remove_file(&s.path);
        text
    }

    #[test]
    fn a_marked_value_asks_first_and_a_applies_it() {
        // A player's run: the lamp shadows take every level (held at Low from 1.3.1 until the rework).
        larp_core::sense::dev_for_this_thread(Some(false));
        let mut s = state_writing(&[("rt_local_shadows", "low")], "asks");
        let o = on_row(&mut s, "rt_local_shadows");
        act_on(&mut s, RIGHT);
        assert_eq!(s.opts[o].shown(s.menu.edit.and_then(pick)), "medium (known issue)");
        assert_eq!(marked_about(&s.opts[o], s.menu.edit.and_then(pick)).as_deref(), Some("medium: known issue #244: black 16 x 16 blocks in lamp shadows."));
        // A: the warning, nothing applied yet; the choice stays open (A sets, B cancels).
        act_on(&mut s, CONFIRM);
        let (text, warns) = s.menu.note.clone().expect("a warning");
        assert_eq!(text, "Ray-traced local shadows medium: known issue, black 16 x 16 blocks in lamp shadows. Not a console default. Apply anyway?");
        assert!(warns);
        assert_eq!((s.menu.edit, s.opts[o].wanted, s.opts[o].queued), (Some(2), Some(0), None));
        // A again: applied.
        act_on(&mut s, CONFIRM);
        assert_eq!((s.menu.edit, s.opts[o].wanted, s.menu.note.is_none()), (None, Some(1), true));
        // Once a setting a session: High (the same #244) applies at once.
        act_on(&mut s, RIGHT);
        assert_eq!(s.opts[o].shown(s.menu.edit.and_then(pick)), "high (known issue)");
        act_on(&mut s, CONFIRM);
        assert_eq!((s.menu.edit, s.opts[o].wanted, s.menu.note.is_none()), (None, Some(2), true));
        assert!(gone(&s).contains("rt_local_shadows = high"));
        larp_core::sense::dev_for_this_thread(None);
    }

    #[test]
    fn cancel_keeps_the_old_value_and_an_unmarked_value_asks_nothing() {
        larp_core::sense::dev_for_this_thread(Some(false));
        let mut s = state_writing(&[("rt_local_shadows", "low")], "cancel");
        let o = on_row(&mut s, "rt_local_shadows");
        act_on(&mut s, RIGHT);
        act_on(&mut s, CONFIRM);
        assert!(s.menu.note.as_ref().is_some_and(|n| n.1), "asked");
        act_on(&mut s, BACK);
        assert_eq!((s.menu.edit, s.opts[o].wanted, s.menu.asking), (None, Some(0), None), "cancelled: Low kept");
        assert!(!s.path.exists(), "nothing written");
        // Cancelled, so asked again; stepping on lets the question go.
        act_on(&mut s, RIGHT);
        act_on(&mut s, CONFIRM);
        assert!(s.menu.asking.is_some());
        act_on(&mut s, RIGHT);
        assert_eq!(s.menu.asking, None);
        // A console's (or larp's) default applies at once: soft shadows Low (larp's), High (the consoles').
        let mut s = state_writing(&[("shadow_soft_shadows", "medium")], "unmarked");
        let soft = on_row(&mut s, "shadow_soft_shadows");
        act_on(&mut s, LEFT);
        assert_eq!(s.opts[soft].shown(s.menu.edit.and_then(pick)), "low");
        act_on(&mut s, CONFIRM);
        assert_eq!((s.menu.edit, s.opts[soft].wanted, s.menu.note.is_none()), (None, Some(0), true));
        act_on(&mut s, RIGHT);
        act_on(&mut s, RIGHT);
        assert_eq!(s.opts[soft].shown(s.menu.edit.and_then(pick)), "high");
        act_on(&mut s, CONFIRM);
        assert_eq!((s.opts[soft].wanted, s.menu.note.is_none()), (Some(2), true));
        let _ = gone(&s);
        // Default (Y) never asks.
        let mut s = state_writing(&[("bvh_quality", "ultra+")], "default");
        let bvh = on_row(&mut s, "bvh_quality");
        act_on(&mut s, DEFAULT);
        assert_eq!((s.opts[bvh].wanted, s.menu.note.is_none()), (None, true));
        let _ = gone(&s);
        larp_core::sense::dev_for_this_thread(None);
    }

    #[test]
    fn another_known_issue_asks_again() {
        larp_core::sense::dev_for_this_thread(Some(false));
        let mut s = state_writing(&[("global_illumination_quality", "medium")], "again");
        let gi = on_row(&mut s, "global_illumination_quality");
        // High: not a console default, asked.
        act_on(&mut s, RIGHT);
        act_on(&mut s, CONFIRM);
        assert_eq!(s.menu.note.as_ref().map(|n| n.0.as_str()), Some("Global illumination quality high: not a console default. Apply anyway?"));
        act_on(&mut s, CONFIRM);
        assert_eq!(s.opts[gi].wanted, Some(2));
        // Ultra: PR #248, asked again.
        act_on(&mut s, RIGHT);
        act_on(&mut s, CONFIRM);
        assert_eq!(
            s.menu.note.as_ref().map(|n| n.0.as_str()),
            Some("Global illumination quality ultra: known issue, an 8 x 8 grid on cars and glass. Not a console default. Apply anyway?")
        );
        act_on(&mut s, CONFIRM);
        assert_eq!(s.opts[gi].wanted, Some(3));
        // Low (not a console default either): no new known issue, asked no more.
        act_on(&mut s, RIGHT);
        act_on(&mut s, RIGHT);
        act_on(&mut s, CONFIRM);
        assert_eq!((s.opts[gi].wanted, s.menu.note.is_none()), (Some(0), true));
        let _ = gone(&s);
        // The marked values of the other settings' rows read in words too.
        assert_eq!(marked_about(&s.opts[gi], Some(3)).as_deref(), Some("ultra: known issue PR #248: an 8 x 8 grid on cars and glass."));
        assert_eq!(marked_about(&s.opts[gi], Some(2)).as_deref(), Some("high: non-console: neither Series S's nor Series X's default."));
        assert_eq!(marked_about(&s.opts[gi], Some(1)), None);
        larp_core::sense::dev_for_this_thread(None);
    }

    /// The options F10 shows over every page, by key.
    fn shown_keys(s: &State) -> Vec<&'static str> {
        (0..PAGES).flat_map(|p| items(s, p)).filter_map(|i| if let Item::Opt(o) = i { Some(s.opts[o].def.key) } else { None }).collect()
    }

    /// [`state_with`] with the upscaler fixed off by `LARP_UPSCALER`, as a launch variable would.
    fn state_with_the_upscaler_fixed() -> State {
        let mut s = state_with(&[]);
        let up = s.opts.iter().position(|o| o.def.key == "upscaler").unwrap();
        assert_eq!(s.opts[up].def.env, Some("LARP_UPSCALER"));
        s.opts[up].env = Some(("off".into(), 0.0));
        s
    }

    #[test]
    fn f10_shows_every_row_of_the_file_in_every_run() {
        for dev in [false, true] {
            larp_core::sense::dev_for_this_thread(Some(dev));
            let s = state_with_the_upscaler_fixed();
            let mut got = shown_keys(&s);
            let mut want: Vec<&str> = s.opts.iter().filter(|o| !o.def.at_launch()).map(|o| o.def.key).collect();
            want.sort_unstable();
            got.sort_unstable();
            assert_eq!(got, want, "dev {dev}");
            // The rows a player's run hid before the rework: one a variable fixes, the untested group, the
            // row labelled "(untested)", sun and lamp shadows.
            for key in ["upscaler", "water_quality", "gi_high_plus", "rt_directional_shadows", "rt_local_shadows", "reflex", "dlss_mfg_unlock"] {
                assert!(got.contains(&key), "{key} is shown (dev {dev})");
            }
            assert_eq!(pages(&s), (0..PAGES).collect::<Vec<_>>());
            // Dimmed by another row: shown, with why.
            for key in ["upscaler_mode", "frame_generator", "weather_hold", "hdr_vignette", "first_person_fov"] {
                assert!(idle(&s, s.opts.iter().position(|o| o.def.key == key).unwrap()).is_some(), "{key} says why it does nothing");
            }
            larp_core::sense::dev_for_this_thread(None);
        }
    }

    #[test]
    fn a_row_a_variable_fixes_is_shown_and_says_so() {
        // The variable is the launch's own choice (the launcher's Further switches): the row shows with its
        // value and is not changed from F10, which says which variable.
        let mut s = state_with_the_upscaler_fixed();
        let up = on_row(&mut s, "upscaler");
        assert_eq!(fixed(&s, up), Some("LARP_UPSCALER"));
        act_on(&mut s, RIGHT);
        assert_eq!(s.menu.edit, None);
        assert_eq!(s.menu.note.as_ref().map(|n| n.0.as_str()), Some("Fixed by LARP_UPSCALER in the environment: not changed here."));
    }

    #[test]
    fn moving_through_a_page_reaches_every_row() {
        let mut s = state_with_the_upscaler_fixed();
        // The Controls page moves through its own rows (`super::super::controls`).
        for page in pages(&s).into_iter().filter(|&p| p != CONTROLS) {
            s.menu.page = page;
            let n = items(&s, page).len();
            assert!(n > 0, "{} offered with no row", page_name(page));
            // Down round the page: every row once, back to the first.
            let mut seen = Vec::new();
            for _ in 0..n {
                act_on(&mut s, DOWN);
                let at = s.menu.cursor[page];
                assert!(at < n, "{}: cursor {at} of {n}", page_name(page));
                let top = s.menu.top[page];
                assert!(top <= at && at < top + VISIBLE_ROWS, "{}: row {at} from {top}", page_name(page));
                seen.push(at);
            }
            assert_eq!(s.menu.cursor[page], 0);
            seen.sort_unstable();
            assert_eq!(seen, (0..n).collect::<Vec<_>>());
            // Up from the first goes to the last.
            act_on(&mut s, UP);
            assert_eq!(s.menu.cursor[page], n - 1);
            act_on(&mut s, DOWN);
        }
    }

    /// The packaged label wins over the launcher's numbers; without either, the crate's version.
    #[test]
    fn version_prefers_the_packaged_label() {
        assert_eq!(version_of(Some("1.5 RC2"), Some("1.5.0".into())), "1.5 RC2");
        assert_eq!(version_of(Some(" "), Some("1.5.0".into())), "1.5.0");
        assert_eq!(version_of(None, Some("1.5.0".into())), "1.5.0");
        assert_eq!(version_of(None, Some("  ".into())), env!("CARGO_PKG_VERSION"));
        assert_eq!(version_of(None, None), env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn the_header_says_dev_mode_only_in_a_developers_run() {
        assert_eq!(header_version("1.3.0", false), "1.3.0");
        assert_eq!(header_version("1.3.0", true), "1.3.0 (dev mode: test switches on)");
    }

    #[test]
    fn the_owned_addons_row_names_each_asked() {
        assert!(owned_addons_about(&[]).starts_with("The game has asked about no add-on yet."));
        let t = owned_addons_about(&[("9PN4LLBR8RCH".into(), true), ("9ABCDEFGHIJK".into(), false)]);
        assert!(t.starts_with("Asked: 9PN4LLBR8RCH granted, 9ABCDEFGHIJK not owned."), "{t}");
    }

    /// The cursor on reset row `item` of option `key`'s page.
    fn on_reset(s: &mut State, key: &str, item: Item) -> usize {
        on_row(s, key);
        let page = s.menu.page;
        s.menu.cursor[page] = items(s, page).iter().position(|&i| i == item).unwrap();
        page
    }

    fn wanted(s: &State, key: &str) -> Pick {
        s.opts.iter().find(|o| o.def.key == key).unwrap().wanted
    }

    #[test]
    fn reset_this_page_asks_first_then_puts_its_rows_back_to_default() {
        larp_core::sense::dev_for_this_thread(Some(true));
        let mut s = state_with(&[("taa", "0"), ("motion_blur", "off")]);
        let page = on_reset(&mut s, "taa", Item::ResetPage);
        assert_eq!(items(&s, page)[items(&s, page).len() - 2..], [Item::ResetPage, Item::ResetAll], "the page ends with them");
        // First A: a question, nothing changes.
        act_on(&mut s, CONFIRM);
        assert_eq!(wanted(&s, "taa"), Some(0));
        assert!(s.menu.note.as_ref().is_some_and(|(n, warn)| *warn && n.contains("again within 3 seconds")), "{:?}", s.menu.note);
        // Anything else between lets the question go.
        act_on(&mut s, LEFT);
        act_on(&mut s, CONFIRM);
        assert_eq!(wanted(&s, "taa"), Some(0), "asked again");
        // A second A at once: this page's rows to default, another page's left as they are.
        act_on(&mut s, CONFIRM);
        assert_eq!(wanted(&s, "taa"), None);
        assert_eq!(wanted(&s, "motion_blur"), Some(0), "the Display page is another");
        assert_eq!(s.file.text().lines().find(|l| l.starts_with("taa ")), Some("taa = default"));
        // Nothing left to reset: said, no question.
        act_on(&mut s, CONFIRM);
        assert!(s.menu.note.as_ref().is_some_and(|(n, _)| n.contains("at its default already")), "{:?}", s.menu.note);
        assert!(s.menu.confirm.is_none());
        let _ = std::fs::remove_file(&s.path);
        larp_core::sense::dev_for_this_thread(None);
    }

    #[test]
    fn a_reset_s_second_press_counts_only_within_three_seconds() {
        larp_core::sense::dev_for_this_thread(Some(true));
        let mut s = state_with(&[("taa", "0")]);
        let page = on_reset(&mut s, "taa", Item::ResetPage);
        let t = Instant::now();
        reset(&mut s, Item::ResetPage, page, None, t);
        let first = s.menu.confirm.take();
        assert_eq!(first.map(|(i, _)| i), Some(Item::ResetPage));
        // Late, or the other reset row's press: asked again.
        reset(&mut s, Item::ResetPage, page, first, t + CONFIRM_WITHIN + Duration::from_millis(1));
        assert_eq!(wanted(&s, "taa"), Some(0));
        reset(&mut s, Item::ResetAll, page, Some((Item::ResetPage, t)), t);
        assert_eq!(wanted(&s, "taa"), Some(0));
        // In time: reset.
        reset(&mut s, Item::ResetPage, page, Some((Item::ResetPage, t)), t + CONFIRM_WITHIN);
        assert_eq!(wanted(&s, "taa"), None);
        let _ = std::fs::remove_file(&s.path);
        larp_core::sense::dev_for_this_thread(None);
    }

    #[test]
    fn reset_all_pages_puts_every_row_back_but_those_the_environment_fixes() {
        larp_core::sense::dev_for_this_thread(Some(false));
        let mut s = state_with(&[("taa", "0"), ("motion_blur", "off"), ("upscaler", "off")]);
        // A row fixed by a variable keeps its file value.
        let up = s.opts.iter().position(|o| o.def.key == "upscaler").unwrap();
        s.opts[up].env = Some(("off".into(), 0.0));
        let page = on_reset(&mut s, "motion_blur", Item::ResetAll);
        act_on(&mut s, CONFIRM);
        act_on(&mut s, CONFIRM);
        assert_eq!(s.menu.page, page);
        assert_eq!((wanted(&s, "taa"), wanted(&s, "motion_blur")), (None, None));
        assert_eq!(wanted(&s, "upscaler"), Some(s.opts[up].def.choices.iter().position(|c| c.text == "off").unwrap()));
        larp_core::sense::dev_for_this_thread(None);
    }
}
