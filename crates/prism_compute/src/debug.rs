//! Thread inspector, compute side (`docs/phase-4-design.md` §4.4; only with the `debug` feature).
//!
//! - The dispatch selected in [`prism_debug::DebugSelection::Thread`] (and, narrower,
//!   [`prism_debug::DebugThreadScope`]: a step of a `ComputeSequence`, a `GpuCommands` dispatch by
//!   label, a view slot of a `#[view]` job) runs the debug variant (`@group(3)` with the debug
//!   buffer, `PRISM_DEBUG*` defs; `render.rs`).
//! - "Read bindings" without instrumenting the shader: for each readable `var<storage>` in the
//!   dispatch's `@group(0)`, the element `linear(gid)` is copied **inside the command stream, right
//!   before and right after the dispatch** into a small *band* buffer (`BandSpec`, recorded by
//!   `render.rs`); a [`CpuMirror`] reads the band back every frame. So `after` is what the chosen
//!   dispatch wrote, even if another job writes the same buffer later in the frame, and `before`
//!   and `after` come from the same frame (prism-0cz.21; before, a mirror of the whole buffer at
//!   the end of each frame was read and `before` was the previous frame's).

use bevy::prelude::*;
use prism_bevy_compat::render::ShaderBuffer;
use prism_debug::{
    DebugReports, DebugSelection, DebugThreadScope, DebugWatch, DebugWord, ThreadBinding,
};
use prism_gpu::{CpuMirror, GpuBuffer};

use std::sync::Arc;

use bevy::asset::RenderAssetUsages;
use prism_bevy_compat::render::BufferUsages;

use crate::job::{Dispatch, workgroup_count};
use crate::kernel::{KERNEL_BIND_GROUP, Kernel, KernelBinding, KernelBindingKind, KernelResource};
use crate::plugin::JobPlan;
use crate::render::{BandEntry, BandSpec};
use crate::step::ErasedPlan;

/// A buffer of the selected dispatch.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TargetBuffer {
    name: String,
    wgsl_type: String,
    elem_size: u64,
    id: AssetId<ShaderBuffer>,
    fields: Vec<(String, u32, String)>,
    /// Why the element cannot be copied (`None`: it can).
    unreadable: Option<String>,
}

/// The band buffer of the selected dispatch and its readback.
#[derive(Debug)]
struct Band {
    spec: Arc<BandSpec>,
    /// Keeps the asset alive.
    _handle: Handle<ShaderBuffer>,
    mirror: Entity,
}

/// The selected dispatch's buffers and the element index (filled by the per-type systems).
#[derive(Resource, Default, Debug)]
pub(crate) struct ThreadTarget {
    job: Option<Entity>,
    /// Which dispatch of the job the buffers belong to.
    step: u32,
    /// Label of a `GpuCommands` dispatch (job = `Entity::PLACEHOLDER`).
    command: Option<String>,
    index: u64,
    buffers: Vec<TargetBuffer>,
    band: Option<Band>,
}

impl ThreadTarget {
    /// The band to record around dispatch `step` of `job`.
    pub(crate) fn band_for_job(&self, job: Entity, step: u32) -> Option<Arc<BandSpec>> {
        (self.job == Some(job) && self.step == step && self.command.is_none())
            .then(|| self.band.as_ref().map(|b| b.spec.clone()))
            .flatten()
    }

    /// The band to record around the `GpuCommands` dispatch labeled `name`.
    pub(crate) fn band_for_command(&self, name: &str) -> Option<Arc<BandSpec>> {
        (self.command.as_deref() == Some(name))
            .then(|| self.band.as_ref().map(|b| b.spec.clone()))
            .flatten()
    }
}

/// Width/height (in threads) of the dispatch, for the linear index.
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

