# Surface materials: from the first `surface()` to 1-million-blade grass

This guide shows how to write materials with Prism. You write a `surface()` function in WESL and a Rust struct with `#[derive(SurfaceMaterial)]`. The rest is generated: the bindings, forward, deferred, prepass, shadows and OIT. The guide starts with a single-color material and ends with the [`rock.rs`](../../crates/bevy_prism/examples/rock.rs), [`water.rs`](../../crates/bevy_prism/examples/water.rs) and [`grass.rs`](../../crates/bevy_prism/examples/grass.rs) examples.

| `rock` | `water` |
|---|---|
| ![rock](../img/phase-3/rock.jpg) | ![water](../img/phase-3/water.jpg) |

![grass](../img/phase-3/grass.jpg)

> Baseline: Bevy **0.20.1** and Prism 0.5.0 (Phase 3, surface materials; Phase 4, file-based materials; Phase 5, full `bevy_prism::scene` and custom lighting). The `bevy_prism::surface@1` contract is stable within 1.x. The rest of the API may still change before 1.0. Deviations are recorded in [`docs/phase-3-design.md`](../phase-3-design.md) and in `CHANGELOG.md`. The full contract is in [`docs/surface-contract.md`](../surface-contract.md). Not sure which derive you need? See [choosing a contract](contracts.md).

This guide assumes the [first kernel](first-kernel.md) (the `Cargo.toml`, `#[gpu_type]`, kernels). Sections 9 and 10 use [advanced compute](advanced-compute.md) (`#[view]`, `GpuInstances`).

## 1. The first material

```rust
use bevy::prelude::*;
use bevy_prism::prelude::*;

#[derive(SurfaceMaterial, Asset, TypePath, Clone)]
#[material(shader = "materials/paint.wesl")]
struct Paint {
    #[param] color: LinearRgba,
    #[param] roughness: f32,
}

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, PrismPlugins))
        .add_surface_material::<Paint>()          // after DefaultPlugins
        .add_systems(Startup, setup)
        .run();
}

fn setup(mut commands: Commands, mut meshes: ResMut<Assets<Mesh>>, mut paints: ResMut<Assets<Paint>>) {
    commands.spawn((
        Mesh3d(meshes.add(Sphere::new(1.0))),
        MeshMaterial3d(paints.add(Paint { color: LinearRgba::rgb(0.8, 0.2, 0.1), roughness: 0.4 })),
    ));
    // + a light and a Camera3d
}
```

```wesl
// assets/materials/paint.wesl
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::paint;      // generated from the struct: params, textures, buffers

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = paint::params.color.rgb;
    s.roughness = paint::params.roughness;
    return s;
}
```

- The material is an ordinary `MeshMaterial3d`: it takes part in Bevy's batching, shadows, prepass, SSAO, deferred and OIT.
- The generated module is called `prism_generated::<name>`, with the type's name in `snake_case` (`Paint` → `paint`). For a different name, use `#[material(name = "x")]`. The `#[param]`s live in `<name>::params` (a uniform). Prism mirrors the module into `target/prism/wesl/` for the editor.
- Always create `Surface` via `default_surface()`. The defaults are those of `StandardMaterial`, and new fields in a 1.x release won't break your shader.

## 2. The `surface@1` contract

`SurfaceInput` is the fragment in world space:

| Field | Contents |
|---|---|
| `world_position`, `world_normal`, `world_tangent` | geometry (the normal already corrected for double-sided) |
| `uv`, `uv_b`, `color` | mesh attributes (`(0,0)`/white when missing) |
| `view_dir`, `screen_uv`, `frag_coord`, `is_front_facing` | camera and screen |
| `instance_index`, `tag` | `GpuInstances` instance (§9) and `MeshTag`/`#[instance]` slot (§7) |
| `time` | Bevy's time |

`Surface` has the PBR parameters with `StandardMaterial` semantics: `base_color`, `alpha`, `metallic`, `roughness` (perceptual), `reflectance`, `normal` + `normal_space`, `emissive`, `occlusion`, the features (`clearcoat`, `anisotropy`, `transmission`/`thickness`/`ior`, `subsurface`) and `custom`.

`normal` is in tangent space by default (`(0,0,1)` = no perturbation). To return a world-space normal, like the triplanar one, use `s.normal_space = NORMAL_SPACE_WORLD`.

## 3. Textures

```rust
#[texture] albedo: Handle<Image>,
#[texture(normal_map)] normal: Option<Handle<Image>>,   // None → HAS_NORMAL off
```

Each `#[texture]` generates `<name>::albedo` and `<name>::albedo_sampler`. With `Option`, the binding always exists (Bevy binds the `FallbackImage`). The `HAS_<FIELD>` def tells the shader whether there is an image:

```wesl
@if(HAS_NORMAL) {
    n = triplanar_normal(rock::normal, rock::normal_sampler, p, in.world_normal, 4.0);
}
```

