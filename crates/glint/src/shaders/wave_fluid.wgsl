const WAVE_REF_ASPECT: f32 = 752.0 / 700.0;

fn asym_ridge(val: f32, grad_len: f32, w_core: f32, w_in: f32, w_out: f32) -> vec2<f32> {
    let sd = val / max(grad_len, 0.30);
    let dc = sd / max(w_core, 1e-4);
    let core = 1.0 / (1.0 + dc * dc);
    let wb = select(w_out, w_in, sd < 0.0);
    let db = sd / max(wb, 1e-4);
    let bloom = 1.0 / (1.0 + db * db);
    return vec2<f32>(core, bloom);
}

fn wave_warp(p: vec2<f32>, wrp: vec3<f32>) -> vec2<f32> {
    let s = inverseSqrt(1.0 + 0.80 * dot(p, p));
    let w = vec2<f32>(
        0.13 * sin(p.y * 2.05 + wrp.x) + 0.08 * cos((p.x + p.y) * 1.85 - wrp.y),
        0.13 * cos(p.x * 1.95 - wrp.y) + 0.08 * sin((p.x - p.y) * 1.90 + wrp.z),
    );
    return p + w * s;
}

fn petal_field(
    p: vec2<f32>,
    rot_cs: vec2<f32>,
    r_base: f32,
    amps: vec4<f32>,
    bias: vec2<f32>,
    wrp: vec3<f32>,
) -> f32 {
    let w = wave_warp(p, wrp);
    let r = vec2<f32>(
        rot_cs.x * w.x - rot_cs.y * w.y + bias.x,
        rot_cs.y * w.x + rot_cs.x * w.y + bias.y,
    );
    let rl = sqrt(dot(r, r) + 0.11);
    let u = r / rl;
    let d2 = vec2<f32>(u.x * u.x - u.y * u.y, 2.0 * u.x * u.y);
    let d3 = vec2<f32>(d2.x * u.x - d2.y * u.y, d2.x * u.y + d2.y * u.x);
    let d4 = vec2<f32>(d2.x * d2.x - d2.y * d2.y, 2.0 * d2.x * d2.y);
    let d5 = vec2<f32>(d2.x * d3.x - d2.y * d3.y, d2.x * d3.y + d2.y * d3.x);
    let lobe = amps.x * d2.x + amps.y * d3.y + amps.z * d4.x + amps.w * d5.y;
    return sqrt(dot(r, r) + 0.035) - (r_base + lobe);
}

fn wave_outer_f(p: vec2<f32>, r0: vec2<f32>, m: vec3<f32>, wrp: vec3<f32>) -> f32 {
    return petal_field(
        p,
        r0,
        0.76 + 0.04 * m.x,
        vec4<f32>(0.04 + 0.025 * m.y, 0.095 + 0.035 * m.z, 0.10 + 0.03 * m.x, 0.035 + 0.02 * m.y),
        vec2<f32>(0.025 * m.z, 0.025 * m.x),
        wrp,
    );
}

fn wave_mid_f(p: vec2<f32>, r1: vec2<f32>, m: vec3<f32>, wrp: vec3<f32>) -> f32 {
    return petal_field(
        p,
        r1,
        0.56 + 0.04 * m.y,
        vec4<f32>(0.055 + 0.03 * m.x, 0.105 + 0.03 * m.y, 0.085 + 0.03 * m.z, -0.025 - 0.02 * m.x),
        vec2<f32>(-0.04 * m.x, 0.04 * m.z),
        wrp,
    );
}

fn wave_inner_f(p: vec2<f32>, r2: vec2<f32>, m: vec3<f32>, wrp: vec3<f32>) -> f32 {
    return petal_field(
        p,
        r2,
        0.36 + 0.04 * m.z,
        vec4<f32>(0.065 + 0.03 * m.z, 0.085 + 0.03 * m.x, 0.055 + 0.025 * m.y, 0.015 * m.z),
        vec2<f32>(0.08 * m.y, -0.07 * m.x),
        wrp,
    );
}

