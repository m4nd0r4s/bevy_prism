// Por câmera: grava a largura do viewport (view uniform) e a largura da depth do prepass.
import prism_generated::view_probe::{out, view, depth};

@compute @workgroup_size(1)
fn main() {
    let i = atomicAdd(&out[0], 1u);
    if i < 4u {
        atomicStore(&out[1u + 2u * i], u32(view.viewport.z));
        atomicStore(&out[2u + 2u * i], textureDimensions(depth).x);
    }
}
