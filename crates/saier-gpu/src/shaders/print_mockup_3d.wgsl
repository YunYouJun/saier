// Rotation columns have a 16-byte stride in uniform address space.
struct Frame {
    rotation: mat3x3f,
    frame: vec3f,
    floor_slope: f32,
    shadow: vec4f,
    finish: u32,
    dark: u32,
    stand: u32,
    time_sec: f32,
    studio: u32,
    print_mode: u32,
    glare: u32,
}
@group(0) @binding(0) var<uniform> u: Frame;
@group(0) @binding(1) var art_tex: texture_2d<f32>;
@group(0) @binding(2) var foil_mask_tex: texture_2d<f32>;
@group(0) @binding(3) var linear_sampler: sampler;

struct Surface {
    @builtin(position) position: vec4f,
    @location(0) world: vec3f,
    @location(1) normal: vec3f,
    @location(2) model: vec3f,
    @location(3) uv: vec2f,
    @location(4) @interpolate(flat) material: u32,
}

@vertex fn vs(@location(0) p: vec3f, @location(1) n: vec3f,
              @location(2) uv: vec2f, @location(3) mat: u32,
              @builtin(vertex_index) id: u32) -> Surface {
    let world = u.rotation * p;
    let w = 1. - world.z / 6.;
    // Remap GL clip depth [-w,w] to [0,w]. NDC +Y is up on both APIs.
    var clip = vec4f(world.xy * u.frame.xy + vec2f(0., u.frame.z*w),
                     .5*w - world.z*.125, w);
    var st = uv;
    if u.studio == 1u {
        st = vec2f(f32((id << 1u) & 2u), f32(id & 2u));
        clip = vec4f(st*2.-1., .99, 1.);
    }
    return Surface(clip, world, u.rotation*n, p, st, mat);
}

fn sq(a: f32) -> f32 { return a*a; }
fn hash(p: vec2f) -> f32 {
    var q = fract(p.xyx * vec3f(.1031,.1030,.0973));
    q += dot(q,q.yzx+33.33);
    return fract((q.x+q.y)*q.z);
}

// ACES fit followed by the piecewise sRGB transfer function.
fn film(x: vec3f) -> vec3f {
    let y = saturate((x*(2.51*x+.03))/(x*(2.43*x+.59)+.14));
    return select(12.92*y, 1.055*pow(y,vec3f(1./2.4))-.055, y>=vec3f(.0031308));
}

fn studio(uv: vec2f, pixel: vec2f) -> vec3f {
    let a = select(vec3f(216,220,227),vec3f(11,16,27),u.dark!=0u);
    let b = select(vec3f(238,241,245),vec3f(26,35,53),u.dark!=0u);
    var bg = mix(a,b,.18+.82*exp(-5.*sq(uv.y-.42)-2.*sq(uv.x-.5)))/255.;
    var p = ((uv*2.-1.)-vec2f(0.,u.frame.z))/u.frame.xy-u.shadow.xy;
    p.y -= u.floor_slope*clamp(p.x,-u.shadow.z,u.shadow.z);
    let q = p/u.shadow.zw;
    var contact = exp(-2.4*dot(q,q));
    if u.floor_slope!=0. {
        contact = exp(-2.4*sq(q.y)-6.*sq(max(abs(q.x)-.75,0.)));
    }
    let soft = exp(-.9*sq(q.x-.12)-.19*sq(q.y));
    bg *= 1.-.22*contact-.13*soft;
    if u.stand!=0u {
        bg += vec3f(.01,.12,.14)*exp(-6.*sq(length(q)-.84));
    }
    return bg+(hash(pixel)-.5)/255.;
}

fn card(p: vec2f, extent: vec2f, blur: f32) -> f32 {
    let d = abs(p)-extent;
    return 1.-smoothstep(-blur,blur,max(d.x,d.y));
}

fn environment(r: vec3f, rough: f32) -> vec3f {
    let blur = .014+rough*rough*1.3;
    var light = mix(vec3f(.48,.46,.43),vec3f(.13,.16,.23),smoothstep(-.6,.75,r.y));
    light *= 1.-.91*card(vec2f(r.x+.28*r.y+.38,r.y),vec2f(.13,.88),blur);
    light *= 1.-.84*card(vec2f(r.x-.42,r.y+.1),vec2f(.11,.94),blur);
    light += vec3f(4.8,5.3,6.)*card(vec2f(r.x+.14,r.y-.76),vec2f(.63,.18),blur);
    light += vec3f(8.,7.9,7.6)*card(vec2f(r.x+.31*r.y+.76,r.y+.12),vec2f(.074,.74),blur);
    light += vec3f(3.8,2.9,2.1)*card(vec2f(r.x-.9,r.y),vec2f(.07,.56),blur);
    return mix(light,vec3f(.52),rough*.78);
}

