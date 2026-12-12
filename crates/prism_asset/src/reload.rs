//! A reload signal for Prism's own asset types (prism-az1.127).
//!
//! Bevy tells you that *an asset* changed; it does not tell you that a Prism surface material, a
//! VFX or a shader graph was **reloaded**, or that the reload failed. [`PrismAssetReloaded`] is one
//! [`Message`] per reload with the asset path, the [`PrismAssetKind`] and the outcome. It is sent
//! by the asset crates themselves, so a game **without the inspector** gets it too (a launcher, a
//! hot-reload confirmation in an editor, a test, a log line).
//!
//! | Kind | Files | Sent by |
//! |---|---|---|
//! | [`PrismAssetKind::SurfaceMaterial`] | `.mat.ron` | `prism_asset` (the material was read again and replaced) |
//! | [`PrismAssetKind::Shader`] | the `.wesl` of a surface material, a kernel, a post effect | the shader gate (accepted or rolled back) or, for a shader no pipeline uses, the reload itself |
//! | [`PrismAssetKind::Vfx`] | `.vfx.ron` | `prism_vfx` |
//! | [`PrismAssetKind::Graph`] | `.pgraph`, as a shader or as a material | the shader gate / the material reload |
//!
//! A reload that **failed** (the file does not parse, the graph does not compile, the shader does
//! not pass the gate and the last good version is kept) is the same message with `result: Err(..)`.
//! The first load of an asset is not a reload and sends nothing, except when it fails.
//!
//! ```no_run
//! # use bevy::prelude::*;
//! # use prism_asset::PrismAssetReloaded;
//! fn confirm(mut reloads: MessageReader<PrismAssetReloaded>) {
//!     for r in reloads.read() {
//!         match &r.result {
//!             Ok(()) => info!("{:?} `{}` reloaded", r.kind, r.path),
//!             Err(e) => warn!("{:?} `{}` did not reload: {e}", r.kind, r.path),
//!         }
//!     }
//! }
//! ```
//!
//! Limits: a graph edit that leaves the generated WESL unchanged (a moved node, a comment) is
//! dropped by the no-op guard and reloads nothing, so it sends nothing; a graph that is both a
//! typed material's shader and a dynamic material reports once per asset it reloads.

use std::collections::HashSet;

use bevy::asset::{AssetEvent, AssetId, AssetServer, UntypedAssetLoadFailedEvent};
use bevy::prelude::*;
use prism_shader::{ShaderError, ShaderGate, ShaderGateSystems};

/// What kind of Prism asset was reloaded.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PrismAssetKind {
    /// A surface material file (`.mat.ron`).
    SurfaceMaterial,
    /// A WESL source (`.wesl`): the shader of a surface material, a kernel or a post effect.
    Shader,
    /// A VFX effect (`.vfx.ron`).
    Vfx,
    /// A shader graph (`.pgraph`), loaded as a shader or as a material.
    Graph,
}

impl PrismAssetKind {
    /// The kind of the file at `path`, from its name; `None` for a file Prism does not reload.
    pub fn of_path(path: &str) -> Option<Self> {
        if path.ends_with(".mat.ron") {
            Some(Self::SurfaceMaterial)
        } else if path.ends_with(".vfx.ron") {
            Some(Self::Vfx)
        } else if path.ends_with(".pgraph") {
            Some(Self::Graph)
        } else if path.ends_with(".wesl") {
            Some(Self::Shader)
        } else {
            None
        }
    }
}

/// A Prism asset was reloaded (or failed to). One message per reload; see the [module](self).
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct PrismAssetReloaded {
    /// The asset path, as the `AssetServer` spells it (`materials/rock.mat.ron`).
    pub path: String,
    /// The kind of asset.
    pub kind: PrismAssetKind,
    /// `Ok` when the new version is in use; `Err` with the first line of the diagnostic when the
    /// reload failed (the previous version is kept where Prism can keep it).
    pub result: Result<(), String>,
}

impl PrismAssetReloaded {
    /// A successful reload.
    pub fn ok(path: impl Into<String>, kind: PrismAssetKind) -> Self {
        Self {
            path: path.into(),
            kind,
            result: Ok(()),
        }
    }

    /// A failed reload.
    pub fn failed(path: impl Into<String>, kind: PrismAssetKind, error: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            kind,
            result: Err(error.into()),
        }
    }

    /// Whether the new version is in use.
    pub fn is_ok(&self) -> bool {
        self.result.is_ok()
    }
}

/// The path with `/` separators and without a label.
pub(crate) fn path_string(path: &bevy::asset::AssetPath<'_>) -> String {
    path.path().to_string_lossy().replace('\\', "/")
}

