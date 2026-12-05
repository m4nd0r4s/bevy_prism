//! Per-pass template filling (`docs/phase-3-design.md` §3.1).
//!
//! The templates live in `prism_bevy_compat` (`src/wesl/templates/*.wesl.in`, the only files
//! with `import bevy_pbr`); here they become three shaders per material:
//!
//! | Pass | Asset path | Use in `Material` |
//! |---|---|---|
//! | vertex | `prism_gen/<name>_vertex.wesl` | `vertex_shader`, `prepass_vertex_shader`, `deferred_vertex_shader` |
//! | fragment | `prism_gen/<name>_fragment.wesl` | `fragment_shader`, `deferred_fragment_shader` |
//! | prepass | `prism_gen/<name>_prepass.wesl` | `prepass_fragment_shader` |
//!
//! The "asset" path (absolute origin, module `package::prism_gen::<name>_<pass>`) is what lets
//! the template reference the user module, which is also an asset (`package::materials::rock`;
//! spike C, Q5). The handles are stable UUIDs derived from the name ([`template_handle`]), so
//! that `Material::vertex_shader()` (which has no `&self`) can return them.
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

/// A template's pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TemplatePass {
    /// Single vertex shader (main pass, prepass, deferred and shadows).
    Vertex,
    /// Fragment for the main pass and the G-buffer.
    Fragment,
    /// Fragment for the prepass and shadows.
    Prepass,
    /// Vertex for the instanced path (`GpuInstances` + material; main pass only, with
    /// `PRISM_GPU_INSTANCES`): the same template, with the draw instance in the contract.
    InstancedVertex,
    /// Fragment for the instanced path.
    InstancedFragment,
    /// Fragment for the prepass and shadows of the instanced path (v0.3.2).
    InstancedPrepass,
}

impl TemplatePass {
    /// The six generated shaders.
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

    /// Is this a shader of the instanced path?
    pub fn instanced(self) -> bool {
        matches!(
            self,
            Self::InstancedVertex | Self::InstancedFragment | Self::InstancedPrepass
        )
    }
}

/// What a material needs to generate its templates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SurfaceTemplateSpec {
    /// Material name (`snake_case`): `prism_generated::<name>` and `prism_gen/<name>_*.wesl`.
    pub name: String,
    /// Asset path of the user module (`materials/rock.wesl`).
    pub user_asset: String,
    /// WESL path of the user module (`package::materials::rock`).
    pub user_module: String,
    /// WESL path of the generated module (`prism_generated::rock`); must export
    /// `params.flags: u32` and `params.alpha_cutoff: f32`.
    pub gen_module: String,
    /// The user module has `fn vertex(in: VertexInput) -> VertexOut`.
    pub vertex_hook: bool,
    /// Fields of the user module's `struct Varyings` (empty: no varyings). Requires
    /// `vertex_hook` (see [`varyings`]).
    pub varyings: Vec<Varying>,
    /// Generates the instanced-path variant (`GpuInstances`): `mesh[0]`, the draw instance in
    /// `VertexInput`/`SurfaceInput.instance_index` and the custom IO always on (the instance
    /// crosses to the fragment in a `flat` varying at location 8). [`generate`] turns this on
    /// by itself for the instanced passes.
    pub gpu_instances: bool,
    /// Shading model: with custom lighting ([`ShadingModel::custom_light`]) the fragment
    /// replaces `apply_pbr_lighting` with the `light@1` loop (`custom_lighting`, Phase 5 §2.3).
    pub model: ShadingModel,
    /// The user module has `fn ambient(a: AmbientInput, s: Surface) -> vec3<f32>` (only applies
    /// with `model = Custom`; without it, `bevy_prism::light_std::standard_ambient`).
    pub ambient_hook: bool,
}

impl SurfaceTemplateSpec {
    /// Spec with `gen_module = prism_generated::<name>` and no vertex hook.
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

    /// Applies the result of reflecting the user module ([`reflect_user_module`]).
    pub fn with_hooks(mut self, hooks: &UserHooks) -> Self {
        self.vertex_hook = hooks.vertex_hook;
        self.varyings = hooks.varyings.clone();
        self.ambient_hook = hooks.ambient_hook;
        self
    }

    /// This spec's current hooks.
    pub fn hooks(&self) -> UserHooks {
        UserHooks {
            vertex_hook: self.vertex_hook,
            varyings: self.varyings.clone(),
            ambient_hook: self.ambient_hook,
        }
    }

    /// With model `model`.
    pub fn with_model(mut self, model: ShadingModel) -> Self {
        self.model = model;
        self
    }

