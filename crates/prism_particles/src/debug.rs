//! Particle debugging (V6, `docs/guide/vfx.md` "Debugging particles"): the **NaN/Inf check** of
//! every particle attribute, and the **particle picker**. Both run on the GPU, only while asked
//! for, and only with the `debug` feature (the same opt-in as the material debug variant,
//! decision P3): without it the types below exist and every request is ignored.
//!
//! | Tool | How | Result |
//! |---|---|---|
//! | NaN/Inf check | [`ParticleDebug::nan`]: after the spawns of each type, one kernel looks at every live slot's position, age, velocity, lifetime and each cold attribute made of `f32`s | [`ParticleNanReport`]: per emitter type, how many particles are bad and **which attribute** |
//! | Highlight | [`ParticleDebug::highlight_nan`]: the kernel also repairs a bad particle (bad components become 0, a bad lifetime 1) and paints it magenta, so it can be seen, picked and its module debugged | |
//! | Picker | [`ParticleDebug::pick`]: a kernel projects every live particle with the camera's matrix, finds the nearest one under the pixel and copies its attributes into a small buffer | [`ParticlePick::picked`]: the attributes by name, its slot and its instance; then it is **followed** frame by frame until [`ParticlePick::clear`] |
//!
//! The material NaN detector (`F6`, `DebugView::NanInf`) turns the particle check on too, so one
//! switch looks at the surfaces and at the particles. The overdraw view needs nothing here: the
//! particle renderers are `SurfaceMaterial`s, so `DebugView::Overdraw` counts their fragments
//! (additive, no depth test) like any other.
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_particles::debug::{ParticleDebug, ParticleNanReport, PickRequest};
//!
//! fn debug(mut dbg: ResMut<ParticleDebug>, nan: Res<ParticleNanReport>, camera: Single<Entity, With<Camera>>) {
//!     dbg.nan = true; // look for NaN and Inf in every attribute of every type
//!     for t in &nan.types {
//!         for a in &t.attributes {
//!             warn!("{}: {} particles have a bad `{}`", t.type_name, a.count, a.name);
//!         }
//!     }
//!     // Pick what is under pixel (640, 360) of the camera's viewport.
//!     dbg.pick = Some(PickRequest::at(*camera, Vec2::new(640.0, 360.0)));
//! }
//! ```

#![cfg_attr(not(feature = "debug"), allow(dead_code))]

use bevy::prelude::*;

use crate::emitter::EmitterType;
use crate::layout::{LayoutAttribute, Role};

/// What to debug. Set the fields; the plugin does the rest each frame.
#[derive(Resource, Clone, Debug, Default)]
pub struct ParticleDebug {
    /// Count the NaN and Inf in every particle attribute ([`ParticleNanReport`]).
    pub nan: bool,
    /// With `nan`: repair what the check finds and paint it magenta (see the [module](self)).
    pub highlight_nan: bool,
    /// Pick the particle under a pixel: set it and read [`ParticlePick::picked`] a few frames
    /// later. The request is taken when it is answered.
    pub pick: Option<PickRequest>,
}

/// A request to pick the particle under a pixel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PickRequest {
    /// The camera whose view the pixel is in.
    pub camera: Entity,
    /// The pixel, in physical pixels from the top left of the camera's viewport.
    pub cursor: Vec2,
    /// How far from a particle's center the pixel may be, in physical pixels, at least (the
    /// particle's own size counts when it is bigger). Default 8.
    pub radius: f32,
}

impl PickRequest {
    /// A request for the pixel `cursor` of `camera`'s viewport, with the default radius.
    pub fn at(camera: Entity, cursor: Vec2) -> Self {
        Self {
            camera,
            cursor,
            radius: 8.0,
        }
    }
}

/// One attribute of a picked particle.
#[derive(Clone, Debug, PartialEq)]
pub struct PickedAttribute {
    /// The layout field's name.
    pub name: String,
    /// Its WGSL type.
    pub wgsl: String,
    /// Its role (`Role::Custom` for the module's own attributes).
    pub role: Role,
    /// The words of the value, as stored on the GPU.
    pub words: Vec<u32>,
    /// Made of `f32`s?
    pub float: bool,
}

