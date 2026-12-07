// Exported from materials/dissolve/dissolve.pgraph. This file is yours now; it no longer follows the graph.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface, VertexInput, VertexOut, default_vertex, local_to_world, local_to_world_normal};
import package::shaders::nodes::dissolve::dissolve_field;
import prism_generated::dissolve;

struct Varyings {
    local_pos: vec3<f32>,
}

fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut {
    var o = default_vertex(in);
    o.world_position = local_to_world(in, in.local_position);
    o.world_normal = normalize(local_to_world_normal(in, in.local_normal));
    (*v).local_pos = in.local_position;
    return o;
}

fn surface(in: SurfaceInput, v: Varyings) -> Surface {
    var s = default_surface();
    let field = dissolve_field(v.local_pos, dissolve::params.scale, dissolve::params.seed, dissolve::params.extent);
    let threshold = fma(dissolve::params.threshold, 0.86, 0.02);
    let d = field - threshold;
    let edge = 1.0 - smoothstep(0.0, dissolve::params.edge_width, d);
    let step_2 = step(0.0, d);
    let mul = edge * step_2;
    let base = dissolve::params.tint.rgb * fma(field, 0.7, 0.45) * (1.0 - mul * 0.85);
    let hot = pow(mul, 3.0);
    let hdr_edge = mix(dissolve::params.edge_a.rgb, dissolve::params.edge_b.rgb, hot) * mul * dissolve::params.glow;
    s.base_color = base;
    s.alpha = step_2;
    s.roughness = 0.55;
    s.emissive = hdr_edge;
    return s;
}
