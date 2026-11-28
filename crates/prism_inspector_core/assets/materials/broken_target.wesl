// USER module of `BrokenTarget` (tests/material_quarantine.rs): a fixed color. The error is not
// here: the material's `specialize` declares an extra color target (with `#[variant] broken`) that
// the fragment does not write — naga accepts it, wgpu rejects it when creating the pipeline.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::broken_target;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = broken_target::params.color.rgb;
    return s;
}
