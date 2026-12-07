use std::time::{Duration, Instant};

/// Poll interval while the window is minimized or occluded on the compositor.
pub const OCCLUDED_POLL_INTERVAL: Duration = Duration::from_millis(100);

/// Maximum sleep duration while the visible desktop window is completely idle.
pub const IDLE_WAIT_MAX: Duration = Duration::from_millis(200);

/// Repaint interval to animate marching-ants selection contours without spinning at 120Hz.
pub const MARCHING_ANTS_INTERVAL: Duration = Duration::from_millis(125);

/// Short delayed repaint after committing a stroke so background timelapse stats catch up in HUD.
pub const TIMELAPSE_SYNC_DELAY: Duration = Duration::from_millis(200);

/// Initial backoff after transient swapchain errors (`Outdated`, `Lost`, `Timeout`).
pub const BASE_ERROR_BACKOFF: Duration = Duration::from_millis(16);

/// Maximum backoff between repeated swapchain acquisition failures.
pub const MAX_ERROR_BACKOFF: Duration = Duration::from_millis(100);

/// Normalized status of `wgpu::Surface::get_current_texture()` independent of `wgpu` dependency.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SurfaceAcquireStatus {
    Success,
    Suboptimal,
    Occluded,
    Timeout,
    Outdated,
    Lost,
    Validation,
}

/// Action the desktop loop should take after a surface texture acquisition failure.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SurfaceFailureDirective {
    /// Do not reconfigure the surface; poll/sleep until the retry window or an OS event arrives.
    WaitOnly,
    /// Reconfigure the surface once, then wait for the backoff/next event before retrying.
    ReconfigureThenWait,
}

/// Event-driven frame pacing and surface backoff state machine for the desktop loop.
///
/// Ensures:
/// - Minimized or zero-sized windows never touch `wgpu::Surface` or `wgpu::Queue`.
/// - Occluded windows never call `surface.configure()` in a tight loop and never queue GPU writes
///   that would accumulate unsubmitted Metal staging buffers.
/// - Visible idle windows sleep on `wait_event_timeout` instead of burning 100% CPU at max Hz.
#[derive(Clone, Debug)]
pub struct DesktopFramePacer {
    minimized: bool,
    occluded: bool,
    surface_needs_reconfigure: bool,
    redraw_requested: bool,
    startup_frames_remaining: u8,
    consecutive_surface_failures: u32,
    next_surface_retry_at: Option<Instant>,
    next_repaint_at: Option<Instant>,
}

impl Default for DesktopFramePacer {
    fn default() -> Self {
        Self::new()
    }
}

