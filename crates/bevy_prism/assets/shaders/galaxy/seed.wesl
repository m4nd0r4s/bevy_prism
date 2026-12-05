// Galaxy seed (the `galaxy` example), G = 1, disc scale length 1, total mass 1.
// Stars: the first three tenths (60% of the mass) are a Hernquist bulge, the rest an exponential disc whose azimuth is bent
// into two logarithmic spiral arms; every star starts on the circular orbit of the analytic
// enclosed mass (a little hot, so the disc is stable) and carries a temperature in `vel.w`.
// Tracers (variant TRACER): massless test particles in a thinner disc; `vel.w` is a hue in 0..1.
import prism_generated::seed::{pos, vel, seed};
import bevy_prism::random::{pcg, u32_to_unit};

const TAU: f32 = 6.2831853;
const M_DISC: f32 = 0.4;
const M_BULGE: f32 = 0.6;
const R_DISC: f32 = 1.0;
const A_BULGE: f32 = 0.35;
const R_MAX: f32 = 5.5;
const EPS2: f32 = 0.006;

fn rnd(i: u32, k: u32) -> f32 {
    return u32_to_unit(pcg(i * 32u + k + seed * 977u));
}

// A roughly Gaussian number (sum of four uniforms), unit variance.
fn gauss(i: u32, k: u32) -> f32 {
    return (rnd(i, k) + rnd(i, k + 1u) + rnd(i, k + 2u) + rnd(i, k + 3u) - 2.0) * 1.7320508;
}

// Mass inside radius r: the disc (exponential, in the plane) and the bulge (Hernquist).
fn enclosed(r: f32) -> f32 {
    let x = r / R_DISC;
    let disc = M_DISC * (1.0 - (1.0 + x) * exp(-x));
    let bulge = M_BULGE * (r * r) / ((r + A_BULGE) * (r + A_BULGE));
    return disc + bulge;
}

fn circular_speed(r: f32) -> f32 {
    // Softened, and 3% above the spherical estimate: a flat disc pulls harder than a sphere.
    return 1.03 * sqrt(enclosed(r) * r * r / pow(r * r + EPS2, 1.5));
}

@if(!TRACER)
fn place(i: u32, n: u32) {
    let n_bulge = n * 3u / 10u;
    if i < n_bulge {
        // Hernquist: r = a s / (1 - s), s = sqrt(u).
        let s = sqrt(rnd(i, 1u));
        let r = min(A_BULGE * s / (1.0 - s), 1.7);
        let cz = 2.0 * rnd(i, 2u) - 1.0;
        let ph = TAU * rnd(i, 3u);
        let sxy = sqrt(1.0 - cz * cz);
        let p = vec3<f32>(sxy * cos(ph), cz * 0.55, sxy * sin(ph)) * r;
        let v = circular_speed(max(r, 0.05)) * 0.55;
        let dir = normalize(vec3<f32>(gauss(i, 4u), gauss(i, 8u), gauss(i, 12u)));
        pos[i] = vec4<f32>(p, M_BULGE / f32(n_bulge));
        vel[i] = vec4<f32>(dir * v, 3200.0 + 3200.0 * pow(rnd(i, 5u), 1.5));
        return;
    }
    // Disc: R ~ R e^{-R/Rd} is the sum of two exponentials.
    var r = R_DISC * (-log(max(rnd(i, 1u), 1e-6)) - log(max(rnd(i, 2u), 1e-6)));
    if r > R_MAX { r = R_MAX * rnd(i, 3u); }
    r = max(r, 0.04);
    var phi = TAU * rnd(i, 4u);
    // Two arms: bend the azimuth along a log spiral (density ratio ~4 arm to gap).
    phi = phi + 0.3 * sin(2.0 * (phi - 1.9 * log(r + 0.4)));
    let h = 0.035 * (1.0 + 0.25 * r) * gauss(i, 8u) * 0.6;
    let p = vec3<f32>(r * cos(phi), h, r * sin(phi));
    let vc = circular_speed(r);
    let rad = vec3<f32>(cos(phi), 0.0, sin(phi));
    let tan = vec3<f32>(-sin(phi), 0.0, cos(phi));
    let v = tan * vc * (1.0 + 0.04 * gauss(i, 12u)) + rad * vc * 0.35 * gauss(i, 16u)
        + vec3<f32>(0.0, vc * 0.18 * gauss(i, 20u), 0.0);
    // Colors: old yellow-orange stars, a few bright blue ones that follow the arms' crests.
    var temp = 4200.0 + 3300.0 * pow(rnd(i, 6u), 2.0);
    let arm = 0.5 + 0.5 * cos(2.0 * (phi - 1.9 * log(r + 0.4)));
    if rnd(i, 7u) < (0.015 + 0.10 * arm * arm) * exp(-0.25 * r) {
        temp = 10000.0 + 20000.0 * pow(rnd(i, 9u), 2.0);
    }
    pos[i] = vec4<f32>(p, M_DISC / f32(n - n_bulge));
    vel[i] = vec4<f32>(v, temp);
}

@if(TRACER)
fn place(i: u32, n: u32) {
    var r = 1.25 * R_DISC * (-log(max(rnd(i, 1u), 1e-6)) - log(max(rnd(i, 2u), 1e-6)));
    if r > R_MAX { r = R_MAX * rnd(i, 3u); }
    r = max(r, 0.1);
    var phi = TAU * rnd(i, 4u);
    phi = phi + 0.3 * sin(2.0 * (phi - 1.9 * log(r + 0.4)));
    let h = 0.02 * (1.0 + 0.2 * r) * gauss(i, 8u) * 0.6;
    let vc = circular_speed(r);
    let rad = vec3<f32>(cos(phi), 0.0, sin(phi));
    let tan = vec3<f32>(-sin(phi), 0.0, cos(phi));
    pos[i] = vec4<f32>(r * cos(phi), h, r * sin(phi), 0.0);
    vel[i] = vec4<f32>(tan * vc * 0.98 + rad * vc * 0.05 * gauss(i, 12u), rnd(i, 6u));
}

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let n = arrayLength(&pos);
    if id.x >= n { return; }
    place(id.x, n);
}
