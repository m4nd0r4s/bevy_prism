//! Tracks: what a [`Vfx`] does over time besides particles. They reuse what Bevy and Prism already
//! have, so they add no rendering path and no derive.
//!
//! | Track | Built on |
//! |---|---|
//! | [`LightTrack`] | a pooled `PointLight` or `SpotLight`: intensity from a curve, a color |
//! | [`MeshFlashTrack`] | a pooled mesh with an unlit `StandardMaterial` whose color, alpha and scale follow curves (a shockwave shell, a muzzle flash) |
//! | [`DecalTrack`] | Bevy's `ForwardDecal` (the camera needs a `DepthPrepass`) |
//! | [`PostPulseTrack`] | the `PostWeight` of the cameras with a [`PostPulseTarget`]: the Prism post effects those cameras carry fade in and out |
//! | [`CameraShakeTrack`] | trauma on the cameras that have a [`CameraShake`] |
//! | [`EventTrack`] | a [`VfxEvent`] message at a time, for audio and gameplay (there is no audio track: the game maps the event to a sound) |
//!
//! Curves are [`ParticleCurve`]s whose keys are **seconds since the track started**. Colors and
//! scalars can be **parameters** of the Vfx ([`ColorSource::param`], [`Scalar::param`]): they are
//! read every frame from the player's values, so two explosions can have two light colors.
//!
//! Tracks are a pure function of the player's clock: pausing, a time scale and `seek` move them
//! with the particles, and a looping effect plays them again each loop. Light and flash entities are
//! pooled (hidden, not despawned). Every track also respects the quality level and the LOD of the
//! effect (`min_quality`, `Lod::cull_distance`).

use bevy::asset::AssetPath;
use bevy::asset::RenderAssetUsages;
use bevy::light::NotShadowCaster;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use prism_asset::loader::MatFile;
use prism_asset::registry::{RegistryEntry, SurfaceMaterialRegistry};
use prism_asset::value::MatValue;
use prism_gpu::{Extent3d, TextureDimension, TextureFormat};
use prism_material::post::{PostEffectRegistry, PostWeight};
use prism_particles::ParticleCurve;

use crate::params::{ParamSet, ParamValue};
use crate::player::{VfxPlayer, world_transform};
use crate::quality::{QualityLevel, VfxQuality};
use crate::shake::{CameraShake, ShakeImpulse};
use crate::vfx::Vfx;

// ------------------------------------------------------------------------------------------------
// Values
// ------------------------------------------------------------------------------------------------

/// A number that is a literal or a parameter of the Vfx.
#[derive(Clone, Debug, PartialEq)]
pub enum Scalar {
    /// A fixed value.
    Value(f32),
    /// The `f32` parameter of that name.
    Param(String),
}

impl Scalar {
    /// The `f32` parameter `name`.
    pub fn param(name: impl Into<String>) -> Self {
        Self::Param(name.into())
    }

    /// The value, with the player's parameters (a missing or non-`f32` parameter is `1.0`).
    pub fn get(&self, params: &ParamSet) -> f32 {
        match self {
            Self::Value(v) => *v,
            Self::Param(n) => params.get(n).and_then(|v| v.as_f32()).unwrap_or(1.0),
        }
    }
}

impl From<f32> for Scalar {
    fn from(v: f32) -> Self {
        Self::Value(v)
    }
}

/// A color that is a literal or a parameter of the Vfx.
#[derive(Clone, Debug, PartialEq)]
pub enum ColorSource {
    /// A fixed color.
    Value(LinearRgba),
    /// The color (or `vec3`/`vec4`) parameter of that name.
    Param(String),
}

impl ColorSource {
    /// The color parameter `name`.
    pub fn param(name: impl Into<String>) -> Self {
        Self::Param(name.into())
    }

    /// The color, with the player's parameters (a missing parameter is white).
    pub fn get(&self, params: &ParamSet) -> LinearRgba {
        match self {
            Self::Value(c) => *c,
            Self::Param(n) => params
                .get(n)
                .and_then(|v: ParamValue| v.as_color())
                .unwrap_or(LinearRgba::WHITE),
        }
    }
}

impl From<LinearRgba> for ColorSource {
    fn from(c: LinearRgba) -> Self {
        Self::Value(c)
    }
}

impl From<Color> for ColorSource {
    fn from(c: Color) -> Self {
        Self::Value(c.to_linear())
    }
}

/// What every track has: an optional name (the key `inherits:` overrides by), when it starts and the
/// lowest quality it plays at.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackCommon {
    /// The name (a `.vfx.ron` track map key); tracks built in code may leave it out.
    pub name: Option<String>,
    /// Seconds into the effect.
    pub at: f32,
    /// The track only plays when the global quality is at least this.
    pub min_quality: QualityLevel,
}

impl Default for TrackCommon {
    fn default() -> Self {
        Self {
            name: None,
            at: 0.0,
            min_quality: QualityLevel::Low,
        }
    }
}

macro_rules! common_builders {
    ($t:ty) => {
        impl $t {
            /// Seconds into the effect at which the track starts (`0` by default).
            pub fn at(mut self, seconds: f32) -> Self {
                self.common.at = seconds.max(0.0);
                self
            }
            /// Names the track.
            pub fn named(mut self, name: impl Into<String>) -> Self {
                self.common.name = Some(name.into());
                self
            }
            /// The track only plays when the global quality is at least `level`.
            pub fn min_quality(mut self, level: QualityLevel) -> Self {
                self.common.min_quality = level;
                self
            }
        }
    };
}

// ------------------------------------------------------------------------------------------------
// The tracks
// ------------------------------------------------------------------------------------------------

/// A point light (or a spot light) whose intensity follows a curve.
#[derive(Clone, Debug, PartialEq)]
pub struct LightTrack {
    /// Common fields.
    pub common: TrackCommon,
    /// Intensity (lumens) over the seconds since the track started.
    pub intensity: ParticleCurve<f32>,
    /// Multiplies the curve (a parameter: `scale`, `intensity`).
    pub intensity_scale: Scalar,
    /// The light's color.
    pub color: ColorSource,
    /// The light's range (m).
    pub range: f32,
    /// The light's radius (m), for soft highlights.
    pub radius: f32,
    /// A spot light's outer angle (radians); `None` for a point light.
    pub spot_angle: Option<f32>,
    /// Offset from the player, in the player's own axes.
    pub offset: Vec3,
    /// Shadows (off by default: a flash that lasts a few frames is not worth a cube map).
    pub shadows: bool,
    /// How long it lasts; by default the last key of `intensity`.
    pub duration: Option<f32>,
}

