// bevy_prism::particles::orient — rotations for particles. A billboard's `rotation` is an angle
// (radians) around the view axis; the quaternions (xyzw, like `bevy_prism::math`) are for the
// mesh renderers.
import bevy_prism::math::{quat_from_axis_angle, quat_mul};

/// `rotation` advanced by `rate` rad/s.
/// @node(category = "Particle Orient", name = "Spin", keywords = "rotation, angular velocity")
/// @param(rate, default = 1.0)
/// @stage(compute)
fn spin(rotation: f32, rate: f32, dt: f32) -> f32 {
    return rotation + rate * dt;
}

/// The billboard angle that points the quad's +Y along `vel` as seen in the view plane spanned by
/// `right` and `up` (the camera's, or any basis for a fixed view): 0 when `vel` points along `up`,
/// counter-clockwise positive.
/// @node(category = "Particle Orient", name = "Face Velocity Angle", keywords = "billboard, heading")
/// @stage(any)
fn face_velocity(vel: vec3<f32>, right: vec3<f32>, up: vec3<f32>) -> f32 {
    return atan2(-dot(vel, right), dot(vel, up));
}

/// The shortest-arc rotation that takes +Y to `axis` (any length; a zero axis is the identity).
/// @node(category = "Particle Orient", name = "Align To Axis", keywords = "quaternion, orientation")
/// @param(axis, default = (0.0, 1.0, 0.0))
/// @stage(any)
fn align_to_axis(axis: vec3<f32>) -> vec4<f32> {
    let len = length(axis);
    if len < 1.0e-6 {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let a = axis / len;
    let c = dot(vec3<f32>(0.0, 1.0, 0.0), a);
    if c < -0.999999 {
        // Opposite: a half turn about X.
        return vec4<f32>(1.0, 0.0, 0.0, 0.0);
    }
    return normalize(vec4<f32>(cross(vec3<f32>(0.0, 1.0, 0.0), a), 1.0 + c));
}

/// `align_to_axis(vel)`, then a turn of `roll` radians around the velocity.
/// @node(category = "Particle Orient", name = "Face Velocity Quaternion", keywords = "quaternion, orientation, heading")
/// @param(roll, default = 0.0)
/// @stage(any)
fn face_velocity_quat(vel: vec3<f32>, roll: f32) -> vec4<f32> {
    let q = align_to_axis(vel);
    let r = quat_from_axis_angle(vel, roll);
    // The roll happens around the velocity, after the alignment.
    return quat_mul(r, q);
}
