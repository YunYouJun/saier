struct StageUniforms {
    viewport_sheet: vec4<f32>,
    art_transform: vec4<f32>,
    mode_flags: vec4<f32>,
    camera_craft: vec4<f32>,
    toggles: vec4<f32>,
    shape_params: vec4<f32>,
    safe_params: vec4<f32>,
    punch_params: vec4<f32>,
    slot_params: vec4<f32>,
    poster_params: vec4<f32>,
    dim_params: vec4<f32>,
    ref_params: vec4<f32>,
    motion_a: vec4<f32>,
    motion_b: vec4<f32>,
    tex_flags: vec4<f32>,
    extra: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: StageUniforms;
@group(0) @binding(1) var stage_sampler: sampler;
@group(0) @binding(2) var artwork_tex: texture_2d<f32>;
@group(0) @binding(3) var foil_mask_tex: texture_2d<f32>;
@group(0) @binding(4) var text_overlay_tex: texture_2d<f32>;
@group(0) @binding(5) var contour_mask_tex: texture_2d<f32>;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let p = positions[idx];
    var out: VsOut;
    out.pos = vec4<f32>(p, 0.0, 1.0);
    out.uv = vec2<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    return out;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

fn linear_to_srgb(c: vec3<f32>) -> vec3<f32> {
    let clamped = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
    let lo = clamped * 12.92;
    let hi = 1.055 * pow(clamped, vec3<f32>(1.0 / 2.4)) - 0.055;
    return select(hi, lo, clamped <= vec3<f32>(0.0031308));
}

fn over_rgba(src: vec4<f32>, dst: vec4<f32>) -> vec4<f32> {
    let a = src.a + dst.a * (1.0 - src.a);
    if (a < 1e-5) {
        return vec4<f32>(0.0);
    }
    let rgb = (src.rgb * src.a + dst.rgb * dst.a * (1.0 - src.a)) / a;
    return vec4<f32>(rgb, a);
}

fn sd_rounded_box(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - b + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn hash21(p: vec2<f32>) -> f32 {
    let h = dot(p, vec2<f32>(127.1, 311.7));
    return fract(sin(h) * 43758.5453123);
}

fn palette_bg(p_id: f32) -> vec3<f32> {
    if (p_id < 0.5) {
        return vec3<f32>(0.93, 0.72, 0.78); // sakura
    } else if (p_id < 1.5) {
        return vec3<f32>(0.60, 0.78, 0.90); // sky
    }
    return vec3<f32>(0.86, 0.76, 0.62); // oat
}

fn foil_color(f_id: f32) -> vec3<f32> {
    if (f_id < 1.5) {
        return vec3<f32>(0.96, 0.80, 0.36); // gold
    } else if (f_id < 2.5) {
        return vec3<f32>(0.86, 0.89, 0.93); // silver
    }
    return vec3<f32>(0.93, 0.68, 0.65); // rose gold
}

fn rainbow(t: f32) -> vec3<f32> {
    return 0.55 + 0.45 * cos(6.28318 * (t + vec3<f32>(0.0, 0.33, 0.67)));
}

fn studio_backdrop(uv: vec2<f32>, is_dark: bool) -> vec3<f32> {
    let d = length(uv - vec2<f32>(0.5, 0.42));
    if (is_dark) {
        let top = vec3<f32>(0.11, 0.12, 0.15);
        let bot = vec3<f32>(0.07, 0.08, 0.10);
        let g = mix(top, bot, clamp(uv.y, 0.0, 1.0));
        return g + vec3<f32>(0.04, 0.05, 0.07) * (1.0 - smoothstep(0.0, 0.75, d));
    }
    let top = vec3<f32>(0.955, 0.962, 0.975);
    let bot = vec3<f32>(0.895, 0.908, 0.930);
    let g = mix(top, bot, clamp(uv.y, 0.0, 1.0));
    return g + vec3<f32>(0.03, 0.035, 0.04) * (1.0 - smoothstep(0.0, 0.7, d));
}

fn checker_color(frag_xy: vec2<f32>) -> vec3<f32> {
    let cell = floor(frag_xy / 12.0);
    let parity = (cell.x + cell.y) - 2.0 * floor((cell.x + cell.y) * 0.5);
    return select(vec3<f32>(0.91, 0.92, 0.94), vec3<f32>(1.0, 1.0, 1.0), parity < 0.5);
}

fn sample_artwork(sheet_uv: vec2<f32>) -> vec4<f32> {
    if (u.tex_flags.x < 0.5) {
        // Soft built-in placeholder gradient if no image has been uploaded yet.
        let grad = mix(vec3<f32>(0.42, 0.68, 0.94), vec3<f32>(0.96, 0.73, 0.82), sheet_uv.y);
        let ring = smoothstep(0.28, 0.27, length(sheet_uv - vec2<f32>(0.5, 0.48)));
        let col = mix(grad, vec3<f32>(1.0, 0.97, 0.98), ring * 0.35);
        return vec4<f32>(col, 1.0);
    }

    let sheet_aspect = max(u.viewport_sheet.z, 0.05);
    let art_aspect = max(u.viewport_sheet.w, 0.05);
    let offset = u.art_transform.xy;
    let sc = max(u.art_transform.z, 0.05);
    let ang = u.art_transform.w;

    // Match printArtworkScale: fill unrotated sheet without stretching.
    let base_w = max(1.0, art_aspect / sheet_aspect);
    let base_h = max(1.0, sheet_aspect / art_aspect);
    let half_ext = vec2<f32>(base_w, base_h) * (0.5 * sc);

    let d = sheet_uv - (vec2<f32>(0.5) + offset);
    let ds = vec2<f32>(d.x * sheet_aspect, d.y);
    let ca = cos(ang);
    let sa = sin(ang);
    let rot = vec2<f32>(ds.x * ca + ds.y * sa, -ds.x * sa + ds.y * ca);
    let art_local = vec2<f32>(rot.x / sheet_aspect, rot.y);
    let art_uv = art_local / (half_ext * 2.0) + vec2<f32>(0.5);

    if (art_uv.x < 0.0 || art_uv.x > 1.0 || art_uv.y < 0.0 || art_uv.y > 1.0) {
        return vec4<f32>(0.0);
    }
    return textureSampleLevel(artwork_tex, stage_sampler, art_uv, 0.0);
}

fn sample_foil_mask(sheet_uv: vec2<f32>) -> f32 {
    if (u.tex_flags.y < 0.5) {
        return 0.0;
    }
    let sheet_aspect = max(u.viewport_sheet.z, 0.05);
    let art_aspect = max(u.viewport_sheet.w, 0.05);
    let offset = u.art_transform.xy;
    let sc = max(u.art_transform.z, 0.05);
    let ang = u.art_transform.w;
    let base_w = max(1.0, art_aspect / sheet_aspect);
    let base_h = max(1.0, sheet_aspect / art_aspect);
    let half_ext = vec2<f32>(base_w, base_h) * (0.5 * sc);
    let d = sheet_uv - (vec2<f32>(0.5) + offset);
    let ds = vec2<f32>(d.x * sheet_aspect, d.y);
    let ca = cos(ang);
    let sa = sin(ang);
    let rot = vec2<f32>(ds.x * ca + ds.y * sa, -ds.x * sa + ds.y * ca);
    let art_local = vec2<f32>(rot.x / sheet_aspect, rot.y);
    let art_uv = art_local / (half_ext * 2.0) + vec2<f32>(0.5);
    if (art_uv.x < 0.0 || art_uv.x > 1.0 || art_uv.y < 0.0 || art_uv.y > 1.0) {
        return 0.0;
    }
    return textureSampleLevel(foil_mask_tex, stage_sampler, art_uv, 0.0).a;
}

fn sheet_mask(sheet_uv: vec2<f32>) -> vec4<f32> {
    if (sheet_uv.x < 0.0 || sheet_uv.x > 1.0 || sheet_uv.y < 0.0 || sheet_uv.y > 1.0) {
        return vec4<f32>(0.0);
    }
    return textureSampleLevel(contour_mask_tex, stage_sampler, sheet_uv, 0.0);
}

fn apply_soft_proof(col: vec3<f32>) -> vec3<f32> {
    let luma = dot(col, vec3<f32>(0.299, 0.587, 0.114));
    let desat = mix(vec3<f32>(luma), col, 0.86);
    return mix(desat, vec3<f32>(0.97, 0.955, 0.92), 0.05);
}

fn apply_craft(base_col: vec3<f32>, sheet_uv: vec2<f32>, edge_band: f32, yaw_rad: f32) -> vec3<f32> {
    let finish_id = u.mode_flags.z;
    let foil_id = u.mode_flags.w;
    let gloss = u.camera_craft.w;
    var col = base_col;

    let tilt = yaw_rad * 0.9;
    let sheen_pos = (sheet_uv.x - 0.5) * cos(tilt) + (sheet_uv.y - 0.5) * sin(tilt);
    let band = exp(-pow((sheen_pos - sin(yaw_rad) * 0.35) * 4.5, 2.0));
    let sharp = exp(-pow((sheen_pos - sin(yaw_rad) * 0.25 + 0.14) * 11.0, 2.0));

    if (finish_id < 0.5) {
        // Gloss
        col = col + vec3<f32>(1.0) * (band * 0.22 + sharp * 0.32) * gloss;
    } else if (finish_id < 1.5) {
        // Matte satin frost
        col = mix(col, vec3<f32>(0.96), 0.06);
        let grain = (hash21(floor(sheet_uv * 220.0)) - 0.5) * 0.035;
        col = col + vec3<f32>(grain) + vec3<f32>(0.96) * band * 0.09 * gloss;
    } else {
        // Holo iridescent rainbow wave
        let h_phase = sheen_pos * 2.2 + yaw_rad * 1.4 + sin(sheet_uv.y * 14.0) * 0.08;
        let holo = rainbow(h_phase);
        col = mix(col, col * 0.85 + holo * 0.55, (0.28 + 0.42 * band) * (0.4 + 0.6 * gloss));
    }

    if (foil_id > 0.5) {
        let f_col = foil_color(foil_id);
        let mask_val = select(smoothstep(0.35, 0.88, edge_band), sample_foil_mask(sheet_uv), u.tex_flags.y > 0.5);
        let sparkle = 0.65 + 0.35 * sin(sheen_pos * 18.0 + yaw_rad * 5.0);
        col = mix(col, f_col * sparkle + vec3<f32>(0.25) * sharp, clamp(mask_val, 0.0, 1.0));
    }

    if (u.toggles.w > 0.5) {
        col = apply_soft_proof(col);
    }
    return col;
}

fn viewport_to_sheet(uv: vec2<f32>, margin_frac: f32) -> vec2<f32> {
    let vp_aspect = u.viewport_sheet.x / max(u.viewport_sheet.y, 1.0);
    let sheet_aspect = max(u.viewport_sheet.z, 0.05);
    let fit_h = min(1.0 - margin_frac, (1.0 - margin_frac) * vp_aspect / sheet_aspect) * u.camera_craft.z;
    let fit_w = fit_h * sheet_aspect / vp_aspect;
    return (uv - vec2<f32>(0.5)) / vec2<f32>(max(fit_w, 1e-4), max(fit_h, 1e-4)) + vec2<f32>(0.5);
}

fn render_flat(uv: vec2<f32>, frag_xy: vec2<f32>, is_dark: bool) -> vec3<f32> {
    let bg = studio_backdrop(uv, is_dark);
    let s_uv = viewport_to_sheet(uv, 0.16);
    if (s_uv.x < 0.0 || s_uv.x > 1.0 || s_uv.y < 0.0 || s_uv.y > 1.0) {
        // Subtle drop shadow around sheet
        let sd = sd_rounded_box(s_uv - vec2<f32>(0.5), vec2<f32>(0.5), 0.0);
        let shadow = exp(-max(sd, 0.0) * 28.0) * select(0.14, 0.35, is_dark);
        return bg * (1.0 - shadow);
    }

    let is_trans = u.extra.w > 0.5;
    let sheet_bg = select(vec3<f32>(1.0), checker_color(frag_xy), is_trans);
    let art = sample_artwork(s_uv);
    var col = over_rgba(art, vec4<f32>(sheet_bg, 1.0)).rgb;

    let mask = sheet_mask(s_uv);
    let show_trim_mask = u.poster_params.w > 0.5;
    if (show_trim_mask) {
        let outside = 1.0 - mask.r;
        let m_alpha = u.dim_params.x;
        col = mix(col, vec3<f32>(1.0), outside * m_alpha);
    }

    if (u.poster_params.z > 0.5) {
        let hidden = u32(u.extra.z + 0.5);
        let px_step = max(0.0025, 0.0032 / max(u.camera_craft.z, 0.5));

        // Bleed guide (bit 0) — red dashed border
        if ((hidden & 1u) == 0u) {
            let edge = min(min(s_uv.x, 1.0 - s_uv.x), min(s_uv.y, 1.0 - s_uv.y));
            if (edge < px_step * 1.4) {
                col = mix(col, vec3<f32>(0.94, 0.27, 0.27), 0.9);
            }
        }
        // Trim / die-cut guide (bit 1) — cyan (or pink for automatic die-cut)
        if ((hidden & 2u) == 0u && mask.g > 0.72) {
            let guide_col = select(vec3<f32>(0.13, 0.83, 0.93), vec3<f32>(0.93, 0.28, 0.60), u.tex_flags.w > 0.5);
            col = mix(col, guide_col, smoothstep(0.72, 0.92, mask.g));
        }
        // Safe zone guide (bit 2) — green
        if ((hidden & 4u) == 0u && mask.a > 0.58) {
            col = mix(col, vec3<f32>(0.29, 0.87, 0.50), smoothstep(0.58, 0.85, mask.a) * 0.85);
        }
        // Fold lines for book cover spread (bit 3) — amber
        let spine_norm = u.safe_params.w;
        if ((hidden & 8u) == 0u && spine_norm > 0.001) {
            let fl = 0.5 - spine_norm * 0.5;
            let fr = 0.5 + spine_norm * 0.5;
            let df = min(min(abs(s_uv.x - fl), abs(s_uv.x - fr)), abs(s_uv.x - 0.5));
            if (df < px_step * 0.9) {
                col = mix(col, vec3<f32>(0.96, 0.62, 0.04), 0.9);
            }
        }
        // Punch hole (bit 4) — purple
        if ((hidden & 16u) == 0u && u.punch_params.w > 0.5) {
            let aspect = u.viewport_sheet.z;
            let pd = length((s_uv - u.punch_params.xy) * vec2<f32>(aspect, 1.0));
            if (abs(pd - u.punch_params.z) < px_step * 1.1) {
                col = mix(col, vec3<f32>(0.66, 0.33, 0.97), 0.95);
            }
        }
        // Standee slot (bit 5) — purple
        if ((hidden & 32u) == 0u && u.slot_params.z > 0.5) {
            let sw = u.slot_params.x * 0.5;
            let sh = u.slot_params.y;
            let cy = 1.0 - u.shape_params.z - sh * 0.5;
            let sd = abs(sd_rounded_box(s_uv - vec2<f32>(0.5, cy), vec2<f32>(sw, sh * 0.5), 0.0));
            if (sd < px_step * 1.0) {
                col = mix(col, vec3<f32>(0.66, 0.33, 0.97), 0.95);
            }
        }
    }

    if (u.toggles.w > 0.5) {
        col = apply_soft_proof(col);
    }
    return col;
}

fn render_product_layer_with_cutout(s_uv: vec2<f32>, yaw_rad: f32, use_cutout: bool) -> vec4<f32> {
    if (!use_cutout) {
        if (s_uv.x < 0.0 || s_uv.x > 1.0 || s_uv.y < 0.0 || s_uv.y > 1.0) {
            return vec4<f32>(0.0);
        }
        let art_only = sample_artwork(s_uv);
        let sheet_col = over_rgba(art_only, vec4<f32>(1.0, 1.0, 1.0, select(1.0, 0.45, u.extra.w > 0.5))).rgb;
        return vec4<f32>(apply_craft(sheet_col, s_uv, 0.0, yaw_rad), 1.0);
    }
    let mask = sheet_mask(s_uv);
    let cov = mask.r * (1.0 - mask.b);
    if (cov <= 0.01) {
        return vec4<f32>(0.0);
    }
    let is_trans = u.extra.w > 0.5;
    let base_plate = select(vec3<f32>(1.0), vec3<f32>(0.88, 0.93, 0.98), is_trans);
    let art = sample_artwork(s_uv);
    var col = over_rgba(art, vec4<f32>(base_plate, select(1.0, 0.52, is_trans))).rgb;
    col = apply_craft(col, s_uv, mask.g, yaw_rad);
    // Subtle acrylic rim highlight
    col = mix(col, vec3<f32>(0.97, 0.99, 1.0), smoothstep(0.62, 0.98, mask.g) * select(0.28, 0.65, is_trans));
    return vec4<f32>(col, cov);
}

fn render_product_layer(s_uv: vec2<f32>, yaw_rad: f32) -> vec4<f32> {
    return render_product_layer_with_cutout(s_uv, yaw_rad, true);
}

fn render_showcase(uv: vec2<f32>, is_dark: bool) -> vec3<f32> {
    let bg = studio_backdrop(uv, is_dark);
    let yaw = u.camera_craft.x;
    let s_uv = viewport_to_sheet(uv, 0.22);

    var out_col = bg;
    if (u.toggles.x > 0.5) {
        let sh_shift = vec2<f32>(-sin(yaw) * 0.045, 0.035);
        let sh_mask = sheet_mask(s_uv - sh_shift);
        out_col = out_col * (1.0 - sh_mask.r * select(0.22, 0.42, is_dark));
    }

    // Extruded edge slab offset simulating physical thickness
    let thick_shift = vec2<f32>(sin(yaw) * u.slot_params.w * 0.85, u.slot_params.w * 0.55);
    let edge_mask = sheet_mask(s_uv - thick_shift);
    if (edge_mask.r * (1.0 - edge_mask.b) > 0.05) {
        let rim = select(vec3<f32>(0.76, 0.79, 0.84), vec3<f32>(0.80, 0.89, 0.97), u.extra.w > 0.5);
        out_col = over_rgba(vec4<f32>(rim, edge_mask.r * 0.92), vec4<f32>(out_col, 1.0)).rgb;
    }

    // Optional metal jump ring on keychain templates
    if (u.toggles.y > 0.5 && u.punch_params.w > 0.5) {
        let aspect = u.viewport_sheet.z;
        let ring_center = vec2<f32>(0.5, u.punch_params.y - 0.06);
        let rd = length((s_uv - ring_center) * vec2<f32>(aspect, 1.0));
        let ring_cov = 1.0 - smoothstep(0.011, 0.016, abs(rd - 0.052));
        let metal = mix(vec3<f32>(0.68, 0.71, 0.76), vec3<f32>(0.97, 0.98, 1.0), 0.5 + 0.5 * sin(yaw * 3.0 + rd * 80.0));
        out_col = over_rgba(vec4<f32>(metal, ring_cov), vec4<f32>(out_col, 1.0)).rgb;
    }

    let prod = render_product_layer(s_uv, yaw);
    return over_rgba(prod, vec4<f32>(out_col, 1.0)).rgb;
}

fn render_mockup_3d(uv: vec2<f32>, is_dark: bool) -> vec3<f32> {
    let bg = studio_backdrop(uv, is_dark);
    let yaw = u.camera_craft.x;
    let pitch = u.camera_craft.y;
    let aspect = u.viewport_sheet.z;
    let vp_aspect = u.viewport_sheet.x / max(u.viewport_sheet.y, 1.0);

    // Analytic foreshortened turntable projection
    let cy = max(0.28, abs(cos(yaw)));
    let cp = max(0.32, abs(cos(pitch)));
    let persp = 1.0 + (uv.x - 0.5) * sin(yaw) * 0.45 + (uv.y - 0.5) * sin(pitch) * 0.35;
    let p_vp = (uv - vec2<f32>(0.5)) * vec2<f32>(vp_aspect, 1.0) * persp / max(u.camera_craft.z, 0.35);
    let local = vec2<f32>(p_vp.x / (0.62 * aspect * cy), p_vp.y / (0.62 * cp)) + vec2<f32>(0.5);

    var out_col = bg;
    // Soft turntable floor shadow
    let floor_d = length((uv - vec2<f32>(0.5, 0.84)) * vec2<f32>(1.0, 4.2));
    out_col = out_col * (1.0 - exp(-floor_d * floor_d * 10.0) * select(0.18, 0.40, is_dark));

    // Extruded back/side layers for clear 3D thickness
    let ext_dir = vec2<f32>(sin(yaw) * 0.08, -sin(pitch) * 0.05) * (0.4 + u.slot_params.w * 8.0);
    for (var i = 6; i >= 1; i = i - 1) {
        let t = f32(i) / 6.0;
        let sm = sheet_mask(local - ext_dir * t);
        if (sm.r * (1.0 - sm.b) > 0.08) {
            let shade = mix(0.58, 0.86, 1.0 - t);
            let edge_col = select(vec3<f32>(shade), vec3<f32>(0.70, 0.84, 0.96) * shade, u.extra.w > 0.5);
            out_col = over_rgba(vec4<f32>(edge_col, sm.r * 0.95), vec4<f32>(out_col, 1.0)).rgb;
        }
    }

    let front = render_product_layer(local, yaw);
    out_col = over_rgba(front, vec4<f32>(out_col, 1.0)).rgb;

    // Book spine fold shading when spine_norm > 0
    if (u.safe_params.w > 0.001 && front.a > 0.2) {
        let ds = abs(local.x - 0.5);
        let crease = exp(-pow(ds / max(u.safe_params.w * 0.6, 0.01), 2.0));
        out_col = out_col * (1.0 - crease * 0.14);
    }
    return out_col;
}

fn render_booth(uv: vec2<f32>, is_dark: bool) -> vec3<f32> {
    let base_pal = palette_bg(u.poster_params.y);
    let bg = mix(base_pal, base_pal * 0.35, select(0.0, 0.45, is_dark));
    let vp_aspect = u.viewport_sheet.x / max(u.viewport_sheet.y, 1.0);
    let p = (uv - vec2<f32>(0.5)) * vec2<f32>(vp_aspect, 1.0);
    let is_bag = u.poster_params.x > 0.5;
    var col = mix(bg * 1.08, bg * 0.88, clamp(uv.y, 0.0, 1.0));

    if (is_bag) {
        // Canvas tote bag silhouette with subtle woven texture
        let body = sd_rounded_box(p - vec2<f32>(0.0, 0.08), vec2<f32>(0.36, 0.36), 0.03);
        let handle = abs(length((p - vec2<f32>(0.0, -0.26)) * vec2<f32>(1.3, 1.0)) - 0.19) - 0.025;
        let bag_mask = 1.0 - smoothstep(-0.004, 0.004, min(body, select(1.0, handle, p.y < -0.25)));
        let weave = (sin(p.x * 240.0) * sin(p.y * 240.0)) * 0.018;
        let canvas_col = vec3<f32>(0.95, 0.92, 0.87) + vec3<f32>(weave);
        col = mix(col, canvas_col, bag_mask);
    } else {
        // Backing display card with soft shadow
        let card_d = sd_rounded_box(p, vec2<f32>(0.34, 0.44), 0.035);
        let card_sh = exp(-max(sd_rounded_box(p - vec2<f32>(0.0, 0.02), vec2<f32>(0.34, 0.44), 0.035), 0.0) * 18.0) * 0.22;
        col = col * (1.0 - card_sh);
        let card_mask = 1.0 - smoothstep(-0.003, 0.003, card_d);
        let card_col = mix(vec3<f32>(1.0), base_pal, 0.08);
        col = mix(col, card_col, card_mask);
    }

    // Mounted product inside booth card/bag
    let s_uv = viewport_to_sheet(vec2<f32>(uv.x, uv.y + 0.04), 0.38);
    if (u.toggles.x > 0.5) {
        let sh = sheet_mask(s_uv - vec2<f32>(0.015, 0.025));
        col = col * (1.0 - sh.r * 0.20);
    }
    let prod = render_product_layer(s_uv, u.camera_craft.x);
    col = over_rgba(prod, vec4<f32>(col, 1.0)).rgb;

    // Natively rasterized CoreText / DirectWrite title & signature overlay
    if (u.tex_flags.z > 0.5) {
        let t_uv = (uv - vec2<f32>(0.5, 0.78)) / vec2<f32>(0.62, 0.16) + vec2<f32>(0.5);
        if (t_uv.x >= 0.0 && t_uv.x <= 1.0 && t_uv.y >= 0.0 && t_uv.y <= 1.0) {
            let txt = textureSampleLevel(text_overlay_tex, stage_sampler, t_uv, 0.0);
            col = over_rgba(txt, vec4<f32>(col, 1.0)).rgb;
        }
    }
    return col;
}

fn render_compare(uv: vec2<f32>, is_dark: bool) -> vec3<f32> {
    var col = studio_backdrop(uv, is_dark);
    let vp_aspect = u.viewport_sheet.x / max(u.viewport_sheet.y, 1.0);
    let tilt = u.motion_a.x;
    let cos_t = max(0.06, cos(tilt));
    let sin_t = sin(tilt);

    let item_w = u.dim_params.y;
    let item_h = u.dim_params.z;
    let item_d = u.dim_params.w;
    let ref_w = u.ref_params.x;
    let ref_h = u.ref_params.y;
    let ref_d = u.ref_params.z;
    let is_coin = u.ref_params.w < 1.5;

    let total_mm_w = item_w + ref_w + 26.0;
    let max_mm_h = max(item_h, ref_h) + max(item_d, ref_d) * 2.0 + 18.0;
    let mm_per_y = max(max_mm_h / 0.68, (total_mm_w / max(vp_aspect, 0.3)) / 0.80);

    let p_mm = (uv - vec2<f32>(0.5, 0.5)) * vec2<f32>(vp_aspect * mm_per_y, mm_per_y);
    let item_cx = -(ref_w + 20.0) * 0.5;
    let ref_cx = (item_w + 20.0) * 0.5;

    // Subtle desk baseline rule
    if (abs(uv.y - 0.82) < 0.002) {
        col = mix(col, select(vec3<f32>(0.72), vec3<f32>(0.34), is_dark), 0.45);
    }

    // Left: trimmed product (orthographic projection with thickness edge)
    let ip = p_mm - vec2<f32>(item_cx, 0.0);
    if (tilt > 1.48) {
        // Side 90° view — exact thickness edge comparison
        let d_side = sd_rounded_box(ip, vec2<f32>(item_w * 0.5, item_d * 0.5), 0.3);
        let m_side = 1.0 - smoothstep(-0.2, 0.2, d_side);
        let edge_c = select(vec3<f32>(0.78, 0.82, 0.88), vec3<f32>(0.70, 0.84, 0.96), u.extra.w > 0.5);
        col = mix(col, edge_c, m_side);
    } else {
        let proj_h = item_h * cos_t;
        let edge_h = item_d * sin_t;
        let d_edge = sd_rounded_box(ip - vec2<f32>(0.0, proj_h * 0.5 + edge_h * 0.5), vec2<f32>(item_w * 0.5, edge_h * 0.5), 0.2);
        let m_edge = 1.0 - smoothstep(-0.2, 0.2, d_edge);
        col = mix(col, vec3<f32>(0.68, 0.74, 0.82), m_edge);

        let s_uv = vec2<f32>(ip.x / max(item_w, 1.0) + 0.5, ip.y / max(proj_h, 1.0) + 0.5);
        if (s_uv.x >= 0.0 && s_uv.x <= 1.0 && s_uv.y >= 0.0 && s_uv.y <= 1.0) {
            let trimmed_uv = vec2<f32>(
                mix(u.shape_params.y, 1.0 - u.shape_params.y, s_uv.x),
                mix(u.shape_params.z, 1.0 - u.shape_params.z, s_uv.y),
            );
            let prod = render_product_layer(trimmed_uv, -0.15);
            col = over_rgba(prod, vec4<f32>(col, 1.0)).rgb;
        }
    }

    // Right: reference object (¥1 coin or ISO bank card)
    let rp = p_mm - vec2<f32>(ref_cx, 0.0);
    if (tilt > 1.48) {
        let d_rs = sd_rounded_box(rp, vec2<f32>(ref_w * 0.5, ref_d * 0.5), 0.2);
        let m_rs = 1.0 - smoothstep(-0.2, 0.2, d_rs);
        let rc = select(vec3<f32>(0.85, 0.87, 0.90), vec3<f32>(0.76, 0.80, 0.86), is_coin);
        col = mix(col, rc, m_rs);
    } else if (is_coin) {
        let ry = max(0.8, ref_h * 0.5 * cos_t);
        let rx = ref_w * 0.5;
        let e = length(vec2<f32>(rp.x / rx, rp.y / ry));
        let edge_e = length(vec2<f32>(rp.x / rx, (rp.y - ref_d * sin_t) / ry));
        if (edge_e <= 1.0 && e > 0.95) {
            col = vec3<f32>(0.62, 0.65, 0.70);
        }
        if (e <= 1.0) {
            let rim = smoothstep(0.84, 0.92, e);
            let sheen = 0.82 + 0.14 * cos(atan2(rp.y, rp.x) * 2.0 + 0.8);
            col = mix(vec3<f32>(0.80, 0.83, 0.87) * sheen, vec3<f32>(0.68, 0.71, 0.76), rim * 0.5);
        }
    } else {
        let proj_rh = ref_h * cos_t;
        let d_card = sd_rounded_box(rp, vec2<f32>(ref_w * 0.5, proj_rh * 0.5), 3.18 * cos_t);
        if (d_card <= 0.0) {
            col = mix(vec3<f32>(0.18, 0.26, 0.42), vec3<f32>(0.32, 0.50, 0.74), clamp(rp.x / ref_w + 0.5, 0.0, 1.0));
            // Subtle metallic EMV chip
            let d_chip = sd_rounded_box(rp - vec2<f32>(-ref_w * 0.27, -proj_rh * 0.05), vec2<f32>(6.0, 4.6 * cos_t), 1.0 * cos_t);
            if (d_chip <= 0.0) {
                col = vec3<f32>(0.88, 0.76, 0.46);
            }
        }
    }
    return col;
}

fn render_motion(uv: vec2<f32>, is_dark: bool) -> vec3<f32> {
    var col = studio_backdrop(uv, is_dark);
    let action = u.motion_a.y;
    let amount = u.motion_a.z;
    let angle = u.motion_b.x;
    let side = u.motion_b.y;
    let star_x = u.motion_b.w;
    let use_cutout = u.toggles.z > 0.5;

    if (action < 0.5) {
        // 0: Peel sticker — fold line sweeping diagonally with bright curled backing
        let s_uv = viewport_to_sheet(uv, 0.24);
        let dir = vec2<f32>(cos(angle) * side, sin(angle));
        let proj = dot(s_uv - vec2<f32>(0.5), dir);
        let fold = mix(0.65, -0.65, clamp(amount, 0.0, 1.0));
        let m = select(1.0, sheet_mask(s_uv).r, use_cutout);
        let in_box = s_uv.x >= 0.0 && s_uv.x <= 1.0 && s_uv.y >= 0.0 && s_uv.y <= 1.0;
        if (proj <= fold && m > 0.01 && in_box) {
            let prod = render_product_layer_with_cutout(s_uv, (amount - 0.5) * 0.8, use_cutout);
            col = over_rgba(prod, vec4<f32>(col, 1.0)).rgb;
        } else if (m > 0.01 && in_box) {
            col = mix(col, vec3<f32>(0.97, 0.96, 0.92), m * 0.92);
        }
        let flap_d = proj - fold;
        if (flap_d > 0.0 && flap_d < 0.22 && m > 0.01 && in_box) {
            let shade = mix(0.98, 0.80, flap_d / 0.22);
            col = mix(col, vec3<f32>(shade, shade, shade * 1.02), m * 0.92);
        }
    } else if (action < 1.5) {
        // 1: Open OPP packaging wrapper — product revealed as pouch slides down
        let slide = smoothstep(0.45, 1.0, amount) * 0.36;
        let s_uv = viewport_to_sheet(uv + vec2<f32>(0.0, slide * 0.12), 0.26);
        let prod = render_product_layer_with_cutout(s_uv, amount * 0.35, use_cutout);
        col = over_rgba(prod, vec4<f32>(col, 1.0)).rgb;

        let pouch_uv = viewport_to_sheet(uv - vec2<f32>(0.0, slide), 0.22);
        let tear_x = clamp(amount * 1.9, 0.0, 1.0);
        if (pouch_uv.x >= 0.0 && pouch_uv.x <= 1.0 && pouch_uv.y >= 0.0 && pouch_uv.y <= 1.0) {
            let sheen = exp(-pow((pouch_uv.x + pouch_uv.y - 0.95) * 6.0, 2.0)) * 0.32;
            col = mix(col, vec3<f32>(0.94, 0.97, 1.0), 0.14 + sheen);
            if (pouch_uv.y < 0.06 && pouch_uv.x > tear_x) {
                col = mix(col, vec3<f32>(1.0, 0.86, 0.42), 0.55);
            }
        }
    } else if (action < 2.5) {
        // 2: Tear perforated card along vertical line
        let tear = clamp(amount, 0.0, 1.0);
        let split_x = mix(0.5, 0.65, step(0.0, side));
        let sep = tear * 0.08 * side;
        let s_left = viewport_to_sheet(uv + vec2<f32>(sep * 0.3, 0.0), 0.24);
        let s_right = viewport_to_sheet(uv - vec2<f32>(sep, tear * 0.05), 0.24);
        let jag = sin(uv.y * 190.0) * 0.008;
        if (s_left.x < split_x + jag) {
            col = over_rgba(render_product_layer_with_cutout(s_left, -0.2, use_cutout), vec4<f32>(col, 1.0)).rgb;
        }
        if (s_right.x >= split_x + jag) {
            col = over_rgba(render_product_layer_with_cutout(s_right, tear * 0.6, use_cutout), vec4<f32>(col, 1.0)).rgb;
        }
        if (abs(s_left.x - split_x) < 0.004 && tear < 0.15) {
            col = mix(col, vec3<f32>(0.95, 0.62, 0.04), 0.8);
        }
    } else {
        // 3: Swing acrylic keychain around top ring + trailing star charm
        let pivot = vec2<f32>(0.5, 0.14);
        let ang = amount * 0.42;
        let vp_aspect = u.viewport_sheet.x / max(u.viewport_sheet.y, 1.0);
        let d = (uv - pivot) * vec2<f32>(vp_aspect, 1.0);
        let ca = cos(-ang);
        let sa = sin(-ang);
        let rot = vec2<f32>(d.x * ca - d.y * sa, d.x * sa + d.y * ca);
        let rot_uv = rot / vec2<f32>(vp_aspect, 1.0) + pivot;
        let s_uv = viewport_to_sheet(rot_uv - vec2<f32>(0.0, 0.07), 0.30);

        let prod = render_product_layer_with_cutout(s_uv, ang * 1.4, use_cutout);
        col = over_rgba(prod, vec4<f32>(col, 1.0)).rgb;

        // Metal jump ring + chain link at pivot
        let ring_d = length((uv - pivot) * vec2<f32>(vp_aspect, 1.0));
        let ring_m = 1.0 - smoothstep(0.008, 0.012, abs(ring_d - 0.032));
        col = mix(col, vec3<f32>(0.85, 0.87, 0.90), ring_m);

        // Trailing star charm bouncing against the chain
        let star_pos = pivot + vec2<f32>(star_x * 0.14 / vp_aspect, 0.09);
        let sd = length((uv - star_pos) * vec2<f32>(vp_aspect, 1.0));
        let star_m = 1.0 - smoothstep(0.022, 0.026, sd);
        let star_col = select(vec3<f32>(0.98, 0.84, 0.38), vec3<f32>(1.0, 0.97, 0.78), u.extra.x > 0.5);
        col = mix(col, star_col, star_m);
    }

    return col;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let mode = u.mode_flags.x;
    let is_dark = u.mode_flags.y > 0.5;
    var rgb: vec3<f32>;

    if (mode < 0.5) {
        rgb = render_flat(in.uv, in.pos.xy, is_dark);
    } else if (mode < 1.5) {
        rgb = render_showcase(in.uv, is_dark);
    } else if (mode < 2.5) {
        rgb = render_mockup_3d(in.uv, is_dark);
    } else if (mode < 3.5) {
        rgb = render_booth(in.uv, is_dark);
    } else if (mode < 4.5) {
        rgb = render_compare(in.uv, is_dark);
    } else {
        rgb = render_motion(in.uv, is_dark);
    }

    return vec4<f32>(srgb_to_linear(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0))), 1.0);
}
