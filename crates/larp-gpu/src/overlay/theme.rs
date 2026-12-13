//! The overlay's colour themes (1.4): every colour the panels are drawn with (the F10 menu, the
//! performance panel, the pipelines' progress and the notices at the top), as one [`Palette`] per
//! theme and accent. The launcher's Theme rows give the same presets (`launcher\Ui.cs`, `Theme`):
//! settings.ini's `ui_theme` and `ui_accent`, `LARP_THEME` and `LARP_ACCENT` at the start, and
//! F10's Menu theme and Menu accent rows change it while the game runs.
//!
//! Dark with the orange accent is the look before themes, colour for colour and with the same
//! opacities: a player who picks nothing sees no change. Light is a light grey rather than white,
//! and more opaque, so that its dark text stays readable over a bright scene; High contrast is
//! black, white and yellow (its accent is always yellow); OLED black has a pure black ground.

use std::sync::atomic::{AtomicU8, Ordering};

use super::draw::{ASH, BONE, DIVIDER, EMBER, GRAPHITE, PINK, SOFT};

/// A preset of the panels' colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    Dark,
    Light,
    Contrast,
    Oled,
}

/// The themes, in settings.ini's order (`ui_theme`'s values 0 to 3).
pub const THEMES: [Theme; 4] = [Theme::Dark, Theme::Light, Theme::Contrast, Theme::Oled];

impl Theme {
    /// Its name in settings.ini, `LARP_THEME` and the launcher.
    pub const fn name(self) -> &'static str {
        match self {
            Theme::Dark => "dark",
            Theme::Light => "light",
            Theme::Contrast => "contrast",
            Theme::Oled => "oled",
        }
    }
}

/// The accent colour: the selected row's bar, the arrows, the heat line, the prompts' keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accent {
    Orange,
    Blue,
    Green,
    Purple,
    Red,
    Pink,
}

/// The accents, in settings.ini's order (`ui_accent`'s values 0 to 5).
pub const ACCENTS: [Accent; 6] = [Accent::Orange, Accent::Blue, Accent::Green, Accent::Purple, Accent::Red, Accent::Pink];

impl Accent {
    /// Its name in settings.ini, `LARP_ACCENT` and the launcher.
    pub const fn name(self) -> &'static str {
        match self {
            Accent::Orange => "orange",
            Accent::Blue => "blue",
            Accent::Green => "green",
            Accent::Purple => "purple",
            Accent::Red => "red",
            Accent::Pink => "pink",
        }
    }

    /// On a dark ground (Dark, OLED black): orange is the logo's ember.
    const fn on_dark(self) -> [u8; 3] {
        match self {
            Accent::Orange => EMBER,
            Accent::Blue => [0x4D, 0xA3, 0xFF],
            Accent::Green => [0x3D, 0xD6, 0x8C],
            Accent::Purple => [0xB3, 0x8C, 0xFF],
            Accent::Red => [0xFF, 0x4D, 0x4D],
            Accent::Pink => PINK,
        }
    }

    /// On Light's grey: each a darker shade, readable as text there.
    const fn on_light(self) -> [u8; 3] {
        match self {
            Accent::Orange => [0xA8, 0x36, 0x00],
            Accent::Blue => [0x00, 0x55, 0xBE],
            Accent::Green => [0x00, 0x6E, 0x36],
            Accent::Purple => [0x6A, 0x3A, 0xC8],
            Accent::Red => [0xB4, 0x16, 0x20],
            Accent::Pink => [0xB0, 0x0E, 0x5E],
        }
    }
}

/// The colours a panel is drawn with, and how opaque its ground is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Palette {
    /// The panels' ground (Dark's graphite).
    pub(crate) ground: [u8; 3],
    /// A small panel's title row.
    pub(crate) band: [u8; 3],
    /// Hairlines, and the track under a meter or the frames' graph.
    pub(crate) divider: [u8; 3],
    /// Titles, labels and values (Dark's bone).
    pub(crate) text: [u8; 3],
    /// Descriptions and the prompts' words.
    pub(crate) soft: [u8; 3],
    /// Hints, greyed-out rows, the version (Dark's ash).
    pub(crate) dim: [u8; 3],
    /// The accent (Dark's ember).
    pub(crate) accent: [u8; 3],
    /// A value to heed, a warning, the RESTART tag (Dark's heat pink).
    pub(crate) warn: [u8; 3],
    /// The opacity of the menu's and the top panel's ground (Dark's 92%).
    pub(crate) opacity: f32,
    /// The performance panel's see-through ground (Dark's 72%; solid is solid in every theme).
    pub(crate) see_through: f32,
    /// A light ground: a panel's own colours used as text (the memory pools' names) are darkened.
    pub(crate) light: bool,
}

