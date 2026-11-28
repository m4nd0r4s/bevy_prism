//! Shader validation gate with rollback (`docs/phase-4-design.md` §3.2, prism-sjr.20).
//!
//! In Bevy 0.20.1 a modified `Shader` re-queues the dependent pipelines **under the same id**;
//! if the new source does not compile, the pipeline becomes `Err` and the material disappears
//! until the next change (B2, spike S3c). The gate prevents this: when an
//! `AssetEvent<Shader>::Modified` arrives for a shader that belongs to the import closure of some
//! Prism pipeline (label `prism_*`), it recomposes **all** dependent pipelines on the CPU, with
//! the `shader_defs` of every variant seen so far (the same composition as the `ShaderCache`,
//! [`crate::reflect_with`]), validates with naga and runs the extra validators (`prism_material`
//! registers the binding validation of the user module).
//!
//! - **Valid:** the source becomes the new "last good" one.
//! - **Invalid:** the last good one goes back into `Assets<Shader>` **in the same frame**, before
//!   extract. Bevy's extract clones from `Assets` on the event (`pipeline_cache.rs:947-990`), so
//!   the render world only sees the good source: no frame without a draw. The errors come out as
//!   [`ShaderError`] with file:line and in the log. The rejected source is kept and **retried**
//!   when another shader in the same closure is accepted (e.g. the `.wesl` uses a param that the
//!   `.mat.ron` has not declared yet; when the generated module changes, the `.wesl` goes in).
//!
//! **Derived shaders:** when the new source changes shaders generated from it (a surface
//! material's templates depend on the user module's `vertex()`/`Varyings` hook), a
//! [`GatePreview`] returns the regenerated versions; validation composes with them in place of
//! the current ones (swapped without an event and swapped back right after). So removing
//! `vertex()` is validated against the new templates, not the old ones that still call
//! `user::vertex` (prism-sjr.23). Actually applying the derived shaders is still up to their
//! owner, after the gate accepts.
//!
//! Cost: none without a shader `Modified`; with one, the composition of each dependent variant
//! (milliseconds). The seen pipelines come from the render world through a
//! [`PipelineShaders`] (stages of the `prism_*` pipelines and the `PipelineCache` global
//! defs).

use bevy::asset::AssetId;
use bevy::platform::collections::{HashMap, HashSet};
use bevy::prelude::*;
use prism_bevy_compat::pipelines::PipelineShaders;
use prism_bevy_compat::shader::{ShaderDefVal, import_closure};

use crate::diagnostic::{ShaderDiagnostic, ShaderError, ShaderSeverity};
use crate::reflection::reflect_with;
use crate::watch::ShaderWatch;

/// Label prefix of the pipelines protected by the gate (`prism_material_*`,
/// `prism_kernel_*`, ...).
pub const GATE_LABEL_PREFIX: &str = "prism_";

/// Extra validator: takes the world, the modified shader and the new source; returns diagnostics
/// (only those with `Error` severity reject).
pub type GateValidator =
    Box<dyn Fn(&World, AssetId<Shader>, &Shader) -> Vec<ShaderDiagnostic> + Send + Sync>;

/// Derived-shader preview: takes the world, the modified shader and the new source; returns the
/// shaders (id, source) the owner would regenerate if the source is accepted. Empty = no change.
pub type GatePreview =
    Box<dyn Fn(&World, AssetId<Shader>, &Shader) -> Vec<(AssetId<Shader>, Shader)> + Send + Sync>;

/// System set of the gate (`PostUpdate`, after `AssetEventSystems`). Anything that reads
/// `Assets<Shader>` in response to `AssetEvent<Shader>` must run after it.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ShaderGateSystems;

/// Gate counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GateStats {
    /// Changes checked.
    pub checked: u64,
    /// Accepted.
    pub accepted: u64,
    /// Rejected (rolled back).
    pub rejected: u64,
    /// Rejected sources retried after another accepted change.
    pub retried: u64,
}

/// Result of the last check.
#[derive(Clone, Debug)]
pub struct GateReport {
    /// Modified shader.
    pub shader: AssetId<Shader>,
    /// Shader path (`Shader::path`).
    pub path: String,
    /// Pipelines (label) whose root shader depends on the modified one; only these were recomposed.
    pub pipelines: Vec<String>,
    /// Compositions validated (roots × variants).
    pub compositions: usize,
    /// `true` = accepted.
    pub accepted: bool,
    /// Errors (empty if accepted).
    pub diagnostics: Vec<ShaderDiagnostic>,
}

