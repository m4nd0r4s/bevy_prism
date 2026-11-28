// Painel de vidro do exemplo `material2d`: transparência (blend = AlphaBlend) e o hook
// `vertex2d()` balançando o painel no mundo.
import bevy_prism::surface2d::{Surface2dInput, Surface2d, default_surface2d, Vertex2dInput, Vertex2dOut, default_vertex2d};
import prism_generated::glass2d;

fn vertex2d(in: Vertex2dInput) -> Vertex2dOut {
    var o = default_vertex2d(in);
    o.world_position.y = o.world_position.y + sin(in.time * 1.3) * glass2d::params.bob;
    return o;
}

fn surface2d(in: Surface2dInput) -> Surface2d {
    var s = default_surface2d();
    let shine = smoothstep(0.08, 0.0, abs(in.uv.x - in.uv.y * 0.6 - 0.15));
    s.color = glass2d::params.tint.rgb;
    s.alpha = glass2d::params.tint.a;
    s.emissive = vec3<f32>(shine * 0.6);
    return s;
}
