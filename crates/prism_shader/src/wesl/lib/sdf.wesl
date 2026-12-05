// bevy_prism::sdf — library v1 (docs/phase-3-design.md §5.2). Signed distance functions
// (negative inside), formulas by Inigo Quilez (iquilezles.org/articles/distfunctions).
// Primitives centered at the origin; move/rotate the point before calling.
//
// Normal: since WGSL has no function pointers, the central-difference gradient is a template
// the user copies (6 samples of THEIR scene) and passes to sdf_normal_from_samples:
//
//   fn scene(p: vec3<f32>) -> f32 { ... }
//   let e = 0.001;
//   let n = sdf_normal_from_samples(
//       scene(p + vec3(e, 0.0, 0.0)), scene(p - vec3(e, 0.0, 0.0)),
//       scene(p + vec3(0.0, e, 0.0)), scene(p - vec3(0.0, e, 0.0)),
//       scene(p + vec3(0.0, 0.0, e)), scene(p - vec3(0.0, 0.0, e)), e);

// ---- 2D ----

/// Signed distance to a circle of radius `r` at the origin.
/// @node(category = "SDF", name = "Circle SDF", keywords = "disc, 2d, distance")
/// @param(r, range = 0..2, default = 0.5)
fn sd_circle(p: vec2<f32>, r: f32) -> f32 {
    return length(p) - r;
}

/// Rectangle with half-extent `b`.
/// @node(category = "SDF", name = "Box SDF 2D", keywords = "rectangle, square, 2d")
/// @param(b, default = (0.5, 0.5))
fn sd_box2(p: vec2<f32>, b: vec2<f32>) -> f32 {
    let d = abs(p) - b;
    return length(max(d, vec2<f32>(0.0))) + min(max(d.x, d.y), 0.0);
}

/// Rectangle with half-extent `b` and rounded corners of radius `r`.
/// @node(category = "SDF", name = "Round Box SDF 2D", keywords = "rounded rectangle, 2d")
/// @param(b, default = (0.5, 0.5))
/// @param(r, default = 0.1)
fn sd_round_box2(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    return sd_box2(p, b - vec2<f32>(r)) - r;
}

/// Segment a–b (unsigned distance; add `- r` for a 2D capsule).
/// @node(category = "SDF", name = "Segment SDF", keywords = "line, 2d")
fn sd_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0);
    return length(pa - ba * h);
}

// ---- 3D ----

/// Signed distance to a sphere of radius `r` at the origin.
/// @node(category = "SDF", name = "Sphere SDF", keywords = "ball, 3d, distance")
/// @param(r, range = 0..2, default = 0.5)
fn sd_sphere(p: vec3<f32>, r: f32) -> f32 {
    return length(p) - r;
}

/// Box with half-extent `b`.
/// @node(category = "SDF", name = "Box SDF 3D", keywords = "cube, 3d")
/// @param(b, default = (0.5, 0.5, 0.5))
fn sd_box(p: vec3<f32>, b: vec3<f32>) -> f32 {
    let q = abs(p) - b;
    return length(max(q, vec3<f32>(0.0))) + min(max(q.x, max(q.y, q.z)), 0.0);
}

/// Box with half-extent `b` and rounded edges of radius `r`.
/// @node(category = "SDF", name = "Round Box SDF 3D", keywords = "rounded cube, 3d")
/// @param(b, default = (0.5, 0.5, 0.5))
/// @param(r, default = 0.1)
fn sd_round_box(p: vec3<f32>, b: vec3<f32>, r: f32) -> f32 {
    return sd_box(p, b - vec3<f32>(r)) - r;
}

/// Capsule around segment a–b with radius r.
/// @node(category = "SDF", name = "Capsule SDF", keywords = "pill, 3d")
/// @param(r, default = 0.25)
fn sd_capsule(p: vec3<f32>, a: vec3<f32>, b: vec3<f32>, r: f32) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0);
    return length(pa - ba * h) - r;
}

