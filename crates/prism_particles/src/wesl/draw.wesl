// bevy_prism::particles::draw (also registered as bevy_prism::vfx::draw, the v1 name) — the particle
// vertex hooks: helpers for the `vertex()` of a SurfaceMaterial that draws particles. A particle
// renderer is not a new contract (decision D8): the material is an ordinary `SurfaceMaterial`, and
// its `vertex()` calls one of these to place each particle from the buffers the pool fills.
//
//   ParticleRender::billboard   → billboard(in, inst), billboard_rotated(in, inst, rotation)
//   ParticleRender::stretched   → stretched(in, inst, velocity, scale, min_length, max_length)
//   ParticleRender::oriented    → oriented(in, inst, axis, rotation)
//   ParticleRender::mesh        → mesh(in, inst, axis, rotation)
//   ParticleRender::meshes      → mesh_group(in, inst, axis, rotation, group)
//   ParticleRender::ribbon      → ribbon(in, p0, p1, w0, w1, a, b, u0, u1)
//   ParticleRender::ribbon_flat → ribbon_flat(in, p0, p1, w0, w1, a, b, u0, u1, axis0, axis1)
//
// The particle's color lives in the instance: in `surface()`, read
// `<material>::instances[in.instance_index].color` (the vertex color only reaches the fragment if the
// mesh has the color attribute, and the particle quad does not; a ribbon, whose color changes along
// the strip, passes it with a `Varyings` struct). A material with `ParticleMaterial::EXTRAS` also
// reads `<material>::extras[in.instance_index]` = (rotation, life01, age, id as bits); with
// `ParticleMaterial::ATTRS` the extras are three `vec4`s per instance, `extras[3 * i + n]`, and
// `particle_extras` / `particle_attrs` unpack them.
//
// All the quad hooks take the 1x1 quad (`Rectangle::new(1.0, 1.0)`: `local_position` in
// [-0.5, 0.5]², +Y up) and keep its UV (`uv.x` left to right, `uv.y` from the top down, as for any
// Bevy mesh).
import bevy_prism::surface::{VertexInput, VertexOut, default_vertex};
import bevy_prism::instances::InstanceTransform;
import bevy_prism::scene;
import bevy_prism::math::quat_rotate;
import bevy_prism::particles::orient::face_velocity_quat;

// `extras[stride * i + 0]`.
struct ParticleExtras {
    rotation: f32,
    life01: f32,
    age: f32,
    id: u32,
}

// `extras[3 * i + 1]` and `extras[3 * i + 2]` (with `ParticleMaterial::ATTRS`). `group` is the
// layout's `mesh_index` (mesh renderer) or `ribbon_id` (ribbon renderer).
struct ParticleAttrs {
    velocity: vec3<f32>,
    frame: f32,
    axis: vec3<f32>,
    group: u32,
}

fn particle_extras(e: vec4<f32>) -> ParticleExtras {
    return ParticleExtras(e.x, e.y, e.z, bitcast<u32>(e.w));
}

fn particle_attrs(a: vec4<f32>, b: vec4<f32>) -> ParticleAttrs {
    return ParticleAttrs(a.xyz, a.w, b.xyz, bitcast<u32>(b.w));
}

fn safe_normalize(v: vec3<f32>, fallback: vec3<f32>) -> vec3<f32> {
    let l = length(v);
    if l < 1.0e-6 {
        return fallback;
    }
    return v / l;
}

// Billboard turned by `rotation` radians around the view axis.
fn billboard_rotated(in: VertexInput, inst: InstanceTransform, rotation: f32) -> VertexOut {
    var out = default_vertex(in);
    let right = scene::camera_right();
    let up = scene::camera_up();
    let s = inst.position_scale.w;
    let c = cos(rotation);
    let sn = sin(rotation);
    let lx = in.local_position.x * c - in.local_position.y * sn;
    let ly = in.local_position.x * sn + in.local_position.y * c;
    out.world_position = inst.position_scale.xyz + (right * lx + up * ly) * s;
    out.world_normal = -scene::camera_forward();
    out.world_tangent = vec4<f32>(right * c + up * sn, 1.0);
    return out;
}

