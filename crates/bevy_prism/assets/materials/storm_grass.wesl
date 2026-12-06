// User module of the `CoastGrass` material (storm_coast example), drawn with GpuInstances: each
// instance is a blade from the buffer compacted by the per-camera culling. The wind comes from the
// `Wind` global, the same one the culling kernel, the sea and the rain's force field are driven by.
// Adapted from `grass.wesl`: dusk colors, wet blades, a stronger bend.
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex};
import bevy_prism::globals::wind::wind;
import bevy_prism::math::rotate_y;
import bevy_prism::random::{xxhash32_2, u32_to_unit};
import bevy_prism::noise::simplex2;
import prism_generated::coast_grass;

struct Varyings {
    height01: f32,
    tint: f32,
    meadow: f32,
    sway: f32,
}

fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut {
    let b = coast_grass::blades[in.instance_index];
    var out = default_vertex(in);
    let h = in.local_position.y;
    let x = in.local_position.x;
    // Fast flutter, proportional to the wind.
    let flutter = sin(wind.time * 6.0 + b.position.x * 1.7 + b.position.z * 1.1) * 0.14 * wind.strength;
    let lean = b.lean + flutter;
    // The blade in its own space: x goes across, y goes up, it bends toward +z (lean).
    let p = vec3<f32>(x * b.width, h * b.height * (1.0 - 0.25 * lean * lean * h), lean * b.height * h * h);
    var world = b.position + rotate_y(p, b.facing);
    // The gust (from the kernel) bends the tip downwind and lowers it a little.
    let w = b.sway * b.height * h * h;
    world += vec3<f32>(wind.dir.x * w, -0.5 * w * w / max(b.height, 0.05), wind.dir.y * w);
    out.world_position = world;
    // Normal of the curve, rounded across the blade and pulled upward (softer lighting).
    let n = rotate_y(normalize(vec3<f32>(x * 1.8, -2.0 * lean * h, 1.0)), b.facing);
    out.world_normal = normalize(mix(n, vec3<f32>(0.0, 1.0, 0.0), 0.4));
    (*v).height01 = h;
    // Stable per-blade variation (the order in `blades` changes every frame).
    (*v).tint = u32_to_unit(xxhash32_2(bitcast<vec2<u32>>(b.position.xz)));
    (*v).meadow = simplex2(b.position.xz * 0.05) * 0.5 + 0.5;
    (*v).sway = b.sway;
    return out;
}

fn surface(in: SurfaceInput, v: Varyings) -> Surface {
    var s = default_surface();
    let h = v.height01;
    var c = mix(coast_grass::params.base.rgb, coast_grass::params.tip.rgb, smoothstep(0.0, 1.0, h));
    c *= 0.7 + 0.6 * v.tint;
    // Patches of bluer, wetter grass and of paler, drier grass.
    c = mix(c * vec3<f32>(0.75, 0.92, 1.0), c * vec3<f32>(1.3, 1.1, 0.7), smoothstep(0.3, 0.85, v.meadow));
    c = mix(c, coast_grass::params.dry.rgb * (0.5 + 0.5 * h), smoothstep(0.86, 1.0, v.tint));
    // Gusted blades turn their silvery undersides to the light.
    c = mix(c, c * vec3<f32>(1.25, 1.35, 1.5) + vec3<f32>(0.01, 0.014, 0.018), smoothstep(0.5, 1.4, v.sway) * h * 0.6);
    s.base_color = c;
    s.occlusion = mix(0.2, 1.0, smoothstep(0.0, 0.7, h));
    // Rain-wet blades shine.
    s.roughness = 0.38;
    s.reflectance = 0.5;
    s.subsurface = 0.35;
    return s;
}
