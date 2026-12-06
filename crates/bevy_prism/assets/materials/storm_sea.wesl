// User module of the `StormSea` material (storm_coast example): the lake's `water.wesl` grown up.
// - vertex(): five swells with peaky crests (steep crests, broad troughs, an analytic normal), their
//   direction the `Wind` global's and their height scaled by its strength;
// - surface(): foam on the crests (where the swell is high and steep) and, from the prepass depth
//   (`bevy_prism::scene`), where the water is shallow (the foot of the cliffs, around the rocks);
//   a fake sky reflection by Fresnel (there is no environment map), a teal glow in the thin crests,
//   fine ripples in the normal, and a dark deep water. Opaque: no screen-space transmission.
//
// Camera requirements: `DepthPrepass` and `Msaa::Off` (depth fade); on the material `prepass = false`
// (the depth read must be the bottom's, not the water's own).
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex, NORMAL_SPACE_WORLD};
import bevy_prism::scene::{scene_depth_linear, fragment_depth_linear};
import bevy_prism::globals::wind::wind;
import bevy_prism::noise::{simplex2, fbm2};
import prism_generated::storm_sea;

struct Varyings {
    // The swell's height over its maximum: about -1 in the troughs, +1 on the highest crests.
    height01: f32,
    // The slope of the swell.
    steep: f32,
}

// A swell: direction (rotated from the wind's by `turn`), wavelength, amplitude. Returns
// (height, d/dx, d/dz). `s = 0.5 + 0.5 sin(phase)` squared makes the crests narrow and the troughs broad.
fn swell(p: vec2<f32>, t: f32, wdir: vec2<f32>, turn: f32, len: f32, amp: f32, cut: f32) -> vec3<f32> {
    if len < cut {
        return vec3<f32>(0.0);
    }
    let cs = cos(turn);
    let sn = sin(turn);
    let dir = vec2<f32>(cs * wdir.x - sn * wdir.y, sn * wdir.x + cs * wdir.y);
    let k = 6.2831853 / len;
    // Deep-water dispersion: the phase speed grows with the wavelength.
    let phase = k * dot(dir, p) - sqrt(9.81 * k) * t;
    let s = 0.5 + 0.5 * sin(phase);
    let height = amp * (2.0 * s * s - 0.75);
    let slope = amp * 2.0 * s * cos(phase) * k;
    return vec3<f32>(height, slope * dir.x, slope * dir.y);
}

fn waves(p: vec2<f32>, t: f32) -> vec3<f32> {
    let cut = storm_sea::params.waves.y;
    let d = wind.dir;
    return swell(p, t, d, 0.0, 31.0, 1.15, cut)
        + swell(p, t, d, 0.28, 19.0, 0.7, cut)
        + swell(p, t, d, -0.4, 11.0, 0.4, cut)
        + swell(p, t, d, 0.7, 6.5, 0.22, cut)
        + swell(p, t, d, -0.95, 3.8, 0.1, cut);
}

fn vertex(in: VertexInput, v: ptr<function, Varyings>) -> VertexOut {
    var out = default_vertex(in);
    // Stronger wind, bigger sea.
    // Sets of bigger and smaller waves roll through in patches, so the rows are not regular.
    let sets = 0.65 + 0.7 * (simplex2(out.world_position.xz * 0.022 + vec2<f32>(0.0, in.time * 0.05)) * 0.5 + 0.5);
    let scale = storm_sea::params.waves.x * (0.5 + 0.8 * wind.strength) * sets;
    let w = waves(out.world_position.xz, in.time) * scale;
    out.world_position.y += w.x;
    out.world_normal = normalize(vec3<f32>(-w.y, 1.0, -w.z));
    (*v).height01 = w.x / max(scale * 1.9, 1e-3);
    (*v).steep = length(w.yz);
    return out;
}

fn surface(in: SurfaceInput, v: Varyings) -> Surface {
    var s = default_surface();
    let P = storm_sea::params;
    let t = in.time;
    let p = in.world_position.xz;
    let depth = max(scene_depth_linear(in.frag_coord) - fragment_depth_linear(in.frag_coord), 0.0);
    let view = normalize(in.view_dir);

    // Ripples: the gradient of two noises running downwind, stronger in a stronger wind.
    let adv = wind.dir * t * 1.6;
    let e = 0.06;
    let q = p * 0.9 - adv;
    let r0 = fbm2(q, 3, 2.0, 0.5) + 0.5 * simplex2(p * 3.4 - adv * 1.7);
    let rx = fbm2(q + vec2<f32>(e, 0.0), 3, 2.0, 0.5) + 0.5 * simplex2((p + vec2<f32>(e, 0.0)) * 3.4 - adv * 1.7);
    let rz = fbm2(q + vec2<f32>(0.0, e), 3, 2.0, 0.5) + 0.5 * simplex2((p + vec2<f32>(0.0, e)) * 3.4 - adv * 1.7);
    let slope = vec2<f32>(rx - r0, rz - r0) / e * (0.05 + 0.04 * wind.strength) * P.waves.z;
    let n = normalize(in.world_normal + vec3<f32>(-slope.x, 0.0, -slope.y));

    // Foam: crests (high and steep, torn by noise) and the shallows.
    let torn = simplex2(p * 2.6 + vec2<f32>(t * 0.5, -t * 0.3)) * 0.5 + 0.5;
    let crest = smoothstep(0.42, 0.95, v.height01 + 0.25 * v.steep + 0.22 * (torn - 0.5)) * (0.35 + 0.65 * smoothstep(0.2, 0.8, wind.strength));
    let fine = smoothstep(0.25, 0.85, 0.6 * simplex2(p * 1.7 + vec2<f32>(0.0, t * 0.6)) + 0.4 * simplex2(p * 4.1 - vec2<f32>(t * 0.4, 0.0)) + 0.5);
    let shore = (1.0 - smoothstep(0.0, 1.3 + 0.9 * torn, depth)) * (0.45 + 0.55 * fine);
    let foam = saturate(max(crest * (0.45 + 0.55 * fine), shore * P.waves.w));

    // Color: dark deep water, teal where a crest is thin and the light shines through it.
    let facing = saturate(dot(n, view));
    let thin = smoothstep(0.1, 0.9, v.height01) * (1.0 - facing * 0.6);
    var c = mix(P.deep.rgb, P.shallow.rgb, thin * 0.8);
    // Fake reflection of the sky (Fresnel on the reflected direction).
    let refl = reflect(-view, n);
    let sky = mix(P.horizon.rgb, P.zenith.rgb, pow(saturate(refl.y), 0.5));
    let fresnel = 0.02 + 0.98 * pow(1.0 - facing, 5.0);

    s.base_color = mix(c, P.foam.rgb, foam);
    s.roughness = mix(0.1, 0.65, foam);
    s.metallic = 0.0;
    s.reflectance = 0.5;
    s.emissive = sky * (0.12 + 1.6 * fresnel) * (1.0 - foam) + P.shallow.rgb * thin * 0.35 * (1.0 - foam);
    s.occlusion = 1.0;
    s.normal = normalize(mix(n, in.world_normal, foam * 0.8));
    s.normal_space = NORMAL_SPACE_WORLD;
    return s;
}
