use egui::{Color32, CornerRadius, Frame, Margin, Shadow, Stroke, Vec2, Visuals};

use saier_studio::theme::ThemeSpec;

/// Resolved `egui` palette tokens derived from a [`ThemeSpec`].
///
/// Borders are split into four opaque semantic tiers so panels, cards, controls,
/// and active/focus outlines never mix alpha values or bleed the underlying GPU clear color.
pub(crate) struct ThemePalette {
    pub(crate) is_dark: bool,
    pub(crate) panel_bg: Color32,
    pub(crate) toolbar_bg: Color32,
    pub(crate) control_bg: Color32,
    pub(crate) control_hover: Color32,
    pub(crate) surface_elevated: Color32,
    pub(crate) menu_bg: Color32,
    pub(crate) well_bg: Color32,
    /// Opaque separator line for panel edges and `ui.separator()`.
    pub(crate) divider: Color32,
    /// Opaque subtle border for non-interactive cards, wells, swatches, and preview boxes.
    pub(crate) border_subtle: Color32,
    /// Opaque unified static border for interactive buttons, tabs, inputs, and popovers.
    pub(crate) border_control: Color32,
    /// Opaque unified hover border for interactive controls.
    pub(crate) border_control_hover: Color32,
    pub(crate) ghost_hover: Color32,
    pub(crate) text_primary: Color32,
    pub(crate) text_muted: Color32,
    pub(crate) accent: Color32,
    pub(crate) accent_fill: Color32,
    pub(crate) canvas_backdrop: Color32,
    pub(crate) danger: Color32,
    pub(crate) success: Color32,
    #[allow(dead_code)]
    pub(crate) warning: Color32,
    pub(crate) recording: Color32,
    pub(crate) on_accent: Color32,
    pub(crate) panel_radius: u8,
    pub(crate) control_radius: u8,
    pub(crate) shadow: Shadow,
    pub(crate) popup_shadow: Shadow,
    pub(crate) control_shadow: Shadow,
}

#[inline]
pub(crate) fn c32(c: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3])
}

/// Returns the egui accent color for a [`ThemeSpec`].
#[must_use]
pub fn theme_accent_color(spec: &ThemeSpec) -> Color32 {
    c32(spec.accent)
}

impl ThemePalette {
    pub(crate) fn from_spec(spec: &ThemeSpec) -> Self {
        let [pr, pg, pb, _] = spec.panel_bg;
        let surface_elevated = if spec.is_dark {
            Color32::from_rgb(
                pr.saturating_add(5),
                pg.saturating_add(5),
                pb.saturating_add(5),
            )
        } else {
            Color32::from_rgb(
                pr.saturating_add(5),
                pg.saturating_add(4),
                pb.saturating_add(4),
            )
        };
        let menu_bg = if spec.is_dark {
            surface_elevated
        } else {
            Color32::from_rgb(
                pr.saturating_add(((255u16 - u16::from(pr)) * 3 / 4) as u8),
                pg.saturating_add(((255u16 - u16::from(pg)) * 3 / 4) as u8),
                pb.saturating_add(((255u16 - u16::from(pb)) * 3 / 4) as u8),
            )
        };
        let well_bg = if spec.is_dark {
            Color32::from_rgb(
                pr.saturating_sub(4),
                pg.saturating_sub(4),
                pb.saturating_sub(4),
            )
        } else {
            Color32::from_rgb(
                pr.saturating_sub(16),
                pg.saturating_sub(16),
                pb.saturating_sub(13),
            )
        };
        let divider = c32(spec.divider_color());
        let border_subtle = c32(spec.border_subtle_color());
        let border_control = c32(spec.border_control_color());
        let border_control_hover = c32(spec.border_control_hover_color());
        let ghost_hover = if spec.is_dark {
            Color32::from_rgba_unmultiplied(255, 255, 255, 18)
        } else {
            Color32::from_rgba_unmultiplied(18, 20, 26, 16)
        };
        let control_shadow = if spec.is_dark {
            Shadow::NONE
        } else {
            Shadow {
                offset: [0, 1],
                blur: 2,
                spread: 0,
                color: Color32::from_rgba_unmultiplied(18, 20, 26, 18),
            }
        };
        let popup_shadow = Shadow {
            offset: [0, 8],
            blur: spec.shadow_blur.max(20),
            spread: 0,
            color: c32(spec.shadow_color),
        };
        let (danger, success, warning, recording) = if spec.is_dark {
            (
                Color32::from_rgb(0xf8, 0x71, 0x71),
                Color32::from_rgb(0x4a, 0xde, 0x80),
                Color32::from_rgb(0xfb, 0xbf, 0x24),
                Color32::from_rgb(0xff, 0x6b, 0x4a),
            )
        } else {
            (
                Color32::from_rgb(0xdc, 0x26, 0x26),
                Color32::from_rgb(0x16, 0xa3, 0x4a),
                Color32::from_rgb(0xd9, 0x77, 0x06),
                Color32::from_rgb(0xea, 0x43, 0x26),
            )
        };
        Self {
            is_dark: spec.is_dark,
            panel_bg: c32(spec.panel_bg),
            toolbar_bg: c32(spec.toolbar_bg),
            control_bg: c32(spec.control_bg),
            control_hover: c32(spec.control_hover),
            surface_elevated,
            menu_bg,
            well_bg,
            divider,
            border_subtle,
            border_control,
            border_control_hover,
            ghost_hover,
            text_primary: c32(spec.text_primary),
            text_muted: c32(spec.text_muted),
            accent: c32(spec.accent),
            accent_fill: c32(spec.accent_fill),
            canvas_backdrop: c32(spec.canvas_backdrop),
            danger,
            success,
            warning,
            recording,
            on_accent: Color32::WHITE,
            panel_radius: spec.panel_radius,
            control_radius: spec.control_radius,
            shadow: Shadow {
                offset: [0, 6],
                blur: spec.shadow_blur,
                spread: 0,
                color: c32(spec.shadow_color),
            },
            popup_shadow,
            control_shadow,
        }
    }
}

