//! Grafo de dependências da GPU (proposta §8): a ordem dos trabalhos de GPU de um frame é
//! derivada dos **recursos** que cada nó lê e escreve, e não da ordem acidental do scheduler.
//!
//! Esta crate é lógica pura (sem GPU), testável na CPU:
//!
//! - [`GpuNode`]: um nó (dispatch de kernel, sistema de render do usuário, consumidor) com os
//!   acessos declarados ([`GpuResource`] + [`Access`]), estágio explícito ou inferido
//!   ([`GpuStage`]), [`Scope`], ordem explícita e restrições por rótulo ([`GpuOrder`]).
//! - [`PrismGraph::build`]: arestas RAW/WAR/WAW por recurso, inferência de estágio ("o mais tarde
//!   possível antes do primeiro consumidor"), ordem topológica por estágio (empates: `JobOrder`,
//!   depois ordem de spawn), agrupamento de dispatches independentes num mesmo compute pass,
//!   diagnósticos de ciclo/ambiguidade com o caminho completo ([`GraphDiagnostic`]) e dump em DOT
//!   ([`PrismGraph::to_dot`]).
//!
//! O `prism_compute` monta os nós a partir dos jobs e dos sistemas `add_prism_render_system`
//! todo frame, guarda o resultado como o recurso [`PrismGraph`] no main world (para o inspector)
//! e executa a ordem calculada no render world.
//!
//! ```
//! use prism_graph::*;
//! # use bevy::asset::AssetId;
//! # let a = GpuResource::Buffer(AssetId::default());
//! // O consumidor foi criado antes do produtor, mas lê o que ele escreve.
//! let nodes = vec![
//!     GpuNode::new("consume", NodeKind::Dispatch).seq(0).reads(a),
//!     GpuNode::new("produce", NodeKind::Dispatch).seq(1).writes(a),
//! ];
//! let g = PrismGraph::build(nodes, &GraphSettings::default());
//! assert_eq!(g.stage_order(GpuStage::FrameStart), &[1, 0]);
//! ```

#![warn(missing_docs)]

mod diagnostic;
mod graph;

use std::borrow::Cow;

use bevy::asset::{AssetId, Handle};
use bevy::ecs::component::Component;
use bevy::image::Image;
use prism_bevy_compat::render::ShaderBuffer;
use prism_gpu::{GpuBuffer, GpuTexture, GpuType};

pub use diagnostic::{GraphDiagnostic, GraphSeverity};
pub use graph::{
    AmbiguityPolicy, EdgeKind, GpuNode, GraphEdge, GraphSettings, NodeKind, NodePlan, PrismGraph,
};

/// Código dos diagnósticos de ciclo.
pub const GPU_CYCLE: &str = "prism::gpu_cycle";
/// Código dos diagnósticos de escrita ambígua.
pub const GPU_AMBIGUITY: &str = "prism::gpu_ambiguity";
/// Código dos diagnósticos de rótulo desconhecido em [`GpuOrder`].
pub const GPU_UNKNOWN_LABEL: &str = "prism::gpu_unknown_label";
/// Código dos diagnósticos de estágio (ex.: nó global sem estágio válido).
pub const GPU_STAGE: &str = "prism::gpu_stage";

/// Onde, no frame de render, um nó roda (mapeamento da `docs/phase-0.md` §3.2).
///
/// | Estágio | Schedule | Ordenação (arestas fortes) | Execuções |
/// |---|---|---|---|
/// | `FrameStart` | `RenderGraph` | `.before(camera_driver)` | 1×/frame |
/// | `BeforePrepass` | `Core3d`/`Core2d` | `.before(Prepass)` | 1×/câmera |
/// | `AfterPrepass` | `Core3d`/`Core2d` | `.after(Prepass).before(MainPass)` | 1×/câmera |
/// | `AfterMainPass` | `Core3d`/`Core2d` | `.after(MainPass).before(EarlyPostProcess)` | 1×/câmera |
/// | `PostProcess` | `Core3d`/`Core2d` | `.in_set(PostProcess).before(tonemapping)` | 1×/câmera |
/// | `FrameEnd` | `RenderGraph` | `.after(camera_driver).in_set(Render)` | 1×/frame |
///
/// Sem o componente, o estágio é **inferido** pelo grafo: o mais tarde possível antes do
/// primeiro consumidor (ver [`PrismGraph::build`]); sem consumidor, `FrameStart`.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GpuStage {
    /// Antes de todas as câmeras.
    #[default]
    FrameStart,
    /// Por câmera, antes do prepass.
    BeforePrepass,
    /// Por câmera, entre o prepass e o main pass.
    AfterPrepass,
    /// Por câmera, entre o main pass e o pós-processamento.
    AfterMainPass,
    /// Por câmera, no pós-processamento (antes do tonemapping).
    PostProcess,
    /// Depois de todas as câmeras, antes do submit.
    FrameEnd,
}

