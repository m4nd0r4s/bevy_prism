// bevy_prism::sprite — entrada do `sprite()` de um SpriteSurface (docs/phase-5-design.md §4.3).
// Registrado pelo `prism_material` (feature `2d`). Envolve as funções públicas do
// bevy_sprite_render::sprite_mesh::functions (0.20.1): o atlas, o flip, o tiling, o slicing, o
// tint e o alfa do `Sprite` continuam valendo dentro do `sprite()`.
//
// Uso:
//     import bevy_prism::sprite::{SpriteInput, sprite_texture, sprite_final};
//     fn sprite(in: SpriteInput) -> vec4<f32> { return sprite_final(in, sprite_texture(in)); }
import bevy_sprite_render::sprite_mesh::functions as sprite_functions;

// O que o `sprite()` do usuário recebe.
struct SpriteInput {
    // UV do quad do sprite (0..1, antes do atlas/flip; o `sprite_texture` aplica os dois).
    uv: vec2<f32>,
    // Posição no mundo 2D.
    world_position: vec2<f32>,
    // @builtin(position).
    frag_coord: vec4<f32>,
    // [0,1] no viewport.
    screen_uv: vec2<f32>,
    // Índice da mesh do sprite no lote (as funções do Bevy precisam dele).
    instance_index: u32,
    // Segundos desde o início (globals.time).
    time: f32,
}

// A textura do sprite em `in.uv`, com atlas, flip, tiling e slicing, sem o tint.
fn sprite_texture(in: SpriteInput) -> vec4<f32> {
    return sprite_functions::sample_sprite_texture(in.uv, in.instance_index);
}

// A textura do sprite num `uv` do quad (0..1), com atlas, flip, tiling e slicing, sem o tint.
fn sprite_texture_at(in: SpriteInput, uv: vec2<f32>) -> vec4<f32> {
    return sprite_functions::sample_sprite_texture(uv, in.instance_index);
}

// Aplica o tint (`Sprite::color`) e o descarte de alfa do sprite a `color`.
fn sprite_final(in: SpriteInput, color: vec4<f32>) -> vec4<f32> {
    return sprite_functions::get_final_color(color, in.instance_index);
}
