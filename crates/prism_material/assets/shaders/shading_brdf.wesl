// Test kernel for the built-in shading models (tests/shading_brdf.rs): evaluates the light() of
// bevy_prism::shading::{toon, foliage, cloth} in random directions, against the same computation on the CPU.
// `dirs[3i..3i+3]` = N, V, L (L.w = kind); `surf` = [base_color + metallic, (roughness,
// reflectance, thickness, shadow), each model's custom (toon, foliage, cloth)].
// Output: out[3i + m] = light() of model m (0 toon, 1 foliage, 2 cloth).
import prism_generated::shading_brdf::{dirs, surf, out};
import bevy_prism::surface::{Surface, default_surface};
import bevy_prism::light::LightInput;
import bevy_prism::shading::{toon, foliage, cloth};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i * 3u >= arrayLength(&dirs) {
        return;
    }
    var l: LightInput;
    l.N = dirs[3u * i].xyz;
    l.V = dirs[3u * i + 1u].xyz;
    l.L = dirs[3u * i + 2u].xyz;
    l.kind = u32(dirs[3u * i + 2u].w);
    l.index = 0u;
    l.radiance = vec3<f32>(1.0, 0.8, 0.6);
    l.world_position = vec3<f32>(0.0);
    var s = default_surface();
    s.base_color = surf[0].xyz;
    s.metallic = surf[0].w;
    s.roughness = surf[1].x;
    s.reflectance = surf[1].y;
    s.thickness = surf[1].z;
    l.shadow = surf[1].w;
    s.custom = surf[2];
    out[3u * i] = vec4<f32>(toon::light(l, s), 0.0);
    s.custom = surf[3];
    out[3u * i + 1u] = vec4<f32>(foliage::light(l, s), 0.0);
    s.custom = surf[4];
    out[3u * i + 2u] = vec4<f32>(cloth::light(l, s), 0.0);
}
