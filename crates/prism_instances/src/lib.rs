//! Desenho instanciado alimentado por compute (Fase 2, bead E2_INST; proposta §7.7).
//!
//! [`GpuInstances`] desenha a [`Mesh3d`] da entidade **N vezes**; os dados de cada instância
//! vêm de um [`GpuBuffer<T>`](prism_gpu::GpuBuffer) escrito por kernels, sem ida e volta pela
//! CPU. O número de instâncias é fixo ([`GpuInstances::count`]) ou decidido na GPU
//! ([`GpuInstances::indirect`]: um kernel escreve o `instance_count` de um
//! [`DrawIndirectArgs`]/[`DrawIndexedIndirectArgs`], por exemplo depois de um culling).
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_compute::prelude::*;
//! use prism_gpu::prelude::*;
//! use prism_instances::prelude::*;
//!
//! fn setup(mut commands: Commands, mut gpu: GpuAssets, mut meshes: ResMut<Assets<Mesh>>) {
//!     let cubes = gpu.buffer_uninit::<InstanceTransform>(100_000);
//!     // .. um kernel escreve `cubes` (posição + escala, cor) todo frame ..
//!     commands.spawn((
//!         Mesh3d(meshes.add(Cuboid::from_length(1.0))),
//!         GpuInstances::count(&cubes, 100_000),
//!         GpuInstanceMaterial::default(), // opcional: Lambert com uma luz direcional fixa
//!     ));
//! }
//!
//! App::new()
//!     .add_plugins((DefaultPlugins, PrismComputePlugin, PrismInstancesPlugin))
//!     .add_systems(Startup, setup)
//!     .run();
//! ```
//!
//! # Como funciona
//!
//! - **Grafo da GPU:** cada entidade ganha um [`GpuConsumer`] (estágio
//!   [`GpuStage::AfterPrepass`]) que lê o buffer de instâncias e o de argumentos. Os kernels que
//!   escrevem esses buffers vão, pela inferência de estágio, para antes do main pass (um job
//!   global sem `GpuStage` vai para `FrameStart`).
//! - **Contagem indireta:** o Prism copia só o `instance_count` (4 bytes no `byte_offset` do
//!   buffer do usuário) para um buffer de argumentos interno, que tem os campos da geometria
//!   (`index_count`, `first_index`, `base_vertex`) certos para a posição da mesh no mesh
//!   allocator do Bevy. A cópia é um sistema de render do Prism (`prism_instances::count`, no
//!   `AfterPrepass`), ordenado pelo grafo depois de quem escreve os argumentos. Por isso o kernel
//!   só precisa escrever `instance_count`; os outros campos são ignorados.
//! - **Render:** um pipeline próprio (`SpecializedMeshPipeline`, só a posição dos vértices) e um
//!   item na fase `Transparent3d` por câmera; o vertex shader lê `instances[instance_index]`.
//!   Iluminação simples: Lambert com uma luz direcional fixa e normais planas (derivadas da
//!   posição no fragment shader), ou sem luz ([`InstanceLighting::Unlit`]). As luzes da cena
//!   não são usadas.
//! - **Culling:** as instâncias **não** passam pelo frustum culling do Bevy (a entidade exige
//!   `NoFrustumCulling`; o AABB da mesh não diz nada sobre onde as instâncias estão). Culling é
//!   na GPU: um kernel do usuário compacta as instâncias visíveis e escreve o `instance_count`
//!   (ver `tests/gpu_instances.rs`). A visibilidade da entidade (`Visibility`) é respeitada;
//!   `RenderLayers` não.
//!
//! # Surface materials (Fase 3)
//!
//! Com um [`InstancedMaterial`] na entidade, as instâncias são desenhadas por um
//! `SurfaceMaterial` (`#[derive(SurfaceMaterial)]`), com o mesmo `surface()`/`vertex()` de uma
//! mesh comum e PBR completo no main pass, no prepass, no G-buffer e nas sombras (v0.3.2): ver o
//! módulo [`surface`]. Uma lista de instâncias por view (várias câmeras, culling por cascata de
//! sombra): [`GpuInstances::per_view`]. Sem ele, vale o material embutido abaixo
//! ([`GpuInstanceMaterial`]).
//!
//! Geometria gerada na GPU (vértices e índices escritos por kernels, desenhada como `Mesh3d`
//! comum com qualquer material, prepass e sombras): [`GpuMesh`] (módulo [`mesh`]).
//!
//! Contrato de bindings do material embutido:
//!
//! | Binding | Conteúdo |
//! |---|---|
//! | `@group(0) @binding(0)` | `var<uniform> view: View` (o `ViewUniform` do Bevy, offset dinâmico) |
//! | `@group(1) @binding(0)` | `var<storage, read> instances: array<T>` (o buffer do [`GpuInstances`]) |
//! | `@group(1) @binding(1)` | `var<uniform> params: InstanceParams` (`world_from_local`, `light`, `flags`) |
//! | `@location(0)` | posição do vértice (`vec3<f32>`) |
//!
//! Entry points `vertex` e `fragment`. O shader embutido está em [`INSTANCES_SHADER_SOURCE`].
//!
//! # Limitações (Fase 2)
//!
//! - Fase `Transparent3d` (não `Opaque3d`): os itens são ordenados por câmera, escrevem e testam a
//!   profundidade, mas são desenhados depois dos opacos e não entram no prepass nem nas sombras
//!   (o caminho com [`InstancedMaterial`] entra neles desde a v0.3.2).

