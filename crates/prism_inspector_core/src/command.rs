//! [`InspectorCommand`]: the single path for the UI and the tests to change the app
//! (`docs/phase-4-design.md` §5.1). Applied in `Update` (before `PostUpdate`, where Bevy
//! decides specialization: swapping an entity's material there crashes the app, prism-sjr.24).

use std::collections::HashMap;
use std::ops::Range;
use std::path::PathBuf;

use bevy::asset::{UntypedAssetId, UntypedHandle};
use bevy::ecs::message::MessageCursor;
use bevy::prelude::*;
use prism_asset::{DynamicAsset, DynamicSurfaceMaterial, MatError, SurfaceMaterialRegistry};
use prism_bevy_compat::render::ShaderBuffer;
use prism_compute::{JobStatus, Paused, Quarantined};
use prism_debug::{DebugCommand, DebugView};
use prism_gpu::{GpuBytesMirror, buffer_element};
use prism_material::SurfaceMaterialTypes;
use prism_material::fields::{Changed, MatValue};

use crate::model::{TexelSource, TexelValue};
use crate::undo::{UndoOp, UndoScope, UndoStack};
use crate::{ErrorLog, InspectorState, NodesPanelCommand};
use std::sync::Arc;

/// A request to the app (see the [module](self)).
#[derive(Message, Clone, Debug)]
pub enum InspectorCommand {
    /// Changes a param (by name) of a typed or dynamic material.
    SetParam {
        /// The material.
        material: UntypedAssetId,
        /// The field.
        name: String,
        /// The value.
        value: MatValue,
    },
    /// Changes a variant (`bool`/enum) or the `blend`.
    SetVariant {
        /// The material.
        material: UntypedAssetId,
        /// The field.
        name: String,
        /// The value.
        value: MatValue,
    },
    /// Swaps a texture (`None` removes the texture from an optional field).
    SetTexture {
        /// The material.
        material: UntypedAssetId,
        /// The field.
        name: String,
        /// The image.
        image: Option<Handle<Image>>,
    },
    /// Resets the field to the inherited (parent) value or to the type's `Default`.
    ResetParam {
        /// The material.
        material: UntypedAssetId,
        /// The field.
        name: String,
    },
    /// Writes the material to the `.mat.ron` it came from (save-back, §2.5).
    Save {
        /// The material.
        material: UntypedAssetId,
    },
    /// Writes the material to a new `.mat.ron` (decision P2: "Save" for a material created in code).
    SaveAs {
        /// The material.
        material: UntypedAssetId,
        /// Asset path of the new file.
        path: String,
    },
    /// Swaps an entity's material (in `Update`, prism-sjr.24): removes the known
    /// `MeshMaterial3d`s and inserts the one for `material`.
    AssignMaterial {
        /// The entity.
        entity: Entity,
        /// The new material (`StandardMaterial`, a surface material with a `.mat.ron`, or dynamic).
        material: UntypedHandle,
    },
    /// Previews a material on a sphere ([`MaterialPreview`](crate::MaterialPreview)); `None` hides
    /// the preview (its camera goes inactive).
    PreviewMaterial(Option<UntypedAssetId>),
    /// Draws the preview on another mesh (the mesh picker of the Materials panel).
    PreviewScene(crate::PreviewScene),
    /// Another light preset for the preview.
    PreviewLight(crate::PreviewLight),
    /// Puts the preview camera at an orbit around the mesh (`yaw`, `pitch` in radians; the pitch
    /// is clamped): a drag on the preview.
    PreviewOrbit {
        /// Around the vertical axis.
        yaw: f32,
        /// Above (positive) or below the mesh.
        pitch: f32,
    },
    /// Another background behind the preview's mesh (the main preview of the graph workspace).
    PreviewBackground(crate::PreviewBackground),
    /// The preview renders on demand (the main preview of the graph workspace shows) or not.
    PreviewOnDemand(bool),
    /// Something the preview shows changed: an on-demand preview draws for a few frames.
    PreviewWake,
    /// Puts the preview camera at a distance from the mesh (the wheel over the main preview;
    /// clamped to [`DISTANCE_RANGE`](crate::DISTANCE_RANGE)).
    PreviewDolly(f32),
    /// Pauses a job (`Paused`).
    PauseJob(Entity),
    /// Unpauses a job (also lifts the quarantine).
    ResumeJob(Entity),
    /// Restores the materials in quarantine (`Some(name)`: only that material's; Phase 5 §5.6).
    RestoreMaterials(Option<String>),
    /// Runs the jobs paused by the inspector for one frame.
    StepFrame,
    /// Selects a pixel (physical, in the camera's target) in the pixel inspector.
    SelectPixel {
        /// The camera.
        camera: Entity,
        /// The pixel.
        pos: UVec2,
    },
    /// Selects a thread of a job in the thread inspector.
    SelectThread {
        /// The job.
        job: Entity,
        /// The thread.
        gid: UVec3,
    },
    /// Clears the pixel/thread selection.
    ClearSelection,
    /// View mode of the Prism materials.
    ViewMode(DebugView),
    /// Turns the NaN/Inf detector on/off.
    NanDetector(bool),
    /// Moves the pixel inspector to the first NaN.
    SelectFirstNan,
    /// Reads (every frame) the `rows` elements of a buffer (the Buffers panel table).
    ReadBuffer {
        /// The buffer.
        buffer: AssetId<ShaderBuffer>,
        /// Elements (indices), not bytes.
        rows: Range<u64>,
    },
    /// Stops reading a buffer.
    StopReadBuffer {
        /// The buffer.
        buffer: AssetId<ShaderBuffer>,
    },
    /// Reads a texel: from the image's CPU copy when it has one that tracks the GPU (immediate),
    /// otherwise (render or storage target, `mip > 0`, no CPU data) by a one-texel GPU readback
    /// that arrives 2-3 frames later ([`TexelSource`], prism-0cz.24).
    ReadTexel {
        /// The image.
        image: AssetId<Image>,
        /// The texel.
        pos: UVec2,
        /// Mip level.
        mip: u32,
        /// Layer (array texture) or slice (3D texture).
        layer: u32,
    },
    /// Opens `file:line:col` in the editor (`$PRISM_EDITOR`, default `code -g {file}:{line}:{col}`).
    OpenInEditor {
        /// File (asset path or absolute).
        file: PathBuf,
        /// Line.
        line: u32,
        /// Column.
        col: u32,
    },
    /// Forgets the listed errors.
    ClearErrors,
    /// A command that belongs to a **gesture** (a scrub drag, a color picker drag): while the
    /// gesture is open (`is_final == false`), the edits of the same field are one undo step
    /// (session U5). The commands that record a step (`SetParam`, `SetVariant`, `SetTexture`)
    /// coalesce; any other command is applied as it is.
    Gesture {
        /// The command.
        command: Box<InspectorCommand>,
        /// `false` while the gesture goes on, `true` with its last change.
        is_final: bool,
    },
    /// Takes one step back in a scope (`Cmd+Z`; session U5). A graph goes through its editor.
    Undo(UndoScope),
    /// Takes one step forward in a scope (`Cmd+Shift+Z`).
    Redo(UndoScope),
    /// Goes to a step of a scope's history (a click in the History tab): `applied` is how many
    /// steps stay applied (0 is before the first). Takes as many undo or redo steps as it needs.
    UndoTo {
        /// The scope.
        scope: UndoScope,
        /// How many steps are applied afterwards.
        applied: usize,
    },
    /// Sets a field back to the value it has in its file (the field menu's *Reset to file
    /// value*): one undo step.
    ResetToFile {
        /// The material.
        material: UntypedAssetId,
        /// The field.
        name: String,
    },
}

