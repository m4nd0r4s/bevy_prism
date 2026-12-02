//! `shader` reexports and a replica of Bevy's WESL composition (see `docs/phase-1-design.md`
//! §1 and §3).
//!
//! Bevy 0.20.1 doesn't expose the composed module it hands to wgpu (spike H). This module
//! reproduces `ShaderCache::get` (`bevy_shader-0.20.1/src/shader_cache.rs:209-330`) with the
//! **same** [`ShaderResolver`], the **same** `wesl::CompileOptions` and the same virtual
//! `constants` module, so the WGSL produced is byte-for-byte what Bevy compiles.
//!
//! Everything that depends on Bevy internals (module path, `shader_defs` closure, missing-module
//! detection) lives here and must be reviewed on every release.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};

use bevy::asset::{AssetId, Assets};
use bevy::platform::collections::HashMap;
use bevy::shader::{Shader, Source};

pub use bevy::render::render_resource::TextureFormat;
pub use bevy::shader::{
    ShaderCacheError, ShaderDefVal, ShaderImport, ShaderResolver, ValidateShader,
};
pub use naga;
pub use wesl;

use wesl::syntax::{ModulePath, PathOrigin};

/// The text of a WESL or WGSL shader (`None` for GLSL and SPIR-V).
pub fn source_text(shader: &Shader) -> Option<&str> {
    match &shader.source {
        Source::Wesl(s) | Source::Wgsl(s) => Some(s),
        _ => None,
    }
}

/// Replica of `bevy_shader::shader_cache::wesl_module_path` (which is `pub(crate)`).
///
/// Converts a [`Shader`]'s `import_path` into the WESL module path it can be imported by
/// (`ShaderImport::Custom("game::boids")` → `game::boids`;
/// `ShaderImport::AssetPath("/shaders/a")` → `package::shaders::a`).
pub fn wesl_module_path(import_path: &ShaderImport) -> Option<ModulePath> {
    match import_path {
        ShaderImport::Custom(name) => {
            let mut segments = name.split("::");
            let package = segments.next().filter(|s| !s.is_empty())?;
            let components = segments
                .map(|s| (!s.is_empty()).then(|| s.to_string()))
                .collect::<Option<Vec<_>>>()?;
            Some(ModulePath {
                origin: PathOrigin::Package(package.to_string()),
                components,
            })
        }
        ShaderImport::AssetPath(path) => {
            let components: Vec<String> = path
                .split('/')
                .filter(|c| !c.is_empty())
                .map(str::to_string)
                .collect();
            (!components.is_empty()).then_some(ModulePath {
                origin: PathOrigin::Absolute,
                components,
            })
        }
    }
}

/// If the wesl error is "module not found", returns the path of the missing module.
///
/// It is the same condition that makes Bevy return `ShaderCacheError::ShaderImportNotYetAvailable`
/// (and leave the pipeline pending forever if the module never shows up).
pub fn missing_module(error: &wesl::Error) -> Option<&ModulePath> {
    use wesl::error::{ImportError, ResolveError};
    match error {
        wesl::Error::ResolveError(ResolveError::ModuleNotFound(path, _))
        | wesl::Error::ImportError(ImportError::ResolveError(ResolveError::ModuleNotFound(
            path,
            _,
        ))) => Some(path),
        wesl::Error::Error(diagnostic) => missing_module(&diagnostic.error),
        _ => None,
    }
}

/// The `CompileOptions` Bevy uses (`shader_cache.rs:223-228`), with the feature flags derived
/// from the `shader_defs`.
fn bevy_compile_options() -> wesl::CompileOptions {
    wesl::CompileOptions {
        imports: true,
        condcomp: true,
        visibility: false,
        ..Default::default()
    }
}

