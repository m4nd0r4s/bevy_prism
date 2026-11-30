// Copy (for prism_asset/tests/mat2d.rs) of the test SpriteSurface of prism_material/tests/sprite_surface.rs: dissolve by a noise texture; with the
// GLOW variant, the edge of the cut takes the `edge` color.
import bevy_prism::sprite::{SpriteInput, sprite_texture, sprite_final};
import prism_generated::dissolve;

fn sprite(in: SpriteInput) -> vec4<f32> {
    let n = textureSample(dissolve::noise, dissolve::noise_sampler, in.uv).r;
    if n < dissolve::params.amount {
        discard;
    }
    var c = sprite_final(in, sprite_texture(in));
    @if(GLOW) {
        if n < dissolve::params.amount + 0.1 {
            c = vec4<f32>(dissolve::params.edge.rgb, c.a);
        }
    }
    return c;
}