fn wave_material(uv: vec2<f32>, p0: vec4<f32>, p1: vec4<f32>, p2: vec4<f32>, ink_v: vec4<f32>) -> vec2<f32> {
    let r0 = p0.xy;
    let r1 = p0.zw;
    let r2_cs = p1.xy;
    let wrp = vec3<f32>(p1.z, p1.w, p2.x);
    let m = p2.yzw;
    let l1 = ink_v.xy;
    let lz = ink_v.z;
    let energy = clamp(ink_v.w, 0.0, 1.0);

    let zoom = 2.48 - 0.08 * energy;
    let p = (uv - vec2<f32>(0.50, 0.48)) * zoom;
    let rad2 = dot(p, p);
    let rad = sqrt(rad2 + 1e-6);
    let dir = p / max(rad, 0.04);
    let ang = atan2(p.y, p.x);

    let eps = 0.008;
    let d1 = wave_outer_f(p, r0, m, wrp);
    let g1_v = vec2<f32>(
        (wave_outer_f(p + vec2<f32>(eps, 0.0), r0, m, wrp) - d1) / eps,
        (wave_outer_f(p + vec2<f32>(0.0, eps), r0, m, wrp) - d1) / eps,
    );
    let g1 = sqrt(dot(g1_v, g1_v) + 1e-6);
    let n1 = g1_v / g1;

    let d2 = wave_mid_f(p, r1, m, wrp);
    let g2_v = vec2<f32>(
        (wave_mid_f(p + vec2<f32>(eps, 0.0), r1, m, wrp) - d2) / eps,
        (wave_mid_f(p + vec2<f32>(0.0, eps), r1, m, wrp) - d2) / eps,
    );
    let g2 = sqrt(dot(g2_v, g2_v) + 1e-6);
    let n2 = g2_v / g2;

    let d3 = wave_inner_f(p, r2_cs, m, wrp);
    let g3_v = vec2<f32>(
        (wave_inner_f(p + vec2<f32>(eps, 0.0), r2_cs, m, wrp) - d3) / eps,
        (wave_inner_f(p + vec2<f32>(0.0, eps), r2_cs, m, wrp) - d3) / eps,
    );
    let g3 = sqrt(dot(g3_v, g3_v) + 1e-6);
    let n3 = g3_v / g3;

    let outer_soft = smoothstep(0.46, -0.18, d1);
    let outer_core = smoothstep(0.18, -0.32, d1);
    let mid_body = smoothstep(0.26, -0.26, d2);
    let inner_body = smoothstep(0.20, -0.24, d3);
    let core_halo = exp(-rad2 * 1.48);

    let l2 = vec2<f32>(-0.5 * l1.x - 0.8660254 * l1.y, 0.8660254 * l1.x - 0.5 * l1.y);
    let l3 = vec2<f32>(-0.5 * l1.x + 0.8660254 * l1.y, -0.8660254 * l1.x - 0.5 * l1.y);

    let vis1 = smoothstep(-0.18, 0.60, dot(n1, l1) + 0.42 * sin(p.x * 2.1 - p.y * 1.7 + wrp.x));
    let vis2 = smoothstep(-0.16, 0.58, dot(n2, l2) + 0.42 * cos(p.x * 2.0 + p.y * 1.9 - wrp.y));
    let vis3 = smoothstep(-0.16, 0.56, dot(n3, l3) + 0.28 * lz + 0.36 * sin(p.y * 2.2 - p.x * 1.6 + wrp.z));

    let rb1 = asym_ridge(d1, g1, 0.020, 0.160, 0.046);
    let rb2 = asym_ridge(d2, g2, 0.019, 0.150, 0.042);
    let rb3 = asym_ridge(d3, g3, 0.018, 0.135, 0.040);

    let ray_src = 0.52 * cos(ang * 4.0 + wrp.x)
        + 0.38 * cos(ang * 7.0 - wrp.y)
        + 0.28 * sin(ang * 11.0 + wrp.z);
    let shaft_sharp = pow(clamp(ray_src * 0.66 + 0.38, 0.0, 1.0), 4.6);
    let shaft_wide = pow(clamp(ray_src * 0.54 + 0.46, 0.0, 1.0), 2.2);

    let lobe_rad = 0.76 + 0.10 * sin(ang * 3.0 + wrp.x) + 0.08 * cos(ang * 4.0 - wrp.y);
    let ray_env = smoothstep(0.20, 0.66, rad) * (1.0 - smoothstep(lobe_rad - 0.10, lobe_rad + 0.58 * shaft_wide + 0.24, rad));
    let ray_side = 0.38 + 0.62 * smoothstep(0.50, -0.75, dir.x);
    let rays = (shaft_sharp * 0.80 + shaft_wide * 0.22) * ray_env * ray_side * (0.34 + 0.66 * outer_soft);

    let lobe_mass = 1.0 - (1.0 - outer_soft * 0.70) * (1.0 - outer_core * 0.86) * (1.0 - mid_body * 0.68) * (1.0 - inner_body * 0.48);
    let body = clamp(max(lobe_mass, core_halo * 0.85) + rays * 0.44, 0.0, 1.0);
    let wash_bg = 0.010 + 0.78 * smoothstep(-0.02, 1.04, uv.x);
    let density = clamp(wash_bg + (1.0 - wash_bg) * body, 0.0, 1.0);

    let inner_glow = (0.34 * outer_core + 0.26 * mid_body + 0.20 * inner_body + 0.32 * core_halo) * (0.55 + 0.45 * outer_soft);
    let inner_mask = smoothstep(0.32, -0.22, d1);
    let creases = rb1.x * vis1 * 0.58 * outer_soft
        + rb2.x * vis2 * 0.76 * (0.20 + 0.80 * inner_mask)
        + rb3.x * vis3 * 0.74 * inner_mask;
    let blooms = rb1.y * vis1 * 0.19 * outer_soft
        + rb2.y * vis2 * 0.21 * (0.25 + 0.75 * inner_mask)
        + rb3.y * vis3 * 0.20 * inner_mask;

    let sheen_raw = (creases + blooms + inner_glow * 0.40 + rays * 0.52) * (0.94 + 0.16 * energy);
    let sheen = clamp((1.0 - exp(-sheen_raw * 1.15)) * 0.90, 0.0, max(density, 0.0));
    return vec2<f32>(density, sheen);
}

