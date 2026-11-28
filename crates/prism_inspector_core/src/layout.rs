//! Fields of a buffer element from the `GpuType`'s WGSL declaration (naga), and the
//! formatting of each field's bytes for the table.

use crate::model::FieldLayout;

/// The (top-level) fields of the type `ty` declared in `definitions` (WGSL structs). For a
/// basic type (`u32`, `vec4<f32>`), a single field called `value`.
pub fn element_fields(ty: &str, definitions: &str, size: u64) -> Vec<FieldLayout> {
    match prism_shader::struct_members_wgsl(ty, definitions) {
        Some(members) => members
            .into_iter()
            .map(|m| FieldLayout {
                name: m.name,
                ty: m.ty,
                offset: m.offset,
                size: m.size,
            })
            .collect(),
        None => vec![FieldLayout {
            name: "value".into(),
            ty: ty.to_string(),
            offset: 0,
            size,
        }],
    }
}

/// Components and scalar type of a simple WGSL type (`f32`, `vec3<f32>`, `atomic<u32>`).
fn components(ty: &str) -> Option<(usize, char)> {
    let t = ty.trim();
    let t = t
        .strip_prefix("atomic<")
        .and_then(|r| r.strip_suffix('>'))
        .unwrap_or(t);
    let scalar = |s: &str| match s {
        "f32" => Some('f'),
        "u32" => Some('u'),
        "i32" => Some('i'),
        _ => None,
    };
    if let Some(c) = scalar(t) {
        return Some((1, c));
    }
    let rest = t.strip_prefix("vec")?;
    let n = rest.chars().next()?.to_digit(10)? as usize;
    let inner = rest[1..].strip_prefix('<')?.strip_suffix('>')?;
    Some((n, scalar(inner)?))
}

fn word(bytes: &[u8], at: usize) -> Option<[u8; 4]> {
    bytes.get(at..at + 4)?.try_into().ok()
}

/// The value of field `f` in the element starting at `bytes[base..]`, as text (`1.5, 0, 2`).
/// `?` if bytes are missing; the raw bytes in hex if the type is not a scalar/vector.
pub fn format_field(bytes: &[u8], base: usize, f: &FieldLayout) -> String {
    let at = base + f.offset as usize;
    match components(&f.ty) {
        Some((n, k)) => {
            let mut parts = Vec::with_capacity(n);
            for i in 0..n {
                let Some(w) = word(bytes, at + 4 * i) else {
                    return "?".into();
                };
                parts.push(match k {
                    'f' => {
                        let v = f32::from_le_bytes(w);
                        if v.is_finite() {
                            format!("{v:.4}")
                                .trim_end_matches('0')
                                .trim_end_matches('.')
                                .to_string()
                        } else {
                            format!("{v}")
                        }
                    }
                    'u' => u32::from_le_bytes(w).to_string(),
                    _ => i32::from_le_bytes(w).to_string(),
                });
            }
            parts.join(", ")
        }
        None => {
            let end = (at + f.size as usize).min(bytes.len());
            if at >= end {
                return "?".into();
            }
            bytes[at..end]
                .chunks(4)
                .map(|c| {
                    c.iter()
                        .rev()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>()
                })
                .collect::<Vec<_>>()
                .join(" ")
        }
    }
}

/// How many `f32`s (of the `f32`/`vecN<f32>` fields) are NaN/Inf in the elements of `bytes`.
pub fn count_non_finite(bytes: &[u8], stride: u64, fields: &[FieldLayout]) -> u32 {
    if stride == 0 {
        return 0;
    }
    let mut n = 0;
    let rows = bytes.len() as u64 / stride;
    for r in 0..rows {
        let base = (r * stride) as usize;
        for f in fields {
            let Some((c, 'f')) = components(&f.ty) else {
                continue;
            };
            for i in 0..c {
                if let Some(w) = word(bytes, base + f.offset as usize + 4 * i)
                    && !f32::from_le_bytes(w).is_finite()
                {
                    n += 1;
                }
            }
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_of_struct_with_padding() {
        let defs = "struct Blade {\n position: vec3<f32>,\n height: f32,\n facing: f32,\n lean: f32,\n width: f32,\n sway: f32,\n}";
        let f = element_fields("Blade", defs, 32);
        let names: Vec<_> = f
            .iter()
            .map(|f| (f.name.as_str(), f.offset, f.size))
            .collect();
        assert_eq!(
            names,
            [
                ("position", 0, 12),
                ("height", 12, 4),
                ("facing", 16, 4),
                ("lean", 20, 4),
                ("width", 24, 4),
                ("sway", 28, 4)
            ]
        );
        assert_eq!(f[0].ty, "vec3<f32>");
        let mut bytes = Vec::new();
        for v in [1.0f32, 2.5, -3.0, 0.5, f32::NAN, 0.0, 0.0, 0.0] {
            bytes.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(format_field(&bytes, 0, &f[0]), "1, 2.5, -3");
        assert_eq!(count_non_finite(&bytes, 32, &f), 1);
    }

    #[test]
    fn basic_type_is_one_field() {
        let f = element_fields("u32", "", 4);
        assert_eq!(f.len(), 1);
        assert_eq!(format_field(&7u32.to_le_bytes(), 0, &f[0]), "7");
    }
}
