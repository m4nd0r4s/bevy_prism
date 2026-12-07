//! [`DynamicSurfaceMaterial`]: a material without a Rust type (`docs/phase-4-design.md` §2.4).
//!
//! The definition ([`DynamicSurfaceDef`]: name, shader, model/cull, params, textures, variants)
//! becomes the exact layout of the material group and the `prism_generated::<name>` module, through
//! the same generation as the derive ([`prism_material::material::generate_material_module`] and
//! the [`prism_material::codegen`] templates). Drawing goes through the type-erased path of
//! [`prism_bevy_compat::dynamic_material`] (spike P4a): `MaterialProperties` per asset, so two
//! dynamic materials with different layouts coexist in the same frame.
//!
//! ```ron
//! // assets/materials/lava.mat.ron
//! (
//!     shader: "materials/lava.wesl",       // instead of `type`
//!     model: Lit, blend: Opaque, cull: Back,
//!     reads_scene_color: false, prepass: true, shadows: true, oit: true,
//!     params: ( flow_speed: 2.0, tint: Rgba(1.0, 0.3, 0.05, 1.0), uv_scale: (4.0, 4.0), steps: U32(8) ),
//!     textures: ( noise: "textures/noise.png" ),
//!     variants: ( hot: true ),
//!     ui: ( flow_speed: Range(0.0, 8.0) ),
//! )
//! ```
//!
//! - Param types are inferred from the literal ([`crate::value::infer`]); integers are explicit.
//! - Every sampled texture is optional in the shader: the `HAS_<NAME>` def says whether there is
//!   an image (without one, the `FallbackImage`). `name: "path"` is a `texture_2d`;
//!   `Cube("path")`, `D3("path")` and `D2Array("path")` are the other dimensions (`#[texture(dim =
//!   ..)]`), and `Storage("rgba8unorm")` / `Storage3d("rgba8unorm")` declare a read-only storage
//!   texture a kernel writes (`#[storage_texture(read, ..)]` over a `GpuTexture`: no image in the
//!   file, the material is a consumer in the compute graph).
//! - `bool`, `U32(..)`, `I32(..)` variants (defs as in the typed case), and an enum:
//!   `quality: Enum(Medium, (Low, Medium, High))` (the value, then the variants: defs `QUALITY` =
//!   the index and one `QUALITY_<VARIANT>` flag, as a `GpuType` enum gives).
//! - `instances: ( wetness: 0.0 )` declares per-entity values (`#[instance]`): the
//!   `<Name>Instance` array at binding 100, read as `<name>::instance_at(in.tag).wetness`. The
//!   values are the default of an entity; [`DynamicInstance`](crate::DynamicInstance) sets them per entity.
//! - `globals: ("weather")`: `globals(Weather)` by the name of the
//!   [`MaterialGlobals`](prism_material::globals::MaterialGlobals).
//! - Root keys of `#[material(..)]`: `double_sided`, `fog`, `depth_write`, `depth_test`,
//!   `render_method: Auto | Forward | Deferred`, `sort_bias`, `features: (clearcoat, anisotropy,
//!   transmission, subsurface)`, besides `model`, `cull`, `blend`, `reads_scene_color`,
//!   `prepass`, `shadows` and `oit`.
//! - A `Mat4(c0, c1, c2, c3)` param is a matrix (each column `(x, y, z, w)`).
//! - The name (`prism_generated::<name>`) is the file's `name:` or the shader's file name.
//! - `model: Lit | Unlit | Custom | Toon | Foliage | Cloth` (`Custom` needs a `light()` in the
//!   module; a wrong signature is the `prism::light` error with `file:line`), and the booleans
//!   `reads_scene_color`, `prepass`, `shadows`, `oit` are the `#[material(..)]` attributes of the
//!   same name (prism-0cz.36, prism-0cz.38). `reads_scene_color: true` puts the material in the
//!   `Transmissive3d` phase and wants `prepass: false` (a warning at registration otherwise).
//! - Limits: no `#[storage]` (v0.8.0, with compute graphs), not bindless.
//! - Two definitions with the same name and different layouts both draw: the second gets its own
//!   module `prism_generated::<name>__<id>` and its own copy of the user module (one module per
//!   definition, prism-c9z.11).

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use bevy::asset::io::Reader;
use bevy::asset::{AsAssetId, AssetLoader, AssetPath, LoadContext};
use bevy::prelude::*;
pub use prism_bevy_compat::dynamic_material::SurfaceTextureDim;
use prism_bevy_compat::dynamic_material::{
    ErasedBinding, ErasedSurfaceDesc, ErasedSurfacePlugin, ErasedSurfaceSource,
    storage_texture_format,
};
use prism_bevy_compat::material::{
    MeshPipelineKey, MeshVertexBufferLayoutRef, RenderPipelineDescriptor, ShaderDefVal,
    SpecializedMeshPipelineError,
};
use prism_gpu::GpuLayout;
use prism_gpu::layout::{FieldInfo, StructDef, WgslField, struct_decl, struct_layout_dyn};
use prism_material::MaterialKind;
use prism_material::codegen::{
    SurfaceTemplateSpec, SurfaceUserModules, TemplatePass, generate, template_handle,
};
use prism_material::material::{
    Blend, Cull, MaterialBinding, MaterialBindingKind, RenderMethod, ShadingModel, SurfaceFeatures,
    SurfaceMaterialInfo, generate_material_module,
};
use prism_material::plugin::{
    SurfaceHooks, SurfaceValidation, UserModuleLayout, register_templates,
};
use prism_material::specialize::{SurfaceRenderState, specialize_surface_material};
use prism_shader::GeneratedModules;

use crate::chain::{self, ChainFile};
use crate::doc::MatDoc;
use crate::error::MatError;
use crate::value::{self, Changed, Lit, MatSetError, MatType, MatValue, Section};

/// `&'static str` for names that live as long as the app (`SurfaceMaterialInfo` and the struct
/// generator require `'static`). Each string is stored once.
pub(crate) fn intern(s: &str) -> &'static str {
    static SET: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut set = SET
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(x) = set.get(s) {
        return x;
    }
    let leaked: &'static str = Box::leak(s.to_string().into_boxed_str());
    set.insert(leaked);
    leaked
}

/// A declared param.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamDecl {
    /// Name.
    pub name: String,
    /// Type (`F32`, `U32`, `I32`, `Vec2`, `Vec3`, `Vec4`, `Color`, `Mat4`).
    pub ty: MatType,
}

/// A declared texture: sampled (`texture_<dim><f32>` + sampler; def `HAS_<NAME>`) or, with
/// [`Self::storage`], a read-only storage texture (`textureLoad`, no sampler, no def).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureDecl {
    /// Name.
    pub name: String,
    /// Dimension (`D2`, `Cube`, `D3`, `D2Array`; a storage texture is `D2` or `D3`).
    pub dim: SurfaceTextureDim,
    /// `Some("rgba8unorm")`: a read-only storage texture of that WGSL format
    /// (`#[storage_texture(read, format = ..)]`).
    pub storage: Option<&'static str>,
    /// Written by a kernel (a `GpuTexture` in the typed material): the material is a consumer of
    /// the image in the compute graph. A storage texture always is.
    pub gpu: bool,
}

impl TextureDecl {
    /// A sampled `texture_2d` (the default).
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            dim: SurfaceTextureDim::D2,
            storage: None,
            gpu: false,
        }
    }

    /// Reads from a kernel's output: the material joins the compute graph as a consumer.
    pub fn is_gpu(&self) -> bool {
        self.gpu || self.storage.is_some()
    }

    /// Bindings it takes (a sampled texture also has its sampler).
    fn slots(&self) -> u32 {
        if self.storage.is_some() { 1 } else { 2 }
    }

    /// How it is written in a `.mat.ron`, around its path: `None` for a plain `texture_2d`.
    pub(crate) fn ron_wrap(&self) -> Option<&'static str> {
        match (self.storage, self.dim) {
            (Some(_), _) => None,
            (None, SurfaceTextureDim::D2) => None,
            (None, SurfaceTextureDim::Cube) => Some("Cube"),
            (None, SurfaceTextureDim::D3) => Some("D3"),
            (None, SurfaceTextureDim::D2Array) => Some("D2Array"),
        }
    }
}

/// A declared variant (`Bool`, `U32`, `I32` or an enum).
#[derive(Clone, Debug, PartialEq)]
pub struct VariantDecl {
    /// Name (the def is the upper-case name).
    pub name: String,
    /// Type.
    pub ty: MatType,
}

/// Definition of a dynamic material: it becomes the layout and the generated module.
#[derive(Clone, Debug)]
pub struct DynamicSurfaceDef {
    /// Name: the file's `name:` (or the shader's file stem), what the user module writes in
    /// `import prism_generated::<name>;`.
    pub name: String,
    /// The module this definition's layout is generated into, `prism_generated::<module>`: the
    /// name, unless another live definition has the same name and a different layout (then
    /// `<name>__<id>`, see [`Self::renamed`]). Everything that was keyed by name (templates,
    /// pipelines, the instance buffer, the debug id) is keyed by this.
    pub module: String,
    /// Asset path of the user module.
    pub shader: String,
    /// Configuration (model, cull, ..; the type's blend is the instances' default).
    pub info: SurfaceMaterialInfo,
    /// Params, in uniform order.
    pub params: Vec<ParamDecl>,
    /// Textures, in binding order.
    pub textures: Vec<TextureDecl>,
    /// Variants.
    pub variants: Vec<VariantDecl>,
    /// `#[instance]` values (binding 100, `<name>::instance_at(in.tag)`), in struct order.
    pub instances: Vec<ParamDecl>,
    /// Names of the `MaterialGlobals` (`globals(..)`), bound at 110.. in this order.
    pub globals: Vec<String>,
    /// Inspector metadata (`ui: ( name: Range(a, b) )`).
    pub ui: Vec<(String, (f64, f64))>,
    id: u64,
}

impl PartialEq for DynamicSurfaceDef {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

fn param_info(ty: &MatType) -> Option<(FieldInfo, &'static str)> {
    Some(match ty {
        MatType::F32 => (FieldInfo::of::<f32>(), "f32"),
        MatType::U32 => (FieldInfo::of::<u32>(), "u32"),
        MatType::I32 => (FieldInfo::of::<i32>(), "i32"),
        MatType::Vec2 => (FieldInfo::of::<Vec2>(), "vec2<f32>"),
        MatType::Vec3 => (FieldInfo::of::<Vec3>(), "vec3<f32>"),
        MatType::Vec4 | MatType::Color => (FieldInfo::of::<Vec4>(), "vec4<f32>"),
        MatType::Mat4 => (FieldInfo::of::<Mat4>(), "mat4x4<f32>"),
        _ => return None,
    })
}

fn camel(name: &str) -> String {
    name.split('_')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut c = p.chars();
            c.next()
                .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
                .unwrap_or_default()
        })
        .collect()
}

fn check_ident(what: &str, s: &str) -> Result<(), String> {
    let ok = !s.is_empty()
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "{what} `{s}` is not a WESL identifier (snake_case)"
        ))
    }
}

impl DynamicSurfaceDef {
    /// Empty definition `name` with the user module `shader` (asset path).
    pub fn new(name: &str, shader: &str) -> Self {
        let mut d = Self {
            name: name.to_string(),
            module: name.to_string(),
            shader: shader.to_string(),
            info: SurfaceMaterialInfo::new(intern(name), intern(shader)),
            params: Vec::new(),
            textures: Vec::new(),
            variants: Vec::new(),
            instances: Vec::new(),
            globals: Vec::new(),
            ui: Vec::new(),
            id: 0,
        };
        d.rehash();
        d
    }

    /// Adds a param.
    pub fn with_param(mut self, name: &str, ty: MatType) -> Self {
        self.params.push(ParamDecl {
            name: name.to_string(),
            ty,
        });
        self.rehash();
        self
    }

    /// Adds a sampled `texture_2d`.
    pub fn with_texture(self, name: &str) -> Self {
        self.with_texture_decl(TextureDecl::new(name))
    }

    /// Adds a sampled texture of dimension `dim` (`#[texture(dim = ..)]`).
    pub fn with_texture_dim(self, name: &str, dim: SurfaceTextureDim) -> Self {
        self.with_texture_decl(TextureDecl {
            dim,
            ..TextureDecl::new(name)
        })
    }

