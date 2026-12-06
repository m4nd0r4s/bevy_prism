//! The rules of the design system that a grep can hold (`docs/ux-overhaul-proposal.md` §3.8.1 and
//! §7.2): no color literal outside `theme/`, no Feathers font or PNG icon of our own, and the
//! embedded fonts are the ones the Feathers widgets draw with.
//!
//!   cargo test -p prism_inspector --test theme_rules

use std::fs;
use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).expect("readable source folder") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn sources() -> Vec<PathBuf> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    files
}

/// Every color is a token: `Color::srgb`, `srgba` and `srgb_u8` live in `theme/` only (the
/// spikes under `src/spikes` included: they read the default palette).
#[test]
fn no_color_srgb_outside_theme() {
    let theme = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/theme");
    let mut hits = Vec::new();
    for file in sources() {
        if file.starts_with(&theme) {
            continue;
        }
        let text = fs::read_to_string(&file).expect("readable");
        for (n, line) in text.lines().enumerate() {
            if line.contains("Color::srgb") {
                hits.push(format!("{}:{}: {}", file.display(), n + 1, line.trim()));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "Color::srgb outside theme/ (use a token from `theme::token`):\n{}",
        hits.join("\n")
    );
}

/// The theme module is where the literals are, and there are many (so the rule above is not
/// passing because the grep found nothing).
#[test]
fn the_grep_sees_the_theme() {
    let colors =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/theme/colors.rs"))
            .expect("colors.rs");
    assert!(colors.contains("Color::srgb(1.0, 0.0, 1.0)"));
}

/// The fonts and chevrons of Feathers are replaced by ours (prism-az1.16): nothing in this crate
/// names a Fira font or builds its own text font from a Feathers path.
#[test]
fn no_fira_in_the_inspector() {
    let fonts = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/fonts");
    for file in sources() {
        if file.starts_with(&fonts) {
            continue;
        }
        let text = fs::read_to_string(&file).expect("readable");
        for (n, line) in text.lines().enumerate() {
            assert!(
                !line.contains("FiraSans")
                    && !line.contains("FiraMono")
                    && !line.contains("constants::fonts")
                    && !line.contains("constants::icons"),
                "{}:{}: {}",
                file.display(),
                n + 1,
                line.trim()
            );
        }
    }
}
