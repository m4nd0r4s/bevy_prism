//! Contador de pipelines e estados do `PipelineCache` (`docs/phase-4-design.md` §6.2, B3).
//!
//! [`snapshot`] lê `PipelineCache::pipelines()` do render world e devolve `(label, estado)` de
//! cada pipeline; os testes de hot reload e de herança afirmam `+N`/`+0` por prefixo de label
//! (`prism_material_rock_`) e "mesmo id, estado `Ok`".

use bevy::asset::Handle;
use bevy::material::descriptor::PipelineDescriptor;
use bevy::prelude::World;
use bevy::render::render_resource::{CachedPipelineState, PipelineCache};
use bevy::shader::{Shader, ShaderDefVal};

/// Estado resumido de um pipeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PipelineState {
    /// Na fila ou compilando.
    Pending,
    /// Pronto.
    Ok,
    /// Erro (a mensagem do Bevy/wgpu).
    Err(String),
}

/// Um pipeline do cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineEntry {
    /// Índice no `PipelineCache` (o `CachedRenderPipelineId`/`CachedComputePipelineId`).
    pub id: usize,
    /// Label do descritor (vazio sem label).
    pub label: String,
    /// Estado.
    pub state: PipelineState,
}

/// Todos os pipelines do cache num instante.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PipelineSnapshot {
    /// Na ordem do cache (ids crescentes).
    pub entries: Vec<PipelineEntry>,
}

impl PipelineSnapshot {
    /// Pipelines cujo label começa com `prefix`.
    pub fn with_prefix<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = &'a PipelineEntry> {
        self.entries
            .iter()
            .filter(move |e| e.label.starts_with(prefix))
    }

    /// Quantos pipelines têm label começando com `prefix`.
    pub fn count(&self, prefix: &str) -> usize {
        self.with_prefix(prefix).count()
    }

    /// `(label, estado)` de cada pipeline.
    pub fn by_label(&self) -> Vec<(String, PipelineState)> {
        self.entries
            .iter()
            .map(|e| (e.label.clone(), e.state.clone()))
            .collect()
    }
}

/// Fotografa o `PipelineCache` de `render_world` (vazio se o recurso não existir).
pub fn snapshot(render_world: &World) -> PipelineSnapshot {
    let Some(cache) = render_world.get_resource::<PipelineCache>() else {
        return PipelineSnapshot::default();
    };
    let entries = cache
        .pipelines()
        .enumerate()
        .map(|(id, p)| PipelineEntry {
            id,
            label: match &p.descriptor {
                PipelineDescriptor::RenderPipelineDescriptor(d) => d.label.as_deref(),
                PipelineDescriptor::ComputePipelineDescriptor(d) => d.label.as_deref(),
                PipelineDescriptor::MeshPipelineDescriptor(d) => d.label.as_deref(),
            }
            .unwrap_or_default()
            .to_string(),
            state: match &p.state {
                CachedPipelineState::Ok(_) => PipelineState::Ok,
                CachedPipelineState::Err(e) => PipelineState::Err(format!("{e}")),
                _ => PipelineState::Pending,
            },
        })
        .collect();
    PipelineSnapshot { entries }
}

/// Um estágio (vertex, fragment ou compute) de um pipeline do cache: o shader raiz e os
/// `shader_defs` do descritor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PipelineStage {
    /// Label do pipeline.
    pub label: String,
    /// Shader raiz do estágio.
    pub shader: bevy::asset::AssetId<bevy::shader::Shader>,
    /// `shader_defs` do estágio (sem os globais do cache; ver [`PipelineShaders::global_defs`]).
    pub defs: Vec<bevy::shader::ShaderDefVal>,
}

#[derive(Default, Debug)]
struct TapInner {
    prefix: String,
    cursor: usize,
    new: Vec<PipelineStage>,
    /// Todos os estágios vistos, em ordem (para leitores além do portão: [`PipelineShaders::stages_since`]).
    log: Vec<PipelineStage>,
    global_defs: Option<Vec<bevy::shader::ShaderDefVal>>,
}

