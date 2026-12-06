// bevy_prism::uv — library v1 (docs/phase-3-design.md §5.2). Texture mapping:
// triplanar, parallax, flipbook and UV utilities.
//
// textureSample is only valid in fragment, under uniform control flow: triplanar_sample/
// triplanar_normal/flipbook_blend use it; *_level versions (textureSampleLevel) work anywhere.
// parallax_occlusion always uses textureSampleLevel (level 0), because it samples inside a loop.
// Textures and samplers are function parameters (allowed by WGSL for texture_2d/sampler).

import bevy_prism::math::TAU;

// ---- triplanar ----

/// Weights of the three projections (X, Y, Z) for the normal `n` (world or object): sum to 1.
/// @node(category = "Texture", name = "Triplanar Weights", keywords = "blend, projection")
/// @param(sharpness, range = 1..16, default = 4.0)
fn triplanar_weights(n: vec3<f32>, sharpness: f32) -> vec3<f32> {
    let w = pow(abs(n), vec3<f32>(sharpness));
    return w / max(w.x + w.y + w.z, 1e-6);
}

/// Coordinates of each projection: X uses p.zy, Y uses p.xz, Z uses p.xy.
/// @node(category = "Texture", name = "Triplanar Sample", keywords = "projection, world space texture, no uv")
/// @param(sharpness, range = 1..16, default = 4.0)
/// @stage(fragment)
fn triplanar_sample(t: texture_2d<f32>, s: sampler, p: vec3<f32>, n: vec3<f32>, sharpness: f32) -> vec4<f32> {
    let w = triplanar_weights(n, sharpness);
    return textureSample(t, s, p.zy) * w.x + textureSample(t, s, p.xz) * w.y + textureSample(t, s, p.xy) * w.z;
}

/// @node(category = "Texture", name = "Triplanar Sample Level", keywords = "projection, world space texture, no uv, lod")
/// @param(sharpness, range = 1..16, default = 4.0)
/// @param(level, default = 0.0)
fn triplanar_sample_level(t: texture_2d<f32>, s: sampler, p: vec3<f32>, n: vec3<f32>, sharpness: f32, level: f32) -> vec4<f32> {
    let w = triplanar_weights(n, sharpness);
    return textureSampleLevel(t, s, p.zy, level) * w.x
        + textureSampleLevel(t, s, p.xz, level) * w.y
        + textureSampleLevel(t, s, p.xy, level) * w.z;
}

/// Triplanar normal map with "whiteout blend" (Golus 2017). `t` stores tangent-space normals
/// in [0, 1]; returns the normal in the space of `n` (normalized).
/// @node(category = "Normal", name = "Triplanar Whiteout Blend", keywords = "normal map, projection")
fn triplanar_whiteout(tx: vec3<f32>, ty: vec3<f32>, tz: vec3<f32>, n: vec3<f32>, w: vec3<f32>) -> vec3<f32> {
    let x = vec3<f32>(tx.xy + n.zy, abs(tx.z) * n.x);
    let y = vec3<f32>(ty.xy + n.xz, abs(ty.z) * n.y);
    let z = vec3<f32>(tz.xy + n.xy, abs(tz.z) * n.z);
    return normalize(x.zyx * w.x + y.xzy * w.y + z.xyz * w.z);
}

/// @node(category = "Normal", name = "Triplanar Normal", keywords = "normal map, projection, world space")
/// @param(sharpness, range = 1..16, default = 4.0)
/// @stage(fragment)
fn triplanar_normal(t: texture_2d<f32>, s: sampler, p: vec3<f32>, n: vec3<f32>, sharpness: f32) -> vec3<f32> {
    let w = triplanar_weights(n, sharpness);
    let tx = textureSample(t, s, p.zy).xyz * 2.0 - 1.0;
    let ty = textureSample(t, s, p.xz).xyz * 2.0 - 1.0;
    let tz = textureSample(t, s, p.xy).xyz * 2.0 - 1.0;
    return triplanar_whiteout(tx, ty, tz, n, w);
}

/// @node(category = "Normal", name = "Triplanar Normal Level", keywords = "normal map, projection, lod")
/// @param(sharpness, range = 1..16, default = 4.0)
/// @param(level, default = 0.0)
fn triplanar_normal_level(t: texture_2d<f32>, s: sampler, p: vec3<f32>, n: vec3<f32>, sharpness: f32, level: f32) -> vec3<f32> {
    let w = triplanar_weights(n, sharpness);
    let tx = textureSampleLevel(t, s, p.zy, level).xyz * 2.0 - 1.0;
    let ty = textureSampleLevel(t, s, p.xz, level).xyz * 2.0 - 1.0;
    let tz = textureSampleLevel(t, s, p.xy, level).xyz * 2.0 - 1.0;
    return triplanar_whiteout(tx, ty, tz, n, w);
}

