//! Colour themes: Grassfield's own light and dark (the default, following the desktop's
//! appearance and accent), and the app's original ones.

use eframe::egui::Color32;

#[derive(Clone, Copy)]
pub struct Theme {
    pub name: &'static str,
    pub dark: bool,
    pub sidebar_bg: Color32,
    pub sidebar_text: Color32,
    pub sidebar_muted: Color32,
    pub sidebar_selected: Color32,
    pub list_bg: Color32,
    pub list_selected: Color32,
    pub editor_bg: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub faint: Color32,
    pub accent: Color32,
    pub accent_text: Color32,
    pub border: Color32,
    pub highlight_bg: Color32,
    pub code_bg: Color32,
    pub tag_bg: Color32,
    pub selection: Color32,
    /// a selected row, in the window in use
    pub row: Color32,
    pub row_ink: Color32,
    /// text and symbols on the accent
    pub on_accent: Color32,
}

const fn c(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

/// Stands for "worked out from the others" in the table below.
const NONE: Color32 = Color32::TRANSPARENT;

const BASE: &[Theme] = &[
    Theme {
        name: "Prairie",
        dark: false,
        sidebar_bg: c(0x26332A),
        sidebar_text: c(0xE4EBDD),
        sidebar_muted: c(0x8FA391),
        sidebar_selected: c(0x3A4C3E),
        list_bg: c(0xF6F7F2),
        list_selected: c(0xE3ECD9),
        editor_bg: c(0xFFFFFF),
        text: c(0x2B2F2A),
        muted: c(0x7A8076),
        faint: c(0xB7BCB2),
        accent: c(0x4C9A52),
        accent_text: c(0x3B7F41),
        border: c(0xE2E5DC),
        highlight_bg: c(0xF4EBA5),
        code_bg: c(0xF0F2EC),
        tag_bg: c(0xE2F0DF),
        selection: c(0xCFE6C7),
        row: NONE,
        row_ink: NONE,
        on_accent: NONE,
    },
    Theme {
        name: "Rosée",
        dark: false,
        sidebar_bg: c(0xEFEBE2),
        sidebar_text: c(0x3B3A34),
        sidebar_muted: c(0x8F8B80),
        sidebar_selected: c(0xDDE6D2),
        list_bg: c(0xF8F5EE),
        list_selected: c(0xE8EEDD),
        editor_bg: c(0xFDFBF6),
        text: c(0x34332E),
        muted: c(0x85827A),
        faint: c(0xC2BEB2),
        accent: c(0x5E9A5C),
        accent_text: c(0x4A8248),
        border: c(0xE6E1D5),
        highlight_bg: c(0xF6E5A8),
        code_bg: c(0xF1EDE3),
        tag_bg: c(0xE5EEDB),
        selection: c(0xD9E8CD),
        row: NONE,
        row_ink: NONE,
        on_accent: NONE,
    },
    Theme {
        name: "Sous-bois",
        dark: true,
        sidebar_bg: c(0x171D19),
        sidebar_text: c(0xD5DED3),
        sidebar_muted: c(0x7C8A7E),
        sidebar_selected: c(0x2A3A2E),
        list_bg: c(0x1D241F),
        list_selected: c(0x2C3B30),
        editor_bg: c(0x222A24),
        text: c(0xDDE4DA),
        muted: c(0x8E9A8E),
        faint: c(0x55625A),
        accent: c(0x7CC47F),
        accent_text: c(0x8FD493),
        border: c(0x2E3832),
        highlight_bg: c(0x5E5427),
        code_bg: c(0x2B342E),
        tag_bg: c(0x2F4434),
        selection: c(0x35523C),
        row: NONE,
        row_ink: NONE,
        on_accent: NONE,
    },
    Theme {
        name: "Nuit d'été",
        dark: true,
        sidebar_bg: c(0x161A22),
        sidebar_text: c(0xD3D9E4),
        sidebar_muted: c(0x7A8396),
        sidebar_selected: c(0x283244),
        list_bg: c(0x1B2029),
        list_selected: c(0x283244),
        editor_bg: c(0x20262F),
        text: c(0xDCE2EC),
        muted: c(0x8A93A5),
        faint: c(0x515A6B),
        accent: c(0x6CC08A),
        accent_text: c(0x82D09E),
        border: c(0x2C3340),
        highlight_bg: c(0x55502A),
        code_bg: c(0x29303B),
        tag_bg: c(0x283F35),
        selection: c(0x2F4A40),
        row: NONE,
        row_ink: NONE,
        on_accent: NONE,
    },
    Theme {
        name: "Graphite",
        dark: true,
        sidebar_bg: c(0x1A1A1A),
        sidebar_text: c(0xDADADA),
        sidebar_muted: c(0x828282),
        sidebar_selected: c(0x333333),
        list_bg: c(0x202020),
        list_selected: c(0x343834),
        editor_bg: c(0x262626),
        text: c(0xE2E2E2),
        muted: c(0x939393),
        faint: c(0x5A5A5A),
        accent: c(0x8BC34A),
        accent_text: c(0x9CCC65),
        border: c(0x333333),
        highlight_bg: c(0x5C5424),
        code_bg: c(0x303030),
        tag_bg: c(0x34402A),
        selection: c(0x3E4C33),
        row: NONE,
        row_ink: NONE,
        on_accent: NONE,
    },
    Theme {
        name: "Papier",
        dark: false,
        sidebar_bg: c(0xF2F2F0),
        sidebar_text: c(0x222222),
        sidebar_muted: c(0x888888),
        sidebar_selected: c(0xDCE9D5),
        list_bg: c(0xFAFAFA),
        list_selected: c(0xE7F0E2),
        editor_bg: c(0xFFFFFF),
        text: c(0x1E1E1E),
        muted: c(0x7C7C7C),
        faint: c(0xBDBDBD),
        accent: c(0x2E7D32),
        accent_text: c(0x2E7D32),
        border: c(0xE6E6E6),
        highlight_bg: c(0xFFF09A),
        code_bg: c(0xF3F3F3),
        tag_bg: c(0xE3F1E1),
        selection: c(0xCDE5C8),
        row: NONE,
        row_ink: NONE,
        on_accent: NONE,
    },
];

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()))
}