impl PickedAttribute {
    /// The components as `f32`s (for a float attribute).
    pub fn floats(&self) -> Vec<f32> {
        self.words.iter().map(|w| f32::from_bits(*w)).collect()
    }

    /// The value as text: `(1.0, 2.0, 3.0)` for a vector, `7` for a `u32`.
    pub fn text(&self) -> String {
        let one = |w: u32| -> String {
            if self.float {
                let v = f32::from_bits(w);
                if v.is_finite() {
                    format!("{v:.4}")
                } else if v.is_nan() {
                    "NaN".into()
                } else if v > 0.0 {
                    "inf".into()
                } else {
                    "-inf".into()
                }
            } else if self.wgsl.contains("i32") {
                (w as i32).to_string()
            } else {
                w.to_string()
            }
        };
        match self.words.as_slice() {
            [w] => one(*w),
            ws => format!(
                "({})",
                ws.iter().map(|w| one(*w)).collect::<Vec<_>>().join(", ")
            ),
        }
    }

    /// Is any component NaN or Inf?
    pub fn is_bad(&self) -> bool {
        self.float && self.words.iter().any(|w| (w & 0x7f80_0000) == 0x7f80_0000)
    }
}

/// A particle the picker found.
#[derive(Clone, Debug, PartialEq)]
pub struct PickedParticle {
    /// The emitter type it belongs to.
    pub ty: EmitterType,
    /// The type's name as [`ParticleDiagnostics`](crate::ParticleDiagnostics) prints it.
    pub type_name: String,
    /// `ParticleModule::NAME` of its module.
    pub module: &'static str,
    /// Its slot in the type's arena.
    pub slot: u32,
    /// The instance row it belongs to (`slot / stride`): the owner's emitter instance.
    pub instance_row: u32,
    /// Its distance along the view axis when it was picked (m, to 1/64).
    pub depth: f32,
    /// How many particles were under the pixel.
    pub candidates: u32,
    /// `FrameCount` of the frame the attributes were read in.
    pub frame: u32,
    /// Is it still alive (`life > 0`)? A particle that died keeps its last attributes.
    pub alive: bool,
    /// Its attributes, in the layout's order.
    pub attributes: Vec<PickedAttribute>,
}

impl PickedParticle {
    /// The attribute named `name`.
    pub fn attribute(&self, name: &str) -> Option<&PickedAttribute> {
        self.attributes.iter().find(|a| a.name == name)
    }

    /// The `f32` components of the attribute `name`.
    pub fn floats(&self, name: &str) -> Option<Vec<f32>> {
        self.attribute(name).map(PickedAttribute::floats)
    }
}

/// The picker's state: what it found, and what it is following.
#[derive(Resource, Default, Debug)]
pub struct ParticlePick {
    /// The latest picked particle (followed every frame until [`clear`](Self::clear)).
    pub picked: Option<PickedParticle>,
    /// Requests that found no particle under the pixel.
    pub misses: u32,
    /// Requests answered (a pick or a miss).
    pub answered: u32,
    pub(crate) pending: Option<Pending>,
    pub(crate) tracking: Option<(EmitterType, u32)>,
    pub(crate) next_id: u32,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Pending {
    pub id: u32,
    pub request: PickRequest,
    pub waited: u32,
}

impl ParticlePick {
    /// Stops following the picked particle and forgets it.
    pub fn clear(&mut self) {
        self.picked = None;
        self.tracking = None;
        self.pending = None;
    }

    /// Is a request on its way?
    pub fn is_searching(&self) -> bool {
        self.pending.is_some()
    }
}

/// One attribute with bad values, in a type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttributeNan {
    /// The layout field's name (`pos`, `custom`).
    pub name: String,
    /// Particles with a NaN or Inf in it, in the frame read.
    pub count: u32,
}

/// What the NaN/Inf check found in one emitter type.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypeNan {
    /// The type's name as the diagnostics print it.
    pub type_name: String,
    /// `ParticleModule::NAME` of its module.
    pub module: &'static str,
    /// Particles with a bad value in any attribute.
    pub bad_particles: u32,
    /// The lowest slot of those.
    pub first_slot: Option<u32>,
    /// Attributes with bad values (empty when the type is clean).
    pub attributes: Vec<AttributeNan>,
}

