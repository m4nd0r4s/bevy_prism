// User module of the `SkyDome` material (examples/support/look.rs): a procedural sky on an inverted
// sphere that follows the camera. Unlit and not fogged (its color IS the horizon the fog fades to).
//
// - a gradient: horizon -> zenith, and a darker ground color under the horizon;
// - a glow around the sun or the moon (a wide halo, a tighter one and a small disc);
// - clouds: fractal noise on a plane projected onto the sky, warped, drifting with the wind, lit
//   from the glow's side and darkened by their thickness; coverage and darkness are parameters;
// - stars: sparse hashed points that twinkle, hidden behind clouds and near the horizon;
// - a flash (lightning): the clouds light up from within, cold white, strongest where they are thick.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::noise::{fbm2, perlin2};
import bevy_prism::random::hash21;
import prism_generated::sky_dome;

fn cloud_density(d: vec3<f32>, t: f32) -> f32 {
    let p = sky_dome::params;
    // Project onto a plane above the viewer; compress toward the horizon.
    let h = max(d.y, 0.0) + 0.09;
    var c = d.xz / h * p.clouds.z + p.wind.xy * t * p.clouds.w;
    // Domain warp: the shapes curl and shear instead of drifting as a rigid sheet.
    let warp = vec2<f32>(fbm2(c * 0.55 + vec2<f32>(3.1, 1.7), 3, 2.0, 0.5), fbm2(c * 0.55 + vec2<f32>(8.2, 5.3), 3, 2.0, 0.5));
    c += warp * 0.9;
    let n = fbm2(c, 6, 2.05, 0.52) * 0.5 + 0.5;
    let cover = p.clouds.x;
    return smoothstep(1.0 - cover - 0.05, 1.0 - cover + 0.42, n);
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let p = sky_dome::params;
    let d = normalize(-in.view_dir);
    let t = in.time;
    let h = d.y;

    // Gradient.
    var col = mix(p.horizon.rgb, p.zenith.rgb, pow(saturate(h), 0.2));
    col = mix(col, p.ground.rgb, smoothstep(0.0, -0.12, h));

    // The sun (or moon): glow terms.
    let sd = max(dot(d, normalize(p.sun.xyz)), 0.0);
    let halo = pow(sd, 3.0) * 0.30 + pow(sd, 18.0) * 0.55 + pow(sd, 600.0) * p.sun.w;
    col += p.glow.rgb * halo;

    // Stars: round points, one per cell of a 3D grid over the directions, jittered inside the cell.
    let stars = p.extra.x;
    if stars > 0.0 && h > 0.02 {
        let q = d * 170.0;
        let cell = floor(q);
        let r = hash21(cell.xy + cell.z * vec2<f32>(57.0, 113.0));
        let r2 = hash21(cell.yz * 1.7 + cell.x * vec2<f32>(31.0, 71.0));
        let r3 = hash21(cell.zx * 2.3 + cell.y * vec2<f32>(17.0, 43.0));
        let center = cell + vec3<f32>(0.25 + 0.5 * r2, 0.25 + 0.5 * r3, 0.25 + 0.5 * hash21(vec2<f32>(r2, r3)));
        let dist = length(q - center);
        let tw = 0.7 + 0.3 * sin(t * (1.5 + 3.0 * r2) + r * 40.0);
        let star = step(0.985, r) * (0.3 + 0.7 * r3) * tw * exp(-dist * dist * 40.0);
        col += vec3<f32>(0.85, 0.9, 1.0) * star * 4.0 * stars * smoothstep(0.02, 0.25, h);
    }

    // Clouds.
    let dens = cloud_density(d, t) * smoothstep(-0.03, 0.14, h);
    // Lit from the glow's side (an edge is thin where the density is low), dark in the thick middle.
    let lit = pow(sd, 1.6);
    let cloud_dark = p.zenith.rgb * 1.5 + col * 0.18;
    var cloud_col = mix(cloud_dark * (1.0 - p.clouds.y * 0.7), cloud_dark + p.glow.rgb * 0.5, lit * (1.0 - dens * 0.55));
    // The horizon's own light rims the base of the layer.
    cloud_col += p.horizon.rgb * 0.45 * pow(1.0 - saturate(h * 2.8), 4.0);
    col = mix(col, cloud_col, dens * 0.96);

    // Lightning: the clouds light up from within.
    let flash = p.extra.y;
    col += vec3<f32>(0.62, 0.74, 1.0) * flash * (0.03 + 0.5 * dens * (0.5 + 0.5 * h));

    s.base_color = col;
    s.alpha = 1.0;
    s.emissive = vec3<f32>(0.0);
    return s;
}
