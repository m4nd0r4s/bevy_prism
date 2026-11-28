// bevy_prism::noise — biblioteca v1 (docs/phase-3-design.md §5.2). Ruído procedural
// determinístico, sem textura: o hash das células é o pcg2d/pcg3d do bevy_prism::random sobre
// as coordenadas inteiras da célula (igual na CPU: prism_shader/tests/lib_noise.rs).
//
// Faixas: value/perlin/simplex em ~[-1, 1]; worley -> (F1, F2) >= 0 (distância às duas
// sementes mais próximas, células unitárias); fbm em ~[-1, 1] (normalizado pela soma das
// amplitudes); ridged em [0, 1]. Tudo f32; sem bool em structs.
// Fora do v1: perlin4/simplex4 (ver docs/phase-3-design.md, "Desvios (Leva 2–3)").

import bevy_prism::random::{pcg2d, pcg3d, u32_to_unit};

// ---- hash das células ----

fn cell_hash2(c: vec2<i32>) -> vec2<u32> {
    return pcg2d(bitcast<vec2<u32>>(c));
}

fn cell_hash3(c: vec3<i32>) -> vec3<u32> {
    return pcg3d(bitcast<vec3<u32>>(c));
}

// Gradiente unitário de uma célula 2D (8 direções).
fn cell_grad2(c: vec2<i32>) -> vec2<f32> {
    var dirs = array<vec2<f32>, 8>(
        vec2<f32>(1.0, 0.0), vec2<f32>(-1.0, 0.0), vec2<f32>(0.0, 1.0), vec2<f32>(0.0, -1.0),
        vec2<f32>(0.70710678, 0.70710678), vec2<f32>(-0.70710678, 0.70710678),
        vec2<f32>(0.70710678, -0.70710678), vec2<f32>(-0.70710678, -0.70710678),
    );
    return dirs[cell_hash2(c).x & 7u];
}

// Gradiente de uma célula 3D (as 12 arestas do cubo + 4 repetidas, Perlin 2002).
fn cell_grad3(c: vec3<i32>) -> vec3<f32> {
    var dirs = array<vec3<f32>, 16>(
        vec3<f32>(1.0, 1.0, 0.0), vec3<f32>(-1.0, 1.0, 0.0), vec3<f32>(1.0, -1.0, 0.0), vec3<f32>(-1.0, -1.0, 0.0),
        vec3<f32>(1.0, 0.0, 1.0), vec3<f32>(-1.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, -1.0), vec3<f32>(-1.0, 0.0, -1.0),
        vec3<f32>(0.0, 1.0, 1.0), vec3<f32>(0.0, -1.0, 1.0), vec3<f32>(0.0, 1.0, -1.0), vec3<f32>(0.0, -1.0, -1.0),
        vec3<f32>(1.0, 1.0, 0.0), vec3<f32>(0.0, -1.0, 1.0), vec3<f32>(-1.0, 1.0, 0.0), vec3<f32>(0.0, -1.0, -1.0),
    );
    return dirs[cell_hash3(c).x & 15u];
}

