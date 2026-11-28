// Test SpriteSurface (tests/sprite_surface.rs): Bevy's sprite unchanged (atlas, flip,
// tint and alpha through the bevy_prism::sprite functions).
import bevy_prism::sprite::{SpriteInput, sprite_texture, sprite_final};

fn sprite(in: SpriteInput) -> vec4<f32> {
    return sprite_final(in, sprite_texture(in));
}
