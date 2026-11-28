// Demo `sprite_game` (SpriteSurface sobre o SpriteMaterial<M> do Bevy): o inimigo pisca em branco
// ao levar dano (`flash`) e se dissolve por ruído ao morrer (`dissolve`), com a borda do corte
// acesa. O atlas, o flip e o tint do Sprite valem (sprite_texture e sprite_final).
import bevy_prism::sprite::{SpriteInput, sprite_texture, sprite_final};
import prism_generated::enemy_skin;

fn sprite(in: SpriteInput) -> vec4<f32> {
    let n = textureSample(enemy_skin::noise, enemy_skin::noise_sampler, in.uv * 0.5).r;
    let a = enemy_skin::params.dissolve;
    if n < a {
        discard;
    }
    var c = sprite_final(in, sprite_texture(in));
    if a > 0.0 && n < a + enemy_skin::params.edge_width {
        c = vec4<f32>(enemy_skin::params.edge.rgb, c.a);
    }
    return vec4<f32>(mix(c.rgb, vec3<f32>(1.0), enemy_skin::params.flash), c.a);
}