    /// Adds a read-only storage texture of WGSL `format` that a kernel writes
    /// (`#[storage_texture(read, format = ..)]` over a `GpuTexture`).
    pub fn with_storage_texture(
        self,
        name: &str,
        format: &'static str,
        dim: SurfaceTextureDim,
    ) -> Self {
        self.with_texture_decl(TextureDecl {
            name: name.to_string(),
            dim,
            storage: Some(format),
            gpu: true,
        })
    }

    /// Adds a texture declaration as it is.
    pub fn with_texture_decl(mut self, decl: TextureDecl) -> Self {
        self.textures.push(decl);
        self.rehash();
        self
    }

    /// Adds a per-entity value (`#[instance]`).
    pub fn with_instance(mut self, name: &str, ty: MatType) -> Self {
        self.instances.push(ParamDecl {
            name: name.to_string(),
            ty,
        });
        self.rehash();
        self
    }

    /// Adds a `MaterialGlobals` by name (`globals(Weather)` is `"weather"`).
    pub fn with_global(mut self, name: &str) -> Self {
        self.globals.push(name.to_string());
        self.rehash();
        self
    }

    /// The suffix of a preview material's module (proposal §9.1, answer 14).
    pub const PREVIEW_SUFFIX: &'static str = "__preview";

    /// This definition as a **preview** material: the module is `<name>__preview`, so it draws
    /// next to the live material of the same graph with a layout (and a user module) of its own.
    #[must_use]
    pub fn previewed(&self) -> Self {
        let mut d = self.clone();
        d.module = format!("{}{}", self.name, Self::PREVIEW_SUFFIX);
        d.info.name = intern(&d.module);
        d.rehash();
        d
    }

    /// The suffix of the module of the material that previews **one node** on the material's
    /// sphere (`<name>__node`): another module than the atlas's, so both draw at once.
    pub const NODE_PREVIEW_SUFFIX: &'static str = "__node";

    /// This definition as an editor **preview** material (session G7): in the module
    /// `<name><suffix>`, with the user module in memory (`prism_gen/<module>_user.wesl`, see
    /// [`register_preview`]) so no graph-following system takes it for the graph's own material,
    /// `Unlit` (the preview writes its value in `emissive`), with no prepass, shadows or scene
    /// read, and without `#[instance]` values (a tile's `MeshTag` is not an instance slot: the
    /// preview reads their defaults). `light_param` adds a `vec3<f32>` param of that name (zero
    /// until set) for the rotatable light of a light node's preview, unless the graph has one.
    #[must_use]
    pub fn as_preview(&self, suffix: &str, light_param: Option<&str>) -> Self {
        let mut d = self.clone();
        d.module = format!("{}{suffix}", self.name);
        d.shader = format!("prism_gen/{}_user.wesl", d.module);
        d.instances.clear();
        if let Some(p) = light_param
            && !d.params.iter().any(|x| x.name == p)
        {
            d.params.push(ParamDecl {
                name: p.to_string(),
                ty: MatType::Vec3,
            });
        }
        d.info.model = prism_material::ShadingModel::Unlit;
        d.info.blend = Blend::Opaque;
        d.info.cull = Cull::None;
        d.info.double_sided = false;
        d.info.fog = false;
        d.info.prepass = false;
        d.info.shadows = false;
        d.info.oit = false;
        d.info.reads_scene_color = false;
        d.info.name = intern(&d.module);
        d.info.shader = intern(&d.shader);
        d.rehash();
        d
    }

    /// This definition in its own module `<name>__<id>` (what two definitions with the same name
    /// and different layouts do, so each draws with its own).
    #[must_use]
    pub fn renamed(&self) -> Self {
        let mut d = self.clone();
        if d.module != d.name {
            return d;
        }
        d.module = format!("{}__{:08x}", self.name, self.id as u32);
        d.info.name = intern(&d.module);
        d.rehash();
        d
    }

    /// Adds a variant.
    pub fn with_variant(mut self, name: &str, ty: MatType) -> Self {
        self.variants.push(VariantDecl {
            name: name.to_string(),
            ty,
        });
        self.rehash();
        self
    }

    /// Changes the configuration (model, cull, default blend, ...); `name`/`shader` stay.
    pub fn with_info(mut self, f: impl FnOnce(&mut SurfaceMaterialInfo)) -> Self {
        f(&mut self.info);
        self.info.name = intern(&self.module);
        self.info.shader = intern(&self.shader);
        self.rehash();
        self
    }

    /// Hash of the definition (layout, shader and configuration): the pipeline key's `def_id`.
    pub fn id(&self) -> u64 {
        self.id
    }

    fn rehash(&mut self) {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.name.hash(&mut h);
        self.module.hash(&mut h);
        self.shader.hash(&mut h);
        format!("{:?}", self.info).hash(&mut h);
        for p in &self.params {
            p.name.hash(&mut h);
            p.ty.describe().hash(&mut h);
        }
        for t in &self.textures {
            t.name.hash(&mut h);
            format!("{:?}{:?}{}", t.dim, t.storage, t.gpu).hash(&mut h);
        }
        for v in &self.variants {
            v.name.hash(&mut h);
            match &v.ty {
                MatType::Enum(vs) => vs.hash(&mut h),
                t => t.describe().hash(&mut h),
            }
        }
        for i in &self.instances {
            "instance".hash(&mut h);
            i.name.hash(&mut h);
            i.ty.describe().hash(&mut h);
        }
        for g in &self.globals {
            "global".hash(&mut h);
            g.hash(&mut h);
        }
        self.id = h.finish();
    }

    /// Checks names and types (WESL identifiers, accepted types, duplicate names).
    pub fn validate(&self) -> Result<(), String> {
        check_ident("the material name", &self.name)?;
        let mut seen = HashSet::new();
        for p in &self.params {
            check_ident("the param", &p.name)?;
            if param_info(&p.ty).is_none() {
                return Err(format!(
                    "param `{}`: type {} cannot go in a uniform",
                    p.name,
                    p.ty.describe()
                ));
            }
            if !seen.insert(p.name.as_str()) {
                return Err(format!("`{}` declared twice", p.name));
            }
        }
        for t in &self.textures {
            check_ident("the texture", &t.name)?;
            if !seen.insert(t.name.as_str()) {
                return Err(format!("`{}` declared twice", t.name));
            }
            if let Some(f) = t.storage {
                if storage_texture_format(f).is_none() {
                    return Err(format!(
                        "texture `{}`: `{f}` is not a storage texture format a material can read \
                         (rgba8unorm, rgba16float, r32float, ..)",
                        t.name
                    ));
                }
                if !matches!(t.dim, SurfaceTextureDim::D2 | SurfaceTextureDim::D3) {
                    return Err(format!(
                        "texture `{}`: a storage texture is `2d` or `3d`",
                        t.name
                    ));
                }
            }
        }
        for v in &self.variants {
            if !matches!(
                v.ty,
                MatType::Bool | MatType::U32 | MatType::I32 | MatType::Enum(_)
            ) {
                return Err(format!(
                    "variant `{}`: only bool, U32(..), I32(..) or an enum in a dynamic material",
                    v.name
                ));
            }
            if let MatType::Enum(vs) = &v.ty {
                if vs.is_empty() {
                    return Err(format!("variant `{}`: an enum without variants", v.name));
                }
                for (name, _) in vs.iter() {
                    check_ident("the enum variant", name)?;
                }
            }
            if !seen.insert(v.name.as_str()) {
                return Err(format!("`{}` declared twice", v.name));
            }
        }
        let mut inst = HashSet::new();
        for i in &self.instances {
            check_ident("the instance value", &i.name)?;
            if param_info(&i.ty).is_none() {
                return Err(format!(
                    "instance `{}`: type {} cannot go in the instance array",
                    i.name,
                    i.ty.describe()
                ));
            }
            if !inst.insert(i.name.as_str()) {
                return Err(format!("instance `{}` declared twice", i.name));
            }
        }
        for g in &self.globals {
            check_ident("the global", g)?;
        }
        if self.globals.len() > 16 {
            return Err("at most 16 globals".into());
        }
        let mut slots = 1;
        for t in &self.textures {
            slots += t.slots();
        }
        if slots > 100 {
            return Err("user bindings go past 99 (range 0-99)".into());
        }
        // The typed derive's rules (`#[material(..)]`): the light loop has no features, and a
        // custom lighting model is always forward.
        if self.info.model.custom_light() {
            let f = self.info.features;
            if f.clearcoat || f.anisotropy || f.transmission || f.subsurface {
                return Err(format!(
                    "model {} does not support `features(..)`: the light@1 lighting loop has no \
                     clearcoat, anisotropy, transmission or subsurface; use model Lit for these \
                     features",
                    self.info.model.name()
                ));
            }
            if self.info.render_method == RenderMethod::Deferred {
                return Err(format!(
                    "model {} is always forward (the deferred lighting pass belongs to Bevy): \
                     remove `render_method: Deferred`",
                    self.info.model.name()
                ));
            }
        }
        Ok(())
    }

    /// The `.mat.ron` root lines (indented, one per key) for the configuration that differs from
    /// the defaults (`reads_scene_color`, `prepass`, `shadows`, `oit`, `double_sided`, `fog`,
    /// `depth_write`, `depth_test`, `render_method`, `sort_bias`, `features`), for "Save as".
    pub fn info_flags_ron(&self) -> String {
        let d = SurfaceMaterialInfo::new("", "");
        let i = &self.info;
        let flags = [
            (
                "reads_scene_color",
                i.reads_scene_color,
                d.reads_scene_color,
            ),
            ("prepass", i.prepass, d.prepass),
            ("shadows", i.shadows, d.shadows),
            ("oit", i.oit, d.oit),
            ("double_sided", i.double_sided, d.double_sided),
            ("fog", i.fog, d.fog),
            ("depth_write", i.depth_write, d.depth_write),
            ("depth_test", i.depth_test, d.depth_test),
        ];
        let mut out: String = flags
            .iter()
            .filter(|(_, n, w)| n != w)
            .map(|(k, n, _)| format!("    {k}: {n},\n"))
            .collect();
        if i.render_method != d.render_method {
            out.push_str(&format!("    render_method: {:?},\n", i.render_method));
        }
        if i.sort_bias != d.sort_bias {
            out.push_str(&format!(
                "    sort_bias: {},\n",
                value::write_f32(i.sort_bias)
            ));
        }
        if i.features != d.features {
            let f = i.features;
            let on: Vec<&str> = [
                ("clearcoat", f.clearcoat),
                ("anisotropy", f.anisotropy),
                ("transmission", f.transmission),
                ("subsurface", f.subsurface),
            ]
            .into_iter()
            .filter(|(_, b)| *b)
            .map(|(n, _)| n)
            .collect();
            out.push_str(&format!("    features: ({}),\n", on.join(", ")));
        }
        out
    }

    /// The `instances: ( .. )`, `globals: (..)` and textures-of-other-kinds lines are written by
    /// the saver from the values; this is the declaration part of the head (`globals`).
    pub fn globals_ron(&self) -> String {
        if self.globals.is_empty() {
            return String::new();
        }
        let g: Vec<String> = self.globals.iter().map(|g| format!("{g:?}")).collect();
        format!("    globals: ({}),\n", g.join(", "))
    }

    /// Name of the uniform struct (`<Name>Params`, as in the derive).
    pub fn params_struct(&self) -> String {
        format!("{}Params", camel(&self.name))
    }

    /// `(offsets, size)` of the uniform (params + `alpha_cutoff` + `flags`, `uniform` layout).
    fn uniform_layout(&self) -> (Vec<u64>, u64) {
        let mut fields: Vec<FieldInfo> = self
            .params
            .iter()
            .filter_map(|p| param_info(&p.ty).map(|x| x.0))
            .collect();
        fields.push(FieldInfo::of::<f32>());
        fields.push(FieldInfo::of::<u32>());
        let (offsets, size, _) = struct_layout_dyn(&fields, true);
        (offsets, size)
    }

    /// Name of the instance struct (`<Name>Instance`, as in the derive).
    pub fn instance_struct(&self) -> String {
        format!("{}Instance", camel(&self.name))
    }

    /// `(offsets, size)` of one element of the instance array (`storage` layout, `auto_pad`'s).
    pub(crate) fn instance_layout(&self) -> (Vec<u64>, u64) {
        let fields: Vec<FieldInfo> = self
            .instances
            .iter()
            .filter_map(|p| param_info(&p.ty).map(|x| x.0))
            .collect();
        let (offsets, size, _) = struct_layout_dyn(&fields, false);
        (offsets, size)
    }

