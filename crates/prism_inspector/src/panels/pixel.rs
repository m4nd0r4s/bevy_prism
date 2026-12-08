//! Pixel selection by **clicking on the scene** (ignores clicks on the UI; the cursor becomes a
//! physical pixel of the camera's target). This was the Debug bar's module: the bar itself is gone
//! (U3), its view mode, NaN detector and pixel and NaN reports are in the status bar
//! ([`crate::shell::status`]) and the palette.

use bevy::camera::RenderTarget;
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::PointerId;
use bevy::prelude::*;
use bevy::window::PrimaryWindow;
use prism_inspector_core::InspectorCommand;

use super::InspectorUi;

/// Physical pixel **in the camera's target** under the cursor (logical position in the window).
/// The target can be the window or the offscreen image shown fullscreen (the scale comes from the
/// target size). `None` outside the camera's viewport.
pub fn cursor_to_pixel(
    window_logical: Vec2,
    target_physical: UVec2,
    viewport: Option<URect>,
    cursor: Vec2,
) -> Option<UVec2> {
    if window_logical.x <= 0.0 || window_logical.y <= 0.0 {
        return None;
    }
    let p = (cursor / window_logical * target_physical.as_vec2()).floor();
    if p.x < 0.0 || p.y < 0.0 {
        return None;
    }
    let p = p.as_uvec2().min(target_physical.saturating_sub(UVec2::ONE));
    let vp = viewport.unwrap_or(URect::from_corners(UVec2::ZERO, target_physical));
    (p.x >= vp.min.x && p.y >= vp.min.y && p.x < vp.max.x && p.y < vp.max.y).then_some(p)
}

/// Left click on the scene (not on the UI) → `SelectPixel` on the 3D camera under the cursor.
#[allow(clippy::too_many_arguments)]
fn click_to_select(
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    hover: Option<Res<HoverMap>>,
    nodes: Query<(), With<ComputedNode>>,
    cameras: Query<(Entity, &Camera, &RenderTarget), With<Camera3d>>,
    ui: Res<InspectorUi>,
    picker: Option<Res<super::vfx::VfxPanelState>>,
    scale: Res<UiScale>,
    mut out: MessageWriter<InspectorCommand>,
    mut clicked: MessageWriter<super::pixel_card::ScenePixelClicked>,
) {
    if !ui.open || !mouse.is_some_and(|m| m.just_pressed(MouseButton::Left)) {
        return;
    }
    // The VFX panel's particle picker takes the click.
    if picker.is_some_and(|p| p.pick_armed) {
        return;
    }
    let Ok(window) = windows.single() else { return };
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    // Over the inspector UI: not a click on the scene.
    if let Some(h) = hover
        && h.get(&PointerId::Mouse)
            .is_some_and(|m| m.keys().any(|e| nodes.contains(*e)))
    {
        return;
    }
    let mut cams: Vec<_> = cameras.iter().filter(|(_, c, _)| c.is_active).collect();
    cams.sort_by_key(|(_, c, _)| c.order);
    for (e, cam, _) in cams {
        let Some(size) = cam.physical_target_size() else {
            continue;
        };
        let vp = cam.physical_viewport_rect();
        if let Some(pos) = cursor_to_pixel(window.size(), size, vp, cursor) {
            out.write(InspectorCommand::SelectPixel { camera: e, pos });
            clicked.write(super::pixel_card::ScenePixelClicked {
                camera: e,
                pos,
                ui: cursor / scale.0.max(0.01),
            });
            return;
        }
    }
}

pub(crate) fn build(app: &mut App) {
    app.add_systems(Update, click_to_select);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_maps_to_target_pixels() {
        // 1280×720 logical window, target (Retina window or offscreen image) 2560×1440.
        let t = UVec2::new(2560, 1440);
        let w = Vec2::new(1280.0, 720.0);
        assert_eq!(
            cursor_to_pixel(w, t, None, Vec2::new(640.0, 360.0)),
            Some(UVec2::new(1280, 720))
        );
        assert_eq!(
            cursor_to_pixel(w, t, None, Vec2::new(1279.9, 719.9)),
            Some(UVec2::new(2559, 1439))
        );
        // Split screen: the right camera only accepts its half.
        let right = URect::new(1280, 0, 2560, 1440);
        assert_eq!(
            cursor_to_pixel(w, t, Some(right), Vec2::new(100.0, 10.0)),
            None
        );
        assert_eq!(
            cursor_to_pixel(w, t, Some(right), Vec2::new(700.0, 10.0)),
            Some(UVec2::new(1400, 20))
        );
    }
}
