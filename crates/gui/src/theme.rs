//! Colors, fonts and style: grey everywhere, light or dark.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, Theme,
};

pub const WINDOW_RADIUS: u8 = 22;
pub const CARD_RADIUS: u8 = 18;
pub const AREA_RADIUS: u8 = 12;

#[derive(Clone, Copy)]
pub struct Palette {
    pub back: Color32,
    pub outline: Color32,
    pub card: Color32,
    pub area: Color32,
    pub button: Color32,
    pub hover: Color32,
    pub line: Color32,
    pub text: Color32,
    pub soft: Color32,
    pub pale: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub on_accent: Color32,
    pub selection: Color32,
    pub error: Color32,
}

const fn grey(v: u8) -> Color32 {
    Color32::from_rgb(v, v, v.saturating_add(3))
}

pub fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            back: grey(44),
            outline: grey(70),
            card: grey(55),
            area: grey(63),
            button: grey(72),
            hover: grey(86),
            line: grey(80),
            text: grey(232),
            soft: grey(176),
            pale: grey(134),
            accent: grey(226),
            accent_hover: grey(250),
            on_accent: grey(34),
            selection: grey(104),
            error: Color32::from_rgb(242, 170, 166),
        }
    } else {
        Palette {
            back: grey(218),
            outline: grey(196),
            card: grey(232),
            area: grey(244),
            button: grey(246),
            hover: grey(252),
            line: grey(214),
            text: grey(38),
            soft: grey(92),
            pale: grey(134),
            accent: grey(62),
            accent_hover: grey(88),
            on_accent: grey(248),
            selection: grey(200),
            error: Color32::from_rgb(150, 44, 44),
        }
    }
}

pub fn font(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

/// Windows fonts (Segoe UI); those of egui take over where they are missing.
pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let folder = std::env::var_os("WINDIR")
        .map_or_else(|| "C:/Windows".into(), std::path::PathBuf::from)
        .join("Fonts");
    let mut load = |name: &str, file: &str| match std::fs::read(folder.join(file)) {
        Ok(bytes) => {
            fonts
                .font_data
                .insert(name.to_owned(), Arc::new(FontData::from_owned(bytes)));
            true
        }
        Err(_) => false,
    };
    let text = load("segoe", "segoeui.ttf");
    let strong = load("segoe_bold", "seguisb.ttf");
    let symbols = load("symbols", "seguisym.ttf");
    let base = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let prepare = |head: &[(&str, bool)]| {
        let mut list: Vec<String> = head
            .iter()
            .filter(|(_, found)| *found)
            .map(|(name, _)| (*name).to_owned())
            .collect();
        list.extend(base.clone());
        if symbols {
            list.push("symbols".to_owned());
        }
        list
    };
    let regular = prepare(&[("segoe", text)]);
    let heavy = prepare(&[("segoe_bold", strong), ("segoe", text)]);
    fonts.families.insert(FontFamily::Proportional, regular);
    fonts
        .families
        .insert(FontFamily::Name("bold".into()), heavy);
    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &egui::Context, dark: bool) {
    let p = palette(dark);
    ctx.set_theme(if dark { Theme::Dark } else { Theme::Light });
    ctx.all_styles_mut(|style| {
        style.animation_time = 0.12;
        style.interaction.selectable_labels = false;
        style.spacing.scroll = egui::style::ScrollStyle::thin();
        let v = &mut style.visuals;
        v.override_text_color = Some(p.text);
        v.selection.bg_fill = p.selection;
        v.selection.stroke = Stroke::new(1.0, p.text);
        v.extreme_bg_color = p.area;
        v.panel_fill = p.back;
        v.window_fill = p.area;
        v.window_stroke = Stroke::new(1.0, p.outline);
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = CornerRadius::same(8);
        }
        v.widgets.inactive.bg_fill = p.pale;
        v.widgets.hovered.bg_fill = p.soft;
        v.widgets.active.bg_fill = p.soft;
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.outline);
    });
}
