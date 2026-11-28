// Sprite do exemplo `material2d` (SpriteSurface sobre o SpriteMaterial<M> do Bevy): dissolve por
// ruído, com a borda do corte acesa. O atlas, o flip e o tint do Sprite valem (sprite_texture e
// sprite_final do bevy_prism::sprite).
import bevy_prism::sprite::{SpriteInput, sprite_texture, sprite_final};
import prism_generated::dissolve;

fn sprite(in: SpriteInput) -> vec4<f32> {
    let n = textureSample(dissolve::noise, dissolve::noise_sampler, in.uv * 0.5).r;
    let a = dissolve::params.amount;
    if n < a {
        discard;
    }
    var c = sprite_final(in, sprite_texture(in));
    if a > 0.0 && n < a + dissolve::params.edge_width {
        c = vec4<f32>(dissolve::params.edge.rgb, c.a);
    }
    return c;
}