/// Result of the last command that can fail (save, set, material swap).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandOutcome {
    /// It succeeded.
    pub ok: bool,
    /// Short message (the written file, the error).
    pub message: String,
}

/// Marks the jobs paused by the inspector (`StepFrame` only touches these).
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct InspectorPaused;

fn outcome(state: &mut InspectorState, r: Result<String, String>) {
    match &r {
        Ok(m) => info!("prism_inspector: {m}"),
        Err(e) => warn!("prism_inspector: {e}"),
    }
    state.last = Some(CommandOutcome {
        ok: r.is_ok(),
        message: r.unwrap_or_else(|e| e),
    });
    state.outcomes += 1;
}

/// Writes a field of a dynamic material (3D or 2D).
fn set_dynamic<A: DynamicAsset>(
    world: &mut World,
    id: UntypedAssetId,
    name: &str,
    value: &MatValue,
) -> Result<Changed, String> {
    let id = id.try_typed::<A>().map_err(|e| e.to_string())?;
    let mut assets = world.resource_mut::<Assets<A>>();
    let current = assets
        .get(id)
        .ok_or_else(|| format!("{id:?}: asset does not exist"))?;
    if current.material().get(name).as_ref() == Some(value) {
        return Ok(Changed::No);
    }
    let mut m = assets.get_mut(id).expect("exists");
    let m = m.material_mut();
    if name == "blend"
        && let MatValue::Blend(b) = value
    {
        return Ok(m.set_blend(*b));
    }
    m.set(name, value.clone()).map_err(|e| e.to_string())
}

