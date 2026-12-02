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
// A particle is "under the pixel" when the pixel is within `max(radius, size / 2)` pixels of its
// projected center: the billboard's size, whatever the renderer draws.
import prism_generated::particle_pick::{particles, looks, instances, result, settings};

const NONE: u32 = 0xffffffffu;
const P_DEPTH: u32 = 0u;
const P_SLOT: u32 = 1u;
const P_HITS: u32 = 2u;
const P_REQUEST: u32 = 3u;
const P_HOT: u32 = 4u;
const P_COLD: u32 = 12u;
const F_VISIBLE: u32 = 8u;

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
    let r = max(settings.radius, 0.5 * abs(size) * settings.proj_scale / clip.w);
    let d = distance(px, settings.cursor);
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
