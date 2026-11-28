//! Validation of the user module against the generated layout (prism-aov.27, prism-aov.39): a
//! hand-written binding with the wrong type, a nonexistent item of `prism_generated::<name>` and
//! a nonexistent field of the `params` struct become
//! `ShaderDiagnostic`s with `file:line`, in the log, in `SurfaceDiagnostics` and as
//! `ShaderError`, when the module loads (before any pipeline).
//!
//!   cargo test -p prism_material --test surface_validation

use bevy::prelude::*;
use prism_material::plugin::SurfaceDiagnostics;
use prism_material::prelude::*;
use prism_test::{GpuTestContext, prism_test};

#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/bad_binding.wesl")]
struct BadBinding {
    #[param]
    tint: Vec4,
    #[texture]
    albedo: Handle<Image>,
}

/// `model = Custom` with a `fn light` with the wrong signature (prism-0cz.1).
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/light_bad.wesl", model = Custom)]
struct LightBad {
    #[param]
    tint: Vec4,
}

#[prism_test]
fn custom_light_wrong_signature_is_reported(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<LightBad>();
    gpu.update_until("the light() validation", 600, |w| {
        w.resource::<SurfaceDiagnostics>()
            .0
            .get("light_bad")
            .is_some_and(|d| !d.is_empty())
    });
    let diags = gpu.world().resource::<SurfaceDiagnostics>().0["light_bad"].clone();
    for d in &diags {
        println!("{d}");
    }
    assert_eq!(diags.len(), 1, "{diags:#?}");
    let d = &diags[0];
    assert_eq!(d.file.as_deref(), Some("materials/light_bad.wesl"));
    assert_eq!(d.line, Some(10));
    assert_eq!(
        d.code.as_deref(),
        Some(prism_material::codegen::validate::LIGHT_SIGNATURE)
    );
    assert!(
        d.message
            .contains("fn light(l: LightInput, s: Surface) -> vec3<f32>"),
        "{d}"
    );
}

#[prism_test]
fn hand_written_binding_mismatch_is_reported(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<BadBinding>();
    gpu.update_until("the user module validation", 600, |w| {
        w.resource::<SurfaceDiagnostics>()
            .0
            .get("bad_binding")
            .is_some_and(|d| !d.is_empty())
    });
    let diags = gpu.world().resource::<SurfaceDiagnostics>().0["bad_binding"].clone();
    for d in &diags {
        println!("{d}");
    }
    assert_eq!(diags.len(), 3, "{diags:#?}");
    let binding = &diags[0];
    assert_eq!(binding.file.as_deref(), Some("materials/bad_binding.wesl"));
    assert_eq!(binding.line, Some(8));
    assert_eq!(
        binding.code.as_deref(),
        Some(prism_shader::BINDING_MISMATCH)
    );
    assert!(binding.message.contains("texture_3d<f32>"), "{binding}");
    assert!(
        binding.notes.iter().any(|n| n.contains("texture_2d<f32>")),
        "{binding}"
    );
    let item = &diags[1];
    assert_eq!(item.line, Some(12));
    assert!(item.message.contains("`roughnes`"), "{item}");
    // prism-aov.39: the field of the generated `params` struct.
    let field = &diags[2];
    assert_eq!(field.file.as_deref(), Some("materials/bad_binding.wesl"));
    assert_eq!(field.line, Some(13));
    assert!(field.message.contains("has no field `tnt`"), "{field}");
    assert!(field.help.iter().any(|h| h.contains("`tint`")), "{field}");
    // The same messages come out as `ShaderError`.
    let errors = gpu
        .world()
        .resource::<Messages<prism_shader::ShaderError>>()
        .len();
    assert!(errors >= 3, "ShaderErrors emitted: {errors}");
}
