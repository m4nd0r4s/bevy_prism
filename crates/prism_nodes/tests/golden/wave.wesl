// Generated from materials/wave.pgraph (surface@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface, VertexInput, VertexOut, default_vertex, local_to_world};
import prism_generated::wave;

struct Varyings {
    height: f32,
}

fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut {
    var o = default_vertex(in);
    let wave_2 = sin(in.uv.x * 6.2831855 + in.time);
    let height = wave_2 * wave::params.amp;
    o.world_position = local_to_world(in, in.local_position + in.local_normal * height);
    (*v).height = height;
    return o;
}

fn surface(in: SurfaceInput, v: Varyings) -> Surface {
    var s = default_surface();
    s.base_color = mix(wave::params.tint.rgb, vec3<f32>(1.0, 1.0, 1.0), saturate(v.height));
    return s;
}
