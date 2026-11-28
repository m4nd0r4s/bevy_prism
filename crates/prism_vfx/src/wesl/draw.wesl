// bevy_prism::vfx::draw — ajuda para o `vertex()` de um SurfaceMaterial que desenha partículas
// (VfxRender::billboard): o quad 1×1 da instância virado para a câmera, na posição e no
// tamanho da partícula. A cor da partícula fica na instância: no `surface()`, leia
// `<material>::instances[in.instance_index].color` (a cor de vértice só chega ao fragmento se a
// mesh tiver o atributo de cor, e o quad do prism_vfx não tem).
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
