// Preview of 8 nodes of materials/texture_chain.pgraph: the editor's thumbnails, not the material.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::color::blend_overlay;
import bevy_prism::math::posterize;
import bevy_prism::uv::{normal_strength, tiling_offset};
import prism_generated::texture_chain;

// The center of tile `tag`: tiles are one unit apart, the first at the top left.
fn pv_center(tag: u32) -> vec3<f32> {
    return vec3<f32>(f32(tag % 8u) + 0.5, 7.5 - f32(tag / 8u), 0.0);
}

// The mip a 64 px tile reads of a texture (a switch is not uniform: no implicit derivatives).
fn pv_lod(t: texture_2d<f32>) -> f32 {
    let d = vec2<f32>(textureDimensions(t));
    return max(log2(max(d.x, d.y) / 64.0), 0.0);
}

fn pv_id_color(v: f32) -> vec3<f32> {
    if v == 0.0 {
        return vec3<f32>(0.1);
    }
    let h = fract(sin(v * 12.9898 + 4.1414) * 43758.5453);
    return 0.5 + 0.5 * cos(6.2831853 * (vec3<f32>(0.0, 0.33, 0.67) + h));
}

// Mode 0 draws `rgb`, 1 puts it over a checkerboard by `a`, 2 draws the integer in `rgb.x`.
fn pv_show(rgb: vec3<f32>, a: f32, mode: u32, px: vec2<f32>) -> vec3<f32> {
    if any(rgb != rgb) || a != a {
        return vec3<f32>(1.0, 0.0, 1.0);
    }
    if mode == 2u {
        return pv_id_color(rgb.x);
    }
    var c = clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0));
    if mode == 1u {
        let cell = vec2<i32>(floor(px / 8.0));
        let g = select(0.3, 0.6, (cell.x + cell.y) % 2 == 0);
        c = mix(vec3<f32>(g), c, clamp(a, 0.0, 1.0));
    }
    var out_of_range = any(rgb != c);
    if mode == 1u {
        out_of_range = out_of_range || a < 0.0 || a > 1.0;
    }
    if out_of_range && ((i32(px.x) + i32(px.y)) / 4) % 2 == 0 {
        c = mix(c, vec3<f32>(1.0, 0.55, 0.1), 0.65);
    }
    return c;
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    var pv_rgb = vec3<f32>(0.0);
    var pv_a = 1.0;
    var pv_mode = 0u;
    switch in.tag {
        case 0u: {
            // `uv`
            pv_rgb = vec3<f32>(in.uv, 0.0);
            pv_mode = 0u;
        }
        case 1u: {
            // `tiling`
            pv_rgb = vec3<f32>(tiling_offset(in.uv, vec2<f32>(0.8, 0.8), vec2<f32>(0.1, 0.1)), 0.0);
            pv_mode = 0u;
        }
        case 2u: {
            // `sample`
            let tiling_offset_2 = tiling_offset(in.uv, vec2<f32>(0.8, 0.8), vec2<f32>(0.1, 0.1));
            let sample = textureSampleLevel(texture_chain::albedo, texture_chain::albedo_sampler, tiling_offset_2, pv_lod(texture_chain::albedo));
            pv_rgb = sample.xyz;
            pv_a = sample.w;
            pv_mode = 1u;
        }
        case 3u: {
            // `blend`
            let tiling_offset_2 = tiling_offset(in.uv, vec2<f32>(0.8, 0.8), vec2<f32>(0.1, 0.1));
            let sample = textureSampleLevel(texture_chain::albedo, texture_chain::albedo_sampler, tiling_offset_2, pv_lod(texture_chain::albedo));
            pv_rgb = blend_overlay(sample.rgb, vec3<f32>(0.85, 0.5, 0.25));
            pv_mode = 0u;
        }
        case 4u: {
            // `lum`
            let tiling_offset_2 = tiling_offset(in.uv, vec2<f32>(0.8, 0.8), vec2<f32>(0.1, 0.1));
            let sample = textureSampleLevel(texture_chain::albedo, texture_chain::albedo_sampler, tiling_offset_2, pv_lod(texture_chain::albedo));
            let blend_overlay_2 = blend_overlay(sample.rgb, vec3<f32>(0.85, 0.5, 0.25));
            pv_rgb = vec3<f32>(dot(blend_overlay_2, vec3<f32>(0.299, 0.587, 0.114)));
            pv_mode = 0u;
        }
        case 5u: {
            // `post`
            let tiling_offset_2 = tiling_offset(in.uv, vec2<f32>(0.8, 0.8), vec2<f32>(0.1, 0.1));
            let sample = textureSampleLevel(texture_chain::albedo, texture_chain::albedo_sampler, tiling_offset_2, pv_lod(texture_chain::albedo));
            let blend_overlay_2 = blend_overlay(sample.rgb, vec3<f32>(0.85, 0.5, 0.25));
            pv_rgb = vec3<f32>(posterize(dot(blend_overlay_2, vec3<f32>(0.299, 0.587, 0.114)), texture_chain::params.steps));
            pv_mode = 0u;
        }
        case 6u: {
            // `ncomb`
            let tiling_offset_2 = tiling_offset(in.uv, vec2<f32>(0.8, 0.8), vec2<f32>(0.1, 0.1));
            let sample = textureSampleLevel(texture_chain::albedo, texture_chain::albedo_sampler, tiling_offset_2, pv_lod(texture_chain::albedo));
            let blend_overlay_2 = blend_overlay(sample.rgb, vec3<f32>(0.85, 0.5, 0.25));
            let dot_2 = dot(blend_overlay_2, vec3<f32>(0.299, 0.587, 0.114));
            let posterize_2 = posterize(dot_2, texture_chain::params.steps);
            pv_rgb = vec3<f32>(dot_2, posterize_2, 1.0);
            pv_mode = 0u;
        }
        case 7u: {
            // `normal`
            let tiling_offset_2 = tiling_offset(in.uv, vec2<f32>(0.8, 0.8), vec2<f32>(0.1, 0.1));
            let sample = textureSampleLevel(texture_chain::albedo, texture_chain::albedo_sampler, tiling_offset_2, pv_lod(texture_chain::albedo));
            let blend_overlay_2 = blend_overlay(sample.rgb, vec3<f32>(0.85, 0.5, 0.25));
            let dot_2 = dot(blend_overlay_2, vec3<f32>(0.299, 0.587, 0.114));
            let posterize_2 = posterize(dot_2, texture_chain::params.steps);
            pv_rgb = normal_strength(vec3<f32>(dot_2, posterize_2, 1.0), 1.5);
            pv_mode = 0u;
        }
        default: {}
    }
    s.base_color = vec3<f32>(0.0);
    s.emissive = pv_show(pv_rgb, pv_a, pv_mode, in.frag_coord.xy);
    if in.world_position.z < -0.4 {
        s.emissive = vec3<f32>(0.085, 0.09, 0.105);
    }
    return s;
}
