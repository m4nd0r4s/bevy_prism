//! Validação do módulo do usuário contra o layout gerado (prism-aov.27, prism-aov.39): um
//! binding escrito à mão com o tipo errado, um item inexistente de `prism_generated::<nome>` e
//! um campo inexistente do struct de `params` viram
//! `ShaderDiagnostic`s com `arquivo:linha`, no log, em `SurfaceDiagnostics` e como
//! `ShaderError`, quando o módulo carrega (antes de qualquer pipeline).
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

#[prism_test]
fn hand_written_binding_mismatch_is_reported(gpu: &mut GpuTestContext) {
    gpu.app().add_surface_material::<BadBinding>();
    gpu.update_until("a validação do módulo do usuário", 600, |w| {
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
    // prism-aov.39: o campo do struct gerado de `params`.
    let field = &diags[2];
    assert_eq!(field.file.as_deref(), Some("materials/bad_binding.wesl"));
    assert_eq!(field.line, Some(13));
    assert!(field.message.contains("não tem o campo `tnt`"), "{field}");
    assert!(field.help.iter().any(|h| h.contains("`tint`")), "{field}");
    // As mesmas mensagens saem como `ShaderError`.
    let errors = gpu
        .world()
        .resource::<Messages<prism_shader::ShaderError>>()
        .len();
    assert!(errors >= 3, "ShaderError emitidos: {errors}");
}