    /// The material group's bindings (the same ones the derive would generate).
    pub fn bindings(&self) -> Vec<MaterialBinding> {
        let (offsets, size) = self.uniform_layout();
        let mut wfields: Vec<WgslField> = self
            .params
            .iter()
            .filter_map(|p| {
                param_info(&p.ty).map(|(info, ty)| WgslField {
                    name: intern(&p.name),
                    ty: ty.into(),
                    info,
                })
            })
            .collect();
        wfields.push(WgslField {
            name: "alpha_cutoff",
            ty: f32::wgsl_type(),
            info: FieldInfo::of::<f32>(),
        });
        wfields.push(WgslField {
            name: "flags",
            ty: u32::wgsl_type(),
            info: FieldInfo::of::<u32>(),
        });
        let sname = intern(&self.params_struct());
        let mut out = vec![MaterialBinding {
            name: "params".into(),
            binding: 0,
            kind: MaterialBindingKind::Uniform,
            wgsl_type: sname.to_string(),
            structs: vec![StructDef {
                name: sname,
                module: None,
                source: struct_decl(sname, &wfields, &offsets, size, true),
            }],
        }];
        let mut slot = 1;
        for t in &self.textures {
            match t.storage {
                Some(format) => out.push(MaterialBinding::storage_texture(
                    &t.name,
                    slot,
                    format,
                    t.dim.wgsl(),
                )),
                None => out.extend(MaterialBinding::texture(&t.name, slot, t.dim.wgsl())),
            }
            slot += t.slots();
        }
        if !self.instances.is_empty() {
            let (offsets, size) = self.instance_layout();
            let ifields: Vec<WgslField> = self
                .instances
                .iter()
                .filter_map(|p| {
                    param_info(&p.ty).map(|(info, ty)| WgslField {
                        name: intern(&p.name),
                        ty: ty.into(),
                        info,
                    })
                })
                .collect();
            let iname = intern(&self.instance_struct());
            out.push(MaterialBinding {
                name: "instances".into(),
                binding: prism_material::instance::INSTANCE_BINDING,
                kind: MaterialBindingKind::StorageRead,
                wgsl_type: iname.to_string(),
                structs: vec![StructDef {
                    name: iname,
                    module: None,
                    source: struct_decl(iname, &ifields, &offsets, size, false),
                }],
            });
        }
        out
    }

    /// `(module, source)` of `prism_generated::<name>`.
    pub fn generated_module(&self) -> (String, String) {
        (
            format!("prism_generated::{}", self.module),
            generate_material_module(&self.name, &self.bindings()),
        )
    }

    /// Bytes of the `params` uniform for `values` (in the order of [`Self::params`]).
    pub fn uniform_bytes(&self, values: &[MatValue], blend: Blend) -> Vec<u8> {
        let (flags, cutoff) = self.info.flags(blend);
        self.uniform_bytes_with(values, flags, cutoff)
    }

    /// Like [`Self::uniform_bytes`], with the uniform's `flags` and `alpha_cutoff` already
    /// computed (the 2D material's alpha mode in bits 0-1, [`Self::uniform_bytes`] otherwise).
    pub(crate) fn uniform_bytes_with(
        &self,
        values: &[MatValue],
        flags: u32,
        cutoff: f32,
    ) -> Vec<u8> {
        let (offsets, size) = self.uniform_layout();
        let mut out = vec![0u8; size as usize];
        put_values(&mut out, &offsets, values);
        let n = values.len();
        let mut put = |off: u64, b: &[u8]| {
            out[off as usize..off as usize + b.len()].copy_from_slice(b);
        };
        put(offsets[n], bytemuck::bytes_of(&cutoff));
        put(offsets[n + 1], bytemuck::bytes_of(&flags));
        out
    }

    /// The bytes of one element of the instance array for `values` (in the order of
    /// [`Self::instances`]): the `<Name>Instance` struct, `storage` layout.
    pub fn instance_bytes(&self, values: &[MatValue]) -> Vec<u8> {
        let (offsets, size) = self.instance_layout();
        let mut out = vec![0u8; size as usize];
        put_values(&mut out, &offsets, values);
        out
    }

    fn defaults(&self) -> (Vec<MatValue>, Vec<MatValue>) {
        (
            self.params.iter().map(|p| zero_value(&p.ty)).collect(),
            self.variants.iter().map(|v| zero_value(&v.ty)).collect(),
        )
    }
}

/// The zero of a param, instance or variant type.
fn zero_value(ty: &MatType) -> MatValue {
    match ty {
        MatType::F32 => MatValue::F32(0.0),
        MatType::U32 => MatValue::U32(0),
        MatType::I32 => MatValue::I32(0),
        MatType::Vec2 => MatValue::Vec2(Vec2::ZERO),
        MatType::Vec3 => MatValue::Vec3(Vec3::ZERO),
        MatType::Vec4 => MatValue::Vec4(Vec4::ZERO),
        MatType::Color => MatValue::Color(LinearRgba::BLACK),
        MatType::Mat4 => MatValue::Mat4(Mat4::IDENTITY),
        MatType::Enum(vs) => MatValue::Enum(vs[0].0.to_string()),
        _ => MatValue::Bool(false),
    }
}

/// Writes each value at its offset (a uniform's or an instance struct's fields).
fn put_values(out: &mut [u8], offsets: &[u64], values: &[MatValue]) {
    let mut put = |off: u64, b: &[u8]| {
        out[off as usize..off as usize + b.len()].copy_from_slice(b);
    };
    for (i, v) in values.iter().enumerate() {
        let off = offsets[i];
        match v {
            MatValue::F32(x) => put(off, bytemuck::bytes_of(x)),
            MatValue::U32(x) => put(off, bytemuck::bytes_of(x)),
            MatValue::I32(x) => put(off, bytemuck::bytes_of(x)),
            MatValue::Vec2(x) => put(off, bytemuck::cast_slice(&x.to_array())),
            MatValue::Vec3(x) => put(off, bytemuck::cast_slice(&x.to_array())),
            MatValue::Vec4(x) => put(off, bytemuck::cast_slice(&x.to_array())),
            MatValue::Color(c) => put(off, bytemuck::cast_slice(&c.to_f32_array())),
            MatValue::Mat4(m) => put(off, bytemuck::cast_slice(&m.to_cols_array())),
            _ => {}
        }
    }
}

/// Specialization data carried in the key (Bevy's `user_specialize` is a function pointer, with
/// no context).
#[derive(Debug)]
pub struct DynSpec {
    def_id: u64,
    info: SurfaceMaterialInfo,
    /// `(def, type)` of each variant (the derive uses `Bool`/`UInt`/`Int` by type).
    variants: Vec<(String, MatType)>,
    /// `(bit in the key's `has`, def)` of each sampled texture (`HAS_<NAME>`).
    textures: Vec<(u32, String)>,
    /// `(def of the slot, binding)` of each global.
    globals: Vec<(String, u32)>,
}

/// Pipeline key of a dynamic material: definition id + state + `HAS_*` + variants.
#[derive(Clone, Debug)]
pub struct DynKey {
    spec: Arc<DynSpec>,
    state: SurfaceRenderState,
    has: u64,
    variants: Vec<u32>,
    debug: prism_debug::DebugKey,
}

impl DynKey {
    /// The shader defs of the key, in the order of the generated `specialize`: variants, then
    /// `HAS_*`.
    pub(crate) fn shader_defs(&self) -> Vec<ShaderDefVal> {
        let mut defs: Vec<ShaderDefVal> = Vec::new();
        for ((name, ty), v) in self.spec.variants.iter().zip(&self.variants) {
            match ty {
                MatType::U32 => defs.push(ShaderDefVal::UInt(name.clone().into(), *v)),
                MatType::I32 => defs.push(ShaderDefVal::Int(name.clone().into(), *v as i32)),
                // As `GpuType`'s `ShaderDefSource`: the value, and one flag per variant.
                MatType::Enum(vs) => {
                    defs.push(ShaderDefVal::UInt(name.clone().into(), *v));
                    for (variant, value) in vs.iter() {
                        defs.push(ShaderDefVal::Bool(
                            format!("{name}_{}", prism_shader::shader_def_name(variant)).into(),
                            value == v,
                        ));
                    }
                }
                _ => defs.push(ShaderDefVal::Bool(name.clone().into(), *v != 0)),
            }
        }
        for (bit, name) in &self.spec.textures {
            defs.push(ShaderDefVal::Bool(
                name.clone().into(),
                self.has & (1 << bit) != 0,
            ));
        }
        for (name, binding) in &self.spec.globals {
            defs.extend(prism_gpu::globals::globals_shader_defs_named(
                name,
                prism_material::MATERIAL_BIND_GROUP,
                *binding,
            ));
        }
        defs
    }

    /// The material's module (`prism_generated::<module>`).
    #[cfg(feature = "2d")]
    pub(crate) fn name(&self) -> &'static str {
        self.spec.info.name
    }

    /// The debug part of the key (the 2D path adds the debug defs itself).
    #[cfg(feature = "2d")]
    pub(crate) fn debug(&self) -> prism_debug::DebugKey {
        self.debug
    }
}

impl PartialEq for DynKey {
    fn eq(&self, o: &Self) -> bool {
        self.spec.def_id == o.spec.def_id
            && self.state == o.state
            && self.has == o.has
            && self.variants == o.variants
            && self.debug == o.debug
    }
}
impl Eq for DynKey {}
impl Hash for DynKey {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.spec.def_id.hash(h);
        self.state.hash(h);
        self.has.hash(h);
        self.variants.hash(h);
        self.debug.hash(h);
    }
}

/// Material defined purely by data (file, inspector, shader graph).
#[derive(Asset, TypePath, Clone, Debug)]
pub struct DynamicSurfaceMaterial {
    def: Arc<DynamicSurfaceDef>,
    spec: Arc<DynSpec>,
    values: Vec<MatValue>,
    textures: Vec<Option<Handle<Image>>>,
    variants: Vec<MatValue>,
    /// The default of each `#[instance]` value (what an entity without a [`DynamicInstance`]
    /// value for it reads).
    instances: Vec<MatValue>,
    blend: Blend,
}

fn spec_of(def: &DynamicSurfaceDef) -> Arc<DynSpec> {
    Arc::new(DynSpec {
        def_id: def.id,
        info: def.info.clone(),
        variants: def
            .variants
            .iter()
            .map(|v| (v.name.to_ascii_uppercase(), v.ty.clone()))
            .collect(),
        textures: def
            .textures
            .iter()
            .enumerate()
            .filter(|(_, t)| t.storage.is_none())
            .map(|(i, t)| (i as u32, format!("HAS_{}", t.name.to_ascii_uppercase())))
            .collect(),
        globals: def
            .globals
            .iter()
            .enumerate()
            .map(|(i, g)| (g.clone(), 110 + i as u32))
            .collect(),
    })
}

impl DynamicSurfaceMaterial {
    /// Material with zeroed params, `false`/0 variants (the first one of an enum), zeroed
    /// instance defaults, no textures and the def's blend.
    pub fn new(def: DynamicSurfaceDef) -> Result<Self, MatError> {
        def.validate().map_err(MatError::Other)?;
        let (values, variants) = def.defaults();
        let instances = def
            .instances
            .iter()
            .map(|p| zero_value(&p.ty))
            .collect::<Vec<_>>();
        let spec = spec_of(&def);
        Ok(Self {
            blend: def.info.blend,
            textures: vec![None; def.textures.len()],
            def: Arc::new(def),
            spec,
            values,
            variants,
            instances,
        })
    }

    /// A copy of this material (values, textures and instance defaults) as a preview: its
    /// definition is in the module `<name>__preview` ([`DynamicSurfaceDef::previewed`]).
    #[must_use]
    pub fn previewed(&self) -> Self {
        let mut m = self.clone();
        m.with_def(self.def.previewed());
        m
    }

    /// A copy of this material (values and textures) as an editor preview: see
    /// [`DynamicSurfaceDef::as_preview`]. The added light param starts at zero.
    #[must_use]
    pub fn as_preview(&self, suffix: &str, light_param: Option<&str>) -> Self {
        let mut m = self.clone();
        let def = self.def.as_preview(suffix, light_param);
        while m.values.len() < def.params.len() {
            let ty = &def.params[m.values.len()].ty;
            m.values.push(zero_value(ty));
        }
        m.instances.clear();
        m.blend = Blend::Opaque;
        m.with_def(def);
        m
    }

