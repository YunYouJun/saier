use serde::{Deserialize, Serialize};

/// Swapchain presentation and frame pacing mode targeting `< 4ms` latency.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SwapchainLatencyMode {
    #[default]
    MailboxLowLatency,
    FifoVsync,
    Immediate,
}

/// Configuration used to initialize the M2 `wgpu` rendering device and surface.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GpuConfig {
    pub latency_mode: SwapchainLatencyMode,
    pub target_refresh_hz: u32,
    pub max_resident_tiles: usize,
}

impl Default for GpuConfig {
    fn default() -> Self {
        Self {
            latency_mode: SwapchainLatencyMode::MailboxLowLatency,
            target_refresh_hz: 240,
            max_resident_tiles: 4096,
        }
    }
}

/// Descriptor for the main interactive canvas surface.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SurfaceDescriptor {
    pub width: u32,
    pub height: u32,
    pub scale_factor_millths: u32,
}
