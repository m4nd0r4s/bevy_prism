//! Inspetor de thread, lado do compute (`docs/phase-4-design.md` §4.4; só com a feature `debug`).
//!
//! - O job escolhido em [`prism_debug::DebugSelection::Thread`] roda a variante de debug
//!   (`@group(3)` com o buffer de debug, defs `PRISM_DEBUG*`; `render.rs`).
//! - "Bindings lidos" sem instrumentar o shader: cada `var<storage>` do `@group(0)` do job ganha um
//!   [`CpuMirror`] enquanto a thread está escolhida; o elemento `linear(gid)` é copiado de cada
//!   leitura. `before` = a leitura do frame anterior, `after` = a do frame (o buffer no fim do
//!   frame: se outro job escreve o mesmo buffer depois, `after` já inclui isso).

use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use prism_bevy_compat::render::ShaderBuffer;
use prism_debug::{DebugReports, DebugSelection, DebugWatch, DebugWord, ThreadBinding};
use prism_gpu::{CpuMirror, GpuBuffer};

use crate::job::{Dispatch, workgroup_count};
use crate::kernel::{KERNEL_BIND_GROUP, Kernel, KernelBinding, KernelBindingKind, KernelResource};
use crate::plugin::JobPlan;
use crate::step::ErasedPlan;

/// Uma leitura do elemento: `(frame, bytes)`.
type Reading = (u32, Vec<u8>);

/// Um buffer do job escolhido.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TargetBuffer {
    name: String,
    wgsl_type: String,
    elem_size: u64,
    id: AssetId<ShaderBuffer>,
    fields: Vec<(String, u32, String)>,
}

/// Os buffers do job escolhido e o índice do elemento (preenchido pelos sistemas por tipo).
#[derive(Resource, Default, Debug)]
pub(crate) struct ThreadTarget {
    job: Option<Entity>,
    index: u64,
    buffers: Vec<TargetBuffer>,
    /// Espelhos (`CpuMirror<DebugWord>`) por buffer.
    mirrors: HashMap<AssetId<ShaderBuffer>, Entity>,
    /// Últimas duas leituras do elemento por buffer: `(frame, bytes)`.
    history: HashMap<AssetId<ShaderBuffer>, [Option<Reading>; 2]>,
}

/// Largura/altura (em threads) do dispatch, para o índice linear.
fn dispatch_extent(
    d: &Dispatch,
    wg: [u32; 3],
    images: &Assets<Image>,
    buffers: &Assets<ShaderBuffer>,
) -> UVec3 {
    let wgv = UVec3::from_array(wg);
    match d {
        Dispatch::Threads(t) => workgroup_count(*t, wg) * wgv,
        Dispatch::Workgroups(w) => *w * wgv,
        Dispatch::PerElement { buffer, elem_size } => {
            let n = buffers
                .get(buffer.id())
                .map_or(0, |b| b.buffer_size() / (*elem_size).max(1));
            workgroup_count(UVec3::new(n as u32, 1, 1), wg) * wgv
        }
        Dispatch::PerPixel(img) => {
            let s = images.get(img.id()).map_or(UVec3::ONE, |i| {
                let s = i.size();
                UVec3::new(s.x, s.y, 1)
            });
            workgroup_count(s, wg) * wgv
        }
        Dispatch::Indirect { .. } => UVec3::new(u32::MAX, 1, 1),
    }
}

fn linear(gid: UVec3, extent: UVec3) -> u64 {
    gid.x as u64 + gid.y as u64 * extent.x as u64 + gid.z as u64 * extent.x as u64 * extent.y as u64
}

fn target_buffers(bindings: &[KernelBinding], resources: &[KernelResource]) -> Vec<TargetBuffer> {
    bindings
        .iter()
        .filter(|b| b.group == KERNEL_BIND_GROUP)
        .zip(resources)
        .filter_map(|(b, r)| {
            let KernelBindingKind::Storage { .. } = b.kind else {
                return None;
            };
            let KernelResource::Buffer(id) = r else {
                return None;
            };
            Some(TargetBuffer {
                name: b.name.to_string(),
                wgsl_type: element_type(&b.wgsl_type),
                elem_size: b.elem_size?,
                id: *id,
                // Campos por struct (prism-sjr.29): as declarações do `GpuType` (tipado) ou as
                // do buffer criado pelo `GpuAssets` (o `ComputeJob` de reflection não as tem).
                fields: element_fields(b, *id),
            })
        })
        .collect()
}

