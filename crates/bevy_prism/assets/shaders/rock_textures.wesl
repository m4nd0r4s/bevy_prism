// Kernel do exemplo rock: pinta uma vez as três texturas do material `Rock` (albedo, normal map
// em espaço tangente e musgo), todas ladrilháveis (ruído periódico) e em cor linear. O normal
// map vem das diferenças finitas da mesma altura que escurece as fendas do albedo.
import prism_generated::paint_rock::{albedo, normal, moss, probe};
import bevy_prism::random::{xxhash32_2, u32_to_unit};

fn cell(c: vec2<i32>, period: i32, seed: u32) -> u32 {
    let w = ((c % vec2<i32>(period)) + vec2<i32>(period)) % vec2<i32>(period);
    return xxhash32_2(vec2<u32>(w) + vec2<u32>(seed * 7919u, seed * 104729u));
}

// Ruído de valor periódico (período em células), em [0, 1].
fn pnoise(p: vec2<f32>, period: i32, seed: u32) -> f32 {
    let i = vec2<i32>(floor(p));
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = u32_to_unit(cell(i, period, seed));
    let b = u32_to_unit(cell(i + vec2<i32>(1, 0), period, seed));
    let c = u32_to_unit(cell(i + vec2<i32>(0, 1), period, seed));
    let d = u32_to_unit(cell(i + vec2<i32>(1, 1), period, seed));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn pfbm(uv: vec2<f32>, base: i32, octaves: i32, seed: u32) -> f32 {
    var sum = 0.0;
    var amp = 0.5;
    var norm = 0.0;
    var period = base;
    for (var o = 0; o < octaves; o++) {
        sum += amp * pnoise(uv * f32(period), period, seed + u32(o));
        norm += amp;
        amp *= 0.5;
        period *= 2;
    }
    return sum / norm;
}

// Worley periódico: (F1, F2).
fn pworley(uv: vec2<f32>, period: i32, seed: u32) -> vec2<f32> {
    let p = uv * f32(period);
    let i = vec2<i32>(floor(p));
    var f1 = 9.0;
    var f2 = 9.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let c = i + vec2<i32>(x, y);
            let h = cell(c, period, seed);
            let jitter = vec2<f32>(f32(h & 0xffffu), f32(h >> 16u)) / 65535.0;
            let d = distance(p, vec2<f32>(c) + jitter);
            if d < f1 {
                f2 = f1;
                f1 = d;
            } else if d < f2 {
                f2 = d;
            }
        }
    }
    return vec2<f32>(f1, f2);
}

// Altura da rocha em [0, 1]: ruído em camadas, estratos inclinados e fendas (Worley).
fn rock_height(uv: vec2<f32>) -> f32 {
    let n = pfbm(uv, 4, 6, 1u);
    let strata = 0.5 + 0.5 * sin((uv.y * 6.0 + uv.x * 2.0 + n * 1.5) * 6.2831853);
    // Fendas finas e esparsas: só onde uma máscara de ruído deixa.
    let w = pworley(uv, 3, 3u);
    let mask = smoothstep(0.45, 0.7, pnoise(uv * 4.0, 4, 5u));
    let crack = (1.0 - smoothstep(0.0, 0.035, w.y - w.x)) * mask;
    let pits = pfbm(uv, 16, 3, 9u);
    return clamp(n * 0.8 + strata * 0.1 - crack * 0.3 - smoothstep(0.6, 0.8, pits) * 0.12 + 0.1, 0.0, 1.0);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(albedo);
    if id.x >= size.x || id.y >= size.y {
        return;
    }
    let texel = 1.0 / vec2<f32>(size);
    let uv = (vec2<f32>(id.xy) + 0.5) * texel;

    // Albedo: dois tons de pedra, fendas escuras, grãos e manchas de líquen.
    let h = rock_height(uv);
    let tone = pfbm(uv, 2, 4, 11u);
    var c = mix(vec3<f32>(0.16, 0.15, 0.14), vec3<f32>(0.26, 0.22, 0.17), smoothstep(0.35, 0.65, tone));
    c *= 0.55 + 0.6 * h;
    let grain = pnoise(uv * 128.0, 128, 21u);
    c *= 0.85 + 0.3 * grain;
    let lichen = pworley(uv, 9, 31u);
    let spot = (1.0 - smoothstep(0.03, 0.09, lichen.x)) * step(0.62, pnoise(uv * 3.0, 3, 41u));
    c = mix(c, vec3<f32>(0.42, 0.4, 0.3), spot * 0.7);
    textureStore(albedo, id.xy, vec4<f32>(c, 1.0));

    // Normal map (espaço tangente, [0, 1]) pela diferença central da altura.
    let hx = rock_height(uv + vec2<f32>(texel.x, 0.0)) - rock_height(uv - vec2<f32>(texel.x, 0.0));
    let hy = rock_height(uv + vec2<f32>(0.0, texel.y)) - rock_height(uv - vec2<f32>(0.0, texel.y));
    let strength = 18.0;
    let n = normalize(vec3<f32>(-hx * strength, -hy * strength, 1.0));
    textureStore(normal, id.xy, vec4<f32>(n * 0.5 + 0.5, 1.0));

    // Musgo: verdes em tufos, com fibras finas.
    let tuft = pfbm(uv, 8, 5, 51u);
    let fiber = pnoise(uv * 192.0, 192, 61u);
    var m = mix(vec3<f32>(0.018, 0.04, 0.006), vec3<f32>(0.075, 0.13, 0.018), smoothstep(0.3, 0.7, tuft));
    m *= 0.7 + 0.6 * fiber;
    m = mix(m, vec3<f32>(0.14, 0.15, 0.035), smoothstep(0.72, 0.85, tuft) * 0.5);
    textureStore(moss, id.xy, vec4<f32>(m, 1.0));

    atomicAdd(&probe[0], 1u);
}
