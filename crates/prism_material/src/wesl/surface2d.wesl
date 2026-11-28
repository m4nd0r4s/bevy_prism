// bevy_prism::surface2d — surface2d@1 contract (docs/phase-5-design.md §4.1).
//
// Stable Prism library, registered as `embedded://bevy_prism/surface2d.wesl` (feature
// `2d`). It imports NOTHING from Bevy: this is what the user's `surface2d()`/`vertex2d()` module
// imports. Always create `Surface2d`/`Vertex2dOut` via `default_surface2d()`/`default_vertex2d()`.
// No lighting (Bevy's 2D has no lights): output = vec4(color + emissive, alpha).

const SURFACE2D_CONTRACT_VERSION: u32 = 1u;

// Input of `surface2d()`: the fragment, in the 2D world.
struct Surface2dInput {
    world_position: vec2<f32>,
    uv: vec2<f32>,                // (0,0) without UV_0
    color: vec4<f32>,             // vertex color; (1,1,1,1) without one
    screen_uv: vec2<f32>,         // [0,1] in the viewport
    frag_coord: vec4<f32>,        // @builtin(position)
    instance_index: u32,          // the USER's instance index (plain 2D mesh → 0)
    tag: u32,                     // MeshTag (or the #[instance] slot)
    time: f32,                    // Bevy's globals.time
}

// Output of `surface2d()`.
struct Surface2d {
    color: vec3<f32>,
    alpha: f32,                   // used with blend = Masked/AlphaBlend; opaque writes 1
    emissive: vec3<f32>,          // added only (useful with 2D bloom)
    custom: vec4<f32>,            // free (reserved for tools)
}

// Opaque white.
fn default_surface2d() -> Surface2d {
    var s: Surface2d;
    s.color = vec3<f32>(1.0);
    s.alpha = 1.0;
    s.emissive = vec3<f32>(0.0);
    s.custom = vec4<f32>(0.0);
    return s;
}

// Input of `vertex2d()` (optional): the vertex in local space + the mesh matrix.
struct Vertex2dInput {
    local_position: vec3<f32>,
    uv: vec2<f32>,
    color: vec4<f32>,                  // vertex color; (1,1,1,1) without one
    world_from_local: mat4x4<f32>,
    instance_index: u32,               // same meaning as in Surface2dInput
    tag: u32,
    time: f32,
}

// Output of `vertex2d()`: in WORLD space (z = draw order, like the 2D Transform).
struct Vertex2dOut {
    world_position: vec3<f32>,
    uv: vec2<f32>,
}

fn local_to_world_2d(in: Vertex2dInput, p: vec3<f32>) -> vec3<f32> {
    return (in.world_from_local * vec4<f32>(p, 1.0)).xyz;
}

// What Bevy would do without a hook.
fn default_vertex2d(in: Vertex2dInput) -> Vertex2dOut {
    var o: Vertex2dOut;
    o.world_position = local_to_world_2d(in, in.local_position);
    o.uv = in.uv;
    return o;
}
