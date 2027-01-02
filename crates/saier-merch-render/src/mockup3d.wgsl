// True 3D MSAA PBR shader for YunMerch (云打样) ported from packages/print-web/src/printMockup3d.ts.
// All GPU artwork/foil textures use mipmaps + anisotropic filtering.
// NOTE: `artwork_tex` is Rgba8UnormSrgb — hardware sampling ALREADY returns linear RGB!
// Do NOT apply an extra `pow(art.rgb, 2.2)`.

struct Mockup3dUniforms {
    rot_col0: vec4<f32>,
    rot_col1: vec4<f32>,
    rot_col2: vec4<f32>,
    frame_slope: vec4<f32>,
    shadow: vec4<f32>,
    punch_print: vec4<f32>,
    art_transform: vec4<f32>,
    sheet_bleed: vec4<f32>,
    craft_flags: vec4<f32>,
    scene_flags: vec4<f32>,
    tex_flags: vec4<f32>,
    time_extra: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u3d: Mockup3dUniforms;
@group(0) @binding(1) var stage_sampler: sampler;
@group(0) @binding(2) var artwork_tex: texture_2d<f32>;
@group(0) @binding(3) var foil_mask_tex: texture_2d<f32>;

const PI: f32 = 3.14159265;
const TAU: f32 = 6.28318531;

struct StudioVsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_studio(@builtin(vertex_index) idx: u32) -> StudioVsOut {
    let p = vec2<f32>(f32((idx << 1u) & 2u), f32(idx & 2u));
    var out: StudioVsOut;
    out.uv = p; // (0,0) bottom-left .. (1,1) top-right matching WebGL2
    out.pos = vec4<f32>(p * 2.0 - 1.0, 0.999, 1.0);
    return out;
}

struct VertexIn {
    @location(0) pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) mat_id: f32,
};

struct MeshVsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) model: vec3<f32>,
    @location(3) uv: vec2<f32>,
    @location(4) @interpolate(flat) mat_id: i32,
};

fn rot_mat3() -> mat3x3<f32> {
    return mat3x3<f32>(u3d.rot_col0.xyz, u3d.rot_col1.xyz, u3d.rot_col2.xyz);
}

@vertex
fn vs_mesh(in: VertexIn) -> MeshVsOut {
    let rot = rot_mat3();
    let world = rot * in.pos;
    let normal = rot * in.normal;
    let w = 1.0 - world.z / 6.0;
    // Map WebGL2 clip Z [-w, w] (-world.z * 0.10) to wgpu clip Z [0, w] (0.5 * w - world.z * 0.05)
    // so extended keychain crowns stay inside the depth range across all permitted camera pitches.
    let z_clip = 0.5 * w - world.z * 0.05;

    var out: MeshVsOut;
    out.model = in.pos;
    out.world = world;
    out.normal = normal;
    out.uv = in.uv;
    out.mat_id = i32(in.mat_id + 0.5);
    out.pos = vec4<f32>(
        world.xy * u3d.frame_slope.xy + vec2<f32>(0.0, u3d.frame_slope.z * w),
        z_clip,
        w,
    );
    return out;
}

fn sat(a: f32) -> f32 {
    return clamp(a, 0.0, 1.0);
}

fn sq(a: f32) -> f32 {
    return a * a;
}

