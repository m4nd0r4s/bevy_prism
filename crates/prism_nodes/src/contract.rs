//! The `surface@1` and `light@1` target descriptors (proposal §3.4): the fields of the contract's
//! structs, in the order the compiler schedules and emits them. `docs/surface-contract.md` is the source of
//! truth; a test in `prism_asset` compares these tables with `surface.wesl`.

use crate::ty::Ty;

/// `SurfaceInput`, the input of `surface()`.
pub const SURFACE_INPUT: &[(&str, Ty)] = &[
    ("world_position", Ty::VEC3),
    ("world_normal", Ty::VEC3),
    ("world_tangent", Ty::VEC4),
    ("uv", Ty::VEC2),
    ("uv_b", Ty::VEC2),
    ("color", Ty::VEC4),
    ("view_dir", Ty::VEC3),
    ("screen_uv", Ty::VEC2),
    ("frag_coord", Ty::VEC4),
    ("is_front_facing", Ty::BOOL),
    ("instance_index", Ty::U32),
    ("tag", Ty::U32),
    ("time", Ty::F32),
];

/// `VertexInput`, the input of `vertex()`.
pub const VERTEX_INPUT: &[(&str, Ty)] = &[
    ("local_position", Ty::VEC3),
    ("local_normal", Ty::VEC3),
    ("local_tangent", Ty::VEC4),
    ("uv", Ty::VEC2),
    ("uv_b", Ty::VEC2),
    ("color", Ty::VEC4),
    ("world_from_local", Ty::Mat(4)),
    ("normal_from_local", Ty::Mat(3)),
    ("instance_index", Ty::U32),
    ("tag", Ty::U32),
    ("time", Ty::F32),
];

/// `Surface`, the output of `surface()`, in field order (the schedule order). `normal_space` is a
/// setting, not a port.
pub const SURFACE_OUTPUT: &[(&str, Ty)] = &[
    ("base_color", Ty::VEC3),
    ("alpha", Ty::F32),
    ("metallic", Ty::F32),
    ("roughness", Ty::F32),
    ("reflectance", Ty::F32),
    ("normal", Ty::VEC3),
    ("emissive", Ty::VEC3),
    ("occlusion", Ty::F32),
    ("clearcoat", Ty::F32),
    ("clearcoat_roughness", Ty::F32),
    ("anisotropy", Ty::F32),
    ("anisotropy_dir", Ty::VEC2),
    ("transmission", Ty::F32),
    ("thickness", Ty::F32),
    ("ior", Ty::F32),
    ("subsurface", Ty::F32),
    ("custom", Ty::VEC4),
];

/// `VertexOut`, the output of `vertex()` (world space), in field order.
pub const VERTEX_OUTPUT: &[(&str, Ty)] = &[
    ("world_position", Ty::VEC3),
    ("world_normal", Ty::VEC3),
    ("world_tangent", Ty::VEC4),
    ("uv", Ty::VEC2),
    ("uv_b", Ty::VEC2),
    ("color", Ty::VEC4),
];

/// `LightInput` (`light@1`), the `l` of `light()`: the fields `LightInput("..")` reads. `index` is
/// opaque (only the `light_std` helpers use it) and is not a node field.
pub const LIGHT_INPUT: &[(&str, Ty)] = &[
    ("kind", Ty::U32),
    ("L", Ty::VEC3),
    ("radiance", Ty::VEC3),
    ("shadow", Ty::F32),
    ("N", Ty::VEC3),
    ("V", Ty::VEC3),
    ("world_position", Ty::VEC3),
];

/// `AmbientInput` (`light@1`), the `a` of `ambient()`: the fields `AmbientInput("..")` reads.
pub const AMBIENT_INPUT: &[(&str, Ty)] = &[
    ("N", Ty::VEC3),
    ("V", Ty::VEC3),
    ("world_position", Ty::VEC3),
    ("diffuse_occlusion", Ty::VEC3),
    ("specular_occlusion", Ty::F32),
    ("screen_uv", Ty::VEC2),
];

/// `PostInput` (`bevy_prism::post`), the input of `post()`. `color` is the image before this
/// effect at the pixel.
pub const POST_INPUT: &[(&str, Ty)] = &[
    ("uv", Ty::VEC2),
    ("frag_coord", Ty::VEC4),
    ("color", Ty::VEC4),
    ("size", Ty::VEC2),
    ("time", Ty::F32),
];

/// The `Surface`-free output of `post()`: the color of the pixel.
pub const POST_OUTPUT: &[(&str, Ty)] = &[("color", Ty::VEC4)];

/// `SpawnInput`, the input of `spawn()` (the layout's module). `particle`, `parent` and `instance`
/// are structs (no port form): `Attribute(..)` reads `particle`. `life01` is not a field but
/// `life01(in.particle)`, the layout's helper.
pub const SPAWN_INPUT: &[(&str, Ty)] = &[
    ("index", Ty::U32),
    ("seed", Ty::U32),
    ("time", Ty::F32),
    ("dt", Ty::F32),
    ("origin", Ty::VEC3),
    ("world_from_local", Ty::Mat(4)),
    ("from_event", Ty::BOOL),
    ("emit_position", Ty::VEC3),
    ("emit_normal", Ty::VEC3),
    ("emit_user", Ty::U32),
    ("spawn_t", Ty::F32),
    ("life01", Ty::F32),
];

/// `UpdateInput`, the input of `update()`. `life01` is `life01(p)`.
pub const UPDATE_INPUT: &[(&str, Ty)] = &[
    ("index", Ty::U32),
    ("seed", Ty::U32),
    ("time", Ty::F32),
    ("dt", Ty::F32),
    ("origin", Ty::VEC3),
    ("slot", Ty::U32),
    ("life01", Ty::F32),
];

/// The stable shader defs of the contract (§3 of `surface-contract.md`) that `StaticSwitch` may
/// name besides the material's variants and `HAS_<TEXTURE>`.
pub const STABLE_DEFS: &[&str] = &[
    "PRISM_FORWARD",
    "PRISM_DEFERRED",
    "PRISM_PREPASS",
    "PRISM_OIT",
    "PRISM_GPU_INSTANCES",
];

/// At most this many varyings (locations 10 to 15).
pub const MAX_VARYINGS: usize = 6;

/// The type of `name` in `table`.
pub fn field(table: &[(&'static str, Ty)], name: &str) -> Option<Ty> {
    table.iter().find(|(n, _)| *n == name).map(|(_, t)| *t)
}

/// The names of `table`.
pub fn names(table: &[(&'static str, Ty)]) -> Vec<&'static str> {
    table.iter().map(|(n, _)| *n).collect()
}
