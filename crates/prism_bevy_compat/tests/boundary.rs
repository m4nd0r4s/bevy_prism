//! Bevy access boundary (`docs/phase-1-design.md` §0): only `prism_bevy_compat` may import
//! Bevy's internal or unstable modules. This test scans `crates/*/src/**/*.rs` of the other
//! crates and fails if it finds a forbidden path outside the allowlist.

use std::path::{Path, PathBuf};

/// Path prefixes forbidden outside `prism_bevy_compat`.
const FORBIDDEN: &[&str] = &[
    "bevy::render::render_resource",
    "bevy::render::renderer",
    "bevy::render::render_asset",
    "bevy::render::storage",
    "bevy::render::texture",
    "bevy::render::gpu_readback",
    "bevy::render::error_handler",
    "bevy::render::settings",
    "bevy::render::pipelined_rendering",
    "bevy::core_pipeline::schedule",
    "bevy::shader::ShaderResolver",
    // Phase 3 (docs/phase-3-design.md §1): material pipeline internals.
    "bevy::pbr::MaterialPipeline",
    "bevy::pbr::MaterialPipelineKey",
    "bevy::pbr::MeshPipelineKey",
    "bevy::pbr::StandardMaterialFlags",
    "bevy::render::gpu_component_array_buffer",
    // Phase 4 (docs/phase-4-design.md §1): type-erased material, pre-warm, glTF internals, overlay.
    "bevy::pbr::SpecializedMaterialPipelineCache",
    "bevy::pbr::SpecializedPrepassMaterialPipelineCache",
    "bevy::pbr::SpecializedShadowMaterialPipelineCache",
    "bevy::pbr::PreparedMaterial",
    "bevy::pbr::base_specialize",
    "bevy::pbr::prepass_specialize",
    "bevy::pbr::MaterialFragmentShader",
    "bevy::pbr::MaterialVertexShader",
    "bevy::pbr::DrawMaterial",
    "bevy::pbr::ViewKeyCache",
    "bevy::material::MaterialProperties",
    "bevy::material::key",
    "bevy::render::erased_render_asset",
    "bevy::render::material_bind_groups",
    "bevy::render::camera::DirtySpecializations",
    "bevy::gltf::extensions",
    "bevy::dev_tools::render_debug",
    // Phase 5 (docs/phase-5-design.md §1): post-processing executor.
    "bevy::core_pipeline::FullscreenShader",
    "bevy::core_pipeline::prepass::ViewPrepassTextures",
    "bevy::core_pipeline::tonemapping::tonemapping",
    "bevy::render::view::ViewTarget",
    "bevy::render::view::ViewUniforms",
    "bevy::render::view::ViewUniformOffset",
    "bevy::render::view::ViewDepthStencilTexture",
    "bevy::render::globals",
    "bevy::post_process::bloom::bloom",
    // Phase 5 (docs/phase-5-design.md §1): 2D material and sprite (the `Sprite`,
    // `SpriteMaterial`, `Mesh2d`, `MeshMaterial2d` and `Camera2d` components remain free).
    "bevy::sprite_render::Material2d",
    "bevy::sprite_render::Material2dKey",
    "bevy::sprite_render::Material2dPipeline",
    "bevy::sprite_render::Material2dPlugin",
    "bevy::sprite_render::MaterialExtension2d",
    "bevy::sprite_render::AlphaMode2d",
    "bevy::sprite_render::SpriteMaterialPlugin",
    "bevy::core_pipeline::core_2d::Opaque2d",
    // v0.5.1 (prism-0cz.43): type-erased 2D material.
    "bevy::sprite_render::PreparedMaterial2d",
    "bevy::sprite_render::RenderMaterial2dInstances",
    "bevy::sprite_render::Material2dVertexShader",
    "bevy::sprite_render::Material2dFragmentShader",
    "bevy::sprite_render::Mesh2dPipelineKey",
    "bevy::core_pipeline::core_2d::AlphaMask2d",
    "bevy::core_pipeline::core_2d::Transparent2d",
];

