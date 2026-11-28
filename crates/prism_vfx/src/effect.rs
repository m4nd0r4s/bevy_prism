//! O componente [`ParticleEffect`], os buffers de um efeito e os sistemas que gravam o frame.

use std::any::TypeId;
use std::collections::VecDeque;
use std::marker::PhantomData;
use std::sync::Arc;

use bevy::asset::UntypedHandle;
use bevy::diagnostic::FrameCount;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use prism_compute::GpuCommandQueue;
use prism_compute::prelude::*;
use prism_gpu::prelude::*;
use prism_instances::{GpuInstances, InstanceTransform, InstancedMaterial};
use prism_material::SurfaceMaterial;
use prism_std::prelude::{ArgsFromCount, Compact, RadixSort, SortScratch};

use crate::kernels::{VfxBegin, VfxCollideKernel, VfxGather, VfxKeys, VfxSim, VfxSplit, VfxStats};
use crate::types::{
    KeyId, Particle, ParticleCore, ParticleLook, VfxCollideSettings, VfxFrame, counters as c,
};
use crate::{VfxCollide, VfxModule};

/// Ordem de desenho das partículas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VfxSort {
    /// Sem ordenar (aditivo, ou opaco).
    #[default]
    None,
    /// De trás para frente pela distância à câmera (`RadixSort` na GPU), para mistura alfa.
    BackToFront,
}

/// Resposta da colisão com a depth (`#[vfx(collide = Depth)]`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VfxCollision {
    /// Fração da velocidade normal devolvida no quique.
    pub bounce: f32,
    /// Fração da velocidade tangencial perdida no quique.
    pub friction: f32,
    /// Espessura mínima (m) atrás da superfície que ainda conta como "acabou de atravessar".
    pub thickness: f32,
    /// Altura do chão da cena: a partícula abaixo dele onde a depth não vê nada (fora da tela,
    /// atrás de um objeto) morre, e [`ParticleEffectStats::tunnel`] conta as que ficaram abaixo
    /// do chão visível.
    pub floor: Option<f32>,
}

impl Default for VfxCollision {
    fn default() -> Self {
        Self {
            bounce: 0.35,
            friction: 0.15,
            thickness: 0.3,
            floor: None,
        }
    }
}

/// Um `SurfaceMaterial` que desenha as partículas de um efeito: lê as instâncias
/// (`InstanceTransform`: posição + tamanho, cor) de um `#[storage(read)]` que o efeito liga.
///
/// ```ignore
/// #[derive(SurfaceMaterial, Asset, TypePath, Clone)]
/// #[material(shader = "materials/spark.wesl", blend = Additive, prepass = false, shadows = false)]
/// struct Spark { #[storage(read)] instances: GpuBuffer<InstanceTransform> }
/// impl VfxMaterial for Spark {
///     fn set_instances(&mut self, b: GpuBuffer<InstanceTransform>) { self.instances = b; }
/// }
/// ```
///
/// No WESL, `bevy_prism::vfx::draw::billboard(in, spark::instances[in.instance_index])` faz o
/// `vertex()`.
pub trait VfxMaterial: SurfaceMaterial {
    /// Liga o buffer de instâncias do efeito (chamado uma vez, quando o efeito é criado).
    fn set_instances(&mut self, instances: GpuBuffer<InstanceTransform>);
}

type Install = dyn Fn(&mut World, &GpuBuffer<InstanceTransform>) -> InstancedMaterial + Send + Sync;

/// Como desenhar as partículas de um efeito.
#[derive(Clone)]
pub struct VfxRender(Arc<Install>);

impl VfxRender {
    /// Billboards (o quad 1×1 virado para a câmera) com o material `material`, um asset **por
    /// efeito** (o efeito liga nele o próprio buffer de instâncias).
    pub fn billboard<M: VfxMaterial>(material: Handle<M>) -> Self {
        Self(Arc::new(move |world, draw| {
            if let Some(mut m) = world.resource_mut::<Assets<M>>().get_mut(&material) {
                m.set_instances(draw.clone());
            }
            InstancedMaterial::new(material.clone())
        }))
    }
}

