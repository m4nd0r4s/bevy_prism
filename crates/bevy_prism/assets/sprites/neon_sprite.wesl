// neon_2d example: every sprite of the game is this one `SpriteSurface`: a vector shape drawn from a signed
// distance field in the sprite's own uv, as an emissive outline (HDR, so the bloom takes it) with a dim fill, an
// inner line and a white-hot core along the stroke. `shape` picks the figure; `flash` whitens the whole
// sprite (a hit), `width` is the stroke (a shockwave ring thins as it grows) and `spin` turns the figure.
//
//   0 the player's dart       1 the prism (a diamond)     2 the hexagon (with a turning triangle)
//   3 the wedge               4 a bullet                  5 a ring
import bevy_prism::sprite::SpriteInput;
import prism_generated::neon_sprite::params;

fn sd_triangle(p: vec2<f32>, p0: vec2<f32>, p1: vec2<f32>, p2: vec2<f32>) -> f32 {
    let e0 = p1 - p0;
    let e1 = p2 - p1;
    let e2 = p0 - p2;
    let v0 = p - p0;
    let v1 = p - p1;
    let v2 = p - p2;
    let pq0 = v0 - e0 * clamp(dot(v0, e0) / dot(e0, e0), 0.0, 1.0);
    let pq1 = v1 - e1 * clamp(dot(v1, e1) / dot(e1, e1), 0.0, 1.0);
    let pq2 = v2 - e2 * clamp(dot(v2, e2) / dot(e2, e2), 0.0, 1.0);
    let s = sign(e0.x * e2.y - e0.y * e2.x);
    let a = vec2<f32>(dot(pq0, pq0), s * (v0.x * e0.y - v0.y * e0.x));
    let b = vec2<f32>(dot(pq1, pq1), s * (v1.x * e1.y - v1.y * e1.x));
    let c = vec2<f32>(dot(pq2, pq2), s * (v2.x * e2.y - v2.y * e2.x));
    let d = min(min(a, b), c);
    return -sqrt(d.x) * sign(d.y);
}

fn sd_rhombus(p: vec2<f32>, b: vec2<f32>) -> f32 {
    let q = abs(p);
    let h = clamp((-2.0 * (q.x * b.x - q.y * b.y) + b.x * b.x - b.y * b.y) / dot(b, b), -1.0, 1.0);
    let d = length(q - 0.5 * b * vec2<f32>(1.0 - h, 1.0 + h));
    return d * sign(q.x * b.y + q.y * b.x - b.x * b.y);
}

fn sd_hexagon(p: vec2<f32>, r: f32) -> f32 {
    let k = vec3<f32>(-0.866025404, 0.5, 0.577350269);
    var q = abs(p);
    q = q - 2.0 * min(dot(k.xy, q), 0.0) * k.xy;
    q = q - vec2<f32>(clamp(q.x, -k.z * r, k.z * r), r);
    return length(q) * sign(q.y);
}

fn rotate(p: vec2<f32>, a: f32) -> vec2<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec2<f32>(c * p.x - s * p.y, s * p.x + c * p.y);
}

fn stroke(d: f32, w: f32, aa: f32) -> f32 {
    return 1.0 - smoothstep(w, w + aa, abs(d));
}

