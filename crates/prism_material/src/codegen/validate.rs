//! Validation of the **user** module against the material's generated layout (prism-aov.27).
//!
//! The user module has no entry point and does not go through naga (see [`super::varyings`]);
//! here it is parsed with the WESL AST and compared with what `#[derive(SurfaceMaterial)]`
//! generates ([`MaterialBinding`]s, globals). Without this, a hand-written binding with the wrong
//! type only failed at pipeline creation, with a wgpu error with no file or line.
//!
//! | Case | Diagnostic (`prism::binding`, with `file:line`) |
//! |---|---|
//! | hand-written `@group(3) @binding(N) var ..` whose name, resource kind or WGSL type differs from the generated one | error, with what Rust declares and "import `prism_generated::<name>`" |
//! | `@binding(N)` the material does not have, or `@group` ≠ 3 | error |
//! | `import bevy_prism::globals::x` without `#[material(globals(X))]` | error, suggesting the attribute |
//! | `<name>::field` (or `prism_generated::<name>::field`) that the generated module does not declare | error with "did you mean" |
//! | `<name>::params.field` (or `<name>::buf[i].field`) with a field the generated struct does not have (prism-aov.39) | error with "did you mean" and the struct's fields |
//!
//! ```
//! use prism_material::codegen::validate::validate_user_module;
//! use prism_material::material::MaterialBinding;
//!
//! let layout = [MaterialBinding::uniform::<f32>("params", 0)];
//! let src = "import prism_generated::rock;\n\
//!            @group(3) @binding(0) var<uniform> params: vec4<f32>;\n\
//!            fn surface(in: SurfaceInput) -> Surface { return default_surface(); }";
//! let d = validate_user_module(src, "materials/rock.wesl", "rock", &layout, &[]);
//! assert_eq!(d.len(), 1);
//! assert_eq!(d[0].line, Some(2));
//! assert!(d[0].message.contains("`vec4<f32>`"));
//! ```

use std::str::FromStr;

use prism_shader::{BINDING_MISMATCH, ShaderDiagnostic, SourceLocation, did_you_mean};
use wesl::syntax::{
    AccessMode, AddressSpace, Attribute, DeclarationKind, GlobalDeclaration, ImportContent,
    PathOrigin, TranslationUnit,
};

use crate::MATERIAL_BIND_GROUP;
use crate::material::{MaterialBinding, MaterialBindingKind};

fn compact(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// Position (`file:line:column` + snippet) of byte `offset` in `source`.
fn location(source: &str, file: &str, offset: usize) -> SourceLocation {
    let offset = offset.min(source.len());
    let before = &source[..offset];
    let line = before.matches('\n').count() as u32 + 1;
    let line_start = before.rfind('\n').map_or(0, |p| p + 1);
    let column = source[line_start..offset].chars().count() as u32 + 1;
    let snippet = source[line_start..]
        .lines()
        .next()
        .unwrap_or("")
        .to_string();
    SourceLocation {
        file: file.to_string(),
        line,
        column: Some(column),
        snippet: Some(snippet),
    }
}

/// `source` with comments (`//` and `/* */`) replaced by spaces (offsets preserved).
fn strip_comments(source: &str) -> String {
    let b = source.as_bytes();
    let mut out = b.to_vec();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'/' && b.get(i + 1) == Some(&b'/') {
            while i < b.len() && b[i] != b'\n' {
                out[i] = b' ';
                i += 1;
            }
        } else if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
            while i < b.len() && !(b[i] == b'*' && b.get(i + 1) == Some(&b'/')) {
                if b[i] != b'\n' {
                    out[i] = b' ';
                }
                i += 1;
            }
            for _ in 0..2 {
                if i < b.len() {
                    out[i] = b' ';
                    i += 1;
                }
            }
        } else {
            i += 1;
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| source.to_string())
}

/// A flattened import: full path and local name.
struct FlatImport {
    path: Vec<String>,
    local: String,
}

