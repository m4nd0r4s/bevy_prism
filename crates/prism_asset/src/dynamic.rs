//! [`DynamicSurfaceMaterial`]: material sem tipo Rust (`docs/fase-4-design.md` §2.4).
//!
//! A definição ([`DynamicSurfaceDef`]: nome, shader, modelo/cull, params, texturas, variantes)
//! vira o layout exato do grupo do material e o módulo `prism_generated::<nome>`, pela mesma
//! geração do derive ([`prism_material::material::generate_material_module`] e os templates do
//! [`prism_material::codegen`]). O desenho passa pelo caminho apagado do
//! [`prism_bevy_compat::dynamic_material`] (spike P4a): `MaterialProperties` por asset, então
//! dois dinâmicos com layouts diferentes convivem no mesmo frame.
//!
//! ```ron
//! // assets/materials/lava.mat.ron
//! (
//!     shader: "materials/lava.wesl",       // em vez de `type`
//!     model: Lit, blend: Opaque, cull: Back,
//!     params: ( flow_speed: 2.0, tint: Rgba(1.0, 0.3, 0.05, 1.0), uv_scale: (4.0, 4.0), steps: U32(8) ),
//!     textures: ( noise: "textures/noise.png" ),
//!     variants: ( hot: true ),
//!     ui: ( flow_speed: Range(0.0, 8.0) ),
//! )
//! ```
//!
//! - Tipos dos params inferidos do literal ([`crate::value::infer`]); inteiros explícitos.
//! - Toda textura é opcional no shader: o def `HAS_<NOME>` diz se há imagem (sem imagem, o
//!   `FallbackImage`). Só `texture_2d` na v0.4.
//! - Variantes `bool`, `U32(..)`, `I32(..)` (defs como no tipado).
//! - O nome (`prism_generated::<nome>`) é o `name:` do arquivo ou o nome do arquivo do shader.
//! - Limites v0.4: sem `#[storage]`, `#[storage_texture]`, `#[instance]`, `globals(..)`, não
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
use prism_material::codegen::{
    SurfaceTemplateSpec, SurfaceUserModules, TemplatePass, insert_templates, template_handle,
};
use prism_material::material::{
    Blend, Cull, MaterialBinding, MaterialBindingKind, ShadingModel, SurfaceMaterialInfo,
    generate_material_module,
};
use prism_material::plugin::{SurfaceHooks, SurfaceValidation, UserModuleLayout, user_hooks};
use prism_material::specialize::{SurfaceRenderState, specialize_surface_material};
use prism_shader::GeneratedModules;

use crate::chain::{self, ChainFile};
use crate::doc::MatDoc;
use crate::error::MatError;
use crate::value::{self, Changed, Lit, MatSetError, MatType, MatValue, Section};

/// `&'static str` para nomes que vivem enquanto o app vive (o `SurfaceMaterialInfo` e o gerador
/// de structs pedem `'static`). Cada texto é guardado uma vez.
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

/// Um param declarado.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamDecl {
    /// Nome.
    pub name: String,
    /// Tipo (`F32`, `U32`, `I32`, `Vec2`, `Vec3`, `Vec4`, `Color`, `Mat4`).
    pub ty: MatType,
}

/// Uma textura declarada (`texture_2d<f32>` + sampler; def `HAS_<NOME>`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureDecl {
    /// Nome.
    pub name: String,
}

/// Uma variante declarada (`Bool`, `U32` ou `I32`).
#[derive(Clone, Debug, PartialEq)]
pub struct VariantDecl {
    /// Nome (o def é o nome em maiúsculas).
    pub name: String,
    /// Tipo.
    pub ty: MatType,
}

/// Definição de um material dinâmico: vira o layout e o módulo gerado.
#[derive(Clone, Debug)]
pub struct DynamicSurfaceDef {
    /// Nome (`prism_generated::<nome>`).
    pub name: String,
    /// Caminho de asset do módulo do usuário.
    pub shader: String,
    /// Configuração (modelo, cull, ..; o blend do tipo é o padrão das instâncias).
    pub info: SurfaceMaterialInfo,
    /// Params, na ordem do uniform.
    pub params: Vec<ParamDecl>,
    /// Texturas, na ordem dos bindings.
    pub textures: Vec<TextureDecl>,
    /// Variantes.
    pub variants: Vec<VariantDecl>,
    /// Metadados do inspector (`ui: ( nome: Range(a, b) )`).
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
            "{what} `{s}` não é um identificador WESL (snake_case)"
        ))
    }
}

