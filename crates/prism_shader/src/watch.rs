//! Shader watching: reflection cached per `(shader, shader_defs)` and error detection, including
//! imports of nonexistent modules (which Bevy leaves pending forever).
//!
//! ## Cost
//!
//! Only the shaders registered with [`ShaderWatch::watch`] are watched (`prism_compute` registers
//! the kernel shaders; users can register their own). Recomposition only happens when an
//! `AssetEvent<Shader>` arrives (load, hot reload, new/changed generated module) or when a shader
//! has just been registered. Otherwise, the system only walks the entries with a pending import
//! to count frames.
//!
//! ## Missing import
//!
//! A `ModuleNotFound` can be transient: the imported file is still loading, or the generated
//! module has yet to be registered. So the error is only emitted after
//! [`ShaderWatch::missing_import_grace_frames`] consecutive frames without the module showing up.

use bevy::asset::AssetId;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use prism_bevy_compat::shader::ShaderDefVal;

use crate::diagnostic::{ShaderDiagnostic, ShaderError};
use crate::reflection::{MISSING_IMPORT, ReflectOptions, ShaderReflection, reflect_with};

type WatchKey = (AssetId<Shader>, Vec<ShaderDefVal>);

/// Watched state of a shader.
#[derive(Debug)]
pub enum WatchStatus {
    /// Not checked yet (or the asset has not loaded yet).
    Pending,
    /// Composes and validates; the reflection is available.
    Ok(Box<ShaderReflection>),
    /// Failed (the diagnostic was already emitted as a [`ShaderError`], except for an import
    /// still in its grace period).
    Err(ShaderDiagnostic),
}

#[derive(Debug)]
struct WatchEntry {
    // Keeps the shader alive while watched.
    _handle: Handle<Shader>,
    dirty: bool,
    status: WatchStatus,
    /// Frame in which the missing import was first seen (consecutively).
    missing_since: Option<u32>,
    reported: Option<ShaderDiagnostic>,
}

/// Shaders watched by Prism.
#[derive(Resource, Debug)]
pub struct ShaderWatch {
    /// How many consecutive frames an import must stay unresolved before it becomes an error.
    /// Default: 60.
    pub missing_import_grace_frames: u32,
    /// Reflection options (naga capabilities).
    pub options: ReflectOptions,
    entries: HashMap<WatchKey, WatchEntry>,
    /// Changes whenever some state changes (see [`Self::generation`]).
    generation: u64,
}

impl Default for ShaderWatch {
    fn default() -> Self {
        Self {
            missing_import_grace_frames: 60,
            options: ReflectOptions::default(),
            entries: HashMap::default(),
            generation: 0,
        }
    }
}

impl ShaderWatch {
    /// Starts watching `shader` composed with `shader_defs`. Idempotent.
    pub fn watch(&mut self, shader: &Handle<Shader>, shader_defs: Vec<ShaderDefVal>) {
        let generation = &mut self.generation;
        self.entries
            .entry((shader.id(), shader_defs))
            .or_insert_with(|| {
                *generation += 1;
                WatchEntry {
                    _handle: shader.clone(),
                    dirty: true,
                    status: WatchStatus::Pending,
                    missing_since: None,
                    reported: None,
                }
            });
    }

    /// Stops watching `shader` with `shader_defs`.
    pub fn unwatch(&mut self, shader: impl Into<AssetId<Shader>>, shader_defs: &[ShaderDefVal]) {
        if self
            .entries
            .remove(&(shader.into(), shader_defs.to_vec()))
            .is_some()
        {
            self.generation += 1;
        }
    }

    /// Counter that changes whenever the state of some entry may have changed (entry added,
    /// removed or checked again). Lets callers that query [`Self::status`] every frame skip the
    /// query while it does not change.
    #[doc(hidden)]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Current state of `shader` with `shader_defs`, if watched.
    pub fn status(
        &self,
        shader: impl Into<AssetId<Shader>>,
        shader_defs: &[ShaderDefVal],
    ) -> Option<&WatchStatus> {
        self.entries
            .get(&(shader.into(), shader_defs.to_vec()))
            .map(|e| &e.status)
    }

    /// Cached reflection of `shader` with `shader_defs`, if it composed without error.
    pub fn reflection(
        &self,
        shader: impl Into<AssetId<Shader>>,
        shader_defs: &[ShaderDefVal],
    ) -> Option<&ShaderReflection> {
        match self.status(shader, shader_defs)? {
            WatchStatus::Ok(r) => Some(r),
            _ => None,
        }
    }

    /// Number of watched shaders.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` if no shader is watched.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// [`App`] extension for watching shaders.
pub trait ShaderWatchAppExt {
    /// Watches `shader` with `shader_defs` (see [`ShaderWatch::watch`]).
    fn watch_shader(
        &mut self,
        shader: &Handle<Shader>,
        shader_defs: Vec<ShaderDefVal>,
    ) -> &mut Self;
}

impl ShaderWatchAppExt for App {
    fn watch_shader(
        &mut self,
        shader: &Handle<Shader>,
        shader_defs: Vec<ShaderDefVal>,
    ) -> &mut Self {
        self.world_mut()
            .get_resource_or_init::<ShaderWatch>()
            .watch(shader, shader_defs);
        self
    }
}

/// System: recomposes the watched shaders when something changes and emits [`ShaderError`].
pub fn check_watched_shaders(
    mut events: MessageReader<AssetEvent<Shader>>,
    shaders: Res<Assets<Shader>>,
    mut watch: ResMut<ShaderWatch>,
    mut errors: MessageWriter<ShaderError>,
    mut frame: Local<u32>,
) {
    *frame = frame.wrapping_add(1);
    let now = *frame;
    let changed = events.read().count() > 0;
    let grace = watch.missing_import_grace_frames;
    let ShaderWatch {
        options,
        entries,
        generation,
        ..
    } = &mut *watch;
    // The same error in several variants (different defs) of the same shader is emitted only once.
    let mut emitted: Vec<ShaderDiagnostic> = Vec::new();
    for ((id, defs), entry) in entries.iter_mut() {
        if changed {
            entry.dirty = true;
        }
        if entry.dirty {
            entry.dirty = false;
            *generation += 1;
            if shaders.get(*id).is_none() {
                // Still loading: the load `AssetEvent` marks it again.
                entry.status = WatchStatus::Pending;
                continue;
            }
            match reflect_with(&shaders, *id, defs, options) {
                Ok(r) => {
                    entry.status = WatchStatus::Ok(Box::new(r));
                    entry.missing_since = None;
                    entry.reported = None;
                }
                Err(d) => {
                    let missing = d.code.as_deref() == Some(MISSING_IMPORT);
                    if missing {
                        entry.missing_since.get_or_insert(now);
                    } else {
                        entry.missing_since = None;
                    }
                    entry.status = WatchStatus::Err(d);
                }
            }
        }
        let WatchStatus::Err(d) = &entry.status else {
            continue;
        };
        let due = match entry.missing_since {
            Some(since) => now.wrapping_sub(since) >= grace,
            None => true,
        };
        if due && entry.reported.as_ref() != Some(d) {
            if !emitted.contains(d) {
                error!("{d}");
                errors.write(ShaderError(d.clone()));
                emitted.push(d.clone());
            }
            entry.reported = Some(d.clone());
        }
    }
}
