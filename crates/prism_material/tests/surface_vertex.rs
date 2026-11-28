//! **Non-identity** `vertex()` hook and `Varyings` (prism-aov.11), against the displacement done
//! on the CPU (`docs/phase-3-design.md` §6.3: `vertex()` vs CPU).
//!
//! - `WaveMat` (`materials/wave.wesl`): displaces each vertex along the local normal
//!   (`amp · sin(freq · y)`). The reference is a `StandardMaterial` on a copy of the sphere with
//!   the positions displaced on the CPU (same normals). Main pass, shadows (directional + point),
//!   depth-only prepass, depth+normal+motion prepass with SSAO, and deferred.
//!   In shadows and the depth-only prepass Bevy does not pass the normal: without
//!   `PRISM_PREPASS_NORMALS` (§3.3) the hook would get `(0,1,0)` and the shadow would be wrong.
//! - `WaveVary` (`materials/wave_vary.wesl`): the same wave + `struct Varyings { tint: vec3<f32>,
//!   band: u32 }` (interpolated + flat). Reference: a white `StandardMaterial` on the displaced
//!   mesh with vertex color `0.5 + 0.5·n`.
//!
//!   cargo test -p prism_material --test surface_vertex

use bevy::light::NotShadowCaster;
use bevy::mesh::VertexAttributeValues;
use bevy::prelude::*;
use prism_material::codegen::reflect_user_module;
use prism_material::plugin::SurfaceHooks;
use prism_material::prelude::*;
use prism_test::{
    GpuTestContext, ImageDiff, PrepassSet, PreviewScene, PreviewSettings, Rgba8Image, Tolerance,
    prism_test,
};

const AMP: f32 = 0.12;
const FREQ: f32 = 9.0;

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/wave.wesl")]
struct WaveMat {
    #[param]
    base_color: Vec4,
    #[param]
    metallic: f32,
    #[param]
    roughness: f32,
    #[param]
    reflectance: f32,
    #[param]
    amp: f32,
    #[param]
    freq: f32,
}

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/wave_vary.wesl")]
struct WaveVary {
    #[param]
    roughness: f32,
    #[param]
    amp: f32,
    #[param]
    freq: f32,
}

const COLORS: [Vec4; 3] = [
    Vec4::new(0.8, 0.15, 0.1, 1.0),
    Vec4::new(0.2, 0.6, 0.85, 1.0),
    Vec4::new(0.9, 0.8, 0.3, 1.0),
];

fn setup(gpu: &mut GpuTestContext) {
    gpu.app()
        .add_surface_material::<WaveMat>()
        .add_surface_material::<WaveVary>();
}

/// The same displacement as `wave.wesl`, on the CPU. `tint`: the vertex color of `wave_vary.wesl`.
fn displaced(mesh: &Mesh, tint: bool) -> Mesh {
    let mut m = mesh.clone();
    let Some(VertexAttributeValues::Float32x3(normals)) =
        m.attribute(Mesh::ATTRIBUTE_NORMAL).cloned()
    else {
        panic!("sphere without normals");
    };
    let Some(VertexAttributeValues::Float32x3(positions)) =
        m.attribute_mut(Mesh::ATTRIBUTE_POSITION)
    else {
        panic!("sphere without positions");
    };
    for (p, n) in positions.iter_mut().zip(&normals) {
        let d = AMP * (FREQ * p[1]).sin();
        for i in 0..3 {
            p[i] += n[i] * d;
        }
    }
    if tint {
        let colors: Vec<[f32; 4]> = normals
            .iter()
            .map(|n| [0.5 + 0.5 * n[0], 0.5 + 0.5 * n[1], 0.5 + 0.5 * n[2], 1.0])
            .collect();
        m.insert_attribute(Mesh::ATTRIBUTE_COLOR, colors);
    }
    m
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// `StandardMaterial` on the sphere displaced on the CPU.
    StdCpu,
    /// `StandardMaterial` on the original sphere (control).
    StdFlat,
    /// `WaveMat`/`WaveVary` (displacement in `vertex()`) on the original sphere.
    Prism,
}

fn render(
    gpu: &mut GpuTestContext,
    settings: &PreviewSettings,
    kind: Kind,
    varyings: bool,
    casters: bool,
) -> Rgba8Image {
    gpu.render_preview_with(PreviewScene::SpheresRow, settings, |world, anchors| {
        let sphere = world
            .resource::<Assets<Mesh>>()
            .get(&anchors.sphere)
            .cloned()
            .expect("preview sphere");
        let cpu = world
            .resource_mut::<Assets<Mesh>>()
            .add(displaced(&sphere, varyings));
        for (i, t) in anchors.transforms.iter().enumerate() {
            let std = StandardMaterial {
                base_color: if varyings {
                    Color::WHITE
                } else {
                    Color::LinearRgba(LinearRgba::from_vec4(COLORS[i]))
                },
                ..default()
            };
            let mut e = match kind {
                Kind::StdCpu | Kind::StdFlat => {
                    let mesh = if kind == Kind::StdCpu {
                        cpu.clone()
                    } else {
                        anchors.sphere.clone()
                    };
                    let h = world.resource_mut::<Assets<StandardMaterial>>().add(std);
                    world.spawn((Mesh3d(mesh), MeshMaterial3d(h), *t))
                }
                Kind::Prism if varyings => {
                    let h = world.resource_mut::<Assets<WaveVary>>().add(WaveVary {
                        roughness: std.perceptual_roughness,
                        amp: AMP,
                        freq: FREQ,
                    });
                    world.spawn((Mesh3d(anchors.sphere.clone()), MeshMaterial3d(h), *t))
                }
                Kind::Prism => {
                    let h = world.resource_mut::<Assets<WaveMat>>().add(WaveMat {
                        base_color: COLORS[i],
                        metallic: std.metallic,
                        roughness: std.perceptual_roughness,
                        reflectance: std.reflectance,
                        amp: AMP,
                        freq: FREQ,
                    });
                    world.spawn((Mesh3d(anchors.sphere.clone()), MeshMaterial3d(h), *t))
                }
            };
            if !casters {
                e.insert(NotShadowCaster);
            }
        }
    })
}

