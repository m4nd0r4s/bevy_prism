// prism_particles, `Bounds::Gpu`: the world AABB, the top speed and the count of each instance's live
// particles, in one dispatch over the covered slots. Each workgroup reduces its slices in shared memory
// (a slice is `stride` threads when the stride is below 256, a whole workgroup or more above it), and
// one thread per slice per workgroup merges the result into the instance's row with atomics. A float is
// compared as an integer after the usual order-preserving mapping (flip the sign bit of a positive
// value, all the bits of a negative one), so `atomicMin` / `atomicMax` give the box without a float
// atomic. The speed is not negative, so its bits order as they are. The CPU reads the rows back with
// the type's counters and decodes them (`prism_particles::arena`).
import prism_generated::particle_bounds::{particles, instances, bounds, settings};
import bevy_prism::dispatch::linear_index;

const F_ACTIVE: u32 = 1u;
const BIG: f32 = 3.0e38;

var<workgroup> lo: array<vec4<f32>, 256>;
var<workgroup> hi: array<vec4<f32>, 256>;

fn ordered(f: f32) -> u32 {
    let u = bitcast<u32>(f);
    return select(u | 0x80000000u, ~u, (u >> 31u) != 0u);
}

@compute @workgroup_size(256)
fn main(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(num_workgroups) nwg: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
) {
    let i = linear_index(gid, nwg, 256u);
    var l = vec4<f32>(BIG, BIG, BIG, 0.0);
    var h = vec4<f32>(-BIG, -BIG, -BIG, 0.0);
    let inside = i < settings.n_slots;
    let row = i / settings.stride;
    if inside {
        let p = particles[i];
        if p.life > 0.0 && (instances[row].flags & F_ACTIVE) != 0u {
            l = vec4<f32>(p.pos, length(p.vel));
            h = vec4<f32>(p.pos, 1.0);
        }
    }
    lo[li] = l;
    hi[li] = h;
    let seg = min(settings.stride, 256u);
    for (var off = seg / 2u; off > 0u; off = off / 2u) {
        workgroupBarrier();
        if (li % seg) < off {
            let a = lo[li];
            let b = lo[li + off];
            lo[li] = vec4<f32>(min(a.xyz, b.xyz), max(a.w, b.w));
            let c = hi[li];
            let d = hi[li + off];
            hi[li] = vec4<f32>(max(c.xyz, d.xyz), c.w + d.w);
        }
    }
    workgroupBarrier();
    if inside && (li % seg) == 0u && hi[li].w > 0.0 {
        let b = row * 8u;
        let a = lo[li];
        let c = hi[li];
        atomicMin(&bounds[b], ordered(a.x));
        atomicMin(&bounds[b + 1u], ordered(a.y));
        atomicMin(&bounds[b + 2u], ordered(a.z));
        atomicMax(&bounds[b + 3u], ordered(c.x));
        atomicMax(&bounds[b + 4u], ordered(c.y));
        atomicMax(&bounds[b + 5u], ordered(c.z));
        atomicMax(&bounds[b + 6u], bitcast<u32>(a.w));
        atomicAdd(&bounds[b + 7u], u32(c.w));
    }
}
