// Generated from materials/graph_water.pgraph (surface@1). Edit the graph, not this file.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface, VertexInput, VertexOut, default_vertex, local_to_world};
import bevy_prism::scene::{color, depth_linear, fragment_depth_linear, screen_uv};
import prism_generated::graph_water;

struct WaveOut {
    h: f32,
    dx: f32,
    dz: f32,
}

fn wave(p: vec2<f32>, t: f32, dir: vec2<f32>, len: f32, speed: f32) -> WaveOut {
    var o: WaveOut;
    let k = 6.2831855 / len;
    let d = normalize(dir);
    let phase = k * dot(d, p) - t * speed * k;
    let mul = k * cos(phase);
    o.h = sin(phase);
    o.dx = mul * d.x;
    o.dz = mul * d.y;
    return o;
}

struct Varyings {
    wave_height: f32,
}

fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut {
    var o = default_vertex(in);
    let world_position = local_to_world(in, in.local_position);
    let swizzle = world_position.xz;
    let time = in.time;
    let wave_2 = wave(swizzle, time, vec2<f32>(1.0, 0.3), 7.0, 1.2);
    let wave_3 = wave(swizzle, time, vec2<f32>(-0.4, 1.0), 4.3, 0.9);
    let wave_4 = wave(swizzle, time, vec2<f32>(0.7, -0.8), 2.1, 0.7);
    let height = (wave_2.h * 1.0 + wave_3.h * 0.6 + wave_4.h * 0.3) * graph_water::params.wave_amp;
    let slope_x = (wave_2.dx * 1.0 + wave_3.dx * 0.6 + wave_4.dx * 0.3) * graph_water::params.wave_amp;
    let slope_z = (wave_2.dz * 1.0 + wave_3.dz * 0.6 + wave_4.dz * 0.3) * graph_water::params.wave_amp;
    o.world_position = world_position + vec3<f32>(0.0, height, 0.0);
    o.world_normal = normalize(vec3<f32>(-slope_x, 1.0, -slope_z));
    (*v).wave_height = height;
    return o;
}

fn surface(in: SurfaceInput, v: Varyings) -> Surface {
    var s = default_surface();
    var base: vec3<f32>;
@if(!DEBUG_HEIGHT) {
    let screen_uv_2 = screen_uv(in.frag_coord);
    let swizzle = in.world_position.xz;
    let behind = color(screen_uv_2 + vec2<f32>(sin(swizzle.y * 9.0), cos(swizzle.x * 7.0)) * graph_water::params.distortion);
    let depth_linear_2 = depth_linear(in.frag_coord);
    let fragment_depth_linear_2 = fragment_depth_linear(in.frag_coord);
    let depth = max(depth_linear_2 - fragment_depth_linear_2, 0.0);
    let fade = smoothstep(0.0, 1.0, saturate(depth / graph_water::params.fade_distance));
    base = mix(mix(behind * graph_water::params.shallow.rgb, graph_water::params.deep.rgb, fade), graph_water::params.foam.rgb, 1.0 - smoothstep(0.0, 0.12, depth)) + vec3<f32>(0.07, 0.09, 0.1) * saturate(v.wave_height * 3.0);
}
@if(DEBUG_HEIGHT) {
    base = vec3<f32>(1.0, 1.0, 1.0) * (v.wave_height / (graph_water::params.wave_amp * 1.9) * 0.5 + 0.5);
}
    s.base_color = base;
    return s;
}
