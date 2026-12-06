// Exported from materials/graph_toon/lights/toon.pgraph. This file is yours now; it no longer follows the graph.
// A snippet, not a file Prism compiles: paste what you need into your project.
//
// A `Light` graph is not a material: the file holds `light()` (and `ambient()`) of the
// `light@1` contract, reading the params of the material that uses it. Paste them into the
// user module of a material whose derive says `model = Custom`, and give that material
// the fields below.
// (The functions read `prism_generated::toon_light`: rename it to the material's module.)

//     #[param(range = 1.0..=8.0)]
//     bands: f32,
//     #[param(range = 0.0..=0.5)]
//     softness: f32,
//
//     #[material(shader = "your_material.wesl", model = Custom)]