fn target_buffers(
    bindings: &[KernelBinding],
    resources: &[KernelResource],
    assets: &Assets<ShaderBuffer>,
) -> Vec<TargetBuffer> {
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
            let elem_size = b.elem_size?;
            // A buffer without `COPY_SRC` is never copied (a validation error): the binding is
            // listed with the reason instead.
            let unreadable = if !assets
                .get(*id)
                .is_some_and(|a| a.buffer_usage.contains(BufferUsages::COPY_SRC))
            {
                Some("not readable (no COPY_SRC)".to_string())
            } else if elem_size % 4 != 0 {
                Some("not readable (element size is not a multiple of 4)".to_string())
            } else {
                None
            };
            Some(TargetBuffer {
                name: b.name.to_string(),
                wgsl_type: element_type(&b.wgsl_type),
                elem_size,
                id: *id,
                unreadable,
                // Per-struct fields (prism-sjr.29): the `GpuType` declarations (typed) or those of
                // the buffer created by `GpuAssets` (the reflection `ComputeJob` has none).
                fields: element_fields(b, *id),
            })
        })
        .collect()
}

/// `(name, offset, WGSL type)` of each field of the element, if it is a known struct.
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

/// `array<T>` / `array<T, N>` (`ComputeJob` reflection) → `T`; anything else stays the same.
fn element_type(ty: &str) -> String {
    match ty.strip_prefix("array<").and_then(|t| t.strip_suffix('>')) {
        Some(inner) => {
            // `atomic<u32>, 4` → `atomic<u32>`: the last comma outside `<>`.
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

fn set_target(
    target: &mut ThreadTarget,
    job: Entity,
    step: u32,
    command: Option<String>,
    index: u64,
    buffers: Vec<TargetBuffer>,
) {
    target.job = Some(job);
    target.step = step;
    target.command = command;
    target.index = index;
    target.buffers = buffers;
}

/// Typed kernels: the selected job's buffers (if it is a `K`).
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
        0,
        None,
        index,
        target_buffers(&K::bindings(), &k.resources(), &buffers),
    );
}

/// The bindings of a planned step: the reflection layout (`ComputeJob`) or the typed kernel's.
fn step_bindings(step: &crate::render::ExtractedStep) -> Option<Vec<KernelBinding>> {
    match (&step.layout, step.bindings_fn) {
        (Some(layout), _) => Some(layout.bindings.clone()),
        (None, Some(f)) => Some(f()),
        _ => None,
    }
}

/// The element index of `gid` in a step's dispatch.
fn step_index(
    step: &crate::render::ExtractedStep,
    gid: UVec3,
    watch: Option<&DebugWatch>,
    images: &Assets<Image>,
    buffers: &Assets<ShaderBuffer>,
) -> u64 {
    match watch.and_then(|w| w.index) {
        Some(f) => f(gid),
        None => linear(
            gid,
            dispatch_extent(&step.dispatch, step.workgroup_size, images, buffers),
        ),
    }
}

/// `ComputeJob`, `ComputeSequence` and other type-erased jobs: the buffers of the dispatch
/// [`DebugThreadScope::step`] (the first by default).
pub(crate) fn collect_erased(
    sel: Res<DebugSelection>,
    scope: Res<DebugThreadScope>,
    jobs: Query<(&ErasedPlan, Option<&DebugWatch>)>,
    mut target: ResMut<ThreadTarget>,
    images: Res<Assets<Image>>,
    buffers: Res<Assets<ShaderBuffer>>,
) {
    let Some((job, gid)) = selected(&sel) else {
        return;
    };
    let Ok((plan, watch)) = jobs.get(job) else {
        return;
    };
    let n = scope.step.unwrap_or(0);
    let Some(step) = plan.steps.get(n as usize) else {
        return;
    };
    let Some(bindings) = step_bindings(step) else {
        return;
    };
    let index = step_index(step, gid, watch, &images, &buffers);
    set_target(
        &mut target,
        job,
        n,
        None,
        index,
        target_buffers(&bindings, &step.resources, &buffers),
    );
}

/// A `GpuCommands` dispatch selected by its label ([`DebugThreadScope::command`], job
/// `Entity::PLACEHOLDER`): only in the frames in which the command was planned.
pub(crate) fn collect_commands(
    sel: Res<DebugSelection>,
    scope: Res<DebugThreadScope>,
    planned: Res<crate::commands::PlannedCommands>,
    mut target: ResMut<ThreadTarget>,
    images: Res<Assets<Image>>,
    buffers: Res<Assets<ShaderBuffer>>,
) {
    let (Some((job, gid)), Some(name)) = (selected(&sel), scope.command.as_ref()) else {
        return;
    };
    let Some(c) = planned.cmds.iter().find(|c| &c.step.name == name) else {
        return;
    };
    let Some(bindings) = step_bindings(&c.step) else {
        return;
    };
    let index = step_index(&c.step, gid, None, &images, &buffers);
    set_target(
        &mut target,
        job,
        0,
        Some(name.clone()),
        index,
        target_buffers(&bindings, &c.step.resources, &buffers),
    );
}

/// Maintains the band buffer of the selected dispatch and its readback, and publishes the
/// elements to [`DebugReports::thread_bindings`].
#[allow(clippy::too_many_arguments)]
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
        // Selection changed (or ended): release everything.
        if let Some(b) = target.band.take() {
            commands.entity(b.mirror).try_despawn();
        }
        target.job = None;
        target.command = None;
        target.buffers.clear();
        reports.thread_bindings.clear();
        return;
    }
    // The band: `before` and `after` of each readable binding's element, in order.
    let mut entries = Vec::new();
    let mut at = crate::render::BAND_STAMP_BYTES;
    for b in target.buffers.iter().filter(|b| b.unreadable.is_none()) {
        entries.push(BandEntry {
            src: b.id,
            src_offset: target.index * b.elem_size,
            size: b.elem_size,
            before: at,
            after: at + b.elem_size,
        });
        at += 2 * b.elem_size;
    }
    let spec = BandSpec {
        dst: AssetId::default(),
        entries,
    };
    let same = target
        .band
        .as_ref()
        .is_some_and(|b| b.spec.entries == spec.entries && assets.get(b.spec.dst).is_some());
    if !same {
        if let Some(b) = target.band.take() {
            commands.entity(b.mirror).try_despawn();
        }
        if at > crate::render::BAND_STAMP_BYTES {
            let mut sb =
                ShaderBuffer::new(vec![0u32; (at / 4) as usize], RenderAssetUsages::default());
            sb.buffer_usage =
                BufferUsages::STORAGE | BufferUsages::COPY_DST | BufferUsages::COPY_SRC;
            sb.label = "prism_debug_thread_band".into();
            let handle = assets.add(sb);
            let mirror = commands
                .spawn((
                    CpuMirror::new(&GpuBuffer::<DebugWord>::from_handle(handle.clone())),
                    Name::new("prism_debug_thread_band_mirror"),
                ))
                .id();
            target.band = Some(Band {
                spec: Arc::new(BandSpec {
                    dst: handle.id(),
                    entries: spec.entries,
                }),
                _handle: handle,
                mirror,
            });
        }
    }
    let band = target.band.as_ref().and_then(|b| {
        let m = mirrors.get(b.mirror).ok()?;
        Some((b, m.latest()?, m.frame()))
    });
    let mut out = Vec::with_capacity(target.buffers.len());
    let mut next = 0;
    for b in &target.buffers {
        let mut binding = ThreadBinding {
            name: b.name.clone(),
            element_type: b.wgsl_type.clone(),
            index: target.index,
            before: None,
            after: None,
            frame: 0,
            fields: b.fields.clone(),
            error: b.unreadable.clone(),
        };
        if b.unreadable.is_none() {
            let entry = next;
            next += 1;
            let Some((band, words, frame)) = band else {
                continue;
            };
            // The stamp is 0 until the dispatch has run once.
            if words.first().is_none_or(|w| w.w == 0) {
                continue;
            }
            let bytes: &[u8] = bytemuck::cast_slice(prism_debug::words(words));
            let e = &band.spec.entries[entry];
            let get = |at: u64| {
                bytes
                    .get(at as usize..(at + e.size) as usize)
                    .map(<[u8]>::to_vec)
            };
            binding.before = get(e.before);
            binding.after = get(e.after);
            binding.frame = frame;
        }
        out.push(binding);
    }
    reports.thread_bindings = out;
}

/// Registers the common systems (once).
pub(crate) fn install(app: &mut App) {
    prism_debug::install(app);
    if !prism_debug::ENABLED || app.world().contains_resource::<ThreadTarget>() {
        return;
    }
    app.init_resource::<ThreadTarget>().add_systems(
        PreUpdate,
        (collect_erased, collect_commands, update_mirrors)
            .chain()
            .after(bevy::asset::AssetEventSystems),
    );
}

/// Registers the buffer collection for `K`'s jobs.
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
