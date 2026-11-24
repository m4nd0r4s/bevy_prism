// A2: importa as VARIÁVEIS DE BINDING (`var<storage>`, `var<uniform>`) de um módulo gerado.
// Nenhum @group/@binding neste arquivo.
import game::boids::{Boid, FLAG_ALIVE, MAGIC};
import game::bindings::{boids, params};

@compute @workgroup_size(64)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x;
    if (i >= params.count) { return; }
    var b: Boid;
    b.position = vec3<f32>(f32(i), MAGIC, params.scale);
    b.velocity = vec3<f32>(1.0, 2.0, 3.0) * f32(i);
    b.flags = FLAG_ALIVE | (i << 8u);
    boids[i] = b;
}