impl LightTrack {
    /// A white point light of range 20 whose intensity follows `intensity` (keys in seconds).
    pub fn new(intensity: ParticleCurve<f32>) -> Self {
        Self {
            common: TrackCommon::default(),
            intensity,
            intensity_scale: Scalar::Value(1.0),
            color: ColorSource::Value(LinearRgba::WHITE),
            range: 20.0,
            radius: 0.0,
            spot_angle: None,
            offset: Vec3::ZERO,
            shadows: false,
            duration: None,
        }
    }
    /// The light's color.
    pub fn color(mut self, color: impl Into<ColorSource>) -> Self {
        self.color = color.into();
        self
    }
    /// The light's color is the parameter `name`.
    pub fn color_param(mut self, name: impl Into<String>) -> Self {
        self.color = ColorSource::Param(name.into());
        self
    }
    /// Multiplies the intensity curve by the `f32` parameter `name`.
    pub fn intensity_param(mut self, name: impl Into<String>) -> Self {
        self.intensity_scale = Scalar::Param(name.into());
        self
    }
    /// Range (m).
    pub fn range(mut self, range: f32) -> Self {
        self.range = range;
        self
    }
    /// Radius (m).
    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = radius;
        self
    }
    /// A spot light of that outer angle (radians), pointing down the player's `-Z`.
    pub fn spot(mut self, outer_angle: f32) -> Self {
        self.spot_angle = Some(outer_angle);
        self
    }
    /// Offset from the player.
    pub fn offset(mut self, offset: Vec3) -> Self {
        self.offset = offset;
        self
    }
    /// Shadow maps.
    pub fn shadows(mut self, on: bool) -> Self {
        self.shadows = on;
        self
    }
    /// Lasts `seconds` (the curve is held after its last key).
    pub fn duration(mut self, seconds: f32) -> Self {
        self.duration = Some(seconds.max(0.0));
        self
    }
}
common_builders!(LightTrack);

/// The mesh of a [`MeshFlashTrack`].
#[derive(Clone, Debug, PartialEq)]
pub enum FlashShape {
    /// A sphere of that radius (a shockwave shell).
    Sphere(f32),
    /// A box of that size.
    Cuboid(Vec3),
    /// Your own mesh.
    Mesh(Handle<Mesh>),
}

/// Where the `SurfaceMaterial` of a [`FlashSurface`] comes from.
#[derive(Clone, Debug, PartialEq)]
pub enum FlashMaterial {
    /// A `.mat.ron` path (its `type:` names a material registered with
    /// `add_surface_material_asset`); loaded the first time the flash plays.
    Path(String),
    /// A material asset of a type registered with `add_surface_material_asset` (the template: every
    /// flash draws with its own copy).
    Asset(UntypedHandle),
}

impl From<&str> for FlashMaterial {
    fn from(path: &str) -> Self {
        Self::Path(path.to_string())
    }
}

impl From<String> for FlashMaterial {
    fn from(path: String) -> Self {
        Self::Path(path)
    }
}

impl<A: Asset> From<Handle<A>> for FlashMaterial {
    fn from(h: Handle<A>) -> Self {
        Self::Asset(h.untyped())
    }
}

/// A material parameter a flash drives, by the field's name.
#[derive(Clone, Debug, PartialEq)]
pub enum FlashParam {
    /// An `f32` `#[param]` that follows a curve (keys in seconds since the track started).
    Curve(ParticleCurve<f32>),
    /// A color (or `vec4`) `#[param]`.
    Color(ColorSource),
}

/// A `SurfaceMaterial` a [`MeshFlashTrack`] draws with instead of the unlit `StandardMaterial`: its
/// `#[param]`s follow curves and parameters. The flash's own `color`, `alpha` and `additive` are
/// not used (the material says how it blends and what it shows).
#[derive(Clone, Debug, PartialEq)]
pub struct FlashSurface {
    /// The material.
    pub material: FlashMaterial,
    /// The parameters it drives, by field name.
    pub params: Vec<(String, FlashParam)>,
}

/// A mesh that appears at a point, grows and fades: a shockwave shell, a muzzle flash. Drawn with an
/// unlit `StandardMaterial` whose color and alpha follow curves, or (with
/// [`surface`](Self::surface)) with a `SurfaceMaterial` whose parameters follow curves.
#[derive(Clone, Debug, PartialEq)]
pub struct MeshFlashTrack {
    /// A `SurfaceMaterial` to draw with instead of the `StandardMaterial`.
    pub surface: Option<FlashSurface>,
    /// Common fields.
    pub common: TrackCommon,
    /// The mesh.
    pub shape: FlashShape,
    /// Color (alpha is `alpha`'s).
    pub color: ColorSource,
    /// Uniform scale over seconds since the start.
    pub scale: ParticleCurve<f32>,
    /// Opacity over seconds since the start.
    pub alpha: ParticleCurve<f32>,
    /// Add to the image instead of blending over it.
    pub additive: bool,
    /// Offset from the player.
    pub offset: Vec3,
    /// How long it lasts; by default the last key of `scale` or `alpha`.
    pub duration: Option<f32>,
}

impl MeshFlashTrack {
    /// A white, blended `shape` whose scale and opacity follow the curves (keys in seconds).
    pub fn new(shape: FlashShape, scale: ParticleCurve<f32>, alpha: ParticleCurve<f32>) -> Self {
        Self {
            surface: None,
            common: TrackCommon::default(),
            shape,
            color: ColorSource::Value(LinearRgba::WHITE),
            scale,
            alpha,
            additive: false,
            offset: Vec3::ZERO,
            duration: None,
        }
    }
    /// The color.
    pub fn color(mut self, color: impl Into<ColorSource>) -> Self {
        self.color = color.into();
        self
    }
    /// The color is the parameter `name`.
    pub fn color_param(mut self, name: impl Into<String>) -> Self {
        self.color = ColorSource::Param(name.into());
        self
    }
    /// Draws with a `SurfaceMaterial` (a `.mat.ron` path, or a handle of a registered material
    /// type) instead of the `StandardMaterial`; every flash gets its own copy. Drive its
    /// parameters with [`surface_param`](Self::surface_param) and
    /// [`surface_color`](Self::surface_color).
    pub fn surface(mut self, material: impl Into<FlashMaterial>) -> Self {
        self.surface = Some(FlashSurface {
            material: material.into(),
            params: Vec::new(),
        });
        self
    }
    /// The material's `f32` `#[param]` `name` follows `curve` (keys in seconds since the start).
    /// Needs [`surface`](Self::surface).
    pub fn surface_param(mut self, name: impl Into<String>, curve: ParticleCurve<f32>) -> Self {
        if let Some(s) = &mut self.surface {
            s.params.push((name.into(), FlashParam::Curve(curve)));
        }
        self
    }
    /// The material's color (or `vec4`) `#[param]` `name` is `color` (a value, or one of the Vfx's
    /// parameters). Needs [`surface`](Self::surface).
    pub fn surface_color(mut self, name: impl Into<String>, color: impl Into<ColorSource>) -> Self {
        if let Some(s) = &mut self.surface {
            s.params
                .push((name.into(), FlashParam::Color(color.into())));
        }
        self
    }
    /// Additive blending.
    pub fn additive(mut self, on: bool) -> Self {
        self.additive = on;
        self
    }
    /// Offset from the player.
    pub fn offset(mut self, offset: Vec3) -> Self {
        self.offset = offset;
        self
    }
    /// Lasts `seconds`.
    pub fn duration(mut self, seconds: f32) -> Self {
        self.duration = Some(seconds.max(0.0));
        self
    }
}
common_builders!(MeshFlashTrack);