impl std::fmt::Debug for VfxRender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("VfxRender")
    }
}

/// Um emissor de partículas de um tipo de efeito (`VfxModule`). O `Transform` da entidade é o
/// do emissor (`SpawnInput.origin`/`world_from_local`); as partículas vivem no mundo.
#[derive(Component, Clone, Debug)]
#[require(Transform)]
pub struct ParticleEffect {
    module: UntypedHandle,
    type_id: TypeId,
    /// Nascimentos por segundo.
    pub spawn_rate: f32,
    /// Nascimentos de uma vez, no primeiro frame (zerado depois).
    pub burst: u32,
    /// Sub-emissor: `(pai, n)` = `n` filhos por morte de uma partícula do pai.
    pub parent: Option<(Entity, u32)>,
    /// Desenho (sem ele, só a simulação).
    pub render: Option<VfxRender>,
    /// Ordem de desenho.
    pub sort: VfxSort,
    /// Resposta da colisão (só com `collide = Depth`).
    pub collision: VfxCollision,
    /// Lê contadores para a CPU todo frame ([`ParticleEffectStats`]).
    pub stats: bool,
    /// Semente das partículas.
    pub seed: u32,
}

impl ParticleEffect {
    /// Um emissor do efeito `module` (o tipo registrado com `add_vfx_module::<M>()`).
    pub fn new<M: VfxModule>(module: Handle<M>) -> Self {
        Self {
            module: module.untyped(),
            type_id: TypeId::of::<M>(),
            spawn_rate: 0.0,
            burst: 0,
            parent: None,
            render: None,
            sort: VfxSort::None,
            collision: VfxCollision::default(),
            stats: false,
            seed: 0x5eed_u32,
        }
    }

    /// Nascimentos por segundo.
    pub fn spawn_rate(mut self, per_second: f32) -> Self {
        self.spawn_rate = per_second;
        self
    }

    /// `n` nascimentos de uma vez.
    pub fn burst(mut self, n: u32) -> Self {
        self.burst = n;
        self
    }

    /// Sub-emissor: `n` partículas nascem onde cada partícula de `parent` morre, no mesmo frame
    /// (`SpawnInput.from_event`, `SpawnInput.parent`).
    pub fn on_death_of(mut self, parent: Entity, n: u32) -> Self {
        self.parent = Some((parent, n));
        self
    }

    /// Desenho.
    pub fn render(mut self, render: VfxRender) -> Self {
        self.render = Some(render);
        self
    }

    /// Ordem de desenho.
    pub fn sort(mut self, sort: VfxSort) -> Self {
        self.sort = sort;
        self
    }

    /// Resposta da colisão.
    pub fn collision(mut self, collision: VfxCollision) -> Self {
        self.collision = collision;
        self
    }

    /// Lê os contadores (vivas, inversões, atravessadas) para a CPU todo frame.
    pub fn with_stats(mut self) -> Self {
        self.stats = true;
        self
    }

    /// Semente.
    pub fn seed(mut self, seed: u32) -> Self {
        self.seed = seed;
        self
    }

    /// O asset do efeito.
    pub fn module(&self) -> &UntypedHandle {
        &self.module
    }
}

/// Contadores de um efeito lidos da GPU ([`ParticleEffect::with_stats`]), todos do mesmo frame.
#[derive(Component, Clone, Copy, Debug, Default)]
pub struct ParticleEffectStats {
    /// `FrameCount` do frame lido.
    pub frame: u32,
    /// Leituras recebidas.
    pub updates: u64,
    /// Partículas vivas (desenhadas).
    pub alive: u32,
    /// Inversões na ordem das chaves desenhadas (0 com `BackToFront`).
    pub inversions: u32,
    /// Partículas abaixo do chão visível depois da colisão (com `VfxCollision::floor`).
    pub tunnel: u32,
    /// Nascimentos desde o início.
    pub born: u32,
    /// Mortes gravadas como eventos de sub-emissor desde o início (só num efeito com filhos).
    pub deaths: u32,
}

