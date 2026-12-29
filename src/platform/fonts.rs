//! UI typefaces and the icon font.
//!
//! The default typeface is Salted Flutters Polaris Semibold for all text, embedded
//! in the executable: nothing is installed and no file is read for it. The weight is
//! the drawn Semibold font; nothing here emboldens a lighter one.
//! Google Sans stays behind it as the fallback for any glyph Polaris lacks, and is
//! the whole typeface when the user chooses "Windows". Icons come from the system
//! icon font (Segoe Fluent Icons on Windows 11, Segoe MDL2 Assets on Windows 10).

use crate::settings::Typeface;
use egui::{FontData, FontDefinitions, FontFamily};
use std::{path::PathBuf, sync::Arc};

pub const SEMIBOLD: &str = "semibold";
pub const ICONS: &str = "icons";

/// Embedded unmodified; its license (`assets/fonts/LICENSE.txt`) ships with every package.
pub(super) static POLARIS_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/SaltedFluttersPolaris-Semibold.otf");
static GOOGLE_SANS_REGULAR: &[u8] = include_bytes!("../../assets/fonts/GoogleSans-Regular.ttf");
static GOOGLE_SANS_SEMIBOLD: &[u8] = include_bytes!("../../assets/fonts/GoogleSans-SemiBold.ttf");

/// Fallback UI fonts and Windows icon font; icons may be missing on minimal installs.
#[derive(Default)]
pub(crate) struct SystemFonts {
    regular: Option<Vec<u8>>,
    semibold: Option<Vec<u8>>,
    icons: Option<Vec<u8>>,
}

