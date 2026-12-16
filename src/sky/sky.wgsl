// GPU fragment shader for Acrux's animated sky background and blurred frost texture.
//
// Evaluates the exact same three-hue mesh gradient, six drifting glows, three aurora ribbons,
// vignette, and fine grain as the CPU fallback in `mod.rs`, per-pixel on the GPU in one
// fullscreen triangle.

const TAU: f32 = 6.283185307179586;

struct SkyUniforms {
    // rgb = mesh[0], w = 1.0 if dark else 0.0
    mesh0: vec4<f32>,
    mesh1: vec4<f32>,
    mesh2: vec4<f32>,
    ramp: array<vec4<f32>, 4>,
    // x = nebula, y = detail, z = clock, w = busy
    params: vec4<f32>,
    // x = rect_w, y = rect_h, z = target_is_srgb (1.0 or 0.0), w = 0.0
    size: vec4<f32>,
    // xy = normalized centre (gx, gy), z = 1.0 / radius_px, w = strength
    glow_pos: array<vec4<f32>, 6>,
    // rgb = glow colour
    glow_col: array<vec4<f32>, 6>,
    // xyz = ribbon_alpha(0..3)
    ribbon_alpha: vec4<f32>,
}

@group(0) @binding(0)
var<uniform> u: SkyUniforms;

@group(1) @binding(0)
var sky_cache_tex: texture_2d<f32>;
@group(1) @binding(1)
var sky_cache_sampler: sampler;

struct VsOut {
    @builtin(position) pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VsOut {
    // Fullscreen triangle covering NDC [-1, 1]^2 with uv (0, 0) at top-left, (1, 1) at bottom-right.
    var pos = array<vec2<f32>, 3>(
        vec2<f32>(-1.0,  1.0),
        vec2<f32>( 3.0,  1.0),
        vec2<f32>(-1.0, -3.0),
    );
    var uv = array<vec2<f32>, 3>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(2.0, 0.0),
        vec2<f32>(0.0, 2.0),
    );
    var out: VsOut;
    out.pos = vec4<f32>(pos[idx], 0.0, 1.0);
    out.uv = uv[idx];
    return out;
}

// Smoothstep that also accepts e0 > e1 (matching Rust's `sky::smooth`).
fn smooth_f(e0: f32, e1: f32, x: f32) -> f32 {
    let t = clamp((x - e0) / (e1 - e0), 0.0, 1.0);
    return t * t * (3.0 - 2.0 * t);
}

// Symmetric piecewise-linear squared ribbon profile matching `sky::PROFILE`.
fn ribbon_profile(off: f32) -> f32 {
    let a = abs(off);
    if a >= 1.0 {
        return 0.0;
    }
    if a <= 0.3 {
        return mix(1.0, 0.64, a / 0.3);
    }
    if a <= 0.65 {
        return mix(0.64, 0.1225, (a - 0.3) / 0.35);
    }
    return mix(0.1225, 0.0, (a - 0.65) / 0.35);
}

fn apply_ribbon(
    c: vec3<f32>,
    is_dark: bool,
    uv: vec2<f32>,
    clock: f32,
    idx: f32,
    y0: f32,
    slope: f32,
    amp: f32,
    waves: f32,
    speed: f32,
    half_th: f32,
    alpha_end: f32,
    ramp_col: vec3<f32>,
) -> vec3<f32> {
    let ph = idx * 2.1 + clock * speed;
    let y = y0 + slope * (uv.x - 0.5)
        + amp * sin(uv.x * waves * TAU + ph)
        + 0.02 * sin(uv.x * 7.0 + ph * 1.7);
    let th = half_th * (0.75 + 0.25 * sin(uv.x * 4.0 + idx * 1.7 + clock * 0.1));
    let off = (uv.y - y) / th;
    if abs(off) >= 1.0 {
        return c;
    }
    let a = alpha_end * ribbon_profile(off);
    if is_dark {
        return c + ramp_col * a;
    }
    return mix(c, ramp_col, a * 0.9);
}

fn hash_u32(n: u32) -> f32 {
    var x = n * 0x9E3779B1u;
    x = x ^ (x >> 15u);
    x = x * 0x85EBCA6Bu;
    x = x ^ (x >> 13u);
    x = x * 0xC2B2AE35u;
    x = x ^ (x >> 16u);
    return f32(x >> 8u) / 16777216.0;
}

