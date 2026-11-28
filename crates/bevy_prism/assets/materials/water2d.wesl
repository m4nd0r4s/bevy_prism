// Fundo do exemplo `material2d` (SurfaceMaterial2d, contrato surface2d@1): água animada por duas
// camadas de ruído que deslizam com o tempo; a variante FOAM acrescenta espuma nas cristas.
import bevy_prism::surface2d::{Surface2dInput, Surface2d, default_surface2d};
import prism_generated::water2d;

fn surface2d(in: Surface2dInput) -> Surface2d {
    var s = default_surface2d();
    let p = in.world_position * 0.0025;
    let t = in.time * water2d::params.speed;
    let n1 = textureSample(water2d::noise, water2d::noise_sampler, p + vec2<f32>(t * 0.05, t * 0.02)).r;
    let n2 = textureSample(water2d::noise, water2d::noise_sampler, p * 1.7 - vec2<f32>(t * 0.03, -t * 0.04)).r;
    let h = 0.5 * (n1 + n2);
    let depth = clamp(in.uv.y * 0.7 + h * 0.5, 0.0, 1.0);
    var c = mix(water2d::params.shallow.rgb, water2d::params.deep.rgb, depth);
    @if(FOAM) {
        let f = smoothstep(0.6, 0.68, h);
        c = mix(c, vec3<f32>(0.92, 0.96, 1.0), f * 0.75);
    }
    s.color = c;
    return s;
}
