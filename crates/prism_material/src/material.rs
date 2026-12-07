//! The [`SurfaceMaterial`] trait (implemented by `#[derive(SurfaceMaterial)]`), the per-type
//! configuration ([`SurfaceMaterialInfo`]), the per-instance state ([`Blend`]) and the generator
//! of the `prism_generated::<name>` module (`docs/phase-3-design.md` §4).
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_material::prelude::*;
//!
//! #[derive(SurfaceMaterial, Asset, TypePath, Clone)]
//! #[material(shader = "materials/rock.wesl", model = Lit, blend = Opaque)]
//! struct Rock {
//!     #[param] tint: LinearRgba,
//!     #[param] roughness: f32,
//!     #[texture] albedo: Handle<Image>,
//!     #[texture] normal: Option<Handle<Image>>,   // def HAS_NORMAL; no image → FallbackImage
//!     #[variant] triplanar: bool,                 // def TRIPLANAR (@if) → its own pipeline
//!     #[blend] blend: Blend,                      // overrides the type's `blend`
//!     cpu_only: u32,                              // no attribute: ignored by the GPU
//! }
//!
//! fn main() {
//!     App::new()
//!         .add_plugins((DefaultPlugins, PrismMaterialPlugin))
//!         .add_surface_material::<Rock>()
//!         .run();
//! }
//! ```
//!
//! ```wesl
//! // assets/materials/rock.wesl
//! import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
//! import prism_generated::rock;
//!
//! fn surface(in: SurfaceInput) -> Surface {
//!     var s = default_surface();
//!     s.base_color = textureSample(rock::albedo, rock::albedo_sampler, in.uv).rgb * rock::params.tint.rgb;
//!     s.roughness = rock::params.roughness;
//!     return s;
//! }
//! ```
//!
//! # Type attributes: `#[material(..)]`
//!
//! | Attribute | Default | Effect |
//! |---|---|---|
//! | `shader = "materials/x.wesl"` | required | user module (asset) with `surface()` (and an optional `vertex()`, detected) |
//! | `model = Lit \| Unlit \| Custom \| Toon \| Foliage \| Cloth` | `Lit` | [`ShadingModel`]; the last four use the `light@1` light loop (`light()`/`ambient()`), force `Forward` and do not accept `features(..)` |
//! | `blend = Opaque \| Masked(0.5) \| AlphaBlend \| Premultiplied \| Additive \| Multiply \| AlphaToCoverage` | `Opaque` | the type's [`Blend`] |
//! | `cull = Back \| Front \| None` | `Back` | [`Cull`] in every pass |
//! | `double_sided`, `fog` | `false`, `true` | `StandardMaterial` flags |
//! | `depth_write`, `depth_test` | `true`, `true` | `depth_test = false` → `CompareFunction::Always` |
//! | `depth_bias` | `0.0` | `DepthBiasState::constant` |
//! | `sort_bias` | `0.0` | `Material::depth_bias` (draw order of transparent objects) |
//! | `prepass`, `shadows`, `oit` | `true` | `Material::enable_*` (per type; A2) |
//! | `reads_scene_color` | `false` | `Material::reads_view_transmission_texture`: the material goes to the `Transmissive3d` phase and `bevy_prism::scene::color()` reads the scene color (requires `ScreenSpaceTransmission` on the camera; Phase 5 §3.1). Ask for `prepass = false` as well (otherwise the depth read is the material's own; warning at registration) |
//! | `render_method = Auto \| Forward \| Deferred` | `Auto` | [`RenderMethod`] |
//! | `features(clearcoat, anisotropy, transmission, subsurface)` | — | `STANDARD_MATERIAL_*` defs |
//! | `globals(Weather, ..)` | — | [`MaterialGlobals`](crate::globals::MaterialGlobals) at bindings 110.. |
//! | `name = "rock"` | the type's `snake_case` | `prism_generated::rock` |
//! | `specialize = my_fn` | — | `fn(&MaterialPipeline, &mut RenderPipelineDescriptor, &MeshVertexBufferLayoutRef, MaterialPipelineKey<Self>) -> Result<(), SpecializedMeshPipelineError>`, called last |
//!
//! # Custom lighting (`model = Custom`, Phase 5)
//!
//! The user module declares `fn light(l: LightInput, s: Surface) -> vec3<f32>` (required;
//! signature checked with `file:line` when the module loads) and, optionally,
//! `fn ambient(a: AmbientInput, s: Surface) -> vec3<f32>` (`docs/surface-contract.md` §7):
//!
//! ```wesl
//! import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
//! import bevy_prism::light::LightInput;
//! import bevy_prism::light_std::lambert;
//!
//! fn surface(in: SurfaceInput) -> Surface { return default_surface(); }
//! fn light(l: LightInput, s: Surface) -> vec3<f32> { return lambert(l, s); }
//! ```
//!
//! The light loop has no clearcoat, anisotropy, transmission or subsurface: `features(..)` with
//! a custom lighting model is a compile error:
//!
//! ```compile_fail
//! use bevy::prelude::*;
//! use prism_material::prelude::*;
//!
//! #[derive(SurfaceMaterial, Asset, TypePath, Clone)]
//! #[material(shader = "materials/glass.wesl", model = Custom, features(transmission))]
//! struct Glass { #[param] tint: Vec4 }
//! # fn main() {}
//! // error: SurfaceMaterial: model = Custom does not support `features(transmission)` in v0.5 ..
//! ```
//!
//! And custom lighting models are always forward:
//!
//! ```compile_fail
//! use bevy::prelude::*;
//! use prism_material::prelude::*;
//!
//! #[derive(SurfaceMaterial, Asset, TypePath, Clone)]
//! #[material(shader = "materials/hero.wesl", model = Toon, render_method = Deferred)]
//! struct Hero { #[param] tint: Vec4 }
//! # fn main() {}
//! // error: SurfaceMaterial: model = Toon is always forward ..
//! ```
//!
//! ```
//! use bevy::prelude::*;
//! use prism_material::prelude::*;
//!
//! #[derive(SurfaceMaterial, Asset, TypePath, Clone)]
//! #[material(shader = "materials/hero.wesl", model = Toon)]
//! struct Hero { #[param] tint: Vec4 }
//!
//! fn main() {
//!     assert_eq!(Hero::info().model, ShadingModel::Toon);
//! }
//! ```
//!
//! # Field attributes
//!
//! | Attribute | Type | Generates |
//! |---|---|---|
//! | `#[param]` (`range`/`ui` accepted, for the inspector) | `GpuLayout` valid in uniform (`f32`, `Vec2..4`, `LinearRgba`, `u32`, `Mat4`, `GpuType`) | field of `<Name>Params` (`@binding(0)`, `params`) |
//! | `#[texture]` (`dim = "2d" \| "cube" \| "3d" \| "2d_array"`; `srgb`/`normal_map` accepted) | `Handle<Image>` / `Option<Handle<Image>>` / `GpuTexture` | `var <field>: texture_*<f32>` + `<field>_sampler`; `Option` → def `HAS_<FIELD>`; `GpuTexture` (written by a kernel) → consumer in the graph |
//! | `#[storage(read)]` | `GpuBuffer<T>` | `var<storage, read> <field>: array<T>`; the material becomes a consumer of the buffer in the graph ([`crate::consumer`]) |
//! | `#[storage_texture(read, format = "rgba8unorm")]` (`dim = "2d" \| "3d"`) | `GpuTexture` / `Handle<Image>` | `var <field>: texture_storage_2d<rgba8unorm, read>` (read with `textureLoad`, no sampler); `GpuTexture` → consumer in the graph. The format needs read-only storage support (`GpuCapabilities::storage_formats`) |
//! | `#[variant]` | `bool`, `u32`, `i32`, `GpuType` enum (`Clone + Eq + Hash`) | shader def `<FIELD>` (`@if`/`constants::`), one pipeline per value |
//! | `#[blend]` | [`Blend`] | per-instance blend |
//!
//! | `#[instance]` | `GpuLayout` valid in storage | field of the `<Type>Instance` component (see [`crate::instance`]); in the shader, `<name>::instance_at(in.tag)` |