fn wave_print(print: i32, col: vec3<f32>, p: vec2<f32>, k: f32, size: f32, seed: f32, light: bool) -> vec3<f32> {
    let cell = max(1.0, round(k * clamp(size / k / 150.0, 1.25, 2.2)));
    let lp = p - u.rect.xy;
    if (print == 1) {
        let thr = bayer8(floor(lp / cell));
        return floor(col * 5.0 + vec3<f32>(thr)) * (1.0 / 5.0);
    }
    let tone = clamp(luma(col) * 1.15, 0.0, 1.0);
    let paper = select(col * 0.36, mix(col, vec3<f32>(1.0), 0.72), light);
    let dots = select(min(col * 1.25 + vec3<f32>(0.03), vec3<f32>(1.0)), col * 0.84, light);
    let amount = select(tone, 1.0 - 0.62 * tone, light);
    var m: f32;
    if (print == 2) {
        let pitch = cell * 2.8;
        let gp = sh_rot(lp, 0.52) / pitch;
        let dd = length(fract(gp) - 0.5) * pitch;
        m = clamp(sqrt(amount) * 0.60 * pitch - dd + 0.5, 0.0, 1.0);
    } else {
        let pitch = cell * 2.4;
        let gp = sh_rot(lp, 0.7 + sh_h(seed, 34.0) * 1.2).y / pitch;
        let dd = abs(fract(gp) - 0.5) * pitch;
        m = clamp(amount * 0.52 * pitch - dd + 0.5, 0.0, 1.0);
    }
    return mix(paper, dots, m);
}

fn wave_ui_safe_zone(p: vec2<f32>) -> f32 {
    let sx = 1.0 - smoothstep(0.22, 0.86, abs(p.x));
    let sy = smoothstep(0.02, 0.30, p.y) * (1.0 - smoothstep(0.95, 1.40, p.y));
    return 1.0 - 0.72 * sx * sy;
}

