//! The [`Vfx`] asset: a visual effect as data. A set of emitters and tracks on a timeline, with
//! named parameters, a distance LOD and per-quality switches. It is built in code
//! (the fluent builder below) or loaded from a `.vfx.ron` (see [`ron`](crate::ron)), and a
//! [`VfxPlayer`](crate::VfxPlayer) plays a `Handle<Vfx>`.
//!
//! There is no derive: a `Vfx` names existing modules and materials (decision D8).
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_particles::Spawn;
//! use prism_vfx::prelude::*;
//! # #[derive(ParticleModule, Asset, TypePath, Clone)]
//! # #[particles(shader = "vfx/sparks.wesl", capacity = 2048)]
//! # struct Sparks { #[param] speed: f32 }
//! fn setup(
//!     mut commands: Commands,
//!     mut vfxs: ResMut<Assets<Vfx>>,
//!     mut sparks: ResMut<Assets<Sparks>>,
//! ) {
//!     let explosion = vfxs.add(
//!         Vfx::new()
//!             .duration(2.5)
//!             .param("color", LinearRgba::rgb(1.0, 0.45, 0.1))
//!             .param("scale", 1.0f32)
//!             .emitter(
//!                 "sparks",
//!                 VfxEmitter::new(
//!                     Emitter::new(sparks.add(Sparks { speed: 14.0 }))
//!                         .capacity(2048)
//!                         .spawn(Spawn::burst_at(0.02, 600))
//!                         .max_lifetime(1.5),
//!                 )
//!                 .bind("speed", "scale"),
//!             )
//!             .track(
//!                 LightTrack::new(ParticleCurve::keys([(0.0, 0.0), (0.03, 80_000.0), (0.5, 0.0)]))
//!                     .color_param("color"),
//!             )
//!             .track(CameraShakeTrack::new(0.4, 0.35)),
//!     );
//!     commands
//!         .play_vfx(explosion, Transform::from_xyz(0.0, 1.0, 0.0))
//!         .insert(Name::new("explosion"));
//! }
//! ```

use bevy::prelude::*;
use prism_particles::Emitter;

use crate::params::{self, ParamDef, ParamSlot, ParamValue};
use crate::player::EmitterSet;
use crate::quality::{Lod, QualityLevel};
use crate::tracks::Track;

/// An emitter of a [`Vfx`]: the [`Emitter`] plus what only a system adds, the bindings of Vfx
/// parameters to the emitter's module and the quality the emitter needs.
#[derive(Clone, Debug)]
pub struct VfxEmitter {
    pub(crate) emitter: Emitter,
    pub(crate) binds: Vec<(String, String)>,
    pub(crate) min_quality: QualityLevel,
}

impl VfxEmitter {
    /// An emitter that is always on, with no bindings.
    pub fn new(emitter: Emitter) -> Self {
        Self {
            emitter,
            binds: Vec::new(),
            min_quality: QualityLevel::Low,
        }
    }

    /// Binds the module's `#[param]` field `field` to the Vfx parameter `param`: the module's value
    /// follows the parameter's. The module asset is shared by every player of the Vfx, so this is
    /// **set-level** (see [`VfxSetParams`](crate::VfxSetParams)); the types must agree (`f32`,
    /// `vec2`, `vec3`, `vec4`, or a color for a color or `vec4` field).
    pub fn bind(mut self, field: impl Into<String>, param: impl Into<String>) -> Self {
        self.binds.push((field.into(), param.into()));
        self
    }

    /// The emitter only plays when the global quality is at least `level`.
    pub fn min_quality(mut self, level: QualityLevel) -> Self {
        self.min_quality = level;
        self
    }

    /// The emitter.
    pub fn emitter(&self) -> &Emitter {
        &self.emitter
    }

    /// The `(module field, parameter)` bindings.
    pub fn binds(&self) -> &[(String, String)] {
        &self.binds
    }

    /// The lowest quality level the emitter plays at.
    pub fn quality(&self) -> QualityLevel {
        self.min_quality
    }
}

impl From<Emitter> for VfxEmitter {
    fn from(emitter: Emitter) -> Self {
        Self::new(emitter)
    }
}

/// A visual effect: emitters and tracks on a timeline, with parameters. See the
/// top of this page.
#[derive(Asset, TypePath, Clone, Debug, Default)]
pub struct Vfx {
    pub(crate) duration: Option<f32>,
    pub(crate) looping: bool,
    pub(crate) params: Vec<ParamDef>,
    pub(crate) emitters: Vec<(String, VfxEmitter)>,
    pub(crate) tracks: Vec<Track>,
    pub(crate) lod: Lod,
    /// The emitters as the player starts them (kept in step with `emitters`).
    pub(crate) set: EmitterSet,
}

impl Vfx {
    /// An empty effect.
    pub fn new() -> Self {
        Self::default()
    }

    /// How long the effect spawns and its tracks run, in seconds. Without it the duration is the
    /// end of the last spawner or track (an unbounded `Spawn::rate` plays until it is stopped).
    pub fn duration(mut self, seconds: f32) -> Self {
        self.duration = Some(seconds.max(0.0));
        self.set = std::mem::take(&mut self.set).duration(seconds);
        self
    }