use bevy::prelude::*;
use prism_bevy_compat::material::{
    AlphaMode, CompareFunction, Face, OpaqueRendererMethod, StandardMaterialFlags,
};
use prism_gpu::layout::StructDef;

use crate::codegen::SurfaceTemplateSpec;

use crate::specialize::SurfaceRenderState;
pub use prism_macros::SurfaceMaterial;

/// Shading model (`#[material(model = ..)]`).
///
/// `Custom`, `Toon`, `Foliage` and `Cloth` replace Bevy's `apply_pbr_lighting` with Prism's light
/// loop (contract `bevy_prism::light@1`, `docs/surface-contract.md` §7): a module's `light()` is
/// called per light and `ambient()` once. They **force `Forward`** (the deferred lighting pass
/// belongs to Bevy) and do not accept `features(..)` (derive error).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ShadingModel {
    /// Bevy's PBR (`apply_pbr_lighting`).
    #[default]
    Lit,
    /// No lighting: color = `base_color + emissive` (like `StandardMaterial { unlit: true }`).
    Unlit,
    /// User lighting: `fn light(l: LightInput, s: Surface) -> vec3<f32>` (required) and
    /// `fn ambient(a: AmbientInput, s: Surface) -> vec3<f32>` (optional; without it,
    /// `bevy_prism::light_std::standard_ambient`) in the `surface()` module.
    Custom,
    /// Built-in toon (`bevy_prism::shading::toon`): bands, binarized shadow, hard highlight, rim.
    Toon,
    /// Built-in foliage (`bevy_prism::shading::foliage`): wrap lighting + back translucency.
    Foliage,
    /// Built-in cloth (`bevy_prism::shading::cloth`): Charlie sheen + Lambert.
    Cloth,
}

