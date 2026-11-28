//! [`InspectorCommand`]: o caminho único da UI e dos testes para mudar o app
//! (`docs/phase-4-design.md` §5.1). Aplicado no `Update` (antes do `PostUpdate`, onde o Bevy
//! decide a especialização: trocar o material de uma entidade ali derruba o app, prism-sjr.24).

use std::ops::Range;
use std::path::PathBuf;

use bevy::asset::{UntypedAssetId, UntypedHandle};
use bevy::ecs::message::MessageCursor;
use bevy::prelude::*;
use prism_asset::{DynamicSurfaceMaterial, MatError, SurfaceMaterialRegistry};
use prism_bevy_compat::render::ShaderBuffer;
use prism_compute::{JobStatus, Paused, Quarantined};
use prism_debug::{DebugCommand, DebugView};
use prism_gpu::{GpuBytesMirror, buffer_element};
use prism_material::SurfaceMaterialTypes;
use prism_material::fields::{Changed, MatValue};

use crate::model::TexelValue;
use crate::{ErrorLog, InspectorState};

/// Um pedido ao app (ver o [módulo](self)).
#[derive(Message, Clone, Debug)]
pub enum InspectorCommand {
    /// Muda um param (por nome) de um material tipado ou dinâmico.
    SetParam {
        /// O material.
        material: UntypedAssetId,
        /// O campo.
        name: String,
        /// O valor.
        value: MatValue,
    },
    /// Muda uma variante (`bool`/enum) ou o `blend`.
    SetVariant {
        /// O material.
        material: UntypedAssetId,
        /// O campo.
        name: String,
        /// O valor.
        value: MatValue,
    },
    /// Troca uma textura (`None` tira a textura de um campo opcional).
    SetTexture {
        /// O material.
        material: UntypedAssetId,
        /// O campo.
        name: String,
        /// A imagem.
        image: Option<Handle<Image>>,
    },
    /// Volta o campo ao valor herdado (pai) ou ao `Default` do tipo.
    ResetParam {
        /// O material.
        material: UntypedAssetId,
        /// O campo.
        name: String,
    },
    /// Grava o material no `.mat.ron` de onde veio (save-back, §2.5).
    Save {
        /// O material.
        material: UntypedAssetId,
    },
    /// Grava o material num `.mat.ron` novo (decisão P2: o "Save" de um material de código).
    SaveAs {
        /// O material.
        material: UntypedAssetId,
        /// Caminho de asset do arquivo novo.
        path: String,
    },
    /// Troca o material de uma entidade (no `Update`, prism-sjr.24): tira os
    /// `MeshMaterial3d` conhecidos e põe o do `material`.
    AssignMaterial {
        /// A entidade.
        entity: Entity,
        /// O material novo (`StandardMaterial`, um surface material com `.mat.ron` ou dinâmico).
        material: UntypedHandle,
    },
    /// Pausa um job (`Paused`).
    PauseJob(Entity),
    /// Despausa um job (também tira a quarentena).
    ResumeJob(Entity),
    /// Devolve os materiais em quarentena (`Some(nome)`: só os desse material; Fase 5 §5.6).
    RestoreMaterials(Option<String>),
    /// Roda por um frame os jobs pausados pelo inspector.
    StepFrame,
    /// Seleciona um pixel (físico, no alvo da câmera) no inspetor de pixel.
    SelectPixel {
        /// A câmera.
        camera: Entity,
        /// O pixel.
        pos: UVec2,
    },
    /// Seleciona uma thread de um job no inspetor de thread.
    SelectThread {
        /// O job.
        job: Entity,
        /// A thread.
        gid: UVec3,
    },
    /// Limpa a seleção de pixel/thread.
    ClearSelection,
    /// Modo de visualização dos materiais Prism.
    ViewMode(DebugView),
    /// Liga/desliga o detector de NaN/Inf.
    NanDetector(bool),
    /// Leva o inspetor de pixel ao primeiro NaN.
    SelectFirstNan,
    /// Lê (todo frame) os elementos `rows` de um buffer (a tabela do painel Buffers).
    ReadBuffer {
        /// O buffer.
        buffer: AssetId<ShaderBuffer>,
        /// Elementos (índices), não bytes.
        rows: Range<u64>,
    },
    /// Para de ler um buffer.
    StopReadBuffer {
        /// O buffer.
        buffer: AssetId<ShaderBuffer>,
    },
    /// Lê um texel (da cópia na CPU da imagem).
    ReadTexel {
        /// A imagem.
        image: AssetId<Image>,
        /// O texel.
        pos: UVec2,
        /// Mip (só 0 na cópia da CPU).
        mip: u32,
        /// Camada/fatia.
        layer: u32,
    },
    /// Abre `file:line:col` no editor (`$PRISM_EDITOR`, padrão `code -g {file}:{line}:{col}`).
    OpenInEditor {
        /// Arquivo (caminho de asset ou absoluto).
        file: PathBuf,
        /// Linha.
        line: u32,
        /// Coluna.
        col: u32,
    },
    /// Esquece os erros listados.
    ClearErrors,
}

/// Resultado do último comando que pode falhar (save, set, troca de material).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandOutcome {
    /// Deu certo.
    pub ok: bool,
    /// Mensagem curta (o arquivo gravado, o erro).
    pub message: String,
}

/// Marca os jobs pausados pelo inspector (o `StepFrame` só mexe nestes).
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

