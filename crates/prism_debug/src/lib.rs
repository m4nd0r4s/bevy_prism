//! Shader debugging (Phase 4, `docs/phase-4-design.md` §4): the WESL module `bevy_prism::debug`
//! (`debug::watch_*`, `is_selected`, `select_thread`), the debug buffer, the pixel and thread
//! inspectors, the visualization modes and the NaN/Inf detector.
//!
//! Everything that costs GPU time sits behind the `debug` feature (opt-in, decision P3): without
//! it there is no binding, def or variant, and the WESL module stays importable with no-op
//! functions.
//!
//! | Piece | Where |
//! |---|---|
//! | module `bevy_prism::debug` | [`DEBUG_WESL`], registered by [`install`] |
//! | module `bevy_prism::debug_surface` (templates) | [`DEBUG_SURFACE_WESL`], registered by `prism_material` |
//! | module `bevy_prism::debug_surface2d` (2D templates) | [`DEBUG_SURFACE2D_WESL`], registered by `prism_material` (`2d`) |
//! | binding in materials | `@group(3) @binding(127)` (2D: `@group(2)`), fragment only ([`MATERIAL_DEBUG_BINDING`]) |
//! | binding in kernels | `@group(3) @binding(0)`, only in the selected job ([`KERNEL_DEBUG_GROUP`]) |
//! | material debug variant | [`DebugKey`] in the pipeline key, defs from [`material_defs`] |
//! | selection | [`DebugSelection`] and [`DebugSettings`] (resources) |
//! | readback | [`DebugReports`] (pixel, thread, NaN) |
//!
//! ```no_run
//! # use bevy::prelude::*;
//! # use prism_debug::*;
//! # fn f(mut commands: Commands, camera: Entity, job: Entity) {
//! commands.insert_resource(DebugSelection::Pixel { camera, pos: UVec2::new(640, 360) });
//! commands.insert_resource(DebugSelection::Thread { job, gid: UVec3::new(10, 0, 0) });
//! commands.entity(job).insert(DebugWatch::labels(["velocity", "dist"]).log());
//! # }
//! ```

#![warn(missing_docs)]

#[cfg(feature = "debug")]
mod buffer;
pub mod complexity;
pub mod layout;
pub mod pixel;
pub mod thread;
pub mod view_modes;
pub mod watch;

use std::sync::atomic::{AtomicU32, Ordering};

use bevy::asset::uuid::Uuid;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use prism_bevy_compat::render::ShaderBuffer;
use prism_shader::{GeneratedModulesAppExt, ShaderDefVal};

pub use pixel::{PixelRecord, PixelReport, RecordPass, SurfaceInputValues, SurfaceValues};
pub use thread::{ThreadBinding, ThreadReport};
pub use view_modes::{DebugView, Legend, LegendKey, NanReport, heat};
pub use watch::{DebugWatch, WatchValue};

/// `true` with the `debug` feature.
pub const ENABLED: bool = cfg!(feature = "debug");

/// Path of the user-facing WESL module.
pub const DEBUG_MODULE: &str = "bevy_prism::debug";
/// Source of `bevy_prism::debug`.
pub const DEBUG_WESL: &str = include_str!("wesl/debug.wesl");
/// Path of the WESL module used by the fragment templates.
pub const DEBUG_SURFACE_MODULE: &str = "bevy_prism::debug_surface";
/// Source of `bevy_prism::debug_surface` (imports `bevy_prism::surface`).
pub const DEBUG_SURFACE_WESL: &str = include_str!("wesl/debug_surface.wesl");

/// Path of the WESL module used by the 2D fragment templates (`SurfaceMaterial2d`, `SpriteSurface`).
pub const DEBUG_SURFACE2D_MODULE: &str = "bevy_prism::debug_surface2d";
/// Source of `bevy_prism::debug_surface2d` (imports `bevy_prism::surface2d`).
pub const DEBUG_SURFACE2D_WESL: &str = include_str!("wesl/debug_surface2d.wesl");