/// Os buffers de GPU de um efeito (criados quando o efeito aparece). Os testes e exemplos podem
/// lê-los (por `CpuMirror`).
#[derive(Component, Clone)]
pub struct VfxBuffers {
    capacity: u32,
    particles: GpuBuffer<ParticleCore>,
    looks: GpuBuffer<ParticleLook>,
    iota: Option<GpuBuffer<u32>>,
    dead: GpuBuffer<u32>,
    counters: GpuBuffer<u32>,
    events: GpuBuffer<Particle>,
    dummy_particles: GpuBuffer<Particle>,
    dummy_counters: GpuBuffer<u32>,
    pairs: GpuBuffer<KeyId>,
    flags: GpuBuffer<u32>,
    alive: GpuBuffer<KeyId>,
    count: GpuBuffer<u32>,
    keys: GpuBuffer<u32>,
    vals: GpuBuffer<u32>,
    scratch: Option<SortScratch>,
    args: GpuBuffer<DispatchIndirectArgs>,
    event_args: GpuBuffer<DispatchIndirectArgs>,
    draw: GpuBuffer<InstanceTransform>,
    has_children: bool,
    has_view: bool,
    view_job: Option<Entity>,
    draw_entity: Option<Entity>,
}

impl VfxBuffers {
    /// Capacidade.
    pub fn capacity(&self) -> u32 {
        self.capacity
    }
    /// Posição, idade, velocidade e vida de cada slot (`life <= 0` = morto).
    pub fn particles(&self) -> &GpuBuffer<ParticleCore> {
        &self.particles
    }
    /// Cor, tamanho e `custom` de cada slot.
    pub fn looks(&self) -> &GpuBuffer<ParticleLook> {
        &self.looks
    }
    /// Contadores (índices em [`crate::types::counters`]).
    pub fn counters(&self) -> &GpuBuffer<u32> {
        &self.counters
    }
    /// Contagem de vivas do `Compact` (`[0]`), a do desenho.
    pub fn count(&self) -> &GpuBuffer<u32> {
        &self.count
    }
    /// Chaves na ordem desenhada (as `count` primeiras).
    pub fn keys(&self) -> &GpuBuffer<u32> {
        &self.keys
    }
    /// As instâncias desenhadas (as `count` primeiras).
    pub fn draw(&self) -> &GpuBuffer<InstanceTransform> {
        &self.draw
    }
    /// A entidade de desenho (`GpuInstances` + `InstancedMaterial`), se há [`VfxRender`].
    pub fn draw_entity(&self) -> Option<Entity> {
        self.draw_entity
    }
}

/// Estado da CPU de um efeito (acumulador da taxa e o histórico de nascimentos pedidos).
#[derive(Component, Default, Debug)]
pub struct VfxRuntime {
    acc: f32,
    frame: u32,
    /// `(FrameCount, nascimentos pedidos até ele)`, dos últimos frames.
    history: VecDeque<(u32, u64)>,
    total: u64,
}

impl ParticleEffect {
    pub(crate) fn is<M: 'static>(&self) -> bool {
        self.type_id == TypeId::of::<M>()
    }
}

/// Conjuntos de sistemas do `prism_vfx` (`PreUpdate`).
#[derive(SystemSet, Clone, Debug, PartialEq, Eq, Hash)]
pub enum VfxSystems {
    /// Cria os buffers dos efeitos novos.
    Init,
    /// Prepara os dispatches de cada efeito.
    Prepare,
    /// Grava os dispatches (todas as fases de todos os efeitos, na ordem).
    Record,
}

/// Marca de registro de um tipo de efeito.
#[derive(Resource)]
pub(crate) struct Registered<M>(PhantomData<fn() -> M>);

