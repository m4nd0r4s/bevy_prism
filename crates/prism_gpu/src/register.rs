//! Registro dos módulos WESL gerados pelos `GpuType` (spike A + G).

use std::collections::BTreeMap;

use bevy::prelude::*;
use prism_shader::GeneratedModulesAppExt;

use crate::layout::StructDef;
use crate::{GpuEnum, GpuType};

/// Structs `GpuType` já publicados, agrupados por módulo WESL.
#[derive(Resource, Default, Debug)]
pub struct GpuTypeModules {
    /// módulo → structs na ordem de registro (dependências primeiro).
    modules: BTreeMap<String, Vec<StructDef>>,
}

impl GpuTypeModules {
    /// Fonte WESL gerada para `module`, se algum tipo foi registrado nele.
    pub fn source(&self, module: &str) -> Option<String> {
        self.modules
            .get(module)
            .map(|defs| module_source(module, defs))
    }

    /// Acrescenta as declarações de `T` (e dependências) e devolve os módulos que mudaram.
    fn add<T: GpuType>(&mut self) -> Vec<String> {
        let mut defs = Vec::new();
        T::collect_structs(&mut defs);
        let Some(main) = T::MODULE else {
            return Vec::new();
        };
        self.add_defs(main, &defs)
    }

    /// Acrescenta `defs` (dependências primeiro) com `main` como módulo padrão.
    fn add_defs(&mut self, main: &'static str, defs: &[StructDef]) -> Vec<String> {
        // Cada struct é publicado no próprio módulo (os sem módulo, no módulo de `T`). Um módulo
        // M recebe todos os structs que vêm antes do último struct de M na lista (dependências
        // primeiro): os de M (ou sem módulo) são declarados, os de outros módulos importados.
        let homes: Vec<&str> = defs.iter().map(|d| d.module.unwrap_or(main)).collect();
        let mut visited: Vec<&str> = Vec::new();
        let mut changed = Vec::new();
        for (last, home) in homes.iter().enumerate().rev() {
            if visited.contains(home) {
                continue;
            }
            visited.push(home);
            let entry = self.modules.entry(home.to_string()).or_default();
            let mut touched = false;
            for def in &defs[..=last] {
                if !entry.iter().any(|d| d.name == def.name) {
                    entry.push(def.clone());
                    touched = true;
                }
            }
            if touched {
                changed.push(home.to_string());
            }
        }
        changed
    }
}

/// Monta a fonte de um módulo: imports dos structs de outros módulos + declarações.
fn module_source(module: &str, defs: &[StructDef]) -> String {
    let mut s = String::from("// Gerado pelo Prism a partir de tipos `GpuType`. Não edite.\n");
    // Os structs de outros módulos que estão na lista são dependências: importa-os.
    let mut imports: Vec<String> = Vec::new();
    for d in defs {
        if let Some(m) = d.module
            && m != module
        {
            imports.push(format!("import {m}::{};\n", d.name));
        }
    }
    for i in &imports {
        s.push_str(i);
    }
    if !imports.is_empty() {
        s.push('\n');
    }
    for d in defs.iter().filter(|d| d.module.is_none_or(|m| m == module)) {
        s.push_str(&d.source);
        s.push('\n');
    }
    s
}

/// Extensão do [`App`] para publicar `GpuType`s como módulos WESL importáveis.
pub trait GpuTypeAppExt {
    /// Publica `T` (e os structs de que depende) no módulo WESL `T::MODULE`, registrado via
    /// `prism_shader::GeneratedModules`. Depois disso, um shader pode fazer
    /// `import game::boids::Boid;`.
    ///
    /// Tipos sem `module` não são publicados. Vários tipos no mesmo módulo são acumulados.
    /// Requer `Assets<Shader>` (chame depois de adicionar os `DefaultPlugins`).
    fn register_gpu_type<T: GpuType>(&mut self) -> &mut Self;

    /// Publica as constantes `<Enum>_<Variante>: u32` de um enum `#[derive(GpuType)]` no
    /// módulo WESL `E::MODULE` (proposta §5.1).
    fn register_gpu_enum<E: GpuEnum>(&mut self) -> &mut Self;
}

impl GpuTypeAppExt for App {
    fn register_gpu_type<T: GpuType>(&mut self) -> &mut Self {
        if T::MODULE.is_none() {
            debug!(
                "register_gpu_type::<{}>: tipo sem módulo, nada a publicar",
                std::any::type_name::<T>()
            );
            return self;
        }
        let world = self.world_mut();
        let mut reg = world.get_resource_or_init::<GpuTypeModules>();
        let changed = reg.add::<T>();
        publish(self, changed)
    }

    fn register_gpu_enum<E: GpuEnum>(&mut self) -> &mut Self {
        let Some(module) = E::MODULE else {
            debug!(
                "register_gpu_enum::<{}>: enum sem módulo, nada a publicar",
                std::any::type_name::<E>()
            );
            return self;
        };
        let def = StructDef {
            name: E::NAME,
            module: E::MODULE,
            source: E::wgsl_definitions(),
        };
        let world = self.world_mut();
        let mut reg = world.get_resource_or_init::<GpuTypeModules>();
        let changed = reg.add_defs(module, &[def]);
        publish(self, changed)
    }
}

fn publish(app: &mut App, changed: Vec<String>) -> &mut App {
    let reg = app.world().resource::<GpuTypeModules>();
    let sources: Vec<(String, String)> = changed
        .into_iter()
        .map(|m| {
            let src = reg.source(&m).unwrap_or_default();
            (m, src)
        })
        .collect();
    for (module, src) in sources {
        app.register_wesl_module(&module, src);
    }
    app
}
