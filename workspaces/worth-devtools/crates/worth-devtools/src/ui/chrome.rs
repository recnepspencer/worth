//! The Chrome DevTools dark theme, scoped to the dock: the app's own theme,
//! both egui styles and its theme preference are restored after drawing.
use std::sync::Arc;

use spenstar_ui::egui::{self, Color32, Context, Style};
use spenstar_ui::theme::{Accent, Mode};
use spenstar_ui::Theme;

/// Chrome DevTools dark: canvas, panels, lines, text and the link accent.
pub const BACKGROUND: Color32 = Color32::from_rgb(0x20, 0x21, 0x24);
pub const SURFACE: Color32 = Color32::from_rgb(0x29, 0x2a, 0x2d);
pub const BORDER: Color32 = Color32::from_rgb(0x3c, 0x40, 0x43);
pub const TEXT: Color32 = Color32::from_rgb(0xe8, 0xea, 0xed);
pub const MUTED: Color32 = Color32::from_rgb(0x9a, 0xa0, 0xa6);
pub const ACCENT: Color32 = Color32::from_rgb(0x8a, 0xb4, 0xf8);
pub const AMBER: Color32 = Color32::from_rgb(0xfd, 0xd6, 0x63);
pub const GREEN: Color32 = Color32::from_rgb(0x81, 0xc9, 0x95);
pub const RED: Color32 = Color32::from_rgb(0xf2, 0x8b, 0x82);

/// The theme every DevTools widget reads while the dock draws.
pub fn devtools_theme() -> Theme {
    let mut theme = Theme::new(Mode::Dark, Accent::Custom(ACCENT));
    let c = &mut theme.colors;
    c.background = BACKGROUND;
    c.surface = SURFACE;
    c.surface_elevated = SURFACE;
    c.surface_subtle = BACKGROUND;
    c.surface_secondary = Color32::from_rgb(0x30, 0x31, 0x34);
    c.border = BORDER;
    c.border_subtle = BORDER;
    c.divider = BORDER;
    c.text_primary = TEXT;
    c.text_secondary = Color32::from_rgb(0xbd, 0xc1, 0xc6);
    c.text_muted = MUTED;
    c.accent.ring = ACCENT;
    c.warning.ring = AMBER;
    c.success.ring = GREEN;
    c.danger.ring = RED;
    theme
}

/// Everything [`Theme::apply`] overwrites, as the app had it.
struct Saved {
    theme: Theme,
    dark: Arc<Style>,
    light: Arc<Style>,
    preference: egui::ThemePreference,
}

/// Draws `body` under the DevTools theme, then restores the app's.
pub fn scoped<R>(ctx: &Context, body: impl FnOnce() -> R) -> R {
    let saved = Saved {
        theme: Theme::current(ctx),
        dark: ctx.style_of(egui::Theme::Dark),
        light: ctx.style_of(egui::Theme::Light),
        preference: ctx.options(|o| o.theme_preference),
    };
    devtools_theme().apply(ctx);
    let out = body();
    saved.theme.apply(ctx);
    ctx.set_style_of(egui::Theme::Dark, (*saved.dark).clone());
    ctx.set_style_of(egui::Theme::Light, (*saved.light).clone());
    ctx.set_theme(saved.preference);
    out
}
