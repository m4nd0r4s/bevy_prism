// neon_2d example: the background, one `SurfaceMaterial2d` on a big rectangle. Everything is computed from the
// world position and the time:
//   * a deep indigo gradient, and a nebula (domain-warped fbm) in magenta and cyan that drifts left,
//   * three layers of stars that scroll at different speeds (parallax) and twinkle,
//   * a ringed planet, dim, in the upper right,
//   * a perspective grid on the floor that runs toward the player, with a glow along the horizon.
// `look`: x the horizon's world y, y the grid's speed, z the scroll speed of the stars (px/s), w unused.
import bevy_prism::surface2d::{Surface2dInput, Surface2d, default_surface2d};
import bevy_prism::noise::{fbm2, simplex2};
import bevy_prism::random::hash21;
import prism_generated::neon_grid::params;

const TAU: f32 = 6.2831853;

fn star_layer(p: vec2<f32>, cell: f32, speed: f32, t: f32, seed: f32) -> f32 {
    let q = vec2<f32>(p.x + t * speed, p.y) / cell;
    let id = floor(q);
    let f = fract(q) - 0.5;
    let h = hash21(id + vec2<f32>(seed, seed * 1.7));
    let h2 = hash21(id + vec2<f32>(seed * 3.1, 9.0));
    if h < 0.72 {
        return 0.0;
    }
    let offset = (vec2<f32>(h2, fract(h * 7.31)) - 0.5) * 0.6;
    let r = length(f - offset) * cell;
    let size = 0.8 + 1.6 * h2;
    let twinkle = 0.6 + 0.4 * sin(t * (1.5 + 4.0 * h) + h * 40.0);
    return exp(-r * r / (size * size)) * twinkle * (0.5 + 1.5 * h2);
}

fn surface2d(in: Surface2dInput) -> Surface2d {
    var s = default_surface2d();
    let P = params;
    let p = in.world_position;
    let t = in.time;
    let horizon = P.look.x;

    // The gradient.
    let v = clamp((p.y + 450.0) / 900.0, 0.0, 1.0);
    var c = mix(P.bottom.rgb, P.top.rgb, v);

    // The nebula.
    let np = p * 0.0021 + vec2<f32>(t * 0.012, 0.0);
    let warp = vec2<f32>(fbm2(np * 1.4 + 3.0, 3, 2.0, 0.5), fbm2(np * 1.4 - 5.0, 3, 2.0, 0.5));
    let n = fbm2(np + warp * 0.7, 4, 2.0, 0.5) * 0.5 + 0.5;
    let cloud = smoothstep(0.42, 0.9, n);
    let hue = clamp(0.5 + 0.9 * (warp.x - warp.y), 0.0, 1.0);
    c += mix(P.nebula_a.rgb, P.nebula_b.rgb, hue) * cloud * (0.22 + 0.5 * v);

    // The planet: a dark disc with a thin bright rim, and a ring around it.
    let pc = vec2<f32>(440.0, 190.0);
    let rel = p - pc;
    let pr = length(rel);
    let disc = 1.0 - smoothstep(150.0, 152.0, pr);
    let limb = exp(-abs(pr - 150.0) / 5.0) * smoothstep(-0.3, 0.9, dot(normalize(rel + 1e-3), vec2<f32>(-0.7, 0.55)));
    let ring_p = vec2<f32>(rel.x, rel.y * 3.4);
    let ring_d = abs(length(ring_p) - 245.0);
    let in_front = select(1.0, 0.0, rel.y > 0.0 && pr < 150.0);
    let ring = exp(-ring_d / 4.0) * 0.45 * in_front + exp(-ring_d / 22.0) * 0.12 * in_front;
    let nrm = rel / 150.0;
    let lit = smoothstep(-0.3, 1.0, dot(nrm, normalize(vec2<f32>(-0.7, 0.55))));
    c = mix(c, vec3<f32>(0.02, 0.015, 0.06) + P.rim.rgb * 0.09 * lit * lit, disc);
    c += P.rim.rgb * limb * 0.9 + P.rim.rgb * ring * 0.8;

    // The stars, in three layers.
    let stars = star_layer(p, 88.0, P.look.z * 0.3, t, 1.0) + star_layer(p, 58.0, P.look.z * 0.7, t, 2.0)
        + star_layer(p, 38.0, P.look.z * 1.4, t, 3.0) * 0.8;
    c += vec3<f32>(0.75, 0.85, 1.0) * stars * (1.0 - disc);

    // The floor grid: lines that converge on the horizon and slide toward the camera.
    let below = horizon - p.y;
    if below > 0.0 {
        let depth = 260.0 / max(below, 4.0);
        let u = p.x / max(below, 4.0) * 0.22;
        let gv = depth - t * P.look.y;
        let lu = abs(fract(u) - 0.5);
        let lv = abs(fract(gv) - 0.5);
        let aa_u = max(fwidth(u), 0.002);
        let aa_v = max(fwidth(gv), 0.002);
        let line_u = 1.0 - smoothstep(0.0, min(aa_u * 1.2, 0.03) + 0.006, 0.5 - lu);
        let line_v = 1.0 - smoothstep(0.0, min(aa_v * 1.2, 0.03) + 0.006, 0.5 - lv);
        let fade = smoothstep(0.0, 0.5, below / 350.0) * (1.0 - 0.0);
        let near = clamp(below / 380.0, 0.0, 1.0);
        let grid = max(line_u, line_v) * fade;
        c = mix(c, c * 0.5 + P.floor.rgb * 0.05, 0.8);
        c += mix(P.grid_a.rgb, P.grid_b.rgb, near) * grid * (0.6 + 1.6 * near);
    }
    // The horizon's glow.
    let hg = exp(-abs(p.y - horizon) / 26.0);
    c += mix(P.grid_a.rgb, P.nebula_a.rgb, 0.5) * hg * 0.55;

    s.color = c;
    return s;
}
