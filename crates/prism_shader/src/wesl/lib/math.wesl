// bevy_prism::math — library v1 (docs/phase-3-design.md §5.2). No Bevy dependencies:
// kernels and materials import it the same way. All f32; angles in radians.

const PI: f32 = 3.14159265358979323846;
const TAU: f32 = 6.28318530717958647692;
const HALF_PI: f32 = 1.57079632679489661923;
const INV_PI: f32 = 0.31830988618379067154;

/// Maps x from [a0, a1] to [b0, b1] (no clamp).
/// @node(category = "Interpolation", name = "Remap", keywords = "range, map, rescale")
/// @param(a0, default = 0.0)
/// @param(a1, default = 1.0)
/// @param(b0, default = 0.0)
/// @param(b1, default = 1.0)
fn remap(x: f32, a0: f32, a1: f32, b0: f32, b1: f32) -> f32 {
    return b0 + (x - a0) * (b1 - b0) / (a1 - a0);
}

/// Maps x from [a0, a1] to [0, 1], with clamp.
/// @node(category = "Interpolation", name = "Remap 0-1", keywords = "range, normalize, unlerp")
/// @param(a0, default = 0.0)
/// @param(a1, default = 1.0)
fn remap01(x: f32, a0: f32, a1: f32) -> f32 {
    return saturate((x - a0) / (a1 - a0));
}

/// @node(category = "Interpolation", name = "Saturate Vec3", keywords = "clamp, 0-1")
fn saturate3(v: vec3<f32>) -> vec3<f32> {
    return clamp(v, vec3<f32>(0.0), vec3<f32>(1.0));
}

/// t such that mix(a, b, t) = x.
/// @node(category = "Interpolation", name = "Inverse Lerp", keywords = "unlerp, fraction")
/// @param(a, default = 0.0)
/// @param(b, default = 1.0)
fn inverse_lerp(a: f32, b: f32, x: f32) -> f32 {
    return (x - a) / (b - a);
}

/// 5th-order smoothstep (Perlin): zero 1st and 2nd derivatives at the ends.
/// @node(category = "Interpolation", name = "Smootherstep", keywords = "ease, perlin, smooth")
/// @param(e0, default = 0.0)
/// @param(e1, default = 1.0)
fn smootherstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = saturate((x - e0) / (e1 - e0));
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

/// Counterclockwise 2D rotation by `a`.
/// @node(category = "Rotation", name = "Rotate 2D", keywords = "rotation, angle, turn")
fn rotate2(p: vec2<f32>, a: f32) -> vec2<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec2<f32>(c * p.x - s * p.y, s * p.x + c * p.y);
}

/// Rotations about the axes (right-handed, like glam::Quat::from_rotation_*).
/// @node(category = "Rotation", name = "Rotate X", keywords = "rotation, pitch")
fn rotate_x(p: vec3<f32>, a: f32) -> vec3<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec3<f32>(p.x, c * p.y - s * p.z, s * p.y + c * p.z);
}

/// @node(category = "Rotation", name = "Rotate Y", keywords = "rotation, yaw")
fn rotate_y(p: vec3<f32>, a: f32) -> vec3<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec3<f32>(c * p.x + s * p.z, p.y, -s * p.x + c * p.z);
}

/// @node(category = "Rotation", name = "Rotate Z", keywords = "rotation, roll")
fn rotate_z(p: vec3<f32>, a: f32) -> vec3<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec3<f32>(c * p.x - s * p.y, s * p.x + c * p.y, p.z);
}

/// Matrix of rotate_y (columns).
/// @node(category = "Matrix", name = "Rotation Matrix Y", keywords = "matrix, yaw")
fn rotation_y(a: f32) -> mat3x3<f32> {
    let c = cos(a);
    let s = sin(a);
    return mat3x3<f32>(vec3<f32>(c, 0.0, -s), vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(s, 0.0, c));
}

/// Quaternions as vec4 (xyz = vector, w = scalar), same convention as glam.
/// @node(category = "Quaternion", name = "Quaternion Multiply", keywords = "quaternion, compose")
fn quat_mul(a: vec4<f32>, b: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(
        a.w * b.xyz + b.w * a.xyz + cross(a.xyz, b.xyz),
        a.w * b.w - dot(a.xyz, b.xyz),
    );
}

/// Rotates a vector by a unit quaternion.
/// @node(category = "Quaternion", name = "Quaternion Rotate", keywords = "quaternion, rotate vector")
fn quat_rotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    let t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

/// The unit quaternion of a rotation of `angle` radians about `axis`.
/// @node(category = "Quaternion", name = "Quaternion From Axis Angle", keywords = "quaternion, axis")
fn quat_from_axis_angle(axis: vec3<f32>, angle: f32) -> vec4<f32> {
    let h = 0.5 * angle;
    return vec4<f32>(normalize(axis) * sin(h), cos(h));
}

/// Orthonormal basis (columns: right, up, forward) that maps local +Z to `dir`.
/// @node(category = "Matrix", name = "Look At", keywords = "basis, orientation, matrix")
/// @param(up, default = (0.0, 1.0, 0.0))
fn look_at(dir: vec3<f32>, up: vec3<f32>) -> mat3x3<f32> {
    let f = normalize(dir);
    let r = normalize(cross(up, f));
    let u = cross(f, r);
    return mat3x3<f32>(r, u, f);
}

