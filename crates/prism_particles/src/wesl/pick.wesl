// prism_particles (debug, `ParticleDebug::pick`): the particle picker. For one type, finds the
// live, visible particle under a pixel whose center the pixel is nearest to (relative to the
// particle's own radius; the nearer to the camera wins a tie), and copies its attributes into the
// result, so one small readback gives everything. Phases, by `settings.phase`:
//   0  clear the result (one thread), stamping it with the request;
//   1  the smallest key among the particles under the pixel (and how many there are). The key is
//      `(distance / radius) * 65535` in the high 16 bits and the view depth in 1/64 m in the low;
//   2  the lowest slot with that key;
//   3  copy the slot's hot words and cold element (one thread).
// When `track_slot` is set (a particle already picked), phases 1 and 2 are skipped and phase 3
// copies that slot, so the panel follows it.
//
// A particle is "under the pixel" when the pixel is within `radius` pixels of what the renderer
// draws (`settings.shape`):
//   0  a billboard (and a ribbon, by its width): a disc of `size / 2` around the projected center;
//   1  stretched: the rectangle along the velocity as seen from the camera, `length` long and
//      `size` wide, as `draw.wesl`'s `stretched` places it;
//   2  oriented: the quad of the particle's `axis` and `rotation`, `size` on a side;
//   3  mesh: the mesh's bounding sphere scaled by `size`.
// Inside the shape the distance is 0, so the nearer to the camera wins among the overlapping ones.
import prism_generated::particle_pick::{particles, looks, instances, result, settings};

const NONE: u32 = 0xffffffffu;
const P_DEPTH: u32 = 0u;
const P_SLOT: u32 = 1u;
const P_HITS: u32 = 2u;
const P_REQUEST: u32 = 3u;
const P_HOT: u32 = 4u;
const P_COLD: u32 = 12u;
const F_VISIBLE: u32 = 8u;

const NO_WORD: u32 = 0xffffffffu;

// A word of a particle's cold element.
fn cold_word(i: u32, word: u32) -> f32 {
    let v = looks[i * settings.cold_stride + word / 4u];
    return v[word % 4u];
}

fn cold_vec3(i: u32, word: u32, fallback: vec3<f32>) -> vec3<f32> {
    if word == NO_WORD {
        return fallback;
    }
    return vec3<f32>(cold_word(i, word), cold_word(i, word + 1u), cold_word(i, word + 2u));
}

// The pixel of a world position (xy) and its distance along the view (z, 0 when behind the camera).
fn project(world: vec3<f32>) -> vec3<f32> {
    let clip = settings.clip_from_world * vec4<f32>(world, 1.0);
    if !(clip.w > 0.0) {
        return vec3<f32>(0.0, 0.0, 0.0);
    }
    let ndc = clip.xy / clip.w;
    return vec3<f32>(
        (ndc.x * 0.5 + 0.5) * settings.viewport.x,
        (0.5 - ndc.y * 0.5) * settings.viewport.y,
        clip.w,
    );
}

// Distance from `p` to the segment `a`-`b`.
fn segment_distance(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let ab = b - a;
    let len2 = dot(ab, ab);
    var t = 0.0;
    if len2 > 1e-8 {
        t = clamp(dot(p - a, ab) / len2, 0.0, 1.0);
    }
    return distance(p, a + ab * t);
}

// Distance from `p` to the convex quad `q0..q3` (0 inside it, whichever way it is wound).
fn quad_distance(p: vec2<f32>, q0: vec2<f32>, q1: vec2<f32>, q2: vec2<f32>, q3: vec2<f32>) -> f32 {
    let c0 = (q1.x - q0.x) * (p.y - q0.y) - (q1.y - q0.y) * (p.x - q0.x);
    let c1 = (q2.x - q1.x) * (p.y - q1.y) - (q2.y - q1.y) * (p.x - q1.x);
    let c2 = (q3.x - q2.x) * (p.y - q2.y) - (q3.y - q2.y) * (p.x - q2.x);
    let c3 = (q0.x - q3.x) * (p.y - q3.y) - (q0.y - q3.y) * (p.x - q3.x);
    if (c0 >= 0.0 && c1 >= 0.0 && c2 >= 0.0 && c3 >= 0.0) || (c0 <= 0.0 && c1 <= 0.0 && c2 <= 0.0 && c3 <= 0.0) {
        return 0.0;
    }
    return min(
        min(segment_distance(p, q0, q1), segment_distance(p, q1, q2)),
        min(segment_distance(p, q2, q3), segment_distance(p, q3, q0)),
    );
}

// The plane of a quad with normal `axis` (zero is +Y): the same basis as `draw.wesl`'s `plane_basis`.
fn plane_t_b(axis: vec3<f32>) -> array<vec3<f32>, 2> {
    var n = vec3<f32>(0.0, 1.0, 0.0);
    if dot(axis, axis) > 1e-12 {
        n = normalize(axis);
    }
    let a = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.y) > 0.99);
    let t = normalize(cross(a, n));
    return array<vec3<f32>, 2>(t, cross(n, t));
}

