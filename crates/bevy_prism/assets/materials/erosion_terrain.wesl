// The `Terrain` material of the `erosion` example. It reads the erosion's published textures (storage
// textures written by compute in the same frame): state = (bed height, water depth, sediment,
// rock hardness) and the moisture the soil remembers.
// - vertex():  the plate becomes the terrain (never below the sea level);
// - surface(): the normal comes from the height's gradient, and the color blends rock, soil, grass,
//              snow and wet sediment by slope, height and moisture; water is glossy and blue.
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex, NORMAL_SPACE_WORLD};
import bevy_prism::noise::{fbm2, simplex2};
import prism_generated::terrain;

fn load(p: vec2<i32>) -> vec4<f32> {
    let s = i32(terrain::params.size);
    return textureLoad(terrain::state, vec2<u32>(clamp(p, vec2<i32>(0), vec2<i32>(s - 1))));
}

fn load_moisture(p: vec2<i32>) -> f32 {
    let s = i32(terrain::params.size);
    return textureLoad(terrain::moist, vec2<u32>(clamp(p, vec2<i32>(0), vec2<i32>(s - 1)))).r;
}

// Bilinear state at a point of the plate (uv in 0..1).
fn state_at(uv: vec2<f32>) -> vec4<f32> {
    let t = uv * terrain::params.size - 0.5;
    let i = vec2<i32>(floor(t));
    let f = fract(t);
    return mix(mix(load(i), load(i + vec2<i32>(1, 0)), f.x),
               mix(load(i + vec2<i32>(0, 1)), load(i + vec2<i32>(1, 1)), f.x), f.y);
}

fn moisture_at(uv: vec2<f32>) -> f32 {
    let t = uv * terrain::params.size - 0.5;
    let i = vec2<i32>(floor(t));
    let f = fract(t);
    return mix(mix(load_moisture(i), load_moisture(i + vec2<i32>(1, 0)), f.x),
               mix(load_moisture(i + vec2<i32>(0, 1)), load_moisture(i + vec2<i32>(1, 1)), f.x), f.y);
}

fn plate_uv(world: vec3<f32>) -> vec2<f32> {
    return world.xz / terrain::params.plane + 0.5;
}

fn vertex(in: VertexInput) -> VertexOut {
    var out = default_vertex(in);
    let h = max(state_at(plate_uv(out.world_position)).x, terrain::params.sea);
    out.world_position.y += h * terrain::params.hscale;
    return out;
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let p = in.world_position;
    let uv = plate_uv(p);
    let st = state_at(uv);
    let b = st.x;
    let e = 1.0 / terrain::params.size;
    let gx = 0.5 * (state_at(uv + vec2<f32>(e, 0.0)).x - state_at(uv - vec2<f32>(e, 0.0)).x);
    let gz = 0.5 * (state_at(uv + vec2<f32>(0.0, e)).x - state_at(uv - vec2<f32>(0.0, e)).x);
    let slope = length(vec2<f32>(gx, gz));
    // Vertical exaggeration: world height per grid unit over world size per texel.
    let exag = terrain::params.hscale * terrain::params.size / terrain::params.plane;
    var n = normalize(vec3<f32>(-gx * exag, 1.0, -gz * exag));

    let moist = moisture_at(uv);
    let hn = b / terrain::params.top;                      // 0 at the sea, ~1 at the highest peaks
    let detail = fbm2(p.xz * 2.3, 3, 2.0, 0.5);
    let grain = simplex2(p.xz * 11.0);

    // Layers by slope, height and moisture.
    let steep = smoothstep(0.30, 0.72, slope + 0.04 * detail);
    let rock_w = steep;
    let snow_w = smoothstep(0.78, 0.92, hn + 0.05 * detail) * (1.0 - 0.75 * steep);
    let beach_w = (1.0 - smoothstep(terrain::params.sea, terrain::params.sea + 3.0, b)) * (1.0 - steep);
    let grass_w = (1.0 - steep) * (1.0 - smoothstep(0.26, 0.52, hn + 0.06 * detail))
        * smoothstep(0.05, 0.45, moist + 0.22 + 0.1 * detail);
    let wet = smoothstep(0.08, 0.5, moist);

    // Rock follows the strata: the harder bands are paler and cooler.
    let strata = st.w;
    let rock = mix(vec3<f32>(0.34, 0.23, 0.18), vec3<f32>(0.40, 0.40, 0.47), strata) * (0.78 + 0.2 * grain);
    let soil = mix(vec3<f32>(0.26, 0.18, 0.12), vec3<f32>(0.38, 0.28, 0.18), 0.5 + 0.5 * detail);
    let grass = mix(vec3<f32>(0.06, 0.17, 0.06), vec3<f32>(0.04, 0.26, 0.11), 0.5 + 0.5 * detail);
    let sand = vec3<f32>(0.70, 0.60, 0.42);
    let snow = vec3<f32>(0.86, 0.91, 1.0);
    var col = soil;
    col = mix(col, grass, grass_w);
    col = mix(col, rock, rock_w);
    col = mix(col, sand, beach_w);
    col = mix(col, snow, snow_w);
    // Wet sediment: darker and warmer where water has been, most of all in the gentle low channels.
    let sediment = wet * (1.0 - steep) * (1.0 - snow_w);
    col = mix(col, vec3<f32>(0.10, 0.075, 0.055), 0.65 * sediment) * (1.0 - 0.25 * wet * steep);

    var rough = mix(0.88, 0.55, wet);
    rough = mix(rough, 0.97, snow_w * 0.5);

    // Water: the sea, the lakes and the rivers (depth above a few thousandths).
    let sea_w = 1.0 - smoothstep(terrain::params.sea - 0.5, terrain::params.sea + 0.1, b);
    let river_w = smoothstep(0.06, 0.16, st.y);
    let water_w = max(sea_w, river_w);
    let edge = smoothstep(0.30, 0.48, length(uv - 0.5));   // toward the plate's border the sea is the deep one
    let depth_k = saturate(max(max(st.y * 6.0, (terrain::params.sea - b) * 0.12), edge));
    let shallow = vec3<f32>(0.10, 0.45, 0.55);
    let deep = vec3<f32>(0.015, 0.09, 0.22);
    let wcol = mix(shallow, deep, depth_k);
    let ripple = vec3<f32>(simplex2(p.xz * 3.0 + vec2<f32>(in.time * 0.4, 0.0)) * 0.05, 0.0,
                           simplex2(p.xz * 3.0 - vec2<f32>(0.0, in.time * 0.3)) * 0.05);
    let wn = normalize(vec3<f32>(0.0, 1.0, 0.0) + ripple);
    n = normalize(mix(n, wn, water_w));
    col = mix(col, wcol, water_w);
    rough = mix(rough, 0.05, water_w);

    s.base_color = col;
    s.metallic = 0.0;
    s.roughness = rough;
    s.reflectance = mix(0.3, 0.55, water_w);
    s.normal = n;
    s.normal_space = NORMAL_SPACE_WORLD;
    // A little cavity darkening in the steep, rough places.
    s.occlusion = 1.0 - 0.25 * steep * (0.5 - 0.5 * detail);
    return s;
}
