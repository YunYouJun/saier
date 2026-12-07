//! Deterministic pure-Rust 3D reference engine, model loaders, articulated mannequin,
//! perspective solver, and painter-oriented shading modes for Saier Studio.

pub mod math;
pub mod mesh;
pub mod perspective;
pub mod presets;
pub mod renderer;

pub use math::{Mat3, Mat4, Vec3};
pub use mesh::{
    load_glb_bytes, load_model_from_path, load_obj_str, Mesh, ModelError, Scene3D, Vertex,
};
pub use perspective::{
    clip_segment_rect, compute_perspective_guide, orbit_camera_spec, CameraSpec, PerspectiveGuide,
    VanishingPoint,
};
pub use presets::{
    build_builtin_scene, build_mannequin_scene, BuiltinModelKind, MannequinPose, PosePreset,
};
pub use renderer::{render_reference_view, Render3DConfig, Render3DOutput, ShadingMode};