fn fade2(t: vec2<f32>) -> vec2<f32> {
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

fn fade3(t: vec3<f32>) -> vec3<f32> {
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

// ---- value ----

fn value2(p: vec2<f32>) -> f32 {
    let i = vec2<i32>(floor(p));
    let u = fade2(p - floor(p));
    let a = u32_to_unit(cell_hash2(i).x);
    let b = u32_to_unit(cell_hash2(i + vec2<i32>(1, 0)).x);
    let c = u32_to_unit(cell_hash2(i + vec2<i32>(0, 1)).x);
    let d = u32_to_unit(cell_hash2(i + vec2<i32>(1, 1)).x);
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y) * 2.0 - 1.0;
}

fn value3(p: vec3<f32>) -> f32 {
    let i = vec3<i32>(floor(p));
    let u = fade3(p - floor(p));
    let a = u32_to_unit(cell_hash3(i).x);
    let b = u32_to_unit(cell_hash3(i + vec3<i32>(1, 0, 0)).x);
    let c = u32_to_unit(cell_hash3(i + vec3<i32>(0, 1, 0)).x);
    let d = u32_to_unit(cell_hash3(i + vec3<i32>(1, 1, 0)).x);
    let e = u32_to_unit(cell_hash3(i + vec3<i32>(0, 0, 1)).x);
    let f = u32_to_unit(cell_hash3(i + vec3<i32>(1, 0, 1)).x);
    let g = u32_to_unit(cell_hash3(i + vec3<i32>(0, 1, 1)).x);
    let h = u32_to_unit(cell_hash3(i + vec3<i32>(1, 1, 1)).x);
    let z0 = mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
    let z1 = mix(mix(e, f, u.x), mix(g, h, u.x), u.y);
    return mix(z0, z1, u.z) * 2.0 - 1.0;
}

// ---- perlin (gradiente, interpolação quíntica) ----

fn perlin2(p: vec2<f32>) -> f32 {
    let i = vec2<i32>(floor(p));
    let f = p - floor(p);
    let u = fade2(f);
    let a = dot(cell_grad2(i), f);
    let b = dot(cell_grad2(i + vec2<i32>(1, 0)), f - vec2<f32>(1.0, 0.0));
    let c = dot(cell_grad2(i + vec2<i32>(0, 1)), f - vec2<f32>(0.0, 1.0));
    let d = dot(cell_grad2(i + vec2<i32>(1, 1)), f - vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y) * 1.41421356;
}

fn perlin3(p: vec3<f32>) -> f32 {
    let i = vec3<i32>(floor(p));
    let f = p - floor(p);
    let u = fade3(f);
    let a = dot(cell_grad3(i), f);
    let b = dot(cell_grad3(i + vec3<i32>(1, 0, 0)), f - vec3<f32>(1.0, 0.0, 0.0));
    let c = dot(cell_grad3(i + vec3<i32>(0, 1, 0)), f - vec3<f32>(0.0, 1.0, 0.0));
    let d = dot(cell_grad3(i + vec3<i32>(1, 1, 0)), f - vec3<f32>(1.0, 1.0, 0.0));
    let e = dot(cell_grad3(i + vec3<i32>(0, 0, 1)), f - vec3<f32>(0.0, 0.0, 1.0));
    let g = dot(cell_grad3(i + vec3<i32>(1, 0, 1)), f - vec3<f32>(1.0, 0.0, 1.0));
    let h = dot(cell_grad3(i + vec3<i32>(0, 1, 1)), f - vec3<f32>(0.0, 1.0, 1.0));
    let k = dot(cell_grad3(i + vec3<i32>(1, 1, 1)), f - vec3<f32>(1.0, 1.0, 1.0));
    let z0 = mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
    let z1 = mix(mix(e, g, u.x), mix(h, k, u.x), u.y);
    return mix(z0, z1, u.z);
}

// ---- simplex (Perlin 2001 / Gustavson 2005) ----

fn simplex2(p: vec2<f32>) -> f32 {
    let F2 = 0.36602540;   // (sqrt(3) - 1) / 2
    let G2 = 0.21132487;   // (3 - sqrt(3)) / 6
    let s = (p.x + p.y) * F2;
    let i = floor(p + vec2<f32>(s));
    let t = (i.x + i.y) * G2;
    let x0 = p - (i - vec2<f32>(t));
    let o = select(vec2<f32>(0.0, 1.0), vec2<f32>(1.0, 0.0), x0.x > x0.y);
    let x1 = x0 - o + vec2<f32>(G2);
    let x2 = x0 - vec2<f32>(1.0) + vec2<f32>(2.0 * G2);
    let ii = vec2<i32>(i);
    var n = 0.0;
    let t0 = 0.5 - dot(x0, x0);
    if t0 > 0.0 {
        n += t0 * t0 * t0 * t0 * dot(cell_grad2(ii), x0);
    }
    let t1 = 0.5 - dot(x1, x1);
    if t1 > 0.0 {
        n += t1 * t1 * t1 * t1 * dot(cell_grad2(ii + vec2<i32>(o)), x1);
    }
    let t2 = 0.5 - dot(x2, x2);
    if t2 > 0.0 {
        n += t2 * t2 * t2 * t2 * dot(cell_grad2(ii + vec2<i32>(1, 1)), x2);
    }
    return 99.0 * n;
}

fn simplex3(p: vec3<f32>) -> f32 {
    let F3 = 0.33333333;
    let G3 = 0.16666667;
    let s = (p.x + p.y + p.z) * F3;
    let i = floor(p + vec3<f32>(s));
    let t = (i.x + i.y + i.z) * G3;
    let x0 = p - (i - vec3<f32>(t));
    // Ordem dos eixos (qual simplex do cubo).
    let ge = step(x0.yzx, x0.xyz);      // x>=y, y>=z, z>=x
    let lt = vec3<f32>(1.0) - ge.zxy;   // x<z, y<x, z<y
    let o1 = min(ge, lt);
    let o2 = max(ge, lt);
    let x1 = x0 - o1 + vec3<f32>(G3);
    let x2 = x0 - o2 + vec3<f32>(2.0 * G3);
    let x3 = x0 - vec3<f32>(1.0) + vec3<f32>(3.0 * G3);
    let ii = vec3<i32>(i);
    var n = 0.0;
    let t0 = 0.6 - dot(x0, x0);
    if t0 > 0.0 {
        n += t0 * t0 * t0 * t0 * dot(cell_grad3(ii), x0);
    }
    let t1 = 0.6 - dot(x1, x1);
    if t1 > 0.0 {
        n += t1 * t1 * t1 * t1 * dot(cell_grad3(ii + vec3<i32>(o1)), x1);
    }
    let t2 = 0.6 - dot(x2, x2);
    if t2 > 0.0 {
        n += t2 * t2 * t2 * t2 * dot(cell_grad3(ii + vec3<i32>(o2)), x2);
    }
    let t3 = 0.6 - dot(x3, x3);
    if t3 > 0.0 {
        n += t3 * t3 * t3 * t3 * dot(cell_grad3(ii + vec3<i32>(1, 1, 1)), x3);
    }
    return 32.0 * n;
}

// ---- worley / voronoi: (F1, F2) ----

fn worley2(p: vec2<f32>) -> vec2<f32> {
    let i = vec2<i32>(floor(p));
    var f1 = 1e9;
    var f2 = 1e9;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let c = i + vec2<i32>(x, y);
            let h = cell_hash2(c);
            let seed = vec2<f32>(c) + vec2<f32>(u32_to_unit(h.x), u32_to_unit(h.y));
            let d = length(p - seed);
            if d < f1 {
                f2 = f1;
                f1 = d;
            } else if d < f2 {
                f2 = d;
            }
        }
    }
    return vec2<f32>(f1, f2);
}

