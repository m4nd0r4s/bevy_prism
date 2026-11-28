//! Tipos de GPU do `prism_vfx` (módulo WESL `bevy_prism::vfx::types`).

use bevy::prelude::*;
use prism_gpu::gpu_type;

/// Uma partícula (layout fixo na v1, `docs/phase-5-design.md` §8.1 P7). Os atributos próprios
/// do efeito vão em `custom`. `life <= 0` = slot morto.
#[gpu_type(module = "bevy_prism::vfx::types", auto_pad)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Particle {
    /// Posição no mundo.
    pub pos: Vec3,
    /// Idade (s).
    pub age: f32,
    /// Velocidade (m/s); o `prism_vfx` integra `pos += vel * dt` depois do `update()`.
    pub vel: Vec3,
    /// Vida total (s); morre com `age >= life`.
    pub life: f32,
    /// Cor linear RGBA (vai para a instância desenhada).
    pub color: Vec4,
    /// Tamanho do billboard (m).
    pub size: f32,
    /// Livre para o efeito.
    pub custom: Vec4,
}

/// A parte "quente" de uma partícula, guardada à parte (estrutura de arrays em dois buffers):
/// o que a colisão e a ordenação leem, com o passo de 32 bytes.
#[gpu_type(module = "bevy_prism::vfx::types", auto_pad)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct ParticleCore {
    /// Posição no mundo.
    pub pos: Vec3,
    /// Idade (s).
    pub age: f32,
    /// Velocidade (m/s).
    pub vel: Vec3,
    /// Vida total (s); `<= 0` = slot morto.
    pub life: f32,
}

/// A parte "fria" de uma partícula: aparência e atributos do efeito. O `update` só a grava
/// quando ela muda.
#[gpu_type(module = "bevy_prism::vfx::types", auto_pad)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct ParticleLook {
    /// Cor linear RGBA.
    pub color: Vec4,
    /// Tamanho do billboard (m).
    pub size: f32,
    /// Livre para o efeito.
    pub custom: Vec4,
}

/// Chave de ordenação e índice da partícula (compactados juntos).
#[gpu_type(module = "bevy_prism::vfx::types")]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct KeyId {
    /// Chave (`!bits(distância)`: de trás para frente; mortas = `u32::MAX`).
    pub key: u32,
    /// Índice da partícula.
    pub id: u32,
}

/// Uniform do frame de um efeito (fase, nascimentos, emissor).
#[gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy, Default, Debug)]
pub struct VfxFrame {
    /// `GlobalTransform` do emissor.
    pub world_from_local: Mat4,
    /// Passo (s).
    pub dt: f32,
    /// Tempo (s).
    pub time: f32,
    /// Frame da simulação.
    pub frame: u32,
    /// 1 nascimento, 2 atualização, 3 eventos.
    pub phase: u32,
    /// Nascimentos neste dispatch (fase 1).
    pub spawn_n: u32,
    /// Semente do efeito.
    pub seed: u32,
    /// Filhos por evento de morte (fase 3).
    pub per_event: u32,
    /// Bits: 1 = grava eventos de morte; 2 = há kernel por câmera (flags e chaves vêm dele).
    pub flags: u32,
}

/// Uniform da colisão por câmera.
#[gpu_type(auto_pad, uniform)]
#[derive(Clone, Copy, Default, Debug)]
pub struct VfxCollideSettings {
    /// Passo (s), para a espessura.
    pub dt: f32,
    /// Fração da velocidade normal devolvida.
    pub bounce: f32,
    /// Fração da velocidade tangencial perdida.
    pub friction: f32,
    /// Altura do chão (só com `has_floor`).
    pub floor: f32,
    /// Espessura mínima (m) que ainda conta como "acabou de atravessar".
    pub thickness: f32,
    /// 1 se há chão.
    pub has_floor: u32,
}

/// Índices de `counters` (o buffer de contadores de um efeito).
pub mod counters {
    /// Slots mortos na lista `dead` (reconstruída pelo `update`).
    pub const DEAD: usize = 0;
    /// Slots disponíveis para os nascimentos deste frame.
    pub const AVAIL: usize = 1;
    /// Cursor dos nascimentos.
    pub const CURSOR: usize = 2;
    /// Eventos de morte gravados neste frame.
    pub const EVENTS: usize = 3;
    /// Cursor dos nascimentos por evento (sub-emissor).
    pub const EVENT_CURSOR: usize = 4;
    /// Partículas abaixo do chão visível depois da colisão (atravessaram).
    pub const TUNNEL: usize = 5;
    /// Vivas (cópia da contagem do `Compact`, com `with_stats`).
    pub const ALIVE: usize = 6;
    /// Inversões na ordem das chaves desenhadas (com `with_stats`).
    pub const INVERSIONS: usize = 7;
    /// Nascimentos desde o início (acumulado).
    pub const BORN: usize = 8;
    /// Mortes gravadas como eventos desde o início (acumulado; só com filhos).
    pub const DEATHS: usize = 9;
    /// Tamanho do buffer.
    pub const LEN: usize = 10;
}