fn srgb_channel_to_linear(v: f32) -> f32 {
    if v <= 0.04045 {
        return v / 12.92;
    }
    return pow((v + 0.055) / 1.055, 2.4);
}

fn srgb_to_linear(rgb: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        srgb_channel_to_linear(rgb.x),
        srgb_channel_to_linear(rgb.y),
        srgb_channel_to_linear(rgb.z),
    );
}

fn soft_sky(uv: vec2<f32>) -> vec3<f32> {
    let is_dark = u.mesh0.w > 0.5;
    let t = smooth_f(0.0, 1.0, clamp(uv.x + 0.18 * (uv.y - 0.5), 0.0, 1.0));
    var c = select(
        mix(u.mesh1.rgb, u.mesh2.rgb, t * 2.0 - 1.0),
        mix(u.mesh0.rgb, u.mesh1.rgb, t * 2.0),
        t < 0.5,
    );

    for (var i = 0u; i < 6u; i = i + 1u) {
        let g = u.glow_pos[i];
        if g.w <= 0.0 {
            continue;
        }
        let delta = vec2<f32>((uv.x - g.x) * u.size.x, (uv.y - g.y) * u.size.y) * g.z;
        let d2 = dot(delta, delta);
        if d2 >= 1.0 {
            continue;
        }
        let k0 = 1.0 - sqrt(d2);
        let k = k0 * k0 * (3.0 - 2.0 * k0) * g.w;
        let col = u.glow_col[i].rgb;
        if is_dark {
            c = c + col * k;
        } else {
            c = mix(c, col, min(k * 1.3, 0.85));
        }
    }
    c = clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));

    if u.params.x > 0.0 {
        let end_fade = smooth_f(0.0, 0.08, uv.x) * smooth_f(1.0, 0.92, uv.x);
        c = apply_ribbon(c, is_dark, uv, u.params.z, 0.0, 0.30, -0.22, 0.07, 1.3,  0.16, 0.085, u.ribbon_alpha.x * end_fade, u.ramp[1].rgb);
        c = apply_ribbon(c, is_dark, uv, u.params.z, 1.0, 0.58,  0.18, 0.06, 1.9, -0.12, 0.070, u.ribbon_alpha.y * end_fade, u.ramp[3].rgb);
        c = apply_ribbon(c, is_dark, uv, u.params.z, 2.0, 0.82, -0.10, 0.05, 1.1,  0.10, 0.100, u.ribbon_alpha.z * end_fade, u.ramp[2].rgb);
    }

    if is_dark {
        let d = length(vec2<f32>(uv.x * 2.0 - 1.0, uv.y * 2.0 - 1.0)) / 1.414;
        let s = smooth_f(0.45, 1.0, d);
        let va = 0.55 * u.params.y * select(0.0, pow(s, 1.3), s > 0.0);
        c = mix(clamp(c, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(0.0, 0.0, 0.02), va);
    }

    return clamp(c, vec3<f32>(0.0), vec3<f32>(1.0));
}

@fragment
fn fs_frost(in: VsOut) -> @location(0) vec4<f32> {
    return vec4<f32>(soft_sky(in.uv), 1.0);
}

@fragment
fn fs_sky(in: VsOut) -> @location(0) vec4<f32> {
    var c = textureSample(sky_cache_tex, sky_cache_sampler, in.uv).rgb;
    if u.params.y > 0.0 {
        let gx = u32(floor(in.uv.x * u.size.x)) & 127u;
        let gy = u32(floor(in.uv.y * u.size.y)) & 127u;
        let ga = (floor(hash_u32(gy * 128u + gx + 99u) * 20.0) / 255.0) * u.params.y;
        let grain_col = select(
            vec3<f32>(40.0 / 255.0, 40.0 / 255.0, 70.0 / 255.0),
            vec3<f32>(1.0),
            u.mesh0.w > 0.5,
        );
        c = mix(c, grain_col, ga);
    }
    if u.size.z > 0.5 {
        c = srgb_to_linear(c);
    }
    return vec4<f32>(c, 1.0);
}
