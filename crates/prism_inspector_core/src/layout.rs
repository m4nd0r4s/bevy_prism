//! Campos de um elemento de buffer a partir da declaração WGSL do `GpuType` (naga), e a
//! formatação dos bytes de cada campo para a tabela.

use naga::{ScalarKind, TypeInner, VectorSize};

use crate::model::FieldLayout;

/// Os campos (primeiro nível) do tipo `ty` declarado em `definitions` (structs WGSL). Para um
/// tipo básico (`u32`, `vec4<f32>`), um campo só chamado `valor`.
pub fn element_fields(ty: &str, definitions: &str, size: u64) -> Vec<FieldLayout> {
    if !definitions.trim().is_empty()
        && let Ok(module) = naga::front::wgsl::parse_str(definitions)
    {
        for (_, t) in module.types.iter() {
            if t.name.as_deref() != Some(ty) {
                continue;
            }
            if let TypeInner::Struct { members, span } = &t.inner {
                let n = members.len();
                return members
                    .iter()
                    .enumerate()
                    .map(|(i, m)| {
                        let next = if i + 1 < n {
                            members[i + 1].offset
                        } else {
                            *span
                        };
                        let inner = &module.types[m.ty];
                        let natural = natural_size(&inner.inner).unwrap_or(0);
                        let room = u64::from(next - m.offset);
                        FieldLayout {
                            name: m.name.clone().unwrap_or_else(|| format!("_{i}")),
                            ty: type_name(&module, m.ty),
                            offset: u64::from(m.offset),
                            size: if natural > 0 { natural.min(room) } else { room },
                        }
                    })
                    .collect();
            }
        }
    }
    vec![FieldLayout {
        name: "valor".into(),
        ty: ty.to_string(),
        offset: 0,
        size,
    }]
}

fn natural_size(t: &TypeInner) -> Option<u64> {
    Some(match t {
        TypeInner::Scalar(s) | TypeInner::Atomic(s) => u64::from(s.width),
        TypeInner::Vector { size, scalar } => u64::from(scalar.width) * vec_n(*size),
        TypeInner::Matrix {
            columns,
            rows,
            scalar,
        } => {
            // Colunas alinhadas a vec4 quando `rows` = 3.
            let r = if *rows == VectorSize::Tri {
                4
            } else {
                vec_n(*rows)
            };
            vec_n(*columns) * r * u64::from(scalar.width)
        }
        _ => return None,
    })
}

fn vec_n(s: VectorSize) -> u64 {
    match s {
        VectorSize::Bi => 2,
        VectorSize::Tri => 3,
        VectorSize::Quad => 4,
    }
}

fn scalar_name(kind: ScalarKind, width: u8) -> &'static str {
    match (kind, width) {
        (ScalarKind::Float, 4) => "f32",
        (ScalarKind::Float, 2) => "f16",
        (ScalarKind::Uint, 4) => "u32",
        (ScalarKind::Sint, 4) => "i32",
        (ScalarKind::Bool, _) => "bool",
        _ => "?",
    }
}

fn type_name(module: &naga::Module, ty: naga::Handle<naga::Type>) -> String {
    let t = &module.types[ty];
    if let Some(n) = &t.name {
        return n.clone();
    }
    match &t.inner {
        TypeInner::Scalar(s) => scalar_name(s.kind, s.width).into(),
        TypeInner::Atomic(s) => format!("atomic<{}>", scalar_name(s.kind, s.width)),
        TypeInner::Vector { size, scalar } => {
            format!(
                "vec{}<{}>",
                vec_n(*size),
                scalar_name(scalar.kind, scalar.width)
            )
        }
        TypeInner::Matrix {
            columns,
            rows,
            scalar,
        } => format!(
            "mat{}x{}<{}>",
            vec_n(*columns),
            vec_n(*rows),
            scalar_name(scalar.kind, scalar.width)
        ),
        TypeInner::Array { base, size, .. } => match size {
            naga::ArraySize::Constant(n) => format!("array<{}, {n}>", type_name(module, *base)),
            _ => format!("array<{}>", type_name(module, *base)),
        },
        _ => "?".into(),
    }
}

/// Componentes e tipo escalar de um tipo WGSL simples (`f32`, `vec3<f32>`, `atomic<u32>`).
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

/// O valor do campo `f` no elemento que começa em `bytes[base..]`, como texto (`1.5, 0, 2`).
/// `?` se faltam bytes; o tipo bruto em hexa se o tipo não é escalar/vetor.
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

/// Quantos `f32` (dos campos `f32`/`vecN<f32>`) são NaN/Inf nos elementos de `bytes`.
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