fn worley3(p: vec3<f32>) -> vec2<f32> {
    let i = vec3<i32>(floor(p));
    var f1 = 1e9;
    var f2 = 1e9;
    for (var z = -1; z <= 1; z++) {
        for (var y = -1; y <= 1; y++) {
            for (var x = -1; x <= 1; x++) {
                let c = i + vec3<i32>(x, y, z);
                let h = cell_hash3(c);
                let seed = vec3<f32>(c) + vec3<f32>(u32_to_unit(h.x), u32_to_unit(h.y), u32_to_unit(h.z));
                let d = length(p - seed);
                if d < f1 {
                    f2 = f1;
                    f1 = d;
                } else if d < f2 {
                    f2 = d;
                }
            }
        }
    }
    return vec2<f32>(f1, f2);
}

// ---- fractais (sobre o perlin) ----

fn fbm2(p: vec2<f32>, octaves: i32, lacunarity: f32, gain: f32) -> f32 {
    var sum = 0.0;
    var norm = 0.0;
    var amp = 1.0;
    var q = p;
    for (var o = 0; o < octaves; o++) {
        sum += amp * perlin2(q);
        norm += amp;
        amp *= gain;
        q *= lacunarity;
    }
    return sum / max(norm, 1e-6);
}

fn fbm3(p: vec3<f32>, octaves: i32, lacunarity: f32, gain: f32) -> f32 {
    var sum = 0.0;
    var norm = 0.0;
    var amp = 1.0;
    var q = p;
    for (var o = 0; o < octaves; o++) {
        sum += amp * perlin3(q);
        norm += amp;
        amp *= gain;
        q *= lacunarity;
    }
    return sum / max(norm, 1e-6);
}

