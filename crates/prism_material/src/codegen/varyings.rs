//! Reflection of the **user** module through the WESL AST (`docs/phase-3-design.md` §2.1, §3.3).
//!
//! The user module is not a complete shader (it has no entry points and imports
//! `prism_generated::<name>`, which only exists after registration), so it does not go through
//! naga reflection ([`prism_shader::reflect`]): composition would strip everything not reachable
//! from an entry point. Here it is only **parsed** (with the `wesl` parser, the same one Bevy
//! uses), without resolving imports: what matters is the shape of the top-level declarations.
//!
//! Detects:
//!
//! | Declaration | Result |
//! |---|---|
//! | `fn surface(in: SurfaceInput) -> Surface` | required |
//! | `fn vertex(in: VertexInput) -> VertexOut` | [`UserHooks::vertex_hook`] |
//! | `struct Varyings { .. }` + `fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut` + `fn surface(in: SurfaceInput, v: Varyings) -> Surface` | [`UserHooks::varyings`] |
//!
//! The fields of `Varyings` are scalars or vectors of `f32`/`i32`/`u32` (integers become
//! `@interpolate(flat)`), at most [`MAX_VARYINGS`], at locations
//! [`FIRST_VARYING_LOCATION`]`..`.
//!
//! ```
//! use prism_material::codegen::varyings::reflect_user_module;
//!
//! let hooks = reflect_user_module(
//!     "struct Varyings { h: f32, id: u32 }
//!      fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut { return default_vertex(in); }
//!      fn surface(in: SurfaceInput, v: Varyings) -> Surface { return default_surface(); }",
//! )
//! .unwrap();
//! assert!(hooks.vertex_hook);
//! assert_eq!(hooks.varyings.len(), 2);
//! assert!(hooks.varyings[1].flat);
//! ```

use std::str::FromStr;

use wesl::syntax::{GlobalDeclaration, TranslationUnit};

use super::CodegenError;

/// Maximum number of fields in `Varyings` (locations 10–15; WebGPU guarantees 16).
pub const MAX_VARYINGS: usize = 6;

/// Location of the first varying (Bevy's IO uses 0–9).
pub const FIRST_VARYING_LOCATION: u32 = 10;

/// A field of `struct Varyings`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Varying {
    /// Field name.
    pub name: String,
    /// Normalized WGSL type (`f32`, `vec3<f32>`, `u32`, ..).
    pub ty: String,
    /// Integer: `@interpolate(flat)`.
    pub flat: bool,
}

/// What the user module declares (see the [module](self)).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserHooks {
    /// Has `fn vertex(..)`.
    pub vertex_hook: bool,
    /// Fields of `struct Varyings` (empty without `Varyings`).
    pub varyings: Vec<Varying>,
    /// Has `fn ambient(..)` (light@1's `ambient()`; only used with `model = Custom`).
    pub ambient_hook: bool,
}

