//! Preenchimento dos templates por pass (`docs/phase-3-design.md` §3.1).
//!
//! Os templates vivem no `prism_bevy_compat` (`src/wesl/templates/*.wesl.in`, os únicos com
//! `import bevy_pbr`); aqui eles viram três shaders por material:
//!
//! | Pass | Caminho de asset | Uso no `Material` |
//! |---|---|---|
//! | vertex | `prism_gen/<nome>_vertex.wesl` | `vertex_shader`, `prepass_vertex_shader`, `deferred_vertex_shader` |
//! | fragment | `prism_gen/<nome>_fragment.wesl` | `fragment_shader`, `deferred_fragment_shader` |
//! | prepass | `prism_gen/<nome>_prepass.wesl` | `prepass_fragment_shader` |
//!
//! O caminho "de asset" (origem absoluta, módulo `package::prism_gen::<nome>_<pass>`) é o que
//! permite ao template referenciar o módulo do usuário, que também é um asset
//! (`package::materials::rock`; spike C, Q5). Os handles são UUIDs estáveis derivados do nome
//! ([`template_handle`]), para o `Material::vertex_shader()` (sem `&self`) poder devolvê-los.
//!
//! ```
//! use prism_material::codegen::{SurfaceTemplateSpec, generate};
//!
//! let spec = SurfaceTemplateSpec::new("rock", "materials/rock.wesl");
//! assert_eq!(spec.user_module, "package::materials::rock");
//! let t = generate(&spec).unwrap();
//! assert!(t.fragment.contains("package::materials::rock::surface("));
//! assert!(!t.vertex.contains("{{"));
//! ```

pub mod validate;
pub mod varyings;

use std::fmt;

use bevy::asset::uuid::Uuid;
use bevy::prelude::*;
use prism_bevy_compat::material::templates;

use crate::material::ShadingModel;

pub use varyings::{UserHooks, Varying, reflect_user_module};

/// Pass de um template.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TemplatePass {
    /// Vertex shader único (main pass, prepass, deferred e sombras).
    Vertex,
    /// Fragment do main pass e do G-buffer.
    Fragment,
    /// Fragment do prepass e das sombras.
    Prepass,
    /// Vertex do caminho instanciado (`GpuInstances` + material; só main pass, com
    /// `PRISM_GPU_INSTANCES`): o mesmo template, com a instância do desenho no contrato.
    InstancedVertex,
    /// Fragment do caminho instanciado.
    InstancedFragment,
    /// Fragment do prepass e das sombras do caminho instanciado (v0.3.2).
    InstancedPrepass,
}

impl TemplatePass {
    /// Os seis shaders gerados.
    pub const ALL: [Self; 6] = [
        Self::Vertex,
        Self::Fragment,
        Self::Prepass,
        Self::InstancedVertex,
        Self::InstancedFragment,
        Self::InstancedPrepass,
    ];

    fn suffix(self) -> &'static str {
        match self {
            Self::Vertex => "vertex",
            Self::Fragment => "fragment",
            Self::Prepass => "prepass",
            Self::InstancedVertex => "instanced_vertex",
            Self::InstancedFragment => "instanced_fragment",
            Self::InstancedPrepass => "instanced_prepass",
        }
    }

    fn template(self) -> &'static str {
        match self {
            Self::Vertex | Self::InstancedVertex => templates::VERTEX,
            Self::Fragment | Self::InstancedFragment => templates::FRAGMENT,
            Self::Prepass | Self::InstancedPrepass => templates::PREPASS,
        }
    }

    /// Shader do caminho instanciado?
    pub fn instanced(self) -> bool {
        matches!(
            self,
            Self::InstancedVertex | Self::InstancedFragment | Self::InstancedPrepass
        )
    }
}

