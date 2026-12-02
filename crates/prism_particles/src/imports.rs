//! A module's WESL file imports its bindings from `prism_generated::<name>`, where the name is the
//! struct's name in snake case (or `#[particles(name = ..)]`). A wrong name used to leave the type's
//! dispatches queued with no message until the shader watch gave up waiting for the module (60
//! frames) and said only that a module does not exist. This checks the file as soon as it loads
//! and names the module it should import (prism-9g0.33.16).

use bevy::prelude::*;
use prism_shader::{
    GeneratedModules, MISSING_IMPORT, ShaderDiagnostic, ShaderError, shader_source_text,
};

use crate::module::ParticleModule;

/// A registered module's file and the generated modules it may import.
pub(crate) struct UserModuleCheck {
    pub rust_type: &'static str,
    pub shader_path: &'static str,
    /// `prism_generated::<name>`.
    pub module: &'static str,
    /// `prism_generated::<name>_world`.
    pub world_module: &'static str,
    /// The module has a world pass (hooks, colliders or events), so `world_module` exists.
    pub has_world: bool,
    pub handle: Handle<Shader>,
    /// Frames the check has seen the file loaded; it reports after a short wait so a module that
    /// registers its bindings a frame late is not accused.
    seen: u32,
    done: bool,
}

impl UserModuleCheck {
    pub(crate) fn of<M: ParticleModule>(handle: Handle<Shader>) -> Self {
        Self {
            rust_type: std::any::type_name::<M>(),
            shader_path: M::info().shader,
            module: M::MODULE,
            world_module: M::WORLD_MODULE,
            has_world: M::info().needs_world_pass(),
            handle,
            seen: 0,
            done: false,
        }
    }
}

/// The checks of every registered module.
#[derive(Resource, Default)]
pub(crate) struct UserModuleChecks(pub Vec<UserModuleCheck>);

/// Frames the file may stay loaded with an import that resolves to nothing before it is reported.
const WAIT_FRAMES: u32 = 5;

/// The `prism_generated::<module>` paths a WESL source imports (the module part only, so
/// `import prism_generated::embers::{params};` gives `prism_generated::embers`), with the line.
pub(crate) fn generated_imports(source: &str) -> Vec<(String, u32)> {
    let mut out = Vec::new();
    for (i, line) in source.lines().enumerate() {
        let t = line.trim_start();
        let Some(rest) = t.strip_prefix("import ") else {
            continue;
        };
        let Some(rest) = rest.trim_start().strip_prefix("prism_generated::") else {
            continue;
        };
        let name: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if !name.is_empty() {
            out.push((format!("prism_generated::{name}"), i as u32 + 1));
        }
    }
    out
}

/// Reports an import of a `prism_generated` module that is not registered, in a registered
/// particle module's file, naming the modules the file should import.
pub(crate) fn check_user_imports(
    mut checks: ResMut<UserModuleChecks>,
    shaders: Res<Assets<Shader>>,
    generated: Option<Res<GeneratedModules>>,
    mut errors: MessageWriter<ShaderError>,
) {
    let Some(generated) = generated else { return };
    for c in checks.0.iter_mut().filter(|c| !c.done) {
        let Some(shader) = shaders.get(&c.handle) else {
            continue;
        };
        let Some(source) = shader_source_text(shader) else {
            c.done = true;
            continue;
        };
        let missing: Vec<(String, u32)> = generated_imports(source)
            .into_iter()
            .filter(|(m, _)| generated.get(m).is_none())
            .collect();
        if missing.is_empty() {
            c.done = true;
            continue;
        }
        c.seen += 1;
        if c.seen < WAIT_FRAMES {
            continue;
        }
        c.done = true;
        for (m, line) in missing {
            let mut d = ShaderDiagnostic::error(format!(
                "`{}`'s WESL imports `{m}`, which does not exist",
                c.rust_type
            ))
            .with_code(MISSING_IMPORT)
            .with_file(c.shader_path.to_string())
            .with_help(format!(
                "the bindings of `{}` are in `{}` (its struct's name in snake case; \
                 `#[particles(name = ..)]` renames it)",
                c.rust_type, c.module
            ));
            if c.has_world {
                d = d.with_note(format!(
                    "the world pass's bindings (`hits`, `emit_event`) are in `{}`",
                    c.world_module
                ));
            }
            d.line = Some(line);
            error!("{d}");
            errors.write(ShaderError(d));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::generated_imports;

    #[test]
    fn finds_the_generated_modules_a_file_imports() {
        let src = "// import prism_generated::nope::x;\n\
                   import bevy_prism::vfx::{Particle};\n\
                   import prism_generated::embers::{params, size};\n\
                   \x20  import prism_generated::embers_world::emit_event;\n\
                   import prism_generated::{a, b};\n";
        assert_eq!(
            generated_imports(src),
            [
                ("prism_generated::embers".to_string(), 3),
                ("prism_generated::embers_world".to_string(), 4),
            ]
        );
    }
}
