// bevy_prism::particles::math — small helpers for particle updates. Scene math for kernels
// (projection, depth) is `bevy_prism::scene::math`; noise is `bevy_prism::noise`.
import bevy_prism::color::hsv_to_rgb as color_hsv_to_rgb;

/// Maps `x` from [a0, a1] to [b0, b1] (not clamped).
/// @node(category = "Particle Math", name = "Remap", keywords = "range, map")
/// @param(a0, default = 0.0)
/// @param(a1, default = 1.0)
/// @param(b0, default = 0.0)
/// @param(b1, default = 1.0)
/// @stage(any)
fn remap(x: f32, a0: f32, a1: f32, b0: f32, b1: f32) -> f32 {
    return b0 + (x - a0) * (b1 - b0) / (a1 - a0);
}

/// Maps `x` from [a0, a1] to [b0, b1], clamped to the output range.
/// @node(category = "Particle Math", name = "Remap Clamped", keywords = "range, map, clamp")
/// @param(a0, default = 0.0)
/// @param(a1, default = 1.0)
/// @param(b0, default = 0.0)
/// @param(b1, default = 1.0)
/// @stage(any)
fn remap_clamped(x: f32, a0: f32, a1: f32, b0: f32, b1: f32) -> f32 {
    let t = clamp((x - a0) / (a1 - a0), 0.0, 1.0);
    return mix(b0, b1, t);
}

/// @node(category = "Particle Math", name = "Saturate", keywords = "clamp, 0-1")
/// @stage(any)
fn saturate(x: f32) -> f32 {
    return clamp(x, 0.0, 1.0);
}

/// Moves `current` toward `target` with exponential smoothing: frame-rate independent (the same
/// result for one step of 2*dt and two of dt). `rate` is 1/s: the gap shrinks by e^-rate per
/// second.
/// @node(category = "Particle Math", name = "Smooth Damp", keywords = "ease, follow, spring")
/// @param(rate, default = 5.0)
/// @stage(any)
fn smooth_damp(current: f32, goal: f32, rate: f32, dt: f32) -> f32 {
    return goal + (current - goal) * exp(-rate * dt);
}

/// @node(category = "Particle Math", name = "Smooth Damp 3D", keywords = "ease, follow, spring")
/// @param(rate, default = 5.0)
/// @stage(any)
fn smooth_damp3(current: vec3<f32>, goal: vec3<f32>, rate: f32, dt: f32) -> vec3<f32> {
    return goal + (current - goal) * exp(-rate * dt);
}

/// Hue, saturation, value in [0, 1] → linear-ish RGB (the same as `bevy_prism::color`).
/// @node(category = "Particle Math", name = "HSV To RGB", keywords = "hue, convert")
/// @stage(any)
fn hsv_to_rgb(hsv: vec3<f32>) -> vec3<f32> {
    return color_hsv_to_rgb(hsv);
}

/// Rotates `v` around the unit vector `axis` by `angle` radians (Rodrigues).
/// @node(category = "Particle Math", name = "Rotate Around Axis", keywords = "rodrigues, rotation")
/// @param(axis, default = (0.0, 1.0, 0.0))
/// @stage(any)
fn rotate_around_axis(v: vec3<f32>, axis: vec3<f32>, angle: f32) -> vec3<f32> {
    let k = normalize(axis);
    let c = cos(angle);
    let s = sin(angle);
    return v * c + cross(k, v) * s + k * dot(k, v) * (1.0 - c);
}