/// O que um material precisa para gerar os templates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfaceTemplateSpec {
    /// Nome do material (`snake_case`): `prism_generated::<nome>` e `prism_gen/<nome>_*.wesl`.
    pub name: String,
    /// Caminho de asset do módulo do usuário (`materials/rock.wesl`).
    pub user_asset: String,
    /// Caminho WESL do módulo do usuário (`package::materials::rock`).
    pub user_module: String,
    /// Caminho WESL do módulo gerado (`prism_generated::rock`); tem de exportar
    /// `params.flags: u32` e `params.alpha_cutoff: f32`.
    pub gen_module: String,
    /// O módulo do usuário tem `fn vertex(in: VertexInput) -> VertexOut`.
    pub vertex_hook: bool,
    /// Campos de `struct Varyings` do módulo do usuário (vazio: sem varyings). Exige
    /// `vertex_hook` (ver [`varyings`]).
    pub varyings: Vec<Varying>,
    /// Gera a variante do caminho instanciado (`GpuInstances`): `mesh[0]`, a instância do
    /// desenho em `VertexInput`/`SurfaceInput.instance_index` e o IO próprio sempre ligado (ela
    /// atravessa para o fragment num varying `flat` na location 8). [`generate`] liga isto
    /// sozinho para os passes instanciados.
    pub gpu_instances: bool,
    /// Modelo de shading: com luz própria ([`ShadingModel::custom_light`]) o fragment troca o
    /// `apply_pbr_lighting` pelo loop do `light@1` (`custom_lighting`, Fase 5 §2.3).
    pub model: ShadingModel,
    /// O módulo do usuário tem `fn ambient(a: AmbientInput, s: Surface) -> vec3<f32>` (só vale
    /// com `model = Custom`; sem ela, `bevy_prism::light_std::standard_ambient`).
    pub ambient_hook: bool,
}

impl SurfaceTemplateSpec {
    /// Spec com `gen_module = prism_generated::<name>` e sem hook de vértice.
    pub fn new(name: &str, user_asset: &str) -> Self {
        Self {
            name: name.to_string(),
            user_asset: user_asset.to_string(),
            user_module: user_module_path(user_asset),
            gen_module: format!("prism_generated::{name}"),
            vertex_hook: false,
            varyings: Vec::new(),
            gpu_instances: false,
            model: ShadingModel::Lit,
            ambient_hook: false,
        }
    }

    /// Aplica o resultado da reflection do módulo do usuário ([`reflect_user_module`]).
    pub fn with_hooks(mut self, hooks: &UserHooks) -> Self {
        self.vertex_hook = hooks.vertex_hook;
        self.varyings = hooks.varyings.clone();
        self.ambient_hook = hooks.ambient_hook;
        self
    }

    /// Os hooks atuais deste spec.
    pub fn hooks(&self) -> UserHooks {
        UserHooks {
            vertex_hook: self.vertex_hook,
            varyings: self.varyings.clone(),
            ambient_hook: self.ambient_hook,
        }
    }

    /// Com o modelo `model`.
    pub fn with_model(mut self, model: ShadingModel) -> Self {
        self.model = model;
        self
    }

    /// `(light, ambient)`: caminhos WESL completos das funções chamadas pelo loop de luz, ou
    /// `None` sem luz própria.
    pub fn light_functions(&self) -> Option<(String, String)> {
        if !self.model.custom_light() {
            return None;
        }
        if let Some(m) = self.model.builtin_module() {
            return Some((format!("{m}::light"), format!("{m}::ambient")));
        }
        let ambient = if self.ambient_hook {
            format!("{}::ambient", self.user_module)
        } else {
            format!(
                "{}::standard_ambient",
                prism_bevy_compat::material::LIGHT_STD_MODULE
            )
        };
        Some((format!("{}::light", self.user_module), ambient))
    }

    /// Liga o hook `vertex()` do usuário.
    pub fn with_vertex_hook(mut self, on: bool) -> Self {
        self.vertex_hook = on;
        self
    }
}