fn fresnel(f: vec3f, v: f32) -> vec3f {
    return f+(1.-f)*pow(1.-saturate(v),5.);
}
fn smith(x: f32, a2: f32) -> f32 {
    return 2.*x/(x+sqrt(a2+(1.-a2)*x*x));
}
fn ggx(nh: f32, nv: f32, nl: f32, rough: f32) -> f32 {
    let a2 = max(.000012,sq(sq(rough)));
    let D = a2/(3.14159265*sq(nh*nh*(a2-1.)+1.));
    return D*smith(nv,a2)*smith(nl,a2)/max(4.*nv*nl,.0001);
}

fn flakes(p: vec2f, h: vec3f, seed: f32) -> vec3f {
    let id = floor(p);
    var best = 5.;
    var cell = id;
    for (var j = -1; j<=1; j++) {
        for (var i = -1; i<=1; i++) {
            let k = id+vec2f(f32(i),f32(j));
            let d = k+vec2f(hash(k),hash(k+13.))-p;
            if dot(d,d)<best {
                best = dot(d,d);
                cell = k;
            }
        }
    }
    let a = hash(cell+seed);
    let slope = vec2f(hash(cell+41.),hash(cell-8.))-.5;
    let n = normalize(vec3f(slope*2.,1.));
    let sparkle = pow(saturate(dot(h,n)),145.);
    let size = .014+.05*a;
    let tint = select(select(vec3f(1.),vec3f(.58,.81,1.),a<.66),vec3f(1.,.63,.21),a<.33);
    return tint*(.23+sparkle*25.)*(1.-smoothstep(0.,size,best));
}

