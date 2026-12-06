// bevy_prism::particles::forces — velocity updates and accelerations for update(). The ones that
// take `dt` return the new velocity; the ones that do not return an acceleration (m/s²) to add as
// `q.vel += a * in.dt`. All are stable for any dt that the simulation uses (the kernel clamps dt
// to 1/30 s).
import bevy_prism::noise::perlin4;
import bevy_prism::particles::types::GpuForceField;

/// `vel` after `dt` seconds of the constant acceleration `g`.
/// @node(category = "Particle Forces", name = "Gravity", keywords = "acceleration, fall")
/// @param(g, default = (0.0, -9.81, 0.0))
/// @stage(compute)
fn gravity(vel: vec3<f32>, g: vec3<f32>, dt: f32) -> vec3<f32> {
    return vel + g * dt;
}

/// Exponential drag: the speed shrinks by e^-k per second, the same for any step size.
/// @node(category = "Particle Forces", name = "Drag", keywords = "air resistance, exponential")
/// @param(k, range = 0..10, default = 1.0)
/// @stage(compute)
fn drag(vel: vec3<f32>, k: f32, dt: f32) -> vec3<f32> {
    return vel * exp(-k * dt);
}

/// Drag proportional to the step: `vel * (1 - k * dt)`, clamped at zero. The cheap form of `drag`
/// for small `k * dt`.
/// @node(category = "Particle Forces", name = "Linear Drag", keywords = "air resistance, cheap")
/// @param(k, range = 0..10, default = 1.0)
/// @stage(compute)
fn linear_drag(vel: vec3<f32>, k: f32, dt: f32) -> vec3<f32> {
    return vel * max(1.0 - k * dt, 0.0);
}

/// Acceleration that swirls particles around the line through `center` along `axis`:
/// tangential, of size `strength` at distance `radius` from the axis, fading as the particle moves
/// away (1 / (1 + (d / radius)²)) and zero on the axis.
/// @node(category = "Particle Forces", name = "Vortex", keywords = "swirl, tornado")
/// @param(axis, default = (0.0, 1.0, 0.0))
/// @param(strength, default = 1.0)
/// @param(radius, default = 1.0)
/// @stage(compute)
fn vortex(pos: vec3<f32>, center: vec3<f32>, axis: vec3<f32>, strength: f32, radius: f32) -> vec3<f32> {
    let k = normalize(axis);
    let off = pos - center;
    let radial = off - k * dot(off, k);
    let d = length(radial);
    let r = max(radius, 1.0e-4);
    let falloff = 1.0 / (1.0 + (d / r) * (d / r));
    // Zero at d = 0: the tangent is undefined there, and scales with d / r near the axis.
    let tangent = cross(k, radial) / max(r, 1.0e-4);
    return tangent * strength * falloff * 2.0;
}

/// Acceleration toward `center` with Plummer softening: strength · d / (|d|² + s²)^1.5, where
/// `softening` keeps it finite at the center.
/// @node(category = "Particle Forces", name = "Attractor", keywords = "gravity well, pull")
/// @param(strength, default = 1.0)
/// @param(softening, default = 0.1)
/// @stage(compute)
fn attractor(pos: vec3<f32>, center: vec3<f32>, strength: f32, softening: f32) -> vec3<f32> {
    let d = center - pos;
    let r2 = dot(d, d) + softening * softening;
    return d * (strength / (r2 * sqrt(r2)));
}

/// Smooth random acceleration of size ~`strength`: three offset samples of 4D noise (position at
/// `frequency`, and time as the 4th axis). Not divergence-free: see `curl_noise`.
/// @node(category = "Particle Forces", name = "Turbulence", keywords = "noise force, wind")
/// @param(frequency, default = 1.0)
/// @param(strength, default = 1.0)
/// @stage(compute)
fn turbulence(pos: vec3<f32>, time: f32, frequency: f32, strength: f32) -> vec3<f32> {
    let p = pos * frequency;
    return vec3<f32>(
        perlin4(vec4<f32>(p, time)),
        perlin4(vec4<f32>(p + vec3<f32>(5.31, -3.77, 2.93), time)),
        perlin4(vec4<f32>(p + vec3<f32>(-4.19, 1.37, 6.53), time)),
    ) * strength;
}

// Offsets of the three components of the vector potential.
const CURL_O1: vec3<f32> = vec3<f32>(5.31, -3.77, 2.93);
const CURL_O2: vec3<f32> = vec3<f32>(-4.19, 1.37, 6.53);
const CURL_EPS: f32 = 0.05;

fn curl_potential(p: vec3<f32>, t: f32) -> vec3<f32> {
    return vec3<f32>(
        perlin4(vec4<f32>(p, t)),
        perlin4(vec4<f32>(p + CURL_O1, t)),
        perlin4(vec4<f32>(p + CURL_O2, t)),
    );
}

