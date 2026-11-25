//! Slots de view por frame e jobs `#[view]` nas views de sombra (v0.3.2, prism-aov.26 e
//! prism-aov.41).
//!
//! Todo frame o Prism numera as views em que um job `#[view]` pode rodar:
//!
//! 1. as **câmeras** (sem [`NoPrismViewJobs`]), em ordem de
//!    `Camera::order` e depois de entidade: slots `0..câmeras`;
//! 2. as **cascatas de sombra direcional** de cada câmera, na mesma ordem de câmeras e na ordem
//!    das cascatas (`ViewLightEntities` do Bevy);
//! 3. as **faces de sombra das luzes pontuais e spot** (views auxiliares raiz), em ordem de luz
//!    e de face.
//!
//! O shader recebe o slot por `#[view(info)]` (`PrismViewInfo`) e pode escrever resultados por
//! view (um buffer de culling por câmera, por exemplo). O desenho instanciado por view
//! (`GpuInstances::per_view`, `prism_instances`) lê a contagem do mesmo slot.
//!
//! Por padrão um job `#[view]` só roda nas câmeras. [`RunInShadowViews`] no job o faz rodar
//! também em cada view de sombra (as cascatas da câmera dentro da execução do `BeforePrepass`
//! dela; as faces pontuais/spot na execução da view auxiliar), antes dos shadow passes: o
//! culling por face de sombra.
//!
//! ```wesl
//! import prism_generated::cull::{info, view, counts};
//! // info.slot: o slot desta view; info.kind: 0 câmera, 1 cascata direcional, 2 face pontual,
//! // 3 spot; info.camera_slot: a câmera dona (0xffffffff sem câmera);
//! // info.camera_position: a posição da câmera dona (LOD também nas sombras).
//! ```

use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use prism_bevy_compat::render::render_resource::{BufferDescriptor, BufferUsages};
use prism_bevy_compat::render::{
    BindingResource, Buffer, ExtractedCamera, ExtractedView, LightEntity, RenderDevice,
    RenderQueue, ViewLightEntities,
};

use crate::NoPrismViewJobs;

/// Tamanho do uniform `PrismViewInfo` (bytes).
pub const VIEW_INFO_SIZE: u64 = 32;

/// Declaração WGSL do uniform de `#[view(info)]` (posta no módulo gerado do kernel).
pub const VIEW_INFO_WGSL: &str = "// Slot da view no frame (prism_compute::PrismViewSlots).
struct PrismViewInfo {
    slot: u32,
    // 0 câmera, 1 cascata direcional, 2 face de luz pontual, 3 spot.
    kind: u32,
    // Slot da câmera dona (= slot numa câmera; 0xffffffff numa sombra pontual/spot).
    camera_slot: u32,
    // Número de slots neste frame.
    view_count: u32,
    // Posição da câmera dona (pontual/spot: a da primeira câmera); w = 1.
    camera_position: vec4<f32>,
};
";

/// `PrismViewInfo.camera_slot` sem câmera dona.
pub const NO_CAMERA_SLOT: u32 = u32::MAX;

/// Tipo de uma view com slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewKind {
    /// Câmera.
    Camera,
    /// Cascata da sombra de uma luz direcional (dentro da execução da câmera dona).
    DirectionalCascade,
    /// Face da sombra de uma luz pontual (view auxiliar raiz).
    PointFace,
    /// Sombra de uma luz spot (view auxiliar raiz).
    Spot,
}

impl ViewKind {
    /// Valor de `PrismViewInfo.kind`.
    pub fn code(self) -> u32 {
        match self {
            Self::Camera => 0,
            Self::DirectionalCascade => 1,
            Self::PointFace => 2,
            Self::Spot => 3,
        }
    }

    /// View de sombra?
    pub fn is_shadow(self) -> bool {
        self != Self::Camera
    }
}

/// Uma view com slot.
#[derive(Clone, Copy, Debug)]
pub struct ViewSlot {
    /// A entidade da view no render world.
    pub entity: Entity,
    /// Tipo.
    pub kind: ViewKind,
    /// Slot da câmera dona (a própria numa câmera; `None` nas sombras pontuais/spot).
    pub camera_slot: Option<u32>,
    /// Posição da câmera dona (sombras pontuais/spot: a da primeira câmera).
    pub camera_position: Vec3,
}

/// Os slots de view do frame (render world). Ver o [módulo](self).
#[derive(Resource, Default)]
pub struct PrismViewSlots {
    slots: Vec<ViewSlot>,
    by_entity: HashMap<Entity, u32>,
    /// Cascatas de cada câmera com slot (na ordem de slot).
    cascades: HashMap<Entity, Vec<Entity>>,
    buffer: Option<Buffer>,
    stride: u64,
}

impl PrismViewSlots {
    /// O slot da view `entity` neste frame.
    pub fn slot(&self, entity: Entity) -> Option<u32> {
        self.by_entity.get(&entity).copied()
    }

    /// A view do slot `slot`.
    pub fn get(&self, slot: u32) -> Option<&ViewSlot> {
        self.slots.get(slot as usize)
    }

    /// Número de slots.
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// Sem views?
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// As views, em ordem de slot.
    pub fn iter(&self) -> impl Iterator<Item = &ViewSlot> {
        self.slots.iter()
    }

