// Módulo do usuário: Varyings próprios + vertex() com ponteiro + surface() com os varyings.
struct Varyings {
    wave: f32,
    tint: vec3<f32>,
}

fn vertex(local: vec3<f32>, v: ptr<function, Varyings>) -> vec3<f32> {
    (*v).wave = 2.0;
    (*v).tint = vec3<f32>(1.0, 1.0, 1.0);
    return local;
}

fn surface(inst_color: vec3<f32>, v: Varyings) -> vec3<f32> {
    return inst_color * v.wave * v.tint;
}
