//! What links a material to the rest of the app (`docs/ux-overhaul-proposal.md` §5.2, session U10,
//! prism-az1.57): under the Materials card,
//!
//! - **the shader path as a link**: a click opens the WESL file in the editor
//!   (`InspectorCommand::OpenInEditor`, the same command as the *Open* of a toast);
//! - **Used by n entities**: the entities that draw with the material (their component holds its
//!   handle, [`prism_asset::material_users`]), each with **Select in scene**, which projects the
//!   entity through the 3D camera and selects that pixel (the pixel inspector's click path), so
//!   the pixel card opens on it;
//! - **Assign by drag**: a handle that is dragged from the card onto an object of the scene; the
//!   object under the pointer (a ray against the bounds of the meshes) takes the material
//!   (`InspectorCommand::AssignMaterial`).
//!
//! The block is a child of the card's host, so a rebuilt card makes it again; the list of users is
//! read a few times a second while the page is open, and rebuilt only when it changes.

use bevy::asset::UntypedAssetId;
use bevy::camera::primitives::Aabb;
use bevy::picking::events::{PointerDrag, PointerDragEnd, PointerDragStart};
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::PointerId;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use prism_inspector_core::{InspectorCommand, InspectorModel, PreviewEntity};

use super::pixel_card::ScenePixelClicked;
use super::{InspectorUi, Panel};
use crate::fonts::{ICON_LINE_HEIGHT, Icon};
use crate::theme::{Pillar, PrismTheme, TextRole, layer, token};
use crate::widgets::kit::common::{inert, tid};
use crate::widgets::kit::{ButtonKind, Ellipsis, ShowToast, Tooltip, spawn_button};

const PILLAR: Pillar = Pillar::Materials;
/// How many users the list names before "and n more".
pub const SHOWN: usize = 6;
/// Frames between two reads of the users.
const REFRESH_FRAMES: u32 = 20;

/// The block under the card.
#[derive(Component, Clone, Copy, Debug)]
pub struct MaterialLinks {
    /// The material.
    pub material: UntypedAssetId,
}

/// The rows of the users, rebuilt when the list changes.
#[derive(Component, Clone, Debug, Default)]
pub struct UsersHost {
    key: Vec<(Entity, String)>,
    total: usize,
}

/// The "Used by n entities" text.
#[derive(Component)]
pub struct UsersTitle;

/// The shader link.
#[derive(Component, Clone, Debug)]
pub struct ShaderLink(pub String);

/// The *Select in scene* button of a user.
#[derive(Component, Clone, Copy, Debug)]
pub struct SelectUser(pub Entity);

/// The handle that is dragged onto the scene.
#[derive(Component, Clone, Copy, Debug)]
pub struct AssignHandle(pub UntypedAssetId);

/// The label that follows the pointer during a drag.
#[derive(Component)]
pub struct DragGhost;

/// The entities that use each material, read every few frames.
#[derive(Resource, Default, Debug)]
pub struct MaterialUsers {
    /// The material the list is for.
    pub material: Option<UntypedAssetId>,
    /// The users with a name for each.
    pub users: Vec<(Entity, String)>,
    frames: u32,
}

/// The name an entity goes by in the list.
fn entity_name(world: &World, e: Entity) -> String {
    let name = world
        .get::<Name>(e)
        .map_or_else(|| format!("Entity {}", e.index()), |n| n.to_string());
    if world.get::<prism_instances::InstancedMaterial>(e).is_some() {
        format!("{name} · instanced")
    } else {
        name
    }
}

