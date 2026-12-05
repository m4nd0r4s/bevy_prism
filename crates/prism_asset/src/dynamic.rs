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
//! - Every texture is optional in the shader: the `HAS_<NAME>` def says whether there is an image
//!   (without one, the `FallbackImage`). Only `texture_2d` in v0.4.
//! - `bool`, `U32(..)`, `I32(..)` variants (defs as in the typed case).
//! - The name (`prism_generated::<name>`) is the file's `name:` or the shader's file name.
//! - `model: Lit | Unlit | Custom | Toon | Foliage | Cloth` (`Custom` needs a `light()` in the
//!   module; a wrong signature is the `prism::light` error with `file:line`), and the booleans
//!   `reads_scene_color`, `prepass`, `shadows`, `oit` are the `#[material(..)]` attributes of the
//!   same name (prism-0cz.36, prism-0cz.38). `reads_scene_color: true` puts the material in the
//!   `Transmissive3d` phase and wants `prepass: false` (a warning at registration otherwise).
//! - v0.4 limits: no `#[storage]`, `#[storage_texture]`, `#[instance]`, `globals(..)`, not
//!   bindless.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use bevy::asset::io::Reader;
use bevy::asset::{AsAssetId, AssetLoader, AssetPath, LoadContext};
use bevy::prelude::*;
use prism_bevy_compat::dynamic_material::{
    ErasedBinding, ErasedSurfaceDesc, ErasedSurfacePlugin, ErasedSurfaceSource, SurfaceTextureDim,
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
    Blend, Cull, MaterialBinding, MaterialBindingKind, ShadingModel, SurfaceMaterialInfo,
    generate_material_module,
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
fn intern(s: &str) -> &'static str {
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

/// A declared texture (`texture_2d<f32>` + sampler; def `HAS_<NAME>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureDecl {
    /// Name.
    pub name: String,
}

/// A declared variant (`Bool`, `U32` or `I32`).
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
    /// Name (`prism_generated::<name>`).
    pub name: String,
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
            shader: shader.to_string(),
            info: SurfaceMaterialInfo::new(intern(name), intern(shader)),
            params: Vec::new(),
            textures: Vec::new(),
            variants: Vec::new(),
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

    /// Adds a texture.
    pub fn with_texture(mut self, name: &str) -> Self {
        self.textures.push(TextureDecl {
            name: name.to_string(),
        });
        self.rehash();
        self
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
        self.info.name = intern(&self.name);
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
        self.shader.hash(&mut h);
        format!("{:?}", self.info).hash(&mut h);
        for p in &self.params {
            p.name.hash(&mut h);
            p.ty.describe().hash(&mut h);
        }
        for t in &self.textures {
            t.name.hash(&mut h);
        }
        for v in &self.variants {
            v.name.hash(&mut h);
            v.ty.describe().hash(&mut h);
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
        }
        for v in &self.variants {
            if !matches!(v.ty, MatType::Bool | MatType::U32 | MatType::I32) {
                return Err(format!(
                    "variant `{}`: only bool, U32(..) or I32(..) in a dynamic material",
                    v.name
                ));
            }
            if !seen.insert(v.name.as_str()) {
                return Err(format!("`{}` declared twice", v.name));
            }
        }
        Ok(())
    }

    /// The `.mat.ron` root lines (indented, one per key) for the configuration that differs from
    /// the defaults (`reads_scene_color`, `prepass`, `shadows`, `oit`), for "Save as".
    pub fn info_flags_ron(&self) -> String {
        let d = SurfaceMaterialInfo::new("", "");
        let now = [
            self.info.reads_scene_color,
            self.info.prepass,
            self.info.shadows,
            self.info.oit,
        ];
        let was = [d.reads_scene_color, d.prepass, d.shadows, d.oit];
        INFO_FLAGS
            .iter()
            .zip(now.iter().zip(was))
            .filter(|(_, (n, w))| **n != *w)
            .map(|(k, (n, _))| format!("    {k}: {n},\n"))
            .collect()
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
        for (i, t) in self.textures.iter().enumerate() {
            out.extend(MaterialBinding::texture(&t.name, 1 + 2 * i as u32, "2d"));
        }
        out
    }

    /// `(module, source)` of `prism_generated::<name>`.
    pub fn generated_module(&self) -> (String, String) {
        (
            format!("prism_generated::{}", self.name),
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
        let n = values.len();
        put(offsets[n], bytemuck::bytes_of(&cutoff));
        put(offsets[n + 1], bytemuck::bytes_of(&flags));
        out
    }

    fn defaults(&self) -> (Vec<MatValue>, Vec<MatValue>) {
        let zero = |ty: &MatType| match ty {
            MatType::F32 => MatValue::F32(0.0),
            MatType::U32 => MatValue::U32(0),
            MatType::I32 => MatValue::I32(0),
            MatType::Vec2 => MatValue::Vec2(Vec2::ZERO),
            MatType::Vec3 => MatValue::Vec3(Vec3::ZERO),
            MatType::Vec4 => MatValue::Vec4(Vec4::ZERO),
            MatType::Color => MatValue::Color(LinearRgba::BLACK),
            MatType::Mat4 => MatValue::Mat4(Mat4::IDENTITY),
            _ => MatValue::Bool(false),
        };
        (
            self.params.iter().map(|p| zero(&p.ty)).collect(),
            self.variants.iter().map(|v| zero(&v.ty)).collect(),
        )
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
    textures: Vec<String>,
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
            defs.push(match ty {
                MatType::U32 => ShaderDefVal::UInt(name.clone().into(), *v),
                MatType::I32 => ShaderDefVal::Int(name.clone().into(), *v as i32),
                _ => ShaderDefVal::Bool(name.clone().into(), *v != 0),
            });
        }
        for (i, name) in self.spec.textures.iter().enumerate() {
            defs.push(ShaderDefVal::Bool(
                name.clone().into(),
                self.has & (1 << i) != 0,
            ));
        }
        defs
    }

    /// The material's name (`prism_generated::<name>`).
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
    blend: Blend,
}

