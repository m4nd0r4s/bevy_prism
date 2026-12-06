// User module of the `ArenaFloor` material (examples/spell_arena.rs): the stone of a circular arena at night.
// Everything is computed from the world position, in polar coordinates around the arena's center:
//   * radial flagstones (rings of cells, more cells in the outer rings), polished and a little wet,
//   * three rune rings and twelve spokes inlaid in the stone, glowing a cold white,
//   * a sigil under each caster (two circles and ticks) in the caster's element color,
//   * the pulses of the impacts: a ring of light that runs out over the stone from where a spell landed,
//     in the color of the shield that was hit, and a short flare under the hit.
//
// `arena`: x radius (m), y rune glow, z wetness 0..1, w unused.
// `sigil{i}`: xz position of caster i, z how awake it is (0..1). `tone{i}`: its element color.
// `pulse{i}`: xz where it landed, z seconds since (large at rest), w strength. `pcol{i}`: its color.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface, NORMAL_SPACE_WORLD};
import bevy_prism::noise::{fbm2, simplex2};
import bevy_prism::random::hash21;
import prism_generated::arena_floor;

const TAU: f32 = 6.2831853;

// Distance to a circle of radius `r0` around `c` (in meters).
fn ring_d(p: vec2<f32>, c: vec2<f32>, r0: f32) -> f32 {
    return abs(length(p - c) - r0);
}

fn line(d: f32, w: f32) -> f32 {
    return 1.0 - smoothstep(w, w + 0.03, d);
}

fn sigil(p: vec2<f32>, s: vec4<f32>, tone: vec3<f32>) -> vec3<f32> {
    let c = s.xy;
    let d0 = ring_d(p, c, 1.95);
    let d1 = ring_d(p, c, 1.55);
    let rel = p - c;
    let a = atan2(rel.y, rel.x);
    // Eight ticks between the two circles.
    let tick_a = abs(fract(a / TAU * 8.0 + 0.5) - 0.5) * TAU / 8.0 * length(rel);
    let in_band = smoothstep(1.55, 1.6, length(rel)) * (1.0 - smoothstep(1.9, 1.95, length(rel)));
    let ticks = line(tick_a, 0.025) * in_band;
    let k = line(d0, 0.035) + 0.7 * line(d1, 0.02) + 0.6 * ticks;
    return tone * k * (0.35 + 1.4 * s.z);
}

fn pulse(p: vec2<f32>, q: vec4<f32>, col: vec3<f32>) -> vec3<f32> {
    let d = length(p - q.xy);
    let age = q.z;
    let front = age * 7.5;
    let r = (d - front) * 1.3;
    let ring = exp(-r * r) * exp(-age * 1.7);
    let flare = exp(-d * 0.55) * exp(-age * 4.5);
    return col * (ring * 1.7 + flare * 1.2) * q.w;
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let P = arena_floor::params;
    let p = in.world_position.xz;
    let r = length(p);
    let th = atan2(p.y, p.x);

    // Radial flagstones: rings 1.55 m wide, each with a whole number of cells.
    let ring_w = 1.55;
    let ring_i = floor(r / ring_w);
    let r_mid = (ring_i + 0.5) * ring_w;
    let n_cells = max(6.0, floor(TAU * r_mid / 1.9));
    let ang = (th / TAU + 0.5) * n_cells;
    let cell = vec2<f32>(ring_i, floor(ang));
    let e_r = min(fract(r / ring_w), 1.0 - fract(r / ring_w)) * ring_w;
    let e_a = min(fract(ang), 1.0 - fract(ang)) * (TAU * r / n_cells);
    let edge = min(e_r, e_a);
    let on_stone = smoothstep(0.025, 0.05, edge);
    let h = hash21(cell);
    let h2 = hash21(cell + vec2<f32>(5.0, 11.0));
    let grain = simplex2(p * 7.0 + cell * 2.0) * 0.5 + 0.5;
    let mottle = fbm2(p * 0.5, 3, 2.0, 0.5) * 0.5 + 0.5;
    var stone = mix(P.stone_a.rgb, P.stone_b.rgb, h) * (0.78 + 0.32 * grain) * (0.8 + 0.4 * mottle);
    let grout = P.stone_a.rgb * 0.18;
    var c = mix(grout, stone, on_stone);

    // Rune rings and spokes, inlaid.
    let rune_d = min(min(abs(r - 3.2), abs(r - 6.1)), abs(r - P.arena.x + 0.35));
    let spokes = abs(fract(th / TAU * 12.0 + 0.5) - 0.5) * TAU / 12.0 * r;
    let spoke_mask = smoothstep(3.3, 3.45, r) * (1.0 - smoothstep(5.95, 6.1, r));
    let marks = line(rune_d, 0.03) + 0.7 * line(spokes, 0.02) * spoke_mask;
    // Tiny notches along the outer ring.
    let notch = line(abs(fract(th / TAU * 96.0) - 0.5) * TAU / 96.0 * r, 0.03)
        * (1.0 - smoothstep(0.16, 0.2, abs(r - P.arena.x + 0.7)));
    let rune_col = vec3<f32>(0.55, 0.7, 1.0);
    var glow = rune_col * (marks + 0.6 * notch) * P.arena.y * (0.8 + 0.2 * sin(in.time * 1.3 + r * 0.7));

    // Sigils under the casters, and the pulses of the impacts.
    glow += sigil(p, arena_floor::params.sigil0, arena_floor::params.tone0.rgb);
    glow += sigil(p, arena_floor::params.sigil1, arena_floor::params.tone1.rgb);
    glow += sigil(p, arena_floor::params.sigil2, arena_floor::params.tone2.rgb);
    glow += pulse(p, arena_floor::params.pulse0, arena_floor::params.pcol0.rgb);
    glow += pulse(p, arena_floor::params.pulse1, arena_floor::params.pcol1.rgb);
    glow += pulse(p, arena_floor::params.pulse2, arena_floor::params.pcol2.rgb);

    // Inlays are metal: darker diffuse, a bright groove.
    c = mix(c, c * 0.35, clamp(marks, 0.0, 1.0));
    s.base_color = c;
    s.emissive = glow * on_stone * 1.0 + glow * 0.0;
    s.roughness = mix(0.28, 0.55, grain * (1.0 - P.arena.z)) * (0.8 + 0.4 * h2);
    s.reflectance = 0.55;
    s.occlusion = mix(0.5, 1.0, on_stone);
    let bevel = 1.0 - smoothstep(0.03, 0.12, edge);
    let toward = normalize(vec2<f32>(fract(r / ring_w) - 0.5, fract(ang) - 0.5) + 1e-4);
    var n = vec3<f32>(toward.x * bevel * 0.35, 1.0, toward.y * bevel * 0.35);
    s.normal = normalize(n);
    s.normal_space = NORMAL_SPACE_WORLD;
    return s;
}