impl ShadingModel {
    /// All six models.
    pub const ALL: [Self; 6] = [
        Self::Lit,
        Self::Unlit,
        Self::Custom,
        Self::Toon,
        Self::Foliage,
        Self::Cloth,
    ];

    /// Uses Prism's light loop (`light@1`) instead of `apply_pbr_lighting`.
    pub fn custom_light(self) -> bool {
        matches!(
            self,
            Self::Custom | Self::Toon | Self::Foliage | Self::Cloth
        )
    }

    /// WESL module of a built-in model (`bevy_prism::shading::toon`, ..), with `light()` and
    /// `ambient()`.
    pub fn builtin_module(self) -> Option<&'static str> {
        match self {
            Self::Toon => Some("bevy_prism::shading::toon"),
            Self::Foliage => Some("bevy_prism::shading::foliage"),
            Self::Cloth => Some("bevy_prism::shading::cloth"),
            _ => None,
        }
    }

    /// Name (the one used in the `model = ..` attribute).
    pub fn name(self) -> &'static str {
        match self {
            Self::Lit => "Lit",
            Self::Unlit => "Unlit",
            Self::Custom => "Custom",
            Self::Toon => "Toon",
            Self::Foliage => "Foliage",
            Self::Cloth => "Cloth",
        }
    }

    /// By name (`"Toon"`), as in `#[material(model = ..)]` and in `.mat.ron`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == name)
    }
}

/// Blending (`#[material(blend = ..)]` or a `#[blend]` field).
#[derive(Clone, Copy, Debug, Default, PartialEq, Reflect)]
#[reflect(Default)]
pub enum Blend {
    /// Opaque.
    #[default]
    Opaque,
    /// Cutout: discards where `alpha < cutoff` (also in the prepass and shadows).
    Masked(f32),
    /// Alpha transparency (OIT if the camera has it).
    AlphaBlend,
    /// Premultiplied alpha (OIT if the camera has it).
    Premultiplied,
    /// Additive (OIT if the camera has it).
    Additive,
    /// Multiplicative (always sorted).
    Multiply,
    /// Alpha to coverage (with MSAA).
    AlphaToCoverage,
}

impl Blend {
    /// Bevy's `AlphaMode`.
    pub fn alpha_mode(self) -> AlphaMode {
        match self {
            Blend::Opaque => AlphaMode::Opaque,
            Blend::Masked(c) => AlphaMode::Mask(c),
            Blend::AlphaBlend => AlphaMode::Blend,
            Blend::Premultiplied => AlphaMode::Premultiplied,
            Blend::Additive => AlphaMode::Add,
            Blend::Multiply => AlphaMode::Multiply,
            Blend::AlphaToCoverage => AlphaMode::AlphaToCoverage,
        }
    }

    /// The uniform's `alpha_cutoff` (0.5 outside `Masked`, like `StandardMaterial`).
    pub fn alpha_cutoff(self) -> f32 {
        match self {
            Blend::Masked(c) => c,
            _ => 0.5,
        }
    }

