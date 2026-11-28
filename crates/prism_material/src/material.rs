//! O trait [`SurfaceMaterial`] (implementado por `#[derive(SurfaceMaterial)]`), a configuração
//! por tipo ([`SurfaceMaterialInfo`]), o estado por instância ([`Blend`]) e o gerador do módulo
//! `prism_generated::<nome>` (`docs/phase-3-design.md` §4).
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
//!     #[texture] normal: Option<Handle<Image>>,   // def HAS_NORMAL; sem imagem → FallbackImage
//!     #[variant] triplanar: bool,                 // def TRIPLANAR (@if) → pipeline próprio
//!     #[blend] blend: Blend,                      // sobrescreve o `blend` do tipo
//!     cpu_only: u32,                              // sem atributo: ignorado pela GPU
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
//! # Atributos de tipo: `#[material(..)]`
//!
//! | Atributo | Padrão | Efeito |
//! |---|---|---|
//! | `shader = "materials/x.wesl"` | obrigatório | módulo do usuário (asset) com `surface()` (e `vertex()` opcional, detectado) |
//! | `model = Lit \| Unlit \| Custom \| Toon \| Foliage \| Cloth` | `Lit` | [`ShadingModel`]; os quatro últimos usam o loop de luz do `light@1` (`light()`/`ambient()`), forçam `Forward` e não aceitam `features(..)` |
//! | `blend = Opaque \| Masked(0.5) \| AlphaBlend \| Premultiplied \| Additive \| Multiply \| AlphaToCoverage` | `Opaque` | [`Blend`] do tipo |
//! | `cull = Back \| Front \| None` | `Back` | [`Cull`] em todos os passes |
//! | `double_sided`, `fog` | `false`, `true` | flags do `StandardMaterial` |
//! | `depth_write`, `depth_test` | `true`, `true` | `depth_test = false` → `CompareFunction::Always` |
//! | `depth_bias` | `0.0` | `DepthBiasState::constant` |
//! | `sort_bias` | `0.0` | `Material::depth_bias` (ordem de desenho dos transparentes) |
//! | `prepass`, `shadows`, `oit` | `true` | `Material::enable_*` (por tipo; A2) |
//! | `reads_scene_color` | `false` | `Material::reads_view_transmission_texture`: o material vai para a fase `Transmissive3d` e `bevy_prism::scene::color()` lê a cor da cena (exige `ScreenSpaceTransmission` na câmera; Fase 5 §3.1). Peça junto `prepass = false` (senão a depth lida é a do próprio material; aviso no registro) |
//! | `render_method = Auto \| Forward \| Deferred` | `Auto` | [`RenderMethod`] |
//! | `features(clearcoat, anisotropy, transmission, subsurface)` | — | defs `STANDARD_MATERIAL_*` |
//! | `globals(Weather, ..)` | — | [`MaterialGlobals`](crate::globals::MaterialGlobals) nos bindings 110.. |
//! | `name = "rock"` | `snake_case` do tipo | `prism_generated::rock` |
//! | `specialize = minha_fn` | — | `fn(&MaterialPipeline, &mut RenderPipelineDescriptor, &MeshVertexBufferLayoutRef, MaterialPipelineKey<Self>) -> Result<(), SpecializedMeshPipelineError>`, chamada por último |
//!
//! # Luz própria (`model = Custom`, Fase 5)
//!
//! O módulo do usuário declara `fn light(l: LightInput, s: Surface) -> vec3<f32>` (obrigatória;
//! assinatura conferida com `arquivo:linha` quando o módulo carrega) e, opcionalmente,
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
//! O loop de luz não tem clearcoat, anisotropia, transmissão nem subsurface: `features(..)` com
//! um modelo de luz própria é erro de compilação:
//!
//! ```compile_fail
//! use bevy::prelude::*;
//! use prism_material::prelude::*;
//!
//! #[derive(SurfaceMaterial, Asset, TypePath, Clone)]
//! #[material(shader = "materials/glass.wesl", model = Custom, features(transmission))]
//! struct Glass { #[param] tint: Vec4 }
//! # fn main() {}
//! // error: SurfaceMaterial: model = Custom não suporta `features(transmission)` na v0.5 ..
//! ```
//!
//! E os modelos de luz própria são sempre forward:
//!
//! ```compile_fail
//! use bevy::prelude::*;
//! use prism_material::prelude::*;
//!
//! #[derive(SurfaceMaterial, Asset, TypePath, Clone)]
//! #[material(shader = "materials/hero.wesl", model = Toon, render_method = Deferred)]
//! struct Hero { #[param] tint: Vec4 }
//! # fn main() {}
//! // error: SurfaceMaterial: model = Toon é sempre forward ..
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
//! # Atributos de campo
//!
//! | Atributo | Tipo | Gera |
//! |---|---|---|
//! | `#[param]` (`range`/`ui` aceitos, para o inspetor) | `GpuLayout` válido em uniform (`f32`, `Vec2..4`, `LinearRgba`, `u32`, `Mat4`, `GpuType`) | campo de `<Nome>Params` (`@binding(0)`, `params`) |
//! | `#[texture]` (`dim = "2d" \| "cube" \| "3d" \| "2d_array"`; `srgb`/`normal_map` aceitos) | `Handle<Image>` / `Option<Handle<Image>>` / `GpuTexture` | `var <campo>: texture_*<f32>` + `<campo>_sampler`; `Option` → def `HAS_<CAMPO>`; `GpuTexture` (escrita por um kernel) → consumidor no grafo |
//! | `#[storage(read)]` | `GpuBuffer<T>` | `var<storage, read> <campo>: array<T>`; o material vira consumidor do buffer no grafo ([`crate::consumer`]) |
//! | `#[storage_texture(read, format = "rgba8unorm")]` (`dim = "2d" \| "3d"`) | `GpuTexture` / `Handle<Image>` | `var <campo>: texture_storage_2d<rgba8unorm, read>` (lida com `textureLoad`, sem sampler); `GpuTexture` → consumidor no grafo. O formato precisa de suporte a storage só leitura (`GpuCapabilities::storage_formats`) |
//! | `#[variant]` | `bool`, `u32`, `i32`, enum `GpuType` (`Clone + Eq + Hash`) | shader def `<CAMPO>` (`@if`/`constants::`), um pipeline por valor |
//! | `#[blend]` | [`Blend`] | blend por instância |
//!
//! | `#[instance]` | `GpuLayout` válido em storage | campo do componente `<Tipo>Instance` (ver [`crate::instance`]); no shader, `<nome>::instance_at(in.tag)` |