/// Result of [`compose`]: the final WGSL and everything needed to map errors.
pub struct Composition {
    /// Module path of the root shader.
    pub main_path: ModulePath,
    /// Display name of the root shader (its `Shader::path`, e.g. `shaders/boids.wesl`).
    pub main_display: String,
    /// Composed WGSL, exactly what Bevy hands to wgpu.
    pub wgsl: String,
    /// Full wesl result (`None` for plain WGSL shaders, which aren't composed).
    pub result: Option<wesl::CompileResult>,
    /// Source of the virtual `constants` module used in the composition.
    pub constants_source: String,
}

/// Error from [`compose`].
pub enum ComposeError {
    /// The shader (or one of its imports) is not in `Assets<Shader>` yet.
    NotLoaded(AssetId<Shader>),
    /// The shader is not WGSL/WESL (e.g. SPIR-V).
    Unsupported(String),
    /// The root shader's import path is not a valid WESL module path.
    MalformedImportPath(String),
    /// WESL compositor error (syntax, missing import, etc.).
    Wesl {
        /// The original wesl error.
        error: Box<wesl::Error>,
        /// Display name of the root shader.
        main_display: String,
        /// Known sources by module path: `(display name, source)`.
        sources: HashMap<ModulePath, (String, String)>,
    },
}

/// Resolver that delegates to Bevy's [`ShaderResolver`] and adds display names (the
/// `Shader::path`) so wesl diagnostics and the sourcemap carry the file.
struct DisplayResolver<'a> {
    inner: ShaderResolver<'a>,
    paths: &'a HashMap<ModulePath, AssetId<Shader>>,
    shaders: &'a HashMap<AssetId<Shader>, Shader>,
}

impl wesl::Resolver for DisplayResolver<'_> {
    fn resolve_source<'b>(
        &'b self,
        path: &ModulePath,
    ) -> Result<Cow<'b, str>, wesl::error::ResolveError> {
        self.inner.resolve_source(path)
    }
    fn display_name(&self, path: &ModulePath) -> Option<String> {
        let path = self.inner.canonical_path(path);
        let id = self.paths.get(&path)?;
        self.shaders.get(id).map(|s| s.path.clone())
    }
    fn canonical_path(&self, path: &ModulePath) -> ModulePath {
        self.inner.canonical_path(path)
    }
}

/// Indices over `Assets<Shader>` equivalent to those of Bevy's `ShaderCache`.
struct Index {
    /// Bevy's `import_path_shaders`.
    by_import: HashMap<ShaderImport, AssetId<Shader>>,
    /// Bevy's `module_path_to_asset_id` (WESL shaders only).
    by_module: HashMap<ModulePath, AssetId<Shader>>,
}

impl Index {
    fn new(shaders: &Assets<Shader>) -> Self {
        let mut by_import = HashMap::default();
        let mut by_module = HashMap::default();
        for (id, shader) in shaders.iter() {
            by_import.insert(shader.import_path.clone(), id);
            if let Source::Wesl(_) = shader.source
                && let Some(mp) = wesl_module_path(&shader.import_path)
            {
                by_module.insert(mp, id);
            }
        }
        Self {
            by_import,
            by_module,
        }
    }
}

/// Copies the `root` shader and the transitive closure of its imports into `out`.
/// Returns the dependencies' `shader_defs` (Bevy's `closure_defs`, without `root` itself).
fn collect_closure(
    shaders: &Assets<Shader>,
    index: &Index,
    root: AssetId<Shader>,
    out: &mut HashMap<AssetId<Shader>, Shader>,
) -> Vec<ShaderDefVal> {
    let mut closure_defs = Vec::new();
    let mut visited = HashSet::new();
    let mut to_visit = vec![root];
    while let Some(dep_id) = to_visit.pop() {
        if !visited.insert(dep_id) {
            continue;
        }
        let Some(dep) = shaders.get(dep_id) else {
            continue;
        };
        if dep_id != root {
            closure_defs.extend(dep.shader_defs.iter().cloned());
        }
        for import in &dep.imports {
            if let Some(import_id) = index.by_import.get(import) {
                to_visit.push(*import_id);
            }
        }
        out.entry(dep_id).or_insert_with(|| dep.clone());
    }
    closure_defs
}