// ---- the basic node set (shader graph, docs/shader-graph-proposal.md §2.4.1) ----

/// Quantizes x to `steps` levels: floor(x * steps) / steps.
/// @node(category = "Rounding", name = "Posterize", keywords = "steps, quantize, bands")
/// @param(steps, range = 1..32, default = 4.0)
fn posterize(x: f32, steps: f32) -> f32 {
    let n = max(steps, 1.0);
    return floor(x * n) / n;
}

/// v · v, without the square root.
/// @node(category = "Vector", name = "Length Squared", keywords = "dot, magnitude")
fn length_squared(v: vec3<f32>) -> f32 {
    return dot(v, v);
}

/// v · v for a `vec2`: WGSL has no overloads, so each width is its own function and node.
/// @node(category = "Vector", name = "Length Squared 2D", keywords = "dot, magnitude, vec2")
fn length_squared2(v: vec2<f32>) -> f32 {
    return dot(v, v);
}

/// v · v for a `vec4`.
/// @node(category = "Vector", name = "Length Squared 4D", keywords = "dot, magnitude, vec4")
fn length_squared4(v: vec4<f32>) -> f32 {
    return dot(v, v);
}

/// The component of `a` along `b` (the projection of a onto b); zero when `b` is zero.
/// @node(category = "Vector", name = "Project", keywords = "projection, component, along")
fn project(a: vec3<f32>, b: vec3<f32>) -> vec3<f32> {
    return b * (dot(a, b) / max(dot(b, b), 1.0e-12));
}

/// `project` for a `vec2`.
/// @node(category = "Vector", name = "Project 2D", keywords = "projection, component, along, vec2")
fn project2(a: vec2<f32>, b: vec2<f32>) -> vec2<f32> {
    return b * (dot(a, b) / max(dot(b, b), 1.0e-12));
}

/// `project` for a `vec4`.
/// @node(category = "Vector", name = "Project 4D", keywords = "projection, component, along, vec4")
fn project4(a: vec4<f32>, b: vec4<f32>) -> vec4<f32> {
    return b * (dot(a, b) / max(dot(b, b), 1.0e-12));
}

/// Inverse of a 3x3 matrix by cofactors; the zero matrix when it is singular.
/// @node(category = "Matrix", name = "Inverse 3x3", keywords = "matrix, invert")
fn inverse3(m: mat3x3<f32>) -> mat3x3<f32> {
    let r0 = cross(m[1], m[2]);
    let r1 = cross(m[2], m[0]);
    let r2 = cross(m[0], m[1]);
    let det = dot(m[0], r0);
    let k = select(1.0 / det, 0.0, abs(det) < 1.0e-12);
    return transpose(mat3x3<f32>(r0, r1, r2)) * k;
}

/// Rotation of `p` about `axis` (any length, normalized here) by `a` radians (Rodrigues;
/// right-handed, like glam::Quat::from_axis_angle).
/// @node(category = "Rotation", name = "Rotate Axis", keywords = "rotation, rodrigues, axis angle")
/// @param(axis, default = (0.0, 1.0, 0.0))
fn rotate_axis(p: vec3<f32>, axis: vec3<f32>, a: f32) -> vec3<f32> {
    let k = normalize(axis);
    let c = cos(a);
    let s = sin(a);
    return p * c + cross(k, p) * s + k * (dot(k, p) * (1.0 - c));
}

/// The point of the space that `m` (an affine matrix: rotation, scale, translation) maps to `p`:
/// `inverse(m) * p` for a position, and for a direction (no translation).
/// @node(category = "Space", name = "Inverse Transform Point", keywords = "matrix, affine, world to local")
fn inverse_transform_point(m: mat4x4<f32>, p: vec3<f32>) -> vec3<f32> {
    let basis = mat3x3<f32>(m[0].xyz, m[1].xyz, m[2].xyz);
    return inverse3(basis) * (p - m[3].xyz);
}

/// `inverse(m) * d` for a direction (no translation), with an affine `m`.
/// @node(category = "Space", name = "Inverse Transform Direction", keywords = "matrix, affine, world to local")
fn inverse_transform_direction(m: mat4x4<f32>, d: vec3<f32>) -> vec3<f32> {
    let basis = mat3x3<f32>(m[0].xyz, m[1].xyz, m[2].xyz);
    return inverse3(basis) * d;
}

/// The orthonormal tangent frame (columns: tangent, bitangent, normal) of a unit normal `n` and a
/// tangent `t` whose `w` is the handedness (+1 or -1): the tangent is made perpendicular to `n`,
/// so an interpolated, slightly skewed pair still gives a rotation matrix.
/// @node(category = "Space", name = "Tangent Basis", keywords = "tbn, tangent space, matrix")
fn tangent_basis(n: vec3<f32>, t: vec4<f32>) -> mat3x3<f32> {
    let tn = normalize(t.xyz - n * dot(n, t.xyz));
    let b = cross(n, tn) * t.w;
    return mat3x3<f32>(tn, b, n);
}