/// A decal (a scorch, a splat) projected onto the surfaces under the player, with Bevy's
/// `ForwardDecal`: **the camera needs a `DepthPrepass`**. It lives on its own (it is not removed
/// when the effect finishes), fades out over `fade` seconds and despawns.
#[derive(Clone, Debug, PartialEq)]
pub struct DecalTrack {
    /// Common fields.
    pub common: TrackCommon,
    /// Side of the square decal (m).
    pub size: Scalar,
    /// Tint.
    pub color: ColorSource,
    /// The texture; a soft round scorch without one.
    pub texture: Option<Handle<Image>>,
    /// Seconds it stays at full strength before fading.
    pub hold: f32,
    /// Seconds it fades out over.
    pub fade: f32,
    /// Offset from the player.
    pub offset: Vec3,
}

impl DecalTrack {
    /// A dark soft scorch of `size` meters that holds for 6 s and fades over 2 s.
    pub fn new(size: impl Into<Scalar>) -> Self {
        Self {
            common: TrackCommon::default(),
            size: size.into(),
            color: ColorSource::Value(LinearRgba::new(0.02, 0.015, 0.01, 0.85)),
            texture: None,
            hold: 6.0,
            fade: 2.0,
            offset: Vec3::ZERO,
        }
    }
    /// The tint.
    pub fn color(mut self, color: impl Into<ColorSource>) -> Self {
        self.color = color.into();
        self
    }
    /// The texture.
    pub fn texture(mut self, texture: Handle<Image>) -> Self {
        self.texture = Some(texture);
        self
    }
    /// How long it holds and how long it fades.
    pub fn lifetime(mut self, hold: f32, fade: f32) -> Self {
        self.hold = hold.max(0.0);
        self.fade = fade.max(0.0);
        self
    }
    /// Offset from the player.
    pub fn offset(mut self, offset: Vec3) -> Self {
        self.offset = offset;
        self
    }
}
common_builders!(DecalTrack);

/// A pulse of post-processing (a heat haze, a hit flash). Without an [`effect`](Self::effect) the
/// `PostWeight` of the cameras with a [`PostPulseTarget`] follows the curve (every Prism post effect
/// of the camera); with one, only that effect's own `#[weight]` does. The effects themselves are
/// ordinary Prism post effects on the camera.
#[derive(Clone, Debug, PartialEq)]
pub struct PostPulseTrack {
    /// Common fields.
    pub common: TrackCommon,
    /// The post effect to pulse, by name (`PostProcessMaterial::NAME`, its Rust type name or its
    /// path); it needs a `#[weight]` field. `None`: the camera's whole `PostWeight`.
    pub effect: Option<String>,
    /// The weight over seconds since the start.
    pub weight: ParticleCurve<f32>,
    /// How long it lasts; by default the last key.
    pub duration: Option<f32>,
}

impl PostPulseTrack {
    /// A pulse whose weight follows `weight` (keys in seconds).
    pub fn new(weight: ParticleCurve<f32>) -> Self {
        Self {
            common: TrackCommon::default(),
            effect: None,
            weight,
            duration: None,
        }
    }
    /// Pulses only the post effect `name` (its own `#[weight]` field), not the camera's whole
    /// `PostWeight`: heat haze among several effects. The camera needs a [`PostPulseTarget`].
    pub fn effect(mut self, name: impl Into<String>) -> Self {
        self.effect = Some(name.into());
        self
    }
    /// Lasts `seconds`.
    pub fn duration(mut self, seconds: f32) -> Self {
        self.duration = Some(seconds.max(0.0));
        self
    }
}
common_builders!(PostPulseTrack);

/// A camera shake: trauma added to the cameras that have a [`CameraShake`].
#[derive(Clone, Debug, PartialEq)]
pub struct CameraShakeTrack {
    /// Common fields.
    pub common: TrackCommon,
    /// The trauma added (`0..=1`).
    pub amplitude: Scalar,
    /// Seconds until it is gone.
    pub duration: f32,
    /// Cameras farther than this (m) from the player feel less, linearly, none at the radius.
    pub radius: Option<f32>,
}

impl CameraShakeTrack {
    /// `amplitude` of trauma that decays in `duration` seconds.
    pub fn new(amplitude: impl Into<Scalar>, duration: f32) -> Self {
        Self {
            common: TrackCommon::default(),
            amplitude: amplitude.into(),
            duration: duration.max(0.0),
            radius: None,
        }
    }
    /// Falls off to nothing at `radius` meters.
    pub fn radius(mut self, radius: f32) -> Self {
        self.radius = Some(radius);
        self
    }
}
common_builders!(CameraShakeTrack);

/// A [`VfxEvent`] at a time.
#[derive(Clone, Debug, PartialEq)]
pub struct EventTrack {
    /// Common fields.
    pub common: TrackCommon,
    /// The event's name (what the game matches on: `"ExplosionStarted"`).
    pub event: String,
}

impl EventTrack {
    /// An event called `event`.
    pub fn new(event: impl Into<String>) -> Self {
        Self {
            common: TrackCommon::default(),
            event: event.into(),
        }
    }
}
common_builders!(EventTrack);

/// Something a [`Vfx`] does over time. See the [module docs](self).
#[derive(Clone, Debug, PartialEq)]
pub enum Track {
    /// A light.
    Light(LightTrack),
    /// A growing, fading mesh.
    MeshFlash(MeshFlashTrack),
    /// A decal.
    Decal(DecalTrack),
    /// A pulse of post-processing.
    PostPulse(PostPulseTrack),
    /// A camera shake.
    CameraShake(CameraShakeTrack),
    /// A message at a time.
    Event(EventTrack),
}

macro_rules! from_track {
    ($($t:ty => $v:ident),* $(,)?) => {$(
        impl From<$t> for Track {
            fn from(t: $t) -> Self {
                Track::$v(t)
            }
        }
    )*};
}
from_track!(
    LightTrack => Light, MeshFlashTrack => MeshFlash, DecalTrack => Decal,
    PostPulseTrack => PostPulse, CameraShakeTrack => CameraShake, EventTrack => Event,
);

impl Track {
    /// The fields every track has.
    pub fn common(&self) -> &TrackCommon {
        match self {
            Self::Light(t) => &t.common,
            Self::MeshFlash(t) => &t.common,
            Self::Decal(t) => &t.common,
            Self::PostPulse(t) => &t.common,
            Self::CameraShake(t) => &t.common,
            Self::Event(t) => &t.common,
        }
    }

    /// Mutable access to the fields every track has.
    pub fn common_mut(&mut self) -> &mut TrackCommon {
        match self {
            Self::Light(t) => &mut t.common,
            Self::MeshFlash(t) => &mut t.common,
            Self::Decal(t) => &mut t.common,
            Self::PostPulse(t) => &mut t.common,
            Self::CameraShake(t) => &mut t.common,
            Self::Event(t) => &mut t.common,
        }
    }

    /// Seconds into the effect at which it starts.
    pub fn at(&self) -> f32 {
        self.common().at
    }

    /// How long it runs (`0` for an instant track: an event, a shake, a decal).
    pub fn length(&self) -> f32 {
        let last = |c: &ParticleCurve<f32>| c.key_list().last().map_or(0.0, |k| k.0);
        match self {
            Self::Light(t) => t.duration.unwrap_or_else(|| last(&t.intensity)),
            Self::MeshFlash(t) => t
                .duration
                .unwrap_or_else(|| last(&t.scale).max(last(&t.alpha))),
            Self::PostPulse(t) => t.duration.unwrap_or_else(|| last(&t.weight)),
            Self::Decal(_) | Self::CameraShake(_) | Self::Event(_) => 0.0,
        }
    }

