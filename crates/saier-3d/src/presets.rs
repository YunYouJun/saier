use serde::{Deserialize, Serialize};

use crate::math::{Mat4, Vec3};
use crate::mesh::{compute_face_normal, Mesh, Scene3D, Vertex};

/// Built-in procedural 3D reference categories.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BuiltinModelKind {
    #[default]
    Mannequin,
    InteriorRoom,
    StreetCorner,
    StillLifePrimitives,
}

impl BuiltinModelKind {
    pub const ALL: [Self; 4] = [
        Self::Mannequin,
        Self::InteriorRoom,
        Self::StreetCorner,
        Self::StillLifePrimitives,
    ];
}

/// Curated character pose presets for the articulated mannequin.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PosePreset {
    #[default]
    Neutral,
    Contrapposto,
    ActionPunch,
    Sitting,
    DynamicJump,
    LookBack,
}

impl PosePreset {
    pub const ALL: [Self; 6] = [
        Self::Neutral,
        Self::Contrapposto,
        Self::ActionPunch,
        Self::Sitting,
        Self::DynamicJump,
        Self::LookBack,
    ];
}

/// Articulated FK joint angles (degrees) and proportion parameters for the character mannequin.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MannequinPose {
    pub head_yaw_deg: f32,
    pub head_pitch_deg: f32,
    pub torso_twist_deg: f32,
    pub torso_bend_deg: f32,
    pub left_arm_raise_deg: f32,
    pub left_arm_spread_deg: f32,
    pub left_elbow_deg: f32,
    pub right_arm_raise_deg: f32,
    pub right_arm_spread_deg: f32,
    pub right_elbow_deg: f32,
    pub left_leg_stride_deg: f32,
    pub left_knee_deg: f32,
    pub right_leg_stride_deg: f32,
    pub right_knee_deg: f32,
    /// Head-to-body ratio (`5.0` stylized chibi -> `8.5` heroic).
    pub head_ratio: f32,
    /// Shoulder width multiplier (`0.75` slim -> `1.35` broad).
    pub shoulder_scale: f32,
}

impl Default for MannequinPose {
    fn default() -> Self {
        Self::from_preset(PosePreset::Contrapposto)
    }
}

impl MannequinPose {
    #[must_use]
    pub fn from_preset(preset: PosePreset) -> Self {
        match preset {
            PosePreset::Neutral => Self {
                head_yaw_deg: 0.0,
                head_pitch_deg: 0.0,
                torso_twist_deg: 0.0,
                torso_bend_deg: 0.0,
                left_arm_raise_deg: 0.0,
                left_arm_spread_deg: 12.0,
                left_elbow_deg: 8.0,
                right_arm_raise_deg: 0.0,
                right_arm_spread_deg: 12.0,
                right_elbow_deg: 8.0,
                left_leg_stride_deg: 0.0,
                left_knee_deg: 0.0,
                right_leg_stride_deg: 0.0,
                right_knee_deg: 0.0,
                head_ratio: 7.0,
                shoulder_scale: 1.0,
            },
            PosePreset::Contrapposto => Self {
                head_yaw_deg: -14.0,
                head_pitch_deg: 6.0,
                torso_twist_deg: 12.0,
                torso_bend_deg: 4.0,
                left_arm_raise_deg: -10.0,
                left_arm_spread_deg: 16.0,
                left_elbow_deg: 28.0,
                right_arm_raise_deg: 18.0,
                right_arm_spread_deg: 22.0,
                right_elbow_deg: 42.0,
                left_leg_stride_deg: 12.0,
                left_knee_deg: 6.0,
                right_leg_stride_deg: -14.0,
                right_knee_deg: 18.0,
                head_ratio: 7.2,
                shoulder_scale: 1.0,
            },
            PosePreset::ActionPunch => Self {
                head_yaw_deg: 22.0,
                head_pitch_deg: -8.0,
                torso_twist_deg: 32.0,
                torso_bend_deg: 18.0,
                left_arm_raise_deg: 82.0,
                left_arm_spread_deg: 10.0,
                left_elbow_deg: 12.0,
                right_arm_raise_deg: 35.0,
                right_arm_spread_deg: 24.0,
                right_elbow_deg: 98.0,
                left_leg_stride_deg: 28.0,
                left_knee_deg: 34.0,
                right_leg_stride_deg: -32.0,
                right_knee_deg: 22.0,
                head_ratio: 7.5,
                shoulder_scale: 1.08,
            },
            PosePreset::Sitting => Self {
                head_yaw_deg: 10.0,
                head_pitch_deg: 10.0,
                torso_twist_deg: -8.0,
                torso_bend_deg: 14.0,
                left_arm_raise_deg: 36.0,
                left_arm_spread_deg: 14.0,
                left_elbow_deg: 72.0,
                right_arm_raise_deg: 28.0,
                right_arm_spread_deg: 18.0,
                right_elbow_deg: 65.0,
                left_leg_stride_deg: 82.0,
                left_knee_deg: 86.0,
                right_leg_stride_deg: 76.0,
                right_knee_deg: 78.0,
                head_ratio: 7.0,
                shoulder_scale: 0.96,
            },
            PosePreset::DynamicJump => Self {
                head_yaw_deg: -10.0,
                head_pitch_deg: -14.0,
                torso_twist_deg: -20.0,
                torso_bend_deg: -10.0,
                left_arm_raise_deg: 125.0,
                left_arm_spread_deg: 36.0,
                left_elbow_deg: 35.0,
                right_arm_raise_deg: -35.0,
                right_arm_spread_deg: 42.0,
                right_elbow_deg: 55.0,
                left_leg_stride_deg: 54.0,
                left_knee_deg: 88.0,
                right_leg_stride_deg: -28.0,
                right_knee_deg: 36.0,
                head_ratio: 7.2,
                shoulder_scale: 1.0,
            },
            PosePreset::LookBack => Self {
                head_yaw_deg: -58.0,
                head_pitch_deg: 4.0,
                torso_twist_deg: -28.0,
                torso_bend_deg: 8.0,
                left_arm_raise_deg: 16.0,
                left_arm_spread_deg: 18.0,
                left_elbow_deg: 38.0,
                right_arm_raise_deg: -14.0,
                right_arm_spread_deg: 20.0,
                right_elbow_deg: 20.0,
                left_leg_stride_deg: 16.0,
                left_knee_deg: 10.0,
                right_leg_stride_deg: -12.0,
                right_knee_deg: 16.0,
                head_ratio: 7.0,
                shoulder_scale: 0.95,
            },
        }
    }
}

