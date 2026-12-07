//! Per-frame view slots and `#[view]` jobs in shadow views (v0.3.2, prism-aov.26 and
//! prism-aov.41).
//!
//! Every frame Prism numbers the views a `#[view]` job can run in:
//!
//! 1. the **cameras** (without [`NoPrismViewJobs`]), in `Camera::order` order and then by
//!    entity: slots `0..cameras`;
//! 2. each camera's **directional shadow cascades**, in the same camera order and in cascade
//!    order (Bevy's `ViewLightEntities`);
//! 3. the **shadow faces of point and spot lights** (root auxiliary views), in light order and
//!    face order.
//!
//! The shader receives the slot through `#[view(info)]` (`PrismViewInfo`) and can write per-view
//! results (a culling buffer per camera, for example). Per-view instanced drawing
//! (`GpuInstances::per_view`, `prism_instances`) reads the count from the same slot.
//!
//! By default a `#[view]` job only runs in cameras. [`RunInShadowViews`] on the job makes it also
//! run in each shadow view (the camera's cascades within that camera's `BeforePrepass` execution;
//! the point/spot faces in the auxiliary view's execution), before the shadow passes:
//! culling per shadow face.
//!
//! ```wesl
//! import prism_generated::cull::{info, view, counts};
//! // info.slot: this view's slot; info.kind: 0 camera, 1 directional cascade, 2 point face,
//! // 3 spot; info.camera_slot: the owner camera (0xffffffff without a camera);
//! // info.camera_position: the owner camera's position (LOD in shadows too).
//! ```

use bevy::platform::collections::HashMap;
use bevy::prelude::*;
use prism_bevy_compat::render::render_resource::{BufferDescriptor, BufferUsages};
use prism_bevy_compat::render::{
    BindingResource, Buffer, ExtractedCamera, ExtractedView, LightEntity, RenderDevice,
    RenderQueue, ViewLightEntities,
};

use crate::NoPrismViewJobs;

/// Size of the `PrismViewInfo` uniform (bytes).
pub const VIEW_INFO_SIZE: u64 = 32;

/// WGSL declaration of the `#[view(info)]` uniform (placed in the kernel's generated module).
pub const VIEW_INFO_WGSL: &str = "// The view's slot in the frame (prism_compute::PrismViewSlots).
struct PrismViewInfo {
    slot: u32,
    // 0 camera, 1 directional cascade, 2 point light face, 3 spot.
    kind: u32,
    // Slot of the owner camera (= slot on a camera; 0xffffffff on a point/spot shadow).
    camera_slot: u32,
    // Number of slots this frame.
    view_count: u32,
    // Position of the owner camera (point/spot: the first camera's); w = 1.
    camera_position: vec4<f32>,
};
";

/// `PrismViewInfo.camera_slot` with no owner camera.
pub const NO_CAMERA_SLOT: u32 = u32::MAX;

/// Kind of a slotted view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ViewKind {
    /// Camera.
    Camera,
    /// Shadow cascade of a directional light (within the owner camera's execution).
    DirectionalCascade,
    /// Shadow face of a point light (root auxiliary view).
    PointFace,
    /// Shadow of a spot light (root auxiliary view).
    Spot,
}

impl ViewKind {
    /// Value of `PrismViewInfo.kind`.
    pub fn code(self) -> u32 {
        match self {
            Self::Camera => 0,
            Self::DirectionalCascade => 1,
            Self::PointFace => 2,
            Self::Spot => 3,
        }
    }

    /// Is it a shadow view?
    pub fn is_shadow(self) -> bool {
        self != Self::Camera
    }
}

/// A slotted view.
#[derive(Clone, Copy, Debug)]
pub struct ViewSlot {
    /// The view entity in the render world.
    pub entity: Entity,
    /// Kind.
    pub kind: ViewKind,
    /// Slot of the owner camera (its own on a camera; `None` on point/spot shadows).
    pub camera_slot: Option<u32>,
    /// Position of the owner camera (point/spot shadows: the first camera's).
    pub camera_position: Vec3,
}

/// The frame's view slots (render world). See the [module](self).
#[derive(Resource, Default)]
pub struct PrismViewSlots {
    slots: Vec<ViewSlot>,
    by_entity: HashMap<Entity, u32>,
    /// Cascades of each slotted camera (in slot order).
    cascades: HashMap<Entity, Vec<Entity>>,
    buffer: Option<Buffer>,
    stride: u64,
}

impl PrismViewSlots {
    /// The slot of view `entity` this frame.
    pub fn slot(&self, entity: Entity) -> Option<u32> {
        self.by_entity.get(&entity).copied()
    }

    /// The view in slot `slot`.
    pub fn get(&self, slot: u32) -> Option<&ViewSlot> {
        self.slots.get(slot as usize)
    }

    /// Number of slots.
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    /// No views?
    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// The views, in slot order.
    pub fn iter(&self) -> impl Iterator<Item = &ViewSlot> {
        self.slots.iter()
    }

    /// The (slotted) shadow cascades of camera `camera`.
    pub fn cascades_of(&self, camera: Entity) -> &[Entity] {
        self.cascades.get(&camera).map_or(&[], Vec::as_slice)
    }

    /// The `PrismViewInfo` of slot `slot` (for the `#[view(info)]` bind group).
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

/// Marks a `#[view]` job to run **also** in the shadow views (the cameras' directional cascades
/// and point/spot light faces), before the shadow passes, with the shadow view in the `#[view]`.
/// Without it, a `#[view]` job only runs in cameras. Only applies in `BeforePrepass` (the only
/// stage before shadows). Each view's slot comes from `#[view(info)]`.
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Reflect)]
#[reflect(Component, Default)]
pub struct RunInShadowViews;

type CameraItem<'a> = (
    Entity,
    &'a ExtractedView,
    &'a ExtractedCamera,
    Option<&'a ViewLightEntities>,
);

/// Numbers the frame's views (after Bevy creates the shadow views) and writes the
/// `PrismViewInfo` buffer.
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
