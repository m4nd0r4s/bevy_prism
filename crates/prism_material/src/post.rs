//! `PostProcessMaterial`: pós-processamento por câmera com o `bevy_prism::scene` (Fase 5 §3.2,
//! prism-0cz.4).
//!
//! ```ignore
//! #[derive(PostProcessMaterial, Component, Clone)]
//! #[post(shader = "post/outline.wesl", stage = BeforeTonemap, reads(depth, normal))]
//! struct Outline {
//!     #[param] color: LinearRgba,
//!     #[param(range = 0.5..=4.0)] thickness: f32,
//!     #[texture] paper: Option<Handle<Image>>,   // None → @if(HAS_PAPER) = false
//!     #[variant] use_normals: bool,
//!     #[weight] strength: f32,                    // opcional: peso próprio (padrão 1)
//!     #[order] order: i32,                        // opcional: ordem no estágio (padrão 0)
//! }
//! app.add_post_process_material::<Outline>();
//! commands.spawn((Camera3d::default(), DepthPrepass, NormalPrepass, Msaa::Off, Outline { .. }));
//! ```
//!
//! ```wesl
//! // assets/post/outline.wesl
//! import bevy_prism::post::PostInput;
//! import bevy_prism::scene;
//! import prism_generated::outline;
//!
//! fn post(in: PostInput) -> vec4<f32> { .. }   // in.uv, in.frag_coord, in.color, in.size, in.time
//! ```
//!
//! - **Componente da câmera**, não asset (os parâmetros mudam por câmera); `Handle<Image>` é
//!   permitido.
//! - **`#[post(..)]`:** `shader` (obrigatório), `name` (`prism_generated::<nome>`; padrão: o tipo
//!   em `snake_case`), `stage = Early | BeforeTonemap | AfterTonemap` ([`PostStage`]), `core =
//!   "3d" | "2d" | "both"` ([`PostCore`]), `reads(depth, normal, motion)` ([`PostReads`]: as
//!   texturas do prepass e os defs `PRISM_POST_DEPTH`/`_NORMAL`/`_MOTION`), `order = N`.
//! - **Campos:** `#[param]` (no uniform `prism_generated::<nome>::params`, como no
//!   `SurfaceMaterial`), `#[texture]` (`Handle<Image>` ou `Option<..>`, com `HAS_<CAMPO>`),
//!   `#[variant]` (def por valor, um pipeline por combinação), `#[weight]` (`f32`: peso próprio) e
//!   `#[order]` (`i32`: ordem entre os efeitos do mesmo estágio na câmera; empate pelo nome).
//! - **Peso:** o template devolve `mix(in.color, post(in), peso)`, com peso = `#[weight]` ×
//!   [`PostWeight`] da câmera; 0 = o efeito nem desenha.
//! - **Câmera sem o prepass de `reads(..)`, ou com MSAA e `reads(..)`:** o efeito é pulado com um
//!   aviso por câmera (o frame segue normal). `reads(depth)` lê a depth **do prepass**.
//! - Fora da v0.5 (decisão P5): inspector e `.mat.ron`.
//!
//! O executor (pipelines, bind groups, ordem no schedule) mora no `prism_bevy_compat::post`.

use bevy::asset::uuid::Uuid;
use bevy::prelude::*;
use prism_bevy_compat::post::{POST_TEMPLATE, PostEffectPlugin};
use prism_shader::GeneratedModulesAppExt;

pub use prism_bevy_compat::post::{
    POST_MATERIAL_GROUP, POST_MODULE, POST_WESL, PostCore, PostDescriptor, PostEffect,
    PostPipelineCount, PostReads, PostStage, PostWeight, post_label,
};

/// O derive (mesmo nome do trait).
pub use prism_macros::PostProcessMaterial;

use crate::PrismMaterialPlugin;
use crate::codegen::{CodegenError, SurfaceUserModules, user_module_path};
use crate::material::{MaterialBinding, generate_material_module};
use crate::plugin::user_module_ready;

/// Configuração de um tipo de pós (gerada pelo derive).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PostProcessMaterialInfo {
    /// Nome (`prism_generated::<nome>`, `prism_gen/<nome>_post.wesl`, `prism_post_<nome>`).
    pub name: &'static str,
    /// Caminho de asset do módulo do usuário (com `fn post(in: PostInput) -> vec4<f32>`).
    pub shader: &'static str,
    /// Estágio.
    pub stage: PostStage,
    /// Schedules de câmera.
    pub core: PostCore,
    /// Texturas do prepass lidas.
    pub reads: PostReads,
}

impl PostProcessMaterialInfo {
    /// `BeforeTonemap`, `Core3d`, sem `reads`.
    pub fn new(name: &'static str, shader: &'static str) -> Self {
        Self {
            name,
            shader,
            stage: PostStage::default(),
            core: PostCore::default(),
            reads: PostReads::NONE,
        }
    }