/// The gate (a main world resource). See the [module](self).
#[derive(Resource)]
pub struct ShaderGate {
    /// On/off (default: on). When off, an invalid shader reaches the `PipelineCache`, as in
    /// plain Bevy.
    pub enabled: bool,
    roots: HashMap<AssetId<Shader>, Vec<Vec<ShaderDefVal>>>,
    labels: HashMap<AssetId<Shader>, Vec<String>>,
    last_good: HashMap<AssetId<Shader>, Shader>,
    rejected: HashMap<AssetId<Shader>, Shader>,
    /// Original → copies used as pipeline roots (dynamic kernels).
    aliases: HashMap<AssetId<Shader>, Vec<AssetId<Shader>>>,
    alias_pending: Vec<AssetId<Shader>>,
    validators: Vec<GateValidator>,
    previews: Vec<GatePreview>,
    stats: GateStats,
    reports: Vec<GateReport>,
}

impl Default for ShaderGate {
    fn default() -> Self {
        Self {
            enabled: true,
            roots: HashMap::default(),
            labels: HashMap::default(),
            last_good: HashMap::default(),
            rejected: HashMap::default(),
            aliases: HashMap::default(),
            alias_pending: Vec::new(),
            validators: Vec::new(),
            previews: Vec::new(),
            stats: GateStats::default(),
            reports: Vec::new(),
        }
    }
}

impl ShaderGate {
    /// Adds an extra validator.
    pub fn add_validator(&mut self, v: GateValidator) {
        self.validators.push(v);
    }

    /// Adds a derived-shader preview (see the [module](self)).
    pub fn add_preview(&mut self, p: GatePreview) {
        self.previews.push(p);
    }

    /// `copy` is a copy of `original` used as a pipeline root (`prism_compute` makes one copy
    /// per layout for `ComputeJob`s): a `Modified` of `original` is validated by composing
    /// `original` with the defs of the seen variants of `copy`, and if rejected it rolls back to
    /// the last good source like any protected shader.
    pub fn alias(&mut self, original: AssetId<Shader>, copy: AssetId<Shader>) {
        let v = self.aliases.entry(original).or_default();
        if !v.contains(&copy) {
            v.push(copy);
        }
        self.alias_pending.push(original);
    }

    /// Forgets a shader that no longer exists (the copy of a released `ComputeJob`,
    /// prism-3xc.12): alias, seen variants, last good source and rejected source.
    pub fn forget(&mut self, shader: AssetId<Shader>) {
        for copies in self.aliases.values_mut() {
            copies.retain(|c| *c != shader);
        }
        self.aliases.retain(|_, v| !v.is_empty());
        self.roots.remove(&shader);
        self.labels.remove(&shader);
        self.last_good.remove(&shader);
        self.rejected.remove(&shader);
    }

    /// Counters.
    pub fn stats(&self) -> GateStats {
        self.stats
    }

    /// Reports of the checks, oldest to newest (up to 64).
    pub fn reports(&self) -> &[GateReport] {
        &self.reports
    }

    /// `true` if `shader` belongs to the closure of some protected pipeline (has a last good
    /// source stored).
    pub fn protects(&self, shader: impl Into<AssetId<Shader>>) -> bool {
        self.last_good.contains_key(&shader.into())
    }

