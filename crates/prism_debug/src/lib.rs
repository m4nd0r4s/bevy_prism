//! Debug nos shaders (Fase 4, `docs/phase-4-design.md` §4): o módulo WESL `bevy_prism::debug`
//! (`debug::watch_*`, `is_selected`, `select_thread`), o buffer de debug, os inspetores de
//! pixel e de thread, os modos de visualização e o detector de NaN/Inf.
//!
//! Tudo o que custa GPU fica atrás da feature `debug` (opt-in, decisão P3): sem ela não há
//! binding, def nem variante, e o módulo WESL continua importável com funções no-op.
//!
//! | Peça | Onde |
//! |---|---|
//! | módulo `bevy_prism::debug` | [`DEBUG_WESL`], registrado por [`install`] |
//! | módulo `bevy_prism::debug_surface` (templates) | [`DEBUG_SURFACE_WESL`], registrado pelo `prism_material` |
//! | binding nos materiais | `@group(3) @binding(127)`, só fragment ([`MATERIAL_DEBUG_BINDING`]) |
//! | binding nos kernels | `@group(3) @binding(0)`, só no job escolhido ([`KERNEL_DEBUG_GROUP`]) |
//! | variante de debug dos materiais | [`DebugKey`] na chave do pipeline, defs de [`material_defs`] |
//! | seleção | [`DebugSelection`] e [`DebugSettings`] (recursos) |
//! | leitura | [`DebugReports`] (pixel, thread, NaN) |
//!
//! ```no_run
//! # use bevy::prelude::*;
//! # use prism_debug::*;
//! # fn f(mut commands: Commands, camera: Entity, job: Entity) {
//! commands.insert_resource(DebugSelection::Pixel { camera, pos: UVec2::new(640, 360) });
//! commands.insert_resource(DebugSelection::Thread { job, gid: UVec3::new(10, 0, 0) });
//! commands.entity(job).insert(DebugWatch::labels(["velocity", "dist"]).log());
//! # }
//! ```

#![warn(missing_docs)]

#[cfg(feature = "debug")]
mod buffer;
pub mod complexity;
pub mod layout;
pub mod pixel;
pub mod thread;
pub mod view_modes;
pub mod watch;

use std::sync::atomic::{AtomicU32, Ordering};

use bevy::asset::uuid::Uuid;
use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use prism_bevy_compat::render::ShaderBuffer;
use prism_shader::{GeneratedModulesAppExt, ShaderDefVal};

pub use pixel::{PixelRecord, PixelReport, RecordPass, SurfaceInputValues, SurfaceValues};
pub use thread::{ThreadBinding, ThreadReport};
pub use view_modes::{DebugView, NanReport};
pub use watch::{DebugWatch, WatchValue};

/// `true` com a feature `debug`.
pub const ENABLED: bool = cfg!(feature = "debug");

/// Caminho do módulo WESL do usuário.
pub const DEBUG_MODULE: &str = "bevy_prism::debug";
/// Fonte de `bevy_prism::debug`.
pub const DEBUG_WESL: &str = include_str!("wesl/debug.wesl");
/// Caminho do módulo WESL dos templates de fragment.
pub const DEBUG_SURFACE_MODULE: &str = "bevy_prism::debug_surface";
/// Fonte de `bevy_prism::debug_surface` (importa `bevy_prism::surface`).
pub const DEBUG_SURFACE_WESL: &str = include_str!("wesl/debug_surface.wesl");

/// `@group` do binding de debug nos materiais (o grupo do material no Bevy 0.20).
pub const MATERIAL_DEBUG_GROUP: u32 = 3;
/// `@binding` do buffer de debug nos materiais (fora das faixas do usuário 0–99, instâncias 100
/// e globals 110–125).
pub const MATERIAL_DEBUG_BINDING: u32 = 127;
/// `@group` do buffer de debug nos kernels (0 = kernel, 1 = views; o 2 fica livre).
pub const KERNEL_DEBUG_GROUP: u32 = 3;
/// `@binding` do buffer de debug nos kernels.
pub const KERNEL_DEBUG_BINDING: u32 = 0;

/// Bit 0: variante ligada; bits 8..16: [`DebugView`]; bits 16..32: época da tabela de
/// complexidade ([`complexity`]), que força a re-especialização quando um tamanho novo é medido.
static DEBUG_STATE: AtomicU32 = AtomicU32::new(0);