/// Builds the block under the card.
pub(crate) fn spawn_links(
    commands: &mut Commands,
    theme: &PrismTheme,
    host: Entity,
    material: UntypedAssetId,
    shader: &str,
    name: &str,
) {
    let block = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                padding: UiRect::new(Val::Px(12.0), Val::Px(12.0), Val::Px(0.0), Val::Px(8.0)),
                flex_direction: FlexDirection::Column,
                row_gap: Val::Px(4.0),
                ..default()
            },
            MaterialLinks { material },
            tid("materials.links"),
            ChildOf(host),
            Name::new("material links"),
        ))
        .id();
    if !shader.is_empty() {
        let link = commands
            .spawn((
                Node {
                    width: Val::Percent(100.0),
                    height: Val::Px(theme.metrics().hit),
                    align_items: AlignItems::Center,
                    column_gap: Val::Px(6.0),
                    min_width: Val::Px(0.0),
                    ..default()
                },
                bevy::ui_widgets::Button,
                crate::widgets::kit::common::focusable(),
                ShaderLink(shader.to_string()),
                Tooltip::new("Open the shader")
                    .body(format!("{shader} in the editor ($PRISM_EDITOR)")),
                tid("materials.shader_link"),
                ChildOf(block),
            ))
            .id();
        commands.spawn((
            Text::new(Icon::ExternalLink.glyph().to_string()),
            theme.icon(12.0),
            ICON_LINE_HEIGHT,
            TextColor(theme.color(token::ACCENT_MATERIALS)),
            Node {
                flex_shrink: 0.0,
                ..default()
            },
            inert(),
            ChildOf(link),
        ));
        commands.spawn((
            Text::new(shader),
            theme.text(TextRole::MonoSmall),
            TextColor(theme.color(token::ACCENT_MATERIALS)),
            Ellipsis::new(shader),
            TextLayout {
                linebreak: LineBreak::NoWrap,
                ..default()
            },
            Node {
                min_width: Val::Px(0.0),
                flex_shrink: 1.0,
                ..default()
            },
            inert(),
            ChildOf(link),
        ));
    }
    let head = commands
        .spawn((
            Node {
                width: Val::Percent(100.0),
                align_items: AlignItems::Center,
                justify_content: JustifyContent::SpaceBetween,
                column_gap: Val::Px(8.0),
                ..default()
            },
            ChildOf(block),
        ))
        .id();
    commands.spawn((
        Text::new("Used by 0 entities"),
        theme.text(TextRole::Small),
        TextColor(theme.color(token::TEXT_SECONDARY)),
        UsersTitle,
        tid("materials.used_by"),
        ChildOf(head),
    ));
    let assign = spawn_button(
        commands,
        theme,
        head,
        "materials.assign",
        "Drag to assign",
        Some(Icon::Move),
        None,
        ButtonKind::Ghost,
        PILLAR,
    );
    commands.entity(assign).insert((
        AssignHandle(material),
        Tooltip::new("Assign by drag").body(format!(
            "Drag onto an object of the scene: it draws with {name} from then on"
        )),
    ));
    commands.spawn((
        Node {
            width: Val::Percent(100.0),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(2.0),
            ..default()
        },
        UsersHost::default(),
        tid("materials.users"),
        ChildOf(block),
    ));
}

/// Reads who uses the selected material, a few times a second, while Materials is shown.
pub(crate) fn refresh_users(world: &mut World) {
    let (open, panel, material) = {
        let ui = world.resource::<InspectorUi>();
        (ui.open, ui.panel, ui.material)
    };
    if !open || panel != Panel::Materials {
        return;
    }
    let Some(id) = material else { return };
    {
        let mut u = world.resource_mut::<MaterialUsers>();
        u.frames += 1;
        if u.material == Some(id) && !u.frames.is_multiple_of(REFRESH_FRAMES) {
            return;
        }
    }
    let mut list = prism_asset::material_users(world, id);
    // Instanced draws (`GpuInstances` with an `InstancedMaterial`) hold the handle in their own
    // component, not in a `MeshMaterial3d`.
    if let Some(mut q) = world.try_query::<(Entity, &prism_instances::InstancedMaterial)>() {
        list.extend(
            q.iter(world)
                .filter(|(_, m)| m.material().id() == id)
                .map(|(e, _)| e),
        );
    }
    list.sort();
    list.dedup();
    // The inspector's own preview sphere is not the app's.
    let users: Vec<(Entity, String)> = list
        .into_iter()
        .filter(|e| {
            world
                .get::<prism_inspector_core::PreviewEntity>(*e)
                .is_none()
        })
        .map(|e| (e, entity_name(world, e)))
        .collect();
    let mut u = world.resource_mut::<MaterialUsers>();
    if u.material != Some(id) || u.users != users {
        u.material = Some(id);
        u.users = users;
    }
}

