//! Dogfooding (`docs/phase-5-design.md` §1, §5.3): o `prism_vfx` só usa a API pública do Prism.
//! Nem o `Cargo.toml` nem o código (`src/**/*.rs`, testes) citam o `prism_bevy_compat`, e o WESL
//! da crate não importa módulos internos do Bevy.

use std::path::{Path, PathBuf};

const COMPAT: &str = "prism_bevy_compat";
const FORBIDDEN_WESL: &[&str] = &["bevy_pbr::", "bevy_core_pipeline::", "bevy_sprite_render::"];

fn files(dir: &Path, exts: &[&str], out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            files(&p, exts, out);
        } else if p
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| exts.contains(&x))
            || exts.iter().any(|x| p.to_string_lossy().ends_with(x))
        {
            out.push(p);
        }
    }
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn cargo_toml_has_no_compat() {
    let toml = std::fs::read_to_string(root().join("Cargo.toml")).unwrap();
    let deps: Vec<&str> = toml
        .lines()
        .filter(|l| !l.trim_start().starts_with('#'))
        .filter(|l| l.contains(COMPAT))
        .collect();
    assert!(deps.is_empty(), "prism_vfx depende da compat: {deps:?}");
}

#[test]
fn sources_do_not_use_compat() {
    let mut rs = Vec::new();
    files(&root().join("src"), &["rs"], &mut rs);
    files(&root().join("tests"), &["rs"], &mut rs);
    assert!(rs.len() > 3);
    let mut bad = Vec::new();
    for f in rs.iter().filter(|f| !f.ends_with("boundary.rs")) {
        let src = std::fs::read_to_string(f).unwrap();
        for (i, l) in src.lines().enumerate() {
            // Comentários e docs podem citar a compat (para dizer que não a usam).
            if l.split("//").next().unwrap_or("").contains(COMPAT) {
                bad.push(format!("{}:{}: {l}", f.display(), i + 1));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "uso da compat no prism_vfx:\n{}",
        bad.join("\n")
    );
}

#[test]
fn wesl_does_not_import_bevy_internals() {
    let mut w = Vec::new();
    files(&root().join("src"), &["wesl", ".wesl.in"], &mut w);
    files(&root().join("assets"), &["wesl"], &mut w);
    assert!(w.len() > 5);
    let mut bad = Vec::new();
    for f in &w {
        let src = std::fs::read_to_string(f).unwrap();
        for (i, l) in src.lines().enumerate() {
            let code = l.split("//").next().unwrap_or("");
            if FORBIDDEN_WESL.iter().any(|p| code.contains(p)) {
                bad.push(format!("{}:{}: {l}", f.display(), i + 1));
            }
        }
    }
    assert!(
        bad.is_empty(),
        "WESL com internals do Bevy:\n{}",
        bad.join("\n")
    );
}
