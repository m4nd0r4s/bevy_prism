// User module of the `Beam` material (storm_coast example): one arm of the lighthouse's beam, a long
// cone drawn unlit and additive. It looks like light in the rain and the mist, not like a solid:
// the cone is bright where it is seen through its middle and fades at its silhouette (the view
// angle against the cone's normal), thins out along its length, and streaks of "rain in the beam"
// run away from the lantern. It fades where it meets the sea or the cliff (the prepass depth).
//
// `origin.xyz` is the lantern, `origin.w` the cone's length, `axis.xyz` the direction (unit), `axis.w` the
// radius at the far end. `shape`: x intensity, y how much brighter the middle is (power), z soft
// depth (m), w the streaks' strength. The example updates `axis` as the beam turns.
import bevy_prism::surface::{SurfaceInput, Surface, default_surface};
import bevy_prism::scene::{scene_depth_linear, fragment_depth_linear};
import bevy_prism::noise::simplex2;
import prism_generated::beam;

fn surface(in: SurfaceInput) -> Surface {
    var s = default_surface();
    let P = beam::params;
    let rel = in.world_position - P.origin.xyz;
    let along = dot(rel, P.axis.xyz);
    let u = saturate(along / P.origin.w);
    let radial = length(rel - P.axis.xyz * along);
    let facing = abs(dot(normalize(in.world_normal), normalize(in.view_dir)));
    let body = pow(facing, P.shape.y);
    // Bright near the lantern, long thin fade to nothing.
    let fade = pow(1.0 - u, 1.6) * smoothstep(0.0, 0.025, u);
    // Streaks: rain flying through the beam, away from the lantern.
    let side = normalize(cross(P.axis.xyz, vec3<f32>(0.0, 1.0, 0.0)));
    let up = cross(side, P.axis.xyz);
    let across = rel - P.axis.xyz * along;
    let a = atan2(dot(across, up), dot(across, side));
    let streak = 1.0 - P.shape.w + P.shape.w * (simplex2(vec2<f32>(along * 0.11 - in.time * 22.0, a * 4.0 + radial * 0.15)) * 0.5 + 0.5);
    let depth = scene_depth_linear(in.frag_coord) - fragment_depth_linear(in.frag_coord);
    let soft = smoothstep(0.0, P.shape.z, depth);
    let k = body * fade * streak * soft;
    s.base_color = P.color.rgb * P.shape.x;
    s.alpha = clamp(k, 0.0, 1.0);
    return s;
}
