// storm_coast example: the post flash of a lightning strike. It returns the whole effect; the camera's
// `PostWeight` for this effect (driven by the Vfx's `PostPulse` track) blends it with the image.
// A cold lift over the whole picture (the blacks rise, the colors drain toward blue-white), a glare
// around the bolt's screen position. (No blur: it would smear the rain and the bolt away.)
import bevy_prism::post::PostInput;
import prism_generated::lightning_flash::params;

fn post(in: PostInput) -> vec4<f32> {
    let center = params.center.xy;
    let aspect = in.size.x / in.size.y;
    let src = in.color.rgb;
    let d = length((in.uv - center) * vec2<f32>(aspect, 1.0));
    let glare = params.color.rgb * params.glow * (0.8 * exp(-d * 2.6) + 1.6 * exp(-d * 13.0));
    let lum = dot(src, vec3<f32>(0.2126, 0.7152, 0.0722));
    let lifted = mix(src, vec3<f32>(lum), 0.4) * params.gain + params.color.rgb * params.lift;
    return vec4<f32>(lifted + glare, in.color.a);
}
