// vfx_explosion example: the post pulse of an explosion. A radial zoom blur toward the blast's
// screen position and a flash of the blast's color over the image. It returns the full effect; the
// camera's `PostWeight` (driven by the Vfx's `PostPulse` track) fades it in and out.
import bevy_prism::post::{PostInput, sample_source};
import prism_generated::blast_flash::params;

fn post(in: PostInput) -> vec4<f32> {
    let center = params.center.xy;
    var acc = vec3<f32>(0.0);
    for (var i = 0; i < 8; i++) {
        let k = f32(i) / 7.0;
        acc += sample_source(center + (in.uv - center) * (1.0 - params.zoom * k)).rgb;
    }
    let blurred = acc / 8.0;
    let d = length((in.uv - center) * vec2<f32>(in.size.x / in.size.y, 1.0));
    let glow = params.color.rgb * params.glow * exp(-d * 2.2);
    return vec4<f32>(blurred + glow, in.color.a);
}
