//! Readback tipado sobre o `Readback` do Bevy (spike E, fase-0 §3.4).
//!
//! - `commands.readback(&buf).once()` / `.every_frame()` cria uma entidade de readback; os dados
//!   chegam como o evento de entidade [`GpuRead<T>`].
//! - [`CpuMirror<T>`] é um componente que mantém a cópia mais recente do buffer.
//!
//! ⚠️ A latência é de 2 frames com pipelined rendering (1 sem). O `Readback` do Bevy 0.20 **não**
//! sobrevive a um recover do device (fase-0 §3.4, regra 5); um readback próprio tolerante a
//! recovery fica para depois.

use std::any::TypeId;
use std::marker::PhantomData;

use bevy::ecs::lifecycle::HookContext;
use bevy::ecs::world::DeferredWorld;
use bevy::platform::collections::HashSet;
use bevy::prelude::*;
use prism_bevy_compat::readback::{Readback, ReadbackComplete, ReadbackOnce};

use crate::{GpuBuffer, GpuType};

/// Latência do readback em frames do main world (2 com pipelined rendering, 1 sem).
///
/// Definido pelo [`PrismGpuPlugin`](crate::PrismGpuPlugin) em `finish`.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadbackLatency(pub u32);

impl Default for ReadbackLatency {
    fn default() -> Self {
        Self(2)
    }
}

/// Evento de entidade com o conteúdo de um [`GpuBuffer<T>`] lido da GPU.
///
/// Disparado na entidade criada por `commands.readback(&buf)`. Observe-o com
/// `.observe(|ev: On<GpuRead<T>>| ..)`.
#[derive(EntityEvent, Debug)]
pub struct GpuRead<T: GpuType> {
    /// Entidade de readback.
    pub entity: Entity,
    data: Vec<T>,
    /// Quantos frames do main world se passaram desde que a GPU produziu os dados (estimativa:
    /// [`ReadbackLatency`]).
    pub frame_age: u32,
}

impl<T: GpuType> GpuRead<T> {
    /// Os elementos lidos.
    pub fn data(&self) -> &[T] {
        &self.data
    }

    /// Consome o evento e devolve os elementos.
    pub fn into_data(self) -> Vec<T> {
        self.data
    }
}

/// Copia os bytes para um `Vec<T>` alinhado (o `Vec<u8>` do Bevy não garante o alinhamento de
/// `T`). Bytes que sobram no fim (menos que `T::SIZE`) são ignorados.
fn bytes_to_vec<T: GpuType>(bytes: &[u8]) -> Vec<T> {
    let n = bytes.len() / size_of::<T>();
    let mut out = vec![<T as bytemuck::Zeroable>::zeroed(); n];
    bytemuck::cast_slice_mut::<T, u8>(&mut out).copy_from_slice(&bytes[..n * size_of::<T>()]);
    out
}

/// Marca uma entidade de readback criada por [`GpuReadbackCommandsExt::readback`].
#[derive(Component)]
struct ReadbackTarget<T: GpuType> {
    once: bool,
    _m: PhantomData<fn() -> T>,
}

/// Tipos `T` para os quais o observer global de readback já foi registrado.
#[derive(Resource, Default)]
struct RegisteredReadbacks(HashSet<(TypeId, bool)>);

/// Registra (uma vez por tipo) um observer global que traduz `ReadbackComplete` em algo tipado.
fn ensure_observer<T: GpuType>(commands: &mut Commands, mirror: bool) {
    commands.queue(move |world: &mut World| {
        let mut reg = world.get_resource_or_init::<RegisteredReadbacks>();
        if !reg.0.insert((TypeId::of::<T>(), mirror)) {
            return;
        }
        if mirror {
            world.add_observer(update_mirror::<T>);
        } else {
            world.add_observer(forward_read::<T>);
        }
    });
}

fn forward_read<T: GpuType>(
    ev: On<ReadbackComplete>,
    targets: Query<&ReadbackTarget<T>>,
    latency: Option<Res<ReadbackLatency>>,
    mut commands: Commands,
) {
    let entity = ev.event().entity;
    let Ok(target) = targets.get(entity) else {
        return;
    };
    let frame_age = latency.map_or(ReadbackLatency::default().0, |l| l.0);
    commands.trigger(GpuRead::<T> {
        entity,
        data: bytes_to_vec::<T>(&ev.event().data),
        frame_age,
    });
    if target.once {
        commands.entity(entity).despawn();
    }
}

/// Construtor devolvido por [`GpuReadbackCommandsExt::readback`].
pub struct ReadbackBuilder<'w, 's, 'a, T: GpuType> {
    commands: &'a mut Commands<'w, 's>,
    buffer: GpuBuffer<T>,
}

impl<'w, 's, 'a, T: GpuType> ReadbackBuilder<'w, 's, 'a, T> {
    /// Lê o buffer uma vez. A entidade é despawnada depois de disparar o [`GpuRead<T>`].
    pub fn once(self) -> EntityCommands<'a> {
        ensure_observer::<T>(self.commands, false);
        self.commands.spawn((
            ReadbackOnce::buffer(self.buffer.into_handle()),
            ReadbackTarget::<T> {
                once: true,
                _m: PhantomData,
            },
        ))
    }

    /// Lê o buffer todo frame, até a entidade ser despawnada.
    pub fn every_frame(self) -> EntityCommands<'a> {
        ensure_observer::<T>(self.commands, false);
        self.commands.spawn((
            Readback::buffer(self.buffer.into_handle()),
            ReadbackTarget::<T> {
                once: false,
                _m: PhantomData,
            },
        ))
    }
}