fn billboard(in: VertexInput, inst: InstanceTransform) -> VertexOut {
    return billboard_rotated(in, inst, 0.0);
}

// Stretched billboard: the quad lies in the view plane and its +Y follows the particle's velocity as
// seen from the camera (the velocity's component along the view direction does not stretch it). Its
// length is `|v_view| * scale` clamped to [min_length, max_length] (and at least the particle's size:
// a resting particle is a disc, not a needle), its width the particle's size. With no velocity in
// the view plane the quad keeps the camera's up.
fn stretched(
    in: VertexInput,
    inst: InstanceTransform,
    velocity: vec3<f32>,
    scale: f32,
    min_length: f32,
    max_length: f32,
) -> VertexOut {
    var out = default_vertex(in);
    let fwd = scene::camera_forward();
    let v = velocity - fwd * dot(velocity, fwd);
    let speed = length(v);
    let size = inst.position_scale.w;
    let dir = safe_normalize(v, scene::camera_up());
    let side = safe_normalize(cross(fwd, dir), scene::camera_right());
    let len = max(clamp(speed * scale, min_length, max_length), size);
    out.world_position = inst.position_scale.xyz + dir * (in.local_position.y * len) + side * (in.local_position.x * size);
    out.world_normal = -fwd;
    out.world_tangent = vec4<f32>(side, 1.0);
    return out;
}

// The quad's plane for a normal `n` (any length; zero is +Y): tangent and bitangent, right-handed
// with `n` (tangent x bitangent = n), so the quad faces along `n`.
fn plane_basis(axis: vec3<f32>) -> array<vec3<f32>, 3> {
    let n = safe_normalize(axis, vec3<f32>(0.0, 1.0, 0.0));
    let a = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.99);
    let t = normalize(cross(a, n));
    let b = cross(n, t);
    return array<vec3<f32>, 3>(t, b, n);
}

// Oriented quad: lies in the plane whose normal is `axis` (shockwave rings, decals, sparks on a
// surface), turned by `rotation` radians inside it (counter-clockwise seen from `axis`).
fn oriented(in: VertexInput, inst: InstanceTransform, axis: vec3<f32>, rotation: f32) -> VertexOut {
    var out = default_vertex(in);
    let basis = plane_basis(axis);
    let c = cos(rotation);
    let s = sin(rotation);
    let t = basis[0] * c + basis[1] * s;
    let b = basis[1] * c - basis[0] * s;
    let size = inst.position_scale.w;
    out.world_position = inst.position_scale.xyz + (t * in.local_position.x + b * in.local_position.y) * size;
    out.world_normal = basis[2];
    out.world_tangent = vec4<f32>(t, 1.0);
    return out;
}

// Mesh particle: the instance's mesh scaled by `size`, with its +Y turned to `axis` and then spun by
// `rotation` radians around `axis` (tumbling debris: advance `rotation` in `update`).
fn mesh(in: VertexInput, inst: InstanceTransform, axis: vec3<f32>, rotation: f32) -> VertexOut {
    var out = default_vertex(in);
    let q = face_velocity_quat(axis, rotation);
    let size = inst.position_scale.w;
    out.world_position = inst.position_scale.xyz + quat_rotate(q, in.local_position) * size;
    out.world_normal = quat_rotate(q, in.local_normal);
    out.world_tangent = vec4<f32>(quat_rotate(q, in.local_tangent.xyz), in.local_tangent.w);
    return out;
}

// `mesh` for several meshes merged into one (`ParticleRender::meshes`): the merged mesh's vertex color
// holds the index of each vertex's piece in its red channel, and the particle draws the piece its
// `mesh_index` names (`group` of the attributes). The vertices of the other pieces collapse to the
// particle's center, so their triangles are degenerate and draw nothing.
fn mesh_group(in: VertexInput, inst: InstanceTransform, axis: vec3<f32>, rotation: f32, group: u32) -> VertexOut {
    var out = mesh(in, inst, axis, rotation);
    if u32(in.color.r + 0.5) != group {
        out.world_position = inst.position_scale.xyz;
    }
    return out;
}

