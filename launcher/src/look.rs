//! What everything looks like: the colors and letters of the game and its website.

use egui::{Color32, Context, FontData, FontDefinitions, FontFamily, FontId, Stroke};
use std::sync::Arc;

pub const SPACE: Color32 = Color32::from_rgb(0x05, 0x06, 0x09);
pub const SIDE: Color32 = Color32::from_rgb(0x0d, 0x0f, 0x13);
pub const WHITE: Color32 = Color32::from_rgb(0xf0, 0xf0, 0xeb);
pub const GRAY: Color32 = Color32::from_rgb(0x96, 0x9b, 0x9e);
pub const BUTTON: Color32 = Color32::from_rgb(0x22, 0x26, 0x2b);
pub const POINTED_AT: Color32 = Color32::from_rgb(0x46, 0x50, 0x3c);
pub const YELLOW: Color32 = Color32::from_rgb(0xff, 0xd6, 0x6e);
pub const RED: Color32 = Color32::from_rgb(0xff, 0x8f, 0x7a);

const GAME: &str = "taiga";

pub fn set(context: &Context) {
    let mut fonts = FontDefinitions::empty();
    // Each is for the letters that those before it don't have.
    let all = [
        (GAME, include_bytes!("../font.ttf").as_slice()),
        ("plain", epaint_default_fonts::UBUNTU_LIGHT),
        ("symbols", epaint_default_fonts::NOTO_EMOJI_REGULAR),
    ];
    let names = all.map(|(name, _)| name.to_string());
    for (name, font) in all {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(font)));
    }
    fonts.families.insert(FontFamily::Proportional, names[1..].to_vec());
    fonts.families.insert(FontFamily::Monospace, names[1..].to_vec());
    fonts.families.insert(FontFamily::Name(GAME.into()), names.to_vec());
    context.set_fonts(fonts);
    context.set_theme(egui::Theme::Dark);
    context.all_styles_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.scroll = egui::style::ScrollStyle::floating();
        let look = &mut style.visuals;
        look.panel_fill = SPACE;
        look.extreme_bg_color = SPACE;
        look.override_text_color = Some(WHITE);
        look.hyperlink_color = YELLOW;
        look.selection.bg_fill = POINTED_AT;
        look.selection.stroke = Stroke::new(1.0, YELLOW);
        look.text_cursor.stroke = Stroke::new(2.0, YELLOW);
        for state in [&mut look.widgets.inactive, &mut look.widgets.hovered, &mut look.widgets.active] {
            state.corner_radius = 0.into();
        }
    });
}

/// The game's letters, each of whose dots is about this big. It's a whole number of the screen's pixels, or some dots would
/// be wider than others.
pub fn dots(context: &Context, size: f32) -> FontId {
    let scale = context.pixels_per_point();
    let dot = (size * scale + 0.01).floor().max(1.0) / scale;
    FontId::new(8.0 * dot, FontFamily::Name(GAME.into()))
}

/// For longer texts.
pub fn plain(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}
