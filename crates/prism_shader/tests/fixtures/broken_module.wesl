// Import de MÓDULO inexistente (o Bevy deixaria o shader pendente para sempre).
import game::nope::Thing;

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    var t: Thing;
}
