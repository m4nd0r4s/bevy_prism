// USER module of the reference material (tests/surface_reference.rs): reproduces a
// StandardMaterial from the params. surface@1 contract; nothing from bevy_pbr.
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex};
import prism_generated::ref_mat;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = ref_mat::params.base_color.rgb;
    s.alpha = ref_mat::params.base_color.a;
    s.metallic = ref_mat::params.metallic;
    s.roughness = ref_mat::params.roughness;
    s.reflectance = ref_mat::params.reflectance;
    s.emissive = ref_mat::params.emissive.rgb;
    // mode 1: 8×8 checkerboard alpha mask in UV (= the preview's nearest `checker` texture).
    if ref_mat::params.mode == 1u {
        let cell = vec2<u32>(floor(in.uv * 8.0));
        if ((cell.x + cell.y) & 1u) == 1u {
            s.alpha = 0.0;
        }
    }
    return s;
}

// Used only by the variant with a hook (ref_mat_hook): identity through the contract's path.
fn vertex(in: VertexInput) -> VertexOut {
    return default_vertex(in);
}