/// §6.3, `vertex()` vs CPU: no pixel with a difference > 8 and at most 0.01 % > 2.
fn assert_vertex_matches_cpu(
    gpu: &GpuTestContext,
    name: &str,
    cpu: &Rgba8Image,
    gpu_img: &Rgba8Image,
) -> ImageDiff {
    let d = gpu.assert_images_match(
        name,
        cpu,
        gpu_img,
        Tolerance::Outliers {
            threshold: 8,
            max_fraction: 0.0,
        },
    );
    assert!(
        d.fraction_over(2) <= 0.0001,
        "{name}: {:.4} % of pixels > 2 (max 0.01 %): {d}",
        d.fraction_over(2) * 100.0
    );
    d
}

fn settings_matrix() -> Vec<(&'static str, PreviewSettings)> {
    vec![
        ("forward", PreviewSettings::default()),
        (
            "depth_prepass",
            PreviewSettings {
                prepass: PrepassSet {
                    depth: true,
                    ..PrepassSet::NONE
                },
                ..default()
            },
        ),
        (
            "prepass_ssao",
            PreviewSettings {
                prepass: PrepassSet {
                    motion_vector: true,
                    ..PrepassSet::DEPTH_NORMAL_SSAO
                },
                ..default()
            },
        ),
        (
            "deferred",
            PreviewSettings {
                deferred: true,
                ..default()
            },
        ),
    ]
}

#[test]
fn user_modules_are_reflected() {
    let wave = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/assets/materials/wave.wesl"
    ))
    .unwrap();
    let h = reflect_user_module(&wave).unwrap();
    assert!(h.vertex_hook && h.varyings.is_empty());
    let vary = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/assets/materials/wave_vary.wesl"
    ))
    .unwrap();
    let h = reflect_user_module(&vary).unwrap();
    assert!(h.vertex_hook);
    let names: Vec<(&str, &str, bool)> = h
        .varyings
        .iter()
        .map(|v| (v.name.as_str(), v.ty.as_str(), v.flat))
        .collect();
    assert_eq!(names, [("tint", "vec3<f32>", false), ("band", "u32", true)]);
}

#[prism_test]
fn wave_vertex_matches_cpu_in_all_passes(gpu: &mut GpuTestContext) {
    setup(gpu);
    for (label, s) in settings_matrix() {
        let cpu = render(gpu, &s, Kind::StdCpu, false, true);
        let prism = render(gpu, &s, Kind::Prism, false, true);
        let d = assert_vertex_matches_cpu(gpu, &format!("wave_{label}"), &cpu, &prism);
        println!(
            "wave {label}: vertex() vs CPU: max {} / 255, {:.4} % > 2",
            d.max,
            d.fraction_over(2) * 100.0
        );
        if label == "forward" {
            gpu.assert_golden("wave_forward", &prism, Tolerance::GOLDEN_FILE);
            // Controls: the wave shows (vs a smooth sphere) and the shadows are in frame.
            let flat = render(gpu, &s, Kind::StdFlat, false, true);
            gpu.assert_images_differ("wave_vs_flat", &prism, &flat);
            let no_shadow = render(gpu, &s, Kind::Prism, false, false);
            gpu.assert_images_differ("wave_vs_wave_no_shadow", &prism, &no_shadow);
        }
    }
    // The hook was detected by reflection (templates with the hook).
    let hooks = gpu.world_mut().resource::<SurfaceHooks>();
    assert!(
        hooks
            .0
            .iter()
            .any(|(spec, _)| spec.name == "wave_mat" && spec.vertex_hook)
    );
}

#[prism_test]
fn varyings_reach_surface_in_all_passes(gpu: &mut GpuTestContext) {
    setup(gpu);
    for (label, s) in settings_matrix() {
        let cpu = render(gpu, &s, Kind::StdCpu, true, true);
        let prism = render(gpu, &s, Kind::Prism, true, true);
        let d = assert_vertex_matches_cpu(gpu, &format!("varyings_{label}"), &cpu, &prism);
        println!(
            "varyings {label}: vertex()+Varyings vs CPU: max {} / 255, {:.4} % > 2",
            d.max,
            d.fraction_over(2) * 100.0
        );
        if label == "forward" {
            gpu.assert_golden("wave_varyings_forward", &prism, Tolerance::GOLDEN_FILE);
        }
    }
    let hooks = gpu.world_mut().resource::<SurfaceHooks>();
    let (spec, _) = hooks
        .0
        .iter()
        .find(|(spec, _)| spec.name == "wave_vary")
        .unwrap();
    assert_eq!(spec.varyings.len(), 2);
}
