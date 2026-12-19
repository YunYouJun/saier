use std::sync::Arc;

use egui::{
    Color32, CornerRadius, FontFamily, FontId, Frame, Galley, Id, Key, Margin, Modifiers, Pos2,
    Rect, Response, RichText, Sense, Shadow, Shape, Stroke, TextStyle, TextWrapMode, Ui, Vec2,
    Visuals, WidgetText,
};

use saier_studio::platform_ux::{clamp_modal_height, DialogButtonOrder};
use saier_studio::theme::ThemeSpec;

use crate::ui_icons::{paint_icon, IconKind};

/// Name of the optional semibold proportional font family registered by
/// `install_system_fonts` (`seguisb.ttf` / `msyhbd.ttc` / platform fallbacks).
pub(crate) const SEMIBOLD_FAMILY: &str = "semibold";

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
    /// Translucent pressed fill for ghost controls (`ghost_hover` at twice the alpha).
    pub(crate) ghost_pressed: Color32,
    /// Opaque fill for [`ButtonVariant::Subtle`] cards / rows sitting on `modal_bg` or card
    /// surfaces (`opaque(panel_bg)`), so they never read as white-on-white.
    pub(crate) subtle_bg: Color32,
    /// Opaque hovered [`ButtonVariant::Subtle`] fill.
    pub(crate) subtle_hover: Color32,
    /// Opaque pressed [`ButtonVariant::Subtle`] fill.
    pub(crate) subtle_pressed: Color32,
    /// Opaque pressed fill for standard (filled) controls: `control_bg` darkened ~6%.
    pub(crate) control_pressed: Color32,
    /// Modal backdrop scrim (darkens instead of greying out the workspace).
    pub(crate) scrim: Color32,
    /// Opaque modal card fill.
    pub(crate) modal_bg: Color32,
    /// Opaque modal footer action-bar fill.
    pub(crate) modal_footer_bg: Color32,
    /// Deep, soft elevation shadow for modal cards.
    pub(crate) modal_shadow: Shadow,
    pub(crate) text_primary: Color32,
    pub(crate) text_muted: Color32,
    pub(crate) accent: Color32,
    pub(crate) accent_fill: Color32,
    /// Opaque hovered primary (accent) fill.
    pub(crate) accent_hover: Color32,
    /// Opaque pressed primary (accent) fill.
    pub(crate) accent_pressed: Color32,
    #[allow(dead_code)]
    pub(crate) canvas_backdrop: Color32,
    pub(crate) danger: Color32,
    /// Soft translucent danger tint for destructive hover fills and badges.
    pub(crate) danger_fill: Color32,
    pub(crate) success: Color32,
    pub(crate) warning: Color32,
    /// Soft translucent warning tint for warning icon badges.
    pub(crate) warning_fill: Color32,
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

/// Drops alpha, returning the opaque RGB of `c`.
#[inline]
fn opaque(c: Color32) -> Color32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    Color32::from_rgb(r, g, b)
}

/// Opaque sRGB-space mix of `a` towards `b` by `t` (0..=1).
#[inline]
pub(crate) fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let [ar, ag, ab, _] = a.to_srgba_unmultiplied();
    let [br, bg, bb, _] = b.to_srgba_unmultiplied();
    let ch = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgb(ch(ar, br), ch(ag, bg), ch(ab, bb))
}

/// Opaque darken by `amount` (0..=1) towards black.
#[inline]
fn darken(c: Color32, amount: f32) -> Color32 {
    mix(opaque(c), Color32::BLACK, amount)
}

/// Opaque lighten by `amount` (0..=1) towards white.
#[inline]
fn lighten(c: Color32, amount: f32) -> Color32 {
    mix(opaque(c), Color32::WHITE, amount)
}

/// Same RGB as `c` with an explicit unmultiplied alpha.
#[inline]
fn with_alpha(c: Color32, a: u8) -> Color32 {
    let [r, g, b, _] = c.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(r, g, b, a)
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
        let control_bg = c32(spec.control_bg);
        let accent = c32(spec.accent);
        let (accent_hover, accent_pressed) = if spec.is_dark {
            (lighten(accent, 0.08), darken(accent, 0.08))
        } else {
            (darken(accent, 0.08), darken(accent, 0.16))
        };
        let [sr, sg, sb, _] = spec.shadow_color;
        let scrim =
            Color32::from_rgba_unmultiplied(sr, sg, sb, if spec.is_dark { 150 } else { 90 });
        let tint_alpha = if spec.is_dark { 40 } else { 24 };
        let text_primary = c32(spec.text_primary);
        let subtle_bg = opaque(c32(spec.panel_bg));
        Self {
            is_dark: spec.is_dark,
            panel_bg: c32(spec.panel_bg),
            toolbar_bg: c32(spec.toolbar_bg),
            control_bg,
            control_hover: c32(spec.control_hover),
            surface_elevated,
            menu_bg,
            well_bg,
            divider,
            border_subtle,
            border_control,
            border_control_hover,
            ghost_hover,
            ghost_pressed: with_alpha(ghost_hover, ghost_hover.a().saturating_mul(2)),
            subtle_bg,
            subtle_hover: mix(subtle_bg, text_primary, 0.05),
            subtle_pressed: mix(subtle_bg, text_primary, 0.09),
            control_pressed: darken(control_bg, 0.06),
            scrim,
            modal_bg: opaque(control_bg),
            modal_footer_bg: opaque(c32(spec.panel_bg)),
            modal_shadow: Shadow {
                offset: [0, 16],
                blur: 48,
                spread: 0,
                color: c32(spec.shadow_color),
            },
            text_primary,
            text_muted: c32(spec.text_muted),
            accent,
            accent_fill: c32(spec.accent_fill),
            accent_hover,
            accent_pressed,
            canvas_backdrop: c32(spec.canvas_backdrop),
            danger,
            danger_fill: with_alpha(danger, tint_alpha),
            success,
            warning,
            warning_fill: with_alpha(warning, tint_alpha),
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
    visuals.menu_corner_radius = CornerRadius::same(8);
    visuals.window_stroke = Stroke::new(1.0, p.border_control);
    visuals.window_shadow = p.shadow;
    visuals.popup_shadow = p.popup_shadow;
    visuals.window_highlight_topmost = false;
    visuals.indent_has_left_vline = false;
    visuals.slider_trailing_fill = true;
    visuals.handle_shape = egui::style::HandleShape::Circle;

    visuals.selection.bg_fill = p.accent_fill;
    visuals.selection.stroke = Stroke::new(1.0, p.accent);
    // Hint text, `RichText::weak()` and the collapsing chevrons read the muted text token.
    visuals.weak_text_color = Some(p.text_muted);

    visuals.widgets.noninteractive.bg_fill = p.panel_bg;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.divider);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(p.control_radius);

    // Standard controls are solid (filled `control_bg` + opaque `border_control`), never
    // hollow outlines; slider rails and checkboxes read as recessed `well_bg` grooves.
    visuals.widgets.inactive.bg_fill = p.well_bg;
    visuals.widgets.inactive.weak_bg_fill = p.control_bg;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, p.border_control);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(p.control_radius);

    visuals.widgets.hovered.bg_fill = p.control_hover;
    visuals.widgets.hovered.weak_bg_fill = p.control_hover;
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, p.border_control_hover);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(p.control_radius);

    // Pressed: opaque darker fill, neutral border. Accent is reserved for open/selected/focus.
    visuals.widgets.active.bg_fill = p.control_pressed;
    visuals.widgets.active.weak_bg_fill = p.control_pressed;
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, p.border_control_hover);
    visuals.widgets.active.corner_radius = CornerRadius::same(p.control_radius);

    visuals.widgets.open.bg_fill = p.control_hover;
    visuals.widgets.open.weak_bg_fill = p.ghost_hover;
    visuals.widgets.open.fg_stroke = Stroke::new(1.0, p.text_primary);
    visuals.widgets.open.bg_stroke = Stroke::new(1.0, p.accent);
    visuals.widgets.open.corner_radius = CornerRadius::same(p.control_radius);

    // No hover/press "puffing": widgets keep their exact layout rect in every state.
    for w in [
        &mut visuals.widgets.noninteractive,
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        w.expansion = 0.0;
    }

    ctx.set_theme(if spec.is_dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
    ctx.set_visuals(visuals);
    ctx.all_styles_mut(|style| {
        style.spacing.button_padding = Vec2::new(10.0, 4.0);
        style.spacing.item_spacing = Vec2::new(6.0, 6.0);
        style.spacing.interact_size.y = 24.0;
        style.spacing.window_margin = Margin::same(12);
        style.spacing.menu_margin = Margin::same(4);
        style.spacing.menu_spacing = 2.0;
        style.spacing.indent = 14.0;
        style.spacing.icon_width = 14.0;
        style.spacing.slider_rail_height = 4.0;
        style.spacing.scroll = studio_scroll_style();
        style.text_styles = studio_text_styles();
        style.animation_time = 0.12;
    });
}

/// Studio type scale (aligned with `tokens.css`: caption 11 / control 12 / body 12.5).
fn studio_text_styles() -> std::collections::BTreeMap<TextStyle, FontId> {
    [
        (TextStyle::Small, FontId::proportional(11.0)),
        (TextStyle::Body, FontId::proportional(12.5)),
        (TextStyle::Button, FontId::proportional(12.0)),
        (TextStyle::Monospace, FontId::monospace(11.5)),
        (TextStyle::Heading, FontId::proportional(15.0)),
        (
            TextStyle::Name("caption".into()),
            FontId::proportional(11.0),
        ),
    ]
    .into()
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

/// Opaque toolbar / status / menu bar frame. The top quick toolbar uses a 3px vertical margin so
/// its unified 28px controls fit the 34px bar exactly.
pub(crate) fn bar_frame(p: &ThemePalette, _is_top: bool, _ppp: f32) -> Frame {
    Frame::new()
        .fill(Color32::from_rgb(
            p.toolbar_bg.r(),
            p.toolbar_bg.g(),
            p.toolbar_bg.b(),
        ))
        .stroke(Stroke::NONE)
        .inner_margin(Margin::symmetric(10, 3))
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

/// Stock [`egui::Slider`] with studio styling.
///
/// egui paints the rail with `widgets.inactive.bg_fill` and the resting knob with the same
/// token, so the global recessed `well_bg` groove would make the knob vanish into the rail.
/// This wrapper locally restores a solid `control_bg` rail + knob (hover / pressed fills follow
/// the standard control states) and paints the traveled span with an opaque `accent` fill.
///
/// All fills and strokes are taken straight from the [`ThemePalette`] (never from the
/// surrounding `weak_bg_fill`), so the slider stays solid inside [`ghost_scope`] too.
pub(crate) struct StudioSlider<'a>(pub(crate) egui::Slider<'a>, pub(crate) &'a ThemePalette);

impl egui::Widget for StudioSlider<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let Self(slider, p) = self;
        ui.scope(|ui| {
            apply_studio_slider_style(ui.style_mut(), p);
            ui.add(slider)
        })
        .inner
    }
}