/// Build a theme from a tint (paper colour) and an accent.
fn derive(name: &'static str, dark: bool, dark_sidebar: bool, tint: u32, accent: u32) -> Theme {
    let tint = c(tint);
    let accent = c(accent);
    let white = Color32::WHITE;
    if dark {
        let editor = mix(c(0x1E1E1E), tint, 0.16);
        let list = mix(c(0x191919), tint, 0.16);
        let side = mix(c(0x131313), tint, 0.16);
        let text = mix(c(0xE2E2E2), tint, 0.08);
        Theme {
            name,
            dark: true,
            sidebar_bg: side,
            sidebar_text: text,
            sidebar_muted: mix(text, side, 0.45),
            sidebar_selected: mix(side, accent, 0.22),
            list_bg: list,
            list_selected: mix(list, accent, 0.2),
            editor_bg: editor,
            text,
            muted: mix(text, editor, 0.4),
            faint: mix(text, editor, 0.68),
            accent,
            accent_text: mix(accent, white, 0.15),
            border: mix(editor, white, 0.08),
            highlight_bg: mix(editor, c(0xE8C547), 0.35),
            code_bg: mix(editor, white, 0.06),
            tag_bg: mix(editor, accent, 0.22),
            selection: mix(editor, accent, 0.35),
            row: NONE,
            row_ink: NONE,
            on_accent: NONE,
        }
    } else {
        let editor = mix(white, tint, 0.04);
        let list = mix(white, tint, 0.09);
        let text = mix(c(0x232323), tint, 0.12);
        let (side, side_text) = if dark_sidebar {
            let sb = mix(c(0x1C1C1C), tint, 0.32);
            (sb, mix(c(0xEAEAEA), tint, 0.08))
        } else {
            (mix(white, tint, 0.16), text)
        };
        Theme {
            name,
            dark: false,
            sidebar_bg: side,
            sidebar_text: side_text,
            sidebar_muted: mix(side_text, side, 0.45),
            sidebar_selected: if dark_sidebar { mix(side, white, 0.12) } else { mix(side, accent, 0.2) },
            list_bg: list,
            list_selected: mix(list, accent, 0.15),
            editor_bg: editor,
            text,
            muted: mix(text, editor, 0.45),
            faint: mix(text, editor, 0.7),
            accent,
            accent_text: mix(accent, c(0x000000), 0.15),
            border: mix(editor, tint, 0.18),
            highlight_bg: c(0xF4EBA5),
            code_bg: mix(editor, tint, 0.1),
            tag_bg: mix(editor, accent, 0.15),
            selection: mix(editor, accent, 0.28),
            row: NONE,
            row_ink: NONE,
            on_accent: NONE,
        }
    }
}

