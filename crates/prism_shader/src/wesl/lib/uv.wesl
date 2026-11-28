// bevy_prism::uv — biblioteca v1 (docs/phase-3-design.md §5.2). Mapeamento de textura:
// triplanar, parallax, flipbook e utilitários de UV.
//
// textureSample só vale no fragment e em controle uniforme: triplanar_sample/triplanar_normal/
// flipbook_blend usam-no; as versões *_level (textureSampleLevel) servem em qualquer estágio.
// parallax_occlusion sempre usa textureSampleLevel (nível 0), porque amostra dentro de um laço.
// Texturas e samplers são parâmetros de função (permitido pelo WGSL para texture_2d/sampler).

import bevy_prism::math::TAU;

// ---- triplanar ----

// Pesos das três projeções (X, Y, Z) para a normal `n` (mundo ou objeto): soma 1.
fn triplanar_weights(n: vec3<f32>, sharpness: f32) -> vec3<f32> {
    let w = pow(abs(n), vec3<f32>(sharpness));
    return w / max(w.x + w.y + w.z, 1e-6);
}

// Coordenadas de cada projeção: X usa p.zy, Y usa p.xz, Z usa p.xy.
fn triplanar_sample(t: texture_2d<f32>, s: sampler, p: vec3<f32>, n: vec3<f32>, sharpness: f32) -> vec4<f32> {
    let w = triplanar_weights(n, sharpness);
    return textureSample(t, s, p.zy) * w.x + textureSample(t, s, p.xz) * w.y + textureSample(t, s, p.xy) * w.z;
}

fn triplanar_sample_level(t: texture_2d<f32>, s: sampler, p: vec3<f32>, n: vec3<f32>, sharpness: f32, level: f32) -> vec4<f32> {
    let w = triplanar_weights(n, sharpness);
    return textureSampleLevel(t, s, p.zy, level) * w.x
        + textureSampleLevel(t, s, p.xz, level) * w.y
        + textureSampleLevel(t, s, p.xy, level) * w.z;
}

// Normal map triplanar com "whiteout blend" (Golus 2017). `t` guarda normais em espaço
// tangente em [0, 1]; devolve a normal no espaço de `n` (normalizada).
fn triplanar_whiteout(tx: vec3<f32>, ty: vec3<f32>, tz: vec3<f32>, n: vec3<f32>, w: vec3<f32>) -> vec3<f32> {
    let x = vec3<f32>(tx.xy + n.zy, abs(tx.z) * n.x);
    let y = vec3<f32>(ty.xy + n.xz, abs(ty.z) * n.y);
    let z = vec3<f32>(tz.xy + n.xy, abs(tz.z) * n.z);
    return normalize(x.zyx * w.x + y.xzy * w.y + z.xyz * w.z);
}

fn triplanar_normal(t: texture_2d<f32>, s: sampler, p: vec3<f32>, n: vec3<f32>, sharpness: f32) -> vec3<f32> {
    let w = triplanar_weights(n, sharpness);
    let tx = textureSample(t, s, p.zy).xyz * 2.0 - 1.0;
    let ty = textureSample(t, s, p.xz).xyz * 2.0 - 1.0;
    let tz = textureSample(t, s, p.xy).xyz * 2.0 - 1.0;
    return triplanar_whiteout(tx, ty, tz, n, w);
}

fn triplanar_normal_level(t: texture_2d<f32>, s: sampler, p: vec3<f32>, n: vec3<f32>, sharpness: f32, level: f32) -> vec3<f32> {
    let w = triplanar_weights(n, sharpness);
    let tx = textureSampleLevel(t, s, p.zy, level).xyz * 2.0 - 1.0;
    let ty = textureSampleLevel(t, s, p.xz, level).xyz * 2.0 - 1.0;
    let tz = textureSampleLevel(t, s, p.xy, level).xyz * 2.0 - 1.0;
    return triplanar_whiteout(tx, ty, tz, n, w);
}

// ---- parallax ----

