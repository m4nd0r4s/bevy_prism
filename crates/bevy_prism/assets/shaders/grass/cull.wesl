// grass example, PER VIEW (#[view], BeforePrepass; with RunInShadowViews also in the shadow
// cascades): frustum culling + thinning by distance to the camera, and each blade's wind gust
// (from the `Weather` global). Visible blades go to this view's slot list
// (`visible[slot * CAP ..]`) and are counted in `counts[slot]` (the instance_count of the
// per-view indirect draw, GpuInstances::per_view).
import prism_generated::cull_grass::{all, visible, counts, stats, cap, view, info};
import bevy_prism::globals::weather::weather;
import bevy_prism::noise::simplex2;
import bevy_prism::random::{xxhash32, u32_to_unit};
import grass::types::Blade;

const FAR: f32 = 70.0;
const THIN_FROM: f32 = 14.0;
// How far the grass casts shadows (the cascades' `maximum_distance` in Rust).
const SHADOW_FAR: f32 = 40.0;
const SHADOW_THIN_FROM: f32 = 6.0;

fn row(m: mat4x4<f32>, i: u32) -> vec4<f32> {
    return vec4<f32>(m[0][i], m[1][i], m[2][i], m[3][i]);
}

// Sphere (c, r) inside the frustum (reversed Z, no far plane). Directional cascade
// (kind 1, orthographic): only the 4 side planes; whatever is between the light and the near
// plane also casts shadows (Bevy clamps the depth).
fn in_frustum(c: vec3<f32>, r: f32, kind: u32) -> bool {
    let m = view.clip_from_world;
    let r0 = row(m, 0u);
    let r1 = row(m, 1u);
    let r3 = row(m, 3u);
    let planes = array<vec4<f32>, 5>(r3 + r0, r3 - r0, r3 + r1, r3 - r1, r3 - row(m, 2u));
    let n = select(5, 4, kind == 1u);
    for (var k = 0; k < n; k++) {
        let p = planes[k];
        if dot(p.xyz, c) + p.w < -r * length(p.xyz) {
            return false;
        }
    }
    return true;
}

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&all) || info.slot >= arrayLength(&counts) { return; }
    if i == 0u && info.kind == 0u {
        // Echo of the global for the CPU-side check.
        atomicStore(&stats[0], bitcast<u32>(weather.wind_strength));
    }
    var b = all[i];
    // Distance to the camera (in shadows, to the camera that owns the cascade): the same
    // thinning in both.
    let d = distance(b.position, info.camera_position.xyz);
    let shadow = info.kind != 0u;
    if d > select(FAR, SHADOW_FAR, shadow) { return; }
    // Far away, keep a fraction of the blades (stable: hash of the index) and widen the ones
    // that stay.
    var keep = 1.0 - 0.88 * smoothstep(THIN_FROM, FAR, d);
    // Shadow LOD: beyond a few meters, fewer blades cast shadows (the ones that stay are a
    // subset of the ones the camera draws: the same hash), and wider.
    if shadow {
        keep *= 1.0 - 0.8 * smoothstep(SHADOW_THIN_FROM, SHADOW_FAR, d);
    }
    if u32_to_unit(xxhash32(i)) > keep { return; }
    let reach = b.height * (1.0 + weather.wind_strength) + 0.1;
    if !in_frustum(b.position + vec3<f32>(0.0, b.height * 0.5, 0.0), reach, info.kind) { return; }
    let gust = simplex2(b.position.xz * 0.07 - weather.wind_dir * weather.time * 1.1) * 0.5 + 0.5;
    b.sway = weather.wind_strength * (0.2 + 0.8 * gust * gust);
    b.width = b.width * min(inverseSqrt(keep), select(2.5, 4.0, shadow));
    let k = atomicAdd(&counts[info.slot], 1u);
    if k >= cap {
        // List full: count the overflow (the check expects 0) and don't write.
        atomicAdd(&stats[1u + 2u * arrayLength(&counts)], 1u);
        return;
    }
    visible[info.slot * cap + k] = b;
}