/// Builds a built-in procedural 3D reference scene.
#[must_use]
pub fn build_builtin_scene(kind: BuiltinModelKind, pose: &MannequinPose) -> Scene3D {
    match kind {
        BuiltinModelKind::Mannequin => build_mannequin_scene(pose),
        BuiltinModelKind::InteriorRoom => build_interior_room_scene(),
        BuiltinModelKind::StreetCorner => build_street_corner_scene(),
        BuiltinModelKind::StillLifePrimitives => build_still_life_scene(),
    }
}

/// Builds an articulated 15+ joint anatomical blockout mannequin with head landmark planes.
#[must_use]
pub fn build_mannequin_scene(pose: &MannequinPose) -> Scene3D {
    let mut builder = MeshBuilder::default();

    let total_h = 1.72_f32;
    let head_h = (total_h / pose.head_ratio.clamp(4.5, 9.0)).clamp(0.16, 0.36);
    let body_scale = (total_h - head_h) / (1.72 - 0.24);
    let sw = 0.21 * pose.shoulder_scale.clamp(0.7, 1.4);

    let thigh_len = 0.42 * body_scale;
    let shin_len = 0.42 * body_scale;
    let hip_y = thigh_len + shin_len + 0.06;

    let pelvis_xf = Mat4::from_euler_translation(Vec3::new(0.0, hip_y, 0.0), [0.0, 0.0, 0.0]);
    let torso_xf = pelvis_xf.mul_mat4(&Mat4::from_euler_translation(
        Vec3::new(0.0, 0.14 * body_scale, 0.0),
        [
            pose.torso_bend_deg.to_radians(),
            pose.torso_twist_deg.to_radians(),
            0.0,
        ],
    ));
    let chest_xf = torso_xf.mul_mat4(&Mat4::from_euler_translation(
        Vec3::new(0.0, 0.26 * body_scale, 0.0),
        [0.0, 0.0, 0.0],
    ));
    let neck_xf = chest_xf.mul_mat4(&Mat4::from_euler_translation(
        Vec3::new(0.0, 0.14 * body_scale, 0.0),
        [
            pose.head_pitch_deg.to_radians(),
            pose.head_yaw_deg.to_radians(),
            0.0,
        ],
    ));

    let skin_main = [0.85, 0.84, 0.82];
    let joint_tint = [0.64, 0.68, 0.76];
    let landmark_tint = [0.94, 0.92, 0.89];

    // Pelvis & Torso ribcage
    builder.add_box(&pelvis_xf, Vec3::ZERO, [0.27, 0.16, 0.17], skin_main);
    builder.add_box(
        &torso_xf,
        Vec3::new(0.0, 0.12 * body_scale, 0.0),
        [0.23, 0.20 * body_scale, 0.15],
        skin_main,
    );
    builder.add_box(
        &chest_xf,
        Vec3::new(0.0, 0.06 * body_scale, 0.01),
        [sw * 1.85, 0.22 * body_scale, 0.19],
        landmark_tint,
    );

    // Neck & Head with front face brow/nose bridge landmark so orientation is unmistakable
    builder.add_cylinder(
        &neck_xf,
        Vec3::new(0.0, 0.04, 0.0),
        0.046,
        0.10,
        10,
        joint_tint,
    );
    let head_center = Vec3::new(0.0, 0.08 + head_h * 0.48, 0.0);
    builder.add_octa_sphere(&neck_xf, head_center, head_h * 0.42, 2, landmark_tint);
    // Jaw / face plane & brow ridge
    builder.add_box(
        &neck_xf,
        Vec3::new(0.0, head_center.y - head_h * 0.16, head_h * 0.24),
        [head_h * 0.50, head_h * 0.42, head_h * 0.30],
        skin_main,
    );
    builder.add_box(
        &neck_xf,
        Vec3::new(0.0, head_center.y + head_h * 0.06, head_h * 0.39),
        [head_h * 0.52, head_h * 0.07, head_h * 0.10],
        joint_tint,
    );

    // Arms (left = +X, right = -X)
    let upper_arm = 0.28 * body_scale;
    let forearm = 0.25 * body_scale;
    for (side, raise_deg, spread_deg, elbow_deg) in [
        (
            1.0_f32,
            pose.left_arm_raise_deg,
            pose.left_arm_spread_deg,
            pose.left_elbow_deg,
        ),
        (
            -1.0_f32,
            pose.right_arm_raise_deg,
            pose.right_arm_spread_deg,
            pose.right_elbow_deg,
        ),
    ] {
        let shoulder_xf = chest_xf.mul_mat4(&Mat4::from_euler_translation(
            Vec3::new(side * sw, 0.10 * body_scale, 0.0),
            [-raise_deg.to_radians(), 0.0, side * spread_deg.to_radians()],
        ));
        builder.add_octa_sphere(&shoulder_xf, Vec3::ZERO, 0.058, 1, joint_tint);
        builder.add_cylinder(
            &shoulder_xf,
            Vec3::new(0.0, -upper_arm * 0.5, 0.0),
            0.045,
            upper_arm,
            10,
            skin_main,
        );

        let elbow_xf = shoulder_xf.mul_mat4(&Mat4::from_euler_translation(
            Vec3::new(0.0, -upper_arm, 0.0),
            [-elbow_deg.clamp(0.0, 145.0).to_radians(), 0.0, 0.0],
        ));
        builder.add_octa_sphere(&elbow_xf, Vec3::ZERO, 0.044, 1, joint_tint);
        builder.add_cylinder(
            &elbow_xf,
            Vec3::new(0.0, -forearm * 0.5, 0.0),
            0.036,
            forearm,
            10,
            skin_main,
        );
        builder.add_box(
            &elbow_xf,
            Vec3::new(0.0, -forearm - 0.05, 0.01),
            [0.045, 0.10, 0.075],
            landmark_tint,
        );
    }

    // Legs (left = +X, right = -X)
    for (side, stride_deg, knee_deg) in [
        (1.0_f32, pose.left_leg_stride_deg, pose.left_knee_deg),
        (-1.0_f32, pose.right_leg_stride_deg, pose.right_knee_deg),
    ] {
        let hip_xf = pelvis_xf.mul_mat4(&Mat4::from_euler_translation(
            Vec3::new(side * 0.10, -0.06, 0.0),
            [-stride_deg.to_radians(), 0.0, side * 0.04],
        ));
        builder.add_octa_sphere(&hip_xf, Vec3::ZERO, 0.065, 1, joint_tint);
        builder.add_cylinder(
            &hip_xf,
            Vec3::new(0.0, -thigh_len * 0.5, 0.0),
            0.064,
            thigh_len,
            10,
            skin_main,
        );

        let knee_xf = hip_xf.mul_mat4(&Mat4::from_euler_translation(
            Vec3::new(0.0, -thigh_len, 0.0),
            [knee_deg.clamp(0.0, 145.0).to_radians(), 0.0, 0.0],
        ));
        builder.add_octa_sphere(&knee_xf, Vec3::ZERO, 0.052, 1, joint_tint);
        builder.add_cylinder(
            &knee_xf,
            Vec3::new(0.0, -shin_len * 0.5, 0.0),
            0.048,
            shin_len,
            10,
            skin_main,
        );
        builder.add_box(
            &knee_xf,
            Vec3::new(0.0, -shin_len - 0.03, 0.06),
            [0.085, 0.06, 0.21],
            landmark_tint,
        );
    }

    let mut scene = Scene3D {
        name: "Mannequin".to_owned(),
        meshes: vec![builder.finish("Mannequin")],
        humanoid_bones: vec![
            "hips",
            "spine",
            "chest",
            "neck",
            "head",
            "leftUpperArm",
            "leftLowerArm",
            "rightUpperArm",
            "rightLowerArm",
            "leftUpperLeg",
            "leftLowerLeg",
            "rightUpperLeg",
            "rightLowerLeg",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect(),
    };
    scene.normalize_to_ground(1.8);
    scene
}

fn build_interior_room_scene() -> Scene3D {
    let mut b = MeshBuilder::default();
    let id = Mat4::IDENTITY;
    let wall = [0.87, 0.87, 0.89];
    let wood = [0.76, 0.72, 0.68];
    let accent = [0.68, 0.74, 0.82];

    // Floor + Back wall + Left wall (open right/front for clear illustration camera view)
    b.add_box(&id, Vec3::new(0.0, -0.05, 0.0), [3.4, 0.1, 3.0], wall);
    b.add_box(&id, Vec3::new(0.0, 1.15, -1.45), [3.4, 2.4, 0.1], wall);
    b.add_box(&id, Vec3::new(-1.65, 1.15, 0.0), [0.1, 2.4, 3.0], wall);

    // Desk & Chair
    b.add_box(&id, Vec3::new(-0.35, 0.74, -0.85), [1.35, 0.06, 0.68], wood);
    for dx in [-0.95_f32, 0.25] {
        for dz in [-1.12_f32, -0.58] {
            b.add_box(&id, Vec3::new(dx, 0.36, dz), [0.06, 0.72, 0.06], wood);
        }
    }
    // Monitor & Book stack on desk
    b.add_box(
        &id,
        Vec3::new(-0.35, 1.04, -0.96),
        [0.58, 0.36, 0.04],
        accent,
    );
    b.add_box(
        &id,
        Vec3::new(-0.35, 0.81, -0.96),
        [0.10, 0.14, 0.08],
        accent,
    );
    b.add_box(
        &id,
        Vec3::new(0.10, 0.82, -0.82),
        [0.22, 0.10, 0.28],
        accent,
    );

    // Chair
    b.add_box(
        &id,
        Vec3::new(-0.35, 0.44, -0.22),
        [0.46, 0.06, 0.44],
        accent,
    );
    b.add_box(
        &id,
        Vec3::new(-0.35, 0.74, -0.02),
        [0.44, 0.54, 0.05],
        accent,
    );
    for dx in [-0.54_f32, -0.16] {
        for dz in [-0.40_f32, -0.04] {
            b.add_box(&id, Vec3::new(dx, 0.21, dz), [0.05, 0.42, 0.05], wood);
        }
    }

    // Bookshelf & Bed blockout
    b.add_box(&id, Vec3::new(1.15, 0.90, -1.10), [0.75, 1.80, 0.42], wood);
    b.add_box(
        &id,
        Vec3::new(-1.15, 0.25, 0.65),
        [0.90, 0.46, 1.45],
        accent,
    );
    b.add_box(&id, Vec3::new(-1.15, 0.52, 0.15), [0.64, 0.14, 0.32], wall);

    Scene3D {
        name: "InteriorRoom".to_owned(),
        meshes: vec![b.finish("InteriorRoom")],
        humanoid_bones: Vec::new(),
    }
}

fn build_street_corner_scene() -> Scene3D {
    let mut b = MeshBuilder::default();
    let id = Mat4::IDENTITY;
    let road = [0.76, 0.78, 0.82];
    let bldg_a = [0.88, 0.87, 0.85];
    let bldg_b = [0.80, 0.83, 0.88];
    let trim = [0.64, 0.68, 0.74];

    // Road & Sidewalk curb
    b.add_box(&id, Vec3::new(0.0, -0.04, 0.0), [4.2, 0.08, 4.2], road);
    b.add_box(&id, Vec3::new(-0.75, 0.06, -0.75), [2.5, 0.12, 2.5], bldg_a);

    // Corner Hero Building + Stepped Roof + Canopy
    b.add_box(
        &id,
        Vec3::new(-0.85, 1.15, -0.85),
        [1.35, 2.15, 1.35],
        bldg_a,
    );
    b.add_box(&id, Vec3::new(-0.85, 2.30, -0.85), [1.45, 0.14, 1.45], trim);
    b.add_box(&id, Vec3::new(-0.85, 0.72, -0.10), [1.32, 0.08, 0.35], trim);

    // Adjacent Tall Building & Low Shop
    b.add_box(
        &id,
        Vec3::new(0.55, 1.45, -1.15),
        [1.05, 2.75, 1.10],
        bldg_b,
    );
    b.add_box(
        &id,
        Vec3::new(-1.15, 0.75, 0.65),
        [1.05, 1.35, 1.05],
        bldg_b,
    );

    // Street Lamp & Utility Pole
    b.add_cylinder(&id, Vec3::new(0.32, 0.90, 0.32), 0.04, 1.75, 8, trim);
    b.add_box(&id, Vec3::new(0.46, 1.72, 0.32), [0.32, 0.06, 0.08], trim);

    Scene3D {
        name: "StreetCorner".to_owned(),
        meshes: vec![b.finish("StreetCorner")],
        humanoid_bones: Vec::new(),
    }
}

fn build_still_life_scene() -> Scene3D {
    let mut b = MeshBuilder::default();
    let id = Mat4::IDENTITY;
    let plaster = [0.90, 0.90, 0.91];
    let plinth = [0.80, 0.81, 0.84];

    b.add_box(&id, Vec3::new(0.0, 0.15, 0.0), [2.2, 0.30, 1.6], plinth);
    b.add_box(
        &id,
        Vec3::new(-0.55, 0.62, -0.15),
        [0.58, 0.64, 0.58],
        plaster,
    );
    b.add_octa_sphere(&id, Vec3::new(0.48, 0.62, 0.12), 0.32, 2, plaster);
    b.add_cylinder(&id, Vec3::new(0.0, 0.78, -0.35), 0.24, 0.96, 16, plaster);
    b.add_cone(&id, Vec3::new(-0.08, 0.58, 0.38), 0.25, 0.58, 16, plaster);

    Scene3D {
        name: "StillLifePrimitives".to_owned(),
        meshes: vec![b.finish("StillLifePrimitives")],
        humanoid_bones: Vec::new(),
    }
}

#[derive(Default)]
struct MeshBuilder {
    vertices: Vec<Vertex>,
    indices: Vec<[usize; 3]>,
}

impl MeshBuilder {
    fn finish(self, name: &str) -> Mesh {
        Mesh {
            name: name.to_owned(),
            vertices: self.vertices,
            indices: self.indices,
        }
    }

    fn push_tri(&mut self, xf: &Mat4, a: Vec3, b: Vec3, c: Vec3, color: [f32; 3]) {
        let pa = xf.transform_point(a).to_array();
        let pb = xf.transform_point(b).to_array();
        let pc = xf.transform_point(c).to_array();
        let n = compute_face_normal(pa, pb, pc);
        let base = self.vertices.len();
        self.vertices.push(Vertex {
            pos: pa,
            normal: n,
            color,
        });
        self.vertices.push(Vertex {
            pos: pb,
            normal: n,
            color,
        });
        self.vertices.push(Vertex {
            pos: pc,
            normal: n,
            color,
        });
        self.indices.push([base, base + 1, base + 2]);
    }

    fn add_box(&mut self, xf: &Mat4, center: Vec3, size: [f32; 3], color: [f32; 3]) {
        let hx = size[0] * 0.5;
        let hy = size[1] * 0.5;
        let hz = size[2] * 0.5;
        let p = [
            center.add(Vec3::new(-hx, -hy, hz)),
            center.add(Vec3::new(hx, -hy, hz)),
            center.add(Vec3::new(hx, hy, hz)),
            center.add(Vec3::new(-hx, hy, hz)),
            center.add(Vec3::new(-hx, -hy, -hz)),
            center.add(Vec3::new(hx, -hy, -hz)),
            center.add(Vec3::new(hx, hy, -hz)),
            center.add(Vec3::new(-hx, hy, -hz)),
        ];
        let quads = [
            [0, 1, 2, 3], // +Z
            [5, 4, 7, 6], // -Z
            [1, 5, 6, 2], // +X
            [4, 0, 3, 7], // -X
            [3, 2, 6, 7], // +Y
            [4, 5, 1, 0], // -Y
        ];
        for [a, b, c, d] in quads {
            self.push_tri(xf, p[a], p[b], p[c], color);
            self.push_tri(xf, p[a], p[c], p[d], color);
        }
    }

    fn add_cylinder(
        &mut self,
        xf: &Mat4,
        center: Vec3,
        radius: f32,
        height: f32,
        segments: usize,
        color: [f32; 3],
    ) {
        let segs = segments.max(6);
        let hy = height * 0.5;
        let top_c = center.add(Vec3::new(0.0, hy, 0.0));
        let bot_c = center.add(Vec3::new(0.0, -hy, 0.0));
        for i in 0..segs {
            let a0 = (i as f32) * std::f32::consts::TAU / (segs as f32);
            let a1 = ((i + 1) as f32) * std::f32::consts::TAU / (segs as f32);
            let t0 = center.add(Vec3::new(a0.cos() * radius, hy, a0.sin() * radius));
            let t1 = center.add(Vec3::new(a1.cos() * radius, hy, a1.sin() * radius));
            let b0 = center.add(Vec3::new(a0.cos() * radius, -hy, a0.sin() * radius));
            let b1 = center.add(Vec3::new(a1.cos() * radius, -hy, a1.sin() * radius));
            // Outward side faces (counter-clockwise looking from outside)
            self.push_tri(xf, b0, t0, t1, color);
            self.push_tri(xf, b0, t1, b1, color);
            // Caps
            self.push_tri(xf, top_c, t1, t0, color);
            self.push_tri(xf, bot_c, b0, b1, color);
        }
    }

    fn add_cone(
        &mut self,
        xf: &Mat4,
        center: Vec3,
        radius: f32,
        height: f32,
        segments: usize,
        color: [f32; 3],
    ) {
        let segs = segments.max(6);
        let hy = height * 0.5;
        let apex = center.add(Vec3::new(0.0, hy, 0.0));
        let bot_c = center.add(Vec3::new(0.0, -hy, 0.0));
        for i in 0..segs {
            let a0 = (i as f32) * std::f32::consts::TAU / (segs as f32);
            let a1 = ((i + 1) as f32) * std::f32::consts::TAU / (segs as f32);
            let b0 = center.add(Vec3::new(a0.cos() * radius, -hy, a0.sin() * radius));
            let b1 = center.add(Vec3::new(a1.cos() * radius, -hy, a1.sin() * radius));
            self.push_tri(xf, b1, b0, apex, color);
            self.push_tri(xf, bot_c, b0, b1, color);
        }
    }

    fn add_octa_sphere(
        &mut self,
        xf: &Mat4,
        center: Vec3,
        radius: f32,
        subdiv: u8,
        color: [f32; 3],
    ) {
        let top = Vec3::Y;
        let bot = Vec3::new(0.0, -1.0, 0.0);
        let px = Vec3::X;
        let nx = Vec3::new(-1.0, 0.0, 0.0);
        let pz = Vec3::Z;
        let nz = Vec3::new(0.0, 0.0, -1.0);
        let mut tris = vec![
            [pz, px, top],
            [px, nz, top],
            [nz, nx, top],
            [nx, pz, top],
            [px, pz, bot],
            [nz, px, bot],
            [nx, nz, bot],
            [pz, nx, bot],
        ];
        for _ in 0..subdiv.min(3) {
            let mut next = Vec::with_capacity(tris.len() * 4);
            for [a, b, c] in tris {
                let ab = a.add(b).normalized();
                let bc = b.add(c).normalized();
                let ca = c.add(a).normalized();
                next.push([a, ab, ca]);
                next.push([ab, b, bc]);
                next.push([ca, bc, c]);
                next.push([ab, bc, ca]);
            }
            tris = next;
        }
        for [a, b, c] in tris {
            self.push_tri(
                xf,
                center.add(a.scale(radius)),
                center.add(b.scale(radius)),
                center.add(c.scale(radius)),
                color,
            );
        }
    }
}
