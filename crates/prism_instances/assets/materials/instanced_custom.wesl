// USER module of `InstancedCustom` (tests/surface_instances_custom.rs; model = Custom): the
// surface()/vertex() of instanced.wesl and custom lighting (3-step diffuse + light_std specular,
// binarized shadow) so the instanced path (GpuInstances) uses the light@1 loop.
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex};
import bevy_prism::light::{LightInput, AmbientInput};
import bevy_prism::light_std::{lambert, specular_ggx, standard_ambient};
import prism_generated::instanced_custom;

fn vertex(in: VertexInput) -> VertexOut {
    var out = default_vertex(in);
    out.world_position += instanced_custom::placements[in.instance_index + in.tag].xyz;
    return out;
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = instanced_custom::colors[in.instance_index + in.tag].rgb;
    s.roughness = instanced_custom::params.roughness;
    return s;
}

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    var l2 = l;
    l2.shadow = step(0.5, l.shadow);
    let n_dot_l = saturate(dot(l.N, l.L));
    let band = floor(n_dot_l * 3.0 + 0.5) / 3.0;
    return lambert(l2, s) * band / max(n_dot_l, 1e-4) + specular_ggx(l2, s);
}

fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    return standard_ambient(a, s) * 1.5;
}