/// Bevy WESL packages that only `prism_bevy_compat`'s WESL may import or reference.
const FORBIDDEN_WESL: &[&str] = &["bevy_pbr::", "bevy_core_pipeline::", "bevy_sprite_render::"];

/// Explicit exceptions: `(relative file path, forbidden prefix)`.
const ALLOWLIST: &[(&str, &str)] = &[];

/// Expands a `use` tree (without `use` and `;`) into full paths.
fn expand_use_tree(tree: &str) -> Vec<String> {
    let tree: String = tree.chars().filter(|c| !c.is_whitespace()).collect();
    let mut out = Vec::new();
    expand(&tree, "", &mut out);
    out
}

fn expand(tree: &str, prefix: &str, out: &mut Vec<String>) {
    let join = |p: &str, s: &str| {
        if p.is_empty() {
            s.to_string()
        } else {
            format!("{p}::{s}")
        }
    };
    match tree.find('{') {
        None => out.push(join(prefix, tree.trim_end_matches("::"))),
        Some(open) => {
            let head = tree[..open].trim_end_matches("::");
            let inner = &tree[open + 1..tree.rfind('}').unwrap_or(tree.len())];
            let new_prefix = join(prefix, head);
            for part in split_top_level(inner) {
                if !part.is_empty() {
                    expand(part, &new_prefix, out);
                }
            }
        }
    }
}

fn split_top_level(s: &str) -> Vec<&str> {
    let (mut depth, mut start, mut parts) = (0i32, 0usize, Vec::new());
    for (i, c) in s.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&s[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

/// Paths mentioned in a file: expanded `use` trees + inline `bevy::..` paths.
fn paths_in_source(src: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let code: Vec<(usize, &str)> = src
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim_start().starts_with("//"))
        .collect();
    // Join lines so multi-line `use` can be read.
    let mut i = 0;
    while i < code.len() {
        let (lineno, line) = code[i];
        let t = line.trim_start();
        let use_pos = t.find("use ").filter(|&p| {
            t[..p].trim().is_empty() || t[..p].trim() == "pub" || t[..p].trim().starts_with("pub(")
        });
        if let Some(p) = use_pos {
            let mut stmt = t[p + 4..].to_string();
            while !stmt.contains(';') && i + 1 < code.len() {
                i += 1;
                stmt.push_str(code[i].1);
            }
            let stmt = stmt.split(';').next().unwrap_or_default();
            let stmt = stmt.trim_start_matches("::");
            for path in expand_use_tree(stmt) {
                out.push((lineno + 1, path));
            }
        } else {
            let mut rest = line;
            while let Some(p) = rest.find("bevy::") {
                let tail = &rest[p..];
                let end = tail
                    .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == ':'))
                    .unwrap_or(tail.len());
                out.push((lineno + 1, tail[..end].to_string()));
                rest = &tail[end..];
            }
        }
        i += 1;
    }
    out
}

fn files_with(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        let name = p
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if p.is_dir() {
            files_with(&p, exts, out);
        } else if exts.iter().any(|x| name.ends_with(x)) {
            out.push(p);
        }
    }
}

/// Lines (1-based) of a WESL file that mention a forbidden package outside comments.
fn forbidden_wesl_lines(src: &str) -> Vec<(usize, String)> {
    src.lines()
        .enumerate()
        .filter_map(|(i, l)| {
            let code = l.split("//").next().unwrap_or_default();
            FORBIDDEN_WESL
                .iter()
                .find(|f| code.contains(*f))
                .map(|f| (i + 1, f.to_string()))
        })
        .collect()
}

#[test]
fn detects_forbidden_wesl() {
    let src = "// import bevy_pbr::x;\nimport bevy_prism::surface;\nimport bevy_pbr::render::pbr_types;\nlet a = bevy_core_pipeline::oit::draw::oit_draw(p, c); // x\n";
    let got: Vec<usize> = forbidden_wesl_lines(src)
        .into_iter()
        .map(|(l, _)| l)
        .collect();
    assert_eq!(got, [3, 4]);
}

