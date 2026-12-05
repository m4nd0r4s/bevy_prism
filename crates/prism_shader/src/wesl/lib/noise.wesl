// bevy_prism::noise — library v1 (docs/phase-3-design.md §5.2). Deterministic procedural
// noise, no textures: the cell hash is bevy_prism::random's pcg2d/pcg3d over the cell's
// integer coordinates (same on the CPU: prism_shader/tests/lib_noise.rs).
//
// Ranges: value/perlin/simplex in ~[-1, 1]; worley -> (F1, F2) >= 0 (distance to the two
// nearest seeds, unit cells); fbm in ~[-1, 1] (normalized by the sum of the
// amplitudes); ridged in [0, 1]. All f32; no bool in structs.
// perlin4/simplex4 (prism-0cz.16, for the particle block `curl_noise`): 4D gradient noise, the
// 4th axis is usually time. Same cell-hash scheme with `pcg4d`.

import bevy_prism::random::{pcg2d, pcg3d, pcg4d, u32_to_unit};

// ---- cell hash ----

fn cell_hash2(c: vec2<i32>) -> vec2<u32> {
    return pcg2d(bitcast<vec2<u32>>(c));
}

fn cell_hash3(c: vec3<i32>) -> vec3<u32> {
    return pcg3d(bitcast<vec3<u32>>(c));
}

// Unit gradient of a 2D cell (8 directions).
fn cell_grad2(c: vec2<i32>) -> vec2<f32> {
    var dirs = array<vec2<f32>, 8>(
        vec2<f32>(1.0, 0.0), vec2<f32>(-1.0, 0.0), vec2<f32>(0.0, 1.0), vec2<f32>(0.0, -1.0),
        vec2<f32>(0.70710678, 0.70710678), vec2<f32>(-0.70710678, 0.70710678),
        vec2<f32>(0.70710678, -0.70710678), vec2<f32>(-0.70710678, -0.70710678),
    );
    return dirs[cell_hash2(c).x & 7u];
}

// Gradient of a 3D cell (the 12 cube edges + 4 repeated, Perlin 2002).
fn cell_grad3(c: vec3<i32>) -> vec3<f32> {
    var dirs = array<vec3<f32>, 16>(
        vec3<f32>(1.0, 1.0, 0.0), vec3<f32>(-1.0, 1.0, 0.0), vec3<f32>(1.0, -1.0, 0.0), vec3<f32>(-1.0, -1.0, 0.0),
        vec3<f32>(1.0, 0.0, 1.0), vec3<f32>(-1.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, -1.0), vec3<f32>(-1.0, 0.0, -1.0),
        vec3<f32>(0.0, 1.0, 1.0), vec3<f32>(0.0, -1.0, 1.0), vec3<f32>(0.0, 1.0, -1.0), vec3<f32>(0.0, -1.0, -1.0),
        vec3<f32>(1.0, 1.0, 0.0), vec3<f32>(0.0, -1.0, 1.0), vec3<f32>(-1.0, 1.0, 0.0), vec3<f32>(0.0, -1.0, -1.0),
    );
    return dirs[cell_hash3(c).x & 15u];
}

fn cell_hash4(c: vec4<i32>) -> vec4<u32> {
    return pcg4d(bitcast<vec4<u32>>(c));
}

