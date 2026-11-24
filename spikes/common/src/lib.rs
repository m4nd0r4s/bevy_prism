//! Utilitários partilhados pelos spikes (app headless que sai sozinho, etc.).
use bevy::prelude::*;

/// Fecha o app depois de `frames` frames (para spikes rodarem sem interação).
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