use bevy::prelude::*;
use prism_bevy_compat::material::{
    AlphaMode, CompareFunction, Face, OpaqueRendererMethod, StandardMaterialFlags,
};
use prism_gpu::layout::StructDef;

use crate::codegen::SurfaceTemplateSpec;

use crate::specialize::SurfaceRenderState;
pub use prism_macros::SurfaceMaterial;

/// Modelo de shading (`#[material(model = ..)]`).
///
/// `Custom`, `Toon`, `Foliage` e `Cloth` trocam o `apply_pbr_lighting` do Bevy pelo loop de luz
/// do Prism (contrato `bevy_prism::light@1`, `docs/surface-contract.md` §7): o `light()` de um
/// módulo é chamado por luz e o `ambient()` uma vez. Eles **forçam `Forward`** (o pass de luz do
/// deferred é do Bevy) e não aceitam `features(..)` (erro do derive).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ShadingModel {
    /// PBR do Bevy (`apply_pbr_lighting`).
    #[default]
    Lit,
    /// Sem luz: cor = `base_color + emissive` (como `StandardMaterial { unlit: true }`).
    Unlit,
    /// Luz do usuário: `fn light(l: LightInput, s: Surface) -> vec3<f32>` (obrigatória) e
    /// `fn ambient(a: AmbientInput, s: Surface) -> vec3<f32>` (opcional; sem ela,
    /// `bevy_prism::light_std::standard_ambient`) no módulo do `surface()`.
    Custom,
    /// Toon pronto (`bevy_prism::shading::toon`): bandas, sombra binarizada, highlight duro, rim.
    Toon,
    /// Folhagem pronta (`bevy_prism::shading::foliage`): wrap lighting + translucidez por trás.
    Foliage,
    /// Tecido pronto (`bevy_prism::shading::cloth`): sheen de Charlie + Lambert.
    Cloth,
}

impl ShadingModel {
    /// Os seis modelos.
    pub const ALL: [Self; 6] = [
        Self::Lit,
        Self::Unlit,
        Self::Custom,
        Self::Toon,
        Self::Foliage,
        Self::Cloth,
    ];

    /// Usa o loop de luz do Prism (`light@1`) no lugar do `apply_pbr_lighting`.
    pub fn custom_light(self) -> bool {
        matches!(
            self,
            Self::Custom | Self::Toon | Self::Foliage | Self::Cloth
        )
    }

    /// Módulo WESL de um modelo pronto (`bevy_prism::shading::toon`, ..), com `light()` e
    /// `ambient()`.
    pub fn builtin_module(self) -> Option<&'static str> {
        match self {
            Self::Toon => Some("bevy_prism::shading::toon"),
            Self::Foliage => Some("bevy_prism::shading::foliage"),
            Self::Cloth => Some("bevy_prism::shading::cloth"),
            _ => None,
        }
    }

    /// Nome (o do atributo `model = ..`).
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

    /// Pelo nome (`"Toon"`), como no `#[material(model = ..)]` e no `.mat.ron`.
    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == name)
    }
}

