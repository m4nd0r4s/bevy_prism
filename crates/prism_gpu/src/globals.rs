//! `MaterialGlobals` (`docs/phase-3-design.md` §5.1): um `Resource` do usuário publicado na GPU
//! como **um** storage buffer partilhado, lido por materiais (`#[material(globals(G))]`) e
//! kernels (`#[kernel(globals(G))]`) a partir do módulo WESL `bevy_prism::globals::<nome>`.
//!
//! ```no_run
//! use bevy::prelude::*;
//! use prism_gpu::globals::{MaterialGlobals, MaterialGlobalsAppExt};
//!
//! #[derive(MaterialGlobals, Resource, Default, Clone)]
//! struct Weather { wind_dir: Vec2, wind_strength: f32 }
//!
//! fn main() {
//!     App::new().add_plugins(DefaultPlugins).add_material_globals::<Weather>();
//! }
//! ```
//!
//! O derive declara o struct GPU num módulo filho (`use super::*`): os tipos dos campos têm de
//! ser nomeáveis no módulo do tipo (o tipo não pode ser declarado dentro de uma função).
//!
//! ```wesl
//! import bevy_prism::globals::weather::weather;
//! // weather.wind_dir, weather.wind_strength
//! ```
//!
//! O módulo declara
//! `@group(constants::PRISM_GLOBALS_GROUP) @binding(constants::PRISM_GLOBAL_WEATHER) var<storage, read> weather: Weather;`
//! e quem liga o buffer (o `specialize` do material, o pipeline do kernel) põe os dois shader
//! defs `UInt`. O buffer é um `ShaderBuffer` num handle estável derivado do nome
//! ([`globals_handle`]), então materiais e kernels o ligam sem acesso ao `World`.
//!
//! O upload é feito no `PostUpdate` quando o recurso muda (`is_changed`, com comparação de bytes
//! para não reenviar à toa). `#[globals(immutable)]` envia uma vez e não observa mudanças.

use std::any::type_name;
use std::marker::PhantomData;

use bevy::asset::RenderAssetUsages;
use bevy::asset::uuid::Uuid;
use bevy::prelude::*;
use prism_bevy_compat::render::{BufferUsages, ShaderBuffer};
use prism_shader::{GeneratedModulesAppExt, ShaderDefVal};

use crate::{GpuBuffer, GpuLayout, GpuType};

pub use prism_macros::MaterialGlobals;

/// Shader def com o `@group` dos globals (`constants::PRISM_GLOBALS_GROUP`).
pub const GLOBALS_GROUP_DEF: &str = "PRISM_GLOBALS_GROUP";

/// Um recurso global publicado na GPU. Implementado por `#[derive(MaterialGlobals)]`, que gera o
/// struct GPU (`Gpu`, com o mesmo nome no WGSL e `auto_pad`) e [`MaterialGlobals::to_gpu`].
///
/// | Atributo | Efeito |
/// |---|---|
/// | `#[globals(name = "weather")]` | nome do módulo/variável (padrão: `snake_case` do tipo) |
/// | `#[globals(immutable)]` | envia uma vez (não observa mudanças do recurso) |
///
/// Todos os campos vão para a GPU e têm de ser `GpuLayout` (`f32`, `Vec2..4`, `u32`, ...).
pub trait MaterialGlobals: Resource + Clone + Default {
    /// Nome (`"weather"`): módulo `bevy_prism::globals::weather`, variável `weather`, def
    /// `PRISM_GLOBAL_WEATHER`.
    const NAME: &'static str;
    /// Envio único (sem observar mudanças).
    const IMMUTABLE: bool = false;
    /// Struct com o layout WGSL.
    type Gpu: GpuType;
    /// O valor na GPU.
    fn to_gpu(&self) -> Self::Gpu;
}

/// `bevy_prism::globals::<nome>`.
pub fn globals_module<G: MaterialGlobals>() -> String {
    format!("bevy_prism::globals::{}", G::NAME)
}

/// Nome do def com o slot do global (`PRISM_GLOBAL_WEATHER`).
pub fn globals_slot_def<G: MaterialGlobals>() -> String {
    format!("PRISM_GLOBAL_{}", G::NAME.to_ascii_uppercase())
}

/// Os dois defs `UInt` que ligam `G` em `@group(group) @binding(slot)`.
pub fn globals_shader_defs<G: MaterialGlobals>(group: u32, slot: u32) -> [ShaderDefVal; 2] {
    [
        ShaderDefVal::UInt(GLOBALS_GROUP_DEF.into(), group),
        ShaderDefVal::UInt(globals_slot_def::<G>().into(), slot),
    ]
}