/// Keeps the title and the rows of the block in step with the users.
pub(crate) fn sync(
    mut commands: Commands,
    theme: Res<PrismTheme>,
    users: Res<MaterialUsers>,
    links: Query<&MaterialLinks>,
    mut hosts: Query<(Entity, &mut UsersHost, Option<&Children>)>,
    mut titles: Query<&mut Text, With<UsersTitle>>,
) {
    let Some(link) = links.iter().next() else {
        return;
    };
    if users.material != Some(link.material) {
        return;
    }
    let n = users.users.len();
    let title = match n {
        1 => "Used by 1 entity".to_string(),
        n => format!("Used by {n} entities"),
    };
    for mut t in &mut titles {
        if t.0 != title {
            t.0 = title.clone();
        }
    }
    let shown: Vec<(Entity, String)> = users.users.iter().take(SHOWN).cloned().collect();
    for (host, mut h, kids) in &mut hosts {
        if h.key == shown && h.total == n {
            continue;
        }
        h.key = shown.clone();
        h.total = n;
        for k in kids.into_iter().flat_map(|c| c.iter()) {
            commands.entity(k).despawn();
        }
        for (e, name) in &shown {
            let row = commands
                .spawn((
                    Node {
                        width: Val::Percent(100.0),
                        align_items: AlignItems::Center,
                        column_gap: Val::Px(8.0),
                        min_width: Val::Px(0.0),
                        ..default()
                    },
                    ChildOf(host),
                ))
                .id();
            commands.spawn((
                Text::new(Icon::Cube.glyph().to_string()),
                theme.icon(12.0),
                ICON_LINE_HEIGHT,
                TextColor(theme.color(token::TEXT_TERTIARY)),
                Node {
                    flex_shrink: 0.0,
                    ..default()
                },
                ChildOf(row),
            ));
            commands.spawn((
                Text::new(name.clone()),
                theme.text(TextRole::MonoSmall),
                TextColor(theme.color(token::TEXT_PRIMARY)),
                Ellipsis::new(name.clone()),
                TextLayout {
                    linebreak: LineBreak::NoWrap,
                    ..default()
                },
                Node {
                    min_width: Val::Px(0.0),
                    flex_grow: 1.0,
                    flex_shrink: 1.0,
                    ..default()
                },
                ChildOf(row),
            ));
            let b = spawn_button(
                &mut commands,
                &theme,
                row,
                format!("materials.select.{}", e.index()),
                "Select in scene",
                Some(Icon::Focus),
                None,
                ButtonKind::Ghost,
                PILLAR,
            );
            commands.entity(b).insert(SelectUser(*e));
        }
        if n > shown.len() {
            commands.spawn((
                Text::new(format!("and {} more", n - shown.len())),
                theme.text(TextRole::Small),
                TextColor(theme.color(token::TEXT_TERTIARY)),
                ChildOf(host),
            ));
        }
        if n == 0 {
            commands.spawn((
                Text::new("Nothing draws with this material yet."),
                theme.text(TextRole::Small),
                TextColor(theme.color(token::TEXT_TERTIARY)),
                ChildOf(host),
            ));
        }
    }
}

// ---- the scene -------------------------------------------------------------------------------

/// The 3D cameras of the scene that draw, the one on top first. The material preview's camera
/// (a 94 px image target) is not the scene: a point projected through it is not a scene pixel.
fn cameras(world: &mut World) -> Vec<(Entity, Camera, GlobalTransform)> {
    let mut q = world.query_filtered::<
        (Entity, &Camera, &GlobalTransform),
        (With<Camera3d>, Without<PreviewEntity>),
    >();
    let mut v: Vec<_> = q
        .iter(world)
        .filter(|(_, c, _)| c.is_active)
        .map(|(e, c, t)| (e, c.clone(), *t))
        .collect();
    v.sort_by_key(|(_, c, _)| std::cmp::Reverse(c.order));
    v
}

