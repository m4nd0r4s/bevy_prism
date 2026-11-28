//! Composition, reflection and error mapping tests (CPU only; no GPU).

use bevy::prelude::*;
use prism_bevy_compat::shader::{ShaderDefVal, TextureFormat};
use prism_shader::*;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

const BOIDS: &str = "// GENERATED: game::boids
struct Boid { position: vec3<f32>, velocity: vec3<f32>, flags: u32 }
const FLAG_ALIVE: u32 = 1u;
const MAGIC: f32 = 7.0;
";
const BINDINGS: &str = "// GENERATED: game::bindings
import game::boids::Boid;
struct Params { scale: f32, count: u32, pad0: u32, pad1: u32 }
@group(constants::PRISM_GROUP) @binding(0) var<storage, read_write> boids: array<Boid>;
@group(constants::PRISM_GROUP) @binding(1) var<uniform> params: Params;
";

fn defs() -> Vec<ShaderDefVal> {
    vec![ShaderDefVal::UInt("PRISM_GROUP".into(), 1)]
}

/// `Assets<Shader>` with the generated modules (registered via `GeneratedModules`) and a fixture.
fn setup(file: &str) -> (Assets<Shader>, Handle<Shader>) {
    let mut shaders = Assets::<Shader>::default();
    let mut modules = GeneratedModules::default();
    modules.register(&mut shaders, "game::boids", BOIDS);
    modules.register(&mut shaders, "game::bindings", BINDINGS);
    let src = std::fs::read_to_string(format!("{FIXTURES}/{file}")).unwrap();
    let path = format!("shaders/{file}");
    let shader = if file.ends_with(".wgsl") {
        Shader::from_wgsl(src, path)
    } else {
        Shader::from_wesl(src, path)
    };
    let h = shaders.add(shader);
    (shaders, h)
}

fn reflect_err(file: &str) -> ShaderDiagnostic {
    let (shaders, h) = setup(file);
    let d = reflect(&shaders, &h, &defs()).expect_err("expected an error");
    println!("{d}");
    d
}

#[test]
fn reflection_table() {
    let (shaders, h) = setup("user.wesl");
    let r = reflect(&shaders, &h, &defs()).unwrap_or_else(|d| panic!("{d}"));

    let positions = r.binding("positions").unwrap();
    assert_eq!((positions.group, positions.binding), (0, 0));
    assert_eq!(positions.kind, BindingKind::Storage { read_only: true });
    assert_eq!(positions.ty, "array<vec3<f32>>");
    assert_eq!((positions.size, positions.stride), (None, Some(16)));
    assert_eq!(positions.module, None);

    let locals = r.binding("locals").unwrap();
    assert_eq!(locals.kind, BindingKind::Storage { read_only: false });
    assert_eq!(locals.stride, Some(48));

    let tex = r.binding("tex").unwrap();
    assert_eq!(
        tex.kind,
        BindingKind::StorageTexture {
            format: TextureFormat::Rgba8Unorm,
            access: StorageAccess::WriteOnly,
            dim: Dim::D2
        }
    );

    // Bindings imported from the generated module: demangled name and group via `constants::`.
    let boids = r.binding("boids").unwrap();
    assert_eq!((boids.group, boids.binding), (1, 0));
    assert_eq!(boids.composed_name, "game_bindings_boids");
    assert_eq!(boids.module.as_deref(), Some("game::bindings"));
    assert_eq!(boids.ty, "array<Boid>");
    assert_eq!(boids.stride, Some(32));
    let loc = boids.location.as_ref().unwrap();
    assert_eq!(
        (loc.file.as_str(), loc.line),
        ("embedded://game/bindings.wesl", 4)
    );
    assert!(r.binding("game_bindings_boids").is_some());

    let params = r.binding_at(1, 1).unwrap();
    assert_eq!(params.name, "params");
    assert_eq!(params.kind, BindingKind::Uniform);
    assert_eq!((params.ty.as_str(), params.size), ("Params", Some(16)));

    // `unused` was removed by the strip.
    assert!(r.binding("unused").is_none());
    assert_eq!(r.stripped_bindings, vec!["unused".to_string()]);
    assert_eq!(r.bindings.len(), 5);

    let sim = r.entry_point("simulate").unwrap();
    assert_eq!(
        (sim.stage, sim.workgroup_size),
        (Stage::Compute, [64, 1, 1])
    );
    assert_eq!(r.entry_point("clear").unwrap().workgroup_size, [8, 8, 1]);

    assert_eq!(
        r.overrides.len(),
        1,
        "USE_FAST is unused and must be removed"
    );
    assert_eq!(r.overrides[0].name, "WG_SCALE");
    assert_eq!(r.overrides[0].ty, "f32");
    assert!(r.overrides[0].has_default);

    let local = r.struct_named("Local").unwrap();
    assert_eq!((local.size, local.align), (48, 16));
    let offs: Vec<_> = local
        .members
        .iter()
        .map(|m| (m.name.as_str(), m.offset))
        .collect();
    assert_eq!(offs, [("a", 0), ("b", 16), ("c", 32)]);

    let boid = r.struct_named("Boid").unwrap();
    assert_eq!(boid.module.as_deref(), Some("game::boids"));
    assert_eq!(boid.size, 32);
    let offs: Vec<_> = boid.members.iter().map(|m| m.offset).collect();
    assert_eq!(offs, [0, 16, 28]);
}

