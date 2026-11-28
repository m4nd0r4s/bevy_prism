// 2D fluid, step 1: the "splat" (mouse or script) adds force to the velocity and dye to the ink,
// with a Gaussian weight around `params.pos` (the force is an acceleration: × dt).
import prism_generated::splat::{vel_in, vel_out, dye_in, dye_out, params};

const N: u32 = 512u;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= N || id.y >= N { return; }
    let i = id.y * N + id.x;
    let p = params[0];
    let d = vec2<f32>(id.xy) - p.pos;
    let w = exp(-dot(d, d) / (p.radius * p.radius)) * p.strength;
    vel_out[i] = vel_in[i] + p.force * (w * p.dt);
    let c = textureLoad(dye_in, vec2<i32>(id.xy), 0);
    textureStore(dye_out, id.xy, c + p.color * w);
}
