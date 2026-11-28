//! Reexports de `shader` e réplica da composição WESL do Bevy (ver `docs/phase-1-design.md` §1 e §3).
//!
//! O Bevy 0.20.1 não expõe o módulo composto que entrega ao wgpu (spike H). Este módulo
//! reproduz `ShaderCache::get` (`bevy_shader-0.20.1/src/shader_cache.rs:209-330`) com o
//! **mesmo** [`ShaderResolver`], as **mesmas** `wesl::CompileOptions` e o mesmo módulo virtual
//! `constants`, de modo que o WGSL produzido é byte a byte o que o Bevy compila.
//!
//! Tudo o que depende de detalhes internos do Bevy (caminho de módulo, fechamento de
//! `shader_defs`, detecção de módulo inexistente) vive aqui e deve ser revisto a cada release.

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

/// Réplica de `bevy_shader::shader_cache::wesl_module_path` (que é `pub(crate)`).
///
/// Converte o `import_path` de um [`Shader`] no caminho de módulo WESL pelo qual ele é
/// importável (`ShaderImport::Custom("game::boids")` → `game::boids`;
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

/// Se o erro do wesl for "módulo não encontrado", devolve o caminho do módulo que falta.
///
/// É a mesma condição que faz o Bevy devolver `ShaderCacheError::ShaderImportNotYetAvailable`
/// (e deixar o pipeline pendente para sempre, se o módulo nunca aparecer).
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

/// As `CompileOptions` que o Bevy usa (`shader_cache.rs:223-228`), já com as flags de features
/// derivadas dos `shader_defs`.
fn bevy_compile_options() -> wesl::CompileOptions {
    wesl::CompileOptions {
        imports: true,
        condcomp: true,
        visibility: false,
        ..Default::default()
    }
}

/// Resultado de [`compose`]: o WGSL final e tudo o que é preciso para mapear erros.
pub struct Composition {
    /// Caminho de módulo do shader raiz.
    pub main_path: ModulePath,
    /// Nome de exibição do shader raiz (o `Shader::path`, ex.: `shaders/boids.wesl`).
    pub main_display: String,
    /// WGSL composto, exatamente o que o Bevy entrega ao wgpu.
    pub wgsl: String,
    /// Resultado completo do wesl (`None` para shaders WGSL puros, que não são compostos).
    pub result: Option<wesl::CompileResult>,
    /// Fonte do `constants` virtual usado na composição.
    pub constants_source: String,
}

/// Erro de [`compose`].
pub enum ComposeError {
    /// O shader (ou um import dele) ainda não está em `Assets<Shader>`.
    NotLoaded(AssetId<Shader>),
    /// O shader não é WGSL/WESL (ex.: SPIR-V).
    Unsupported(String),
    /// O caminho de import do shader raiz não é um caminho de módulo WESL válido.
    MalformedImportPath(String),
    /// Erro do compositor WESL (sintaxe, import inexistente, etc.).
    Wesl {
        /// Erro original do wesl.
        error: Box<wesl::Error>,
        /// Nome de exibição do shader raiz.
        main_display: String,
        /// Fontes conhecidas por caminho de módulo: `(nome de exibição, fonte)`.
        sources: HashMap<ModulePath, (String, String)>,
    },
}

/// Resolver que delega ao [`ShaderResolver`] do Bevy e acrescenta nomes de exibição
/// (o `Shader::path`) para que os diagnósticos do wesl e o sourcemap tragam o arquivo.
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

/// Índices sobre `Assets<Shader>` equivalentes aos do `ShaderCache` do Bevy.
struct Index {
    /// `import_path_shaders` do Bevy.
    by_import: HashMap<ShaderImport, AssetId<Shader>>,
    /// `module_path_to_asset_id` do Bevy (só shaders WESL).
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

/// Copia para `out` o shader `root` e o fechamento transitivo dos seus imports.
/// Devolve os `shader_defs` dos dependentes (`closure_defs` do Bevy, sem o próprio `root`).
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

/// Compõe `id` com os `shader_defs` dados exatamente como o `ShaderCache` do Bevy 0.20.1.
///
/// Custo: um índice sobre `Assets<Shader>` (sem clonar fontes) e a cópia só dos shaders
/// alcançáveis pelos imports do shader raiz.
pub fn compose(
    shaders: &Assets<Shader>,
    id: AssetId<Shader>,
    shader_defs: &[ShaderDefVal],
) -> Result<Composition, ComposeError> {
    compose_inner(shaders, id, shader_defs).0
}

/// O fechamento de imports de `root` (inclusive ele mesmo) composto com `shader_defs`, como o
/// `ShaderCache` do Bevy o vê depois de compilar: os shaders dos quais um pipeline com `root`
/// depende (B2), **inclusive** módulos referenciados só por caminho qualificado no corpo (como
/// os templates do Prism chamam o módulo do usuário), que a varredura de imports do Bevy não vê.
/// Também quando a composição falha (o que foi alcançado até o erro). Usado pelo portão de
/// validação do `prism_shader`.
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
                    "shader `{main_display}` é SPIR-V; só WGSL/WESL são suportados"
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

    // Fonte do `constants` e flags, como em `shader_cache.rs:249-281`.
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

    // O `imports` do Bevy é uma varredura textual; se algum módulo existente ficou fora do
    // fechamento (ex.: caminho qualificado inline), acrescenta-o e tenta de novo.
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

/// Converte o formato de storage texture do naga no [`TextureFormat`] do wgpu usado pelo Bevy.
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
            panic!("composição falhou")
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
            _ => panic!("esperava ModuleNotFound"),
        }
    }
}
