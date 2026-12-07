use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

/// Rolling frame-time and input-to-present latency tracker.
#[derive(Clone, Debug)]
pub struct FrameTelemetry {
    capacity: usize,
    frame_times_ms: VecDeque<f64>,
    input_latencies_ms: VecDeque<f64>,
}

/// Summary snapshot displayed in the studio HUD or benchmarks.
#[derive(Copy, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TelemetrySummary {
    pub sample_count: usize,
    pub fps: f64,
    pub avg_frame_ms: f64,
    pub p50_frame_ms: f64,
    pub p95_frame_ms: f64,
    pub p99_frame_ms: f64,
    pub avg_input_latency_ms: f64,
}

impl FrameTelemetry {
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        let cap = capacity.max(8);
        Self {
            capacity: cap,
            frame_times_ms: VecDeque::with_capacity(cap),
            input_latencies_ms: VecDeque::with_capacity(cap),
        }
    }

    /// Records a frame presentation duration in milliseconds.
    pub fn record_frame_ms(&mut self, frame_ms: f64) {
        if frame_ms <= 0.0 || !frame_ms.is_finite() {
            return;
        }
        if self.frame_times_ms.len() >= self.capacity {
            self.frame_times_ms.pop_front();
        }
        self.frame_times_ms.push_back(frame_ms);
    }

    /// Records an end-to-end input-to-present latency sample in milliseconds.
    pub fn record_input_latency_ms(&mut self, latency_ms: f64) {
        if latency_ms < 0.0 || !latency_ms.is_finite() {
            return;
        }
        if self.input_latencies_ms.len() >= self.capacity {
            self.input_latencies_ms.pop_front();
        }
        self.input_latencies_ms.push_back(latency_ms);
    }

    /// Computes FPS and percentile statistics over the rolling window.
    #[must_use]
    pub fn summary(&self) -> TelemetrySummary {
        if self.frame_times_ms.is_empty() {
            return TelemetrySummary::default();
        }

        let mut sorted: Vec<f64> = self.frame_times_ms.iter().copied().collect();
        sorted.sort_by(f64::total_cmp);

        let sum: f64 = sorted.iter().sum();
        let avg_frame_ms = sum / (sorted.len() as f64);
        let fps = if avg_frame_ms > 0.0 {
            1000.0 / avg_frame_ms
        } else {
            0.0
        };

        let avg_input_latency_ms = if self.input_latencies_ms.is_empty() {
            0.0
        } else {
            self.input_latencies_ms.iter().sum::<f64>() / (self.input_latencies_ms.len() as f64)
        };

        TelemetrySummary {
            sample_count: sorted.len(),
            fps,
            avg_frame_ms,
            p50_frame_ms: percentile(&sorted, 0.50),
            p95_frame_ms: percentile(&sorted, 0.95),
            p99_frame_ms: percentile(&sorted, 0.99),
            avg_input_latency_ms,
        }
    }
}

impl Default for FrameTelemetry {
    fn default() -> Self {
        Self::new(240)
    }
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = (((sorted.len() - 1) as f64) * p.clamp(0.0, 1.0)).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}
