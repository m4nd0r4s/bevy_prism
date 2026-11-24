// Partículas, por câmera (AfterPrepass): colisão com a depth da cena e chave de ordenação.
// A partícula é projetada na tela; se está atrás da superfície da depth do prepass (até
// `thickness` metros, que cresce com o deslocamento do frame), volta para a superfície e quica
// pela normal do prepass. Também escreve
// a chave (profundidade quantizada, de trás para frente) e o flag de viva para o `Compact`.
// `tunnel[i]` = 1 se, depois da colisão, a partícula ainda está abaixo do chão num pixel em que
// a depth mostra o chão (atravessou o que a câmera vê): a verificação espera 0.
import prism_generated::collide::{particles, pairs, flags, tunnel, view, depth, normal, dt};
import particles::types::KeyId;

const FAR: f32 = 60.0;

@compute @workgroup_size(256)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if i >= arrayLength(&particles) { return; }
    var p = particles[i];
    let alive = p.life > 0.0;
    flags[i] = select(0u, 1u, alive);
    tunnel[i] = 0u;
    if !alive {
        pairs[i] = KeyId(0xffffffffu, i);
        return;
    }
    // Espessura (na direção da view) que ainda conta como "acabou de atravessar": um mínimo
    // mais o deslocamento do frame com folga para raios rasantes (um frame lento, dt maior,
    // leva a partícula mais fundo).
    let thickness = 0.3 + 4.0 * length(p.vel) * dt;
    let clip = view.clip_from_world * vec4(p.pos, 1.0);
    let dp = -(view.view_from_world * vec4(p.pos, 1.0)).z; // distância na view (m)
    // `seen`: a depth desta câmera sabe o que há onde a partícula está (dentro da tela e não
    // escondida atrás de uma superfície mais do que thickness).
    var seen = false;
    if clip.w > 0.0 {
        let ndc = clip.xy / clip.w;
        let size = vec2<f32>(textureDimensions(depth));
        let px = vec2<i32>((ndc * vec2(0.5, -0.5) + 0.5) * size);
        if all(px >= vec2(0)) && all(px < vec2<i32>(size)) {
            // Perspectiva infinita com Z invertido: ndc_z = near / distância.
            let d = textureLoad(depth, px, 0);
            seen = d == 0.0; // céu: nada para colidir
            if d > 0.0 {
                let ds = view.clip_from_view[3][2] / d;
                let n = normalize(textureLoad(normal, px, 0).xyz * 2.0 - 1.0);
                let cam = view.world_position;
                let surface = cam + (p.pos - cam) * (ds / dp);
                seen = dp - ds < thickness;
                if dp > ds && dp - ds < thickness {
                    p.pos = surface + n * 0.01;
                    let vn = dot(p.vel, n);
                    if vn < 0.0 {
                        let tangent = p.vel - vn * n;
                        p.vel = tangent * 0.85 - vn * n * 0.35;
                    }
                    particles[i] = p;
                }
                let ground = n.y > 0.9 && abs(surface.y) < 0.05;
                tunnel[i] = select(0u, 1u, ground && p.pos.y < -0.05);
            }
        }
    }
    // Onde a depth não sabe nada (fora da tela, atrás de um objeto), a partícula que desce
    // abaixo do chão morre: a colisão em espaço de tela não tem como segurá-la.
    if !seen && p.pos.y < 0.0 {
        p.life = 0.0;
        particles[i] = p;
        flags[i] = 0u;
        pairs[i] = KeyId(0xffffffffu, i);
        return;
    }
    let q = u32((1.0 - clamp(dp / FAR, 0.0, 1.0)) * 16777215.0);
    pairs[i] = KeyId(q, i);
}