/// The middle of an entity's bounds in the world (its origin without bounds).
fn center_of(world: &World, e: Entity) -> Option<Vec3> {
    let gt = world.get::<GlobalTransform>(e)?;
    Some(match world.get::<Aabb>(e) {
        Some(a) => gt.transform_point(Vec3::from(a.center)),
        None => gt.translation(),
    })
}

/// *Select in scene*: the pixel under the entity's middle becomes the selected pixel, as if it had
/// been clicked. Returns whether the entity is on screen.
pub fn select_in_scene(world: &mut World, e: Entity) -> bool {
    let Some(p) = center_of(world, e) else {
        return false;
    };
    let scale = world.get_resource::<UiScale>().map_or(1.0, |s| s.0);
    for (cam_e, cam, gt) in cameras(world) {
        let (Ok(logical), Some(logical_size), Some(physical_size)) = (
            cam.world_to_viewport(&gt, p),
            cam.logical_target_size(),
            cam.physical_target_size(),
        ) else {
            continue;
        };
        if logical.x < 0.0
            || logical.y < 0.0
            || logical.x >= logical_size.x
            || logical.y >= logical_size.y
        {
            continue;
        }
        let pos = (logical / logical_size * physical_size.as_vec2()).as_uvec2();
        world.write_message(InspectorCommand::SelectPixel { camera: cam_e, pos });
        world.write_message(ScenePixelClicked {
            camera: cam_e,
            pos,
            ui: logical / scale.max(0.01),
        });
        return true;
    }
    false
}

/// The entity with a mesh under a point of the camera's target (logical px): the nearest bounds
/// that a ray from the camera through the point crosses.
pub fn mesh_under(world: &mut World, camera: Entity, logical: Vec2) -> Option<Entity> {
    let (cam, gt) = {
        let c = world.get::<Camera>(camera)?.clone();
        (c, *world.get::<GlobalTransform>(camera)?)
    };
    let ray = cam.viewport_to_world(&gt, logical).ok()?;
    let mut q = world.query_filtered::<(Entity, &GlobalTransform, &Aabb), With<Mesh3d>>();
    q.iter(world)
        .filter_map(|(e, t, a)| {
            // The ray in the mesh's own space, against its box.
            let inv = t.affine().inverse();
            let o = inv.transform_point3(ray.origin);
            let d = inv.transform_vector3(*ray.direction);
            let (c, h) = (Vec3::from(a.center), Vec3::from(a.half_extents));
            let (min, max) = (c - h, c + h);
            let inv_d = d.recip();
            let (t1, t2) = ((min - o) * inv_d, (max - o) * inv_d);
            let (near, far) = (t1.min(t2).max_element(), t1.max(t2).min_element());
            (near <= far && far >= 0.0).then_some((e, near.max(0.0)))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(e, _)| e)
}

/// Gives the entity under `logical` the material (`AssignMaterial`). Returns what happened, for the
/// toast.
pub fn assign_at(
    world: &mut World,
    material: UntypedAssetId,
    logical: Vec2,
) -> Result<Entity, String> {
    let cams = cameras(world);
    let hit = cams
        .iter()
        .find_map(|(c, cam, _)| {
            let size = cam.logical_target_size()?;
            (logical.x >= 0.0 && logical.y >= 0.0 && logical.x < size.x && logical.y < size.y)
                .then_some(*c)
        })
        .and_then(|c| mesh_under(world, c, logical))
        .ok_or_else(|| "There is no object under the pointer.".to_string())?;
    let handle = prism_asset::strong_handle(world, material)
        .ok_or_else(|| "The material is not alive any more.".to_string())?;
    world.write_message(InspectorCommand::AssignMaterial {
        entity: hit,
        material: handle,
    });
    Ok(hit)
}

fn on_select(ev: On<Activate>, buttons: Query<&SelectUser>, mut commands: Commands) {
    if let Ok(b) = buttons.get(ev.entity) {
        let e = b.0;
        commands.queue(move |w: &mut World| {
            if !select_in_scene(w, e) {
                w.trigger(ShowToast::info(
                    "Not on screen",
                    "That entity is outside the camera's view.",
                ));
            }
        });
    }
}

fn on_shader_link(
    ev: On<Activate>,
    links: Query<&ShaderLink>,
    mut out: MessageWriter<InspectorCommand>,
) {
    if let Ok(l) = links.get(ev.entity) {
        out.write(InspectorCommand::OpenInEditor {
            file: l.0.clone().into(),
            line: 1,
            col: 1,
        });
    }
}

fn on_drag_start(
    ev: On<PointerDragStart>,
    handles: Query<&AssignHandle>,
    model: Res<InspectorModel>,
    theme: Res<PrismTheme>,
    mut commands: Commands,
) {
    let Ok(h) = handles.get(ev.entity) else {
        return;
    };
    let name = model
        .materials
        .iter()
        .find(|m| m.id == h.0)
        .map_or("material", |m| m.name.as_str());
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(0.0),
            top: Val::Px(0.0),
            padding: UiRect::axes(Val::Px(10.0), Val::Px(4.0)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::all(Val::Px(12.0)),
            ..default()
        },
        BackgroundColor(theme.color_a(token::SURFACE_FLOAT, 0.95)),
        BorderColor::all(theme.color(token::ACCENT_MATERIALS)),
        GlobalZIndex(layer::TOASTS),
        Pickable::IGNORE,
        DragGhost,
        children![(
            Text::new(format!("{name} → drop on an object")),
            theme.text(TextRole::Small),
            TextColor(theme.color(token::TEXT_PRIMARY)),
        )],
    ));
}

