// bevy_prism::math — library v1 (docs/phase-3-design.md §5.2). No Bevy dependencies:
// kernels and materials import it the same way. All f32; angles in radians.

const PI: f32 = 3.14159265358979323846;
const TAU: f32 = 6.28318530717958647692;
const HALF_PI: f32 = 1.57079632679489661923;
const INV_PI: f32 = 0.31830988618379067154;

// Maps x from [a0, a1] to [b0, b1] (no clamp).
fn remap(x: f32, a0: f32, a1: f32, b0: f32, b1: f32) -> f32 {
    return b0 + (x - a0) * (b1 - b0) / (a1 - a0);
}

// Maps x from [a0, a1] to [0, 1], with clamp.
fn remap01(x: f32, a0: f32, a1: f32) -> f32 {
    return saturate((x - a0) / (a1 - a0));
}

fn saturate3(v: vec3<f32>) -> vec3<f32> {
    return clamp(v, vec3<f32>(0.0), vec3<f32>(1.0));
}

// t such that mix(a, b, t) = x.
fn inverse_lerp(a: f32, b: f32, x: f32) -> f32 {
    return (x - a) / (b - a);
}

// 5th-order smoothstep (Perlin): zero 1st and 2nd derivatives at the ends.
fn smootherstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = saturate((x - e0) / (e1 - e0));
    return t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
}

// Counterclockwise 2D rotation by `a`.
fn rotate2(p: vec2<f32>, a: f32) -> vec2<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec2<f32>(c * p.x - s * p.y, s * p.x + c * p.y);
}

// Rotations about the axes (right-handed, like glam::Quat::from_rotation_*).
fn rotate_x(p: vec3<f32>, a: f32) -> vec3<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec3<f32>(p.x, c * p.y - s * p.z, s * p.y + c * p.z);
}

fn rotate_y(p: vec3<f32>, a: f32) -> vec3<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec3<f32>(c * p.x + s * p.z, p.y, -s * p.x + c * p.z);
}

fn rotate_z(p: vec3<f32>, a: f32) -> vec3<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec3<f32>(c * p.x - s * p.y, s * p.x + c * p.y, p.z);
}

// Matrix of rotate_y (columns).
fn rotation_y(a: f32) -> mat3x3<f32> {
    let c = cos(a);
    let s = sin(a);
    return mat3x3<f32>(vec3<f32>(c, 0.0, -s), vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(s, 0.0, c));
}

// Quaternions as vec4 (xyz = vector, w = scalar), same convention as glam.
fn quat_mul(a: vec4<f32>, b: vec4<f32>) -> vec4<f32> {
    return vec4<f32>(
        a.w * b.xyz + b.w * a.xyz + cross(a.xyz, b.xyz),
        a.w * b.w - dot(a.xyz, b.xyz),
    );
}

fn quat_rotate(q: vec4<f32>, v: vec3<f32>) -> vec3<f32> {
    let t = 2.0 * cross(q.xyz, v);
    return v + q.w * t + cross(q.xyz, t);
}

fn quat_from_axis_angle(axis: vec3<f32>, angle: f32) -> vec4<f32> {
    let h = 0.5 * angle;
    return vec4<f32>(normalize(axis) * sin(h), cos(h));
}

// Orthonormal basis (columns: right, up, forward) that maps local +Z to `dir`.
fn look_at(dir: vec3<f32>, up: vec3<f32>) -> mat3x3<f32> {
    let f = normalize(dir);
    let r = normalize(cross(up, f));
    let u = cross(f, r);
    return mat3x3<f32>(r, u, f);
}