impl Palette {
    /// The look before themes.
    pub(crate) const DARK: Palette = Palette {
        ground: GRAPHITE,
        band: [0x1E, 0x1A, 0x20],
        divider: DIVIDER,
        text: BONE,
        soft: SOFT,
        dim: ASH,
        accent: EMBER,
        warn: PINK,
        opacity: 0.92,
        see_through: 0.72,
        light: false,
    };

    /// `theme`'s colours with `accent`.
    pub(crate) const fn of(theme: Theme, accent: Accent) -> Palette {
        // With the pink accent a warning is amber, so the two stay apart.
        let pink = matches!(accent, Accent::Pink);
        match theme {
            Theme::Dark => Palette { accent: accent.on_dark(), warn: if pink { [0xFF, 0xB0, 0x3D] } else { PINK }, ..Palette::DARK },
            Theme::Oled => Palette {
                ground: [0x00, 0x00, 0x00],
                band: [0x14, 0x12, 0x16],
                divider: [0x2A, 0x26, 0x2C],
                accent: accent.on_dark(),
                warn: if pink { [0xFF, 0xB0, 0x3D] } else { PINK },
                ..Palette::DARK
            },
            Theme::Light => Palette {
                ground: [0xE6, 0xE2, 0xE5],
                band: [0xD4, 0xCF, 0xD3],
                divider: [0xBF, 0xB8, 0xBE],
                text: [0x17, 0x14, 0x19],
                soft: [0x2C, 0x27, 0x2E],
                dim: [0x55, 0x4E, 0x57],
                accent: accent.on_light(),
                warn: if pink { [0x8A, 0x4B, 0x00] } else { [0xA8, 0x0C, 0x4A] },
                opacity: 0.96,
                see_through: 0.90,
                light: true,
            },
            Theme::Contrast => Palette {
                ground: [0x00, 0x00, 0x00],
                band: [0x24, 0x24, 0x24],
                divider: [0x90, 0x90, 0x90],
                text: [0xFF, 0xFF, 0xFF],
                soft: [0xFF, 0xFF, 0xFF],
                dim: [0xE0, 0xE0, 0xE0],
                accent: [0xFF, 0xE0, 0x00],
                warn: [0xFF, 0x80, 0xC0],
                opacity: 0.96,
                see_through: 0.90,
                light: false,
            },
        }
    }

    /// A colour of a panel's content as drawn: ember (the pipelines' bar, the frames' graph, the
    /// processor's meter) is the accent; any other stays.
    pub(crate) fn paint(&self, colour: [u8; 3]) -> [u8; 3] {
        if colour == EMBER { self.accent } else { colour }
    }

    /// A colour of a panel's own used for text ([`paint`](Self::paint)): darker on a light ground.
    pub(crate) fn ink(&self, colour: [u8; 3]) -> [u8; 3] {
        let c = self.paint(colour);
        if self.light { c.map(|v| (f32::from(v) * 0.45).round() as u8) } else { c }
    }

    /// The performance panel's opacity for its Background setting's (`perf::Style::opacity`).
    pub(crate) fn small_opacity(&self, style: f32) -> f32 {
        if style >= 1.0 { 1.0 } else { self.see_through }
    }
}

static THEME: AtomicU8 = AtomicU8::new(0);
static ACCENT: AtomicU8 = AtomicU8::new(0);

/// The panels' theme from the next drawing on: `THEMES[index]` (another index: Dark).
pub fn ask_theme(index: u32) {
    THEME.store(if (index as usize) < THEMES.len() { index as u8 } else { 0 }, Ordering::Relaxed);
}

/// The panels' accent from the next drawing on: `ACCENTS[index]` (another index: orange).
pub fn ask_accent(index: u32) {
    ACCENT.store(if (index as usize) < ACCENTS.len() { index as u8 } else { 0 }, Ordering::Relaxed);
}

/// The theme and accent asked for.
pub fn current() -> (Theme, Accent) {
    (THEMES[usize::from(THEME.load(Ordering::Relaxed)).min(THEMES.len() - 1)], ACCENTS[usize::from(ACCENT.load(Ordering::Relaxed)).min(ACCENTS.len() - 1)])
}

/// The palette asked for.
pub(crate) fn palette() -> Palette {
    let (theme, accent) = current();
    Palette::of(theme, accent)
}