/// `materials/rock.wesl` → `package::materials::rock` (o caminho WESL de um shader carregado
/// pelo `AssetServer`, como o `wesl_module_path` do Bevy).
pub fn user_module_path(asset_path: &str) -> String {
    let p = asset_path.trim_start_matches('/');
    let p = p
        .strip_suffix(".wesl")
        .or_else(|| p.strip_suffix(".wgsl"))
        .unwrap_or(p);
    let parts: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
    format!("package::{}", parts.join("::"))
}

/// Caminho de asset do shader gerado de `name` para `pass`.
pub fn template_asset_path(name: &str, pass: TemplatePass) -> String {
    format!("prism_gen/{name}_{}.wesl", pass.suffix())
}

/// Handle estável (UUID derivado de `name` + `pass`) do shader gerado.
pub fn template_handle(name: &str, pass: TemplatePass) -> Handle<Shader> {
    // FNV-1a 64 bits, duas sementes → 128 bits; prefixo fixo do Prism.
    fn fnv(seed: u64, bytes: &[u8]) -> u64 {
        let mut h = seed;
        for b in bytes {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h
    }
    let key = format!("prism_gen/{name}/{}", pass.suffix());
    let hi = fnv(0xcbf2_9ce4_8422_2325, key.as_bytes());
    let lo = fnv(0x5052_4953_4d5f_4d41, key.as_bytes());
    Handle::Uuid(
        Uuid::from_u128(((hi as u128) << 64) | lo as u128),
        std::marker::PhantomData,
    )
}

/// Erro de preenchimento de template.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodegenError(pub String);

impl fmt::Display for CodegenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "codegen de surface material: {}", self.0)
    }
}

impl std::error::Error for CodegenError {}

/// As fontes geradas de um material.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratedTemplates {
    /// `prism_gen/<nome>_vertex.wesl`.
    pub vertex: String,
    /// `prism_gen/<nome>_fragment.wesl`.
    pub fragment: String,
    /// `prism_gen/<nome>_prepass.wesl`.
    pub prepass: String,
    /// `prism_gen/<nome>_instanced_vertex.wesl` (caminho `GpuInstances`).
    pub instanced_vertex: String,
    /// `prism_gen/<nome>_instanced_fragment.wesl`.
    pub instanced_fragment: String,
    /// `prism_gen/<nome>_instanced_prepass.wesl`.
    pub instanced_prepass: String,
}

impl GeneratedTemplates {
    /// Fonte de `pass`.
    pub fn get(&self, pass: TemplatePass) -> &str {
        match pass {
            TemplatePass::Vertex => &self.vertex,
            TemplatePass::Fragment => &self.fragment,
            TemplatePass::Prepass => &self.prepass,
            TemplatePass::InstancedVertex => &self.instanced_vertex,
            TemplatePass::InstancedFragment => &self.instanced_fragment,
            TemplatePass::InstancedPrepass => &self.instanced_prepass,
        }
    }
}

pub(crate) fn check_ident_path(what: &str, path: &str) -> Result<(), CodegenError> {
    let ok = path.split("::").count() >= 2
        && path.split("::").all(|p| {
            !p.is_empty()
                && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                && !p.starts_with(|c: char| c.is_ascii_digit())
        });
    if ok {
        Ok(())
    } else {
        Err(CodegenError(format!("{what} inválido: `{path}`")))
    }
}

/// Resolve as seções `{{#NOME}}…{{/NOME}}` (mantidas se `on`) e `{{^NOME}}…{{/NOME}}`
/// (mantidas se `!on`).
pub(crate) fn sections(src: &str, name: &str, on: bool) -> Result<String, CodegenError> {
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    let open_pos = format!("{{{{#{name}}}}}");
    let open_neg = format!("{{{{^{name}}}}}");
    let close = format!("{{{{/{name}}}}}");
    loop {
        let next = [(rest.find(&open_pos), true), (rest.find(&open_neg), false)]
            .into_iter()
            .filter_map(|(p, pos)| p.map(|p| (p, pos)))
            .min_by_key(|(p, _)| *p);
        let Some((start, positive)) = next else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..start]);
        let body_start = start + open_pos.len();
        let Some(end) = rest[body_start..].find(&close) else {
            return Err(CodegenError(format!("seção `{name}` sem `{close}`")));
        };
        let body = &rest[body_start..body_start + end];
        if positive == on {
            out.push_str(body.strip_prefix('\n').unwrap_or(body));
        }
        rest = &rest[body_start + end + close.len()..];
        rest = rest.strip_prefix('\n').unwrap_or(rest);
    }
    Ok(out)
}

