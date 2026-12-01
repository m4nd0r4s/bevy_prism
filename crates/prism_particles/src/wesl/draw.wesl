// bevy_prism::particles::draw (also registered as bevy_prism::vfx::draw, the v1 name) — helpers for
// the `vertex()` of a SurfaceMaterial that draws particles (`ParticleRender::billboard`): the
// instance's 1×1 quad facing the camera, at the particle's position and size. The particle color
// lives in the instance: in `surface()`, read `<material>::instances[in.instance_index].color`
// (the vertex color only reaches the fragment if the mesh has the color attribute, and the
// particle quad does not). A material with `ParticleMaterial::EXTRAS` also reads
// `<material>::extras[in.instance_index]` = (rotation, life01, age, id as bits).
import bevy_prism::surface::{VertexInput, VertexOut, default_vertex};
import bevy_prism::instances::InstanceTransform;
import bevy_prism::scene;

// Billboard turned by `rotation` radians around the view axis.
fn billboard_rotated(in: VertexInput, inst: InstanceTransform, rotation: f32) -> VertexOut {
    var out = default_vertex(in);
    let right = scene::camera_right();
    let up = scene::camera_up();
    let s = inst.position_scale.w;
    let c = cos(rotation);
    let sn = sin(rotation);
    let lx = in.local_position.x * c - in.local_position.y * sn;
    let ly = in.local_position.x * sn + in.local_position.y * c;
    out.world_position = inst.position_scale.xyz + (right * lx + up * ly) * s;
    out.world_normal = -scene::camera_forward();
    return out;
}

fn billboard(in: VertexInput, inst: InstanceTransform) -> VertexOut {
    return billboard_rotated(in, inst, 0.0);
}
