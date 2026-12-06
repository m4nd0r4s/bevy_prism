// User module of the `CoastTerrain` material (storm_coast example): the cliffs and the plateau.
// Grass-dark ground on the flat, layered rock on the steep, wet and dark near the water, with a
// bumped normal from 3D noise. Everything is computed from the world position and the mesh normal,
// so the terrain mesh needs no texture and no vertex color.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface, NORMAL_SPACE_WORLD};
import bevy_prism::noise::{fbm2, simplex2, simplex3};
import prism_generated::coast_terrain;

fn bump(p: vec3<f32>, freq: f32) -> vec3<f32> {
    let e = 0.07;
    let f = p * freq;
    let n0 = simplex3(f);
    return vec3<f32>(
        simplex3(f + vec3<f32>(e, 0.0, 0.0)) - n0,
        simplex3(f + vec3<f32>(0.0, e, 0.0)) - n0,
        simplex3(f + vec3<f32>(0.0, 0.0, e)) - n0,
    ) / e;
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let P = coast_terrain::params;
    let p = in.world_position;
    let n = normalize(in.world_normal);
    let steep = 1.0 - smoothstep(0.5, 0.82, n.y);

    let big = fbm2(p.xz * 0.08, 4, 2.0, 0.5) * 0.5 + 0.5;
    let fine = simplex2(p.xz * 2.4) * 0.5 + 0.5;

    // Rock: strata (horizontal layers bent by noise) of two tones, cracks in the dark.
    let layer = 0.5 + 0.5 * sin(p.y * 2.7 + simplex3(p * vec3<f32>(0.22, 0.6, 0.22)) * 2.4 + big * 2.0);
    let crack = smoothstep(0.35, 0.0, abs(simplex3(p * vec3<f32>(0.9, 0.35, 0.9))));
    var rock = mix(P.rock.rgb * 0.55, P.rock.rgb * 1.3, layer) * (0.75 + 0.4 * fine) * (1.0 - 0.5 * crack);
    // Lichen and moss on the gentler rock.
    rock = mix(rock, P.grass.rgb * 1.6, smoothstep(0.55, 0.8, n.y) * smoothstep(0.55, 0.8, big) * 0.6);

    // The ground under the grass: dark peaty earth, darker in the hollows.
    let ground = P.grass.rgb * (0.55 + 0.7 * big) * (0.85 + 0.3 * fine);

    var c = mix(ground, rock, steep);
    // Wet near the sea (the spray and the rain), a darker and glossier rock.
    let wet = 1.0 - smoothstep(0.0, 6.5, p.y);
    c *= mix(1.0, 0.42, wet * (0.4 + 0.6 * steep));

    s.base_color = c;
    s.roughness = mix(mix(0.78, 0.52, P.wet), 0.28, wet);
    s.reflectance = 0.45;
    s.occlusion = mix(1.0, 0.45, crack * steep);
    let b = bump(p, 1.9) * 0.5 + bump(p, 6.5) * 0.07;
    s.normal = normalize(n + b * (0.12 + 0.5 * steep));
    s.normal_space = NORMAL_SPACE_WORLD;
    return s;
}
