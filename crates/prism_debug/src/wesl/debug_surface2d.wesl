// bevy_prism::debug_surface2d — the part of debugging that knows the `surface2d@1` contract and
// sprites: the pixel inspector record, visualization modes and per-fragment NaN/Inf for 2D
// materials (docs/phase-5-design.md, v0.5.1 session 3, prism-0cz.42). Used only by Prism's 2D
// fragment templates (users import `bevy_prism::debug`). Registered by `prism_material` (feature
// `2d`) together with `bevy_prism::surface2d`.
//
// The record is the 3D one (`debug_surface::record_pixel`): the same offsets, so the CPU decodes
// both with the same code. A 2D fragment fills the fields it has (`Surface2d` → base_color, alpha,
// emissive, custom; the sprite's color → base_color, alpha); the lighting ones stay zero.

import bevy_prism::surface2d::{Surface2dInput, Surface2d};
import bevy_prism::debug;
import bevy_prism::debug_surface::{id_color, heat};

// Record `pass` words (`prism_debug::RecordPass`).
const PASS_MESH2D: u32 = 2u;
const PASS_SPRITE: u32 = 3u;

// Does any Surface2d field have NaN/Inf?
fn surface2d_is_bad(s: Surface2d) -> bool {
    return debug::is_bad_vec3(s.color) || debug::is_bad_f32(s.alpha)
        || debug::is_bad_vec3(s.emissive) || debug::is_bad_vec4(s.custom);
}

// Color of mode `mode` for a 2D fragment (`lit` = the final color before the mode replaces it).
// The modes that do not exist in 2D (roughness, metallic, occlusion) draw the lit color; `Normal`
// is the flat +Z normal.
fn view_color2d(mode: u32, lit: vec4<f32>, color: vec3<f32>, alpha: f32, emissive: vec3<f32>, material: u32, variant: u32, bad: bool, complexity_kb: u32) -> vec4<f32> {
    switch mode {
        case 1u: { return vec4<f32>(color, 1.0); }
        case 2u: { return vec4<f32>(0.5, 0.5, 1.0, 1.0); }
        case 6u: { return vec4<f32>(emissive, 1.0); }
        case 7u: { return vec4<f32>(vec3<f32>(alpha), 1.0); }
        case 8u: { return vec4<f32>(id_color(material), 1.0); }
        case 9u: { return vec4<f32>(id_color(variant), 1.0); }
        // Additive (specialize changes the blend and depth state): 0.1 per fragment.
        case 10u: { return vec4<f32>(0.1, 0.1, 0.1, 1.0); }
        case 11u: {
            if bad {
                return vec4<f32>(1.0, 0.0, 1.0, 1.0);
            }
            return vec4<f32>(vec3<f32>(0.18), 1.0);
        }
        // log2(KB / 2) / 3: 2 KB → blue, 16 KB → red. The 3D scale (32..256 KB) would paint every
        // 2D material blue: a composed 2D fragment is 5-13 KB.
        case 12u: {
            if complexity_kb == 0u {
                return vec4<f32>(vec3<f32>(0.08), 1.0);
            }
            return vec4<f32>(heat(log2(f32(complexity_kb) / 2.0) / 3.0), 1.0);
        }
        default: { return lit; }
    }
}

// Writes the fragment's inputs, the 2D "surface" and the colors into the selected fragment's
// record. `pass_id` is PASS_MESH2D / PASS_SPRITE.
fn record_fragment2d(
    world_position: vec2<f32>,
    uv: vec2<f32>,
    vertex_color: vec4<f32>,
    screen_uv: vec2<f32>,
    frag_coord: vec4<f32>,
    instance_index: u32,
    tag: u32,
    time: f32,
    color: vec3<f32>,
    alpha: f32,
    emissive: vec3<f32>,
    custom: vec4<f32>,
    lit: vec4<f32>,
    out: vec4<f32>,
) {
    @if(PRISM_DEBUG) {
        if !debug::is_selected() {
            return;
        }
        let b = debug::record_base();
        // Front-facing (bit 0) and `lit` valid (bit 1).
        debug::put_u32(b + 3u, 3u);
        // SurfaceInput (12..43)
        debug::put_vec3(b + 12u, vec3<f32>(world_position, 0.0));
        debug::put_vec3(b + 15u, vec3<f32>(0.0, 0.0, 1.0));
        debug::put_vec2(b + 22u, uv);
        debug::put_vec4(b + 26u, vertex_color);
        debug::put_vec2(b + 33u, screen_uv);
        debug::put_vec4(b + 35u, frag_coord);
        debug::put_u32(b + 39u, 1u);
        debug::put_u32(b + 40u, instance_index);
        debug::put_u32(b + 41u, tag);
        debug::put_f32(b + 42u, time);
        // Surface (44..71): only what 2D has.
        debug::put_vec3(b + 44u, color);
        debug::put_f32(b + 47u, alpha);
        debug::put_vec3(b + 55u, emissive);
        debug::put_vec4(b + 68u, custom);
        // Colors (81..88)
        debug::put_vec4(b + 81u, lit);
        debug::put_vec4(b + 85u, out);
        // Complete (a fragment discarded before this point stays at 1).
        debug::put_u32(b, 2u);
    }
}

// `record_fragment2d` for a `SurfaceMaterial2d`.
fn record_mesh2d(sin: Surface2dInput, s: Surface2d, lit: vec4<f32>, out: vec4<f32>) {
    record_fragment2d(sin.world_position, sin.uv, sin.color, sin.screen_uv, sin.frag_coord, sin.instance_index, sin.tag, sin.time, s.color, s.alpha, s.emissive, s.custom, lit, out);
}