fn wave_rings(
    uv: vec2<f32>,
    p0: vec4<f32>,
    p1: vec4<f32>,
    p2: vec4<f32>,
    ink_v: vec4<f32>,
    audio: vec3<f32>,
    loud: f32,
    edge_fade: f32,
    shadow: vec3<f32>,
    wash: vec3<f32>,
    crest: vec3<f32>,
    px_scale: f32,
    light: bool,
) -> vec4<f32> {
    let _p_unused = p0.x + p1.x + p2.x + loud + px_scale;
    let bass = audio.x;
    let kick = audio.y;
    let energy = clamp(ink_v.w, 0.0, 1.0);

    let l_len = max(length(ink_v.xy), 1e-4);
    let l1 = ink_v.xy / l_len;
    let lz = ink_v.z;
    let l2 = vec2<f32>(-0.5 * l1.x - 0.8660254 * l1.y, 0.8660254 * l1.x - 0.5 * l1.y);
    let l3 = vec2<f32>(-0.5 * l1.x + 0.8660254 * l1.y, -0.8660254 * l1.x - 0.5 * l1.y);
    let l4 = vec2<f32>(0.8660254 * l1.x + 0.5 * l1.y, -0.5 * l1.x + 0.8660254 * l1.y);

    let zoom = 2.42 - 0.07 * bass - 0.03 * kick;
    let p = (uv - vec2<f32>(0.50, 0.48)) * zoom;
    let rad2 = dot(p, p);
    let rad = sqrt(rad2 + 1e-6);
    let normal = p / max(rad, 0.04);

    let field_env = 1.0 - smoothstep(0.84, 1.38, rad);
    let ui_safe = wave_ui_safe_zone(p);
    let body_fade = field_env * edge_fade * (0.64 + 0.36 * ui_safe);
    let crest_fade = field_env * edge_fade * ui_safe;

    // 4 concentric full-circle acoustic ripples with progressive depth-of-field softness.
    let r0 = 0.44 + 0.022 * bass + 0.016 * kick;
    let r1 = 0.65 + 0.030 * bass + 0.022 * kick;
    let r2 = 0.88 + 0.038 * bass + 0.028 * kick;
    let r3 = 1.13 + 0.044 * bass + 0.032 * kick;

    let rb0 = asym_ridge(rad - r0, 1.0, 0.014, 0.115, 0.038);
    let rb1 = asym_ridge(rad - r1, 1.0, 0.022, 0.145, 0.056);
    let rb2 = asym_ridge(rad - r2, 1.0, 0.034, 0.180, 0.082);
    let rb3 = asym_ridge(rad - r3, 1.0, 0.050, 0.220, 0.115);

    // Directional specular crescent shading inspired by Classic's asym_ridge lighting.
    let ndl0 = dot(normal, l1);
    let ndl1 = dot(normal, l2);
    let ndl2 = dot(normal, l3);
    let ndl3 = dot(normal, l4);

    let rim0 = smoothstep(-0.34, 0.82, ndl0 + 0.12 * lz);
    let rim1 = smoothstep(-0.38, 0.80, ndl1);
    let rim2 = smoothstep(-0.42, 0.78, ndl2);
    let rim3 = smoothstep(-0.44, 0.76, ndl3);

    let spec0 = pow(clamp(ndl0 * 0.5 + 0.5, 0.0, 1.0), 3.0);
    let spec1 = pow(clamp(ndl1 * 0.5 + 0.5, 0.0, 1.0), 2.6);
    let spec2 = pow(clamp(ndl2 * 0.5 + 0.5, 0.0, 1.0), 2.2);
    let spec3 = pow(clamp(ndl3 * 0.5 + 0.5, 0.0, 1.0), 1.9);

    let core_glow = exp(-rad2 * 1.85) * (0.30 + 0.09 * bass + 0.07 * kick);
    let ring_body = rb0.y * (0.14 + 0.44 * rim0) * 0.72
        + rb1.y * (0.12 + 0.38 * rim1) * 0.58
        + rb2.y * (0.10 + 0.32 * rim2) * 0.44
        + rb3.y * (0.08 + 0.26 * rim3) * 0.30;

    let wash_bg = 0.01 + 0.24 * smoothstep(0.05, 0.95, uv.x);
    let body = clamp(max(core_glow * 0.82, ring_body) + _p_unused * 0.0, 0.0, 1.0);
    let density = clamp((wash_bg + (1.0 - wash_bg) * body) * body_fade, 0.0, 1.0);

    let creases = rb0.x * spec0 * 0.84
        + rb1.x * spec1 * 0.62
        + rb2.x * spec2 * 0.42
        + rb3.x * spec3 * 0.24;
    let blooms = rb0.y * rim0 * 0.24
        + rb1.y * rim1 * 0.19
        + rb2.y * rim2 * 0.14
        + rb3.y * rim3 * 0.09;

    let sheen_raw = (creases + blooms + core_glow * 0.22) * (0.88 + 0.14 * energy + 0.08 * kick);
    let sheen_amt = (1.0 - exp(-sheen_raw * 1.15)) * select(0.76, 0.66, light);
    let sheen = clamp(sheen_amt * crest_fade, 0.0, max(density, 0.0));

    let rgb = clamp(shadow * (1.0 - density) + wash * (density - sheen) + crest * sheen, vec3<f32>(0.0), vec3<f32>(1.0));
    let cov = clamp(smoothstep(0.0, 0.10, density + sheen * 0.80) * 0.96, 0.0, 1.0);
    return vec4<f32>(rgb, cov);
}