/// `(nome, offset, tipo WGSL)` de cada campo do elemento, se for um struct conhecido.
fn element_fields(b: &KernelBinding, id: AssetId<ShaderBuffer>) -> Vec<(String, u32, String)> {
    let ty = element_type(&b.wgsl_type);
    let mut defs: String = b
        .structs
        .iter()
        .map(|d| d.source.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    if defs.is_empty()
        && let Some(e) = prism_gpu::buffer_element(id)
    {
        defs = e.definitions;
    }
    prism_shader::struct_members_wgsl(&ty, &defs)
        .map(|m| {
            m.into_iter()
                .map(|m| (m.name, m.offset as u32, m.ty))
                .collect()
        })
        .unwrap_or_default()
}

/// `array<T>` / `array<T, N>` (reflection do `ComputeJob`) → `T`; o resto fica igual.
fn element_type(ty: &str) -> String {
    match ty.strip_prefix("array<").and_then(|t| t.strip_suffix('>')) {
        Some(inner) => {
            // `atomic<u32>, 4` → `atomic<u32>`: a última vírgula fora de `<>`.
            let mut depth = 0;
            let mut cut = inner.len();
            for (i, c) in inner.char_indices() {
                match c {
                    '<' => depth += 1,
                    '>' => depth -= 1,
                    ',' if depth == 0 => cut = i,
                    _ => {}
                }
            }
            inner[..cut].trim().to_string()
        }
        None => ty.to_string(),
    }
}

fn selected(sel: &DebugSelection) -> Option<(Entity, UVec3)> {
    match sel {
        DebugSelection::Thread { job, gid } => Some((*job, *gid)),
        _ => None,
    }
}

fn set_target(target: &mut ThreadTarget, job: Entity, index: u64, buffers: Vec<TargetBuffer>) {
    if target.job != Some(job) || target.index != index || target.buffers != buffers {
        target.history.clear();
    }
    target.job = Some(job);
    target.index = index;
    target.buffers = buffers;
}

/// Kernels tipados: os buffers do job escolhido (se for um `K`).
pub(crate) fn collect_typed<K: Kernel>(
    sel: Res<DebugSelection>,
    jobs: Query<(&K, &Dispatch, &JobPlan, Option<&DebugWatch>)>,
    mut target: ResMut<ThreadTarget>,
    images: Res<Assets<Image>>,
    buffers: Res<Assets<ShaderBuffer>>,
) {
    let Some((job, gid)) = selected(&sel) else {
        return;
    };
    let Ok((k, d, plan, watch)) = jobs.get(job) else {
        return;
    };
    let index = match watch.and_then(|w| w.index) {
        Some(f) => f(gid),
        None => linear(
            gid,
            dispatch_extent(d, plan.workgroup_size, &images, &buffers),
        ),
    };
    set_target(
        &mut target,
        job,
        index,
        target_buffers(&K::bindings(), &k.resources()),
    );
}

/// `ComputeJob` e outros jobs apagados: os buffers do primeiro passo.
pub(crate) fn collect_erased(
    sel: Res<DebugSelection>,
    jobs: Query<(&ErasedPlan, &JobPlan, Option<&DebugWatch>)>,
    mut target: ResMut<ThreadTarget>,
    images: Res<Assets<Image>>,
    buffers: Res<Assets<ShaderBuffer>>,
) {
    let Some((job, gid)) = selected(&sel) else {
        return;
    };
    let Ok((plan, jp, watch)) = jobs.get(job) else {
        return;
    };
    let Some(step) = plan.steps.first() else {
        return;
    };
    let Some(layout) = &step.layout else {
        return;
    };
    let index = match watch.and_then(|w| w.index) {
        Some(f) => f(gid),
        None => linear(
            gid,
            dispatch_extent(&step.dispatch, jp.workgroup_size, &images, &buffers),
        ),
    };
    set_target(
        &mut target,
        job,
        index,
        target_buffers(&layout.bindings, &step.resources),
    );
}

/// Mantém os espelhos dos buffers do job escolhido e publica os elementos em
/// [`DebugReports::thread_bindings`].
pub(crate) fn update_mirrors(
    mut commands: Commands,
    sel: Res<DebugSelection>,
    mut target: ResMut<ThreadTarget>,
    mut assets: ResMut<Assets<ShaderBuffer>>,
    mirrors: Query<&CpuMirror<DebugWord>>,
    mut reports: ResMut<DebugReports>,
) {
    let target = &mut *target;
    if selected(&sel).map(|(j, _)| j) != target.job || target.job.is_none() {
        // Seleção mudou (ou acabou): solta tudo.
        for (_, e) in target.mirrors.drain() {
            commands.entity(e).try_despawn();
        }
        target.job = None;
        target.buffers.clear();
        target.history.clear();
        reports.thread_bindings.clear();
        return;
    }
    // Espelhos: um por buffer atual.
    let wanted: Vec<AssetId<ShaderBuffer>> = target.buffers.iter().map(|b| b.id).collect();
    target.mirrors.retain(|id, e| {
        let keep = wanted.contains(id);
        if !keep {
            commands.entity(*e).try_despawn();
        }
        keep
    });
    for id in &wanted {
        if target.mirrors.contains_key(id) {
            continue;
        }
        let Some(handle) = assets.get_strong_handle(*id) else {
            continue;
        };
        let e = commands
            .spawn((
                CpuMirror::new(&GpuBuffer::<DebugWord>::from_handle(handle)),
                Name::new("prism_debug_thread_mirror"),
            ))
            .id();
        target.mirrors.insert(*id, e);
    }
    let mut out = Vec::with_capacity(target.buffers.len());
    for b in &target.buffers {
        let Some(m) = target.mirrors.get(&b.id).and_then(|e| mirrors.get(*e).ok()) else {
            continue;
        };
        let h = target.history.entry(b.id).or_default();
        if let Some(words) = m.latest()
            && h[1].as_ref().is_none_or(|(f, _)| *f != m.frame())
        {
            let bytes: &[u8] = bytemuck::cast_slice(prism_debug::words(words));
            let start = (target.index * b.elem_size) as usize;
            let elem = bytes
                .get(start..start + b.elem_size as usize)
                .map(<[u8]>::to_vec);
            if let Some(elem) = elem {
                h[0] = h[1].take();
                h[1] = Some((m.frame(), elem));
            }
        }
        let Some((frame, after)) = h[1].clone() else {
            continue;
        };
        // `before` só vale se for a leitura do frame imediatamente anterior.
        let before = h[0]
            .as_ref()
            .filter(|(f, _)| f + 1 == frame)
            .map(|(_, b)| b.clone());
        out.push(ThreadBinding {
            name: b.name.clone(),
            element_type: b.wgsl_type.clone(),
            index: target.index,
            before,
            after: Some(after),
            frame,
            fields: b.fields.clone(),
        });
    }
    reports.thread_bindings = out;
}

/// Registra os sistemas comuns (uma vez).
pub(crate) fn install(app: &mut App) {
    prism_debug::install(app);
    if !prism_debug::ENABLED || app.world().contains_resource::<ThreadTarget>() {
        return;
    }
    app.init_resource::<ThreadTarget>().add_systems(
        PreUpdate,
        (collect_erased, update_mirrors)
            .chain()
            .after(bevy::asset::AssetEventSystems),
    );
}

/// Registra a coleta dos buffers dos jobs de `K`.
pub(crate) fn install_kernel<K: Kernel>(app: &mut App) {
    if !prism_debug::ENABLED || !app.world().contains_resource::<ThreadTarget>() {
        return;
    }
    app.add_systems(PreUpdate, collect_typed::<K>.before(update_mirrors));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn element_types_and_linear_index() {
        assert_eq!(element_type("array<f32>"), "f32");
        assert_eq!(element_type("array<atomic<u32>, 4>"), "atomic<u32>");
        assert_eq!(element_type("Boid"), "Boid");
        assert_eq!(
            linear(UVec3::new(3, 2, 1), UVec3::new(64, 8, 1)),
            3 + 2 * 64 + 64 * 8
        );
    }
}