/// The NaN/Inf check's result (while [`ParticleDebug::nan`] is on): one entry per emitter type
/// that has instances, about two frames behind.
#[derive(Resource, Default, Debug, Clone, PartialEq, Eq)]
pub struct ParticleNanReport {
    /// `FrameCount` of the latest readback applied.
    pub frame: u32,
    /// Types with particles, clean or not.
    pub types: Vec<TypeNan>,
}

impl ParticleNanReport {
    /// Particles with a bad value, over every type.
    pub fn total(&self) -> u32 {
        self.types.iter().map(|t| t.bad_particles).sum()
    }

    /// Does any type have bad particles?
    pub fn any(&self) -> bool {
        self.total() > 0
    }

    /// The first type with bad particles.
    pub fn first_bad(&self) -> Option<&TypeNan> {
        self.types.iter().find(|t| t.bad_particles > 0)
    }
}

// ------------------------------------------------------------------------------------------------
// What the arena needs to record the passes
// ------------------------------------------------------------------------------------------------

/// How big a type's particles look on screen, for the picker: what the renderer draws, not only the
/// billboard's size. `shape`: 0 billboard (also a ribbon: its strip is as wide as the size, but its
/// length between two points is not tested), 1 stretched (a rectangle along the screen-space
/// velocity), 2 oriented (the quad of the particle's `axis` and `rotation`), 3 mesh (the mesh's
/// bounding sphere scaled by the size).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PickFootprint {
    pub shape: u32,
    pub velocity_scale: f32,
    pub min_length: f32,
    pub max_length: f32,
    /// Radius of the mesh's bounding sphere around its origin (m, at size 1).
    pub mesh_radius: f32,
    /// First word of the `axis` and the `rotation` in the cold element (`u32::MAX`: none).
    pub axis_word: u32,
    pub rot_word: u32,
}

impl Default for PickFootprint {
    fn default() -> Self {
        Self {
            shape: 0,
            velocity_scale: 0.0,
            min_length: 0.0,
            max_length: 0.0,
            mesh_radius: 0.5,
            axis_word: u32::MAX,
            rot_word: u32::MAX,
        }
    }
}

impl PickFootprint {
    /// The footprint of what `render` draws for a layout with `attrs`; `mesh_radius` is the
    /// bounding radius of its mesh.
    pub(crate) fn of(
        render: Option<&crate::render::ParticleRender>,
        attrs: &[LayoutAttribute],
        mesh_radius: f32,
    ) -> Self {
        use crate::render::ParticleShape as S;
        let Some(r) = render else {
            return Self::default();
        };
        let cold = |role: Role| {
            attrs
                .iter()
                .find(|a| a.role == role && !a.hot)
                .map_or(u32::MAX, |a| a.word)
        };
        Self {
            shape: match r.shape {
                S::Billboard | S::Ribbon => 0,
                S::Stretched => 1,
                S::Oriented => 2,
                S::Mesh => 3,
            },
            velocity_scale: r.stretch.velocity_scale,
            min_length: r.stretch.min_length,
            max_length: r.stretch.max_length,
            mesh_radius,
            axis_word: cold(Role::Axis),
            rot_word: cold(Role::Rotation),
        }
    }
}

/// The pick pass of a frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PickStep {
    /// Which way the camera looks (world space).
    pub forward: Vec3,
    pub clip_from_world: Mat4,
    pub viewport: Vec2,
    pub cursor: Vec2,
    pub radius: f32,
    pub proj_scale: f32,
    pub request: u32,
    /// Follow this slot of this type instead of searching.
    pub track: Option<(EmitterType, u32)>,
}

/// What the debug passes of a frame are (computed once, copied into each type's step).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DebugStep {
    /// Check for NaN, and with this highlight.
    pub nan: Option<bool>,
    pub pick: Option<PickStep>,
}

/// Request id stamped on the result of a followed slot.
pub(crate) const TRACK_REQUEST: u32 = u32::MAX - 1;

