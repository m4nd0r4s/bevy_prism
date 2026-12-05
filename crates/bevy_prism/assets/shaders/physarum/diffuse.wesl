// Physarum trail: diffuse (3×3 mean), decay, the food sources and the dish's wall, from `src` into
// `dst`. With MEASURE it also counts, per workgroup and then once per workgroup into `stats`, the
// texels that carry a trail and the total trail (fixed point); without it, it clears `stats`.
import prism_generated::diffuse::{src, dst, foods, stats, sim};

// The uniform's packing (see `Sim` in physarum.rs).
fn decay() -> f32 { return sim.trail.z; }
fn diffuse_rate() -> f32 { return sim.trail.w; }
fn size() -> f32 { return sim.world.x; }
fn dish() -> f32 { return sim.world.y; }
fn cover_level() -> f32 { return sim.world.w; }

var<workgroup> wg_cover: atomic<u32>;
var<workgroup> wg_sum: atomic<u32>;

fn at(p: vec2<i32>) -> f32 {
    let s = i32(size());
    return textureLoad(src, vec2<u32>(clamp(p, vec2<i32>(0), vec2<i32>(s - 1)))).r;
}

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) id: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let s = u32(size());
    let inside = id.x < s && id.y < s;
    var v = 0.0;
    if inside {
        let p = vec2<i32>(id.xy);
        var sum = 0.0;
        for (var dy = -1; dy <= 1; dy++) {
            for (var dx = -1; dx <= 1; dx++) {
                sum += at(p + vec2<i32>(dx, dy));
            }
        }
        v = mix(at(p), sum / 9.0, diffuse_rate()) * decay();
        // Food: a smooth bump that holds the trail at its strength, so the agents are drawn to it.
        let fp = vec2<f32>(id.xy) + 0.5;
        for (var i = 0u; i < sim.ids.y; i++) {
            let f = foods[i];
            let d = distance(fp, f.xy);
            if d < f.z {
                let k = 1.0 - d / f.z;
                v = max(v, f.w * k * k);
            }
        }
        // Outside the dish nothing grows.
        if distance(fp, vec2<f32>(size() * 0.5)) > dish() {
            v = 0.0;
        }
        textureStore(dst, id.xy, vec4<f32>(v, 0.0, 0.0, 0.0));
    }
    @if(MEASURE) {
        if inside {
            if v > cover_level() {
                atomicAdd(&wg_cover, 1u);
            }
            atomicAdd(&wg_sum, u32(min(v, 8.0) * 256.0));
        }
        workgroupBarrier();
        if li == 0u {
            atomicAdd(&stats[0], atomicLoad(&wg_cover));
            atomicAdd(&stats[1], atomicLoad(&wg_sum));
        }
    }
    @if(!MEASURE) {
        if id.x == 0u && id.y == 0u {
            atomicStore(&stats[0], 0u);
            atomicStore(&stats[1], 0u);
        }
    }
}