#![warn(missing_docs)]

pub mod mesh;
mod render;
pub mod surface;

use bevy::asset::uuid_handle;
use bevy::camera::visibility::NoFrustumCulling;
use bevy::prelude::*;
use prism_bevy_compat::mesh_render::{NoAutomaticBatching, SyncToRenderWorld};
use prism_bevy_compat::render::ShaderBuffer;
use prism_bevy_compat::schedule::RenderApp;
use prism_compute::{
    DrawIndexedIndirectArgs, DrawIndirectArgs, GpuConsumer, GpuStage, IntoPrismRenderSystem,
    PrismComputeSystems, PrismRenderSystemAppExt, RenderSystemRegistry,
};
use prism_gpu::{GpuBuffer, GpuType};
use prism_graph::{Access, GpuResource};

pub use mesh::{GpuMesh, GpuMeshVertex};
pub use render::INSTANCES_SHADER_SOURCE;
pub use surface::InstancedMaterial;

/// Handle do shader embutido (`vertex`/`fragment`) do [`GpuInstanceMaterial`].
pub const INSTANCES_SHADER: Handle<Shader> = uuid_handle!("6a0c2f8e-5b7d-4e41-9d0a-3c8b1f27e9a4");

/// Nome (e rótulo no grafo) do sistema de render que copia o `instance_count` indireto.
pub const COUNT_COPY_LABEL: &str = "prism_instances::count";

/// Como [`COUNT_COPY_LABEL`], no `BeforePrepass`, para os desenhos com [`InstancedMaterial`]
/// que entram no prepass ou nas sombras (v0.3.2).
pub const COUNT_COPY_DEPTH_LABEL: &str = "prism_instances::count_depth";

/// Convenção de dados por instância do shader embutido (módulo WESL `bevy_prism::instances`):
/// posição no espaço local da entidade em `xyz`, escala uniforme em `w`, e a cor (linear, RGBA).
///
/// ```wesl
/// import bevy_prism::instances::InstanceTransform;
/// @group(0) @binding(0) var<storage, read_write> cubes: array<InstanceTransform>;
/// // cubes[i] = InstanceTransform(vec4(pos, 0.5), vec4(1.0, 0.2, 0.1, 1.0));
/// ```
#[derive(GpuType, Clone, Copy, Debug, Default, PartialEq)]
#[gpu(module = "bevy_prism::instances")]
#[repr(C)]
pub struct InstanceTransform {
    /// `xyz` = posição (espaço local da entidade), `w` = escala uniforme.
    pub position_scale: Vec4,
    /// Cor linear RGBA (o alfa só conta com [`InstanceBlend::Alpha`]/[`InstanceBlend::Additive`]).
    pub color: Vec4,
}

impl InstanceTransform {
    /// Instância em `position` com escala `scale` e cor `color`.
    pub fn new(position: Vec3, scale: f32, color: impl Into<LinearRgba>) -> Self {
        let c: LinearRgba = color.into();
        Self {
            position_scale: position.extend(scale),
            color: Vec4::new(c.red, c.green, c.blue, c.alpha),
        }
    }
}

