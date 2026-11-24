//! [`ComputeSequence`]: vários dispatches em ordem, com trocas de recursos duplos entre eles, como
//! um único nó do grafo da GPU (proposta §7.5, bead E2_SEQ).

use std::borrow::Cow;
use std::sync::Arc;

use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::world::DeferredWorld;
use bevy::prelude::*;
use prism_graph::{GpuAccesses, GpuLabel};

use crate::double::{SwapState, Swappable};
use crate::graph::JobSchedule;
use crate::job::{Dispatch, JobSeq, JobStatus};
use crate::plugin::JobPlan;
use crate::runs::JobRuns;
use crate::step::{ComputeStep, ErasedItem, ErasedPlan, IntoComputeStep};

/// Uma sequência de dispatches (de kernels tipados e/ou [`ComputeJob`](crate::ComputeJob)s)
/// executada em ordem, num único estágio, como **um nó** do grafo da GPU.
///
/// ```no_run
/// use bevy::prelude::*;
/// use prism_compute::prelude::*;
/// use prism_gpu::prelude::*;
///
/// #[derive(Kernel, Clone)]
/// #[kernel(shader = "shaders/jacobi.wesl")]
/// struct Jacobi {
///     #[storage(ping_pong)] x: DoubleBuffer<f32>,
///     #[storage(read)] b: GpuBuffer<f32>,
/// }
///
/// fn setup(mut commands: Commands, mut gpu: GpuAssets) {
///     let x = gpu.double_buffer(vec![0.0f32; 1024]);
///     let b = gpu.buffer(vec![1.0f32; 1024]);
///     let seq = ComputeSequence::new("solver")
///         .repeat(40, |s, _| {
///             s.step(Jacobi { x: x.clone(), b: b.clone() }, Dispatch::per_element(&b)).swap(&x)
///         });
///     commands.spawn((seq, RunEvery::Frame));
/// }
/// ```
///
/// - **Um nó**: os acessos de todos os passos são unidos; o grafo põe a sequência inteira num
///   estágio (o `GpuStage` da entidade, ou inferido) e os passos rodam seguidos, no mesmo compute
///   pass, na ordem dada. `RunEvery`/`RunOnce`/`RunOnChange`/`RunManual`, [`Paused`](crate::Paused),
///   `JobOrder`, `GpuOrder`, `GpuLabel` e `PipelinePolicy` valem para a sequência toda.
/// - **Trocas**: `.swap(&x)` troca os lados de `x` naquele ponto (na hora em que os comandos são
///   gravados). Dentro de uma sequência **não há auto-swap**: as trocas são as que você escreveu.
/// - **Tudo ou nada**: a sequência só roda num frame em que todos os passos estão prontos
///   (pipelines compilados e recursos na GPU); o [`JobStatus`] é o pior entre os passos.
/// - **Timings**: cada passo é medido com o nome `"<sequência>/<kernel>"` (as repetições somam em
///   [`PrismTimings`](crate::PrismTimings), com `runs` = número de execuções).
/// - Kernels com `#[view]` não são aceitos (erro no `JobStatus`). Todo kernel tipado usado tem de
///   ser registrado com `add_kernel`.
#[derive(Component, Clone)]
#[component(on_add = add_label)]
#[require(
    JobStatus,
    JobPlan,
    JobSeq,
    JobSchedule,
    GpuAccesses,
    JobRuns,
    ErasedPlan
)]
pub struct ComputeSequence {
    name: Cow<'static, str>,
    items: Arc<Vec<SeqItem>>,
}

#[derive(Clone)]
pub(crate) enum SeqItem {
    Step {
        kernel: ComputeStep,
        dispatch: Dispatch,
        label: Option<String>,
    },
    Swap(SwapState),
}

impl std::fmt::Debug for ComputeSequence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ComputeSequence")
            .field("name", &self.name)
            .field("steps", &self.len())
            .finish()
    }
}

fn add_label(mut world: DeferredWorld, ctx: HookContext) {
    let Some(name) = world
        .get::<ComputeSequence>(ctx.entity)
        .map(|s| s.name.clone())
    else {
        return;
    };
    if world.get::<GpuLabel>(ctx.entity).is_none() {
        world
            .commands()
            .entity(ctx.entity)
            .insert_if_new(GpuLabel(name));
    }
}

impl ComputeSequence {
    /// Sequência vazia com o nome `name` (vira o `GpuLabel` do nó se a entidade não tiver um).
    pub fn new(name: impl Into<Cow<'static, str>>) -> Self {
        Self {
            name: name.into(),
            items: Arc::new(Vec::new()),
        }
    }

    /// Nome da sequência.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Número de passos (sem contar as trocas).
    pub fn len(&self) -> usize {
        self.items
            .iter()
            .filter(|i| matches!(i, SeqItem::Step { .. }))
            .count()
    }

    /// `true` sem passos.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn push(mut self, item: SeqItem) -> Self {
        Arc::make_mut(&mut self.items).push(item);
        self
    }

    /// Acrescenta um dispatch de `kernel` (tipado ou `ComputeJob`).
    pub fn step(self, kernel: impl IntoComputeStep, dispatch: Dispatch) -> Self {
        self.push(SeqItem::Step {
            kernel: kernel.into_compute_step(),
            dispatch,
            label: None,
        })
    }

    /// Como [`Self::step`], com um nome próprio para o passo (debug groups e timings).
    pub fn step_labeled(
        self,
        label: impl Into<String>,
        kernel: impl IntoComputeStep,
        dispatch: Dispatch,
    ) -> Self {
        self.push(SeqItem::Step {
            kernel: kernel.into_compute_step(),
            dispatch,
            label: Some(label.into()),
        })
    }

    /// Troca os lados de um [`DoubleBuffer`](crate::DoubleBuffer)/[`DoubleTexture`](crate::DoubleTexture)
    /// neste ponto da sequência.
    pub fn swap(self, double: &impl Swappable) -> Self {
        self.push(SeqItem::Swap(double.swap_state().clone()))
    }

    /// Repete `n` vezes: `f(sequência, i)` acrescenta os itens da iteração `i`.
    pub fn repeat(mut self, n: u32, mut f: impl FnMut(Self, u32) -> Self) -> Self {
        for i in 0..n {
            self = f(self, i);
        }
        self
    }

    pub(crate) fn items(&self) -> Vec<ErasedItem> {
        self.items
            .iter()
            .map(|i| match i {
                SeqItem::Step {
                    kernel,
                    dispatch,
                    label,
                } => ErasedItem::Step {
                    kernel: kernel.clone(),
                    dispatch: Some(dispatch.clone()),
                    label: label.clone(),
                },
                SeqItem::Swap(s) => ErasedItem::Swap(s.clone()),
            })
            .collect()
    }
}
