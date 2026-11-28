// "Reduced grass" for the inspector tests: `SwayBlades` writes each blade's gust.
import prism_generated::sway_blades::blades;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&blades) {
        return;
    }
    blades[i].sway = f32(i) * 0.5;
}
