// Template de fragment gerado: converte o IO próprio no VertexOutput do Bevy para chamar o PBR.
import bevy_pbr::render::{
    forward_io::VertexOutput,
    pbr_fragment::pbr_input_from_vertex_output,
    pbr_functions,
    mesh_functions,
};
import bevy_prism::globals::weather::weather;
import prism_generated::p3mat;
import prism_generated::p3mat::PrismVertexOutput;
import package::materials::p3_user;

@fragment
fn fragment(pin: PrismVertexOutput, @builtin(front_facing) is_front: bool) -> @location(0) vec4<f32> {
    var b: VertexOutput;
    b.position = pin.position;
    b.world_position = pin.world_position;
    b.world_normal = pin.world_normal;
    b.instance_index = pin.instance_index;
    var vary: p3_user::Varyings;
    vary.wave = pin.v_wave;
    vary.tint = pin.v_tint;

    // Só para provar que o caminho PBR compila com o VertexOutput reconstruído.
    let pbr = pbr_input_from_vertex_output(b, is_front, false);
    let lit = pbr_functions::apply_pbr_lighting(pbr);

    let tag = mesh_functions::get_tag(pin.instance_index);
    let inst = p3mat::instance(tag);
    let c = p3_user::surface(inst.color.rgb, vary) * weather.tint.rgb * p3mat::params.base.rgb;
    return vec4<f32>(c + lit.rgb * 0.0, 1.0);
}