fn wave_dither(
    frag_p: vec2<f32>,
    rect_xy: vec2<f32>,
    focal: vec2<f32>,
    ref_size: vec2<f32>,
    zoom_in: f32,
    p0: vec4<f32>,
    p1: vec4<f32>,
    p2: vec4<f32>,
    ink_v: vec4<f32>,
    audio: vec3<f32>,
    edge_fade_raw: f32,
    shadow: vec3<f32>,
    wash: vec3<f32>,
    crest: vec3<f32>,
    k: f32,
    light: bool,
) -> vec4<f32> {
    let bass = audio.x;
    let kick = audio.y;
    let energy = clamp(ink_v.w, 0.0, 1.0);

    // Refined mezzotint print cell scale.
    let cell = max(2.0, round(2.2 * k));
    let cell_idx = floor((frag_p - rect_xy) / cell);
    let cell_p = (cell_idx + 0.5) * cell + rect_xy;
    let thr = bayer8(cell_idx);

    let uv_q = (cell_p - focal) / (ref_size * zoom_in) + vec2<f32>(0.50, 0.48);
    let p_q = (uv_q - vec2<f32>(0.50, 0.48)) * (2.48 - 0.08 * energy);
    let rad_q = length(p_q);

    // Reuse sculpted Classic wave_material silhouette for editorial print dithering.
    let mat = wave_material(uv_q, p0, p1, p2, ink_v);
    let radial_fade = 1.0 - smoothstep(0.76, 1.32, rad_q);
    let fade = edge_fade_raw * radial_fade;
    let ui_safe = wave_ui_safe_zone(p_q);

    let density = clamp(mat.x * fade * (0.72 + 0.28 * ui_safe) * (0.94 + 0.06 * bass), 0.0, 1.0);
    let sheen_cap = 0.24 + 0.76 * ui_safe;
    let sheen = clamp(mat.y * fade * sheen_cap * (0.92 + 0.10 * kick), 0.0, max(density, 0.0));

    // Low-contrast, velvety tonal steps derived from shadow / wash / crest.
    let crest_soft = mix(wash, crest, select(0.62, 0.54, light) * sheen_cap);
    let tone = clamp(density * 0.62 + sheen * 0.58, 0.0, 1.0);

    let c0 = shadow;
    let c1 = mix(shadow, wash, 0.42);
    let c2 = mix(shadow, wash, 0.82);
    let c3 = mix(wash, crest_soft, 0.78);

    let scaled = clamp(tone * 3.0, 0.0, 3.0);
    let base_i = i32(floor(scaled));
    let frac = scaled - floor(scaled);
    let stop = min(base_i + select(0, 1, frac > thr), 3);

    var rgb = c0;
    if (stop == 1) {
        rgb = c1;
    } else if (stop == 2) {
        rgb = c2;
    } else if (stop >= 3) {
        rgb = c3;
    }

    // Let dark background (alpha = 0) breathe cleanly between outer dots with no dark box halo.
    let dot_mask = smoothstep(0.06, 0.48, density + sheen * 0.35);
    let cov = select(0.0, 1.0, dot_mask > thr) * smoothstep(0.02, 0.14, fade) * select(0.90, 0.84, light);
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), cov);
}