A texture can come from a kernel: `GpuAssets::storage_texture_2d` gives a `GpuTexture` that a kernel writes (`#[storage_texture(write, ..)]`) and a material samples (`#[texture]` with its `Handle<Image>`). The graph puts the kernel before the material. That's how `rock` paints its three textures (albedo, normal map and moss), once, with `RunOnce`. The sampler comes from the `Image`: to tile the texture, swap the image's `sampler` right after creating it (see `repeat_sampler` in `rock.rs`).

## 4. Variants: `#[variant]`

```rust
#[variant] triplanar: bool,      // def TRIPLANAR
#[variant] mossy: bool,          // def MOSSY
```

Each combination of variants is its own pipeline, specialized and cached. The shader uses `@if`:

```wesl
@if(TRIPLANAR) {
    base = triplanar_sample(rock::albedo, rock::albedo_sampler, p, in.world_normal, 4.0).rgb;
}
@if(!TRIPLANAR) {
    base = textureSample(rock::albedo, rock::albedo_sampler, in.uv * rock::params.scale).rgb;
}
```

The accepted types are `bool`, `u32` and `GpuType` enums (`#[repr(u32)]`). Use variants for what changes the code. For what only changes values, use `#[param]`: materials with the same defs share the pipeline. In `rock`, the rocks with and without moss are two assets of the same type with a different `mossy`. The ground uses `triplanar: false`.

## 5. Render state and models

```rust
#[material(
    shader = "materials/x.wesl",
    model = Lit,                     // Lit | Unlit (color = base_color + emissive) | Custom | Toon | Foliage | Cloth
    blend = Opaque,                  // Opaque | Masked(0.5) | AlphaBlend | Premultiplied | Additive | Multiply | AlphaToCoverage
    cull = Back, double_sided = false,
    prepass = true, shadows = true,  // per type
    features(clearcoat, transmission, subsurface),   // enables the PBR paths (cost)
)]
```

`Custom` replaces the PBR lighting with your module's `light()`/`ambient()`, and `Toon`, `Foliage` and `Cloth` are built-in shading models based on the same idea: see the [lighting](lighting.md) guide. Features only apply when enabled: `s.transmission` without `features(transmission)` is ignored. Specular transmission (water, glass) also requires the camera to have `ScreenSpaceTransmission`. Without it, Bevy only refracts the environment map, and the water comes out dark (§10).

## 6. `vertex()` and `Varyings`

An `fn vertex` in the same module is called in **every** pass (main, prepass, shadows, deferred and motion vectors), and the shadow follows the displaced geometry.

```wesl
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex};

fn vertex(in: VertexInput) -> VertexOut {
    var out = default_vertex(in);                  // local → world, as Bevy would do it
    out.world_position.y += sin(out.world_position.x + in.time) * 0.1;
    return out;
}
```

To pass data from the vertex to the fragment, declare `struct Varyings` (up to 6 scalar/vector fields; integers are `flat`) and use the pointer signatures:

```wesl
struct Varyings { height01: f32, tint: f32 }

fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut { (*v).height01 = in.local_position.y; ... }
fn surface(in: SurfaceInput, v: Varyings) -> Surface { ... v.height01 ... }
```

The water ([`water.wesl`](../../crates/bevy_prism/assets/materials/water.wesl)) sums three waves in `vertex()` and computes the analytic normal from the partial derivatives.

## 7. Per entity: `#[instance]`

```rust
#[instance] wetness: f32,
```

The derive generates the `RockInstance { wetness }` component. Each entity with the same material asset can have its own value, and they all stay **in the same batch** (one buffer per type, indexed by the `MeshTag` Prism assigns):

```rust
let rock = Rock { /* .. */ wetness: 0.0 };
let dry = rock.default_instance();            // the material's #[instance] values
let handle = rocks.add(rock);
commands.spawn((Mesh3d(mesh), MeshMaterial3d(handle), dry, Transform::default()));
// later: q.single_mut().wetness = 1.0;   // only this entity changes
```

```wesl
let wet = rock::instance_at(in.tag).wetness;
```

Changing a value re-uploads the type's whole buffer. That's fine for hundreds or thousands of entities that change occasionally (the rain front in `rock` changes the wetness of 11 rocks every frame). For millions of values that change every frame, use a `#[storage]` written by a kernel (§9).

## 8. Global parameters: `MaterialGlobals`

```rust
#[derive(MaterialGlobals, Resource, Default, Clone)]
struct Weather { wind_dir: Vec2, wind_strength: f32, time: f32 }

#[material(shader = "materials/grass.wesl", globals(Weather))]  // on a material
#[kernel(shader = "shaders/grass/cull.wesl", globals(Weather))] // and/or on a kernel
```

```wesl
import bevy_prism::globals::weather::weather;
let bend = weather.wind_strength * ...;
```

The `Weather` resource is the source: change it in an ordinary system (`ResMut<Weather>`) and materials and kernels see the new value in the same frame. `add_surface_material`/`add_kernel` register the global by themselves. In the grass, the culling kernel and the material's `vertex()` read the same `Weather`. The example's check confirms that the value echoed by the kernel is the one the CPU just set.

