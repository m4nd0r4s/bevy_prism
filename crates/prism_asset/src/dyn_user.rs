//! One user module per definition (prism-c9z.11).
//!
//! A user module (a `.wesl`, or the text a `.pgraph` compiles to) says
//! `import prism_generated::<name>;` and reads `<name>::params`. When two live definitions share
//! the name and differ in layout, the first keeps `prism_generated::<name>` and the user module
//! as it is; the second is generated into `prism_generated::<name>__<id>`
//! ([`DynamicSurfaceDef::renamed`]) and draws with **a copy of the user module** whose import
//! says so: `import prism_generated::<name>__<id> as <name>;`. The copy is an in-memory shader
//! (`prism_gen/<name>__<id>_user.wesl`), rebuilt whenever the original loads or changes, so
//! editing the file still reloads every definition that uses it; the gate protects the copy like
//! any other shader that a pipeline imports.

use bevy::asset::uuid::Uuid;
use bevy::prelude::*;
use prism_material::codegen::SurfaceUserModules;

use crate::dynamic::DynamicSurfaceDef;

/// The copies of user modules in use (one per renamed definition).
#[derive(Resource, Default)]
pub(crate) struct DerivedUserModules(Vec<Derived>);

struct Derived {
    module: String,
    name: String,
    source: Handle<Shader>,
    derived: Handle<Shader>,
    path: String,
    /// The text last inserted (a source that did not change is not inserted again).
    last: Option<String>,
    /// The import could not be found: logged once.
    failed: bool,
}

/// Asset path of the copy of the user module of `module`.
pub(crate) fn derived_asset_path(module: &str) -> String {
    format!("prism_gen/{module}_user.wesl")
}

/// Stable handle of the copy (a UUID derived from the module name).
fn derived_handle(module: &str) -> Handle<Shader> {
    fn fnv(seed: u64, bytes: &[u8]) -> u64 {
        let mut h = seed;
        for b in bytes {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h
    }
    let key = format!("prism_gen/user/{module}");
    let hi = fnv(0xcbf2_9ce4_8422_2325, key.as_bytes());
    let lo = fnv(0x5553_4552_5f43_4f50, key.as_bytes());
    Handle::Uuid(
        Uuid::from_u128(((hi as u128) << 64) | lo as u128),
        std::marker::PhantomData,
    )
}

/// Registers the copy of `def`'s user module: the handle to use as its user module and its asset
/// path. The text is inserted once the original has loaded ([`sync_derived_user_modules`]).
pub(crate) fn register(world: &mut World, def: &DynamicSurfaceDef) -> (Handle<Shader>, String) {
    let source = world
        .resource::<AssetServer>()
        .load::<Shader>(def.shader.clone());
    world
        .get_resource_or_init::<SurfaceUserModules>()
        .0
        .push(source.clone());
    let derived = derived_handle(&def.module);
    let path = derived_asset_path(&def.module);
    let mut all = world.get_resource_or_init::<DerivedUserModules>();
    all.0.retain(|d| d.module != def.module);
    all.0.push(Derived {
        module: def.module.clone(),
        name: def.name.clone(),
        source,
        derived: derived.clone(),
        path: path.clone(),
        last: None,
        failed: false,
    });
    (derived, path)
}

/// Puts the text of a **preview** definition's user module in memory (G7): the handle and asset
/// path to use as its user module. The text is the module a graph's preview compile wrote; its
/// `import prism_generated::<name>;` is rewritten to the definition's own module, like a copy of
/// a user module for a renamed definition. The same text is not inserted twice.
pub(crate) fn set_preview_module(
    world: &mut World,
    def: &DynamicSurfaceDef,
    text: &str,
) -> Result<(Handle<Shader>, String), String> {
    let handle = derived_handle(&def.module);
    let path = derived_asset_path(&def.module);
    // A module that reads nothing of the material has no import to rewrite.
    let text = if text.contains("prism_generated::") {
        rewrite_import(text, &def.name, &def.module)?
    } else {
        text.to_string()
    };
    let mut shaders = world.resource_mut::<Assets<Shader>>();
    if shaders
        .get(handle.id())
        .is_some_and(|s| s.source.as_str() == text)
    {
        return Ok((handle, path));
    }
    shaders
        .insert(handle.id(), Shader::from_wesl(text, path.clone()))
        .map_err(|e| e.to_string())?;
    Ok((handle, path))
}

/// `import prism_generated::<name>;` → `import prism_generated::<module> as <name>;`.
pub(crate) fn rewrite_import(src: &str, name: &str, module: &str) -> Result<String, String> {
    let needle = format!("prism_generated::{name}");
    let mut out = String::with_capacity(src.len() + module.len() + name.len() + 8);
    let mut found = false;
    for line in src.split_inclusive('\n') {
        let code = line.split("//").next().unwrap_or("");
        let at = code
            .find(&needle)
            .filter(|_| code.trim_start().starts_with("import"));
        match at {
            Some(p) => {
                let after = &code[p + needle.len()..];
                // Another module with this name as a prefix (`rock_big`) is not ours.
                if after.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
                    out.push_str(line);
                    continue;
                }
                // Only the plain form `...::<name>;` or `...::<name> as alias;`.
                let rest = after.trim_start();
                if !(rest.starts_with(';') || rest.starts_with("as ")) {
                    return Err(format!(
                        "cannot rewrite `{}`: write `import prism_generated::{name};` on its own",
                        code.trim()
                    ));
                }
                found = true;
                let alias = if rest.starts_with("as ") {
                    ""
                } else {
                    &format!(" as {name}")
                };
                out.push_str(&line[..p]);
                out.push_str(&format!("prism_generated::{module}{alias}"));
                out.push_str(&line[p + needle.len()..]);
            }
            None => out.push_str(line),
        }
    }
    if found {
        Ok(out)
    } else {
        Err(format!(
            "no `import prism_generated::{name};` in the user module"
        ))
    }
}