    /// Players of this effect loop by default (a player can also be made to loop with
    /// [`VfxPlayer::looping`](crate::VfxPlayer::looping)).
    pub fn looping(mut self) -> Self {
        self.looping = true;
        self
    }

    /// Declares the parameter `name` with a default (`f32`, `Vec2`, `Vec3`, `Vec4`, `LinearRgba` or
    /// `Color`). Parameters are packed, in declaration order, into the four per-instance `vec4`s
    /// (see [`param_slots`](Self::param_slots)).
    ///
    /// # Panics
    ///
    /// If `name` is declared twice, or the parameters do not fit in 16 floats.
    pub fn param(mut self, name: impl Into<String>, default: impl Into<ParamValue>) -> Self {
        let mut decl: Vec<(String, ParamValue)> = self
            .params
            .iter()
            .map(|d| (d.name.clone(), d.default))
            .collect();
        decl.push((name.into(), default.into()));
        self.params = params::pack(&decl).unwrap_or_else(|e| panic!("Vfx::param: {e}"));
        self
    }

    /// Adds an emitter. Its name is what `Spawn::on_death_of` of the other emitters refers to.
    ///
    /// # Panics
    ///
    /// If an emitter of that name is already in the effect.
    pub fn emitter(mut self, name: impl Into<String>, emitter: impl Into<VfxEmitter>) -> Self {
        let name = name.into();
        assert!(
            !self.emitters.iter().any(|(n, _)| *n == name),
            "Vfx::emitter: the effect already has an emitter named `{name}`"
        );
        let emitter = emitter.into();
        self.set = std::mem::take(&mut self.set).emitter(name.clone(), emitter.emitter.clone());
        self.emitters.push((name, emitter));
        self
    }

    /// Adds a track (a light, a mesh flash, a decal, a post pulse, a camera shake or an event).
    pub fn track(mut self, track: impl Into<Track>) -> Self {
        self.tracks.push(track.into());
        self
    }

    /// Replaces the spawners of the emitter `emitter` (the inspector's live editing, or code that
    /// retunes an effect). Mutating the asset makes the live players take the new schedule with no
    /// restart. Returns `false` if there is no such emitter.
    pub fn set_spawners(&mut self, emitter: &str, spawns: Vec<prism_particles::Spawn>) -> bool {
        let Some((_, e)) = self.emitters.iter_mut().find(|(n, _)| n == emitter) else {
            return false;
        };
        e.emitter.set_spawners(spawns.clone());
        self.set.set_inline_spawners(emitter, spawns);
        true
    }

    /// Sets the default of the parameter `name`. Returns `false` if there is no such parameter or
    /// `value` is of another type (the slots are not repacked: a parameter keeps its type).
    pub fn set_param_default(&mut self, name: &str, value: impl Into<ParamValue>) -> bool {
        let value = value.into();
        match self.params.iter_mut().find(|d| d.name == name) {
            Some(d) if d.default.ty() == value.ty() => {
                d.default = value;
                true
            }
            _ => false,
        }
    }

    /// The distance LOD of the effect.
    pub fn lod(mut self, lod: Lod) -> Self {
        self.lod = lod;
        self
    }

    // ---- reading -------------------------------------------------------------------------

    /// The declared duration, if any.
    pub fn declared_duration(&self) -> Option<f32> {
        self.duration
    }

    /// Do players loop by default?
    pub fn is_looping(&self) -> bool {
        self.looping
    }

    /// The parameters, in declaration order, with their defaults and slots.
    pub fn params(&self) -> &[ParamDef] {
        &self.params
    }

    /// Where each parameter lives in `in.instance.params`: `(name, slot)`.
    pub fn param_slots(&self) -> impl Iterator<Item = (&str, ParamSlot)> {
        self.params.iter().map(|d| (d.name.as_str(), d.slot))
    }

    /// The per-instance binds of emitter `index`'s module `#[param]`s: `(field, first float of
    /// the instance parameters, components)`, for the arena (`ParticleTypes::set_param_binds`).
    /// A bind whose parameter is not declared is left out.
    pub fn instance_binds(&self, index: usize) -> Vec<(String, u32, u32)> {
        let Some((_, e)) = self.emitters.get(index) else {
            return Vec::new();
        };
        e.binds()
            .iter()
            .filter_map(|(field, param)| {
                let d = self.params.iter().find(|d| d.name == *param)?;
                Some((
                    field.clone(),
                    (d.slot.vec4 * 4 + d.slot.component) as u32,
                    d.default.ty().components() as u32,
                ))
            })
            .collect()
    }

    /// The emitters, by name.
    pub fn emitters(&self) -> impl Iterator<Item = (&str, &VfxEmitter)> {
        self.emitters.iter().map(|(n, e)| (n.as_str(), e))
    }

    /// The tracks, in order.
    pub fn tracks(&self) -> &[Track] {
        &self.tracks
    }

    /// The distance LOD.
    pub fn lod_settings(&self) -> &Lod {
        &self.lod
    }

    /// When the last track ends (`at + its length`).
    pub fn track_end(&self) -> f32 {
        self.tracks
            .iter()
            .map(|t| t.at() + t.length())
            .fold(0.0, f32::max)
    }

    /// The emitters as an [`EmitterSet`] (what the player starts).
    pub(crate) fn emitter_set(&self) -> &EmitterSet {
        &self.set
    }
}