@fragment fn fs(s: Surface, @builtin(front_facing) front: bool) -> @location(0) vec4f {
    let uv = s.uv;
    if u.studio==1u {
        return vec4f(studio(uv,s.position.xy),1.);
    }
    // Equivalent to UNPACK_FLIP_Y_WEBGL on a top-down input image.
    let st = vec2f(uv.x,1.-uv.y);
    let art = textureSample(art_tex,linear_sampler,st);
    let mask = textureSample(foil_mask_tex,linear_sampler,st).r;
    let V = normalize(vec3f(0,0,6)-s.world);
    var N = normalize(select(-s.normal,s.normal,front));
    let L = normalize(vec3f(-.52,.68,1.));
    let H = normalize(V+L);
    var base = pow(art.rgb,vec3f(2.2));
    var metallic = 0.;
    var rough = .49;
    var coat_weight = 0.;
    var coat_roughness = .07;
    var extra = vec3f(0.);
    let sheet_width = fwidth(s.model.z)*2450.;
    let grain = hash(floor(uv*1120.))-.5;
    let dx = dpdx(s.world);
    let dy = dpdy(s.world);
    let sx = cross(dy,N);
    let sy = cross(N,dx);
    let det = dot(dx,sx);
    let slope = (dpdx(mask)*sx+dpdy(mask)*sy)*sign(det)/max(abs(det),1.e-9);
    let stand = u.stand!=0u;
    let glare_on = u.glare!=0u;
    if s.material==4u || s.material==6u {
        let is_base = s.material==6u;
        let cut_edge = saturate(uv.x);
        let depth_t = saturate(uv.y);
        let nv = saturate(dot(N,V));
        let nl = saturate(dot(N,L));
        let nh = saturate(dot(N,H));
        // PMMA acrylic IOR = 1.49 -> F0 = 0.0387
        let F = fresnel(vec3f(.0387),nv).r;
        let R = reflect(-V,N);
        let refl_flat = environment(R,.015);
        let refl_edge = environment(R,.035);
        // True internal refracted ray bouncing off the cut sidewall (TIR!)
        let entry_n = normalize(u.rotation*vec3f(0.,0.,select(-1.,1.,front)));
        let inside_ray = refract(-V,entry_n,1./1.49);
        let cos_i = abs(dot(inside_ray,N));
        let sin_t2 = 1.49*1.49*(1.-cos_i*cos_i);
        let tir = smoothstep(.95,1.03,sin_t2);
        let internal_refl = environment(reflect(inside_ray,N),.025);
        let inner_crease = exp(-sq((cut_edge-.44)/.08));
        let outer_lip = exp(-sq((cut_edge-.84)/.075));
        let wall_mask = smoothstep(.86,.98,cut_edge);
        let bevel_mask = smoothstep(.28,.46,cut_edge)*(1.-wall_mask);
        let flat_mask = 1.-smoothstep(.15,.38,cut_edge);
        let wall_rim = saturate(exp(-sq(depth_t/.15))+exp(-sq((1.-depth_t)/.15)));
        let wall_core = 1.-wall_rim;
        let spec_key = ggx(nh,nv,nl,.038)*nl*.55;
        let highlight = smoothstep(2.2,7.,refl_flat.g);
        // Water-clear polished PMMA face (zero diffuse white pedestal)
        let flat_alpha = clamp(.008+.11*F+.035*highlight,.008,.12);
        let flat_rgb = refl_flat*(F*.72+.006)+vec3f(spec_key*.16);
        let pmma_tint = exp(-vec3f(.18,.06,.03)*(.14+.52*wall_mask));
        let edge_dark_card = 1.-smoothstep(.25,1.15,internal_refl.g);
        var bevel_alpha = clamp(.16+.28*inner_crease+.22*outer_lip+.24*F+.14*tir,.14,.74);
        var bevel_rgb = mix(pmma_tint*(.18+.38*internal_refl),pmma_tint*(.55+.35*refl_edge),outer_lip)
            +vec3f(spec_key*.48);
        if u.dark==0u {
            bevel_rgb = mix(bevel_rgb,vec3f(.09,.12,.16),.42*inner_crease*edge_dark_card+.18*inner_crease);
        }
        var wall_alpha = clamp(.32+.28*tir+.18*wall_rim+.20*F,.28,.86);
        var wall_rgb = pmma_tint*(internal_refl*(.32+.58*tir)+refl_edge*.22)*wall_core
            +pmma_tint*(.62+.38*refl_edge)*wall_rim*.55
            +vec3f(spec_key*.65);
        if u.dark==0u {
            wall_rgb = mix(wall_rgb,vec3f(.10,.14,.19),.38*wall_core*edge_dark_card);
        }
        if !front && (wall_mask>.2 || bevel_mask>.2) {
            wall_alpha = min(.90,wall_alpha+.10);
            bevel_alpha = min(.80,bevel_alpha+.08);
            let back_edge = select(vec3f(.10,.13,.18),vec3f(.18,.22,.28),u.dark!=0u);
            wall_rgb = mix(wall_rgb,back_edge,.26*wall_core);
            bevel_rgb = mix(bevel_rgb,back_edge,.24*inner_crease);
        }
        var rgb = flat_rgb*flat_mask+bevel_rgb*bevel_mask+wall_rgb*wall_mask;
        var alpha = flat_alpha*flat_mask+bevel_alpha*bevel_mask+wall_alpha*wall_mask;
        if glare_on && !is_base {
            let diag = dot(s.model.xy,vec2f(.78,.62));
            let band_center = -.15+.42*R.x+.18*R.y;
            let diag_band = exp(-sq((diag-band_center)/.24));
            let spectral = .5+.5*cos(diag*4.4+nv*5.2+dot(V,R)*1.8+vec3f(0.,2.094,4.189));
            let flat_str = select(.11,.28,u.finish==3u);
            let edge_str = select(.20,.42,u.finish==3u);
            let flat_gate = diag_band*(.35+.65*smoothstep(.3,2.2,refl_flat.g));
            let edge_gate = diag_band*(.40+.60*tir);
            rgb += spectral*(flat_mask*flat_str*flat_gate+(bevel_mask*.75+wall_mask)*edge_str*edge_gate);
            alpha = clamp(alpha+flat_mask*.04*flat_gate+(bevel_mask+wall_mask)*.06*edge_gate,.012,.88);
        }
        return vec4f(film(rgb),alpha);
    }
    var out_alpha = 1.;
    if s.material==0u || s.material==5u {
        let is_back = s.material==5u;
        let is_white_back = stand && u.print_mode==1u && is_back;
        let is_translucent = stand && u.print_mode==2u;
        if is_white_back {
            base = vec3f(.95,.95,.93);
            rough = .62;
            out_alpha = smoothstep(.08,.55,art.a);
        } else if is_translucent {
            let lum = dot(base,vec3f(.299,.587,.114));
            base = mix(base,pow(art.rgb,vec3f(1.85)),.25);
            out_alpha = art.a*mix(.58,.84,1.-lum);
            if u.finish==0u {
                coat_weight = .88;
                coat_roughness = .04;
                rough = .28;
            } else if u.finish==1u {
                let gold = smoothstep(.18,.77,mask);
                base = mix(base,pow(vec3f(229,185,92)/255.,vec3f(2.2)),gold);
                rough = mix(.36,.11,gold);
                metallic = .92*gold;
            } else if u.finish==2u {
                rough = .32;
                coat_weight = .72;
                let h = transpose(u.rotation)*normalize(H+.037*vec3f(sin(u.time_sec),cos(u.time_sec*.73),0.));
                extra = (flakes(uv*128.,h,11.)+flakes(uv*238.,h,5.)*.59)*(.64+mask);
            } else {
                let nv = saturate(dot(N,V));
                let nh = saturate(dot(N,H));
                let phase = 22.*nv+14.*nh+dot(uv,vec2f(8.,-10.));
                let spectral = .5+.5*cos(phase*vec3f(1.,1.17,1.38)+vec3f(0.,2.,4.));
                extra = spectral*(.12+.48*mask+.18*sq(1.-nv))*(.32+nh*.30);
                rough = .22;
                coat_weight = .78;
            }
        } else {
            if stand {
                out_alpha = art.a;
            }
            if u.finish==0u {
                coat_weight = .96;
                coat_roughness = .035;
                N = normalize(N+u.rotation*vec3f((uv-.5)*.036,0.));
            } else if u.finish==1u {
                let gold = smoothstep(.18,.77,mask);
                base = mix(base*(1.+.14*grain),pow(vec3f(229,185,92)/255.,vec3f(2.2)),gold);
                rough = mix(.72,.11,gold);
                metallic = .96*gold;
                let fiber = vec2f(grain,hash(floor(uv*910.)+17.)-.5);
                N = normalize(N-.004*slope+u.rotation*vec3f(fiber*mix(.12,.021,gold),0.));
            } else if u.finish==2u {
                rough = .37;
                metallic = .33+.22*mask;
                coat_weight = .65;
                let h = transpose(u.rotation)*normalize(H+.037*vec3f(sin(u.time_sec),cos(u.time_sec*.73),0.));
                extra = (flakes(uv*128.,h,11.)+flakes(uv*238.,h,5.)*.59)*(.64+mask);
            } else {
                let nv = saturate(dot(N,V));
                let nh = saturate(dot(N,H));
                let wave = sin(dot(uv,vec2f(39.,75.))+.7*sin(uv.y*39.));
                let phase = 27.*nv+16.*nh+wave*.85+dot(uv,vec2f(7.,-9.));
                let spectral = .5+.5*cos(phase*vec3f(1.,1.17,1.38)+vec3f(0.,2.,4.));
                let strength = select(.11+.64*mask+.25*sq(1.-nv),.06+.32*mask+.14*sq(1.-nv),stand);
                extra = spectral*strength*select(.34+nh*.32,.28+nh*.24,stand);
                metallic = select(.16+.58*mask,.04+.30*mask,stand);
                rough = .21;
                coat_weight = .75;
            }
        }
        if stand && out_alpha<.02 { discard; }
    } else if s.material==1u {
        let axis = u.rotation*vec3f(0,1,0);
        let brush = hash(vec2f(floor(s.model.y*1300.),floor(s.model.x*6.)))-.5;
        N = normalize(N+axis*brush*.11);
        base = select(vec3f(.66,.69,.74)*(1.+.12*brush),vec3f(.012,.022,.034),stand);
        metallic = .94;
        rough = .24+.09*brush;
        let R = reflect(-V,N);
        for (var i = -2; i<=2; i++) {
            extra += .066*base*environment(normalize(R+axis*(f32(i)*.09)),rough);
        }
        if s.model.z<0. && !stand {
            let ao = exp(-180.*sq(s.model.y-.04)-4.*pow(abs(s.model.x),8.));
            base *= 1.-.55*ao;
        }
    } else {
        let sheet = s.model.z*2450.+.34*grain;
        let band = sin(sheet)*(.3+.7/(1.+sheet_width));
        base = vec3f(.91,.815,.65)*(.88+.17*band+.065*grain);
        N = normalize(N+u.rotation*vec3f(0,0,.12*band));
        rough = .83;
    }
    let nl = saturate(dot(N,L));
    let L2 = normalize(vec3f(.56,.48,.92));
    let nl2 = saturate(dot(N,L2));
    let nv = max(.001,dot(N,V));
    let nh = saturate(dot(N,H));
    let f0 = mix(vec3f(.04),base,metallic);
    let F = fresnel(f0,dot(V,H));
    let R = reflect(-V,N);
    let light_term = select(.27+.58*nl+.08*N.y,.34+.46*nl+.28*nl2+.06*max(0.,N.y),stand);
    let diffuse = (1.-F)*(1.-metallic)*base*light_term;
    var spec = environment(R,rough)*fresnel(f0,nv)*(.97-.72*rough);
    spec += F*ggx(nh,nv,nl,rough)*nl*.36;
    if stand {
        spec *= mix(.14,.68,metallic);
    }
    var coat = environment(R,coat_roughness)*fresnel(vec3f(.04),nv);
    coat += vec3f(.014*ggx(nh,nv,nl,coat_roughness)*nl);
    return vec4f(film(diffuse+spec+coat_weight*coat*select(1.,.04,stand)+extra),out_alpha);
}