impl<M> Default for Registered<M> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

/// Handles dos módulos de efeito (mantidos carregados).
#[derive(Resource, Default)]
pub(crate) struct UserModules(pub Vec<UntypedHandle>);

type Recipe = Box<dyn FnOnce(&mut GpuCommands) + Send + Sync>;

/// Os dispatches do frame, por fase (todas as fases de todos os efeitos, nesta ordem).
#[derive(Resource, Default)]
pub(crate) struct Recipes {
    begin: Vec<Recipe>,
    spawn: Vec<Recipe>,
    update: Vec<Recipe>,
    events: Vec<Recipe>,
    post: Vec<Recipe>,
}

/// Quem é dono de quê, para limpar ao remover um efeito.
#[derive(Resource, Default)]
struct Owned(HashMap<Entity, Vec<Entity>>);

pub(crate) fn build(app: &mut App) {
    app.init_resource::<Recipes>()
        .init_resource::<UserModules>()
        .init_resource::<Owned>()
        .configure_sets(
            PreUpdate,
            (VfxSystems::Init, VfxSystems::Prepare, VfxSystems::Record).chain(),
        )
        .add_systems(
            PreUpdate,
            (
                link_parents.in_set(VfxSystems::Init).after(init_marker),
                init_marker.in_set(VfxSystems::Init),
                record.in_set(VfxSystems::Record),
                (read_stats, cleanup).after(VfxSystems::Record),
            ),
        );
}

/// Ponto de ordem: os `init::<M>` rodam antes dele.
fn init_marker() {}

pub(crate) fn add_systems<M: VfxModule>(app: &mut App) {
    app.add_systems(
        PreUpdate,
        (
            init::<M>.in_set(VfxSystems::Init).before(init_marker),
            prepare::<M>.in_set(VfxSystems::Prepare),
        ),
    );
}

