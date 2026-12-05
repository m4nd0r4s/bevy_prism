// USER module of tests/scene_spaces.rs (`Spaces`): the view and clip transforms of
// `bevy_prism::scene` (the shader graph's `Transform`) as residuals that must be zero: the pixel
// is black where the transform behaves as the camera says, and `check = 8` is a control that is
// not zero. Unlit, so the emissive is the pixel.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::scene::{
    camera_position, camera_forward, world_to_view, view_to_world, world_to_view_dir,
    view_to_world_dir, world_to_clip, clip_to_world, delta_time,
};
import prism_generated::spaces;

fn residual(in: SurfaceInput, check: u32) -> f32 {
    let p = in.world_position;
    switch check {
        // A position to view space and back.
        case 0u: { return length(view_to_world(world_to_view(p)) - p); }
        // A position to clip space and back (with the perspective divide).
        case 1u: { return length(clip_to_world(world_to_clip(p)) - p); }
        // The camera is the origin of view space.
        case 2u: { return length(world_to_view(camera_position())); }
        // The camera looks down -z of view space, both ways.
        case 3u: { return length(world_to_view_dir(camera_forward()) - vec3<f32>(0.0, 0.0, -1.0)); }
        case 4u: { return length(view_to_world_dir(vec3<f32>(0.0, 0.0, -1.0)) - camera_forward()); }
        // A perspective projection puts the distance along the view in `w`.
        case 5u: { return abs(world_to_clip(p).w + world_to_view(p).z); }
        // A direction keeps its length (the view matrix is a rigid motion).
        case 6u: { return abs(length(world_to_view_dir(in.world_normal)) - 1.0); }
        // The frame time is a small positive number.
        case 7u: { return select(0.0, 1.0, delta_time() < 0.0 || delta_time() > 1.0); }
        // Control: the distance along the view, which is not zero.
        case 8u: { return -world_to_view(p).z * 0.1; }
        // The probe itself: a residual of zero is black.
        case 9u: { return 0.0; }
        default: { return 1.0; }
    }
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = vec3<f32>(0.0);
    // 50 levels per unit: one 8-bit step is a residual of 0.08.
    s.emissive = vec3<f32>(clamp(residual(in, spaces::params.check) * 50.0, 0.0, 1.0));
    return s;
}
