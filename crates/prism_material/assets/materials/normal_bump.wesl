// USER module of tests/uv_normals.rs (`Bump`): `bevy_prism::uv::normal_from_height` against its
// analytic value. The height is a linear function of the world position, `h = a . p`, so the
// bump normal of a surface with normal `n` is `normalize(n - k * (a - n * dot(n, a)))` (the
// surface gradient of `h`): the same value, found with no derivatives. Unlit; the normal is the
// pixel (`n * 0.5 + 0.5`). mode 0: `normal_from_height`; 1: the analytic value; 2: the plain
// normal (a control).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::uv::normal_from_height;
import prism_generated::bump;

const A: vec3<f32> = vec3<f32>(0.7, -0.3, 0.2);
const K: f32 = 0.8;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let n = normalize(in.world_normal);
    let h = dot(A, in.world_position);
    var out = n;
    if bump::params.mode == 0u {
        out = normal_from_height(h, in.world_position, n, K);
    } else if bump::params.mode == 1u {
        out = normalize(n - K * (A - n * dot(n, A)));
    }
    s.base_color = vec3<f32>(0.0);
    s.emissive = out * 0.5 + vec3<f32>(0.5);
    return s;
}