/// Cria os buffers, o job por câmera e a entidade de desenho de cada efeito novo de tipo `M`.
fn init<M: VfxModule>(
    mut commands: Commands,
    mut gpu: GpuAssets,
    mut meshes: ResMut<Assets<Mesh>>,
    mut owned: ResMut<Owned>,
    effects: Query<(Entity, &ParticleEffect), Without<VfxBuffers>>,
) {
    for (entity, e) in &effects {
        if !e.is::<M>() {
            continue;
        }
        let info = M::info();
        let cap = info.capacity.max(1);
        let n = u64::from(cap);
        let collide = info.collide == VfxCollide::Depth;
        let sort = e.sort == VfxSort::BackToFront;
        let mut init_counters = vec![0u32; c::LEN];
        init_counters[c::DEAD] = cap;
        let mut b = VfxBuffers {
            capacity: cap,
            particles: gpu.buffer_uninit(n), // zerado pelo wgpu: life = 0 → todas mortas
            looks: gpu.buffer_uninit(n),
            // Sem kernel por câmera: o `Compact` junta os índices das vivas direto.
            iota: (!(collide || sort)).then(|| gpu.buffer((0..cap).collect())),
            dead: gpu.buffer((0..cap).collect()),
            counters: gpu.buffer(init_counters),
            events: gpu.buffer(vec![Particle::default()]),
            dummy_particles: gpu.buffer(vec![Particle::default()]),
            dummy_counters: gpu.buffer(vec![0u32; c::LEN]),
            pairs: gpu.buffer_uninit(if collide || sort { n } else { 1 }),
            flags: gpu.buffer_uninit(n),
            alive: gpu.buffer_uninit(if collide || sort { n } else { 1 }),
            count: gpu.buffer(vec![0u32]),
            keys: gpu.buffer_uninit(if collide || sort { n } else { 1 }),
            vals: gpu.buffer_uninit(n),
            scratch: sort.then(|| SortScratch::new(&mut gpu, n, true)),
            args: gpu.indirect_dispatch_args(DispatchIndirectArgs::new(0, 1, 1)),
            event_args: gpu.indirect_dispatch_args(DispatchIndirectArgs::new(0, 1, 1)),
            draw: gpu.buffer_uninit(n),
            has_children: false,
            has_view: collide || sort,
            view_job: None,
            draw_entity: None,
        };
        let mut children = Vec::new();
        if collide {
            let s = e.collision;
            let job = commands
                .spawn((
                    VfxCollideKernel {
                        particles: b.particles.clone(),
                        pairs: b.pairs.clone(),
                        flags: b.flags.clone(),
                        counters: b.counters.clone(),
                        settings: collide_settings(&s, 0.0),
                        view: ViewBinding,
                        depth: ViewBinding,
                        normal: ViewBinding,
                    },
                    Dispatch::per_element(&b.particles),
                    GpuStage::AfterPrepass,
                    Name::new(format!("prism_vfx: {} (colisão)", M::NAME)),
                ))
                .id();
            b.view_job = Some(job);
            children.push(job);
        } else if sort {
            let job = commands
                .spawn((
                    VfxKeys {
                        particles: b.particles.clone(),
                        pairs: b.pairs.clone(),
                        flags: b.flags.clone(),
                        view: ViewBinding,
                    },
                    Dispatch::per_element(&b.particles),
                    GpuStage::AfterPrepass,
                    Name::new(format!("prism_vfx: {} (chaves)", M::NAME)),
                ))
                .id();
            b.view_job = Some(job);
            children.push(job);
        }
        if let Some(render) = e.render.clone() {
            let quad = meshes.add(Rectangle::new(1.0, 1.0));
            let draw = b.draw.clone();
            let count = b.count.clone();
            let id = commands
                .spawn((
                    Mesh3d(quad),
                    GpuInstances::indirect_at(&draw, &count, 0),
                    Transform::IDENTITY,
                    Name::new(format!("prism_vfx: {} (desenho)", M::NAME)),
                ))
                .id();
            commands.queue(move |world: &mut World| {
                let material = (render.0)(world, &draw);
                if let Ok(mut ent) = world.get_entity_mut(id) {
                    ent.insert(material);
                }
            });
            b.draw_entity = Some(id);
            children.push(id);
        }
        owned.0.insert(entity, children);
        let mut ent = commands.entity(entity);
        if e.stats {
            ent.insert((CpuMirror::new(&b.counters), ParticleEffectStats::default()));
        }
        ent.insert((b, VfxRuntime::default()));
    }
}

fn collide_settings(s: &VfxCollision, dt: f32) -> VfxCollideSettings {
    let mut v = VfxCollideSettings::default();
    v.dt = dt;
    v.bounce = s.bounce;
    v.friction = s.friction;
    v.floor = s.floor.unwrap_or(0.0);
    v.thickness = s.thickness;
    v.has_floor = u32::from(s.floor.is_some());
    v
}

/// Um pai com filhos grava os eventos de morte: buffer de eventos da capacidade do pai.
fn link_parents(
    mut gpu: GpuAssets,
    children: Query<&ParticleEffect>,
    mut buffers: Query<&mut VfxBuffers>,
) {
    for e in &children {
        let Some((parent, _)) = e.parent else {
            continue;
        };
        let Ok(mut b) = buffers.get_mut(parent) else {
            continue;
        };
        if !b.has_children {
            b.has_children = true;
            b.events = gpu.buffer_uninit(u64::from(b.capacity));
        }
    }
}

