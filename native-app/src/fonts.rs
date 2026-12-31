//! The app's faces: Barlow (body, tabular digits) and Chakra Petch (display), with Segoe UI and
//! the installed faces of every other script behind them (player names use any script).

use egui::{FontData, FontDefinitions, FontFamily};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Family {
    #[default]
    Sans,
    SansMedium,
    SansSemibold,
    DisplayMedium,
    DisplaySemibold,
    DisplayBold,
}

impl Family {
    pub const ALL: [Family; 6] = [Family::Sans, Family::SansMedium, Family::SansSemibold, Family::DisplayMedium, Family::DisplaySemibold, Family::DisplayBold];

    fn name(self) -> &'static str {
        match self {
            Family::Sans => "sans",
            Family::SansMedium => "sans-medium",
            Family::SansSemibold => "sans-semibold",
            Family::DisplayMedium => "display-medium",
            Family::DisplaySemibold => "display-semibold",
            Family::DisplayBold => "display-bold",
        }
    }

    fn data(self) -> &'static [u8] {
        match self {
            Family::Sans => include_bytes!("../assets/fonts/barlow-400.ttf"),
            Family::SansMedium => include_bytes!("../assets/fonts/barlow-500.ttf"),
            Family::SansSemibold => include_bytes!("../assets/fonts/barlow-600.ttf"),
            Family::DisplayMedium => include_bytes!("../assets/fonts/chakra-petch-500.ttf"),
            Family::DisplaySemibold => include_bytes!("../assets/fonts/chakra-petch-600.ttf"),
            Family::DisplayBold => include_bytes!("../assets/fonts/chakra-petch-700.ttf"),
        }
    }

    pub fn family(self) -> FontFamily {
        match self {
            Family::Sans => FontFamily::Proportional,
            other => FontFamily::Name(other.name().into()),
        }
    }

    pub fn id(self, size: f32) -> egui::FontId {
        egui::FontId::new(size, self.family())
    }
}

/// A font file of the Windows fonts folder, for what Barlow lacks (Cyrillic, Greek, arrows).
fn windows_face(file: &str) -> Option<Vec<u8>> {
    let windows = std::env::var_os("SystemRoot")?;
    std::fs::read(std::path::Path::new(&windows).join("Fonts").join(file)).ok()
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut shared = Vec::new();
    let segoe = |name: &str, file: &str, fonts: &mut FontDefinitions| {
        windows_face(file).map(|data| {
            fonts.font_data.insert(name.to_owned(), Arc::new(FontData::from_owned(data)));
            name.to_owned()
        })
    };
    let segoe_regular = segoe("segoe", "segoeui.ttf", &mut fonts);
    let segoe_bold = segoe("segoe-semibold", "seguisb.ttf", &mut fonts);
    // egui's own fonts (and emoji) stay behind, then one installed face per other script.
    let default_chain = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for fallback in fastframe_fonts::system::fallbacks() {
        let mut data = FontData::from_static(fallback.bytes);
        data.index = fallback.index;
        data.tweak.scale = fallback.scale;
        fonts.font_data.insert(fallback.name.clone(), Arc::new(data));
        shared.push(fallback.name.clone());
    }
    for family in Family::ALL {
        fonts.font_data.insert(family.name().to_owned(), Arc::new(FontData::from_static(family.data())));
        let mut chain = vec![family.name().to_owned()];
        let system = if family == Family::Sans { segoe_regular.clone() } else { segoe_bold.clone().or_else(|| segoe_regular.clone()) };
        chain.extend(system);
        chain.extend(default_chain.iter().cloned());
        chain.extend(shared.iter().cloned());
        fonts.families.insert(family.family(), chain);
    }
    let rendering = fastframe_text::detect();
    rendering.apply_to(&mut fonts);
    ctx.set_fonts(fonts);
    ctx.all_styles_mut(|style| rendering.apply_to_visuals(&mut style.visuals));
}
