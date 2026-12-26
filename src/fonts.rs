//! Finds system fonts at runtime (used by the window and by PDF / JPG export).

use std::path::PathBuf;
use std::sync::OnceLock;

/// The interface's fonts in Grassfield, variable (all weights in one file). `REGULAR` and
/// the others below are for other systems and for exported documents.
pub const INTER: &[&str] = &["InterVariable.ttf", "Inter[opsz,wght].ttf", "Inter-VariableFont_opsz,wght.ttf"];
pub const INTER_ITALIC: &[&str] =
    &["InterVariable-Italic.ttf", "Inter-Italic[opsz,wght].ttf", "Inter-Italic-VariableFont_opsz,wght.ttf"];
/// The headings' font; Grassfield installs it with its interface module.
pub const FRAUNCES: &[&str] =
    &["Fraunces-VF.ttf", "Fraunces[SOFT,WONK,opsz,wght].ttf", "Fraunces-VariableFont_SOFT,WONK,opsz,wght.ttf"];

pub const REGULAR: &[&str] =
    &["NotoSans-Regular.ttf", "LiberationSans-Regular.ttf", "DejaVuSans.ttf", "Arial.ttf", "arial.ttf", "segoeui.ttf"];
pub const BOLD: &[&str] = &[
    "NotoSans-Bold.ttf",
    "LiberationSans-Bold.ttf",
    "DejaVuSans-Bold.ttf",
    "Arial Bold.ttf",
    "arialbd.ttf",
    "segoeuib.ttf",
];
pub const ITALIC: &[&str] = &[
    "NotoSans-Italic.ttf",
    "LiberationSans-Italic.ttf",
    "DejaVuSans-Oblique.ttf",
    "Arial Italic.ttf",
    "ariali.ttf",
    "segoeuii.ttf",
];
pub const BOLD_ITALIC: &[&str] = &[
    "NotoSans-BoldItalic.ttf",
    "LiberationSans-BoldItalic.ttf",
    "DejaVuSans-BoldOblique.ttf",
    "Arial Bold Italic.ttf",
    "arialbi.ttf",
    "segoeuiz.ttf",
];
/// Fonts for symbols and for scripts the usual ones do not have, on the three systems.
const OTHER_SCRIPTS: &[&str] = &[
    "DejaVuSans.ttf",
    "NotoSansSymbols-Regular.ttf",
    "NotoSansSymbols2-Regular.ttf",
    "NotoSansMath-Regular.ttf",
    "NotoSansCJK-Regular.ttc",
    "NotoSansArabic-Regular.ttf",
    "NotoSansHebrew-Regular.ttf",
    "NotoSansDevanagari-Regular.ttf",
    "NotoSansThai-Regular.ttf",
    "Arial Unicode.ttf",
    "Apple Symbols.ttf",
    "seguisym.ttf",
    "msyh.ttc",
    "YuGothR.ttc",
    "malgun.ttf",
];
pub const SERIF: &[&str] =
    &["NotoSerif-Regular.ttf", "LiberationSerif-Regular.ttf", "DejaVuSerif.ttf", "Georgia.ttf", "georgia.ttf"];
pub const MONO: &[&str] = &[
    "NotoSansMono-Regular.ttf",
    "LiberationMono-Regular.ttf",
    "DejaVuSansMono.ttf",
    "consola.ttf",
    "Menlo.ttc",
    "Courier New.ttf",
];