    fn flags(self) -> StandardMaterialFlags {
        match self {
            Blend::Opaque => StandardMaterialFlags::ALPHA_MODE_OPAQUE,
            Blend::Masked(_) => StandardMaterialFlags::ALPHA_MODE_MASK,
            Blend::AlphaBlend => StandardMaterialFlags::ALPHA_MODE_BLEND,
            Blend::Premultiplied => StandardMaterialFlags::ALPHA_MODE_PREMULTIPLIED,
            Blend::Additive => StandardMaterialFlags::ALPHA_MODE_ADD,
            Blend::Multiply => StandardMaterialFlags::ALPHA_MODE_MULTIPLY,
            Blend::AlphaToCoverage => StandardMaterialFlags::ALPHA_MODE_ALPHA_TO_COVERAGE,
        }
    }
}

impl From<AlphaMode> for Blend {
    fn from(m: AlphaMode) -> Self {
        match m {
            AlphaMode::Opaque => Blend::Opaque,
            AlphaMode::Mask(c) => Blend::Masked(c),
            AlphaMode::Blend => Blend::AlphaBlend,
            AlphaMode::Premultiplied => Blend::Premultiplied,
            AlphaMode::Add => Blend::Additive,
            AlphaMode::Multiply => Blend::Multiply,
            AlphaMode::AlphaToCoverage => Blend::AlphaToCoverage,
        }
    }
}

/// Culled face (`#[material(cull = ..)]`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Cull {
    /// Back faces.
    #[default]
    Back,
    /// Front faces.
    Front,
    /// None.
    None,
}

impl Cull {
    /// wgpu's `Option<Face>`.
    pub fn face(self) -> Option<Face> {
        match self {
            Cull::Back => Some(Face::Back),
            Cull::Front => Some(Face::Front),
            Cull::None => None,
        }
    }
}

/// Opaque render path (`#[material(render_method = ..)]`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RenderMethod {
    /// Follows `DefaultOpaqueRendererMethod` (becomes `Forward` with transmission, subsurface or
    /// anisotropy: the G-buffer does not store them; A12).
    #[default]
    Auto,
    /// Always forward.
    Forward,
    /// Deferred (if the camera has it).
    Deferred,
}

/// Expensive PBR features (`#[material(features(..))]`): enable the `STANDARD_MATERIAL_*` defs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SurfaceFeatures {
    /// `Surface.clearcoat`/`clearcoat_roughness`.
    pub clearcoat: bool,
    /// `Surface.anisotropy`/`anisotropy_dir`.
    pub anisotropy: bool,
    /// `Surface.transmission`/`thickness`/`ior` (specular transmission).
    pub transmission: bool,
    /// `Surface.subsurface` (diffuse transmission).
    pub subsurface: bool,
}

/// Per-type configuration of a surface material (the `#[material(..)]` attributes).
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceMaterialInfo {
    /// Name (`prism_generated::<name>`).
    pub name: &'static str,
    /// Asset path of the user module.
    pub shader: &'static str,
    /// Shading model.
    pub model: ShadingModel,
    /// The type's blend (a `#[blend]` field overrides it per instance).
    pub blend: Blend,
    /// Culled face.
    pub cull: Cull,
    /// Double-sided (flips the normal of back faces).
    pub double_sided: bool,
    /// Fog.
    pub fog: bool,
    /// Writes depth.
    pub depth_write: bool,
    /// Tests depth (`false` → `Always`).
    pub depth_test: bool,
    /// `DepthBiasState::constant`.
    pub depth_bias: f32,
    /// `Material::depth_bias` (order of transparent objects).
    pub sort_bias: f32,
    /// `Material::enable_prepass`.
    pub prepass: bool,
    /// `Material::enable_shadows`.
    pub shadows: bool,
    /// `Material::enable_oit`.
    pub oit: bool,
    /// `#[material(reads_scene_color)]`: reads the scene color (`bevy_prism::scene::color`,
    /// Phase 5 §3.1); enables `Material::reads_view_transmission_texture`.
    pub reads_scene_color: bool,
    /// Opaque render path.
    pub render_method: RenderMethod,
    /// PBR features.
    pub features: SurfaceFeatures,
    /// Contract version (only `1`).
    pub contract: u32,
}

