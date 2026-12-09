struct MipDispatchParams {
    src_size: vec2<u32>,
    dst_size: vec2<u32>,
    dirty_origin: vec2<u32>,
    dirty_size: vec2<u32>,
}

@group(0) @binding(0) var src_tex: texture_2d<f32>;
@group(0) @binding(1) var dst_tex: texture_storage_2d<rgba8unorm, write>;
@group(1) @binding(0) var<uniform> params: MipDispatchParams;

fn linear_to_srgb_ch(c: f32) -> f32 {
    let clamped = clamp(c, 0.0, 1.0);
    if (clamped <= 0.0031308) {
        return clamped * 12.92;
    }
    return 1.055 * pow(clamped, 1.0 / 2.4) - 0.055;
}

fn load_src_clamped(coord: vec2<i32>) -> vec4<f32> {
    let max_coord = vec2<i32>(params.src_size) - vec2<i32>(1, 1);
    let clamped = clamp(coord, vec2<i32>(0, 0), max_coord);
    return textureLoad(src_tex, clamped, 0);
}

fn polyphase_box_downsample(dst_coord: vec2<u32>) -> vec4<f32> {
    let base = vec2<i32>(dst_coord * vec2<u32>(2u, 2u));

    var wx = array<f32, 3>(1.0, 1.0, 0.0);
    var wy = array<f32, 3>(1.0, 1.0, 0.0);

    if ((params.src_size.x & 1u) == 1u && params.dst_size.x > 0u) {
        let nf = f32(params.dst_size.x);
        let xf = f32(dst_coord.x);
        let w0 = (nf - xf) / (2.0 * nf + 1.0) * 2.0;
        let w1 = nf / (2.0 * nf + 1.0) * 2.0;
        let w2 = (1.0 + xf) / (2.0 * nf + 1.0) * 2.0;
        wx = array<f32, 3>(w0, w1, w2);
    }

    if ((params.src_size.y & 1u) == 1u && params.dst_size.y > 0u) {
        let nf = f32(params.dst_size.y);
        let yf = f32(dst_coord.y);
        let w0 = (nf - yf) / (2.0 * nf + 1.0) * 2.0;
        let w1 = nf / (2.0 * nf + 1.0) * 2.0;
        let w2 = (1.0 + yf) / (2.0 * nf + 1.0) * 2.0;
        wy = array<f32, 3>(w0, w1, w2);
    }

    var acc = vec4<f32>(0.0, 0.0, 0.0, 0.0);
    var total_w = 0.0;
    for (var j = 0; j < 3; j = j + 1) {
        let yw = wy[j];
        if (yw <= 0.0) {
            continue;
        }
        for (var i = 0; i < 3; i = i + 1) {
            let xw = wx[i];
            if (xw <= 0.0) {
                continue;
            }
            let w = xw * yw;
            acc = acc + load_src_clamped(base + vec2<i32>(i, j)) * w;
            total_w = total_w + w;
        }
    }

    if (total_w > 0.0) {
        return acc / total_w;
    }
    return vec4<f32>(0.0, 0.0, 0.0, 0.0);
}

@compute @workgroup_size(8, 8, 1)
fn cs_main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if (gid.x >= params.dirty_size.x || gid.y >= params.dirty_size.y) {
        return;
    }
    let dst_coord = params.dirty_origin + gid.xy;
    if (dst_coord.x >= params.dst_size.x || dst_coord.y >= params.dst_size.y) {
        return;
    }

    let linear_premul = polyphase_box_downsample(dst_coord);
    let encoded = vec4<f32>(
        linear_to_srgb_ch(linear_premul.r),
        linear_to_srgb_ch(linear_premul.g),
        linear_to_srgb_ch(linear_premul.b),
        clamp(linear_premul.a, 0.0, 1.0),
    );
    textureStore(dst_tex, vec2<i32>(dst_coord), encoded);
}