// ---- parallax ----

/// Simple offset. `view_ts`: direction from the surface to the camera in tangent space
/// (z > 0); `depth` in [0, 1] (0 = surface, like Bevy's depth map).
/// @node(category = "UV", name = "Parallax Offset", keywords = "height, depth, relief")
/// @param(depth, default = 0.0)
/// @param(scale, range = 0..0.2, default = 0.05)
fn parallax_offset(uv: vec2<f32>, view_ts: vec3<f32>, depth: f32, scale: f32) -> vec2<f32> {
    return uv - view_ts.xy / max(view_ts.z, 1e-4) * (depth * scale);
}

/// Parallax occlusion mapping: marches `steps` layers in the R channel of `t` (depth) and
/// interpolates between the last two. Samples at level 0 (works in any stage).
/// @node(category = "UV", name = "Parallax Occlusion", keywords = "height, depth, relief, steps")
/// @param(scale, range = 0..0.2, default = 0.05)
/// @param(steps, range = 1..64, default = 16)
fn parallax_occlusion(t: texture_2d<f32>, s: sampler, uv: vec2<f32>, view_ts: vec3<f32>, scale: f32, steps: i32) -> vec2<f32> {
    let n = max(steps, 1);
    let layer = 1.0 / f32(n);
    let delta = view_ts.xy / max(view_ts.z, 1e-4) * scale * layer;
    var cur_uv = uv;
    var cur_layer = 0.0;
    var cur_depth = textureSampleLevel(t, s, cur_uv, 0.0).r;
    var prev_uv = uv;
    var prev_layer = 0.0;
    var prev_depth = cur_depth;
    for (var i = 0; i < n; i++) {
        if cur_layer >= cur_depth {
            break;
        }
        prev_uv = cur_uv;
        prev_layer = cur_layer;
        prev_depth = cur_depth;
        cur_uv -= delta;
        cur_layer += layer;
        cur_depth = textureSampleLevel(t, s, cur_uv, 0.0).r;
    }
    let after = cur_depth - cur_layer;
    let before = prev_depth - prev_layer;
    let w = select(0.0, after / (after - before), abs(after - before) > 1e-6);
    return mix(cur_uv, prev_uv, w);
}

// ---- flipbook ----

/// UV of frame `frame` (integer part, wrapping) in a cols×rows grid; frame 0 is the top-left
/// corner and the order is row by row.
/// @node(category = "UV", name = "Flipbook UV", keywords = "sprite sheet, animation, atlas")
/// @param(cols, default = 4)
/// @param(rows, default = 4)
fn flipbook_uv(uv: vec2<f32>, frame: f32, cols: u32, rows: u32) -> vec2<f32> {
    let count = max(cols * rows, 1u);
    let f = u32(max(floor(frame), 0.0)) % count;
    let cell = vec2<f32>(f32(f % cols), f32(f / cols));
    return (uv + cell) / vec2<f32>(f32(cols), f32(rows));
}

/// Blends frame floor(frame) with the next one by fract(frame).
/// @node(category = "Texture", name = "Flipbook Blend", keywords = "sprite sheet, animation, atlas, crossfade")
/// @param(cols, default = 4)
/// @param(rows, default = 4)
/// @stage(fragment)
fn flipbook_blend(t: texture_2d<f32>, s: sampler, uv: vec2<f32>, frame: f32, cols: u32, rows: u32) -> vec4<f32> {
    let a = textureSample(t, s, flipbook_uv(uv, frame, cols, rows));
    let b = textureSample(t, s, flipbook_uv(uv, frame + 1.0, cols, rows));
    return mix(a, b, fract(frame));
}

/// @node(category = "Texture", name = "Flipbook Blend Level", keywords = "sprite sheet, animation, atlas, crossfade, lod")
/// @param(cols, default = 4)
/// @param(rows, default = 4)
/// @param(level, default = 0.0)
fn flipbook_blend_level(t: texture_2d<f32>, s: sampler, uv: vec2<f32>, frame: f32, cols: u32, rows: u32, level: f32) -> vec4<f32> {
    let a = textureSampleLevel(t, s, flipbook_uv(uv, frame, cols, rows), level);
    let b = textureSampleLevel(t, s, flipbook_uv(uv, frame + 1.0, cols, rows), level);
    return mix(a, b, fract(frame));
}

// ---- utilities ----

/// (radius, angle in [0, 1)) around `center`.
/// @node(category = "UV", name = "Polar Coordinates", keywords = "radial, angle, radius")
/// @param(center, default = (0.5, 0.5))
fn polar(uv: vec2<f32>, center: vec2<f32>) -> vec2<f32> {
    let d = uv - center;
    let a = atan2(d.y, d.x) / TAU;
    return vec2<f32>(length(d), a - floor(a));
}

