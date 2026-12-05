// Generated from materials/graph_data/glaze.pgraph (surface@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import prism_generated::glaze;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let sample = textureSample(glaze::env, glaze::env_sampler, in.world_normal);
    var metal: f32;
@if(QUALITY_LOW) {
    metal = 0.0;
}
@if(!QUALITY_LOW) {
    metal = 0.6;
}
    s.base_color = sample.rgb * glaze::instance_at(in.tag).shade.rgb;
    s.metallic = metal;
    s.roughness = mix(0.8, 0.05, glaze::instance_at(in.tag).wetness);
    return s;
}