/// `@group` of the debug binding in materials (the material group in Bevy 0.20).
pub const MATERIAL_DEBUG_GROUP: u32 = 3;
/// `@group` of the debug binding in 2D materials and sprites (their material group is 2).
pub const MATERIAL_2D_DEBUG_GROUP: u32 = 2;
/// `@binding` of the debug buffer in materials (outside the ranges for user bindings 0–99,
/// instances 100 and globals 110–125).
pub const MATERIAL_DEBUG_BINDING: u32 = 127;
/// `@group` of the debug buffer in kernels (0 = kernel, 1 = views; 2 stays free).
pub const KERNEL_DEBUG_GROUP: u32 = 3;
/// `@binding` of the debug buffer in kernels.
pub const KERNEL_DEBUG_BINDING: u32 = 0;

/// Bit 0: variant on; bits 8..16: [`DebugView`]; bits 16..32: epoch of the complexity table
/// ([`complexity`]), which forces re-specialization when a new size is measured.
static DEBUG_STATE: AtomicU32 = AtomicU32::new(0);

/// The debug part of a material's pipeline key (read in `bind_group_data()`).
/// Without the `debug` feature it is an empty type: the key does not change.
#[cfg(feature = "debug")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DebugKey {
    on: bool,
    view: u8,
    epoch: u16,
}

/// The debug part of a material's pipeline key (read in `bind_group_data()`).
/// Without the `debug` feature it is an empty type: the key does not change.
#[cfg(not(feature = "debug"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DebugKey;

impl DebugKey {
    /// The current global state (without the feature: off).
    pub fn current() -> Self {
        #[cfg(feature = "debug")]
        {
            let s = DEBUG_STATE.load(Ordering::Relaxed);
            let view = (s >> 8) as u8;
            Self {
                on: s & 1 != 0,
                view,
                // The epoch only enters the key in `Complexity` mode (others don't re-specialize).
                epoch: if view == DebugView::Complexity as u8 {
                    (s >> 16) as u16
                } else {
                    0
                },
            }
        }
        #[cfg(not(feature = "debug"))]
        {
            Self
        }
    }

    /// Is the debug variant on?
    pub fn is_on(&self) -> bool {
        #[cfg(feature = "debug")]
        {
            self.on
        }
        #[cfg(not(feature = "debug"))]
        {
            false
        }
    }

    /// Visualization mode of the variant.
    pub fn view(&self) -> DebugView {
        #[cfg(feature = "debug")]
        {
            DebugView::from_u8(self.view).unwrap_or_default()
        }
        #[cfg(not(feature = "debug"))]
        {
            DebugView::Lit
        }
    }
}

/// The global state of the material debug variant (for tests and the inspector).
pub fn debug_state() -> (bool, DebugView) {
    let s = DEBUG_STATE.load(Ordering::Relaxed);
    (
        s & 1 != 0,
        DebugView::from_u8((s >> 8) as u8).unwrap_or_default(),
    )
}

/// Does the debug variant need the opaque materials in the **forward** main pass? The view modes
/// (`DebugView::BaseColor` .. `Complexity`) replace the fragment's color, which only the main
/// pass's fragment can do; in deferred the color comes out of Bevy's lighting pass, which reads
/// the G-buffer. So while a mode is on, Prism materials draw as `Forward` even on a deferred
/// camera (prism-0cz.19), and the image equals the forward one. Always `false` without the
/// `debug` feature, and in `Lit` mode (the pixel inspector and the NaN detector still read the
/// G-buffer in deferred).
pub fn forces_forward() -> bool {
    let (on, view) = debug_state();
    on && view != DebugView::Lit
}

#[cfg(feature = "debug")]
fn set_debug_state(on: bool, view: DebugView) -> bool {
    let old = DEBUG_STATE.load(Ordering::Relaxed);
    let s = u32::from(on) | ((view as u32) << 8) | (old & 0xffff_0000);
    DEBUG_STATE.swap(s, Ordering::Relaxed) != s
}