/// Escreve um campo de um material tipado (qualquer tipo registrado) ou dinâmico.
pub fn set_field(
    world: &mut World,
    id: UntypedAssetId,
    name: &str,
    value: &MatValue,
) -> Result<Changed, String> {
    if id.type_id() == std::any::TypeId::of::<DynamicSurfaceMaterial>() {
        let id = id
            .try_typed::<DynamicSurfaceMaterial>()
            .map_err(|e| e.to_string())?;
        let mut assets = world.resource_mut::<Assets<DynamicSurfaceMaterial>>();
        let current = assets
            .get(id)
            .ok_or_else(|| format!("{id:?}: asset não existe"))?;
        if current.get(name).as_ref() == Some(value) {
            return Ok(Changed::No);
        }
        let mut m = assets.get_mut(id).expect("existe");
        if name == "blend"
            && let MatValue::Blend(b) = value
        {
            return Ok(m.set_blend(*b));
        }
        return m.set(name, value.clone()).map_err(|e| e.to_string());
    }
    if let Ok(id) = id.try_typed::<StandardMaterial>() {
        return crate::standard::set(world, id, name, value);
    }
    let set = world
        .get_resource::<SurfaceMaterialTypes>()
        .and_then(|t| t.by_id(id))
        .map(|t| t.set)
        .ok_or_else(|| format!("{id:?}: tipo de material não registrado"))?;
    set(world, id, name, value).map_err(|e| e.to_string())
}

/// O valor herdado (pai) ou padrão de um campo.
fn inherited_value(world: &World, id: UntypedAssetId, name: &str) -> Result<MatValue, String> {
    let server = world.resource::<AssetServer>().clone();
    if id.type_id() == std::any::TypeId::of::<DynamicSurfaceMaterial>() {
        let m = world
            .resource::<Assets<DynamicSurfaceMaterial>>()
            .get(
                id.try_typed::<DynamicSurfaceMaterial>()
                    .map_err(|e| e.to_string())?,
            )
            .ok_or("asset não existe")?;
        let fresh = DynamicSurfaceMaterial::new((**m.def()).clone()).map_err(|e| e.to_string())?;
        return fresh
            .get(name)
            .or_else(|| (name == "blend").then(|| MatValue::Blend(fresh.blend())))
            .ok_or_else(|| format!("campo `{name}` desconhecido"));
    }
    let entry = world
        .get_resource::<SurfaceMaterialRegistry>()
        .and_then(|r| r.by_id(id).cloned())
        .ok_or("o tipo não tem `.mat.ron` (add_surface_material_asset): sem valor padrão")?;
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
    values
        .into_iter()
        .find(|(n, _)| *n == name)
        .map(|(_, v)| v)
        .ok_or_else(|| format!("campo `{name}` desconhecido"))
}

/// O comando de editor para `file:line:col` (`$PRISM_EDITOR` com `{file}`, `{line}`, `{col}`;
/// padrão `code -g {file}:{line}:{col}`).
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

/// Caminho no disco de um caminho de asset (relativo à pasta `assets/`).
fn disk_path(file: &std::path::Path) -> PathBuf {
    if file.is_absolute() {
        return file.to_path_buf();
    }
    bevy::asset::io::file::FileAssetReader::get_base_path()
        .join("assets")
        .join(file)
}

/// Aplica os comandos pendentes (sistema exclusivo do `Update`).
pub(crate) fn apply_commands(world: &mut World) {
    let mut state = world
        .remove_resource::<InspectorState>()
        .unwrap_or_default();
    // O `StepFrame` do frame anterior: volta a pausar.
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

/// `Last`: um material com edições não salvas cujo `.mat.ron` foi recarregado
/// ([`prism_asset::MaterialReloaded`]) deixa de ser "não salvo" quando o valor em memória volta a
/// ser o do arquivo (a mesma comparação do save: [`prism_asset::unsaved_fields`] vazio).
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
            }
            outcome(
                state,
                r.map(|rep| {
                    format!(
                        "salvo {} ({} campo(s): {})",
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
            }
            outcome(
                state,
                r.map(|rep| format!("salvo como {}", rep.path))
                    .map_err(|e| e.to_string()),
            );
        }
        InspectorCommand::AssignMaterial { entity, material } => {
            let r = prism_asset::registry::swap_mesh_material(world, entity, material)
                .map(|()| format!("material da entidade {entity} trocado"))
                .map_err(|e| e.to_string());
            outcome(state, r);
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
            // Um asset de UUID (o buffer de debug, por exemplo) não tem handle forte no
            // `Assets`, mas o handle de UUID vale enquanto o asset existir.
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
                outcome(state, Err(format!("buffer {buffer:?} não existe")));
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
                            Name::new("prism_inspector: leitura de buffer"),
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
        } => {
            let value = world
                .resource::<Assets<Image>>()
                .get(image)
                .filter(|_| mip == 0)
                // Alvo de render/storage: a cópia na CPU não acompanha a GPU ("só GPU").
                .filter(|img| !crate::refresh::gpu_written(img))
                .and_then(|img| {
                    if layer == 0 {
                        img.get_color_at(pos.x, pos.y).ok()
                    } else {
                        img.get_color_at_3d(pos.x, pos.y, layer).ok()
                    }
                })
                .map(|c| c.to_linear());
            state.texel = Some(TexelValue {
                image,
                pos,
                mip,
                layer,
                value,
            });
        }
        InspectorCommand::OpenInEditor { file, line, col } => {
            let path = disk_path(&file);
            let cmd = editor_command(&path, line, col);
            let r = cmd
                .split_first()
                .ok_or_else(|| "PRISM_EDITOR vazio".to_string())
                .and_then(|(bin, args)| {
                    std::process::Command::new(bin)
                        .args(args)
                        .spawn()
                        .map(|_| format!("aberto: {}", cmd.join(" ")))
                        .map_err(|e| format!("{}: {e}", cmd.join(" ")))
                });
            outcome(state, r);
        }
        InspectorCommand::ClearErrors => {
            world.resource_mut::<ErrorLog>().clear();
        }
    }
}