/// Writes a field of a typed (any registered type) or dynamic material.
pub fn set_field(
    world: &mut World,
    id: UntypedAssetId,
    name: &str,
    value: &MatValue,
) -> Result<Changed, String> {
    if id.type_id() == std::any::TypeId::of::<DynamicSurfaceMaterial>() {
        return set_dynamic::<DynamicSurfaceMaterial>(world, id, name, value);
    }
    #[cfg(feature = "2d")]
    if id.type_id() == std::any::TypeId::of::<prism_asset::DynamicSurfaceMaterial2d>() {
        return set_dynamic::<prism_asset::DynamicSurfaceMaterial2d>(world, id, name, value);
    }
    if let Ok(id) = id.try_typed::<StandardMaterial>() {
        return crate::standard::set(world, id, name, value);
    }
    let set = world
        .get_resource::<SurfaceMaterialTypes>()
        .and_then(|t| t.by_id(id))
        .map(|t| t.set)
        .ok_or_else(|| format!("{id:?}: material type not registered"))?;
    set(world, id, name, value).map_err(|e| e.to_string())
}

/// The default values of every field of a dynamic material (3D or 2D).
fn dynamic_defaults<A: DynamicAsset>(
    world: &World,
    id: UntypedAssetId,
) -> Result<HashMap<String, MatValue>, String> {
    let m = world
        .resource::<Assets<A>>()
        .get(id.try_typed::<A>().map_err(|e| e.to_string())?)
        .ok_or("asset does not exist")?
        .material();
    let fresh = DynamicSurfaceMaterial::new((**m.def()).clone()).map_err(|e| e.to_string())?;
    let mut out: HashMap<String, MatValue> = fresh
        .read()
        .into_iter()
        .map(|(name, _, value)| (name, value))
        .collect();
    out.insert("blend".to_string(), MatValue::Blend(fresh.blend()));
    Ok(out)
}

/// The inherited (parent) or default value of a field.
fn inherited_value(world: &World, id: UntypedAssetId, name: &str) -> Result<MatValue, String> {
    reset_values(world, id)?
        .remove(name)
        .ok_or_else(|| format!("unknown field `{name}`"))
}

/// The value every field of a material goes back to on a reset: the inherited (parent) value when
/// the file has a parent, else the type's `Default` (a dynamic material's default, a
/// `StandardMaterial::default()`). The Details panel shows a field as modified when it differs from
/// this (prism-az1.6).
pub(crate) fn reset_values(
    world: &World,
    id: UntypedAssetId,
) -> Result<HashMap<String, MatValue>, String> {
    let server = world.resource::<AssetServer>().clone();
    if id.type_id() == std::any::TypeId::of::<DynamicSurfaceMaterial>() {
        return dynamic_defaults::<DynamicSurfaceMaterial>(world, id);
    }
    #[cfg(feature = "2d")]
    if id.type_id() == std::any::TypeId::of::<prism_asset::DynamicSurfaceMaterial2d>() {
        return dynamic_defaults::<prism_asset::DynamicSurfaceMaterial2d>(world, id);
    }
    if id.type_id() == std::any::TypeId::of::<StandardMaterial>() {
        return Ok(crate::standard::read(&StandardMaterial::default())
            .into_iter()
            .map(|(n, v)| (n.to_string(), v))
            .collect());
    }
    let entry = world
        .get_resource::<SurfaceMaterialRegistry>()
        .and_then(|r| r.by_id(id).cloned())
        .ok_or("the type has no `.mat.ron` (add_surface_material_asset): no default value")?;
    let values = match server.get_path(id).map(|p| p.into_owned()) {
        Some(path) => {
            let store = world
                .get_resource::<prism_asset::MatSaveStore>()
                .map(|s| s.0.clone())
                .unwrap_or_else(|| {
                    std::sync::Arc::new(prism_asset::save::FileStore::default_assets())
                });
            let text = store.read(&path)?;
            let chain = prism_asset::chain::read_chain_with(path, text, |p| store.read(p))
                .map_err(|e: MatError| e.to_string())?;
            if chain.len() > 1 {
                (entry.effective)(&server, &chain[1..]).map_err(|e| e.to_string())?
            } else {
                (entry.defaults)()
            }
        }
        None => (entry.defaults)(),
    };
    Ok(values
        .into_iter()
        .map(|(n, v)| (n.to_string(), v))
        .collect())
}

