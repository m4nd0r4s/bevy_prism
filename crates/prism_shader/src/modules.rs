//! Registro de módulos WESL gerados a partir do Rust (spike A, decisão D4).
//!
//! Um módulo `game::boids` é registrado como o asset `embedded://game/boids.wesl` e passa a ser
//! importável com `import game::boids::Boid;`. Registrar de novo o mesmo módulo substitui o asset
//! no mesmo id, e o Bevy recompila sozinho todos os pipelines dependentes (hot reload).

use std::path::PathBuf;

use bevy::platform::collections::HashMap;
use bevy::prelude::*;

/// Configuração da camada de shader.
#[derive(Resource, Debug, Clone)]
pub struct PrismShaderSettings {
    /// Diretório onde os módulos gerados são espelhados em disco (para o wgsl-analyzer).
    /// `None` desliga o espelho. Padrão: `target/prism/wesl` relativo ao diretório atual.
    pub mirror_dir: Option<PathBuf>,
}

impl Default for PrismShaderSettings {
    fn default() -> Self {
        Self {
            mirror_dir: Some(PathBuf::from("target/prism/wesl")),
        }
    }
}

/// Converte `a::b::c` em `embedded://a/b/c.wesl`.
pub fn module_asset_path(module: &str) -> String {
    format!("embedded://{}.wesl", module.replace("::", "/"))
}

/// Registro dos módulos WESL gerados pelo Prism (tipos `GpuType`, bindings de kernels, etc.).
#[derive(Resource, Default, Debug)]
pub struct GeneratedModules {
    modules: HashMap<String, Handle<Shader>>,
    sources: HashMap<String, String>,
    mirror_dir: Option<PathBuf>,
}

impl GeneratedModules {
    /// Registra ou atualiza o módulo `module` (ex.: `"game::boids"`) com `source`.
    ///
    /// É idempotente: se o conteúdo não mudou, nada acontece. Se mudou, o asset é substituído
    /// no mesmo id (hot reload).
    pub fn register(
        &mut self,
        shaders: &mut Assets<Shader>,
        module: &str,
        source: impl Into<String>,
    ) -> Handle<Shader> {
        let source = source.into();
        validate_module_path(module);
        if self.sources.get(module) == Some(&source)
            && let Some(h) = self.modules.get(module)
        {
            return h.clone();
        }
        let shader = Shader::from_wesl(source.clone(), module_asset_path(module));
        let handle = match self.modules.get(module) {
            Some(h) => {
                // Substitui no mesmo id: o Bevy recompila os dependentes.
                let _ = shaders.insert(h.id(), shader);
                h.clone()
            }
            None => {
                let h = shaders.add(shader);
                self.modules.insert(module.to_string(), h.clone());
                h
            }
        };
        self.write_mirror(module, &source);
        self.sources.insert(module.to_string(), source);
        handle
    }

    /// Handle do módulo registrado, se existir.
    pub fn get(&self, module: &str) -> Option<&Handle<Shader>> {
        self.modules.get(module)
    }

    /// Fonte WESL atual do módulo registrado, se existir.
    pub fn source(&self, module: &str) -> Option<&str> {
        self.sources.get(module).map(String::as_str)
    }

    /// Itera sobre `(módulo, fonte)` de todos os módulos registrados.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.sources.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    /// Define o diretório do espelho em disco (normalmente via [`PrismShaderSettings`]).
    pub fn set_mirror_dir(&mut self, dir: Option<PathBuf>) {
        self.mirror_dir = dir;
    }

    /// Diretório atual do espelho em disco.
    pub fn mirror_dir(&self) -> Option<&std::path::Path> {
        self.mirror_dir.as_deref()
    }

    /// Reescreve no espelho todos os módulos registrados (ex.: depois de mudar o diretório).
    pub fn sync_mirror(&self) {
        for (module, source) in &self.sources {
            self.write_mirror(module, source);
        }
    }

    fn write_mirror(&self, module: &str, source: &str) {
        let Some(root) = &self.mirror_dir else { return };
        let mut parts: Vec<&str> = module.split("::").collect();
        let file = parts.pop().unwrap_or(module);
        let Some(pkg) = parts.first() else { return };
        let mut dir = root.join(parts.join("/"));
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let _ = std::fs::write(dir.join(format!("{file}.wesl")), source);
        dir = root.join(pkg);
        let toml = dir.join("wesl.toml");
        if !toml.exists() {
            let _ = std::fs::write(toml, "edition = \"2026_pre\"\nroot = \".\"\n");
        }
    }
}

fn validate_module_path(module: &str) {
    assert!(
        module.split("::").count() >= 2
            && module
                .split("::")
                .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')),
        "caminho de módulo WESL inválido: `{module}` (esperado algo como `game::boids`)"
    );
}

/// Extensão do [`App`] para registrar módulos WESL gerados.
pub trait GeneratedModulesAppExt {
    /// Registra (ou atualiza) um módulo WESL gerado. Ver [`GeneratedModules::register`].
    fn register_wesl_module(&mut self, module: &str, source: impl Into<String>) -> &mut Self;
}

impl GeneratedModulesAppExt for App {
    fn register_wesl_module(&mut self, module: &str, source: impl Into<String>) -> &mut Self {
        let source = source.into();
        let world = self.world_mut();
        world.init_resource::<GeneratedModules>();
        let mirror = world
            .get_resource::<crate::PrismShaderSettings>()
            .map_or_else(
                || crate::PrismShaderSettings::default().mirror_dir,
                |s| s.mirror_dir.clone(),
            );
        world.resource_scope(|world, mut modules: Mut<GeneratedModules>| {
            modules.set_mirror_dir(mirror);
            let mut shaders = world.resource_mut::<Assets<Shader>>();
            modules.register(&mut shaders, module, source);
        });
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_path() {
        assert_eq!(
            module_asset_path("game::boids"),
            "embedded://game/boids.wesl"
        );
        assert_eq!(
            module_asset_path("prism_generated::a::b"),
            "embedded://prism_generated/a/b.wesl"
        );
    }

    #[test]
    #[should_panic]
    fn invalid_path() {
        validate_module_path("boids");
    }

    #[test]
    fn register_is_idempotent_and_updates_in_place() {
        let mut shaders = Assets::<Shader>::default();
        let mut m = GeneratedModules::default();
        let a = m.register(&mut shaders, "game::boids", "const A: u32 = 1u;");
        let b = m.register(&mut shaders, "game::boids", "const A: u32 = 1u;");
        let c = m.register(&mut shaders, "game::boids", "const A: u32 = 2u;");
        assert_eq!(a, b);
        assert_eq!(a.id(), c.id());
        assert_eq!(m.source("game::boids"), Some("const A: u32 = 2u;"));
    }
}
