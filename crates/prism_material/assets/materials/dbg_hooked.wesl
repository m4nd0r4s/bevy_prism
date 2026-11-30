// USER module of `DbgHooked` (tests/debug_views.rs, `complexity_with_specialize_hook`): a plain
// Surface; the material's Rust `specialize` hook adds a fragment def.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::dbg_hooked;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = dbg_hooked::params.tint.rgb;
    s.roughness = 0.65;
    return s;
}
