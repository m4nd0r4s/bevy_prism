// Soma uma constante (tests/post_process.rs, `post_order`).
import bevy_prism::post::PostInput;
import prism_generated::grade_lift;

fn post(in: PostInput) -> vec4<f32> {
    return vec4(in.color.rgb + grade_lift::params.lift.rgb, in.color.a);
}