/// Extensão de [`Commands`] para ler buffers de volta da GPU.
pub trait GpuReadbackCommandsExt<'w, 's> {
    /// Começa um readback de `buffer`; termine com `.once()` ou `.every_frame()` e observe
    /// [`GpuRead<T>`] na entidade devolvida.
    ///
    /// ```no_run
    /// # use bevy::prelude::*;
    /// # use prism_gpu::*;
    /// fn read(mut commands: Commands, buf: Res<MyBuf>) {
    ///     commands.readback(&buf.0).once().observe(|ev: On<GpuRead<u32>>| {
    ///         info!("contador = {} ({} frames atrás)", ev.data()[0], ev.frame_age);
    ///     });
    /// }
    /// # #[derive(Resource)] struct MyBuf(GpuBuffer<u32>);
    /// ```
    fn readback<'a, T: GpuType>(
        &'a mut self,
        buffer: &GpuBuffer<T>,
    ) -> ReadbackBuilder<'w, 's, 'a, T>;
}

impl<'w, 's> GpuReadbackCommandsExt<'w, 's> for Commands<'w, 's> {
    fn readback<'a, T: GpuType>(
        &'a mut self,
        buffer: &GpuBuffer<T>,
    ) -> ReadbackBuilder<'w, 's, 'a, T> {
        ReadbackBuilder {
            commands: self,
            buffer: buffer.clone(),
        }
    }
}

/// Componente que mantém uma cópia na CPU, atualizada todo frame, do conteúdo de um
/// [`GpuBuffer<T>`].
///
/// Ao ser inserido, adiciona um `Readback` contínuo à mesma entidade; ao ser removido, remove-o.
///
/// ```no_run
/// # use bevy::prelude::*;
/// # use prism_gpu::*;
/// fn setup(mut commands: Commands, mut gpu: GpuAssets) {
///     let count = gpu.counter();
///     commands.spawn(CpuMirror::new(&count));
/// }
/// fn show(q: Query<&CpuMirror<u32>>) {
///     for m in &q {
///         if let Some(v) = m.latest() {
///             info!("contador = {} (idade {} frames)", v[0], m.frame_age());
///         }
///     }
/// }
/// ```
#[derive(Component)]
#[component(on_insert, on_remove)]
pub struct CpuMirror<T: GpuType> {
    buffer: GpuBuffer<T>,
    latest: Option<Vec<T>>,
    frame_age: u32,
    updates: u64,
}

impl<T: GpuType> CpuMirror<T> {
    /// Espelho de `buffer` (ainda sem dados).
    pub fn new(buffer: &GpuBuffer<T>) -> Self {
        Self {
            buffer: buffer.clone(),
            latest: None,
            frame_age: 0,
            updates: 0,
        }
    }

    /// O buffer espelhado.
    pub fn buffer(&self) -> &GpuBuffer<T> {
        &self.buffer
    }

    /// O conteúdo mais recente recebido, se já chegou algum.
    pub fn latest(&self) -> Option<&[T]> {
        self.latest.as_deref()
    }

    /// Idade, em frames do main world, dos dados de [`Self::latest`] quando chegaram (estimativa:
    /// [`ReadbackLatency`]).
    pub fn frame_age(&self) -> u32 {
        self.frame_age
    }

    /// Quantas atualizações já chegaram.
    pub fn updates(&self) -> u64 {
        self.updates
    }

    fn on_insert(mut world: DeferredWorld, ctx: HookContext) {
        let Some(handle) = world
            .get::<Self>(ctx.entity)
            .map(|m| m.buffer.handle().clone())
        else {
            return;
        };
        let mut commands = world.commands();
        ensure_observer::<T>(&mut commands, true);
        commands.entity(ctx.entity).insert(Readback::buffer(handle));
    }

    fn on_remove(mut world: DeferredWorld, ctx: HookContext) {
        if let Ok(mut e) = world.commands().get_entity(ctx.entity) {
            e.try_remove::<Readback>();
        }
    }
}

fn update_mirror<T: GpuType>(
    ev: On<ReadbackComplete>,
    mut mirrors: Query<&mut CpuMirror<T>>,
    latency: Option<Res<ReadbackLatency>>,
) {
    let Ok(mut m) = mirrors.get_mut(ev.event().entity) else {
        return;
    };
    let data = &ev.event().data;
    let n = data.len() / size_of::<T>();
    let latest = m.latest.get_or_insert_with(Vec::new);
    latest.resize(n, <T as bytemuck::Zeroable>::zeroed());
    bytemuck::cast_slice_mut::<T, u8>(latest).copy_from_slice(&data[..n * size_of::<T>()]);
    m.frame_age = latency.map_or(ReadbackLatency::default().0, |l| l.0);
    m.updates += 1;
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::math::Vec4;

    #[test]
    fn bytes_to_vec_is_aligned_and_truncates() {
        let src = [Vec4::new(1.0, 2.0, 3.0, 4.0), Vec4::new(5.0, 6.0, 7.0, 8.0)];
        let mut bytes = vec![0u8; 1];
        bytes.extend_from_slice(bytemuck::cast_slice(&src));
        bytes.push(9);
        // Começa num offset ímpar para forçar desalinhamento.
        let v: Vec<Vec4> = bytes_to_vec(&bytes[1..]);
        assert_eq!(v, src);
    }
}