/// Fonte WESL de `bevy_prism::globals::<nome>`.
pub fn globals_module_source<G: MaterialGlobals>() -> String {
    let mut defs = Vec::new();
    G::Gpu::collect_structs(&mut defs);
    let mut s = format!(
        "// Gerado pelo Prism a partir de `#[derive(MaterialGlobals)]` ({}). Não edite.\n",
        type_name::<G>()
    );
    for d in defs.iter().filter_map(|d| d.module.map(|m| (m, d.name))) {
        s.push_str(&format!("import {}::{};\n", d.0, d.1));
    }
    s.push('\n');
    for d in defs.iter().filter(|d| d.module.is_none()) {
        s.push_str(&d.source);
        s.push('\n');
    }
    s.push_str(&format!(
        "@group(constants::{GLOBALS_GROUP_DEF}) @binding(constants::{}) var<storage, read> {}: {};\n",
        globals_slot_def::<G>(),
        G::NAME,
        G::Gpu::wgsl_type(),
    ));
    s
}

/// Handle estável (UUID derivado do nome) do `ShaderBuffer` de `G`.
pub fn globals_handle<G: MaterialGlobals>() -> Handle<ShaderBuffer> {
    fn fnv(seed: u64, bytes: &[u8]) -> u64 {
        let mut h = seed;
        for b in bytes {
            h ^= *b as u64;
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h
    }
    let key = format!("prism_globals/{}", G::NAME);
    let hi = fnv(0xcbf2_9ce4_8422_2325, key.as_bytes());
    let lo = fnv(0x474c_4f42_414c_5321, key.as_bytes());
    Handle::Uuid(
        Uuid::from_u128(((hi as u128) << 64) | lo as u128),
        PhantomData,
    )
}

/// O buffer de `G` (um `ShaderBuffer` com um elemento `G::Gpu`).
#[derive(Resource)]
pub struct GlobalsBuffer<G: MaterialGlobals> {
    /// O buffer (handle estável, [`globals_handle`]).
    pub buffer: GpuBuffer<G::Gpu>,
}

/// Bytes enviados por último (para não reenviar valores iguais).
#[derive(Resource)]
struct GlobalsSent<G: MaterialGlobals> {
    bytes: Vec<u8>,
    _m: PhantomData<fn() -> G>,
}

fn shader_buffer<G: MaterialGlobals>(value: &G) -> ShaderBuffer {
    let mut sb = ShaderBuffer::new(vec![value.to_gpu()], RenderAssetUsages::default());
    sb.buffer_usage = BufferUsages::STORAGE | BufferUsages::COPY_DST;
    sb.label = format!("prism_globals_{}", G::NAME).into();
    sb
}

/// Extensão do [`App`] para publicar [`MaterialGlobals`].
pub trait MaterialGlobalsAppExt {
    /// Insere `G::default()` (se faltar), cria o buffer, registra o módulo
    /// `bevy_prism::globals::<nome>` e o sistema de upload. Idempotente. Sem render
    /// (`Assets<ShaderBuffer>`), só insere o recurso.
    fn add_material_globals<G: MaterialGlobals>(&mut self) -> &mut Self;
}

impl MaterialGlobalsAppExt for App {
    fn add_material_globals<G: MaterialGlobals>(&mut self) -> &mut Self {
        if self.world().contains_resource::<GlobalsBuffer<G>>() {
            return self;
        }
        if !self.world().contains_resource::<G>() {
            self.insert_resource(G::default());
        }
        if !self.world().contains_resource::<Assets<ShaderBuffer>>()
            || !self.world().contains_resource::<Assets<Shader>>()
        {
            return self;
        }
        let handle = globals_handle::<G>();
        let value = self.world().resource::<G>().clone();
        let sb = shader_buffer(&value);
        let bytes = bytemuck::bytes_of(&value.to_gpu()).to_vec();
        self.world_mut()
            .resource_mut::<Assets<ShaderBuffer>>()
            .insert(handle.id(), sb)
            .unwrap_or_else(|e| panic!("MaterialGlobals `{}`: {e}", G::NAME));
        self.insert_resource(GlobalsBuffer::<G> {
            buffer: GpuBuffer::from_handle(handle),
        })
        .insert_resource(GlobalsSent::<G> {
            bytes,
            _m: PhantomData,
        })
        .register_wesl_module(&globals_module::<G>(), globals_module_source::<G>());
        if !G::IMMUTABLE {
            self.add_systems(PostUpdate, upload_globals::<G>);
        }
        self
    }
}

/// Copia `G` para o buffer quando o recurso muda (e os bytes também).
fn upload_globals<G: MaterialGlobals>(
    value: Res<G>,
    mut sent: ResMut<GlobalsSent<G>>,
    mut buffers: ResMut<Assets<ShaderBuffer>>,
) {
    if !value.is_changed() {
        return;
    }
    let gpu = value.to_gpu();
    let bytes = bytemuck::bytes_of(&gpu);
    if sent.bytes == bytes {
        return;
    }
    sent.bytes = bytes.to_vec();
    let handle = globals_handle::<G>();
    let written = buffers
        .get_mut(handle.id())
        .and_then(|mut sb| {
            let slot = sb.cast_slice_mut::<G::Gpu>()?.first_mut()?;
            *slot = gpu;
            Some(())
        })
        .is_some();
    if !written {
        let _ = buffers.insert(handle.id(), shader_buffer(&*value));
    }
}
