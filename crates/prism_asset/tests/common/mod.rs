//! Materiais de teste partilhados pelos testes do `prism_asset`.
#![allow(dead_code)]

use bevy::prelude::*;
use prism_asset::prelude::*;
use prism_material::prelude::*;

/// Rocha: 3 params + textura opcional + variante + blend por instância.
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug)]
#[material(shader = "materials/rock.wesl")]
pub struct Rock {
    #[param(range = 0.0..=1.0, ui = "slider")]
    pub moss_amount: f32,
    #[param]
    pub tint: LinearRgba,
    #[param]
    pub uv_scale: Vec2,
    #[texture]
    pub moss: Option<Handle<Image>>,
    #[variant]
    pub triplanar: bool,
    #[blend]
    pub blend: Blend,
}

impl Default for Rock {
    fn default() -> Self {
        Self {
            moss_amount: 0.0,
            tint: LinearRgba::new(0.5, 0.5, 0.5, 1.0),
            uv_scale: Vec2::ONE,
            moss: None,
            triplanar: false,
            blend: Blend::Opaque,
        }
    }
}

/// Seixo: um param só (o layout "pequeno" do spike P4a).
#[derive(SurfaceMaterial, Asset, TypePath, Clone, Debug, Default)]
#[material(shader = "materials/pebble.wesl")]
pub struct Pebble {
    #[param]
    pub tint: LinearRgba,
}

/// Registra `Rock` e `Pebble` com `.mat.ron` e o material dinâmico.
pub fn setup(app: &mut App) {
    app.add_surface_material_asset::<Rock>()
        .add_surface_material_asset::<Pebble>()
        .add_plugins(DynamicSurfaceMaterialPlugin);
}

/// A definição dinâmica equivalente a `Rock`.
pub fn rock_def() -> DynamicSurfaceDef {
    use prism_asset::MatType;
    DynamicSurfaceDef::new("rock", "materials/rock.wesl")
        .with_param("moss_amount", MatType::F32)
        .with_param("tint", MatType::Color)
        .with_param("uv_scale", MatType::Vec2)
        .with_texture("moss")
        .with_variant("triplanar", MatType::Bool)
}

/// A definição dinâmica equivalente a `Pebble`.
pub fn pebble_def() -> DynamicSurfaceDef {
    DynamicSurfaceDef::new("pebble", "materials/pebble.wesl")
        .with_param("tint", prism_asset::MatType::Color)
}

/// `Rock` dinâmico com os mesmos valores de `r`.
pub fn rock_dynamic(r: &Rock) -> DynamicSurfaceMaterial {
    let mut d = DynamicSurfaceMaterial::new(rock_def()).unwrap();
    d.set("moss_amount", r.moss_amount).unwrap();
    d.set("tint", r.tint).unwrap();
    d.set("uv_scale", r.uv_scale).unwrap();
    d.set("moss", r.moss.clone()).unwrap();
    d.set("triplanar", r.triplanar).unwrap();
    d.set_blend(r.blend);
    d
}

/// Linhas diferentes entre dois textos.
pub fn changed_lines(a: &str, b: &str) -> usize {
    let (la, lb): (Vec<_>, Vec<_>) = (a.lines().collect(), b.lines().collect());
    (0..la.len().max(lb.len()))
        .filter(|i| la.get(*i) != lb.get(*i))
        .count()
}

/// Bytes do uniform `params` de `r` (o que o `AsBindGroup` do tipado envia).
pub fn rock_uniform_bytes(r: &Rock) -> Vec<u8> {
    bytemuck::bytes_of(&r.__prism_bindings().params).to_vec()
}