    /// As cascatas de sombra (com slot) da câmera `camera`.
    pub fn cascades_of(&self, camera: Entity) -> &[Entity] {
        self.cascades.get(&camera).map_or(&[], Vec::as_slice)
    }

    /// O `PrismViewInfo` do slot `slot` (para o bind group de `#[view(info)]`).
    pub(crate) fn info_binding(&self, slot: u32) -> Option<(BindingResource<'_>, Buffer)> {
        let buffer = self.buffer.as_ref()?;
        if slot as usize >= self.slots.len() {
            return None;
        }
        let binding = prism_bevy_compat::render::render_resource::BufferBinding {
            buffer,
            offset: u64::from(slot) * self.stride,
            size: std::num::NonZeroU64::new(VIEW_INFO_SIZE),
        };
        Some((BindingResource::Buffer(binding), buffer.clone()))
    }
}

/// Marca um job `#[view]` para rodar **também** nas views de sombra (cascatas direcionais das
/// câmeras e faces de luzes pontuais/spot), antes dos shadow passes, com a view da sombra no
/// `#[view]`. Sem ela, um job `#[view]` só roda nas câmeras. Só vale no `BeforePrepass` (o único
/// estágio antes das sombras). O slot de cada view vem de `#[view(info)]`.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunInShadowViews;

type CameraItem<'a> = (
    Entity,
    &'a ExtractedView,
    &'a ExtractedCamera,
    Option<&'a ViewLightEntities>,
);

/// Numera as views do frame (depois de o Bevy criar as views de sombra) e escreve o buffer de
/// `PrismViewInfo`.
pub(crate) fn prepare_view_slots(
    mut slots: ResMut<PrismViewSlots>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
    cameras: Query<CameraItem, Without<NoPrismViewJobs>>,
    lights: Query<(Entity, &ExtractedView, &LightEntity)>,
) {
    let s = &mut *slots;
    s.slots.clear();
    s.by_entity.clear();
    s.cascades.clear();
    let mut cams: Vec<CameraItem> = cameras.iter().collect();
    cams.sort_by_key(|(e, v, c, _)| (c.order, v.retained_view_entity.main_entity.id(), *e));
    for (e, v, _, _) in &cams {
        let slot = s.slots.len() as u32;
        s.slots.push(ViewSlot {
            entity: *e,
            kind: ViewKind::Camera,
            camera_slot: Some(slot),
            camera_position: v.world_from_view.translation(),
        });
        s.by_entity.insert(*e, slot);
    }
    for (camera_slot, (e, v, _, lights_of)) in cams.iter().enumerate() {
        let Some(l) = lights_of else { continue };
        let mut mine = Vec::new();
        for &cascade in &l.lights {
            if s.by_entity.contains_key(&cascade) {
                continue;
            }
            let slot = s.slots.len() as u32;
            s.slots.push(ViewSlot {
                entity: cascade,
                kind: ViewKind::DirectionalCascade,
                camera_slot: Some(camera_slot as u32),
                camera_position: v.world_from_view.translation(),
            });
            s.by_entity.insert(cascade, slot);
            mine.push(cascade);
        }
        s.cascades.insert(*e, mine);
    }
    let first_camera = s.slots.first().map_or(Vec3::ZERO, |v| v.camera_position);
    let mut aux: Vec<_> = lights
        .iter()
        .filter_map(|(e, v, l)| match l {
            LightEntity::Point { face_index, .. } => Some((e, v, ViewKind::PointFace, *face_index)),
            LightEntity::Spot { .. } => Some((e, v, ViewKind::Spot, 0)),
            LightEntity::Directional { .. } => None,
        })
        .collect();
    aux.sort_by_key(|(e, v, _, face)| (v.retained_view_entity.main_entity.id(), *face, *e));
    for (e, _, kind, _) in aux {
        let slot = s.slots.len() as u32;
        s.slots.push(ViewSlot {
            entity: e,
            kind,
            camera_slot: None,
            camera_position: first_camera,
        });
        s.by_entity.insert(e, slot);
    }
    if s.slots.is_empty() {
        return;
    }
    let stride = u64::from(device.limits().min_uniform_buffer_offset_alignment).max(VIEW_INFO_SIZE);
    let needed = stride * s.slots.len() as u64;
    if s.buffer.as_ref().is_none_or(|b| b.size() < needed) || s.stride != stride {
        s.buffer = Some(device.create_buffer(&BufferDescriptor {
            label: Some("prism_view_info"),
            size: needed.next_power_of_two().max(stride * 8),
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }));
        s.stride = stride;
    }
    let count = s.slots.len() as u32;
    let mut bytes = vec![0u8; needed as usize];
    for (i, v) in s.slots.iter().enumerate() {
        let words: [u32; 8] = [
            i as u32,
            v.kind.code(),
            v.camera_slot.unwrap_or(NO_CAMERA_SLOT),
            count,
            v.camera_position.x.to_bits(),
            v.camera_position.y.to_bits(),
            v.camera_position.z.to_bits(),
            1f32.to_bits(),
        ];
        let at = i * stride as usize;
        bytes[at..at + 32].copy_from_slice(bytemuck::cast_slice(&words));
    }
    if let Some(b) = &s.buffer {
        queue.write_buffer(b, 0, &bytes);
    }
}