/// Prepara os dispatches do frame dos efeitos de tipo `M`.
#[allow(clippy::too_many_arguments)]
fn prepare<M: VfxModule>(
    time: Res<Time>,
    frame_count: Res<FrameCount>,
    queue: Option<Res<GpuCommandQueue>>,
    modules: Res<Assets<M>>,
    mut recipes: ResMut<Recipes>,
    mut effects: Query<(
        Entity,
        &mut ParticleEffect,
        &VfxBuffers,
        &mut VfxRuntime,
        &GlobalTransform,
    )>,
    parents: Query<&VfxBuffers>,
    mut collide_jobs: Query<&mut VfxCollideKernel>,
) {
    // Comandos de frames anteriores ainda na fila (shaders carregando): não empilha outro.
    if queue.is_some_and(|q| !q.is_empty()) {
        return;
    }
    let dt = time.delta_secs().min(1.0 / 30.0);
    for (_, mut e, b, mut rt, xf) in &mut effects {
        if !e.is::<M>() {
            continue;
        }
        let Some(module) = modules.get(e.module.id().typed::<M>()) else {
            continue;
        };
        let params = module.params();
        // Sub-emissor: os buffers do pai.
        let parent = match e.parent {
            Some((p, n)) => match parents.get(p) {
                Ok(pb) if pb.has_children => Some((pb.events.clone(), pb.counters.clone(), n)),
                _ => continue,
            },
            None => None,
        };
        rt.frame += 1;
        rt.acc += e.spawn_rate.max(0.0) * dt;
        let mut spawn_n = rt.acc.floor() as u32;
        rt.acc -= spawn_n as f32;
        spawn_n += std::mem::take(&mut e.burst);
        rt.total += u64::from(spawn_n);
        let total = rt.total;
        rt.history.push_back((frame_count.0, total));
        if rt.history.len() > 240 {
            rt.history.pop_front();
        }
        if let Some(job) = b.view_job
            && let Ok(mut k) = collide_jobs.get_mut(job)
        {
            let s = collide_settings(&e.collision, dt);
            if k.settings.dt != s.dt || k.settings.bounce != s.bounce {
                k.settings = s;
            } else {
                k.bypass_change_detection().settings = s;
            }
        }
        let flags = u32::from(b.has_children) | (u32::from(b.has_view) << 1);
        let mut frame = VfxFrame::default();
        frame.world_from_local = xf.to_matrix();
        frame.dt = dt;
        frame.time = time.elapsed_secs();
        frame.frame = rt.frame;
        frame.phase = 2;
        frame.spawn_n = spawn_n;
        frame.seed = e.seed;
        frame.per_event = parent.as_ref().map_or(0, |p| p.2);
        frame.flags = flags;
        let (pe, pc) = parent
            .as_ref()
            .map_or((b.dummy_particles.clone(), b.dummy_counters.clone()), |p| {
                (p.0.clone(), p.1.clone())
            });
        let sim = VfxSim::<M> {
            particles: b.particles.clone(),
            looks: b.looks.clone(),
            dead: b.dead.clone(),
            counters: b.counters.clone(),
            events: b.events.clone(),
            parent_events: pe,
            parent_counters: pc.clone(),
            flags: b.flags.clone(),
            params,
            frame,
            _m: PhantomData,
        };
        let st = GpuStage::FrameStart;
        let counters = b.counters.clone();
        recipes.begin.push(Box::new(move |gpu| {
            gpu.dispatch(VfxBegin { counters }).threads(1).stage(st);
        }));
        if spawn_n > 0 {
            let mut k = sim.clone();
            k.frame.phase = 1;
            recipes.spawn.push(Box::new(move |gpu| {
                gpu.dispatch(k).threads(spawn_n).stage(st);
            }));
        }
        {
            let k = sim.clone();
            let particles = b.particles.clone();
            recipes.update.push(Box::new(move |gpu| {
                gpu.dispatch(k).per_element(&particles).stage(st);
            }));
        }
        if parent.is_some() {
            let mut k = sim.clone();
            k.frame.phase = 3;
            let args = b.event_args.clone();
            recipes.events.push(Box::new(move |gpu| {
                gpu.run(ArgsFromCount::new(&pc, &args, 256).count_index(c::EVENTS as u32))
                    .stage(st);
                gpu.dispatch(k).indirect(&args, 0).stage(st);
            }));
        }
        let b2 = b.clone();
        let stats = e.stats;
        recipes
            .post
            .push(Box::new(move |gpu| post(gpu, &b2, stats)));
    }
}

