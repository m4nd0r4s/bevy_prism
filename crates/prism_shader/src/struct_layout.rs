//! Campos de um struct a partir de declarações WGSL soltas (sem composição): o layout dos
//! elementos de buffers (`GpuType::wgsl_definitions`) para o inspector e o inspetor de thread.

use prism_bevy_compat::shader::naga;
use prism_bevy_compat::shader::naga::{ScalarKind, TypeInner, VectorSize};

use crate::reflection::MemberInfo;

/// Os membros (primeiro nível, com offset e tamanho) do struct `ty` declarado em `wgsl`, ou
/// `None` se `wgsl` não parseia ou não declara `ty` como struct. O tamanho de um membro é o
/// natural do tipo (`vec3<f32>` = 12), não o espaço até o próximo.
pub fn struct_members_wgsl(ty: &str, wgsl: &str) -> Option<Vec<MemberInfo>> {
    if wgsl.trim().is_empty() {
        return None;
    }
    let module = naga::front::wgsl::parse_str(wgsl).ok()?;
    let (_, t) = module
        .types
        .iter()
        .find(|(_, t)| t.name.as_deref() == Some(ty))?;
    let TypeInner::Struct { members, span } = &t.inner else {
        return None;
    };
    let n = members.len();
    Some(
        members
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let next = if i + 1 < n {
                    members[i + 1].offset
                } else {
                    *span
                };
                let inner = &module.types[m.ty];
                let room = u64::from(next - m.offset);
                let size = natural_size(&inner.inner).map_or(room, |s| s.min(room));
                MemberInfo {
                    name: m.name.clone().unwrap_or_else(|| format!("_{i}")),
                    ty: type_name(&module, m.ty),
                    offset: u64::from(m.offset),
                    size,
                    align: 0,
                }
            })
            .collect(),
    )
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn members_of_padded_struct() {
        let defs = "struct Boid {\n position: vec3<f32>,\n @align(16) velocity: vec3<f32>,\n}";
        let m = struct_members_wgsl("Boid", defs).unwrap();
        let v: Vec<_> = m
            .iter()
            .map(|m| (m.name.as_str(), m.ty.as_str(), m.offset, m.size))
            .collect();
        assert_eq!(
            v,
            [
                ("position", "vec3<f32>", 0, 12),
                ("velocity", "vec3<f32>", 16, 12)
            ]
        );
        assert!(struct_members_wgsl("Nope", defs).is_none());
    }
}