/// Style rewrite used by [`StudioSlider`] (exposed for tests).
pub(crate) fn apply_studio_slider_style(style: &mut egui::Style, p: &ThemePalette) {
    let v = &mut style.visuals;
    let w = &mut v.widgets;
    for (state, fill, border) in [
        (&mut w.inactive, p.control_bg, p.border_control),
        (&mut w.hovered, p.control_hover, p.border_control_hover),
        (&mut w.active, p.control_pressed, p.border_control_hover),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, border);
    }
    v.selection.bg_fill = p.accent;
    v.selection.stroke = Stroke::new(1.0, p.accent);
}

/// Unified document / mode tab frame: borderless `control_bg` when inactive, `accent_fill` + 1px
/// `accent` stroke when active.
pub(crate) fn tab_frame(p: &ThemePalette, active: bool) -> Frame {
    Frame::new()
        .fill(if active { p.accent_fill } else { p.control_bg })
        .stroke(if active {
            Stroke::new(1.0, p.accent)
        } else {
            Stroke::NONE
        })
        .corner_radius(CornerRadius::same(p.control_radius))
        .inner_margin(Margin::symmetric(8, 2))
}

/// Unified compact pill button: borderless `control_bg` when inactive, `accent_fill` + 1px `accent`
/// stroke when active.
///
/// Only for dock / panel surfaces (`panel_bg`). On `modal_bg` or card surfaces the inactive fill
/// would vanish (`modal_bg == opaque(control_bg)`), so use [`pill_button_on_modal`] there.
pub(crate) fn pill_button<'a>(
    text: impl Into<egui::WidgetText>,
    p: &ThemePalette,
    active: bool,
) -> egui::Button<'a> {
    egui::Button::new(text)
        .fill(if active { p.accent_fill } else { p.control_bg })
        .stroke(if active {
            Stroke::new(1.0, p.accent)
        } else {
            Stroke::NONE
        })
        .corner_radius(CornerRadius::same(p.control_radius))
}

/// [`pill_button`] variant for `modal_bg` / card surfaces: inactive pills use the opaque
/// `subtle_bg` fill + 1px `border_subtle` stroke so they stay visible on white cards; active pills
/// match [`pill_button`] (`accent_fill` + 1px `accent`).
#[allow(dead_code)]
pub(crate) fn pill_button_on_modal<'a>(
    text: impl Into<egui::WidgetText>,
    p: &ThemePalette,
    active: bool,
) -> egui::Button<'a> {
    let (fill, stroke) = if active {
        (p.accent_fill, Stroke::new(1.0, p.accent))
    } else {
        (p.subtle_bg, Stroke::new(1.0, p.border_subtle))
    };
    egui::Button::new(text)
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(p.control_radius))
}

/// Elevated modal card (frameless dialog container). Inner margin is zero so the header and the
/// footer action bar can each own their padding and the footer fill reaches the card edges.
pub(crate) fn modal_card_frame(p: &ThemePalette) -> Frame {
    Frame::new()
        .fill(p.modal_bg)
        .stroke(Stroke::new(1.0, p.border_control))
        .corner_radius(CornerRadius::same(p.panel_radius))
        .shadow(p.modal_shadow)
        .inner_margin(Margin::ZERO)
}

/// [`modal_card_frame`] with symmetric inner padding, for self-laid-out modal / popover cards
/// (Welcome Hub, Onboarding, Shortcuts, About, Actions, Plugins & Keys, Blender Bridge, AI
/// Cleanup) that do not split into a separate header / footer action bar.
pub(crate) fn modal_card_frame_padded(p: &ThemePalette, margin_xy: (i8, i8)) -> Frame {
    modal_card_frame(p).inner_margin(Margin::symmetric(margin_xy.0, margin_xy.1))
}

/// Elevated floating panel card (`surface_elevated` + `border_control` + `popup_shadow`).
pub(crate) fn floating_card_frame(p: &ThemePalette) -> Frame {
    Frame::new()
        .fill(p.surface_elevated)
        .stroke(Stroke::new(1.0, p.border_control))
        .corner_radius(CornerRadius::same(p.panel_radius))
        .shadow(p.popup_shadow)
        .inner_margin(Margin {
            left: 8,
            right: 8,
            top: 2,
            bottom: 8,
        })
}

/// Returns `true` when the optional [`SEMIBOLD_FAMILY`] font family is bound in `ctx`.
///
/// Laying out text in an unbound `FontFamily::Name` panics in egui, so every semibold use is
/// guarded (unit tests and early frames run without `install_system_fonts`).
pub(crate) fn semibold_available(ctx: &egui::Context) -> bool {
    let family = FontFamily::Name(SEMIBOLD_FAMILY.into());
    ctx.fonts(|f| f.definitions().families.contains_key(&family))
}

/// Semibold title text (dialog titles, dock / floating panel headers, brand name).
///
/// Falls back to the regular proportional family when the semibold family is not loaded.
pub(crate) fn title_text(ctx: &egui::Context, text: impl Into<String>, size: f32) -> RichText {
    let rich = RichText::new(text).size(size);
    if semibold_available(ctx) {
        rich.family(FontFamily::Name(SEMIBOLD_FAMILY.into()))
    } else {
        rich
    }
}

/// Rewrites `style` so standard egui buttons / selectable labels render as borderless ghost
/// controls: transparent at rest, `ghost_hover` on hover, no strokes in any state.
pub(crate) fn apply_ghost_style(style: &mut egui::Style, p: &ThemePalette) {
    let w = &mut style.visuals.widgets;
    w.inactive.weak_bg_fill = Color32::TRANSPARENT;
    w.inactive.bg_stroke = Stroke::NONE;
    w.hovered.weak_bg_fill = p.ghost_hover;
    w.hovered.bg_stroke = Stroke::NONE;
    w.active.weak_bg_fill = p.ghost_hover;
    w.active.bg_stroke = Stroke::NONE;
    w.open.bg_stroke = Stroke::NONE;
}

/// Scope for borderless ghost controls (toolbars, status bar, dock headers, banners, floating
/// panel headers). Only the local style is touched; the global theme invariants stay intact.
pub(crate) fn ghost_scope<R>(
    ui: &mut Ui,
    p: &ThemePalette,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    ui.scope(|ui| {
        apply_ghost_style(ui.style_mut(), p);
        add_contents(ui)
    })
}

/// Inverse of [`ghost_scope`]: restores the global (solid, bordered) widget visuals for input
/// fields such as `DragValue` that sit inside a ghost toolbar and must keep their field chrome.
pub(crate) fn elevated_scope<R>(
    ui: &mut Ui,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<R> {
    ui.scope(|ui| {
        let global = ui.ctx().global_style();
        ui.style_mut().visuals.widgets = global.visuals.widgets.clone();
        add_contents(ui)
    })
}

/// Ghost icon glyphs painted by [`ghost_icon_button`] and modal badges.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum GlyphKind {
    Close,
    Check,
    Warning,
    /// Arrow pointing into a left edge bar (dock to left column).
    DockLeft,
    /// Arrow pointing into a right edge bar (dock to right column).
    DockRight,
    /// Magnifier (search fields).
    Search,
    /// Five-point star (pin / favourite); `filled` paints the solid variant.
    Star {
        filled: bool,
    },
    ArrowLeft,
    ArrowRight,
    ArrowUp,
    ArrowDown,
    /// Two stacked rounded squares (duplicate).
    Duplicate,
    /// Any studio vector icon from [`IconKind`] (trash, plus, edit, reset, ...).
    Icon(IconKind),
}

