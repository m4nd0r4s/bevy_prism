// bevy_prism::particles::forces — velocity updates and accelerations for update(). The ones that
// take `dt` return the new velocity; the ones that do not return an acceleration (m/s²) to add as
// `q.vel += a * in.dt`. All are stable for any dt that the simulation uses (the kernel clamps dt
// to 1/30 s).
import bevy_prism::noise::perlin4;

// `vel` after `dt` seconds of the constant acceleration `g`.
fn gravity(vel: vec3<f32>, g: vec3<f32>, dt: f32) -> vec3<f32> {
    return vel + g * dt;
}

// Exponential drag: the speed shrinks by e^-k per second, the same for any step size.
fn drag(vel: vec3<f32>, k: f32, dt: f32) -> vec3<f32> {
    return vel * exp(-k * dt);
}

// Drag proportional to the step: `vel * (1 - k * dt)`, clamped at zero. The cheap form of `drag`
// for small `k * dt`.
fn linear_drag(vel: vec3<f32>, k: f32, dt: f32) -> vec3<f32> {
    return vel * max(1.0 - k * dt, 0.0);
}

// Acceleration that swirls particles around the line through `center` along `axis`:
// tangential, of size `strength` at distance `radius` from the axis, fading as the particle moves
// away (1 / (1 + (d / radius)²)) and zero on the axis.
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

// Acceleration toward `center` with Plummer softening: strength · d / (|d|² + s²)^1.5, where
// `softening` keeps it finite at the center.
fn attractor(pos: vec3<f32>, center: vec3<f32>, strength: f32, softening: f32) -> vec3<f32> {
    let d = center - pos;
    let r2 = dot(d, d) + softening * softening;
    return d * (strength / (r2 * sqrt(r2)));
}

// Smooth random acceleration of size ~`strength`: three offset samples of 4D noise (position at
// `frequency`, and time as the 4th axis). Not divergence-free: see `curl_noise`.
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

// Divergence-free noise velocity field (the curl of a 4D-noise vector potential; the 4th axis is
// `time`): particles swirl and never bunch up or spread out, which is what smoke and embers
// want. Magnitude ~1 per unit of position frequency: scale the position for bigger eddies
// (`curl_noise(pos * 0.5, time)`) and the result for strength.
fn curl_noise(pos: vec3<f32>, time: f32) -> vec3<f32> {
    let e = CURL_EPS;
    let px = curl_potential(pos + vec3<f32>(e, 0.0, 0.0), time) - curl_potential(pos - vec3<f32>(e, 0.0, 0.0), time);
    let py = curl_potential(pos + vec3<f32>(0.0, e, 0.0), time) - curl_potential(pos - vec3<f32>(0.0, e, 0.0), time);
    let pz = curl_potential(pos + vec3<f32>(0.0, 0.0, e), time) - curl_potential(pos - vec3<f32>(0.0, 0.0, e), time);
    return vec3<f32>(py.z - pz.y, pz.x - px.z, px.y - py.x) / (2.0 * e);
}
