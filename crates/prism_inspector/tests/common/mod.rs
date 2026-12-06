//! Shared by the `kit_*` tests: the rig, a log of what the widgets sent, and small readers.
#![allow(dead_code)]

use bevy::prelude::*;
use bevy::ui_widgets::ValueChange;
use prism_inspector::testing::{UiConfig, UiDriver};

/// Every `ValueChange<f32>` the kit's widgets triggered: `(source, value, is_final)`.
#[derive(Resource, Default)]
pub struct Changes(pub Vec<(Entity, f32, bool)>);

impl Changes {
    pub fn finals(&self) -> usize {
        self.0.iter().filter(|c| c.2).count()
    }
}

/// A rig of `size` at display scale `dpr` that logs `ValueChange<f32>`.
pub fn rig(name: &str, size: Vec2, dpr: f32) -> Option<UiDriver> {
    UiDriver::new(
        name,
        UiConfig {
            size,
            dpr,
            ..default()
        },
        |app| {
            app.init_resource::<Changes>().add_observer(
                |ev: On<ValueChange<f32>>, mut log: ResMut<Changes>| {
                    log.0.push((ev.source, ev.value, ev.is_final));
                },
            );
        },
    )
}

pub fn changes(ui: &UiDriver) -> Vec<(Entity, f32, bool)> {
    ui.world().resource::<Changes>().0.clone()
}

pub fn clear(ui: &mut UiDriver) {
    ui.world_mut().resource_mut::<Changes>().0.clear();
}

pub fn near(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-4 * a.abs().max(b.abs()).max(1.0)
}