/// Where Grassfield's light and dark themes are in `all()`: after the others, so that the
/// number a library saved still names the same theme.
pub const GRASSFIELD_LIGHT: usize = 28;
pub const GRASSFIELD_DARK: usize = 29;

/// The accent colours of Grassfield (`color.accentLight`, `color.accentInkLight`,
/// `color.accentDark`, `color.selectionDark` of its design tokens).
struct Accent {
    light: u32,
    /// text in the accent, on a light window
    light_ink: u32,
    light_on: u32,
    dark: u32,
    dark_on: u32,
    /// a selected row on a dark window, and its text
    dark_row: u32,
    dark_row_ink: u32,
}

const W: u32 = 0xFFFFFF;
#[rustfmt::skip]
const ACCENTS: [Accent; 9] = [
    // Grassfield green
    Accent { light: 0x27723F, light_ink: 0x27723F, light_on: W, dark: 0x52AE71, dark_on: 0x06240F, dark_row: 0x2F804B, dark_row_ink: W },
    // blue
    Accent { light: 0x1F5FCC, light_ink: 0x1F5FCC, light_on: W, dark: 0x709FFD, dark_on: 0x06182E, dark_row: 0x2A6CDF, dark_row_ink: W },
    // purple
    Accent { light: 0x7A3FC4, light_ink: 0x7A3FC4, light_on: W, dark: 0xB48CF2, dark_on: 0x1E0A3A, dark_row: 0x8B57CB, dark_row_ink: W },
    // pink
    Accent { light: 0xC2306F, light_ink: 0xC2306F, light_on: W, dark: 0xF479A7, dark_on: 0x3A0820, dark_row: 0xCD3375, dark_row_ink: W },
    // red
    Accent { light: 0xC0302A, light_ink: 0xC0302A, light_on: W, dark: 0xF2766E, dark_on: 0x3A0804, dark_row: 0xCA3C2D, dark_row_ink: W },
    // orange
    Accent { light: 0x964D08, light_ink: 0x964D08, light_on: W, dark: 0xFEA242, dark_on: 0x331800, dark_row: 0xB05A09, dark_row_ink: W },
    // yellow
    Accent { light: 0xDCAE16, light_ink: 0x816500, light_on: 0x241C00, dark: 0xF2D14B, dark_on: 0x2B2300, dark_row: 0xDCAE16, dark_row_ink: 0x241C00 },
    // green
    Accent { light: 0x77B335, light_ink: 0x467427, light_on: 0x10240A, dark: 0x8BD34E, dark_on: 0x10240A, dark_row: 0x77B335, dark_row_ink: 0x10240A },
    // graphite
    Accent { light: 0x5C616B, light_ink: 0x5C616B, light_on: W, dark: 0xA0A4AE, dark_on: 0x121316, dark_row: 0x6C717D, dark_row_ink: W },
];

/// The accent of Grassfield nearest to the colour the desktop gives.
fn nearest(rgb: [f32; 3]) -> &'static Accent {
    let far = |hex: u32| {
        let k = c(hex);
        [k.r(), k.g(), k.b()].iter().zip(rgb).map(|(a, b)| (*a as f32 / 255.0 - b).powi(2)).sum::<f32>()
    };
    let distance = |a: &Accent| far(a.light).min(far(a.dark));
    ACCENTS.iter().min_by(|a, b| distance(a).total_cmp(&distance(b))).unwrap_or(&ACCENTS[0])
}