impl SurfaceMaterialInfo {
    /// The defaults from the [module](self) table for `name`/`shader`.
    pub const fn new(name: &'static str, shader: &'static str) -> Self {
        Self {
            name,
            shader,
            model: ShadingModel::Lit,
            blend: Blend::Opaque,
            cull: Cull::Back,
            double_sided: false,
            fog: true,
            depth_write: true,
            depth_test: true,
            depth_bias: 0.0,
            sort_bias: 0.0,
            prepass: true,
            shadows: true,
            oit: true,
            reads_scene_color: false,
            render_method: RenderMethod::Auto,
            features: SurfaceFeatures {
                clearcoat: false,
                anisotropy: false,
                transmission: false,
                subsurface: false,
            },
            contract: 1,
        }
    }

    /// `StandardMaterialFlags` + the uniform's `alpha_cutoff` for `blend` (the type's or the
    /// instance's).
    pub fn flags(&self, blend: Blend) -> (u32, f32) {
        let mut f = blend.flags();
        if self.fog {
            f |= StandardMaterialFlags::FOG_ENABLED;
        }
        if self.double_sided {
            f |= StandardMaterialFlags::DOUBLE_SIDED;
        }
        if self.model == ShadingModel::Unlit {
            f |= StandardMaterialFlags::UNLIT;
        }
        (f.bits(), blend.alpha_cutoff())
    }

    /// `Material::reads_view_transmission_texture`: specular transmission or
    /// `reads_scene_color` (the material draws in `Transmissive3d`, after the opaques).
    pub fn reads_view_transmission_texture(&self) -> bool {
        self.features.transmission || self.reads_scene_color
    }

    /// Render state that goes into the pipeline key.
    pub fn render_state(&self) -> SurfaceRenderState {
        SurfaceRenderState {
            cull: self.cull.face(),
            depth_bias: self.depth_bias as i32,
            depth_write: self.depth_write,
            depth_compare: (!self.depth_test).then_some(CompareFunction::Always),
        }
    }

    /// `Material::opaque_render_method` (A12: features the G-buffer does not store force
    /// `Forward` under `Auto`; custom lighting models are always `Forward`; a debug view mode
    /// forces `Forward`, prism-0cz.19, see [`prism_debug::forces_forward`]).
    pub fn opaque_render_method(&self) -> OpaqueRendererMethod {
        let f = self.features;
        if self.model.custom_light() || prism_debug::forces_forward() {
            return OpaqueRendererMethod::Forward;
        }
        match self.render_method {
            RenderMethod::Forward => OpaqueRendererMethod::Forward,
            RenderMethod::Deferred => OpaqueRendererMethod::Deferred,
            RenderMethod::Auto if f.transmission || f.subsurface || f.anisotropy => {
                OpaqueRendererMethod::Forward
            }
            RenderMethod::Auto => OpaqueRendererMethod::Auto,
        }
    }

    /// Template spec (the `vertex()` hook is detected in the user module by the plugin).
    pub fn template_spec(&self) -> SurfaceTemplateSpec {
        let mut spec = SurfaceTemplateSpec::new(self.name, self.shader);
        spec.model = self.model;
        spec
    }
}

/// Resource of a binding in the material group, for the generated module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MaterialBindingKind {
    /// `var<uniform> <name>: <type>`.
    Uniform,
    /// `var <name>: texture_<dim><f32>` (`dim`: `2d`, `cube`, `3d`, `2d_array`).
    Texture {
        /// WGSL dimension.
        dim: &'static str,
    },
    /// `var <name>: sampler`.
    Sampler,
    /// `var<storage, read> <name>: array<type>`.
    StorageRead,
    /// `var <name>: texture_storage_<dim><format, read>` (`#[storage_texture(read, ..)]`).
    StorageTexture {
        /// WGSL format (`rgba8unorm`, ...).
        format: &'static str,
        /// WGSL dimension (`2d`, `3d`).
        dim: &'static str,
    },
}

/// A material-group binding declared in the generated module.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialBinding {
    /// Name of the `var`.
    pub name: String,
    /// `@binding(N)`.
    pub binding: u32,
    /// Resource.
    pub kind: MaterialBindingKind,
    /// WGSL type (uniform/storage).
    pub wgsl_type: String,
    /// Structs the type depends on (`module: None` → declared in the generated module).
    pub structs: Vec<StructDef>,
}