// The particle's key (see above), or NONE when it is not under the pixel.
fn pick_key(i: u32) -> u32 {
    let p = particles[i];
    if !(p.life > 0.0) {
        return NONE;
    }
    // Hidden instances (culled, muted, prewarming) are not on screen.
    if (instances[i / settings.stride].flags & F_VISIBLE) == 0u {
        return NONE;
    }
    let clip = settings.clip_from_world * vec4<f32>(p.pos, 1.0);
    if !(clip.w > 0.0) {
        return NONE;
    }
    let ndc = clip.xy / clip.w;
    let px = vec2<f32>(
        (ndc.x * 0.5 + 0.5) * settings.viewport.x,
        (0.5 - ndc.y * 0.5) * settings.viewport.y,
    );
    var size = settings.default_size;
    if settings.has_size != 0u {
        size = looks[i * settings.cold_stride + 1u].x;
        // An infinite or NaN size covers the whole screen: it cannot be drawn, so it does not count.
        if (bitcast<u32>(size) & 0x7f800000u) == 0x7f800000u {
            size = settings.default_size;
        }
    }
    // How far the pixel is from what the particle draws, and how much of a miss still counts.
    let half = 0.5 * abs(size) * settings.proj_scale / clip.w;
    var d = distance(px, settings.cursor);
    var r = max(settings.radius, half);
    switch settings.shape {
        case 1u: {
            // Stretched: the quad in the view plane along the velocity's part in it.
            let fwd = settings.cam_fwd;
            let v = p.vel - fwd * dot(p.vel, fwd);
            let speed = length(v);
            if speed > 1e-4 {
                let len = max(clamp(speed * settings.velocity_scale, settings.min_length, settings.max_length), abs(size));
                let dir = v / speed;
                let a = project(p.pos - dir * (0.5 * len));
                let b = project(p.pos + dir * (0.5 * len));
                if a.z > 0.0 && b.z > 0.0 {
                    d = segment_distance(settings.cursor, a.xy, b.xy);
                }
            }
        }
        case 2u: {
            // Oriented: the four corners of the quad, turned by `rotation` inside its plane.
            let axis = cold_vec3(i, settings.axis_word, vec3<f32>(0.0, 1.0, 0.0));
            var rot = 0.0;
            if settings.rot_word != NO_WORD {
                rot = cold_word(i, settings.rot_word);
            }
            let basis = plane_t_b(axis);
            let c = cos(rot);
            let s = sin(rot);
            let t = (basis[0] * c + basis[1] * s) * (0.5 * size);
            let b = (basis[1] * c - basis[0] * s) * (0.5 * size);
            let q0 = project(p.pos - t - b);
            let q1 = project(p.pos + t - b);
            let q2 = project(p.pos + t + b);
            let q3 = project(p.pos - t + b);
            if q0.z > 0.0 && q1.z > 0.0 && q2.z > 0.0 && q3.z > 0.0 {
                d = quad_distance(settings.cursor, q0.xy, q1.xy, q2.xy, q3.xy);
                r = settings.radius;
            }
        }
        case 3u: {
            // Mesh: its bounding sphere.
            r = max(settings.radius, settings.mesh_radius * abs(size) * settings.proj_scale / clip.w);
        }
        default: {}
    }
    if d > r {
        return NONE;
    }
    let q_dist = u32(clamp(d / max(r, 1e-6), 0.0, 1.0) * 65535.0);
    let q_depth = min(u32(clamp(clip.w * 64.0, 0.0, 65535.0)), 65535u);
    return (q_dist << 16u) | q_depth;
}

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    switch settings.phase {
        case 0u: {
            if i == 0u {
                atomicStore(&result[P_DEPTH], NONE);
                atomicStore(&result[P_SLOT], settings.track_slot);
                atomicStore(&result[P_HITS], 0u);
                atomicStore(&result[P_REQUEST], settings.request);
            }
        }
        case 1u: {
            if i < settings.n_slots && settings.track_slot == NONE {
                let d = pick_key(i);
                if d != NONE {
                    atomicMin(&result[P_DEPTH], d);
                    atomicAdd(&result[P_HITS], 1u);
                }
            }
        }
        case 2u: {
            if i < settings.n_slots && settings.track_slot == NONE {
                let d = pick_key(i);
                if d != NONE && d == atomicLoad(&result[P_DEPTH]) {
                    atomicMin(&result[P_SLOT], i);
                }
            }
        }
        default: {
            if i == 0u {
                let slot = atomicLoad(&result[P_SLOT]);
                if slot != NONE && slot < settings.n_slots {
                    let p = particles[slot];
                    atomicStore(&result[P_HOT + 0u], bitcast<u32>(p.pos.x));
                    atomicStore(&result[P_HOT + 1u], bitcast<u32>(p.pos.y));
                    atomicStore(&result[P_HOT + 2u], bitcast<u32>(p.pos.z));
                    atomicStore(&result[P_HOT + 3u], bitcast<u32>(p.age));
                    atomicStore(&result[P_HOT + 4u], bitcast<u32>(p.vel.x));
                    atomicStore(&result[P_HOT + 5u], bitcast<u32>(p.vel.y));
                    atomicStore(&result[P_HOT + 6u], bitcast<u32>(p.vel.z));
                    atomicStore(&result[P_HOT + 7u], bitcast<u32>(p.life));
                    let base = slot * settings.cold_stride;
                    for (var k = 0u; k < settings.cold_stride; k = k + 1u) {
                        let v = looks[base + k];
                        let o = P_COLD + k * 4u;
                        atomicStore(&result[o], bitcast<u32>(v.x));
                        atomicStore(&result[o + 1u], bitcast<u32>(v.y));
                        atomicStore(&result[o + 2u], bitcast<u32>(v.z));
                        atomicStore(&result[o + 3u], bitcast<u32>(v.w));
                    }
                }
            }
        }
    }
}