/// A parte de debug da chave do pipeline de um material (lida no `bind_group_data()`).
/// Sem a feature `debug` é um tipo vazio: a chave não muda.
#[cfg(feature = "debug")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DebugKey {
    on: bool,
    view: u8,
    epoch: u16,
}

/// A parte de debug da chave do pipeline de um material (lida no `bind_group_data()`).
/// Sem a feature `debug` é um tipo vazio: a chave não muda.
#[cfg(not(feature = "debug"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DebugKey;

impl DebugKey {
    /// O estado global atual (sem a feature: desligado).
    pub fn current() -> Self {
        #[cfg(feature = "debug")]
        {
            let s = DEBUG_STATE.load(Ordering::Relaxed);
            let view = (s >> 8) as u8;
            Self {
                on: s & 1 != 0,
                view,
                // A época só entra na chave no modo `Complexity` (os outros não re-especializam).
                epoch: if view == DebugView::Complexity as u8 {
                    (s >> 16) as u16
                } else {
                    0
                },
            }
        }
        #[cfg(not(feature = "debug"))]
        {
            Self
        }
    }

    /// Variante de debug ligada?
    pub fn is_on(&self) -> bool {
        #[cfg(feature = "debug")]
        {
            self.on
        }
        #[cfg(not(feature = "debug"))]
        {
            false
        }
    }

    /// Modo de visualização da variante.
    pub fn view(&self) -> DebugView {
        #[cfg(feature = "debug")]
        {
            DebugView::from_u8(self.view).unwrap_or_default()
        }
        #[cfg(not(feature = "debug"))]
        {
            DebugView::Lit
        }
    }
}

/// O estado global da variante de debug dos materiais (para testes e o inspector).
pub fn debug_state() -> (bool, DebugView) {
    let s = DEBUG_STATE.load(Ordering::Relaxed);
    (
        s & 1 != 0,
        DebugView::from_u8((s >> 8) as u8).unwrap_or_default(),
    )
}

#[cfg(feature = "debug")]
fn set_debug_state(on: bool, view: DebugView) -> bool {
    let old = DEBUG_STATE.load(Ordering::Relaxed);
    let s = u32::from(on) | ((view as u32) << 8) | (old & 0xffff_0000);
    DEBUG_STATE.swap(s, Ordering::Relaxed) != s
}

/// Avança a época da tabela de complexidade e toca os materiais (re-especializam com os
/// tamanhos novos). Só no modo `Complexity`.
#[cfg(feature = "debug")]
pub fn refresh_complexity(world: &mut World) {
    let s = DEBUG_STATE.load(Ordering::Relaxed);
    if ((s >> 8) & 0xff) as u8 != DebugView::Complexity as u8 {
        return;
    }
    let epoch = ((s >> 16) as u16).wrapping_add(1);
    DEBUG_STATE.store((s & 0xffff) | (u32::from(epoch) << 16), Ordering::Relaxed);
    let touches = world
        .get_resource::<DebugTouch>()
        .map(|t| t.0.clone())
        .unwrap_or_default();
    for t in touches {
        t(world);
    }
}

/// Escolhe `A` sem a feature `debug` e `B` com ela (o derive gera os dois structs de bind
/// group e usa este alias: só com a feature o layout do material tem o binding 127).
pub type Pick<A, B> = <(A, B) as Choose>::Out;

/// Implementação de [`Pick`].
pub trait Choose {
    /// O escolhido.
    type Out;
}

impl<A, B> Choose for (A, B) {
    #[cfg(feature = "debug")]
    type Out = B;
    #[cfg(not(feature = "debug"))]
    type Out = A;
}

/// Id estável de um nome (FNV-1a 32 bits, nunca 0): o id de material dos registros e do modo
/// `MaterialId`.
pub fn name_id(name: &str) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in name.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    h.max(1)
}