// Ridged multifractal simples: soma de (1 - |perlin|)^2, em [0, 1].
fn ridged2(p: vec2<f32>, octaves: i32, lacunarity: f32, gain: f32) -> f32 {
    var sum = 0.0;
    var norm = 0.0;
    var amp = 1.0;
    var q = p;
    for (var o = 0; o < octaves; o++) {
        let r = 1.0 - abs(perlin2(q));
        sum += amp * r * r;
        norm += amp;
        amp *= gain;
        q *= lacunarity;
    }
    return sum / max(norm, 1e-6);
}

fn ridged3(p: vec3<f32>, octaves: i32, lacunarity: f32, gain: f32) -> f32 {
    var sum = 0.0;
    var norm = 0.0;
    var amp = 1.0;
    var q = p;
    for (var o = 0; o < octaves; o++) {
        let r = 1.0 - abs(perlin3(q));
        sum += amp * r * r;
        norm += amp;
        amp *= gain;
        q *= lacunarity;
    }
    return sum / max(norm, 1e-6);
}

// ---- campos derivados (diferenças centrais, eps = 0.05: o campo é suave na escala da célula) ----

const CURL_EPS: f32 = 0.05;

// Rotacional de um potencial escalar (perlin2): campo 2D sem divergência.
fn curl2(p: vec2<f32>) -> vec2<f32> {
    let e = CURL_EPS;
    let dx = perlin2(p + vec2<f32>(e, 0.0)) - perlin2(p - vec2<f32>(e, 0.0));
    let dy = perlin2(p + vec2<f32>(0.0, e)) - perlin2(p - vec2<f32>(0.0, e));
    return vec2<f32>(dy, -dx) / (2.0 * e);
}

// Rotacional de um potencial vetorial (três perlin3 deslocados): campo 3D sem divergência.
fn curl_potential(p: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        perlin3(p),
        perlin3(p + vec3<f32>(5.31, -3.77, 2.93)),
        perlin3(p + vec3<f32>(-4.19, 1.37, 6.53)),
    );
}

fn curl3(p: vec3<f32>) -> vec3<f32> {
    let e = CURL_EPS;
    let px = curl_potential(p + vec3<f32>(e, 0.0, 0.0)) - curl_potential(p - vec3<f32>(e, 0.0, 0.0));
    let py = curl_potential(p + vec3<f32>(0.0, e, 0.0)) - curl_potential(p - vec3<f32>(0.0, e, 0.0));
    let pz = curl_potential(p + vec3<f32>(0.0, 0.0, e)) - curl_potential(p - vec3<f32>(0.0, 0.0, e));
    return vec3<f32>(py.z - pz.y, pz.x - px.z, px.y - py.x) / (2.0 * e);
}

// Deforma o domínio com dois perlin2 deslocados.
fn domain_warp2(p: vec2<f32>, amount: f32) -> vec2<f32> {
    let w = vec2<f32>(perlin2(p + vec2<f32>(17.13, -3.71)), perlin2(p + vec2<f32>(-8.29, 41.57)));
    return p + amount * w;
}
