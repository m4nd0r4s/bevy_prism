// User module for the `Rock` material (rock example): contract bevy_prism::surface@1.
// - #[variant] triplanar → TRIPLANAR: world-space projection (rocks) or the mesh UV (ground).
// - #[variant] mossy → MOSSY: moss on top and in the cracks (the cavity comes in the vertex color).
// - #[instance] wetness: per entity, read with rock::instance_at(in.tag).
import bevy_prism::surface::{SurfaceInput, Surface, default_surface, NORMAL_SPACE_WORLD};
import bevy_prism::uv::{triplanar_sample, triplanar_normal};
import bevy_prism::noise::fbm3;
import prism_generated::rock;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let n_geo = in.world_normal;
    let cavity = in.color.r;   // 1 without vertex color (ground)
    var base: vec3<f32>;
    var n: vec3<f32>;

@if(TRIPLANAR) {
    let p = in.world_position * rock::params.scale;
    base = triplanar_sample(rock::albedo, rock::albedo_sampler, p, n_geo, 4.0).rgb;
    n = n_geo;
    @if(HAS_NORMAL) {
        n = triplanar_normal(rock::normal, rock::normal_sampler, p, n_geo, 4.0);
    }
}
@if(!TRIPLANAR) {
    let uv = in.uv * rock::params.scale;
    base = textureSample(rock::albedo, rock::albedo_sampler, uv).rgb;
    n = n_geo;
    @if(HAS_NORMAL) {
        // Nearly flat ground (+Y): tangent = +X, bitangent = +Z.
        let t = textureSample(rock::normal, rock::normal_sampler, uv).xyz * 2.0 - 1.0;
        n = normalize(n_geo * t.z + vec3<f32>(1.0, 0.0, 0.0) * t.x + vec3<f32>(0.0, 0.0, 1.0) * t.y);
    }
}
    base *= rock::params.tint.rgb;
    var roughness = 0.82;
    var moss = 0.0;

@if(MOSSY) {
    // Grows upward (by the detailed normal) and in the cracks, with noise-broken edges.
    let breakup = fbm3(in.world_position * 1.9, 4, 2.0, 0.5);
    let up = dot(n, vec3<f32>(0.0, 1.0, 0.0));
    let grow = up * 0.85 + breakup * 0.55 + (1.0 - cavity) * 0.45 - 0.2;
    moss = smoothstep(0.35, 0.7, grow) * rock::params.moss_amount;
    @if(TRIPLANAR) {
        let pm = in.world_position * rock::params.scale * 2.3;
        let mc = triplanar_sample(rock::moss_tex, rock::moss_tex_sampler, pm, n_geo, 2.0).rgb;
        base = mix(base, mc * rock::params.moss_tint.rgb, moss);
    }
    @if(!TRIPLANAR) {
        let mc = textureSample(rock::moss_tex, rock::moss_tex_sampler, in.uv * rock::params.scale * 2.3).rgb;
        base = mix(base, mc * rock::params.moss_tint.rgb, moss);
    }
    roughness = mix(roughness, 0.95, moss);
    // Moss is soft: flatten the normal map.
    n = normalize(mix(n, n_geo, moss * 0.7));
}

    // Per-instance wetness: darkens (more on stone than on moss) and smooths.
    let wet = clamp(rock::instance_at(in.tag).wetness, 0.0, 1.0);
    base *= mix(1.0, mix(0.4, 0.75, moss), wet);
    roughness = mix(roughness, mix(0.1, 0.45, moss), wet);

    s.base_color = base;
    s.roughness = roughness;
    s.reflectance = mix(0.5, 0.6, wet);
    s.occlusion = mix(0.35, 1.0, cavity);
    s.normal = n;
    s.normal_space = NORMAL_SPACE_WORLD;
    return s;
}
