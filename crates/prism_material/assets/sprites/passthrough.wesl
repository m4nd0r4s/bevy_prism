// SpriteSurface de teste (tests/sprite_surface.rs): o sprite do Bevy sem mudança (atlas, flip,
// tint e alfa pelas funções do bevy_prism::sprite).
import bevy_prism::sprite::{SpriteInput, sprite_texture, sprite_final};

fn sprite(in: SpriteInput) -> vec4<f32> {
    return sprite_final(in, sprite_texture(in));
}