/// Whether [`InspectorCommand::OpenInEditor`] launches the external editor. Absent means
/// enabled. Test rigs insert it disabled; `PRISM_EDITOR=none` also disables it.
#[derive(Resource, Debug, Clone, Copy)]
pub struct ExternalEditor {
    /// `false`: the command reports the path and launches nothing.
    pub enabled: bool,
}

/// The external editor's command line for `file` at `line:col`: `PRISM_EDITOR` with `{file}`,
/// `{line}` and `{col}` replaced, or `code -g {file}:{line}:{col}`.
pub fn editor_command(file: &std::path::Path, line: u32, col: u32) -> Vec<String> {
    let template =
        std::env::var("PRISM_EDITOR").unwrap_or_else(|_| "code -g {file}:{line}:{col}".into());
    template
        .split_whitespace()
        .map(|p| {
            p.replace("{file}", &file.display().to_string())
                .replace("{line}", &line.to_string())
                .replace("{col}", &col.to_string())
        })
        .collect()
}

/// Disk path of an asset path (relative to the `assets/` folder).
fn disk_path(file: &std::path::Path) -> PathBuf {
    if file.is_absolute() {
        return file.to_path_buf();
    }
    bevy::asset::io::file::FileAssetReader::get_base_path()
        .join("assets")
        .join(file)
}

/// Applies the pending commands (exclusive `Update` system).
pub(crate) fn apply_commands(world: &mut World) {
    let mut state = world
        .remove_resource::<InspectorState>()
        .unwrap_or_default();
    // The previous frame's `StepFrame`: pause again.
    for e in std::mem::take(&mut state.stepping) {
        if let Ok(mut ent) = world.get_entity_mut(e) {
            ent.insert(Paused);
        }
    }
    let cmds: Vec<InspectorCommand> = world
        .resource_mut::<Messages<InspectorCommand>>()
        .drain()
        .collect();
    for c in cmds {
        apply(world, &mut state, c);
    }
    world.insert_resource(state);
}

/// `Last`: a material with unsaved edits whose `.mat.ron` was reloaded
/// ([`prism_asset::MaterialReloaded`]) stops being "unsaved" when the in-memory value matches
/// the file again (the same comparison as save: [`prism_asset::unsaved_fields`] empty).
pub(crate) fn clear_unsaved_on_reload(
    world: &mut World,
    mut cursor: Local<MessageCursor<prism_asset::MaterialReloaded>>,
) {
    let Some(messages) = world.get_resource::<Messages<prism_asset::MaterialReloaded>>() else {
        return;
    };
    let reloaded: Vec<UntypedAssetId> = cursor.read(messages).map(|m| m.0).collect();
    if reloaded.is_empty() {
        return;
    }
    // A reload from outside forgets what could be redone (§3.7).
    if let Some(mut stack) = world.get_resource_mut::<UndoStack>() {
        for id in &reloaded {
            stack.clear_redo(&UndoScope::Material(*id));
        }
    }
    let candidates: Vec<UntypedAssetId> = {
        let state = world.resource::<InspectorState>();
        reloaded
            .into_iter()
            .filter(|id| state.unsaved.contains(id))
            .collect()
    };
    for id in candidates {
        if prism_asset::unsaved_fields(world, id).is_ok_and(|f| f.is_empty()) {
            let mut state = world.resource_mut::<InspectorState>();
            state.unsaved.remove(&id);
            state.baseline.remove(&id);
        }
    }
}

