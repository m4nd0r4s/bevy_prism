// Módulo do usuário do material `Spark` (exemplos particles e vfx): billboards das partículas
// do prism_vfx (instâncias em spark::instances), um disco suave com a cor da partícula.
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface};
import bevy_prism::vfx::draw::billboard;
import prism_generated::spark;

fn vertex(in: VertexInput) -> VertexOut {
    return billboard(in, spark::instances[in.instance_index]);
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let color = spark::instances[in.instance_index].color;
    let d = length(in.uv * 2.0 - 1.0);
    let a = color.a * (1.0 - smoothstep(0.4, 1.0, d));
    if a < 0.004 {
        discard;
    }
    s.base_color = color.rgb * spark::params.intensity;
    s.alpha = a;
    return s;
}
