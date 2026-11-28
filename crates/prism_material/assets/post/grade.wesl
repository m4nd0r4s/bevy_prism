// Dois efeitos não comutativos (tests/post_process.rs, `post_order`): escala e soma.
import bevy_prism::post::PostInput;
import prism_generated::grade_scale;

fn post(in: PostInput) -> vec4<f32> {
    return vec4(in.color.rgb * grade_scale::params.scale, in.color.a);
}
