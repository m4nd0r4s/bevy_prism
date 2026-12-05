// The hand-written light `custom_forward.pgraph` forwards to.
import bevy_prism::surface::Surface;
import bevy_prism::light::{LightInput, AmbientInput};
import bevy_prism::shading::brdf::toon_steps;

fn light(l: LightInput, s: Surface) -> vec3<f32> {
    let lit = toon_steps(dot(l.N, l.L), 3.0, 0.08) * step(0.5, l.shadow);
    return s.base_color * lit * l.radiance;
}

fn ambient(a: AmbientInput, s: Surface) -> vec3<f32> {
    return s.base_color * a.diffuse_occlusion * 0.1;
}
