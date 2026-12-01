// bevy_prism::particles::shape — emitter shapes for spawn(). Each takes a `seed` and returns a
// `ShapeSample`: a position in the shape's local space (+Y up, at the origin) and the direction
// the shape emits in (a unit vector). Transform both with `in.world_from_local` to place them:
//
//   let s = cone(in.seed, 25.0, 0.2);
//   p.pos = (in.world_from_local * vec4<f32>(s.position, 1.0)).xyz;
//   p.vel = (in.world_from_local * vec4<f32>(s.direction, 0.0)).xyz * speed;
import bevy_prism::particles::random::{random, random_direction, random_in_disc};

const TAU: f32 = 6.28318530718;

struct ShapeSample {
    position: vec3<f32>,
    direction: vec3<f32>,
}

// A point at the origin, emitting in a random direction.
fn point(seed: u32) -> ShapeSample {
    return ShapeSample(vec3<f32>(0.0), random_direction(seed));
}

// A sphere of `radius`, emitting outward. `thickness` in [0, 1]: 0 = the surface only, 1 = the
// whole volume (uniform).
fn sphere(seed: u32, radius: f32, thickness: f32) -> ShapeSample {
    let d = random_direction(seed);
    let r = mix(1.0, pow(random(seed ^ 0x7f4a7c15u), 1.0 / 3.0), clamp(thickness, 0.0, 1.0));
    return ShapeSample(d * radius * r, d);
}

// The upper (+Y) half of `sphere`.
fn hemisphere(seed: u32, radius: f32, thickness: f32) -> ShapeSample {
    var s = sphere(seed, radius, thickness);
    s.position.y = abs(s.position.y);
    s.direction.y = abs(s.direction.y);
    return s;
}

// A cone opening along +Y from a disc of `radius` at the origin; `angle_deg` is the half-angle at
// which the particles spread (0 = parallel to +Y, 90 = across the disc's plane). The particle
// leaves outward from its position's azimuth.
fn cone(seed: u32, angle_deg: f32, radius: f32) -> ShapeSample {
    let a = random(seed) * TAU;
    let rn = sqrt(random(seed ^ 0x51u));
    let theta = radians(angle_deg) * sqrt(random(seed ^ 0xa3u));
    let radial = vec3<f32>(cos(a), 0.0, sin(a));
    let pos = radial * radius * rn;
    let dir = vec3<f32>(0.0, cos(theta), 0.0) + radial * sin(theta);
    return ShapeSample(pos, dir);
}

// A box of `half_extents`, filled (uniform), emitting along +Y.
fn box_volume(seed: u32, half_extents: vec3<f32>) -> ShapeSample {
    let u = vec3<f32>(random(seed), random(seed ^ 0x51u), random(seed ^ 0xa3u)) * 2.0 - 1.0;
    return ShapeSample(u * half_extents, vec3<f32>(0.0, 1.0, 0.0));
}

// The surface of a box of `half_extents` (uniform by area), emitting along the face's normal.
fn box_surface(seed: u32, half_extents: vec3<f32>) -> ShapeSample {
    // Face areas: x faces (±X) have area 4·hy·hz, and so on.
    let a = vec3<f32>(half_extents.y * half_extents.z, half_extents.x * half_extents.z, half_extents.x * half_extents.y);
    let total = 2.0 * (a.x + a.y + a.z);
    let pick = random(seed ^ 0xc2b2ae35u) * total;
    let sgn = select(-1.0, 1.0, random(seed ^ 0x85ebca6bu) < 0.5);
    let u = random(seed) * 2.0 - 1.0;
    let v = random(seed ^ 0x51u) * 2.0 - 1.0;
    var axis = 2u;
    if pick < 2.0 * a.x {
        axis = 0u;
    } else if pick < 2.0 * (a.x + a.y) {
        axis = 1u;
    }
    var n = vec3<f32>(0.0);
    var p = vec3<f32>(0.0);
    if axis == 0u {
        n.x = sgn;
        p = vec3<f32>(sgn * half_extents.x, u * half_extents.y, v * half_extents.z);
    } else if axis == 1u {
        n.y = sgn;
        p = vec3<f32>(u * half_extents.x, sgn * half_extents.y, v * half_extents.z);
    } else {
        n.z = sgn;
        p = vec3<f32>(u * half_extents.x, v * half_extents.y, sgn * half_extents.z);
    }
    return ShapeSample(p, n);
}

// The edge of a circle of `radius` in the XZ plane, emitting outward.
fn circle(seed: u32, radius: f32) -> ShapeSample {
    let a = random(seed) * TAU;
    let d = vec3<f32>(cos(a), 0.0, sin(a));
    return ShapeSample(d * radius, d);
}

// A filled disc of `radius` in the XZ plane, emitting along +Y.
fn disc(seed: u32, radius: f32) -> ShapeSample {
    return ShapeSample(random_in_disc(seed) * radius, vec3<f32>(0.0, 1.0, 0.0));
}

// The surface of a torus in the XZ plane (ring radius `major`, tube radius `minor`), emitting
// along the surface normal. Uniform in the two angles, not by area.
fn torus(seed: u32, major: f32, minor: f32) -> ShapeSample {
    let u = random(seed) * TAU;
    let v = random(seed ^ 0x51u) * TAU;
    let ring = vec3<f32>(cos(u), 0.0, sin(u));
    let n = ring * cos(v) + vec3<f32>(0.0, sin(v), 0.0);
    return ShapeSample(ring * major + n * minor, n);
}

// A segment from `a` to `b`, emitting along +Y.
fn line(seed: u32, a: vec3<f32>, b: vec3<f32>) -> ShapeSample {
    return ShapeSample(mix(a, b, random(seed)), vec3<f32>(0.0, 1.0, 0.0));
}