/// The theme and accent as a number, a part of what a drawn panel was drawn for: another one
/// draws every panel again.
pub(crate) fn word() -> u32 {
    u32::from(THEME.load(Ordering::Relaxed)) | u32::from(ACCENT.load(Ordering::Relaxed)) << 2
}

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG 2's contrast ratio of two colours (1 to 21).
    fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
        fn luminance(c: [u8; 3]) -> f64 {
            let lin = |v: u8| {
                let v = f64::from(v) / 255.0;
                if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * lin(c[0]) + 0.7152 * lin(c[1]) + 0.0722 * lin(c[2])
        }
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    /// `ground` at `alpha` over `scene`: what text on a see-through panel stands on.
    fn over(ground: [u8; 3], alpha: f32, scene: [u8; 3]) -> [u8; 3] {
        [0, 1, 2].map(|n| (f32::from(ground[n]) * alpha + f32::from(scene[n]) * (1.0 - alpha)).round() as u8)
    }

    const BLACK: [u8; 3] = [0, 0, 0];
    const GREY: [u8; 3] = [128, 128, 128];
    const WHITE: [u8; 3] = [255, 255, 255];

    #[test]
    fn dark_and_orange_is_the_look_before_themes() {
        let p = Palette::of(Theme::Dark, Accent::Orange);
        assert_eq!(p, Palette::DARK);
        assert_eq!(
            (p.ground, p.band, p.divider, p.text, p.soft, p.dim, p.accent, p.warn),
            (
                [0x12, 0x10, 0x14],
                [0x1E, 0x1A, 0x20],
                [0x2E, 0x29, 0x30],
                [0xF4, 0xEF, 0xEA],
                [0xD9, 0xD2, 0xD7],
                [0xB9, 0xB0, 0xB7],
                [0xFF, 0x5B, 0x1F],
                [0xFF, 0x3D, 0x8B]
            )
        );
        assert_eq!((p.opacity, p.see_through, p.small_opacity(0.72), p.small_opacity(1.0)), (0.92, 0.72, 0.72, 1.0));
        // Nothing of a panel's own colours changes: ember stays ember, the pools' colours stay.
        assert_eq!((p.paint(EMBER), p.ink(EMBER), p.ink([132, 204, 148])), (EMBER, EMBER, [132, 204, 148]));
    }

    #[test]
    fn the_settings_order_and_names_match_the_launchers() {
        let themes: Vec<_> = THEMES.iter().map(|t| t.name()).collect();
        assert_eq!(themes, ["dark", "light", "contrast", "oled"]);
        let accents: Vec<_> = ACCENTS.iter().map(|a| a.name()).collect();
        assert_eq!(accents, ["orange", "blue", "green", "purple", "red", "pink"]);
    }

    #[test]
    fn the_contrast_ratio_is_wcags() {
        assert!((contrast(BLACK, WHITE) - 21.0).abs() < 1e-9);
        assert!((contrast(WHITE, WHITE) - 1.0).abs() < 1e-9);
        // #767676 on white is the classic 4.54:1.
        assert!((contrast([0x76, 0x76, 0x76], WHITE) - 4.54).abs() < 0.01);
        assert_eq!(over([0, 0, 0], 0.5, [255, 255, 255]), [128, 128, 128]);
    }

    /// The golden table: each theme's colours and opacities (Dark's above). A change here is a change
    /// of the look; update the table, the launcher's (`launcher\Ui.cs`) and the CHANGELOG together.
    #[test]
    fn the_palettes_are_the_tables() {
        let row = |p: Palette| (p.ground, p.band, p.divider, p.text, p.soft, p.dim, p.warn, p.opacity, p.see_through, p.light);
        assert_eq!(
            row(Palette::of(Theme::Oled, Accent::Orange)),
            ([0, 0, 0], [0x14, 0x12, 0x16], [0x2A, 0x26, 0x2C], BONE, SOFT, ASH, PINK, 0.92, 0.72, false)
        );
        assert_eq!(
            row(Palette::of(Theme::Light, Accent::Orange)),
            ([0xE6, 0xE2, 0xE5], [0xD4, 0xCF, 0xD3], [0xBF, 0xB8, 0xBE], [0x17, 0x14, 0x19], [0x2C, 0x27, 0x2E], [0x55, 0x4E, 0x57], [0xA8, 0x0C, 0x4A], 0.96, 0.90, true)
        );
        assert_eq!(
            row(Palette::of(Theme::Contrast, Accent::Orange)),
            ([0, 0, 0], [0x24, 0x24, 0x24], [0x90, 0x90, 0x90], WHITE, WHITE, [0xE0, 0xE0, 0xE0], [0xFF, 0x80, 0xC0], 0.96, 0.90, false)
        );
        let accents = |theme: Theme| ACCENTS.map(|a| Palette::of(theme, a).accent);
        assert_eq!(accents(Theme::Dark), [EMBER, [0x4D, 0xA3, 0xFF], [0x3D, 0xD6, 0x8C], [0xB3, 0x8C, 0xFF], [0xFF, 0x4D, 0x4D], PINK]);
        assert_eq!(accents(Theme::Oled), accents(Theme::Dark));
        assert_eq!(accents(Theme::Light), [[0xA8, 0x36, 0x00], [0x00, 0x55, 0xBE], [0x00, 0x6E, 0x36], [0x6A, 0x3A, 0xC8], [0xB4, 0x16, 0x20], [0xB0, 0x0E, 0x5E]]);
        assert!(accents(Theme::Contrast).iter().all(|&a| a == [0xFF, 0xE0, 0x00]), "high contrast's accent is always yellow");
        // Light is not white, and more opaque than Dark.
        let light = Palette::of(Theme::Light, Accent::Orange);
        assert!(light.ground.iter().all(|&v| v < 0xF0) && light.opacity > Palette::DARK.opacity && light.see_through > Palette::DARK.see_through);
    }

    /// Body text (titles, labels, values, descriptions, hints) and the accent and warning colours (headings,
    /// the value being chosen, the prompts' keys, the status line) stay at 4.5:1 or more over a black,
    /// mid-grey or white scene on the menu's and top panel's ground, in every theme and accent; on the
    /// performance panel's see-through ground the text stays at 4.5:1 and the accent and warning colours
    /// (its graph, a value to heed) at 3:1, over every scene but white in Dark and OLED black (Dark's 72%
    /// graphite is the look before themes; its bone text is still 6.7:1 over white, its ash 3.6:1). The
    /// figures are printed (`cargo test -p larp-gpu --lib theme -- --nocapture`).
    #[test]
    fn text_is_readable_in_every_theme() {
        for theme in THEMES {
            for accent in ACCENTS {
                let p = Palette::of(theme, accent);
                let see_through_white = !matches!(theme, Theme::Dark | Theme::Oled);
                let mut said = Vec::new();
                for (name, colour) in [("text", p.text), ("soft", p.soft), ("dim", p.dim), ("accent", p.accent), ("warn", p.warn)] {
                    let mut worst = f64::MAX;
                    for (alpha, scenes) in [(p.opacity, &[BLACK, GREY, WHITE][..]), (p.see_through, if see_through_white { &[BLACK, GREY, WHITE][..] } else { &[BLACK, GREY][..] })] {
                        for &scene in scenes {
                            let ratio = contrast(colour, over(p.ground, alpha, scene));
                            worst = worst.min(ratio);
                            // On the performance panel the accent and the warning colour are the frames'
                            // graph, the heat line and a value to heed: 3:1 there (WCAG's for graphics),
                            // 4.5:1 on the menu's ground, where they are text.
                            let graphic = matches!(name, "accent" | "warn") && alpha == p.see_through && alpha < p.opacity;
                            let need = if graphic { 3.0 } else { 4.5 };
                            assert!(ratio >= need, "{} {}: {name} {ratio:.2}:1 at {alpha} over {scene:?}", theme.name(), accent.name());
                        }
                    }
                    said.push(format!("{name} {worst:.2}"));
                }
                println!("{:8} {:6} solid text {:.2}, soft {:.2}, dim {:.2}, accent {:.2}; worst: {}", theme.name(), accent.name(),
                    contrast(p.text, p.ground), contrast(p.soft, p.ground), contrast(p.dim, p.ground), contrast(p.accent, p.ground), said.join(", "));
            }
        }
    }

    #[test]
    fn a_theme_asked_changes_the_palette_and_the_word() {
        ask_theme(1);
        ask_accent(5);
        assert_eq!(current(), (Theme::Light, Accent::Pink));
        assert_eq!(palette(), Palette::of(Theme::Light, Accent::Pink));
        assert_eq!(word(), 1 | 5 << 2);
        ask_theme(9);
        ask_accent(9);
        assert_eq!(current(), (Theme::Dark, Accent::Orange));
        assert_eq!(word(), 0);
    }
}