impl DesktopFramePacer {
    /// Creates a new pacer primed to draw the initial startup frames cleanly.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            minimized: false,
            occluded: false,
            surface_needs_reconfigure: false,
            redraw_requested: true,
            startup_frames_remaining: 2,
            consecutive_surface_failures: 0,
            next_surface_retry_at: None,
            next_repaint_at: None,
        }
    }

    /// Marks the window as minimized/iconified.
    pub fn on_minimized(&mut self) {
        self.minimized = true;
        self.occluded = true;
        self.next_repaint_at = None;
    }

    /// Marks the window as hidden or occluded by the OS window server.
    pub fn on_occluded(&mut self) {
        self.occluded = true;
    }

    /// Marks the window as visible/exposed/restored and wakes immediately for a fresh frame.
    pub fn on_visible(&mut self) {
        self.minimized = false;
        self.occluded = false;
        self.redraw_requested = true;
        self.consecutive_surface_failures = 0;
        self.next_surface_retry_at = None;
    }

    /// Coalesces resize/DPI-change notifications so `surface.configure` runs at most once per frame.
    pub fn mark_surface_needs_reconfigure(&mut self) {
        self.surface_needs_reconfigure = true;
        self.redraw_requested = true;
    }

    /// Consumes and clears the pending surface reconfigure flag.
    pub fn take_surface_needs_reconfigure(&mut self) -> bool {
        let needs = self.surface_needs_reconfigure;
        self.surface_needs_reconfigure = false;
        needs
    }

    /// Requests an immediate redraw on the next opportunity.
    pub fn request_redraw(&mut self) {
        self.redraw_requested = true;
    }

    /// Returns whether the window is currently tracked as minimized.
    #[must_use]
    pub const fn is_minimized(&self) -> bool {
        self.minimized
    }

    /// Returns whether the window is currently tracked as occluded/hidden.
    #[must_use]
    pub const fn is_occluded(&self) -> bool {
        self.occluded
    }

    /// Records successful acquisition and presentation of a swapchain frame.
    pub fn on_surface_acquired(&mut self, suboptimal: bool) {
        self.occluded = false;
        self.minimized = false;
        self.consecutive_surface_failures = 0;
        self.next_surface_retry_at = None;
        self.redraw_requested = false;
        self.startup_frames_remaining = self.startup_frames_remaining.saturating_sub(1);
        if suboptimal {
            self.surface_needs_reconfigure = true;
            self.redraw_requested = true;
        }
    }

    /// Updates occlusion/backoff state on a failed surface texture acquisition.
    ///
    /// Crucially, `Occluded` and `Timeout` NEVER trigger `surface.configure()`.
    pub fn on_surface_failure(
        &mut self,
        status: SurfaceAcquireStatus,
        now: Instant,
    ) -> SurfaceFailureDirective {
        match status {
            SurfaceAcquireStatus::Occluded => {
                self.occluded = true;
                self.next_surface_retry_at = Some(now + OCCLUDED_POLL_INTERVAL);
                SurfaceFailureDirective::WaitOnly
            }
            SurfaceAcquireStatus::Timeout => {
                self.consecutive_surface_failures =
                    self.consecutive_surface_failures.saturating_add(1);
                let delay = backoff_delay(self.consecutive_surface_failures);
                self.next_surface_retry_at = Some(now + delay);
                self.redraw_requested = true;
                SurfaceFailureDirective::WaitOnly
            }
            SurfaceAcquireStatus::Outdated | SurfaceAcquireStatus::Lost => {
                self.consecutive_surface_failures =
                    self.consecutive_surface_failures.saturating_add(1);
                let delay = backoff_delay(self.consecutive_surface_failures);
                self.next_surface_retry_at = Some(now + delay);
                self.redraw_requested = true;
                SurfaceFailureDirective::ReconfigureThenWait
            }
            SurfaceAcquireStatus::Validation => {
                self.consecutive_surface_failures =
                    self.consecutive_surface_failures.saturating_add(1);
                let delay = backoff_delay(self.consecutive_surface_failures)
                    .max(Duration::from_millis(50))
                    .min(MAX_ERROR_BACKOFF);
                self.next_surface_retry_at = Some(now + delay);
                SurfaceFailureDirective::WaitOnly
            }
            SurfaceAcquireStatus::Success | SurfaceAcquireStatus::Suboptimal => {
                SurfaceFailureDirective::WaitOnly
            }
        }
    }

    /// Returns how long the event loop should block in `wait_event_timeout`, or `None` to run
    /// immediately at full frame rate (e.g. while drawing, panning, or playing replay).
    #[must_use]
    pub fn event_wait_timeout(&self, now: Instant, continuously_active: bool) -> Option<Duration> {
        if self.minimized {
            return Some(OCCLUDED_POLL_INTERVAL);
        }
        if let Some(retry_at) = self.next_surface_retry_at {
            if retry_at > now {
                return Some((retry_at - now).min(OCCLUDED_POLL_INTERVAL));
            }
            return None;
        }
        if self.occluded {
            return Some(OCCLUDED_POLL_INTERVAL);
        }
        if continuously_active || self.redraw_requested || self.startup_frames_remaining > 0 {
            return None;
        }
        match self.next_repaint_at {
            Some(repaint_at) if repaint_at <= now => None,
            Some(repaint_at) => Some((repaint_at - now).min(IDLE_WAIT_MAX)),
            None => Some(IDLE_WAIT_MAX),
        }
    }

    /// Returns whether this loop iteration should attempt to acquire a swapchain frame and render.
    #[must_use]
    pub fn should_render(
        &self,
        now: Instant,
        had_events: bool,
        continuously_active: bool,
        pixel_size: (u32, u32),
    ) -> bool {
        if self.minimized || pixel_size.0 == 0 || pixel_size.1 == 0 {
            return false;
        }
        if let Some(retry_at) = self.next_surface_retry_at {
            if now < retry_at && !had_events {
                return false;
            }
        }
        if self.occluded {
            return had_events || self.next_surface_retry_at.is_none_or(|t| now >= t);
        }
        had_events
            || continuously_active
            || self.redraw_requested
            || self.startup_frames_remaining > 0
            || self.next_repaint_at.is_some_and(|t| now >= t)
    }

    /// Schedules the next background repaint after a frame is presented.
    pub fn on_frame_presented(
        &mut self,
        now: Instant,
        egui_repaint_delay: Duration,
        has_selection: bool,
        committed_flushed: bool,
    ) {
        if egui_repaint_delay.is_zero() {
            self.redraw_requested = true;
            self.next_repaint_at = None;
            return;
        }

        let mut target: Option<Duration> =
            (egui_repaint_delay < Duration::from_secs(3600)).then_some(egui_repaint_delay);
        if has_selection {
            target = Some(target.map_or(MARCHING_ANTS_INTERVAL, |d| d.min(MARCHING_ANTS_INTERVAL)));
        }
        if committed_flushed {
            target = Some(target.map_or(TIMELAPSE_SYNC_DELAY, |d| d.min(TIMELAPSE_SYNC_DELAY)));
        }
        self.next_repaint_at = target.map(|d| now + d);
    }
}

fn backoff_delay(failures: u32) -> Duration {
    let shift = failures.saturating_sub(1).min(3);
    let base_ms = BASE_ERROR_BACKOFF.as_millis() as u64;
    Duration::from_millis(base_ms << shift).min(MAX_ERROR_BACKOFF)
}
