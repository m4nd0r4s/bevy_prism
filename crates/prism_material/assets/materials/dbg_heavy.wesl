// Módulo do USUÁRIO de `DbgHeavy` (tests/debug_views.rs, modo Complexity): o mesmo Surface do
// `dbg.wesl` mais várias funções da biblioteca (ruídos, worley, curl, cor), para o WGSL composto
// da variante ser bem maior.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::noise::{fbm3, ridged3, simplex3, worley3, curl3, domain_warp2, fbm2};
import bevy_prism::color::{hsv_to_rgb, rgb_to_hsv, blackbody, luminance};
import bevy_prism::sdf::{sd_torus, sd_capsule, op_smooth_union};
import prism_generated::dbg_heavy;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let p = in.world_position * 2.0;
    let n = fbm3(p, 4, 2.0, 0.5) + ridged3(p, 3, 2.0, 0.5) * 0.3 + simplex3(p) * 0.2;
    let w = worley3(p).x + curl3(p).y * 0.1 + fbm2(domain_warp2(in.uv * 4.0, 0.3), 3, 2.0, 0.5);
    let d = op_smooth_union(sd_torus(p, vec2<f32>(1.0, 0.3)), sd_capsule(p, vec3<f32>(0.0), vec3<f32>(0.0, 1.0, 0.0), 0.2), 0.1);
    let hsv = rgb_to_hsv(dbg_heavy::params.tint.rgb);
    let c = hsv_to_rgb(vec3<f32>(hsv.x, hsv.y, hsv.z)) + blackbody(1500.0 + 10.0 * d) * 0.0;
    s.base_color = c * (0.9 + 0.1 * clamp(n * 0.0 + w * 0.0 + luminance(c) * 0.0, 0.0, 1.0));
    s.roughness = 0.65;
    return s;
}
