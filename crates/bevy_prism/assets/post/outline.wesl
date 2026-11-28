// post_effects example: outline from depth and normal discontinuities (reads(depth, normal)).
// Edge if the depth of one of the 4 neighbors (`thickness` pixels away) differs by more than
// `depth_threshold` (relative) or if the normals diverge (dot < `normal_threshold`).
import bevy_prism::post::PostInput;
import bevy_prism::scene;
import prism_generated::outline::params;

fn post(in: PostInput) -> vec4<f32> {
    let f = in.frag_coord;
    let d = scene::depth_linear(f);
    let n = scene::normal(f);
    var edge = false;
    let offsets = array<vec2<f32>, 4>(vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0));
    for (var i = 0; i < 4; i++) {
        let p = vec4<f32>(clamp(f.xy + offsets[i] * params.thickness, vec2(0.5), in.size - 0.5), f.zw);
        let dn = scene::depth_linear(p);
        if abs(dn - d) > params.depth_threshold * min(d, dn) {
            edge = true;
        }
        if dot(scene::normal(p), n) < params.normal_threshold {
            edge = true;
        }
    }
    return select(in.color, params.color, edge);
}
