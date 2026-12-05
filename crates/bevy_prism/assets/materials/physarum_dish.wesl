// The `Dish` material of the `physarum` example: a dark glossy plate that reads the agents' trail
// texture (a storage texture written by compute kernels in the same frame) as a height field.
// - vertex():  the plate rises where the trail is, so the network has real relief;
// - surface(): the normal comes from the height's gradient (a moving light rakes across the
//              veins), the emissive is a spectral ramp of the trail's strength with the brand's
//              palette, and a thin ring marks the dish's wall.
import bevy_prism::surface::{SurfaceInput, Surface, VertexInput, VertexOut, default_surface, default_vertex, NORMAL_SPACE_WORLD};
import prism_generated::dish;

fn load(p: vec2<i32>) -> f32 {
    let s = i32(dish::params.size);
    return textureLoad(dish::trail, vec2<u32>(clamp(p, vec2<i32>(0), vec2<i32>(s - 1)))).r;
}

// A saturating response: a faint trail already shows, a food's peak does not blow it up.
fn response(v: f32) -> f32 {
    return v / (v + dish::params.knee);
}

// Bilinear height at a point of the plate (uv in 0..1).
fn height_at(uv: vec2<f32>) -> f32 {
    let t = uv * dish::params.size - 0.5;
    let i = vec2<i32>(floor(t));
    let f = fract(t);
    let a = response(load(i));
    let b = response(load(i + vec2<i32>(1, 0)));
    let c = response(load(i + vec2<i32>(0, 1)));
    let d = response(load(i + vec2<i32>(1, 1)));
    return mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
}

fn plate_uv(world: vec3<f32>) -> vec2<f32> {
    return world.xz / dish::params.plane + 0.5;
}

fn vertex(in: VertexInput) -> VertexOut {
    var out = default_vertex(in);
    let uv = plate_uv(out.world_position);
    out.world_position.y += dish::params.relief * height_at(uv);
    return out;
}

// Spectral ramp of the strength t (0..1): violet, cyan, green, amber, white-hot (linear sRGB of
// the site's palette).
fn ramp(t: f32) -> vec3<f32> {
    let violet = vec3<f32>(0.39, 0.26, 0.96) * 0.55;
    let cyan = vec3<f32>(0.04, 0.51, 0.93);
    let green = vec3<f32>(0.034, 0.64, 0.32);
    let amber = vec3<f32>(0.97, 0.52, 0.018);
    let hot = vec3<f32>(1.0, 0.86, 0.62);
    var c = mix(violet, cyan, smoothstep(0.0, 0.3, t));
    c = mix(c, green, smoothstep(0.3, 0.55, t));
    c = mix(c, amber, smoothstep(0.55, 0.8, t));
    c = mix(c, hot, smoothstep(0.8, 1.0, t));
    return c;
}

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let uv = plate_uv(in.world_position);
    let p = uv - 0.5;
    let rr = length(p);

    // Height and its gradient (central differences over ~2 texels).
    let h = height_at(uv);
    let e = 2.0 / dish::params.size;
    let gx = height_at(uv + vec2<f32>(e, 0.0)) - height_at(uv - vec2<f32>(e, 0.0));
    let gz = height_at(uv + vec2<f32>(0.0, e)) - height_at(uv - vec2<f32>(0.0, e));
    let slope = dish::params.relief / (2.0 * e * dish::params.plane);
    let n = normalize(vec3<f32>(-gx * slope, 1.0, -gz * slope));

    // Inside the dish, with a soft edge.
    let inside = 1.0 - smoothstep(dish::params.dish - 0.004, dish::params.dish, rr);

    // The glow: a gamma on the strength so thin veins stay readable next to the hot nodes. The
    // hue drifts slowly with the angle around the dish.
    let t = pow(h, 1.1);
    let swirl = 0.12 * sin(atan2(p.y, p.x) * 3.0 + in.time * 0.25) + 0.25 * rr;
    var col = ramp(clamp(t * 1.15 + swirl * t, 0.0, 1.0));
    let glow = dish::params.glow * pow(t, 1.35);

    // The wall: a thin cyan ring at the dish's edge.
    let ring = smoothstep(0.0035, 0.0, abs(rr - dish::params.dish - 0.003));
    let wall = vec3<f32>(0.04, 0.51, 0.93) * ring * 0.35;

    // Beyond the wall the plate fades into the background.
    s.base_color = (vec3<f32>(0.012, 0.016, 0.034) + col * 0.06 * t) * mix(0.12, 1.0, inside);
    s.metallic = 0.15 * inside;
    s.roughness = mix(0.8, mix(0.55, 0.22, saturate(h * 1.6)), inside);
    s.reflectance = 0.5 * inside;
    s.normal = n;
    s.normal_space = NORMAL_SPACE_WORLD;
    s.occlusion = 1.0;
    s.emissive = (col * glow + wall) * inside + wall * (1.0 - inside);
    return s;
}