fn hash(p: vec2<f32>) -> f32 {
    var q = fract(p.xyx * vec3<f32>(0.1031, 0.1030, 0.0973));
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow(max((c + 0.055) / 1.055, vec3<f32>(0.0)), vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = clamped * 12.92;
    let hi = 1.055 * pow(clamped, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, clamped <= vec3<f32>(0.0031308));
}

fn encode_target(linear_rgb: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(linear_rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if (u3d.scene_flags.z > 0.5) {
        return clamped;
    }
    return linear_to_srgb(clamped);
}

fn encode_srgb_target(srgb_rgb: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(srgb_rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if (u3d.scene_flags.z > 0.5) {
        return srgb_to_linear(clamped);
    }
    return clamped;
}

fn film_linear(x: vec3<f32>) -> vec3<f32> {
    let mapped = clamp((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14), vec3<f32>(0.0), vec3<f32>(1.0));
    return encode_target(mapped);
}

fn card(p: vec2<f32>, extent: vec2<f32>, blur: f32) -> f32 {
    let d = abs(p) - extent;
    return 1.0 - smoothstep(-blur, blur, max(d.x, d.y));
}

fn environment(r: vec3<f32>, rough: f32) -> vec3<f32> {
    let blur = 0.014 + rough * rough * 1.3;
    var light = mix(vec3<f32>(0.48, 0.46, 0.43), vec3<f32>(0.13, 0.16, 0.23), smoothstep(-0.6, 0.75, r.y));
    light *= 1.0 - 0.91 * card(vec2<f32>(r.x + 0.28 * r.y + 0.38, r.y), vec2<f32>(0.13, 0.88), blur);
    light *= 1.0 - 0.84 * card(vec2<f32>(r.x - 0.42, r.y + 0.1), vec2<f32>(0.11, 0.94), blur);
    light += vec3<f32>(4.8, 5.3, 6.0) * card(vec2<f32>(r.x + 0.14, r.y - 0.76), vec2<f32>(0.63, 0.18), blur);
    light += vec3<f32>(8.0, 7.9, 7.6) * card(vec2<f32>(r.x + 0.31 * r.y + 0.76, r.y + 0.12), vec2<f32>(0.074, 0.74), blur);
    light += vec3<f32>(3.8, 2.9, 2.1) * card(vec2<f32>(r.x - 0.9, r.y), vec2<f32>(0.07, 0.56), blur);
    return mix(light, vec3<f32>(0.52), rough * 0.78);
}

fn fresnel(f: vec3<f32>, v: f32) -> vec3<f32> {
    return f + (vec3<f32>(1.0) - f) * pow(1.0 - sat(v), 5.0);
}

fn smith(x: f32, a2: f32) -> f32 {
    return 2.0 * x / (x + sqrt(a2 + (1.0 - a2) * x * x));
}

fn ggx(nh: f32, nv: f32, nl: f32, rough: f32) -> f32 {
    let a2 = max(0.000012, sq(sq(rough)));
    let d = a2 / (PI * sq(nh * nh * (a2 - 1.0) + 1.0));
    return d * smith(nv, a2) * smith(nl, a2) / max(4.0 * nv * nl, 0.0001);
}

fn flakes(p: vec2<f32>, h: vec3<f32>, seed: f32) -> vec3<f32> {
    let id = floor(p);
    var best = 5.0;
    var cell = id;
    for (var j = -1; j <= 1; j = j + 1) {
        for (var i = -1; i <= 1; i = i + 1) {
            let k = id + vec2<f32>(f32(i), f32(j));
            let d = k + vec2<f32>(hash(k), hash(k + 13.0)) - p;
            let dd = dot(d, d);
            if (dd < best) {
                best = dd;
                cell = k;
            }
        }
    }
    let a = hash(cell + seed);
    let slope = vec2<f32>(hash(cell + 41.0), hash(cell - 8.0)) - 0.5;
    let n = normalize(vec3<f32>(slope * 2.0, 1.0));
    let sparkle = pow(sat(dot(h, n)), 145.0);
    let size = 0.014 + 0.05 * a;
    var tint = vec3<f32>(1.0);
    if (a < 0.33) {
        tint = vec3<f32>(1.0, 0.63, 0.21);
    } else if (a < 0.66) {
        tint = vec3<f32>(0.58, 0.81, 1.0);
    }
    return tint * (0.23 + sparkle * 25.0) * (1.0 - smoothstep(0.0, size, best));
}

fn foil_linear_tint(foil_id: f32) -> vec3<f32> {
    if (foil_id < 1.5) {
        return srgb_to_linear(vec3<f32>(229.0, 185.0, 92.0) / 255.0); // gold
    } else if (foil_id < 2.5) {
        return srgb_to_linear(vec3<f32>(222.0, 229.0, 238.0) / 255.0); // silver
    }
    return srgb_to_linear(vec3<f32>(235.0, 174.0, 166.0) / 255.0); // rose gold
}

fn apply_soft_proof_linear(lin: vec3<f32>) -> vec3<f32> {
    let srgb = linear_to_srgb(lin);
    let luma = dot(srgb, vec3<f32>(0.299, 0.587, 0.114));
    let desat = mix(vec3<f32>(luma), srgb, 0.86);
    let proofed = mix(desat, vec3<f32>(0.97, 0.955, 0.92), 0.05);
    return srgb_to_linear(proofed);
}

fn map_trim_to_art_uv(trim_uv_topdown: vec2<f32>) -> vec2<f32> {
    let bx = u3d.sheet_bleed.z;
    let by = u3d.sheet_bleed.w;
    let sheet_uv = vec2<f32>(
        mix(bx, 1.0 - bx, trim_uv_topdown.x),
        mix(by, 1.0 - by, trim_uv_topdown.y),
    );
    let sheet_aspect = max(u3d.sheet_bleed.x, 0.05);
    let art_aspect = max(u3d.sheet_bleed.y, 0.05);
    let offset = u3d.art_transform.xy;
    let sc = max(u3d.art_transform.z, 0.05);
    let ang = u3d.art_transform.w;

    let base_w = max(1.0, art_aspect / sheet_aspect);
    let base_h = max(1.0, sheet_aspect / art_aspect);
    let half_ext = vec2<f32>(base_w, base_h) * (0.5 * sc);

    let d = sheet_uv - (vec2<f32>(0.5) + offset);
    let ds = vec2<f32>(d.x * sheet_aspect, d.y);
    let ca = cos(ang);
    let sa = sin(ang);
    let rot = vec2<f32>(ds.x * ca + ds.y * sa, -ds.x * sa + ds.y * ca);
    let art_local = vec2<f32>(rot.x / sheet_aspect, rot.y);
    return art_local / (half_ext * 2.0) + vec2<f32>(0.5);
}

fn badge_ring_mask(uv_topdown: vec2<f32>) -> f32 {
    if (u3d.tex_flags.z < 0.5) {
        return 0.0;
    }
    let p = (uv_topdown - vec2<f32>(0.5)) * 2.0;
    if (u3d.time_extra.y > 0.5) {
        // Approximate heart rim ring for foil accent
        let r = length(vec2<f32>(p.x * 1.05, (p.y + 0.08) * 1.1));
        return smoothstep(0.05, 0.0, abs(r - 0.80)) * 0.65;
    }
    let r = length(p);
    return smoothstep(0.032, 0.0, abs(r - 0.812)) * 0.68;
}

// Intersect the offset camera ray with the print plane. Use the print's alpha
// mip for the diffuse shadow and a much lighter caustic around the clear slab.
// shadow.xy = trim proportions, z = chain top, w = custom contour.
fn keychain_shadow(p: vec2<f32>, bg: vec3<f32>, strength: f32) -> vec3<f32> {
    let rot = rot_mat3();
    let n = rot[2];
    let ray = vec3<f32>(p - vec2<f32>(0.166, -0.155), -6.0);
    let den = dot(n, ray);
    if (abs(den) < 0.01) {
        return bg;
    }
    let w = -6.0 * n.z / den;
    if (w < 0.60 || w > 1.4) {
        return bg;
    }
    let model = (transpose(rot) * (vec3<f32>(0, 0, 6) + w * ray)).xy;
    let q = model / u3d.shadow.xy;
    let joint = u3d.punch_print.y + 0.21;
    let link = length(vec2<f32>(model.x, model.y - clamp(model.y, u3d.punch_print.y, u3d.shadow.z)));
    let metal = (1.0 - smoothstep(0.016, 0.126, link)) * mix(0.105, 0.21, smoothstep(joint - 0.04, joint + 0.02, model.y));
    let box = abs(q - vec2<f32>(0.0, 0.04)) - vec2<f32>(0.58, 0.62);
    let rim = length(max(box, vec2<f32>(0.0))) - 0.335;
    if (rim > 0.14) {
        return bg * (1.0 - metal * strength);
    }
    let uv = vec2<f32>(q.x, 0.055 - q.y) / 1.7 + 0.5;
    let a = map_trim_to_art_uv(uv);
    let m = max(abs(a.x - 0.5), abs(a.y - 0.5));
    var print = 1.0 - smoothstep(0.46, 0.54, max(m, max(abs(uv.x - 0.5), abs(uv.y - 0.5))));
    var tint = vec3<f32>(1.0);
    if (u3d.tex_flags.x > 0.5 && print > 0.0) {
        let lod = log2(max(f32(textureDimensions(artwork_tex).x) * 0.048 * w, 1.0));
        let art = textureSampleLevel(artwork_tex, stage_sampler, a, lod);
        print *= art.a;
        // Reuse the linear mip colour as a weak filter on the transmitted light.
        tint = mix(tint, art.rgb * 0.6 + 0.4, 0.16 * print);
    }
    let glass = (0.060 * (1.0 - smoothstep(-0.06, 0.06, rim)) + 0.080 * exp(-sq(rim * 22.0))) * (1.0 - u3d.shadow.w);
    let caustic = 0.05 * exp(-sq((rim + 0.019) * 40.0)) * (1.0 - u3d.shadow.w);
    return bg * tint * (1.0 - strength * max(metal, glass + 0.30 * print) + caustic);
}

@fragment
fn fs_studio(in: StudioVsOut) -> @location(0) vec4<f32> {
    let is_dark = u3d.scene_flags.x > 0.5;
    let is_stand = u3d.scene_flags.y > 0.5;
    let show_shadow = u3d.tex_flags.w > 0.5;
    let a = select(vec3<f32>(216.0, 216.0, 210.0), vec3<f32>(16.0, 18.0, 22.0), is_dark);
    let b = select(vec3<f32>(230.0, 230.0, 225.0), vec3<f32>(46.0, 49.0, 56.0), is_dark);
    let border = min(min(in.uv.x, 1.0 - in.uv.x), min(in.uv.y, 1.0 - in.uv.y));
    let edge_fade = smoothstep(0.0, 0.20, border);
    let aspect = u3d.frame_slope.y / max(1e-4, u3d.frame_slope.x);
    let d = (in.uv - 0.5) * vec2<f32>(aspect, -1.0) + vec2<f32>(0.13, 0.15);
    var bg = mix(a, b, exp(-2.2 * dot(d, d))) / 255.0;

    let frame = u3d.frame_slope.xyz;
    let floor_slope = u3d.frame_slope.w;
    let projected = (in.uv * 2.0 - 1.0 - vec2<f32>(0.0, frame.z)) / max(frame.xy, vec2<f32>(1e-4));
    var p = projected - u3d.shadow.xy;
    p.y -= floor_slope * clamp(p.x, -u3d.shadow.z, u3d.shadow.z);
    let q = p / max(u3d.shadow.zw, vec2<f32>(1e-4));

    if (show_shadow && u3d.punch_print.z > 0.0) {
        bg = keychain_shadow(projected, bg, select(1.0, 1.65, is_dark));
    } else if (show_shadow && is_stand) {
        let ellipse_rim = (length(q) - 0.98) * (1.0 + 1.65 * sq(q.x));
        let pool = q - vec2<f32>(0.18, -0.05);
        bg *= 1.0 - 0.30 * exp(-9.0 * sq(ellipse_rim)) - 0.18 * exp(-0.68 * dot(pool, pool));
        bg += vec3<f32>(0.05, 0.05, 0.045) * exp(-6.0 * sq(length(pool) - 0.84)) * select(1.0, 0.3, is_dark);
    } else if (show_shadow) {
        var contact = exp(-2.4 * dot(q, q));
        if (abs(floor_slope) > 1e-6) {
            contact = exp(-2.4 * sq(q.y) - 6.0 * sq(max(abs(q.x) - 0.75, 0.0)));
        }
        let soft = exp(-0.9 * sq(q.x - 0.12) - 0.19 * sq(q.y)) * edge_fade;
        bg *= 1.0 - 0.22 * contact - 0.13 * soft;
    }
    bg += (hash(in.pos.xy) - 0.5) / 255.0;
    return vec4<f32>(encode_srgb_target(bg), 1.0);
}

@fragment
fn fs_mesh(in: MeshVsOut, @builtin(front_facing) front_facing: bool) -> @location(0) vec4<f32> {
    // -------------------------------------------------------------------------
    // Uniform-control-flow hoisted derivatives & texture sampling (WGSL rule!)
    // -------------------------------------------------------------------------
    let dx = dpdx(in.world);
    let dy = dpdy(in.world);
    let sheet_width = fwidth(in.model.z) * 2450.0;

    // Flip V from bottom-up 3D mesh UV to top-down image UV.
    let trim_uv = vec2<f32>(in.uv.x, 1.0 - in.uv.y);
    let art_uv = map_trim_to_art_uv(trim_uv);
    let art_ddx = dpdx(art_uv);
    let art_ddy = dpdy(art_uv);

    let in_art = art_uv.x >= 0.0 && art_uv.x <= 1.0 && art_uv.y >= 0.0 && art_uv.y <= 1.0;
    let vinyl = in.mat_id == 9;
    let is_art_mat = in.mat_id == 0 || in.mat_id == 5 || vinyl;
    let liner_uv = vec2<f32>(in.uv.x + in.uv.y, in.uv.x - in.uv.y) * 5.0;
    let liner_aa = max(fwidth(liner_uv), vec2<f32>(0.001));
    let has_art = u3d.tex_flags.x > 0.5;
    let has_foil_tex = u3d.tex_flags.y > 0.5;
    let is_stand = u3d.scene_flags.y > 0.5;
    let needs_mask = u3d.craft_flags.y > 0.5 || u3d.craft_flags.x > 1.5;

    var art = vec4<f32>(0.0);
    if (is_art_mat) {
        let art_raw = textureSampleGrad(artwork_tex, stage_sampler, clamp(art_uv, vec2<f32>(0.0), vec2<f32>(1.0)), art_ddx, art_ddy);
        if (!has_art) {
            let ph_srgb = mix(vec3<f32>(0.42, 0.68, 0.94), vec3<f32>(0.96, 0.73, 0.82), trim_uv.y);
            let ring = smoothstep(0.28, 0.27, length(trim_uv - vec2<f32>(0.5, 0.48)));
            art = vec4<f32>(srgb_to_linear(mix(ph_srgb, vec3<f32>(1.0, 0.97, 0.98), ring * 0.35)), 1.0);
        } else if (in_art) {
            art = art_raw;
        }

        // For opaque substrates (badge/book/card), composite transparent artwork over warm paper white.
        if (!is_stand) {
            let paper_lin = select(srgb_to_linear(vec3<f32>(0.973, 0.965, 0.941)), vec3<f32>(1.0, 0.993, 0.976), vinyl);
            art = vec4<f32>(mix(paper_lin, art.rgb, art.a), 1.0);
        }
        if (u3d.craft_flags.w > 0.5) {
            art = vec4<f32>(apply_soft_proof_linear(art.rgb), art.a);
        }
    }

    // Uniform-gated foil/holo mask computation: skipped completely on Gloss/Matte with no foil;
    // texture fetch & sRGB conversion skipped on glass/metal while keeping dpdx/dpdy uniform.
    var mask = 0.0;
    var mask_dx = 0.0;
    var mask_dy = 0.0;
    if (needs_mask) {
        if (is_art_mat) {
            let foil_raw = textureSampleGrad(foil_mask_tex, stage_sampler, clamp(art_uv, vec2<f32>(0.0), vec2<f32>(1.0)), art_ddx, art_ddy);
            if (has_foil_tex && in_art) {
                mask = foil_raw.a;
            } else {
                let srgb_art = linear_to_srgb(art.rgb);
                let lum = dot(srgb_art, vec3<f32>(0.299, 0.587, 0.114));
                let max_c = max(srgb_art.r, max(srgb_art.g, srgb_art.b));
                let min_c = min(srgb_art.r, min(srgb_art.g, srgb_art.b));
                let sat_c = select(0.0, (max_c - min_c) / max_c, max_c > 0.01);
                let auto_accent = select(0.0, art.a * clamp((lum - 0.56) * 1.9 + (sat_c - 0.35) * 0.5, 0.0, 1.0), sat_c > 0.14);
                mask = max(auto_accent, badge_ring_mask(trim_uv));
            }
        }
        mask_dx = dpdx(mask);
        mask_dy = dpdy(mask);
    }

    // -------------------------------------------------------------------------
    // Safe conditional discards after all derivatives are computed
    // -------------------------------------------------------------------------
    let punch_y = u3d.punch_print.y;
    let punch_r = u3d.punch_print.z;
    if (punch_r > 0.0 && in.mat_id != 2 && (in.mat_id != 4 || in.uv.x < 0.2) && distance(in.model.xy, vec2<f32>(0.0, punch_y)) < punch_r) {
        discard;
    }

    let is_dark = u3d.scene_flags.x > 0.5;
    let glare_on = u3d.scene_flags.w > 0.5;
    let finish = i32(u3d.craft_flags.x + 0.5);
    let foil_id = u3d.craft_flags.y;
    let gloss = u3d.craft_flags.z;
    let time_sec = u3d.time_extra.x;
    let rot = rot_mat3();

    let v_dir = normalize(vec3<f32>(0.0, 0.0, 6.0) - in.world);
    var n = normalize(in.normal);
    if (!front_facing) {
        n = -n;
    }
    let l_dir = normalize(vec3<f32>(-0.52, 0.68, 1.0));
    let h_dir = normalize(v_dir + l_dir);

    if (in.mat_id == 2) {
        // Chrome reflects a dark horizon between the softboxes and the white sweep.
        let r = reflect(-v_dir, n);
        let horizon = smoothstep(0.07, 0.29, abs(r.y + r.x * 0.17 + 0.03));
        let sweep = mix(vec3<f32>(0.12, 0.108, 0.096), vec3<f32>(0.39, 0.435, 0.51), smoothstep(-0.6, 0.65, r.y));
        let glint = card(vec2<f32>(r.x + 0.56, r.y - 0.15), vec2<f32>(0.19, 0.62), 0.105)
            + card(vec2<f32>(r.x - 0.74, r.y), vec2<f32>(0.066, 0.75), 0.048);
        let chrome = sweep * (0.095 + 0.94 * horizon) + vec3<f32>(1.82 * glint + 0.61 * smoothstep(0.57, 0.74, r.y));
        return vec4<f32>(film_linear(chrome * (0.35 + 0.65 * sat(dot(n, v_dir)))), 1.0);
    }

    let sx = cross(dy, n);
    let sy = cross(n, dx);
    let det = dot(dx, sx);
    let slope = (mask_dx * sx + mask_dy * sy) * sign(det) / max(abs(det), 1e-9);
    let grain = hash(floor(in.uv * 1120.0)) - 0.5;

    // -------------------------------------------------------------------------
    // Material 4 & 6: Water-clear PMMA acrylic slab & neutral oval base
    // -------------------------------------------------------------------------
    if (in.mat_id == 4 || in.mat_id == 6) {
        let is_base = in.mat_id == 6;
        let cut_edge = clamp(in.uv.x, 0.0, 1.0);
        let depth_t = clamp(in.uv.y, 0.0, 1.0);
        let nv = sat(dot(n, v_dir));
        let nl = sat(dot(n, l_dir));
        let nh = sat(dot(n, h_dir));
        let f_pmma = fresnel(vec3<f32>(0.0387), nv).r;
        let r_dir = reflect(-v_dir, n);
        let refl_flat = environment(r_dir, 0.015);
        let spec_key = ggx(nh, nv, nl, 0.038) * nl * 0.55;
        let highlight = smoothstep(2.2, 7.0, refl_flat.g);
        let flat_alpha = clamp(0.008 + 0.11 * f_pmma + 0.035 * highlight, 0.008, 0.12);
        let flat_rgb = refl_flat * (f_pmma * 0.72 + 0.006) + vec3<f32>(spec_key * 0.16);

        // Fast-path pure flat PMMA slab face (~80% of acrylic pixels): skip refract/bevel/wall math.
        if (cut_edge < 0.15) {
            var frgb = flat_rgb;
            var falpha = flat_alpha;
            if (glare_on && !is_base) {
                let diag = dot(in.model.xy, vec2<f32>(0.78, 0.62));
                let band_center = -0.15 + 0.42 * r_dir.x + 0.18 * r_dir.y;
                let diag_band = exp(-sq((diag - band_center) / 0.24));
                let spectral = 0.5 + 0.5 * cos(diag * 4.4 + nv * 5.2 + dot(v_dir, r_dir) * 1.8 + vec3<f32>(0.0, 2.094, 4.189));
                let flat_str = select(0.11, 0.28, finish == 2);
                let flat_gate = diag_band * (0.35 + 0.65 * smoothstep(0.3, 2.2, refl_flat.g));
                frgb += spectral * (flat_str * flat_gate);
                falpha = clamp(falpha + 0.04 * flat_gate, 0.012, 0.88);
            }
            return vec4<f32>(film_linear(frgb), falpha);
        }

        let refl_edge = environment(r_dir, select(0.035, 0.29, is_base));

        let entry_z = select(-1.0, 1.0, front_facing);
        let entry_n = rot * select(vec3<f32>(0.0, 0.0, entry_z), vec3<f32>(0.0, entry_z, 0.0), is_base);
        let inside_ray = refract(-v_dir, entry_n, 1.0 / 1.49);
        let cos_i = abs(dot(inside_ray, n));
        let sin_t2 = 1.49 * 1.49 * (1.0 - cos_i * cos_i);
        let tir = smoothstep(0.95, 1.03, sin_t2);
        let internal_refl = environment(reflect(inside_ray, n), select(0.025, 0.34, is_base));

        let inner_crease = exp(-sq((cut_edge - 0.44) / 0.08));
        let outer_lip = exp(-sq((cut_edge - 0.84) / 0.075));
        let wall_mask = smoothstep(0.86, 0.98, cut_edge);
        let bevel_mask = smoothstep(0.28, 0.46, cut_edge) * (1.0 - wall_mask);
        let flat_mask = 1.0 - smoothstep(0.15, 0.38, cut_edge);
        let wall_rim = sat(exp(-sq(depth_t / 0.15)) + exp(-sq((1.0 - depth_t) / 0.15)));
        let wall_core = 1.0 - wall_rim;

        let pmma_tint = exp(-vec3<f32>(0.18, 0.06, 0.03) * (0.14 + 0.52 * wall_mask));
        let edge_dark_card = 1.0 - smoothstep(0.25, 1.15, internal_refl.g);
        let bevel_alpha = clamp(0.31 + 0.36 * inner_crease + 0.30 * outer_lip + 0.24 * f_pmma + 0.14 * tir, 0.14, 0.93);
        var bevel_rgb = mix(pmma_tint * (0.18 + 0.38 * internal_refl), pmma_tint * (0.55 + 0.35 * refl_edge), outer_lip)
            + vec3<f32>(spec_key * 0.48);
        if (!is_dark) {
            bevel_rgb = mix(bevel_rgb, vec3<f32>(0.09, 0.12, 0.16), 0.42 * inner_crease * edge_dark_card + 0.18 * inner_crease);
        }

        var wall_alpha = clamp(0.47 + 0.27 * tir + 0.18 * wall_rim + 0.20 * f_pmma, 0.60, 0.86);
        var wall_rgb = pmma_tint * (internal_refl * (0.32 + 0.58 * tir) + refl_edge * 0.22) * wall_core
            + pmma_tint * (0.62 + 0.38 * refl_edge) * wall_rim * 0.55
            + vec3<f32>(spec_key * 0.65);
        if (!is_dark) {
            wall_rgb = mix(wall_rgb, vec3<f32>(0.10, 0.14, 0.19), 0.15 * wall_core * edge_dark_card);
        }

        // Narrow reflected softbox and dark return at each polished interface.
        let return_line = exp(-sq((abs(depth_t - 0.5) - 0.285) / 0.105));
        wall_rgb *= 1.0 - 0.35 * return_line * edge_dark_card;
        wall_rgb += pmma_tint * 0.35 * (1.0 - nv);
        wall_rgb += vec3<f32>(1.15, 1.24, 1.29) * wall_rim * (0.63 + 0.72 * tir);
        bevel_rgb = mix(bevel_rgb, vec3<f32>(0.022, 0.028, 0.033), 0.92 * inner_crease * edge_dark_card);
        bevel_rgb += vec3<f32>(1.65) * outer_lip * (0.38 + 0.62 * nl);

        var final_bevel_alpha = bevel_alpha;
        if (!front_facing && (wall_mask > 0.2 || bevel_mask > 0.2)) {
            wall_alpha = min(0.90, wall_alpha + 0.10);
            final_bevel_alpha = min(0.80, final_bevel_alpha + 0.08);
            let back_edge = select(vec3<f32>(0.10, 0.13, 0.18), vec3<f32>(0.18, 0.22, 0.28), is_dark);
            wall_rgb = mix(wall_rgb, back_edge, 0.26 * wall_core);
            bevel_rgb = mix(bevel_rgb, back_edge, 0.24 * inner_crease);
        }

        if (is_base) {
            // The wide base diffuses the reflected cards over a longer path.
            wall_rgb = mix(wall_rgb, min(wall_rgb, vec3<f32>(1.1)), 0.82) * 0.76;
        }
        var rgb = flat_rgb * flat_mask + bevel_rgb * bevel_mask + wall_rgb * wall_mask;
        var alpha = flat_alpha * flat_mask + final_bevel_alpha * bevel_mask + wall_alpha * wall_mask;

        if (glare_on && !is_base) {
            let diag = dot(in.model.xy, vec2<f32>(0.78, 0.62));
            let band_center = -0.15 + 0.42 * r_dir.x + 0.18 * r_dir.y;
            let diag_band = exp(-sq((diag - band_center) / 0.24));
            let spectral = 0.5 + 0.5 * cos(diag * 4.4 + nv * 5.2 + dot(v_dir, r_dir) * 1.8 + vec3<f32>(0.0, 2.094, 4.189));
            let flat_str = select(0.11, 0.28, finish == 2);
            let edge_str = select(0.20, 0.42, finish == 2);
            let flat_gate = diag_band * (0.35 + 0.65 * smoothstep(0.3, 2.2, refl_flat.g));
            let edge_gate = diag_band * (0.40 + 0.60 * tir);
            rgb += spectral * (flat_mask * flat_str * flat_gate + (bevel_mask * 0.75 + wall_mask) * edge_str * edge_gate);
            alpha = clamp(alpha + flat_mask * 0.04 * flat_gate + (bevel_mask + wall_mask) * 0.06 * edge_gate, 0.012, 0.88);
        }
        return vec4<f32>(film_linear(rgb), alpha);
    }

    // -------------------------------------------------------------------------
    // Opaque & printed materials (0/5 = art, 1 = brushed metal, 3 = paper)
    // -------------------------------------------------------------------------
    var base = art.rgb;
    var out_alpha = 1.0;
    var metallic = 0.0;
    var rough = 0.49;
    var coat_weight = 0.0;
    var coat_roughness = 0.07;
    var extra = vec3<f32>(0.0);

    if (is_art_mat) {
        if (is_stand) {
            out_alpha = art.a;
            if (out_alpha < 0.02) {
                discard;
            }
        }
        if (finish == 0) {
            // Gloss clearcoat with subtle dome sheen
            coat_weight = mix(0.28, 0.96, gloss);
            coat_roughness = 0.035;
            rough = 0.40;
            n = normalize(n + rot * vec3<f32>((in.uv - 0.5) * 0.036, 0.0));
        } else if (finish == 1) {
            // Matte velvet paper grain
            rough = 0.78;
            coat_weight = 0.06 * gloss;
            let fiber = vec2<f32>(grain, hash(floor(in.uv * 910.0) + 17.0) - 0.5);
            n = normalize(n + rot * vec3<f32>(fiber * 0.09, 0.0));
        } else {
            // Holo iridescent diffraction + Voronoi micro-sparkles
            let nv = sat(dot(n, v_dir));
            let nh = sat(dot(n, h_dir));
            let wave = sin(dot(in.uv, vec2<f32>(39.0, 75.0)) + 0.7 * sin(in.uv.y * 39.0));
            let phase = 27.0 * nv + 16.0 * nh + wave * 0.85 + dot(in.uv, vec2<f32>(7.0, -9.0));
            let spectral = 0.5 + 0.5 * cos(phase * vec3<f32>(1.0, 1.17, 1.38) + vec3<f32>(0.0, 2.0, 4.0));
            let strength = select(0.11 + 0.64 * mask + 0.25 * sq(1.0 - nv), 0.06 + 0.32 * mask + 0.14 * sq(1.0 - nv), is_stand);
            extra = spectral * strength * select(0.34 + nh * 0.32, 0.28 + nh * 0.24, is_stand);
            let h_local = transpose(rot) * normalize(h_dir + 0.037 * vec3<f32>(sin(time_sec), cos(time_sec * 0.73), 0.0));
            extra += (flakes(in.uv * 128.0, h_local, 11.0) + flakes(in.uv * 238.0, h_local, 5.0) * 0.59) * (0.35 + 0.65 * mask) * (0.4 + 0.6 * gloss);
            metallic = select(0.16 + 0.58 * mask, 0.04 + 0.30 * mask, is_stand);
            rough = 0.21;
            coat_weight = 0.75;
        }

        // Independent metallic foil stamping (Gold / Silver / Rose Gold)
        if (foil_id > 0.5) {
            let f_col = foil_linear_tint(foil_id);
            let foil_m = smoothstep(0.18, 0.77, mask);
            base = mix(base * (1.0 + 0.08 * grain), f_col, foil_m);
            rough = mix(rough, 0.11, foil_m);
            metallic = mix(metallic, 0.96, foil_m);
            let fiber = vec2<f32>(grain, hash(floor(in.uv * 910.0) + 17.0) - 0.5);
            n = normalize(n - 0.004 * slope + rot * vec3<f32>(fiber * mix(0.06, 0.021, foil_m), 0.0));
        }
    } else if (in.mat_id == 7) {
        // Satin white cut edge. A narrow catchlight rolls onto both lips.
        let lip = smoothstep(0.56, 1.0, abs(2.0 * in.uv.y - 1.0));
        base = vec3<f32>(0.98, 0.946, 0.886);
        extra = base * (0.26 + 0.40 * lip);
        rough = 0.56;
    } else if (in.mat_id == 8) {
        // Silicone release paper with a warm cream base, diagonal score grid, and center back-slit.
        let d = abs(fract(liner_uv + 0.5) - 0.5);
        let grid = (1.0 - smoothstep(vec2<f32>(0.0), liner_aa, d)) * min(vec2<f32>(1.0), 0.022 / liner_aa);
        let slit_aa = max(fwidth(in.uv.x), 0.001);
        let slit = (1.0 - smoothstep(0.0, slit_aa * 1.4, abs(in.uv.x - 0.5))) * 0.22;
        base = vec3<f32>(0.84, 0.775, 0.665) * (1.0 + 0.036 * grain - 0.24 * max(grid.x, grid.y)) * (1.0 - slit);
        extra = base * 0.08;
        rough = 0.80;
    } else if (in.mat_id == 1) {
        // Anisotropic brushed tinplate backing & rolled badge rim
        let axis = rot * vec3<f32>(0.0, 1.0, 0.0);
        let brush = hash(vec2<f32>(floor(in.model.y * 1300.0), floor(in.model.x * 6.0))) - 0.5;
        n = normalize(n + axis * brush * 0.11);
        base = select(vec3<f32>(0.66, 0.69, 0.74) * (1.0 + 0.12 * brush), vec3<f32>(0.012, 0.022, 0.034), is_stand);
        metallic = 0.94;
        rough = 0.24 + 0.09 * brush;
        let r_dir = reflect(-v_dir, n);
        for (var i = -1; i <= 1; i = i + 1) {
            extra += 0.11 * base * environment(normalize(r_dir + axis * (f32(i) * 0.13)), rough);
        }
        if (in.model.z < 0.0 && !is_stand) {
            let ao = exp(-180.0 * sq(in.model.y - 0.04) - 4.0 * pow(abs(in.model.x), 8.0));
            base *= 1.0 - 0.55 * ao;
        }
    } else {
        // Stacked book pages / card stock edge
        let sheet = in.model.z * 2450.0 + 0.34 * grain;
        let band = sin(sheet) * (0.3 + 0.7 / (1.0 + sheet_width));
        base = vec3<f32>(0.91, 0.815, 0.65) * (0.88 + 0.17 * band + 0.065 * grain);
        n = normalize(n + rot * vec3<f32>(0.0, 0.0, 0.12 * band));
        rough = 0.83;
    }

    let nl = sat(dot(n, l_dir));
    let nv = max(0.001, dot(n, v_dir));
    let nh = sat(dot(n, h_dir));
    let l2 = normalize(vec3<f32>(0.56, 0.48, 0.92));
    let nl2 = sat(dot(n, l2));
    let f0 = mix(vec3<f32>(0.04), base, metallic);
    let f_term = fresnel(f0, dot(v_dir, h_dir));
    let r_dir = reflect(-v_dir, n);
    let light_term = select(0.0, 0.22, vinyl) + select(0.27 + 0.58 * nl + 0.08 * n.y, 0.34 + 0.46 * nl + 0.28 * nl2 + 0.06 * max(0.0, n.y), is_stand);
    let diffuse = (vec3<f32>(1.0) - f_term) * (1.0 - metallic) * base * light_term;
    var spec = environment(r_dir, rough) * fresnel(f0, nv) * (0.97 - 0.72 * rough);
    spec += f_term * ggx(nh, nv, nl, rough) * nl * 0.36;
    if (vinyl) {
        spec *= 0.72;
        coat_weight *= 0.65;
    }
    if (is_stand) {
        spec *= mix(0.14, 0.68, metallic);
    }
    var coat = environment(r_dir, coat_roughness) * fresnel(vec3<f32>(0.04), nv);
    coat += vec3<f32>(0.014 * ggx(nh, nv, nl, coat_roughness) * nl);

    let hdr = diffuse + spec + coat_weight * coat * select(1.0, 0.04, is_stand) + extra;
    return vec4<f32>(film_linear(hdr), out_alpha);
}