/// Grassfield's window colours (`color.light` and `color.dark` of its design tokens).
fn grassfield(dark: bool, a: &Accent) -> Theme {
    let (light, night) = (!dark, dark);
    let pick = |l: u32, d: u32| c(if night { d } else { l });
    let window = pick(0xFBFCFA, 0x1F2722); // windowBackground
    let text = pick(0x1D1B18, 0xF8F5F0);
    let accent = pick(a.light, a.dark);
    Theme {
        name: "Grassfield",
        dark,
        sidebar_bg: pick(0xEEF3ED, 0x1A221E), // sidebarFill
        sidebar_text: text,
        sidebar_muted: pick(0x55645B, 0xA3B0A7),    // windowTextSecondary
        sidebar_selected: pick(0xD9E0DA, 0x3A4640), // inactiveSelection
        list_bg: window,
        list_selected: pick(0xD9E0DA, 0x3A4640),
        editor_bg: window,
        text,
        muted: pick(0x55645B, 0xA3B0A7),
        faint: mix(text, window, if light { 0.62 } else { 0.6 }),
        accent,
        accent_text: pick(a.light_ink, a.dark),
        border: mix(window, text, 0.1),
        highlight_bg: mix(window, c(0xE7C87A), if light { 0.55 } else { 0.32 }), // brand.gold
        code_bg: pick(0xF3F6F2, 0x28322C),                                       // groupFill
        tag_bg: mix(window, accent, 0.08),
        selection: mix(window, accent, 0.3),
        row: pick(a.light, a.dark_row),
        row_ink: pick(a.light_on, a.dark_row_ink),
        on_accent: pick(a.light_on, a.dark_on),
    }
}

/// How much two colours stand out from each other, as WCAG 2 measures it (1 to 21).
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let lum = |k: Color32| {
        let lin = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(k.r()) + 0.7152 * lin(k.g()) + 0.0722 * lin(k.b())
    };
    let (x, y) = (lum(a), lum(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

impl Theme {
    /// The colours left to be worked out from the others.
    fn complete(mut self) -> Theme {
        if self.on_accent == NONE {
            let dark = c(0x10240A);
            let white = contrast(Color32::WHITE, self.accent) >= contrast(dark, self.accent);
            self.on_accent = if white { Color32::WHITE } else { dark };
        }
        if self.row == NONE {
            self.row = self.sidebar_selected;
            self.row_ink = self.sidebar_text;
        }
        self
    }

    /// A stronger outline and stronger secondary text, for a desktop that asks for contrast.
    fn with_contrast(mut self) -> Theme {
        self.muted = self.text;
        self.sidebar_muted = self.sidebar_text;
        self.border = mix(self.editor_bg, self.text, 0.45);
        self
    }
}

/// The theme that follows the desktop: Grassfield's light or dark, with its accent.
pub fn automatic(look: &crate::system::Look) -> Theme {
    let accent = look.accent.filter(|_| crate::system::grassfield()).map_or(&ACCENTS[0], nearest);
    let t = grassfield(look.dark.unwrap_or(false), accent);
    if look.contrast {
        t.with_contrast()
    } else {
        t
    }
}

/// Every theme: the six hand-made ones, 22 derived ones, then Grassfield's light and dark
/// (30 in all).
pub fn all() -> &'static [Theme] {
    static ALL: std::sync::OnceLock<Vec<Theme>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let mut v = BASE.to_vec();
        let extra: [(&'static str, bool, bool, u32, u32); 22] = [
            ("Menthe", false, false, 0xBFE8D6, 0x2E9E77),
            ("Tournesol", false, true, 0xF3DFA0, 0xC98A0B),
            ("Lavande", false, false, 0xD9D2F0, 0x7A63C9),
            ("Corail", false, false, 0xF5CFC4, 0xD8604A),
            ("Océan", false, true, 0xC6DDEB, 0x2A7BB0),
            ("Ardoise", false, true, 0xCDD3D8, 0x51708A),
            ("Bruyère", false, false, 0xE6CCE0, 0xA4498E),
            ("Lin", false, false, 0xEADFCB, 0x8C6D3F),
            ("Sauge", false, true, 0xD3DECF, 0x5F8657),
            ("Coquelicot", false, false, 0xF6D3D0, 0xC8382E),
            ("Ciel", false, false, 0xD3E6F7, 0x3A86D4),
            ("Glacier", true, false, 0x9FC3D9, 0x6BC1E8),
            ("Minuit", true, false, 0x34407A, 0x8EA2FF),
            ("Forêt profonde", true, false, 0x1F5130, 0x6FD08C),
            ("Aubergine", true, false, 0x5A2A55, 0xE08BD3),
            ("Cacao", true, false, 0x5B3B26, 0xE0A46B),
            ("Encre", true, false, 0x23314A, 0x5FB3F0),
            ("Braise", true, false, 0x5A2318, 0xFF8A5C),
            ("Aurore boréale", true, false, 0x1C4A4A, 0x5EE3B8),
            ("Olive nocturne", true, false, 0x45491F, 0xC7D45E),
            ("Prune", true, false, 0x40233F, 0xC79BF2),
            ("Pistache", false, true, 0xDDEBC3, 0x7DA531),
        ];
        for (name, dark, ds, tint, accent) in extra {
            v.push(derive(name, dark, ds, tint, accent));
        }
        v.push(grassfield(false, &ACCENTS[0]));
        v.push(grassfield(true, &ACCENTS[0]));
        v.into_iter().map(Theme::complete).collect()
    })
}