/// [`InspectorCommand::ReadTexel`]: the CPU copy when it is valid, otherwise a GPU readback.
fn read_texel(
    world: &mut World,
    state: &mut InspectorState,
    image: AssetId<Image>,
    pos: UVec2,
    mip: u32,
    layer: u32,
) {
    let mut v = TexelValue {
        image,
        pos,
        mip,
        layer,
        value: None,
        source: TexelSource::Cpu,
        channels: 4,
        integer: false,
    };
    let Some(img) = world.resource::<Assets<Image>>().get(image) else {
        v.source = TexelSource::Unavailable("the image does not exist".into());
        state.texel = Some(v);
        return;
    };
    let format = img.texture_descriptor.format;
    v.channels = crate::texel::channels_of(format);
    v.integer = crate::texel::is_integer(format);
    // The CPU copy tracks the GPU only for a plain image (not a render/storage target), at mip 0.
    let cpu = (mip == 0 && !crate::refresh::gpu_written(img))
        .then(|| {
            if layer == 0 {
                img.get_color_at(pos.x, pos.y).ok()
            } else {
                img.get_color_at_3d(pos.x, pos.y, layer).ok()
            }
        })
        .flatten();
    if let Some(c) = cpu {
        v.value = Some(c.to_linear());
        state.texel = Some(v);
        return;
    }
    // The GPU: one request in flight, the newest wins.
    match world.get_resource::<crate::texel::TexelProbe>() {
        Some(probe) => {
            state.texel_serial += 1;
            probe.request(crate::texel::TexelRequest {
                image,
                pos,
                mip,
                layer,
                serial: state.texel_serial,
            });
            v.source = TexelSource::Pending;
        }
        None => v.source = TexelSource::Unavailable("no render world".into()),
    }
    state.texel = Some(v);
}

/// The current value of every field of a material (typed, dynamic or `StandardMaterial`).
pub(crate) fn read_values(world: &World, id: UntypedAssetId) -> HashMap<String, MatValue> {
    if let Some(t) = world
        .get_resource::<SurfaceMaterialTypes>()
        .and_then(|t| t.by_id(id))
        && let Some(values) = (t.snapshot)(world, id)
    {
        return values
            .into_iter()
            .map(|(n, v)| (n.to_string(), v))
            .collect();
    }
    if let Ok(sid) = id.try_typed::<StandardMaterial>() {
        return world
            .get_resource::<Assets<StandardMaterial>>()
            .and_then(|a| a.get(sid))
            .map(|m| {
                crate::standard::read(m)
                    .into_iter()
                    .map(|(n, v)| (n.to_string(), v))
                    .collect()
            })
            .unwrap_or_default();
    }
    fn dynamic<A: DynamicAsset>(world: &World, id: UntypedAssetId) -> HashMap<String, MatValue> {
        let Some(m) = id
            .try_typed::<A>()
            .ok()
            .and_then(|id| world.get_resource::<Assets<A>>()?.get(id))
        else {
            return HashMap::new();
        };
        m.material()
            .read()
            .into_iter()
            .map(|(n, _, v)| (n, v))
            .collect()
    }
    if id.type_id() == std::any::TypeId::of::<DynamicSurfaceMaterial>() {
        return dynamic::<DynamicSurfaceMaterial>(world, id);
    }
    #[cfg(feature = "2d")]
    if id.type_id() == std::any::TypeId::of::<prism_asset::DynamicSurfaceMaterial2d>() {
        return dynamic::<prism_asset::DynamicSurfaceMaterial2d>(world, id);
    }
    HashMap::new()
}

/// The name a material goes by in an undo label: its file's stem (`rock` for
/// `materials/rock.mat.ron`), else the type's name.
pub(crate) fn material_label(world: &World, id: UntypedAssetId) -> String {
    if let Some(path) = world
        .get_resource::<AssetServer>()
        .and_then(|s| s.get_path(id))
    {
        let file = path
            .path()
            .file_name()
            .map(|f| f.to_string_lossy().into_owned())
            .unwrap_or_default();
        let stem = file.split('.').next().unwrap_or(&file);
        if !stem.is_empty() {
            return stem.to_string();
        }
    }
    if let Some(t) = world
        .get_resource::<SurfaceMaterialTypes>()
        .and_then(|t| t.by_id(id))
    {
        return t.name.to_string();
    }
    if id.type_id() == std::any::TypeId::of::<StandardMaterial>() {
        return "StandardMaterial".into();
    }
    "material".into()
}

/// What an edit of a field is called in the History tab.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EditKind {
    Set,
    ResetFile,
}

/// Marks a material unsaved or not: it is unsaved when some field differs from the value it has
/// in its file (the baseline taken before the first edit, and again at a save). Undoing back to
/// the file's values clears the mark, and so the `*` in the panel.
pub(crate) fn sync_unsaved(world: &mut World, id: UntypedAssetId) {
    let now = read_values(world, id);
    let mut state = world.resource_mut::<InspectorState>();
    let same = state
        .baseline
        .get(&id)
        .is_some_and(|b| b.iter().all(|(n, v)| now.get(n).is_none_or(|x| x == v)));
    if same {
        state.unsaved.remove(&id);
    } else {
        state.unsaved.insert(id);
    }
}