## 9. From compute to material

**A buffer read by the material.** `#[storage(read)] blades: GpuBuffer<Blade>` binds a buffer written by kernels (`var<storage, read>`). The material becomes a consumer in the GPU graph, so the kernel that writes the buffer runs first, in the same frame. If the writer is in a stage that can't come before (for example, `AfterMainPass`), Prism warns in the log and records it in `MaterialGraphReport`: the material would see the previous frame.

**A storage texture read by the material.** `#[storage_texture(read, format = "rgba16float")] field: GpuTexture` binds a texture written by kernels as `texture_storage_2d<rgba16float, read>` (`dim = "3d"` for 3D). No sampler: read it with `textureLoad(material::field, texel)`. As with `#[storage(read)]`, the material becomes a consumer in the graph and the writing kernel runs first, in the same frame. The format needs read-only storage support on the device (`GpuCapabilities::storage_formats`). To sample with filtering, use `#[texture]` on the same `GpuTexture`.

**Per-stage limits (storage buffers, storage textures, uniform buffers).** `#[storage]`, `#[instance]` and each global take up a storage buffer in the vertex and fragment stages, alongside Bevy's own (in the main pass, 4 in the fragment: clustered lights and `mesh[]`; with OIT on the camera, 7). On WebGPU the limit is 8 per stage, so ≈ 4 are left for the material (≈ 1 with OIT). `#[storage_texture]` counts against the storage texture limit (4 on WebGPU) and uniforms (the `#[param]`s are a single one, `params`) against the uniform buffer limit (12; Bevy uses 4 in the main pass fragment). Above the device limit, the pipeline fails with the list of bindings in the log (`error[prism::binding]`); to validate on desktop what will run on the web, call `prism_gpu::capabilities::set_stage_limit_override(StageResource::StorageBuffers, Some(8))` (or `StorageTextures`/`UniformBuffers`). Kernels get the same check.

**Many instances: `GpuInstances` + `InstancedMaterial`.** To draw N copies of a mesh with data coming from the GPU:

```rust
let visible = gpu.buffer_uninit::<Blade>(1_000_000);
let args = gpu.buffer(vec![0u32; 5]);                 // a kernel writes args[1] = instance_count
let material = grass.add(Grass { /* .. */ blades: visible.clone() });
commands.spawn((
    Mesh3d(meshes.add(blade_mesh())),
    GpuInstances::indirect(&visible, &args),
    InstancedMaterial::new(material),                 // not MeshMaterial3d
));
```

```wesl
fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut {
    let b = grass::blades[in.instance_index];         // this draw's instance
    var out = default_vertex(in);
    out.world_position = b.position + rotate_y(in.local_position * vec3(b.width, b.height, 1.0), b.facing);
    return out;
}
```

`world_from_local` is the entity's, the same for every instance; it's `vertex()` that places each one. The same `surface()`/`vertex()` serves both a regular mesh (`instance_index = 0`) and the instanced path (def `PRISM_GPU_INSTANCES`).

**Passes** (v0.3.2, prism-aov.22): instances take part in the main pass, the prepass (depth, normal, motion: SSAO and TAA see them), the G-buffer (deferred material on a deferred camera) and **cast shadows** (directional cascades and point/spot light faces), just like a regular mesh; `NotShadowCaster` on the entity disables the shadow, and `#[material(prepass = false, shadows = false)]` removes the material from those passes. The tests compare N instances against N regular entities: 0/255 with shadows, with prepass + SSAO and in deferred. They don't go through Bevy's frustum culling: culling is a kernel's job.

**One list per view** (v0.3.2): with several cameras, or to also cull in the shadows, use `GpuInstances::per_view(&visible, &counts, CAP)`. Prism numbers the frame's views (`PrismViewSlots`: cameras, then each camera's cascades, then the point/spot light faces); the view in slot `s` draws `counts[s]` instances starting at `visible[s * CAP]`. The culling kernel receives the slot through `#[view(info)] info: ViewBinding` (`info.slot`, `info.kind`, `info.camera_slot`, `info.camera_position`) and writes that slot's list. By default a `#[view]` job only runs on cameras; `RunInShadowViews` on the job makes it also run in each shadow view, before the shadow passes. Without per-shadow culling, `.with_shadow_slots(ShadowSlots::Camera)` draws the owning camera's list in the cascades (only what the camera sees casts a shadow).

**The grass, end to end** ([`grass.rs`](../../crates/bevy_prism/examples/grass.rs)):