impl GpuStage {
    /// Todos os estágios, na ordem do frame.
    pub const ALL: [GpuStage; 6] = [
        GpuStage::FrameStart,
        GpuStage::BeforePrepass,
        GpuStage::AfterPrepass,
        GpuStage::AfterMainPass,
        GpuStage::PostProcess,
        GpuStage::FrameEnd,
    ];

    /// `true` para os estágios que rodam uma vez por câmera.
    pub fn is_per_view(self) -> bool {
        !matches!(self, GpuStage::FrameStart | GpuStage::FrameEnd)
    }

    /// Posição no frame (`0..6`).
    pub fn index(self) -> usize {
        self as usize
    }

    /// Estágio pela posição.
    pub fn from_index(i: usize) -> Option<Self> {
        Self::ALL.get(i).copied()
    }

    /// Nome do estágio (`"FrameStart"`).
    pub fn name(self) -> &'static str {
        match self {
            GpuStage::FrameStart => "FrameStart",
            GpuStage::BeforePrepass => "BeforePrepass",
            GpuStage::AfterPrepass => "AfterPrepass",
            GpuStage::AfterMainPass => "AfterMainPass",
            GpuStage::PostProcess => "PostProcess",
            GpuStage::FrameEnd => "FrameEnd",
        }
    }
}

/// Quantas vezes por frame um nó roda (proposta §7.3). Só é usado na **inferência** de estágio:
/// um nó `Global` sem estágio vai para `FrameStart`/`FrameEnd`, um `PerView` para um estágio por
/// câmera. Um estágio explícito sempre vale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Uma vez por frame.
    #[default]
    Global,
    /// Uma vez por câmera (o nó recebe a view; ex.: kernels com `#[view]`).
    PerView,
}

/// Acesso declarado a um recurso da GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Access {
    /// Só leitura.
    Read,
    /// Só escrita (sobrescreve sem ler).
    Write,
    /// Leitura e escrita.
    ReadWrite,
}

impl Access {
    /// Lê o recurso.
    pub fn reads(self) -> bool {
        !matches!(self, Access::Write)
    }

    /// Escreve o recurso.
    pub fn writes(self) -> bool {
        !matches!(self, Access::Read)
    }

    /// União de dois acessos ao mesmo recurso.
    pub fn union(self, other: Access) -> Access {
        if self == other {
            self
        } else if !self.writes() && !other.writes() {
            Access::Read
        } else if !self.reads() && !other.reads() {
            Access::Write
        } else {
            Access::ReadWrite
        }
    }
}

/// Um recurso da GPU rastreado pelo grafo: buffers por `AssetId<ShaderBuffer>`, imagens por
/// `AssetId<Image>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GpuResource {
    /// Buffer (`GpuBuffer<T>`/`ShaderBuffer`).
    Buffer(AssetId<ShaderBuffer>),
    /// Imagem/textura (`GpuTexture`/`Handle<Image>`).
    Image(AssetId<Image>),
}

impl GpuResource {
    /// Nome curto para diagnósticos e DOT (`buf3`, `img7v1`).
    pub fn short_name(&self) -> String {
        let (prefix, dbg) = match self {
            GpuResource::Buffer(id) => ("buf", format!("{id:?}")),
            GpuResource::Image(id) => ("img", format!("{id:?}")),
        };
        let num = |key: &str| -> Option<u64> {
            let start = dbg.find(key)? + key.len();
            let digits: String = dbg[start..]
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            digits.parse().ok()
        };
        match (num("index: "), num("generation: ")) {
            (Some(i), Some(0)) => format!("{prefix}{i}"),
            (Some(i), Some(g)) => format!("{prefix}{i}v{g}"),
            _ => {
                // AssetId::Uuid: primeiros 8 dígitos hexadecimais.
                let hex: Vec<char> = dbg.chars().filter(char::is_ascii_hexdigit).collect();
                let hex: String = hex[hex.len().saturating_sub(8)..].iter().collect();
                format!("{prefix}:{hex}")
            }
        }
    }
}

impl<T: GpuType> From<&GpuBuffer<T>> for GpuResource {
    fn from(b: &GpuBuffer<T>) -> Self {
        GpuResource::Buffer(b.id())
    }
}

impl From<&GpuTexture> for GpuResource {
    fn from(t: &GpuTexture) -> Self {
        GpuResource::Image(t.0.id())
    }
}

impl From<&Handle<Image>> for GpuResource {
    fn from(h: &Handle<Image>) -> Self {
        GpuResource::Image(h.id())
    }
}