/// Composes `id` with the given `shader_defs` exactly like Bevy 0.20.1's `ShaderCache`.
///
/// Cost: an index over `Assets<Shader>` (without cloning sources) and a copy of only the
/// shaders reachable through the root shader's imports.
pub fn compose(
    shaders: &Assets<Shader>,
    id: AssetId<Shader>,
    shader_defs: &[ShaderDefVal],
) -> Result<Composition, ComposeError> {
    compose_inner(shaders, id, shader_defs).0
}

/// The import closure of `root` (including itself) composed with `shader_defs`, as Bevy's
/// `ShaderCache` sees it after compiling: the shaders a pipeline with `root` depends on (B2),
/// **including** modules referenced only by a qualified path in the body (the way Prism's
/// templates call the user's module), which Bevy's import scan doesn't see. Also returned when
/// composition fails (whatever was reached before the error). Used by the `prism_shader`
/// validation gate.
pub fn import_closure(
    shaders: &Assets<Shader>,
    root: AssetId<Shader>,
    shader_defs: &[ShaderDefVal],
) -> Vec<AssetId<Shader>> {
    compose_inner(shaders, root, shader_defs).1
}

fn compose_inner(
    shaders: &Assets<Shader>,
    id: AssetId<Shader>,
    shader_defs: &[ShaderDefVal],
) -> (Result<Composition, ComposeError>, Vec<AssetId<Shader>>) {
    let Some(shader) = shaders.get(id) else {
        return (Err(ComposeError::NotLoaded(id)), Vec::new());
    };
    let main_display = shader.path.clone();
    match &shader.source {
        Source::Wgsl(src) => {
            return (
                Ok(Composition {
                    main_path: ModulePath::new(PathOrigin::Absolute, vec![]),
                    main_display,
                    wgsl: src.to_string(),
                    result: None,
                    constants_source: String::new(),
                }),
                vec![id],
            );
        }
        Source::SpirV(_) => {
            return (
                Err(ComposeError::Unsupported(format!(
                    "shader `{main_display}` is SPIR-V; only WGSL/WESL are supported"
                ))),
                vec![id],
            );
        }
        Source::Wesl(_) => {}
    }
    let Some(main_path) = wesl_module_path(&shader.import_path) else {
        return (
            Err(ComposeError::MalformedImportPath(format!(
                "Wesl shader `{main_display}` has a malformed import path `{:?}`",
                shader.import_path
            ))),
            vec![id],
        );
    };

    let index = Index::new(shaders);
    let mut closure = HashMap::default();
    let closure_defs = collect_closure(shaders, &index, id, &mut closure);

    // `constants` source and flags, as in `shader_cache.rs:249-281`.
    let mut options = bevy_compile_options();
    let mut constants = BTreeMap::new();
    for def in closure_defs
        .iter()
        .chain(shader_defs.iter())
        .chain(shader.shader_defs.iter())
    {
        match def {
            ShaderDefVal::Bool(key, value) => {
                options
                    .features
                    .flags
                    .insert(key.to_string(), (*value).into());
            }
            ShaderDefVal::Int(key, value) => {
                options.features.flags.insert(key.to_string(), true.into());
                constants.insert(key.to_string(), value.to_string());
            }
            ShaderDefVal::UInt(key, value) => {
                options.features.flags.insert(key.to_string(), true.into());
                constants.insert(key.to_string(), value.to_string());
            }
        }
    }
    let constants_source: String = constants
        .iter()
        .map(|(name, value)| format!("const {name} = {value};\n"))
        .collect();

    // Bevy's `imports` is a textual scan; if some existing module was left out of the
    // closure (e.g. an inline qualified path), add it and try again.
    let mut attempts = 0;
    loop {
        let result = {
            let resolver = DisplayResolver {
                inner: ShaderResolver::new(&index.by_module, &closure, &constants_source),
                paths: &index.by_module,
                shaders: &closure,
            };
            wesl::compile(&main_path, &options, &resolver)
        };
        match result {
            Ok(result) => {
                let wgsl = result.to_string();
                return (
                    Ok(Composition {
                        main_path,
                        main_display,
                        wgsl,
                        result: Some(result),
                        constants_source,
                    }),
                    closure.into_keys().collect(),
                );
            }
            Err(error) => {
                if attempts < 32
                    && let Some(missing) = missing_module(&error)
                    && let Some(dep) = index.by_module.get(&canonical(missing)).copied()
                    && !closure.contains_key(&dep)
                {
                    attempts += 1;
                    collect_closure(shaders, &index, dep, &mut closure);
                    continue;
                }
                let sources = closure
                    .values()
                    .filter_map(|s| {
                        let mp = wesl_module_path(&s.import_path)?;
                        let Source::Wesl(src) = &s.source else {
                            return None;
                        };
                        Some((mp, (s.path.clone(), src.to_string())))
                    })
                    .collect();
                return (
                    Err(ComposeError::Wesl {
                        error: Box::new(error),
                        main_display,
                        sources,
                    }),
                    closure.into_keys().collect(),
                );
            }
        }
    }
}

