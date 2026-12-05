// Generated from materials/graph_data.pgraph (surface@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::globals::dd_wind::dd_wind;
import prism_generated::graph_data;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let sample = textureSample(graph_data::env, graph_data::env_sampler, in.world_normal);
    let split = in.uv;
    let sample_2 = textureSample(graph_data::vol, graph_data::vol_sampler, vec3<f32>(split.x, split.y, 0.6));
    var metal: f32;
@if(!QUALITY_LOW) {
    var quality_medium: f32;
    @if(QUALITY_MEDIUM) {
        quality_medium = 0.25;
    }
    @if(!QUALITY_MEDIUM) {
        quality_medium = 0.5;
    }
    metal = quality_medium;
}
@if(QUALITY_LOW) {
    metal = 0.0;
}
    let sample_3 = textureSample(graph_data::layers, graph_data::layers_sampler, in.uv, 2);
    s.base_color = mix(sample.rgb * graph_data::params.tint.rgb, sample_2.rgb, 0.5) * graph_data::instance_at(in.tag).shade.rgb;
    s.metallic = metal;
    s.roughness = mix(0.6, 0.1, graph_data::instance_at(in.tag).wetness);
    s.emissive = sample_3.rgb * (dd_wind.strength * 0.05);
    s.clearcoat = 1.0;
    return s;
}
