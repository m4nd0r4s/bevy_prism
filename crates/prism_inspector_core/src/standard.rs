//! Bevy's `StandardMaterial` in the inspector: the most used fields, read and written by name
//! (no save-back: there is no `.mat.ron` for `StandardMaterial`).

use bevy::prelude::*;
use prism_material::fields::{Changed, MatValue};

/// The editable fields, in panel order.
pub const FIELDS: [&str; 7] = [
    "base_color",
    "perceptual_roughness",
    "metallic",
    "reflectance",
    "emissive",
    "base_color_texture",
    "unlit",
];

/// The current values.
pub fn read(m: &StandardMaterial) -> Vec<(&'static str, MatValue)> {
    vec![
        ("base_color", MatValue::Color(m.base_color.to_linear())),
        (
            "perceptual_roughness",
            MatValue::F32(m.perceptual_roughness),
        ),
        ("metallic", MatValue::F32(m.metallic)),
        ("reflectance", MatValue::F32(m.reflectance)),
        ("emissive", MatValue::Color(m.emissive)),
        (
            "base_color_texture",
            MatValue::Texture(m.base_color_texture.clone()),
        ),
        ("unlit", MatValue::Bool(m.unlit)),
    ]
}

/// Writes a field (compares first: same value → [`Changed::No`] without `Modified`).
pub fn set(
    world: &mut World,
    id: AssetId<StandardMaterial>,
    name: &str,
    value: &MatValue,
) -> Result<Changed, String> {
    let mut assets = world.resource_mut::<Assets<StandardMaterial>>();
    let current = assets.get(id).ok_or("asset does not exist")?;
    if read(current).iter().any(|(n, v)| *n == name && v == value) {
        return Ok(Changed::No);
    }
    let mut m = assets.get_mut(id).ok_or("asset does not exist")?;
    match (name, value) {
        ("base_color", MatValue::Color(c)) => m.base_color = Color::LinearRgba(*c),
        ("perceptual_roughness", MatValue::F32(v)) => m.perceptual_roughness = *v,
        ("metallic", MatValue::F32(v)) => m.metallic = *v,
        ("reflectance", MatValue::F32(v)) => m.reflectance = *v,
        ("emissive", MatValue::Color(c)) => m.emissive = *c,
        ("base_color_texture", MatValue::Texture(t)) => m.base_color_texture = t.clone(),
        ("unlit", MatValue::Bool(b)) => m.unlit = *b,
        _ => {
            let hint = prism_shader::did_you_mean(name, FIELDS.iter().copied())
                .map(|s| format!(" (did you mean `{s}`?)"))
                .unwrap_or_default();
            return Err(format!(
                "StandardMaterial: unknown field `{name}` or wrong type{hint}"
            ));
        }
    }
    Ok(Changed::Yes)
}
