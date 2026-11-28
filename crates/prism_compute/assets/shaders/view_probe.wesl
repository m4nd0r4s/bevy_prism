// Per camera: writes the viewport width (view uniform) and the prepass depth width.
import prism_generated::view_probe::{out, view, depth};

@compute @workgroup_size(1)
fn main() {
    let i = atomicAdd(&out[0], 1u);
    if i < 4u {
        atomicStore(&out[1u + 2u * i], u32(view.viewport.z));
        atomicStore(&out[2u + 2u * i], textureDimensions(depth).x);
    }
}