1. `SeedGrass` (`RunOnce`) generates 1M blades over the terrain.
2. `CullReset` (`FrameStart`) zeroes the per-view counts.
3. `CullGrass` runs **per view** (`#[view] view` + `#[view(info)] info`, `GpuStage::BeforePrepass`, `RunInShadowViews`): on each camera and on each shadow cascade. It tests each blade against the frustum planes (`view.clip_from_world`; in a cascade, only the side planes) and thins out distant ones by distance to the camera (`info.camera_position`; more so in the shadows), widening the ones that remain. It computes the wind gust with `weather` and compacts the visible ones into the slot's list with `atomicAdd(&counts[info.slot], 1u)`.
4. `GpuInstances::per_view` + `InstancedMaterial<Grass>` draw each view's list. `vertex()` bends each blade, and `surface()` provides the color, the occlusion at the root and the diffuse transmission (`features(subsurface)`). The grass casts shadows on itself and on the terrain, and receives the trees' shadows.

Because the material takes part in the shadows, its consumer sits in `BeforePrepass`, the same stage as the culling (the graph puts the culling first). With `PRISM_GRASS_CAMERAS=2` the example splits the screen into two cameras, each with its own list.

## 10. What the scene already drew: `bevy_prism::scene`

The `bevy_prism::scene` module reads what the camera has already drawn: the prepass depth, normal and motion, the scene color and the world position behind the fragment. The same API works in a material (main pass) and in a `PostProcessMaterial` ([post-processing](post-processing.md)); only the source changes. The water in the `water` example uses depth for the depth fade:

```wesl
import bevy_prism::scene;

let depth = scene::depth_linear(in.frag_coord) - scene::fragment_depth_linear(in.frag_coord); // meters of water
let fade = saturate(depth / water::params.fade_distance);
```

| Function | In a material | Without the source |
|---|---|---|
| `has_depth()`, `depth_raw(frag)`, `depth_linear(frag)` | prepass depth (`DepthPrepass`); `depth_raw` in NDC (reversed Z), `depth_linear` in meters along the view | `false`, 0, `SCENE_DEPTH_NONE` (1e9) |
| `fragment_depth_linear(frag)` | the same distance for the fragment itself | — |
| `has_normal()`, `normal(frag)` | prepass world-space normal (`NormalPrepass`) | `false`, `(0, 0, 0)` |
| `has_motion()`, `motion(frag)` | screen-space motion, this frame's uv − the previous one's (`MotionVectorPrepass`) | `false`, `(0, 0)` |
| `has_color()`, `color(uv)` | color of the opaques (`ScreenSpaceTransmission` on the camera and `#[material(reads_scene_color)]`) | `false`, `(0, 0, 0)` |
| `world_position(frag)` | position of the opaque surface behind the fragment | the point on the pixel's ray at `SCENE_DEPTH_NONE` m |
| `screen_uv(frag)` | `[0, 1]` in the viewport | — |
| `camera_position()`, `camera_right()`, `camera_up()`, `camera_forward()` | camera axes in world space (also in `vertex()`, for billboards) | — |

`frag` is the `in.frag_coord` from `SurfaceInput`. The Phase 3 names (`has_scene_depth`, `scene_depth_linear`) still work.

Requirements:

