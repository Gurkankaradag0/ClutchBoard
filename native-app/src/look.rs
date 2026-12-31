//! fastframe-ui's shadcn look in the app's colours, so its buttons, pickers, inputs, dialogs,
//! menus, tooltips and notifications share the shadcn/ui styling.

use crate::theme::*;
use egui::Color32;
use fastframe_ui::{BaseColors, Colors, ControlSizes, Fill, Look, PerSize, Theme};

fn fill(background: Color32, hover: Color32, foreground: Color32) -> Fill {
    Fill { background, hover, active: hover, foreground }
}

fn colors(popover: Color32) -> Colors {
    let mut colors = Colors::from_base(
        "ClutchBoard",
        true,
        &BaseColors {
            window: BACKGROUND,
            panel: CARD,
            surface: SECONDARY,
            surface_hover: ACCENT,
            surface_active: ACCENT,
            outline: BORDER,
            text: FOREGROUND,
            secondary: MUTED_FOREGROUND,
            accent: PRIMARY,
            accent_hover: alpha(PRIMARY, 0.9),
            on_accent: PRIMARY_FOREGROUND,
            danger: DESTRUCTIVE,
            warning: GOLD,
            popover,
            scrim: Color32::from_black_alpha(128),
        },
    );
    colors.input = INPUT;
    colors.ring = alpha(RING, 0.5);
    colors.caret = FOREGROUND;
    colors.selection = alpha(PRIMARY, 0.45);
    colors.muted = MUTED;
    colors.muted_foreground = MUTED_FOREGROUND;
    colors.accent = ACCENT;
    colors.accent_foreground = ACCENT_FOREGROUND;
    colors.popover_foreground = FOREGROUND;
    colors.primary = fill(PRIMARY, alpha(PRIMARY, 0.9), PRIMARY_FOREGROUND);
    colors.secondary = fill(SECONDARY, alpha(SECONDARY, 0.8), SECONDARY_FOREGROUND);
    // `dark:bg-destructive/60`, white text.
    colors.danger = fill(alpha(DESTRUCTIVE, 0.6), alpha(DESTRUCTIVE, 0.9), Color32::WHITE);
    colors.success = fill(WIN, WIN, BACKGROUND);
    colors.warning = fill(GOLD, GOLD, BACKGROUND);
    // The default button is shadcn's dark `outline`.
    colors.button.default = fill(alpha(INPUT, 0.3), alpha(INPUT, 0.5), FOREGROUND);
    colors.button.primary = colors.primary;
    colors.button.secondary = colors.secondary;
    colors.button.danger = colors.danger;
    colors.scrollbar.thumb = SCROLLBAR;
    colors
}

/// Heights h-6, h-8, h-9, h-10 and their paddings, text and icon sizes.
pub const CONTROL_HEIGHTS: [f32; 4] = [24.0, 32.0, 36.0, 40.0];

pub fn look() -> Look {
    styled(POPOVER)
}

/// shadcn's `DialogContent` is `bg-background`; fastframe draws a dialog in its popover colour.
pub fn dialog_look() -> Look {
    styled(BACKGROUND)
}

fn styled(popover: Color32) -> Look {
    Look::shadcn().named("ClutchBoard").with_theme(Theme::uniform("ClutchBoard", colors(popover))).with_shape(|shape| {
        shape.radius = RADIUS;
        shape.radius_lg = RADIUS_LG;
        let [xs, sm, md, lg] = CONTROL_HEIGHTS;
        shape.controls = ControlSizes {
            heights: PerSize::new(xs, sm, md, lg),
            paddings: PerSize::new(8.0, 12.0, 16.0, 24.0),
            text_sizes: PerSize::new(12.0, 14.0, 14.0, 14.0),
            icon_sizes: PerSize::new(12.0, 16.0, 16.0, 16.0),
            gaps: PerSize::new(4.0, 6.0, 8.0, 8.0),
        };
        // shadcn tooltip: px-3 py-1.5; select and menu rows py-1.5 px-2.
        let menu = &mut shape.metrics.menu;
        menu.row_height = 32.0;
        menu.padding = 4.0;
        menu.inset = 8.0;
        menu.icon = 16.0;
        menu.icon_gap = 8.0;
    })
}

/// egui's own visuals and spacing: dark, the app's colours and thin scrollbars.
pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::ThemePreference::Dark);
    fastframe_ui::set_look(ctx, look());
    ctx.all_styles_mut(|style| {
        let visuals = &mut style.visuals;
        visuals.panel_fill = BACKGROUND;
        visuals.window_fill = POPOVER;
        visuals.extreme_bg_color = BACKGROUND;
        visuals.override_text_color = None;
        visuals.selection.bg_fill = alpha(PRIMARY, 0.45);
        visuals.text_cursor.stroke = egui::Stroke::new(1.0, FOREGROUND);
        visuals.widgets.noninteractive.fg_stroke.color = FOREGROUND;
        // `scrollbar-width: thin`, transparent track.
        let mut scroll = egui::style::ScrollStyle::solid();
        scroll.bar_width = 8.0;
        scroll.bar_inner_margin = 1.0;
        scroll.bar_outer_margin = 1.0;
        // The bar takes its 10px from the content, as Chromium's does.
        scroll.floating = false;
        scroll.foreground_color = false;
        scroll.dormant_background_opacity = 0.0;
        scroll.active_background_opacity = 0.0;
        scroll.interact_background_opacity = 0.0;
        scroll.dormant_handle_opacity = 1.0;
        scroll.active_handle_opacity = 1.0;
        scroll.interact_handle_opacity = 1.0;
        style.spacing.scroll = scroll;
        style.visuals.widgets.inactive.bg_fill = SCROLLBAR;
        style.visuals.widgets.hovered.bg_fill = SCROLLBAR_HOVER;
        style.visuals.widgets.active.bg_fill = SCROLLBAR_HOVER;
        style.interaction.selectable_labels = false;
    });
}