/// Paints a small vector glyph centered in `rect`.
pub(crate) fn paint_glyph(painter: &egui::Painter, rect: Rect, kind: GlyphKind, color: Color32) {
    let c = rect.center();
    let s = rect.width().min(rect.height());
    match kind {
        GlyphKind::Close => {
            let h = s * 0.22;
            let stroke = Stroke::new(1.4, color);
            painter.line_segment([c + Vec2::new(-h, -h), c + Vec2::new(h, h)], stroke);
            painter.line_segment([c + Vec2::new(-h, h), c + Vec2::new(h, -h)], stroke);
        }
        GlyphKind::Check => {
            let h = s * 0.26;
            let pts = vec![
                c + Vec2::new(-h, 0.0),
                c + Vec2::new(-h * 0.3, h * 0.7),
                c + Vec2::new(h, -h * 0.7),
            ];
            painter.add(Shape::line(pts, Stroke::new(1.6, color)));
        }
        GlyphKind::Warning => {
            let h = s * 0.34;
            let top = c + Vec2::new(0.0, -h);
            let left = c + Vec2::new(-h * 1.08, h * 0.82);
            let right = c + Vec2::new(h * 1.08, h * 0.82);
            painter.add(Shape::closed_line(
                vec![top, right, left],
                Stroke::new(1.5, color),
            ));
            painter.line_segment(
                [c + Vec2::new(0.0, -h * 0.35), c + Vec2::new(0.0, h * 0.25)],
                Stroke::new(1.5, color),
            );
            painter.circle_filled(c + Vec2::new(0.0, h * 0.56), 0.95, color);
        }
        GlyphKind::DockLeft | GlyphKind::DockRight => {
            let dir = if kind == GlyphKind::DockLeft {
                -1.0
            } else {
                1.0
            };
            let h = s * 0.26;
            let stroke = Stroke::new(1.3, color);
            let bar_x = c.x + dir * h * 1.1;
            painter.line_segment(
                [Pos2::new(bar_x, c.y - h), Pos2::new(bar_x, c.y + h)],
                stroke,
            );
            let tip = Pos2::new(bar_x - dir * h * 0.45, c.y);
            let tail = Pos2::new(c.x - dir * h * 1.1, c.y);
            painter.line_segment([tail, tip], stroke);
            let wing = h * 0.55;
            painter.line_segment([tip, tip + Vec2::new(-dir * wing, -wing)], stroke);
            painter.line_segment([tip, tip + Vec2::new(-dir * wing, wing)], stroke);
        }
        GlyphKind::Search => {
            let r = s * 0.21;
            let center = c + Vec2::splat(-s * 0.06);
            let stroke = Stroke::new(1.4, color);
            painter.circle_stroke(center, r, stroke);
            let d = std::f32::consts::FRAC_1_SQRT_2;
            painter.line_segment(
                [
                    center + Vec2::splat(r * d),
                    center + Vec2::splat(r * d + s * 0.18),
                ],
                stroke,
            );
        }
        GlyphKind::Star { filled } => {
            let outer = s * 0.34;
            let inner = outer * 0.47;
            let center = c + Vec2::new(0.0, s * 0.02);
            let pts: Vec<Pos2> = (0..10)
                .map(|i| {
                    let r = if i % 2 == 0 { outer } else { inner };
                    let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
                    center + Vec2::new(a.cos() * r, a.sin() * r)
                })
                .collect();
            if filled {
                // The star is not convex: fan triangles from the center (star-shaped domain).
                let mut mesh = egui::Mesh::default();
                mesh.colored_vertex(center, color);
                for pt in &pts {
                    mesh.colored_vertex(*pt, color);
                }
                for i in 0..10_u32 {
                    mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 10);
                }
                painter.add(Shape::mesh(mesh));
            }
            painter.add(Shape::closed_line(pts, Stroke::new(1.2, color)));
        }
        GlyphKind::ArrowLeft
        | GlyphKind::ArrowRight
        | GlyphKind::ArrowUp
        | GlyphKind::ArrowDown => {
            let dir = match kind {
                GlyphKind::ArrowLeft => Vec2::new(-1.0, 0.0),
                GlyphKind::ArrowRight => Vec2::new(1.0, 0.0),
                GlyphKind::ArrowUp => Vec2::new(0.0, -1.0),
                _ => Vec2::new(0.0, 1.0),
            };
            let h = s * 0.24;
            let stroke = Stroke::new(1.4, color);
            let tip = c + dir * h;
            painter.line_segment([c - dir * h, tip], stroke);
            let side = Vec2::new(-dir.y, dir.x);
            let wing = h * 0.7;
            painter.line_segment([tip, tip - dir * wing + side * wing], stroke);
            painter.line_segment([tip, tip - dir * wing - side * wing], stroke);
        }
        GlyphKind::Duplicate => {
            let h = s * 0.17;
            let stroke = Stroke::new(1.2, color);
            let back = Rect::from_center_size(c + Vec2::splat(-h * 0.45), Vec2::splat(h * 2.0));
            let front = Rect::from_center_size(c + Vec2::splat(h * 0.45), Vec2::splat(h * 2.0));
            // Only the back square's edges that peek out from behind the front square.
            painter.add(Shape::line(
                vec![
                    Pos2::new(front.left(), back.bottom()),
                    back.left_bottom(),
                    back.left_top(),
                    back.right_top(),
                    Pos2::new(back.right(), front.top()),
                ],
                stroke,
            ));
            painter.rect_stroke(
                front,
                CornerRadius::same(2),
                stroke,
                egui::StrokeKind::Middle,
            );
        }
        GlyphKind::Icon(icon) => {
            let r = Rect::from_center_size(c, Vec2::splat((s * 0.62).max(10.0)));
            paint_icon(painter, r, icon, color, 1.3);
        }
    }
}

/// Borderless square ghost icon button (transparent at rest, rounded `ghost_hover` on hover).
pub(crate) fn ghost_icon_button(
    ui: &mut Ui,
    p: &ThemePalette,
    glyph: GlyphKind,
    size: f32,
    tooltip: &str,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    if ui.is_rect_visible(rect) {
        if resp.hovered() || resp.is_pointer_button_down_on() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(5), p.ghost_hover);
        }
        let color = if resp.hovered() {
            p.text_primary
        } else {
            p.text_muted
        };
        paint_glyph(ui.painter(), rect, glyph, color);
    }
    resp.on_hover_text(tooltip)
}

/// Visual role of a [`StudioButton`] (Windows / Fluent-style unified button family).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ButtonVariant {
    /// Filled `accent` call-to-action with `on_accent` text.
    Primary,
    /// Solid neutral `control_bg` + `border_control` (Light mode adds `control_shadow`).
    Secondary,
    /// Opaque `subtle_bg` + `border_subtle`, for buttons on `modal_bg` / card surfaces.
    Subtle,
    /// Transparent at rest, `ghost_hover` on hover, no stroke.
    Ghost,
    /// Neutral fill with `danger` text that tints red on hover (destructive actions).
    Danger,
}

impl From<DialogButtonKind> for ButtonVariant {
    fn from(kind: DialogButtonKind) -> Self {
        match kind {
            DialogButtonKind::Primary => Self::Primary,
            DialogButtonKind::Secondary => Self::Secondary,
            DialogButtonKind::Destructive => Self::Danger,
        }
    }
}

/// Size tier of a [`StudioButton`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ButtonSize {
    /// 24px dense dock / card rows (matches `interact_size.y`).
    Compact,
    /// 28px toolbars, headers and modal section actions.
    Standard,
    /// 32px modal footer / hero actions (matches [`DIALOG_BUTTON_HEIGHT`]).
    Dialog,
}

impl ButtonSize {
    /// Minimum (and resting) button height.
    pub(crate) const fn min_height(self) -> f32 {
        match self {
            Self::Compact => 24.0,
            Self::Standard => 28.0,
            Self::Dialog => 32.0,
        }
    }

    /// Inner padding around the label.
    pub(crate) const fn padding(self) -> Vec2 {
        match self {
            Self::Compact => Vec2::new(8.0, 4.0),
            Self::Standard => Vec2::new(12.0, 5.0),
            Self::Dialog => Vec2::new(16.0, 6.0),
        }
    }

    /// Fallback label font size (explicit `RichText` sizes win).
    pub(crate) const fn font_size(self) -> f32 {
        match self {
            Self::Compact => 11.5,
            Self::Standard => 12.0,
            Self::Dialog => 12.5,
        }
    }

    /// Corner radius for this tier.
    pub(crate) fn corner_radius(self, p: &ThemePalette) -> CornerRadius {
        match self {
            Self::Compact => CornerRadius::same(p.control_radius.max(4)),
            Self::Standard | Self::Dialog => CornerRadius::same(p.control_radius.max(5)),
        }
    }
}

/// Interaction state fed to [`paint_button_chrome`].
#[derive(Copy, Clone, Debug, PartialEq)]
pub(crate) struct ButtonState {
    /// Hover animation progress (0..=1).
    pub(crate) hover_t: f32,
    pub(crate) pressed: bool,
    pub(crate) enabled: bool,
    pub(crate) focused: bool,
    /// Toggle-on state: `accent_fill` + 1px `accent` (replaces the active [`pill_button`]).
    pub(crate) selected: bool,
}

/// Resolves `(fill, stroke, text color)` for a button variant and interaction state.
///
/// Every non-[`ButtonVariant::Ghost`] fill is opaque; disabled buttons use
/// `mix(control_bg, panel_bg, 0.5)` + `border_subtle` (Ghost stays transparent) and
/// `text_muted` text.
pub(crate) fn button_colors(
    p: &ThemePalette,
    variant: ButtonVariant,
    hover_t: f32,
    pressed: bool,
    enabled: bool,
) -> (Color32, Stroke, Color32) {
    let t = hover_t.clamp(0.0, 1.0);
    if !enabled {
        return match variant {
            ButtonVariant::Ghost => (Color32::TRANSPARENT, Stroke::NONE, p.text_muted),
            _ => (
                mix(p.control_bg, p.panel_bg, 0.5),
                Stroke::new(1.0, p.border_subtle),
                p.text_muted,
            ),
        };
    }
    match variant {
        ButtonVariant::Primary => {
            let fill = if pressed {
                p.accent_pressed
            } else {
                mix(p.accent, p.accent_hover, t)
            };
            (fill, Stroke::NONE, p.on_accent)
        }
        ButtonVariant::Secondary => {
            let (fill, border) = if pressed {
                (p.control_pressed, p.border_control_hover)
            } else {
                (
                    mix(p.control_bg, p.control_hover, t),
                    mix(p.border_control, p.border_control_hover, t),
                )
            };
            (fill, Stroke::new(1.0, border), p.text_primary)
        }
        ButtonVariant::Subtle => {
            let (fill, border) = if pressed {
                (p.subtle_pressed, p.border_control_hover)
            } else {
                (
                    mix(p.subtle_bg, p.subtle_hover, t),
                    mix(p.border_subtle, p.border_control_hover, t),
                )
            };
            (fill, Stroke::new(1.0, border), p.text_primary)
        }
        ButtonVariant::Ghost => {
            let fill = if pressed {
                p.ghost_pressed
            } else if t > 0.0 {
                with_alpha(
                    p.ghost_hover,
                    (f32::from(p.ghost_hover.a()) * t).round() as u8,
                )
            } else {
                Color32::TRANSPARENT
            };
            (fill, Stroke::NONE, p.text_primary)
        }
        ButtonVariant::Danger => {
            let base = opaque(p.control_bg);
            // Opaque equivalents of the translucent `danger_fill` tint (~10% light / ~16% dark).
            let tint = f32::from(p.danger_fill.a()) / 255.0;
            let fill = if pressed {
                mix(base, p.danger, tint * 1.6)
            } else {
                mix(base, mix(base, p.danger, tint), t)
            };
            let hover_border = mix(p.border_control_hover, p.danger, 0.45);
            let stroke = Stroke::new(1.0, mix(p.border_control, hover_border, t));
            (fill, stroke, p.danger)
        }
    }
}

/// Paints the shared button chrome (Light-mode shadow, fill, stroke, focus ring) into `rect` and
/// returns the resolved label color.
pub(crate) fn paint_button_chrome(
    painter: &egui::Painter,
    rect: Rect,
    p: &ThemePalette,
    variant: ButtonVariant,
    radius: CornerRadius,
    state: ButtonState,
) -> Color32 {
    let (mut fill, mut stroke, text) =
        button_colors(p, variant, state.hover_t, state.pressed, state.enabled);
    let selected = state.selected && state.enabled;
    if selected {
        fill = p.accent_fill;
        stroke = Stroke::new(1.0, p.accent);
    }
    let casts_shadow = matches!(variant, ButtonVariant::Secondary | ButtonVariant::Danger);
    if casts_shadow && !p.is_dark && state.enabled && !state.pressed && !selected {
        painter.add(p.control_shadow.as_shape(rect, radius));
    }
    painter.rect(rect, radius, fill, stroke, egui::StrokeKind::Inside);
    if state.focused {
        painter.rect_stroke(
            rect.expand(1.0),
            CornerRadius::same(radius.nw.saturating_add(1)),
            Stroke::new(2.0, p.accent),
            egui::StrokeKind::Outside,
        );
    }
    text
}

/// Snaps a point to whole physical pixels.
fn snap_pos(pos: Pos2, ppp: f32) -> Pos2 {
    if ppp > 0.0 {
        Pos2::new((pos.x * ppp).round() / ppp, (pos.y * ppp).round() / ppp)
    } else {
        pos
    }
}