fn on_drag(
    ev: On<PointerDrag>,
    handles: Query<(), With<AssignHandle>>,
    scale: Res<UiScale>,
    mut ghosts: Query<&mut Node, With<DragGhost>>,
) {
    if !handles.contains(ev.entity) {
        return;
    }
    let at = ev.pointer.position / scale.0.max(0.01);
    for mut n in &mut ghosts {
        n.left = Val::Px(at.x + 14.0);
        n.top = Val::Px(at.y + 14.0);
    }
}

fn on_drag_end(
    ev: On<PointerDragEnd>,
    handles: Query<&AssignHandle>,
    ghosts: Query<Entity, With<DragGhost>>,
    hover: Option<Res<HoverMap>>,
    nodes: Query<(), With<ComputedNode>>,
    mut commands: Commands,
) {
    let Ok(h) = handles.get(ev.entity) else {
        return;
    };
    for g in &ghosts {
        commands.entity(g).despawn();
    }
    // Dropped on the inspector's own UI: nothing to assign to.
    if hover
        .as_ref()
        .and_then(|h| h.get(&PointerId::Mouse))
        .is_some_and(|m| m.keys().any(|e| nodes.contains(*e)))
    {
        return;
    }
    let (material, at) = (h.0, ev.pointer.position);
    commands.queue(move |w: &mut World| match assign_at(w, material, at) {
        Ok(e) => {
            let name = entity_name(w, e);
            w.trigger(ShowToast::success(
                "Material assigned",
                format!("{name} draws with it now"),
            ));
        }
        Err(why) => w.trigger(ShowToast::warning("Nothing assigned", why)),
    });
}

pub(crate) fn build(app: &mut App) {
    app.init_resource::<MaterialUsers>()
        .add_observer(on_select)
        .add_observer(on_shader_link)
        .add_observer(on_drag_start)
        .add_observer(on_drag)
        .add_observer(on_drag_end)
        .add_systems(
            Update,
            (refresh_users, sync)
                .chain()
                .in_set(crate::shell::UiSpan::Systems)
                .run_if(|ui: Res<InspectorUi>| {
                    ui.open && ui.ui.is_some() && ui.panel == Panel::Materials
                }),
        );
}
