// A library node of the `dissolve` showcase (prism-cdw.8): the scalar field a dissolve is a threshold of.
// The dissolve material (`materials/dissolve/dissolve.pgraph`) calls it as a node, and the embers that
// leave the object (`vfx/dissolve_embers.wesl`) import the very same function, so the glowing edge of
// the material and the places the embers are born at are the same set of points by construction.
import bevy_prism::noise::fbm3;

/// The dissolve field at a point of the object (its local space): fractal noise, biased by height so
/// the edge sweeps up the object instead of eating it everywhere at once. About 0..1; a point is
/// gone when this is below the threshold.
/// @node(category = "Showcase", name = "Dissolve Field", keywords = "dissolve, burn, threshold, edge")
/// @param(scale, range = 0.2..6, default = 1.6)
/// @param(seed, range = 0..10, default = 1.0)
/// @param(extent, range = 0.2..4, default = 1.2)
/// @stage(any)
fn dissolve_field(p: vec3<f32>, scale: f32, seed: f32, extent: f32) -> f32 {
    let n = fbm3(p * scale + vec3<f32>(seed * 1.7, seed * 3.1, seed * 2.3), 4, 2.0, 0.5);
    let n01 = saturate(n * 0.7 + 0.5);
    let h = saturate(p.y / (2.0 * extent) + 0.5);
    return 0.65 * n01 + 0.35 * h;
}
