// bevy_prism::sprite — input of a SpriteSurface's `sprite()` (docs/phase-5-design.md §4.3).
// Registered by `prism_material` (`2d` feature). Wraps the public functions of
// bevy_sprite_render::sprite_mesh::functions (0.20.1): the `Sprite`'s atlas, flip, tiling,
// slicing, tint and alpha still apply inside `sprite()`.
//
// Usage:
//     import bevy_prism::sprite::{SpriteInput, sprite_texture, sprite_final};
//     fn sprite(in: SpriteInput) -> vec4<f32> { return sprite_final(in, sprite_texture(in)); }
import bevy_sprite_render::sprite_mesh::functions as sprite_functions;

// What the user's `sprite()` receives.
struct SpriteInput {
    // UV of the sprite quad (0..1, before atlas/flip; `sprite_texture` applies both).
    uv: vec2<f32>,
    // Position in the 2D world.
    world_position: vec2<f32>,
    // @builtin(position).
    frag_coord: vec4<f32>,
    // [0,1] in the viewport.
    screen_uv: vec2<f32>,
    // Index of the sprite's mesh in the batch (Bevy's functions need it).
    instance_index: u32,
    // Seconds since startup (globals.time).
    time: f32,
}

// The sprite texture at `in.uv`, with atlas, flip, tiling and slicing, without the tint.
fn sprite_texture(in: SpriteInput) -> vec4<f32> {
    return sprite_functions::sample_sprite_texture(in.uv, in.instance_index);
}

// The sprite texture at a quad `uv` (0..1), with atlas, flip, tiling and slicing, without the tint.
fn sprite_texture_at(in: SpriteInput, uv: vec2<f32>) -> vec4<f32> {
    return sprite_functions::sample_sprite_texture(uv, in.instance_index);
}

// Applies the sprite's tint (`Sprite::color`) and alpha discard to `color`.
fn sprite_final(in: SpriteInput, color: vec4<f32>) -> vec4<f32> {
    return sprite_functions::get_final_color(color, in.instance_index);
}
