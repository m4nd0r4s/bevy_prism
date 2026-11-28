// Outline por descontinuidade de depth e de normal (tests/post_process.rs, exemplo
// `post_effects`): 4 vizinhos a `thickness` pixels; borda = `params.color`.
import bevy_prism::post::PostInput;
import bevy_prism::scene;
import prism_generated::outline::params;

fn post(in: PostInput) -> vec4<f32> {
    let f = in.frag_coord;
    let d = scene::depth_linear(f);
    let n = scene::normal(f);
    var edge = false;
    let offsets = array<vec2<f32>, 4>(
        vec2(1.0, 0.0), vec2(-1.0, 0.0), vec2(0.0, 1.0), vec2(0.0, -1.0)
    );
    for (var i = 0; i < 4; i++) {
        let p = vec4<f32>(clamp(f.xy + offsets[i] * params.thickness, vec2(0.5), in.size - 0.5), f.zw);
        let dn = scene::depth_linear(p);
        // Relativa: a mesma descontinuidade perto e longe.
        if abs(dn - d) > params.depth_threshold * min(d, dn) {
            edge = true;
        }
        @if(USE_NORMALS) {
            if dot(scene::normal(p), n) < params.normal_threshold {
                edge = true;
            }
        }
    }
    return select(in.color, params.color, edge);
}
