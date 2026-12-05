//! Shared by the tests of `prism_nodes`: text goldens (`PRISM_UPDATE_GOLDEN=1` rewrites them, as
//! it does for the image goldens of `prism_test`), the fixtures and the library.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use prism_nodes::{CompileOptions, Compiled, Graph, NodeLibrary, compile, parse};

pub mod library;

/// `tests/golden`.
pub fn golden_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden")
}

/// `true` with `PRISM_UPDATE_GOLDEN=1`.
pub fn update() -> bool {
    std::env::var("PRISM_UPDATE_GOLDEN").is_ok_and(|v| v == "1")
}

/// The text of `tests/golden/<rel>`.
pub fn read(rel: &str) -> String {
    let p = golden_dir().join(rel);
    fs::read_to_string(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// Compares `actual` with `tests/golden/<rel>`; with `PRISM_UPDATE_GOLDEN=1` writes it instead.
/// A missing golden fails (so a new one is never committed unreviewed).
pub fn assert_golden(rel: &str, actual: &str) {
    let p = golden_dir().join(rel);
    if update() {
        if fs::read_to_string(&p).ok().as_deref() != Some(actual) {
            fs::write(&p, actual).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
            println!("updated golden {rel}");
        }
        return;
    }
    let want = fs::read_to_string(&p).unwrap_or_else(|_| {
        panic!(
            "golden {rel} does not exist; run with PRISM_UPDATE_GOLDEN=1 to create it, then review it"
        )
    });
    if want != actual {
        let diff = want
            .lines()
            .zip(actual.lines())
            .enumerate()
            .find(|(_, (a, b))| a != b)
            .map(|(i, (a, b))| {
                format!(
                    "first difference at line {}:\n  golden: {a}\n  actual: {b}",
                    i + 1
                )
            })
            .unwrap_or_else(|| "the texts differ in length".into());
        panic!(
            "golden {rel} differs (PRISM_UPDATE_GOLDEN=1 rewrites it)\n{diff}\n--- actual ---\n{actual}"
        );
    }
}

/// The library the goldens compile against: the built-in libraries, scanned.
pub fn lib() -> NodeLibrary {
    library::scan(&library::all())
}

/// The graph of `tests/golden/<rel>`.
pub fn graph(rel: &str) -> Graph {
    parse(&read(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// Options with the asset path of the golden `name`.
pub fn opts(name: &str) -> CompileOptions {
    CompileOptions {
        path: format!("materials/{name}.pgraph"),
        ..Default::default()
    }
}

/// Compiles the golden `name`.
pub fn compile_golden(name: &str) -> (Graph, Compiled) {
    let g = graph(&format!("{name}.pgraph"));
    let c = compile(&g, &lib(), &opts(name));
    (g, c)
}

/// The top-level golden graphs (canonical files with a compiled `.wesl` next to them).
pub const GRAPHS: &[&str] = &["moss_stone", "wave", "rock_switches", "misc", "basic_set"];

/// A small deterministic generator (xorshift64*), for shuffles and random graphs.
pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            v.swap(i, self.below(i + 1));
        }
    }
}
