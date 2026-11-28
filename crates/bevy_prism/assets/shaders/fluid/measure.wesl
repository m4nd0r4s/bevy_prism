// 2D fluid, step 7: displayed image (tonemapped dye) and, per cell, the terms of the
// checks (summed with prism_std's `Sum<f32>`): |div| before and after the projection,
// the scale |∂u/∂x| + |∂v/∂y| (the two terms that cancel out in an incompressible field) and the
// dye "mass".
import prism_generated::measure::{vel_in, dye_in, div, div_before, div_after, scale, mass, display};

const N: u32 = 512u;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= N || id.y >= N { return; }
    let i = id.y * N + id.x;
    var ul = 0.0; var ur = 0.0; var vt = 0.0; var vb = 0.0;
    if id.x > 0u { ul = vel_in[i].x; }
    if id.x + 1u < N { ur = vel_in[i + 1u].x; }
    if id.y > 0u { vt = vel_in[i].y; }
    if id.y + 1u < N { vb = vel_in[i + N].y; }
    div_before[i] = abs(div[i]);
    div_after[i] = abs((ur - ul) + (vb - vt));
    scale[i] = abs(ur - ul) + abs(vb - vt);
    let c = textureLoad(dye_in, vec2<i32>(id.xy), 0);
    mass[i] = c.r + c.g + c.b;
    let bg = vec3(0.015, 0.02, 0.035);
    let rgb = bg + (1.0 - exp(-c.rgb * 1.5));
    textureStore(display, id.xy, vec4(rgb, 1.0));
}