/// Writes one field and records the undo step (`Set rock.moss_amount`, `Reset grass.tip`).
fn edit_field(
    world: &mut World,
    state: &mut InspectorState,
    gesture: Option<bool>,
    id: UntypedAssetId,
    name: &str,
    value: MatValue,
    kind: EditKind,
) {
    let scope = UndoScope::Material(id);
    let key = format!("{id:?}/{name}");
    let continuing = gesture.is_some()
        && world
            .get_resource::<UndoStack>()
            .is_some_and(|s| s.gesture_open(&scope, &key));
    let old = if continuing {
        None
    } else {
        read_values(world, id).remove(name)
    };
    // What the file holds, before the first edit.
    if let std::collections::hash_map::Entry::Vacant(v) = state.baseline.entry(id) {
        v.insert(read_values(world, id));
    }
    match set_field(world, id, name, &value) {
        Ok(Changed::Yes) => {
            state.unsaved.insert(id);
            let Some(mut stack) = world.remove_resource::<UndoStack>() else {
                return;
            };
            if old.is_some() || continuing {
                let verb = match kind {
                    EditKind::ResetFile => "Reset {} to file value",
                    EditKind::Set => {
                        let is_default = state
                            .resets
                            .get(&id)
                            .and_then(|r| r.get(name))
                            .is_some_and(|d| *d == value);
                        if is_default { "Reset {}" } else { "Set {}" }
                    }
                };
                let label = verb.replace("{}", &format!("{}.{name}", material_label(world, id)));
                let (n1, n2) = (name.to_string(), name.to_string());
                let (new, prev) = (value.clone(), old.unwrap_or_else(|| value.clone()));
                let undo: UndoOp = Arc::new(move |w| {
                    let _ = set_field(w, id, &n1, &prev);
                    sync_unsaved(w, id);
                });
                let redo: UndoOp = Arc::new(move |w| {
                    let _ = set_field(w, id, &n2, &new);
                    sync_unsaved(w, id);
                });
                stack.record_gesture(
                    scope,
                    gesture.map(|_| key),
                    label,
                    undo,
                    redo,
                    gesture.unwrap_or(true),
                );
            }
            world.insert_resource(stack);
        }
        Ok(Changed::No) => {
            if gesture == Some(true)
                && let Some(mut s) = world.get_resource_mut::<UndoStack>()
            {
                s.end_gesture(&scope);
            }
        }
        Err(e) => outcome(state, Err(format!("`{name}`: {e}"))),
    }
}

/// Runs undo steps with the inspector's state back in the world (the steps keep it consistent).
fn run_undo(
    world: &mut World,
    state: &mut InspectorState,
    scope: &UndoScope,
    target: Option<usize>,
    forward: bool,
) {
    if let UndoScope::Host(id) = scope {
        // A host's document: its stack is the host's own.
        let Some(history) = world
            .get_resource::<crate::HostHistories>()
            .and_then(|h| h.get(id))
        else {
            warn!("prism_inspector: no host history {id:?} is registered");
            return;
        };
        match (target, forward) {
            (Some(applied), _) => history.jump_to(world, applied),
            (None, false) => history.undo(world),
            (None, true) => history.redo(world),
        }
        return;
    }
    if let UndoScope::Graph(path) = scope {
        // The graph keeps its own history: the editor's `Undo` and `Redo` steps.
        let (want, current) = {
            let v = crate::undo::history_view(world, scope);
            (
                target.unwrap_or(if forward {
                    v.applied + 1
                } else {
                    v.applied.saturating_sub(1)
                }),
                v.applied,
            )
        };
        if want == current {
            return;
        }
        if world
            .get_resource::<crate::GraphEditor>()
            .and_then(|e| e.current_path())
            != Some(path.as_str())
        {
            world.write_message(NodesPanelCommand::Show { path: path.clone() });
        }
        // One command whatever the distance: one compile, one revision (prism-az1.71).
        world.write_message(if target.is_none() && want < current {
            NodesPanelCommand::Undo
        } else if target.is_none() {
            NodesPanelCommand::Redo
        } else {
            NodesPanelCommand::UndoTo { applied: want }
        });
        return;
    }
    world.insert_resource(std::mem::take(state));
    loop {
        let Some(mut stack) = world.remove_resource::<UndoStack>() else {
            break;
        };
        let view = stack.view(scope);
        let go_back = match target {
            Some(t) => view.applied > t,
            None => !forward,
        };
        let done = match target {
            Some(t) => view.applied == t,
            None => false,
        };
        let step = if done {
            None
        } else if go_back {
            stack.step_back(scope)
        } else {
            stack.step_forward(scope)
        };
        world.insert_resource(stack);
        let Some((label, op)) = step else { break };
        op(world);
        info!(
            "prism_inspector: {} {label}",
            if go_back { "undo" } else { "redo" }
        );
        if target.is_none() {
            break;
        }
    }
    if let Some(s) = world.remove_resource::<InspectorState>() {
        *state = s;
    }
}