    /// The same material in the module of `def` (a definition with the same layout, renamed by
    /// [`DynamicSurfaceDef::renamed`]).
    pub(crate) fn with_def(&mut self, def: DynamicSurfaceDef) {
        self.spec = spec_of(&def);
        self.def = Arc::new(def);
    }

    /// The definition.
    pub fn def(&self) -> &Arc<DynamicSurfaceDef> {
        &self.def
    }

    /// This instance's blend.
    pub fn blend(&self) -> Blend {
        self.blend
    }

    /// Changes this instance's blend.
    pub fn set_blend(&mut self, blend: Blend) -> Changed {
        if self.blend == blend {
            return Changed::No;
        }
        self.blend = blend;
        Changed::Yes
    }

    fn unknown(&self, name: &str) -> MatSetError {
        MatSetError::Unknown {
            name: name.to_string(),
            known: self
                .def
                .params
                .iter()
                .map(|p| p.name.clone())
                .chain(self.def.textures.iter().map(|t| t.name.clone()))
                .chain(self.def.variants.iter().map(|v| v.name.clone()))
                .chain(self.def.instances.iter().map(|v| v.name.clone()))
                .collect(),
        }
    }

    fn type_err(name: &str, ty: &MatType, v: &MatValue) -> MatSetError {
        MatSetError::Type {
            name: name.to_string(),
            expected: ty.describe().to_string(),
            got: format!("{v:?}"),
        }
    }

    /// Writes the param, texture or variant `name` (type checked against the definition; same
    /// value → [`Changed::No`]).
    pub fn set(&mut self, name: &str, v: impl Into<MatValue>) -> Result<Changed, MatSetError> {
        let v = v.into();
        if let Some(i) = self.def.params.iter().position(|p| p.name == name) {
            let ty = &self.def.params[i].ty;
            let c = v.coerce(ty).ok_or_else(|| Self::type_err(name, ty, &v))?;
            if self.values[i] == c {
                return Ok(Changed::No);
            }
            self.values[i] = c;
            return Ok(Changed::Yes);
        }
        if let Some(i) = self.def.textures.iter().position(|t| t.name == name) {
            let MatValue::Texture(h) = v else {
                return Err(Self::type_err(
                    name,
                    &MatType::Texture { optional: true },
                    &v,
                ));
            };
            if self.textures[i] == h {
                return Ok(Changed::No);
            }
            self.textures[i] = h;
            return Ok(Changed::Yes);
        }
        if self.def.variants.iter().any(|x| x.name == name) {
            return self.set_variant(name, v);
        }
        if let Some(i) = self.def.instances.iter().position(|p| p.name == name) {
            let ty = &self.def.instances[i].ty;
            let c = v.coerce(ty).ok_or_else(|| Self::type_err(name, ty, &v))?;
            if self.instances[i] == c {
                return Ok(Changed::No);
            }
            self.instances[i] = c;
            return Ok(Changed::Yes);
        }
        Err(self.unknown(name))
    }

    /// Current value of `name` (param, texture or variant).
    pub fn get(&self, name: &str) -> Option<MatValue> {
        if let Some(i) = self.def.params.iter().position(|p| p.name == name) {
            return Some(self.values[i].clone());
        }
        if let Some(i) = self.def.textures.iter().position(|t| t.name == name) {
            return Some(MatValue::Texture(self.textures[i].clone()));
        }
        if let Some(i) = self.def.variants.iter().position(|v| v.name == name) {
            return Some(self.variants[i].clone());
        }
        if let Some(i) = self.def.instances.iter().position(|v| v.name == name) {
            return Some(self.instances[i].clone());
        }
        None
    }

    /// Changes the texture `name`.
    pub fn set_texture(
        &mut self,
        name: &str,
        h: Option<Handle<Image>>,
    ) -> Result<Changed, MatSetError> {
        if !self.def.textures.iter().any(|t| t.name == name) {
            return Err(self.unknown(name));
        }
        self.set(name, MatValue::Texture(h))
    }

    /// Changes the variant `name` (new pipeline the first time the value appears).
    pub fn set_variant(
        &mut self,
        name: &str,
        v: impl Into<MatValue>,
    ) -> Result<Changed, MatSetError> {
        let v = v.into();
        let Some(i) = self.def.variants.iter().position(|x| x.name == name) else {
            return Err(self.unknown(name));
        };
        let ty = &self.def.variants[i].ty;
        let c = v.coerce(ty).ok_or_else(|| Self::type_err(name, ty, &v))?;
        if self.variants[i] == c {
            return Ok(Changed::No);
        }
        self.variants[i] = c;
        Ok(Changed::Yes)
    }

    /// All values, by name (params, textures, variants and `blend`), with each one's section.
    pub fn read(&self) -> Vec<(String, Section, MatValue)> {
        let mut out = Vec::new();
        for (p, v) in self.def.params.iter().zip(&self.values) {
            out.push((p.name.clone(), Section::Params, v.clone()));
        }
        for (t, h) in self.def.textures.iter().zip(&self.textures) {
            out.push((
                t.name.clone(),
                Section::Textures,
                MatValue::Texture(h.clone()),
            ));
        }
        for (d, v) in self.def.variants.iter().zip(&self.variants) {
            out.push((d.name.clone(), Section::Variants, v.clone()));
        }
        for (d, v) in self.def.instances.iter().zip(&self.instances) {
            out.push((d.name.clone(), Section::Instances, v.clone()));
        }
        out.push(("blend".into(), Section::Root, MatValue::Blend(self.blend)));
        out
    }

    /// The compute resources the material reads: the image of each texture a kernel writes (a
    /// `GpuTexture`), which makes the asset a consumer in the compute graph.
    pub fn gpu_reads(&self) -> Vec<prism_graph::GpuResource> {
        self.def
            .textures
            .iter()
            .zip(&self.textures)
            .filter(|(d, _)| d.is_gpu())
            .filter_map(|(_, h)| h.as_ref())
            .map(|h| prism_graph::GpuResource::Image(h.id()))
            .collect()
    }

    /// The default value of each `#[instance]` field, in the order of
    /// [`DynamicSurfaceDef::instances`].
    pub fn instance_defaults(&self) -> &[MatValue] {
        &self.instances
    }

    /// `true` if any of the material's textures is `image`.
    pub fn uses_image(&self, image: AssetId<Image>) -> bool {
        self.textures.iter().flatten().any(|h| h.id() == image)
    }

    /// Bytes of the `params` uniform with the given `flags` and `alpha_cutoff` (the 2D material's
    /// alpha mode lives in bits 0-1 of `flags`).
    #[cfg(feature = "2d")]
    pub(crate) fn uniform_bytes_with_flags(&self, flags: u32, cutoff: f32) -> Vec<u8> {
        self.def.uniform_bytes_with(&self.values, flags, cutoff)
    }

    /// The image of each texture, in binding order (`None` → the fallback).
    #[cfg(feature = "2d")]
    pub(crate) fn texture_ids(&self) -> impl Iterator<Item = Option<AssetId<Image>>> + '_ {
        self.textures.iter().map(|t| t.as_ref().map(Handle::id))
    }

    /// Bytes of the `params` uniform (to compare with the typed material).
    pub fn uniform_bytes(&self) -> Vec<u8> {
        self.def.uniform_bytes(&self.values, self.blend)
    }

    pub(crate) fn key(&self) -> DynKey {
        let mut has = 0u64;
        for (i, t) in self.textures.iter().enumerate() {
            if t.is_some() {
                has |= 1 << i;
            }
        }
        DynKey {
            spec: self.spec.clone(),
            state: self.def.info.render_state(),
            has,
            variants: self
                .variants
                .iter()
                .zip(&self.def.variants)
                .map(|(v, d)| match (v, &d.ty) {
                    (MatValue::Bool(b), _) => u32::from(*b),
                    (MatValue::U32(x), _) => *x,
                    (MatValue::I32(x), _) => *x as u32,
                    (MatValue::Enum(n), MatType::Enum(vs)) => vs
                        .iter()
                        .find(|(name, _)| name == n)
                        .map_or(0, |(_, value)| *value),
                    _ => 0,
                })
                .collect(),
            debug: prism_debug::DebugKey::current(),
        }
    }
}

impl ErasedSurfaceSource for DynamicSurfaceMaterial {
    type Key = DynKey;
    const ALLOCATOR_LABEL: &'static str = "prism_dynamic_material";

    fn describe(&self) -> ErasedSurfaceDesc<DynKey> {
        let info = &self.def.info;
        let mut bindings = vec![ErasedBinding::Uniform {
            binding: 0,
            bytes: self.uniform_bytes(),
        }];
        let mut slot = 1;
        for (decl, t) in self.def.textures.iter().zip(&self.textures) {
            let image = t.as_ref().map(Handle::id);
            bindings.push(match decl.storage {
                Some(format) => ErasedBinding::StorageTexture {
                    binding: slot,
                    format: storage_texture_format(format)
                        .expect("validated in DynamicSurfaceDef::validate"),
                    dim: decl.dim,
                    image,
                },
                None => ErasedBinding::Texture {
                    binding: slot,
                    dim: decl.dim,
                    image,
                },
            });
            slot += decl.slots();
        }
        if !self.def.instances.is_empty() {
            bindings.push(ErasedBinding::Storage {
                binding: prism_material::instance::INSTANCE_BINDING,
                buffer: crate::dyn_instance::array_handle(&self.def.module).id(),
            });
        }
        for (i, g) in self.def.globals.iter().enumerate() {
            bindings.push(ErasedBinding::Storage {
                binding: 110 + i as u32,
                buffer: prism_gpu::globals::globals_handle_named(g).id(),
            });
        }
        if prism_debug::ENABLED {
            // Debug buffer (Phase 4 §4.1): the same fragment-only binding 127 as the typed ones.
            bindings.push(ErasedBinding::FragmentStorage {
                binding: prism_debug::MATERIAL_DEBUG_BINDING,
                buffer: prism_debug::debug_buffer_handle().id(),
            });
        }
        ErasedSurfaceDesc {
            label: format!("{}_material", self.def.module),
            bindings,
            alpha_mode: self.blend.alpha_mode(),
            opaque_render_method: info.opaque_render_method(),
            depth_bias: info.sort_bias,
            reads_view_transmission_texture: info.reads_view_transmission_texture(),
            prepass: info.prepass,
            shadows: info.shadows,
            oit: info.oit,
            vertex_shader: template_handle(&self.def.module, TemplatePass::Vertex),
            fragment_shader: template_handle(&self.def.module, TemplatePass::Fragment),
            prepass_fragment_shader: template_handle(&self.def.module, TemplatePass::Prepass),
            key: self.key(),
        }
    }

    fn specialize(
        descriptor: &mut RenderPipelineDescriptor,
        layout: &MeshVertexBufferLayoutRef,
        mesh_key: MeshPipelineKey,
        key: &DynKey,
    ) -> Result<(), SpecializedMeshPipelineError> {
        let defs = key.shader_defs();
        specialize_surface_material(
            descriptor,
            layout,
            mesh_key,
            key.state,
            &key.spec.info,
            &defs,
        )?;
        prism_material::specialize::specialize_debug(
            descriptor,
            &key.debug,
            key.spec.info.name,
            prism_material::specialize::variant_id(key),
        );
        prism_material::record::record_pipeline(
            <DynamicSurfaceMaterial as TypePath>::type_path(),
            key.spec.info.name,
            descriptor,
            layout,
            mesh_key,
            key,
        );
        Ok(())
    }
}

/// A dynamic material asset: [`DynamicSurfaceMaterial`] (`Mesh3d`) or, with the `2d` feature,
/// `DynamicSurfaceMaterial2d` (`Mesh2d`). Both wrap the same definition and values; the code that
/// is the same for the two (definition registry, hot reload, save-back, the inspector) is
/// generic over this trait.
pub trait DynamicAsset: Asset + Clone {
    /// Where it draws.
    const KIND: MaterialKind;
    /// The shared definition and values.
    fn material(&self) -> &DynamicSurfaceMaterial;
    /// The shared definition and values, mutably.
    fn material_mut(&mut self) -> &mut DynamicSurfaceMaterial;
    /// Registers the generated module, the templates and the validation of `def`.
    #[doc(hidden)]
    fn register_def(world: &mut World, def: &DynamicSurfaceDef);
    /// The registry of definitions of this kind.
    #[doc(hidden)]
    fn defs(world: &mut World) -> Mut<'_, DynamicDefs>;
}

