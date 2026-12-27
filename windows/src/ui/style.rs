//! Fonts and egui colors from the theme. JetBrains Mono ships inside agterm (OFL, see
//! assets/fonts); Windows' own Segoe UI is used for tab titles and Segoe UI Symbol as a fallback
//! for symbols the mono font lacks, when present.

use crate::theme::Palette;
use egui::{FontData, FontDefinitions, FontFamily, Stroke, Visuals};
use std::sync::Arc;

const MONO: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono-Regular.ttf");
const MONO_BOLD: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono-Bold.ttf");

fn system_font(paths: &[&str]) -> Option<Vec<u8>> {
    paths.iter().find_map(|p| std::fs::read(p).ok())
}

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert("jbm".into(), Arc::new(FontData::from_static(MONO)));
    fonts.font_data.insert("jbm-bold".into(), Arc::new(FontData::from_static(MONO_BOLD)));
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let mut fallbacks: Vec<String> = fonts.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    // Fallbacks for symbols agents draw (⎿ ⏺ ✻ …): Cascadia Mono and Segoe UI Symbol on Windows,
    // Apple Symbols on macOS.
    let candidates = [
        format!("{windir}\\Fonts\\CascadiaMono.ttf"),
        format!("{windir}\\Fonts\\seguisym.ttf"),
        "/System/Library/Fonts/Apple Symbols.ttf".to_string(),
    ];
    for (i, path) in candidates.iter().enumerate() {
        if let Some(data) = system_font(&[path]) {
            let name = format!("fallback-{i}");
            fonts.font_data.insert(name.clone(), Arc::new(FontData::from_owned(data)));
            fallbacks.push(name);
        }
    }
    if let Some(ui) = system_font(&[&format!("{windir}\\Fonts\\segoeui.ttf")]) {
        fonts.font_data.insert("ui".into(), Arc::new(FontData::from_owned(ui)));
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "ui".into());
    }
    if let Some(ui) = system_font(&[&format!("{windir}\\Fonts\\seguisb.ttf")]) {
        fonts.font_data.insert("ui-semibold".into(), Arc::new(FontData::from_owned(ui)));
    }
    let semibold = if fonts.font_data.contains_key("ui-semibold") { "ui-semibold" } else { "jbm-bold" };
    let proportional = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    fonts.families.insert(FontFamily::Name("ui-strong".into()), [vec![semibold.to_string()], proportional].concat());
    fonts.families.insert(FontFamily::Name("mono".into()), [vec!["jbm".to_string()], fallbacks.clone()].concat());
    fonts.families.insert(FontFamily::Name("mono-bold".into()), [vec!["jbm-bold".to_string(), "jbm".into()], fallbacks].concat());
    fonts.families.entry(FontFamily::Monospace).or_default().insert(0, "jbm".into());
    ctx.set_fonts(fonts.clone());
    // These are tens of megabytes, so the window doesn't wait for them.
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        if add_east_asian(&mut fonts, &windir) {
            ctx.set_fonts(fonts);
            ctx.request_repaint();
        }
    });
}

/// Chinese and Japanese, then Korean, after every other font; false when none is installed.
fn add_east_asian(fonts: &mut FontDefinitions, windir: &str) -> bool {
    let candidates = [
        ("cjk", format!("{windir}\\Fonts\\msyh.ttc"), "/System/Library/Fonts/Hiragino Sans GB.ttc"),
        ("korean", format!("{windir}\\Fonts\\malgun.ttf"), "/System/Library/Fonts/AppleSDGothicNeo.ttc"),
    ];
    let mut found = false;
    for (name, windows, mac) in candidates {
        let Some(data) = system_font(&[&windows, mac]) else { continue };
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_owned(data)));
        fonts.families.values_mut().for_each(|family| family.push(name.into()));
        found = true;
    }
    found
}

pub fn apply(ctx: &egui::Context, p: &Palette) {
    let mut v = if p.is_dark { Visuals::dark() } else { Visuals::light() };
    let chrome = p.chrome().color();
    let bg = p.bg.color();
    let fg = p.fg.color();
    v.panel_fill = chrome;
    v.window_fill = bg;
    v.extreme_bg_color = bg;
    v.faint_bg_color = p.hover();
    v.override_text_color = Some(fg);
    v.window_stroke = Stroke::new(1.0, p.border());
    v.selection.bg_fill = p.selection();
    v.selection.stroke = Stroke::new(1.0, fg);
    v.hyperlink_color = p.accent.color();
    v.window_corner_radius = 6.0.into();
    v.menu_corner_radius = 6.0.into();
    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = 4.0.into();
        w.fg_stroke = Stroke::new(1.0, fg);
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.border());
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.fg2());
    v.widgets.inactive.weak_bg_fill = p.hover();
    v.widgets.inactive.bg_fill = p.hover();
    v.widgets.hovered.weak_bg_fill = p.fg.over(p.chrome(), 0.10);
    v.widgets.active.weak_bg_fill = p.fg.over(p.chrome(), 0.14);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.button_padding = egui::vec2(9.0, 4.0);
        s.spacing.interact_size.y = 24.0;
        s.spacing.menu_margin = egui::Margin::same(6);
    });
    // Windows draws the title bar in the same light or dark.
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if p.is_dark { egui::SystemTheme::Dark } else { egui::SystemTheme::Light }));
}

/// The frame of things that float over the terminal: the palette, search and settings.
pub fn popup(p: &Palette) -> egui::Frame {
    let shadow = egui::Shadow { offset: [0, 6], blur: 24, spread: 0, color: egui::Color32::from_black_alpha(if p.is_dark { 120 } else { 40 }) };
    egui::Frame::new().fill(p.chrome().color()).stroke(Stroke::new(1.0, p.fg.over(p.chrome(), 0.16))).corner_radius(6.0).shadow(shadow)
}