#[test]
fn reflection_depends_on_defs() {
    let (shaders, h) = setup("user.wesl");
    let r = reflect(&shaders, &h, &[ShaderDefVal::UInt("PRISM_GROUP".into(), 2)]).unwrap();
    assert_eq!(r.binding("boids").unwrap().group, 2);
}

#[test]
fn type_error_maps_to_original_line() {
    let d = reflect_err("broken_type.wesl");
    assert!(d.is_error());
    assert_eq!(d.file.as_deref(), Some("shaders/broken_type.wesl"));
    assert_eq!((d.line, d.column), (Some(11), Some(5)));
    assert!(d.snippet.as_deref().unwrap().contains("b.flags = MAGIC;"));
    // Mangled names do not leak into the message.
    assert!(!d.to_string().contains("game_boids"), "{d}");
    assert!(d.to_string().contains("--> shaders/broken_type.wesl:11:5"));
}

#[test]
fn unknown_identifier_maps_to_original_column() {
    let d = reflect_err("broken_ident.wesl");
    assert_eq!(d.file.as_deref(), Some("shaders/broken_ident.wesl"));
    assert_eq!((d.line, d.column), (Some(9), Some(28)));
    assert!(d.message.contains("NOT_DECLARED"), "{}", d.message);
}

#[test]
fn error_in_second_if_alternative_maps_to_it() {
    let (shaders, h) = setup("broken_if_alternative.wesl");
    let defs = [ShaderDefVal::Bool("SECOND".into(), true)];
    let d = reflect(&shaders, &h, &defs).expect_err("expected an error");
    println!("{d}");
    assert_eq!(
        d.file.as_deref(),
        Some("shaders/broken_if_alternative.wesl")
    );
    assert_eq!(d.line, Some(11), "{d}");
    assert!(
        d.snippet.as_deref().unwrap().contains("NOT_DECLARED"),
        "{d}"
    );
}

#[test]
fn identifier_error_without_span_is_located() {
    let (shaders, h) = setup("broken_if_plain_ident.wesl");
    let defs = [ShaderDefVal::Bool("SECOND".into(), true)];
    let d = reflect(&shaders, &h, &defs).expect_err("expected an error");
    println!("{d}");
    assert_eq!(
        d.file.as_deref(),
        Some("shaders/broken_if_plain_ident.wesl")
    );
    assert_eq!((d.line, d.column), (Some(9), Some(12)), "{d}");
}

#[test]
fn syntax_error_points_to_original() {
    let d = reflect_err("broken_syntax.wesl");
    assert_eq!(d.file.as_deref(), Some("shaders/broken_syntax.wesl"));
    assert_eq!(d.line, Some(8));
}

#[test]
fn unknown_item_suggests_name() {
    let d = reflect_err("broken_item.wesl");
    assert!(d.message.contains("Bpid"), "{}", d.message);
    assert_eq!(d.file.as_deref(), Some("shaders/broken_item.wesl"));
    assert_eq!(d.line, Some(2));
    assert!(
        d.help.iter().any(|h| h.contains("`game::boids::Boid`")),
        "{d}"
    );
}