/// Tipos de argumentos de desenho indireto aceitos por [`GpuInstances::indirect`]: dizem onde
/// está o `instance_count` (sempre o segundo `u32`, byte 4).
///
/// `u32` serve para um buffer de argumentos escrito com atômicos
/// (`#[storage(read_write, atomic)] args: GpuBuffer<u32>`, com o layout de
/// [`DrawIndirectArgs`] ou [`DrawIndexedIndirectArgs`]).
pub trait DrawArgs: GpuType {
    /// Byte do `instance_count` no **primeiro** elemento do buffer.
    const INSTANCE_COUNT_OFFSET: u64 = 4;
}

impl DrawArgs for DrawIndirectArgs {}
impl DrawArgs for DrawIndexedIndirectArgs {}
impl DrawArgs for u32 {}

/// De onde vem o número de instâncias.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstanceCount {
    /// Número fixo (decidido na CPU).
    Fixed(u32),
    /// Lido na GPU: o `u32` em `byte_offset` do buffer `args`, escrito por um kernel no mesmo
    /// frame (o grafo põe o kernel antes do desenho).
    Indirect {
        /// O buffer com a contagem.
        args: Handle<ShaderBuffer>,
        /// Byte do `instance_count` (múltiplo de 4).
        byte_offset: u64,
    },
    /// Uma lista e uma contagem **por view** (v0.3.2): a view de slot `s`
    /// ([`PrismViewSlots`](prism_compute::PrismViewSlots)) desenha `counts[s]` instâncias a partir
    /// de `instances[s * capacity]`. Ver [`GpuInstances::per_view`].
    PerView {
        /// `counts[s]` = número de instâncias da view de slot `s` (`u32`, atômico no kernel).
        counts: Handle<ShaderBuffer>,
        /// Instâncias reservadas por slot no buffer de instâncias.
        capacity: u32,
        /// Que lista as views de sombra desenham.
        shadows: ShadowSlots,
    },
}

/// Que lista uma view de sombra desenha num [`InstanceCount::PerView`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ShadowSlots {
    /// A do próprio slot da sombra (culling por cascata/face: um job `#[view]` com
    /// `RunInShadowViews` a escreve). Padrão.
    #[default]
    Own,
    /// A da câmera dona da cascata (sem culling próprio: só o que a câmera vê projeta sombra; as
    /// sombras pontuais/spot, sem câmera dona, não desenham nada).
    Camera,
}

/// Desenha a [`Mesh3d`] da entidade uma vez por instância de um [`GpuBuffer<T>`], com a
/// contagem fixa ou indireta (ver o [módulo](crate)).
///
/// Exige `NoFrustumCulling` e `NoAutomaticBatching` (inseridos automaticamente). O material é
/// o [`GpuInstanceMaterial`] da entidade (ou o padrão, se faltar).
#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[require(NoFrustumCulling, NoAutomaticBatching)]
pub struct GpuInstances {
    instances: Handle<ShaderBuffer>,
    count: InstanceCount,
    instance_type: &'static str,
    /// Bytes por instância (para limitar os slots de [`InstanceCount::PerView`]).
    instance_size: u64,
}

impl GpuInstances {
    /// `n` instâncias lidas de `buffer` (`instances[0..n]`).
    pub fn count<T: GpuType>(buffer: &GpuBuffer<T>, n: u32) -> Self {
        Self {
            instances: buffer.handle().clone(),
            count: InstanceCount::Fixed(n),
            instance_type: std::any::type_name::<T>(),
            instance_size: size_of::<T>() as u64,
        }
    }

    /// Instâncias lidas de `buffer`, com a contagem decidida na GPU: o `instance_count` de
    /// `args` (o primeiro elemento), escrito por um kernel no mesmo frame.
    ///
    /// ```no_run
    /// # use bevy::prelude::*;
    /// # use prism_compute::prelude::*;
    /// # use prism_gpu::prelude::*;
    /// # use prism_instances::prelude::*;
    /// # fn f(mut gpu: GpuAssets, visible: GpuBuffer<InstanceTransform>) {
    /// let args = gpu.indirect_buffer(vec![0u32; 5]); // DrawIndexedIndirectArgs como u32 (atômicos)
    /// let draw = GpuInstances::indirect(&visible, &args);
    /// # }
    /// ```
    pub fn indirect<T: GpuType, A: DrawArgs>(buffer: &GpuBuffer<T>, args: &GpuBuffer<A>) -> Self {
        Self::indirect_at(buffer, args, A::INSTANCE_COUNT_OFFSET)
    }