impl DynamicAsset for DynamicSurfaceMaterial {
    const KIND: MaterialKind = MaterialKind::Mesh3d;
    fn material(&self) -> &DynamicSurfaceMaterial {
        self
    }
    fn material_mut(&mut self) -> &mut DynamicSurfaceMaterial {
        self
    }
    fn register_def(world: &mut World, def: &DynamicSurfaceDef) {
        register_def(world, def);
    }
    fn defs(world: &mut World) -> Mut<'_, DynamicDefs> {
        world.get_resource_or_init::<DynamicDefs>()
    }
}

/// Entity drawn with a [`DynamicSurfaceMaterial`] (together with `Mesh3d`).
#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component, Default)]
#[require(Transform, Visibility, crate::dyn_instance::DynamicInstance)]
pub struct DynamicMaterial3d(pub Handle<DynamicSurfaceMaterial>);

impl AsAssetId for DynamicMaterial3d {
    type Asset = DynamicSurfaceMaterial;
    fn as_asset_id(&self) -> AssetId<DynamicSurfaceMaterial> {
        self.0.id()
    }
}

/// Registered definitions (generated module and templates), by module (the name, unless two
/// definitions share it: see [`DynamicSurfaceDef::module`]).
#[derive(Resource, Default)]
pub struct DynamicDefs {
    pub(crate) by_name: HashMap<String, u64>,
}

impl DynamicDefs {
    /// `def_id` registered for the module `name`.
    pub fn get(&self, name: &str) -> Option<u64> {
        self.by_name.get(name).copied()
    }
}

/// Registers the generated module and the templates of `def` (unless already at this `def_id`).
pub fn register_def(world: &mut World, def: &DynamicSurfaceDef) {
    register_def_with(world, def, None);
}

/// Registers a **preview** definition (made by [`DynamicSurfaceDef::as_preview`]) and the text of
/// its user module, which lives in memory (`prism_gen/<module>_user.wesl`). The text is put in
/// every time it changes, with or without a new layout: the pipelines that use it rebuild through
/// the shader gate like for a file edit, and when only the text changed (the same definition)
/// nothing else does. Register before the material asset is added or replaced, so the module's
/// events and the material's reach the renderer together (see `sync_defs`).
///
/// `user_text` is the module a graph's preview compile wrote (it says
/// `import prism_generated::<name>;`, which is rewritten to this definition's module).
pub fn register_preview(
    world: &mut World,
    def: &DynamicSurfaceDef,
    user_text: &str,
) -> Result<(), String> {
    let user = crate::dyn_user::set_preview_module(world, def, user_text)?;
    register_def_with(world, def, Some(user));
    Ok(())
}

fn register_def_with(
    world: &mut World,
    def: &DynamicSurfaceDef,
    user_override: Option<(Handle<Shader>, String)>,
) {
    let mut defs = world.get_resource_or_init::<DynamicDefs>();
    if defs.by_name.get(&def.module) == Some(&def.id) {
        return;
    }
    if let Some(old) = defs.by_name.insert(def.module.clone(), def.id) {
        debug!(
            "dynamic material `{}`: new definition (layout/config changed; {old:x} → {:x})",
            def.module, def.id
        );
    }
    if def.info.reads_scene_color && def.info.prepass {
        warn!(
            "dynamic material `{}`: `reads_scene_color` with `prepass` on: the material goes into \
             the prepass and `bevy_prism::scene::depth*`/`normal` read its own surface; use \
             `reads_scene_color: true, prepass: false` (docs/phase-5-design.md §3.1)",
            def.name
        );
    }
    let (module, source) = def.generated_module();
    world.init_resource::<GeneratedModules>();
    world.resource_scope(|world, mut modules: Mut<GeneratedModules>| {
        let mut shaders = world.resource_mut::<Assets<Shader>>();
        modules.register(&mut shaders, &module, source);
    });
    if !def.instances.is_empty() {
        crate::dyn_instance::ensure_buffer(world, def);
    }
    // The user module: the file itself, or (a definition that shares its name with another, in a
    // module of its own) a copy that imports its own module.
    let (user, user_file) = if let Some(over) = user_override {
        over
    } else if def.module == def.name {
        let user = world
            .resource::<AssetServer>()
            .load::<Shader>(def.shader.clone());
        (user, def.shader.clone())
    } else {
        crate::dyn_user::register(world, def)
    };
    let spec = SurfaceTemplateSpec::new(&def.module, &user_file).with_model(def.info.model);
    let stale = world.get_resource::<SurfaceHooks>().is_some_and(|h| {
        h.0.iter().any(|(s, _)| {
            s.name == spec.name && (s.user_asset != spec.user_asset || s.model != spec.model)
        })
    });
    if stale && let Some(mut h) = world.get_resource_mut::<SurfaceHooks>() {
        h.0.retain(|(s, _)| s.name != spec.name);
    }
    let already = world.get_resource::<SurfaceHooks>().is_some_and(|h| {
        h.0.iter()
            .any(|(s, _)| s.name == spec.name && s.user_asset == spec.user_asset)
    });
    if !already {
        // Fail early (marker, invalid path): without templates, the material does not draw.
        if let Err(e) = generate(&spec) {
            error!("dynamic material `{}`: {e}", def.name);
            return;
        }
        world
            .get_resource_or_init::<SurfaceUserModules>()
            .0
            .push(user.clone());
        // The templates go in when the user module loads (prism-0cz.31), with the hooks read from
        // the source; right away if it is already loaded.
        register_templates(world, spec, user.clone());
    }
    let mut validation = world.get_resource_or_init::<SurfaceValidation>();
    validation.0.retain(|l| l.user != user.id());
    validation.0.push(UserModuleLayout {
        user: user.id(),
        // The name the source writes (`import prism_generated::<name>`), not the module.
        material: intern(&def.name),
        file: def.shader.clone(),
        bindings: def.bindings(),
        globals: def.globals.iter().map(|g| intern(g)).collect(),
        model: def.info.model,
    });
}

/// File of an asset (or `(code)`).
pub(crate) fn asset_file<A: Asset>(world: &World, id: AssetId<A>) -> String {
    world
        .resource::<AssetServer>()
        .get_path(id)
        .map_or_else(|| "(code)".to_string(), |p| p.to_string())
}

/// Before registering `def` (from `id`): if its module already has another definition and some
/// **other** live asset still uses it, `def` gets a module of its own (`<name>__<id>`: the two
/// layouts both draw, prism-c9z.11) and the asset is changed to it; if only `id` itself used the
/// module, it is the legitimate swap of a layout hot reload and `def` stays.
fn own_module<A: DynamicAsset>(
    world: &mut World,
    id: AssetId<A>,
    def: &Arc<DynamicSurfaceDef>,
) -> Option<DynamicSurfaceDef> {
    let old = A::defs(world).get(&def.module)?;
    if old == def.id || def.module != def.name {
        return None;
    }
    let shared = world.resource::<Assets<A>>().iter().any(|(other, m)| {
        let d = &m.material().def;
        other != id && d.module == def.module && d.id == old
    });
    if !shared {
        return None;
    }
    let renamed = def.renamed();
    debug!(
        "dynamic material `{}` (`{}`) has the same name as another live definition with a \
         different layout: it draws from its own module `prism_generated::{}`",
        def.name,
        asset_file::<A>(world, id),
        renamed.module
    );
    Some(renamed)
}

/// Registers the definition of every dynamic asset that has one nobody registered yet (a new
/// asset, a hot reload that changed the layout), giving it a module of its own when another live
/// asset still uses the name with a different layout.
///
/// It runs **before** the asset events are flushed (`.before(AssetEventSystems)`, only when
/// `Assets<A>` changed), and finds the assets by their definition, not by their events: a loader
/// puts the new material into `Assets` in `PreUpdate`, the events are written in `PostUpdate`, and
/// the generated module this registers is a `Shader` insert whose own event goes out with the same
/// flush. So the renderer hears of the new material **and** of its module in the same frame. Run
/// after the flush (as this once did, prism-c9z.63) the module's event came a frame later, and for
/// that frame a material whose uniform had shrunk was drawn with the old module: a wgpu validation
/// error ("buffer bound with size 12 where the shader expects 32") and Bevy quit.
pub(crate) fn sync_defs<A: DynamicAsset>(world: &mut World) {
    let registered = A::defs(world).by_name.clone();
    let defs: Vec<(AssetId<A>, Arc<DynamicSurfaceDef>)> = world
        .resource::<Assets<A>>()
        .iter()
        .filter_map(|(id, m)| {
            let d = &m.material().def;
            (registered.get(&d.module) != Some(&d.id)).then(|| (id, d.clone()))
        })
        .collect();
    for (id, d) in defs {
        let d = match own_module::<A>(world, id, &d) {
            Some(renamed) => {
                if let Some(mut m) = world.resource_mut::<Assets<A>>().get_mut(id) {
                    m.material_mut().with_def(renamed.clone());
                }
                Arc::new(renamed)
            }
            None => d,
        };
        A::register_def(world, &d);
        if let Some(mut names) = world.get_resource_mut::<prism_debug::DebugMaterialNames>() {
            names.insert(&d.module);
        }
    }
}

/// The compute graph's view of the dynamic materials: one consumer per asset that reads an image
/// a kernel writes (a `GpuTexture`).
fn sync_dynamic_consumers(
    commands: Commands,
    events: MessageReader<AssetEvent<DynamicSurfaceMaterial>>,
    assets: Res<Assets<DynamicSurfaceMaterial>>,
    consumers: ResMut<prism_material::consumer::MaterialConsumers<DynamicSurfaceMaterial>>,
    current: Query<&prism_compute::GpuConsumer>,
) {
    prism_material::consumer::sync_consumers(
        commands,
        events,
        assets,
        consumers,
        current,
        "dynamic",
        prism_graph::GpuStage::BeforePrepass,
        |m: &DynamicSurfaceMaterial| m.gpu_reads(),
    );
}

/// Plugin for [`DynamicSurfaceMaterial`]: the asset, the `.mat.ron` loader with `shader:`, the
/// type-erased path of `prism_bevy_compat` and definition registration. Add it after
/// `DefaultPlugins` (it pulls in `PrismMaterialPlugin` if missing).
pub struct DynamicSurfaceMaterialPlugin;

impl Plugin for DynamicSurfaceMaterialPlugin {
    fn build(&self, app: &mut App) {
        // The typed material wrapper and its instance values (`registry.schema`, prism-az1.100).
        app.register_type::<DynamicMaterial3d>()
            .register_type::<crate::dyn_instance::DynamicInstance>();
        if !app.is_plugin_added::<prism_material::PrismMaterialPlugin>() {
            app.add_plugins(prism_material::PrismMaterialPlugin);
        }
        let log = app
            .world_mut()
            .get_resource_or_init::<crate::hot::LoadLog>()
            .clone();
        // The graph loaders (feature `graph`): `.pgraph` as a `Shader`, and the registry the
        // material loader shares with them. Either plugin may come first.
        #[cfg(feature = "graph")]
        let graph_registry = {
            if !app.is_plugin_added::<crate::graph::PgraphPlugin>() {
                app.add_plugins(crate::graph::PgraphPlugin::default());
            }
            app.world_mut()
                .get_resource_or_init::<crate::graph::GraphRegistry>()
                .clone()
        };
        app.init_asset::<DynamicSurfaceMaterial>()
            .init_resource::<DynamicDefs>()
            .register_asset_loader(DynamicMatLoader {
                log: Some(log),
                #[cfg(feature = "graph")]
                graph: Some(graph_registry),
            })
            .add_plugins(ErasedSurfacePlugin::<
                DynamicSurfaceMaterial,
                DynamicMaterial3d,
            >::default())
            .init_resource::<crate::dyn_user::DerivedUserModules>()
            .init_resource::<crate::dyn_instance::DynInstances>()
            .add_systems(
                PostUpdate,
                (
                    sync_defs::<DynamicSurfaceMaterial>
                        .before(bevy::asset::AssetEventSystems)
                        .run_if(resource_changed::<Assets<DynamicSurfaceMaterial>>),
                    crate::dyn_instance::update_dynamic_instances
                        .after(sync_defs::<DynamicSurfaceMaterial>),
                    crate::dyn_user::sync_derived_user_modules
                        .after(prism_shader::ShaderGateSystems)
                        .before(prism_material::plugin::flush_pending_templates),
                ),
            );
        // A `GpuTexture` the material reads makes the asset a consumer in the compute graph.
        app.init_resource::<prism_material::consumer::MaterialConsumers<DynamicSurfaceMaterial>>()
            .add_systems(
                PostUpdate,
                sync_dynamic_consumers.before(prism_compute::PrismComputeSystems::Graph),
            );
        crate::hot::track_material::<DynamicSurfaceMaterial>(app);
        crate::pipelines_file::track_prewarm::<DynamicSurfaceMaterial>(app);
        // Phase 4 §4.1: toggling debug re-specializes the dynamic materials too.
        prism_debug::register_touch(
            app,
            prism_material::plugin::touch_materials_of::<DynamicSurfaceMaterial>,
        );
    }
}

