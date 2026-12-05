// Prism `galaxy` example: a star is a camera-facing, soft round sprite drawn additively.
// The instanced-draw contract of `GpuInstanceMaterial::with_shader` (see prism_instances): view in
// group 0, the instances in group 1, the quad's corners (-1..1) at location 0.
struct View {
    clip_from_world: mat4x4<f32>,
    unjittered_clip_from_world: mat4x4<f32>,
    world_from_clip: mat4x4<f32>,
    world_from_view: mat4x4<f32>,
};

struct InstanceTransform {
    position_scale: vec4<f32>,
    color: vec4<f32>,
};

struct InstanceParams {
    world_from_local: mat4x4<f32>,
    light: vec4<f32>,
    flags: vec4<u32>,
};

@group(0) @binding(0) var<uniform> view: View;
@group(1) @binding(0) var<storage, read> instances: array<InstanceTransform>;
@group(1) @binding(1) var<uniform> params: InstanceParams;

struct VertexOutput {
    @builtin(position) clip: vec4<f32>,
    @location(0) corner: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vertex(@location(0) position: vec3<f32>, @builtin(instance_index) i: u32) -> VertexOutput {
    let inst = instances[i];
    let right = view.world_from_view[0].xyz;
    let up = view.world_from_view[1].xyz;
    let center = (params.world_from_local * vec4<f32>(inst.position_scale.xyz, 1.0)).xyz;
    let world = center + (right * position.x + up * position.y) * inst.position_scale.w;
    var out: VertexOutput;
    out.clip = view.clip_from_world * vec4<f32>(world, 1.0);
    out.corner = position.xy;
    out.color = inst.color;
    return out;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let d2 = dot(in.corner, in.corner);
    // A gaussian core and a faint halo, cut off at the quad's edge.
    let f = (exp(-d2 * 5.0) + 0.12 * exp(-d2 * 1.6)) * (1.0 - smoothstep(0.55, 1.0, d2));
    return vec4<f32>(in.color.rgb, f * in.color.a);
}