/// Torus in the XZ plane: t.x = major radius, t.y = minor radius.
/// @node(category = "SDF", name = "Torus SDF", keywords = "ring, donut, 3d")
/// @param(t, default = (0.5, 0.15))
fn sd_torus(p: vec3<f32>, t: vec2<f32>) -> f32 {
    let q = vec2<f32>(length(p.xz) - t.x, p.y);
    return length(q) - t.y;
}

/// Capped cylinder, Y axis: half-height h, radius r.
/// @node(category = "SDF", name = "Cylinder SDF", keywords = "tube, 3d")
/// @param(h, default = 0.5)
/// @param(r, default = 0.25)
fn sd_cylinder(p: vec3<f32>, h: f32, r: f32) -> f32 {
    let d = abs(vec2<f32>(length(p.xz), p.y)) - vec2<f32>(r, h);
    return min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0)));
}

/// Plane with normal `n` (normalized) at distance `h` from the origin.
/// @node(category = "SDF", name = "Plane SDF", keywords = "ground, 3d")
/// @param(n, default = (0.0, 1.0, 0.0))
/// @param(h, default = 0.0)
fn sd_plane(p: vec3<f32>, n: vec3<f32>, h: f32) -> f32 {
    return dot(p, n) + h;
}

// ---- operations ----

/// The union of two distances.
/// @node(category = "SDF", name = "Union", keywords = "csg, combine, min")
fn op_union(a: f32, b: f32) -> f32 {
    return min(a, b);
}

/// `a` minus `b`.
/// @node(category = "SDF", name = "Subtract", keywords = "csg, cut, difference")
fn op_subtract(a: f32, b: f32) -> f32 {
    return max(a, -b);
}

/// @node(category = "SDF", name = "Intersect", keywords = "csg, max")
fn op_intersect(a: f32, b: f32) -> f32 {
    return max(a, b);
}

/// Smooth versions (polynomial, blend radius k > 0).
/// @node(category = "SDF", name = "Smooth Union", keywords = "csg, blend, metaballs")
/// @param(k, range = 0..1, default = 0.1)
fn op_smooth_union(a: f32, b: f32, k: f32) -> f32 {
    let h = clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0);
    return mix(b, a, h) - k * h * (1.0 - h);
}

/// @node(category = "SDF", name = "Smooth Subtract", keywords = "csg, cut, blend")
/// @param(k, range = 0..1, default = 0.1)
fn op_smooth_subtract(a: f32, b: f32, k: f32) -> f32 {
    let h = clamp(0.5 - 0.5 * (a + b) / k, 0.0, 1.0);
    return mix(a, -b, h) + k * h * (1.0 - h);
}

/// @node(category = "SDF", name = "Smooth Intersect", keywords = "csg, blend")
/// @param(k, range = 0..1, default = 0.1)
fn op_smooth_intersect(a: f32, b: f32, k: f32) -> f32 {
    let h = clamp(0.5 - 0.5 * (b - a) / k, 0.0, 1.0);
    return mix(b, a, h) + k * h * (1.0 - h);
}

/// Rounds (inflates) a distance.
/// @node(category = "SDF", name = "Round", keywords = "inflate, soften")
/// @param(r, default = 0.1)
fn op_round(d: f32, r: f32) -> f32 {
    return d - r;
}

/// Shell of thickness t.
/// @node(category = "SDF", name = "Onion", keywords = "shell, hollow, outline")
/// @param(t, default = 0.05)
fn op_onion(d: f32, t: f32) -> f32 {
    return abs(d) - t;
}

/// Normal from the 6 central-difference samples (see the top of the module).
/// @node(category = "SDF", name = "SDF Normal", keywords = "gradient, central difference, surface normal")
/// @param(eps, default = 0.001)
fn sdf_normal_from_samples(d_px: f32, d_nx: f32, d_py: f32, d_ny: f32, d_pz: f32, d_nz: f32, eps: f32) -> vec3<f32> {
    return normalize(vec3<f32>(d_px - d_nx, d_py - d_ny, d_pz - d_nz) / (2.0 * eps));
}
