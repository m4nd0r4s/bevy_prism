// prism_particles (debug, `ParticleDebug::nan`): the NaN/Inf check of one type's particle attributes.
// Two phases, by `settings.phase`: 0 clears the result (one thread per word), 1 checks every live
// slot. The result: word 0 counts the particles with any bad attribute, word 1 is the lowest slot
// among them, words 2..5 count the hot attributes (position, age, velocity, lifetime) and word
// `6 + j` the cold attribute `j` of the table (`attrs[j] = (first word, number of words)` in the
// slot's cold element). With `highlight`, a bad particle is repaired where it could not be drawn
// (bad components become 0, a bad lifetime 1) and painted magenta, so it can be seen and picked.
import prism_generated::particle_nan::{particles, looks, attrs, result, settings};

const R_BAD: u32 = 0u;
const R_FIRST: u32 = 1u;
const R_POS: u32 = 2u;
const R_AGE: u32 = 3u;
const R_VEL: u32 = 4u;
const R_LIFE: u32 = 5u;
const R_ATTRS: u32 = 6u;

// By the exponent bits: does not rely on `x != x`, which a compiler may fold away.
fn bad(x: f32) -> bool {
    return (bitcast<u32>(x) & 0x7f800000u) == 0x7f800000u;
}

fn bad3(v: vec3<f32>) -> bool {
    return bad(v.x) || bad(v.y) || bad(v.z);
}

fn fix(x: f32, to: f32) -> f32 {
    return select(x, to, bad(x));
}

fn fix3(v: vec3<f32>) -> vec3<f32> {
    return vec3<f32>(fix(v.x, 0.0), fix(v.y, 0.0), fix(v.z, 0.0));
}

fn component(v: vec4<f32>, k: u32) -> f32 {
    switch k {
        case 0u: { return v.x; }
        case 1u: { return v.y; }
        case 2u: { return v.z; }
        default: { return v.w; }
    }
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if settings.phase == 0u {
        if i < settings.result_len {
            atomicStore(&result[i], select(0u, 0xffffffffu, i == R_FIRST));
        }
        return;
    }
    if i >= settings.n_slots {
        return;
    }
    let p = particles[i];
    // A dead slot has `life <= 0`; a NaN lifetime is a live (and bad) particle.
    if !(p.life > 0.0) && !bad(p.life) {
        return;
    }
    var any = false;
    if bad3(p.pos) {
        atomicAdd(&result[R_POS], 1u);
        any = true;
    }
    if bad(p.age) {
        atomicAdd(&result[R_AGE], 1u);
        any = true;
    }
    if bad3(p.vel) {
        atomicAdd(&result[R_VEL], 1u);
        any = true;
    }
    if bad(p.life) {
        atomicAdd(&result[R_LIFE], 1u);
        any = true;
    }
    let base = i * settings.cold_stride;
    for (var j = 0u; j < settings.n_attrs; j = j + 1u) {
        let a = attrs[j];
        var hit = false;
        for (var w = 0u; w < a.y; w = w + 1u) {
            let word = a.x + w;
            if bad(component(looks[base + word / 4u], word % 4u)) {
                hit = true;
            }
        }
        if hit {
            atomicAdd(&result[R_ATTRS + j], 1u);
            any = true;
        }
    }
    if !any {
        return;
    }
    atomicAdd(&result[R_BAD], 1u);
    atomicMin(&result[R_FIRST], i);
    if settings.highlight != 0u {
        var q = p;
        q.pos = fix3(q.pos);
        q.vel = fix3(q.vel);
        q.age = fix(q.age, 0.0);
        q.life = fix(q.life, 1.0);
        particles[i] = q;
        // The cold header: color, then size and rotation (and two words of the next attribute).
        looks[base] = vec4<f32>(1.0, 0.0, 1.0, 1.0);
        let h = looks[base + 1u];
        looks[base + 1u] = vec4<f32>(max(fix(h.x, 0.3), 0.3), fix(h.y, 0.0), h.z, h.w);
    }
}