    /// `(light, ambient)`: full WESL paths of the functions called by the light loop, or
    /// `None` without custom lighting.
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

    /// Turns the user's `vertex()` hook on or off.
    pub fn with_vertex_hook(mut self, on: bool) -> Self {
        self.vertex_hook = on;
        self
    }
}

/// `materials/rock.wesl` → `package::materials::rock` (the WESL path of a shader loaded by the
/// `AssetServer`, like Bevy's `wesl_module_path`).
pub fn user_module_path(asset_path: &str) -> String {
    // A shader that ships inside a crate (`embedded://prism_particles/std_particle.wesl`) is the
    // module `prism_particles::std_particle`, the same mapping as the generated modules.
    if let Some(rest) = asset_path.strip_prefix("embedded://") {
        let p = rest
            .strip_suffix(".wesl")
            .or_else(|| rest.strip_suffix(".wgsl"))
            .or_else(|| rest.strip_suffix(".pgraph"))
            .unwrap_or(rest);
        return p
            .split('/')
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("::");
    }
    let p = asset_path.trim_start_matches('/');
    let p = p
        .strip_suffix(".wesl")
        .or_else(|| p.strip_suffix(".wgsl"))
        // A shader graph (`.pgraph`) is a shader source: Bevy's `Shader::from_wesl` drops any
        // extension from the import path (spike G0, docs/spikes/shader-graph.md).
        .or_else(|| p.strip_suffix(".pgraph"))
        .unwrap_or(p);
    let parts: Vec<&str> = p.split('/').filter(|s| !s.is_empty()).collect();
    format!("package::{}", parts.join("::"))
}

/// Asset path of the generated shader of `name` for `pass`.
pub fn template_asset_path(name: &str, pass: TemplatePass) -> String {
    format!("prism_gen/{name}_{}.wesl", pass.suffix())
}

/// Stable handle (UUID derived from `name` + `pass`) of the generated shader.
pub fn template_handle(name: &str, pass: TemplatePass) -> Handle<Shader> {
    // FNV-1a 64-bit, two seeds → 128 bits; fixed Prism prefix.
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

/// Template filling error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodegenError(pub String);

impl fmt::Display for CodegenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "surface material codegen: {}", self.0)
    }
}

impl std::error::Error for CodegenError {}

/// A material's generated sources.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GeneratedTemplates {
    /// `prism_gen/<name>_vertex.wesl`.
    pub vertex: String,
    /// `prism_gen/<name>_fragment.wesl`.
    pub fragment: String,
    /// `prism_gen/<name>_prepass.wesl`.
    pub prepass: String,
    /// `prism_gen/<name>_instanced_vertex.wesl` (`GpuInstances` path).
    pub instanced_vertex: String,
    /// `prism_gen/<name>_instanced_fragment.wesl`.
    pub instanced_fragment: String,
    /// `prism_gen/<name>_instanced_prepass.wesl`.
    pub instanced_prepass: String,
}

impl GeneratedTemplates {
    /// Source of `pass`.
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
        Err(CodegenError(format!("invalid {what}: `{path}`")))
    }
}

/// Resolves the `{{#NAME}}…{{/NAME}}` sections (kept if `on`) and `{{^NAME}}…{{/NAME}}`
/// (kept if `!on`).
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
            return Err(CodegenError(format!("section `{name}` without `{close}`")));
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