/// Returns a subtle, non-occluding scrollbar style inspired by Blender / macOS.
///
/// Reserves `8px` (`floating_allocated_width >= bar_width`) so vertical scrollbars
/// never cover right-aligned readouts or action buttons.
pub(crate) fn studio_scroll_style() -> egui::style::ScrollStyle {
    egui::style::ScrollStyle {
        floating: true,
        bar_width: 6.0,
        floating_width: 4.0,
        floating_allocated_width: 8.0,
        bar_inner_margin: 3.0,
        bar_outer_margin: 1.0,
        handle_min_length: 20.0,
        foreground_color: true,
        dormant_background_opacity: 0.0,
        active_background_opacity: 0.0,
        interact_background_opacity: 0.08,
        dormant_handle_opacity: 0.14,
        active_handle_opacity: 0.30,
        interact_handle_opacity: 0.50,
        ..egui::style::ScrollStyle::solid()
    }
}

/// Applies the active [`ThemeSpec`] visual tokens onto `egui::Context`.
pub fn apply_theme(ctx: &egui::Context, spec: &ThemeSpec) {
    let p = ThemePalette::from_spec(spec);
    let mut visuals = if spec.is_dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    visuals.window_fill = p.menu_bg;
    visuals.panel_fill = p.panel_bg;
    visuals.faint_bg_color = p.well_bg;
    visuals.extreme_bg_color = if p.is_dark { p.well_bg } else { p.control_bg };
    visuals.window_corner_radius = CornerRadius::same(p.panel_radius);
    visuals.menu_corner_radius = CornerRadius::same(9);
    visuals.window_stroke = Stroke::new(1.0, p.border_control);
    visuals.window_shadow = p.shadow;
    visuals.popup_shadow = p.popup_shadow;
    visuals.slider_trailing_fill = true;
    visuals.handle_shape = egui::style::HandleShape::Circle;

    visuals.selection.bg_fill = p.accent_fill;
    visuals.selection.stroke = Stroke::new(1.0, p.accent);

    visuals.widgets.noninteractive.bg_fill = p.panel_bg;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.divider);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(p.control_radius);

    visuals.widgets.inactive.bg_fill = p.control_bg;
    visuals.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border_control);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(p.control_radius);

    visuals.widgets.hovered.bg_fill = p.control_hover;
    visuals.widgets.hovered.weak_bg_fill = p.ghost_hover;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.border_control_hover);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(p.control_radius);

    visuals.widgets.active.bg_fill = p.accent_fill;
    visuals.widgets.active.weak_bg_fill = p.accent_fill;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.active.corner_radius = CornerRadius::same(p.control_radius);

    visuals.widgets.open.bg_fill = p.control_hover;
    visuals.widgets.open.weak_bg_fill = p.ghost_hover;
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.open.corner_radius = CornerRadius::same(p.control_radius);

    ctx.set_theme(if spec.is_dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| {
        style.spacing.button_padding = Vec2::new(8.0, 4.0);
        style.spacing.item_spacing = Vec2::new(6.0, 5.0);
        style.spacing.interact_size.y = 22.0;
        style.spacing.scroll = studio_scroll_style();
        style.animation_time = 0.09;
    });
}

/// Snaps a logical stroke width (e.g. `1.0`) to whole physical pixels at the given `pixels_per_point`.
#[inline]
#[must_use]
pub(crate) fn snap_stroke_width(logical: f32, ppp: f32) -> f32 {
    if ppp > 0.0 {
        (logical * ppp).round().max(1.0) / ppp
    } else {
        logical
    }
}

/// 1 px subtle border stroke for non-interactive containers, cards, wells, and preview boxes.
#[inline]
pub(crate) fn stroke_subtle(p: &ThemePalette, ppp: f32) -> Stroke {
    Stroke::new(snap_stroke_width(1.0, ppp), p.border_subtle)
}