/// Registers [`PrismAssetReloaded`] and the systems that send it for shaders, graphs and failed
/// loads. Added by [`MatHotReloadPlugin`](crate::MatHotReloadPlugin), by `PgraphPlugin` and by
/// `prism_vfx`'s plugin when they are; add it yourself only to listen without any of them.
pub struct PrismReloadPlugin;

impl Plugin for PrismReloadPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PrismAssetReloaded>()
            .add_message::<ShaderError>()
            .add_systems(
                PostUpdate,
                (
                    report_shader_reloads
                        .after(ShaderGateSystems)
                        .run_if(resource_exists::<Messages<AssetEvent<Shader>>>),
                    report_failed_loads,
                ),
            );
    }
}

/// Adds [`PrismReloadPlugin`] once.
pub(crate) fn ensure_plugin(app: &mut App) {
    if !app.is_plugin_added::<PrismReloadPlugin>() {
        app.add_plugins(PrismReloadPlugin);
    }
}

/// `PostUpdate`, after the gate: a shader the gate checked is a reload that passed or was rolled
/// back; a shader no pipeline uses is a reload as soon as it is `Modified`. The echo of the gate's
/// own rollback (the good source put back) is not a reload.
fn report_shader_reloads(
    mut events: MessageReader<AssetEvent<Shader>>,
    gate: Option<Res<ShaderGate>>,
    server: Res<AssetServer>,
    mut out: MessageWriter<PrismAssetReloaded>,
    mut checked_seen: Local<u64>,
    mut echoes: Local<HashSet<AssetId<Shader>>>,
) {
    let mut reported: HashSet<AssetId<Shader>> = HashSet::new();
    if let Some(gate) = gate {
        let reports = gate.reports();
        let checked = gate.stats().checked;
        let new = checked
            .saturating_sub(*checked_seen)
            .min(reports.len() as u64) as usize;
        *checked_seen = checked;
        for r in &reports[reports.len() - new..] {
            let path = server
                .get_path(r.shader)
                .map_or_else(|| r.path.clone(), |p| path_string(&p));
            let Some(kind) = PrismAssetKind::of_path(&path) else {
                continue;
            };
            reported.insert(r.shader);
            if r.accepted {
                out.write(PrismAssetReloaded::ok(path, kind));
            } else {
                echoes.insert(r.shader);
                let first = r
                    .diagnostics
                    .first()
                    .map(|d| d.message.lines().next().unwrap_or_default().to_string())
                    .unwrap_or_else(|| "the shader does not compile".to_string());
                out.write(PrismAssetReloaded::failed(path, kind, first));
            }
        }
    }
    for e in events.read() {
        let AssetEvent::Modified { id } = e else {
            continue;
        };
        if reported.contains(id) || echoes.remove(id) {
            continue;
        }
        let Some(path) = server.get_path(*id).map(|p| path_string(&p)) else {
            continue; // an internal shader: nothing on disk reloaded it
        };
        if let Some(kind @ (PrismAssetKind::Shader | PrismAssetKind::Graph)) =
            PrismAssetKind::of_path(&path)
        {
            out.write(PrismAssetReloaded::ok(path, kind));
        }
    }
}

/// A load that failed for a Prism file (the file does not parse, the graph does not compile).
/// Bevy retries a failed reload as an untyped load, which fails again with another loader's name:
/// the same path failing again within a few frames is one failure.
fn report_failed_loads(
    mut failed: MessageReader<UntypedAssetLoadFailedEvent>,
    mut out: MessageWriter<PrismAssetReloaded>,
    mut frame: Local<u32>,
    mut recent: Local<Vec<(String, u32)>>,
) {
    *frame += 1;
    recent.retain(|(_, f)| *frame - f <= 3);
    for f in failed.read() {
        let path = path_string(&f.path);
        let Some(kind) = PrismAssetKind::of_path(&path) else {
            continue;
        };
        if recent.iter().any(|(p, _)| *p == path) {
            continue;
        }
        recent.push((path.clone(), *frame));
        out.write(PrismAssetReloaded::failed(
            path,
            kind,
            first_line_of(&f.error.to_string()),
        ));
    }
}

/// The loader's own message: Bevy's `Failed to load asset '..' with asset loader '..': <this>`
/// without its prefix, first line only.
fn first_line_of(text: &str) -> String {
    let body = text
        .split_once("asset loader '")
        .and_then(|(_, rest)| rest.split_once("': "))
        .map_or(text, |(_, msg)| msg);
    body.lines().next().unwrap_or_default().trim().to_string()
}