// Ribbon segment from `p0` to `p1` (the previous and the current point of a ribbon), `w0` and `w1`
// wide. The quad's `local_position.x` picks the end (-0.5: p0, +0.5: p1), `.y` the side. `a` is the
// unit direction of the segment before this one and `b` the one of the segment after it (zero when
// there is none): the two segments that share a point give it the same tangent, so the strip has no
// cracks at the joins. `u0` and `u1` are the UVs along the length. The strip faces the camera.
// A segment that is not joined to anything (the first point of a ribbon) is drawn with `p0 = p1` and
// `w0 = w1 = 0`: it collapses to nothing.
//
// The joins are **mitered**: the strip's cross-section at a shared point is the bisector of the two
// segments, so its half-width is widened by 1 / cos(half the turn) to keep the strip's width
// constant through the turn (without it the strip pinches to a hairline where the direction changes
// sharply). The widening stops at `RIBBON_MITER_LIMIT` (a turn sharper than about 120 degrees
// pinches a little instead of growing a spike).
const RIBBON_MITER_LIMIT: f32 = 2.0;

fn ribbon(
    in: VertexInput,
    p0: vec3<f32>,
    p1: vec3<f32>,
    w0: f32,
    w1: f32,
    a: vec3<f32>,
    b: vec3<f32>,
    u0: f32,
    u1: f32,
) -> VertexOut {
    return ribbon_strip(in, p0, p1, w0, w1, a, b, u0, u1, false, vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 1.0, 0.0));
}

// A ribbon whose strip lies in a plane instead of facing the camera (a sword swipe, a skid mark, a
// shockwave trail on the ground): the strip's normal is the point's `axis` (`axis0` at `p0`, `axis1`
// at `p1`; the points of a ribbon share the previous one's, so the strips stay joined). Seen edge-on
// it is a line.
fn ribbon_flat(
    in: VertexInput,
    p0: vec3<f32>,
    p1: vec3<f32>,
    w0: f32,
    w1: f32,
    a: vec3<f32>,
    b: vec3<f32>,
    u0: f32,
    u1: f32,
    axis0: vec3<f32>,
    axis1: vec3<f32>,
) -> VertexOut {
    return ribbon_strip(in, p0, p1, w0, w1, a, b, u0, u1, true, axis0, axis1);
}

fn ribbon_strip(
    in: VertexInput,
    p0: vec3<f32>,
    p1: vec3<f32>,
    w0: f32,
    w1: f32,
    a: vec3<f32>,
    b: vec3<f32>,
    u0: f32,
    u1: f32,
    is_flat: bool,
    axis0: vec3<f32>,
    axis1: vec3<f32>,
) -> VertexOut {
    var out = default_vertex(in);
    let e = in.local_position.x + 0.5;
    let t = p1 - p0;
    let d = safe_normalize(t, scene::camera_up());
    let t0 = safe_normalize(d + a, d);
    let t1 = safe_normalize(d + b, d);
    let tangent = select(t0, t1, e > 0.5);
    let pos = mix(p0, p1, e);
    var facing = safe_normalize(scene::camera_position() - pos, -scene::camera_forward());
    if is_flat {
        facing = safe_normalize(mix(axis0, axis1, e), vec3<f32>(0.0, 1.0, 0.0));
    }
    let side = safe_normalize(cross(tangent, facing), scene::camera_right());
    // The segment's own side: the cross-section at a join is longer by the inverse of the cosine
    // between the two.
    let own = safe_normalize(cross(d, facing), side);
    let miter = 1.0 / max(dot(side, own), 1.0 / RIBBON_MITER_LIMIT);
    out.world_position = pos + side * (in.local_position.y * mix(w0, w1, e) * miter);
    out.world_normal = facing;
    out.world_tangent = vec4<f32>(tangent, 1.0);
    out.uv = vec2<f32>(mix(u0, u1, e), in.local_position.y + 0.5);
    return out;
}
