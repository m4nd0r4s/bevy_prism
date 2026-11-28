// bevy_prism::vfx::draw — helper for the `vertex()` of a SurfaceMaterial that draws particles
// (VfxRender::billboard): the instance's 1×1 quad facing the camera, at the particle's position
// and size. The particle color lives in the instance: in `surface()`, read
// `<material>::instances[in.instance_index].color` (the vertex color only reaches the fragment if
// the mesh has the color attribute, and the prism_vfx quad does not).
import bevy_prism::surface::{VertexInput, VertexOut, default_vertex};
import bevy_prism::instances::InstanceTransform;
import bevy_prism::scene;

fn billboard(in: VertexInput, inst: InstanceTransform) -> VertexOut {
    var out = default_vertex(in);
    let right = scene::camera_right();
    let up = scene::camera_up();
    let s = inst.position_scale.w;
    out.world_position = inst.position_scale.xyz
        + (right * in.local_position.x + up * in.local_position.y) * s;
    out.world_normal = -scene::camera_forward();
    return out;
}
