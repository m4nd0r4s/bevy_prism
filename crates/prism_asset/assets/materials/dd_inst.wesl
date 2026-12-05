// User module of the instance twins (tests/dynamic_data.rs): the color and the wetness of each
// entity come from the `#[instance]` array (a typed component, or a dynamic `DynamicInstance`).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::dd_inst;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let inst = dd_inst::instance_at(in.tag);
    s.base_color = inst.color.rgb;
    s.roughness = mix(dd_inst::params.roughness, 0.08, inst.wet);
    return s;
}
