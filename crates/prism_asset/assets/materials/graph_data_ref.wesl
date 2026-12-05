// The hand-written twin of `graph_data.pgraph` (tests/graph_data.rs), in the style of `rock.wesl`:
// per-entity values, a global, a cube, a 3D and a 2D-array texture, an enum variant and a feature.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::globals::dd_wind::dd_wind;
import prism_generated::graph_data_ref;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let inst = graph_data_ref::instance_at(in.tag);
    let sky = textureSample(graph_data_ref::env, graph_data_ref::env_sampler, in.world_normal);
    let vol = textureSample(graph_data_ref::vol, graph_data_ref::vol_sampler, vec3<f32>(in.uv.x, in.uv.y, 0.6));
    let layer = textureSample(graph_data_ref::layers, graph_data_ref::layers_sampler, in.uv, 2);
    s.base_color = mix(sky.rgb * graph_data_ref::params.tint.rgb, vol.rgb, 0.5) * inst.shade.rgb;
    s.roughness = mix(0.6, 0.1, inst.wetness);
    s.emissive = layer.rgb * (dd_wind.strength * 0.05);
@if(QUALITY_LOW) {
    s.metallic = 0.0;
}
@if(QUALITY_MEDIUM) {
    s.metallic = 0.25;
}
@if(QUALITY_HIGH) {
    s.metallic = 0.5;
}
    s.clearcoat = 1.0;
    return s;
}