/// Animated hover progress + interaction state for a custom-painted button response.
fn button_state(ui: &Ui, resp: &Response, selected: bool) -> ButtonState {
    let enabled = ui.is_enabled();
    let hover_t = if enabled {
        ui.ctx()
            .animate_bool_with_time(resp.id.with("hover"), resp.hovered(), 0.10)
    } else {
        0.0
    };
    ButtonState {
        hover_t,
        pressed: enabled && resp.is_pointer_button_down_on(),
        enabled,
        focused: resp.has_focus(),
        selected,
    }
}

/// Gap between a leading glyph and the label of a [`StudioButton`].
const BUTTON_GLYPH_GAP: f32 = 5.0;

/// Unified custom-painted studio button (see [`ButtonVariant`] / [`ButtonSize`]).
///
/// Implements [`egui::Widget`], so `ui.add(..)` and `ui.add_enabled(..)` both work. Layout never
/// changes with state (`expansion == 0`); hover fades over 100 ms; keyboard focus draws a 2px
/// `accent` ring. Explicit `RichText` sizes / colors win over the tier defaults.
pub(crate) struct StudioButton<'a> {
    text: WidgetText,
    p: &'a ThemePalette,
    variant: ButtonVariant,
    size: ButtonSize,
    min_width: f32,
    selected: bool,
    glyph: Option<GlyphKind>,
}

impl<'a> StudioButton<'a> {
    /// Text button.
    pub(crate) fn new(
        p: &'a ThemePalette,
        variant: ButtonVariant,
        size: ButtonSize,
        text: impl Into<WidgetText>,
    ) -> Self {
        Self {
            text: text.into(),
            p,
            variant,
            size,
            min_width: 0.0,
            selected: false,
            glyph: None,
        }
    }

    /// Square icon-only button (edge = [`ButtonSize::min_height`]).
    pub(crate) fn icon(
        p: &'a ThemePalette,
        variant: ButtonVariant,
        size: ButtonSize,
        glyph: GlyphKind,
    ) -> Self {
        Self::new(p, variant, size, "").glyph(glyph)
    }

    /// Minimum outer width.
    #[must_use]
    pub(crate) fn min_width(mut self, min_width: f32) -> Self {
        self.min_width = min_width;
        self
    }

    /// Toggle-on state (`accent_fill` + 1px `accent`).
    #[must_use]
    pub(crate) fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Leading vector glyph (or the only content when the label is empty).
    #[must_use]
    pub(crate) fn glyph(mut self, glyph: GlyphKind) -> Self {
        self.glyph = Some(glyph);
        self
    }
}

impl egui::Widget for StudioButton<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let Self {
            text,
            p,
            variant,
            size,
            min_width,
            selected,
            glyph,
        } = self;
        let pad = size.padding();
        let min_h = size.min_height();
        let galley = (!text.is_empty()).then(|| {
            text.into_galley(
                ui,
                Some(TextWrapMode::Extend),
                f32::INFINITY,
                FontId::proportional(size.font_size()),
            )
        });
        let glyph_side = (size.font_size() + 2.5).round();
        let text_size = galley.as_ref().map_or(Vec2::ZERO, |g| g.size());
        let icon_only = galley.is_none() && glyph.is_some();
        let content_w = match (glyph.is_some(), galley.is_some()) {
            (true, true) => glyph_side + BUTTON_GLYPH_GAP + text_size.x,
            (true, false) => glyph_side,
            (false, true) => text_size.x,
            (false, false) => 0.0,
        };
        let width = if icon_only {
            min_h.max(min_width)
        } else {
            (content_w + 2.0 * pad.x).max(min_width).max(min_h)
        };
        let height = min_h.max(text_size.y + 2.0 * pad.y);
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
        let label = galley
            .as_ref()
            .map_or_else(String::new, |g| g.text().to_owned());
        resp.widget_info(|| {
            if selected {
                egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, &label)
            } else {
                egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label)
            }
        });
        if !ui.is_rect_visible(rect) {
            return resp;
        }

        let ppp = ui.pixels_per_point();
        let state = button_state(ui, &resp, selected);
        let rect = egui::emath::GuiRounding::round_to_pixels(rect, ppp);
        let painter = ui.painter();
        let text_color =
            paint_button_chrome(painter, rect, p, variant, size.corner_radius(p), state);
        let left = rect.center().x - content_w * 0.5;
        if let Some(glyph) = glyph {
            let color =
                if variant == ButtonVariant::Ghost && icon_only && state.enabled && !selected {
                    mix(p.text_muted, p.text_primary, state.hover_t)
                } else {
                    text_color
                };
            let glyph_rect = if icon_only {
                rect
            } else {
                Rect::from_min_size(
                    Pos2::new(left, rect.center().y - glyph_side * 0.5),
                    Vec2::splat(glyph_side),
                )
            };
            paint_glyph(painter, glyph_rect, glyph, color);
        }
        if let Some(galley) = galley {
            let x = if glyph.is_some() {
                left + glyph_side + BUTTON_GLYPH_GAP
            } else {
                left
            };
            let pos = snap_pos(Pos2::new(x, rect.center().y - galley.size().y * 0.5), ppp);
            painter.galley(pos, galley, text_color);
        }
        resp
    }
}

/// [`StudioButton`] text button.
pub(crate) fn studio_button(
    ui: &mut Ui,
    p: &ThemePalette,
    variant: ButtonVariant,
    size: ButtonSize,
    text: impl Into<WidgetText>,
) -> Response {
    ui.add(StudioButton::new(p, variant, size, text))
}

/// [`StudioButton`] text button with a minimum outer width (e.g. full-width hero actions).
#[allow(dead_code)]
pub(crate) fn studio_button_min_width(
    ui: &mut Ui,
    p: &ThemePalette,
    variant: ButtonVariant,
    size: ButtonSize,
    text: impl Into<WidgetText>,
    min_w: f32,
) -> Response {
    ui.add(StudioButton::new(p, variant, size, text).min_width(min_w))
}

/// Square [`StudioButton`] icon button (edge = [`ButtonSize::min_height`]) with a tooltip.
pub(crate) fn studio_icon_button(
    ui: &mut Ui,
    p: &ThemePalette,
    variant: ButtonVariant,
    size: ButtonSize,
    glyph: GlyphKind,
    tooltip: &str,
) -> Response {
    ui.add(StudioButton::icon(p, variant, size, glyph))
        .on_hover_text(tooltip)
}

/// Convenience studio button shortcuts on [`Ui`].
pub(crate) trait StudioUiExt {
    /// 24px [`ButtonVariant::Secondary`] [`ButtonSize::Compact`] button (replaces `small_button`).
    fn compact_button(&mut self, p: &ThemePalette, text: impl Into<WidgetText>) -> Response;
}

impl StudioUiExt for Ui {
    fn compact_button(&mut self, p: &ThemePalette, text: impl Into<WidgetText>) -> Response {
        studio_button(self, p, ButtonVariant::Secondary, ButtonSize::Compact, text)
    }
}

/// Lays out `text` on one line, truncated with `…` to `max_w`.
fn truncated_galley(
    painter: &egui::Painter,
    text: &str,
    font: FontId,
    color: Color32,
    max_w: f32,
) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(max_w.max(1.0));
    painter.layout_job(job)
}

/// Height of [`preset_tile_button`].
pub(crate) const PRESET_TILE_HEIGHT: f32 = 48.0;
/// Height of [`action_row_button`].
pub(crate) const ACTION_ROW_HEIGHT: f32 = 30.0;

/// 48px canvas preset tile ([`ButtonVariant::Subtle`] chrome): 12px `text_primary` title over a
/// 10.5px `text_muted` dimension line (left aligned, 10px padding), plus a 16px aspect-ratio box
/// on the right that previews `aspect_wh` (square / portrait / landscape).
pub(crate) fn preset_tile_button(
    ui: &mut Ui,
    p: &ThemePalette,
    title: &str,
    dims: &str,
    aspect_wh: (f32, f32),
    width: f32,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, PRESET_TILE_HEIGHT), Sense::click());
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::Button,
            ui.is_enabled(),
            format!("{title} {dims}"),
        )
    });
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let ppp = ui.pixels_per_point();
    let state = button_state(ui, &resp, false);
    let rect = egui::emath::GuiRounding::round_to_pixels(rect, ppp);
    let painter = ui.painter();
    let radius = CornerRadius::same(p.control_radius.max(6));
    let text_color = paint_button_chrome(painter, rect, p, ButtonVariant::Subtle, radius, state);

    const PAD: f32 = 10.0;
    const BOX: f32 = 16.0;
    let (aw, ah) = (aspect_wh.0.max(1.0), aspect_wh.1.max(1.0));
    let (bw, bh) = if aw >= ah {
        (BOX, (BOX * ah / aw).max(6.0))
    } else {
        ((BOX * aw / ah).max(6.0), BOX)
    };
    let box_center = Pos2::new(rect.right() - PAD - BOX * 0.5, rect.center().y);
    let box_rect = egui::emath::GuiRounding::round_to_pixels(
        Rect::from_center_size(box_center, Vec2::new(bw, bh)),
        ppp,
    );
    painter.rect_stroke(
        box_rect,
        CornerRadius::same(2),
        Stroke::new(
            snap_stroke_width(1.0, ppp),
            mix(p.border_control, p.accent, state.hover_t),
        ),
        egui::StrokeKind::Inside,
    );

    let text_w = rect.width() - PAD * 2.0 - BOX - 8.0;
    let muted = if state.enabled {
        p.text_muted
    } else {
        text_color
    };
    let title_g = truncated_galley(
        painter,
        title,
        FontId::proportional(12.0),
        text_color,
        text_w,
    );
    let dims_g = truncated_galley(painter, dims, FontId::proportional(10.5), muted, text_w);
    let gap = 2.0;
    let top = rect.center().y - (title_g.size().y + gap + dims_g.size().y) * 0.5;
    let dims_top = top + title_g.size().y + gap;
    painter.galley(
        snap_pos(Pos2::new(rect.left() + PAD, top), ppp),
        title_g,
        text_color,
    );
    painter.galley(
        snap_pos(Pos2::new(rect.left() + PAD, dims_top), ppp),
        dims_g,
        muted,
    );
    resp
}