/// Advances the complexity table epoch and touches the materials (they re-specialize with the
/// new sizes). Only in `Complexity` mode.
#[cfg(feature = "debug")]
pub fn refresh_complexity(world: &mut World) {
    let s = DEBUG_STATE.load(Ordering::Relaxed);
    if ((s >> 8) & 0xff) as u8 != DebugView::Complexity as u8 {
        return;
    }
    let epoch = ((s >> 16) as u16).wrapping_add(1);
    DEBUG_STATE.store((s & 0xffff) | (u32::from(epoch) << 16), Ordering::Relaxed);
    let touches = world
        .get_resource::<DebugTouch>()
        .map(|t| t.0.clone())
        .unwrap_or_default();
    for t in touches {
        t(world);
    }
}

/// Picks `A` without the `debug` feature and `B` with it (the derive generates both bind group
/// structs and uses this alias: only with the feature does the material layout have binding 127).
pub type Pick<A, B> = <(A, B) as Choose>::Out;

/// Implementation of [`Pick`].
pub trait Choose {
    /// The chosen type.
    type Out;
}

impl<A, B> Choose for (A, B) {
    #[cfg(feature = "debug")]
    type Out = B;
    #[cfg(not(feature = "debug"))]
    type Out = A;
}

/// Stable id of a name (32-bit FNV-1a, never 0): the material id of the records and of the
/// `MaterialId` mode.
pub fn name_id(name: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in name.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h.max(1)
}

/// Main-pass fragment defs (and deferred G-buffer defs) of a material in the debug variant:
/// `PRISM_DEBUG`, group/binding, the mode and the ids. Empty when the variant is off.
pub fn material_defs(key: &DebugKey, material: &str, variant: u32) -> Vec<ShaderDefVal> {
    material_defs_in(MATERIAL_DEBUG_GROUP, key, material, variant)
}

/// Like [`material_defs`], for a material whose bind group is `group` (3D: [`MATERIAL_DEBUG_GROUP`],
/// 2D and sprites: [`MATERIAL_2D_DEBUG_GROUP`]).
pub fn material_defs_in(
    group: u32,
    key: &DebugKey,
    material: &str,
    variant: u32,
) -> Vec<ShaderDefVal> {
    if !key.is_on() {
        return Vec::new();
    }
    vec![
        ShaderDefVal::Bool("PRISM_DEBUG".into(), true),
        ShaderDefVal::UInt("PRISM_DEBUG_GROUP".into(), group),
        ShaderDefVal::UInt("PRISM_DEBUG_BINDING".into(), MATERIAL_DEBUG_BINDING),
        ShaderDefVal::UInt("PRISM_DEBUG_VIEW".into(), key.view() as u32),
        ShaderDefVal::UInt("PRISM_DEBUG_MATERIAL".into(), name_id(material)),
        ShaderDefVal::UInt("PRISM_DEBUG_VARIANT".into(), variant),
        // Filled in by `prism_material`'s `specialize_debug` in `Complexity` mode.
        ShaderDefVal::UInt(complexity::DEF.into(), 0),
    ]
}

/// Defs of a kernel in debug (only the selected job).
pub fn kernel_defs() -> Vec<ShaderDefVal> {
    vec![
        ShaderDefVal::Bool("PRISM_DEBUG".into(), true),
        ShaderDefVal::UInt("PRISM_DEBUG_GROUP".into(), KERNEL_DEBUG_GROUP),
        ShaderDefVal::UInt("PRISM_DEBUG_BINDING".into(), KERNEL_DEBUG_BINDING),
    ]
}

/// Stable handle of the debug `ShaderBuffer` (materials bind it without access to the `World`).
pub fn debug_buffer_handle() -> Handle<ShaderBuffer> {
    Handle::Uuid(
        Uuid::from_u128(0x5052_4953_4d5f_4442_4700_0000_0000_0001),
        std::marker::PhantomData,
    )
}

/// 32-bit word of the internal debug mirrors (`CpuMirror<DebugWord>`): a dedicated type so
/// Prism's mirrors do not show up in the user's `CpuMirror<u32>` queries.
#[derive(prism_gpu::GpuType, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct DebugWord {
    /// The value.
    pub w: u32,
}