/// Defs do fragment do main pass (e do G-buffer do deferred) de um material na variante de
/// debug: `PRISM_DEBUG`, grupo/binding, o modo e os ids. Vazio com a variante desligada.
pub fn material_defs(key: &DebugKey, material: &str, variant: u32) -> Vec<ShaderDefVal> {
    if !key.is_on() {
        return Vec::new();
    }
    vec![
        ShaderDefVal::Bool("PRISM_DEBUG".into(), true),
        ShaderDefVal::UInt("PRISM_DEBUG_GROUP".into(), MATERIAL_DEBUG_GROUP),
        ShaderDefVal::UInt("PRISM_DEBUG_BINDING".into(), MATERIAL_DEBUG_BINDING),
        ShaderDefVal::UInt("PRISM_DEBUG_VIEW".into(), key.view() as u32),
        ShaderDefVal::UInt("PRISM_DEBUG_MATERIAL".into(), name_id(material)),
        ShaderDefVal::UInt("PRISM_DEBUG_VARIANT".into(), variant),
        // Preenchido pelo `specialize_debug` do `prism_material` no modo `Complexity`.
        ShaderDefVal::UInt(complexity::DEF.into(), 0),
    ]
}

/// Defs de um kernel em debug (só o job escolhido).
pub fn kernel_defs() -> Vec<ShaderDefVal> {
    vec![
        ShaderDefVal::Bool("PRISM_DEBUG".into(), true),
        ShaderDefVal::UInt("PRISM_DEBUG_GROUP".into(), KERNEL_DEBUG_GROUP),
        ShaderDefVal::UInt("PRISM_DEBUG_BINDING".into(), KERNEL_DEBUG_BINDING),
    ]
}

/// Handle estável do `ShaderBuffer` de debug (os materiais o ligam sem acesso ao `World`).
pub fn debug_buffer_handle() -> Handle<ShaderBuffer> {
    Handle::Uuid(
        Uuid::from_u128(0x5052_4953_4d5f_4442_4700_0000_0000_0001),
        std::marker::PhantomData,
    )
}

/// Palavra de 32 bits dos espelhos internos do debug (`CpuMirror<DebugWord>`): um tipo próprio
/// para os espelhos do Prism não aparecerem nas consultas `CpuMirror<u32>` do usuário.
#[derive(prism_gpu::GpuType, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(C)]
pub struct DebugWord {
    /// O valor.
    pub w: u32,
}

/// As palavras de um espelho interno como `u32`.
pub fn words(v: &[DebugWord]) -> &[u32] {
    bytemuck::cast_slice(v)
}

/// O que o inspetor está olhando.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub enum DebugSelection {
    /// Nada.
    #[default]
    None,
    /// Um pixel (físico, no alvo) de uma câmera: liga a variante de debug dos materiais.
    Pixel {
        /// A câmera.
        camera: Entity,
        /// O pixel.
        pos: UVec2,
    },
    /// Uma thread (`global_invocation_id`) de um job: só esse job roda a variante de debug.
    Thread {
        /// O job (`ComputeJob` ou kernel tipado).
        job: Entity,
        /// A thread.
        gid: UVec3,
    },
}

/// Modo de visualização e detector de NaN.
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct DebugSettings {
    /// Modo dos materiais Prism.
    pub view: DebugView,
    /// Conta fragmentos com NaN/Inf (F6); o modo [`DebugView::NanInf`] liga isto sozinho.
    pub nan_detector: bool,
    /// Mantém a variante de debug ligada mesmo sem seleção (pre-warm, testes de `watch`).
    pub keep_variant: bool,
    /// Câmera do `F7` (selecionar o primeiro NaN); sem ela, a do pixel escolhido.
    pub camera: Option<Entity>,
}

impl DebugSettings {
    /// A variante de debug dos materiais precisa estar ligada?
    pub fn variant_needed(&self, sel: &DebugSelection) -> bool {
        self.keep_variant
            || self.nan_detector
            || self.view != DebugView::Lit
            || matches!(sel, DebugSelection::Pixel { .. })
    }
}

/// As últimas leituras do buffer de debug (só com a feature `debug`).
#[derive(Resource, Clone, Debug, Default)]
pub struct DebugReports {
    /// Inspetor de pixel.
    pub pixel: Option<PixelReport>,
    /// Inspetor de thread.
    pub thread: Option<ThreadReport>,
    /// Detector de NaN/Inf.
    pub nan: Option<NanReport>,
    /// Bindings da thread escolhida, lidos pelo `prism_compute` (copiados no próximo
    /// [`ThreadReport`]).
    pub thread_bindings: Vec<ThreadBinding>,
    /// Leituras decodificadas até agora.
    pub updates: u64,
}