/// WESL outside compat (`src/`, `assets/`, `tests/` of each crate) doesn't import `bevy_pbr`,
/// `bevy_core_pipeline` or `bevy_sprite_render` (`docs/phase-3-design.md` §1, Phase 5 §1).
#[test]
fn no_bevy_pbr_wesl_outside_compat() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/");
    let mut violations = Vec::new();
    let mut scanned = 0;
    for krate in std::fs::read_dir(crates).expect("crates/").flatten() {
        if krate.file_name() == "prism_bevy_compat" {
            continue;
        }
        let mut files = Vec::new();
        for sub in ["src", "assets", "tests"] {
            files_with(
                &krate.path().join(sub),
                &[".wesl", ".wgsl", ".wesl.in"],
                &mut files,
            );
        }
        for file in files {
            scanned += 1;
            let src = std::fs::read_to_string(&file).unwrap_or_default();
            for (line, pkg) in forbidden_wesl_lines(&src) {
                let rel = file
                    .strip_prefix(crates)
                    .unwrap_or(&file)
                    .display()
                    .to_string();
                violations.push(format!(
                    "{rel}:{line}: `{pkg}` (only in prism_bevy_compat WESL)"
                ));
            }
        }
    }
    assert!(scanned > 0, "no WESL scanned in {crates:?}");
    assert!(
        violations.is_empty(),
        "WESL outside compat imports Bevy's PBR:\n{}",
        violations.join("\n")
    );
}

fn rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            rs_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn expand_use_tree_handles_nested_groups() {
    let got = expand_use_tree("bevy::{prelude::*, render::{render_resource::{A, B}, Render}}");
    assert_eq!(
        got,
        [
            "bevy::prelude::*",
            "bevy::render::render_resource::A",
            "bevy::render::render_resource::B",
            "bevy::render::Render",
        ]
    );
}

#[test]
fn detects_forbidden_paths() {
    let src = "use bevy::{\n  prelude::*,\n  render::renderer::RenderDevice,\n};\nfn f(_: bevy::render::gpu_readback::Readback) {}\n// use bevy::render::renderer::X;\n";
    let bad: Vec<String> = paths_in_source(src)
        .into_iter()
        .filter(|(_, p)| FORBIDDEN.iter().any(|f| p.starts_with(f)))
        .map(|(_, p)| p)
        .collect();
    assert_eq!(
        bad,
        [
            "bevy::render::renderer::RenderDevice",
            "bevy::render::gpu_readback::Readback"
        ]
    );
}

#[test]
fn no_low_level_bevy_imports_outside_compat() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/");
    let mut violations = Vec::new();
    let mut scanned = 0;
    let Ok(entries) = std::fs::read_dir(crates) else {
        panic!("could not read {crates:?}")
    };
    for krate in entries.flatten() {
        let name = krate.file_name().to_string_lossy().into_owned();
        if name == "prism_bevy_compat" {
            continue;
        }
        let mut files = Vec::new();
        rs_files(&krate.path().join("src"), &mut files);
        for file in files {
            scanned += 1;
            let rel = file
                .strip_prefix(crates)
                .unwrap_or(&file)
                .to_string_lossy()
                .replace('\\', "/");
            let src = std::fs::read_to_string(&file).unwrap_or_default();
            for (line, path) in paths_in_source(&src) {
                for f in FORBIDDEN {
                    let hit = path == *f || path.starts_with(&format!("{f}::"));
                    if hit && !ALLOWLIST.iter().any(|(af, ap)| *af == rel && ap == f) {
                        violations.push(format!("{rel}:{line}: `{path}` (use prism_bevy_compat)"));
                    }
                }
            }
        }
    }
    assert!(scanned > 0, "no file scanned in {crates:?}");
    assert!(
        violations.is_empty(),
        "low-level Bevy imports outside prism_bevy_compat:\n{}",
        violations.join("\n")
    );
}
