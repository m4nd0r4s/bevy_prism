// bevy_prism::particles::view — per-view tests the draw kernels use.

// Is a sphere (`xyz` center, `w` radius, world space) inside the view frustum of `clip_from_world`?
// A negative radius means "no bounds": always inside. The planes come from the rows of the matrix
// (Gribb-Hartmann); Bevy's perspective is reverse-Z with an infinite far plane (the far plane
// degenerates to `z >= 0`, which every point passes), and an orthographic view works the same.
fn sphere_in_view(clip_from_world: mat4x4<f32>, bounds: vec4<f32>) -> bool {
    if bounds.w < 0.0 {
        return true;
    }
    let m = clip_from_world;
    let r0 = vec4<f32>(m[0][0], m[1][0], m[2][0], m[3][0]);
    let r1 = vec4<f32>(m[0][1], m[1][1], m[2][1], m[3][1]);
    let r2 = vec4<f32>(m[0][2], m[1][2], m[2][2], m[3][2]);
    let r3 = vec4<f32>(m[0][3], m[1][3], m[2][3], m[3][3]);
    let c = vec4<f32>(bounds.xyz, 1.0);
    // Left, right, bottom, top, near (reverse-Z: z <= w).
    if dot(r3 + r0, c) < -bounds.w * length((r3 + r0).xyz) { return false; }
    if dot(r3 - r0, c) < -bounds.w * length((r3 - r0).xyz) { return false; }
    if dot(r3 + r1, c) < -bounds.w * length((r3 + r1).xyz) { return false; }
    if dot(r3 - r1, c) < -bounds.w * length((r3 - r1).xyz) { return false; }
    if dot(r3 - r2, c) < -bounds.w * length((r3 - r2).xyz) { return false; }
    // Far plane (`z >= 0`): a particle sphere behind it is beyond a finite far plane.
    if dot(r2, c) < -bounds.w * length(r2.xyz) { return false; }
    return true;
}