// ---------------------------------------------------------------------------
// Dynamic `.mat.ron`
// ---------------------------------------------------------------------------

/// The loader of [`DynamicSurfaceMaterial`]: **the only one for this asset type** (picked by the
/// requested type, B8), so the order plugins were added in never decides which loader runs
/// (prism-c9z.23). It branches on the path: a `.mat.ron` with `shader:` declares its own layout, a
/// `.mat.ron` with `graph:` takes the layout of a shader graph, and a `.pgraph` loaded as a
/// material is the same as a `.mat.ron` that holds only `graph: "<that file>"`. The
/// [`LoadLog`](crate::hot::LoadLog) records the loaded texts.
#[derive(TypePath, Default)]
pub struct DynamicMatLoader {
    /// Records the loaded texts (hot reload: ignore our own save).
    pub log: Option<crate::hot::LoadLog>,
    /// What the graph loaders remember (feature `graph`).
    #[cfg(feature = "graph")]
    pub graph: Option<crate::graph::GraphRegistry>,
}

impl DynamicMatLoader {
    /// A loader that records the loaded texts in `log`.
    pub fn new(log: Option<crate::hot::LoadLog>) -> Self {
        Self {
            log,
            #[cfg(feature = "graph")]
            graph: None,
        }
    }
}

/// The layout of the graph a chain declares with `graph:` (the file the chain starts at is
/// `own`, when it is a `.pgraph` loaded as a material and its text is already in hand).
#[cfg(feature = "graph")]
async fn read_graph_seed(
    loader: &DynamicMatLoader,
    ctx: &mut LoadContext<'_>,
    graph_path: AssetPath<'static>,
    own: Option<(&AssetPath<'static>, &str)>,
) -> Result<GraphSeed, MatError> {
    let file = crate::graph::path_key(&graph_path);
    let text = match own {
        Some((p, t)) if crate::graph::path_key(p) == file => t.to_string(),
        _ => {
            let bytes = ctx
                .read_asset_bytes(graph_path.clone())
                .await
                .map_err(|e| MatError::Io {
                    file: file.clone(),
                    message: format!("graph: {e}"),
                })?;
            String::from_utf8(bytes).map_err(|e| MatError::Io {
                file: file.clone(),
                message: e.to_string(),
            })?
        }
    };
    let graph = match prism_nodes::parse(&text) {
        Ok(g) => g,
        Err(e) => {
            if let Some(reg) = &loader.graph {
                reg.record_material(&file, vec![e.diagnostic(&file, &text)]);
            }
            return Err(MatError::At {
                file,
                line: e.line as usize,
                col: e.col as usize,
                message: match &e.help {
                    Some(h) => format!("{} ({h})", e.message),
                    None => e.message.clone(),
                },
            });
        }
    };
    // The shared light graph's properties join the layout (§3.5). Reading it makes it a loader
    // dependency, so editing the light graph reloads the materials that use it.
    let mut graph = graph;
    let gathered = crate::graph::gather(ctx, &graph).await;
    match prism_nodes::layout_properties(&graph, &gathered.store, &file) {
        Ok(props) => graph.properties = props,
        Err(d) => {
            if let Some(reg) = &loader.graph {
                let mut d = (*d).clone();
                d.attach_source(&file, &text);
                reg.record_material(&file, vec![d]);
            }
            return Err(MatError::At {
                file,
                line: d.line.max(1) as usize,
                col: d.col.max(1) as usize,
                message: match &d.help {
                    Some(h) => format!("{} ({h})", d.message),
                    None => d.message.clone(),
                },
            });
        }
    }
    if let Some(reg) = &loader.graph {
        reg.record_material(&file, Vec::new());
    }
    GraphSeed::from_graph(&graph, &file)
}

impl AssetLoader for DynamicMatLoader {
    type Asset = DynamicSurfaceMaterial;
    type Settings = ();
    type Error = MatError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &(),
        ctx: &mut LoadContext<'_>,
    ) -> Result<DynamicSurfaceMaterial, MatError> {
        let path = ctx.path().clone_owned();
        let mut bytes = Vec::new();
        reader
            .read_to_end(&mut bytes)
            .await
            .map_err(|e| MatError::Io {
                file: path.to_string(),
                message: e.to_string(),
            })?;
        let src = String::from_utf8(bytes).map_err(|e| MatError::Io {
            file: path.to_string(),
            message: e.to_string(),
        })?;
        if let Some(log) = &self.log {
            log.push(&path, &src);
        }
        if path.path().extension().is_some_and(|e| e == "pgraph") {
            #[cfg(not(feature = "graph"))]
            return Err(MatError::Other(format!(
                "{path}: `.pgraph` needs the `graph` feature of `prism_asset` (on with \
                 `bevy_prism`'s `assets`)"
            )));
            // A graph loaded as a material is a `.mat.ron` that holds only `graph: "<this file>"`.
            #[cfg(feature = "graph")]
            {
                let key = crate::graph::path_key(&path);
                let seed = read_graph_seed(self, ctx, path.clone(), Some((&path, &src))).await?;
                let chain = [ChainFile {
                    path: path.clone(),
                    src: format!("( graph: {key:?} )"),
                }];
                return build_dynamic_with_graph(&chain, &mut |p| ctx.load(p), &seed);
            }
        }
        let chain = chain::read_chain(ctx, path, src).await?;
        #[cfg(feature = "graph")]
        if let Some(graph_path) = crate::graph::chain_graph(&chain)? {
            let seed = read_graph_seed(self, ctx, graph_path, None).await?;
            return build_dynamic_with_graph(&chain, &mut |p| ctx.load(p), &seed);
        }
        build_dynamic(&chain, &mut |p| ctx.load(p))
    }
}

/// "unknown param `x` (did you mean ...)" for a name a graph does not declare.
fn unknown_in_graph<'a>(
    at: &dyn Fn(usize, String) -> MatError,
    e: &crate::doc::Entry<'_>,
    what: &str,
    known: impl Iterator<Item = &'a str> + Clone,
) -> MatError {
    let mut msg = format!("`{}` is not a {what} of the graph", e.key);
    if let Some(s) = prism_shader::did_you_mean(e.key, known.clone()) {
        msg.push_str(&format!(" (did you mean `{s}`?)"));
    }
    let list: Vec<&str> = known.collect();
    if !list.is_empty() {
        msg.push_str(&format!("; the graph declares: {}", list.join(", ")));
    }
    at(e.key_span.start, msg)
}

fn model(l: &Lit) -> Result<ShadingModel, String> {
    match l {
        Lit::Ident(i) => ShadingModel::from_name(i).ok_or(()),
        _ => Err(()),
    }
    .map_err(|_| "`model`: expected Lit, Unlit, Custom, Toon, Foliage or Cloth".into())
}

/// The boolean `SurfaceMaterialInfo` keys of a `.mat.ron`, in the order [`build_dynamic`] reads
/// them (`reads_scene_color`, `prepass`, `shadows`, `oit`).
pub const INFO_FLAGS: [&str; 4] = ["reads_scene_color", "prepass", "shadows", "oit"];

fn cull(l: &Lit) -> Result<Cull, String> {
    match l {
        Lit::Ident(i) if i == "Back" => Ok(Cull::Back),
        Lit::Ident(i) if i == "Front" => Ok(Cull::Front),
        Lit::Ident(i) if i == "None" => Ok(Cull::None),
        _ => Err("`cull`: expected Back, Front or None".into()),
    }
}

/// The layout and the defaults a shader graph defines (`graph:` in a `.mat.ron`, or a `.pgraph`
/// loaded as a material): what a dynamic material starts from instead of declaring its own
/// params, textures and variants. The names are fixed by the graph, so a `.mat.ron` can only set
/// their values (an unknown name is an error). Built from a graph by `GraphSeed::from_graph`
/// (feature `graph`).
#[derive(Clone, Debug)]
pub struct GraphSeed {
    /// The graph's asset path (the user module's shader).
    pub path: String,
    /// The graph's `name`: the module is `prism_generated::<name>`.
    pub name: String,
    /// Params in declaration order, with their defaults.
    pub params: Vec<(String, MatType, MatValue)>,
    /// Textures, in declaration order (a graph's `Texture` property: sampled, any dimension).
    pub textures: Vec<(String, SurfaceTextureDim)>,
    /// Variants with their defaults.
    pub variants: Vec<(String, MatType, MatValue)>,
    /// `#[instance]` values with their defaults (the `Instance` properties).
    pub instances: Vec<(String, MatType, MatValue)>,
    /// The `MaterialGlobals` the graph reads (the `Global` properties), by name.
    pub globals: Vec<String>,
    /// `ui: Range(a, b)` of the params.
    pub ui: Vec<(String, (f64, f64))>,
    /// `settings.model`.
    pub model: ShadingModel,
    /// `settings.cull`.
    pub cull: Cull,
    /// `settings.blend`.
    pub blend: Blend,
    /// `settings.double_sided`.
    pub double_sided: bool,
    /// `reads_scene_color`, `prepass`, `shadows`, `oit` (the order of [`INFO_FLAGS`]).
    pub flags: [bool; 4],
    /// `settings.fog`.
    pub fog: bool,
    /// `settings.depth_write`.
    pub depth_write: bool,
    /// `settings.depth_test`.
    pub depth_test: bool,
    /// `settings.render_method`.
    pub render_method: RenderMethod,
    /// `settings.sort_bias`.
    pub sort_bias: f32,
    /// `settings.features`.
    pub features: SurfaceFeatures,
}

/// The definition-level settings a `.mat.ron` (or a graph) can set besides the flags: each
/// `Some` overrides what the files before it said.
#[derive(Clone, Copy, Debug, Default)]
struct RootSettings {
    double_sided: Option<bool>,
    fog: Option<bool>,
    depth_write: Option<bool>,
    depth_test: Option<bool>,
    render_method: Option<RenderMethod>,
    sort_bias: Option<f32>,
    features: Option<SurfaceFeatures>,
}

/// The boolean root keys that map to a field of the info, in the order they are read.
const ROOT_BOOLS: [&str; 4] = ["double_sided", "fog", "depth_write", "depth_test"];

/// The `#[material(features(..))]` names.
const FEATURE_NAMES: [&str; 4] = ["clearcoat", "anisotropy", "transmission", "subsurface"];

fn render_method(l: &Lit) -> Result<RenderMethod, String> {
    match l {
        Lit::Ident(i) if i == "Auto" => Ok(RenderMethod::Auto),
        Lit::Ident(i) if i == "Forward" => Ok(RenderMethod::Forward),
        Lit::Ident(i) if i == "Deferred" => Ok(RenderMethod::Deferred),
        _ => Err("`render_method`: expected Auto, Forward or Deferred".into()),
    }
}

fn features(l: &Lit) -> Result<SurfaceFeatures, String> {
    let Lit::Tuple(items) = l else {
        return Err(
            "`features`: expected a list, `(clearcoat, anisotropy, transmission, \
             subsurface)` or `()`"
                .into(),
        );
    };
    let mut f = SurfaceFeatures::default();
    for item in items {
        let Lit::Ident(n) = item else {
            return Err("`features`: expected names (clearcoat, anisotropy, ..)".into());
        };
        match n.as_str() {
            "clearcoat" => f.clearcoat = true,
            "anisotropy" => f.anisotropy = true,
            "transmission" => f.transmission = true,
            "subsurface" => f.subsurface = true,
            other => {
                let mut m = format!("`features`: unknown feature `{other}`");
                if let Some(s) = prism_shader::did_you_mean(other, FEATURE_NAMES.iter().copied()) {
                    m.push_str(&format!(" (did you mean `{s}`?)"));
                }
                m.push_str(&format!("; expected: {}", FEATURE_NAMES.join(", ")));
                return Err(m);
            }
        }
    }
    Ok(f)
}