    /// Does the track hold an entity for as long as it runs (a light, a flash, a pulse), rather
    /// than act once?
    fn continuous(&self) -> bool {
        matches!(
            self,
            Self::Light(_) | Self::MeshFlash(_) | Self::PostPulse(_)
        )
    }

    /// The name of the kind (`Light`, `MeshFlash`, ...), as written in a `.vfx.ron`.
    pub fn kind_name(&self) -> &'static str {
        match self {
            Self::Light(_) => "Light",
            Self::MeshFlash(_) => "MeshFlash",
            Self::Decal(_) => "Decal",
            Self::PostPulse(_) => "PostPulse",
            Self::CameraShake(_) => "CameraShake",
            Self::Event(_) => "Event",
        }
    }
}

// Sugar: `Track::light(curve)` reads like the proposal.
impl Track {
    /// A [`LightTrack`].
    pub fn light(intensity: ParticleCurve<f32>) -> LightTrack {
        LightTrack::new(intensity)
    }
    /// A [`CameraShakeTrack`].
    pub fn camera_shake(amplitude: f32, duration: f32) -> CameraShakeTrack {
        CameraShakeTrack::new(amplitude, duration)
    }
    /// An [`EventTrack`].
    pub fn event(name: impl Into<String>) -> EventTrack {
        EventTrack::new(name)
    }
}

// ------------------------------------------------------------------------------------------------
// Messages and markers
// ------------------------------------------------------------------------------------------------

/// What an [`EventTrack`] sends when the effect's clock reaches it. Audio goes through this: match
/// on `name` and play a sound at `position`.
///
/// ```
/// use bevy::prelude::*;
/// use prism_vfx::VfxEvent;
/// fn sounds(mut events: MessageReader<VfxEvent>) {
///     for e in events.read() {
///         if e.name == "ExplosionStarted" {
///             // audio.play_at(&boom, e.position);
///         }
///     }
/// }
/// ```
#[derive(Message, Clone, Debug, PartialEq)]
pub struct VfxEvent {
    /// The event's name.
    pub name: String,
    /// The player's entity.
    pub player: Entity,
    /// The player's world position.
    pub position: Vec3,
    /// The effect's clock when it fired.
    pub time: f32,
}

/// Put this on a camera to let [`PostPulseTrack`]s drive it: its `PostWeight` is `max(rest, the
/// strongest active pulse)`, and the own `#[weight]` of an effect a pulse names (`effect:`) is
/// `max(its rest, the strongest pulse of that effect)`. Add the post effects you want pulsed to the
/// same camera (they should be quiet at weight 0).
#[derive(Component, Clone, Debug, PartialEq, Default, Reflect)]
#[reflect(Component, Default)]
pub struct PostPulseTarget {
    /// The weight when no pulse is active.
    pub rest: f32,
    /// The own weight of a named effect when no pulse of it is active (0 for one not listed).
    pub effects: Vec<(String, f32)>,
}

impl PostPulseTarget {
    /// A target whose `PostWeight` rests at `rest`.
    pub fn new(rest: f32) -> Self {
        Self {
            rest,
            effects: Vec::new(),
        }
    }

    /// The effect `name` rests at `weight` when no pulse of it is active.
    pub fn with_effect_rest(mut self, name: impl Into<String>, weight: f32) -> Self {
        self.effects.push((name.into(), weight));
        self
    }

    fn effect_rest(&self, effect: &str) -> f32 {
        self.effects
            .iter()
            .find(|(n, _)| n == effect)
            .map_or(0.0, |(_, w)| *w)
    }
}

/// The light, flash and decal entities a track made.
#[derive(Component)]
struct TrackEntity;

/// A decal that fades and despawns on its own.
#[derive(Component)]
struct TrackDecal {
    age: f32,
    hold: f32,
    fade: f32,
    tint: LinearRgba,
    material: Handle<DecalMaterial>,
}

type DecalMaterial = bevy::pbr::decal::ForwardDecalMaterial<StandardMaterial>;

/// System set of the tracks (`PostUpdate`, before the transforms propagate).
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub enum VfxTrackSystems {
    /// Drives every player's tracks.
    Tracks,
}

// ------------------------------------------------------------------------------------------------
// Runtime
// ------------------------------------------------------------------------------------------------

#[derive(Clone)]
struct Pooled {
    entity: Entity,
    /// The flash's material (unused by lights).
    material: Option<Handle<StandardMaterial>>,
}

#[derive(Resource, Default)]
pub(crate) struct TrackPool {
    point: Vec<Pooled>,
    spot: Vec<Pooled>,
    flash: Vec<Pooled>,
    meshes: HashMap<(u8, [u32; 3]), Handle<Mesh>>,
    soft_disc: Option<Handle<Image>>,
}

#[derive(Clone)]
enum Live {
    None,
    Light { pooled: Pooled, spot: bool },
    Flash { pooled: Pooled },
}

struct PlayerTracks {
    /// The clock at the previous frame (`-1` before the first).
    prev: f32,
    live: Vec<Live>,
    pulse: f32,
    /// The pulses of named effects this frame.
    effect_pulses: Vec<(String, f32)>,
}

#[derive(Resource, Default)]
pub(crate) struct TrackStates {
    players: HashMap<Entity, PlayerTracks>,
    /// The post pulse weight each frame (the strongest track).
    pulse: f32,
    /// The pulse of each named effect this frame (the strongest track), and every effect that was
    /// ever pulsed (it goes back to rest when its pulse ends).
    effect_pulses: HashMap<String, f32>,
    /// The flashes drawn with a `SurfaceMaterial` this frame (the exclusive system that owns them
    /// takes the list).
    surface_requests: Vec<SurfaceRequest>,
}

/// One `SurfaceMaterial` flash this frame: what `drive` evaluated, for `apply_surface_flashes`.
struct SurfaceRequest {
    /// The player and the index of the track.
    owner: (Entity, usize),
    material: FlashMaterial,
    mesh: Handle<Mesh>,
    transform: Transform,
    values: Vec<(String, MatValue)>,
}

/// Did a track at `at` fall in `(prev, clock]`? `wrapped`: the clock went back to the start of a loop.
fn crossed(prev: f32, clock: f32, at: f32, wrapped: bool) -> bool {
    if wrapped {
        at > prev || at <= clock
    } else {
        prev < at && at <= clock
    }
}

