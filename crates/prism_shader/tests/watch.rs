//! `PrismShaderPlugin` tests: missing import → `ShaderError`, and the on-disk mirror.

use bevy::asset::AssetPlugin;
use bevy::prelude::*;
use prism_shader::*;

const MAIN: &str = "import game::late::VALUE;
@group(0) @binding(0) var<storage, read_write> out: array<u32>;
@compute @workgroup_size(1) fn main() { out[0] = VALUE; }
";

#[derive(Resource, Default)]
struct Collected(Vec<ShaderDiagnostic>);

fn collect(mut reader: MessageReader<ShaderError>, mut c: ResMut<Collected>) {
    c.0.extend(reader.read().map(|e| e.0.clone()));
}

fn app(mirror: Option<std::path::PathBuf>) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()))
        .init_asset::<Shader>()
        .insert_resource(PrismShaderSettings { mirror_dir: mirror })
        .add_plugins(PrismShaderPlugin)
        .init_resource::<Collected>()
        .add_systems(Last, collect);
    app
}

#[test]
fn missing_import_reported_after_grace_then_resolves() {
    let mut app = app(None);
    app.world_mut()
        .resource_mut::<ShaderWatch>()
        .missing_import_grace_frames = 5;
    let h = app
        .world_mut()
        .resource_mut::<Assets<Shader>>()
        .add(Shader::from_wesl(MAIN, "shaders/late.wesl"));
    app.watch_shader(&h, vec![]);

    for _ in 0..3 {
        app.update();
    }
    assert!(
        app.world().resource::<Collected>().0.is_empty(),
        "still in the grace period"
    );
    assert!(matches!(
        app.world().resource::<ShaderWatch>().status(&h, &[]),
        Some(WatchStatus::Err(_))
    ));

    for _ in 0..5 {
        app.update();
    }
    let errs = &app.world().resource::<Collected>().0;
    assert_eq!(errs.len(), 1, "emitted only once");
    assert_eq!(errs[0].code.as_deref(), Some(MISSING_IMPORT));
    assert_eq!(errs[0].file.as_deref(), Some("shaders/late.wesl"));
    assert_eq!(errs[0].line, Some(1));
    println!("{}", errs[0]);

    // The module shows up: the shader now composes and the reflection gets cached.
    app.register_wesl_module("game::late", "const VALUE: u32 = 7u;");
    app.update();
    let watch = app.world().resource::<ShaderWatch>();
    let r = watch.reflection(&h, &[]).expect("cached reflection");
    assert_eq!(r.binding("out").unwrap().stride, Some(4));
    assert_eq!(app.world().resource::<Collected>().0.len(), 1);
}

#[test]
fn type_error_reported_immediately() {
    let mut app = app(None);
    let h = app
        .world_mut()
        .resource_mut::<Assets<Shader>>()
        .add(Shader::from_wesl(
            "@compute @workgroup_size(1) fn main() { let x: u32 = 1.5; }\n",
            "shaders/bad.wesl",
        ));
    app.watch_shader(&h, vec![]);
    app.update();
    let errs = &app.world().resource::<Collected>().0;
    assert_eq!(errs.len(), 1);
    assert_eq!(
        (errs[0].file.as_deref(), errs[0].line),
        (Some("shaders/bad.wesl"), Some(1))
    );
}

#[test]
fn same_error_in_two_variants_reported_once() {
    let mut app = app(None);
    let h = app
        .world_mut()
        .resource_mut::<Assets<Shader>>()
        .add(Shader::from_wesl(
            "@compute @workgroup_size(1) fn main() { let x: u32 = 1.5; }\n",
            "shaders/bad2.wesl",
        ));
    app.watch_shader(&h, vec![ShaderDefVal::Bool("SEED".into(), true)]);
    app.watch_shader(&h, vec![ShaderDefVal::Bool("SEED".into(), false)]);
    app.update();
    app.update();
    assert_eq!(app.world().resource::<Collected>().0.len(), 1);
}

#[test]
fn plugin_applies_mirror_dir() {
    let dir = std::env::temp_dir().join(format!("prism_mirror_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let mut app = app(Some(dir.clone()));
    app.register_wesl_module("game::boids", "const A: u32 = 1u;");
    assert_eq!(
        std::fs::read_to_string(dir.join("game/boids.wesl")).unwrap(),
        "const A: u32 = 1u;"
    );
    assert!(dir.join("game/wesl.toml").exists());

    // Changing the directory at runtime rewrites the already registered modules.
    let dir2 = dir.join("moved");
    app.world_mut()
        .resource_mut::<PrismShaderSettings>()
        .mirror_dir = Some(dir2.clone());
    app.update();
    assert!(dir2.join("game/boids.wesl").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