/// What a `textures:` entry says besides the path.
enum TexKind {
    /// `Cube(..)`, `D3(..)`, `D2Array(..)`.
    Sampled(SurfaceTextureDim),
    /// `Storage("rgba8unorm")`, `Storage3d(..)`.
    Storage(&'static str, SurfaceTextureDim),
}

impl TexKind {
    fn decl(&self, name: &str) -> TextureDecl {
        match *self {
            TexKind::Sampled(dim) => TextureDecl {
                dim,
                ..TextureDecl::new(name)
            },
            TexKind::Storage(format, dim) => TextureDecl {
                name: name.to_string(),
                dim,
                storage: Some(format),
                gpu: true,
            },
        }
    }

    fn matches(&self, d: &TextureDecl) -> bool {
        match *self {
            TexKind::Sampled(dim) => d.storage.is_none() && d.dim == dim,
            TexKind::Storage(format, dim) => d.storage == Some(format) && d.dim == dim,
        }
    }
}

/// `"path"`, `None`, `Cube("path")`, `Storage("rgba8unorm")`..: the kind (when the entry names
/// one) and the path.
fn texture_entry(l: &Lit) -> Result<(Option<TexKind>, Option<String>), String> {
    let sampled = |dim, a: &[Lit]| match a {
        [x] => Ok((
            Some(TexKind::Sampled(dim)),
            value::texture_path(x).map_err(|e| e.0)?,
        )),
        _ => Err("expected one argument: a \"path\" or None".to_string()),
    };
    match l {
        Lit::Call(n, a) if n == "Cube" => sampled(SurfaceTextureDim::Cube, a),
        Lit::Call(n, a) if n == "D3" => sampled(SurfaceTextureDim::D3, a),
        Lit::Call(n, a) if n == "D2Array" => sampled(SurfaceTextureDim::D2Array, a),
        Lit::Call(n, a) if n == "Storage" || n == "Storage3d" => {
            let dim = if n == "Storage" {
                SurfaceTextureDim::D2
            } else {
                SurfaceTextureDim::D3
            };
            let [Lit::Str(f)] = a.as_slice() else {
                return Err(format!("{n}: expected a format, `{n}(\"rgba8unorm\")`"));
            };
            let Some(format) = STORAGE_FORMATS.iter().find(|w| **w == f.as_str()) else {
                return Err(format!(
                    "{n}: `{f}` is not a storage texture format a material can read ({})",
                    STORAGE_FORMATS.join(", ")
                ));
            };
            Ok((Some(TexKind::Storage(format, dim)), None))
        }
        other => Ok((None, value::texture_path(other).map_err(|e| e.0)?)),
    }
}

/// The WGSL storage texture formats a material can read (the keys of
/// `prism_bevy_compat::dynamic_material::storage_texture_format`).
const STORAGE_FORMATS: [&str; 17] = [
    "rgba8unorm",
    "rgba8snorm",
    "rgba8uint",
    "rgba8sint",
    "rgba16uint",
    "rgba16sint",
    "rgba16float",
    "r32uint",
    "r32sint",
    "r32float",
    "rg32uint",
    "rg32sint",
    "rg32float",
    "rgba32uint",
    "rgba32sint",
    "rgba32float",
    "bgra8unorm",
];

/// The variants of an enum declared in data, as the `'static` slice `MatType::Enum` holds (one
/// per distinct list).
pub(crate) fn intern_variants(names: &[String]) -> &'static [(&'static str, u32)] {
    type Interned = HashMap<Vec<String>, &'static [(&'static str, u32)]>;
    static SET: OnceLock<Mutex<Interned>> = OnceLock::new();
    let mut set = SET
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(x) = set.get(names) {
        return x;
    }
    let list: Vec<(&'static str, u32)> = names
        .iter()
        .enumerate()
        .map(|(i, n)| (intern(n), i as u32))
        .collect();
    let leaked: &'static [(&'static str, u32)] = Box::leak(list.into_boxed_slice());
    set.insert(names.to_vec(), leaked);
    leaked
}

/// `Enum(Medium, (Low, Medium, High))`: the type and the default value of an enum variant.
fn enum_decl(l: &Lit) -> Option<Result<(MatType, MatValue), String>> {
    let Lit::Call(n, a) = l else { return None };
    if n != "Enum" {
        return None;
    }
    let [Lit::Ident(value), Lit::Tuple(vs)] = a.as_slice() else {
        return Some(Err(
            "expected `Enum(Default, (Variant, Variant, ..))`: the value, then the variants".into(),
        ));
    };
    let mut names = Vec::new();
    for v in vs {
        let Lit::Ident(i) = v else {
            return Some(Err("`Enum`: the variants are names".into()));
        };
        if names.contains(i) {
            return Some(Err(format!("`Enum`: variant `{i}` twice")));
        }
        names.push(i.clone());
    }
    if names.is_empty() || !names.contains(value) {
        return Some(Err(format!(
            "`Enum`: the value `{value}` is not one of the variants"
        )));
    }
    Some(Ok((
        MatType::Enum(intern_variants(&names)),
        MatValue::Enum(value.clone()),
    )))
}

