// SpriteSurface de teste (tests/sprite_surface.rs): dissolve por textura de ruído; com a variante
// GLOW, a borda do corte fica na cor `edge`.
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