    /// Como [`indirect`](Self::indirect), com a contagem num `u32` qualquer de `count_buffer`
    /// (`byte_offset` múltiplo de 4), por exemplo um contador atômico (`byte_offset = 0`).
    ///
    /// # Panics
    ///
    /// Se `byte_offset` não for múltiplo de 4.
    pub fn indirect_at<T: GpuType, A: GpuType>(
        buffer: &GpuBuffer<T>,
        count_buffer: &GpuBuffer<A>,
        byte_offset: u64,
    ) -> Self {
        assert!(
            byte_offset.is_multiple_of(4),
            "GpuInstances::indirect_at: byte_offset ({byte_offset}) tem de ser múltiplo de 4"
        );
        Self {
            instances: buffer.handle().clone(),
            count: InstanceCount::Indirect {
                args: count_buffer.handle().clone(),
                byte_offset,
            },
            instance_type: std::any::type_name::<T>(),
            instance_size: size_of::<T>() as u64,
        }
    }

    /// Uma lista de instâncias **por view** (v0.3.2, prism-aov.26): a view de slot `s`
    /// (câmeras, cascatas de sombra e faces de luzes pontuais/spot; ver
    /// [`PrismViewSlots`](prism_compute::PrismViewSlots)) desenha `counts[s]` instâncias a
    /// partir de `buffer[s * capacity]`. Um job `#[view]` de culling com `#[view(info)]` escreve
    /// a lista do slot `info.slot` (e, com `RunInShadowViews`, também a das sombras). No
    /// `vertex()`, `VertexInput.instance_index` é o índice **no buffer** (`s * capacity + i`).
    ///
    /// Slots além de `buffer.len() / capacity` não desenham (aviso no log). Precisa da feature
    /// `INDIRECT_FIRST_INSTANCE` do wgpu (Metal, Vulkan e DX12 têm).
    ///
    /// ```no_run
    /// # use bevy::prelude::*;
    /// # use prism_compute::prelude::*;
    /// # use prism_gpu::prelude::*;
    /// # use prism_instances::prelude::*;
    /// # fn f(mut gpu: GpuAssets, all: GpuBuffer<InstanceTransform>) {
    /// const SLOTS: u32 = 5; // 1 câmera + 4 cascatas
    /// const CAP: u32 = 100_000;
    /// let visible = gpu.buffer_uninit::<InstanceTransform>(u64::from(SLOTS * CAP));
    /// let counts = gpu.buffer(vec![0u32; SLOTS as usize]);
    /// let draw = GpuInstances::per_view(&visible, &counts, CAP);
    /// # }
    /// ```
    pub fn per_view<T: GpuType>(
        buffer: &GpuBuffer<T>,
        counts: &GpuBuffer<u32>,
        capacity: u32,
    ) -> Self {
        Self {
            instances: buffer.handle().clone(),
            count: InstanceCount::PerView {
                counts: counts.handle().clone(),
                capacity: capacity.max(1),
                shadows: ShadowSlots::Own,
            },
            instance_type: std::any::type_name::<T>(),
            instance_size: size_of::<T>() as u64,
        }
    }

    /// Com [`InstanceCount::PerView`], escolhe a lista das views de sombra (padrão
    /// [`ShadowSlots::Own`]). Sem efeito nos outros modos.
    pub fn with_shadow_slots(mut self, shadows: ShadowSlots) -> Self {
        if let InstanceCount::PerView { shadows: s, .. } = &mut self.count {
            *s = shadows;
        }
        self
    }

    /// Troca a contagem fixa (ou passa para fixa).
    pub fn set_count(&mut self, n: u32) {
        self.count = InstanceCount::Fixed(n);
    }

    /// O buffer de instâncias.
    pub fn instances(&self) -> AssetId<ShaderBuffer> {
        self.instances.id()
    }

    /// De onde vem a contagem.
    pub fn instance_count(&self) -> &InstanceCount {
        &self.count
    }

