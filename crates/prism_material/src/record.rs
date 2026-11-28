//! Gravação das especializações dos surface materials para o pre-warm
//! (`docs/phase-4-design.md` §3.4, prism-sjr.8).
//!
//! O `specialize` gerado por `#[derive(SurfaceMaterial)]` (e o do material dinâmico) chama
//! [`record_pipeline`] depois de montar o descritor: com a gravação ligada
//! ([`set_recording`]), a tupla `(material, chave, mesh_key, layout de vértice, pass)` vai para
//! um registro global (o `specialize` roda no render world, sem acesso ao `World`). O
//! `prism_asset` grava o registro em `prism_pipelines.ron` e o reproduz pelo
//! `prism_bevy_compat::prewarm`. Desligada, a chamada é um load atômico.

use std::hash::Hash;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use prism_bevy_compat::material::{
    MeshPipelineKey, MeshVertexBufferLayoutRef, RenderPipelineDescriptor, has_def,
};
use prism_bevy_compat::prewarm::{LayoutSpec, PrewarmEntry, PrewarmPass, material_key_hash};

/// Uma especialização gravada.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RecordedPipeline {
    /// Caminho Rust do tipo do material (`game::Rock`).
    pub material: String,
    /// Nome do material (`rock`).
    pub name: String,
    /// A especialização.
    pub entry: PrewarmEntry,
}

static RECORDING: AtomicBool = AtomicBool::new(false);
static RECORDED: Mutex<Vec<RecordedPipeline>> = Mutex::new(Vec::new());

/// Liga/desliga a gravação (processo inteiro).
pub fn set_recording(on: bool) {
    RECORDING.store(on, Ordering::Relaxed);
}

/// `true` com a gravação ligada.
pub fn is_recording() -> bool {
    RECORDING.load(Ordering::Relaxed)
}

/// As especializações gravadas até agora (sem repetição), na ordem em que apareceram.
pub fn recorded() -> Vec<RecordedPipeline> {
    RECORDED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

/// Esquece as especializações gravadas.
pub fn clear_recorded() {
    RECORDED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
}

/// O pass de `descriptor`: o prepass do Bevy (inclui sombras e deferred) põe `PREPASS_PIPELINE`
/// nos defs do vertex.
pub fn pass_of(descriptor: &RenderPipelineDescriptor) -> PrewarmPass {
    if has_def(&descriptor.vertex.shader_defs, "PREPASS_PIPELINE") {
        PrewarmPass::Prepass
    } else {
        PrewarmPass::Main
    }
}

/// Grava uma especialização (se a gravação estiver ligada). `data` é o `bind_group_data` (a
/// chave do material), `type_path` o caminho Rust do asset.
pub fn record_pipeline<T>(
    type_path: &str,
    name: &str,
    descriptor: &RenderPipelineDescriptor,
    layout: &MeshVertexBufferLayoutRef,
    mesh_key: MeshPipelineKey,
    data: &T,
) where
    T: Clone + Hash + PartialEq + Send + Sync + 'static,
{
    if !is_recording() {
        return;
    }
    let Some(layout) = LayoutSpec::from_layout(layout) else {
        return;
    };
    let r = RecordedPipeline {
        material: type_path.to_string(),
        name: name.to_string(),
        entry: PrewarmEntry {
            key_hash: material_key_hash(data),
            mesh_key: mesh_key.bits(),
            layout,
            pass: pass_of(descriptor),
        },
    };
    let mut all = RECORDED.lock().unwrap_or_else(PoisonError::into_inner);
    if !all.contains(&r) {
        all.push(r);
    }
}
