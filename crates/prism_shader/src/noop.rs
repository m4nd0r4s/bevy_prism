//! No-op guard for shaders that are generated from another asset (`.pgraph`, prism-c9z.26).
//!
//! Bevy's `extract_shaders` calls `PipelineCache::set_shader` on **every**
//! `AssetEvent<Shader>::Modified` and re-queues the dependent pipelines even when the source is
//! identical (`bevy_render` `pipeline_cache.rs`, finding of spike G0). A generated shader changes
//! asset for edits that leave its text alone: moving a node of a graph, the echo of the editor's
//! own save, a param default (the file changes, the text does not). Without a guard each of them
//! rebuilds the pipelines.
//!
//! [`GeneratedShaders`] flags shaders by path extension (the `.pgraph` loader flags `pgraph`).
//! [`drop_noop_shader_events`] runs after the asset events are written and before the shader gate
//! and the render world read them, and turns a `Modified` whose text equals the last one it saw
//! into an `AssetEvent::LoadedWithDependencies` (a reload finishing, which is also what Bevy sends
//! for it and which `extract_shaders` ignores). The message is **changed in place**, never
//! drained and written back: a rewritten message gets a new id, and a reader that had read the
//! old one would see it twice. A reader ordered before the guard sees the original `Modified`
//! once, as before.

use bevy::asset::AssetId;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;

/// Which shaders are generated from another asset and must not be rebuilt for an unchanged text.
#[derive(Resource, Default, Debug, Clone)]
pub struct GeneratedShaders {
    extensions: Vec<String>,
}

impl GeneratedShaders {
    /// Flags every shader whose path ends in `.<extension>` (`pgraph`).
    pub fn flag_extension(&mut self, extension: &str) {
        let e = extension.trim_start_matches('.').to_string();
        if !self.extensions.contains(&e) {
            self.extensions.push(e);
        }
    }

    /// `true` if the shader at `path` is flagged.
    pub fn is_generated(&self, path: &str) -> bool {
        self.extensions.iter().any(|e| {
            path.len() > e.len() + 1
                && path.ends_with(e.as_str())
                && path[..path.len() - e.len()].ends_with('.')
        })
    }

    /// `true` if nothing is flagged (the guard has nothing to do).
    pub fn is_empty(&self) -> bool {
        self.extensions.is_empty()
    }
}

/// What the guard did.
#[derive(Resource, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoopGuardStats {
    /// `Modified` events of flagged shaders removed because the text was unchanged.
    pub dropped: u64,
}

fn text_hash(text: &str) -> u64 {
    // FNV-1a.
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in text.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Replaces the `Modified` events of flagged shaders whose text did not change (see the
/// [module](self)).
pub fn drop_noop_shader_events(
    mut events: MessageMutator<AssetEvent<Shader>>,
    shaders: Res<Assets<Shader>>,
    generated: Res<GeneratedShaders>,
    mut stats: ResMut<NoopGuardStats>,
    mut last: Local<HashMap<AssetId<Shader>, u64>>,
) {
    if generated.is_empty() {
        events.clear();
        return;
    }
    let mut dropped = 0;
    for e in events.read() {
        match *e {
            AssetEvent::Added { id } | AssetEvent::Modified { id } => {
                let Some(shader) = shaders.get(id).filter(|s| generated.is_generated(&s.path))
                else {
                    continue;
                };
                let h = text_hash(shader.source.as_str());
                let same = last.insert(id, h) == Some(h);
                if same && matches!(*e, AssetEvent::Modified { .. }) {
                    *e = AssetEvent::LoadedWithDependencies { id };
                    dropped += 1;
                }
            }
            AssetEvent::Removed { id } => {
                last.remove(&id);
            }
            _ => {}
        }
    }
    stats.dropped += dropped;
}