impl From<&Handle<ShaderBuffer>> for GpuResource {
    fn from(h: &Handle<ShaderBuffer>) -> Self {
        GpuResource::Buffer(h.id())
    }
}

impl From<AssetId<ShaderBuffer>> for GpuResource {
    fn from(id: AssetId<ShaderBuffer>) -> Self {
        GpuResource::Buffer(id)
    }
}

impl From<AssetId<Image>> for GpuResource {
    fn from(id: AssetId<Image>) -> Self {
        GpuResource::Image(id)
    }
}

/// Rótulo de um nó da GPU, usado por [`GpuOrder`], nos diagnósticos, no DOT, nos debug groups e
/// nos timings. Vários nós podem partilhar o mesmo rótulo (a restrição vale para todos).
///
/// Sem `GpuLabel`, um job de kernel também casa pelo nome do kernel (`Kernel::NAME`).
#[derive(Component, Clone, Debug, PartialEq, Eq, Hash)]
pub struct GpuLabel(pub Cow<'static, str>);

impl GpuLabel {
    /// Rótulo `name`.
    pub fn new(name: impl Into<Cow<'static, str>>) -> Self {
        Self(name.into())
    }
}

/// Restrições explícitas de ordem por rótulo ([`GpuLabel`] ou nome do kernel): **arestas
/// duras** do grafo, que prevalecem sobre as arestas de dados. Um ciclo entre restrições duras
/// (inclusive com estágios explícitos) é um erro [`GPU_CYCLE`] com o caminho completo.
///
/// ```
/// use prism_graph::GpuOrder;
/// let o = GpuOrder::after("reset").and_before("present");
/// assert_eq!(o.after, ["reset"]);
/// assert_eq!(o.before, ["present"]);
/// ```
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct GpuOrder {
    /// Rótulos que rodam antes deste nó.
    pub after: Vec<String>,
    /// Rótulos que rodam depois deste nó.
    pub before: Vec<String>,
}

impl GpuOrder {
    /// Roda depois dos nós com o rótulo `label`.
    pub fn after(label: impl Into<String>) -> Self {
        Self::default().and_after(label)
    }

    /// Roda antes dos nós com o rótulo `label`.
    pub fn before(label: impl Into<String>) -> Self {
        Self::default().and_before(label)
    }

    /// Acrescenta "depois de `label`".
    pub fn and_after(mut self, label: impl Into<String>) -> Self {
        self.after.push(label.into());
        self
    }

    /// Acrescenta "antes de `label`".
    pub fn and_before(mut self, label: impl Into<String>) -> Self {
        self.before.push(label.into());
        self
    }
}

/// Um **consumidor** de recursos da GPU que não é executado pelo Prism (ex.: um material ou um
/// `GpuInstances` da Fase 3, que leem buffers no prepass/main pass). Entra no grafo só para a
/// inferência de estágio: um job sem [`GpuStage`] que escreve o que o consumidor lê vai para o
/// último estágio antes dele.
///
/// ```
/// use prism_graph::{GpuConsumer, GpuStage};
/// # use bevy::asset::AssetId;
/// # let buf = prism_graph::GpuResource::Buffer(AssetId::default());
/// let c = GpuConsumer::new(GpuStage::BeforePrepass).reads(buf);
/// assert_eq!(c.reads.len(), 1);
/// ```
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct GpuConsumer {
    /// Estágio em que o consumo acontece (o consumidor é tratado como um nó nesse estágio).
    pub stage: GpuStage,
    /// Recursos lidos.
    pub reads: Vec<GpuResource>,
}

impl GpuConsumer {
    /// Consumidor no estágio `stage`.
    pub fn new(stage: GpuStage) -> Self {
        Self {
            stage,
            reads: Vec::new(),
        }
    }

    /// Acrescenta um recurso lido.
    pub fn reads(mut self, r: impl Into<GpuResource>) -> Self {
        self.reads.push(r.into());
        self
    }
}

/// Acessos declarados de um nó executável (preenchido pelo Prism; por exemplo, o
/// `prism_compute` deriva os de um kernel dos bindings `#[storage]`/`#[texture]`/.. e do
/// `Dispatch::indirect`). Genérico para qualquer tipo de nó (jobs, sequências, comandos).
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct GpuAccesses {
    /// Recursos e acessos.
    pub accesses: Vec<(GpuResource, Access)>,
    /// Escopo (para a inferência de estágio).
    pub scope: Scope,
    /// Estágio mínimo (ex.: `AfterPrepass` para quem lê a depth do prepass).
    pub min_stage: Option<GpuStage>,
    /// Nome do tipo do nó (ex.: o `Kernel::NAME`), também aceito por [`GpuOrder`].
    pub kind_name: &'static str,
}