// Offset simples. `view_ts`: direção da superfície para a câmera em espaço tangente
// (z > 0); `depth` em [0, 1] (0 = superfície, como o depth map do Bevy).
fn parallax_offset(uv: vec2<f32>, view_ts: vec3<f32>, depth: f32, scale: f32) -> vec2<f32> {
    return uv - view_ts.xy / max(view_ts.z, 1e-4) * (depth * scale);
}

// Parallax occlusion mapping: marcha `steps` camadas no canal R de `t` (profundidade) e
// interpola entre as duas últimas. Amostra com nível 0 (serve em qualquer estágio).
fn parallax_occlusion(t: texture_2d<f32>, s: sampler, uv: vec2<f32>, view_ts: vec3<f32>, scale: f32, steps: i32) -> vec2<f32> {
    let n = max(steps, 1);
    let layer = 1.0 / f32(n);
    let delta = view_ts.xy / max(view_ts.z, 1e-4) * scale * layer;
    var cur_uv = uv;
    var cur_layer = 0.0;
    var cur_depth = textureSampleLevel(t, s, cur_uv, 0.0).r;
    var prev_uv = uv;
    var prev_layer = 0.0;
    var prev_depth = cur_depth;
    for (var i = 0; i < n; i++) {
        if cur_layer >= cur_depth {
            break;
        }
        prev_uv = cur_uv;
        prev_layer = cur_layer;
        prev_depth = cur_depth;
        cur_uv -= delta;
        cur_layer += layer;
        cur_depth = textureSampleLevel(t, s, cur_uv, 0.0).r;
    }
    let after = cur_depth - cur_layer;
    let before = prev_depth - prev_layer;
    let w = select(0.0, after / (after - before), abs(after - before) > 1e-6);
    return mix(cur_uv, prev_uv, w);
}

// ---- flipbook ----

// UV do quadro `frame` (parte inteira, cíclico) numa grade cols×rows; o quadro 0 é o canto
// superior esquerdo e a ordem é por linhas.
fn flipbook_uv(uv: vec2<f32>, frame: f32, cols: u32, rows: u32) -> vec2<f32> {
    let count = max(cols * rows, 1u);
    let f = u32(max(floor(frame), 0.0)) % count;
    let cell = vec2<f32>(f32(f % cols), f32(f / cols));
    return (uv + cell) / vec2<f32>(f32(cols), f32(rows));
}

// Mistura o quadro floor(frame) com o seguinte por fract(frame).
fn flipbook_blend(t: texture_2d<f32>, s: sampler, uv: vec2<f32>, frame: f32, cols: u32, rows: u32) -> vec4<f32> {
    let a = textureSample(t, s, flipbook_uv(uv, frame, cols, rows));
    let b = textureSample(t, s, flipbook_uv(uv, frame + 1.0, cols, rows));
    return mix(a, b, fract(frame));
}

fn flipbook_blend_level(t: texture_2d<f32>, s: sampler, uv: vec2<f32>, frame: f32, cols: u32, rows: u32, level: f32) -> vec4<f32> {
    let a = textureSampleLevel(t, s, flipbook_uv(uv, frame, cols, rows), level);
    let b = textureSampleLevel(t, s, flipbook_uv(uv, frame + 1.0, cols, rows), level);
    return mix(a, b, fract(frame));
}

// ---- utilitários ----

// (raio, ângulo em [0, 1)) em torno de `center`.
fn polar(uv: vec2<f32>, center: vec2<f32>) -> vec2<f32> {
    let d = uv - center;
    let a = atan2(d.y, d.x) / TAU;
    return vec2<f32>(length(d), a - floor(a));
}

fn rotate_uv(uv: vec2<f32>, center: vec2<f32>, angle: f32) -> vec2<f32> {
    let s = sin(angle);
    let c = cos(angle);
    let d = uv - center;
    return center + vec2<f32>(c * d.x - s * d.y, s * d.x + c * d.y);
}

fn tile_uv(uv: vec2<f32>, tiles: vec2<f32>) -> vec2<f32> {
    return fract(uv * tiles);
}