#[allow(clippy::too_many_arguments)]
fn drive(
    mut commands: Commands,
    mut states: ResMut<TrackStates>,
    mut pool: ResMut<TrackPool>,
    vfxs: Res<Assets<Vfx>>,
    quality: Res<VfxQuality>,
    players: Query<(
        Entity,
        &VfxPlayer,
        &GlobalTransform,
        &Transform,
        Has<ChildOf>,
    )>,
    mut removed: RemovedComponents<VfxPlayer>,
    mut events: MessageWriter<VfxEvent>,
    mut shakes: MessageWriter<ShakeImpulse>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    decal_materials: Option<ResMut<Assets<DecalMaterial>>>,
    mut cameras: Query<(&GlobalTransform, &mut CameraShake)>,
) {
    let mut decal_materials = decal_materials;
    // Players that are gone: their tracks go back to the pool.
    let gone: Vec<Entity> = removed.read().collect();
    for e in gone {
        if let Some(st) = states.players.remove(&e) {
            release(&mut commands, &mut pool, st.live);
        }
    }
    let mut pulse = 0.0f32;
    let mut surface_requests: Vec<SurfaceRequest> = Vec::new();
    for (entity, player, gt, local, has_parent) in &players {
        let xf = &world_transform(gt, local, has_parent);
        let Some(vfx) = player.vfx_handle().and_then(|h| vfxs.get(h)) else {
            continue;
        };
        if vfx.tracks.is_empty() {
            continue;
        }
        let clock = player.time();
        let st = states
            .players
            .entry(entity)
            .or_insert_with(|| PlayerTracks {
                prev: -1.0,
                live: vec![Live::None; vfx.tracks.len()],
                pulse: 0.0,
                effect_pulses: Vec::new(),
            });
        if st.live.len() != vfx.tracks.len() {
            let old = std::mem::replace(&mut st.live, vec![Live::None; vfx.tracks.len()]);
            release(&mut commands, &mut pool, old);
        }
        st.pulse = 0.0;
        st.effect_pulses.clear();
        let finished = player.is_finished();
        let off = finished || player.lod_culled();
        if off || player.is_prewarming() {
            // Nothing runs while the effect is over, far away or fast-forwarding hidden; what was
            // showing goes back to the pool.
            let old = std::mem::replace(&mut st.live, vec![Live::None; vfx.tracks.len()]);
            release(&mut commands, &mut pool, old);
            st.prev = if finished { -1.0 } else { clock };
            continue;
        }
        let wrapped = clock < st.prev - 1e-6;
        if wrapped && !player.is_looping(vfx) {
            // A restart or a seek back: start over.
            st.prev = -1.0;
        }
        let wrapped = wrapped && player.is_looping(vfx);
        let params = ParamSet::resolve(&vfx.params, player.named_params());
        let origin = xf.translation();
        for (i, track) in vfx.tracks.iter().enumerate() {
            let common = track.common();
            let on =
                quality.allows(common.min_quality) && player.track_on(common.name.as_deref(), i);
            let local = clock - common.at;
            if !track.continuous() {
                if on && crossed(st.prev, clock, common.at, wrapped) {
                    match track {
                        Track::Event(t) => {
                            events.write(VfxEvent {
                                name: t.event.clone(),
                                player: entity,
                                position: origin,
                                time: clock,
                            });
                        }
                        Track::CameraShake(t) => {
                            let amp = t.amplitude.get(&params) * quality.shake_scale;
                            for (cam_xf, mut shake) in &mut cameras {
                                let k = match t.radius {
                                    Some(r) if r > 0.0 => (1.0
                                        - cam_xf.translation().distance(origin) / r)
                                        .clamp(0.0, 1.0),
                                    _ => 1.0,
                                };
                                if k > 0.0 && amp > 0.0 {
                                    shake.add_impulse(amp * k, t.duration);
                                }
                            }
                            shakes.write(ShakeImpulse {
                                trauma: amp,
                                seconds: t.duration,
                                position: origin,
                            });
                        }
                        Track::Decal(t) => {
                            if let Some(dm) = decal_materials.as_deref_mut() {
                                spawn_decal(
                                    &mut commands,
                                    &mut pool,
                                    &mut images,
                                    &mut materials,
                                    dm,
                                    t,
                                    &params,
                                    xf,
                                );
                            } else {
                                warn_once!(
                                    "a Decal track needs Bevy's PbrPlugin (ForwardDecal): the \
                                     decal was skipped"
                                );
                            }
                        }
                        _ => {}
                    }
                }
                continue;
            }
            let len = track.length();
            let active = on && local >= 0.0 && local <= len.max(1.0 / 120.0);
            if !active {
                let old = std::mem::replace(&mut st.live[i], Live::None);
                release(&mut commands, &mut pool, vec![old]);
                continue;
            }
            match track {
                Track::Light(t) => {
                    let spot = t.spot_angle.is_some();
                    if !matches!(st.live[i], Live::Light { .. }) {
                        let pooled = take_light(&mut commands, &mut pool, spot);
                        st.live[i] = Live::Light { pooled, spot };
                    }
                    let Live::Light { pooled, .. } = &st.live[i] else {
                        continue;
                    };
                    let intensity = t.intensity.sample(local) * t.intensity_scale.get(&params);
                    let color: Color = t.color.get(&params).into();
                    let mut transform = Transform::from_translation(xf.transform_point(t.offset));
                    transform.rotation = xf.rotation();
                    let mut e = commands.entity(pooled.entity);
                    e.insert((transform, Visibility::Visible, TrackEntity));
                    if let Some(angle) = t.spot_angle {
                        e.insert(SpotLight {
                            color,
                            intensity,
                            range: t.range,
                            radius: t.radius,
                            outer_angle: angle,
                            inner_angle: angle * 0.8,
                            shadow_maps_enabled: t.shadows,
                            ..default()
                        });
                    } else {
                        e.insert(PointLight {
                            color,
                            intensity,
                            range: t.range,
                            radius: t.radius,
                            shadow_maps_enabled: t.shadows,
                            ..default()
                        });
                    }
                }
                Track::MeshFlash(t) if t.surface.is_some() => {
                    // Drawn with a `SurfaceMaterial`: evaluated here, spawned and driven by
                    // `apply_surface_flashes` (it needs the registry and the world).
                    let surface = t.surface.as_ref().expect("checked");
                    let values = surface
                        .params
                        .iter()
                        .map(|(name, p)| {
                            let v = match p {
                                FlashParam::Curve(c) => MatValue::F32(c.sample(local)),
                                FlashParam::Color(c) => MatValue::Color(c.get(&params)),
                            };
                            (name.clone(), v)
                        })
                        .collect();
                    let transform = Transform {
                        translation: xf.transform_point(t.offset),
                        rotation: xf.rotation(),
                        scale: Vec3::splat(t.scale.sample(local).max(0.0)),
                    };
                    surface_requests.push(SurfaceRequest {
                        owner: (entity, i),
                        material: surface.material.clone(),
                        mesh: flash_mesh(&mut pool, &mut meshes, &t.shape),
                        transform,
                        values,
                    });
                }
                Track::MeshFlash(t) => {
                    if !matches!(st.live[i], Live::Flash { .. }) {
                        let pooled = take_flash(&mut commands, &mut pool, &mut materials);
                        st.live[i] = Live::Flash { pooled };
                    }
                    let Live::Flash { pooled } = &st.live[i] else {
                        continue;
                    };
                    let mesh = flash_mesh(&mut pool, &mut meshes, &t.shape);
                    let alpha = t.alpha.sample(local).clamp(0.0, 1.0);
                    let mut c = t.color.get(&params);
                    c.alpha = alpha;
                    if let Some(h) = &pooled.material
                        && let Some(mut m) = materials.get_mut(h)
                    {
                        m.base_color = c.into();
                        m.alpha_mode = if t.additive {
                            AlphaMode::Add
                        } else {
                            AlphaMode::Blend
                        };
                    }
                    let scale = t.scale.sample(local).max(0.0);
                    let transform = Transform {
                        translation: xf.transform_point(t.offset),
                        rotation: xf.rotation(),
                        scale: Vec3::splat(scale),
                    };
                    commands.entity(pooled.entity).insert((
                        Mesh3d(mesh),
                        transform,
                        Visibility::Visible,
                        TrackEntity,
                    ));
                }
                Track::PostPulse(t) => {
                    let w = t.weight.sample(local).max(0.0);
                    match &t.effect {
                        None => st.pulse = st.pulse.max(w),
                        Some(name) => match st.effect_pulses.iter_mut().find(|(n, _)| n == name) {
                            Some(e) => e.1 = e.1.max(w),
                            None => st.effect_pulses.push((name.clone(), w)),
                        },
                    }
                }
                _ => {}
            }
        }
        st.prev = clock;
        pulse = pulse.max(st.pulse);
    }
    states.pulse = pulse;
    states.surface_requests = surface_requests;
    // The named pulses, strongest first; an effect that was pulsed keeps its entry at 0.
    for v in states.effect_pulses.values_mut() {
        *v = 0.0;
    }
    let named: Vec<(String, f32)> = states
        .players
        .values()
        .flat_map(|st| st.effect_pulses.iter().cloned())
        .collect();
    for (name, w) in named {
        let e = states.effect_pulses.entry(name).or_insert(0.0);
        *e = e.max(w);
    }
}