/// 30px full-width list action row ([`ButtonVariant::Subtle`] chrome): 12px left-aligned label,
/// optional right-aligned 10.5px muted `hint`, and a trailing vector chevron.
pub(crate) fn action_row_button(
    ui: &mut Ui,
    p: &ThemePalette,
    label: &str,
    hint: Option<&str>,
    width: f32,
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, ACTION_ROW_HEIGHT), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let ppp = ui.pixels_per_point();
    let state = button_state(ui, &resp, false);
    let rect = egui::emath::GuiRounding::round_to_pixels(rect, ppp);
    let painter = ui.painter();
    let radius = CornerRadius::same(p.control_radius.max(5));
    let text_color = paint_button_chrome(painter, rect, p, ButtonVariant::Subtle, radius, state);

    const PAD: f32 = 10.0;
    let chevron_x = rect.right() - PAD - 3.0;
    let chevron_color = if state.enabled {
        mix(p.text_muted, p.text_primary, state.hover_t)
    } else {
        text_color
    };
    paint_chevron(
        painter,
        Pos2::new(chevron_x, rect.center().y),
        3.5,
        0.0,
        Stroke::new(1.5, chevron_color),
    );
    let mut right = chevron_x - 3.0 - 8.0;
    if let Some(hint) = hint.filter(|h| !h.is_empty()) {
        let muted = if state.enabled {
            p.text_muted
        } else {
            text_color
        };
        let max_hint_w = (rect.width() * 0.45).max(24.0);
        let g = truncated_galley(painter, hint, FontId::proportional(10.5), muted, max_hint_w);
        let pos = Pos2::new(right - g.size().x, rect.center().y - g.size().y * 0.5);
        right = pos.x - 8.0;
        painter.galley(snap_pos(pos, ppp), g, muted);
    }
    let label_w = right - (rect.left() + PAD);
    let g = truncated_galley(
        painter,
        label,
        FontId::proportional(12.0),
        text_color,
        label_w,
    );
    let pos = Pos2::new(rect.left() + PAD, rect.center().y - g.size().y * 0.5);
    painter.galley(snap_pos(pos, ppp), g, text_color);
    resp
}

/// Height of [`studio_search_field`].
pub(crate) const SEARCH_FIELD_HEIGHT: f32 = 28.0;
/// Right-side space reserved inside [`studio_search_field`] for the clear button.
const SEARCH_CLEAR_RESERVE: f32 = 24.0;

/// Rect of the integrated clear (`×`) button inside a [`studio_search_field`] occupying `field`.
pub(crate) fn search_field_clear_rect(field: Rect) -> Rect {
    Rect::from_center_size(
        Pos2::new(
            field.right() - SEARCH_CLEAR_RESERVE * 0.5 - 2.0,
            field.center().y,
        ),
        Vec2::splat(20.0),
    )
}

/// Fluent-style 28px search box spanning exactly `width`: leading magnifier, frameless single-line
/// text edit, an integrated right-aligned clear (`×`) button inside the box (only while non-empty),
/// `border_control` / `border_control_hover` outline, and a 1px `accent` outline plus 2px `accent`
/// bottom underline while focused. `Esc` is left to the host (modal close).
pub(crate) fn studio_search_field(
    ui: &mut Ui,
    p: &ThemePalette,
    text: &mut String,
    hint: &str,
    width: f32,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
) -> Response {
    let id = ui.make_persistent_id(id_salt);
    let text_id = id.with("edit");
    let (rect, bg_resp) =
        ui.allocate_exact_size(Vec2::new(width, SEARCH_FIELD_HEIGHT), Sense::click());
    let ppp = ui.pixels_per_point();
    let rect = egui::emath::GuiRounding::round_to_pixels(rect, ppp);
    let bg_idx = ui.painter().add(Shape::Noop);

    const PAD: f32 = 8.0;
    const GLYPH: f32 = 14.0;
    let glyph_rect = Rect::from_center_size(
        Pos2::new(rect.left() + PAD + GLYPH * 0.5, rect.center().y),
        Vec2::splat(GLYPH),
    );
    paint_glyph(ui.painter(), glyph_rect, GlyphKind::Search, p.text_muted);

    let text_rect = Rect::from_min_max(
        Pos2::new(glyph_rect.right() + 6.0, rect.top() + 1.0),
        Pos2::new(rect.right() - SEARCH_CLEAR_RESERVE, rect.bottom() - 1.0),
    );
    let mut resp = ui.put(
        text_rect,
        egui::TextEdit::singleline(text)
            .id(text_id)
            .hint_text(hint)
            .frame(Frame::NONE)
            .margin(Margin::ZERO)
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(text_rect.width()),
    );
    if bg_resp.clicked() {
        ui.memory_mut(|m| m.request_focus(text_id));
    }

    if !text.is_empty() {
        let clear_rect = search_field_clear_rect(rect);
        let clear = ui
            .interact(clear_rect, id.with("clear"), Sense::click())
            .on_hover_text("Clear");
        if clear.hovered() || clear.is_pointer_button_down_on() {
            ui.painter()
                .rect_filled(clear_rect, CornerRadius::same(5), p.ghost_hover);
        }
        let color = if clear.hovered() {
            p.text_primary
        } else {
            p.text_muted
        };
        paint_glyph(ui.painter(), clear_rect, GlyphKind::Close, color);
        if clear.clicked() {
            text.clear();
            resp.mark_changed();
            ui.memory_mut(|m| m.request_focus(text_id));
        }
    }

    let focused = resp.has_focus() || ui.memory(|m| m.has_focus(text_id));
    let hovered = ui.rect_contains_pointer(rect);
    let fill = if p.is_dark { p.well_bg } else { p.control_bg };
    let border = if focused {
        p.accent
    } else if hovered {
        p.border_control_hover
    } else {
        p.border_control
    };
    let radius = CornerRadius::same(p.control_radius.max(4));
    let mut shapes = vec![Shape::Rect(egui::epaint::RectShape::new(
        rect,
        radius,
        fill,
        Stroke::new(snap_stroke_width(1.0, ppp), border),
        egui::StrokeKind::Inside,
    ))];
    if focused {
        let underline = Rect::from_min_max(
            Pos2::new(rect.left(), rect.bottom() - 2.0),
            rect.right_bottom(),
        );
        shapes.push(Shape::Rect(egui::epaint::RectShape::filled(
            underline,
            CornerRadius {
                nw: 0,
                ne: 0,
                sw: radius.sw,
                se: radius.se,
            },
            p.accent,
        )));
    }
    ui.painter().set(bg_idx, Shape::Vec(shapes));
    resp
}

/// Edge length of the [`studio_checkbox`] box.
pub(crate) const CHECKBOX_SIZE: f32 = 16.0;
/// Outer size of the [`toggle_switch`] pill track.
pub(crate) const TOGGLE_SIZE: Vec2 = Vec2::new(34.0, 18.0);
/// Diameter of the [`toggle_switch`] thumb.
const TOGGLE_KNOB: f32 = 12.0;
/// Gap between a check / toggle indicator and its label.
const CONTROL_LABEL_GAP: f32 = 8.0;
/// State transition time for checkbox / toggle animations.
const CONTROL_ANIM_TIME: f32 = 0.12;

/// Lays out an optional control label (12px proportional fallback; explicit `RichText` sizes
/// win). Empty labels yield `None` so inline indicators allocate only their own box.
fn layout_control_label(ui: &Ui, label: WidgetText) -> Option<Arc<Galley>> {
    if label.is_empty() {
        return None;
    }
    Some(label.into_galley(
        ui,
        Some(TextWrapMode::Extend),
        f32::INFINITY,
        FontId::proportional(12.0),
    ))
}

/// Allocates `[indicator] [gap] [label]` as one clickable widget and returns the pixel-snapped
/// indicator rect, the label galley, and the response.
fn allocate_labeled_control(
    ui: &mut Ui,
    indicator: Vec2,
    label: WidgetText,
) -> (Rect, Option<Arc<Galley>>, Response) {
    let galley = layout_control_label(ui, label);
    let label_size = galley.as_ref().map_or(Vec2::ZERO, |g| g.size());
    let width = indicator.x
        + galley
            .as_ref()
            .map_or(0.0, |_| CONTROL_LABEL_GAP + label_size.x);
    let height = indicator
        .y
        .max(label_size.y)
        .max(ui.spacing().interact_size.y);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    let indicator_rect = egui::emath::GuiRounding::round_to_pixels(
        Rect::from_min_size(
            Pos2::new(rect.left(), rect.center().y - indicator.y * 0.5),
            indicator,
        ),
        ui.pixels_per_point(),
    );
    (indicator_rect, galley, resp)
}

