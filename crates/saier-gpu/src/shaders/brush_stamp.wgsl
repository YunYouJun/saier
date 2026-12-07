struct TileDispatchParams {
    origin_x: i32,
    origin_y: i32,
    dab_count: u32,
    flags: u32,
};

struct GpuDab {
    x: f32,
    y: f32,
    radius: f32,
    opacity: f32,
    hardness: f32,
    r: f32,
    g: f32,
    b: f32,
};

@group(0) @binding(0) var<uniform> params: TileDispatchParams;
@group(0) @binding(1) var<storage, read> dabs: array<GpuDab>;
@group(0) @binding(2) var<storage, read_write> pixels: array<vec4<f32>>;

@compute @workgroup_size(16, 16, 1)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let lx = gid.x;
    let ly = gid.y;
    if (lx >= 256u || ly >= 256u) {
        return;
    }

    let idx = ly * 256u + lx;
    var dst = pixels[idx];

    let doc_x = f32(params.origin_x + i32(lx)) + 0.5;
    let doc_y = f32(params.origin_y + i32(ly)) + 0.5;
    let is_erase = (params.flags & 1u) != 0u;
    let lock_alpha = (params.flags & 2u) != 0u;

    for (var i = 0u; i < params.dab_count; i = i + 1u) {
        let dab = dabs[i];
        if (dab.opacity <= 0.0 || dab.radius <= 0.0) {
            continue;
        }
        let r = max(dab.radius, 0.5);
        let dx = doc_x - dab.x;
        let dy = doc_y - dab.y;
        let dist = sqrt(dx * dx + dy * dy);
        if (dist >= r + 0.5) {
            continue;
        }

        let inner_r = r * clamp(dab.hardness, 0.0, 0.99);
        var falloff = 1.0;
        if (dist > inner_r) {
            let t = clamp((dist - inner_r) / max(r + 0.5 - inner_r, 0.5), 0.0, 1.0);
            falloff = 1.0 - t * t * (3.0 - 2.0 * t);
        }

        let alpha = clamp(dab.opacity * falloff, 0.0, 1.0);
        if (alpha <= 0.0) {
            continue;
        }

        if (is_erase) {
            let keep = 1.0 - alpha;
            dst = dst * keep;
        } else {
            let src_rgb = clamp(vec3<f32>(dab.r, dab.g, dab.b), vec3<f32>(0.0), vec3<f32>(1.0)) * alpha;
            let inv_a = 1.0 - alpha;
            if (lock_alpha) {
                if (dst.a > 0.0) {
                    let out_rgb = src_rgb * dst.a + dst.rgb * inv_a;
                    dst = vec4<f32>(out_rgb, dst.a);
                }
            } else {
                let out_rgb = src_rgb + dst.rgb * inv_a;
                let out_a = alpha + dst.a * inv_a;
                dst = vec4<f32>(out_rgb, out_a);
            }
        }
    }

    pixels[idx] = clamp(dst, vec4<f32>(0.0), vec4<f32>(1.0));
}