    /// Known root shaders (stages of `prism_*` pipelines) and how many variants of each.
    pub fn roots(&self) -> impl Iterator<Item = (AssetId<Shader>, usize)> + '_ {
        self.roots.iter().map(|(id, v)| (*id, v.len()))
    }

    /// `true` if there is a rejected source pending for `shader`.
    pub fn has_rejected(&self, shader: impl Into<AssetId<Shader>>) -> bool {
        self.rejected.contains_key(&shader.into())
    }

    fn push_report(&mut self, r: GateReport) {
        if self.reports.len() >= 64 {
            self.reports.remove(0);
        }
        self.reports.push(r);
    }

    /// Import closure of `root` (composed with the defs of the first seen variant).
    fn closure(
        &self,
        shaders: &Assets<Shader>,
        root: AssetId<Shader>,
        globals: &[ShaderDefVal],
    ) -> Vec<AssetId<Shader>> {
        let mut defs = globals.to_vec();
        if let Some(v) = self.roots.get(&root).and_then(|v| v.first()) {
            defs.extend(v.iter().cloned());
        }
        import_closure(shaders, root, &defs)
    }

    /// Absorbs the new stages from the tap and stores the current source of each new root's
    /// closure.
    fn absorb(&mut self, shaders: &Assets<Shader>, tap: &PipelineShaders) {
        let globals = tap.global_defs().unwrap_or_default();
        let mut new_roots = HashSet::new();
        for s in tap.take_new() {
            let variants = self.roots.entry(s.shader).or_default();
            if !variants.contains(&s.defs) {
                variants.push(s.defs);
            }
            let labels = self.labels.entry(s.shader).or_default();
            if !labels.contains(&s.label) {
                labels.push(s.label);
            }
            new_roots.insert(s.shader);
        }
        for root in new_roots {
            self.snapshot_closure(shaders, root, &globals);
        }
        for original in std::mem::take(&mut self.alias_pending) {
            if let Some(s) = shaders.get(original)
                && !self.last_good.contains_key(&original)
            {
                self.last_good.insert(original, s.clone());
            }
        }
    }

    fn snapshot_closure(
        &mut self,
        shaders: &Assets<Shader>,
        root: AssetId<Shader>,
        globals: &[ShaderDefVal],
    ) {
        for id in self.closure(shaders, root, globals) {
            if let Some(s) = shaders.get(id)
                && !self.last_good.contains_key(&id)
            {
                self.last_good.insert(id, s.clone());
            }
        }
    }
}

/// Swaps the sources of `shaders` in `Assets<Shader>` without an `AssetEvent` and returns the
/// ones that were there (to undo with another call).
fn swap_untracked(
    world: &mut World,
    shaders: Vec<(AssetId<Shader>, Shader)>,
) -> Vec<(AssetId<Shader>, Shader)> {
    let mut assets = world.resource_mut::<Assets<Shader>>();
    shaders
        .into_iter()
        .filter_map(|(id, s)| {
            let slot = assets.get_mut_untracked(id)?;
            Some((id, std::mem::replace(slot, s)))
        })
        .collect()
}

fn same_source(a: &Shader, b: &Shader) -> bool {
    a.source.as_str() == b.source.as_str() && a.shader_defs == b.shader_defs
}

/// Registers the gate: resource, render world tap and the system. Called by
/// [`PrismShaderPlugin`](crate::PrismShaderPlugin).
pub(crate) fn install(app: &mut App) {
    app.init_resource::<ShaderGate>();
    if !app.world().contains_resource::<PipelineShaders>() {
        prism_bevy_compat::pipelines::install_pipeline_shader_tap(app, GATE_LABEL_PREFIX);
    }
}

/// The gate system (exclusive; `PostUpdate`, [`ShaderGateSystems`]).
pub fn gate_shader_changes(
    world: &mut World,
    mut cursor: Local<bevy::ecs::message::MessageCursor<AssetEvent<Shader>>>,
) {
    let Some(mut gate) = world.remove_resource::<ShaderGate>() else {
        return;
    };
    run_gate(world, &mut gate, &mut cursor);
    world.insert_resource(gate);
}