/// Paints the label galley right of `indicator` (vertically centered on the widget row).
fn paint_control_label(
    ui: &Ui,
    p: &ThemePalette,
    resp: &Response,
    indicator: Rect,
    galley: Option<Arc<Galley>>,
) {
    if let Some(galley) = galley {
        let pos = Pos2::new(
            indicator.right() + CONTROL_LABEL_GAP,
            resp.rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(pos, galley, p.text_primary);
    }
}

/// Toggles `checked` on click and wires accessibility (`Role`, selected state, label text).
fn toggle_on_click(
    ui: &Ui,
    resp: &mut Response,
    checked: &mut bool,
    role: egui::Role,
    galley: Option<&Arc<Galley>>,
) {
    if resp.clicked() {
        *checked = !*checked;
        resp.mark_changed();
    }
    let text = galley.map_or_else(String::new, |g| g.text().to_owned());
    let selected = *checked;
    let enabled = ui.is_enabled();
    resp.widget_info(|| egui::WidgetInfo::selected(role, enabled, selected, &text));
}

/// Custom-painted studio checkbox: a 16×16 rounded-4 box that animates from a recessed
/// `well_bg` + `border_control` well into a solid `accent` fill with a crisp white checkmark.
///
/// Hover / pressed states follow `border_control_hover` (unchecked) and `accent_hover` /
/// `accent_pressed` (checked). Keyboard focus draws a 2px `accent` ring. Pass `""` for an
/// inline box without a label.
pub(crate) fn studio_checkbox(
    ui: &mut Ui,
    p: &ThemePalette,
    checked: &mut bool,
    label: impl Into<WidgetText>,
) -> Response {
    let (box_rect, galley, mut resp) =
        allocate_labeled_control(ui, Vec2::splat(CHECKBOX_SIZE), label.into());
    toggle_on_click(
        ui,
        &mut resp,
        checked,
        egui::Role::CheckBox,
        galley.as_ref(),
    );
    if !ui.is_rect_visible(resp.rect) {
        return resp;
    }

    let t = ui.ctx().animate_bool_with_time(
        resp.id.with("studio_checkbox"),
        *checked,
        CONTROL_ANIM_TIME,
    );
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();
    let on_fill = if pressed {
        p.accent_pressed
    } else if hovered {
        p.accent_hover
    } else {
        p.accent
    };
    let off_border = if hovered || pressed {
        p.border_control_hover
    } else {
        p.border_control
    };
    let radius = CornerRadius::same(4);
    let painter = ui.painter();
    painter.rect(
        box_rect,
        radius,
        mix(p.well_bg, on_fill, t),
        Stroke::new(1.0, mix(off_border, on_fill, t)),
        egui::StrokeKind::Inside,
    );
    if t > 0.0 {
        paint_checkmark(painter, box_rect, p.on_accent.gamma_multiply(t), t);
    }
    if resp.has_focus() {
        painter.rect_stroke(
            box_rect.expand(1.0),
            CornerRadius::same(5),
            Stroke::new(2.0, p.accent),
            egui::StrokeKind::Outside,
        );
    }
    paint_control_label(ui, p, &resp, box_rect, galley);
    resp
}

/// Paints a crisp checkmark inside `rect`, drawn progressively by `progress` (0..=1).
fn paint_checkmark(painter: &egui::Painter, rect: Rect, color: Color32, progress: f32) {
    let c = rect.center();
    let s = rect.width() / CHECKBOX_SIZE;
    let a = c + Vec2::new(-3.6, 0.2) * s;
    let b = c + Vec2::new(-1.1, 2.7) * s;
    let d = c + Vec2::new(3.8, -2.6) * s;
    let first = (a - b).length();
    let second = (d - b).length();
    let drawn = (first + second) * progress.clamp(0.0, 1.0);
    let mut pts = vec![a];
    if drawn <= first {
        pts.push(a + (b - a) * (drawn / first));
    } else {
        pts.push(b);
        pts.push(b + (d - b) * ((drawn - first) / second));
    }
    painter.add(Shape::line(pts, Stroke::new(1.8, color)));
}

/// Win11-style 34×18 pill toggle switch for persistent mode / settings flags.
///
/// Off: recessed `well_bg` track + `border_control` outline + `text_muted` thumb. On: solid
/// `accent` track (`accent_hover` / `accent_pressed` on hover / press) + white thumb. The 12px
/// thumb slides smoothly between ends; keyboard focus draws a 2px `accent` ring.
pub(crate) fn toggle_switch(
    ui: &mut Ui,
    p: &ThemePalette,
    checked: &mut bool,
    label: impl Into<WidgetText>,
) -> Response {
    let (track, galley, mut resp) = allocate_labeled_control(ui, TOGGLE_SIZE, label.into());
    toggle_on_click(ui, &mut resp, checked, egui::Role::Switch, galley.as_ref());
    if !ui.is_rect_visible(resp.rect) {
        return resp;
    }

    let t =
        ui.ctx()
            .animate_bool_with_time(resp.id.with("toggle_switch"), *checked, CONTROL_ANIM_TIME);
    let hovered = resp.hovered();
    let pressed = resp.is_pointer_button_down_on();
    let on_fill = if pressed {
        p.accent_pressed
    } else if hovered {
        p.accent_hover
    } else {
        p.accent
    };
    let off_border = if hovered || pressed {
        p.border_control_hover
    } else {
        p.border_control
    };
    let radius = CornerRadius::same((TOGGLE_SIZE.y * 0.5) as u8);
    let painter = ui.painter();
    painter.rect(
        track,
        radius,
        mix(p.well_bg, on_fill, t),
        Stroke::new(1.0, mix(off_border, on_fill, t)),
        egui::StrokeKind::Inside,
    );
    let inset = (TOGGLE_SIZE.y - TOGGLE_KNOB) * 0.5;
    let x_off = track.left() + inset + TOGGLE_KNOB * 0.5;
    let x_on = track.right() - inset - TOGGLE_KNOB * 0.5;
    let knob_center = Pos2::new(x_off + (x_on - x_off) * t, track.center().y);
    painter.circle_filled(
        knob_center,
        TOGGLE_KNOB * 0.5,
        mix(p.text_muted, p.on_accent, t),
    );
    if resp.has_focus() {
        painter.rect_stroke(
            track.expand(1.0),
            CornerRadius::same(radius.nw.saturating_add(1)),
            Stroke::new(2.0, p.accent),
            egui::StrokeKind::Outside,
        );
    }
    paint_control_label(ui, p, &resp, track, galley);
    resp
}

/// Paints a `>`-shaped chevron centered on `center`, rotated clockwise by `angle` radians.
pub(crate) fn paint_chevron(
    painter: &egui::Painter,
    center: Pos2,
    half: f32,
    angle: f32,
    stroke: Stroke,
) {
    let (sin, cos) = angle.sin_cos();
    let rot = |v: Vec2| center + Vec2::new(v.x * cos - v.y * sin, v.x * sin + v.y * cos);
    let pts = vec![
        rot(Vec2::new(-half * 0.5, -half)),
        rot(Vec2::new(half * 0.5, 0.0)),
        rot(Vec2::new(-half * 0.5, half)),
    ];
    painter.add(Shape::line(pts, stroke));
}

/// Vector chevron for [`egui::CollapsingHeader::icon`]: rotates smoothly from `>` (closed) to
/// `v` (open) with a 1.5px stroke, `text_muted` at rest and `text_primary` on hover.
pub(crate) fn chevron_collapsing_icon(ui: &mut Ui, openness: f32, response: &Response) {
    let visuals = ui.visuals();
    let color = if response.hovered() {
        visuals.widgets.noninteractive.fg_stroke.color
    } else {
        visuals.weak_text_color()
    };
    let half = (response.rect.height().min(response.rect.width()) * 0.25).clamp(2.5, 4.0);
    let angle = openness.clamp(0.0, 1.0) * std::f32::consts::FRAC_PI_2;
    paint_chevron(
        ui.painter(),
        response.rect.center(),
        half,
        angle,
        Stroke::new(1.5, color),
    );
}

/// Height of [`studio_combo`] popup rows.
pub(crate) const COMBO_ROW_HEIGHT: f32 = 26.0;

/// Solid studio dropdown button chrome (applied to the scope that hosts the [`egui::ComboBox`]):
/// `control_bg` + `border_control` at rest, `control_hover` + `border_control_hover` on hover,
/// `control_pressed` while pressed and an `accent` outline while the popup is open.
pub(crate) fn apply_studio_combo_style(style: &mut egui::Style, p: &ThemePalette) {
    let radius = CornerRadius::same(p.control_radius);
    let v = &mut style.visuals;
    v.menu_corner_radius = CornerRadius::same(8);
    let w = &mut v.widgets;
    for (state, fill, border) in [
        (&mut w.inactive, p.control_bg, p.border_control),
        (&mut w.hovered, p.control_hover, p.border_control_hover),
        (&mut w.active, p.control_pressed, p.border_control_hover),
        (&mut w.open, p.control_hover, p.accent),
    ] {
        state.weak_bg_fill = fill;
        state.bg_fill = fill;
        state.bg_stroke = Stroke::new(1.0, border);
        state.fg_stroke = Stroke::new(1.0, p.text_primary);
        state.corner_radius = radius;
        state.expansion = 0.0;
    }
    style.spacing.button_padding = Vec2::new(8.0, 3.0);
}

/// Popup style for [`studio_combo`] menus: 26px borderless rows, `ghost_hover` row hover, soft
/// `accent_fill` selection, 8px menu corners on an opaque `menu_bg` card.
fn studio_combo_popup_style(p: &ThemePalette) -> egui::style::StyleModifier {
    let menu_bg = p.menu_bg;
    let border = p.border_control;
    let hover = p.ghost_hover;
    let pressed = p.control_pressed;
    let accent = p.accent;
    let accent_fill = p.accent_fill;
    let text = p.text_primary;
    egui::style::StyleModifier::new(move |style: &mut egui::Style| {
        style.spacing.interact_size.y = COMBO_ROW_HEIGHT;
        style.spacing.button_padding = Vec2::new(8.0, 0.0);
        style.spacing.item_spacing.y = 1.0;
        style.spacing.menu_margin = Margin::same(4);
        let v = &mut style.visuals;
        v.menu_corner_radius = CornerRadius::same(8);
        v.window_fill = menu_bg;
        v.window_stroke = Stroke::new(1.0, border);
        v.selection.bg_fill = accent_fill;
        v.selection.stroke = Stroke::new(1.0, accent);
        let w = &mut v.widgets;
        for (state, fill) in [
            (&mut w.inactive, Color32::TRANSPARENT),
            (&mut w.hovered, hover),
            (&mut w.active, pressed),
            (&mut w.open, hover),
        ] {
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::NONE;
            state.fg_stroke = Stroke::new(1.0, text);
            state.corner_radius = CornerRadius::same(5);
            state.expansion = 0.0;
        }
    })
}

/// Shows `combo` with the studio dropdown chrome ([`apply_studio_combo_style`]), a vector
/// chevron that flips while open, and 26px popup rows. The host row height
/// (`interact_size.y`) is kept, so toolbar combos keep their toolbar height.
pub(crate) fn studio_combo<R>(
    ui: &mut Ui,
    p: &ThemePalette,
    combo: egui::ComboBox<'_>,
    add_contents: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    let muted = p.text_muted;
    let primary = p.text_primary;
    let popup_style = studio_combo_popup_style(p);
    ui.scope(|ui| {
        apply_studio_combo_style(ui.style_mut(), p);
        combo
            .icon(move |ui, rect, _visuals, is_open| {
                let color = if is_open { primary } else { muted };
                let angle = if is_open {
                    -std::f32::consts::FRAC_PI_2
                } else {
                    std::f32::consts::FRAC_PI_2
                };
                let half = (rect.height().min(rect.width()) * 0.22).clamp(2.5, 3.5);
                paint_chevron(
                    ui.painter(),
                    rect.center(),
                    half,
                    angle,
                    Stroke::new(1.5, color),
                );
            })
            .popup_style(popup_style)
            .show_ui(ui, add_contents)
    })
    .inner
}

/// Visual role of a modal / banner action button.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum DialogButtonKind {
    /// Filled accent call-to-action (Save / Export / Restore).
    Primary,
    /// Solid neutral button (Cancel).
    Secondary,
    /// Neutral button with danger text; tints red on hover (Don't Save / Discard).
    Destructive,
}

/// Height of modal footer action buttons.
pub(crate) const DIALOG_BUTTON_HEIGHT: f32 = 32.0;

/// Custom-painted dialog action button with hover / pressed states, a subtle Light-mode control
/// shadow, and a crisp 2px `accent` keyboard focus ring.
pub(crate) fn dialog_button(
    ui: &mut Ui,
    p: &ThemePalette,
    kind: DialogButtonKind,
    text: &str,
    min_w: f32,
) -> Response {
    dialog_button_sized(ui, p, kind, text, min_w, DIALOG_BUTTON_HEIGHT, 13.0)
}

