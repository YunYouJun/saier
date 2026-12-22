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
    if s.material==4u {
        let nv = saturate(dot(N,V));
        let F = fresnel(vec3f(sq(.49/2.49)),nv).r;
        let edge = 1.-pow(nv,.4);
        let reflection = environment(reflect(-V,N),.05);
        let tint = exp(-vec3f(1.82,.32,.16)*(.09+edge*1.8));
        let alpha = min(.96,.027+F*.82+.48*edge+.014*reflection.g);
        return vec4f(film(tint*.59+reflection*(F+.028)/alpha),alpha);
    }
    if s.material==0u || s.material==5u {
        if stand && art.a<.42 { discard; }
        if s.material==5u {
            base = vec3f(.93,.93,.91);
            rough = .64;
        } else if u.finish==0u {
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
            let strength = .11+.64*mask+.25*sq(1.-nv);
            extra = spectral*strength*(.34+nh*.32);
            metallic = .16+.58*mask;
            rough = .21;
            coat_weight = .75;
        }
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
    let nv = max(.001,dot(N,V));
    let nh = saturate(dot(N,H));
    let f0 = mix(vec3f(.04),base,metallic);
    let F = fresnel(f0,dot(V,H));
    let R = reflect(-V,N);
    let diffuse = (1.-F)*(1.-metallic)*base*(.27+.58*nl+.08*N.y);
    var spec = environment(R,rough)*fresnel(f0,nv)*(.97-.72*rough);
    spec += F*ggx(nh,nv,nl,rough)*nl*.36;
    var coat = environment(R,coat_roughness)*fresnel(vec3f(.04),nv);
    coat += vec3f(.014*ggx(nh,nv,nl,coat_roughness)*nl);
    return vec4f(film(diffuse+spec+coat_weight*coat*select(1.,.18,stand)+extra),1.);
}