/// Id → nome dos materiais (para os registros e o NaN).
#[derive(Resource, Clone, Debug, Default)]
pub struct DebugMaterialNames(HashMap<u32, String>);

impl DebugMaterialNames {
    /// Registra `name` (o id é [`name_id`]).
    pub fn insert(&mut self, name: &str) -> u32 {
        let id = name_id(name);
        self.0.insert(id, name.to_string());
        id
    }

    /// Nome do id.
    pub fn get(&self, id: u32) -> Option<&str> {
        self.0.get(&id).map(String::as_str)
    }
}

/// Funções que "tocam" (`AssetMut::into_inner`) os assets de um tipo de material, para o Bevy
/// reler o `bind_group_data()` (com a [`DebugKey`] nova) e re-especializar.
#[derive(Resource, Default)]
pub struct DebugTouch(Vec<fn(&mut World)>);

/// Mudanças de debug pedidas por teclas, pelo inspector (Leva 4) ou por testes.
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub enum DebugCommand {
    /// Troca o modo de visualização.
    ViewMode(DebugView),
    /// Liga/desliga o detector de NaN/Inf.
    NanDetector(bool),
    /// Seleciona no inspetor de pixel o primeiro pixel com NaN da última leitura.
    SelectFirstNan,
    /// Seleciona um pixel.
    SelectPixel {
        /// Câmera.
        camera: Entity,
        /// Pixel físico.
        pos: UVec2,
    },
    /// Seleciona uma thread de um job.
    SelectThread {
        /// Job.
        job: Entity,
        /// Thread.
        gid: UVec3,
    },
    /// Limpa a seleção.
    ClearSelection,
}

/// Presente: o `F5` é tratado por outra crate (o inspector, que cicla também os modos do
/// overlay do `bevy_dev_tools`), não pelo `prism_debug`.
#[derive(Resource, Clone, Copy, Debug, Default)]
pub struct ExternalViewCycle;

/// Registra o tipo de material `name` no debug: o nome do id e a função que toca os assets.
/// Idempotente por nome. Chamado pelo `add_surface_material`.
pub fn register_material(app: &mut App, name: &str, touch: fn(&mut World)) {
    register_touch(app, touch);
    app.world_mut()
        .resource_mut::<DebugMaterialNames>()
        .insert(name);
}

/// Registra só a função que toca os assets de um tipo de material (o material dinâmico registra
/// os nomes quando cada definição aparece).
pub fn register_touch(app: &mut App, touch: fn(&mut World)) {
    install(app);
    let mut t = app.world_mut().resource_mut::<DebugTouch>();
    if !t.0.iter().any(|f| std::ptr::fn_addr_eq(*f, touch)) {
        t.0.push(touch);
    }
}

/// Instala o debug no app (idempotente): o módulo WESL `bevy_prism::debug` sempre; com a
/// feature `debug`, o buffer, os recursos, as teclas (F5/F6/F7) e os sistemas de leitura.
pub fn install(app: &mut App) {
    if app.world().contains_resource::<DebugTouch>() {
        return;
    }
    app.init_resource::<DebugTouch>()
        .init_resource::<DebugMaterialNames>()
        .init_resource::<DebugSelection>()
        .init_resource::<DebugSettings>()
        .init_resource::<DebugReports>()
        .add_message::<DebugCommand>();
    if app.world().contains_resource::<Assets<Shader>>() {
        app.register_wesl_module(DEBUG_MODULE, DEBUG_WESL);
    }
    #[cfg(feature = "debug")]
    {
        use bevy::asset::AssetEventSystems;
        use bevy::camera::CameraUpdateSystems;
        if !app.world().contains_resource::<Assets<ShaderBuffer>>() {
            return;
        }
        buffer::create_buffer(app.world_mut());
        app.add_systems(PreUpdate, buffer::decode)
            .add_systems(Update, (keys, apply_commands).chain())
            .add_systems(
                PostUpdate,
                (
                    sync_variant.before(AssetEventSystems),
                    buffer::write_header.after(CameraUpdateSystems),
                ),
            );
    }
}

