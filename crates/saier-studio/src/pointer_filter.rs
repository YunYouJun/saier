//! Pure, deterministic pointer-source arbitration and stylus coordinate spike filtering.
//!
//! Kept free of `sdl3` and `egui` dependencies so all invariants can be verified in headless
//! unit and integration tests without a windowing backend.

/// Active pointer device currently owning canvas gestures.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ActivePointerSource {
    #[default]
    None,
    Pen,
    Mouse,
}

/// Axis-aligned screen-space bounds (e.g. the live canvas viewport rect).
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct RectBounds {
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
}

impl RectBounds {
    /// Returns `true` when the rectangle has finite coordinates and positive area.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.min_x.is_finite()
            && self.min_y.is_finite()
            && self.max_x.is_finite()
            && self.max_y.is_finite()
            && self.max_x > self.min_x
            && self.max_y > self.min_y
    }

    /// Returns `true` when `(x, y)` lies inside `[min_x, max_x] x [min_y, max_y]`.
    #[must_use]
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.min_x && x <= self.max_x && y >= self.min_y && y <= self.max_y
    }
}

/// Window (in milliseconds) after the latest stylus event during which legacy mouse events
/// synthesized by OS tablet/Windows Ink drivers are shadowed from canvas drawing.
pub const PEN_MOUSE_SHADOW_MS: u64 = 150;

/// Outcome of handling an `Event::PenDown`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct PenDownAction {
    /// Whether an active mouse stroke was interrupted and should be closed before starting pen input.
    pub end_mouse_first: bool,
    /// Whether the incoming coordinate is valid enough to update cursor position / UI pointer state.
    pub accept_cursor_pos: bool,
}

/// Outcome of handling an `Event::PenMotion`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum PenMotionAction {
    /// Coordinate was detected as a driver glitch / spike and must be discarded completely.
    IgnoreSpike,
    /// Valid stylus sample with optional deferred pen-down start and/or motion target.
    Accept {
        begin_pos: Option<(f32, f32, f64)>,
        move_pos: Option<(f32, f32, f64)>,
        allow_draw: bool,
    },
}

/// Outcome of handling an `Event::PenUp`.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PenUpAction {
    /// Deferred tap coordinate that never received a `PenAxis::Pressure` or `PenMotion` before lift-off.
    pub flush_begin_pos: Option<(f32, f32, f64)>,
    /// Whether the pen owned the active gesture and `end_primary_canvas_gesture` should be called.
    pub end_gesture: bool,
}

/// Guards canvas gestures against Windows Ink / tablet mouse synthesis, stale pen-down
/// coordinates, and single-packet coordinate teleports to `(0, 0)` or outside the window.
#[derive(Clone, Debug, Default)]
pub struct PointerGuard {
    active_source: ActivePointerSource,
    pen_in_contact: bool,
    last_pen_event_ms: Option<u64>,
    last_valid_pen_pos: Option<([f32; 2], f64)>,
    pending_pen_down: Option<(f32, f32, f64)>,
    awaiting_valid_pen_contact_pos: bool,
}

impl PointerGuard {
    #[must_use]
    pub const fn active_source(&self) -> ActivePointerSource {
        self.active_source
    }

    #[must_use]
    pub const fn pen_in_contact(&self) -> bool {
        self.pen_in_contact
    }

    /// Records stylus activity (e.g. proximity-in or barrel button events) so synthesized
    /// mouse events emitted by OS/Wintab drivers stay shadowed during [`PEN_MOUSE_SHADOW_MS`].
    pub fn note_pen_activity(&mut self, now_ms: u64) {
        self.last_pen_event_ms = Some(now_ms);
    }

    /// Returns `true` when mouse events should be ignored for canvas gestures because a stylus
    /// is active or was active within [`PEN_MOUSE_SHADOW_MS`].
    #[must_use]
    pub fn is_mouse_shadowed(&self, from_pen_mouse_id: bool, now_ms: u64) -> bool {
        from_pen_mouse_id
            || self.pen_in_contact
            || self.active_source == ActivePointerSource::Pen
            || self
                .last_pen_event_ms
                .is_some_and(|t| now_ms.saturating_sub(t) < PEN_MOUSE_SHADOW_MS)
    }