/// Builds a dynamic material from the chain (child first). Declarations come from every file (the
/// parent declares, the child overrides values); changing a param's type in the child is an
/// error.
pub fn build_dynamic(
    chain: &[ChainFile],
    load_image: &mut dyn FnMut(AssetPath<'static>) -> Handle<Image>,
) -> Result<DynamicSurfaceMaterial, MatError> {
    build_dynamic_for(chain, load_image, MaterialKind::Mesh3d)
}

/// [`build_dynamic`] for `kind`: [`MaterialKind::Mesh3d`] (a [`DynamicSurfaceMaterial`]) or
/// [`MaterialKind::Mesh2d`] (the material inside a `DynamicSurfaceMaterial2d`, which has no
/// `model`, `cull`, `reads_scene_color`, `prepass`, `shadows` or `oit`, takes `depth_bias`, and
/// only has the `Opaque`, `Masked(c)` and `AlphaBlend` blends).
pub fn build_dynamic_for(
    chain: &[ChainFile],
    load_image: &mut dyn FnMut(AssetPath<'static>) -> Handle<Image>,
    kind: MaterialKind,
) -> Result<DynamicSurfaceMaterial, MatError> {
    build_dynamic_seeded(chain, load_image, kind, None)
}

/// [`build_dynamic`] for a chain that has `graph:` (the 3D material only): the layout and the
/// defaults come from `seed`, and each file of the chain sets values by name.
pub fn build_dynamic_with_graph(
    chain: &[ChainFile],
    load_image: &mut dyn FnMut(AssetPath<'static>) -> Handle<Image>,
    seed: &GraphSeed,
) -> Result<DynamicSurfaceMaterial, MatError> {
    build_dynamic_seeded(chain, load_image, MaterialKind::Mesh3d, Some(seed))
}

fn build_dynamic_seeded(
    chain: &[ChainFile],
    load_image: &mut dyn FnMut(AssetPath<'static>) -> Handle<Image>,
    kind: MaterialKind,
    seed: Option<&GraphSeed>,
) -> Result<DynamicSurfaceMaterial, MatError> {
    let is_2d = kind.is_2d();
    if let Some(t) = chain::chain_type(chain)? {
        return Err(MatError::Other(format!(
            "{}: `type: \"{t}\"` is for a typed material; load it as the Rust type (or use \
             `shader:` for a dynamic material)",
            chain[0].path
        )));
    }
    let mut shader: Option<(String, AssetPath<'static>)> = None;
    let mut name: Option<String> = None;
    let mut info_model = None;
    let mut info_cull = None;
    let mut blend = None;
    let mut depth_bias: Option<f32> = None;
    // `reads_scene_color`, `prepass`, `shadows`, `oit` (child overrides parent).
    let mut flags: [Option<bool>; 4] = [None; 4];
    // (name, type, value) in declaration order, starting from the oldest ancestor.
    let mut params: Vec<(String, MatType, MatValue)> = Vec::new();
    let mut textures: Vec<(TextureDecl, Option<Handle<Image>>)> = Vec::new();
    let mut variants: Vec<(String, MatType, MatValue)> = Vec::new();
    let mut instances: Vec<(String, MatType, MatValue)> = Vec::new();
    let mut globals: Vec<String> = Vec::new();
    let mut root = RootSettings::default();
    let mut ui: Vec<(String, (f64, f64))> = Vec::new();
    if let Some(s) = seed {
        // A graph owns the layout: its properties are the declarations, and the files only set
        // values (and the settings, which they may override).
        shader = Some((s.path.clone(), chain[0].path.clone()));
        name = Some(s.name.clone());
        info_model = Some(s.model);
        info_cull = Some(s.cull);
        blend = Some(s.blend);
        flags = s.flags.map(Some);
        params = s.params.clone();
        textures = s
            .textures
            .iter()
            .map(|(n, dim)| {
                (
                    TextureDecl {
                        dim: *dim,
                        ..TextureDecl::new(n)
                    },
                    None,
                )
            })
            .collect();
        variants = s.variants.clone();
        instances = s.instances.clone();
        globals = s.globals.clone();
        root = RootSettings {
            double_sided: Some(s.double_sided),
            fog: Some(s.fog),
            depth_write: Some(s.depth_write),
            depth_test: Some(s.depth_test),
            render_method: Some(s.render_method),
            sort_bias: Some(s.sort_bias),
            features: Some(s.features),
        };
        ui = s.ui.clone();
    }
    for c in chain.iter().rev() {
        let file = c.path.to_string();
        let doc = MatDoc::parse(&c.src).map_err(|e| MatError::doc(&file, e))?;
        let at = |off: usize, msg: String| MatError::doc(&file, doc.error_at(off, msg));
        if let Some(e) = doc.get("graph") {
            if is_2d {
                return Err(at(
                    e.key_span.start,
                    "`graph:` is only valid in a 3D material (a graph for `surface2d()` arrives \
                     in a later release)"
                        .into(),
                ));
            }
            if seed.is_none() {
                return Err(at(
                    e.key_span.start,
                    "`graph:` needs the `graph` feature of `prism_asset` (on with `bevy_prism`'s \
                     `assets`)"
                        .into(),
                ));
            }
        }
        if seed.is_some() {
            for key in ["shader", "name"] {
                if let Some(e) = doc.get(key) {
                    return Err(at(
                        e.key_span.start,
                        format!(
                            "`{key}` cannot be combined with `graph:`: the graph is the shader and \
                             names the module (`name` is a field of the graph)"
                        ),
                    ));
                }
            }
        }
        if let Some(s) = doc.string("shader").map_err(|e| MatError::doc(&file, e))? {
            shader = Some((s, c.path.clone()));
        }
        if let Some(n) = doc.string("name").map_err(|e| MatError::doc(&file, e))? {
            name = Some(n);
        }
        // The keys of the other kind.
        for key in [
            "model",
            "cull",
            "render_method",
            "sort_bias",
            "features",
            "globals",
        ]
        .into_iter()
        .chain(INFO_FLAGS)
        .chain(ROOT_BOOLS)
        {
            if is_2d && let Some(e) = doc.get(key) {
                return Err(at(
                    e.key_span.start,
                    format!(
                        "`{key}` is not valid in a 2D material (no lighting model, culling, \
                         scene color or prepass; see the 3D `DynamicSurfaceMaterial`)"
                    ),
                ));
            }
        }
        if let Some(e) = doc.get("depth_bias") {
            if !is_2d {
                return Err(at(
                    e.key_span.start,
                    "`depth_bias` is only valid in a 2D material".into(),
                ));
            }
            match e.lit() {
                Ok(Lit::Num { value, .. }) => depth_bias = Some(value as f32),
                _ => return Err(at(e.span.start, "`depth_bias`: expected a number".into())),
            }
        }
        for (key, slot) in [("model", 0), ("cull", 1), ("blend", 2)] {
            let Some(e) = doc.get(key) else { continue };
            let lit = e.lit().map_err(|v| at(e.span.start, v.0))?;
            match slot {
                0 => info_model = Some(model(&lit).map_err(|m| at(e.span.start, m))?),
                1 => info_cull = Some(cull(&lit).map_err(|m| at(e.span.start, m))?),
                _ => {
                    let b = match value::to_typed(&lit, &MatType::Blend) {
                        Ok(MatValue::Blend(b)) => b,
                        Ok(_) => unreachable!(),
                        Err(v) => return Err(at(e.span.start, v.0)),
                    };
                    if is_2d && !matches!(b, Blend::Opaque | Blend::Masked(_) | Blend::AlphaBlend) {
                        return Err(at(
                            e.span.start,
                            "`blend`: a 2D material only has Opaque, Masked(c) and AlphaBlend"
                                .into(),
                        ));
                    }
                    blend = Some(b);
                }
            }
        }
        for (slot, key) in INFO_FLAGS.iter().enumerate() {
            let Some(e) = doc.get(key) else { continue };
            match e.lit() {
                Ok(Lit::Bool(b)) => flags[slot] = Some(b),
                _ => return Err(at(e.span.start, format!("`{key}`: expected true or false"))),
            }
        }
        if is_2d && let Some(sec) = doc.instances.as_ref() {
            return Err(at(
                sec.entry.key_span.start,
                "`instances` is not valid in a 2D material (a per-entity value array is a 3D \
                 feature)"
                    .into(),
            ));
        }
        for key in ROOT_BOOLS {
            let Some(e) = doc.get(key) else { continue };
            let v = match e.lit() {
                Ok(Lit::Bool(b)) => b,
                _ => return Err(at(e.span.start, format!("`{key}`: expected true or false"))),
            };
            match key {
                "double_sided" => root.double_sided = Some(v),
                "fog" => root.fog = Some(v),
                "depth_write" => root.depth_write = Some(v),
                _ => root.depth_test = Some(v),
            }
        }
        if let Some(e) = doc.get("render_method") {
            let lit = e.lit().map_err(|v| at(e.span.start, v.0))?;
            root.render_method = Some(render_method(&lit).map_err(|m| at(e.span.start, m))?);
        }
        if let Some(e) = doc.get("sort_bias") {
            match e.lit() {
                Ok(Lit::Num { value, .. }) => root.sort_bias = Some(value as f32),
                _ => return Err(at(e.span.start, "`sort_bias`: expected a number".into())),
            }
        }
        if let Some(e) = doc.get("features") {
            let lit = e.lit().map_err(|v| at(e.span.start, v.0))?;
            root.features = Some(features(&lit).map_err(|m| at(e.span.start, m))?);
        }
        if let Some(e) = doc.get("globals") {
            let lit = e.lit().map_err(|v| at(e.span.start, v.0))?;
            let names: Vec<&Lit> = match &lit {
                Lit::Tuple(v) => v.iter().collect(),
                one @ Lit::Str(_) => vec![one],
                _ => {
                    return Err(at(
                        e.span.start,
                        "`globals`: expected a list of names, `(\"weather\", ..)`".into(),
                    ));
                }
            };
            for n in names {
                let Lit::Str(n) = n else {
                    return Err(at(
                        e.span.start,
                        "`globals`: the names of the `MaterialGlobals` are strings".into(),
                    ));
                };
                if !globals.contains(n) {
                    globals.push(n.clone());
                }
            }
        }
        if let Some(sec) = doc.params.as_ref() {
            for e in &sec.fields {
                let lit = e.lit().map_err(|v| at(e.span.start, v.0))?;
                match params.iter_mut().find(|p| p.0 == e.key) {
                    Some(p) => {
                        p.2 = value::to_typed(&lit, &p.1).map_err(|v| {
                            let who = if seed.is_some() {
                                "the graph"
                            } else {
                                "the parent"
                            };
                            at(
                                e.span.start,
                                format!(
                                    "`{}`: {who} declared {} ({}); changing the type in \
                                     the child is not allowed",
                                    e.key,
                                    p.1.describe(),
                                    v.0
                                ),
                            )
                        })?;
                    }
                    None if seed.is_some() => {
                        return Err(unknown_in_graph(
                            &at,
                            e,
                            "param",
                            params.iter().map(|p| p.0.as_str()),
                        ));
                    }
                    None => {
                        let v = value::infer(&lit)
                            .map_err(|v| at(e.span.start, format!("`{}`: {}", e.key, v.0)))?;
                        if matches!(v, MatValue::Bool(_)) {
                            return Err(at(
                                e.span.start,
                                format!(
                                    "`{}`: bool cannot go in the uniform; use `variants`",
                                    e.key
                                ),
                            ));
                        }
                        params.push((e.key.to_string(), v.natural_type(), v));
                    }
                }
            }
        }
        if let Some(sec) = doc.textures.as_ref() {
            for e in &sec.fields {
                let lit = e.lit().map_err(|v| at(e.span.start, v.0))?;
                let (kind, path) = texture_entry(&lit)
                    .map_err(|m| at(e.span.start, format!("`{}`: {m}", e.key)))?;
                if is_2d
                    && kind
                        .as_ref()
                        .is_some_and(|k| !matches!(k, TexKind::Sampled(SurfaceTextureDim::D2)))
                {
                    return Err(at(
                        e.span.start,
                        format!("`{}`: a 2D material only has `texture_2d` textures", e.key),
                    ));
                }
                let h = path.map(|p| load_image(chain::resolve_path(&c.path, &p)));
                match textures.iter_mut().find(|t| t.0.name == e.key) {
                    Some(t) => {
                        if let Some(k) = &kind
                            && !k.matches(&t.0)
                        {
                            return Err(at(
                                e.span.start,
                                format!(
                                    "`{}`: it is declared as a `{}` texture; changing the kind \
                                     in the child is not allowed",
                                    e.key,
                                    t.0.storage.map_or_else(
                                        || t.0.dim.wgsl().to_string(),
                                        |f| format!("storage {f}")
                                    )
                                ),
                            ));
                        }
                        if h.is_some() && t.0.storage.is_some() {
                            return Err(at(
                                e.span.start,
                                format!(
                                    "`{}`: a storage texture is written by a kernel, it has no file",
                                    e.key
                                ),
                            ));
                        }
                        t.1 = h;
                    }
                    None if seed.is_some() => {
                        return Err(unknown_in_graph(
                            &at,
                            e,
                            "texture",
                            textures.iter().map(|t| t.0.name.as_str()),
                        ));
                    }
                    None => {
                        let decl = kind
                            .as_ref()
                            .map_or_else(|| TextureDecl::new(e.key), |k| k.decl(e.key));
                        textures.push((decl, h));
                    }
                }
            }
        }
        if let Some(sec) = doc.variants.as_ref() {
            for e in &sec.fields {
                let lit = e.lit().map_err(|v| at(e.span.start, v.0))?;
                match variants.iter_mut().find(|v| v.0 == e.key) {
                    Some(v) => {
                        v.2 = value::to_typed(&lit, &v.1).map_err(|x| at(e.span.start, x.0))?;
                    }
                    None if seed.is_some() => {
                        return Err(unknown_in_graph(
                            &at,
                            e,
                            "variant",
                            variants.iter().map(|v| v.0.as_str()),
                        ));
                    }
                    None => {
                        if let Some(decl) = enum_decl(&lit) {
                            let (ty, v) = decl.map_err(|m| {
                                at(e.span.start, format!("variant `{}`: {m}", e.key))
                            })?;
                            variants.push((e.key.to_string(), ty, v));
                            continue;
                        }
                        let v = match &lit {
                            Lit::Bool(b) => MatValue::Bool(*b),
                            other => value::infer(other).map_err(|x| at(e.span.start, x.0))?,
                        };
                        if !matches!(v, MatValue::Bool(_) | MatValue::U32(_) | MatValue::I32(_)) {
                            return Err(at(
                                e.span.start,
                                format!(
                                    "variant `{}`: expected bool, U32(..), I32(..) or \
                                     Enum(Default, (A, B, ..))",
                                    e.key
                                ),
                            ));
                        }
                        variants.push((e.key.to_string(), v.natural_type(), v));
                    }
                }
            }
        }
        if let Some(sec) = doc.instances.as_ref() {
            for e in &sec.fields {
                let lit = e.lit().map_err(|v| at(e.span.start, v.0))?;
                match instances.iter_mut().find(|p| p.0 == e.key) {
                    Some(p) => {
                        p.2 = value::to_typed(&lit, &p.1).map_err(|v| {
                            at(
                                e.span.start,
                                format!(
                                    "`{}`: declared {} ({}); changing the type in the child is \
                                     not allowed",
                                    e.key,
                                    p.1.describe(),
                                    v.0
                                ),
                            )
                        })?;
                    }
                    None if seed.is_some() => {
                        return Err(unknown_in_graph(
                            &at,
                            e,
                            "instance value",
                            instances.iter().map(|p| p.0.as_str()),
                        ));
                    }
                    None => {
                        let v = value::infer(&lit)
                            .map_err(|v| at(e.span.start, format!("`{}`: {}", e.key, v.0)))?;
                        if matches!(v, MatValue::Bool(_)) {
                            return Err(at(
                                e.span.start,
                                format!("`{}`: an instance value cannot be a bool", e.key),
                            ));
                        }
                        instances.push((e.key.to_string(), v.natural_type(), v));
                    }
                }
            }
        }
        if let Some(sec) = doc.ui.as_ref() {
            for e in &sec.fields {
                if let Ok(Lit::Call(n, a)) = e.lit()
                    && n == "Range"
                    && a.len() == 2
                    && let (Lit::Num { value: lo, .. }, Lit::Num { value: hi, .. }) = (&a[0], &a[1])
                {
                    ui.retain(|u| u.0 != e.key);
                    ui.push((e.key.to_string(), (*lo, *hi)));
                } else {
                    return Err(at(
                        e.span.start,
                        format!("`ui.{}`: expected Range(min, max)", e.key),
                    ));
                }
            }
        }
    }
    let Some((shader, shader_file)) = shader else {
        return Err(MatError::Other(format!(
            "{}: missing `shader: \"materials/x.wesl\"` (dynamic material) or `type: \"..\"` \
             (typed material)",
            chain[0].path
        )));
    };
    let shader_path = chain::resolve_path(&shader_file, &shader).to_string();
    let name = name.unwrap_or_else(|| {
        std::path::Path::new(&shader_path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("dynamic")
            .to_string()
    });
    let mut def = DynamicSurfaceDef::new(&name, &shader_path).with_info(|i| {
        if let Some(m) = info_model {
            i.model = m;
        }
        if let Some(c) = info_cull {
            i.cull = c;
        }
        if let Some(b) = depth_bias {
            i.sort_bias = b;
        }
        let [reads_scene_color, prepass, shadows, oit] = flags;
        i.double_sided = root.double_sided.unwrap_or(i.double_sided);
        i.fog = root.fog.unwrap_or(i.fog);
        i.depth_write = root.depth_write.unwrap_or(i.depth_write);
        i.depth_test = root.depth_test.unwrap_or(i.depth_test);
        i.render_method = root.render_method.unwrap_or(i.render_method);
        if let Some(b) = root.sort_bias {
            i.sort_bias = b;
        }
        i.features = root.features.unwrap_or(i.features);
        i.reads_scene_color = reads_scene_color.unwrap_or(i.reads_scene_color);
        i.prepass = prepass.unwrap_or(i.prepass);
        i.shadows = shadows.unwrap_or(i.shadows);
        i.oit = oit.unwrap_or(i.oit);
    });
    for (n, ty, _) in &params {
        def = def.with_param(n, ty.clone());
    }
    for (decl, _) in &textures {
        def = def.with_texture_decl(decl.clone());
    }
    for (n, ty, _) in &variants {
        def = def.with_variant(n, ty.clone());
    }
    for (n, ty, _) in &instances {
        def = def.with_instance(n, ty.clone());
    }
    for g in &globals {
        def = def.with_global(g);
    }
    def.ui = ui;
    let mut m = DynamicSurfaceMaterial::new(def)
        .map_err(|e| MatError::Other(format!("{}: {e}", chain[0].path)))?;
    for (n, _, v) in params {
        m.set(&n, v)?;
    }
    for (decl, h) in textures {
        m.set(&decl.name, MatValue::Texture(h))?;
    }
    for (n, _, v) in variants {
        m.set(&n, v)?;
    }
    for (n, _, v) in instances {
        m.set(&n, v)?;
    }
    if let Some(b) = blend {
        m.set_blend(b);
    }
    Ok(m)
}