impl TrackPool {
    fn light_pool(&mut self, spot: bool) -> &mut Vec<Pooled> {
        if spot {
            &mut self.spot
        } else {
            &mut self.point
        }
    }
}

/// A pooled light, or a new one (hidden until the caller shows it).
fn take_light(commands: &mut Commands, pool: &mut TrackPool, spot: bool) -> Pooled {
    if let Some(p) = pool.light_pool(spot).pop() {
        return p;
    }
    Pooled {
        entity: commands
            .spawn((Visibility::Hidden, Transform::default(), TrackEntity))
            .id(),
        material: None,
    }
}

fn take_flash(
    commands: &mut Commands,
    pool: &mut TrackPool,
    materials: &mut Assets<StandardMaterial>,
) -> Pooled {
    if let Some(p) = pool.flash.pop() {
        return p;
    }
    let material = materials.add(StandardMaterial {
        unlit: true,
        base_color: Color::WHITE,
        alpha_mode: AlphaMode::Blend,
        cull_mode: None,
        ..default()
    });
    let entity = commands
        .spawn((
            Visibility::Hidden,
            Transform::default(),
            MeshMaterial3d(material.clone()),
            NotShadowCaster,
            TrackEntity,
        ))
        .id();
    Pooled {
        entity,
        material: Some(material),
    }
}

/// Hides what the tracks showed and puts it back in the pool.
fn release(commands: &mut Commands, pool: &mut TrackPool, live: Vec<Live>) {
    for l in live {
        match l {
            Live::None => {}
            Live::Light { pooled, spot } => {
                commands.entity(pooled.entity).insert(Visibility::Hidden);
                pool.light_pool(spot).push(pooled);
            }
            Live::Flash { pooled } => {
                commands.entity(pooled.entity).insert(Visibility::Hidden);
                pool.flash.push(pooled);
            }
        }
    }
}

fn flash_mesh(pool: &mut TrackPool, meshes: &mut Assets<Mesh>, shape: &FlashShape) -> Handle<Mesh> {
    let key = match shape {
        FlashShape::Mesh(h) => return h.clone(),
        FlashShape::Sphere(r) => (0, [r.to_bits(), 0, 0]),
        FlashShape::Cuboid(s) => (1, [s.x.to_bits(), s.y.to_bits(), s.z.to_bits()]),
    };
    pool.meshes
        .entry(key)
        .or_insert_with(|| {
            meshes.add(match shape {
                FlashShape::Cuboid(s) => Cuboid::new(s.x, s.y, s.z).mesh().build(),
                FlashShape::Sphere(r) => Sphere::new(*r)
                    .mesh()
                    .ico(4)
                    .unwrap_or_else(|_| Sphere::new(*r).mesh().build()),
                FlashShape::Mesh(_) => unreachable!("returned above"),
            })
        })
        .clone()
}