/// Mistura (`#[material(blend = ..)]` ou um campo `#[blend]`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Blend {
    /// Opaco.
    #[default]
    Opaque,
    /// Recorte: descarta onde `alpha < cutoff` (também no prepass e nas sombras).
    Masked(f32),
    /// Transparência com alpha (OIT se a câmera tiver).
    AlphaBlend,
    /// Alpha premultiplicado (OIT se a câmera tiver).
    Premultiplied,
    /// Aditivo (OIT se a câmera tiver).
    Additive,
    /// Multiplicativo (sempre ordenado).
    Multiply,
    /// Alpha to coverage (com MSAA).
    AlphaToCoverage,
}

impl Blend {
    /// O `AlphaMode` do Bevy.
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

    /// `alpha_cutoff` do uniform (0,5 fora do `Masked`, como o `StandardMaterial`).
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

/// Face descartada (`#[material(cull = ..)]`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Cull {
    /// Faces de trás.
    #[default]
    Back,
    /// Faces da frente.
    Front,
    /// Nenhuma.
    None,
}

impl Cull {
    /// O `Option<Face>` do wgpu.
    pub fn face(self) -> Option<Face> {
        match self {
            Cull::Back => Some(Face::Back),
            Cull::Front => Some(Face::Front),
            Cull::None => None,
        }
    }
}

/// Caminho dos opacos (`#[material(render_method = ..)]`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RenderMethod {
    /// Respeita o `DefaultOpaqueRendererMethod` (vira `Forward` com transmissão, subsurface ou
    /// anisotropia: o G-buffer não as guarda; A12).
    #[default]
    Auto,
    /// Sempre forward.
    Forward,
    /// Deferred (se a câmera tiver).
    Deferred,
}

/// Features caras do PBR (`#[material(features(..))]`): ligam os defs `STANDARD_MATERIAL_*`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SurfaceFeatures {
    /// `Surface.clearcoat`/`clearcoat_roughness`.
    pub clearcoat: bool,
    /// `Surface.anisotropy`/`anisotropy_dir`.
    pub anisotropy: bool,
    /// `Surface.transmission`/`thickness`/`ior` (transmissão especular).
    pub transmission: bool,
    /// `Surface.subsurface` (transmissão difusa).
    pub subsurface: bool,
}

/// Configuração por tipo de um surface material (os `#[material(..)]`).
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceMaterialInfo {
    /// Nome (`prism_generated::<nome>`).
    pub name: &'static str,
    /// Caminho de asset do módulo do usuário.
    pub shader: &'static str,
    /// Modelo de shading.
    pub model: ShadingModel,
    /// Blend do tipo (um campo `#[blend]` sobrescreve por instância).
    pub blend: Blend,
    /// Face descartada.
    pub cull: Cull,
    /// Dupla face (corrige a normal das faces de trás).
    pub double_sided: bool,
    /// Neblina.
    pub fog: bool,
    /// Escreve a profundidade.
    pub depth_write: bool,
    /// Testa a profundidade (`false` → `Always`).
    pub depth_test: bool,
    /// `DepthBiasState::constant`.
    pub depth_bias: f32,
    /// `Material::depth_bias` (ordem dos transparentes).
    pub sort_bias: f32,
    /// `Material::enable_prepass`.
    pub prepass: bool,
    /// `Material::enable_shadows`.
    pub shadows: bool,
    /// `Material::enable_oit`.
    pub oit: bool,
    /// `#[material(reads_scene_color)]`: lê a cor da cena (`bevy_prism::scene::color`, Fase 5
    /// §3.1); liga `Material::reads_view_transmission_texture`.
    pub reads_scene_color: bool,
    /// Caminho dos opacos.
    pub render_method: RenderMethod,
    /// Features do PBR.
    pub features: SurfaceFeatures,
    /// Versão do contrato (só `1`).
    pub contract: u32,
}

impl SurfaceMaterialInfo {
    /// Os padrões da tabela do [módulo](self) para `name`/`shader`.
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

    /// `StandardMaterialFlags` + `alpha_cutoff` do uniform para `blend` (o do tipo ou o da
    /// instância).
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

    /// `Material::reads_view_transmission_texture`: transmissão especular ou
    /// `reads_scene_color` (o material desenha na `Transmissive3d`, depois dos opacos).
    pub fn reads_view_transmission_texture(&self) -> bool {
        self.features.transmission || self.reads_scene_color
    }

    /// Estado de render que entra na chave do pipeline.
    pub fn render_state(&self) -> SurfaceRenderState {
        SurfaceRenderState {
            cull: self.cull.face(),
            depth_bias: self.depth_bias as i32,
            depth_write: self.depth_write,
            depth_compare: (!self.depth_test).then_some(CompareFunction::Always),
        }
    }