fn apply(world: &mut World, state: &mut InspectorState, c: InspectorCommand) {
    match c {
        InspectorCommand::SetParam {
            material,
            name,
            value,
        }
        | InspectorCommand::SetVariant {
            material,
            name,
            value,
        } => edit_field(world, state, None, material, &name, value, EditKind::Set),
        InspectorCommand::SetTexture {
            material,
            name,
            image,
        } => edit_field(
            world,
            state,
            None,
            material,
            &name,
            MatValue::Texture(image),
            EditKind::Set,
        ),
        InspectorCommand::ResetParam { material, name } => {
            match inherited_value(world, material, &name) {
                Ok(v) => edit_field(world, state, None, material, &name, v, EditKind::Set),
                Err(e) => outcome(state, Err(format!("`{name}`: {e}"))),
            }
        }
        InspectorCommand::ResetToFile { material, name } => {
            match state.baseline.get(&material).and_then(|b| b.get(&name)) {
                Some(v) => {
                    let v = v.clone();
                    edit_field(world, state, None, material, &name, v, EditKind::ResetFile);
                }
                None => {
                    // Not edited since the file was read: the value is the file's.
                }
            }
        }
        InspectorCommand::Gesture { command, is_final } => match *command {
            InspectorCommand::SetParam {
                material,
                name,
                value,
            }
            | InspectorCommand::SetVariant {
                material,
                name,
                value,
            } => edit_field(
                world,
                state,
                Some(is_final),
                material,
                &name,
                value,
                EditKind::Set,
            ),
            InspectorCommand::SetTexture {
                material,
                name,
                image,
            } => edit_field(
                world,
                state,
                Some(is_final),
                material,
                &name,
                MatValue::Texture(image),
                EditKind::Set,
            ),
            other => apply(world, state, other),
        },
        InspectorCommand::Undo(scope) => run_undo(world, state, &scope, None, false),
        InspectorCommand::Redo(scope) => run_undo(world, state, &scope, None, true),
        InspectorCommand::UndoTo { scope, applied } => {
            run_undo(world, state, &scope, Some(applied), false);
        }
        InspectorCommand::Save { material } => {
            let r = prism_asset::save_material(world, material);
            if let Ok(rep) = &r {
                state.unsaved.remove(&material);
                state.sources.remove(&rep.path);
                state.resets.remove(&material);
                // The file now holds what is in memory.
                let now = read_values(world, material);
                state.baseline.insert(material, now);
            }
            outcome(
                state,
                r.map(|rep| {
                    format!(
                        "saved {} ({} field(s): {})",
                        rep.path,
                        rep.written.len(),
                        rep.written.join(", ")
                    )
                })
                .map_err(|e| e.to_string()),
            );
        }
        InspectorCommand::SaveAs { material, path } => {
            let r = prism_asset::save_material_as(world, material, path.clone());
            if r.is_ok() {
                state.unsaved.remove(&material);
                state.resets.remove(&material);
                let now = read_values(world, material);
                state.baseline.insert(material, now);
            }
            outcome(
                state,
                r.map(|rep| format!("saved as {}", rep.path))
                    .map_err(|e| e.to_string()),
            );
        }
        InspectorCommand::AssignMaterial { entity, material } => {
            let r = prism_asset::registry::swap_mesh_material(world, entity, material)
                .map(|()| format!("material of entity {entity} swapped"))
                .map_err(|e| e.to_string());
            outcome(state, r);
        }
        InspectorCommand::PreviewMaterial(m) => crate::preview::set_preview(world, m),
        InspectorCommand::PreviewScene(s) => crate::preview::set_scene(world, s),
        InspectorCommand::PreviewLight(l) => crate::preview::set_light(world, l),
        InspectorCommand::PreviewOrbit { yaw, pitch } => {
            crate::preview::set_orbit(world, yaw, pitch);
        }
        InspectorCommand::PreviewBackground(b) => crate::preview::set_background(world, b),
        InspectorCommand::PreviewDolly(d) => crate::preview::set_dolly(world, d),
        InspectorCommand::PreviewOnDemand(on) => crate::preview::set_on_demand(world, on),
        InspectorCommand::PreviewWake => crate::preview::wake(world),
        InspectorCommand::PauseJob(e) => {
            if let Ok(mut ent) = world.get_entity_mut(e) {
                ent.insert((Paused, InspectorPaused));
            }
        }
        InspectorCommand::ResumeJob(e) => {
            if let Ok(mut ent) = world.get_entity_mut(e) {
                let was_quarantined = ent.contains::<Quarantined>();
                ent.remove::<(Paused, InspectorPaused, Quarantined)>();
                if was_quarantined {
                    ent.insert(JobStatus::Pending);
                }
            }
        }
        InspectorCommand::RestoreMaterials(name) => {
            world.write_message(prism_material::RestoreQuarantined(name));
        }
        InspectorCommand::StepFrame => {
            let mut q = world.query_filtered::<Entity, (With<InspectorPaused>, With<Paused>)>();
            let jobs: Vec<Entity> = q.iter(world).collect();
            for e in &jobs {
                world.entity_mut(*e).remove::<Paused>();
            }
            state.stepping = jobs;
        }
        InspectorCommand::SelectPixel { camera, pos } => {
            world.write_message(DebugCommand::SelectPixel { camera, pos });
        }
        InspectorCommand::SelectThread { job, gid } => {
            world.write_message(DebugCommand::SelectThread { job, gid });
        }
        InspectorCommand::ClearSelection => {
            world.write_message(DebugCommand::ClearSelection);
        }
        InspectorCommand::ViewMode(v) => {
            world.write_message(DebugCommand::ViewMode(v));
        }
        InspectorCommand::NanDetector(on) => {
            world.write_message(DebugCommand::NanDetector(on));
        }
        InspectorCommand::SelectFirstNan => {
            world.write_message(DebugCommand::SelectFirstNan);
        }
        InspectorCommand::ReadBuffer { buffer, rows } => {
            let stride = buffer_element(buffer).map_or(4, |e| e.size.max(1));
            // A UUID asset (the debug buffer, for example) has no strong handle in
            // `Assets`, but the UUID handle is valid while the asset exists.
            let handle = match buffer {
                AssetId::Uuid { uuid }
                    if world.resource::<Assets<ShaderBuffer>>().contains(buffer) =>
                {
                    Some(Handle::Uuid(uuid, std::marker::PhantomData))
                }
                _ => world
                    .resource_mut::<Assets<ShaderBuffer>>()
                    .get_strong_handle(buffer),
            };
            let Some(handle) = handle else {
                outcome(state, Err(format!("buffer {buffer:?} does not exist")));
                return;
            };
            let bytes = rows.start * stride..rows.end * stride;
            match state.reads.get_mut(&buffer) {
                Some((r, mirror)) => {
                    if *r != rows {
                        *r = rows;
                        world
                            .entity_mut(*mirror)
                            .insert(GpuBytesMirror::new(handle, bytes));
                    }
                }
                None => {
                    let mirror = world
                        .spawn((
                            GpuBytesMirror::new(handle, bytes),
                            Name::new("prism_inspector: buffer read"),
                        ))
                        .id();
                    state.reads.insert(buffer, (rows, mirror));
                }
            }
        }
        InspectorCommand::StopReadBuffer { buffer } => {
            if let Some((_, mirror)) = state.reads.remove(&buffer)
                && let Ok(e) = world.get_entity_mut(mirror)
            {
                e.despawn();
            }
        }
        InspectorCommand::ReadTexel {
            image,
            pos,
            mip,
            layer,
        } => read_texel(world, state, image, pos, mip, layer),
        InspectorCommand::OpenInEditor { file, line, col } => {
            let path = disk_path(&file);
            let cmd = editor_command(&path, line, col);
            let enabled = world
                .get_resource::<ExternalEditor>()
                .is_none_or(|e| e.enabled);
            if !enabled || cmd.first().is_some_and(|b| b == "none") {
                outcome(state, Ok(format!("editor disabled: {}", path.display())));
                return;
            }
            let r = cmd
                .split_first()
                .ok_or_else(|| "PRISM_EDITOR is empty".to_string())
                .and_then(|(bin, args)| {
                    std::process::Command::new(bin)
                        .args(args)
                        .spawn()
                        .map(|_| format!("opened: {}", cmd.join(" ")))
                        .map_err(|e| format!("{}: {e}", cmd.join(" ")))
                });
            outcome(state, r);
        }
        InspectorCommand::ClearErrors => {
            world.resource_mut::<ErrorLog>().clear();
        }
    }
}