/// A soft round scorch: opaque dark in the middle, falling to nothing at the edge.
fn soft_disc(images: &mut Assets<Image>, pool: &mut TrackPool) -> Handle<Image> {
    if let Some(h) = &pool.soft_disc {
        return h.clone();
    }
    const N: u32 = 64;
    let mut data = Vec::with_capacity((N * N * 4) as usize);
    for y in 0..N {
        for x in 0..N {
            let u = (x as f32 + 0.5) / N as f32 * 2.0 - 1.0;
            let v = (y as f32 + 0.5) / N as f32 * 2.0 - 1.0;
            let d = (u * u + v * v).sqrt();
            // A ragged edge from two cheap harmonics of the angle.
            let a = v.atan2(u);
            let rough = 1.0 + 0.12 * (a * 5.0).sin() + 0.07 * (a * 11.0 + 1.0).sin();
            let k = (1.0 - d * rough).clamp(0.0, 1.0);
            let alpha = (k * k * (3.0 - 2.0 * k) * 255.0) as u8;
            data.extend_from_slice(&[255, 255, 255, alpha]);
        }
    }
    let image = Image::new(
        Extent3d {
            width: N,
            height: N,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    let h = images.add(image);
    pool.soft_disc = Some(h.clone());
    h
}

#[allow(clippy::too_many_arguments)]
fn spawn_decal(
    commands: &mut Commands,
    pool: &mut TrackPool,
    images: &mut Assets<Image>,
    _materials: &mut Assets<StandardMaterial>,
    decal_materials: &mut Assets<DecalMaterial>,
    t: &DecalTrack,
    params: &ParamSet,
    xf: &GlobalTransform,
) {
    let texture = t.texture.clone().unwrap_or_else(|| soft_disc(images, pool));
    let tint = t.color.get(params);
    let size = t.size.get(params);
    let material = decal_materials.add(DecalMaterial {
        base: StandardMaterial {
            base_color_texture: Some(texture),
            base_color: tint.into(),
            alpha_mode: AlphaMode::Blend,
            unlit: true,
            ..default()
        },
        extension: bevy::pbr::decal::ForwardDecalMaterialExt {
            depth_fade_factor: 1.0,
        },
    });
    commands.spawn((
        bevy::pbr::decal::ForwardDecal,
        MeshMaterial3d(material.clone()),
        Transform::from_translation(xf.transform_point(t.offset)).with_scale(Vec3::new(
            size,
            size.max(0.5),
            size,
        )),
        TrackDecal {
            age: 0.0,
            hold: t.hold,
            fade: t.fade,
            tint,
            material,
        },
        NotShadowCaster,
    ));
}

/// Fades and removes the decals.
fn age_decals(
    mut commands: Commands,
    time: Res<Time>,
    mut decals: Query<(Entity, &mut TrackDecal)>,
    materials: Option<ResMut<Assets<DecalMaterial>>>,
) {
    let Some(mut materials) = materials else {
        return;
    };
    for (e, mut d) in &mut decals {
        d.age += time.delta_secs();
        let k = if d.age <= d.hold || d.fade <= 0.0 {
            1.0
        } else {
            (1.0 - (d.age - d.hold) / d.fade).clamp(0.0, 1.0)
        };
        if d.age > d.hold + d.fade {
            commands.entity(e).despawn();
            continue;
        }
        if let Some(mut m) = materials.get_mut(&d.material) {
            let mut c = d.tint;
            c.alpha *= k;
            m.base.base_color = c.into();
        }
    }
}

/// Writes the strongest active pulse into the targets' `PostWeight`.
fn apply_pulse(states: Res<TrackStates>, mut cameras: Query<(&PostPulseTarget, &mut PostWeight)>) {
    for (target, mut weight) in &mut cameras {
        let w = target.rest.max(states.pulse);
        if weight.0 != w {
            weight.0 = w;
        }
    }
}

/// Writes the strongest pulse of each named effect into its own weight on the targets (an
/// exclusive system: the effects are components of types only the registry knows).
fn apply_effect_pulses(world: &mut World) {
    let Some(registry) = world.get_resource::<PostEffectRegistry>().cloned() else {
        if world
            .get_resource::<TrackStates>()
            .is_some_and(|s| !s.effect_pulses.is_empty())
        {
            warn_once!(
                "a PostPulse track names an effect, but no post effect is registered \
                 (`app.add_post_process_material::<T>()`)"
            );
        }
        return;
    };
    let pulses: Vec<(String, f32)> = world
        .resource::<TrackStates>()
        .effect_pulses
        .iter()
        .map(|(n, w)| (n.clone(), *w))
        .collect();
    if pulses.is_empty() {
        return;
    }
    let targets: Vec<(Entity, PostPulseTarget)> = world
        .query::<(Entity, &PostPulseTarget)>()
        .iter(world)
        .map(|(e, t)| (e, t.clone()))
        .collect();
    for (name, pulse) in pulses {
        let Some(entry) = registry.find(&name) else {
            let hint = prism_shader::did_you_mean(&name, registry.entries().iter().map(|e| e.name))
                .map(|s| format!(" (did you mean `{s}`?)"))
                .unwrap_or_default();
            warn_once!(
                "a PostPulse track names the post effect `{name}`, which is not registered{hint}"
            );
            continue;
        };
        if !entry.has_weight {
            warn_once!(
                "a PostPulse track names `{}`, which has no `#[weight]` field to pulse",
                entry.name
            );
            continue;
        }
        for (camera, target) in &targets {
            let w = target.effect_rest(&name).max(pulse);
            // `false`: the camera does not carry that effect.
            (entry.set_weight)(world, *camera, w);
        }
    }
}

/// What a flash's material resolved to: the registry's entry for its type and the template asset.
enum Template {
    /// A `.mat.ron` whose type is not known until it loads.
    Loading(Handle<MatFile>),
    Ready(Box<RegistryEntry>, UntypedHandle),
    /// Reported once; the flash is not drawn.
    Failed,
}

/// A flash drawn with a `SurfaceMaterial`: its entity and its own copy of the material.
struct SurfaceLive {
    entity: Entity,
    copy: UntypedHandle,
}

/// The `SurfaceMaterial` flashes: the resolved templates, the live flashes by (player, track) and
/// the hidden ones, by template.
#[derive(Resource, Default)]
pub(crate) struct SurfaceFlashes {
    templates: HashMap<String, Template>,
    live: HashMap<(Entity, usize), (String, SurfaceLive)>,
    pool: HashMap<String, Vec<SurfaceLive>>,
}

fn template_key(m: &FlashMaterial) -> String {
    match m {
        FlashMaterial::Path(p) => format!("path:{p}"),
        FlashMaterial::Asset(h) => format!("asset:{:?}", h.id()),
    }
}

/// The registry entry and the template asset of `material`, once they are known and loaded.
fn resolve_template(
    world: &mut World,
    flashes: &mut SurfaceFlashes,
    registry: &SurfaceMaterialRegistry,
    material: &FlashMaterial,
    key: &str,
) -> Option<(RegistryEntry, UntypedHandle)> {
    if !flashes.templates.contains_key(key) {
        let t = match material {
            FlashMaterial::Asset(h) => match registry.by_id(h.id()) {
                Some(e) => Template::Ready(Box::new(e.clone()), h.clone()),
                None => {
                    warn_once!(
                        "a MeshFlash track draws with a material asset whose type is not registered \
                         (`app.add_surface_material_asset::<M>()`): the flash is not drawn"
                    );
                    Template::Failed
                }
            },
            FlashMaterial::Path(p) => {
                let server = world.resource::<AssetServer>().clone();
                Template::Loading(server.load::<MatFile>(p.clone()))
            }
        };
        flashes.templates.insert(key.to_string(), t);
    }
    if let Some(Template::Loading(h)) = flashes.templates.get(key) {
        let FlashMaterial::Path(p) = material else {
            return None;
        };
        let file = world.resource::<Assets<MatFile>>().get(h)?;
        let resolved = match file.type_name.as_deref().and_then(|n| registry.by_name(n)) {
            Some(entry) => {
                let server = world.resource::<AssetServer>().clone();
                let handle = (entry.load)(&server, AssetPath::from(p.clone()).into_owned());
                Template::Ready(Box::new(entry.clone()), handle)
            }
            None => {
                let known: Vec<&str> = registry.entries().iter().map(|e| e.name).collect();
                warn_once!(
                    "the MeshFlash material `{p}` has type `{}`, which is not a registered surface \
                     material (registered: {})",
                    file.type_name.as_deref().unwrap_or("(none)"),
                    known.join(", ")
                );
                Template::Failed
            }
        };
        flashes.templates.insert(key.to_string(), resolved);
    }
    match flashes.templates.get(key)? {
        Template::Ready(entry, handle) => {
            // The typed asset loads on its own; until it has, there is nothing to copy.
            (entry.snapshot)(world, handle.id())?;
            Some(((**entry).clone(), handle.clone()))
        }
        _ => None,
    }
}

/// Spawns, drives and hides the flashes drawn with a `SurfaceMaterial` (an exclusive system: the
/// materials are assets of types only the registry knows).
fn apply_surface_flashes(world: &mut World) {
    let requests = std::mem::take(&mut world.resource_mut::<TrackStates>().surface_requests);
    let mut flashes = world
        .remove_resource::<SurfaceFlashes>()
        .unwrap_or_default();
    if requests.is_empty() && flashes.live.is_empty() {
        world.insert_resource(flashes);
        return;
    }
    let registry = world.get_resource::<SurfaceMaterialRegistry>().cloned();
    let mut used = Vec::with_capacity(requests.len());
    for r in requests {
        let Some(registry) = &registry else {
            warn_once!(
                "a MeshFlash track draws with a SurfaceMaterial, but no surface material is \
                 registered with `add_surface_material_asset`"
            );
            break;
        };
        let key = template_key(&r.material);
        let Some((entry, template)) =
            resolve_template(world, &mut flashes, registry, &r.material, &key)
        else {
            continue;
        };
        used.push(r.owner);
        if !flashes.live.contains_key(&r.owner) {
            let pooled = flashes.pool.get_mut(&key).and_then(Vec::pop);
            let live = match pooled {
                Some(l) => l,
                None => {
                    // A new flash: its own copy of the material, on a new hidden entity.
                    let Some(copy) = (entry.clone_asset)(world, template.id())
                        .and_then(|boxed| (entry.add_asset)(world, boxed))
                    else {
                        continue;
                    };
                    let entity = world
                        .spawn((
                            Visibility::Hidden,
                            Transform::default(),
                            NotShadowCaster,
                            TrackEntity,
                        ))
                        .id();
                    (entry.insert_mesh_material)(&mut world.entity_mut(entity), copy.clone());
                    SurfaceLive { entity, copy }
                }
            };
            flashes.live.insert(r.owner, (key.clone(), live));
        }
        let (_, live) = &flashes.live[&r.owner];
        for (name, value) in &r.values {
            if let Err(e) = (entry.set)(world, live.copy.id(), name, value) {
                warn_once!(
                    "a MeshFlash track cannot set `{name}` on its material `{}`: {e}",
                    entry.name
                );
            }
        }
        world
            .entity_mut(live.entity)
            .insert((Mesh3d(r.mesh), r.transform, Visibility::Visible));
    }
    // What was drawn last frame and is not now goes back to the pool, hidden.
    let gone: Vec<(Entity, usize)> = flashes
        .live
        .keys()
        .filter(|k| !used.contains(k))
        .copied()
        .collect();
    for k in gone {
        if let Some((key, live)) = flashes.live.remove(&k) {
            if let Ok(mut e) = world.get_entity_mut(live.entity) {
                e.insert(Visibility::Hidden);
            }
            flashes.pool.entry(key).or_default().push(live);
        }
    }
    world.insert_resource(flashes);
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<TrackStates>()
        .init_resource::<SurfaceFlashes>()
        .init_resource::<TrackPool>()
        .add_message::<VfxEvent>()
        .add_systems(
            PostUpdate,
            (
                drive,
                age_decals,
                apply_pulse,
                apply_effect_pulses,
                apply_surface_flashes,
            )
                .chain()
                .in_set(VfxTrackSystems::Tracks)
                .before(bevy::transform::TransformSystems::Propagate),
        );
}

#[cfg(test)]
mod tests {
    use super::*;
    use prism_material::prelude::PostProcessMaterial;

    /// A post effect with a `#[weight]` (only the registry and the weight are exercised: its shader
    /// is never loaded).
    #[derive(PostProcessMaterial, Component, Clone, Debug)]
    #[post(shader = "post/none.wesl", name = "heat_haze")]
    struct HeatHaze {
        #[param]
        amount: f32,
        #[weight]
        strength: f32,
    }

    #[derive(PostProcessMaterial, Component, Clone, Debug)]
    #[post(shader = "post/none.wesl", name = "tint")]
    struct Tint {
        #[param]
        amount: f32,
        #[weight]
        strength: f32,
    }

    /// No `#[weight]`.
    #[derive(PostProcessMaterial, Component, Clone, Debug)]
    #[post(shader = "post/none.wesl", name = "plain")]
    struct Plain {
        #[param]
        amount: f32,
    }

    fn world_with_effects() -> (World, Entity) {
        let mut world = World::new();
        let mut registry = PostEffectRegistry::default();
        registry.register::<HeatHaze>();
        registry.register::<Tint>();
        registry.register::<Plain>();
        world.insert_resource(registry);
        world.init_resource::<TrackStates>();
        let camera = world
            .spawn((
                PostPulseTarget::default().with_effect_rest("tint", 0.2),
                HeatHaze {
                    amount: 1.0,
                    strength: 0.0,
                },
                Tint {
                    amount: 1.0,
                    strength: 0.2,
                },
            ))
            .id();
        (world, camera)
    }

    fn pulse(world: &mut World, name: &str, w: f32) {
        world
            .resource_mut::<TrackStates>()
            .effect_pulses
            .insert(name.to_string(), w);
        apply_effect_pulses(world);
    }

    #[test]
    fn a_named_pulse_moves_one_effect_and_leaves_the_others() {
        let (mut world, camera) = world_with_effects();
        pulse(&mut world, "heat_haze", 0.8);
        assert_eq!(world.get::<HeatHaze>(camera).unwrap().strength, 0.8);
        assert_eq!(
            world.get::<Tint>(camera).unwrap().strength,
            0.2,
            "another effect on the camera keeps its weight"
        );
        // The Rust type's name names the effect too; the pulse ends: back to rest (0 for an
        // effect with no rest listed, the listed one for `tint`).
        pulse(&mut world, "HeatHaze", 0.0);
        pulse(&mut world, "heat_haze", 0.0);
        assert_eq!(world.get::<HeatHaze>(camera).unwrap().strength, 0.0);
        pulse(&mut world, "tint", 0.9);
        assert_eq!(world.get::<Tint>(camera).unwrap().strength, 0.9);
        pulse(&mut world, "tint", 0.0);
        assert_eq!(world.get::<Tint>(camera).unwrap().strength, 0.2, "its rest");
    }

    #[test]
    fn an_unchanged_weight_does_not_mark_the_effect_changed() {
        let (mut world, camera) = world_with_effects();
        pulse(&mut world, "heat_haze", 0.5);
        world.clear_trackers();
        pulse(&mut world, "heat_haze", 0.5);
        let changed = world
            .entity(camera)
            .get_ref::<HeatHaze>()
            .unwrap()
            .is_changed();
        assert!(
            !changed,
            "the extraction would redo the effect's bind group"
        );
    }

    #[test]
    fn cameras_without_the_effect_or_the_target_are_left_alone() {
        let (mut world, camera) = world_with_effects();
        // No `PostPulseTarget`: not driven.
        let free = world
            .spawn(HeatHaze {
                amount: 1.0,
                strength: 0.3,
            })
            .id();
        // A target with no such effect: nothing to write, and no panic.
        let bare = world.spawn(PostPulseTarget::default()).id();
        pulse(&mut world, "heat_haze", 0.9);
        assert_eq!(world.get::<HeatHaze>(camera).unwrap().strength, 0.9);
        assert_eq!(world.get::<HeatHaze>(free).unwrap().strength, 0.3);
        assert!(world.get::<HeatHaze>(bare).is_none());
        // An effect without a `#[weight]`, or one nobody registered, changes nothing.
        pulse(&mut world, "plain", 1.0);
        pulse(&mut world, "heat_haz", 1.0);
    }

    #[test]
    fn a_crossing_is_seen_once() {
        // Forward: (prev, clock].
        assert!(
            crossed(-1.0, 0.0, 0.0, false),
            "an event at 0 fires on the first frame"
        );
        assert!(crossed(0.1, 0.2, 0.2, false));
        assert!(!crossed(0.2, 0.3, 0.2, false), "already fired at 0.2");
        // A loop: what is left of the old loop and what the new one has already passed.
        assert!(crossed(2.4, 0.05, 2.45, true));
        assert!(crossed(2.4, 0.05, 0.02, true));
        assert!(!crossed(2.4, 0.05, 1.0, true));
    }

    #[test]
    fn track_lengths_come_from_the_curves() {
        let l = Track::from(LightTrack::new(ParticleCurve::keys([
            (0.0, 0.0),
            (0.03, 5.0),
            (0.5, 0.0),
        ])));
        assert!((l.length() - 0.5).abs() < 1e-6);
        let l = Track::from(
            LightTrack::new(ParticleCurve::keys([(0.0, 1.0), (0.5, 0.0)]))
                .duration(2.0)
                .at(0.25),
        );
        assert_eq!((l.at(), l.length()), (0.25, 2.0));
        assert_eq!(Track::from(EventTrack::new("x")).length(), 0.0);
        assert_eq!(Track::from(EventTrack::new("x")).kind_name(), "Event");
    }
}
