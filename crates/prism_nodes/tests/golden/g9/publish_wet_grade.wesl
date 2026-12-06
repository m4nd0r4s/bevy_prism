// Published from materials/lib/wet_grade.pgraph. This file is yours now; it no longer follows the graph.

struct WetGradeOut {
    base: vec3<f32>,
    roughness: f32,
}

/// Wet Grade: published from the `wet_grade` subgraph.
/// @node(category = "Subgraphs", name = "Wet Grade")
fn wet_grade(base: vec3<f32>, roughness: f32, wet: f32, moss: f32) -> WetGradeOut {
    var o: WetGradeOut;
    o.base = base * mix(1.0, mix(0.4, 0.75, moss), wet);
    o.roughness = mix(roughness, mix(0.1, 0.45, moss), wet);
    return o;
}