/// @node(category = "UV", name = "Rotate UV", keywords = "rotation, spin")
/// @param(center, default = (0.5, 0.5))
fn rotate_uv(uv: vec2<f32>, center: vec2<f32>, angle: f32) -> vec2<f32> {
    let s = sin(angle);
    let c = cos(angle);
    let d = uv - center;
    return center + vec2<f32>(c * d.x - s * d.y, s * d.x + c * d.y);
}

/// @node(category = "UV", name = "Tile UV", keywords = "repeat, fract, wrap")
/// @param(tiles, default = (2.0, 2.0))
fn tile_uv(uv: vec2<f32>, tiles: vec2<f32>) -> vec2<f32> {
    return fract(uv * tiles);
}

/// UV scaled by `tiling` and moved by `offset` (no wrap: see `tile_uv` for fract).
/// @node(category = "UV", name = "Tiling And Offset", keywords = "scale, move, repeat")
/// @param(tiling, default = (1.0, 1.0))
/// @param(offset, default = (0.0, 0.0))
fn tiling_offset(uv: vec2<f32>, tiling: vec2<f32>, offset: vec2<f32>) -> vec2<f32> {
    return uv * tiling + offset;
}

// ---- normals (the shader graph's normal nodes; tangent-space normals are unit vectors) ----

/// A normal map texel (0..1 per channel) to a unit normal: normalize(c * 2 - 1).
/// @node(category = "Normal", name = "Unpack Normal", keywords = "normal map, decode")
fn unpack_normal(c: vec3<f32>) -> vec3<f32> {
    return normalize(c * 2.0 - vec3<f32>(1.0));
}

/// Scales the slope of a tangent-space normal: 0 is flat (0, 0, 1), 1 is `n`.
/// @node(category = "Normal", name = "Normal Strength", keywords = "normal map, bump, intensity")
/// @param(strength, range = 0..4, default = 1.0)
fn normal_strength(n: vec3<f32>, strength: f32) -> vec3<f32> {
    return normalize(vec3<f32>(n.xy * strength, n.z));
}

/// Reoriented normal mapping (Barre-Brisebois and Hill, 2012): `detail` laid over `base`.
/// @node(category = "Normal", name = "Normal Blend RNM", keywords = "normal map, detail, reoriented")
fn normal_blend_rnm(base: vec3<f32>, detail: vec3<f32>) -> vec3<f32> {
    let t = base + vec3<f32>(0.0, 0.0, 1.0);
    let u = detail * vec3<f32>(-1.0, -1.0, 1.0);
    return normalize(t * dot(t, u) / t.z - u);
}

/// Whiteout blend (Golus 2017): the slopes add, the z components multiply.
/// @node(category = "Normal", name = "Normal Blend Whiteout", keywords = "normal map, detail")
fn normal_blend_whiteout(base: vec3<f32>, detail: vec3<f32>) -> vec3<f32> {
    return normalize(vec3<f32>(base.xy + detail.xy, base.z * detail.z));
}

/// Bump mapping of an unparametrized surface (Mikkelsen 2010) from the derivatives of the
/// position (`dpdx`, `dpdy`) and of the height (`dhdx`, `dhdy`) over the screen: the normal in
/// the space of `n` and the derivatives (world, when they are), `strength` scales the slope.
/// @node(category = "Normal", name = "Normal From Gradient", keywords = "bump, height, derivatives")
/// @param(strength, range = 0..4, default = 1.0)
fn normal_from_gradient(dpdx: vec3<f32>, dpdy: vec3<f32>, dhdx: f32, dhdy: f32, n: vec3<f32>, strength: f32) -> vec3<f32> {
    let r1 = cross(dpdy, n);
    let r2 = cross(n, dpdx);
    let det = dot(dpdx, r1);
    let grad = sign(det) * (dhdx * r1 + dhdy * r2);
    return normalize(abs(det) * n - strength * grad);
}

/// The normal of a height field computed in the fragment: `h` is a value that changes over the
/// surface (a noise, a texture sample), `p` the world position and `n` the world normal.
/// Fragment only (derivatives); the result is a world-space normal.
/// @node(category = "Normal", name = "Normal From Height", keywords = "bump, height, derivatives, procedural normal")
/// @param(strength, range = 0..4, default = 1.0)
/// @stage(fragment)
/// @space(world)
fn normal_from_height(h: f32, p: vec3<f32>, n: vec3<f32>, strength: f32) -> vec3<f32> {
    return normal_from_gradient(dpdx(p), dpdy(p), dpdx(h), dpdy(h), n, strength);
}
