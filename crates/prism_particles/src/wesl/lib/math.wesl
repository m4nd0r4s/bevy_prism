// bevy_prism::particles::math — small helpers for particle updates. Scene math for kernels
// (projection, depth) is `bevy_prism::scene::math`; noise is `bevy_prism::noise`.
import bevy_prism::color::hsv_to_rgb as color_hsv_to_rgb;

// Maps `x` from [a0, a1] to [b0, b1] (not clamped).
fn remap(x: f32, a0: f32, a1: f32, b0: f32, b1: f32) -> f32 {
    return b0 + (x - a0) * (b1 - b0) / (a1 - a0);
}

// Maps `x` from [a0, a1] to [b0, b1], clamped to the output range.
fn remap_clamped(x: f32, a0: f32, a1: f32, b0: f32, b1: f32) -> f32 {
    let t = clamp((x - a0) / (a1 - a0), 0.0, 1.0);
    return mix(b0, b1, t);
}

fn saturate(x: f32) -> f32 {
    return clamp(x, 0.0, 1.0);
}

// Moves `current` toward `target` with exponential smoothing: frame-rate independent (the same
// result for one step of 2*dt and two of dt). `rate` is 1/s: the gap shrinks by e^-rate per
// second.
fn smooth_damp(current: f32, target: f32, rate: f32, dt: f32) -> f32 {
    return target + (current - target) * exp(-rate * dt);
}

fn smooth_damp3(current: vec3<f32>, target: vec3<f32>, rate: f32, dt: f32) -> vec3<f32> {
    return target + (current - target) * exp(-rate * dt);
}

// Hue, saturation, value in [0, 1] → linear-ish RGB (the same as `bevy_prism::color`).
fn hsv_to_rgb(hsv: vec3<f32>) -> vec3<f32> {
    return color_hsv_to_rgb(hsv);
}

// Rotates `v` around the unit vector `axis` by `angle` radians (Rodrigues).
fn rotate_around_axis(v: vec3<f32>, axis: vec3<f32>, angle: f32) -> vec3<f32> {
    let k = normalize(axis);
    let c = cos(angle);
    let s = sin(angle);
    return v * c + cross(k, v) * s + k * dot(k, v) * (1.0 - c);
}