/// Per-arena state of the debug tools (the CPU mirrors of the result buffers).
#[derive(Default)]
pub(crate) struct ArenaDebug {
    pub nan_mirror: Option<Entity>,
    pub pick_mirror: Option<Entity>,
    pub warned: Vec<String>,
}

#[cfg(feature = "debug")]
pub(crate) use gpu::{DebugBuffers, build, queue};

#[cfg(not(feature = "debug"))]
pub(crate) use off::{DebugBuffers, build, queue};

/// The attributes of a layout that the NaN check looks at in the cold element: the float ones.
pub(crate) fn nan_cold_table(attrs: &[LayoutAttribute]) -> Vec<&LayoutAttribute> {
    attrs
        .iter()
        .filter(|a| !a.hot && a.float && a.words > 0)
        .collect()
}

/// The hot attributes in the order of the result words 2..5 (position, age, velocity, lifetime).
pub(crate) fn nan_hot_names(attrs: &[LayoutAttribute]) -> [Option<&LayoutAttribute>; 4] {
    let find = |r: Role| attrs.iter().find(|a| a.role == r);
    [
        find(Role::Position),
        find(Role::Age),
        find(Role::Velocity),
        find(Role::Lifetime),
    ]
}

/// Without the `debug` feature the tools are off: nothing is allocated, recorded or read.
#[cfg(not(feature = "debug"))]
mod off {
    use bevy::prelude::*;

    use super::DebugStep;
    use crate::layout::LayoutDesc;
    use crate::pool::{ParticleBuffers, ParticleRecipes};

    #[derive(Clone)]
    pub(crate) struct DebugBuffers;

    impl DebugBuffers {
        pub(crate) fn new(
            _gpu: &mut prism_gpu::GpuAssets,
            _desc: &LayoutDesc,
            _cold_stride: u32,
            _footprint: super::PickFootprint,
        ) -> Self {
            Self
        }
    }

    pub(crate) fn queue(
        _recipes: &mut ParticleRecipes,
        _b: &ParticleBuffers,
        _key: crate::emitter::EmitterType,
        _n_slots: u32,
        _step: &DebugStep,
    ) {
    }

    pub(crate) fn build(app: &mut App) {
        app.init_resource::<super::ParticleDebug>()
            .init_resource::<super::ParticlePick>()
            .init_resource::<super::ParticleNanReport>()
            .init_resource::<super::DebugFrame>();
    }
}

#[cfg(feature = "debug")]
#[allow(clippy::field_reassign_with_default)] // the uniform structs carry padding fields
mod gpu {
    use std::sync::Arc;

    use bevy::math::{UVec4, Vec4};
    use prism_compute::prelude::*;
    use prism_gpu::prelude::*;
    use prism_gpu::{CpuMirror, gpu_type};

    use super::*;
    use crate::arena::ParticleTypes;
    use crate::kernels::embed_shader;
    use crate::layout::LayoutDesc;
    use crate::pool::{ParticleBuffers, ParticleRecipes, ParticleSystems};
    use crate::types::{ParticleCore, ParticleInstance};

    /// Words of the pick result before the cold element: depth, slot, hits, request, then the
    /// hot particle (8 words).
    const PICK_HEADER: u32 = 12;

    /// Uniform of the NaN kernel.
    #[gpu_type(auto_pad, uniform)]
    #[derive(Clone, Copy, Default, Debug)]
    pub(crate) struct ParticleNanSettings {
        /// 0 clear, 1 check.
        pub phase: u32,
        pub n_slots: u32,
        pub n_attrs: u32,
        pub cold_stride: u32,
        pub result_len: u32,
        pub highlight: u32,
    }

    /// Uniform of the pick kernel.
    #[gpu_type(auto_pad, uniform)]
    #[derive(Clone, Copy, Default, Debug)]
    pub(crate) struct ParticlePickSettings {
        pub clip_from_world: Mat4,
        pub viewport: Vec2,
        pub cursor: Vec2,
        pub radius: f32,
        pub proj_scale: f32,
        pub default_size: f32,
        pub has_size: u32,
        /// 0 clear, 1 depth, 2 slot, 3 copy.
        pub phase: u32,
        pub n_slots: u32,
        pub stride: u32,
        pub cold_stride: u32,
        pub track_slot: u32,
        pub request: u32,
        /// The renderer's footprint (see [`PickFootprint`](super::PickFootprint)).
        pub shape: u32,
        pub velocity_scale: f32,
        pub min_length: f32,
        pub max_length: f32,
        pub mesh_radius: f32,
        pub axis_word: u32,
        pub rot_word: u32,
        pub cam_fwd: Vec3,
    }