fn flatten_imports(unit: &TranslationUnit) -> Vec<FlatImport> {
    fn walk(prefix: Vec<String>, content: &ImportContent, out: &mut Vec<FlatImport>) {
        match content {
            ImportContent::Item(item) => {
                let mut path = prefix;
                path.push(item.ident.name().to_string());
                let local = item
                    .rename
                    .as_ref()
                    .map(|r| r.name().to_string())
                    .unwrap_or_else(|| path.last().cloned().unwrap_or_default());
                out.push(FlatImport { path, local });
            }
            ImportContent::Collection(items) => {
                for i in items {
                    let mut p = prefix.clone();
                    p.extend(i.path.iter().cloned());
                    walk(p, &i.content, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    for imp in &unit.imports {
        let mut prefix = Vec::new();
        if let Some(path) = &imp.path {
            match &path.origin {
                PathOrigin::Absolute => prefix.push("package".to_string()),
                PathOrigin::Relative(n) => prefix.extend((0..*n).map(|_| "super".to_string())),
                PathOrigin::Package(p) => prefix.push(p.clone()),
            }
            prefix.extend(path.components.iter().cloned());
        }
        walk(prefix, &imp.content, &mut out);
    }
    out
}

/// `u32` of a `@group`/`@binding` expression (`3`, `3u`, `constants::MATERIAL_BIND_GROUP`).
fn attr_u32(expr: &str) -> Option<u32> {
    let e = compact(expr);
    if e.ends_with("MATERIAL_BIND_GROUP") {
        return Some(MATERIAL_BIND_GROUP);
    }
    e.trim_end_matches(['u', 'i']).parse().ok()
}

fn expected_desc(b: &MaterialBinding) -> String {
    match &b.kind {
        MaterialBindingKind::Uniform => format!("var<uniform> {}: {}", b.name, b.wgsl_type),
        MaterialBindingKind::Texture { dim } => format!("var {}: texture_{dim}<f32>", b.name),
        MaterialBindingKind::Sampler => format!("var {}: sampler", b.name),
        MaterialBindingKind::StorageRead if b.wgsl_type.is_empty() => {
            format!("var<storage, read> {}", b.name)
        }
        MaterialBindingKind::StorageRead => {
            format!("var<storage, read> {}: array<{}>", b.name, b.wgsl_type)
        }
        MaterialBindingKind::StorageTexture { format, dim } => {
            format!("var {}: texture_storage_{dim}<{format}, read>", b.name)
        }
    }
}

/// What a hand-written `var` declares, compared with the generated binding. `None` = compatible.
fn binding_problem(
    b: &MaterialBinding,
    name: &str,
    space: Option<(AddressSpace, Option<AccessMode>)>,
    ty: &str,
) -> Option<String> {
    let kind_ok = match (&b.kind, space) {
        (MaterialBindingKind::Uniform, Some((AddressSpace::Uniform, _))) => true,
        (MaterialBindingKind::StorageRead, Some((AddressSpace::Storage, access))) => {
            if matches!(access, Some(AccessMode::ReadWrite | AccessMode::Write)) {
                return Some(
                    "materials only read storage (`var<storage, read>`); write the buffer in a kernel"
                        .into(),
                );
            }
            true
        }
        (
            MaterialBindingKind::Texture { .. }
            | MaterialBindingKind::Sampler
            | MaterialBindingKind::StorageTexture { .. },
            None,
        ) => true,
        _ => false,
    };
    if !kind_ok {
        return Some("different resource kind".into());
    }
    let type_ok = match &b.kind {
        MaterialBindingKind::Uniform => b.wgsl_type.is_empty() || ty == compact(&b.wgsl_type),
        MaterialBindingKind::StorageRead => {
            b.wgsl_type.is_empty() || ty == format!("array<{}>", compact(&b.wgsl_type))
        }
        MaterialBindingKind::Texture { dim } => ty.starts_with(&format!("texture_{dim}<")),
        MaterialBindingKind::Sampler => ty == "sampler",
        MaterialBindingKind::StorageTexture { format, dim } => {
            ty == format!("texture_storage_{dim}<{format},read>")
        }
    };
    if !type_ok {
        return Some(format!("different type `{ty}`"));
    }
    if name != b.name {
        return Some(format!("name `{name}` differs from `{}`", b.name));
    }
    None
}

/// Validates the user module `source` (file `file`) of material `material` against the
/// generated layout (`bindings` + `globals`, the names of the `MaterialGlobals` from
/// `globals(..)` in order, at bindings 110..). Returns the diagnostics (empty = ok). A module
/// that cannot be parsed returns nothing: the syntax error belongs to Bevy's compiler, with file
/// and line.
pub fn validate_user_module(
    source: &str,
    file: &str,
    material: &str,
    bindings: &[MaterialBinding],
    globals: &[&str],
) -> Vec<ShaderDiagnostic> {
    let Ok(unit) = TranslationUnit::from_str(source) else {
        return Vec::new();
    };
    let code = strip_comments(source);
    let module = format!("prism_generated::{material}");
    let mut layout: Vec<MaterialBinding> = bindings.to_vec();
    for (i, g) in globals.iter().enumerate() {
        layout.push(MaterialBinding {
            name: (*g).to_string(),
            binding: crate::GLOBALS_FIRST_BINDING + i as u32,
            kind: MaterialBindingKind::StorageRead,
            wgsl_type: String::new(),
            structs: Vec::new(),
        });
    }
    let mut out = Vec::new();
    let diag = |msg: String, offset: usize| {
        ShaderDiagnostic::error(msg)
            .with_code(BINDING_MISMATCH)
            .with_location(Some(location(source, file, offset)))
    };

    // 1. Hand-written bindings.
    for decl in &unit.global_declarations {
        let GlobalDeclaration::Declaration(d) = &**decl else {
            continue;
        };
        let DeclarationKind::Var(space) = d.kind else {
            continue;
        };
        let mut group = None;
        let mut binding = None;
        for a in &d.attributes {
            match &**a {
                Attribute::Group(e) => group = Some(e.to_string()),
                Attribute::Binding(e) => binding = Some(e.to_string()),
                _ => {}
            }
        }
        let (Some(group), Some(binding)) = (group, binding) else {
            continue;
        };
        let name = d.ident.name().to_string();
        let ty =
            d.ty.as_ref()
                .map(|t| compact(&t.to_string()))
                .unwrap_or_default();
        let offset = decl.span().start;
        let import_help = format!(
            "do not declare the material's bindings by hand: `import {module};` and use \
             `{material}::<field>`"
        );
        if let Some(g) = attr_u32(&group)
            && g != MATERIAL_BIND_GROUP
        {
            out.push(
                diag(
                    format!(
                        "binding `{name}` is in @group({g}), but the material group is \
                         @group({MATERIAL_BIND_GROUP}) (`constants::MATERIAL_BIND_GROUP`); \
                         groups 0–2 belong to Bevy"
                    ),
                    offset,
                )
                .with_help(import_help),
            );
            continue;
        }
        let Some(slot) = attr_u32(&binding) else {
            continue;
        };
        match layout.iter().find(|b| b.binding == slot) {
            None => {
                let mut d = diag(
                    format!(
                        "the shader declares `{name}` at @binding({slot}), which material \
                         `{material}` does not have"
                    ),
                    offset,
                );
                if let Some(s) = did_you_mean(&name, layout.iter().map(|b| b.name.as_str())) {
                    let b = layout.iter().find(|b| b.name == s).expect("candidate");
                    d = d.with_help(format!(
                        "did you mean `{s}` (@binding({}))? {import_help}",
                        b.binding
                    ));
                } else {
                    d = d.with_help(format!(
                        "declare the field in the material struct (`#[param]`, `#[texture]`, \
                         `#[storage(read)]`, ..) or {import_help}"
                    ));
                }
                out.push(d);
            }
            Some(b) => {
                if let Some(problem) = binding_problem(b, &name, space, &ty) {
                    out.push(
                        diag(
                            format!(
                                "mismatch in binding @binding({slot}) of material \
                                 `{material}`: {problem}"
                            ),
                            offset,
                        )
                        .with_label(format!("the shader declares `{name}: {ty}`"))
                        .with_note(format!("the material generates `{}`", expected_desc(b)))
                        .with_help(import_help),
                    );
                }
            }
        }
    }

    // 2. Imports: undeclared globals and nonexistent items of the generated module.
    let generated: Vec<String> = {
        let mut v: Vec<String> = layout.iter().map(|b| b.name.clone()).collect();
        v.extend(
            bindings
                .iter()
                .flat_map(|b| &b.structs)
                .filter(|s| s.module.is_none())
                .map(|s| s.name.to_string()),
        );
        if bindings
            .iter()
            .any(|b| b.binding == crate::instance::INSTANCE_BINDING)
        {
            v.push("instance_at".into());
        }
        v
    };
    let mut aliases: Vec<String> = Vec::new();
    for imp in flatten_imports(&unit) {
        let p: Vec<&str> = imp.path.iter().map(String::as_str).collect();
        let offset = imp
            .path
            .last()
            .and_then(|last| {
                code.match_indices("import")
                    .find(|(i, _)| {
                        code[*i..]
                            .split(';')
                            .next()
                            .is_some_and(|s| s.contains(last))
                    })
                    .map(|(i, _)| i)
            })
            .unwrap_or(0);
        match p.as_slice() {
            ["bevy_prism", "globals", g, ..] if !globals.contains(g) => {
                let ty: String = g
                    .split('_')
                    .map(|w| {
                        let mut c = w.chars();
                        c.next()
                            .map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
                            .unwrap_or_default()
                    })
                    .collect();
                out.push(
                    diag(
                        format!(
                            "the shader imports `bevy_prism::globals::{g}`, but material \
                             `{material}` does not declare those globals: the binding would not \
                             be in the pipeline layout"
                        ),
                        offset,
                    )
                    .with_help(format!(
                        "add `globals({ty})` (the type with `#[derive(MaterialGlobals)]`) to \
                         `#[material(..)]`"
                    )),
                );
            }
            ["prism_generated", m] if *m == material => aliases.push(imp.local.clone()),
            ["prism_generated", m, item]
                if *m == material && !generated.iter().any(|g| g == item) =>
            {
                out.push(unknown_item(
                    diag(format!("`{module}` does not declare `{item}`"), offset),
                    item,
                    &generated,
                ));
            }
            _ => {}
        }
    }

    // 3. `alias::item` / `prism_generated::<name>::item` in the code.
    let mut prefixes: Vec<String> = aliases.iter().map(|a| format!("{a}::")).collect();
    prefixes.push(format!("{module}::"));
    let is_id = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut reported: Vec<String> = Vec::new();
    for prefix in &prefixes {
        let mut from = 0;
        while let Some(p) = code[from..].find(prefix.as_str()) {
            let at = from + p;
            from = at + prefix.len();
            if code[..at]
                .chars()
                .last()
                .is_some_and(|c| is_id(c) || c == ':')
            {
                continue;
            }
            let rest = &code[from..];
            let item: String = rest.chars().take_while(|c| is_id(*c)).collect();
            if item.is_empty() || rest[item.len()..].starts_with("::") {
                continue;
            }
            // prism-aov.39: `params.field` / `buf[i].field` with a field the struct does not have.
            if let Some(b) = layout.iter().find(|b| b.name == item) {
                if let (Some((ty, fields)), Some((field, at))) = (
                    binding_struct_fields(b),
                    accessed_field(&rest[item.len()..]),
                ) && !fields.is_empty()
                    && !fields.contains(&field)
                {
                    let offset = from + item.len() + at;
                    let key = format!("{item}.{field}");
                    if !reported.contains(&key) {
                        reported.push(key);
                        let mut d = diag(
                            format!(
                                "`{material}::{item}` is a `{ty}`, which has no field `{field}`"
                            ),
                            offset,
                        )
                        .with_note(format!("the fields of `{ty}`: {}", fields.join(", ")));
                        if let Some(s) = did_you_mean(&field, fields.iter().map(String::as_str)) {
                            d = d.with_help(format!("did you mean `{s}`?"));
                        } else if b.kind == MaterialBindingKind::Uniform {
                            d = d.with_help(
                                "the fields of `params` are the material's `#[param]` fields (in \
                                 snake_case, as in Rust)",
                            );
                        }
                        out.push(d);
                    }
                }
                continue;
            }
            if generated.contains(&item) || reported.contains(&item) {
                continue;
            }
            // The `import` line was already handled above.
            let line_start = code[..at].rfind('\n').map_or(0, |i| i + 1);
            if code[line_start..at].trim_start().starts_with("import") {
                continue;
            }
            reported.push(item.clone());
            out.push(unknown_item(
                diag(format!("`{module}` does not declare `{item}`"), from),
                &item,
                &generated,
            ));
        }
    }
    out
}

/// The fields of `struct Name { .. }` (the declaration of a [`StructDef`](prism_gpu::StructDef)),
/// without the attributes (`@align`, `@size`).
fn struct_fields(source: &str) -> Vec<String> {
    let (Some(open), Some(close)) = (source.find('{'), source.rfind('}')) else {
        return Vec::new();
    };
    let body = strip_comments(&source[open + 1..close]);
    body.split([',', ';'])
        .filter_map(|part| {
            let mut p = part.trim();
            // Attributes: `@name` or `@name(..)`.
            while let Some(rest) = p.strip_prefix('@') {
                let name_end = rest
                    .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                    .unwrap_or(rest.len());
                let mut after = rest[name_end..].trim_start();
                if after.starts_with('(') {
                    after = after.find(')').map_or("", |e| &after[e + 1..]);
                }
                p = after.trim_start();
            }
            let name = p.split(':').next()?.trim();
            (!name.is_empty() && p.contains(':')).then(|| name.to_string())
        })
        .collect()
}

/// The fields of the `wgsl_type` struct (a uniform's type, or a storage's element) of binding
/// `b`, if it is a known struct.
fn binding_struct_fields(b: &MaterialBinding) -> Option<(String, Vec<String>)> {
    let ty = compact(&b.wgsl_type);
    let def = b.structs.iter().find(|s| s.name == ty)?;
    Some((def.name.to_string(), struct_fields(&def.source)))
}

/// The field accessed after `item` in `rest` (`.field` or `[..].field`): `(field, offset of the
/// field in rest)`.
fn accessed_field(rest: &str) -> Option<(String, usize)> {
    let is_id = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut i = 0;
    let b = rest.as_bytes();
    // `[..]` (balanced), whitespace allowed.
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    if b.get(i) == Some(&b'[') {
        let mut depth = 0;
        while i < b.len() {
            match b[i] {
                b'[' => depth += 1,
                b']' => {
                    depth -= 1;
                    if depth == 0 {
                        i += 1;
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
    }
    if b.get(i) != Some(&b'.') {
        return None;
    }
    i += 1;
    while i < b.len() && b[i].is_ascii_whitespace() {
        i += 1;
    }
    let field: String = rest[i..].chars().take_while(|c| is_id(*c)).collect();
    (!field.is_empty()).then_some((field, i))
}

fn unknown_item(d: ShaderDiagnostic, item: &str, generated: &[String]) -> ShaderDiagnostic {
    match did_you_mean(item, generated.iter().map(String::as_str)) {
        Some(s) => d.with_help(format!("did you mean `{s}`?")),
        None => d.with_note(format!(
            "the generated module declares: {}",
            generated.join(", ")
        )),
    }
}

/// Normalized WGSL type of a signature (`vec3f` → `vec3<f32>`, `light::LightInput` →
/// `LightInput`).
fn signature_type(ty: &str) -> String {
    let t = compact(ty);
    let t = match t.as_str() {
        "vec3f" => "vec3<f32>".to_string(),
        _ => t,
    };
    if t.contains('<') {
        t
    } else {
        t.rsplit("::").next().unwrap_or(&t).to_string()
    }
}

/// `light@1` signatures (`docs/surface-contract.md` §7) in the user module of a
/// `model = Custom` material: `fn light(l: LightInput, s: Surface) -> vec3<f32>` (required) and
/// `fn ambient(a: AmbientInput, s: Surface) -> vec3<f32>` (optional). Errors with `file:line`
/// (code `prism::light`). A module that cannot be parsed returns nothing (the syntax error
/// belongs to the compiler).
///
/// ```
/// use prism_material::codegen::validate::validate_light_functions;
///
/// let src = "fn surface(in: SurfaceInput) -> Surface { return default_surface(); }\n\
///            fn light(l: LightInput) -> vec3<f32> { return l.radiance; }";
/// let d = validate_light_functions(src, "materials/toon.wesl", "toon");
/// assert_eq!(d.len(), 1);
/// assert_eq!(d[0].line, Some(2));
/// assert!(d[0].message.contains("fn light(l: LightInput, s: Surface) -> vec3<f32>"));
/// ```
pub fn validate_light_functions(source: &str, file: &str, material: &str) -> Vec<ShaderDiagnostic> {
    let Ok(unit) = TranslationUnit::from_str(source) else {
        return Vec::new();
    };
    let code = strip_comments(source);
    let diag = |msg: String, offset: usize| {
        ShaderDiagnostic::error(msg)
            .with_code(LIGHT_SIGNATURE)
            .with_location(Some(location(source, file, offset)))
    };
    let mut out = Vec::new();
    let mut found_light = false;
    let mut fn_names: Vec<String> = Vec::new();
    for decl in &unit.global_declarations {
        let GlobalDeclaration::Function(f) = &**decl else {
            continue;
        };
        let name = f.ident.name().to_string();
        fn_names.push(name.clone());
        let (expected_params, input): (&[&str], &str) = match name.as_str() {
            "light" => (&["LightInput", "Surface"], "l: LightInput"),
            "ambient" => (&["AmbientInput", "Surface"], "a: AmbientInput"),
            _ => continue,
        };
        found_light |= name == "light";
        let params: Vec<String> = f
            .parameters
            .iter()
            .map(|p| signature_type(&p.ty.to_string()))
            .collect();
        let ret = f
            .return_type
            .as_ref()
            .map(|t| signature_type(&t.to_string()))
            .unwrap_or_else(|| "()".into());
        if params == expected_params && ret == "vec3<f32>" {
            continue;
        }
        // The declaration span starts at the attributes; point at the `fn`.
        let start = decl.span().start;
        let offset = code[start..].find("fn").map_or(start, |p| start + p);
        let expected = format!("fn {name}({input}, s: Surface) -> vec3<f32>");
        let found = format!("fn {name}({}) -> {ret}", params.join(", "));
        out.push(
            diag(
                format!(
                    "`fn {name}` of material `{material}` (model = Custom) has the wrong \
                     signature: light@1 expects `{expected}`"
                ),
                offset,
            )
            .with_label(format!("the shader declares `{found}`"))
            .with_help(format!(
                "`{expected}` (import `bevy_prism::light::{{LightInput, AmbientInput}}` and \
                 `bevy_prism::surface::Surface`)"
            )),
        );
    }
    if !found_light {
        let offset = code.find("fn surface").unwrap_or(0);
        let mut d = diag(
            format!(
                "material `{material}` has model = Custom, but the module does not declare \
                 `fn light(l: LightInput, s: Surface) -> vec3<f32>` (required)"
            ),
            offset,
        );
        if let Some(s) = did_you_mean("light", fn_names.iter().map(String::as_str)) {
            d = d.with_help(format!("did you mean `{s}`? rename it to `light`"));
        } else {
            d = d.with_help(
                "declare `fn light(l: LightInput, s: Surface) -> vec3<f32>` (for example, \
                 `return bevy_prism::light_std::standard(l, s);`)",
            );
        }
        out.push(d);
    }
    out
}

/// Code of the `light@1` signature diagnostics.
pub const LIGHT_SIGNATURE: &str = "prism::light";

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::math::Vec4;

    fn layout() -> Vec<MaterialBinding> {
        let mut b = vec![MaterialBinding::uniform::<Vec4>("params", 0)];
        b.extend(MaterialBinding::texture("albedo", 1, "2d"));
        b.push(MaterialBinding::storage::<u32>("cells", 3));
        b
    }

    const SURF: &str = "fn surface(in: SurfaceInput) -> Surface { return default_surface(); }";

    #[test]
    fn light_signatures() {
        let ok = format!(
            "{SURF}\nfn light(l: LightInput, s: Surface) -> vec3<f32> {{ return l.radiance; }}\n\
             fn ambient(a: light::AmbientInput, s: Surface) -> vec3f {{ return vec3(0.0); }}"
        );
        assert!(validate_light_functions(&ok, "m.wesl", "m").is_empty());
        // No light: error with "did you mean".
        let missing = format!(
            "{SURF}\nfn lights(l: LightInput, s: Surface) -> vec3<f32> {{ return l.radiance; }}"
        );
        let d = validate_light_functions(&missing, "m.wesl", "m");
        assert_eq!(d.len(), 1);
        assert!(d[0].help.join(" ").contains("`lights`"), "{d:?}");
        // Wrong return type, on the fn's line.
        let bad = format!(
            "{SURF}\n\n// comment\n@must_use\nfn light(l: LightInput, s: Surface) -> vec4<f32> {{ return vec4(0.0); }}"
        );
        let d = validate_light_functions(&bad, "m.wesl", "m");
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].line, Some(5));
        assert_eq!(d[0].code.as_deref(), Some(LIGHT_SIGNATURE));
        // ambient with wrong parameters.
        let bad = format!(
            "{SURF}\nfn light(l: LightInput, s: Surface) -> vec3<f32> {{ return l.radiance; }}\n\
             fn ambient(a: AmbientInput) -> vec3<f32> {{ return vec3(0.0); }}"
        );
        let d = validate_light_functions(&bad, "m.wesl", "m");
        assert_eq!(d.len(), 1);
        assert_eq!(d[0].line, Some(3));
    }

    #[test]
    fn generated_usage_is_clean() {
        let src = format!(
            "import bevy_prism::surface::{{SurfaceInput, Surface, default_surface}};
import prism_generated::rock;
import bevy_prism::globals::weather::weather;
// rock::does_not_exist in a comment does not count
fn f() -> f32 {{ return rock::params.x + f32(rock::cells[0]) + weather.wind; }}
{SURF}"
        );
        let d = validate_user_module(&src, "materials/rock.wesl", "rock", &layout(), &["weather"]);
        assert!(d.is_empty(), "{d:?}");
        // Hand-written bindings identical to the generated ones are accepted too.
        let src = format!(
            "@group(3) @binding(1) var albedo: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var<storage, read> cells: array<u32>;
{SURF}"
        );
        let d = validate_user_module(&src, "materials/rock.wesl", "rock", &layout(), &[]);
        assert!(d.is_empty(), "{d:?}");
    }

    #[test]
    fn wrong_hand_written_bindings_point_to_the_line() {
        let src = format!(
            "import prism_generated::rock;

@group(3) @binding(1) var albedo: texture_3d<f32>;
@group(3) @binding(3) var<storage, read> cels: array<u32>;
@group(3) @binding(3) var<storage, read> cells: array<f32>;
@group(3) @binding(9) var albdo: texture_2d<f32>;
@group(2) @binding(0) var<uniform> params: vec4<f32>;
@group(3) @binding(3) var<storage, read_write> cells: array<u32>;
{SURF}"
        );
        let d = validate_user_module(&src, "materials/rock.wesl", "rock", &layout(), &[]);
        let lines: Vec<u32> = d.iter().map(|d| d.line.unwrap()).collect();
        assert_eq!(lines, [3, 4, 5, 6, 7, 8], "{d:#?}");
        for x in &d {
            assert_eq!(x.file.as_deref(), Some("materials/rock.wesl"));
            assert_eq!(x.code.as_deref(), Some(BINDING_MISMATCH));
        }
        assert!(d[0].message.contains("type `texture_3d<f32>`"), "{}", d[0]);
        assert!(d[1].message.contains("name `cels`"), "{}", d[1]);
        assert!(d[2].message.contains("array<f32>"), "{}", d[2]);
        assert!(d[2].notes[0].contains("array<u32>"), "{}", d[2]);
        assert!(d[3].help[0].contains("`albedo`"), "{}", d[3]);
        assert!(d[4].message.contains("@group(2)"), "{}", d[4]);
        assert!(d[5].message.contains("only read"), "{}", d[5]);
        // The rustc format, with file:line.
        let text = d[0].to_string();
        assert!(text.contains("materials/rock.wesl:3:1"), "{text}");
    }

    #[test]
    fn unknown_struct_fields_point_to_the_line() {
        use prism_gpu::gpu_type;
        #[gpu_type(auto_pad)]
        #[derive(Clone, Copy, Default)]
        struct RockParams {
            roughness: f32,
            wetness: f32,
            tint: bevy::math::Vec4,
        }
        #[gpu_type(auto_pad)]
        #[derive(Clone, Copy, Default)]
        struct Pebble {
            position: bevy::math::Vec3,
            size: f32,
        }
        let _ = (RockParams::default(), Pebble::default());
        let layout = vec![
            MaterialBinding::uniform::<RockParams>("params", 0),
            MaterialBinding::storage::<Pebble>("pebbles", 1),
        ];
        let src = format!(
            "import prism_generated::rock;
fn f(i: u32) -> f32 {{
    let ok = rock::params.roughness + rock::params.tint.x + rock::pebbles[i].size;
    let a = rock::params.wetnes;
    let b = rock::pebbles[min(i, 3u)].sise + rock::params.colour.x;
    return ok + a + b;
}}
{SURF}"
        );
        let d = validate_user_module(&src, "materials/rock.wesl", "rock", &layout, &[]);
        let lines: Vec<u32> = d.iter().map(|d| d.line.unwrap()).collect();
        assert_eq!(lines, [4, 5, 5], "{d:#?}");
        assert!(d[0].message.contains("has no field `wetnes`"), "{}", d[0]);
        assert!(d[0].help[0].contains("`wetness`"), "{}", d[0]);
        assert!(
            d[0].notes[0].contains("roughness, wetness, tint"),
            "{}",
            d[0]
        );
        assert!(d[1].message.contains("`Pebble`"), "{}", d[1]);
        assert!(d[1].help[0].contains("`size`"), "{}", d[1]);
        assert!(d[2].message.contains("`colour`"), "{}", d[2]);
        let text = d[0].to_string();
        assert!(text.contains("materials/rock.wesl:4:26"), "{text}");
    }

    #[test]
    fn unknown_items_and_globals() {
        let src = format!(
            "import prism_generated::rock;
import bevy_prism::globals::weather::weather;
fn f() -> vec4<f32> {{
    return rock::parms.x * textureSample(rock::albedo, rock::albedo_sampler, vec2(0.0));
}}
{SURF}"
        );
        let d = validate_user_module(&src, "materials/rock.wesl", "rock", &layout(), &[]);
        assert_eq!(d.len(), 2, "{d:#?}");
        assert_eq!(d[0].line, Some(2));
        assert!(d[0].help[0].contains("globals(Weather)"), "{}", d[0]);
        assert_eq!(d[1].line, Some(4));
        assert!(d[1].message.contains("`parms`"), "{}", d[1]);
        assert!(d[1].help[0].contains("`params`"), "{}", d[1]);
    }
}
