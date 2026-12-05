// Galaxy integrator (leapfrog, kick-drift) and draw instances. `vel` holds the velocity at the half
// step (v_{n-1/2}); with the forces at x_n it makes v_{n+1/2} = v_{n-1/2} + a dt, moves the body
// with it, and takes the velocity at the whole step, v_n = v_{n-1/2} + a dt / 2, for the kinetic
// energy and the momentum (the potential comes with the force at x_n, so E_n = K_n + U_n is
// consistent). Without TRACER every workgroup writes its partial sums (K, U, m / p, L_y) to
// `partials`, which the CPU adds up. Every body also writes its instance for the star draw.
import prism_generated::step::{pos, vel, acc, inst, partials, dt, bright};
import bevy_prism::instances::InstanceTransform;
import bevy_prism::color::blackbody;

var<workgroup> red_a: array<vec4<f32>, 256>;
var<workgroup> red_b: array<vec4<f32>, 256>;

@compute @workgroup_size(256)
fn main(
    @builtin(global_invocation_id) gid: vec3<u32>,
    @builtin(local_invocation_index) li: u32,
    @builtin(workgroup_id) wid: vec3<u32>,
) {
    let i = gid.x;
    let valid = i < arrayLength(&pos);
    var a_sum = vec4<f32>(0.0);
    var b_sum = vec4<f32>(0.0);
    if valid {
        let x = pos[i];
        let v_old = vel[i];
        let a = acc[i];
        let v_new = v_old.xyz + a.xyz * dt;
        let v_int = v_old.xyz + 0.5 * a.xyz * dt;
        a_sum = vec4<f32>(0.5 * x.w * dot(v_int, v_int), 0.5 * x.w * a.w, x.w, 0.0);
        b_sum = vec4<f32>(x.w * v_int, x.w * (x.z * v_int.x - x.x * v_int.z));
        pos[i] = vec4<f32>(x.xyz + v_new * dt, x.w);
        vel[i] = vec4<f32>(v_new, v_old.w);

        @if(!TRACER) {
            // A star: the color of a black body, brighter and a little bigger when hotter.
            let t = v_old.w;
            let lum = clamp(pow(t / 6000.0, 1.6), 0.35, 4.0);
            inst[i] = InstanceTransform(
                vec4<f32>(x.xyz, 0.02 * (0.75 + 0.35 * sqrt(lum))),
                vec4<f32>(blackbody(t) * lum * bright, 1.0),
            );
        }
        @if(TRACER) {
            // Dust and gas: violet to pink to cyan with the hue, faint and soft.
            let h = v_old.w;
            let violet = vec3<f32>(0.39, 0.26, 0.96);
            let pink = vec3<f32>(0.90, 0.17, 0.47);
            let cyan = vec3<f32>(0.04, 0.51, 0.93);
            var c = mix(violet, pink, smoothstep(0.0, 0.5, h));
            c = mix(c, cyan, smoothstep(0.5, 1.0, h));
            let r = length(x.xz);
            inst[i] = InstanceTransform(
                vec4<f32>(x.xyz, 0.035 + 0.015 * h),
                vec4<f32>(c * bright * (0.45 + 0.5 * exp(-r * 0.5)), 1.0),
            );
        }
    }
    @if(!TRACER) {
        red_a[li] = a_sum;
        red_b[li] = b_sum;
        workgroupBarrier();
        for (var s = 128u; s > 0u; s = s >> 1u) {
            if li < s {
                red_a[li] += red_a[li + s];
                red_b[li] += red_b[li + s];
            }
            workgroupBarrier();
        }
        if li == 0u {
            partials[wid.x * 2u] = red_a[0];
            partials[wid.x * 2u + 1u] = red_b[0];
        }
    }
}