/// `ShaderResolver::canonical_path`: `pkg/sub::a` → `sub::a`.
fn canonical(path: &ModulePath) -> ModulePath {
    match &path.origin {
        PathOrigin::Package(pkg) if pkg.contains('/') => ModulePath {
            origin: PathOrigin::Package(pkg.rsplit('/').next().unwrap_or(pkg).to_string()),
            components: path.components.clone(),
        },
        _ => path.clone(),
    }
}

/// Converts naga's storage texture format into the wgpu [`TextureFormat`] Bevy uses.
pub fn storage_format_to_texture_format(format: naga::StorageFormat) -> TextureFormat {
    wgpu_naga_bridge::map_storage_format_from_naga(format)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_paths_match_bevy() {
        let p = wesl_module_path(&ShaderImport::Custom("game::boids".into())).unwrap();
        assert_eq!(p.to_string(), "game::boids");
        let p = wesl_module_path(&ShaderImport::AssetPath("/shaders/a".into())).unwrap();
        assert_eq!(p.origin, PathOrigin::Absolute);
        assert_eq!(p.components, vec!["shaders".to_string(), "a".to_string()]);
        assert!(wesl_module_path(&ShaderImport::Custom("".into())).is_none());
    }

    #[test]
    fn compose_with_constants() {
        let mut shaders = Assets::<Shader>::default();
        shaders.add(Shader::from_wesl(
            "@group(constants::G) @binding(0) var<storage, read_write> data: array<u32>;\n",
            "embedded://game/bindings.wesl",
        ));
        let main = shaders.add(Shader::from_wesl(
            "import game::bindings::data;\n@compute @workgroup_size(1) fn main() { data[0] = 1u; }\n",
            "shaders/main.wesl",
        ));
        let Ok(c) = compose(&shaders, main.id(), &[ShaderDefVal::UInt("G".into(), 3)]) else {
            panic!("composition failed")
        };
        assert!(c.wgsl.contains("const constants_G = 3;"), "{}", c.wgsl);
        assert_eq!(c.main_display, "shaders/main.wesl");
    }

    #[test]
    fn missing_module_is_detected() {
        let mut shaders = Assets::<Shader>::default();
        let main = shaders.add(Shader::from_wesl(
            "import game::nope::Thing;\n@compute @workgroup_size(1) fn main() { var t: Thing; }\n",
            "shaders/main.wesl",
        ));
        match compose(&shaders, main.id(), &[]) {
            Err(ComposeError::Wesl { error, .. }) => {
                assert_eq!(missing_module(&error).unwrap().to_string(), "game::nope");
            }
            _ => panic!("expected ModuleNotFound"),
        }
    }
}