impl DynamicSurfaceDef {
    /// Definição vazia de `name` com o módulo do usuário `shader` (caminho de asset).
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

    /// Acrescenta um param.
    pub fn with_param(mut self, name: &str, ty: MatType) -> Self {
        self.params.push(ParamDecl {
            name: name.to_string(),
            ty,
        });
        self.rehash();
        self
    }

    /// Acrescenta uma textura.
    pub fn with_texture(mut self, name: &str) -> Self {
        self.textures.push(TextureDecl {
            name: name.to_string(),
        });
        self.rehash();
        self
    }

    /// Acrescenta uma variante.
    pub fn with_variant(mut self, name: &str, ty: MatType) -> Self {
        self.variants.push(VariantDecl {
            name: name.to_string(),
            ty,
        });
        self.rehash();
        self
    }

    /// Troca a configuração (modelo, cull, blend padrão, ...); `name`/`shader` ficam.
    pub fn with_info(mut self, f: impl FnOnce(&mut SurfaceMaterialInfo)) -> Self {
        f(&mut self.info);
        self.info.name = intern(&self.name);
        self.info.shader = intern(&self.shader);
        self.rehash();
        self
    }

    /// Hash da definição (layout, shader e configuração): o `def_id` da chave do pipeline.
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

    /// Verifica nomes e tipos (identificadores WESL, tipos aceitos, nomes repetidos).
    pub fn validate(&self) -> Result<(), String> {
        check_ident("o nome do material", &self.name)?;
        let mut seen = HashSet::new();
        for p in &self.params {
            check_ident("o param", &p.name)?;
            if param_info(&p.ty).is_none() {
                return Err(format!(
                    "param `{}`: tipo {} não vai num uniform",
                    p.name,
                    p.ty.describe()
                ));
            }
            if !seen.insert(p.name.as_str()) {
                return Err(format!("`{}` declarado duas vezes", p.name));
            }
        }
        for t in &self.textures {
            check_ident("a textura", &t.name)?;
            if !seen.insert(t.name.as_str()) {
                return Err(format!("`{}` declarado duas vezes", t.name));
            }
        }
        for v in &self.variants {
            if !matches!(v.ty, MatType::Bool | MatType::U32 | MatType::I32) {
                return Err(format!(
                    "variante `{}`: só bool, U32(..) ou I32(..) num material dinâmico",
                    v.name
                ));
            }
            if !seen.insert(v.name.as_str()) {
                return Err(format!("`{}` declarado duas vezes", v.name));
            }
        }
        Ok(())
    }

    /// Nome do struct do uniform (`<Nome>Params`, como no derive).
    pub fn params_struct(&self) -> String {
        format!("{}Params", camel(&self.name))
    }

    /// `(offsets, size)` do uniform (params + `alpha_cutoff` + `flags`, layout `uniform`).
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

    /// Os bindings do grupo do material (os mesmos que o derive geraria).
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

    /// `(módulo, fonte)` de `prism_generated::<nome>`.
    pub fn generated_module(&self) -> (String, String) {
        (
            format!("prism_generated::{}", self.name),
            generate_material_module(&self.name, &self.bindings()),
        )
    }

