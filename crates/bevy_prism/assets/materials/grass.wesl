// Módulo do usuário do material `Grass` (exemplo grass), desenhado com GpuInstances: cada
// instância é uma lâmina de grass::blades (o buffer compactado pelo culling por câmera).
// O vento vem do global `Weather`, o mesmo que o kernel de culling lê.
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex};
import bevy_prism::globals::weather::weather;
import bevy_prism::math::rotate_y;
import bevy_prism::random::{xxhash32_2, u32_to_unit};
import bevy_prism::noise::simplex2;
import prism_generated::grass;

struct Varyings {
    height01: f32,
    tint: f32,
    meadow: f32,
}

fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut {
    let b = grass::blades[in.instance_index];
    var out = default_vertex(in);
    let h = in.local_position.y;
    let x = in.local_position.x;
    // Tremulação rápida, proporcional ao vento.
    let flutter = sin(weather.time * 5.0 + b.position.x * 1.7 + b.position.z * 1.1)
        * 0.12 * weather.wind_strength;
    let lean = b.lean + flutter;
    // A lâmina no próprio espaço: x atravessa, y sobe, curva para +z (inclinação).
    let p = vec3<f32>(x * b.width, h * b.height * (1.0 - 0.25 * lean * lean * h), lean * b.height * h * h);
    var world = b.position + rotate_y(p, b.facing);
    // Rajada (do kernel): curva a ponta na direção do vento e abaixa um pouco.
    let w = b.sway * b.height * h * h;
    world += vec3<f32>(weather.wind_dir.x * w, -0.45 * w * w / max(b.height, 0.05), weather.wind_dir.y * w);
    out.world_position = world;
    // Normal da curva, arredondada através da lâmina e puxada para cima (luz mais suave).
    let n = rotate_y(normalize(vec3<f32>(x * 1.8, -2.0 * lean * h, 1.0)), b.facing);
    out.world_normal = normalize(mix(n, vec3<f32>(0.0, 1.0, 0.0), 0.4));
    (*v).height01 = h;
    // Variação estável por lâmina (a ordem em `blades` muda todo frame).
    (*v).tint = u32_to_unit(xxhash32_2(bitcast<vec2<u32>>(b.position.xz)));
    // Manchas grandes de cor no campo (estáveis no mundo).
    (*v).meadow = simplex2(b.position.xz * 0.045) * 0.5 + 0.5;
    return out;
}

fn surface(in: SurfaceInput, v: Varyings) -> Surface {
    var s = default_surface();
    let h = v.height01;
    var c = mix(grass::params.base.rgb, grass::params.tip.rgb, smoothstep(0.0, 1.0, h));
    c *= 0.75 + 0.5 * v.tint;
    c = mix(c * vec3<f32>(0.7, 0.85, 0.75), c * vec3<f32>(1.25, 1.05, 0.6), smoothstep(0.2, 0.8, v.meadow));
    c = mix(c, grass::params.dry.rgb * (0.6 + 0.4 * h), smoothstep(0.82, 1.0, v.tint));
    s.base_color = c;
    s.occlusion = mix(0.25, 1.0, smoothstep(0.0, 0.7, h));
    s.roughness = 0.6;
    s.reflectance = 0.3;
    s.subsurface = 0.55;
    return s;
}