    /// O [`PostDescriptor`] do executor (com o handle do fragment gerado).
    pub fn descriptor(&self) -> PostDescriptor {
        PostDescriptor {
            name: self.name,
            stage: self.stage,
            core: self.core,
            reads: self.reads,
            fragment: post_shader_handle(self.name),
        }
    }

    /// A spec do template.
    pub fn template_spec(&self) -> PostTemplateSpec {
        PostTemplateSpec::new(self.name, self.shader)
    }
}

/// Um pós-processamento do Prism: implementado por `#[derive(PostProcessMaterial)]` (junto com o
/// [`PostEffect`] da compat). Registre com
/// [`add_post_process_material`](PostProcessMaterialAppExt::add_post_process_material).
pub trait PostProcessMaterial: PostEffect {
    /// Nome (`prism_generated::<nome>`).
    const NAME: &'static str;
    /// Configuração do tipo.
    fn info() -> PostProcessMaterialInfo;
    /// Bindings do `@group(1)` declarados em `prism_generated::<nome>`.
    fn bindings() -> Vec<MaterialBinding>;
    /// `(módulo, fonte)` de `prism_generated::<nome>`.
    fn generated_module() -> (String, String) {
        (
            format!("prism_generated::{}", Self::NAME),
            generate_material_module(Self::NAME, &Self::bindings()),
        )
    }
    /// Publica os `GpuType` usados (chamado no registro).
    fn register_types(_app: &mut App) {}
}

/// O que um pós precisa para gerar o fragment.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PostTemplateSpec {
    /// Nome.
    pub name: String,
    /// Caminho de asset do módulo do usuário (`post/outline.wesl`).
    pub user_asset: String,
    /// Caminho WESL do módulo do usuário (`package::post::outline`).
    pub user_module: String,
    /// Caminho WESL do módulo gerado (`prism_generated::outline`; exporta
    /// `params.post_weight: f32`).
    pub gen_module: String,
}

impl PostTemplateSpec {
    /// Spec com `gen_module = prism_generated::<name>`.
    pub fn new(name: &str, user_asset: &str) -> Self {
        Self {
            name: name.to_string(),
            user_asset: user_asset.to_string(),
            user_module: user_module_path(user_asset),
            gen_module: format!("prism_generated::{name}"),
        }
    }
}

/// Preenche o template do pós (`post.wesl.in`).
///
/// ```
/// use prism_material::post::{PostTemplateSpec, fill_post_template};
///
/// let src = fill_post_template(&PostTemplateSpec::new("outline", "post/outline.wesl")).unwrap();
/// assert!(src.contains("package::post::outline::post(in)"));
/// assert!(src.contains("prism_generated::outline::params.post_weight"));
/// ```
pub fn fill_post_template(spec: &PostTemplateSpec) -> Result<String, CodegenError> {
    for (what, path) in [
        ("módulo do usuário", &spec.user_module),
        ("módulo gerado", &spec.gen_module),
    ] {
        let ok = path.split("::").count() >= 2
            && path.split("::").all(|p| {
                !p.is_empty()
                    && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    && !p.starts_with(|c: char| c.is_ascii_digit())
            });
        if !ok {
            return Err(CodegenError(format!("{what} inválido: `{path}`")));
        }
    }
    let out = POST_TEMPLATE
        .replace("{{MATERIAL_NAME}}", &spec.name)
        .replace("{{USER_MODULE}}", &spec.user_module)
        .replace("{{GEN_MODULE}}", &spec.gen_module);
    if let Some(p) = out.find("{{") {
        let end = out[p..].find("}}").map_or(out.len(), |e| p + e + 2);
        return Err(CodegenError(format!(
            "marcador não preenchido: `{}`",
            &out[p..end]
        )));
    }
    Ok(out)
}

/// Caminho de asset do fragment gerado de `name`.
pub fn post_asset_path(name: &str) -> String {
    format!("prism_gen/{name}_post.wesl")
}

