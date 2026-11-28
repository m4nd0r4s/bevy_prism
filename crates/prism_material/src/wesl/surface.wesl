// bevy_prism::surface — surface@1 contract (docs/surface-contract.md).
//
// Stable Prism library, registered as `embedded://bevy_prism/surface.wesl`.
// It imports NOTHING from Bevy: this is what the user's `surface()`/`vertex()` module imports.
// Rule for the user: always create `Surface`/`VertexOut` via `default_surface()`/
// `default_vertex()`; literal constructors are not supported and break between minors (§2.4).

const SURFACE_CONTRACT_VERSION: u32 = 1u;

// Space of `Surface.normal`.
const NORMAL_SPACE_TANGENT: u32 = 0u;   // default: tangent-space normal map, (0,0,1) = no perturbation
const NORMAL_SPACE_WORLD: u32 = 1u;

// Input of `surface()`: the fragment, in world space.
struct SurfaceInput {
    world_position: vec3<f32>,
    world_normal: vec3<f32>,      // geometric, normalized, already corrected for double-sided/back face
    world_tangent: vec4<f32>,     // (1,0,0,1) without tangents
    uv: vec2<f32>,                // (0,0) without UV_0
    uv_b: vec2<f32>,              // = uv without UV_1
    color: vec4<f32>,             // (1,1,1,1) without vertex color
    view_dir: vec3<f32>,          // from the fragment to the camera (Bevy's V)
    screen_uv: vec2<f32>,         // [0,1] in the viewport
    frag_coord: vec4<f32>,        // @builtin(position)
    is_front_facing: bool,
    instance_index: u32,          // the USER's instance index: GpuInstances → instance; plain mesh → 0
    tag: u32,                     // MeshTag (or the #[instance] slot)
    time: f32,                    // Bevy's globals.time
}

// Output of `surface()`: PBR parameters (same semantics as StandardMaterial).
struct Surface {
    base_color: vec3<f32>,
    alpha: f32,
    metallic: f32,
    roughness: f32,               // perceptual
    reflectance: f32,
    normal: vec3<f32>,
    normal_space: u32,
    emissive: vec3<f32>,
    occlusion: f32,
    clearcoat: f32,               // feature `clearcoat`
    clearcoat_roughness: f32,
    anisotropy: f32,              // feature `anisotropy`
    anisotropy_dir: vec2<f32>,
    transmission: f32,            // feature `transmission`
    thickness: f32,
    ior: f32,
    subsurface: f32,              // feature `subsurface` (= diffuse transmission)
    custom: vec4<f32>,            // free: read by light() (Phase 5) and by the inspector; ignored by Lit
}

// Same defaults as StandardMaterial (pbr_types::standard_material_new, Bevy 0.20.1).
fn default_surface() -> Surface {
    var s: Surface;
    s.base_color = vec3<f32>(1.0);
    s.alpha = 1.0;
    s.metallic = 0.0;
    s.roughness = 0.5;
    s.reflectance = 0.5;
    s.normal = vec3<f32>(0.0, 0.0, 1.0);
    s.normal_space = NORMAL_SPACE_TANGENT;
    s.emissive = vec3<f32>(0.0);
    s.occlusion = 1.0;
    s.clearcoat = 0.0;
    s.clearcoat_roughness = 0.5;
    s.anisotropy = 0.0;
    s.anisotropy_dir = vec2<f32>(1.0, 0.0);
    s.transmission = 0.0;
    s.thickness = 0.0;
    s.ior = 1.5;
    s.subsurface = 0.0;
    s.custom = vec4<f32>(0.0);
    return s;
}

// Input of `vertex()`: the vertex in local space + the mesh matrices.
struct VertexInput {
    local_position: vec3<f32>,
    local_normal: vec3<f32>,      // (0,1,0) if the mesh has no normals
    local_tangent: vec4<f32>,     // (1,0,0,1) without tangents
    uv: vec2<f32>,
    uv_b: vec2<f32>,
    color: vec4<f32>,
    world_from_local: mat4x4<f32>,     // already skinned, if applicable
    normal_from_local: mat3x3<f32>,    // inverse-transpose (with non-uniform scale)
    instance_index: u32,               // same meaning as in SurfaceInput
    tag: u32,
    time: f32,                         // in the motion-vector prepass: previous frame's time
}

// Output of `vertex()`: in WORLD space.
struct VertexOut {
    world_position: vec3<f32>,
    world_normal: vec3<f32>,
    world_tangent: vec4<f32>,
    uv: vec2<f32>,
    uv_b: vec2<f32>,
    color: vec4<f32>,
}

fn local_to_world(in: VertexInput, p: vec3<f32>) -> vec3<f32> {
    return (in.world_from_local * vec4<f32>(p, 1.0)).xyz;
}

// Normal local → world (normalized; a zero normal stays zero, as in Bevy).
fn local_to_world_normal(in: VertexInput, n: vec3<f32>) -> vec3<f32> {
    if all(n == vec3<f32>(0.0)) {
        return n;
    }
    return normalize(in.normal_from_local * n);
}

// Tangent local → world (w preserved; the determinant sign is applied by the template).
fn local_to_world_tangent(in: VertexInput, t: vec4<f32>) -> vec4<f32> {
    if all(t == vec4<f32>(0.0)) {
        return t;
    }
    let m = mat3x3<f32>(in.world_from_local[0].xyz, in.world_from_local[1].xyz, in.world_from_local[2].xyz);
    return vec4<f32>(normalize(m * t.xyz), t.w);
}

// Transforms local → world with the input's matrices (what Bevy would do without a hook).
fn default_vertex(in: VertexInput) -> VertexOut {
    var o: VertexOut;
    o.world_position = local_to_world(in, in.local_position);
    o.world_normal = local_to_world_normal(in, in.local_normal);
    o.world_tangent = local_to_world_tangent(in, in.local_tangent);
    o.uv = in.uv;
    o.uv_b = in.uv_b;
    o.color = in.color;
    return o;
}
