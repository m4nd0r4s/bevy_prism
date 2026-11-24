// Anima 100 mil cubos (GpuInstances): uma onda sobre a grade, cor pela altura.
import prism_generated::wave::{cubes, probe, time};
import bevy_prism::instances::InstanceTransform;

const SIDE: u32 = 317u;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&cubes) { return; }
    let g = vec2<f32>(f32(i % SIDE), f32(i / SIDE)) - f32(SIDE) * 0.5;
    let r = length(g);
    let h = sin(r * 0.15 - time * 2.0) * 6.0 * exp(-r * 0.01) + sin(g.x * 0.05 + time) * 2.0;
    let t = clamp(h / 16.0 + 0.5, 0.0, 1.0);
    let color = mix(vec3(0.1, 0.25, 0.9), vec3(1.0, 0.55, 0.1), t);
    cubes[i] = InstanceTransform(vec4(g.x, h, g.y, 0.8), vec4(color, 1.0));
    if i == 0u { probe[0] = bitcast<u32>(h); }
}