impl MaterialBinding {
    /// Uniform of type `T`.
    pub fn uniform<T: prism_gpu::GpuType>(name: &str, binding: u32) -> Self {
        let mut structs = Vec::new();
        T::collect_structs(&mut structs);
        Self {
            name: name.into(),
            binding,
            kind: MaterialBindingKind::Uniform,
            wgsl_type: T::wgsl_type().into_owned(),
            structs,
        }
    }

    /// Texture (`dim`) + its sampler at `binding + 1`.
    pub fn texture(name: &str, binding: u32, dim: &'static str) -> [Self; 2] {
        [
            Self {
                name: name.into(),
                binding,
                kind: MaterialBindingKind::Texture { dim },
                wgsl_type: String::new(),
                structs: Vec::new(),
            },
            Self {
                name: format!("{name}_sampler"),
                binding: binding + 1,
                kind: MaterialBindingKind::Sampler,
                wgsl_type: String::new(),
                structs: Vec::new(),
            },
        ]
    }

    /// Read-only storage texture (WGSL `format`, `dim` `2d`/`3d`).
    pub fn storage_texture(
        name: &str,
        binding: u32,
        format: &'static str,
        dim: &'static str,
    ) -> Self {
        Self {
            name: name.into(),
            binding,
            kind: MaterialBindingKind::StorageTexture { format, dim },
            wgsl_type: String::new(),
            structs: Vec::new(),
        }
    }

    /// Read-only storage of `T`.
    pub fn storage<T: prism_gpu::GpuType>(name: &str, binding: u32) -> Self {
        let mut b = Self::uniform::<T>(name, binding);
        b.kind = MaterialBindingKind::StorageRead;
        b
    }

    /// WESL declaration.
    pub fn declaration(&self) -> String {
        let head = format!(
            "@group(constants::MATERIAL_BIND_GROUP) @binding({})",
            self.binding
        );
        match &self.kind {
            MaterialBindingKind::Uniform => {
                format!("{head} var<uniform> {}: {};", self.name, self.wgsl_type)
            }
            MaterialBindingKind::Texture { dim } => {
                format!("{head} var {}: texture_{dim}<f32>;", self.name)
            }
            MaterialBindingKind::Sampler => format!("{head} var {}: sampler;", self.name),
            MaterialBindingKind::StorageRead => format!(
                "{head} var<storage, read> {}: array<{}>;",
                self.name, self.wgsl_type
            ),
            MaterialBindingKind::StorageTexture { format, dim } => format!(
                "{head} var {}: texture_storage_{dim}<{format}, read>;",
                self.name
            ),
        }
    }
}

/// Source of `prism_generated::<name>`: imports of `GpuType`s from other modules, inline
/// structs and the `var`s.
pub fn generate_material_module(name: &str, bindings: &[MaterialBinding]) -> String {
    let mut imports: Vec<String> = Vec::new();
    let mut inline: Vec<&StructDef> = Vec::new();
    for d in bindings.iter().flat_map(|b| &b.structs) {
        match d.module {
            Some(m) => {
                let line = format!("import {m}::{};", d.name);
                if !imports.contains(&line) {
                    imports.push(line);
                }
            }
            None => {
                if !inline.iter().any(|x| x.name == d.name) {
                    inline.push(d);
                }
            }
        }
    }
    let mut s = format!(
        "// Generated by Prism from `#[derive(SurfaceMaterial)]` (material `{name}`). \
         Do not edit.\n"
    );
    for i in &imports {
        s.push_str(i);
        s.push('\n');
    }
    s.push('\n');
    for d in inline {
        s.push_str(&d.source);
        s.push('\n');
    }
    for b in bindings {
        s.push_str(&b.declaration());
        s.push('\n');
    }
    // `#[instance]`: accessor by `MeshTag` (`SurfaceInput.tag`/`VertexInput.tag`).
    if let Some(b) = bindings.iter().find(|b| {
        b.binding == crate::instance::INSTANCE_BINDING && b.kind == MaterialBindingKind::StorageRead
    }) {
        s.push_str(&format!(
            "\nfn instance_at(tag: u32) -> {ty} {{\n    return {name}[tag];\n}}\n",
            ty = b.wgsl_type,
            name = b.name
        ));
    }
    s
}

