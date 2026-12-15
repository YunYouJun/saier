use std::collections::{HashMap, VecDeque};

use sdl3::mouse::{Cursor, SystemCursor};
use sdl3::pixels::PixelFormat;
use sdl3::surface::Surface;

use saier_studio::cursor::{
    render_brush_ring_cursor_rgba, render_scaled_cursor_rgba, BrushCursorSpec, StudioCursor,
};

const MAX_BRUSH_CURSOR_CACHE: usize = 64;

/// Lazily creates, caches, and applies SDL3 OS cursors (system, custom RGBA, and brush rings).
#[derive(Default)]
pub struct DesktopCursorManager {
    cache: HashMap<(StudioCursor, u32), Cursor>,
    active: Option<(StudioCursor, u32)>,
    brush_cache: HashMap<BrushCursorSpec, Cursor>,
    brush_order: VecDeque<BrushCursorSpec>,
    active_brush: Option<BrushCursorSpec>,
}

impl DesktopCursorManager {
    pub fn set(&mut self, desired: StudioCursor, scale: f32) {
        let size = (32. * scale).round().clamp(32., 128.) as u32;
        let key = (desired, size);
        self.active_brush = None;
        if self.active == Some(key) {
            return;
        }
        if let std::collections::hash_map::Entry::Vacant(e) = self.cache.entry(key) {
            if let Some(created) = build_sdl_cursor(desired, size) {
                e.insert(created);
            }
        }
        if let Some(cursor) = self.cache.get(&key) {
            cursor.set();
            self.active = Some(key);
        }
    }

    /// Sets a zero-lag hardware OS cursor showing the live brush/eraser contour ring.
    ///
    /// Returns `false` if the requested radius exceeds the hardware cursor size cap
    /// (`MAX_HW_BRUSH_CURSOR_PX`) or cursor creation fails, allowing software fallback.
    pub fn set_brush_ring(&mut self, spec: BrushCursorSpec) -> bool {
        if self.active_brush == Some(spec) {
            return true;
        }
        if !self.brush_cache.contains_key(&spec) {
            let Some(created) = build_brush_ring_sdl_cursor(spec) else {
                return false;
            };
            while self.brush_order.len() >= MAX_BRUSH_CURSOR_CACHE {
                if let Some(oldest) = self.brush_order.pop_front() {
                    self.brush_cache.remove(&oldest);
                }
            }
            self.brush_order.push_back(spec);
            self.brush_cache.insert(spec, created);
        }
        if let Some(cursor) = self.brush_cache.get(&spec) {
            cursor.set();
            self.active = None;
            self.active_brush = Some(spec);
            true
        } else {
            false
        }
    }
}

fn build_sdl_cursor(desired: StudioCursor, size: u32) -> Option<Cursor> {
    if let Some((w, h, hot_x, hot_y, mut rgba)) = render_scaled_cursor_rgba(desired, size) {
        if let Ok(surf) = Surface::from_data(&mut rgba, w, h, w * 4, PixelFormat::RGBA32) {
            if let Ok(cursor) = Cursor::from_surface(&surf, hot_x, hot_y) {
                return Some(cursor);
            }
        }
    }
    Cursor::from_system(fallback_system_cursor(desired)).ok()
}

fn build_brush_ring_sdl_cursor(spec: BrushCursorSpec) -> Option<Cursor> {
    let (w, h, hot_x, hot_y, mut rgba) = render_brush_ring_cursor_rgba(spec)?;
    let surf = Surface::from_data(&mut rgba, w, h, w * 4, PixelFormat::RGBA32).ok()?;
    Cursor::from_surface(&surf, hot_x, hot_y).ok()
}

const fn fallback_system_cursor(desired: StudioCursor) -> SystemCursor {
    match desired {
        StudioCursor::Arrow => SystemCursor::Arrow,
        StudioCursor::IBeam => SystemCursor::IBeam,
        StudioCursor::Wait => SystemCursor::Wait,
        StudioCursor::Progress => SystemCursor::WaitArrow,
        StudioCursor::Crosshair
        | StudioCursor::Eyedropper
        | StudioCursor::FillBucket
        | StudioCursor::MagicWand
        | StudioCursor::Lasso
        | StudioCursor::BrushPrecision => SystemCursor::Crosshair,
        StudioCursor::PointingHand => SystemCursor::Hand,
        StudioCursor::ResizeEW => SystemCursor::SizeWE,
        StudioCursor::ResizeNS => SystemCursor::SizeNS,
        StudioCursor::ResizeNWSE => SystemCursor::SizeNWSE,
        StudioCursor::ResizeNESW => SystemCursor::SizeNESW,
        StudioCursor::Move
        | StudioCursor::Grab
        | StudioCursor::Grabbing
        | StudioCursor::RotateCanvas => SystemCursor::SizeAll,
        StudioCursor::Zoom => SystemCursor::Crosshair,
        StudioCursor::NotAllowed => SystemCursor::No,
    }
}

/// Maps egui's UI cursor output to [`StudioCursor`] when the pointer is over panels/controls.
#[must_use]
pub const fn egui_cursor_to_studio(icon: egui::CursorIcon) -> StudioCursor {
    match icon {
        egui::CursorIcon::PointingHand => StudioCursor::PointingHand,
        egui::CursorIcon::Text | egui::CursorIcon::VerticalText => StudioCursor::IBeam,
        egui::CursorIcon::Grab => StudioCursor::Grab,
        egui::CursorIcon::Grabbing => StudioCursor::Grabbing,
        egui::CursorIcon::ResizeHorizontal
        | egui::CursorIcon::ResizeEast
        | egui::CursorIcon::ResizeWest
        | egui::CursorIcon::ResizeColumn => StudioCursor::ResizeEW,
        egui::CursorIcon::ResizeVertical
        | egui::CursorIcon::ResizeNorth
        | egui::CursorIcon::ResizeSouth
        | egui::CursorIcon::ResizeRow => StudioCursor::ResizeNS,
        egui::CursorIcon::ResizeNorthWest | egui::CursorIcon::ResizeSouthEast => {
            StudioCursor::ResizeNWSE
        }
        egui::CursorIcon::ResizeNorthEast | egui::CursorIcon::ResizeSouthWest => {
            StudioCursor::ResizeNESW
        }
        egui::CursorIcon::Move | egui::CursorIcon::AllScroll => StudioCursor::Move,
        egui::CursorIcon::Crosshair => StudioCursor::Crosshair,
        egui::CursorIcon::Wait => StudioCursor::Wait,
        egui::CursorIcon::Progress => StudioCursor::Progress,
        egui::CursorIcon::NotAllowed | egui::CursorIcon::NoDrop => StudioCursor::NotAllowed,
        egui::CursorIcon::ZoomIn | egui::CursorIcon::ZoomOut => StudioCursor::Zoom,
        _ => StudioCursor::Arrow,
    }
}
