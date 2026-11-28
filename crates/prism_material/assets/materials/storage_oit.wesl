// USER module of `StorageOit` (tests/storage_limit.rs, prism-aov.38): transparent (OIT on the
// camera) with four `#[storage(read)]`.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::storage_oit;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    s.base_color = vec3<f32>(storage_oit::s0[0] + storage_oit::s1[0] + storage_oit::s2[0] + storage_oit::s3[0]);
    s.alpha = 0.5;
    return s;
}