    /// `Material::opaque_render_method` (A12: features que o G-buffer não guarda forçam
    /// `Forward` no `Auto`; os modelos com luz própria são sempre `Forward`).
    pub fn opaque_render_method(&self) -> OpaqueRendererMethod {
        let f = self.features;
        if self.model.custom_light() {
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

    /// Spec dos templates (o hook `vertex()` é detectado no módulo do usuário pelo plugin).
    pub fn template_spec(&self) -> SurfaceTemplateSpec {
        let mut spec = SurfaceTemplateSpec::new(self.name, self.shader);
        spec.model = self.model;
        spec
    }
}

/// Recurso de um binding do grupo do material, para o módulo gerado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MaterialBindingKind {
    /// `var<uniform> <nome>: <tipo>`.
    Uniform,
    /// `var <nome>: texture_<dim><f32>` (`dim`: `2d`, `cube`, `3d`, `2d_array`).
    Texture {
        /// Dimensão WGSL.
        dim: &'static str,
    },
    /// `var <nome>: sampler`.
    Sampler,
    /// `var<storage, read> <nome>: array<tipo>`.
    StorageRead,
    /// `var <nome>: texture_storage_<dim><formato, read>` (`#[storage_texture(read, ..)]`).
    StorageTexture {
        /// Formato WGSL (`rgba8unorm`, ...).
        format: &'static str,
        /// Dimensão WGSL (`2d`, `3d`).
        dim: &'static str,
    },
}

/// Um binding do grupo do material declarado no módulo gerado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialBinding {
    /// Nome da `var`.
    pub name: String,
    /// `@binding(N)`.
    pub binding: u32,
    /// Recurso.
    pub kind: MaterialBindingKind,
    /// Tipo WGSL (uniform/storage).
    pub wgsl_type: String,
    /// Structs de que o tipo depende (`module: None` → declarados no módulo gerado).
    pub structs: Vec<StructDef>,
}

impl MaterialBinding {
    /// Uniform de tipo `T`.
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

    /// Textura (`dim`) + o sampler em `binding + 1`.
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

    /// Storage texture só leitura (`format` WGSL, `dim` `2d`/`3d`).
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

    /// Storage só leitura de `T`.
    pub fn storage<T: prism_gpu::GpuType>(name: &str, binding: u32) -> Self {
        let mut b = Self::uniform::<T>(name, binding);
        b.kind = MaterialBindingKind::StorageRead;
        b
    }

    /// Declaração WESL.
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

/// Fonte de `prism_generated::<name>`: imports dos `GpuType` de outros módulos, structs
/// inline e as `var`s.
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
        "// GERADO pelo Prism a partir de `#[derive(SurfaceMaterial)]` (material `{name}`). \
         Não edite.\n"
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
    // `#[instance]`: acessor pelo `MeshTag` (`SurfaceInput.tag`/`VertexInput.tag`).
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

/// Um surface material: implementado por `#[derive(SurfaceMaterial)]` junto com
/// `bevy::pbr::Material` e `AsBindGroup` (ver o [módulo](self)). Registre com
/// [`add_surface_material`](crate::plugin::SurfaceMaterialAppExt::add_surface_material).
pub trait SurfaceMaterial: Asset + Clone + crate::fields::MatFields {
    /// Nome (`prism_generated::<nome>`).
    const NAME: &'static str;
    /// Configuração por tipo.
    fn info() -> SurfaceMaterialInfo;
    /// Bindings do grupo do material declarados em `prism_generated::<nome>`.
    fn bindings() -> Vec<MaterialBinding>;
    /// `(módulo, fonte)` de `prism_generated::<nome>`.
    fn generated_module() -> (String, String) {
        (
            format!("prism_generated::{}", Self::NAME),
            generate_material_module(Self::NAME, &Self::bindings()),
        )
    }
    /// Blend desta instância (o do tipo, ou o campo `#[blend]`).
    fn blend(&self) -> Blend {
        Self::info().blend
    }
    /// Nomes dos `MaterialGlobals` de `#[material(globals(..))]`, na ordem dos bindings 110..
    /// (usados na validação do módulo do usuário, [`crate::codegen::validate`]).
    fn globals() -> Vec<&'static str> {
        Vec::new()
    }
    /// Publica os `GpuType`/globals usados (chamado por `add_surface_material`).
    fn register_types(_app: &mut App) {}
    /// Recursos de compute que esta instância lê (`#[storage(read)]` e `#[texture]` sobre
    /// `GpuTexture`): o consumidor dela no grafo ([`crate::consumer`]).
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
        // Luz própria: sempre forward.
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