    /// The NaN check of a type's attributes.
    #[derive(Kernel, Clone)]
    #[kernel(shader = "embedded://prism_particles/k/particle_nan.wesl")]
    pub(crate) struct ParticleNan {
        #[storage(read_write)]
        pub particles: GpuBuffer<ParticleCore>,
        #[storage(read_write)]
        pub looks: GpuBuffer<Vec4>,
        #[storage(read)]
        pub attrs: GpuBuffer<UVec4>,
        #[storage(read_write, atomic)]
        pub result: GpuBuffer<u32>,
        #[param]
        pub settings: ParticleNanSettings,
    }

    /// The picker.
    #[derive(Kernel, Clone)]
    #[kernel(
        shader = "embedded://prism_particles/k/particle_pick.wesl",
        name = "particle_pick"
    )]
    pub(crate) struct ParticlePickKernel {
        #[storage(read)]
        pub particles: GpuBuffer<ParticleCore>,
        #[storage(read)]
        pub looks: GpuBuffer<Vec4>,
        #[storage(read)]
        pub instances: GpuBuffer<ParticleInstance>,
        #[storage(read_write, atomic)]
        pub result: GpuBuffer<u32>,
        #[param]
        pub settings: ParticlePickSettings,
    }

    /// A type's buffers for the debug passes.
    #[derive(Clone)]
    pub(crate) struct DebugBuffers {
        /// `[bad, first, pos, age, vel, life, cold attributes..]`.
        pub nan: GpuBuffer<u32>,
        pub nan_len: u32,
        /// The cold attributes the check looks at: `(first word, words, 0, 0)`.
        pub nan_table: GpuBuffer<UVec4>,
        pub nan_attrs: u32,
        pub pick: GpuBuffer<u32>,
        pub pick_len: u32,
        pub attrs: Arc<Vec<LayoutAttribute>>,
        pub footprint: super::PickFootprint,
    }

    impl DebugBuffers {
        pub(crate) fn new(
            gpu: &mut GpuAssets,
            desc: &LayoutDesc,
            cold_stride: u32,
            footprint: super::PickFootprint,
        ) -> Self {
            let attrs = desc.attributes();
            let table: Vec<UVec4> = nan_cold_table(&attrs)
                .iter()
                .map(|a| UVec4::new(a.word, a.words, 0, 0))
                .collect();
            let nan_attrs = table.len() as u32;
            let nan_len = 6 + nan_attrs;
            let pick_len = PICK_HEADER + cold_stride * 4;
            Self {
                nan: gpu.buffer(vec![0u32; nan_len as usize]),
                nan_len,
                nan_table: gpu.buffer(if table.is_empty() {
                    vec![UVec4::ZERO]
                } else {
                    table
                }),
                nan_attrs,
                pick: gpu.buffer(vec![0u32; pick_len as usize]),
                pick_len,
                attrs: Arc::new(attrs),
                footprint,
            }
        }
    }

    pub(crate) fn queue(
        recipes: &mut ParticleRecipes,
        b: &ParticleBuffers,
        key: EmitterType,
        n_slots: u32,
        step: &DebugStep,
    ) {
        let d = b.debug.clone();
        let st = GpuStage::FrameStart;
        if let Some(highlight) = step.nan {
            let (particles, looks) = (b.particles().clone(), b.looks_vec4().clone());
            let cold_stride = b.cold_stride();
            recipes.push_debug(
                key,
                Box::new(move |gpu| {
                    let mut settings = ParticleNanSettings::default();
                    settings.n_slots = n_slots;
                    settings.n_attrs = d.nan_attrs;
                    settings.cold_stride = cold_stride;
                    settings.result_len = d.nan_len;
                    settings.highlight = u32::from(highlight);
                    let kernel = |s| ParticleNan {
                        particles: particles.clone(),
                        looks: looks.clone(),
                        attrs: d.nan_table.clone(),
                        result: d.nan.clone(),
                        settings: s,
                    };
                    gpu.dispatch(kernel(settings)).threads(d.nan_len).stage(st);
                    settings.phase = 1;
                    gpu.dispatch(kernel(settings)).threads(n_slots).stage(st);
                }),
            );
        }
        if let Some(p) = step.pick {
            // A followed slot belongs to one type: the others do not search.
            if let Some((ty, _)) = p.track
                && ty != key
            {
                return;
            }
            let (particles, looks, instances) = (
                b.particles().clone(),
                b.looks_vec4().clone(),
                b.instances().clone(),
            );
            let d = b.debug.clone();
            let (stride, cold_stride) = (b.stride(), b.cold_stride());
            let (has_size, track) = (
                d.attrs.iter().any(|a| a.role == Role::Size),
                p.track.map_or(u32::MAX, |(_, s)| s),
            );
            recipes.push_debug(
                key,
                Box::new(move |gpu| {
                    let mut s = ParticlePickSettings::default();
                    s.clip_from_world = p.clip_from_world;
                    s.viewport = p.viewport;
                    s.cursor = p.cursor;
                    s.radius = p.radius;
                    s.proj_scale = p.proj_scale;
                    s.default_size = 0.05;
                    s.has_size = u32::from(has_size);
                    s.n_slots = n_slots;
                    s.stride = stride;
                    s.cold_stride = cold_stride;
                    s.track_slot = track;
                    s.request = p.request;
                    s.shape = d.footprint.shape;
                    s.velocity_scale = d.footprint.velocity_scale;
                    s.min_length = d.footprint.min_length;
                    s.max_length = d.footprint.max_length;
                    s.mesh_radius = d.footprint.mesh_radius;
                    s.axis_word = d.footprint.axis_word;
                    s.rot_word = d.footprint.rot_word;
                    s.cam_fwd = p.forward;
                    let kernel = |s| ParticlePickKernel {
                        particles: particles.clone(),
                        looks: looks.clone(),
                        instances: instances.clone(),
                        result: d.pick.clone(),
                        settings: s,
                    };
                    gpu.dispatch(kernel(s)).threads(1).stage(st);
                    for phase in 1..=2 {
                        s.phase = phase;
                        gpu.dispatch(kernel(s)).threads(n_slots).stage(st);
                    }
                    s.phase = 3;
                    gpu.dispatch(kernel(s)).threads(1).stage(st);
                }),
            );
        }
    }

    // ---- the CPU side ---------------------------------------------------------------------

    /// Plans the frame: what the passes are, from the settings, the cameras and what the picker
    /// follows.
    fn plan(
        mut frame: ResMut<super::DebugFrame>,
        mut dbg: ResMut<ParticleDebug>,
        mut pick: ResMut<ParticlePick>,
        cameras: Query<(Entity, &Camera, &GlobalTransform)>,
        settings: Option<Res<prism_debug::DebugSettings>>,
    ) {
        // The material NaN detector (F6, the `NanInf` mode) looks at the particles too.
        let nan = dbg.nan
            || settings.is_some_and(|s| s.nan_detector || s.view == prism_debug::DebugView::NanInf);
        let mut step = DebugStep {
            nan: nan.then_some(dbg.highlight_nan),
            pick: None,
        };
        if pick.pending.is_none()
            && let Some(request) = dbg.pick.take()
        {
            pick.next_id = pick.next_id.wrapping_add(1) % (TRACK_REQUEST - 1);
            let id = pick.next_id.max(1);
            pick.pending = Some(Pending {
                id,
                request,
                waited: 0,
            });
        }
        let camera_step = |request: PickRequest, id: u32, track| {
            let (_, cam, gt) = cameras.get(request.camera).ok()?;
            let viewport = cam.physical_viewport_size()?.as_vec2();
            let clip_from_view = cam.clip_from_view();
            Some(PickStep {
                forward: gt.forward().as_vec3(),
                clip_from_world: clip_from_view * gt.to_matrix().inverse(),
                viewport,
                cursor: request.cursor,
                radius: request.radius,
                proj_scale: clip_from_view.y_axis.y * viewport.y * 0.5,
                request: id,
                track,
            })
        };
        if let Some(p) = pick.pending {
            step.pick = camera_step(p.request, p.id, None);
        } else if let Some(track) = pick.tracking {
            // Following needs the particle's slot only; the camera is irrelevant, but the kernel
            // wants a valid uniform.
            let any = cameras.iter().next().map(|(e, ..)| e);
            step.pick = any.and_then(|c| {
                camera_step(PickRequest::at(c, Vec2::ZERO), TRACK_REQUEST, Some(track))
            });
        }
        frame.0 = step;
    }

    /// Creates the CPU mirrors of the result buffers of the types that are being debugged.
    fn ensure_mirrors(
        mut commands: Commands,
        mut types: ResMut<ParticleTypes>,
        frame: Res<super::DebugFrame>,
    ) {
        types.each_debug(|t| {
            if frame.0.nan.is_some() && t.state.nan_mirror.is_none() {
                t.state.nan_mirror = Some(
                    commands
                        .spawn((
                            CpuMirror::new(&t.buffers.debug.nan),
                            Name::new(format!("prism_particles: {} (NaN check)", t.name)),
                        ))
                        .id(),
                );
            }
            if frame.0.pick.is_some() && t.state.pick_mirror.is_none() {
                t.state.pick_mirror = Some(
                    commands
                        .spawn((
                            CpuMirror::new(&t.buffers.debug.pick),
                            Name::new(format!("prism_particles: {} (picker)", t.name)),
                        ))
                        .id(),
                );
            }
        });
    }

    /// Decodes what the mirrors read.
    fn read(
        mut types: ResMut<ParticleTypes>,
        mirrors: Query<&CpuMirror<u32>>,
        frame: Res<super::DebugFrame>,
        mut nan: ResMut<ParticleNanReport>,
        mut pick: ResMut<ParticlePick>,
    ) {
        if frame.0.nan.is_none() {
            if !nan.types.is_empty() || nan.frame != 0 {
                *nan = ParticleNanReport::default();
            }
        } else {
            let mut report = Vec::new();
            let mut latest = nan.frame;
            types.each_debug(|t| {
                if t.rows == 0 {
                    return;
                }
                let Some(Ok(m)) = t.state.nan_mirror.map(|e| mirrors.get(e)) else {
                    return;
                };
                let Some(words) = m.latest() else { return };
                if words.len() < t.buffers.debug.nan_len as usize {
                    return;
                }
                latest = latest.max(m.frame());
                let attrs = &t.buffers.debug.attrs;
                let hot = nan_hot_names(attrs);
                let cold = nan_cold_table(attrs);
                let mut attributes = Vec::new();
                for (i, a) in hot.iter().enumerate() {
                    let n = words[2 + i];
                    if let Some(a) = a
                        && n > 0
                    {
                        attributes.push(AttributeNan {
                            name: a.name.clone(),
                            count: n,
                        });
                    }
                }
                for (j, a) in cold.iter().enumerate() {
                    let n = words[6 + j];
                    if n > 0 {
                        attributes.push(AttributeNan {
                            name: a.name.clone(),
                            count: n,
                        });
                    }
                }
                let bad = words[0];
                for a in &attributes {
                    let key = format!("{}.{}", t.name, a.name);
                    if !t.state.warned.contains(&key) {
                        warn!(
                            "prism_particles: NaN or Inf in `{}` of the emitter type `{}` (module \
                             `{}`): {} particles in the frame read",
                            a.name, t.name, t.module, a.count
                        );
                        t.state.warned.push(key);
                    }
                }
                report.push(TypeNan {
                    type_name: t.name.to_string(),
                    module: t.module,
                    bad_particles: bad,
                    first_slot: (bad > 0).then_some(words[1]),
                    attributes,
                });
            });
            let r = ParticleNanReport {
                frame: latest,
                types: report,
            };
            if *nan != r {
                *nan = r;
            }
        }

        // The picker.
        if frame.0.pick.is_none() {
            return;
        }
        let want = frame.0.pick.map(|p| p.request);
        let Some(want) = want else { return };
        // (type, name, module, stride, words, attrs, updates)
        struct Got {
            key: EmitterType,
            name: String,
            module: &'static str,
            stride: u32,
            words: Vec<u32>,
            attrs: Arc<Vec<LayoutAttribute>>,
            frame: u32,
        }
        let mut got: Vec<Got> = Vec::new();
        let mut expected = 0;
        types.each_debug(|t| {
            if t.rows == 0 {
                return;
            }
            expected += 1;
            let Some(Ok(m)) = t.state.pick_mirror.map(|e| mirrors.get(e)) else {
                return;
            };
            let Some(words) = m.latest() else { return };
            if words.len() < t.buffers.debug.pick_len as usize || words[3] != want {
                return;
            }
            got.push(Got {
                key: t.key,
                name: t.name.to_string(),
                module: t.module,
                stride: t.buffers.stride(),
                words: words.to_vec(),
                attrs: t.buffers.debug.attrs.clone(),
                frame: m.frame(),
            });
        });
        if let Some(p) = pick.pending.as_mut() {
            p.waited += 1;
            // Every running type answered, or a type that records nothing is not worth waiting for.
            if got.len() < expected && p.waited < 8 {
                return;
            }
            let best = got
                .iter()
                .filter(|g| g.words[2] > 0 && g.words[1] != u32::MAX)
                .min_by_key(|g| g.words[0]);
            pick.answered += 1;
            pick.pending = None;
            match best {
                Some(g) => {
                    let candidates = got.iter().map(|g| g.words[2]).sum();
                    pick.tracking = Some((g.key, g.words[1]));
                    pick.picked = Some(decode(g, candidates));
                }
                None => {
                    pick.misses += 1;
                    pick.picked = None;
                    pick.tracking = None;
                }
            }
        } else if let Some((key, slot)) = pick.tracking
            && let Some(g) = got
                .iter()
                .find(|g| g.key == key && g.words[1] == slot && g.words[3] == TRACK_REQUEST)
        {
            let candidates = pick.picked.as_ref().map_or(1, |p| p.candidates);
            pick.picked = Some(decode(g, candidates));
        }

        fn decode(g: &Got, candidates: u32) -> PickedParticle {
            let slot = g.words[1];
            let hot = &g.words[4..12];
            let cold = &g.words[12..];
            let attributes = g
                .attrs
                .iter()
                .map(|a| {
                    let src = if a.hot { hot } else { cold };
                    let w = a.word as usize;
                    PickedAttribute {
                        name: a.name.clone(),
                        wgsl: a.wgsl.clone(),
                        role: a.role,
                        words: src.get(w..w + a.words as usize).unwrap_or(&[]).to_vec(),
                        float: a.float,
                    }
                })
                .collect();
            PickedParticle {
                ty: g.key,
                type_name: g.name.clone(),
                module: g.module,
                slot,
                instance_row: slot / g.stride.max(1),
                depth: (g.words[0] & 0xffff) as f32 / 64.0,
                candidates,
                frame: g.frame,
                alive: f32::from_bits(hot[7]) > 0.0,
                attributes,
            }
        }
    }

    pub(crate) fn build(app: &mut App) {
        for (name, src) in [
            ("particle_nan", include_str!("wesl/nan.wesl")),
            ("particle_pick", include_str!("wesl/pick.wesl")),
        ] {
            embed_shader(app, &format!("prism_particles/k/{name}.wesl"), src);
        }
        app.init_resource::<ParticleDebug>()
            .init_resource::<ParticlePick>()
            .init_resource::<ParticleNanReport>()
            .init_resource::<super::DebugFrame>()
            .add_kernel::<ParticleNan>()
            .add_kernel::<ParticlePickKernel>()
            .add_systems(
                PreUpdate,
                (plan, ensure_mirrors)
                    .chain()
                    .after(ParticleSystems::Tick)
                    .before(ParticleSystems::Prepare),
            )
            .add_systems(PreUpdate, read.after(ParticleSystems::Record));
    }
}

/// The debug passes of the frame (a resource the arena copies into each type's step).
#[derive(Resource, Default, Clone, Copy, Debug)]
pub(crate) struct DebugFrame(pub DebugStep);