    /// Nome do tipo `T` das instâncias.
    pub fn instance_type(&self) -> &'static str {
        self.instance_type
    }

    /// O [`GpuConsumer`] equivalente (inserido automaticamente pelo plugin).
    pub fn consumer(&self) -> GpuConsumer {
        self.consumer_at(GpuStage::AfterPrepass)
    }

    /// O [`GpuConsumer`] no estágio `stage` (`BeforePrepass` quando as instâncias entram no
    /// prepass ou nas sombras).
    pub fn consumer_at(&self, stage: GpuStage) -> GpuConsumer {
        let mut c = GpuConsumer::new(stage).reads(GpuResource::Buffer(self.instances.id()));
        if let Some(id) = self.count_buffer() {
            c = c.reads(GpuResource::Buffer(id));
        }
        c
    }

    /// O buffer da contagem indireta (ou das contagens por view).
    pub fn count_buffer(&self) -> Option<AssetId<ShaderBuffer>> {
        match &self.count {
            InstanceCount::Fixed(_) => None,
            InstanceCount::Indirect { args, .. } => Some(args.id()),
            InstanceCount::PerView { counts, .. } => Some(counts.id()),
        }
    }

    /// Bytes por instância.
    pub fn instance_size(&self) -> u64 {
        self.instance_size
    }
}

/// Iluminação do material embutido.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InstanceLighting {
    /// A cor da instância, sem luz (útil para verificar pixels).
    Unlit,
    /// Lambert com uma luz direcional fixa (as luzes da cena não são usadas na Fase 2).
    Lambert {
        /// Direção em que a luz viaja (espaço do mundo).
        direction: Vec3,
        /// Fração de luz ambiente (`0..=1`).
        ambient: f32,
    },
}

impl Default for InstanceLighting {
    fn default() -> Self {
        Self::Lambert {
            direction: Vec3::new(-0.4, -1.0, -0.3),
            ambient: 0.3,
        }
    }
}

/// Mistura de cor do material embutido.
///
/// Com [`Alpha`](Self::Alpha) ou [`Additive`](Self::Additive) o desenho testa a profundidade mas
/// **não** a escreve, e as instâncias são desenhadas na ordem do buffer (a instância 0 primeiro).
/// Para transparência correta, ordene o buffer de trás para frente (por exemplo com o
/// `RadixSort` do `prism_std` sobre a profundidade na view, como no exemplo `particles`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum InstanceBlend {
    /// Opaco (padrão): sem mistura, escreve a profundidade; o alfa da cor é ignorado.
    #[default]
    Opaque,
    /// Mistura alfa clássica (`src * a + dst * (1 - a)`), com o alfa da cor da instância.
    Alpha,
    /// Aditiva (`src * a + dst`): brilho, sem depender da ordem.
    Additive,
}

/// Material embutido do desenho instanciado (Fase 2). Opcional: sem ele, o padrão.
#[derive(Component, Clone, Debug, Default, PartialEq)]
pub struct GpuInstanceMaterial {
    /// Iluminação.
    pub lighting: InstanceLighting,
    /// Shader próprio (entry points `vertex`/`fragment`, mesmo contrato de bindings do shader
    /// embutido, ver o [módulo](crate)); `None` = [`INSTANCES_SHADER`]. Com um shader próprio,
    /// o tipo `T` das instâncias é livre.
    pub shader: Option<Handle<Shader>>,
    /// Mistura de cor (padrão: opaco).
    pub blend: InstanceBlend,
}

impl GpuInstanceMaterial {
    /// Sem luz.
    pub fn unlit() -> Self {
        Self {
            lighting: InstanceLighting::Unlit,
            ..default()
        }
    }

    /// Com um shader próprio.
    pub fn with_shader(shader: Handle<Shader>) -> Self {
        Self {
            shader: Some(shader),
            ..default()
        }
    }

    /// Troca a mistura de cor (ver [`InstanceBlend`]).
    pub fn with_blend(mut self, blend: InstanceBlend) -> Self {
        self.blend = blend;
        self
    }
}

/// Plugin do desenho instanciado. Adicione depois do `PrismComputePlugin` (o
/// `bevy_prism::PrismPlugins` já o inclui).
pub struct PrismInstancesPlugin;