/// Divergence-free noise velocity field (the curl of a 4D-noise vector potential; the 4th axis is
/// `time`): particles swirl and never bunch up or spread out, which is what smoke and embers
/// want. Magnitude ~1 per unit of position frequency: scale the position for bigger eddies
/// (`curl_noise(pos * 0.5, time)`) and the result for strength.
/// @node(category = "Particle Forces", name = "Curl Noise Force", keywords = "flow, swirl, divergence free")
/// @stage(compute)
fn curl_noise(pos: vec3<f32>, time: f32) -> vec3<f32> {
    let e = CURL_EPS;
    let px = curl_potential(pos + vec3<f32>(e, 0.0, 0.0), time) - curl_potential(pos - vec3<f32>(e, 0.0, 0.0), time);
    let py = curl_potential(pos + vec3<f32>(0.0, e, 0.0), time) - curl_potential(pos - vec3<f32>(0.0, e, 0.0), time);
    let pz = curl_potential(pos + vec3<f32>(0.0, 0.0, e), time) - curl_potential(pos - vec3<f32>(0.0, 0.0, e), time);
    return vec3<f32>(py.z - pz.y, pz.x - px.z, px.y - py.x) / (2.0 * e);
}

// ---- World force fields (`ForceField` entities, see `prism_particles::world`) ----

// How much of a field's strength reaches `pos`: 1 inside `inner`, fading to 0 at `radius` by the
// field's falloff (`radius == 0`: everywhere, full strength). `falloff` is `types::falloff_kind`.
fn field_weight(f: GpuForceField, pos: vec3<f32>) -> f32 {
    if f.radius <= 0.0 && f.falloff != 3u {
        return 1.0;
    }
    let d = length(pos - f.center);
    if f.radius > 0.0 && d >= f.radius {
        return 0.0;
    }
    if f.falloff == 3u {
        // Inverse square from the reference distance `inner` (at least 0.1 m): 1 up to it.
        let r = max(f.inner, 0.1);
        let k = r / max(d, r);
        return k * k;
    }
    if d <= f.inner {
        return 1.0;
    }
    let t = clamp((d - f.inner) / max(f.radius - f.inner, 1.0e-4), 0.0, 1.0);
    switch f.falloff {
        case 1u: {
            return 1.0 - t;
        }
        case 2u: {
            return 1.0 - t * t * (3.0 - 2.0 * t);
        }
        default: {
            return 1.0;
        }
    }
}

// The acceleration (m/s²) of one force field on a particle at `pos` moving at `vel`, at `time`:
// a point field pulls toward (or pushes from) its center, a wind drags the particle toward its
// own velocity `dir * strength` (gusting with 4D noise in position and time), a vortex swirls it
// around its axis. Zero outside the field's radius.
fn field_acceleration(f: GpuForceField, pos: vec3<f32>, vel: vec3<f32>, time: f32) -> vec3<f32> {
    let w = field_weight(f, pos);
    if w <= 0.0 {
        return vec3<f32>(0.0);
    }
    switch f.kind {
        case 0u: {
            // `turbulence` is a point field's softening distance.
            let to = f.center - pos;
            let s = max(f.turbulence, 1.0e-3);
            return to / sqrt(dot(to, to) + s * s) * (f.strength * w);
        }
        case 1u: {
            // No turbulence: the noise's terms are all multiplied by zero, so skip its four 4D
            // evaluations (the most expensive part of a particle's update with a wind field).
            if f.turbulence == 0.0 {
                return (f.dir * max(f.strength, 0.0) - vel) * (f.coupling * w);
            }
            let q = vec4<f32>(pos * f.frequency, time * f.frequency * 2.0);
            let n = perlin4(q);
            let wob = vec3<f32>(
                perlin4(q + vec4<f32>(5.31, -3.77, 2.93, 1.1)),
                perlin4(q + vec4<f32>(-4.19, 1.37, 6.53, -2.3)),
                perlin4(q + vec4<f32>(2.61, 7.11, -5.07, 3.7)),
            );
            let speed = max(f.strength * (1.0 + f.turbulence * n), 0.0);
            let target_velocity = f.dir * speed + wob * (f.turbulence * f.strength * 0.4);
            return (target_velocity - vel) * (f.coupling * w);
        }
        default: {
            let off = pos - f.center;
            let radial = off - f.dir * dot(off, f.dir);
            let d = length(radial);
            if d < 1.0e-4 {
                return vec3<f32>(0.0);
            }
            let tangent = cross(f.dir, radial) / d;
            let ramp = clamp(d * 2.0, 0.0, 1.0);
            return (tangent * ramp - radial / d * f.inward) * (f.strength * w);
        }
    }
}
