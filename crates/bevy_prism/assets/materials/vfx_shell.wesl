// User module of the `ShockShell` material (vfx_explosion example): the explosion's shockwave. An
// unlit additive shell, bright at its rim (where it is seen edge-on) and thin in the middle. Its
// `tint` and `strength` are driven by the Vfx's `MeshFlash` track (`material_params`), so the shell
// takes the explosion's color and its brightness follows a curve.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::shock_shell;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let facing = abs(dot(normalize(in.world_normal), normalize(in.view_dir)));
    let rim = pow(1.0 - facing, shock_shell::params.rim);
    s.base_color = shock_shell::params.tint.rgb * shock_shell::params.strength;
    s.alpha = clamp(rim, 0.0, 1.0) * shock_shell::params.strength;
    return s;
}
