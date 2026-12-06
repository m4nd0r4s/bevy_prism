// User module of the `MeadowGrass` material (firefly_meadow example), drawn with GpuInstances from the
// buffer the per-camera culling compacts. Moonlit blades, bent by the `Meadow` global's wind, that glow
// where a firefly has landed: the kernel computed each blade's `glow` from the landing events, and
// here it becomes an HDR emission that rises with the height along the blade (the bloom takes it).
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex};
import bevy_prism::globals::meadow::meadow;
import bevy_prism::math::rotate_y;
import bevy_prism::random::{xxhash32_2, u32_to_unit};
import bevy_prism::noise::simplex2;
import prism_generated::meadow_grass;

struct Varyings {
    height01: f32,
    tint: f32,
    patch_k: f32,
    glow: f32,
}

fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut {
    let b = meadow_grass::blades[in.instance_index];
    var out = default_vertex(in);
    let h = in.local_position.y;
    let x = in.local_position.x;
    let flutter = sin(meadow.time * 4.0 + b.position.x * 1.7 + b.position.z * 1.1) * 0.1 * meadow.strength;
    let lean = b.lean + flutter;
    let p = vec3<f32>(x * b.width, h * b.height * (1.0 - 0.25 * lean * lean * h), lean * b.height * h * h);
    var world = b.position + rotate_y(p, b.facing);
    let w = b.sway * b.height * h * h;
    world += vec3<f32>(meadow.dir.x * w, -0.45 * w * w / max(b.height, 0.05), meadow.dir.y * w);
    out.world_position = world;
    let n = rotate_y(normalize(vec3<f32>(x * 1.8, -2.0 * lean * h, 1.0)), b.facing);
    out.world_normal = normalize(mix(n, vec3<f32>(0.0, 1.0, 0.0), 0.4));
    (*v).height01 = h;
    (*v).tint = u32_to_unit(xxhash32_2(bitcast<vec2<u32>>(b.position.xz)));
    (*v).patch_k = simplex2(b.position.xz * 0.05) * 0.5 + 0.5;
    (*v).glow = b.glow;
    return out;
}

fn surface(in: SurfaceInput, v: Varyings) -> Surface {
    var s = default_surface();
    let P = meadow_grass::params;
    let h = v.height01;
    var c = mix(P.base.rgb, P.tip.rgb, smoothstep(0.0, 1.0, h));
    c *= 0.7 + 0.6 * v.tint;
    c = mix(c * vec3<f32>(0.8, 0.95, 1.1), c * vec3<f32>(1.2, 1.1, 0.8), smoothstep(0.3, 0.85, v.patch_k));
    s.base_color = c;
    s.occlusion = mix(0.25, 1.0, smoothstep(0.0, 0.7, h));
    s.roughness = 0.55;
    s.reflectance = 0.35;
    s.subsurface = 0.5;
    // A landing lights the blades: the glow's color along the blade, strongest at the tips.
    let lit = v.glow * (0.15 + 0.85 * h * h);
    s.emissive = P.glow.rgb * lit * 2.6;
    return s;
}