- On the camera: the prepass the function reads (`DepthPrepass`, `NormalPrepass`, `MotionVectorPrepass`) and `Msaa::Off` (a multisampled texture won't do).
- On the material: `prepass = false`. The depth being read must be the background's, not the material's own. `add_surface_material` warns when `reads_scene_color` and `prepass = true` are combined.
- For `color(uv)`: `#[material(reads_scene_color)]` puts the material in the transmissive phase (drawn after the opaque copy), and the camera needs `ScreenSpaceTransmission`. Without the attribute, the material draws before the copy and reads garbage; `has_color()` comes from the camera, not from the material. In a dynamic `.mat.ron`, write `reads_scene_color: true, prepass: false` (§12).

For kernels, the pure math lives in `bevy_prism::scene::math` (a `prism_shader` library, with nothing from Bevy): `ndc_from_uv`, `uv_from_ndc`, `perspective_near(clip_from_view)`, `linear_depth(ndc_z, near)`, `world_position(world_from_clip, uv, ndc_z)` and `project(clip_from_world, p)`. That's what the `prism_particles` collision uses with the `view` and `depth` of a `#[view]` kernel ([particles](vfx.md)).

The numbers checked against the CPU (depth 2.5e-5 m, position 2.6e-5 m, normal within one `Rgb10a2` step) are in [`docs/phase-5-design.md`](../phase-5-design.md), "Deviations (Wave 1)".

## 11. The WESL library

| Module | Contents |
|---|---|
| `bevy_prism::math` | `PI`, `TAU`, `remap`, `saturate3`, `rotate_x/y/z`, `rotate2`, quaternions, `look_at` |
| `bevy_prism::random` | `pcg*`, `xxhash32*`, `hash21/22/33`, `rand_f32`, sphere/disk/hemisphere sampling |
| `bevy_prism::color` | sRGB ↔ linear, Oklab/Oklch, HSV, `luminance`, `blackbody` |
| `bevy_prism::noise` | 2D and 3D value/perlin/simplex, worley, `fbm*`, `ridged*`, `curl*`, `domain_warp2` |
| `bevy_prism::sdf` | 2D/3D primitives and operations (`op_smooth_union`, ...) |
| `bevy_prism::uv` | `triplanar_sample`/`triplanar_normal`, parallax, flipbook, `polar`, `rotate_uv` |

They all work in kernels and in materials. The texture functions (`uv`) only work in materials, because kernels have no sampler.

## 12. File-based materials: `.mat.ron`

With `prism_asset` (Phase 4), a surface material can also come from a file. The Rust type still defines the layout; the file only provides the values.

```rust
use prism_asset::prelude::*;

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Default)]
#[material(shader = "materials/rock.wesl")]
struct Rock {
    #[param(range = 0.0..=1.0, ui = "slider")] moss_amount: f32,
    #[param] tint: LinearRgba,
    #[texture] moss: Option<Handle<Image>>,
    #[variant] triplanar: bool,
    #[blend] blend: Blend,
}

app.add_surface_material_asset::<Rock>();   // also does add_surface_material
let rock: Handle<Rock> = asset_server.load("materials/rock.mat.ron");
```

```ron
// assets/materials/rock.mat.ron
(
    type: "rock",                            // the material name or the Rust path (game::Rock)
    params: (
        tint: Srgba(0.62, 0.58, 0.52, 1.0),  // linear Rgba(..), Srgba(..), Srgb(..), Hex("#9e9485")
        moss_amount: 0.6,
    ),
    textures: ( moss: "textures/moss.png" ), // None for an Option
    variants: ( triplanar: true ),
    blend: Masked(0.5),                      // only with a #[blend] field
)

// assets/materials/rock_mossy.mat.ron: inherits everything and changes the moss
( parent: "materials/rock.mat.ron", params: ( moss_amount: 0.9 ) )
```

- **Inspector metadata on a field** (v0.8.0): `#[param(range = a..=b, ui = "slider", group = "Wind")]`. `range` and `ui` choose the control; **`group`** names the category the Details panel puts the field in (also `#[texture(group = "Maps")]`; without it a field goes by type: Colors, Surface, Textures; the groups keep their declaration order, `"Advanced"` goes last). The **`///` doc comment** of any field reaches the schema (`FieldSchema::doc`, and `FieldInfo::doc` for a `ParticleModule`) and is the field's tooltip. None of it changes a shader or a pipeline; `#[param(group = ..)]` is accepted by every derive that has a schema (`SurfaceMaterial`, `SurfaceMaterial2d`, `SpriteSurface`, `PostProcessMaterial`, `ParticleModule`) and refused by `Kernel`, whose params take no arguments.

```rust
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Default)]
#[material(shader = "materials/rock.wesl")]
struct Rock {
    /// How much moss grows on the upward faces. 0 is bare stone.
    #[param(range = 0.0..=1.0, group = "Moss")] moss_amount: f32,
    #[param] tint: LinearRgba,                // a color: the Colors category
}
```

- `type:` accepts the material's short name (`"rock"`, the `#[material(name)]` or the name derived from the type) and the Rust path (`"game::Rock"`). **Prefer the short name**: it's portable; the Rust path (`TypePath`) changes if the type moves to another crate or module. "Save as" writes the Rust path; change it by hand if you want.
- Sections are anonymous structs `( name: value )`, not maps `{ .. }`.
- Missing fields come from the parent and, last, from the type's `Default`. An unknown field is an error with file:line:column and a "did you mean" hint. A `parent` cycle (`a → b → a`) fails the load with the chain in the message.
- Variants identical to the parent's = the same pipeline (`rock_mossy` compiles nothing new).
- A `#[param]` that is a `#[derive(GpuType)]` struct **does** come from the file, member by member: `params: ( tone: (warm: 0.25, cool: (0.1, 0.2, 0.3)) )` sets those two members and leaves the others as they are (the members that are scalars, vectors or matrices; an array or a nested struct member keeps the value of the `Default`). The inspector and save-back read and write it the same way, and a member that is not in the struct is an error with a "did you mean". `#[storage]`, `#[storage_texture]` and `#[instance]` fields don't come from the file: they keep their `Default`.

**Without a Rust type:** with `shader:` instead of `type:`, the file becomes a `DynamicSurfaceMaterial` (plugin `DynamicSurfaceMaterialPlugin`, component `DynamicMaterial3d`). The param types come from the literal (`2.0` is `f32`, `(1.0, 2.0)` is `vec2`, `Rgba(..)` is a color; integers are `U32(8)`/`I32(-1)`), and the `prism_generated::<name>` module (name = `name:` or the shader's file name) is generated just like the derive's. At runtime, `material.set("moss_amount", 0.9)` changes the value without a new pipeline. The root of a dynamic file also takes `model: Lit | Unlit | Custom | Toon | Foliage | Cloth` (see [lighting](lighting.md)), `cull`, `blend` and the booleans `reads_scene_color`, `prepass`, `shadows` and `oit`, the same as the `#[material(..)]` attributes. For example, a water that reads the scene color:

```ron
// assets/materials/scene_water.mat.ron
(
    shader: "materials/scene_water.wesl",
    model: Unlit,
    reads_scene_color: true,   // Transmissive3d; the camera needs ScreenSpaceTransmission
    prepass: false,            // the depth being read must be the background's, not its own
    shadows: false,
    params: ( tint: Rgba(0.7, 0.9, 1.0, 1.0), fallback: Rgba(0.05, 0.2, 0.35, 1.0), distortion: 0.015 ),
)
```

The flags are part of the definition (a different one is another pipeline family), and a child file can override its parent's. A dynamic material with `reads_scene_color: true` and `prepass: true` logs the same warning as the derive. These keys are an error in a typed file (the type's attributes decide).

**The rest of `#[material(..)]`** is a root key too (prism-c9z.22): `double_sided`, `fog`, `depth_write` and `depth_test` (booleans), `render_method: Auto | Forward | Deferred`, `sort_bias: 2.0` and `features: (clearcoat, anisotropy, transmission, subsurface)` (`features: ()` turns them off in a child). The derive's rules hold: a custom lighting model (`Custom`, `Toon`, `Foliage`, `Cloth`) takes no `features` and is always forward. "Save as" writes the keys that differ from the defaults.

### Data in a dynamic material

A dynamic file declares **every kind of data** a typed material has, each with a typed twin and an exact (0/255) comparison in `prism_asset/tests/dynamic_data.rs`:

```ron
(
    shader: "materials/rock.wesl",
    globals: ("weather"),                      // globals(Weather): the name of the MaterialGlobals
    params: (
        roughness: 0.5,
        to_world: Mat4((1.0, 0.0, 0.0, 0.0), (0.0, 1.0, 0.0, 0.0), (0.0, 0.0, 1.0, 0.0), (0.0, 0.0, 0.0, 1.0)),
    ),
    textures: (
        albedo: "textures/rock.png",           // texture_2d
        sky: Cube("textures/sky.ktx2"),        // texture_cube; Cube(None) to set it later
        volume: D3(None),                      // texture_3d
        atlas: D2Array(None),                  // texture_2d_array
        field: Storage("rgba8unorm"),          // a texture a kernel writes, read with textureLoad
    ),
    variants: (
        triplanar: true,
        quality: Enum(Medium, (Low, Medium, High)),   // the value, then the variants
    ),
    instances: ( wetness: 0.0, shade: (1.0, 1.0, 1.0, 1.0) ),   // per entity
)
```

- **Per-entity values** (`#[instance]`): `instances:` declares the fields and their default. The shader reads `<name>::instance_at(in.tag).wetness`, and an entity sets its own with the `DynamicInstance` component (`DynamicInstance::new().with("wetness", 0.8)`; `DynamicMaterial3d` requires it, an empty one means "all defaults"). The values of every entity of a definition live in one array buffer, so the entities that share a material and a mesh stay one draw. Changing an entity's material moves its values; a layout change re-encodes every entity. Not in a 2D material.
- **Textures of every kind**: `Cube`, `D3` and `D2Array` wrap the path (or `None`), like `#[texture(dim = "cube")]` over an `Option<Handle<Image>>`; `HAS_<NAME>` works for them. `Storage("rgba8unorm")` (and `Storage3d`) is `#[storage_texture(read, ..)]` over a `GpuTexture`: the file only declares it, you set the kernel's image in code (`material.set("field", Some(tex.0.clone()))`), and the material becomes a **consumer** of the image in the compute graph, so the kernel that writes it runs before the draw in the same frame.
- **Enum variants**: `Enum(Medium, (Low, Medium, High))` defines the def `QUALITY` (the index) and one flag per variant, `QUALITY_LOW`, `QUALITY_MEDIUM`, `QUALITY_HIGH`, exactly as a `GpuType` enum gives them; a child file overrides the value with `quality: High`.
- **`globals`**: the material binds the named `MaterialGlobals` buffer at 110, 111, .. (the module `bevy_prism::globals::<name>` comes from `add_material_globals::<T>()`).
- **Matrix params**: `Mat4(c0, c1, c2, c3)`, each column `(x, y, z, w)`. A typed `Mat4` param accepts the same form or a bare tuple of four columns.
- **Declaration order is binding order**: the uniform is binding 0, a sampled texture takes two slots (texture and sampler) and a storage texture one, in the order they are declared, as the derive numbers a struct's fields.

A child file may set values and images by name; it cannot change the kind of what its parent declared (`textures: ( sky: D3(None) )` over a `Cube` is an error).

**One module per definition.** The module is `prism_generated::<name>` (name = `name:` or the shader's file name). When two live dynamic materials have the same name and different layouts, **both draw correctly**: the first keeps `prism_generated::<name>` and the second is generated into `prism_generated::<name>__<id>`, drawing with a copy of its user module whose import is rewritten (`import prism_generated::<name>__<id> as <name>;`). Write `import prism_generated::<name>;` on a line of its own in the user module (a braced import cannot be rewritten). A graph's preview material is the same graph in the module `<name>__preview`.

**2D:** the same files exist for `SurfaceMaterial2d`, `SpriteSurface` and a dynamic 2D material (`DynamicSurfaceMaterial2d`, `DynamicMaterial2d`): see the [2D guide](2d.md) §4.

**Saving:** `prism_asset::save_material(world, id)` writes only what differs from the parent to the file, editing the text in place: comments, order and formatting are preserved, and one edit changes one line. For a material created in code, `save_material_as(world, id, "materials/new.mat.ron")` generates a new file.

### Hot reload

With `bevy_prism`'s `hot_reload` feature (Bevy's file watcher; the first build downloads `notify`), editing a file while the game runs updates it on the next frame:

| Change | What happens | New pipeline? |
|---|---|---|
| value in `params`, path in `textures` | the material is re-prepared | no |
| contents of an image | the texture is updated; if the size changes, Prism touches the materials that use it | no |
| `variants` | specializes again | only the first time the variant appears |
| body of a `.wesl` (or of an imported module) | recompiles only the pipelines that depend on it | no (same id) |
| invalid `.wesl` | the **shader gate** keeps the last good version and shows the error with file:line; the material stays visible | no |
| `vertex()`/`Varyings` added or removed | the templates are regenerated; the gate validates the `.wesl` against the new templates | no (same id) |
| `parent` | the children reload | no |
| new param on a dynamic material, new binding on a `ComputeJob` | new layout | yes |

```sh
BEVY_ASSET_ROOT=$PWD/crates/bevy_prism cargo run -p bevy_prism --example rock --features hot_reload
```

`BEVY_ASSET_ROOT` must be absolute with the watcher. A rejected `.wesl` is kept and retried when another file of the same material changes (for example, you used `params.boost` before declaring `boost` in the `.mat.ron`). The reload triggered by `save_material` itself is ignored: edits made in the meantime are not lost.

On macOS the swap is synchronous: it costs a hitch in the frame, never a frame without drawing. On Linux and Windows the new pipeline compiles in the background and the material may disappear for a few frames (validated before v1, prism-blr.6).

### Knowing that a reload happened: `PrismAssetReloaded`

Bevy tells you an asset changed; it does not say that a Prism material, shader, VFX or graph was
**reloaded**, or that the reload failed. `prism_asset::PrismAssetReloaded` is one message per reload
with the path, the kind and the outcome. It is sent by the asset crates themselves, so a game
**without the inspector** gets it (a launcher or an editor can confirm "the game reloaded it").

| `kind` | Files | When the message is sent |
|---|---|---|
| `SurfaceMaterial` | `.mat.ron` | the file was read again and the material replaced |
| `Shader` | `.wesl` | the shader gate accepted the new text (`Ok`) or rolled it back (`Err`, the last good version is kept) |
| `Vfx` | `.vfx.ron` | the effect was read again and replaced |
| `Graph` | `.pgraph`, as a shader or as a material | the generated shader changed and the gate decided, or the material was replaced |

A reload that fails (the RON does not parse, the graph does not compile, the shader does not pass
the gate) is the same message with `result: Err(first line of the diagnostic)`.

```rust
fn confirm(mut reloads: MessageReader<PrismAssetReloaded>) {
    for r in reloads.read() {
        match &r.result {
            Ok(()) => info!("{:?} `{}` reloaded", r.kind, r.path),
            Err(e) => warn!("{:?} `{}` did not reload: {e}", r.kind, r.path),
        }
    }
}
```

Notes: the first load of an asset is not a reload (a first load that fails is reported); the echo of
`save_material`'s own write is a reload and is reported; a graph edit that leaves the generated WESL
unchanged (a moved node) reloads nothing and sends nothing; a graph that is both a typed material's
shader and a dynamic material is reported once per asset it reloads. The inspector's Problems page
uses the same message to clear an error once its file reloads cleanly.

### Pipeline pre-warm

The first frame in which a material (or a variant) appears compiles its pipelines: on the Mac, a hitch. To remove the hitch, record the specializations once and replay them on the next run:

```rust
use prism_asset::prelude::*;

app.insert_resource(PipelineRecord::file("prism_pipelines.ron"));   // records and rereads
commands.prewarm(&[rock.untyped()]);                                // on demand (loading screen)
```

With the file, each material (typed or dynamic) is pre-warmed when it appears as an asset, before it has entities: spawning compiles nothing. The file is written on `AppExit` (or with `save_pipeline_record(world)`) and stamped with the Bevy and Prism versions and the adapter; a file from a different combination is ignored with a warning. Version it with the game. In the `prewarm_no_hitch` test (3 materials × 2 variants, 18 pipelines), the spawn frame dropped from ~240 ms to ~5 ms.

### glTF materials

Materials from a `.glb`/`.gltf` arrive as `StandardMaterial`. With rules, Prism swaps them for yours:

```rust
app.add_gltf_material_remap(GltfRemap::new()
    .by_name("rock*", MaterialRef::of::<Rock>("materials/rock.mat.ron")
        .texture_from_gltf("albedo", GltfTex::BaseColor))     // the texture comes from the glTF
    .by_extras("prism_material", MaterialRef::path)            // extras: { "prism_material": "materials/x.mat.ron" }
    .file("gltf_material_map.ron"));                           // rules in a file (they reload)
```

```ron
// assets/gltf_material_map.ron
( rules: [
    ( name: "rock*", material: "materials/rock.mat.ron", textures: ( albedo: BaseColor ) ),
    ( extras_key: "prism_material" ),
] )
```

The first matching rule wins. With no rule, or while the Prism material is loading, the glTF's `StandardMaterial` stays. With glTF textures, Prism creates one material per glTF material, shared by all entities in the scene. The swapped entity gets `GltfRemapped`, holding the original `StandardMaterial`. The `material_lab` example uses the rules in `assets/models/gltf_material_map.ron` with `assets/models/rocks.glb`.

## 13. Running the examples

```sh
cargo run --release -p bevy_prism --example surface_basic
cargo run --release -p bevy_prism --example rock
cargo run --release -p bevy_prism --example water
cargo run --release -p bevy_prism --example grass
cargo run --release -p bevy_prism --example material_lab --features inspector   # .mat.ron, glTF and NaN in the inspector
# smoke test with verification and screenshot
PRISM_SCREENSHOT=grass.png PRISM_EXIT_AFTER=300 cargo run --release -p bevy_prism --example grass
```

With `PRISM_EXIT_AFTER`, each example actually checks something and prints `PASS`/`FAIL`. `rock` captures the window with the moss on and off and with the rock wet. `water` measures the waves, the depth fade and the buoy seen through the water. `grass` runs a GPU audit of the visible blades, checks the wind echo and compares screenshots with and without wind.

## 14. Troubleshooting

| Symptom | Likely cause |
|---|---|
| `module not found: package::materials::x` | The user's `.wesl` wasn't found. Look for `Path not found` in the log; outside `cargo run`, set `BEVY_ASSET_ROOT`. |
| `use of a reserved word` | WGSL reserves many words (`patch`, `filter`, `target`, ...). Derive field names are already checked at compile time; the remaining error comes from identifiers written in the `.wesl` itself. |
| `error[prism::binding]: incompatible binding ...` or `` `prism_generated::x` does not declare `y` `` | The user module hand-declares a binding different from the generated one, imports `bevy_prism::globals::x` without `globals(X)`, or uses an item the material doesn't have. The message points at file:line; prefer `import prism_generated::<name>;` over declaring bindings. |
| `... storage buffers in the fragment stage, above the limit` (or storage textures, uniform buffers) | See "Per-stage limits" (§9). |
| `` `x::params` is an `XParams`, which has no field `y` `` | The module uses a field the generated struct doesn't have (the `#[param]`s in snake_case); the message points at file:line and suggests the name. |
| Transmissive material black or dark | `ScreenSpaceTransmission` is missing on the camera, or `features(transmission)` on the material. |
| Depth fade always "deep" | `DepthPrepass` is missing, MSAA is on, or the material doesn't have `prepass = false`. |
| `scene::color(uv)` reads garbage or black | `#[material(reads_scene_color)]` is missing on the material or `ScreenSpaceTransmission` on the camera (§10). |
| `GpuInstances` instances don't cast shadows | `NotShadowCaster` on the entity, `shadows = false` on the material, or (with `per_view`) the culling job without `RunInShadowViews` and without `ShadowSlots::Camera`. |
| With `per_view`, a camera draws nothing | The instance buffer doesn't fit that many slots (`slots × CAP`; warning in the log), or the camera has `NoPrismViewJobs` (no slot). |
| `.mat.ron`: `type: "x"`, but the asset was requested as ... | The file's `type:` is not the type of the requested `Handle`. Accepted: the type's Rust path and the `#[material(name)]`. |
| `.mat.ron`: bare integer is ambiguous in a dynamic material | In a `DynamicSurfaceMaterial` write `8.0` (f32), `U32(8)` or `I32(8)`. |
| Warning "material reads ... before ... writes" | The kernel that writes the `#[storage]` is in a stage after the consumer; move it earlier or accept the one-frame delay. |

## Next steps

- The Phase 3 design, decisions and deviations are in [`docs/phase-3-design.md`](../phase-3-design.md); Phase 4's (`.mat.ron`, dynamic material, save-back) are in [`docs/phase-4-design.md`](../phase-4-design.md).
- The contract is in [`docs/surface-contract.md`](../surface-contract.md).
- Phase 5: [custom lighting and built-in shading models](lighting.md), [post-processing](post-processing.md), [2D materials and sprites](2d.md) and [particles](vfx.md); design and deviations in [`docs/phase-5-design.md`](../phase-5-design.md).
- To see the `surface()` values at a pixel, the `Surface` channels on screen and where there are NaNs: [shader debugging](debug.md).
- The full API reference is in the rustdoc: `cargo doc -p bevy_prism --open`.