/// [`dialog_button`] with an explicit height and font size (compact banner variant).
pub(crate) fn dialog_button_sized(
    ui: &mut Ui,
    p: &ThemePalette,
    kind: DialogButtonKind,
    text: &str,
    min_w: f32,
    height: f32,
    font_size: f32,
) -> Response {
    let font = FontId::proportional(font_size);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, Color32::PLACEHOLDER);
    let width = (galley.size().x + 2.0 * (height * 0.5).max(12.0)).max(min_w);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
    if !ui.is_rect_visible(rect) {
        return resp;
    }

    let state = button_state(ui, &resp, false);
    let radius = CornerRadius::same(p.control_radius.max(5));
    let painter = ui.painter();
    let text_color = paint_button_chrome(painter, rect, p, kind.into(), radius, state);
    let galley =
        painter.layout_no_wrap(text.to_owned(), FontId::proportional(font_size), text_color);
    let text_pos = rect.center() - galley.size() * 0.5;
    painter.galley(text_pos, galley, text_color);
    resp
}

/// Icon shown in the confirmation modal header badge.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ModalIcon {
    /// Save / unsaved-changes prompt (accent badge).
    Save,
    /// Compatibility / data-loss warning (warning badge).
    Warning,
}

/// Outcome of a [`confirm_modal`] frame.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum ModalChoice {
    Primary,
    Destructive,
    Cancel,
}

/// Content of a frameless confirmation modal card.
pub(crate) struct ConfirmModal<'a> {
    pub(crate) id: Id,
    pub(crate) icon: ModalIcon,
    pub(crate) title: &'a str,
    pub(crate) body: &'a str,
    pub(crate) primary: &'a str,
    /// Optional destructive action ("Don't Save"), bound to `Alt+N`.
    pub(crate) destructive: Option<&'a str>,
    pub(crate) cancel: &'a str,
    /// Preferred card width in points (clamped to `screen_w - 48`).
    pub(crate) width: f32,
}

/// Result of [`confirm_modal`].
pub(crate) struct ConfirmModalResponse {
    pub(crate) choice: Option<ModalChoice>,
    /// Outer rect of the card (excluding the backdrop).
    pub(crate) card_rect: Rect,
}

/// Entrance progress (0 → 1 over ~120 ms) for the modal `id`, restarting whenever the modal was
/// not rendered on the previous pass.
fn modal_entrance_t(ctx: &egui::Context, id: Id) -> f32 {
    const DURATION: f64 = 0.12;
    let now = ctx.input(|i| i.time);
    let pass = ctx.cumulative_pass_nr();
    let key = id.with("saier_modal_entrance");
    let start = ctx.data_mut(|d| {
        let entry = d.get_temp::<(f64, u64)>(key);
        let start = match entry {
            Some((start, last_pass)) if last_pass.saturating_add(1) >= pass => start,
            _ => now,
        };
        d.insert_temp(key, (start, pass));
        start
    });
    let t = ((now - start) / DURATION).clamp(0.0, 1.0) as f32;
    if t < 1.0 {
        ctx.request_repaint();
    }
    // Ease-out cubic.
    1.0 - (1.0 - t).powi(3)
}

/// Renders a frameless modern confirmation modal card using [`egui::Modal`]:
/// darker `scrim` backdrop (clicks on it do **not** dismiss), icon badge + semibold title, muted
/// body, optional `extra` content (bounded by [`clamp_modal_height`]), and a subtle footer action
/// bar that respects [`DialogButtonOrder::current`].
///
/// Keyboard: `Enter` / `KpEnter` triggers the primary action (unless another dialog button holds
/// keyboard focus, in which case egui activates that button), `Alt+N` triggers the destructive
/// action. `Esc` is handled by the desktop event loop (`has_blocking_modal`).
pub(crate) fn confirm_modal(
    ctx: &egui::Context,
    p: &ThemePalette,
    modal: &ConfirmModal<'_>,
    extra: impl FnOnce(&mut Ui, f32),
) -> ConfirmModalResponse {
    let screen = ctx.content_rect();
    let width = modal.width.min(screen.width() - 48.0).max(240.0);
    let max_h = clamp_modal_height(screen.height(), 48.0, 160.0, 680.0);
    let t = modal_entrance_t(ctx, modal.id);
    let area = egui::Modal::default_area(modal.id)
        .anchor(egui::Align2::CENTER_CENTER, Vec2::new(0.0, (1.0 - t) * 8.0));

    let shown = egui::Modal::new(modal.id)
        .area(area)
        .backdrop_color(p.scrim)
        .frame(Frame::NONE)
        .show(ctx, |ui| {
            ui.multiply_opacity(t);
            let card = modal_card_frame(p).show(ui, |ui| {
                ui.set_width(width - 2.0);
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);

                Frame::new()
                    .inner_margin(Margin {
                        left: 24,
                        right: 24,
                        top: 20,
                        bottom: 16,
                    })
                    .show(ui, |ui| {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            paint_modal_badge(ui, p, modal.icon);
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.0;
                                ui.add_space(5.0);
                                ui.add(
                                    egui::Label::new(
                                        title_text(ui.ctx(), modal.title, 15.0)
                                            .color(p.text_primary),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(6.0);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(modal.body)
                                            .size(12.5)
                                            .line_height(Some(19.0))
                                            .color(p.text_muted),
                                    )
                                    .wrap(),
                                );
                                // Budget for extra content: card cap minus header/footer chrome.
                                extra(ui, (max_h - 200.0).max(80.0));
                            });
                        });
                    });

                let footer = Frame::new()
                    .fill(p.modal_footer_bg)
                    .corner_radius(CornerRadius {
                        nw: 0,
                        ne: 0,
                        sw: p.panel_radius.saturating_sub(1),
                        se: p.panel_radius.saturating_sub(1),
                    })
                    .inner_margin(Margin::symmetric(24, 16))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        render_modal_buttons(ui, p, modal)
                    });
                let top = footer.response.rect.top();
                ui.painter().hline(
                    footer.response.rect.x_range(),
                    top,
                    Stroke::new(1.0, p.border_subtle),
                );
                footer.inner
            });
            let (mut choice, any_focused) = card.inner;
            if choice.is_none() {
                let enter =
                    !any_focused && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
                if enter {
                    choice = Some(ModalChoice::Primary);
                } else if modal.destructive.is_some()
                    && ui.input_mut(|i| i.consume_key(Modifiers::ALT, Key::N))
                {
                    choice = Some(ModalChoice::Destructive);
                }
            }
            (choice, card.response.rect)
        });

    let (choice, card_rect) = shown.inner;
    ConfirmModalResponse { choice, card_rect }
}

fn paint_modal_badge(ui: &mut Ui, p: &ThemePalette, icon: ModalIcon) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(32.0), Sense::hover());
    let (bg, fg) = match icon {
        ModalIcon::Save => (p.accent_fill, p.accent),
        ModalIcon::Warning => (p.warning_fill, p.warning),
    };
    ui.painter().rect_filled(rect, CornerRadius::same(8), bg);
    let glyph_rect = Rect::from_center_size(rect.center(), Vec2::splat(18.0));
    match icon {
        ModalIcon::Save => paint_icon(ui.painter(), glyph_rect, IconKind::Save, fg, 1.5),
        ModalIcon::Warning => paint_glyph(ui.painter(), glyph_rect, GlyphKind::Warning, fg),
    }
}