/// The words of an internal mirror as `u32`.
pub fn words(v: &[DebugWord]) -> &[u32] {
    bytemuck::cast_slice(v)
}

/// What the inspector is looking at.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub enum DebugSelection {
    /// Nothing.
    #[default]
    None,
    /// A pixel (physical, in the target) of a camera: turns on the material debug variant.
    Pixel {
        /// The camera.
        camera: Entity,
        /// The pixel.
        pos: UVec2,
    },
    /// A thread (`global_invocation_id`) of a job: only that job runs the debug variant.
    Thread {
        /// The job (`ComputeJob` or typed kernel).
        job: Entity,
        /// The thread.
        gid: UVec3,
    },
}

/// Which dispatch of the selected thread's job the thread inspector looks at (prism-0cz.21). The
/// default is "the job's first dispatch, every view", which is what a plain
/// [`DebugSelection::Thread`] has always meant.
///
/// - [`step`](Self::step): the n-th dispatch of a `ComputeSequence` or `ComputeJob` (counting the
///   repetitions of `.repeat(..)`, in order).
/// - [`command`](Self::command): a `GpuCommands` dispatch by its label (it has
///   no entity: select it with `job: Entity::PLACEHOLDER`).
/// - [`view`](Self::view): for a `#[view]` job (`PerView`), only the dispatch of that view slot
///   (`PrismViewSlots`); otherwise every view's dispatch records itself.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct DebugThreadScope {
    /// Index of the dispatch inside the job.
    pub step: Option<u32>,
    /// Label of a `GpuCommands` dispatch.
    pub command: Option<String>,
    /// View slot of a `#[view]` job.
    pub view: Option<u32>,
}

/// Visualization mode and NaN detector.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct DebugSettings {
    /// Mode of Prism materials.
    pub view: DebugView,
    /// Counts fragments with NaN/Inf (F6); the [`DebugView::NanInf`] mode turns this on by itself.
    pub nan_detector: bool,
    /// Keeps the debug variant on even without a selection (pre-warm, `watch` tests).
    pub keep_variant: bool,
    /// Camera for `F7` (select the first NaN); without it, the selected pixel's camera.
    pub camera: Option<Entity>,
}

impl DebugSettings {
    /// Does the material debug variant need to be on?
    pub fn variant_needed(&self, sel: &DebugSelection) -> bool {
        self.keep_variant
            || self.nan_detector
            || self.view != DebugView::Lit
            || matches!(sel, DebugSelection::Pixel { .. })
    }
}

/// The latest readbacks of the debug buffer (only with the `debug` feature).
#[derive(Resource, Clone, Debug, Default)]
pub struct DebugReports {
    /// Pixel inspector.
    pub pixel: Option<PixelReport>,
    /// Thread inspector.
    pub thread: Option<ThreadReport>,
    /// NaN/Inf detector.
    pub nan: Option<NanReport>,
    /// Bindings of the selected thread, read by `prism_compute` (copied into the next
    /// [`ThreadReport`]).
    pub thread_bindings: Vec<ThreadBinding>,
    /// Readbacks decoded so far.
    pub updates: u64,
}

/// Material id → name (for the records and the NaN detector).
#[derive(Resource, Clone, Debug, Default)]
pub struct DebugMaterialNames(HashMap<u32, String>);

impl DebugMaterialNames {
    /// Registers `name` (the id is [`name_id`]).
    pub fn insert(&mut self, name: &str) -> u32 {
        let id = name_id(name);
        self.0.insert(id, name.to_string());
        id
    }

    /// Name of the id.
    pub fn get(&self, id: u32) -> Option<&str> {
        self.0.get(&id).map(String::as_str)
    }
}

/// Functions that "touch" (`AssetMut::into_inner`) the assets of a material type, so Bevy
/// re-reads `bind_group_data()` (with the new [`DebugKey`]) and re-specializes.
#[derive(Resource, Default)]
pub struct DebugTouch(Vec<fn(&mut World)>);