fn compact(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Valid varying type → (normalized type, flat).
fn varying_type(ty: &str) -> Option<(String, bool)> {
    let t = compact(ty);
    let scalar = |s: &str| match s {
        "f32" => Some(false),
        "i32" | "u32" => Some(true),
        _ => None,
    };
    if let Some(flat) = scalar(&t) {
        return Some((t, flat));
    }
    for n in 2..=4 {
        let prefix = format!("vec{n}<");
        if let Some(inner) = t.strip_prefix(&prefix).and_then(|r| r.strip_suffix('>')) {
            return scalar(inner).map(|flat| (format!("vec{n}<{inner}>"), flat));
        }
        for (suffix, s) in [("f", "f32"), ("i", "i32"), ("u", "u32")] {
            if t == format!("vec{n}{suffix}") {
                return Some((format!("vec{n}<{s}>"), s != "f32"));
            }
        }
    }
    None
}

/// Parses `source` (the user module) and returns the hooks and varyings, or an error with the
/// suggested fix.
pub fn reflect_user_module(source: &str) -> Result<UserHooks, CodegenError> {
    let unit = TranslationUnit::from_str(source)
        .map_err(|e| CodegenError(format!("user module cannot be parsed: {e}")))?;
    let mut varyings: Option<Vec<Varying>> = None;
    let mut vertex: Option<Vec<String>> = None;
    let mut surface: Option<Vec<String>> = None;
    let mut ambient_hook = false;
    for decl in &unit.global_declarations {
        match &**decl {
            GlobalDeclaration::Struct(s) if *s.ident.name() == "Varyings" => {
                if varyings.is_some() {
                    continue;
                }
                let mut fields = Vec::new();
                for m in &s.members {
                    let name = m.ident.name().to_string();
                    let ty = m.ty.to_string();
                    let (ty, flat) = varying_type(&ty).ok_or_else(|| {
                        CodegenError(format!(
                            "`Varyings.{name}: {ty}`: varyings are scalars or vectors of \
                             f32/i32/u32"
                        ))
                    })?;
                    fields.push(Varying { name, ty, flat });
                }
                if fields.is_empty() {
                    return Err(CodegenError(
                        "empty `struct Varyings`: remove it or declare at least one field".into(),
                    ));
                }
                if fields.len() > MAX_VARYINGS {
                    return Err(CodegenError(format!(
                        "`struct Varyings` has {} fields; the maximum is {MAX_VARYINGS} (locations \
                         {FIRST_VARYING_LOCATION}–{})",
                        fields.len(),
                        FIRST_VARYING_LOCATION + MAX_VARYINGS as u32 - 1
                    )));
                }
                varyings = Some(fields);
            }
            GlobalDeclaration::Function(f) => {
                let params = || f.parameters.iter().map(|p| compact(&p.ty.to_string()));
                match f.ident.name().as_str() {
                    "vertex" if vertex.is_none() => vertex = Some(params().collect()),
                    "surface" if surface.is_none() => surface = Some(params().collect()),
                    "ambient" => ambient_hook = true,
                    _ => {}
                }
            }
            _ => {}
        }
    }
    let Some(surface) = surface else {
        return Err(CodegenError(
            "`fn surface(in: SurfaceInput) -> Surface` is missing from the user module".into(),
        ));
    };
    match &varyings {
        None => {
            if surface.len() != 1 {
                return Err(CodegenError(format!(
                    "`fn surface` has {} parameters; without `struct Varyings` the signature is \
                     `fn surface(in: SurfaceInput) -> Surface`",
                    surface.len()
                )));
            }
            if let Some(v) = &vertex
                && v.len() != 1
            {
                return Err(CodegenError(format!(
                    "`fn vertex` has {} parameters; without `struct Varyings` the signature is \
                     `fn vertex(in: VertexInput) -> VertexOut`",
                    v.len()
                )));
            }
        }
        Some(_) => {
            if surface.len() != 2 || surface[1] != "Varyings" {
                return Err(CodegenError(
                    "with `struct Varyings`, the signature is `fn surface(in: SurfaceInput, v: \
                     Varyings) -> Surface`"
                        .into(),
                ));
            }
            match &vertex {
                Some(v) if v.len() == 2 && v[1] == "ptr<function,Varyings>" => {}
                _ => {
                    return Err(CodegenError(
                        "with `struct Varyings`, the module needs `fn vertex(in: VertexInput, \
                         v: ptr<function, Varyings>) -> VertexOut` (it is what writes the \
                         varyings)"
                            .into(),
                    ));
                }
            }
        }
    }
    Ok(UserHooks {
        vertex_hook: vertex.is_some(),
        varyings: varyings.unwrap_or_default(),
        ambient_hook,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SURF: &str = "fn surface(in: SurfaceInput) -> Surface { return default_surface(); }";

    #[test]
    fn plain_and_hooked_modules() {
        let h = reflect_user_module(SURF).unwrap();
        assert_eq!(h, UserHooks::default());
        let src = format!(
            "import bevy_prism::surface::{{VertexInput, VertexOut}};
             // fn vertex(x: f32) in a comment does not count
             @if(FOO) const K: f32 = 1.0;
             fn vertex_helper(x: f32) -> f32 {{ return x; }}
             fn vertex(in: VertexInput) -> VertexOut {{ return default_vertex(in); }}
             {SURF}"
        );
        let h = reflect_user_module(&src).unwrap();
        assert!(h.vertex_hook && h.varyings.is_empty());
        assert!(!h.ambient_hook);
        let src = format!(
            "fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {{ return vec3(0.0); }}\n{SURF}"
        );
        assert!(reflect_user_module(&src).unwrap().ambient_hook);
    }

    #[test]
    fn varyings_are_reflected() {
        let src = "struct Varyings { a: f32, b: vec3<f32>, c: vec2u, d: i32 }
            fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut { return default_vertex(in); }
            fn surface(in: SurfaceInput, v: Varyings) -> Surface { return default_surface(); }";
        let h = reflect_user_module(src).unwrap();
        let tys: Vec<(&str, bool)> = h.varyings.iter().map(|v| (v.ty.as_str(), v.flat)).collect();
        assert_eq!(
            tys,
            [
                ("f32", false),
                ("vec3<f32>", false),
                ("vec2<u32>", true),
                ("i32", true)
            ]
        );
    }

    #[test]
    fn bad_modules_are_rejected() {
        // No surface.
        assert!(reflect_user_module("fn vertex(in: VertexInput) -> VertexOut {}").is_err());
        // Invalid type.
        let bad_ty = "struct Varyings { m: mat4x4<f32> }
            fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut {}
            fn surface(in: SurfaceInput, v: Varyings) -> Surface {}";
        assert!(reflect_user_module(bad_ty).is_err());
        // Varyings without vertex(in, v).
        let no_vertex = "struct Varyings { h: f32 }
            fn surface(in: SurfaceInput, v: Varyings) -> Surface {}";
        assert!(reflect_user_module(no_vertex).is_err());
        // surface(in, v) without Varyings.
        let no_struct = "fn surface(in: SurfaceInput, v: Varyings) -> Surface {}";
        assert!(reflect_user_module(no_struct).is_err());
        // Too many varyings.
        let many = "struct Varyings { a: f32, b: f32, c: f32, d: f32, e: f32, f: f32, g: f32 }
            fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut {}
            fn surface(in: SurfaceInput, v: Varyings) -> Surface {}";
        assert!(reflect_user_module(many).is_err());
        // Syntax error.
        assert!(reflect_user_module("fn surface(").is_err());
    }
}
