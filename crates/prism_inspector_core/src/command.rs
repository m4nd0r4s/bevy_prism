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
use crate::{ErrorLog, InspectorState};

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

/// The editor command for `file:line:col` (`$PRISM_EDITOR` with `{file}`, `{line}`, `{col}`;
/// default `code -g {file}:{line}:{col}`).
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
    let candidates: Vec<UntypedAssetId> = {
        let state = world.resource::<InspectorState>();
        reloaded
            .into_iter()
            .filter(|id| state.unsaved.contains(id))
            .collect()
    };
    for id in candidates {
        if prism_asset::unsaved_fields(world, id).is_ok_and(|f| f.is_empty()) {
            world.resource_mut::<InspectorState>().unsaved.remove(&id);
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
        } => match set_field(world, material, &name, &value) {
            Ok(Changed::Yes) => {
                state.unsaved.insert(material);
            }
            Ok(Changed::No) => {}
            Err(e) => outcome(state, Err(format!("`{name}`: {e}"))),
        },
        InspectorCommand::SetTexture {
            material,
            name,
            image,
        } => match set_field(world, material, &name, &MatValue::Texture(image)) {
            Ok(Changed::Yes) => {
                state.unsaved.insert(material);
            }
            Ok(Changed::No) => {}
            Err(e) => outcome(state, Err(format!("`{name}`: {e}"))),
        },
        InspectorCommand::ResetParam { material, name } => {
            let r = inherited_value(world, material, &name)
                .and_then(|v| set_field(world, material, &name, &v));
            match r {
                Ok(Changed::Yes) => {
                    state.unsaved.insert(material);
                }
                Ok(Changed::No) => {}
                Err(e) => outcome(state, Err(format!("`{name}`: {e}"))),
            }
        }
        InspectorCommand::Save { material } => {
            let r = prism_asset::save_material(world, material);
            if let Ok(rep) = &r {
                state.unsaved.remove(&material);
                state.sources.remove(&rep.path);
                state.resets.remove(&material);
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