/// Os estágios dos pipelines do `PipelineCache` cujo label começa com um prefixo, coletados no
/// render world e lidos no main world (o portão de validação do `prism_shader`, §3.2, recompõe
/// na CPU **cada variante já vista** com estes defs).
///
/// Partilhado entre os dois mundos (um `Arc`); [`install_pipeline_shader_tap`] cria e registra.
#[derive(bevy::prelude::Resource, Clone, Default, Debug)]
pub struct PipelineShaders(std::sync::Arc<std::sync::Mutex<TapInner>>);

impl PipelineShaders {
    fn lock(&self) -> std::sync::MutexGuard<'_, TapInner> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Estágios novos desde a última chamada (cada pipeline aparece uma vez: os ids do cache
    /// só crescem; um shader modificado re-enfileira o mesmo id, B2).
    pub fn take_new(&self) -> Vec<PipelineStage> {
        std::mem::take(&mut self.lock().new)
    }

    /// Estágios vistos a partir da posição `from` do registro, e a posição seguinte. Não consome
    /// (o [`Self::take_new`] é do portão); cada leitor guarda a própria posição.
    pub fn stages_since(&self, from: usize) -> (Vec<PipelineStage>, usize) {
        let inner = self.lock();
        let from = from.min(inner.log.len());
        (inner.log[from..].to_vec(), inner.log.len())
    }

    /// Os `shader_defs` globais que o `PipelineCache` acrescenta a todo shader
    /// (`pipeline_cache.rs:246-275`: `AVAILABLE_STORAGE_BUFFER_BINDINGS` e as comparações),
    /// depois do primeiro frame de render.
    pub fn global_defs(&self) -> Option<Vec<bevy::shader::ShaderDefVal>> {
        self.lock().global_defs.clone()
    }
}

/// Os defs globais do `PipelineCache::new` (réplica: o campo é privado).
fn global_shader_defs(
    device: &bevy::render::renderer::RenderDevice,
) -> Vec<bevy::shader::ShaderDefVal> {
    use bevy::shader::ShaderDefVal;
    let mut defs = Vec::new();
    if cfg!(target_abi = "sim") {
        defs.push("NO_CUBE_ARRAY_TEXTURES_SUPPORT".into());
    }
    let n = device.limits().max_storage_buffers_per_shader_stage;
    defs.push(ShaderDefVal::UInt(
        "AVAILABLE_STORAGE_BUFFER_BINDINGS".into(),
        n,
    ));
    defs.push(ShaderDefVal::Bool(
        "AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_3".into(),
        n >= 3,
    ));
    defs.push(ShaderDefVal::Bool(
        "AVAILABLE_STORAGE_BUFFER_BINDINGS__GE_6".into(),
        n >= 6,
    ));
    defs
}

fn tap_pipelines(
    tap: bevy::prelude::Res<PipelineShaders>,
    cache: Option<bevy::prelude::Res<PipelineCache>>,
    device: Option<bevy::prelude::Res<bevy::render::renderer::RenderDevice>>,
) {
    let Some(cache) = cache else { return };
    let mut inner = tap.lock();
    if inner.global_defs.is_none()
        && let Some(device) = device
    {
        inner.global_defs = Some(global_shader_defs(&device));
    }
    let start = inner.cursor;
    let mut found = Vec::new();
    let mut n = 0;
    for p in cache.pipelines().skip(start) {
        n += 1;
        type Stage<'a> = (&'a Handle<Shader>, &'a Vec<ShaderDefVal>);
        let (label, stages): (Option<&str>, Vec<Stage<'_>>) = match &p.descriptor {
            PipelineDescriptor::RenderPipelineDescriptor(d) => {
                let mut v = vec![(&d.vertex.shader, &d.vertex.shader_defs)];
                if let Some(f) = &d.fragment {
                    v.push((&f.shader, &f.shader_defs));
                }
                (d.label.as_deref(), v)
            }
            PipelineDescriptor::ComputePipelineDescriptor(d) => {
                (d.label.as_deref(), vec![(&d.shader, &d.shader_defs)])
            }
            PipelineDescriptor::MeshPipelineDescriptor(_) => (None, Vec::new()),
        };
        let Some(label) = label.filter(|l| l.starts_with(inner.prefix.as_str())) else {
            continue;
        };
        for (shader, defs) in stages {
            found.push(PipelineStage {
                label: label.to_string(),
                shader: shader.id(),
                defs: defs.clone(),
            });
        }
    }
    inner.cursor = start + n;
    inner.log.extend(found.iter().cloned());
    inner.new.extend(found);
}

