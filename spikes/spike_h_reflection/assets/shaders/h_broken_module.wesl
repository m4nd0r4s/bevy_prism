// Import of a nonexistent MODULE (Bevy treats it as "import not yet available").
import game::nope::Thing;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    var t: Thing;
}
