// prism_particles, per camera (AfterPrepass): collision against the scene depth (prepass), the sort
// key and the compaction (see `keys.wesl`). The particle is projected onto the screen
// (bevy_prism::scene::math); if it is behind the depth surface by up to `thickness` meters (which
// grows with the frame's displacement), it moves back to the surface and bounces off the prepass
// normal (`bounce` along the normal, `1 - friction` along the tangent). With a floor (`floor`), a
// particle that drops below it where the depth knows nothing (off screen, behind an object) dies,
// and the type's `TUNNEL` counter counts the ones that ended up below the floor at a pixel where the
// depth shows the floor (they passed through what the camera sees). A collision faster than
// `event_speed` is also a collision event for the type's `Spawn::on_collision_of` children: it is
// appended to `hits` and spawns them in the NEXT frame's events phase (this kernel runs after the
// frame's spawns, so the event waits one frame; with several cameras a particle that was already
// moved out of the surface by the first one raises it once). The same events, which carry the
// particle's slot in `kind`, are what the module's `on_collide` hook runs for in the next frame's
// world pass (phase 4).
import prism_generated::particle_collide::{particles, keys, vals, count, counters, instances, hits, looks, settings, view, depth, normal};
import bevy_prism::particles::types;
import bevy_prism::particles::view::sphere_in_view;
import bevy_prism::scene::math;
import bevy_prism::dispatch::linear_index;

const F_ACTIVE: u32 = 1u;
const F_VISIBLE: u32 = 8u;
const T_TUNNEL: u32 = 1u;
const T_HITS: u32 = 8u;
const T_HITS_DROPPED: u32 = 9u;
const T_COLLISIONS: u32 = 11u;
const KILL: u32 = 4u;
const STICK: u32 = 8u;

var<workgroup> scan: array<u32, 256>;
var<workgroup> wg_base: u32;

@compute @workgroup_size(256)
fn main(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(num_workgroups) nwg: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let i = linear_index(gid, nwg, 256u);
    var drawn = false;
    var killed = false;
    var key = 0xffffffffu;
    if i < settings.n_slots {
        let row = instances[i / settings.stride];
        let drawable = (row.flags & (F_ACTIVE | F_VISIBLE)) == (F_ACTIVE | F_VISIBLE);
        if drawable && particles[i].life > 0.0 {
            var pos = particles[i].pos;
            let vel = particles[i].vel;
            let has_floor = settings.has_floor != 0u;
            let thickness = settings.thickness + 4.0 * length(vel) * settings.dt;
            let clip = view.clip_from_world * vec4<f32>(pos, 1.0);
            let dp = -(view.view_from_world * vec4<f32>(pos, 1.0)).z;
            var seen = settings.enabled == 0u;
            if clip.w > 0.0 && settings.enabled != 0u {
                let uv = math::uv_from_ndc(clip.xy / clip.w);
                let size = vec2<f32>(textureDimensions(depth));
                let px = vec2<i32>(uv * size);
                if all(px >= vec2<i32>(0)) && all(px < vec2<i32>(size)) {
                    let d = textureLoad(depth, px, 0);
                    seen = d == 0.0; // sky: nothing to collide with
                    if d > 0.0 {
                        let ds = math::linear_depth(d, math::perspective_near(view.clip_from_view));
                        let n = normalize(textureLoad(normal, px, 0).xyz * 2.0 - 1.0);
                        let cam = view.world_position;
                        let surface = cam + (pos - cam) * (ds / dp);
                        seen = dp - ds < thickness;
                        if dp > ds && dp - ds < thickness {
                            pos = surface + n * 0.01;
                            var v = vel;
                            let vn = dot(v, n);
                            if vn < 0.0 {
                                let tangent = v - vn * n;
                                if (settings.flags & STICK) != 0u {
                                    v = vec3<f32>(0.0);
                                } else {
                                    v = tangent * (1.0 - settings.friction) - vn * n * settings.bounce;
                                }
                                if -vn >= settings.event_speed {
                                    atomicAdd(&counters[T_COLLISIONS], 1u);
                                    if settings.hit_capacity > 0u {
                                        let e = atomicAdd(&counters[T_HITS], 1u);
                                        if e < settings.hit_capacity {
                                            let slot = i * settings.cold;
                                            let l0 = looks[slot];
                                            let l1 = looks[slot + 1u];
                                            let pc = particles[i];
                                            hits[e] = types::DeathEvent(
                                                types::Particle(surface, pc.age, vel, pc.life, l0, l1.x, l1.y, vec4<f32>(0.0)),
                                                row.children,
                                                n,
                                                // COLLISION, with the slot for the `on_collide` pass.
                                                1u | ((i + 1u) << 4u),
                                            );
                                        } else {
                                            atomicAdd(&counters[T_HITS_DROPPED], 1u);
                                        }
                                    }
                                }
                                if (settings.flags & KILL) != 0u {
                                    killed = true;
                                }
                            }
                            particles[i].pos = pos;
                            particles[i].vel = v;
                        }
                        let ground = has_floor && n.y > 0.9 && abs(surface.y - settings.floor) < 0.05;
                        if ground && pos.y < settings.floor - 0.05 {
                            atomicAdd(&counters[T_TUNNEL], 1u);
                        }
                    }
                }
            }
            if killed || (has_floor && !seen && pos.y < settings.floor) {
                particles[i].life = 0.0;
            } else if settings.cull == 0u || sphere_in_view(view.clip_from_world, row.bounds) {
                drawn = true;
                key = ~bitcast<u32>(max(dp, 0.0));
            }
        }
    }
    scan[li] = select(0u, 1u, drawn);
    for (var off = 1u; off < 256u; off = off << 1u) {
        workgroupBarrier();
        var v = scan[li];
        if li >= off {
            v += scan[li - off];
        }
        workgroupBarrier();
        scan[li] = v;
    }
    workgroupBarrier();
    let total = scan[255];
    if li == 0u && total > 0u {
        wg_base = atomicAdd(&count[0], total);
    }
    workgroupBarrier();
    if drawn {
        let k = wg_base + scan[li] - 1u;
        vals[k] = i;
        if settings.sorted != 0u {
            keys[k] = key;
        }
    }
}