    /// Bytes do uniform `params` para `values` (na ordem de [`Self::params`]).
    pub fn uniform_bytes(&self, values: &[MatValue], blend: Blend) -> Vec<u8> {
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
        let (flags, cutoff) = self.info.flags(blend);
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

/// Dados da especialização que viajam na chave (o `user_specialize` do Bevy é um ponteiro de
/// função, sem contexto).
#[derive(Debug)]
pub struct DynSpec {
    def_id: u64,
    info: SurfaceMaterialInfo,
    /// `(def, tipo)` de cada variante (o derive usa `Bool`/`UInt`/`Int` pelo tipo).
    variants: Vec<(String, MatType)>,
    textures: Vec<String>,
}

/// Chave do pipeline de um dinâmico: id da definição + estado + `HAS_*` + variantes.
#[derive(Clone, Debug)]
pub struct DynKey {
    spec: Arc<DynSpec>,
    state: SurfaceRenderState,
    has: u64,
    variants: Vec<u32>,
    debug: prism_debug::DebugKey,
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

/// Material definido só por dados (arquivo, inspector, shader graph).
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
    /// Material com zeros nos params, `false`/0 nas variantes, sem texturas e o blend do def.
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

    /// A definição.
    pub fn def(&self) -> &Arc<DynamicSurfaceDef> {
        &self.def
    }

    /// Blend desta instância.
    pub fn blend(&self) -> Blend {
        self.blend
    }

    /// Troca o blend desta instância.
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

    /// Escreve o param, a textura ou a variante `name` (tipo checado contra a definição; valor
    /// igual → [`Changed::No`]).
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

    /// Valor atual de `name` (param, textura ou variante).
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

    /// Troca a textura `name`.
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

    /// Troca a variante `name` (pipeline novo na primeira vez que o valor aparece).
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

    /// Todos os valores, por nome (params, texturas, variantes e `blend`), com a seção de cada.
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

    /// `true` se alguma textura do material é `image`.
    pub fn uses_image(&self, image: AssetId<Image>) -> bool {
        self.textures.iter().flatten().any(|h| h.id() == image)
    }

    /// Bytes do uniform `params` (para comparar com o tipado).
    pub fn uniform_bytes(&self) -> Vec<u8> {
        self.def.uniform_bytes(&self.values, self.blend)
    }

    fn key(&self) -> DynKey {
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
            // Buffer de debug (Fase 4 §4.1): o mesmo binding 127 só fragment dos tipados.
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
            reads_view_transmission_texture: info.features.transmission,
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
        // Mesma ordem do `specialize` gerado: variantes, `HAS_*`, depois o comum.
        let mut defs: Vec<ShaderDefVal> = Vec::new();
        for ((name, ty), v) in key.spec.variants.iter().zip(&key.variants) {
            defs.push(match ty {
                MatType::U32 => ShaderDefVal::UInt(name.clone().into(), *v),
                MatType::I32 => ShaderDefVal::Int(name.clone().into(), *v as i32),
                _ => ShaderDefVal::Bool(name.clone().into(), *v != 0),
            });
        }
        for (i, name) in key.spec.textures.iter().enumerate() {
            defs.push(ShaderDefVal::Bool(
                name.clone().into(),
                key.has & (1 << i) != 0,
            ));
        }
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

/// Entidade desenhada com um [`DynamicSurfaceMaterial`] (junto com `Mesh3d`).
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
#[require(Transform, Visibility)]
pub struct DynamicMaterial3d(pub Handle<DynamicSurfaceMaterial>);

impl AsAssetId for DynamicMaterial3d {
    type Asset = DynamicSurfaceMaterial;
    fn as_asset_id(&self) -> AssetId<DynamicSurfaceMaterial> {
        self.0.id()
    }
}

/// Definições registradas (módulo e templates gerados), por nome.
#[derive(Resource, Default)]
pub struct DynamicDefs {
    by_name: HashMap<String, u64>,
    conflicts: Vec<DefConflict>,
}

impl DynamicDefs {
    /// `def_id` registrado para `name`.
    pub fn get(&self, name: &str) -> Option<u64> {
        self.by_name.get(name).copied()
    }

    /// Conflitos vistos (prism-sjr.22): dois dinâmicos vivos com o mesmo nome e definições
    /// diferentes. O módulo `prism_generated::<nome>` e os templates são um por nome: a
    /// definição registrada antes continua valendo (estável), a outra é ignorada e desenha com o
    /// layout errado até um dos dois mudar de nome ou deixar de existir.
    pub fn conflicts(&self) -> &[DefConflict] {
        &self.conflicts
    }
}

/// Dois [`DynamicSurfaceMaterial`] vivos com o mesmo nome e definições diferentes (ver
/// [`DynamicDefs::conflicts`]). Uma troca de definição do mesmo asset (hot reload do layout)
/// não é conflito.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DefConflict {
    /// O nome (`prism_generated::<nome>`).
    pub name: String,
    /// O arquivo (ou `(código)`) da definição registrada antes, que continua valendo.
    pub active: String,
    /// O arquivo da definição que chegou depois e foi ignorada (desenha com o layout de
    /// `active`).
    pub ignored: String,
}

/// Registra o módulo gerado e os templates de `def` (se ainda não estiverem com este `def_id`).
pub fn register_def(world: &mut World, def: &DynamicSurfaceDef) {
    let mut defs = world.get_resource_or_init::<DynamicDefs>();
    if defs.by_name.get(&def.name) == Some(&def.id) {
        return;
    }
    if let Some(old) = defs.by_name.insert(def.name.clone(), def.id) {
        debug!(
            "material dinâmico `{}`: definição nova (layout/config mudou; {old:x} → {:x})",
            def.name, def.id
        );
    }
    let (module, source) = def.generated_module();
    world.init_resource::<GeneratedModules>();
    world.resource_scope(|world, mut modules: Mut<GeneratedModules>| {
        let mut shaders = world.resource_mut::<Assets<Shader>>();
        modules.register(&mut shaders, &module, source);
    });
    let spec = SurfaceTemplateSpec::new(&def.name, &def.shader);
    let user = world
        .resource::<AssetServer>()
        .load::<Shader>(spec.user_asset.clone());
    let already = world.get_resource::<SurfaceHooks>().is_some_and(|h| {
        h.0.iter()
            .any(|(s, _)| s.name == spec.name && s.user_asset == spec.user_asset)
    });
    if !already {
        // Hooks já conhecidos se o módulo do usuário já carregou; senão o `sync_vertex_hooks`
        // do `prism_material` os aplica quando ele carregar.
        let src = world
            .resource::<Assets<Shader>>()
            .get(user.id())
            .map(|s| s.source.as_str().to_owned());
        let spec = match src.as_deref().map(user_hooks) {
            Some(Ok(h)) | Some(Err((h, _))) => spec.with_hooks(&h),
            None => spec,
        };
        {
            let mut shaders = world.resource_mut::<Assets<Shader>>();
            if let Err(e) = insert_templates(&mut shaders, &spec) {
                error!("material dinâmico `{}`: {e}", def.name);
                return;
            }
        }
        world
            .get_resource_or_init::<SurfaceUserModules>()
            .0
            .push(user.clone());
        world
            .get_resource_or_init::<SurfaceHooks>()
            .0
            .push((spec, user.clone()));
    }
    let mut validation = world.get_resource_or_init::<SurfaceValidation>();
    validation.0.retain(|l| l.material != def.info.name);
    validation.0.push(UserModuleLayout {
        user: user.id(),
        material: def.info.name,
        file: def.shader.clone(),
        bindings: def.bindings(),
        globals: Vec::new(),
    });
}

/// Arquivo de um asset (ou `(código)`).
fn asset_file(world: &World, id: AssetId<DynamicSurfaceMaterial>) -> String {
    world
        .resource::<AssetServer>()
        .get_path(id)
        .map_or_else(|| "(código)".to_string(), |p| p.to_string())
}

/// Antes de registrar `def` (de `id`): se o nome já tem outra definição e algum **outro** asset
/// vivo ainda a usa, é conflito (aviso com os dois arquivos, uma vez por par) e `def` não é
/// registrada (`true`); se só o próprio `id` a usava, é a troca legítima do hot reload de layout.
fn check_conflict(
    world: &mut World,
    id: AssetId<DynamicSurfaceMaterial>,
    def: &DynamicSurfaceDef,
) -> bool {
    let Some(old) = world
        .get_resource::<DynamicDefs>()
        .and_then(|d| d.get(&def.name))
    else {
        return false;
    };
    if old == def.id {
        return false;
    }
    let other = world
        .resource::<Assets<DynamicSurfaceMaterial>>()
        .iter()
        .find(|(other, m)| *other != id && m.def.name == def.name && m.def.id == old)
        .map(|(other, _)| other);
    let Some(other) = other else {
        return false;
    };
    let conflict = DefConflict {
        name: def.name.clone(),
        active: asset_file(world, other),
        ignored: asset_file(world, id),
    };
    let mut defs = world.resource_mut::<DynamicDefs>();
    if !defs.conflicts.contains(&conflict) {
        warn!(
            "material dinâmico `{}`: `{}` e `{}` têm o mesmo nome e definições diferentes \
             (params, texturas, variantes ou configuração). O módulo `prism_generated::{}` é um \
             por nome: continua valendo o de `{}`, e `{}` desenha com esse layout. Dê um `name:` \
             diferente a um deles.",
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

fn sync_defs(world: &mut World) {
    let events: Vec<AssetId<DynamicSurfaceMaterial>> = world
        .resource_mut::<Messages<AssetEvent<DynamicSurfaceMaterial>>>()
        .iter_current_update_messages()
        .filter_map(|e| match e {
            AssetEvent::Added { id } | AssetEvent::Modified { id } => Some(*id),
            _ => None,
        })
        .collect();
    if events.is_empty() {
        return;
    }
    let defs: Vec<(AssetId<DynamicSurfaceMaterial>, Arc<DynamicSurfaceDef>)> = {
        let assets = world.resource::<Assets<DynamicSurfaceMaterial>>();
        events
            .iter()
            .filter_map(|id| assets.get(*id).map(|m| (*id, m.def.clone())))
            .collect()
    };
    for (id, d) in defs {
        if check_conflict(world, id, &d) {
            continue;
        }
        register_def(world, &d);
        if let Some(mut names) = world.get_resource_mut::<prism_debug::DebugMaterialNames>() {
            names.insert(&d.name);
        }
    }
}

/// Plugin do [`DynamicSurfaceMaterial`]: asset, loader de `.mat.ron` com `shader:`, o caminho
/// apagado do `prism_bevy_compat` e o registro das definições. Adicione depois dos
/// `DefaultPlugins` (puxa o `PrismMaterialPlugin` se faltar).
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
        app.init_asset::<DynamicSurfaceMaterial>()
            .init_resource::<DynamicDefs>()
            .register_asset_loader(DynamicMatLoader(Some(log)))
            .add_plugins(ErasedSurfacePlugin::<
                DynamicSurfaceMaterial,
                DynamicMaterial3d,
            >::default())
            .add_systems(PostUpdate, sync_defs.after(bevy::asset::AssetEventSystems));
        crate::hot::track_material::<DynamicSurfaceMaterial>(app);
        crate::pipelines_file::track_prewarm::<DynamicSurfaceMaterial>(app);
        // Fase 4 §4.1: ligar/desligar o debug re-especializa os dinâmicos também.
        prism_debug::register_touch(
            app,
            prism_material::plugin::touch_materials_of::<DynamicSurfaceMaterial>,
        );
    }
}

// ---------------------------------------------------------------------------
// `.mat.ron` dinâmico
// ---------------------------------------------------------------------------

/// Loader de `.mat.ron` com `shader:` para [`DynamicSurfaceMaterial`] (sem extensão; escolhido
/// pelo tipo pedido, B8). O [`LoadLog`](crate::hot::LoadLog) anota os textos carregados.
#[derive(TypePath, Default)]
pub struct DynamicMatLoader(pub Option<crate::hot::LoadLog>);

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
        if let Some(log) = &self.0 {
            log.push(&path, &src);
        }
        let chain = chain::read_chain(ctx, path, src).await?;
        build_dynamic(&chain, &mut |p| ctx.load(p))
    }
}

fn model(l: &Lit) -> Result<ShadingModel, String> {
    match l {
        Lit::Ident(i) if i == "Lit" => Ok(ShadingModel::Lit),
        Lit::Ident(i) if i == "Unlit" => Ok(ShadingModel::Unlit),
        _ => Err("`model`: esperado Lit ou Unlit".into()),
    }
}

fn cull(l: &Lit) -> Result<Cull, String> {
    match l {
        Lit::Ident(i) if i == "Back" => Ok(Cull::Back),
        Lit::Ident(i) if i == "Front" => Ok(Cull::Front),
        Lit::Ident(i) if i == "None" => Ok(Cull::None),
        _ => Err("`cull`: esperado Back, Front ou None".into()),
    }
}

/// Monta um dinâmico a partir da cadeia (filho primeiro). Declarações vêm de todos os arquivos
/// (o pai declara, o filho sobrescreve valores); mudar o tipo de um param no filho é erro.
pub fn build_dynamic(
    chain: &[ChainFile],
    load_image: &mut dyn FnMut(AssetPath<'static>) -> Handle<Image>,
) -> Result<DynamicSurfaceMaterial, MatError> {
    if let Some(t) = chain::chain_type(chain)? {
        return Err(MatError::Other(format!(
            "{}: `type: \"{t}\"` é de um material tipado; carregue como o tipo Rust (ou use \
             `shader:` para um material dinâmico)",
            chain[0].path
        )));
    }
    let mut shader: Option<(String, AssetPath<'static>)> = None;
    let mut name: Option<String> = None;
    let mut info_model = None;
    let mut info_cull = None;
    let mut blend = None;
    // (nome, tipo, valor) na ordem de declaração do ancestral mais antigo.
    let mut params: Vec<(String, MatType, MatValue)> = Vec::new();
    let mut textures: Vec<(String, Option<Handle<Image>>)> = Vec::new();
    let mut variants: Vec<(String, MatType, MatValue)> = Vec::new();
    let mut ui: Vec<(String, (f64, f64))> = Vec::new();
    for c in chain.iter().rev() {
        let file = c.path.to_string();
        let doc = MatDoc::parse(&c.src).map_err(|e| MatError::doc(&file, e))?;
        let at = |off: usize, msg: String| MatError::doc(&file, doc.error_at(off, msg));
        if let Some(s) = doc.string("shader").map_err(|e| MatError::doc(&file, e))? {
            shader = Some((s, c.path.clone()));
        }
        if let Some(n) = doc.string("name").map_err(|e| MatError::doc(&file, e))? {
            name = Some(n);
        }
        for (key, slot) in [("model", 0), ("cull", 1), ("blend", 2)] {
            let Some(e) = doc.get(key) else { continue };
            let lit = e.lit().map_err(|v| at(e.span.start, v.0))?;
            match slot {
                0 => info_model = Some(model(&lit).map_err(|m| at(e.span.start, m))?),
                1 => info_cull = Some(cull(&lit).map_err(|m| at(e.span.start, m))?),
                _ => {
                    blend = Some(match value::to_typed(&lit, &MatType::Blend) {
                        Ok(MatValue::Blend(b)) => b,
                        Ok(_) => unreachable!(),
                        Err(v) => return Err(at(e.span.start, v.0)),
                    })
                }
            }
        }
        if let Some(sec) = doc.params.as_ref() {
            for e in &sec.fields {
                let lit = e.lit().map_err(|v| at(e.span.start, v.0))?;
                match params.iter_mut().find(|p| p.0 == e.key) {
                    Some(p) => {
                        p.2 = value::to_typed(&lit, &p.1).map_err(|v| {
                            at(
                                e.span.start,
                                format!(
                                    "`{}`: o pai declarou {} ({}); mudar o tipo no filho não é \
                                     permitido",
                                    e.key,
                                    p.1.describe(),
                                    v.0
                                ),
                            )
                        })?;
                    }
                    None => {
                        let v = value::infer(&lit)
                            .map_err(|v| at(e.span.start, format!("`{}`: {}", e.key, v.0)))?;
                        if matches!(v, MatValue::Bool(_)) {
                            return Err(at(
                                e.span.start,
                                format!("`{}`: bool não vai no uniform; use `variants`", e.key),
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
                    None => {
                        let v = match &lit {
                            Lit::Bool(b) => MatValue::Bool(*b),
                            other => value::infer(other).map_err(|x| at(e.span.start, x.0))?,
                        };
                        if !matches!(v, MatValue::Bool(_) | MatValue::U32(_) | MatValue::I32(_)) {
                            return Err(at(
                                e.span.start,
                                format!("variante `{}`: esperado bool, U32(..) ou I32(..)", e.key),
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
                        format!("`ui.{}`: esperado Range(min, max)", e.key),
                    ));
                }
            }
        }
    }
    let Some((shader, shader_file)) = shader else {
        return Err(MatError::Other(format!(
            "{}: falta `shader: \"materials/x.wesl\"` (material dinâmico) ou `type: \"..\"` \
             (material tipado)",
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
