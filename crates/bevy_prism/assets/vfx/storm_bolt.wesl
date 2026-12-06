// storm_coast example: the points of a lightning bolt's ribbons, born all at once. The player's
// transform is the bolt's top (in the cloud); the Vfx's `bolt` parameter (`in.instance.params[1]`) is
// the vector from there to the ground and a seed for the shape, and `color` (`params[0]`) its color.
//
// Points 0..95 are the main channel, laid from the cloud to the ground and pushed sideways by a few
// octaves of 1D value noise (zero at both ends, so it lands where it should). Points 96..127 are two
// branches of 16 points: each leaves the channel at a random height and forks away and down. Every
// ribbon has an id of its own (`trail`), so one instance draws three strips; `seq` is filled in by the
// simulation in spawn order. In `update` the whole bolt flickers (a return stroke, a dim spell, a
// second and a third stroke) and then dies away.
import prism_generated::bolt_point::{BoltPoint, SpawnInput, UpdateInput};
import bevy_prism::random::hash21;
import prism_generated::bolt::params;

const MAIN: u32 = 96u;
const BRANCH: u32 = 16u;

fn vnoise(x: f32, seed: f32) -> f32 {
    let i = floor(x);
    let f = x - i;
    let a = hash21(vec2<f32>(i, seed)) * 2.0 - 1.0;
    let b = hash21(vec2<f32>(i + 1.0, seed)) * 2.0 - 1.0;
    let s = f * f * (3.0 - 2.0 * f);
    return mix(a, b, s);
}

fn jag(u: f32, seed: f32, scale: f32) -> f32 {
    var sum = 0.0;
    var amp = 1.0;
    var f = 4.0;
    for (var o = 0; o < 5; o++) {
        sum += amp * vnoise(u * f, seed + f32(o) * 7.3);
        amp *= 0.55;
        f *= 2.1;
    }
    // Zero at the cloud and at the ground.
    return sum * scale * pow(sin(3.14159265 * clamp(u, 0.0, 1.0)), 0.6);
}

fn channel(u: f32, seed: f32, down: vec3<f32>, scale: f32) -> vec3<f32> {
    let axis = normalize(down);
    let side = normalize(cross(axis, vec3<f32>(0.0, 0.0, 1.0)));
    let other = cross(axis, side);
    return down * u + side * jag(u, seed, scale) + other * jag(u, seed + 31.0, scale * 0.6);
}

fn spawn(in: SpawnInput) -> BoltPoint {
    var p = in.particle;
    let down = in.instance.params[1].xyz;
    let seed = in.instance.params[1].w;
    let length_m = length(down);
    let scale = params.wander * length_m * 0.02;
    var pos: vec3<f32>;
    var width = params.width;
    var id = u32(seed * 4.0) * 4u;
    if in.index < MAIN {
        let u = f32(in.index) / f32(MAIN - 1u);
        pos = channel(u, seed, down, scale);
    } else {
        let b = (in.index - MAIN) / BRANCH;
        let k = (in.index - MAIN) % BRANCH;
        let u0 = 0.22 + 0.4 * hash21(vec2<f32>(seed, f32(b) + 3.0));
        let start = channel(u0, seed, down, scale);
        // The fork leaves to one side and runs down.
        let side = normalize(cross(down, vec3<f32>(0.0, 0.0, 1.0)));
        let sign = select(-1.0, 1.0, b == 0u);
        let reach = (0.3 + 0.2 * hash21(vec2<f32>(seed, f32(b) + 9.0))) * length_m;
        let end = start + side * sign * reach * 0.6 + normalize(down) * reach * 0.8;
        let v = f32(k) / f32(BRANCH - 1u);
        let wander = jag(v, seed + 50.0 + f32(b) * 13.0, scale * 0.8) * 0.7;
        pos = mix(start, end, v) + normalize(cross(down, side)) * wander;
        width = params.width * 0.4 * (1.0 - 0.6 * v);
        id += 1u + b;
    }
    p.pos = in.origin + pos;
    p.vel = vec3<f32>(0.0);
    p.life = 0.5;
    p.size = width;
    p.color = in.instance.params[0];
    p.trail = id;
    return p;
}

// Return strokes: the channel is brightest right away, dims, strikes again twice, and fades.
fn flicker(t: f32) -> f32 {
    let a = exp(-pow((t - 0.02) / 0.03, 2.0));
    let b = 0.75 * exp(-pow((t - 0.15) / 0.035, 2.0));
    let c = 0.45 * exp(-pow((t - 0.27) / 0.04, 2.0));
    return max(max(a, b), c) + 0.18 * exp(-t * 6.0);
}

fn update(in: UpdateInput, p: BoltPoint) -> BoltPoint {
    var q = p;
    q.color = in.instance.params[0] * flicker(p.age);
    return q;
}
