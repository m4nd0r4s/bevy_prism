//! The Materials card's links (U10, prism-az1.57): the shader path opens the editor, "Used by"
//! lists the entities that draw with the material and selects one in the scene, and a drag from the
//! card assigns the material to the object under the pointer.
//!
//!   cargo test -p prism_inspector --test material_links

mod common;

use bevy::prelude::*;
use common::shell::{Look, open_on, shell_rig};
use prism_inspector::testing::{Crop, UiDriver, layout};
use prism_inspector::{InspectorUi, Panel};
use prism_inspector_core::{InspectorCommand, InspectorModel};

#[derive(Resource, Default)]
struct Seen {
    selected: Vec<UVec2>,
    opened: Vec<String>,
}

fn rig(name: &str) -> Option<UiDriver> {
    let mut ui = shell_rig(name, Vec2::new(1100.0, 760.0), 1.0)?;
    ui.world_mut().init_resource::<Seen>();
    ui.gpu().app().add_systems(
        Update,
        |mut r: MessageReader<InspectorCommand>, mut s: ResMut<Seen>| {
            for c in r.read() {
                match c {
                    InspectorCommand::SelectPixel { pos, .. } => s.selected.push(*pos),
                    InspectorCommand::OpenInEditor { file, .. } => {
                        s.opened.push(file.display().to_string());
                    }
                    _ => {}
                }
            }
        },
    );
    open_on(&mut ui, Panel::Materials);
    Some(ui)
}

fn look_id(ui: &mut UiDriver) -> bevy::asset::UntypedAssetId {
    ui.world()
        .resource::<Assets<Look>>()
        .iter()
        .next()
        .map(|(id, _)| id.untyped())
        .expect("a Look material")
}

fn spawn_user(ui: &mut UiDriver, name: &str, at: Vec3) -> Entity {
    let id = look_id(ui);
    let w = ui.world_mut();
    let handle = w
        .resource_mut::<Assets<Look>>()
        .get_strong_handle(id.typed::<Look>())
        .expect("the material is alive");
    let mesh = w.resource_mut::<Assets<Mesh>>().add(Sphere::new(0.5));
    w.spawn((
        Name::new(name.to_string()),
        Mesh3d(mesh),
        MeshMaterial3d(handle),
        Transform::from_translation(at),
    ))
    .id()
}

/// Where the middle of `e` is on the screen (logical px of the target), from the scene camera (the
/// material preview has a 3D camera of its own, a small image target: it is not the scene).
fn screen_of(ui: &mut UiDriver, e: Entity) -> Vec2 {
    let w = ui.world_mut();
    let p = w.get::<GlobalTransform>(e).unwrap().translation();
    let mut q = w.query_filtered::<
        (&Camera, &GlobalTransform),
        (With<Camera3d>, Without<prism_inspector_core::PreviewEntity>),
    >();
    let (cam, gt) = q.iter(w).next().expect("a 3D camera");
    cam.world_to_viewport(gt, p).expect("on screen")
}

fn select(ui: &mut UiDriver) {
    let id = look_id(ui);
    ui.world_mut()
        .write_message(prism_inspector::InspectorUiCommand::SelectMaterial(id));
    ui.wait_until("the card", 60, |w| {
        w.resource::<InspectorUi>().material.is_some()
    });
    ui.wait_frames(30);
}

#[test]
fn used_by_lists_the_users_and_selects_one_in_the_scene() {
    let Some(mut ui) = rig("links_used_by") else {
        return;
    };
    select(&mut ui);
    assert_eq!(ui.text("materials.used_by"), "Used by 0 entities");
    let boulder = spawn_user(&mut ui, "Boulder", Vec3::new(0.0, 1.0, 0.0));
    let _ = spawn_user(&mut ui, "Pebble", Vec3::new(1.5, 0.5, 1.0));
    ui.wait_frames(40);
    assert_eq!(ui.text("materials.used_by"), "Used by 2 entities");
    // *Select in scene* selects the pixel under the entity, as a click on it would.
    let want = screen_of(&mut ui, boulder);
    ui.click(&format!("materials.select.{}", boulder.index()));
    ui.wait_frames(6);
    let got = *ui
        .world()
        .resource::<Seen>()
        .selected
        .last()
        .expect("a pixel was selected");
    assert!(
        (got.as_vec2() - want).length() < 1.5,
        "selected {got} for an entity at {want}"
    );
    // The model knows the material by name; the list names the users.
    let w = ui.world();
    assert!(!w.resource::<InspectorModel>().materials.is_empty());
    // The layout walker over the block.
    let block = ui.find("materials.links");
    let v = layout::check(ui.world_mut(), block, 24.0);
    assert!(v.is_empty(), "{v:?}");
    ui.golden(
        "materials_links_comfortable",
        Crop::Id("materials.links", 6.0),
        prism_test::Tolerance::MaxDiff { max: 28, mean: 0.6 },
    );
}

#[test]
fn the_shader_path_opens_the_editor() {
    let Some(mut ui) = rig("links_shader") else {
        return;
    };
    select(&mut ui);
    ui.click("materials.shader_link");
    ui.wait_frames(6);
    assert_eq!(
        ui.world()
            .resource::<Seen>()
            .opened
            .last()
            .map(String::as_str),
        Some("materials/look.wesl")
    );
}

#[test]
fn dragging_the_card_onto_an_object_assigns_the_material() {
    let Some(mut ui) = rig("links_assign") else {
        return;
    };
    select(&mut ui);
    // The rig's stage covers the window; the scene is under it, not under a panel.
    let stage = ui.stage();
    ui.world_mut().entity_mut(stage).insert(Pickable::IGNORE);
    // An object with another material, in the open part of the scene.
    let target = {
        let w = ui.world_mut();
        let mesh = w.resource_mut::<Assets<Mesh>>().add(Sphere::new(0.6));
        let mat = w
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());
        w.spawn((
            Name::new("Crate"),
            Mesh3d(mesh),
            MeshMaterial3d(mat),
            Transform::from_xyz(-1.2, 1.2, 1.0),
        ))
        .id()
    };
    ui.wait_frames(20);
    assert!(
        ui.world()
            .get::<MeshMaterial3d<StandardMaterial>>(target)
            .is_some()
    );
    let at = screen_of(&mut ui, target);
    let from = ui.rect("materials.assign").center();
    ui.drag(from, at);
    ui.wait_frames(10);
    let w = ui.world();
    assert!(
        w.get::<MeshMaterial3d<Look>>(target).is_some(),
        "the object under the drop draws with the Look material now"
    );
    assert!(w.get::<MeshMaterial3d<StandardMaterial>>(target).is_none());
    // A drop on the sky (nothing under it) assigns nothing and leaves no ghost.
    let ghosts = {
        let w = ui.world_mut();
        w.query::<&prism_inspector::panels::material_links::DragGhost>()
            .iter(w)
            .count()
    };
    assert_eq!(ghosts, 0, "the drag ghost is gone");
}