/// Rebuilds the copies whose original loaded or changed.
pub(crate) fn sync_derived_user_modules(
    mut events: MessageReader<AssetEvent<Shader>>,
    derived: Option<ResMut<DerivedUserModules>>,
    mut shaders: ResMut<Assets<Shader>>,
) {
    let changed: Vec<AssetId<Shader>> = events
        .read()
        .filter_map(|e| match e {
            AssetEvent::Added { id }
            | AssetEvent::Modified { id }
            | AssetEvent::LoadedWithDependencies { id } => Some(*id),
            _ => None,
        })
        .collect();
    let Some(mut derived) = derived else { return };
    for d in derived.0.iter_mut() {
        if !changed.contains(&d.source.id()) && shaders.contains(d.derived.id()) {
            continue;
        }
        let Some(src) = shaders.get(d.source.id()) else {
            continue;
        };
        let text = match rewrite_import(src.source.as_str(), &d.name, &d.module) {
            Ok(t) => t,
            Err(e) => {
                if !d.failed {
                    error!(
                        "dynamic material `{}` (module `{}`): the user module cannot be copied: {e}",
                        d.name, d.module
                    );
                    d.failed = true;
                }
                continue;
            }
        };
        d.failed = false;
        if d.last.as_deref() == Some(text.as_str()) && shaders.contains(d.derived.id()) {
            continue;
        }
        let deps = src.file_dependencies.clone();
        let mut shader = Shader::from_wesl(text.clone(), d.path.clone());
        shader.file_dependencies = deps;
        if let Err(e) = shaders.insert(d.derived.id(), shader) {
            error!("dynamic material `{}`: {e}", d.module);
            continue;
        }
        d.last = Some(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_the_import_only() {
        let src = "// header\nimport bevy_prism::surface::{SurfaceInput};\nimport prism_generated::rock;\nfn f() { rock::params.x; }\n";
        let out = rewrite_import(src, "rock", "rock__0a1b2c3d").unwrap();
        assert!(
            out.contains("import prism_generated::rock__0a1b2c3d as rock;\n"),
            "{out}"
        );
        assert!(out.contains("rock::params.x"));
        assert_eq!(out.lines().count(), src.lines().count());
        // Another module of the same prefix is not touched.
        let src = "import prism_generated::rock_big;\nimport prism_generated::rock;\n";
        let out = rewrite_import(src, "rock", "rock__1").unwrap();
        assert!(out.contains("import prism_generated::rock_big;\n"), "{out}");
        assert!(rewrite_import("fn f() {}", "rock", "rock__1").is_err());
        assert!(rewrite_import("import prism_generated::{rock};", "rock", "rock__1").is_err());
    }
}