impl DynamicSurfaceMaterial {
    /// Material with zeroed params, `false`/0 variants, no textures and the def's blend.
    pub fn new(def: DynamicSurfaceDef) -> Result<Self, MatError> {
        def.validate().map_err(MatError::Other)?;
        let (values, variants) = def.defaults();
        let spec = Arc::new(DynSpec {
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
                .map(|t| format!("HAS_{}", t.name.to_ascii_uppercase()))
                .collect(),
        });
        Ok(Self {
            blend: def.info.blend,
            textures: vec![None; def.textures.len()],
            def: Arc::new(def),
            spec,
            values,
            variants,
        })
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
        out.push(("blend".into(), Section::Root, MatValue::Blend(self.blend)));
        out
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
                .map(|v| match v {
                    MatValue::Bool(b) => u32::from(*b),
                    MatValue::U32(x) => *x,
                    MatValue::I32(x) => *x as u32,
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
        for (i, t) in self.textures.iter().enumerate() {
            bindings.push(ErasedBinding::Texture {
                binding: 1 + 2 * i as u32,
                dim: SurfaceTextureDim::D2,
                image: t.as_ref().map(Handle::id),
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
            label: format!("{}_material", self.def.name),
            bindings,
            alpha_mode: self.blend.alpha_mode(),
            opaque_render_method: info.opaque_render_method(),
            depth_bias: info.sort_bias,
            reads_view_transmission_texture: info.reads_view_transmission_texture(),
            prepass: info.prepass,
            shadows: info.shadows,
            oit: info.oit,
            vertex_shader: template_handle(&self.def.name, TemplatePass::Vertex),
            fragment_shader: template_handle(&self.def.name, TemplatePass::Fragment),
            prepass_fragment_shader: template_handle(&self.def.name, TemplatePass::Prepass),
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
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
#[require(Transform, Visibility)]
pub struct DynamicMaterial3d(pub Handle<DynamicSurfaceMaterial>);

impl AsAssetId for DynamicMaterial3d {
    type Asset = DynamicSurfaceMaterial;
    fn as_asset_id(&self) -> AssetId<DynamicSurfaceMaterial> {
        self.0.id()
    }
}

/// Registered definitions (generated module and templates), by name.
#[derive(Resource, Default)]
pub struct DynamicDefs {
    pub(crate) by_name: HashMap<String, u64>,
    pub(crate) conflicts: Vec<DefConflict>,
}

impl DynamicDefs {
    /// `def_id` registered for `name`.
    pub fn get(&self, name: &str) -> Option<u64> {
        self.by_name.get(name).copied()
    }

    /// Conflicts seen (prism-sjr.22): two live dynamic materials with the same name and different
    /// definitions. The `prism_generated::<name>` module and the templates are one per name: the
    /// definition registered first stays in effect (stable), the other is ignored and draws with
    /// the wrong layout until one of the two is renamed or stops existing.
    pub fn conflicts(&self) -> &[DefConflict] {
        &self.conflicts
    }
}

/// Two live [`DynamicSurfaceMaterial`]s with the same name and different definitions (see
/// [`DynamicDefs::conflicts`]). A definition change of the same asset (layout hot reload) is not
/// a conflict.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefConflict {
    /// The name (`prism_generated::<name>`).
    pub name: String,
    /// The file (or `(code)`) of the definition registered first, which stays in effect.
    pub active: String,
    /// The file of the definition that arrived later and was ignored (it draws with the layout of
    /// `active`).
    pub ignored: String,
}

/// Registers the generated module and the templates of `def` (unless already at this `def_id`).
pub fn register_def(world: &mut World, def: &DynamicSurfaceDef) {
    let mut defs = world.get_resource_or_init::<DynamicDefs>();
    if defs.by_name.get(&def.name) == Some(&def.id) {
        return;
    }
    if let Some(old) = defs.by_name.insert(def.name.clone(), def.id) {
        debug!(
            "dynamic material `{}`: new definition (layout/config changed; {old:x} → {:x})",
            def.name, def.id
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
    let spec = SurfaceTemplateSpec::new(&def.name, &def.shader).with_model(def.info.model);
    let user = world
        .resource::<AssetServer>()
        .load::<Shader>(spec.user_asset.clone());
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
    validation.0.retain(|l| l.material != def.info.name);
    validation.0.push(UserModuleLayout {
        user: user.id(),
        material: def.info.name,
        file: def.shader.clone(),
        bindings: def.bindings(),
        globals: Vec::new(),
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

/// Before registering `def` (from `id`): if the name already has another definition and some
/// **other** live asset still uses it, it is a conflict (a warning with both files, once per pair)
/// and `def` is not registered (`true`); if only `id` itself used it, it is the legitimate swap
/// of a layout hot reload.
fn check_conflict<A: DynamicAsset>(
    world: &mut World,
    id: AssetId<A>,
    def: &DynamicSurfaceDef,
) -> bool {
    let Some(old) = A::defs(world).get(&def.name) else {
        return false;
    };
    if old == def.id {
        return false;
    }
    let other = world
        .resource::<Assets<A>>()
        .iter()
        .find(|(other, m)| {
            let d = &m.material().def;
            *other != id && d.name == def.name && d.id == old
        })
        .map(|(other, _)| other);
    let Some(other) = other else {
        return false;
    };
    let conflict = DefConflict {
        name: def.name.clone(),
        active: asset_file(world, other),
        ignored: asset_file(world, id),
    };
    let mut defs = A::defs(world);
    if !defs.conflicts.contains(&conflict) {
        warn!(
            "dynamic material `{}`: `{}` and `{}` have the same name and different definitions \
             (params, textures, variants or configuration). The `prism_generated::{}` module is \
             one per name: the one from `{}` stays in effect, and `{}` draws with that layout. \
             Give one of them a different `name:`.",
            conflict.name,
            conflict.active,
            conflict.ignored,
            conflict.name,
            conflict.active,
            conflict.ignored,
        );
        defs.conflicts.push(conflict);
    }
    true
}

pub(crate) fn sync_defs<A: DynamicAsset>(world: &mut World) {
    let events: Vec<AssetId<A>> = world
        .resource_mut::<Messages<AssetEvent<A>>>()
        .iter_current_update_messages()
        .filter_map(|e| match e {
            AssetEvent::Added { id } | AssetEvent::Modified { id } => Some(*id),
            _ => None,
        })
        .collect();
    if events.is_empty() {
        return;
    }
    let defs: Vec<(AssetId<A>, Arc<DynamicSurfaceDef>)> = {
        let assets = world.resource::<Assets<A>>();
        events
            .iter()
            .filter_map(|id| assets.get(*id).map(|m| (*id, m.material().def.clone())))
            .collect()
    };
    for (id, d) in defs {
        if check_conflict::<A>(world, id, &d) {
            continue;
        }
        A::register_def(world, &d);
        if let Some(mut names) = world.get_resource_mut::<prism_debug::DebugMaterialNames>() {
            names.insert(&d.name);
        }
    }
}

/// Plugin for [`DynamicSurfaceMaterial`]: the asset, the `.mat.ron` loader with `shader:`, the
/// type-erased path of `prism_bevy_compat` and definition registration. Add it after
/// `DefaultPlugins` (it pulls in `PrismMaterialPlugin` if missing).
pub struct DynamicSurfaceMaterialPlugin;

impl Plugin for DynamicSurfaceMaterialPlugin {
    fn build(&self, app: &mut App) {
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
            .add_systems(
                PostUpdate,
                sync_defs::<DynamicSurfaceMaterial>.after(bevy::asset::AssetEventSystems),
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
    /// Textures, in declaration order.
    pub textures: Vec<String>,
    /// Variants with their defaults.
    pub variants: Vec<(String, MatType, MatValue)>,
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
    let mut textures: Vec<(String, Option<Handle<Image>>)> = Vec::new();
    let mut variants: Vec<(String, MatType, MatValue)> = Vec::new();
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
        textures = s.textures.iter().map(|n| (n.clone(), None)).collect();
        variants = s.variants.clone();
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
        for key in ["model", "cull"].into_iter().chain(INFO_FLAGS) {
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
                let h = value::texture_path(&lit)
                    .map_err(|v| at(e.span.start, v.0))?
                    .map(|p| load_image(chain::resolve_path(&c.path, &p)));
                match textures.iter_mut().find(|t| t.0 == e.key) {
                    Some(t) => t.1 = h,
                    None if seed.is_some() => {
                        return Err(unknown_in_graph(
                            &at,
                            e,
                            "texture",
                            textures.iter().map(|t| t.0.as_str()),
                        ));
                    }
                    None => textures.push((e.key.to_string(), h)),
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
                        let v = match &lit {
                            Lit::Bool(b) => MatValue::Bool(*b),
                            other => value::infer(other).map_err(|x| at(e.span.start, x.0))?,
                        };
                        if !matches!(v, MatValue::Bool(_) | MatValue::U32(_) | MatValue::I32(_)) {
                            return Err(at(
                                e.span.start,
                                format!("variant `{}`: expected bool, U32(..) or I32(..)", e.key),
                            ));
                        }
                        variants.push((e.key.to_string(), v.natural_type(), v));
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
        if let Some(s) = seed {
            i.double_sided = s.double_sided;
        }
        i.reads_scene_color = reads_scene_color.unwrap_or(i.reads_scene_color);
        i.prepass = prepass.unwrap_or(i.prepass);
        i.shadows = shadows.unwrap_or(i.shadows);
        i.oit = oit.unwrap_or(i.oit);
    });
    for (n, ty, _) in &params {
        def = def.with_param(n, ty.clone());
    }
    for (n, _) in &textures {
        def = def.with_texture(n);
    }
    for (n, ty, _) in &variants {
        def = def.with_variant(n, ty.clone());
    }
    def.ui = ui;
    let mut m = DynamicSurfaceMaterial::new(def)
        .map_err(|e| MatError::Other(format!("{}: {e}", chain[0].path)))?;
    for (n, _, v) in params {
        m.set(&n, v)?;
    }
    for (n, h) in textures {
        m.set(&n, MatValue::Texture(h))?;
    }
    for (n, _, v) in variants {
        m.set(&n, v)?;
    }
    if let Some(b) = blend {
        m.set_blend(b);
    }
    Ok(m)
}