fn sprite(in: SpriteInput) -> vec4<f32> {
    // The sprite's uv as a point in [-1, 1], +y up.
    var p = vec2<f32>(in.uv.x * 2.0 - 1.0, 1.0 - in.uv.y * 2.0);
    let w = params.width;
    let aa = 0.025;
    var d = 1.0;       // the outline's distance (negative inside)
    var inner = 0.0;   // detail strokes inside the figure
    var core = 0.0;    // a bright dot
    let t = in.time;
    if params.shape < 0.5 {
        // The dart: an arrowhead with a notch cut in the tail.
        let body = sd_triangle(p, vec2<f32>(1.0, 0.0), vec2<f32>(-0.9, 0.78), vec2<f32>(-0.9, -0.78));
        let notch = sd_triangle(p, vec2<f32>(-0.2, 0.0), vec2<f32>(-1.3, 0.42), vec2<f32>(-1.3, -0.42));
        d = max(body, -notch);
        let spine = sd_triangle(p, vec2<f32>(0.55, 0.0), vec2<f32>(-0.45, 0.3), vec2<f32>(-0.45, -0.3));
        inner = stroke(spine, w * 0.55, aa) * 0.55;
        core = 1.0 - smoothstep(0.0, 0.16, length(p - vec2<f32>(0.18, 0.0)));
    } else if params.shape < 1.5 {
        // The prism: a diamond inside a diamond, a pulsing center.
        d = sd_rhombus(p, vec2<f32>(0.72, 0.95));
        inner = stroke(sd_rhombus(p, vec2<f32>(0.4, 0.55)), w * 0.55, aa) * 0.6;
        core = (1.0 - smoothstep(0.0, 0.2, length(p))) * (0.7 + 0.3 * sin(t * 6.0));
    } else if params.shape < 2.5 {
        // The hexagon, and a triangle that turns inside it.
        d = sd_hexagon(p, 0.82);
        let q = rotate(p, t * 1.8 + params.spin);
        let tri = sd_triangle(q, vec2<f32>(0.0, 0.5), vec2<f32>(-0.43, -0.25), vec2<f32>(0.43, -0.25));
        inner = stroke(tri, w * 0.55, aa) * 0.7;
        core = (1.0 - smoothstep(0.0, 0.12, length(p))) * 0.8;
    } else if params.shape < 3.5 {
        // The wedge: an arrowhead that points left, toward the player, with a slit.
        d = sd_triangle(p, vec2<f32>(-1.0, 0.0), vec2<f32>(0.85, 0.8), vec2<f32>(0.85, -0.8));
        let slit = sd_triangle(p, vec2<f32>(-0.45, 0.0), vec2<f32>(0.5, 0.36), vec2<f32>(0.5, -0.36));
        inner = stroke(slit, w * 0.55, aa) * 0.6;
        core = (1.0 - smoothstep(0.0, 0.14, length(p - vec2<f32>(0.1, 0.0)))) * 0.9;
    } else if params.shape < 4.5 {
        // A bullet: a short bar, round at both ends, hot in the middle.
        let q = vec2<f32>(max(abs(p.x) - 0.45, 0.0), p.y * 1.5);
        let g = length(q) - 0.28;
        let k = clamp(1.0 - smoothstep(-0.28, 0.1, g), 0.0, 1.0);
        let rgb = mix(params.color.rgb, vec3<f32>(1.0), 0.3 * k) * params.glow * (0.4 + 1.4 * k);
        let a = clamp(1.0 - smoothstep(0.0, 0.3, g), 0.0, 1.0);
        return vec4<f32>(mix(rgb, vec3<f32>(3.0), params.flash), a);
    } else {
        // A ring.
        d = length(p) - 0.8;
        let line = stroke(d, w, max(w * 0.7, 0.012));
        let halo = exp(-abs(d) * 9.0) * 0.35;
        let rgb = mix(params.color.rgb, vec3<f32>(1.0), 0.2 * line) * params.glow * (line * 1.6 + halo);
        return vec4<f32>(rgb, clamp(line + halo, 0.0, 1.0) * params.flash);
    }
    let line = stroke(d, w, aa);
    let glow = exp(-max(d, 0.0) * 9.0) * 0.35;
    let fill = (1.0 - smoothstep(-0.02, 0.02, d)) * 0.035;
    let light = line + inner + core * 0.8 + glow + fill;
    let hot = clamp(line * 0.5 + core, 0.0, 1.0);
    var rgb = mix(params.color.rgb, vec3<f32>(1.0), hot * 0.3) * params.glow * light;
    rgb = mix(rgb, vec3<f32>(3.0), params.flash * clamp(line + fill * 3.0 + core, 0.0, 1.0));
    let a = clamp(max(max(line, inner), max(fill * 6.0, core * 0.7)) + glow, 0.0, 1.0);
    return vec4<f32>(rgb, a);
}