/// Liga/desliga a variante de debug dos materiais conforme a seleção e os ajustes, e toca os
/// materiais quando ela muda (o Bevy re-especializa uma vez).
#[cfg(feature = "debug")]
fn sync_variant(world: &mut World) {
    let sel = world.resource::<DebugSelection>().clone();
    let settings = world.resource::<DebugSettings>().clone();
    let on = settings.variant_needed(&sel);
    let view = if on { settings.view } else { DebugView::Lit };
    if set_debug_state(on, view) {
        info!(
            "prism_debug: variante de debug {} (modo {})",
            if on { "ligada" } else { "desligada" },
            view.name()
        );
        let touches = world.resource::<DebugTouch>().0.clone();
        for t in touches {
            t(world);
        }
    }
}

/// `F5` cicla os modos, `F6` liga o detector de NaN, `F7` seleciona o primeiro NaN.
#[cfg(feature = "debug")]
fn keys(
    keys: Option<Res<ButtonInput<KeyCode>>>,
    mut out: MessageWriter<DebugCommand>,
    settings: Res<DebugSettings>,
    external: Option<Res<ExternalViewCycle>>,
) {
    let Some(keys) = keys else {
        return;
    };
    if keys.just_pressed(KeyCode::F5) && external.is_none() {
        out.write(DebugCommand::ViewMode(settings.view.next()));
    }
    if keys.just_pressed(KeyCode::F6) {
        out.write(DebugCommand::NanDetector(!settings.nan_detector));
    }
    if keys.just_pressed(KeyCode::F7) {
        out.write(DebugCommand::SelectFirstNan);
    }
}

#[cfg(feature = "debug")]
fn apply_commands(
    mut commands: MessageReader<DebugCommand>,
    mut settings: ResMut<DebugSettings>,
    mut sel: ResMut<DebugSelection>,
    reports: Res<DebugReports>,
    cameras: Query<Entity, With<Camera>>,
) {
    for c in commands.read() {
        match c {
            DebugCommand::ViewMode(v) => {
                settings.view = *v;
                info!("prism_debug: modo {}", v.name());
            }
            DebugCommand::NanDetector(on) => settings.nan_detector = *on,
            DebugCommand::SelectFirstNan => {
                let Some(first) = reports.nan.as_ref().and_then(|n| n.first) else {
                    info!("prism_debug: nenhum NaN na última leitura");
                    continue;
                };
                let camera = match *sel {
                    DebugSelection::Pixel { camera, .. } => Some(camera),
                    _ => settings.camera.or_else(|| cameras.iter().next()),
                };
                if let Some(camera) = camera {
                    *sel = DebugSelection::Pixel { camera, pos: first };
                }
            }
            DebugCommand::SelectPixel { camera, pos } => {
                *sel = DebugSelection::Pixel {
                    camera: *camera,
                    pos: *pos,
                }
            }
            DebugCommand::SelectThread { job, gid } => {
                *sel = DebugSelection::Thread {
                    job: *job,
                    gid: *gid,
                }
            }
            DebugCommand::ClearSelection => *sel = DebugSelection::None,
        }
    }
}

/// Os tipos de debug mais usados.
pub mod prelude {
    pub use crate::{
        DebugCommand, DebugReports, DebugSelection, DebugSettings, DebugView, DebugWatch,
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_and_defs() {
        assert_ne!(name_id("rock"), name_id("grass"));
        assert_ne!(name_id(""), 0);
        // Sem a variante ligada, nenhum def.
        assert!(material_defs(&DebugKey::current(), "rock", 1).is_empty());
        let names: Vec<String> = kernel_defs().iter().map(|d| format!("{d:?}")).collect();
        assert!(names.iter().any(|d| d.contains("PRISM_DEBUG_GROUP")));
    }

    #[test]
    fn variant_needed() {
        let s = DebugSettings::default();
        assert!(!s.variant_needed(&DebugSelection::None));
        assert!(s.variant_needed(&DebugSelection::Pixel {
            camera: Entity::PLACEHOLDER,
            pos: UVec2::ZERO
        }));
        // A thread não liga a variante dos materiais (só o job escolhido).
        assert!(!s.variant_needed(&DebugSelection::Thread {
            job: Entity::PLACEHOLDER,
            gid: UVec3::ZERO
        }));
    }
}