impl SystemFonts {
    fn load() -> Self {
        let dir =
            std::env::var_os("WINDIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(r"C:\Windows")).join("Fonts");
        let read = |name: &str| std::fs::read(dir.join(name)).ok();
        Self {
            regular: Some(GOOGLE_SANS_REGULAR.to_vec()),
            semibold: Some(GOOGLE_SANS_SEMIBOLD.to_vec()),
            icons: read("SegoeIcons.ttf").or_else(|| read("segmdl2.ttf")),
        }
    }
}

/// Installs the fonts for `face`; returns whether an icon font is available.
pub fn install(ctx: &egui::Context, face: Typeface) -> bool {
    let (defs, has_icons) = definitions(face, SystemFonts::load());
    ctx.set_fonts(defs);
    if !has_icons {
        log::warn!("no Segoe icon font found; using text fallbacks");
    }
    has_icons
}

/// The font families for `face`. Each chain ends with egui's built-in fonts, so
/// text stays readable even if every preferred font is missing.
pub(crate) fn definitions(face: Typeface, system: SystemFonts) -> (FontDefinitions, bool) {
    let mut defs = FontDefinitions::default();
    let add = |defs: &mut FontDefinitions, key: &str, data: FontData| {
        defs.font_data.insert(key.into(), Arc::new(data));
        key.to_owned()
    };

    let mut semibold: Vec<String> = Vec::new();
    if face == Typeface::Polaris {
        semibold.push(add(&mut defs, "polaris-semibold", FontData::from_static(POLARIS_SEMIBOLD)));
    }
    // A missing glyph in a semibold run falls back to a semibold glyph first.
    if let Some(bytes) = system.semibold {
        semibold.push(add(&mut defs, "google-sans-sb", FontData::from_owned(bytes)));
    }
    let mut regular: Vec<String> = Vec::new();
    if let Some(bytes) = system.regular {
        regular.push(add(&mut defs, "google-sans", FontData::from_owned(bytes)));
    }
    regular.extend(defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default());

    let semibold_chain: Vec<String> = semibold.into_iter().chain(regular.iter().cloned()).collect();
    // Polaris sets every text in Semibold; the Windows typeface keeps its two weights.
    let proportional = if face == Typeface::Polaris { semibold_chain.clone() } else { regular };

    let has_icons = system.icons.is_some();
    let mut icon_chain = Vec::new();
    if let Some(bytes) = system.icons {
        icon_chain.push(add(&mut defs, ICONS, FontData::from_owned(bytes)));
    }
    icon_chain.extend(proportional.iter().cloned());

    defs.families.insert(FontFamily::Name(SEMIBOLD.into()), semibold_chain);
    defs.families.insert(FontFamily::Name(ICONS.into()), icon_chain);
    defs.families.insert(FontFamily::Proportional, proportional);
    (defs, has_icons)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::FontId;

    fn fake_system() -> SystemFonts {
        SystemFonts { regular: Some(vec![1]), semibold: Some(vec![2]), icons: Some(vec![3]) }
    }

    fn chain(defs: &FontDefinitions, family: FontFamily) -> Vec<&str> {
        defs.families[&family].iter().map(String::as_str).collect()
    }

    #[test]
    fn polaris_semibold_leads_every_text_chain_with_google_sans_and_the_builtin_fonts_behind_it() {
        let (defs, has_icons) = definitions(Typeface::Polaris, fake_system());
        assert!(has_icons);
        let text = chain(&defs, FontFamily::Proportional);
        assert_eq!(&text[..3], ["polaris-semibold", "google-sans-sb", "google-sans"]);
        assert!(text.len() > 3, "egui's built-in fonts stay as the last fallback: {text:?}");
        assert_eq!(text, chain(&defs, FontFamily::Name(SEMIBOLD.into())), "body copy and emphasis share one weight");
        let icons = chain(&defs, FontFamily::Name(ICONS.into()));
        assert_eq!(&icons[..2], ["icons", "polaris-semibold"], "icons first, text fallbacks behind");
    }

    /// One table of an OpenType file.
    fn table<'a>(font: &'a [u8], tag: &[u8; 4]) -> &'a [u8] {
        let long = |at: usize| u32::from_be_bytes(font[at..at + 4].try_into().unwrap()) as usize;
        let count = usize::from(u16::from_be_bytes([font[4], font[5]]));
        let record = (0..count).map(|i| 12 + 16 * i).find(|&at| &font[at..at + 4] == tag).expect("the table exists");
        &font[long(record + 8)..][..long(record + 12)]
    }

    #[test]
    fn the_default_typeface_is_a_drawn_semibold_and_not_a_synthetic_one() {
        let os2 = table(POLARIS_SEMIBOLD, b"OS/2");
        assert_eq!(u16::from_be_bytes([os2[4], os2[5]]), 600, "usWeightClass");
        let name = table(POLARIS_SEMIBOLD, b"name");
        let short = |at: usize| usize::from(u16::from_be_bytes([name[at], name[at + 1]]));
        let windows_name = |id: usize| {
            let at = (0..short(2)).map(|i| 6 + 12 * i).find(|&at| short(at) == 3 && short(at + 6) == id)?;
            let raw = &name[short(4) + short(at + 10)..][..short(at + 8)];
            Some(
                String::from_utf16(&raw.chunks(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>())
                    .unwrap(),
            )
        };
        assert_eq!(windows_name(4).as_deref(), Some("Salted Flutters Polaris Semibold"));
    }

    #[test]
    fn the_windows_typeface_leaves_polaris_out_entirely() {
        let (defs, _) = definitions(Typeface::System, fake_system());
        assert!(!defs.font_data.keys().any(|k| k.starts_with("polaris")));
        assert_eq!(&chain(&defs, FontFamily::Proportional)[..1], ["google-sans"]);
        assert_eq!(&chain(&defs, FontFamily::Name(SEMIBOLD.into()))[..2], ["google-sans-sb", "google-sans"]);
    }

    #[test]
    fn missing_system_fonts_fall_back_to_the_builtin_ones_and_report_no_icons() {
        let (defs, has_icons) = definitions(Typeface::Polaris, SystemFonts::default());
        assert!(!has_icons);
        assert_eq!(&chain(&defs, FontFamily::Proportional)[..1], ["polaris-semibold"]);
        let (defs, _) = definitions(Typeface::System, SystemFonts::default());
        let builtin = FontDefinitions::default().families[&FontFamily::Proportional].clone();
        assert_eq!(defs.families[&FontFamily::Proportional], builtin, "nothing but egui's fonts remains");
    }

    #[test]
    fn the_embedded_fonts_are_opentype_files_that_keep_the_required_notice() {
        let notice = "Salted Flutters Polaris - Created by ppoolar";
        assert_eq!(&POLARIS_SEMIBOLD[..4], b"OTTO", "not a CFF OpenType file");
        let found = |needle: Vec<u8>| POLARIS_SEMIBOLD.windows(needle.len()).any(|w| w == needle.as_slice());
        assert!(
            found(notice.as_bytes().to_vec()) || found(notice.encode_utf16().flat_map(u16::to_be_bytes).collect()),
            "the font lost the metadata line its license requires"
        );
        for (name, bytes) in
            [("GoogleSans-Regular", GOOGLE_SANS_REGULAR), ("GoogleSans-SemiBold", GOOGLE_SANS_SEMIBOLD)]
        {
            assert_eq!(&bytes[..4], &[0x00, 0x01, 0x00, 0x00], "{name} is not a TrueType font file");
        }
        let license = include_str!("../../assets/fonts/LICENSE.txt");
        assert!(license.starts_with("SALTED FLUTTERS POLARIS FONT LICENSE"), "the license text was altered");
    }

    /// What the interface draws, per script: Portuguese, currency, punctuation and symbols.
    const SAMPLE: &str = "Configuração de áudio — Ação, são, coração, você, ônibus, pingüim \u{c0}\u{c1}\u{c2}\u{c3}\u{c7}\u{c9}\u{ca}\u{cd}\u{d3}\u{d4}\u{d5}\u{da}\u{dc} \
        R$ 1.234,56 € £ ¥ ¢ 0123456789 100% “aspas” ‘simples’ «» ¿¡ … · • – ← → ↑ ↓ ✓ @#&/|~";

    #[test]
    fn polaris_covers_the_interface_text_and_is_the_font_actually_used() {
        let width_of = |face: Typeface| {
            let ctx = egui::Context::default();
            install(&ctx, face);
            let mut result = None;
            for _ in 0..3 {
                let output = ctx.run_ui(egui::RawInput::default(), |ui| {
                    let regular = FontId::proportional(14.0);
                    let semibold = FontId::new(14.0, FontFamily::Name(SEMIBOLD.into()));
                    let (covered_regular, covered_semibold) =
                        ui.ctx().fonts_mut(|f| (f.has_glyphs(&regular, SAMPLE), f.has_glyphs(&semibold, SAMPLE)));
                    let galley = ui.painter().layout_no_wrap(SAMPLE.to_owned(), regular, egui::Color32::WHITE);
                    result = Some((covered_regular, covered_semibold, galley.size().x));
                });
                output.drop_without_applying_deltas();
            }
            result.expect("a frame ran")
        };
        let (regular, semibold, polaris_width) = width_of(Typeface::Polaris);
        assert!(regular && semibold, "a glyph the interface uses is missing from the Polaris chains");
        let (_, _, system_width) = width_of(Typeface::System);
        assert!(polaris_width > 100.0);
        assert!(
            (polaris_width - system_width).abs() > 1.0,
            "both typefaces laid out identically ({polaris_width}); Polaris is not being used"
        );
    }
}