    /// Validates a stylus coordinate against non-finite values, `(0, 0)` driver resets, and
    /// single-packet off-window / off-canvas teleports during active pen contact.
    #[must_use]
    pub fn is_valid_pen_sample(
        &self,
        x: f32,
        y: f32,
        ts_ms: f64,
        vw: f32,
        vh: f32,
        canvas_rect: Option<RectBounds>,
    ) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }

        let is_exact_origin = x.abs() < 0.01 && y.abs() < 0.01;
        if is_exact_origin
            && (canvas_rect.is_some_and(|r| r.is_valid() && !r.contains(x, y))
                || self
                    .last_valid_pen_pos
                    .is_some_and(|([lx, ly], _)| lx.hypot(ly) > 24.0))
        {
            return false;
        }

        if self.pen_in_contact {
            if let Some(([lx, ly], lts)) = self.last_valid_pen_pos {
                let dist = (x - lx).hypot(y - ly);
                let dt_ms = (ts_ms - lts).abs();
                let out_of_window = x < -2.0 || y < -2.0 || x > vw + 2.0 || y > vh + 2.0;
                let out_of_canvas = canvas_rect.is_some_and(|r| r.is_valid() && !r.contains(x, y));

                if (out_of_window && dist > 96.0)
                    || (out_of_canvas && dist > 160.0 && dt_ms < 40.0)
                    || (out_of_canvas && dist > 260.0)
                {
                    return false;
                }
            }
        }

        true
    }

    #[allow(clippy::too_many_arguments)]
    pub fn on_pen_down(
        &mut self,
        x: f32,
        y: f32,
        ts_ms: f64,
        now_ms: u64,
        vw: f32,
        vh: f32,
        canvas_rect: Option<RectBounds>,
        allow_canvas_start: bool,
    ) -> PenDownAction {
        let end_mouse_first = self.active_source == ActivePointerSource::Mouse;
        self.last_pen_event_ms = Some(now_ms);
        self.pen_in_contact = true;
        self.active_source = ActivePointerSource::Pen;

        let sample_valid = self.is_valid_pen_sample(x, y, ts_ms, vw, vh, canvas_rect);
        let in_canvas = canvas_rect.is_none_or(|r| !r.is_valid() || r.contains(x, y));

        if allow_canvas_start && sample_valid && in_canvas {
            self.pending_pen_down = Some((x, y, ts_ms));
            self.awaiting_valid_pen_contact_pos = false;
            self.last_valid_pen_pos = Some(([x, y], ts_ms));
        } else if allow_canvas_start && !sample_valid {
            self.pending_pen_down = None;
            self.awaiting_valid_pen_contact_pos = true;
        } else {
            self.pending_pen_down = None;
            self.awaiting_valid_pen_contact_pos = false;
            if sample_valid {
                self.last_valid_pen_pos = Some(([x, y], ts_ms));
            }
        }

        PenDownAction {
            end_mouse_first,
            accept_cursor_pos: sample_valid,
        }
    }

    pub fn on_pen_pressure_axis(&mut self, now_ms: u64) -> Option<(f32, f32, f64)> {
        self.last_pen_event_ms = Some(now_ms);
        self.pending_pen_down.take()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn on_pen_motion(
        &mut self,
        x: f32,
        y: f32,
        ts_ms: f64,
        now_ms: u64,
        vw: f32,
        vh: f32,
        canvas_rect: Option<RectBounds>,
        allow_canvas_start: bool,
    ) -> PenMotionAction {
        self.last_pen_event_ms = Some(now_ms);
        if !self.is_valid_pen_sample(x, y, ts_ms, vw, vh, canvas_rect) {
            return PenMotionAction::IgnoreSpike;
        }

        let in_canvas = canvas_rect.is_none_or(|r| !r.is_valid() || r.contains(x, y));
        let mut begin_pos = None;
        let mut move_pos = None;

        if let Some((px, py, pts)) = self.pending_pen_down.take() {
            let jump = (x - px).hypot(y - py);
            let dt = (ts_ms - pts).abs();
            if jump > 120.0 && dt <= 30.0 {
                // Stale PenDown coordinate immediately followed by the true stylus sample:
                // start cleanly at the current valid sample instead of drawing a straight line.
                if allow_canvas_start && in_canvas {
                    begin_pos = Some((x, y, ts_ms));
                }
            } else {
                begin_pos = Some((px, py, pts));
                move_pos = Some((x, y, ts_ms));
            }
        } else if self.awaiting_valid_pen_contact_pos && self.pen_in_contact {
            if allow_canvas_start && in_canvas {
                self.awaiting_valid_pen_contact_pos = false;
                begin_pos = Some((x, y, ts_ms));
            }
        } else {
            move_pos = Some((x, y, ts_ms));
        }

        self.last_valid_pen_pos = Some(([x, y], ts_ms));
        let allow_draw = self.pen_in_contact && self.active_source == ActivePointerSource::Pen;

        PenMotionAction::Accept {
            begin_pos,
            move_pos,
            allow_draw,
        }
    }

    /// Validates a stylus hover sample (`!pen_in_contact`) without refreshing `last_pen_event_ms`
    /// so continuous tablet hover jitter does not indefinitely shadow physical mouse clicks/drags.
    pub fn on_pen_hover_unshadowed(
        &mut self,
        x: f32,
        y: f32,
        ts_ms: f64,
        vw: f32,
        vh: f32,
        canvas_rect: Option<RectBounds>,
    ) -> PenMotionAction {
        if !self.is_valid_pen_sample(x, y, ts_ms, vw, vh, canvas_rect) {
            return PenMotionAction::IgnoreSpike;
        }
        self.last_valid_pen_pos = Some(([x, y], ts_ms));
        PenMotionAction::Accept {
            begin_pos: None,
            move_pos: Some((x, y, ts_ms)),
            allow_draw: false,
        }
    }

    pub fn on_pen_up(&mut self, now_ms: u64) -> PenUpAction {
        self.last_pen_event_ms = Some(now_ms);
        let flush_begin_pos = self.pending_pen_down.take();
        self.pen_in_contact = false;
        self.awaiting_valid_pen_contact_pos = false;
        let end_gesture = self.active_source == ActivePointerSource::Pen;
        if end_gesture {
            self.active_source = ActivePointerSource::None;
        }
        PenUpAction {
            flush_begin_pos,
            end_gesture,
        }
    }

    /// Clears pen state on `PenProximityOut`; returns `true` when an in-progress pen gesture
    /// should be finalized.
    pub fn on_pen_proximity_out(&mut self, now_ms: u64) -> bool {
        self.last_pen_event_ms = Some(now_ms);
        self.pen_in_contact = false;
        self.pending_pen_down = None;
        self.awaiting_valid_pen_contact_pos = false;
        self.last_valid_pen_pos = None;
        if self.active_source == ActivePointerSource::Pen {
            self.active_source = ActivePointerSource::None;
            true
        } else {
            false
        }
    }

    /// Clears pen state when a host/window deactivates; only refreshes the pen-to-mouse
    /// shadow timer when pen state was actually active so mouse-only focus changes do not
    /// suppress subsequent clicks.
    pub fn on_pen_deactivated(&mut self, now_ms: u64) -> bool {
        let had_pen = self.active_source == ActivePointerSource::Pen
            || self.pen_in_contact
            || self.pending_pen_down.is_some()
            || self.awaiting_valid_pen_contact_pos
            || self.last_valid_pen_pos.is_some();
        if had_pen {
            self.on_pen_proximity_out(now_ms)
        } else {
            false
        }
    }

    /// Returns `true` when a primary mouse-down may start a canvas gesture.
    pub fn on_mouse_down(&mut self, from_pen: bool, now_ms: u64) -> bool {
        if self.is_mouse_shadowed(from_pen, now_ms) {
            return false;
        }
        self.active_source = ActivePointerSource::Mouse;
        true
    }

    /// Returns `(accept_cursor_and_nav, allow_draw)` for a mouse-motion event.
    #[must_use]
    pub fn on_mouse_motion(&self, from_pen: bool, now_ms: u64) -> (bool, bool) {
        if self.is_mouse_shadowed(from_pen, now_ms) {
            (false, false)
        } else {
            (true, self.active_source == ActivePointerSource::Mouse)
        }
    }

    /// Returns `true` when a primary mouse-up may end a canvas gesture.
    pub fn on_mouse_up(&mut self, from_pen: bool, now_ms: u64) -> bool {
        if from_pen || self.active_source == ActivePointerSource::Pen {
            return false;
        }
        if self.active_source == ActivePointerSource::Mouse {
            self.active_source = ActivePointerSource::None;
            return true;
        }
        !self.is_mouse_shadowed(from_pen, now_ms)
    }

    pub fn take_pending_pen_down(&mut self) -> Option<(f32, f32, f64)> {
        self.pending_pen_down.take()
    }

    pub fn on_focus_lost(&mut self) {
        self.active_source = ActivePointerSource::None;
        self.pen_in_contact = false;
        self.pending_pen_down = None;
        self.awaiting_valid_pen_contact_pos = false;
        self.last_valid_pen_pos = None;
    }
}