/// Text of the varyings and instanced-path markers (`{{PRISM_IO}}`, `{{VARYINGS_*}}`,
/// `{{INSTANCE_*}}`, `{{MESH_INDEX}}`, `{{USER_INSTANCE}}`, ..) for `spec`.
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
            "`Varyings` without the `vertex()` hook (nothing would write them)".into(),
        ));
    }
    if spec.varyings.len() > varyings::MAX_VARYINGS {
        return Err(CodegenError(format!(
            "more than {} varyings",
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

/// Location of the `flat` varying carrying the draw instance in the instanced path (free in
/// Bevy 0.20.1's forward `VertexOutput`, which uses 0–7; user varyings start at 10).
pub const INSTANCE_LOCATION: u32 = 8;

/// Fills a template with `spec`. Fails if any `{{…}}` marker is left over.
pub fn fill(template: &str, spec: &SurfaceTemplateSpec) -> Result<String, CodegenError> {
    check_ident_path("user module", &spec.user_module)?;
    check_ident_path("generated module", &spec.gen_module)?;
    let mut out = sections(template, "VERTEX_HOOK", spec.vertex_hook)?;
    // Custom lighting (light@1): the loop goes into the fragment; the function paths after.
    let light = spec.light_functions();
    out = sections(&out, "CUSTOM_LIGHT", light.is_some())?;
    if let Some((light_fn, ambient_fn)) = &light {
        check_ident_path("light function", light_fn)?;
        check_ident_path("ambient function", ambient_fn)?;
        out = out
            .replace("{{CUSTOM_LIGHTING}}", templates::LIGHT)
            .replace("{{LIGHT_FN}}", light_fn)
            .replace("{{AMBIENT_FN}}", ambient_fn);
    }
    // The IO goes in first: it has markers of its own.
    for (marker, text) in varyings_markers(spec)? {
        out = out.replace(marker, &text);
    }
    let out = out
        .replace("{{MATERIAL_NAME}}", &spec.name)
        .replace("{{USER_MODULE}}", &spec.user_module)
        .replace("{{GEN_MODULE}}", &spec.gen_module)
        .replace(
            "{{HAS_VERTEX_HOOK}}",
            if spec.vertex_hook { "yes" } else { "no" },
        );
    if let Some(p) = out.find("{{") {
        let end = out[p..].find("}}").map_or(out.len(), |e| p + e + 2);
        return Err(CodegenError(format!("unfilled marker: `{}`", &out[p..end])));
    }
    Ok(out)
}

/// Generates a material's sources (the instanced ones with `gpu_instances` on).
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

/// Handles of a material's generated shaders.
#[derive(Clone, Debug)]
pub struct SurfaceShaders {
    /// Vertex (all passes).
    pub vertex: Handle<Shader>,
    /// Fragment (forward and deferred).
    pub fragment: Handle<Shader>,
    /// Fragment for the prepass and shadows.
    pub prepass: Handle<Shader>,
    /// Vertex for the instanced path (`GpuInstances`).
    pub instanced_vertex: Handle<Shader>,
    /// Fragment for the instanced path.
    pub instanced_fragment: Handle<Shader>,
    /// Fragment for the prepass/shadows of the instanced path.
    pub instanced_prepass: Handle<Shader>,
}

impl SurfaceShaders {
    /// The stable handles of `name` ([`template_handle`]).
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

/// User modules loaded by the surface materials (kept alive; an in-memory shader does not
/// trigger loading of its asset dependencies).
#[derive(Resource, Default, Debug)]
pub struct SurfaceUserModules(pub Vec<Handle<Shader>>);

/// Inserts the generated sources of `spec` into `shaders` at the stable handles.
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
            .map_err(|e| CodegenError(format!("inserting {}: {e}", pass.suffix())))?;
    }
    Ok(SurfaceShaders::of(&spec.name))
}

/// [`App`] extension to register a surface material's generated shaders.
pub trait SurfaceTemplatesAppExt {
    /// Generates and inserts the three shaders of `spec` and loads the user module through the
    /// `AssetServer`. Requires the [`PrismMaterialPlugin`](crate::PrismMaterialPlugin) (modules
    /// `bevy_prism::surface`/`bevy_prism::compat`). Panics if generation fails.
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
            user_module_path("materials/rock.pgraph"),
            "package::materials::rock"
        );
        // A shader embedded in a crate is imported by its embedded path, like generated modules.
        assert_eq!(
            user_module_path("embedded://prism_particles/std_particle.wesl"),
            "prism_particles::std_particle"
        );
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
                assert!(!src.contains("{{"), "{pass:?} has a marker");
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
            assert!(!src.contains("{{"), "{pass:?} has a marker");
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
        // Varyings without a hook are an error.
        let mut bad = spec.clone();
        bad.vertex_hook = false;
        assert!(generate(&bad).is_err());
    }

    #[test]
    fn instanced_variant_reads_the_draw_instance() {
        let spec = SurfaceTemplateSpec::new("grass", "materials/grass.wesl").with_vertex_hook(true);
        let t = generate(&spec).unwrap();
        // Regular mesh: mesh[instance_index] and instance 0; no custom IO.
        assert!(
            t.vertex
                .contains("let ii = vertex_no_morph.instance_index;")
        );
        assert!(t.vertex.contains("let prism_instance = 0u;"));
        assert!(!t.vertex.contains("PrismVertexOutput"));
        // Instanced: mesh[0], the draw instance goes to the fragment at location 8.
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
        // The vertex and prepass do not change.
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
        // User ambient().
        let mut with_ambient = custom.clone();
        with_ambient.ambient_hook = true;
        let t = generate(&with_ambient).unwrap();
        assert!(
            t.fragment
                .contains("package::materials::toon_rock::ambient(a, s)")
        );
        // Built-in model.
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
        // `ambient_hook` only counts for Custom.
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
