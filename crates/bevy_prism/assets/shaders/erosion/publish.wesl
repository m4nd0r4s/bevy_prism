// Erosion, end of the frame: the current state goes to `display` (the texture the terrain material
// reads, so it never has to know which side of the ping-pong is the front), and the moisture,
// which remembers where water has been and dries slowly, is updated.
import prism_generated::publish::{terrain_in, display, moisture};

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = vec2<u32>(textureDimensions(terrain_in));
    if any(id.xy >= n) { return; }
    let t = textureLoad(terrain_in, vec2<i32>(id.xy), 0);
    textureStore(display, id.xy, t);
    let m = textureLoad(moisture, id.xy).r;
    let wet = saturate(t.y * 45.0 + t.z * 2.0);
    textureStore(moisture, id.xy, vec4<f32>(max(m * 0.9975, wet), 0.0, 0.0, 0.0));
}