/// Lays out the footer buttons per [`DialogButtonOrder::current`] and returns the clicked choice
/// plus whether any of the buttons currently holds keyboard focus.
fn render_modal_buttons(
    ui: &mut Ui,
    p: &ThemePalette,
    modal: &ConfirmModal<'_>,
) -> (Option<ModalChoice>, bool) {
    const MIN_W: f32 = 96.0;
    let mut choice = None;
    let mut any_focused = false;
    let mut button = |ui: &mut Ui, kind: DialogButtonKind, text: &str, c: ModalChoice| {
        let resp = dialog_button(ui, p, kind, text, MIN_W);
        any_focused |= resp.has_focus();
        if resp.clicked() {
            choice = Some(c);
        }
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        if DialogButtonOrder::current().primary_on_right() {
            // macOS: [Don't Save] ............ [Cancel] [Save]
            if let Some(text) = modal.destructive {
                button(
                    ui,
                    DialogButtonKind::Destructive,
                    text,
                    ModalChoice::Destructive,
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                button(
                    ui,
                    DialogButtonKind::Primary,
                    modal.primary,
                    ModalChoice::Primary,
                );
                button(
                    ui,
                    DialogButtonKind::Secondary,
                    modal.cancel,
                    ModalChoice::Cancel,
                );
            });
        } else {
            // Windows / Linux: ............ [Save] [Don't Save] [Cancel]
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                button(
                    ui,
                    DialogButtonKind::Secondary,
                    modal.cancel,
                    ModalChoice::Cancel,
                );
                if let Some(text) = modal.destructive {
                    button(
                        ui,
                        DialogButtonKind::Destructive,
                        text,
                        ModalChoice::Destructive,
                    );
                }
                button(
                    ui,
                    DialogButtonKind::Primary,
                    modal.primary,
                    ModalChoice::Primary,
                );
            });
        }
    });
    (choice, any_focused)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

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

    #[test]
    fn derived_modal_and_state_tokens_are_well_formed() {
        for spec in [ThemeSpec::saier_light(), ThemeSpec::saier_dark()] {
            let p = ThemePalette::from_spec(&spec);
            assert!(
                (60..=170).contains(&p.scrim.a()),
                "scrim must darken without blacking out (alpha {})",
                p.scrim.a()
            );
            assert_eq!(p.modal_bg.a(), 255, "modal card must be opaque");
            assert_eq!(p.modal_footer_bg.a(), 255, "modal footer must be opaque");
            assert_eq!(p.control_pressed.a(), 255);
            assert_eq!(p.accent_hover.a(), 255);
            assert_eq!(p.accent_pressed.a(), 255);
            assert_ne!(p.accent_hover, p.accent);
            assert_ne!(p.accent_pressed, p.accent);
            assert_ne!(p.control_pressed, p.control_bg);
            assert!(p.danger_fill.a() > 0 && p.danger_fill.a() < 64);
            assert!(p.warning_fill.a() > 0 && p.warning_fill.a() < 64);
        }
    }

    #[test]
    fn apply_theme_disables_expansion_and_tunes_rhythm() {
        for spec in [ThemeSpec::saier_light(), ThemeSpec::saier_dark()] {
            let p = ThemePalette::from_spec(&spec);
            let ctx = egui::Context::default();
            apply_theme(&ctx, &spec);
            let style = ctx.global_style();
            let w = &style.visuals.widgets;
            for state in [
                &w.noninteractive,
                &w.inactive,
                &w.hovered,
                &w.active,
                &w.open,
            ] {
                assert!(state.expansion.abs() < f32::EPSILON);
                assert!((state.fg_stroke.width - 1.0).abs() < f32::EPSILON);
            }
            // Solid standard buttons, opaque pressed fill, accent reserved for open/focus.
            assert_eq!(w.inactive.weak_bg_fill, p.control_bg);
            assert_eq!(w.active.weak_bg_fill, p.control_pressed);
            assert_eq!(w.active.bg_stroke.color, p.border_control_hover);
            assert!(!style.visuals.window_highlight_topmost);
            assert!(!style.visuals.indent_has_left_vline);
            assert!(style.spacing.interact_size.y >= 24.0);
            assert!(style
                .text_styles
                .contains_key(&TextStyle::Name("caption".into())));
        }
    }

    #[test]
    fn studio_slider_style_separates_knob_from_groove_and_uses_opaque_accent_fill() {
        for spec in [ThemeSpec::saier_light(), ThemeSpec::saier_dark()] {
            let p = ThemePalette::from_spec(&spec);
            let ctx = egui::Context::default();
            apply_theme(&ctx, &spec);
            let mut style = (*ctx.global_style()).clone();
            assert_eq!(style.visuals.widgets.inactive.bg_fill, p.well_bg);
            apply_studio_slider_style(&mut style, &p);
            assert_eq!(style.visuals.widgets.inactive.bg_fill, p.control_bg);
            assert_eq!(style.visuals.widgets.active.bg_fill, p.control_pressed);
            assert_eq!(style.visuals.selection.bg_fill, p.accent);
            assert_eq!(style.visuals.selection.bg_fill.a(), 255);
        }
    }

    /// Runs one UI pass at `time` with optional pointer `events`, returning painted shapes.
    fn run_pass(
        ctx: &egui::Context,
        time: f64,
        events: Vec<egui::Event>,
        mut add: impl FnMut(&mut Ui),
    ) -> Vec<Shape> {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut output = ctx.run_ui(input, |ui| add(ui));
        output.textures_delta.clear();
        output.shapes.into_iter().map(|c| c.shape).collect()
    }

    fn flatten(shapes: Vec<Shape>) -> Vec<Shape> {
        let mut out = Vec::new();
        for s in shapes {
            match s {
                Shape::Vec(inner) => out.extend(flatten(inner)),
                other => out.push(other),
            }
        }
        out
    }

    fn has_rect_fill(shapes: &[Shape], fill: Color32) -> bool {
        shapes
            .iter()
            .any(|s| matches!(s, Shape::Rect(r) if r.fill == fill))
    }

    fn click_events(pos: Pos2, pressed: bool) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]
    }

    /// Clicks the widget whose rect is `rect` over three passes (hover, press, release).
    fn click_widget(ctx: &egui::Context, rect: Rect, add: &mut impl FnMut(&mut Ui)) {
        let c = rect.center();
        run_pass(ctx, 1.0, vec![egui::Event::PointerMoved(c)], &mut *add);
        run_pass(ctx, 1.05, click_events(c, true), &mut *add);
        run_pass(ctx, 1.1, click_events(c, false), &mut *add);
    }

    #[test]
    fn studio_checkbox_toggles_and_paints_recessed_then_accent_box() {
        for spec in [ThemeSpec::saier_light(), ThemeSpec::saier_dark()] {
            let p = ThemePalette::from_spec(&spec);
            let ctx = egui::Context::default();
            apply_theme(&ctx, &spec);
            let checked = Cell::new(false);
            let rect = Cell::new(Rect::NOTHING);
            let changed = Cell::new(0_usize);
            let mut add = |ui: &mut Ui| {
                let mut value = checked.get();
                let resp = studio_checkbox(ui, &p, &mut value, "Lock");
                checked.set(value);
                rect.set(resp.rect);
                changed.set(changed.get() + usize::from(resp.changed()));
            };
            let shapes = flatten(run_pass(&ctx, 0.0, Vec::new(), &mut add));
            assert!(has_rect_fill(&shapes, p.well_bg), "unchecked box is a well");
            assert!(rect.get().height() >= CHECKBOX_SIZE);
            assert!(
                rect.get().width() > CHECKBOX_SIZE + CONTROL_LABEL_GAP,
                "label laid out"
            );
            click_widget(&ctx, rect.get(), &mut add);
            // Let the 120 ms transition settle.
            let shapes = flatten(run_pass(&ctx, 2.0, Vec::new(), &mut add));
            assert!(checked.get(), "click toggles the checkbox");
            assert_eq!(changed.get(), 1);
            assert!(
                has_rect_fill(&shapes, p.accent) || has_rect_fill(&shapes, p.accent_hover),
                "checked box is a solid accent fill"
            );
        }
    }

    #[test]
    fn studio_checkbox_without_label_allocates_only_the_box() {
        let spec = ThemeSpec::saier_dark();
        let p = ThemePalette::from_spec(&spec);
        let ctx = egui::Context::default();
        apply_theme(&ctx, &spec);
        let mut checked = true;
        let mut rect = Rect::NOTHING;
        run_pass(&ctx, 0.0, Vec::new(), |ui| {
            rect = studio_checkbox(ui, &p, &mut checked, "").rect;
        });
        assert!((rect.width() - CHECKBOX_SIZE).abs() < 0.5);
    }

    #[test]
    fn toggle_switch_slides_thumb_and_fills_accent_track() {
        for spec in [ThemeSpec::saier_light(), ThemeSpec::saier_dark()] {
            let p = ThemePalette::from_spec(&spec);
            let ctx = egui::Context::default();
            apply_theme(&ctx, &spec);
            let on = Cell::new(false);
            let rect = Cell::new(Rect::NOTHING);
            let mut add = |ui: &mut Ui| {
                let mut value = on.get();
                rect.set(toggle_switch(ui, &p, &mut value, "Autosave").rect);
                on.set(value);
            };
            let shapes = flatten(run_pass(&ctx, 0.0, Vec::new(), &mut add));
            assert!(has_rect_fill(&shapes, p.well_bg), "off track is a well");
            assert!(rect.get().width() >= TOGGLE_SIZE.x + CONTROL_LABEL_GAP);
            assert!(rect.get().height() >= TOGGLE_SIZE.y);
            let knob_x = |shapes: &[Shape], color: Color32| {
                shapes.iter().find_map(|s| match s {
                    Shape::Circle(c) if c.fill == color => Some(c.center.x),
                    _ => None,
                })
            };
            let off_x = knob_x(&shapes, mix(p.text_muted, p.on_accent, 0.0)).expect("muted thumb");

            click_widget(&ctx, rect.get(), &mut add);
            let shapes = flatten(run_pass(&ctx, 2.0, Vec::new(), &mut add));
            assert!(on.get(), "click flips the switch");
            assert!(
                has_rect_fill(&shapes, p.accent) || has_rect_fill(&shapes, p.accent_hover),
                "on track is a solid accent fill"
            );
            let on_x = knob_x(&shapes, mix(p.text_muted, p.on_accent, 1.0)).expect("white thumb");
            assert!(
                on_x - off_x >= TOGGLE_SIZE.x - TOGGLE_SIZE.y - 0.5,
                "thumb travels"
            );
        }
    }

    #[test]
    fn studio_slider_stays_solid_inside_ghost_scope() {
        for spec in [ThemeSpec::saier_light(), ThemeSpec::saier_dark()] {
            let p = ThemePalette::from_spec(&spec);
            let ctx = egui::Context::default();
            apply_theme(&ctx, &spec);

            // Style level: ghost scope blanks `weak_bg_fill`, the slider style must not care.
            let mut style = (*ctx.global_style()).clone();
            apply_ghost_style(&mut style, &p);
            assert_eq!(
                style.visuals.widgets.inactive.weak_bg_fill,
                Color32::TRANSPARENT
            );
            apply_studio_slider_style(&mut style, &p);
            let w = &style.visuals.widgets;
            assert_eq!(w.inactive.bg_fill, p.control_bg);
            assert_eq!(w.hovered.bg_fill, p.control_hover);
            assert_eq!(w.active.bg_fill, p.control_pressed);
            for state in [&w.inactive, &w.hovered, &w.active] {
                assert_eq!(state.bg_fill.a(), 255);
                assert_ne!(state.bg_stroke, Stroke::NONE);
            }

            // Paint level: the knob is a solid `control_bg` circle even inside a ghost scope.
            let mut value = 0.5_f32;
            let shapes = flatten(run_pass(&ctx, 0.0, Vec::new(), |ui| {
                ghost_scope(ui, &p, |ui| {
                    ui.add(StudioSlider(egui::Slider::new(&mut value, 0.0..=1.0), &p));
                });
            }));
            assert!(
                shapes
                    .iter()
                    .any(|s| matches!(s, Shape::Circle(c) if c.fill == p.control_bg)),
                "slider knob must stay solid inside ghost_scope"
            );
        }
    }

    #[test]
    fn studio_combo_style_is_solid_and_keeps_host_row_height() {
        for spec in [ThemeSpec::saier_light(), ThemeSpec::saier_dark()] {
            let p = ThemePalette::from_spec(&spec);
            let ctx = egui::Context::default();
            apply_theme(&ctx, &spec);
            let mut style = (*ctx.global_style()).clone();
            apply_ghost_style(&mut style, &p);
            let host_h = style.spacing.interact_size.y;
            apply_studio_combo_style(&mut style, &p);
            let w = &style.visuals.widgets;
            assert_eq!(w.inactive.weak_bg_fill, p.control_bg);
            assert_eq!(w.inactive.bg_stroke.color, p.border_control);
            assert_eq!(w.hovered.weak_bg_fill, p.control_hover);
            assert_eq!(w.hovered.bg_stroke.color, p.border_control_hover);
            assert_eq!(w.inactive.fg_stroke.color, p.text_primary);
            assert_eq!(style.visuals.menu_corner_radius, CornerRadius::same(8));
            assert!((style.spacing.interact_size.y - host_h).abs() < f32::EPSILON);

            let mut popup = style.clone();
            studio_combo_popup_style(&p).apply(&mut popup);
            assert!((popup.spacing.interact_size.y - COMBO_ROW_HEIGHT).abs() < f32::EPSILON);
            assert_eq!(
                popup.visuals.widgets.inactive.weak_bg_fill,
                Color32::TRANSPARENT
            );
        }
    }

    #[test]
    fn title_text_falls_back_without_semibold_font() {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            assert!(!semibold_available(ui.ctx()));
            // Must not panic when the semibold family is not bound.
            ui.label(title_text(ui.ctx(), "Title", 15.0));
        });
        output.textures_delta.clear();
    }
}