/// 1 px border stroke for interactive controls across static, hovered, and active states.
#[inline]
pub(crate) fn stroke_control(p: &ThemePalette, active: bool, hovered: bool, ppp: f32) -> Stroke {
    let col = if active {
        p.accent
    } else if hovered {
        p.border_control_hover
    } else {
        p.border_control
    };
    Stroke::new(snap_stroke_width(1.0, ppp), col)
}

pub(crate) fn bar_frame(p: &ThemePalette, is_top: bool, _ppp: f32) -> Frame {
    Frame::new()
        .fill(Color32::from_rgb(
            p.toolbar_bg.r(),
            p.toolbar_bg.g(),
            p.toolbar_bg.b(),
        ))
        .stroke(Stroke::NONE)
        .inner_margin(Margin::symmetric(10, if is_top { 5 } else { 3 }))
}

pub(crate) fn dock_frame(p: &ThemePalette, pad: i8, _ppp: f32) -> Frame {
    Frame::new()
        .fill(Color32::from_rgb(
            p.panel_bg.r(),
            p.panel_bg.g(),
            p.panel_bg.b(),
        ))
        .stroke(Stroke::NONE)
        .inner_margin(Margin::same(pad))
}

pub(crate) fn floating_pill_frame(p: &ThemePalette, margin_xy: (i8, i8), radius: u8) -> Frame {
    Frame::new()
        .fill(p.surface_elevated)
        .stroke(Stroke::new(1.0, p.border_control))
        .corner_radius(CornerRadius::same(radius))
        .shadow(p.popup_shadow)
        .inner_margin(Margin::symmetric(margin_xy.0, margin_xy.1))
}

/// Elevated non-interactive container card (swatch group, settings card, preview container).
pub(crate) fn card_frame(p: &ThemePalette, pad: i8) -> Frame {
    Frame::new()
        .fill(p.control_bg)
        .stroke(Stroke::new(1.0, p.border_subtle))
        .shadow(p.control_shadow)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(pad))
}

/// Recessed container well (preset picker tray, curve well, recessed surface).
pub(crate) fn well_frame(p: &ThemePalette, pad: i8) -> Frame {
    Frame::new()
        .fill(p.well_bg)
        .stroke(Stroke::new(1.0, p.border_subtle))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(pad))
}

/// Unified document / mode tab frame using `border_control` when inactive and `accent` when active.
pub(crate) fn tab_frame(p: &ThemePalette, active: bool) -> Frame {
    Frame::new()
        .fill(if active { p.accent_fill } else { p.control_bg })
        .stroke(Stroke::new(
            1.0,
            if active { p.accent } else { p.border_control },
        ))
        .corner_radius(CornerRadius::same(p.control_radius))
        .inner_margin(Margin::symmetric(8, 2))
}

/// Unified compact pill button using `control_bg`/`accent_fill` and `border_control`/`accent`.
pub(crate) fn pill_button<'a>(
    text: impl Into<egui::WidgetText>,
    p: &ThemePalette,
    active: bool,
) -> egui::Button<'a> {
    egui::Button::new(text)
        .fill(if active { p.accent_fill } else { p.control_bg })
        .stroke(Stroke::new(
            1.0,
            if active { p.accent } else { p.border_control },
        ))
        .corner_radius(CornerRadius::same(p.control_radius))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snap_stroke_width_aligns_to_physical_pixels() {
        assert!((snap_stroke_width(1.0, 1.0) - 1.0).abs() < 1e-6);
        assert!((snap_stroke_width(1.0, 1.25) - 0.8).abs() < 1e-6);
        assert!((snap_stroke_width(1.0, 1.5) - (4.0 / 3.0)).abs() < 1e-6);
        assert!((snap_stroke_width(1.0, 2.0) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn palette_borders_are_opaque_and_apply_theme_wires_semantic_strokes() {
        for spec in [ThemeSpec::saier_light(), ThemeSpec::saier_dark()] {
            let p = ThemePalette::from_spec(&spec);
            assert_eq!(p.divider.a(), 255);
            assert_eq!(p.border_subtle.a(), 255);
            assert_eq!(p.border_control.a(), 255);
            assert_eq!(p.border_control_hover.a(), 255);

            let ctx = egui::Context::default();
            apply_theme(&ctx, &spec);
            let style = ctx.global_style();
            assert_eq!(
                style.visuals.widgets.noninteractive.bg_stroke.color,
                p.divider
            );
            assert_eq!(
                style.visuals.widgets.inactive.bg_stroke.color,
                p.border_control
            );
            assert_eq!(
                style.visuals.widgets.hovered.bg_stroke.color,
                p.border_control_hover
            );
            assert_eq!(style.visuals.window_stroke.color, p.border_control);

            let scroll = &style.spacing.scroll;
            assert!(
                scroll.floating_allocated_width >= scroll.bar_width,
                "scrollbar must allocate space so it never occludes right-aligned content"
            );
            assert!(scroll.bar_width <= 6.0);
            assert!(scroll.dormant_handle_opacity < scroll.active_handle_opacity);
            assert!(scroll.active_handle_opacity < scroll.interact_handle_opacity);
            assert!(scroll.interact_handle_opacity <= 0.55);
        }
    }
}