// Gradient of a 4D cell: the 32 edges of the tesseract (three of the four components are +-1,
// Perlin 2002; Gustavson 2005). Length sqrt(3).
fn cell_grad4(c: vec4<i32>) -> vec4<f32> {
    var dirs = array<vec4<f32>, 32>(
        vec4<f32>(0.0, 1.0, 1.0, 1.0), vec4<f32>(0.0, 1.0, 1.0, -1.0), vec4<f32>(0.0, 1.0, -1.0, 1.0), vec4<f32>(0.0, 1.0, -1.0, -1.0),
        vec4<f32>(0.0, -1.0, 1.0, 1.0), vec4<f32>(0.0, -1.0, 1.0, -1.0), vec4<f32>(0.0, -1.0, -1.0, 1.0), vec4<f32>(0.0, -1.0, -1.0, -1.0),
        vec4<f32>(1.0, 0.0, 1.0, 1.0), vec4<f32>(1.0, 0.0, 1.0, -1.0), vec4<f32>(1.0, 0.0, -1.0, 1.0), vec4<f32>(1.0, 0.0, -1.0, -1.0),
        vec4<f32>(-1.0, 0.0, 1.0, 1.0), vec4<f32>(-1.0, 0.0, 1.0, -1.0), vec4<f32>(-1.0, 0.0, -1.0, 1.0), vec4<f32>(-1.0, 0.0, -1.0, -1.0),
        vec4<f32>(1.0, 1.0, 0.0, 1.0), vec4<f32>(1.0, 1.0, 0.0, -1.0), vec4<f32>(1.0, -1.0, 0.0, 1.0), vec4<f32>(1.0, -1.0, 0.0, -1.0),
        vec4<f32>(-1.0, 1.0, 0.0, 1.0), vec4<f32>(-1.0, 1.0, 0.0, -1.0), vec4<f32>(-1.0, -1.0, 0.0, 1.0), vec4<f32>(-1.0, -1.0, 0.0, -1.0),
        vec4<f32>(1.0, 1.0, 1.0, 0.0), vec4<f32>(1.0, 1.0, -1.0, 0.0), vec4<f32>(1.0, -1.0, 1.0, 0.0), vec4<f32>(1.0, -1.0, -1.0, 0.0),
        vec4<f32>(-1.0, 1.0, 1.0, 0.0), vec4<f32>(-1.0, 1.0, -1.0, 0.0), vec4<f32>(-1.0, -1.0, 1.0, 0.0), vec4<f32>(-1.0, -1.0, -1.0, 0.0),
    );
    return dirs[cell_hash4(c).x & 31u];
}