#[test]
fn missing_module_is_an_error() {
    let d = reflect_err("broken_module.wesl");
    assert_eq!(d.code.as_deref(), Some(MISSING_IMPORT));
    assert!(d.message.contains("`game::nope`"));
    assert_eq!(d.file.as_deref(), Some("shaders/broken_module.wesl"));
    assert_eq!((d.line, d.column), (Some(2), Some(8)));
    assert!(
        d.notes
            .iter()
            .any(|n| n.contains("game::bindings") && n.contains("game::boids"))
    );
}

#[test]
fn missing_module_did_you_mean() {
    let d = reflect_err("typo_module.wesl");
    assert_eq!(d.code.as_deref(), Some(MISSING_IMPORT));
    assert!(
        d.help.iter().any(|h| h == "did you mean `game::boids`?"),
        "{d}"
    );
}

#[test]
fn plain_wgsl_is_reflected_and_mapped() {
    let d = reflect_err("plain.wgsl");
    assert_eq!(d.file.as_deref(), Some("shaders/plain.wgsl"));
    assert_eq!(d.line, Some(5));
}

#[test]
fn rust_shader_mismatch() {
    let (shaders, h) = setup("user.wesl");
    let r = reflect(&shaders, &h, &defs()).unwrap();

    // Vec3 (12 bytes) against array<vec3<f32>> (stride 16).
    let expected = ExpectedBinding::storage("positions", true, 12)
        .with_rust_type("GpuBuffer<Vec3>")
        .with_rust_location("src/boids.rs:22:5");
    let d = validate_binding(&expected, r.require_binding("positions").unwrap()).unwrap_err();
    println!("{d}");
    assert_eq!(
        d.message,
        "type mismatch in binding `positions`: shader expects 16 bytes/elem, Rust provides 12"
    );
    assert_eq!(d.code.as_deref(), Some(BINDING_MISMATCH));
    assert_eq!(
        (d.file.as_deref(), d.line),
        (Some("shaders/user.wesl"), Some(7))
    );
    assert!(d.help[0].contains("Vec3A"));
    assert!(d.notes[0].contains("src/boids.rs:22:5"));

    // Vec4 (16 bytes) passes.
    let ok = ExpectedBinding::storage("positions", true, 16);
    assert!(validate_binding(&ok, r.binding("positions").unwrap()).is_ok());

    // Uniform of the wrong size.
    let u = ExpectedBinding::uniform("params", 12);
    let d = validate_binding(&u, r.binding("params").unwrap()).unwrap_err();
    assert!(
        d.message
            .contains("shader expects 16 bytes, Rust provides 12"),
        "{}",
        d.message
    );

    // Wrong resource kind.
    let wrong = ExpectedBinding::uniform("boids", 32);
    assert!(validate_binding(&wrong, r.binding("boids").unwrap()).is_err());

    // Rust read-only, shader writes.
    let ro = ExpectedBinding::storage("locals", true, 48);
    assert!(
        validate_binding(&ro, r.binding("locals").unwrap())
            .unwrap_err()
            .message
            .contains("access")
    );

    // Storage texture format.
    let t = ExpectedBinding::new(
        "tex",
        ExpectedKind::StorageTexture {
            format: Some(TextureFormat::Rgba16Float),
            access: None,
        },
    );
    assert!(validate_binding(&t, r.binding("tex").unwrap()).is_err());
}

#[test]
fn unknown_binding_did_you_mean() {
    let (shaders, h) = setup("user.wesl");
    let r = reflect(&shaders, &h, &defs()).unwrap();
    let d = r.require_binding("posiitons").unwrap_err();
    println!("{d}");
    assert!(d.is_error());
    assert_eq!(d.help, vec!["did you mean `positions`?".to_string()]);

    let w = r.require_binding("unused").unwrap_err();
    assert_eq!(w.severity, ShaderSeverity::Warning);
}

#[test]
fn error_on_imported_identifier_is_demangled() {
    let d = reflect_err("broken_mangled.wesl");
    assert_eq!(
        (d.file.as_deref(), d.line),
        (Some("shaders/broken_mangled.wesl"), Some(8))
    );
    assert!(!d.to_string().contains("game_boids"), "{d}");
}
