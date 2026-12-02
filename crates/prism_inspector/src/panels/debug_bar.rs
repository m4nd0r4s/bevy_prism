//! Debug bar: view mode (the `F5` cycle, with the `bevy_dev_tools` overlay), NaN detector,
//! "1st NaN", pixel selection by **clicking on the scene** (ignores clicks on the UI; the cursor
//! becomes a physical pixel of the camera's target) and the summary of the pixel and NaN
//! reports.

use bevy::camera::RenderTarget;
use bevy::feathers::tokens;
use bevy::picking::hover::HoverMap;
use bevy::picking::pointer::PointerId;
use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use bevy::window::PrimaryWindow;
use prism_debug::DebugSettings;
use prism_inspector_core::{Inspector, InspectorCommand};

use super::InspectorUi;
use crate::view::{CurrentView, ViewCommand};
use crate::widgets::controls::button;
use crate::widgets::style::{InspectorFonts, TextStyle, bg, column, row, text};

/// The current mode text.
#[derive(Component)]
pub struct ModeText;

/// The pixel/NaN summary text.
#[derive(Component)]
pub struct ReportText;

/// Spawns the bar as a child of `parent`.
pub(crate) fn spawn(commands: &mut Commands, fonts: &InspectorFonts, parent: Entity) -> Entity {
    let bar = commands
        .spawn((
            Node {
                padding: UiRect::all(Val::Px(6.0)),
                ..column(4.0)
            },
            bg(tokens::PANE_HEADER_BG),
            ChildOf(parent),
            Name::new("prism_inspector: Debug bar"),
        ))
        .id();
    let r = commands.spawn((row(6.0), ChildOf(bar))).id();
    commands.spawn((text(fonts, "Debug", TextStyle::Normal), ChildOf(r)));
    commands.spawn((
        text(fonts, "mode lit", TextStyle::Mono),
        ModeText,
        ChildOf(r),
    ));
    button(commands, r, "Mode >", false).observe(
        |_: On<Activate>, mut out: MessageWriter<ViewCommand>| {
            out.write(ViewCommand::Cycle);
        },
    );
    button(commands, r, "NaN", false).observe(
        |_: On<Activate>, s: Res<DebugSettings>, mut out: MessageWriter<InspectorCommand>| {
            out.write(InspectorCommand::NanDetector(!s.nan_detector));
        },
    );
    button(commands, r, "1st NaN", false).observe(
        |_: On<Activate>, mut out: MessageWriter<InspectorCommand>| {
            out.write(InspectorCommand::SelectFirstNan);
        },
    );
    button(commands, r, "×", false).observe(
        |_: On<Activate>, mut out: MessageWriter<InspectorCommand>| {
            out.write(InspectorCommand::ClearSelection);
        },
    );
    commands.spawn((
        text(
            fonts,
            "click on the scene: pixel inspector",
            TextStyle::MonoDim,
        ),
        ReportText,
        ChildOf(bar),
    ));
    bar
}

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
    mut out: MessageWriter<InspectorCommand>,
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
            return;
        }
    }
}

pub(crate) fn update(
    current: Res<CurrentView>,
    settings: Res<DebugSettings>,
    inspector: Inspector,
    mut mode: Query<&mut Text, (With<ModeText>, Without<ReportText>)>,
    mut report: Query<&mut Text, (With<ReportText>, Without<ModeText>)>,
) {
    if let Ok(mut t) = mode.single_mut() {
        let s = format!(
            "mode {}{}",
            current.0.name(),
            if settings.nan_detector {
                " · NaN on"
            } else {
                ""
            }
        );
        if t.0 != s {
            t.0 = s;
        }
    }
    if let Ok(mut t) = report.single_mut() {
        let mut s = match inspector.pixel() {
            Some(p) => match p.visible_record() {
                Some(r) => {
                    // 2D fragments (`SurfaceMaterial2d`, `SpriteSurface`) have an alpha instead
                    // of a roughness (prism-0cz.42).
                    let (channel, value) = if r.pass.is_2d() {
                        ("alpha", r.surface.alpha)
                    } else {
                        ("rough", r.surface.roughness)
                    };
                    format!(
                        "pixel {:?}: {} fragment(s); visible {}{} (instance {}), base {:.3} {:.3} {:.3}, {} {:.3}{}",
                        p.pos,
                        p.fragments,
                        r.material_name.as_deref().unwrap_or("?"),
                        if r.pass.is_2d() { " (2D)" } else { "" },
                        r.input.instance_index,
                        r.surface.base_color.x,
                        r.surface.base_color.y,
                        r.surface.base_color.z,
                        channel,
                        value,
                        match r.lit {
                            Some(l) => format!(", lit {:.3} {:.3} {:.3}", l.x, l.y, l.z),
                            None => ", lit n/a".into(),
                        }
                    ) + &match r.surface.bad_fields() {
                        b if b.is_empty() => String::new(),
                        b => format!("\nNaN/Inf in Surface: {}", b.join(", ")),
                    }
                }
                None => format!("pixel {:?}: {} Prism fragment(s)", p.pos, p.fragments),
            },
            None => "click on the scene: pixel inspector".into(),
        };
        if let Some(n) = inspector.nan() {
            s.push_str(&format!(
                "\nNaN/Inf: {} fragment(s){}",
                n.count,
                n.first
                    .map(|f| format!(", first at ({}, {})", f.x, f.y))
                    .unwrap_or_default()
            ));
        }
        if t.0 != s {
            t.0 = s;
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