impl Plugin for PrismInstancesPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<Assets<Shader>>() {
            use prism_gpu::GpuTypeAppExt;
            app.register_gpu_type::<InstanceTransform>();
            app.register_gpu_type::<GpuMeshVertex>();
            let shader =
                Shader::from_wgsl(INSTANCES_SHADER_SOURCE, "prism_instances/instances.wgsl");
            let _ = app
                .world_mut()
                .resource_mut::<Assets<Shader>>()
                .insert(INSTANCES_SHADER.id(), shader);
        }
        app.register_required_components::<GpuInstances, SyncToRenderWorld>()
            .add_observer(remove_consumer)
            .add_systems(
                PostUpdate,
                (sync_consumers, sync_count_copy, mesh::sync_mesh_copy)
                    .before(PrismComputeSystems::Graph),
            )
            .add_prism_render_system(
                render::copy_instance_counts
                    .gpu_label(COUNT_COPY_LABEL)
                    .gpu_stage(GpuStage::AfterPrepass),
            )
            .add_prism_render_system(
                render::copy_depth_instance_counts
                    .gpu_label(COUNT_COPY_DEPTH_LABEL)
                    .gpu_stage(GpuStage::BeforePrepass)
                    .in_shadow_views(),
            )
            .add_prism_render_system(mesh::mesh_copy_system());
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app
                .init_resource::<mesh::ExtractedGpuMeshes>()
                .add_systems(
                    prism_bevy_compat::schedule::ExtractSchedule,
                    mesh::extract_gpu_meshes,
                );
            render::build_render_app(render_app);
            if render_app
                .world()
                .contains_resource::<prism_bevy_compat::mesh_render::DrawFunctions<
                    prism_bevy_compat::mesh_render::Transparent3d,
                >>()
            {
                surface::build_render_app(render_app);
            }
        }
    }
}

type ConsumerItem<'a> = (
    Entity,
    &'a GpuInstances,
    Option<&'a InstancedMaterial>,
    Option<&'a GpuConsumer>,
);

type ConsumerChanged = Or<(Changed<GpuInstances>, Changed<InstancedMaterial>)>;

/// Mantém o [`GpuConsumer`] de cada [`GpuInstances`] atualizado.
fn sync_consumers(mut commands: Commands, q: Query<ConsumerItem, ConsumerChanged>) {
    for (e, inst, material, current) in &q {
        let stage = if material.is_some_and(InstancedMaterial::depth_passes) {
            GpuStage::BeforePrepass
        } else {
            GpuStage::AfterPrepass
        };
        let c = inst.consumer_at(stage);
        if current != Some(&c) {
            commands.entity(e).insert(c);
        }
    }
}

fn remove_consumer(remove: On<Remove<GpuInstances>>, mut commands: Commands) {
    if let Ok(mut e) = commands.get_entity(remove.entity) {
        e.try_remove::<GpuConsumer>();
    }
}

/// Os sistemas de cópia da contagem leem os buffers de contagem indireta dos seus desenhos (para
/// o grafo) e só rodam se houver algum: `count_depth` (`BeforePrepass`) para os com
/// [`InstancedMaterial`] que entram no prepass/sombras, `count` (`AfterPrepass`) para os outros.
fn sync_count_copy(
    q: Query<(&GpuInstances, Option<&InstancedMaterial>)>,
    registry: Option<ResMut<RenderSystemRegistry>>,
) {
    let Some(mut registry) = registry else { return };
    let mut late: Vec<(GpuResource, Access)> = Vec::new();
    let mut early: Vec<(GpuResource, Access)> = Vec::new();
    for (inst, material) in &q {
        let Some(id) = inst.count_buffer() else {
            continue;
        };
        let list = if material.is_some_and(InstancedMaterial::depth_passes) {
            &mut early
        } else {
            &mut late
        };
        let r = (GpuResource::Buffer(id), Access::Read);
        if !list.contains(&r) {
            list.push(r);
        }
    }
    for (label, reads) in [(COUNT_COPY_LABEL, late), (COUNT_COPY_DEPTH_LABEL, early)] {
        let Some(desc) = registry.get_mut(label) else {
            continue;
        };
        let enabled = !reads.is_empty();
        if desc.accesses != reads || desc.enabled != enabled {
            desc.accesses = reads;
            desc.enabled = enabled;
        }
    }
}

/// API de uso.
pub mod prelude {
    pub use crate::{
        DrawArgs, GpuInstanceMaterial, GpuInstances, GpuMesh, GpuMeshVertex, InstanceBlend,
        InstanceCount, InstanceLighting, InstanceTransform, InstancedMaterial,
        PrismInstancesPlugin, ShadowSlots,
    };
}