fn run_gate(
    world: &mut World,
    gate: &mut ShaderGate,
    cursor: &mut bevy::ecs::message::MessageCursor<AssetEvent<Shader>>,
) {
    let Some(shaders) = world.get_resource::<Assets<Shader>>() else {
        return;
    };
    if let Some(tap) = world.get_resource::<PipelineShaders>() {
        gate.absorb(shaders, tap);
    }
    let modified: Vec<AssetId<Shader>> = {
        let Some(events) = world.get_resource::<Messages<AssetEvent<Shader>>>() else {
            return;
        };
        let mut seen = Vec::new();
        for e in cursor.read(events) {
            if let AssetEvent::Modified { id } = e
                && !seen.contains(id)
            {
                seen.push(*id);
            }
        }
        seen
    };
    if modified.is_empty() || !gate.enabled {
        // Disabled: track the new source as "good" so re-enabling does not revert it.
        if !gate.enabled {
            let shaders = world.resource::<Assets<Shader>>();
            for id in modified {
                if let (Some(s), true) = (shaders.get(id), gate.last_good.contains_key(&id)) {
                    gate.last_good.insert(id, s.clone());
                }
            }
        }
        return;
    }
    let globals = world
        .get_resource::<PipelineShaders>()
        .and_then(PipelineShaders::global_defs)
        .unwrap_or_default();
    let options = world
        .get_resource::<ShaderWatch>()
        .map(|w| w.options.clone())
        .unwrap_or_default();

    for id in modified {
        let shaders = world.resource::<Assets<Shader>>();
        let Some(current) = shaders.get(id).cloned() else {
            continue;
        };
        let Some(good) = gate.last_good.get(&id) else {
            continue;
        };
        if same_source(good, &current) {
            // The echo of our own rollback (or a reload with no change).
            continue;
        }
        gate.stats.checked += 1;
        // Derived shaders regenerated for the new source, replacing the current ones only
        // during validation.
        let derived: Vec<(AssetId<Shader>, Shader)> = gate
            .previews
            .iter()
            .flat_map(|p| p(world, id, &current))
            .collect();
        let swapped = swap_untracked(world, derived);
        let shaders = world.resource::<Assets<Shader>>();
        // Affected roots: those with `id` in their closure (or that are copies of `id`).
        let copies = gate.aliases.get(&id).cloned().unwrap_or_default();
        let affected: Vec<AssetId<Shader>> = gate
            .roots
            .keys()
            .copied()
            .filter(|root| {
                *root == id
                    || copies.contains(root)
                    || gate.closure(shaders, *root, &globals).contains(&id)
            })
            .collect();
        let mut diagnostics: Vec<ShaderDiagnostic> = Vec::new();
        let mut compositions = 0;
        for root in &affected {
            for defs in &gate.roots[root] {
                compositions += 1;
                let mut all = globals.clone();
                all.extend(defs.iter().cloned());
                let target = if copies.contains(root) { id } else { *root };
                if let Err(d) = reflect_with(shaders, target, &all, &options) {
                    if !diagnostics.contains(&d) {
                        diagnostics.push(d);
                    }
                    // One invalid variant is enough for this root.
                    break;
                }
            }
        }
        for v in &gate.validators {
            for d in v(world, id, &current) {
                if d.severity == ShaderSeverity::Error && !diagnostics.contains(&d) {
                    diagnostics.push(d);
                }
            }
        }
        let pipelines: Vec<String> = affected
            .iter()
            .flat_map(|r| gate.labels.get(r).cloned().unwrap_or_default())
            .collect();
        // The derived shaders go back to what they were (the owner applies the new ones if
        // accepted).
        swap_untracked(world, swapped);
        let path = current.path.clone();
        if diagnostics.is_empty() {
            gate.stats.accepted += 1;
            gate.last_good.insert(id, current);
            gate.rejected.remove(&id);
            // The closure may have grown (new import).
            let shaders = world.resource::<Assets<Shader>>();
            for root in &affected {
                gate.snapshot_closure(shaders, *root, &globals);
            }
            // Retry rejected sources from the same closure: they go through the normal path on
            // the next frame (the `insert` produces a `Modified`).
            let retry: Vec<AssetId<Shader>> = gate
                .rejected
                .keys()
                .copied()
                .filter(|r| {
                    affected.iter().any(|root| {
                        *root == *r || gate.closure(shaders, *root, &globals).contains(r)
                    })
                })
                .collect();
            for r in retry {
                if let Some(src) = gate.rejected.remove(&r) {
                    gate.stats.retried += 1;
                    info!(
                        "prism: shader gate: retrying `{}` after the change in `{path}`",
                        src.path
                    );
                    let _ = world.resource_mut::<Assets<Shader>>().insert(r, src);
                }
            }
            gate.push_report(GateReport {
                shader: id,
                path,
                pipelines,
                compositions,
                accepted: true,
                diagnostics: Vec::new(),
            });
        } else {
            gate.stats.rejected += 1;
            let good = gate.last_good[&id].clone();
            let _ = world.resource_mut::<Assets<Shader>>().insert(id, good);
            warn!(
                "prism: `{path}` does not compile; keeping the last good version (shader gate, \
                 {} protected pipeline(s))",
                pipelines.len()
            );
            if let Some(mut errors) = world.get_resource_mut::<Messages<ShaderError>>() {
                for d in &diagnostics {
                    error!("{d}");
                    errors.write(ShaderError(d.clone()));
                }
            } else {
                for d in &diagnostics {
                    error!("{d}");
                }
            }
            gate.rejected.insert(id, current);
            gate.push_report(GateReport {
                shader: id,
                path,
                pipelines,
                compositions,
                accepted: false,
                diagnostics,
            });
        }
    }
}
