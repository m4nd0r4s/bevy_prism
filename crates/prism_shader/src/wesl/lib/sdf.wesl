// bevy_prism::sdf — biblioteca v1 (docs/phase-3-design.md §5.2). Funções de distância com sinal
// (negativas dentro), fórmulas de Inigo Quilez (iquilezles.org/articles/distfunctions).
// Primitivas centradas na origem; mova/rode o ponto antes de chamar.
//
// Normal: como o WGSL não tem ponteiro de função, o gradiente por diferenças centrais é um
// template que o usuário copia (6 amostras da SUA cena) e passa a sdf_normal_from_samples:
//
//   fn scene(p: vec3<f32>) -> f32 { ... }
//   let e = 0.001;
//   let n = sdf_normal_from_samples(
//       scene(p + vec3(e, 0.0, 0.0)), scene(p - vec3(e, 0.0, 0.0)),
//       scene(p + vec3(0.0, e, 0.0)), scene(p - vec3(0.0, e, 0.0)),
//       scene(p + vec3(0.0, 0.0, e)), scene(p - vec3(0.0, 0.0, e)), e);

// ---- 2D ----

fn sd_circle(p: vec2<f32>, r: f32) -> f32 {
    return length(p) - r;
}

// Retângulo de meia-extensão `b`.
fn sd_box2(p: vec2<f32>, b: vec2<f32>) -> f32 {
    let d = abs(p) - b;
    return length(max(d, vec2<f32>(0.0))) + min(max(d.x, d.y), 0.0);
}

fn sd_round_box2(p: vec2<f32>, b: vec2<f32>, r: f32) -> f32 {
    return sd_box2(p, b - vec2<f32>(r)) - r;
}

// Segmento a–b (distância sem sinal; some `- r` para uma cápsula 2D).
fn sd_segment(p: vec2<f32>, a: vec2<f32>, b: vec2<f32>) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0);
    return length(pa - ba * h);
}

// ---- 3D ----

fn sd_sphere(p: vec3<f32>, r: f32) -> f32 {
    return length(p) - r;
}

// Caixa de meia-extensão `b`.
fn sd_box(p: vec3<f32>, b: vec3<f32>) -> f32 {
    let q = abs(p) - b;
    return length(max(q, vec3<f32>(0.0))) + min(max(q.x, max(q.y, q.z)), 0.0);
}

fn sd_round_box(p: vec3<f32>, b: vec3<f32>, r: f32) -> f32 {
    return sd_box(p, b - vec3<f32>(r)) - r;
}

// Cápsula do segmento a–b com raio r.
fn sd_capsule(p: vec3<f32>, a: vec3<f32>, b: vec3<f32>, r: f32) -> f32 {
    let pa = p - a;
    let ba = b - a;
    let h = clamp(dot(pa, ba) / dot(ba, ba), 0.0, 1.0);
    return length(pa - ba * h) - r;
}

// Toro no plano XZ: t.x = raio maior, t.y = raio menor.
fn sd_torus(p: vec3<f32>, t: vec2<f32>) -> f32 {
    let q = vec2<f32>(length(p.xz) - t.x, p.y);
    return length(q) - t.y;
}

// Cilindro com tampas, eixo Y: meia-altura h, raio r.
fn sd_cylinder(p: vec3<f32>, h: f32, r: f32) -> f32 {
    let d = abs(vec2<f32>(length(p.xz), p.y)) - vec2<f32>(r, h);
    return min(max(d.x, d.y), 0.0) + length(max(d, vec2<f32>(0.0)));
}

// Plano de normal `n` (normalizada) a distância `h` da origem.
fn sd_plane(p: vec3<f32>, n: vec3<f32>, h: f32) -> f32 {
    return dot(p, n) + h;
}

// ---- operações ----

fn op_union(a: f32, b: f32) -> f32 {
    return min(a, b);
}

// `a` menos `b`.
fn op_subtract(a: f32, b: f32) -> f32 {
    return max(a, -b);
}

fn op_intersect(a: f32, b: f32) -> f32 {
    return max(a, b);
}

// Versões suaves (polinomiais, raio de mistura k > 0).
fn op_smooth_union(a: f32, b: f32, k: f32) -> f32 {
    let h = clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0);
    return mix(b, a, h) - k * h * (1.0 - h);
}

fn op_smooth_subtract(a: f32, b: f32, k: f32) -> f32 {
    let h = clamp(0.5 - 0.5 * (a + b) / k, 0.0, 1.0);
    return mix(a, -b, h) + k * h * (1.0 - h);
}

fn op_smooth_intersect(a: f32, b: f32, k: f32) -> f32 {
    let h = clamp(0.5 - 0.5 * (b - a) / k, 0.0, 1.0);
    return mix(b, a, h) + k * h * (1.0 - h);
}

// Arredonda (engorda) uma distância.
fn op_round(d: f32, r: f32) -> f32 {
    return d - r;
}

// Casca de espessura t.
fn op_onion(d: f32, t: f32) -> f32 {
    return abs(d) - t;
}

// Normal a partir das 6 amostras das diferenças centrais (ver o topo do módulo).
fn sdf_normal_from_samples(d_px: f32, d_nx: f32, d_py: f32, d_ny: f32, d_pz: f32, d_nz: f32, eps: f32) -> vec3<f32> {
    return normalize(vec3<f32>(d_px - d_nx, d_py - d_ny, d_pz - d_nz) / (2.0 * eps));
}