/// Texto dos marcadores de varyings e do caminho instanciado (`{{PRISM_IO}}`, `{{VARYINGS_*}}`,
/// `{{INSTANCE_*}}`, `{{MESH_INDEX}}`, `{{USER_INSTANCE}}`, ..) para `spec`.
fn varyings_markers(
    spec: &SurfaceTemplateSpec,
) -> Result<Vec<(&'static str, String)>, CodegenError> {
    let user = &spec.user_module;
    let instanced: [(&'static str, String); 5] = if spec.gpu_instances {
        [
            ("{{MESH_INDEX}}", "0u".into()),
            ("{{USER_INSTANCE}}", "vertex_no_morph.instance_index".into()),
            (
                "{{INSTANCE_PACK}}",
                "    out.prism_instance = prism_instance;".into(),
            ),
            (
                "{{INSTANCE_UNPACK}}",
                "    sin.instance_index = pin.prism_instance;".into(),
            ),
            (
                "{{INSTANCE_FIELD}}",
                format!(
                    "    @location({INSTANCE_LOCATION}) @interpolate(flat) prism_instance: u32,"
                ),
            ),
        ]
    } else {
        [
            ("{{MESH_INDEX}}", "vertex_no_morph.instance_index".into()),
            ("{{USER_INSTANCE}}", "0u".into()),
            ("{{INSTANCE_PACK}}", String::new()),
            ("{{INSTANCE_UNPACK}}", String::new()),
            ("{{INSTANCE_FIELD}}", String::new()),
        ]
    };
    if spec.varyings.is_empty() && !spec.gpu_instances {
        let mut out: Vec<(&'static str, String)> = [
            ("{{PRISM_IO}}", ""),
            ("{{VERTEX_OUTPUT}}", "VertexOutput"),
            ("{{FRAGMENT_INPUT}}", "in: VertexOutput"),
            ("{{VARYINGS_DECL}}", ""),
            ("{{VARYINGS_PTR}}", ""),
            ("{{VARYINGS_PREV_DECL}}", ""),
            ("{{VARYINGS_PREV_PTR}}", ""),
            ("{{VARYINGS_PACK}}", ""),
            ("{{VARYINGS_UNPACK}}", ""),
            ("{{VARYINGS_ARG}}", ""),
        ]
        .into_iter()
        .map(|(k, v)| (k, v.to_string()))
        .collect();
        out.extend(instanced);
        return Ok(out);
    }
    if !spec.varyings.is_empty() && !spec.vertex_hook {
        return Err(CodegenError(
            "`Varyings` sem o hook `vertex()` (ninguém os escreveria)".into(),
        ));
    }
    if spec.varyings.len() > varyings::MAX_VARYINGS {
        return Err(CodegenError(format!(
            "mais de {} varyings",
            varyings::MAX_VARYINGS
        )));
    }
    let has_varyings = !spec.varyings.is_empty();
    let mut fields = String::new();
    let mut pack = String::new();
    let mut unpack = "    let in = prism_to_vertex_output(pin);\n".to_string();
    if has_varyings {
        unpack.push_str(&format!("    var vary: {user}::Varyings;\n"));
    }
    for (i, v) in spec.varyings.iter().enumerate() {
        check_ident_path("varying", &format!("v::{}", v.name))?;
        let loc = varyings::FIRST_VARYING_LOCATION + i as u32;
        let flat = if v.flat { " @interpolate(flat)" } else { "" };
        fields.push_str(&format!(
            "    @location({loc}){flat} v_{}: {},\n",
            v.name, v.ty
        ));
        pack.push_str(&format!("    out.v_{0} = vary.{0};\n", v.name));
        unpack.push_str(&format!("    vary.{0} = pin.v_{0};\n", v.name));
    }
    let io = templates::IO.replace("{{VARYINGS_FIELDS}}", fields.trim_end_matches('\n'));
    let when = |s: String| if has_varyings { s } else { String::new() };
    let mut out = vec![
        ("{{PRISM_IO}}", io),
        ("{{VERTEX_OUTPUT}}", "PrismVertexOutput".into()),
        ("{{FRAGMENT_INPUT}}", "pin: PrismVertexOutput".into()),
        (
            "{{VARYINGS_DECL}}",
            when(format!("    var vary: {user}::Varyings;")),
        ),
        ("{{VARYINGS_PTR}}", when(", &vary".into())),
        (
            "{{VARYINGS_PREV_DECL}}",
            when(format!("    var vary_prev: {user}::Varyings;")),
        ),
        ("{{VARYINGS_PREV_PTR}}", when(", &vary_prev".into())),
        ("{{VARYINGS_PACK}}", pack.trim_end_matches('\n').to_string()),
        (
            "{{VARYINGS_UNPACK}}",
            unpack.trim_end_matches('\n').to_string(),
        ),
        ("{{VARYINGS_ARG}}", when(", vary".into())),
    ];
    out.extend(instanced);
    Ok(out)
}

/// Location do varying `flat` com a instância do desenho no caminho instanciado (livre no
/// `VertexOutput` do forward do Bevy 0.20.1, que usa 0–7; os varyings do usuário começam na 10).
pub const INSTANCE_LOCATION: u32 = 8;

/// Preenche um template com `spec`. Falha se sobrar algum marcador `{{…}}`.
pub fn fill(template: &str, spec: &SurfaceTemplateSpec) -> Result<String, CodegenError> {
    check_ident_path("módulo do usuário", &spec.user_module)?;
    check_ident_path("módulo gerado", &spec.gen_module)?;
    let mut out = sections(template, "VERTEX_HOOK", spec.vertex_hook)?;
    // Luz própria (light@1): o loop entra no fragment; os caminhos das funções depois.
    let light = spec.light_functions();
    out = sections(&out, "CUSTOM_LIGHT", light.is_some())?;
    if let Some((light_fn, ambient_fn)) = &light {
        check_ident_path("função light", light_fn)?;
        check_ident_path("função ambient", ambient_fn)?;
        out = out
            .replace("{{CUSTOM_LIGHTING}}", templates::LIGHT)
            .replace("{{LIGHT_FN}}", light_fn)
            .replace("{{AMBIENT_FN}}", ambient_fn);
    }
    // O IO entra primeiro: ele mesmo tem marcadores.
    for (marker, text) in varyings_markers(spec)? {
        out = out.replace(marker, &text);
    }
    let out = out
        .replace("{{MATERIAL_NAME}}", &spec.name)
        .replace("{{USER_MODULE}}", &spec.user_module)
        .replace("{{GEN_MODULE}}", &spec.gen_module)
        .replace(
            "{{HAS_VERTEX_HOOK}}",
            if spec.vertex_hook { "sim" } else { "não" },
        );
    if let Some(p) = out.find("{{") {
        let end = out[p..].find("}}").map_or(out.len(), |e| p + e + 2);
        return Err(CodegenError(format!(
            "marcador não preenchido: `{}`",
            &out[p..end]
        )));
    }
    Ok(out)
}

/// Gera as fontes de um material (as instanciadas com `gpu_instances` ligado).
pub fn generate(spec: &SurfaceTemplateSpec) -> Result<GeneratedTemplates, CodegenError> {
    let mut plain = spec.clone();
    plain.gpu_instances = false;
    let mut inst = spec.clone();
    inst.gpu_instances = true;
    Ok(GeneratedTemplates {
        vertex: fill(TemplatePass::Vertex.template(), &plain)?,
        fragment: fill(TemplatePass::Fragment.template(), &plain)?,
        prepass: fill(TemplatePass::Prepass.template(), &plain)?,
        instanced_vertex: fill(TemplatePass::InstancedVertex.template(), &inst)?,
        instanced_fragment: fill(TemplatePass::InstancedFragment.template(), &inst)?,
        instanced_prepass: fill(TemplatePass::InstancedPrepass.template(), &inst)?,
    })
}

/// Handles dos shaders gerados de um material.
#[derive(Clone, Debug)]
pub struct SurfaceShaders {
    /// Vertex (todos os passes).
    pub vertex: Handle<Shader>,
    /// Fragment (forward e deferred).
    pub fragment: Handle<Shader>,
    /// Fragment do prepass e das sombras.
    pub prepass: Handle<Shader>,
    /// Vertex do caminho instanciado (`GpuInstances`).
    pub instanced_vertex: Handle<Shader>,
    /// Fragment do caminho instanciado.
    pub instanced_fragment: Handle<Shader>,
    /// Fragment do prepass/sombras do caminho instanciado.
    pub instanced_prepass: Handle<Shader>,
}

impl SurfaceShaders {
    /// Os handles estáveis de `name` ([`template_handle`]).
    pub fn of(name: &str) -> Self {
        Self {
            vertex: template_handle(name, TemplatePass::Vertex),
            fragment: template_handle(name, TemplatePass::Fragment),
            prepass: template_handle(name, TemplatePass::Prepass),
            instanced_vertex: template_handle(name, TemplatePass::InstancedVertex),
            instanced_fragment: template_handle(name, TemplatePass::InstancedFragment),
            instanced_prepass: template_handle(name, TemplatePass::InstancedPrepass),
        }
    }
}

/// Módulos de usuário carregados pelos surface materials (mantidos vivos; um shader em
/// memória não dispara o load das dependências de asset).
#[derive(Resource, Default, Debug)]
pub struct SurfaceUserModules(pub Vec<Handle<Shader>>);

/// Insere em `shaders` as fontes geradas de `spec` nos handles estáveis.
pub fn insert_templates(
    shaders: &mut Assets<Shader>,
    spec: &SurfaceTemplateSpec,
) -> Result<SurfaceShaders, CodegenError> {
    let generated = generate(spec)?;
    for pass in TemplatePass::ALL {
        let handle = template_handle(&spec.name, pass);
        let shader = Shader::from_wesl(
            generated.get(pass).to_string(),
            template_asset_path(&spec.name, pass),
        );
        shaders
            .insert(handle.id(), shader)
            .map_err(|e| CodegenError(format!("inserir {}: {e}", pass.suffix())))?;
    }
    Ok(SurfaceShaders::of(&spec.name))
}

/// Extensão do [`App`] para registrar os shaders gerados de um surface material.
pub trait SurfaceTemplatesAppExt {
    /// Gera e insere os três shaders de `spec` e carrega o módulo do usuário pelo
    /// `AssetServer`. Exige o [`PrismMaterialPlugin`](crate::PrismMaterialPlugin) (módulos
    /// `bevy_prism::surface`/`bevy_prism::compat`). Entra em pânico se a geração falhar.
    fn add_surface_templates(&mut self, spec: &SurfaceTemplateSpec) -> &mut Self;
}

impl SurfaceTemplatesAppExt for App {
    fn add_surface_templates(&mut self, spec: &SurfaceTemplateSpec) -> &mut Self {
        let world = self.world_mut();
        {
            let mut shaders = world.resource_mut::<Assets<Shader>>();
            insert_templates(&mut shaders, spec).unwrap_or_else(|e| panic!("{e}"));
        }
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
    fn module_paths() {
        assert_eq!(
            user_module_path("materials/rock.wesl"),
            "package::materials::rock"
        );
        assert_eq!(user_module_path("/a/b/c.wgsl"), "package::a::b::c");
        assert_eq!(
            template_asset_path("rock", TemplatePass::Prepass),
            "prism_gen/rock_prepass.wesl"
        );
    }

    #[test]
    fn handles_are_stable_and_distinct() {
        let a = template_handle("rock", TemplatePass::Vertex);
        assert_eq!(a, template_handle("rock", TemplatePass::Vertex));
        assert_ne!(a, template_handle("rock", TemplatePass::Fragment));
        assert_ne!(a, template_handle("grass", TemplatePass::Vertex));
    }

    #[test]
    fn sections_follow_the_flag() {
        let src = "a\n{{#VERTEX_HOOK}}\nhook\n{{/VERTEX_HOOK}}\n{{^VERTEX_HOOK}}\nplain\n{{/VERTEX_HOOK}}\nb";
        assert_eq!(sections(src, "VERTEX_HOOK", true).unwrap(), "a\nhook\nb");
        assert_eq!(sections(src, "VERTEX_HOOK", false).unwrap(), "a\nplain\nb");
        assert!(sections("{{#VERTEX_HOOK}} x", "VERTEX_HOOK", true).is_err());
    }

    #[test]
    fn all_templates_fill_completely() {
        for hook in [false, true] {
            let spec =
                SurfaceTemplateSpec::new("rock", "materials/rock.wesl").with_vertex_hook(hook);
            let t = generate(&spec).unwrap();
            for pass in TemplatePass::ALL {
                let src = t.get(pass);
                assert!(!src.contains("{{"), "{pass:?} com marcador");
                assert!(
                    src.contains("prism_generated::rock")
                        || matches!(pass, TemplatePass::Vertex | TemplatePass::InstancedVertex)
                );
            }
            assert_eq!(t.vertex.contains("package::materials::rock::vertex("), hook);
        }
    }

    #[test]
    fn varyings_fill_io_and_calls() {
        let hooks = UserHooks {
            vertex_hook: true,
            varyings: vec![
                Varying {
                    name: "h".into(),
                    ty: "f32".into(),
                    flat: false,
                },
                Varying {
                    name: "id".into(),
                    ty: "u32".into(),
                    flat: true,
                },
            ],
            ambient_hook: false,
        };
        let spec = SurfaceTemplateSpec::new("grass", "materials/grass.wesl").with_hooks(&hooks);
        let t = generate(&spec).unwrap();
        for pass in TemplatePass::ALL {
            let src = t.get(pass);
            assert!(!src.contains("{{"), "{pass:?} com marcador");
            assert!(src.contains("@location(10) v_h: f32,"), "{pass:?}");
            assert!(src.contains("@location(11) @interpolate(flat) v_id: u32,"));
        }
        assert!(t.vertex.contains("-> PrismVertexOutput"));
        assert!(
            t.vertex
                .contains("package::materials::grass::vertex(vertex_input(vertex, prism_n,")
        );
        assert!(t.vertex.contains(", &vary);"));
        assert!(t.vertex.contains("out.v_id = vary.id;"));
        assert!(t.fragment.contains("fn fragment(pin: PrismVertexOutput,"));
        assert!(t.fragment.contains("vary.h = pin.v_h;"));
        assert!(t.prepass.contains("::surface(sin, vary);"));
        // Varyings sem hook é erro.
        let mut bad = spec.clone();
        bad.vertex_hook = false;
        assert!(generate(&bad).is_err());
    }

    #[test]
    fn instanced_variant_reads_the_draw_instance() {
        let spec = SurfaceTemplateSpec::new("grass", "materials/grass.wesl").with_vertex_hook(true);
        let t = generate(&spec).unwrap();
        // Mesh comum: mesh[instance_index] e instância 0; sem IO próprio.
        assert!(
            t.vertex
                .contains("let ii = vertex_no_morph.instance_index;")
        );
        assert!(t.vertex.contains("let prism_instance = 0u;"));
        assert!(!t.vertex.contains("PrismVertexOutput"));
        // Instanciado: mesh[0], a instância do desenho vai ao fragment na location 8.
        assert!(t.instanced_vertex.contains("let ii = 0u;"));
        assert!(
            t.instanced_vertex
                .contains("let prism_instance = vertex_no_morph.instance_index;")
        );
        assert!(
            t.instanced_vertex
                .contains("out.prism_instance = prism_instance;")
        );
        assert!(
            t.instanced_vertex
                .contains("@location(8) @interpolate(flat) prism_instance: u32,")
        );
        assert!(
            t.instanced_fragment
                .contains("sin.instance_index = pin.prism_instance;")
        );
        assert!(
            t.instanced_fragment
                .contains("let in = prism_to_vertex_output(pin);")
        );
        assert!(!t.instanced_fragment.contains("::Varyings"));
        assert_ne!(
            template_handle("grass", TemplatePass::InstancedVertex),
            template_handle("grass", TemplatePass::Vertex)
        );
    }

    #[test]
    fn custom_light_replaces_apply_pbr_lighting() {
        let lit = generate(&SurfaceTemplateSpec::new("rock", "materials/rock.wesl")).unwrap();
        assert!(
            lit.fragment
                .contains("out.color = apply_pbr_lighting(pbr_input);")
        );
        assert!(!lit.fragment.contains("custom_lighting"));
        assert!(!lit.fragment.contains("bevy_prism::light"));
        let custom = SurfaceTemplateSpec::new("toon_rock", "materials/toon_rock.wesl")
            .with_model(ShadingModel::Custom);
        let t = generate(&custom).unwrap();
        for src in [&t.fragment, &t.instanced_fragment] {
            assert!(src.contains("out.color = custom_lighting(pbr_input, s);"));
            assert!(!src.contains("out.color = apply_pbr_lighting"));
            assert!(src.contains("fn custom_lighting(p: pbr_types::PbrInput, s: Surface)"));
            assert!(src.contains("direct += package::materials::toon_rock::light(l, s);"));
            assert!(src.contains("bevy_prism::light_std::standard_ambient(a, s)"));
        }
        // O vertex e o prepass não mudam.
        assert_eq!(
            t.vertex,
            generate(&SurfaceTemplateSpec::new(
                "toon_rock",
                "materials/toon_rock.wesl"
            ))
            .unwrap()
            .vertex
        );
        assert!(!t.prepass.contains("custom_lighting"));
        // ambient() do usuário.
        let mut with_ambient = custom.clone();
        with_ambient.ambient_hook = true;
        let t = generate(&with_ambient).unwrap();
        assert!(
            t.fragment
                .contains("package::materials::toon_rock::ambient(a, s)")
        );
        // Modelo pronto.
        let toon =
            SurfaceTemplateSpec::new("hero", "materials/hero.wesl").with_model(ShadingModel::Toon);
        let t = generate(&toon).unwrap();
        assert!(
            t.fragment
                .contains("bevy_prism::shading::toon::light(l, s)")
        );
        assert!(
            t.fragment
                .contains("bevy_prism::shading::toon::ambient(a, s)")
        );
        // `ambient_hook` só conta no Custom.
        let mut toon2 = toon.clone();
        toon2.ambient_hook = true;
        assert_eq!(generate(&toon2).unwrap(), t);
    }

    #[test]
    fn rejects_bad_paths_and_leftover_markers() {
        let mut spec = SurfaceTemplateSpec::new("rock", "materials/rock.wesl");
        assert!(fill("{{NOPE}}", &spec).is_err());
        spec.user_module = "package::bad-name".into();
        assert!(fill("x", &spec).is_err());
    }
}