fn fade2(t: vec2<f32>) -> vec2<f32> {
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

fn fade3(t: vec3<f32>) -> vec3<f32> {
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

fn fade4(t: vec4<f32>) -> vec4<f32> {
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

// ---- value ----

/// Value noise in about [-1, 1].
/// @node(category = "Noise", name = "Value Noise 2D", keywords = "random, smooth")
fn value2(p: vec2<f32>) -> f32 {
    let i = vec2<i32>(floor(p));
    let u = fade2(p - floor(p));
    let a = u32_to_unit(cell_hash2(i).x);
    let b = u32_to_unit(cell_hash2(i + vec2<i32>(1, 0)).x);
    let c = u32_to_unit(cell_hash2(i + vec2<i32>(0, 1)).x);
    let d = u32_to_unit(cell_hash2(i + vec2<i32>(1, 1)).x);
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y) * 2.0 - 1.0;
}

/// Value noise in about [-1, 1].
/// @node(category = "Noise", name = "Value Noise 3D", keywords = "random, smooth")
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

// ---- perlin (gradient, quintic interpolation) ----

/// Gradient noise in about [-1, 1].
/// @node(category = "Noise", name = "Perlin Noise 2D", keywords = "gradient, smooth")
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

/// Gradient noise in about [-1, 1].
/// @node(category = "Noise", name = "Perlin Noise 3D", keywords = "gradient, smooth")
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

/// 4D perlin: 16 corners, quintic interpolation. The gradients have three components of +-1, so
/// the extreme at a cell center is 3 * 0.5 = 1.5; the 2/3 scale makes the range exactly [-1, 1].
/// @node(category = "Noise", name = "Perlin Noise 4D", keywords = "gradient, animated, time")
fn perlin4(p: vec4<f32>) -> f32 {
    let i = vec4<i32>(floor(p));
    let f = p - floor(p);
    let u = fade4(f);
    var c: array<f32, 16>;
    for (var k = 0; k < 16; k++) {
        let o = vec4<i32>(k & 1, (k >> 1) & 1, (k >> 2) & 1, (k >> 3) & 1);
        c[k] = dot(cell_grad4(i + o), f - vec4<f32>(o));
    }
    let x0 = mix(mix(c[0], c[1], u.x), mix(c[2], c[3], u.x), u.y);
    let x1 = mix(mix(c[4], c[5], u.x), mix(c[6], c[7], u.x), u.y);
    let x2 = mix(mix(c[8], c[9], u.x), mix(c[10], c[11], u.x), u.y);
    let x3 = mix(mix(c[12], c[13], u.x), mix(c[14], c[15], u.x), u.y);
    return mix(mix(x0, x1, u.z), mix(x2, x3, u.z), u.w) * (2.0 / 3.0);
}

// ---- simplex (Perlin 2001 / Gustavson 2005) ----

/// Simplex noise in about [-1, 1].
/// @node(category = "Noise", name = "Simplex Noise 2D", keywords = "gradient, smooth")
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

/// Simplex noise in about [-1, 1].
/// @node(category = "Noise", name = "Simplex Noise 3D", keywords = "gradient, smooth")
fn simplex3(p: vec3<f32>) -> f32 {
    let F3 = 0.33333333;
    let G3 = 0.16666667;
    let s = (p.x + p.y + p.z) * F3;
    let i = floor(p + vec3<f32>(s));
    let t = (i.x + i.y + i.z) * G3;
    let x0 = p - (i - vec3<f32>(t));
    // Axis order (which simplex of the cube).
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

/// 4D simplex (Gustavson 2005): the simplex is picked by ranking the four offsets.
/// @node(category = "Noise", name = "Simplex Noise 4D", keywords = "gradient, animated, time")
fn simplex4(p: vec4<f32>) -> f32 {
    let F4 = 0.30901699;   // (sqrt(5) - 1) / 4
    let G4 = 0.13819660;   // (5 - sqrt(5)) / 20
    let s = (p.x + p.y + p.z + p.w) * F4;
    let i = floor(p + vec4<f32>(s));
    let t = (i.x + i.y + i.z + i.w) * G4;
    let x0 = p - (i - vec4<f32>(t));
    // How many of the other offsets each one exceeds (ties go to the later axis).
    var rank = vec4<i32>(0);
    if x0.x > x0.y { rank.x += 1; } else { rank.y += 1; }
    if x0.x > x0.z { rank.x += 1; } else { rank.z += 1; }
    if x0.x > x0.w { rank.x += 1; } else { rank.w += 1; }
    if x0.y > x0.z { rank.y += 1; } else { rank.z += 1; }
    if x0.y > x0.w { rank.y += 1; } else { rank.w += 1; }
    if x0.z > x0.w { rank.z += 1; } else { rank.w += 1; }
    let o1 = vec4<i32>(rank >= vec4<i32>(3));
    let o2 = vec4<i32>(rank >= vec4<i32>(2));
    let o3 = vec4<i32>(rank >= vec4<i32>(1));
    let x1 = x0 - vec4<f32>(o1) + vec4<f32>(G4);
    let x2 = x0 - vec4<f32>(o2) + vec4<f32>(2.0 * G4);
    let x3 = x0 - vec4<f32>(o3) + vec4<f32>(3.0 * G4);
    let x4 = x0 - vec4<f32>(1.0) + vec4<f32>(4.0 * G4);
    let ii = vec4<i32>(i);
    var n = 0.0;
    let t0 = 0.6 - dot(x0, x0);
    if t0 > 0.0 {
        n += t0 * t0 * t0 * t0 * dot(cell_grad4(ii), x0);
    }
    let t1 = 0.6 - dot(x1, x1);
    if t1 > 0.0 {
        n += t1 * t1 * t1 * t1 * dot(cell_grad4(ii + o1), x1);
    }
    let t2 = 0.6 - dot(x2, x2);
    if t2 > 0.0 {
        n += t2 * t2 * t2 * t2 * dot(cell_grad4(ii + o2), x2);
    }
    let t3 = 0.6 - dot(x3, x3);
    if t3 > 0.0 {
        n += t3 * t3 * t3 * t3 * dot(cell_grad4(ii + o3), x3);
    }
    let t4 = 0.6 - dot(x4, x4);
    if t4 > 0.0 {
        n += t4 * t4 * t4 * t4 * dot(cell_grad4(ii + vec4<i32>(1)), x4);
    }
    return 27.0 * n;
}

// ---- worley / voronoi: (F1, F2) ----

/// Distance to the nearest (f1) and the second nearest (f2) seed, in unit cells.
/// @node(category = "Noise", name = "Worley Noise 2D", keywords = "voronoi, cells, cellular")
/// @out(f1, f2)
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

/// Distance to the nearest (f1) and the second nearest (f2) seed, in unit cells.
/// @node(category = "Noise", name = "Worley Noise 3D", keywords = "voronoi, cells, cellular")
/// @out(f1, f2)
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

// ---- fractals (on top of perlin) ----

/// Fractal Brownian motion: layered perlin noise, `octaves` layers of `lacunarity` and `gain`, in about [-1, 1].
/// @node(category = "Noise", name = "FBM 2D", keywords = "clouds, fractal, octaves")
/// @param(octaves, range = 1..8, default = 4)
/// @param(lacunarity, default = 2.0)
/// @param(gain, default = 0.5)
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

/// Fractal Brownian motion: layered perlin noise, `octaves` layers of `lacunarity` and `gain`, in about [-1, 1].
/// @node(category = "Noise", name = "FBM 3D", keywords = "clouds, fractal, octaves")
/// @param(octaves, range = 1..8, default = 4)
/// @param(lacunarity, default = 2.0)
/// @param(gain, default = 0.5)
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

/// Simple ridged multifractal: sum of (1 - |perlin|)^2, in [0, 1].
/// @node(category = "Noise", name = "Ridged Noise 2D", keywords = "mountains, fractal, octaves")
/// @param(octaves, range = 1..8, default = 4)
/// @param(lacunarity, default = 2.0)
/// @param(gain, default = 0.5)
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

/// Ridged multifractal: sum of (1 - |perlin|)^2, in [0, 1].
/// @node(category = "Noise", name = "Ridged Noise 3D", keywords = "mountains, fractal, octaves")
/// @param(octaves, range = 1..8, default = 4)
/// @param(lacunarity, default = 2.0)
/// @param(gain, default = 0.5)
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

// ---- derived fields (central differences, eps = 0.05: the field is smooth at the cell scale) ----

const CURL_EPS: f32 = 0.05;

/// Curl of a scalar potential (perlin2): divergence-free 2D field.
/// @node(category = "Noise", name = "Curl Noise 2D", keywords = "flow, swirl, divergence free")
fn curl2(p: vec2<f32>) -> vec2<f32> {
    let e = CURL_EPS;
    let dx = perlin2(p + vec2<f32>(e, 0.0)) - perlin2(p - vec2<f32>(e, 0.0));
    let dy = perlin2(p + vec2<f32>(0.0, e)) - perlin2(p - vec2<f32>(0.0, e));
    return vec2<f32>(dy, -dx) / (2.0 * e);
}

// Curl of a vector potential (three offset perlin3): divergence-free 3D field.
fn curl_potential(p: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(
        perlin3(p),
        perlin3(p + vec3<f32>(5.31, -3.77, 2.93)),
        perlin3(p + vec3<f32>(-4.19, 1.37, 6.53)),
    );
}

/// Curl of a vector potential: a divergence-free 3D field.
/// @node(category = "Noise", name = "Curl Noise 3D", keywords = "flow, swirl, divergence free")
fn curl3(p: vec3<f32>) -> vec3<f32> {
    let e = CURL_EPS;
    let px = curl_potential(p + vec3<f32>(e, 0.0, 0.0)) - curl_potential(p - vec3<f32>(e, 0.0, 0.0));
    let py = curl_potential(p + vec3<f32>(0.0, e, 0.0)) - curl_potential(p - vec3<f32>(0.0, e, 0.0));
    let pz = curl_potential(p + vec3<f32>(0.0, 0.0, e)) - curl_potential(p - vec3<f32>(0.0, 0.0, e));
    return vec3<f32>(py.z - pz.y, pz.x - px.z, px.y - py.x) / (2.0 * e);
}

/// Warps the domain with two offset perlin2.
/// @node(category = "Noise", name = "Domain Warp 2D", keywords = "distort, warp")
/// @param(amount, range = 0..1, default = 0.1)
fn domain_warp2(p: vec2<f32>, amount: f32) -> vec2<f32> {
    let w = vec2<f32>(perlin2(p + vec2<f32>(17.13, -3.71)), perlin2(p + vec2<f32>(-8.29, 41.57)));
    return p + amount * w;
}