/// Font folders on Linux, macOS and Windows.
fn font_dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = [
        "/usr/share/fonts/inter",
        "/usr/share/fonts/truetype/inter",
        "/usr/share/fonts/fraunces",
        "/usr/share/fonts/truetype/fraunces",
        "/usr/lib/qt6/qml/Grassfield/Ui/fonts",
        "/usr/share/fonts/noto",
        "/usr/share/fonts/noto-cjk",
        "/usr/share/fonts/opentype/noto",
        "/usr/share/fonts/liberation",
        "/usr/share/fonts/TTF",
        "/usr/share/fonts/truetype/noto",
        "/usr/share/fonts/truetype/liberation",
        "/usr/share/fonts/truetype/dejavu",
        "/usr/share/fonts/dejavu",
        "/usr/share/fonts/google-noto",
        "/usr/share/fonts/liberation-sans",
        "/usr/share/fonts/liberation-serif",
        "/usr/share/fonts/liberation-mono",
        "/System/Library/Fonts/Supplemental",
        "/System/Library/Fonts",
        "/Library/Fonts",
        "C:\\Windows\\Fonts",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    if let Ok(w) = std::env::var("WINDIR") {
        v.push(PathBuf::from(w).join("Fonts"));
    }
    if let Ok(l) = std::env::var("LOCALAPPDATA") {
        v.push(PathBuf::from(l).join("Microsoft").join("Windows").join("Fonts"));
    }
    if let Some(h) = dirs::home_dir() {
        v.push(h.join("Library").join("Fonts"));
        v.push(h.join(".local").join("share").join("fonts"));
    }
    v
}

pub fn find_font(names: &[&str]) -> Option<Vec<u8>> {
    let dirs = font_dirs();
    for name in names {
        for d in &dirs {
            let p = d.join(name);
            if let Ok(bytes) = std::fs::read(&p) {
                // only accept fonts the rasteriser can read
                if ab_glyph::FontRef::try_from_slice(&bytes).is_ok() {
                    return Some(bytes);
                }
            }
        }
    }
    None
}

/// Fonts for documents, by the numbers above, then those only used for the letters the first
/// ones do not have.
pub struct Face {
    pub bytes: &'static [u8],
    pub font: ab_glyph::FontRef<'static>,
    /// a plain TrueType font, that a PDF can hold as it is
    pub embed: bool,
}

pub const REGULAR_FACE: usize = 0;
pub const BOLD_FACE: usize = 1;
pub const ITALIC_FACE: usize = 2;
pub const BOLD_ITALIC_FACE: usize = 3;
pub const MONO_FACE: usize = 4;

/// The fonts of the exports. Those bundled with the window toolkit stand in for the ones
/// that are not installed, so every computer can export, emoji included.
pub fn doc_faces() -> &'static [Face] {
    static FACES: OnceLock<Vec<Face>> = OnceLock::new();
    FACES.get_or_init(|| {
        let face = |bytes: Vec<u8>| -> Option<Face> {
            // (kept for the life of the app, like the fonts of the window)
            let bytes: &'static [u8] = Vec::leak(bytes);
            let font = ab_glyph::FontRef::try_from_slice(bytes).ok()?;
            Some(Face { bytes, font, embed: bytes.starts_with(&[0, 1, 0, 0]) || bytes.starts_with(b"true") })
        };
        let bundled = |name: &str| bundled(name).to_vec();
        let regular = find_font(REGULAR).unwrap_or_else(|| bundled("Ubuntu-Light"));
        let bold = find_font(BOLD).unwrap_or_else(|| regular.clone());
        let italic = find_font(ITALIC).unwrap_or_else(|| regular.clone());
        let bold_italic = find_font(BOLD_ITALIC).unwrap_or_else(|| bold.clone());
        let mono = find_font(MONO).unwrap_or_else(|| bundled("Hack"));
        let mut faces: Vec<Face> = [regular, bold, italic, bold_italic, mono].into_iter().filter_map(face).collect();
        if faces.len() == 5 {
            let others = ["Ubuntu-Light", "NotoEmoji-Regular", "emoji-icon-font"].map(bundled);
            let system = OTHER_SCRIPTS.iter().filter_map(|n| find_font(&[n]));
            // (they are drawn letter by letter: few are used, and these files are large)
            faces.extend(others.into_iter().chain(system).filter_map(face).map(|f| Face { embed: false, ..f }));
        }
        faces
    })
}

/// A font that ships inside the window toolkit.
fn bundled(name: &str) -> &'static [u8] {
    static DEFS: OnceLock<eframe::egui::FontDefinitions> = OnceLock::new();
    let defs = DEFS.get_or_init(eframe::egui::FontDefinitions::default);
    defs.font_data.get(name).map(|d| (*d.font).as_ref()).unwrap_or_default()
}