/// Vivas → (ordem) → instâncias.
fn post(gpu: &mut GpuCommands, b: &VfxBuffers, stats: bool) {
    let st = if b.has_view {
        GpuStage::AfterPrepass
    } else {
        GpuStage::FrameStart
    };
    if let Some(iota) = &b.iota {
        // Sem ordem: os índices das vivas vão direto para `vals`.
        gpu.run(Compact::new(iota, &b.flags, &b.vals, &b.count))
            .stage(st);
    } else {
        gpu.run(Compact::new(&b.pairs, &b.flags, &b.alive, &b.count))
            .stage(st);
        let split = VfxSplit {
            alive: b.alive.clone(),
            count: b.count.clone(),
            keys: b.keys.clone(),
            vals: b.vals.clone(),
        };
        gpu.dispatch(split).per_element(&b.keys).stage(st);
        if let Some(scratch) = &b.scratch {
            gpu.run(RadixSort::new(&b.keys, scratch).values(&b.vals))
                .stage(st);
        }
    }
    gpu.run(ArgsFromCount::new(&b.count, &b.args, 256))
        .stage(st);
    let gather = VfxGather {
        particles: b.particles.clone(),
        looks: b.looks.clone(),
        vals: b.vals.clone(),
        count: b.count.clone(),
        draw: b.draw.clone(),
    };
    gpu.dispatch(gather).indirect(&b.args, 0).stage(st);
    if stats {
        // Sem ordem, as "chaves" são os índices compactados (crescentes: 0 inversões).
        let keys = if b.iota.is_some() { &b.vals } else { &b.keys };
        let s = VfxStats {
            keys: keys.clone(),
            count: b.count.clone(),
            counters: b.counters.clone(),
        };
        gpu.dispatch(s).per_element(keys).stage(st);
    }
}

/// Grava todas as fases de todos os efeitos, na ordem: inícios, nascimentos, atualizações,
/// eventos (os filhos leem o que os pais gravaram neste frame) e o resto.
fn record(mut gpu: GpuCommands, mut recipes: ResMut<Recipes>) {
    let r = &mut *recipes;
    for list in [
        &mut r.begin,
        &mut r.spawn,
        &mut r.update,
        &mut r.events,
        &mut r.post,
    ] {
        for f in list.drain(..) {
            f(&mut gpu);
        }
    }
}

fn read_stats(mut q: Query<(&CpuMirror<u32>, &mut ParticleEffectStats), With<VfxBuffers>>) {
    for (m, mut s) in &mut q {
        if m.updates() == s.updates {
            continue;
        }
        let Some(v) = m.latest() else { continue };
        if v.len() < c::LEN {
            continue;
        }
        *s = ParticleEffectStats {
            frame: m.frame(),
            updates: m.updates(),
            alive: v[c::ALIVE],
            inversions: v[c::INVERSIONS],
            tunnel: v[c::TUNNEL],
            born: v[c::BORN],
            deaths: v[c::DEATHS],
        };
    }
}

fn cleanup(
    mut commands: Commands,
    mut removed: RemovedComponents<ParticleEffect>,
    mut owned: ResMut<Owned>,
) {
    for e in removed.read() {
        for child in owned.0.remove(&e).unwrap_or_default() {
            if let Ok(mut c) = commands.get_entity(child) {
                c.despawn();
            }
        }
    }
}

impl VfxRuntime {
    /// Nascimentos pedidos até o `FrameCount` `frame` (dos últimos 240 frames), para conferir
    /// contagens lidas por `CpuMirror` com o [`CpuMirror::frame`] delas.
    pub fn spawned_until(&self, frame: u32) -> Option<u64> {
        self.history
            .iter()
            .rev()
            .find(|(f, _)| *f <= frame)
            .map(|(_, t)| *t)
    }

    /// Nascimentos pedidos desde o início.
    pub fn spawned_total(&self) -> u64 {
        self.total
    }
}
