// Partículas: shader de desenho do GpuInstances (contrato de bindings do prism_instances).
// Cada instância é um quad (Rectangle 1×1) virado para a câmera, com um disco suave.
struct View {
    clip_from_world: mat4x4<f32>,
    unjittered_clip_from_world: mat4x4<f32>,
    world_from_clip: mat4x4<f32>,
    world_from_view: mat4x4<f32>,
};
struct InstanceTransform { position_scale: vec4<f32>, color: vec4<f32> };
struct InstanceParams { world_from_local: mat4x4<f32>, light: vec4<f32>, flags: vec4<u32> };

@group(0) @binding(0) var<uniform> view: View;
@group(1) @binding(0) var<storage, read> instances: array<InstanceTransform>;
@group(1) @binding(1) var<uniform> params: InstanceParams;

struct VertexOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vertex(@location(0) position: vec3<f32>, @builtin(instance_index) i: u32) -> VertexOutput {
    let inst = instances[i];
    let right = view.world_from_view[0].xyz;
    let up = view.world_from_view[1].xyz;
    let world = inst.position_scale.xyz + (right * position.x + up * position.y) * inst.position_scale.w;
    var out: VertexOutput;
    out.clip = view.clip_from_world * vec4(world, 1.0);
    out.local = position.xy * 2.0;
    out.color = inst.color;
    return out;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let d = length(in.local);
    let a = in.color.a * (1.0 - smoothstep(0.4, 1.0, d));
    if a < 0.004 { discard; }
    return vec4(in.color.rgb, a);
}