@fragment
fn fs_wave_stage(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let p = frag.xy;
    let size = max(u.rect.zw, vec2<f32>(1.0));
    let suv = (p - u.rect.xy) / size;
    let portrait = size.y > size.x;
    if (!portrait && suv.x >= 0.80) {
        discard;
    }

    let appear = clamp(u.p3.w, 0.0, 1.0);
    let clip = rect_clip(p) * appear;
    if (clip <= 0.001) {
        discard;
    }

    let focal = u.rect.xy + u.region.xy * size;
    var edge_fade: f32;
    if (portrait) {
        let dp = (p - focal) / max(vec2<f32>(size.x * 0.56, size.y * 0.38), vec2<f32>(1.0));
        let d2 = dot(dp, dp);
        if (d2 >= 1.12) {
            discard;
        }
        edge_fade = 1.0 - smoothstep(0.30, 1.04, sqrt(d2));
    } else {
        let left_fade = 0.18 + 0.82 * smoothstep(0.0, 0.26, suv.x);
        let right_fade = 1.0 - smoothstep(0.48, 0.80, suv.x);
        edge_fade = left_fade * right_fade;
    }

    let k = max(u.misc.w, 1.0);
    let light = u.view.w > 0.5;
    let ref_h = max(min(size.y, max(size.x * 0.85, 420.0)), 1.0);
    let ref_size = vec2<f32>(ref_h * WAVE_REF_ASPECT, ref_h);
    let zoom = max(u.region.w, 0.35);
    let uv = (p - focal) / (ref_size * zoom) + vec2<f32>(0.50, 0.48);

    let shadow = u.p3.rgb;
    let wash = u.tint.rgb;
    let crest = u.p4.rgb;
    let print_packed = i32(round(u.tint.w));
    let print = print_packed & 7;
    let wave_style = f32(print_packed >> 3);

    if (wave_style >= 0.5 && wave_style < 1.5) {
        let px_scale = 1.0 / max(min(ref_size.x, ref_size.y) * zoom, 1.0);
        let out_r = wave_rings(uv, u.p0, u.p1, u.p2, u.ink, u.misc.xyz, u.region.z, edge_fade, shadow, wash, crest, px_scale, light);
        let alpha = clip * out_r.a;
        if (alpha <= 0.001) {
            discard;
        }
        return out_px(work(out_r.rgb), alpha);
    }

    if (wave_style >= 1.5) {
        let out_d = wave_dither(p, u.rect.xy, focal, ref_size, zoom, u.p0, u.p1, u.p2, u.ink, u.misc.xyz, edge_fade, shadow, wash, crest, k, light);
        let alpha = clip * out_d.a;
        if (alpha <= 0.001) {
            discard;
        }
        return out_px(work(out_d.rgb), alpha);
    }

    let m = wave_material(uv, u.p0, u.p1, u.p2, u.ink) * edge_fade;
    var rgb = shadow * (1.0 - m.x) + wash * (m.x - m.y) + crest * m.y;

    if (print > 0) {
        rgb = wave_print(print, rgb, p, k, min(size.x, size.y), u.p4.w, light);
    } else {
        rgb = clamp(rgb + (ign(p) - 0.5) * (1.0 / 255.0), vec3<f32>(0.0), vec3<f32>(1.0));
    }

    let alpha = clip * smoothstep(0.0, 0.08, m.x + m.y * 0.8);
    if (alpha <= 0.001) {
        discard;
    }
    return out_px(work(rgb), alpha);
}