/// Debug changes requested by keys, by the inspector (Wave 4) or by tests.
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub enum DebugCommand {
    /// Switches the visualization mode.
    ViewMode(DebugView),
    /// Turns the NaN/Inf detector on/off.
    NanDetector(bool),
    /// Selects, in the pixel inspector, the first NaN pixel of the latest readback.
    SelectFirstNan,
    /// Selects a pixel.
    SelectPixel {
        /// Camera.
        camera: Entity,
        /// Physical pixel.
        pos: UVec2,
    },
    /// Selects a thread of a job.
    SelectThread {
        /// Job.
        job: Entity,
        /// Thread.
        gid: UVec3,
    },
    /// Selects a thread of one dispatch of a job (a sequence step, a command, a view slot).
    SelectThreadIn {
        /// Job (`Entity::PLACEHOLDER` for a `GpuCommands` dispatch).
        job: Entity,
        /// Thread.
        gid: UVec3,
        /// Which dispatch.
        scope: DebugThreadScope,
    },
    /// Clears the selection.
    ClearSelection,
}

/// When present, `F5` is handled by another crate (the inspector, which also cycles the
/// `bevy_dev_tools` overlay modes), not by `prism_debug`.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct ExternalViewCycle;

/// Registers the material type `name` with the debugger: the id's name and the function that
/// touches the assets. Idempotent per name. Called by `add_surface_material`.
pub fn register_material(app: &mut App, name: &str, touch: fn(&mut World)) {
    register_touch(app, touch);
    app.world_mut()
        .resource_mut::<DebugMaterialNames>()
        .insert(name);
}

/// Registers only the function that touches the assets of a material type (the dynamic material
/// registers the names as each definition appears).
pub fn register_touch(app: &mut App, touch: fn(&mut World)) {
    install(app);
    let mut t = app.world_mut().resource_mut::<DebugTouch>();
    if !t.0.iter().any(|f| std::ptr::fn_addr_eq(*f, touch)) {
        t.0.push(touch);
    }
}

/// Installs debugging in the app (idempotent): always the WESL module `bevy_prism::debug`; with
/// the `debug` feature, also the buffer, the resources, the keys (F5/F6/F7) and the readback
/// systems.
pub fn install(app: &mut App) {
    if app.world().contains_resource::<DebugTouch>() {
        return;
    }
    app.register_type::<watch::DebugWatch>()
        .init_resource::<DebugTouch>()
        .init_resource::<DebugMaterialNames>()
        .init_resource::<DebugSelection>()
        .init_resource::<DebugThreadScope>()
        .init_resource::<DebugSettings>()
        .init_resource::<DebugReports>()
        .add_message::<DebugCommand>();
    if app.world().contains_resource::<Assets<Shader>>() {
        app.register_wesl_module(DEBUG_MODULE, DEBUG_WESL);
    }
    #[cfg(feature = "debug")]
    {
        use bevy::asset::AssetEventSystems;
        use bevy::camera::CameraUpdateSystems;
        if !app.world().contains_resource::<Assets<ShaderBuffer>>() {
            return;
        }
        buffer::create_buffer(app.world_mut());
        app.add_systems(PreUpdate, buffer::decode)
            .add_systems(Update, (keys, apply_commands).chain())
            .add_systems(
                PostUpdate,
                (
                    sync_variant.before(AssetEventSystems),
                    buffer::write_header.after(CameraUpdateSystems),
                ),
            );
    }
}

/// Turns the material debug variant on/off according to the selection and settings, and touches
/// the materials when it changes (Bevy re-specializes once).
#[cfg(feature = "debug")]
fn sync_variant(world: &mut World) {
    let sel = world.resource::<DebugSelection>().clone();
    let settings = world.resource::<DebugSettings>().clone();
    let on = settings.variant_needed(&sel);
    let view = if on { settings.view } else { DebugView::Lit };
    if set_debug_state(on, view) {
        info!(
            "prism_debug: debug variant {} (mode {})",
            if on { "on" } else { "off" },
            view.name()
        );
        let touches = world.resource::<DebugTouch>().0.clone();
        for t in touches {
            t(world);
        }
    }
}

