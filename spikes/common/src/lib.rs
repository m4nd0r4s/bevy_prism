//! Utilities shared by the spikes (headless app that exits on its own, etc.).
use bevy::prelude::*;

/// Closes the app after `frames` frames (so spikes run without interaction).
pub struct ExitAfterFrames(pub u32);

impl Plugin for ExitAfterFrames {
    fn build(&self, app: &mut App) {
        let limit = self.0;
        app.add_systems(Update, move |mut n: Local<u32>, mut exit: MessageWriter<AppExit>| {
            *n += 1;
            if *n >= limit {
                exit.write(AppExit::Success);
            }
        });
    }
}