/// Cria um [`PipelineShaders`] para os pipelines com label começando com `prefix`, registra-o
/// nos dois mundos e o sistema de coleta no render world (no fim do frame de render). Sem
/// render world (testes de CPU), devolve um tap que nunca recebe nada.
pub fn install_pipeline_shader_tap(app: &mut bevy::prelude::App, prefix: &str) -> PipelineShaders {
    use bevy::prelude::IntoScheduleConfigs;
    let tap = PipelineShaders::default();
    tap.lock().prefix = prefix.to_string();
    app.insert_resource(tap.clone());
    if let Some(render) = app.get_sub_app_mut(crate::schedule::RenderApp) {
        render.insert_resource(tap.clone()).add_systems(
            crate::schedule::Render,
            tap_pipelines.in_set(crate::schedule::RenderSystems::Cleanup),
        );
    }
    tap
}

/// Um pipeline do cache com o layout e os estágios (para testes de reflection: "o material
/// tem/não tem o binding de debug", Fase 4 §4.1).
#[derive(Clone, Debug)]
pub struct PipelineDetails {
    /// Label.
    pub label: String,
    /// `(grupo, bindings)` do layout do pipeline.
    pub layout: Vec<(u32, Vec<u32>)>,
    /// Estágios (vertex, fragment ou compute) com os `shader_defs` do descritor.
    pub stages: Vec<PipelineStage>,
}

/// Os pipelines de `render_world` com label começando com `prefix`, mais os defs globais que o
/// cache acrescenta a todo shader (para compor um estágio como o Bevy, com
/// [`crate::shader::compose`]).
pub fn details(render_world: &World, prefix: &str) -> (Vec<PipelineDetails>, Vec<ShaderDefVal>) {
    let globals = render_world
        .get_resource::<bevy::render::renderer::RenderDevice>()
        .map(global_shader_defs)
        .unwrap_or_default();
    let Some(cache) = render_world.get_resource::<PipelineCache>() else {
        return (Vec::new(), globals);
    };
    let mut out = Vec::new();
    for p in cache.pipelines() {
        type Stage<'a> = (&'a Handle<Shader>, &'a Vec<ShaderDefVal>);
        let (label, layout, stages): (Option<&str>, _, Vec<Stage<'_>>) = match &p.descriptor {
            PipelineDescriptor::RenderPipelineDescriptor(d) => {
                let mut v = vec![(&d.vertex.shader, &d.vertex.shader_defs)];
                if let Some(f) = &d.fragment {
                    v.push((&f.shader, &f.shader_defs));
                }
                (d.label.as_deref(), &d.layout, v)
            }
            PipelineDescriptor::ComputePipelineDescriptor(d) => (
                d.label.as_deref(),
                &d.layout,
                vec![(&d.shader, &d.shader_defs)],
            ),
            PipelineDescriptor::MeshPipelineDescriptor(_) => continue,
        };
        let Some(label) = label.filter(|l| l.starts_with(prefix)) else {
            continue;
        };
        out.push(PipelineDetails {
            label: label.to_string(),
            layout: layout
                .iter()
                .enumerate()
                .map(|(g, l)| (g as u32, l.entries.iter().map(|e| e.binding).collect()))
                .collect(),
            stages: stages
                .into_iter()
                .map(|(shader, defs)| PipelineStage {
                    label: label.to_string(),
                    shader: shader.id(),
                    defs: defs.clone(),
                })
                .collect(),
        });
    }
    (out, globals)
}
