// Jogo da vida (B3/S23) num toro. `src` é a geração anterior; `dst`, a nova.
// Canal r = viva; g/b = rastro que desvanece (só para a exibição).
import prism_generated::life::{src, dst, stats};

@if(SEED) const SEEDING: bool = true;
@if(!SEED) const SEEDING: bool = false;

// Contagem por workgroup, somada uma vez aos contadores globais (menos contenção).
var<workgroup> wg_alive: atomic<u32>;
var<workgroup> wg_changed: atomic<u32>;

fn hash(p: vec2<u32>) -> u32 {
    var x = p.x * 1973u + p.y * 9277u + 26699u;
    x = (x ^ (x >> 15u)) * 2246822519u;
    x = (x ^ (x >> 13u)) * 3266489917u;
    return x ^ (x >> 16u);
}

fn alive_at(p: vec2<i32>, size: vec2<i32>) -> u32 {
    return u32(textureLoad(src, (p + size) % size, 0).r > 0.5);
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>, @builtin(local_invocation_index) li: u32) {
    let size = vec2<i32>(textureDimensions(dst));
    let p = vec2<i32>(id.xy);
    if all(p < size) {
        let old = textureLoad(src, p, 0);
        let was = u32(old.r > 0.5);
        var live = 0u;
        if SEEDING {
            live = u32(hash(id.xy) % 4u == 0u);
        } else {
            var n = 0u;
            for (var dy = -1; dy <= 1; dy++) {
                for (var dx = -1; dx <= 1; dx++) {
                    if dx != 0 || dy != 0 { n += alive_at(p + vec2(dx, dy), size); }
                }
            }
            live = select(u32(n == 3u), u32(n == 2u || n == 3u), was == 1u);
        }
        let l = f32(live);
        textureStore(dst, p, vec4(l, max(l, old.g * 0.9), max(0.8 * l, old.b * 0.97), 1.0));
        atomicAdd(&wg_alive, live);
        atomicAdd(&wg_changed, u32(live != was));
    }
    workgroupBarrier();
    if li == 0u {
        atomicAdd(&stats[0], atomicLoad(&wg_alive));
        atomicAdd(&stats[1], atomicLoad(&wg_changed));
    }
}