pub fn get(i: usize) -> Theme {
    let a = all();
    a[i.min(a.len() - 1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_theme_numbers_keep_their_meaning() {
        assert_eq!(all().len(), 30);
        assert_eq!((all()[0].name, all()[27].name), ("Prairie", "Pistache"));
        assert!(!all()[GRASSFIELD_LIGHT].dark && all()[GRASSFIELD_DARK].dark);
        assert!(all()[GRASSFIELD_LIGHT..].iter().all(|t| t.name == "Grassfield"));
    }

    /// Grassfield's gate A2: 4.5:1 for texts, 3:1 for symbols, in every accent.
    #[test]
    fn grassfield_themes_can_be_read() {
        for a in &ACCENTS {
            for dark in [false, true] {
                let t = grassfield(dark, a);
                for (what, ink, ground) in [
                    ("text", t.text, t.editor_bg),
                    ("muted", t.muted, t.editor_bg),
                    ("sidebar", t.sidebar_text, t.sidebar_bg),
                    ("sidebar muted", t.sidebar_muted, t.sidebar_bg),
                    ("selected row", t.row_ink, t.row),
                    ("row of a window behind", t.sidebar_text, t.sidebar_selected),
                    ("accent text", t.accent_text, t.editor_bg),
                    ("tag", t.accent_text, t.tag_bg),
                    ("on accent", t.on_accent, t.accent),
                    ("text selected", t.text, t.selection),
                    ("highlighted", t.text, t.highlight_bg),
                ] {
                    let got = contrast(ink, ground);
                    assert!(got >= 4.5, "{what}, dark {dark}, accent {:06X}: {got:.2}", a.light);
                }
            }
        }
    }

    #[test]
    fn the_automatic_theme_follows_the_desktop() {
        let look = |dark| crate::system::Look { dark, ..Default::default() };
        assert!(!automatic(&look(None)).dark && !automatic(&look(Some(false))).dark);
        assert!(automatic(&look(Some(true))).dark);
        assert_eq!(nearest([0.12, 0.37, 0.8]).light, 0x1F5FCC);
        assert_eq!(nearest([0.33, 0.68, 0.44]).light, 0x27723F);
        let strong = automatic(&crate::system::Look { contrast: true, ..Default::default() });
        assert!(contrast(strong.muted, strong.editor_bg) > contrast(automatic(&look(None)).muted, strong.editor_bg));
    }
}