/// Handle estável (UUID derivado do nome) do fragment gerado de `name`.
pub fn post_shader_handle(name: &str) -> Handle<Shader> {
    fn fnv(seed: u64, bytes: &[u8]) -> u64 {
        let mut h = seed;
        for b in bytes {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h
    }
    let key = format!("prism_gen/{name}/post");
    let hi = fnv(0xcbf2_9ce4_8422_2325, key.as_bytes());
    let lo = fnv(0x5052_4953_4d5f_504f, key.as_bytes());
    Handle::Uuid(
        Uuid::from_u128(((hi as u128) << 64) | lo as u128),
        std::marker::PhantomData,
    )
}

/// Insere o fragment gerado de `spec` no handle estável.
pub fn insert_post_template(
    shaders: &mut Assets<Shader>,
    spec: &PostTemplateSpec,
) -> Result<Handle<Shader>, CodegenError> {
    let src = fill_post_template(spec)?;
    let handle = post_shader_handle(&spec.name);
    shaders
        .insert(
            handle.id(),
            Shader::from_wesl(src, post_asset_path(&spec.name)),
        )
        .map_err(|e| CodegenError(format!("inserir o pós `{}`: {e}", spec.name)))?;
    Ok(handle)
}

/// Pós cujo fragment espera o módulo do usuário carregar (como os templates dos surface
/// materials, prism-0cz.31: sem "unresolved import" no arranque).
#[derive(Resource, Default, Debug)]
pub struct PendingPostTemplates(pub Vec<(PostTemplateSpec, Handle<Shader>)>);

/// Insere os fragments pendentes cujo módulo do usuário já carregou.
pub(crate) fn flush_pending_post_templates(world: &mut World) {
    let Some(pending) = world.get_resource::<PendingPostTemplates>() else {
        return;
    };
    if pending.0.is_empty() {
        return;
    }
    let entries = pending.0.clone();
    let mut done = Vec::new();
    for (spec, user) in entries {
        if !user_module_ready(world, &user) {
            continue;
        }
        if let Err(e) = insert_post_template(&mut world.resource_mut::<Assets<Shader>>(), &spec) {
            error!("{e}");
        }
        done.push(spec.name);
    }
    world
        .resource_mut::<PendingPostTemplates>()
        .0
        .retain(|(s, _)| !done.contains(&s.name));
}

/// Extensão do [`App`] para registrar um pós-processamento.
pub trait PostProcessMaterialAppExt {
    /// Registra `T` (implementado por `#[derive(PostProcessMaterial)]`): o
    /// [`PrismMaterialPlugin`] (se faltar), os `GpuType` usados, o módulo
    /// `prism_generated::<nome>`, o fragment gerado (quando o módulo do usuário carregar) e o
    /// executor da compat. Chame depois dos `DefaultPlugins`.
    fn add_post_process_material<T: PostProcessMaterial>(&mut self) -> &mut Self;

    /// Só o fragment gerado de `spec` e o módulo do usuário (sem o executor nem o módulo
    /// gerado): para efeitos escritos à mão (testes), que registram o próprio
    /// `prism_generated::<nome>` e o `PostEffectPlugin`. Insere na hora.
    fn add_post_templates(&mut self, spec: &PostTemplateSpec) -> &mut Self;
}

impl PostProcessMaterialAppExt for App {
    fn add_post_process_material<T: PostProcessMaterial>(&mut self) -> &mut Self {
        if !self.is_plugin_added::<PrismMaterialPlugin>() {
            self.add_plugins(PrismMaterialPlugin);
        }
        if self.is_plugin_added::<PostEffectPlugin<T>>() {
            return self;
        }
        self.add_plugins(PostEffectPlugin::<T>::default());
        T::register_types(self);
        if !self.world().contains_resource::<Assets<Shader>>() {
            return self;
        }
        let (module, source) = T::generated_module();
        self.register_wesl_module(&module, source);
        let spec = T::info().template_spec();
        // Falha cedo (caminho inválido), mesmo com a inserção adiada.
        fill_post_template(&spec).unwrap_or_else(|e| panic!("{e}"));
        let world = self.world_mut();
        let user = world
            .resource::<AssetServer>()
            .load::<Shader>(spec.user_asset.clone());
        world
            .get_resource_or_init::<SurfaceUserModules>()
            .0
            .push(user.clone());
        world
            .get_resource_or_init::<PendingPostTemplates>()
            .0
            .push((spec, user));
        flush_pending_post_templates(world);
        self
    }

    fn add_post_templates(&mut self, spec: &PostTemplateSpec) -> &mut Self {
        let world = self.world_mut();
        insert_post_template(&mut world.resource_mut::<Assets<Shader>>(), spec)
            .unwrap_or_else(|e| panic!("{e}"));
        let user = world
            .resource::<AssetServer>()
            .load::<Shader>(spec.user_asset.clone());
        world
            .get_resource_or_init::<SurfaceUserModules>()
            .0
            .push(user);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn post_template_fills_every_marker() {
        let spec = PostTemplateSpec::new("vignette_user", "post/vignette.wesl");
        let src = fill_post_template(&spec).unwrap();
        assert!(src.contains("package::post::vignette::post(in)"));
        assert!(!src.contains("{{"));
        let bad = PostTemplateSpec {
            user_module: "package::post::a-b".into(),
            ..spec
        };
        assert!(fill_post_template(&bad).is_err());
        assert_ne!(
            post_shader_handle("a").id(),
            post_shader_handle("b").id(),
            "handles por nome"
        );
    }

    #[test]
    fn reads_defs() {
        let defs = PostReads {
            depth: true,
            normal: false,
            motion: true,
        }
        .shader_defs();
        let names: Vec<String> = defs
            .iter()
            .map(|d| match d {
                bevy::shader::ShaderDefVal::Bool(n, _)
                | bevy::shader::ShaderDefVal::Int(n, _)
                | bevy::shader::ShaderDefVal::UInt(n, _) => n.to_string(),
            })
            .collect();
        assert_eq!(
            names,
            [
                "PRISM_POST",
                "MATERIAL_BIND_GROUP",
                "PRISM_POST_DEPTH",
                "PRISM_POST_MOTION"
            ]
        );
    }
}
