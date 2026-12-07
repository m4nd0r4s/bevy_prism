// User module of the `Ground` material (examples/support/look.rs): paving, computed from the world
// position, for the showcase scenes. Running-bond flagstones with a bevel, a color and a small tilt of
// their own, grout, grain, and puddles: where the puddle noise is high the stone darkens and goes almost
// a mirror (roughness 0.04), so the lights and the fire of a scene shimmer in it.
//
// `tile`: x width, y depth, z grout width (m), w bevel (m). `wet`: x roughness of the dry stone,
// y puddle coverage 0..1, z puddle size (m), w wetness of the whole floor 0..1.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface, NORMAL_SPACE_WORLD};
import bevy_prism::noise::{fbm2, simplex2};
import bevy_prism::random::hash21;
import prism_generated::ground_flags;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let P = ground_flags::params;
    let p = in.world_position.xz;
    // Running bond: every other row is shifted by half a tile.
    let row = floor(p.y / P.tile.y);
    let shifted = p.x / P.tile.x + 0.5 * (row - 2.0 * floor(row * 0.5));
    let cell = vec2<f32>(floor(shifted), row);
    let local = vec2<f32>(fract(shifted) * P.tile.x, (p.y / P.tile.y - row) * P.tile.y);
    let edge = min(min(local.x, P.tile.x - local.x), min(local.y, P.tile.y - local.y));
    let h = hash21(cell);
    let h2 = hash21(cell + vec2<f32>(13.0, 7.0));
    let on_stone = smoothstep(P.tile.z * 0.5, P.tile.z * 0.5 + 0.02, edge);

    // Stone: a color between two tones per tile, grain, a fine mottling.
    let grain = simplex2(p * 9.0 + cell * 3.0) * 0.5 + 0.5;
    let mottle = fbm2(p * 0.6, 3, 2.0, 0.5) * 0.5 + 0.5;
    var stone = mix(P.tile_a.rgb, P.tile_b.rgb, h) * (0.8 + 0.3 * grain) * (0.85 + 0.3 * mottle);
    stone *= 0.9 + 0.2 * h2;

    // Puddles: low-frequency noise above a threshold, bigger where `coverage` is higher.
    let pud_n = fbm2(p / P.wet.z + vec2<f32>(4.0, 9.0), 4, 2.0, 0.5) * 0.5 + 0.5;
    let puddle = smoothstep(1.0 - P.wet.y, 1.0 - P.wet.y + 0.08, pud_n);
    let wet = saturate(P.wet.w + puddle);

    var c = mix(P.grout.rgb, stone, on_stone);
    c *= mix(1.0, 0.45, wet);
    s.base_color = c;
    s.roughness = mix(mix(P.wet.x, 0.3, P.wet.w), 0.04, puddle);
    s.reflectance = mix(0.4, 0.55, wet);
    // A small tilt per tile (random reflections) and a bevel toward the grout.
    let bevel = 1.0 - smoothstep(P.tile.z * 0.5, P.tile.z * 0.5 + P.tile.w, edge);
    let tilt = (vec2<f32>(h, h2) - 0.5) * 0.05 * (1.0 - puddle);
    let toward = normalize(vec2<f32>(local.x - P.tile.x * 0.5, local.y - P.tile.y * 0.5) + 1e-4);
    var n = vec3<f32>(tilt.x + toward.x * bevel * 0.5, 1.0, tilt.y + toward.y * bevel * 0.5);
    n = normalize(n);
    s.normal = n;
    s.normal_space = NORMAL_SPACE_WORLD;
    s.occlusion = mix(0.55, 1.0, on_stone);
    return s;
}