/// A surface material: implemented by `#[derive(SurfaceMaterial)]` together with
/// `bevy::pbr::Material` and `AsBindGroup` (see the [module](self)). Register it with
/// [`add_surface_material`](crate::plugin::SurfaceMaterialAppExt::add_surface_material).
pub trait SurfaceMaterial: Asset + Clone + crate::fields::MatFields {
    /// Name (`prism_generated::<name>`).
    const NAME: &'static str;
    /// Per-type configuration.
    fn info() -> SurfaceMaterialInfo;
    /// Material-group bindings declared in `prism_generated::<name>`.
    fn bindings() -> Vec<MaterialBinding>;
    /// `(module, source)` of `prism_generated::<name>`.
    fn generated_module() -> (String, String) {
        (
            format!("prism_generated::{}", Self::NAME),
            generate_material_module(Self::NAME, &Self::bindings()),
        )
    }
    /// This instance's blend (the type's, or the `#[blend]` field).
    fn blend(&self) -> Blend {
        Self::info().blend
    }
    /// Names of the `MaterialGlobals` from `#[material(globals(..))]`, in binding order 110..
    /// (used when validating the user module, [`crate::codegen::validate`]).
    fn globals() -> Vec<&'static str> {
        Vec::new()
    }
    /// Publishes the `GpuType`s/globals used (called by `add_surface_material`).
    fn register_types(_app: &mut App) {}
    /// Compute resources this instance reads (`#[storage(read)]` and `#[texture]` on
    /// `GpuTexture`): its consumer in the graph ([`crate::consumer`]).
    fn gpu_reads(&self) -> Vec<prism_graph::GpuResource> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_follow_blend_model_and_sides() {
        let mut info = SurfaceMaterialInfo::new("t", "materials/t.wesl");
        let (f, c) = info.flags(Blend::Masked(0.25));
        let f = StandardMaterialFlags::from_bits_retain(f);
        assert!(
            f.contains(StandardMaterialFlags::ALPHA_MODE_MASK | StandardMaterialFlags::FOG_ENABLED)
        );
        assert_eq!(c, 0.25);
        info.model = ShadingModel::Unlit;
        info.double_sided = true;
        info.fog = false;
        let f = StandardMaterialFlags::from_bits_retain(info.flags(Blend::Opaque).0);
        assert!(f.contains(StandardMaterialFlags::UNLIT | StandardMaterialFlags::DOUBLE_SIDED));
        assert!(!f.contains(StandardMaterialFlags::FOG_ENABLED));
        for m in [
            AlphaMode::Opaque,
            AlphaMode::Mask(0.3),
            AlphaMode::Blend,
            AlphaMode::Add,
        ] {
            assert_eq!(Blend::from(m).alpha_mode(), m);
        }
    }

    #[test]
    fn render_method_falls_back_to_forward() {
        let mut info = SurfaceMaterialInfo::new("t", "materials/t.wesl");
        assert_eq!(info.opaque_render_method(), OpaqueRendererMethod::Auto);
        info.features.subsurface = true;
        assert_eq!(info.opaque_render_method(), OpaqueRendererMethod::Forward);
        info.render_method = RenderMethod::Deferred;
        assert_eq!(info.opaque_render_method(), OpaqueRendererMethod::Deferred);
        // Custom lighting: always forward.
        info.model = ShadingModel::Toon;
        assert_eq!(info.opaque_render_method(), OpaqueRendererMethod::Forward);
        assert_eq!(info.template_spec().model, ShadingModel::Toon);
    }

    #[test]
    fn shading_model_names() {
        for m in ShadingModel::ALL {
            assert_eq!(ShadingModel::from_name(m.name()), Some(m));
            assert_eq!(
                m.builtin_module().is_some(),
                m.custom_light() && m != ShadingModel::Custom
            );
        }
        assert_eq!(ShadingModel::from_name("toon"), None);
    }

    #[test]
    fn module_declares_bindings() {
        let mut b = vec![MaterialBinding::uniform::<Vec4>("params", 0)];
        b.extend(MaterialBinding::texture("albedo", 1, "2d"));
        b.push(MaterialBinding::storage::<u32>("cells", 3));
        let src = generate_material_module("rock", &b);
        assert!(src.contains(
            "@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> params: vec4<f32>;"
        ));
        assert!(src.contains("@binding(1) var albedo: texture_2d<f32>;"));
        assert!(src.contains("@binding(2) var albedo_sampler: sampler;"));
        assert!(src.contains("@binding(3) var<storage, read> cells: array<u32>;"));
    }
}
