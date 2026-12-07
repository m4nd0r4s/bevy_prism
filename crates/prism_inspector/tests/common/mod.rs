//! Shared by the `kit_*` tests: the rig, a log of what the widgets sent, and small readers.
#![allow(dead_code)]

use bevy::prelude::*;
use bevy::ui_widgets::ValueChange;
use prism_inspector::testing::{UiConfig, UiDriver};
use prism_inspector::widgets::ColorChange;
use prism_inspector::widgets::kit::SearchChanged;

/// Every `ValueChange<f32>` the kit's widgets triggered: `(source, value, is_final)`.
#[derive(Resource, Default)]
pub struct Changes(pub Vec<(Entity, f32, bool)>);

impl Changes {
    pub fn finals(&self) -> usize {
        self.0.iter().filter(|c| c.2).count()
    }
}

/// The other messages, by type.
#[derive(Resource, Default)]
pub struct Bools(pub Vec<(Entity, bool)>);
#[derive(Resource, Default)]
pub struct Indices(pub Vec<(Entity, usize)>);
#[derive(Resource, Default)]
pub struct Vecs(pub Vec<(Entity, Vec4, bool)>);
#[derive(Resource, Default)]
pub struct Colors(pub Vec<(Entity, LinearRgba, bool)>);
#[derive(Resource, Default)]
pub struct Searches(pub Vec<(Entity, String)>);

/// A rig of `size` at display scale `dpr` that logs what the kit sends.
pub fn rig(name: &str, size: Vec2, dpr: f32) -> Option<UiDriver> {
    UiDriver::new(
        name,
        UiConfig {
            size,
            dpr,
            ..default()
        },
        |app| {
            app.init_resource::<Changes>()
                .init_resource::<Bools>()
                .init_resource::<Indices>()
                .init_resource::<Vecs>()
                .init_resource::<Colors>()
                .init_resource::<Searches>()
                .add_observer(|ev: On<ValueChange<f32>>, mut log: ResMut<Changes>| {
                    log.0.push((ev.source, ev.value, ev.is_final));
                })
                .add_observer(|ev: On<ValueChange<bool>>, mut log: ResMut<Bools>| {
                    log.0.push((ev.source, ev.value));
                })
                .add_observer(|ev: On<ValueChange<usize>>, mut log: ResMut<Indices>| {
                    log.0.push((ev.source, ev.value));
                })
                .add_observer(|ev: On<ValueChange<Vec4>>, mut log: ResMut<Vecs>| {
                    log.0.push((ev.source, ev.value, ev.is_final));
                })
                .add_observer(|ev: On<ColorChange>, mut log: ResMut<Colors>| {
                    log.0.push((ev.entity, ev.value, ev.is_final));
                })
                .add_observer(|ev: On<SearchChanged>, mut log: ResMut<Searches>| {
                    log.0.push((ev.entity, ev.text.clone()));
                });
        },
    )
}

pub fn changes(ui: &UiDriver) -> Vec<(Entity, f32, bool)> {
    ui.world().resource::<Changes>().0.clone()
}

pub fn clear(ui: &mut UiDriver) {
    ui.world_mut().resource_mut::<Changes>().0.clear();
    ui.world_mut().resource_mut::<Bools>().0.clear();
    ui.world_mut().resource_mut::<Indices>().0.clear();
    ui.world_mut().resource_mut::<Vecs>().0.clear();
    ui.world_mut().resource_mut::<Colors>().0.clear();
    ui.world_mut().resource_mut::<Searches>().0.clear();
}

pub fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-4 * a.abs().max(b.abs()).max(1.0)
}

pub mod shell;
pub mod workspace;