/// `F5` cycles the modes, `F6` toggles the NaN detector, `F7` selects the first NaN.
#[cfg(feature = "debug")]
fn keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut out: MessageWriter<DebugCommand>,
    settings: Res<DebugSettings>,
    external: Option<Res<ExternalViewCycle>>,
) {
    let Some(keys) = keys else {
        return;
    };
    if keys.just_pressed(KeyCode::F5) && external.is_none() {
        out.write(DebugCommand::ViewMode(settings.view.next()));
    }
    if keys.just_pressed(KeyCode::F6) {
        out.write(DebugCommand::NanDetector(!settings.nan_detector));
    }
    if keys.just_pressed(KeyCode::F7) {
        out.write(DebugCommand::SelectFirstNan);
    }
}

#[cfg(feature = "debug")]
fn apply_commands(
    mut commands: MessageReader<DebugCommand>,
    mut settings: ResMut<DebugSettings>,
    mut sel: ResMut<DebugSelection>,
    mut scope: ResMut<DebugThreadScope>,
    reports: Res<DebugReports>,
    cameras: Query<Entity, With<Camera>>,
) {
    for c in commands.read() {
        match c {
            DebugCommand::ViewMode(v) => {
                settings.view = *v;
                info!("prism_debug: mode {}", v.name());
            }
            DebugCommand::NanDetector(on) => settings.nan_detector = *on,
            DebugCommand::SelectFirstNan => {
                let Some(first) = reports.nan.as_ref().and_then(|n| n.first) else {
                    info!("prism_debug: no NaN in the latest readback");
                    continue;
                };
                let camera = match *sel {
                    DebugSelection::Pixel { camera, .. } => Some(camera),
                    _ => settings.camera.or_else(|| cameras.iter().next()),
                };
                if let Some(camera) = camera {
                    *sel = DebugSelection::Pixel { camera, pos: first };
                }
            }
            DebugCommand::SelectPixel { camera, pos } => {
                *sel = DebugSelection::Pixel {
                    camera: *camera,
                    pos: *pos,
                }
            }
            DebugCommand::SelectThread { job, gid } => {
                *scope = DebugThreadScope::default();
                *sel = DebugSelection::Thread {
                    job: *job,
                    gid: *gid,
                }
            }
            DebugCommand::SelectThreadIn { job, gid, scope: s } => {
                *scope = s.clone();
                *sel = DebugSelection::Thread {
                    job: *job,
                    gid: *gid,
                }
            }
            DebugCommand::ClearSelection => {
                *scope = DebugThreadScope::default();
                *sel = DebugSelection::None
            }
        }
    }
}

/// The most commonly used debug types.
pub mod prelude {
    pub use crate::{
        DebugCommand, DebugReports, DebugSelection, DebugSettings, DebugThreadScope, DebugView,
        DebugWatch,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_defs() {
        assert_ne!(name_id("rock"), name_id("grass"));
        assert_ne!(name_id(""), 0);
        // With the variant off, no defs.
        assert!(material_defs(&DebugKey::current(), "rock", 1).is_empty());
        let names: Vec<String> = kernel_defs().iter().map(|d| format!("{d:?}")).collect();
        assert!(names.iter().any(|d| d.contains("PRISM_DEBUG_GROUP")));
    }

    #[test]
    fn variant_needed() {
        let s = DebugSettings::default();
        assert!(!s.variant_needed(&DebugSelection::None));
        assert!(s.variant_needed(&DebugSelection::Pixel {
            camera: Entity::PLACEHOLDER,
            pos: UVec2::ZERO
        }));
        // A thread selection does not turn on the material variant (only the selected job).
        assert!(!s.variant_needed(&DebugSelection::Thread {
            job: Entity::PLACEHOLDER,
            gid: UVec3::ZERO
        }));
    }
}
