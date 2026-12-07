use crate::input::StrokePoint;

/// 1-frame ahead kinematic stroke predictor for the transient Active Overlay.
///
/// Extrapolates damped velocity from the most recent stabilized samples and clamps
/// maximum predicted offset so fast flicks feel zero-latency without overshoot.
#[derive(Clone, Debug, Default)]
pub struct StrokePredictor {
    history: Vec<StrokePoint>,
}

impl StrokePredictor {
    #[must_use]
    pub fn new() -> Self {
        Self {
            history: Vec::with_capacity(4),
        }
    }

    /// Clears history at stroke end.
    pub fn reset(&mut self) {
        self.history.clear();
    }

    /// Returns the most recently pushed stabilized sample, if any.
    #[must_use]
    pub fn last_point(&self) -> Option<StrokePoint> {
        self.history.last().copied()
    }

    /// Records the latest stabilized pointer sample.
    pub fn push(&mut self, point: StrokePoint) {
        if self.history.len() == 3 {
            self.history.remove(0);
        }
        self.history.push(point);
    }

    /// Predicts `steps` future points spaced by `frame_dt_ms`, clamping total displacement
    /// to `max_predict_px`.
    #[must_use]
    pub fn predict_ahead(
        &self,
        steps: usize,
        frame_dt_ms: f64,
        max_predict_px: f32,
    ) -> Vec<StrokePoint> {
        if steps == 0 || self.history.len() < 2 || frame_dt_ms <= 0.0 || max_predict_px <= 0.0 {
            return Vec::new();
        }

        let last = self.history[self.history.len() - 1];
        let prev = self.history[self.history.len() - 2];
        let dt = (last.time_ms - prev.time_ms).max(1.0);

        let mut vx = (last.x - prev.x) / (dt as f32);
        let mut vy = (last.y - prev.y) / (dt as f32);

        // Optional light acceleration blend if we have 3 samples.
        if self.history.len() == 3 {
            let prev2 = self.history[0];
            let dt_prev = (prev.time_ms - prev2.time_ms).max(1.0);
            let old_vx = (prev.x - prev2.x) / (dt_prev as f32);
            let old_vy = (prev.y - prev2.y) / (dt_prev as f32);
            vx = vx * 0.75 + old_vx * 0.25;
            vy = vy * 0.75 + old_vy * 0.25;
        }

        let mut out = Vec::with_capacity(steps);
        let mut cur_x = last.x;
        let mut cur_y = last.y;
        let mut total_dist = 0.0_f32;
        let mut cur_time = last.time_ms;

        for step in 0..steps {
            let damping = 0.75_f32.powi(step as i32);
            let dx = vx * (frame_dt_ms as f32) * damping;
            let dy = vy * (frame_dt_ms as f32) * damping;
            let step_dist = dx.hypot(dy);
            if step_dist <= 1e-4 {
                break;
            }
            let remaining = (max_predict_px - total_dist).max(0.0);
            if remaining <= 1e-4 {
                break;
            }
            let scale = if step_dist > remaining {
                remaining / step_dist
            } else {
                1.0
            };
            cur_x += dx * scale;
            cur_y += dy * scale;
            total_dist += step_dist * scale;
            cur_time += frame_dt_ms;

            out.push(StrokePoint {
                x: cur_x,
                y: cur_y,
                pressure: last.pressure,
                tilt_x: last.tilt_x,
                tilt_y: last.tilt_y,
                time_ms: cur_time,
            });
        }
        out
    }
}
