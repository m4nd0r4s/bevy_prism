// Physarum agents (the `physarum` example): each agent senses the trail ahead, to the left and to
// the right, turns toward the strongest, steps forward and deposits into the trail texture.
//   Seed (RunOnce, 1 thread/agent): positions in a small blob, random headings
//   Move (1 thread/agent):          sense, rotate, move, deposit
// The trail is one `r32float` storage texture that the agents read and write in the same pass
// (`read_write` exists for r32float): two agents on one texel may overwrite each other's deposit,
// which the model does not mind (Jones, "Characteristics of pattern formation and evolution in
// approximations of Physarum transport networks", 2010).
import prism_generated::agents::{agents, trail, sim};
import physarum::types::Agent;
import bevy_prism::random::{pcg, u32_to_unit};

const TAU: f32 = 6.2831853;

// The uniform's packing (see `Sim` in physarum.rs).
fn sensor_angle() -> f32 { return sim.agent.x; }
fn sensor_dist() -> f32 { return sim.agent.y; }
fn turn_rate() -> f32 { return sim.agent.z; }
fn speed() -> f32 { return sim.agent.w; }
fn deposit() -> f32 { return sim.trail.x; }
fn cap() -> f32 { return sim.trail.y; }
fn size() -> f32 { return sim.world.x; }
fn dish() -> f32 { return sim.world.y; }
fn seed_radius() -> f32 { return sim.world.z; }

fn rnd(seed: u32) -> f32 {
    return u32_to_unit(pcg(seed));
}

fn texel(p: vec2<f32>) -> vec2<u32> {
    let s = i32(size());
    return vec2<u32>(clamp(vec2<i32>(floor(p)), vec2<i32>(0), vec2<i32>(s - 1)));
}

fn sense(p: vec2<f32>, angle: f32) -> f32 {
    let q = p + vec2<f32>(cos(angle), sin(angle)) * sensor_dist();
    return textureLoad(trail, texel(q)).r;
}

@if(PASS_SEED)
fn run(i: u32) {
    // A blob around the middle of the dish: the colony grows outward from it.
    let r = seed_radius() * sqrt(rnd(i * 3u + 1u));
    let a = TAU * rnd(i * 3u + 2u);
    let c = vec2<f32>(size() * 0.5);
    agents[i] = Agent(c + vec2<f32>(cos(a), sin(a)) * r, TAU * rnd(i * 3u + 3u), 0.0);
}

@if(PASS_MOVE)
fn run(i: u32) {
    var a = agents[i];
    let seed = pcg(i ^ (sim.ids.x * 2654435761u));
    let f = sense(a.pos, a.angle);
    let l = sense(a.pos, a.angle + sensor_angle());
    let r = sense(a.pos, a.angle - sensor_angle());
    let k = u32_to_unit(seed);
    if f > l && f > r {
        // straight on
    } else if f < l && f < r {
        a.angle += (k - 0.5) * 2.0 * turn_rate();
    } else if l > r {
        a.angle += k * turn_rate();
    } else if r > l {
        a.angle -= k * turn_rate();
    }
    var np = a.pos + vec2<f32>(cos(a.angle), sin(a.angle)) * speed();
    // The dish: an agent that reaches the wall turns back toward the middle.
    let c = vec2<f32>(size() * 0.5);
    let off = np - c;
    let d = length(off);
    if d > dish() - 3.0 {
        a.angle = atan2(-off.y, -off.x) + (rnd(seed) - 0.5) * 1.4;
        np = c + off / d * (dish() - 3.5);
    }
    a.pos = np;
    let t = texel(np);
    let old = textureLoad(trail, t).r;
    textureStore(trail, t, vec4<f32>(min(old + deposit(), cap()), 0.0, 0.0, 0.0));
    agents[i] = a;
}

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= arrayLength(&agents) { return; }
    run(id.x);
}
