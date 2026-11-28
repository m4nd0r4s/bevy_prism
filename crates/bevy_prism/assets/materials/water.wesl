// User module of the `Water` material (water example).
// - vertex(): sum of three directional waves, with the analytic normal (partial derivatives).
// - surface(): depth fade from the prepass depth (bevy_prism::scene), specular transmission,
//   fine noise ripples and foam where the water is shallow.
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex, NORMAL_SPACE_WORLD};
import bevy_prism::scene::{scene_depth_linear, fragment_depth_linear};
import bevy_prism::noise::{simplex2, fbm2};
import prism_generated::water;

// (direction, wavelength, speed, weight)
fn wave(p: vec2<f32>, t: f32, dir: vec2<f32>, len: f32, speed: f32) -> vec3<f32> {
    let k = 6.2831853 / len;
    let d = normalize(dir);
    let phase = k * dot(d, p) - t * speed * k;
    // (height, d/dx, d/dz)
    return vec3<f32>(sin(phase), k * cos(phase) * d.x, k * cos(phase) * d.y);
}

fn waves(p: vec2<f32>, t: f32) -> vec3<f32> {
    return wave(p, t, vec2<f32>(1.0, 0.3), 7.0, 1.2) * 1.0
        + wave(p, t, vec2<f32>(-0.4, 1.0), 4.3, 0.9) * 0.6
        + wave(p, t, vec2<f32>(0.7, -0.8), 2.1, 0.7) * 0.3;
}

fn vertex(in: VertexInput) -> VertexOut {
    var out = default_vertex(in);
    let w = waves(out.world_position.xz, in.time) * water::params.wave_amp;
    out.world_position.y += w.x;
    out.world_normal = normalize(vec3<f32>(-w.y, 1.0, -w.z));
    return out;
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    // How much water lies between the surface and the bottom (along the view direction, in meters).
    let depth = max(scene_depth_linear(in.frag_coord) - fragment_depth_linear(in.frag_coord), 0.0);
    let fade = saturate(depth / water::params.fade_distance);
    let t = in.time;

    // Fine ripples: gradient of two noises moving in different directions.
    let p = in.world_position.xz;
    let e = 0.05;
    let r0 = fbm2(p * 0.8 + vec2<f32>(t * 0.15, t * 0.05), 3, 2.0, 0.5) + simplex2(p * 3.1 - vec2<f32>(t * 0.1, -t * 0.2)) * 0.4;
    let rx = fbm2((p + vec2<f32>(e, 0.0)) * 0.8 + vec2<f32>(t * 0.15, t * 0.05), 3, 2.0, 0.5) + simplex2((p + vec2<f32>(e, 0.0)) * 3.1 - vec2<f32>(t * 0.1, -t * 0.2)) * 0.4;
    let rz = fbm2((p + vec2<f32>(0.0, e)) * 0.8 + vec2<f32>(t * 0.15, t * 0.05), 3, 2.0, 0.5) + simplex2((p + vec2<f32>(0.0, e)) * 3.1 - vec2<f32>(t * 0.1, -t * 0.2)) * 0.4;
    let slope = vec2<f32>(rx - r0, rz - r0) / e * 0.025;
    let n = normalize(in.world_normal + vec3<f32>(-slope.x, 0.0, -slope.y));

    // Color: shallow (turquoise, almost pure transmission) → deep (dark, almost opaque).
    var c = mix(water::params.shallow.rgb, water::params.deep.rgb, smoothstep(0.0, 1.0, fade));
    // Foam where there is almost no water (shoreline, around objects), broken up by noise.
    let foam_noise = simplex2(p * 4.0 + vec2<f32>(t * 0.3, 0.0)) * 0.5 + 0.5;
    let foam = (1.0 - smoothstep(0.0, 0.1 + 0.08 * foam_noise, depth)) * smoothstep(0.25, 0.6, foam_noise + 0.3);

    s.base_color = mix(c, water::params.foam.rgb, foam);
    s.roughness = mix(0.04, 0.6, foam);
    s.metallic = 0.0;
    s.reflectance = 0.35;   // F0 ≈ 0.02 (water)
    // Without an environment map, the ambient specular reflection makes the water milky: attenuate it.
    s.occlusion = mix(0.35, 1.0, foam);
    // Shallow: almost pure transmission (the shallow color only tints the bottom); deep: almost opaque and dark.
    s.transmission = (1.0 - 0.92 * pow(fade, 1.5)) * (1.0 - foam);
    s.thickness = 0.08;
    s.ior = 1.33;
    s.normal = normalize(mix(n, in.world_normal, foam));
    s.normal_space = NORMAL_SPACE_WORLD;
    return s;
}
