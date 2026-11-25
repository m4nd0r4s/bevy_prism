// Módulo do usuário do material `Water` (exemplo water).
// - vertex(): três ondas direcionais somadas, com a normal analítica (derivadas parciais).
// - surface(): depth fade pela depth do prepass (bevy_prism::scene), transmissão especular,
//   ondulações finas por ruído e espuma onde a água é rasa.
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex, NORMAL_SPACE_WORLD};
import bevy_prism::scene::{scene_depth_linear, fragment_depth_linear};
import bevy_prism::noise::{simplex2, fbm2};
import prism_generated::water;

// (direção, comprimento de onda, velocidade, peso)
fn wave(p: vec2<f32>, t: f32, dir: vec2<f32>, len: f32, speed: f32) -> vec3<f32> {
    let k = 6.2831853 / len;
    let d = normalize(dir);
    let phase = k * dot(d, p) - t * speed * k;
    // (altura, d/dx, d/dz)
    return vec3<f32>(sin(phase), k * cos(phase) * d.x, k * cos(phase) * d.y);
}

fn waves(p: vec2<f32>, t: f32) -> vec3<f32> {
    return wave(p, t, vec2<f32>(1.0, 0.3), 7.0, 1.2) * 1.0
        + wave(p, t, vec2<f32>(-0.4, 1.0), 4.3, 0.9) * 0.6
        + wave(p, t, vec2<f32>(0.7, -0.8), 2.1, 0.7) * 0.3;
}

fn vertex(in: VertexInput) -> VertexOut {
    var out = default_vertex(in);
    let w = waves(out.world_position.xz, in.time) * water::params.wave_amp;
    out.world_position.y += w.x;
    out.world_normal = normalize(vec3<f32>(-w.y, 1.0, -w.z));
    return out;
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    // Quanta água há entre a superfície e o fundo (na direção da view, em metros).
    let depth = max(scene_depth_linear(in.frag_coord) - fragment_depth_linear(in.frag_coord), 0.0);
    let fade = saturate(depth / water::params.fade_distance);
    let t = in.time;

    // Ondulações finas: gradiente de dois ruídos que se movem em direções diferentes.
    let p = in.world_position.xz;
    let e = 0.05;
    let r0 = fbm2(p * 0.8 + vec2<f32>(t * 0.15, t * 0.05), 3, 2.0, 0.5) + simplex2(p * 3.1 - vec2<f32>(t * 0.1, -t * 0.2)) * 0.4;
    let rx = fbm2((p + vec2<f32>(e, 0.0)) * 0.8 + vec2<f32>(t * 0.15, t * 0.05), 3, 2.0, 0.5) + simplex2((p + vec2<f32>(e, 0.0)) * 3.1 - vec2<f32>(t * 0.1, -t * 0.2)) * 0.4;
    let rz = fbm2((p + vec2<f32>(0.0, e)) * 0.8 + vec2<f32>(t * 0.15, t * 0.05), 3, 2.0, 0.5) + simplex2((p + vec2<f32>(0.0, e)) * 3.1 - vec2<f32>(t * 0.1, -t * 0.2)) * 0.4;
    let slope = vec2<f32>(rx - r0, rz - r0) / e * 0.025;
    let n = normalize(in.world_normal + vec3<f32>(-slope.x, 0.0, -slope.y));

    // Cor: rasa (turquesa, quase só transmissão) → funda (escura, quase opaca).
    var c = mix(water::params.shallow.rgb, water::params.deep.rgb, smoothstep(0.0, 1.0, fade));
    // Espuma onde quase não há água (beira, em volta dos objetos), quebrada por ruído.
    let foam_noise = simplex2(p * 4.0 + vec2<f32>(t * 0.3, 0.0)) * 0.5 + 0.5;
    let foam = (1.0 - smoothstep(0.0, 0.1 + 0.08 * foam_noise, depth)) * smoothstep(0.25, 0.6, foam_noise + 0.3);

    s.base_color = mix(c, water::params.foam.rgb, foam);
    s.roughness = mix(0.04, 0.6, foam);
    s.metallic = 0.0;
    s.reflectance = 0.35;   // F0 ≈ 0,02 (água)
    // Sem environment map, o reflexo especular da luz ambiente deixa a água leitosa: atenua.
    s.occlusion = mix(0.35, 1.0, foam);
    // Rasa: quase só transmissão (a cor rasa só tinge o fundo); funda: quase opaca e escura.
    s.transmission = (1.0 - 0.92 * pow(fade, 1.5)) * (1.0 - foam);
    s.thickness = 0.08;
    s.ior = 1.33;
    s.normal = normalize(mix(n, in.world_normal, foam));
    s.normal_space = NORMAL_SPACE_WORLD;
    return s;
}
