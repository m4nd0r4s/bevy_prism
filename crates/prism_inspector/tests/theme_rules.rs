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

/// The folders the color rule covers: the crate's sources, its tests and its examples (a fixture
/// with a literal would be the next place a color drifts from the theme).
fn covered() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for dir in ["src", "tests", "examples"] {
        rust_files(&root.join(dir), &mut files);
    }
    files
}

/// The constructors that put a literal color in the code: `Color::srgb(0.1, 0.2, 0.3)`, its `_u8`
/// and alpha forms, `hsl`, `hsv`, `rgb`, `linear_rgb`, `oklab` and `oklch`.
const LITERALS: [&str; 16] = [
    "Color::srgb(",
    "Color::srgba(",
    "Color::srgb_u8(",
    "Color::srgba_u8(",
    "Color::hsl(",
    "Color::hsla(",
    "Color::hsv(",
    "Color::hsva(",
    "Color::rgb(",
    "Color::rgba(",
    "Color::linear_rgb(",
    "Color::linear_rgba(",
    "Color::oklab(",
    "Color::oklaba(",
    "Color::oklch(",
    "Color::oklcha(",
];

/// Whether a line calls one of the [`LITERALS`] with a number as its first argument (a color
/// computed from data, `Color::hsl(hue, ..)` for a series, is not a theme color).
fn has_literal(line: &str) -> bool {
    LITERALS.iter().any(|l| {
        line.match_indices(l).any(|(i, _)| {
            line[i + l.len()..]
                .trim_start()
                .starts_with(|c: char| c.is_ascii_digit() || c == '-' || c == '.')
        })
    })
}

/// The detector finds a literal and leaves a computed color alone.
#[test]
fn the_detector_tells_a_literal_from_a_computed_color() {
    assert!(has_literal("let c = Color::srgb(0.1, 0.2, 0.3);"));
    assert!(has_literal("Color::srgb_u8(0xe6, 0xe9, 0xef)"));
    assert!(has_literal("Color::linear_rgba( 1.0, 0.0, 0.25, 1.0)"));
    assert!(!has_literal("Color::hsl(hue, 0.85, 0.5)"));
    assert!(!has_literal("Color::linear_rgba(c[0], c[1], c[2], 1.0)"));
    assert!(!has_literal("theme.color(token::SURFACE_BASE)"));
}

/// Every color is a token: the color constructors live in `theme/` only (and in this file, which
/// names them). The sources, the tests and the examples all read the palette.
#[test]
fn no_color_literal_outside_theme() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let theme = root.join("src/theme");
    let me = root.join("tests/theme_rules.rs");
    let mut hits = Vec::new();
    for file in covered() {
        if file.starts_with(&theme) || file == me {
            continue;
        }
        let text = fs::read_to_string(&file).expect("readable");
        for (n, line) in text.lines().enumerate() {
            if has_literal(line) {
                hits.push(format!("{}:{}: {}", file.display(), n + 1, line.trim()));
            }
        }
    }
    assert!(
        hits.is_empty(),
        "a color literal outside theme/ (use a token from `theme::token`, or `default_color`):\n{}",
        hits.join("\n")
    );
}

/// The grep covers the tests and the examples, not just the sources (so the rule above is not
/// passing because the folders were skipped).
#[test]
fn the_grep_covers_tests_and_examples() {
    let files = covered();
    for part in [
        "src/lib.rs",
        "tests/kit_number.rs",
        "examples/style_gallery.rs",
    ] {
        assert!(
            files.iter().any(|f| f.ends_with(part)),
            "{part} is not covered by the color rule"
        );
    }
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
